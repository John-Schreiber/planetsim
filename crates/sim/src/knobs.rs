//! Every tunable in the simulation, by name.
//!
//! Nothing in the physics is a hard-coded constant: each coefficient is a
//! knob with units, a valid range and a category. The rules layer (Luau)
//! reads and writes knobs by key, decides which are player actions and what
//! they cost, and the forecast shows their effects. Defaults are Earth values
//! where Earth has one.

use crate::units::edge::UnitTextError;
use crate::units::{KnobField, SiInfo, SimUnit, Times, unit_of};
use crate::world::Params;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    /// Orbit, spin, size, composition. The broadest levers.
    Planet,
    Atmosphere,
    /// Currents and sea-surface temperature.
    Ocean,
    Surface,
    Interior,
    /// Evolution and life's feedbacks on the planet.
    Life,
    /// Starting world, used only when a planet is created.
    Generation,
    /// Solver settings: accuracy versus speed, no physical meaning.
    Numerics,
}

#[derive(Clone, Copy, Debug)]
pub struct Knob {
    pub key: &'static str,
    /// The unit, as shown and as `units::edge::parse_unit` reads it.
    pub units: &'static str,
    /// The unit's dimension and SI factor from its `uom` type (see
    /// `crate::units`); `None` when it depends on another knob.
    pub si: fn() -> Option<SiInfo>,
    pub min: f64,
    pub max: f64,
    pub category: Category,
    pub doc: &'static str,
}

#[derive(Debug, PartialEq)]
pub enum KnobError {
    Unknown(String),
    OutOfRange { key: &'static str, value: f64, min: f64, max: f64 },
    /// A value given as text (`"400 µbar"`) that doesn't read as one in
    /// the knob's unit.
    Units { key: String, error: UnitTextError },
}

impl std::fmt::Display for KnobError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            KnobError::Unknown(k) => write!(f, "unknown knob {k:?}"),
            KnobError::OutOfRange { key, value, min, max } => write!(f, "knob {key} = {value} is outside [{min}, {max}]"),
            KnobError::Units { key, error } => write!(f, "knob {key}: {error}"),
        }
    }
}

impl std::error::Error for KnobError {}

// Each row's unit text names a unit type (`units::unit_of!`): a unit
// without a type doesn't compile, and a field typed `In<U>` must be given
// the unit text of that `U`.
macro_rules! knobs {
    ($( $key:literal : $($field:ident).+ , $units:tt, [$min:expr, $max:expr], $cat:ident, $doc:literal; )*) => {
        pub const KNOBS: &[Knob] = &[
            $( Knob { key: $key, units: $units, si: <unit_of!($units) as SimUnit>::si, min: $min, max: $max, category: Category::$cat, doc: $doc }, )*
        ];

        impl Params {
            /// Current value of a knob.
            pub fn knob(&self, key: &str) -> Option<f64> {
                match key {
                    $( $key => Some(KnobField::<unit_of!($units)>::knob_get(&self.$($field).+)), )*
                    _ => self.trait_knob(key),
                }
            }

            /// Set a knob, checking its range.
            pub fn set_knob(&mut self, key: &str, value: f64) -> Result<(), KnobError> {
                match key {
                    $( $key => {
                        if !($min..=$max).contains(&value) {
                            return Err(KnobError::OutOfRange { key: $key, value, min: $min, max: $max });
                        }
                        KnobField::<unit_of!($units)>::knob_set(&mut self.$($field).+, value);
                        Ok(())
                    } )*
                    _ => self.set_trait_knob(key, value),
                }
            }
        }
    };
}

include!(concat!(env!("OUT_DIR"), "/knobs_gen.rs"));

// ------------------------------------------------------- defaults from data

/// One row of a knob file, as the loader reads it. The generated table is
/// the schema; this reads the `default` column at run time.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(dead_code)] // the schema columns are checked by build.rs; only key and default are used here
struct KnobRow {
    key: String,
    field: String,
    units: String,
    min: f64,
    max: f64,
    default: f64,
    category: String,
    doc: String,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct KnobRows {
    knob: Vec<KnobRow>,
}

/// The knob data files (`data/knobs/*.toml`), in subsystem order.
pub fn knob_files() -> &'static [sim_core::data::DataFile] {
    KNOB_DATA
}

