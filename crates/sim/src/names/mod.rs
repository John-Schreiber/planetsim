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

use crate::evolution::{Energy, Habitat, Lineage};
use crate::traits::{Mask, OnGain, bit};

mod generate;
mod lexicon;

#[cfg(test)]
mod tests;

pub use generate::{epithet, era, form_name, genus, word, word_index};
pub use lexicon::{
    Adj, EPITHET_LISTS, Group, adjective, adjectives, check_epithet_lists, check_roots, is_theme, theme_bit,
};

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
