//! Body plans and marks: what a specimen plate draws (`plate.rs`), as data.
//!
//! A **frame** is a drawing routine in Rust (`plate.rs`): a jellyfish bell,
//! a sea lily, a four-legged walker, a palm. Each has named numeric
//! parameters with hard bounds ([`FRAMES`]).
//!
//! A **plan** (`data/bodies.toml`, and a world's own from
//! `rules/bodies.luau`) says when a frame is used and with which parameter
//! ranges: the lineage's kind (microbe, producer, animal), habitat, traits
//! it must have, may have one of, or must lack, and its body-form axes. Of
//! the plans a lineage qualifies for, one is chosen per genus by weighted
//! rendezvous hashing, so a genus keeps its plan when unrelated plans come
//! or go, and its species share a silhouette.
//!
//! A **mark** is something a trait adds to whatever frame is drawn: eyes,
//! fur, a stinger, hands, flowers ([`MARKS`]). Mark rows tie traits to
//! marks; a plan may add marks of its own.
//!
//! Plates read all this; the simulation never does. A world's own plans and
//! marks are saved with it, like its own traits.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use crate::dmath::DetMath;
use crate::evolution::{Energy, Evolution, Habitat, Lineage, innov::MULTICELLULAR};
use crate::rng::hash_str;
use crate::traits::{LifeContext, TraitName};

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Microbe,
    Producer,
    Animal,
}

impl Kind {
    pub fn of(l: &Lineage) -> Kind {
        if !l.has(MULTICELLULAR) {
            Kind::Microbe
        } else if l.energy == Energy::Photo {
            Kind::Producer
        } else {
            Kind::Animal
        }
    }
}

/// A drawing routine and its parameters: (name, lowest, highest).
pub struct Frame {
    pub name: &'static str,
    pub kind: Kind,
    /// The only habitat it makes sense in, if any.
    pub habitat: Option<Habitat>,
    pub note: &'static str,
    pub params: &'static [(&'static str, f64, f64)],
}

use Kind::{Animal, Microbe, Producer};

