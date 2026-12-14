//! Plate tectonics on crust particles (port plan §4).
//!
//! The solid earth rides on particles (`sim_space::particles`): each one is
//! a patch of crust with its plate, area, crust type, age and thicknesses,
//! stored at a fixed position in its plate's frame. A plate is an exact
//! cumulative rotation, advanced every tick, so motion is continuous and
//! rigid. Every tick ([`Tectonics::tick`]):
//!
//! 1. Leaf changes since the last gather (erosion, deposition, isostasy,
//!    uplift, the player's hand) are scattered back onto the particles that
//!    made the leaf, so they ride with the crust.
//! 2. Slabs ride on beneath their trench and are removed after
//!    `slab_reach_km` or `slab_time_myr`; part of their crust rises as arc
//!    magma in the crust above.
//! 3. The plates turn; the surface particles are binned and gathered onto
//!    the crust grid (a fixed uniform space, `crate::crust`) with a smooth
//!    kernel. Per node the most buoyant covering plate wins: continental
//!    beats oceanic, young ocean floor beats old.
//! 4. Boundaries resolve:
//!    - **No plate covers the node:** a gap. Between plates it is a ridge
//!      (new ocean floor, or stretched continent in a rift); inside one
//!      plate it is a thin spot of the particle cover, shown through it.
//!    - **A particle of another plate converges into a won node:** ocean
//!      floor subducts (and rides on under the winner); continent collides
//!      and its crust thickens the winner. Convergence drives uplift:
//!      collision orogens, Andean arcs, island arcs, in belts of a physical
//!      width (`orogen_width_km`).
//!
//! Plate forces, pole wander, rifting and plumes run on the plate clock
//! ([`Tectonics::dynamics_pass`]). Plate decisions read only the particles'
//! tectonic state, never the surface (DESIGN "continents stay predictable").
//! Ocean floor deepens with age through isostasy; arc crust that rises near
//! sea level becomes continental, which is how continents grow.

use serde::{Deserialize, Serialize};

use crate::dmath::DetMath;
use crate::geom::{V3, cross, mat3_apply, mat3_apply_t, scale};
use crate::rng::Rng;
use sim_space::Space;
use sim_space::particles::Particles;

mod crust;
mod lifecycle;
mod motion;
mod particles;
mod setup;

#[cfg(test)]
mod tests;

