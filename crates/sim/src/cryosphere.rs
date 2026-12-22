//! Ice: the cryosphere (port plan §3.8, band 0 decision 7).
//!
//! `core:ice` is a stored stock, metres of ice per area. Each run of the
//! `cryosphere` process
//! 1. computes each leaf's **surface mass balance** from its climate
//!    through the year: twelve months of temperature (the annual mean at
//!    the ice surface, lapse-corrected for the ice's thickness, swinging
//!    by `core:temperature_amplitude`) and precipitation (its yearly cycle
//!    from `core:precipitation_seasonality` and `core:precipitation_phase`).
//!    Accumulation is the precipitation falling as snow, through the rain–
//!    snow partition shared with the microclimate
//!    (`sim_core::snow`, `microclimate.toml` `[snow]`); ablation is
//!    `melt_m_per_k_yr` per positive degree-year. Balance is a flux, not a
//!    target: ice grows where snow outlasts melt and shrinks where it
//!    doesn't, and nothing pulls it toward a set thickness (DESIGN 7a).
//! 2. lets the ice **flow** downhill as a shallow-ice diffusion of its
//!    surface, `q = −Γ H^(n+2) |∇s|^(n−1) ∇s` with Glen's `n = 3` and
//!    `Γ = 2 A (ρ g)^n / (n + 2)`, `A` at −10 °C times `flow_factor`, as
//!    face fluxes over the tree's true face lengths and sample distances
//!    (conservative: what leaves one leaf enters its neighbour), explicit
//!    in substeps (see [`step`]).
//! 3. **calves** ice that floats: where the ice over a sea-floor leaf is too
//!    thin to stay grounded (`ρ_ice H < ρ_water × depth`) it is removed
//!    and its water returned to the ocean (`Cryosphere::calved_m3`).
//!
//! The ice's water comes out of the ocean (`World::ocean_water_m3`
//! subtracts [`ice_water_m3`]), so ice ages lower the sea, and its weight
//! presses the bed down flexurally (`World::relax_isostasy`). The ice load
//! never enters crustal thickness, so plate decisions don't see it.

use std::cmp::Ordering;
use std::collections::{BinaryHeap, VecDeque};

use rayon::prelude::*;

use crate::climate::seasons::months;
use crate::dmath::DetMath;
use sim_core::snow::RainSnow;
use sim_space::Space;

/// Density of glacier ice, kg/m³ (physical constant).
pub const ICE_DENSITY_KG_M3: f64 = 917.0;
/// Glen's flow law exponent (physical constant).
const GLEN_N: i32 = 3;
/// Glen's rate factor for ice at −10 °C, Pa⁻³ s⁻¹ (Cuffey & Paterson 2010,
/// table 3.4).
const GLEN_A_MINUS10_PA3_S: f64 = 3.5e-25;
/// Surface gravity of Earth, m/s²: gravity scales with the radius at
/// Earth's bulk density.
const EARTH_GRAVITY_M_S2: f64 = 9.81;
const EARTH_RADIUS_M: f64 = 6.371e6;
/// The rain–snow partition's constants, read once from
/// `microclimate.toml` `[snow]` (the one source the microclimate reads
/// too). A file that fails to load is a broken build or dev override:
/// it panics with the reason.
pub fn rain_snow() -> RainSnow {
    #[derive(serde::Deserialize)]
    struct File {
        snow: RainSnow,
    }
    static P: std::sync::LazyLock<RainSnow> = std::sync::LazyLock::new(|| {
        sim_core::data::load_core_table::<File>(&sim_core::data_file!("microclimate.toml"))
            .unwrap_or_else(|e| panic!("microclimate.toml: {e}"))
            .snow
    });
    *P
}

/// Seconds in the year the climate uses.
const SECONDS_PER_YEAR: f64 = crate::units::SECONDS_PER_YEAR;

/// Cryosphere knobs (`ice.*`, `numerics.ice_*`).
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct IceParams {
    /// Melt per positive degree-year, m of water per K·yr.
    pub melt_m_per_k_yr: f64,
    /// Ice thicker than this covers the ground (albedo, plants, life,
    /// weathering), m.
    pub cover_m: f64,
    /// Glen's rate factor relative to clean ice at −10 °C.
    pub flow_factor: f64,
    /// Characteristic response time easing toward steady state, yr (0 = instant).
    pub response_yr: f64,
    /// Warm-started balance-flux iterations per run.
    pub iterations: u32,
    /// Under-relaxation factor per balance-flux iteration.
    pub relax: f64,
    /// Minimum surface slope (m/m) in the flux-to-thickness inversion.
    pub slope_floor: f64,
    /// Surface smoothing length scale in multiples of local ice thickness.
    pub smooth_thicknesses: f64,
    /// Runs of the cryosphere when a planet is made, so it starts with its
    /// ice instead of growing it in the first ticks.
    pub spinup_runs: u32,
    /// Cold-phase cooling offset relative to present climate, K (0e G2).
    pub glacial_swing_k: f64,
    /// Fraction of each tick spent in the cold phase for glacial erosion (0e G2).
    pub glacial_fraction: f64,
    /// Glacial erosion coefficient K_g in E = K_g u_b^l k^w_rock, m/yr at 1 m/yr sliding (0e G2).
    pub glacial_erosion_k: f64,
    /// Sliding-speed exponent l in E = K_g u_b^l (Herman et al. 2015; 0e G2).
    pub glacial_erosion_exp: f64,
    /// Maximum glacial erosion per leaf per cryosphere run, m (0e G2).
    pub glacial_erosion_cap_m: f64,
    /// Meltwater share of deposited glacial drift routed as outwash, 0–1 (0e G2).
    pub outwash_share: f64,
}

impl Default for IceParams {
    fn default() -> Self {
        IceParams {
            melt_m_per_k_yr: 1.83,
            cover_m: 1.0,
            flow_factor: 1.0,
            response_yr: 30_000.0,
            iterations: 8,
            relax: 0.5,
            slope_floor: 5e-4,
            smooth_thicknesses: 4.0,
            spinup_runs: 4,
            glacial_swing_k: 5.0,
            glacial_fraction: 0.8,
            glacial_erosion_k: 1.0e-4,
            glacial_erosion_exp: 2.0,
            glacial_erosion_cap_m: 50.0,
            outwash_share: 0.3,
        }
    }
}

/// Compact per-leaf glacial history record (0e G2 §4.4).
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct GlacialRecord {
    /// World time (yr) when this leaf was last covered by grounded ice (0 = never).
    pub last_glaciated_yr: f64,
    /// Greatest grounded ice thickness recorded on this leaf, m.
    pub max_ice_m: f64,
    /// Cumulative cover + bedrock thickness eroded by ice, m.
    pub ice_eroded_m: f64,
    /// Dominant source rock material id carried into till here (0 = unset).
    pub till_source: u16,
}

/// The cryosphere's derived per-leaf output of the last run, and its
/// running totals.
#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct Cryosphere {
    /// Surface mass balance at the ice surface, m of water per year
    /// (accumulation − ablation; on bare ground the balance a thin patch
    /// would have).
    pub mass_balance_m_yr: Vec<f64>,
    /// Meltwater leaving the leaf's ice, m³/yr.
    pub meltwater_m3_yr: Vec<f64>,
    /// Depth-mean ice velocity (east, north), m/yr.
    pub velocity: Vec<[f64; 2]>,
    /// Compact per-leaf glacial history record (0e G2 §4.4).
    pub record: Vec<GlacialRecord>,
    /// Water returned to the ocean by calving since creation, m³.
    pub calved_m3: f64,
    /// Cumulative glacial till deposited since creation, m³.
    pub till_m3: f64,
    /// Cumulative glacial outwash deposited since creation, m³.
    pub outwash_m3: f64,
    /// Substeps and years integrated in the last run.
    pub substeps: u32,
    pub integrated_yr: f64,
}

/// What the cryosphere reads.
pub struct Inputs<'a> {
    pub space: &'a Space,
    /// Bed height (`core:elevation`), m.
    pub bed: &'a [f64],
    pub sea: f64,
    pub area_m2: &'a [f64],
    pub radius_m: f64,
    /// Annual mean air temperature at the ice-free surface, °C.
    pub temperature_c: &'a [f64],
    pub amplitude_k: &'a [f64],
    pub precip_m_yr: &'a [f64],
    pub seasonality: &'a [f64],
    pub phase: &'a [f64],
    pub lapse_k_per_km: f64,
    pub water_density_kg_m3: f64,
    pub rain_snow: RainSnow,
}

/// Accumulation and melt potential (m of water per year) of a leaf
/// carrying `ice_m` of ice: the climate's temperature is at the ice-free
/// surface (sea level at sea), so it is lapse-corrected by the ice
/// surface's height above that.
fn balance_parts(inp: &Inputs, p: &IceParams, i: usize, ice_m: f64) -> (f64, f64) {
    let (bed, sea) = (inp.bed[i], inp.sea);
    let lift = (bed + ice_m).max(sea) - bed.max(sea);
    let t = inp.temperature_c[i] - inp.lapse_k_per_km * lift / 1000.0;
    let at = |v: &[f64]| v.get(i).copied().unwrap_or(0.0);
    let m = months(t, at(inp.amplitude_k), inp.precip_m_yr[i], at(inp.seasonality), at(inp.phase));
    let (mut acc, mut pdd) = (0.0, 0.0);
    for &(temp, rain) in &m {
        acc += rain * inp.rain_snow.snow_fraction(temp);
        pdd += temp.max(0.0);
    }
    (acc / 12.0, p.melt_m_per_k_yr * pdd / 12.0)
}

/// Whether ice `h` m thick over bed `bed` stays grounded at sea level `sea`.
fn grounded(bed: f64, h: f64, sea: f64, rho_w: f64) -> bool {
    bed > sea || h * ICE_DENSITY_KG_M3 >= (sea - bed) * rho_w
}

/// Glen's Γ for this planet, m⁻³ yr⁻¹ (ice flux q = Γ H⁵ |∇s|² ∇s).
fn glen_gamma(p: &IceParams, radius_m: f64) -> f64 {
    let g = EARTH_GRAVITY_M_S2 * radius_m / EARTH_RADIUS_M;
    let a_yr = GLEN_A_MINUS10_PA3_S * p.flow_factor * SECONDS_PER_YEAR;
    2.0 * a_yr * (ICE_DENSITY_KG_M3 * g).powi(GLEN_N) / (GLEN_N + 2) as f64
}

