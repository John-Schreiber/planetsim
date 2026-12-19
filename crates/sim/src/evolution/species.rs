//! Species on demand (life-orders plan O4). A kind is an order; below it
//! lie species the simulation does not store, only their statistics per
//! region (`Lineage::rich`, `t_mean`, `t_sd`). A species is drawn from
//! those statistics by (kind, region, rank, world seed), so the same place
//! gives the same species every time and nothing is saved.

use super::Evolution;
use super::types::EvolutionParams;
use crate::dmath::DetMath;
use crate::names;
use crate::rng::Rng;

/// One species drawn from a kind's statistics in a region.
#[derive(Clone, Debug, PartialEq)]
pub struct DrawnSpecies {
    /// Binomial name: the kind's genus and a drawn epithet.
    pub name: String,
    /// Rank within the region (0 = first drawn).
    pub rank: usize,
    /// Thermal optimum, °C.
    pub t_opt_c: f64,
}

impl Evolution {
    /// Whole species of kind `li` in region `r` (0 where it does not live).
    pub fn species_in(&self, li: usize, r: usize, p: &EvolutionParams) -> usize {
        let l = &self.lineages[li];
        if l.pop[r] <= 0.0 { 0 } else { l.stats_at(r, p).0.round().max(1.0) as usize }
    }

    /// Species `rank` (below `species_in`) of kind `li` in region `r`.
    /// Deterministic in its arguments and the world's naming style.
    pub fn species_draw(&self, li: usize, r: usize, rank: usize, p: &EvolutionParams) -> Option<DrawnSpecies> {
        let l = &self.lineages[li];
        if rank >= self.species_in(li, r, p) {
            return None;
        }
        let (_, t_mean, t_sd) = l.stats_at(r, p);
        let seed = self.name_style
            ^ (l.node as u64 + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15)
            ^ (r as u64 + 1).wrapping_mul(0xc2b2_ae3d_27d4_eb4f)
            ^ (rank as u64 + 1).wrapping_mul(0x1656_67b1_9e37_79f9);
        let mut rng = Rng::new(seed);
        let t_opt = (t_mean + t_sd * rng.gaussian()).clamp(p.t_min_c, p.t_max_c);
        // The first species of a kind is the kind's own type: its name.
        if rank == 0 {
            return Some(DrawnSpecies { name: l.name.clone(), rank, t_opt_c: t_mean });
        }
        let parent = self.view_of(l);
        let mut v = parent.clone();
        v.t_opt = t_opt;
        v.pigment = (v.pigment + 0.3 * rng.gaussian()).clamp(-1.0, 1.0);
        v.form = v.form.map(|x| (x + 0.2 * rng.gaussian()).clamp(-1.5, 1.5));
        let place = names::Place {
            z: self.space.sample_pos(r)[2],
            land: self.env[r].land,
            vent: self.env[r].vent,
            precip: self.env[r].precip_m_yr,
        };
        let genus = &self.taxa[l.genus as usize];
        let epithet =
            names::epithet(&v, Some(&parent), None, Some(place), &genus.name, genus.gender, &[], self.name_style, &mut rng)
                .unwrap_or_else(|| format!("sp{}", rank + 1));
        Some(DrawnSpecies { name: format!("{} {epithet}", genus.name), rank, t_opt_c: t_opt })
    }
}