pub(crate) use crust::{apply_crustal_flow, apply_crustal_flow_delta, crustal_flow_delta};
use particles::{Gathered, Hood, NodeCache, Weights};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TectonicParams {
    /// Number of plates at start; 0 disables tectonics.
    pub plate_count: u32,
    /// Plates can multiply by rifting up to this many.
    pub max_plates: u32,
    /// How ragged plate outlines are (0 = Voronoi-like).
    pub plate_irregularity: f64,
    pub plate_speed_min_cm_yr: f64,
    pub plate_speed_max_cm_yr: f64,
    /// Extra speed of a plate whose whole edge is subducting (slab pull).
    pub slab_pull_cm_yr: f64,
    /// Convective vigor of the mantle relative to present-day Earth (internal
    /// heat). Scales plate speeds, plume rate and plume volcanism.
    pub mantle_vigor: f64,
    /// Vigor decays e-fold over this many Gyr as radiogenic heat runs down
    /// (0 = no decay).
    pub mantle_heat_decay_gyr: f64,
    /// Speed lost by a fully continental plate (keel drag).
    pub keel_drag_cm_yr: f64,
    /// Basal drag under continental keels relative to under ocean floor
    /// (sets where a plate's Euler pole sits: a continent anchors its
    /// plate, so the plate turns more about it).
    pub keel_drag_ratio: f64,
    /// Push away from a spreading ridge on the young ocean floor beside it,
    /// as a speed in the same units as `slab_pull_cm_yr` (Earth: ridge push
    /// ~2–3·10¹² N/m against slab pull ~10¹³, so about an eighth).
    pub ridge_push_cm_yr: f64,
    /// Pull of a trench on the overriding plate (trench suction, roll-back),
    /// same units.
    pub trench_suction_cm_yr: f64,
    /// Speed lost by a plate whose whole edge is in continental collision
    /// (collisions stall, as India did against Asia).
    pub collision_drag_cm_yr: f64,
    /// Time for a plate's speed to adjust to its forces.
    pub plate_relaxation_myr: f64,
    /// Random drift of each plate's Euler pole.
    pub pole_wander_deg_per_myr: f64,
    /// Pull of Euler poles toward the spin axis, 0–1, on top of the poles
    /// the plate forces give. 0 = poles from the forces alone (Earth's are
    /// scattered). Kept as a knob for worlds that want east–west motion.
    pub pole_alignment: f64,
    /// When continental crust rifts, the gap gets stretched continental
    /// crust this fraction as thick, while that stays above
    /// `min_continental_thickness_m` (passive-margin stretching).
    pub rift_thinning: f64,
    pub min_continental_thickness_m: f64,
    /// Chance per Myr that a plate of `rift_min_area_fraction` splits; scales with size.
    pub rift_rate_per_myr: f64,
    /// Plates smaller than this fraction of the planet never rift.
    pub rift_min_area_fraction: f64,
    /// A plate whose leaves add up to less than this fraction of the
    /// planet joins the neighbour it shares the longest edge with (on the
    /// plate clock). Earth's smallest plates in a coarse model (Juan de
    /// Fuca, ~0.05 %) are about this size. 0 = off.
    pub min_plate_area_fraction: f64,
    /// A detached piece of a plate (not its largest) smaller than this
    /// fraction of the planet joins the neighbour it shares the longest
    /// edge with. Guards against plate soup until step 5c fuses plates
    /// properly. 0 = off.
    pub min_plate_fragment_fraction: f64,
    /// Neighbouring plates whose relative speed along their shared edge
    /// stays below this for `fuse_myr` fuse into one plate.
    pub fuse_speed_cm_yr: f64,
    pub fuse_myr: f64,
    /// Plates welded by a continental collision (at least `weld_share` of
    /// their shared edge is continent against continent) fuse once their
    /// relative speed stays below `weld_speed_cm_yr` for `weld_myr`.
    pub weld_share: f64,
    pub weld_speed_cm_yr: f64,
    pub weld_myr: f64,
    /// A plate whose ocean floor is used up (less than `consumed_ocean_share`
    /// of it oceanic) and that is no bigger than `terrane_max_fraction` of
    /// the planet is gone: its continental remnant accretes to the plate it
    /// converges on (complete subduction).
    pub consumed_ocean_share: f64,
    pub terrane_max_fraction: f64,
    /// Opening speed of a new rift (also the closing speed of ocean floor
    /// split off at an old margin).
    pub rift_speed_cm_yr: f64,
    /// Ocean floor older than this, next to its own plate's continent, may
    /// start to subduct there (Earth's oldest floor in place is ~180 Myr).
    pub subduction_start_age_myr: f64,
    /// Chance per Myr that a plate whose whole edge were such a margin
    /// splits there; scales with the margin's share of the edge. 0 = off.
    pub subduction_start_rate_per_myr: f64,
    /// At start, crust shallower than this (relative to sea level) is continental.
    pub continental_shelf_m: f64,
    /// Depth of new ocean floor at a spreading ridge (negative = below sea level).
    pub ridge_depth_m: f64,
    /// Ocean-floor subsidence: depth = ridge − c·√(age in Myr).
    pub subsidence_m_per_sqrt_myr: f64,
    pub max_ocean_depth_m: f64,
    // --- Isostasy: elevation is the buoyancy balance of each column ---
    pub continental_density_kg_m3: f64,
    pub oceanic_density_kg_m3: f64,
    pub mantle_density_kg_m3: f64,
    pub water_density_kg_m3: f64,
    /// Thickness of new oceanic crust.
    pub oceanic_thickness_m: f64,
    /// Crust thicker than this flows sideways instead of thickening further
    /// (sets plateau height, e.g. Tibet at ~70 km).
    pub max_crust_thickness_m: f64,
    /// Fraction of the excess over the maximum that flows to neighbors per
    /// Myr (lower-crustal flow).
    pub crustal_flow_per_myr: f64,
    /// Continental crust thicker than this loses its excess root by
    /// delamination (dense eclogite dripping into the mantle).
    pub delamination_thickness_m: f64,
    /// Fraction of the excess lost per Myr.
    pub delamination_rate_per_myr: f64,

    /// Crustal thickening rate (m/yr) per m/yr of convergence, by setting.
    pub collision_uplift: f64,
    pub andean_uplift: f64,
    pub island_arc_uplift: f64,
    /// Width of a mountain belt, km: convergence uplift is spread over it
    /// (port plan decision 7; 300 km gives the old 3 smoothing passes at
    /// ~110 km cells).
    pub orogen_width_km: f64,
    /// Kernel support of a particle when crust is gathered onto the crust
    /// grid, in node sizes.
    pub bin_radius: f64,
    /// Share of a full node's particle weight a plate needs to cover it.
    pub cover_min: f64,
    /// Crust hidden under another plate's crust this long, Myr, goes under
    /// (ocean floor) or is folded into the covering plate (continent,
    /// volume conserved). 0 = never.
    pub hidden_fold_myr: f64,
    /// In plate interiors, pairs of particles smaller than this many node
    /// areas, close together, merge into one (fewer, node-sized particles;
    /// crust volume conserved). 0 = never.
    pub merge_area: f64,
    /// How far the leaves' isostasy follows the continental share of each
    /// node (1) rather than its crust type alone (0).
    pub continental_share_mix: f64,
    /// Sub-grid relief in crustal thickness and surface load (a leaf's
    /// departure from its node) fades by `min(1, v·dt / D)` per tick, `v`
    /// the plate's speed there: the crust moves on under a planet-fixed
    /// leaf. D in km; 0 = never fades.
    pub detail_memory_km: f64,
    /// Cube level of the crust grid the plates run on (`crate::crust`;
    /// 6·4^L nodes). 0 = the world's start leaf level, fixed at creation.
    pub crust_level: u32,
    /// Nodes away from plate boundaries are gathered every this many ticks
    /// (staggered by node); nodes near a boundary every tick.
    pub gather_every: u32,
    /// A subducting slab is removed after riding this far, km.
    pub slab_reach_km: f64,
    /// ... or after this long, Myr.
    pub slab_time_myr: f64,
    /// Share of a removed slab's crust that rises as arc magma.
    pub arc_magma_fraction: f64,
    /// Crust added at a boundary in one go thickens the overriding plate
    /// e-folding over this time, Myr.
    pub accretion_myr: f64,
    /// Fraction of a consumed continent's crust added to the winner
    /// (1 = continental volume is conserved).
    pub collision_thickening: f64,
    /// Oceanic crust that rises above this (relative to sea level) becomes continental.
    pub arc_emergence_m: f64,
    /// Subduction erosion: where ocean floor dives under a continent, the
    /// overriding margin loses this much crustal thickness per unit of
    /// convergence (the forearc is scraped into the trench). Margin crust
    /// thinned below `min_continental_thickness_m` turns into ocean floor.
    /// The sink that balances arc growth, so the continental share can
    /// settle instead of growing forever. Removed volume per km of trench
    /// is `subduction_erosion × convergence × REFERENCE_NODE_KM`: the
    /// default 0.0065 gives ~36 km³/km/Myr at 5 cm/yr, Earth's mean
    /// (Clift & Vannucchi 2004: 31–40 km³/km/Myr at eroding margins).
    pub subduction_erosion: f64,

    // --- Mantle plumes (fixed in the mantle; plates slide over them) ---
    pub plume_initial_count: u32,
    /// New plumes per Myr.
    pub plume_rate_per_myr: f64,
    pub plume_lifetime_myr: f64,
    /// Height of the dynamic-topography swell over a plume.
    pub plume_swell_m: f64,
    pub plume_swell_radius_km: f64,
    /// Volcanic crust added at the hotspot, m/yr (Hawaii-like island chains).
    pub plume_volcanic_m_yr: f64,
    pub plume_volcanic_radius_km: f64,
    /// Plume head: a short flood-basalt burst (large igneous province).
    pub plume_head_myr: f64,
    pub plume_head_m_yr: f64,
    pub plume_head_radius_km: f64,
    /// Chance that a plume head under a large plate rifts it.
    pub plume_rift_chance: f64,
    /// Drift speed of plumes through the mantle.
    pub plume_drift_cm_yr: f64,
}

