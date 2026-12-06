//! Sim-thread field-guide page extraction and navigation history (`Book`).

use bevy::prelude::*;
use sim_lore::encyclopedia::{EncyclopediaExt, Page, Topic};
use sim_lore::plate::PlateExt;

/// Plate size, pixels.
pub(crate) const PLATE_PX: u32 = 256;
/// Thumbnail plate size on index pages, pixels.
pub(crate) const THUMB_PX: u32 = 96;

/// A page and its plate, built on the sim thread.
pub(crate) struct Guide {
    /// Bumped for each new page, so the app rebuilds it once.
    pub(crate) version: u64,
    pub(crate) page: Page,
    /// RGBA, `PLATE_PX` square, for a living species.
    pub(crate) plate: Option<Vec<u8>>,
    /// Thumbnails for the sections' galleries: (tree node, name, RGBA
    /// `THUMB_PX` square).
    pub(crate) thumbs: Vec<(u32, String, Vec<u8>)>,
}

/// Build the page on `topic`, or None if there's no such thing.
pub(crate) fn build_page(world: &sim::World, topic: Topic, version: u64) -> Option<Guide> {
    let life = &world.life;
    let page = life.page(topic)?;
    let plate = page
        .plate
        .and_then(|n| life.lineages.iter().find(|l| l.node == n))
        .map(|l| life.plate(l, PLATE_PX as usize).rgba);
    let thumbs = page
        .sections
        .iter()
        .flat_map(|s| &s.gallery)
        .filter_map(|&n| life.lineages.iter().find(|l| l.node == n))
        .map(|l| (l.node, l.name.clone(), life.plate(l, THUMB_PX as usize).rgba))
        .collect();
    Some(Guide { version, page, plate, thumbs })
}

/// Ask the sim thread for a page.
pub(crate) fn open(link: &crate::sim_bridge::simthread::Link, topic: Topic) {
    let _ = link.tx.send(crate::sim_bridge::simthread::Command::Page(topic));
}

/// Pages visited, for back and forward.
#[derive(Resource, Default)]
pub(crate) struct Book {
    pub(super) back: Vec<Topic>,
    pub(super) forward: Vec<Topic>,
    pub(crate) current: Option<Topic>,
    /// Set while a back or forward request is on its way.
    going: Option<Going>,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Going {
    Back,
    Forward,
}

impl Book {
    /// A page arrived: file the one it replaces.
    pub(super) fn arrived(&mut self, t: Topic) {
        let prev = self.current.replace(t);
        match self.going.take() {
            Some(Going::Back) => self.forward.extend(prev),
            Some(Going::Forward) => self.back.extend(prev),
            None if prev != Some(t) => {
                self.back.extend(prev);
                self.forward.clear();
            }
            None => {}
        }
    }

    pub(super) fn go(&mut self, way: Going, link: &crate::sim_bridge::simthread::Link) {
        let next = match way {
            Going::Back => self.back.pop(),
            Going::Forward => self.forward.pop(),
        };
        if let Some(t) = next {
            self.going = Some(way);
            open(link, t);
        }
    }
}
