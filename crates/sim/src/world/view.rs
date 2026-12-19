//! Read-only inspection, rules snapshot, trait/body-plan bridge, and stats
//! façade consumed by `app` and `rules`.

use crate::fields::H;
use super::World;

/// A species present at an inspected cell (most abundant first).
#[derive(Clone, Debug)]
pub struct InspectedSpecies {
    pub node: u32,
    pub name: String,
    pub description: String,
    pub habitat: crate::evolution::Habitat,
    pub pop: f32,
    pub share: f32,
    pub genus_name: String,
    pub genus_etymology: String,
    /// The kind is an order: species it holds in this region, and a few
    /// drawn from its statistics here (`Evolution::species_draw`).
    pub order_name: String,
    pub species_here: u32,
    pub drawn: Vec<String>,
}

/// Structured summary of a single space cell for UI inspection panels and status lines.
#[derive(Clone, Debug)]
pub struct CellInspection {
    pub cell: usize,
    pub pos: crate::geom::V3,
    /// Height relative to sea level, m (negative = sea depth).
    pub elevation_m: f64,
    pub is_land: bool,
    pub temperature_c: f64,
    pub precip_m_yr: f64,
    pub vegetation: f64,
    pub soil_fertility: f64,
    pub sea_fertility: f64,
    pub ground_description: String,
    pub region: usize,
    pub era: String,
    pub species: Vec<InspectedSpecies>,
}

/// Planet-wide scalars needed by the game rules (`rules::World`) and automatic pace.
#[derive(Clone, Copy, Debug, Default)]
pub struct RulesWorldSnapshot {
    pub myr: f64,
    pub biomass: f64,
    pub alive: usize,
    /// Distinct ways of life and species (`LifeTotals`).
    pub ways: usize,
    pub complex: usize,
    pub temperature_c: f64,
    pub o2_bar: f64,
    pub co2_ppm: f64,
    pub land_biomass: f64,
    pub fire: f64,
    pub tool_users: f64,
    pub oxygenic_share: f64,
    pub multicellular_share: f64,
    pub flight_share: f64,
    pub land_share: f64,
    pub tool_user_share: f64,
    pub reached_milestones: usize,
}

#[derive(Clone, Copy, Debug)]
pub struct Stats {
    pub land_fraction: f64,
    pub continental_fraction: f64,
    pub max_elevation_m: f64,
    pub mean_land_elevation_m: f64,
    pub lake_fraction_of_land: f64,
    pub global_mean_temp_c: f64,
    pub mean_land_precip_m_yr: f64,
    pub itcz_deg: f64,
    pub sea_level_m: f64,
}

impl World {
    /// Structured summary of space cell `cell` (climate, ground, and local
    /// species sorted most abundant first).
    pub fn inspect_cell(&self, cell: usize) -> CellInspection {
        let sea = self.params.sea_level_m;
        let elevation_m = self.fields.values(H.elevation)[cell] - sea;
        let is_land = elevation_m >= 0.0;
        let c = &self.climate;
        let temperature_c = c.temperature_c.get(cell).copied().unwrap_or(f64::NAN);
        let precip_m_yr = c.precip_m_yr.get(cell).copied().unwrap_or(0.0);
        let vegetation = c.vegetation.get(cell).copied().unwrap_or(0.0);
        let soil_fertility = self.fields.values(H.soil_fertility).get(cell).copied().unwrap_or(0.0);
        let sea_fertility = self.fields.values(H.sea_fertility).get(cell).copied().unwrap_or(0.0);
        let ground_description = if is_land { crate::ground::describe(self, cell) } else { String::new() };
        let life = &self.life;
        let region = life.owner.get(cell).copied().unwrap_or(0) as usize;
        let mut here: Vec<(usize, f32)> = life
            .lineages
            .iter()
            .enumerate()
            .filter(|(_, l)| l.pop.get(region).copied().unwrap_or(0.0) > 0.0)
            .map(|(k, l)| (k, l.pop[region]))
            .collect();
        here.sort_by(|a, b| b.1.total_cmp(&a.1));
        let total: f32 = here.iter().map(|x| x.1).sum::<f32>().max(1e-9);
        let species = here
            .into_iter()
            .map(|(k, pop)| {
                let l = &life.lineages[k];
                let (genus_name, genus_etymology) = life
                    .taxa
                    .get(l.genus as usize)
                    .map(|t| (t.name.clone(), t.etymology.clone()))
                    .unwrap_or_default();
                InspectedSpecies {
                    node: l.node,
                    name: l.name.clone(),
                    description: life.describe(l),
                    habitat: l.habitat,
                    pop,
                    share: pop / total,
                    genus_name,
                    genus_etymology,
                    order_name: life.taxa[life.taxon_at(l.genus, crate::evolution::Rank::Order) as usize].name.clone(),
                    species_here: life.species_in(k, region, &self.params.evolution) as u32,
                    drawn: (1..4).filter_map(|rank| life.species_draw(k, region, rank, &self.params.evolution)).map(|d| d.name).collect(),
                }
            })
            .collect();
        CellInspection {
            cell,
            pos: self.space.sample_pos(cell),
            elevation_m,
            is_land,
            temperature_c,
            precip_m_yr,
            vegetation,
            soil_fertility,
            sea_fertility,
            ground_description,
            region,
            era: life.current_era().name,
            species,
        }
    }