impl TectonicParams {
    fn crust_density(&self, continental: bool) -> f64 {
        if continental { self.continental_density_kg_m3 } else { self.oceanic_density_kg_m3 }
    }

    /// Mass per area above the compensation depth of the reference column
    /// (old, cold ocean floor at the elevation datum's sea level), up to a
    /// constant that cancels. It is pinned to the datum, not to the current
    /// sea level: adding water must drown coasts, not lift continents.
    fn reference_mass(&self) -> f64 {
        let h = self.max_ocean_depth_m;
        let t = self.oceanic_thickness_m;
        self.water_density_kg_m3 * (0.0 - h) + self.oceanic_density_kg_m3 * t + self.mantle_density_kg_m3 * (h - t)
    }

    /// [`Self::isostatic_elevation`] of a column `share` continental (the
    /// two kinds' heights mixed; exact for a share of 0 or 1).
    pub fn isostatic_elevation_mix(&self, thickness_m: f64, share: f64, sea: f64) -> f64 {
        if share >= 1.0 {
            self.isostatic_elevation(thickness_m, true, sea)
        } else if share <= 0.0 {
            self.isostatic_elevation(thickness_m, false, sea)
        } else {
            share * self.isostatic_elevation(thickness_m, true, sea) + (1.0 - share) * self.isostatic_elevation(thickness_m, false, sea)
        }
    }

    /// Surface elevation of a cold column of crust floating on the mantle
    /// (Airy isostasy, with seawater loading when it sits below sea level).
    pub fn isostatic_elevation(&self, thickness_m: f64, continental: bool, sea: f64) -> f64 {
        let (rc, rm, rw) = (self.crust_density(continental), self.mantle_density_kg_m3, self.water_density_kg_m3);
        let r = self.reference_mass();
        let land = thickness_m * (1.0 - rc / rm) + r / rm;
        if land >= sea {
            land
        } else {
            (thickness_m * (rm - rc) + r - rw * sea) / (rm - rw)
        }
    }

