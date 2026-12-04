//! The field guide as a linked encyclopedia: pages for living and extinct
//! lineages, taxa, traits and descriptive words, written as linked text so
//! the viewer can follow cross references and show definitions on hover.
//!
//! - **Pages.** `Evolution::page(topic)` writes one page from the live
//!   world: a title, a linked subtitle (the taxonomy), and sections of
//!   paragraphs. A living lineage's page is its field-guide entry
//!   (`fieldguide.rs`) plus its traits and relatives; an extinct one gets
//!   the fossil record (dates, ancestor, descendants).
//! - **Links.** Each `Span` may name a `Topic` to open and a tip to show on
//!   hover: a lineage's one-line description, a trait's definition, a
//!   word's gloss, a taxon's etymology.
//! - **Indexes.** `Topic::Contents` lists the indexes: living species by
//!   class (`Species`), classes and orders (`Taxa`), traits discovered and
//!   how many are not (`Traits`), descriptive words (`Glossary`) and
//!   extinct species (`Fossils`).
//!
//! Like field-guide entries, pages are made on demand and never touch the
//! simulation's random streams.

use crate::evolution::{Evolution, Rank, ROOT};
use crate::names;
use crate::traits::{INNOVATIONS, TREE};

/// What a page is about, and what a link opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Topic {
    /// The indexes, with what each holds.
    Contents,
    /// Living species by class.
    Species,
    /// Classes and their orders.
    Taxa,
    /// Every trait, discovered or not.
    Traits,
    /// The descriptive words in living species' names and entries.
    Glossary,
    /// Extinct lineages, latest losses first.
    Fossils,
    /// A lineage, living or extinct, by tree node.
    Lineage(u32),
    /// A genus, family, order or class.
    Taxon(u32),
    /// An innovation, by index (`traits::TREE`).
    Trait(u8),
    /// A descriptive word, by index into `names::adjectives()`.
    Word(u16),
}

/// How a span is shown; the viewer picks colours.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Style {
    #[default]
    Plain,
    /// Quieter text (dates, counts).
    Dim,
    Living,
    Extinct,
    Taxon,
    Trait,
    /// A descriptive word with a gloss.
    Word,
    /// Latin (diagnosis, names).
    Latin,
}

/// A run of text, maybe a link.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Span {
    pub text: String,
    pub style: Style,
    pub link: Option<Topic>,
    /// Shown on hover.
    pub tip: Option<String>,
}

/// Linked text: a paragraph or a phrase.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rich(pub Vec<Span>);

impl Rich {
    pub fn new() -> Self {
        Rich(Vec::new())
    }

    /// Text with no link.
    pub fn text(s: impl Into<String>) -> Self {
        let mut r = Rich::new();
        r.push(s);
        r
    }

    /// Append plain text (merged into the last span when it is plain too).
    pub fn push(&mut self, s: impl Into<String>) -> &mut Self {
        self.styled(s, Style::Plain)
    }

    pub fn styled(&mut self, s: impl Into<String>, style: Style) -> &mut Self {
        let s = s.into();
        if s.is_empty() {
            return self;
        }
        match self.0.last_mut() {
            Some(last) if last.link.is_none() && last.tip.is_none() && last.style == style => last.text += &s,
            _ => self.0.push(Span { text: s, style, link: None, tip: None }),
        }
        self
    }

    /// Append a link.
    pub fn link(&mut self, s: impl Into<String>, style: Style, to: Option<Topic>, tip: Option<String>) -> &mut Self {
        self.0.push(Span { text: s.into(), style, link: to, tip });
        self
    }

    pub fn append(&mut self, other: Rich) -> &mut Self {
        for sp in other.0 {
            if sp.link.is_none() && sp.tip.is_none() {
                self.styled(sp.text, sp.style);
            } else {
                self.0.push(sp);
            }
        }
        self
    }

    pub fn plain(&self) -> String {
        self.0.iter().map(|s| s.text.as_str()).collect()
    }

    pub fn is_empty(&self) -> bool {
        self.0.iter().all(|s| s.text.is_empty())
    }

    /// Upper-case the first letter.
    pub fn capitalized(mut self) -> Self {
        if let Some(first) = self.0.first_mut() {
            let mut c = first.text.chars();
            if let Some(f) = c.next() {
                first.text = f.to_uppercase().collect::<String>() + c.as_str();
            }
        }
        self
    }
}

/// "a, b and c", linked.
pub fn list(items: Vec<Rich>) -> Rich {
    let n = items.len();
    let mut out = Rich::new();
    for (k, item) in items.into_iter().enumerate() {
        if k > 0 {
            out.push(if k + 1 == n { " and " } else { ", " });
        }
        out.append(item);
    }
    out
}

/// One headed part of a page.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Section {
    pub heading: String,
    pub paras: Vec<Rich>,
    /// Living lineages (tree nodes) to show as plate thumbnails after the
    /// paragraphs.
    pub gallery: Vec<u32>,
}

