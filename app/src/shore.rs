//! Where land meets sea close up: one rule for the near field and the focus
//! patch (DESIGN 28, "rough coasts"; worklogs/2026-12-05-rough-coasts.md).
//!
//! The globe draws its coast in the fragment shader: the cells' height code
//! plus a fractal noise (`coast_fbm`) whose amplitude follows the code's
//! slope, so the shore wanders up to about a cell from where the cells put
//! it. That is only paint: the globe's geometry eases to sea level on the
//! cells' code alone. From afar nobody can tell. Close up, the near field and
//! the patch raise real relief, and with the old rule (relief on the cells'
//! land, coast from the paint) the sea was painted on hills and land on the
//! sea surface, in blocks where the patch, the near field and the globe
//! differed.
//!
//! Here the coast is a height:
//! - **the coast height** `s` (m, signed): the cells' blended height code as
//!   metres, plus the globe's coast noise in the same units. Its zero line is
//!   the coast the globe paints. It comes from the live cells (the
//!   keyframes, blended in time), so it moves smoothly as isostasy and sea
//!   level move;
//! - **the base surface** (`base`): the cells' height floored at sea level,
//!   eased to 0 as `s` falls to 0 (as the globe eases on its code), at
//!   least a gently rising plain where the noise draws land over cells at
//!   sea (not a flat one), and `s` itself (a depth) at sea;
//! - **the surface** `f`: the base plus the sub-cell detail (near field) or
//!   the patch's relief, faded in over ±`GATE_M` of `s`, plus what the patch
//!   carved since it was cut (a change from its seed, so it rides on the
//!   live surface);
//! - land where `f > 0`, sea at sea level elsewhere. Pits below sea level well
//!   inland (`s` past `2 EASE_M`) stay dry land.
//!
//! The vertex shader (`globe_vertex.wesl`, `coast_*`) and the patch's seed
//! (`patchview::add_near_detail`) both use these functions, and the
//! constants go into the shaders from here (`wgsl_consts`).

use bevy::mesh::MeshVertexAttribute;
use bevy::prelude::*;
use bevy::render::render_resource::VertexFormat;
use sim::noise::smoothstep;

/// Per vertex (patch overlay): the coast noise there (`vertex_noise`). The
/// near field carries it in its detail's w, which morphs.
pub(crate) const ATTRIBUTE_COAST_NOISE: MeshVertexAttribute =
    MeshVertexAttribute::new("Globe_CoastNoise", 0x51a7_0c07, VertexFormat::Float32);

/// Coast height (m) over which land eases from sea level to the cells'
/// height, as the globe's vertices do on their code.
pub(crate) const EASE_M: f64 = 300.0;
/// Sub-cell detail and the patch's relief fade in over ± this coast height.
pub(crate) const GATE_M: f64 = 40.0;
/// Where the coast noise draws land over cells at sea: a coastal plain
/// rising this many metres per metre of coast height, up to `PLAIN_MAX_M`
/// (0.04: about 1.5 m per km across a 120 km cell's shore, a low coastal
/// plain; the old patch seed made these flat at 1-30 m).
pub(crate) const PLAIN_RISE: f64 = 0.04;
pub(crate) const PLAIN_MAX_M: f64 = 150.0;
/// The globe's coast noise: its amplitude is the code's change over this
/// many cell spacings, within these bounds (globe.wgsl `coast_amp`).
pub(crate) const NOISE_PER_SLOPE: f64 = 2.4;
pub(crate) const NOISE_AMP_MIN: f64 = 0.003;
pub(crate) const NOISE_AMP_MAX: f64 = 0.6;
/// Packed per cell as 16 bits of 0 … `NOISE_AMP_MAX` (prep.rs word 13).
pub(crate) const NOISE_AMP_BITS: u32 = 16;
/// Below the vertices, the fragment shader wiggles the coast by up to this
/// many vertex spacings (finer octaves of the coast noise), so the shore
/// isn't a polygon yet stays on the geometry's.
pub(crate) const FINE_SPACINGS: f64 = 0.8;
/// Metres per unit of height code (0 at −6 km, 1 at +6 km).
const CODE_M: f64 = 12000.0;

/// The constants above for the shaders (globe_vertex.wesl, globe.wgsl).
pub(crate) fn wgsl_consts() -> String {
    let f = |x: f64| format!("{:?}", x as f32);
    format!(
        "const COAST_EASE_M: f32 = {};
const COAST_GATE_M: f32 = {};
const COAST_PLAIN_RISE: f32 = {};
const COAST_PLAIN_MAX_M: f32 = {};
const COAST_NOISE_PER_SLOPE: f32 = {};
const COAST_NOISE_AMP_MIN: f32 = {};
const COAST_NOISE_AMP_MAX: f32 = {};
const COAST_NOISE_AMP_SCALE: f32 = {};
const COAST_FINE_SPACINGS: f32 = {};
",
        f(EASE_M),
        f(GATE_M),
        f(PLAIN_RISE),
        f(PLAIN_MAX_M),
        f(NOISE_PER_SLOPE),
        f(NOISE_AMP_MIN),
        f(NOISE_AMP_MAX),
        f(NOISE_AMP_MAX / ((1u64 << NOISE_AMP_BITS) - 1) as f64),
        f(FINE_SPACINGS)
    )
}