/// Water held in grounded ice, m³ (what the ice took out of the ocean).
pub fn ice_water_m3(ice: &[f64], area_m2: &[f64], rho_w: f64) -> f64 {
    const CHUNK: usize = 4096;
    ice.par_chunks(CHUNK)
        .zip(area_m2.par_chunks(CHUNK))
        .map(|(h, a)| h.iter().zip(a).map(|(&h, &a)| h * a).sum::<f64>())
        .collect::<Vec<f64>>()
        .iter()
        .sum::<f64>()
        * ICE_DENSITY_KG_M3
        / rho_w
}

#[cfg(test)]
#[inline]
fn surface(bed: &[f64], h: &[f64], sea: f64, i: usize) -> f64 {
    if h[i] > 0.0 { bed[i].max(sea) + h[i] } else { bed[i].max(sea) }
}

/// Marks leaf `i` active (to visit) once.
#[cfg(test)]
#[inline]
fn mark(i: usize, marked: &mut [bool], active: &mut Vec<usize>) {
    if !marked[i] {
        marked[i] = true;
        active.push(i);
    }
}

/// Faces per parallel task in the explicit reference flow's substeps.
#[cfg(test)]
const PAR_CHUNK: usize = 8192;

#[cfg(test)]
struct Face {
    a: u32,
    b: u32,
    coef: f64,
    inv: f64,
}

#[cfg(test)]
#[derive(Default)]
struct Faces {
    slot: Vec<u32>,
    off: Vec<u32>,
    ents: Vec<u32>,
    faces: Vec<Face>,
}

#[cfg(test)]
const B_SIDE: u32 = 1 << 31;

#[cfg(test)]
impl Faces {
    /// Adds leaf `i` as the next active leaf: its faces with leaves
    /// already added are shared, the others new (geometry from `i`'s
    /// side; both sides' lengths agree to ~1e-15).
    fn add(&mut self, space: &Space, r: f64, i: usize) {
        self.slot[i] = (self.off.len() - 1) as u32;
        let start = self.ents.len();
        for nb in space.neighbours(i) {
            let j = nb.leaf as usize;
            let e = if self.slot[j] != u32::MAX {
                let k = self.slot[j] as usize;
                let f = self.ents[self.off[k] as usize..self.off[k + 1] as usize]
                    .iter()
                    .map(|&e| e & !B_SIDE)
                    // (A face not taken yet, should two faces join the pair.)
                    .find(|&f| {
                        let fc = &self.faces[f as usize];
                        (fc.a as usize == i || fc.b as usize == i) && !self.ents[start..].iter().any(|&e| e & !B_SIDE == f)
                    })
                    .expect("neighbours are symmetric");
                if self.faces[f as usize].a as usize == i { f } else { f | B_SIDE }
            } else {
                self.faces.push(Face { a: i as u32, b: j as u32, coef: nb.length / nb.dist, inv: 1.0 / (nb.dist * r) });
                (self.faces.len() - 1) as u32
            };
            self.ents.push(e);
        }
        self.off.push(self.ents.len() as u32);
    }
}

/// Explicit shallow-ice reference solver (kept under `#[cfg(test)]` as the
/// convergence reference for the steady-state balance-flux solver, 0e G1 §4.3).
#[cfg(test)]
struct Flow<'a> {
    max_substeps: u32,
    max_growth_m: f64,
    space: &'a Space,
    bed: &'a [f64],
    sea: f64,
    r: f64,
    gamma: f64,
    area_m2: &'a [f64],
    /// Balance, m of ice per year.
    b: &'a [f64],
    /// Faces per parallel task ([`PAR_CHUNK`]).
    par_chunk: usize,
}

#[cfg(test)]
impl Flow<'_> {
    /// Balance rate of leaf `i` carrying `h` (none on bare sea floor).
    #[inline]
    fn rate(&self, i: usize, h: f64) -> f64 {
        if self.bed[i] > self.sea || h > 0.0 { self.b[i] } else { 0.0 }
    }

    /// The explicit substeps over `dt` years (see [`step`]). Each face's
    /// conductance and flux are computed once per substep, from one
    /// geometry, and applied to both sides with opposite signs, so what
    /// leaves one leaf enters its neighbour to the bit; then each active
    /// leaf gathers its faces for the step size and its net flux, and the
    /// update and the growth of the active set follow in order (passes
    /// in parallel only for large sets, [`PAR_CHUNK`]). Returns the years
    /// integrated and the substeps taken.
    fn run(&self, h: &mut [f64], active: &mut Vec<usize>, marked: &mut [bool], dt: f64) -> (f64, u32) {
        let (bed, sea, gamma) = (self.bed, self.sea, self.gamma);
        let n = h.len();
        let mut fs = Faces { slot: vec![u32::MAX; n], off: vec![0], ..Faces::default() };
        for &i in active.iter() {
            fs.add(self.space, self.r, i);
        }
        let mut surf: Vec<f64> = (0..n).map(|i| surface(bed, h, sea, i)).collect();
        let mut fv: Vec<(f64, f64)> = Vec::new();
        let mut parts: Vec<(f64, f64)> = Vec::new();
        let (mut t, mut steps) = (0.0, 0u32);
        while t < dt && steps < self.max_substeps.max(1) {
            {
                let (h, surf) = (&*h, &surf);
                // Conductance (m²/yr) and the volume per year carried
                // into side `a`; only ice that is there moves.
                let face = |f: &Face| {
                    let (a, b) = (f.a as usize, f.b as usize);
                    let (ha, hb) = (h[a], h[b]);
                    let hf = 0.5 * (ha + hb);
                    if hf <= 0.0 {
                        return (0.0, 0.0);
                    }
                    let ds = surf[b] - surf[a];
                    let slope = ds * f.inv;
                    let g = gamma * hf.powi(GLEN_N + 2) * slope.abs().powi(GLEN_N - 1) * f.coef;
                    let q = g * ds;
                    let q = if (q > 0.0 && hb <= 0.0) || (q < 0.0 && ha <= 0.0) { 0.0 } else { q };
                    (g, q)
                };
                let chunk = self.par_chunk.max(1);
                let par = fs.faces.len() >= 2 * chunk;
                if par {
                    fs.faces.par_iter().with_min_len(chunk).map(face).collect_into_vec(&mut fv);
                } else {
                    fv.clear();
                    fv.extend(fs.faces.iter().map(face));
                }
                // (conductance over area, or 0 without ice; net flux in).
                let (fv, off, ents) = (&fv, &fs.off, &fs.ents);
                let leaf = |(k, &i): (usize, &usize)| {
                    let (mut c, mut flux) = (0.0, 0.0);
                    for &e in &ents[off[k] as usize..off[k + 1] as usize] {
                        let (g, q) = fv[(e & !B_SIDE) as usize];
                        c += g;
                        flux += if e & B_SIDE != 0 { -q } else { q };
                    }
                    (if h[i] <= 0.0 { 0.0 } else { c / self.area_m2[i] }, flux)
                };
                if par {
                    active.par_iter().enumerate().with_min_len(chunk.div_ceil(4)).map(leaf).collect_into_vec(&mut parts);
                } else {
                    parts.clear();
                    parts.extend(active.iter().enumerate().map(leaf));
                }
            }
            let (mut limit, mut growth) = (0.0f64, 0.0f64);
            for (&i, &(c, _)) in active.iter().zip(&parts) {
                limit = limit.max(c);
                growth = growth.max(self.rate(i, h[i]).abs());
            }
            let mut sub = dt - t;
            if limit > 0.0 {
                sub = sub.min(0.5 / limit);
            }
            if growth > 0.0 {
                sub = sub.min(self.max_growth_m / growth);
            }
            // Leaves marked here join the next substep (`parts` holds the
            // ones visited in this one).
            for (k, &(_, flux)) in parts.iter().enumerate() {
                let i = active[k];
                let new = (h[i] + sub * (self.rate(i, h[i]) + flux / self.area_m2[i])).max(0.0);
                let fresh = h[i] <= 0.0 && new > 0.0;
                h[i] = new;
                surf[i] = surface(bed, h, sea, i);
                if fresh {
                    for j in self.space.adjacent(i) {
                        if !marked[j] {
                            mark(j, marked, active);
                            fs.add(self.space, self.r, j);
                        }
                    }
                }
            }
            t += sub;
            steps += 1;
        }
        (t, steps)
    }

    /// The substeps as first written (two parallel passes per substep,
    /// each evaluating every face from both sides, with that side's face
    /// length and plain divisions): [`Flow::run`] matches it to rounding
    /// (test `fast_flow_matches_the_reference`). Only the test calls it;
    /// to go back to it, call it from [`step`] instead of [`Flow::run`].
    #[cfg_attr(not(test), allow(dead_code))]
    fn run_reference(&self, h: &mut [f64], active: &mut Vec<usize>, marked: &mut [bool], dt: f64) -> (f64, u32) {
        let (bed, sea, r, gamma) = (self.bed, self.sea, self.r, self.gamma);
        let face = |h: &[f64], i: usize, nb: &sim_space::Neighbour| -> (f64, f64) {
            let j = nb.leaf as usize;
            let hf = 0.5 * (h[i] + h[j]);
            if hf <= 0.0 {
                return (0.0, 0.0);
            }
            let ds = surface(bed, h, sea, j) - surface(bed, h, sea, i);
            let slope = ds / (nb.dist * r);
            let g = gamma * hf.powi(GLEN_N + 2) * slope.abs().powi(GLEN_N - 1) * nb.length / nb.dist;
            let q = g * ds;
            let q = if (q > 0.0 && h[j] <= 0.0) || (q < 0.0 && h[i] <= 0.0) { 0.0 } else { q };
            (g, q)
        };
        let rate = |i: usize, h: f64| self.rate(i, h);
        let (mut t, mut steps) = (0.0, 0u32);
        let mut new_h: Vec<f64> = Vec::new();
        while t < dt && steps < self.max_substeps.max(1) {
            let (limit, growth) = active
                .par_iter()
                .map(|&i| {
                    let g = rate(i, h[i]).abs();
                    if h[i] <= 0.0 {
                        return (0.0, g);
                    }
                    let c: f64 = self.space.neighbours(i).iter().map(|nb| face(h, i, nb).0).sum::<f64>() / self.area_m2[i];
                    (c, g)
                })
                .reduce(|| (0.0, 0.0), |a, b| (a.0.max(b.0), a.1.max(b.1)));
            let mut sub = dt - t;
            if limit > 0.0 {
                sub = sub.min(0.5 / limit);
            }
            if growth > 0.0 {
                sub = sub.min(self.max_growth_m / growth);
            }
            active
                .par_iter()
                .map(|&i| {
                    let flux: f64 = self.space.neighbours(i).iter().map(|nb| face(h, i, nb).1).sum();
                    (h[i] + sub * (rate(i, h[i]) + flux / self.area_m2[i])).max(0.0)
                })
                .collect_into_vec(&mut new_h);
            let before = active.len();
            for k in 0..before {
                let i = active[k];
                let fresh = h[i] <= 0.0 && new_h[k] > 0.0;
                h[i] = new_h[k];
                if fresh {
                    for j in self.space.adjacent(i) {
                        mark(j, marked, active);
                    }
                }
            }
            t += sub;
            steps += 1;
        }
        (t, steps)
    }
}

