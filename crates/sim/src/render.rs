//! Debug rendering to an equirectangular RGB buffer. Pure Rust, no image
//! dependency.

use crate::dmath::DetMath;
use std::f64::consts::PI;

use rayon::prelude::*;

use crate::mesh::{Mesh, from_lon_lat, to_lon_lat};
use crate::patch::{Composition, Rock};
use crate::world::World;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layer {
    /// Hypsometric tint, greened by rainfall, with ice, lakes and rivers.
    Terrain,
    /// Annual precipitation with prevailing-wind arrows and rivers.
    Precipitation,
    /// Annual-mean temperature.
    Temperature,
    /// Plates (continental crust bright, oceanic dark) and their boundaries:
    /// spreading = yellow, subduction = red, collision = magenta,
    /// island arc = orange.
    Plates,
    /// Nutrients: soil fertility on land (brown → green), sea fertility in
    /// the ocean (deep blue → cyan).
    Fertility,
    /// Coasts: each shoreline cell coloured by its coast type (sand, dunes,
    /// barrier islands, cliffs, delta, tidal flats, marsh, mangroves, reef,
    /// ice); land and sea dimmed.
    Coast,
    /// Life: each region tinted by its most abundant lineage (land and sea
    /// separately), brighter where life is dense. Barren ground is grey.
    Life,
}

/// Per region, the colour of the dominant land and sea lineage scaled by
/// density.
fn life_palette(world: &World) -> (Vec<[f64; 3]>, Vec<[f64; 3]>) {
    use crate::evolution::Habitat;
    let life = &world.life;
    let n = life.mesh.len();
    let mut best = vec![[(usize::MAX, 0.0f32); 2]; n];
    let mut total = vec![[0.0f64; 2]; n];
    for (li, l) in life.lineages.iter().enumerate() {
        let h = (l.habitat == Habitat::Land) as usize;
        for r in 0..n {
            let x = l.pop[r];
            if x > 0.0 {
                total[r][h] += x as f64;
                if x > best[r][h].1 {
                    best[r][h] = (li, x);
                }
            }
        }
    }
    let colour = |r: usize, h: usize| -> [f64; 3] {
        let (li, _) = best[r][h];
        if li == usize::MAX {
            return if h == 1 { [95.0, 90.0, 85.0] } else { [12.0, 16.0, 28.0] };
        }
        let hue = lineage_hue(life.lineages[li].node);
        let room = if h == 1 { life.env[r].land } else { 1.0 - life.env[r].land };
        let density = total[r][h] / room.max(0.05);
        let k = 0.25 + 0.75 * (1.0 - (-2.0 * density).exp_d());
        let dark = if h == 1 { [95.0, 90.0, 85.0] } else { [12.0, 16.0, 28.0] };
        mix(dark, hue, k)
    };
    ((0..n).map(|r| colour(r, 1)).collect(), (0..n).map(|r| colour(r, 0)).collect())
}

/// Colours of land plants by kind: forests (wood), rooted plants without
/// wood (herbs, grass, scrub), and rootless mats and crusts.
const FOREST: [f64; 3] = [38.0, 74.0, 34.0];
const HERBS: [f64; 3] = [98.0, 140.0, 58.0];
const MATS: [f64; 3] = [128.0, 116.0, 66.0];
/// Where plant pigment pulls the colour: dark pigment toward purple-black,
/// reflective coats toward pale silver-sage.
const DARK_PLANTS: [f64; 3] = [44.0, 28.0, 50.0];
const PALE_PLANTS: [f64; 3] = [178.0, 186.0, 160.0];

/// Colour of each land plant lineage: its kind, shifted by its pigment, with
/// a touch of its own hue so neighbouring species show as patches.
fn plant_colour(l: &crate::evolution::Lineage) -> [f64; 3] {
    use crate::evolution::innov::{LIGNIN, ROOTS};
    use crate::traits::bit;
    let base = if l.innov & bit(LIGNIN) != 0 {
        FOREST
    } else if l.innov & bit(ROOTS) != 0 {
        HERBS
    } else {
        MATS
    };
    let pigmented = if l.pigment < 0.0 { mix(base, DARK_PLANTS, -l.pigment * 0.8) } else { mix(base, PALE_PLANTS, l.pigment * 0.7) };
    mix(pigmented, lineage_hue(l.node), 0.12)
}

/// Land plant colour per cell from the plant lineages living there, or
/// `None` where there are none. Each life region takes the biomass-weighted
/// mix of its plant lineages' colours, and cells blend between the regions
/// around them, so colours change smoothly instead of in region-sized
/// patches.
fn plant_colours(world: &World) -> Vec<Option<[f64; 3]>> {
    use crate::evolution::{Energy, Habitat};
    let life = &world.life;
    let n = life.mesh.len();
    let mut sum = vec![[0.0f64; 4]; n];
    for l in life.lineages.iter().filter(|l| l.habitat == Habitat::Land && l.energy == Energy::Photo) {
        let c = plant_colour(l);
        for (r, &x) in l.pop.iter().enumerate() {
            if x > 0.0 {
                let x = x as f64;
                sum[r] = [sum[r][0] + c[0] * x, sum[r][1] + c[1] * x, sum[r][2] + c[2] * x, sum[r][3] + x];
            }
        }
    }
    let samples = region_samples(world);
    (0..world.mesh.len())
        .into_par_iter()
        .map(|i| {
            let s = &samples[i];
            let mut acc = [0.0f64; 4];
            for k in 0..3 {
                let r = s.tri[k] as usize;
                let w = s.w[k] as f64;
                // Each region's colour weighted by presence, so a region with
                // no plants doesn't pull its neighbours toward black.
                if sum[r][3] > 0.0 {
                    for d in 0..3 {
                        acc[d] += w * sum[r][d] / sum[r][3];
                    }
                    acc[3] += w;
                }
            }
            (acc[3] > 0.0).then(|| [acc[0] / acc[3], acc[1] / acc[3], acc[2] / acc[3]])
        })
        .collect()
}

