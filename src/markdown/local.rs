// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! The dense index of each node that a write keeps something for (`design/linear-time.md`).

use crate::{Document, NodeId};
use alloc::vec::Vec;
use core::cell::RefCell;
use core::convert::TryFrom;

/// The dense index of each node that a write keeps something for, by which the write keeps it,
/// so that what it keeps is sized by what it writes. A write of the whole document indexes each
/// node by its place in the arena where at most half of the arena's slots are freed, and so does
/// the judge of a document's list spacing where the arena is at most twice its tree
/// (`Spacing::new`). A write of a subtree, or of a document whose arena is more than half freed,
/// indexes each node by its offset from the first of them where they are close in the arena, as
/// a parsed or built one's are; one whose nodes are far apart, as when an edit moved an early
/// node into a late block, or sessions made them late in a long arena, numbers them in walk
/// order in a table whose room their number and the arena both bound (`Table`). Any other node that
/// the write keeps something for, such as an item's list, is numbered in the table after them. So a
/// write takes room and time linear in its subtree, wherever its nodes are in the arena.
pub(super) struct Local {
    // The first node indexed by its offset, and how many are.
    base: usize,
    span: usize,
    // The others, indexed after them.
    table: RefCell<Table>,
}

impl Local {
    /// Each node by its place in the arena.
    pub(super) fn arena() -> Self {
        Self {
            base: 0,
            span: usize::MAX,
            table: RefCell::default(),
        }
    }

    /// The nodes under `root`, by their offset where they are close in the arena, at most twice
    /// as far apart as there are of them, and otherwise in walk order. `each` sees each of them,
    /// in the walk that sizes the index, so that the write learns what it needs of them there.
    pub(super) fn subtree<S: AsRef<str>>(
        document: &Document<S>,
        root: NodeId,
        mut each: impl FnMut(NodeId),
    ) -> Self {
        let (mut low, mut high, mut count) = (usize::MAX, 0, 0);
        for id in document.descendants(root) {
            each(id);
            (low, high, count) = (low.min(id.index()), high.max(id.index()), count + 1);
        }
        let span = high + 1 - low;
        if span <= 2 * count {
            return Self {
                base: low,
                span,
                table: RefCell::default(),
            };
        }
        let mut table = Table::default();
        for id in document.descendants(root) {
            table.insert(id);
        }
        Self {
            base: 0,
            span: 0,
            table: RefCell::new(table),
        }
    }

    /// Whether each node is indexed by its place in the arena.
    pub(super) fn is_arena(&self) -> bool {
        self.span == usize::MAX
    }

    /// The index of `id`, or `None` where it has none, so the write keeps nothing for it.
    #[inline]
    pub(super) fn get(&self, id: NodeId) -> Option<usize> {
        let at = id.index().wrapping_sub(self.base);
        if at < self.span {
            return Some(at);
        }
        self.get_listed(id)
    }

    /// The index of `id`, given one where it has none.
    #[inline]
    pub(super) fn index(&self, id: NodeId) -> usize {
        let at = id.index().wrapping_sub(self.base);
        if at < self.span {
            return at;
        }
        self.index_listed(id)
    }

    // The index of `id`, outside the nodes indexed by their offset, kept apart so that the
    // offset inlines where the writer asks.
    #[cold]
    #[inline(never)]
    fn get_listed(&self, id: NodeId) -> Option<usize> {
        self.table.borrow().get(id).map(|at| self.span + at)
    }

    #[cold]
    #[inline(never)]
    fn index_listed(&self, id: NodeId) -> usize {
        self.span + self.table.borrow_mut().insert(id)
    }
}

