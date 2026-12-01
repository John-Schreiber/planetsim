//! Rigid-plate tectonics on the fixed mesh.
//!
//! Each plate rotates about its own Euler pole. Every tectonic step, each cell
//! asks every plate "did your material land here?" by rotating backwards and
//! looking at what that plate held at the source. Then:
//!
//! - **One plate claims the cell:** its material moves in.
//! - **No plate claims it** (plates moved apart): new oceanic crust at ridge
//!   depth (sea-floor spreading).
//! - **Several plates claim it** (plates converged): the most buoyant wins.
//!   Continental beats oceanic, and young ocean floor beats old. The loser
//!   subducts or, if continental, piles onto the winner. Convergence drives
//!   uplift: collision orogens, Andean arcs, island arcs.
//!
//! Ocean floor deepens with age (half-space cooling, depth ∝ √age). Arc crust
//! that rises near sea level becomes continental, which is how continents grow.

use std::cmp::Ordering;
use std::collections::BinaryHeap;

use rayon::prelude::*;

use crate::mesh::{Mesh, V3, cross, length, sub};
use crate::rng::Rng;

#[derive(Clone, Debug)]
pub struct TectonicParams {
    /// Number of plates at start; 0 disables tectonics.
    pub plate_count: u32,
    /// How ragged plate outlines are (0 = Voronoi-like).
    pub plate_irregularity: f64,
    pub plate_speed_min_cm_yr: f64,
    pub plate_speed_max_cm_yr: f64,
    /// Years between plate moves. Should move plates about one cell or less.
    pub step_yr: f64,
    /// At start, crust shallower than this (relative to sea level) is continental.
    pub continental_shelf_m: f64,
    /// Depth of new ocean floor at a spreading ridge (negative = below sea level).
    pub ridge_depth_m: f64,
    /// Ocean-floor subsidence: depth = ridge − c·√(age in Myr).
    pub subsidence_m_per_sqrt_myr: f64,
    pub max_ocean_depth_m: f64,
    /// Uplift rate (m/yr) per m/yr of convergence, by setting.
    pub collision_uplift: f64,
    pub andean_uplift: f64,
    pub island_arc_uplift: f64,
    /// Neighbor-averaging passes that spread uplift into a mountain belt.
    pub orogen_width_passes: u32,
    /// Fraction of a consumed continent's relief added to the winner.
    pub collision_thickening: f64,
    /// Oceanic crust that rises above this (relative to sea level) becomes continental.
    pub arc_emergence_m: f64,
}

