// Plants' wind sway (docs/plants-3d-plan.md §5 and step 7, D6): StandardMaterial's
// vertex stage with each vertex pushed downwind. UV_0 carries the vertex's flex
// (metres: 0 at the root, its blade's height at the tip, growing as the square of
// the way along) and the plant's phase (0–1). The bend is a steady lean, a gust
// field fixed to the ground and drifting downwind, and each plant's own flutter at
// its own rate, so no shared beat. The uniform is filled by `plants.rs`
// (`SwayUniform`), which has the fields.
//
// WESL, not WGSL: Bevy's own modules are WESL, and a `#import` of them from a .wgsl
// file never resolves (the pipeline waits for ever and the plants don't draw).

import bevy_pbr::render::mesh_functions;
import bevy_pbr::render::forward_io::{Vertex, VertexOutput, decompress_vertex};
import bevy_pbr::render::view_transformations::position_world_to_clip;

struct PlantSway {
    wind: vec4<f32>,
    up: vec4<f32>,
    axis_u: vec4<f32>,
    axis_v: vec4<f32>,
    k01: vec4<f32>,
    k2: vec4<f32>,
    mixes: vec4<f32>,
}

@group(3) @binding(100) var<uniform> sway: PlantSway;

const TAU: f32 = 6.2831853;
// How far a blade's normal turns to the ground's, 0-1.
const UP_NORMAL: f32 = 0.75;

@vertex
fn vertex(vertex_in: Vertex) -> VertexOutput {
    var out: VertexOutput;
    let vertex = decompress_vertex(vertex_in, vertex_in.instance_index);
    let r_m = sway.k2.w;
    let flex = vertex.uv.x;
    let phase = vertex.uv.y;
    let lm = vertex.position * r_m;
    // Ground-fixed field coordinates (metres, wrapped), less the gusts' drift, each
    // plant reading the field up to `mixes.w` metres off its place, so neighbours don't move as one.
    let own = sway.mixes.w * (vec2<f32>(fract(phase * 13.7), fract(phase * 29.3)) - 0.5);
    let f = own + vec2<f32>(sway.axis_u.w + dot(lm, sway.axis_u.xyz), sway.axis_v.w + dot(lm, sway.axis_v.xyz));
    let g = 0.5 + 0.5 * (sin(dot(sway.k01.xy, f)) + sin(dot(sway.k01.zw, f) + 1.3) + 0.5 * sin(dot(sway.k2.xy, f) + 2.1)) / 2.5;
    let hz = 0.35 + 0.5 * fract(phase * 7.31);
    let flutter = sin(TAU * (hz * sway.k2.z + phase));
    let bend = sway.wind.w * (sway.mixes.x + sway.mixes.y * g + sway.mixes.z * flutter * (0.5 + 0.5 * g));
    // Downwind, and down as the blade keeps its length (a parabola's: 2/3 of the bend squared).
    let moved = sway.wind.xyz * bend - sway.up.xyz * (0.667 * bend * bend);
    let p = vertex.position + moved * (flex / r_m);

    let world_from_local = mesh_functions::get_world_from_local(vertex_in.instance_index);
    out.world_position = mesh_functions::mesh_position_local_to_world(world_from_local, vec4<f32>(p, 1.0));
    out.position = position_world_to_clip(out.world_position.xyz);
    // Lit mostly as the ground they stand on: a thin blade passes light through, so its far side
    // isn't black, and a stand keeps the ground's tone. (`double_sided` is off in `plants.rs`, or
    // blades seen from behind would have this normal turned into the ground.)
    let n = normalize(mix(vertex.normal, sway.up.xyz, UP_NORMAL));
    out.world_normal = mesh_functions::mesh_normal_local_to_world(n, vertex_in.instance_index);
    out.uv = vertex.uv;
    out.color = vertex.color;
@if(VERTEX_OUTPUT_INSTANCE_INDEX)
    out.instance_index = vertex_in.instance_index;
    return out;
}
