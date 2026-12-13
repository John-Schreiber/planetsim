//! Plate dynamics (slab pull, drag, pole wander) and rifting.

use crate::dmath::DetMath;
use crate::geom::{Mat3, V3, add, cross, dot, length, mat3_apply, normalize, scale, sub};
use serde::{Deserialize, Serialize};
use sim_space::Space;

use super::{Plate, TectonicParams, Tectonics, purpose};

/// Staggered per-plate accumulator for `dynamics` across a multi-tick plate cycle.
#[derive(Clone, Default, Serialize, Deserialize)]
pub(super) struct DynamicsAccum {
    area: Vec<f64>,
    cont: Vec<f64>,
    cells: Vec<usize>,
    centroid: Vec<V3>,
    edge: Vec<usize>,
    trench: Vec<usize>,
    jammed: Vec<usize>,
    torque: Vec<V3>,
    drag: Vec<Mat3>,
    moment: Vec<Mat3>,
}

impl DynamicsAccum {
    pub(super) fn reset(&mut self, np: usize) {
        self.area.clear();
        self.area.resize(np, 0.0);
        self.cont.clear();
        self.cont.resize(np, 0.0);
        self.cells.clear();
        self.cells.resize(np, 0);
        self.centroid.clear();
        self.centroid.resize(np, [0.0; 3]);
        self.edge.clear();
        self.edge.resize(np, 0);
        self.trench.clear();
        self.trench.resize(np, 0);
        self.jammed.clear();
        self.jammed.resize(np, 0);
        self.torque.clear();
        self.torque.resize(np, [0.0; 3]);
        self.drag.clear();
        self.drag.resize(np, [[0.0; 3]; 3]);
        self.moment.clear();
        self.moment.resize(np, [[0.0; 3]; 3]);
    }

    pub(super) fn plates_len(&self) -> usize {
        self.area.len()
    }

    pub(super) fn ensure_plates(&mut self, np: usize) {
        if self.area.len() < np {
            self.area.resize(np, 0.0);
            self.cont.resize(np, 0.0);
            self.cells.resize(np, 0);
            self.centroid.resize(np, [0.0; 3]);
            self.edge.resize(np, 0);
            self.trench.resize(np, 0);
            self.jammed.resize(np, 0);
            self.torque.resize(np, [0.0; 3]);
            self.drag.resize(np, [[0.0; 3]; 3]);
            self.moment.resize(np, [[0.0; 3]; 3]);
        }
    }
}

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

/// Solve `m · x = b` for a symmetric 3×3 `m` (Cramer, with a small
/// ridge so a plate's spin about its own centre stays bounded). Zero if
/// singular.
fn solve3(m: &Mat3, b: V3) -> V3 {
    let tr = m[0][0] + m[1][1] + m[2][2];
    let mut a = *m;
    for (r, row) in a.iter_mut().enumerate() {
        row[r] += 1e-3 * tr;
    }
    let det = |a: &Mat3| {
        a[0][0] * (a[1][1] * a[2][2] - a[1][2] * a[2][1]) - a[0][1] * (a[1][0] * a[2][2] - a[1][2] * a[2][0])
            + a[0][2] * (a[1][0] * a[2][1] - a[1][1] * a[2][0])
    };
    let d = det(&a);
    if d.abs() < 1e-300 {
        return [0.0; 3];
    }
    let mut x = [0.0; 3];
    for (c, xc) in x.iter_mut().enumerate() {
        let mut t = a;
        for r in 0..3 {
            t[r][c] = b[r];
        }
        *xc = det(&t) / d;
    }
    x
}

impl Tectonics {
    /// Plate forces (slab pull, keel drag), pole wander, and rifting.
    pub(super) fn dynamics(&mut self, space: &Space, p: &TectonicParams, radius_m: f64, dt_myr: f64) {
        self.dyn_accum.reset(self.plates.len());
        self.accumulate_dynamics(space, p, radius_m, 0..space.len());
        self.finish_dynamics(space, p, radius_m, dt_myr);
    }

