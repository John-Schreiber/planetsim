//! Coasts as a biome: every shoreline cell gets a coast type from the
//! physics, recomputed with the climate.
//!
//! Inputs per shore cell:
//! - **wave energy:** onshore wind² × open-water fetch;
//! - **sediment supply:** river discharge reaching the shore × the relief it
//!   drains;
//! - **slope:** the rise from the shore to the highest neighbouring land;
//! - **shelf width:** distance from the shore to the shelf-edge depth;
//! - **tide:** a knob, amplified by wide shelves;
//! - **climate:** temperature, ice, rain; and vegetation and reef-building
//!   life where present.
//!
//! Each coast type gets a smooth score (0–1), so cells can be mixed and types
//! shift gradually as climate and sea level change; the dominant type is
//! recorded too. All thresholds are knobs (`CoastParams`).
//!
//! The factors (each 0–1, [`FACTORS`]) are Rust; how they combine into each
//! type's score is data: `data/coasts.toml`, read by [`table`]. Each row is a
//! product of terms over factors, in [`CoastType`] order.

use rayon::prelude::*;

use crate::geom::{dot, normalize, sub, tangent_frame};
use sim_space::Space;

/// Coast types, in score order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum CoastType {
    /// Not on the shore.
    None = 0,
    Beach,
    Dunes,
    Barrier,
    Cliff,
    Delta,
    TidalFlat,
    Marsh,
    Mangrove,
    Reef,
    Ice,
}

pub const COAST_TYPES: usize = 10;
pub const TYPES: [CoastType; COAST_TYPES] = [
    CoastType::Beach,
    CoastType::Dunes,
    CoastType::Barrier,
    CoastType::Cliff,
    CoastType::Delta,
    CoastType::TidalFlat,
    CoastType::Marsh,
    CoastType::Mangrove,
    CoastType::Reef,
    CoastType::Ice,
];

impl CoastType {
    /// Index into [`Coast::scores`] (`None` for [`CoastType::None`]).
    #[inline]
    pub const fn score_index(self) -> Option<usize> {
        match self {
            CoastType::None => None,
            _ => Some(self as usize - 1),
        }
    }

    /// The legend label, from `coasts.toml` ("none" off the shore).
    pub fn name(self) -> &'static str {
        match self.score_index() {
            None => "none",
            Some(i) => table().types[i].label.as_str(),
        }
    }

    /// The id in `coasts.toml` (and palette.toml's `[[coast]]` rows).
    pub fn id(self) -> &'static str {
        match self.score_index() {
            None => "none",
            Some(i) => table().types[i].id.as_str(),
        }
    }
}

// ------------------------------------------------------------ coasts.toml

/// The factor vocabulary: what a `coasts.toml` term may name. Computed per
/// shore cell in [`classify`], in this order. A new factor needs Rust.
pub const FACTORS: [&str; 21] = [
    "sand",
    "wave",
    "wide",
    "big_tide",
    "sheltered",
    "mud",
    "gentle",
    "green",
    "steep",
    "sediment",
    "big_sediment",
    "dry",
    "warm_mangrove",
    "warm_reef",
    "reef_life",
    "ice",
    "beach_base",
    "onshore_wind",
    "cliff_wave",
    "delta_supply",
    "ice_slope",
];

/// One factor of a score: the factor, `1 − k·f`, or `max(f, m)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Term {
    Factor(u8),
    OneMinus(u8, f64),
    Floor(u8, f64),
}

impl Term {
    #[inline]
    fn eval(self, f: &[f64; FACTORS.len()]) -> f64 {
        match self {
            Term::Factor(i) => f[i as usize],
            Term::OneMinus(i, k) => 1.0 - k * f[i as usize],
            Term::Floor(i, m) => f[i as usize].max(m),
        }
    }
}

/// A coast type from `coasts.toml`.
#[derive(Clone, Debug)]
pub struct CoastRow {
    pub id: String,
    pub label: String,
    pub score: Vec<Term>,
    /// The factor by which this type takes over the others.
    pub takes_over: Option<u8>,
    pub fallback: bool,
    /// Band 0 surface material id (`materials.toml`), not read yet.
    pub material: Option<String>,
}

/// The loaded `coasts.toml`.
#[derive(Clone, Debug)]
pub struct CoastTable {
    pub types: Vec<CoastRow>,
    /// Below this top score the fallback type is used.
    pub min_score: f32,
    /// Index of the fallback row.
    pub fallback: usize,
    /// Index of the row that takes over, if any.
    pub takes_over: Option<usize>,
}

mod raw {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct File {
        pub format: u32,
        pub settings: Settings,
        pub coast: Vec<Row>,
    }

    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct Settings {
        pub min_score: f64,
    }

    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct Row {
        pub id: String,
        pub label: String,
        pub score: Vec<Term>,
        #[serde(default)]
        pub takes_over: Option<String>,
        #[serde(default)]
        pub fallback: bool,
        #[serde(default)]
        pub material: Option<String>,
        // The shared row columns (data-schemas §1.5), accepted and not yet
        // read: coast types are core-only until mods can add them.
        #[serde(default)]
        #[allow(dead_code)]
        pub visibility: Option<String>,
        #[serde(default)]
        #[allow(dead_code)]
        pub writable: Option<bool>,
        #[serde(default)]
        #[allow(dead_code)]
        pub grant: Option<Vec<String>>,
    }

    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct Term {
        pub f: String,
        #[serde(default)]
        pub one_minus: Option<f64>,
        #[serde(default)]
        pub floor: Option<f64>,
    }
}

