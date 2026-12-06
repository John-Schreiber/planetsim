//! A lineage's look: the descriptive words chosen for it, stored, so the
//! field guide, the plates and the stands on the globe all use the same
//! words (`docs/procedural-vegetation.md`, part A1).
//!
//! The words are drawn from the lexicon by `names::word`, from a hash of the
//! world and the lineage, never from a simulation stream. The size, texture,
//! shape and colour words come first, in the order the field guide has always
//! drawn them, so the guide's text did not change when it began reading them
//! from here. The habit word is new and is drawn from its own hashed stream,
//! so the words drawn after the look (the guide's Latin diagnosis) are
//! unchanged too.
//!
//! **The name wins.** When the species epithet is a lexicon word of one of
//! the look's groups (*rubra*, *conica*, *repens*), it takes that group's
//! place in the look: a lineage named *ruber* is described as red, its
//! diagnosis says *rubra*, and its stands are red. An epithet of another
//! group (*arida*, *densa*, *borealis*) is kept beside the five words, for
//! the stand parameters it sets (spacing, clumping).
//!
//! A look is a pure function of the lineage's traits, so it needs no saving.
//! Traits change only at speciation and, rarely, when a trait is gained by
//! transfer or lost; [`Looks`] caches looks by lineage and notices those
//! changes.

use std::collections::BTreeMap;

use crate::evolution::{Evolution, Lineage};
use crate::names::{self, Adj, Group, View};
use crate::rng::Rng;

/// The words that describe a lineage, as indices into
/// [`names::adjectives`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Look {
    pub size: Option<u16>,
    pub texture: Option<u16>,
    pub shape: Option<u16>,
    pub colour: Option<u16>,
    pub habit: Option<u16>,
    /// The species epithet, when it is a lexicon word (any group).
    pub epithet: Option<u16>,
}

/// The groups a look holds, in draw order (habit last, from its own stream).
pub const LOOK_GROUPS: [Group; 5] = [Group::Size, Group::Texture, Group::Shape, Group::Colour, Group::Habit];

impl Look {
    /// The word for group `g`, if the look has one.
    pub fn word(&self, g: Group) -> Option<&'static Adj> {
        self.index(g).map(|i| &names::adjectives()[i as usize])
    }

    /// The lexicon index for group `g`.
    pub fn index(&self, g: Group) -> Option<u16> {
        match g {
            Group::Size => self.size,
            Group::Texture => self.texture,
            Group::Shape => self.shape,
            Group::Colour => self.colour,
            Group::Habit => self.habit,
            _ => None,
        }
    }

    /// The look's words, in draw order, then the epithet when it is of
    /// another group.
    pub fn words(&self) -> impl Iterator<Item = &'static Adj> + '_ {
        LOOK_GROUPS.iter().filter_map(|&g| self.word(g)).chain(self.extra_epithet())
    }

    /// The epithet when it is not already one of the five words.
    pub fn extra_epithet(&self) -> Option<&'static Adj> {
        let e = self.epithet?;
        (!LOOK_GROUPS.iter().any(|&g| self.index(g) == Some(e))).then(|| &names::adjectives()[e as usize])
    }

    fn slot(&mut self, g: Group) -> Option<&mut Option<u16>> {
        match g {
            Group::Size => Some(&mut self.size),
            Group::Texture => Some(&mut self.texture),
            Group::Shape => Some(&mut self.shape),
            Group::Colour => Some(&mut self.colour),
            Group::Habit => Some(&mut self.habit),
            _ => None,
        }
    }
}

/// The field guide's per-lineage stream (kept as it was before looks).
fn guide_rng(name_style: u64, node: u32) -> Rng {
    Rng::new(name_style ^ (node as u64 + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15))
}

/// The habit word's own stream.
fn habit_rng(name_style: u64, node: u32) -> Rng {
    Rng::new(name_style ^ 0x4ab1_7a75 ^ (node as u64 + 1).wrapping_mul(0xd1b5_4a32_d192_ed03))
}

/// Extension methods for computing a lineage's descriptive [`Look`].
pub trait LookExt {
    /// The look of lineage `l`.
    fn look(&self, l: &Lineage) -> Look;
}

impl LookExt for Evolution {
    fn look(&self, l: &Lineage) -> Look {
        look_and_rng(self, l).0
    }
}

/// The look, and the guide's stream positioned after the look's words,
/// for the words the guide draws next.
pub(crate) fn look_and_rng(evo: &Evolution, l: &Lineage) -> (Look, Rng) {
    let v = View::of(l);
    let style = evo.name_style();
    let mut rng = guide_rng(style, l.node);
    let draw = |g: Group, rng: &mut Rng| names::word_index(g, &v, rng).map(|i| i as u16);
    let size = draw(Group::Size, &mut rng);
    let texture = draw(Group::Texture, &mut rng);
    let shape = draw(Group::Shape, &mut rng);
    let colour = draw(Group::Colour, &mut rng);
    let habit = draw(Group::Habit, &mut habit_rng(style, l.node));
    let mut look = Look { size, texture, shape, colour, habit, epithet: epithet_index(l) };
    if let Some(e) = look.epithet {
        let group = &names::adjectives()[e as usize].group;
        if let Some(g) = LOOK_GROUPS.iter().find(|g| g.key() == group)
            && let Some(slot) = look.slot(*g)
        {
            *slot = Some(e);
        }
    }
    (look, rng)
}

