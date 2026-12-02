// Atmosphere shell: single scattering, ray-marched per pixel.
//
// The line of sight is clipped analytically to the air (a sphere of radius
// `shell`, stopping at the planet), so the mesh's facets and the shell's
// edge never show: density falls off exponentially with height and reaches
// nothing well inside the shell. Along the ray, air scatters sunlight
// toward the eye: Rayleigh (strongly blue, both ways) and Mie haze
// (forward, a bright halo toward the sun). Sunlight reaching each sample is
// dimmed and reddened by the air it crossed, and nothing reaches samples in
// the planet's shadow, so the night side is dark, the terminator glows
// orange, and the limb shows a blue rim that fades smoothly into space.
//
// Output is premultiplied: colour adds the scattered light, alpha dims what
// lies behind by the air's transmittance.

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) world_position: vec4<f32>,
    @location(1) world_normal: vec3<f32>,
};

struct Atmosphere {
    // Rayleigh colour (relative scattering per channel, linear).
    color: vec4<f32>,
    // Camera position in world space; w = shell radius.
    camera: vec4<f32>,
    // x: strength (air column), y: unused, z: sun-side bias, w: twilight.
    params: vec4<f32>,
    // Direction toward the sun (world space); w = scale height (radii).
    sun: vec4<f32>,
};

@group(3) @binding(0) var<uniform> atmo: Atmosphere;

const PI: f32 = 3.14159265;
const STEPS: i32 = 16;
const SUN_STEPS: i32 = 4;
// Brightness of sunlight in the shader's units (matches the globe's lit
// surface, about 1).
const SUN: f32 = 9.0;

// Distances along `ray` from `o` to a sphere of radius `r` (x near, y far);
// x > y when missed.
fn sphere(o: vec3<f32>, ray: vec3<f32>, r: f32) -> vec2<f32> {
    let b = dot(o, ray);
    let c = dot(o, o) - r * r;
    let disc = b * b - c;
    if (disc < 0.0) {
        return vec2<f32>(1.0, -1.0);
    }
    let q = sqrt(disc);
    return vec2<f32>(-b - q, -b + q);
}

fn density(p: vec3<f32>, h: f32) -> f32 {
    return exp(-max(length(p) - 1.0, 0.0) / h);
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let cam = atmo.camera.xyz;
    let ray = normalize(in.world_position.xyz - cam);
    let shell = atmo.camera.w;
    let h = max(atmo.sun.w, 1e-4);
    let s = normalize(atmo.sun.xyz);

    // The ray's stretch of air: inside the shell, in front of the camera,
    // and short of the ground.
    let air = sphere(cam, ray, shell);
    if (air.x > air.y || air.y < 0.0) {
        discard;
    }
    let ground = sphere(cam, ray, 1.0);
    var t0 = max(air.x, 0.0);
    var t1 = air.y;
    if (ground.x <= ground.y && ground.x > 0.0) {
        t1 = min(t1, ground.x);
    }
    if (t1 <= t0) {
        discard;
    }

    // Vertical optical depth at the surface: blue about 0.3 per unit
    // strength, scaled by the relative Rayleigh colour; Mie much smaller.
    let rel = atmo.color.rgb / max(max(atmo.color.r, atmo.color.g), atmo.color.b);
    let beta_r = rel * rel * 0.30 * atmo.params.x / h;
    let beta_m = vec3<f32>(0.035 * atmo.params.x / h);
    let extinct = beta_r + beta_m * 1.1;

    // Phase functions: Rayleigh, and Henyey–Greenstein for the haze.
    let mu = dot(ray, s);
    let phase_r = 3.0 / (16.0 * PI) * (1.0 + mu * mu);
    let g = 0.76;
    let phase_m = (1.0 - g * g) / (4.0 * PI * pow(1.0 + g * g - 2.0 * g * mu, 1.5));

    let ds = (t1 - t0) / f32(STEPS);
    var view_depth = 0.0;
    var light = vec3<f32>(0.0);
    for (var i = 0; i < STEPS; i = i + 1) {
        let p = cam + ray * (t0 + (f32(i) + 0.5) * ds);
        let d = density(p, h) * ds;
        view_depth += 0.5 * d;
        // Sunlight at p: shadowed by the planet, else dimmed by the air
        // along the way (a few samples out to the shell).
        let toward_sun = sphere(p, s, 1.0);
        let shadow = toward_sun.x <= toward_sun.y && toward_sun.x > 0.0;
        if (!shadow) {
            let out = sphere(p, s, shell).y;
            let sds = out / f32(SUN_STEPS);
            var sun_depth = 0.0;
            for (var j = 0; j < SUN_STEPS; j = j + 1) {
                sun_depth += density(p + s * (f32(j) + 0.5) * sds, h) * sds;
            }
            let tr = exp(-extinct * (view_depth + sun_depth));
            light += tr * d * (beta_r * phase_r + beta_m * phase_m);
        }
        view_depth += 0.5 * d;
    }
    let transmit = exp(-extinct * view_depth);

    // Without a real sun (lit mode), keep a soft glow on the night side too.
    let fill = (1.0 - atmo.params.z) * 0.3 * (1.0 - transmit) * rel;
    // A touch more red in the twilight band, scaled by the twilight knob.
    let tw = atmo.params.w * 0.5 * light.r * vec3<f32>(1.0, 0.4, 0.15);
    let rgb = (light * SUN + fill + tw) * mix(1.0, 0.85, atmo.params.z);
    let a = 1.0 - dot(transmit, vec3<f32>(0.2126, 0.7152, 0.0722));
    return vec4<f32>(rgb, clamp(a, 0.0, 1.0));
}
