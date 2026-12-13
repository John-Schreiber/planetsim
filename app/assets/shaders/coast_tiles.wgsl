// The per-pixel coast for CDLOD tiles (globe.wgsl; effects.rs puts it in
// only for `TileMaterial`'s fragment shader, the legacy globe gets a stub).
// The cells' height code and coast noise amplitude at a pixel, read from
// the same cell lookup (bilinear over texels of three leaves each) and
// keyframe slots as the tiles' vertices, so the coast does not depend on
// the tiles' size or the camera.

const PIXEL_COAST: bool = true;

@group(3) @binding(15) var cell_lookup: texture_2d_array<u32>;

fn pixel_cells_add(t: vec4<u32>, w: f32, acc: ptr<function, vec2<f32>>) {
    if (w <= 0.0) {
        return;
    }
    pixel_cells_tri(t.xyz, unpack_lookup_weights(t) * w, acc);
}

fn pixel_cells_tri(t: vec3<u32>, wt: vec3<f32>, acc: ptr<function, vec2<f32>>) {
    let w = 1.0;
    let n = g.cells.x;
    for (var c = 0u; c < 3u; c = c + 1u) {
        let wc = wt[c] * w;
        if (wc == 0.0) {
            continue;
        }
        for (var s = 0u; s < 4u; s = s + 1u) {
            let ws = wc * g.weights[s];
            if (ws == 0.0) {
                continue;
            }
            let base = (g.slots[s] * n + t[c]) * CELL_WORDS;
            let e = bitcast<f32>(cell_data[base]);
            (*acc).x += ws * (0.5 + 0.5 * clamp(e / 6000.0, -1.0, 1.0));
            (*acc).y += ws * f32(cell_data[base + 13u] >> 16u) * COAST_NOISE_AMP_SCALE;
        }
    }
}

// (height code, coast noise amplitude) of the cells at `up`.
fn pixel_cells(up: vec3<f32>) -> vec2<f32> {
    let fuv = sphere_to_cube_uv(up);
    let layer = i32(fuv.x + 0.5);
    let dim = vec2<i32>(textureDimensions(cell_lookup));
    let p = fuv.yz * vec2<f32>(dim - 1);
    let i0 = vec2<i32>(floor(p));
    let f = p - floor(p);
    let i1 = min(i0 + 1, dim - 1);
    var acc = vec2<f32>(0.0);
    let t00 = textureLoad(cell_lookup, i0, layer, 0);
    let t10 = textureLoad(cell_lookup, vec2<i32>(i1.x, i0.y), layer, 0);
    let t01 = textureLoad(cell_lookup, vec2<i32>(i0.x, i1.y), layer, 0);
    let t11 = textureLoad(cell_lookup, i1, layer, 0);
    let w00 = (1.0 - f.x) * (1.0 - f.y);
    let w10 = f.x * (1.0 - f.y);
    let w01 = (1.0 - f.x) * f.y;
    let w11 = f.x * f.y;
    if (EXP_SAME && all(t00.xyz == t10.xyz) && all(t00.xyz == t01.xyz) && all(t00.xyz == t11.xyz)) {
        let bw = unpack_lookup_weights(t00) * w00 + unpack_lookup_weights(t10) * w10
            + unpack_lookup_weights(t01) * w01 + unpack_lookup_weights(t11) * w11;
        pixel_cells_tri(t00.xyz, bw, &acc);
    } else {
        pixel_cells_add(t00, w00, &acc);
        pixel_cells_add(t10, w10, &acc);
        pixel_cells_add(t01, w01, &acc);
        pixel_cells_add(t11, w11, &acc);
    }
    return vec2<f32>(acc.x, max(acc.y, 0.0));
}
