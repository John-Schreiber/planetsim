//! `data/palette.toml` (docs/deprecated/data-tables.md, A and B): it parses, every
//! ramp rises, every coast type has a colour, and the plant colours the
//! stands use are the ones they had before the move (to the rounding the
//! old 0–1 copies carried).

use sim::palette::{self, Palette};

fn pal() -> &'static Palette {
    palette::get()
}

#[test]
fn parses_with_every_ramp_rising() {
    let p = pal();
    for r in [&p.ocean, &p.land, &p.precip, &p.temp, &p.soil, &p.sea] {
        assert!(r.stops.len() >= 2, "{}: needs two stops", r.label);
        assert!(r.stops.windows(2).all(|w| w[0].0 < w[1].0), "{}: stops must rise", r.label);
        assert!(!r.label.is_empty() && !r.unit.is_empty());
    }
}

#[test]
fn one_coast_colour_per_coast_type_with_unique_ids() {
    let p = pal();
    assert_eq!(p.coast.len(), sim::coast::TYPES.len());
    let mut ids: Vec<&str> = p.coast.iter().map(|c| c.0.as_str()).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), p.coast.len(), "coast ids must be unique");
    for t in sim::coast::TYPES {
        assert!(ids.contains(&t.id()), "no colour for coast {}", t.id());
    }
}

#[test]
fn plant_colours_match_the_stands_old_values() {
    let p = &pal().plants;
    let old = [
        (p.forest, [0.149, 0.290, 0.133]),
        (p.herbs, [0.384, 0.549, 0.227]),
        (p.mats, [0.502, 0.455, 0.259]),
        (p.dark, [0.173, 0.110, 0.196]),
        (p.pale, [0.698, 0.729, 0.627]),
        (p.bark, [0.30, 0.22, 0.15]),
        (p.straw, [0.62, 0.55, 0.36]),
    ];
    for (new, was) in old {
        for k in 0..3 {
            assert!((new[k] / 255.0 - was[k]).abs() < 0.002, "{new:?} vs {was:?}");
        }
    }
}

#[test]
fn bad_files_are_refused() {
    let good = palette::TEXT;
    assert!(palette::parse(good).is_ok());
    assert!(palette::parse(&good.replace("lake = ", "lakes = ")).is_err(), "unknown key");
    assert!(palette::parse(&good.replace("lake = \"#", "lake = \"")).is_err(), "colour without #");
    assert!(palette::parse(&good.replace("at = 1000.0", "at = -1.0")).is_err(), "stops out of order");
}