/// One encyclopedia page.
#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    pub topic: Topic,
    /// The world time the page was written at: pages are snapshots.
    pub time_myr: f64,
    pub title: String,
    /// Under the title: the taxonomy, the rank, or a kind of page.
    pub subtitle: Rich,
    pub sections: Vec<Section>,
    /// A living lineage to draw the specimen plate of.
    pub plate: Option<u32>,
}

impl Page {
    /// The page as plain text (tests, logs).
    pub fn text(&self) -> String {
        let mut s = format!("{}\n{}\n", self.title, self.subtitle.plain());
        for sec in &self.sections {
            s += &format!("\n{}\n", sec.heading.to_uppercase());
            for p in &sec.paras {
                s += &p.plain();
                s.push('\n');
            }
        }
        s
    }
}

/// What each trait does, in a sentence (hover text and trait pages).
pub const TRAIT_NOTES: [&str; INNOVATIONS] = [
    "Making food from sunlight and carbon dioxide.",
    "Photosynthesis that splits water and gives off oxygen: the source of free oxygen in the air.",
    "Burning food with oxygen, which yields far more energy than living without it.",
    "Eating other living things instead of making food.",
    "A body of many cells that share the work: the way to large size.",
    "A mineral shell or skeleton: armour in life, reefs and limestone after death.",
    "Surviving drying out, which lets sea life live on land.",
    "Anchors that draw water and nutrients from the ground and break rock into soil.",
    "Acids that free nutrients from bare rock, speeding its weathering.",
    "Proteins that stop ice forming in tissues, opening up cold places.",
    "A dark sunscreen against harsh light; it darkens and warms the ground it covers.",
    "A pale, mirror-bright surface that sheds sunlight; it brightens and cools the ground.",
    "Making methane from hydrogen and carbon dioxide: a greenhouse gas made by life.",
    "Wings that carry it over seas and mountains to new ground.",
    "Digging into the ground, which stirs and loosens the soil.",
    "Tough, drifting offspring that wait out bad times and travel far.",
    "Woody tissue that lets plants stand tall; wood that does not rot buries carbon.",
    "Enzymes that rot wood, returning its carbon to the air.",
    "Shaping and using objects to get food.",
    "Making its own body heat, so it stays active in the cold.",
    "Eyes that form images, for hunting and escape.",
    "Living in cooperating groups that share work and defence.",
    "Speech: knowledge passed between individuals and down generations.",
    "Making and keeping fire: cooked food and warmth, and fires set across the land it lives on.",
];

/// A trait's name, linked to its page, with its definition on hover.
pub fn trait_link(k: usize, text: impl Into<String>) -> Rich {
    let mut r = Rich::new();
    r.link(text, Style::Trait, Some(Topic::Trait(k as u8)), Some(format!("{}: {}", TREE[k].name, TRAIT_NOTES[k])));
    r
}

/// A lexicon word, linked to its page, with its gloss on hover.
pub fn word_link(a: &'static names::Adj, text: impl Into<String>, style: Style) -> Rich {
    let at = names::adjectives().iter().position(|x| std::ptr::eq(x, a));
    let latin = if a.m == a.f && a.f == a.n { a.m.clone() } else { format!("{}, {}, {}", a.m, a.f, a.n) };
    let mut r = Rich::new();
    r.link(text, style, at.map(|i| Topic::Word(i as u16)), Some(format!("{latin}: {}", a.gloss)));
    r
}

fn rank_name(r: Rank) -> &'static str {
    match r {
        Rank::Class => "class",
        Rank::Order => "order",
        Rank::Family => "family",
        Rank::Genus => "genus",
    }
}

/// How many links an index or list shows before "and N more".
const LIST_MAX: usize = 12;
/// Thumbnails per class on the Species page.
pub const GALLERY_MAX: usize = 8;

/// One search hit.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub topic: Topic,
    /// The hit as a link, with what it is after it.
    pub line: Rich,
}

impl Evolution {
    /// A lineage by tree node, linked, styled by whether it lives, with its
    /// one-line description (or dates) on hover.
    pub fn lineage_link(&self, node: u32) -> Rich {
        let mut r = Rich::new();
        let Some(n) = self.tree.get(node as usize) else { return r };
        let (style, tip) = match self.lineages.iter().find(|l| l.node == node) {
            Some(l) => (Style::Living, self.describe(l)),
            None => {
                let died = n.died_myr.map_or(String::new(), |d| format!("–{d:.1}"));
                (Style::Extinct, format!("{}, {:.1}{died} Myr, extinct", n.name, n.born_myr))
            }
        };
        r.link(n.name.clone(), style, Some(Topic::Lineage(node)), Some(tip));
        r
    }