/// Every knob's `default` from the data files, in file and row order:
/// `(key, value)`. Core layers only (embedded, or the dev override); a mod's
/// knob file is reported and ignored until patches exist. Checks that each
/// key is a knob the build knows ("needs Rust" otherwise), that each knob
/// has exactly one default, and that it lies in the knob's range.
pub fn load_defaults() -> Result<Vec<(&'static str, f64)>, sim_core::data::DataError> {
    load_defaults_in(sim_core::data::roots())
}

/// [`load_defaults`] under explicit roots (the headless checker's).
pub fn load_defaults_in(roots: &sim_core::data::Roots) -> Result<Vec<(&'static str, f64)>, sim_core::data::DataError> {
    use sim_core::data::{DataError, core_layer_in};
    let mut out: Vec<(&'static str, f64)> = Vec::with_capacity(KNOBS.len());
    for f in KNOB_DATA {
        let layer = core_layer_in(roots, f)?;
        let rows: KnobRows = layer.parse(f.name)?;
        for r in rows.knob {
            let err = |m: String| DataError::new(f.name, layer.source.clone(), m);
            let Some(k) = KNOBS.iter().find(|k| k.key == r.key) else {
                return Err(err(format!("needs Rust: knob {:?} is not in this build", r.key)));
            };
            if out.iter().any(|(key, _)| *key == k.key) {
                return Err(err(format!("knob {:?} has two defaults", r.key)));
            }
            if !(r.default.is_finite() && k.min <= r.default && r.default <= k.max) {
                return Err(err(format!("default {} of knob {:?} is outside [{}, {}]", r.default, r.key, k.min, k.max)));
            }
            out.push((k.key, r.default));
        }
    }
    if let Some(k) = KNOBS.iter().find(|k| !out.iter().any(|(key, _)| *key == k.key)) {
        let f = &KNOB_DATA[0];
        return Err(DataError::new(f.name, sim_core::data::DataSource::Embedded, format!("knob {:?} has no default row", k.key)));
    }
    let val = |k: &str| out.iter().find(|(key, _)| *key == k).map(|(_, v)| *v as u32);
    if let (Some(leaf), Some(clim), Some(gyre), Some(reg)) = (
        val("numerics.leaf_level"),
        val("numerics.climate_level"),
        val("numerics.gyre_level"),
        val("life.regions_level"),
    ) {
        let mut p = Params::rust_defaults();
        p.leaf_level = leaf;
        p.climate_level = clim;
        p.climate.gyre_level = gyre;
        p.evolution.region_level = reg;
        if let Err(msg) = p.check_levels(leaf) {
            let f = &KNOB_DATA[0];
            return Err(DataError::new(f.name, sim_core::data::DataSource::Embedded, msg));
        }
    }
    Ok(out)
}

/// [`Params::rust_defaults`] with the data defaults applied, built once.
/// A knob whose data default has the same bits as the Rust value is left
/// untouched, so with the embedded data the result is the Rust value
/// exactly. If the data don't load, the Rust values are used and the error
/// is printed.
pub fn data_defaults() -> &'static Params {
    use std::sync::OnceLock;
    static P: OnceLock<Params> = OnceLock::new();
    P.get_or_init(|| {
        let mut p = Params::rust_defaults();
        match load_defaults() {
            Ok(rows) => {
                for (key, v) in rows {
                    if p.knob(key).map(f64::to_bits) != Some(v.to_bits())
                        && let Err(e) = p.set_knob(key, v)
                    {
                        eprintln!("knob defaults: {e}");
                    }
                }
            }
            Err(e) => eprintln!("knob defaults: {e}; using the built-in values"),
        }
        p
    })
}

// ------------------------------------------------- per-innovation knobs

/// Fields every innovation has a knob for: `life.trait.<slug>.<field>`.
const TRAIT_FIELDS: [(&str, &str, f64, f64, &str); 2] = [
    ("upkeep", "×", 0.0, 2.0, "Capacity multiplier paid for carrying it."),
    ("rarity", "×", 0.0, 100.0, "Chance it appears under a given pressure, relative (low = rare)."),
];

/// Knobs generated from the innovation table, in table order.
pub fn trait_knobs() -> &'static [Knob] {
    use std::sync::OnceLock;
    static LIST: OnceLock<Vec<Knob>> = OnceLock::new();
    LIST.get_or_init(|| {
        let mut v = Vec::new();
        for spec in crate::traits::authored().iter() {
            for (field, units, min, max, doc) in TRAIT_FIELDS {
                let key: &'static str = Box::leak(format!("life.trait.{}.{field}", spec.slug).into_boxed_str());
                v.push(Knob { key, units, si: Times::si, min, max, category: Category::Life, doc });
            }
        }
        v
    })
}