/// Where each cell lies among the life regions (a triangle of the region
/// mesh and weights), cached per pair of mesh sizes: both meshes are fixed
/// for a given level.
pub(crate) fn region_samples(world: &World) -> std::sync::Arc<Vec<Sample>> {
    use std::sync::{Arc, Mutex};
    type Cache = Option<((usize, usize), Arc<Vec<Sample>>)>;
    static CACHE: Mutex<Cache> = Mutex::new(None);
    let key = (world.mesh.len(), world.life.mesh.len());
    let mut cache = CACHE.lock().expect("region sample cache");
    if let Some((k, v)) = cache.as_ref()
        && *k == key
    {
        return v.clone();
    }
    let regions = &world.life.mesh;
    let v: Vec<Sample> = world
        .mesh
        .pos
        .par_chunks(1024)
        .flat_map_iter(|chunk| {
            let mut hint = regions.nearest_fast(chunk[0]);
            chunk
                .iter()
                .map(move |&p| {
                    let (v, tri) = regions.locate(p, hint);
                    hint = v;
                    match tri {
                        Some((t, w)) => Sample { tri: t, w: w.map(|x| x as f32) },
                        None => Sample { tri: [v; 3], w: [1.0, 0.0, 0.0] },
                    }
                })
                .collect::<Vec<_>>()
        })
        .collect();
    let v = Arc::new(v);
    *cache = Some((key, v.clone()));
    v
}

/// Life's marks on the surface per cell, each 0–1, for the globe shader:
///
/// 0. land plant cover;
/// 1. canopy: the share of land plant biomass that is woody (forest);
/// 2. sea bloom: how far the sea's photosynthesisers exceed their open-ocean
///    density (green water off coasts and over upwelling);
/// 3. lights: how dense tool users are (seen on the night side).
///
/// Computed per life region and blended to cells like the plant colours.
pub fn life_fields(world: &World) -> Vec<[f32; 4]> {
    use crate::evolution::innov::{LIGNIN, TOOL_USE};
    use crate::evolution::{Energy, Habitat};
    use crate::traits::bit;
    let life = &world.life;
    let n = life.mesh.len();
    // Per region: land producers, woody land producers, sea producers, tool users.
    let mut sums = vec![[0.0f64; 4]; n];
    for l in &life.lineages {
        let photo = l.energy == Energy::Photo;
        let (land, wood, sea, tools) = (
            photo && l.habitat == Habitat::Land,
            photo && l.habitat == Habitat::Land && l.innov & bit(LIGNIN) != 0,
            photo && l.habitat == Habitat::Sea,
            l.innov & bit(TOOL_USE) != 0,
        );
        if !(land || sea || tools) {
            continue;
        }
        for (r, &x) in l.pop.iter().enumerate() {
            if x > 0.0 {
                let x = x as f64;
                let s = &mut sums[r];
                s[0] += if land { x } else { 0.0 };
                s[1] += if wood { x } else { 0.0 };
                s[2] += if sea { x } else { 0.0 };
                s[3] += if tools { x } else { 0.0 };
            }
        }
    }
    let region: Vec<[f64; 4]> = (0..n)
        .map(|r| {
            let s = sums[r];
            let env = &life.env[r];
            // Densities per unit of the habitat's area in the region.
            let sea_room = (1.0 - env.land).max(0.05);
            let land_room = env.land.max(0.05);
            [
                life.cover.get(r).copied().unwrap_or(0.0).clamp(0.0, 1.0),
                if s[0] > 0.0 { s[1] / s[0] } else { 0.0 },
                // Plankton is everywhere; only water well above the open
                // ocean's density reads as green (coasts, upwelling).
                smoothstep(0.3, 1.0, s[2] / sea_room),
                1.0 - (-3.0 * s[3] / land_room).exp_d(),
            ]
        })
        .collect();
    let samples = region_samples(world);
    (0..world.mesh.len())
        .into_par_iter()
        .map(|i| {
            let s = &samples[i];
            let mut out = [0.0f32; 4];
            for k in 0..3 {
                let v = region[s.tri[k] as usize];
                for d in 0..4 {
                    out[d] += s.w[k] * v[d] as f32;
                }
            }
            out
        })
        .collect()
}

/// Wildfire activity per cell, 0–1 (`Evolution::fire`), blended from the
/// life regions like `life_fields` and zero at sea. The globe draws it as
/// fire fronts glowing on the night side.
pub fn wildfire(world: &World) -> Vec<f32> {
    let fire = &world.life.fire;
    let sea = world.params.sea_level_m;
    let samples = region_samples(world);
    (0..world.mesh.len())
        .into_par_iter()
        .map(|i| {
            if world.elevation[i] <= sea {
                return 0.0;
            }
            let s = &samples[i];
            (0..3).map(|k| s.w[k] * fire.get(s.tri[k] as usize).copied().unwrap_or(0.0) as f32).sum()
        })
        .collect()
}

/// Animals in one life region, for drawing them: the commonest animal
/// (consumer) lineage on land and at sea, how dense animals are there (per
/// unit of that habitat's area), its colour (0–1 sRGB) and whether it flies.
#[derive(Clone, Copy, Debug, Default)]
pub struct FaunaSpot {
    /// Region centre, unit vector (simulation axes).
    pub dir: [f64; 3],
    pub land_density: f32,
    pub land_colour: [f32; 3],
    pub land_flies: bool,
    pub sea_density: f32,
    pub sea_colour: [f32; 3],
}

