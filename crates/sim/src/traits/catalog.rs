//! Trait table queries, capability masks, channel folding, and benefit pricing.

use crate::evolution::{Energy, Habitat};

use super::schema::authored;
use super::{ChannelKind, Effect, MAX_TRAITS, Mask, Signal, Table, TraitSpec, bit};

impl<'a> Table<'a> {
    pub fn len(&self) -> usize {
        self.authored.len() + self.extra.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn get(&self, k: usize) -> &'a TraitSpec {
        let n = self.authored.len();
        if k < n { &self.authored[k] } else { &self.extra[k - n] }
    }

    pub fn iter(&self) -> impl Iterator<Item = &'a TraitSpec> + 'a {
        self.authored.iter().chain(self.extra.iter())
    }

    pub fn position(&self, slug: &str) -> Option<usize> {
        self.iter().position(|s| s.slug == slug)
    }

    /// Upkeep of row `k`: the knob for authored rows, the row's own for
    /// generated ones.
    pub fn upkeep(&self, k: usize, knobs: &[f64]) -> f64 {
        knobs.get(k).copied().unwrap_or_else(|| self.get(k).upkeep)
    }

    pub fn rarity(&self, k: usize, knobs: &[f64]) -> f64 {
        knobs.get(k).copied().unwrap_or_else(|| self.get(k).rarity)
    }

    /// Hooks a set of traits switches on.
    pub fn hooks(&self, innov: Mask) -> u32 {
        let mut fx = 0;
        let mut bits = innov;
        while bits != 0 {
            let k = bits.trailing_zeros() as usize;
            if k < self.len() {
                fx |= self.get(k).hooks;
            }
            bits &= bits - 1;
        }
        fx
    }

    /// Everything carrying `innov` does to a lineage living in `habitat`
    /// by `energy`, folded once so the per-region code only multiplies.
    pub fn fold(&self, innov: Mask, habitat: Habitat, energy: Energy, upkeep_knobs: &[f64]) -> Fold {
        let mut f = Fold { hooks: self.hooks(innov), ..Fold::default() };
        // Upkeep in table order, as `capacity()` always multiplied it.
        for k in 0..self.len() {
            if innov & bit(k) != 0 {
                f.upkeep *= self.upkeep(k, upkeep_knobs);
            }
        }
        let mut bits = innov;
        while bits != 0 {
            let k = bits.trailing_zeros() as usize;
            bits &= bits - 1;
            if k >= self.len() {
                continue;
            }
            let spec = self.get(k);
            // Channels act where the trait makes sense: in the habitat and
            // way of life its gate names, unless a channel names its own.
            // (A trait gained by transfer, or kept after moving, can be
            // carried where it does nothing: lungs back in the sea.)
            let g = &spec.pressure.gate;
            for c in &spec.channels {
                let h = c.habitat.or(g.habitat);
                let fits_energy = match c.energy {
                    Some(e) => e == energy,
                    None => g.energy.is_none_or(|e| e == energy) && g.not_energy.is_none_or(|e| e != energy),
                };
                if h.is_some_and(|h| h != habitat) || !fits_energy {
                    continue;
                }
                let m = 1.0 + c.k;
                match c.kind {
                    ChannelKind::Capacity => match c.signal {
                        Some(s) => f.cap.push((s, c.k)),
                        None => f.capacity *= m,
                    },
                    ChannelKind::ColdTolerance => f.cold_tolerance *= m,
                    ChannelKind::HeatTolerance => f.heat_tolerance *= m,
                    ChannelKind::Predation => f.predation *= m,
                    ChannelKind::Hunting => f.hunting *= m,
                    ChannelKind::Disease => f.disease *= m,
                    ChannelKind::Overlap => f.overlap *= m,
                    ChannelKind::Speciation => f.speciation *= m,
                    ChannelKind::FireLoss => f.fire_loss *= m,
                    ChannelKind::Photorespiration => f.photorespiration *= m,
                    ChannelKind::SizeCap => f.size_cap += c.k,
                    ChannelKind::Weathering => f.weathering += c.k,
                    ChannelKind::Bioturbation => f.bioturbation += c.k,
                    ChannelKind::Carbonate => f.carbonate += c.k,
                    ChannelKind::Cover => f.cover += c.k,
                    ChannelKind::Albedo => f.albedo += c.k,
                    ChannelKind::Methane => f.methane += c.k,
                }
            }
        }
        // A factor can't go below zero (k ≤ −1 means "none of it").
        for x in [
            &mut f.capacity,
            &mut f.cold_tolerance,
            &mut f.heat_tolerance,
            &mut f.predation,
            &mut f.hunting,
            &mut f.disease,
            &mut f.overlap,
            &mut f.speciation,
            &mut f.fire_loss,
            &mut f.photorespiration,
        ] {
            *x = x.max(0.0);
        }
        f
    }
}

