//! Regolith mix, weathering, surface appearance, vegetation cover, wind
//! transport, and hillslope creep/cliff retreat.

use rayon::prelude::*;

use super::super::MaterialId;
use super::super::geology::{Grain, core_materials, to_linear, to_srgb};
use super::{Patch, PatchParams};
use crate::dmath::DetMath;
use crate::noise::smoothstep;

/// What a cell's regolith is made of: a mass-weighted mix of everything
/// that weathered into it or fell or crept onto it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RegMix {
    /// Colour, linear RGB 0–1.
    pub col: [f64; 3],
    /// Fractions of clay, sand, coarse (scree, gravel) and salt (evaporite
    /// crust); they sum to 1.
    pub clay: f64,
    pub sand: f64,
    pub coarse: f64,
    pub salt: f64,
    /// Phosphorus of the parent rocks, 0–1.
    pub p: f64,
}

impl RegMix {
    /// The crust a drying lake leaves: white evaporite salts, derived from
    /// `core:evaporite` in `data/materials.toml`.
    pub fn salt() -> Self {
        let pr = core_materials().evaporite.props();
        RegMix { col: to_linear(pr.col), clay: 0.0, sand: 0.0, coarse: 0.0, salt: 1.0, p: 0.0 }
    }

    /// Take `e` m of sand out of `r` m of regolith of this mix: what stays
    /// is coarser (a lag, then a desert pavement).
    fn lose_sand(&mut self, r: f64, e: f64) {
        let left = r - e;
        if left <= 1e-9 {
            return;
        }
        let k = r / left;
        self.sand = ((self.sand * r - e) / left).max(0.0);
        self.clay *= k;
        self.coarse *= k;
        self.salt *= k;
    }

    /// What weathering of `rock` in place makes: its grain, its colour
    /// (sand paler, as sorting and bleaching leave it; clay a little darker).
    pub fn weathered(rock: MaterialId) -> Self {
        Self::table()[rock.0 as usize].0
    }

    /// What falls off a face of `rock`: blocks for strong rock, its own
    /// regolith for weak rock that falls apart.
    pub fn talus(rock: MaterialId) -> Self {
        Self::table()[rock.0 as usize].1
    }

    /// (weathered, talus) per material, worked out once.
    fn table() -> &'static [(RegMix, RegMix)] {
        static TABLE: std::sync::OnceLock<Vec<(RegMix, RegMix)>> = std::sync::OnceLock::new();
        TABLE.get_or_init(|| {
            let n = sim_detail::tables::materials().rows.len();
            (0..n)
                .map(|i| {
                    let pr = MaterialId(i as u16).props();
                    let [clay, sand, coarse] = pr.grain.fractions();
                    let lin = to_linear(pr.col);
                    let col = lin.map(|c| (c + (1.0 - c) * 0.12 * sand) * (1.0 - 0.08 * clay));
                    let weathered = RegMix { col, clay, sand, coarse, salt: 0.0, p: pr.comp.p };
                    let mut talus = weathered;
                    if pr.sc >= 1.5 {
                        talus.col = lin;
                        (talus.clay, talus.sand, talus.coarse) = (0.1, 0.15, 0.75);
                    }
                    (weathered, talus)
                })
                .collect()
        })
    }

    /// `self` (`a` m of it) with `b` m of `other` added.
    pub(super) fn blend(&mut self, a: f64, other: &RegMix, b: f64) {
        if b <= 0.0 {
            return;
        }
        let t = b / (a.max(0.0) + b);
        let l = |x: f64, y: f64| x + (y - x) * t;
        for k in 0..3 {
            self.col[k] = l(self.col[k], other.col[k]);
        }
        self.clay = l(self.clay, other.clay);
        self.sand = l(self.sand, other.sand);
        self.coarse = l(self.coarse, other.coarse);
        self.salt = l(self.salt, other.salt);
        self.p = l(self.p, other.p);
    }

    /// The grain class that dominates, for the material id.
    pub fn grain(&self) -> Grain {
        if self.coarse > 0.5 {
            Grain::Scree
        } else if self.coarse > 0.2 {
            Grain::Grit
        } else if self.sand > self.clay {
            Grain::Sand
        } else {
            Grain::Clay
        }
    }
}

