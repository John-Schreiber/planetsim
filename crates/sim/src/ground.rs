//! What the ground is made of at each global cell, derived from the
//! world (docs/deprecated/globe-surface-texture.md §2; rock-to-ground phase 6's sim
//! half). Nothing here is stored: the snapshot format doesn't change, and
//! the plates and climate don't read it.
//!
//! The [`Composition`] constructors here ([`Composition::of_rock`],
//! [`Composition::of_regolith`], [`Composition::mix`]) name and colour the
//! ground; [`setting_at`] names each cell's geological setting.

use crate::dmath::DetMath;
use crate::noise::smoothstep;
use sim_detail::geology::{Composition, Grain, Setting, core_materials};
use sim_detail::tables::MaterialId;
use crate::tectonics::Boundary;
use crate::world::World;

/// Fractions of (clay, sand, coarse) a rock's grain gives, as a coarseness
/// 0 (clay) … 1 (scree).
fn coarseness(g: Grain) -> f64 {
    let [_, sand, coarse] = g.fractions();
    0.4 * sand + coarse
}

/// The ground at one cell: what shows at the surface, and the controls for
/// the shader's terrain recipe (word D in the cell record).
#[derive(Clone, Copy, Debug, Default)]
pub struct CellGround {
    /// The surface: bedrock where bare, regolith over it where covered.
    pub comp: Composition,
    /// Regolith cover, 0 (bare rock) … 1.
    pub cover: f64,
    /// Wetness, 0–1, from rain and lakes.
    pub wetness: f64,
    /// Grain, 0 (clay) … 1 (scree).
    pub grain: f64,
    /// Ridged relief, 0–1: mountain belts.
    pub ridge: f64,
    /// High-frequency roughness, 0–1: bare rock and coarse grain.
    pub rockiness: f64,
    /// Age of the relief, 0 (rising now) … 1 (long quiet): how much
    /// hillslope diffusion has rounded it. A proxy from uplift, not a
    /// recorded history.
    pub age: f64,
    /// Fluvial dissection, 0–1: rain × slope.
    pub erosion: f64,
    /// Leaching, 0–1: how much rain beyond what the ground holds has washed
    /// out of it. The same measure soil fertility loses nutrients to
    /// (`World::update_fertility`), so colour and fertility agree.
    pub leaching: f64,
}

/// Steepest slope from leaf `c` to a neighbour, m/m (over the sample
/// distance).
pub fn slope(world: &World, c: usize) -> f64 {
    let r = world.params.radius_m;
    let sea = world.params.sea_level_m;
    let e = world.elevation()[c].max(sea);
    world
        .space
        .neighbours(c)
        .iter()
        .map(|nb| (e - world.elevation()[nb.leaf as usize].max(sea)).abs() / (nb.dist * r).max(1.0))
        .fold(0.0, f64::max)
}