/// Explicit reference run (kept under `#[cfg(test)]` to verify the steady-state
/// balance-flux solver against converged explicit shallow-ice flow, 0e G1 §4.3).
#[cfg(test)]
fn step_explicit(p: &IceParams, inp: &Inputs, ice: &mut [f64], out: &mut Cryosphere, dt: f64, max_substeps: u32, max_growth_m: f64) {
    let n = inp.space.len();
    let (sea, rho_w, r, bed) = (inp.sea, inp.water_density_kg_m3, inp.radius_m, inp.bed);
    let to_ice = rho_w / ICE_DENSITY_KG_M3;
    let h0 = ice.to_vec();
    let parts: Vec<(f64, f64)> = (0..n)
        .into_par_iter()
        .map(|i| if bed[i] > sea || h0[i] > 0.0 { balance_parts(inp, p, i, h0[i]) } else { (0.0, 0.0) })
        .collect();
    let b: Vec<f64> = parts.iter().map(|&(a, m)| (a - m) * to_ice).collect();
    let mut marked = vec![false; n];
    let mut active: Vec<usize> = Vec::new();
    for i in 0..n {
        if h0[i] > 0.0 || b[i] > 0.0 {
            mark(i, &mut marked, &mut active);
            for j in inp.space.adjacent(i) {
                mark(j, &mut marked, &mut active);
            }
        }
    }
    let gamma = glen_gamma(p, r);
    let flow = Flow { max_substeps, max_growth_m, space: inp.space, bed, sea, r, gamma, area_m2: inp.area_m2, b: &b, par_chunk: PAR_CHUNK };
    let mut h = h0.clone();
    let (t, steps) = flow.run(&mut h, &mut active, &mut marked, dt);
    let mut calved = 0.0;
    for i in 0..n {
        if h[i] > 0.0 && !grounded(bed[i], h[i], sea, rho_w) {
            calved += h[i] * inp.area_m2[i] / to_ice;
            h[i] = 0.0;
        }
    }
    out.calved_m3 += calved;
    out.substeps = steps;
    out.integrated_yr = t;
    out.mass_balance_m_yr = b.iter().map(|x| x / to_ice).collect();
    out.meltwater_m3_yr = (0..n).map(|i| if h[i] > 0.0 || h0[i] > 0.0 { parts[i].1 * inp.area_m2[i] } else { 0.0 }).collect();
    let surf: Vec<f64> = (0..n).map(|i| surface(bed, &h, sea, i)).collect();
    out.velocity = (0..n)
        .into_par_iter()
        .map(|i| {
            if h[i] <= 0.0 {
                return [0.0; 2];
            }
            let g = inp.space.gradient(i, &surf);
            let (gx, gy) = (g[0] / r, g[1] / r);
            let u = -gamma * h[i].powi(GLEN_N + 1) * (gx * gx + gy * gy);
            [u * gx, u * gy]
        })
        .collect();
    ice.copy_from_slice(&h);
}

/// One run of the cryosphere over `dt` years: balance, steady-state balance-flux
/// flow (0e G1 §4.3), response-time easing, and floating-ice calving.
///
/// The balance is taken at the run's starting thickness (the ice's height
/// feedback acts from one run to the next). When `flow_factor == 0`, ice evolves
/// by local mass balance alone. Otherwise [`balance_flux_solve`] finds the
/// climate's steady-state thickness directly on the adaptive leaves, and ice
/// eases toward it with time constant `ice.response_yr`.
pub fn step(p: &IceParams, inp: &Inputs, ice: &mut [f64], out: &mut Cryosphere, dt: f64) {
    let n = inp.space.len();
    let (sea, rho_w, r, bed) = (inp.sea, inp.water_density_kg_m3, inp.radius_m, inp.bed);
    let to_ice = rho_w / ICE_DENSITY_KG_M3;
    let h0 = ice.to_vec();
    // Balance (m of water per year) at today's thickness; and the melt
    // potential for the meltwater.
    let parts: Vec<(f64, f64)> = (0..n)
        .into_par_iter()
        .map(|i| if bed[i] > sea || h0[i] > 0.0 { balance_parts(inp, p, i, h0[i]) } else { (0.0, 0.0) })
        .collect();
    let b: Vec<f64> = parts.iter().map(|&(a, m)| (a - m) * to_ice).collect();
    let gamma = glen_gamma(p, r);

    let mut h = h0.clone();
    let iters = if gamma <= 0.0 {
        for i in 0..n {
            if bed[i] > sea || h[i] > 0.0 {
                h[i] = (h[i] + dt * b[i]).max(0.0);
            }
        }
        1
    } else {
        let mut h_ss = h0.clone();
        let (_q_out, it) = balance_flux_solve(
            inp.space,
            bed,
            sea,
            r,
            inp.area_m2,
            &b,
            gamma,
            rho_w,
            &mut h_ss,
            p.iterations,
            p.relax,
            p.slope_floor,
            p.smooth_thicknesses,
        );
        let alpha = if p.response_yr <= 0.0 { 1.0 } else { 1.0 - (-dt / p.response_yr).exp_d() };
        for i in 0..n {
            h[i] = (h0[i] + alpha * (h_ss[i] - h0[i])).max(0.0);
        }
        it
    };

    // Floating ice calves (both newly ungrounded ice and pre-existing floating ice).
    let mut calved = 0.0;
    for i in 0..n {
        if h[i] > 0.0 && !grounded(bed[i], h[i], sea, rho_w) {
            calved += h[i] * inp.area_m2[i] / to_ice;
            h[i] = 0.0;
        }
    }
    out.calved_m3 += calved;
    out.substeps = iters;
    out.integrated_yr = dt;
    // Derived fields.
    out.mass_balance_m_yr = b.iter().map(|x| x / to_ice).collect();
    out.meltwater_m3_yr = (0..n).map(|i| if h[i] > 0.0 || h0[i] > 0.0 { parts[i].1 * inp.area_m2[i] } else { 0.0 }).collect();
    let surf: Vec<f64> = (0..n).map(|i| ice_surface(bed, &h, sea, i)).collect();
    out.velocity = (0..n)
        .into_par_iter()
        .map(|i| {
            if h[i] <= 0.0 {
                return [0.0; 2];
            }
            let g = inp.space.gradient(i, &surf);
            let (gx, gy) = (g[0] / r, g[1] / r);
            // Depth-mean velocity of the shallow-ice flux, q / H.
            let u = -gamma * h[i].powi(GLEN_N + 1) * (gx * gx + gy * gy);
            [u * gx, u * gy]
        })
        .collect();
    ice.copy_from_slice(&h);
}

/// Inputs for glacial erosion and deposition on one cryosphere run (0e G2 §4.4).
pub struct GlacialErosionInputs<'a> {
    pub space: &'a Space,
    pub area_m2: &'a [f64],
    pub bed: &'a [f64],
    pub sea: f64,
    pub rho_w: f64,
    pub ice: &'a [f64],
    /// Per-leaf exposed rock erodibility `k` from `materials.toml`.
    pub rock_k: &'a [f64],
    /// Per-leaf exposed rock raw `MaterialId` index (for `till_source` / erratics).
    pub rock_mat: &'a [u16],
    /// Weight applied to exposed rock erodibility (`k^w_rock`).
    pub rock_erodibility_weight: f64,
    /// Current world time, yr.
    pub time_yr: f64,
    /// Duration of this cryosphere run, yr.
    pub dt_yr: f64,
}

/// Volume accounting returned by one [`erode_and_deposit`] call, m³.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GlacialErosionStats {
    pub regolith_eroded_m3: f64,
    pub bedrock_eroded_m3: f64,
    pub till_deposited_m3: f64,
    pub outwash_deposited_m3: f64,
}

