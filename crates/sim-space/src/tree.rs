//! The linear quadtree: leaves as sorted keys, no pointers
//! (`docs/sim-space.md` §2).
//!
//! A leaf is addressed by its index into the sorted key list. Every
//! per-leaf array is parallel to it, so a traversal in index order is a
//! deterministic Morton-order traversal.

use std::ops::Range;

use crate::key::Key;

/// What the tree holds at a node.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Cover {
    /// The node is this leaf or lies inside it.
    Leaf(usize),
    /// The node is refined: these leaves are inside it.
    Inside(Range<usize>),
    /// The tree doesn't reach the node (only for an incomplete tree).
    Missing,
}

/// Sorted leaf keys covering all six faces.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Tree {
    pub(crate) leaves: Vec<Key>,
}

impl Tree {
    /// A complete tree at one level: `6 · 4^level` leaves.
    pub fn uniform(level: u8) -> Tree {
        let n = 1u32 << level;
        let mut leaves = Vec::with_capacity(6 * (n as usize).pow(2));
        for face in 0..6 {
            for iy in 0..n {
                for ix in 0..n {
                    leaves.push(Key::from_tile(face, level, ix, iy));
                }
            }
        }
        leaves.sort_unstable();
        Tree { leaves }
    }

    /// A tree from leaf keys (sorted here). `None` if they don't tile the
    /// sphere exactly once.
    pub fn from_leaves(mut leaves: Vec<Key>) -> Option<Tree> {
        leaves.sort_unstable();
        let t = Tree { leaves };
        t.is_complete().then_some(t)
    }

    pub fn len(&self) -> usize {
        self.leaves.len()
    }

    pub fn is_empty(&self) -> bool {
        self.leaves.is_empty()
    }

    pub fn keys(&self) -> &[Key] {
        &self.leaves
    }

    /// The leaf that contains `k`, or the run of leaves inside it.
    pub fn cover(&self, k: Key) -> Cover {
        let i = self.leaves.partition_point(|l| *l <= k);
        if i > 0 && self.leaves[i - 1].contains(k) {
            return Cover::Leaf(i - 1);
        }
        let end = k.end();
        let j = i + self.leaves[i..].partition_point(|l| l.bits() < end);
        if j > i { Cover::Inside(i..j) } else { Cover::Missing }
    }

    /// Whether the leaves tile all six faces exactly once (no overlap, no gap).
    pub fn is_complete(&self) -> bool {
        // Walk in pre-order: each leaf must start where the previous one's
        // subtree ended, measured in level-28 cells.
        let mut next: u128 = 0;
        for w in self.leaves.windows(2) {
            if w[0] >= w[1] {
                return false;
            }
        }
        for &k in &self.leaves {
            let (face, level, _, _) = k.tile();
            let start = face as u128 * (1u128 << 56) + (((k.bits() >> 5) & ((1u64 << 56) - 1)) as u128);
            if start != next {
                return false;
            }
            next = start + (1u128 << (2 * (crate::key::MAX_LEVEL - level) as u32));
        }
        next == 6u128 << 56
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uniform_is_complete_and_covers() {
        let t = Tree::uniform(3);
        assert_eq!(t.len(), 6 * 64);
        assert!(t.is_complete());
        let k = Key::from_tile(4, 5, 17, 3);
        match t.cover(k) {
            Cover::Leaf(i) => assert!(t.keys()[i].contains(k)),
            c => panic!("{c:?}"),
        }
        match t.cover(Key::from_tile(4, 1, 1, 0)) {
            Cover::Inside(r) => assert_eq!(r.len(), 16),
            c => panic!("{c:?}"),
        }
        let mut gap = t.leaves.clone();
        gap.remove(10);
        assert!(Tree::from_leaves(gap).is_none());
    }
}
