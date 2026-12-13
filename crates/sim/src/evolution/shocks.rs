//! Wildfires and impact shocks on life.

use super::Evolution;
use super::types::{
    Energy, EventKind, EvolutionParams, MULTICELL_MIN_LOG_KG,
    innov::{BURROWING, MULTICELLULAR, SPORES},
};
use crate::dmath::DetMath;
use crate::geom::V3;
use crate::traits::Effect;

/// How readily ground burns given fuel, 0–1: enough oxygen to catch (more
/// in oxygen-rich air), a dry climate, warmth, and no ice.
pub(super) fn flammability_of(p: &EvolutionParams, o2: f64, precip_m_yr: f64, temp_c: f64, ice: f64) -> f64 {
    use crate::noise::smoothstep;
    // Fires catch above the ignition level and burn more readily in
    // oxygen-rich air, up to twice as often.
    let catch = smoothstep(p.fire_ignite_o2_bar, p.fire_ignite_o2_bar + 0.06, o2);
    let rich = 1.0 + ((o2 - 0.21).max(0.0) / p.fire_scale_bar.max(1e-9)).min(1.0);
    let wet = precip_m_yr / p.fire_wet_m_yr.max(1e-9);
    let dry = 1.0 / (1.0 + wet * wet);
    let warm = smoothstep(-5.0, 15.0, temp_c);
    (catch * rich * dry * warm * (1.0 - ice)).clamp(0.0, 1.0)
}

/// A fire the player sets dies down e-fold over this long, Myr.
pub(super) const IGNITED_MYR: f64 = 1.0;

impl Evolution {
    /// How readily region `r` burns given fuel, 0–1: enough oxygen to
    /// catch (more in oxygen-rich air), a dry season, warmth, and no ice.
    pub(super) fn flammability(&self, p: &EvolutionParams, r: usize, o2: f64) -> f64 {
        let e = &self.env[r];
        flammability_of(p, o2, e.precip_m_yr, e.temp_c, e.ice)
    }

    /// Wildfire per leaf (`core:fire_regime`, port plan §3.9): each land
    /// leaf burns by its own dryness, warmth and ice with its region's fuel
    /// (land plant cover), the fire the player set there and the region's
    /// fire-makers; the region's fire activity becomes the area-weighted
    /// mean of its land leaves, so the life model reads what its leaves
    /// do. Regions without land keep [`Evolution::fires`]' value.
    pub(super) fn leaf_fires(&mut self, p: &EvolutionParams, env: &super::Environment) {
        let n = self.space.len();
        let mut makers = vec![0.0; n];
        for l in &self.lineages {
            if self.table().hooks(l.innov) & Effect::FireMaking.bit() != 0 {
                for (r, &x) in l.pop.iter().enumerate() {
                    makers[r] += x as f64;
                }
            }
        }
        let o2 = env.o2_bar;
        let leaves = env.space.len();
        let mut leaf = vec![0.0; leaves];
        let (mut sum, mut area) = (vec![0.0; n], vec![0.0; n]);
        for (i, out) in leaf.iter_mut().enumerate() {
            if env.elevation[i] <= env.sea {
                continue;
            }
            let r = self.owner[i] as usize;
            let flam = flammability_of(p, o2, env.precip_m_yr[i], env.temperature_c[i], env.ice_cover[i]);
            let kept = p.fire_use_burn * makers[r] / self.env[r].land.max(0.05) * flam * self.cover[r].max(0.1);
            let f = (self.cover[r] * flam + self.ignited[r] + kept).clamp(0.0, 1.0);
            *out = f;
            let a = env.space.area(i);
            sum[r] += a * f;
            area[r] += a;
        }
        let (mut burning, mut land) = (0.0, 0.0);
        for r in 0..n {
            if area[r] > 0.0 {
                self.fire[r] = sum[r] / area[r];
            }
            let a = self.area[r] * self.env[r].land;
            burning += self.fire[r] * a;
            land += a;
        }
        self.totals.fire = if land > 0.0 { burning / land } else { 0.0 };
        self.fire_leaf = leaf;
    }

    /// Wildfire activity per region, 0–1, and its land-area mean in
    /// `totals.fire`: fuel (land plant cover) times flammability, plus any
    /// fire the player set, which dies down over `dt_myr`. It is a picture
    /// of the land, not yet a force on it: the oxygen ceiling on land
    /// producers (`fire_o2_bar`) is still the only standing fire feedback.
    pub(super) fn fires(&mut self, p: &EvolutionParams, o2: f64, dt_myr: f64) {
        let fade = (-dt_myr / IGNITED_MYR).exp_d();
        // Fire-makers' density per region (of the land's area).
        let n = self.space.len();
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
        let mut local = vec![0.0f64; self.space.len()];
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

    /// Short-term impact-winter extinction pulse driven by peak airborne
    /// impact dust (`dust_kg_m2`, kg/m²). Because a dust winter lasts years—
    /// far shorter than a 100 kyr climate step—its bite on life runs here
    /// rather than as a climate swing. Photosynthetic surface producers,
    /// large bodies, and thermal specialists are hit hardest; vent
    /// chemotrophs, burrowers, spore/seed-formers, and thermal generalists
    /// survive best. Returns the share of global biomass lost.
    pub fn impact_winter(&mut self, p: &EvolutionParams, ip: &crate::impacts::ImpactParams, dust_kg_m2: f64) -> f64 {
        let severity = ip.winter_severity(dust_kg_m2);
        let base_kill = (ip.winter_kill * severity).clamp(0.0, 0.999);
        if base_kill <= 1e-6 {
            return 0.0;
        }
        let before = self.totals_biomass();
        if before <= 0.0 {
            return 0.0;
        }
        for li in 0..self.lineages.len() {
            let l = &self.lineages[li];
            let fold = self.fold(p, l);
            let has = |e: Effect| fold.has(e);
            let spared = if l.energy == Energy::Chemo {
                ip.vent_survival
            } else if !l.has(MULTICELLULAR) || has(Effect::Burrowing) || l.has(SPORES) {
                ip.microbe_survival
            } else {
                ip.microbe_survival * (l.size / MULTICELL_MIN_LOG_KG).clamp(0.0, 1.0)
            };
            let photo = if l.energy == Energy::Photo {
                let f = ip.winter_photo_factor.max(0.0);
                if l.has(SPORES) { 1.0 + 0.5 * (f - 1.0) } else { f }
            } else {
                1.0
            };
            let mut eff_tol = l.t_tol * fold.cold_tolerance;
            if has(Effect::ColdTolerance) {
                eff_tol *= p.antifreeze_tolerance;
            }
            if has(Effect::Endothermy) {
                eff_tol *= p.endotherm_tolerance;
            }
            let specialist = (p.reference_tolerance_k / eff_tol.max(1.0)).powf_d(ip.winter_specialist_exponent);
            let size = 1.0 + ip.impact_size_exponent * l.size.max(0.0);
            let exposure = (photo * specialist * size).max(0.0);
            let kill = ((1.0 - (1.0 - base_kill).powf_d(exposure)) * (1.0 - spared.clamp(0.0, 1.0))).clamp(0.0, 1.0);
            let l = &mut self.lineages[li];
            for pop in &mut l.pop {
                if *pop > 0.0 {
                    *pop *= (1.0 - kill) as f32;
                }
            }
            self.recount(li);
        }
        let lost = (1.0 - self.totals_biomass() / before).clamp(0.0, 1.0);
        if lost >= 0.1 {
            let text = format!("impact winter darkened the sky: {:.0} % of life lost", lost * 100.0);
            self.event(EventKind::Milestone, None, text);
        }
        lost
    }
}
