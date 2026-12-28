// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! The dense index of each node that a write keeps something for (`design/linear-time.md`).

use crate::document::NodeTable;
use crate::{Document, NodeIndex};
use alloc::vec::Vec;
use core::cell::RefCell;

/// The dense index of each node that a write keeps something for, by which the write keeps it,
/// so that what it keeps is sized by what it writes. A write of the whole document indexes each
/// node by its place in the arena where at most half of the arena's slots are freed, and so does
/// the judge of a document's list spacing where the arena is at most twice its tree
/// (`Spacing::new`). A write of a subtree, or of a document whose arena is more than half freed,
/// indexes each node by its offset from the first of them where they are close in the arena, as a
/// parsed or built one's are; one whose nodes are far apart, as when an edit moved an early node
/// into a late block, or sessions made them late in a long arena, numbers them in walk order in a
/// table whose room their number and the arena both bound (`NodeTable`). Any other node that the
/// write keeps something for, such as an item's list, is numbered in the table after them. So a
/// write takes room and time linear in its subtree, wherever its nodes are in the arena.
pub(super) struct Local {
    // The first node indexed by its offset, and how many are.
    base: usize,
    span: usize,
    // The others, indexed after them.
    table: RefCell<NodeTable>,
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
        root: NodeIndex,
        mut each: impl FnMut(NodeIndex),
    ) -> Self {
        let (mut low, mut high, mut count) = (usize::MAX, 0, 0);
        for id in document.nodes().descendants(root) {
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
        let mut table = NodeTable::default();
        for id in document.nodes().descendants(root) {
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
    pub(super) fn get(&self, id: NodeIndex) -> Option<usize> {
        let at = id.index().wrapping_sub(self.base);
        if at < self.span {
            return Some(at);
        }
        self.get_listed(id)
    }

    /// The index of `id`, given one where it has none.
    #[inline]
    pub(super) fn index(&self, id: NodeIndex) -> usize {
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
    fn get_listed(&self, id: NodeIndex) -> Option<usize> {
        self.table.borrow().get(id).map(|at| self.span + at)
    }

    #[cold]
    #[inline(never)]
    fn index_listed(&self, id: NodeIndex) -> usize {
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
        ids: &[NodeIndex],
        items: impl IntoIterator<Item = T>,
    ) {
        let end = if self.is_arena() {
            ids.iter().map(|&id| id.index() + 1).max().unwrap_or(0)
        } else {
            self.span + self.table.borrow().len() + ids.len()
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

#[cfg(test)]
mod tests {
    use super::Local;
    use crate::markdown::Options;
    use crate::stream::{EventKind, Tag, Text};
    use crate::{Document, NodeIndex, ParseOptions};
    use alloc::string::String;

    fn add(
        document: &mut Document<String>,
        parent: NodeIndex,
        kind: EventKind<'static>,
    ) -> NodeIndex {
        document.append_child(parent, kind).unwrap()
    }

    // A paragraph of `a *b* c` at the end of `parent`.
    fn attention(document: &mut Document<String>, parent: NodeIndex) -> NodeIndex {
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
    type Shape = fn(&mut Document<String>) -> NodeIndex;

    // `paragraphs` paragraphs, and what `shape` adds after them, the block to write.
    fn late(paragraphs: usize, shape: Shape) -> (Document<String>, NodeIndex) {
        let source = "x *y*\n\n".repeat(paragraphs);
        let mut document = Document::parse(source, &ParseOptions::default()).unwrap();
        let block = shape(&mut document);
        (document, block)
    }

    // The last paragraph, as parsed.
    fn parsed(document: &mut Document<String>) -> NodeIndex {
        let source = String::from(document.source()) + "a *b* c\n";
        *document = Document::parse(source, &ParseOptions::default()).unwrap();
        let paragraphs = document
            .nodes()
            .children(NodeIndex::ROOT)
            .filter(|&id| matches!(document.linked(id).kind, EventKind::Start(Tag::Paragraph)));
        paragraphs.last().unwrap()
    }

    fn paragraph(document: &mut Document<String>) -> NodeIndex {
        attention(document, NodeIndex::ROOT)
    }

    fn loose_list(document: &mut Document<String>) -> NodeIndex {
        let list = EventKind::Start(Tag::List {
            start: None,
            tight: false,
        });
        let list = add(document, NodeIndex::ROOT, list);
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

    fn quote_of_html(document: &mut Document<String>) -> NodeIndex {
        let quote = add(document, NodeIndex::ROOT, EventKind::Start(Tag::BlockQuote));
        add(document, quote, html("<div>\nx"));
        attention(document, quote);
        quote
    }

    fn item_of_html(document: &mut Document<String>) -> NodeIndex {
        let list = EventKind::Start(Tag::List {
            start: Some(1),
            tight: true,
        });
        let list = add(document, NodeIndex::ROOT, list);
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
    fn item_of_empty_item(document: &mut Document<String>) -> NodeIndex {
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
        let outer = add(document, NodeIndex::ROOT, list());
        let holder = add(document, outer, item());
        let inner = add(document, holder, list());
        add(document, inner, item());
        add(document, holder, html("<div>"));
        outer
    }

    // The first paragraph, with attention added at the end of the arena.
    fn early_edited(document: &mut Document<String>) -> NodeIndex {
        let first = document.nodes().children(NodeIndex::ROOT).next().unwrap();
        let emphasis = add(document, first, EventKind::Start(Tag::Emphasis));
        add(document, emphasis, EventKind::Text(Text::Literal("z")));
        first
    }

    // A paragraph at the end of the arena that holds a node of the first, moved.
    fn early_moved(document: &mut Document<String>) -> NodeIndex {
        let first = document.nodes().children(NodeIndex::ROOT).next().unwrap();
        let early = document.nodes().children(first).last().unwrap();
        let late = attention(document, NodeIndex::ROOT);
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

    /// A node outside the nodes indexed by their offset is numbered after them.
    #[test]
    fn nodes_outside_the_offsets_come_after_them() {
        let local = Local {
            base: 10,
            span: 5,
            table: core::cell::RefCell::default(),
        };
        assert_eq!(local.get(NodeIndex::new(12)), Some(2));
        assert_eq!(local.get(NodeIndex::new(3)), None);
        assert_eq!(local.index(NodeIndex::new(3)), 5);
        assert_eq!(local.index(NodeIndex::new(30)), 6);
        assert_eq!(local.get(NodeIndex::new(3)), Some(5));
    }
}
