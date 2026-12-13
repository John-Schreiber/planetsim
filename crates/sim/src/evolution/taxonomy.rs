//! Clade tree, taxa, naming/phonology, body/lineage descriptions, and eras.

use super::Evolution;
use super::types::{
    Attractor, Energy, Era, EvolutionParams, Habitat, Lineage, ROOT, Rank, Taxon, TreeRow,
    innov::{BURROWING, FLIGHT, HARD_PARTS, LIGNIN, LIGNIN_DECAY, METHANOGENESIS, MULTICELLULAR, ROOTS, TOOL_USE},
};
use crate::names;
use crate::rng::Rng;

const CONSONANTS: [&str; 20] =
    ["b", "d", "f", "g", "h", "k", "l", "m", "n", "p", "r", "s", "t", "v", "z", "th", "sk", "qu", "x", "dr"];
const VOWELS: [&str; 9] = ["a", "e", "i", "o", "u", "ae", "y", "ou", "ia"];

pub(super) fn phonology(rng: &mut Rng) -> (Vec<u8>, Vec<u8>) {
    let mut consonants: Vec<u8> = (0..CONSONANTS.len() as u8).collect();
    let mut vowels: Vec<u8> = (0..VOWELS.len() as u8).collect();
    shuffle(&mut consonants, rng);
    shuffle(&mut vowels, rng);
    consonants.truncate(9);
    vowels.truncate(4);
    (consonants, vowels)
}

/// "a" or "an" before `word`.
pub fn article(word: &str) -> &'static str {
    if word.starts_with(['a', 'e', 'i', 'o', 'u']) { "an" } else { "a" }
}

fn quadrant(a: f64, b: f64) -> usize {
    (a > 0.0) as usize + 2 * (b > 0.0) as usize
}

fn shuffle<T>(v: &mut [T], rng: &mut Rng) {
    for i in (1..v.len()).rev() {
        let j = rng.below(i + 1);
        v.swap(i, j);
    }
}

pub(super) fn ordinal(n: u32) -> String {
    let suffix = match (n % 10, n % 100) {
        (1, 11) | (2, 12) | (3, 13) => "th",
        (1, _) => "st",
        (2, _) => "nd",
        (3, _) => "rd",
        _ => "th",
    };
    format!("{n}{suffix}")
}

impl Lineage {
    /// A generated description from the traits.
    pub fn describe(&self, attractors: &[Attractor]) -> String {
        let colour = if self.pigment < -0.4 {
            "dark"
        } else if self.pigment > 0.4 {
            "silvery"
        } else if self.form[3] > 0.3 {
            "ruddy"
        } else if self.form[3] < -0.3 {
            "pale"
        } else {
            "green-grey"
        };
        let place = match self.habitat {
            Habitat::Sea if self.energy == Energy::Chemo => "vent",
            Habitat::Sea if self.t_opt < 5.0 => "polar-sea",
            Habitat::Sea => "sea",
            Habitat::Land if self.water_need < 0.5 => "desert",
            Habitat::Land if self.t_opt < 3.0 => "tundra",
            Habitat::Land => "land",
        };
        let diet = match self.energy {
            Energy::Chemo if self.has(METHANOGENESIS) => "methane-making",
            Energy::Chemo => "rock-eating",
            Energy::Photo => "sun-feeding",
            Energy::Hetero if self.has(LIGNIN_DECAY) => "wood-rotting",
            Energy::Hetero if self.has(MULTICELLULAR) => "predatory",
            Energy::Hetero => "grazing",
        };
        let body = self.body(attractors);
        format!("{}, a {colour} {place} {diet} {body}", self.name)
    }

