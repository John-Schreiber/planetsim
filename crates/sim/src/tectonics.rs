//! Plate tectonics on the fixed mesh.
//!
//! Each plate keeps its crust in its own rest frame (a map from rest-frame
//! cell to crust), plus the exact cumulative rotation from rest to now.
//! Every tectonic step:
//!
//! 1. The current state of each cell is written back into its plate's rest
//!    frame, so erosion and sediment travel with the plate.
//! 2. Plate motions evolve. Slab pull speeds up plates whose edges subduct,
//!    continental keels slow plates down, and poles wander. Large plates can
//!    rift in two.
//! 3. Rotations advance, and each cell asks every plate "what of yours is
//!    here now?" Because rotations are cumulative and exact, sampling error
//!    stays under half a cell and never builds up. Slow plates move, and
//!    nothing sticks or streaks.
//! 4. Boundaries resolve:
//!    - **No plate claims the cell:** new ocean floor at ridge depth (spreading).
//!    - **Several plates claim it:** the most buoyant wins. Continental beats
//!      oceanic, and young ocean floor beats old. The loser subducts and is
//!      removed. If it was continental, it thickens the winner. Convergence
//!      drives uplift: collision orogens, Andean arcs, island arcs.
//!
//! Ocean floor deepens with age (half-space cooling, depth ∝ √age). Arc crust
//! that rises near sea level becomes continental, which is how continents grow.

use crate::dmath::DetMath;
use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap};
use std::hash::{BuildHasherDefault, Hasher};

use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::mesh::{MAT3_IDENTITY, Mat3, Mesh, V3, add, cross, dot, length, mat3_apply, mat3_apply_t, mat3_mul, mat3_transpose, normalize, scale, sub};
use crate::rng::Rng;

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
    /// Speed lost by a plate whose whole edge is in continental collision
    /// (collisions stall, as India did against Asia).
    pub collision_drag_cm_yr: f64,
    /// Time for a plate's speed to adjust to its forces.
    pub plate_relaxation_myr: f64,
    /// Random drift of each plate's Euler pole.
    pub pole_wander_deg_per_myr: f64,
    /// Pull of Euler poles toward the spin axis, 0–1. Aligned poles make
    /// plates move east–west, so convergent ranges run north–south.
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
    /// Opening speed of a new rift.
    pub rift_speed_cm_yr: f64,
    /// Years between plate moves.
    pub step_yr: f64,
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
    /// Neighbor-averaging passes that spread uplift into a mountain belt.
    pub orogen_width_passes: u32,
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
    /// settle instead of growing forever.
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
            collision_drag_cm_yr: 20.0,
            plate_relaxation_myr: 20.0,
            pole_wander_deg_per_myr: 1.0,
            pole_alignment: 0.6,
            rift_thinning: 0.6,
            min_continental_thickness_m: 22_000.0,
            rift_rate_per_myr: 0.01,
            rift_min_area_fraction: 0.12,
            rift_speed_cm_yr: 3.0,
            step_yr: 1.0e6,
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
            orogen_width_passes: 3,
            collision_thickening: 1.0,
            arc_emergence_m: 500.0,
            subduction_erosion: 0.15,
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

/// Fast hasher for u32 keys (FxHash).
#[derive(Default, Clone, Copy)]
pub struct Fx(u64);
impl Hasher for Fx {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.write_u64(b as u64);
        }
    }
    fn write_u32(&mut self, i: u32) {
        self.write_u64(i as u64);
    }
    fn write_u64(&mut self, i: u64) {
        self.0 = (self.0.rotate_left(5) ^ i).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}
pub type FxMap<V> = HashMap<u32, V, BuildHasherDefault<Fx>>;

/// A column of crust and what rides on it.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Crust {
    pub elevation: f64,
    /// A per-cell quantity that rides with the crust: the world uses it for
    /// the surface-process load (net erosion and deposition thickness), which
    /// is compensated flexurally rather than locally.
    pub carried: f64,
    pub continental: bool,
    pub age_myr: f64,
    /// Dynamic topography already applied to this column, m.
    pub dynamic_m: f64,
    pub thickness_m: f64,
    /// Thickness from tectonic processes only (see `Tectonics::tectonic_m`).
    pub tectonic_m: f64,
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
    /// Cumulative rotation from the rest frame to now.
    pub rotation: [[f64; 3]; 3],
    /// Crust by rest-frame cell. Not saved: `Tectonics::step` rebuilds it
    /// from the per-cell arrays before using it.
    #[serde(skip)]
    pub rest: FxMap<Crust>,
    /// Cells where this plate subducted last step (slab pull).
    pub subducting: u32,
    /// Cells where this plate was in continental collision last step.
    pub colliding: u32,
}

