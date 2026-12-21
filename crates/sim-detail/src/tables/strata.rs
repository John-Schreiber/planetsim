//! `strata.toml` loader, validator, and initial rock-column generator
//! (data table H; `docs/port-plan-0d0e.md` §4.1; `docs/data-schemas.md`).

use std::collections::BTreeMap;
use std::f64::consts::TAU;

use serde::Deserialize;
use sim_core::data::{DataError, DataFile, Id, Roots, data_layers_in};
use sim_core::dmath::DetMath;
use sim_core::noise::Noise;
use sim_space::columns::RockLayer;
use sim_space::particles::CrustType;

use crate::geology::Setting;

use super::materials::{MaterialClass, MaterialId, MaterialsTable};
use super::{ValidationIssue, check_format};

pub fn strata_file() -> DataFile {
    sim_core::data_file!("../sim/data", "strata.toml")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StrataCrust {
    Continental,
    Oceanic,
}

impl StrataCrust {
    pub fn matches(self, c: CrustType) -> bool {
        matches!((self, c), (StrataCrust::Continental, CrustType::Continental) | (StrataCrust::Oceanic, CrustType::Oceanic))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StrataSetting {
    Platform,
    Orogen,
    Volcanic,
    Rift,
    BasinRange,
    FoldThrust,
    Transform,
}

impl StrataSetting {
    pub fn matches(self, s: Setting) -> bool {
        matches!(
            (self, s),
            (StrataSetting::Platform, Setting::Platform)
                | (StrataSetting::Orogen, Setting::Orogen)
                | (StrataSetting::Volcanic, Setting::Volcanic)
                | (StrataSetting::Rift, Setting::Rift)
                | (StrataSetting::BasinRange, Setting::BasinRange)
                | (StrataSetting::FoldThrust, Setting::FoldThrust)
                | (StrataSetting::Transform, Setting::Transform)
        )
    }
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RegionsConfig {
    pub scale_km: f64,
    pub max_cover_frac: f64,
}

impl Default for RegionsConfig {
    fn default() -> Self {
        Self { scale_km: 900.0, max_cover_frac: 0.25 }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NamedLayerRow {
    pub material: String,
    pub thickness_m: f64,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NamedColumnRow {
    pub id: String,
    pub layers: Vec<NamedLayerRow>,
}

fn default_age_frac() -> [f64; 2] {
    [0.2, 0.8]
}

fn default_chance() -> f64 {
    1.0
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StratumRuleRow {
    pub id: String,
    pub material: String,
    pub order: u16,
    #[serde(default)]
    pub crust: Option<StrataCrust>,
    #[serde(default)]
    pub setting: Option<StrataSetting>,
    #[serde(default)]
    pub age_min_myr: Option<f64>,
    #[serde(default)]
    pub age_max_myr: Option<f64>,
    #[serde(default)]
    pub lat_min_deg: Option<f64>,
    #[serde(default)]
    pub lat_max_deg: Option<f64>,
    #[serde(default)]
    pub temp_min_c: Option<f64>,
    #[serde(default)]
    pub temp_max_c: Option<f64>,
    #[serde(default)]
    pub precip_min_m_yr: Option<f64>,
    #[serde(default)]
    pub precip_max_m_yr: Option<f64>,
    #[serde(default)]
    pub elev_min_m: Option<f64>,
    #[serde(default)]
    pub elev_max_m: Option<f64>,
    pub thickness_m: [f64; 2],
    #[serde(default = "default_age_frac")]
    pub age_frac: [f64; 2],
    #[serde(default = "default_chance")]
    pub chance: f64,
    #[serde(default)]
    pub dip_deg: Option<[f64; 2]>,
}

/// How beds tilt (`[bedding]`).
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BeddingConfig {
    pub tilt_deg_per_km: f64,
    pub max_dip_deg: f64,
    pub unconformity_deg: f64,
    pub blend_m: f64,
    pub show_m: f64,
}

impl BeddingConfig {
    fn check(&self) -> Result<(), String> {
        for (name, v, max) in [
            ("tilt_deg_per_km", self.tilt_deg_per_km, f64::MAX),
            ("max_dip_deg", self.max_dip_deg, 90.0),
            ("unconformity_deg", self.unconformity_deg, 90.0),
            ("blend_m", self.blend_m, f64::MAX),
            ("show_m", self.show_m, f64::MAX),
        ] {
            if !(0.0..=max).contains(&v) {
                return Err(format!("bedding.{name} must be finite, >= 0 and <= {max}"));
            }
        }
        if self.blend_m == 0.0 {
            return Err("bedding.blend_m must be > 0".into());
        }
        Ok(())
    }
}

/// How each rock layer's thin beds are set while it is laid down (`[beds]`).
/// Each function gives 0–1 from the setting; none depends on the step
/// length (rates are m per Myr, distances km). They are stored as
/// `sim_space::columns::Beds` and drawn as thin beds when seen close.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BedsConfig {
    /// Rhythm everywhere: orbital (20/41/100 kyr) cycles show even in open
    /// sea as carbonate–marl couplets.
    pub rhythm_floor: f64,
    /// m: sea-level swings move the shore across ground within about this
    /// height of sea level, so shelf and coast record them most.
    pub rhythm_coast_m: f64,
    /// Added in a lake: lake levels follow orbital wet and dry spells.
    pub rhythm_lake: f64,
    /// Added in a cold climate: glacial cycles swing sea level and supply most.
    pub rhythm_cold: f64,
    /// bar: oxygen at which dry ground reaches 1 − 1/e of full oxidation.
    pub ox_o2_bar: f64,
    /// Oxidation under water as a share of dry land's (marine mud is reduced).
    pub ox_marine: f64,
    /// m/yr: rain at which ground is waterlogged half the time.
    pub ox_wet_rain_m_yr: f64,
    /// Ash in a lava pile itself: tuffs between flows.
    pub ash_vent: f64,
    /// km: e-folding distance of ash fall from a vent.
    pub ash_km: f64,
    /// m/Myr: deposition rate at which half the time is breaks.
    pub pause_rate_m_myr: f64,
    /// Added above sea level: land deposition stops between floods.
    pub pause_land: f64,
    /// Pauses in a lava pile (flow tops weathered between eruptions).
    pub pause_vent: f64,
    /// bar: oxygen assumed for the named and ruled strata of world creation.
    pub strata_o2_bar: f64,
}

impl BedsConfig {
    fn check(&self) -> Result<(), String> {
        for (name, v) in [
            ("rhythm_coast_m", self.rhythm_coast_m),
            ("ox_o2_bar", self.ox_o2_bar),
            ("ox_wet_rain_m_yr", self.ox_wet_rain_m_yr),
            ("ash_km", self.ash_km),
            ("pause_rate_m_myr", self.pause_rate_m_myr),
        ] {
            if !(v.is_finite() && v > 0.0) {
                return Err(format!("beds.{name} must be finite and > 0"));
            }
        }
        for (name, v) in [
            ("rhythm_floor", self.rhythm_floor),
            ("rhythm_lake", self.rhythm_lake),
            ("rhythm_cold", self.rhythm_cold),
            ("ox_marine", self.ox_marine),
            ("ash_vent", self.ash_vent),
            ("pause_land", self.pause_land),
            ("pause_vent", self.pause_vent),
            ("strata_o2_bar", self.strata_o2_bar),
        ] {
            if !(v.is_finite() && v >= 0.0) {
                return Err(format!("beds.{name} must be finite and >= 0"));
            }
        }
        Ok(())
    }

    /// Climate and sea-level swing recorded within a layer laid down `h_m`
    /// above (+) or below (−) sea level, in a lake share `lake` (0–1) and a
    /// cold share `cold` (0–1). Near sea level a 10–100 m swing moves the
    /// shore and the facies over the spot; far from it only the orbital
    /// floor shows.
    pub fn rhythm(&self, h_m: f64, lake: f64, cold: f64) -> f64 {
        let coast = (-h_m.abs() / self.rhythm_coast_m).exp_d();
        (self.rhythm_floor + (1.0 - self.rhythm_floor) * coast + self.rhythm_lake * lake + self.rhythm_cold * cold).clamp(0.0, 1.0)
    }

    /// Iron oxidation on `Composition::ox`'s scale: needs oxygen in the air,
    /// and ground that dries out. Under water, in lakes and in wet ground the
    /// iron stays reduced.
    pub fn ox(&self, o2_bar: f64, h_m: f64, rain_m_yr: f64, lake: f64) -> f64 {
        let air = 1.0 - (-o2_bar.max(0.0) / self.ox_o2_bar).exp_d();
        let dry = if h_m < 0.0 {
            self.ox_marine
        } else {
            (1.0 - lake.clamp(0.0, 1.0)) * self.ox_wet_rain_m_yr / (self.ox_wet_rain_m_yr + rain_m_yr.max(0.0))
        };
        (air * dry).clamp(0.0, 1.0)
    }

    /// Ash falls from a vent `dist_km` away erupting at `share` of a lava
    /// pile's rate (0–1); thin layers far off, thick near.
    pub fn ash(&self, dist_km: f64, share: f64) -> f64 {
        (self.ash_vent * share.clamp(0.0, 1.0) * (-dist_km.max(0.0) / self.ash_km).exp_d()).clamp(0.0, 1.0)
    }

    /// How often deposition stopped: slow deposition is mostly breaks
    /// (hardgrounds, old soils), and land deposition stops between floods.
    pub fn pause(&self, rate_m_myr: f64, h_m: f64) -> f64 {
        let slow = self.pause_rate_m_myr / (self.pause_rate_m_myr + rate_m_myr.max(0.0));
        (slow + if h_m > 0.0 { self.pause_land } else { 0.0 }).clamp(0.0, 1.0)
    }
}

/// How loose sediment turns to rock (`[sediment]`).
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SedimentConfig {
    pub formation_m: f64,
    pub shelf_depth_m: f64,
    pub limestone_temp_c: f64,
    pub evaporite_rain_m_yr: f64,
    pub evaporite_salt: f64,
}

impl SedimentConfig {
    fn check(&self) -> Result<(), String> {
        for (name, v) in [
            ("formation_m", self.formation_m),
            ("shelf_depth_m", self.shelf_depth_m),
            ("evaporite_rain_m_yr", self.evaporite_rain_m_yr),
            ("evaporite_salt", self.evaporite_salt),
        ] {
            if !v.is_finite() || v < 0.0 {
                return Err(format!("sediment.{name} must be finite and >= 0"));
            }
        }
        if !self.limestone_temp_c.is_finite() {
            return Err("sediment.limestone_temp_c must be finite".into());
        }
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StrataFile {
    format: u32,
    #[serde(default)]
    regions: Option<RegionsConfig>,
    #[serde(default)]
    sediment: Option<SedimentConfig>,
    #[serde(default)]
    beds: Option<BedsConfig>,
    bedding: Option<BeddingConfig>,
    #[serde(default)]
    column: Vec<NamedColumnRow>,
    #[serde(default)]
    stratum: Vec<StratumRuleRow>,
}

#[derive(Clone, Debug)]
pub struct StrataTable {
    pub regions: RegionsConfig,
    pub sediment: SedimentConfig,
    pub beds: BedsConfig,
    pub bedding: BeddingConfig,
    pub columns: Vec<NamedColumnRow>,
    column_index: BTreeMap<String, usize>,
    /// Rules sorted by `(order, id)` for deterministic bottom-to-top stacking.
    pub rules: Vec<StratumRuleRow>,
}

/// Inputs for evaluating initial rock columns on one crust particle.
#[derive(Clone, Copy, Debug)]
pub struct ParticleStrataInput {
    pub world_seed: u32,
    pub radius_m: f64,
    pub plate: u16,
    /// Unit vector in the plate's rest frame.
    pub rest: [f64; 3],
    pub crust: CrustType,
    pub setting: Setting,
    pub thickness_m: f64,
    pub age_myr: f64,
    pub abs_lat_deg: f64,
    pub temperature_c: f64,
    pub precip_m_yr: f64,
    pub elev_above_sea_m: f64,
}

/// Generated initial column and structural orientation for one crust particle.
#[derive(Clone, Debug)]
pub struct GeneratedColumn {
    /// Bottom-to-top rock layers above the implicit basement.
    pub layers: Vec<RockLayer>,
    /// Bedding dip angle, radians (0 = flat, pi/2 = vertical).
    pub bedding_dip_rad: f64,
    /// Bedding strike azimuth in the plate's rest frame, radians [0, 2pi).
    pub bedding_strike_rad: f64,
    /// Dominant joint strike azimuth in the plate's rest frame, radians [0, 2pi).
    pub joint_strike_rad: f64,
}

fn check_pair(pair: [f64; 2], min_allowed: f64, max_allowed: f64, strict_pos: bool, label: &str) -> Result<(), String> {
    if !pair[0].is_finite() || !pair[1].is_finite() {
        return Err(format!("{label}: non-finite range"));
    }
    if pair[0] > pair[1] {
        return Err(format!("{label}: min {} > max {}", pair[0], pair[1]));
    }
    if strict_pos && pair[0] <= 0.0 {
        return Err(format!("{label}: min {} must be > 0", pair[0]));
    }
    if pair[0] < min_allowed || pair[1] > max_allowed {
        return Err(format!("{label}: [{}, {}] outside [{min_allowed}, {max_allowed}]", pair[0], pair[1]));
    }
    Ok(())
}

fn check_opt_bounds(lo: Option<f64>, hi: Option<f64>, label: &str) -> Result<(), String> {
    if let Some(a) = lo
        && !a.is_finite()
    {
        return Err(format!("{label}: non-finite min"));
    }
    if let Some(b) = hi
        && !b.is_finite()
    {
        return Err(format!("{label}: non-finite max"));
    }
    if let (Some(a), Some(b)) = (lo, hi)
        && a > b
    {
        return Err(format!("{label}: min {a} > max {b}"));
    }
    Ok(())
}

impl StrataTable {
    pub fn load() -> Result<Self, DataError> {
        Self::load_in(sim_core::data::roots())
    }

    pub fn load_in(roots: &Roots) -> Result<Self, DataError> {
        let file = strata_file();
        let layers = data_layers_in(roots, &file)?;
        let mut regions = RegionsConfig::default();
        let mut sediment = None;
        let mut beds = None;
        let mut bedding = None;
        let mut columns_by_id: BTreeMap<String, NamedColumnRow> = BTreeMap::new();
        let mut rules_by_id: BTreeMap<String, StratumRuleRow> = BTreeMap::new();

        for layer in &layers {
            let raw: StrataFile = toml::from_str(&layer.text)
                .map_err(|e| DataError::new(file.name, layer.source.clone(), e.to_string()))?;
            check_format(raw.format).map_err(|m| DataError::new(file.name, layer.source.clone(), m))?;
            let ns = layer.source.namespace();

            if let Some(s) = raw.sediment {
                s.check().map_err(|m| DataError::new(file.name, layer.source.clone(), m))?;
                sediment = Some(s);
            }
            if let Some(s) = raw.beds {
                s.check().map_err(|m| DataError::new(file.name, layer.source.clone(), m))?;
                beds = Some(s);
            }
            if let Some(s) = raw.bedding {
                s.check().map_err(|m| DataError::new(file.name, layer.source.clone(), m))?;
                bedding = Some(s);
            }
            if let Some(r) = raw.regions {
                if !r.scale_km.is_finite() || r.scale_km <= 0.0 {
                    return Err(DataError::new(file.name, layer.source.clone(), "regions.scale_km must be positive"));
                }
                if !r.max_cover_frac.is_finite() || !(0.0..=0.95).contains(&r.max_cover_frac) {
                    return Err(DataError::new(
                        file.name,
                        layer.source.clone(),
                        "regions.max_cover_frac must be in 0..=0.95",
                    ));
                }
                regions = r;
            }

            for mut col in raw.column {
                let id = Id::define(&col.id, ns)
                    .map_err(|e| DataError::new(file.name, layer.source.clone(), e))?
                    .to_string();
                if columns_by_id.contains_key(&id) {
                    return Err(DataError::new(file.name, layer.source.clone(), format!("duplicate column id {id}")));
                }
                if col.layers.is_empty() {
                    return Err(DataError::new(file.name, layer.source.clone(), format!("{id}: column must have at least one layer")));
                }
                for l in &mut col.layers {
                    l.material = Id::parse(&l.material, ns)
                        .map_err(|e| DataError::new(file.name, layer.source.clone(), e))?
                        .to_string();
                    if !l.thickness_m.is_finite() || l.thickness_m <= 0.0 {
                        return Err(DataError::new(
                            file.name,
                            layer.source.clone(),
                            format!("{id}: layer {} thickness_m must be positive", l.material),
                        ));
                    }
                }
                col.id = id.clone();
                columns_by_id.insert(id, col);
            }

            for mut rule in raw.stratum {
                let id = Id::define(&rule.id, ns)
                    .map_err(|e| DataError::new(file.name, layer.source.clone(), e))?
                    .to_string();
                if rules_by_id.contains_key(&id) {
                    return Err(DataError::new(file.name, layer.source.clone(), format!("duplicate stratum id {id}")));
                }
                rule.material = Id::parse(&rule.material, ns)
                    .map_err(|e| DataError::new(file.name, layer.source.clone(), e))?
                    .to_string();
                check_pair(rule.thickness_m, 0.0, 50_000.0, true, &format!("{id}: thickness_m"))
                    .map_err(|e| DataError::new(file.name, layer.source.clone(), e))?;
                check_pair(rule.age_frac, 0.0, 1.0, false, &format!("{id}: age_frac"))
                    .map_err(|e| DataError::new(file.name, layer.source.clone(), e))?;
                if !rule.chance.is_finite() || !(0.0..=1.0).contains(&rule.chance) {
                    return Err(DataError::new(file.name, layer.source.clone(), format!("{id}: chance outside 0..=1")));
                }
                if let Some(dip) = rule.dip_deg {
                    check_pair(dip, 0.0, 90.0, false, &format!("{id}: dip_deg"))
                        .map_err(|e| DataError::new(file.name, layer.source.clone(), e))?;
                }
                check_opt_bounds(rule.age_min_myr, rule.age_max_myr, &format!("{id}: age_myr"))
                    .map_err(|e| DataError::new(file.name, layer.source.clone(), e))?;
                check_opt_bounds(rule.lat_min_deg, rule.lat_max_deg, &format!("{id}: lat_deg"))
                    .map_err(|e| DataError::new(file.name, layer.source.clone(), e))?;
                if rule.lat_min_deg.is_some_and(|v| !(0.0..=90.0).contains(&v))
                    || rule.lat_max_deg.is_some_and(|v| !(0.0..=90.0).contains(&v))
                {
                    return Err(DataError::new(file.name, layer.source.clone(), format!("{id}: lat_deg outside 0..=90")));
                }
                check_opt_bounds(rule.temp_min_c, rule.temp_max_c, &format!("{id}: temp_c"))
                    .map_err(|e| DataError::new(file.name, layer.source.clone(), e))?;
                check_opt_bounds(rule.precip_min_m_yr, rule.precip_max_m_yr, &format!("{id}: precip_m_yr"))
                    .map_err(|e| DataError::new(file.name, layer.source.clone(), e))?;
                check_opt_bounds(rule.elev_min_m, rule.elev_max_m, &format!("{id}: elev_m"))
                    .map_err(|e| DataError::new(file.name, layer.source.clone(), e))?;
                rule.id = id.clone();
                rules_by_id.insert(id, rule);
            }
        }

        if !columns_by_id.contains_key("core:canyon") {
            return Err(DataError::new(
                file.name,
                sim_core::data::DataSource::Embedded,
                "missing required named column core:canyon",
            ));
        }

        let columns: Vec<NamedColumnRow> = columns_by_id.into_values().collect();
        let column_index = columns.iter().enumerate().map(|(i, c)| (c.id.clone(), i)).collect();
        let mut rules: Vec<StratumRuleRow> = rules_by_id.into_values().collect();
        rules.sort_by(|a, b| a.order.cmp(&b.order).then_with(|| a.id.cmp(&b.id)));
        let missing = |m: &str| DataError::new(file.name, layers[0].source.clone(), m);
        let sediment = sediment.ok_or_else(|| missing("no [sediment] table"))?;
        let beds = beds.ok_or_else(|| missing("no [beds] table"))?;
        let bedding = bedding.ok_or_else(|| missing("no [bedding] table"))?;
        Ok(Self { regions, sediment, beds, bedding, columns, column_index, rules })
    }

    pub fn column(&self, qualified: &str) -> Option<&NamedColumnRow> {
        self.column_index.get(qualified).map(|&i| &self.columns[i])
    }

    /// Resolve a named column's layers to `(MaterialId, thickness_m)` (top down).
    pub fn resolve_column(&self, qualified: &str, mats: &MaterialsTable) -> Option<Vec<(MaterialId, f64)>> {
        let col = self.column(qualified)?;
        let mut out = Vec::with_capacity(col.layers.len());
        for l in &col.layers {
            out.push((mats.id_of(&l.material)?, l.thickness_m));
        }
        Some(out)
    }

    pub fn validate_against(&self, materials: &MaterialsTable, issues: &mut Vec<ValidationIssue>) {
        let check_mat = |owner: &str, mat_id: &str, issues: &mut Vec<ValidationIssue>| match materials.get_by_name(mat_id) {
            None => issues.push(ValidationIssue::error("strata.toml", format!("{owner}: unknown material {mat_id}"))),
            Some(m) if m.class == MaterialClass::Surface => {
                issues.push(ValidationIssue::error(
                    "strata.toml",
                    format!("{owner}: material {mat_id} has class \"surface\", expected \"rock\" or \"sediment\""),
                ));
            }
            Some(_) => {}
        };
        for col in &self.columns {
            for l in &col.layers {
                check_mat(&col.id, &l.material, issues);
            }
        }
        for r in &self.rules {
            check_mat(&r.id, &r.material, issues);
        }
    }

    /// Evaluate `strata.toml` rules for one crust particle at world creation,
    /// keyed by plate + a geological province fixed in the plate's rest frame.
    pub fn generate_particle(&self, mats: &MaterialsTable, inp: &ParticleStrataInput) -> GeneratedColumn {
        let cell_rad = (self.regions.scale_km * 1000.0 / inp.radius_m.max(1.0)).clamp(0.01, 2.0);
        let prov = rest_province_hash(inp.world_seed, inp.plate, inp.rest, cell_rad);
        let noise = Noise::new(inp.world_seed ^ (inp.plate as u32).wrapping_mul(0x9e37_79b9) ^ 0x51a7_a001);
        let q = [inp.rest[0] / cell_rad, inp.rest[1] / cell_rad, inp.rest[2] / cell_rad];

        // Regional bedding strike and joint direction fixed in the plate's rest frame.
        let bedding_strike_rad = u01(mix64(prov ^ 0x1111_2222_3333_4444)) * TAU;
        // Joints often form near-orthogonal or at conjugate angles to bedding strike.
        let joint_offset = (0.25 + 0.5 * u01(mix64(prov ^ 0x5555_6666_7777_8888))) * TAU;
        let joint_strike_rad = (bedding_strike_rad + joint_offset).rem_euclid(TAU);

        let mut layers: Vec<RockLayer> = Vec::new();
        let mut dip_sum = 0.0f64;
        let mut dip_count = 0u32;

        for (rule_idx, r) in self.rules.iter().enumerate() {
            if let Some(c) = r.crust
                && !c.matches(inp.crust)
            {
                continue;
            }
            if let Some(s) = r.setting
                && !s.matches(inp.setting)
            {
                continue;
            }
            if r.age_min_myr.is_some_and(|lo| inp.age_myr < lo) || r.age_max_myr.is_some_and(|hi| inp.age_myr > hi) {
                continue;
            }
            if r.lat_min_deg.is_some_and(|lo| inp.abs_lat_deg < lo) || r.lat_max_deg.is_some_and(|hi| inp.abs_lat_deg > hi) {
                continue;
            }
            if r.temp_min_c.is_some_and(|lo| inp.temperature_c < lo) || r.temp_max_c.is_some_and(|hi| inp.temperature_c > hi) {
                continue;
            }
            if r.precip_min_m_yr.is_some_and(|lo| inp.precip_m_yr < lo) || r.precip_max_m_yr.is_some_and(|hi| inp.precip_m_yr > hi) {
                continue;
            }
            if r.elev_min_m.is_some_and(|lo| inp.elev_above_sea_m < lo) || r.elev_max_m.is_some_and(|hi| inp.elev_above_sea_m > hi) {
                continue;
            }

            let h = mix64(prov ^ (rule_idx as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15));
            if r.chance < 1.0 && u01(h) > r.chance {
                continue;
            }

            let Some(mat_id) = mats.id_of(&r.material) else { continue };
            // Province baseline thickness + gentle per-particle rest-frame variation.
            let t_base = u01(mix64(h ^ 0x01));
            let n_val = noise.sample([q[0] * 1.7 + rule_idx as f64 * 3.1, q[1] * 1.7, q[2] * 1.7]);
            let t_u = (t_base * 0.7 + (0.5 + 0.5 * n_val) * 0.3).clamp(0.0, 1.0);
            let thickness = r.thickness_m[0] + (r.thickness_m[1] - r.thickness_m[0]) * t_u;

            let a_u = u01(mix64(h ^ 0x02));
            let age_frac = r.age_frac[0] + (r.age_frac[1] - r.age_frac[0]) * a_u;
            let age = (inp.age_myr * age_frac).max(0.0);

            let b = &self.beds;
            let h_sea = inp.elev_above_sea_m;
            let cold = if inp.temperature_c < 0.0 { 1.0 } else { 0.0 };
            let beds = sim_space::columns::Beds {
                rhythm: b.rhythm(h_sea, 0.0, cold) as f32,
                ox: b.ox(b.strata_o2_bar, h_sea, inp.precip_m_yr, 0.0) as f32,
                ash: 0.0,
                pause: b.pause(thickness / (inp.age_myr * (r.age_frac[1] - r.age_frac[0])).max(1.0), h_sea) as f32,
            }
            .pack();
            layers.push(RockLayer { material: mat_id.0, beds, thickness: thickness as f32, age: age as f32 });

            if let Some(dip) = r.dip_deg {
                let d_u = (u01(mix64(h ^ 0x03)) * 0.65 + (0.5 + 0.5 * n_val) * 0.35).clamp(0.0, 1.0);
                dip_sum += dip[0] + (dip[1] - dip[0]) * d_u;
                dip_count += 1;
            }
        }

        // Cap total cover thickness so the implicit basement stays dominant.
        let max_cover = (inp.thickness_m * self.regions.max_cover_frac).max(0.0);
        let total: f64 = layers.iter().map(|l| l.thickness as f64).sum();
        if total > max_cover && max_cover > 0.0 {
            let scale = (max_cover / total) as f32;
            for l in &mut layers {
                l.thickness *= scale;
            }
        }

        let dip_deg = if dip_count > 0 {
            dip_sum / dip_count as f64
        } else {
            match inp.setting {
                Setting::Orogen => 45.0,
                Setting::Transform => 55.0,
                Setting::FoldThrust => 30.0,
                Setting::Rift => 12.0,
                _ => 2.0,
            }
        };
        let bedding_dip_rad = dip_deg.to_radians().clamp(0.0, std::f64::consts::FRAC_PI_2);

        GeneratedColumn { layers, bedding_dip_rad, bedding_strike_rad, joint_strike_rad }
    }
}

fn mix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

fn u01(h: u64) -> f64 {
    ((h >> 11) as f64) * (1.0 / ((1u64 << 53) as f64))
}

/// Deterministic Voronoi province hash fixed in the plate's rest frame.
fn rest_province_hash(seed: u32, plate: u16, rest: [f64; 3], cell_rad: f64) -> u64 {
    let p = [rest[0] / cell_rad, rest[1] / cell_rad, rest[2] / cell_rad];
    let base = [p[0].floor() as i64, p[1].floor() as i64, p[2].floor() as i64];
    let plate_seed = mix64((seed as u64) ^ ((plate as u64) << 32) ^ 0x7374_7261_7461_0001);
    let mut best_d2 = f64::INFINITY;
    let mut best_h = plate_seed;
    for dx in -1..=1 {
        for dy in -1..=1 {
            for dz in -1..=1 {
                let c = [base[0] + dx, base[1] + dy, base[2] + dz];
                let ch = mix64(
                    plate_seed
                        ^ (c[0] as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15)
                        ^ (c[1] as u64).wrapping_mul(0xbf58_476d_1ce4_e5b9)
                        ^ (c[2] as u64).wrapping_mul(0x94d0_49bb_1331_11eb),
                );
                let sx = c[0] as f64 + 0.15 + 0.7 * u01(mix64(ch ^ 1));
                let sy = c[1] as f64 + 0.15 + 0.7 * u01(mix64(ch ^ 2));
                let sz = c[2] as f64 + 0.15 + 0.7 * u01(mix64(ch ^ 3));
                let d2 = (p[0] - sx) * (p[0] - sx) + (p[1] - sy) * (p[1] - sy) + (p[2] - sz) * (p[2] - sz);
                if d2 < best_d2 {
                    best_d2 = d2;
                    best_h = ch;
                }
            }
        }
    }
    // Touch DetMath so import is used and math stays consistent if extended.
    let _ = (0.0f64).sin_d();
    best_h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shipped_strata_loads_and_validates() {
        let mats = MaterialsTable::load().unwrap();
        let strata = StrataTable::load().unwrap();
        let mut issues = Vec::new();
        strata.validate_against(&mats, &mut issues);
        assert!(issues.is_empty(), "strata validation issues: {issues:?}");
        let canyon = strata.resolve_column("core:canyon", &mats).expect("core:canyon");
        assert_eq!(canyon.len(), 8);
        assert_eq!(canyon[0].0.name(), "core:cap_limestone");
        assert_eq!(canyon[0].1, 110.0);
        assert_eq!(canyon[7].0.name(), "core:basal_sandstone");
        assert_eq!(canyon[7].1, 60.0);
    }

    #[test]
    fn generator_is_deterministic_and_respects_basement_cap() {
        let mats = MaterialsTable::load().unwrap();
        let strata = StrataTable::load().unwrap();
        let inp = ParticleStrataInput {
            world_seed: 42,
            radius_m: 6_371_000.0,
            plate: 3,
            rest: [0.6, 0.0, 0.8],
            crust: CrustType::Continental,
            setting: Setting::Platform,
            thickness_m: 35_000.0,
            age_myr: 800.0,
            abs_lat_deg: 25.0,
            temperature_c: 20.0,
            precip_m_yr: 0.35,
            elev_above_sea_m: 400.0,
        };
        let a = strata.generate_particle(&mats, &inp);
        let b = strata.generate_particle(&mats, &inp);
        assert_eq!(a.layers, b.layers);
        assert!(!a.layers.is_empty());
        let cover: f64 = a.layers.iter().map(|l| l.thickness as f64).sum();
        assert!(cover <= inp.thickness_m * strata.regions.max_cover_frac + 1e-3);
        assert!((0.0..=std::f64::consts::FRAC_PI_2).contains(&a.bedding_dip_rad));
        assert!((0.0..TAU).contains(&a.bedding_strike_rad));
        assert!((0.0..TAU).contains(&a.joint_strike_rad));
    }
}
