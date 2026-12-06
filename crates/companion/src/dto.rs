//! Typed JSON request and response DTOs for the Companion HTTP API.

use serde::{Deserialize, Serialize};

/// Canonical reference to an encyclopedia topic (`<kind>/<id>`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TopicRefDto {
    pub kind: String,
    pub id: String,
}

/// Structured API error returned with 4xx/5xx status codes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ApiError {
    pub error: String,
    pub code: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
}

impl ApiError {
    pub fn bad_request(code: impl Into<String>, error: impl Into<String>) -> Self {
        Self { error: error.into(), code: code.into(), key: None, min: None, max: None }
    }

    pub fn not_found(code: impl Into<String>, error: impl Into<String>) -> Self {
        Self { error: error.into(), code: code.into(), key: None, min: None, max: None }
    }
}

/// Species resident at the currently inspected globe cell.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct InspectedSpeciesDto {
    pub node: u32,
    pub name: String,
    pub habitat: String,
    pub share: f32,
    pub description: String,
}

/// Currently inspected place on the 3D globe.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct InspectedPlaceDto {
    pub lat_deg: f64,
    pub lon_deg: f64,
    pub coord_label: String,
    pub elevation_m: f64,
    pub is_land: bool,
    pub temperature_c: f64,
    pub precip_m_yr: f64,
    pub soil_fertility: f64,
    pub sea_fertility: f64,
    pub ground_description: String,
    pub era: String,
    pub species: Vec<InspectedSpeciesDto>,
}

/// One chronicle event in `StateDto`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StateEventDto {
    pub time_myr: f64,
    pub kind: String,
    pub text: String,
    pub node: Option<u32>,
}

/// Live planet summary returned by `GET /api/state` and pushed over SSE.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StateDto {
    pub time_myr: f64,
    pub era: String,
    pub era_etymology: String,
    pub seed: u32,
    pub level: u32,
    pub mean_temp_c: f64,
    pub co2_ppm: f64,
    pub co2_ubar: f64,
    pub o2_bar: f64,
    pub ch4_ppm: f64,
    pub pressure_bar: f64,
    pub sea_level_m: f64,
    pub land_fraction: f64,
    pub mean_land_precip_m_yr: f64,
    pub biomass: f64,
    pub land_biomass: f64,
    pub species_alive: usize,
    pub species_ever: usize,
    pub traits_discovered: u32,
    pub traits_total: usize,
    pub credits: f64,
    pub income_myr: f64,
    pub paused: bool,
    pub pace_bias: f64,
    pub target_myr_s: Option<f64>,
    pub unthrottled: bool,
    pub highlighted_lineage_id: Option<u32>,
    pub inspected_place: Option<InspectedPlaceDto>,
    pub selected_topic: Option<TopicRefDto>,
    pub milestones_reached: usize,
    pub milestones_total: usize,
    pub recent_events: Vec<StateEventDto>,
}

/// One styled/linked span in an encyclopedia page or search hit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpanDto {
    pub text: String,
    pub style: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub link_kind: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub link_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tip: Option<String>,
}

/// A specimen thumbnail in an encyclopedia section gallery.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GalleryItemDto {
    pub lineage_id: u32,
    pub name: String,
    pub plate_url: String,
}

/// One headed section of an encyclopedia page.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SectionDto {
    pub heading: String,
    pub paras: Vec<Vec<SpanDto>>,
    pub gallery: Vec<GalleryItemDto>,
}

/// Structured rich-text encyclopedia page (`GET /api/encyclopedia/topic/<kind>/<id>`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PageDto {
    pub kind: String,
    pub id: String,
    pub time_myr: f64,
    pub title: String,
    pub subtitle: Vec<SpanDto>,
    pub subtitle_plain: String,
    pub plate_url: Option<String>,
    pub lineage_id: Option<u32>,
    pub is_living: bool,
    pub sections: Vec<SectionDto>,
}

/// Ranked encyclopedia search hit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchHitDto {
    pub kind: String,
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub spans: Vec<SpanDto>,
}

/// Search response (`GET /api/encyclopedia/search?q=...`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchResponseDto {
    pub query: String,
    pub hits: Vec<SearchHitDto>,
}

/// Living species summary in the browsable encyclopedia index.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct IndexSpeciesDto {
    pub lineage_id: u32,
    pub name: String,
    pub genus: String,
    pub family: String,
    pub order: String,
    pub biomass: f64,
    pub plate_url: String,
    pub summary: String,
}

/// Living species grouped by taxonomic class.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct IndexClassGroupDto {
    pub class_id: u32,
    pub class_name: String,
    pub species: Vec<IndexSpeciesDto>,
}