/// Every frame `plate.rs` can draw. None is tied to a habitat: a bell can
/// drift through air and a lily root on land. Authored plans say where
/// Earth-like forms live; a world's own plans need not.
pub const FRAMES: &[Frame] = &[
    // Microbes, under a lens.
    Frame { name: "cells", kind: Microbe, habitat: None, note: "loose single cells: spheres or rods, alone or in short chains", params: &[("cell", 4.0, 10.0), ("count", 10.0, 28.0), ("rod", 0.0, 1.0), ("chain", 0.0, 1.0)] },
    Frame { name: "filaments", kind: Microbe, habitat: None, note: "long threads of cells", params: &[("strands", 3.0, 8.0), ("cell", 3.0, 6.0), ("curl", 0.0, 1.0)] },
    Frame { name: "spirals", kind: Microbe, habitat: None, note: "corkscrew cells", params: &[("count", 6.0, 18.0), ("turns", 1.5, 4.5), ("cell", 2.0, 4.0)] },
    Frame { name: "colony", kind: Microbe, habitat: None, note: "hollow balls of cells with daughter balls inside", params: &[("balls", 1.0, 4.0), ("radius", 0.12, 0.3), ("cells", 16.0, 48.0)] },
    Frame { name: "diatoms", kind: Microbe, habitat: None, note: "cells in ribbed glass boxes", params: &[("count", 3.0, 8.0), ("ribs", 8.0, 24.0), ("pennate", 0.0, 1.0)] },
    Frame { name: "coccoliths", kind: Microbe, habitat: None, note: "cells armoured in rings of chalk plates", params: &[("count", 3.0, 7.0), ("plates", 8.0, 16.0)] },
    // Producers.
    Frame { name: "branching", kind: Producer, habitat: None, note: "a forking body with leaves at the tips", params: &[("spread", -0.1, 0.1), ("depth", 0.0, 1.0), ("leaf", 0.7, 1.3)] },
    Frame { name: "palm", kind: Producer, habitat: None, note: "one tall stem with a crown of fronds", params: &[("height", 0.4, 0.65), ("fronds", 5.0, 11.0), ("droop", 0.2, 0.8), ("lean", -0.15, 0.15)] },
    Frame { name: "conifer", kind: Producer, habitat: None, note: "a spire of stacked tiers", params: &[("tiers", 4.0, 9.0), ("width", 0.18, 0.36), ("height", 0.5, 0.7)] },
    Frame { name: "rosette", kind: Producer, habitat: None, note: "leaves spread from one low centre", params: &[("leaves", 6.0, 14.0), ("length", 0.15, 0.32), ("width", 0.25, 0.5)] },
    Frame { name: "grass", kind: Producer, habitat: None, note: "tufts of narrow blades", params: &[("tufts", 2.0, 6.0), ("blades", 5.0, 14.0), ("height", 0.25, 0.55)] },
    Frame { name: "kelp", kind: Producer, habitat: None, note: "tall waving stipes with blades", params: &[("stipes", 1.0, 4.0), ("blades", 4.0, 12.0), ("wave", 0.1, 0.6)] },
    Frame { name: "cushion", kind: Producer, habitat: None, note: "low mounds hugging the ground", params: &[("mounds", 1.0, 4.0), ("radius", 0.1, 0.25)] },
    Frame { name: "column", kind: Producer, habitat: None, note: "ribbed water-storing columns", params: &[("arms", 0.0, 4.0), ("ribs", 4.0, 9.0), ("height", 0.4, 0.62)] },
    Frame { name: "fern", kind: Producer, habitat: None, note: "arching fronds of paired leaflets", params: &[("fronds", 3.0, 7.0), ("leaflets", 8.0, 16.0), ("arch", 0.2, 0.6), ("trunk", 0.0, 0.35)] },
    // Animals.
    Frame { name: "chain", kind: Animal, habitat: None, note: "a bilateral body of segments, head to the right", params: &[("segs", 2.0, 6.0), ("girth", 0.075, 0.105), ("length", 0.45, 0.53), ("arch", -0.02, 0.02)] },
    Frame { name: "worm", kind: Animal, habitat: None, note: "a long ringed body", params: &[("segs", 7.0, 12.0), ("girth", 0.035, 0.055), ("wave", 0.04, 0.1)] },
    Frame { name: "radial", kind: Animal, habitat: None, note: "a star or disc, alike all round", params: &[("arms", 5.0, 9.0), ("radius", 0.26, 0.32), ("depth", 0.25, 0.7)] },
    Frame { name: "shell", kind: Animal, habitat: None, note: "a coiled shell, with a foot if it crawls", params: &[("radius", 0.2, 0.28), ("turns", 2.5, 3.5), ("ribs", 8.0, 24.0), ("foot", 0.0, 1.0)] },
    Frame { name: "bell", kind: Animal, habitat: None, note: "a drifting bell trailing tentacles", params: &[("tentacles", 4.0, 14.0), ("length", 0.3, 0.55), ("dome", 0.14, 0.24), ("height", 0.5, 1.0)] },
    Frame { name: "stalk", kind: Animal, habitat: None, note: "anchored on a stalk, a crown of arms above", params: &[("height", 0.3, 0.55), ("arms", 5.0, 12.0), ("feathery", 0.0, 1.0), ("cup", 0.04, 0.08)] },
    Frame { name: "vase", kind: Animal, habitat: None, note: "a porous vase or tube, rooted to the floor", params: &[("tubes", 1.0, 3.0), ("height", 0.35, 0.6), ("width", 0.08, 0.15), ("pores", 8.0, 30.0)] },
    Frame { name: "fish", kind: Animal, habitat: None, note: "a streamlined swimmer with fins", params: &[("length", 0.5, 0.7), ("depth", 0.25, 0.5), ("fork", 0.0, 1.0), ("fins", 1.0, 3.0)] },
    Frame { name: "ray", kind: Animal, habitat: None, note: "a flat diamond with a whip tail", params: &[("span", 0.45, 0.62), ("length", 0.3, 0.42), ("tail", 0.2, 0.4)] },
    Frame { name: "quadruped", kind: Animal, habitat: None, note: "a four-legged walker", params: &[("length", 0.32, 0.45), ("girth", 0.08, 0.13), ("neck", 0.0, 0.6), ("tail", 0.1, 0.5), ("legs", 0.6, 1.6)] },
    Frame { name: "biped", kind: Animal, habitat: None, note: "a two-legged walker with free arms", params: &[("height", 0.45, 0.6), ("girth", 0.06, 0.1), ("arm", 0.6, 1.2), ("lean", 0.0, 0.7)] },
    Frame { name: "cephalopod", kind: Animal, habitat: None, note: "a mantle above a ring of arms", params: &[("mantle", 0.14, 0.24), ("arms", 6.0, 10.0), ("reach", 0.25, 0.45)] },
    Frame { name: "serpent", kind: Animal, habitat: None, note: "a long limbless body in loops", params: &[("length", 0.6, 0.8), ("girth", 0.03, 0.05), ("waves", 1.0, 2.5)] },
    Frame { name: "arthropod", kind: Animal, habitat: None, note: "jointed segments with many jointed legs", params: &[("segs", 3.0, 7.0), ("girth", 0.075, 0.11), ("legs", 3.0, 5.0), ("antennae", 0.2, 0.5)] },
];