    /// Inspect the cell nearest unit direction `pos`.
    pub fn inspect_pos(&self, pos: crate::geom::V3) -> CellInspection {
        self.inspect_cell(self.space.locate(pos))
    }

    /// Planet-wide scalars for game rules (`rules::World`) and automatic pace.
    pub fn rules_world_snapshot(&self) -> RulesWorldSnapshot {
        use crate::evolution::innov::{FLIGHT, MULTICELLULAR};
        use crate::traits::bit;
        let life = &self.life;
        let t = life.totals;
        let multi = bit(MULTICELLULAR);
        let flight = bit(FLIGHT);
        let (mut complex, mut multi_bio, mut flight_bio) = (0usize, 0.0f64, 0.0f64);
        for l in &life.lineages {
            if l.innov & multi != 0 {
                if l.biomass > 0.0 {
                    complex += 1;
                }
                multi_bio += l.biomass;
            }
            if l.innov & flight != 0 {
                flight_bio += l.biomass;
            }
        }
        let share = |x: f64| if t.biomass > 0.0 { x / t.biomass } else { 0.0 };
        RulesWorldSnapshot {
            myr: self.time_yr / 1e6,
            biomass: t.biomass,
            alive: t.alive,
            ways: t.ways as usize,
            complex,
            temperature_c: self.climate.global_mean_c,
            o2_bar: self.params.climate.o2_bar.get(),
            co2_ppm: self.params.climate.co2_ppm(),
            land_biomass: t.land_biomass,
            fire: t.fire,
            tool_users: t.tool_users,
            oxygenic_share: share(t.oxygenic),
            multicellular_share: share(multi_bio),
            flight_share: share(flight_bio),
            land_share: share(t.land_biomass),
            tool_user_share: share(t.tool_users),
            reached_milestones: life.reached.len(),
        }
    }

    /// Pay rewards for newly reached milestones and newly discovered traits
    /// (`Ledger::pay_new_rewards`).
    pub fn pay_new_rewards(
        &mut self,
        milestone_bonus: impl FnMut(&str, f64) -> f64,
        discovery_bonus: impl FnMut(&crate::traits::TraitSpec, f64) -> f64,
    ) -> Vec<String> {
        self.ledger.pay_new_rewards(&self.life, self.time_yr / 1e6, milestone_bonus, discovery_bonus)
    }

    /// What the rules see when making this world's own traits.
    pub fn life_context(&self, count: u32) -> crate::traits::LifeContext {
        use crate::traits::{LifeContext, TraitName, WorldAtBirth};
        LifeContext {
            seed: self.seed as u64,
            count,
            generated_price: self.params.evolution.generated_price,
            world: WorldAtBirth {
                temperature_c: self.climate.global_mean_c,
                o2_bar: self.params.climate.o2_bar.get(),
                co2_ppm: self.params.climate.co2_ppm(),
                land: self.stats().land_fraction,
                biosphere: self.params.evolution.biosphere.clone(),
            },
            traits: self.life.table().iter().map(TraitName::of).collect(),
            capabilities: crate::traits::capabilities().to_vec(),
        }
    }

