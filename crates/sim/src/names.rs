//! Scientific names from Latin and Greek roots chosen by a lineage's traits.
//!
//! See DESIGN.md, "Planned: scientific names, milestones and an interactive
//! tree". A genus name is one or two roots for the founder's most
//! distinctive traits plus a gendered ending ("Melanorhiza": black root);
//! its family and order are built from the same stem with the endings of
//! the matching nomenclature code ("Melanorhizaceae", "Melanorhizales").
//! Species epithets are Latin descriptive adjectives from
//! `data/adjectives.toml`, chosen by the trait that most sets the species
//! apart from its parent, in the genus's gender ("Melanorhiza velutina").
//!
//! **No kingdoms.** Photosynthetic animals, mobile plants and shelled plants
//! are all possible, so botanical, zoological and microbial vocabulary are
//! *registers*, weighted by each lineage's own traits, never filters.
//!
//! Each world prefers some synonyms over others (`style`), and a share of
//! roots is coined in the world's own phonology by the caller. Every random
//! choice draws from the caller's naming stream, so naming never changes the
//! dynamics.

use std::sync::OnceLock;

use crate::dmath::DetMath;
use crate::evolution::innov::*;
use crate::evolution::{Energy, Habitat, Lineage};
use crate::rng::Rng;
use crate::traits::{Mask, OnGain, bit};

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Gender {
    M,
    F,
    N,
}

/// A vocabulary: Earth's botanical, zoological or microbial usage.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Register {
    Bot,
    Zoo,
    Micro,
}

/// The traits naming looks at: a lineage without its populations.
#[derive(Clone, Copy, Debug)]
pub struct View {
    pub habitat: Habitat,
    pub energy: Energy,
    pub innov: Mask,
    pub t_opt: f64,
    pub water_need: f64,
    pub dispersal: f64,
    pub pigment: f64,
    pub form: [f64; 4],
    /// Body mass, log10 kg.
    pub size: f64,
    /// Naming themes of the world's own (generated) traits it carries, and
    /// of the one it is being founded on, as bits (`theme_bit`); the
    /// shipped traits' themes are read from the table.
    pub own_themes: u32,
    pub key_theme: u32,
}

impl View {
    pub fn of(l: &Lineage) -> Self {
        View {
            habitat: l.habitat,
            energy: l.energy,
            innov: l.innov,
            t_opt: l.t_opt,
            water_need: l.water_need,
            dispersal: l.dispersal,
            pigment: l.pigment,
            form: l.form,
            size: l.size,
            own_themes: 0,
            key_theme: 0,
        }
    }

    /// As it will be once it gains innovation `k`, which changes it by `g`.
    pub fn gained(mut self, k: usize, g: &OnGain) -> Self {
        self.innov |= bit(k);
        if let Some(e) = g.energy {
            self.energy = e;
        }
        if let Some((h, _)) = g.habitat {
            self.habitat = h;
        }
        if let Some(p) = g.pigment {
            self.pigment = p;
        }
        self.water_need *= g.water_need_mul;
        self.dispersal *= g.dispersal_mul;
        self
    }

    pub fn has(&self, k: usize) -> bool {
        self.innov & bit(k) != 0
    }

    /// Being founded on trait `t`: a world's own trait lends its theme
    /// (shipped traits' themes come from the table).
    pub fn founding_on(mut self, t: &crate::traits::TraitSpec) -> Self {
        if t.generated
            && let Some(th) = &t.theme
        {
            self.key_theme = theme_bit(th);
        }
        self
    }
}

/// Where a species split off, for place epithets.
#[derive(Clone, Copy, Debug)]
pub struct Place {
    /// Polar component of the region's direction: +1 north pole, −1 south.
    pub z: f64,
    /// Land share of the region.
    pub land: f64,
    /// Hydrothermal activity 0–1.
    pub vent: f64,
    /// Rain, m/yr.
    pub precip: f64,
}

// ------------------------------------------------------------------ roots

/// Whether `name` is a naming theme (a lower-case `Theme`, as written in
/// roots.toml), for trait rows that name one.
pub fn is_theme(name: &str) -> bool {
    theme_by_name(name).is_some()
}

/// Every theme, in declaration order (bit `i` of `View::own_themes`).
const THEMES: [Theme; 25] = [
    Sea, Vent, Land, Cold, Hot, Dry, Light, Rock, Eater, Hunter, Dark, Bright, Red, Pale, Shell, Root, Wood, Wing, Burrow, Hand, Seed,
    Marsh, Small, Many, Hearth,
];

/// A theme as a bit for `View::own_themes` (0 for an unknown name).
pub fn theme_bit(name: &str) -> u32 {
    theme_by_name(name).and_then(|t| THEMES.iter().position(|&x| x == t)).map_or(0, |i| 1 << i)
}

fn theme_by_name(name: &str) -> Option<Theme> {
    use serde::Deserialize;
    use serde::de::IntoDeserializer;
    let d: serde::de::value::StrDeserializer<'_, serde::de::value::Error> = name.into_deserializer();
    Theme::deserialize(d).ok()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
enum Theme {
    Sea,
    Vent,
    Land,
    Cold,
    Hot,
    Dry,
    Light,
    Rock,
    Eater,
    Hunter,
    Dark,
    Bright,
    Red,
    Pale,
    Shell,
    Root,
    Wood,
    Wing,
    Burrow,
    Hand,
    Seed,
    Marsh,
    Small,
    Many,
    Hearth,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
enum Lang {
    Greek,
    Latin,
}

impl Lang {
    fn name(self) -> &'static str {
        match self {
            Lang::Greek => "Greek",
            Lang::Latin => "Latin",
        }
    }

    /// The default link vowel before a consonant.
    fn link(self) -> &'static str {
        match self {
            Lang::Greek => "o",
            Lang::Latin => "i",
        }
    }
}

use Register::{Bot, Micro, Zoo};
use Theme::*;

/// A combining form: `stem` + `link` vowel before a consonant
/// ("melan" + "o" → "Melano-"), from the dictionary word `lemma`.
struct Root {
    stem: String,
    link: String,
    lemma: String,
    lang: Lang,
    gloss: String,
    theme: Theme,
}

