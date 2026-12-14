//! `bands.toml` and `detail.toml` loaders (`docs/band0-spec.md`,
//! `docs/band1-spec.md`).

use std::collections::BTreeSet;

use serde::Deserialize;
use sim_core::data::{CORE, DataError, DataFile, Id, Roots, core_layer_in};

use super::check_format;

// --------------------------------------------------------------- bands.toml

pub fn bands_file() -> DataFile {
    sim_core::data_file!("../sim/data", "bands.toml")
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BandRow {
    pub id: String,
    pub label: String,
    pub detail_m: f64,
    pub view_m: f64,
    pub wavelengths_m: [f64; 2],
    pub octaves: u32,
    pub features: u32,
    pub per_pixel_noise: bool,
    pub organisms: u32,
    pub clutter: u32,
    pub rocks: u32,
    pub made_by: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlendConfig {
    pub octave_fade: [f64; 2],
    pub instance_fade: f64,
    pub grow_margin: f64,
    pub context_tile_m: f64,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MosaicProcess {
    pub id: String,
    pub period_yr: Option<f64>,
    pub period_field: Option<String>,
    pub period_from: Option<String>,
    pub bands: Vec<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MosaicConfig {
    pub blend_s: f64,
    pub hold_factor: f64,
    #[serde(default)]
    pub process: Vec<MosaicProcess>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BandsFile {
    format: u32,
    band: Vec<BandRow>,
    blend: BlendConfig,
    mosaic: MosaicConfig,
}

#[derive(Clone, Debug)]
pub struct BandsTable {
    pub bands: Vec<BandRow>,
    pub blend: BlendConfig,
    pub mosaic: MosaicConfig,
}

impl BandsTable {
    pub fn load() -> Result<Self, DataError> {
        Self::load_in(sim_core::data::roots())
    }

    pub fn load_in(roots: &Roots) -> Result<Self, DataError> {
        let file = bands_file();
        let layer = core_layer_in(roots, &file)?;
        Self::parse(&layer.text).map_err(|m| DataError::new(file.name, layer.source.clone(), m))
    }

    pub fn parse(text: &str) -> Result<Self, String> {
        let raw: BandsFile = toml::from_str(text).map_err(|e| e.to_string())?;
        check_format(raw.format)?;
        let mut seen = BTreeSet::new();
        let mut bands = Vec::with_capacity(raw.band.len());
        for mut b in raw.band {
            let id = Id::define(&b.id, CORE)?.to_string();
            if !seen.insert(id.clone()) {
                return Err(format!("duplicate band id {id}"));
            }
            if b.detail_m <= 0.0 || !b.detail_m.is_finite() {
                return Err(format!("{id}: detail_m must be positive"));
            }
            if b.view_m <= 0.0 || !b.view_m.is_finite() {
                return Err(format!("{id}: view_m must be positive"));
            }
            if b.wavelengths_m[0] <= 0.0 || b.wavelengths_m[0] >= b.wavelengths_m[1] {
                return Err(format!("{id}: wavelengths_m must be [lo, hi] with 0 < lo < hi"));
            }
            if b.per_pixel_noise {
                return Err(format!("{id}: per_pixel_noise must be false (bake, don't compute per pixel)"));
            }
            if !matches!(b.made_by.as_str(), "stateless" | "sim") {
                return Err(format!("{id}: unknown made_by {:?}", b.made_by));
            }
            b.id = id;
            bands.push(b);
        }
        if raw.blend.octave_fade[0] < 2.0 || raw.blend.octave_fade[0] >= raw.blend.octave_fade[1] {
            return Err("blend.octave_fade must be [lo, hi] with 2.0 <= lo < hi".into());
        }
        if !(0.0..1.0).contains(&raw.blend.instance_fade) {
            return Err("blend.instance_fade must be in (0, 1)".into());
        }
        if !(0.0..1.0).contains(&raw.blend.grow_margin) {
            return Err("blend.grow_margin must be in (0, 1)".into());
        }
        if raw.blend.context_tile_m <= 0.0 {
            return Err("blend.context_tile_m must be positive".into());
        }
        if raw.mosaic.blend_s <= 0.0 || raw.mosaic.hold_factor <= 0.0 {
            return Err("mosaic.blend_s and hold_factor must be positive".into());
        }
        let mut proc_seen = BTreeSet::new();
        let mut procs = Vec::with_capacity(raw.mosaic.process.len());
        for mut p in raw.mosaic.process {
            let id = Id::define(&p.id, CORE)?.to_string();
            if !proc_seen.insert(id.clone()) {
                return Err(format!("duplicate mosaic process {id}"));
            }
            let sources = usize::from(p.period_yr.is_some())
                + usize::from(p.period_field.is_some())
                + usize::from(p.period_from.is_some());
            if sources != 1 {
                return Err(format!("{id}: set exactly one of period_yr, period_field, period_from"));
            }
            if let Some(yr) = p.period_yr
                && (yr <= 0.0 || !yr.is_finite())
            {
                return Err(format!("{id}: period_yr must be positive"));
            }
            if let Some(from) = &p.period_from
                && !matches!(from.as_str(), "tide" | "day")
            {
                return Err(format!("needs Rust: {id}: unknown period_from {from:?}"));
            }
            if p.bands.is_empty() {
                return Err(format!("{id}: bands must not be empty"));
            }
            for b in &mut p.bands {
                let bid = Id::parse(b, CORE)?.to_string();
                if !seen.contains(&bid) {
                    return Err(format!("{id}: unknown band {bid}"));
                }
                *b = bid;
            }
            p.id = id;
            procs.push(p);
        }
        Ok(Self {
            bands,
            blend: raw.blend,
            mosaic: MosaicConfig { blend_s: raw.mosaic.blend_s, hold_factor: raw.mosaic.hold_factor, process: procs },
        })
    }

    pub fn has_band(&self, id: &str) -> bool {
        self.bands.iter().any(|b| b.id == id)
    }

    pub fn get(&self, id: &str) -> Option<&BandRow> {
        self.bands.iter().find(|b| b.id == id)
    }
}

// --------------------------------------------------------------- detail.toml

pub fn detail_file() -> DataFile {
    sim_core::data_file!("../sim/data", "detail.toml")
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PowerLaw {
    pub coeff: f64,
    pub exp: f64,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DayRangeLaw {
    pub coeff_m: f64,
    pub exp: f64,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BeachSlopeByGrain {
    pub clay: f64,
    pub sand: f64,
    pub grit: f64,
    pub scree: f64,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WetFactor {
    pub dry: f64,
    pub wet: f64,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BandedVeg {
    pub precip_m_yr: [f64; 2],
    pub slope: [f64; 2],
    pub wavelength_m: [f64; 2],
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChannelSection {
    pub head_area_m2: f64,
    pub head_slope_exp: f64,
    pub width: PowerLaw,
    pub depth: PowerLaw,
    pub bankfull_over_mean: f64,
    pub braid: PowerLaw,
    pub meander_wavelength: f64,
    pub riffle_spacing: f64,
    pub floodplain_depths: f64,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SurfSection {
    pub breaker_index: f64,
    pub beach_slope: BeachSlopeByGrain,
    pub cusps: bool,
    pub cusp_min_slope: f64,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScarpSection {
    pub repose_slope: f64,
    pub free_face_yr: f64,
    pub diffusivity_from: String,
    pub wet_factor: WetFactor,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TalusSection {
    pub cliff_slope: f64,
    pub repose_slope: f64,
    pub block_joint_factor: f64,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StandSection {
    pub shell_spacing_m: f64,
    pub shell_height_m: f64,
    pub species_cell_m: f64,
    pub species_per_cell: u32,
    pub gap_crowns: [u32; 2],
    pub banded: BandedVeg,
    pub limit_spreads: f64,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MoversSection {
    pub spacing_bodies: f64,
    pub day_range: DayRangeLaw,
    pub trail_bodies_min: f64,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MoundsSection {
    pub spacing_m: [f64; 2],
    pub height_m: [f64; 2],
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DetailTable {
    pub format: u32,
    pub channel: ChannelSection,
    pub surf: SurfSection,
    pub scarp: ScarpSection,
    pub talus: TalusSection,
    pub stand: StandSection,
    pub movers: MoversSection,
    pub mounds: MoundsSection,
}

impl DetailTable {
    pub fn load() -> Result<Self, DataError> {
        Self::load_in(sim_core::data::roots())
    }

    pub fn load_in(roots: &Roots) -> Result<Self, DataError> {
        let file = detail_file();
        let layer = core_layer_in(roots, &file)?;
        Self::parse(&layer.text).map_err(|m| DataError::new(file.name, layer.source.clone(), m))
    }

    pub fn parse(text: &str) -> Result<Self, String> {
        let t: Self = toml::from_str(text).map_err(|e| e.to_string())?;
        check_format(t.format)?;
        if t.channel.head_area_m2 <= 0.0 || t.channel.bankfull_over_mean <= 0.0 || t.channel.meander_wavelength <= 0.0 {
            return Err("[channel]: head_area_m2, bankfull_over_mean, meander_wavelength must be positive".into());
        }
        if t.surf.breaker_index <= 0.0 || t.surf.cusp_min_slope <= 0.0 {
            return Err("[surf]: breaker_index and cusp_min_slope must be positive".into());
        }
        if t.scarp.diffusivity_from != "material" {
            return Err(format!("needs Rust: [scarp] diffusivity_from {:?} is not \"material\"", t.scarp.diffusivity_from));
        }
        if t.scarp.repose_slope <= 0.0 || t.scarp.free_face_yr <= 0.0 || t.scarp.wet_factor.dry <= 0.0 || t.scarp.wet_factor.wet <= 0.0 {
            return Err("[scarp]: slopes, free_face_yr and wet_factor must be positive".into());
        }
        if t.talus.cliff_slope <= t.talus.repose_slope || t.talus.repose_slope <= 0.0 {
            return Err("[talus]: require 0 < repose_slope < cliff_slope".into());
        }
        if t.stand.species_per_cell == 0 || t.stand.species_cell_m <= 0.0 || t.stand.gap_crowns[0] > t.stand.gap_crowns[1] {
            return Err("[stand]: invalid species_per_cell, species_cell_m or gap_crowns".into());
        }
        if t.movers.spacing_bodies <= 0.0 || t.movers.day_range.coeff_m <= 0.0 || t.movers.trail_bodies_min <= 0.0 {
            return Err("[movers]: positive values required".into());
        }
        if t.mounds.spacing_m[0] <= 0.0 || t.mounds.spacing_m[0] >= t.mounds.spacing_m[1]
            || t.mounds.height_m[0] <= 0.0 || t.mounds.height_m[0] >= t.mounds.height_m[1]
        {
            return Err("[mounds]: require 0 < min < max for spacing_m and height_m".into());
        }
        Ok(t)
    }
}
