//! Scenarios: authored starting worlds.
//!
//! A scenario is a folder holding `scenario.toml` and equirectangular TIFF
//! rasters (see `raster.rs`). The manifest names the space level, the hidden
//! seed, knob overrides by key, the starting biosphere and the field files.
//! Loading resamples the rasters onto the space and builds the planet through
//! `World::assemble`, the same path the noise generator uses; fields a
//! scenario leaves out are derived the same way the generator derives them.
//!
//! `export` writes a world back out as a scenario, for round-trip tests,
//! hand editing (repaint a raster, load it again) and regression worlds.
//! `save` (the app's Save scenario) exports and also writes an exact
//! snapshot beside the rasters, named by the manifest's `snapshot`: `open`
//! loads that when this build can read it, so a saved world comes back
//! exactly, and builds from the rasters when it can't (a newer build).
//! `summary` gives what a scenario menu lists.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::knobs::{KnobError, all_knobs};
use crate::geom::{V3, from_lon_lat, length, scale, to_lon_lat};
use sim_space::Space;
use crate::raster::{Kind, Raster, RasterError};
use crate::tectonics::PlateFields;
use crate::world::{InitialFields, Params, StepOptions, World};

pub const MANIFEST: &str = "scenario.toml";

/// Plate per cell and each plate's angular velocity (see `PlateFields`).
type PlateSet = (Vec<u16>, Vec<V3>);

/// The manifest. Unknown keys are errors, so a misspelt or unsupported
/// field fails loudly instead of being ignored.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// Leaf level of the cube-sphere space (`6 · 4^level` leaves); rasters
    /// are resampled to it.
    pub level: u32,
    /// Hidden seed of the timeline (impacts, mutations, plate picks).
    pub seed: u32,
    /// Age the scenario depicts, Ma before present. A label for now: the
    /// simulation clock still starts at zero.
    #[serde(default)]
    pub epoch_ma: f64,
    /// Settle the loaded fields before play (see `relax`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relax: Option<RelaxSpec>,
    /// Knob overrides by registry key; everything else keeps its default.
    /// A number is in the knob's unit; text may carry a unit
    /// (`"planet.co2" = "400 µbar"`), converted once at load.
    #[serde(default)]
    pub knobs: BTreeMap<String, KnobSetting>,
    #[serde(default)]
    pub life: LifeSpec,
    /// The maps to load. Without them the planet is generated from the
    /// level and seed, as a bare `app LEVEL SEED` does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fields: Option<FieldFiles>,
    /// Euler pole of each plate, keyed by its id in the `plate_id` raster.
    /// Required for every id when `plate_id` is given; not allowed without it.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub plates: BTreeMap<String, PlatePole>,
    /// An exact snapshot of the world (`.psnap`, written by `save`), loaded
    /// in place of the rasters when this build can read it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snapshot: Option<PathBuf>,
}

/// A knob override in a manifest: a plain number in the knob's unit, or a
/// value with a unit as text.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum KnobSetting {
    Number(f64),
    Text(String),
}

impl KnobSetting {
    /// The number, if given as one.
    pub fn number(&self) -> Option<f64> {
        match self {
            KnobSetting::Number(v) => Some(*v),
            KnobSetting::Text(_) => None,
        }
    }
}

/// A plate's rotation: counterclockwise about the pole, in the mantle frame.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlatePole {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// Pole latitude and longitude, degrees.
    pub lat: f64,
    pub lon: f64,
    /// Rotation rate, degrees per Myr.
    pub deg_per_myr: f64,
}

impl PlatePole {
    /// Angular velocity vector, rad/yr.
    pub fn omega(&self) -> V3 {
        scale(from_lon_lat(self.lon.to_radians(), self.lat.to_radians()), self.deg_per_myr.to_radians() / 1e6)
    }

    pub fn from_omega(omega: V3, name: &str) -> Self {
        let rate = length(omega);
        let (lon, lat) = if rate > 0.0 { to_lon_lat(scale(omega, 1.0 / rate)) } else { (0.0, std::f64::consts::FRAC_PI_2) };
        PlatePole { name: name.to_string(), lat: lat.to_degrees(), lon: lon.to_degrees(), deg_per_myr: (rate * 1e6).to_degrees() }
    }
}

