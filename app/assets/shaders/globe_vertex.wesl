// Globe vertices from per-cell data on the GPU.
//
// The render mesh is static: each vertex carries only its direction on the
// unit sphere, the three simulation cells it lies among and their weights.
// Everything that changes lives per cell in one storage buffer holding up
// to five keyframes (see app/src/prep.rs, `pack_cells`, for the record
// layout, and app/src/smooth.rs for the keyframes). Each vertex gathers its
// three cells in the four keyframes being blended, mixes them with the
// minimum-jerk weights, and places itself at the current relief scale, so
// the CPU uploads data once per keyframe and a few numbers per frame.

import bevy_pbr::render::mesh_functions;
import bevy_pbr::render::view_transformations::position_world_to_clip;

// The coast's constants (app/src/shore.rs, `wgsl_consts`), put in here.
// @shore-consts

// Must match the fragment shader's `Globe` and `effects::GlobeUniform`.
struct Globe {
    sun: vec4<f32>,
    camera: vec4<f32>,
    params: vec4<f32>,
    detail: vec4<f32>,
    // Keyframe slots j − 2 … j + 1 and their weights.
    slots: vec4<u32>,
    weights: vec4<f32>,
    // x: relief scale, radii per metre; y: 0 globe … 1 flat map; z: map
    // relief, 1 raised … 0 flat (Shift+M); w: this
    // copy's offset on the map, radians.
    relief: vec4<f32>,
    // x: cells per slot.
    cells: vec4<u32>,
    // Player effects and brush ring (interact.rs); impacts: xyz direction,
    // w seconds since landing; impact_info: x size (radii), y comet,
    // z plume; cursor: xyz direction, w radius; cursor_params: x ring
    // opacity, y +1 raise / −1 lower, z time (s), w ring colour (0 plain,
    // 1 cull, 2 carry, 3 fire).
    impacts: array<vec4<f32>, 8>,
    impact_info: array<vec4<f32>, 8>,
    cursor: vec4<f32>,
    cursor_params: vec4<f32>,
    // The focus patch's square (patchview.rs): xyz centre direction, w half
    // its width in radians on the tangent plane (0 = no patch). The globe
    // leaves that square to the patch's own mesh.
    focus: vec4<f32>,
    // The near-field terrain's square (nearfield.rs), as the fragment
    // shader's: anchor direction, and the square on its tangent plane.
    near: vec4<f32>,
    near_box: vec4<f32>,
    // The air for haze over the ground (effects.rs GlobeUniform::air): x
    // column, y dust depth, z scale height, w shell (0 = none); air_color
    // rgb Rayleigh colour, w twilight.
    air: vec4<f32>,
    air_color: vec4<f32>,
};

@group(3) @binding(0) var<uniform> g: Globe;
@group(3) @binding(1) var<storage, read> cell_data: array<u32>;
// The focus patch drawn as part of the near field (patchview.rs, overlay):
// per patch mesh node, x the near field's detail at the cut (m), y what the
// patch has changed since its seed (m), zw the gradient of their sum (m per
// radian along the patch's east and north); mip levels hold it smoothed.
@if(PATCH_OVERLAY)
@group(3) @binding(2) var patch_relief: texture_2d<f32>;
// The relief published before, which the new one morphs from (near.y).
@if(PATCH_OVERLAY)
@group(3) @binding(7) var patch_relief_prev: texture_2d<f32>;

// The relief at `uv`, bilinear in mip level `l`.
@if(PATCH_OVERLAY)
fn relief_level(tex: texture_2d<f32>, uv: vec2<f32>, l: i32) -> vec4<f32> {
    let dim = vec2<i32>(textureDimensions(tex, l));
    let p = clamp(uv, vec2<f32>(0.0), vec2<f32>(1.0)) * vec2<f32>(dim - 1);
    let i = vec2<i32>(floor(p));
    let f = p - floor(p);
    let j = min(i + 1, dim - 1);
    let a = mix(textureLoad(tex, i, l), textureLoad(tex, vec2<i32>(j.x, i.y), l), f.x);
    let b = mix(textureLoad(tex, vec2<i32>(i.x, j.y), l), textureLoad(tex, j, l), f.x);
    return mix(a, b, f.y);
}