    /// The body-plan noun: "frond", "shellback", or the attractor's name.
    pub fn body(&self, attractors: &[Attractor]) -> String {
        if let Some(a) = self.converged.and_then(|k| attractors.get(k as usize)) {
            a.name.clone()
        } else if !self.has(MULTICELLULAR) {
            ["film", "mat", "bloom", "lattice"][quadrant(self.form[0], self.form[1])].to_string()
        } else if self.has(FLIGHT) {
            "glider".into()
        } else if self.has(TOOL_USE) {
            "toolmaker".into()
        } else if self.energy == Energy::Photo && self.has(LIGNIN) {
            ["tree", "spire", "canopy", "thicket"][quadrant(self.form[0], self.form[2])].into()
        } else if self.energy == Energy::Photo && self.has(ROOTS) {
            ["frond", "tower", "creeper", "cushion"][quadrant(self.form[0], self.form[2])].into()
        } else if self.has(BURROWING) {
            "burrower".into()
        } else if self.has(HARD_PARTS) {
            "shellback".into()
        } else {
            ["crawler", "drifter", "swimmer", "colony"][quadrant(self.form[1], self.form[2])].into()
        }
    }
}

impl Evolution {
    /// A lineage as naming sees it, with the themes of this world's own
    /// traits it carries.
    pub fn view_of(&self, l: &Lineage) -> names::View {
        let mut v = names::View::of(l);
        let n = crate::traits::authored().len();
        for (i, t) in self.generated.iter().enumerate() {
            if l.has(n + i)
                && let Some(th) = &t.theme
            {
                v.own_themes |= names::theme_bit(th);
            }
        }
        v
    }

    /// A generated word in this world's phonology, capitalized.
    fn word(&mut self, syllables: usize) -> String {
        let mut s = String::new();
        for _ in 0..syllables {
            s += CONSONANTS[self.consonants[self.name_rng.below(self.consonants.len())] as usize];
            s += VOWELS[self.vowels[self.name_rng.below(self.vowels.len())] as usize];
        }
        if self.name_rng.f64() < 0.5 {
            s += ["n", "r", "s", "x", "l"][self.name_rng.below(5)];
        }
        let mut c = s.chars();
        match c.next() {
            Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
            None => s,
        }
    }

    /// "Genus epithet" for a new species in `genus` with traits `v`, split
    /// from `parent` at `region`, founded on innovation `key`. The epithet
    /// is a Latin adjective agreeing with the genus, not yet used in it.
    pub(super) fn binomial(
        &mut self,
        genus: u32,
        v: &names::View,
        parent: Option<&names::View>,
        key: Option<usize>,
        region: Option<usize>,
    ) -> String {
        let place = region.map(|r| {
            let e = &self.env[r];
            names::Place { z: self.space.sample_pos(r)[2], land: e.land, vent: e.vent, precip: e.precip_m_yr }
        });
        // Epithets already used in this genus: its species are the tree
        // nodes born since it was founded.
        let since = self.taxa[genus as usize].born_myr;
        let taken: Vec<String> = self
            .tree
            .iter()
            .rev()
            .take_while(|n| n.born_myr >= since)
            .filter(|n| n.genus == genus)
            .filter_map(|n| n.name.split_once(' ').map(|x| x.1.to_string()))
            .collect();
        let taken_ref: Vec<&str> = taken.iter().map(String::as_str).collect();
        let gender = self.taxa[genus as usize].gender;
        let genus_name = self.taxa[genus as usize].name.clone();
        let epithet =
            names::epithet(v, parent, key, place, &genus_name, gender, &taken_ref, self.name_style, &mut self.name_rng);
        let epithet = epithet.unwrap_or_else(|| loop {
            let w = self.word(2).to_lowercase();
            if !taken.contains(&w) {
                break w;
            }
        });
        format!("{} {epithet}", self.taxa[genus as usize].name)
    }

