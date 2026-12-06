//! TOML deserialization and validation for `traits.toml` and `capabilities.toml`.

use std::sync::OnceLock;

use crate::evolution::{Energy, Habitat, Rank};

use super::catalog::check_reachable;
use super::{Channel, ChannelKind, Effect, Gate, Jumps, MAX_TRAITS, Mask, OnGain, Pressure, Signal, TraitSpec, bit};

/// A row as written in `traits.toml` or returned by the Luau rules: names,
/// not enums or bits. `resolve` turns it into a `TraitSpec`.
#[derive(Clone, Debug, Default, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct TraitRow {
    pub slug: String,
    pub name: String,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub phrase: String,
    #[serde(default)]
    pub requires: Vec<String>,
    #[serde(default)]
    pub provides: Vec<String>,
    #[serde(default)]
    pub needs: Vec<String>,
    pub upkeep: Option<f64>,
    pub rarity: Option<f64>,
    pub transferable: Option<bool>,
    pub founds: Option<String>,
    pub theme: Option<String>,
    #[serde(default)]
    pub pressure: RawPressure,
    #[serde(default)]
    pub gain: RawGain,
    pub transfer_pigment: Option<f64>,
    pub jumps: Option<RawJumps>,
    #[serde(default)]
    pub hooks: Vec<String>,
    #[serde(default)]
    pub effect: Vec<RawChannel>,
}

#[derive(Clone, Debug, Default, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct RawPressure {
    #[serde(default)]
    pub gate: RawGate,
    pub times: Option<String>,
    pub bias: Option<f64>,
    #[serde(default)]
    pub terms: Vec<(String, f64)>,
    pub scale: Option<f64>,
}

#[derive(Clone, Debug, Default, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct RawGate {
    pub habitat: Option<String>,
    pub energy: Option<String>,
    pub not_energy: Option<String>,
    #[serde(default)]
    pub has: Vec<String>,
    #[serde(default)]
    pub lacks: Vec<String>,
    #[serde(default)]
    pub complex_o2: bool,
}

#[derive(Clone, Debug, Default, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct RawGain {
    pub energy: Option<String>,
    pub habitat: Option<String>,
    pub founders: Option<f64>,
    #[serde(default)]
    pub at_coast: bool,
    pub pigment: Option<f64>,
    pub tolerance: Option<f64>,
    pub water_need: Option<f64>,
    pub dispersal: Option<f64>,
}

#[derive(Clone, Debug, serde::Deserialize, serde::Serialize)]
#[serde(untagged)]
pub enum RawJumps {
    Name(String),
    Times(f64),
}

#[derive(Clone, Debug, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct RawChannel {
    pub channel: String,
    pub k: f64,
    pub signal: Option<String>,
    pub habitat: Option<String>,
    pub energy: Option<String>,
}

fn habitat(s: &str) -> Result<Habitat, String> {
    Habitat::from_name(s).ok_or_else(|| format!("habitat `{s}` (sea or land)"))
}

fn energy(s: &str) -> Result<Energy, String> {
    Energy::from_name(s).ok_or_else(|| format!("energy `{s}` (chemo, photo or hetero)"))
}

fn signal(s: &str) -> Result<Signal, String> {
    Signal::from_name(s).ok_or_else(|| {
        let all: Vec<&str> = Signal::ALL.iter().map(|x| x.name()).collect();
        format!("signal `{s}` (one of {})", all.join(", "))
    })
}

fn finite(x: f64, what: &str) -> Result<f64, String> {
    if x.is_finite() { Ok(x) } else { Err(format!("{what} must be a number")) }
}

