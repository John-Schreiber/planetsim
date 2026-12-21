//! Tectonic landforms at the super-tile scale (docs/deprecated/tectonic-landforms.md):
//! a deformation regime per global cell, which the sub-tile fault generator
//! ([`faults`]) reads, and karst per cell (Part C1).
//!
//! Nothing here is stored: like `ground`, it is derived from the world when
//! asked, so snapshots, plates and climate don't change.
//!
//! **The regime is a proxy.** Part A of the plan (boundary shear, a
//! distributed strain field, orogenic collapse and back-arc extension as
//! stock-and-flux processes) is not built. Until it is, [`BoundaryProxy`]
//! guesses each cell's regime from what the plates record today: boundary
//! classes, plate velocities, convergence and crustal thickness. Everything
//! downstream reads it through the [`DeformationSource`] trait, so Part A
//! can replace it with the strain record without touching the generators.
//!
//! **The lithology is behind a trait.** Karst needs to know how much of a
//! cell's rock dissolves. [`Lithology`] hides where that comes from; today
//! [`GroundLithology`] weights `ground`'s bedrock mix (rocks.toml entries
//! by setting) by each rock's `solubility` in rocks.toml. Tier 1 layer
//! stacks or a carbonate stock can implement it later.

pub mod faults;
pub mod karst;
pub mod local_grid;

use crate::dmath::DetMath;
use crate::geom::{V3, cross, dot, length, sub, tangent};
use crate::noise::smoothstep;
use crate::tectonics::Boundary;
use crate::world::World;

/// How a cell's crust is deforming.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Hash)]
pub enum Regime {
    /// No active deformation (cratons, plate interiors, ocean floor).
    #[default]
    Stable,
    /// A continental rift: a few master faults, half-grabens.
    NarrowRift,
    /// Distributed extension (Basin and Range, back-arc): many tilted
    /// blocks, horsts and grabens.
    WideRift,
    /// Shortening: thrust sheets and folds.
    FoldThrust,
    /// Shear: strike-slip faults.
    Transform,
}

/// A cell's deformation: what Part A's strain record will hold (tier 1's
/// "Deformation" entry). Directions are tangent vectors at the cell, in the
/// world's current frame; the fault generator turns them into the plate's
/// rest frame.
#[derive(Clone, Copy, Debug, Default)]
pub struct Deformation {
    pub regime: Regime,
    /// Principal axis, unit tangent vector: the extension direction for
    /// rifts, the shortening direction for fold-thrust belts, the slip
    /// direction for transforms. Zero when stable.
    pub axis: V3,
    /// Strain rate along `axis`, 1/yr (magnitude; the regime gives the sign).
    pub rate: f64,
    /// Strain accumulated in this regime (ΔL/L). The sub-tile faults' heave
    /// sums to this × width (consistency rule 1).
    pub total: f64,
    /// True when it is a guess from the boundary proxy, not a recorded
    /// strain history.
    pub proxy: bool,
}

impl Deformation {
    pub fn stable() -> Self {
        Deformation { proxy: true, ..Default::default() }
    }

    /// Years the regime has been active: `total / rate`.
    pub fn active_yr(&self) -> f64 {
        if self.rate > 0.0 { self.total / self.rate } else { 0.0 }
    }
}

/// Where a cell's deformation comes from. Part A's strain field will
/// implement this; [`BoundaryProxy`] does today.
pub trait DeformationSource: Sync {
    fn deformation(&self, world: &World, c: usize) -> Deformation;
}

/// **Proxy for Part A.** How long, in years, the proxy assumes a regime has
/// been active: total strain = rate × this. One value for every cell, so a
/// patch's faults all stop growing at the same time (the spin-up then
/// accounts for exactly `total`; see [`faults`]). Part A replaces it
/// with each cell's recorded history.
pub const PROXY_ACTIVE_YR: f64 = 5.0e6;

/// **Proxy for Part A.** Continental crust thicker than this (m of
/// `tectonic_m`) and no longer held up by convergence spreads under its own
/// weight (orogenic collapse, A3.1), here as a fixed threshold rather than
/// the stock-and-flux balance the plan asks for.
pub const COLLAPSE_THICKNESS_M: f64 = 45_000.0;