/// The core `coasts.toml`.
pub fn coasts_file() -> sim_core::data::DataFile {
    sim_core::data_file!("coasts.toml")
}

fn factor_index(name: &str) -> Result<u8, String> {
    FACTORS
        .iter()
        .position(|f| *f == name)
        .map(|i| i as u8)
        .ok_or_else(|| format!("needs Rust: unknown coast factor {name:?} (factors: {})", FACTORS.join(", ")))
}

impl CoastTable {
    /// Parse and check a `coasts.toml` text: known format and factors, one
    /// fallback, at most one takeover, rows in [`CoastType`] order (a new or
    /// reordered type needs Rust until coast.rs reads types from the table).
    pub fn parse(text: &str) -> Result<CoastTable, String> {
        let f: raw::File = toml::from_str(text).map_err(|e| e.to_string())?;
        if f.format != 1 {
            return Err(format!("unknown format {}", f.format));
        }
        if !(0.0..=1.0).contains(&f.settings.min_score) {
            return Err(format!("min_score {} is outside [0, 1]", f.settings.min_score));
        }
        let mut types = Vec::with_capacity(f.coast.len());
        for r in f.coast {
            let id = sim_core::data::Id::define(&r.id, sim_core::data::CORE)?;
            if id.ns != sim_core::data::CORE {
                return Err(format!("coast {}: only core coast types exist yet", r.id));
            }
            if r.score.is_empty() {
                return Err(format!("coast {}: empty score", r.id));
            }
            let score = r
                .score
                .iter()
                .map(|t| {
                    let i = factor_index(&t.f)?;
                    match (t.one_minus, t.floor) {
                        (None, None) => Ok(Term::Factor(i)),
                        (Some(k), None) if k.is_finite() => Ok(Term::OneMinus(i, k)),
                        (None, Some(m)) if m.is_finite() => Ok(Term::Floor(i, m)),
                        _ => Err(format!("coast {}: term {:?} takes one of one_minus or floor, finite", r.id, t.f)),
                    }
                })
                .collect::<Result<Vec<_>, String>>()?;
            let takes_over = r.takes_over.as_deref().map(factor_index).transpose()?;
            types.push(CoastRow { id: id.name, label: r.label, score, takes_over, fallback: r.fallback, material: r.material });
        }
        let ids: Vec<&str> = types.iter().map(|t| t.id.as_str()).collect();
        let want: Vec<&str> = RUST_IDS.to_vec();
        if ids != want {
            return Err(format!("needs Rust: coast types {ids:?} must be {want:?} (coast::CoastType order)"));
        }
        let fallbacks: Vec<usize> = (0..types.len()).filter(|&i| types[i].fallback).collect();
        let [fallback] = fallbacks[..] else {
            return Err(format!("exactly one coast type needs fallback = true, found {}", fallbacks.len()));
        };
        let takers: Vec<usize> = (0..types.len()).filter(|&i| types[i].takes_over.is_some()).collect();
        if takers.len() > 1 {
            return Err("at most one coast type may take over".into());
        }
        Ok(CoastTable { types, min_score: f.settings.min_score as f32, fallback, takes_over: takers.first().copied() })
    }

    /// Load the core `coasts.toml` (embedded, or the dev override).
    pub fn load() -> Result<CoastTable, sim_core::data::DataError> {
        CoastTable::load_in(sim_core::data::roots())
    }

    /// [`load`](Self::load) under explicit roots (the headless checker's).
    pub fn load_in(roots: &sim_core::data::Roots) -> Result<CoastTable, sim_core::data::DataError> {
        let file = coasts_file();
        let layer = sim_core::data::core_layer_in(roots, &file)?;
        CoastTable::parse(&layer.text).map_err(|m| sim_core::data::DataError::new(file.name, layer.source.clone(), m))
    }

    /// Scores and dominant kind from one cell's factors: each row's product
    /// left to right, the takeover applied, clamped to 0–1, the best type
    /// (the last of equals), or the fallback below `min_score`.
    pub fn finish(&self, f: &[f64; FACTORS.len()]) -> (u8, [f32; COAST_TYPES]) {
        let mut s = [0.0f64; COAST_TYPES];
        for (k, row) in self.types.iter().enumerate() {
            let mut x = row.score[0].eval(f);
            for t in &row.score[1..] {
                x *= t.eval(f);
            }
            s[k] = x;
        }
        let mut scores = [0.0f32; COAST_TYPES];
        match self.takes_over {
            Some(t) => {
                let by = f[self.types[t].takes_over.expect("taker has a factor") as usize];
                scores = s.map(|x| (x * (1.0 - by)).clamp(0.0, 1.0) as f32);
                scores[t] = s[t].max(by).clamp(0.0, 1.0) as f32;
            }
            None => {
                for k in 0..COAST_TYPES {
                    scores[k] = s[k].clamp(0.0, 1.0) as f32;
                }
            }
        }
        let (best, &top) = scores.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).expect("coast types");
        let kind = if top > self.min_score { best as u8 + 1 } else { self.fallback as u8 + 1 };
        (kind, scores)
    }

    /// Dominant coast kind from a cell's current score vector (argmax above
    /// `min_score`, else the fallback; 0 when off-shore).
    #[inline]
    pub fn kind_from_scores(&self, scores: &[f32; COAST_TYPES], on_shore: bool) -> u8 {
        if !on_shore {
            return 0;
        }
        let (best, &top) = scores.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).expect("coast types");
        if top > self.min_score { best as u8 + 1 } else { self.fallback as u8 + 1 }
    }
}

