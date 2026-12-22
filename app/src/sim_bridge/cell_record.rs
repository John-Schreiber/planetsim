//! The packed record of one cell, described once. [`FIELDS`] lists what a cell sends to the GPU; the positions,
//! the packing ([`put`]), the CPU's reading ([`get`]) and the shader's `cell_<name>(base)` functions ([`read_wgsl`])
//! all follow from it. The record is per cell, not per render vertex, so anything drawn can read the same buffer.
//!
//! To add a field:
//! 1. Add a row to the table below. Fields lie one after another in the table's order. An f32 or a `Unorm8(4)` must
//!    start on a whole word and a `Unorm16` on a half word (checked at compile time), so put small fields at the end.
//! 2. Give its value in `prep::pack_cells`: `put(w, CellField::name, [..])`.
//! 3. Read it in `globe_vertex.wesl` with `cell_name(base)`: a member of `CellSample`, a line in `accum_leaf`, and a
//!    line in `accum_space` that divides by the weights (a test in `effects.rs` fails if that line is missing).

/// How a field's lanes (its numbers) are stored.
#[derive(Clone, Copy)]
enum Format {
    F32(usize),
    /// 0–1 in 16 bits.
    Unorm16(usize),
    /// 0–1 in 8 bits.
    Unorm8(usize),
}

impl Format {
    const fn lanes(self) -> usize {
        match self {
            Format::F32(n) | Format::Unorm16(n) | Format::Unorm8(n) => n,
        }
    }

    const fn lane_bytes(self) -> usize {
        match self {
            Format::F32(_) => 4,
            Format::Unorm16(_) => 2,
            Format::Unorm8(_) => 1,
        }
    }

    /// Where the field may start, in bytes.
    const fn align(self) -> usize {
        match self {
            Format::Unorm8(4) => 4,
            _ => self.lane_bytes(),
        }
    }

    /// The largest stored number of a unorm lane.
    const fn top(self) -> u32 {
        ((1u64 << (8 * self.lane_bytes())) - 1) as u32
    }
}

/// What a lane's stored number means. Reading undoes it.
#[derive(Clone, Copy)]
enum Scale {
    /// The value itself (0–1 for the unorm formats).
    Plain,
    /// 0 … max, evenly.
    Linear(f64),
    /// 0 … max as its square root: finer steps near 0.
    Sqrt(f64),
}

struct Field {
    name: &'static str,
    format: Format,
    scale: Scale,
}