/// Animals per life region (see [`FaunaSpot`]).
pub fn fauna(world: &World) -> Vec<FaunaSpot> {
    use crate::evolution::innov::FLIGHT;
    use crate::evolution::{Energy, Habitat};
    use crate::traits::bit;
    let life = &world.life;
    let n = life.mesh.len();
    // Per region and habitat: total density, and the densest lineage.
    let mut total = vec![[0.0f64; 2]; n];
    let mut best = vec![[(usize::MAX, 0.0f32); 2]; n];
    for (li, l) in life.lineages.iter().enumerate() {
        if l.energy != Energy::Hetero {
            continue;
        }
        let h = (l.habitat == Habitat::Land) as usize;
        for (r, &x) in l.pop.iter().enumerate() {
            if x > 0.0 {
                total[r][h] += x as f64;
                if x > best[r][h].1 {
                    best[r][h] = (li, x);
                }
            }
        }
    }
    let colour = |li: usize| -> [f32; 3] {
        if li == usize::MAX {
            return [0.0; 3];
        }
        lineage_hue(life.lineages[li].node).map(|c| (c / 255.0) as f32)
    };
    (0..n)
        .map(|r| {
            let env = &life.env[r];
            let land_room = env.land.max(0.05);
            let sea_room = (1.0 - env.land).max(0.05);
            let (land_li, sea_li) = (best[r][1].0, best[r][0].0);
            FaunaSpot {
                dir: life.mesh.pos[r],
                land_density: (total[r][1] / land_room) as f32,
                land_colour: colour(land_li),
                land_flies: land_li != usize::MAX && life.lineages[land_li].innov & bit(FLIGHT) != 0,
                sea_density: (total[r][0] / sea_room) as f32,
                sea_colour: colour(sea_li),
            }
        })
        .collect()
}

/// Coast layer colour: the coast type on the shore, dim land and sea away
/// from it.
fn coast_color(world: &World, i: usize, land: bool) -> [f64; 3] {
    let kind = world.coast.kind.get(i).copied().unwrap_or(0);
    if kind == 0 {
        return if land { COAST_LAND } else { COAST_SEA };
    }
    crate::coast::TYPES.iter().find(|&&t| t as u8 == kind).map_or(COAST_TYPE_RGB[COAST_TYPE_RGB.len() - 1].1, |&t| coast_rgb(t))
}

const COAST_LAND: [f64; 3] = [70.0, 66.0, 58.0];
const COAST_SEA: [f64; 3] = [16.0, 24.0, 40.0];

/// Coast layer colours by type, with their names for the legend.
const COAST_TYPE_RGB: [(&str, [f64; 3]); 10] = [
    ("beach", [235.0, 215.0, 150.0]),
    ("dunes", [250.0, 235.0, 185.0]),
    ("barrier", [240.0, 190.0, 90.0]),
    ("cliff", [120.0, 105.0, 100.0]),
    ("delta", [150.0, 100.0, 50.0]),
    ("tidal flat", [150.0, 135.0, 110.0]),
    ("marsh", [130.0, 150.0, 70.0]),
    ("mangrove", [40.0, 110.0, 50.0]),
    ("reef", [240.0, 110.0, 150.0]),
    ("ice", [225.0, 240.0, 250.0]),
];

fn coast_rgb(t: crate::coast::CoastType) -> [f64; 3] {
    // `CoastType` numbers its kinds from 1 in this order (0 = none).
    COAST_TYPE_RGB[(t as usize).saturating_sub(1).min(COAST_TYPE_RGB.len() - 1)].1
}

/// What a layer's colours mean, for the viewer's legend, built from the
/// same colour tables the layer paints with: continuous scales for
/// quantities (a gradient with ticks at the ramp's stops), swatches for
/// categories, and a note when colours aren't a fixed key.
pub struct Legend {
    pub title: &'static str,
    pub scales: Vec<Scale>,
    pub swatches: Vec<(String, [f32; 3])>,
    pub note: &'static str,
}

/// A continuous colour scale: `colours` are evenly spaced slices from left
/// to right (linear 0–1 RGB); `ticks` are (position 0–1, label) at the
/// ramp's stops, which sit evenly along the bar.
pub struct Scale {
    pub label: &'static str,
    pub colours: Vec<[f32; 3]>,
    pub ticks: Vec<(f32, String)>,
}

/// Slices per scale.
const SCALE_SLICES: usize = 48;

fn scale(label: &'static str, stops: &[(f64, [f64; 3])], tick: &dyn Fn(f64) -> String) -> Scale {
    let n = stops.len();
    let span = (n - 1).max(1) as f64;
    let colours = (0..SCALE_SLICES)
        .map(|s| {
            let u = s as f64 / (SCALE_SLICES - 1) as f64 * span;
            let k = (u.floor() as usize).min(n.saturating_sub(2));
            let c = if n < 2 { stops[0].1 } else { mix(stops[k].1, stops[k + 1].1, u - k as f64) };
            c.map(|x| (x / 255.0) as f32)
        })
        .collect();
    let ticks = stops.iter().enumerate().map(|(k, &(x, _))| ((k as f64 / span) as f32, tick(x))).collect();
    Scale { label, colours, ticks }
}