    /// Crust thickness that floats at elevation `h`.
    pub fn thickness_for(&self, h: f64, continental: bool, sea: f64) -> f64 {
        let (rc, rm, rw) = (self.crust_density(continental), self.mantle_density_kg_m3, self.water_density_kg_m3);
        let r = self.reference_mass();
        let t = if h >= sea {
            (h - r / rm) / (1.0 - rc / rm)
        } else {
            (h * (rm - rw) - r + rw * sea) / (rm - rc)
        };
        t.max(0.0)
    }
}

impl Default for TectonicParams {
    fn default() -> Self {
        TectonicParams {
            plate_count: 14,
            max_plates: 40,
            plate_irregularity: 1.5,
            plate_speed_min_cm_yr: 1.0,
            plate_speed_max_cm_yr: 10.0,
            slab_pull_cm_yr: 24.0,
            mantle_vigor: 1.0,
            mantle_heat_decay_gyr: 3.0,
            keel_drag_cm_yr: 3.0,
            keel_drag_ratio: 3.0,
            ridge_push_cm_yr: 3.0,
            trench_suction_cm_yr: 3.0,
            collision_drag_cm_yr: 20.0,
            plate_relaxation_myr: 20.0,
            pole_wander_deg_per_myr: 1.0,
            pole_alignment: 0.0,
            rift_thinning: 0.6,
            min_continental_thickness_m: 22_000.0,
            rift_rate_per_myr: 0.01,
            rift_min_area_fraction: 0.12,
            min_plate_area_fraction: 0.001,
            min_plate_fragment_fraction: 0.01,
            fuse_speed_cm_yr: 0.5,
            fuse_myr: 20.0,
            weld_share: 0.3,
            weld_speed_cm_yr: 1.5,
            weld_myr: 10.0,
            consumed_ocean_share: 0.1,
            terrane_max_fraction: 0.02,
            rift_speed_cm_yr: 3.0,
            subduction_start_age_myr: 180.0,
            subduction_start_rate_per_myr: 0.02,
            continental_shelf_m: -600.0,
            ridge_depth_m: -2600.0,
            subsidence_m_per_sqrt_myr: 350.0,
            max_ocean_depth_m: -6500.0,
            continental_density_kg_m3: 2_800.0,
            oceanic_density_kg_m3: 2_900.0,
            mantle_density_kg_m3: 3_300.0,
            water_density_kg_m3: 1_030.0,
            oceanic_thickness_m: 7_000.0,
            max_crust_thickness_m: 75_000.0,
            crustal_flow_per_myr: 5.0,
            delamination_thickness_m: 45_000.0,
            delamination_rate_per_myr: 0.05,
            collision_uplift: 0.25,
            andean_uplift: 0.25,
            island_arc_uplift: 0.12,
            orogen_width_km: 300.0,
            bin_radius: 1.5,
            cover_min: 0.5,
            continental_share_mix: 1.0,
            detail_memory_km: 100.0,
            crust_level: 0,
            gather_every: 4,
            hidden_fold_myr: 1.0,
            merge_area: 0.6,
            slab_reach_km: 150.0,
            slab_time_myr: 10.0,
            arc_magma_fraction: 0.1,
            accretion_myr: 1.0,
            collision_thickening: 1.0,
            arc_emergence_m: 500.0,
            subduction_erosion: 0.0065,
            plume_initial_count: 6,
            plume_rate_per_myr: 0.05,
            plume_lifetime_myr: 100.0,
            plume_swell_m: 800.0,
            plume_swell_radius_km: 800.0,
            plume_volcanic_m_yr: 1.0e-2,
            plume_volcanic_radius_km: 90.0,
            plume_head_myr: 2.0,
            plume_head_m_yr: 6.0e-3,
            plume_head_radius_km: 600.0,
            plume_rift_chance: 0.5,
            plume_drift_cm_yr: 1.0,
        }
    }
}

/// A mantle plume, fixed in the mantle frame.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Plume {
    pub pos: V3,
    pub age_myr: f64,
    pub lifetime_myr: f64,
    /// Strength multiplier.
    pub strength: f64,
    /// Axis the plume slowly drifts around (mantle flow).
    pub drift_axis: V3,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Plate {
    /// Angular velocity vector, rad/yr (axis = Euler pole).
    pub omega: V3,
    /// What the plate step wants `omega` to be by the next plate step; the
    /// ticks in between ease toward it by `omega_step` each (port plan §4.5:
    /// Δω as a tendency, so speeds change smoothly).
    pub omega_next: V3,
    pub omega_step: V3,
    /// Cumulative rotation from the plate's frame to now; a particle's
    /// world position is `rotation · rest`.
    pub rotation: [[f64; 3]; 3],
    /// Particles of this plate that went under at a trench, and that were
    /// consumed in a collision, since the last plate step (diagnostics).
    pub subducting: u32,
    pub colliding: u32,
}

