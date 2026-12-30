// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! The explicit spellings of a document's nodes, in a table beside the arena.

use alloc::vec::Vec;

use super::{NodeIndex, Nodes};
use crate::node_syntax::NodeSyntax;
use crate::stream::{EventKind, Tag};

/// How a node is spelled.
#[derive(Clone, Debug)]
pub(crate) enum Spelling {
    /// By its source: its syntax is inferred from its span.
    Source,
    /// Explicitly, as nothing.
    Nothing,
    /// Explicitly, as this.
    Explicit(NodeSyntax<'static>),
}

impl Spelling {
    /// The node's syntax, which `infer` gives from its span where its source spells it.
    pub(crate) fn or_infer(
        &self,
        infer: impl FnOnce() -> Option<NodeSyntax<'static>>,
    ) -> Option<NodeSyntax<'static>> {
        match self {
            Self::Source => infer(),
            Self::Nothing => None,
            Self::Explicit(syntax) => Some(syntax.clone()),
        }
    }
}

/// The explicit spellings of a document's nodes. A node's slot, at its arena index, is 0 where
/// it has no entry, and is spelled by its source, and otherwise one more than the index of its
/// entry, which says how it is spelled. The slots end after the last node given an entry, so a
/// parsed document holds none, and a lookup takes constant time.
///
/// A node keeps its entry once it has one, and spelling it again, by its source too, writes it
/// in place, so there are never more entries than nodes spelled explicitly since the document was
/// parsed or last compacted, as a commit's compaction moves only the entries of the nodes it keeps
/// (`Spellings::move_to`). The first entry for a node past the last slot grows the slots to it,
/// once for each node made, as the arena does, so one call can take time linear in the arena, and
/// the growth over every call takes time linear in the nodes made, which `design/linear-time.md`
/// allows as growth amortized over node allocation.
#[derive(Clone, Debug, Default)]
pub(crate) struct Spellings {
    slots: Vec<u32>,
    entries: Vec<Spelling>,
}

impl Spellings {
    /// The index in `entries` of `id`'s entry, if it has one. A slot past the last entry, which
    /// `truncate`'s invariant keeps from happening, reads as no entry rather than panicking.
    fn entry(&self, id: NodeIndex) -> Option<usize> {
        let slot = self.slots.get(id.index()).copied().unwrap_or(0);
        let entry = (slot as usize).checked_sub(1)?;
        debug_assert!(entry < self.entries.len(), "a slot is past the last entry");
        (entry < self.entries.len()).then_some(entry)
    }

    /// Whether no node has an entry, as in a parsed document.
    pub(crate) fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    /// How `id` is spelled.
    pub(crate) fn get(&self, id: NodeIndex) -> &Spelling {
        self.entry(id)
            .map_or(&Spelling::Source, |entry| &self.entries[entry])
    }

    /// Empty the entry of `id`, a node being freed, if it has one, dropping any text it holds: the
    /// entry stays, held by its slot, as the slot does, and spells nothing.
    pub(crate) fn free(&mut self, id: NodeIndex) {
        if let Some(entry) = self.entry(id) {
            self.entries[entry] = Spelling::Nothing;
        }
    }

    /// Spell `id` as `spelling`.
    pub(crate) fn set(&mut self, id: NodeIndex, spelling: Spelling) {
        match self.entry(id) {
            Some(entry) => self.entries[entry] = spelling,
            None => self.add(id, spelling),
        }
    }

    /// Give `id`, which has no entry, the entry `spelling`, unless it is spelled by its source,
    /// as a node without an entry is already.
    fn add(&mut self, id: NodeIndex, spelling: Spelling) {
        if matches!(spelling, Spelling::Source) {
            return;
        }
        let index = id.index();
        if self.slots.len() <= index {
            self.slots.resize(index + 1, 0);
        }
        self.entries.push(spelling);
        self.slots[index] = core::convert::TryFrom::try_from(self.entries.len())
            .expect("a document holds fewer than u32::MAX explicit spellings");
    }