// The relief smoothed to mip level `lod` (fractional: two levels blended).
@if(PATCH_OVERLAY)
fn relief_of(tex: texture_2d<f32>, uv: vec2<f32>, lod: f32) -> vec4<f32> {
    let top = f32(textureNumLevels(tex) - 1u);
    let l = clamp(lod, 0.0, top);
    let l0 = i32(floor(l));
    let l1 = min(l0 + 1, i32(top));
    return mix(relief_level(tex, uv, l0), relief_level(tex, uv, l1), l - floor(l));
}

// The relief shown: the one published before morphing into the latest.
@if(PATCH_OVERLAY)
fn relief_at(uv: vec2<f32>, lod: f32) -> vec4<f32> {
    let now = relief_of(patch_relief, uv, lod);
    if (g.near.y >= 1.0) {
        return now;
    }
    return mix(relief_of(patch_relief_prev, uv, lod), now, g.near.y);
}

// And its ground (patchtex.rs `Surface::ground`): per node the composition
// words A, B, C (as the cells' words 9-11) as differences from the patch's
// mean (+ 0.5), then its colour relative to the patch's mean (rgb / 2) and
// its plant cover, each unorm8x4. With the one published before, which it
// morphs from as the relief does.
@if(PATCH_OVERLAY)
@group(3) @binding(8) var patch_ground: texture_2d<u32>;
@if(PATCH_OVERLAY)
@group(3) @binding(9) var patch_ground_prev: texture_2d<u32>;

@if(PATCH_OVERLAY)
struct PatchGround {
    a: vec4<f32>,
    b: vec4<f32>,
    c: vec4<f32>,
    e: vec4<f32>,
};

@if(PATCH_OVERLAY)
fn ground_texel(tex: texture_2d<u32>, i: vec2<i32>, l: i32) -> PatchGround {
    let t = textureLoad(tex, i, l);
    return PatchGround(unpack4x8unorm(t.x), unpack4x8unorm(t.y), unpack4x8unorm(t.z), unpack4x8unorm(t.w));
}

@if(PATCH_OVERLAY)
fn ground_mix(p: PatchGround, q: PatchGround, t: f32) -> PatchGround {
    return PatchGround(mix(p.a, q.a, t), mix(p.b, q.b, t), mix(p.c, q.c, t), mix(p.e, q.e, t));
}

// The ground at `uv`, bilinear in mip level `l`.
@if(PATCH_OVERLAY)
fn ground_level(tex: texture_2d<u32>, uv: vec2<f32>, l: i32) -> PatchGround {
    let dim = vec2<i32>(textureDimensions(tex, l));
    let p = clamp(uv, vec2<f32>(0.0), vec2<f32>(1.0)) * vec2<f32>(dim - 1);
    let i = vec2<i32>(floor(p));
    let f = p - floor(p);
    let j = min(i + 1, dim - 1);
    let a = ground_mix(ground_texel(tex, i, l), ground_texel(tex, vec2<i32>(j.x, i.y), l), f.x);
    let b = ground_mix(ground_texel(tex, vec2<i32>(i.x, j.y), l), ground_texel(tex, j, l), f.x);
    return ground_mix(a, b, f.y);
}

// The ground smoothed to mip level `lod` (fractional: two levels blended).
@if(PATCH_OVERLAY)
fn ground_of(tex: texture_2d<u32>, uv: vec2<f32>, lod: f32) -> PatchGround {
    let top = f32(textureNumLevels(tex) - 1u);
    let l = clamp(lod, 0.0, top);
    let l0 = i32(floor(l));
    let l1 = min(l0 + 1, i32(top));
    return ground_mix(ground_level(tex, uv, l0), ground_level(tex, uv, l1), l - floor(l));
}

// The ground shown: the one published before morphing into the latest.
@if(PATCH_OVERLAY)
fn ground_at(uv: vec2<f32>, lod: f32) -> PatchGround {
    let now = ground_of(patch_ground, uv, lod);
    if (g.near.y >= 1.0) {
        return now;
    }
    return ground_mix(ground_of(patch_ground_prev, uv, lod), now, g.near.y);
}

const WORDS: u32 = 14u;

// The close-up coast (app/src/shore.rs, which has the same functions in
// Rust): the coast height `s` (m, signed) is the cells' code as metres plus
// the globe's coast noise, so its zero line is the coast the globe paints.
// The surface is the cells' height eased to sea level as `s` falls to 0
// (a gently rising plain where the noise draws land over cells at sea, a
// depth at sea), plus the sub-cell detail faded in around the coast, plus
// the patch's change since its seed. Land is where that surface is above
// sea level, so the paint and the geometry agree.

