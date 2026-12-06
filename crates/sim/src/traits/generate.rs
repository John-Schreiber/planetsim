//! Context and pricing/validation sandbox for Luau-generated traits (`rules/life.luau`).

use crate::evolution::{Energy, Habitat};

use super::catalog::benefit;
use super::schema::Capability;
use super::{ChannelKind, Signal, TraitSpec, bit};

/// What the Luau rules see when they make a world's traits
/// (`rules.traits(ctx)` in rules/life.luau). Plain data: the sim runs no
/// script; the app passes this to the rules and the rows back to
/// `Evolution::add_generated`.
#[derive(Clone, Debug, serde::Serialize)]
pub struct LifeContext {
    pub seed: u64,
    /// How many traits to make (a suggestion).
    pub count: u32,
    /// Upkeep price per unit benefit (`EvolutionParams::generated_price`).
    pub generated_price: f64,
    pub world: WorldAtBirth,
    /// The table so far, so rows can require its traits.
    pub traits: Vec<TraitName>,
    /// What traits may provide and need (`data/capabilities.toml`).
    pub capabilities: Vec<Capability>,
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct WorldAtBirth {
    pub temperature_c: f64,
    pub o2_bar: f64,
    pub co2_ppm: f64,
    /// Land share of the surface.
    pub land: f64,
    /// The starting biosphere's key (`biospheres.toml`: "lifeless",
    /// "primordial", "modern" …).
    pub biosphere: String,
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct TraitName {
    pub slug: String,
    pub name: String,
    /// Capabilities it provides (`capabilities()`).
    pub provides: Vec<String>,
    /// Coarse organism kind derived from the trait's gate/requirements:
    /// `"plant"`, `"sea_animal"`, `"land_animal"`, `"animal"`, or `"microbe"`.
    pub kind: String,
}

impl TraitName {
    /// Summarize a trait for the rules' context.
    pub fn of(t: &TraitSpec) -> Self {
        let g = &t.pressure.gate;
        let multi = bit(crate::evolution::innov::MULTICELLULAR);
        let needs_multi = (t.requires | g.has) & multi != 0;
        let kind = match (g.habitat, g.energy) {
            (Some(Habitat::Land), Some(Energy::Photo)) => "plant",
            (Some(Habitat::Sea), Some(Energy::Hetero)) if needs_multi => "sea_animal",
            (Some(Habitat::Land), Some(Energy::Hetero)) if needs_multi => "land_animal",
            (_, Some(Energy::Photo)) if needs_multi => "plant",
            (_, Some(Energy::Hetero)) if needs_multi => "animal",
            _ => "microbe",
        };
        TraitName {
            slug: t.slug.clone(),
            name: t.name.clone(),
            provides: t.provides.clone(),
            kind: kind.to_string(),
        }
    }
}

/// Check a generated row and make it pay: no hooks and no new physics (no
/// energy or habitat change), effects within bounds, at least one channel
/// that relieves a signal its pressure reads (it must be adaptive), and
/// upkeep at most `1 − price × benefit` (lowered to that if it asks less).
/// Returns a note when the row was changed.
pub fn check_generated(spec: &mut TraitSpec, price: f64) -> Result<Option<String>, String> {
    let at = |what: &str| format!("generated trait `{}`: {what}", spec.slug);
    if spec.hooks != 0 {
        return Err(at("may not use hooks (they are Rust mechanisms)"));
    }
    if spec.gain.energy.is_some() || spec.gain.habitat.is_some() || spec.gain.at_coast {
        return Err(at("may not change energy source or habitat"));
    }
    if spec.channels.is_empty() {
        return Err(at("does nothing (no channels)"));
    }
    for c in &spec.channels {
        let bound = if c.kind == ChannelKind::SizeCap { 3.0 } else { 1.0 };
        if c.k.abs() > bound {
            return Err(at(&format!("{} k = {} is outside ±{bound}", c.kind.name(), c.k)));
        }
    }
    let g = &spec.gain;
    if !(0.5..=2.0).contains(&g.tolerance_mul) || !(0.5..=4.0).contains(&g.dispersal_mul) || !(0.25..=2.0).contains(&g.water_need_mul) {
        return Err(at("gain multipliers out of bounds"));
    }
    let p = &spec.pressure;
    if p.scale.abs() > 4.0 || p.bias.abs() > 2.0 || p.terms.iter().any(|t| t.1.abs() > 4.0) || p.terms.is_empty() {
        return Err(at("pressure needs terms, with weights, bias and scale within bounds"));
    }
    let read: Vec<Signal> = p.signals().collect();
    let adaptive = spec.channels.iter().any(|c| {
        c.k * c.kind.benefit_sign() > 0.0
            && match (c.kind, c.signal) {
                (ChannelKind::Capacity, Some(s)) => read.contains(&s),
                (kind, _) => kind.relieves().iter().any(|s| read.contains(s)),
            }
    });
    if !adaptive {
        return Err(at("no effect relieves the pressure that makes it appear"));
    }
    if !(0.0..=1.0).contains(&spec.rarity) {
        return Err(at("rarity must be in 0–1 (generated traits are never commoner than a landmark)"));
    }
    spec.generated = true;
    let most = (1.0 - price * benefit(spec)).max(0.05);
    if spec.upkeep > most {
        let note = format!("generated trait `{}`: upkeep {:.3} → {most:.3} to pay for its effects", spec.slug, spec.upkeep);
        spec.upkeep = most;
        return Ok(Some(note));
    }
    Ok(None)
}
