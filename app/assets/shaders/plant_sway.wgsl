// Plants' wind sway (docs/plants-3d-plan.md §5 and step 7, D6): StandardMaterial's
// vertex stage with each vertex pushed downwind. UV_0 carries the vertex's flex
// (metres: height² / plant height, 0 at the root) and the plant's phase (0–1).
// The bend is a steady lean, a gust field fixed to the ground and drifting
// downwind, and each plant's own flutter at its own rate, so no shared beat.
// The uniform is filled by `plants.rs` (`SwayUniform`), which has the fields.
#import bevy_pbr::{mesh_functions, forward_io::{Vertex, VertexOutput}, view_transformations::position_world_to_clip}

struct PlantSway {
    wind: vec4<f32>,
    axis_u: vec4<f32>,
    axis_v: vec4<f32>,
    k01: vec4<f32>,
    k2: vec4<f32>,
    mixes: vec4<f32>,
}

@group(#{MATERIAL_BIND_GROUP}) @binding(100) var<uniform> sway: PlantSway;

const TAU: f32 = 6.2831853;

@vertex
fn vertex(vertex: Vertex) -> VertexOutput {
    var out: VertexOutput;
    let world_from_local = mesh_functions::get_world_from_local(vertex.instance_index);
    var p = vertex.position;
#ifdef VERTEX_UVS_A
    let r_m = sway.k2.w;
    let lm = p * r_m;
    // Ground-fixed field coordinates (metres, wrapped), less the gusts' drift.
    let f = vec2<f32>(sway.axis_u.w + dot(lm, sway.axis_u.xyz), sway.axis_v.w + dot(lm, sway.axis_v.xyz));
    let g = 0.5 + 0.5 * (sin(dot(sway.k01.xy, f)) + sin(dot(sway.k01.zw, f) + 1.3) + 0.5 * sin(dot(sway.k2.xy, f) + 2.1)) / 2.5;
    let phase = vertex.uv.y;
    let hz = 0.35 + 0.5 * fract(phase * 7.31);
    let flutter = sin(TAU * (hz * sway.k2.z + phase));
    let bend = sway.wind.w * (sway.mixes.x + sway.mixes.y * g + sway.mixes.z * flutter * (0.5 + 0.5 * g));
    p = p + sway.wind.xyz * (vertex.uv.x * bend / r_m);
#endif
    let world_position = mesh_functions::mesh_position_local_to_world(world_from_local, vec4<f32>(p, 1.0));
    out.world_position = world_position;
    out.position = position_world_to_clip(world_position.xyz);
#ifdef VERTEX_NORMALS
    out.world_normal = mesh_functions::mesh_normal_local_to_world(vertex.normal, vertex.instance_index);
#endif
#ifdef VERTEX_UVS_A
    out.uv = vertex.uv;
#endif
#ifdef VERTEX_COLORS
    out.color = vertex.color;
#endif
#ifdef VERTEX_OUTPUT_INSTANCE_INDEX
    out.instance_index = vertex.instance_index;
#endif
    return out;
}
