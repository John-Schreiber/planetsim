//! Terrain amplification for the focus patch (docs/rendering-and-lod.md,
//! option 4): detail below the patch's 200 m cells, shaped by what the patch
//! simulated rather than plain noise, baked into a texture and a finer mesh.
//!
//! - **Relief:** the patch's heights, bilinear, plus detail whose size
//!   follows the local slope, with gullies drawn out along the flow
//!   direction (ridged noise stretched downslope), so steep ground gets
//!   furrowed walls and flats stay calm. Rivers sink into their channels.
//! - **Colour, in layers** (docs/rock-to-ground.md §4): the rock at that
//!   texel's height (so cliffs show their bedding), weathering mottle, the
//!   patch's regolith over it by its thickness and in its own colour (sand,
//!   clay, scree, alluvium), wet ground by rivers, clumped plant cover from
//!   the patch's own plant cover (spread by water, soil and slope in the
//!   patch), then river and sea
//!   water. Roughness and material id follow the same layers.
//! - **Surface for lighting:** slopes at true scale, roughness and a water
//!   mask, so `patch.wesl` lights it with the globe's sun and model (and
//!   water glints) rather than a baked hillshade.
//!
//! Visual only: nothing here feeds back into the patch or the world.

use rayon::prelude::*;
use sim::noise::{Noise, smoothstep};
use sim::patch::{Composition, Patch, REGOLITH_ID, SALT_ID};

/// The baked surface: heights for the mesh (m above sea level, already
/// shifted for display) on a `mesh_n`² grid spanning the patch, and an
/// sRGB RGBA texture on a `tex_n`² grid spanning the same square.
pub(crate) struct Surface {
    pub(crate) mesh_n: usize,
    pub(crate) mesh_h: Vec<f32>,
    pub(crate) tex_n: usize,
    /// Albedo, sRGB; alpha is the material id (`sim::patch::Surface`'s:
    /// the `Rock` discriminant 0-11, regolith 16-19, salt 20; 255 water).
    pub(crate) tex: Vec<u8>,
    /// Surface, linear: slope east and north at true scale (0.5 + slope / 4),
    /// roughness, water.
    pub(crate) surf: Vec<u8>,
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
    /// Regolith colour, linear.
    reg_col: Vec<[f32; 3]>,
    /// Regolith grain's material id.
    reg_id: Vec<u8>,
    /// Regolith fractions: clay, sand, coarse, salt (`RegMix`; sum 1).
    reg_frac: Vec<[f64; 4]>,
    /// PBR roughness of the ground (`Patch::surface`), >= 0.5.
    rough: Vec<f64>,
    /// Mean ground colour over the patch's land (`Patch::surface`), linear.
    mean_col: [f32; 3],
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
        let looks: Vec<sim::patch::Surface> = (0..n * n).into_par_iter().map(|i| p.surface(i)).collect();
        let land = (0..n * n).filter(|&i| p.h[i] > 0.0).count().max(1);
        let has_reg = p.reg.len() == n * n && p.mix.len() == n * n;
        let mut mean_col = [0.0f32; 3];
        for i in (0..n * n).filter(|&i| p.h[i] > 0.0) {
            let c = linear(looks[i].col);
            for k in 0..3 {
                mean_col[k] += c[k] / land as f32;
            }
        }
        let mean_col = mean_col.map(|c| c.max(0.01));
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
            // As `Patch::surface`: a coarse lag on dry ground darkens to a
            // varnished pavement; salt pales the colour by itself.
            reg_col: (0..n * n)
                .map(|i| {
                    if !has_reg {
                        return [0.3; 3];
                    }
                    let m = &p.mix[i];
                    let arid = p.runoff.get(i).map_or(0.0, |r| (1.0 - r / p.params.soil_runoff).clamp(0.0, 1.0));
                    m.col.map(|c| (c * (1.0 - 0.25 * arid * m.coarse)) as f32)
                })
                .collect(),
            reg_id: (0..n * n)
                .map(|i| match &p.mix.get(i) {
                    Some(m) if m.salt > 0.5 => SALT_ID,
                    Some(m) => REGOLITH_ID + m.grain() as u8,
                    None => 0,
                })
                .collect(),
            reg_frac: (0..n * n).map(|i| p.mix.get(i).map_or([0.0, 1.0, 0.0, 0.0], |m| [m.clay, m.sand, m.coarse, m.salt])).collect(),
            rough: looks.iter().map(|l| l.roughness).collect(),
            mean_col,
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

