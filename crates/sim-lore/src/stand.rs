//! Stands: how land life covers the ground, per life region, as forest,
//! savanna, grassland, crust or bare ground, and how each stand-forming
//! lineage looks (its habitus). See `docs/deprecated/procedural-vegetation.md`,
//! parts A2–A4.
//!
//! The habitus of a lineage comes from its raw traits, nudged by the words
//! of its [`Look`] through `data/habitus.toml`, so a *conica rubra* forest is
//! red and spiry. Stands are made by sessile land life whatever it is
//! (there are no kingdoms): producers on land that don't move. Wood-eaters
//! open gaps in the canopy.
//!
//! Everything here is visual: a pure function of the world's lineages,
//! their looks and the region climate, computed per life region (a few
//! thousand at most), never touching a simulation stream.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use sim::dmath::DetMath;
use sim::evolution::innov::*;
use sim::evolution::{Energy, Evolution, Habitat, Lineage, RegionEnv};
use sim::names::{self, Adj};
use sim::noise::smoothstep;
use sim::world::World;

use crate::look::{Look, Looks};

// ------------------------------------------------------------ the table

/// One word's nudges (`data/habitus.toml`, `[word]`).
#[derive(Clone, Debug, Default, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Nudge {
    pub height: Option<f64>,
    pub crown: Option<f64>,
    pub crown_size: Option<f64>,
    pub openness: Option<f64>,
    pub spacing: Option<f64>,
    pub clumping: Option<f64>,
    pub blade: Option<f64>,
    pub twist: Option<f64>,
    pub gloss: Option<f64>,
    pub rough: Option<f64>,
    pub contrast: Option<f64>,
    pub layer: Option<Layer>,
    pub motile: Option<bool>,
}

/// How a lexicon group maps to parameters (`[group.<name>]`).
#[derive(Clone, Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GroupRule {
    pub rule: Rule,
    /// For `scale` rules: the parameter at scale 0 and at scale 1.
    pub height: Option<[f64; 2]>,
    pub crown: Option<[f64; 2]>,
    pub crown_size: Option<[f64; 2]>,
    pub openness: Option<[f64; 2]>,
    pub spacing: Option<[f64; 2]>,
    pub clumping: Option<[f64; 2]>,
    pub blade: Option<[f64; 2]>,
    pub twist: Option<[f64; 2]>,
    pub gloss: Option<[f64; 2]>,
    pub rough: Option<[f64; 2]>,
    pub contrast: Option<[f64; 2]>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Rule {
    /// Words with a lexicon `scale` take the group's ranges.
    Scale,
    /// Words with a hue or a lightness scale set the crown colour.
    Colour,
    /// Every word needs an entry.
    Words,
    /// The group says nothing about looks.
    None,
}

#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HabitusFile {
    pub none: Vec<String>,
    pub group: BTreeMap<String, GroupRule>,
    pub word: BTreeMap<String, Nudge>,
}

/// The parsed table, with nudges indexed like the lexicon.
pub struct HabitusTable {
    pub file: HabitusFile,
    /// Per lexicon index: the word's entry.
    by_adj: Vec<Option<Nudge>>,
}

/// The habitus table, parsed once.
pub fn habitus_table() -> &'static HabitusTable {
    static TABLE: OnceLock<HabitusTable> = OnceLock::new();
    TABLE.get_or_init(|| {
        let file = parse_habitus(include_str!("../../sim/data/habitus.toml")).expect("data/habitus.toml parses");
        let by_adj = names::adjectives().iter().map(|a| file.word.get(&a.m).cloned()).collect();
        HabitusTable { file, by_adj }
    })
}

/// Parse a habitus table (the shipped one, or one the scripting layer
/// supplies later).
pub fn parse_habitus(text: &str) -> Result<HabitusFile, toml::de::Error> {
    toml::from_str(text)
}

impl HabitusTable {
    /// Whether the table says what lexicon word `a` does: an entry, the
    /// `none` list, or its group's rule. `Err` names what is missing.
    pub fn covers(&self, a: &Adj) -> Result<(), String> {
        if self.file.word.contains_key(&a.m) || self.file.none.contains(&a.m) {
            return Ok(());
        }
        let Some(g) = self.file.group.get(&a.group) else {
            return Err(format!("group {:?} has no [group.{}]", a.group, a.group));
        };
        let ok = match g.rule {
            Rule::None => true,
            Rule::Scale => a.scale.is_some(),
            Rule::Colour => a.hue.is_some() || a.scale.is_some(),
            Rule::Words => false,
        };
        if ok { Ok(()) } else { Err(format!("{} ({}) needs an entry or `none`", a.m, a.group)) }
    }
}

// -------------------------------------------------------------- habitus

/// Where in a stand a lineage grows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Layer {
    /// Crowns above the ground: woody lineages.
    Canopy = 0,
    /// Herbs, fronds, cushions, grass-like layers.
    Ground = 1,
    /// Drapes over the canopy.
    Climber = 2,
    /// Mats and crusts of single cells.
    Crust = 3,
}

/// How one stand-forming lineage looks from above (part A2). Colours are
/// sRGB, 0–1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Habitus {
    /// Tree-of-life node of the lineage.
    pub node: u32,
    pub layer: Layer,
    /// Stand height, m.
    pub height: f32,
    /// 0 spire, 0.5 round, 1 flat-topped.
    pub crown: f32,
    /// Crown diameter / height.
    pub crown_size: f32,
    pub openness: f32,
    /// Mean distance between crowns, in crown widths.
    pub spacing: f32,
    pub clumping: f32,
    pub blade: f32,
    pub twist: f32,
    pub gloss: f32,
    pub rough: f32,
    /// Crown colour.
    pub colour: [f32; 3],
    /// Underside and stem colour.
    pub colour2: [f32; 3],
}