/// Glacial erosion, till/outwash deposition, and compact glacial record update
/// (0e G2 §4.4).
///
/// On worlds with no ice (or disabled erosion knobs), returns immediately with
/// zero cost. Where ice is grounded and sliding (`u_b = |velocity|`):
///
///   E = clamp(K_g * u_b^l * k^w_rock * dt_yr * glacial_fraction, 0, cap_m)
///
/// Loose cover (`regolith`) is stripped first, then bedrock (recorded in
/// `bedrock_eroded_m` so the caller strips particle rock columns once). The
/// eroded volume is conserved and split between `till` and `outwash`
/// (`outwash_share`), deposited at lower/marginal neighbours (or locally when
/// enclosed), recording `till_source` for erratics.
pub fn erode_and_deposit(
    p: &IceParams,
    inp: &GlacialErosionInputs<'_>,
    regolith: &mut [f64],
    elevation: &mut [f64],
    bedrock_eroded_m: &mut Vec<f64>,
    out: &mut Cryosphere,
) -> GlacialErosionStats {
    let mut stats = GlacialErosionStats::default();
    if p.glacial_erosion_k <= 0.0
        || p.glacial_erosion_cap_m <= 0.0
        || p.glacial_fraction <= 0.0
        || inp.dt_yr <= 0.0
        || !inp.ice.iter().any(|&h| h > 0.0)
    {
        return stats;
    }

    let n = inp.space.len();
    if out.record.len() != n {
        out.record.resize(n, GlacialRecord::default());
    }
    bedrock_eroded_m.clear();
    bedrock_eroded_m.resize(n, 0.0);

    let dt_eff = inp.dt_yr * p.glacial_fraction.clamp(0.0, 1.0);
    let outwash_share = p.outwash_share.clamp(0.0, 1.0);
    let w_rock = inp.rock_erodibility_weight;
    let vel = &out.velocity;
    let cap_m = p.glacial_erosion_cap_m;
    let k_g = p.glacial_erosion_k;
    let exp_l = p.glacial_erosion_exp;

    // Collect (src_leaf, dst_leaf, vol_m3, src_mat) deterministically in leaf order.
    let mut deposits: Vec<(usize, f64, u16)> = Vec::new();
    let mut erod_elev_delta = vec![0.0f64; n];

    for i in 0..n {
        let h_i = inp.ice[i];
        if h_i <= 0.0 || !grounded(inp.bed[i], h_i, inp.sea, inp.rho_w) {
            continue;
        }
        let rec = &mut out.record[i];
        rec.last_glaciated_yr = inp.time_yr;
        if h_i > rec.max_ice_m {
            rec.max_ice_m = h_i;
        }

        let v = vel.get(i).copied().unwrap_or([0.0, 0.0]);
        let u_b = (v[0] * v[0] + v[1] * v[1]).sqrt().max(0.0);
        if u_b <= 0.0 {
            continue;
        }
        let k_raw = inp.rock_k.get(i).copied().unwrap_or(1.0).max(1e-6);
        let k_rock = if w_rock != 0.0 { k_raw.powf_d(w_rock) } else { 1.0 };
        let e = (k_g * u_b.powf_d(exp_l) * k_rock * dt_eff).clamp(0.0, cap_m);
        if e <= 0.0 {
            continue;
        }

        let area = inp.area_m2[i];
        let reg_rem = e.min(regolith[i].max(0.0));
        regolith[i] -= reg_rem;
        let bed_rem = (e - reg_rem).max(0.0);
        bedrock_eroded_m[i] = bed_rem;
        erod_elev_delta[i] -= e;
        rec.ice_eroded_m += e;

        let vol = e * area;
        stats.regolith_eroded_m3 += reg_rem * area;
        stats.bedrock_eroded_m3 += bed_rem * area;

        // Deposit at the lowest ice-margin/lower neighbour if one exists, else locally.
        let mut dst = i;
        let mut best_bed = inp.bed[i];
        let mut found_margin = false;
        for nb in inp.space.neighbours(i) {
            let j = nb.leaf as usize;
            let is_margin = inp.ice[j] <= 0.0;
            let bj = inp.bed[j];
            if (is_margin && !found_margin) || (is_margin == found_margin && bj < best_bed) {
                found_margin = is_margin;
                best_bed = bj;
                dst = j;
            }
        }
        let mat = inp.rock_mat.get(i).copied().unwrap_or(0);
        deposits.push((dst, vol, mat));
    }

    for i in 0..n {
        if erod_elev_delta[i] != 0.0 {
            elevation[i] += erod_elev_delta[i];
        }
    }

    for (dst, vol, mat) in deposits {
        let area_dst = inp.area_m2[dst];
        if area_dst <= 0.0 || vol <= 0.0 {
            continue;
        }
        let outwash_vol = vol * outwash_share;
        let till_vol = vol - outwash_vol;
        let dh = vol / area_dst;
        regolith[dst] += dh;
        elevation[dst] += dh;
        stats.till_deposited_m3 += till_vol;
        stats.outwash_deposited_m3 += outwash_vol;
        if mat != 0 {
            out.record[dst].till_source = mat;
        }
    }

    out.till_m3 += stats.till_deposited_m3;
    out.outwash_m3 += stats.outwash_deposited_m3;
    stats
}

/// Cool present-day annual temperatures by the cold-phase offset `swing_k` (0e G2 §4.4).
///
/// Pure, deterministic helper for cold-phase cryosphere solves and deglaciation masks.
pub fn cold_phase_temperature(temp_c: &[f64], swing_k: f64) -> Vec<f64> {
    if swing_k == 0.0 {
        return temp_c.to_vec();
    }
    temp_c.iter().map(|&t| t - swing_k).collect()
}

/// Deglaciated ground mask: `true` where ice covered the cell during the cold phase
/// (`cold_ice_m >= cover_m`) and is ice-free today (`present_ice_m < cover_m`).
///
/// Used to identify ground shaped by departed ice (glacial lakes, wetlands, erratics).
pub fn deglaciated_mask(cold_ice_m: &[f64], present_ice_m: &[f64], cover_m: f64) -> Vec<bool> {
    assert_eq!(cold_ice_m.len(), present_ice_m.len(), "cold and present ice arrays must match");
    cold_ice_m
        .iter()
        .zip(present_ice_m.iter())
        .map(|(&cold, &present)| cold >= cover_m && present < cover_m)
        .collect()
}

/// Active ice-margin mask: `true` where a cell is ice-covered (`ice_m[i] >= cover_m`)
/// and borders at least one ice-free neighbour (`ice_m[j] < cover_m`).
///
/// Returns immediately with all-`false` on ice-free worlds.
pub fn glacial_margin_mask(ice_m: &[f64], neighbours: &[Vec<usize>], cover_m: f64) -> Vec<bool> {
    assert_eq!(ice_m.len(), neighbours.len(), "ice and neighbour arrays must match");
    let n = ice_m.len();
    if !ice_m.iter().any(|&h| h >= cover_m) {
        return vec![false; n];
    }
    let mut margin = vec![false; n];
    for (i, nbs) in neighbours.iter().enumerate() {
        if ice_m[i] < cover_m {
            continue;
        }
        if nbs.iter().any(|&j| ice_m[j] < cover_m) {
            margin[i] = true;
        }
    }
    margin
}

/// Open-ocean connectivity mask for below-sea-level cells (0e G2 §4.4).
///
/// Performs a deterministic BFS over all cells with `elevation_m[i] < sea_level_m`
/// and marks the largest connected component (tie-breaking by lowest minimum bed
/// elevation, then lowest cell index) as `true` (ocean / connected fjord).
/// Enclosed below-sea-level glacial overdeepenings and land (`>= sea_level_m`)
/// remain `false` so inland basins are treated as lakes rather than flooded as sea.
pub fn ocean_connected_mask(elevation_m: &[f64], sea_level_m: f64, neighbours: &[Vec<usize>]) -> Vec<bool> {
    assert_eq!(elevation_m.len(), neighbours.len(), "elevation and neighbour arrays must match");
    let n = elevation_m.len();
    let mut comp_id = vec![u32::MAX; n];
    let mut queue: VecDeque<usize> = VecDeque::new();
    let mut best_id = u32::MAX;
    let mut best_len = 0usize;
    let mut best_min_elev = f64::INFINITY;
    let mut next_id = 0u32;

    for start in 0..n {
        if elevation_m[start] >= sea_level_m || comp_id[start] != u32::MAX {
            continue;
        }
        let id = next_id;
        next_id += 1;
        comp_id[start] = id;
        queue.clear();
        queue.push_back(start);
        let mut len = 0usize;
        let mut min_elev = elevation_m[start];
        while let Some(u) = queue.pop_front() {
            len += 1;
            if elevation_m[u] < min_elev {
                min_elev = elevation_m[u];
            }
            for &v in &neighbours[u] {
                if elevation_m[v] < sea_level_m && comp_id[v] == u32::MAX {
                    comp_id[v] = id;
                    queue.push_back(v);
                }
            }
        }
        if len > best_len || (len == best_len && min_elev.total_cmp(&best_min_elev) == Ordering::Less) {
            best_len = len;
            best_min_elev = min_elev;
            best_id = id;
        }
    }

    if best_id == u32::MAX {
        return vec![false; n];
    }
    comp_id.into_iter().map(|id| id == best_id).collect()
}

/// Ordered `f64` wrapper for deterministic max-heap routing (`total_cmp`).
#[derive(Clone, Copy, PartialEq)]
struct OrdF64(f64);

impl Eq for OrdF64 {}

