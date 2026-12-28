// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! Copying content from one document into another.
use super::{borrow_kind, defines, next_descendant, Document, NodeId, NodeIndex};
use crate::stream::{EventKind, StreamError, Tag, Text};
use crate::NodeSyntax;
use alloc::vec::Vec;
use core::convert::TryFrom;

/// How [`Editor::insert_from`](crate::Editor::insert_from) copies content.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct InsertOptions {
    /// Added to the level of each copied heading. A level outside 1 to 6 is rejected with
    /// [`StreamError::InvalidValue`], not clamped.
    pub heading_shift: i8,
}

/// The nodes that [`Editor::insert_from`](crate::Editor::insert_from) added.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Inserted {
    /// The children that the insert added to the parent, in order: the copies of the selected
    /// nodes and the separators that go between them and the parent's children beside them.
    pub nodes: Vec<NodeId>,
}

// What an insert copies and where, decided before anything changes.
pub(super) struct Plan {
    // The selected source nodes that are copied into the parent, in order, with `None` for a new
    // separator.
    top: Vec<Option<NodeIndex>>,
    heading_shift: i8,
}

// The level of a heading of `level` shifted by `shift`, if it is one.
fn shifted(level: u8, shift: i8) -> Result<u8, StreamError> {
    u8::try_from(i16::from(level) + i16::from(shift))
        .ok()
        .filter(|level| (1..=6).contains(level))
        .ok_or(StreamError::InvalidValue)
}

impl<S: AsRef<str>> Document<S> {
    // The edit behind `Editor::insert_from`, which documents it, giving the children it added,
    // which the editor gives as `Inserted`.
    pub(crate) fn insert_from<T: AsRef<str>>(
        &mut self,
        parent: NodeIndex,
        after: Option<NodeIndex>,
        source: &Document<T>,
        nodes: impl IntoIterator<Item = NodeIndex>,
        options: &InsertOptions,
    ) -> Result<Vec<NodeIndex>, StreamError> {
        let next = match self.nodes().get(parent) {
            Some(node) => match after {
                None => node.first_child,
                Some(after) => match self.nodes().get(after) {
                    Some(node) if node.parent == Some(parent) => node.next_sibling,
                    _ => return Err(StreamError::InvalidRange),
                },
            },
            None => return Err(StreamError::InvalidRange),
        };
        let plan = self.plan(parent, (after, next), source, nodes, options)?;
        Ok(self.apply(&plan, parent, after, next, source))
    }

    /// The last node of the section of the heading `heading`: the last of its following siblings
    /// before the next heading, or, with `subsections`, before the next heading no deeper than it,
    /// or the heading itself when the section is empty. Inserting after it with
    /// [`Editor::insert_from`](crate::Editor::insert_from) inserts at the end of the section.
    /// `None` when `heading` is not a heading. This takes time linear in the siblings in the
    /// section.
    pub fn heading_section_last(&self, heading: NodeId, subsections: bool) -> Option<NodeId> {
        self.section_last(heading.index(), subsections)
            .map(NodeId::new)
    }

    // The read behind `heading_section_last`, by index, as `NodeRef` reads it.
    pub(crate) fn section_last(&self, heading: NodeIndex, subsections: bool) -> Option<NodeIndex> {
        let EventKind::Start(Tag::Heading(level)) = self.nodes().get(heading)?.kind else {
            return None;
        };
        let mut last = heading;
        while let Some(next) = self.nodes[last.index()].next_sibling {
            if matches!(self.nodes[next.index()].kind,
                EventKind::Start(Tag::Heading(deeper)) if !subsections || deeper <= level)
            {
                break;
            }
            last = next;
        }
        Some(last)
    }