    /// A taxon, linked, with its rank and etymology on hover.
    pub fn taxon_link(&self, t: u32) -> Rich {
        let mut r = Rich::new();
        let Some(x) = self.taxa.get(t as usize) else { return r };
        let tip = if x.etymology.is_empty() {
            format!("{} {}", rank_name(x.rank), x.name)
        } else {
            format!("{} {}: {}", rank_name(x.rank), x.name, x.etymology)
        };
        r.link(x.name.clone(), Style::Taxon, Some(Topic::Taxon(t)), Some(tip));
        r
    }

    /// "Class › order › family", linked, for genus `genus`.
    pub fn taxonomy_rich(&self, genus: u32) -> Rich {
        let mut chain: Vec<u32> = Vec::new();
        for r in [Rank::Class, Rank::Order, Rank::Family] {
            let t = self.taxon_at(genus, r);
            if self.taxa[t as usize].rank != Rank::Genus && !chain.contains(&t) {
                chain.push(t);
            }
        }
        let mut out = Rich::new();
        for (k, t) in chain.into_iter().enumerate() {
            if k > 0 {
                out.push(" › ");
            }
            out.append(self.taxon_link(t));
        }
        out
    }

    /// Links to `nodes`, at most `LIST_MAX`, then "and N more".
    fn lineage_list(&self, nodes: &[u32]) -> Rich {
        let mut items: Vec<Rich> = nodes.iter().take(LIST_MAX).map(|&n| self.lineage_link(n)).collect();
        if nodes.len() > LIST_MAX {
            items.push(Rich::text(format!("{} more", nodes.len() - LIST_MAX)));
        }
        list(items)
    }

    /// Living lineages' tree nodes, most biomass first.
    fn living_by_biomass(&self, keep: impl Fn(&crate::evolution::Lineage) -> bool) -> Vec<u32> {
        let mut v: Vec<(u32, f64)> = self.lineages.iter().filter(|l| keep(l)).map(|l| (l.node, l.biomass)).collect();
        v.sort_by(|a, b| b.1.total_cmp(&a.1));
        v.into_iter().map(|x| x.0).collect()
    }

    /// Everything whose name (or a word's meaning) contains `query`,
    /// ignoring case: names that start with it first; within those, taxa,
    /// traits, living species, words, then extinct species (the few broad
    /// entries before the many); at most `max`.
    pub fn search(&self, query: &str, max: usize) -> Vec<Hit> {
        let q = query.trim().to_lowercase();
        if q.is_empty() {
            return Vec::new();
        }
        // (rank: 0 = starts with the query, 1 = contains it; kind; hit)
        let mut hits: Vec<(u8, u8, Hit)> = Vec::new();
        let rank = |name: &str| -> Option<u8> {
            let n = name.to_lowercase();
            if n.starts_with(&q) || n.split(' ').any(|w| w.starts_with(&q)) {
                Some(0)
            } else if n.contains(&q) {
                Some(1)
            } else {
                None
            }
        };
        for (k, n) in self.tree.iter().enumerate() {
            if let Some(r) = rank(&n.name) {
                let alive = n.died_myr.is_none() && self.lineages.iter().any(|l| l.node == k as u32);
                let mut line = self.lineage_link(k as u32);
                line.styled(if alive { "  living species".to_string() } else { format!("  extinct, {:.1} Myr", n.died_myr.unwrap_or(0.0)) }, Style::Dim);
                hits.push((r, if alive { 2 } else { 4 }, Hit { topic: Topic::Lineage(k as u32), line }));
            }
        }
        for (k, t) in self.taxa.iter().enumerate() {
            if let Some(r) = rank(&t.name) {
                let mut line = self.taxon_link(k as u32);
                line.styled(format!("  {}", rank_name(t.rank)), Style::Dim);
                hits.push((r, 0, Hit { topic: Topic::Taxon(k as u32), line }));
            }
        }
        for (k, spec) in TREE.iter().enumerate() {
            if self.discovered & (1 << k) != 0
                && let Some(r) = rank(spec.name)
            {
                let mut line = trait_link(k, spec.name);
                line.styled("  trait", Style::Dim);
                hits.push((r, 1, Hit { topic: Topic::Trait(k as u8), line }));
            }
        }
        for (i, a) in names::adjectives().iter().enumerate() {
            let by_name = [&a.m, &a.f, &a.n].iter().filter_map(|w| rank(w)).min();
            let by_meaning = rank(&a.gloss).or_else(|| a.english.as_deref().and_then(rank)).map(|_| 1);
            if let Some(r) = by_name.or(by_meaning) {
                let mut line = word_link(a, a.m.clone(), Style::Latin);
                line.styled(format!("  {}", a.gloss), Style::Dim);
                hits.push((r, 3, Hit { topic: Topic::Word(i as u16), line }));
            }
        }
        hits.sort_by_key(|h| (h.0, h.1));
        hits.into_iter().take(max).map(|h| h.2).collect()
    }