/// Display names for knobs whose key doesn't read well on its own: the
/// player-facing ones and a few cryptic ones. Every other knob's name is
/// derived from its key (see [`Knob::name`]).
const NAMES: &[(&str, &str)] = &[
    ("planet.radius", "Planet radius"),
    ("planet.ocean_volume", "Ocean volume"),
    ("planet.impact_rate", "Impact rate"),
    ("planet.impact_min_size", "Smallest impactor"),
    ("planet.impact_max_size", "Largest impactor"),
    ("planet.impact_size_exponent", "Impactor size spread"),
    ("planet.comet_fraction", "Share of comets"),
    ("planet.comet_water", "Comet water"),
    ("planet.solar_constant", "Sunlight"),
    ("planet.obliquity", "Axial tilt"),
    ("planet.rotation", "Day length"),
    ("planet.co2", "Carbon dioxide"),
    ("planet.n2", "Nitrogen"),
    ("planet.o2", "Oxygen"),
    ("planet.argon", "Argon"),
    ("planet.ch4", "Methane"),
    ("planet.impact_shielding", "Air shield vs impacts"),
    ("planet.impact_dust", "Impact dust"),
    ("atmosphere.olr_a", "Outgoing heat at 0 °C"),
    ("atmosphere.olr_b", "Outgoing heat per K"),
    ("interior.plume_rate", "Mantle plumes"),
    ("interior.mantle_vigor", "Mantle vigour"),
    ("interior.volcanic_outgassing", "Volcanic outgassing"),
    ("interior.plate_count", "Plates"),
    ("life.t_min", "Coldest life"),
    ("life.t_max", "Hottest life"),
    ("life.coupling", "Life's grip on the planet"),
];

/// Abbreviations kept upper-case in derived names.
const ACRONYMS: &[&str] = &["co2", "ch4", "o2", "n2", "sst", "olr", "itcz", "pet", "ebm"];

impl Knob {
    /// Name to show a player: hand-written for the player-facing knobs,
    /// otherwise the last part of the key in words ("impact_rate" → "Impact
    /// rate"), and "Innovation: field" for the per-innovation knobs.
    pub fn name(&self) -> String {
        name_for(self.key)
    }
}

/// Display name for a knob key (see [`Knob::name`]).
pub fn name_for(key: &str) -> String {
    if let Some((_, n)) = NAMES.iter().find(|(k, _)| *k == key) {
        return (*n).to_string();
    }
    if let Some(rest) = key.strip_prefix("life.trait.")
        && let Some((slug, field)) = rest.rsplit_once('.')
        && let Some(spec) = crate::traits::authored().iter().find(|s| s.slug == slug)
    {
        let mut n = spec.name.to_string();
        if let Some(c) = n.get_mut(0..1) {
            c.make_ascii_uppercase();
        }
        return format!("{n}: {field}");
    }
    let last = key.rsplit('.').next().unwrap_or(key);
    let words: Vec<String> = last
        .split('_')
        .enumerate()
        .map(|(i, w)| {
            if ACRONYMS.contains(&w) {
                w.to_ascii_uppercase()
            } else if i == 0 {
                let mut w = w.to_string();
                if let Some(c) = w.get_mut(0..1) {
                    c.make_ascii_uppercase();
                }
                w
            } else {
                w.to_string()
            }
        })
        .collect();
    words.join(" ")
}

/// Every knob: the fixed list, then the per-innovation ones.
pub fn all_knobs() -> impl Iterator<Item = &'static Knob> {
    KNOBS.iter().chain(trait_knobs())
}

impl Params {
    /// Set a knob from text: a plain number in the knob's unit, or a value
    /// with a unit (`"400 µbar"`, `"0.05 /Myr"`, `"1 Myr"`), converted once
    /// to the knob's unit (`units::edge::value_in`), then range-checked.
    /// The cadence knobs retired in 0c (`numerics.tectonic_step`,
    /// `numerics.climate_every_steps`, `numerics.gyre_every`; now
    /// `schedule.toml`) are unknown keys like any other.
    pub fn set_knob_text(&mut self, key: &str, text: &str) -> Result<(), KnobError> {
        let knob = all_knobs().find(|k| k.key == key).ok_or_else(|| KnobError::Unknown(key.to_string()))?;
        let value = crate::units::edge::value_in(text, knob.units).map_err(|error| KnobError::Units { key: key.to_string(), error })?;
        self.set_knob(key, value)
    }
}