    /// Accumulate plate area, centroid, drag, moment, and boundary torque over
    /// `chunk` of crust-grid nodes into `self.dyn_accum` (staggered over the
    /// plate cycle).
    pub(super) fn accumulate_dynamics(&mut self, space: &Space, p: &TectonicParams, radius_m: f64, chunk: std::ops::Range<usize>) {
        self.dyn_accum.ensure_plates(self.plates.len());
        let acc = &mut self.dyn_accum;
        for i in chunk {
            let k = self.plate[i] as usize;
            let a = space.area(i);
            let x = space.sample_pos(i);
            acc.area[k] += a;
            acc.cells[k] += 1;
            if self.continental[i] {
                acc.cont[k] += a;
            }
            acc.centroid[k] = add(acc.centroid[k], scale(x, a));
            let c = a * if self.continental[i] { 1.0 + p.keel_drag_ratio } else { 1.0 };
            for r in 0..3 {
                for q in 0..3 {
                    let e = (r == q) as u8 as f64 - x[r] * x[q];
                    acc.drag[k][r][q] += c * e;
                    acc.moment[k][r][q] += a * e;
                }
            }
            let vi = self.plates[k].velocity(x, radius_m);
            let (mut on_edge, mut subducts, mut collides) = (false, false, false);
            let mut force = [0.0; 3];
            for j in space.adjacent(i) {
                let kj = self.plate[j] as usize;
                if kj == k {
                    continue;
                }
                on_edge = true;
                let y = space.sample_pos(j);
                let d = sub(y, scale(x, dot(x, y)));
                let toward = if length(d) > 1e-12 { normalize(d) } else { continue };
                let closing = dot(sub(vi, self.plates[kj].velocity(x, radius_m)), sub(y, x));
                if closing <= 0.0 {
                    if !self.continental[i] {
                        force = sub(force, scale(toward, p.ridge_push_cm_yr));
                    }
                    continue;
                }
                if self.continental[i] && self.continental[j] {
                    collides = true;
                    force = sub(force, scale(toward, p.collision_drag_cm_yr));
                } else if !self.continental[i] && (self.continental[j] || self.age_myr[j] < self.age_myr[i]) {
                    subducts = true;
                    force = add(force, scale(toward, p.slab_pull_cm_yr));
                } else {
                    force = add(force, scale(toward, p.trench_suction_cm_yr));
                }
            }
            acc.edge[k] += on_edge as usize;
            acc.trench[k] += subducts as usize;
            acc.jammed[k] += collides as usize;
            acc.torque[k] = add(acc.torque[k], cross(x, force));
        }
    }

    /// Solve Euler poles, rifts, and subduction starts from `self.dyn_accum`.
    pub(super) fn finish_dynamics(&mut self, space: &Space, p: &TectonicParams, radius_m: f64, dt_myr: f64) {
        let n = space.len();
        let np = self.plates.len();
        self.dyn_accum.ensure_plates(np);
        let total: f64 = space.areas().iter().sum();
        let acc = std::mem::take(&mut self.dyn_accum);
        let (area, cont, cells, centroid, edge, trench, jammed, torque, drag, moment) =
            (acc.area, acc.cont, acc.cells, acc.centroid, acc.edge, acc.trench, acc.jammed, acc.torque, acc.drag, acc.moment);

        let relax = 1.0 - (-dt_myr / p.plate_relaxation_myr.max(1e-6)).exp_d();
        let wander = p.pole_wander_deg_per_myr.to_radians() * dt_myr.sqrt();
        for k in 0..np {
            if cells[k] == 0 {
                continue; // no leaf of its own (consumed, or all hidden)
            }
            // Speed scales with the share of the plate's edge that is trench
            // (Forsyth & Uyeda: plates with slabs move fast whatever their size).
            let pull = trench[k] as f64 / edge[k].max(1) as f64;
            let jam = jammed[k] as f64 / edge[k].max(1) as f64;
            let target_cm = (p.plate_speed_min_cm_yr + p.slab_pull_cm_yr * pull
                - p.keel_drag_cm_yr * cont[k] / area[k]
                - p.collision_drag_cm_yr * jam)
                .clamp(p.plate_speed_min_cm_yr, p.plate_speed_max_cm_yr.max(p.plate_speed_min_cm_yr));
            let target = target_cm * self.vigor / 100.0 / radius_m;
            // The rotation whose drag balances the torque: its axis is the
            // Euler pole the forces ask for.
            let fit = solve3(&drag[k], torque[k]);
            let now = self.plates[k].omega;
            let w = length(now);
            let mut rng = self.keyed(purpose::WANDER, k as u64);
            let dir = if length(fit) > 1e-12 {
                normalize(fit)
            } else if w > 0.0 {
                scale(now, 1.0 / w)
            } else {
                rng.unit_vector()
            };
            let dir = normalize(add(dir, scale(rng.unit_vector(), wander)));
            let dir = align_pole(dir, p.pole_alignment);
            // `target` is the plate's mean surface speed: the angular speed
            // that gives it about this pole.
            let lever = (dot(dir, mat3_apply(&moment[k], dir)) / area[k]).max(0.0025).sqrt();
            let want = scale(dir, target / lever);
            // Relax the whole vector, so a pole that moves far slows the
            // plate on the way instead of swinging it at full speed.
            self.plates[k].omega_next = add(now, scale(sub(want, now), relax));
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
        // The new plate starts with its parent's motion and eases into
        // closing on the continent.
        let mut new_plate = Plate::new(self.plates[k].omega, self.plates[k].rotation);
        new_plate.omega_next = add(self.plates[k].omega_next, scale(axis, speed));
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
        // Both halves start as one and ease apart.
        let mut new_plate = Plate::new(self.plates[k].omega, self.plates[k].rotation);
        new_plate.omega_next = sub(self.plates[k].omega_next, scale(axis, half));
        self.plates[k].omega_next = add(self.plates[k].omega_next, scale(axis, half));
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
