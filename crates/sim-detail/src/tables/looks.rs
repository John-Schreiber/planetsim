//! `looks.toml` and `weather.toml` loaders (`docs/band0-spec.md` §2.7, §5).

use std::collections::BTreeMap;

use serde::Deserialize;
use sim_core::data::{DataError, DataFile, Id, Roots, data_layers_in};

use super::materials::MaterialsTable;
use super::microclimate::MU_OUTPUTS;
use super::{ValidationContext, ValidationIssue, check_format, is_hex_colour, validate_ramp};

// --------------------------------------------------------------- looks.toml

pub fn looks_file() -> DataFile {
    sim_core::data_file!("../sim/data", "looks.toml")
}

pub const LOOK_CHANNELS: [&str; 5] = ["tint", "darken", "wetness", "cover", "glow"];

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LookSettings {
    pub max_per_tile: u32,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LookMask {
    #[serde(default)]
    pub classes: Vec<String>,
    #[serde(default)]
    pub materials: Vec<String>,
    pub land: Option<bool>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LookBinding {
    pub id: String,
    pub field: String,
    pub channel: String,
    pub ramp: Vec<[f64; 2]>,
    pub colour: Option<String>,
    pub material: Option<String>,
    #[serde(default)]
    pub mask: Option<LookMask>,
    #[serde(default)]
    pub priority: i32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LooksFile {
    format: u32,
    settings: Option<LookSettings>,
    #[serde(default)]
    binding: Vec<LookBinding>,
}

#[derive(Clone, Debug)]
pub struct LooksTable {
    pub settings: LookSettings,
    pub bindings: Vec<LookBinding>,
}

impl LooksTable {
    pub fn load() -> Result<Self, DataError> {
        Self::load_in(sim_core::data::roots())
    }

    pub fn load_in(roots: &Roots) -> Result<Self, DataError> {
        let file = looks_file();
        let layers = data_layers_in(roots, &file)?;
        let mut settings: Option<LookSettings> = None;
        let mut by_id: BTreeMap<String, LookBinding> = BTreeMap::new();
        for layer in &layers {
            let raw: LooksFile = toml::from_str(&layer.text)
                .map_err(|e| DataError::new(file.name, layer.source.clone(), e.to_string()))?;
            check_format(raw.format).map_err(|m| DataError::new(file.name, layer.source.clone(), m))?;
            if let Some(s) = raw.settings {
                if s.max_per_tile == 0 {
                    return Err(DataError::new(file.name, layer.source.clone(), "settings.max_per_tile must be >= 1"));
                }
                settings = Some(s);
            }
            let ns = layer.source.namespace();
            for mut b in raw.binding {
                let id = Id::define(&b.id, ns)
                    .map_err(|m| DataError::new(file.name, layer.source.clone(), m))?
                    .to_string();
                if by_id.contains_key(&id) {
                    return Err(DataError::new(file.name, layer.source.clone(), format!("duplicate binding id {id}")));
                }
                if !LOOK_CHANNELS.contains(&b.channel.as_str()) {
                    return Err(DataError::new(
                        file.name,
                        layer.source.clone(),
                        format!("needs Rust: {id}: unknown look channel {:?}", b.channel),
                    ));
                }
                validate_ramp(&b.ramp, true, &id).map_err(|m| DataError::new(file.name, layer.source.clone(), m))?;
                b.field = Id::parse(&b.field, ns)
                    .map_err(|m| DataError::new(file.name, layer.source.clone(), m))?
                    .to_string();
                match b.channel.as_str() {
                    "tint" | "glow" => {
                        let Some(col) = &b.colour else {
                            return Err(DataError::new(file.name, layer.source.clone(), format!("{id}: channel {} requires colour", b.channel)));
                        };
                        if !is_hex_colour(col) {
                            return Err(DataError::new(file.name, layer.source.clone(), format!("{id}: colour {col:?} must be #rrggbb")));
                        }
                    }
                    "cover" => {
                        let Some(mat) = &mut b.material else {
                            return Err(DataError::new(file.name, layer.source.clone(), format!("{id}: channel cover requires material")));
                        };
                        *mat = Id::parse(mat, ns)
                            .map_err(|m| DataError::new(file.name, layer.source.clone(), m))?
                            .to_string();
                    }
                    _ => {}
                }
                if let Some(mask) = &mut b.mask {
                    for c in &mask.classes {
                        if !matches!(c.as_str(), "rock" | "sediment" | "surface") {
                            return Err(DataError::new(file.name, layer.source.clone(), format!("{id}: unknown mask class {c:?}")));
                        }
                    }
                    for m in &mut mask.materials {
                        *m = Id::parse(m, ns)
                            .map_err(|e| DataError::new(file.name, layer.source.clone(), e))?
                            .to_string();
                    }
                }
                b.id = id.clone();
                by_id.insert(id, b);
            }
        }
        let settings = settings.ok_or_else(|| DataError::new(file.name, sim_core::data::DataSource::Embedded, "missing [settings]"))?;
        Ok(Self { settings, bindings: by_id.into_values().collect() })
    }

    pub fn validate_against(&self, materials: &MaterialsTable, ctx: &ValidationContext, issues: &mut Vec<ValidationIssue>) {
        for b in &self.bindings {
            if !ctx.fields.is_empty() && !ctx.fields.contains(&b.field) {
                issues.push(ValidationIssue::error("looks.toml", format!("{}: unknown field {}", b.id, b.field)));
            }
            if let Some(mat) = &b.material
                && !materials.contains(mat)
            {
                issues.push(ValidationIssue::error("looks.toml", format!("{}: unknown material {mat}", b.id)));
            }
            if let Some(mask) = &b.mask {
                for m in &mask.materials {
                    if !materials.contains(m) {
                        issues.push(ValidationIssue::error("looks.toml", format!("{}: unknown mask material {m}", b.id)));
                    }
                }
            }
        }
    }
}

// --------------------------------------------------------------- weather.toml

pub fn weather_file() -> DataFile {
    sim_core::data_file!("../sim/data", "weather.toml")
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum WeatherChance {
    #[serde(rename = "wet_days")]
    WetDays { mean_mm_per_wet_day: f64 },
    #[serde(rename = "humid")]
    Humid { rh_above: f64, wind_below_m_s: f64 },
    #[serde(rename = "windy_dry")]
    WindyDry { precip_below_m_yr: f64, wind_above_m_s: f64 },
    #[serde(rename = "always")]
    Always(f64),
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WeatherLook {
    pub particles: String,
    pub fog: f64,
    pub wetness: f64,
    pub gust: f64,
    pub cloud: f64,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WeatherRow {
    pub id: String,
    pub label: String,
    pub priority: i32,
    pub chance: WeatherChance,
    #[serde(default)]
    pub needs: BTreeMap<String, f64>,
    pub look: WeatherLook,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WeatherFile {
    format: u32,
    #[serde(default)]
    weather: Vec<WeatherRow>,
}

#[derive(Clone, Debug)]
pub struct WeatherTable {
    pub rows: Vec<WeatherRow>,
}

impl WeatherTable {
    pub fn load() -> Result<Self, DataError> {
        Self::load_in(sim_core::data::roots())
    }

    pub fn load_in(roots: &Roots) -> Result<Self, DataError> {
        let file = weather_file();
        let layers = data_layers_in(roots, &file)?;
        let mut by_id: BTreeMap<String, WeatherRow> = BTreeMap::new();
        for layer in &layers {
            let raw: WeatherFile = toml::from_str(&layer.text)
                .map_err(|e| DataError::new(file.name, layer.source.clone(), e.to_string()))?;
            check_format(raw.format).map_err(|m| DataError::new(file.name, layer.source.clone(), m))?;
            let ns = layer.source.namespace();
            for mut w in raw.weather {
                let id = Id::define(&w.id, ns)
                    .map_err(|m| DataError::new(file.name, layer.source.clone(), m))?
                    .to_string();
                if by_id.contains_key(&id) {
                    return Err(DataError::new(file.name, layer.source.clone(), format!("duplicate weather id {id}")));
                }
                match &w.chance {
                    WeatherChance::WetDays { mean_mm_per_wet_day } if *mean_mm_per_wet_day <= 0.0 => {
                        return Err(DataError::new(file.name, layer.source.clone(), format!("{id}: mean_mm_per_wet_day must be positive")));
                    }
                    WeatherChance::Always(p) if !(0.0..=1.0).contains(p) => {
                        return Err(DataError::new(file.name, layer.source.clone(), format!("{id}: always chance outside 0..=1")));
                    }
                    _ => {}
                }
                for key in w.needs.keys() {
                    let base = key.strip_suffix("_above").or_else(|| key.strip_suffix("_below"));
                    match base {
                        Some(name) if MU_OUTPUTS.contains(&name) => {}
                        _ => {
                            return Err(DataError::new(
                                file.name,
                                layer.source.clone(),
                                format!("needs Rust: {id}: unknown weather needs key {key:?}"),
                            ));
                        }
                    }
                }
                if !matches!(w.look.particles.as_str(), "rain" | "snow" | "dust" | "none") {
                    return Err(DataError::new(
                        file.name,
                        layer.source.clone(),
                        format!("needs Rust: {id}: unknown particles {:?}", w.look.particles),
                    ));
                }
                if !(0.0..=1.0).contains(&w.look.fog)
                    || !(0.0..=1.0).contains(&w.look.wetness)
                    || !(0.0..=1.0).contains(&w.look.cloud)
                    || w.look.gust < 0.0
                {
                    return Err(DataError::new(file.name, layer.source.clone(), format!("{id}: look channel out of range")));
                }
                w.id = id.clone();
                by_id.insert(id, w);
            }
        }
        if !by_id.contains_key("core:clear") {
            return Err(DataError::new(file.name, sim_core::data::DataSource::Embedded, "missing core:clear fallback"));
        }
        let mut rows: Vec<WeatherRow> = by_id.into_values().collect();
        rows.sort_by(|a, b| b.priority.cmp(&a.priority).then_with(|| a.id.cmp(&b.id)));
        Ok(Self { rows })
    }
}