/// Raster files, relative to the scenario folder.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FieldFiles {
    /// Elevation relative to sea level, m. Required.
    pub elevation: PathBuf,
    /// Crustal thickening rate, m/yr. Default: the generator's background
    /// rate everywhere; plate convergence rewrites it after the first plate
    /// step anyway.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uplift: Option<PathBuf>,
    /// Plate id per pixel (whole numbers; each needs an entry in `[plates]`).
    /// Default: plates grown from random seeds with random poles.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plate_id: Option<PathBuf>,
    /// Crust age, Myr. Default: from depth for ocean floor, 0 on continents.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crust_age: Option<PathBuf>,
    /// Continental crust where > 0.5. Default: elevation above the shelf.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub continental: Option<PathBuf>,
    /// Crustal thickness, m. Default: the thickness that floats each column
    /// where it is (continents), standard oceanic crust (ocean floor).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thickness: Option<PathBuf>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LifeSpec {
    /// The starting biosphere: a key in `data/biospheres.toml`. Without a
    /// `[life]` table, the file's first (lifeless).
    pub biosphere: String,
}

impl Default for LifeSpec {
    fn default() -> Self {
        LifeSpec { biosphere: crate::biospheres::biospheres()[0].key.clone() }
    }
}

/// Settling before play: plates, rivers, hillslopes and impacts are held
/// still while isostasy, flexure and the climate find their balance with
/// the loaded fields. It is simulated time (the clock advances).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RelaxSpec {
    /// Number of settling steps.
    pub steps: u32,
    /// Step length in units of the mantle relaxation time
    /// (`Params::mantle_relaxation_yr`).
    pub step_relaxation_times: f64,
}

impl Default for RelaxSpec {
    fn default() -> Self {
        // Twenty steps of one relaxation time each: isostasy settles to
        // e^-20, and the climate updates several times.
        RelaxSpec { steps: 20, step_relaxation_times: 1.0 }
    }
}

/// How far the planet moved while settling.
#[derive(Clone, Debug)]
pub struct RelaxReport {
    pub years: f64,
    pub rms_elevation_change_m: f64,
    pub max_elevation_change_m: f64,
    pub land_fraction: (f64, f64),
    pub sea_level_m: (f64, f64),
    pub global_mean_temp_c: (f64, f64),
}

impl std::fmt::Display for RelaxReport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        writeln!(f, "settled for {:.0} kyr", self.years / 1e3)?;
        writeln!(f, "  elevation change   rms {:.1} m, max {:.1} m", self.rms_elevation_change_m, self.max_elevation_change_m)?;
        writeln!(f, "  land fraction      {:.4} -> {:.4}", self.land_fraction.0, self.land_fraction.1)?;
        writeln!(f, "  sea level          {:.1} -> {:.1} m", self.sea_level_m.0, self.sea_level_m.1)?;
        write!(f, "  global mean temp   {:.2} -> {:.2} °C", self.global_mean_temp_c.0, self.global_mean_temp_c.1)
    }
}

#[derive(Debug)]
pub enum ScenarioError {
    Io(PathBuf, std::io::Error),
    Parse(PathBuf, toml::de::Error),
    Write(toml::ser::Error),
    Raster(PathBuf, RasterError),
    Knob(KnobError),
    /// Inconsistent manifest or fields.
    Invalid(String),
}

impl std::fmt::Display for ScenarioError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ScenarioError::Io(p, e) => write!(f, "{}: {e}", p.display()),
            ScenarioError::Parse(p, e) => write!(f, "{}: {e}", p.display()),
            ScenarioError::Write(e) => write!(f, "writing manifest: {e}"),
            ScenarioError::Raster(p, e) => write!(f, "{}: {e}", p.display()),
            ScenarioError::Knob(e) => write!(f, "{e}"),
            ScenarioError::Invalid(why) => write!(f, "{why}"),
        }
    }
}

impl std::error::Error for ScenarioError {}

/// A scenario read from disk.
#[derive(Clone, Debug)]
pub struct Scenario {
    pub dir: PathBuf,
    pub manifest: Manifest,
}