pub fn legend(layer: Layer) -> Legend {
    let rgb = |c: [f64; 3]| c.map(|x| (x / 255.0) as f32);
    let sw = |name: &str, c: [f64; 3]| (name.to_string(), rgb(c));
    match layer {
        Layer::Terrain => {
            // Deepest on the left, up to the shore.
            let ocean: Vec<(f64, [f64; 3])> = OCEAN.iter().rev().copied().collect();
            Legend {
                title: "TERRAIN",
                scales: vec![
                    scale("sea depth", &ocean, &|d| format!("{d:.0} m")),
                    scale("land height", &LAND, &|h| format!("{h:.0} m")),
                ],
                swatches: vec![
                    sw("sand", Composition::of_regolith(&Composition::of_rock(Rock::CrossSandstone), [0.0, 1.0, 0.0, 0.0], 0.0).colour()),
                    sw("red soil", Composition::of_regolith(&Composition::of_rock(Rock::Granite), [1.0, 0.0, 0.0, 0.0], 1.0).colour()),
                    sw("basalt", Composition::of_rock(Rock::TiltedBasalt).colour()),
                    sw("granite", Composition::of_rock(Rock::Granite).colour()),
                    sw("ice", ICE),
                    sw("sea ice", SEA_ICE),
                    sw("lake", LAKE),
                    sw("salt flat", SALT),
                    sw("river", RIVER),
                ],
                note: "bare ground takes the colour of its rock and soil; plants take the colour of the lineages living there",
            }
        }
        Layer::Precipitation => Legend {
            title: "RAIN",
            scales: vec![scale("m/yr", &PRECIP, &|x| {
                let v = 10f64.powf_d(x);
                if v < 1.0 { format!("{v:.2}") } else { format!("{v:.1}") }
            })],
            swatches: Vec::new(),
            note: "sea dimmed",
        },
        Layer::Temperature => Legend {
            title: "TEMPERATURE",
            scales: vec![scale("°C", &TEMP, &|x| format!("{x:.0}"))],
            swatches: Vec::new(),
            note: "annual mean; sea dimmed",
        },
        Layer::Fertility => Legend {
            title: "NUTRIENTS",
            scales: vec![
                scale("soil", &SOIL, &|x| format!("{:.0}%", x * 100.0)),
                scale("sea", &SEA, &|x| format!("{:.0}%", x * 100.0)),
            ],
            swatches: Vec::new(),
            note: "",
        },
        Layer::Coast => {
            let mut e: Vec<(String, [f32; 3])> = COAST_TYPE_RGB.iter().map(|&(n, c)| sw(n, c)).collect();
            e.push(sw("inland", COAST_LAND));
            e.push(sw("open sea", COAST_SEA));
            Legend { title: "COAST", scales: Vec::new(), swatches: e, note: "" }
        }
        Layer::Plates => Legend {
            title: "PLATES",
            scales: Vec::new(),
            swatches: vec![
                sw("spreading", [250.0, 220.0, 60.0]),
                sw("subduction", [230.0, 50.0, 40.0]),
                sw("collision", [230.0, 60.0, 220.0]),
                sw("island arc", [250.0, 140.0, 40.0]),
            ],
            note: "one hue per plate; ocean floor darker",
        },
        Layer::Life => Legend {
            title: "LIFE",
            scales: Vec::new(),
            swatches: vec![sw("lifeless land", [95.0, 90.0, 85.0]), sw("lifeless sea", [12.0, 16.0, 28.0])],
            note: "one hue per lineage: the most abundant there, on land and at sea apart; brighter = denser",
        },
    }
}

/// A stable, saturated colour per tree node.
pub fn lineage_hue(node: u32) -> [f64; 3] {
    let h = (node.wrapping_mul(2_654_435_761) >> 8) as f64 / (1u32 << 24) as f64;
    let f = |k: f64| {
        let x = (h * 6.0 + k) % 6.0;
        let v = (x - 3.0).abs() - 1.0;
        40.0 + 200.0 * v.clamp(0.0, 1.0)
    };
    [f(0.0), f(4.0), f(2.0)]
}

const SOIL: [(f64, [f64; 3]); 3] = [(0.0, [120.0, 90.0, 60.0]), (0.5, [190.0, 170.0, 80.0]), (1.0, [60.0, 170.0, 70.0])];
const SEA: [(f64, [f64; 3]); 3] = [(0.0, [10.0, 20.0, 60.0]), (0.5, [30.0, 90.0, 150.0]), (1.0, [90.0, 220.0, 200.0])];

fn fertility_color(world: &World, land: bool, soil: f64, sea: f64) -> [f64; 3] {
    let _ = world;
    if land { ramp(&SOIL, soil) } else { ramp(&SEA, sea) }
}

type Ramp = [(f64, [f64; 3])];

const OCEAN: [(f64, [f64; 3]); 3] = [(0.0, [70.0, 130.0, 175.0]), (1000.0, [35.0, 80.0, 140.0]), (6000.0, [12.0, 28.0, 70.0])];
const LAND: [(f64, [f64; 3]); 6] = [
    (0.0, [72.0, 120.0, 62.0]),
    (300.0, [112.0, 142.0, 74.0]),
    (900.0, [172.0, 160.0, 104.0]),
    (1800.0, [150.0, 118.0, 88.0]),
    (3000.0, [128.0, 112.0, 104.0]),
    (4200.0, [238.0, 238.0, 238.0]),
];
const PRECIP: [(f64, [f64; 3]); 6] = [
    (-1.5, [130.0, 85.0, 45.0]),
    (-0.9, [210.0, 180.0, 110.0]),
    (-0.4, [170.0, 200.0, 110.0]),
    (0.0, [70.0, 160.0, 110.0]),
    (0.35, [45.0, 105.0, 175.0]),
    (0.7, [70.0, 40.0, 150.0]),
];
const TEMP: [(f64, [f64; 3]); 6] = [
    (-40.0, [80.0, 40.0, 140.0]),
    (-15.0, [60.0, 110.0, 200.0]),
    (0.0, [210.0, 230.0, 240.0]),
    (12.0, [140.0, 200.0, 110.0]),
    (22.0, [240.0, 190.0, 70.0]),
    (32.0, [190.0, 50.0, 40.0]),
];
const LAKE: [f64; 3] = [64.0, 118.0, 172.0];
const SALT: [f64; 3] = [226.0, 218.0, 196.0];
const RIVER: [f64; 3] = [38.0, 88.0, 190.0];
const ICE: [f64; 3] = [236.0, 242.0, 248.0];
const SEA_ICE: [f64; 3] = [196.0, 214.0, 230.0];

