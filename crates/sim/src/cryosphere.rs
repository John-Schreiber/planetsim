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

use rayon::prelude::*;

use crate::climate::seasons::months;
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
    /// Most flow substeps per run.
    pub max_substeps: u32,
    /// Most thickness the balance may add or melt in one substep, m.
    pub max_growth_m: f64,
    /// Runs of the cryosphere when a planet is made, so it starts with its
    /// ice instead of growing it in the first ticks.
    pub spinup_runs: u32,
}

impl Default for IceParams {
    fn default() -> Self {
        IceParams { melt_m_per_k_yr: 1.83, cover_m: 1.0, flow_factor: 1.0, max_substeps: 200, max_growth_m: 100.0, spinup_runs: 4 }
    }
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
    /// Water returned to the ocean by calving since creation, m³.
    pub calved_m3: f64,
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

/// The ice surface over leaf `i`: bed plus ice, or the sea where an
/// ice-free leaf lies under it.
#[inline]
fn surface(bed: &[f64], h: &[f64], sea: f64, i: usize) -> f64 {
    if h[i] > 0.0 { bed[i].max(sea) + h[i] } else { bed[i].max(sea) }
}

/// Marks leaf `i` active (to visit) once.
#[inline]
fn mark(i: usize, marked: &mut [bool], active: &mut Vec<usize>) {
    if !marked[i] {
        marked[i] = true;
        active.push(i);
    }
}

/// Faces per parallel task in the flow's substeps; fewer than two such
/// chunks run on the calling thread. A substep costs a few ns a face, so
/// for the few thousand leaves an ice cap covers, handing it to the thread
/// pool (and waiting for it) took longer than doing it (level 7,
/// 2026-12-13: 200 substeps over ~2000 active leaves 6.6 ms on one
/// thread; the same work split over the pool was never faster).
/// Performance only: the result is the same either way.
const PAR_CHUNK: usize = 8192;

/// A face between two leaves of the flow's active set (or one of them and
/// a bare neighbour), with its geometry: `coef` = face length / sample
/// distance, `inv` = 1 / sample distance in metres.
struct Face {
    a: u32,
    b: u32,
    coef: f64,
    inv: f64,
}

/// The faces around the flow's active leaves, each once: `ents[off[k]..
/// off[k + 1]]` are active leaf `k`'s faces in its neighbour order, the
/// high bit set where the leaf is the face's `b` side.
#[derive(Default)]
struct Faces {
    slot: Vec<u32>,
    off: Vec<u32>,
    ents: Vec<u32>,
    faces: Vec<Face>,
}

const B_SIDE: u32 = 1 << 31;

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

/// The shallow-ice flow's fixed inputs for one run.
struct Flow<'a> {
    p: &'a IceParams,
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
        while t < dt && steps < self.p.max_substeps.max(1) {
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
                sub = sub.min(self.p.max_growth_m / growth);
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
        while t < dt && steps < self.p.max_substeps.max(1) {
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
                sub = sub.min(self.p.max_growth_m / growth);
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

/// One run of the cryosphere over `dt` years: balance, flow, calving.
///
/// The flow is explicit, in substeps of at most half its stability limit
/// (`0.5 / max Σ G / A` over the ice) and of at most `max_growth_m` of
/// balance; at most `max_substeps` of them per run. When the cap binds,
/// the run integrates less time than `dt`: the ice lags the climate (it
/// still converges on the same balance, more slowly), and mass is kept.
/// The balance is taken at the run's starting thickness (the ice's height
/// feedback acts from one run to the next). Only leaves with ice, a
/// positive balance, or such a neighbour are visited.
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
    // Leaves to visit: ice or a positive balance, and their neighbours. A
    // leaf that gains ice adds its neighbours, so every ice leaf's
    // neighbours are always visited (no flux is lost).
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
    let flow = Flow { p, space: inp.space, bed, sea, r, gamma, area_m2: inp.area_m2, b: &b, par_chunk: PAR_CHUNK };
    let mut h = h0.clone();
    let (t, steps) = flow.run(&mut h, &mut active, &mut marked, dt);
    // Floating ice calves.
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
    // Derived fields.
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
            // Depth-mean velocity of the shallow-ice flux, q / H.
            let u = -gamma * h[i].powi(GLEN_N + 1) * (gx * gx + gy * gy);
            [u * gx, u * gy]
        })
        .collect();
    ice.copy_from_slice(&h);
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
        step(&p, &inp, &mut ice, &mut out, 5e4);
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
            step(&p, &inp, &mut ice, &mut out, 1e5);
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
        let flow = Flow { p: &p, space: &s.space, bed: &s.bed, sea: 0.0, r: R, gamma: glen_gamma(&p, R), area_m2: &s.area, b: &b, par_chunk: PAR_CHUNK };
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
}