    /// Found a new taxon at `rank` and every narrower rank down to a genus,
    /// under `parent` (the taxon one rank up, None for an order), for a
    /// founder with traits `v`, founded on innovation `key`. Names come from
    /// the founder's traits (`names::genus`): the family and order share the
    /// genus's stem. Returns the new genus.
    pub(super) fn found_taxa(
        &mut self,
        p: &EvolutionParams,
        rank: Rank,
        parent: Option<u32>,
        v: &names::View,
        key: Option<usize>,
    ) -> u32 {
        let coined = if self.name_rng.f64() < p.name_coined {
            // One syllable: coined sounds mix with Latin and Greek roots.
            Some(self.word(1).to_lowercase())
        } else {
            None
        };
        // A genus name not already in use.
        let mut n = names::genus(v, key, self.name_style, coined, &mut self.name_rng);
        for _ in 0..8 {
            if !self.taxa.iter().any(|t| t.name == n.genus) {
                break;
            }
            n = names::genus(v, key, self.name_style, None, &mut self.name_rng);
        }
        // Still taken: a prefix, as taxonomists do (Paraheliella,
        // Pseudoheliella), and a coined syllable only as a last resort.
        if self.taxa.iter().any(|t| t.name == n.genus) {
            let base = n.genus.to_lowercase();
            let free = ["Para", "Pseudo", "Neo", "Proto", "Eu", "Allo", "Meta"]
                .iter()
                .map(|p| format!("{p}{base}"))
                .find(|g| !self.taxa.iter().any(|t| &t.name == g));
            n.genus = match free {
                Some(g) => g,
                None => {
                    let tag = self.word(1).to_lowercase();
                    format!("{}{tag}", n.genus)
                }
            };
        }
        let born_myr = self.time_myr;
        let mut parent = parent;
        for r in [Rank::Class, Rank::Order, Rank::Family, Rank::Genus] {
            if r < rank {
                continue;
            }
            let name = match r {
                Rank::Class if self.taxa.iter().any(|t| t.name == n.class) => n.class_long.clone(),
                Rank::Class => n.class.clone(),
                Rank::Order => n.order.clone(),
                Rank::Family => n.family.clone(),
                Rank::Genus => n.genus.clone(),
            };
            let etymology = n.etymology.clone();
            self.taxa.push(Taxon { rank: r, name, parent, born_myr, gender: n.gender, etymology });
            parent = Some(self.taxa.len() as u32 - 1);
        }
        parent.expect("at least a genus")
    }

    /// The taxon enclosing `genus` at `rank`.
    pub fn taxon_at(&self, genus: u32, rank: Rank) -> u32 {
        let mut t = genus;
        while self.taxa[t as usize].rank > rank {
            match self.taxa[t as usize].parent {
                Some(p) => t = p,
                None => break,
            }
        }
        t
    }

    /// The genus a daughter of `genus` belongs to. Daughters stay in their
    /// parent's genus until it is older than `genus_span_myr`; then they
    /// found a new genus in the same family, or a new family in the same
    /// order if the family is older than `family_span_myr`. Higher ranks
    /// come from key innovations (see `InnovationSpec::founds`).
    pub(super) fn genus_for_daughter(&mut self, p: &EvolutionParams, genus: u32, v: &names::View) -> u32 {
        let now = self.time_myr;
        if now - self.taxa[genus as usize].born_myr <= p.genus_span_myr {
            return genus;
        }
        let family = self.taxon_at(genus, Rank::Family);
        if now - self.taxa[family as usize].born_myr <= p.family_span_myr {
            return self.found_taxa(p, Rank::Genus, Some(family), v, None);
        }
        let order = self.taxon_at(genus, Rank::Order);
        self.found_taxa(p, Rank::Family, Some(order), v, None)
    }

    /// A lineage's description with its place in the taxonomy:
    /// "Vashal ornu (Vashalales › Vashalidae), a pale sea …".
    pub fn describe(&self, l: &Lineage) -> String {
        let d = l.describe(&self.attractors);
        let rest = d.strip_prefix(l.name.as_str()).unwrap_or(&d);
        format!("{} ({}){rest}", l.name, self.higher_taxa(l.genus))
    }

    /// "Order › Family", for descriptions.
    pub fn higher_taxa(&self, genus: u32) -> String {
        let f = self.taxon_at(genus, Rank::Family);
        let o = self.taxon_at(genus, Rank::Order);
        format!("{} › {}", self.taxa[o as usize].name, self.taxa[f as usize].name)
    }

    /// Time two tree nodes last shared a lineage, Myr.
    pub fn divergence(&self, a: u32, b: u32) -> f64 {
        // Ancestors of a with the time each branch left its parent.
        let mut path_a: Vec<(u32, f64)> = Vec::new();
        let mut x = a;
        let mut leave = f64::INFINITY;
        while x != ROOT {
            path_a.push((x, leave));
            leave = self.tree[x as usize].born_myr;
            x = self.tree[x as usize].parent;
        }
        let mut x = b;
        let mut leave_b = f64::INFINITY;
        while x != ROOT {
            if let Some(&(_, leave_a)) = path_a.iter().find(|(n, _)| *n == x) {
                // Before both branches left, they were the same lineage.
                return leave_a.min(leave_b).min(self.time_myr);
            }
            leave_b = self.tree[x as usize].born_myr;
            x = self.tree[x as usize].parent;
        }
        0.0 // separate origins
    }