fn ramp(stops: &Ramp, x: f64) -> [f64; 3] {
    if x <= stops[0].0 {
        return stops[0].1;
    }
    for w in stops.windows(2) {
        let ((x0, c0), (x1, c1)) = (w[0], w[1]);
        if x <= x1 {
            let t = (x - x0) / (x1 - x0);
            return [0, 1, 2].map(|k| c0[k] + (c1[k] - c0[k]) * t);
        }
    }
    stops[stops.len() - 1].1
}

fn mix(a: [f64; 3], b: [f64; 3], t: f64) -> [f64; 3] {
    [0, 1, 2].map(|k| a[k] + (b[k] - a[k]) * t)
}

use crate::noise::smoothstep;

/// Where each pixel falls on the mesh: three cells and interpolation weights.
pub(crate) struct Sample {
    pub(crate) tri: [u32; 3],
    pub(crate) w: [f32; 3],
}

impl Sample {
    /// The cell with the largest weight, for categorical fields.
    pub(crate) fn nearest(&self) -> usize {
        let k = (0..3).max_by(|&a, &b| self.w[a].total_cmp(&self.w[b])).unwrap_or(0);
        self.tri[k] as usize
    }

    #[inline]
    pub(crate) fn of(&self, f: &[f64]) -> f64 {
        (0..3).map(|k| self.w[k] as f64 * f[self.tri[k] as usize]).sum()
    }
}

pub(crate) fn sample_grid(mesh: &Mesh, width: usize, height: usize) -> Vec<Sample> {
    let mut out: Vec<Sample> = (0..width * height).map(|_| Sample { tri: [0; 3], w: [1.0, 0.0, 0.0] }).collect();
    out.par_chunks_mut(width).enumerate().for_each(|(y, row)| {
        let lat = PI / 2.0 - (y as f64 + 0.5) / height as f64 * PI;
        let mut hint = 0u32;
        for (x, s) in row.iter_mut().enumerate() {
            let lon = -PI + (x as f64 + 0.5) / width as f64 * 2.0 * PI;
            let (v, tri) = mesh.locate(from_lon_lat(lon, lat), hint);
            hint = v;
            *s = match tri {
                Some((t, w)) => Sample { tri: t, w: w.map(|x| x as f32) },
                None => Sample { tri: [v; 3], w: [1.0, 0.0, 0.0] },
            };
        }
    });
    out
}

/// Colour of every cell for a layer, linear 0–1 RGB, without hillshade
/// (a 3D viewer lights the surface itself).
pub fn cell_colors(world: &World, layer: Layer) -> Vec<[f32; 3]> {
    let ground = if layer == Layer::Terrain { crate::ground::ground_cells(world) } else { Vec::new() };
    cell_colors_with(world, layer, &ground)
}

/// [`cell_colors`] with the ground already derived
/// ([`crate::ground::ground_cells`]; only read for [`Layer::Terrain`]).
pub fn cell_colors_with(world: &World, layer: Layer, ground: &[crate::ground::CellGround]) -> Vec<[f32; 3]> {
    use crate::tectonics::Boundary;
    let sea = world.params.sea_level_m;
    let ice_t = world.params.climate.ice_temp_c;
    let c = &world.climate;
    let palette = if layer == Layer::Life { Some(life_palette(world)) } else { None };
    let plants = if layer == Layer::Terrain { Some(plant_colours(world)) } else { None };
    (0..world.mesh.len())
        .into_par_iter()
        .map(|i| {
            let e = world.elevation[i];
            let land = e > sea;
            let rgb = match layer {
                Layer::Terrain => {
                    let t = c.temperature_c[i];
                    let basin = world.flow.filled[i] - e;
                    if !land {
                        if t < ice_t { SEA_ICE } else { ramp(&OCEAN, sea - e) }
                    } else if t < ice_t {
                        ICE
                    } else if basin > world.params.lake_min_depth_m {
                        mix(SALT, LAKE, world.flow.lake_fraction[i].clamp(0.0, 1.0))
                    } else {
                        // Plants take the colour of the lineages living
                        // there; high ground keeps its alpine tones.
                        let alpine = ramp(&LAND, e - sea);
                        let green = match plants.as_ref().expect("built for this layer")[i] {
                            Some(p) => mix(p, alpine, smoothstep(1500.0, 3500.0, e - sea)),
                            None => alpine,
                        };
                        // Bare ground: the colour of what it is made of.
                        let dry = ground[i].comp.colour();
                        let t = c.vegetation[i].max(smoothstep(2800.0, 4000.0, e - sea));
                        mix(dry, green, t)
                    }
                }
                Layer::Precipitation => {
                    let col = ramp(&PRECIP, c.precip_m_yr[i].max(1e-3).log10_d());
                    if land { col } else { mix(col, [20.0, 25.0, 35.0], 0.45) }
                }
                Layer::Temperature => {
                    let col = ramp(&TEMP, c.temperature_c[i]);
                    if land { col } else { mix(col, [20.0, 25.0, 35.0], 0.3) }
                }
                Layer::Fertility => fertility_color(world, land, world.soil_fertility[i], world.sea_fertility[i]),
                Layer::Coast => coast_color(world, i, land),
                Layer::Life => {
                    let (on_land, at_sea) = palette.as_ref().expect("built for this layer");
                    let r = world.life.owner[i] as usize;
                    if land { on_land[r] } else { at_sea[r] }
                }
                Layer::Plates => {
                    let t = &world.plates;
                    match t.boundary[i] {
                        Boundary::Spreading => [250.0, 220.0, 60.0],
                        Boundary::Subduction => [230.0, 50.0, 40.0],
                        Boundary::Collision => [230.0, 60.0, 220.0],
                        Boundary::IslandArc => [250.0, 140.0, 40.0],
                        Boundary::Interior => {
                            let hue = plate_color(t.plate[i]);
                            if t.continental[i] { hue } else { mix(hue, [15.0, 20.0, 35.0], 0.6) }
                        }
                    }
                }
            };
            rgb.map(|x| (x / 255.0) as f32)
        })
        .collect()
}

