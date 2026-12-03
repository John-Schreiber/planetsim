// The focus patch's ground (app/src/patchview.rs, patchtex.rs): albedo and
// a surface map (slopes at true scale, roughness, water) baked on the patch
// thread, lit here with the globe's own sun and light model (globe.wgsl),
// so the two match and the patch's relief reads under a low sun.

import bevy_pbr::render::mesh_functions;
import bevy_pbr::render::view_transformations::position_world_to_clip;

struct PatchLight {
    // Toward the sun; w = sun intensity (as the globe's).
    sun: vec4<f32>,
    // Camera position; w = ambient light (as the globe's).
    camera: vec4<f32>,
    // The patch's east (Bevy axes); w = relief exaggeration shown.
    east: vec4<f32>,
    // x: 1 with a real sun (day and night on); y: relief scale, radii per
    // metre.
    flags: vec4<f32>,
};

@group(3) @binding(0) var<uniform> m: PatchLight;
@group(3) @binding(1) var albedo: texture_2d<f32>;
@group(3) @binding(2) var albedo_sampler: sampler;
@group(3) @binding(3) var surface: texture_2d<f32>;
@group(3) @binding(4) var surface_sampler: sampler;
// Heights above sea (m) at the mesh nodes.
@group(3) @binding(5) var height: texture_2d<f32>;

struct Vertex {
    @builtin(instance_index) instance_index: u32,
    // Direction on the unit sphere (Bevy axes).
    @location(0) dir: vec3<f32>,
    @location(1) uv: vec2<f32>,
    // rgb: shade (skirts a little darker); a: 1 ground, 0 skirt.
    @location(2) color: vec4<f32>,
};

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) world_position: vec4<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) color: vec4<f32>,
};

// A hair (about 6 m) above the globe so the patch wins where both meet.
const LIFT: f32 = 0.000001;

// The mesh lies on the bare sphere; the relief is raised here from the
// height map at the shown relief scale, so a new surface uploads only its
// heights and zooming changes one number.
@vertex
fn vertex(v: Vertex) -> VertexOutput {
    let size = vec2<f32>(textureDimensions(height)) - 1.0;
    let node = vec2<i32>(round(v.uv * size));
    let h = textureLoad(height, node, 0).r;
    let r = select(1.0 - LIFT, 1.0 + m.flags.y * h + LIFT, v.color.a > 0.5);
    let world_from_local = mesh_functions::get_world_from_local(v.instance_index);
    var out: VertexOutput;
    out.world_position = mesh_functions::mesh_position_local_to_world(world_from_local, vec4<f32>(normalize(v.dir) * r, 1.0));
    out.position = position_world_to_clip(out.world_position.xyz);
    out.uv = v.uv;
    out.color = v.color;
    return out;
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let p = in.world_position.xyz;
    let up = normalize(p);
    let base = textureSample(albedo, albedo_sampler, in.uv).rgb;
    let su = textureSample(surface, surface_sampler, in.uv);
    // Slopes as shown: true scale times the relief exaggeration.
    let ex = m.east.w;
    let gx = (su.r - 0.5) * 4.0 * ex;
    let gy = (su.g - 0.5) * 4.0 * ex;
    let rough = su.b;
    let water = su.a;
    let east = normalize(m.east.xyz - up * dot(m.east.xyz, up));
    let north = cross(up, east);
    // Skirts (vertex colour below white) are lit as the ground at the edge
    // above them: where the patch's rim stands a little above the near field
    // beyond it, the wall shows as a sliver of ground, not a dark line.
    let n = normalize(up - east * gx - north * gy);
    let s = normalize(m.sun.xyz);
    let v = normalize(m.camera.xyz - p);
    let lambert = max(dot(n, s), 0.0);
    // The globe's soft terminator.
    let wrap = clamp((dot(up, s) + 0.08) / 1.08, 0.0, 1.0);
    let light = m.camera.w + m.sun.w * lambert * smoothstep(0.0, 0.15, wrap);
    // Specular from roughness: a tight glint on still water, a faint sheen
    // on wet ground, next to nothing on dry rock.
    let h = normalize(s + v);
    let ndh = max(dot(n, h), 0.0);
    let shininess = mix(900.0, 6.0, rough);
    let spec = pow(ndh, shininess) * mix(0.5, 0.015, rough) * step(0.0, dot(up, s));
    let fres = 0.02 + 0.98 * pow(1.0 - max(dot(n, v), 0.0), 5.0);
    var rgb = base * in.color.rgb * light + vec3<f32>(1.0, 0.95, 0.85) * spec * m.sun.w;
    // The sky in the water at grazing angles, by day.
    rgb += water * fres * vec3<f32>(0.06, 0.12, 0.22) * smoothstep(-0.05, 0.3, dot(up, s));
    // The rim fades out over the globe and near field, which draw under it
    // outside 0.86 of the half width (patchview.rs HOLE), so their textures
    // cross-fade instead of meeting at a line.
    let e = max(abs(in.uv.x - 0.5), abs(in.uv.y - 0.5)) * 2.0;
    let alpha = 1.0 - smoothstep(0.87, 0.99, e);
    return vec4<f32>(rgb, alpha);
}
