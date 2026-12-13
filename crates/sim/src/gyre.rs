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
//! Gyres are basin-scale, so this runs on a coarse view of the climate's
//! space (`gyre_level`) and is interpolated back with the space's smooth
//! kernel. The Laplacian uses the true face lengths and sample distances,
//! so it holds on mixed levels. Gauss–Seidel, warm-started.

use crate::dmath::DetMath;
use rayon::prelude::*;

use crate::geom::{V3, dot, tangent_frame};
use sim_space::{CoarseView, Space, Stencils};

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
    pub level: u8,
    /// The coarse geometry: pure geometry of the fine space at `level`,
    /// rebuilt on first use after a load.
    #[serde(skip)]
    geo: Option<Box<GyreGeometry>>,
    /// Cached sparse operator for spread iterations across ticks (saved so
    /// mid-cycle snapshot loads replay bit-identically).
    #[serde(default)]
    op: Option<Box<GyreOperator>>,
    /// Streamfunction, m²/s (the warm start, saved).
    pub psi: Vec<f64>,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct GyreOperator {
    ocean: Vec<bool>,
    forcing: Vec<f64>,
    start: Vec<usize>,
    cols: Vec<u32>,
    coef: Vec<f64>,
    inv_diag: Vec<f64>,
    active: Vec<usize>,
}

#[derive(Clone)]
struct GyreGeometry {
    view: CoarseView,
    east: Vec<V3>,
    north: Vec<V3>,
    /// Least-squares gradient weights per neighbour, per metre:
    /// ∇f ≈ Σ w_j (f_j − f_i).
    grad_w: Vec<Vec<[f64; 2]>>,
    /// Coarse node → the fine leaf holding its sample (land and wind).
    coarse_to_fine: Vec<u32>,
    /// Fine leaf → coarse interpolation stencil (velocity).
    fine_to_coarse: Stencils,
}

impl GyreGeometry {
    fn new(level: u8, fine: &Space, radius_m: f64) -> Self {
        let view = fine.level_view(level);
        let coarse = view.space();
        let (east, north): (Vec<V3>, Vec<V3>) = coarse.samples().iter().map(|&p| tangent_frame(p)).unzip();
        let grad_w = (0..coarse.len())
            .map(|i| coarse.gradient_weights(i).into_iter().map(|w| [w[0] / radius_m, w[1] / radius_m]).collect())
            .collect();
        let coarse_to_fine = coarse.samples().iter().map(|&p| fine.locate(p) as u32).collect();
        let fine_to_coarse = Stencils::new(coarse, fine.samples());
        GyreGeometry { view, east, north, grad_w, coarse_to_fine, fine_to_coarse }
    }

    fn gradient(&self, i: usize, f: &[f64]) -> [f64; 2] {
        let mut g = [0.0; 2];
        for (j, w) in self.view.space().adjacent(i).zip(&self.grad_w[i]) {
            let df = f[j] - f[i];
            g[0] += w[0] * df;
            g[1] += w[1] * df;
        }
        g
    }
}

impl GyreSolver {
    pub fn new(level: u8, fine: &Space, radius_m: f64) -> Self {
        let geo = GyreGeometry::new(level, fine, radius_m);
        let n = geo.view.len();
        GyreSolver { level, geo: Some(Box::new(geo)), op: None, psi: vec![0.0; n] }
    }

    pub fn has_operator(&self) -> bool {
        self.op.is_some()
    }

    pub fn ensure_geo(&mut self, fine: &Space, radius_m: f64) {
        if self.geo.is_none() {
            self.geo = Some(Box::new(GyreGeometry::new(self.level, fine, radius_m)));
        }
    }

    /// Build the sparse Stommel operator and forcing for the current wind and
    /// coastline, and zero `psi` on land.
    #[allow(clippy::too_many_arguments)]
    pub fn prepare(
        &mut self,
        fine: &Space,
        fine_h: &[f64],
        sea: f64,
        wind: &[[f64; 2]],
        fine_east: &[V3],
        fine_north: &[V3],
        p: &GyreParams,
    ) {
        if self.geo.is_none() {
            self.geo = Some(Box::new(GyreGeometry::new(self.level, fine, p.radius_m)));
        }
        let geo = self.geo.as_deref().expect("built above");
        let coarse = geo.view.space();
        let n = coarse.len();
        let r_m = p.radius_m;
        let omega = if p.rotation_hours.abs() > 1e-6 {
            2.0 * std::f64::consts::PI / (p.rotation_hours * 3600.0)
        } else {
            0.0
        };
        let beta0 = 2.0 * omega.abs() / r_m;
        let friction = beta0 * p.boundary_width_km * 1000.0;

        let ocean: Vec<bool> = geo.coarse_to_fine.iter().map(|&f| fine_h[f as usize] <= sea).collect();
        let tau: Vec<[f64; 2]> = (0..n)
            .into_par_iter()
            .map(|i| {
                let f = geo.coarse_to_fine[i] as usize;
                let w3 = [0, 1, 2].map(|k| fine_east[f][k] * wind[f][0] + fine_north[f][k] * wind[f][1]);
                let u = [dot(w3, geo.east[i]), dot(w3, geo.north[i])];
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
                let curl = geo.gradient(i, &ty)[0] - geo.gradient(i, &tx)[1];
                curl / (p.water_density * p.depth_m)
            })
            .collect();
        let beta: Vec<f64> = (0..n)
            .into_par_iter()
            .map(|i| 2.0 * omega * coarse.sample_pos(i)[2].clamp(-1.0, 1.0).asin_d().cos_d() / r_m)
            .collect();

        for i in 0..n {
            if !ocean[i] {
                self.psi[i] = 0.0;
            }
        }
        let mut start = Vec::with_capacity(n + 1);
        let mut cols: Vec<u32> = Vec::with_capacity(n * 6);
        let mut coef: Vec<f64> = Vec::with_capacity(n * 6);
        let mut inv_diag = vec![0.0; n];
        for i in 0..n {
            start.push(cols.len());
            if !ocean[i] {
                continue;
            }
            let lap = friction / (coarse.area(i) * r_m * r_m);
            let mut diag = 0.0;
            for (nb, w) in coarse.neighbours(i).iter().zip(&geo.grad_w[i]) {
                let c = lap * nb.length / nb.dist + beta[i] * w[0];
                cols.push(nb.leaf);
                coef.push(c);
                diag += c;
            }
            inv_diag[i] = if diag.abs() < 1e-30 { 0.0 } else { 1.0 / diag };
        }
        start.push(cols.len());
        let active: Vec<usize> = (0..n).filter(|&i| inv_diag[i] != 0.0).collect();
        self.op = Some(Box::new(GyreOperator { ocean, forcing, start, cols, coef, inv_diag, active }));
    }