/// The globe's height code for a height above sea (m): 0.5 at sea level,
/// 0 / 1 at ∓6 km (prep.rs).
pub(crate) fn code_of(above_m: f64) -> f64 {
    0.5 + 0.5 * (above_m / 6000.0).clamp(-1.0, 1.0)
}

/// Per cell: the globe's coast noise amplitude (height-code units), from
/// the slope of the height code there (a least-squares fit over the cell's
/// neighbours, as `prep`'s land gradient), times `NOISE_PER_SLOPE` cell
/// spacings. Blended across a triangle by the vertices, it changes smoothly
/// from place to place and, with the keyframes, in time. (The globe's
/// fragment shader takes the slope per pixel instead, which jumps at the
/// cells' triangle edges; close up that drew dotted lines of islands.)
/// `above`: the cells' heights above sea, m.
pub(crate) fn cell_noise_amp(topology: &sim::mesh::Mesh, above: &[f32]) -> Vec<f32> {
    let codes: Vec<f32> = above.iter().map(|&a| code_of(a as f64) as f32).collect();
    let cell = topology.mean_spacing();
    crate::prep::land_gradient(topology, &codes)
        .into_iter()
        .map(|g| ((g[0] * g[0] + g[1] * g[1] + g[2] * g[2]).sqrt() as f64 * cell * NOISE_PER_SLOPE).clamp(NOISE_AMP_MIN, NOISE_AMP_MAX) as f32)
        .collect()
}

/// The coast height (m): the blended code `code` as metres plus the coast
/// noise `noise` (`coast_fbm`, about −1 … 1) at amplitude `amp`. Zero on the
/// coast the globe paints.
pub(crate) fn coast_height(code: f64, amp: f64, noise: f64) -> f64 {
    (code - 0.5 + amp * noise) * CODE_M
}

/// The base surface (m above sea; negative at sea) for the cells' height
/// floored at sea level and blended, `floored`, at coast height `s`.
pub(crate) fn base(floored: f64, s: f64) -> f64 {
    if s < 0.0 {
        return s;
    }
    (floored * smoothstep(0.0, EASE_M, s)).max((s * PLAIN_RISE).min(PLAIN_MAX_M))
}

/// How much of the sub-cell detail shows at coast height `s`, 0 … 1.
pub(crate) fn gate(s: f64) -> f64 {
    smoothstep(-GATE_M, GATE_M, s)
}

/// Well inland, 0 … 1: pits there stay dry land.
fn inland(s: f64) -> f64 {
    smoothstep(EASE_M, 2.0 * EASE_M, s)
}

/// The height drawn (m above sea; 0 on the sea) for surface height `f` at
/// coast height `s` (globe_vertex.wesl `coast_draw`; the shader draws,
/// this checks it in tests).
#[cfg(test)]
pub(crate) fn draw(f: f64, s: f64) -> f64 {
    let t = inland(s);
    f.max(0.0) * (1.0 - t) + f * t
}

/// Land or sea for surface height `f` at coast height `s`.
pub(crate) fn is_land(f: f64, s: f64) -> bool {
    let f = f + inland(s) * (f.max(1.0) - f);
    f > 0.0
}