impl Plate {
    /// A plate turning at `omega` with no change pending.
    pub fn new(omega: V3, rotation: [[f64; 3]; 3]) -> Self {
        Plate { omega, omega_next: omega, omega_step: [0.0; 3], rotation, subducting: 0, colliding: 0 }
    }

    /// Surface velocity at `x` (unit vector), m/yr.
    pub fn velocity(&self, x: V3, radius_m: f64) -> V3 {
        scale(cross(self.omega, x), radius_m)
    }
}

/// What happened at a cell in the last tectonic step.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u8)]
pub enum Boundary {
    Interior = 0,
    /// New ocean floor (spreading ridge or rift).
    Spreading = 1,
    /// Ocean floor under a continent (Andean arc).
    Subduction = 2,
    /// Continent against continent.
    Collision = 3,
    /// Ocean floor under ocean floor.
    IslandArc = 4,
}

/// Starting plates and crust for `Tectonics::from_fields`. `None` parts
/// are made the way `Tectonics::new` makes them.
#[derive(Clone, Debug, Default)]
pub struct PlateFields {
    /// Plate per cell, and each plate's angular velocity (rad/yr, axis =
    /// Euler pole). Ids index the velocity list.
    pub plates: Option<(Vec<u16>, Vec<V3>)>,
    /// Crust age per cell, Myr.
    pub age_myr: Option<Vec<f64>>,
    pub continental: Option<Vec<bool>>,
    /// Crustal thickness per cell, m.
    pub thickness_m: Option<Vec<f64>>,
}

