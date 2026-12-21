//! The patch's regular grid and drainage routing.
//!
//! Written for the focus patch, which was removed on 2026-12-20; the rules
//! are kept for layer 1 and layer 2, so "patch" here means any local grid.

use std::cmp::Ordering;
use std::collections::{BinaryHeap, VecDeque};

use rayon::prelude::*;

const OFFS: [(i64, i64); 8] = [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (1, -1), (-1, 1), (-1, -1)];

/// An `n` × `n` grid of square cells `dx` metres apart, row-major.
pub struct Grid {
    pub n: usize,
    pub dx: f64,
}

impl Grid {
    /// Map position of cell `i`, m.
    pub fn xy(&self, i: usize) -> (f64, f64) {
        ((i % self.n) as f64 * self.dx, (i / self.n) as f64 * self.dx)
    }

    /// The eight neighbours of cell `i` inside the grid, with distances.
    pub fn nbrs(&self, i: usize) -> impl Iterator<Item = (usize, f64)> + '_ {
        let (x, y) = ((i % self.n) as i64, (i / self.n) as i64);
        let n = self.n as i64;
        OFFS.iter().filter_map(move |&(dx, dy)| {
            let (a, b) = (x + dx, y + dy);
            (a >= 0 && b >= 0 && a < n && b < n)
                .then(|| ((b * n + a) as usize, if dx != 0 && dy != 0 { self.dx * std::f64::consts::SQRT_2 } else { self.dx }))
        })
    }

    /// Bilinear sample of a field at map position (m), clamped to the grid.
    pub fn sample(&self, f: &[f64], x: f64, y: f64) -> f64 {
        let m = (self.n - 1) as f64;
        let (fx, fy) = ((x / self.dx).clamp(0.0, m - 1e-6), (y / self.dx).clamp(0.0, m - 1e-6));
        let (x0, y0) = (fx as usize, fy as usize);
        let (tx, ty) = (fx - x0 as f64, fy - y0 as f64);
        let at = |a: usize, b: usize| f[b * self.n + a];
        let top = at(x0, y0) * (1.0 - tx) + at(x0 + 1, y0) * tx;
        let bot = at(x0, y0 + 1) * (1.0 - tx) + at(x0 + 1, y0 + 1) * tx;
        top * (1.0 - ty) + bot * ty
    }
}

#[derive(PartialEq)]
struct Item(f64, u32);
impl Eq for Item {}
impl Ord for Item {
    fn cmp(&self, o: &Self) -> Ordering {
        o.0.total_cmp(&self.0).then(o.1.cmp(&self.1))
    }
}
impl PartialOrd for Item {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}

/// Drainage on the current surface.
pub struct Flow {
    /// Surface with lakes filled (a tiny gradient across them), m.
    pub filled: Vec<f64>,
    /// Receiver per cell (itself at the outlet).
    pub rec: Vec<u32>,
    /// Distance to the receiver, m.
    pub dist: Vec<f64>,
    /// Receivers before donors.
    pub stack: Vec<u32>,
    /// Discharge, m³/yr.
    pub q: Vec<f64>,
    closed: Vec<bool>,
    /// Donor lists (compressed): donors of cell i are
    /// `donors[first[i]..first[i + 1]]`.
    first: Vec<u32>,
    donors: Vec<u32>,
    /// Time in the fill, the receivers, and ordering plus accumulation.
    pub parts: [std::time::Duration; 3],
    heap: BinaryHeap<Item>,
    pit: VecDeque<(f64, u32)>,
}

impl Flow {
    pub fn new(cells: usize) -> Self {
        Flow {
            filled: vec![0.0; cells],
            rec: vec![0; cells],
            dist: vec![0.0; cells],
            stack: Vec::with_capacity(cells),
            q: vec![0.0; cells],
            closed: vec![false; cells],
            first: vec![0; cells + 1],
            donors: vec![0; cells],
            parts: Default::default(),
            heap: BinaryHeap::new(),
            pit: VecDeque::new(),
        }
    }
}

/// The rise across a filled lake per cell, m: keeps flow moving on flats.
const EPS: f64 = 1e-4;

