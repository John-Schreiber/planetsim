//! What the ground is made of at each global cell, derived from the
//! world (docs/globe-surface-texture.md §2; rock-to-ground phase 6's sim
//! half). Nothing here is stored: the snapshot format doesn't change, and
//! the plates and climate don't read it.
//!
//! The [`Composition`] constructors here ([`Composition::of_rock`],
//! [`Composition::of_regolith`], [`Composition::mix`]) are shared with the
//! focus patch, so globe and patch name and colour the ground alike.

use crate::dmath::DetMath;
use crate::noise::smoothstep;
use crate::patch::{Composition, Grain, Rock, Setting};
use crate::tectonics::Boundary;
use crate::world::World;

impl Composition {
    /// Fresh rock, from `data/rocks.toml`.
    pub fn of_rock(rock: Rock) -> Composition {
        rock.props().comp
    }

    /// Weighted blend, weights normalised (fractions and tints alike).
    pub fn mix(parts: &[(Composition, f64)]) -> Composition {
        let total: f64 = parts.iter().map(|p| p.1.max(0.0)).sum::<f64>().max(1e-12);
        let mut out = Composition::default();
        for &(c, w) in parts {
            let w = w.max(0.0) / total;
            out.quartz += w * c.quartz;
            out.feldspar += w * c.feldspar;
            out.clay += w * c.clay;
            out.carbonate += w * c.carbonate;
            out.mafic += w * c.mafic;
            out.evaporite += w * c.evaporite;
            out.fe += w * c.fe;
            out.ox += w * c.ox;
            out.corg += w * c.corg;
            out.p += w * c.p;
        }
        // Normalised weights can sum a hair over 1: keep the 0–1 tints in range.
        for t in [&mut out.fe, &mut out.ox, &mut out.corg, &mut out.p] {
            *t = t.clamp(0.0, 1.0);
        }
        out
    }

    /// Regolith weathered from `parent`, sorted into fractions of clay,
    /// sand, coarse and salt (as `RegMix` keeps them; they sum to 1), after
    /// `weathering` 0 (fresh, cold or dry) … 1 (humid tropics).
    ///
    /// - The clay fraction is the parent's feldspar and mafic minerals
    ///   turned to clay, its iron oxidised as weathering goes on (laterite).
    /// - The sand fraction keeps the parent's quartz; feldspar survives in
    ///   it only while weathering is weak.
    /// - The coarse fraction is broken parent rock.
    /// - Salt is evaporite.
    pub fn of_regolith(parent: &Composition, fractions: [f64; 4], weathering: f64) -> Composition {
        let w = weathering.clamp(0.0, 1.0);
        let [clay, sand, coarse, salt] = fractions.map(|f| f.max(0.0));
        let fines = Composition {
            clay: 1.0,
            fe: (parent.fe + 0.3 * w).min(1.0),
            ox: parent.ox + (1.0 - parent.ox) * w,
            corg: parent.corg * 0.5,
            p: parent.p * (1.0 - 0.5 * w),
            ..Composition::default()
        };
        // Sand: quartz, plus feldspar and dark grains while weathering is weak.
        let keep = 1.0 - w;
        let grains = Composition {
            quartz: parent.quartz + 0.05,
            feldspar: parent.feldspar * keep,
            mafic: parent.mafic * keep * keep,
            carbonate: parent.carbonate * keep,
            fe: parent.fe * (0.5 + 0.5 * w),
            ox: parent.ox + (1.0 - parent.ox) * 0.7 * w,
            p: parent.p * 0.5,
            ..Composition::default()
        };
        let grains = Composition::mix(&[(grains, 1.0)]).normalised();
        let evaporite = Composition { evaporite: 1.0, ..Composition::default() };
        Composition::mix(&[(fines, clay), (grains, sand), (*parent, coarse), (evaporite, salt)])
    }

    /// The same composition with its mineral fractions scaled to sum to 1.
    pub fn normalised(mut self) -> Composition {
        let s = self.quartz + self.feldspar + self.clay + self.carbonate + self.mafic + self.evaporite;
        if s > 1e-12 {
            for f in [&mut self.quartz, &mut self.feldspar, &mut self.clay, &mut self.carbonate, &mut self.mafic, &mut self.evaporite] {
                *f /= s;
            }
        }
        self
    }
}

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

