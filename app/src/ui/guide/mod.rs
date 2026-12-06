//! The field guide: a linked encyclopedia in a window.
//!
//! The sim thread writes pages (`sim_lore::encyclopedia`, `EncyclopediaExt::page`) on
//! request and hands them over through [`crate::sim_bridge::mailbox::SimMailbox`]; this module
//! shows them and follows links.
//!
//! - **Pages.** A living species: its specimen plate (`Evolution::plate`)
//!   beside its name and linked taxonomy, then appearance, traits, range,
//!   ecology, history, name, diagnosis and relatives. Extinct species get
//!   their fossil record; taxa, traits and descriptive words have pages too,
//!   and Contents and Traits index them.
//! - **Links.** Names of other creatures, taxa, traits and descriptive
//!   words are coloured links: hover for a definition (a species' one-line
//!   description, a trait's effect, a word's Latin forms and gloss), click
//!   to open its page. The text flows word by word (`spawn_rich`), so
//!   links wrap like the words around them.
//! - **Navigation.** ‹ › go back and forward (also the mouse's back and
//!   forward buttons; greyed with nowhere to go). The header opens the
//!   indexes: contents, species (with plate thumbnails), taxa, traits,
//!   glossary, fossils. Under the title, § links jump to each section of
//!   the page. × or Esc closes; the wheel scrolls a long page. The window
//!   is a `Win`: drag it by its title like any panel.
//! - **Snapshots.** A page is written from the world when it opens; the
//!   stamp says when ("written at 13.9 Myr · now 15.2") and ↻ refresh
//!   writes it again, keeping the reader's place.
//! - **Range.** On a living species' page, "show range" rings the regions
//!   it lives in on the globe, brighter where it is commoner
//!   (`draw_range`); it follows refreshes and goes when the page does.
//! - **Search** (`search.rs`): `/` or a click on the box.
//! - **Links elsewhere.** Species named in EVENTS and on the milestone
//!   chips open their pages (`update_event_links`, `lore::update_track`).

pub(crate) mod card;
pub(crate) mod page;
pub(crate) mod range;

pub(crate) use card::{
    CardPage, CardPanel, EventList, LinkWord, PageTime, Thumbs, hover_links, spawn_card,
    spawn_rich, update_card, update_event_links, update_stamp,
};
pub(crate) use page::{Book, Guide, build_page, open};
pub(crate) use range::{RangeData, RangeShown, draw_range};