pub fn frame(name: &str) -> Option<&'static Frame> {
    FRAMES.iter().find(|f| f.name == name)
}

/// The frame drawn when no plan applies.
pub fn default_frame(kind: Kind) -> &'static Frame {
    frame(match kind {
        Microbe => "cells",
        Producer => "branching",
        Animal => "chain",
    })
    .expect("default frames exist")
}

/// Every mark `plate.rs` can draw, with what it looks like.
pub const MARKS: &[(&str, &str)] = &[
    ("eyes", "an eye on the head; eyespots elsewhere"),
    ("big_eyes", "a large night eye"),
    ("fur", "a coat of short hairs"),
    ("feathers", "contour feathers, a crest and a tail fan; feathered wings on a flier"),
    ("many_eyes", "eyes scattered over the body"),
    ("stalk_eyes", "eyes on long stalks"),
    ("maw", "a round mouth ringed with teeth"),
    ("extra_head", "a second head"),
    ("lure", "a glowing lure on a stalk"),
    ("claw", "one great claw"),
    ("mouths", "mouths along the flank"),
    ("veins", "veins showing through the skin"),
    ("tendrils", "grasping tendrils"),
    ("armour", "jointed plates across the back"),
    ("backbone", "a ridge of vertebrae"),
    ("spines", "long spines"),
    ("mottle", "camouflage blotches"),
    ("stripes", "bands across the body"),
    ("eyespots", "a false eye on the flank"),
    ("glow", "light organs along the flank"),
    ("ears", "large ears"),
    ("tentacles", "tentacles at the head"),
    ("stinger", "a sting at the tail, or fangs"),
    ("hands", "grasping hands"),
    ("thumbs", "opposable thumbs on the hands"),
    ("tool", "a tool held in the hand"),
    ("blade", "a forged blade held in the hand"),
    ("wings", "wings"),
    ("gliding", "a gliding membrane"),
    ("school", "others of its kind behind it"),
    ("group", "two more of its kind behind it"),
    ("colony", "workers on the ground"),
    ("eggs", "a clutch of shelled eggs"),
    ("young", "a young one beside it"),
    ("teeth", "a jaw of grinding teeth"),
    ("larva", "its larva below it"),
    ("suckers", "a ring of suckers at the mouth"),
    ("filter", "a comb of filtering bristles"),
    ("reef", "reef coral underfoot"),
    ("burrow", "tunnels below the ground"),
    ("crop", "a row of tended plants"),
    ("glyphs", "a line of written signs"),
    ("fire", "a small fire"),
    ("roots", "roots below the ground"),
    ("spores", "a cloud of spores"),
    ("flowers", "flowers at the tips"),
    ("fruit", "hanging fruit"),
    ("thorns", "thorns along the stems"),
    ("trap", "toothed trap leaves"),
    ("bark", "furrowed bark"),
    ("cones", "cones at the tips"),
    ("needles", "needle tufts at the tips"),
    ("hyphae", "fungal threads among the roots"),
    ("crust", "lichen crust on the stems"),
    ("litter", "fallen leaves"),
    ("vesicles", "gas bubbles inside the cells"),
    ("endospore", "a resting spore inside each cell"),
    ("cilia", "a fringe of beating hairs"),
];

/// The static name of a mark, if it is one.
pub fn mark(name: &str) -> Option<&'static str> {
    MARKS.iter().find(|m| m.0 == name).map(|m| m.0)
}

fn one() -> f64 {
    1.0
}