impl Habitus {
    /// The record for a GPU table: ten floats, then the two colours as
    /// RGBA8 with the layer in the first colour's alpha (48 bytes).
    pub fn to_gpu(&self) -> [u32; 12] {
        let rgba = |c: [f32; 3], a: u8| {
            let q = |x: f32| (x.clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
            q(c[0]) | q(c[1]) << 8 | q(c[2]) << 16 | (a as u32) << 24
        };
        [
            self.height.to_bits(),
            self.crown.to_bits(),
            self.crown_size.to_bits(),
            self.openness.to_bits(),
            self.spacing.to_bits(),
            self.clumping.to_bits(),
            self.blade.to_bits(),
            self.twist.to_bits(),
            self.gloss.to_bits(),
            self.rough.to_bits(),
            rgba(self.colour, self.layer as u8),
            rgba(self.colour2, 255),
        ]
    }
}

/// A plant colour from `data/palette.toml` (shared with the maps'
/// `render::plant_colour`), as 0–1. Used when a lineage has no colour word.
fn plant(pick: fn(&sim::palette::Plants) -> [f64; 3]) -> [f64; 3] {
    pick(&sim::palette::get().plants).map(|c| c / 255.0)
}

fn mix(a: [f64; 3], b: [f64; 3], t: f64) -> [f64; 3] {
    let t = t.clamp(0.0, 1.0);
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

/// HSL to sRGB, hue in degrees.
fn hsl(h: f64, s: f64, l: f64) -> [f64; 3] {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let hp = h.rem_euclid(360.0) / 60.0;
    let x = c * (1.0 - (hp.rem_euclid(2.0) - 1.0).abs());
    let (r, g, b) = match hp as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c / 2.0;
    [r + m, g + m, b + m]
}

/// A small per-lineage offset in [-1, 1], from a hash of the node, so two
/// lineages with the same words still differ.
fn jitter(node: u32, salt: u64) -> f64 {
    let mut z = (node as u64 + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ salt;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^= z >> 31;
    (z >> 11) as f64 / (1u64 << 52) as f64 - 1.0
}

/// Whether `l` forms stands, and in which layer by its body (part A3),
/// before habit words move it.
fn base_layer(l: &Lineage) -> Option<Layer> {
    let producer = l.energy == Energy::Photo || l.energy == Energy::Chemo;
    if l.habitat != Habitat::Land || !producer || l.has(FLIGHT) {
        return None;
    }
    Some(if !l.has(MULTICELLULAR) {
        Layer::Crust
    } else if l.has(LIGNIN) {
        Layer::Canopy
    } else {
        Layer::Ground
    })
}

/// How much a stand-former shows for its biomass: many cells and roots
/// make a visible stand, single cells a thin crust.
fn presence(l: &Lineage) -> f64 {
    1.0 + l.has(MULTICELLULAR) as u32 as f64 + l.has(ROOTS) as u32 as f64
}

/// The habitus of `l` with look `look`, or `None` if it forms no stands
/// (it is not a sessile land producer, or a habit word says it moves).
pub fn habitus(l: &Lineage, look: &Look) -> Option<Habitus> {
    let table = habitus_table();
    let lex = names::adjectives();
    let mut layer = base_layer(l)?;
    let multi = l.has(MULTICELLULAR);
    let f = l.form;
    // Base from raw traits.
    let mut height = match layer {
        Layer::Canopy => 2.0 * 10f64.powf_d(0.3 * l.size),
        Layer::Ground | Layer::Climber => 0.3 * 10f64.powf_d(0.2 * l.size),
        Layer::Crust => 0.005,
    } * (1.0 + 0.15 * f[2].clamp(-1.0, 1.0));
    let mut crown = 0.5 - 0.15 * f[0] + 0.15 * f[2];
    let mut crown_size = 0.6 + 0.1 * f[2];
    let mut openness = 0.3 - 0.1 * f[1];
    let mut spacing = 1.1 + 0.5 * (1.0 / l.water_need.max(0.05)).ln_d();
    let mut clumping = 0.3 + 0.2 * (1.0 - l.dispersal).clamp(-1.0, 1.0);
    let mut blade = match layer {
        Layer::Crust => 0.05,
        _ => 0.5 + 0.25 * f[0],
    };
    let mut twist = 0.05;
    let mut gloss = 0.1 + if l.has(REFLECTIVE) { 0.4 } else { 0.0 } + 0.1 * l.pigment.max(0.0);
    let mut rough = 0.35 + 0.1 * f[1] + if l.has(HARD_PARTS) { 0.15 } else { 0.0 };
    let mut contrast = 0.25;
    let mut motile = false;
    let mut colour_word: Option<&Adj> = None;
    for a in look.words() {
        let i = lex.iter().position(|x| std::ptr::eq(x, a)).expect("lexicon word");
        if let Some(g) = table.file.group.get(&a.group) {
            match g.rule {
                Rule::Scale => {
                    if let Some(s) = a.scale {
                        let lin = |r: Option<[f64; 2]>, x: &mut f64| {
                            if let Some([lo, hi]) = r {
                                *x += lo + (hi - lo) * s;
                            }
                        };
                        if let Some([lo, hi]) = g.height {
                            height *= lo * (hi / lo).powf_d(s);
                        }
                        lin(g.crown, &mut crown);
                        lin(g.crown_size, &mut crown_size);
                        lin(g.openness, &mut openness);
                        lin(g.spacing, &mut spacing);
                        lin(g.clumping, &mut clumping);
                        lin(g.blade, &mut blade);
                        lin(g.twist, &mut twist);
                        lin(g.gloss, &mut gloss);
                        lin(g.rough, &mut rough);
                        lin(g.contrast, &mut contrast);
                    }
                }
                Rule::Colour => {
                    if a.hue.is_some() || a.scale.is_some() {
                        colour_word = Some(a);
                    }
                }
                Rule::Words | Rule::None => {}
            }
        }
        if let Some(n) = &table.by_adj[i] {
            let add = |v: Option<f64>, x: &mut f64| *x += v.unwrap_or(0.0);
            height *= n.height.unwrap_or(1.0);
            add(n.crown, &mut crown);
            add(n.crown_size, &mut crown_size);
            add(n.openness, &mut openness);
            add(n.spacing, &mut spacing);
            add(n.clumping, &mut clumping);
            add(n.blade, &mut blade);
            add(n.twist, &mut twist);
            add(n.gloss, &mut gloss);
            add(n.rough, &mut rough);
            add(n.contrast, &mut contrast);
            motile |= n.motile.unwrap_or(false);
            match n.layer {
                // Single cells stay a crust; only many-celled bodies climb.
                Some(Layer::Climber) if multi => layer = Layer::Climber,
                Some(to @ (Layer::Ground | Layer::Canopy)) if multi => layer = to,
                _ => {}
            }
        }
    }
    if motile {
        return None;
    }
    // Colour: the colour word wins; pigment sets lightness.
    let pig_light = (l.pigment + 1.0) * 0.5;
    let base = match layer {
        Layer::Canopy | Layer::Climber => plant(|p| p.forest),
        Layer::Ground => plant(|p| p.herbs),
        Layer::Crust => plant(|p| p.mats),
    };
    let colour = match colour_word {
        Some(a) => {
            let word_light = a.scale.unwrap_or(0.5);
            let light = 0.12 + 0.62 * (0.6 * word_light + 0.4 * pig_light);
            match a.hue {
                Some(h) => hsl(h + 6.0 * jitter(l.node, 1), 0.42 + 0.08 * jitter(l.node, 2), light),
                // A grey, white or black word: that lightness, a trace of green.
                None => mix(base, [light; 3], 0.8),
            }
        }
        None => {
            let pigmented =
                if l.pigment < 0.0 { mix(base, plant(|p| p.dark), -l.pigment * 0.8) } else { mix(base, plant(|p| p.pale), l.pigment * 0.7) };
            let h = hsl(360.0 * (0.5 + 0.5 * jitter(l.node, 3)), 0.4, 0.4);
            mix(pigmented, h, 0.08)
        }
    };
    let contrast = contrast.clamp(0.0, 0.8);
    let colour2 = match layer {
        Layer::Canopy | Layer::Climber => mix(colour.map(|c| c * (1.0 - contrast)), plant(|p| p.bark), 0.5),
        Layer::Ground => mix(colour.map(|c| c * (1.0 - 0.6 * contrast)), plant(|p| p.straw), 0.3),
        Layer::Crust => colour.map(|c| c * (1.0 - 0.5 * contrast)),
    };
    let max_height = match layer {
        Layer::Canopy => 90.0,
        Layer::Ground => 3.0,
        Layer::Climber => 40.0,
        Layer::Crust => 0.05,
    };
    let f32_of = |c: [f64; 3]| c.map(|x| x.clamp(0.0, 1.0) as f32);
    Some(Habitus {
        node: l.node,
        layer,
        height: height.clamp(0.001, max_height) as f32,
        crown: crown.clamp(0.0, 1.0) as f32,
        crown_size: crown_size.clamp(0.1, 2.0) as f32,
        openness: openness.clamp(0.0, 0.9) as f32,
        spacing: spacing.clamp(0.7, 6.0) as f32,
        clumping: clumping.clamp(0.0, 1.0) as f32,
        blade: blade.clamp(0.0, 1.0) as f32,
        twist: twist.clamp(0.0, 1.0) as f32,
        gloss: gloss.clamp(0.0, 1.0) as f32,
        rough: rough.clamp(0.0, 1.0) as f32,
        colour: f32_of(colour),
        colour2: f32_of(colour2),
    })
}

// --------------------------------------------------------------- stands

/// What covers a region's land.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum StandKind {
    /// No land in the region.
    #[default]
    Sea,
    /// Mostly under ice.
    Ice,
    /// No stand-formers, or too few to see.
    Bare,
    /// Single-celled mats and crusts only.
    Crust,
    /// A thin ground layer over bare soil.
    Sparse,
    /// A ground layer with few or no crowns.
    Grassland,
    /// Crowns in clumps over a ground layer.
    Savanna,
    /// Closed canopy.
    Forest,
}

/// One region's stand (part A4). Lineages are indices into
/// [`Stands::habitus`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stand {
    pub kind: StandKind,
    /// The top canopy lineage, by biomass.
    pub canopy: Option<u16>,
    /// The top ground-layer lineage (herbs or crust), by visible biomass.
    pub ground: Option<u16>,
    /// The top climber, if any.
    pub climber: Option<u16>,
    /// Producer cover on land, 0–1 (the simulation's `cover`).
    pub cover: f32,
    /// Share of the ground under crowns, 0–1.
    pub canopy_cover: f32,
    /// Share of the soil covered by the ground layer, 0–1.
    pub ground_cover: f32,
    /// Climbers' share of the stand-formers' biomass.
    pub climber_share: f32,
    /// Canopy opened by wood-eaters, 0–1.
    pub gap: f32,
}

/// Stands for every life region and the habitus of every stand-forming
/// land lineage.
#[derive(Clone, Debug, Default)]
pub struct Stands {
    /// One record per stand-forming lineage, in the order of
    /// `Evolution::lineages`.
    pub habitus: Vec<Habitus>,
    /// Per life region.
    pub regions: Vec<Stand>,
}

/// Closed forest from this share of ground under crowns.
pub const FOREST_CANOPY: f32 = 0.6;
/// Savanna (open woodland, crowns a few widths apart) from this share.
pub const SAVANNA_CANOPY: f32 = 0.08;

/// How far the climate lets crowns close over a region, 0–1, for a canopy
/// lineage with water need `water_need`: crowns thin out in dry country,
/// whatever the lineage tolerates, and in the cold.
pub fn canopy_climate(env: &RegionEnv, water_need: f64) -> f64 {
    let wet = smoothstep(0.15, 0.7, env.precip_m_yr / water_need.max(0.05)).min(smoothstep(0.05, 0.55, env.precip_m_yr));
    let warm = smoothstep(-8.0, 2.0, env.temp_c);
    let open = 1.0 - smoothstep(0.3, 0.7, env.ice);
    wet * warm * open
}

/// Region `r`'s stand from its stand-formers (`(habitus index, density)`),
/// wood-eater density, and producer cover.
fn region_stand(env: &RegionEnv, cover: f64, members: &[(usize, f64)], habitus: &[Habitus], water: &[f64], decayers: f64) -> Stand {
    if env.land < 0.02 {
        return Stand::default();
    }
    let cover = cover.clamp(0.0, 1.0);
    let mut s = Stand { cover: cover as f32, ..Stand::default() };
    if env.ice > 0.6 {
        s.kind = StandKind::Ice;
        return s;
    }
    // Top lineage per layer, by density (ties to the earlier lineage).
    let mut top: [Option<(usize, f64)>; 4] = [None; 4];
    let mut sum = [0.0f64; 4];
    for &(h, x) in members {
        let k = habitus[h].layer as usize;
        sum[k] += x;
        if top[k].is_none_or(|t| x > t.1) {
            top[k] = Some((h, x));
        }
    }
    // Climbers with nothing to climb sprawl over the ground instead.
    let climber = top[Layer::Climber as usize];
    if top[Layer::Canopy as usize].is_none()
        && let Some(c) = climber
        && top[Layer::Ground as usize].is_none_or(|g| c.1 > g.1)
    {
        top[Layer::Ground as usize] = Some(c);
    }
    if top[Layer::Canopy as usize].is_none() {
        sum[Layer::Ground as usize] += sum[Layer::Climber as usize];
        sum[Layer::Climber as usize] = 0.0;
        top[Layer::Climber as usize] = None;
    }
    let total: f64 = sum.iter().sum();
    if total <= 0.0 || cover < 0.03 {
        s.kind = StandKind::Bare;
        return s;
    }
    // The ground layer is herbs if there are any worth seeing, else crust.
    let ground = match (top[Layer::Ground as usize], top[Layer::Crust as usize]) {
        (Some(g), Some(c)) => Some(if g.1 >= 0.25 * c.1 { g } else { c }),
        (g, c) => g.or(c),
    };
    let woody = (sum[Layer::Canopy as usize] + 0.5 * sum[Layer::Climber as usize]) / total;
    let gap = 0.4 * (1.0 - (-2.0 * decayers / env.land.max(0.05)).exp_d());
    s.gap = gap as f32;
    s.climber_share = (sum[Layer::Climber as usize] / total) as f32;
    s.climber = top[Layer::Climber as usize].map(|t| t.0 as u16);
    s.ground = ground.map(|t| t.0 as u16);
    if let Some((c, _)) = top[Layer::Canopy as usize] {
        let h = &habitus[c];
        // Crowns can't stand closer than their spacing allows; dry country
        // and groves (clumping) open them further.
        let climate = canopy_climate(env, water[c]);
        let spacing = h.spacing as f64 * (1.0 + 0.8 * (1.0 - climate));
        let potential = (1.0 / (spacing * spacing)).min(1.0) * (1.0 - 0.25 * h.clumping as f64);
        let canopy = (cover * woody * 1.5).min(potential) * climate * (1.0 - gap);
        s.canopy = Some(c as u16);
        s.canopy_cover = canopy.clamp(0.0, 1.0) as f32;
    }
    s.ground_cover = if ground.is_some() { (cover * (1.0 - 0.5 * woody) * 1.5).clamp(0.0, 1.0) as f32 } else { 0.0 };
    let herbs = ground.is_some_and(|g| habitus[g.0].layer != Layer::Crust);
    s.kind = if s.canopy_cover >= FOREST_CANOPY {
        StandKind::Forest
    } else if s.canopy_cover >= SAVANNA_CANOPY {
        StandKind::Savanna
    } else if herbs && cover >= 0.15 {
        StandKind::Grassland
    } else if herbs || s.canopy.is_some() {
        StandKind::Sparse
    } else {
        StandKind::Crust
    };
    s
}

/// Extension methods for computing vegetation stands from [`Evolution`].
pub trait StandExt {
    /// The habitus of every stand-forming lineage and the stand of every
    /// life region. `looks` caches looks between calls.
    fn stands(&self, looks: &mut Looks) -> Stands;
}

impl StandExt for Evolution {
    fn stands(&self, looks: &mut Looks) -> Stands {
        let mut records = Vec::new();
        let mut water = Vec::new();
        let mut weight = Vec::new();
        let mut of_lineage = vec![None; self.lineages.len()];
        for (li, l) in self.lineages.iter().enumerate() {
            if base_layer(l).is_none() {
                continue;
            }
            let look = looks.get(self, l);
            if let Some(h) = habitus(l, &look) {
                of_lineage[li] = Some(records.len());
                records.push(h);
                water.push(l.water_need);
                weight.push(presence(l));
            }
        }
        let n = self.space.len();
        let mut members: Vec<Vec<(usize, f64)>> = vec![Vec::new(); n];
        let mut decayers = vec![0.0f64; n];
        for (li, l) in self.lineages.iter().enumerate() {
            let wood_eater = l.habitat == Habitat::Land && l.energy == Energy::Hetero && l.has(LIGNIN_DECAY) && !l.has(FLIGHT);
            for (r, &x) in l.pop.iter().enumerate() {
                if x <= 0.0 {
                    continue;
                }
                if let Some(h) = of_lineage[li] {
                    members[r].push((h, x as f64 * weight[h]));
                } else if wood_eater {
                    decayers[r] += x as f64;
                }
            }
        }
        let regions = (0..n)
            .map(|r| {
                let cover = self.cover.get(r).copied().unwrap_or(0.0);
                region_stand(&self.env[r], cover, &members[r], &records, &water, decayers[r])
            })
            .collect();
        Stands { habitus: records, regions }
    }
}

/// Stand ids per terrain cell, for a renderer: the stand of the region
/// nearest the cell (ids are categorical, so they are not blended).
/// Packed as canopy habitus index + 1 (12 bits, 0 = none), ground index + 1
/// (12 bits), and the share of ground under crowns (8 bits).
pub fn stand_cells(world: &World, stands: &Stands) -> Vec<u32> {
    sim::render::map_nearest_regions(world, |r| {
        let st = &stands.regions[r];
        let id = |x: Option<u16>| x.map_or(0, |i| (i as u32 + 1).min(0xfff));
        id(st.canopy) | id(st.ground) << 12 | ((st.canopy_cover.clamp(0.0, 1.0) * 255.0 + 0.5) as u32) << 24
    })
}

// ------------------------------------------------ plant order summaries

/// Default cap on land producer orders summarized per life region (plan D2).
pub const ORDERS_PER_SPOT: usize = 3;

/// Which 3D figure row (`roles.toml`) a stand-forming order maps to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PlantForm {
    Canopy,
    Shrub,
    Herb,
    Carpet,
}