    /// Where living lineage `node` lives: each occupied region's centre
    /// (unit vector, simulation coordinates) and its population over the
    /// lineage's largest. Empty if it has died out.
    pub fn range_of(&self, node: u32) -> Vec<([f64; 3], f32)> {
        let Some(l) = self.lineages.iter().find(|l| l.node == node) else { return Vec::new() };
        let top = l.pop.iter().copied().fold(0.0f32, f32::max).max(1e-9);
        (0..l.pop.len()).filter(|&r| l.pop[r] > 1e-3).map(|r| (self.mesh.pos[r], l.pop[r] / top)).collect()
    }

    /// The page on `topic`, or None if there is no such thing.
    pub fn page(&self, topic: Topic) -> Option<Page> {
        match topic {
            Topic::Contents => Some(self.page_contents()),
            Topic::Species => Some(self.page_species()),
            Topic::Taxa => Some(self.page_taxa()),
            Topic::Traits => Some(self.page_traits()),
            Topic::Glossary => Some(self.page_glossary()),
            Topic::Fossils => Some(self.page_fossils()),
            Topic::Lineage(n) => self.page_lineage(n),
            Topic::Taxon(t) => self.page_taxon(t),
            Topic::Trait(k) => self.page_trait(k as usize),
            Topic::Word(i) => self.page_word(i as usize),
        }
    }

    fn page_contents(&self) -> Page {
        let extinct = self.tree.len() - self.lineages.len();
        let classes = self.taxa.iter().filter(|t| t.rank == Rank::Class).count();
        let words = self.glossary_words().len();
        let entry = |name: &str, to: Topic, style: Style, what: String| {
            let mut r = Rich::new();
            r.link(name, style, Some(to), None);
            r.styled(format!("  {what}"), Style::Dim);
            r
        };
        let paras = vec![
            entry("Species", Topic::Species, Style::Living, format!("{} living, by class", self.lineages.len())),
            entry("Taxa", Topic::Taxa, Style::Taxon, format!("{classes} classes and their orders")),
            entry(
                "Traits",
                Topic::Traits,
                Style::Trait,
                format!("{} of {INNOVATIONS} discovered", self.discovered.count_ones()),
            ),
            entry("Glossary", Topic::Glossary, Style::Word, format!("{words} descriptive words in use")),
            entry("Fossils", Topic::Fossils, Style::Extinct, format!("{extinct} extinct species")),
        ];
        Page {
            time_myr: self.time_myr, topic: Topic::Contents,
            title: "Contents".into(),
            subtitle: Rich::text(format!("The field guide at {:.1} Myr", self.time_myr)),
            sections: vec![Section { gallery: Vec::new(), heading: "Indexes".into(), paras }],
            plate: None,
        }
    }

    fn page_species(&self) -> Page {
        let mut sections = Vec::new();
        let mut classes: Vec<u32> = Vec::new();
        for l in &self.lineages {
            let c = self.taxon_at(l.genus, Rank::Class);
            if !classes.contains(&c) {
                classes.push(c);
            }
        }
        classes.sort_by(|a, b| self.taxa[*a as usize].born_myr.total_cmp(&self.taxa[*b as usize].born_myr));
        for c in classes {
            let nodes = self.living_by_biomass(|l| self.taxon_at(l.genus, Rank::Class) == c);
            let mut head = Rich::new();
            head.append(self.taxon_link(c));
            head.styled(format!("  {} living", nodes.len()), Style::Dim);
            let shown = nodes.iter().take(GALLERY_MAX).copied().collect();
            let mut paras = vec![head];
            if nodes.len() > GALLERY_MAX {
                let mut more = Rich::text("Also: ");
                more.append(self.lineage_list(&nodes[GALLERY_MAX..]));
                paras.push(more);
            }
            sections.push(Section { gallery: shown, heading: self.taxa[c as usize].name.clone(), paras });
        }
        Page {
            time_myr: self.time_myr, topic: Topic::Species,
            title: "Species".into(),
            subtitle: Rich::text(format!("{} living at {:.1} Myr, by class, most abundant first", self.lineages.len(), self.time_myr)),
            sections,
            plate: None,
        }
    }

