// Atmosphere shell: a rim glow that brightens toward the limb, where the
// line of sight crosses the most air. Strength follows surface pressure.
// With a real sun the night limb fades out and a reddened twilight band runs
// along the terminator, where sunlight crosses the longest path of air.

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
    // x: strength, y: rim sharpness, z: sun-side bias, w: twilight strength.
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
    let s = normalize(atmo.sun.xyz);
    let rim = pow(1.0 - clamp(dot(n, v), 0.0, 1.0), atmo.params.y);

    // Height of the sun above this point's horizon (−1 … 1).
    let mu = dot(n, s);
    // Day side glows; the glow fades through twilight into night.
    let day = smoothstep(-0.25, 0.35, mu);
    let light = mix(1.0, day, atmo.params.z);
    let sky = atmo.color.rgb * rim * atmo.params.x * light;

    // Twilight: a band either side of the terminator, reddened because the
    // light crossed so much air. Strongest just on the day side.
    let band = exp(-pow((mu - 0.03) / 0.07, 2.0));
    let dusk = vec3<f32>(1.0, 0.45, 0.18) * band * atmo.params.w * (0.2 + 1.6 * rim);

    let rgb = sky + dusk;
    let a = clamp(max(max(rgb.r, rgb.g), rgb.b), 0.0, 1.0);
    return vec4<f32>(rgb / max(a, 1e-4), a);
}
