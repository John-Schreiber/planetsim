//! Player hand on life: culling, carrying/planting, igniting, and region
//! occupancy queries.

use super::Evolution;
use super::types::{Energy, Event, EventKind, EvolutionParams, Habitat};
use crate::dmath::DetMath;
use crate::geom::{V3, dot};

impl Evolution {
    /// Regions whose centres lie within `radius` (radians) of `center`, with
    /// weights from 1 at the centre to 0 at the edge. Always includes the
    /// nearest region, so a brush smaller than a region still does
    /// something.
    pub(super) fn regions_near(&self, center: V3, radius: f64) -> Vec<(usize, f64)> {
        let nearest = self.region_of(center);
        let cos_r = radius.min(std::f64::consts::PI).cos_d();
        let mut out: Vec<(usize, f64)> = (0..self.space.len())
            .filter_map(|r| {
                let c = dot(self.space.sample_pos(r), center);
                (c > cos_r).then(|| {
                    let x = c.clamp(-1.0, 1.0).acos_d() / radius.max(1e-9);
                    (r, 0.5 * (1.0 + (std::f64::consts::PI * x).cos_d()))
                })
            })
            .collect();
        // The region holding the centre takes the full effect, also when
        // its sample sits near the rim of the disc.
        match out.iter_mut().find(|e| e.0 == nearest) {
            Some(e) => e.1 = 1.0,
            None => out.push((nearest, 1.0)),
        }
        out
    }

    /// Thin out all life around `center` (radius in radians): each region
    /// loses up to `fraction` of every population, tapering to the brush
    /// edge. Returns the biomass removed (fraction of the planet at unit
    /// density). Lineages left too sparse go extinct on the next step.
    pub fn cull(&mut self, center: V3, radius: f64, fraction: f64) -> f64 {
        let regions = self.regions_near(center, radius);
        let before = self.totals_biomass();
        for li in 0..self.lineages.len() {
            let mut touched = false;
            for &(r, w) in &regions {
                let pop = &mut self.lineages[li].pop[r];
                if *pop > 0.0 {
                    *pop *= (1.0 - fraction * w).clamp(0.0, 1.0) as f32;
                    touched = true;
                }
            }
            if touched {
                self.recount(li);
            }
        }
        before - self.totals_biomass()
    }

    /// The player sets land within `radius` (radians) of `center` alight.
    /// Plants burn by how readily the place burns (none in air too thin
    /// for fire, little in wet forest), animals on land lose a third as
    /// much, and the fire glows for a while after. Returns the biomass
    /// lost.
    pub fn ignite(&mut self, p: &EvolutionParams, center: V3, radius: f64, o2: f64) -> f64 {
        let regions = self.regions_near(center, radius);
        let flame: Vec<(usize, f64)> = regions.iter().map(|&(r, w)| (r, w * self.flammability(p, r, o2))).collect();
        let before = self.totals_biomass();
        for li in 0..self.lineages.len() {
            let l = &self.lineages[li];
            if l.habitat != Habitat::Land {
                continue;
            }
            let share = if l.energy == Energy::Photo { 0.9 } else { 0.3 };
            let mut touched = false;
            for &(r, f) in &flame {
                let pop = &mut self.lineages[li].pop[r];
                if *pop > 0.0 && f > 0.0 {
                    *pop *= (1.0 - share * f).clamp(0.0, 1.0) as f32;
                    touched = true;
                }
            }
            if touched {
                self.recount(li);
            }
        }
        for &(r, f) in &flame {
            if self.env[r].land > 0.0 {
                self.ignited[r] = self.ignited[r].max(f);
                self.fire[r] = self.fire[r].max(f);
            }
        }
        before - self.totals_biomass()
    }

    /// The lineage most abundant at `center`: its tree node (stable while it
    /// lives) and name.
    pub fn lineage_at(&self, center: V3) -> Option<(u32, String)> {
        let r = self.region_of(center);
        self.lineages
            .iter()
            .filter(|l| l.pop[r] > 0.0)
            .max_by(|a, b| a.pop[r].total_cmp(&b.pop[r]))
            .map(|l| (l.node, l.name.clone()))
    }

    /// Plant the lineage at tree node `node` around `center` (radius in
    /// radians) at up to `density`, as if carried there. Whether it takes
    /// is up to the place: the next steps grow or starve it like any
    /// population. Returns its name, or None if it has died out.
    pub fn plant(&mut self, node: u32, center: V3, radius: f64, density: f32) -> Option<String> {
        let li = self.lineages.iter().position(|l| l.node == node)?;
        for (r, w) in self.regions_near(center, radius) {
            let pop = &mut self.lineages[li].pop[r];
            *pop = pop.max(density * w as f32);
        }
        self.recount(li);
        let name = self.lineages[li].name.clone();
        let text = format!("{name} carried to new ground");
        self.events.push(Event { time_myr: self.time_myr, kind: EventKind::Milestone, node: Some(node), text });
        Some(name)
    }

    /// The lineage with the most biomass in each region, if any.
    pub fn dominant(&self) -> Vec<Option<usize>> {
        (0..self.space.len())
            .map(|r| {
                let mut best: Option<(usize, f32)> = None;
                for (li, l) in self.lineages.iter().enumerate() {
                    if l.pop[r] > 0.0 && best.is_none_or(|b| l.pop[r] > b.1) {
                        best = Some((li, l.pop[r]));
                    }
                }
                best.map(|b| b.0)
            })
            .collect()
    }

    /// Total density per region.
    pub fn density(&self) -> Vec<f64> {
        let mut d = vec![0.0; self.space.len()];
        for l in &self.lineages {
            for (x, &y) in d.iter_mut().zip(&l.pop) {
                *x += y as f64;
            }
        }
        d
    }
}
