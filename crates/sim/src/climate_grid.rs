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

    /// A climate field at fine cell `i` (its triangle's weights).
    #[inline]
    fn up_at(&self, i: usize, c: &[f64]) -> f64 {
        let (t, w) = &self.stencil[i];
        (0..3).map(|k| w[k] * c[t[k] as usize]).sum()
    }

    /// A vector field (local east/north) at fine cell `i`, interpolated
    /// through 3D.
    #[inline]
    fn up_vec_at(&self, i: usize, c: &[[f64; 2]]) -> [f64; 2] {
        let (t, w) = &self.stencil[i];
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

        // Back to the fine mesh in one parallel pass (each output was its
        // own pass, and with this little work per cell the passes' start-up
        // was most of the time). Every value is the same expression as
        // before, per cell, so the results are bit-identical.
        let n = fine.len();
        let mut temperature_c = vec![0.0; n];
        let mut precip_m_yr = vec![0.0; n];
        let mut runoff_m_yr = vec![0.0; n];
        let mut vegetation = vec![0.0; n];
        let mut wind = vec![[0.0; 2]; n];
        let mut current = vec![[0.0; 2]; n];
        let mut gyre_current = vec![[0.0; 2]; n];
        let mut sst_anomaly = vec![0.0; n];
        let mut upwelling_k = vec![0.0; n];
        let mut dust_source_m_yr = vec![0.0; n];
        let mut dust_deposition_m_yr = vec![0.0; n];
        let surf_c: Vec<f64> = h_c.iter().map(|&x| x.max(sea)).collect();
        // Nested tuple groups keep every zip small (avoiding Rayon's 12-tuple
        // arity limit) while staying in one zero-copy parallel pass.
        (
            (
                temperature_c.par_iter_mut(),
                precip_m_yr.par_iter_mut(),
                runoff_m_yr.par_iter_mut(),
                vegetation.par_iter_mut(),
            )
                .into_par_iter(),
            (wind.par_iter_mut(), current.par_iter_mut(), gyre_current.par_iter_mut()).into_par_iter(),
            (
                sst_anomaly.par_iter_mut(),
                upwelling_k.par_iter_mut(),
                dust_source_m_yr.par_iter_mut(),
                dust_deposition_m_yr.par_iter_mut(),
            )
                .into_par_iter(),
        )
            .into_par_iter()
            .enumerate()
            .for_each(|(i, ((temp, precip, runoff, veg), (wind, cur, gyre), (sst, upw, dsrc, ddep)))| {
                let land = h[i] > sea;
                // Lapse-rate correction from the climate cell's mean surface
                // to the fine cell's own surface.
                *temp = self.up_at(i, &c.temperature_c);
                *temp -= p.lapse_k_per_km * (h[i].max(sea) - self.up_at(i, &surf_c)) / 1000.0;
                // Land-only fields are zero at sea; runoff is recomputed on
                // the fine mesh so coastlines are sharp.
                *precip = self.up_at(i, &c.precip_m_yr);
                let v = self.up_at(i, &c.vegetation);
                *runoff = if land { *precip * (1.0 - p.et_fraction(*precip, *temp, v)) } else { 0.0 };
                *veg = if h[i] <= sea || *temp < p.ice_temp_c { 0.0 } else { v };
                *wind = self.up_vec_at(i, &c.wind);
                *cur = if land { [0.0; 2] } else { self.up_vec_at(i, &c.current) };
                *gyre = if land { [0.0; 2] } else { self.up_vec_at(i, &c.gyre_current) };
                *sst = if land { 0.0 } else { self.up_at(i, &c.sst_anomaly) };
                *upw = if land { 0.0 } else { self.up_at(i, &c.upwelling_k) };
                *dsrc = if h[i] <= sea { 0.0 } else { self.up_at(i, &c.dust_source_m_yr) };
                *ddep = self.up_at(i, &c.dust_deposition_m_yr);
            });

        ClimateFields {
            temperature_c,
            precip_m_yr,
            runoff_m_yr,
            vegetation,
            wind,
            current,
            gyre_current,
            sst_anomaly,
            upwelling_k,
            dust_source_m_yr,
            dust_deposition_m_yr,
            global_mean_c: c.global_mean_c,
            itcz_deg: c.itcz_deg,
        }
    }
}