/// Strain-rate caps per regime, 1/yr (proxy calibration). They keep the
/// faults' slip rates in the range real ones have: rift master faults
/// ~0.3–1 mm/yr, Basin-and-Range faults ~0.1–0.5 mm/yr, thrusts ~0.1–1 mm/yr.
pub const MAX_RATE_NARROW: f64 = 4.0e-9;
pub const MAX_RATE_WIDE: f64 = 6.0e-9;
pub const MAX_RATE_FOLD: f64 = 2.0e-8;
pub const MAX_RATE_TRANSFORM: f64 = 2.0e-7;

/// The boundary-class proxy for the deformation regime (see the module
/// docs). In order:
///
/// 1. Ocean floor: stable (abyssal-hill faulting is not drawn).
/// 2. Continental crust at or beside a converging boundary: fold-thrust,
///    shortening along the convergence direction.
/// 3. Continental crust at or beside a spreading boundary (a continent
///    rifting apart): narrow rift, extending along the opening direction.
/// 4. A plate edge where the relative motion is mostly tangential
///    (|v_t| > 2|v_n|, plan A1): transform.
/// 5. Thick continental crust with no converging boundary within two rings
///    (orogenic-collapse stand-in), or continental crust two to three rings
///    behind a trench consuming old ocean floor (back-arc stand-in): wide
///    rift, extending down the thickness gradient or toward the trench.
/// 6. Otherwise stable.
pub struct BoundaryProxy;

/// Physical reach of deformation regimes around a plate boundary, km
/// (0d plan §3.2: expressed in km rather than leaf rings).
const BOUNDARY_REACH_KM: f64 = 100.0;
const COLLAPSE_CLEAR_KM: f64 = 180.0;
const BACKARC_MAX_KM: f64 = 260.0;

/// The relative motion across a plate edge at cell `c`, if the crust grid
/// has a neighbour on another plate: (unit normal toward that plate, opening
/// speed (+ apart), tangential speed, unit tangent along the boundary), m/yr.
pub fn edge_motion(world: &World, c: usize) -> Option<(V3, f64, f64, V3)> {
    let gspace = &world.crust_grid.space;
    let p = world.space.sample_pos(c);
    let g = gspace.locate(p);
    let t = &world.plates;
    let r = world.params.radius_m;
    let mine = t.plate[g] as usize;
    // The foreign neighbour moving fastest relative to this plate (ties to
    // the lowest index), so the choice doesn't depend on neighbour order.
    let mut best: Option<(f64, usize)> = None;
    for j in gspace.adjacent(g) {
        if t.plate[j] as usize == mine {
            continue;
        }
        let v = sub(t.plates[t.plate[j] as usize].velocity(p, r), t.plates[mine].velocity(p, r));
        let s = length(v);
        if best.is_none_or(|(b, bj)| s > b || (s == b && j < bj)) {
            best = Some((s, j));
        }
    }
    let (_, j) = best?;
    let q = gspace.sample_pos(j);
    let n = tangent(p, sub(q, p))?;
    let v = sub(t.plates[t.plate[j] as usize].velocity(p, r), t.plates[mine].velocity(p, r));
    let vn = dot(v, n);
    let along = cross(p, n);
    let vt = dot(v, along).abs();
    Some((n, vn, vt, along))
}

