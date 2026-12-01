//! Run the climate on a coarser mesh than the terrain.
//!
//! Climate fields (temperature, rain, wind, currents) are smooth, so the
//! climate can run one or two icosphere levels coarser than the terrain at a
//! fraction of the cost. Terrain is averaged down to the climate mesh, the
//! climate runs there, and its fields are interpolated back to every terrain
//! cell. Temperature gets a lapse-rate correction for each cell's own
//! elevation, so a peak stays colder than the valley beside it.

use rayon::prelude::*;

use crate::climate::{Climate, ClimateParams};
use crate::mesh::{Mesh, V3, dot, tangent_frame};

/// Climate fields on the terrain mesh.
#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct ClimateFields {
    pub temperature_c: Vec<f64>,
    pub precip_m_yr: Vec<f64>,
    pub runoff_m_yr: Vec<f64>,
    pub vegetation: Vec<f64>,
    pub wind: Vec<[f64; 2]>,
    pub current: Vec<[f64; 2]>,
    pub gyre_current: Vec<[f64; 2]>,
    pub sst_anomaly: Vec<f64>,
    pub upwelling_k: Vec<f64>,
    pub dust_source_m_yr: Vec<f64>,
    pub dust_deposition_m_yr: Vec<f64>,
    pub global_mean_c: f64,
    pub itcz_deg: f64,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct ClimateGrid {
    pub mesh: Mesh,
    pub climate: Climate,
    // Fine ↔ climate mesh lookups: pure geometry, rebuilt on load
    // (`restore_geometry`).
    /// Fine cell → climate cell that averages it.
    #[serde(skip)]
    owner: Vec<u32>,
    /// Fine cell → climate triangle and weights for interpolation.
    #[serde(skip)]
    stencil: Vec<([u32; 3], [f64; 3])>,
    #[serde(skip)]
    fine_frame: Vec<(V3, V3)>,
    #[serde(skip)]
    coarse_frame: Vec<(V3, V3)>,
}

impl ClimateGrid {
    pub fn new(fine: &Mesh, level: u32) -> Self {
        let mesh = Mesh::icosphere(level.min(fine.level));
        let climate = Climate::new(&mesh);
        let mut grid =
            ClimateGrid { mesh, climate, owner: Vec::new(), stencil: Vec::new(), fine_frame: Vec::new(), coarse_frame: Vec::new() };
        grid.build_lookups(fine);
        grid
    }

    /// The fine ↔ climate mesh lookups.
    fn build_lookups(&mut self, fine: &Mesh) {
        let mesh = &self.mesh;
        self.owner = fine.pos.par_iter().map(|&p| mesh.nearest_fast(p)).collect();
        self.stencil = fine
            .pos
            .par_iter()
            .map(|&p| {
                let (v, loc) = mesh.locate(p, mesh.hint(p));
                loc.unwrap_or(([v; 3], [1.0, 0.0, 0.0]))
            })
            .collect();
        self.fine_frame = fine.pos.iter().map(|&p| tangent_frame(p)).collect();
        self.coarse_frame = mesh.pos.iter().map(|&p| tangent_frame(p)).collect();
    }

    /// Rebuild the geometry a snapshot leaves out.
    pub(crate) fn restore_geometry(&mut self, fine: &Mesh) {
        self.build_lookups(fine);
        self.climate.restore_geometry(&self.mesh);
    }

    /// Average a fine field onto the climate mesh (area-weighted).
    fn down_mean(&self, fine: &Mesh, f: &[f64]) -> Vec<f64> {
        let n = self.mesh.len();
        let (mut sum, mut w) = (vec![0.0; n], vec![0.0; n]);
        for (i, &o) in self.owner.iter().enumerate() {
            sum[o as usize] += f[i] * fine.area[i];
            w[o as usize] += fine.area[i];
        }
        (0..n).map(|c| if w[c] > 0.0 { sum[c] / w[c] } else { 0.0 }).collect()
    }

    /// Largest fine value in each climate cell.
    fn down_max(&self, f: &[f64]) -> Vec<f64> {
        let mut m = vec![0.0f64; self.mesh.len()];
        for (i, &o) in self.owner.iter().enumerate() {
            m[o as usize] = m[o as usize].max(f[i]);
        }
        m
    }

