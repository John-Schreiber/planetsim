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
use crate::encyclopedia::{Rich, Style, Topic, list, trait_link, word_link};
use crate::traits as sim_traits;
use crate::evolution::{Energy, Evolution, Habitat, Lineage, ROOT, article};
use crate::look::Look;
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
fn plain_list(items: &[String]) -> String {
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

/// A lineage's entry as linked text (`encyclopedia.rs`): the same words as
/// `Entry`, with names, traits and descriptive words as links.
#[derive(Clone, Debug, Default)]
pub struct RichEntry {
    pub taxonomy: Rich,
    pub appearance: Rich,
    pub range: Rich,
    pub ecology: Rich,
    pub history: Rich,
    pub etymology: Rich,
    pub diagnosis: Rich,
}

impl Evolution {
    /// The field-guide entry for living lineage `l`.
    pub fn field_guide(&self, l: &Lineage) -> Entry {
        let r = self.field_guide_rich(l);
        Entry {
            name: l.name.clone(),
            taxonomy: r.taxonomy.plain(),
            appearance: r.appearance.plain(),
            range: r.range.plain(),
            ecology: r.ecology.plain(),
            history: r.history.plain(),
            etymology: r.etymology.plain(),
            diagnosis: r.diagnosis.plain(),
        }
    }

    /// The entry for living lineage `l` as linked text.
    pub fn field_guide_rich(&self, l: &Lineage) -> RichEntry {
        let v = View::of(l);
        let (look, mut rng) = self.look_and_rng(l);
        let genus = &self.taxa[l.genus as usize];
        RichEntry {
            taxonomy: self.taxonomy_rich(l.genus),
            appearance: self.guide_appearance(l, &look),
            range: Rich::text(self.guide_range(l)),
            ecology: self.guide_ecology(l),
            history: self.guide_history(l),
            etymology: self.guide_etymology(l, genus.etymology.as_str()),
            diagnosis: diagnosis(&v, &look, &mut rng),
        }
    }

    fn guide_appearance(&self, l: &Lineage, look: &Look) -> Rich {
        let body = l.body(&self.attractors);
        let size = look.word(Group::Size);
        let size_text = size.map_or_else(|| "small".to_string(), |a| a.english().to_string());
        let texture = look.word(Group::Texture);
        let shape = look.word(Group::Shape);
        let colour = look.word(Group::Colour);
        let mut s = Rich::text(format!("{} ", capitalize(article(&size_text))));
        match size {
            Some(a) => {
                s.append(word_link(a, a.english(), Style::Word));
            }
            None => {
                s.push(size_text);
            }
        }
        s.push(format!(" {body}"));
        let looks: Vec<Rich> = [texture, shape].into_iter().flatten().map(|a| word_link(a, a.english(), Style::Word)).collect();
        if !looks.is_empty() {
            s.push(", ");
            s.append(list(looks));
        }
        if let Some(c) = colour {
            s.push(", ");
            s.append(word_link(c, c.english(), Style::Word));
            s.push(" in colour");
        }
        s.push(".");
        if let Some(plan) = self.body_plan_name(l) {
            s.push(format!(" Body plan: {}.", plan));
        }
        let parts: Vec<Rich> = [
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
            (FIRE_USE, "the knack of keeping fire"),
        ]
        .iter()
        .filter(|(k, _)| l.has(*k))
        .map(|&(k, p)| trait_link(k, p))
        .collect();
        // Later traits bring their own wording; a world's own use their
        // name. A long list reads as a catalogue, so the guide stops at six.
        let mut parts = parts;
        let table = self.table();
        for k in sim_traits::NAMED..table.len() {
            if parts.len() >= 6 {
                break;
            }
            let t = table.get(k);
            let phrase = if t.generated { t.name.as_str() } else { t.phrase.as_str() };
            if l.has(k) && !phrase.is_empty() {
                parts.push(self.trait_link(k, phrase));
            }
        }
        if !parts.is_empty() {
            s.push(" It has ");
            s.append(list(parts));
            s.push(".");
        }
        if !l.has(MULTICELLULAR) {
            s.push(" Each one is a single cell; only their numbers make them visible.");
        } else {
            s.push(format!(" Adults weigh about {}.", mass_words(l.size)));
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

    fn guide_ecology(&self, l: &Lineage) -> Rich {
        // Each neighbour is named once: the first relation that fits it.
        let mut named: Vec<u32> = Vec::new();
        let mut find = |keep: &dyn Fn(&Lineage) -> bool| -> Option<Rich> {
            let o = self.guide_neighbour(l, |o| !named.contains(&o.node) && keep(o))?;
            named.push(o.node);
            Some(self.lineage_link(o.node))
        };
        let lead = |words: &str, n: Rich| {
            let mut r = Rich::text(words);
            r.append(n);
            r
        };
        let same = l.habitat;
        let mut s = match l.energy {
            Energy::Photo => Rich::text("It lives on sunlight"),
            Energy::Chemo if l.has(METHANOGENESIS) => Rich::text("It makes methane from hydrogen and carbon dioxide"),
            Energy::Chemo if l.habitat == Habitat::Sea => Rich::text("It lives on chemical energy from vents and rock"),
            Energy::Chemo => Rich::text("It lives on chemical energy from rock"),
            Energy::Hetero => {
                let food = if l.has(LIGNIN_DECAY) {
                    find(&|o| o.has(LIGNIN)).map(|n| lead("It rots the wood of ", n))
                } else if l.has(PREDATION) {
                    find(&|o| o.energy == Energy::Hetero && o.habitat == same).map(|n| lead("It hunts ", n))
                } else {
                    None
                };
                food.or_else(|| find(&|o| o.energy != Energy::Hetero && o.habitat == same).map(|n| lead("It grazes on ", n)))
                    .unwrap_or_else(|| Rich::text("It feeds on whatever drifts its way"))
            }
        };
        let mut more: Vec<Rich> = Vec::new();
        if same == Habitat::Sea
            && !l.has(HARD_PARTS)
            && let Some(n) = find(&|o| o.habitat == Habitat::Sea && o.has(HARD_PARTS))
        {
            more.push(lead("shelters in reefs built by ", n));
        }
        if let Some(n) = find(&|o| o.energy == Energy::Hetero && o.has(PREDATION) && o.habitat == same) {
            more.push(lead("is hunted by ", n));
        }
        if let Some(n) = find(&|o| o.energy == l.energy && o.habitat == same) {
            more.push(lead("competes with ", n));
        }
        if !more.is_empty() {
            s.push(", ");
            s.append(list(more));
        }
        s.push(".");
        s
    }

    fn guide_history(&self, l: &Lineage) -> Rich {
        let node = &self.tree[l.node as usize];
        let mut s = if node.parent == ROOT {
            Rich::text("One of this world's founding lineages.")
        } else {
            let parent = &self.tree[node.parent as usize];
            let fate = match parent.died_myr {
                Some(t) => format!(", which died out at {t:.1} Myr"),
                None => String::new(),
            };
            let mut r = Rich::text("Descended from ");
            r.append(self.lineage_link(node.parent));
            r.push(format!(" at {:.1} Myr{fate}.", node.born_myr));
            r
        };
        let own: Vec<String> = self
            .events
            .iter()
            .filter(|e| e.node == Some(l.node))
            .filter_map(|e| e.text.strip_prefix(l.name.as_str()).map(|t| format!("it{t}")))
            .take(3)
            .collect();
        if !own.is_empty() {
            s.push(format!(" {}.", capitalize(&plain_list(&own))));
        }
        let survived: Vec<String> =
            self.eras.iter().filter(|e| e.end_myr > node.born_myr).map(|e| format!("the end of the {}", e.name)).collect();
        if !survived.is_empty() {
            s.push(format!(" It survived {}.", plain_list(&survived)));
        }
        s
    }

    fn guide_etymology(&self, l: &Lineage, genus_etym: &str) -> Rich {
        let (genus, epithet) = l.name.split_once(' ').unwrap_or((l.name.as_str(), ""));
        let mut s = Rich::new();
        s.link(genus, Style::Taxon, Some(Topic::Taxon(l.genus)), Some(format!("genus {genus}")));
        s.push(format!(": {genus_etym}."));
        if let Some(a) = names::adjective(epithet) {
            s.push(" ");
            s.append(word_link(a, epithet, Style::Latin));
            s.push(format!(": Latin, '{}'.", a.gloss));
        } else if !epithet.is_empty() {
            s.push(format!(" {epithet}: a word in this world's own tongue."));
        }
        s
    }
}

/// A Latin diagnosis: a noun for the body, adjectives agreeing with it,
/// and a margin clause in the ablative ("Testa rugosa, ovata, fusca;
/// margine dentato."). The adjectives are the look's, so the Latin agrees
/// with the English description and the name.
fn diagnosis(v: &View, look: &Look, rng: &mut Rng) -> Rich {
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
    let words: Vec<(&'static names::Adj, String)> = [Group::Texture, Group::Shape, Group::Colour]
        .iter()
        .filter_map(|&g| look.word(g))
        .map(|a| (a, a.form(gender).to_string()))
        .fold(Vec::new(), |mut acc, w| {
            if !acc.iter().any(|x: &(&names::Adj, String)| x.1 == w.1) {
                acc.push(w);
            }
            acc
        });
    let mut s = Rich::new();
    s.styled(format!("{noun} "), Style::Latin);
    for (k, (a, w)) in words.iter().enumerate() {
        if k > 0 {
            s.styled(", ", Style::Latin);
        }
        s.append(word_link(a, w.clone(), Style::Latin));
    }
    if let Some(a) = names::word(Group::Shape, v, rng)
        && let Some(m) = a.ablative_m()
        && !words.iter().any(|w| w.1.starts_with(&m[..m.len().min(4)]))
    {
        s.styled("; margine ", Style::Latin);
        s.append(word_link(a, m, Style::Latin));
    }
    s.styled(".", Style::Latin);
    s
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