    /// The present era: when it began, and a provisional name from the
    /// lineage dominating now (fixed when a mass extinction closes it).
    pub fn current_era(&self) -> Era {
        let start_myr = self.eras.last().map_or(0.0, |e| e.end_myr);
        let dominant = self.lineages.iter().max_by(|a, b| a.biomass.total_cmp(&b.biomass)).map(|l| self.view_of(l));
        let taken: Vec<String> = self.eras.iter().map(|e| e.name.clone()).collect();
        let (name, etymology) = names::era(dominant.as_ref(), &taken, self.name_style);
        Era { start_myr, end_myr: self.time_myr, name, etymology }
    }

    /// Close the present era, named after `dominant`; returns its name.
    pub(super) fn close_era(&mut self, dominant: Option<&names::View>) -> String {
        let start_myr = self.eras.last().map_or(0.0, |e| e.end_myr);
        let taken: Vec<String> = self.eras.iter().map(|e| e.name.clone()).collect();
        let (name, etymology) = names::era(dominant, &taken, self.name_style);
        self.eras.push(Era { start_myr, end_myr: self.time_myr, name: name.clone(), etymology });
        name
    }

    /// The tree of life as rows, top to bottom: every lineage alive now and
    /// its ancestors, plus the longest-lived extinct side branches, up to
    /// `max_rows`. Each subtree is contiguous, children ordered by birth.
    pub fn tree_rows(&self, max_rows: usize) -> Vec<TreeRow> {
        let n = self.tree.len();
        let mut keep = vec![false; n];
        let mut alive = vec![None; n];
        for l in &self.lineages {
            alive[l.node as usize] = Some(l.biomass);
            let mut x = l.node;
            while x != ROOT && !keep[x as usize] {
                keep[x as usize] = true;
                x = self.tree[x as usize].parent;
            }
        }
        let mut shown = keep.iter().filter(|&&k| k).count();
        // Extinct side branches off the kept tree, longest-lived first.
        let mut side: Vec<(f64, usize)> = (0..n)
            .filter(|&i| !keep[i])
            .filter(|&i| {
                let p = self.tree[i].parent;
                p == ROOT || keep[p as usize]
            })
            .map(|i| {
                let t = &self.tree[i];
                (t.died_myr.unwrap_or(self.time_myr) - t.born_myr, i)
            })
            .collect();
        side.sort_by(|a, b| b.0.total_cmp(&a.0));
        for (_, i) in side {
            if shown >= max_rows {
                break;
            }
            keep[i] = true;
            shown += 1;
        }
        let mut children: Vec<Vec<u32>> = vec![Vec::new(); n];
        let mut roots = Vec::new();
        for i in 0..n {
            if !keep[i] {
                continue;
            }
            match self.tree[i].parent {
                ROOT => roots.push(i as u32),
                p if keep[p as usize] => children[p as usize].push(i as u32),
                _ => roots.push(i as u32),
            }
        }
        let by_birth = |a: &u32, b: &u32| self.tree[*a as usize].born_myr.total_cmp(&self.tree[*b as usize].born_myr);
        roots.sort_by(by_birth);
        for c in &mut children {
            c.sort_by(by_birth);
        }
        let mut rows = Vec::with_capacity(shown);
        // Depth-first, iteratively: (node, parent row).
        let mut stack: Vec<(u32, Option<usize>)> = roots.iter().rev().map(|&r| (r, None)).collect();
        while let Some((x, parent_row)) = stack.pop() {
            let t = &self.tree[x as usize];
            let row = rows.len();
            rows.push(TreeRow { node: x, parent_row, born_myr: t.born_myr, died_myr: t.died_myr, biomass: alive[x as usize] });
            for &c in children[x as usize].iter().rev() {
                stack.push((c, Some(row)));
            }
        }
        rows.truncate(max_rows.max(1));
        rows
    }
}
