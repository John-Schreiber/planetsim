//! Units at the edges (DESIGN.md 17a): knob units agree with their `uom`
//! types, and values with units load to fixed bits.

use std::path::PathBuf;

use sim::knobs::{KnobError, all_knobs};
use sim::scenario::{Scenario, ScenarioError};
use sim::units::edge::{UnitTextError, parse_unit, si_info};

/// Each knob's unit text, read at run time by `iridium-units`, has the
/// dimension and SI factor of the `uom` unit type the knob table gives it.
#[test]
fn every_knob_unit_matches_its_uom_type() {
    let mut unchecked = Vec::new();
    for k in all_knobs() {
        let Some(typed) = (k.si)() else {
            assert!(matches!(parse_unit(k.units), Err(UnitTextError::Unchecked(_))), "{}: {:?}", k.key, k.units);
            unchecked.push(k.key);
            continue;
        };
        let parsed = parse_unit(k.units).unwrap_or_else(|e| panic!("{}: {e}", k.key));
        let runtime = si_info(&parsed).unwrap_or_else(|e| panic!("{} ({}): {e}", k.key, k.units));
        assert_eq!(runtime.half_dims, typed.half_dims, "{} ({}): dimension", k.key, k.units);
        let rel = (runtime.scale - typed.scale).abs() / typed.scale.abs();
        assert!(rel < 1e-12, "{} ({}): factor {} at run time, {} in uom", k.key, k.units, runtime.scale, typed.scale);
        assert!((runtime.offset - typed.offset).abs() < 1e-9, "{} ({}): offset", k.key, k.units);
    }
    // Only the stream-power erodibility, whose unit depends on its exponent.
    assert_eq!(unchecked, ["surface.erodibility"]);
}

fn scenario(knobs: &str) -> Scenario {
    let text = format!("name = 't'\nlevel = 3\nseed = 1\n[knobs]\n{knobs}\n[fields]\nelevation = 'e.tif'\n");
    Scenario { dir: PathBuf::new(), manifest: toml::from_str(&text).unwrap() }
}

/// Values with units in a scenario convert once, at load, to the plain
/// numbers the knobs store. The expected bit patterns are fixed, so a change
/// in `iridium-units`' arithmetic or a platform difference (it scales
/// composite units with `powf`) shows up here.
#[test]
fn scenario_with_units_loads_to_fixed_bits() {
    let cases: &[(&str, &str, u64)] = &[
        // Same unit as the knob: the number's own bits.
        ("planet.ch4", "1.5 µbar", 0x3ff8000000000000),
        ("atmosphere.ch4_forcing", "0.036 W/m²/√µbar", 0x3fa26e978d4fdf3b),
        ("interior.plume_rate", "0.05 /Myr", 0x3fa999999999999a),
        ("planet.ocean_volume", "1.5 × start", 0x3ff8000000000000),
        // Converted.
        ("planet.co2", "0.4 mbar", 0x4079000000000000), // 400.0
        ("planet.n2", "780 mbar", 0x3fe8f5c28f5c28f6), // 0.78
        ("interior.delamination_rate", "5e-8 1/yr", 0x3fa999999999999a), // 0.05 (one ulp under with Julian years)
        ("numerics.tectonic_step", "1 Myr", 0x412e848000000000), // 1e6
        ("atmosphere.ice_temperature", "263.15 K", 0xc024000000000000), // -10.0
        ("planet.rotation", "1 d", 0x4038000000000000), // 24.0
        ("planet.radius", "6371 km", 0x41584dae00000000), // 6.371e6
        ("interior.slab_pull", "50 mm/yr", 0x4014000000000000), // 5.0
        ("interior.ocean_subsidence", "0.35 km/√Myr", 0x4075dfffffffffff), // 349.99999999999994 (√ scale)
        ("planet.obliquity", "0.4 rad", 0x4036eb167b830193), // 22.91831180523293
        ("atmosphere.dust_washout", "0.002 (1/h)/(m/yr)", 0x3fa89374bc6a7efa), // 0.048
        ("surface.hillslope_diffusivity", "0.001 km²/kyr", 0x3ff0000000000000), // 1.0
    ];
    let knobs: String = cases.iter().map(|(k, v, _)| format!("{k:?} = {v:?}\n")).collect();
    let p = scenario(&knobs).params().unwrap();
    let mut wrong = Vec::new();
    for &(key, text, bits) in cases {
        let got = p.knob(key).unwrap();
        if got.to_bits() != bits {
            wrong.push(format!("(\"{key}\", \"{text}\", {:#018x}), // {got:?}", got.to_bits()));
        }
    }
    assert!(wrong.is_empty(), "values loaded to other bits:\n{}", wrong.join("\n"));
}

#[test]
fn scenario_numbers_and_unit_errors() {
    let p = scenario("'planet.co2' = 400\n'planet.n2' = '0.78'").params().unwrap();
    assert_eq!(p.knob("planet.co2"), Some(400.0));
    assert_eq!(p.knob("planet.n2"), Some(0.78));
    for (knobs, want) in [
        ("'planet.co2' = '3 m'", "cannot be converted"),
        ("'planet.co2' = '3 furlongs'", "unit"),
        ("'surface.erodibility' = '1e-6 m/yr'", "depends on another knob"),
        ("'planet.co2' = '200 bar'", "outside"),
    ] {
        let e = scenario(knobs).params().unwrap_err();
        assert!(matches!(e, ScenarioError::Knob(KnobError::Units { .. } | KnobError::OutOfRange { .. })), "{knobs}: {e}");
        assert!(e.to_string().contains(want), "{knobs}: {e}");
    }
}