impl Params {
    /// `life.trait.<slug>.<field>` → (innovation index, field).
    fn parse_trait_key(key: &str) -> Option<(usize, &str)> {
        let rest = key.strip_prefix("life.trait.")?;
        let (slug, field) = rest.rsplit_once('.')?;
        let k = crate::traits::index(slug)?;
        Some((k, field))
    }

    fn trait_knob(&self, key: &str) -> Option<f64> {
        let (k, field) = Self::parse_trait_key(key)?;
        match field {
            "upkeep" => Some(self.evolution.trait_upkeep[k]),
            "rarity" => Some(self.evolution.trait_rarity[k]),
            _ => None,
        }
    }

    fn set_trait_knob(&mut self, key: &str, value: f64) -> Result<(), KnobError> {
        let Some(knob) = trait_knobs().iter().find(|k| k.key == key) else {
            return Err(KnobError::Unknown(key.to_string()));
        };
        if !(knob.min..=knob.max).contains(&value) {
            return Err(KnobError::OutOfRange { key: knob.key, value, min: knob.min, max: knob.max });
        }
        let (k, field) = Self::parse_trait_key(key).expect("listed key parses");
        match field {
            "upkeep" => self.evolution.trait_upkeep[k] = value,
            _ => self.evolution.trait_rarity[k] = value,
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_in_range_and_keys_unique() {
        let p = Params::default();
        let mut keys = std::collections::HashSet::new();
        for k in all_knobs() {
            assert!(keys.insert(k.key), "duplicate key {}", k.key);
            let v = p.knob(k.key).unwrap();
            assert!(v >= k.min && v <= k.max, "{} = {v} outside [{}, {}]", k.key, k.min, k.max);
        }
    }

    /// The TOML defaults equal today's Rust values bit for bit, so reading
    /// them changes nothing (data-schemas finding 3; the Rust values stay
    /// until this test is the only thing that reads them).
    #[test]
    fn toml_defaults_match_rust_bit_for_bit() {
        let rust = Params::rust_defaults();
        let rows = load_defaults().expect("knob defaults load");
        assert_eq!(rows.len(), KNOBS.len());
        let mut differ = Vec::new();
        for (key, v) in &rows {
            let r = rust.knob(key).expect("a knob");
            if r.to_bits() != v.to_bits() {
                differ.push(format!("{key}: toml {v:?}, rust {r:?}"));
            }
        }
        assert!(differ.is_empty(), "TOML defaults differ from Rust:\n{}", differ.join("\n"));
        // The whole struct, knobs or not, comes out the same.
        assert_eq!(format!("{:?}", Params::default()), format!("{rust:?}"));
    }

    #[test]
    fn set_and_get() {
        let mut p = Params::default();
        p.set_knob("planet.obliquity", 45.0).unwrap();
        assert_eq!(p.climate.obliquity_deg, 45.0);
        p.set_knob("interior.plate_count", 7.0).unwrap();
        assert_eq!(p.tectonics.plate_count, 7);
        assert!(matches!(p.set_knob("planet.obliquity", 120.0), Err(KnobError::OutOfRange { .. })));
        assert!(matches!(p.set_knob("nope", 1.0), Err(KnobError::Unknown(_))));
        p.set_knob("life.trait.tool_use.rarity", 0.5).unwrap();
        assert_eq!(p.knob("life.trait.tool_use.rarity"), Some(0.5));
        assert!(matches!(p.set_knob("life.trait.tool_use.upkeep", 9.0), Err(KnobError::OutOfRange { .. })));
        assert!(matches!(p.set_knob("life.trait.nope.upkeep", 1.0), Err(KnobError::Unknown(_))));
    }
}

#[cfg(test)]
mod name_tests {
    use super::*;

    #[test]
    fn names_read_as_words() {
        assert_eq!(name_for("planet.rotation"), "Day length");
        assert_eq!(name_for("surface.hillslope_diffusivity"), "Hillslope diffusivity");
        assert_eq!(name_for("atmosphere.co2_forcing"), "CO2 forcing");
        assert_eq!(name_for("life.trait.photosynthesis.upkeep"), "Photosynthesis: upkeep");
        // Every hand-written name is for a real knob.
        for (k, _) in NAMES {
            assert!(KNOBS.iter().any(|x| x.key == *k), "{k} is not a knob");
        }
    }
}