impl Local {
    /// Set what `values` keeps for each of `ids` to the item of `items` beside it, growing
    /// `values` once, to a bound found without looking any of them up, and looking each up once:
    /// in the arena, past the greatest index of them, and otherwise past every index there is
    /// once they all have one.
    pub(super) fn set_each<T: Clone + Default>(
        &self,
        values: &mut Vec<T>,
        ids: &[NodeId],
        items: impl IntoIterator<Item = T>,
    ) {
        let end = if self.is_arena() {
            ids.iter().map(|&id| id.index() + 1).max().unwrap_or(0)
        } else {
            self.span + self.table.borrow().len + ids.len()
        };
        if values.len() < end {
            values.resize(end, T::default());
        }
        for (&id, item) in ids.iter().zip(items) {
            values[self.index(id)] = item;
        }
    }
}

/// The slot for `index` of what a write keeps by node, which grows to hold it.
pub(super) fn slot<T: Clone + Default>(values: &mut Vec<T>, index: usize) -> &mut T {
    if values.len() <= index {
        values.resize(index + 1, T::default());
    }
    &mut values[index]
}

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
/// more, and builds the trie from them when given one more, or an index of 2³² or more, so that a
/// small write allocates once and zeroes no block. `levels` is 0 while it is a list. It allocates
/// when it is first given a node.
#[derive(Default)]
struct Table {
    blocks: Vec<u32>,
    levels: u32,
    len: usize,
}

/// The bits of an index that each level of a `Table` reads, and the entries of a block.
const BITS: u32 = 8;
const FAN: usize = 1 << BITS;
/// The most nodes a `Table` keeps in a list, searched in turn, before its trie.
const FEW: usize = 8;

impl Table {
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

