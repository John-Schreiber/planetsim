// Globe vertices from per-cell data on the GPU.
//
// Two geometry paths share this vertex shader and emit the exact same
// `VertexOutput` for `globe.wgsl`:
//
// - **CDLOD globe tiles (`@if(GLOBE_TILES)`):** one shared 33×33 grid mesh
//   instanced per visible cube-sphere leaf tile (`tiles.rs`). Each vertex
//   computes its continuous distance+limb morph, projects to the unit sphere
//   via the tangent cube projection, bilinearly reads its domain-warped cell
//   indices and barycentric weights from `cell_lookup`, and gathers keyframes
//   from `cell_data`.
// - **Static refined / near-field / patch-overlay meshes (`@if(!GLOBE_TILES)`):**
//   each vertex carries its unit-sphere direction, three simulation cells and
//   weights, and flat-map longitude shift directly as vertex attributes.

import bevy_pbr::render::mesh_functions;
import bevy_pbr::render::view_transformations::position_world_to_clip;

// Shared constants, structs (`Globe`, `VertexOutput`), and `@group(3)`
// material bindings (app/src/shader_defs.rs + shore.rs + tiles.rs), put in here.
// @globe-vertex-header

// ------------------------------------------------------------ CDLOD tiles

@if(GLOBE_TILES)
struct TileGpu {
    // xy: tile origin (u0, v0) in [0, 1]², z: span size, w: face index 0..5.
    rect: vec4<f32>,
    // x: morph_start, y: morph_end, z: limb_min, w: limb_ndotv_width.
    morph: vec4<f32>,
};

@if(GLOBE_TILES)
@group(3) @binding(15) var cell_lookup: texture_2d_array<u32>;
@if(GLOBE_TILES)
@group(3) @binding(16) var<storage, read> tile_data: array<TileGpu>;

// Tangent (equiangular) cube-face projection matching `tiles::cube_to_sphere`.
// Right-handed bases (right × up == normal) in Bevy axes (Y up).
@if(GLOBE_TILES)
fn cube_to_sphere(face: u32, uv01: vec2<f32>) -> vec3<f32> {
    let s = tan((uv01.x * 2.0 - 1.0) * TILE_FRAC_PI_4);
    let t = tan((uv01.y * 2.0 - 1.0) * TILE_FRAC_PI_4);
    var p: vec3<f32>;
    if (face == 0u) {
        p = vec3<f32>(1.0, t, -s);
    } else if (face == 1u) {
        p = vec3<f32>(-1.0, t, s);
    } else if (face == 2u) {
        p = vec3<f32>(s, 1.0, -t);
    } else if (face == 3u) {
        p = vec3<f32>(s, -1.0, t);
    } else if (face == 4u) {
        p = vec3<f32>(s, t, 1.0);
    } else {
        p = vec3<f32>(-s, t, -1.0);
    }
    return normalize(p);
}

@if(GLOBE_TILES)
fn unpack_lookup_weights(t: vec4<u32>) -> vec3<f32> {
    let w01 = unpack2x16unorm(t.w);
    return vec3<f32>(w01.x, w01.y, max(1.0 - w01.x - w01.y, 0.0));
}

// ---------------------------------------------------------- patch overlay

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
    if (g.patch_lod.y >= 1.0) {
        return now;
    }
    return mix(relief_of(patch_relief_prev, uv, lod), now, g.patch_lod.y);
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
    if (g.patch_lod.y >= 1.0) {
        return now;
    }
    return ground_mix(ground_of(patch_ground_prev, uv, lod), now, g.patch_lod.y);
}

// ------------------------------------------------------------------ coast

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
    amp: f32,
    rough: f32,
};

