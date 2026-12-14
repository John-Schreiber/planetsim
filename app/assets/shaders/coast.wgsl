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

// Spread the low 16 bits of `x_in` to the even bits of a u32 (for Morton keys).
fn spread16(x_in: u32) -> u32 {
    var x = x_in & 0xffffu;
    x = (x | (x << 8u)) & 0x00ff00ffu;
    x = (x | (x << 4u)) & 0x0f0f0f0fu;
    x = (x | (x << 2u)) & 0x33333333u;
    x = (x | (x << 1u)) & 0x55555555u;
    return x;
}

// Wendland C2 kernel: (1 - q)^4 * (4q + 1) for q in [0, 1).
fn wendland_c2(q: f32) -> f32 {
    let a = 1.0 - q;
    let a2 = a * a;
    return a2 * a2 * (4.0 * q + 1.0);
}

// `sphere_to_cube_uv(d)`, a unit direction (Bevy axes) to its cube face and
// (u, v) in 0 … 1, is generated from the one face table
// (`tiles::wgsl_consts`, from `sim_space::cube::FACES`).
