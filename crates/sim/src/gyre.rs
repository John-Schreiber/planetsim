//! Wind-driven ocean gyres (Stommel model) on a coarse copy of the mesh.
//!
//! The barotropic streamfunction ψ of the upper ocean satisfies
//!
//!   r ∇²ψ + β ∂ψ/∂x = curl(τ) / (ρ_w H),   ψ = 0 on coasts,
//!
//! with bottom friction r, the latitude gradient of Coriolis β = 2Ω cos φ / R,
//! wind stress τ = ρ_a C_d |U| U, and layer depth H. The β term pushes the
//! return flow into a narrow western boundary current (Gulf Stream,
//! Kuroshio) of width ≈ r / β. Velocity is u = −∂ψ/∂y, v = ∂ψ/∂x.
//!
//! Gyres are basin-scale, so this runs on a coarse icosphere and is
//! interpolated to the simulation mesh. Jacobi iteration, warm-started.

use crate::dmath::DetMath;
use rayon::prelude::*;

use crate::mesh::{Mesh, V3, dot, sub, tangent_frame};

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub struct GyreParams {
    pub rotation_hours: f64,
    pub radius_m: f64,
    /// Width of the western boundary current; sets friction r = β₀ · width.
    pub boundary_width_km: f64,
    /// Depth of the wind-driven layer.
    pub depth_m: f64,
    pub air_density: f64,
    pub water_density: f64,
    pub drag_coefficient: f64,
    /// Damping of each Jacobi update (0–1).
    pub relaxation: f64,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct GyreSolver {
    pub level: u32,
    coarse: Mesh,
    east: Vec<V3>,
    north: Vec<V3>,
    /// Least-squares gradient weights per neighbor: ∇f ≈ Σ w_j (f_j − f_i).
    grad_w: Vec<Vec<[f64; 2]>>,
    /// Coarse cell → nearest fine cell (for sampling land and wind).
    coarse_to_fine: Vec<u32>,
    /// Fine cell → coarse triangle and weights (for interpolating velocity).
    fine_to_coarse: Vec<([u32; 3], [f64; 3])>,
    /// Streamfunction, m²/s.
    pub psi: Vec<f64>,
}

impl GyreSolver {
    pub fn new(level: u32, fine: &Mesh, radius_m: f64) -> Self {
        let coarse = Mesh::icosphere(level);
        let n = coarse.len();
        let (east, north): (Vec<V3>, Vec<V3>) = coarse.pos.iter().map(|&p| tangent_frame(p)).unzip();
        let grad_w = (0..n)
            .map(|i| {
                let nb = coarse.neighbors(i);
                let d: Vec<[f64; 2]> = nb
                    .iter()
                    .map(|&j| {
                        let v = sub(coarse.pos[j as usize], coarse.pos[i]);
                        [dot(v, east[i]) * radius_m, dot(v, north[i]) * radius_m]
                    })
                    .collect();
                let (mut sxx, mut sxy, mut syy) = (0.0, 0.0, 0.0);
                for v in &d {
                    sxx += v[0] * v[0];
                    sxy += v[0] * v[1];
                    syy += v[1] * v[1];
                }
                let det = sxx * syy - sxy * sxy;
                d.iter()
                    .map(|v| {
                        if det.abs() < 1e-30 {
                            [0.0, 0.0]
                        } else {
                            [(syy * v[0] - sxy * v[1]) / det, (sxx * v[1] - sxy * v[0]) / det]
                        }
                    })
                    .collect()
            })
            .collect();
        let coarse_to_fine = coarse.pos.iter().map(|&p| fine.nearest_fast(p)).collect();
        let fine_to_coarse = fine
            .pos
            .par_iter()
            .map(|&p| {
                let (v, loc) = coarse.locate(p, coarse.hint(p));
                loc.unwrap_or(([v; 3], [1.0, 0.0, 0.0]))
            })
            .collect();
        GyreSolver { level, psi: vec![0.0; n], coarse, east, north, grad_w, coarse_to_fine, fine_to_coarse }
    }

    fn gradient(&self, i: usize, f: &[f64]) -> [f64; 2] {
        let mut g = [0.0; 2];
        for (&j, w) in self.coarse.neighbors(i).iter().zip(&self.grad_w[i]) {
            let df = f[j as usize] - f[i];
            g[0] += w[0] * df;
            g[1] += w[1] * df;
        }
        g
    }

    /// Solve for the gyres under `wind` (fine mesh, [east, north] m/s) and
    /// return the geostrophic surface velocity on each fine cell (zero on land).
    #[allow(clippy::too_many_arguments)]
    pub fn solve(
        &mut self,
        fine: &Mesh,
        fine_h: &[f64],
        sea: f64,
        wind: &[[f64; 2]],
        fine_east: &[V3],
        fine_north: &[V3],
        p: &GyreParams,
        iterations: usize,
    ) -> Vec<[f64; 2]> {
        let n = self.coarse.len();
        let r_m = p.radius_m;
        let omega = if p.rotation_hours.abs() > 1e-6 {
            2.0 * std::f64::consts::PI / (p.rotation_hours * 3600.0)
        } else {
            0.0
        };
        let beta0 = 2.0 * omega.abs() / r_m;
        let friction = beta0 * p.boundary_width_km * 1000.0;
        // Ratio of Voronoi edge length to spacing (near-equilateral mesh).
        const W: f64 = 0.577_350_269_189_625_8;

        let ocean: Vec<bool> = self.coarse_to_fine.iter().map(|&f| fine_h[f as usize] <= sea).collect();
        // Wind stress, rotated from the fine cell's frame to the coarse one.
        // Every coarse cell's stress, forcing and β on its own (in parallel).
        let tau: Vec<[f64; 2]> = (0..n)
            .into_par_iter()
            .map(|i| {
                let f = self.coarse_to_fine[i] as usize;
                let w3 = [0, 1, 2].map(|k| fine_east[f][k] * wind[f][0] + fine_north[f][k] * wind[f][1]);
                let u = [dot(w3, self.east[i]), dot(w3, self.north[i])];
                let s = p.air_density * p.drag_coefficient * u[0].hypot_d(u[1]);
                [s * u[0], s * u[1]]
            })
            .collect();
        let (tx, ty): (Vec<f64>, Vec<f64>) = tau.iter().map(|t| (t[0], t[1])).unzip();
        let forcing: Vec<f64> = (0..n)
            .into_par_iter()
            .map(|i| {
                if !ocean[i] {
                    return 0.0;
                }
                let curl = self.gradient(i, &ty)[0] - self.gradient(i, &tx)[1];
                curl / (p.water_density * p.depth_m)
            })
            .collect();
        let beta: Vec<f64> = (0..n)
            .into_par_iter()
            .map(|i| 2.0 * omega * self.coarse.pos[i][2].clamp(-1.0, 1.0).asin_d().cos_d() / r_m)
            .collect();

        for i in 0..n {
            if !ocean[i] {
                self.psi[i] = 0.0;
            }
        }
        // The operator is fixed for this solve: build it once as a sparse
        // matrix (per ocean cell: neighbour coefficients and the diagonal).
        // r ∇²ψ: Σ lap (ψ_j − ψ_i); β ∂ψ/∂x: Σ β w_x (ψ_j − ψ_i).
        let mut start = Vec::with_capacity(n + 1);
        let mut cols: Vec<u32> = Vec::with_capacity(n * 6);
        let mut coef: Vec<f64> = Vec::with_capacity(n * 6);
        let mut inv_diag = vec![0.0; n];
        for i in 0..n {
            start.push(cols.len());
            if !ocean[i] {
                continue;
            }
            let lap = friction * W / (self.coarse.area[i] * r_m * r_m);
            let mut diag = 0.0;
            for (&j, w) in self.coarse.neighbors(i).iter().zip(&self.grad_w[i]) {
                let c = lap + beta[i] * w[0];
                cols.push(j);
                coef.push(c);
                diag += c;
            }
            inv_diag[i] = if diag.abs() < 1e-30 { 0.0 } else { 1.0 / diag };
        }
        start.push(cols.len());
        // Gauss–Seidel in place, under-relaxed: converges about twice as fast
        // per sweep as Jacobi and needs no second buffer. Serial, in cell
        // order (the order is part of the result); it visits only the cells
        // it updates.
        let active: Vec<usize> = (0..n).filter(|&i| inv_diag[i] != 0.0).collect();
        let psi = &mut self.psi;
        for _ in 0..iterations {
            for &i in &active {
                let mut off = 0.0;
                for k in start[i]..start[i + 1] {
                    off += coef[k] * psi[cols[k] as usize];
                }
                let target = (off - forcing[i]) * inv_diag[i];
                psi[i] += p.relaxation * (target - psi[i]);
            }
        }

        // Velocity on coarse cells: u = −∂ψ/∂y, v = ∂ψ/∂x.
        let vel: Vec<V3> = (0..n)
            .into_par_iter()
            .map(|i| {
                if !ocean[i] {
                    return [0.0; 3];
                }
                let g = self.gradient(i, &self.psi);
                let (u, v) = (-g[1], g[0]);
                [0, 1, 2].map(|k| self.east[i][k] * u + self.north[i][k] * v)
            })
            .collect();
        (0..fine.len())
            .into_par_iter()
            .map(|f| {
                if fine_h[f] > sea {
                    return [0.0; 2];
                }
                let (t, w) = self.fine_to_coarse[f];
                let mut v3 = [0.0; 3];
                for k in 0..3 {
                    let c = vel[t[k] as usize];
                    for d in 0..3 {
                        v3[d] += w[k] * c[d];
                    }
                }
                [dot(v3, fine_east[f]), dot(v3, fine_north[f])]
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An ocean basin under westerlies (north) and trades (south) spins a
    /// subtropical gyre whose return flow is strongest on the western side.
    #[test]
    fn western_boundary_intensification() {
        let fine = Mesh::icosphere(5);
        let deg = |x: f64| x.to_radians();
        // A basin between 70°W and 10°W, 10°N–50°N.
        let h: Vec<f64> = fine
            .pos
            .iter()
            .map(|&q| {
                let (lon, lat) = crate::mesh::to_lon_lat(q);
                if lon > deg(-70.0) && lon < deg(-10.0) && lat > deg(10.0) && lat < deg(50.0) { -4000.0 } else { 500.0 }
            })
            .collect();
        let (fe, fn_): (Vec<V3>, Vec<V3>) = fine.pos.iter().map(|&q| tangent_frame(q)).unzip();
        let wind: Vec<[f64; 2]> = fine
            .pos
            .iter()
            .map(|&q| {
                let lat = q[2].asin_d().to_degrees();
                [-8.0 * (std::f64::consts::PI * (lat - 10.0) / 40.0).cos_d(), 0.0]
            })
            .collect();
        let p = GyreParams {
            rotation_hours: 24.0,
            radius_m: 6.371e6,
            boundary_width_km: 400.0,
            depth_m: 800.0,
            air_density: 1.2,
            water_density: 1025.0,
            drag_coefficient: 1.3e-3,
            relaxation: 0.8,
        };
        // Peak northward speed in the western vs eastern quarter at 20–40°N.
        let peak = |v: &[[f64; 2]], lo: f64, hi: f64| {
            (0..fine.len())
                .filter(|&i| {
                    let (lon, lat) = crate::mesh::to_lon_lat(fine.pos[i]);
                    h[i] < 0.0 && lon > deg(lo) && lon < deg(hi) && lat > deg(20.0) && lat < deg(40.0)
                })
                .map(|i| v[i][1].abs())
                .fold(0.0, f64::max)
        };
        let mut g = GyreSolver::new(5, &fine, p.radius_m);
        let v = g.solve(&fine, &h, 0.0, &wind, &fe, &fn_, &p, 4000);
        let (west, east) = (peak(&v, -70.0, -55.0), peak(&v, -25.0, -10.0));
        assert!(west > 0.0, "no gyre flow");
        assert!(west > 1.5 * east, "no western intensification: west {west:.4} east {east:.4}");

        // Retrograde spin flips β: the boundary current moves east.
        let retro = GyreParams { rotation_hours: -24.0, ..p };
        let mut g = GyreSolver::new(5, &fine, p.radius_m);
        let v = g.solve(&fine, &h, 0.0, &wind, &fe, &fn_, &retro, 4000);
        let (west, east) = (peak(&v, -70.0, -55.0), peak(&v, -25.0, -10.0));
        assert!(east > 1.5 * west, "retrograde should intensify east: west {west:.4} east {east:.4}");
    }
}