    /// Bilinear sample of a per-cell colour field (a flat grey if the field
    /// is missing).
    fn bil3(&self, f: &[[f32; 3]], fx: f64, fy: f64) -> [f32; 3] {
        let n = self.n;
        if f.len() != n * n {
            return [0.3; 3];
        }
        let (x0, y0) = (fx.floor().clamp(0.0, (n - 1) as f64) as usize, fy.floor().clamp(0.0, (n - 1) as f64) as usize);
        let (x1, y1) = ((x0 + 1).min(n - 1), (y0 + 1).min(n - 1));
        let (u, v) = ((fx - x0 as f64).clamp(0.0, 1.0) as f32, (fy - y0 as f64).clamp(0.0, 1.0) as f32);
        [0, 1, 2].map(|k| {
            let a = f[y0 * n + x0][k] * (1.0 - u) + f[y0 * n + x1][k] * u;
            let b = f[y1 * n + x0][k] * (1.0 - u) + f[y1 * n + x1][k] * u;
            a * (1.0 - v) + b * v
        })
    }

    /// The nearest cell's index.
    fn cell(&self, fx: f64, fy: f64) -> usize {
        (fy.round().clamp(0.0, (self.n - 1) as f64) as usize) * self.n + fx.round().clamp(0.0, (self.n - 1) as f64) as usize
    }

    fn dir_at(&self, fx: f64, fy: f64) -> [f64; 2] {
        self.dir[self.cell(fx, fy)]
    }
}

/// Material id for water, in the albedo's alpha (rocks use their
/// `sim::patch::Rock` discriminant), for per-material detail in the shader
/// later (docs/rock-to-ground.md, 4a).
const MATERIAL_WATER: u8 = 255;

/// Ground colour brighter than this (linear luminance) is snow or ice.
const SNOW_LUMA: f32 = 0.55;


/// Roughness of water (a soft glint, as the globe's sea).
const WATER_ROUGHNESS: f32 = 0.3;

/// The ground's roughness (`Patch::surface`, 0.5 polished bedrock to 0.9
/// loose sand) as patch.wesl uses it: squeezed into 0.86-0.98, so rock
/// reads through colour, with at most a faint sheen on varnished or washed
/// faces (owner: little sheen, no wet shine).
fn shader_roughness(r: f64) -> f32 {
    (0.86 + 0.12 * ((r - 0.5) / 0.4).clamp(0.0, 1.0)) as f32
}


/// Share of the patch's width over which its rim eases into the globe.
const FEATHER: f64 = 0.12;
/// Share of the patch's width, from each edge, where the heights are the
/// starting ones (the near field's): the globe's hole ends there
/// (patchview.rs HOLE = 1 - 2 x this), so the two meet at one height.
const RIM_FLAT: f64 = 0.07;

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

fn mix3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    [0, 1, 2].map(|k| a[k] + (b[k] - a[k]) * t)
}

/// sRGB 0–255 to linear 0–1.
fn linear(c: [f64; 3]) -> [f32; 3] {
    c.map(|x| {
        let v = (x / 255.0) as f32;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    })
}

fn to_srgb8(v: f32) -> u8 {
    let v = v.clamp(0.0, 1.0);
    let s = if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 };
    (s * 255.0 + 0.5) as u8
}