/// The ids `CoastType` stands for, in its order (`coasts.toml` must match).
const RUST_IDS: [&str; COAST_TYPES] =
    ["beach", "dunes", "barrier", "cliff", "delta", "tidal_flat", "marsh", "mangrove", "reef", "ice"];

/// The coast table, loaded once. Panics if the data don't load: the
/// embedded copy is checked by tests, so this only fires on a bad override.
pub fn table() -> &'static CoastTable {
    static T: std::sync::OnceLock<CoastTable> = std::sync::OnceLock::new();
    T.get_or_init(|| CoastTable::load().unwrap_or_else(|e| panic!("coasts.toml: {e}")))
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct CoastParams {
    /// Wind speed (m/s) whose onshore waves count as "high energy".
    pub wave_wind_m_s: f64,
    /// Rings of neighbours searched for open water upwind (fetch).
    pub fetch_rings: u32,
    /// River discharge reaching the shore that counts as a big sediment
    /// supply, m³/yr (scaled by the relief drained).
    pub sediment_discharge_m3_yr: f64,
    /// Relief (m) at which drained land counts as fully erodible.
    pub sediment_relief_m: f64,
    /// Shore slope (rise over one cell spacing) that counts as steep, m/m.
    pub cliff_slope: f64,
    /// Depth of the shelf edge, m.
    pub shelf_depth_m: f64,
    /// Shelf width that counts as wide, km.
    pub wide_shelf_km: f64,
    /// Mean tidal range on a narrow shelf, m (the Moon sets this).
    pub tide_m: f64,
    /// Tidal range that counts as big, m.
    pub big_tide_m: f64,
    /// Rain below which dunes form behind beaches, m/yr.
    pub dune_dry_m_yr: f64,
    /// Mangroves need water at least this warm, °C.
    pub mangrove_min_c: f64,
    /// Reefs need water at least this warm, °C.
    pub reef_min_c: f64,
    /// Ice coasts below this air temperature, °C.
    pub ice_c: f64,
}

impl Default for CoastParams {
    fn default() -> Self {
        CoastParams {
            wave_wind_m_s: 6.0,
            fetch_rings: 3,
            sediment_discharge_m3_yr: 5e10,
            sediment_relief_m: 1500.0,
            cliff_slope: 0.01,
            shelf_depth_m: 200.0,
            wide_shelf_km: 100.0,
            tide_m: 1.0,
            big_tide_m: 4.0,
            dune_dry_m_yr: 0.5,
            mangrove_min_c: 20.0,
            reef_min_c: 20.0,
            ice_c: -5.0,
        }
    }
}

/// Coast classification per cell.
#[derive(Clone, Debug, Default)]
pub struct Coast {
    /// Dominant type per cell (`CoastType as u8`; 0 off the shore).
    pub kind: Vec<u8>,
    /// Score per type (order of `TYPES`), 0–1; zero off the shore.
    pub scores: Vec<[f32; COAST_TYPES]>,
    /// Per-tick score tendency for staggered coast updates (0d plan §3.4).
    pub score_rates: Vec<[f32; COAST_TYPES]>,
    /// Remaining ticks to apply `score_rates` per cell.
    pub score_ticks_left: Vec<u8>,
    /// Whether the cell was on the shoreline when last classified.
    pub is_shore: Vec<bool>,
    /// Cached level-7 shelf-width BFS hops (refreshed on chunk 0 of each cycle).
    shelf_to_edge: Vec<u32>,
    shelf_max_hops: u32,
    /// The inputs, for display and for life: wave energy (0–1), sediment
    /// supply (0–1), shelf width (km), tidal range (m).
    pub wave: Vec<f32>,
    pub sediment: Vec<f32>,
    pub shelf_km: Vec<f32>,
    pub tide_m: Vec<f32>,
}

impl Coast {
    /// Score (0–1) of `kind` at `cell` (0 off-shore or out of bounds).
    #[inline]
    pub fn score(&self, cell: usize, kind: CoastType) -> f32 {
        let Some(idx) = kind.score_index() else { return 0.0 };
        self.scores.get(cell).map_or(0.0, |s| s[idx])
    }

    /// Shader coast weights for `cell`: `[sand, rock, mud, ice]` (0–1).
    /// Sand = beach/dunes/barrier, rock = cliffs, mud = delta/tidal flats/marsh/mangroves, ice = ice.
    #[inline]
    pub fn layer_weights(&self, cell: usize) -> [f32; 4] {
        let s = |k: CoastType| self.score(cell, k);
        [
            s(CoastType::Beach).max(s(CoastType::Dunes)).max(s(CoastType::Barrier)),
            s(CoastType::Cliff),
            s(CoastType::Delta).max(s(CoastType::TidalFlat)).max(s(CoastType::Marsh)).max(s(CoastType::Mangrove)),
            s(CoastType::Ice),
        ]
    }

    /// Barrier beach / spit suitability score (0–1) combining shore status,
    /// `CoastType::Barrier` score, and sand share. Ready for drawn barrier
    /// strips, spits, and lagoons sharing wetland marshes.
    #[inline]
    pub fn barrier_spit_score(&self, cell: usize) -> f64 {
        let on_shore = self.is_shore.get(cell).copied().unwrap_or(false)
            || self.kind.get(cell).copied().unwrap_or(0) != 0;
        if !on_shore {
            return 0.0;
        }
        let barrier = self.score(cell, CoastType::Barrier) as f64;
        let sand = self.layer_weights(cell)[0] as f64;
        (barrier * sand).clamp(0.0, 1.0)
    }

