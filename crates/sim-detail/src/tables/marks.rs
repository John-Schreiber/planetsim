//! `marks.toml` loader and M1 checker rules (`docs/marks-spec.md` §4 & §6).

use std::collections::BTreeMap;

use serde::Deserialize;
use sim_core::data::{DataError, DataFile, Id, Roots, data_layers_in};

use super::bands::BandsTable;
use super::materials::MaterialsTable;
use super::{ValidationContext, ValidationIssue, check_format};

pub fn marks_file() -> DataFile {
    sim_core::data_file!("../sim/data", "marks.toml")
}

pub const MARK_SHAPES: [&str; 4] = ["disc", "lobes", "polyline", "polygon"];
pub const MARK_ANCHORS: [&str; 2] = ["plate", "planet"];
pub const MARK_SOFTENS: [&str; 2] = ["none", "diffusion"];
pub const MARK_OVERPRINTS: [&str; 2] = ["none", "erase"];
pub const MARK_FOLDS: [&str; 5] = ["craters", "volcanic", "glacial", "scars", "none"];
pub const MARK_OVERFLOWS: [&str; 1] = ["least_visible"];
/// Kinds that Rust's own simulation processes create (`marks-spec.md` §4.5).
pub const SIM_MARK_KINDS: [&str; 2] = ["core:crater", "core:earthwork"];

/// Specification of one mark feature building block (`marks-spec.md` §4.3).
/// One source of truth: both the checker and `marks_vocab_markdown()` read this.
#[derive(Clone, Copy, Debug)]
pub struct MarkFeatureSpec {
    pub id: &'static str,
    pub params: &'static [&'static str],
    pub slots: &'static [&'static str],
    pub note: &'static str,
}

pub const MARK_FEATURES: [MarkFeatureSpec; 19] = [
    MarkFeatureSpec { id: "crater_bowl", params: &["diameter", "depth", "angle", "heading", "water_depth", "dug_scale"], slots: &["melt", "ejecta"], note: "crater" },
    MarkFeatureSpec { id: "ejecta_blanket", params: &["diameter", "angle", "heading", "water_depth"], slots: &["ejecta"], note: "crater" },
    MarkFeatureSpec { id: "rays", params: &["diameter", "angle", "heading"], slots: &[], note: "crater" },
    MarkFeatureSpec { id: "flow_lobes", params: &["thickness", "silica", "vent_x", "vent_y", "tephra_radius"], slots: &["flow", "tephra"], note: "lava" },
    MarkFeatureSpec { id: "tumuli", params: &["thickness", "silica", "vent_x", "vent_y", "tephra_radius"], slots: &["flow", "tephra"], note: "lava" },
    MarkFeatureSpec { id: "pressure_ridges", params: &["thickness", "silica", "vent_x", "vent_y", "tephra_radius"], slots: &["flow", "tephra"], note: "lava" },
    MarkFeatureSpec { id: "snags", params: &["severity", "heading", "order", "stand_height", "stand_density"], slots: &["char", "ash"], note: "burn" },
    MarkFeatureSpec { id: "rills", params: &["severity", "heading", "order", "stand_height", "stand_density"], slots: &["char", "ash"], note: "burn" },
    MarkFeatureSpec { id: "moraine_ridge", params: &["ice_surface", "moraine_height"], slots: &["till"], note: "ice_max" },
    MarkFeatureSpec { id: "trimline", params: &["ice_surface", "moraine_height"], slots: &["till"], note: "ice_max" },
    MarkFeatureSpec { id: "slide_scar", params: &["drop", "runout", "heading"], slots: &[], note: "landslide" },
    MarkFeatureSpec { id: "hummocky_deposit", params: &["drop", "runout", "heading"], slots: &[], note: "landslide" },
    MarkFeatureSpec { id: "fault_scarp", params: &["offset", "dip"], slots: &[], note: "scarp" },
    MarkFeatureSpec { id: "beach_ridge", params: &["height", "ridge"], slots: &["ridge"], note: "strandline" },
    MarkFeatureSpec { id: "brush_edge", params: &["change"], slots: &[], note: "earthwork" },
    MarkFeatureSpec { id: "windthrow", params: &["heading", "order", "stand_height", "stand_density"], slots: &[], note: "blowdown" },
    MarkFeatureSpec { id: "pit_mound", params: &["heading", "order", "stand_height", "stand_density"], slots: &[], note: "blowdown" },
    MarkFeatureSpec { id: "abandoned_channel", params: &["depth", "width"], slots: &["fill"], note: "avulsion" },
    MarkFeatureSpec { id: "oxbows", params: &["depth", "width"], slots: &["fill"], note: "avulsion" },
];