    /// Forget the entries of the nodes from arena index `base` on, copies that an edit planned
    /// on and takes back, in time linear in their slots.
    ///
    /// This relies on an invariant: while the edit plans, it gives entries only to the nodes it
    /// makes, from `base` on, so theirs are the last entries. Only `copy_detached` makes entries
    /// then; unbinding a reference in the copy spells it by its source, which writes an entry
    /// that is there already and makes none. An entry given to an earlier node in that time
    /// would be forgotten too, and its slot would dangle. Debug builds stop here, where that
    /// happens. A release build reads the slot as spelled by its source, until a later entry
    /// takes the place it points at and the slot reads that entry's spelling.
    pub(crate) fn truncate(&mut self, base: usize) {
        let copies = self.slots.get(base..).unwrap_or_default();
        if let Some(&first) = copies.iter().filter(|&&slot| slot != 0).min() {
            debug_assert_eq!(
                copies.iter().filter(|&&slot| slot != 0).count(),
                self.entries.len() + 1 - first as usize,
                "a node before arena index {base} was given an entry while its copies were made"
            );
            self.entries.truncate(first as usize - 1);
        }
        self.slots.truncate(base);
    }

    /// Move the entry of `from`, if it has one, to `to` of `kept`, a table of the nodes that the
    /// arena's compaction moves, which it fills in document order (`Arena::compact`): so `to`
    /// has no entry yet, and is given one without a lookup.
    #[inline]
    pub(crate) fn move_to(&mut self, kept: &mut Self, from: NodeIndex, to: NodeIndex) {
        if let Some(entry) = self.entry(from) {
            let spelling = core::mem::replace(&mut self.entries[entry], Spelling::Nothing);
            debug_assert!(
                kept.slots.len() <= to.index(),
                "a compaction moves in order"
            );
            kept.add(to, spelling);
        }
    }

    /// The number that item `id` of an ordered list of `nodes` shows, and the leading zeros it
    /// is written with, in constant time ([`NodeRef::syntax`](crate::NodeRef::syntax)), or `None`
    /// for an item of no ordered list. A later item with no explicit number, whose source in
    /// `source` spells none, such as one of a bullet list made ordered, shows its list's start.
    pub(crate) fn item_number(
        &self,
        nodes: Nodes<'_>,
        source: &str,
        id: NodeIndex,
    ) -> Option<(u32, u8)> {
        let start = list_start(nodes, id)?;
        let span = nodes[id.index()].span.clone();
        let at = span.start;
        let spelled = || crate::node_syntax::item_number(source, span);
        let first = first_item(nodes, id);
        Some(match self.get(id) {
            // The first item shows its list's start, written as its source writes it where it is
            // its list's first in the source, where a parsed list's span starts, and that number
            // is the start: an edit that makes another item first, or gives the list another
            // start, spells it from the start.
            Spelling::Source if first => {
                let list = nodes[id.index()].parent.expect("an item of a list");
                // A list an edit made has an empty span, which no parsed list has.
                let list = &nodes[list.index()].span;
                let source_first = !list.is_empty() && list.start == at;
                spelled()
                    .filter(|&(number, _)| source_first && number == start)
                    .unwrap_or((start, 0))
            }
            _ if first => (start, 0),
            Spelling::Explicit(NodeSyntax::Item { number, .. }) => (*number, 0),
            _ => spelled().unwrap_or((start, 0)),
        })
    }

    /// Give item `id` the explicit number `number`, without leading zeros.
    pub(crate) fn set_number(&mut self, id: NodeIndex, number: u32) {
        self.set(
            id,
            Spelling::Explicit(NodeSyntax::Item {
                number,
                leading_zeros: 0,
            }),
        );
    }