    // Plan copying `nodes` of `source` into `parent` after `after` and before `next`, checking
    // everything that can fail.
    pub(super) fn plan<T: AsRef<str>>(
        &self,
        parent: NodeIndex,
        (after, next): (Option<NodeIndex>, Option<NodeIndex>),
        source: &Document<T>,
        nodes: impl IntoIterator<Item = NodeIndex>,
        options: &InsertOptions,
    ) -> Result<Plan, StreamError> {
        // Callers check that the parent is a node of this document.
        let EventKind::Start(tag) = &self.nodes[parent.index()].kind else {
            return Err(StreamError::Unbalanced);
        };
        // Any node of the source's arena can be copied, of its attached document or a detached
        // tree, as nothing of the source is resolved.
        let mut selected = Vec::new();
        for id in nodes {
            source.nodes().get(id).ok_or(StreamError::InvalidRange)?;
            selected.push(id);
        }
        let nested = parent != NodeIndex::ROOT;
        let tight = nested && self.tight_item(parent);
        // Into a container of blocks, the separators between the copies and the parent's children
        // beside them are those the parser writes there: one after a block that something
        // follows, but for none after a definition or footnote definition, none after a paragraph
        // of an item of a tight list before a block other than a paragraph, and none after the
        // last block of a container other than the root. A copied
        // separator is kept where one goes, and a new one goes where one goes and none was copied.
        // A root that holds phrasing, an inline document, holds no separator (#336): its first
        // child is phrasing, or the first copy is where it has none, as phrasing and blocks never
        // share a parent.
        let phrasing = |kind: &EventKind<'_>| kind.class() == crate::stream::Class::Phrasing;
        let inline = match self.nodes[parent.index()].first_child {
            Some(first) => phrasing(&self.nodes[first.index()].kind),
            None => selected
                .iter()
                .find(|&&id| !source.separator(id))
                .is_some_and(|&id| phrasing(&source.nodes[id.index()].kind)),
        };
        let top: Vec<Option<NodeIndex>> = if !inline
            && matches!(
                tag.kind().content(),
                crate::stream::Content::Root | crate::stream::Content::Blocks
            ) {
            let paragraph =
                |kind: &EventKind<'_>| matches!(kind, EventKind::Start(Tag::Paragraph { .. }));
            // Whether a separator goes between a block, a paragraph or not, and the next.
            let apart = |left: bool, right: bool| !(tight && left && !right);
            // Whether the child `id` is a paragraph, if it is not a separator.
            let block = |id: NodeIndex| {
                (!self.separator(id)).then(|| paragraph(&self.nodes[id.index()].kind))
            };
            // Whether the block before the next copy is a paragraph, if one that a separator
            // follows is right before it.
            let mut left = after
                .filter(|&id| !defines(&self.nodes[id.index()].kind))
                .and_then(block);
            let mut copied_separator = None;
            let mut top = Vec::with_capacity(selected.len() + 2);
            for id in selected {
                if source.separator(id) {
                    copied_separator = copied_separator.or(Some(id));
                    continue;
                }
                let kind = &source.nodes[id.index()].kind;
                let right = paragraph(kind);
                if left.is_some_and(|left| apart(left, right)) {
                    top.push(copied_separator);
                }
                copied_separator = None;
                top.push(Some(id));
                // The parser writes no separator after a definition or footnote definition.
                left = (!defines(kind)).then_some(right);
            }
            match next {
                Some(next) => {
                    if let (Some(left), Some(right)) = (left, block(next)) {
                        if apart(left, right) {
                            top.push(copied_separator);
                        }
                    }
                }
                // The root's last line ending is a separator after its last block.
                None if !nested && left.is_some() => top.extend(copied_separator.map(Some)),
                None => {}
            }
            top
        } else {
            selected.into_iter().map(Some).collect()
        };
        // The content model: each copy against the parent, whose first child is its own or the
        // first copy.
        let first = self.nodes[parent.index()]
            .first_child
            .map(|id| &self.nodes[id.index()].kind)
            .or_else(|| {
                top.iter()
                    .flatten()
                    .next()
                    .map(|id| &source.nodes[id.index()].kind)
            });
        if top
            .iter()
            .flatten()
            .any(|id| !source.nodes[id.index()].kind.nests_in(tag, first))
        {
            return Err(StreamError::InvalidNesting);
        }
        let shift = options.heading_shift;
        // A copy is valid under this document's options when it is under the source's, as they
        // are the same, but for a shifted heading's level.
        let foreign = source.options != self.options;
        for &root in top.iter().flatten() {
            let mut current = Some(root);
            while let Some(id) = current {
                let kind = &source.nodes[id.index()].kind;
                if foreign {
                    borrow_kind(kind).validate(Some(source.source()), Some(&self.options))?;
                }
                if let EventKind::Start(Tag::Heading(level)) = kind {
                    shifted(*level, shift)?;
                }
                current = next_descendant(source.nodes.view(), root, id);
            }
        }
        Ok(Plan {
            top,
            heading_shift: shift,
        })
    }