/// Plates, their crust particles, and the crust per crust-grid node
/// gathered from them. The per-node arrays (`plate`, `continental`,
/// `age_myr`, `thickness_m`, `tectonic_m`, `boundary`, `convergence_m_yr`,
/// `dynamic_topo`) reach the rest of the sim per leaf as
/// [`crate::crust::Crust`]; the surface's changes of thickness and load come
/// back through the transfer, and the next tick scatters them onto the
/// particles.
#[derive(Clone, Serialize, Deserialize)]
pub struct Tectonics {
    pub plates: Vec<Plate>,
    pub plate: Vec<u16>,
    pub continental: Vec<bool>,
    /// Share of the shown crust that is continental, 0–1 (`continental` is
    /// share ≥ ½): a node on a passive margin holds both kinds. The leaves'
    /// isostasy mixes the two by it (0c row 9), so refined coasts aren't
    /// node-wide steps.
    pub continental_share: Vec<f64>,
    /// Crust age in Myr (meaningful for oceanic crust).
    pub age_myr: Vec<f64>,
    pub boundary: Vec<Boundary>,
    /// Convergence speed at the boundary, m/yr.
    pub convergence_m_yr: Vec<f64>,
    /// Number of rifting events so far.
    pub rifts: u32,
    /// Subduction started at old margins so far (plate splits).
    pub subduction_starts: u32,
    /// Time since the planet was made, Myr (for mantle heat decay).
    pub elapsed_myr: f64,
    /// Mantle vigor now (after decay).
    pub vigor: f64,
    /// Continental crust consumed in collisions (particles), lost to gaps
    /// (nodes that turned from continent to new ocean floor), gained by arc
    /// emergence (nodes) and lost to subduction erosion (nodes); cumulative,
    /// for diagnosing the crust balance.
    pub crust_lost_collision: u64,
    pub crust_lost_gap: u64,
    pub crust_gained_arc: u64,
    pub crust_lost_erosion: u64,
    /// Area of new ocean floor made, and of ocean floor subducted, over the
    /// last plate step (steradians). These drive volcanic outgassing and
    /// the deep water cycle.
    pub spread_area_sr: f64,
    pub subducted_area_sr: f64,
    /// The same, summed since the last plate step.
    spread_acc_sr: f64,
    subducted_acc_sr: f64,
    pub plumes: Vec<Plume>,
    /// Dynamic topography currently applied per cell, m.
    pub dynamic_topo: Vec<f64>,
    /// Per-tick dynamic-topography tendency eased over the plate cycle, m.
    #[serde(default)]
    dynamic_topo_step: Vec<f64>,
    /// Remaining ticks to ease `dynamic_topo` toward the latest plume swell.
    #[serde(default)]
    topo_ease_left: u32,
    /// Staggered per-plate force/drag accumulator across the plate cycle.
    #[serde(default)]
    dyn_accum: motion::DynamicsAccum,
    /// Crustal thickness per cell, m. Surface processes change it too.
    pub thickness_m: Vec<f64>,
    /// Crustal thickness from tectonic processes alone (spreading, rifting,
    /// convergence, plumes, delamination), m. Plate decisions read this,
    /// never `thickness_m`, so erosion, deposition, ice and life can't
    /// change where continents go: forecasts agree on the plates.
    pub tectonic_m: Vec<f64>,
    /// Fixed sea-level datum for plate decisions (sea level at creation), so
    /// ice ages and comets can't decide which arcs become continents.
    pub datum_m: f64,
    /// Random draws are keyed by (seed, plate step, purpose, plate): a pure
    /// function, so a draw never depends on how many came before, and the
    /// only random state to save is the seed and the step count.
    pub seed: u64,
    /// Plate steps (dynamics passes) so far.
    pub steps: u64,
    /// Base ticks so far.
    pub ticks: u64,
    /// The crust particles (port plan §4.2).
    pub particles: Particles,
    /// Particles inserted at gaps, and nodes shown through a thin cover
    /// of one plate (holes), so far (diagnostics).
    pub inserted: u64,
    pub holes_filled: u64,
    /// Particles folded after hiding under another plate, and small
    /// particles merged, so far (diagnostics).
    pub hidden_folded: u64,
    pub merged: u64,
    /// Plate pieces joined to a neighbour by the plate soup guard, so far.
    pub fragments_merged: u64,
    /// Plates fused with a neighbour (welded collisions, co-moving plates)
    /// and plates consumed (complete subduction), so far.
    pub plates_fused: u64,
    pub plates_welded: u64,
    pub plates_consumed: u64,
    /// For each pair of touching plates (lower id first), how long they
    /// have moved together (Myr), and whether that counts as welded.
    pub pair_calm_myr: Vec<((u16, u16), f64)>,
    /// Ticks left to ease `omega` toward `omega_next`, and the length of
    /// the last tick (years), set by the plate step and the tick.
    pub ease_left: u32,
    pub tick_yr: f64,
    /// This tick's particle births (`true`) and deaths at leaves, with the
    /// plate: the change list's `crust_insert` / `crust_remove`. Not saved.
    #[serde(skip)]
    pub crust_events: Vec<(bool, u32, u16)>,
    /// Leaf values as the last gather left them: what the world changed
    /// since is the difference, scattered onto the particles.
    gathered: Gathered,
    /// Which particles made each leaf, with their gather weights.
    weights: Weights,
    /// Crust waiting to thicken a leaf (consumed continents, arc magma), m.
    pending_m: Vec<f64>,
    /// Plume volcanism per leaf, m/yr, set on the plate clock.
    volcanic_m_yr: Vec<f64>,
    /// Uplift from convergence alone, after the belt spreading, m/yr (arc
    /// emergence reads it, not the plumes' part).
    tectonic_uplift: Vec<f64>,
    /// What the last gather saw at each node (where to look next).
    cache: NodeCache,
    /// Each particle's leaf by its frame position (the gather's bins),
    /// rebuilt after a load.
    #[serde(skip)]
    rest_leaf: Vec<u32>,
    /// Neighbourhoods of the crust grid, rebuilt after a load.
    #[serde(skip)]
    hood: Hood,
    /// The gather's per-node buffer, kept between ticks.
    #[serde(skip)]
    scratch_nodes: Vec<particles::Node>,
    /// The scatter's per-chunk buffers, kept between ticks.
    #[serde(skip)]
    scratch_shares: Vec<particles::ShareChunk>,
    /// Seconds spent in each part of `tick` so far: thickening, scatter,
    /// slabs, motion, gather, uplift, then the gather's parts: compaction,
    /// binning, nodes, verdicts, apply (diagnostics, not saved).
    #[serde(skip)]
    pub tick_seconds: [f64; 11],
    /// Nodes gathered, summed over ticks (diagnostics, not saved).
    #[serde(skip)]
    pub gathered_nodes: u64,
    /// Per-tick rock-column volume deltas (sr·m) for `World::rock_budget` (not saved).
    #[serde(skip)]
    pub col_removed_slab_sr_m: f64,
    #[serde(skip)]
    pub col_collision_stacked_sr_m: f64,
    #[serde(skip)]
    pub col_subduction_erosion_sr_m: f64,
    #[serde(skip)]
    pub col_merge_delta_sr_m: f64,
}

/// Purposes of keyed random draws.
pub(super) mod purpose {
    pub const WANDER: u64 = 1;
    pub const RIFT: u64 = 2;
    pub const RIFT_AXIS: u64 = 3;
    pub const PLUME: u64 = 4;
    pub const SUBDUCTION_START: u64 = 5;
}