    /// Run `iterations` under-relaxed Gauss–Seidel sweeps on the cached operator.
    pub fn iterate(&mut self, relaxation: f64, iterations: usize) {
        let Some(op) = self.op.as_deref() else { return };
        let psi = &mut self.psi;
        debug_assert_eq!(psi.len(), op.ocean.len());
        for _ in 0..iterations {
            for &i in &op.active {
                let mut off = 0.0;
                for k in op.start[i]..op.start[i + 1] {
                    off += op.coef[k] * psi[op.cols[k] as usize];
                }
                let target = (off - op.forcing[i]) * op.inv_diag[i];
                psi[i] += relaxation * (target - psi[i]);
            }
        }
    }

    /// Geostrophic surface velocity on each fine cell (zero on land) from the
    /// current streamfunction `self.psi`.
    pub fn velocity(
        &self,
        fine: &Space,
        fine_h: &[f64],
        sea: f64,
        fine_east: &[V3],
        fine_north: &[V3],
    ) -> Vec<[f64; 2]> {
        let geo = self.geo.as_deref().expect("prepare called before velocity");
        let op = self.op.as_deref().expect("prepare called before velocity");
        let n = geo.view.len();
        let vel: Vec<V3> = (0..n)
            .into_par_iter()
            .map(|i| {
                if !op.ocean[i] {
                    return [0.0; 3];
                }
                let g = geo.gradient(i, &self.psi);
                let (u, v) = (-g[1], g[0]);
                [0, 1, 2].map(|k| geo.east[i][k] * u + geo.north[i][k] * v)
            })
            .collect();
        (0..fine.len())
            .into_par_iter()
            .map(|f| {
                if fine_h[f] > sea {
                    return [0.0; 2];
                }
                let v3 = geo.fine_to_coarse.apply_vec(f, &vel);
                [dot(v3, fine_east[f]), dot(v3, fine_north[f])]
            })
            .collect()
    }

    /// Solve for the gyres under `wind` (fine mesh, [east, north] m/s) and
    /// return the geostrophic surface velocity on each fine cell (zero on land).
    #[allow(clippy::too_many_arguments)]
    pub fn solve(
        &mut self,
        fine: &Space,
        fine_h: &[f64],
        sea: f64,
        wind: &[[f64; 2]],
        fine_east: &[V3],
        fine_north: &[V3],
        p: &GyreParams,
        iterations: usize,
    ) -> Vec<[f64; 2]> {
        self.prepare(fine, fine_h, sea, wind, fine_east, fine_north, p);
        self.iterate(p.relaxation, iterations);
        self.velocity(fine, fine_h, sea, fine_east, fine_north)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An ocean basin under westerlies (north) and trades (south) spins a
    /// subtropical gyre whose return flow is strongest on the western side.
    #[test]
    fn western_boundary_intensification() {
        let fine = crate::grid::uniform(5, 0);
        let deg = |x: f64| x.to_radians();
        // A basin between 70°W and 10°W, 10°N–50°N.
        let h: Vec<f64> = fine
            .samples()
            .iter()
            .map(|&q| {
                let (lon, lat) = crate::geom::to_lon_lat(q);
                if lon > deg(-70.0) && lon < deg(-10.0) && lat > deg(10.0) && lat < deg(50.0) { -4000.0 } else { 500.0 }
            })
            .collect();
        let (fe, fn_): (Vec<V3>, Vec<V3>) = fine.samples().iter().map(|&q| tangent_frame(q)).unzip();
        let wind: Vec<[f64; 2]> = fine
            .samples()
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
                    let (lon, lat) = crate::geom::to_lon_lat(fine.sample_pos(i));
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