/// How a cell's ground looks (docs/deprecated/rock-to-ground.md §4 and §4a), baked
/// per publish, never per frame.
#[derive(Clone, Copy, Debug)]
pub struct Surface {
    /// Base colour, sRGB 0–255: weathered rock under regolith by its cover.
    pub col: [f64; 3],
    /// PBR roughness, ≥ 0.5 (the owner wants little sheen).
    pub roughness: f64,
    /// Material id: the interned `MaterialId.0` where rock shows, or
    /// `REGOLITH_ID + Grain` where regolith covers it, or `SALT_ID` on a
    /// salt crust.
    pub material: u16,
    /// Regolith thickness, m.
    pub regolith: f64,
}

/// First material id of regolith (see `Surface::material`).
pub const REGOLITH_ID: u16 = 0xF000;
/// Material id of a salt crust.
pub const SALT_ID: u16 = REGOLITH_ID + 4;

impl Patch {
    /// Erodibility (relative to the base K) of cell `i` with `rock` on top:
    /// the rock's, or the regolith's where it covers it. Fine regolith is
    /// easy to move; a coarse scree apron armours the weak rock under it.
    pub(super) fn erodibility(&self, i: usize, rock: MaterialId) -> f64 {
        let kr = rock.props().k;
        if !self.params.regolith || self.reg[i] <= 0.0 {
            return kr;
        }
        let f = 1.0 - (-self.reg[i] / self.params.armour_h).exp_d();
        let m = &self.mix[i];
        let roots = 1.0 - self.params.root_hold * self.cover[i];
        let kreg = (self.params.soil_k * (m.clay + m.sand + m.salt) + self.params.scree_k * m.coarse) * roots;
        kr + (kreg - kr) * f
    }

    /// Lower cell `i` by `cut` m, regolith first, then rock (`rock` on top).
    /// Returns what came off: (m of regolith, m of rock).
    pub(super) fn take(&mut self, i: usize, cut: f64) -> (f64, f64) {
        let from_reg = cut.min(self.reg[i]).max(0.0);
        self.reg[i] -= from_reg;
        self.h[i] -= cut;
        (from_reg, cut - from_reg)
    }

    /// Drop `amount` m of loose material of kind `m` on cell `j`. Into the
    /// sea or an outlet it is gone; into a big river it joins the load.
    pub(super) fn drop_on(&mut self, j: usize, amount: f64, m: &RegMix) {
        if amount <= 0.0 {
            return;
        }
        let vol = amount * self.g.dx * self.g.dx;
        if self.is_base[j] {
            self.sed.side_in += vol;
            self.sed.exported += vol;
            return;
        }
        if self.flow.q.get(j).is_some_and(|&q| q > self.params.channel_q) {
            if self.params.sediment {
                self.load_mix[j].blend(self.load[j], m, vol);
                self.load[j] += vol;
                self.sed.side_in += vol;
            }
            return;
        }
        self.mix[j].blend(self.reg[j], m, amount);
        self.reg[j] += amount;
        self.h[j] += amount;
    }

    /// What a cell sheds when `reg_part` m of its regolith and `rock_part`
    /// m of its rock (`rock` on top) come off together.
    pub(super) fn shed_mix(&self, i: usize, reg_part: f64, rock_part: f64, rock: MaterialId) -> RegMix {
        let mut m = RegMix::talus(rock);
        m.blend(rock_part, &self.mix[i], reg_part);
        m
    }