/// The lexicon index of `l`'s species epithet, if it is a lexicon word
/// (coined epithets in the world's own tongue are not).
fn epithet_index(l: &Lineage) -> Option<u16> {
    let (_, epithet) = l.name.split_once(' ')?;
    names::adjectives().iter().position(|a| a.m == epithet || a.f == epithet || a.n == epithet).map(|i| i as u16)
}

/// What a look depends on: the traits `names::word` reads for the look's
/// groups (not the thermal optimum, which drifts every step but only picks
/// climate words).
fn fingerprint(l: &Lineage) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    let mut eat = |x: u64| {
        h ^= x;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    };
    for b in l.name.bytes() {
        eat(b as u64);
    }
    eat(l.habitat as u64);
    eat(l.energy as u64);
    eat(l.innov as u64);
    // Traits past the first 64 only count when present, so looks keyed
    // on the older traits stay as they were.
    if l.innov >> 64 != 0 {
        eat((l.innov >> 64) as u64);
    }
    eat(l.pigment.to_bits());
    eat(l.size.to_bits());
    for f in l.form {
        eat(f.to_bits());
    }
    h
}

/// Looks by lineage node, recomputed when the traits they depend on change.
/// Owned by whoever needs looks often (the stand builder); the simulation
/// keeps none.
#[derive(Clone, Debug, Default)]
pub struct Looks {
    by_node: BTreeMap<u32, (u64, Look)>,
}

impl Looks {
    pub fn new() -> Self {
        Self::default()
    }

    /// The look of `l`, from the cache when its traits haven't changed.
    pub fn get(&mut self, evo: &Evolution, l: &Lineage) -> Look {
        let f = fingerprint(l);
        match self.by_node.get(&l.node) {
            Some(&(g, look)) if g == f => look,
            _ => {
                let look = evo.look(l);
                self.by_node.insert(l.node, (f, look));
                look
            }
        }
    }

    /// Forget lineages that are no longer alive.
    pub fn retain_living(&mut self, evo: &Evolution) {
        let alive: std::collections::BTreeSet<u32> = evo.lineages.iter().map(|l| l.node).collect();
        self.by_node.retain(|n, _| alive.contains(n));
    }

    pub fn len(&self) -> usize {
        self.by_node.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_node.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fieldguide::FieldGuideExt;
    use crate::names::Group;
    use crate::{Params, World};

    /// A lineage keeps its look while its traits stand still, the cache
    /// agrees with a fresh draw, looks change nothing in the world, and the
    /// field guide uses the look's words.
    #[test]
    fn look_is_stable_and_harmless() {
        let mut w = World::new(4, 5, Params::default());
        for _ in 0..40 {
            w.step(1e5);
        }
        let before = w.snapshot_bytes().unwrap();
        let mut looks = Looks::new();
        let mut named = 0;
        let first: Vec<(u32, u64, Look)> =
            w.life.lineages.iter().map(|l| (l.node, fingerprint(l), looks.get(&w.life, l))).collect();
        assert!(!first.is_empty());
        for (l, &(_, _, look)) in w.life.lineages.iter().zip(&first) {
            assert_eq!(w.life.look(l), look, "a fresh draw matches the cache");
            assert_eq!(looks.get(&w.life, l), look);
            if l.energy == crate::evolution::Energy::Photo && l.has(crate::evolution::innov::MULTICELLULAR) {
                assert!(look.habit.is_some(), "many-celled producers always have a habit word");
            }
            let entry = w.life.field_guide(l);
            for g in [Group::Texture, Group::Shape, Group::Colour] {
                if let Some(a) = look.word(g) {
                    assert!(entry.appearance.contains(a.english()), "{entry:?} lacks {}", a.english());
                }
            }
            // The name and the description agree.
            if let Some(e) = look.epithet {
                let a = &crate::names::adjectives()[e as usize];
                assert!(l.name.ends_with(a.m.as_str()) || l.name.ends_with(a.f.as_str()) || l.name.ends_with(a.n.as_str()));
                if let Some(g) = LOOK_GROUPS.iter().find(|g| g.key() == a.group) {
                    assert_eq!(look.index(*g), Some(e), "the epithet takes its group's place");
                    if matches!(g, Group::Texture | Group::Shape | Group::Colour) {
                        named += 1;
                        assert!(entry.appearance.contains(a.english()), "{entry:?} lacks {}", a.english());
                    }
                }
            }
        }
        assert!(named > 0, "some epithets describe texture, shape or colour");
        assert!(w.snapshot_bytes().unwrap() == before, "looks must not change the world");
        // Later, survivors whose traits didn't change keep their looks.
        for _ in 0..10 {
            w.step(1e5);
        }
        let mut kept = 0;
        for l in &w.life.lineages {
            if let Some(&(_, f, look)) = first.iter().find(|x| x.0 == l.node)
                && f == fingerprint(l)
            {
                assert_eq!(looks.get(&w.life, l), look);
                assert_eq!(w.life.look(l), look);
                kept += 1;
            }
        }
        assert!(kept > 0, "some lineages survive unchanged");
        looks.retain_living(&w.life);
        assert!(looks.len() <= w.life.lineages.len());
    }
}