/// A genus ending, with its gender and the stem families and orders are
/// built on ("odon" → "odont-idae"). `reg` None suits any register;
/// `needs` asks for a theme the founder must have.
struct Ending {
    word: String,
    gender: Gender,
    lemma: String,
    lang: Lang,
    gloss: String,
    stem: String,
    reg: Option<Register>,
    needs: Option<Theme>,
}

/// `data/roots.toml` as written. Lower-case names; an unknown name or
/// field fails the load.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct RootsFile {
    root: Vec<RootRow>,
    ending: Vec<EndingRow>,
    form_root: Vec<FormRootRow>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct RootRow {
    stem: String,
    link: Option<String>,
    lemma: String,
    lang: Lang,
    gloss: String,
    theme: Theme,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct EndingRow {
    word: String,
    gender: GenderName,
    lemma: String,
    lang: Lang,
    gloss: String,
    stem: String,
    register: Option<Register>,
    needs: Option<Theme>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct FormRootRow {
    prefix: String,
}

/// `Gender`'s file names. `Gender` itself is saved with lineages as
/// "M"/"F"/"N", so its serde names stay as they are.
#[derive(Clone, Copy, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
enum GenderName {
    M,
    F,
    N,
}

struct Parts {
    roots: Vec<Root>,
    endings: Vec<Ending>,
    form_roots: Vec<String>,
}

/// Parse `data/roots.toml` text into name parts.
fn parse_parts(text: &str) -> Result<Parts, toml::de::Error> {
    let file: RootsFile = toml::from_str(text)?;
    let roots = file
        .root
        .into_iter()
        .map(|r| Root {
            link: r.link.unwrap_or_else(|| r.lang.link().to_string()),
            stem: r.stem,
            lemma: r.lemma,
            lang: r.lang,
            gloss: r.gloss,
            theme: r.theme,
        })
        .collect();
    let endings = file
        .ending
        .into_iter()
        .map(|e| Ending {
            word: e.word,
            gender: match e.gender {
                GenderName::M => Gender::M,
                GenderName::F => Gender::F,
                GenderName::N => Gender::N,
            },
            lemma: e.lemma,
            lang: e.lang,
            gloss: e.gloss,
            stem: e.stem,
            reg: e.register,
            needs: e.needs,
        })
        .collect();
    Ok(Parts { roots, endings, form_roots: file.form_root.into_iter().map(|f| f.prefix).collect() })
}

/// The name parts, parsed once. Order matters: `style` hashes each part's
/// position, so the file only ever grows at the end of each array.
fn parts() -> &'static Parts {
    static PARTS: OnceLock<Parts> = OnceLock::new();
    PARTS.get_or_init(|| parse_parts(include_str!("../data/roots.toml")).expect("data/roots.toml parses"))
}

fn roots() -> &'static [Root] {
    &parts().roots
}

fn endings() -> &'static [Ending] {
    &parts().endings
}

/// Greek roots for body-plan attractors ("spiromorph").
fn form_roots() -> &'static [String] {
    &parts().form_roots
}

/// Check `data/roots.toml`-style text: it parses, every part is non-empty,
/// and no root, ending or prefix repeats. Returns (roots, endings, form
/// roots) counts. For tests and tools.
pub fn check_roots(text: &str) -> Result<(usize, usize, usize), String> {
    let p = parse_parts(text).map_err(|e| e.to_string())?;
    let mut seen = std::collections::HashSet::new();
    for r in &p.roots {
        if r.stem.is_empty() || r.lemma.is_empty() || r.gloss.is_empty() {
            return Err(format!("root {:?} has an empty field", r.stem));
        }
        if !seen.insert(("root", r.stem.clone(), r.lang.name())) {
            return Err(format!("root {:?} ({}) repeats", r.stem, r.lang.name()));
        }
    }
    for e in &p.endings {
        if e.word.is_empty() || e.lemma.is_empty() || e.gloss.is_empty() || e.stem.is_empty() {
            return Err(format!("ending {:?} has an empty field", e.word));
        }
        if !seen.insert(("ending", e.word.clone(), "")) {
            return Err(format!("ending {:?} repeats", e.word));
        }
    }
    for f in &p.form_roots {
        if f.is_empty() || !seen.insert(("form_root", f.clone(), "")) {
            return Err(format!("form root {f:?} is empty or repeats"));
        }
    }
    Ok((p.roots.len(), p.endings.len(), p.form_roots.len()))
}

// ------------------------------------------------------------- helpers

/// A world's liking for item `i` of a list (`salt` names the list): 0 for
/// about one in seven, otherwise 0.45–2.2, fixed per world.
fn style(seed: u64, salt: u64, i: usize) -> f64 {
    let mut r = Rng::new(seed ^ salt ^ (i as u64 + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15));
    let u = r.f64();
    if u < 0.15 { 0.0 } else { (1.6 * (u - 0.5)).exp_d() }
}

const SALT_ROOT: u64 = 0x5e1e_c7ed;
const SALT_END: u64 = 0xe4d1_4a55;
const SALT_ADJ: u64 = 0xad1e_c71e;
const SALT_ORDER: u64 = 0x04de_5a17;

/// Weighted pick; None when nothing has weight.
fn pick<T: Copy>(rng: &mut Rng, items: &[(T, f64)]) -> Option<T> {
    let total: f64 = items.iter().map(|x| x.1.max(0.0)).sum();
    if total <= 0.0 {
        return None;
    }
    let mut x = rng.f64() * total;
    for &(t, w) in items {
        x -= w.max(0.0);
        if x < 0.0 {
            return Some(t);
        }
    }
    items.iter().rev().find(|x| x.1 > 0.0).map(|x| x.0)
}

/// Like `pick`, but a list the world dislikes entirely falls back to even
/// weights, so a theme never runs out of words.
fn pick_styled<T: Copy>(rng: &mut Rng, items: &[(T, f64)]) -> Option<T> {
    pick(rng, items).or_else(|| {
        let even: Vec<(T, f64)> = items.iter().map(|x| (x.0, 1.0)).collect();
        pick(rng, &even)
    })
}

