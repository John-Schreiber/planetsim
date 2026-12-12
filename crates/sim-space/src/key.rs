//! Node keys: one `u64` per quadtree node, shared with the CDLOD tiles
//! (`docs/sim-space.md` §1).
//!
//! ```text
//! bits 63..61   face (0..5)
//! bits 60..5    Morton path, left-aligned to MAX_LEVEL = 28 (56 bits)
//! bits  4..0    level (0..28)
//! ```
//!
//! The path interleaves the node's integer coordinates `ix = u0 · 2^level`,
//! `iy = v0 · 2^level` (`ix` on the even bits). Left-aligned, so sorting
//! keys as plain `u64` gives a pre-order traversal: face first, then
//! Z-order, a node before its descendants, and a node's descendants in one
//! contiguous run after it.

use sim_core::geom::V3;

use crate::cube;

/// Deepest level a key can name: about 4 cm on Earth.
pub const MAX_LEVEL: u8 = 28;

const PATH_SHIFT: u32 = 5;
const LEVEL_MASK: u64 = 0x1f;
const PATH_BITS: u32 = 2 * MAX_LEVEL as u32;
const PATH_MASK: u64 = ((1u64 << PATH_BITS) - 1) << PATH_SHIFT;

/// A quadtree node: face, level and position, in one sortable `u64`.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, serde::Serialize, serde::Deserialize)]
pub struct Key(pub(crate) u64);

impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (face, level, ix, iy) = self.tile();
        write!(f, "Key(f{face} L{level} {ix},{iy})")
    }
}

/// Spread the low 28 bits of `x` to the even bits of a `u64`.
#[inline]
fn spread(x: u32) -> u64 {
    let mut v = x as u64 & 0x0fff_ffff;
    v = (v | (v << 16)) & 0x0000_ffff_0000_ffff;
    v = (v | (v << 8)) & 0x00ff_00ff_00ff_00ff;
    v = (v | (v << 4)) & 0x0f0f_0f0f_0f0f_0f0f;
    v = (v | (v << 2)) & 0x3333_3333_3333_3333;
    v = (v | (v << 1)) & 0x5555_5555_5555_5555;
    v
}

/// Inverse of [`spread`].
/// The Morton index of tile `(ix, iy)` (x in the even bits).
#[inline]
pub(crate) fn morton(ix: u32, iy: u32) -> u64 {
    spread(ix) | (spread(iy) << 1)
}

#[inline]
fn gather(v: u64) -> u32 {
    let mut v = v & 0x5555_5555_5555_5555;
    v = (v | (v >> 1)) & 0x3333_3333_3333_3333;
    v = (v | (v >> 2)) & 0x0f0f_0f0f_0f0f_0f0f;
    v = (v | (v >> 4)) & 0x00ff_00ff_00ff_00ff;
    v = (v | (v >> 8)) & 0x0000_ffff_0000_ffff;
    v = (v | (v >> 16)) & 0x0000_0000_ffff_ffff;
    v as u32
}

impl Key {
    /// The whole face `face` (level 0).
    pub fn root(face: u8) -> Key {
        Key::from_tile(face, 0, 0, 0)
    }

    /// The node `(face, level, ix, iy)`, as the tiles name it: it covers
    /// `u ∈ [ix, ix + 1) / 2^level`, likewise `v`.
    pub fn from_tile(face: u8, level: u8, ix: u32, iy: u32) -> Key {
        debug_assert!(face < 6 && level <= MAX_LEVEL);
        debug_assert!((ix as u64) < (1u64 << level) && (iy as u64) < (1u64 << level));
        let morton = spread(ix) | (spread(iy) << 1);
        let path = morton << (2 * (MAX_LEVEL - level) as u32);
        Key(((face as u64) << 61) | (path << PATH_SHIFT) | level as u64)
    }

    /// `(face, level, ix, iy)`.
    pub fn tile(self) -> (u8, u8, u32, u32) {
        let level = self.level();
        let morton = ((self.0 & PATH_MASK) >> PATH_SHIFT) >> (2 * (MAX_LEVEL - level) as u32);
        (self.face(), level, gather(morton), gather(morton >> 1))
    }

    /// `(u0, v0, size)`: the node's square in face coordinates, as the
    /// tiles' `rect`.
    pub fn uv_rect(self) -> (f64, f64, f64) {
        let (_, level, ix, iy) = self.tile();
        let size = 1.0 / (1u64 << level) as f64;
        (ix as f64 * size, iy as f64 * size, size)
    }

    pub fn face(self) -> u8 {
        (self.0 >> 61) as u8
    }

    pub fn level(self) -> u8 {
        (self.0 & LEVEL_MASK) as u8
    }

    /// The raw bits (for hashing and saves).
    pub fn bits(self) -> u64 {
        self.0
    }

    /// A key from raw bits, checked.
    pub fn from_bits(bits: u64) -> Option<Key> {
        let k = Key(bits);
        let level = k.level();
        let low = if level == MAX_LEVEL { 0 } else { ((1u64 << (2 * (MAX_LEVEL - level) as u32)) - 1) << PATH_SHIFT };
        (k.face() < 6 && level <= MAX_LEVEL && bits & low == 0).then_some(k)
    }

