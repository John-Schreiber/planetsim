//! Checks `data/biospheres.toml` (docs/data-tables.md section G): the file
//! parses, its order is the one `life.start` has always meant, and the
//! founders are exactly the ones `Evolution::seed` used to write in Rust.

use sim::biospheres::{self, Founder};
use sim::evolution::innov::*;
use sim::evolution::{Energy, Habitat};
use sim::traits::bit;

fn f(habitat: Habitat, energy: Energy, innov: sim::traits::Mask, t_opt: f64) -> Founder {
    Founder { habitat, energy, innov, t_opt }
}

#[test]
fn order_is_frozen() {
    let keys: Vec<&str> = biospheres::biospheres().iter().map(|b| b.key.as_str()).collect();
    // Append only: `life.start` indexes this list in saved scenarios and seeds.
    assert_eq!(keys[..3], ["lifeless", "primordial", "modern"]);
    assert_eq!(biospheres::by_start(2).key, "modern");
    assert_eq!(biospheres::by_start(99).key, keys[keys.len() - 1]);
}

#[test]
fn founders_match_the_old_code() {
    use Energy::*;
    use Habitat::*;
    let plankton = bit(PHOTOSYNTHESIS) | bit(OXYGENIC) | bit(RESPIRATION);
    let plants = plankton | bit(DESICCATION) | bit(ROOTS) | bit(MULTICELLULAR);
    let modern = vec![
        f(Sea, Photo, plankton, 22.0),
        f(Sea, Photo, plankton, 6.0),
        f(Sea, Chemo, 0, 20.0),
        f(Sea, Hetero, bit(RESPIRATION) | bit(PREDATION) | bit(MULTICELLULAR), 15.0),
        f(Land, Photo, plants, 22.0),
        f(Land, Photo, plants | bit(ANTIFREEZE), 5.0),
        f(Land, Hetero, bit(RESPIRATION) | bit(PREDATION) | bit(MULTICELLULAR) | bit(DESICCATION), 15.0),
    ];
    assert!(biospheres::by_start(0).founders.is_empty());
    assert_eq!(biospheres::by_start(1).founders, vec![f(Sea, Chemo, 0, 30.0)]);
    assert_eq!(biospheres::by_start(2).founders, modern);
}

#[test]
fn bad_files_are_refused_with_a_reason() {
    let one = |founder: &str| format!("[[biosphere]]\nkey = \"x\"\nabout = \"\"\n[[biosphere.founder]]\n{founder}\n");
    let ok = "habitat = \"sea\"\nenergy = \"chemo\"\ninnovations = []\nt_opt = 1.0";
    assert!(biospheres::parse(&one(ok)).is_ok());
    for (bad, says) in [
        (ok.replace("sea", "air"), "habitat"),
        (ok.replace("chemo", "magic"), "energy"),
        (ok.replace("[]", "[\"telepathy\"]"), "telepathy"),
        (format!("{ok}\nextra = 1"), "extra"),
    ] {
        let e = biospheres::parse(&one(&bad)).expect_err(&bad);
        assert!(e.contains(says), "{e}");
    }
}