    /// Soil production: bare rock turns into regolith fastest, and slower
    /// under cover (Heimsath et al. 1997). Limestone and salt mostly
    /// dissolve, so the ground lowers as they weather.
    pub(super) fn produce(&mut self, top: &[MaterialId], dt: f64) {
        let area = self.g.dx * self.g.dx;
        let Patch { h, reg, mix, is_base, runoff, dissolved, cover, params: p, .. } = self;
        h.par_iter_mut().zip(reg.par_iter_mut()).zip(mix.par_iter_mut()).zip(dissolved.par_iter_mut()).enumerate().for_each(|(i, (((h, reg), mix), sol))| {
            if is_base[i] {
                return;
            }
            let pr = top[i].props();
            let clim = (runoff[i] / p.soil_runoff).clamp(0.25, 2.0);
            let roots = 1.0 + p.root_weather * cover[i];
            let lost = p.soil_p0 * pr.weathering * clim * roots * (-*reg / p.soil_h0).exp_d() * dt;
            let gained = lost * pr.yield_;
            mix.blend(*reg, &RegMix::weathered(top[i]), gained);
            *reg += gained;
            *h += gained - lost;
            // What doesn't stay as regolith leaves in solution.
            *sol += (lost - gained) * area;
        });
    }

    /// How cell `i`'s ground looks: weathered rock (darkened by varnish on
    /// steep dry faces) under its regolith, by how thickly it covers.
    pub fn surface(&self, i: usize) -> Surface {
        let rock = self.top_rock(i);
        let pr = rock.props();
        let n = self.g.n;
        let (x, y) = (i % n, i / n);
        let at = |a: usize, b: usize| self.h[b * n + a];
        let gx = (at((x + 1).min(n - 1), y) - at(x.saturating_sub(1), y)) / (2.0 * self.g.dx);
        let gy = (at(x, (y + 1).min(n - 1)) - at(x, y.saturating_sub(1))) / (2.0 * self.g.dx);
        let steep = smoothstep(0.3, 1.0, (gx * gx + gy * gy).sqrt());
        let arid = (1.0 - self.runoff[i] / self.params.soil_runoff).clamp(0.0, 1.0);
        let face = to_linear(pr.col).map(|c| c * (1.0 - 0.2 * arid * steep));
        let reg = self.reg[i];
        let o = 1.0 - (-reg / 0.1).exp_d();
        let m = &self.mix[i];
        let grain = m.grain();
        let grain_rough = match grain {
            Grain::Clay => 0.85,
            Grain::Sand => 0.9,
            Grain::Grit => 0.85,
            Grain::Scree => 0.75,
        };
        let grain_rough = grain_rough + (0.7 - grain_rough) * m.salt;
        // A coarse lag on dry ground darkens to a varnished pavement.
        let ground = m.col.map(|c| c * (1.0 - 0.25 * arid * m.coarse));
        let material = if o < 0.5 {
            rock.0
        } else if m.salt > 0.5 {
            SALT_ID
        } else {
            REGOLITH_ID + grain as u16
        };
        Surface {
            col: to_srgb([0, 1, 2].map(|k| face[k] + (ground[k] - face[k]) * o)),
            roughness: (pr.roughness + (grain_rough - pr.roughness) * o).max(0.5),
            material,
            regolith: reg,
        }
    }

    /// Soil fertility at cell `i`, 0–1: phosphorus from the parent rocks,
    /// held by deep, clay-rich regolith, lost to leaching where runoff is
    /// high, poisoned by salt; bare rock gives a little (lichens, cracks).
    pub fn fertility(&self, i: usize) -> f64 {
        let m = &self.mix[i];
        let depth = 1.0 - (-self.reg[i] / 0.3).exp_d();
        let retain = 0.4 + 0.6 * m.clay;
        let leach = (-(self.runoff[i] - 0.8).max(0.0)).exp_d();
        let bare = 0.1 * self.top_rock(i).props().comp.p;
        let fresh = (1.0 - m.salt) * (1.0 - m.salt);
        (((1.0 - (-3.0 * m.p * depth * retain).exp_d()) * leach + bare) * fresh).clamp(0.0, 1.0)
    }