/// When a frame is used, and with which parameter ranges.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    pub slug: String,
    /// What the field guide calls it: "sea lily", "four-legged walker".
    pub name: String,
    #[serde(default)]
    pub note: String,
    pub kind: Kind,
    pub frame: String,
    /// "sea" or "land"; any when absent.
    #[serde(default)]
    pub habitat: Option<String>,
    /// Trait slugs: all needed, at least one needed (when listed), none
    /// allowed.
    #[serde(default)]
    pub requires: Vec<String>,
    #[serde(default)]
    pub any: Vec<String>,
    #[serde(default)]
    pub lacks: Vec<String>,
    /// Body-form axes "a".."d" (`Lineage::form`, −1.5..1.5): [lo, hi].
    #[serde(default)]
    pub form: BTreeMap<String, [f64; 2]>,
    #[serde(default = "one")]
    pub weight: f64,
    /// Frame parameters: [lo, hi] inside the frame's bounds; a genus draws
    /// its value from the range. Unlisted parameters use the full bounds.
    #[serde(default)]
    pub params: BTreeMap<String, [f64; 2]>,
    /// Marks drawn on every lineage with this plan.
    #[serde(default)]
    pub marks: Vec<String>,
    /// Made for this world by the rules.
    #[serde(default)]
    pub generated: bool,
}

/// A trait's mark: lineages with `trait` get `mark`, if of one of `kinds`
/// (any kind when empty).
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MarkRow {
    #[serde(rename = "trait")]
    pub trait_slug: String,
    pub mark: String,
    #[serde(default)]
    pub kinds: Vec<Kind>,
    /// Other traits it also needs (feathers: insulation with flight).
    #[serde(default)]
    pub with: Vec<String>,
    /// Marks it replaces when it applies (feathers replace fur).
    #[serde(default)]
    pub replaces: Vec<String>,
}

/// What the rules return for a world.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorldBodies {
    #[serde(default)]
    pub plans: Vec<Plan>,
    #[serde(default)]
    pub marks: Vec<MarkRow>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    plan: Vec<Plan>,
    mark: Vec<MarkRow>,
}

/// Check a plan. `known` says whether a trait slug exists. A generated plan's
/// parameter ranges are clipped to the frame's bounds; an authored one's
/// must already fit.
pub fn check_plan(p: &mut Plan, known: &dyn Fn(&str) -> bool) -> Result<(), String> {
    let what = format!("plan `{}`", p.slug);
    if p.slug.is_empty() || p.name.trim().is_empty() {
        return Err(format!("{what}: needs a slug and a name"));
    }
    let f = frame(&p.frame).ok_or_else(|| format!("{what}: no frame `{}`", p.frame))?;
    if f.kind != p.kind {
        return Err(format!("{what}: frame `{}` draws {:?}, not {:?}", f.name, f.kind, p.kind));
    }
    let habitat = p
        .habitat
        .as_deref()
        .map(|h| Habitat::from_name(h).ok_or_else(|| format!("{what}: habitat `{h}` (sea or land)")))
        .transpose()?;
    if let Some(fh) = f.habitat
        && habitat != Some(fh)
    {
        return Err(format!("{what}: frame `{}` needs habitat {}", f.name, fh.as_str()));
    }
    for s in p.requires.iter().chain(&p.any).chain(&p.lacks) {
        if !known(s) {
            return Err(format!("{what}: no trait `{s}`"));
        }
    }
    for (k, r) in &p.form {
        if !["a", "b", "c", "d"].contains(&k.as_str()) || r[0].partial_cmp(&r[1]).is_none_or(|o| o.is_gt()) {
            return Err(format!("{what}: form `{k}` (axes a..d, lo ≤ hi)"));
        }
    }
    if !(p.weight > 0.0 && p.weight <= 10.0) {
        return Err(format!("{what}: weight {} (0 < w ≤ 10)", p.weight));
    }
    for (k, r) in p.params.iter_mut() {
        let Some(&(_, lo, hi)) = f.params.iter().find(|q| q.0 == k) else {
            return Err(format!("{what}: frame `{}` has no parameter `{k}`", f.name));
        };
        if p.generated {
            r[0] = r[0].clamp(lo, hi);
            r[1] = r[1].clamp(lo, hi);
        }
        if !(r[0] <= r[1] && r[0] >= lo && r[1] <= hi) {
            return Err(format!("{what}: `{k}` = [{}, {}] outside {lo}..{hi}", r[0], r[1]));
        }
    }
    for m in &p.marks {
        if mark(m).is_none() {
            return Err(format!("{what}: no mark `{m}`"));
        }
    }
    Ok(())
}

pub fn check_mark(m: &MarkRow, known: &dyn Fn(&str) -> bool) -> Result<(), String> {
    for t in std::iter::once(&m.trait_slug).chain(&m.with) {
        if !known(t) {
            return Err(format!("mark for `{t}`: no such trait"));
        }
    }
    if let Some(r) = m.replaces.iter().find(|r| mark(r).is_none()) {
        return Err(format!("mark `{}` replaces `{r}`: no such mark", m.mark));
    }
    if mark(&m.mark).is_none() {
        return Err(format!("mark `{}` for `{}`: no such mark", m.mark, m.trait_slug));
    }
    Ok(())
}