/// Bedrock at `c`: reads the exposed rock from the particle rock column at
/// `subgrid_depth_m(c)` with rest-frame narrow bodies (0e E2 §4.1), falling
/// back to setting-based proportions only when particles are not yet seeded.
pub(crate) fn bedrock_parts(world: &World, c: usize, setting: Setting) -> Vec<(MaterialId, f64)> {
    if !world.plates.particles.is_empty() {
        return vec![(world.exposed_rock(c).material, 1.0)];
    }
    let m = core_materials();
    let t = &world.crust;
    match setting {
        Setting::Volcanic => vec![(m.tilted_basalt, 1.0)],
        Setting::Orogen => {
            // Sutures carry slivers of ocean floor (ophiolite).
            let suture = t.boundary[c] == Boundary::Collision
                || world.space.adjacent(c).any(|j| t.boundary[j] == Boundary::Collision);
            let mafic = if suture { 0.3 } else { 0.0 };
            vec![(m.schist, 0.6), (m.granite, 0.4), (m.tilted_basalt, mafic)]
        }
        Setting::Platform => {
            // Stripped deep → the basement shows; filled → young mud and
            // sand; otherwise the strata, red beds and shale.
            let load = world.surface_load()[c];
            let stripped = smoothstep(200.0, 2500.0, -load);
            let filled = smoothstep(50.0, 800.0, load);
            // Warm low ground near the sea: carbonate platforms.
            let above = world.elevation()[c] - world.params.sea_level_m;
            let warm = smoothstep(16.0, 24.0, world.climate.temperature_c[c]) * (1.0 - smoothstep(100.0, 600.0, above));
            let strata = (1.0 - stripped) * (1.0 - filled);
            vec![
                (m.cap_limestone, strata * (0.25 + 0.5 * warm)),
                (m.massive_limestone, strata * 0.6 * warm),
                (m.cross_sandstone, strata * 0.3),
                (m.red_shale, strata * 0.25),
                (m.interbeds, strata * 0.2),
                (m.mudstone, filled * 0.6),
                (m.basal_sandstone, filled * 0.4),
                (m.schist, stripped * 0.5),
                (m.granite, stripped * 0.5),
            ]
        }
        // Faulted ground (docs/deprecated/tectonic-landforms.md B2). `setting_at`
        // doesn't return these yet; the focus patch picks them by regime.
        Setting::Rift => vec![(m.tilted_basalt, 0.5), (m.cap_limestone, 0.2), (m.red_shale, 0.15), (m.evaporite, 0.05), (m.granite, 0.1)],
        Setting::BasinRange => vec![(m.alluvium, 0.55), (m.evaporite, 0.1), (m.cap_limestone, 0.15), (m.massive_limestone, 0.1), (m.granite, 0.1)],
        Setting::FoldThrust => vec![(m.cap_limestone, 0.2), (m.cross_sandstone, 0.2), (m.red_shale, 0.2), (m.massive_limestone, 0.15), (m.schist, 0.25)],
        Setting::Transform => vec![(m.tilted_sandstone, 0.3), (m.red_shale, 0.25), (m.schist, 0.3), (m.interbeds, 0.15)],
    }
}

/// Bedrock at `c`: a weighted mix of `materials.toml` entries by setting.
pub(crate) fn bedrock(world: &World, c: usize, setting: Setting) -> (Composition, Grain, f64) {
    let parts = bedrock_parts(world, c, setting);
    let comp = Composition::mix(&parts.iter().map(|&(r, w)| (Composition::of_rock(r), w)).collect::<Vec<_>>());
    let total: f64 = parts.iter().map(|p| p.1).sum::<f64>().max(1e-12);
    let grain = parts.iter().map(|&(r, w)| w * coarseness(r.props().grain)).sum::<f64>() / total;
    // Diffusivity (how fast its hills round off), relative to granite.
    let d = parts.iter().map(|&(r, w)| w * r.props().d).sum::<f64>() / total;
    let g = if grain > 0.75 { Grain::Scree } else if grain > 0.45 { Grain::Grit } else if grain > 0.2 { Grain::Sand } else { Grain::Clay };
    (comp, g, d / core_materials().granite.props().d)
}

/// What the parent rock at cell `c` gives its soil to feed life, relative
/// to a granite (about 1): phosphorus, plus the weatherable minerals that
/// release bases (mafic minerals first, then carbonate and feldspar).
/// Basalt about 2, granite and schist about 1, limestone about 0.75,
/// quartz sandstone about 0.4. Soil fertility scales its weathering term
/// by this (`World::update_fertility`), so young volcanic soils are rich
/// and old sandstone and laterite country is poor.
pub fn parent_nutrients(world: &World, c: usize) -> f64 {
    let (rock, _, _) = bedrock(world, c, setting_at(world, c));
    nutrients_of(&rock)
}

/// [`parent_nutrients`] where the cell's bedrock is the one exposed material
/// (as it is once the plates have particles): the same sum on the same
/// composition.
pub(crate) fn parent_nutrients_of(rock: MaterialId) -> f64 {
    nutrients_of(&Composition::mix(&[(Composition::of_rock(rock), 1.0)]))
}

fn nutrients_of(rock: &Composition) -> f64 {
    0.3 + 1.4 * rock.p + 0.6 * (rock.mafic + 0.5 * rock.carbonate + 0.3 * rock.feldspar)
}

/// How readily the climate weathers bedrock into regolith, 0.55–1: warm
/// and wet ground chemically, arid ground mechanically (salt, heat);
/// `World::update_regolith` scales soil production by it.
pub fn weathering_factor(temp_c: f64, rain_m_yr: f64) -> f64 {
    let wet_rain = smoothstep(0.2, 2.5, rain_m_yr);
    let arid = 1.0 - smoothstep(0.1, 0.5, rain_m_yr);
    let weathering = smoothstep(0.0, 28.0, temp_c) * wet_rain;
    0.55 + 0.45 * weathering.max(arid)
}

