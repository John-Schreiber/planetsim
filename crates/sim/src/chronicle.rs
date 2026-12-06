//! Export a world's natural history as JSON, for an offline chronicle
//! written by a language model (DESIGN.md, "Planned: scientific names,
//! milestones and an interactive tree", part 7).
//!
//! Nothing here runs in the game loop: the export is made on demand, and
//! `scripts/chronicle.py` turns it into prose with whatever model the owner
//! points it at. The game's own generated text is complete without it.

use std::fmt::Write;

use crate::evolution::{EventKind, Rank};
use crate::fieldguide::FieldGuideExt;
use crate::milestones::milestones;
use crate::world::World;

/// JSON string literal.
fn q(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A finite number as JSON (non-finite becomes null).
fn n(x: f64) -> String {
    if x.is_finite() { format!("{}", (x * 1000.0).round() / 1000.0) } else { "null".into() }
}

fn kind(k: EventKind) -> &'static str {
    match k {
        EventKind::Innovation => "innovation",
        EventKind::Milestone => "milestone",
        EventKind::Convergence => "convergence",
        EventKind::Loss => "loss",
        EventKind::MassExtinction => "mass_extinction",
    }
}

fn rank(r: Rank) -> &'static str {
    match r {
        Rank::Class => "class",
        Rank::Order => "order",
        Rank::Family => "family",
        Rank::Genus => "genus",
    }
}

/// The world's history as one JSON object: eras, milestones, events, taxa
/// with etymologies, and field-guide entries for the `top` most abundant
/// living lineages.
pub fn export(world: &World, top: usize) -> String {
    let life = &world.life;
    let mut eras: Vec<String> = life
        .eras
        .iter()
        .map(|e| {
            format!(
                r#"{{"name":{},"etymology":{},"start_myr":{},"end_myr":{},"ended_by":"mass extinction"}}"#,
                q(&e.name),
                q(&e.etymology),
                n(e.start_myr),
                n(e.end_myr)
            )
        })
        .collect();
    let now = life.current_era();
    eras.push(format!(
        r#"{{"name":{},"etymology":{},"start_myr":{},"end_myr":null,"ended_by":null,"provisional":true}}"#,
        q(&now.name),
        q(&now.etymology),
        n(now.start_myr)
    ));
    let name_of = |node: Option<u32>| node.map(|x| life.tree[x as usize].name.clone());
    let milestones: Vec<String> = life
        .reached
        .iter()
        .map(|r| {
            let m = &milestones()[r.milestone as usize];
            format!(
                r#"{{"key":{},"title":{},"time_myr":{},"lineage":{}}}"#,
                q(&m.key),
                q(&m.title),
                n(r.time_myr),
                name_of(r.node).map_or("null".into(), |s| q(&s))
            )
        })
        .collect();
    let events: Vec<String> = life
        .events
        .iter()
        .map(|e| format!(r#"{{"time_myr":{},"kind":"{}","text":{}}}"#, n(e.time_myr), kind(e.kind), q(&e.text)))
        .collect();
    let taxa: Vec<String> = life
        .taxa
        .iter()
        .filter(|t| t.rank != Rank::Genus)
        .map(|t| {
            let parent = t.parent.map_or("null".into(), |p| q(&life.taxa[p as usize].name));
            format!(
                r#"{{"rank":"{}","name":{},"parent":{},"founded_myr":{},"etymology":{}}}"#,
                rank(t.rank),
                q(&t.name),
                parent,
                n(t.born_myr),
                q(&t.etymology)
            )
        })
        .collect();
    let mut ranked: Vec<_> = life.lineages.iter().collect();
    ranked.sort_by(|a, b| b.biomass.total_cmp(&a.biomass));
    let lineages: Vec<String> = ranked
        .iter()
        .take(top)
        .map(|l| {
            let e = life.field_guide(l);
            format!(
                r#"{{"name":{},"taxonomy":{},"biomass":{},"appearance":{},"range":{},"ecology":{},"history":{},"etymology":{},"diagnosis":{}}}"#,
                q(&e.name),
                q(&e.taxonomy),
                n(l.biomass),
                q(&e.appearance),
                q(&e.range),
                q(&e.ecology),
                q(&e.history),
                q(&e.etymology),
                q(&e.diagnosis)
            )
        })
        .collect();
    let s = world.stats();
    let join = |v: Vec<String>| format!("[\n    {}\n  ]", v.join(",\n    "));
    format!(
        "{{\n  \"world\": {{\"seed\":{},\"time_myr\":{},\"mean_temp_c\":{},\"co2_ppm\":{},\"o2_bar\":{},\"land_fraction\":{},\"lineages_alive\":{},\"lineages_ever\":{}}},\n  \"eras\": {},\n  \"milestones\": {},\n  \"events\": {},\n  \"taxa\": {},\n  \"lineages\": {}\n}}\n",
        world.seed,
        n(world.time_yr / 1e6),
        n(world.climate.global_mean_c),
        n(world.params.climate.co2_ppm()),
        n(world.params.climate.o2_bar.get()),
        n(s.land_fraction),
        life.lineages.len(),
        life.tree.len(),
        join(eras),
        join(milestones),
        join(events),
        join(taxa),
        join(lineages)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Params;

    #[test]
    fn export_is_balanced_json() {
        let mut w = World::new(4, 2, Params::default());
        for _ in 0..20 {
            w.step(1e5);
        }
        let j = export(&w, 5);
        // Brackets balance outside strings, and every section is there.
        let (mut depth, mut in_str, mut esc) = (0i32, false, false);
        for c in j.chars() {
            match (in_str, esc, c) {
                (true, true, _) => esc = false,
                (true, false, '\\') => esc = true,
                (true, false, '"') => in_str = false,
                (false, _, '"') => in_str = true,
                (false, _, '{' | '[') => depth += 1,
                (false, _, '}' | ']') => depth -= 1,
                _ => {}
            }
            assert!(depth >= 0);
        }
        assert_eq!(depth, 0);
        for key in ["\"world\"", "\"eras\"", "\"milestones\"", "\"events\"", "\"taxa\"", "\"lineages\""] {
            assert!(j.contains(key), "{key}");
        }
        assert_eq!(q("a\"b\\c\n"), r#""a\"b\\c\n""#);
    }
}