impl PlantForm {
    /// The `[[figure]]` id in `crates/sim/data/roles.toml`.
    pub fn figure_id(self) -> &'static str {
        match self {
            PlantForm::Canopy => "canopy",
            PlantForm::Shrub => "shrub",
            PlantForm::Herb => "herb",
            PlantForm::Carpet => "carpet",
        }
    }

    /// True for low ground-layer forms (`herb`, `carpet`).
    pub fn is_low(self) -> bool {
        matches!(self, PlantForm::Herb | PlantForm::Carpet)
    }
}

/// Map a lineage's [`Habitus`] layer and height to its 3D plant figure form.
/// Crusts are ground-cover mats and return `None` (no 3D mesh).
pub fn habitus_form(h: &Habitus) -> Option<PlantForm> {
    match h.layer {
        Layer::Canopy => {
            if h.height >= 3.0 {
                Some(PlantForm::Canopy)
            } else {
                Some(PlantForm::Shrub)
            }
        }
        Layer::Ground => {
            if h.height >= 1.0 {
                Some(PlantForm::Shrub)
            } else if h.blade < 0.3 && h.height <= 0.4 {
                Some(PlantForm::Carpet)
            } else {
                Some(PlantForm::Herb)
            }
        }
        Layer::Climber => Some(PlantForm::Herb),
        Layer::Crust => None,
    }
}