fn starts_with_vowel(s: &str) -> bool {
    s.starts_with(['a', 'e', 'i', 'o', 'u', 'y'])
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

/// How strongly each theme describes `v`; `key` is an innovation the
/// lineage is founded on, which dominates.
fn themes(v: &View, key: Option<usize>) -> Vec<(Theme, f64)> {
    let mut t: Vec<(Theme, f64)> = Vec::new();
    let mut add = |th: Theme, w: f64| {
        if w > 0.0 {
            t.push((th, w));
        }
    };
    match v.habitat {
        Habitat::Sea => add(Sea, 0.6),
        Habitat::Land => add(Land, 0.6),
    }
    if v.habitat == Habitat::Sea && v.energy == Energy::Chemo {
        add(Vent, 0.8);
    }
    add(Cold, ((8.0 - v.t_opt) / 10.0).min(1.5) + if v.has(ANTIFREEZE) { 1.0 } else { 0.0 });
    add(Hot, ((v.t_opt - 28.0) / 10.0).min(1.5));
    if v.habitat == Habitat::Land {
        add(Dry, (0.6 - v.water_need) * 3.0);
    }
    match v.energy {
        Energy::Photo => add(Light, 0.7),
        Energy::Chemo => add(Rock, 0.7 + if v.has(ROCK_DISSOLVING) { 0.5 } else { 0.0 }),
        Energy::Hetero => add(Eater, 0.5),
    }
    if v.has(PREDATION) && v.energy == Energy::Hetero {
        add(Hunter, 0.8);
    }
    add(Dark, (-v.pigment - 0.3) * 1.5);
    add(Bright, (v.pigment - 0.3) * 1.5);
    add(Red, (v.form[3] - 0.3) * 1.5);
    add(Pale, (-v.form[3] - 0.3) * 1.5);
    let innovations = [
        (HARD_PARTS, Shell, 1.0),
        (ROOTS, Root, 0.9),
        (LIGNIN, Wood, 1.0),
        (FLIGHT, Wing, 1.5),
        (BURROWING, Burrow, 1.0),
        (TOOL_USE, Hand, 2.0),
        (FIRE_USE, Hearth, 2.5),
        (SPORES, Seed, 0.8),
        (METHANOGENESIS, Marsh, 1.0),
    ];
    for (k, th, w) in innovations {
        if v.has(k) {
            add(th, w);
        }
    }
    // Later authored traits name their theme in traits.toml.
    let table = crate::traits::authored();
    for (k, spec) in table.iter().enumerate().skip(crate::traits::NAMED) {
        if v.has(k)
            && let Some(th) = spec.theme.as_deref().and_then(theme_by_name)
        {
            add(th, 0.8);
        }
    }
    let mut own = v.own_themes;
    while own != 0 {
        add(THEMES[own.trailing_zeros() as usize], 0.8);
        own &= own - 1;
    }
    if v.has(MULTICELLULAR) {
        if v.energy == Energy::Photo && v.habitat == Habitat::Sea {
            add(Many, 0.3);
        }
    } else {
        add(Small, 0.5);
        add(Many, 0.3);
    }
    if let Some(k) = key {
        let th = innovations.iter().find(|x| x.0 == k).map(|x| x.1).or(match k {
            PHOTOSYNTHESIS | OXYGENIC => Some(Light),
            PREDATION => Some(Hunter),
            DESICCATION => Some(Land),
            ANTIFREEZE => Some(Cold),
            DARK_PIGMENT => Some(Dark),
            REFLECTIVE => Some(Bright),
            ROCK_DISSOLVING => Some(Rock),
            LIGNIN_DECAY => Some(Eater),
            MULTICELLULAR => Some(Many),
            _ => table
                .get(k)
                .and_then(|s| s.theme.as_deref())
                .and_then(theme_by_name)
                .or((v.key_theme != 0).then(|| THEMES[v.key_theme.trailing_zeros() as usize])),
        });
        if let Some(th) = th {
            match t.iter_mut().find(|x| x.0 == th) {
                Some(x) => x.1 = x.1 * 3.0 + 1.0,
                None => t.push((th, 2.0)),
            }
        }
    }
    t
}

/// Register weights from traits: [bot, zoo, micro].
fn registers(v: &View) -> [f64; 3] {
    let on = |k: usize, w: f64| if v.has(k) { w } else { 0.0 };
    let mut bot = on(ROOTS, 0.8) + on(LIGNIN, 1.0) + on(SPORES, 0.6);
    let mut zoo = on(PREDATION, 0.5) + on(BURROWING, 0.7) + on(FLIGHT, 1.0) + on(HARD_PARTS, 0.6) + on(TOOL_USE, 1.5);
    match v.energy {
        Energy::Photo => bot += 1.0,
        Energy::Hetero => zoo += 1.0,
        Energy::Chemo => {
            bot += 0.2;
            zoo += 0.2;
        }
    }
    let micro = if v.has(MULTICELLULAR) {
        0.0
    } else {
        bot *= 0.25;
        zoo *= 0.25;
        2.0 + if v.energy == Energy::Chemo { 0.5 } else { 0.0 }
    };
    [bot.max(0.05), zoo.max(0.05), micro]
}

// ------------------------------------------------------------- genera

/// A new genus with its family and order names.
#[derive(Clone, Debug)]
pub struct GenusName {
    /// Class from the roots alone ("Lycozoa", "Heliopsida"), and a longer
    /// form from the genus stem for when the short one is taken.
    pub class: String,
    pub class_long: String,
    pub genus: String,
    pub family: String,
    pub order: String,
    pub gender: Gender,
    /// "Greek melas 'black' + Greek rhiza 'root'".
    pub etymology: String,
}

/// Name a genus for a founder with traits `v`, founded on innovation `key`
/// if any. `coined`, when given, is a root in the world's own phonology
/// that replaces one Latin or Greek root.
pub fn genus(v: &View, key: Option<usize>, style_seed: u64, coined: Option<String>, rng: &mut Rng) -> GenusName {
    let reg_w = registers(v);
    let reg = pick(rng, &[(Bot, reg_w[0]), (Zoo, reg_w[1]), (Micro, reg_w[2])]).unwrap_or(Micro);
    let th = themes(v, key);
    let sq: Vec<(Theme, f64)> = th.iter().map(|&(t, w)| (t, w * w)).collect();
    let t1 = pick(rng, &sq).unwrap_or(Sea);
    let roots_for = |t: Theme| -> Vec<(usize, f64)> {
        roots().iter().enumerate().filter(|(_, r)| r.theme == t).map(|(i, _)| (i, style(style_seed, SALT_ROOT, i))).collect()
    };
    let r1 = pick_styled(rng, &roots_for(t1)).unwrap_or(0);
    let mut parts: Vec<usize> = vec![r1];
    if rng.f64() < 0.45 {
        let rest: Vec<(Theme, f64)> = sq.iter().copied().filter(|x| x.0 != t1).collect();
        // Two short roots read well; two long ones make a mouthful.
        if let Some(t2) = pick(rng, &rest)
            && let Some(r2) = pick_styled(rng, &roots_for(t2))
            && roots()[r1].stem.len() + roots()[r2].stem.len() <= 9
        {
            parts.push(r2);
        }
    }
    // Endings: the register's own, then any-register ones; those needing a
    // theme only when the founder has it, and never echoing a root.
    let has = |t: Theme| th.iter().any(|x| x.0 == t && x.1 >= 0.3);
    let ends: Vec<(usize, f64)> = endings()
        .iter()
        .enumerate()
        .filter(|(_, en)| en.needs.is_none_or(has))
        .filter(|(_, en)| parts.iter().all(|&p| roots()[p].stem != en.stem))
        .map(|(i, en)| {
            let fit = match en.reg {
                Some(r) if r == reg => 1.0,
                Some(_) => 0.0,
                None => 0.5,
            };
            let theme_bonus = if en.needs.is_some_and(|t| parts.iter().all(|&p| roots()[p].theme != t)) { 2.0 } else { 1.0 };
            (i, fit * theme_bonus * style(style_seed, SALT_END, i))
        })
        .collect();
    let en = &endings()[pick_styled(rng, &ends).unwrap_or(endings().len() - 1)];
    let reg = en.reg.unwrap_or(reg);
    // Keep genus names to about 14 letters: drop the second root if needed.
    if parts.len() == 2 && parts.iter().map(|&p| roots()[p].stem.len() + 1).sum::<usize>() + en.word.len() > 14 {
        parts.truncate(1);
    }

    // Prefix pieces as (stem, link), with the coined root in place of one.
    let mut pieces: Vec<(String, &str)> = parts.iter().map(|&p| (roots()[p].stem.to_string(), roots()[p].link.as_str())).collect();
    let mut etym: Vec<String> =
        parts.iter().map(|&p| format!("{} {} '{}'", roots()[p].lang.name(), roots()[p].lemma, roots()[p].gloss)).collect();
    if let Some(c) = coined.filter(|c| !c.is_empty()) {
        let i = if pieces.len() == 2 { 1 } else { 0 };
        let link = if c.ends_with(['a', 'e', 'i', 'o', 'u', 'y']) { "" } else { "o" };
        pieces[i] = (c.clone(), link);
        etym[i] = format!("{c} (coined)");
        // Coined words run long: keep the pair only if it stays short.
        if pieces.len() == 2 && pieces[0].0.len() + pieces[1].0.len() > 9 {
            pieces.remove(0);
            etym.remove(0);
        }
    }
    let join = |next: &str| -> String {
        let mut s = String::new();
        for (i, (stem, link)) in pieces.iter().enumerate() {
            s += stem;
            let following = pieces.get(i + 1).map_or(next, |p| p.0.as_str());
            if !starts_with_vowel(following) {
                s += link;
            }
        }
        s
    };
    let genus = capitalize(&(join(&en.word) + &en.word));
    let base = join(&en.stem) + &en.stem;
    let family = capitalize(&(base.clone() + if reg == Zoo { "idae" } else { "aceae" }));
    let order_end = match reg {
        Zoo if style(style_seed, SALT_ORDER, 0) > 1.0 => "iformes",
        Zoo => "ida",
        _ => "ales",
    };
    let class_end = match reg {
        Zoo => "zoa",
        Bot => "opsida",
        Micro => "archaea",
    };
    let class = capitalize(&(join(class_end) + class_end));
    let class_long = capitalize(&(base.clone() + class_end));
    let order = capitalize(&(base + order_end));
    etym.push(format!("{} {} '{}'", en.lang.name(), en.lemma, en.gloss));
    GenusName { class, class_long, genus, family, order, gender: en.gender, etymology: etym.join(" + ") }
}

/// A body-plan name from Greek ("spiromorph"), avoiding `taken`.
pub fn form_name(form: [f64; 4], taken: &[String], rng: &mut Rng) -> String {
    let n = form_roots().len();
    let centre = ((form[0] + 1.0) * 0.5 * n as f64).clamp(0.0, n as f64 - 1.0);
    let options: Vec<(usize, f64)> = (0..n)
        .filter(|&i| !taken.iter().any(|t| t.starts_with(form_roots()[i].as_str())))
        .map(|i| {
            let d = (i as f64 - centre) / 3.0;
            (i, (-d * d).exp_d())
        })
        .collect();
    let i = pick(rng, &options).unwrap_or(rng.below(n));
    format!("{}morph", form_roots()[i])
}

// ---------------------------------------------------------------- eras

/// An era's formal name from its dominant lineage `v`: the Greek or Latin
/// root of that lineage's strongest theme, with "-zoic", "-phytic" or
/// "-biotic" for its register ("Lycozoic": age of wolves; "Heliophytic").
/// A name already in `taken` gets Neo-, Meta-, Epi- … Deterministic, so the
/// present era can be named on demand. Returns (name, etymology).
pub fn era(v: Option<&View>, taken: &[String], style_seed: u64) -> (String, String) {
    let Some(v) = v else {
        return ("Azoic".into(), "Greek a- 'without' + zoe 'life'".into());
    };
    let th = themes(v, None);
    let top = th.iter().fold(None::<(Theme, f64)>, |best, &x| match best {
        Some(b) if b.1 >= x.1 => Some(b),
        _ => Some(x),
    });
    let theme = top.map_or(Sea, |t| t.0);
    let root = roots()
        .iter()
        .enumerate()
        .filter(|(_, r)| r.theme == theme)
        .fold(None::<(usize, f64)>, |best, (i, _)| {
            let w = style(style_seed, SALT_ROOT, i);
            match best {
                Some(b) if b.1 >= w => Some(b),
                _ => Some((i, w)),
            }
        })
        .map_or(0, |b| b.0);
    let r = &roots()[root];
    let reg = registers(v);
    let (suffix, gloss) = if reg[2] >= reg[0].max(reg[1]) {
        ("biotic", "Greek bios 'life'")
    } else if reg[0] > reg[1] {
        ("phytic", "Greek phyton 'plant'")
    } else {
        ("zoic", "Greek zoe 'life'")
    };
    let base = format!("{}{}{suffix}", r.stem, r.link);
    let etym = format!("{} {} '{}' + {gloss}", r.lang.name(), r.lemma, r.gloss);
    for prefix in ["", "neo", "meta", "epi", "hyper", "deutero", "trito"] {
        let name = capitalize(&format!("{prefix}{base}"));
        if !taken.contains(&name) {
            let etym = if prefix.is_empty() { etym } else { format!("Greek {prefix}- + {etym}") };
            return (name, etym);
        }
    }
    let n = taken.iter().filter(|t| t.ends_with(&base)).count() + 1;
    (format!("{} {n}", capitalize(&base)), etym)
}

// ------------------------------------------------------------ epithets

/// One adjective of `data/adjectives.toml`.
#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Adj {
    pub group: String,
    pub decl: String,
    pub m: String,
    pub f: String,
    pub n: String,
    pub english: Option<String>,
    pub gloss: String,
    pub scale: Option<f64>,
    pub hue: Option<f64>,
    #[serde(rename = "use")]
    pub use_: Vec<String>,
    #[serde(default)]
    pub src: Vec<String>,
}

