//! Rocks for the focus patch: erosion properties per rock, and the rock at
//! any point of the patch's rock frame (which rises with the uplift).
//!
//! Until per-cell layer stacks exist (tier 1 in docs/rendering-and-lod.md),
//! the geology is one fixed 3D function: flat-lying strata over an angular
//! unconformity, a tilted older sequence, then schist cut by granite.

use std::f64::consts::PI;

use crate::dmath::DetMath;
use crate::noise::Noise;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Rock {
    CapLimestone,
    CrossSandstone,
    RedShale,
    Interbeds,
    MassiveLimestone,
    Mudstone,
    GreenShale,
    BasalSandstone,
    TiltedSandstone,
    TiltedBasalt,
    Schist,
    Granite,
    /// Basin fill: gravel, sand and mud shed from the ranges.
    Alluvium,
    /// Salt and gypsum beds (playas, rift basins).
    Evaporite,
}

/// What a rock is made of (`data/rocks.toml`): mineral fractions that sum
/// to about 1, plus iron, its oxidation, organic carbon and phosphorus.
#[derive(Clone, Copy, Debug, Default, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Composition {
    pub quartz: f64,
    pub feldspar: f64,
    pub clay: f64,
    pub carbonate: f64,
    pub mafic: f64,
    pub evaporite: f64,
    /// Iron, 0–1: how strongly the iron minerals tint the rock.
    pub fe: f64,
    /// Iron's oxidation, 0 (reduced: grey-green) … 1 (oxidised: red).
    pub ox: f64,
    /// Organic carbon, 0–1 (darkens: black shale, coal).
    pub corg: f64,
    /// Phosphorus, 0–1: what weathering gives soil to feed life.
    pub p: f64,
}

/// sRGB (0–255) to linear (0–1), and back.
pub fn to_linear(c: [f64; 3]) -> [f64; 3] {
    c.map(|v| {
        let v = (v / 255.0).clamp(0.0, 1.0);
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf_d(2.4) }
    })
}

pub fn to_srgb(c: [f64; 3]) -> [f64; 3] {
    c.map(|v| {
        let v = v.clamp(0.0, 1.0);
        255.0 * if v <= 0.003_130_8 { 12.92 * v } else { 1.055 * v.powf_d(1.0 / 2.4) - 0.055 }
    })
}

impl Composition {
    /// Colour of fresh rock (sRGB, 0–255), from its minerals: each mineral's
    /// own colour mixed by fraction (in linear light), then tinted by iron
    /// (red hematite when oxidised, yellow-brown goethite in between,
    /// grey-green when reduced) and darkened by organic carbon.
    pub fn colour(&self) -> [f64; 3] {
        // Mineral colours (sRGB): pale quartz, pink-buff feldspar, grey-buff
        // clay, pale carbonate, near-black mafic minerals, white salt.
        let minerals = [
            (self.quartz, [238.0, 232.0, 214.0]),
            (self.feldspar, [226.0, 190.0, 172.0]),
            (self.clay, [150.0, 142.0, 128.0]),
            (self.carbonate, [226.0, 220.0, 204.0]),
            (self.mafic, [44.0, 44.0, 46.0]),
            (self.evaporite, [246.0, 246.0, 242.0]),
        ];
        let total: f64 = minerals.iter().map(|m| m.0).sum::<f64>().max(1e-9);
        let mut lin = [0.0; 3];
        for (f, c) in minerals {
            let l = to_linear(c);
            for k in 0..3 {
                lin[k] += f / total * l[k];
            }
        }
        // Iron tint, as a multiplier in linear light: reduced → oxidised.
        let reduced = [0.70, 0.86, 0.62];
        let goethite = [0.92, 0.55, 0.25];
        let hematite = [0.80, 0.16, 0.08];
        let ox = self.ox.clamp(0.0, 1.0);
        let tint: [f64; 3] = if ox < 0.5 {
            let t = ox / 0.5;
            [0, 1, 2].map(|k| reduced[k] + (goethite[k] - reduced[k]) * t)
        } else {
            let t = (ox - 0.5) / 0.5;
            [0, 1, 2].map(|k| goethite[k] + (hematite[k] - goethite[k]) * t)
        };
        let fe = self.fe.clamp(0.0, 1.0);
        let dark = 1.0 - 0.85 * self.corg.clamp(0.0, 1.0);
        to_srgb([0, 1, 2].map(|k| lin[k] * (1.0 + (tint[k] - 1.0) * fe) * dark))
    }
}

