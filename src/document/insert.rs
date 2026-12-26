// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! Copying content from one document into another.
use super::{borrow_kind, defines, next_descendant, Document, NodeId};
use crate::stream::{EventKind, StreamError, Tag, Text};
use crate::NodeSyntax;
use alloc::vec::Vec;
use core::convert::TryFrom;

/// How [`Document::insert_from`] copies content.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct InsertOptions {
    /// Added to the level of each copied heading. A level outside 1 to 6 is rejected with
    /// [`StreamError::InvalidValue`], not clamped.
    pub heading_shift: i8,
}

/// The nodes that [`Document::insert_from`] added.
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
    top: Vec<Option<NodeId>>,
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
    /// Copy nodes of another document into this one, as children of `parent` after `after`, or
    /// first when it is `None`, materializing their source-backed values into this document.
    ///
    /// The place is given by the child to insert after, not before, unlike
    /// [`Document::attach`]'s `before`: a node links only to its next sibling, so the place
    /// after a child is found without walking the children, and the end of a heading's section,
    /// the common place to insert, is the node that [`Document::heading_section_last`] gives.
    ///
    /// `nodes` are nodes of `source`, of its attached document or a detached tree, often its
    /// root's children, copied in order with what they hold, as pasting their text would put
    /// them there, for names (contract 6.3):
    ///
    /// - A reference or footnote call keeps its name, which binds here as this document's
    ///   definitions bind it, in the tree that holds `parent`, the first of a label in document
    ///   order (contract 2.2); one that nothing binds here is valid, and renders as its text.
    /// - A definition or footnote definition among the nodes is copied as it is, and binds its
    ///   label here where it is the first of it in document order. The definitions that the
    ///   nodes' references bind in `source` are copied only when selected.
    /// - Into a container of phrasing, an inline document's root too, no separator goes, as
    ///   phrasing holds none, and a separator among the nodes is rejected, as for a paragraph
    ///   (#336).
    /// - Into a container of blocks, the separators between the copies, and between them and
    ///   the children beside them, are those the parser writes there: one after each block that
    ///   something follows, but for one after a definition or footnote definition, after a
    ///   paragraph of an item of a tight list before a block other than a paragraph, and after
    ///   the last block of a container other than the root. So two paragraphs of an item of a
    ///   tight list render as the parser renders them there, `<li>a\nb</li>`; but Markdown
    ///   writes two paragraphs only with a blank line between them, which makes the list loose, as
    ///   [`Document::normalize`] records, and the paragraphs of all its items then render in
    ///   `<p>`, as section 3.4 of [the contract](crate::contract) states.
    /// - [`InsertOptions::heading_shift`] is added to each copied heading's level.
    /// - A copy placed in an ordered list is numbered for where it lands, as
    ///   [`Document::attach`] numbers an item, and an item copied with its list keeps its number,
    ///   without leading zeros ([`NodeSyntax::Item`](crate::NodeSyntax::Item)).
    ///
    /// Frontmatter is never copied. This takes time linear in the copied content.
    ///
    /// A stale ID of `source`, one of a node that [`Document::normalize`] removed, joined, merged
    /// or unwrapped, is still in its arena, as a detached slot whose contents are unspecified
    /// (section 3.6 of [the contract](crate::contract)), so it is copied as whatever its slot
    /// holds, where it was rejected with [`StreamError::InvalidRange`] as outside the attached
    /// document; keep only the IDs that `normalize` documents as kept.
    ///
    /// To insert another document's content under a heading, after the heading's section:
    ///
    /// ```
    /// use base_markdown::{to_markdown, Document, HeadingOptions, InsertOptions, ParseOptions};
    ///
    /// let options = ParseOptions::gfm();
    /// let mut document = Document::parse(
    ///     "# Guide\n\n## Install\n\nRun it.\n\n## Use\n\nCall it.\n".to_owned(),
    ///     &options,
    /// )
    /// .unwrap();
    /// let other = Document::parse(
    ///     "# Upgrade\n\nRun it [again].\n\n[again]: /releases\n".to_owned(),
    ///     &options,
    /// )
    /// .unwrap();
    ///
    /// // Find the heading, and the last node of its section and subsections.
    /// let install = document
    ///     .resolve()
    ///     .headings(&HeadingOptions::default())
    ///     .into_iter()
    ///     .find(|heading| heading.text == "Install")
    ///     .unwrap()
    ///     .node;
    /// let last = document.heading_section_last(install, true).unwrap();
    ///
    /// // Insert the other document there, one level deeper than its own headings were.
    /// let options = InsertOptions { heading_shift: 2 };
    /// document
    ///     .insert_from(document.root(), Some(last), &other, other.children(other.root()), &options)
    ///     .unwrap();
    /// document.normalize();
    /// assert_eq!(
    ///     to_markdown(&document).unwrap(),
    ///     "# Guide\n\n## Install\n\nRun it.\n\n### Upgrade\n\nRun it [again].\n\n\
    ///      [again]: /releases\n\n## Use\n\nCall it.\n"
    /// );
    /// ```
    ///
    /// # Errors
    /// Rejects an invalid parent, `after` that is not a child of `parent`, and a node that is not
    /// in `source`'s arena with [`StreamError::InvalidRange`], and a leaf parent
    /// with [`StreamError::Unbalanced`]. Rejects with [`StreamError::InvalidNesting`] a copy that
    /// the parent cannot hold, as for [`Document::append_child`], such as a document root, a
    /// block in a paragraph or phrasing in a root that holds blocks. Rejects with
    /// [`StreamError::InvalidValue`] a shifted heading level outside 1 to 6, and, from a source
    /// parsed under other options, a copy that this document's options do not read. Nothing is
    /// changed when an error is returned.
    pub fn insert_from<T: AsRef<str>>(
        &mut self,
        parent: NodeId,
        after: Option<NodeId>,
        source: &Document<T>,
        nodes: impl IntoIterator<Item = NodeId>,
        options: &InsertOptions,
    ) -> Result<Inserted, StreamError> {
        let next = match self.node(parent) {
            Some(node) => match after {
                None => node.first_child,
                Some(after) => match self.node(after) {
                    Some(node) if node.parent == Some(parent) => node.next_sibling,
                    _ => return Err(StreamError::InvalidRange),
                },
            },
            None => return Err(StreamError::InvalidRange),
        };
        let plan = self.plan(parent, (after, next), source, nodes, options)?;
        Ok(self.apply(&plan, parent, after, next, source))
    }

    /// The last node of the section of the heading `heading`: the last of its following
    /// siblings before the next heading, or, with `subsections`, before the next heading no
    /// deeper than it, or the heading itself when the section is empty. Inserting after it with
    /// [`Document::insert_from`] inserts at the end of the section. `None` when `heading` is not
    /// a heading. This takes time linear in the siblings in the section.
    pub fn heading_section_last(&self, heading: NodeId, subsections: bool) -> Option<NodeId> {
        let EventKind::Start(Tag::Heading(level)) = self.node(heading)?.kind else {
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
        parent: NodeId,
        (after, next): (Option<NodeId>, Option<NodeId>),
        source: &Document<T>,
        nodes: impl IntoIterator<Item = NodeId>,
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
            source.node(id).ok_or(StreamError::InvalidRange)?;
            selected.push(id);
        }
        let nested = parent != self.root();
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
        let top: Vec<Option<NodeId>> = if !inline
            && matches!(
                tag.kind().content(),
                crate::stream::Content::Root | crate::stream::Content::Blocks
            ) {
            let paragraph =
                |kind: &EventKind<'_>| matches!(kind, EventKind::Start(Tag::Paragraph { .. }));
            // Whether a separator goes between a block, a paragraph or not, and the next.
            let apart = |left: bool, right: bool| !(tight && left && !right);
            // Whether the child `id` is a paragraph, if it is not a separator.
            let block =
                |id: NodeId| (!self.separator(id)).then(|| paragraph(&self.nodes[id.index()].kind));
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
                current = next_descendant(&source.nodes, root, id);
            }
        }
        Ok(Plan {
            top,
            heading_shift: shift,
        })
    }

    // Copy what `plan` copies of `source` into `parent`, after `after` and before `next`.
    pub(super) fn apply<T: AsRef<str>>(
        &mut self,
        plan: &Plan,
        parent: NodeId,
        after: Option<NodeId>,
        next: Option<NodeId>,
        source: &Document<T>,
    ) -> Inserted {
        let mut inserted = Inserted::default();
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
            inserted.nodes.push(copy);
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
        root: NodeId,
        parent: NodeId,
        previous: Option<NodeId>,
        next: Option<NodeId>,
    ) -> NodeId {
        let copy = |document: &mut Self,
                    id: NodeId,
                    parent: NodeId,
                    previous: Option<NodeId>,
                    next: Option<NodeId>,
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
            match source.syntax(id) {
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