/// Steepest slope from cell `c` to a neighbour, m/m.
pub fn slope(world: &World, c: usize) -> f64 {
    let p = world.mesh.pos[c];
    let r = world.params.radius_m;
    let e = world.elevation[c].max(world.params.sea_level_m);
    let mut s = 0.0f64;
    for &j in world.mesh.neighbors(c) {
        let j = j as usize;
        let q = world.mesh.pos[j];
        let d = ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2) + (p[2] - q[2]).powi(2)).sqrt() * r;
        let ej = world.elevation[j].max(world.params.sea_level_m);
        s = s.max((e - ej).abs() / d.max(1.0));
    }
    s
}

/// Bedrock at `c`: the `rocks.toml` entries by setting, with weights.
pub(crate) fn bedrock_parts(world: &World, c: usize, setting: Setting) -> Vec<(Rock, f64)> {
    let t = &world.plates;
    match setting {
        Setting::Volcanic => vec![(Rock::TiltedBasalt, 1.0)],
        Setting::Orogen => {
            // Sutures carry slivers of ocean floor (ophiolite).
            let suture = t.boundary[c] == Boundary::Collision
                || world.mesh.neighbors(c).iter().any(|&j| t.boundary[j as usize] == Boundary::Collision);
            let mafic = if suture { 0.3 } else { 0.0 };
            vec![(Rock::Schist, 0.6), (Rock::Granite, 0.4), (Rock::TiltedBasalt, mafic)]
        }
        Setting::Platform => {
            // Stripped deep → the basement shows; filled → young mud and
            // sand; otherwise the strata, red beds and shale.
            let load = world.surface_load[c];
            let stripped = smoothstep(200.0, 2500.0, -load);
            let filled = smoothstep(50.0, 800.0, load);
            // Warm low ground near the sea: carbonate platforms.
            let above = world.elevation[c] - world.params.sea_level_m;
            let warm = smoothstep(16.0, 24.0, world.climate.temperature_c[c]) * (1.0 - smoothstep(100.0, 600.0, above));
            let strata = (1.0 - stripped) * (1.0 - filled);
            vec![
                (Rock::CapLimestone, strata * (0.25 + 0.5 * warm)),
                (Rock::MassiveLimestone, strata * 0.6 * warm),
                (Rock::CrossSandstone, strata * 0.3),
                (Rock::RedShale, strata * 0.25),
                (Rock::Interbeds, strata * 0.2),
                (Rock::Mudstone, filled * 0.6),
                (Rock::BasalSandstone, filled * 0.4),
                (Rock::Schist, stripped * 0.5),
                (Rock::Granite, stripped * 0.5),
            ]
        }
        // Faulted ground (docs/tectonic-landforms.md B2). `setting_at`
        // doesn't return these yet; the focus patch picks them by regime.
        Setting::Rift => vec![(Rock::TiltedBasalt, 0.5), (Rock::CapLimestone, 0.2), (Rock::RedShale, 0.15), (Rock::Evaporite, 0.05), (Rock::Granite, 0.1)],
        Setting::BasinRange => vec![(Rock::Alluvium, 0.55), (Rock::Evaporite, 0.1), (Rock::CapLimestone, 0.15), (Rock::MassiveLimestone, 0.1), (Rock::Granite, 0.1)],
        Setting::FoldThrust => vec![(Rock::CapLimestone, 0.2), (Rock::CrossSandstone, 0.2), (Rock::RedShale, 0.2), (Rock::MassiveLimestone, 0.15), (Rock::Schist, 0.25)],
        Setting::Transform => vec![(Rock::TiltedSandstone, 0.3), (Rock::RedShale, 0.25), (Rock::Schist, 0.3), (Rock::Interbeds, 0.15)],
    }
}

/// Bedrock at `c`: a weighted mix of `rocks.toml` entries by setting.
pub(crate) fn bedrock(world: &World, c: usize, setting: Setting) -> (Composition, Grain, f64) {
    let parts = bedrock_parts(world, c, setting);
    let comp = Composition::mix(&parts.iter().map(|&(r, w)| (Composition::of_rock(r), w)).collect::<Vec<_>>());
    let total: f64 = parts.iter().map(|p| p.1).sum::<f64>().max(1e-12);
    let grain = parts.iter().map(|&(r, w)| w * coarseness(r.props().grain)).sum::<f64>() / total;
    // Diffusivity (how fast its hills round off), relative to granite.
    let d = parts.iter().map(|&(r, w)| w * r.props().d).sum::<f64>() / total;
    let g = if grain > 0.75 { Grain::Scree } else if grain > 0.45 { Grain::Grit } else if grain > 0.2 { Grain::Sand } else { Grain::Clay };
    (comp, g, d / Rock::Granite.props().d)
}