fn parse(text: &str) -> Result<(Vec<Plan>, Vec<MarkRow>), String> {
    let f: File = toml::from_str(text).map_err(|e| e.to_string())?;
    let authored = crate::traits::authored();
    let known = |s: &str| authored.iter().any(|t| t.slug == s);
    let mut plans = f.plan;
    let mut seen = std::collections::HashSet::new();
    for p in plans.iter_mut() {
        check_plan(p, &known)?;
        if !seen.insert(p.slug.clone()) {
            return Err(format!("plan `{}` twice", p.slug));
        }
    }
    for m in &f.mark {
        check_mark(m, &known)?;
    }
    Ok((plans, f.mark))
}

/// Check `data/bodies.toml`-style text as the game reads it: returns the
/// plan and mark counts. For tests and the headless checker.
pub fn check(text: &str) -> Result<(usize, usize), String> {
    parse(text).map(|(p, m)| (p.len(), m.len()))
}

static DATA: OnceLock<(Vec<Plan>, Vec<MarkRow>)> = OnceLock::new();

fn data() -> &'static (Vec<Plan>, Vec<MarkRow>) {
    DATA.get_or_init(|| parse(include_str!("../data/bodies.toml")).unwrap_or_else(|e| panic!("data/bodies.toml: {e}")))
}

/// The authored plans (`data/bodies.toml`).
pub fn plans() -> &'static [Plan] {
    &data().0
}

/// The authored trait marks.
pub fn marks() -> &'static [MarkRow] {
    &data().1
}

/// The plan a lineage is drawn with (none: its kind's default frame).
pub struct Chosen<'a> {
    pub plan: Option<&'a Plan>,
    pub frame: &'static Frame,
}

/// The frames, for the rules' context.
#[derive(Clone, Debug, serde::Serialize)]
pub struct FrameInfo {
    pub name: String,
    pub kind: Kind,
    pub habitat: Option<String>,
    pub note: String,
    pub params: BTreeMap<String, [f64; 2]>,
}

/// What `rules.bodies` is told.
#[derive(Clone, Debug, serde::Serialize)]
pub struct BodyContext {
    #[serde(flatten)]
    pub life: LifeContext,
    pub frames: Vec<FrameInfo>,
    pub marks: Vec<String>,
    /// This world's own traits.
    pub own_traits: Vec<TraitName>,
    /// The authored plans' slugs (a world's own must differ).
    pub plans: Vec<String>,
}

pub fn frame_infos() -> Vec<FrameInfo> {
    FRAMES
        .iter()
        .map(|f| FrameInfo {
            name: f.name.into(),
            kind: f.kind,
            habitat: f.habitat.map(|h| h.as_str().into()),
            note: f.note.into(),
            params: f.params.iter().map(|&(k, lo, hi)| (k.to_string(), [lo, hi])).collect(),
        })
        .collect()
}

/// A number in (0, 1] from a hash.
fn unit(h: u64) -> f64 {
    let mut z = h.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^= z >> 31;
    ((z >> 11) as f64 + 1.0) / (1u64 << 53) as f64
}

impl Evolution {
    fn has_slug(&self, l: &Lineage, slug: &str) -> bool {
        self.table().position(slug).is_some_and(|k| l.has(k))
    }

    fn fits(&self, p: &Plan, kind: Kind, l: &Lineage) -> bool {
        if p.kind != kind {
            return false;
        }
        if p.habitat.as_deref().and_then(Habitat::from_name).is_some_and(|h| h != l.habitat) {
            return false;
        }
        if !p.requires.iter().all(|s| self.has_slug(l, s)) {
            return false;
        }
        if !p.any.is_empty() && !p.any.iter().any(|s| self.has_slug(l, s)) {
            return false;
        }
        if p.lacks.iter().any(|s| self.has_slug(l, s)) {
            return false;
        }
        p.form.iter().all(|(k, r)| {
            let i = (k.as_bytes()[0] - b'a') as usize;
            (r[0]..=r[1]).contains(&l.form[i])
        })
    }

    /// Every plan this world draws from: the authored ones, then its own.
    pub fn all_plans(&self) -> impl Iterator<Item = &Plan> {
        plans().iter().chain(&self.bodies)
    }