// The coast height, m (`shore::coast_height`), for the cells' blended code
// and coast noise amplitude (`shore::cell_noise_amp`); the noise only on
// the terrain layer, as the fragment shader's.
fn coast_height(code: f32, amp: f32, noise: f32) -> f32 {
    let n = select(0.0, noise, g.params.x > 0.5);
    return (code - 0.5 + amp * n) * 12000.0;
}

// The base surface, m (`shore::base`).
fn coast_base(floored: f32, s: f32) -> f32 {
    if (s < 0.0) {
        return s;
    }
    return max(floored * smoothstep(0.0, COAST_EASE_M, s), min(s * COAST_PLAIN_RISE, COAST_PLAIN_MAX_M));
}

// The detail's share at the coast (`shore::gate`).
fn coast_gate(s: f32) -> f32 {
    return smoothstep(-COAST_GATE_M, COAST_GATE_M, s);
}

// Well inland, pits below sea level stay dry land (`shore::is_land`):
// the height drawn (the sea surface over sea) ...
fn coast_draw(f: f32, s: f32) -> f32 {
    return mix(max(f, 0.0), f, smoothstep(COAST_EASE_M, 2.0 * COAST_EASE_M, s));
}

// ... and the height code the fragment shader draws the coast and colours
// by.
fn coast_code(f: f32, s: f32) -> f32 {
    let fl = mix(f, max(f, 1.0), smoothstep(COAST_EASE_M, 2.0 * COAST_EASE_M, s));
    return 0.5 + 0.5 * clamp(fl / 6000.0, -1.0, 1.0);
}

struct Vertex {
    @builtin(instance_index) instance_index: u32,
    @location(0) dir: vec3<f32>,
    @location(1) cells: vec3<u32>,
    @location(2) cell_weights: vec3<f32>,
    // Longitude shift on the flat map for triangles split at the date line.
    @location(3) lon_shift: f32,
    // Near-field terrain only (nearfield.rs): fractal detail below the
    // cells, x height m, yz slope east and north in metres per radian.
    // w: the globe's coast noise there.
    @if(NEAR_FIELD)
    @location(4) detail: vec4<f32>,
    // What the previous near-field mesh showed here: a new mesh morphs from
    // it (near.y, 0 … 1 over 0.6 s), so rebuilds don't pop.
    @if(NEAR_FIELD)
    @location(5) detail_from: vec4<f32>,
    // The focus patch overlay only: where the vertex lies on the patch, and
    // the globe's coast noise there (`shore::vertex_noise`).
    @if(PATCH_OVERLAY)
    @location(4) uv: vec2<f32>,
    @if(PATCH_OVERLAY)
    @location(6) coast_noise: f32,
};

// Must match the fragment shader's input.
struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) world_position: vec4<f32>,
    @location(1) world_normal: vec3<f32>,
    @location(2) coast_a: vec2<f32>,
    @location(3) coast_b: vec2<f32>,
    @location(5) color: vec4<f32>,
    // Plant cover, canopy, sea bloom, lights.
    @location(6) life: vec4<f32>,
    // Direction on the sphere (Bevy axes): lighting and detail stay in
    // sphere space on the flat map too.
    @location(7) sphere_up: vec3<f32>,
    // Climate: wind east and north (0.5 = calm, ±25 m/s), rain (log), and
    // temperature (−40…40 °C), for the weather and waves.
    @location(8) climate: vec4<f32>,
    // What the ground is made of (prep.rs words 9–12, sim::ground):
    // A quartz, feldspar, clay, carbonate; B mafic, evaporite, iron, its
    // oxidation; C organic carbon, regolith cover, wetness, grain;
    // D ridge, rockiness, age, erosion (the terrain recipe's controls).
    @location(9) ground_a: vec4<f32>,
    @location(10) ground_b: vec4<f32>,
    @location(11) ground_c: vec4<f32>,
    @location(12) ground_d: vec4<f32>,
    // Wildfire activity, 0–1 (word 13).
    @location(13) fire: f32,
};