    /// Add traits the rules made for this world (once, when it is made);
    /// returns notes on rows refused or repriced (`Evolution::add_generated`).
    pub fn add_generated_traits(&mut self, rows: &[crate::traits::TraitRow]) -> Vec<String> {
        let p = self.params.evolution.clone();
        self.life.add_generated(&p, rows)
    }

    /// What `rules.bodies` is told: the life context, the frames and
    /// marks plates can draw, and this world's own traits.
    pub fn body_context(&self, count: u32) -> crate::bodies::BodyContext {
        use crate::traits::TraitName;
        crate::bodies::BodyContext {
            life: self.life_context(count),
            frames: crate::bodies::frame_infos(),
            marks: crate::bodies::MARKS.iter().map(|m| m.0.to_string()).collect(),
            own_traits: self.life.generated.iter().map(TraitName::of).collect(),
            plans: crate::bodies::plans().iter().map(|p| p.slug.clone()).collect(),
        }
    }

    /// Add body plans and marks the rules made for this world (once, when it
    /// is made); returns notes on those refused.
    pub fn add_bodies(&mut self, b: crate::bodies::WorldBodies) -> Vec<String> {
        self.life.add_bodies(b)
    }

    pub fn stats(&self) -> Stats {
        let sea = self.params.sea_level_m;
        let (mut land_area, mut sum_h, mut sum_p, mut lake_area, mut max_h) = (0.0, 0.0, 0.0, 0.0, f64::MIN);
        let total: f64 = self.area_m2.iter().sum();
        for i in 0..self.space.len() {
            let h = self.fields.values(H.elevation)[i];
            max_h = max_h.max(h - sea);
            if h > sea {
                land_area += self.area_m2[i];
                sum_h += (h - sea) * self.area_m2[i];
                sum_p += self.climate.precip_m_yr[i] * self.area_m2[i];
                if self.flow.lake_fraction[i] > 0.0 {
                    lake_area += self.flow.lake_fraction[i] * self.area_m2[i];
                }
            }
        }
        let per_land = |x: f64| if land_area > 0.0 { x / land_area } else { 0.0 };
        Stats {
            land_fraction: land_area / total,
            continental_fraction: self.crust.continental_fraction(&self.space),
            max_elevation_m: max_h,
            mean_land_elevation_m: per_land(sum_h),
            lake_fraction_of_land: per_land(lake_area),
            global_mean_temp_c: self.climate.global_mean_c,
            mean_land_precip_m_yr: per_land(sum_p),
            itcz_deg: self.climate.itcz_deg,
            sea_level_m: sea,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::Params;
    use super::*;

    #[test]
    fn facade_methods_match_world_state() {
        let mut w = World::new(3, 7, Params::default());
        let before = w.timings;
        for _ in 0..3 {
            w.step(1e5);
        }
        let per = w.timings.per_step(&before, 3);
        assert!(per.routing <= w.timings.routing);

        let snap = w.rules_world_snapshot();
        assert!((snap.myr - 0.3).abs() < 1e-9);
        assert_eq!(snap.alive, w.life.totals.alive);
        assert_eq!(snap.reached_milestones, w.life.reached.len());
        assert!((0.0..=1.0).contains(&snap.oxygenic_share));
        assert!((0.0..=1.0).contains(&snap.multicellular_share));

        let cell = w.inspect_cell(0);
        assert_eq!(cell.cell, 0);
        assert!((cell.elevation_m - (w.elevation()[0] - w.params.sea_level_m)).abs() < 1e-12);
        assert_eq!(cell.is_land, w.elevation()[0] >= w.params.sea_level_m);

        let cw = crate::render::coast_weights(&w);
        assert_eq!(cw.len(), w.space.len());
        let cc = crate::render::climate_cells(&w);
        assert_eq!(cc.len(), w.space.len());

        // `pay_new_rewards` is idempotent once paid.
        let _ = w.pay_new_rewards(|_, _| 10.0, |_, _| 5.0);
        let notes = w.pay_new_rewards(|_, _| 10.0, |_, _| 5.0);
        assert!(notes.is_empty());
    }
}
