//! The material table (`data/materials.toml`): it loads, rock colours come
//! from the minerals and still look like the hand-picked colours the canyon
//! was drawn with, and rock surfaces stay matte with valid permeability.

use sim::dmath::DetMath;
use sim_detail::tables::MaterialId;

/// The hand-picked sRGB colours the rocks had before they were derived from
/// composition (docs/deprecated/rock-to-ground.md §1: calibration targets).
const TARGETS: [(&str, [f64; 3]); 12] = [
    ("core:cap_limestone", [205.0, 196.0, 172.0]),
    ("core:cross_sandstone", [228.0, 210.0, 168.0]),
    ("core:red_shale", [168.0, 82.0, 58.0]),
    ("core:interbeds", [186.0, 98.0, 68.0]),
    ("core:massive_limestone", [178.0, 142.0, 122.0]),
    ("core:mudstone", [160.0, 132.0, 112.0]),
    ("core:green_shale", [128.0, 136.0, 106.0]),
    ("core:basal_sandstone", [142.0, 96.0, 72.0]),
    ("core:tilted_sandstone", [150.0, 92.0, 72.0]),
    ("core:tilted_basalt", [68.0, 64.0, 60.0]),
    ("core:schist", [58.0, 52.0, 58.0]),
    ("core:granite", [212.0, 156.0, 150.0]),
];

/// CIE L*a*b* (D65) of an sRGB colour.
fn lab(c: [f64; 3]) -> [f64; 3] {
    let l = sim_detail::geology::to_linear(c);
    let x = (0.4124 * l[0] + 0.3576 * l[1] + 0.1805 * l[2]) / 0.95047;
    let y = 0.2126 * l[0] + 0.7152 * l[1] + 0.0722 * l[2];
    let z = (0.0193 * l[0] + 0.1192 * l[1] + 0.9505 * l[2]) / 1.08883;
    let f = |t: f64| if t > 0.008856 { t.cbrt_d() } else { 7.787 * t + 16.0 / 116.0 };
    [116.0 * f(y) - 16.0, 500.0 * (f(x) - f(y)), 200.0 * (f(y) - f(z))]
}

fn delta_e(a: [f64; 3], b: [f64; 3]) -> f64 {
    let (a, b) = (lab(a), lab(b));
    ((a[0] - b[0]) * (a[0] - b[0]) + (a[1] - b[1]) * (a[1] - b[1]) + (a[2] - b[2]) * (a[2] - b[2])).sqrt()
}

#[test]
fn colours_come_from_minerals_and_match_the_old_look() {
    let mut worst = (0.0f64, "core:granite");
    for (id, target) in TARGETS {
        let r = MaterialId::of(id);
        let c = r.props().col;
        let de = delta_e(c, target);
        println!("{id}: derived [{:.0}, {:.0}, {:.0}], target {target:?}, ΔE {de:.1}", c[0], c[1], c[2]);
        if de > worst.0 {
            worst = (de, id);
        }
    }
    assert!(worst.0 < 8.0, "{} is {:.1} ΔE from its old colour", worst.1, worst.0);
}

#[test]
fn every_rock_is_in_the_table_and_matte() {
    for id in sim_detail::tables::materials::REQUIRED_CORE_MATERIALS {
        let r = MaterialId::of(id);
        let p = r.props();
        assert!(p.roughness >= 0.5, "{id} is too glossy");
        let c = &p.comp;
        let sum = c.quartz + c.feldspar + c.clay + c.carbonate + c.mafic + c.evaporite;
        assert!((0.95..1.05).contains(&sum), "{id}: minerals sum to {sum}");
        assert!(!p.label.trim().is_empty(), "{id} has an empty label");
        assert!(p.yield_ > 0.0 && p.weathering > 0.0);
        assert!((0.0..=1.0).contains(&p.permeability), "{id} permeability {} out of range", p.permeability);
    }
    // Permeability sanity: gravel/outwash drains, granite and till hold water.
    assert!(MaterialId::of("core:outwash").props().permeability > 0.8);
    assert!(MaterialId::of("core:granite").props().permeability < 0.2);
    assert!(MaterialId::of("core:till").props().permeability < 0.2);
}
