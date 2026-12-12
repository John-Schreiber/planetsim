//! The cube faces and the equiangular warp, shared with the CDLOD tiles
//! (`docs/sim-space.md` §1).
//!
//! This module owns the face table. The app's tiles (`render/tiles.rs`)
//! use the same faces in Bevy axes; a test there checks that they match
//! this table after the axis change (Bevy `(x, y, z)` is sim `(x, −z, y)`).
//!
//! The warp is the tangent (equiangular) projection:
//! `s = tan((2u − 1)·π/4)`, `dir = normalize(normal + s·right + t·up)`.
//! Grid lines are great circles, so every node edge is a great-circle arc
//! and a child's edge lies exactly on its parent's.

use std::f64::consts::FRAC_PI_4;
use std::sync::LazyLock;

use sim_core::dmath::DetMath;
use sim_core::mesh::{V3, dot, normalize};

use crate::key::MAX_LEVEL;

/// Face frames `(normal, right (+u), up (+v))` in sim axes (Z up). Face
/// order and orientation are the tiles': 0 `+X`, 1 `−X`, 2 `+Y`, 3 `−Y`,
/// 4 `+Z`, 5 `−Z` in Bevy axes. Each frame is right-handed
/// (`right × up = normal`).
pub const FACES: [(V3, V3, V3); 6] = [
    ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]),
    ([-1.0, 0.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, 1.0]),
    ([0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
    ([0.0, 0.0, -1.0], [1.0, 0.0, 0.0], [0.0, -1.0, 0.0]),
    ([0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
    ([0.0, 1.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
];

/// A node edge, numbered as in the tiles' seam test.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize)]
pub enum Edge {
    /// `v = 0`
    Bottom = 0,
    /// `v = 1`
    Top = 1,
    /// `u = 0`
    Left = 2,
    /// `u = 1`
    Right = 3,
}

impl Edge {
    pub const ALL: [Edge; 4] = [Edge::Bottom, Edge::Top, Edge::Left, Edge::Right];

    pub fn opposite(self) -> Edge {
        match self {
            Edge::Bottom => Edge::Top,
            Edge::Top => Edge::Bottom,
            Edge::Left => Edge::Right,
            Edge::Right => Edge::Left,
        }
    }

    /// Whether the edge runs along `u` (bottom, top) rather than `v`.
    pub fn along_u(self) -> bool {
        matches!(self, Edge::Bottom | Edge::Top)
    }
}

/// Gnomonic coordinate of a face coordinate: `tan((2u − 1)·π/4)`.
#[inline]
pub fn warp(u: f64) -> f64 {
    ((2.0 * u - 1.0) * FRAC_PI_4).tan_d()
}

/// Inverse of [`warp`].
#[inline]
pub fn unwarp(s: f64) -> f64 {
    (s.atan_d() / FRAC_PI_4 + 1.0) * 0.5
}

/// `(face, u, v)` to a unit direction (sim axes).
pub fn face_uv_to_dir(face: u8, u: f64, v: f64) -> V3 {
    let (n, r, up) = FACES[face as usize];
    let (s, t) = (warp(u), warp(v));
    normalize([0, 1, 2].map(|k| n[k] + s * r[k] + t * up[k]))
}

/// The face a direction falls on: the largest absolute component, ties
/// broken as the tiles do (Bevy x, then y, then z: sim x, then z, then y).
pub fn dir_to_face(d: V3) -> u8 {
    let (ax, ay, az) = (d[0].abs(), d[1].abs(), d[2].abs());
    // Bevy (x, y, z) = sim (x, z, −y).
    if ax >= az && ax >= ay {
        if d[0] >= 0.0 { 0 } else { 1 }
    } else if az >= ay {
        if d[2] >= 0.0 { 2 } else { 3 }
    } else if -d[1] >= 0.0 {
        4
    } else {
        5
    }
}

/// A direction to `(face, u, v)`, with `u, v ∈ [0, 1]`.
pub fn dir_to_face_uv(d: V3) -> (u8, f64, f64) {
    let face = dir_to_face(d);
    let (n, r, up) = FACES[face as usize];
    let dn = dot(d, n).max(1e-300);
    let s = (dot(d, r) / dn).clamp(-1.0, 1.0);
    let t = (dot(d, up) / dn).clamp(-1.0, 1.0);
    (face, unwarp(s).clamp(0.0, 1.0), unwarp(t).clamp(0.0, 1.0))
}

/// Where an edge of one face continues on the next face.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seam {
    /// The neighbouring face.
    pub face: u8,
    /// Its edge that meets this one.
    pub edge: Edge,
    /// Whether the along-edge coordinate runs the other way there.
    pub reversed: bool,
}

/// Integer cube coordinates of a face point `(u, v) ∈ {0, 1}²`:
/// `normal + (2u − 1)·right + (2v − 1)·up`, exact.
fn corner(face: u8, u: i32, v: i32) -> [i32; 3] {
    let (n, r, up) = FACES[face as usize];
    [0, 1, 2].map(|k| n[k] as i32 + (2 * u - 1) * r[k] as i32 + (2 * v - 1) * up[k] as i32)
}

/// An edge's start and end corners, in the direction its coordinate grows.
fn edge_ends(face: u8, e: Edge) -> ([i32; 3], [i32; 3]) {
    match e {
        Edge::Bottom => (corner(face, 0, 0), corner(face, 1, 0)),
        Edge::Top => (corner(face, 0, 1), corner(face, 1, 1)),
        Edge::Left => (corner(face, 0, 0), corner(face, 0, 1)),
        Edge::Right => (corner(face, 1, 0), corner(face, 1, 1)),
    }
}

/// The seam table `[face][edge]`, computed once by matching edge corners.
pub static SEAMS: LazyLock<[[Seam; 4]; 6]> = LazyLock::new(|| {
    std::array::from_fn(|f| {
        std::array::from_fn(|e| {
            let (a0, a1) = edge_ends(f as u8, Edge::ALL[e]);
            for g in 0..6u8 {
                if g as usize == f {
                    continue;
                }
                for eg in Edge::ALL {
                    let (b0, b1) = edge_ends(g, eg);
                    if (a0, a1) == (b0, b1) {
                        return Seam { face: g, edge: eg, reversed: false };
                    }
                    if (a0, a1) == (b1, b0) {
                        return Seam { face: g, edge: eg, reversed: true };
                    }
                }
            }
            unreachable!("every cube edge is shared by two faces")
        })
    })
});

/// The seam beyond edge `e` of face `face`.
pub fn seam(face: u8, e: Edge) -> Seam {
    SEAMS[face as usize][e as usize]
}

/// The same-level neighbour of node `(face, level, ix, iy)` across edge
/// `e`, across a cube seam if needed: `(face, ix, iy)`.
pub fn step(face: u8, level: u8, ix: u32, iy: u32, e: Edge) -> (u8, u32, u32) {
    let n = 1u32 << level;
    let inside = match e {
        Edge::Bottom => iy.checked_sub(1).map(|y| (ix, y)),
        Edge::Top => (iy + 1 < n).then_some((ix, iy + 1)),
        Edge::Left => ix.checked_sub(1).map(|x| (x, iy)),
        Edge::Right => (ix + 1 < n).then_some((ix + 1, iy)),
    };
    if let Some((x, y)) = inside {
        return (face, x, y);
    }
    let s = seam(face, e);
    let k = if e.along_u() { ix } else { iy };
    let k = if s.reversed { n - 1 - k } else { k };
    let (x, y) = match s.edge {
        Edge::Bottom => (k, 0),
        Edge::Top => (k, n - 1),
        Edge::Left => (0, k),
        Edge::Right => (n - 1, k),
    };
    (s.face, x, y)
}

/// Every face coordinate a level-28 integer point `(face, x, y)` has: one
/// for an interior point, two on a seam, three at a cube corner. Sorted.
pub fn point_reps(face: u8, x: u32, y: u32) -> Vec<(u8, u32, u32)> {
    let n = 1u32 << MAX_LEVEL;
    let mut out = vec![(face, x, y)];
    let mut i = 0;
    while i < out.len() {
        let (f, x, y) = out[i];
        for e in Edge::ALL {
            let on = match e {
                Edge::Bottom => y == 0,
                Edge::Top => y == n,
                Edge::Left => x == 0,
                Edge::Right => x == n,
            };
            if !on {
                continue;
            }
            let s = seam(f, e);
            let k = if e.along_u() { x } else { y };
            let k = if s.reversed { n - k } else { k };
            let p = match s.edge {
                Edge::Bottom => (s.face, k, 0),
                Edge::Top => (s.face, k, n),
                Edge::Left => (s.face, 0, k),
                Edge::Right => (s.face, n, k),
            };
            if !out.contains(&p) {
                out.push(p);
            }
        }
        i += 1;
    }
    out.sort_unstable();
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim_core::mesh::{cross, length, sub};

    #[test]
    fn faces_are_right_handed_and_round_trip() {
        for (f, &(n, r, u)) in FACES.iter().enumerate() {
            assert_eq!(cross(r, u), n, "face {f}");
            for i in 1..10 {
                for j in 1..10 {
                    let (uu, vv) = (i as f64 / 10.0, j as f64 / 10.0);
                    let d = face_uv_to_dir(f as u8, uu, vv);
                    let (g, u2, v2) = dir_to_face_uv(d);
                    assert_eq!(g as usize, f);
                    assert!((u2 - uu).abs() < 1e-12 && (v2 - vv).abs() < 1e-12);
                }
            }
        }
    }

    #[test]
    fn seams_pair_up_and_agree() {
        let mut count = 0;
        for f in 0..6u8 {
            for e in Edge::ALL {
                let s = seam(f, e);
                let back = seam(s.face, s.edge);
                assert_eq!((back.face, back.edge, back.reversed), (f, e, s.reversed));
                count += 1;
                // Points along the seam map to the same direction from both sides.
                for k in 0..=16 {
                    let a = k as f64 / 16.0;
                    let b = if s.reversed { 1.0 - a } else { a };
                    let uv = |edge: Edge, t: f64| match edge {
                        Edge::Bottom => (t, 0.0),
                        Edge::Top => (t, 1.0),
                        Edge::Left => (0.0, t),
                        Edge::Right => (1.0, t),
                    };
                    let (ua, va) = uv(e, a);
                    let (ub, vb) = uv(s.edge, b);
                    let d = length(sub(face_uv_to_dir(f, ua, va), face_uv_to_dir(s.face, ub, vb)));
                    assert!(d < 1e-15, "seam {f}/{e:?} at {a}: {d}");
                }
            }
        }
        assert_eq!(count, 24);
    }

    #[test]
    fn steps_are_reversible() {
        for level in [0u8, 1, 3] {
            let n = 1u32 << level;
            for f in 0..6u8 {
                for ix in 0..n {
                    for iy in 0..n {
                        for e in Edge::ALL {
                            let (g, x, y) = step(f, level, ix, iy, e);
                            // Some edge of the neighbour leads back.
                            assert!(Edge::ALL.iter().any(|&b| step(g, level, x, y, b) == (f, ix, iy)));
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn corners_have_three_reps() {
        let n = 1u32 << MAX_LEVEL;
        assert_eq!(point_reps(0, 0, 0).len(), 3);
        assert_eq!(point_reps(0, n, n).len(), 3);
        assert_eq!(point_reps(0, 5, 0).len(), 2);
        assert_eq!(point_reps(0, 5, 7).len(), 1);
        for (f, x, y) in point_reps(2, n, 77) {
            let p = face_uv_to_dir(f, x as f64 / n as f64, y as f64 / n as f64);
            let q = face_uv_to_dir(2, 1.0, 77.0 / n as f64);
            assert!(length(sub(p, q)) < 1e-14);
        }
    }
}
