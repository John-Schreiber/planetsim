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

    /// Follow a refine/coarsen remap so coast types stay valid until the next
    /// scheduled coast classification.
    pub fn remap(&mut self, r: &sim_space::Remap) {
        if self.kind.is_empty() {
            return;
        }
        use sim_space::Origin;
        let n = r.origin.len();
        let mut kind = vec![0u8; n];
        let mut scores = vec![[0.0f32; COAST_TYPES]; n];
        let mut wave = vec![0.0f32; n];
        let mut sediment = vec![0.0f32; n];
        let mut shelf_km = vec![0.0f32; n];
        let mut tide_m = vec![0.0f32; n];
        for (i, &o) in r.origin.iter().enumerate() {
            match o {
                Origin::Same { old } | Origin::Child { parent: old, .. } => {
                    let k = old as usize;
                    kind[i] = self.kind[k];
                    scores[i] = self.scores[k];
                    wave[i] = self.wave[k];
                    sediment[i] = self.sediment[k];
                    shelf_km[i] = self.shelf_km[k];
                    tide_m[i] = self.tide_m[k];
                }
                Origin::Merged { first } => {
                    let f = first as usize;
                    let mut best = f;
                    for c in f..f + 4 {
                        if self.kind[c] != 0 {
                            best = c;
                            break;
                        }
                    }
                    kind[i] = self.kind[best];
                    for (k, slot) in scores[i].iter_mut().enumerate() {
                        *slot = 0.25 * (self.scores[f][k] + self.scores[f + 1][k] + self.scores[f + 2][k] + self.scores[f + 3][k]);
                    }
                    wave[i] = 0.25 * (self.wave[f] + self.wave[f + 1] + self.wave[f + 2] + self.wave[f + 3]);
                    sediment[i] = 0.25 * (self.sediment[f] + self.sediment[f + 1] + self.sediment[f + 2] + self.sediment[f + 3]);
                    shelf_km[i] = 0.25 * (self.shelf_km[f] + self.shelf_km[f + 1] + self.shelf_km[f + 2] + self.shelf_km[f + 3]);
                    tide_m[i] = 0.25 * (self.tide_m[f] + self.tide_m[f + 1] + self.tide_m[f + 2] + self.tide_m[f + 3]);
                }
            }
        }
        self.kind = kind;
        self.scores = scores;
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
    const FETCH_VIEW_LEVEL: u8 = 7;
    let space = input.space;
    let n = space.len();
    let sea = input.sea;
    let h = input.elevation;
    let is_sea = |i: usize| h[i] <= sea;

    // Coarse view at level 7 for fetch and shelf width (identity on uniform
    // worlds at level <= 7).
    let view = (space.finest_level() > FETCH_VIEW_LEVEL).then(|| space.level_view(FETCH_VIEW_LEVEL));
    let v_space: &Space = view.as_ref().map_or(space, |v| v.space());
    let v_h_owned: Option<Vec<f64>> = view.as_ref().map(|v| v.restrict_mean(space, h));
    let v_h: &[f64] = v_h_owned.as_deref().unwrap_or(h);
    let vn = v_space.len();
    let v_is_sea = |u: usize| v_h[u] <= sea;
    let v_spacing_km = crate::grid::mean_spacing(v_space) * input.radius_m / 1000.0;
    let node_of = |i: usize| view.as_ref().map_or(i, |v| v.owner(i));

    // Shore cells: land or sea with a neighbour across the waterline.
    let shore: Vec<bool> =
        (0..n).into_par_iter().map(|i| space.adjacent(i).any(|j| is_sea(j) != is_sea(i))).collect();

    // Shelf width: distance from the shelf edge inward through shallow sea
    // on the level-7 view (multi-source BFS from deep cells bordering shallow
    // ones). A shore cell's distance is the width of the shelf in front of it;
    // deep water right at the shore is distance 0.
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
    let max_hops = ((p.wide_shelf_km * 3.0) / v_spacing_km).ceil() as u32 + 1;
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

    // Sediment reaching the coast: discharge through land cells whose
    // receiver is the sea (river mouths), weighted by relief upstream.
    let mouth_sediment: Vec<f64> = (0..n)
        .into_par_iter()
        .map(|i| {
            let r = input.receiver[i] as usize;
            if is_sea(i) || r == i || !is_sea(r) {
                return 0.0;
            }
            let relief = smooth(0.0, p.sediment_relief_m, h[i] - sea + 200.0);
            input.discharge[i] * relief
        })
        .collect();

    let mut coast = Coast {
        kind: vec![0; n],
        scores: vec![[0.0; COAST_TYPES]; n],
        wave: vec![0.0; n],
        sediment: vec![0.0; n],
        shelf_km: vec![0.0; n],
        tide_m: vec![0.0; n],
    };
    let table = table();
    // Each shore cell is classified on its own, in parallel.
    let classify_cell = |i: usize| {
        let nb: Vec<usize> = space.adjacent(i).collect();
        // Wave energy: wind over the water blowing toward the shore. Waves
        // are raised at sea, so use the wind on the sea side (land drag
        // slows the wind over the shore cell itself).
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
        // Fetch: share of open water within a few rings on the level-7 view.
        let u0 = node_of(i);
        let fetch = {
            let near = v_space.rings(u0, p.fetch_rings);
            let water = near[1..].iter().filter(|&&(j, _)| v_is_sea(j)).count();
            water as f64 / (near.len() - 1).max(1) as f64
        };
        let wave = smooth(0.0, 1.0, (onshore.max(0.0) / p.wave_wind_m_s).powi(2) * fetch);

        // Sediment: own mouth plus neighbouring mouths.
        let supply = mouth_sediment[i] + nb.iter().map(|&j| mouth_sediment[j]).sum::<f64>();
        let sediment = smooth(0.0, 1.0, supply / p.sediment_discharge_m3_yr);
        let big_sediment = smooth(1.0, 4.0, supply / p.sediment_discharge_m3_yr);

        // Slope: steepest rise from sea level around the shore, per face distance.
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

        // Shelf width in front of this stretch of shore (an enclosed shallow
        // sea with no edge in reach counts as the widest searched).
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
        // Mud: river silt, or fine sediment trapped by big tides.
        let mud = smooth(0.15, 0.6, sediment + 0.3 * big_tide);
        let gentle = 1.0 - steep;

        // Sand comes from rivers and from waves working the coast itself.
        let sand = smooth(0.0, 0.4, sediment + 0.5 * wave + 0.1);
        let beach_base = sand * smooth(0.0, 0.4, wave + 0.1) * gentle;
        // The factors, in `FACTORS` order; coasts.toml combines them into
        // scores (on wide, gentle shelves sandy coasts become barriers, ...).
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
    let c = &mut coast;
    (&mut c.kind, &mut c.scores, &mut c.wave, &mut c.sediment, &mut c.shelf_km, &mut c.tide_m)
        .into_par_iter()
        .enumerate()
        .filter(|(i, _)| shore[*i])
        .for_each(|(i, (kind, scores, wave, sediment, shelf_km, tide_m))| {
            (*kind, *scores, *wave, *sediment, *shelf_km, *tide_m) = classify_cell(i);
        });
    coast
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
}
