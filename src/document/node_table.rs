// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! A table from nodes to dense indices, which a pass keeps by node where the nodes it keeps
//! something for are far apart in the arena, so that it takes room and time linear in them.

use super::NodeIndex;
use alloc::vec::Vec;
use core::convert::TryFrom;

/// A table from nodes to their indices, the order they were first given in: a radix trie over
/// each node's index in the arena, a byte of it a level, so that a search takes a step for each
/// byte of the greatest index given, two below 65,536 and eight at most, whatever the indices
/// are, as nothing but their bytes decides where they go: no input can make one search longer.
/// The trie is blocks of `FAN` entries in one vector, the root first, which covers the indices
/// below `FAN` to the power of its levels, and gains a level above it when a greater index is
/// given. An entry of a leaf, the last level, is the index of its node plus one, 0 for none; one
/// of a level above is the number of the block below it, 0 for none, as no block is below the
/// root.
///
/// Its room is a kibibyte a block, and two bounds hold, whichever is less:
/// - **By the nodes given:** the root, and for each node at most one block at each level below the
///   root, which a node adds only where it is the first given of those whose indices share every
///   byte above that level. So `n` nodes take at most `1 + n * (levels - 1)` blocks, `levels` being
///   4 or fewer for an arena below 2³² slots: about 4 bytes a node for those of a subtree that are
///   close in the arena, about a kibibyte a node for nodes 256 or more slots apart, and at most 3
///   kibibytes a node, which the next bound allows only to nodes spread over an arena far longer
///   than they are many.
/// - **By the arena:** a block below the root stands for one run of indices sharing their bytes
///   above its level, 256 of them for a leaf, 65,536 for a block above one, and so on, so for
///   indices below `a` there are at most `a / 256` leaves, rounded up, and fewer above: at most
///   `levels + a / 255` blocks, which is `levels` kibibytes and about 4 bytes a slot of the arena,
///   whose slots take 128 bytes each. So no input, however it places its nodes, makes the table
///   hold in blocks more than about 3% of the room of the arena it indexes, plus `levels`
///   kibibytes, and its vector, which grows by doubling, at most twice that.
///
/// It keeps its first `FEW` nodes, while each index is below 2³², in a list of their indices in its
/// vector, 32 bytes, searched in turn, as a write of a block that an edit changed rarely numbers
/// more, and a session that detaches a few nodes needs no more, and builds the trie from them when
/// given one more, or an index of 2³² or more, so that a small write allocates once and zeroes no
/// block. `levels` is 0 while it is a list. It allocates when it is first given a node.
///
/// The writer's `Local` keeps by it the nodes it indexes in walk order, and a session's bindings
/// the tree of each node of a tree detached in the session.
#[derive(Clone, Debug, Default)]
pub(crate) struct NodeTable {
    blocks: Vec<u32>,
    levels: u32,
    len: usize,
}

/// The bits of an index that each level of a `NodeTable` reads, and the entries of a block.
const BITS: u32 = 8;
const FAN: usize = 1 << BITS;
/// The most nodes a `NodeTable` keeps in a list, searched in turn, before its trie.
const FEW: usize = 8;

impl NodeTable {
    // The entry for `index` of block `block` at `level`, counted up from the leaves, which are 0.
    fn entry(block: usize, index: usize, level: u32) -> usize {
        block * FAN + (index >> (BITS * level) & (FAN - 1))
    }

    // Whether the root covers `index`, every byte of it above its levels being 0.
    fn covers(&self, index: usize) -> bool {
        index
            .checked_shr(BITS * self.levels)
            .is_none_or(|above| above == 0)
    }

    /// The index of `id`, if it has one.
    #[inline]
    pub(crate) fn get(&self, id: NodeIndex) -> Option<usize> {
        let index = id.index();
        if self.levels == 0 {
            return self.blocks.iter().position(|&at| at as usize == index);
        }
        if !self.covers(index) {
            return None;
        }
        let mut block = 0;
        for level in (1..self.levels).rev() {
            match self.blocks[Self::entry(block, index, level)] {
                0 => return None,
                below => block = below as usize,
            }
        }
        let value = self.blocks[Self::entry(block, index, 0)];
        value.checked_sub(1).map(|value| value as usize)
    }

    /// How many nodes it holds.
    pub(crate) fn len(&self) -> usize {
        self.len
    }

