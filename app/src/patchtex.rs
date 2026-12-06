//! Terrain amplification for the focus patch (docs/rendering-and-lod.md,
//! option 4): detail below the patch's 200 m cells, shaped by what the patch
//! simulated rather than plain noise, baked into a finer mesh and ground
//! composition words for the patch overlay (`patchview::OverlayMaterial`).
//!
//! - **Relief:** the patch's heights, bilinear, plus detail whose size
//!   follows the local slope, with gullies drawn out along the flow
//!   direction (ridged noise stretched downslope), so steep ground gets
//!   furrowed walls and flats stay calm. Rivers sink into their channels.
//! - **Ground words:** per-node rock/regolith mineral composition deltas,
//!   relative colour, and plant cover packed for the globe shader's overlay
//!   path (`docs/patch-overlay.md`).
//!
//! Visual only: nothing here feeds back into the patch or the world.

use rayon::prelude::*;
use sim::noise::{Noise, smoothstep};
use sim::patch::{Composition, Patch};

/// The baked surface: heights for the mesh (m above sea level, already
/// shifted for display) and ground composition words on a `mesh_n`² grid
/// spanning the patch.
pub(crate) struct Surface {
    pub(crate) mesh_n: usize,
    pub(crate) mesh_h: Vec<f32>,
    /// Per mesh node, the ground for the overlay (docs/patch-overlay.md):
    /// the globe's composition words A, B and C (`sim::ground::ground_words`:
    /// quartz, feldspar, clay, carbonate; mafic, evaporite, fe, ox; corg,
    /// regolith cover, wetness, grain) as this node's difference from the
    /// patch's mean, plus 0.5; then its ground colour relative to the
    /// patch's mean (each channel / 2) and its plant cover. Each packed as
    /// unorm8x4. The cells' words stay the truth on average (the patch's
    /// geology and the globe's estimate of the cell's rock differ, and the
    /// square showed as a darker blob); the patch adds its own variation.
    pub(crate) ground: Vec<[u32; 4]>,
}

/// Per-cell fields the samplers interpolate.
struct Fields {
    n: usize,
    dx: f64,
    h: Vec<f64>,
    slope: Vec<f64>,
    dir: Vec<[f64; 2]>,
    logq: Vec<f64>,
    cover: Vec<f64>,
    lifted: Vec<f64>,
    /// Regolith opacity, `1 - exp(-reg / 0.1 m)` (as `Patch::surface`).
    reg_o: Vec<f64>,
    /// Regolith fractions: clay, sand, coarse, salt (`RegMix`; sum 1).
    reg_frac: Vec<[f64; 4]>,
}

impl Fields {
    fn new(p: &Patch) -> Fields {
        let n = p.g.n;
        let dx = p.g.dx;
        let at = |x: usize, y: usize| p.h[y * n + x];
        let grad = |i: usize| {
            let (x, y) = (i % n, i / n);
            let gx = (at((x + 1).min(n - 1), y) - at(x.saturating_sub(1), y)) / (2.0 * dx);
            let gy = (at(x, (y + 1).min(n - 1)) - at(x, y.saturating_sub(1))) / (2.0 * dx);
            [gx, gy]
        };
        let slope = (0..n * n).map(|i| {
            let g = grad(i);
            (g[0] * g[0] + g[1] * g[1]).sqrt()
        });
        // Downslope direction, smoothed over the neighbours so gullies bend
        // rather than snap at cell edges.
        let raw: Vec<[f64; 2]> = (0..n * n)
            .map(|i| {
                let g = grad(i);
                let l = (g[0] * g[0] + g[1] * g[1]).sqrt();
                if l > 1e-6 { [-g[0] / l, -g[1] / l] } else { [1.0, 0.0] }
            })
            .collect();
        let dir = (0..n * n)
            .map(|i| {
                let (x, y) = ((i % n) as i64, (i / n) as i64);
                let mut s = [0.0, 0.0];
                for (ox, oy) in [(0, 0), (1, 0), (-1, 0), (0, 1), (0, -1)] {
                    let (a, b) = ((x + ox).clamp(0, n as i64 - 1) as usize, (y + oy).clamp(0, n as i64 - 1) as usize);
                    let d = raw[b * n + a];
                    s[0] += d[0];
                    s[1] += d[1];
                }
                let l = (s[0] * s[0] + s[1] * s[1]).sqrt().max(1e-9);
                [s[0] / l, s[1] / l]
            })
            .collect();
        let q = &p.flow.q;
        let has_reg = p.reg.len() == n * n && p.mix.len() == n * n;
        Fields {
            n,
            dx,
            h: p.h.clone(),
            slope: slope.collect(),
            dir,
            logq: (0..n * n).map(|i| q.get(i).map_or(0.0, |&v| (v.max(1.0)).ln())).collect(),
            cover: if p.cover.len() == n * n { p.cover.clone() } else { vec![0.0; n * n] },
            lifted: p.lifted.clone(),
            reg_o: (0..n * n).map(|i| if has_reg { 1.0 - (-p.reg[i] / 0.1).exp() } else { 0.0 }).collect(),
            reg_frac: (0..n * n).map(|i| p.mix.get(i).map_or([0.0, 1.0, 0.0, 0.0], |m| [m.clay, m.sand, m.coarse, m.salt])).collect(),
        }
    }

