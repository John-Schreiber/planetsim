// The air: single scattering along a line of sight, shared by the sky
// (atmosphere.wgsl, rays that miss the planet) and the ground (globe.wgsl,
// the air between the camera and each pixel: aerial perspective, so
// distant ground fades into the sky's colour). Prepended to both
// (effects.rs). Units: planet radii, the planet's centre at the origin.
//
// Density falls off exponentially with height above the sea-level sphere.
// Rayleigh scattering is blue and symmetric; Mie scattering (haze and dust)
// is grey to ochre and forward, a bright halo toward the sun. Sunlight
// reaching each sample is dimmed by the air it crossed (an analytic column,
// air_sun_column) and cut by the planet's shadow (exactly, air_shadow), so
// the night side is dark and the terminator glows without banding.

struct Air {
    // Direction toward the sun.
    sun: vec3<f32>,
    // Scale height, radii.
    h: f32,
    // Outer edge of the air, radii.
    shell: f32,
    // Per radius at sea level: Rayleigh scattering (= its extinction), Mie
    // scattering, and Mie extinction (dust absorbs blue, so it scatters
    // ochre and dims blue most).
    beta_r: vec3<f32>,
    beta_m: vec3<f32>,
    ext_m: vec3<f32>,
};

// The air from its parameters: `color` the Rayleigh colour (relative per
// channel), `column` the air's strength (1 = Earth's, scaled by pressure),
// `dust` the dust's vertical optical depth.
fn air_make(sun: vec3<f32>, h: f32, shell: f32, color: vec3<f32>, column: f32, dust: f32) -> Air {
    var a: Air;
    a.sun = sun;
    a.h = max(h, 1e-4);
    a.shell = shell;
    let rel = color / max(max(color.r, color.g), color.b);
    // Vertical optical depth at the surface: blue about 0.3 per unit
    // column; background haze 0.035 per unit column, plus the dust.
    a.beta_r = rel * rel * 0.30 * column / a.h;
    let haze = 0.035 * column / a.h;
    let d = dust / a.h;
    a.beta_m = vec3<f32>(haze) + d * vec3<f32>(1.0, 0.8, 0.55);
    a.ext_m = vec3<f32>(haze * 1.1) + d * vec3<f32>(1.05, 1.15, 1.35);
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
    let cos_z = dot(p, sun) / r;
    let y = sqrt(0.5 * x) * abs(cos_z);
    let k = 2.911;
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

// Scattering along `ray` from `cam`, between distances t0 and t1, in
// `steps` samples.
fn air_scatter(a: Air, cam: vec3<f32>, ray: vec3<f32>, t0: f32, t1: f32, steps: i32) -> Scatter {
    let extinct = a.beta_r + a.ext_m;
    let mu = dot(ray, a.sun);
    let phase_r = 3.0 / (16.0 * AIR_PI) * (1.0 + mu * mu);
    let g = 0.76;
    let phase_m = (1.0 - g * g) / (4.0 * AIR_PI * pow(1.0 + g * g - 2.0 * g * mu, 1.5));
    let scatter = a.beta_r * phase_r + a.beta_m * phase_m;
    let shade = air_shadow(cam, ray, a.sun);
    let ds = (t1 - t0) / f32(steps);
    var view_depth = 0.0;
    var light = vec3<f32>(0.0);
    for (var i = 0; i < steps; i = i + 1) {
        let lo = t0 + f32(i) * ds;
        let hi = lo + ds;
        let d = air_density(cam + ray * (lo + 0.5 * ds), a.h) * ds;
        view_depth += 0.5 * d;
        // The lit part of this sample's stretch: where the shadow's edge
        // falls inside it, only the lit side counts, sampled at its middle.
        var lit = ds;
        var at = lo + 0.5 * ds;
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
    var out: Scatter;
    out.light = light;
    out.transmit = exp(-extinct * view_depth);
    return out;
}
