//! TOML lexicon loading (`roots.toml`, `adjectives.toml`, `epithets.toml`),
//! validation, and theme/register helpers.

use std::sync::OnceLock;

use crate::evolution::innov::*;
use crate::evolution::{Energy, Habitat};

use super::{Gender, Register, View};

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
pub(super) enum Theme {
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
pub(super) enum Lang {
    Greek,
    Latin,
}

impl Lang {
    pub(super) fn name(self) -> &'static str {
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

use Theme::*;

/// A combining form: `stem` + `link` vowel before a consonant
/// ("melan" + "o" → "Melano-"), from the dictionary word `lemma`.
pub(super) struct Root {
    pub(super) stem: String,
    pub(super) link: String,
    pub(super) lemma: String,
    pub(super) lang: Lang,
    pub(super) gloss: String,
    pub(super) theme: Theme,
}

/// A genus ending, with its gender and the stem families and orders are
/// built on ("odon" → "odont-idae"). `reg` None suits any register;
/// `needs` asks for a theme the founder must have.
pub(super) struct Ending {
    pub(super) word: String,
    pub(super) gender: Gender,
    pub(super) lemma: String,
    pub(super) lang: Lang,
    pub(super) gloss: String,
    pub(super) stem: String,
    pub(super) reg: Option<Register>,
    pub(super) needs: Option<Theme>,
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
    PARTS.get_or_init(|| parse_parts(include_str!("../../data/roots.toml")).expect("data/roots.toml parses"))
}

pub(super) fn roots() -> &'static [Root] {
    &parts().roots
}

pub(super) fn endings() -> &'static [Ending] {
    &parts().endings
}

/// Greek roots for body-plan attractors ("spiromorph").
pub(super) fn form_roots() -> &'static [String] {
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

/// How strongly each theme describes `v`; `key` is an innovation the
/// lineage is founded on, which dominates.
pub(super) fn themes(v: &View, key: Option<usize>) -> Vec<(Theme, f64)> {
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
pub(super) fn registers(v: &View) -> [f64; 3] {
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
            toml::from_str(include_str!("../../data/adjectives.toml")).expect("data/adjectives.toml parses");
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

pub(super) fn epithet_lists() -> &'static EpithetLists {
    static LISTS: OnceLock<EpithetLists> = OnceLock::new();
    LISTS.get_or_init(|| toml::from_str(include_str!("../../data/epithets.toml")).expect("data/epithets.toml parses"))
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