    /// Bilinear sample of a per-cell field at cell coordinates.
    fn bil(&self, f: &[f64], fx: f64, fy: f64) -> f64 {
        let n = self.n;
        let (x0, y0) = (fx.floor().clamp(0.0, (n - 1) as f64), fy.floor().clamp(0.0, (n - 1) as f64));
        let (x0, y0) = (x0 as usize, y0 as usize);
        let (x1, y1) = ((x0 + 1).min(n - 1), (y0 + 1).min(n - 1));
        let (u, v) = ((fx - x0 as f64).clamp(0.0, 1.0), (fy - y0 as f64).clamp(0.0, 1.0));
        let a = f[y0 * n + x0] * (1.0 - u) + f[y0 * n + x1] * u;
        let b = f[y1 * n + x0] * (1.0 - u) + f[y1 * n + x1] * u;
        a * (1.0 - v) + b * v
    }

    /// The nearest cell's index.
    fn cell(&self, fx: f64, fy: f64) -> usize {
        (fy.round().clamp(0.0, (self.n - 1) as f64) as usize) * self.n + fx.round().clamp(0.0, (self.n - 1) as f64) as usize
    }

    fn dir_at(&self, fx: f64, fy: f64) -> [f64; 2] {
        self.dir[self.cell(fx, fy)]
    }
}

/// Share of the patch's width over which its rim eases into the globe.
const FEATHER: f64 = 0.12;
/// Share of the patch's width, from each edge, where the heights are the
/// starting ones (the near field's): the globe's hole ends there
/// (patchview.rs HOLE = 1 - 2 x this), so the two meet at one height.
pub(crate) const RIM_FLAT: f64 = 0.07;

/// Discharge (m³/yr) above which a cell is drawn as river, from the patch.
fn river_threshold(p: &Patch) -> f64 {
    let max_in = p.inflows.iter().map(|x| x.1).fold(0.0, f64::max);
    (0.02 * max_in).max(2.0e9)
}

/// The amplified height at cell coordinates (m above sea level).
fn height(f: &Fields, noise: &Noise, river_lnq: f64, fx: f64, fy: f64) -> f64 {
    let base = f.bil(&f.h, fx, fy);
    let (x, y) = (fx * f.dx, fy * f.dx);
    let slope = f.bil(&f.slope, fx, fy);
    // Detail grows with the relief across a cell, a few m on flats to tens
    // of m on walls; none under the sea.
    let relief = (slope * f.dx).min(200.0);
    let amp = (3.0 + 0.35 * relief) * smoothstep(-5.0, 15.0, base);
    let iso = noise.fbm([x / 900.0, y / 900.0, 1.7], 4);
    // Gullies: crests and furrows running downslope.
    let d = f.dir_at(fx, fy);
    let along = x * d[0] + y * d[1];
    let across = -x * d[1] + y * d[0];
    let gully = noise.ridged([across / 260.0, along / 1400.0, 7.3], 3) - 0.45;
    let steep = smoothstep(0.04, 0.25, slope);
    let mut h = base + amp * (0.6 * iso + 0.9 * steep * gully);
    // Rivers sit a little into their channels.
    let lnq = f.bil(&f.logq, fx, fy);
    if lnq > river_lnq && base > 0.0 {
        h -= 3.0 * smoothstep(river_lnq, river_lnq + 1.0, lnq);
    }
    h
}

/// sRGB 0–255 to linear 0–1.
fn linear(c: [f64; 3]) -> [f32; 3] {
    c.map(|x| {
        let v = (x / 255.0) as f32;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    })
}

/// Bake the amplified surface. `shift` is subtracted from heights for
/// display (the edges keep their starting level); `weathering` 0 (fresh,
/// cold or dry) … 1 (humid tropics), the climate's where the patch was cut.
pub(crate) fn amplify(p: &Patch, h0: &[f64], shift: f64, seed: u32, weathering: f64) -> Surface {
    let f = Fields::new(p);
    let noise = Noise::new(seed ^ 0x007e_55a1);
    let n = f.n;
    let span = (n - 1) as f64;
    let river_lnq = river_threshold(p).ln();

    // Mesh: twice as fine as the cells. Its outer rim eases back to the
    // heights the patch was cut from (the globe's own surface), so the patch
    // meets the land around it however its interior has grown; at the
    // globe's relief exaggeration a few hundred metres would stand as a wall.
    let mesh_n = 2 * n - 1;
    let mesh_h: Vec<f32> = (0..mesh_n * mesh_n)
        .into_par_iter()
        .map(|k| {
            let (fx, fy) = ((k % mesh_n) as f64 * 0.5, (k / mesh_n) as f64 * 0.5);
            let inner = height(&f, &noise, river_lnq, fx, fy) - shift;
            let rim = fx.min(fy).min(span - fx).min(span - fy) / span;
            let w = smoothstep(RIM_FLAT, RIM_FLAT + FEATHER, rim);
            let outer = if h0.len() == n * n { f.bil(h0, fx, fy) } else { inner };
            (outer + (inner - outer) * w) as f32
        })
        .collect();
    let ground = ground_words(p, &f, river_lnq, mesh_n, weathering);
    Surface { mesh_n, mesh_h, ground }
}

