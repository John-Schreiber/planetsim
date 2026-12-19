//! The per-tick change list (pace spec §3 and §8 request 3; life-roles
//! spec §8 request 3): every discrete change a tick made, with its class
//! and sim timestamp, so the viewer can ease it instead of popping.
//!
//! Classes are the `[[ease]]` ids of `app/assets/pace.toml`; a test checks
//! that every class here has a row there (the table owns durations and
//! curves, this list owns which changes the sim reports).

use sim_space::Key;

/// A class of discrete change (an `[[ease]]` row of `pace.toml`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Ease {
    /// A stored leaf split into four children (`at` = parent leaf key, `what` = new child level).
    Refine,
    /// Four sibling leaves merged into one parent (`at` = merged parent key, `what` = new parent level).
    Coarsen,
    /// A crust particle was born at a ridge or gap (`at` = leaf key, `what` = plate).
    CrustInsert,
    /// A crust particle went under (subducted or consumed; `at` = leaf key, `what` = plate).
    CrustRemove,
    /// A leaf's winning plate changed (`at` = leaf key, `what` = new plate).
    PlateRelabel,
    /// A leaf turned from sea to land or back (`at` = leaf key, `what` = 1 land, 0 sea).
    CoastFlip,
    /// The first lineage of an order gained population in a region
    /// (`at` = region key, `what` = order taxon id).
    OrderAppear,
    /// The last lineage of an order lost it there (`at` = region key, `what` = order).
    OrderVanish,
}

impl Ease {
    pub const ALL: [Ease; 8] = [
        Ease::Refine,
        Ease::Coarsen,
        Ease::CrustInsert,
        Ease::CrustRemove,
        Ease::PlateRelabel,
        Ease::CoastFlip,
        Ease::OrderAppear,
        Ease::OrderVanish,
    ];

    /// The `[[ease]]` id in `pace.toml` (namespace `core`).
    pub fn id(self) -> &'static str {
        match self {
            Ease::Refine => "refine",
            Ease::Coarsen => "coarsen",
            Ease::CrustInsert => "crust_insert",
            Ease::CrustRemove => "crust_remove",
            Ease::PlateRelabel => "plate_relabel",
            Ease::CoastFlip => "coast_flip",
            Ease::OrderAppear => "order_appear",
            Ease::OrderVanish => "order_vanish",
        }
    }
}

/// One discrete change.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Change {
    /// Sim time it happened, years (the end of the tick that made it; the
    /// sim doesn't resolve times inside a tick).
    pub t_yr: f64,
    pub class: Ease,
    /// Leaf key (or region key for order changes; see [`Ease`]).
    pub at: Key,
    pub what: u32,
}

#[cfg(test)]
mod tests {
    use super::Ease;

    #[test]
    fn ticks_report_their_changes_with_the_tick_time() {
        let mut w = crate::World::new(4, 1, crate::Params::default());
        let mut seen = std::collections::HashSet::new();
        for _ in 0..12 {
            w.tick();
            for c in &w.changes {
                assert_eq!(c.t_yr, w.time_yr);
                assert!(c.at.face() < 6);
                seen.insert(c.class);
            }
        }
        assert!(seen.contains(&Ease::CrustInsert) || seen.contains(&Ease::PlateRelabel), "plates moved without a change: {seen:?}");
        // The snapshot of life names regions by key and lineages by order.
        let snap = w.life.snapshot(&w.params.evolution);
        assert_eq!(snap.regions.len(), w.life.space.len());
        assert!(snap.regions.windows(2).all(|r| r[0].key < r[1].key));
        assert!(!snap.lineages.is_empty());
        let r = 7;
        let run = w.life.region_leaves(r, w.space.keys());
        assert!(!run.is_empty());
        assert!(run.clone().all(|i| w.life.region_of(w.space.sample_pos(i)) == r));
    }

    #[test]
    fn every_class_has_an_ease_row_in_pace_toml() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../app/assets/pace.toml");
        let text = std::fs::read_to_string(path).expect("pace.toml");
        let table: toml::Table = toml::from_str(&text).expect("pace.toml parses");
        let ids: Vec<&str> =
            table["ease"].as_array().expect("[[ease]] rows").iter().filter_map(|r| r.get("id").and_then(|v| v.as_str())).collect();
        for e in Ease::ALL {
            assert!(ids.contains(&e.id()), "change class {} has no [[ease]] row in pace.toml", e.id());
        }
    }
}