    /// Advance coast score tendencies by one tick and derive `kind` as their
    /// argmax (0d plan §3.4).
    pub fn apply_tendencies(&mut self) {
        let n = self.scores.len();
        if self.score_ticks_left.len() != n || self.score_rates.len() != n {
            return;
        }
        let tbl = table();
        let is_shore = &self.is_shore;
        let rates = &self.score_rates;
        (self.kind.par_iter_mut(), self.scores.par_iter_mut(), self.score_ticks_left.par_iter_mut())
            .into_par_iter()
            .enumerate()
            .for_each(|(i, (kind, scores, left))| {
                if *left == 0 {
                    return;
                }
                let r = &rates[i];
                for k in 0..COAST_TYPES {
                    scores[k] = (scores[k] + r[k]).clamp(0.0, 1.0);
                }
                *left -= 1;
                let shore = is_shore.get(i).copied().unwrap_or(false);
                if *left == 0 && !shore {
                    *scores = [0.0; COAST_TYPES];
                    *kind = 0;
                } else {
                    *kind = tbl.kind_from_scores(scores, shore || scores.iter().any(|&x| x > 1e-4));
                }
            });
    }

    /// Follow a refine/coarsen remap so coast types and tendencies stay valid
    /// until the next scheduled coast chunk.
    pub fn remap(&mut self, r: &sim_space::Remap) {
        if self.kind.is_empty() {
            return;
        }
        use sim_space::Origin;
        let n = r.origin.len();
        let has_tend = self.score_rates.len() == self.kind.len() && self.score_ticks_left.len() == self.kind.len();
        let has_shore = self.is_shore.len() == self.kind.len();
        let mut kind = vec![0u8; n];
        let mut scores = vec![[0.0f32; COAST_TYPES]; n];
        let mut score_rates = vec![[0.0f32; COAST_TYPES]; n];
        let mut score_ticks_left = vec![0u8; n];
        let mut is_shore = vec![false; n];
        let mut wave = vec![0.0f32; n];
        let mut sediment = vec![0.0f32; n];
        let mut shelf_km = vec![0.0f32; n];
        let mut tide_m = vec![0.0f32; n];
        let origin = &r.origin;
        let old = &*self;
        (
            (kind.par_iter_mut(), scores.par_iter_mut(), score_rates.par_iter_mut(), score_ticks_left.par_iter_mut(), is_shore.par_iter_mut())
                .into_par_iter(),
            (wave.par_iter_mut(), sediment.par_iter_mut(), shelf_km.par_iter_mut(), tide_m.par_iter_mut()).into_par_iter(),
        )
            .into_par_iter()
            .enumerate()
            .for_each(|(i, ((kd, sc, sr, stl, ish), (wv, sd, sh, td)))| match origin[i] {
                Origin::Same { old: o } | Origin::Child { parent: o, .. } => {
                    let k = o as usize;
                    *kd = old.kind[k];
                    *sc = old.scores[k];
                    if has_tend {
                        *sr = old.score_rates[k];
                        *stl = old.score_ticks_left[k];
                    }
                    *ish = if has_shore { old.is_shore[k] } else { old.kind[k] != 0 };
                    *wv = old.wave[k];
                    *sd = old.sediment[k];
                    *sh = old.shelf_km[k];
                    *td = old.tide_m[k];
                }
                Origin::Merged { first } => {
                    let f = first as usize;
                    let mut best = f;
                    for c in f..f + 4 {
                        if old.kind[c] != 0 {
                            best = c;
                            break;
                        }
                    }
                    *kd = old.kind[best];
                    for (k, slot) in sc.iter_mut().enumerate() {
                        *slot = 0.25 * (old.scores[f][k] + old.scores[f + 1][k] + old.scores[f + 2][k] + old.scores[f + 3][k]);
                    }
                    if has_tend {
                        for (k, slot) in sr.iter_mut().enumerate() {
                            *slot = 0.25
                                * (old.score_rates[f][k]
                                    + old.score_rates[f + 1][k]
                                    + old.score_rates[f + 2][k]
                                    + old.score_rates[f + 3][k]);
                        }
                        *stl = old.score_ticks_left[f..f + 4].iter().copied().max().unwrap_or(0);
                    }
                    *ish = if has_shore {
                        old.is_shore[f..f + 4].iter().any(|&b| b)
                    } else {
                        old.kind[best] != 0
                    };
                    *wv = 0.25 * (old.wave[f] + old.wave[f + 1] + old.wave[f + 2] + old.wave[f + 3]);
                    *sd = 0.25 * (old.sediment[f] + old.sediment[f + 1] + old.sediment[f + 2] + old.sediment[f + 3]);
                    *sh = 0.25 * (old.shelf_km[f] + old.shelf_km[f + 1] + old.shelf_km[f + 2] + old.shelf_km[f + 3]);
                    *td = 0.25 * (old.tide_m[f] + old.tide_m[f + 1] + old.tide_m[f + 2] + old.tide_m[f + 3]);
                }
            });
        self.kind = kind;
        self.scores = scores;
        self.score_rates = score_rates;
        self.score_ticks_left = score_ticks_left;
        self.is_shore = is_shore;
        self.wave = wave;
        self.sediment = sediment;
        self.shelf_km = shelf_km;
        self.tide_m = tide_m;
    }
}