impl Plate {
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

#[derive(Clone, Serialize, Deserialize)]
pub struct Tectonics {
    pub plates: Vec<Plate>,
    pub plate: Vec<u16>,
    pub continental: Vec<bool>,
    /// Crust age in Myr (meaningful for oceanic crust).
    pub age_myr: Vec<f64>,
    pub boundary: Vec<Boundary>,
    /// Convergence speed at the boundary, m/yr.
    pub convergence_m_yr: Vec<f64>,
    /// Number of rifting events so far.
    pub rifts: u32,
    /// Time since the planet was made, Myr (for mantle heat decay).
    pub elapsed_myr: f64,
    /// Mantle vigor now (after decay).
    pub vigor: f64,
    /// Continental cells consumed in collisions, lost to gaps, and gained by
    /// arc emergence (cumulative; for diagnosing crust balance).
    pub crust_lost_collision: u64,
    pub crust_lost_gap: u64,
    pub crust_gained_arc: u64,
    /// Continental cells lost to subduction erosion (cumulative).
    pub crust_lost_erosion: u64,
    /// Area of new ocean floor made, and of ocean floor subducted, in the
    /// last plate step (steradians). These drive volcanic outgassing and the
    /// deep water cycle.
    pub spread_area_sr: f64,
    pub subducted_area_sr: f64,
    pub plumes: Vec<Plume>,
    /// Dynamic topography currently applied per cell, m.
    pub dynamic_topo: Vec<f64>,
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
    rest_index: Vec<u32>,
    /// Random draws are keyed by (seed, step, purpose, plate): a pure
    /// function, so a draw never depends on how many came before, and the
    /// only random state to save is the seed and the step count.
    pub seed: u64,
    pub steps: u64,
}

/// Purposes of keyed random draws.
mod purpose {
    pub const WANDER: u64 = 1;
    pub const RIFT: u64 = 2;
    pub const RIFT_AXIS: u64 = 3;
    pub const PLUME: u64 = 4;
}

#[derive(Clone, Copy)]
struct Grow {
    cost: f64,
    cell: u32,
    plate: u16,
}
impl PartialEq for Grow {
    fn eq(&self, o: &Self) -> bool {
        self.cmp(o) == Ordering::Equal
    }
}
impl Eq for Grow {}
impl PartialOrd for Grow {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Grow {
    fn cmp(&self, o: &Self) -> Ordering {
        o.cost.total_cmp(&self.cost).then_with(|| o.cell.cmp(&self.cell))
    }
}

/// Rotation matrix about unit axis `k` by `theta` (Rodrigues).
fn rotation(k: V3, theta: f64) -> Mat3 {
    let (s, c) = theta.sin_cos_d();
    let t = 1.0 - c;
    let [x, y, z] = k;
    [
        [c + x * x * t, x * y * t - z * s, x * z * t + y * s],
        [y * x * t + z * s, c + y * y * t, y * z * t - x * s],
        [z * x * t - y * s, z * y * t + x * s, c + z * z * t],
    ]
}

/// Pull a pole toward the nearer end of the spin axis by `alignment` (0–1).
fn align_pole(pole: V3, alignment: f64) -> V3 {
    let a = alignment.clamp(0.0, 1.0);
    let axis = if pole[2] >= 0.0 { [0.0, 0.0, 1.0] } else { [0.0, 0.0, -1.0] };
    let v = add(scale(pole, 1.0 - a), scale(axis, a));
    if length(v) < 1e-9 { axis } else { normalize(v) }
}

/// More buoyant crust wins: continental first, then younger.
fn more_buoyant(a: &Crust, b: &Crust) -> bool {
    (a.continental, -a.age_myr).partial_cmp(&(b.continental, -b.age_myr)) == Some(Ordering::Greater)
}

#[derive(Clone, Copy)]
struct Pick {
    plate: u16,
    rest: u32,
    crust: Option<Crust>,
    kind: Boundary,
    conv: f64,
    loser: Option<(u16, u32, Crust)>,
}

impl Tectonics {
    pub fn new(mesh: &Mesh, elevation: &[f64], sea: f64, p: &TectonicParams, radius_m: f64, seed: u64) -> Self {
        Self::from_fields(mesh, elevation, sea, p, radius_m, seed, PlateFields::default())
    }

    /// Plates and crust from given fields (scenarios). Whatever `fields`
    /// leaves out is made as `new` makes it: plates grown from random seeds
    /// with random Euler poles, continents where elevation clears the shelf,
    /// ocean-floor age from depth, thickness that floats each column where it
    /// is. `tectonic_m` starts equal to thickness (no surface loads yet),
    /// `datum_m` at `sea`, and the step counter at zero.
    pub fn from_fields(
        mesh: &Mesh,
        elevation: &[f64],
        sea: f64,
        p: &TectonicParams,
        radius_m: f64,
        seed: u64,
        fields: PlateFields,
    ) -> Self {
        let n = mesh.len();
        let mut rng = Rng::new(seed ^ 0x7ec7_0000_0000);
        let PlateFields { plates: given, age_myr, continental, thickness_m } = fields;
        let (plate, omega) = match given {
            Some((plate, omega)) => {
                assert_eq!(plate.len(), n, "plate ids for {} cells, mesh has {n}", plate.len());
                assert!(
                    plate.iter().all(|&k| (k as usize) < omega.len()),
                    "plate ids must index the {} Euler vectors",
                    omega.len()
                );
                (plate, omega)
            }
            None => Self::random_plates(mesh, p, radius_m, &mut rng),
        };
        for (what, len) in [
            ("continental", continental.as_ref().map(Vec::len)),
            ("crust age", age_myr.as_ref().map(Vec::len)),
            ("thickness", thickness_m.as_ref().map(Vec::len)),
        ] {
            if let Some(len) = len {
                assert_eq!(len, n, "{what} for {len} cells, mesh has {n}");
            }
        }

        let continental: Vec<bool> =
            continental.unwrap_or_else(|| elevation.iter().map(|&h| h > sea + p.continental_shelf_m).collect());
        let age_myr: Vec<f64> = age_myr.unwrap_or_else(|| {
            elevation
                .iter()
                .zip(&continental)
                .map(|(&h, &c)| {
                    if c {
                        0.0
                    } else {
                        (((sea + p.ridge_depth_m) - h).max(0.0) / p.subsidence_m_per_sqrt_myr.max(1e-9)).powi(2)
                    }
                })
                .collect()
        });

        // Continents get the thickness that floats them where they are; ocean
        // floor gets standard oceanic crust (its depth is thermal, from age).
        let thickness_m: Vec<f64> = thickness_m.unwrap_or_else(|| {
            elevation
                .iter()
                .zip(&continental)
                .map(|(&h, &c)| if c { p.thickness_for(h, true, sea) } else { p.oceanic_thickness_m })
                .collect()
        });

        let mut plates: Vec<Plate> = omega
            .into_iter()
            .map(|omega| Plate { omega, rotation: MAT3_IDENTITY, rest: FxMap::default(), subducting: 0, colliding: 0 })
            .collect();
        for i in 0..n {
            let crust = Crust {
                elevation: elevation[i],
                carried: 0.0,
                continental: continental[i],
                age_myr: age_myr[i],
                dynamic_m: 0.0,
                thickness_m: thickness_m[i],
                tectonic_m: thickness_m[i],
            };
            plates[plate[i] as usize].rest.insert(i as u32, crust);
        }

        let mut t = Tectonics {
            plates,
            plate,
            continental,
            age_myr,
            boundary: vec![Boundary::Interior; n],
            convergence_m_yr: vec![0.0; n],
            rifts: 0,
            elapsed_myr: 0.0,
            vigor: p.mantle_vigor,
            crust_lost_collision: 0,
            crust_lost_gap: 0,
            crust_gained_arc: 0,
            crust_lost_erosion: 0,
            spread_area_sr: 0.0,
            subducted_area_sr: 0.0,
            plumes: Vec::new(),
            dynamic_topo: vec![0.0; n],
            tectonic_m: thickness_m.clone(),
            thickness_m,
            datum_m: sea,
            rest_index: (0..n as u32).collect(),
            seed,
            steps: 0,
        };
        for _ in 0..p.plume_initial_count {
            let pos = rng.unit_vector();
            let lifetime = p.plume_lifetime_myr * rng.range(0.5, 1.5);
            // Plumes present at the start are already past their head phase.
            let age = rng.range(p.plume_head_myr.min(lifetime), lifetime);
            let strength = rng.range(0.5, 1.5);
            let drift_axis = normalize(cross(pos, rng.unit_vector()));
            t.plumes.push(Plume { pos, age_myr: age, lifetime_myr: lifetime, strength, drift_axis });
        }
        t
    }