    fn page_taxa(&self) -> Page {
        let living_in = |t: u32| {
            let rank = self.taxa[t as usize].rank;
            self.lineages.iter().filter(|l| self.taxon_at(l.genus, rank) == t).count()
        };
        let mut classes: Vec<u32> =
            self.taxa.iter().enumerate().filter(|(_, t)| t.rank == Rank::Class).map(|(k, _)| k as u32).collect();
        classes.sort_by(|a, b| self.taxa[*a as usize].born_myr.total_cmp(&self.taxa[*b as usize].born_myr));
        let sections = classes
            .into_iter()
            .map(|c| {
                let mut head = Rich::new();
                head.append(self.taxon_link(c));
                let n = living_in(c);
                head.styled(if n == 0 { "  extinct".to_string() } else { format!("  {n} living") }, Style::Dim);
                let orders: Vec<Rich> = self
                    .taxa
                    .iter()
                    .enumerate()
                    .filter(|(_, t)| t.rank == Rank::Order && t.parent == Some(c))
                    .map(|(k, _)| {
                        let mut r = self.taxon_link(k as u32);
                        r.styled(format!(" ({})", living_in(k as u32)), Style::Dim);
                        r
                    })
                    .collect();
                let mut paras = vec![head];
                if !orders.is_empty() {
                    let mut r = Rich::text("Orders: ");
                    r.append(list(orders));
                    r.push(".");
                    paras.push(r);
                }
                Section { gallery: Vec::new(), heading: self.taxa[c as usize].name.clone(), paras }
            })
            .collect();
        Page {
            time_myr: self.time_myr, topic: Topic::Taxa,
            title: "Taxa".into(),
            subtitle: Rich::text("Classes, oldest first, and their orders (living species in brackets)"),
            sections,
            plate: None,
        }
    }

    /// Lexicon indexes of the words in living species' epithets and in
    /// their entries' descriptions, in lexicon order.
    fn glossary_words(&self) -> Vec<usize> {
        let mut used = vec![false; names::adjectives().len()];
        for l in &self.lineages {
            let g = self.field_guide_rich(l);
            for r in [&g.appearance, &g.etymology, &g.diagnosis] {
                for sp in &r.0 {
                    if let Some(Topic::Word(i)) = sp.link {
                        used[i as usize] = true;
                    }
                }
            }
        }
        (0..used.len()).filter(|&i| used[i]).collect()
    }

    fn page_glossary(&self) -> Page {
        let words = self.glossary_words();
        let lex = names::adjectives();
        let mut groups: Vec<&str> = Vec::new();
        for &i in &words {
            if !groups.contains(&lex[i].group.as_str()) {
                groups.push(lex[i].group.as_str());
            }
        }
        let sections = groups
            .into_iter()
            .map(|g| {
                let paras = words
                    .iter()
                    .filter(|&&i| lex[i].group == g)
                    .map(|&i| {
                        let a = &lex[i];
                        let mut r = word_link(a, a.m.clone(), Style::Latin);
                        r.push(format!("  {}", a.gloss));
                        if let Some(e) = &a.english {
                            r.styled(format!("  ({e})"), Style::Dim);
                        }
                        r
                    })
                    .collect();
                let mut heading = g.to_string();
                if let Some(f) = heading.get_mut(0..1) {
                    f.make_ascii_uppercase();
                }
                Section { gallery: Vec::new(), heading, paras }
            })
            .collect();
        Page {
            time_myr: self.time_myr, topic: Topic::Glossary,
            title: "Glossary".into(),
            subtitle: Rich::text(format!("{} descriptive words used by the living, by what they describe", words.len())),
            sections,
            plate: None,
        }
    }

    fn page_fossils(&self) -> Page {
        let mut gone: Vec<u32> = (0..self.tree.len() as u32).filter(|&n| self.tree[n as usize].died_myr.is_some()).collect();
        gone.sort_by(|a, b| {
            let d = |n: &u32| self.tree[*n as usize].died_myr.unwrap_or(0.0);
            d(b).total_cmp(&d(a))
        });
        let shown = 60;
        let mut paras: Vec<Rich> = gone
            .iter()
            .take(shown)
            .map(|&n| {
                let node = &self.tree[n as usize];
                let mut r = self.lineage_link(n);
                r.styled(format!("  {:.1}–{:.1} Myr", node.born_myr, node.died_myr.unwrap_or(0.0)), Style::Dim);
                r
            })
            .collect();
        if gone.len() > shown {
            paras.push(Rich::text(format!("… and {} older losses.", gone.len() - shown)));
        }
        if paras.is_empty() {
            paras.push(Rich::text("Nothing has died out yet."));
        }
        let mut eras: Vec<Rich> = self
            .eras
            .iter()
            .map(|e| {
                let mut r = Rich::new();
                r.styled(e.name.clone(), Style::Taxon);
                r.styled(format!("  {:.1}–{:.1} Myr", e.start_myr, e.end_myr), Style::Dim);
                if !e.etymology.is_empty() {
                    r.push(format!("  {}", e.etymology));
                }
                r
            })
            .collect();
        let mut sections = vec![Section { gallery: Vec::new(), heading: "Extinct species, latest first".into(), paras }];
        if !eras.is_empty() {
            eras.reverse();
            sections.push(Section { gallery: Vec::new(), heading: "Eras ended by mass extinctions".into(), paras: eras });
        }
        Page {
            time_myr: self.time_myr, topic: Topic::Fossils,
            title: "Fossils".into(),
            subtitle: Rich::text(format!("{} extinct of {} species ever", gone.len(), self.tree.len())),
            sections,
            plate: None,
        }
    }