/// The globe's coastline noise (noise.wgsl, globe.wgsl), in the same f32
/// arithmetic, so the near field, the patch and the globe draw one coast.
/// Assumes the globe's noise seed (`params.w`) is 0, as it is.
pub(crate) mod noise {
    fn pcg3(v: [u32; 3]) -> [u32; 3] {
        let mut v = v.map(|x| x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223));
        v[0] = v[0].wrapping_add(v[1].wrapping_mul(v[2]));
        v[1] = v[1].wrapping_add(v[2].wrapping_mul(v[0]));
        v[2] = v[2].wrapping_add(v[0].wrapping_mul(v[1]));
        v = v.map(|x| x ^ (x >> 16));
        v[0] = v[0].wrapping_add(v[1].wrapping_mul(v[2]));
        v[1] = v[1].wrapping_add(v[2].wrapping_mul(v[0]));
        v[2] = v[2].wrapping_add(v[0].wrapping_mul(v[1]));
        v
    }

    fn hash(c: [i32; 3]) -> f32 {
        (pcg3(c.map(|x| x as u32))[0] & 0xff_ffff) as f32 / 16_777_215.0
    }

    fn mix(a: f32, b: f32, t: f32) -> f32 {
        a * (1.0 - t) + b * t
    }

    pub(crate) fn vnoise(p: [f32; 3]) -> f32 {
        let i = p.map(|x| x.floor() as i32);
        let f = [0, 1, 2].map(|k| p[k] - p[k].floor());
        let u = f.map(|f| f * f * f * (f * (f * 6.0 - 15.0) + 10.0));
        let h = |dx: i32, dy: i32, dz: i32| hash([i[0] + dx, i[1] + dy, i[2] + dz]);
        let a = mix(mix(h(0, 0, 0), h(1, 0, 0), u[0]), mix(h(0, 1, 0), h(1, 1, 0), u[0]), u[1]);
        let b = mix(mix(h(0, 0, 1), h(1, 0, 1), u[0]), mix(h(0, 1, 1), h(1, 1, 1), u[0]), u[1]);
        mix(a, b, u[2])
    }

    fn add(p: [f32; 3], q: [f32; 3]) -> [f32; 3] {
        [p[0] + q[0], p[1] + q[1], p[2] + q[2]]
    }

    /// `fbm_v` (globe.wgsl).
    fn fbm(p: [f32; 3], base: f32, footprint: f32) -> f32 {
        let (mut sum, mut amp, mut freq) = (0.0f32, 0.5f32, base);
        let limit = 0.35 / footprint.max(1e-7);
        for i in 0..16 {
            let fade = (2.0 - freq / limit).clamp(0.0, 1.0);
            if fade <= 0.0 {
                break;
            }
            let o = i as f32 * 17.31;
            let n = vnoise(add(p.map(|x| x * freq), [o; 3]));
            sum += amp * fade * (n * 2.0 - 1.0);
            amp *= 0.5;
            freq *= 2.03;
        }
        sum
    }

    /// `coast_fbm`: the globe's coastline noise at Bevy direction `p`, with
    /// octaves down to `footprint` (radians).
    pub(crate) fn coast_fbm(p: [f32; 3], footprint: f32) -> f32 {
        let fw = footprint.max(0.004);
        let w = [
            fbm(p, 14.0, fw),
            fbm(add(p, [5.2, 1.3, 2.8]), 14.0, fw),
            fbm(add(p, [1.7, 9.2, 3.1]), 14.0, fw),
        ];
        let q = [0, 1, 2].map(|k| p[k] + 0.016 * w[k]);
        let (mut sum, mut amp, mut freq) = (0.0f32, 0.45f32, 22.0f32);
        let limit = 0.35 / footprint.max(1e-7);
        for i in 0..16 {
            let fade = (2.0 - freq / limit).clamp(0.0, 1.0);
            if fade <= 0.0 {
                break;
            }
            let o = i as f32 * 23.17 + 3.0;
            let n = vnoise(add(q.map(|x| x * freq), [o; 3]));
            sum += amp * fade * (n * 2.0 - 1.0);
            amp *= 0.6;
            freq *= 2.07;
        }
        sum
    }
}

/// The coast noise a vertex `spacing` (radians) apart carries at Bevy
/// direction `up`: octaves down to about twice the spacing (finer ones
/// would alias between vertices; the fragment shader adds them).
pub(crate) fn vertex_noise(up: Vec3, spacing: f64) -> f32 {
    noise::coast_fbm(up.to_array(), (2.0 * spacing) as f32)
}

/// The close-up surface at one place from the cells' state: their heights
/// above sea `above` (m) and coast noise amplitudes `amp`
/// (`cell_noise_amp`) with barycentric weights `w`, the coast noise there
/// `noise`, plus sub-cell detail `detail` (m, faded in at the coast) and a
/// change `delta` (m, not faded). Returns (surface m, coast height m).
pub(crate) fn surface(above: [f64; 3], amp: [f32; 3], w: [f32; 3], noise: f64, detail: f64, delta: f64) -> (f64, f64) {
    let code: f64 = (0..3).map(|k| w[k] as f64 * code_of(above[k])).sum();
    let floored: f64 = (0..3).map(|k| w[k] as f64 * above[k].max(0.0)).sum();
    let amp: f64 = (0..3).map(|k| w[k] as f64 * amp[k] as f64).sum();
    let s = coast_height(code, amp, noise);
    (base(floored, s) + gate(s) * detail + delta, s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base_is_continuous_at_the_coast() {
        for floored in [0.0, 50.0, 800.0] {
            let below = base(floored, -1e-6);
            let above = base(floored, 1e-6);
            assert!((below - above).abs() < 1e-3, "{floored}: {below} vs {above}");
        }
        // The noise's land over cells at sea rises; it isn't flat.
        assert!(base(0.0, 1000.0) > base(0.0, 200.0));
        assert!(base(0.0, 1e5) <= PLAIN_MAX_M);
    }

    #[test]
    fn land_follows_the_surface_near_the_coast_only() {
        // Near the coast a dip below sea level is sea (an inlet) ...
        assert!(!is_land(-5.0, 50.0));
        // ... well inland it is a dry pit.
        assert!(is_land(-5.0, 3.0 * EASE_M));
        assert!(!is_land(-1.0, -100.0));
        assert!(is_land(1.0, -10.0));
    }
}