    /// Plants (docs/deprecated/rock-to-ground.md §3). The world's regional cover is
    /// spread over the patch by how well each cell suits plants: water
    /// gathered from upslope (green ribbons along washes and floors),
    /// nutrients (phosphorus held by clay, none on salt) and gentle slopes.
    /// The spread sums back to the regional cover, then each cell is held to
    /// what its soil can root (bare rock, none), so stripped ground stays
    /// bare until soil forms again. Cover moves toward that over
    /// `plant_tau` years.
    pub(super) fn grow(&mut self, dt: f64) {
        let n2 = self.h.len();
        let area = self.g.dx * self.g.dx;
        let (h, reg, mix, is_base, runoff, regional, g, q) =
            (&self.h, &self.reg, &self.mix, &self.is_base, &self.runoff, &self.cover_regional, &self.g, &self.flow.q);
        let suits: Vec<f64> = (0..n2)
            .into_par_iter()
            .map(|i| {
                if is_base[i] {
                    return 0.0;
                }
                let m = &mix[i];
                let fresh = (1.0 - m.salt) * (1.0 - m.salt);
                let nutrient = (0.2 + m.p) * (0.5 + 0.5 * m.clay) * fresh;
                let own = (runoff[i] * area).max(1.0);
                let wet = (1.0 + 0.4 * (q.get(i).copied().unwrap_or(0.0) / own).max(1.0).ln_d()).min(3.0);
                let s = g.nbrs(i).map(|(j, d)| (h[i] - h[j]) / d).fold(0.0, f64::max);
                let gentle = 1.0 - 0.8 * smoothstep(0.3, 1.0, s);
                nutrient * wet * gentle
            })
            .collect();
        // Serial sums, for determinism.
        let (mut total, mut weighted) = (0.0, 0.0);
        for i in 0..n2 {
            if !is_base[i] {
                total += regional[i];
                weighted += regional[i] * suits[i];
            }
        }
        let k = 1.0 - (-dt / self.params.plant_tau.max(1e-6)).exp_d();
        if total <= 0.0 || weighted <= 0.0 {
            self.cover.iter_mut().zip(regional).for_each(|(c, &r)| *c += (r - *c) * k);
            return;
        }
        let norm = total / weighted;
        self.cover.par_iter_mut().enumerate().for_each(|(i, c)| {
            let soil = 1.0 - (-reg[i] / 0.15).exp_d();
            let target = if is_base[i] { 0.0 } else { (regional[i] * suits[i] * norm * soil).clamp(0.0, 1.0) };
            *c += (target - *c) * k;
        });
    }