/// What weathering breaks a rock into.
#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Grain {
    Clay,
    Sand,
    Grit,
    Scree,
}

impl Grain {
    /// Fractions of (clay, sand, coarse) in the regolith it makes.
    pub fn fractions(self) -> [f64; 3] {
        match self {
            Grain::Clay => [0.8, 0.2, 0.0],
            Grain::Sand => [0.1, 0.9, 0.0],
            Grain::Grit => [0.1, 0.6, 0.3],
            Grain::Scree => [0.1, 0.2, 0.7],
        }
    }
}

/// How a rock erodes and weathers, and how it looks.
#[derive(Clone, Debug)]
pub struct Props {
    /// Plain geological name, from `data/rocks.toml`.
    pub label: String,
    /// Erodibility relative to the base K.
    pub k: f64,
    /// Steepest stable slope.
    pub sc: f64,
    /// Cliff retreat speed, m/yr.
    pub retreat: f64,
    /// Diffusivity, m²/yr.
    pub d: f64,
    /// Fresh colour, sRGB 0–255, derived from `comp`.
    pub col: [f64; 3],
    /// Soil production rate relative to the base rate.
    pub weathering: f64,
    /// Metres of regolith per metre of rock weathered.
    pub yield_: f64,
    /// What it breaks into.
    pub grain: Grain,
    /// PBR roughness of a bare face.
    pub roughness: f64,
    /// How readily it dissolves, 0 … 1 (karst).
    pub solubility: f64,
    pub comp: Composition,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct RockEntry {
    name: String,
    label: String,
    k: f64,
    sc: f64,
    retreat: f64,
    d: f64,
    weathering: f64,
    #[serde(rename = "yield")]
    yield_: f64,
    grain: Grain,
    roughness: f64,
    solubility: f64,
    comp: Composition,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct RockFile {
    rock: Vec<RockEntry>,
}

impl Rock {
    pub const ALL: [Rock; 14] = [
        Rock::CapLimestone,
        Rock::CrossSandstone,
        Rock::RedShale,
        Rock::Interbeds,
        Rock::MassiveLimestone,
        Rock::Mudstone,
        Rock::GreenShale,
        Rock::BasalSandstone,
        Rock::TiltedSandstone,
        Rock::TiltedBasalt,
        Rock::Schist,
        Rock::Granite,
        Rock::Alluvium,
        Rock::Evaporite,
    ];

    /// The rock's properties, from `data/rocks.toml`.
    pub fn props(self) -> &'static Props {
        static TABLE: std::sync::OnceLock<Vec<Props>> = std::sync::OnceLock::new();
        let t = TABLE.get_or_init(|| {
            let file: RockFile = toml::from_str(include_str!("../../data/rocks.toml")).expect("data/rocks.toml parses");
            Rock::ALL
                .iter()
                .map(|r| {
                    let name = format!("{r:?}");
                    let e = file.rock.iter().find(|e| e.name == name).unwrap_or_else(|| panic!("data/rocks.toml has no {name}"));
                    Props {
                        label: e.label.clone(),
                        k: e.k,
                        sc: e.sc,
                        retreat: e.retreat,
                        d: e.d,
                        col: e.comp.colour(),
                        weathering: e.weathering,
                        yield_: e.yield_,
                        grain: e.grain,
                        roughness: e.roughness.max(0.5),
                        solubility: e.solubility.clamp(0.0, 1.0),
                        comp: e.comp,
                    }
                })
                .collect()
        });
        &t[self as usize]
    }

    /// Plain geological name, from `data/rocks.toml`.
    pub fn label(self) -> &'static str {
        &self.props().label
    }
}

