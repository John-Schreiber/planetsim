//! Debug rendering to an equirectangular RGB buffer and GPU/viewer field
//! packers. Pure Rust, no image dependency.

use crate::dmath::DetMath;
use sim_detail::geology::{Composition, core_materials};

mod colors;
mod equirect;
mod fields;

pub use colors::{cell_colors, cell_colors_drawn, cell_colors_with, lineage_hue};
pub use equirect::equirect;
pub use fields::{FaunaSpot, climate_cells, coast_weights, fauna, life_fields, map_nearest_regions, rivers, volcanic_glow, wildfire};

pub(crate) use fields::sample_grid;

/// The map colours (`data/palette.toml`).
pub(super) fn pal() -> &'static crate::palette::Palette {
    crate::palette::get()
}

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

impl Layer {
    /// Whether this layer draws rivers on top of the surface.
    pub fn shows_rivers(&self) -> bool {
        matches!(self, Layer::Terrain | Layer::Precipitation)
    }

    /// Whether this layer renders physical terrain (rather than a data overlay).
    pub fn is_terrain_like(&self) -> bool {
        matches!(self, Layer::Terrain)
    }
}

/// What a layer's colours mean, for the viewer's legend, built from the
/// same colour tables the layer paints with: continuous scales for
/// quantities (a gradient with ticks at the ramp's stops), swatches for
/// categories, and a note when colours aren't a fixed key.
#[derive(Debug)]
pub struct Legend {
    pub title: &'static str,
    pub scales: Vec<Scale>,
    pub swatches: Vec<(String, [f32; 3])>,
    pub note: &'static str,
}

/// A continuous colour scale: `colours` are evenly spaced slices from left
/// to right (linear 0–1 RGB); `ticks` are (position 0–1, label) at the
/// ramp's stops, which sit evenly along the bar.
#[derive(Debug)]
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
            let c = if n < 2 { stops[0].1 } else { colors::mix(stops[k].1, stops[k + 1].1, u - k as f64) };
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
            let ocean: Vec<(f64, [f64; 3])> = pal().ocean.stops.iter().rev().copied().collect();
            Legend {
                title: "TERRAIN",
                scales: vec![
                    scale(&pal().ocean.label, &ocean, &|d| format!("{d:.0} m")),
                    scale(&pal().land.label, &pal().land.stops, &|h| format!("{h:.0} m")),
                ],
                swatches: {
                    let m = core_materials();
                    vec![
                        sw("sand", Composition::of_regolith(&Composition::of_rock(m.cross_sandstone), [0.0, 1.0, 0.0, 0.0], 0.0).colour()),
                        sw("red soil", Composition::of_regolith(&Composition::of_rock(m.granite), [1.0, 0.0, 0.0, 0.0], 1.0).colour()),
                        sw("basalt", Composition::of_rock(m.tilted_basalt).colour()),
                        sw("granite", Composition::of_rock(m.granite).colour()),
                        sw("ice", pal().colour.ice),
                        sw("sea ice", pal().colour.sea_ice),
                        sw("lake", pal().colour.lake),
                        sw("salt flat", pal().colour.salt),
                        sw("river", pal().colour.river),
                    ]
                },
                note: "bare ground takes the colour of its rock and soil; plants take the colour of the lineages living there",
            }
        }
        Layer::Precipitation => Legend {
            title: "RAIN",
            scales: vec![scale(&pal().precip.label, &pal().precip.stops, &|x| {
                let v = 10f64.powf_d(x);
                if v < 1.0 { format!("{v:.2}") } else { format!("{v:.1}") }
            })],
            swatches: Vec::new(),
            note: "sea dimmed",
        },
        Layer::Temperature => Legend {
            title: "TEMPERATURE",
            scales: vec![scale(&pal().temp.label, &pal().temp.stops, &|x| format!("{x:.0}"))],
            swatches: Vec::new(),
            note: "annual mean; sea dimmed",
        },
        Layer::Fertility => Legend {
            title: "NUTRIENTS",
            scales: vec![
                scale(&pal().soil.label, &pal().soil.stops, &|x| format!("{:.0}%", x * 100.0)),
                scale(&pal().sea.label, &pal().sea.stops, &|x| format!("{:.0}%", x * 100.0)),
            ],
            swatches: Vec::new(),
            note: "",
        },
        Layer::Coast => {
            // Labels from coasts.toml, colours from the palette by id.
            let mut e: Vec<(String, [f32; 3])> = crate::coast::table()
                .types
                .iter()
                .filter_map(|t| pal().coast.iter().find(|(id, _)| *id == t.id).map(|(_, c)| sw(&t.label, *c)))
                .collect();
            e.push(sw("inland", pal().colour.coast_land));
            e.push(sw("open sea", pal().colour.coast_sea));
            Legend { title: "COAST", scales: Vec::new(), swatches: e, note: "" }
        }
        Layer::Plates => Legend {
            title: "PLATES",
            scales: Vec::new(),
            swatches: vec![
                sw("spreading", pal().boundary.spreading),
                sw("subduction", pal().boundary.subduction),
                sw("collision", pal().boundary.collision),
                sw("island arc", pal().boundary.island_arc),
            ],
            note: "one hue per plate; ocean floor darker",
        },
        Layer::Life => Legend {
            title: "LIFE",
            scales: Vec::new(),
            swatches: vec![sw("lifeless land", pal().colour.lifeless_land), sw("lifeless sea", pal().colour.lifeless_sea)],
            note: "one hue per lineage: the most abundant there, on land and at sea apart; brighter = denser",
        },
    }
}
