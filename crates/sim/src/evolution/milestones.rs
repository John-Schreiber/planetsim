//! Milestone checks, discovery tracking, and chronicle events.

use super::Evolution;
use super::types::{Event, EventKind};
use crate::milestones::{self, Reached, Test};

impl Evolution {
    /// Reach milestone `mi` (once per world), with an event naming the
    /// lineage `who` that reached it, if any.
    pub fn reach(&mut self, mi: usize, node: Option<u32>, who: Option<&str>) {
        if self.mark(mi, node) {
            let title = milestones::milestones()[mi].title.as_str();
            let text = match who {
                Some(w) => format!("{title}: {w}"),
                None => title.to_string(),
            };
            self.event(EventKind::Milestone, node, text);
        }
    }

    /// Record milestone `mi` as reached now, without an event. False if it
    /// already was.
    pub(super) fn mark(&mut self, mi: usize, node: Option<u32>) -> bool {
        if self.reached.iter().any(|r| r.milestone as usize == mi) {
            return false;
        }
        self.reached.push(Reached { milestone: mi as u16, time_myr: self.time_myr, node });
        true
    }

    /// When milestone `key` was reached, if it has been.
    pub fn reached_at(&self, key: &str) -> Option<&Reached> {
        let mi = milestones::index(key);
        self.reached.iter().find(|r| r.milestone as usize == mi)
    }

    /// Reach the threshold milestones that now hold (`emit` false: quietly,
    /// for a starting biosphere).
    pub(super) fn check_milestones(&mut self, o2_bar: f64, emit: bool) {
        let t = &self.totals;
        let hits: Vec<usize> = milestones::milestones()
            .iter()
            .enumerate()
            .filter(|(i, _)| !self.reached.iter().any(|r| r.milestone as usize == *i))
            .filter(|(_, m)| match m.test {
                Test::O2Above(bar) => !self.lineages.is_empty() && o2_bar > bar,
                Test::Alive(n) => self.totals.species >= n as f64,
                Test::Ever(n) => self.tree.len() >= n,
                Test::LandOverSea => t.biomass > 0.0 && t.land_biomass > t.biomass - t.land_biomass,
                Test::CoalAbove(c) => t.coal > c,
                Test::FireAbove(f) => t.fire > f,
                Test::First(_) | Test::Moment => false,
            })
            .map(|(i, _)| i)
            .collect();
        for mi in hits {
            if emit {
                self.reach(mi, None, None);
            } else {
                self.mark(mi, None);
            }
        }
        if let Some(target) = self.recovery_target
            && self.lineages.len() >= target
        {
            self.recovery_target = None;
            self.reach(milestones::index("recovery"), None, None);
        }
    }

    pub(super) fn event(&mut self, kind: EventKind, node: Option<u32>, text: String) {
        self.events.push(Event { time_myr: self.time_myr, kind, node, text });
    }
}