/// Generic mark features usable by any mod (`fill`, `edge`).
pub const GENERIC_MARK_FEATURES: [MarkFeatureSpec; 2] = [
    MarkFeatureSpec { id: "fill", params: &[], slots: &["fill"], note: "generic: lays a material over the footprint, edge filtered" },
    MarkFeatureSpec { id: "edge", params: &[], slots: &["edge"], note: "generic: a band or step along the outline" },
];

pub fn find_mark_feature(id: &str) -> Option<&'static MarkFeatureSpec> {
    MARK_FEATURES.iter().chain(GENERIC_MARK_FEATURES.iter()).find(|f| f.id == id)
}

/// Render [`MARK_FEATURES`] and [`GENERIC_MARK_FEATURES`] as a Markdown table
/// (`checker vocab marks --markdown`, `docs/marks-spec.md` §4.3).
pub fn marks_vocab_markdown() -> String {
    let mut s = String::from("| Feature | Reads params | Slots | Used by |\n|---|---|---|---|\n");
    for f in MARK_FEATURES.iter().chain(GENERIC_MARK_FEATURES.iter()) {
        let params = if f.params.is_empty() {
            "—".to_string()
        } else {
            f.params.iter().map(|p| format!("`{p}`")).collect::<Vec<_>>().join(", ")
        };
        let slots = if f.slots.is_empty() {
            "—".to_string()
        } else {
            f.slots.iter().map(|sl| format!("`{sl}`")).collect::<Vec<_>>().join(", ")
        };
        s.push_str(&format!("| `{}` | {} | {} | {} |\n", f.id, params, slots, f.note));
    }
    s
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MarksSettings {
    pub total_budget: u32,
    pub area_scaled: bool,
    pub reference_radius: String,
    pub overflow: String,
    pub tile_cap: u32,
    pub cull_contrast: f64,
    pub kappa_floor_m2_yr: f64,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CraterConfig {
    pub ratio_from: String,
    pub depth_from: String,
    pub depth_exponent_from: String,
    pub min_diameter_m: f64,
    pub equilibrium_share: f64,
    pub dig_leaves: f64,
    pub simple_complex_m: f64,
    pub simple_depth: f64,
    pub rim_height: f64,
    pub peak_ring_ratio: f64,
    pub multi_ring_ratio: f64,
    pub ejecta_radii: f64,
    pub rays_radii: f64,
    pub oblique_below_deg: f64,
    pub seafloor_depth_ratio: f64,
    pub marine_depth_ratio: f64,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MarkFade {
    pub by: String,
    pub relief: Option<String>,
    pub half_life_yr: Option<f64>,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MarkFresh {
    pub half_life_yr: f64,
    pub airless_half_life_yr: f64,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MarkLook {
    pub features: Vec<String>,
    #[serde(default)]
    pub materials: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MarkKindRow {
    pub id: String,
    pub label: String,
    pub band: String,
    pub budget: u32,
    pub shape: String,
    pub anchor: Option<String>,
    #[serde(default)]
    pub params: BTreeMap<String, String>,
    pub fade: MarkFade,
    pub soften: Option<String>,
    pub fresh: Option<MarkFresh>,
    pub overprint: Option<String>,
    pub fold_into: String,
    pub made_by: String,
    pub look: MarkLook,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MarksFile {
    format: u32,
    settings: Option<MarksSettings>,
    crater: Option<CraterConfig>,
    #[serde(default)]
    kind: Vec<MarkKindRow>,
}

#[derive(Clone, Debug)]
pub struct MarksTable {
    pub settings: MarksSettings,
    pub crater: CraterConfig,
    pub kinds: Vec<MarkKindRow>,
}

impl MarksTable {
    pub fn load() -> Result<Self, DataError> {
        Self::load_in(sim_core::data::roots())
    }

    pub fn load_in(roots: &Roots) -> Result<Self, DataError> {
        let file = marks_file();
        let layers = data_layers_in(roots, &file)?;
        let mut settings = None;
        let mut crater = None;
        let mut by_id: BTreeMap<String, MarkKindRow> = BTreeMap::new();

        for layer in &layers {
            let raw: MarksFile = toml::from_str(&layer.text)
                .map_err(|e| DataError::new(file.name, layer.source.clone(), e.to_string()))?;
            check_format(raw.format).map_err(|m| DataError::new(file.name, layer.source.clone(), m))?;
            if let Some(s) = raw.settings {
                if !MARK_OVERFLOWS.contains(&s.overflow.as_str()) {
                    return Err(DataError::new(
                        file.name,
                        layer.source.clone(),
                        format!("needs Rust: [settings] unknown overflow {:?}", s.overflow),
                    ));
                }
                if s.total_budget == 0 || s.tile_cap == 0 || !(0.0..=1.0).contains(&s.cull_contrast) || s.kappa_floor_m2_yr < 0.0 {
                    return Err(DataError::new(file.name, layer.source.clone(), "[settings]: invalid budget/tile_cap/cull_contrast/kappa_floor"));
                }
                settings = Some(s);
            }
            if let Some(c) = raw.crater {
                if c.min_diameter_m <= 0.0 || c.simple_complex_m <= 0.0 || c.ejecta_radii <= 1.0 || c.rays_radii < c.ejecta_radii {
                    return Err(DataError::new(file.name, layer.source.clone(), "[crater]: invalid crater geometry parameters"));
                }
                crater = Some(c);
            }
            let ns = layer.source.namespace();
            for mut k in raw.kind {
                let id = Id::define(&k.id, ns)
                    .map_err(|m| DataError::new(file.name, layer.source.clone(), m))?
                    .to_string();
                if by_id.contains_key(&id) {
                    return Err(DataError::new(file.name, layer.source.clone(), format!("duplicate mark kind {id}")));
                }
                k.band = Id::parse(&k.band, sim_core::data::CORE)
                    .map_err(|m| DataError::new(file.name, layer.source.clone(), m))?
                    .to_string();
                if k.budget == 0 {
                    return Err(DataError::new(file.name, layer.source.clone(), format!("{id}: budget must be >= 1")));
                }
                if !MARK_SHAPES.contains(&k.shape.as_str()) {
                    return Err(DataError::new(file.name, layer.source.clone(), format!("needs Rust: {id}: unknown shape {:?}", k.shape)));
                }
                if let Some(anchor) = &k.anchor
                    && !MARK_ANCHORS.contains(&anchor.as_str())
                {
                    return Err(DataError::new(file.name, layer.source.clone(), format!("needs Rust: {id}: unknown anchor {anchor:?}")));
                }
                if let Some(soften) = &k.soften
                    && !MARK_SOFTENS.contains(&soften.as_str())
                {
                    return Err(DataError::new(file.name, layer.source.clone(), format!("needs Rust: {id}: unknown soften {soften:?}")));
                }
                if let Some(op) = &k.overprint
                    && !MARK_OVERPRINTS.contains(&op.as_str())
                {
                    return Err(DataError::new(file.name, layer.source.clone(), format!("needs Rust: {id}: unknown overprint {op:?}")));
                }
                if !MARK_FOLDS.contains(&k.fold_into.as_str()) {
                    return Err(DataError::new(file.name, layer.source.clone(), format!("needs Rust: {id}: unknown fold_into {:?}", k.fold_into)));
                }
                match k.made_by.as_str() {
                    "sim" => {
                        if !SIM_MARK_KINDS.contains(&id.as_str()) {
                            return Err(DataError::new(
                                file.name,
                                layer.source.clone(),
                                format!("needs Rust: {id}: made_by = \"sim\" only valid for core:crater and core:earthwork"),
                            ));
                        }
                    }
                    "rules" => {}
                    other => {
                        return Err(DataError::new(file.name, layer.source.clone(), format!("{id}: unknown made_by {other:?}")));
                    }
                }
                match k.fade.by.as_str() {
                    "erosion" => {
                        let Some(rel) = &k.fade.relief else {
                            return Err(DataError::new(file.name, layer.source.clone(), format!("{id}: erosion fade requires relief param")));
                        };
                        match k.params.get(rel) {
                            Some(unit) if unit == "m" => {}
                            Some(unit) => {
                                return Err(DataError::new(
                                    file.name,
                                    layer.source.clone(),
                                    format!("{id}: fade relief param {rel:?} must have unit \"m\", got {unit:?}"),
                                ));
                            }
                            None => {
                                return Err(DataError::new(
                                    file.name,
                                    layer.source.clone(),
                                    format!("{id}: fade relief param {rel:?} missing from params"),
                                ));
                            }
                        }
                    }
                    "cover" | "time" => {
                        if k.fade.half_life_yr.is_none_or(|h| h <= 0.0 || !h.is_finite()) {
                            return Err(DataError::new(file.name, layer.source.clone(), format!("{id}: fade requires positive half_life_yr")));
                        }
                    }
                    other => {
                        return Err(DataError::new(file.name, layer.source.clone(), format!("needs Rust: {id}: unknown fade model {other:?}")));
                    }
                }
                if let Some(fresh) = k.fresh
                    && (fresh.half_life_yr <= 0.0 || fresh.airless_half_life_yr <= 0.0)
                {
                    return Err(DataError::new(file.name, layer.source.clone(), format!("{id}: fresh half-lives must be positive")));
                }
                // Resolve material ids in look.materials.
                for mat in k.look.materials.values_mut() {
                    *mat = Id::parse(mat, ns)
                        .map_err(|m| DataError::new(file.name, layer.source.clone(), m))?
                        .to_string();
                }
                // Validate features, required params, and required material slots.
                for feat_id in &k.look.features {
                    let Some(spec) = find_mark_feature(feat_id) else {
                        return Err(DataError::new(
                            file.name,
                            layer.source.clone(),
                            format!("needs Rust: {id}: unknown mark feature {feat_id:?}"),
                        ));
                    };
                    for &req_param in spec.params {
                        if !k.params.contains_key(req_param) {
                            return Err(DataError::new(
                                file.name,
                                layer.source.clone(),
                                format!("{id}: feature {feat_id:?} reads param {req_param:?} which is not in params"),
                            ));
                        }
                    }
                    for &req_slot in spec.slots {
                        if !k.look.materials.contains_key(req_slot) {
                            return Err(DataError::new(
                                file.name,
                                layer.source.clone(),
                                format!("{id}: feature {feat_id:?} requires material slot {req_slot:?}"),
                            ));
                        }
                    }
                }
                k.id = id.clone();
                by_id.insert(id, k);
            }
        }

        let settings = settings.ok_or_else(|| DataError::new(file.name, sim_core::data::DataSource::Embedded, "missing [settings]"))?;
        let crater = crater.ok_or_else(|| DataError::new(file.name, sim_core::data::DataSource::Embedded, "missing [crater]"))?;
        Ok(Self { settings, crater, kinds: by_id.into_values().collect() })
    }

    pub fn validate_against(&self, bands: &BandsTable, materials: &MaterialsTable, ctx: &ValidationContext, issues: &mut Vec<ValidationIssue>) {
        // Core kind budgets must sum to at most settings.total_budget.
        let core_sum: u32 = self
            .kinds
            .iter()
            .filter(|k| k.id.starts_with("core:"))
            .map(|k| k.budget)
            .sum();
        if core_sum > self.settings.total_budget {
            issues.push(ValidationIssue::error(
                "marks.toml",
                format!("core mark kind budgets sum to {core_sum}, exceeding total_budget {}", self.settings.total_budget),
            ));
        }
        for k in &self.kinds {
            if !bands.has_band(&k.band) {
                issues.push(ValidationIssue::error("marks.toml", format!("{}: unknown band {}", k.id, k.band)));
            }
            for (slot, mat) in &k.look.materials {
                if !materials.contains(mat) {
                    issues.push(ValidationIssue::error(
                        "marks.toml",
                        format!("{}: material slot {slot:?} references unknown material {mat}", k.id),
                    ));
                }
            }
        }
        if !ctx.knobs.is_empty() {
            for (label, key) in [
                ("settings.reference_radius", self.settings.reference_radius.as_str()),
                ("crater.ratio_from", self.crater.ratio_from.as_str()),
                ("crater.depth_from", self.crater.depth_from.as_str()),
                ("crater.depth_exponent_from", self.crater.depth_exponent_from.as_str()),
            ] {
                let bare = key.strip_prefix("core:").unwrap_or(key);
                if !ctx.knobs.contains(bare) && !ctx.knobs.contains(key) {
                    issues.push(ValidationIssue::error("marks.toml", format!("{label} references unknown knob {key:?}")));
                }
            }
        }
    }
}
