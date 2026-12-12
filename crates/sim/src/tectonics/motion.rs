//! Plate rotation, advection, boundary detection, subduction, and rifting.

use std::cmp::Ordering;

use rayon::prelude::*;

use crate::dmath::DetMath;
use crate::geom::{Mat3, V3, add, cross, dot, length, mat3_apply, mat3_mul, mat3_transpose, normalize, scale, sub};
use sim_space::Space;

use super::{Boundary, Crust, FxMap, Plate, TectonicParams, Tectonics, purpose};

/// Rotation matrix about unit axis `k` by `theta` (Rodrigues).
pub(super) fn rotation(k: V3, theta: f64) -> Mat3 {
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
pub(super) fn align_pole(pole: V3, alignment: f64) -> V3 {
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
pub(super) struct Pick {
    plate: u16,
    rest: u32,
    crust: Option<Crust>,
    kind: Boundary,
    conv: f64,
    loser: Option<(u16, u32, Crust)>,
}

impl Tectonics {
    /// Rebuild each plate's rest frame from its current cells, so erosion and
    /// sediment travel with the plate and no stale crust survives.
    pub(super) fn rebuild_rest_frames(&mut self, elevation: &[f64], carried: &[f64]) {
        for pl in &mut self.plates {
            pl.rest.clear();
        }
        for i in 0..elevation.len() {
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
    }

    /// Advance each plate's cumulative rotation and compute its inverse rotation
    /// plus bounding cap `(centre, cos_angle)` for fast cell queries.
    pub(super) fn advance_rotations(&mut self, space: &Space, dt_yr: f64) -> (Vec<Mat3>, Vec<(V3, f64)>) {
        let n = space.len();
        let np = self.plates.len();
        let mut centre = vec![[0.0; 3]; np];
        for i in 0..n {
            let k = self.plate[i] as usize;
            centre[k] = add(centre[k], space.sample_pos(i));
        }
        let centre: Vec<V3> = centre.into_iter().map(|c| if length(c) > 0.0 { normalize(c) } else { [0.0, 0.0, 1.0] }).collect();
        let mut cap_angle = vec![0.0f64; np];
        for i in 0..n {
            let k = self.plate[i] as usize;
            cap_angle[k] = cap_angle[k].max(dot(space.sample_pos(i), centre[k]).clamp(-1.0, 1.0).acos_d());
        }
        let margin = 3.0 * crate::grid::mean_spacing(space);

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
        let inverse: Vec<Mat3> = self.plates.iter().map(|pl| mat3_transpose(&pl.rotation)).collect();
        (inverse, caps)
    }

    /// Sample every plate's rotated rest frame at each cell and determine the
    /// winning crust, boundary type, convergence speed, and any subducted loser.
    pub(super) fn sample_boundaries(
        &self,
        space: &Space,
        radius_m: f64,
        inverse: &[Mat3],
        caps: &[(V3, f64)],
    ) -> Vec<Pick> {
        let n = space.len();
        let (plates, old_plate) = (&self.plates, &self.plate);
        // Nearest-cell resampling is not one-to-one, so a plate's rest frame
        // has scattered holes. Fill a hole from its neighbors only when most of
        // them are present (plate interior), so plate edges don't creep.
        let lookup = |k: usize, r: u32| -> Option<Crust> {
            let rest = &plates[k].rest;
            if let Some(&c) = rest.get(&r) {
                return Some(c);
            }
            let nb = space.neighbours(r as usize);
            let mut found = None;
            let mut present = 0;
            for n in nb {
                if let Some(&c) = rest.get(&n.leaf) {
                    present += 1;
                    found.get_or_insert(c);
                }
            }
            if present * 3 >= nb.len() * 2 { found } else { None }
        };
        (0..n)
            .into_par_iter()
            .map(|i| {
                let x = space.sample_pos(i);
                let mut winner: Option<(usize, u32, Crust)> = None;
                let mut runner: Option<(usize, u32, Crust)> = None;
                for (k, inv) in inverse.iter().enumerate() {
                    if plates[k].rest.is_empty() || dot(x, caps[k].0) < caps[k].1 {
                        continue;
                    }
                    let r = space.locate(mat3_apply(inv, x)) as u32;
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
                        let r = space.locate(mat3_apply(&inverse[k as usize], x)) as u32;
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
            .collect()
    }

    /// Apply sampled picks: move crust, make new ocean floor in gaps, consume
    /// subducting/colliding losers, and compute raw convergence uplift.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn apply_boundaries(
        &mut self,
        space: &Space,
        p: &TectonicParams,
        sea: f64,
        dt_yr: f64,
        dt_myr: f64,
        picks: &[Pick],
        elevation: &mut [f64],
        carried: &mut [f64],
        uplift: &mut Vec<f64>,
    ) {
        let n = space.len();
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
                        self.spread_area_sr += space.area(i);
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
                    self.subducted_area_sr += space.area(i);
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
    }

    /// Plate forces (slab pull, keel drag), pole wander, and rifting.
    pub(super) fn dynamics(&mut self, space: &Space, p: &TectonicParams, radius_m: f64, dt_myr: f64) {
        let n = space.len();
        let np = self.plates.len();
        let total: f64 = space.areas().iter().sum();
        let (mut area, mut cont, mut cells) = (vec![0.0; np], vec![0.0; np], vec![0usize; np]);
        let mut centroid = vec![[0.0; 3]; np];
        for i in 0..n {
            let k = self.plate[i] as usize;
            area[k] += space.area(i);
            cells[k] += 1;
            if self.continental[i] {
                cont[k] += space.area(i);
            }
            centroid[k] = add(centroid[k], scale(space.sample_pos(i), space.area(i)));
        }

        // Plate edges, measured geometrically (independent of how far plates
        // moved this step, which would make slow plates feel no pull and stall
        // further): a trench is an edge where this plate's ocean floor
        // converges on more buoyant crust; a collision is converging continent
        // against continent.
        let (mut edge, mut trench, mut jammed) = (vec![0usize; np], vec![0usize; np], vec![0usize; np]);
        for i in 0..n {
            let k = self.plate[i] as usize;
            let x = space.sample_pos(i);
            let vi = self.plates[k].velocity(x, radius_m);
            let (mut on_edge, mut subducts, mut collides) = (false, false, false);
            for j in space.adjacent(i) {
                let kj = self.plate[j] as usize;
                if kj == k {
                    continue;
                }
                on_edge = true;
                let closing = dot(sub(vi, self.plates[kj].velocity(x, radius_m)), sub(space.sample_pos(j), x));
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
                self.rift(k, normalize(centroid[k]), None, space, p, radius_m);
                room -= 1;
            }
        }
    }

    /// Split plate `k` along a great circle through its centroid; the halves
    /// move apart at `rift_speed_cm_yr`.
    pub(super) fn rift(&mut self, k: usize, centroid: V3, through: Option<V3>, space: &Space, p: &TectonicParams, radius_m: f64) {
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
            self.plates[k].rest.keys().copied().filter(|&r| dot(mat3_apply(&rot, space.sample_pos(r as usize)), normal) > 0.0).collect();
        for r in moving {
            if let Some(c) = self.plates[k].rest.remove(&r) {
                new_plate.rest.insert(r, c);
            }
        }
        for i in 0..space.len() {
            if self.plate[i] as usize == k && dot(space.sample_pos(i), normal) > 0.0 {
                self.plate[i] = new_id;
            }
        }
        self.plates.push(new_plate);
        self.rifts += 1;
    }
}
