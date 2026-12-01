//! Scenarios: authored starting worlds.
//!
//! A scenario is a folder holding `scenario.toml` and equirectangular TIFF
//! rasters (see `raster.rs`). The manifest names the mesh level, the hidden
//! seed, knob overrides by key, the starting biosphere and the field files.
//! Loading resamples the rasters onto the mesh and builds the planet through
//! `World::assemble`, the same path the noise generator uses; fields a
//! scenario leaves out are derived the same way the generator derives them.
//!
//! `export` writes a world back out as a scenario, for round-trip tests,
//! hand editing (repaint a raster, load it again) and regression worlds.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::knobs::{KNOBS, KnobError};
use crate::mesh::Mesh;
use crate::raster::{Kind, Raster, RasterError};
use crate::world::{InitialFields, Params, World};

pub const MANIFEST: &str = "scenario.toml";

/// The manifest. Unknown keys are errors, so a field this build can't use
/// yet (plate ids, crust age, Euler poles) fails loudly instead of being
/// ignored.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// Icosphere level of the terrain mesh; rasters are resampled to it.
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
    #[serde(default)]
    pub knobs: BTreeMap<String, f64>,
    #[serde(default)]
    pub life: LifeSpec,
    pub fields: FieldFiles,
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
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LifeStart {
    /// Lifeless.
    #[default]
    None,
    /// Vent microbes in anoxic air.
    Primordial,
    /// A modern-style biosphere: oxygenic plankton, land plants, grazers.
    Modern,
}

impl LifeStart {
    /// `EvolutionParams::start` code.
    fn code(self) -> u32 {
        match self {
            LifeStart::None => 0,
            LifeStart::Primordial => 1,
            LifeStart::Modern => 2,
        }
    }

