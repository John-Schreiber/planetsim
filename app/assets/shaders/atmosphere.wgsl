// Atmosphere shell: a rim glow that brightens toward the limb, where the
// line of sight crosses the most air. Strength follows surface pressure.

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) world_position: vec4<f32>,
    @location(1) world_normal: vec3<f32>,
};

struct Atmosphere {
    // Sky colour (linear RGB).
    color: vec4<f32>,
    // Camera position in world space.
    camera: vec4<f32>,
    // x: strength, y: rim sharpness, z: sun-side bias, w: unused.
    params: vec4<f32>,
    // Direction toward the sun (world space).
    sun: vec4<f32>,
};

// Bevy 0.20 binds materials at group 3 (MATERIAL_BIND_GROUP_INDEX); plain
// WGSL files don't get the #{MATERIAL_BIND_GROUP} substitution.
@group(3) @binding(0) var<uniform> atmo: Atmosphere;

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let n = normalize(in.world_normal);
    let v = normalize(atmo.camera.xyz - in.world_position.xyz);
    let rim = pow(1.0 - clamp(dot(n, v), 0.0, 1.0), atmo.params.y);
    // Day side glows, night side fades.
    let day = clamp(dot(n, normalize(atmo.sun.xyz)) * 0.5 + 0.5, 0.0, 1.0);
    let light = mix(1.0, day, atmo.params.z);
    let a = clamp(rim * atmo.params.x * light, 0.0, 1.0);
    return vec4<f32>(atmo.color.rgb, a);
}