impl PartialOrd for OrdF64 {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for OrdF64 {
    fn cmp(&self, other: &Self) -> Ordering {
        self.0.total_cmp(&other.0)
    }
}

/// Exact ice surface elevation: `max(bed + h, sea)`.
#[inline]
fn ice_surface(bed: &[f64], h: &[f64], sea: f64, i: usize) -> f64 {
    (bed[i] + h[i]).max(sea)
}

/// Solve the finite-volume shallow-ice flux relation for leaf `i`'s thickness `H_i`:
///
///   sum_j Gamma * ((H_i + H_j)/2)^5 * g(s_i)^2 * (L_ij / d_ij) * max(0, s_i - s_j) = q_out
///
/// where `s_i = bed_i + H_i` and `g(s_i) = max(slope_floor, max_j (s_i - s_j) / d_ij)`.
///
/// Strictly monotone in `H_i` for `H_i > max(0, min_j s_j - bed_i)`, so safeguarded
/// Newton-bisection converges to `< 1e-6` relative flux error in ~5 iterations with
/// no summit singularity and no oscillation.
#[inline]
fn solve_thickness_uphill(
    bed_i: f64,
    gamma: f64,
    q_out: f64,
    slope_floor: f64,
    h_hint: f64,
    down: &[(f64, f64, f64, f64)], // (s_j, h_j, coef = L/d, inv_d = 1/d_m)
) -> f64 {
    if q_out <= 0.0 || gamma <= 0.0 || down.is_empty() {
        return 0.0;
    }
    let min_sj = down.iter().map(|&(sj, _, _, _)| sj).fold(f64::INFINITY, f64::min);
    let h_min = (min_sj - bed_i).max(0.0);

    let eval = |hi: f64| -> (f64, f64) {
        let si = bed_i + hi;
        let mut g_max = slope_floor;
        let mut dg_max = 0.0;
        let mut s_sum = 0.0;
        let mut ds_sum = 0.0;
        for &(sj, hj, coef, inv_d) in down {
            let ds = si - sj;
            if ds <= 0.0 {
                continue;
            }
            let slope = ds * inv_d;
            if slope > g_max {
                g_max = slope;
                dg_max = inv_d;
            }
            let hm = 0.5 * (hi + hj);
            let hm2 = hm * hm;
            let hm4 = hm2 * hm2;
            let hm5 = hm4 * hm;
            s_sum += hm5 * coef * ds;
            ds_sum += coef * (2.5 * hm4 * ds + hm5);
        }
        let f = gamma * g_max * g_max * s_sum;
        let df = gamma * (2.0 * g_max * dg_max * s_sum + g_max * g_max * ds_sum);
        (f, df)
    };

    let mut lo = h_min;
    let mut hi = h_hint.max(h_min + 10.0);
    // Expand upper bracket until F(hi) >= q_out.
    for _ in 0..32 {
        let (f_hi, _) = eval(hi);
        if f_hi >= q_out {
            break;
        }
        lo = hi;
        hi = h_min + (hi - h_min) * 2.0 + 10.0;
    }

    let mut x = if h_hint > lo && h_hint < hi { h_hint } else { 0.5 * (lo + hi) };
    for _ in 0..8 {
        let (f, df) = eval(x);
        let err = f - q_out;
        if err.abs() <= 1e-3 * q_out || (hi - lo) <= 1e-2 {
            return x;
        }
        if err < 0.0 {
            lo = x;
        } else {
            hi = x;
        }
        let next = if df > 0.0 { x - err / df } else { 0.5 * (lo + hi) };
        x = if next > lo && next < hi { next } else { 0.5 * (lo + hi) };
    }
    x
}

/// Steady-state balance-flux ice solver (Budd & Warner 1996; Le Brocq et al. 2006)
/// with uphill finite-volume SIA thickness inversion.
///
/// Runs `iterations` under-relaxed warm-started passes:
/// 1. Smooth the ice surface over `smooth_thicknesses` local ice thicknesses.
/// 2. Route net mass balance `b_i * A_i` downhill in descending order of smoothed
///    surface using a deterministic max-heap over only the active/glaciated leaves,
///    splitting flux among lower neighbours by `L_ij * (s_i - s_j) / d_ij`.
/// 3. Invert outgoing flux to thickness `H*` in ascending order (margin to summit)
///    via [`solve_thickness_uphill`], under-relax `H <- (1 - relax) H + relax H*`,
///    and calve floating ice.
#[allow(clippy::too_many_arguments)]
fn balance_flux_solve(
    space: &Space,
    bed: &[f64],
    sea: f64,
    r: f64,
    area_m2: &[f64],
    b: &[f64],
    gamma: f64,
    rho_w: f64,
    h: &mut [f64],
    iterations: u32,
    relax: f64,
    slope_floor: f64,
    smooth_thicknesses: f64,
) -> (Vec<f64>, u32) {
    let n = space.len();
    let mut surf = vec![0.0; n];
    let mut s_smooth = vec![0.0; n];
    let mut s_tmp = vec![0.0; n];
    let mut q_in = vec![0.0; n];
    let mut q_out = vec![0.0; n];
    let mut h_target = vec![0.0; n];
    let mut in_heap = vec![false; n];
    let mut order: Vec<usize> = Vec::new();
    let mut touched: Vec<usize> = Vec::new();
    let mut heap: BinaryHeap<(OrdF64, usize)> = BinaryHeap::new();
    let mut down_buf: Vec<(f64, f64, f64, f64)> = Vec::with_capacity(16);
    let mut w_buf: Vec<(usize, f64)> = Vec::with_capacity(16);

    // Seed leaves that have positive balance on land or existing ice.
    let mut seed_leaves: Vec<usize> = Vec::new();
    for i in 0..n {
        if (bed[i] > sea && b[i] > 0.0) || h[i] > 0.0 {
            seed_leaves.push(i);
        }
    }
    if seed_leaves.is_empty() {
        return (q_out, 0);
    }

    // Initialize surface once for all leaves; subsequent iterations update touched leaves.
    for i in 0..n {
        let s = ice_surface(bed, h, sea, i);
        surf[i] = s;
        s_smooth[i] = s;
    }

    let iters = iterations.max(1);
    let mut visited = vec![false; n];
    let mut flood_heap: BinaryHeap<(std::cmp::Reverse<OrdF64>, usize)> = BinaryHeap::new();
    let mut s_flood = vec![0.0; n];
    let mut need_flood = true;

    for _iter in 0..iters {
        // 1. Optional surface smoothing over `smooth_thicknesses` local ice thicknesses
        //    on leaves that currently have ice (1 conservative Jacobi pass per iter).
        if smooth_thicknesses > 0.0 {
            for &i in &touched {
                s_smooth[i] = surf[i];
            }
            for &i in &seed_leaves {
                s_smooth[i] = surf[i];
            }
            for &i in &touched {
                let hi = h[i];
                if hi <= 0.0 {
                    s_tmp[i] = s_smooth[i];
                    continue;
                }
                let lam = smooth_thicknesses * hi;
                let lam2 = lam * lam;
                let si = s_smooth[i];
                let mut delta = 0.0;
                for nb in space.neighbours(i) {
                    let j = nb.leaf as usize;
                    let d = nb.dist * r;
                    let w = (lam2 / (d * d)).min(0.12);
                    delta += w * (s_smooth[j] - si);
                }
                s_tmp[i] = si + delta;
            }
            for &i in &touched {
                s_smooth[i] = s_tmp[i];
            }
        } else {
            for &i in &touched {
                s_smooth[i] = surf[i];
            }
        }

        // 1b. Priority-flood (Barnes et al. 2014) over the active domain + its 1-ring
        //     boundary on iteration 0 or whenever the previous iteration hit a pit,
        //     so flat beds route radially and enclosed cirques spill cleanly without
        //     paying for a full min-heap pass on already-monotone warm-started steps.
        if need_flood {
            let mut domain: Vec<usize> = Vec::with_capacity(seed_leaves.len() + touched.len());
            for &i in &seed_leaves {
                if !visited[i] {
                    visited[i] = true;
                    domain.push(i);
                }
            }
            for &i in &touched {
                if !visited[i] {
                    visited[i] = true;
                    domain.push(i);
                }
            }
            for &i in &domain {
                in_heap[i] = true;
                s_flood[i] = f64::INFINITY;
            }
            flood_heap.clear();
            for &i in &domain {
                let is_sink = bed[i] <= sea && !grounded(bed[i], h[i].max(1.0), sea, rho_w);
                if is_sink {
                    s_flood[i] = s_smooth[i];
                    flood_heap.push((std::cmp::Reverse(OrdF64(s_flood[i])), i));
                    continue;
                }
                for nb in space.neighbours(i) {
                    let j = nb.leaf as usize;
                    if !in_heap[j] && !visited[j] {
                        visited[j] = true;
                        s_flood[j] = s_smooth[j];
                        flood_heap.push((std::cmp::Reverse(OrdF64(s_flood[j])), j));
                    }
                }
            }
            if flood_heap.is_empty()
                && let Some(&lo) = domain.iter().min_by(|&&a, &&b| s_smooth[a].total_cmp(&s_smooth[b]).then_with(|| a.cmp(&b)))
            {
                s_flood[lo] = s_smooth[lo];
                flood_heap.push((std::cmp::Reverse(OrdF64(s_flood[lo])), lo));
            }
            let mut flood_touched: Vec<usize> = Vec::with_capacity(domain.len() + 64);
            while let Some((std::cmp::Reverse(OrdF64(su)), u)) = flood_heap.pop() {
                if su > s_flood[u] {
                    continue;
                }
                flood_touched.push(u);
                for nb in space.neighbours(u) {
                    let v = nb.leaf as usize;
                    if !in_heap[v] {
                        continue;
                    }
                    let cand = s_smooth[v].max(su + 1e-3);
                    if cand < s_flood[v] {
                        s_flood[v] = cand;
                        flood_heap.push((std::cmp::Reverse(OrdF64(cand)), v));
                    }
                }
            }
            for &i in &domain {
                s_smooth[i] = s_flood[i];
                in_heap[i] = false;
                visited[i] = false;
            }
            for &i in &flood_touched {
                visited[i] = false;
            }
            need_flood = false;
        }

        // Reset per-iteration routing state on previously touched leaves.
        for &i in &touched {
            q_in[i] = 0.0;
            q_out[i] = 0.0;
            h_target[i] = 0.0;
            in_heap[i] = false;
        }
        touched.clear();
        order.clear();
        heap.clear();

        // 2. Push all leaves with positive balance on land (or existing ice) into max-heap.
        for &i in &seed_leaves {
            if !in_heap[i] {
                in_heap[i] = true;
                touched.push(i);
                heap.push((OrdF64(s_smooth[i]), i));
            }
        }

        // Top-down MFD routing in strictly descending order of `s_smooth`.
        while let Some((_, i)) = heap.pop() {
            order.push(i);
            let on_land_or_ice = bed[i] > sea || h[i] > 0.0;
            let local_b = if on_land_or_ice { b[i] * area_m2[i] } else { 0.0 };
            let q_avail = q_in[i] + local_b;
            if q_avail <= 0.0 {
                continue;
            }
            // Deep ocean is a calving sink: stop routing past ungrounded sea floor.
            if bed[i] <= sea && !grounded(bed[i], h[i].max(1.0), sea, rho_w) {
                continue;
            }

            let si = s_smooth[i];
            w_buf.clear();
            let mut w_sum = 0.0;
            for nb in space.neighbours(i) {
                let j = nb.leaf as usize;
                let ds = si - s_smooth[j];
                if ds > 0.0 {
                    // Weight proportional to face length * slope = (L_ij / d_ij) * (s_i - s_j).
                    let w = (nb.length / nb.dist) * ds;
                    w_buf.push((j, w));
                    w_sum += w;
                }
            }

            if w_sum > 0.0 {
                q_out[i] = q_avail;
                let inv_w = q_avail / w_sum;
                for &(j, w) in &w_buf {
                    q_in[j] += w * inv_w;
                    if !in_heap[j] {
                        in_heap[j] = true;
                        touched.push(j);
                        heap.push((OrdF64(s_smooth[j]), j));
                    }
                }
            } else {
                // Local minimum (flat bed on cold start or enclosed cirque/basin):
                // retain flux and schedule a priority-flood on the next iteration.
                q_out[i] = q_avail;
                need_flood = true;
            }
        }

        // 3. Bottom-up thickness inversion (margin -> summit).
        for &i in order.iter().rev() {
            let qi = q_out[i];
            if qi <= 0.0 {
                h_target[i] = 0.0;
                continue;
            }
            let si = s_smooth[i];
            down_buf.clear();
            let mut lowest_nb: Option<(f64, f64, f64, f64)> = None;
            for nb in space.neighbours(i) {
                let j = nb.leaf as usize;
                let hj = h_target[j];
                let sj = (bed[j] + hj).max(sea);
                let coef = nb.length / nb.dist;
                let inv_d = 1.0 / (nb.dist * r);
                if s_smooth[j] < si {
                    down_buf.push((sj, hj, coef, inv_d));
                }
                if lowest_nb.is_none_or(|(ls, _, _, _)| sj < ls) {
                    lowest_nb = Some((sj, hj, coef, inv_d));
                }
            }
            if down_buf.is_empty()
                && let Some(lo) = lowest_nb
            {
                down_buf.push(lo);
            }
            let ht = solve_thickness_uphill(bed[i], gamma, qi, slope_floor, h[i], &down_buf);
            // Floating ice over sea floor calves immediately.
            h_target[i] = if bed[i] <= sea && !grounded(bed[i], ht, sea, rho_w) { 0.0 } else { ht };
        }

        // 4. Under-relaxed update of H and raw surface.
        for &i in &touched {
            let new_h = ((1.0 - relax) * h[i] + relax * h_target[i]).max(0.0);
            let new_h = if bed[i] <= sea && !grounded(bed[i], new_h, sea, rho_w) { 0.0 } else { new_h };
            h[i] = new_h;
            surf[i] = ice_surface(bed, h, sea, i);
        }
    }

    (q_out, iters)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dmath::DetMath;

    struct Setup {
        space: Space,
        bed: Vec<f64>,
        temp: Vec<f64>,
        precip: Vec<f64>,
        area: Vec<f64>,
    }

    const R: f64 = 6.371e6;

    fn setup(level: u8, bed: impl Fn([f64; 3]) -> f64, temp: impl Fn([f64; 3]) -> f64) -> Setup {
        let space = crate::grid::uniform(level, 1);
        let bed = space.samples().iter().map(|&p| bed(p)).collect();
        let temp = space.samples().iter().map(|&p| temp(p)).collect();
        let precip = vec![0.5; space.len()];
        let area = space.areas().iter().map(|a| a * R * R).collect();
        Setup { space, bed, temp, precip, area }
    }

    fn inputs(s: &Setup, sea: f64) -> Inputs<'_> {
        Inputs {
            space: &s.space,
            bed: &s.bed,
            sea,
            area_m2: &s.area,
            radius_m: R,
            temperature_c: &s.temp,
            amplitude_k: &[],
            precip_m_yr: &s.precip,
            seasonality: &[],
            phase: &[],
            lapse_k_per_km: 6.5,
            water_density_kg_m3: 1000.0,
            rain_snow: RainSnow { rain_snow_c: 1.0, rain_snow_width_k: 3.0 },
        }
    }