/// The ground at cell `c`.
pub fn cell_ground(world: &World, c: usize) -> CellGround {
    cell_ground_in(world, c, None, None).0
}

/// [`cell_ground`] with the bedrock's composition given (the drawn blend of
/// [`ground_cells_blended`]); grain and diffusivity stay those of the cell's own rock. Also the colours (sRGB, 0–255)
/// the same ground would have over each of the `pair` of rocks: soil, climate and cover as here, only the rock differs.
fn cell_ground_in(
    world: &World,
    c: usize,
    rock_override: Option<Composition>,
    pair: Option<[Composition; 2]>,
) -> (CellGround, Option<[[f64; 3]; 2]>) {
    let setting = setting_at(world, c);
    let (mut rock, rock_grain, kappa) = bedrock(world, c, setting);
    if let Some(r) = rock_override {
        rock = r;
    }
    let cl = &world.climate;
    let temp = cl.temperature_c[c];
    let rain = cl.precip_m_yr[c];
    let sea = world.params.sea_level_m;
    let above = world.elevation()[c] - sea;
    let s = slope(world, c);
    let steep = smoothstep(0.004, 0.03, s);
    let wet_rain = smoothstep(0.2, 2.5, rain);
    let arid = 1.0 - smoothstep(0.1, 0.5, rain);
    // Chemical weathering: warm and wet.
    let weathering = smoothstep(0.0, 28.0, temp) * wet_rain;
    let cold = 1.0 - smoothstep(-8.0, 4.0, temp);
    let lake = world.flow.lake_fraction[c].clamp(0.0, 1.0);
    let basin = (world.flow.filled[c] - world.elevation()[c]) > world.params.lake_min_depth_m;

    // Regolith fractions: read stored `core:regolith_mix_*` (0c row 16) when
    // present, blending with local steepness scree and falling back to
    // climate-derived fractions if uninitialised.
    let (mut clay, mut sand, mut coarse, mut salt) = {
        let h = crate::fields::h();
        let sc = world.fields.values(h.regolith_mix_clay)[c];
        let ss = world.fields.values(h.regolith_mix_sand)[c];
        let sg = world.fields.values(h.regolith_mix_coarse)[c];
        let sa = world.fields.values(h.regolith_mix_salt)[c];
        let stored_sum = sc + ss + sg + sa;
        if world.regolith()[c] > 0.0 && stored_sum > 1e-6 {
            let mut cl = sc / stored_sum;
            let mut sn = ss / stored_sum;
            let mut co = sg / stored_sum + 0.35 * steep + 0.15 * coarseness(rock_grain);
            let mut sl = sa / stored_sum;
            if basin && sl < 0.05 {
                sl += (1.0 - lake) * arid.max(0.3) * 0.25;
            }
            let tot = (cl + sn + co + sl).max(1e-9);
            (cl, sn, co, sl) = (cl / tot, sn / tot, co / tot, sl / tot);
            (cl, sn, co, sl)
        } else {
            let cl = 0.15 + 0.85 * weathering;
            let sn = 0.1 + 0.9 * arid * (1.0 - steep);
            let co = 0.1 + steep + 0.5 * cold + 0.3 * coarseness(rock_grain);
            let sl = if basin { (1.0 - lake) * arid.max(0.3) } else { 0.0 };
            let tot = (cl + sn + co + sl).max(1e-9);
            (cl / tot, sn / tot, co / tot, sl / tot)
        }
    };
    let _ = (&mut clay, &mut sand, &mut coarse, &mut salt);
    // Cold ground weathers mechanically (frost, till), not chemically.
    let reg_w = weathering * (1.0 - cold);
    // Organic carbon: dark soils under plants and in wet ground; peat from
    // W's real `wetland_fraction` and `peat_m` stocks when present, falling
    // back to the legacy climate-only estimate otherwise.
    let plants = cl.vegetation[c].clamp(0.0, 1.0);
    let (wetland, peat) = if world.wetland_fraction.len() == world.space.len()
        && world.peat_m.len() == world.space.len()
        && world.time_yr > 0.0
    {
        let wf = world.wetland_fraction[c].clamp(0.0, 1.0);
        let pm = world.peat_m[c].max(0.0);
        (wf, (1.0 - (-pm / 1.5).exp_d()).clamp(0.0, 1.0))
    } else {
        let p = smoothstep(-15.0, 0.0, temp)
            * (1.0 - smoothstep(2.0, 10.0, temp))
            * wet_rain.max(lake)
            * (1.0 - steep);
        (0.0, p)
    };
    let wetness = wet_rain.max(lake).max(wetland);
    // Leaching: rain beyond what the ground holds washes out the bases.
    // - Warm: laterite. Feldspar, mafic minerals and carbonate go;
    //   kaolinite clay and iron oxides stay, deep red.
    // - Cool: podzol. Iron and clay wash down out of a bleached, quartz-grey
    //   top.
    // - Waterlogged flat ground: gley. Iron is reduced, grey-green.
    let gc = &world.params.geochem;
    let leaching = 1.0 - (-gc.fertility_leaching * (rain - gc.leaching_threshold_m_yr.get()).max(0.0)).exp_d();
    let warmth = smoothstep(12.0, 24.0, temp);
    let laterite = leaching * warmth;
    let podzol = leaching * (1.0 - warmth) * (1.0 - cold);
    // Gley needs standing water (lakes, mires), not just rain: rainforest
    // soils drain and stay red.
    let gley = lake.max(wetland).max(peat) * (1.0 - steep);
    // The soil this ground makes of a rock.
    let soil_of = |rock: &Composition| {
        let mut regolith = Composition::of_regolith(rock, [clay, sand, coarse, salt], reg_w);
        regolith.corg =
            (regolith.corg + 0.25 * plants * (0.5 + 0.5 * wetness) + 0.5 * peat).min(1.0);
        let lost = regolith.feldspar * laterite
            + regolith.mafic * laterite
            + regolith.carbonate * leaching;
        regolith.feldspar *= 1.0 - laterite;
        regolith.mafic *= 1.0 - laterite;
        regolith.carbonate *= 1.0 - leaching;
        regolith.clay += 0.8 * lost * warmth;
        let washed = regolith.clay * 0.5 * podzol;
        regolith.clay -= washed;
        regolith.quartz += washed + 0.2 * lost * (1.0 - warmth);
        regolith.fe = ((regolith.fe + 0.4 * laterite).min(1.0)) * (1.0 - 0.7 * podzol);
        regolith.ox += (1.0 - regolith.ox) * laterite;
        regolith.p *= 1.0 - leaching;
        regolith.ox *= 1.0 - 0.8 * gley;
        regolith.normalised()
    };

    // Cover: from the regolith stock (`core:regolith`), ~63 % at the
    // production depth.
    let depth = world.params.regolith_depth_m.max(1e-9);
    let cover = (1.0 - (-world.regolith()[c] / depth).exp_d()).clamp(0.0, 1.0);
    let over = |rock: &Composition| {
        let mut comp = Composition::mix(&[(*rock, 1.0 - cover), (soil_of(rock), cover)]);
        // Blends of values at 1 can land a rounding step above it.
        for v in [&mut comp.fe, &mut comp.ox, &mut comp.corg, &mut comp.p] {
            *v = v.clamp(0.0, 1.0);
        }
        comp
    };
    let comp = over(&rock);
    let pair = pair.map(|p| p.map(|r| over(&r).colour()));
    let grain = (cover * (0.4 * sand + coarse) + (1.0 - cover) * 1.0).clamp(0.0, 1.0);

    // Terrain recipe controls.
    let ridge = match setting {
        Setting::Orogen => 1.0,
        Setting::Volcanic => 0.3,
        Setting::Platform => 0.0,
        Setting::Rift => 0.4,
        Setting::BasinRange => 0.6,
        Setting::FoldThrust => 0.9,
        Setting::Transform => 0.3,
    } * smoothstep(0.0, 600.0, above);
    let rockiness = ((1.0 - cover) * 0.7 + 0.3 * grain).clamp(0.0, 1.0);
    // Age: quiet ground (low uplift) rounds off; soft rock faster.
    let quiet = 1.0 - smoothstep(1e-4, 2e-3, world.uplift()[c].abs());
    let age = (quiet * (0.5 + 0.5 * (kappa / 10.0).min(1.0))).clamp(0.0, 1.0);
    let erosion = (wet_rain * smoothstep(0.002, 0.02, s)).clamp(0.0, 1.0);

    (
        CellGround {
            comp,
            cover,
            wetness,
            grain,
            ridge,
            rockiness,
            age,
            erosion,
            leaching,
        },
        pair,
    )
}

