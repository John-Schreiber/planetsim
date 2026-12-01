// Atmosphere shell. Each pixel's glow follows the air along its line of
// sight: the ray's closest approach to the planet's centre tells how deep
// into the air it passes. Off the limb, density falls exponentially with
// height, so the haze thins smoothly to nothing (no hard edge at the shell).
// Over the disc, the haze thickens toward the limb. With a real sun the
// night side fades and a reddened twilight band runs along the terminator.

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) world_position: vec4<f32>,
    @location(1) world_normal: vec3<f32>,
};

struct Atmosphere {
    // Sky colour (linear RGB).
    color: vec4<f32>,
    // Camera position in world space; w = shell radius.
    camera: vec4<f32>,
    // x: strength, y: limb sharpness, z: sun-side bias, w: twilight strength.
    params: vec4<f32>,
    // Direction toward the sun (world space); w = scale height (radii).
    sun: vec4<f32>,
};

// Bevy 0.20 binds materials at group 3 (MATERIAL_BIND_GROUP_INDEX); plain
// WGSL files don't get the #{MATERIAL_BIND_GROUP} substitution.
@group(3) @binding(0) var<uniform> atmo: Atmosphere;

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let cam = atmo.camera.xyz;
    let ray = normalize(in.world_position.xyz - cam);
    // Closest approach of the line of sight to the centre (planet radius 1).
    let along = max(-dot(cam, ray), 0.0);
    let closest = cam + ray * along;
    let d = length(closest);
    let shell = atmo.camera.w;
    let h = max(atmo.sun.w, 1e-4);

    var depth: f32;
    if (d >= 1.0) {
        // Past the limb: thinner the higher the ray passes, gone at the shell.
        depth = exp(-(d - 1.0) / h) * (1.0 - smoothstep(shell - 2.0 * h, shell, d));
    } else {
        // Over the disc: haze thickens toward the limb.
        depth = pow(d, 2.0 * atmo.params.y);
    }

    // Sunlight where the ray meets the air (the limb point, or the surface).
    let s = normalize(atmo.sun.xyz);
    let at = normalize(select(in.world_position.xyz, closest, d >= 1.0));
    let mu = dot(at, s);
    let day = smoothstep(-0.25, 0.35, mu);
    let light = mix(1.0, day, atmo.params.z);
    let sky = atmo.color.rgb * depth * atmo.params.x * light;

    // Twilight, reddened by the long path through air; strongest just on
    // the day side of the terminator.
    let band = exp(-pow((mu - 0.03) / 0.07, 2.0));
    let dusk = vec3<f32>(1.0, 0.45, 0.18) * band * atmo.params.w * (0.15 + 1.2 * depth);

    let rgb = sky + dusk;
    let a = clamp(max(max(rgb.r, rgb.g), rgb.b), 0.0, 1.0);
    return vec4<f32>(rgb / max(a, 1e-4), a);
}