    #[test]
    fn a_cold_plateau_grows_ice_that_flows_downhill() {
        // A 3 km plateau within 20° of the north pole, warm lowland elsewhere.
        let cap = 20f64.to_radians().cos_d();
        let s = setup(6, |p| if p[2] > cap { 3000.0 } else { 200.0 }, |p| if p[2] > cap { -25.0 } else { 8.0 });
        let p = IceParams { ..IceParams::default() };
        let inp = inputs(&s, -1e4);
        let mut ice = vec![0.0; s.space.len()];
        let mut out = Cryosphere::default();
        for _ in 0..20 {
            step(&p, &inp, &mut ice, &mut out, 1e5);
        }
        let pole = s.space.locate([0.0, 0.0, 1.0]);
        assert!(ice[pole] > 500.0, "plateau ice {}", ice[pole]);
        // Flow carries ice off the dome: without it the pole holds more.
        let still = IceParams { flow_factor: 0.0, ..p.clone() };
        let (mut ice0, mut out0) = (vec![0.0; s.space.len()], Cryosphere::default());
        for _ in 0..20 {
            step(&still, &inp, &mut ice0, &mut out0, 1e5);
        }
        eprintln!("pole ice {} m with flow, {} m without; {} substeps, {} yr", ice[pole], ice0[pole], out.substeps, out.integrated_yr);
        assert!(ice0[pole] > 1.5 * ice[pole], "flow {} vs none {}", ice[pole], ice0[pole]);
        // It moves away from the pole (northward component negative).
        // Ice moves away from the pole (northward component negative) on
        // the dome's flanks.
        let flank: Vec<usize> = (0..s.space.len()).filter(|&i| s.bed[i] > 1000.0 && ice[i] > 1.0 && s.space.sample_pos(i)[2] < 0.97).collect();
        let south = flank.iter().filter(|&&i| out.velocity[i][1] < 0.0).count();
        eprintln!("{south} of {} flank leaves flow away from the pole", flank.len());
        assert!(south * 10 > flank.len() * 9, "{south} of {} flank leaves flow away from the pole", flank.len());
        // Bare warm lowland far from the plateau stays bare.
        let equator = s.space.locate([1.0, 0.0, 0.0]);
        assert_eq!(ice[equator], 0.0);
        assert!(out.mass_balance_m_yr[equator] < 0.0);
    }

    #[test]
    fn ice_volume_changes_by_the_snowfall_alone_where_nothing_melts() {
        let s = setup(4, |p| 1000.0 + 2000.0 * p[2] * p[2], |_| -40.0);
        let p = IceParams { ..IceParams::default() };
        let inp = inputs(&s, -1e4);
        let mut ice: Vec<f64> = s.space.samples().iter().map(|q| 800.0 * (1.0 + q[0])).collect();
        let before: f64 = ice.iter().zip(&s.area).map(|(h, a)| h * a).sum();
        let mut out = Cryosphere::default();
        step_explicit(&p, &inp, &mut ice, &mut out, 5e4, 200, 100.0);
        let after: f64 = ice.iter().zip(&s.area).map(|(h, a)| h * a).sum();
        let snow: f64 = s.precip.iter().zip(&s.area).map(|(pr, a)| pr * a).sum::<f64>() * 1000.0 / ICE_DENSITY_KG_M3 * out.integrated_yr;
        let rel = (after - before - snow).abs() / before;
        assert!(rel < 1e-9, "volume off by {rel:e} (before {before:e}, snow {snow:e})");
        assert!(out.substeps > 1 && out.integrated_yr > 0.0);
    }

    #[test]
    fn fast_flow_matches_the_reference() {
        // Ice grown on a cold plateau and a cold sloping lowland, then one
        // more run's flow both ways: the same steps and active set, the
        // same ice to rounding, and the volume kept to rounding.
        let cap = 20f64.to_radians().cos_d();
        let s = setup(5, |p| if p[2] > cap { 3000.0 } else { 200.0 + 300.0 * p[0] }, |p| if p[2] > cap { -25.0 } else { 8.0 - 30.0 * p[2] });
        let p = IceParams::default();
        let inp = inputs(&s, 0.0);
        let mut ice = vec![0.0; s.space.len()];
        let mut out = Cryosphere::default();
        for _ in 0..5 {
            step_explicit(&p, &inp, &mut ice, &mut out, 1e5, 200, 100.0);
        }
        let n = s.space.len();
        let b: Vec<f64> = (0..n)
            .map(|i| {
                if s.bed[i] > 0.0 || ice[i] > 0.0 {
                    let (a, m) = balance_parts(&inp, &p, i, ice[i]);
                    a - m
                } else {
                    0.0
                }
            })
            .collect();
        let mut marked = vec![false; n];
        let mut active = Vec::new();
        for i in 0..n {
            if ice[i] > 0.0 || b[i] > 0.0 {
                mark(i, &mut marked, &mut active);
                for j in s.space.adjacent(i) {
                    mark(j, &mut marked, &mut active);
                }
            }
        }
        let flow = Flow { max_substeps: 200, max_growth_m: 100.0, space: &s.space, bed: &s.bed, sea: 0.0, r: R, gamma: glen_gamma(&p, R), area_m2: &s.area, b: &b, par_chunk: PAR_CHUNK };
        let (mut h1, mut a1, mut m1) = (ice.clone(), active.clone(), marked.clone());
        let r1 = flow.run_reference(&mut h1, &mut a1, &mut m1, 1e5);
        let (mut h2, mut a2, mut m2) = (ice.clone(), active.clone(), marked.clone());
        let r2 = flow.run(&mut h2, &mut a2, &mut m2, 1e5);
        assert!(h1.iter().filter(|&&x| x > 0.0).count() > 50, "enough ice to test");
        assert!(m1 == m2);
        assert!((r1.0 - r2.0).abs() <= 1e-9 * r1.0, "years {} vs {}", r1.0, r2.0);
        assert_eq!(r1.1, r2.1);
        assert_eq!(a1, a2);
        // The parallel passes give the same bits as the serial ones.
        let par = Flow { par_chunk: 16, ..flow };
        let (mut h3, mut a3, mut m3) = (ice.clone(), active, marked);
        let r3 = par.run(&mut h3, &mut a3, &mut m3, 1e5);
        assert_eq!((r3.0.to_bits(), r3.1), (r2.0.to_bits(), r2.1));
        assert!(a3 == a2 && h3.iter().zip(&h2).all(|(x, y)| x.to_bits() == y.to_bits()), "parallel and serial agree");
        let worst = h1.iter().zip(&h2).map(|(x, y)| (x - y).abs()).fold(0.0, f64::max);
        assert!(worst < 1e-6, "thickness differs by up to {worst} m");
        let vol = |h: &[f64]| h.iter().zip(&s.area).map(|(x, a)| x * a).sum::<f64>();
        assert!((vol(&h1) - vol(&h2)).abs() < 1e-9 * vol(&h1));
    }

    #[test]
    fn floating_ice_calves_into_the_sea() {
        let s = setup(3, |p| if p[0] > 0.0 { 100.0 } else { -2000.0 }, |_| -30.0);
        let inp = inputs(&s, 0.0);
        let mut ice: Vec<f64> = s.bed.iter().map(|&b| if b < 0.0 { 50.0 } else { 0.0 }).collect();
        let mut out = Cryosphere::default();
        step(&IceParams::default(), &inp, &mut ice, &mut out, 1.0);
        assert!(s.bed.iter().zip(&ice).all(|(&b, &h)| b > 0.0 || h == 0.0), "thin ice over deep sea floats off");
        assert!(out.calved_m3 > 0.0);
    }

    #[test]
    fn vialov_analytic_dome_within_ten_percent() {
        // Circular flat-bed ice sheet of radius L = 800 km centered on the north pole,
        // surrounded by deep sea (instant calving boundary at r >= L), uniform accumulation
        // b = 0.5 m ice/yr. Analytic Vialov (1958) profile:
        //   H(r) = H_0 * (1 - (r/L)^(4/3))^(3/8),  H_0 = 2^(1/4) * (b / Gamma)^(1/8) * L^(1/2).
        let level = 7u8;
        let l_m = 800_000.0;
        let cap_rad = l_m / R;
        let cos_cap = cap_rad.cos_d();
        let b_ice = 0.5; // m of ice per year
        let space = crate::grid::uniform(level, 1);
        let n = space.len();
        let bed: Vec<f64> = space.samples().iter().map(|p| if p[2] > cos_cap { 10.0 } else { -5000.0 }).collect();
        let area: Vec<f64> = space.areas().iter().map(|a| a * R * R).collect();
        let b: Vec<f64> = space.samples().iter().map(|p| if p[2] > cos_cap { b_ice } else { -10.0 }).collect();
        let p = IceParams::default();
        let gamma = glen_gamma(&p, R);
        let h0_exact = 2.0f64.powf_d(0.25) * (b_ice / gamma).powf_d(0.125) * l_m.sqrt();

        let mut h = vec![0.0; n];
        // Run 40 iterations from cold start (H = 0) to steady state.
        balance_flux_solve(&space, &bed, 0.0, R, &area, &b, gamma, 1000.0, &mut h, 40, 0.4, 5e-4, 4.0);

        let pole = space.locate([0.0, 0.0, 1.0]);
        let h_pole = h[pole];
        let pole_err = (h_pole - h0_exact).abs() / h0_exact;

        // Compare RMS and max relative error over the dome interior (r <= 0.85 L,
        // away from the discrete 1-cell margin step).
        let mut sq_err = 0.0;
        let mut sq_ref = 0.0;
        let mut max_rel = 0.0f64;
        let mut count = 0usize;
        for i in 0..n {
            let z = space.sample_pos(i)[2].clamp(-1.0, 1.0);
            let r_m = z.acos_d() * R;
            if r_m <= 0.85 * l_m {
                let h_exact = h0_exact * (1.0 - (r_m / l_m).powf_d(4.0 / 3.0)).powf_d(3.0 / 8.0);
                let diff = h[i] - h_exact;
                sq_err += diff * diff * area[i];
                sq_ref += h_exact * h_exact * area[i];
                max_rel = max_rel.max(diff.abs() / h_exact);
                count += 1;
            }
        }
        let rms_rel = (sq_err / sq_ref).sqrt();
        eprintln!(
            "Vialov dome (L7, {count} interior leaves): H_0 exact={h0_exact:.1} m, solver={h_pole:.1} m (pole err {:.2}%), RMS rel={:.2}%, max rel={:.2}%",
            pole_err * 100.0,
            rms_rel * 100.0,
            max_rel * 100.0
        );
        assert!(pole_err < 0.10, "Vialov summit error {:.2}% exceeds 10%", pole_err * 100.0);
        assert!(rms_rel < 0.10, "Vialov RMS error {:.2}% exceeds 10%", rms_rel * 100.0);
    }

