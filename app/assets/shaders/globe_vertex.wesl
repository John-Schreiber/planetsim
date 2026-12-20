// Globe vertices from per-cell data on the GPU.
//
// Two geometry paths share this vertex shader and emit the exact same
// `VertexOutput` for `globe.wgsl`:
//
// - **CDLOD globe tiles (`@if(GLOBE_TILES)`):** one shared 33×33 grid mesh
//   instanced per visible cube-sphere leaf tile (`tiles.rs`). Each vertex
//   computes its continuous distance+limb morph, projects to the unit sphere
//   via the tangent cube projection, locates its adaptive leaf by Morton key
//   in `space_tree`, and gathers Wendland C2 kernel-weighted keyframes from
//   `cell_data`.
// - **Static refined mesh (`@if(!GLOBE_TILES)`):** used for the flat map,
//   globe↔map blend, and `PLANETSIM_LEGACY_GLOBE=1`. Each vertex carries its
//   unit-sphere direction, three simulation cells and weights, and flat-map
//   longitude shift directly as vertex attributes.

import bevy_pbr::render::mesh_functions;
import bevy_pbr::render::view_transformations::position_world_to_clip;

// Shared constants, structs (`Globe`, `VertexOutput`), and `@group(3)`
// material bindings (app/src/shader_defs.rs + shore.rs + tiles.rs), put in here.
// @globe-vertex-header

// ------------------------------------------------------------ CDLOD tiles

@if(GLOBE_TILES)
struct TileGpu {
    // xyz: (P0_f64 * surface_r - floating_origin_f64) as f32, w: face index 0..5.
    origin_rel: vec4<f32>,
    // xyz: unit-sphere tile centre P0_f64 as f32, w: tile span size (2^-level).
    p0_span: vec4<f32>,
    // xy: tile centre (uc, vc), zw: (s0, t0) = tan((2 * uc/vc - 1) * pi/4).
    uv_st: vec4<f32>,
    // x: morph_start, y: morph_end, z: limb_min, w: limb_ndotv_width.
    morph: vec4<f32>,
    // x: inv_l0 (1 / |Q0|), y: tile ix, z: tile iy, w: level.
    grid_info: vec4<f32>,
    // xyz: integer tile centre in world metres floor(P0_f64 * radius_m), w: 0.
    tile_m_int: vec4<i32>,
    // xyz: sub-metre fractional tile centre, w: planet radius_m.
    tile_m_frac: vec4<f32>,
    // xyz: anchor centre, w: its 1 / |Q0|; xy: its (s0, t0), zw: tile - anchor centre in face uv.
    anchor_p0: vec4<f32>,
    anchor_st: vec4<f32>,
    // xy: the tile centre's face (u, v) in metres modulo 8192, z: metres per face-uv unit.
    tex_origin: vec4<f32>,
};

@if(GLOBE_TILES)
@group(3) @binding(15) var<storage, read> space_tree: array<u32>;
@if(GLOBE_TILES)
@group(3) @binding(16) var<storage, read> tile_data: array<TileGpu>;
@if(GLOBE_TILES)
@group(3) @binding(17) var<storage, read> space_samples: array<vec4<f32>>;