/// What the parent rock at cell `c` gives its soil to feed life, relative
/// to a granite (about 1): phosphorus, plus the weatherable minerals that
/// release bases (mafic minerals first, then carbonate and feldspar).
/// Basalt about 2, granite and schist about 1, limestone about 0.75,
/// quartz sandstone about 0.4. Soil fertility scales its weathering term
/// by this (`World::update_fertility`), so young volcanic soils are rich
/// and old sandstone and laterite country is poor.
pub fn parent_nutrients(world: &World, c: usize) -> f64 {
    let (rock, _, _) = bedrock(world, c, crate::patch::landscape::setting_at(world, c));
    0.3 + 1.4 * rock.p + 0.6 * (rock.mafic + 0.5 * rock.carbonate + 0.3 * rock.feldspar)
}

/// The ground at cell `c`.
pub fn cell_ground(world: &World, c: usize) -> CellGround {
    let setting = crate::patch::landscape::setting_at(world, c);
    let (rock, rock_grain, kappa) = bedrock(world, c, setting);
    let cl = &world.climate;
    let temp = cl.temperature_c[c];
    let rain = cl.precip_m_yr[c];
    let sea = world.params.sea_level_m;
    let above = world.elevation[c] - sea;
    let s = slope(world, c);
    let steep = smoothstep(0.004, 0.03, s);
    let wet_rain = smoothstep(0.2, 2.5, rain);
    let arid = 1.0 - smoothstep(0.1, 0.5, rain);
    // Chemical weathering: warm and wet.
    let weathering = smoothstep(0.0, 28.0, temp) * wet_rain;
    let cold = 1.0 - smoothstep(-8.0, 4.0, temp);
    let lake = world.flow.lake_fraction[c].clamp(0.0, 1.0);
    let basin = (world.flow.filled[c] - world.elevation[c]) > world.params.lake_min_depth_m;

    // Regolith fractions: clay from weathering, sand where arid, coarse on
    // steep or cold ground, salt in closed dry basins.
    let mut clay = 0.15 + 0.85 * weathering;
    let mut sand = 0.1 + 0.9 * arid * (1.0 - steep);
    let mut coarse = 0.1 + steep + 0.5 * cold + 0.3 * coarseness(rock_grain);
    let mut salt = if basin { (1.0 - lake) * arid.max(0.3) } else { 0.0 };
    let total = clay + sand + coarse + salt;
    (clay, sand, coarse, salt) = (clay / total, sand / total, coarse / total, salt / total);
    // Cold ground weathers mechanically (frost, till), not chemically.
    let reg_w = weathering * (1.0 - cold);
    let mut regolith = Composition::of_regolith(&rock, [clay, sand, coarse, salt], reg_w);

    // Organic carbon: dark soils under plants and in wet ground; peat where
    // it is cold, wet and flat.
    let wetness = wet_rain.max(lake);
    let plants = cl.vegetation[c].clamp(0.0, 1.0);
    let peat = smoothstep(-15.0, 0.0, temp) * (1.0 - smoothstep(2.0, 10.0, temp)) * wetness * (1.0 - steep);
    regolith.corg = (regolith.corg + 0.25 * plants * (0.5 + 0.5 * wetness) + 0.5 * peat).min(1.0);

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
    let lost = regolith.feldspar * laterite + regolith.mafic * laterite + regolith.carbonate * leaching;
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
    // Gley needs standing water (lakes, mires), not just rain: rainforest
    // soils drain and stay red.
    let gley = lake.max(peat) * (1.0 - steep);
    regolith.ox *= 1.0 - 0.8 * gley;
    let regolith = regolith.normalised();

    // Cover: thin on steep or high ground, full where gentle.
    let alpine = smoothstep(2500.0, 4500.0, above);
    let cover = ((1.0 - 0.9 * steep) * (1.0 - 0.7 * alpine) * (0.55 + 0.45 * (weathering.max(arid)))).clamp(0.0, 1.0);
    let mut comp = Composition::mix(&[(rock, 1.0 - cover), (regolith, cover)]);
    // Blends of values at 1 can land a rounding step above it.
    for v in [&mut comp.fe, &mut comp.ox, &mut comp.corg, &mut comp.p] {
        *v = v.clamp(0.0, 1.0);
    }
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
    let quiet = 1.0 - smoothstep(1e-4, 2e-3, world.uplift[c].abs());
    let age = (quiet * (0.5 + 0.5 * (kappa / 10.0).min(1.0))).clamp(0.0, 1.0);
    let erosion = (wet_rain * smoothstep(0.002, 0.02, s)).clamp(0.0, 1.0);

    CellGround { comp, cover, wetness, grain, ridge, rockiness, age, erosion, leaching }
}

