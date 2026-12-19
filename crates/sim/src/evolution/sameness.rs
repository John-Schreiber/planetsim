//! The sameness report: how alike the living kinds are (life-orders plan,
//! step O0). A diagnostic read by `cargo ex life` and the tests; nothing in
//! the simulation reads it.

use std::collections::BTreeSet;

use super::Evolution;
use super::types::{Counters, EvolutionParams, Habitat, Rank};

/// Thermal optima closer than this (K), with everything else equal, make
/// two kinds near-copies.
pub const NEAR_COPY_K: f64 = 5.0;

/// How alike the living kinds are.
#[derive(Clone, Debug, Default)]
pub struct Sameness {
    /// Kinds alive.
    pub kinds: usize,
    /// Distinct orders (taxa at order rank) the kinds belong to.
    pub orders: usize,
    /// Distinct (habitat, energy, tier, trait set) combinations alive.
    pub ways_of_life: usize,
    /// Share of kinds with a living relative of the same trait set, habitat
    /// and energy and a thermal optimum within `NEAR_COPY_K`.
    pub near_copies: f64,
    /// Share of its habitat's habitable regions each kind lives in:
    /// median, and the share of kinds in more than half of them.
    pub range_median: f64,
    pub generalists: f64,
    /// Share of kinds whose (habitat, energy, tier, trait set) no other kind
    /// has: a way of life of their own.
    pub own_way: f64,
    /// Per realm (`realms::realms()` order), producer and consumer biomass
    /// (density × region area, summed): where each kind sits is the realm
    /// `Evolution::realm_of` gives.
    pub realm_biomass: Vec<(f64, f64)>,
    /// Estimated species: the sum over kinds of `Evolution::species_of`.
    pub species: f64,
    /// Births and deaths by cause since the world began.
    pub counters: Counters,
}

/// Distinct (habitat, energy, tier, trait set) combinations among `kinds`:
/// the ways of life alive (tier by `realms::tier_of`).
pub fn ways_of_life<'a>(kinds: impl Iterator<Item = &'a super::types::Lineage>) -> usize {
    kinds
        .map(|l| (l.habitat as u8, l.energy as u8, crate::realms::tier_of(l.energy, l.innov, l.size), l.innov))
        .collect::<BTreeSet<_>>()
        .len()
}

impl Evolution {
    pub fn sameness(&self, p: &EvolutionParams) -> Sameness {
        let ls = &self.lineages;
        let n = self.space.len();
        let mut orders = BTreeSet::new();
        for l in ls {
            orders.insert(self.taxon_at(l.genus, Rank::Order));
        }
        let mut copies = 0usize;
        for (a, l) in ls.iter().enumerate() {
            let copy = ls.iter().enumerate().any(|(b, m)| {
                b != a
                    && m.innov == l.innov
                    && m.habitat == l.habitat
                    && m.energy == l.energy
                    && (m.t_opt - l.t_opt).abs() <= NEAR_COPY_K
            });
            copies += copy as usize;
        }
        // Habitable regions per habitat: where the kind's medium is.
        let room = |h: Habitat| -> Vec<usize> {
            (0..n)
                .filter(|&r| match h {
                    Habitat::Land => self.env[r].land > 0.05,
                    Habitat::Sea => self.env[r].land < 0.95,
                })
                .collect()
        };
        let (land, sea) = (room(Habitat::Land), room(Habitat::Sea));
        let mut shares: Vec<f64> = ls
            .iter()
            .map(|l| {
                let rooms = if l.habitat == Habitat::Land { &land } else { &sea };
                let there = rooms.iter().filter(|&&r| l.pop[r] as f64 > p.occupancy).count();
                there as f64 / rooms.len().max(1) as f64
            })
            .collect();
        shares.sort_by(f64::total_cmp);
        let kinds = ls.len();
        let mut count = std::collections::BTreeMap::new();
        for l in ls {
            *count.entry((l.habitat as u8, l.energy as u8, crate::realms::tier_of(l.energy, l.innov, l.size), l.innov)).or_insert(0usize) += 1;
        }
        let own = ls
            .iter()
            .filter(|l| count[&(l.habitat as u8, l.energy as u8, crate::realms::tier_of(l.energy, l.innov, l.size), l.innov)] == 1)
            .count();
        let mut realm_biomass = vec![(0.0, 0.0); crate::realms::realms().len()];
        for (li, l) in ls.iter().enumerate() {
            for r in 0..n {
                let x = l.pop[r] as f64;
                if x > 0.0 && let Some(k) = self.realm_of(li, r) {
                    let slot = &mut realm_biomass[k];
                    if l.energy == super::types::Energy::Hetero { slot.1 += x * self.area[r] } else { slot.0 += x * self.area[r] }
                }
            }
        }
        Sameness {
            own_way: if kinds > 0 { own as f64 / kinds as f64 } else { 0.0 },
            realm_biomass,
            kinds,
            orders: orders.len(),
            ways_of_life: ways_of_life(ls.iter()),
            near_copies: if kinds > 0 { copies as f64 / kinds as f64 } else { 0.0 },
            range_median: shares.get(kinds / 2).copied().unwrap_or(0.0),
            generalists: if kinds > 0 { shares.iter().filter(|&&s| s > 0.5).count() as f64 / kinds as f64 } else { 0.0 },
            species: (0..kinds).map(|li| self.species_of(li, p)).sum(),
            counters: self.counters,
        }
    }

    /// The realm kind `li` sits in at region `r`: the most specific realm
    /// that holds the region's part for its habitat, admits its traits and
    /// has its tier, preferring realms its traits open (as `ecology` does).
    pub fn realm_of(&self, li: usize, r: usize) -> Option<usize> {
        let l = &self.lineages[li];
        let tier = crate::realms::tier_of(l.energy, l.innov, l.size);
        let held = if l.habitat == Habitat::Sea { self.realm_sea.get(r) } else { self.realm_land.get(r) }.copied().unwrap_or(0);
        let realms = crate::realms::realms();
        let (mut cand, mut prefer) = (0u16, 0u16);
        for (k, realm) in realms.iter().enumerate() {
            if held >> k & 1 != 0 && realm.admits(l.innov) && realm.tiers.contains(&tier) {
                cand |= 1 << k;
                if realm.bounds.is_empty() {
                    prefer |= 1 << k;
                }
            }
        }
        let cand = if cand & prefer != 0 { cand & prefer } else { cand };
        let mut order: Vec<usize> = (0..realms.len()).collect();
        order.sort_by_key(|&k| std::cmp::Reverse(realms[k].bounds.len()));
        order.into_iter().find(|&k| cand >> k & 1 != 0)
    }

    /// Species in kind `li`: its mean richness where it lives, times the
    /// regions it fills to the turnover exponent.
    pub fn species_of(&self, li: usize, p: &EvolutionParams) -> f64 {
        self.lineages[li].species(p)
    }
}
