// The air: single scattering along a line of sight, shared by the sky
// (atmosphere.wgsl, rays that miss the planet) and the ground (globe.wgsl,
// the air between the camera and each pixel: aerial perspective, so
// distant ground fades into the sky's colour). Prepended to both
// (effects.rs). Units: planet radii, the planet's centre at the origin.
//
// Density falls off exponentially with height above the sea-level sphere.
// Rayleigh scattering is blue and symmetric; Mie scattering (haze and dust)
// is grey to ochre and forward, a bright halo toward the sun. Sunlight
// reaching each sample is dimmed by the air it crossed and cut by the
// planet's shadow, so the night side is dark and the terminator glows.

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

// Scattering along `ray` from `cam`, between distances t0 and t1, in
// `steps` samples with `sun_steps` toward the sun from each.
fn air_scatter(a: Air, cam: vec3<f32>, ray: vec3<f32>, t0: f32, t1: f32, steps: i32, sun_steps: i32) -> Scatter {
    let extinct = a.beta_r + a.ext_m;
    let mu = dot(ray, a.sun);
    let phase_r = 3.0 / (16.0 * AIR_PI) * (1.0 + mu * mu);
    let g = 0.76;
    let phase_m = (1.0 - g * g) / (4.0 * AIR_PI * pow(1.0 + g * g - 2.0 * g * mu, 1.5));
    let ds = (t1 - t0) / f32(steps);
    var view_depth = 0.0;
    var light = vec3<f32>(0.0);
    for (var i = 0; i < steps; i = i + 1) {
        let p = cam + ray * (t0 + (f32(i) + 0.5) * ds);
        let d = air_density(p, a.h) * ds;
        view_depth += 0.5 * d;
        let toward_sun = air_sphere(p, a.sun, 1.0);
        let shadow = toward_sun.x <= toward_sun.y && toward_sun.x > 0.0;
        if (!shadow) {
            let out = air_sphere(p, a.sun, a.shell).y;
            let sds = out / f32(sun_steps);
            var sun_depth = 0.0;
            for (var j = 0; j < sun_steps; j = j + 1) {
                sun_depth += air_density(p + a.sun * (f32(j) + 0.5) * sds, a.h) * sds;
            }
            let tr = exp(-extinct * (view_depth + sun_depth));
            light += tr * d * (a.beta_r * phase_r + a.beta_m * phase_m);
        }
        view_depth += 0.5 * d;
    }
    var out: Scatter;
    out.light = light;
    out.transmit = exp(-extinct * view_depth);
    return out;
}