    /// The index of `id`, given the next where it has none.
    pub(crate) fn insert(&mut self, id: NodeIndex) -> usize {
        let index = id.index();
        if self.levels == 0 {
            // A list of the first few, in the trie's vector, searched in turn.
            if let Some(at) = self.blocks.iter().position(|&at| at as usize == index) {
                return at;
            }
            match u32::try_from(index) {
                Ok(small) if self.blocks.len() < FEW => {
                    if self.blocks.capacity() == 0 {
                        self.blocks.reserve_exact(FEW);
                    }
                    self.blocks.push(small);
                    self.len += 1;
                    return self.len - 1;
                }
                _ => self.spill(index),
            }
        }
        self.insert_trie(index)
    }

    // Move the list into a trie sized for it and `index`, keeping each node's number.
    #[cold]
    #[inline(never)]
    fn spill(&mut self, index: usize) {
        let few = core::mem::take(&mut self.blocks);
        self.len = 0;
        let greatest = few.iter().fold(index, |max, &at| max.max(at as usize));
        // As many levels as the greatest index needs, so that none is added above an empty
        // root.
        self.levels = 1;
        while !self.covers(greatest) {
            self.levels += 1;
        }
        self.blocks = alloc::vec![0; FAN];
        for &at in &few {
            self.insert_trie(at as usize);
        }
    }

    #[inline]
    fn insert_trie(&mut self, index: usize) -> usize {
        while !self.covers(index) {
            // A level above the root: what the root holds moves to a new block at the end,
            // which the root's first entry then points to; the root stays the first block.
            let below = self.add_block();
            let (root, rest) = self.blocks.split_at_mut(FAN);
            let start = (below as usize - 1) * FAN;
            rest[start..start + FAN].copy_from_slice(root);
            root.fill(0);
            root[0] = below;
            self.levels += 1;
        }
        // SECURITY: The input and a session's edits choose the arena indices of the nodes a write
        // numbers, so nothing but an index's bytes decides where it goes: each takes one step a
        // level, whatever the indices are.
        let mut block = 0;
        for level in (1..self.levels).rev() {
            let at = Self::entry(block, index, level);
            if self.blocks[at] == 0 {
                self.blocks[at] = self.add_block();
            }
            block = self.blocks[at] as usize;
        }
        let at = Self::entry(block, index, 0);
        if self.blocks[at] == 0 {
            self.len += 1;
            self.blocks[at] =
                u32::try_from(self.len).expect("a write keeps at most u32::MAX nodes");
        }
        self.blocks[at] as usize - 1
    }

    // Add an empty block at the end, giving its number.
    fn add_block(&mut self) -> u32 {
        let block = u32::try_from(self.blocks.len() / FAN)
            .expect("a write keeps fewer than u32::MAX blocks");
        self.blocks.resize(self.blocks.len() + FAN, 0);
        block
    }
}

#[cfg(test)]
mod tests {
    use super::{NodeIndex, NodeTable, BITS, FAN, FEW};
    use alloc::vec::Vec;

    /// The table gives each node it is given the next index, and the same one when it is given
    /// it again, through searches that pass full slots and growths that move every node.
    #[test]
    fn a_table_numbers_its_nodes_in_order() {
        let mut table = NodeTable::default();
        let ids: alloc::vec::Vec<NodeIndex> =
            (0..1000).map(|at| NodeIndex::new(at * 4096)).collect();
        for (at, &id) in ids.iter().enumerate() {
            assert_eq!(table.get(id), None);
            assert_eq!(table.insert(id), at);
        }
        for (at, &id) in ids.iter().enumerate() {
            assert_eq!(table.get(id), Some(at));
            assert_eq!(table.insert(id), at);
        }
        assert_eq!(table.len, ids.len());
    }