/// Bake the amplified surface. `shift` is subtracted from heights for
/// display (the edges keep their starting level); `ground` is the globe's
/// plant colour there (linear RGB); `weathering` 0 (fresh, cold or dry) … 1
/// (humid tropics), the climate's where the patch was cut.
pub(crate) fn amplify(p: &Patch, h0: &[f64], shift: f64, ground_field: &[[f32; 3]], tex_n: usize, seed: u32, weathering: f64) -> Surface {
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

    // Texture: heights first (for slopes and shading), then colour.
    let step = span / (tex_n - 1) as f64;
    let th: Vec<f64> = (0..tex_n * tex_n)
        .into_par_iter()
        .map(|k| height(&f, &noise, river_lnq, (k % tex_n) as f64 * step, (k / tex_n) as f64 * step))
        .collect();
    let spacing = step * f.dx;
    // Slope over a broad stencil (about 800 m): valley sides, not gullies.
    let broad_r = ((800.0 / spacing).round() as usize).max(1);
    let broad: Vec<f64> = (0..tex_n * tex_n)
        .into_par_iter()
        .map(|k| {
            let (tx, ty) = (k % tex_n, k / tex_n);
            let at = |a: usize, b: usize| th[b * tex_n + a];
            let (x0, x1) = (tx.saturating_sub(broad_r), (tx + broad_r).min(tex_n - 1));
            let (y0, y1) = (ty.saturating_sub(broad_r), (ty + broad_r).min(tex_n - 1));
            let gx = (at(x1, ty) - at(x0, ty)) / ((x1 - x0).max(1) as f64 * spacing);
            let gy = (at(tx, y1) - at(tx, y0)) / ((y1 - y0).max(1) as f64 * spacing);
            (gx * gx + gy * gy).sqrt()
        })
        .collect();
    // Under snow, rock shows on the patch's own steepest ground. The globe's
    // snow is broken by rock on its detail noise's steep spots, wherever the
    // ground is; a fixed slope threshold left a gentle patch blank white (a
    // white square in streaked snow). So rock takes the steepest few tenths
    // of the land, as the globe's does, but never on near-flat ground.
    let (snow_lo, snow_hi) = {
        let mut land: Vec<f64> = (0..tex_n * tex_n).filter(|&k| th[k] > 0.0).map(|k| broad[k]).collect();
        land.sort_by(f64::total_cmp);
        let q = |f: f64| land.get(((land.len() as f64 * f) as usize).min(land.len().saturating_sub(1))).copied().unwrap_or(1.0);
        let lo = q(0.72).max(0.06);
        (lo, q(0.93).max(lo + 0.04))
    };
    let sea_deep = [0.02, 0.07, 0.16];
    let sea_shallow = [0.06, 0.20, 0.26];
    let river = [0.05, 0.14, 0.22];
    let texels: Vec<([u8; 4], [u8; 4])> = (0..tex_n * tex_n)
        .into_par_iter()
        .map(|k| {
            let (tx, ty) = (k % tex_n, k / tex_n);
            let (fx, fy) = (tx as f64 * step, ty as f64 * step);
            let at = |a: usize, b: usize| th[b * tex_n + a];
            let gx = (at((tx + 1).min(tex_n - 1), ty) - at(tx.saturating_sub(1), ty)) / (2.0 * spacing);
            let gy = (at(tx, (ty + 1).min(tex_n - 1)) - at(tx, ty.saturating_sub(1))) / (2.0 * spacing);
            let slope = (gx * gx + gy * gy).sqrt();
            let z = th[k];
            let (x, y) = (fx * f.dx, fy * f.dx);
            let ground = f.bil3(ground_field, fx, fy);
            let fine = noise.fbm([x / 120.0, y / 120.0, 4.2], 3) as f32;
            let patchy = noise.fbm([x / 450.0, y / 450.0, 9.1], 3) as f32;

            // (albedo, roughness, water, material id)
            let (rgb, rough, water, id) = if z <= 0.0 {
                // Sea: deeper is darker; a little texture on the shallows.
                (mix3(sea_shallow, sea_deep, smoothstep(0.0, 60.0, -z) as f32 * (1.0 + 0.1 * fine)), WATER_ROUGHNESS, 1.0, MATERIAL_WATER)
            } else {
                // 1. Rock at this height (bedding shows on walls).
                let depth = p.params.datum + f.bil(&f.lifted, fx, fy) - z;
                let kind = p.geo.rock(x, y, depth);
                let rock = linear(kind.props().col);
                // 2. Weathering mottle.
                let rock_c = rock.map(|v| v * (0.88 + 0.18 * fine));
                // 3. Regolith over it, by its thickness, in its own colour
                // (sand pale, clay darker, scree flecked with its parent).
                let o = (f.bil(&f.reg_o, fx, fy) * (0.85 + 0.3 * patchy as f64)).clamp(0.0, 1.0) as f32;
                let reg_c = f.bil3(&f.reg_col, fx, fy).map(|v| v * (0.92 + 0.12 * fine));
                let local = mix3(rock_c, reg_c, o);
                // The globe's colour stays the truth on average: the ground
                // takes it, times the local ground's colour relative to the
                // patch's mean, so red beds show redder and quartz sand
                // paler than their surroundings (and bedding as bands)
                // without the patch's square standing out from the globe.
                // Steep bare rock shows more of its own colour.
                let luma = |c: [f32; 3]| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
                let rel = [0, 1, 2].map(|k| (local[k] / f.mean_col[k]).clamp(0.45, 2.0));
                let exposed = smoothstep(0.25, 0.7, slope) as f32 * (1.0 - o);
                let mut c = mix3([0, 1, 2].map(|k| ground[k] * rel[k]), local, 0.6 * exposed);
                // Where the globe shows snow its colour is the snow's, not
                // the ground's: the ground beneath is the local one, and the
                // snow lies on it below (gentle ground white, steep dark).
                let snowy = smoothstep(SNOW_LUMA as f64 - 0.1, SNOW_LUMA as f64, luma(ground) as f64) as f32;
                c = mix3(c, local, snowy);
                let cell = f.cell(fx, fy);
                let rough = shader_roughness(f.rough[cell]);
                let ground_id = if o >= 0.5 { f.reg_id[cell] } else { kind as u8 };

                // 4. Wet ground beside rivers: darker (no shine).
                let lnq = f.bil(&f.logq, fx, fy);
                let wet = smoothstep(river_lnq - 1.5, river_lnq, lnq) as f32;
                c = c.map(|v| v * (1.0 - 0.3 * wet));
                // 5. Plants on gentle ground, in fine soft clumps, taking
                // the globe's plant colour; or, where the globe shows snow,
                // snow lying on gentle ground with rock on the steep.
                if luma(ground) > SNOW_LUMA {
                    // By the broad slope (each texel's freckled the snow
                    // with every gully), ranked within the patch (above);
                    // the steepest keep some snow, as on the globe.
                    let bare = smoothstep(snow_lo, snow_hi, broad[k] * (0.9 + 0.2 * patchy as f64)) as f32;
                    let lying = (1.0 - 0.7 * bare) * (0.85 + 0.15 * fine);
                    // The rock between in the globe's grey for rock on
                    // steep snowy ground, with a little of its own hue.
                    let grey = [0.22, 0.20, 0.18].map(|g: f32| g * (0.85 + 0.3 * fine));
                    let under = mix3(grey, [0, 1, 2].map(|i| grey[i] * (c[i] / luma(c).max(0.02)).clamp(0.6, 1.6)), 0.35);
                    c = mix3(under, ground, lying);
                } else {
                    // The patch's own cover (it spreads the world's by
                    // water, soil and slope); thinner on steep texels.
                    let cover = (f.bil(&f.cover, fx, fy) * (1.0 - smoothstep(0.2, 0.5, slope))) as f32;
                    let clumps = 0.75 + 0.25 * (0.6 * patchy + 0.8 * fine);
                    let green = ground.map(|v| v * (0.85 + 0.3 * fine));
                    c = mix3(c, green, (cover * clumps).clamp(0.0, 1.0));
                }

                // 6. River water.
                let r = smoothstep(river_lnq, river_lnq + 0.4, lnq) as f32;
                let id = if r > 0.5 { MATERIAL_WATER } else { ground_id };
                (mix3(c, river, r), rough + (WATER_ROUGHNESS - rough) * r, r, id)
            };
            // No colour or slope fade at the rim: the patch's rim fades out
            // over the near field drawn under it (patch.wesl), so each keeps
            // its own texture and the two cross-fade (fading to the cell's
            // flat colour here showed as a pale, smooth band).
            let c = rgb.map(to_srgb8);
            // Slopes at true scale (the shader scales them by the relief
            // shown): ±2 maps to 0–1.
            let enc = |g: f64| ((0.5 + 0.25 * g).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            let sur = [enc(gx), enc(gy), (rough.clamp(0.0, 1.0) * 255.0 + 0.5) as u8, (water * 255.0 + 0.5) as u8];
            ([c[0], c[1], c[2], id], sur)
        })
        .collect();
    let tex = texels.iter().flat_map(|t| t.0).collect();
    let surf = texels.iter().flat_map(|t| t.1).collect();
    Surface { mesh_n, mesh_h, tex_n, tex, surf, ground }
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