impl DeformationSource for BoundaryProxy {
    fn deformation(&self, world: &World, c: usize) -> Deformation {
        if !world.crust.continental[c] {
            return Deformation::stable();
        }
        let gspace = &world.crust_grid.space;
        let t = &world.plates;
        let p = world.space.sample_pos(c);
        let g = gspace.locate(p);
        let r_km = world.params.radius_m / 1000.0;
        let g_spacing_km = crate::grid::mean_spacing(gspace) * r_km;
        let width_m = g_spacing_km * 1000.0;
        let make = |regime, axis: V3, rate: f64, cap: f64| {
            let rate = rate.clamp(0.0, cap);
            Deformation { regime, axis, rate, total: rate * PROXY_ACTIVE_YR, proxy: true }
        };
        let r1_km = BOUNDARY_REACH_KM.max(g_spacing_km * 1.1);
        let r2_km = COLLAPSE_CLEAR_KM.max(g_spacing_km * 2.1);
        let r3_km = BACKARC_MAX_KM.max(g_spacing_km * 3.0);
        let max_rings = (r3_km / g_spacing_km.max(1e-6)).ceil() as u32;
        let near: Vec<(usize, f64)> = gspace
            .rings(g, max_rings)
            .into_iter()
            .map(|(u, _)| {
                let d_km = if u == g {
                    0.0
                } else {
                    dot(p, gspace.sample_pos(u)).clamp(-1.0, 1.0).acos_d() * r_km
                };
                (u, d_km)
            })
            .filter(|&(_, d_km)| d_km <= r3_km)
            .collect();
        let converging = |i: usize| matches!(t.boundary[i], Boundary::Collision | Boundary::Subduction | Boundary::IslandArc);
        let toward = |i: usize| tangent(p, sub(gspace.sample_pos(i), p));

        // 2. Shortening at or beside a converging boundary.
        if let Some(&(j, _)) = near.iter().find(|&&(i, d)| d <= r1_km && converging(i)) {
            let axis = edge_motion(world, c).map(|e| e.0).or_else(|| toward(j)).unwrap_or_else(|| fallback_axis(p));
            let conv = t.convergence_m_yr[j].abs().max(t.convergence_m_yr[g].abs());
            return make(Regime::FoldThrust, axis, conv / (2.0 * width_m), MAX_RATE_FOLD);
        }
        // 3. A continent rifting apart.
        if let Some(&(j, _)) = near.iter().find(|&&(i, d)| d <= r1_km && t.boundary[i] == Boundary::Spreading) {
            let (axis, open) = match edge_motion(world, c) {
                Some((n, vn, _, _)) => (n, vn.abs()),
                None => (toward(j).unwrap_or_else(|| fallback_axis(p)), 0.01),
            };
            return make(Regime::NarrowRift, axis, open / width_m, MAX_RATE_NARROW);
        }
        // 4. Mostly tangential motion at a plate edge.
        if let Some((_, vn, vt, along)) = edge_motion(world, c)
            && vt > 2.0 * vn.abs()
            && vt > 2e-3
        {
            return make(Regime::Transform, along, vt / width_m, MAX_RATE_TRANSFORM);
        }
        // 5a. Thick crust no longer held up by convergence.
        let held = near.iter().any(|&(i, d)| d <= r2_km && converging(i));
        let thick = world.crust.tectonic_m[c];
        if !held && thick > COLLAPSE_THICKNESS_M {
            // Spreading flows from thick toward thin crust.
            let mut gvec = [0.0; 3];
            for j in gspace.adjacent(g) {
                if let Some(d) = toward(j) {
                    let w = thick - t.tectonic_m[j];
                    gvec = [gvec[0] + w * d[0], gvec[1] + w * d[1], gvec[2] + w * d[2]];
                }
            }
            let axis = tangent(p, gvec).unwrap_or_else(|| fallback_axis(p));
            let excess = (thick - COLLAPSE_THICKNESS_M) / 10_000.0;
            return make(Regime::WideRift, axis, 3.0e-9 + 3.0e-9 * excess, MAX_RATE_WIDE);
        }
        // 5b. Behind a trench consuming old ocean floor (slab rollback).
        let trench = near.iter().find(|&&(i, d)| {
            d > r1_km && t.boundary[i] == Boundary::Subduction && t.plate[i] == t.plate[g] && {
                gspace.adjacent(i).any(|k| !t.continental[k] && t.age_myr[k] > 60.0)
            }
        });
        if let Some(&(i, _)) = trench
            && !near.iter().any(|&(k, d)| d <= r1_km && converging(k))
        {
            let axis = toward(i).unwrap_or_else(|| fallback_axis(p));
            return make(Regime::WideRift, axis, 4.0e-9, MAX_RATE_WIDE);
        }
        Deformation::stable()
    }
}

/// A tangent direction at `p` when nothing better is known: east.
fn fallback_axis(p: V3) -> V3 {
    crate::geom::tangent_frame(p).0
}

/// Deformation for every cell.
pub fn deformation_map(world: &World, src: &dyn DeformationSource) -> Vec<Deformation> {
    (0..world.space.len()).map(|c| src.deformation(world, c)).collect()
}

// ---------------------------------------------------------------------------
// Part C1: karst per cell.