impl Adj {
    pub fn form(&self, g: Gender) -> &str {
        match g {
            Gender::M => &self.m,
            Gender::F => &self.f,
            Gender::N => &self.n,
        }
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct LexiconSource {
    #[allow(dead_code)]
    citation: String,
    #[allow(dead_code)]
    url: String,
    #[allow(dead_code)]
    licence: String,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct LexiconFile {
    #[allow(dead_code)]
    sources: std::collections::BTreeMap<String, LexiconSource>,
    adj: Vec<Adj>,
}

/// The adjective lexicon, parsed once.
pub fn adjectives() -> &'static [Adj] {
    static LEX: OnceLock<Vec<Adj>> = OnceLock::new();
    LEX.get_or_init(|| {
        let file: LexiconFile =
            toml::from_str(include_str!("../data/adjectives.toml")).expect("data/adjectives.toml parses");
        file.adj
    })
}

/// The adjective with `word` as one of its forms, for glosses in the UI.
pub fn adjective(word: &str) -> Option<&'static Adj> {
    adjectives().iter().find(|a| a.m == word || a.f == word || a.n == word)
}

/// Epithet word lists by group and named condition (`data/epithets.toml`):
/// (masculine form, weight), in file order.
type EpithetLists = std::collections::HashMap<String, std::collections::HashMap<String, Vec<(String, f64)>>>;

fn epithet_lists() -> &'static EpithetLists {
    static LISTS: OnceLock<EpithetLists> = OnceLock::new();
    LISTS.get_or_init(|| toml::from_str(include_str!("../data/epithets.toml")).expect("data/epithets.toml parses"))
}

