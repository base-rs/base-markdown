// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! The dense index of each node that a write keeps something for (`design/linear-time.md`).

use crate::{Document, NodeId};
use alloc::vec::Vec;
use core::cell::RefCell;

/// The dense index of each node that a write keeps something for, by which the write keeps it,
/// so that what it keeps is sized by what it writes. A write of the whole document indexes each
/// node by its place in the arena where at most half of the arena's slots are freed, and so does
/// the judge of a document's list spacing where the arena is at most twice its tree
/// (`Spacing::new`). A write of a subtree, or of a document whose arena is more than half freed,
/// indexes each node by its offset from the first of them where they are close in the arena, as
/// a parsed or built one's are; one whose nodes are far apart, as when an edit moved an early
/// node into a late block, or sessions made them late in a long arena, numbers them in walk
/// order in a table of their size. Any other node that the write keeps something for, such as an
/// item's list, is numbered in the table after them. So a write takes room and time linear in
/// its subtree, wherever its nodes are in the arena.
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

/// A table from nodes to their indices, by open addressing: each slot holds a node's index plus
/// one, or 0 where it is empty, and its dense index. At most half the slots are full, so a
/// search meets an empty one after a few. It allocates when it is first given a node.
#[derive(Default)]
struct Table {
    slots: Vec<(usize, usize)>,
    len: usize,
}

impl Table {
    // The slot that `id`'s search starts at: its index, mixed so that the nodes of a subtree,
    // whose indices are close, spread over the slots, which are a power of two.
    fn start(&self, key: usize) -> usize {
        let mixed = (key as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        (mixed >> 32) as usize & (self.slots.len() - 1)
    }

    // Where `key` is, or the empty slot where it would go.
    fn find(&self, key: usize) -> usize {
        let mask = self.slots.len() - 1;
        let mut at = self.start(key);
        while self.slots[at].0 != key && self.slots[at].0 != 0 {
            at = (at + 1) & mask;
        }
        at
    }

    fn get(&self, id: NodeId) -> Option<usize> {
        if self.slots.is_empty() {
            return None;
        }
        let (key, value) = self.slots[self.find(id.index() + 1)];
        (key != 0).then_some(value)
    }

    fn insert(&mut self, id: NodeId) -> usize {
        if self.slots.is_empty() {
            self.slots = alloc::vec![(0, 0); 16];
        }
        let key = id.index() + 1;
        let at = self.find(key);
        if self.slots[at].0 == key {
            return self.slots[at].1;
        }
        let value = self.len;
        self.slots[at] = (key, value);
        self.len += 1;
        if self.len * 2 > self.slots.len() {
            let grown = alloc::vec![(0, 0); self.slots.len() * 2];
            let old = core::mem::replace(&mut self.slots, grown);
            for (key, value) in old.into_iter().filter(|&(key, _)| key != 0) {
                let at = self.find(key);
                self.slots[at] = (key, value);
            }
        }
        value
    }
}

#[cfg(test)]
mod tests {
    use super::{Local, Table};
    use crate::markdown::Options;
    use crate::stream::{EventKind, Tag, Text};
    use crate::{Document, NodeId, ParseOptions};
    use alloc::string::String;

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
