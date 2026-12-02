//! Field-guide entries: a short generated account of a lineage, from its
//! traits and from what the simulation knows about it (DESIGN.md,
//! "Planned: scientific names, milestones and an interactive tree",
//! part 3).
//!
//! An entry reads like a naturalist's notes: appearance, range, ecology,
//! history, the name's origin, and a Latin diagnosis line. Words come from
//! the same lexicon as the epithets, so a name and its description agree.
//! Entries are made on demand (when a card opens), from a hash of the world
//! and the lineage: they never touch the simulation's random streams.

use crate::dmath::DetMath;
use crate::evolution::innov::*;
use crate::evolution::{Energy, Evolution, Habitat, Lineage, ROOT, Rank, article};
use crate::names::{self, Gender, Group, View};
use crate::rng::Rng;

/// One lineage's entry. Each field is a finished sentence or two.
#[derive(Clone, Debug, Default)]
pub struct Entry {
    /// "Lycotherium flabellatum".
    pub name: String,
    /// Class › order › family › genus.
    pub taxonomy: String,
    pub appearance: String,
    pub range: String,
    pub ecology: String,
    pub history: String,
    /// Where the genus and species names come from.
    pub etymology: String,
    /// In Latin, as species descriptions have: "Corpus rugosum, ovatum,
    /// fuscum; margine dentato."
    pub diagnosis: String,
}

