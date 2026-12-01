//! Tree of life raster: time runs left to right; each row is a lineage.
//! Living lineages are drawn in their map colour, thicker with more
//! biomass; extinct ones dim. Branch points are vertical ticks from parent
//! to child. Dots mark innovations (amber), body-plan convergences (sage)
//! and milestones (white); red lines mark mass extinctions.

use sim::World;
use sim::evolution::EventKind;

use crate::raster::{Raster, Rgb, hex};

const DIM: Rgb = hex(0x80653f);
const LINE: Rgb = hex(0x33281a);
const AMBER: Rgb = hex(0xe0b97c);
const SAGE: Rgb = hex(0x9c9f5e);
const RED: Rgb = hex(0xc9694a);

/// Draw the tree; returns the pixels (RGBA8, sRGB) and the row count.
pub fn draw(world: &World, w: u32, h: u32) -> (Vec<u8>, usize) {
    let (w, h) = (w as usize, h as usize);
    let mut r = Raster::new(w, h);
    let life = &world.life;
    let now = life.time_myr.max(1e-6);
    let margin = 4.0;
    let x_of = |t: f64| (margin + t / now * (w as f64 - 2.0 * margin)) as i32;

    // Time grid.
    let step = [1.0, 2.0, 5.0, 10.0, 20.0, 50.0, 100.0, 200.0, 500.0, 1000.0]
        .into_iter()
        .find(|s| now / s <= 10.0)
        .unwrap_or(1000.0);
    let mut t = step;
    while t < now {
        r.vline(x_of(t), 0, h as i32 - 1, LINE, 0.8);
        t += step;
    }

    let rows = life.tree_rows(h.saturating_sub(4).max(1));
    if rows.is_empty() {
        return (r.px, 0);
    }
    let row_h = (h as f64 - 4.0) / rows.len() as f64;
    let y_of = |row: usize| (2.0 + (row as f64 + 0.5) * row_h) as i32;
    let thick_rows = row_h >= 3.0;

    for ev in &life.events {
        if ev.kind == EventKind::MassExtinction {
            r.vline(x_of(ev.time_myr), 0, h as i32 - 1, RED, 0.55);
        }
    }
    let mut row_of = std::collections::HashMap::new();
    for (i, row) in rows.iter().enumerate() {
        row_of.insert(row.node, i);
        let y = y_of(i);
        let x0 = x_of(row.born_myr);
        let x1 = x_of(row.died_myr.unwrap_or(now));
        if let Some(p) = row.parent_row {
            r.vline(x0, y_of(p), y, DIM, 0.6);
        }
        match row.biomass {
            Some(b) => {
                let hue = sim::render::lineage_hue(row.node).map(|c| c as u8);
                let thick = if thick_rows { 1 + (b * 60.0).sqrt().min(2.0) as i32 } else { 1 };
                r.hline(x0, x1, y, thick, hue, 1.0);
            }
            None => r.hline(x0, x1, y, 1, DIM, 0.5),
        }
    }
    for ev in &life.events {
        let Some(row) = ev.node.and_then(|n| row_of.get(&n)) else { continue };
        let c = match ev.kind {
            EventKind::Innovation => AMBER,
            EventKind::Convergence => SAGE,
            EventKind::Milestone => hex(0xf0e8d8),
            EventKind::MassExtinction => continue,
            EventKind::Loss => hex(0xa0705a),
            // Kinds added later (e.g. trait loss): a dim dot.
            #[allow(unreachable_patterns)]
            _ => DIM,
        };
        r.dot(x_of(ev.time_myr), y_of(*row), c);
    }
    (r.px, rows.len())
}