/// Read-only summary of one land producer order for 3D plant rendering.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlantOrderSummary {
    pub order_id: u32,
    /// Normalized share of the region's summarized producer orders (sums to 1).
    pub share: f32,
    pub form: PlantForm,
    pub height_m: f32,
    pub crown: f32,
    pub crown_size: f32,
    pub openness: f32,
    pub clumping: f32,
    pub blade: f32,
    pub twist: f32,
    pub rough: f32,
    pub rgb: [f32; 3],
    pub rgb2: [f32; 3],
    /// Dominant lineage carries flowers, fruit or spores marks (`bodies.toml`).
    pub has_flowers: bool,
    /// Dominant lineage carries thorns or spines marks (`bodies.toml`).
    pub has_thorns: bool,
    /// Dominant lineage carries needles or cones marks (`bodies.toml`).
    pub has_needles: bool,
}

impl PlantOrderSummary {
    /// Convert habitus parameters into `sim_detail::figure_mesh` inputs.
    pub fn inputs(&self) -> BTreeMap<String, f64> {
        let height_m = match self.form {
            PlantForm::Canopy => (self.height_m as f64).clamp(3.0, 35.0),
            PlantForm::Shrub => (self.height_m as f64).clamp(0.6, 3.5),
            PlantForm::Herb => (self.height_m as f64).clamp(0.08, 1.2),
            PlantForm::Carpet => (self.height_m as f64).clamp(0.04, 0.35),
        };
        let mut m = BTreeMap::new();
        m.insert("height_m".into(), height_m);
        m.insert("crown".into(), (self.crown as f64).clamp(0.0, 1.0));
        m.insert("crown_size".into(), (self.crown_size as f64).clamp(0.1, 2.0));
        m.insert("openness".into(), (self.openness as f64).clamp(0.0, 1.0));
        m.insert("clumping".into(), (self.clumping as f64).clamp(0.0, 1.0));
        m.insert("blade".into(), (self.blade as f64).clamp(0.0, 1.0));
        m.insert("twist".into(), (self.twist as f64).clamp(0.0, 1.0));
        m.insert("rough".into(), (self.rough as f64).clamp(0.0, 1.0));
        m.insert("u".into(), 0.5);
        let f = |b: bool| if b { 1.0 } else { 0.0 };
        m.insert("trait:flowers".into(), f(self.has_flowers));
        m.insert("trait:fruit".into(), f(self.has_flowers));
        m.insert("trait:spores".into(), f(self.has_flowers));
        m.insert("trait:thorns".into(), f(self.has_thorns));
        m.insert("trait:spines".into(), f(self.has_thorns));
        m.insert("trait:needles".into(), f(self.has_needles));
        m.insert("trait:cones".into(), f(self.has_needles));
        m
    }
}

