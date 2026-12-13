//! Circulation cells, prevailing winds, terrain blocking, and advection stencils.

use std::f64::consts::PI;

use rayon::prelude::*;

use crate::dmath::DetMath;
use crate::geom::{V3, dot, normalize, scale, sub};
use sim_space::{Space, Stencils};

use super::{Climate, ClimateParams};

/// Latitudes (degrees from the ITCZ) of the boundaries between circulation
/// cells, from 0 to 90. Even-numbered boundaries have rising air (wet: the
/// ITCZ, polar fronts). Odd-numbered ones have sinking air (dry: the
/// subtropical highs). Faster rotation gives narrower and more numerous
/// cells. Slow rotation gives a single cell per hemisphere.
pub fn cell_boundaries(p: &ClimateParams) -> Vec<f64> {
    let ratio = (p.rotation_hours.abs() / 24.0).max(1e-3).powf_d(p.hadley_rotation_exponent);
    let hadley = (p.hadley_width_ref_deg * ratio).min(90.0);
    let mut b = vec![0.0, hadley];
    let rest = 90.0 - hadley;
    let cell = p.extratropical_cell_ref_deg * ratio;
    if rest > 0.15 * cell {
        let extra = (rest / cell).round().max(1.0) as usize;
        for k in 1..=extra {
            b.push(hadley + rest * k as f64 / extra as f64);
        }
    }
    b
}

/// The rain factor of the circulation's belts at `s` degrees from the
/// ITCZ (0–90): rising air is wet (the ITCZ, polar fronts), sinking air
/// dry (subtropical highs, the poles). `bounds` are
/// [`cell_boundaries`]. The seasons (`seasons.rs`) read it at the ITCZ's
/// summer and winter positions.
pub(super) fn rain_belts(p: &ClimateParams, bounds: &[f64], s: f64) -> f64 {
    let ncell = bounds.len() - 1;
    let mut c = p.rain_base - p.polar_dryness * gauss(s, 90.0, 15.0);
    for (j, &bj) in bounds.iter().enumerate().take(ncell) {
        let width = (bounds[(j + 1).min(ncell)] - bounds[j.saturating_sub(1)]) / 2.0;
        c += match j {
            0 => p.rain_itcz * gauss(s, 0.0, p.rain_itcz_width_deg),
            _ if j % 2 == 0 => p.rain_front * gauss(s, bj - 0.15 * width, 0.42 * width),
            _ => -p.subsidence_dryness * gauss(s, bj, 0.27 * width),
        };
    }
    c.max(p.rain_floor)
}

pub(super) fn gauss(x: f64, mu: f64, w: f64) -> f64 {
    let d = (x - mu) / w;
    (-d * d).exp_d()
}

/// Where each cell's air or water was one time step ago: the interpolation
/// stencil at the upstream point. Winds and currents are fixed within a
/// climate update, so this is traced once and reused by every iteration
/// (the main cost of semi-Lagrangian advection).
pub(super) fn upstream_stencil(space: &Space, east: &[V3], north: &[V3], vel: &[[f64; 2]], dt: f64, radius_m: f64) -> Stencils {
    let points: Vec<V3> = (0..space.len())
        .into_par_iter()
        .map(|i| {
            let v3 = [0, 1, 2].map(|k| east[i][k] * vel[i][0] + north[i][k] * vel[i][1]);
            normalize(sub(space.sample_pos(i), scale(v3, dt / radius_m)))
        })
        .collect();
    Stencils::new(space, &points)
}

impl Climate {
    /// Least-squares surface gradient in the local east/north plane (the
    /// sample's frame), and the
    /// RMS relief to neighbors.
    pub(super) fn terrain(&mut self, space: &Space, h: &[f64], sea: f64, radius_m: f64) {
        let surf: Vec<f64> = h.iter().map(|&x| x.max(sea)).collect();
        self.grad.par_iter_mut().zip(self.relief_m.par_iter_mut()).enumerate().for_each(|(i, (g, rel))| {
            let d = space.gradient(i, &surf);
            *g = [d[0] / radius_m, d[1] / radius_m];
            let nb = space.neighbours(i);
            let ss: f64 = nb.iter().map(|n| (surf[n.leaf as usize] - surf[i]).powi(2)).sum();
            *rel = (ss / nb.len() as f64).sqrt();
        });
    }