/// unorm8x4, as WGSL's `unpack4x8unorm` reads it (first value lowest).
fn pack4(v: [f64; 4]) -> u32 {
    let b = v.map(|x| (x.clamp(0.0, 1.0) * 255.0 + 0.5) as u32);
    b[0] | (b[1] << 8) | (b[2] << 16) | (b[3] << 24)
}

/// The ground at each mesh node in the globe's words (see `Surface::ground`).
/// What shows is the rock at that height (dd's geology), under the
/// patch's regolith by its cover; the regolith is weathered from that rock
/// (`Composition::of_regolith`, as the globe's cells: the same
/// vocabulary on both sides of the patch's rim).
fn ground_words(p: &Patch, f: &Fields, river_lnq: f64, mesh_n: usize, weathering: f64) -> Vec<[u32; 4]> {
    // (composition, regolith cover, wetness, grain, plant cover)
    #[allow(clippy::type_complexity)]
    let nodes: Vec<(Option<(Composition, f64, f64, f64)>, f64)> = (0..mesh_n * mesh_n)
        .into_par_iter()
        .map(|k| {
            let (fx, fy) = ((k % mesh_n) as f64 * 0.5, (k / mesh_n) as f64 * 0.5);
            let cover = f.bil(&f.cover, fx, fy).clamp(0.0, 1.0);
            let z = f.bil(&f.h, fx, fy);
            if z <= 0.0 {
                return (None, cover);
            }
            let (x, y) = (fx * f.dx, fy * f.dx);
            let depth = p.params.datum + f.bil(&f.lifted, fx, fy) - z;
            let rock = Composition::of_rock(p.geo.rock(x, y, depth));
            let o = f.bil(&f.reg_o, fx, fy).clamp(0.0, 1.0);
            let fr = f.reg_frac[f.cell(fx, fy)];
            let reg = Composition::of_regolith(&rock, fr, weathering);
            let comp = Composition::mix(&[(rock, 1.0 - o), (reg, o)]);
            // Wet beside rivers, wettest in them.
            let wet = smoothstep(river_lnq - 1.5, river_lnq + 0.4, f.bil(&f.logq, fx, fy));
            // Coarseness as the globe's (`sim::ground`): sand 0.4, coarse 1.
            let grain = 0.4 * fr[1] + fr[2];
            (Some((comp, o, wet, grain)), cover)
        })
        .collect();
    let colour = |c: &Composition| linear(c.colour());
    let words = |c: &Composition, o: f64, wet: f64, grain: f64| -> [f64; 12] {
        [c.quartz, c.feldspar, c.clay, c.carbonate, c.mafic, c.evaporite, c.fe, c.ox, c.corg, o, wet, grain]
    };
    let land: Vec<([f32; 3], [f64; 12])> = nodes.iter().filter_map(|n| n.0.as_ref().map(|g| (colour(&g.0), words(&g.0, g.1, g.2, g.3)))).collect();
    let count = land.len().max(1) as f64;
    let mean = [0, 1, 2].map(|k| (land.iter().map(|c| c.0[k] as f64).sum::<f64>() / count).max(0.01));
    let mean_w: [f64; 12] = std::array::from_fn(|k| land.iter().map(|c| c.1[k]).sum::<f64>() / count);
    nodes
        .into_par_iter()
        .map(|(g, cover)| match g {
            Some((c, o, wet, grain)) => {
                let col = colour(&c);
                let rel = [0, 1, 2].map(|k| (col[k] as f64 / mean[k]).clamp(0.0, 2.0) / 2.0);
                let w = words(&c, o, wet, grain);
                let d: [f64; 12] = std::array::from_fn(|k| 0.5 + w[k] - mean_w[k]);
                [
                    pack4([d[0], d[1], d[2], d[3]]),
                    pack4([d[4], d[5], d[6], d[7]]),
                    pack4([d[8], d[9], d[10], d[11]]),
                    pack4([rel[0], rel[1], rel[2], cover]),
                ]
            }
            None => {
                let mid = pack4([0.5; 4]);
                [mid, mid, mid, pack4([0.5, 0.5, 0.5, cover])]
            }
        })
        .collect()
}