macro_rules! cell_record {
    ($($(#[$doc:meta])* $name:ident: $format:expr, $scale:expr;)*) => {
        /// A field of the record: the index of its row in [`FIELDS`].
        #[allow(non_camel_case_types)]
        #[derive(Clone, Copy)]
        pub(crate) enum CellField { $($(#[$doc])* $name),* }

        const FIELDS: &[Field] = &[$(Field { name: stringify!($name), format: $format, scale: $scale }),*];
    };
}

use Format::*;
use Scale::*;

cell_record! {
    /// Elevation above sea level, m (negative under water).
    elevation: F32(1), Plain;
    /// Gradient of land height, m per radian (Bevy axes).
    gradient: F32(3), Plain;
    /// Linear colour.
    rgb: Unorm16(3), Plain;
    /// Volcanic glow.
    glow: Unorm16(1), Plain;
    /// Coast weights: sand, rock, mud, ice.
    coast: Unorm8(4), Plain;
    /// Plant cover, canopy, sea bloom, lights.
    life: Unorm8(4), Plain;
    /// Wind east, wind north, precipitation, temperature, each as 0–1 by [`climate_lanes`].
    climate: Unorm8(4), Plain;
    /// Quartz, feldspar, clay, carbonate (this and the next three: `sim::ground::ground_words`).
    ground_a: Unorm8(4), Plain;
    /// Mafic, evaporite, iron, iron oxidation.
    ground_b: Unorm8(4), Plain;
    /// Organic carbon, regolith cover, wetness, grain.
    ground_c: Unorm8(4), Plain;
    /// Ridge, rockiness, age, erosion.
    ground_d: Unorm8(4), Plain;
    /// Wildfire activity.
    fire: Unorm8(1), Plain;
    /// Sub-cell roughness, m.
    rough: Unorm8(1), Sqrt(sim_detail::detail::ROUGH_MAX_M as f64);
    /// Coast noise amplitude (`shore::cell_noise_amp`).
    coast_amp: Unorm16(1), Linear(crate::render::shore::NOISE_AMP_MAX);
    /// Share of the sea that is frozen (carried onto the shore's land cells).
    sea_ice: Unorm16(1), Plain;
    /// Where two rocks meet, the light one's share.
    rock_share: Unorm16(1), Plain;
    /// Share-weighted average plant lineage colour (linear RGB; lane 3 is 1.0 when orders exist, 0.0 otherwise).
    plant_rgb: Unorm8(4), Plain;
    /// How much lighter than the dark rock it is in red, green and blue, by [`rock_step_lanes`]. 8 bits stay free.
    rock_step: Unorm8(3), Plain;
}

/// Where row `i` starts in the record, in bytes (the record's length for `i` = the number of rows).
const fn start(i: usize) -> usize {
    let (mut at, mut k) = (0, 0);
    while k < i {
        assert!(at % FIELDS[k].format.align() == 0, "a cell field starts inside a word: reorder the table");
        at += FIELDS[k].format.lanes() * FIELDS[k].format.lane_bytes();
        k += 1;
    }
    at
}

const STARTS: [usize; FIELDS.len()] = {
    let mut s = [0; FIELDS.len()];
    let mut i = 0;
    while i < s.len() {
        s[i] = start(i);
        i += 1;
    }
    s
};

/// Words per cell.
pub(crate) const CELL_WORDS: usize = start(FIELDS.len()).div_ceil(4);

/// Word and bit shift of one lane.
const fn place(field: CellField, lane: usize) -> (usize, usize) {
    let at = STARTS[field as usize] + lane * FIELDS[field as usize].format.lane_bytes();
    (at / 4, at % 4 * 8)
}

/// Write a field's lanes into `words`, one cell's record that starts as zeros.
#[inline(always)]
pub(crate) fn put<const N: usize>(words: &mut [u32; CELL_WORDS], field: CellField, values: [f32; N]) {
    let Field { format, scale, .. } = FIELDS[field as usize];
    assert!(N == format.lanes());
    let unorm = |x: f32| (x.clamp(0.0, 1.0) * format.top() as f32).round() as u32;
    for (lane, v) in values.into_iter().enumerate() {
        let (word, shift) = place(field, lane);
        let code = match (format, scale) {
            (F32(_), _) => v.to_bits(),
            (_, Plain) => unorm(v),
            (_, Linear(max)) => ((v as f64 / max).clamp(0.0, 1.0) * format.top() as f64).round() as u32,
            (_, Sqrt(max)) => unorm((v / max as f32).clamp(0.0, 1.0).sqrt()),
        };
        words[word] |= code << shift;
    }
}

/// Read one lane of a field from one cell's record, as the shader's `cell_<name>` does.
#[inline(always)]
pub(crate) fn get(words: &[u32], field: CellField, lane: usize) -> f64 {
    let Field { format, scale, .. } = FIELDS[field as usize];
    let (word, shift) = place(field, lane);
    let code = (words[word] >> shift) & format.top();
    let unorm = code as f32 / format.top() as f32;
    match (format, scale) {
        (F32(_), _) => f32::from_bits(code) as f64,
        (_, Plain) => unorm as f64,
        (_, Linear(max)) => code as f64 * (max / format.top() as f64),
        (_, Sqrt(max)) => (unorm * unorm * max as f32) as f64,
    }
}

/// Wind either side of calm (0.5) that fills its lane, m/s: the lane spans ±half of this.
const WIND_SPAN_MS: f32 = 50.0;
/// The temperature lane's range, °C.
const TEMP_MIN_C: f32 = -40.0;
const TEMP_SPAN_C: f32 = 80.0;

/// The climate field's lanes from wind east and north (m/s), precipitation (m/yr) and temperature (°C).
/// The shaders undo it with the constants of [`consts_wgsl`]; none reads the precipitation (log, 0.01–5 m/yr).
pub(crate) fn climate_lanes([east, north, rain, temp]: [f32; 4]) -> [f32; 4] {
    let rain = ((rain.max(0.01).log10() + 2.0) / 2.7).clamp(0.0, 1.0);
    [0.5 + east / WIND_SPAN_MS, 0.5 + north / WIND_SPAN_MS, rain, (temp - TEMP_MIN_C) / TEMP_SPAN_C]
}

/// The largest step between two rocks' colours that fits its lane, in parts of the mean colour (either sign).
const ROCK_SPAN: f32 = 3.0;

/// The rock step's lanes from the colour step of `sim::render::cell_colors_drawn`. A step too large for the lanes keeps
/// its hue and loses contrast, never the mean.
pub(crate) fn rock_step_lanes(step: [f32; 3]) -> [f32; 3] {
    let fit = 0.5 / step.iter().fold(ROCK_SPAN, |top, s| top.max(s.abs()));
    step.map(|s| 0.5 + s * fit)
}

/// The record's constants, for both ground shaders.
pub(crate) fn consts_wgsl() -> String {
    format!(
        "const CELL_WORDS: u32 = {CELL_WORDS}u;\nconst CELL_WIND_SPAN_MS: f32 = {WIND_SPAN_MS:?};\nconst CELL_TEMP_MIN_C: f32 = {TEMP_MIN_C:?};\nconst CELL_TEMP_SPAN_C: f32 = {TEMP_SPAN_C:?};\nconst CELL_ROCK_SPAN: f32 = {ROCK_SPAN:?};\n"
    )
}

/// One `fn cell_<name>(base: u32)` per field: its value in the record that starts at word `base` of `cell_data`.
pub(crate) fn read_wgsl() -> String {
    let mut out = String::new();
    for (f, start) in FIELDS.iter().zip(STARTS) {
        let lane = |k: usize| {
            let at = start + k * f.format.lane_bytes();
            let (word, shift) = (format!("cell_data[base + {}u]", at / 4), at % 4 * 8);
            let unorm = match f.format {
                F32(_) => return format!("bitcast<f32>({word})"),
                Unorm16(_) => format!("unpack2x16unorm({word}).{}", ["x", "y"][shift / 16]),
                Unorm8(_) => format!("unpack4x8unorm({word}).{}", ["x", "y", "z", "w"][shift / 8]),
            };
            match f.scale {
                Plain => unorm,
                Linear(max) => format!("f32(({word} >> {shift}u) & {}u) * {:?}", f.format.top(), (max / f.format.top() as f64) as f32),
                Sqrt(max) => format!("{unorm} * {unorm} * {:?}", max as f32),
            }
        };
        let n = f.format.lanes();
        let ty = if n == 1 { "f32".to_string() } else { format!("vec{n}<f32>") };
        let value = match (f.format, f.scale) {
            (Unorm8(4), Plain) => format!("unpack4x8unorm(cell_data[base + {}u])", start / 4),
            _ if n == 1 => lane(0),
            _ => format!("{ty}({})", (0..n).map(lane).collect::<Vec<_>>().join(", ")),
        };
        out += &format!("fn cell_{}(base: u32) -> {ty} {{ return {value}; }}\n", f.name);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One cell's words, taken from the hand-written packing this table replaced. A change to the table may change
    /// them; a change to the packing alone must not. Reading gives the values back within a lane's step.
    #[test]
    fn packs_the_words_it_always_did() {
        let fields: &[(CellField, &[f32])] = &[
            (CellField::elevation, &[-1234.5]),
            (CellField::gradient, &[1.0, -2.0, 3.5]),
            (CellField::rgb, &[0.25, 0.5, 0.75]),
            (CellField::glow, &[0.1]),
            (CellField::coast, &[0.1, 0.2, 0.3, 0.4]),
            (CellField::life, &[0.5, 0.6, 0.7, 0.8]),
            (CellField::climate, &climate_lanes([10.0, -5.0, 1.0, 15.0])),
            (CellField::ground_a, &[0.1, 0.2, 0.3, 0.4]),
            (CellField::ground_b, &[0.5, 0.6, 0.7, 0.8]),
            (CellField::ground_c, &[0.9, 1.0, 0.0, 0.1]),
            (CellField::ground_d, &[0.2, 0.3, 0.4, 0.5]),
            (CellField::fire, &[0.25]),
            (CellField::rough, &[1500.0]),
            (CellField::coast_amp, &[0.3]),
            (CellField::sea_ice, &[0.75]),
            (CellField::rock_share, &[0.25]),
            (CellField::plant_rgb, &[0.2, 0.4, 0.6, 1.0]),
            (CellField::rock_step, &rock_step_lanes([1.5, -1.5, 0.0])),
        ];
        let mut w = [0u32; CELL_WORDS];
        for &(field, v) in fields {
            match *v {
                [a] => put(&mut w, field, [a]),
                [a, b, c] => put(&mut w, field, [a, b, c]),
                [a, b, c, d] => put(&mut w, field, [a, b, c, d]),
                _ => unreachable!(),
            }
        }
        let expected = [
            0xc49a5000, 0x3f800000, 0xc0000000, 0x40600000, 0x80004000, 0x199abfff, 0x664d331a,
            0xccb39980, 0xafbd66b3, 0x664d331a, 0xccb39980, 0x1a00ffe6, 0x80664d33, 0x80008040,
            0x4000bfff, 0xff996633, 0x008040bf,
        ];
        assert_eq!(w, expected, "{w:#010x?}");
        for &(field, v) in fields {
            let step = match FIELDS[field as usize].scale {
                Plain => 0.002,
                Linear(max) => max * 1e-4,
                Sqrt(max) => max * 0.004,
            };
            for (k, &v) in v.iter().enumerate() {
                assert!((get(&w, field, k) - v as f64).abs() <= step, "{} lane {k}", FIELDS[field as usize].name);
            }
        }
    }
}
