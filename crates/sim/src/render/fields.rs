//! GPU/viewer field packers and mesh-to-region sampling caches.

use std::f64::consts::PI;

use rayon::prelude::*;

use crate::dmath::DetMath;
use crate::mesh::{Mesh, from_lon_lat};
use crate::noise::smoothstep;
use crate::world::World;

use super::colors::lineage_hue;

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

/// Map each terrain cell's nearest life-region index (cached per mesh-level pair).
pub fn map_nearest_regions<T>(world: &World, mut f: impl FnMut(usize) -> T) -> Vec<T> {
    region_samples(world).iter().map(|s| f(s.nearest())).collect()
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

/// Shader coast weights per cell: `[sand, rock, mud, ice]` (0–1).
pub fn coast_weights(world: &World) -> Vec<[f32; 4]> {
    let n = world.mesh.len();
    if world.coast.scores.len() != n {
        return vec![[0.0; 4]; n];
    }
    (0..n).map(|i| world.coast.layer_weights(i)).collect()
}

/// Per-cell climate for the globe's weather and waves:
/// `[wind_east, wind_north (m/s), precipitation (m/yr), temperature (°C)]`.
pub fn climate_cells(world: &World) -> Vec<[f32; 4]> {
    let c = &world.climate;
    (0..c.wind.len())
        .map(|i| {
            [
                c.wind[i][0] as f32,
                c.wind[i][1] as f32,
                c.precip_m_yr.get(i).copied().unwrap_or(0.0) as f32,
                c.temperature_c.get(i).copied().unwrap_or(0.0) as f32,
            ]
        })
        .collect()
}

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