    /// Wind (docs/deprecated/rock-to-ground.md §2.6): a deterministic, continuous take
    /// on Werner's (1995) slab model. Dry, bare, sandy ground outside a lee
    /// gives up sand (as the cube of the wind speed, never more than it
    /// has). Moving sand hops `wind_hop` downwind: one or more cells along
    /// the wind's major axis, split between the two cells nearest where it
    /// lands across it. At each landing a share settles: all of it in a lee
    /// (behind a 15° shadow line), in a river or the sea, or before a steep
    /// rise; most on sand or plants; less on bare ground and pavement, so
    /// sand gathers where sand is. What crosses the edge is gone. One sweep
    /// along the major axis, downwind, from the state before.
    pub(super) fn blow(&mut self, dt: f64) {
        let [ux, uy] = self.wind;
        let speed = (ux * ux + uy * uy).sqrt();
        if speed < 0.1 {
            return;
        }
        let (wx, wy) = (ux / speed, uy / speed);
        let p = &self.params;
        let (n, dx) = (self.g.n, self.g.dx);
        let (ni, n2) = (n as i64, n * n);
        let force = (speed / 6.0) * (speed / 6.0) * (speed / 6.0);
        let at = |i: usize, (da, db): (i64, i64)| -> Option<usize> {
            let (a, b) = ((i % n) as i64 + da, (i / n) as i64 + db);
            (a >= 0 && b >= 0 && a < ni && b < ni).then(|| (b * ni + a) as usize)
        };
        // A hop's two landing cells (offsets) and their shares.
        let x_major = wx.abs() >= wy.abs();
        let (hx, hy) = (wx * p.wind_hop / dx, wy * p.wind_hop / dx);
        let land: [((i64, i64), f64); 2] = if x_major {
            let (s, f) = (hx.round() as i64, hy.floor());
            [((s, f as i64), 1.0 - (hy - f)), ((s, f as i64 + 1), hy - f)]
        } else {
            let (s, f) = (hy.round() as i64, hx.floor());
            [((f as i64, s), 1.0 - (hx - f)), ((f as i64 + 1, s), hx - f)]
        };
        // Upwind ground within 1 km casting the lee: a 15° shadow line.
        const SHADOW: f64 = 0.27;
        let upwind: Vec<((i64, i64), f64)> =
            (1..=10).map(|k| ((-(wx * k as f64).round() as i64, -(wy * k as f64).round() as i64), SHADOW * k as f64 * dx)).collect();
        let (h, reg, mix, cover, runoff, is_base, q) = (&self.h, &self.reg, &self.mix, &self.cover, &self.runoff, &self.is_base, &self.flow.q);
        // What each cell gives up, and the share of arriving sand it keeps.
        let (lift, keep): (Vec<f64>, Vec<f64>) = (0..n2)
            .into_par_iter()
            .map(|i| {
                let lee = upwind.iter().any(|&(o, rise)| at(i, o).is_some_and(|u| h[u] - h[i] > rise));
                if lee || is_base[i] || q.get(i).is_some_and(|&q| q > p.channel_q) {
                    return (0.0, 1.0);
                }
                let steep_ahead = land.iter().any(|&(o, _)| at(i, o).is_some_and(|t| h[t] - h[i] > 0.35 * p.wind_hop));
                let s = if steep_ahead {
                    1.0
                } else {
                    let s = if reg[i] * mix[i].sand > 0.05 { 0.6 } else { 0.2 };
                    s + (1.0 - s) * 0.6 * cover[i]
                };
                if reg[i] <= 0.0 {
                    return (0.0, s);
                }
                let arid = (1.0 - runoff[i] / p.wind_runoff).clamp(0.0, 1.0);
                let bare = (1.0 - cover[i]) * (1.0 - cover[i]);
                ((p.wind_rate * force * arid * bare * dt).min(reg[i] * mix[i].sand), s)
            })
            .collect();
        // Moving sand per cell: volume (m) and volume × [colour, phosphorus].
        // Blown sand keeps its ground's colour and half its phosphorus (the
        // fines that carry most of it blow away).
        let mut fv = vec![0.0; n2];
        let mut fc = vec![[0.0f64; 4]; n2];
        let mut out = 0.0;
        // Downwind along the major axis: every donor of a line is on an
        // earlier line.
        let lines: Vec<usize> = if (x_major && wx >= 0.0) || (!x_major && wy >= 0.0) { (0..n).collect() } else { (0..n).rev().collect() };
        for &line in &lines {
            for k in 0..n {
                let i = if x_major { k * n + line } else { line * n + k };
                let (arrived, e) = (fv[i], lift[i]);
                let go = arrived * (1.0 - keep[i]) + e;
                if go <= 0.0 {
                    continue;
                }
                let pass = 1.0 - keep[i];
                let m = &mix[i];
                let sums = [0, 1, 2, 3].map(|c| fc[i][c] * pass + e * if c < 3 { m.col[c] } else { 0.5 * m.p });
                for &(o, w) in &land {
                    if w <= 0.0 {
                        continue;
                    }
                    match at(i, o) {
                        Some(t) => {
                            fv[t] += go * w;
                            for c in 0..4 {
                                fc[t][c] += sums[c] * w;
                            }
                        }
                        None => out += go * w,
                    }
                }
            }
        }
        let area = dx * dx;
        let mut lifted = 0.0;
        for (i, &e) in lift.iter().enumerate() {
            if e > 0.0 {
                self.mix[i].lose_sand(self.reg[i], e);
                self.reg[i] -= e;
                self.h[i] -= e;
                lifted += e;
            }
        }
        for i in 0..n2 {
            let a = fv[i] * keep[i];
            if a > 0.0 {
                let c = fc[i].map(|x| x / fv[i]);
                let m = RegMix { col: [c[0], c[1], c[2]], clay: 0.0, sand: 1.0, coarse: 0.0, salt: 0.0, p: c[3] };
                self.drop_on(i, a, &m);
            }
        }
        self.dry.lifted += lifted * area;
        self.dry.blown_out += out * area;
    }