/// Inputs from the rest of the simulation, on the terrain space.
pub struct CoastInputs<'a> {
    pub space: &'a Space,
    pub elevation: &'a [f64],
    pub sea: f64,
    pub radius_m: f64,
    /// Surface wind [east, north], m/s.
    pub wind: &'a [[f64; 2]],
    pub temperature_c: &'a [f64],
    pub precip_m_yr: &'a [f64],
    /// River discharge, m³/yr, and each cell's downstream receiver.
    pub discharge: &'a [f64],
    pub receiver: &'a [u32],
    /// Vegetation cover 0–1 (marsh and mangroves need life).
    pub vegetation: &'a [f64],
    /// Reef-building life 0–1, if any.
    pub reef_life: Option<&'a [f64]>,
}

fn smooth(e0: f64, e1: f64, x: f64) -> f64 {
    crate::noise::smoothstep(e0, e1, x)
}

/// Classify the shoreline. Fetch and shelf hops run on a fixed level 7 view
/// (0d plan §3.2) so refining the coast doesn't shrink fetch or shelf width;
/// coast types remain per leaf.
pub fn classify(p: &CoastParams, input: &CoastInputs) -> Coast {
    let mut coast = Coast::default();
    coast.step_chunk(p, input, 0..input.space.len(), 1, None);
    coast
}

/// Deterministic longshore sediment drift direction (unit `[east, north]`
/// vector tangent to the shore) and magnitude driven by wind `[east, north]`,
/// outward shore normal `[east, north]`, and wave energy. Returns
/// `([0.0, 0.0], 0.0)` when wave energy is zero, the normal is degenerate, or
/// the wind has no along-shore component.
pub fn longshore_drift(wind_en: [f64; 2], shore_normal_en: [f64; 2], wave_energy: f64) -> ([f64; 2], f64) {
    if wave_energy <= 0.0 {
        return ([0.0, 0.0], 0.0);
    }
    let n2 = shore_normal_en[0] * shore_normal_en[0] + shore_normal_en[1] * shore_normal_en[1];
    if n2 <= 1e-24 {
        return ([0.0, 0.0], 0.0);
    }
    let inv_n = 1.0 / n2.sqrt();
    let nx = shore_normal_en[0] * inv_n;
    let ny = shore_normal_en[1] * inv_n;
    // Unit tangent 90° CCW from the outward shore normal.
    let tx = -ny;
    let ty = nx;
    let along = wind_en[0] * tx + wind_en[1] * ty;
    if along.abs() <= 1e-12 {
        return ([0.0, 0.0], 0.0);
    }
    let dir = if along > 0.0 { [tx, ty] } else { [-tx, -ty] };
    (dir, wave_energy * along.abs())
}