/// Every list `candidates` asks for, by group: the contract with
/// `data/epithets.toml`.
pub const EPITHET_LISTS: &[(Group, &[&str])] = &[
    (Group::Climate, &["arid", "humid"]),
    (Group::Texture, &["reflective"]),
    (
        Group::Place,
        &[
            "arctic", "boreal", "antarctic", "austral", "tropic", "sea_deep", "sea_coast", "sea_open", "land_island", "land_coast",
            "land_wet", "land_cold", "land_any", "land_unplaced", "sea_unplaced",
        ],
    ),
    (Group::Substrate, &["rock", "burrow", "wood_rot", "methane", "land_dry", "land_wet", "land_mid", "sea"]),
    (
        Group::Habit,
        &["predator", "flight", "burrow", "tools", "grazer", "swimmer", "rooted", "many_celled", "single_celled", "dark"],
    ),
];

/// Check `data/epithets.toml` against the code and the lexicon: every list
/// the code uses exists, no list or group is unused, every word is an
/// adjective of that group, and every weight is positive.
pub fn check_epithet_lists() -> Result<(), String> {
    let lists = epithet_lists();
    let lex = adjectives();
    let mut errors = Vec::new();
    for (group, keys) in EPITHET_LISTS {
        let Some(g) = lists.get(group.key()) else {
            errors.push(format!("no [{}] table", group.key()));
            continue;
        };
        for k in *keys {
            if !g.contains_key(*k) {
                errors.push(format!("[{}] has no list {k}", group.key()));
            }
        }
        for (k, words) in g {
            if !keys.contains(&k.as_str()) {
                errors.push(format!("[{}].{k} is never used", group.key()));
            }
            for (w, wt) in words {
                if !lex.iter().any(|a| a.m == *w && a.group == group.key()) {
                    errors.push(format!("[{}].{k}: {w} is not a {} adjective", group.key(), group.key()));
                }
                if wt.is_nan() || *wt <= 0.0 {
                    errors.push(format!("[{}].{k}: {w} has weight {wt}", group.key()));
                }
            }
        }
    }
    for g in lists.keys() {
        if !EPITHET_LISTS.iter().any(|(group, _)| group.key() == g) {
            errors.push(format!("[{g}] is never used"));
        }
    }
    if errors.is_empty() { Ok(()) } else { Err(errors.join("\n")) }
}

/// An adjective group of the lexicon, by the trait it describes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Colour,
    Climate,
    Texture,
    Shape,
    Size,
    Substrate,
    Place,
    Habit,
}

impl Group {
    /// Every group, in the lexicon's order.
    pub const ALL: [Group; 8] = [
        Group::Colour,
        Group::Climate,
        Group::Texture,
        Group::Shape,
        Group::Size,
        Group::Substrate,
        Group::Place,
        Group::Habit,
    ];