    fn up(&self, c: &[f64]) -> Vec<f64> {
        self.stencil.par_iter().map(|(t, w)| (0..3).map(|k| w[k] * c[t[k] as usize]).sum()).collect()
    }

    /// Interpolate a vector field (local east/north) through 3D.
    fn up_vec(&self, c: &[[f64; 2]]) -> Vec<[f64; 2]> {
        self.stencil
            .par_iter()
            .enumerate()
            .map(|(i, (t, w))| {
                let mut v = [0.0; 3];
                for k in 0..3 {
                    let j = t[k] as usize;
                    let (e, n) = self.coarse_frame[j];
                    for d in 0..3 {
                        v[d] += w[k] * (e[d] * c[j][0] + n[d] * c[j][1]);
                    }
                }
                let (e, n) = self.fine_frame[i];
                [dot(v, e), dot(v, n)]
            })
            .collect()
    }

    /// Run the climate on the coarse mesh and return fields on the fine one.
    #[allow(clippy::too_many_arguments)]
    pub fn update(
        &mut self,
        p: &ClimateParams,
        fine: &Mesh,
        h: &[f64],
        basin_depth: &[f64],
        sea: f64,
        radius_m: f64,
        iterations: usize,
    ) -> ClimateFields {
        let h_c = self.down_mean(fine, h);
        let basin_c = self.down_max(basin_depth);
        self.climate.update(p, &self.mesh, &h_c, sea, radius_m, iterations, Some(&basin_c));
        let c = &self.climate;

        // Lapse-rate correction from the climate cell's mean surface to each
        // fine cell's own surface.
        let surf_c: Vec<f64> = h_c.iter().map(|&x| x.max(sea)).collect();
        let surf_interp = self.up(&surf_c);
        let mut temperature_c = self.up(&c.temperature_c);
        temperature_c
            .par_iter_mut()
            .enumerate()
            .for_each(|(i, t)| *t -= p.lapse_k_per_km * (h[i].max(sea) - surf_interp[i]) / 1000.0);

        // Land-only fields are zero at sea; recompute runoff on the fine
        // mesh so coastlines are sharp.
        let precip_m_yr = self.up(&c.precip_m_yr);
        let mut vegetation = self.up(&c.vegetation);
        let runoff_m_yr: Vec<f64> = (0..fine.len())
            .into_par_iter()
            .map(|i| {
                if h[i] > sea {
                    precip_m_yr[i] * (1.0 - p.et_fraction(precip_m_yr[i], temperature_c[i], vegetation[i]))
                } else {
                    0.0
                }
            })
            .collect();
        vegetation.par_iter_mut().enumerate().for_each(|(i, v)| {
            if h[i] <= sea || temperature_c[i] < p.ice_temp_c {
                *v = 0.0;
            }
        });
        let ocean_only = |mut f: Vec<f64>| {
            f.par_iter_mut().enumerate().for_each(|(i, x)| {
                if h[i] > sea {
                    *x = 0.0;
                }
            });
            f
        };
        let land_only = |mut f: Vec<f64>| {
            f.par_iter_mut().enumerate().for_each(|(i, x)| {
                if h[i] <= sea {
                    *x = 0.0;
                }
            });
            f
        };
        let mut current = self.up_vec(&c.current);
        let mut gyre_current = self.up_vec(&c.gyre_current);
        for i in 0..fine.len() {
            if h[i] > sea {
                current[i] = [0.0; 2];
                gyre_current[i] = [0.0; 2];
            }
        }

        ClimateFields {
            temperature_c,
            precip_m_yr,
            runoff_m_yr,
            vegetation,
            wind: self.up_vec(&c.wind),
            current,
            gyre_current,
            sst_anomaly: ocean_only(self.up(&c.sst_anomaly)),
            upwelling_k: ocean_only(self.up(&c.upwelling_k)),
            dust_source_m_yr: land_only(self.up(&c.dust_source_m_yr)),
            dust_deposition_m_yr: self.up(&c.dust_deposition_m_yr),
            global_mean_c: c.global_mean_c,
            itcz_deg: c.itcz_deg,
        }
    }
}