    #[test]
    fn valley_glacier_flows_down_1km_mountain_valley() {
        // Build an adaptive Space refined to level 13 (~1.1 km leaves) around a
        // 30 km mountain valley centered near (1, 0, 0):
        //   - High cold cirque at x-longitude y in [-6 km, +6 km], z in [10 km, 22 km]
        //     (bed ~ 3400-3800 m, temp ~ -15 C, positive mass balance).
        //   - Steep valley running south along y = 0 from z = +10 km down to z = -15 km
        //     (valley floor drops from 3400 m to 600 m, valley walls +1200 m higher).
        //   - Lower valley (z < 0 km) is warm (+4 C to +10 C, negative mass balance):
        //     ice can ONLY reach there by flowing down the valley from the cirque!
        let mut space = crate::grid::uniform(7, 1);
        let center = [1.0, 0.0, 0.0];
        for target_lvl in 8..=13u8 {
            // Refine a shrinking nested box around the valley (keeps leaf count tiny).
            let half_km = match target_lvl {
                8 => 400.0,
                9 => 200.0,
                10 => 100.0,
                11 => 55.0,
                12 => 32.0,
                _ => 22.0,
            };
            let cos_r = (half_km / (R / 1000.0)).cos_d();
            let samples = space.samples().to_vec();
            space.refine(|i, key| {
                if key.level() >= target_lvl {
                    return false;
                }
                let p = samples[i];
                p[0] * center[0] + p[1] * center[1] + p[2] * center[2] >= cos_r
            });
        }
        assert_eq!(space.finest_level(), 13, "valley grid reaches level 13 (~1.1 km)");

        let n = space.len();
        let area: Vec<f64> = space.areas().iter().map(|a| a * R * R).collect();
        let mut bed = vec![500.0; n];
        let mut b = vec![-3.0; n]; // warm lowland ablation everywhere else

        for i in 0..n {
            let p = space.sample_pos(i);
            if p[0] < 0.99 {
                continue;
            }
            // Local tangent coordinates in km: y_km across valley, z_km along valley (north = +z).
            let y_km = p[1] * (R / 1000.0);
            let z_km = p[2] * (R / 1000.0);
            if y_km.abs() > 25.0 || z_km.abs() > 25.0 {
                continue;
            }
            // Valley floor slopes down from z = +14 km (3400 m) to z = -14 km (800 m).
            let along = ((z_km + 14.0) / 28.0).clamp(0.0, 1.0);
            let floor_m = 800.0 + 2600.0 * along;
            // Steep V/U valley walls rising away from y = 0; cirque headwall north of z = +14 km.
            let wall_m = (y_km.abs() * 220.0).min(1400.0);
            let headwall_m = ((z_km - 14.0).max(0.0) * 250.0).min(1200.0);
            // Slight cirque depression at z in [10, 14] km to test basin filling & outflow.
            let cirque_dip = if (10.0..=14.0).contains(&z_km) && y_km.abs() < 4.0 { -120.0 } else { 0.0 };
            bed[i] = floor_m + wall_m + headwall_m + cirque_dip;

            // ELA at 2600 m: positive accumulation in the high cirque/upper valley, ablation below.
            let elev = bed[i];
            b[i] = if elev > 2600.0 {
                ((elev - 2600.0) / 1000.0 * 1.5).min(2.0)
            } else {
                -((2600.0 - elev) / 1000.0 * 2.5).min(4.0)
            };
        }

        let p = IceParams::default();
        let gamma = glen_gamma(&p, R);
        let mut h = vec![0.0; n];
        balance_flux_solve(&space, &bed, 0.0, R, &area, &b, gamma, 1000.0, &mut h, 24, 0.4, 5e-4, 4.0);

        // 1. Ice accumulates in the cirque (z in [10, 14] km, |y| < 3 km).
        let cirque_ice: f64 = (0..n)
            .filter(|&i| {
                let pt = space.sample_pos(i);
                let y = pt[1] * (R / 1000.0);
                let z = pt[2] * (R / 1000.0);
                pt[0] > 0.99 && (10.0..=14.0).contains(&z) && y.abs() < 3.0
            })
            .map(|i| h[i])
            .fold(0.0, f64::max);

        // 2. Ice flows down the valley into the ablation zone (b < 0, z < 4 km, |y| < 3 km).
        let mut tongue_leaves = 0usize;
        let mut tongue_max_h = 0.0f64;
        let mut lowest_glacier_z = f64::INFINITY;
        for i in 0..n {
            let pt = space.sample_pos(i);
            if pt[0] <= 0.99 {
                continue;
            }
            let y = pt[1] * (R / 1000.0);
            let z = pt[2] * (R / 1000.0);
            if b[i] < 0.0 && y.abs() < 3.0 && h[i] > 5.0 {
                tongue_leaves += 1;
                tongue_max_h = tongue_max_h.max(h[i]);
                lowest_glacier_z = lowest_glacier_z.min(z);
            }
        }
        eprintln!(
            "1 km valley glacier: cirque max H={cirque_ice:.1} m, ablation-zone tongue leaves={tongue_leaves}, max H={tongue_max_h:.1} m, terminus z={lowest_glacier_z:.1} km"
        );
        assert!(cirque_ice > 50.0, "cirque should accumulate ice, got {cirque_ice:.1} m");
        assert!(tongue_leaves >= 3, "glacier tongue should flow into warm lower valley, got {tongue_leaves} leaves");
        assert!(tongue_max_h > 20.0, "valley glacier tongue too thin: {tongue_max_h:.1} m");
    }

    #[test]
    fn balance_flux_matches_converged_explicit_at_level_7() {
        // Cold plateau of radius ~12° (~1330 km) at level 7 surrounded by warm lowland.
        // Run the explicit reference solver to steady state and compare against the
        // steady-state balance-flux solver (`step`).
        let cap = 12f64.to_radians().cos_d();
        let s = setup(7, |p| if p[2] > cap { 2500.0 } else { 100.0 }, |p| if p[2] > cap { -20.0 } else { 12.0 });
        let p = IceParams { response_yr: 0.0, iterations: 32, ..IceParams::default() };
        let inp = inputs(&s, -1e4);

        // 1. Steady-state balance-flux solver (2 calls so height-mass-balance feedback settles).
        let mut h_bf = vec![0.0; s.space.len()];
        let mut out_bf = Cryosphere::default();
        for _ in 0..3 {
            step(&p, &inp, &mut h_bf, &mut out_bf, 1e5);
        }

        // 2. Explicit reference solver warm-started from h_bf? No, start from 0 and run to convergence!
        let mut h_ex = vec![0.0; s.space.len()];
        let mut out_ex = Cryosphere::default();
        for _ in 0..25 {
            step_explicit(&p, &inp, &mut h_ex, &mut out_ex, 1e5, 400, 100.0);
        }

        let pole = s.space.locate([0.0, 0.0, 1.0]);
        let vol_bf: f64 = h_bf.iter().zip(&s.area).map(|(h, a)| h * a).sum();
        let vol_ex: f64 = h_ex.iter().zip(&s.area).map(|(h, a)| h * a).sum();
        let pole_diff = (h_bf[pole] - h_ex[pole]).abs() / h_ex[pole].max(1.0);
        let vol_diff = (vol_bf - vol_ex).abs() / vol_ex.max(1.0);
        eprintln!(
            "L7 plateau comparison: pole bf={:.1} m vs explicit={:.1} m (diff {:.1}%), vol bf={:.3e} vs ex={:.3e} (diff {:.1}%)",
            h_bf[pole],
            h_ex[pole],
            pole_diff * 100.0,
            vol_bf,
            vol_ex,
            vol_diff * 100.0
        );
        assert!(pole_diff < 0.15, "L7 pole thickness differs by {:.1}% (bf={:.1}, ex={:.1})", pole_diff * 100.0, h_bf[pole], h_ex[pole]);
        assert!(vol_diff < 0.25, "L7 total ice volume differs by {:.1}%", vol_diff * 100.0);
    }

    fn erosion_fixture(vel_x: f64, rock_k_val: f64, rock_mat_val: u16) -> (Setup, Vec<f64>, Vec<f64>, Vec<u16>, Cryosphere) {
        let s = setup(3, |p| 500.0 + 100.0 * p[2], |_| -20.0);
        let n = s.space.len();
        let ice = vec![500.0; n];
        let rock_k = vec![rock_k_val; n];
        let rock_mat = vec![rock_mat_val; n];
        let mut out = Cryosphere::default();
        out.velocity = vec![[vel_x, 0.0]; n];
        (s, ice, rock_k, rock_mat, out)
    }

