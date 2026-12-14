//! Scene presets (`crates/sim/data/scenes.toml`) and the placeholder adapter
//! (`docs/band0-spec.md` §5, `docs/layer1-plan.md` §2 Step 1c).
//!
//! Until outer layers (0e rock columns, layer 2–4) supply every input,
//! [`PlaceholderAdapter`] fills each input from the real source where present
//! and from the nearest preset where absent, recording which source supplied
//! every field so the debug overlay can display it.

use std::collections::BTreeMap;

use serde::Deserialize;
use sim_core::data::{DataError, DataFile, Id, Roots, data_layers_in};

use crate::tables::{BandsTable, MarksTable, MaterialsTable, RolesTable, ValidationIssue, WeatherTable, check_format};

pub fn scenes_file() -> DataFile {
    sim_core::data_file!("../sim/data", "scenes.toml")
}

/// The twelve required core presets (6 band 0 + 6 band 1).
pub const CORE_SCENE_IDS: [&str; 12] = [
    "core:lava_field",
    "core:mat_shore",
    "core:burned_slope",
    "core:weird_forest",
    "core:karst_upland",
    "core:glacier_front",
    "core:river_reach",
    "core:surf_coast",
    "core:fault_fans",
    "core:alpine_slope",
    "core:stand_mosaic",
    "core:grazed_plain",
];

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CameraPose {
    pub eye_m: [f64; 3],
    pub look_at_m: [f64; 3],
    pub fov_deg: f64,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SunPose {
    pub azimuth_deg: f64,
    pub elevation_deg: f64,
    pub irradiance_w_m2: f64,
}

/// Complete merged input set for band 0 (§2) and band 1 (§2).
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SceneInputs {
    pub elevation_m: f64,
    pub slope: f64,
    pub relief_m: f64,
    pub temperature_c: f64,
    pub temperature_amplitude_k: f64,
    pub precipitation_m_yr: f64,
    pub precipitation_seasonality: f64,
    pub precipitation_phase: f64,
    pub humidity: f64,
    pub cloud_fraction: f64,
    pub wind_m_s: [f64; 2],
    pub wind_gust_m_s: f64,
    pub rain_erosivity: f64,
    pub aridity: f64,
    pub soil_moisture: f64,
    pub discharge_m3_s: f64,
    pub discharge_variability: f64,
    pub erosion_rate_m_yr: f64,
    pub suspended_sediment_kg_m3: f64,
    pub ice_m: f64,
    pub ice_velocity_m_yr: f64,
    pub mass_balance_m_yr: f64,
    pub regolith_m: f64,
    pub soil_organic_kg_m2: f64,
    pub salinity_g_kg: f64,
    pub fire_regime_yr: f64,
    pub wave_energy_w_m: f64,
    pub wave_period_s: f64,
    pub wave_direction_deg: f64,
    pub life_cover: f64,
    pub latitude_deg: f64,
    pub top_material: String,
    pub sub_material: String,
    pub surface_material: Option<String>,
    pub bedding_dip_deg: f64,
    pub exposure_age_yr: f64,
    #[serde(default)]
    pub roles: Vec<String>,
    #[serde(default)]
    pub mark_kinds: Vec<String>,
    pub weather: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScenePreset {
    pub id: String,
    pub label: String,
    pub band: String,
    pub seed: u64,
    pub camera: CameraPose,
    pub sun: SunPose,
    pub inputs: SceneInputs,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ScenesFile {
    format: u32,
    #[serde(default)]
    scene: Vec<ScenePreset>,
}

#[derive(Clone, Debug)]
pub struct ScenesTable {
    pub scenes: Vec<ScenePreset>,
}

impl ScenesTable {
    pub fn load() -> Result<Self, DataError> {
        Self::load_in(sim_core::data::roots())
    }

    pub fn load_in(roots: &Roots) -> Result<Self, DataError> {
        let file = scenes_file();
        let layers = data_layers_in(roots, &file)?;
        let mut by_id: BTreeMap<String, ScenePreset> = BTreeMap::new();
        for layer in &layers {
            let raw: ScenesFile = toml::from_str(&layer.text)
                .map_err(|e| DataError::new(file.name, layer.source.clone(), e.to_string()))?;
            check_format(raw.format).map_err(|m| DataError::new(file.name, layer.source.clone(), m))?;
            let ns = layer.source.namespace();
            for mut s in raw.scene {
                let id = Id::define(&s.id, ns)
                    .map_err(|m| DataError::new(file.name, layer.source.clone(), m))?
                    .to_string();
                if by_id.contains_key(&id) {
                    return Err(DataError::new(file.name, layer.source.clone(), format!("duplicate scene id {id}")));
                }
                s.band = Id::parse(&s.band, sim_core::data::CORE)
                    .map_err(|m| DataError::new(file.name, layer.source.clone(), m))?
                    .to_string();
                if !(10.0..=140.0).contains(&s.camera.fov_deg) {
                    return Err(DataError::new(file.name, layer.source.clone(), format!("{id}: camera.fov_deg outside 10..=140")));
                }
                if !(-10.0..=90.0).contains(&s.sun.elevation_deg) || s.sun.irradiance_w_m2 < 0.0 {
                    return Err(DataError::new(file.name, layer.source.clone(), format!("{id}: invalid sun pose")));
                }
                let inp = &mut s.inputs;
                if !(0.0..=1.0).contains(&inp.humidity)
                    || !(0.0..=1.0).contains(&inp.cloud_fraction)
                    || !(0.0..=1.0).contains(&inp.soil_moisture)
                    || !(0.0..=1.0).contains(&inp.life_cover)
                    || !(0.0..=1.0).contains(&inp.precipitation_seasonality)
                    || !(0.0..=1.0).contains(&inp.precipitation_phase)
                    || !(-90.0..=90.0).contains(&inp.latitude_deg)
                {
                    return Err(DataError::new(file.name, layer.source.clone(), format!("{id}: normalised input out of range")));
                }
                inp.top_material = Id::parse(&inp.top_material, ns)
                    .map_err(|m| DataError::new(file.name, layer.source.clone(), m))?
                    .to_string();
                inp.sub_material = Id::parse(&inp.sub_material, ns)
                    .map_err(|m| DataError::new(file.name, layer.source.clone(), m))?
                    .to_string();
                if let Some(sm) = &mut inp.surface_material {
                    *sm = Id::parse(sm, ns)
                        .map_err(|m| DataError::new(file.name, layer.source.clone(), m))?
                        .to_string();
                }
                for r in &mut inp.roles {
                    *r = Id::parse(r, ns)
                        .map_err(|m| DataError::new(file.name, layer.source.clone(), m))?
                        .to_string();
                }
                for k in &mut inp.mark_kinds {
                    *k = Id::parse(k, ns)
                        .map_err(|m| DataError::new(file.name, layer.source.clone(), m))?
                        .to_string();
                }
                inp.weather = Id::parse(&inp.weather, ns)
                    .map_err(|m| DataError::new(file.name, layer.source.clone(), m))?
                    .to_string();
                s.id = id.clone();
                by_id.insert(id, s);
            }
        }
        // Preserve canonical order for core presets, then any extra/mod presets sorted.
        let mut scenes = Vec::with_capacity(by_id.len());
        for &cid in &CORE_SCENE_IDS {
            if let Some(s) = by_id.remove(cid) {
                scenes.push(s);
            } else {
                return Err(DataError::new(
                    file.name,
                    sim_core::data::DataSource::Embedded,
                    format!("missing required core preset {cid}"),
                ));
            }
        }
        scenes.extend(by_id.into_values());
        Ok(Self { scenes })
    }

    pub fn get(&self, id: &str) -> Option<&ScenePreset> {
        self.scenes.iter().find(|s| s.id == id)
    }

    pub fn validate_against(
        &self,
        bands: &BandsTable,
        materials: &MaterialsTable,
        roles: &RolesTable,
        marks: &MarksTable,
        weather: &WeatherTable,
        issues: &mut Vec<ValidationIssue>,
    ) {
        let role_ids: std::collections::BTreeSet<&str> = roles.roles.iter().map(|r| r.id.as_str()).collect();
        let mark_ids: std::collections::BTreeSet<&str> = marks.kinds.iter().map(|k| k.id.as_str()).collect();
        let weather_ids: std::collections::BTreeSet<&str> = weather.rows.iter().map(|w| w.id.as_str()).collect();

        for s in &self.scenes {
            if !bands.has_band(&s.band) {
                issues.push(ValidationIssue::error("scenes.toml", format!("{}: unknown band {}", s.id, s.band)));
            }
            if !materials.contains(&s.inputs.top_material) {
                issues.push(ValidationIssue::error("scenes.toml", format!("{}: unknown top_material {}", s.id, s.inputs.top_material)));
            }
            if !materials.contains(&s.inputs.sub_material) {
                issues.push(ValidationIssue::error("scenes.toml", format!("{}: unknown sub_material {}", s.id, s.inputs.sub_material)));
            }
            if let Some(sm) = &s.inputs.surface_material
                && !materials.contains(sm)
            {
                issues.push(ValidationIssue::error("scenes.toml", format!("{}: unknown surface_material {sm}", s.id)));
            }
            for r in &s.inputs.roles {
                if !role_ids.contains(r.as_str()) {
                    issues.push(ValidationIssue::error("scenes.toml", format!("{}: unknown role {r}", s.id)));
                }
            }
            for k in &s.inputs.mark_kinds {
                if !mark_ids.contains(k.as_str()) {
                    issues.push(ValidationIssue::error("scenes.toml", format!("{}: unknown mark kind {k}", s.id)));
                }
            }
            if !weather_ids.contains(s.inputs.weather.as_str()) {
                issues.push(ValidationIssue::error("scenes.toml", format!("{}: unknown weather {}", s.id, s.inputs.weather)));
            }
        }
    }
}

// ------------------------------------------------------- Placeholder adapter

/// Whether a resolved input came from the real simulation or a scene preset.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InputSource {
    Real,
    Placeholder(String),
}

/// Real inputs available at a point (every field is optional; missing ones
/// fall back to the nearest scene preset).
#[derive(Clone, Debug, Default)]
pub struct PartialSimInputs {
    pub elevation_m: Option<f64>,
    pub slope: Option<f64>,
    pub relief_m: Option<f64>,
    pub temperature_c: Option<f64>,
    pub temperature_amplitude_k: Option<f64>,
    pub precipitation_m_yr: Option<f64>,
    pub precipitation_seasonality: Option<f64>,
    pub precipitation_phase: Option<f64>,
    pub humidity: Option<f64>,
    pub cloud_fraction: Option<f64>,
    pub wind_m_s: Option<[f64; 2]>,
    pub wind_gust_m_s: Option<f64>,
    pub rain_erosivity: Option<f64>,
    pub aridity: Option<f64>,
    pub soil_moisture: Option<f64>,
    pub discharge_m3_s: Option<f64>,
    pub discharge_variability: Option<f64>,
    pub erosion_rate_m_yr: Option<f64>,
    pub suspended_sediment_kg_m3: Option<f64>,
    pub ice_m: Option<f64>,
    pub ice_velocity_m_yr: Option<f64>,
    pub mass_balance_m_yr: Option<f64>,
    pub regolith_m: Option<f64>,
    pub soil_organic_kg_m2: Option<f64>,
    pub salinity_g_kg: Option<f64>,
    pub fire_regime_yr: Option<f64>,
    pub wave_energy_w_m: Option<f64>,
    pub wave_period_s: Option<f64>,
    pub wave_direction_deg: Option<f64>,
    pub life_cover: Option<f64>,
    pub latitude_deg: Option<f64>,
    pub top_material: Option<String>,
    pub sub_material: Option<String>,
    pub surface_material: Option<Option<String>>,
    pub bedding_dip_deg: Option<f64>,
    pub exposure_age_yr: Option<f64>,
}

/// Resolved inputs plus provenance per field (for the debug overlay).
#[derive(Clone, Debug)]
pub struct ResolvedInputs {
    pub preset_id: String,
    pub inputs: SceneInputs,
    pub sources: BTreeMap<&'static str, InputSource>,
}

impl ResolvedInputs {
    pub fn real_count(&self) -> usize {
        self.sources.values().filter(|s| matches!(s, InputSource::Real)).count()
    }

    pub fn total_count(&self) -> usize {
        self.sources.len()
    }

    /// Short debug overlay lines listing provenance (real vs preset).
    pub fn overlay_summary(&self) -> String {
        format!(
            "inputs: {}/{} real (fallback preset {})",
            self.real_count(),
            self.total_count(),
            self.preset_id
        )
    }
}

/// Fills missing inputs from the nearest preset in [`ScenesTable`].
pub struct PlaceholderAdapter<'a> {
    table: &'a ScenesTable,
}

impl<'a> PlaceholderAdapter<'a> {
    pub fn new(table: &'a ScenesTable) -> Self {
        Self { table }
    }

    /// Pick the nearest preset to `real` (by normalised climate/elevation/ice/
    /// wave/cover distance) when `preferred` is `None`.
    pub fn nearest_preset(&self, real: &PartialSimInputs) -> &'a ScenePreset {
        self.table
            .scenes
            .iter()
            .min_by(|a, b| {
                let da = preset_distance(&a.inputs, real);
                let db = preset_distance(&b.inputs, real);
                da.total_cmp(&db)
            })
            .expect("ScenesTable has at least one preset")
    }

    /// Resolve `real` against `preferred` (if named and present) or the nearest
    /// preset, recording `Real` vs `Placeholder(preset_id)` for every input.
    pub fn resolve(&self, real: &PartialSimInputs, preferred: Option<&str>) -> ResolvedInputs {
        let preset = preferred
            .and_then(|id| self.table.get(id))
            .unwrap_or_else(|| self.nearest_preset(real));
        let pid = preset.id.clone();
        let mut out = preset.inputs.clone();
        let mut sources = BTreeMap::new();

        macro_rules! fill {
            ($field:ident) => {
                if let Some(v) = real.$field.clone() {
                    out.$field = v;
                    sources.insert(stringify!($field), InputSource::Real);
                } else {
                    sources.insert(stringify!($field), InputSource::Placeholder(pid.clone()));
                }
            };
        }

        fill!(elevation_m);
        fill!(slope);
        fill!(relief_m);
        fill!(temperature_c);
        fill!(temperature_amplitude_k);
        fill!(precipitation_m_yr);
        fill!(precipitation_seasonality);
        fill!(precipitation_phase);
        fill!(humidity);
        fill!(cloud_fraction);
        fill!(wind_m_s);
        fill!(wind_gust_m_s);
        fill!(rain_erosivity);
        fill!(aridity);
        fill!(soil_moisture);
        fill!(discharge_m3_s);
        fill!(discharge_variability);
        fill!(erosion_rate_m_yr);
        fill!(suspended_sediment_kg_m3);
        fill!(ice_m);
        fill!(ice_velocity_m_yr);
        fill!(mass_balance_m_yr);
        fill!(regolith_m);
        fill!(soil_organic_kg_m2);
        fill!(salinity_g_kg);
        fill!(fire_regime_yr);
        fill!(wave_energy_w_m);
        fill!(wave_period_s);
        fill!(wave_direction_deg);
        fill!(life_cover);
        fill!(latitude_deg);
        fill!(top_material);
        fill!(sub_material);
        fill!(surface_material);
        fill!(bedding_dip_deg);
        fill!(exposure_age_yr);

        ResolvedInputs { preset_id: pid, inputs: out, sources }
    }
}

fn preset_distance(p: &SceneInputs, r: &PartialSimInputs) -> f64 {
    let mut d2 = 0.0;
    let mut term = |opt: Option<f64>, pv: f64, scale: f64| {
        if let Some(v) = opt {
            let x = (v - pv) / scale;
            d2 += x * x;
        }
    };
    term(r.elevation_m, p.elevation_m, 1000.0);
    term(r.temperature_c, p.temperature_c, 15.0);
    term(r.precipitation_m_yr, p.precipitation_m_yr, 1.0);
    term(r.ice_m, p.ice_m, 10.0);
    term(r.wave_energy_w_m, p.wave_energy_w_m, 5000.0);
    term(r.life_cover, p.life_cover, 0.5);
    term(r.slope, p.slope, 0.25);
    d2
}