/// Render the world to `width`×`height` RGB8 pixels (equirectangular).
pub fn equirect(world: &World, width: usize, height: usize, layer: Layer) -> Vec<u8> {
    let mesh = &world.mesh;
    let sea = world.params.sea_level_m;
    let ice_t = world.params.climate.ice_temp_c;
    let climate = &world.climate;
    let lake_depth: Vec<f64> = (0..mesh.len())
        .map(|i| {
            let h = world.elevation[i];
            if h > sea { world.flow.filled[i] - h } else { 0.0 }
        })
        .collect();

    let samples = sample_grid(mesh, width, height);
    let palette = if layer == Layer::Life { Some(life_palette(world)) } else { None };
    let elev: Vec<f32> = samples.par_iter().map(|s| s.of(&world.elevation) as f32).collect();
    // Bare ground's colour per cell, one channel per field so samples blend it.
    let ground: [Vec<f64>; 3] = if layer == Layer::Terrain {
        let g = crate::ground::ground_cells(world);
        let land = |i: usize| world.elevation[i] > sea;
        // Sea cells take their land neighbours' colour, so coastal pixels
        // that blend in a sea corner don't darken.
        let cols: Vec<[f64; 3]> = (0..mesh.len())
            .into_par_iter()
            .map(|i| {
                if land(i) {
                    return g[i].comp.colour();
                }
                let (mut sum, mut n) = ([0.0; 3], 0.0);
                for &j in mesh.neighbors(i) {
                    if land(j as usize) {
                        let c = g[j as usize].comp.colour();
                        (0..3).for_each(|k| sum[k] += c[k]);
                        n += 1.0;
                    }
                }
                if n > 0.0 { sum.map(|x| x / n) } else { [200.0, 180.0, 140.0] }
            })
            .collect();
        [0, 1, 2].map(|k| cols.iter().map(|c| c[k]).collect())
    } else {
        Default::default()
    };

    let r = world.params.radius_m;
    let light = {
        let (lx, ly, lz) = (-1.0f64, 1.0, 1.2); // from the north-west, raised
        let n = (lx * lx + ly * ly + lz * lz).sqrt();
        [lx / n, ly / n, lz / n]
    };
    const EXAGGERATION: f64 = 30.0;
    let mut rgb = vec![0u8; width * height * 3];
    rgb.par_chunks_mut(width * 3).enumerate().for_each(|(y, row)| {
        let lat = PI / 2.0 - (y as f64 + 0.5) / height as f64 * PI;
        let dx = (2.0 * PI * r * lat.cos_d() / width as f64).max(1000.0);
        let dy = PI * r / height as f64;
        let (yu, yd) = (y.saturating_sub(1), (y + 1).min(height - 1));
        for x in 0..width {
            let i = y * width + x;
            let s = &samples[i];
            let e = elev[i] as f64;
            let (xl, xr) = ((x + width - 1) % width, (x + 1) % width);
            let gx = (elev[y * width + xr] - elev[y * width + xl]) as f64 / (2.0 * dx) * EXAGGERATION;
            let gy = (elev[yu * width + x] - elev[yd * width + x]) as f64 / (2.0 * dy) * EXAGGERATION;
            let l = (gx * gx + gy * gy + 1.0).sqrt();
            let lambert = ((-gx * light[0] - gy * light[1] + light[2]) / l).max(0.0);
            let land = e > sea;
            let land_shade = 0.45 + 0.75 * lambert;

            let (base, shade) = match layer {
                Layer::Terrain => {
                    let temp = s.of(&climate.temperature_c);
                    if !land {
                        let c = if temp < ice_t { SEA_ICE } else { ramp(&OCEAN, sea - e) };
                        (c, 0.85 + 0.15 * lambert)
                    } else if temp < ice_t {
                        (ICE, land_shade)
                    } else if s.of(&lake_depth) > world.params.lake_min_depth_m {
                        // Wet lake, or a dry basin (playa / salt flat) where
                        // evaporation outruns inflow.
                        let wet = s.of(&world.flow.lake_fraction).clamp(0.0, 1.0);
                        (mix(SALT, LAKE, wet), 1.0)
                    } else {
                        let p = s.of(&climate.precip_m_yr);
                        let wet = smoothstep(0.15, 0.8, p);
                        let green = ramp(&LAND, e - sea);
                        let dry = [s.of(&ground[0]), s.of(&ground[1]), s.of(&ground[2])];
                        // Snow and rock stay as they are above ~3 km.
                        let t = wet.max(smoothstep(2800.0, 4000.0, e - sea));
                        (mix(dry, green, t), land_shade)
                    }
                }
                Layer::Precipitation => {
                    let p = s.of(&climate.precip_m_yr).max(1e-3);
                    let c = ramp(&PRECIP, p.log10_d());
                    if land { (c, land_shade) } else { (mix(c, [20.0, 25.0, 35.0], 0.45), 1.0) }
                }
                Layer::Temperature => {
                    let c = ramp(&TEMP, s.of(&climate.temperature_c));
                    if land { (c, land_shade) } else { (mix(c, [20.0, 25.0, 35.0], 0.3), 1.0) }
                }
                Layer::Coast => (coast_color(world, s.nearest(), land), if land { land_shade } else { 1.0 }),
                Layer::Fertility => {
                    let c = fertility_color(world, land, s.of(&world.soil_fertility), s.of(&world.sea_fertility));
                    (c, if land { land_shade } else { 1.0 })
                }
                Layer::Life => {
                    let (on_land, at_sea) = palette.as_ref().expect("built for this layer");
                    let r = world.life.owner[s.nearest()] as usize;
                    if land { (on_land[r], land_shade) } else { (at_sea[r], 1.0) }
                }
                Layer::Plates => {
                    use crate::tectonics::Boundary;
                    let t = &world.plates;
                    let c = s.nearest();
                    let edge = match t.boundary[c] {
                        Boundary::Spreading => Some([250.0, 220.0, 60.0]),
                        Boundary::Subduction => Some([230.0, 50.0, 40.0]),
                        Boundary::Collision => Some([230.0, 60.0, 220.0]),
                        Boundary::IslandArc => Some([250.0, 140.0, 40.0]),
                        Boundary::Interior => None,
                    };
                    match edge {
                        Some(col) => (col, 1.0),
                        None => {
                            let hue = plate_color(t.plate[c]);
                            let base = if t.continental[c] { hue } else { mix(hue, [15.0, 20.0, 35.0], 0.6) };
                            (base, if land { land_shade } else { 1.0 })
                        }
                    }
                }
            };
            for k in 0..3 {
                row[x * 3 + k] = (base[k] * shade).clamp(0.0, 255.0) as u8;
            }
        }
    });

    if matches!(layer, Layer::Terrain | Layer::Precipitation) {
        draw_rivers(world, &mut rgb, width, height);
    }
    if layer == Layer::Precipitation {
        draw_arrows(world, &world.climate.wind, 0.09, false, &mut rgb, width, height);
    }
    if layer == Layer::Temperature {
        // Ocean currents (~0.1–0.5 m/s) need a longer scale than winds.
        draw_arrows(world, &world.climate.current, 3.0, true, &mut rgb, width, height);
    }
    rgb
}