    /// The group's name in `data/adjectives.toml`.
    pub fn key(self) -> &'static str {
        match self {
            Group::Colour => "colour",
            Group::Climate => "climate",
            Group::Texture => "texture",
            Group::Shape => "shape",
            Group::Size => "size",
            Group::Substrate => "substrate",
            Group::Place => "place",
            Group::Habit => "habit",
        }
    }
}

/// Candidate words of one group for `v`, as (lexicon index, weight).
/// A word of `group` that fits `v`, weighted by register: the same choice
/// an epithet makes, for descriptions.
pub fn word(group: Group, v: &View, rng: &mut Rng) -> Option<&'static Adj> {
    word_index(group, v, rng).map(|i| &adjectives()[i])
}

/// Like [`word`], as an index into [`adjectives`] (for `look::Look`).
pub fn word_index(group: Group, v: &View, rng: &mut Rng) -> Option<usize> {
    let reg = registers(v);
    let (rb, rz) = (reg[0] + 0.5 * reg[2], reg[1] + 0.5 * reg[2]);
    let lex = adjectives();
    let words: Vec<(usize, f64)> = candidates(group, v, None, None)
        .into_iter()
        .map(|(i, w)| {
            let a = &lex[i];
            let (b, z) = (a.use_.iter().any(|u| u == "bot"), a.use_.iter().any(|u| u == "zoo"));
            let fit = match (b, z) {
                (true, true) => 1.0,
                (true, false) => 0.3 + 0.7 * rb / (rb + rz),
                (false, true) => 0.3 + 0.7 * rz / (rb + rz),
                _ => 0.5,
            };
            (i, w * fit)
        })
        .collect();
    pick(rng, &words)
}

impl Adj {
    /// The English form for prose: "rugose", or the gloss when there is none.
    pub fn english(&self) -> &str {
        self.english.as_deref().unwrap_or(&self.gloss)
    }

    /// Masculine ablative singular, for "margine rugoso"; None for words that
    /// don't decline simply (one-ending, comparative, nouns).
    pub fn ablative_m(&self) -> Option<String> {
        match self.decl.as_str() {
            "1-2" => self.f.strip_suffix('a').map(|s| format!("{s}o")),
            "3-two" => self.m.strip_suffix("is").map(|s| format!("{s}i")),
            _ => None,
        }
    }
}

fn candidates(group: Group, v: &View, key: Option<usize>, place: Option<Place>) -> Vec<(usize, f64)> {
    let lex = adjectives();
    let in_group = |i: &usize| lex[*i].group == group.key();
    let all = 0..lex.len();
    // Words near `target` on the group's scale.
    let near = |target: f64, width: f64| -> Vec<(usize, f64)> {
        all.clone()
            .filter(in_group)
            .filter_map(|i| lex[i].scale.map(|s| (i, s)))
            .map(|(i, s)| {
                let d = (s - target.clamp(0.0, 1.0)) / width;
                (i, (-d * d).exp_d())
            })
            .filter(|x| x.1 > 0.05)
            .collect()
    };
    // Named words, each with a weight.
    let named = |words: &[(&str, f64)]| -> Vec<(usize, f64)> {
        words
            .iter()
            .filter_map(|&(w, wt)| lex.iter().position(|a| a.m == w && a.group == group.key()).map(|i| (i, wt)))
            .collect()
    };
    // A list of `data/epithets.toml` in this group, with its weights times
    // `times` (`boosted`) or as written (`list`).
    let lists = epithet_lists();
    let boosted = |key: &str, times: f64| -> Vec<(&str, f64)> {
        lists
            .get(group.key())
            .and_then(|g| g.get(key))
            .unwrap_or_else(|| panic!("data/epithets.toml has no [{}].{key}", group.key()))
            .iter()
            .map(|(w, wt)| (w.as_str(), wt * times))
            .collect()
    };
    let list = |key: &str| boosted(key, 1.0);
    let land = v.habitat == Habitat::Land;
    match group {
        Group::Colour => {
            let mut c = near((v.pigment + 1.0) * 0.5, 0.12);
            for (i, w) in &mut c {
                let hue = lex[*i].hue;
                if v.form[3] > 0.3 && hue.is_some_and(|h| !(40.0..330.0).contains(&h)) {
                    *w *= 2.5;
                }
                if v.form[3] < -0.3 && hue.is_none() {
                    *w *= 2.0;
                }
                if v.energy == Energy::Photo && hue.is_some_and(|h| (60.0..180.0).contains(&h)) {
                    *w *= 1.5;
                }
            }
            c
        }
        Group::Climate => {
            if land && v.water_need < 0.45 {
                named(&list("arid"))
            } else if land && v.water_need > 2.2 {
                named(&list("humid"))
            } else {
                near((v.t_opt + 5.0) / 45.0, 0.1)
            }
        }
        Group::Texture => {
            let armour = if v.has(HARD_PARTS) { 0.25 } else { 0.0 };
            let mut c = near(0.45 + 0.3 * v.form[1] + armour, 0.12);
            if v.has(REFLECTIVE) {
                c.extend(named(&list("reflective")));
            }
            c
        }
        Group::Size => {
            // Tiny to giant across 10⁻⁸ to 10⁵ kg; single cells are small.
            let t = ((v.size - crate::evolution::MULTICELL_MIN_LOG_KG) / (crate::evolution::MAX_LOG_KG - crate::evolution::MULTICELL_MIN_LOG_KG)).clamp(0.0, 1.0);
            near(if v.has(MULTICELLULAR) { t } else { 0.1 }, 0.1)
        }
        Group::Shape => {
            let idx: Vec<usize> = all.filter(in_group).collect();
            let n = idx.len() as f64;
            let centre = (v.form[0] + 1.5) / 3.0 * n;
            idx.iter()
                .enumerate()
                .map(|(j, &i)| {
                    let d = (j as f64 - centre) / 5.0;
                    (i, (-d * d).exp_d())
                })
                .filter(|x| x.1 > 0.05)
                .collect()
        }
        Group::Place => {
            let mut words: Vec<(&str, f64)> = Vec::new();
            if let Some(pl) = place {
                if pl.z > 0.91 {
                    words.extend(list("arctic"));
                } else if pl.z > 0.6 {
                    words.extend(list("boreal"));
                } else if pl.z < -0.91 {
                    words.extend(list("antarctic"));
                } else if pl.z < -0.6 {
                    words.extend(list("austral"));
                } else if pl.z.abs() < 0.34 {
                    words.extend(list("tropic"));
                }
                if !land {
                    if pl.vent > 0.3 || v.energy == Energy::Chemo {
                        words.extend(list("sea_deep"));
                    } else if pl.land > 0.05 {
                        words.extend(list("sea_coast"));
                    } else {
                        words.extend(list("sea_open"));
                    }
                } else {
                    if pl.land < 0.3 {
                        words.extend(list("land_island"));
                    } else if pl.land < 0.7 {
                        words.extend(list("land_coast"));
                    }
                    if pl.precip > 1.5 {
                        words.extend(list("land_wet"));
                    }
                    if v.t_opt < 3.0 {
                        words.extend(list("land_cold"));
                    }
                    words.extend(list("land_any"));
                }
            } else if land {
                words.extend(list("land_unplaced"));
            } else {
                words.extend(list("sea_unplaced"));
            }
            named(&words)
        }
        Group::Substrate => {
            let mut words: Vec<(&str, f64)> = Vec::new();
            if v.energy == Energy::Chemo || v.has(ROCK_DISSOLVING) {
                words.extend(list("rock"));
            }
            if v.has(BURROWING) {
                words.extend(list("burrow"));
            }
            if v.has(LIGNIN_DECAY) {
                words.extend(list("wood_rot"));
            }
            if v.has(METHANOGENESIS) {
                words.extend(list("methane"));
            }
            if land {
                if v.water_need < 0.6 {
                    words.extend(list("land_dry"));
                } else if v.water_need > 1.6 {
                    words.extend(list("land_wet"));
                } else {
                    words.extend(list("land_mid"));
                }
            } else {
                words.extend(list("sea"));
            }
            named(&words)
        }
        Group::Habit => {
            let boost = |k: usize| if key == Some(k) { 4.0 } else { 1.0 };
            let mut words: Vec<(&str, f64)> = Vec::new();
            if v.has(PREDATION) && v.energy == Energy::Hetero {
                words.extend(boosted("predator", boost(PREDATION)));
            }
            if v.has(FLIGHT) {
                words.extend(boosted("flight", boost(FLIGHT)));
            }
            if v.has(BURROWING) {
                words.extend(boosted("burrow", boost(BURROWING)));
            }
            if v.has(TOOL_USE) {
                words.extend(boosted("tools", boost(TOOL_USE)));
            }
            if v.energy == Energy::Hetero && !v.has(PREDATION) {
                words.extend(list("grazer"));
            }
            if v.energy == Energy::Hetero && v.habitat == Habitat::Sea {
                words.extend(list("swimmer"));
            }
            if v.energy != Energy::Hetero && v.has(MULTICELLULAR) {
                words.extend(list("rooted"));
            }
            if v.has(MULTICELLULAR) {
                words.extend(list("many_celled"));
            } else {
                words.extend(list("single_celled"));
            }
            if v.pigment < -0.5 {
                words.extend(list("dark"));
            }
            named(&words)
        }
    }
}

