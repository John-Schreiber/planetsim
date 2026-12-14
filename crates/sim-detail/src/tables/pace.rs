//! `app/assets/pace.toml` loader (`docs/pace-spec.md`).

use std::collections::BTreeMap;

use serde::Deserialize;
use sim_core::data::{DataError, DataFile, Id, Roots, data_layers_in};

use super::{ValidationContext, ValidationIssue, check_format};

pub fn pace_file() -> DataFile {
    sim_core::data_file!("../../app/assets", "pace.toml")
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PresentationConfig {
    pub lag_keys: u32,
    pub max_keys_per_s: u32,
    pub margin_min_s: f64,
    pub margin_jitter_k: f64,
    pub jitter_window_s: f64,
    pub catch_up_s: f64,
    pub max_speed_dev: f64,
    pub max_delay_s: f64,
    pub extrapolate_max: f64,
    pub correction_s: f64,
    pub slots: u32,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ControllerConfig {
    pub default_mode: String,
    pub seconds_per_decision: f64,
    pub pace_ease_s: f64,
    pub mode_ease_s: f64,
    pub bias_ease_s: f64,
    pub bias_min: f64,
    pub bias_max: f64,
    pub bias_step: f64,
    pub pause_ease_s: f64,
    pub resume_ease_s: f64,
    pub max_bank_ticks: f64,
    pub cost_window_s: f64,
    pub cost_quantile: f64,
    pub cpu_share: f64,
    pub cpu_down_ease_s: f64,
    pub cpu_up_ease_s: f64,
    pub cpu_mark_ratio: f64,
    pub cpu_mark_after_s: f64,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ViewFactorConfig {
    pub exponent: f64,
    pub floor: f64,
    pub ease_s: f64,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ForecastConfig {
    pub every_s: f64,
    pub horizon_myr: f64,
    pub min_ensembles: f64,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EventsConfig {
    pub max_per_s: f64,
    pub hold_rule: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EraRow {
    pub id: String,
    pub enter: String,
    pub blend_by: Option<String>,
    pub full: Option<f64>,
    pub decisions_per_100myr: f64,
    pub snowglobe_myr_s: f64,
    #[serde(default)]
    pub planned: bool,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EaseRow {
    pub id: String,
    pub what: String,
    pub curve: String,
    pub wall_s: Option<f64>,
    pub wall_s_from: Option<String>,
    pub min_ticks: Option<f64>,
    pub min_ticks_from: Option<String>,
    pub max_wall_s: f64,
    pub paused: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PaceFile {
    format: u32,
    presentation: Option<PresentationConfig>,
    controller: Option<ControllerConfig>,
    view_factor: Option<ViewFactorConfig>,
    forecast: Option<ForecastConfig>,
    events: Option<EventsConfig>,
    #[serde(default)]
    era: Vec<EraRow>,
    #[serde(default)]
    ease: Vec<EaseRow>,
}

#[derive(Clone, Debug)]
pub struct PaceTable {
    pub presentation: PresentationConfig,
    pub controller: ControllerConfig,
    pub view_factor: ViewFactorConfig,
    pub forecast: ForecastConfig,
    pub events: EventsConfig,
    pub eras: Vec<EraRow>,
    pub eases: Vec<EaseRow>,
}

impl PaceTable {
    pub fn load() -> Result<Self, DataError> {
        Self::load_in(sim_core::data::roots())
    }

    pub fn load_in(roots: &Roots) -> Result<Self, DataError> {
        let file = pace_file();
        let layers = data_layers_in(roots, &file)?;
        let mut presentation = None;
        let mut controller = None;
        let mut view_factor = None;
        let mut forecast = None;
        let mut events = None;
        let mut eras = Vec::new();
        let mut era_seen = BTreeMap::new();
        let mut eases: BTreeMap<String, EaseRow> = BTreeMap::new();

        for layer in &layers {
            let raw: PaceFile = toml::from_str(&layer.text)
                .map_err(|e| DataError::new(file.name, layer.source.clone(), e.to_string()))?;
            check_format(raw.format).map_err(|m| DataError::new(file.name, layer.source.clone(), m))?;
            if let Some(x) = raw.presentation { presentation = Some(x); }
            if let Some(x) = raw.controller { controller = Some(x); }
            if let Some(x) = raw.view_factor { view_factor = Some(x); }
            if let Some(x) = raw.forecast { forecast = Some(x); }
            if let Some(x) = raw.events { events = Some(x); }

            let ns = layer.source.namespace();
            for mut era in raw.era {
                let id = Id::define(&era.id, ns)
                    .map_err(|m| DataError::new(file.name, layer.source.clone(), m))?
                    .to_string();
                if era_seen.insert(id.clone(), ()).is_some() {
                    return Err(DataError::new(file.name, layer.source.clone(), format!("duplicate era id {id}")));
                }
                if era.decisions_per_100myr <= 0.0 || era.snowglobe_myr_s <= 0.0 {
                    return Err(DataError::new(file.name, layer.source.clone(), format!("{id}: rates must be positive")));
                }
                if era.blend_by.is_some() != era.full.is_some() {
                    return Err(DataError::new(file.name, layer.source.clone(), format!("{id}: blend_by and full must be set together")));
                }
                era.id = id;
                eras.push(era);
            }
            for mut ease in raw.ease {
                let id = Id::define(&ease.id, ns)
                    .map_err(|m| DataError::new(file.name, layer.source.clone(), m))?
                    .to_string();
                if eases.contains_key(&id) {
                    return Err(DataError::new(file.name, layer.source.clone(), format!("duplicate ease id {id}")));
                }
                if !matches!(ease.curve.as_str(), "linear" | "smoothstep" | "smootherstep" | "cut") {
                    return Err(DataError::new(
                        file.name,
                        layer.source.clone(),
                        format!("needs Rust: {id}: unknown ease curve {:?}", ease.curve),
                    ));
                }
                if ease.wall_s.is_none() && ease.wall_s_from.is_none() {
                    return Err(DataError::new(file.name, layer.source.clone(), format!("{id}: set wall_s or wall_s_from")));
                }
                if ease.min_ticks.is_none() && ease.min_ticks_from.is_none() {
                    return Err(DataError::new(file.name, layer.source.clone(), format!("{id}: set min_ticks or min_ticks_from")));
                }
                if ease.max_wall_s < 0.0 {
                    return Err(DataError::new(file.name, layer.source.clone(), format!("{id}: max_wall_s must be >= 0")));
                }
                if let Some(p) = &ease.paused
                    && !matches!(p.as_str(), "freeze" | "run")
                {
                    return Err(DataError::new(file.name, layer.source.clone(), format!("{id}: unknown paused mode {p:?}")));
                }
                ease.id = id.clone();
                eases.insert(id, ease);
            }
        }

        let err = |sec: &str| DataError::new(file.name, sim_core::data::DataSource::Embedded, format!("missing [{sec}]"));
        let p = presentation.ok_or_else(|| err("presentation"))?;
        let c = controller.ok_or_else(|| err("controller"))?;
        let v = view_factor.ok_or_else(|| err("view_factor"))?;
        let f = forecast.ok_or_else(|| err("forecast"))?;
        let e = events.ok_or_else(|| err("events"))?;

        if p.slots < 3 || p.lag_keys == 0 || p.max_keys_per_s == 0 {
            return Err(DataError::new(file.name, sim_core::data::DataSource::Embedded, "[presentation]: invalid slots/lag_keys/max_keys_per_s"));
        }
        if !matches!(c.default_mode.as_str(), "gameplay" | "snowglobe") {
            return Err(DataError::new(file.name, sim_core::data::DataSource::Embedded, format!("[controller]: unknown default_mode {:?}", c.default_mode)));
        }
        if c.bias_min <= 0.0 || c.bias_min >= c.bias_max || c.bias_step <= 1.0 {
            return Err(DataError::new(file.name, sim_core::data::DataSource::Embedded, "[controller]: invalid bias range/step"));
        }
        if !(0.0..=1.0).contains(&v.floor) || v.ease_s <= 0.0 {
            return Err(DataError::new(file.name, sim_core::data::DataSource::Embedded, "[view_factor]: invalid floor/ease_s"));
        }
        if f.every_s <= 0.0 || f.horizon_myr <= 0.0 || e.max_per_s <= 0.0 {
            return Err(DataError::new(file.name, sim_core::data::DataSource::Embedded, "[forecast]/[events]: positive values required"));
        }

        Ok(Self {
            presentation: p,
            controller: c,
            view_factor: v,
            forecast: f,
            events: e,
            eras,
            eases: eases.into_values().collect(),
        })
    }

    pub fn validate_against(&self, ctx: &ValidationContext, issues: &mut Vec<ValidationIssue>) {
        if !ctx.processes.is_empty() {
            for ease in &self.eases {
                if let Some(proc_id) = &ease.min_ticks_from
                    && !ctx.processes.contains(proc_id)
                {
                    issues.push(ValidationIssue::error(
                        "pace.toml",
                        format!("{}: min_ticks_from references unknown schedule process {proc_id}", ease.id),
                    ));
                }
            }
        }
    }
}
