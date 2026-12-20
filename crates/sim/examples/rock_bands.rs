//! Can the sim's rock layers carry level colour bands (the Painted Desert
//! look)? Prints, for the land of a world at one or more ages: how far the
//! layer sequence agrees between neighbouring cells, how many sequences there
//! are, how many colours the drawn relief cuts inside a cell, how far layer
//! boundaries jump between cells, and how different the layers' colours are.
//! Method and results: worklogs/2026-12-20-rock-bands.md.
//!
//!   cargo ex rock_bands -- [level=7] [seed=1] [myr=300,600] [hillside]
//!
//! `hillside` prints only the table of the top few hundred metres, for belts
//! and quiet interiors apart (worklogs/2026-12-20-rock-tilt.md).
//!
//! Everything is weighted by area, never by cell count. A cell's column is
//! the one the drawing reads (`World::column_layers_at`: the dominant crust
//! particle of the cell's crust node, less what the cell has been cut down).

use std::collections::{BTreeMap, BTreeSet, HashMap};

use rayon::prelude::*;
use sim::dmath::DetMath;
use sim::{Params, World};
use sim_detail::geology::Composition;
use sim_detail::tables::MaterialId;
use sim_detail::{detail, height};

/// Two rocks closer than this (CIE76 in Lab) count as one colour. About 2 is
/// just visible side by side; 10 is clear at a glance.
const DE_CLEAR: f64 = 10.0;
/// Layers thinner than this are dropped in the "thin layers dropped" key.
const THIN_M: f64 = 10.0;
/// A colour counts as showing in a cell from this share of its area.
const SHOW_SHARE: f64 = 0.05;
/// What a hillside shows: this much of the column, m down from the surface.
const HILLSIDE_M: f64 = 300.0;
/// A cell is in a belt from this much recorded collision uplift, m ...
const BELT_UPLIFT_M: f64 = 2000.0;
/// ... read back from the pluton share, which each metre of it raises by this
/// (`World::update_tectonic_columns`; capped, and never lowered).
const PLUTON_PER_M: f64 = 0.15 / 1500.0;
/// Cells this many steps from an active collision or subduction are in it.
const ACTIVE_RINGS: usize = 2;
/// Height samples along one side of a cell.
const SIDE: usize = 10;
/// Vertical exaggeration as drawn (`app/assets/relief.toml`, `default`).
const DRAWN: f64 = 3.0;

/// Rock layers from the basement up, neighbours of one material merged.
#[derive(Clone, Debug, Default, PartialEq)]
struct Column {
    layers: Vec<(u16, f64)>,
}