/// Top land producer order summaries per life region, plus the nearest life
/// region index for each terrain cell.
#[derive(Clone, Debug, Default)]
pub struct PlantOrders {
    /// Per life region: up to `orders_per_spot` orders sorted by biomass descending.
    pub regions: Vec<Vec<PlantOrderSummary>>,
    /// Per life region: biomass-weighted average sRGB colour of crust/mat orders
    /// (`Layer::Crust`), which spawn no 3D meshes and only tint the ground cover.
    pub mat_rgb: Vec<Option<[f32; 3]>>,
    /// Per terrain cell: nearest life region index.
    pub cell_region: Vec<u32>,
}

impl PlantOrders {
    /// Summarized producer orders at terrain cell `cell_i`, if any.
    pub fn for_cell(&self, cell_i: usize) -> &[PlantOrderSummary] {
        let Some(&r) = self.cell_region.get(cell_i) else { return &[] };
        self.regions.get(r as usize).map(Vec::as_slice).unwrap_or(&[])
    }

    /// Weighted average sRGB colour of crust/mat orders at terrain cell `cell_i`, if any.
    pub fn mat_rgb_for_cell(&self, cell_i: usize) -> Option<[f32; 3]> {
        let Some(&r) = self.cell_region.get(cell_i) else { return None };
        self.mat_rgb.get(r as usize).copied().flatten()
    }

    /// Share-weighted average sRGB lineage colour for terrain cell `cell_i`,
    /// falling back to crust/mat order colour when no 3D producer orders grow there.
    pub fn average_rgb_for_cell(&self, cell_i: usize) -> Option<[f32; 3]> {
        average_order_rgb(self.for_cell(cell_i)).or_else(|| self.mat_rgb_for_cell(cell_i))
    }
}

/// Share-weighted average colour of `orders`, or `None` if empty or total share is zero.
pub fn average_order_rgb(orders: &[PlantOrderSummary]) -> Option<[f32; 3]> {
    let mut sum = [0.0f64; 3];
    let mut total = 0.0f64;
    for o in orders {
        let w = (o.share as f64).max(0.0);
        if w <= 0.0 {
            continue;
        }
        total += w;
        sum[0] += w * (o.rgb[0] as f64).clamp(0.0, 1.0);
        sum[1] += w * (o.rgb[1] as f64).clamp(0.0, 1.0);
        sum[2] += w * (o.rgb[2] as f64).clamp(0.0, 1.0);
    }
    if total <= 0.0 {
        return None;
    }
    Some([(sum[0] / total) as f32, (sum[1] / total) as f32, (sum[2] / total) as f32])
}

