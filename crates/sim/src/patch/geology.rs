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
}

/// How a rock erodes, and its colour.
pub struct Props {
    /// Erodibility relative to the base K.
    pub k: f64,
    /// Steepest stable slope.
    pub sc: f64,
    /// Cliff retreat speed, m/yr.
    pub retreat: f64,
    /// Diffusivity, m²/yr.
    pub d: f64,
    /// sRGB, 0–255.
    pub col: [f64; 3],
}

impl Rock {
    pub fn props(self) -> Props {
        let p = |k, sc, retreat, d, col| Props { k, sc, retreat, d, col };
        match self {
            Rock::CapLimestone => p(0.5, 3.0, 1.5e-4, 0.002, [205.0, 196.0, 172.0]),
            Rock::CrossSandstone => p(0.7, 2.5, 2.0e-4, 0.003, [228.0, 210.0, 168.0]),
            Rock::RedShale => p(2.5, 0.45, 8.0e-4, 0.03, [168.0, 82.0, 58.0]),
            Rock::Interbeds => p(1.2, 1.0, 4.0e-4, 0.01, [186.0, 98.0, 68.0]),
            Rock::MassiveLimestone => p(0.4, 4.0, 1.0e-4, 0.002, [178.0, 142.0, 122.0]),
            Rock::Mudstone => p(1.8, 0.6, 6.0e-4, 0.02, [160.0, 132.0, 112.0]),
            Rock::GreenShale => p(3.0, 0.35, 1.0e-3, 0.04, [128.0, 136.0, 106.0]),
            Rock::BasalSandstone => p(0.6, 2.0, 2.0e-4, 0.003, [142.0, 96.0, 72.0]),
            Rock::TiltedSandstone => p(1.0, 1.2, 3.0e-4, 0.006, [150.0, 92.0, 72.0]),
            Rock::TiltedBasalt => p(0.6, 1.8, 2.0e-4, 0.003, [68.0, 64.0, 60.0]),
            Rock::Schist => p(0.3, 2.0, 1.0e-4, 0.002, [58.0, 52.0, 58.0]),
            Rock::Granite => p(0.25, 2.5, 1.0e-4, 0.002, [212.0, 156.0, 150.0]),
        }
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
