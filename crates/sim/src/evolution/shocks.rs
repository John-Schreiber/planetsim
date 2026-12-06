//! Wildfires and impact shocks on life.

use super::Evolution;
use super::types::{
    Energy, EventKind, EvolutionParams, MULTICELL_MIN_LOG_KG,
    innov::{BURROWING, MULTICELLULAR, SPORES},
};
use crate::dmath::DetMath;
use crate::mesh::V3;
use crate::traits::Effect;

/// A fire the player sets dies down e-fold over this long, Myr.
pub(super) const IGNITED_MYR: f64 = 1.0;

impl Evolution {
    /// How readily region `r` burns given fuel, 0–1: enough oxygen to
    /// catch (more in oxygen-rich air), a dry season, warmth, and no ice.
    pub(super) fn flammability(&self, p: &EvolutionParams, r: usize, o2: f64) -> f64 {
        use crate::noise::smoothstep;
        // Fires catch above the ignition level and burn more readily in
        // oxygen-rich air, up to twice as often.
        let catch = smoothstep(p.fire_ignite_o2_bar, p.fire_ignite_o2_bar + 0.06, o2);
        let rich = 1.0 + ((o2 - 0.21).max(0.0) / p.fire_scale_bar.max(1e-9)).min(1.0);
        let e = &self.env[r];
        let wet = e.precip_m_yr / p.fire_wet_m_yr.max(1e-9);
        let dry = 1.0 / (1.0 + wet * wet);
        let warm = smoothstep(-5.0, 15.0, e.temp_c);
        (catch * rich * dry * warm * (1.0 - e.ice)).clamp(0.0, 1.0)
    }

    /// Wildfire activity per region, 0–1, and its land-area mean in
    /// `totals.fire`: fuel (land plant cover) times flammability, plus any
    /// fire the player set, which dies down over `dt_myr`. It is a picture
    /// of the land, not yet a force on it: the oxygen ceiling on land
    /// producers (`fire_o2_bar`) is still the only standing fire feedback.
    pub(super) fn fires(&mut self, p: &EvolutionParams, o2: f64, dt_myr: f64) {
        let fade = (-dt_myr / IGNITED_MYR).exp_d();
        // Fire-makers' density per region (of the land's area).
        let n = self.mesh.len();
        let mut makers = vec![0.0; n];
        for l in &self.lineages {
            if self.table().hooks(l.innov) & Effect::FireMaking.bit() != 0 {
                for (r, &x) in l.pop.iter().enumerate() {
                    makers[r] += x as f64;
                }
            }
        }
        let (mut burning, mut land) = (0.0, 0.0);
        for r in 0..n {
            self.ignited[r] *= fade;
            let flam = self.flammability(p, r, o2);
            // Fire-makers set fires where there is fuel to carry them.
            let kept = p.fire_use_burn * makers[r] / self.env[r].land.max(0.05) * flam * self.cover[r].max(0.1);
            let f = (self.cover[r] * flam + self.ignited[r] + kept).clamp(0.0, 1.0);
            self.fire[r] = f;
            let a = self.area[r] * self.env[r].land;
            burning += f * a;
            land += a;
        }
        self.totals.fire = if land > 0.0 { burning / land } else { 0.0 };
    }

    /// An impact's toll on life, at once (the years of fire, darkness and
    /// cold that follow are far shorter than a step). Near the strike,
    /// `p.local_kill` of everything out to `local_radius` (radians),
    /// tapering; everywhere, `p.global_kill` of exposed life by impactor
    /// size, spared in part for vent chemotrophs and single-celled life.
    /// Returns the share of biomass lost (logged as an event from 10 %).
    /// Lineages left too sparse die out on the next step, and a large
    /// enough loss is a mass extinction there, as with any other cause.
    pub fn impact(&mut self, center: V3, diameter_km: f64, comet: bool, local_radius: f64, p: &crate::impacts::ImpactParams) -> f64 {
        let (local_kill, global_kill) = (p.local_kill, p.global_kill(diameter_km));
        let before = self.totals_biomass();
        if before <= 0.0 {
            return 0.0;
        }
        let near = self.regions_near(center, local_radius);
        let mut local = vec![0.0f64; self.mesh.len()];
        for &(r, w) in &near {
            local[r] = local_kill * w;
        }
        for li in 0..self.lineages.len() {
            let l = &self.lineages[li];
            let spared = if l.energy == Energy::Chemo {
                p.vent_survival
            } else if !l.has(MULTICELLULAR) {
                p.microbe_survival
            } else if l.has(BURROWING) || l.has(SPORES) {
                // Underground, or waiting it out as spores and seeds.
                p.microbe_survival
            } else {
                // Small bodies find refuges and need little food: from none
                // at 1 kg to microbes' odds at the smallest many-celled size.
                p.microbe_survival * (l.size / MULTICELL_MIN_LOG_KG).clamp(0.0, 1.0)
            };
            // Big bodies starve first when the light goes (bigger than 1 kg:
            // the survival odds shrink by `impact_size_exponent` per order).
            let exposure = 1.0 + p.impact_size_exponent * l.size.max(0.0);
            let global = (1.0 - (1.0 - global_kill).powf_d(exposure)) * (1.0 - spared.clamp(0.0, 1.0));
            let l = &mut self.lineages[li];
            for (r, pop) in l.pop.iter_mut().enumerate() {
                if *pop > 0.0 {
                    let kill = global.max(local[r]).clamp(0.0, 1.0);
                    *pop *= (1.0 - kill) as f32;
                }
            }
            self.recount(li);
        }
        let lost = 1.0 - self.totals_biomass() / before;
        if lost >= 0.1 {
            let body = if comet { "comet" } else { "asteroid" };
            let text = format!("a {diameter_km:.0} km {body} struck: {:.0} % of all life lost", lost * 100.0);
            self.event(EventKind::Milestone, None, text);
        }
        lost
    }
}