    /// A table keeps its first few nodes in a list, 32 bytes allocated once, and builds its
    /// trie from them, keeping their numbers, when given one more or an index of 2³² or more.
    #[test]
    fn a_table_lists_its_first_few_nodes() {
        let spill = |last: usize| {
            let mut table = NodeTable::default();
            let indices: Vec<usize> = (0..FEW).map(|at| 1_000 + 700 * at).collect();
            for (at, &index) in indices.iter().enumerate() {
                assert_eq!(table.insert(NodeIndex::new(index)), at);
                assert_eq!(table.insert(NodeIndex::new(index)), at);
            }
            assert_eq!(table.levels, 0);
            assert_eq!(table.blocks.capacity(), FEW);
            assert_eq!(table.get(NodeIndex::new(1_001)), None);
            assert_eq!(table.get(NodeIndex::new(indices[3])), Some(3));
            assert_eq!(table.insert(NodeIndex::new(last)), FEW);
            assert_ne!(table.levels, 0);
            for (at, &index) in indices.iter().chain([last].iter()).enumerate() {
                assert_eq!(table.get(NodeIndex::new(index)), Some(at));
            }
            assert_eq!(table.get(NodeIndex::new(1_001)), None);
        };
        spill(5);
        spill(usize::MAX - 1);
        // Where there are indices of 2³² or more, the list cuts none of them to 32 bits, and one
        // ends the list before it is full.
        #[cfg(target_pointer_width = "64")]
        {
            let mut table = NodeTable::default();
            assert_eq!(table.insert(NodeIndex::new(7)), 0);
            assert_eq!(table.get(NodeIndex::new(7 + (1 << 32))), None);
            assert_eq!(table.insert(NodeIndex::new(usize::MAX - 1)), 1);
            assert_ne!(table.levels, 0);
            assert_eq!(table.get(NodeIndex::new(7)), Some(0));
        }
    }

    /// The trie gains a level each time a greater index needs one, up to one a byte of `usize` for
    /// the greatest index, keeping the numbers of the nodes given before, and holds no more room
    /// than its comment states: no more blocks than both its bounds, by the nodes and by the arena,
    /// the latter met by nodes a leaf apart, and exactly one block for each run of indices a level
    /// stands for, so none is wasted, and about 4 bytes a node for a run of close ones.
    #[test]
    fn a_table_grows_its_levels_within_its_room() {
        let mut table = NodeTable::default();
        let indices = [
            5,
            0,
            255,
            256,
            65_535,
            65_536,
            1 << 24,
            usize::MAX >> 20,
            usize::MAX - 1,
            300,
        ];
        for (at, &index) in indices.iter().enumerate() {
            assert_eq!(table.get(NodeIndex::new(index)), None);
            assert_eq!(table.insert(NodeIndex::new(index)), at);
        }
        for (at, &index) in indices.iter().enumerate() {
            assert_eq!(table.get(NodeIndex::new(index)), Some(at));
            assert_eq!(table.insert(NodeIndex::new(index)), at);
        }
        for index in [1, 257, 65_537, usize::MAX - 2] {
            assert_eq!(table.get(NodeIndex::new(index)), None);
        }
        assert_eq!(table.levels as usize, core::mem::size_of::<usize>());
        assert_within_room(&table, &indices);
        // A run of close nodes, and nodes as far apart as a leaf's span, each the first of its
        // leaf, so that the arena's bound is met.
        let run: Vec<usize> = (70_000..74_096).collect();
        let spread: Vec<usize> = (0..1024).map(|at| 255 + at * FAN).collect();
        for indices in [run, spread] {
            let mut table = NodeTable::default();
            for &index in &indices {
                table.insert(NodeIndex::new(index));
            }
            assert_eq!(table.len, indices.len());
            assert_within_room(&table, &indices);
            if indices[1] == indices[0] + 1 {
                assert!(table.blocks.len() / FAN <= indices.len() / FAN + 4);
            }
        }
    }

    /// Whether `table`, given `indices`, holds no more blocks than either of the bounds that its
    /// comment states: by the nodes given and by the arena below the greatest of them.
    fn assert_within_room(table: &NodeTable, indices: &[usize]) {
        let blocks = table.blocks.len() / FAN;
        let levels = table.levels as usize;
        assert!(blocks <= 1 + indices.len() * (levels - 1));
        let below = indices.iter().max().unwrap().saturating_add(1);
        let by_arena: usize = (1..table.levels)
            .map(|level| {
                let span = FAN.checked_pow(level).unwrap_or(usize::MAX);
                below.div_ceil(span)
            })
            .sum();
        assert!(blocks <= 1 + by_arena);
        assert!(blocks <= levels + below / (FAN - 1));
        // Exactly the root and a block for each run of indices that a level below it stands
        // for, and no more levels than the greatest index needs.
        let mut runs = alloc::collections::BTreeSet::new();
        for &index in indices {
            for level in 1..table.levels {
                runs.insert((level, index >> (BITS * level)));
            }
        }
        assert_eq!(blocks, 1 + runs.len());
        let greatest = *indices.iter().max().unwrap();
        assert!(levels == 1 || greatest >> (BITS as usize * (levels - 1)) != 0);
    }
}