/// How much of a cell's rock dissolves. Today from `ground`'s bedrock mix
/// ([`GroundLithology`]); see the module docs for what replaces it.
pub trait Lithology: Sync {
    /// Share of the bedrock that is soluble (carbonate, evaporite), 0–1.
    fn soluble(&self, world: &World, c: usize) -> f64;
    /// Thickness of the soluble rock near the surface, m.
    fn soluble_thickness_m(&self, world: &World, c: usize) -> f64 {
        self.soluble(world, c) * 600.0
    }
}

/// How readily a rock dissolves, 0–1, from `data/materials.toml`.
pub fn solubility(rock: sim_detail::tables::MaterialId) -> f64 {
    rock.props().solubility
}

/// The bedrock of `ground` (rocks.toml entries by setting, carbonate
/// platforms on warm low ground), weighted by each rock's solubility.
pub struct GroundLithology;

impl Lithology for GroundLithology {
    fn soluble(&self, world: &World, c: usize) -> f64 {
        let setting = crate::ground::setting_at(world, c);
        let parts = crate::ground::bedrock_parts(world, c, setting);
        let total: f64 = parts.iter().map(|p| p.1.max(0.0)).sum();
        if total <= 1e-12 {
            return 0.0;
        }
        parts.iter().map(|&(r, w)| w.max(0.0) * solubility(r)).sum::<f64>() / total
    }
}

/// The kind of karst a climate makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum KarstStyle {
    #[default]
    None,
    /// Humid temperate: dolines, dry valleys, poljes.
    Doline,
    /// Humid tropical: towers and cockpits.
    Tower,
}

/// Karst at one cell (plan C1).
#[derive(Clone, Copy, Debug, Default)]
pub struct KarstCell {
    /// Share of the bedrock that is soluble, 0–1 (the lithology adapter).
    pub soluble: f64,
    /// How strongly the climate dissolves it, 0–1: runoff, no frozen
    /// ground, soil CO2 from plants.
    pub climate: f64,
    /// Depth karst can reach: the soluble rock above local base level, m.
    pub depth_m: f64,
    /// Exposed karst fraction, 0–1 = soluble × climate × depth factor.
    pub fraction: f64,
    pub style: KarstStyle,
    /// Share of runoff that goes underground.
    pub underground: f64,
    /// Chemical denudation of the soluble rock, m/yr (tens of mm/kyr in
    /// humid karst). Mass leaves as solute; CO2-neutral over >100 kyr, so
    /// it does not enter the climate balance.
    pub denudation_m_yr: f64,
}

/// Runoff (m/yr) below which karst does not form: too dry.
pub const KARST_MIN_RUNOFF: f64 = 0.1;

/// Karst at cell `c` (plan C1: lithology × climate × base level). Derived,
/// not stored; the carbonate *stock* the plan wants (growing with burial by
/// shelled life) is not built, and `lith` stands in for it.
pub fn karst_at(world: &World, c: usize, lith: &dyn Lithology) -> KarstCell {
    let sea = world.params.sea_level_m;
    let above = world.elevation()[c] - sea;
    if above <= 0.0 {
        return KarstCell::default();
    }
    let soluble = lith.soluble(world, c).clamp(0.0, 1.0);
    let cl = &world.climate;
    let runoff = cl.runoff_m_yr[c].max(0.0);
    let temp = cl.temperature_c[c];
    let plants = cl.vegetation[c].clamp(0.0, 1.0);
    let climate = smoothstep(KARST_MIN_RUNOFF, 0.8, runoff) * smoothstep(-2.0, 8.0, temp) * (0.5 + 0.5 * plants);
    // Base level: the sea or the lowest neighbour, whichever is higher.
    let low = world.space.adjacent(c).map(|j| world.elevation()[j]).fold(f64::INFINITY, f64::min).max(sea);
    let relief = (world.elevation()[c] - low).max(0.0) + 0.2 * above;
    let depth_m = lith.soluble_thickness_m(world, c).min(relief);
    let fraction = (soluble * climate * smoothstep(5.0, 120.0, depth_m)).clamp(0.0, 1.0);
    let style = if fraction < 0.02 {
        KarstStyle::None
    } else if temp > 20.0 && runoff > 0.8 {
        KarstStyle::Tower
    } else {
        KarstStyle::Doline
    };
    KarstCell {
        soluble,
        climate,
        depth_m,
        fraction,
        style,
        underground: 0.7 * fraction,
        denudation_m_yr: 6.0e-5 * runoff.min(3.0) * soluble * smoothstep(-2.0, 8.0, temp),
    }
}
