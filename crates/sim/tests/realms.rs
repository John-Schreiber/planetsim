//! `realms.toml` and `tiers.toml` (life-orders plan O3): they parse, every
//! name in them resolves, the tier rules sort kinds as written, and the
//! realms whose fields the simulation lacks stay closed.

use sim::evolution::{Energy, RegionEnv, innov};
use sim::realms::{self, realms, tiers};
use sim::traits::bit;

fn tier_id(energy: Energy, traits: u128, size: f64) -> &'static str {
    tiers()[realms::tier_of(energy, traits, size)].id.as_str()
}

#[test]
fn tiers_sort_kinds_as_written() {
    assert_eq!(tier_id(Energy::Photo, 0, -12.0), "producer");
    assert_eq!(tier_id(Energy::Chemo, 0, -12.0), "producer");
    assert_eq!(tier_id(Energy::Hetero, 0, -9.0), "grazer");
    assert_eq!(tier_id(Energy::Hetero, bit(innov::PREDATION), -2.0), "predator");
    // Big hunters are apex.
    assert_eq!(tier_id(Energy::Hetero, bit(innov::PREDATION), 2.0), "apex");
    assert_eq!(tier_id(Energy::Hetero, bit(innov::LIGNIN_DECAY), 0.0), "decomposer");
}

/// The realms the simulation can evaluate, and those that stay closed
/// until it has their fields. A change to either list is a decision.
#[test]
fn realms_with_missing_fields_stay_closed() {
    assert!(realms().len() <= 16, "realm sets are u16 masks");
    let closed: Vec<(&str, &str)> =
        realms().iter().filter_map(|r| r.closed_by.as_deref().map(|f| (r.id.as_str(), f))).collect();
    assert_eq!(
        closed,
        [
            ("shore", "coast_distance"),
            ("fresh_water", "lake_level"),
            ("ice", "ice_m"),
            ("brine", "salinity"),
            ("subsurface", "regolith_m")
        ]
    );
    let open: Vec<&str> = realms().iter().filter(|r| r.closed_by.is_none()).map(|r| r.id.as_str()).collect();
    assert_eq!(open, ["vents", "sunlit_sea", "deep_sea", "lowland", "upland", "air"]);
    let e = RegionEnv { land: 0.0, depth_m: 3000.0, vent: 0.0, ..Default::default() };
    for r in realms().iter().filter(|r| r.closed_by.is_some()) {
        assert!(!r.holds(&e, true) && !r.holds(&e, false), "{} is closed", r.id);
    }
}

#[test]
fn regions_fall_in_the_realms_their_fields_say() {
    let by = |id: &str| realms().iter().find(|r| r.id == id).unwrap();
    let deep_vent = RegionEnv { land: 0.0, depth_m: 3000.0, vent: 0.6, ..Default::default() };
    assert!(by("vents").holds(&deep_vent, true));
    assert!(by("sunlit_sea").holds(&deep_vent, true));
    assert!(by("deep_sea").holds(&deep_vent, true));
    assert!(!by("lowland").holds(&deep_vent, true));
    let hills = RegionEnv { land: 1.0, height_m: 400.0, ..Default::default() };
    assert!(by("lowland").holds(&hills, false));
    assert!(!by("upland").holds(&hills, false));
    assert!(!by("sunlit_sea").holds(&hills, true), "no sea part");
    let peak = RegionEnv { land: 1.0, height_m: 3000.0, ..Default::default() };
    assert!(by("upland").holds(&peak, false) && !by("lowland").holds(&peak, false));
    // Opening by traits.
    assert!(!by("deep_sea").admits(0));
    assert!(by("deep_sea").admits(bit(innov::EYES)));
    assert!(by("lowland").admits(bit(innov::DESICCATION)) && !by("lowland").admits(0));
}
