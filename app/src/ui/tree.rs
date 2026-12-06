//! Tree of life raster: time runs left to right; each row is a lineage.
//! Living lineages are drawn in their map colour, thicker with more
//! biomass; extinct ones dim. Branch points are vertical ticks from parent
//! to child. Dots mark innovations (amber), body-plan convergences (sage)
//! and milestones (white); red lines mark mass extinctions.

use sim::World;
use sim::evolution::EventKind;

use crate::ui::raster::Raster;
use crate::ui::theme::Theme;

// Colours from the theme (app/assets/theme.toml).
fn ink() -> Theme {
    crate::ui::theme::get()
}

/// One row of the drawn tree, for hovering and clicking.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub node: u32,
    pub name: String,
    pub born_myr: f64,
    pub died_myr: Option<f64>,
}

/// Draw the tree; returns the pixels (RGBA8, sRGB) and its rows, top to
/// bottom. Row k is centred at y = 2 + (k + 0.5) × (h − 4) / rows.
pub fn draw(world: &World, w: u32, h: u32) -> (Vec<u8>, Vec<Row>) {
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
        r.vline(x_of(t), 0, h as i32 - 1, ink().line.rgb(), 0.8);
        t += step;
    }

    let rows = life.tree_rows(h.saturating_sub(4).max(1));
    if rows.is_empty() {
        return (r.px, Vec::new());
    }
    let row_h = (h as f64 - 4.0) / rows.len() as f64;
    let y_of = |row: usize| (2.0 + (row as f64 + 0.5) * row_h) as i32;
    let thick_rows = row_h >= 3.0;

    for ev in &life.events {
        if ev.kind == EventKind::MassExtinction {
            r.vline(x_of(ev.time_myr), 0, h as i32 - 1, ink().err.rgb(), 0.55);
        }
    }
    let mut row_of = std::collections::HashMap::new();
    for (i, row) in rows.iter().enumerate() {
        row_of.insert(row.node, i);
        let y = y_of(i);
        let x0 = x_of(row.born_myr);
        let x1 = x_of(row.died_myr.unwrap_or(now));
        if let Some(p) = row.parent_row {
            r.vline(x0, y_of(p), y, ink().dim.rgb(), 0.6);
        }
        match row.biomass {
            Some(b) => {
                let hue = sim::render::lineage_hue(row.node).map(|c| c as u8);
                let thick = if thick_rows { 1 + (b * 60.0).sqrt().min(2.0) as i32 } else { 1 };
                r.hline(x0, x1, y, thick, hue, 1.0);
            }
            None => r.hline(x0, x1, y, 1, ink().dim.rgb(), 0.5),
        }
    }
    for ev in &life.events {
        let Some(row) = ev.node.and_then(|n| row_of.get(&n)) else { continue };
        let c = match ev.kind {
            EventKind::Innovation => ink().bright.rgb(),
            EventKind::Convergence => ink().ok.rgb(),
            EventKind::Milestone => ink().milestone_dot.rgb(),
            EventKind::MassExtinction => continue,
            EventKind::Loss => ink().loss.rgb(),
            // Kinds added later (e.g. trait loss): a dim dot.
            #[allow(unreachable_patterns)]
            _ => ink().dim.rgb(),
        };
        r.dot(x_of(ev.time_myr), y_of(*row), c);
    }
    let out = rows
        .iter()
        .map(|row| Row {
            node: row.node,
            name: life.tree.get(row.node as usize).map(|n| n.name.clone()).unwrap_or_default(),
            born_myr: row.born_myr,
            died_myr: row.died_myr,
        })
        .collect();
    (r.px, out)
}

// ------------------------------------------------------------ clade view

/// One band of the clade view, for hover, click and labels.
#[derive(Clone, Debug, PartialEq)]
pub struct Band {
    /// Taxon index (order, or family when its order is expanded).
    pub taxon: u32,
    pub name: String,
    /// "order" or "family".
    pub rank: &'static str,
    /// The order this band belongs to (itself for an order).
    pub order: u32,
    /// Band rows in image pixels.
    pub y0: u32,
    pub y1: u32,
    pub alive: usize,
    pub ever: usize,
    pub born_myr: f64,
    pub etymology: String,
}