/// Every land cell's ground, in parallel; sea cells get the default (all
/// zero) until something draws the sea bed.
pub fn ground_cells(world: &World) -> Vec<CellGround> {
    ground_cells_blended(world, &BedrockBlend::OFF)
}

/// How the drawn bedrock colour is softened (the look only: the sim, soil
/// fertility, climate and [`describe`] keep the single rock of each cell).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BedrockBlend {
    /// Mix each land cell's bedrock with its land neighbours within this
    /// many km (weight falling smoothly to 0 at the radius). 0: no mixing.
    /// In km, not rings, so fine and coarse parts of the adaptive grid match.
    pub radius_km: f64,
    /// Width of the ramp at each rock threshold (granite pluton, quartzite
    /// ridge), in field units (the fields run 0–1). 0: hard edge.
    pub softness: f64,
}

impl BedrockBlend {
    /// The single rock of each cell, as the sim has it.
    pub const OFF: BedrockBlend = BedrockBlend { radius_km: 0.0, softness: 0.0 };
}

/// The two rocks that meet around a cell, for drawing them apart: every rock within the blend's reach, in two groups,
/// those darker and those lighter than their mean.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RockPair {
    /// The light group's part of the blend, 0–1 (the dark group has the rest).
    pub light_share: f64,
    /// The colour (sRGB, 0–255) of this cell's ground over the dark group and over the light one.
    pub colours: [[f64; 3]; 2],
}