/// A lineage's traits folded into factors (see `Table::fold`). Every
/// multiplicative factor is 1 and every additive term 0 when no trait
/// touches it, so lineages without channel traits compute exactly as
/// before channels existed.
#[derive(Clone, Debug, PartialEq)]
pub struct Fold {
    pub hooks: u32,
    pub upkeep: f64,
    /// Capacity terms that scale with a regional signal: × (1 + k·s).
    pub cap: Vec<(Signal, f64)>,
    pub capacity: f64,
    pub cold_tolerance: f64,
    pub heat_tolerance: f64,
    pub predation: f64,
    pub hunting: f64,
    pub disease: f64,
    pub overlap: f64,
    pub speciation: f64,
    pub fire_loss: f64,
    pub photorespiration: f64,
    pub size_cap: f64,
    pub weathering: f64,
    pub bioturbation: f64,
    pub carbonate: f64,
    pub cover: f64,
    pub albedo: f64,
    pub methane: f64,
}

impl Default for Fold {
    fn default() -> Self {
        Fold {
            hooks: 0,
            upkeep: 1.0,
            cap: Vec::new(),
            capacity: 1.0,
            cold_tolerance: 1.0,
            heat_tolerance: 1.0,
            predation: 1.0,
            hunting: 1.0,
            disease: 1.0,
            overlap: 1.0,
            speciation: 1.0,
            fire_loss: 1.0,
            photorespiration: 1.0,
            size_cap: 0.0,
            weathering: 0.0,
            bioturbation: 0.0,
            carbonate: 0.0,
            cover: 0.0,
            albedo: 0.0,
            methane: 0.0,
        }
    }
}

impl Fold {
    pub fn has(&self, e: Effect) -> bool {
        self.hooks & e.bit() != 0
    }
}

/// For each trait, one mask per capability it needs: the traits providing it.
pub fn need_masks(t: &Table) -> Vec<Vec<Mask>> {
    let providers = |tag: &str| t.iter().enumerate().filter(|(_, s)| s.provides.iter().any(|p| p == tag)).fold(0, |m, (k, _)| m | bit(k));
    t.iter().map(|s| s.needs.iter().map(|n| providers(n)).collect()).collect()
}

/// Whether a lineage carrying `innov` can gain a trait: all its required
/// traits, and something for each capability it needs.
pub fn ready(innov: Mask, requires: Mask, needs: &[Mask]) -> bool {
    innov & requires == requires && needs.iter().all(|&m| innov & m != 0)
}

/// Every row can be reached from nothing: no cycles in `requires`, and
/// every capability needed is provided by a reachable row.
pub fn check_reachable(specs: &[TraitSpec]) -> Result<(), String> {
    let all: Mask = if specs.len() >= MAX_TRAITS { Mask::MAX } else { bit(specs.len()) - 1 };
    let needs = need_masks(&Table { authored: specs, extra: &[] });
    let mut reachable: Mask = 0;
    loop {
        let before = reachable;
        for (k, s) in specs.iter().enumerate() {
            if ready(reachable, s.requires, &needs[k]) {
                reachable |= bit(k);
            }
        }
        if reachable == before {
            break;
        }
    }
    let stuck: Vec<&str> = specs.iter().enumerate().filter(|(k, _)| (all & !reachable) & bit(*k) != 0).map(|(_, s)| s.slug.as_str()).collect();
    if stuck.is_empty() { Ok(()) } else { Err(format!("can never be reached (a cycle in requires, or a capability nothing provides): {}", stuck.join(", "))) }
}

/// The table of a world with no generated traits.
pub fn base() -> Table<'static> {
    Table { authored: authored(), extra: &[] }
}

/// Index of an authored trait by slug.
pub fn index(slug: &str) -> Option<usize> {
    authored().iter().position(|s| s.slug == slug)
}

/// What a generated trait gives, for its price: the helpful size of each
/// channel (a signal-scaled capacity term counts half, since the signal
/// is rarely 1 everywhere; size counts a quarter per order of magnitude).
pub fn benefit(spec: &TraitSpec) -> f64 {
    let mut b = 0.0;
    for c in &spec.channels {
        let helpful = (c.k * c.kind.benefit_sign()).max(0.0);
        b += match (c.kind, c.signal) {
            (ChannelKind::Capacity, Some(_)) => 0.5 * helpful,
            (ChannelKind::SizeCap, _) => 0.25 * helpful,
            _ => helpful,
        };
    }
    let g = &spec.gain;
    b += (g.tolerance_mul - 1.0).max(0.0) + 0.25 * (g.dispersal_mul - 1.0).max(0.0) + (1.0 - g.water_need_mul).max(0.0);
    b
}