    /// The plate's own seed, its genus seed, and the lineage as drawn (a
    /// convergent body plan takes the attractor's form and seed, so it looks
    /// the same whoever reaches it).
    pub fn plate_seeds<'a>(&self, l: &'a Lineage) -> (u64, u64, std::borrow::Cow<'a, Lineage>) {
        let seed = self.name_style ^ (l.node as u64 + 1).wrapping_mul(0x2545_f491_4f6c_dd1d);
        let genus_seed = self.name_style ^ (l.genus as u64 + 7).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        match l.converged.and_then(|k| self.attractors.get(k as usize).map(|a| (k, a))) {
            Some((k, a)) => {
                let mut c = l.clone();
                c.form = a.form;
                (seed, self.name_style ^ (k as u64 + 1).wrapping_mul(0xa7c0_93e5_11d5_f00d), std::borrow::Cow::Owned(c))
            }
            None => (seed, genus_seed, std::borrow::Cow::Borrowed(l)),
        }
    }

    /// The plan lineage `l` is drawn with, for a genus seeded `genus_seed`
    /// (`Evolution::plate_seeds`).
    pub fn choose_body(&self, l: &Lineage, genus_seed: u64) -> Chosen<'_> {
        let kind = Kind::of(l);
        let mut best: Option<(f64, &Plan)> = None;
        for p in self.all_plans() {
            if !self.fits(p, kind, l) {
                continue;
            }
            // Weighted rendezvous: the smallest −ln(u)/w wins.
            let score = -unit(genus_seed ^ hash_str(&p.slug)).ln_d() / p.weight;
            if best.is_none_or(|b| score < b.0) {
                best = Some((score, p));
            }
        }
        match best {
            Some((_, p)) => Chosen { plan: Some(p), frame: frame(&p.frame).expect("checked") },
            None => Chosen { plan: None, frame: default_frame(kind) },
        }
    }

    /// The marks drawn on `l`: its traits' marks, then its plan's.
    pub fn marks_for(&self, l: &Lineage, plan: Option<&Plan>) -> Vec<&'static str> {
        let kind = Kind::of(l);
        let mut out: Vec<&'static str> = Vec::new();
        let mut replaced: Vec<&str> = Vec::new();
        for m in marks().iter().chain(&self.body_marks) {
            if (m.kinds.is_empty() || m.kinds.contains(&kind))
                && self.has_slug(l, &m.trait_slug)
                && m.with.iter().all(|t| self.has_slug(l, t))
                && let Some(name) = mark(&m.mark)
                && !out.contains(&name)
            {
                out.push(name);
                replaced.extend(m.replaces.iter().map(|r| r.as_str()));
            }
        }
        out.retain(|m| !replaced.contains(m));
        for m in plan.iter().flat_map(|p| &p.marks) {
            if let Some(name) = mark(m)
                && !out.contains(&name)
            {
                out.push(name);
            }
        }
        out
    }

    /// The name of the body plan `l` is drawn with ("sea lily"), if any.
    pub fn body_plan_name(&self, l: &Lineage) -> Option<String> {
        let (_, genus_seed, l) = self.plate_seeds(l);
        self.choose_body(&l, genus_seed).plan.map(|p| p.name.clone())
    }

    /// Add plans and marks made for this world by the rules (once, when it
    /// is made). Each is checked; refused ones come back as notes.
    pub fn add_bodies(&mut self, b: WorldBodies) -> Vec<String> {
        const MAX: usize = 16;
        let mut notes = Vec::new();
        let slugs: Vec<String> = self.table().iter().map(|t| t.slug.clone()).collect();
        let known = |s: &str| slugs.iter().any(|t| t == s);
        for mut p in b.plans {
            p.generated = true;
            if self.bodies.len() >= MAX {
                notes.push(format!("plan `{}`: this world has {MAX} already", p.slug));
                continue;
            }
            if self.all_plans().any(|q| q.slug == p.slug) {
                notes.push(format!("plan `{}`: that slug is taken", p.slug));
                continue;
            }
            match check_plan(&mut p, &known) {
                Ok(()) => self.bodies.push(p),
                Err(e) => notes.push(e),
            }
        }
        for m in b.marks {
            if self.body_marks.len() >= MAX {
                break;
            }
            match check_mark(&m, &known) {
                Ok(()) => self.body_marks.push(m),
                Err(e) => notes.push(e),
            }
        }
        notes
    }
}
