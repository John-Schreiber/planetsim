// The air: single + multiple scattering along a line of sight, shared by
// the sky (atmosphere.wgsl, rays that miss the planet) and the ground
// (globe.wgsl, the air between the camera and each pixel: aerial
// perspective, so distant ground fades into the sky's colour). Prepended
// to both after skylut::wgsl_consts() (effects.rs). Units: planet radii,
// the planet's centre at the origin.
//
// Density falls off exponentially with height above the sea-level sphere.
// Rayleigh scattering is blue and symmetric; Mie scattering (haze and dust)
// is grey to ochre and forward (a two-lobe aureole that broadens with dust).
// Sunlight reaching each sample is dimmed by the air it crossed (analytic
// column, air_sun_column) and cut by the planet's shadow (exact, air_shadow).
// Multiple scattering (orders >= 2, Hillaire 2020) is precomputed into
// `sky_tex` slots `SKY_MS_SLOT..SKY_SLOTS` by `skylut.rs` and sampled at
// the density-weighted midpoint, so sky, haze, and ground skylight share
// the same physics.

// The sky and multiple-scattering table (skylut.rs), bound at 11/12 on
// AtmosphereMaterial, GlobeMaterial, TileMaterial, and OverlayMaterial.
@group(3) @binding(11) var sky_tex: texture_3d<f32>;
@group(3) @binding(12) var sky_samp: sampler;

struct Air {
    // Direction toward the sun.
    sun: vec3<f32>,
    // Scale height, radii.
    h: f32,
    // Outer edge of the air, radii.
    shell: f32,
    // Dust vertical optical depth (drives Mie aureole broadening).
    dust: f32,
    // Per radius at sea level: Rayleigh scattering (= its extinction), Mie
    // scattering, Mie extinction (dust absorbs blue, so it scatters ochre
    // and dims blue most), and clear-air extinction (Rayleigh + background
    // haze, without dust, for noon white balance).
    beta_r: vec3<f32>,
    beta_m: vec3<f32>,
    ext_m: vec3<f32>,
    ext_clear: vec3<f32>,
};

// The air from its parameters: `color` the Rayleigh colour (relative per
// channel), `column` the air's strength (1 = Earth's, scaled by pressure),
// `dust` the dust's vertical optical depth.
fn air_make(sun: vec3<f32>, h: f32, shell: f32, color: vec3<f32>, column: f32, dust: f32) -> Air {
    var a: Air;
    a.sun = sun;
    a.h = max(h, AIR_H_MIN);
    a.shell = shell;
    a.dust = max(dust, 0.0);
    let col = max(column, 0.0);
    let rel = color / max(max(color.r, max(color.g, color.b)), 1e-6);
    // Vertical optical depth at the surface: Rayleigh + background haze + dust
    // (constants injected from skylut::wgsl_consts()).
    a.beta_r = rel * rel * AIR_RAYLEIGH_TAU * col / a.h;
    let haze = AIR_HAZE_TAU * col / a.h;
    let d = a.dust / a.h;
    a.beta_m = vec3<f32>(haze) + d * AIR_DUST_SCAT;
    a.ext_m = vec3<f32>(haze * AIR_HAZE_EXT) + d * AIR_DUST_EXT;
    a.ext_clear = a.beta_r + vec3<f32>(haze * AIR_HAZE_EXT);
    return a;
}

struct Scatter {
    // Light scattered toward the eye (in units of the sun's brightness).
    light: vec3<f32>,
    // What reaches the eye from behind, per channel.
    transmit: vec3<f32>,
};

const AIR_PI: f32 = 3.14159265;

// Distances along `ray` from `o` to a sphere of radius `r` (x near, y far);
// x > y when missed.
fn air_sphere(o: vec3<f32>, ray: vec3<f32>, r: f32) -> vec2<f32> {
    let b = dot(o, ray);
    let c = dot(o, o) - r * r;
    let disc = b * b - c;
    if (disc < 0.0) {
        return vec2<f32>(1.0, -1.0);
    }
    let q = sqrt(disc);
    return vec2<f32>(-b - q, -b + q);
}

fn air_density(p: vec3<f32>, h: f32) -> f32 {
    return exp(-max(length(p) - 1.0, 0.0) / h);
}