/// [`ground_cells`] with the bedrock colour softened (see [`BedrockBlend`]):
/// each cell's rock becomes shares across the thresholds, then the shares of
/// the land cells around it are mixed by distance. Regolith, plants, snow,
/// lakes and the coast keep their own edges, and land never mixes with sea.
/// Deterministic (the mix order is the neighbour order).
pub fn ground_cells_blended(world: &World, blend: &BedrockBlend) -> Vec<CellGround> {
    ground_cells_drawn(world, blend).0
}

/// [`ground_cells_blended`], and for each cell where rocks meet the two that do (no pairs at all without a blend
/// radius: then each cell has one rock).
pub fn ground_cells_drawn(
    world: &World,
    blend: &BedrockBlend,
) -> (Vec<CellGround>, Vec<Option<RockPair>>) {
    use rayon::prelude::*;
    let sea = world.params.sea_level_m;
    let n = world.space.len();
    let land: Vec<bool> = world.elevation().iter().map(|&h| h > sea).collect();
    if blend.radius_km <= 0.0 && blend.softness <= 0.0 {
        let cells = (0..n)
            .into_par_iter()
            .map(|c| {
                if land[c] {
                    cell_ground(world, c)
                } else {
                    CellGround::default()
                }
            })
            .collect();
        return (cells, vec![None; n]);
    }
    // Each land cell's own rock, as a soft mix of compositions, and how light it is.
    let own: Vec<(Composition, f64)> = (0..n)
        .into_par_iter()
        .map(|c| {
            if !land[c] {
                return Default::default();
            }
            let rock = if world.plates.particles.is_empty() {
                bedrock(world, c, setting_at(world, c)).0
            } else {
                let shares = world.exposed_rock_shares(c, blend.softness);
                Composition::mix(
                    &shares
                        .iter()
                        .map(|&(r, w)| (Composition::of_rock(r), w))
                        .collect::<Vec<_>>(),
                )
            };
            (rock, rock.colour().iter().sum::<f64>() / 3.0)
        })
        .collect();
    let radius_rad = blend.radius_km * 1000.0 / world.params.radius_m;
    (0..n)
        .into_par_iter()
        .map(|c| {
            if !land[c] {
                return (CellGround::default(), None);
            }
            if radius_rad <= 0.0 {
                return (cell_ground_in(world, c, Some(own[c].0), None).0, None);
            }
            let (rock, split) = mix_near(world, &land, &own, c, radius_rad);
            let (ground, colours) = cell_ground_in(world, c, Some(rock), split.map(|s| s.1));
            (
                ground,
                split
                    .zip(colours)
                    .map(|((light_share, _), colours)| RockPair {
                        light_share,
                        colours,
                    }),
            )
        })
        .unzip()
}

/// What [`mix_near`] reuses from cell to cell on a thread, so it neither allocates nor searches.
#[derive(Default)]
struct Near {
    /// Per cell, the last search that met it.
    met: Vec<u32>,
    search: u32,
    found: Vec<u32>,
    parts: Vec<(Composition, f64)>,
    lights: Vec<(Composition, f64)>,
    light: Vec<f64>,
}