    fn page_traits(&self) -> Page {
        let mut found: Vec<Rich> = Vec::new();
        for (k, spec) in TREE.iter().enumerate() {
            if self.discovered & (1 << k) != 0 {
                let carriers = self.lineages.iter().filter(|l| l.has(k)).count();
                let mut r = trait_link(k, spec.name);
                r.styled(format!("  {carriers} living, {} origin(s)", self.origins[k]), Style::Dim);
                found.push(r);
            }
        }
        let unknown = INNOVATIONS - found.len();
        let mut paras = found;
        if unknown > 0 {
            paras.push(Rich::text(format!("{unknown} more {} not evolved here yet.", if unknown == 1 { "is" } else { "are" })));
        }
        Page {
            time_myr: self.time_myr, topic: Topic::Traits,
            title: "Traits".into(),
            subtitle: Rich::text(format!("{} of {INNOVATIONS} discovered", self.discovered.count_ones())),
            sections: vec![Section { gallery: Vec::new(), heading: "Discovered".into(), paras }],
            plate: None,
        }
    }

    fn page_lineage(&self, node: u32) -> Option<Page> {
        let n = self.tree.get(node as usize)?;
        if let Some(l) = self.lineages.iter().find(|l| l.node == node) {
            let g = self.field_guide_rich(l);
            let mut sections: Vec<Section> = [
                ("Appearance", g.appearance),
                ("Range", g.range),
                ("Ecology", g.ecology),
                ("History", g.history),
                ("Name", g.etymology),
                ("Diagnosis", g.diagnosis),
            ]
            .into_iter()
            .filter(|(_, r)| !r.is_empty())
            .map(|(h, r)| Section { gallery: Vec::new(), heading: h.into(), paras: vec![r] })
            .collect();
            let carried: Vec<Rich> = (0..INNOVATIONS).filter(|&k| l.has(k)).map(|k| trait_link(k, TREE[k].name)).collect();
            if !carried.is_empty() {
                sections.insert(1, Section { gallery: Vec::new(), heading: "Traits".into(), paras: vec![list(carried)] });
            }
            sections.push(self.relatives(node, n.genus));
            return Some(Page { time_myr: self.time_myr, topic: Topic::Lineage(node), title: n.name.clone(), subtitle: g.taxonomy, sections, plate: Some(node) });
        }
        // Extinct: the fossil record.
        let mut lived = Rich::text(format!("Lived from {:.1}", n.born_myr));
        match n.died_myr {
            Some(d) => lived.push(format!(" to {d:.1} Myr ({:.1} Myr).", d - n.born_myr)),
            None => lived.push(" Myr; no longer alive."),
        };
        if n.parent == ROOT {
            lived.push(" One of this world's founding lineages.");
        } else {
            lived.push(" Descended from ");
            lived.append(self.lineage_link(n.parent));
            lived.push(".");
        }
        let own: Vec<Rich> = self
            .events
            .iter()
            .filter(|e| e.node == Some(node))
            .take(6)
            .map(|e| {
                let mut r = Rich::new();
                r.styled(format!("{:.1} Myr  ", e.time_myr), Style::Dim);
                r.push(e.text.clone());
                r
            })
            .collect();
        let mut sections = vec![Section { gallery: Vec::new(), heading: "Fossil record".into(), paras: vec![lived] }];
        if !own.is_empty() {
            sections.push(Section { gallery: Vec::new(), heading: "Events".into(), paras: own });
        }
        sections.push(self.relatives(node, n.genus));
        Some(Page {
            time_myr: self.time_myr, topic: Topic::Lineage(node),
            title: n.name.clone(),
            subtitle: { let mut s = self.taxonomy_rich(n.genus); s.styled("   extinct", Style::Dim); s },
            sections,
            plate: None,
        })
    }

    /// Ancestor, descendants and genus mates of tree node `node`.
    fn relatives(&self, node: u32, genus: u32) -> Section {
        let mut paras = Vec::new();
        let children: Vec<u32> =
            self.tree.iter().enumerate().filter(|(_, c)| c.parent == node).map(|(k, _)| k as u32).collect();
        if !children.is_empty() {
            let mut r = Rich::text("Gave rise to ");
            r.append(self.lineage_list(&children));
            r.push(".");
            paras.push(r);
        }
        let mates = self.living_by_biomass(|l| l.genus == genus && l.node != node);
        if !mates.is_empty() {
            let mut r = Rich::text("Living in the same genus, ");
            r.append(self.taxon_link(genus));
            r.push(": ");
            r.append(self.lineage_list(&mates));
            r.push(".");
            paras.push(r);
        }
        if paras.is_empty() {
            let mut r = Rich::text("The only one of its genus, ");
            r.append(self.taxon_link(genus));
            r.push(".");
            paras.push(r);
        }
        Section { gallery: Vec::new(), heading: "Relatives".into(), paras }
    }