// The stretch of `ray` from `o` inside the planet's shadow: the cylinder of
// radius 1 behind the planet, away from the sun (x enter, y leave; x > y
// when the ray never enters it). Exact, so the march can weight each
// sample by how much of it is lit: a hard in-or-out test per sample made
// the twilight glow step in bands as the shadow's edge crossed them.
fn air_shadow(o: vec3<f32>, ray: vec3<f32>, sun: vec3<f32>) -> vec2<f32> {
    let none = vec2<f32>(1.0, -1.0);
    let cs = dot(o, sun);
    let mu = dot(ray, sun);
    let qo = o - sun * cs;
    let qr = ray - sun * mu;
    let a = dot(qr, qr);
    let c = dot(qo, qo) - 1.0;
    var span = vec2<f32>(-1e30, 1e30);
    if (a < 1e-12) {
        // Looking straight along the sun's rays.
        if (c >= 0.0) {
            return none;
        }
    } else {
        let b = dot(qo, qr);
        let disc = b * b - a * c;
        if (disc < 0.0) {
            return none;
        }
        let q = sqrt(disc);
        span = vec2<f32>((-b - q) / a, (-b + q) / a);
    }
    // Only behind the planet: dot(p, sun) < 0.
    if (abs(mu) < 1e-9) {
        if (cs >= 0.0) {
            return none;
        }
    } else if (mu > 0.0) {
        span.y = min(span.y, -cs / mu);
    } else {
        span.x = max(span.x, -cs / mu);
    }
    return span;
}

// Air (in units of the sea-level density times radii) along the sun's ray
// from `p` out to space, analytically: the Chapman function's asymptotic
// form √(πx/2)·erfcx(√(x/2)·cosχ), with erfcx after Ren & MacKenzie, and
// for a sun below the horizon twice the column from the ray's lowest point
// less the column the other way. Within 0.4% of a fine numeric integral
// from the ground to 30 km at all sun angles. A short march here
// undercounted the air (a third of it for a high sun) and was coarse just
// where sunset light is made. Callers keep `p` out of the planet's shadow
// (air_shadow), so the ray clears the ground.
fn air_sun_column(p: vec3<f32>, sun: vec3<f32>, h: f32) -> f32 {
    let r = length(p);
    let hgt = max(r - 1.0, 0.0) / h;
    let x = r / h;
    let cos_z = dot(p, sun) / max(r, 1e-6);
    let y = sqrt(0.5 * x) * abs(cos_z);
    let k = AIR_ERFCX_K;
    let erfcx = k / ((k - 1.0) * sqrt(AIR_PI) * y + sqrt(AIR_PI * y * y + k * k));
    let up = sqrt(0.5 * AIR_PI * x) * erfcx;
    if (cos_z >= 0.0) {
        return h * exp(-hgt) * up;
    }
    // Below the horizon: twice the horizontal column from the ray's lowest
    // point, less the column the other way from here. x − x·sinχ, written
    // to keep its precision near the horizon.
    let sin_z = sqrt(max(1.0 - cos_z * cos_z, 0.0));
    let drop = x * cos_z * cos_z / (1.0 + sin_z);
    let x0 = x * sin_z;
    let lowest = 2.0 * exp(drop - hgt) * sqrt(0.5 * AIR_PI * x0);
    return h * max(lowest - exp(-hgt) * up, 0.0);
}

// Texture depth coordinate for a sun at sine-elevation `sin_el` (rows
// evenly in angle from SKY_EL_MIN to 90°, skylut.rs).
fn sky_row(sin_el: f32) -> f32 {
    let el = asin(clamp(sin_el, -1.0, 1.0));
    let u = clamp((el - SKY_EL_MIN) / (1.5707963 - SKY_EL_MIN), 0.0, 1.0) * (SKY_ROWS - 1.0);
    return (u + 0.5) / SKY_ROWS;
}

// Precomputed isotropic multiple-scattering factor Ψ_ms(p, sun) from
// `sky_tex` (Hillaire 2020, skylut.rs). Zero below SKY_EL_MIN (deep night).
fn sky_ms(p: vec3<f32>, sun: vec3<f32>, shell: f32) -> vec3<f32> {
    let r = length(p);
    let sin_el = clamp(dot(p, sun) / max(r, 1e-6), -1.0, 1.0);
    let el = asin(sin_el);
    if (el <= SKY_EL_MIN) {
        return vec3<f32>(0.0);
    }
    let u_alt = sqrt(clamp((r - 1.0) / max(shell - 1.0, 1e-4), 0.0, 1.0));
    let slot = SKY_MS_SLOT + u_alt * (SKY_MS_ALTS - 1.0);
    let uvw = vec3<f32>(0.5 / SKY_AZ, (slot + 0.5) / SKY_SLOTS, sky_row(sin_el));
    return textureSampleLevel(sky_tex, sky_samp, uvw, 0.0).rgb;
}