impl Tectonics {
    /// Rotate a direction from the world's current frame into `plate`'s rest frame.
    #[inline]
    pub fn to_rest(&self, plate: usize, p: V3) -> V3 {
        mat3_apply_t(&self.plates[plate].rotation, p)
    }

    /// Rotate a direction from `plate`'s rest frame into the world's current frame.
    #[inline]
    pub fn to_now(&self, plate: usize, p: V3) -> V3 {
        mat3_apply(&self.plates[plate].rotation, p)
    }

    /// Ocean-floor elevation for crust of the given age.
    pub fn ocean_floor(p: &TectonicParams, sea: f64, age_myr: f64) -> f64 {
        sea + (p.ridge_depth_m - p.subsidence_m_per_sqrt_myr * age_myr.max(0.0).sqrt()).max(p.max_ocean_depth_m)
    }

    /// A random stream for one decision: a pure function of the seed, the
    /// step, the purpose and `key` (usually the plate).
    pub(super) fn keyed(&self, purpose: u64, key: u64) -> Rng {
        let mut a = Rng::new(self.seed ^ 0x7ec7_0000_0000 ^ purpose.wrapping_mul(0xd1b5_4a32_d192_ed03));
        let mut b = Rng::new(a.next_u64() ^ self.steps.wrapping_mul(0x9e37_79b9_7f4a_7c15));
        Rng::new(b.next_u64() ^ key.wrapping_mul(0xc2b2_ae3d_27d4_eb4f))
    }

    /// Plates that currently own at least one cell.
    pub fn active_plates(&self) -> usize {
        let mut seen = vec![false; self.plates.len()];
        for &k in &self.plate {
            seen[k as usize] = true;
        }
        seen.iter().filter(|&&s| s).count()
    }

    /// Fraction of the surface covered by continental crust.
    pub fn continental_fraction(&self, space: &Space) -> f64 {
        let total: f64 = space.areas().iter().sum();
        (0..space.len()).filter(|&i| self.continental[i]).map(|i| space.area(i)).sum::<f64>() / total
    }

    /// The particles' share of the sphere that is at the surface, over 4π
    /// (1 when gaps and trenches balance exactly; port plan §4.6).
    pub fn surface_area_ratio(&self) -> f64 {
        let p = &self.particles;
        let sum: f64 = (0..p.len()).filter(|&i| p.state(i) == sim_space::particles::State::Surface).map(|i| p.areas()[i]).sum();
        sum / (4.0 * std::f64::consts::PI)
    }

    /// Advance the plates one base tick of `dt_yr` (see the module docs).
    /// `elevation` and `surface_load` follow the crust; `uplift` (m/yr) is
    /// rewritten from the boundaries and the plumes.
    #[allow(clippy::too_many_arguments)]
    pub fn tick(
        &mut self,
        space: &Space,
        p: &TectonicParams,
        sea: f64,
        radius_m: f64,
        dt_yr: f64,
        elevation: &mut [f64],
        surface_load: &mut [f64],
        uplift: &mut [f64],
    ) {
        self.ensure_hood(space, radius_m);
        self.ticks += 1;
        self.tick_yr = dt_yr;
        self.crust_events.clear();
        self.col_removed_slab_sr_m = 0.0;
        self.col_collision_stacked_sr_m = 0.0;
        self.col_subduction_erosion_sr_m = 0.0;
        self.col_merge_delta_sr_m = 0.0;
        // Tectonic thickness gains the uplift since the last tick (the same
        // rule as `World::step_crust_airy`, without surface loads).
        let mut clock = std::time::Instant::now();
        let mut lap = |t: &mut Self, k: usize| {
            let now = std::time::Instant::now();
            t.tick_seconds[k] += (now - clock).as_secs_f64();
            clock = now;
        };
        self.apply_uplift_and_delamination(space, p, dt_yr, uplift);
        lap(self, 0);
        let active = self.active_nodes(space, p);
        self.gathered_nodes += active.len() as u64;
        self.scatter(space, surface_load, &active);
        lap(self, 1);
        self.ride_slabs(space, p, radius_m, dt_yr);
        lap(self, 2);
        self.advance(dt_yr);
        lap(self, 3);
        self.gather(space, p, sea, radius_m, dt_yr, elevation, surface_load, &active);
        lap(self, 4);
        if self.topo_ease_left > 0 && self.dynamic_topo_step.len() == space.len() {
            for ((e, dt), &d) in elevation.iter_mut().zip(self.dynamic_topo.iter_mut()).zip(&self.dynamic_topo_step) {
                *dt += d;
                *e += d;
            }
            self.topo_ease_left -= 1;
        }
        self.boundary_uplift(space, p, dt_yr, uplift);
        self.emergence(p);
        lap(self, 5);
    }