impl Scenario {
    pub fn read(dir: impl AsRef<Path>) -> Result<Self, ScenarioError> {
        let dir = dir.as_ref().to_path_buf();
        let path = dir.join(MANIFEST);
        let text = std::fs::read_to_string(&path).map_err(|e| ScenarioError::Io(path.clone(), e))?;
        let manifest = toml::from_str(&text).map_err(|e| ScenarioError::Parse(path, e))?;
        Ok(Scenario { dir, manifest })
    }

    /// Defaults, then the manifest's knobs and starting biosphere.
    pub fn params(&self) -> Result<Params, ScenarioError> {
        let mut p = Params::default();
        for (k, v) in &self.manifest.knobs {
            match v {
                KnobSetting::Number(v) => p.set_knob(k, *v),
                KnobSetting::Text(t) => p.set_knob_text(k, t),
            }
            .map_err(ScenarioError::Knob)?;
        }
        let key = &self.manifest.life.biosphere;
        if crate::biospheres::by_key(key).is_none() {
            let all: Vec<&str> = crate::biospheres::biospheres().iter().map(|b| b.key.as_str()).collect();
            return Err(ScenarioError::Invalid(format!("[life] biosphere {key:?} is not one of {}", all.join(", "))));
        }
        p.evolution.biosphere = key.clone();
        if self.manifest.fields.is_some() {
            // Scenario elevations are relative to their own sea level.
            p.sea_level_m = 0.0;
        }
        // Enforce coarse-view levels <= start leaf level whenever the manifest
        // sets them explicitly (low-level test worlds at level 3–4 without
        // overrides clamp inside ClimateGrid::new / Evolution::new).
        let level = self.manifest.level;
        let has = |k: &str| self.manifest.knobs.contains_key(k);
        if has("numerics.climate_level") && p.climate_level > level {
            return Err(ScenarioError::Invalid(format!(
                "numerics.climate_level ({}) exceeds start leaf level ({level})",
                p.climate_level
            )));
        }
        if has("numerics.gyre_level") && (p.climate.gyre_level > level || p.climate.gyre_level > p.climate_level) {
            return Err(ScenarioError::Invalid(format!(
                "numerics.gyre_level ({}) exceeds start leaf level ({level}) or climate_level ({})",
                p.climate.gyre_level, p.climate_level
            )));
        }
        if has("life.regions_level") && p.evolution.region_level > level {
            return Err(ScenarioError::Invalid(format!(
                "life.regions_level ({}) exceeds start leaf level ({level})",
                p.evolution.region_level
            )));
        }
        Ok(p)
    }

    fn raster(&self, file: &Path) -> Result<Raster, ScenarioError> {
        let path = self.dir.join(file);
        Raster::read_tiff(&path).map_err(|e| ScenarioError::Raster(path, e))
    }

    /// The manifest's rasters on `space`.
    pub fn fields(&self, space: &Space, params: &Params) -> Result<InitialFields, ScenarioError> {
        let Some(f) = &self.manifest.fields else {
            return Ok(World::noise_fields(space, self.manifest.seed, params));
        };
        let elevation = self.raster(&f.elevation)?.to_space(space, Kind::Continuous);
        let uplift = match &f.uplift {
            Some(file) => self.raster(file)?.to_space(space, Kind::Continuous),
            None => vec![params.generation.background_uplift_m_yr; space.len()],
        };
        let field = |file: &Option<PathBuf>, kind| -> Result<Option<Vec<f64>>, ScenarioError> {
            file.as_ref().map(|file| Ok(self.raster(file)?.to_space(space, kind))).transpose()
        };
        let plates = PlateFields {
            plates: self.plates(field(&f.plate_id, Kind::Categorical)?)?,
            age_myr: field(&f.crust_age, Kind::Continuous)?,
            continental: field(&f.continental, Kind::Categorical)?.map(|v| v.iter().map(|&x| x > 0.5).collect()),
            thickness_m: field(&f.thickness, Kind::Continuous)?,
        };
        Ok(InitialFields { elevation, uplift, plates })
    }