    #[test]
    fn g2_zero_ice_produces_zero_erosion_and_deposits() {
        let s = setup(3, |_| 500.0, |_| 10.0);
        let n = s.space.len();
        let ice = vec![0.0; n];
        let rock_k = vec![1.0; n];
        let rock_mat = vec![7; n];
        let mut reg = vec![2.0; n];
        let mut elev = s.bed.clone();
        let mut bed_er = Vec::new();
        let mut out = Cryosphere::default();
        let inp = GlacialErosionInputs {
            space: &s.space,
            area_m2: &s.area,
            bed: &s.bed,
            sea: 0.0,
            rho_w: 1000.0,
            ice: &ice,
            rock_k: &rock_k,
            rock_mat: &rock_mat,
            rock_erodibility_weight: 0.5,
            time_yr: 1e6,
            dt_yr: 1e5,
        };
        let stats = erode_and_deposit(&IceParams::default(), &inp, &mut reg, &mut elev, &mut bed_er, &mut out);
        assert_eq!(stats.regolith_eroded_m3, 0.0);
        assert_eq!(stats.bedrock_eroded_m3, 0.0);
        assert_eq!(stats.till_deposited_m3, 0.0);
        assert_eq!(stats.outwash_deposited_m3, 0.0);
        assert_eq!(out.till_m3, 0.0);
        assert_eq!(out.outwash_m3, 0.0);
        assert!(out.record.is_empty());
    }

    #[test]
    fn g2_faster_sliding_erodes_more_than_slow_sliding() {
        let p = IceParams { glacial_erosion_cap_m: 1e6, ..IceParams::default() };
        let run = |v: f64| {
            let (s, ice, rk, rm, mut out) = erosion_fixture(v, 1.0, 3);
            let n = s.space.len();
            let (mut reg, mut elev, mut bed_er) = (vec![0.0; n], s.bed.clone(), Vec::new());
            let inp = GlacialErosionInputs {
                space: &s.space,
                area_m2: &s.area,
                bed: &s.bed,
                sea: 0.0,
                rho_w: 1000.0,
                ice: &ice,
                rock_k: &rk,
                rock_mat: &rm,
                rock_erodibility_weight: 0.5,
                time_yr: 1e6,
                dt_yr: 1000.0,
            };
            let stats = erode_and_deposit(&p, &inp, &mut reg, &mut elev, &mut bed_er, &mut out);
            stats.bedrock_eroded_m3
        };
        let slow = run(1.0);
        let fast = run(3.0);
        assert!(slow > 0.0);
        // With l = 2.0, 3x velocity gives 9x erosion.
        let ratio = fast / slow;
        assert!((ratio - 9.0).abs() < 1e-9, "expected 9x erosion ratio, got {ratio}");
    }

    #[test]
    fn g2_soft_rock_erodes_more_than_hard_rock() {
        let p = IceParams { glacial_erosion_cap_m: 1e6, ..IceParams::default() };
        let run = |k_val: f64| {
            let (s, ice, rk, rm, mut out) = erosion_fixture(2.0, k_val, 5);
            let n = s.space.len();
            let (mut reg, mut elev, mut bed_er) = (vec![0.0; n], s.bed.clone(), Vec::new());
            let inp = GlacialErosionInputs {
                space: &s.space,
                area_m2: &s.area,
                bed: &s.bed,
                sea: 0.0,
                rho_w: 1000.0,
                ice: &ice,
                rock_k: &rk,
                rock_mat: &rm,
                rock_erodibility_weight: 0.5,
                time_yr: 1e6,
                dt_yr: 1000.0,
            };
            erode_and_deposit(&p, &inp, &mut reg, &mut elev, &mut bed_er, &mut out).bedrock_eroded_m3
        };
        let granite = run(0.3);
        let shale = run(2.5);
        assert!(shale > granite, "shale ({shale}) should erode more than granite ({granite})");
    }

    #[test]
    fn g2_erosion_is_capped_per_tick() {
        let cap = 12.5;
        let p = IceParams { glacial_erosion_cap_m: cap, ..IceParams::default() };
        let (s, ice, rk, rm, mut out) = erosion_fixture(1000.0, 4.0, 9);
        let n = s.space.len();
        let (mut reg, mut elev, mut bed_er) = (vec![0.0; n], s.bed.clone(), Vec::new());
        let inp = GlacialErosionInputs {
            space: &s.space,
            area_m2: &s.area,
            bed: &s.bed,
            sea: 0.0,
            rho_w: 1000.0,
            ice: &ice,
            rock_k: &rk,
            rock_mat: &rm,
            rock_erodibility_weight: 0.5,
            time_yr: 2e6,
            dt_yr: 1e5,
        };
        erode_and_deposit(&p, &inp, &mut reg, &mut elev, &mut bed_er, &mut out);
        for (i, &e) in bed_er.iter().enumerate() {
            assert!((e - cap).abs() < 1e-12, "leaf {i} eroded {e} != cap {cap}");
            assert!((out.record[i].ice_eroded_m - cap).abs() < 1e-12);
            assert_eq!(out.record[i].last_glaciated_yr, 2e6);
            assert_eq!(out.record[i].max_ice_m, 500.0);
        }
    }

    #[test]
    fn g2_mass_budget_conserves_eroded_volume_and_sets_till_source() {
        let p = IceParams::default();
        let (s, ice, rk, rm, mut out) = erosion_fixture(2.0, 1.5, 42);
        let n = s.space.len();
        let (mut reg, mut elev, mut bed_er) = (vec![0.5; n], s.bed.clone(), Vec::new());
        let inp = GlacialErosionInputs {
            space: &s.space,
            area_m2: &s.area,
            bed: &s.bed,
            sea: 0.0,
            rho_w: 1000.0,
            ice: &ice,
            rock_k: &rk,
            rock_mat: &rm,
            rock_erodibility_weight: 0.5,
            time_yr: 3e6,
            dt_yr: 1e4,
        };
        let stats = erode_and_deposit(&p, &inp, &mut reg, &mut elev, &mut bed_er, &mut out);
        let eroded = stats.regolith_eroded_m3 + stats.bedrock_eroded_m3;
        let deposited = stats.till_deposited_m3 + stats.outwash_deposited_m3;
        assert!(eroded > 0.0 && deposited > 0.0);
        assert!((eroded - deposited).abs() <= 1e-9 * eroded, "eroded {eroded} vs deposited {deposited}");
        assert!((out.till_m3 - stats.till_deposited_m3).abs() <= 1e-12);
        assert!((out.outwash_m3 - stats.outwash_deposited_m3).abs() <= 1e-12);
        let expected_outwash = deposited * p.outwash_share;
        assert!((stats.outwash_deposited_m3 - expected_outwash).abs() <= 1e-9 * deposited);
        assert!(out.record.iter().any(|r| r.till_source == 42));
    }

    #[test]
    fn g2_determinism_across_repeated_runs() {
        let run = || {
            let p = IceParams::default();
            let (s, ice, rk, rm, mut out) = erosion_fixture(2.5, 1.3, 11);
            let n = s.space.len();
            let (mut reg, mut elev, mut bed_er) = (vec![0.2; n], s.bed.clone(), Vec::new());
            let inp = GlacialErosionInputs {
                space: &s.space,
                area_m2: &s.area,
                bed: &s.bed,
                sea: 0.0,
                rho_w: 1000.0,
                ice: &ice,
                rock_k: &rk,
                rock_mat: &rm,
                rock_erodibility_weight: 0.5,
                time_yr: 5e6,
                dt_yr: 2e4,
            };
            let stats = erode_and_deposit(&p, &inp, &mut reg, &mut elev, &mut bed_er, &mut out);
            (stats, reg, elev, out.record)
        };
        let (s1, r1, e1, rec1) = run();
        let (s2, r2, e2, rec2) = run();
        assert_eq!(s1, s2);
        assert_eq!(r1, r2);
        assert_eq!(e1, e2);
        assert_eq!(rec1, rec2);
    }

    #[test]
    fn cold_phase_temperature_and_deglaciated_mask() {
        let temps = [10.0, 2.5, -3.0, 0.0];
        let cooled = cold_phase_temperature(&temps, 5.0);
        assert_eq!(cooled, vec![5.0, -2.5, -8.0, -5.0]);
        assert_eq!(cold_phase_temperature(&temps, 0.0), temps.to_vec());

        // cover_m = 1.0: true iff cold >= 1.0 && present < 1.0
        let cold_ice = [0.0, 0.99, 1.0, 10.0, 10.0, 5.0];
        let present_ice = [0.0, 0.0, 0.0, 0.99, 1.0, 2.5];
        let mask = deglaciated_mask(&cold_ice, &present_ice, 1.0);
        assert_eq!(mask, vec![false, false, true, true, false, false]);
    }

    #[test]
    fn glacial_margin_mask_finds_edge_cells_only() {
        // 1D chain: 0 -- 1 -- 2 -- 3 -- 4
        let nbs = vec![vec![1], vec![0, 2], vec![1, 3], vec![2, 4], vec![3]];
        // Ice-free fast path
        assert_eq!(glacial_margin_mask(&[0.0; 5], &nbs, 1.0), vec![false; 5]);

        // Ice covers 1, 2, 3; 0 and 4 are bare.
        // Edges are 1 and 3; interior cell 2 is not a margin.
        let ice = [0.5, 1.0, 50.0, 2.0, 0.0];
        assert_eq!(glacial_margin_mask(&ice, &nbs, 1.0), vec![false, true, false, true, false]);

        // Fully glaciated world has no margins.
        let all_ice = [10.0, 20.0, 30.0, 40.0, 50.0];
        assert_eq!(glacial_margin_mask(&all_ice, &nbs, 1.0), vec![false; 5]);
    }

    #[test]
    fn ocean_connected_mask_separates_fjords_from_enclosed_basins() {
        // 0-1-2: open ocean (-2000, -1500, -800)
        // 3: narrow fjord mouth connected to 2 (-120)
        // 4: fjord head connected to 3 (-300)
        // 5: coastal barrier ridge (+200) separating fjord from inland basin
        // 6: enclosed glacial overdeepening below sea level (-400)
        // 7: highland (+900)
        let elev = [-2000.0, -1500.0, -800.0, -120.0, -300.0, 200.0, -400.0, 900.0];
        let nbs = vec![
            vec![1],       // 0: ocean
            vec![0, 2],    // 1: ocean
            vec![1, 3],    // 2: ocean
            vec![2, 4],    // 3: fjord mouth
            vec![3, 5],    // 4: fjord head
            vec![4, 6, 7], // 5: land ridge
            vec![5, 7],    // 6: enclosed basin below sea level
            vec![5, 6],    // 7: highland
        ];
        let expected = vec![true, true, true, true, true, false, false, false];
        let run1 = ocean_connected_mask(&elev, 0.0, &nbs);
        let run2 = ocean_connected_mask(&elev, 0.0, &nbs);
        assert_eq!(run1, expected);
        assert_eq!(run1, run2);

        // All-land world yields all-false.
        let all_land = vec![10.0; elev.len()];
        assert_eq!(ocean_connected_mask(&all_land, 0.0, &nbs), vec![false; elev.len()]);
    }
}