/// A distinct, muted colour per plate.
fn plate_color(id: u16) -> [f64; 3] {
    let h = (id as f64 * 0.618_033_988_75).fract() * 6.0;
    let x = 1.0 - (h % 2.0 - 1.0).abs();
    let (r, g, b) = match h as u32 {
        0 => (1.0, x, 0.0),
        1 => (x, 1.0, 0.0),
        2 => (0.0, 1.0, x),
        3 => (0.0, x, 1.0),
        4 => (x, 0.0, 1.0),
        _ => (1.0, 0.0, x),
    };
    [r, g, b].map(|c| 70.0 + 130.0 * c)
}

fn blend(rgb: &mut [u8], width: usize, height: usize, x: isize, y: isize, c: [f64; 3], alpha: f64) {
    if y < 0 || y as usize >= height {
        return;
    }
    let o = (y as usize * width + x.rem_euclid(width as isize) as usize) * 3;
    for k in 0..3 {
        rgb[o + k] = (rgb[o + k] as f64 * (1.0 - alpha) + c[k] * alpha) as u8;
    }
}

fn line(rgb: &mut [u8], width: usize, height: usize, a: (f64, f64), b: (f64, f64), half_width: isize, c: [f64; 3], alpha: f64) {
    let steps = (b.0 - a.0).abs().max((b.1 - a.1).abs()).ceil().max(1.0) as usize;
    for s in 0..=steps {
        let t = s as f64 / steps as f64;
        let (cx, cy) = ((a.0 + (b.0 - a.0) * t) as isize, (a.1 + (b.1 - a.1) * t) as isize);
        for oy in -half_width..=half_width {
            for ox in -half_width..=half_width {
                blend(rgb, width, height, cx + ox, cy + oy, c, alpha);
            }
        }
    }
}

/// Segments from each well-fed land cell to its receiver.
/// River reaches for the viewer: (cell, the cell downstream, strength 0–1
/// by log discharge), for land cells carrying at least about 40 cells' worth
/// of runoff at 0.3 m/yr (the same rule as the map's rivers).
pub fn rivers(world: &World) -> Vec<(u32, u32, f32)> {
    let mean_area = world.area_m2.iter().sum::<f64>() / world.area_m2.len().max(1) as f64;
    let threshold = 40.0 * mean_area * 0.3;
    let sea = world.params.sea_level_m;
    (0..world.mesh.len())
        .filter_map(|i| {
            let q = world.flow.discharge[i];
            let rcv = world.flow.receiver[i] as usize;
            if rcv == i || q < threshold || world.elevation[i] <= sea {
                return None;
            }
            let strength = ((q / threshold).ln_d() / 1000f64.ln_d()).clamp(0.0, 1.0);
            Some((i as u32, rcv as u32, strength as f32))
        })
        .collect()
}