impl Column {
    fn new(bottom_up: impl IntoIterator<Item = (u16, f64)>) -> Self {
        let mut layers: Vec<(u16, f64)> = Vec::new();
        for (m, t) in bottom_up {
            match layers.last_mut() {
                Some(l) if l.0 == m => l.1 += t,
                _ => layers.push((m, t)),
            }
        }
        Column { layers }
    }
    /// Without layers thinner than `min` (what is left merges again).
    fn without_thin(&self, min: f64) -> Self {
        Column::new(self.layers.iter().copied().filter(|l| l.1 >= min))
    }
    fn key(&self) -> Vec<u16> {
        self.layers.iter().map(|l| l.0).collect()
    }
    fn cover(&self) -> f64 {
        self.layers.iter().fold(0.0, |h, l| h + l.1)
    }
    /// Height above the basement of each layer's top, the last one left out
    /// (it is the ground, not a boundary between layers).
    fn boundaries(&self) -> Vec<f64> {
        let mut h = 0.0;
        let n = self.layers.len().saturating_sub(1);
        self.layers[..n].iter().map(|l| (h += l.1, h).1).collect()
    }
    /// Material `h` m above the basement; `None` is the basement.
    fn at(&self, h: f64) -> Option<u16> {
        if h < 0.0 {
            return None;
        }
        let mut top = 0.0;
        for &(m, t) in &self.layers {
            top += t;
            if h < top {
                return Some(m);
            }
        }
        self.layers.last().map(|l| l.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Rel {
    Same,
    TopMissing,
    BottomMissing,
    OneIsBasement,
    Different,
}

/// How the sequences of two columns relate.
fn relation(a: &[u16], b: &[u16]) -> Rel {
    let (s, l) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    if s == l {
        Rel::Same
    } else if s.is_empty() {
        Rel::OneIsBasement
    } else if l.starts_with(s) {
        Rel::TopMissing
    } else if l.ends_with(s) {
        Rel::BottomMissing
    } else {
        Rel::Different
    }
}

fn to_lab(c: [f64; 3]) -> [f64; 3] {
    let l = c.map(|v| {
        let v = (v / 255.0).clamp(0.0, 1.0);
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf_d(2.4) }
    });
    let f = |t: f64| if t > 0.008856 { t.cbrt_d() } else { 7.787 * t + 16.0 / 116.0 };
    let x = f((0.4124 * l[0] + 0.3576 * l[1] + 0.1805 * l[2]) / 0.95047);
    let y = f(0.2126 * l[0] + 0.7152 * l[1] + 0.0722 * l[2]);
    let z = f((0.0193 * l[0] + 0.1192 * l[1] + 0.9505 * l[2]) / 1.08883);
    [116.0 * y - 16.0, 500.0 * (x - y), 200.0 * (y - z)]
}

fn delta_e(a: [f64; 3], b: [f64; 3]) -> f64 {
    a.iter().zip(b).map(|(x, y)| (x - y).powi(2)).sum::<f64>().sqrt()
}

/// How many clearly different colours show among (colour, share) parts:
/// biggest first, each one counted if it differs from all counted before.
fn count_colours(parts: &[([f64; 3], f64)]) -> usize {
    let mut p: Vec<_> = parts.iter().filter(|p| p.1 >= SHOW_SHARE).collect();
    p.sort_by(|a, b| b.1.total_cmp(&a.1));
    let mut kept: Vec<[f64; 3]> = Vec::new();
    for (c, _) in p {
        if kept.iter().all(|k| delta_e(*k, *c) >= DE_CLEAR) {
            kept.push(*c);
        }
    }
    kept.len()
}

/// Weighted quantiles of (value, weight).
fn quantiles(v: &[(f64, f64)], qs: &[f64]) -> Vec<f64> {
    let mut v = v.to_vec();
    v.sort_by(|a, b| a.0.total_cmp(&b.0));
    let total: f64 = v.iter().map(|x| x.1).sum();
    qs.iter()
        .map(|q| {
            let mut acc = 0.0;
            for x in &v {
                acc += x.1;
                if acc >= q * total {
                    return x.0;
                }
            }
            f64::NAN
        })
        .collect()
}

fn q_line(name: &str, v: &[(f64, f64)]) {
    let q = quantiles(v, &[0.1, 0.25, 0.5, 0.75, 0.9]);
    println!("  {name:<52} {:>8.1} {:>8.1} {:>8.1} {:>8.1} {:>8.1}", q[0], q[1], q[2], q[3], q[4]);
}

/// Area of the connected patches of equal key: (area, its patch's area).
fn patches<K: PartialEq>(keys: &[Option<K>], area: &[f64], adj: impl Fn(usize) -> Vec<usize>) -> Vec<(f64, f64)> {
    let mut seen = vec![false; keys.len()];
    let mut out = Vec::new();
    for s in 0..keys.len() {
        if seen[s] || keys[s].is_none() {
            continue;
        }
        seen[s] = true;
        let (mut stack, mut a) = (vec![s], 0.0);
        while let Some(c) = stack.pop() {
            a += area[c];
            for j in adj(c) {
                if !seen[j] && keys[j] == keys[s] {
                    seen[j] = true;
                    stack.push(j);
                }
            }
        }
        out.push((a, a));
    }
    out
}

/// Small made-up cases with answers worked out by hand.
fn selftest() {
    // 1 and 1 merge; basement up 1(30) 2(5) 3(100).
    let a = Column::new([(1, 10.0), (1, 20.0), (2, 5.0), (3, 100.0)]);
    assert_eq!(a.layers, vec![(1, 30.0), (2, 5.0), (3, 100.0)]);
    assert_eq!(a.boundaries(), vec![30.0, 35.0]);
    assert_eq!((a.at(-1.0), a.at(29.0), a.at(31.0), a.at(36.0), a.at(999.0)), (None, Some(1), Some(2), Some(3), Some(3)));
    assert_eq!(a.without_thin(10.0).key(), vec![1, 3]);
    assert_eq!(Column::new([(1, 50.0), (2, 5.0), (1, 50.0)]).without_thin(10.0).layers, vec![(1, 100.0)]);
    assert_eq!(relation(&[1, 2, 3], &[1, 2, 3]), Rel::Same);
    assert_eq!(relation(&[1, 2], &[1, 2, 3]), Rel::TopMissing);
    assert_eq!(relation(&[1, 2, 3], &[2, 3]), Rel::BottomMissing);
    assert_eq!(relation(&[], &[2, 3]), Rel::OneIsBasement);
    assert_eq!(relation(&[1, 3], &[1, 2, 3]), Rel::Different);
    // White, near-white, black; a fourth colour too small to show.
    let (w, n, k) = (to_lab([255.0; 3]), to_lab([250.0; 3]), to_lab([0.0; 3]));
    assert!((w[0] - 100.0).abs() < 0.1 && delta_e(w, k) > 99.0);
    assert_eq!(count_colours(&[(w, 0.5), (n, 0.3), (k, 0.18), (to_lab([255.0, 0.0, 0.0]), 0.02)]), 2);
    // A row of five cells, keys A A B A -: patches 2+1+1 cells.
    let keys = [Some('a'), Some('a'), Some('b'), Some('a'), None];
    let p = patches(&keys, &[1.0, 2.0, 4.0, 8.0, 16.0], |c| [c.wrapping_sub(1), c + 1].into_iter().filter(|&j| j < 5).collect());
    assert_eq!(p.iter().map(|x| x.0).collect::<Vec<_>>(), vec![3.0, 4.0, 8.0]);
    assert_eq!(quantiles(&[(3.0, 1.0), (1.0, 1.0), (2.0, 8.0)], &[0.1, 0.5, 1.0]), vec![1.0, 2.0, 3.0]);
    println!("self-test of the counting: passed");
}

struct Cell {
    col: Column,
    /// Range of the drawn sub-cell relief (5th to 95th percentile), true m.
    relief: f64,
    /// Colours showing: [beds drape the cells' ground, beds level across the
    /// cell, draped with the drawn 3x relief cutting beds left unstretched,
    /// draped without layers under 10 m].
    colours: [usize; 4],
    /// The same four, counting materials of any colour.
    materials: [usize; 4],
}

fn report(w: &World) {
    let space = &w.space;
    let n = space.len();
    let (r_km, sea) = (w.params.radius_m / 1000.0, w.params.sea_level_m);
    let elev = w.elevation();
    let area: Vec<f64> = (0..n).map(|c| space.area(c) * r_km * r_km).collect();
    let above: Vec<f32> = elev.iter().map(|&h| (h - sea) as f32).collect();
    let rough = detail::cell_roughness(space, &above);
    let ground = sim::ground::ground_cells(w);
    let names = &w.material_names;
    let name = |m: u16| names.get(m as usize).map_or("?", |s| s.strip_prefix("core:").unwrap_or(s)).to_string();
    let lab: Vec<[f64; 3]> = (0..names.len()).map(|m| to_lab(Composition::of_rock(MaterialId(m as u16)).colour())).collect();
    let id = |s: &str| names.iter().position(|x| x.strip_prefix("core:") == Some(s)).expect("core material") as u16;
    let (schist, basalt) = (id("schist"), id("tilted_basalt"));

    let cells: Vec<Option<Cell>> = (0..n)
        .into_par_iter()
        .map(|c| {
            if above[c] <= 0.0 {
                return None;
            }
            let mut raw = w.column_layers_at(c, 64);
            // An empty column answers with the basement as one 100 m layer.
            if raw.len() == 1 && raw[0].1 == 100.0 && w.exposed_rock(c).is_basement {
                raw.clear();
            }
            let col = Column::new(raw.into_iter().rev().map(|(m, t)| (m.0, t as f64)));

            // The drawn relief, as `Globe::surface_height_m_at_f64` (app)
            // makes it at its finest, over a square of the cell's area.
            let p0 = space.sample_pos(c);
            let side = space.area(c).sqrt();
            let e1 = sim_space::particles::perpendicular(p0);
            let e2 = [p0[1] * e1[2] - p0[2] * e1[1], p0[2] * e1[0] - p0[0] * e1[2], p0[0] * e1[1] - p0[1] * e1[0]];
            let g = &ground[c];
            let h_norm = (above[c] / 6000.0).clamp(0.0, 1.0);
            let ridge = (g.ridge as f32).max(0.35 + 0.5 * h_norm).clamp(0.0, 1.0);
            let (rock, age, erode) = (g.rockiness as f32, g.age as f32, g.erosion as f32);
            let near: Vec<usize> = std::iter::once(c).chain(space.adjacent(c)).collect();
            let mut samples = Vec::with_capacity(SIDE * SIDE);
            for iy in 0..SIDE {
                for ix in 0..SIDE {
                    let off = |i: usize| ((i as f64 + 0.5) / SIDE as f64 - 0.5) * side;
                    let (u, v) = (off(ix), off(iy));
                    let mut p = [0, 1, 2].map(|k| p0[k] + u * e1[k] + v * e2[k]);
                    let l = p.iter().map(|x| x * x).sum::<f64>().sqrt();
                    p = p.map(|x| x / l);
                    let d = detail::disp_recipe(p.map(|x| x as f32), detail::DISP_BASE, 1e-3, ridge, rock, age, erode, 0.0).h as f64;
                    let hp = height::HeightParams {
                        leaf_spacing_m: (side * w.params.radius_m) as f32,
                        roughness_m: rough[c],
                        ridge,
                        rock,
                        age,
                        erode,
                        seed: 0,
                    };
                    let h = height::eval_height(height::SplitPos::from_dir_radius(p, w.params.radius_m), hp, 0.0).h_m as f64;
                    let disp = d * rough[c] as f64 * detail::DISP_SCALE as f64 + h;
                    // The cells' ground between their centres, smoothed.
                    let (mut sw, mut sh) = (0.0, 0.0);
                    for &j in &near {
                        let q = space.sample_pos(j);
                        let d2 = (0..3).map(|k| (q[k] - p[k]).powi(2)).sum::<f64>() / (side * side);
                        let wt = (-2.0 * d2).exp_d();
                        sw += wt;
                        sh += wt * elev[j].max(sea);
                    }
                    samples.push((disp, sh / sw - elev[c]));
                }
            }
            let basement = if w.crust.continental[c] { schist } else { basalt };
            let thick = col.without_thin(THIN_M);
            let count = |col: &Column, f: &dyn Fn(&(f64, f64)) -> f64| {
                let cover = col.cover();
                let mut share: BTreeMap<u16, f64> = BTreeMap::new();
                for s in &samples {
                    *share.entry(col.at(cover + f(s)).unwrap_or(basement)).or_default() += 1.0 / samples.len() as f64;
                }
                let parts: Vec<_> = share.iter().map(|(&m, &s)| (lab[m as usize], s)).collect();
                (count_colours(&parts), parts.iter().filter(|p| p.1 >= SHOW_SHARE).count())
            };
            let k = [count(&col, &|s| s.0), count(&col, &|s| s.0 + s.1), count(&col, &|s| DRAWN * s.0), count(&thick, &|s| s.0)];
            let q = quantiles(&samples.iter().map(|s| (s.0, 1.0)).collect::<Vec<_>>(), &[0.05, 0.95]);
            Some(Cell { col, relief: q[1] - q[0], colours: k.map(|x| x.0), materials: k.map(|x| x.1) })
        })
        .collect();

    let land: Vec<usize> = (0..n).filter(|&c| cells[c].is_some()).collect();
    let cell = |c: usize| cells[c].as_ref().expect("land cell");
    let a_land: f64 = land.iter().map(|&c| area[c]).sum();
    let dry = |c: usize| w.climate.precip_m_yr[c] < 0.25;
    let bare = |c: usize| w.climate.vegetation[c] < 0.1 && ground[c].cover < 0.5;
    let share = |f: &dyn Fn(usize) -> bool| 100.0 * land.iter().filter(|&&c| f(c)).map(|&c| area[c]).sum::<f64>() / a_land;
    println!("\n=== seed {}, {:.0} Myr, {} cells ({} land, {:.1} Mkm2) ===", w.seed, w.time_yr / 1e6, n, land.len(), a_land / 1e6);
    println!(
        "land: {:.0} % dry (< 0.25 m/yr), {:.0} % bare (plants < 10 %, loose cover < 50 %), {:.0} % without layers (basement only), {:.0} % cut below its crust node's mean",
        share(&dry),
        share(&bare),
        share(&|c| cell(c).col.layers.is_empty()),
        share(&|c| w.subgrid_depth_m(c) > 0.0),
    );
    println!(
        "dip of the beds: > 5 deg on {:.0} %, > 10 deg on {:.0} %, > 25 deg on {:.0} % of the land",
        share(&|c| w.exposed_rock(c).bedding_dip_rad.to_degrees() > 5.0),
        share(&|c| w.exposed_rock(c).bedding_dip_rad.to_degrees() > 10.0),
        share(&|c| w.exposed_rock(c).bedding_dip_rad.to_degrees() > 25.0),
    );

    // --- 1 and 2: sequences -------------------------------------------------
    let thin: Vec<Option<Column>> = cells.iter().map(|c| c.as_ref().map(|c| c.col.without_thin(THIN_M))).collect();
    let keys_all: Vec<Option<Vec<u16>>> = cells.iter().map(|c| c.as_ref().map(|c| c.col.key())).collect();
    let keys_thick: Vec<Option<Vec<u16>>> = thin.iter().map(|c| c.as_ref().map(Column::key)).collect();
    let keys_top: Vec<Option<Vec<u16>>> = keys_thick.iter().map(|k| k.as_ref().map(|k| k[k.len().saturating_sub(3)..].to_vec())).collect();
    // One number per clearly different colour: schist and basalt are one.
    let mut class: Vec<u16> = Vec::new();
    for m in 0..lab.len() {
        let same = (0..m).find(|&k| class[k] as usize == k && delta_e(lab[k], lab[m]) < DE_CLEAR);
        class.push(same.unwrap_or(m) as u16);
    }
    let keys_colour: Vec<Option<Vec<u16>>> =
        thin.iter().map(|c| c.as_ref().map(|c| Column::new(c.layers.iter().map(|l| (class[l.0 as usize], l.1))).key())).collect();
    println!("\n1. Neighbouring land cells by layer sequence, % of land area; 2. distinct sequences");
    println!(
        "  {:<26} {:>6} {:>8} {:>8} {:>8} {:>9} | {:>8} {:>8} {:>8} | {:>7} {:>9}",
        "key", "same", "top-", "bottom-", "one is", "different", "patch km", "", "", "count", "for 90 %"
    );
    println!(
        "  {:<26} {:>6} {:>8} {:>8} {:>8} {:>9} | {:>8} {:>8} {:>8} | {:>7} {:>9}",
        "", "", "missing", "missing", "basement", "", "25 %", "median", "75 %", "", "land"
    );
    let adj = |c: usize| space.adjacent(c).collect::<Vec<_>>();
    for (label, keys) in [("all layers", &keys_all), ("layers >= 10 m", &keys_thick), ("top 3 layers >= 10 m", &keys_top), ("colours, layers >= 10 m", &keys_colour)] {
        let mut rel: BTreeMap<Rel, f64> = BTreeMap::new();
        let mut tot = 0.0;
        for &c in &land {
            let nb: Vec<usize> = space.adjacent(c).filter(|&j| cells[j].is_some()).collect();
            for &j in &nb {
                let wt = area[c] / nb.len() as f64;
                *rel.entry(relation(keys[c].as_ref().expect("land"), keys[j].as_ref().expect("land"))).or_default() += wt;
                tot += wt;
            }
        }
        let pc = |r: Rel| 100.0 * rel.get(&r).copied().unwrap_or(0.0) / tot;
        let sizes: Vec<(f64, f64)> = patches(keys, &area, adj).into_iter().map(|(a, wt)| ((4.0 * a / std::f64::consts::PI).sqrt(), wt)).collect();
        let q = quantiles(&sizes, &[0.25, 0.5, 0.75]);
        let mut by_key: HashMap<&Vec<u16>, f64> = HashMap::new();
        for &c in &land {
            *by_key.entry(keys[c].as_ref().expect("land")).or_default() += area[c];
        }
        let mut a: Vec<f64> = by_key.values().copied().collect();
        a.sort_by(|x, y| y.total_cmp(x));
        let mut acc = 0.0;
        let n90 = a.iter().take_while(|&&x| (acc < 0.9 * a_land, acc += x).0).count();
        println!(
            "  {label:<26} {:>6.1} {:>8.1} {:>8.1} {:>8.1} {:>9.1} | {:>8.0} {:>8.0} {:>8.0} | {:>7} {:>9}",
            pc(Rel::Same),
            pc(Rel::TopMissing),
            pc(Rel::BottomMissing),
            pc(Rel::OneIsBasement),
            pc(Rel::Different),
            q[0],
            q[1],
            q[2],
            a.len(),
            n90
        );
    }
    // Pairs reading the same crust particle agree by construction.
    let (mut same_col, mut both_base, mut tot) = (0.0, 0.0, 0.0);
    for &c in &land {
        let nb: Vec<usize> = space.adjacent(c).filter(|&j| cells[j].is_some()).collect();
        for &j in &nb {
            let wt = area[c] / nb.len() as f64;
            tot += wt;
            let (a, b) = (&cell(c).col, &cell(j).col);
            if a.layers.is_empty() && b.layers.is_empty() {
                both_base += wt;
            } else if a == b {
                same_col += wt;
            }
        }
    }
    println!(
        "  of these pairs: {:.1} % are identical columns (one crust particle), {:.1} % are both basement only",
        100.0 * same_col / tot,
        100.0 * both_base / tot
    );

    let repeats = |k: &[u16]| k.iter().collect::<BTreeSet<_>>().len() < k.len();
    println!(
        "  on {:.0} % of the land a material comes back higher up in the sequence (layers >= 10 m); on {:.0} % the top layer is a film under 1 m",
        share(&|c| repeats(keys_thick[c].as_ref().expect("land"))),
        share(&|c| cell(c).col.layers.last().is_some_and(|l| l.1 < 1.0)),
    );

    // --- 3: what the relief cuts ---------------------------------------------
    println!("\n   metres, weighted by area                              10 %     25 %     50 %     75 %     90 %");
    let by_area = |f: &dyn Fn(usize) -> f64| land.iter().map(|&c| (f(c), area[c])).collect::<Vec<_>>();
    q_line("cell size (km)", &by_area(&|c| area[c].sqrt()));
    q_line("layers per cell", &by_area(&|c| cell(c).col.layers.len() as f64));
    q_line("cover above the basement", &by_area(&|c| cell(c).col.cover()));
    q_line("top layer's thickness", &by_area(&|c| cell(c).col.layers.last().map_or(0.0, |l| l.1)));
    q_line("relief drawn inside a cell (5-95 %, true m)", &by_area(&|c| cell(c).relief));
    let near_top = |lo: f64, hi: f64| {
        let mut v = Vec::new();
        for &c in &land {
            let mut d = 0.0;
            for l in cell(c).col.layers.iter().rev() {
                if d >= lo && d < hi {
                    v.push((l.1, area[c]));
                }
                d += l.1;
            }
        }
        v
    };
    q_line("thickness of layers starting 0-100 m down", &near_top(0.0, 100.0));
    q_line("thickness of layers starting 100-500 m down", &near_top(100.0, 500.0));
    q_line("thickness of layers starting deeper", &near_top(500.0, 1e9));

    println!("\n3. Colours showing inside a cell (>= 5 % of it, colours > {DE_CLEAR} apart), % of area      1      2     3+ | materials 2+");
    let is_all = |_: usize| true;
    let sets: [(&str, &dyn Fn(usize) -> bool); 3] = [("all land", &is_all), ("dry land", &dry), ("bare land", &bare)];
    for (k, how) in ["beds follow the cells' ground", "beds level across the cell", "3x relief, beds not stretched", "follow ground, layers >= 10 m"].iter().enumerate() {
        for (set, f) in &sets {
            let a: f64 = land.iter().filter(|&&c| f(c)).map(|&c| area[c]).sum();
            let pc = |g: &dyn Fn(&Cell) -> bool| 100.0 * land.iter().filter(|&&c| f(c) && g(cell(c))).map(|&c| area[c]).sum::<f64>() / a;
            println!(
                "  {how:<32} {set:<12} {:>38.1} {:>6.1} {:>6.1} | {:>6.1}",
                pc(&|x| x.colours[k] <= 1),
                pc(&|x| x.colours[k] == 2),
                pc(&|x| x.colours[k] >= 3),
                pc(&|x| x.materials[k] >= 2)
            );
        }
    }

    // Where the design would show bands that go on into the next cells.
    let goes_on = |c: usize| {
        let nb: Vec<usize> = space.adjacent(c).filter(|&j| cells[j].is_some()).collect();
        let key = |c: usize| keys_thick[c].as_ref().expect("land");
        let same = nb.iter().filter(|&&j| matches!(relation(key(c), key(j)), Rel::Same | Rel::TopMissing)).count();
        2 * same >= nb.len().max(1)
    };
    let flat = |c: usize| w.exposed_rock(c).bedding_dip_rad.to_degrees() <= 10.0;
    for (set, f) in &sets {
        let a: f64 = land.iter().filter(|&&c| f(c)).map(|&c| area[c]).sum();
        let pc = |g: &dyn Fn(usize) -> bool| 100.0 * land.iter().filter(|&&c| f(c) && g(c)).map(|&c| area[c]).sum::<f64>() / a;
        println!(
            "  {set}: 2+ colours (layers >= 10 m) {:.1} %; and dip <= 10 deg {:.1} %; and half the neighbours share the sequence {:.1} %",
            pc(&|c| cell(c).colours[3] >= 2),
            pc(&|c| cell(c).colours[3] >= 2 && flat(c)),
            pc(&|c| cell(c).colours[3] >= 2 && flat(c) && goes_on(c))
        );
    }

    // --- 4: do the boundaries line up ------------------------------------------
    let (mut jump, mut rel_jump, mut base_jump, mut ground_jump, mut relief) = (vec![], vec![], vec![], vec![], vec![]);
    for &c in &land {
        let a = thin[c].as_ref().expect("land");
        let nb: Vec<usize> = space.adjacent(c).filter(|&j| cells[j].is_some()).collect();
        for &j in &nb {
            let b = thin[j].as_ref().expect("land");
            // Not pairs reading one particle: they agree by construction.
            if a.layers.len() < 2 || a.key() != b.key() || cell(c).col == cell(j).col {
                continue;
            }
            let wt = area[c] / nb.len() as f64;
            let (ha, hb) = (a.boundaries(), b.boundaries());
            for (i, (x, y)) in ha.iter().zip(&hb).enumerate() {
                let each = wt / ha.len() as f64;
                jump.push(((x - y).abs(), each));
                let band = 0.25 * (a.layers[i].1 + a.layers[i + 1].1 + b.layers[i].1 + b.layers[i + 1].1);
                rel_jump.push((100.0 * (x - y).abs() / band, each));
            }
            base_jump.push((((elev[c] - a.cover()) - (elev[j] - b.cover())).abs(), wt));
            ground_jump.push(((elev[c] - elev[j]).abs(), wt));
            relief.push((cell(c).relief, wt));
        }
    }
    println!("\n4. Neighbours with one sequence (layers >= 10 m, two or more, other particle), true m");
    q_line("boundary height above basement, jump", &jump);
    q_line("  the same, % of the bands' thickness", &rel_jump);
    q_line("basement height, jump", &base_jump);
    q_line("ground height, jump", &ground_jump);
    q_line("relief drawn inside the cell", &relief);

    // --- 5: colours ------------------------------------------------------------
    let mut thick: BTreeMap<u16, f64> = BTreeMap::new();
    let mut top: BTreeMap<u16, f64> = BTreeMap::new();
    let mut contrast = Vec::new();
    for &c in &land {
        let l = &cell(c).col.layers;
        for x in l {
            *thick.entry(x.0).or_default() += x.1 * area[c];
        }
        *top.entry(l.last().map_or(if w.crust.continental[c] { schist } else { basalt }, |x| x.0)).or_default() += area[c];
        for p in l.windows(2) {
            contrast.push((delta_e(lab[p[0].0 as usize], lab[p[1].0 as usize]), area[c]));
        }
    }
    let all: f64 = thick.values().sum();
    // Whole columns of the continental particles, as the sim keeps them.
    {
        use sim_space::particles::{CrustType, State};
        let parts = &w.plates.particles;
        let (cols, thick_m) = (parts.columns(), w.plates.particle_thickness_m());
        let cont: Vec<usize> =
            (0..parts.len()).filter(|&k| parts.states()[k] == State::Surface && parts.crust(k) == CrustType::Continental).collect();
        let of = |f: &dyn Fn(usize) -> f64| cont.iter().map(|&k| (f(k), parts.areas()[k])).collect::<Vec<_>>();
        let part = |v: Vec<(f64, f64)>| 100.0 * v.iter().map(|x| x.0 * x.1).sum::<f64>() / v.iter().map(|x| x.1).sum::<f64>();
        let layers = quantiles(&of(&|k| cols.get(k).len() as f64), &[0.5, 0.9]);
        let depth = of(&|k| cols.depth(k) as f64 / 1000.0);
        println!(
            "\nColumns of continental particles: {:.0} layers at the median, {:.0} at 90 %; thickest {:.1} km, 99 % under {:.1} km; over 20 km on {:.1} % of the area; thicker than its crust on {:.1} %",
            layers[0],
            layers[1],
            depth.iter().map(|x| x.0).fold(0.0, f64::max),
            quantiles(&depth, &[0.99])[0],
            part(of(&|k| if cols.depth(k) > 20_000.0 { 1.0 } else { 0.0 })),
            part(of(&|k| if cols.depth(k) as f64 > thick_m[k] + 1.0 { 1.0 } else { 0.0 })),
        );
    }

    println!("\n5. Materials in land columns (top: on top of the column, basement as schist or basalt)");
    println!("  material             % volume  % top    sRGB           L     a     b");
    let mut rows: Vec<u16> = thick.keys().chain(top.keys()).copied().collect::<BTreeSet<_>>().into_iter().collect();
    rows.sort_by(|a, b| thick.get(b).unwrap_or(&0.0).total_cmp(thick.get(a).unwrap_or(&0.0)));
    for m in rows {
        let c = Composition::of_rock(MaterialId(m)).colour();
        let l = lab[m as usize];
        println!(
            "  {:<20} {:>8.1} {:>6.1}    {:>3.0} {:>3.0} {:>3.0}  {:>6.0} {:>5.0} {:>5.0}",
            name(m),
            100.0 * thick.get(&m).unwrap_or(&0.0) / all,
            100.0 * top.get(&m).unwrap_or(&0.0) / a_land,
            c[0],
            c[1],
            c[2],
            l[0],
            l[1],
            l[2]
        );
    }
    q_line("colour step between touching layers (Lab)", &contrast);

    // --- cells to check by hand --------------------------------------------------
    println!("\nCells to check against `ex column` (bottom up, m); particle = one with exactly these layers");
    let parts = &w.plates.particles;
    // `ex column`'s "platform" sample, chosen by its rule.
    let dips = w.plates.particle_bedding_dip_rad();
    let sample = (0..parts.len()).find(|&k| {
        parts.state(k) == sim_space::particles::State::Surface
            && parts.crust(k) == sim_space::particles::CrustType::Continental
            && parts.columns().get(k).len() >= 4
            && dips[k].to_degrees() < 15.0
    });
    if let Some(k) = sample {
        let col = Column::new(parts.columns().get(k).iter().map(|l| (l.material, l.thickness as f64)));
        let on: Vec<usize> = land.iter().copied().filter(|&c| cell(c).col == col).collect();
        let text: Vec<String> = col.layers.iter().map(|l| format!("{} {:.0}", name(l.0), l.1)).collect();
        println!("  platform sample p#{k}, land cells reading it {on:?}: {}", text.join(" / "));
    }
    let layered: Vec<usize> = land.iter().copied().filter(|&c| cell(c).col.layers.len() >= 3 && w.subgrid_depth_m(c) == 0.0).collect();
    for &c in layered.iter().step_by((layered.len() / 4).max(1)).take(4) {
        let k = (0..parts.len()).find(|&k| Column::new(parts.columns().get(k).iter().map(|l| (l.material, l.thickness as f64))) == cell(c).col);
        let text: Vec<String> = cell(c).col.layers.iter().map(|l| format!("{} {:.0}", name(l.0), l.1)).collect();
        let plate = k.map(|k| parts.plates()[k] as usize);
        let away = k.zip(plate).map(|(k, p)| {
            let (a, b) = (w.plates.to_rest(p, space.sample_pos(c)), parts.rest()[k]);
            (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f64>().sqrt() * r_km
        });
        println!("  cell {c} ({:.0} km), p#{} {:.0} km away: {}", area[c].sqrt(), k.unwrap_or(usize::MAX), away.unwrap_or(f64::NAN), text.join(" / "));
    }
}

/// The top [`HILLSIDE_M`] of the land: how steep its beds are, how far the
/// rocks go on into the next cells, and how much could show level bands, for
/// active belts, worn belts and quiet interiors apart.
fn hillside(w: &World) {
    use sim::tectonics::Boundary;
    let (space, n) = (&w.space, w.space.len());
    let area: Vec<f64> = (0..n).map(|c| space.area(c)).collect();
    let elev = w.elevation();
    let land: Vec<bool> = (0..n).map(|c| elev[c] > w.params.sea_level_m).collect();
    let node = |c: usize| w.crust_grid.transfer_ref().map_or(c, |t| t.node_of(c));
    let mut active: Vec<bool> = (0..n)
        .map(|c| {
            let k = node(c);
            matches!(w.plates.boundary[k], Boundary::Collision | Boundary::Subduction | Boundary::IslandArc) && w.plates.tectonic_uplift_at(k) > 0.0
        })
        .collect();
    for _ in 0..ACTIVE_RINGS {
        active = (0..n).map(|c| active[c] || space.adjacent(c).any(|j| active[j])).collect();
    }
    let pluton = w.plates.particle_pluton_share();
    let worn: Vec<bool> =
        (0..n).map(|c| w.dominant_particle_of_node(node(c)).is_some_and(|k| pluton[k] >= BELT_UPLIFT_M * PLUTON_PER_M)).collect();
    let dip: Vec<f64> = (0..n).map(|c| w.exposed_rock(c).bedding_dip_rad.to_degrees()).collect();
    let basement = |c: usize| if w.crust.continental[c] { 0u16 } else { 1u16 };
    // Rocks from the top down to HILLSIDE_M, layers of THIN_M or more; the
    // basement (by kind, above every material id) where the column is shorter.
    let top: Vec<Vec<u16>> = (0..n)
        .into_par_iter()
        .map(|c| {
            if !land[c] {
                return Vec::new();
            }
            let mut left = HILLSIDE_M;
            let mut down = Vec::new();
            let mut raw = w.column_layers_at(c, 64);
            // An empty column answers with the basement as one 100 m layer.
            if raw.len() == 1 && raw[0].1 == 100.0 && w.exposed_rock(c).is_basement {
                raw.clear();
            }
            for (m, t) in raw {
                let t = (t as f64).min(left);
                down.push((m.0, t));
                left -= t;
                if left <= 0.0 {
                    break;
                }
            }
            down.push((u16::MAX - basement(c), left));
            Column::new(down).without_thin(THIN_M).key()
        })
        .collect();
    let lab_of = |m: u16| {
        let id = |s: &str| w.material_names.iter().position(|x| x.strip_prefix("core:") == Some(s)).expect("core material") as u16;
        let m = if m >= u16::MAX - 1 { id(if m == u16::MAX { "schist" } else { "tilted_basalt" }) } else { m };
        to_lab(Composition::of_rock(MaterialId(m)).colour())
    };
    let colours: Vec<usize> = top.par_iter().map(|k| count_colours(&k.iter().map(|&m| (lab_of(m), 1.0)).collect::<Vec<_>>())).collect();
    let half = |c: usize, f: &dyn Fn(usize) -> bool| {
        let nb: Vec<usize> = space.adjacent(c).filter(|&j| land[j]).collect();
        2 * nb.iter().filter(|&&j| f(j)).count() >= nb.len().max(1)
    };
    println!("\n0. HILLSIDE seed {} {:.0} Myr: top {HILLSIDE_M} m; belt = uplift >= {BELT_UPLIFT_M} m; % of the group's area", w.seed, w.time_yr / 1e6);
    println!(
        "  {:<9} {:>6} | {:>5} {:>5} {:>5} | {:>5} {:>5} {:>5} {:>6} | {:>5} {:>6} | {:>5} {:>6} {:>6} {:>6}",
        "group", "% land", "dip50", "dip75", "dip90", "<=2", "<=5", "<=10", "nb<=2", "same", "baseonly", "2+col", "&<=10", "&half", "&<=3"
    );
    let a_land: f64 = (0..n).filter(|&c| land[c]).map(|c| area[c]).sum();
    let groups: [(&str, &dyn Fn(usize) -> bool); 4] = [
        ("active", &|c| active[c]),
        ("worn", &|c| !active[c] && worn[c]),
        ("interior", &|c| !active[c] && !worn[c]),
        ("all", &|_| true),
    ];
    for (name, f) in groups {
        let cs: Vec<usize> = (0..n).filter(|&c| land[c] && f(c)).collect();
        let a: f64 = cs.iter().map(|&c| area[c]).sum();
        let pc = |g: &dyn Fn(usize) -> bool| 100.0 * cs.iter().filter(|&&c| g(c)).map(|&c| area[c]).sum::<f64>() / a;
        // Share of neighbours, averaged over the group's area.
        let nb = |g: &dyn Fn(usize, usize) -> bool| {
            let v = cs.iter().map(|&c| {
                let (mut all, mut yes) = (0.0, 0.0);
                for j in space.adjacent(c).filter(|&j| land[j]) {
                    all += 1.0;
                    yes += if g(c, j) { 1.0 } else { 0.0 };
                }
                (if all > 0.0 { yes / all } else { 0.0 }) * area[c]
            });
            100.0 * v.sum::<f64>() / a
        };
        let q = quantiles(&cs.iter().map(|&c| (dip[c], area[c])).collect::<Vec<_>>(), &[0.5, 0.75, 0.9]);
        let goes_on = |c: usize| half(c, &|j| top[j] == top[c]);
        println!(
            "  {name:<9} {:>6.1} | {:>5.1} {:>5.1} {:>5.1} | {:>5.1} {:>5.1} {:>5.1} {:>6.1} | {:>5.1} {:>6.1} | {:>5.1} {:>6.1} {:>6.1} {:>6.1}",
            100.0 * a / a_land,
            q[0],
            q[1],
            q[2],
            pc(&|c| dip[c] <= 2.0),
            pc(&|c| dip[c] <= 5.0),
            pc(&|c| dip[c] <= 10.0),
            nb(&|c, j| (dip[c] - dip[j]).abs() <= 2.0),
            nb(&|c, j| top[c] == top[j]),
            pc(&|c| top[c].len() == 1 && top[c][0] >= u16::MAX - 1),
            pc(&|c| colours[c] >= 2),
            pc(&|c| colours[c] >= 2 && dip[c] <= 10.0),
            pc(&|c| colours[c] >= 2 && dip[c] <= 10.0 && goes_on(c)),
            pc(&|c| colours[c] >= 2 && dip[c] <= 3.0 && goes_on(c)),
        );
    }
    beds_table(w, &land, &area, &colours, &groups);
}

/// A layer shows thin beds of two colours when drawn, for the first estimate
/// (a guess for the drawing job): strong rhythm, mixed oxidation (red and
/// grey mottled), an ash fall, or frequent pauses (old soils).
fn shows_beds(b: &Beds) -> bool {
    b.rhythm >= 0.5 || (0.25..=0.75).contains(&b.ox) || b.ash >= 0.3 || b.pause >= 0.5
}

/// 0b. BEDS: how each layer in a hillside's top HILLSIDE_M was laid down,
/// weighted by area and thickness, and how many hillsides would show two or
/// more colours once thin beds are drawn. Reads the dominant particle's
/// column from its top (ignores the sub-grid depth: a near-surface sketch).
fn beds_table(w: &World, land: &[bool], area: &[f64], colours: &[usize], groups: &[(&str, &dyn Fn(usize) -> bool)]) {
    let n = w.space.len();
    let cols = w.plates.particles.columns();
    let top: Vec<Vec<(f32, u16)>> = (0..n)
        .map(|c| {
            let node = w.crust_grid.transfer_ref().map_or(c, |t| t.node_of(c));
            let mut left = HILLSIDE_M as f32;
            let mut out = Vec::new();
            if land[c] && let Some(k) = w.dominant_particle_of_node(node) {
                for l in cols.get(k).iter().rev() {
                    let t = l.thickness.min(left);
                    out.push((t, l.beds));
                    left -= t;
                    if left <= 0.0 {
                        break;
                    }
                }
            }
            out
        })
        .collect();
    println!("\n0b. BEDS seed {} {:.0} Myr: top {HILLSIDE_M} m of stored layers, p10/p50/p90 by area x thickness", w.seed, w.time_yr / 1e6);
    println!("  {:<9} {:>7} | {:>14} | {:>14} | {:>14} | {:>14} | {:>6} {:>6}", "group", "unknown", "rhythm", "ox", "ash", "pause", "2+now", "2+beds");
    for (name, f) in groups {
        let cs: Vec<usize> = (0..n).filter(|&c| land[c] && f(c)).collect();
        let a: f64 = cs.iter().map(|&c| area[c]).sum();
        let mut v: [Vec<(f64, f64)>; 4] = Default::default();
        let (mut unk, mut all) = (0.0, 0.0);
        for &c in &cs {
            for &(t, b) in &top[c] {
                let wt = area[c] * t as f64;
                all += wt;
                match Beds::unpack(b) {
                    None => unk += wt,
                    Some(x) => {
                        for (i, y) in [x.rhythm, x.ox, x.ash, x.pause].into_iter().enumerate() {
                            v[i].push((y as f64, wt));
                        }
                    }
                }
            }
        }
        let q = |i: usize| {
            let q = quantiles(&v[i], &[0.1, 0.5, 0.9]);
            format!("{:.2}/{:.2}/{:.2}", q[0], q[1], q[2])
        };
        let pc = |g: &dyn Fn(usize) -> bool| 100.0 * cs.iter().filter(|&&c| g(c)).map(|&c| area[c]).sum::<f64>() / a.max(1e-30);
        let bedded = |c: usize| top[c].iter().any(|&(t, b)| t as f64 >= THIN_M && Beds::unpack(b).is_some_and(|x| shows_beds(&x)));
        println!(
            "  {name:<9} {:>6.1}% | {:>14} | {:>14} | {:>14} | {:>14} | {:>6.1} {:>6.1}",
            100.0 * unk / all.max(1e-30),
            q(0),
            q(1),
            q(2),
            q(3),
            pc(&|c| colours[c] >= 2),
            pc(&|c| colours[c] >= 2 || bedded(c)),
        );
    }
}

use sim_space::columns::Beds;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let level: u32 = args.first().and_then(|s| s.parse().ok()).unwrap_or(7);
    let seed: u32 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(1);
    let ages: Vec<f64> = args.get(2).map_or("300,600", String::as_str).split(',').filter_map(|s| s.parse().ok()).collect();
    selftest();
    let mut w = World::new(level, seed, Params::default());
    let dt = 5e5; // as `ex column`
    for myr in ages {
        while w.time_yr < myr * 1e6 - 0.5 * dt {
            w.step(dt);
        }
        hillside(&w);
        if args.get(3).map(String::as_str) != Some("hillside") {
            report(&w);
        }
    }
}
