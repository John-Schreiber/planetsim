//! Per-cell and per-pixel colour mapping for all map layers.

use rayon::prelude::*;

use crate::dmath::DetMath;
use crate::noise::smoothstep;
use crate::world::World;

use super::fields::region_samples;
use super::{Layer, pal};

/// Per region, the colour of the dominant land and sea lineage scaled by
/// density: `(on_land, at_sea)`.
pub(super) type LifePalette = (Vec<[f64; 3]>, Vec<[f64; 3]>);

pub(super) fn life_palette(world: &World) -> LifePalette {
    use crate::evolution::Habitat;
    let life = &world.life;
    let n = life.space.len();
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
            return if h == 1 { pal().colour.lifeless_land } else { pal().colour.lifeless_sea };
        }
        let hue = lineage_hue(life.lineages[li].node);
        let room = if h == 1 { life.env[r].land } else { 1.0 - life.env[r].land };
        let density = total[r][h] / room.max(0.05);
        let k = 0.25 + 0.75 * (1.0 - (-2.0 * density).exp_d());
        let dark = if h == 1 { pal().colour.lifeless_land } else { pal().colour.lifeless_sea };
        mix(dark, hue, k)
    };
    ((0..n).map(|r| colour(r, 1)).collect(), (0..n).map(|r| colour(r, 0)).collect())
}

/// Colour of each land plant lineage: its kind, shifted by its pigment, with
/// a touch of its own hue so neighbouring species show as patches.
fn plant_colour(l: &crate::evolution::Lineage) -> [f64; 3] {
    use crate::evolution::innov::{LIGNIN, ROOTS};
    use crate::traits::bit;
    let base = if l.innov & bit(LIGNIN) != 0 {
        pal().plants.forest
    } else if l.innov & bit(ROOTS) != 0 {
        pal().plants.herbs
    } else {
        pal().plants.mats
    };
    let pigmented = if l.pigment < 0.0 { mix(base, pal().plants.dark, -l.pigment * 0.8) } else { mix(base, pal().plants.pale, l.pigment * 0.7) };
    mix(pigmented, lineage_hue(l.node), 0.12)
}