fn air_hg(mu: f32, g: f32) -> f32 {
    let g2 = g * g;
    let d = max(1.0 + g2 - 2.0 * g * mu, 1e-6);
    return (1.0 - g2) / (4.0 * AIR_PI * d * sqrt(d));
}

// Two-lobe Mie phase function matching `skylut.rs`: dust shifts energy from
// the tight aerosol core into a wider aureole, conserving integral = 1.
fn air_phase_m(mu: f32, dust: f32) -> f32 {
    let w = MIE_WIDE_CLEAR + (MIE_WIDE_DUST - MIE_WIDE_CLEAR) * (dust / (dust + MIE_WIDE_KNEE));
    return (1.0 - w) * air_hg(mu, MIE_G_CORE) + w * air_hg(mu, MIE_G_WIDE);
}

// Scattering along `ray` from `cam`, between distances t0 and t1, in
// `steps` samples: single scattering along the march plus precomputed
// isotropic multiple scattering (Hillaire 2020) integrated analytically via
// constant single-scattering albedo ω₀ at the density-weighted midpoint.
fn air_scatter(a: Air, cam: vec3<f32>, ray: vec3<f32>, t0: f32, t1: f32, steps: i32) -> Scatter {
    let extinct = a.beta_r + a.ext_m;
    let mu = dot(ray, a.sun);
    let phase_r = 3.0 / (16.0 * AIR_PI) * (1.0 + mu * mu);
    let phase_m = air_phase_m(mu, a.dust);
    let scatter = a.beta_r * phase_r + a.beta_m * phase_m;
    let shade = air_shadow(cam, ray, a.sun);
    let ds = (t1 - t0) / f32(steps);
    var view_depth = 0.0;
    var t_w = 0.0;
    var light = vec3<f32>(0.0);
    for (var i = 0; i < steps; i = i + 1) {
        let lo = t0 + f32(i) * ds;
        let hi = lo + ds;
        let mid_t = lo + 0.5 * ds;
        let d = air_density(cam + ray * mid_t, a.h) * ds;
        view_depth += 0.5 * d;
        t_w += d * mid_t;
        // The lit part of this sample's stretch: where the shadow's edge
        // falls inside it, only the lit side counts, sampled at its middle.
        var lit = ds;
        var at = mid_t;
        if (shade.x <= shade.y && shade.y > lo && shade.x < hi) {
            let before = clamp(shade.x - lo, 0.0, ds);
            let after = clamp(hi - shade.y, 0.0, ds);
            lit = before + after;
            at = select(hi - 0.5 * after, lo + 0.5 * before, before >= after);
        }
        if (lit > 0.0) {
            let p = cam + ray * at;
            let sun_depth = air_sun_column(p, a.sun, a.h);
            let tr = exp(-extinct * (view_depth + sun_depth));
            light += tr * air_density(p, a.h) * lit * scatter;
        }
        view_depth += 0.5 * d;
    }
    let transmit = exp(-extinct * view_depth);
    if (view_depth > 1e-9) {
        let omega0 = (a.beta_r + a.beta_m) / max(extinct, vec3<f32>(1e-6));
        let p_eff = cam + ray * (t_w / view_depth);
        light += omega0 * (vec3<f32>(1.0) - transmit) * sky_ms(p_eff, a.sun, a.shell);
    }
    var out: Scatter;
    out.light = light;
    out.transmit = transmit;
    return out;
}

// Converts scattered radiance from `air_scatter` into scene RGB: scales by
// `AIR_SUN`, adds lit-mode night-side air glow (`sun_bias < 1`), adds the
// twilight red tint (`twilight`), and applies the day/night dim factor
// (`dim`), shared by `atmosphere.wgsl` and `globe.wgsl` aerial perspective.
fn air_tint(sc: Scatter, color: vec3<f32>, sun_bias: f32, twilight: f32, dim: f32) -> vec3<f32> {
    let rel = color / max(max(color.r, max(color.g, color.b)), 1e-6);
    // Without a real sun (lit mode), keep a soft glow on the night side too.
    let fill = (1.0 - sun_bias) * 0.3 * (1.0 - sc.transmit) * rel;
    // A touch more red in the twilight band, scaled by the twilight knob.
    let tw = twilight * 0.5 * sc.light.r * vec3<f32>(1.0, 0.4, 0.15);
    return (sc.light * AIR_SUN + fill + tw) * mix(1.0, 0.85, dim);
}
