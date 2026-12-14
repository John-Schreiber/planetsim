//! `microclimate.toml` loader (`docs/microclimate-spec.md`).

use std::collections::BTreeMap;

use serde::Deserialize;
use sim_core::data::{DataError, DataFile, Id, Roots, data_layers_in};

use super::{ValidationContext, ValidationIssue, check_format, validate_ramp};

pub fn microclimate_file() -> DataFile {
    sim_core::data_file!("../sim/data", "microclimate.toml")
}

/// All µ outputs (climatological + "now" layer, `docs/microclimate-spec.md` §1.3).
pub const MU_OUTPUTS: [&str; 13] = [
    "local_temperature",
    "growing_temperature",
    "local_moisture",
    "frost_frequency",
    "snow_persistence",
    "snow_fraction",
    "snow_depth",
    "wind_exposure",
    "spray",
    "floor_light",
    "fog_frequency",
    "insolation",
    "dtr",
];

/// Climatological µ outputs (valid targets for `[[modifier]]` and `[[life_response]]`).
pub const MU_CLIMATOLOGY_OUTPUTS: [&str; 12] = [
    "local_temperature",
    "growing_temperature",
    "local_moisture",
    "frost_frequency",
    "snow_persistence",
    "snow_fraction",
    "wind_exposure",
    "spray",
    "floor_light",
    "fog_frequency",
    "insolation",
    "dtr",
];

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MuSettings {
    pub max_modifiers: u32,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MuReference {
    pub air_height_m: f64,
    pub wind_height_m: f64,
    pub cp_air_j_kg_k: f64,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MuTerrain {
    pub grid: u32,
    pub horizon_grid: u32,
    pub insolation_scale_m: f64,
    pub horizon_azimuths: u32,
    pub horizon_near_m: f64,
    pub horizon_far_m: f64,
    pub sx_dmax_m: f64,
    pub tpi_radii_m: Vec<f64>,
    pub shore_reach_m: f64,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CloudLaw {
    pub a: f64,
    pub b: f64,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CloudDiffuse {
    pub base: f64,
    pub gain: f64,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MuRadiation {
    pub clear_transmissivity: f64,
    pub diffuse_coeff: f64,
    pub cloud: CloudLaw,
    pub cloud_diffuse: CloudDiffuse,
    pub air_k_per_w_m2: f64,
    pub wind_mixing_m_s: f64,
    pub surface_albedo: f64,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SynopticSd {
    pub base: f64,
    pub per_amplitude: f64,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MuDiurnal {
    pub dtr_clear_k: f64,
    pub dtr_cloud_damp: f64,
    pub dtr_moist_damp: f64,
    pub dtr_day_exp: f64,
    pub tmax_solar_h: f64,
    pub night_decay_h: f64,
    pub synoptic_sd_k: SynopticSd,
    pub year_samples: u32,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MuPooling {
    pub pool_k: f64,
    pub pool_max_k: f64,
    pub closed_gain: f64,
    pub calm_wind_m_s: f64,
    pub inversion_max_m: f64,
    pub thermal_belt_k: f64,
    pub night_mean_share: f64,
    pub ramp_k: f64,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MuFrost {
    pub frost_c: f64,
    pub growing_c: f64,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WindSpeedup {
    pub ridge: f64,
    pub escarpment: f64,
    pub cap: f64,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoughnessZ0 {
    pub bare_m: f64,
    pub snow_m: f64,
    pub water_m: f64,
    pub over_height: f64,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MuWind {
    pub speedup: WindSpeedup,
    pub sx_full_deg: f64,
    pub shelter_min: f64,
    pub exposure_range: [f64; 2],
    pub variable_wind_m_s: f64,
    pub valley_steering: f64,
    pub z0: RoughnessZ0,
    pub foehn_share: f64,
    pub foehn_min_drop_m: f64,
    pub foehn_fetch_m: f64,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Magnus {
    pub a: f64,
    pub b_c: f64,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SeaFog {
    pub contrast_k: f64,
    pub inland_m: f64,
    pub top_m: f64,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FogDensity {
    pub radiation: f64,
    pub immersion: f64,
    pub sea: f64,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MuFog {
    pub magnus: Magnus,
    pub lcl_m_per_k: f64,
    pub immersion_band_m: f64,
    pub radiation_ramp_k: f64,
    pub burn_off_h: f64,
    pub sea: SeaFog,
    pub density: FogDensity,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MuSnow {
    pub rain_snow_c: f64,
    pub rain_snow_width_k: f64,
    pub ddf_mm_k_day: f64,
    pub rad_melt_mm_k_day_w: f64,
    pub snow_albedo: f64,
    pub density_kg_m3: f64,
    pub transport_wind: f64,
    pub drift_gain: f64,
    pub scour: f64,
    pub shed_slope: [f64; 2],
    pub avalanche_slope: [f64; 2],
    pub interception: f64,
    pub carryover_years: f64,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MuMoisture {
    pub twi_ref: f64,
    pub twi_gain: f64,
    pub hand_wet_m: f64,
    pub hand_width_m: f64,
    pub sun_dry_per_w_m2: f64,
    pub wetland_slope: f64,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MuSpray {
    pub distance_m: f64,
    pub height_m: f64,
    pub wave_ref_w_m: f64,
    pub onshore_min: f64,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MuCanopy {
    pub extinction: f64,
    pub lai_closed: f64,
    pub tmax_offset_k: f64,
    pub tmin_offset_k: f64,
    pub wind_attenuation: f64,
    pub floor_height_m: f64,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RebakeTolerance {
    pub temperature_k: f64,
    pub moisture: f64,
    pub snow_m: f64,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MuView {
    pub season: String,
    pub now_update_s: f64,
    pub rebake_tolerance: RebakeTolerance,
    pub rebake_per_s: u32,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MuLifeResponse {
    pub id: String,
    pub output: String,
    pub stat: String,
    pub curve: String,
    pub strata: Vec<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MuModifier {
    pub id: String,
    pub field: String,
    pub output: String,
    pub op: String,
    pub ramp: Vec<[f64; 2]>,
    #[serde(default)]
    pub priority: i32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MicroclimateFile {
    format: u32,
    settings: Option<MuSettings>,
    reference: Option<MuReference>,
    terrain: Option<MuTerrain>,
    radiation: Option<MuRadiation>,
    diurnal: Option<MuDiurnal>,
    pooling: Option<MuPooling>,
    frost: Option<MuFrost>,
    wind: Option<MuWind>,
    fog: Option<MuFog>,
    snow: Option<MuSnow>,
    moisture: Option<MuMoisture>,
    spray: Option<MuSpray>,
    canopy: Option<MuCanopy>,
    view: Option<MuView>,
    #[serde(default)]
    life_response: Vec<MuLifeResponse>,
    #[serde(default)]
    modifier: Vec<MuModifier>,
}

#[derive(Clone, Debug)]
pub struct MicroclimateTable {
    pub settings: MuSettings,
    pub reference: MuReference,
    pub terrain: MuTerrain,
    pub radiation: MuRadiation,
    pub diurnal: MuDiurnal,
    pub pooling: MuPooling,
    pub frost: MuFrost,
    pub wind: MuWind,
    pub fog: MuFog,
    pub snow: MuSnow,
    pub moisture: MuMoisture,
    pub spray: MuSpray,
    pub canopy: MuCanopy,
    pub view: MuView,
    pub life_responses: Vec<MuLifeResponse>,
    pub modifiers: Vec<MuModifier>,
}

impl MicroclimateTable {
    pub fn load() -> Result<Self, DataError> {
        Self::load_in(sim_core::data::roots())
    }

    pub fn load_in(roots: &Roots) -> Result<Self, DataError> {
        let file = microclimate_file();
        let layers = data_layers_in(roots, &file)?;
        let mut settings = None;
        let mut reference = None;
        let mut terrain = None;
        let mut radiation = None;
        let mut diurnal = None;
        let mut pooling = None;
        let mut frost = None;
        let mut wind = None;
        let mut fog = None;
        let mut snow = None;
        let mut moisture = None;
        let mut spray = None;
        let mut canopy = None;
        let mut view = None;
        let mut responses: BTreeMap<String, MuLifeResponse> = BTreeMap::new();
        let mut modifiers: BTreeMap<String, MuModifier> = BTreeMap::new();

        for layer in &layers {
            let raw: MicroclimateFile = toml::from_str(&layer.text)
                .map_err(|e| DataError::new(file.name, layer.source.clone(), e.to_string()))?;
            check_format(raw.format).map_err(|m| DataError::new(file.name, layer.source.clone(), m))?;
            if let Some(x) = raw.settings { settings = Some(x); }
            if let Some(x) = raw.reference { reference = Some(x); }
            if let Some(x) = raw.terrain { terrain = Some(x); }
            if let Some(x) = raw.radiation { radiation = Some(x); }
            if let Some(x) = raw.diurnal { diurnal = Some(x); }
            if let Some(x) = raw.pooling { pooling = Some(x); }
            if let Some(x) = raw.frost { frost = Some(x); }
            if let Some(x) = raw.wind { wind = Some(x); }
            if let Some(x) = raw.fog { fog = Some(x); }
            if let Some(x) = raw.snow { snow = Some(x); }
            if let Some(x) = raw.moisture { moisture = Some(x); }
            if let Some(x) = raw.spray { spray = Some(x); }
            if let Some(x) = raw.canopy { canopy = Some(x); }
            if let Some(x) = raw.view { view = Some(x); }

            let ns = layer.source.namespace();
            for mut r in raw.life_response {
                let id = Id::define(&r.id, ns)
                    .map_err(|m| DataError::new(file.name, layer.source.clone(), m))?
                    .to_string();
                if responses.contains_key(&id) {
                    return Err(DataError::new(file.name, layer.source.clone(), format!("duplicate life_response {id}")));
                }
                if !MU_CLIMATOLOGY_OUTPUTS.contains(&r.output.as_str()) {
                    return Err(DataError::new(
                        file.name,
                        layer.source.clone(),
                        format!("needs Rust: {id}: unknown climatological µ output {:?}", r.output),
                    ));
                }
                if !matches!(r.curve.as_str(), "gaussian" | "limit") {
                    return Err(DataError::new(
                        file.name,
                        layer.source.clone(),
                        format!("needs Rust: {id}: unknown life_response curve {:?}", r.curve),
                    ));
                }
                if r.strata.is_empty() || r.strata.iter().any(|s| !matches!(s.as_str(), "open" | "floor")) {
                    return Err(DataError::new(file.name, layer.source.clone(), format!("{id}: invalid strata {:?}", r.strata)));
                }
                r.id = id.clone();
                responses.insert(id, r);
            }
            for mut m in raw.modifier {
                let id = Id::define(&m.id, ns)
                    .map_err(|e| DataError::new(file.name, layer.source.clone(), e))?
                    .to_string();
                if modifiers.contains_key(&id) {
                    return Err(DataError::new(file.name, layer.source.clone(), format!("duplicate modifier {id}")));
                }
                if !MU_CLIMATOLOGY_OUTPUTS.contains(&m.output.as_str()) {
                    return Err(DataError::new(
                        file.name,
                        layer.source.clone(),
                        format!("needs Rust: {id}: unknown climatological µ output {:?}", m.output),
                    ));
                }
                if !matches!(m.op.as_str(), "add" | "scale") {
                    return Err(DataError::new(file.name, layer.source.clone(), format!("{id}: unknown modifier op {:?}", m.op)));
                }
                m.field = Id::parse(&m.field, ns)
                    .map_err(|e| DataError::new(file.name, layer.source.clone(), e))?
                    .to_string();
                validate_ramp(&m.ramp, false, &id).map_err(|e| DataError::new(file.name, layer.source.clone(), e))?;
                m.id = id.clone();
                modifiers.insert(id, m);
            }
        }

        let err = |sec: &str| DataError::new(file.name, sim_core::data::DataSource::Embedded, format!("missing [{sec}]"));
        let t = Self {
            settings: settings.ok_or_else(|| err("settings"))?,
            reference: reference.ok_or_else(|| err("reference"))?,
            terrain: terrain.ok_or_else(|| err("terrain"))?,
            radiation: radiation.ok_or_else(|| err("radiation"))?,
            diurnal: diurnal.ok_or_else(|| err("diurnal"))?,
            pooling: pooling.ok_or_else(|| err("pooling"))?,
            frost: frost.ok_or_else(|| err("frost"))?,
            wind: wind.ok_or_else(|| err("wind"))?,
            fog: fog.ok_or_else(|| err("fog"))?,
            snow: snow.ok_or_else(|| err("snow"))?,
            moisture: moisture.ok_or_else(|| err("moisture"))?,
            spray: spray.ok_or_else(|| err("spray"))?,
            canopy: canopy.ok_or_else(|| err("canopy"))?,
            view: view.ok_or_else(|| err("view"))?,
            life_responses: responses.into_values().collect(),
            modifiers: modifiers.into_values().collect(),
        };

        // Sanity checks on physical constants.
        if t.terrain.grid < 3 || t.terrain.horizon_grid < 3 || t.terrain.horizon_azimuths < 4 {
            return Err(DataError::new(file.name, sim_core::data::DataSource::Embedded, "[terrain]: grid/horizon_grid >= 3 and horizon_azimuths >= 4 required"));
        }
        if t.snow.rain_snow_width_k <= 0.0 || t.snow.density_kg_m3 <= 0.0 || t.snow.shed_slope[0] >= t.snow.shed_slope[1] {
            return Err(DataError::new(file.name, sim_core::data::DataSource::Embedded, "[snow]: invalid snow parameters"));
        }
        if !matches!(t.view.season.as_str(), "median" | "summer" | "winter" | "running") {
            return Err(DataError::new(file.name, sim_core::data::DataSource::Embedded, format!("[view]: unknown season {:?}", t.view.season)));
        }
        if t.wind.exposure_range[0] <= 0.0 || t.wind.exposure_range[0] >= t.wind.exposure_range[1] {
            return Err(DataError::new(file.name, sim_core::data::DataSource::Embedded, "[wind]: exposure_range must be 0 < min < max"));
        }
        Ok(t)
    }

    pub fn validate_against(&self, ctx: &ValidationContext, issues: &mut Vec<ValidationIssue>) {
        for m in &self.modifiers {
            if !ctx.fields.is_empty() && !ctx.fields.contains(&m.field) {
                issues.push(ValidationIssue::error("microclimate.toml", format!("{}: unknown field {}", m.id, m.field)));
            }
        }
    }
}
