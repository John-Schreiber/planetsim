//! Player and forecast world-modification tools: strikes, crustal reshaping,
//! wildfire ignition, mantle plumes, and reseeding.

use crate::fields::H;
use super::World;
use crate::dmath::DetMath;
use crate::impacts;
use crate::rng::Rng;

impl World {
    /// Replace the hidden random streams (impacts, evolution). Forecast
    /// branches use this so none of them follows the real timeline.
    pub fn reseed(&mut self, seed: u64) {
        self.rng = Rng::new(seed ^ 0x1a9_ac75);
        self.life.reseed(seed);
    }

    /// Queue an impact for the next step: a random place if `pos` is None.
    pub fn strike(&mut self, pos: Option<crate::geom::V3>, diameter_km: f64, comet: bool) {
        let pos = pos.unwrap_or_else(|| self.rng.unit_vector());
        let pressure = self.params.climate.surface_pressure_bar();
        self.pending_impacts.push(impacts::impact(&self.params.impacts, pos, diameter_km, comet, self.time_yr, pressure));
    }

    /// The player's hand on the crust: raise (`dh_m` > 0) or lower the ground
    /// around `center` by up to `dh_m`, tapering smoothly to nothing at
    /// `radius_m`. The crust thickens or thins by the amount that floats at
    /// the new height, so isostasy holds the change instead of undoing it;
    /// erosion and the plates take it from there. Returns the cells touched.
    pub fn reshape(&mut self, center: crate::geom::V3, radius_m: f64, dh_m: f64) -> usize {
        let tp = &self.params.tectonics;
        let sea = self.params.sea_level_m;
        let reach = (radius_m / self.params.radius_m).min(std::f64::consts::PI);
        let cos_reach = reach.cos_d();
        let mut touched = 0;
        for (i, &q) in self.space.samples().iter().enumerate() {
            let c = crate::geom::dot(q, center);
            if c <= cos_reach {
                continue;
            }
            let x = c.clamp(-1.0, 1.0).acos_d() / reach;
            // Smooth bump: 1 at the centre, flat-topped, 0 with zero slope at the edge.
            let w = 0.5 * (1.0 + (std::f64::consts::PI * x).cos_d());
            let cont = self.plates.continental[i];
            let h = self.fields.values(H.elevation)[i];
            let dh = dh_m * w;
            let dt = tp.thickness_for(h + dh, cont, sea) - tp.thickness_for(h, cont, sea);
            self.plates.thickness_m[i] = (self.plates.thickness_m[i] + dt).max(0.0);
            self.fields.values_mut(H.elevation)[i] = h + dh;
            touched += 1;
        }
        touched
    }

    /// Set the land within `radius` (radians) of `pos` alight
    /// (`Evolution::ignite`). Returns the biomass lost.
    pub fn ignite(&mut self, pos: crate::geom::V3, radius: f64) -> f64 {
        let o2 = self.params.climate.o2_bar.get();
        self.life.ignite(&self.params.evolution, pos, radius, o2)
    }

    /// Start a mantle plume (a hotspot) under `pos`: a swell, a burst of
    /// flood basalt from its head, then a long-lived volcanic track as the
    /// plate slides over it. Takes effect at the next plate step.
    pub fn add_plume(&mut self, pos: crate::geom::V3, strength: f64) {
        let tp = &self.params.tectonics;
        let side = if pos[2].abs() < 0.9 { [0.0, 0.0, 1.0] } else { [1.0, 0.0, 0.0] };
        let drift_axis = crate::geom::normalize(crate::geom::cross(pos, side));
        self.plates.plumes.push(crate::tectonics::Plume {
            pos: crate::geom::normalize(pos),
            age_myr: 0.0,
            lifetime_myr: tp.plume_lifetime_myr,
            strength,
            drift_axis,
        });
    }
}