    fn page_taxon(&self, t: u32) -> Option<Page> {
        let x = self.taxa.get(t as usize)?;
        let mut sections = Vec::new();
        let mut about = Rich::text(format!("Named at {:.1} Myr", x.born_myr));
        if !x.etymology.is_empty() {
            about.push(format!(", from {}", x.etymology));
        }
        about.push(".");
        if let Some(p) = x.parent {
            about.push(format!(" Part of the {} ", rank_name(self.taxa[p as usize].rank)));
            about.append(self.taxon_link(p));
            about.push(".");
        }
        sections.push(Section { gallery: Vec::new(), heading: "Name".into(), paras: vec![about] });
        // Members: the next rank down, or species for a genus.
        let in_this = |genus: u32| self.taxon_at(genus, x.rank) == t;
        let living = self.living_by_biomass(|l| in_this(l.genus));
        let ever = self.tree.iter().filter(|n| in_this(n.genus)).count();
        let mut count = Rich::new();
        count.styled(format!("{} living species, {ever} ever.", living.len()), Style::Dim);
        if x.rank != Rank::Genus {
            let subs: Vec<u32> =
                self.taxa.iter().enumerate().filter(|(_, c)| c.parent == Some(t)).map(|(k, _)| k as u32).collect();
            if !subs.is_empty() {
                let mut r = Rich::new();
                let items: Vec<Rich> = subs.iter().take(LIST_MAX).map(|&s| self.taxon_link(s)).collect();
                r.append(list(items));
                if subs.len() > LIST_MAX {
                    r.push(format!(" and {} more", subs.len() - LIST_MAX));
                }
                r.push(".");
                sections.push(Section { gallery: Vec::new(), heading: "Divisions".into(), paras: vec![r] });
            }
        }
        let mut sp = vec![count];
        if !living.is_empty() {
            sp.push(self.lineage_list(&living));
        }
        sections.push(Section { gallery: Vec::new(), heading: "Species".into(), paras: sp });
        let mut sub = Rich::new();
        sub.styled(rank_name(x.rank), Style::Dim);
        if x.rank != Rank::Class {
            sub.push("  ");
            sub.append(self.taxonomy_rich(self.taxon_genus(t)));
        }
        Some(Page { time_myr: self.time_myr, topic: Topic::Taxon(t), title: x.name.clone(), subtitle: sub, sections, plate: None })
    }

    /// Some genus inside taxon `t` (for its taxonomy line).
    fn taxon_genus(&self, t: u32) -> u32 {
        self.taxa
            .iter()
            .enumerate()
            .find(|(k, g)| g.rank == Rank::Genus && self.taxon_at(*k as u32, self.taxa[t as usize].rank) == t)
            .map_or(t, |(k, _)| k as u32)
    }

    fn page_trait(&self, k: usize) -> Option<Page> {
        let spec = TREE.get(k)?;
        let mut sections = vec![Section { gallery: Vec::new(), heading: "What it is".into(), paras: vec![Rich::text(TRAIT_NOTES[k])] }];
        let needs: Vec<Rich> = (0..INNOVATIONS).filter(|&j| spec.requires & (1 << j) != 0).map(|j| trait_link(j, TREE[j].name)).collect();
        let enables: Vec<Rich> =
            (0..INNOVATIONS).filter(|&j| TREE[j].requires & (1 << k) != 0).map(|j| trait_link(j, TREE[j].name)).collect();
        let mut deps = Vec::new();
        if !needs.is_empty() {
            let mut r = Rich::text("Needs ");
            r.append(list(needs));
            r.push(" first.");
            deps.push(r);
        }
        if !enables.is_empty() {
            let mut r = Rich::text("Opens the way to ");
            r.append(list(enables));
            r.push(".");
            deps.push(r);
        }
        if !deps.is_empty() {
            sections.push(Section { gallery: Vec::new(), heading: "Prerequisites".into(), paras: deps });
        }
        if self.discovered & (1 << k) == 0 {
            sections.push(Section { gallery: Vec::new(), heading: "On this world".into(), paras: vec![Rich::text("Not evolved here yet.")] });
        } else {
            let mut hist = Rich::new();
            let first = format!("evolved {}", spec.name);
            match self.events.iter().find(|e| e.text.contains(&first)) {
                Some(e) => {
                    hist.push("First evolved by ");
                    match e.node {
                        Some(n) => {
                            hist.append(self.lineage_link(n));
                        }
                        None => {
                            hist.push("an unknown lineage");
                        }
                    }
                    hist.push(format!(" at {:.1} Myr.", e.time_myr));
                }
                None => {
                    hist.push("Present from the start.");
                }
            }
            hist.push(format!(" {} independent origin(s)", self.origins[k]));
            if self.losses[k] > 0 {
                hist.push(format!(", lost {} time(s)", self.losses[k]));
            }
            hist.push(".");
            let carriers = self.living_by_biomass(|l| l.has(k));
            let mut who = Rich::new();
            who.styled(format!("{} living species carry it", carriers.len()), Style::Dim);
            who.push(if carriers.is_empty() { "." } else { ": " });
            if !carriers.is_empty() {
                who.append(self.lineage_list(&carriers));
                who.push(".");
            }
            sections.push(Section { gallery: Vec::new(), heading: "On this world".into(), paras: vec![hist, who] });
        }
        let mut sub = Rich::new();
        sub.styled(if spec.transferable { "trait, can pass between lineages" } else { "trait, inherited only" }, Style::Dim);
        Some(Page { time_myr: self.time_myr, topic: Topic::Trait(k as u8), title: spec.name.to_string(), subtitle: sub, sections, plate: None })
    }

