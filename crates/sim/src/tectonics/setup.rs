//! Initial plate generation, Voronoi growth, and field initialization.

use std::cmp::Ordering;
use std::collections::BinaryHeap;

use crate::geom::{MAT3_IDENTITY, V3, cross, normalize, scale};
use sim_space::Space;
use crate::rng::Rng;

use super::motion::align_pole;
use super::{Boundary, Plate, PlateFields, Plume, TectonicParams, Tectonics};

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

impl Tectonics {
    pub fn new(space: &Space, elevation: &[f64], sea: f64, p: &TectonicParams, radius_m: f64, seed: u64) -> Self {
        Self::from_fields(space, elevation, sea, p, radius_m, seed, PlateFields::default())
    }

    /// Plates and crust from given fields (scenarios). Whatever `fields`
    /// leaves out is made as `new` makes it: plates grown from random seeds
    /// with random Euler poles, continents where elevation clears the shelf,
    /// ocean-floor age from depth, thickness that floats each column where it
    /// is. `tectonic_m` starts equal to thickness (no surface loads yet),
    /// `datum_m` at `sea`, and the step counter at zero. Each leaf gets one
    /// crust particle at its sample.
    pub fn from_fields(
        space: &Space,
        elevation: &[f64],
        sea: f64,
        p: &TectonicParams,
        radius_m: f64,
        seed: u64,
        fields: PlateFields,
    ) -> Self {
        let n = space.len();
        let mut rng = Rng::new(seed ^ 0x7ec7_0000_0000);
        let PlateFields { plates: given, age_myr, continental, thickness_m } = fields;
        let (plate, omega) = match given {
            Some((plate, omega)) => {
                assert_eq!(plate.len(), n, "plate ids for {} cells, space has {n}", plate.len());
                assert!(
                    plate.iter().all(|&k| (k as usize) < omega.len()),
                    "plate ids must index the {} Euler vectors",
                    omega.len()
                );
                (plate, omega)
            }
            None => Self::random_plates(space, p, radius_m, &mut rng),
        };
        for (what, len) in [
            ("continental", continental.as_ref().map(Vec::len)),
            ("crust age", age_myr.as_ref().map(Vec::len)),
            ("thickness", thickness_m.as_ref().map(Vec::len)),
        ] {
            if let Some(len) = len {
                assert_eq!(len, n, "{what} for {len} cells, space has {n}");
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

        let plates: Vec<Plate> =
            omega.into_iter().map(|omega| Plate::new(omega, MAT3_IDENTITY)).collect();

        let mut t = Tectonics {
            plates,
            plate,
            continental_share: continental.iter().map(|&c| if c { 1.0 } else { 0.0 }).collect(),
            continental,
            age_myr,
            boundary: vec![Boundary::Interior; n],
            convergence_m_yr: vec![0.0; n],
            rifts: 0,
            subduction_starts: 0,
            elapsed_myr: 0.0,
            vigor: p.mantle_vigor,
            crust_lost_collision: 0,
            crust_lost_gap: 0,
            crust_gained_arc: 0,
            crust_lost_erosion: 0,
            spread_area_sr: 0.0,
            subducted_area_sr: 0.0,
            spread_acc_sr: 0.0,
            subducted_acc_sr: 0.0,
            plumes: Vec::new(),
            dynamic_topo: vec![0.0; n],
            dynamic_topo_step: vec![0.0; n],
            topo_ease_left: 0,
            dyn_accum: Default::default(),
            tectonic_m: thickness_m.clone(),
            thickness_m,
            datum_m: sea,
            seed,
            steps: 0,
            ticks: 0,
            particles: super::particles::new_store(),
            inserted: 0,
            holes_filled: 0,
            hidden_folded: 0,
            merged: 0,
            fragments_merged: 0,
            plates_fused: 0,
            plates_welded: 0,
            plates_consumed: 0,
            pair_calm_myr: Vec::new(),
            ease_left: 0,
            tick_yr: 0.0,
            crust_events: Vec::new(),
            gathered: Default::default(),
            weights: Default::default(),
            pending_m: vec![0.0; n],
            volcanic_m_yr: vec![0.0; n],
            tectonic_uplift: vec![0.0; n],
            cache: Default::default(),
            rest_leaf: Vec::new(),
            hood: Default::default(),
            scratch_nodes: Vec::new(),
            scratch_shares: Vec::new(),
            tick_seconds: [0.0; 11],
            gathered_nodes: 0,
            col_removed_slab_sr_m: 0.0,
            col_collision_stacked_sr_m: 0.0,
            col_subduction_erosion_sr_m: 0.0,
            col_merge_delta_sr_m: 0.0,
        };
        // One particle per leaf, at its sample (port plan §4.2). Surface
        // loads start at zero.
        t.seed_particles(space, &vec![0.0; n]);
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
    fn random_plates(space: &Space, p: &TectonicParams, radius_m: f64, rng: &mut Rng) -> (Vec<u16>, Vec<V3>) {
        let n = space.len();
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
            for nb in space.neighbours(c) {
                let j = nb.leaf;
                if plate[j as usize] == u16::MAX {
                    let step = nb.dist * (1.0 + p.plate_irregularity * jitter[j as usize]);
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
}