    /// Dense plate ids (in order of raster id) and their angular velocities.
    fn plates(&self, ids: Option<Vec<f64>>) -> Result<Option<PlateSet>, ScenarioError> {
        let poles = &self.manifest.plates;
        let Some(ids) = ids else {
            return if poles.is_empty() {
                Ok(None)
            } else {
                Err(ScenarioError::Invalid("[plates] is given but fields.plate_id is not".into()))
            };
        };
        let mut by_id: BTreeMap<u32, &PlatePole> = BTreeMap::new();
        for (key, pole) in poles {
            let id = key.parse().map_err(|_| ScenarioError::Invalid(format!("[plates] key {key:?} is not a plate id")))?;
            by_id.insert(id, pole);
        }
        let mut present: Vec<u32> = Vec::with_capacity(ids.len());
        for &v in &ids {
            if v < 0.0 || v.fract() != 0.0 || v > u32::MAX as f64 {
                return Err(ScenarioError::Invalid(format!("plate id {v} is not a whole number")));
            }
            present.push(v as u32);
        }
        present.sort_unstable();
        present.dedup();
        if present.len() > u16::MAX as usize {
            return Err(ScenarioError::Invalid(format!("{} plates; at most {} are supported", present.len(), u16::MAX)));
        }
        let mut omega = Vec::with_capacity(present.len());
        for id in &present {
            let pole = by_id.get(id).ok_or_else(|| ScenarioError::Invalid(format!("plate {id} has no entry in [plates]")))?;
            omega.push(pole.omega());
        }
        let dense = ids.iter().map(|&v| present.binary_search(&(v as u32)).unwrap() as u16).collect();
        Ok(Some((dense, omega)))
    }

    /// Build the planet, then settle it if the manifest asks.
    pub fn build(&self) -> Result<(World, Option<RelaxReport>), ScenarioError> {
        let params = self.params()?;
        if self.manifest.fields.is_none() {
            // Generated: exactly what `World::new` makes from level and seed.
            let mut world = World::new(self.manifest.level, self.manifest.seed, params);
            let report = self.manifest.relax.as_ref().map(|spec| relax(&mut world, spec));
            return Ok((world, report));
        }
        let space = crate::grid::uniform(self.manifest.level as u8, self.manifest.seed as u64);
        let fields = self.fields(&space, &params)?;
        let mut world = World::assemble(space, fields, self.manifest.seed, params);
        let report = self.manifest.relax.as_ref().map(|spec| relax(&mut world, spec));
        Ok((world, report))
    }

    /// The world: the exact snapshot if there is one this build reads,
    /// else built from the rasters (`build`).
    pub fn open(&self) -> Result<(World, Opened), ScenarioError> {
        if let Some(file) = &self.manifest.snapshot {
            let path = self.dir.join(file);
            match World::load(&path) {
                Ok(world) => return Ok((world, Opened::Exact)),
                Err(e) => {
                    let (world, report) = self.build()?;
                    return Ok((world, Opened::Rebuilt(e.to_string(), report)));
                }
            }
        }
        let (world, report) = self.build()?;
        Ok((world, Opened::Built(report)))
    }

    /// What a menu shows: name, description and key facts. Reads the
    /// manifest and, if any, the snapshot's header; nothing else.
    pub fn summary(&self) -> Summary {
        let m = &self.manifest;
        let snap = m.snapshot.as_ref().map(|f| crate::snapshot::peek(self.dir.join(f)));
        let (time_myr, life) = match &snap {
            Some(Ok(h)) => (Some(h.time_yr / 1e6), if h.lineages > 0 { "alive".to_string() } else { "none".to_string() }),
            _ => (None, m.life.biosphere.clone()),
        };
        Summary {
            name: m.name.clone(),
            description: m.description.clone(),
            level: m.level,
            seed: m.seed,
            epoch_ma: m.epoch_ma,
            time_myr,
            life,
            exact: matches!(snap, Some(Ok(_))),
            generated: m.fields.is_none(),
        }
    }
}

/// How `Scenario::open` made the world.
#[derive(Debug)]
pub enum Opened {
    /// From the snapshot, exactly as saved.
    Exact,
    /// From the rasters (and settled, if the manifest asks).
    Built(Option<RelaxReport>),
    /// From the rasters because the snapshot couldn't be read (why).
    Rebuilt(String, Option<RelaxReport>),
}

/// A scenario as a menu lists it.
#[derive(Clone, Debug, PartialEq)]
pub struct Summary {
    pub name: String,
    pub description: String,
    pub level: u32,
    pub seed: u32,
    /// The age it depicts, Ma before present (a label).
    pub epoch_ma: f64,
    /// Simulated time when saved, Myr (scenarios saved from play).
    pub time_myr: Option<f64>,
    /// The starting biosphere's key (`biospheres.toml`), or "alive" or
    /// "none" for a saved world.
    pub life: String,
    /// Opens exactly as saved (a snapshot this build reads).
    pub exact: bool,
    /// Grown from the level and seed (no field files).
    pub generated: bool,
}