/// Drainage on `h`: lakes filled from the outlets, steepest descent on the
/// filled surface, discharge accumulated downstream: `cell_runoff[i]` m³/yr
/// from each cell plus each inflow's m³/yr entering at its cell.
///
/// The fill is Barnes et al.'s (2014) Priority-Flood+ε: cells raised into a
/// depression go through a plain queue, the rest through the heap. (A radix
/// heap was tried: twice as slow here.) Because that changes the order cells
/// are reached in, the receivers-before-donors order (`stack`) is built
/// afterwards from the receivers, breadth-first from the outlet.
pub fn route(g: &Grid, h: &[f64], outlets: &[usize], cell_runoff: &[f64], inflows: &[(usize, f64)], f: &mut Flow) {
    let n = h.len();
    let t0 = std::time::Instant::now();
    f.closed.fill(false);
    f.heap.clear();
    f.pit.clear();
    let mut is_outlet = vec![false; n];
    for &o in outlets {
        is_outlet[o] = true;
        f.filled[o] = h[o];
        f.closed[o] = true;
        f.heap.push(Item(h[o], o as u32));
    }
    loop {
        let (lev, i) = match f.pit.pop_front() {
            Some(x) => x,
            None => match f.heap.pop() {
                Some(Item(lev, i)) => (lev, i),
                None => break,
            },
        };
        for (j, _) in g.nbrs(i as usize) {
            if f.closed[j] {
                continue;
            }
            f.closed[j] = true;
            if h[j] <= lev + EPS {
                f.filled[j] = lev + EPS;
                f.pit.push_back((f.filled[j], j as u32));
            } else {
                f.filled[j] = h[j];
                f.heap.push(Item(h[j], j as u32));
            }
        }
    }

    let t1 = std::time::Instant::now();
    // Steepest descent on the filled surface, per cell in parallel.
    let filled = &f.filled;
    let pairs: Vec<(u32, f64)> = (0..n)
        .into_par_iter()
        .map(|i| {
            let (mut rec, mut dist, mut best) = (i as u32, g.dx, 0.0);
            if !is_outlet[i] {
                for (j, d) in g.nbrs(i) {
                    let s = (filled[i] - filled[j]) / d;
                    if s > best {
                        best = s;
                        rec = j as u32;
                        dist = d;
                    }
                }
            }
            (rec, dist)
        })
        .collect();
    for (i, (r, d)) in pairs.into_iter().enumerate() {
        f.rec[i] = r;
        f.dist[i] = d;
    }

    let t2 = std::time::Instant::now();
    // Receivers before donors: donor lists, then breadth-first from the
    // outlets (every cell drains to one on the filled surface).
    f.first.fill(0);
    for i in 0..n {
        let r = f.rec[i] as usize;
        if r != i {
            f.first[r + 1] += 1;
        }
    }
    for i in 0..n {
        f.first[i + 1] += f.first[i];
    }
    let mut fill_at: Vec<u32> = f.first[..n].to_vec();
    for i in 0..n {
        let r = f.rec[i] as usize;
        if r != i {
            f.donors[fill_at[r] as usize] = i as u32;
            fill_at[r] += 1;
        }
    }
    f.stack.clear();
    for i in 0..n {
        if f.rec[i] as usize == i {
            f.stack.push(i as u32);
        }
    }
    let mut k = 0;
    while k < f.stack.len() {
        let i = f.stack[k] as usize;
        for &d in &f.donors[f.first[i] as usize..f.first[i + 1] as usize] {
            f.stack.push(d);
        }
        k += 1;
    }
    debug_assert_eq!(f.stack.len(), n, "every cell drains to a base");

    f.q.copy_from_slice(cell_runoff);
    for &(i, q) in inflows {
        f.q[i] += q;
    }
    for &i in f.stack.iter().rev() {
        let r = f.rec[i as usize] as usize;
        if r != i as usize {
            f.q[r] += f.q[i as usize];
        }
    }
    let t3 = std::time::Instant::now();
    f.parts[0] += t1 - t0;
    f.parts[1] += t2 - t1;
    f.parts[2] += t3 - t2;
}