/// Rocks closer in lightness than this (sRGB steps, 0–255) are drawn as one.
const SAME_ROCK: f64 = 4.0;

/// The weighted mean of the compositions of land cells within `radius_rad`
/// of `c` (reached through land neighbours), weight `(1 - (d/R)²)²`, `c`
/// itself weight 1; and, unless they are all alike, the light rocks' share of it
/// with the means of the dark and of the light ones.
fn mix_near(
    world: &World,
    land: &[bool],
    own: &[(Composition, f64)],
    c: usize,
    radius_rad: f64,
) -> (Composition, Option<(f64, [Composition; 2])>) {
    thread_local!(static NEAR: std::cell::RefCell<Near> = std::cell::RefCell::default());
    NEAR.with_borrow_mut(|near| {
        let Near {
            met,
            search,
            found,
            parts,
            lights,
            light,
        } = near;
        if met.len() != land.len() || *search == u32::MAX {
            met.clear();
            met.resize(land.len(), 0);
            *search = 0;
        }
        *search += 1;
        let here = world.space.sample_pos(c);
        met[c] = *search;
        found.clear();
        found.push(c as u32);
        parts.clear();
        parts.push((own[c].0, 1.0));
        light.clear();
        light.push(own[c].1);
        let per_r2 = 1.0 / (radius_rad * radius_rad);
        let mut i = 0;
        while i < found.len() {
            let at = found[i] as usize;
            i += 1;
            for nb in world.space.neighbours(at) {
                let j = nb.leaf as usize;
                if met[j] == *search || !land[j] {
                    continue;
                }
                met[j] = *search;
                let p = world.space.sample_pos(j);
                let chord2 = (0..3)
                    .map(|k| (p[k] - here[k]) * (p[k] - here[k]))
                    .sum::<f64>();
                // The arc squared from the chord squared: one part in 10^6 off at 1000 km on an Earth.
                let t2 = chord2 * (1.0 + chord2 / 12.0) * per_r2;
                if t2 >= 1.0 {
                    continue;
                }
                found.push(nb.leaf);
                parts.push((own[j].0, (1.0 - t2) * (1.0 - t2)));
                light.push(own[j].1);
            }
        }
        let (lo, hi) = light.iter().fold((f64::MAX, f64::MIN), |(lo, hi), &l| (lo.min(l), hi.max(l)));
        if hi - lo < SAME_ROCK {
            return (Composition::mix(parts), None);
        }
        let total: f64 = parts.iter().map(|p| p.1).sum();
        let middle = parts.iter().zip(&*light).map(|(p, l)| p.1 * l).sum::<f64>() / total;
        // Each rock goes into one group's mean, and the two means into the whole, so this costs one mix, not three.
        lights.clear();
        let mut k = 0;
        parts.retain(|p| {
            k += 1;
            let dark = light[k - 1] <= middle;
            if !dark {
                lights.push(*p);
            }
            dark
        });
        let share = lights.iter().map(|p| p.1).sum::<f64>() / total;
        let pair = [Composition::mix(parts), Composition::mix(lights)];
        (Composition::mix(&[(pair[0], 1.0 - share), (pair[1], share)]), Some((share, pair)))
    })
}

/// The four packed words per cell for the globe shader (0–1 each):
///
/// | word | contents |
/// |------|----------|
/// | A    | quartz, feldspar, clay, carbonate |
/// | B    | mafic, evaporite, fe, ox |
/// | C    | corg, regolith cover, wetness, grain |
/// | D    | ridge, rockiness, age, erosion |
pub fn ground_words(g: &CellGround) -> [[f32; 4]; 4] {
    let c = &g.comp;
    let f = |v: [f64; 4]| v.map(|x| x.clamp(0.0, 1.0) as f32);
    [
        f([c.quartz, c.feldspar, c.clay, c.carbonate]),
        f([c.mafic, c.evaporite, c.fe, c.ox]),
        f([c.corg, g.cover, g.wetness, g.grain]),
        f([g.ridge, g.rockiness, g.age, g.erosion]),
    ]
}

/// A rock's plain name, as a geologist would say it in passing (`data/materials.toml`).
fn rock_name(r: MaterialId) -> &'static str {
    r.label()
}