/// A folder name for a scenario called `name`: lower case letters and
/// digits, the rest as single dashes ("Ice world 2" → "ice-world-2").
pub fn folder_name(name: &str) -> String {
    let mut out = String::new();
    for c in name.trim().chars().flat_map(char::to_lowercase) {
        if c.is_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() { "scenario".into() } else { out }
}

/// Save a played world as a scenario in `dir`: `export`'s rasters and
/// manifest (editable, and readable by later builds) plus an exact
/// snapshot, `world.psnap`, which `open` prefers.
pub fn save(world: &World, dir: impl AsRef<Path>, name: &str, description: &str) -> Result<Manifest, ScenarioError> {
    let dir = dir.as_ref();
    let mut manifest = export(world, dir, name, description, default_width(world.level()))?;
    let file = format!("world.{}", crate::snapshot::EXTENSION);
    let path = dir.join(&file);
    world.save(&path).map_err(|e| ScenarioError::Invalid(format!("{}: {e}", path.display())))?;
    manifest.snapshot = Some(file.into());
    write_manifest(dir, &manifest)?;
    Ok(manifest)
}

fn write_manifest(dir: &Path, manifest: &Manifest) -> Result<(), ScenarioError> {
    let text = toml::to_string_pretty(manifest).map_err(ScenarioError::Write)?;
    let path = dir.join(MANIFEST);
    std::fs::write(&path, text).map_err(|e| ScenarioError::Io(path, e))
}

/// Hold plates, rivers, hillslopes, landslides and impacts still and step,
/// so isostasy, flexure and climate settle against the loaded fields.
pub fn relax(world: &mut World, spec: &RelaxSpec) -> RelaxReport {
    let before = world.elevation().to_vec();
    let s0 = world.stats();
    let dt = world.params.mantle_relaxation_yr * spec.step_relaxation_times;
    let opts = StepOptions { erosion: false, impacts: false, tectonics: false, coast: true };
    let was_frozen = world.refine_frozen;
    world.refine_frozen = true;
    for _ in 0..spec.steps {
        world.step_with(dt, opts);
    }
    world.refine_frozen = was_frozen;
    let s1 = world.stats();
    let (mut sq, mut max) = (0.0f64, 0.0f64);
    for (a, b) in before.iter().zip(world.elevation()) {
        let d = b - a;
        sq += d * d;
        max = max.max(d.abs());
    }
    RelaxReport {
        years: dt * spec.steps as f64,
        rms_elevation_change_m: (sq / before.len().max(1) as f64).sqrt(),
        max_elevation_change_m: max,
        land_fraction: (s0.land_fraction, s1.land_fraction),
        sea_level_m: (s0.sea_level_m, s1.sea_level_m),
        global_mean_temp_c: (s0.global_mean_temp_c, s1.global_mean_temp_c),
    }
}

/// Raster width for a space level: about two pixels per cell at the equator,
/// so every cell owns at least one pixel.
pub fn default_width(level: u32) -> usize {
    10 << level
}

/// Write `world` as a scenario in `dir`: elevation (relative to the current
/// sea level), uplift, plate ids, crust age, continents and thickness, drawn
/// cell by cell (so loading at the same level gives them back exactly); each
/// plate's Euler pole; the knobs that differ from the defaults; and the
/// starting biosphere setting. Atmosphere knobs carry the current gases. The
/// ocean-volume knob is left out: the exported sea level already holds
/// today's water, so the new planet starts at 1×.
///
/// Not carried: living lineages, plate rotation history, and the split of
/// thickness into tectonic crust and surface load (all of it loads as
/// tectonic crust). For an exact copy, use a snapshot.
pub fn export(world: &World, dir: impl AsRef<Path>, name: &str, description: &str, width: usize) -> Result<Manifest, ScenarioError> {
    let dir = dir.as_ref();
    std::fs::create_dir_all(dir).map_err(|e| ScenarioError::Io(dir.to_path_buf(), e))?;
    let height = (width / 2).max(1);
    let sea = world.params.sea_level_m;
    let rel: Vec<f64> = world.elevation().iter().map(|h| h - sea).collect();
    let write = |file: &str, field: &[f64]| {
        let path = dir.join(file);
        Raster::from_space_cells(&world.space, field, width, height)
            .write_tiff(&path)
            .map_err(|e| ScenarioError::Raster(path, e))
    };
    write("elevation.tif", &rel)?;
    write("uplift.tif", world.uplift())?;
    let t = &world.crust;
    // Only plates that own cells, renumbered densely in id order.
    let mut used: Vec<u16> = t.plate.clone();
    used.sort_unstable();
    used.dedup();
    let ids: Vec<f64> = t.plate.iter().map(|k| used.binary_search(k).unwrap() as f64).collect();
    write("plate_id.tif", &ids)?;
    write("crust_age.tif", &t.age_myr)?;
    write("continental.tif", &t.continental.iter().map(|&c| if c { 1.0 } else { 0.0 }).collect::<Vec<_>>())?;
    write("thickness.tif", &t.thickness_m)?;
    let plates =
        used.iter().enumerate().map(|(i, &k)| (i.to_string(), PlatePole::from_omega(world.plates.plates[k as usize].omega, ""))).collect();

    let defaults = Params::default();
    let knobs = all_knobs()
        .filter(|k| k.key != "planet.ocean_volume")
        .filter_map(|k| {
            let v = world.params.knob(k.key)?;
            (Some(v) != defaults.knob(k.key)).then(|| (k.key.to_string(), KnobSetting::Number(v)))
        })
        .collect();
    let manifest = Manifest {
        name: name.to_string(),
        description: if description.is_empty() {
            format!("Exported at {:.2} Myr from seed {}.", world.time_yr / 1e6, world.seed)
        } else {
            description.to_string()
        },
        level: world.level(),
        seed: world.seed,
        epoch_ma: 0.0,
        relax: None,
        knobs,
        life: LifeSpec { biosphere: world.params.evolution.biosphere.clone() },
        fields: Some(FieldFiles {
            elevation: "elevation.tif".into(),
            uplift: Some("uplift.tif".into()),
            plate_id: Some("plate_id.tif".into()),
            crust_age: Some("crust_age.tif".into()),
            continental: Some("continental.tif".into()),
            thickness: Some("thickness.tif".into()),
        }),
        plates,
        snapshot: None,
    };
    write_manifest(dir, &manifest)?;
    Ok(manifest)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> PathBuf {
        std::env::temp_dir().join(format!("planetsim-scenario-{tag}-{}", std::process::id()))
    }


    #[test]
    fn manifest_parses_and_rejects_unknown_fields() {
        let ok = r#"
            name = "t"
            level = 4
            seed = 1
            [knobs]
            "planet.obliquity" = 30
            [life]
            biosphere = "primordial"
            [fields]
            elevation = "e.tif"
        "#;
        let m: Manifest = toml::from_str(ok).unwrap();
        assert_eq!(m.knobs["planet.obliquity"], KnobSetting::Number(30.0));
        assert_eq!(m.life.biosphere, "primordial");
        let misspelt = format!("{ok}plate_ids = \"p.tif\"\n");
        assert!(toml::from_str::<Manifest>(&misspelt).is_err());
    }

    #[test]
    fn bad_knob_is_an_error() {
        let s = Scenario {
            dir: PathBuf::new(),
            manifest: toml::from_str("name='t'\nlevel=3\nseed=1\n[knobs]\n'planet.obliquity'=500\n[fields]\nelevation='e.tif'").unwrap(),
        };
        assert!(matches!(s.params(), Err(ScenarioError::Knob(KnobError::OutOfRange { .. }))));
    }

    /// World → scenario → world at the same level: fields come back exactly
    /// (up to f32 rounding), changed knobs come back, and the fields build a
    /// planet like the original.
    #[test]
    fn export_round_trip() {
        let level = 5;
        let mut params = Params::default();
        params.set_knob("planet.obliquity", 31.0).unwrap();
        params.evolution.biosphere = "lifeless".into();
        let mut w = World::new_uniform(level, 11, params);
        // Past a plate step, so plates have moved and rest frames rebuilt.
        for _ in 0..15 {
            w.step(1e5);
        }
        let dir = tmp("roundtrip");
        let m = export(&w, &dir, "round trip", "", default_width(level)).unwrap();
        assert_eq!(m.knobs.get("planet.obliquity").and_then(KnobSetting::number), Some(31.0));
        assert!(!m.knobs.contains_key("planet.ocean_volume"));

        let s = Scenario::read(&dir).unwrap();
        assert_eq!(s.manifest, m);
        let p = s.params().unwrap();
        assert_eq!(p.climate.obliquity_deg, 31.0);
        let space = crate::grid::uniform(level as u8, 0);
        let f = s.fields(&space, &p).unwrap();
        std::fs::remove_dir_all(&dir).ok();

        let sea = w.params.sea_level_m;
        let orig: Vec<f64> = w.elevation().iter().map(|h| h - sea).collect();
        let close = |a: &[f64], b: &[f64], what: &str| {
            for (i, (x, y)) in a.iter().zip(b).enumerate() {
                assert!((x - y).abs() <= 1e-6 * x.abs().max(1.0), "{what} at cell {i}: {x} vs {y}");
            }
        };
        close(&orig, &f.elevation, "elevation");
        close(w.uplift(), &f.uplift, "uplift");

        // Plates come back renumbered densely, with the same poles and crust.
        let t = &w.crust;
        let mut used = t.plate.clone();
        used.sort_unstable();
        used.dedup();
        let (ids, omega) = f.plates.plates.clone().expect("plates loaded");
        for (i, (&k, &d)) in t.plate.iter().zip(&ids).enumerate() {
            assert_eq!(used[d as usize], k, "plate at cell {i}");
        }
        for (d, &k) in used.iter().enumerate() {
            let (a, b) = (w.plates.plates[k as usize].omega, omega[d]);
            let tol = 1e-12 * crate::geom::length(a).max(1e-30);
            assert!((0..3).all(|c| (a[c] - b[c]).abs() <= tol), "Euler vector of plate {k}: {a:?} vs {b:?}");
        }
        close(&t.age_myr, f.plates.age_myr.as_ref().unwrap(), "crust age");
        close(&t.thickness_m, f.plates.thickness_m.as_ref().unwrap(), "thickness");
        assert_eq!(&t.continental, f.plates.continental.as_ref().unwrap());

        // And the loaded fields build a planet with those plates.
        let built = World::assemble(space, f, s.manifest.seed, p);
        assert_eq!(built.plates.plates.len(), used.len());
        assert!(built.crust.plate.iter().zip(&ids).all(|(a, b)| a == b));
        let (a, b) = (w.stats().land_fraction, built.stats().land_fraction);
        assert!((a - b).abs() < 0.05, "land fraction {a:.3} vs {b:.3}");
    }

    #[test]
    fn plate_poles_must_match_plate_ids() {
        let dir = tmp("poles");
        std::fs::create_dir_all(&dir).unwrap();
        Raster::new(8, 4, vec![0.0; 32]).unwrap().write_tiff(dir.join("e.tif")).unwrap();
        let ids: Vec<f32> = (0..32).map(|i| if i % 8 < 4 { 2.0 } else { 7.0 }).collect();
        Raster::new(8, 4, ids).unwrap().write_tiff(dir.join("p.tif")).unwrap();
        let space = crate::grid::uniform(2, 0);
        let load = |toml: &str| {
            let s = Scenario { dir: dir.clone(), manifest: toml::from_str(toml).unwrap() };
            s.fields(&space, &Params::default()).map(|f| f.plates.plates)
        };
        let base = "name='t'\nlevel=2\nseed=1\n[fields]\nelevation='e.tif'\n";
        let pole = |id: u32| format!("[plates.{id}]\nlat=10\nlon=20\ndeg_per_myr=0.5\n");
        let with_ids = format!("{base}plate_id='p.tif'\n");
        let ok = load(&format!("{with_ids}{}{}", pole(2), pole(7))).unwrap().unwrap();
        assert_eq!(ok.1.len(), 2);
        assert!(ok.0.iter().all(|&k| k < 2) && ok.0.contains(&0) && ok.0.contains(&1));
        let missing = load(&format!("{with_ids}{}", pole(2)));
        let orphan = load(&format!("{base}{}", pole(2)));
        std::fs::remove_dir_all(&dir).ok();
        assert!(matches!(missing, Err(ScenarioError::Invalid(ref m)) if m.contains("plate 7")), "{missing:?}");
        assert!(matches!(orphan, Err(ScenarioError::Invalid(_))), "{orphan:?}");
    }

    #[test]
    fn pole_round_trips() {
        let p = PlatePole { name: String::new(), lat: -33.5, lon: 141.25, deg_per_myr: 0.87 };
        let q = PlatePole::from_omega(p.omega(), "");
        assert!((p.lat - q.lat).abs() < 1e-9 && (p.lon - q.lon).abs() < 1e-9 && (p.deg_per_myr - q.deg_per_myr).abs() < 1e-12);
    }

    #[test]
    fn relax_holds_plates_and_restores_knobs() {
        let mut params = Params::default();
        params.evolution.biosphere = "lifeless".into();
        let mut w = World::new(5, 5, params);
        let plates = w.crust.plate.clone();
        let before = w.params.clone();
        let r = relax(&mut w, &RelaxSpec { steps: 5, step_relaxation_times: 1.0 });
        assert_eq!(w.crust.plate, plates);
        assert_eq!(w.params.step_yr, before.step_yr);
        assert_eq!(w.params.k_fluvial, before.k_fluvial);
        assert_eq!(w.params.threshold_slope, before.threshold_slope);
        assert!(r.years > 0.0 && r.rms_elevation_change_m.is_finite());
    }

    /// A saved scenario opens exactly from its snapshot, lists its facts,
    /// and builds from its rasters when the snapshot can't be read.
    #[test]
    fn saved_scenario_opens_exactly() {
        let dir = tmp("save");
        let mut w = World::new(3, 9, Params::default());
        for _ in 0..3 {
            w.step(1e5);
        }
        let m = save(&w, &dir, "Ice world 2", "A test world.").unwrap();
        assert_eq!(m.snapshot.as_deref(), Some(Path::new("world.psnap")));
        let s = Scenario::read(&dir).unwrap();
        let sum = s.summary();
        assert!(sum.exact && sum.name == "Ice world 2" && sum.description == "A test world.", "{sum:?}");
        assert_eq!((sum.level, sum.seed), (3, 9));
        assert!((sum.time_myr.unwrap() - w.time_yr / 1e6).abs() < 1e-9);
        let (back, how) = s.open().unwrap();
        assert!(matches!(how, Opened::Exact), "{how:?}");
        assert_eq!(back.snapshot_bytes().unwrap(), w.snapshot_bytes().unwrap());
        // An unreadable snapshot (another build's) falls back to the rasters.
        std::fs::write(dir.join("world.psnap"), b"not a snapshot").unwrap();
        let s = Scenario::read(&dir).unwrap();
        assert!(!s.summary().exact);
        let (_, how) = s.open().unwrap();
        std::fs::remove_dir_all(&dir).ok();
        assert!(matches!(how, Opened::Rebuilt(..)), "{how:?}");
    }

    #[test]
    fn folder_names_are_plain() {
        assert_eq!(folder_name("Ice world 2"), "ice-world-2");
        assert_eq!(folder_name("  Pangaea: at 250 Ma! "), "pangaea-at-250-ma");
        assert_eq!(folder_name("??"), "scenario");
    }
    /// A scenario without field files is the generated planet `World::new`
    /// makes at its level and seed, with its biosphere.
    #[test]
    fn generated_scenario_is_world_new() {
        let toml = "name='g'\nlevel=3\nseed=4\n[life]\nbiosphere='primordial'\n";
        let s = Scenario { dir: PathBuf::new(), manifest: toml::from_str(toml).unwrap() };
        let (w, how) = s.open().unwrap();
        assert!(matches!(how, Opened::Built(None)));
        let mut p = Params::default();
        p.evolution.biosphere = "primordial".into();
        assert_eq!(w.snapshot_bytes().unwrap(), World::new(3, 4, p).snapshot_bytes().unwrap());
        let bad = Scenario { dir: PathBuf::new(), manifest: toml::from_str("name='g'\nlevel=3\nseed=4\n[life]\nbiosphere='none'\n").unwrap() };
        assert!(matches!(bad.open(), Err(ScenarioError::Invalid(_))));
    }
}