    /// Cliff retreat and creep (explicit, from the same state). Creep
    /// moves regolith first; where a cell gains, its regolith takes on
    /// the mix its uphill neighbours supply.
    pub(super) fn hillslope_step(&mut self, p: &PatchParams, top: &[MaterialId], dt: f64) {
        let n2 = self.h.len();
        let (h, g, is_base, reg, mix, cover) = (&self.h, &self.g, &self.is_base, &self.reg, &self.mix, &self.cover);
        let supply = |j: usize| if reg[j] > 0.05 { mix[j] } else { RegMix::weathered(top[j]) };
        let moves: Vec<(f64, f64, usize, RegMix)> = (0..n2)
            .into_par_iter()
            .map(|i| {
                if is_base[i] {
                    return (0.0, 0.0, i, RegMix::default());
                }
                let pr = top[i].props();
                let (mut s, mut lo, mut jlo) = (0.0f64, h[i], i);
                let mut diff = 0.0;
                let mut inflow = RegMix::default();
                let mut inw = 0.0;
                for (j, d) in g.nbrs(i) {
                    s = s.max((h[i] - h[j]) / d);
                    if h[j] < lo {
                        (lo, jlo) = (h[j], j);
                    }
                    if d == g.dx {
                        let roots = 1.0 - 0.25 * p.root_hold * (cover[i] + cover[j]);
                        let q = 0.5 * (pr.d + top[j].props().d) * roots * (h[j] - h[i]);
                        diff += q;
                        if q > 0.0 && p.regolith {
                            inflow.blend(inw, &supply(j), q);
                            inw += q;
                        }
                    }
                }
                // A scree apron on a weak slope shields it from retreat.
                let armour = if p.regolith { 1.0 - 0.8 * mix[i].coarse * (1.0 - (-reg[i] / p.armour_h).exp_d()) } else { 1.0 };
                let retreat = (pr.retreat * armour * (s - p.cliff_s).max(0.0) * dt).min(0.5 * (h[i] - lo));
                (diff * dt / (g.dx * g.dx), retreat, jlo, inflow)
            })
            .collect();
        for (i, &(creep, retreat, jlo, ref inflow)) in moves.iter().enumerate() {
            if creep > 0.0 {
                if p.regolith {
                    self.mix[i].blend(self.reg[i], inflow, creep);
                    self.reg[i] += creep;
                }
                self.h[i] += creep;
            } else if creep < 0.0 {
                self.take(i, -creep);
            }
            if retreat > 0.0 {
                let (a, b) = self.take(i, retreat);
                if p.regolith && jlo != i {
                    let m = self.shed_mix(i, a, b, top[i]);
                    self.drop_on(jlo, a + b, &m);
                }
            }
        }
    }
}