    fn get(&self, id: NodeId) -> Option<usize> {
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

    fn insert(&mut self, id: NodeId) -> usize {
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
        // SECURITY: A stored document or a session's edits choose the arena indices of the nodes
        // a write numbers, so nothing but an index's bytes decides where it goes: each takes one
        // step a level, whatever the indices are.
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
    use super::{Local, Table, BITS, FAN, FEW};
    use crate::markdown::Options;
    use crate::stream::{EventKind, Tag, Text};
    use crate::{Document, NodeId, ParseOptions};
    use alloc::string::String;
    use alloc::vec::Vec;

    fn add(document: &mut Document<String>, parent: NodeId, kind: EventKind<'static>) -> NodeId {
        document.append_child(parent, kind).unwrap()
    }

    // A paragraph of `a *b* c` at the end of `parent`.
    fn attention(document: &mut Document<String>, parent: NodeId) -> NodeId {
        let paragraph = add(document, parent, EventKind::Start(Tag::Paragraph));
        add(document, paragraph, EventKind::Text(Text::Literal("a ")));
        let emphasis = add(document, paragraph, EventKind::Start(Tag::Emphasis));
        add(document, emphasis, EventKind::Text(Text::Literal("b")));
        add(document, paragraph, EventKind::Text(Text::Literal(" c")));
        paragraph
    }

    fn html(value: &'static str) -> EventKind<'static> {
        EventKind::Html {
            value: Text::Literal(value),
            block: true,
        }
    }

    // What a shape adds to a document, returning the block to write.
    type Shape = fn(&mut Document<String>) -> NodeId;

    // `paragraphs` paragraphs, and what `shape` adds after them, the block to write.
    fn late(paragraphs: usize, shape: Shape) -> (Document<String>, NodeId) {
        let source = "x *y*\n\n".repeat(paragraphs);
        let mut document = Document::parse(source, &ParseOptions::default()).unwrap();
        let block = shape(&mut document);
        (document, block)
    }

    // The last paragraph, as parsed.
    fn parsed(document: &mut Document<String>) -> NodeId {
        let source = String::from(document.source()) + "a *b* c\n";
        *document = Document::parse(source, &ParseOptions::default()).unwrap();
        let paragraphs = document
            .children(document.root())
            .filter(|&id| matches!(document.linked(id).kind, EventKind::Start(Tag::Paragraph)));
        paragraphs.last().unwrap()
    }

    fn paragraph(document: &mut Document<String>) -> NodeId {
        attention(document, document.root())
    }

    fn loose_list(document: &mut Document<String>) -> NodeId {
        let list = EventKind::Start(Tag::List {
            start: None,
            tight: false,
        });
        let list = add(document, document.root(), list);
        for _ in 0..2 {
            let item = EventKind::Start(Tag::Item {
                checked: None,
                spread: true,
            });
            let item = add(document, list, item);
            attention(document, item);
            attention(document, item);
        }
        list
    }

    fn quote_of_html(document: &mut Document<String>) -> NodeId {
        let quote = add(document, document.root(), EventKind::Start(Tag::BlockQuote));
        add(document, quote, html("<div>\nx"));
        attention(document, quote);
        quote
    }

    fn item_of_html(document: &mut Document<String>) -> NodeId {
        let list = EventKind::Start(Tag::List {
            start: Some(1),
            tight: true,
        });
        let list = add(document, document.root(), list);
        let item = EventKind::Start(Tag::Item {
            checked: None,
            spread: false,
        });
        let item = add(document, list, item);
        attention(document, item);
        add(document, item, html("<!-- c -->"));
        list
    }

    // An item whose list ends in an empty item before an HTML block, of which the planner asks
    // how the item joins its blocks.
    fn item_of_empty_item(document: &mut Document<String>) -> NodeId {
        let list = || {
            EventKind::Start(Tag::List {
                start: None,
                tight: true,
            })
        };
        let item = || {
            EventKind::Start(Tag::Item {
                checked: None,
                spread: false,
            })
        };
        let outer = add(document, document.root(), list());
        let holder = add(document, outer, item());
        let inner = add(document, holder, list());
        add(document, inner, item());
        add(document, holder, html("<div>"));
        outer
    }

    // The first paragraph, with attention added at the end of the arena.
    fn early_edited(document: &mut Document<String>) -> NodeId {
        let first = document.children(document.root()).next().unwrap();
        let emphasis = add(document, first, EventKind::Start(Tag::Emphasis));
        add(document, emphasis, EventKind::Text(Text::Literal("z")));
        first
    }

    // A paragraph at the end of the arena that holds a node of the first, moved.
    fn early_moved(document: &mut Document<String>) -> NodeId {
        let first = document.children(document.root()).next().unwrap();
        let early = document.children(first).last().unwrap();
        let late = attention(document, document.root());
        document.attach(late, early, None).unwrap();
        late
    }

    /// What a write keeps by node is sized by what it writes, not by the arena around it, which
    /// the time of a write that clears it shows too little to catch (`writing_a_late_block_is_
    /// linear_in_the_block` in `tests/linear_time.rs`): each block written after many paragraphs
    /// keeps as many slots as after one, but for a subtree whose nodes are far apart, which is
    /// indexed apart from them, in at most twice as many.
    #[test]
    fn writing_a_late_block_keeps_room_linear_in_the_block() {
        let shapes: [(&str, Shape); 8] = [
            ("parsed", parsed),
            ("paragraph", paragraph),
            ("loose list", loose_list),
            ("quote of HTML", quote_of_html),
            ("item of HTML", item_of_html),
            ("item of an empty item", item_of_empty_item),
            ("early edited", early_edited),
            ("early moved", early_moved),
        ];
        let options = Options::default();
        for (name, shape) in shapes {
            let kept = |paragraphs: usize| {
                let (document, block) = late(paragraphs, shape);
                let (_, state) =
                    crate::markdown::write(&document, block, &options, (false, false), None)
                        .unwrap();
                state.kept_by_node()
            };
            let (one, many) = (kept(1), kept(1 << 14));
            assert!(
                many <= 2 * one,
                "{}: {} slots after one paragraph, {} after many",
                name,
                one,
                many
            );
        }
    }

    /// The table gives each node it is given the next index, and the same one when it is given
    /// it again, through searches that pass full slots and growths that move every node.
    #[test]
    fn a_table_numbers_its_nodes_in_order() {
        let mut table = Table::default();
        let ids: alloc::vec::Vec<NodeId> = (0..1000).map(|at| NodeId::new(at * 4096)).collect();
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
            let mut table = Table::default();
            let indices: Vec<usize> = (0..FEW).map(|at| 1_000 + 700 * at).collect();
            for (at, &index) in indices.iter().enumerate() {
                assert_eq!(table.insert(NodeId::new(index)), at);
                assert_eq!(table.insert(NodeId::new(index)), at);
            }
            assert_eq!(table.levels, 0);
            assert_eq!(table.blocks.capacity(), FEW);
            assert_eq!(table.get(NodeId::new(1_001)), None);
            assert_eq!(table.get(NodeId::new(indices[3])), Some(3));
            assert_eq!(table.insert(NodeId::new(last)), FEW);
            assert_ne!(table.levels, 0);
            for (at, &index) in indices.iter().chain([last].iter()).enumerate() {
                assert_eq!(table.get(NodeId::new(index)), Some(at));
            }
            assert_eq!(table.get(NodeId::new(1_001)), None);
        };
        spill(5);
        spill(usize::MAX - 1);
        // Where there are indices of 2³² or more, the list cuts none of them to 32 bits, and one
        // ends the list before it is full.
        #[cfg(target_pointer_width = "64")]
        {
            let mut table = Table::default();
            assert_eq!(table.insert(NodeId::new(7)), 0);
            assert_eq!(table.get(NodeId::new(7 + (1 << 32))), None);
            assert_eq!(table.insert(NodeId::new(usize::MAX - 1)), 1);
            assert_ne!(table.levels, 0);
            assert_eq!(table.get(NodeId::new(7)), Some(0));
        }
    }

    /// The trie gains a level each time a greater index needs one, up to one a byte of `usize` for
    /// the greatest index, keeping the numbers of the nodes given before, and holds no more room
    /// than its comment states: no more blocks than both its bounds, by the nodes and by the arena,
    /// the latter met by nodes a leaf apart, and exactly one block for each run of indices a level
    /// stands for, so none is wasted, and about 4 bytes a node for a run of close ones.
    #[test]
    fn a_table_grows_its_levels_within_its_room() {
        let mut table = Table::default();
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
            assert_eq!(table.get(NodeId::new(index)), None);
            assert_eq!(table.insert(NodeId::new(index)), at);
        }
        for (at, &index) in indices.iter().enumerate() {
            assert_eq!(table.get(NodeId::new(index)), Some(at));
            assert_eq!(table.insert(NodeId::new(index)), at);
        }
        for index in [1, 257, 65_537, usize::MAX - 2] {
            assert_eq!(table.get(NodeId::new(index)), None);
        }
        assert_eq!(table.levels as usize, core::mem::size_of::<usize>());
        assert_within_room(&table, &indices);
        // A run of close nodes, and nodes as far apart as a leaf's span, each the first of its
        // leaf, so that the arena's bound is met.
        let run: Vec<usize> = (70_000..74_096).collect();
        let spread: Vec<usize> = (0..1024).map(|at| 255 + at * FAN).collect();
        for indices in [run, spread] {
            let mut table = Table::default();
            for &index in &indices {
                table.insert(NodeId::new(index));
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
    fn assert_within_room(table: &Table, indices: &[usize]) {
        let blocks = table.blocks.len() / FAN;
        let levels = table.levels as usize;
        assert!(blocks <= 1 + indices.len() * (levels - 1));
        let below = indices.iter().max().unwrap().saturating_add(1);
        let by_arena: usize = (1..levels)
            .map(|level| {
                let span = FAN.checked_pow(level as u32).unwrap_or(usize::MAX);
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

    /// A node outside the nodes indexed by their offset is numbered after them.
    #[test]
    fn nodes_outside_the_offsets_come_after_them() {
        let local = Local {
            base: 10,
            span: 5,
            table: core::cell::RefCell::default(),
        };
        assert_eq!(local.get(NodeId::new(12)), Some(2));
        assert_eq!(local.get(NodeId::new(3)), None);
        assert_eq!(local.index(NodeId::new(3)), 5);
        assert_eq!(local.index(NodeId::new(30)), 6);
        assert_eq!(local.get(NodeId::new(3)), Some(5));
    }
}