/// Build read-only 3D plant order summaries for every life region in `world`.
/// Does not modify simulation state or touch any RNG stream.
pub fn plant_orders(world: &World, looks: &mut Looks, orders_per_spot: usize) -> PlantOrders {
    let life = &world.life;
    let n = life.space.len();
    if orders_per_spot == 0 || n == 0 {
        return PlantOrders::default();
    }
    // Aggregate per (region, order_id): total weighted biomass and dominant lineage's habitus.
    #[derive(Clone, Copy)]
    struct Acc {
        total: f64,
        best_pop: f64,
        habitus: Habitus,
        form: PlantForm,
        has_flowers: bool,
        has_thorns: bool,
        has_needles: bool,
    }
    let mut per_region: Vec<BTreeMap<u32, Acc>> = vec![BTreeMap::new(); n];
    // Crust/mat orders (`Layer::Crust`) have no 3D mesh; accumulate weighted sRGB colour per region.
    let mut mat_per_region: Vec<Option<(f64, [f64; 3])>> = vec![None; n];
    for (li, l) in life.lineages.iter().enumerate() {
        if base_layer(l).is_none() {
            continue;
        }
        let look = looks.get(life, l);
        let Some(h) = habitus(l, &look) else { continue };
        let w = presence(l);
        let Some(form) = habitus_form(&h) else {
            for (r, &pop) in l.pop.iter().enumerate() {
                if pop <= 0.0 || r >= n {
                    continue;
                }
                let x = pop as f64 * w;
                let acc = mat_per_region[r].get_or_insert((0.0, [0.0f64; 3]));
                acc.0 += x;
                acc.1[0] += x * (h.colour[0] as f64).clamp(0.0, 1.0);
                acc.1[1] += x * (h.colour[1] as f64).clamp(0.0, 1.0);
                acc.1[2] += x * (h.colour[2] as f64).clamp(0.0, 1.0);
            }
            continue;
        };
        let order_id = life.order_of(li);
        let chosen = life.choose_body(l, life.plate_seeds(l).1);
        let marks = life.marks_for(l, chosen.plan);
        let has_flowers = marks.iter().any(|&m| matches!(m, "flowers" | "fruit" | "spores"));
        let has_thorns = marks.iter().any(|&m| matches!(m, "thorns" | "spines"));
        let has_needles = marks.iter().any(|&m| matches!(m, "needles" | "cones"));
        for (r, &pop) in l.pop.iter().enumerate() {
            if pop <= 0.0 || r >= n {
                continue;
            }
            let x = pop as f64 * w;
            let entry = per_region[r].entry(order_id).or_insert(Acc {
                total: 0.0,
                best_pop: -1.0,
                habitus: h,
                form,
                has_flowers,
                has_thorns,
                has_needles,
            });
            entry.total += x;
            if x > entry.best_pop {
                entry.best_pop = x;
                entry.habitus = h;
                entry.form = form;
                entry.has_flowers = has_flowers;
                entry.has_thorns = has_thorns;
                entry.has_needles = has_needles;
            }
        }
    }
    let regions: Vec<Vec<PlantOrderSummary>> = per_region
        .into_iter()
        .map(|map| {
            let mut items: Vec<(u32, Acc)> = map.into_iter().collect();
            items.sort_by(|a, b| b.1.total.total_cmp(&a.1.total).then_with(|| a.0.cmp(&b.0)));
            items.truncate(orders_per_spot);
            let sum: f64 = items.iter().map(|(_, a)| a.total).sum();
            if sum <= 0.0 {
                return Vec::new();
            }
            items
                .into_iter()
                .map(|(order_id, a)| {
                    let h = a.habitus;
                    PlantOrderSummary {
                        order_id,
                        share: (a.total / sum) as f32,
                        form: a.form,
                        height_m: h.height,
                        crown: h.crown,
                        crown_size: h.crown_size,
                        openness: h.openness,
                        clumping: h.clumping,
                        blade: h.blade,
                        twist: h.twist,
                        rough: h.rough,
                        rgb: h.colour,
                        rgb2: h.colour2,
                        has_flowers: a.has_flowers,
                        has_thorns: a.has_thorns,
                        has_needles: a.has_needles,
                    }
                })
                .collect()
        })
        .collect();
    let mat_rgb: Vec<Option<[f32; 3]>> = mat_per_region
        .into_iter()
        .map(|acc| {
            let (sum, rgb) = acc?;
            if sum <= 0.0 {
                return None;
            }
            Some([(rgb[0] / sum) as f32, (rgb[1] / sum) as f32, (rgb[2] / sum) as f32])
        })
        .collect();
    let cell_region = sim::render::map_nearest_regions(world, |r| r as u32);
    PlantOrders { regions, mat_rgb, cell_region }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim::traits::bit;
    use sim::{Params, World};

    use crate::look::LookExt;

    fn world() -> World {
        let mut w = World::new(5, 3, Params::default());
        for _ in 0..40 {
            w.step(1e5);
        }
        w
    }

    /// A many-celled land producer with `innov` added, from the world's
    /// first lineage (so its other traits are real ones).
    fn producer(w: &World, innov: sim::traits::Mask, node: u32) -> Lineage {
        let mut l = w.life.lineages[0].clone();
        l.node = node;
        l.name = "Testus testus".into();
        l.habitat = Habitat::Land;
        l.energy = Energy::Photo;
        l.innov |= bit(MULTICELLULAR) | innov;
        l.size = 2.5;
        l.water_need = 1.0;
        l.dispersal = 1.0;
        l.pigment = 0.0;
        l.form = [0.0; 4];
        l
    }

    fn idx(word: &str) -> Option<u16> {
        names::adjectives().iter().position(|a| a.m == word).map(|i| i as u16)
    }

    fn look(words: &[&str]) -> Look {
        let mut k = Look::default();
        for w in words {
            let i = idx(w).unwrap_or_else(|| panic!("{w} in lexicon"));
            match names::adjectives()[i as usize].group.as_str() {
                "size" => k.size = Some(i),
                "texture" => k.texture = Some(i),
                "shape" => k.shape = Some(i),
                "colour" => k.colour = Some(i),
                "habit" => k.habit = Some(i),
                _ => k.epithet = Some(i),
            }
        }
        k
    }

    #[test]
    fn words_shape_the_habitus() {
        let w = world();
        let tree = producer(&w, bit(LIGNIN) | bit(ROOTS), 9000);
        let h = |words: &[&str]| habitus(&tree, &look(words)).expect("a tree forms stands");
        // Colour follows the colour word.
        let red = h(&["ruber"]).colour;
        assert!(red[0] > red[1] + 0.1 && red[0] > red[2] + 0.1, "ruber is red: {red:?}");
        let blue = h(&["caeruleus"]).colour;
        assert!(blue[2] > blue[0] + 0.1, "caeruleus is blue: {blue:?}");
        let black = h(&["niger"]).colour;
        let white = h(&["albus"]).colour;
        assert!(black.iter().sum::<f32>() + 0.5 < white.iter().sum::<f32>(), "niger darker than albus");
        // Shape words move the crown.
        assert!(h(&["conicus"]).crown + 0.3 < h(&["discoideus"]).crown, "spires vs flat tops");
        assert!(h(&["giganteus"]).height > 1.5 * h(&["pusillus"]).height);
        assert!(h(&["aridus", "solitarius"]).spacing > h(&["gregarius"]).spacing + 0.8);
        assert!(h(&["nitidus"]).gloss > h(&["velutinus"]).gloss + 0.3);
        // Layers: wood makes canopy; habit words move it.
        assert_eq!(h(&[]).layer, Layer::Canopy);
        assert_eq!(h(&["scandens"]).layer, Layer::Climber);
        assert_eq!(h(&["repens"]).layer, Layer::Ground);
        let herb = producer(&w, bit(ROOTS), 9001);
        assert_eq!(habitus(&herb, &Look::default()).map(|h| h.layer), Some(Layer::Ground));
        let mut mat = producer(&w, 0, 9002);
        mat.innov &= !bit(MULTICELLULAR);
        assert_eq!(habitus(&mat, &look(&["scandens"])).map(|h| h.layer), Some(Layer::Crust));
        // Who forms stands: not movers, fliers, eaters or sea life.
        assert!(habitus(&tree, &look(&["vagans"])).is_none());
        assert!(habitus(&producer(&w, bit(FLIGHT), 9003), &Look::default()).is_none());
        let mut eater = tree.clone();
        eater.energy = Energy::Hetero;
        assert!(habitus(&eater, &Look::default()).is_none());
        let mut kelp = tree.clone();
        kelp.habitat = Habitat::Sea;
        assert!(habitus(&kelp, &Look::default()).is_none());
        // Same words, different lineages: still a little different.
        let other = Lineage { node: 9100, ..tree.clone() };
        assert_ne!(habitus(&other, &look(&["ruber"])).unwrap().colour, red);
    }

    fn env(precip: f64, temp: f64, ice: f64) -> RegionEnv {
        RegionEnv { land: 1.0, temp_c: temp, precip_m_yr: precip, ice, ..RegionEnv::default() }
    }

    #[test]
    fn stands_follow_climate() {
        let w = world();
        let tree = habitus(&producer(&w, bit(LIGNIN) | bit(ROOTS), 9000), &Look::default()).unwrap();
        let lone = habitus(&producer(&w, bit(LIGNIN) | bit(ROOTS), 9001), &look(&["aridus", "solitarius"])).unwrap();
        let herb = habitus(&producer(&w, bit(ROOTS), 9002), &Look::default()).unwrap();
        let table = [tree, herb, lone];
        let water = [1.0, 1.0, 1.0];
        let both = [(0, 3.0), (1, 1.0)];
        let kind = |e: &RegionEnv, cover: f64, m: &[(usize, f64)]| region_stand(e, cover, m, &table, &water, 0.0).kind;
        // Wet, warm and wooded: forest.
        assert_eq!(kind(&env(1.5, 22.0, 0.0), 0.9, &both), StandKind::Forest);
        // The same lineages in a desert, in the cold, on ice: no forest.
        assert_ne!(kind(&env(0.1, 25.0, 0.0), 0.9, &both), StandKind::Forest);
        assert!(matches!(kind(&env(0.1, 25.0, 0.0), 0.9, &both), StandKind::Grassland | StandKind::Sparse | StandKind::Savanna));
        assert_ne!(kind(&env(1.5, -20.0, 0.0), 0.9, &both), StandKind::Forest);
        assert_eq!(kind(&env(1.5, -20.0, 0.9), 0.9, &both), StandKind::Ice);
        // Herbs alone make grassland; a lone dry-country tree, savanna.
        assert_eq!(kind(&env(1.0, 20.0, 0.0), 0.8, &[(1, 1.0)]), StandKind::Grassland);
        assert_eq!(kind(&env(1.0, 20.0, 0.0), 0.8, &[(2, 3.0), (1, 1.0)]), StandKind::Savanna);
        // No stand-formers or no cover: bare; no land: sea.
        assert_eq!(kind(&env(1.0, 20.0, 0.0), 0.8, &[]), StandKind::Bare);
        assert_eq!(kind(&env(1.0, 20.0, 0.0), 0.0, &both), StandKind::Bare);
        assert_eq!(kind(&RegionEnv::default(), 0.9, &both), StandKind::Sea);
        // Wood-eaters open the canopy.
        let closed = region_stand(&env(1.5, 22.0, 0.0), 0.9, &both, &table, &water, 0.0);
        let eaten = region_stand(&env(1.5, 22.0, 0.0), 0.9, &both, &table, &water, 2.0);
        assert!(eaten.canopy_cover < closed.canopy_cover && eaten.gap > 0.2);
        assert_eq!(closed.canopy, Some(0));
        assert_eq!(closed.ground, Some(1));
    }

    /// On a real world: stands are deterministic and harmless; with trees
    /// planted everywhere, forests grow where it is wet and warm and never
    /// in deserts or on ice.
    #[test]
    fn world_stands_are_deterministic_and_plausible() {
        let mut w = world();
        let before = w.snapshot_bytes().unwrap();
        let mut looks = Looks::new();
        let a = w.life.stands(&mut looks);
        let b = w.life.stands(&mut looks);
        let c = w.life.stands(&mut Looks::new());
        assert_eq!(a.habitus, b.habitus);
        assert_eq!(a.regions, b.regions);
        assert_eq!(a.regions, c.regions);
        assert_eq!(a.regions.len(), w.life.space.len());
        assert!(!a.habitus.is_empty(), "land producers by 4 Myr");
        assert_eq!(stand_cells(&w, &a).len(), w.space.len());
        assert!(w.snapshot_bytes().unwrap() == before, "stands must not change the world");

        // Plant a tree everywhere there is land, at full cover.
        let n = w.life.space.len();
        // A node whose look keeps it in the canopy (no climbing habit word).
        let mut tree = (90_000..)
            .map(|node| producer(&w, bit(LIGNIN) | bit(ROOTS), node))
            .find(|t| habitus(t, &w.life.look(t)).is_some_and(|h| h.layer == Layer::Canopy))
            .unwrap();
        tree.pop = (0..n).map(|r| if w.life.env[r].land > 0.02 { 2.0 } else { 0.0 }).collect();
        w.life.lineages.push(tree);
        for r in 0..n {
            w.life.cover[r] = 0.9;
        }
        let s = w.life.stands(&mut looks);
        let mut forests = 0;
        for (r, st) in s.regions.iter().enumerate() {
            let e = &w.life.env[r];
            if st.kind == StandKind::Forest {
                forests += 1;
                assert!(e.precip_m_yr >= 0.25 && e.ice <= 0.6 && e.temp_c > -8.0, "forest in {e:?}");
            }
            if e.land > 0.02 && e.ice < 0.1 && e.precip_m_yr > 1.0 && e.temp_c > 12.0 {
                assert_eq!(st.kind, StandKind::Forest, "wet, warm and wooded: {e:?} {st:?}");
            }
            if e.land < 0.02 {
                assert_eq!(st.kind, StandKind::Sea);
            }
        }
        assert!(forests > 0, "some region is wet and warm enough for forest");
    }

    #[test]
    fn habitus_form_mapping_and_inputs() {
        let base = Habitus {
            node: 1,
            layer: Layer::Canopy,
            height: 12.0,
            crown: 0.4,
            crown_size: 0.5,
            openness: 0.6,
            spacing: 1.5,
            clumping: 0.3,
            blade: 0.7,
            twist: 0.2,
            gloss: 0.1,
            rough: 0.5,
            colour: [0.2, 0.5, 0.2],
            colour2: [0.3, 0.2, 0.1],
        };
        assert_eq!(habitus_form(&base), Some(PlantForm::Canopy));
        assert_eq!(habitus_form(&Habitus { height: 2.2, ..base }), Some(PlantForm::Shrub));
        assert_eq!(habitus_form(&Habitus { layer: Layer::Ground, height: 1.4, ..base }), Some(PlantForm::Shrub));
        assert_eq!(habitus_form(&Habitus { layer: Layer::Ground, height: 0.25, blade: 0.1, ..base }), Some(PlantForm::Carpet));
        assert_eq!(habitus_form(&Habitus { layer: Layer::Ground, height: 0.45, blade: 0.6, ..base }), Some(PlantForm::Herb));
        assert_eq!(habitus_form(&Habitus { layer: Layer::Climber, height: 0.8, ..base }), Some(PlantForm::Herb));
        assert_eq!(habitus_form(&Habitus { layer: Layer::Crust, height: 0.01, ..base }), None);

        let summary = PlantOrderSummary {
            order_id: 7,
            share: 1.0,
            form: PlantForm::Canopy,
            height_m: 120.0,
            crown: 1.5,
            crown_size: 0.01,
            openness: -0.2,
            clumping: 0.4,
            blade: 0.8,
            twist: 0.3,
            rough: 0.6,
            rgb: [0.2, 0.5, 0.2],
            rgb2: [0.3, 0.2, 0.1],
            has_flowers: true,
            has_thorns: false,
            has_needles: true,
        };
        let inputs = summary.inputs();
        assert_eq!(inputs["height_m"], 35.0);
        assert_eq!(inputs["crown"], 1.0);
        assert_eq!(inputs["crown_size"], 0.1);
        assert_eq!(inputs["openness"], 0.0);
        assert_eq!(inputs["u"], 0.5);
        assert_eq!(inputs["trait:flowers"], 1.0);
        assert_eq!(inputs["trait:thorns"], 0.0);
        assert_eq!(inputs["trait:needles"], 1.0);
        assert!(inputs.values().all(|v| v.is_finite()));
    }

    #[test]
    fn plant_orders_are_deterministic_and_capped() {
        let w = world();
        let before = w.snapshot_bytes().unwrap();
        let mut looks = Looks::new();
        let a = plant_orders(&w, &mut looks, ORDERS_PER_SPOT);
        let b = plant_orders(&w, &mut Looks::new(), ORDERS_PER_SPOT);
        assert_eq!(a.regions, b.regions);
        assert_eq!(a.cell_region, b.cell_region);
        assert_eq!(a.regions.len(), w.life.space.len());
        assert_eq!(a.cell_region.len(), w.space.len());
        for region in &a.regions {
            assert!(region.len() <= ORDERS_PER_SPOT);
            if !region.is_empty() {
                let sum: f32 = region.iter().map(|o| o.share).sum();
                assert!((sum - 1.0).abs() < 1e-4, "shares sum to 1: {sum}");
            }
        }
        assert!(a.for_cell(w.space.len() + 100).is_empty());
        assert!(w.snapshot_bytes().unwrap() == before, "plant_orders must not mutate the world");
    }

    #[test]
    fn average_order_rgb_weights_by_share_and_handles_empty() {
        assert_eq!(average_order_rgb(&[]), None);
        let mk = |share, rgb| PlantOrderSummary {
            order_id: 1,
            share,
            form: PlantForm::Canopy,
            height_m: 10.0,
            crown: 0.5,
            crown_size: 0.4,
            openness: 0.5,
            clumping: 0.5,
            blade: 0.5,
            twist: 0.2,
            rough: 0.4,
            rgb,
            rgb2: [0.2, 0.2, 0.2],
            has_flowers: false,
            has_thorns: false,
            has_needles: false,
        };
        assert_eq!(average_order_rgb(&[mk(0.0, [1.0, 0.0, 0.0])]), None);
        let mixed = average_order_rgb(&[mk(0.75, [0.8, 0.2, 0.1]), mk(0.25, [0.0, 0.6, 0.9])]).expect("weighted colour");
        assert!((mixed[0] - 0.6).abs() < 1e-6);
        assert!((mixed[1] - 0.3).abs() < 1e-6);
        assert!((mixed[2] - 0.3).abs() < 1e-6);
        let orders = PlantOrders {
            regions: vec![vec![mk(1.0, [0.9, 0.1, 0.2])], vec![]],
            mat_rgb: vec![None, Some([0.4, 0.5, 0.3])],
            cell_region: vec![0, 1],
        };
        assert_eq!(orders.average_rgb_for_cell(0), Some([0.9, 0.1, 0.2]));
        assert_eq!(orders.average_rgb_for_cell(1), Some([0.4, 0.5, 0.3]));
        assert_eq!(orders.mat_rgb_for_cell(0), None);
        assert_eq!(orders.mat_rgb_for_cell(1), Some([0.4, 0.5, 0.3]));
        assert_eq!(orders.average_rgb_for_cell(99), None);
    }

    #[test]
    fn crust_mats_tint_bare_early_land_without_spawning_3d_orders() {
        let mut w = world();
        let n = w.life.space.len();
        let mut mat_a = producer(&w, 0, 95_000);
        mat_a.innov &= !bit(MULTICELLULAR);
        mat_a.pop = vec![0.0; n];
        let mut mat_b = producer(&w, 0, 95_001);
        mat_b.innov &= !bit(MULTICELLULAR);
        mat_b.pop = vec![0.0; n];
        let r_target = (0..n).find(|&r| w.life.env[r].land > 0.02).expect("a land region");
        mat_a.pop[r_target] = 3.0;
        mat_b.pop[r_target] = 1.0;
        // Isolate the world to only these two crust/mat lineages.
        w.life.lineages = vec![mat_a.clone(), mat_b.clone()];
        let mut looks = Looks::new();
        let rgb_a = habitus(&mat_a, &looks.get(&w.life, &mat_a)).expect("mat_a habitus").colour;
        let rgb_b = habitus(&mat_b, &looks.get(&w.life, &mat_b)).expect("mat_b habitus").colour;
        assert_eq!(habitus_form(&habitus(&mat_a, &looks.get(&w.life, &mat_a)).unwrap()), None);

        let orders = plant_orders(&w, &mut looks, ORDERS_PER_SPOT);
        assert!(orders.regions[r_target].is_empty(), "crusts must not spawn 3D plant orders");
        let mat_col = orders.mat_rgb[r_target].expect("mat colour recorded for bare early-land region");
        for k in 0..3 {
            let expected = (3.0 * rgb_a[k] + 1.0 * rgb_b[k]) / 4.0;
            assert!((mat_col[k] - expected).abs() < 1e-5, "channel {k}: {mat_col:?} vs {expected}");
        }
        let cell_i = orders.cell_region.iter().position(|&r| r as usize == r_target).expect("cell mapped to target region");
        assert_eq!(orders.average_rgb_for_cell(cell_i), Some(mat_col));
        assert_eq!(orders.mat_rgb_for_cell(cell_i), Some(mat_col));
    }
}
