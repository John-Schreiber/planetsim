//! Starting biospheres (`data/biospheres.toml`, docs/data-tables.md
//! section G): the founder lineages `Evolution::seed` plants on a new
//! planet. `life.start` indexes the list; the file's order is fixed.

use std::sync::OnceLock;

use crate::evolution::{Energy, Habitat};
use crate::traits::{Mask, authored, bit};

/// One founder lineage, as resolved from the file.
#[derive(Clone, Debug, PartialEq)]
pub struct Founder {
    pub habitat: Habitat,
    pub energy: Energy,
    /// Trait bitmask.
    pub innov: Mask,
    pub t_opt: f64,
}

/// A starting biosphere.
#[derive(Clone, Debug)]
pub struct Biosphere {
    pub key: String,
    pub about: String,
    pub founders: Vec<Founder>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    biosphere: Vec<RawBiosphere>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct RawBiosphere {
    key: String,
    about: String,
    #[serde(default)]
    founder: Vec<RawFounder>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct RawFounder {
    habitat: String,
    energy: String,
    innovations: Vec<String>,
    t_opt: f64,
}

/// Parse a biosphere file: names resolve to enums and innovation slugs to
/// bits. `Err` says which biosphere and founder is wrong.
pub fn parse(text: &str) -> Result<Vec<Biosphere>, String> {
    let file: File = toml::from_str(text).map_err(|e| e.to_string())?;
    let mut out: Vec<Biosphere> = Vec::new();
    for b in file.biosphere {
        if out.iter().any(|o| o.key == b.key) {
            return Err(format!("biosphere `{}` appears twice", b.key));
        }
        let mut founders = Vec::new();
        for (i, f) in b.founder.into_iter().enumerate() {
            let at = |what: String| format!("biosphere `{}`, founder {}: {what}", b.key, i + 1);
            let habitat = match f.habitat.as_str() {
                "sea" => Habitat::Sea,
                "land" => Habitat::Land,
                h => return Err(at(format!("habitat `{h}` (sea or land)"))),
            };
            let energy = match f.energy.as_str() {
                "chemo" => Energy::Chemo,
                "photo" => Energy::Photo,
                "hetero" => Energy::Hetero,
                e => return Err(at(format!("energy `{e}` (chemo, photo or hetero)"))),
            };
            let mut innov = 0;
            for slug in &f.innovations {
                let k = authored()
                    .iter()
                    .position(|s| !s.slug.is_empty() && &s.slug == slug)
                    .ok_or_else(|| at(format!("no innovation with slug `{slug}`")))?;
                innov |= bit(k);
            }
            if !f.t_opt.is_finite() {
                return Err(at("t_opt must be a number".into()));
            }
            founders.push(Founder { habitat, energy, innov, t_opt: f.t_opt });
        }
        out.push(Biosphere { key: b.key, about: b.about, founders });
    }
    if out.is_empty() {
        return Err("no biospheres".into());
    }
    Ok(out)
}

/// The shipped biospheres, parsed once.
pub fn biospheres() -> &'static [Biosphere] {
    static LIST: OnceLock<Vec<Biosphere>> = OnceLock::new();
    LIST.get_or_init(|| parse(include_str!("../data/biospheres.toml")).unwrap_or_else(|e| panic!("data/biospheres.toml: {e}")))
}

/// The biosphere with this key (a scenario's `[life] biosphere`).
pub fn by_key(key: &str) -> Option<&'static Biosphere> {
    biospheres().iter().find(|b| b.key == key)
}

/// The biosphere a planet gets when nothing chooses one (`Params::default`,
/// examples and tests). Scenarios always name theirs.
pub const DEFAULT: &str = "modern";