    /// The node one level up, or `None` at a face root.
    pub fn parent(self) -> Option<Key> {
        let (face, level, ix, iy) = self.tile();
        (level > 0).then(|| Key::from_tile(face, level - 1, ix >> 1, iy >> 1))
    }

    /// Child `q` (0..4): `q = (ix & 1) | (iy & 1) << 1` at the child's level.
    /// Children in quadrant order are in sorted order.
    pub fn child(self, q: u8) -> Key {
        let (face, level, ix, iy) = self.tile();
        debug_assert!(level < MAX_LEVEL && q < 4);
        Key::from_tile(face, level + 1, (ix << 1) | (q as u32 & 1), (iy << 1) | (q as u32 >> 1))
    }

    /// This node's quadrant in its parent (0 for a root).
    pub fn quadrant(self) -> u8 {
        let (_, _, ix, iy) = self.tile();
        ((ix & 1) | ((iy & 1) << 1)) as u8
    }

    /// Whether `other` is this node or one of its descendants.
    pub fn contains(self, other: Key) -> bool {
        let level = self.level();
        if other.level() < level || other.face() != self.face() {
            return false;
        }
        let shift = PATH_SHIFT + 2 * (MAX_LEVEL - level) as u32;
        let top = !0u64 << shift;
        (self.0 & top) == (other.0 & top)
    }

    /// The ancestor of this node at `level` (itself at its own level).
    pub fn ancestor(self, level: u8) -> Key {
        let (face, l, ix, iy) = self.tile();
        debug_assert!(level <= l);
        let d = (l - level) as u32;
        Key::from_tile(face, level, ix >> d, iy >> d)
    }

    /// One past the last key of this node's subtree in sorted order: every
    /// descendant `d` has `self <= d < self.end()`.
    pub fn end(self) -> u64 {
        let shift = PATH_SHIFT + 2 * (MAX_LEVEL - self.level()) as u32;
        (self.0 | ((1u64 << shift) - 1)) + 1
    }

    /// The node at `level` that contains the direction `dir` (unit sphere,
    /// sim axes). Exact and integer once `(u, v)` is computed.
    pub fn at(dir: V3, level: u8) -> Key {
        let (face, u, v) = cube::dir_to_face_uv(dir);
        let n = 1u64 << MAX_LEVEL;
        let ix = ((u * n as f64) as u64).min(n - 1) as u32;
        let iy = ((v * n as f64) as u64).min(n - 1) as u32;
        Key::from_tile(face, MAX_LEVEL, ix, iy).ancestor(level)
    }

    /// The node's rectangle in level-28 integer face coordinates,
    /// `[x0, x1] × [y0, y1]` (closed, so edges and corners are included).
    pub fn int_rect(self) -> (u8, u32, u32, u32, u32) {
        let (face, level, ix, iy) = self.tile();
        let s = 1u32 << (MAX_LEVEL - level);
        (face, ix * s, ix * s + s, iy * s, iy * s + s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tile_round_trip_and_bits() {
        for &(f, l, ix, iy) in &[(0u8, 0u8, 0u32, 0u32), (5, 28, (1 << 28) - 1, 12345), (3, 12, 4095, 17), (2, 7, 100, 3)] {
            let k = Key::from_tile(f, l, ix, iy);
            assert_eq!(k.tile(), (f, l, ix, iy));
            assert_eq!(Key::from_bits(k.bits()), Some(k));
            let (u0, v0, s) = k.uv_rect();
            assert_eq!((u0, v0, s), (ix as f64 * s, iy as f64 * s, 1.0 / (1u64 << l) as f64));
        }
        assert_eq!(Key::from_bits(Key::root(0).bits() | 1 << 5), None);
    }

    #[test]
    fn parent_child_contains_and_order() {
        let k = Key::from_tile(1, 5, 9, 22);
        for q in 0..4 {
            let c = k.child(q);
            assert_eq!(c.parent(), Some(k));
            assert_eq!(c.quadrant(), q);
            assert!(k.contains(c) && !c.contains(k));
            assert!(k < c && c.bits() < k.end());
        }
        assert!(k.child(0) < k.child(1) && k.child(1) < k.child(2) && k.child(2) < k.child(3));
        assert!(k.contains(k));
        assert_eq!(k.child(3).child(2).ancestor(5), k);
        // Pre-order: a sibling's subtree follows the whole of this one.
        let sib = Key::from_tile(1, 5, 10, 22);
        assert!(k.child(3).child(3) < sib || sib < k);
        assert!(!k.contains(sib));
        // Faces sort first.
        assert!(Key::from_tile(0, 28, (1 << 28) - 1, (1 << 28) - 1) < Key::root(1));
        assert!(Key::root(5).end() > Key::from_tile(5, 28, (1 << 28) - 1, (1 << 28) - 1).bits());
    }

    #[test]
    fn at_finds_the_containing_node() {
        let mut rng = sim_core::rng::Rng::new(7);
        for _ in 0..2000 {
            let d = rng.unit_vector();
            let k = Key::at(d, 12);
            let (f, u, v) = cube::dir_to_face_uv(d);
            let (u0, v0, s) = k.uv_rect();
            assert_eq!(k.face(), f);
            assert!(u >= u0 && u <= u0 + s && v >= v0 && v <= v0 + s);
        }
    }
}