    /// Prevailing winds and rain factor from the circulation cells, then the
    /// terrain's effect on the wind, then the upslope component.
    pub(super) fn circulation(&mut self, p: &ClimateParams, space: &Space, h: &[f64], sea: f64) {
        let bounds = cell_boundaries(p);
        let ncell = bounds.len() - 1;
        // Coriolis turns equatorward surface flow westward (easterlies) and
        // poleward flow eastward (westerlies). Retrograde spin flips this.
        let spin = if p.rotation_hours < 0.0 { -1.0 } else { 1.0 };
        let itcz = self.itcz_deg;
        let (lat, grad, relief) = (&self.lat_deg, &self.grad, &self.relief_m);
        self.wind
            .par_iter_mut()
            .zip(self.circulation.par_iter_mut())
            .zip(self.blocking.par_iter_mut())
            .enumerate()
            .for_each(|(i, ((w, circ), blocked))| {
                let rel = lat[i] - itcz;
                let sgn = if rel >= 0.0 { 1.0 } else { -1.0 };
                let s = rel.abs().min(90.0);
                let k = (0..ncell).find(|&k| s < bounds[k + 1]).unwrap_or(ncell - 1);
                let (lo, hi) = (bounds[k], bounds[k + 1]);
                let t = ((s - lo) / (hi - lo)).clamp(0.0, 1.0);
                // Surface air flows toward the cell's rising boundary, which is
                // its even-numbered edge.
                let poleward = k % 2 == 1;
                let merid = (PI * t).sin_d() * p.meridional_m_s * if poleward { sgn } else { -sgn };
                let zonal = if k == 0 {
                    let onset = p.doldrums.clamp(0.0, 1.0).asin_d() / PI;
                    p.trade_wind_m_s * (PI * (onset + (1.0 - onset) * t)).sin_d()
                } else if poleward {
                    p.westerly_m_s * (PI * t).sin_d()
                } else {
                    p.polar_easterly_m_s * (PI * t).sin_d()
                };
                let (mut u, mut v) = (spin * if poleward { zonal } else { -zonal }, merid);

                // Terrain: flow that can't climb a range (Froude < 1) is turned
                // along it. Rough and land surfaces slow it.
                let height = (h[i] - sea).max(0.0);
                let g = grad[i];
                let gl = (g[0] * g[0] + g[1] * g[1]).sqrt();
                *blocked = 0.0;
                if height > 0.0 && gl > 1e-9 {
                    let speed = (u * u + v * v).sqrt();
                    let froude = speed / (p.static_stability_per_s * height);
                    let b = (1.0 - froude).clamp(0.0, 1.0);
                    let (nx, ny) = (g[0] / gl, g[1] / gl);
                    let into = u * nx + v * ny;
                    if into > 0.0 {
                        u -= b * into * nx;
                        v -= b * into * ny;
                    }
                    *blocked = b;
                }
                let land = if h[i] > sea { 1.0 } else { 0.0 };
                let drag = 1.0 / (1.0 + land * p.land_drag + p.roughness_drag_per_km * relief[i] / 1000.0);
                *w = [u * drag, v * drag];

                *circ = rain_belts(p, &bounds, s);
            });

        self.smooth_wind(space, p.wind_smoothing_passes);

        let (wind, grad) = (&self.wind, &self.grad);
        self.upslope_m_s
            .par_iter_mut()
            .enumerate()
            .for_each(|(i, up)| *up = wind[i][0] * grad[i][0] + wind[i][1] * grad[i][1]);
        space.smooth(&mut self.upslope_m_s, p.orographic_smoothing_passes);
    }

    /// Average wind vectors with neighbors (in 3D, then back to east/north).
    fn smooth_wind(&mut self, space: &Space, passes: u32) {
        let (east, north) = (&self.east, &self.north);
        for _ in 0..passes {
            let to3 = |i: usize, w: [f64; 2]| [0, 1, 2].map(|k| east[i][k] * w[0] + north[i][k] * w[1]);
            let src = &self.wind;
            let next: Vec<[f64; 2]> = (0..space.len())
                .into_par_iter()
                .map(|i| {
                    let nb = space.neighbours(i);
                    let mut acc = to3(i, src[i]).map(|x| 0.5 * x);
                    for n in nb {
                        let j = n.leaf as usize;
                        let v = to3(j, src[j]);
                        for k in 0..3 {
                            acc[k] += 0.5 * v[k] / nb.len() as f64;
                        }
                    }
                    [dot(acc, east[i]), dot(acc, north[i])]
                })
                .collect();
            self.wind = next;
        }
    }
}