impl Default for TectonicParams {
    fn default() -> Self {
        TectonicParams {
            plate_count: 14,
            plate_irregularity: 1.5,
            plate_speed_min_cm_yr: 1.0,
            plate_speed_max_cm_yr: 8.0,
            step_yr: 1.0e6,
            continental_shelf_m: -600.0,
            ridge_depth_m: -2600.0,
            subsidence_m_per_sqrt_myr: 350.0,
            max_ocean_depth_m: -6500.0,
            collision_uplift: 0.08,
            andean_uplift: 0.04,
            island_arc_uplift: 0.02,
            orogen_width_passes: 3,
            collision_thickening: 0.3,
            arc_emergence_m: -300.0,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Plate {
    /// Euler pole (unit vector); the plate rotates counter-clockwise about it.
    pub pole: V3,
    pub omega_rad_yr: f64,
}

impl Plate {
    /// Surface velocity at `x` (unit vector), m/yr.
    pub fn velocity(&self, x: V3, radius_m: f64) -> V3 {
        cross(self.pole, x).map(|c| c * self.omega_rad_yr * radius_m)
    }
}

/// What happened at a cell in the last tectonic step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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

pub struct Tectonics {
    pub plates: Vec<Plate>,
    pub plate: Vec<u16>,
    pub continental: Vec<bool>,
    /// Crust age in Myr (meaningful for oceanic crust).
    pub age_myr: Vec<f64>,
    pub boundary: Vec<Boundary>,
    /// Convergence speed at the boundary, m/yr.
    pub convergence_m_yr: Vec<f64>,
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
fn rotation(k: V3, theta: f64) -> [[f64; 3]; 3] {
    let (s, c) = theta.sin_cos();
    let t = 1.0 - c;
    let [x, y, z] = k;
    [
        [c + x * x * t, x * y * t - z * s, x * z * t + y * s],
        [y * x * t + z * s, c + y * y * t, y * z * t - x * s],
        [z * x * t - y * s, z * y * t + x * s, c + z * z * t],
    ]
}

fn apply(m: &[[f64; 3]; 3], v: V3) -> V3 {
    [0, 1, 2].map(|r| m[r][0] * v[0] + m[r][1] * v[1] + m[r][2] * v[2])
}

#[derive(Clone, Copy)]
struct Pick {
    src: u32,
    plate: u16,
    kind: Boundary,
    conv: f64,
    loser: u32,
}

impl Tectonics {
    pub fn new(mesh: &Mesh, elevation: &[f64], sea: f64, p: &TectonicParams, radius_m: f64, seed: u64) -> Self {
        let n = mesh.len();
        let mut rng = Rng::new(seed ^ 0x7ec7_0000_0000);
        let count = (p.plate_count.max(1) as usize).min(n).min(u16::MAX as usize);

        // Grow plates from random seeds; jittered costs give ragged outlines.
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

        let plates = (0..count)
            .map(|_| Plate {
                pole: rng.unit_vector(),
                omega_rad_yr: rng.range(p.plate_speed_min_cm_yr, p.plate_speed_max_cm_yr) / 100.0 / radius_m,
            })
            .collect();
        let continental: Vec<bool> = elevation.iter().map(|&h| h > sea + p.continental_shelf_m).collect();
        let age_myr = elevation
            .iter()
            .zip(&continental)
            .map(|(&h, &c)| {
                if c {
                    0.0
                } else {
                    (((sea + p.ridge_depth_m) - h).max(0.0) / p.subsidence_m_per_sqrt_myr.max(1e-9)).powi(2)
                }
            })
            .collect();
        Tectonics {
            plates,
            plate,
            continental,
            age_myr,
            boundary: vec![Boundary::Interior; n],
            convergence_m_yr: vec![0.0; n],
        }
    }

    /// Ocean-floor elevation for crust of the given age.
    pub fn ocean_floor(p: &TectonicParams, sea: f64, age_myr: f64) -> f64 {
        sea + (p.ridge_depth_m - p.subsidence_m_per_sqrt_myr * age_myr.max(0.0).sqrt()).max(p.max_ocean_depth_m)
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
        let inverse: Vec<[[f64; 3]; 3]> =
            self.plates.iter().map(|pl| rotation(pl.pole, -pl.omega_rad_yr * dt_yr)).collect();
        let (plate, cont, age, elev, plates) = (&self.plate, &self.continental, &self.age_myr, &*elevation, &self.plates);

        // For each cell, which plates' material arrives here, and who wins.
        let picks: Vec<Pick> = (0..n)
            .into_par_iter()
            .map(|i| {
                let x = mesh.pos[i];
                let mut winner: Option<(usize, usize)> = None;
                let mut runner: Option<(usize, usize)> = None;
                // More buoyant = continental, then younger.
                let better = |a: (usize, usize), b: (usize, usize)| {
                    (cont[a.1], -age[a.1]).partial_cmp(&(cont[b.1], -age[b.1])) == Some(Ordering::Greater)
                };
                for (k, inv) in inverse.iter().enumerate() {
                    let j = mesh.nearest(apply(inv, x), i as u32) as usize;
                    if plate[j] as usize != k {
                        continue;
                    }
                    let cand = (k, j);
                    match winner {
                        None => winner = Some(cand),
                        Some(w) if better(cand, w) => {
                            runner = winner;
                            winner = Some(cand);
                        }
                        Some(_) => {
                            if runner.is_none_or(|r| better(cand, r)) {
                                runner = Some(cand);
                            }
                        }
                    }
                }
                match (winner, runner) {
                    (None, _) => Pick { src: i as u32, plate: plate[i], kind: Boundary::Spreading, conv: 0.0, loser: u32::MAX },
                    (Some((k, j)), None) => Pick { src: j as u32, plate: k as u16, kind: Boundary::Interior, conv: 0.0, loser: u32::MAX },
                    (Some((k, j)), Some((kl, jl))) => {
                        let dv = sub(plates[k].velocity(x, radius_m), plates[kl].velocity(x, radius_m));
                        let kind = match (cont[j], cont[jl]) {
                            (true, true) => Boundary::Collision,
                            (true, false) => Boundary::Subduction,
                            _ => Boundary::IslandArc,
                        };
                        Pick { src: j as u32, plate: k as u16, kind, conv: length(dv), loser: jl as u32 }
                    }
                }
            })
            .collect();

        // Move crust.
        let dt_myr = dt_yr / 1e6;
        let new_ocean = Self::ocean_floor(p, sea, 0.0);
        let moved: Vec<(f64, f64, bool, f64)> = picks
            .par_iter()
            .map(|pk| {
                if pk.kind == Boundary::Spreading {
                    return (new_ocean, 0.0, false, 0.0);
                }
                let s = pk.src as usize;
                (elev[s], carried[s], cont[s], age[s] + dt_myr)
            })
            .collect();
        // A consumed continent's relief thickens the winner. It goes through
        // the uplift field so the plateau limit and isostasy apply to it.
        let consumed: Vec<f64> = picks
            .iter()
            .map(|pk| match pk.kind {
                Boundary::Collision => p.collision_thickening * (elev[pk.loser as usize] - sea).max(0.0) / dt_yr,
                _ => 0.0,
            })
            .collect();
        for (i, (pk, &(h, c, is_cont, a))) in picks.iter().zip(&moved).enumerate() {
            elevation[i] = h;
            carried[i] = c;
            self.continental[i] = is_cont;
            self.age_myr[i] = a;
            self.plate[i] = pk.plate;
            self.boundary[i] = pk.kind;
            self.convergence_m_yr[i] = pk.conv;
        }

        // Uplift from convergence, spread into belts.
        uplift.clear();
        uplift.extend(picks.iter().zip(&consumed).map(|(pk, &extra)| {
            extra
                + pk.conv
                    * match pk.kind {
                        Boundary::Collision => p.collision_uplift,
                        Boundary::Subduction => p.andean_uplift,
                        Boundary::IslandArc => p.island_arc_uplift,
                        _ => 0.0,
                    }
        }));
        crate::erosion::flexural_filter(mesh, uplift, p.orogen_width_passes, scratch);

        // Passive ocean floor subsides as it ages (keeping its sediment and
        // seamounts). Uplifted arcs can surface and become continental.
        for i in 0..n {
            if self.continental[i] {
                continue;
            }
            if uplift[i] <= 1e-6 {
                let a = self.age_myr[i];
                let sink = Self::ocean_floor(p, sea, a) - Self::ocean_floor(p, sea, (a - dt_myr).max(0.0));
                elevation[i] += sink;
            } else if elevation[i] > sea + p.arc_emergence_m {
                self.continental[i] = true;
            }
        }
    }

    /// Fraction of the surface covered by continental crust.
    pub fn continental_fraction(&self, mesh: &Mesh) -> f64 {
        let total: f64 = mesh.area.iter().sum();
        (0..mesh.len()).filter(|&i| self.continental[i]).map(|i| mesh.area[i]).sum::<f64>() / total
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::dot;

    #[test]
    fn rotation_is_orthonormal_and_moves_points() {
        let r = rotation([0.0, 0.0, 1.0], 0.1);
        let v = apply(&r, [1.0, 0.0, 0.0]);
        assert!((length(v) - 1.0).abs() < 1e-12);
        assert!((v[1] - 0.1f64.sin()).abs() < 1e-12);
        assert!(dot(v, [0.0, 0.0, 1.0]).abs() < 1e-12);
    }

    #[test]
    fn plates_cover_sphere_and_ridges_make_ocean() {
        let mesh = Mesh::icosphere(5);
        let p = TectonicParams { plate_count: 8, ..Default::default() };
        let mut elev: Vec<f64> = mesh.pos.iter().map(|q| if q[2] > 0.3 { 500.0 } else { -4000.0 }).collect();
        let mut t = Tectonics::new(&mesh, &elev, 0.0, &p, 6.371e6, 3);
        assert!(t.plate.iter().all(|&k| (k as usize) < t.plates.len()));
        let cont0 = t.continental_fraction(&mesh);

        let (mut carried, mut uplift, mut scratch) = (vec![0.0; mesh.len()], Vec::new(), Vec::new());
        let mut spread = 0;
        let mut converge = 0;
        for _ in 0..20 {
            t.step(&mesh, &p, 0.0, 6.371e6, 2e6, &mut elev, &mut carried, &mut uplift, &mut scratch);
            spread += t.boundary.iter().filter(|&&b| b == Boundary::Spreading).count();
            converge += t.boundary.iter().filter(|&&b| matches!(b, Boundary::Subduction | Boundary::Collision | Boundary::IslandArc)).count();
        }
        assert!(spread > 0, "no spreading ridges");
        assert!(converge > 0, "no convergent boundaries");
        assert!(uplift.iter().any(|&u| u > 0.0));
        // Continents drift but aren't destroyed wholesale.
        let cont1 = t.continental_fraction(&mesh);
        assert!(cont1 > 0.5 * cont0, "continents vanished: {cont0} -> {cont1}");
    }
}
