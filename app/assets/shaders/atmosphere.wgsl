// Atmosphere shell: the sky, single scattering ray-marched per pixel
// (air.wgsl, prepended). Only rays that miss the planet: the ground's own
// shader (globe.wgsl) dims and lights each pixel by the air in front of
// it, so haze over the ground isn't counted twice.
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
    // x: strength (air column), y: dust optical depth, z: sun-side bias,
    // w: twilight.
    params: vec4<f32>,
    // Direction toward the sun (world space); w = scale height (radii).
    sun: vec4<f32>,
};

@group(3) @binding(0) var<uniform> atmo: Atmosphere;

const STEPS: i32 = 16;
// How far inside the unit sphere a ray must reach before the sky leaves it
// to the ground, radii (~1.3 km): more than the meshes' chord sag and the
// sea and relief offsets at the limb.
const LIMB_SLACK: f32 = 2e-4;
// Brightness of sunlight in the shader's units (matches the globe's lit
// surface, about 1).
const SUN: f32 = 9.0;

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    let cam = atmo.camera.xyz;
    let ray = normalize(in.world_position.xyz - cam);
    let shell = atmo.camera.w;
    // Drawn double-sided (effects.rs): the near side from outside the
    // shell, the far side from inside it.
    if (front != (length(cam) > shell)) {
        discard;
    }
    let air = air_make(normalize(atmo.sun.xyz), atmo.sun.w, shell, atmo.color.rgb, atmo.params.x, atmo.params.y);
    // The ray's stretch of air: inside the shell and in front of the
    // camera; rays that reach the ground are the globe's.
    let span = air_sphere(cam, ray, shell);
    if (span.x > span.y || span.y < 0.0) {
        discard;
    }
    // From outside the shell (front faces), rays that clearly hit the planet
    // are the ground's (so haze isn't counted twice), while grazing rays
    // within LIMB_SLACK still draw to fill faceted chord-sag slivers
    // (DESIGN 24). From inside the shell (back faces behind the planet), the
    // hardware depth test already hides this behind all opaque ground, so
    // skipping the core discard lets horizon haze fill any grazing terrain
    // gap (DESIGN 24's dark wedge in dusk-land-lowest) instead of leaving
    // black space.
    if (front) {
        let core = air_sphere(cam, ray, 1.0 - LIMB_SLACK);
        if (core.x <= core.y && core.y > 0.0) {
            discard;
        }
    }
    let ground = air_sphere(cam, ray, 1.0);
    let t0 = max(span.x, 0.0);
    var t1 = span.y;
    let hits_ground = ground.x <= ground.y && ground.x > 0.0;
    if (hits_ground) {
        t1 = min(t1, ground.x);
    }
    if (t1 <= t0) {
        discard;
    }
    let sc = air_scatter(air, cam, ray, t0, t1, STEPS);
    let rel = atmo.color.rgb / max(max(atmo.color.r, atmo.color.g), atmo.color.b);
    // Without a real sun (lit mode), keep a soft glow on the night side too.
    let fill = (1.0 - atmo.params.z) * 0.3 * (1.0 - sc.transmit) * rel;
    // A touch more red in the twilight band, scaled by the twilight knob.
    let tw = atmo.params.w * 0.5 * sc.light.r * vec3<f32>(1.0, 0.4, 0.15);
    let rgb = (sc.light * SUN + fill + tw) * mix(1.0, 0.85, atmo.params.z);
    var a = 1.0 - dot(sc.transmit, vec3<f32>(0.2126, 0.7152, 0.0722));
    // A bright sky hides the stars behind it (the eye adapts to it): the
    // brighter the scattered light, the more it covers what lies behind.
    // From space the thin limb barely changes; from the ground by day the
    // stars are gone.
    let sky = dot(rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
    a = max(a, smoothstep(0.02, 0.25, sky));
    // Below the horizon from inside the shell (a grazing terrain gap), keep
    // alpha opaque so background stars never poke through the planet.
    if (!front && hits_ground) {
        a = 1.0;
    }
    return vec4<f32>(rgb, clamp(a, 0.0, 1.0));
}