fn accum_tri(cells: vec3<u32>, weights: vec3<f32>, scale: f32, acc: ptr<function, CellSample>) {
    if (scale <= 0.0) {
        return;
    }
    let n = g.cells.x;
    for (var c = 0u; c < 3u; c = c + 1u) {
        let cell = cells[c];
        let wc = weights[c] * scale;
        if (wc == 0.0) {
            continue;
        }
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
            @if(GLOBE_TILES) {
                let rn = w13_f.y;
                (*acc).rough += w * (rn * rn * ROUGH_MAX_M);
                (*acc).amp += w * f32(w13 >> 16u) * COAST_NOISE_AMP_SCALE;
            }
            @if(PATCH_OVERLAY) {
                (*acc).amp += w * f32(w13 >> 16u) * COAST_NOISE_AMP_SCALE;
            }
        }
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
    // The focus patch overlay only: where the vertex lies on the patch, and
    // the globe's coast noise there (`shore::vertex_noise`).
    @if(PATCH_OVERLAY)
    @location(4) uv: vec2<f32>,
    @if(PATCH_OVERLAY)
    @location(6) coast_noise: f32,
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
    );
    var up = vec3<f32>(0.0, 1.0, 0.0);
    var v_spacing = 0.0;

    @if(GLOBE_TILES) {
        let tile_idx = mesh_functions::get_tag(v.instance_index);
        let tile = tile_data[tile_idx];
        let grid = v.dir.xy;
        let step = tile.rect.z / f32(TILE_QUADS);
        let uv0 = tile.rect.xy + grid * step;
        let face = u32(tile.rect.w + 0.5);
        let up0 = cube_to_sphere(face, uv0);

        // Continuous distance+limb morph over the outer 30% of each LOD range.
        let to_cam = g.camera.xyz - up0;
        let dist = length(to_cam);
        let abs_ndotv = abs(dot(up0, to_cam / max(dist, 1e-6)));
        let limb_t = smoothstep(0.0, tile.morph.w, abs_ndotv);
        let d_eff = dist * mix(tile.morph.z, 1.0, limb_t);
        let morph = clamp((d_eff - tile.morph.x) / max(tile.morph.y - tile.morph.x, 1e-6), 0.0, 1.0);

        let gx = u32(grid.x + 0.5);
        let gy = u32(grid.y + 0.5);
        var dx = -f32(gx & 1u);
        let dy = -f32(gy & 1u);
        // On the 4 reversed cube-face seams, flip u collapse so adjacent faces
        // morph boundary odd vertices to the exact same 3D point for all morph.
        if ((gx & 1u) == 1u && (gy & 1u) == 0u) {
            let at_bottom = uv0.y <= 1e-6 && (face == 0u || face == 5u);
            let at_top = uv0.y >= 1.0 - 1e-6 && (face == 1u || face == 5u);
            if (at_bottom || at_top) {
                dx = 1.0;
            }
        }
        let uv = clamp(uv0 + vec2<f32>(dx, dy) * (morph * step), vec2<f32>(0.0), vec2<f32>(1.0));
        up = cube_to_sphere(face, uv);
        // Continuous vertex angular spacing (radians): smoothly doubles from
        // fine tile spacing to parent spacing across morph ∈ [0, 1], matching
        // across all 12 cube seams and 2:1 LOD transitions.
        let s_fine = tile.rect.z * TILE_FRAC_PI_2 / f32(TILE_QUADS);
        v_spacing = s_fine * (1.0 + morph);

        // Bilinear lookup from the 6-layer node-centered cell lookup texture.
        let dim = vec2<i32>(textureDimensions(cell_lookup));
        let p = uv * vec2<f32>(dim - 1);
        let i0 = vec2<i32>(floor(p));
        let f = p - floor(p);
        let i1 = min(i0 + 1, dim - 1);
        let layer = i32(face);
        let t00 = textureLoad(cell_lookup, i0, layer, 0);
        let t10 = textureLoad(cell_lookup, vec2<i32>(i1.x, i0.y), layer, 0);
        let t01 = textureLoad(cell_lookup, vec2<i32>(i0.x, i1.y), layer, 0);
        let t11 = textureLoad(cell_lookup, i1, layer, 0);
        let w00 = (1.0 - f.x) * (1.0 - f.y);
        let w10 = f.x * (1.0 - f.y);
        let w01 = (1.0 - f.x) * f.y;
        let w11 = f.x * f.y;
        let same = all(t00.xyz == t10.xyz) && all(t00.xyz == t01.xyz) && all(t00.xyz == t11.xyz);
        if (same) {
            let bw = unpack_lookup_weights(t00) * w00
                + unpack_lookup_weights(t10) * w10
                + unpack_lookup_weights(t01) * w01
                + unpack_lookup_weights(t11) * w11;
            accum_tri(t00.xyz, bw, 1.0, &acc);
        } else {
            accum_tri(t00.xyz, unpack_lookup_weights(t00), w00, &acc);
            accum_tri(t10.xyz, unpack_lookup_weights(t10), w10, &acc);
            accum_tri(t01.xyz, unpack_lookup_weights(t01), w01, &acc);
            accum_tri(t11.xyz, unpack_lookup_weights(t11), w11, &acc);
        }
    }

    @if(!GLOBE_TILES) {
        up = normalize(v.dir);
        accum_tri(v.cells, v.cell_weights, 1.0, &acc);
    }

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

    // Sub-cell detail (CDLOD tiles, patch) at its share of the relief scale
    // (detail.w; camera.rs `detail_share`): the cells' heights carry the
    // full scale, finer shapes less of it close to the ground.
    let fine = select(1.0, g.detail.w, g.detail.w > 0.0);
    // LoD handoff to `globe.wgsl`: x = vertex spacing (rad), y = displaced
    // height signal (for cavity/snow), z = erosion damping acc², w = 1 when
    // vertices carry coast shaping & coarse relief.
    var lod_info = vec4<f32>(0.0);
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
            let ds = disp_recipe(up, DISP_BASE, v_spacing, r_ridge, ground_d.y, ground_d.z, ground_d.w, g.params.w);
            let amp_m = acc.rough * DISP_SCALE * g.params.y;
            disp_m = ds.h * amp_m;
            grad += ds.grad * (amp_m * on * fine);
            lod_info = vec4<f32>(v_spacing, ds.h * on, ds.acc2, 1.0);
        } else {
            lod_info = vec4<f32>(v_spacing, 0.0, 0.0, 1.0);
        }
        let f_h = coast_base(floored, s) + disp_m * on * fine;
        land = coast_draw(f_h, s);
        shown_code = coast_code(f_h, s);
    }
    // The focus patch: its relief over the same blend, the same way.
    // Smoothed to about the surrounding tile resolution (`patch_lod.x`,
    // radians; `focus.w` is minus the patch's half width): one level finer
    // inside, easing to the same at the rim, so the patch shows the tiles'
    // scale of detail plus what it carved, and both refine together.
    @if(PATCH_OVERLAY) {
        let node = 2.0 * -g.focus.w / f32(textureDimensions(patch_relief, 0).x - 1u);
        let rim = max(abs(v.uv.x - 0.5), abs(v.uv.y - 0.5)) * 2.0;
        let at_rim = log2(max(g.patch_lod.x / node, 1.0));
        let lod = mix(at_rim - 1.0, at_rim, smoothstep(0.6, OVERLAY_INNER, rim));
        let r = relief_at(v.uv, lod);
        let s = coast_height(acc.code, acc.amp, v.coast_noise);
        let on_land = coast_gate(s);
        // The tile detail faded at the coast, and the patch's own change,
        // over the live cells (`shore`).
        let f = coast_base(floored, s) + (r.x * on_land + r.y) * fine;
        land = coast_draw(f, s);
        shown_code = coast_code(f, s);
        let pc = normalize(g.focus.xyz);
        let pe = normalize(cross(vec3<f32>(0.0, 1.0, 0.0), pc));
        let pn = cross(pc, pe);
        grad += (pe * r.z + pn * r.w) * on_land * fine;
        lod_info = vec4<f32>(g.patch_lod.x, 0.0, 0.0, 1.0);
        // The patch's own ground as variation on the cells' (the cells stay
        // the truth on average), in the same words, easing out toward the
        // rim (where the overlay fades out over the near field). Its real
        // heights carry its valleys, so the shader's faked age and erosion
        // (word D's z, w) go to 0 inside.
        let pg = ground_at(v.uv, lod);
        let w = 1.0 - smoothstep(0.6, OVERLAY_INNER, rim);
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
    let world_from_local = mesh_functions::get_world_from_local(v.instance_index);
    var out: VertexOutput;
    var local = up * (1.0 + k * land);
    var k_n = k;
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
    out.fire = acc.fire;
    out.lod_info = lod_info;
    return out;
}