impl Entry {
    /// The entry as plain text, one paragraph per part.
    pub fn text(&self) -> String {
        [
            format!("{} ({})", self.name, self.taxonomy),
            self.appearance.clone(),
            self.range.clone(),
            self.ecology.clone(),
            self.history.clone(),
            self.etymology.clone(),
            self.diagnosis.clone(),
        ]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
    }
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

/// A body mass, log10 kg, in words: "3 g", "40 kg", "2 t".
fn mass_words(log_kg: f64) -> String {
    let kg = 10f64.powf_d(log_kg);
    let round = |x: f64| if x >= 10.0 { format!("{x:.0}") } else { format!("{x:.1}") };
    if kg >= 1000.0 {
        format!("{} t", round(kg / 1000.0))
    } else if kg >= 1.0 {
        format!("{} kg", round(kg))
    } else if kg >= 1e-3 {
        format!("{} g", round(kg * 1e3))
    } else if kg >= 1e-6 {
        format!("{} mg", round(kg * 1e6))
    } else {
        format!("{} µg", round(kg * 1e9))
    }
}

/// "a, b and c".
fn list(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [a] => a.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// A latitude band from the polar component of a direction.
fn band(z: f64, sea: bool) -> &'static str {
    match (z, sea) {
        (z, true) if z > 0.85 => "the northern polar seas",
        (z, false) if z > 0.85 => "the far north",
        (z, true) if z > 0.5 => "the cold northern seas",
        (z, false) if z > 0.5 => "the cold north",
        (z, true) if z > 0.26 => "the temperate northern seas",
        (z, false) if z > 0.26 => "the temperate north",
        (z, true) if z > -0.26 => "the tropical seas",
        (z, false) if z > -0.26 => "the tropics",
        (z, true) if z > -0.5 => "the temperate southern seas",
        (z, false) if z > -0.5 => "the temperate south",
        (z, true) if z > -0.85 => "the cold southern seas",
        (z, false) if z > -0.85 => "the cold south",
        (_, true) => "the southern polar seas",
        (_, false) => "the far south",
    }
}

impl Evolution {
    /// The field-guide entry for living lineage `l`.
    pub fn field_guide(&self, l: &Lineage) -> Entry {
        let v = View::of(l);
        let mut rng = Rng::new(self.name_style ^ (l.node as u64 + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let genus = &self.taxa[l.genus as usize];
        let taxonomy = [Rank::Class, Rank::Order, Rank::Family]
            .iter()
            .map(|&r| self.taxon_at(l.genus, r))
            .filter(|&t| self.taxa[t as usize].rank != Rank::Genus)
            .fold(Vec::<u32>::new(), |mut acc, t| {
                if !acc.contains(&t) {
                    acc.push(t);
                }
                acc
            })
            .iter()
            .map(|&t| self.taxa[t as usize].name.clone())
            .collect::<Vec<_>>()
            .join(" › ");
        Entry {
            name: l.name.clone(),
            taxonomy,
            appearance: self.guide_appearance(l, &v, &mut rng),
            range: self.guide_range(l),
            ecology: self.guide_ecology(l),
            history: self.guide_history(l),
            etymology: self.guide_etymology(l, genus.etymology.as_str()),
            diagnosis: diagnosis(&v, &mut rng),
        }
    }

    fn guide_appearance(&self, l: &Lineage, v: &View, rng: &mut Rng) -> String {
        let word = |g: Group, rng: &mut Rng| names::word(g, v, rng).map(|a| a.english().to_string());
        let body = l.body(&self.attractors);
        let size = word(Group::Size, rng).unwrap_or_else(|| "small".into());
        let texture = word(Group::Texture, rng);
        let shape = word(Group::Shape, rng);
        let colour = word(Group::Colour, rng);
        let mut s = format!("{} {size} {body}", capitalize(article(&size)));
        let looks: Vec<String> = [texture, shape].into_iter().flatten().collect();
        if !looks.is_empty() {
            s += &format!(", {}", list(&looks));
        }
        if let Some(c) = colour {
            s += &format!(", {c} in colour");
        }
        s += ".";
        let parts: Vec<String> = [
            (HARD_PARTS, "a mineral shell"),
            (ROOTS, "roots"),
            (LIGNIN, "a woody stem"),
            (FLIGHT, "wings"),
            (BURROWING, "digging limbs"),
            (SPORES, "drifting spores"),
            (REFLECTIVE, "a mirror-bright coat"),
            (DARK_PIGMENT, "a dark sunscreen pigment"),
            (ANTIFREEZE, "antifreeze in its tissues"),
            (TOOL_USE, "grasping hands"),
            (EYES, "keen eyes"),
            (ENDOTHERMY, "warm blood"),
            (SOCIALITY, "a society of its own kind"),
            (LANGUAGE, "speech"),
        ]
        .iter()
        .filter(|(k, _)| l.has(*k))
        .map(|(_, p)| p.to_string())
        .collect();
        if !parts.is_empty() {
            s += &format!(" It has {}.", list(&parts));
        }
        if !l.has(MULTICELLULAR) {
            s += " Each one is a single cell; only their numbers make them visible.";
        } else {
            s += &format!(" Adults weigh about {}.", mass_words(l.size));
        }
        s
    }

    fn guide_range(&self, l: &Lineage) -> String {
        let occupied: Vec<usize> = (0..l.pop.len()).filter(|&r| l.pop[r] > 1e-3).collect();
        if occupied.is_empty() {
            return "Too rare to map.".into();
        }
        let sea = l.habitat == Habitat::Sea;
        let (mut lo, mut hi) = (f64::MAX, f64::MIN);
        for &r in &occupied {
            let z = self.mesh.pos[r][2];
            lo = lo.min(z);
            hi = hi.max(z);
        }
        let share = occupied.len() as f64 / l.pop.len() as f64;
        let spread = if share > 0.3 {
            "Widespread"
        } else if share > 0.08 {
            "Common"
        } else if share > 0.02 {
            "Local"
        } else {
            "Rare"
        };
        let (a, b) = (band(hi, sea), band(lo, sea));
        let span = if a == b { format!("in {a}") } else { format!("from {a} to {b}") };
        let place = match (l.habitat, l.energy) {
            (Habitat::Sea, Energy::Chemo) => " around hot vents on the sea floor",
            (Habitat::Land, _) if l.water_need < 0.5 => " in dry country",
            (Habitat::Land, _) if l.water_need > 2.0 => " in wet country",
            _ => "",
        };
        format!(
            "{spread}{place} {span}, in {} of {} regions; it does best near {:.0} °C.",
            occupied.len(),
            l.pop.len(),
            l.t_opt
        )
    }

    /// The living lineage sharing most ground with `l` among those `keep`
    /// accepts.
    fn guide_neighbour(&self, l: &Lineage, keep: impl Fn(&Lineage) -> bool) -> Option<&Lineage> {
        self.lineages
            .iter()
            .filter(|o| o.node != l.node && keep(o))
            .map(|o| (o, l.pop.iter().zip(&o.pop).map(|(&a, &b)| a.min(b) as f64).sum::<f64>()))
            .filter(|x| x.1 > 0.0)
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .map(|x| x.0)
    }

    fn guide_ecology(&self, l: &Lineage) -> String {
        // Each neighbour is named once: the first relation that fits it.
        let mut named: Vec<u32> = Vec::new();
        let mut find = |keep: &dyn Fn(&Lineage) -> bool| -> Option<&str> {
            let o = self.guide_neighbour(l, |o| !named.contains(&o.node) && keep(o))?;
            named.push(o.node);
            Some(o.name.as_str())
        };
        let same = l.habitat;
        let mut s = match l.energy {
            Energy::Photo => "It lives on sunlight".to_string(),
            Energy::Chemo if l.has(METHANOGENESIS) => "It makes methane from hydrogen and carbon dioxide".into(),
            Energy::Chemo if l.habitat == Habitat::Sea => "It lives on chemical energy from vents and rock".into(),
            Energy::Chemo => "It lives on chemical energy from rock".into(),
            Energy::Hetero => {
                let food = if l.has(LIGNIN_DECAY) {
                    find(&|o| o.has(LIGNIN)).map(|n| format!("It rots the wood of {n}"))
                } else if l.has(PREDATION) {
                    find(&|o| o.energy == Energy::Hetero && o.habitat == same).map(|n| format!("It hunts {n}"))
                } else {
                    None
                };
                food.or_else(|| {
                    find(&|o| o.energy != Energy::Hetero && o.habitat == same).map(|n| format!("It grazes on {n}"))
                })
                .unwrap_or_else(|| "It feeds on whatever drifts its way".into())
            }
        };
        let mut more: Vec<String> = Vec::new();
        if same == Habitat::Sea
            && !l.has(HARD_PARTS)
            && let Some(n) = find(&|o| o.habitat == Habitat::Sea && o.has(HARD_PARTS))
        {
            more.push(format!("shelters in reefs built by {n}"));
        }
        if let Some(n) = find(&|o| o.energy == Energy::Hetero && o.has(PREDATION) && o.habitat == same) {
            more.push(format!("is hunted by {n}"));
        }
        if let Some(n) = find(&|o| o.energy == l.energy && o.habitat == same) {
            more.push(format!("competes with {n}"));
        }
        if !more.is_empty() {
            s += &format!(", {}", list(&more));
        }
        s + "."
    }

    fn guide_history(&self, l: &Lineage) -> String {
        let node = &self.tree[l.node as usize];
        let mut s = if node.parent == ROOT {
            "One of this world's founding lineages.".to_string()
        } else {
            let parent = &self.tree[node.parent as usize];
            let fate = match parent.died_myr {
                Some(t) => format!(", which died out at {t:.1} Myr"),
                None => String::new(),
            };
            format!("Descended from {} at {:.1} Myr{fate}.", parent.name, node.born_myr)
        };
        let own: Vec<String> = self
            .events
            .iter()
            .filter(|e| e.node == Some(l.node))
            .filter_map(|e| e.text.strip_prefix(l.name.as_str()).map(|t| format!("it{t}")))
            .take(3)
            .collect();
        if !own.is_empty() {
            s += &format!(" {}.", capitalize(&list(&own)));
        }
        let survived: Vec<String> =
            self.eras.iter().filter(|e| e.end_myr > node.born_myr).map(|e| format!("the end of the {}", e.name)).collect();
        if !survived.is_empty() {
            s += &format!(" It survived {}.", list(&survived));
        }
        s
    }

    fn guide_etymology(&self, l: &Lineage, genus_etym: &str) -> String {
        let (genus, epithet) = l.name.split_once(' ').unwrap_or((l.name.as_str(), ""));
        let mut s = format!("{genus}: {genus_etym}.");
        if let Some(a) = names::adjective(epithet) {
            s += &format!(" {epithet}: Latin, '{}'.", a.gloss);
        } else if !epithet.is_empty() {
            s += &format!(" {epithet}: a word in this world's own tongue.");
        }
        s
    }
}

/// A Latin diagnosis: a noun for the body, adjectives agreeing with it,
/// and a margin clause in the ablative ("Testa rugosa, ovata, fusca;
/// margine dentato.").
fn diagnosis(v: &View, rng: &mut Rng) -> String {
    let (noun, gender) = if !v.has(MULTICELLULAR) {
        ("Cellula", Gender::F)
    } else if v.has(HARD_PARTS) {
        ("Testa", Gender::F)
    } else if v.energy == Energy::Photo && v.has(LIGNIN) {
        ("Truncus", Gender::M)
    } else if v.energy == Energy::Photo && v.has(ROOTS) {
        ("Frons", Gender::F)
    } else if v.energy == Energy::Photo {
        ("Thallus", Gender::M)
    } else {
        ("Corpus", Gender::N)
    };
    let words: Vec<String> = [Group::Texture, Group::Shape, Group::Colour]
        .iter()
        .filter_map(|&g| names::word(g, v, rng))
        .map(|a| a.form(gender).to_string())
        .fold(Vec::new(), |mut acc, w| {
            if !acc.contains(&w) {
                acc.push(w);
            }
            acc
        });
    let mut s = format!("{noun} {}", words.join(", "));
    if let Some(m) = names::word(Group::Shape, v, rng).and_then(|a| a.ablative_m())
        && !words.iter().any(|w| w.starts_with(&m[..m.len().min(4)]))
    {
        s += &format!("; margine {m}");
    }
    s + "."
}

#[cfg(test)]
mod tests {
    use crate::{Params, World};

    /// Every living lineage gets a complete entry, and making entries
    /// changes nothing in the world.
    #[test]
    fn entries_are_complete_and_harmless() {
        let mut w = World::new(4, 3, Params::default());
        for _ in 0..30 {
            w.step(1e5);
        }
        let before = w.snapshot_bytes().unwrap();
        for l in &w.life.lineages {
            let e = w.life.field_guide(l);
            assert!(!e.appearance.is_empty() && !e.range.is_empty() && !e.ecology.is_empty(), "{e:?}");
            assert!(e.diagnosis.ends_with('.') && e.etymology.contains(':'), "{e:?}");
            assert!(!e.taxonomy.is_empty(), "{e:?}");
        }
        assert!(w.snapshot_bytes().unwrap() == before, "entries must not change the world");
    }
}