    fn from_code(c: u32) -> Self {
        match c {
            0 => LifeStart::None,
            1 => LifeStart::Primordial,
            _ => LifeStart::Modern,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LifeSpec {
    #[serde(default)]
    pub start: LifeStart,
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
}

impl std::fmt::Display for ScenarioError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ScenarioError::Io(p, e) => write!(f, "{}: {e}", p.display()),
            ScenarioError::Parse(p, e) => write!(f, "{}: {e}", p.display()),
            ScenarioError::Write(e) => write!(f, "writing manifest: {e}"),
            ScenarioError::Raster(p, e) => write!(f, "{}: {e}", p.display()),
            ScenarioError::Knob(KnobError::Unknown(k)) => write!(f, "unknown knob {k:?}"),
            ScenarioError::Knob(KnobError::OutOfRange { key, value, min, max }) => {
                write!(f, "knob {key} = {value} is outside [{min}, {max}]")
            }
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
        for (k, &v) in &self.manifest.knobs {
            p.set_knob(k, v).map_err(ScenarioError::Knob)?;
        }
        p.evolution.start = self.manifest.life.start.code();
        // Scenario elevations are relative to their own sea level.
        p.sea_level_m = 0.0;
        Ok(p)
    }

    fn raster(&self, file: &Path) -> Result<Raster, ScenarioError> {
        let path = self.dir.join(file);
        Raster::read_tiff(&path).map_err(|e| ScenarioError::Raster(path, e))
    }

    /// The manifest's rasters on `mesh`.
    pub fn fields(&self, mesh: &Mesh, params: &Params) -> Result<InitialFields, ScenarioError> {
        let f = &self.manifest.fields;
        let elevation = self.raster(&f.elevation)?.to_mesh(mesh, Kind::Continuous);
        let uplift = match &f.uplift {
            Some(file) => self.raster(file)?.to_mesh(mesh, Kind::Continuous),
            None => vec![params.generation.background_uplift_m_yr; mesh.len()],
        };
        Ok(InitialFields { elevation, uplift })
    }

    /// Build the planet, then settle it if the manifest asks.
    pub fn build(&self) -> Result<(World, Option<RelaxReport>), ScenarioError> {
        let params = self.params()?;
        let mesh = Mesh::icosphere(self.manifest.level);
        let fields = self.fields(&mesh, &params)?;
        let mut world = World::assemble(mesh, fields, self.manifest.seed, params);
        let report = self.manifest.relax.as_ref().map(|spec| relax(&mut world, spec));
        Ok((world, report))
    }
}

/// Hold plates, rivers, hillslopes, landslides and impacts still and step,
/// so isostasy, flexure and climate settle against the loaded fields.
pub fn relax(world: &mut World, spec: &RelaxSpec) -> RelaxReport {
    let before = world.elevation.clone();
    let s0 = world.stats();
    let dt = world.params.mantle_relaxation_yr * spec.step_relaxation_times;
    let p = &mut world.params;
    let saved = (p.tectonics.step_yr, p.k_fluvial, p.kappa_m2_per_yr, p.marine_kappa_m2_per_yr, p.threshold_slope, p.impacts.rate_per_myr);
    p.tectonics.step_yr = f64::INFINITY;
    p.k_fluvial = 0.0;
    p.kappa_m2_per_yr = 0.0;
    p.marine_kappa_m2_per_yr = 0.0;
    p.threshold_slope = f64::INFINITY;
    p.impacts.rate_per_myr = 0.0;
    for _ in 0..spec.steps {
        world.step(dt);
    }
    let p = &mut world.params;
    (p.tectonics.step_yr, p.k_fluvial, p.kappa_m2_per_yr, p.marine_kappa_m2_per_yr, p.threshold_slope, p.impacts.rate_per_myr) = saved;
    let s1 = world.stats();
    let (mut sq, mut max) = (0.0f64, 0.0f64);
    for (a, b) in before.iter().zip(&world.elevation) {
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

/// Raster width for a mesh level: about two pixels per cell at the equator,
/// so every cell owns at least one pixel.
pub fn default_width(level: u32) -> usize {
    10 << level
}

/// Write `world` as a scenario in `dir`: elevation (relative to the current
/// sea level) and uplift rasters drawn cell by cell (so loading at the same
/// level gives the fields back exactly), the knobs that differ from the defaults,
/// and the starting biosphere setting. Atmosphere knobs carry the current
/// gases. The ocean-volume knob is left out: the exported sea level already
/// holds today's water, so the new planet starts at 1×.
///
/// Not carried yet: plates, crust age and thickness (re-derived from
/// elevation on load), and living lineages.
pub fn export(world: &World, dir: impl AsRef<Path>, name: &str, width: usize) -> Result<Manifest, ScenarioError> {
    let dir = dir.as_ref();
    std::fs::create_dir_all(dir).map_err(|e| ScenarioError::Io(dir.to_path_buf(), e))?;
    let height = (width / 2).max(1);
    let sea = world.params.sea_level_m;
    let rel: Vec<f64> = world.elevation.iter().map(|h| h - sea).collect();
    let write = |file: &str, field: &[f64]| {
        let path = dir.join(file);
        Raster::from_mesh_cells(&world.mesh, field, width, height)
            .write_tiff(&path)
            .map_err(|e| ScenarioError::Raster(path, e))
    };
    write("elevation.tif", &rel)?;
    write("uplift.tif", &world.uplift)?;

    let defaults = Params::default();
    let knobs = KNOBS
        .iter()
        .filter(|k| k.key != "planet.ocean_volume")
        .filter_map(|k| {
            let v = world.params.knob(k.key)?;
            (Some(v) != defaults.knob(k.key)).then(|| (k.key.to_string(), v))
        })
        .collect();
    let manifest = Manifest {
        name: name.to_string(),
        description: format!("Exported at {:.2} Myr from seed {}.", world.time_yr / 1e6, world.seed),
        level: world.mesh.level,
        seed: world.seed,
        epoch_ma: 0.0,
        relax: None,
        knobs,
        life: LifeSpec { start: LifeStart::from_code(world.params.evolution.start) },
        fields: FieldFiles { elevation: "elevation.tif".into(), uplift: Some("uplift.tif".into()) },
    };
    let text = toml::to_string_pretty(&manifest).map_err(ScenarioError::Write)?;
    let path = dir.join(MANIFEST);
    std::fs::write(&path, text).map_err(|e| ScenarioError::Io(path, e))?;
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
            start = "primordial"
            [fields]
            elevation = "e.tif"
        "#;
        let m: Manifest = toml::from_str(ok).unwrap();
        assert_eq!(m.knobs["planet.obliquity"], 30.0);
        assert_eq!(m.life.start, LifeStart::Primordial);
        let unsupported = format!("{ok}plate_id = \"p.tif\"\n");
        assert!(toml::from_str::<Manifest>(&unsupported).is_err());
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
        params.evolution.start = 0;
        let mut w = World::new(level, 11, params);
        for _ in 0..5 {
            w.step(1e5);
        }
        let dir = tmp("roundtrip");
        let m = export(&w, &dir, "round trip", default_width(level)).unwrap();
        assert_eq!(m.knobs.get("planet.obliquity"), Some(&31.0));
        assert!(!m.knobs.contains_key("planet.ocean_volume"));

        let s = Scenario::read(&dir).unwrap();
        assert_eq!(s.manifest, m);
        let p = s.params().unwrap();
        assert_eq!(p.climate.obliquity_deg, 31.0);
        let mesh = Mesh::icosphere(level);
        let f = s.fields(&mesh, &p).unwrap();
        std::fs::remove_dir_all(&dir).ok();

        let sea = w.params.sea_level_m;
        let orig: Vec<f64> = w.elevation.iter().map(|h| h - sea).collect();
        let close = |a: &[f64], b: &[f64], what: &str| {
            for (i, (x, y)) in a.iter().zip(b).enumerate() {
                assert!((x - y).abs() <= 1e-6 * x.abs().max(1.0), "{what} at cell {i}: {x} vs {y}");
            }
        };
        close(&orig, &f.elevation, "elevation");
        close(&w.uplift, &f.uplift, "uplift");

        // And the loaded fields build a planet.
        let built = World::assemble(mesh, f, s.manifest.seed, p);
        let (a, b) = (w.stats().land_fraction, built.stats().land_fraction);
        assert!((a - b).abs() < 0.05, "land fraction {a:.3} vs {b:.3}");
    }

    #[test]
    fn relax_holds_plates_and_restores_knobs() {
        let mut params = Params::default();
        params.evolution.start = 0;
        let mut w = World::new(4, 5, params);
        let plates = w.plates.plate.clone();
        let before = w.params.clone();
        let r = relax(&mut w, &RelaxSpec { steps: 5, step_relaxation_times: 1.0 });
        assert_eq!(w.plates.plate, plates);
        assert_eq!(w.params.tectonics.step_yr, before.tectonics.step_yr);
        assert_eq!(w.params.k_fluvial, before.k_fluvial);
        assert_eq!(w.params.threshold_slope, before.threshold_slope);
        assert!(r.years > 0.0 && r.rms_elevation_change_m.is_finite());
    }
}