/// Flat-lying strata, top down, with thicknesses (m).
pub const STRATA: [(Rock, f64); 8] = [
    (Rock::CapLimestone, 110.0),
    (Rock::CrossSandstone, 100.0),
    (Rock::RedShale, 90.0),
    (Rock::Interbeds, 220.0),
    (Rock::MassiveLimestone, 170.0),
    (Rock::Mudstone, 90.0),
    (Rock::GreenShale, 130.0),
    (Rock::BasalSandstone, 60.0),
];

/// What kind of ground a patch sits on, derived from the global cell until
/// per-cell layer stacks exist (docs/rendering-and-lod.md, tier 1).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Setting {
    /// A stable continental platform: flat-lying strata over an angular
    /// unconformity and a metamorphic basement (the canyon test plateau).
    #[default]
    Platform,
    /// A mountain belt: tightly folded metamorphic rock with granite bodies.
    Orogen,
    /// Volcanic ground (ocean crust, arcs over oceans, hotspots): stacked
    /// basalt flows over granite.
    Volcanic,
    /// A continental rift (docs/deprecated/tectonic-landforms.md, B2): basalt flows
    /// over the platform strata, with a salt bed in them.
    Rift,
    /// Basin and Range: alluvium and playa evaporites over the platform
    /// strata; faulted blocks bring the strata up on their crests.
    BasinRange,
    /// A fold-and-thrust belt: the platform strata folded.
    FoldThrust,
    /// A strike-slip zone: steep, sheared bands of sandstone, shale and
    /// schist.
    Transform,
}

/// The rock everywhere in a patch `l` metres across.
pub struct Geology {
    pub noise: Noise,
    pub l: f64,
    pub setting: Setting,
}

impl Geology {
    pub fn new(seed: u32, l: f64) -> Self {
        Geology { noise: Noise::new(seed ^ 0x9e37_79b9), l, setting: Setting::Platform }
    }

    pub fn with_setting(mut self, setting: Setting) -> Self {
        self.setting = setting;
        self
    }

    /// Rock at map position (x, y) and `depth` below the original top of the
    /// strata (rock frame).
    pub fn rock(&self, x: f64, y: f64, depth: f64) -> Rock {
        match self.setting {
            Setting::Platform => self.platform(x, y, depth),
            Setting::Orogen => self.orogen(x, y, depth),
            Setting::Volcanic => self.volcanic(x, y, depth),
            Setting::Rift => self.rift(x, y, depth),
            Setting::BasinRange => self.basin_range(x, y, depth),
            Setting::FoldThrust => self.fold_thrust(x, y, depth),
            Setting::Transform => self.transform(x, y, depth),
        }
    }

    /// Basalt flows (with thin weathered tops) over the platform column,
    /// which holds a salt bed a few hundred metres down.
    fn rift(&self, x: f64, y: f64, depth: f64) -> Rock {
        let n = &self.noise;
        let lava = 60.0 + 40.0 * n.sample([x / 3000.0, y / 3000.0, 5.5]);
        if depth < lava {
            return if depth.rem_euclid(30.0) < 4.0 { Rock::Mudstone } else { Rock::TiltedBasalt };
        }
        let d = depth - lava;
        let salt = d - 300.0 + 20.0 * n.sample([x / 4000.0, y / 4000.0, 6.1]);
        if (0.0..60.0).contains(&salt) {
            return Rock::Evaporite;
        }
        self.platform(x, y, d)
    }

    /// Basin fill (alluvium, with evaporite lenses from old playas) over
    /// the platform column.
    fn basin_range(&self, x: f64, y: f64, depth: f64) -> Rock {
        let n = &self.noise;
        let fill = 120.0 + 80.0 * n.sample([x / 5000.0, y / 5000.0, 7.7]);
        if depth < fill {
            return if n.sample([x / 1500.0, y / 1500.0, depth / 40.0 + 8.8]) > 0.45 { Rock::Evaporite } else { Rock::Alluvium };
        }
        self.platform(x, y, depth - fill)
    }