@vertex
fn vertex(v: Vertex) -> VertexOutput {
    var land = 0.0;       // height above sea, m (zero at sea)
    var code = 0.0;       // height code: 0.5 at the coast, 0 / 1 at ∓6 km
    var grad = vec3<f32>(0.0);
    var rgb = vec3<f32>(0.0);
    var glow = 0.0;
    var coast = vec4<f32>(0.0);
    var life = vec4<f32>(0.0);
    var climate = vec4<f32>(0.0);
    var ground_a = vec4<f32>(0.0);
    var ground_b = vec4<f32>(0.0);
    var ground_c = vec4<f32>(0.0);
    var ground_d = vec4<f32>(0.0);
    var fire = 0.0;
    // The coast noise's amplitude (word 13's top 16 bits).
    var amp = 0.0;
    let n = g.cells.x;
    for (var c = 0u; c < 3u; c = c + 1u) {
        let cell = v.cells[c];
        let wc = v.cell_weights[c];
        for (var s = 0u; s < 4u; s = s + 1u) {
            let w = wc * g.weights[s];
            if (w == 0.0) {
                continue;
            }
            let base = (g.slots[s] * n + cell) * WORDS;
            let e = bitcast<f32>(cell_data[base]);
            land += w * max(e, 0.0);
            code += w * (0.5 + 0.5 * clamp(e / 6000.0, -1.0, 1.0));
            grad += w * vec3<f32>(
                bitcast<f32>(cell_data[base + 1u]),
                bitcast<f32>(cell_data[base + 2u]),
                bitcast<f32>(cell_data[base + 3u]),
            );
            let rg = unpack2x16unorm(cell_data[base + 4u]);
            let b_glow = unpack2x16unorm(cell_data[base + 5u]);
            rgb += w * vec3<f32>(rg, b_glow.x);
            glow += w * b_glow.y;
            coast += w * unpack4x8unorm(cell_data[base + 6u]);
            life += w * unpack4x8unorm(cell_data[base + 7u]);
            climate += w * unpack4x8unorm(cell_data[base + 8u]);
            ground_a += w * unpack4x8unorm(cell_data[base + 9u]);
            ground_b += w * unpack4x8unorm(cell_data[base + 10u]);
            ground_c += w * unpack4x8unorm(cell_data[base + 11u]);
            ground_d += w * unpack4x8unorm(cell_data[base + 12u]);
            let w13 = cell_data[base + 13u];
            fire += w * unpack4x8unorm(w13).x;
            // Only close up (the globe paints its coast per pixel).
            @if(NEAR_FIELD) {
                amp += w * f32(w13 >> 16u) * COAST_NOISE_AMP_SCALE;
            }
            @if(PATCH_OVERLAY) {
                amp += w * f32(w13 >> 16u) * COAST_NOISE_AMP_SCALE;
            }
        }
    }

    // Down to sea level at the coast: `land` blends the cells' heights
    // floored at sea level, so between a highland cell and a deep-sea cell
    // it stayed hundreds of metres up right to the shore and over the sea
    // beside it. Ease it to 0 as the blended height (the height code, as
    // the fragment shader's coastline uses) falls to sea level over its
    // last 300 m. The near field and the patch ease on the coast height
    // instead (`coast_base`), which also has the coast noise.
    let floored = land;
    land *= smoothstep(0.5, 0.5 + 0.5 * COAST_EASE_M / 6000.0, code);
    // The height code the fragment shader draws by: the cells' here, the
    // close-up surface's on the near field and the patch.
    var shown_code = code;

    // Sub-cell detail (near field, patch) at its share of the relief scale
    // (detail.w; camera.rs `detail_share`): the cells' heights carry the
    // full scale, finer shapes less of it close to the ground.
    let fine = select(1.0, g.detail.w, g.detail.w > 0.0);
    // Near-field terrain: the fractal detail on land, eased in from the
    // coast so the shore stays where the cells put it.
    @if(NEAR_FIELD) {
        let up0 = normalize(v.dir);
        let e0 = normalize(cross(vec3<f32>(0.0, 1.0, 0.0), up0) + vec3<f32>(1e-5, 0.0, 0.0));
        let n0 = cross(up0, e0);
        let det = mix(v.detail_from, v.detail, g.near.y);
        let s = coast_height(code, amp, det.w);
        let on = coast_gate(s);
        let f = coast_base(floored, s) + det.x * on * fine;
        land = coast_draw(f, s);
        shown_code = coast_code(f, s);
        grad += (e0 * det.y + n0 * det.z) * on * fine;
    }
    // The focus patch: its relief over the same blend, the same way.
    // Smoothed to about the near field's own resolution (near.x, its finest
    // vertex spacing in radians; focus.w is minus the patch's half width):
    // one level finer inside, easing to the same at the rim, so the patch
    // shows the near field's scale of detail plus what it carved, and both
    // refine together as the camera descends.
    @if(PATCH_OVERLAY) {
        let node = 2.0 * -g.focus.w / f32(textureDimensions(patch_relief, 0).x - 1u);
        let rim = max(abs(v.uv.x - 0.5), abs(v.uv.y - 0.5)) * 2.0;
        let at_rim = log2(max(g.near.x / node, 1.0));
        let lod = mix(at_rim - 1.0, at_rim, smoothstep(0.6, 0.87, rim));
        let r = relief_at(v.uv, lod);
        let s = coast_height(code, amp, v.coast_noise);
        let on_land = coast_gate(s);
        // The near field's detail faded at the coast, and the patch's own
        // change, over the live cells (`shore`).
        let f = coast_base(floored, s) + (r.x * on_land + r.y) * fine;
        land = coast_draw(f, s);
        shown_code = coast_code(f, s);
        let pc = normalize(g.focus.xyz);
        let pe = normalize(cross(vec3<f32>(0.0, 1.0, 0.0), pc));
        let pn = cross(pc, pe);
        grad += (pe * r.z + pn * r.w) * on_land * fine;
        // The patch's own ground as variation on the cells' (the cells stay
        // the truth on average), in the same words, easing out toward the
        // rim (where the overlay fades out over the near field). Its real
        // heights carry its valleys, so the shader's faked age and erosion
        // (word D's z, w) go to 0 inside.
        let pg = ground_at(v.uv, lod);
        let w = 1.0 - smoothstep(0.6, 0.87, rim);
        let on = w * on_land;
        ground_a = clamp(ground_a + (pg.a - 0.5) * on, vec4<f32>(0.0), vec4<f32>(1.0));
        ground_b = clamp(ground_b + (pg.b - 0.5) * on, vec4<f32>(0.0), vec4<f32>(1.0));
        ground_c = clamp(ground_c + (pg.c - 0.5) * on, vec4<f32>(0.0), vec4<f32>(1.0));
        ground_d = vec4<f32>(ground_d.xy, ground_d.zw * (1.0 - w));
        // Its colour relative to its mean, on bare ground (plants keep the
        // lineages' colour), and its plant cover.
        let bare = 1.0 - 0.8 * clamp(pg.e.a, 0.0, 1.0);
        rgb *= mix(vec3<f32>(1.0), pg.e.rgb * 2.0, on * bare);
        life.x = mix(life.x, pg.e.a, on);
    }

    let k = g.relief.x;
    // On the map, relief can be switched off (relief.z: 1 raised … 0 flat).
    let k_map = k * g.relief.z;
    let up = normalize(v.dir);
    let world_from_local = mesh_functions::get_world_from_local(v.instance_index);
    var out: VertexOutput;
    // On the flat map: x longitude (plus this vertex's date-line shift and
    // this copy's offset), y latitude, relief standing up out of the plane.
    let lon = atan2(-up.z, up.x);
    let lat = asin(clamp(up.y, -1.0, 1.0));
    let x = lon + v.lon_shift + g.relief.w;
    let on_sphere = up * (1.0 + k * land);
    let on_map = vec3<f32>(x, lat, k_map * land);
    let local = mix(on_sphere, on_map, g.relief.y);
    out.world_position = mesh_functions::mesh_position_local_to_world(world_from_local, vec4<f32>(local, 1.0));
    out.sphere_up = up;
    out.position = position_world_to_clip(out.world_position.xyz);
    // Tilt the radial normal by the height gradient at this relief scale.
    let along = grad - up * dot(grad, up);
    let k_n = mix(k, k_map, g.relief.y);
    out.world_normal = mesh_functions::mesh_normal_local_to_world(normalize(up - k_n * along), v.instance_index);
    out.color = vec4<f32>(rgb, shown_code);
    out.coast_a = coast.xy;
    // Ice-coast weight minus volcanic glow: the fragment shader reads
    // positive as ice, negative as glow.
    out.coast_b = vec2<f32>(coast.z, max(coast.w, 0.0) - clamp(glow, 0.0, 1.0));
    out.life = clamp(life, vec4<f32>(0.0), vec4<f32>(1.0));
    out.climate = climate;
    out.ground_a = ground_a;
    out.ground_b = ground_b;
    out.ground_c = ground_c;
    out.ground_d = ground_d;
    out.fire = fire;
    return out;
}