@if(GLOBE_TILES)
fn locate_leaf(face: u32, uv: vec2<f32>) -> u32 {
    let ix = min(u32(clamp(uv.x, 0.0, 1.0) * 65536.0), 65535u);
    let iy = min(u32(clamp(uv.y, 0.0, 1.0) * 65536.0), 65535u);
    let m = spread16(ix) | (spread16(iy) << 1u);
    let b = (face << 12u) | (m >> 20u);
    var lo = space_tree[4u + b * 2u];
    var hi = space_tree[4u + b * 2u + 1u];
    if (lo + 1u >= hi) {
        return lo;
    }
    let morton_off = space_tree[1u];
    while (lo + 1u < hi) {
        let mid = (lo + hi) >> 1u;
        if (space_tree[morton_off + mid] <= m) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    return lo;
}

// `cube_to_sphere(face, uv01)`, the tangent (equiangular) cube-face
// projection, is generated from the one face table (`tiles::wgsl_consts`,
// from `sim_space::cube::FACES`), as is its inverse `sphere_to_cube_uv`.

// ------------------------------------------------------------ focus patch

// Focus patch sampled directly inside CDLOD tiles (DESIGN 31 Phase 6):
// per patch node, x = height delta since seed (m), yz = delta gradient
// (m per radian along patch east and north), w = unused; mip levels hold
// it smoothed so each tile samples at its own continuous `v_spacing`.
@if(GLOBE_TILES)
@group(3) @binding(2) var patch_relief: texture_2d<f32>;
// Previous publish, morphed from via `g.patch_lod.x` (0 … 1).
@if(GLOBE_TILES)
@group(3) @binding(7) var patch_relief_prev: texture_2d<f32>;

// The relief at `uv`, bilinear in mip level `l`.
@if(GLOBE_TILES)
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
@if(GLOBE_TILES)
fn relief_of(tex: texture_2d<f32>, uv: vec2<f32>, lod: f32) -> vec4<f32> {
    let top = f32(textureNumLevels(tex) - 1u);
    let l = clamp(lod, 0.0, top);
    let l0 = i32(floor(l));
    let l1 = min(l0 + 1, i32(top));
    return mix(relief_level(tex, uv, l0), relief_level(tex, uv, l1), l - floor(l));
}

// The relief shown: the one published before morphing into the latest.
@if(GLOBE_TILES)
fn relief_at(uv: vec2<f32>, lod: f32) -> vec4<f32> {
    let now = relief_of(patch_relief, uv, lod);
    if (g.patch_lod.x >= 1.0) {
        return now;
    }
    return mix(relief_of(patch_relief_prev, uv, lod), now, g.patch_lod.x);
}

// And its ground (patchtex.rs `Surface::ground`): per node the composition
// words A, B, C (as the cells' words 9-11) as differences from the patch's
// mean (+ 0.5), then its colour relative to the patch's mean (rgb / 2) and
// its plant cover, each unorm8x4. With the one published before, which it
// morphs from as the relief does.
@if(GLOBE_TILES)
@group(3) @binding(8) var patch_ground: texture_2d<u32>;
@if(GLOBE_TILES)
@group(3) @binding(9) var patch_ground_prev: texture_2d<u32>;

@if(GLOBE_TILES)
struct PatchGround {
    a: vec4<f32>,
    b: vec4<f32>,
    c: vec4<f32>,
    e: vec4<f32>,
};

@if(GLOBE_TILES)
fn ground_texel(tex: texture_2d<u32>, i: vec2<i32>, l: i32) -> PatchGround {
    let t = textureLoad(tex, i, l);
    return PatchGround(unpack4x8unorm(t.x), unpack4x8unorm(t.y), unpack4x8unorm(t.z), unpack4x8unorm(t.w));
}

@if(GLOBE_TILES)
fn ground_mix(p: PatchGround, q: PatchGround, t: f32) -> PatchGround {
    return PatchGround(mix(p.a, q.a, t), mix(p.b, q.b, t), mix(p.c, q.c, t), mix(p.e, q.e, t));
}

// The ground at `uv`, bilinear in mip level `l`.
@if(GLOBE_TILES)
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
@if(GLOBE_TILES)
fn ground_of(tex: texture_2d<u32>, uv: vec2<f32>, lod: f32) -> PatchGround {
    let top = f32(textureNumLevels(tex) - 1u);
    let l = clamp(lod, 0.0, top);
    let l0 = i32(floor(l));
    let l1 = min(l0 + 1, i32(top));
    return ground_mix(ground_level(tex, uv, l0), ground_level(tex, uv, l1), l - floor(l));
}

// The ground shown: the one published before morphing into the latest.
@if(GLOBE_TILES)
fn ground_at(uv: vec2<f32>, lod: f32) -> PatchGround {
    let now = ground_of(patch_ground, uv, lod);
    if (g.patch_lod.x >= 1.0) {
        return now;
    }
    return ground_mix(ground_of(patch_ground_prev, uv, lod), now, g.patch_lod.x);
}

// ------------------------------------------------------------------ coast

// The coast surface (`coast_height` … `coast_code`) is in coast.wgsl,
// shared with the fragment shader.

// ------------------------------------------------------------ cell gather

struct CellSample {
    land: f32,
    code: f32,
    grad: vec3<f32>,
    rgb: vec3<f32>,
    glow: f32,
    coast: vec4<f32>,
    life: vec4<f32>,
    climate: vec4<f32>,
    ground_a: vec4<f32>,
    ground_b: vec4<f32>,
    ground_c: vec4<f32>,
    ground_d: vec4<f32>,
    fire: f32,
    sea_ice: f32,
    amp: f32,
    rough: f32,
    leaf_spacing: f32,
};

fn accum_leaf(cell: u32, wc: f32, acc: ptr<function, CellSample>) {
    if (wc == 0.0) {
        return;
    }
    let n = g.cells.x;
    for (var s = 0u; s < 4u; s = s + 1u) {
        let w = wc * g.weights[s];
        if (w == 0.0) {
            continue;
        }
        let base = (g.slots[s] * n + cell) * CELL_WORDS;
        let e = bitcast<f32>(cell_data[base]);
        (*acc).land += w * max(e, 0.0);
        (*acc).code += w * (0.5 + 0.5 * clamp(e / 6000.0, -1.0, 1.0));
        (*acc).grad += w * vec3<f32>(
            bitcast<f32>(cell_data[base + 1u]),
            bitcast<f32>(cell_data[base + 2u]),
            bitcast<f32>(cell_data[base + 3u]),
        );
        let rg = unpack2x16unorm(cell_data[base + 4u]);
        let b_glow = unpack2x16unorm(cell_data[base + 5u]);
        (*acc).rgb += w * vec3<f32>(rg, b_glow.x);
        (*acc).glow += w * b_glow.y;
        (*acc).coast += w * unpack4x8unorm(cell_data[base + 6u]);
        (*acc).life += w * unpack4x8unorm(cell_data[base + 7u]);
        (*acc).climate += w * unpack4x8unorm(cell_data[base + 8u]);
        (*acc).ground_a += w * unpack4x8unorm(cell_data[base + 9u]);
        (*acc).ground_b += w * unpack4x8unorm(cell_data[base + 10u]);
        (*acc).ground_c += w * unpack4x8unorm(cell_data[base + 11u]);
        (*acc).ground_d += w * unpack4x8unorm(cell_data[base + 12u]);
        let w13 = cell_data[base + 13u];
        let w13_f = unpack4x8unorm(w13);
        (*acc).fire += w * w13_f.x;
        (*acc).sea_ice += w * unpack2x16unorm(cell_data[base + 14u]).x;
        @if(GLOBE_TILES) {
            let rn = w13_f.y;
            (*acc).rough += w * (rn * rn * ROUGH_MAX_M);
            (*acc).amp += w * f32(w13 >> 16u) * COAST_NOISE_AMP_SCALE;
        }
    }
}

@if(!GLOBE_TILES)
fn accum_tri(cells: vec3<u32>, weights: vec3<f32>, scale: f32, acc: ptr<function, CellSample>) {
    if (scale <= 0.0) {
        return;
    }
    for (var c = 0u; c < 3u; c = c + 1u) {
        accum_leaf(cells[c], weights[c] * scale, acc);
    }
}

// Debug (`DEBUG_ID`, `PLANETSIM_DEBUG_ID`): which tile, cube face and leaf this vertex belongs to.
var<private> dbg_tile: u32 = 0u;
var<private> dbg_face: u32 = 0u;
var<private> dbg_leaf: u32 = 0u;
fn dbg_color(k: u32) -> vec3<f32> {
    var h = k * 747796405u + 2891336453u;
    h = ((h >> ((h >> 28u) + 4u)) ^ h) * 277803737u;
    h = (h >> 22u) ^ h;
    return vec3<f32>(f32(h & 255u), f32((h >> 8u) & 255u), f32((h >> 16u) & 255u)) / 255.0 * 0.8 + vec3<f32>(0.1);
}

@if(GLOBE_TILES)
fn accum_space(face: u32, uv: vec2<f32>, up: vec3<f32>, acc: ptr<function, CellSample>) {
    let leaf = locate_leaf(face, uv);
    dbg_leaf = leaf;
    let cand_off_off = space_tree[2u];
    let cand_start = space_tree[3u];
    let c0 = space_tree[cand_off_off + leaf];
    let c1 = space_tree[cand_off_off + leaf + 1u];
    var total = 0.0;
    for (var k = c0; k < c1; k = k + 1u) {
        let j = space_tree[cand_start + k];
        let s = space_samples[j];
        let d = up - s.xyz;
        let q2 = dot(d, d) * (s.w * s.w);
        if (q2 >= 1.0) {
            continue;
        }
        let w = wendland_c2(sqrt(q2));
        total += w;
        (*acc).leaf_spacing += w * (1.0 / (max(s.w, 1e-6) * SPACE_KERNEL_RADIUS));
        accum_leaf(j, w, acc);
    }
    if (total > 0.0) {
        let inv = 1.0 / total;
        (*acc).land *= inv;
        (*acc).code *= inv;
        (*acc).grad *= inv;
        (*acc).rgb *= inv;
        (*acc).glow *= inv;
        (*acc).coast *= inv;
        (*acc).life *= inv;
        (*acc).climate *= inv;
        (*acc).ground_a *= inv;
        (*acc).ground_b *= inv;
        (*acc).ground_c *= inv;
        (*acc).ground_d *= inv;
        (*acc).fire *= inv;
        (*acc).sea_ice *= inv;
        (*acc).rough *= inv;
        (*acc).amp *= inv;
        (*acc).leaf_spacing *= inv;
    } else {
        (*acc).leaf_spacing = 1.0 / (max(space_samples[leaf].w, 1e-6) * SPACE_KERNEL_RADIUS);
        accum_leaf(leaf, 1.0, acc);
    }
}

struct Vertex {
    @builtin(instance_index) instance_index: u32,
    // Under GLOBE_TILES: (gx, gy, 0) integer tile grid coordinates 0..=TILE_QUADS.
    // Otherwise: unit direction on the sphere (Bevy axes).
    @location(0) dir: vec3<f32>,
    @if(!GLOBE_TILES)
    @location(1) cells: vec3<u32>,
    @if(!GLOBE_TILES)
    @location(2) cell_weights: vec3<f32>,
    // Longitude shift on the flat map for triangles split at the date line.
    @if(!GLOBE_TILES)
    @location(3) lon_shift: f32,
};

@vertex
fn vertex(v: Vertex) -> VertexOutput {
    var acc = CellSample(
        0.0,
        0.0,
        vec3<f32>(0.0),
        vec3<f32>(0.0),
        0.0,
        vec4<f32>(0.0),
        vec4<f32>(0.0),
        vec4<f32>(0.0),
        vec4<f32>(0.0),
        vec4<f32>(0.0),
        vec4<f32>(0.0),
        vec4<f32>(0.0),
        0.0,
        0.0,
        0.0,
        0.0, 0.0,
    );
    var up = vec3<f32>(0.0, 1.0, 0.0);
    var v_spacing = 0.0;
    @if(GLOBE_TILES)
    var tile_origin_rel = vec3<f32>(0.0);
    @if(GLOBE_TILES)
    var tile_p0 = vec3<f32>(0.0, 1.0, 0.0);
    @if(GLOBE_TILES)
    var tile_delta_up = vec3<f32>(0.0);
    @if(GLOBE_TILES)
    var tile_m_int = vec3<i32>(0);
    @if(GLOBE_TILES)
    var tile_m_frac = vec4<f32>(0.0, 0.0, 0.0, 6371000.0);
    @if(GLOBE_TILES)
    var tile_tex_uv = vec2<f32>(0.0);

    @if(GLOBE_TILES) {
        let tile_idx = mesh_functions::get_tag(v.instance_index);
        let tile = tile_data[tile_idx];
        let grid = v.dir.xy;
        let step = tile.p0_span.w / f32(TILE_QUADS);
        let duv0 = (grid - vec2<f32>(f32(TILE_QUADS) * 0.5)) * step;
        let face = u32(tile.origin_rel.w + 0.5);
        dbg_tile = tile_idx;
        dbg_face = face;
        let p0 = tile.p0_span.xyz;
        let delta_up0 = cube_to_sphere_delta(face, p0, tile.uv_st.zw, tile.grid_info.x, duv0);
        let up0 = normalize(p0 + delta_up0);

        // Continuous distance+limb morph over the outer 30% of each LOD range,
        // measured in floating-origin world space against the reference surface sphere.
        let cam_world = g.camera.xyz - g.origin.xyz;
        let surf_r = 1.0 + g.origin.w;
        let to_cam = cam_world - (tile.origin_rel.xyz + delta_up0 * surf_r);
        let dist = length(to_cam);
        let abs_ndotv = abs(dot(up0, to_cam / max(dist, 1e-12)));
        let limb_t = smoothstep(0.0, tile.morph.w, abs_ndotv);
        let d_eff = dist * mix(tile.morph.z, 1.0, limb_t);
        let morph = clamp((d_eff - tile.morph.x) / max(tile.morph.y - tile.morph.x, 1e-12), 0.0, 1.0);

        let gx = u32(grid.x + 0.5);
        let gy = u32(grid.y + 0.5);
        let tile_iy = u32(tile.grid_info.z + 0.5);
        let tile_lvl = u32(tile.grid_info.w + 0.5);
        var dx = -f32(gx & 1u);
        let dy = -f32(gy & 1u);
        // On the 4 reversed cube-face seams, flip u collapse so adjacent faces
        // morph boundary odd vertices to the exact same 3D point for all morph.
        if ((gx & 1u) == 1u && (gy & 1u) == 0u) {
            let at_bottom = gy == 0u && tile_iy == 0u && (face == 0u || face == 5u);
            let at_top = gy == TILE_QUADS && (tile_iy + 1u) == (1u << tile_lvl) && (face == 1u || face == 5u);
            if (at_bottom || at_top) {
                dx = 1.0;
            }
        }
        let duv = duv0 + vec2<f32>(dx, dy) * (morph * step);
        let uv = clamp(tile.uv_st.xy + duv, vec2<f32>(0.0), vec2<f32>(1.0));
        tile_delta_up = cube_to_sphere_delta(face, p0, tile.uv_st.zw, tile.grid_info.x, duv);
        tile_origin_rel = tile.origin_rel.xyz;
        tile_p0 = p0;
        tile_m_int = tile.tile_m_int.xyz;
        tile_m_frac = tile.tile_m_frac;
        // Ground texture coordinates, metres along the cube face: continuous across tiles because every
        // tile's origin is taken modulo a multiple of every texture's size.
        tile_tex_uv = tile.tex_origin.xy + duv * tile.tex_origin.z;
        // The height inputs are sampled at a direction every tile under one
        // anchor computes alike for a shared vertex (`tile_sample_up`), so
        // neighbouring tiles' heights meet at their edges.
        up = tile_sample_up(face, tile.anchor_p0, tile.anchor_st, duv0, vec2<f32>(dx, dy) * (morph * step));
        // Continuous vertex angular spacing (radians): smoothly doubles from
        // fine tile spacing to parent spacing across morph ∈ [0, 1], matching
        // across all 12 cube seams and 2:1 LOD transitions.
        let s_fine = tile.p0_span.w * TILE_FRAC_PI_2 / f32(TILE_QUADS);
        v_spacing = s_fine * (1.0 + morph);

        // Direct adaptive leaf lookup and Wendland C2 gather (H1 / L1-2b).
        accum_space(face, uv, up, &acc);
    }

    @if(!GLOBE_TILES) {
        up = normalize(v.dir);
        accum_tri(v.cells, v.cell_weights, 1.0, &acc);
    }

    // The smoother's minimum-jerk weights reach below 0 and above 1
    // between keyframes (they sum to 1), so a blend of 0–1 values can
    // overshoot. Keep them in range: a negative terrain age made
    // `sqrt(age)` NaN in `disp_recipe`, and a NaN vertex blanked the six
    // triangles around it (the black hexagons, owner feedback 2026-12-12);
    // coast weights above 1 showed as white slivers.
    acc.rgb = max(acc.rgb, vec3<f32>(0.0));
    acc.glow = clamp(acc.glow, 0.0, 1.0);
    acc.coast = clamp(acc.coast, vec4<f32>(0.0), vec4<f32>(1.0));
    acc.life = clamp(acc.life, vec4<f32>(0.0), vec4<f32>(1.0));
    acc.climate = clamp(acc.climate, vec4<f32>(0.0), vec4<f32>(1.0));
    acc.ground_a = clamp(acc.ground_a, vec4<f32>(0.0), vec4<f32>(1.0));
    acc.ground_b = clamp(acc.ground_b, vec4<f32>(0.0), vec4<f32>(1.0));
    acc.ground_c = clamp(acc.ground_c, vec4<f32>(0.0), vec4<f32>(1.0));
    acc.ground_d = clamp(acc.ground_d, vec4<f32>(0.0), vec4<f32>(1.0));
    acc.fire = clamp(acc.fire, 0.0, 1.0);
    acc.rough = max(acc.rough, 0.0);
    acc.amp = max(acc.amp, 0.0);

    // Down to sea level at the coast: `land` blends the cells' heights
    // floored at sea level, so between a highland cell and a deep-sea cell
    // it stayed hundreds of metres up right to the shore and over the sea
    // beside it. Ease it to 0 as the blended height (the height code, as
    // the fragment shader's coastline uses) falls to sea level over its
    // last 300 m. The near field and the patch ease on the coast height
    // instead (`coast_base`), which also has the coast noise.
    let floored = acc.land;
    var land = acc.land * smoothstep(0.5, 0.5 + 0.5 * COAST_EASE_M / 6000.0, acc.code);
    // The height code the fragment shader draws by: the cells' here, the
    // close-up surface's on the near field and the patch.
    var shown_code = acc.code;
    var grad = acc.grad;
    var rgb = acc.rgb;
    var life = acc.life;
    var ground_a = acc.ground_a;
    var ground_b = acc.ground_b;
    var ground_c = acc.ground_c;
    var ground_d = acc.ground_d;

    // LoD handoff to `globe.wgsl`: x = vertex spacing (rad), y = displaced
    // height signal (for cavity/snow), z = erosion damping acc², w = 1 when
    // vertices carry coast shaping & coarse relief.
    var lod_info = vec4<f32>(0.0);
    // For the fragment shader's per-pixel coast (coast.wgsl): the cells'
    // height floored at sea level, and what the surface adds to the coast
    // surface (sub-cell detail, the patch), m, then the cells' code and coast
    // noise amplitude (the fragment's local coast band).
    var coast_fd = vec4<f32>(0.0);
    @if(GLOBE_TILES) {
        // Unified coastal shaping (`shore.rs`): evaluate `coast_fbm_s` down to
        // 2 * v_spacing only near coastlines (skipped inland and deep ocean).
        let coast_margin = acc.amp * COAST_MAX + 0.055;
        let coast_dist = abs(acc.code - 0.5);
        var c_noise = 0.0;
        if (g.params.x > 0.5 && coast_dist < coast_margin + 0.02) {
            let cf = 1.0 - smoothstep(coast_margin, coast_margin + 0.02, coast_dist);
            c_noise = coast_fbm_s(up, 2.0 * v_spacing, g.params.w) * cf;
        }
        let s = coast_height(acc.code, acc.amp, c_noise);
        let on = coast_gate(s);
        var disp_m = 0.0;
        if (on > 0.0 && acc.rough > 0.0 && g.params.y > 0.0) {
            let h_norm = clamp((acc.code - 0.5) * 2.0, 0.0, 1.0);
            let r_ridge = clamp(max(ground_d.x, mix(0.35, 0.85, h_norm)), 0.0, 1.0);
            // Coarse planetary relief (`disp_recipe`, band 4+) plus band 3->0
            // split-domain limit surface (`eval_height_split`, L1-2d).
            let ds = disp_recipe(up, DISP_BASE, max(v_spacing, 1e-3), r_ridge, ground_d.y, ground_d.z, ground_d.w, g.params.w);
            let amp_m = acc.rough * DISP_SCALE * g.params.y;
            let radius_m = tile_m_frac.w;
            let local_m = tile_m_frac.xyz + tile_delta_up * radius_m;
            let leaf_spacing_m = acc.leaf_spacing * radius_m;
            let v_spacing_m = v_spacing * radius_m;
            let hs = eval_height_split(
                tile_m_int,
                local_m,
                leaf_spacing_m,
                acc.rough * g.params.y,
                r_ridge,
                ground_d.y,
                ground_d.z,
                ground_d.w,
                u32(max(g.params.w, 0.0)),
                v_spacing_m,
            );
            disp_m = ds.h * amp_m + hs.x;
            grad += (ds.grad * amp_m + hs.yzw * radius_m) * on;
            lod_info = vec4<f32>(v_spacing, ds.h * on, ds.acc2, 1.0);
        } else {
            lod_info = vec4<f32>(v_spacing, 0.0, 0.0, 1.0);
        }
        var f_h = coast_base(floored, s) + disp_m * on;
        // Focus patch sampled directly on the CDLOD tile surface (DESIGN 31
        // Phase 6): adds the patch's carved height delta, normal gradient, and
        // ground composition/colour/cover variation smoothly inside `g.focus`,
        // fading seamlessly across `PATCH_RIM_INNER .. 1.0` so every pixel is
        // shaded once with zero hole cutout and zero overlay mesh.
        if (g.focus.w > 0.0 && g.patch_lod.y > 0.0) {
            let pc = normalize(g.focus.xyz);
            let along = dot(up, pc);
            if (along > 0.0) {
                let pe_raw = cross(vec3<f32>(0.0, 1.0, 0.0), pc);
                let pe = select(vec3<f32>(1.0, 0.0, 0.0), normalize(pe_raw), dot(pe_raw, pe_raw) > 1e-10);
                let pn = cross(pc, pe);
                let qx = dot(up, pe) / along;
                let qy = dot(up, pn) / along;
                let rim = max(abs(qx), abs(qy)) / g.focus.w;
                if (rim < 1.0) {
                    let uv = vec2<f32>(qx, qy) / (2.0 * g.focus.w) + vec2<f32>(0.5);
                    let node = 2.0 * g.focus.w / max(f32(textureDimensions(patch_relief, 0).x - 1u), 1.0);
                    let lod = log2(max(v_spacing / node, 1.0));
                    let patch_w = (1.0 - smoothstep(PATCH_RIM_INNER, 1.0, rim)) * g.patch_lod.y;
                    let r = relief_at(uv, lod);
                    f_h += r.x * patch_w;
                    grad += (pe * r.y + pn * r.z) * (on * patch_w);
                    let pg = ground_at(uv, lod);
                    let ground_w = (1.0 - smoothstep(0.6, PATCH_RIM_INNER, rim)) * g.patch_lod.y * on;
                    ground_a = clamp(ground_a + (pg.a - 0.5) * ground_w, vec4<f32>(0.0), vec4<f32>(1.0));
                    ground_b = clamp(ground_b + (pg.b - 0.5) * ground_w, vec4<f32>(0.0), vec4<f32>(1.0));
                    ground_c = clamp(ground_c + (pg.c - 0.5) * ground_w, vec4<f32>(0.0), vec4<f32>(1.0));
                    ground_d = vec4<f32>(ground_d.xy, ground_d.zw * (1.0 - ground_w));
                    let bare = 1.0 - 0.8 * clamp(pg.e.a, 0.0, 1.0);
                    rgb *= mix(vec3<f32>(1.0), pg.e.rgb * 2.0, ground_w * bare);
                    life.x = mix(life.x, pg.e.a, ground_w);
                }
            }
        }
        land = coast_draw(f_h, s);
        shown_code = coast_code(f_h, s);
        coast_fd = vec4<f32>(floored, f_h - coast_base(floored, s), acc.code, acc.amp);
    }

    let k = g.relief.x;
    let world_from_local = mesh_functions::get_world_from_local(v.instance_index);
    var out: VertexOutput;
    var local = up * (1.0 + k * land);
    var k_n = k;
    @if(GLOBE_TILES) {
        // Exact tile-relative floating-origin position:
        // P * (1 + k*land) - O == (P0*(1+ref_h) - O) + delta_up*(1+k*land) + P0*(k*land - ref_h).
        let h_r = k * land;
        local = tile_origin_rel + tile_delta_up * (1.0 + h_r) + tile_p0 * (h_r - g.origin.w);
    }
    @if(!GLOBE_TILES) {
        // On the map, relief can be switched off (relief.z: 1 raised … 0 flat).
        let k_map = k * g.relief.z;
        // On the flat map: x longitude (plus this vertex's date-line shift and
        // this copy's offset), y latitude, relief standing up out of the plane.
        let lon = atan2(-up.z, up.x);
        let lat = asin(clamp(up.y, -1.0, 1.0));
        let x = lon + v.lon_shift + g.relief.w;
        let on_map = vec3<f32>(x, lat, k_map * land);
        local = mix(local, on_map, g.relief.y);
        k_n = mix(k, k_map, g.relief.y);
    }
    out.world_position = mesh_functions::mesh_position_local_to_world(world_from_local, vec4<f32>(local, 1.0));
    out.sphere_up = up;
    out.tex_m = vec3<f32>(0.0);
    @if(GLOBE_TILES) {
        // z: the drawn height above the reference sphere, metres (the live relief scale included).
        out.tex_m = vec3<f32>(tile_tex_uv, k * land * tile_m_frac.w);
    }
    @if(!GLOBE_TILES) {
        // The drawn height, as on the tiles, for the contour overlay (`topo.wgsl`).
        out.tex_m = vec3<f32>(0.0, 0.0, g.topo.y * land);
    }
    out.position = position_world_to_clip(out.world_position.xyz);
    // Tilt the radial normal by the height gradient at this relief scale.
    let along = grad - up * dot(grad, up);
    out.world_normal = mesh_functions::mesh_normal_local_to_world(normalize(up - k_n * along), v.instance_index);
    out.color = vec4<f32>(rgb, shown_code);
    out.coast_a = acc.coast.xy;
    // Ice-coast weight minus volcanic glow: the fragment shader reads
    // positive as ice, negative as glow.
    out.coast_b = vec2<f32>(acc.coast.z, max(acc.coast.w, 0.0) - clamp(acc.glow, 0.0, 1.0));
    out.life = clamp(life, vec4<f32>(0.0), vec4<f32>(1.0));
    out.climate = acc.climate;
    out.ground_a = ground_a;
    out.ground_b = ground_b;
    out.ground_c = ground_c;
    out.ground_d = ground_d;
    out.fire_ice = vec2<f32>(acc.fire, clamp(acc.sea_ice, 0.0, 1.0));
    out.lod_info = lod_info;
    out.coast_fd = coast_fd;
    if (DEBUG_ID != 0u) {
        let key = select(select(dbg_leaf, dbg_tile, DEBUG_ID == 2u), dbg_face, DEBUG_ID == 1u);
        out.color = vec4<f32>(dbg_color(key), out.color.a);
    }
    return out;
}
