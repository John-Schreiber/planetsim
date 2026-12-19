//! Realms and trophic tiers (`data/realms.toml`, `data/tiers.toml`;
//! docs/growth-directions.md §1h, life-orders plan O3): the habitat spaces
//! life is organised in, and the levels of each realm's pyramid. Kinds sit
//! in one tier, chosen by the file's rules; each region holds a limited
//! number of kinds per realm and tier (slots), and competition gets
//! harsher over them (`evolution::ecology`).
//!
//! Only realms whose bounds name fields the simulation has are open: a
//! realm that names a missing field stays closed (`Realm::closed_by`), and
//! `tests/realms.rs` lists which.

use std::sync::OnceLock;

use serde::Deserialize;

use crate::evolution::{Energy, RegionEnv};
use crate::traits::{Mask, bit};

/// The fields a region can answer for a realm's bounds, by id.
pub const REGION_FIELDS: &[&str] = &["water_depth", "elevation_above_sea", "hydrothermal_flux", "temperature", "water_temperature"];

/// A tier's match rule, resolved to bits.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Match {
    pub energy_any: Vec<Energy>,
    pub traits_any: Mask,
    pub traits_all: Mask,
    pub traits_none: Mask,
    pub size_above_log10_kg: Option<f64>,
}

#[derive(Clone, Debug)]
pub struct Tier {
    pub id: String,
    pub label: String,
    /// Trophic level: 1 producers … 4 apex; 0 for side tiers.
    pub level: u8,
    pub rank: i32,
    pub matches: Match,
    pub opens_after: f64,
    pub slots_base: f64,
    pub efficiency_scale: f64,
}

/// One bound of a realm: a field and its limits.
#[derive(Clone, Debug)]
pub struct Bound {
    pub field: String,
    pub above: Option<f64>,
    pub below: Option<f64>,
}

#[derive(Clone, Debug)]
pub struct Realm {
    pub id: String,
    pub label: String,
    pub bounds: Vec<Bound>,
    pub open_at_start: bool,
    pub traits_any: Mask,
    pub traits_all: Mask,
    /// Tier indices (into `tiers()`), bottom up.
    pub tiers: Vec<usize>,
    /// The first field the realm needs that the simulation lacks, if any:
    /// the realm stays closed.
    pub closed_by: Option<String>,
}

#[derive(Deserialize)]
struct RawTierFile {
    tier: Vec<RawTier>,
}

#[derive(Deserialize)]
struct RawTier {
    id: String,
    label: String,
    level: u8,
    rank: i32,
    #[serde(rename = "match", default)]
    matches: RawMatch,
    #[serde(default)]
    opens_after: f64,
    #[serde(default)]
    slots_base: f64,
    #[serde(default)]
    efficiency_scale: Option<f64>,
}

#[derive(Deserialize, Default)]
struct RawMatch {
    #[serde(default)]
    energy_any: Vec<String>,
    #[serde(default)]
    traits_any: Vec<String>,
    #[serde(default)]
    traits_all: Vec<String>,
    #[serde(default)]
    traits_none: Vec<String>,
    size_above_log10_kg: Option<f64>,
}

#[derive(Deserialize)]
struct RawRealmFile {
    realm: Vec<RawRealm>,
}

#[derive(Deserialize)]
struct RawRealm {
    id: String,
    label: String,
    #[serde(default)]
    bounds: Vec<RawBound>,
    #[serde(default)]
    open_at_start: bool,
    #[serde(default)]
    opened_by: RawOpened,
    #[serde(default)]
    tiers: Vec<String>,
}

#[derive(Deserialize)]
struct RawBound {
    field: String,
    above: Option<f64>,
    below: Option<f64>,
}

#[derive(Deserialize, Default)]
struct RawOpened {
    #[serde(default)]
    traits_any: Vec<String>,
    #[serde(default)]
    traits_all: Vec<String>,
}

fn mask(slugs: &[String], what: &str) -> Result<Mask, String> {
    let mut m = 0;
    for s in slugs {
        m |= bit(crate::traits::index(s).ok_or_else(|| format!("{what}: no trait `{s}`"))?);
    }
    Ok(m)
}

/// Parse `tiers.toml`, sorted by `rank` (highest first, the match order).
fn parse_tiers(file: RawTierFile) -> Result<Vec<Tier>, String> {
    let mut out = Vec::new();
    for t in file.tier {
        if out.iter().any(|o: &Tier| o.id == t.id) {
            return Err(format!("tier `{}` appears twice", t.id));
        }
        let at = |e: String| format!("tier `{}`: {e}", t.id);
        let energy_any = t
            .matches
            .energy_any
            .iter()
            .map(|e| Energy::from_name(e).ok_or_else(|| at(format!("energy `{e}`"))))
            .collect::<Result<Vec<_>, _>>()?;
        out.push(Tier {
            matches: Match {
                energy_any,
                traits_any: mask(&t.matches.traits_any, "traits_any").map_err(&at)?,
                traits_all: mask(&t.matches.traits_all, "traits_all").map_err(&at)?,
                traits_none: mask(&t.matches.traits_none, "traits_none").map_err(&at)?,
                size_above_log10_kg: t.matches.size_above_log10_kg,
            },
            id: t.id,
            label: t.label,
            level: t.level,
            rank: t.rank,
            opens_after: t.opens_after,
            slots_base: t.slots_base,
            efficiency_scale: t.efficiency_scale.unwrap_or(1.0),
        });
    }
    if out.is_empty() {
        return Err("no tiers".into());
    }
    Ok(out)
}