    /// Give item `id` of `nodes`, which an edit has just placed in its list between `previous`
    /// and `next`, the number it shows: none for the first, whose old first, which shows the
    /// list's start until now, keeps it explicitly, and one more than the number of the item
    /// before it for any other, but never more than a list's start can be, in constant time. An
    /// item of a list that is not ordered has none.
    pub(crate) fn number_placed(
        &mut self,
        nodes: Nodes<'_>,
        source: &str,
        id: NodeIndex,
        previous: Option<NodeIndex>,
        next: Option<NodeIndex>,
    ) {
        let Some(start) = list_start(nodes, id) else {
            return;
        };
        match (previous, next) {
            (None, None) => {}
            (None, Some(next)) => self.set_number(next, start),
            (Some(previous), _) => {
                let (number, _) = self
                    .item_number(nodes, source, previous)
                    .expect("its list is ordered");
                let number = number.saturating_add(1);
                self.set_number(id, number.min(crate::util::constant::LIST_START_LIMIT));
            }
        }
    }

    /// Number each later item of each ordered list of `nodes` that its source does not number and
    /// no edit has, one more than the item before it, as an edit would have, in time linear in the
    /// arena, for `DocumentBuilder::finish`, as events carry no syntax. A parsed document has none
    /// (`Document::parse`).
    pub(crate) fn number_items(&mut self, nodes: Nodes<'_>, source: &str) {
        for (_, node) in nodes.live() {
            if !matches!(
                node.kind,
                EventKind::Start(Tag::List { start: Some(_), .. })
            ) {
                continue;
            }
            let mut previous = node.first_child;
            let mut item = previous.and_then(|first| nodes[first.index()].next_sibling);
            while let Some(id) = item {
                if matches!(self.get(id), Spelling::Source)
                    && crate::node_syntax::item_number(source, nodes[id.index()].span.clone())
                        .is_none()
                {
                    self.number_placed(nodes, source, id, previous, None);
                }
                previous = Some(id);
                item = nodes[id.index()].next_sibling;
            }
        }
    }

    /// Check that each slot belongs to a node of `nodes` and holds an entry that no other slot
    /// holds, that each entry is held, that each spelling can belong to its node, and that an
    /// item's is a number, as an item is spelled explicitly by nothing else, in time linear in
    /// the slots and entries.
    #[cfg(test)]
    pub(crate) fn validate(
        &self,
        nodes: &super::Arena,
        source: &str,
    ) -> Result<(), crate::stream::StreamError> {
        use crate::stream::StreamError;
        if self.slots.len() > nodes.len() {
            return Err(StreamError::InvalidRange);
        }
        let mut held = alloc::vec![false; self.entries.len()];
        for (index, &slot) in self.slots.iter().enumerate() {
            if slot == 0 {
                continue;
            }
            match held.get_mut(slot as usize - 1) {
                Some(held) if !*held => *held = true,
                _ => return Err(StreamError::InvalidRange),
            }
            let entry = &self.entries[slot as usize - 1];
            match nodes.get(NodeIndex::new(index)) {
                Some(node) => Self::validate_entry(entry, node, source)?,
                // A freed node keeps its entry, emptied (`Spellings::free`).
                None if !matches!(entry, Spelling::Nothing) => {
                    return Err(StreamError::InvalidRange)
                }
                None => {}
            }
        }
        if held.contains(&false) {
            return Err(StreamError::InvalidRange);
        }
        Ok(())
    }

    /// Validate the entry of `id`, if it has one, as [`Spellings::validate`] does each, in
    /// constant time but for the spelling's own parameters.
    #[cfg(debug_assertions)]
    pub(crate) fn validate_node(
        &self,
        id: NodeIndex,
        nodes: &super::Arena,
        source: &str,
    ) -> Result<(), crate::stream::StreamError> {
        match self.entry(id) {
            Some(entry) => Self::validate_entry(&self.entries[entry], &nodes[id.index()], source),
            None => Ok(()),
        }
    }

    /// Whether `spelling` can belong to `node`: an explicit one fits its kind, and an item is
    /// spelled explicitly only by a number.
    #[cfg(any(debug_assertions, test))]
    fn validate_entry(
        spelling: &Spelling,
        node: &super::Node,
        source: &str,
    ) -> Result<(), crate::stream::StreamError> {
        match spelling {
            Spelling::Explicit(syntax) => syntax.validate(&node.kind, source),
            _ if matches!(node.kind, EventKind::Start(Tag::Item { .. })) => {
                Err(crate::stream::StreamError::InvalidRange)
            }
            _ => Ok(()),
        }
    }
}