    /// Plates grown from random seeds (jittered costs give ragged outlines),
    /// each with a random Euler pole and speed.
    fn random_plates(mesh: &Mesh, p: &TectonicParams, radius_m: f64, rng: &mut Rng) -> (Vec<u16>, Vec<V3>) {
        let n = mesh.len();
        let count = (p.plate_count.max(1) as usize).min(n).min(u16::MAX as usize);
        let jitter: Vec<f64> = (0..n).map(|_| rng.f64()).collect();
        let mut plate = vec![u16::MAX; n];
        let mut heap = BinaryHeap::new();
        for k in 0..count {
            heap.push(Grow { cost: 0.0, cell: rng.below(n) as u32, plate: k as u16 });
        }
        while let Some(Grow { cost, cell, plate: k }) = heap.pop() {
            let c = cell as usize;
            if plate[c] != u16::MAX {
                continue;
            }
            plate[c] = k;
            for (&j, &a) in mesh.neighbors(c).iter().zip(mesh.neighbor_angles(c)) {
                if plate[j as usize] == u16::MAX {
                    let step = a * (1.0 + p.plate_irregularity * jitter[j as usize]);
                    heap.push(Grow { cost: cost + step, cell: j, plate: k });
                }
            }
        }
        let omega = (0..count)
            .map(|_| {
                let speed = rng.range(p.plate_speed_min_cm_yr, p.plate_speed_max_cm_yr) / 100.0 / radius_m;
                scale(align_pole(rng.unit_vector(), p.pole_alignment), speed)
            })
            .collect();
        (plate, omega)
    }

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
    fn keyed(&self, purpose: u64, key: u64) -> Rng {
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

    /// Move the plates by `dt_yr` and resolve their boundaries. `elevation`
    /// and `carried` move with the crust. `uplift` (m/yr) is rewritten from
    /// convergence.
    #[allow(clippy::too_many_arguments)]
    pub fn step(
        &mut self,
        mesh: &Mesh,
        p: &TectonicParams,
        sea: f64,
        radius_m: f64,
        dt_yr: f64,
        elevation: &mut Vec<f64>,
        carried: &mut Vec<f64>,
        uplift: &mut Vec<f64>,
        scratch: &mut Vec<f64>,
    ) {
        let n = mesh.len();
        let dt_myr = dt_yr / 1e6;
        self.steps += 1;

        // 0. Tectonic thickness gains the uplift the world applied since the
        // last step (the same rule as `World::step`, without surface loads).
        if uplift.len() == n {
            let lose = 1.0 - (-p.delamination_rate_per_myr * dt_myr).exp_d();
            for i in 0..n {
                let t = &mut self.tectonic_m[i];
                let room = (1.0 - *t / p.max_crust_thickness_m).clamp(0.0, 1.0);
                *t += uplift[i] * room * dt_yr;
                if self.continental[i] && *t > p.delamination_thickness_m {
                    *t -= (*t - p.delamination_thickness_m) * lose;
                }
            }
            self.tectonic_flow(mesh, p, dt_yr);
        }

        // 1. Rebuild each plate's rest frame from its current cells, so
        // erosion and sediment travel with the plate and no stale crust survives.
        for pl in &mut self.plates {
            pl.rest.clear();
        }
        for i in 0..n {
            let crust = Crust {
                elevation: elevation[i],
                carried: carried[i],
                continental: self.continental[i],
                age_myr: self.age_myr[i],
                dynamic_m: self.dynamic_topo[i],
                thickness_m: self.thickness_m[i],
                tectonic_m: self.tectonic_m[i],
            };
            self.plates[self.plate[i] as usize].rest.insert(self.rest_index[i], crust);
        }

        // 2. Forces, wander, rifting. 3. Advance rotations.
        self.elapsed_myr += dt_myr;
        self.vigor = p.mantle_vigor
            * if p.mantle_heat_decay_gyr > 0.0 { (-self.elapsed_myr / (p.mantle_heat_decay_gyr * 1000.0)).exp_d() } else { 1.0 };
        self.dynamics(mesh, p, radius_m, dt_myr);

        // Bounding cap of each plate (centre, cos of angular radius), so each
        // cell only asks the few plates that could cover it.
        let np = self.plates.len();
        let mut centre = vec![[0.0; 3]; np];
        for i in 0..n {
            let k = self.plate[i] as usize;
            centre[k] = add(centre[k], mesh.pos[i]);
        }
        let centre: Vec<V3> = centre.into_iter().map(|c| if length(c) > 0.0 { normalize(c) } else { [0.0, 0.0, 1.0] }).collect();
        let mut cap_angle = vec![0.0f64; np];
        for i in 0..n {
            let k = self.plate[i] as usize;
            cap_angle[k] = cap_angle[k].max(dot(mesh.pos[i], centre[k]).clamp(-1.0, 1.0).acos_d());
        }
        let margin = 3.0 * mesh.mean_spacing();

        let mut caps = Vec::with_capacity(np);
        for (k, pl) in self.plates.iter_mut().enumerate() {
            let w = length(pl.omega);
            let mut c = centre[k];
            if w > 0.0 {
                let step = rotation(scale(pl.omega, 1.0 / w), w * dt_yr);
                pl.rotation = mat3_mul(&step, &pl.rotation);
                c = mat3_apply(&step, c);
            }
            caps.push((c, (cap_angle[k] + margin).min(std::f64::consts::PI).cos_d()));
        }

        // 4. What lands where, and who wins.
        let inverse: Vec<Mat3> = self.plates.iter().map(|pl| mat3_transpose(&pl.rotation)).collect();
        let (plates, old_plate) = (&self.plates, &self.plate);
        // Nearest-cell resampling is not one-to-one, so a plate's rest frame
        // has scattered holes. Fill a hole from its neighbors only when most of
        // them are present (plate interior), so plate edges don't creep.
        let lookup = |k: usize, r: u32| -> Option<Crust> {
            let rest = &plates[k].rest;
            if let Some(&c) = rest.get(&r) {
                return Some(c);
            }
            let nb = mesh.neighbors(r as usize);
            let mut found = None;
            let mut present = 0;
            for &j in nb {
                if let Some(&c) = rest.get(&j) {
                    present += 1;
                    found.get_or_insert(c);
                }
            }
            if present * 3 >= nb.len() * 2 { found } else { None }
        };
        let picks: Vec<Pick> = (0..n)
            .into_par_iter()
            .map(|i| {
                let x = mesh.pos[i];
                let mut winner: Option<(usize, u32, Crust)> = None;
                let mut runner: Option<(usize, u32, Crust)> = None;
                for (k, inv) in inverse.iter().enumerate() {
                    if plates[k].rest.is_empty() || dot(x, caps[k].0) < caps[k].1 {
                        continue;
                    }
                    let r = mesh.nearest_fast(mat3_apply(inv, x));
                    let Some(c) = lookup(k, r) else { continue };
                    let cand = (k, r, c);
                    match winner {
                        None => winner = Some(cand),
                        Some(w) if more_buoyant(&c, &w.2) => {
                            runner = winner;
                            winner = Some(cand);
                        }
                        Some(_) => {
                            if runner.is_none_or(|r| more_buoyant(&c, &r.2)) {
                                runner = Some(cand);
                            }
                        }
                    }
                }
                match (winner, runner) {
                    (None, _) => {
                        let k = old_plate[i];
                        let r = mesh.nearest_fast(mat3_apply(&inverse[k as usize], x));
                        Pick { plate: k, rest: r, crust: None, kind: Boundary::Spreading, conv: 0.0, loser: None }
                    }
                    (Some((k, r, c)), None) => {
                        Pick { plate: k as u16, rest: r, crust: Some(c), kind: Boundary::Interior, conv: 0.0, loser: None }
                    }
                    (Some((k, r, c)), Some((kl, rl, cl))) => {
                        let dv = sub(plates[k].velocity(x, radius_m), plates[kl].velocity(x, radius_m));
                        let kind = match (c.continental, cl.continental) {
                            (true, true) => Boundary::Collision,
                            (true, false) => Boundary::Subduction,
                            _ => Boundary::IslandArc,
                        };
                        Pick { plate: k as u16, rest: r, crust: Some(c), kind, conv: length(dv), loser: Some((kl as u16, rl, cl)) }
                    }
                }
            })
            .collect();

        // 5. Apply: move crust, make new ocean floor, consume losers.
        let new_ocean = Crust {
            elevation: Self::ocean_floor(p, sea, 0.0),
            carried: 0.0,
            continental: false,
            age_myr: 0.0,
            dynamic_m: 0.0,
            thickness_m: p.oceanic_thickness_m,
            tectonic_m: p.oceanic_thickness_m,
        };
        self.spread_area_sr = 0.0;
        self.subducted_area_sr = 0.0;
        for pl in &mut self.plates {
            pl.subducting = 0;
            pl.colliding = 0;
        }
        uplift.clear();
        uplift.resize(n, 0.0);
        for (i, pk) in picks.iter().enumerate() {
            let c = match pk.crust {
                Some(c) => Crust { age_myr: c.age_myr + dt_myr, ..c },
                None => {
                    // Whether the gap stays continent is a plate decision:
                    // tectonic thickness only.
                    let stretched = self.thickness_m[i] * p.rift_thinning;
                    let stretched_tectonic = self.tectonic_m[i] * p.rift_thinning;
                    if self.continental[i] && stretched_tectonic >= p.min_continental_thickness_m {
                        // Continental rift: the gap is stretched, thinned
                        // continent (passive margin), not yet ocean floor.
                        Crust {
                            elevation: p.isostatic_elevation(stretched, true, sea),
                            carried: 0.0,
                            continental: true,
                            age_myr: 0.0,
                            dynamic_m: 0.0,
                            thickness_m: stretched,
                            tectonic_m: stretched_tectonic,
                        }
                    } else {
                        if self.continental[i] {
                            self.crust_lost_gap += 1;
                        }
                        self.spread_area_sr += mesh.area[i];
                        new_ocean
                    }
                }
            };
            elevation[i] = c.elevation;
            carried[i] = c.carried;
            self.continental[i] = c.continental;
            self.age_myr[i] = c.age_myr;
            self.dynamic_topo[i] = c.dynamic_m;
            self.thickness_m[i] = c.thickness_m;
            self.tectonic_m[i] = c.tectonic_m;
            self.plate[i] = pk.plate;
            self.rest_index[i] = pk.rest;
            self.boundary[i] = pk.kind;
            self.convergence_m_yr[i] = pk.conv;

            let gain = match pk.kind {
                Boundary::Collision => p.collision_uplift,
                Boundary::Subduction => p.andean_uplift,
                Boundary::IslandArc => p.island_arc_uplift,
                _ => 0.0,
            };
            uplift[i] = pk.conv * gain;
            if let Some((kl, rl, cl)) = pk.loser {
                self.plates[kl as usize].rest.remove(&rl);
                if cl.continental {
                    self.crust_lost_collision += 1;
                    self.plates[kl as usize].colliding += 1;
                    self.plates[pk.plate as usize].colliding += 1;
                    // A consumed continent's crust thickens the winner, so
                    // continental volume is conserved.
                    uplift[i] += p.collision_thickening * cl.tectonic_m / dt_yr;
                } else {
                    self.plates[kl as usize].subducting += 1;
                    self.subducted_area_sr += mesh.area[i];
                    // Ocean floor diving under a continent scrapes its margin.
                    if pk.kind == Boundary::Subduction && p.subduction_erosion > 0.0 {
                        let cut = p.subduction_erosion * pk.conv * dt_yr;
                        self.tectonic_m[i] = (self.tectonic_m[i] - cut).max(0.0);
                        self.thickness_m[i] = (self.thickness_m[i] - cut).max(0.0);
                        if self.tectonic_m[i] < p.min_continental_thickness_m {
                            // The margin is gone: the slab's own floor is here.
                            self.continental[i] = false;
                            self.age_myr[i] = cl.age_myr;
                            self.tectonic_m[i] = p.oceanic_thickness_m;
                            self.thickness_m[i] = p.oceanic_thickness_m;
                            self.crust_lost_erosion += 1;
                        }
                    }
                }
            }
        }

        // 6. Spread uplift into belts.
        crate::erosion::flexural_filter(mesh, uplift, p.orogen_width_passes, scratch);

        // Mantle plumes: swell (dynamic topography, which crust gains as it
        // rides on and loses as it rides off), volcanic build-up at the hotspot,
        // and flood basalts from young plume heads.
        let volcanic = self.plumes_step(mesh, p, radius_m, dt_myr, elevation, uplift);

        // 7. Passive ocean floor subsides as it ages (keeping sediment and
        // seamounts). Uplifted arcs can surface and become continental.
        for i in 0..n {
            if self.continental[i] {
                continue;
            }
            let tectonic = uplift[i] - volcanic[i];
            if uplift[i] <= 1e-6 {
                let a = self.age_myr[i];
                elevation[i] += Self::ocean_floor(p, sea, a) - Self::ocean_floor(p, sea, (a - dt_myr).max(0.0));
            } else if tectonic > 1e-6 && self.tectonic_elevation(p, i) > self.datum_m + p.arc_emergence_m {
                // Arcs make continents; hotspot islands stay oceanic and sink
                // once they ride off the plume. Judged on tectonic crust
                // against the fixed datum, not on the eroded surface and the
                // current sea level.
                self.continental[i] = true;
                self.crust_gained_arc += 1;
            }
        }

        // Nearest-cell resampling leaves cell-scale jitter in thickness; a
        // lone thin continental cell is an artifact, not a rift. Raise it to
        // its thinnest continental neighbor (as `World::step` does for the
        // full thickness).
        smooth_continental_pits(mesh, &self.continental, &mut self.tectonic_m);
    }

    /// Lower-crustal flow on the tectonic thickness over `dt_yr`: crust past
    /// the maximum thickness spreads to thinner neighbors, conserving
    /// volume. The same rule as [`apply_crustal_flow`], applied once per plate
    /// step with the rate compounded over the interval.
    fn tectonic_flow(&mut self, mesh: &Mesh, p: &TectonicParams, dt_yr: f64) {
        let frac = 1.0 - (-p.crustal_flow_per_myr * dt_yr / 1e6).exp_d();
        let delta = crustal_flow_delta(mesh, &self.tectonic_m, p.max_crust_thickness_m, frac);
        for (t, d) in self.tectonic_m.iter_mut().zip(&delta) {
            *t = (*t + d).max(0.0);
        }
    }

    /// Where cell `i` would stand on its tectonic crust alone, against the
    /// fixed datum: the isostatic target `World::step` uses, without surface
    /// loads.
    fn tectonic_elevation(&self, p: &TectonicParams, i: usize) -> f64 {
        let d = self.datum_m;
        let thermal = if self.continental[i] {
            0.0
        } else {
            Self::ocean_floor(p, d, self.age_myr[i]) - (d + p.max_ocean_depth_m)
        };
        p.isostatic_elevation(self.tectonic_m[i], self.continental[i], d) + thermal + self.dynamic_topo[i]
    }

    /// Plate forces (slab pull, keel drag), pole wander, and rifting.
    fn dynamics(&mut self, mesh: &Mesh, p: &TectonicParams, radius_m: f64, dt_myr: f64) {
        let n = mesh.len();
        let np = self.plates.len();
        let total: f64 = mesh.area.iter().sum();
        let (mut area, mut cont, mut cells) = (vec![0.0; np], vec![0.0; np], vec![0usize; np]);
        let mut centroid = vec![[0.0; 3]; np];
        for i in 0..n {
            let k = self.plate[i] as usize;
            area[k] += mesh.area[i];
            cells[k] += 1;
            if self.continental[i] {
                cont[k] += mesh.area[i];
            }
            centroid[k] = add(centroid[k], scale(mesh.pos[i], mesh.area[i]));
        }

        // Plate edges, measured geometrically (independent of how far plates
        // moved this step, which would make slow plates feel no pull and stall
        // further): a trench is an edge where this plate's ocean floor
        // converges on more buoyant crust; a collision is converging continent
        // against continent.
        let (mut edge, mut trench, mut jammed) = (vec![0usize; np], vec![0usize; np], vec![0usize; np]);
        for i in 0..n {
            let k = self.plate[i] as usize;
            let x = mesh.pos[i];
            let vi = self.plates[k].velocity(x, radius_m);
            let (mut on_edge, mut subducts, mut collides) = (false, false, false);
            for &j in mesh.neighbors(i) {
                let j = j as usize;
                let kj = self.plate[j] as usize;
                if kj == k {
                    continue;
                }
                on_edge = true;
                let closing = dot(sub(vi, self.plates[kj].velocity(x, radius_m)), sub(mesh.pos[j], x));
                if closing <= 0.0 {
                    continue;
                }
                if self.continental[i] && self.continental[j] {
                    collides = true;
                } else if !self.continental[i] && (self.continental[j] || self.age_myr[j] < self.age_myr[i]) {
                    subducts = true;
                }
            }
            edge[k] += on_edge as usize;
            trench[k] += subducts as usize;
            jammed[k] += collides as usize;
        }

        let relax = 1.0 - (-dt_myr / p.plate_relaxation_myr.max(1e-6)).exp_d();
        let wander = p.pole_wander_deg_per_myr.to_radians() * dt_myr.sqrt();
        for k in 0..np {
            if cells[k] == 0 {
                self.plates[k].rest.clear(); // fully consumed
                continue;
            }
            // Slab pull scales with the share of the plate's edge that is trench.
            let pull = trench[k] as f64 / edge[k].max(1) as f64;
            let jam = jammed[k] as f64 / edge[k].max(1) as f64;
            let target_cm = (p.plate_speed_min_cm_yr + p.slab_pull_cm_yr * pull
                - p.keel_drag_cm_yr * cont[k] / area[k]
                - p.collision_drag_cm_yr * jam)
                .clamp(p.plate_speed_min_cm_yr, p.plate_speed_max_cm_yr.max(p.plate_speed_min_cm_yr));
            let target = target_cm * self.vigor / 100.0 / radius_m;
            let w = length(self.plates[k].omega);
            let mut rng = self.keyed(purpose::WANDER, k as u64);
            let dir = if w > 0.0 { scale(self.plates[k].omega, 1.0 / w) } else { rng.unit_vector() };
            let dir = normalize(add(dir, scale(rng.unit_vector(), wander)));
            // Alignment also acts continuously, so wander doesn't erase it.
            let dir = align_pole(dir, p.pole_alignment * relax);
            self.plates[k].omega = scale(dir, w + (target - w) * relax);
        }

        // Rifting: big plates occasionally split along a random great circle.
        let active = cells.iter().filter(|&&c| c > 0).count();
        let mut room = (p.max_plates as usize).saturating_sub(active);
        for k in 0..np {
            if room == 0 || self.plates.len() >= u16::MAX as usize {
                break;
            }
            let frac = area[k] / total;
            if frac < p.rift_min_area_fraction || cells[k] < 16 {
                continue;
            }
            let chance = p.rift_rate_per_myr * dt_myr * frac / p.rift_min_area_fraction.max(1e-6);
            if self.keyed(purpose::RIFT, k as u64).f64() < chance {
                self.rift(k, normalize(centroid[k]), None, mesh, p, radius_m);
                room -= 1;
            }
        }
    }

    /// Split plate `k` along a great circle through its centroid; the halves
    /// move apart at `rift_speed_cm_yr`.
    fn rift(&mut self, k: usize, centroid: V3, through: Option<V3>, mesh: &Mesh, p: &TectonicParams, radius_m: f64) {
        // The rift runs through the centroid and, if given, a plume.
        let other = match through {
            Some(t) if length(cross(centroid, t)) > 1e-3 => t,
            _ => self.keyed(purpose::RIFT_AXIS, ((k as u64) << 32) | self.rifts as u64).unit_vector(),
        };
        let normal = normalize(cross(centroid, other));
        // Rotation about `axis` (in the rift plane, ⊥ centroid) moves the
        // centroid along ±normal, so the halves open the rift.
        let axis = normalize(cross(normal, centroid));
        let half = p.rift_speed_cm_yr / 100.0 / radius_m / 2.0;
        let new_id = self.plates.len() as u16;
        let rot = self.plates[k].rotation;
        let mut new_plate = Plate {
            omega: sub(self.plates[k].omega, scale(axis, half)),
            rotation: rot,
            rest: FxMap::default(),
            subducting: 0,
            colliding: 0,
        };
        self.plates[k].omega = add(self.plates[k].omega, scale(axis, half));
        let moving: Vec<u32> =
            self.plates[k].rest.keys().copied().filter(|&r| dot(mat3_apply(&rot, mesh.pos[r as usize]), normal) > 0.0).collect();
        for r in moving {
            if let Some(c) = self.plates[k].rest.remove(&r) {
                new_plate.rest.insert(r, c);
            }
        }
        for i in 0..mesh.len() {
            if self.plate[i] as usize == k && dot(mesh.pos[i], normal) > 0.0 {
                self.plate[i] = new_id;
            }
        }
        self.plates.push(new_plate);
        self.rifts += 1;
    }

    /// Age, spawn and retire plumes; apply their swell to `elevation` and
    /// their volcanism to `uplift`. Returns the volcanic part of uplift per cell.
    fn plumes_step(
        &mut self,
        mesh: &Mesh,
        p: &TectonicParams,
        radius_m: f64,
        dt_myr: f64,
        elevation: &mut [f64],
        uplift: &mut [f64],
    ) -> Vec<f64> {
        let n = mesh.len();
        // Plumes age and drift slowly with mantle flow (Hawaii's moved south
        // while the Emperor chain formed).
        let drift = p.plume_drift_cm_yr / 100.0 * dt_myr * 1e6 / radius_m;
        for pl in &mut self.plumes {
            pl.age_myr += dt_myr;
            pl.pos = normalize(mat3_apply(&rotation(pl.drift_axis, drift), pl.pos));
        }
        self.plumes.retain(|pl| pl.age_myr < pl.lifetime_myr);
        let mut rng = self.keyed(purpose::PLUME, 0);
        if rng.f64() < p.plume_rate_per_myr * self.vigor * dt_myr {
            let pos = rng.unit_vector();
            let lifetime = p.plume_lifetime_myr * rng.range(0.5, 1.5);
            let strength = rng.range(0.5, 1.5);
            let drift_axis = normalize(cross(pos, rng.unit_vector()));
            self.plumes.push(Plume { pos, age_myr: 0.0, lifetime_myr: lifetime, strength, drift_axis });
            // A plume head under a big plate can split it.
            let k = self.plate[mesh.nearest_fast(pos) as usize] as usize;
            let (mut area, mut cen) = (0.0, [0.0; 3]);
            for i in 0..n {
                if self.plate[i] as usize == k {
                    area += mesh.area[i];
                    cen = add(cen, scale(mesh.pos[i], mesh.area[i]));
                }
            }
            let frac = area / (4.0 * std::f64::consts::PI);
            if frac > 0.5 * p.rift_min_area_fraction && rng.f64() < p.plume_rift_chance {
                self.rift(k, normalize(cen), Some(pos), mesh, p, radius_m);
            }
        }

        let r_km = radius_m / 1000.0;
        let swell_w = (p.plume_swell_radius_km / r_km).max(1e-6);
        let volc_w = (p.plume_volcanic_radius_km / r_km).max(1e-6);
        let head_w = (p.plume_head_radius_km / r_km).max(1e-6);
        let head = p.plume_head_myr.max(1e-6);
        let plumes = &self.plumes;
        let vigor = self.vigor;
        let (swell, volcanic): (Vec<f64>, Vec<f64>) = (0..n)
            .into_par_iter()
            .map(|i| {
                let x = mesh.pos[i];
                let (mut s, mut v) = (0.0, 0.0);
                for pl in plumes {
                    let d = dot(x, pl.pos).clamp(-1.0, 1.0).acos_d();
                    if d > 3.0 * swell_w.max(head_w) {
                        continue;
                    }
                    // The swell grows in over the head phase and fades at end of life.
                    let ramp = (pl.age_myr / head).min(1.0) * ((pl.lifetime_myr - pl.age_myr) / head).clamp(0.0, 1.0);
                    s += pl.strength * ramp * p.plume_swell_m * (-(d / swell_w).powi(2)).exp_d();
                    v += vigor * pl.strength * p.plume_volcanic_m_yr * (-(d / volc_w).powi(2)).exp_d();
                    if pl.age_myr < head {
                        v += vigor * pl.strength * p.plume_head_m_yr * (-(d / head_w).powi(2)).exp_d();
                    }
                }
                (s, v)
            })
            .unzip();
        for i in 0..n {
            elevation[i] += swell[i] - self.dynamic_topo[i];
            self.dynamic_topo[i] = swell[i];
            uplift[i] += volcanic[i];
        }
        volcanic
    }

    /// Fraction of the surface covered by continental crust.
    pub fn continental_fraction(&self, mesh: &Mesh) -> f64 {
        let total: f64 = mesh.area.iter().sum();
        (0..mesh.len()).filter(|&i| self.continental[i]).map(|i| mesh.area[i]).sum::<f64>() / total
    }
}

/// Lower-crustal flow delta for a thickness field: crust above `max_thickness_m`
/// spreads fraction `frac` of its excess to thinner neighbors, conserving volume.
pub(crate) fn crustal_flow_delta(mesh: &Mesh, thick: &[f64], max_thickness_m: f64, frac: f64) -> Vec<f64> {
    let n = mesh.len();
    let mut delta = vec![0.0; n];
    let mut lower = Vec::with_capacity(8);
    for i in 0..n {
        let excess = thick[i] - max_thickness_m;
        if excess <= 0.0 {
            continue;
        }
        lower.clear();
        for &j in mesh.neighbors(i) {
            let j = j as usize;
            if thick[j] < thick[i] {
                lower.push(j);
            }
        }
        if lower.is_empty() {
            continue;
        }
        let out = excess * frac;
        delta[i] -= out;
        let total_area: f64 = lower.iter().map(|&j| mesh.area[j]).sum();
        for &j in &lower {
            // Volume-conserving: thickness gain scales with area ratio.
            delta[j] += out * mesh.area[i] / total_area;
        }
    }
    delta
}

/// Lower-crustal flow on `thick`, adjusting `elevation` by local Airy buoyancy.
/// Flattens orogenic plateaus while conserving crustal volume.
pub(crate) fn apply_crustal_flow(
    mesh: &Mesh,
    tp: &TectonicParams,
    sea: f64,
    elevation: &mut [f64],
    thick: &mut [f64],
    cont: &[bool],
    dt: f64,
) {
    let frac = (tp.crustal_flow_per_myr * dt / 1e6).clamp(0.0, 1.0);
    let delta = crustal_flow_delta(mesh, thick, tp.max_crust_thickness_m, frac);
    for (i, &d) in delta.iter().enumerate() {
        if d == 0.0 {
            continue;
        }
        let t = thick[i];
        let before = tp.isostatic_elevation(t, cont[i], sea);
        let after_t = (t + d).max(0.0);
        elevation[i] += tp.isostatic_elevation(after_t, cont[i], sea) - before;
        thick[i] = after_t;
    }
}

/// Raise any single continental cell thinner than all its continental neighbors
/// to the thinnest of them (removes nearest-cell resampling artifacts without
/// touching multi-cell basins or rifts).
pub(crate) fn smooth_continental_pits(mesh: &Mesh, continental: &[bool], thick: &mut [f64]) {
    for i in 0..mesh.len() {
        if !continental[i] {
            continue;
        }
        let floor = mesh
            .neighbors(i)
            .iter()
            .map(|&j| j as usize)
            .filter(|&j| continental[j])
            .map(|j| thick[j])
            .fold(f64::INFINITY, f64::min);
        if floor.is_finite() && thick[i] < floor {
            thick[i] = floor;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn isostasy_is_earthlike_and_invertible() {
        let p = TectonicParams::default();
        // Old ocean floor with standard crust sits at the reference depth.
        let ocean = p.isostatic_elevation(p.oceanic_thickness_m, false, 0.0);
        assert!((ocean - p.max_ocean_depth_m).abs() < 1.0, "ocean {ocean}");
        // ~38 km of continental crust floats a few hundred metres up; 70 km makes a plateau.
        let cont = p.isostatic_elevation(38_000.0, true, 0.0);
        let plateau = p.isostatic_elevation(70_000.0, true, 0.0);
        assert!((0.0..1500.0).contains(&cont), "continent {cont}");
        assert!((4000.0..7000.0).contains(&plateau), "plateau {plateau}");
        // Removing 1 km of rock from land lowers it ~150 m (rebound ~85 %).
        let drop = p.isostatic_elevation(38_000.0, true, 0.0) - p.isostatic_elevation(37_000.0, true, 0.0);
        assert!((120.0..180.0).contains(&drop), "drop {drop}");
        for h in [-5000.0, -200.0, 0.0, 300.0, 4000.0] {
            let t = p.thickness_for(h, true, 0.0);
            assert!((p.isostatic_elevation(t, true, 0.0) - h).abs() < 1e-6, "inverse at {h}");
        }
    }

    #[test]
    fn rotation_is_orthonormal_and_moves_points() {
        let r = rotation([0.0, 0.0, 1.0], 0.1);
        let v = mat3_apply(&r, [1.0, 0.0, 0.0]);
        assert!((length(v) - 1.0).abs() < 1e-12);
        assert!((v[1] - 0.1f64.sin_d()).abs() < 1e-12);
        assert!(dot(v, [0.0, 0.0, 1.0]).abs() < 1e-12);
        let m = mat3_mul(&r, &mat3_transpose(&r));
        for (a, b) in m.iter().flatten().zip(MAT3_IDENTITY.iter().flatten()) {
            assert!((a - b).abs() < 1e-12);
        }
    }

    fn run(p: &TectonicParams, steps: usize) -> (Mesh, Tectonics, f64, usize, usize, Vec<f64>) {
        let mesh = Mesh::icosphere(5);
        let mut elev: Vec<f64> = mesh.pos.iter().map(|q| if q[2] > 0.3 { 500.0 } else { -4000.0 }).collect();
        let mut t = Tectonics::new(&mesh, &elev, 0.0, p, 6.371e6, 3);
        let cont0 = t.continental_fraction(&mesh);
        let (mut carried, mut uplift, mut scratch) = (vec![0.0; mesh.len()], Vec::new(), Vec::new());
        let (mut spread, mut converge) = (0, 0);
        for _ in 0..steps {
            t.step(&mesh, p, 0.0, 6.371e6, 2e6, &mut elev, &mut carried, &mut uplift, &mut scratch);
            spread += t.boundary.iter().filter(|&&b| b == Boundary::Spreading).count();
            converge += t
                .boundary
                .iter()
                .filter(|&&b| matches!(b, Boundary::Subduction | Boundary::Collision | Boundary::IslandArc))
                .count();
        }
        (mesh, t, cont0, spread, converge, uplift)
    }

    #[test]
    fn plates_spread_converge_and_keep_continents() {
        let p = TectonicParams { plate_count: 8, rift_rate_per_myr: 0.0, ..Default::default() };
        let (mesh, t, cont0, spread, converge, uplift) = run(&p, 20);
        assert!(t.plate.iter().all(|&k| (k as usize) < t.plates.len()));
        assert!(spread > 0, "no spreading ridges");
        assert!(converge > 0, "no convergent boundaries");
        assert!(uplift.iter().any(|&u| u > 0.0));
        let cont1 = t.continental_fraction(&mesh);
        assert!(cont1 > 0.5 * cont0, "continents vanished: {cont0} -> {cont1}");
    }

    #[test]
    fn slow_plates_still_move() {
        // A plate moving a fraction of a cell per step must still travel:
        // cumulative rotation means no sticking.
        let mesh = Mesh::icosphere(5);
        let mut elev = vec![-4000.0; mesh.len()];
        let p = TectonicParams {
            plate_count: 1,
            plate_speed_min_cm_yr: 1.0,
            plate_speed_max_cm_yr: 1.0,
            pole_wander_deg_per_myr: 0.0,
            rift_rate_per_myr: 0.0,
            plume_initial_count: 0,
            plume_rate_per_myr: 0.0,
            ..Default::default()
        };
        let mut t = Tectonics::new(&mesh, &elev, 0.0, &p, 6.371e6, 9);
        // Mark one continent-sized patch and follow it.
        let marker = |e: &[f64]| -> V3 {
            let mut c = [0.0; 3];
            for (i, &h) in e.iter().enumerate() {
                if h > 0.0 {
                    c = add(c, mesh.pos[i]);
                }
            }
            normalize(c)
        };
        let pole = normalize(t.plates[0].omega);
        let start_dir = normalize(cross(pole, [0.3, 0.2, 0.9]));
        for (i, e) in elev.iter_mut().enumerate() {
            if dot(mesh.pos[i], start_dir) > 0.97 {
                *e = 500.0;
                t.continental[i] = true;
            }
        }
        let before = marker(&elev);
        let (mut carried, mut uplift, mut scratch) = (vec![0.0; mesh.len()], Vec::new(), Vec::new());
        // 1 cm/yr for 0.2 Myr steps = 2 km per step, far below the ~240 km cell.
        for _ in 0..500 {
            t.step(&mesh, &p, 0.0, 6.371e6, 2e5, &mut elev, &mut carried, &mut uplift, &mut scratch);
        }
        let moved_km = dot(before, marker(&elev)).clamp(-1.0, 1.0).acos_d() * 6371.0;
        // 100 Myr × 1 cm/yr = 1000 km of travel (less off the plate's equator).
        assert!(moved_km > 300.0, "slow plate stuck: moved {moved_km:.0} km");
    }

    #[test]
    fn big_plates_rift() {
        let p = TectonicParams { plate_count: 3, rift_rate_per_myr: 0.2, ..Default::default() };
        let (_, t, _, _, _, _) = run(&p, 20);
        assert!(t.rifts > 0, "no rifts");
        assert!(t.active_plates() > 3);
    }
}