/// The ground at land cell `c` in a few words, from the same derivation
/// the globe colours it by: "red laterite over basalt", "quartz sand over
/// sandstone", "bare schist", "salt crust". For the inspect panel (and the
/// patch, which names its ground the same way).
pub fn describe(world: &World, c: usize) -> String {
    let g = cell_ground(world, c);
    let setting = setting_at(world, c);
    let parts = bedrock_parts(world, c, setting);
    let rock = parts.iter().copied().max_by(|a, b| a.1.total_cmp(&b.1)).map_or("rock", |(r, _)| rock_name(r));
    let m = &g.comp;
    let temp = world.climate.temperature_c[c];
    let lake = world.flow.lake_fraction[c].clamp(0.0, 1.0);
    // Under ice (the globe draws it white), say so.
    if world.ice_covered(c) {
        return format!("ice over {rock}");
    }
    if m.evaporite > 0.3 {
        return "salt crust".to_string();
    }
    if g.cover < 0.35 {
        return if g.grain > 0.7 { format!("{rock} scree") } else { format!("bare {rock}") };
    }
    let peat_m = world.peat_m.get(c).copied().unwrap_or(0.0);
    let wetland = world.wetland_fraction.get(c).copied().unwrap_or(0.0).clamp(0.0, 1.0);
    let soil = if peat_m > 0.35 || (m.corg > 0.45 && g.wetness > 0.5 && temp < 10.0) {
        "peat"
    } else if lake.max(wetland) > 0.3 && m.ox < 0.3 {
        "grey gley"
    } else if g.leaching > 0.25 && temp > 18.0 {
        "red laterite"
    } else if g.leaching > 0.25 {
        "bleached podzol"
    } else if temp < -2.0 && g.grain > 0.5 {
        "stony till"
    } else if m.quartz > 0.5 && g.wetness < 0.2 {
        "quartz sand"
    } else if m.corg > 0.3 {
        "dark loam"
    } else if m.clay > 0.45 {
        if m.fe * m.ox > 0.4 { "red clay" } else { "clay" }
    } else if g.grain > 0.6 {
        "gravel"
    } else if m.fe * m.ox > 0.45 {
        "red-brown soil"
    } else {
        "pale soil"
    };
    format!("{soil} over {rock}")
}

/// The kind of ground at global cell `c`: volcanic on ocean crust or near a
/// mantle plume, a mountain belt at a converging boundary or on thick
/// crust, otherwise a stable platform.
pub fn setting_at(world: &crate::world::World, c: usize) -> sim_detail::geology::Setting {
    use sim_detail::geology::Setting;
    use crate::tectonics::Boundary;
    let t = &world.crust;
    let p = world.space.sample_pos(c);
    let near_plume = world.plates.plumes.iter().any(|pl| crate::geom::dot(pl.pos, p) > (600e3 / world.params.radius_m).cos_d());
    if !t.continental[c] || near_plume {
        return Setting::Volcanic;
    }
    let converging = |i: usize| matches!(t.boundary[i], Boundary::Collision | Boundary::Subduction | Boundary::IslandArc);
    if converging(c) || world.space.adjacent(c).any(converging) || t.tectonic_m[c] > 45_000.0 {
        return Setting::Orogen;
    }
    Setting::Platform
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn regolith_fractions_sum_to_one() {
        for id in sim_detail::tables::materials::REQUIRED_CORE_MATERIALS {
            let r = MaterialId::of(id);
            let p = Composition::of_rock(r);
            for w in [0.0, 0.5, 1.0] {
                let c = Composition::of_regolith(&p, [0.3, 0.3, 0.3, 0.1], w);
                let s = c.quartz + c.feldspar + c.clay + c.carbonate + c.mafic + c.evaporite;
                assert!((s - 1.0).abs() < 0.05, "{id} w {w}: minerals sum to {s}");
            }
        }
    }

    #[test]
    fn mix_is_a_weighted_mean() {
        let m = core_materials();
        let a = Composition::of_rock(m.tilted_basalt);
        let b = Composition::of_rock(m.cross_sandstone);
        let mix = Composition::mix(&[(a, 1.0), (b, 3.0)]);
        assert!((mix.mafic - (0.25 * a.mafic + 0.75 * b.mafic)).abs() < 1e-12);
        assert!((mix.quartz - (0.25 * a.quartz + 0.75 * b.quartz)).abs() < 1e-12);
    }
}
