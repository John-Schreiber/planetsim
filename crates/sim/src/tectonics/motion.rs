//! Plate dynamics (slab pull, drag, pole wander) and rifting.

use crate::dmath::DetMath;
use crate::geom::{Mat3, V3, add, cross, dot, length, normalize, scale, sub};
use sim_space::Space;

use super::{Plate, TectonicParams, Tectonics, purpose};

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

impl Tectonics {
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
                continue; // no leaf of its own (consumed, or all hidden)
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

        // Subduction starts at old passive margins (port plan §4.6,
        // decision 9): old, dense ocean floor next to its own plate's
        // continent founders. The plate splits along the margin, and its
        // ocean converges on the continent. A plate decision on tectonic
        // state only (plate, crust type, age).
        if p.subduction_start_rate_per_myr > 0.0 {
            // Plates made by this pass's rifts count too.
            let npl = self.plates.len();
            let mut margin = vec![0usize; npl];
            for i in 0..n {
                let k = self.plate[i] as usize;
                if !self.continental[i]
                    && self.age_myr[i] > p.subduction_start_age_myr
                    && space.adjacent(i).any(|j| self.plate[j] as usize == k && self.continental[j])
                {
                    margin[k] += 1;
                }
            }
            for (k, &m) in margin.iter().enumerate() {
                if room == 0 || self.plates.len() >= u16::MAX as usize {
                    break;
                }
                if m == 0 {
                    continue;
                }
                let share = (m as f64 / edge.get(k).copied().unwrap_or(0).max(1) as f64).min(1.0);
                let chance = p.subduction_start_rate_per_myr * dt_myr * share;
                if self.keyed(purpose::SUBDUCTION_START, k as u64).f64() < chance && self.start_subduction(k, space, p, radius_m) {
                    room -= 1;
                }
            }
        }
    }

    /// Split plate `k`'s ocean floor off as a new plate moving onto the
    /// plate's continent at `rift_speed_cm_yr`, so the old floor subducts at
    /// the margin. False if the plate lacks either crust.
    fn start_subduction(&mut self, k: usize, space: &Space, p: &TectonicParams, radius_m: f64) -> bool {
        let (mut ocean, mut land) = ([0.0; 3], [0.0; 3]);
        for i in 0..space.len() {
            if self.plate[i] as usize == k {
                let w = scale(space.sample_pos(i), space.area(i));
                if self.continental[i] {
                    land = add(land, w);
                } else {
                    ocean = add(ocean, w);
                }
            }
        }
        if length(ocean) == 0.0 || length(land) == 0.0 {
            return false;
        }
        let (co, cl) = (normalize(ocean), normalize(land));
        // Toward the continent, along the sphere at the ocean's centroid.
        let toward = sub(cl, scale(co, dot(cl, co)));
        if length(toward) < 1e-9 {
            return false;
        }
        let axis = normalize(cross(co, normalize(toward)));
        let speed = p.rift_speed_cm_yr / 100.0 / radius_m;
        let new_id = self.plates.len() as u16;
        let new_plate = Plate {
            omega: add(self.plates[k].omega, scale(axis, speed)),
            rotation: self.plates[k].rotation,
            subducting: 0,
            colliding: 0,
        };
        self.split_oceanic(k, new_id);
        for i in 0..space.len() {
            if self.plate[i] as usize == k && !self.continental[i] {
                self.plate[i] = new_id;
            }
        }
        self.plates.push(new_plate);
        self.subduction_starts += 1;
        true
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
        let new_plate = Plate {
            omega: sub(self.plates[k].omega, scale(axis, half)),
            rotation: self.plates[k].rotation,
            subducting: 0,
            colliding: 0,
        };
        self.plates[k].omega = add(self.plates[k].omega, scale(axis, half));
        self.split_particles(k, new_id, normal);
        for i in 0..space.len() {
            if self.plate[i] as usize == k && dot(space.sample_pos(i), normal) > 0.0 {
                self.plate[i] = new_id;
            }
        }
        self.plates.push(new_plate);
        self.rifts += 1;
    }
}
