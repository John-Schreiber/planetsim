// Volcanic glow on the night side: arc volcanoes, hotspots, flood basalts
// and fresh impact melt. Drawn additively over the globe; the vertex
// colour's red channel carries the glow (0–1). Values above 1 feed bloom.

// noise.wgsl is prepended when the app starts (effects::register_shaders).

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) world_position: vec4<f32>,
    @location(1) world_normal: vec3<f32>,
    @location(5) color: vec4<f32>,
};

struct Glow {
    // Direction toward the sun (world space).
    sun: vec4<f32>,
    // x: brightness, y: 1 with a real sun, 0 without.
    params: vec4<f32>,
};

@group(3) @binding(0) var<uniform> glow: Glow;

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    // Radial direction: smoother than the terrain normal for day/night.
    let up = normalize(in.world_position.xyz);
    let mu = dot(up, normalize(glow.sun.xyz));
    let night = (1.0 - smoothstep(-0.12, 0.04, mu)) * glow.params.y;
    // Break cell-shaped patches into lava fields and vents: two octaves
    // of noise, thresholded harder where the glow is weak.
    let q = up * 180.0;
    let field = 0.65 * vnoise(q) + 0.35 * vnoise(q * 2.7 + vec3<f32>(5.2));
    let raw = clamp(in.color.r, 0.0, 1.0);
    let g = raw * smoothstep(0.75 - 0.4 * raw, 0.95 - 0.3 * raw, field);
    // Dull red at the fringe, yellow-white where it is hottest.
    let lava = vec3<f32>(1.0, 0.30, 0.05) * g + vec3<f32>(1.0, 0.75, 0.4) * g * g * g;
    return vec4<f32>(lava * glow.params.x * night, 0.0);
}