/// The start of the ordered list of `nodes` that holds `id`, if one does.
fn list_start(nodes: Nodes<'_>, id: NodeIndex) -> Option<u32> {
    let parent = nodes[id.index()].parent?;
    match nodes[parent.index()].kind {
        EventKind::Start(Tag::List { start, .. }) => start,
        _ => None,
    }
}

/// Whether `id` is the first child of its parent in `nodes`.
fn first_item(nodes: Nodes<'_>, id: NodeIndex) -> bool {
    nodes[id.index()]
        .parent
        .is_some_and(|parent| nodes[parent.index()].first_child == Some(id))
}

/// Whether item `id` of `nodes` can take an explicit number, one that shows: whether it is an
/// item of an ordered list after its first, as the first shows its list's start.
pub(crate) fn takes_number(nodes: Nodes<'_>, id: NodeIndex) -> bool {
    list_start(nodes, id).is_some() && !first_item(nodes, id)
}

#[cfg(test)]
mod tests {
    use super::{Spelling, Spellings};
    use crate::stream::{EventKind, StreamError, Tag};
    use alloc::{vec, vec::Vec};

    // The check of a document's table of spellings, which the random edit sweeps run after each
    // commit (`Spellings::validate`), refuses each way of breaking it.
    #[test]
    fn a_broken_table_of_spellings_is_refused() {
        // A list's item, and the text of the paragraph after it, freed.
        let mut document =
            crate::Document::parse("1. a\n\nb\n", &crate::ParseOptions::default()).unwrap();
        let at = |document: &crate::Document<&str>, wanted: fn(&EventKind<'_>) -> bool| {
            document
                .nodes
                .live()
                .filter(|(_, node)| wanted(&node.kind))
                .map(|(index, _)| index)
                .last()
                .unwrap()
        };
        let item = at(&document, |kind| {
            matches!(kind, EventKind::Start(Tag::Item { .. }))
        });
        let freed = at(&document, |kind| matches!(kind, EventKind::Text(_)));
        document.nodes[freed].parent = None;
        document.nodes.free(freed);
        let len = document.nodes.len();
        let check = |at: usize, entries: Vec<Spelling>| {
            let mut slots = vec![0; len];
            slots[at] = 1;
            Spellings { slots, entries }.validate(&document.nodes, document.source())
        };
        // A freed node keeps its entry, emptied.
        assert!(check(freed, vec![Spelling::Nothing]).is_ok());
        let shared = Spellings {
            slots: vec![1; 2],
            entries: vec![Spelling::Nothing],
        };
        let refused = [
            (
                "slots past the arena",
                Spellings {
                    slots: vec![0; len + 1],
                    entries: vec![],
                }
                .validate(&document.nodes, document.source()),
            ),
            (
                "an entry that two slots hold",
                shared.validate(&document.nodes, document.source()),
            ),
            (
                "an item spelled but by a number",
                check(item, vec![Spelling::Nothing]),
            ),
            (
                "a freed node's entry that is not emptied",
                check(freed, vec![Spelling::Source]),
            ),
            (
                "an entry that no slot holds",
                check(freed, vec![Spelling::Nothing, Spelling::Nothing]),
            ),
        ];
        for (case, result) in refused {
            assert!(
                matches!(result, Err(StreamError::InvalidRange)),
                "{}: {:?}",
                case,
                result
            );
        }
    }

