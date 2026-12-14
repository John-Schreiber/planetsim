// The per-pixel coast for CDLOD tiles (globe.wgsl; effects.rs puts it in
// only for `TileMaterial`'s fragment shader, the legacy globe gets a stub).
// The cells' height code and coast noise amplitude at a pixel, read directly
// from the adaptive quadtree (`space_tree` + `space_samples`, H1 / L1-2b) and
// keyframe slots as the tiles' vertices, so the coast follows refined leaves
// and does not depend on the tiles' size or the camera.

const PIXEL_COAST: bool = true;

@group(3) @binding(15) var<storage, read> space_tree: array<u32>;
@group(3) @binding(17) var<storage, read> space_samples: array<vec4<f32>>;

// Locate the adaptive leaf containing `(face, uv)` via the level-6 coarse
// bucket table and binary search over the sorted 32-bit Morton keys.
fn locate_leaf_px(face: u32, uv: vec2<f32>) -> u32 {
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

// (height code, coast noise amplitude) of the adaptive leaves at `up`.
fn pixel_cells(up: vec3<f32>) -> vec2<f32> {
    let fuv = sphere_to_cube_uv(up);
    let face = u32(fuv.x + 0.5);
    let leaf = locate_leaf_px(face, fuv.yz);
    let cand_off_off = space_tree[2u];
    let cand_start = space_tree[3u];
    let c0 = space_tree[cand_off_off + leaf];
    let c1 = space_tree[cand_off_off + leaf + 1u];
    let n = g.cells.x;
    var acc = vec2<f32>(0.0);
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
        for (var sl = 0u; sl < 4u; sl = sl + 1u) {
            let ws = w * g.weights[sl];
            if (ws == 0.0) {
                continue;
            }
            let base = (g.slots[sl] * n + j) * CELL_WORDS;
            let e = bitcast<f32>(cell_data[base]);
            acc.x += ws * (0.5 + 0.5 * clamp(e / 6000.0, -1.0, 1.0));
            acc.y += ws * f32(cell_data[base + 13u] >> 16u) * COAST_NOISE_AMP_SCALE;
        }
    }
    if (total > 0.0) {
        acc /= total;
    } else {
        for (var sl = 0u; sl < 4u; sl = sl + 1u) {
            let ws = g.weights[sl];
            if (ws == 0.0) {
                continue;
            }
            let base = (g.slots[sl] * n + leaf) * CELL_WORDS;
            let e = bitcast<f32>(cell_data[base]);
            acc.x += ws * (0.5 + 0.5 * clamp(e / 6000.0, -1.0, 1.0));
            acc.y += ws * f32(cell_data[base + 13u] >> 16u) * COAST_NOISE_AMP_SCALE;
        }
    }
    return vec2<f32>(acc.x, max(acc.y, 0.0));
}
