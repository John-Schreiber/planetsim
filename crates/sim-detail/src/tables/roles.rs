//! `roles.toml` loader (`docs/life-roles-spec.md`, `docs/band0-spec.md` §3.3).

use std::collections::BTreeMap;

use serde::Deserialize;
use sim_core::data::{DataError, DataFile, Id, Roots, data_layers_in};

use super::bands::BandsTable;
use super::{ValidationIssue, check_format};

pub fn roles_file() -> DataFile {
    sim_core::data_file!("../sim/data", "roles.toml")
}

pub const ROLE_LAYERS: [&str; 6] = ["ground", "canopy", "floor", "water_column", "seabed", "air"];
pub const ROLE_PLACEMENTS: [&str; 7] = ["stand", "cover", "colony", "reef", "herd", "swarm", "solitary"];
pub const ROLE_MOTIONS: [&str; 8] = ["still", "sway", "flutter", "walk", "crawl", "swim", "fly", "stream"];
pub const FIGURE_BUDGETS: [&str; 5] = ["plants", "sessile", "movers", "flyers", "aquatic"];
pub const FIGURE_FARS: [&str; 6] = ["shell", "impostor", "cover", "group", "speck", "none"];
pub const FIGURE_BLOCKS: [&str; 13] = [
    "blade", "blob", "crown", "fan", "filament", "limb", "segments", "sheet", "shell", "spot", "stalk", "tuft", "wing",
];
pub const FIGURE_ANCHORS: [&str; 10] = ["base", "tip", "along", "top", "head", "tail", "back", "belly", "sides", "surface"];
pub const FIGURE_ARRANGES: [&str; 6] = ["single", "radial", "along", "pairs", "cluster", "scatter"];
pub const FIGURE_COLOURS: [&str; 4] = ["primary", "secondary", "accent", "dark"];
pub const FIGURE_SKINS: [&str; 6] = ["matte", "waxy", "glossy", "translucent", "chitin", "emissive"];

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MatchWhen {
    #[serde(default)]
    pub energy_any: Vec<String>,
    #[serde(default)]
    pub traits_any: Vec<String>,
    #[serde(default)]
    pub traits_all: Vec<String>,
    #[serde(default)]
    pub traits_none: Vec<String>,
    #[serde(default)]
    pub realm_any: Vec<String>,
    #[serde(default)]
    pub habit_layer_any: Vec<String>,
    pub size_above_log10_kg: Option<f64>,
    pub size_below_log10_kg: Option<f64>,
    #[serde(default)]
    pub inputs_above: BTreeMap<String, f64>,
    #[serde(default)]
    pub inputs_below: BTreeMap<String, f64>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MatchTerm {
    pub when: MatchWhen,
    pub weight: f64,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoleGround {
    pub albedo: f64,
    pub roughness: f64,
    pub erosion_protection: f64,
    pub binds_sediment: f64,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoleRow {
    pub id: String,
    pub label: String,
    #[serde(rename = "match")]
    pub match_terms: Vec<MatchTerm>,
    pub layer: String,
    pub placement: String,
    pub motion: String,
    pub ground: RoleGround,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AxisSpreads {
    pub log_mass: f64,
    pub pigment: f64,
    pub thermal_c: f64,
    pub water: f64,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TintJitter {
    pub hue_deg: f64,
    pub lightness: f64,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DrawConfig {
    pub min_role_weight: f64,
    pub pool_max: u32,
    pub rank_k: f64,
    pub spread_min: AxisSpreads,
    pub spread_default: AxisSpreads,
    pub truncate_sd: f64,
    pub individual_cv: f64,
    pub individual_tint: TintJitter,
    pub species_tint: TintJitter,
    pub cover_half_kg_m2: f64,
    pub species_in_view: u32,
    pub mesh_build_per_frame: u32,
    pub establish_share: f64,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MotionStyleConfig {
    pub coeff_hz: f64,
    pub exp: f64,
    pub amp: f64,
    pub wander_bodies: Option<f64>,
    pub froude: Option<f64>,
    pub orbit_bodies: Option<[f64; 2]>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct FigurePart {
    pub name: Option<String>,
    pub block: String,
    pub on: Option<String>,
    pub at: Option<String>,
    pub arrange: Option<String>,
    pub colour: Option<String>,
    pub skin: Option<String>,
    pub flex: Option<f64>,
    pub season: Option<String>,
    pub when: Option<MatchWhen>,
    #[serde(flatten)]
    pub params: BTreeMap<String, toml::Value>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FigureRow {
    pub id: String,
    pub label: String,
    pub role: String,
    #[serde(rename = "match")]
    pub match_terms: Vec<MatchTerm>,
    pub budget: String,
    pub layer: String,
    pub placement: String,
    pub motion: String,
    pub far: String,
    pub size_from: String,
    pub cover_half_kg_m2: Option<f64>,
    #[serde(default)]
    pub part: Vec<FigurePart>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BudgetRow {
    pub band: String,
    pub share: BTreeMap<String, f64>,
    pub gpu_ms: f64,
    pub gpu_mb: f64,
    pub cpu_ms: f64,
    pub lod_tris: Vec<u32>,
}

/// `[plants]`: plants drawn in 3D near the camera (`docs/plants-3d-plan.md`).
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlantsConfig {
    /// Plants drawn at all (off: the ground cover alone, as before).
    pub on: bool,
    /// The `[[figure]]` id drawn as the tuft (step 1: one figure for all).
    pub tuft_figure: String,
    /// Variants drawn mixed, by share; each with the inputs the figure's
    /// part values read until lineages supply them (step 3): `height_m`,
    /// `openness`, `blade`, `twist`, ... (`u` = 0.5).
    pub variants: Vec<PlantVariant>,
    /// Scatter: finest site spacing (m), full density radius (m), range (m),
    /// share of the range over which plants thin out.
    pub spacing_m: f64,
    pub full_m: f64,
    pub range_m: f64,
    pub fade_share: f64,
    /// Per-form scatter ranges and LOD0 cutoff distances (m, plan D3).
    pub shrub_range_m: f64,
    pub shrub_lod0_m: f64,
    pub canopy_range_m: f64,
    pub canopy_lod0_m: f64,
    /// Clump field cell size (m) and the share of plants left in its gaps.
    pub clump_m: f64,
    pub clump_gap: f64,
    /// Per-plant variety: scale ± (share), lean up to (degrees), tint ± (share).
    pub scale_spread: f64,
    pub lean_max_deg: f64,
    pub tint_spread: f64,
    /// Colour and tone (`roles.toml` [plants] has the meanings).
    pub hue_spread: f64,
    pub base_dark: f64,
    pub tip_pale: f64,
    pub dead_share: f64,
    pub straw_lift: f64,
    pub patch_m: f64,
    pub patch_dry: f64,
    /// Wind sway (`roles.toml` [plants] has the meanings).
    pub sway_on: bool,
    pub sway_max: f64,
    pub sway_half_m_s: f64,
    pub wind_m_s: f64,
    pub wind_lag_s: f64,
    pub gust_m: f64,
    pub gust_scatter_m: f64,
    pub sway_lean: f64,
    pub sway_gust: f64,
    pub sway_flutter: f64,
    /// Blend from ground cover palette (0.0) to lineage habitus colours (1.0) (plan D1).
    pub lineage_tint: f64,
    /// Most tufts drawn at once (plan §3's first cap).
    pub max_instances: u32,
}

/// One `[plants] variants` entry.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlantVariant {
    pub share: f64,
    pub inputs: BTreeMap<String, f64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RolesFile {
    format: u32,
    #[serde(default)]
    role: Vec<RoleRow>,
    draw: Option<DrawConfig>,
    plants: Option<PlantsConfig>,
    #[serde(default)]
    motion: BTreeMap<String, MotionStyleConfig>,
    #[serde(default)]
    figure: Vec<FigureRow>,
    #[serde(default)]
    budget: Vec<BudgetRow>,
}

#[derive(Clone, Debug)]
pub struct RolesTable {
    pub roles: Vec<RoleRow>,
    pub draw: DrawConfig,
    pub motion: BTreeMap<String, MotionStyleConfig>,
    pub figures: Vec<FigureRow>,
    pub budgets: Vec<BudgetRow>,
    pub plants: PlantsConfig,
}

impl RolesTable {
    pub fn load() -> Result<Self, DataError> {
        Self::load_in(sim_core::data::roots())
    }

    pub fn load_in(roots: &Roots) -> Result<Self, DataError> {
        let file = roles_file();
        let layers = data_layers_in(roots, &file)?;
        let mut roles: BTreeMap<String, RoleRow> = BTreeMap::new();
        let mut draw: Option<DrawConfig> = None;
        let mut plants: Option<PlantsConfig> = None;
        let mut motion: BTreeMap<String, MotionStyleConfig> = BTreeMap::new();
        let mut figures: BTreeMap<String, FigureRow> = BTreeMap::new();
        let mut budgets: Vec<BudgetRow> = Vec::new();

        for layer in &layers {
            let raw: RolesFile = toml::from_str(&layer.text)
                .map_err(|e| DataError::new(file.name, layer.source.clone(), e.to_string()))?;
            check_format(raw.format).map_err(|m| DataError::new(file.name, layer.source.clone(), m))?;
            if let Some(d) = raw.draw {
                draw = Some(d);
            }
            if let Some(p) = raw.plants {
                plants = Some(p);
            }
            for (k, v) in raw.motion {
                if !ROLE_MOTIONS.contains(&k.as_str()) {
                    return Err(DataError::new(
                        file.name,
                        layer.source.clone(),
                        format!("needs Rust: [motion.{k}] unknown motion style"),
                    ));
                }
                motion.insert(k, v);
            }
            let ns = layer.source.namespace();
            for mut r in raw.role {
                let id = Id::define(&r.id, ns)
                    .map_err(|m| DataError::new(file.name, layer.source.clone(), m))?
                    .to_string();
                if roles.contains_key(&id) {
                    return Err(DataError::new(file.name, layer.source.clone(), format!("duplicate role {id}")));
                }
                if !ROLE_LAYERS.contains(&r.layer.as_str()) {
                    return Err(DataError::new(file.name, layer.source.clone(), format!("needs Rust: {id}: unknown layer {:?}", r.layer)));
                }
                if !ROLE_PLACEMENTS.contains(&r.placement.as_str()) {
                    return Err(DataError::new(file.name, layer.source.clone(), format!("needs Rust: {id}: unknown placement {:?}", r.placement)));
                }
                if !ROLE_MOTIONS.contains(&r.motion.as_str()) {
                    return Err(DataError::new(file.name, layer.source.clone(), format!("needs Rust: {id}: unknown motion {:?}", r.motion)));
                }
                r.id = id.clone();
                roles.insert(id, r);
            }
            for mut f in raw.figure {
                let id = Id::define(&f.id, ns)
                    .map_err(|m| DataError::new(file.name, layer.source.clone(), m))?
                    .to_string();
                if figures.contains_key(&id) {
                    return Err(DataError::new(file.name, layer.source.clone(), format!("duplicate figure {id}")));
                }
                f.role = Id::parse(&f.role, ns)
                    .map_err(|m| DataError::new(file.name, layer.source.clone(), m))?
                    .to_string();
                if !FIGURE_BUDGETS.contains(&f.budget.as_str()) {
                    return Err(DataError::new(file.name, layer.source.clone(), format!("needs Rust: {id}: unknown budget class {:?}", f.budget)));
                }
                if !ROLE_LAYERS.contains(&f.layer.as_str())
                    || !ROLE_PLACEMENTS.contains(&f.placement.as_str())
                    || !ROLE_MOTIONS.contains(&f.motion.as_str())
                {
                    return Err(DataError::new(file.name, layer.source.clone(), format!("needs Rust: {id}: unknown layer/placement/motion")));
                }
                if !FIGURE_FARS.contains(&f.far.as_str()) {
                    return Err(DataError::new(file.name, layer.source.clone(), format!("needs Rust: {id}: unknown far {:?}", f.far)));
                }
                if !matches!(f.size_from.as_str(), "habitus" | "mass") {
                    return Err(DataError::new(file.name, layer.source.clone(), format!("{id}: unknown size_from {:?}", f.size_from)));
                }
                if f.part.is_empty() {
                    return Err(DataError::new(file.name, layer.source.clone(), format!("{id}: figure must have at least one [[figure.part]]")));
                }
                for (pi, p) in f.part.iter().enumerate() {
                    if !FIGURE_BLOCKS.contains(&p.block.as_str()) {
                        return Err(DataError::new(
                            file.name,
                            layer.source.clone(),
                            format!("needs Rust: {id} part {pi}: unknown block {:?}", p.block),
                        ));
                    }
                    if let Some(at) = &p.at
                        && !FIGURE_ANCHORS.contains(&at.as_str())
                    {
                        return Err(DataError::new(
                            file.name,
                            layer.source.clone(),
                            format!("needs Rust: {id} part {pi}: unknown anchor {at:?}"),
                        ));
                    }
                    if let Some(arr) = &p.arrange
                        && !FIGURE_ARRANGES.contains(&arr.as_str())
                    {
                        return Err(DataError::new(
                            file.name,
                            layer.source.clone(),
                            format!("needs Rust: {id} part {pi}: unknown arrange {arr:?}"),
                        ));
                    }
                    if let Some(col) = &p.colour
                        && !FIGURE_COLOURS.contains(&col.as_str())
                    {
                        return Err(DataError::new(file.name, layer.source.clone(), format!("{id} part {pi}: unknown colour {col:?}")));
                    }
                    if let Some(skin) = &p.skin
                        && !FIGURE_SKINS.contains(&skin.as_str())
                    {
                        return Err(DataError::new(
                            file.name,
                            layer.source.clone(),
                            format!("needs Rust: {id} part {pi}: unknown skin {skin:?}"),
                        ));
                    }
                    if let Some(flex) = p.flex
                        && !(0.0..=1.0).contains(&flex)
                    {
                        return Err(DataError::new(file.name, layer.source.clone(), format!("{id} part {pi}: flex outside 0..=1")));
                    }
                    if let Some(s) = &p.season
                        && !matches!(s.as_str(), "all" | "growing")
                    {
                        return Err(DataError::new(file.name, layer.source.clone(), format!("{id} part {pi}: unknown season {s:?}")));
                    }
                }
                f.id = id.clone();
                figures.insert(id, f);
            }
            for mut b in raw.budget {
                b.band = Id::parse(&b.band, ns)
                    .map_err(|m| DataError::new(file.name, layer.source.clone(), m))?
                    .to_string();
                let sum: f64 = b.share.values().sum();
                if (sum - 1.0).abs() > 1e-3 {
                    return Err(DataError::new(file.name, layer.source.clone(), format!("budget {}: shares sum to {sum}, expected 1.0", b.band)));
                }
                for k in b.share.keys() {
                    if !FIGURE_BUDGETS.contains(&k.as_str()) {
                        return Err(DataError::new(file.name, layer.source.clone(), format!("needs Rust: budget {}: unknown class {k:?}", b.band)));
                    }
                }
                if b.gpu_ms <= 0.0 || b.gpu_mb <= 0.0 || b.cpu_ms <= 0.0 || b.lod_tris.is_empty() {
                    return Err(DataError::new(file.name, layer.source.clone(), format!("budget {}: positive budgets and lod_tris required", b.band)));
                }
                budgets.push(b);
            }
        }

        let draw = draw.ok_or_else(|| DataError::new(file.name, sim_core::data::DataSource::Embedded, "missing [draw]"))?;
        if draw.pool_max == 0 || !(0.0..1.0).contains(&draw.rank_k) || draw.species_in_view == 0 {
            return Err(DataError::new(file.name, sim_core::data::DataSource::Embedded, "[draw]: invalid pool_max/rank_k/species_in_view"));
        }

        let mut plants = plants.ok_or_else(|| DataError::new(file.name, sim_core::data::DataSource::Embedded, "missing [plants]"))?;
        // A bare id names the figure in any namespace (first in id order);
        // kept as the full id.
        let full = figures
            .keys()
            .find(|k| **k == plants.tuft_figure || k.rsplit(':').next() == Some(plants.tuft_figure.as_str()))
            .cloned();
        if let Some(full) = full {
            plants.tuft_figure = full;
        } else {
            return Err(DataError::new(file.name, sim_core::data::DataSource::Embedded, format!("[plants]: unknown tuft_figure {:?}", plants.tuft_figure)));
        }
        if [plants.spacing_m, plants.full_m, plants.range_m, plants.clump_m].iter().any(|v| *v <= 0.0) || plants.variants.is_empty() || plants.variants.iter().any(|v| v.share <= 0.0) {
            return Err(DataError::new(file.name, sim_core::data::DataSource::Embedded, "[plants]: spacing_m, full_m, range_m, clump_m and variant shares must be positive, with at least one variant"));
        }
        if !(0.0..=1.0).contains(&plants.lineage_tint) {
            return Err(DataError::new(file.name, sim_core::data::DataSource::Embedded, "[plants]: lineage_tint must be in 0.0..=1.0"));
        }
        if [plants.shrub_range_m, plants.shrub_lod0_m, plants.canopy_range_m, plants.canopy_lod0_m].iter().any(|v| *v <= 0.0)
            || plants.shrub_lod0_m > plants.shrub_range_m
            || plants.canopy_lod0_m > plants.canopy_range_m
        {
            return Err(DataError::new(
                file.name,
                sim_core::data::DataSource::Embedded,
                "[plants]: shrub/canopy ranges and LOD0 distances must be positive with lod0_m <= range_m",
            ));
        }

        Ok(Self {
            plants,
            roles: roles.into_values().collect(),
            draw,
            motion,
            figures: figures.into_values().collect(),
            budgets,
        })
    }

    pub fn validate_against(&self, bands: &BandsTable, issues: &mut Vec<ValidationIssue>) {
        let role_ids: std::collections::BTreeSet<&str> = self.roles.iter().map(|r| r.id.as_str()).collect();
        for f in &self.figures {
            if !role_ids.contains(f.role.as_str()) {
                issues.push(ValidationIssue::error("roles.toml", format!("figure {}: unknown role {}", f.id, f.role)));
            }
        }
        for b in &self.budgets {
            if !bands.has_band(&b.band) {
                issues.push(ValidationIssue::error("roles.toml", format!("budget: unknown band {}", b.band)));
            }
        }
    }
}