    /// The platform strata, folded with a few km wavelength.
    fn fold_thrust(&self, x: f64, y: f64, depth: f64) -> Rock {
        let fold = 250.0 * (x / 2200.0 + 0.4 * (y / 6000.0)).sin_d() + 60.0 * self.noise.sample([x / 1800.0, y / 1800.0, 2.2]);
        self.platform(x, y, depth + fold)
    }

    /// Steep bands of sheared rock, striking across the patch.
    fn transform(&self, x: f64, y: f64, depth: f64) -> Rock {
        let band = (0.8 * x + 0.6 * y) / 90.0 + depth / 400.0 + 0.8 * self.noise.sample([x / 2500.0, y / 2500.0, 3.9]);
        match band.floor().rem_euclid(4.0) as i64 {
            0 => Rock::TiltedSandstone,
            1 => Rock::RedShale,
            2 => Rock::Schist,
            _ => Rock::Interbeds,
        }
    }

    /// Folded bands of schist and quartzite-like sandstone, the folds'
    /// axes running across the patch, with large granite plutons.
    fn orogen(&self, x: f64, y: f64, depth: f64) -> Rock {
        let n = &self.noise;
        if n.sample([x / 4000.0, y / 4000.0, depth / 2000.0 + 3.1]) > 0.25 {
            return Rock::Granite;
        }
        // Folds: bands bent up and down along x with a few km wavelength.
        let fold = depth + 400.0 * (x / 2800.0 + 0.6 * (y / 5200.0)).sin_d() + 120.0 * n.sample([x / 1500.0, y / 1500.0, 9.0]);
        match (fold / 80.0).floor() as i64 % 3 {
            0 => Rock::TiltedSandstone,
            _ => Rock::Schist,
        }
    }

    /// Stacked basalt flows, each a few tens of metres, with thin weathered
    /// tops between them; granite below 900 m.
    fn volcanic(&self, x: f64, y: f64, depth: f64) -> Rock {
        if depth > 900.0 + 100.0 * self.noise.sample([x / 3000.0, y / 3000.0, 4.4]) {
            return Rock::Granite;
        }
        let flow = depth + 15.0 * self.noise.sample([x / 2000.0, y / 2000.0, 6.6]);
        if flow.rem_euclid(45.0) < 6.0 { Rock::Mudstone } else { Rock::TiltedBasalt }
    }

    /// The canyon test plateau's column.
    fn platform(&self, x: f64, y: f64, depth: f64) -> Rock {
        // A slight regional dip: older layers come up downstream.
        let depth = depth + 0.003 * (x - 0.5 * self.l);
        let mut top = 0.0;
        for &(r, t) in &STRATA {
            if depth < top + t {
                return r;
            }
            top += t;
        }
        // Angular unconformity: a wedge of tilted older beds, missing at the
        // ends where they were eroded before the flat strata were laid down.
        let u = x / self.l;
        let wedge = if (0.15..0.85).contains(&u) { 380.0 * (PI * (u - 0.15) / 0.7).sin_d() } else { 0.0 };
        let below = depth - top;
        if below < wedge {
            let (s, c) = (15.0f64.to_radians()).sin_cos_d();
            // Dipping across the river's course, so cross-sections show the tilt.
            let along = below * c + y * s;
            return if (along / 70.0).floor() as i64 % 5 == 2 { Rock::TiltedBasalt } else { Rock::TiltedSandstone };
        }
        // Basement: schist, cut by granite bodies and dikes.
        let n = &self.noise;
        if n.sample([x / 2500.0, y / 2500.0, depth / 1200.0]) > 0.32 || n.sample([x / 6000.0, y / 6000.0, 7.3]).abs() < 0.025 {
            Rock::Granite
        } else {
            Rock::Schist
        }
    }
}