/// Every land cell's ground, in parallel; sea cells get the default (all
/// zero) until something draws the sea bed.
pub fn ground_cells(world: &World) -> Vec<CellGround> {
    use rayon::prelude::*;
    let sea = world.params.sea_level_m;
    (0..world.mesh.len())
        .into_par_iter()
        .map(|c| if world.elevation[c] > sea { cell_ground(world, c) } else { CellGround::default() })
        .collect()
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

/// A rock's plain name, as a geologist would say it in passing.
fn rock_name(r: Rock) -> &'static str {
    match r {
        Rock::CapLimestone | Rock::MassiveLimestone => "limestone",
        Rock::CrossSandstone | Rock::BasalSandstone | Rock::TiltedSandstone => "sandstone",
        Rock::RedShale => "red shale",
        Rock::Interbeds => "shale and siltstone",
        Rock::Mudstone => "mudstone",
        Rock::GreenShale => "green shale",
        Rock::TiltedBasalt => "basalt",
        Rock::Schist => "schist",
        Rock::Granite => "granite",
        Rock::Alluvium => "alluvium",
        Rock::Evaporite => "evaporite",
    }
}

/// The ground at land cell `c` in a few words, from the same derivation
/// the globe colours it by: "red laterite over basalt", "quartz sand over
/// sandstone", "bare schist", "salt crust". For the inspect panel (and the
/// patch, which names its ground the same way).
pub fn describe(world: &World, c: usize) -> String {
    let g = cell_ground(world, c);
    let setting = crate::patch::landscape::setting_at(world, c);
    let parts = bedrock_parts(world, c, setting);
    let rock = parts.iter().copied().max_by(|a, b| a.1.total_cmp(&b.1)).map_or("rock", |(r, _)| rock_name(r));
    let m = &g.comp;
    let temp = world.climate.temperature_c[c];
    let lake = world.flow.lake_fraction[c].clamp(0.0, 1.0);
    // Under ice (the globe draws it white), say so.
    if temp < world.params.climate.ice_temp_c {
        return format!("ice over {rock}");
    }
    if m.evaporite > 0.3 {
        return "salt crust".to_string();
    }
    if g.cover < 0.35 {
        return if g.grain > 0.7 { format!("{rock} scree") } else { format!("bare {rock}") };
    }
    let soil = if m.corg > 0.45 && g.wetness > 0.5 && temp < 10.0 {
        "peat"
    } else if lake > 0.3 && m.ox < 0.3 {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn regolith_fractions_sum_to_one() {
        for r in Rock::ALL {
            let p = Composition::of_rock(r);
            for w in [0.0, 0.5, 1.0] {
                let c = Composition::of_regolith(&p, [0.3, 0.3, 0.3, 0.1], w);
                let s = c.quartz + c.feldspar + c.clay + c.carbonate + c.mafic + c.evaporite;
                assert!((s - 1.0).abs() < 0.05, "{r:?} w {w}: minerals sum to {s}");
            }
        }
    }

    #[test]
    fn mix_is_a_weighted_mean() {
        let a = Composition::of_rock(Rock::TiltedBasalt);
        let b = Composition::of_rock(Rock::CrossSandstone);
        let m = Composition::mix(&[(a, 1.0), (b, 3.0)]);
        assert!((m.mafic - (0.25 * a.mafic + 0.75 * b.mafic)).abs() < 1e-12);
        assert!((m.quartz - (0.25 * a.quartz + 0.75 * b.quartz)).abs() < 1e-12);
    }
}