/// The clade-width view (DESIGN.md, "interactive tree"): one band per
/// order, its width over time the number of its lineages alive then, as
/// palaeontologists draw clades; orders in `expanded` split into their
/// families. Eras shade the background, mass extinctions are red lines.
/// Returns the pixels and the bands, top to bottom.
pub fn draw_clades(world: &World, w: u32, h: u32, expanded: &[u32]) -> (Vec<u8>, Vec<Band>) {
    use sim::evolution::Rank;
    let (w, h) = (w as usize, h as usize);
    let mut r = Raster::new(w, h);
    let life = &world.life;
    let now = life.time_myr.max(1e-6);
    let margin = 4.0;
    let x_of = |t: f64| (margin + t / now * (w as f64 - 2.0 * margin)) as i32;
    let t_of = |x: usize| ((x as f64 - margin) / (w as f64 - 2.0 * margin) * now).clamp(0.0, now);

    // Eras: alternate faint shading.
    let mut eras: Vec<(f64, f64)> = life.eras.iter().map(|e| (e.start_myr, e.end_myr)).collect();
    eras.push((eras.last().map_or(0.0, |e| e.1), now));
    for (k, &(a, b)) in eras.iter().enumerate() {
        if k % 2 == 1 {
            for x in x_of(a).max(0)..x_of(b).min(w as i32) {
                r.vline(x, 0, h as i32 - 1, ink().tree_gutter.rgb(), 1.0);
            }
        }
    }

    // Which band each lineage belongs to: its order, or its family when
    // that order is expanded.
    let band_of = |genus: u32| -> (u32, &'static str) {
        let order = life.taxon_at(genus, Rank::Order);
        if expanded.contains(&order) { (life.taxon_at(genus, Rank::Family), "family") } else { (order, "order") }
    };
    let mut keys: Vec<(u32, &'static str)> = Vec::new();
    let mut members: Vec<Vec<usize>> = Vec::new();
    for (k, node) in life.tree.iter().enumerate() {
        let key = band_of(node.genus);
        let slot = match keys.iter().position(|x| x.0 == key.0) {
            Some(s) => s,
            None => {
                keys.push(key);
                members.push(Vec::new());
                keys.len() - 1
            }
        };
        members[slot].push(k);
    }
    if keys.is_empty() {
        return (r.px, Vec::new());
    }
    // Living count per band per column.
    let counts: Vec<Vec<u32>> = members
        .iter()
        .map(|m| {
            (0..w)
                .map(|x| {
                    let t = t_of(x);
                    m.iter()
                        .filter(|&&k| {
                            let n = &life.tree[k];
                            n.born_myr <= t && n.died_myr.is_none_or(|d| d > t)
                        })
                        .count() as u32
                })
                .collect()
        })
        .collect();
    let peak: Vec<u32> = counts.iter().map(|c| c.iter().copied().max().unwrap_or(0).max(1)).collect();
    // Bands in order of first appearance; each gets height for its peak
    // width (square-rooted, so big clades don't crowd out small ones).
    let born: Vec<f64> = members.iter().map(|m| m.iter().map(|&k| life.tree[k].born_myr).fold(f64::MAX, f64::min)).collect();
    let mut order: Vec<usize> = (0..keys.len()).collect();
    order.sort_by(|&a, &b| born[a].total_cmp(&born[b]).then(keys[a].0.cmp(&keys[b].0)));
    let weight: Vec<f64> = peak.iter().map(|&p| (p as f64).sqrt() + 0.6).collect();
    let total: f64 = weight.iter().sum();
    let avail = h as f64 - 4.0;
    let mut y = 2.0;
    let mut bands = Vec::with_capacity(keys.len());
    for &b in &order {
        let bh = avail * weight[b] / total;
        let (y0, y1) = (y, y + bh);
        let mid = 0.5 * (y0 + y1);
        // Hues muted toward the panels' warm dark, so the bands sit in the UI.
        let raw = sim::render::lineage_hue(keys[b].0.wrapping_mul(7919));
        let hue = [0, 1, 2].map(|k| (0.62 * raw[k] + 0.38 * [0x3a, 0x30, 0x22][k] as f64) as u8);
        for (x, &c) in counts[b].iter().enumerate() {
            if c == 0 {
                continue;
            }
            let half = 0.5 * (bh - 1.0) * (c as f64 / peak[b] as f64).sqrt().max(0.12);
            r.vline(x as i32, (mid - half) as i32, (mid + half) as i32, hue, 0.9);
        }
        r.hline(0, w as i32 - 1, y1 as i32, 1, ink().line.rgb(), 0.5);
        let t = &life.taxa[keys[b].0 as usize];
        bands.push(Band {
            taxon: keys[b].0,
            name: t.name.clone(),
            rank: keys[b].1,
            order: if keys[b].1 == "order" { keys[b].0 } else { life.taxa[keys[b].0 as usize].parent.unwrap_or(keys[b].0) },
            y0: y0 as u32,
            y1: y1 as u32,
            alive: *counts[b].last().unwrap_or(&0) as usize,
            ever: members[b].len(),
            born_myr: born[b],
            etymology: t.etymology.clone(),
        });
        y = y1;
    }
    for ev in &life.events {
        if ev.kind == EventKind::MassExtinction {
            r.vline(x_of(ev.time_myr), 0, h as i32 - 1, ink().err.rgb(), 0.55);
        }
    }
    (r.px, bands)
}
