// The coast, shared by globe_vertex.wesl and globe.wgsl (both put it in
// from `effects.rs`); app/src/render/shore.rs has the same functions in Rust.
//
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

// A lookup texel's three weights (`tiles::CellLookup`): two stored, the
// third their complement.
fn unpack_lookup_weights(t: vec4<u32>) -> vec3<f32> {
    let w01 = unpack2x16unorm(t.w);
    return vec3<f32>(w01.x, w01.y, max(1.0 - w01.x - w01.y, 0.0));
}

// Inverse of the tiles' `cube_to_sphere` (globe_vertex.wesl,
// `tiles::sphere_to_cube`): a unit direction (Bevy axes) to its cube face
// and (u, v) in 0 … 1.
fn sphere_to_cube_uv(d: vec3<f32>) -> vec3<f32> {
    let a = abs(d);
    var face = 0u;
    var s = 0.0;
    var t = 0.0;
    if (a.x >= a.y && a.x >= a.z) {
        if (d.x >= 0.0) {
            face = 0u;
            s = -d.z / a.x;
        } else {
            face = 1u;
            s = d.z / a.x;
        }
        t = d.y / a.x;
    } else if (a.y >= a.z) {
        s = d.x / a.y;
        if (d.y >= 0.0) {
            face = 2u;
            t = -d.z / a.y;
        } else {
            face = 3u;
            t = d.z / a.y;
        }
    } else {
        t = d.y / a.z;
        if (d.z >= 0.0) {
            face = 4u;
            s = d.x / a.z;
        } else {
            face = 5u;
            s = -d.x / a.z;
        }
    }
    let k = 1.0 / (2.0 * TILE_FRAC_PI_4);
    let uv = clamp(vec2<f32>(atan(s), atan(t)) * k + vec2<f32>(0.5), vec2<f32>(0.0), vec2<f32>(1.0));
    return vec3<f32>(f32(face), uv);
}