    /// Staggered plate dynamics over `cadence` ticks (0d plan §3.4):
    /// accumulates force/drag sums on `1/cadence` of crust nodes each tick,
    /// runs `merge_fragments` and `lifecycle` on separate ticks, and finishes
    /// Euler-pole updates, rifts, and plume tendencies on the final tick
    /// (`slot == cadence - 1`). Returns `true` on the final tick of the cycle.
    #[allow(clippy::too_many_arguments)]
    pub fn dynamics_stagger_tick(
        &mut self,
        space: &Space,
        p: &TectonicParams,
        radius_m: f64,
        dt_yr: f64,
        slot: u32,
        cadence: u32,
        elevation: &mut [f64],
    ) -> bool {
        if cadence <= 1 {
            self.dynamics_pass(space, p, radius_m, dt_yr, elevation);
            return true;
        }
        let n = space.len();
        let cad = cadence as usize;
        let s = (slot as usize) % cad;
        if s == 0 {
            self.dyn_accum.reset(self.plates.len());
        } else if self.dyn_accum.plates_len() != self.plates.len() {
            // Re-sync if plate count changed mid-cycle (e.g. from merge/lifecycle).
            self.dyn_accum.ensure_plates(self.plates.len());
        }
        let start = (s * n) / cad;
        let end = ((s + 1) * n) / cad;
        self.accumulate_dynamics(space, p, radius_m, start..end);

        let merge_slot = cad / 2;
        let life_slot = cad.saturating_sub(2);
        if cad >= 3 && s == merge_slot {
            self.merge_fragments(space, p);
        }
        if cad >= 3 && s == life_slot {
            let tdt_myr = (dt_yr * cadence as f64) / 1e6;
            self.lifecycle(space, p, radius_m, tdt_myr);
        }

        if s + 1 < cad {
            return false;
        }

        // Final tick of the cycle: solve Euler poles, rifts, subduction starts,
        // and plumes (dynamic topography is eased smoothly over `cadence` ticks).
        let tdt = dt_yr * cadence as f64;
        let dt_myr = tdt / 1e6;
        self.steps += 1;
        self.elapsed_myr += dt_myr;
        self.vigor = p.mantle_vigor
            * if p.mantle_heat_decay_gyr > 0.0 { (-self.elapsed_myr / (p.mantle_heat_decay_gyr * 1000.0)).exp_d() } else { 1.0 };
        for pl in &mut self.plates {
            pl.subducting = 0;
            pl.colliding = 0;
        }
        self.finish_dynamics(space, p, radius_m, dt_myr);
        if cad < 3 {
            self.merge_fragments(space, p);
            self.lifecycle(space, p, radius_m, dt_myr);
        }
        self.plumes_step_eased(space, p, radius_m, dt_myr, cadence, elevation);
        let ticks = cadence as f64;
        for pl in &mut self.plates {
            pl.omega_step = scale(crate::geom::sub(pl.omega_next, pl.omega), 1.0 / ticks);
        }
        self.ease_left = cadence;
        self.spread_area_sr = std::mem::take(&mut self.spread_acc_sr);
        self.subducted_area_sr = std::mem::take(&mut self.subducted_acc_sr);
        true
    }

    /// The plate step, on the plate clock (`schedule.toml` row `tectonics`): plate forces, pole
    /// wander, rifting and plumes over the `dt_yr` since the last one.
    /// Afterwards `spread_area_sr` and `subducted_area_sr` hold the interval's
    /// totals.
    pub fn dynamics_pass(&mut self, space: &Space, p: &TectonicParams, radius_m: f64, dt_yr: f64, elevation: &mut [f64]) {
        let dt_myr = dt_yr / 1e6;
        self.steps += 1;
        self.elapsed_myr += dt_myr;
        self.vigor = p.mantle_vigor
            * if p.mantle_heat_decay_gyr > 0.0 { (-self.elapsed_myr / (p.mantle_heat_decay_gyr * 1000.0)).exp_d() } else { 1.0 };
        for pl in &mut self.plates {
            pl.subducting = 0;
            pl.colliding = 0;
        }
        self.dynamics(space, p, radius_m, dt_myr);
        self.merge_fragments(space, p);
        self.lifecycle(space, p, radius_m, dt_myr);
        self.plumes_step(space, p, radius_m, dt_myr, elevation);
        // Ease every plate toward its new motion over the ticks to the next
        // plate step.
        let ticks = if self.tick_yr > 0.0 { (dt_yr / self.tick_yr).round().max(1.0) } else { 1.0 };
        for pl in &mut self.plates {
            pl.omega_step = scale(crate::geom::sub(pl.omega_next, pl.omega), 1.0 / ticks);
        }
        self.ease_left = ticks as u32;
        self.spread_area_sr = std::mem::take(&mut self.spread_acc_sr);
        self.subducted_area_sr = std::mem::take(&mut self.subducted_acc_sr);
    }
}