/// Turn a row into a spec. `known` lists the slugs it may name (rows
/// before and including it, or the whole file); index = bit.
pub fn resolve(row: &TraitRow, known: &[&str]) -> Result<TraitSpec, String> {
    let at = |what: String| format!("trait `{}`: {what}", row.slug);
    let mask = |slugs: &[String]| -> Result<Mask, String> {
        let mut m = 0;
        for s in slugs {
            let k = known.iter().position(|x| x == s).ok_or_else(|| at(format!("no trait with slug `{s}`")))?;
            m |= bit(k);
        }
        Ok(m)
    };
    if row.slug.is_empty() || !row.slug.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_') {
        return Err(at("slug must be lower-case letters, digits and _".into()));
    }
    if row.name.trim().is_empty() {
        return Err(at("needs a name".into()));
    }
    let opt_e = |x: &Option<String>| x.as_deref().map(energy).transpose().map_err(&at);
    let g = &row.pressure.gate;
    let gate = Gate {
        habitat: g.habitat.as_deref().map(habitat).transpose().map_err(&at)?,
        energy: opt_e(&g.energy)?,
        not_energy: opt_e(&g.not_energy)?,
        has: mask(&g.has)?,
        lacks: mask(&g.lacks)?,
        complex_o2: g.complex_o2,
    };
    let mut terms = Vec::new();
    for (s, w) in &row.pressure.terms {
        terms.push((signal(s).map_err(&at)?, finite(*w, "a term's weight").map_err(&at)?));
    }
    let pressure = Pressure {
        gate,
        times: row.pressure.times.as_deref().map(signal).transpose().map_err(&at)?,
        bias: finite(row.pressure.bias.unwrap_or(0.0), "bias").map_err(&at)?,
        terms,
        scale: finite(row.pressure.scale.unwrap_or(1.0), "scale").map_err(&at)?,
    };
    let rg = &row.gain;
    let gain_habitat = match (&rg.habitat, rg.founders) {
        (Some(h), f) => Some((habitat(h).map_err(&at)?, f.unwrap_or(1.0))),
        (None, None) => None,
        (None, Some(_)) => return Err(at("gain.founders needs gain.habitat".into())),
    };
    let gain = OnGain {
        energy: opt_e(&rg.energy)?,
        habitat: gain_habitat,
        at_coast: rg.at_coast,
        pigment: rg.pigment,
        tolerance_mul: rg.tolerance.unwrap_or(1.0),
        water_need_mul: rg.water_need.unwrap_or(1.0),
        dispersal_mul: rg.dispersal.unwrap_or(1.0),
    };
    for (x, what) in [(gain.tolerance_mul, "tolerance"), (gain.water_need_mul, "water_need"), (gain.dispersal_mul, "dispersal")] {
        if !(x.is_finite() && x > 0.0) {
            return Err(at(format!("gain.{what} must be a positive number")));
        }
    }
    let founds = match row.founds.as_deref().unwrap_or("family") {
        "class" => Rank::Class,
        "order" => Rank::Order,
        "family" => Rank::Family,
        r => return Err(at(format!("founds `{r}` (class, order or family)"))),
    };
    let jumps = match &row.jumps {
        None => Jumps::Normal,
        Some(RawJumps::Name(n)) if n == "flight" => Jumps::Flight,
        Some(RawJumps::Name(n)) => return Err(at(format!("jumps `{n}` (\"flight\" or a number)"))),
        Some(RawJumps::Times(x)) => Jumps::Times(finite(*x, "jumps").map_err(&at)?),
    };
    let mut hooks = 0;
    for h in &row.hooks {
        let e = Effect::ALL.into_iter().find(|e| e.name() == h).ok_or_else(|| at(format!("no hook `{h}`")))?;
        hooks |= e.bit();
    }
    let mut channels = Vec::new();
    for c in &row.effect {
        let kind = ChannelKind::from_name(&c.channel).ok_or_else(|| {
            let all: Vec<&str> = ChannelKind::ALL.iter().map(|x| x.name()).collect();
            at(format!("channel `{}` (one of {})", c.channel, all.join(", ")))
        })?;
        let sig = c.signal.as_deref().map(signal).transpose().map_err(&at)?;
        if let Some(s) = sig {
            if kind != ChannelKind::Capacity {
                return Err(at(format!("only a capacity channel can scale with a signal, not {}", kind.name())));
            }
            if !s.regional() {
                return Err(at(format!("capacity can't scale with `{}`: it isn't known region by region", s.name())));
            }
        }
        channels.push(Channel {
            kind,
            k: finite(c.k, "a channel's k").map_err(&at)?,
            signal: sig,
            habitat: c.habitat.as_deref().map(habitat).transpose().map_err(&at)?,
            energy: opt_e(&c.energy)?,
        });
    }
    if let Some(t) = &row.theme
        && !crate::names::is_theme(t)
    {
        return Err(at(format!("no naming theme `{t}` (the themes of roots.toml)")));
    }
    let upkeep = finite(row.upkeep.unwrap_or(1.0), "upkeep").map_err(&at)?;
    let rarity = finite(row.rarity.unwrap_or(1.0), "rarity").map_err(&at)?;
    if !(0.0..=2.0).contains(&upkeep) || !(0.0..=100.0).contains(&rarity) {
        return Err(at("upkeep must be in 0–2 and rarity in 0–100".into()));
    }
    let requires = mask(&row.requires)?;
    for t in row.provides.iter().chain(&row.needs) {
        if !capabilities().iter().any(|c| c.slug == *t) {
            let all: Vec<&str> = capabilities().iter().map(|c| c.slug.as_str()).collect();
            return Err(at(format!("capability `{t}` (one of {})", all.join(", "))));
        }
    }
    if row.needs.iter().any(|t| row.provides.contains(t)) {
        return Err(at("needs a capability it provides itself".into()));
    }
    let me = known.iter().position(|x| *x == row.slug);
    if me.is_some_and(|k| requires & bit(k) != 0) {
        return Err(at("requires itself".into()));
    }
    Ok(TraitSpec {
        name: row.name.clone(),
        slug: row.slug.clone(),
        note: row.note.clone(),
        phrase: row.phrase.clone(),
        requires,
        provides: row.provides.clone(),
        needs: row.needs.clone(),
        upkeep,
        rarity,
        transferable: row.transferable.unwrap_or(true),
        founds,
        theme: row.theme.clone(),
        pressure,
        gain,
        transfer_pigment: row.transfer_pigment,
        jumps,
        hooks,
        channels,
        generated: false,
    })
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    #[serde(rename = "trait")]
    rows: Vec<TraitRow>,
}