    fn page_word(&self, i: usize) -> Option<Page> {
        let a = names::adjectives().get(i)?;
        let mut forms = Rich::new();
        if a.m == a.f && a.f == a.n {
            forms.styled(a.m.clone(), Style::Latin);
            forms.push(" (one form for every gender)");
        } else {
            forms.styled(format!("{} (m.), {} (f.), {} (n.)", a.m, a.f, a.n), Style::Latin);
        }
        forms.push(format!(". Meaning: {}.", a.gloss));
        if let Some(e) = &a.english {
            forms.push(format!(" In English prose: {e}."));
        }
        let mut sections = vec![Section { gallery: Vec::new(), heading: "Latin".into(), paras: vec![forms] }];
        let named: Vec<u32> = self.living_by_biomass(|l| {
            l.name.split_once(' ').is_some_and(|(_, ep)| ep == a.m || ep == a.f || ep == a.n)
        });
        if !named.is_empty() {
            let mut r = Rich::text("Living species named with it: ");
            r.append(self.lineage_list(&named));
            r.push(".");
            sections.push(Section { gallery: Vec::new(), heading: "Used in".into(), paras: vec![r] });
        }
        let mut sub = Rich::new();
        sub.styled(format!("descriptive word, {}", a.group), Style::Dim);
        Some(Page { time_myr: self.time_myr, topic: Topic::Word(i as u16), title: a.m.clone(), subtitle: sub, sections, plate: None })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Params, World};

    /// Every page reachable from the contents opens, every link on it
    /// leads to a page, and writing pages changes nothing in the world.
    #[test]
    fn links_resolve_and_change_nothing() {
        let mut w = World::new(4, 3, Params::default());
        for _ in 0..40 {
            w.step(1e5);
        }
        let before = w.snapshot_bytes().unwrap();
        let life = &w.life;
        let mut seen = std::collections::HashSet::new();
        let mut todo = vec![Topic::Contents];
        while let Some(t) = todo.pop() {
            if !seen.insert(t) || seen.len() > 400 {
                continue;
            }
            let page = life.page(t).unwrap_or_else(|| panic!("no page for {t:?}"));
            assert!(!page.title.is_empty(), "{t:?}");
            for sec in &page.sections {
                for p in &sec.paras {
                    todo.extend(p.0.iter().filter_map(|s| s.link));
                }
            }
            todo.extend(page.subtitle.0.iter().filter_map(|s| s.link));
        }
        assert!(seen.len() > 5, "only {} pages reached", seen.len());
        for t in [Topic::Species, Topic::Taxa, Topic::Traits, Topic::Glossary, Topic::Fossils] {
            assert!(seen.contains(&t), "{t:?} not reachable from the contents");
        }
        for l in &life.lineages {
            let p = life.page(Topic::Lineage(l.node)).unwrap();
            assert_eq!(p.plate, Some(l.node));
            assert!(p.sections.iter().any(|s| s.heading == "Relatives"), "{}", p.text());
        }
        let species = life.page(Topic::Species).unwrap();
        assert!(species.sections.iter().any(|s| !s.gallery.is_empty()));
        for n in species.sections.iter().flat_map(|s| &s.gallery) {
            assert!(life.lineages.iter().any(|l| l.node == *n), "gallery shows only the living");
        }
        let first = &life.lineages[0];
        let hits = life.search(&first.name[..4], 20);
        assert!(hits.iter().any(|h| h.topic == Topic::Lineage(first.node)), "search finds {}", first.name);
        assert!(life.search("", 20).is_empty());
        assert!(!life.range_of(first.node).is_empty());
        assert!(w.snapshot_bytes().unwrap() == before, "pages must not change the world");
    }

    /// The plain text of the rich entry is the old entry.
    #[test]
    fn rich_entry_matches_plain() {
        let mut w = World::new(4, 5, Params::default());
        for _ in 0..30 {
            w.step(1e5);
        }
        for l in &w.life.lineages {
            let e = w.life.field_guide(l);
            let r = w.life.field_guide_rich(l);
            assert_eq!(e.appearance, r.appearance.plain());
            assert_eq!(e.diagnosis, r.diagnosis.plain());
            assert_eq!(e.taxonomy, r.taxonomy.plain());
        }
    }
}