fn draw_rivers(world: &World, rgb: &mut [u8], width: usize, height: usize) {
    let mesh = &world.mesh;
    let mean_area = world.area_m2.iter().sum::<f64>() / world.area_m2.len() as f64;
    // About 40 cells' worth of runoff at 0.3 m/yr.
    let threshold = 40.0 * mean_area * 0.3;
    let to_px = |i: usize| {
        let (lon, lat) = to_lon_lat(mesh.pos[i]);
        ((lon + PI) / (2.0 * PI) * width as f64, (PI / 2.0 - lat) / PI * height as f64)
    };
    for i in 0..mesh.len() {
        let q = world.flow.discharge[i];
        let rcv = world.flow.receiver[i] as usize;
        if rcv == i || q < threshold || world.elevation[i] <= world.params.sea_level_m {
            continue;
        }
        let (a, b) = (to_px(i), to_px(rcv));
        if (b.0 - a.0).abs() > width as f64 / 2.0 {
            continue; // crosses the antimeridian
        }
        let strength = ((q / threshold).ln_d() / 1000f64.ln_d()).clamp(0.0, 1.0);
        line(rgb, width, height, a, b, if strength > 0.5 { 1 } else { 0 }, RIVER, 0.6 + 0.4 * strength);
    }
}

/// Short streaks showing a vector field (wind, currents), with a bright head.
#[allow(clippy::too_many_arguments)]
fn draw_arrows(world: &World, field: &[[f64; 2]], scale: f64, ocean_only: bool, rgb: &mut [u8], width: usize, height: usize) {
    let spacing = (width / 64).max(8);
    let mut hint = 0u32;
    for y in (spacing / 2..height).step_by(spacing) {
        for x in (spacing / 2..width).step_by(spacing) {
            let lat = PI / 2.0 - (y as f64 + 0.5) / height as f64 * PI;
            let lon = -PI + (x as f64 + 0.5) / width as f64 * 2.0 * PI;
            let v = world.mesh.nearest(from_lon_lat(lon, lat), hint);
            hint = v;
            if ocean_only && world.elevation[v as usize] > world.params.sea_level_m {
                continue;
            }
            let [u, vn] = field[v as usize];
            let k = spacing as f64 * scale;
            let tail = (x as f64 - u * k / 2.0, y as f64 + vn * k / 2.0);
            let head = (x as f64 + u * k / 2.0, y as f64 - vn * k / 2.0);
            line(rgb, width, height, tail, head, 0, [25.0, 25.0, 30.0], 0.55);
            blend(rgb, width, height, head.0 as isize, head.1 as isize, [250.0, 250.0, 250.0], 0.9);
        }
    }
}

/// Night-side glow of volcanism per cell, 0–1: arc volcanoes along
/// subduction zones (a dotted chain), hotspot and flood-basalt fields over
/// mantle plumes, and the melt sheets of recent impacts. Submarine sources
/// glow only faintly.
pub fn volcanic_glow(world: &World) -> Vec<f32> {
    use crate::tectonics::Boundary;
    let mesh = &world.mesh;
    let n = mesh.len();
    let sea = world.params.sea_level_m;
    let tp = &world.params.tectonics;
    let r = world.params.radius_m;
    let t = &world.plates;
    // A fixed per-cell hash, so volcano chains are stable from frame to frame.
    let hash = |i: usize, k: u32| ((i as u32).wrapping_mul(2_654_435_761).wrapping_add(k.wrapping_mul(40_503)) >> 8) as f32 / (1u32 << 24) as f32;
    let mut g: Vec<f32> = (0..n)
        .map(|i| match t.boundary[i] {
            Boundary::Subduction | Boundary::IslandArc if hash(i, 1) < 0.3 => 0.35 + 0.5 * hash(i, 2),
            _ => 0.0,
        })
        .collect();
    let mut field = |centre: crate::mesh::V3, radius_km: f64, strength: f32| {
        let cos_r = (radius_km * 1000.0 / r).min(std::f64::consts::PI).cos_d();
        for (i, &p) in mesh.pos.iter().enumerate() {
            let c = crate::mesh::dot(p, centre);
            if c > cos_r {
                // Brightest at the centre, patchy toward the edge.
                let edge = ((c - cos_r) / (1.0 - cos_r)).clamp(0.0, 1.0) as f32;
                let patch = 0.6 + 0.4 * hash(i, 3);
                g[i] = g[i].max(strength * edge.sqrt() * patch);
            }
        }
    };
    for pl in &t.plumes {
        let head = pl.age_myr < tp.plume_head_myr;
        let (radius, s) = if head {
            (tp.plume_head_radius_km, 1.0)
        } else {
            (tp.plume_volcanic_radius_km, 0.6)
        };
        field(pl.pos, radius, s * pl.strength.clamp(0.3, 1.5) as f32);
    }
    // Impact melt cools over a couple of million years (at game speed, a
    // fraction of a second to a few seconds).
    let now = world.time_yr;
    for imp in world.impacts.iter().rev().take_while(|imp| now - imp.time_yr < 2e6) {
        if imp.airburst {
            continue;
        }
        let fade = (1.0 - (now - imp.time_yr) / 2e6).clamp(0.0, 1.0) as f32;
        field(imp.pos, 0.5 * world.params.impacts.crater_ratio * imp.diameter_km, fade);
    }
    for (i, x) in g.iter_mut().enumerate() {
        if world.elevation[i] <= sea {
            *x *= 0.2;
        }
    }
    g
}