/// Parse a trait file. Rows may name any slug in the file.
pub fn parse(text: &str) -> Result<Vec<TraitSpec>, String> {
    let file: File = toml::from_str(text).map_err(|e| e.to_string())?;
    if file.rows.len() > MAX_TRAITS {
        return Err(format!("{} traits; at most {MAX_TRAITS}", file.rows.len()));
    }
    let slugs: Vec<&str> = file.rows.iter().map(|r| r.slug.as_str()).collect();
    for (i, s) in slugs.iter().enumerate() {
        if slugs[..i].contains(s) {
            return Err(format!("trait `{s}` appears twice"));
        }
    }
    let specs = file.rows.iter().map(|r| resolve(r, &slugs)).collect::<Result<Vec<_>, _>>()?;
    check_reachable(&specs)?;
    Ok(specs)
}

/// A capability traits provide and need (`TraitSpec::provides`, `needs`):
/// what a trait physically depends on, met by whichever trait has it, so
/// prerequisites follow sense rather than Earth's order. Rows of
/// `data/capabilities.toml`; the rules get them as `ctx.capabilities`.
#[derive(Clone, Debug, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct Capability {
    pub slug: String,
    pub note: String,
    /// Plate marks a world's own trait providing it may get.
    pub marks: Vec<String>,
    /// How a world grows its own (rules/life.luau).
    pub grow: Grow,
}

/// How `rules.traits` grows a world's own way to provide a capability.
#[derive(Clone, Debug, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct Grow {
    pub pressure: String,
    pub channel: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signal: Option<String>,
    pub k: [f64; 2],
    #[serde(default)]
    pub land: bool,
    pub nouns: Vec<String>,
}

/// Parse a capability file: unique slugs, nouns to name parts with, finite
/// effect sizes of one sign.
pub fn parse_capabilities(text: &str) -> Result<Vec<Capability>, String> {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct File {
        capability: Vec<Capability>,
    }
    let file: File = toml::from_str(text).map_err(|e| e.to_string())?;
    for (i, c) in file.capability.iter().enumerate() {
        let at = |e: &str| format!("capability `{}`: {e}", c.slug);
        if file.capability[..i].iter().any(|d| d.slug == c.slug) {
            return Err(at("appears twice"));
        }
        if c.grow.nouns.is_empty() || c.marks.is_empty() {
            return Err(at("needs nouns and marks"));
        }
        let [lo, hi] = c.grow.k;
        if !lo.is_finite() || !hi.is_finite() || lo * hi <= 0.0 {
            return Err(at("k must be two finite sizes of one sign"));
        }
        signal(&c.grow.pressure).map_err(|e| at(&e))?;
        let kind = ChannelKind::from_name(&c.grow.channel).ok_or_else(|| {
            let all: Vec<&str> = ChannelKind::ALL.iter().map(|x| x.name()).collect();
            at(&format!("channel `{}` (one of {})", c.grow.channel, all.join(", ")))
        })?;
        if let Some(sig_name) = &c.grow.signal {
            let sig = signal(sig_name).map_err(|e| at(&e))?;
            if kind != ChannelKind::Capacity {
                return Err(at(&format!("only a capacity channel can scale with a signal, not {}", kind.name())));
            }
            if !sig.regional() {
                return Err(at(&format!("capacity can't scale with `{}`: it isn't known region by region", sig.name())));
            }
        }
        for m in &c.marks {
            if crate::bodies::mark(m).is_none() {
                return Err(at(&format!("no mark `{m}` (bodies.rs, MARKS)")));
            }
        }
    }
    Ok(file.capability)
}

/// The capabilities (`data/capabilities.toml`).
pub fn capabilities() -> &'static [Capability] {
    static LIST: OnceLock<Vec<Capability>> = OnceLock::new();
    LIST.get_or_init(|| {
        parse_capabilities(include_str!("../../data/capabilities.toml")).unwrap_or_else(|e| panic!("data/capabilities.toml: {e}"))
    })
}

/// The shipped traits (`data/traits.toml`), parsed once.
pub fn authored() -> &'static [TraitSpec] {
    static LIST: OnceLock<Vec<TraitSpec>> = OnceLock::new();
    LIST.get_or_init(|| parse(include_str!("../../data/traits.toml")).unwrap_or_else(|e| panic!("data/traits.toml: {e}")))
}