/// A species epithet for a lineage with traits `v`, split from `parent`
/// (if any) at `place`, founded on innovation `key` (if any), agreeing with
/// a genus of gender `gender`. Avoids the epithets in `taken`, and words
/// that echo the genus name (no "Saxisoma saxatile"). None when every
/// candidate is taken; the caller then coins one.
#[allow(clippy::too_many_arguments)]
pub fn epithet(
    v: &View,
    parent: Option<&View>,
    key: Option<usize>,
    place: Option<Place>,
    genus: &str,
    gender: Gender,
    taken: &[&str],
    style_seed: u64,
    rng: &mut Rng,
) -> Option<String> {
    let pv = parent.unwrap_or(v);
    let d = |a: f64, b: f64| (a - b).abs();
    let on = |k: usize, w: f64| if v.has(k) { w } else { 0.0 };
    let habit_key = key.is_some_and(|k| matches!(k, PREDATION | FLIGHT | BURROWING | TOOL_USE));
    let mut groups: Vec<(Group, f64)> = vec![
        (Group::Colour, 0.3 + 2.0 * d(v.pigment, pv.pigment) + d(v.form[3], pv.form[3])),
        (
            Group::Climate,
            0.2 + d(v.t_opt, pv.t_opt) / 5.0 + if v.t_opt < 5.0 || v.t_opt > 30.0 { 0.6 } else { 0.0 },
        ),
        (Group::Texture, 0.3 + 2.0 * d(v.form[1], pv.form[1]) + on(HARD_PARTS, 0.3)),
        (Group::Shape, 0.3 + 2.0 * d(v.form[0], pv.form[0])),
        // Each order of magnitude of change in body mass counts.
        (Group::Size, 0.3 + 0.6 * d(v.size, pv.size)),
        (
            Group::Substrate,
            0.2 + 2.0 * d(v.water_need.ln_d(), pv.water_need.ln_d())
                + if v.energy == Energy::Chemo { 0.3 } else { 0.0 }
                + on(BURROWING, 0.4)
                + on(LIGNIN_DECAY, 0.5),
        ),
        (Group::Place, if place.is_some() { 0.7 } else { 0.2 }),
        (
            Group::Habit,
            if habit_key {
                3.0
            } else {
                0.4 + on(FLIGHT, 0.3) + on(BURROWING, 0.3) + on(TOOL_USE, 0.5)
            },
        ),
    ];
    let reg = registers(v);
    let (rb, rz) = (reg[0] + 0.5 * reg[2], reg[1] + 0.5 * reg[2]);
    let lex = adjectives();
    let genus = genus.to_lowercase();
    let echoes = |w: &str| {
        let w = w.as_bytes();
        (w.len() >= 4 && genus.as_bytes().windows(4).any(|x| x == &w[..4])) || (w.len() >= 3 && genus.as_bytes().starts_with(&w[..3]))
    };
    while !groups.is_empty() {
        let sq: Vec<(usize, f64)> = groups.iter().enumerate().map(|(i, g)| (i, g.1 * g.1)).collect();
        let gi = pick(rng, &sq)?;
        let group = groups.remove(gi).0;
        let words: Vec<(usize, f64)> = candidates(group, v, key, place)
            .into_iter()
            .filter(|&(i, _)| !taken.contains(&lex[i].form(gender)) && !echoes(lex[i].form(gender)))
            .map(|(i, w)| {
                let a = &lex[i];
                let (b, z) = (a.use_.iter().any(|u| u == "bot"), a.use_.iter().any(|u| u == "zoo"));
                let fit = match (b, z) {
                    (true, true) => 1.0,
                    (true, false) => 0.3 + 0.7 * rb / (rb + rz),
                    (false, true) => 0.3 + 0.7 * rz / (rb + rz),
                    _ => 0.5,
                };
                (i, w * fit * (0.5 + 0.5 * style(style_seed, SALT_ADJ, i).min(2.0)))
            })
            .collect();
        if let Some(i) = pick(rng, &words) {
            return Some(lex[i].form(gender).to_string());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A world's own trait steers names through its theme, like a
    /// shipped one; without one, nothing changes.
    #[test]
    fn own_traits_lend_their_theme() {
        assert_eq!(theme_bit("no such theme"), 0);
        let mut v = view(Habitat::Sea, Energy::Photo, bit(PHOTOSYNTHESIS));
        v.t_opt = 30.0;
        let plain = themes(&v, None);
        assert!(plain.iter().all(|t| t.0 != Hearth));
        v.own_themes = theme_bit("hearth");
        assert!(themes(&v, None).iter().any(|t| t.0 == Hearth));
        // Founded on it: a strong lean, as a key innovation gives.
        v.own_themes = 0;
        v.key_theme = theme_bit("hearth");
        let w = themes(&v, Some(crate::traits::MAX_TRAITS - 1)).into_iter().find(|t| t.0 == Hearth).map(|t| t.1);
        assert_eq!(w, Some(2.0));
    }

    fn view(habitat: Habitat, energy: Energy, innov: crate::traits::Mask) -> View {
        let size = if innov & bit(MULTICELLULAR) != 0 { -1.0 } else { crate::evolution::UNICELL_LOG_KG };
        View { habitat, energy, innov, t_opt: 15.0, water_need: 1.0, dispersal: 1.0, pigment: 0.0, form: [0.0; 4], size, own_themes: 0, key_theme: 0 }
    }

    #[test]
    fn lexicon_loads() {
        assert!(adjectives().len() > 300);
        assert_eq!(adjective("rugosa").map(|a| a.m.as_str()), Some("rugosus"));
    }

    /// Names are well formed, families and orders share the genus stem,
    /// and endings follow the register.
    #[test]
    fn genus_names_are_well_formed() {
        let mut rng = Rng::new(3);
        let shelled = view(Habitat::Sea, Energy::Hetero, bit(MULTICELLULAR) | bit(HARD_PARTS) | bit(PREDATION));
        for seed in 0..200 {
            let coined = if seed % 5 == 0 { Some("vash".to_string()) } else { None };
            let g = genus(&shelled, Some(HARD_PARTS), seed, coined, &mut rng);
            assert!(g.genus.chars().next().unwrap().is_uppercase(), "{g:?}");
            assert!(g.genus.chars().all(|c| c.is_ascii_alphabetic()), "{g:?}");
            assert!(!g.genus.contains("oo") || g.genus.contains("zoon"), "{g:?}");
            assert_eq!(g.genus[..3], g.family[..3], "{g:?}");
            assert_eq!(g.genus[..3], g.order[..3], "{g:?}");
            assert!(g.family.ends_with("idae") || g.family.ends_with("aceae"), "{g:?}");
            assert!(!g.etymology.is_empty());
        }
        // A microbe takes microbial or general endings, never "-therium".
        let microbe = view(Habitat::Sea, Energy::Chemo, 0);
        for seed in 0..200 {
            let g = genus(&microbe, None, seed, None, &mut rng);
            assert!(!g.genus.ends_with("therium") && !g.genus.ends_with("dendron"), "{g:?}");
        }
    }

    /// No kingdoms: a sessile, shelled photosynthesiser can draw on both
    /// registers.
    #[test]
    fn mixed_traits_mix_registers() {
        let mut rng = Rng::new(9);
        let v = view(Habitat::Sea, Energy::Photo, bit(MULTICELLULAR) | bit(HARD_PARTS) | bit(PHOTOSYNTHESIS));
        let names: Vec<GenusName> = (0..300).map(|s| genus(&v, None, s, None, &mut rng)).collect();
        assert!(names.iter().any(|g| g.family.ends_with("idae")));
        assert!(names.iter().any(|g| g.family.ends_with("aceae")));
    }

    /// Epithets agree with the genus's gender and avoid taken ones.
    #[test]
    fn epithets_agree_and_avoid_taken() {
        let mut rng = Rng::new(5);
        let v = view(Habitat::Land, Energy::Photo, bit(MULTICELLULAR) | bit(ROOTS));
        for _ in 0..200 {
            let e = epithet(&v, None, None, None, "Rhizella", Gender::F, &[], 1, &mut rng).unwrap();
            let a = adjective(&e).unwrap();
            assert_eq!(a.f, e);
        }
        let flier = view(Habitat::Land, Energy::Hetero, bit(MULTICELLULAR) | bit(FLIGHT));
        let mut seen = 0;
        for _ in 0..100 {
            let e = epithet(&flier, None, Some(FLIGHT), None, "Anemodon", Gender::M, &["volans"], 1, &mut rng).unwrap();
            assert_ne!(e, "volans");
            seen += (e == "volucer") as usize;
        }
        assert!(seen > 0, "a new flier is often named for flight");
        // No echoes of the genus: a rock-eater in "Saxisoma" is never "saxatile".
        let rock = view(Habitat::Sea, Energy::Chemo, bit(ROCK_DISSOLVING));
        for _ in 0..200 {
            let e = epithet(&rock, None, None, None, "Saxisoma", Gender::N, &[], 1, &mut rng).unwrap();
            assert!(!e.starts_with("sax"), "{e}");
        }
    }
}