/// Parse `realms.toml` against the tiers.
fn parse_realms(file: RawRealmFile, tiers: &[Tier]) -> Result<Vec<Realm>, String> {
    let mut out = Vec::new();
    for r in file.realm {
        if out.iter().any(|o: &Realm| o.id == r.id) {
            return Err(format!("realm `{}` appears twice", r.id));
        }
        let at = |e: String| format!("realm `{}`: {e}", r.id);
        let idx = r
            .tiers
            .iter()
            .map(|t| tiers.iter().position(|x| &x.id == t).ok_or_else(|| at(format!("no tier `{t}`"))))
            .collect::<Result<Vec<_>, _>>()?;
        let closed_by = r.bounds.iter().find(|b| !REGION_FIELDS.contains(&b.field.as_str())).map(|b| b.field.clone());
        out.push(Realm {
            traits_any: mask(&r.opened_by.traits_any, "opened_by.traits_any").map_err(&at)?,
            traits_all: mask(&r.opened_by.traits_all, "opened_by.traits_all").map_err(&at)?,
            bounds: r.bounds.into_iter().map(|b| Bound { field: b.field, above: b.above, below: b.below }).collect(),
            id: r.id,
            label: r.label,
            open_at_start: r.open_at_start,
            tiers: idx,
            closed_by,
        });
    }
    Ok(out)
}

/// The shipped tiers, in file order.
pub fn tiers() -> &'static [Tier] {
    static LIST: OnceLock<Vec<Tier>> = OnceLock::new();
    LIST.get_or_init(|| {
        let file = sim_core::data::load_core_table::<RawTierFile>(&sim_core::data_file!("tiers.toml"))
            .unwrap_or_else(|e| panic!("tiers.toml: {e:?}"));
        parse_tiers(file).unwrap_or_else(|e| panic!("data/tiers.toml: {e}"))
    })
}

/// The shipped realms, in file order.
pub fn realms() -> &'static [Realm] {
    static LIST: OnceLock<Vec<Realm>> = OnceLock::new();
    LIST.get_or_init(|| {
        let file = sim_core::data::load_core_table::<RawRealmFile>(&sim_core::data_file!("realms.toml"))
            .unwrap_or_else(|e| panic!("realms.toml: {e:?}"));
        parse_realms(file, tiers()).unwrap_or_else(|e| panic!("data/realms.toml: {e}"))
    })
}

/// Tier indices in match order (highest `rank` first).
fn match_order() -> &'static [usize] {
    static ORDER: OnceLock<Vec<usize>> = OnceLock::new();
    ORDER.get_or_init(|| {
        let mut o: Vec<usize> = (0..tiers().len()).collect();
        o.sort_by_key(|&i| std::cmp::Reverse(tiers()[i].rank));
        o
    })
}

/// The tier of a kind with `energy`, trait mask and body size: the first
/// tier in rank order whose rule it meets. Kinds that meet none (a
/// producer rule is the floor in the shipped file) get the lowest level.
pub fn tier_of(energy: Energy, traits: Mask, size_log_kg: f64) -> usize {
    for &i in match_order() {
        let m = &tiers()[i].matches;
        let ok = (m.energy_any.is_empty() || m.energy_any.contains(&energy))
            && (m.traits_any == 0 || traits & m.traits_any != 0)
            && traits & m.traits_all == m.traits_all
            && traits & m.traits_none == 0
            && m.size_above_log10_kg.is_none_or(|s| size_log_kg > s);
        if ok {
            return i;
        }
    }
    tiers().iter().position(|t| t.level == 1).unwrap_or(0)
}

/// A region's value of field `id`, seen from the sea part of the region
/// (`sea = true`) or the land part, or None when the simulation does not
/// have the field.
pub fn region_field(e: &RegionEnv, id: &str, sea: bool) -> Option<f64> {
    Some(match id {
        "water_depth" => {
            if sea {
                e.depth_m
            } else {
                -e.height_m
            }
        }
        "elevation_above_sea" => {
            if sea {
                0.0
            } else {
                e.height_m
            }
        }
        "hydrothermal_flux" => e.vent,
        "temperature" | "water_temperature" => e.temp_c,
        _ => return None,
    })
}

impl Realm {
    /// Whether this region, seen from its sea or land part, lies in the
    /// realm. A realm closed by a missing field holds nothing.
    pub fn holds(&self, e: &RegionEnv, sea: bool) -> bool {
        if self.closed_by.is_some() {
            return false;
        }
        // The part must exist.
        if (sea && e.land > 0.95) || (!sea && e.land < 0.05) {
            return false;
        }
        self.bounds.iter().all(|b| {
            region_field(e, &b.field, sea).is_some_and(|v| b.above.is_none_or(|a| v > a) && b.below.is_none_or(|x| v < x))
        })
    }

    /// Whether a kind with these traits may live here: the realm's
    /// `opened_by` (empty means anyone).
    pub fn admits(&self, traits: Mask) -> bool {
        (self.traits_any == 0 || traits & self.traits_any != 0) && traits & self.traits_all == self.traits_all
    }
}
