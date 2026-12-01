//! Tree of life raster: time runs left to right; each row is a lineage.
//! Living lineages are drawn in their map colour, thicker with more
//! biomass; extinct ones dim. Branch points are vertical ticks from parent
//! to child. Dots mark innovations (amber), body-plan convergences (sage)
//! and milestones (white); red lines mark mass extinctions.

use sim::World;
use sim::evolution::EventKind;

pub struct Raster {
    w: usize,
    h: usize,
    px: Vec<u8>,
}

impl Raster {
    fn new(w: usize, h: usize) -> Self {
        Raster { w, h, px: vec![0; w * h * 4] }
    }

    /// Blend a colour (sRGB 0–255) over a pixel.
    fn put(&mut self, x: i32, y: i32, c: [u8; 3], a: f32) {
        if x < 0 || y < 0 || x as usize >= self.w || y as usize >= self.h {
            return;
        }
        let i = (y as usize * self.w + x as usize) * 4;
        let p = &mut self.px[i..i + 4];
        for k in 0..3 {
            p[k] = (p[k] as f32 * (1.0 - a) + c[k] as f32 * a) as u8;
        }
        p[3] = (p[3] as f32 + (255.0 - p[3] as f32) * a) as u8;
    }

    fn hline(&mut self, x0: i32, x1: i32, y: i32, thick: i32, c: [u8; 3], a: f32) {
        for dy in 0..thick.max(1) {
            for x in x0..=x1.max(x0) {
                self.put(x, y + dy - thick / 2, c, a);
            }
        }
    }

    fn vline(&mut self, x: i32, y0: i32, y1: i32, c: [u8; 3], a: f32) {
        for y in y0.min(y1)..=y0.max(y1) {
            self.put(x, y, c, a);
        }
    }

    fn dot(&mut self, x: i32, y: i32, c: [u8; 3]) {
        for dy in -1..=1 {
            for dx in -1..=1 {
                self.put(x + dx, y + dy, c, if dx == 0 || dy == 0 { 1.0 } else { 0.5 });
            }
        }
    }
}

const DIM: [u8; 3] = [0x80, 0x65, 0x3f];
const LINE: [u8; 3] = [0x33, 0x28, 0x1a];
const AMBER: [u8; 3] = [0xe0, 0xb9, 0x7c];
const SAGE: [u8; 3] = [0x9c, 0x9f, 0x5e];
const RED: [u8; 3] = [0xc9, 0x69, 0x4a];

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
            EventKind::Milestone => [0xf0, 0xe8, 0xd8],
            EventKind::MassExtinction => continue,
        };
        r.dot(x_of(ev.time_myr), y_of(*row), c);
    }
    (r.px, rows.len())
}
