// Atmosphere shell: the sky, single + multiple scattering ray-marched per
// pixel (air.wgsl, prepended). Only rays that miss the planet: the ground's own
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
    // Floating origin offset (planet radii, Bevy axes); w unused.
    origin: vec4<f32>,
    // The aurora (aurora.rs, aurora.wgsl): magnetic axis and overall
    // brightness; oxygen, nitrogen, other and storm level; planet radius km,
    // height shift km, layer bottom and top (radii); app time and oval shift;
    // north and south substorms; the oval's table and glow's colours.
    aurora_axis: vec4<f32>,
    aurora_air: vec4<f32>,
    aurora_geo: vec4<f32>,
    aurora_time: vec4<f32>,
    aurora_north: vec4<f32>,
    aurora_south: vec4<f32>,
    // The oval's table by local time and the broad glow's colours by height.
    aurora_tab: array<vec4<f32>, AURORA_TABLE_N>,
    aurora_lut: array<vec4<f32>, AURORA_LUT_N>,
};

@group(3) @binding(0) var<uniform> atmo: Atmosphere;

const STEPS: i32 = 16;
@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    let cam = atmo.camera.xyz;
    let cam_world = cam - atmo.origin.xyz;
    let ray = normalize(in.world_position.xyz - cam_world);
    // A pixel's angle, for the aurora's rays (derivatives need uniform flow).
    let pixel_angle = length(dpdx(ray)) + length(dpdy(ray));
    let shell = atmo.camera.w;
    // Only the far side of the sky's mesh, which lies beyond all terrain
    // (effects.rs): the depth test then hides the sky behind the ground, and
    // exaggerated mountains are never painted over at the horizon.
    if (front) {
        discard;
    }
    let air = air_make(normalize(atmo.sun.xyz), atmo.sun.w, shell, atmo.color.rgb, atmo.params.x, atmo.params.y);
    // The ray's stretch of air: inside the shell and in front of the
    // camera; rays that reach the ground are the globe's.
    let span = air_sphere(cam, ray, shell);
    if (span.x > span.y || span.y < 0.0) {
        discard;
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
    let rgb = air_tint(sc, atmo.color.rgb, atmo.params.z, atmo.params.w, atmo.params.z);
    var a = 1.0 - dot(sc.transmit, vec3<f32>(0.2126, 0.7152, 0.0722));
    // A bright sky hides the stars behind it (the eye adapts to it): the
    // brighter the scattered light, the more it covers what lies behind.
    // From space the thin limb barely changes; from the ground by day the
    // stars are gone.
    let sky = dot(rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
    a = max(a, smoothstep(0.02, 0.25, sky));
    // Below the horizon (a gap in the ground's mesh at the limb), keep
    // alpha opaque so background stars never poke through the planet.
    if (hits_ground) {
        a = 1.0;
    }
    // Fade out to space: the air is still dense enough at the shell's top to
    // end in a visible edge. By the lowest point the ray reaches, so it is
    // whole over the ground and gone at the top, from inside or outside.
    let along = max(-dot(cam, ray), 0.0);
    let low = length(cam + ray * along);
    let fade = 1.0 - smoothstep(1.0, shell, low);
    let soft = fade * fade * (3.0 - 2.0 * fade);
    var out = vec4<f32>(rgb, clamp(a, 0.0, 1.0)) * soft;
    // The aurora is emission: added after the shell's edge fade (its curtains
    // lie inside the shell but near its limb they would be faded away), dimmed
    // by the air in between. Rays that reach the ground are the globe's.
    if (!hits_ground) {
        out = vec4<f32>(out.rgb + aurora_light(cam, ray, pixel_angle) * sc.transmit, out.a);
    }
    return out;
}