impl Coast {
    /// Staggered coast classification for `chunk` (1/`cadence` of leaves).
    /// When `cadence <= 1` writes scores and dominant kind directly; when
    /// `cadence > 1` writes per-tick score tendencies applied by
    /// [`Coast::apply_tendencies`], which derives `kind` as the scores' argmax.
    pub fn step_chunk(
        &mut self,
        p: &CoastParams,
        input: &CoastInputs,
        chunk: std::ops::Range<usize>,
        cadence: u32,
        cached_view: Option<&sim_space::CoarseView>,
    ) {
        const FETCH_VIEW_LEVEL: u8 = 7;
        let space = input.space;
        let n = space.len();
        let sea = input.sea;
        let h = input.elevation;
        let is_sea = |i: usize| h[i] <= sea;

        if self.kind.len() != n {
            self.kind.resize(n, 0);
            self.scores.resize(n, [0.0; COAST_TYPES]);
            self.score_rates.resize(n, [0.0; COAST_TYPES]);
            self.score_ticks_left.resize(n, 0);
            self.is_shore.resize(n, false);
            self.wave.resize(n, 0.0);
            self.sediment.resize(n, 0.0);
            self.shelf_km.resize(n, 0.0);
            self.tide_m.resize(n, 0.0);
        }

        // Coarse view at level 7 for fetch and shelf width (identity on uniform
        // worlds at level <= 7; reuses cached `coast_view` when available).
        let owned_view = if cached_view.is_none() && space.finest_level() > FETCH_VIEW_LEVEL {
            Some(space.level_view(FETCH_VIEW_LEVEL))
        } else {
            None
        };
        let view: Option<&sim_space::CoarseView> = cached_view.or(owned_view.as_ref());
        let v_space: &Space = view.map_or(space, |v| v.space());
        let v_h_owned: Option<Vec<f64>> = view.map(|v| v.restrict_mean(space, h));
        let v_h: &[f64] = v_h_owned.as_deref().unwrap_or(h);
        let vn = v_space.len();
        let v_is_sea = |u: usize| v_h[u] <= sea;
        let v_spacing_km = crate::grid::mean_spacing(v_space) * input.radius_m / 1000.0;
        let node_of = |i: usize| view.map_or(i, |v| v.owner(i));

        // Shelf width BFS on the level-7 view: refresh when starting a cycle or
        // when the cached array size mismatches.
        let max_hops = ((p.wide_shelf_km * 3.0) / v_spacing_km).ceil() as u32 + 1;
        if chunk.start == 0 || self.shelf_to_edge.len() != vn {
            let shallow = |u: usize| v_is_sea(u) && sea - v_h[u] < p.shelf_depth_m;
            let mut to_edge = vec![u32::MAX; vn];
            let mut queue = std::collections::VecDeque::new();
            for (u, slot) in to_edge.iter_mut().enumerate() {
                if v_is_sea(u) && !shallow(u) {
                    *slot = 0;
                    if v_space.adjacent(u).any(&shallow) {
                        queue.push_back(u);
                    }
                }
            }
            while let Some(u) = queue.pop_front() {
                let d = to_edge[u];
                if d >= max_hops {
                    continue;
                }
                for w in v_space.adjacent(u) {
                    if shallow(w) && to_edge[w] == u32::MAX {
                        to_edge[w] = d + 1;
                        queue.push_back(w);
                    }
                }
            }
            self.shelf_to_edge = to_edge;
            self.shelf_max_hops = max_hops;
        }
        let to_edge = &self.shelf_to_edge;
        let max_hops = self.shelf_max_hops;

        let mouth_sed = |i: usize| -> f64 {
            let r = input.receiver[i] as usize;
            if is_sea(i) || r == i || !is_sea(r) {
                return 0.0;
            }
            let relief = smooth(0.0, p.sediment_relief_m, h[i] - sea + 200.0);
            input.discharge[i] * relief
        };

        let table = table();
        let classify_cell = |i: usize| {
            let nb: Vec<usize> = space.adjacent(i).collect();
            let mut onshore: f64 = 0.0;
            for &j in &nb {
                if is_sea(j) != is_sea(i) {
                    let (s, l) = if is_sea(i) { (i, j) } else { (j, i) };
                    let (e, nrt) = tangent_frame(space.sample_pos(s));
                    let w = input.wind[s];
                    let w3 = [0, 1, 2].map(|k| e[k] * w[0] + nrt[k] * w[1]);
                    let d = normalize(sub(space.sample_pos(l), space.sample_pos(s)));
                    onshore = onshore.max(dot(w3, d));
                }
            }
            let u0 = node_of(i);
            let fetch = {
                let near = v_space.rings(u0, p.fetch_rings);
                let water = near[1..].iter().filter(|&&(j, _)| v_is_sea(j)).count();
                water as f64 / (near.len() - 1).max(1) as f64
            };
            let wave = smooth(0.0, 1.0, (onshore.max(0.0) / p.wave_wind_m_s).powi(2) * fetch);

            let supply = mouth_sed(i) + nb.iter().map(|&j| mouth_sed(j)).sum::<f64>();
            let sediment = smooth(0.0, 1.0, supply / p.sediment_discharge_m3_yr);
            let big_sediment = smooth(1.0, 4.0, supply / p.sediment_discharge_m3_yr);

            let mut slope = if h[i] > sea {
                (h[i] - sea) / (space.area(i).sqrt() * input.radius_m).max(1.0)
            } else {
                0.0
            };
            for face in space.neighbours(i) {
                let rise = h[face.leaf as usize] - sea;
                if rise > 0.0 {
                    slope = slope.max(rise / (face.dist * input.radius_m).max(1.0));
                }
            }
            let steep = smooth(0.3, 1.0, slope / p.cliff_slope);

            let hops = if view.is_none() {
                std::iter::once(i)
                    .chain(nb.iter().copied())
                    .filter(|&c| is_sea(c))
                    .map(|c| to_edge[c].min(max_hops))
                    .max()
                    .unwrap_or(0)
            } else {
                std::iter::once(u0)
                    .chain(nb.iter().map(|&c| node_of(c)))
                    .chain(v_space.adjacent(u0))
                    .filter(|&u| v_is_sea(u))
                    .map(|u| to_edge[u].min(max_hops))
                    .max()
                    .unwrap_or(0)
            };
            let shelf_km = hops as f64 * v_spacing_km;
            let wide = smooth(0.3, 1.0, shelf_km / p.wide_shelf_km);
            let tide = p.tide_m * (1.0 + shelf_km / p.wide_shelf_km.max(1e-6));
            let big_tide = smooth(0.5, 1.0, tide / p.big_tide_m);

            let t = input.temperature_c[i];
            let dry = 1.0 - smooth(0.5, 1.5, input.precip_m_yr[i] / p.dune_dry_m_yr);
            let warm_mangrove = smooth(p.mangrove_min_c - 3.0, p.mangrove_min_c + 3.0, t);
            let warm_reef = smooth(p.reef_min_c - 3.0, p.reef_min_c + 3.0, t);
            let ice = 1.0 - smooth(p.ice_c - 4.0, p.ice_c + 2.0, t);
            let green = input.vegetation[i].max(nb.iter().map(|&j| input.vegetation[j]).fold(0.0, f64::max));
            let reef_life = input.reef_life.map_or(0.0, |r| r[i]);
            let sheltered = 1.0 - smooth(0.05, 0.4, wave);
            let mud = smooth(0.15, 0.6, sediment + 0.3 * big_tide);
            let gentle = 1.0 - steep;

            let sand = smooth(0.0, 0.4, sediment + 0.5 * wave + 0.1);
            let beach_base = sand * smooth(0.0, 0.4, wave + 0.1) * gentle;
            let factors = [
                sand,
                wave,
                wide,
                big_tide,
                sheltered,
                mud,
                gentle,
                green,
                steep,
                sediment,
                big_sediment,
                dry,
                warm_mangrove,
                warm_reef,
                reef_life,
                ice,
                beach_base,
                smooth(0.0, 0.5, onshore.max(0.0) / p.wave_wind_m_s),
                smooth(0.2, 0.6, wave),
                smooth(0.0, 0.6, big_sediment - 0.5 * wave + 0.3),
                smooth(0.0, 0.5, slope / p.cliff_slope + 0.3),
            ];
            let (kind, scores) = table.finish(&factors);
            (kind, scores, wave as f32, sediment as f32, shelf_km as f32, tide as f32)
        };

        let inv_cad = 1.0 / cadence.max(1) as f32;
        let cad_u8 = cadence.min(255) as u8;
        let start = chunk.start;
        (
            (
                self.kind[chunk.clone()].par_iter_mut(),
                self.scores[chunk.clone()].par_iter_mut(),
                self.score_rates[chunk.clone()].par_iter_mut(),
                self.score_ticks_left[chunk.clone()].par_iter_mut(),
                self.is_shore[chunk.clone()].par_iter_mut(),
            )
                .into_par_iter(),
            (
                self.wave[chunk.clone()].par_iter_mut(),
                self.sediment[chunk.clone()].par_iter_mut(),
                self.shelf_km[chunk.clone()].par_iter_mut(),
                self.tide_m[chunk.clone()].par_iter_mut(),
            )
                .into_par_iter(),
        )
            .into_par_iter()
            .enumerate()
            .for_each(|(off, ((kind, scores, rate, left, ish), (wave, sediment, shelf_km, tide_m)))| {
                let i = start + off;
                let on_shore = space.adjacent(i).any(|j| is_sea(j) != is_sea(i));
                *ish = on_shore;
                if on_shore {
                    let (tk, ts, wv, sd, sh, td) = classify_cell(i);
                    *wave = wv;
                    *sediment = sd;
                    *shelf_km = sh;
                    *tide_m = td;
                    if cadence <= 1 {
                        *kind = tk;
                        *scores = ts;
                        *rate = [0.0; COAST_TYPES];
                        *left = 0;
                    } else {
                        for k in 0..COAST_TYPES {
                            rate[k] = (ts[k] - scores[k]) * inv_cad;
                        }
                        *left = cad_u8;
                    }
                } else {
                    *wave = 0.0;
                    *sediment = 0.0;
                    *shelf_km = 0.0;
                    *tide_m = 0.0;
                    if cadence <= 1 {
                        *kind = 0;
                        *scores = [0.0; COAST_TYPES];
                        *rate = [0.0; COAST_TYPES];
                        *left = 0;
                    } else if *kind != 0 || scores.iter().any(|&x| x > 0.0) {
                        for k in 0..COAST_TYPES {
                            rate[k] = -scores[k] * inv_cad;
                        }
                        *left = cad_u8;
                    } else {
                        *rate = [0.0; COAST_TYPES];
                        *left = 0;
                    }
                }
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The score array and dominant-type rule coast.rs had in Rust until
    /// coasts.toml took them over (2026-12-12), verbatim but for the
    /// `smooth(..)` sub-terms, which are factors now.
    fn old_finish(f: &[f64; FACTORS.len()]) -> (u8, [f32; COAST_TYPES]) {
        let [
            _sand,
            wave,
            wide,
            big_tide,
            sheltered,
            mud,
            gentle,
            green,
            steep,
            sediment,
            big_sediment,
            dry,
            warm_mangrove,
            warm_reef,
            reef_life,
            ice,
            beach,
            onshore_wind,
            cliff_wave,
            delta_supply,
            ice_slope,
        ] = *f;
        let _ = wave;
        let s = [
            beach * (1.0 - 0.6 * wide),
            beach * dry * onshore_wind,
            beach * wide * (1.0 - big_tide),
            steep * cliff_wave * (1.0 - sediment),
            big_sediment * delta_supply,
            big_tide * sheltered * sediment.max(0.3) * gentle,
            sheltered * mud * gentle * green * (1.0 - warm_mangrove),
            sheltered * mud * gentle * green * warm_mangrove,
            warm_reef * (1.0 - sediment) * wide.max(0.3) * reef_life,
            ice * ice_slope,
        ];
        let mut scores = s.map(|x| (x * (1.0 - ice)).clamp(0.0, 1.0) as f32);
        let ice_idx = CoastType::Ice.score_index().expect("Ice has a score index");
        scores[ice_idx] = s[ice_idx].max(ice).clamp(0.0, 1.0) as f32;
        let (best, &top) = scores.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).expect("ten types");
        let kind = if top > 0.05 { TYPES[best] as u8 } else { CoastType::Beach as u8 };
        (kind, scores)
    }

    #[test]
    fn table_reproduces_the_old_scores_bit_for_bit() {
        let t = CoastTable::load().expect("coasts.toml loads");
        let mut rng = sim_core::rng::Rng::new(12);
        let edges = [0.0, 1.0, 0.3, 0.5, 1e-9, 0.999_999];
        for k in 0..200_000 {
            let f: [f64; FACTORS.len()] = std::array::from_fn(|_| {
                let r = rng.f64();
                // A share of exact edge values, where clamps and ties bite.
                if k % 3 == 0 && r < 0.4 { edges[(r * 15.0) as usize % edges.len()] } else { rng.f64() }
            });
            let (k1, s1) = t.finish(&f);
            let (k0, s0) = old_finish(&f);
            assert_eq!(k1, k0, "kind for {f:?}");
            assert_eq!(s1.map(f32::to_bits), s0.map(f32::to_bits), "scores for {f:?}");
        }
        // All zero: the fallback.
        assert_eq!(t.finish(&[0.0; FACTORS.len()]).0, CoastType::Beach as u8);
    }

    #[test]
    fn table_checks_its_rows() {
        let text = coasts_file().embedded;
        assert!(CoastTable::parse(text).is_ok());
        let bad_factor = text.replace("{ f = \"dry\" }", "{ f = \"damp\" }");
        assert!(CoastTable::parse(&bad_factor).unwrap_err().contains("needs Rust"));
        let no_fallback = text.replace("fallback = true", "");
        assert!(CoastTable::parse(&no_fallback).unwrap_err().contains("fallback"));
        let renamed = text.replace("id = \"reef\"", "id = \"atoll\"");
        assert!(CoastTable::parse(&renamed).unwrap_err().contains("needs Rust"));
        // Labels and ids come from the table.
        assert_eq!(CoastType::Barrier.name(), "barrier islands");
        assert_eq!(CoastType::TidalFlat.id(), "tidal_flat");
        assert_eq!(CoastType::None.name(), "none");
    }

    /// palette.toml's coast colours are keyed by the table's ids, one each.
    #[test]
    fn palette_has_one_colour_per_coast_id() {
        let mut pal: Vec<&str> = crate::palette::get().coast.iter().map(|c| c.0.as_str()).collect();
        let mut ids: Vec<&str> = table().types.iter().map(|t| t.id.as_str()).collect();
        pal.sort_unstable();
        ids.sort_unstable();
        assert_eq!(pal, ids);
    }

    /// A synthetic planet: a high, dry, windy continent in the east with
    /// cliffs; a low, wet, sheltered warm coast with a big river; a frozen
    /// polar coast. Each should come out as its own type.
    #[test]
    fn coasts_follow_the_physics() {
        let space = crate::grid::uniform(4, 0);
        let n = space.len();
        let lon_lat = |i: usize| crate::geom::to_lon_lat(space.sample_pos(i));
        // Land where longitude > 0, except a sea band; steep in the east.
        let h: Vec<f64> = (0..n)
            .map(|i| {
                let (lon, lat) = lon_lat(i);
                if lon.to_degrees() > 0.0 { 50.0 + if lon.to_degrees() > 90.0 { 2500.0 } else { 0.0 } } else if lat.to_degrees().abs() > 70.0 { 50.0 } else { -3000.0 }
            })
            .collect();
        let wind: Vec<[f64; 2]> = vec![[12.0, 0.0]; n];
        let temp: Vec<f64> = (0..n).map(|i| 28.0 - 50.0 * lon_lat(i).1.sin().abs()).collect();
        let precip = vec![2.0; n];
        let discharge = vec![1e11; n];
        let receiver: Vec<u32> = (0..n as u32).collect();
        let veg = vec![0.8; n];
        let input = CoastInputs {
            space: &space,
            elevation: &h,
            sea: 0.0,
            radius_m: 6.371e6,
            wind: &wind,
            temperature_c: &temp,
            precip_m_yr: &precip,
            discharge: &discharge,
            receiver: &receiver,
            vegetation: &veg,
            reef_life: None,
        };
        let c = classify(&CoastParams::default(), &input);
        let shore: Vec<usize> = (0..n).filter(|&i| c.kind[i] != 0).collect();
        assert!(!shore.is_empty());
        // Polar shores are ice coasts.
        let polar_ice = shore.iter().filter(|&&i| lon_lat(i).1.to_degrees().abs() > 75.0).all(|&i| c.kind[i] == CoastType::Ice as u8);
        assert!(polar_ice, "polar coasts should be ice");
        // Something besides ice and beach appears (cliffs on the steep side).
        let kinds: std::collections::HashSet<u8> = shore.iter().map(|&i| c.kind[i]).collect();
        assert!(kinds.len() >= 2, "only {kinds:?}");
    }

    #[test]
    fn longshore_drift_is_tangential_and_zero_when_onshore_or_calm() {
        let normal = [1.0, 0.0];
        // Dead onshore -> zero.
        let (d0, m0) = longshore_drift([-8.0, 0.0], normal, 0.7);
        assert_eq!(d0, [0.0, 0.0]);
        assert_eq!(m0, 0.0);
        // Zero wave energy -> zero.
        let (d1, m1) = longshore_drift([4.0, 6.0], normal, 0.0);
        assert_eq!(d1, [0.0, 0.0]);
        assert_eq!(m1, 0.0);
        // Oblique wind -> purely tangential, unit length, deterministic.
        let (d2, m2) = longshore_drift([3.0, 5.0], [0.6, 0.8], 0.5);
        let (d3, m3) = longshore_drift([3.0, 5.0], [0.6, 0.8], 0.5);
        assert_eq!(d2.map(f64::to_bits), d3.map(f64::to_bits));
        assert_eq!(m2.to_bits(), m3.to_bits());
        assert!(m2 > 0.0);
        let dot_n = d2[0] * 0.6 + d2[1] * 0.8;
        assert!(dot_n.abs() < 1e-12, "drift direction must be tangential, dot={dot_n}");
        let len = (d2[0] * d2[0] + d2[1] * d2[1]).sqrt();
        assert!((len - 1.0).abs() < 1e-12, "drift direction must be unit length, len={len}");
    }

    #[test]
    fn barrier_spit_score_prefers_sandy_low_tide_shores() {
        let mut c = Coast {
            kind: vec![CoastType::Barrier as u8, CoastType::Cliff as u8, 0],
            scores: vec![[0.0; COAST_TYPES]; 3],
            is_shore: vec![true, true, false],
            ..Default::default()
        };
        let bi = CoastType::Barrier.score_index().unwrap();
        let ci = CoastType::Cliff.score_index().unwrap();
        let be = CoastType::Beach.score_index().unwrap();
        c.scores[0][bi] = 0.85;
        c.scores[0][be] = 0.6;
        c.scores[1][ci] = 0.9;
        let sandy = c.barrier_spit_score(0);
        let rocky = c.barrier_spit_score(1);
        let offshore = c.barrier_spit_score(2);
        assert!(sandy > 0.5, "expected high barrier spit score on sandy shore, got {sandy}");
        assert_eq!(rocky, 0.0, "expected 0 on cliff shore");
        assert_eq!(offshore, 0.0, "expected 0 offshore");
    }
}
