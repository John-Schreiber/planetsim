//! `materials.toml` and `patterns.toml` loaders (`docs/band0-spec.md` §3.2,
//! §4.5, §5; `docs/data-schemas.md`).

use std::collections::BTreeMap;

use serde::Deserialize;
use sim_core::data::{DataError, DataFile, Id, Roots, data_layers_in};

use crate::geology::{Composition, Grain, Rock};

use super::{ValidationIssue, check_format};

// --------------------------------------------------------------- patterns.toml

pub fn patterns_file() -> DataFile {
    sim_core::data_file!("../sim/data", "patterns.toml")
}

/// Rust vocabulary of pattern generators (`patterns.toml` header).
pub const PATTERN_GENERATORS: [&str; 15] = [
    "ropes",
    "polygons",
    "clints",
    "flutes",
    "ripples",
    "clinker",
    "bubbly",
    "grain",
    "boulders",
    "terraces",
    "fibrous",
    "drifts",
    "papillae",
    "pustules",
    "blocks",
];

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PatternRow {
    pub id: String,
    pub generator: String,
    pub scale_m: f64,
    pub contrast: f64,
    #[serde(default)]
    pub params: BTreeMap<String, f64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PatternsFile {
    format: u32,
    #[serde(default)]
    pattern: Vec<PatternRow>,
}

#[derive(Clone, Debug)]
pub struct PatternsTable {
    pub rows: Vec<PatternRow>,
    index: BTreeMap<String, usize>,
}

impl PatternsTable {
    pub fn load() -> Result<Self, DataError> {
        Self::load_in(sim_core::data::roots())
    }

    pub fn load_in(roots: &Roots) -> Result<Self, DataError> {
        let file = patterns_file();
        let layers = data_layers_in(roots, &file)?;
        let mut by_id: BTreeMap<String, PatternRow> = BTreeMap::new();
        for layer in &layers {
            let raw: PatternsFile = toml::from_str(&layer.text)
                .map_err(|e| DataError::new(file.name, layer.source.clone(), e.to_string()))?;
            check_format(raw.format).map_err(|m| DataError::new(file.name, layer.source.clone(), m))?;
            let ns = layer.source.namespace();
            for mut r in raw.pattern {
                let id = Id::define(&r.id, ns)
                    .map_err(|m| DataError::new(file.name, layer.source.clone(), m))?
                    .to_string();
                if by_id.contains_key(&id) {
                    return Err(DataError::new(file.name, layer.source.clone(), format!("duplicate pattern id {id}")));
                }
                if !PATTERN_GENERATORS.contains(&r.generator.as_str()) {
                    return Err(DataError::new(
                        file.name,
                        layer.source.clone(),
                        format!("needs Rust: {id}: unknown pattern generator {:?}", r.generator),
                    ));
                }
                if r.scale_m <= 0.0 || !r.scale_m.is_finite() {
                    return Err(DataError::new(file.name, layer.source.clone(), format!("{id}: scale_m must be positive")));
                }
                if !(0.0..=1.0).contains(&r.contrast) {
                    return Err(DataError::new(file.name, layer.source.clone(), format!("{id}: contrast outside 0..=1")));
                }
                r.id = id.clone();
                by_id.insert(id, r);
            }
        }
        let rows: Vec<PatternRow> = by_id.into_values().collect();
        let index = rows.iter().enumerate().map(|(i, r)| (r.id.clone(), i)).collect();
        Ok(Self { rows, index })
    }

    pub fn contains(&self, id: &str) -> bool {
        self.index.contains_key(id)
    }

    pub fn get(&self, id: &str) -> Option<&PatternRow> {
        self.index.get(id).map(|&i| &self.rows[i])
    }
}

// --------------------------------------------------------------- materials.toml

pub fn materials_file() -> DataFile {
    sim_core::data_file!("../sim/data", "materials.toml")
}

/// Interned material handle (index into [`MaterialsTable::rows`], sorted by
/// qualified `ns:id`, so the same mod set always gives the same handles).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MaterialId(pub u16);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MaterialClass {
    Rock,
    Sediment,
    Surface,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MaterialTint {
    Comp,
    Albedo,
    Order,
    Source,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaterialRow {
    pub id: String,
    pub label: String,
    pub class: MaterialClass,
    #[serde(default)]
    pub patterns: Vec<String>,
    pub roughness: f64,
    pub albedo: Option<f64>,
    pub tint: Option<MaterialTint>,
    #[serde(default)]
    pub wet_dark: f64,
    #[serde(default)]
    pub sound: Option<String>,
    pub k: Option<f64>,
    pub sc: Option<f64>,
    pub retreat: Option<f64>,
    pub d: Option<f64>,
    pub weathering: Option<f64>,
    #[serde(rename = "yield")]
    pub yield_: Option<f64>,
    pub grain: Option<Grain>,
    pub solubility: Option<f64>,
    pub joint_m: Option<f64>,
    pub glass: Option<f64>,
    pub vesicles: Option<f64>,
    pub comp: Option<Composition>,
}

impl MaterialRow {
    /// Effective tint mode (`Comp` default for rock/sediment, `Albedo` for surface).
    pub fn effective_tint(&self) -> MaterialTint {
        self.tint.unwrap_or(match self.class {
            MaterialClass::Rock | MaterialClass::Sediment => MaterialTint::Comp,
            MaterialClass::Surface => MaterialTint::Albedo,
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MaterialsFile {
    format: u32,
    #[serde(default)]
    material: Vec<MaterialRow>,
}

#[derive(Clone, Debug)]
pub struct MaterialsTable {
    pub rows: Vec<MaterialRow>,
    index: BTreeMap<String, MaterialId>,
}

impl MaterialsTable {
    pub fn load() -> Result<Self, DataError> {
        Self::load_in(sim_core::data::roots())
    }

    pub fn load_in(roots: &Roots) -> Result<Self, DataError> {
        let file = materials_file();
        let layers = data_layers_in(roots, &file)?;
        let mut by_id: BTreeMap<String, MaterialRow> = BTreeMap::new();
        for layer in &layers {
            let raw: MaterialsFile = toml::from_str(&layer.text)
                .map_err(|e| DataError::new(file.name, layer.source.clone(), e.to_string()))?;
            check_format(raw.format).map_err(|m| DataError::new(file.name, layer.source.clone(), m))?;
            let ns = layer.source.namespace();
            for mut m in raw.material {
                let id = Id::define(&m.id, ns)
                    .map_err(|e| DataError::new(file.name, layer.source.clone(), e))?
                    .to_string();
                if by_id.contains_key(&id) {
                    return Err(DataError::new(file.name, layer.source.clone(), format!("duplicate material id {id}")));
                }
                if m.patterns.len() > 2 {
                    return Err(DataError::new(file.name, layer.source.clone(), format!("{id}: at most 2 patterns")));
                }
                for p in &mut m.patterns {
                    *p = Id::parse(p, ns)
                        .map_err(|e| DataError::new(file.name, layer.source.clone(), e))?
                        .to_string();
                }
                let min_rough = if id == "core:water_film" {
                    0.05
                } else if id == "core:fresh_basalt" {
                    0.35
                } else {
                    0.5
                };
                if !(min_rough..=1.0).contains(&m.roughness) {
                    return Err(DataError::new(
                        file.name,
                        layer.source.clone(),
                        format!("{id}: roughness {} outside {min_rough}..=1.0", m.roughness),
                    ));
                }
                if !(0.0..=1.0).contains(&m.wet_dark) {
                    return Err(DataError::new(file.name, layer.source.clone(), format!("{id}: wet_dark outside 0..=1")));
                }
                let tint = m.effective_tint();
                if tint == MaterialTint::Source && m.comp.is_some() {
                    return Err(DataError::new(
                        file.name,
                        layer.source.clone(),
                        format!("{id}: tint = \"source\" must not define comp"),
                    ));
                }
                match m.class {
                    MaterialClass::Rock | MaterialClass::Sediment => {
                        if m.k.is_none_or(|v| v <= 0.0)
                            || m.sc.is_none_or(|v| v <= 0.0)
                            || m.retreat.is_none_or(|v| v < 0.0)
                            || m.d.is_none_or(|v| v < 0.0)
                            || m.weathering.is_none_or(|v| v <= 0.0)
                            || m.yield_.is_none_or(|v| v <= 0.0)
                            || m.grain.is_none()
                            || m.solubility.is_none_or(|v| !(0.0..=1.0).contains(&v))
                        {
                            return Err(DataError::new(
                                file.name,
                                layer.source.clone(),
                                format!("{id}: rock/sediment material missing or invalid erosion/weathering columns"),
                            ));
                        }
                        if tint == MaterialTint::Comp && m.comp.is_none() {
                            return Err(DataError::new(
                                file.name,
                                layer.source.clone(),
                                format!("{id}: tint = \"comp\" requires comp"),
                            ));
                        }
                    }
                    MaterialClass::Surface => {
                        if m.albedo.is_none_or(|v| !(0.0..=1.0).contains(&v)) {
                            return Err(DataError::new(
                                file.name,
                                layer.source.clone(),
                                format!("{id}: surface material requires albedo in 0..=1"),
                            ));
                        }
                    }
                }
                m.id = id.clone();
                by_id.insert(id, m);
            }
        }
        if by_id.len() > u16::MAX as usize {
            return Err(DataError::new(file.name, sim_core::data::DataSource::Embedded, "more than 65535 materials"));
        }
        // BTreeMap iterates in sorted ns:id order -> deterministic interned handles.
        let rows: Vec<MaterialRow> = by_id.into_values().collect();
        let index: BTreeMap<String, MaterialId> = rows.iter().enumerate().map(|(i, r)| (r.id.clone(), MaterialId(i as u16))).collect();
        // Verify every legacy Rock enum variant exists in materials.toml.
        for rock in Rock::ALL {
            let id = rock.material_id();
            if !index.contains_key(id) {
                return Err(DataError::new(
                    file.name,
                    sim_core::data::DataSource::Embedded,
                    format!("missing required rock material {id}"),
                ));
            }
        }
        Ok(Self { rows, index })
    }

    pub fn id_of(&self, qualified: &str) -> Option<MaterialId> {
        self.index.get(qualified).copied()
    }

    pub fn get(&self, id: MaterialId) -> &MaterialRow {
        &self.rows[id.0 as usize]
    }

    pub fn get_by_name(&self, qualified: &str) -> Option<&MaterialRow> {
        self.id_of(qualified).map(|h| self.get(h))
    }

    pub fn contains(&self, qualified: &str) -> bool {
        self.index.contains_key(qualified)
    }

    pub fn validate_against(&self, patterns: &PatternsTable, issues: &mut Vec<ValidationIssue>) {
        for m in &self.rows {
            for p in &m.patterns {
                if !patterns.contains(p) {
                    issues.push(ValidationIssue::error("materials.toml", format!("{}: unknown pattern {p}", m.id)));
                }
            }
        }
    }
}