/// Land plant colour per cell from the plant lineages living there, or
/// `None` where there are none. Each life region takes the biomass-weighted
/// mix of its plant lineages' colours, and cells blend between the regions
/// around them, so colours change smoothly instead of in region-sized
/// patches.
pub(super) fn plant_colours(world: &World) -> Vec<Option<[f64; 3]>> {
    use crate::evolution::{Energy, Habitat};
    let life = &world.life;
    let n = life.space.len();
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
    (0..world.space.len())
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

/// Coast layer colour: the coast type on the shore, dim land and sea away
/// from it.
fn coast_color(world: &World, i: usize, land: bool) -> [f64; 3] {
    let kind = world.coast.kind.get(i).copied().unwrap_or(0);
    if kind == 0 {
        return if land { pal().colour.coast_land } else { pal().colour.coast_sea };
    }
    crate::coast::TYPES.iter().find(|&&t| t as u8 == kind).map_or(pal().coast[pal().coast.len() - 1].1, |&t| coast_rgb(t))
}

/// A coast type's colour: palette.toml's `[[coast]]` row with its id.
fn coast_rgb(t: crate::coast::CoastType) -> [f64; 3] {
    let id = t.id();
    pal().coast.iter().find(|(k, _)| k == id).map_or(pal().coast[pal().coast.len() - 1].1, |c| c.1)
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

fn fertility_color(world: &World, land: bool, soil: f64, sea: f64) -> [f64; 3] {
    let _ = world;
    if land { ramp(&pal().soil.stops, soil) } else { ramp(&pal().sea.stops, sea) }
}

type Ramp = [(f64, [f64; 3])];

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

pub(super) fn mix(a: [f64; 3], b: [f64; 3], t: f64) -> [f64; 3] {
    [0, 1, 2].map(|k| a[k] + (b[k] - a[k]) * t)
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

/// Inputs to [`layer_color_and_shade`]: either a single space cell or an
/// interpolated equirectangular pixel.
pub(super) struct ColorSample {
    pub(super) elev: f64,
    pub(super) temp_c: f64,
    /// Glacier ice thickness, m (`core:ice`).
    pub(super) ice_m: f64,
    pub(super) precip_m_yr: f64,
    pub(super) vegetation: f64,
    pub(super) basin_depth: f64,
    pub(super) lake_fraction: f64,
    pub(super) soil_fertility: f64,
    pub(super) sea_fertility: f64,
    pub(super) dry_rgb: [f64; 3],
    pub(super) plant_rgb: Option<[f64; 3]>,
    pub(super) cell: usize,
}

/// Shared per-cell / per-pixel colouring for both `cell_colors_with` and `equirect`.
/// Returns `(srgb_0_255, equirect_shade)`.
pub(super) fn layer_color_and_shade(
    world: &World,
    layer: Layer,
    s: &ColorSample,
    life_pal: Option<&LifePalette>,
    lambert: f64,
) -> ([f64; 3], f64) {
    use crate::tectonics::Boundary;
    let sea = world.params.sea_level_m;
    let ice_t = world.params.climate.ice_temp_c;
    let land = s.elev > sea;
    let land_shade = 0.45 + 0.75 * lambert;
    match layer {
        Layer::Terrain => {
            if !land {
                let col = if s.temp_c < ice_t { pal().colour.sea_ice } else { ramp(&pal().ocean.stops, sea - s.elev) };
                (col, 0.85 + 0.15 * lambert)
            } else if s.ice_m > world.params.ice.cover_m {
                (pal().colour.ice, land_shade)
            } else if s.basin_depth > world.params.lake_min_depth_m {
                (mix(pal().colour.salt, pal().colour.lake, s.lake_fraction.clamp(0.0, 1.0)), 1.0)
            } else {
                // Plants take the colour of the lineages living there; high
                // ground keeps its alpine tones.
                let alpine = ramp(&pal().land.stops, s.elev - sea);
                let green = match s.plant_rgb {
                    Some(p) => mix(p, alpine, smoothstep(1500.0, 3500.0, s.elev - sea)),
                    None => alpine,
                };
                // Snow and rock stay as they are above ~3 km.
                let t = s.vegetation.max(smoothstep(2800.0, 4000.0, s.elev - sea));
                (mix(s.dry_rgb, green, t), land_shade)
            }
        }
        Layer::Precipitation => {
            let col = ramp(&pal().precip.stops, s.precip_m_yr.max(1e-3).log10_d());
            if land { (col, land_shade) } else { (mix(col, [20.0, 25.0, 35.0], 0.45), 1.0) }
        }
        Layer::Temperature => {
            let col = ramp(&pal().temp.stops, s.temp_c);
            if land { (col, land_shade) } else { (mix(col, [20.0, 25.0, 35.0], 0.3), 1.0) }
        }
        Layer::Fertility => (fertility_color(world, land, s.soil_fertility, s.sea_fertility), if land { land_shade } else { 1.0 }),
        Layer::Coast => (coast_color(world, s.cell, land), if land { land_shade } else { 1.0 }),
        Layer::Life => {
            let (on_land, at_sea) = life_pal.expect("built for this layer");
            let r = world.life.owner[s.cell] as usize;
            if land { (on_land[r], land_shade) } else { (at_sea[r], 1.0) }
        }
        Layer::Plates => {
            let t = &world.crust;
            let c = s.cell;
            match t.boundary[c] {
                Boundary::Spreading => (pal().boundary.spreading, 1.0),
                Boundary::Subduction => (pal().boundary.subduction, 1.0),
                Boundary::Collision => (pal().boundary.collision, 1.0),
                Boundary::IslandArc => (pal().boundary.island_arc, 1.0),
                Boundary::Interior => {
                    let hue = plate_color(t.plate[c]);
                    let base = if t.continental[c] { hue } else { mix(hue, [15.0, 20.0, 35.0], 0.6) };
                    (base, if land { land_shade } else { 1.0 })
                }
            }
        }
    }
}

/// Colour of every cell for a layer, linear 0–1 RGB, without hillshade
/// (a 3D viewer lights the surface itself).
pub fn cell_colors(world: &World, layer: Layer) -> Vec<[f32; 3]> {
    let ground = if layer == Layer::Terrain { crate::ground::ground_cells(world) } else { Vec::new() };
    cell_colors_with(world, layer, &ground)
}

/// [`cell_colors`] with the ground already derived
/// ([`crate::ground::ground_cells`]; only read for [`Layer::Terrain`]).
pub fn cell_colors_with(
    world: &World,
    layer: Layer,
    ground: &[crate::ground::CellGround],
) -> Vec<[f32; 3]> {
    cell_colors_drawn(world, layer, ground, &[]).0
}

/// [`cell_colors_with`], and per cell the two rocks that meet there
/// ([`crate::ground::ground_cells_drawn`]) as the shader draws them: the
/// light rock's share, then how much lighter than the dark one the cell looks
/// over it, per channel, in linear light and parts of the cell's own colour.
/// Plants, ice and lakes cover that as they cover the rock. All zero where
/// one rock lies alone and on every layer but Terrain.
pub fn cell_colors_drawn(
    world: &World,
    layer: Layer,
    ground: &[crate::ground::CellGround],
    pairs: &[Option<crate::ground::RockPair>],
) -> (Vec<[f32; 3]>, Vec<[f32; 4]>) {
    use sim_detail::geology::to_linear;
    let c = &world.climate;
    let palette = if layer == Layer::Life { Some(life_palette(world)) } else { None };
    let plants = if layer == Layer::Terrain { Some(plant_colours(world)) } else { None };
    (0..world.space.len())
        .into_par_iter()
        .map(|i| {
            let e = world.elevation()[i];
            let colour = |dry_rgb: [f64; 3]| {
                let sample = ColorSample {
                    elev: e,
                    temp_c: c.temperature_c[i],
                    ice_m: world.ice()[i],
                    precip_m_yr: c.precip_m_yr[i],
                    vegetation: c.vegetation[i],
                    basin_depth: world.flow.filled[i] - e,
                    lake_fraction: world.flow.lake_fraction[i],
                    soil_fertility: world.soil_fertility()[i],
                    sea_fertility: world.sea_fertility()[i],
                    dry_rgb,
                    plant_rgb: plants.as_ref().and_then(|ps| ps[i]),
                    cell: i,
                };
                layer_color_and_shade(world, layer, &sample, palette.as_ref(), 1.0).0
            };
            let rgb = colour(if layer == Layer::Terrain {
                ground[i].comp.colour()
            } else {
                [0.0; 3]
            });
            let rocks = match pairs.get(i) {
                Some(Some(p)) if layer == Layer::Terrain => {
                    let [dark, light] = p.colours.map(|c| to_linear(colour(c)));
                    let mean = to_linear(rgb);
                    let step = [0, 1, 2].map(|k| ((light[k] - dark[k]) / mean[k].max(1e-3)) as f32);
                    [p.light_share as f32, step[0], step[1], step[2]]
                }
                _ => [0.0; 4],
            };
            (rgb.map(|x| (x / 255.0) as f32), rocks)
        })
        .unzip()
}