    // Copy what `plan` copies of `source` into `parent`, after `after` and before `next`, giving
    // the children added.
    pub(super) fn apply<T: AsRef<str>>(
        &mut self,
        plan: &Plan,
        parent: NodeIndex,
        after: Option<NodeIndex>,
        next: Option<NodeIndex>,
        source: &Document<T>,
    ) -> Vec<NodeIndex> {
        let mut inserted = Vec::new();
        let mut previous = after;
        for &id in &plan.top {
            let copy = match id {
                None => {
                    let kind = EventKind::Separator {
                        value: Text::Literal("\n"),
                        conditional: false,
                    };
                    self.insert_child(parent, kind, previous, next)
                }
                Some(id) => self.copy_planned(source, plan, id, parent, previous, next),
            };
            inserted.push(copy);
            previous = Some(copy);
        }
        inserted
    }

    // Copy the subtree at `root` of `source` into `parent`, after `previous` and before `next`,
    // as `plan` copies it, giving the copy of `root`.
    fn copy_planned<T: AsRef<str>>(
        &mut self,
        source: &Document<T>,
        plan: &Plan,
        root: NodeIndex,
        parent: NodeIndex,
        previous: Option<NodeIndex>,
        next: Option<NodeIndex>,
    ) -> NodeIndex {
        let copy = |document: &mut Self,
                    id: NodeIndex,
                    parent: NodeIndex,
                    previous: Option<NodeIndex>,
                    next: Option<NodeIndex>,
                    nested: bool| {
            let node = &source.nodes[id.index()];
            let mut kind =
                borrow_kind(&node.kind).map_text(|value| value.materialized(source.source()));
            if let EventKind::Start(Tag::Heading(level)) = &mut kind {
                *level = shifted(*level, plan.heading_shift).expect("planned");
            }
            let copy = document.insert_child(parent, kind, previous, next);
            // A link's form describes only the copied node, so it survives; an item's spread is in
            // its kind. An item copied with its list keeps its number, which placing it gave it
            // anew, but for a list's first, whose number is the list's start.
            match source.syntax_at(id) {
                Some(NodeSyntax::Link { form }) => document.syntax.set(
                    copy,
                    super::spellings::Spelling::Explicit(NodeSyntax::Link { form }),
                ),
                Some(NodeSyntax::Item { number, .. }) if nested && previous.is_some() => {
                    document.syntax.set_number(copy, number);
                }
                _ => {}
            }
            copy
        };
        let copied_root = copy(self, root, parent, previous, next, false);
        let mut stack = Vec::new();
        if let Some(first) = source.nodes[root.index()].first_child {
            stack.push((Some(first), copied_root, None));
        }
        while let Some((child, parent, previous)) = stack.last_mut() {
            let Some(id) = *child else {
                stack.pop();
                continue;
            };
            *child = source.nodes[id.index()].next_sibling;
            let (parent, last) = (*parent, *previous);
            let copied = copy(self, id, parent, last, None, true);
            *previous = Some(copied);
            if let Some(first) = source.nodes[id.index()].first_child {
                stack.push((Some(first), copied, None));
            }
        }
        copied_root
    }
}