/// Extinct species summary in the browsable encyclopedia index.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct IndexExtinctDto {
    pub lineage_id: u32,
    pub name: String,
    pub born_myr: f64,
    pub died_myr: f64,
    pub class_name: String,
}

/// Taxon directory entry.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexTaxonDto {
    pub taxon_id: u32,
    pub name: String,
    pub rank: String,
    pub living_count: usize,
    pub ever_count: usize,
    pub etymology: String,
}

/// Trait directory entry.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexTraitDto {
    pub trait_id: usize,
    pub name: String,
    pub note: String,
    pub discovered: bool,
    pub living_count: usize,
    pub origins: u32,
    pub transferable: bool,
    pub generated: bool,
}

/// Milestone directory entry.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct IndexMilestoneDto {
    pub index: usize,
    pub key: String,
    pub title: String,
    pub reached_myr: Option<f64>,
    pub by_name: Option<String>,
    pub by_node: Option<u32>,
}

/// Era directory entry.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct IndexEraDto {
    pub index: usize,
    pub name: String,
    pub start_myr: f64,
    pub end_myr: f64,
    pub current: bool,
    pub etymology: String,
}

/// Full browsable encyclopedia directory (`GET /api/encyclopedia/index`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct IndexDto {
    pub time_myr: f64,
    pub living: Vec<IndexClassGroupDto>,
    pub extinct: Vec<IndexExtinctDto>,
    pub taxa: Vec<IndexTaxonDto>,
    pub traits: Vec<IndexTraitDto>,
    pub milestones: Vec<IndexMilestoneDto>,
    pub eras: Vec<IndexEraDto>,
}

/// One node of the phylogenetic tree (`GET /api/tree`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TreeNodeDto {
    pub node: u32,
    pub parent: Option<u32>,
    pub name: String,
    pub born_myr: f64,
    pub died_myr: Option<f64>,
    pub alive: bool,
    pub biomass: f64,
    pub genus_id: u32,
    pub genus_name: String,
    pub family_id: u32,
    pub family_name: String,
    pub order_id: u32,
    pub order_name: String,
    pub class_id: u32,
    pub class_name: String,
    pub color_rgb: [u8; 3],
    pub summary: Option<String>,
}

/// One event marker on the tree of life.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TreeEventDto {
    pub time_myr: f64,
    pub kind: String,
    pub node: Option<u32>,
    pub text: String,
}

/// Phylogenetic tree, eras, and milestones payload (`GET /api/tree`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TreeDto {
    pub time_myr: f64,
    pub living_count: usize,
    pub ever_count: usize,
    pub eras: Vec<IndexEraDto>,
    pub milestones: Vec<IndexMilestoneDto>,
    pub nodes: Vec<TreeNodeDto>,
    pub events: Vec<TreeEventDto>,
}

/// Single simulation knob metadata and current value.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct KnobDto {
    pub key: String,
    pub name: String,
    pub category: String,
    pub value: f64,
    pub default_value: f64,
    pub units: String,
    pub min: f64,
    pub max: f64,
    pub doc: String,
}

/// Category group of knobs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct KnobCategoryDto {
    pub id: String,
    pub label: String,
    pub knobs: Vec<KnobDto>,
}

/// Response for `GET /api/knobs`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct KnobsResponseDto {
    pub categories: Vec<KnobCategoryDto>,
}

/// Request body for `POST /api/knobs`.
#[derive(Clone, Debug, Deserialize)]
pub struct KnobUpdateReq {
    pub key: String,
    #[serde(default)]
    pub value: Option<f64>,
    #[serde(default)]
    pub text: Option<String>,
}

/// Response body for `POST /api/knobs`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct KnobUpdateRes {
    pub key: String,
    pub value: f64,
    pub units: String,
    pub default_value: f64,
}

/// Request body for `POST /api/command`.
#[derive(Clone, Debug, Deserialize)]
pub struct CommandReq {
    pub action: String,
    #[serde(default)]
    pub lineage_id: Option<u32>,
    #[serde(default)]
    pub lat: Option<f64>,
    #[serde(default)]
    pub lon: Option<f64>,
    #[serde(default)]
    pub topic_kind: Option<String>,
    #[serde(default)]
    pub topic_id: Option<String>,
    #[serde(default)]
    pub factor: Option<f64>,
}

/// Response body for `POST /api/command`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CommandRes {
    pub ok: bool,
    pub action: String,
    pub message: String,
    pub paused: bool,
    pub highlighted_lineage_id: Option<u32>,
}