    // The table holds one entry for each node spelled explicitly: spelled again, a node's
    // entry is written in place; a refused edit takes back the entries of the copy it planned on
    // (`tests/editor_attention.rs`); and a commit keeps the entries of its tree's nodes alone,
    // each at its node's new place.
    #[test]
    fn a_table_of_spellings_holds_one_entry_for_each_node_spelled() {
        use crate::{Document, LinkForm, MarkdownOptions, NodeId, NodeSyntax, ParseOptions, View};
        fn find<'id>(
            view: View<'_, 'id, &str>,
            wanted: fn(&EventKind<'_>) -> bool,
        ) -> Vec<NodeId<'id>> {
            view.root()
                .descendants()
                .filter(|node| wanted(node.kind()))
                .map(crate::NodeRef::id)
                .collect()
        }
        let link = |kind: &EventKind<'_>| matches!(kind, EventKind::Start(Tag::Link(_)));
        let explicit = Some(NodeSyntax::Link {
            form: LinkForm::Explicit,
        });
        let document =
            Document::parse("<https://a>\n\n```\nx\n```\n", &ParseOptions::gfm()).unwrap();
        let document = document.edit(MarkdownOptions::default(), |mut editor| {
            let [link_at] = find(editor.view(), link)[..] else {
                unreachable!()
            };
            let [code] = find(editor.view(), |kind| {
                matches!(kind, EventKind::CodeBlock { .. })
            })[..] else {
                unreachable!()
            };
            for _ in 0..3 {
                editor.set_syntax(link_at, explicit.clone()).unwrap();
                editor.set_syntax(code, None).unwrap();
                editor.set_syntax(code, explicit.clone()).unwrap_err();
                editor.set_syntax(link_at, None).unwrap();
            }
            editor.set_syntax(link_at, explicit.clone()).unwrap();
            let document = editor.commit();
            let mut slots = vec![0; code.index().index() + 1];
            slots[link_at.index().index()] = 1;
            slots[code.index().index()] = 2;
            assert_eq!(document.syntax.slots, slots);
            assert!(
                matches!(
                    document.syntax.entries[..],
                    [
                        Spelling::Explicit(NodeSyntax::Link {
                            form: LinkForm::Explicit
                        }),
                        Spelling::Nothing
                    ]
                ),
                "{:?}",
                document.syntax
            );
            document
        });
        document.edit(MarkdownOptions::default(), |mut editor| {
            let [link_at] = find(editor.view(), link)[..] else {
                unreachable!()
            };
            let paragraph = editor.view().node(link_at).unwrap().parent().unwrap().id();
            editor.detach(paragraph).unwrap();
            let document = editor.commit();
            // The code block's entry alone, at its place in the tree, which is all the arena holds.
            assert_eq!(
                document.slots().len(),
                document.root().descendants().count()
            );
            let code = document
                .root()
                .descendants()
                .position(|node| matches!(node.kind(), EventKind::CodeBlock { .. }))
                .unwrap();
            let mut slots = vec![0; code + 1];
            slots[code] = 1;
            assert_eq!(document.syntax.slots, slots);
            assert!(
                matches!(document.syntax.entries[..], [Spelling::Nothing]),
                "{:?}",
                document.syntax
            );
        });
        // The block detached, spelled, edited on a copy, which takes the spellings, and attached
        // again first, so that the commit keeps it and its two entries, and gives it a leading
        // space, as its first line would start an HTML block (`FirstLineReadsAsBlock`), decided
        // by the maintainer on 2026-12-30.
        let source = "[d]: /u\n*<div>* <https://e> <https://f>\n";
        let document = Document::parse(source, &ParseOptions::default()).unwrap();
        let document = document.edit(MarkdownOptions::default(), |mut editor| {
            let root = editor.view().root().id();
            let [block] = find(editor.view(), |kind| {
                matches!(kind, EventKind::Start(Tag::Paragraph))
            })[..] else {
                unreachable!()
            };
            let links = find(editor.view(), link);
            editor.detach(block).unwrap();
            editor.set_syntax(links[0], explicit.clone()).unwrap();
            editor.set_syntax(links[1], None).unwrap();
            editor.unemphasize(block, 0..1).unwrap();
            let definition = editor
                .view()
                .root()
                .first_child()
                .map(crate::node_ref::NodeRef::id);
            editor.attach(root, block, definition).unwrap();
            let mut report = crate::Report::new();
            let document = editor.commit_into(&mut report);
            assert!(report
                .entries()
                .iter()
                .any(|entry| entry.kind() == crate::RepairKind::FirstLineReadsAsBlock));
            document
        });
        assert_eq!(document.syntax.entries.len(), 2, "{:?}", document.syntax);
        assert!(document.syntax.slots.len() <= document.nodes.len());
    }
}
