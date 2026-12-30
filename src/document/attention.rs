// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! Attention on a range of the visible text of a block (`design/semantic-api.md`), planned on a
//! copy of the block, which the block takes only once the copy has a spelling.
use super::{is_task_paragraph, push_node, split_text, text, unicode_whitespace, Document, Node};
use super::{NodeIndex, Trailing};
use crate::bindings::{Context, Lookup, Scratch};
use crate::markdown::Options as MarkdownOptions;
use crate::message::Message;
use crate::stream::{EventKind, Tag};
use crate::{LinkForm, NodeSyntax};
use alloc::vec::Vec;
use core::ops::Range;

// What a stretch of a block's visible text is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Piece {
    // Text, which an end may split.
    Text,
    // A soft break, which attention leaves out at either edge, as it does whitespace.
    SoftBreak,
    // A hard break, which attention leaves out at its end, and keeps at its start.
    HardBreak,
    // A leaf with no end inside it: inline code, with or without a language, inline HTML, a
    // footnote call, an image, or an autolink's text.
    Atom { language: bool },
    // A bracket of a full reference that nothing binds, which is syntax, outside any attention.
    Syntax,
    // A bracket of a shortcut or collapsed reference that nothing binds, whose label is its
    // text, so that attention holds the reference whole or not at all.
    Bracket,
    // The label of a full reference that nothing binds, which is syntax, with no end inside it.
    Label,
}

// A stretch of visible text, the characters `start..end`, of the node `id`.
#[derive(Clone, Copy, Debug)]
struct Unit {
    id: NodeIndex,
    start: usize,
    end: usize,
    piece: Piece,
}

// The visible text of a block: its stretches, in order, and, for each node from `base` on in the
// arena, the characters it covers and whether attention can hold it whole.
struct Map {
    units: Vec<Unit>,
    base: usize,
    extents: Vec<(usize, usize, bool)>,
    // The references that nothing binds, with the characters each covers, and whether it is a
    // shortcut or collapsed one, which has no end inside it.
    references: Vec<(NodeIndex, usize, usize, bool)>,
}

impl Map {
    fn length(&self) -> usize {
        self.units.last().map_or(0, |unit| unit.end)
    }

    // The unit that `at` falls strictly inside, if any.
    fn inside(&self, at: usize) -> Option<&Unit> {
        self.units
            .iter()
            .find(|unit| unit.start < at && at < unit.end)
    }

    fn extent(&self, id: NodeIndex) -> (usize, usize, bool) {
        self.extents[id.index() - self.base]
    }

    // The references that nothing binds that `at` falls strictly inside, with whether each is
    // sealed whole, a shortcut or collapsed one.
    fn references_around(&self, at: usize) -> impl Iterator<Item = (NodeIndex, bool)> + '_ {
        let mut references = self.references.iter();
        core::iter::from_fn(move || {
            let found = references.find(|&&(_, start, end, _)| start < at && at < end);
            found.map(|&(id, _, _, sealed)| (id, sealed))
        })
    }

    // The reference sealed whole that `at` falls strictly inside, if any.
    fn sealed_around(&self, at: usize) -> Option<NodeIndex> {
        let mut around = self.references_around(at);
        around.find(|&(_, sealed)| sealed).map(|(id, _)| id)
    }
}

// The kinds of refusal, as the `rule_id` of their messages.
pub(crate) const NO_PHRASING: &str = "no-phrasing";
pub(crate) const EMPTY_RANGE: &str = "empty-range";
pub(crate) const OUTSIDE_RANGE: &str = "outside-range";
pub(crate) const NOTHING_VISIBLE: &str = "nothing-visible";
pub(crate) const END_INSIDE: &str = "end-inside";
pub(crate) const CODE_LANGUAGE: &str = "code-language";
pub(crate) const NOT_READ: &str = "not-read";
pub(crate) const IN_LABEL: &str = "in-label";

// A refused operation of attention: why, and the node in the way, where there is one, which
// `Editor` gives as a `Refusal`.
pub(crate) struct Refused {
    pub(crate) message: Message,
    pub(crate) node: Option<NodeIndex>,
}

fn refuse(rule_id: &'static str, reason: &'static str, node: Option<NodeIndex>) -> Refused {
    Refused {
        message: Message {
            span: None,
            reason: reason.into(),
            rule_id,
            source: "editor",
        },
        node,
    }
}

fn characters(value: &str) -> usize {
    value.chars().count()
}

impl<S: AsRef<str>> Document<S> {
    // The visible text of the phrasing under `root`, whose references `lookup` binds, with the
    // extents of its nodes from `base` on in the arena.
    fn visible(&self, root: NodeIndex, lookup: &Lookup<'_>, base: usize) -> Map {
        let source = self.source.as_ref();
        let nodes = &self.nodes;
        let cx = Context {
            source,
            nodes,
            root: NodeIndex::ROOT,
        };
        let mut scratch = Scratch::default();
        let extents = alloc::vec![(0, 0, true); nodes.len().saturating_sub(base)];
        let mut map = Map {
            units: Vec::new(),
            base,
            extents,
            references: Vec::new(),
        };
        let mut position = 0;
        // The unbound references being walked, by where they are in `map.references`.
        let mut sealing: Vec<usize> = Vec::new();
        // The links around the node that render as links, in which a footnote call renders as
        // its text.
        let mut links = 0usize;
        // The nodes to enter, and those to leave once their children are met, with where each
        // started, in reverse.
        let mut work: Vec<(NodeIndex, Option<usize>)> = Vec::new();
        let push_children = |work: &mut Vec<(NodeIndex, Option<usize>)>, id: NodeIndex| {
            let from = work.len();
            let mut child = nodes[id.index()].first_child;
            while let Some(next) = child {
                work.push((next, None));
                child = nodes[next.index()].next_sibling;
            }
            work[from..].reverse();
        };
        push_children(&mut work, root);
        while let Some((id, entered)) = work.pop() {
            let node = &nodes[id.index()];
            let unit = |map: &mut Map, position: &mut usize, piece, length| {
                map.units.push(Unit {
                    id,
                    start: *position,
                    end: *position + length,
                    piece,
                });
                *position += length;
            };
            if let Some(start) = entered {
                // Leaving a container: the text after an unbound reference's children.
                if let EventKind::Start(tag @ (Tag::Link(target) | Tag::Image(target))) = &node.kind
                {
                    match target.reference() {
                        Some(reference)
                            if lookup.definition_of(cx, &node.kind, &mut scratch).is_none() =>
                        {
                            let label = text(&reference.label, source);
                            let image = matches!(tag, Tag::Image(_));
                            let (_, close) =
                                crate::bindings::unbound_text(reference.kind, label, image);
                            if reference.kind == crate::ReferenceKind::Full {
                                let label = characters(&close) - 3;
                                unit(&mut map, &mut position, Piece::Syntax, 2);
                                unit(&mut map, &mut position, Piece::Label, label);
                                unit(&mut map, &mut position, Piece::Syntax, 1);
                            } else {
                                unit(&mut map, &mut position, Piece::Bracket, characters(&close));
                            }
                            let at = sealing.pop().expect("an unbound reference was entered");
                            map.references[at].2 = position;
                        }
                        _ => links -= 1,
                    }
                }
                if let Some(extent) = map.extents.get_mut(id.index().wrapping_sub(base)) {
                    *extent = (start, position, extent.2);
                }
                continue;
            }
            let start = position;
            // Whether attention can hold the node whole, rather than its children each.
            let mut whole = true;
            match &node.kind {
                EventKind::Text(value) => {
                    unit(
                        &mut map,
                        &mut position,
                        Piece::Text,
                        characters(text(value, source)),
                    );
                }
                EventKind::SoftBreak(_) => unit(&mut map, &mut position, Piece::SoftBreak, 1),
                EventKind::HardBreak => unit(&mut map, &mut position, Piece::HardBreak, 1),
                EventKind::Code { value, language } => {
                    let piece = Piece::Atom {
                        language: language.is_some(),
                    };
                    unit(
                        &mut map,
                        &mut position,
                        piece,
                        characters(text(value, source)),
                    );
                }
                EventKind::FootnoteReference { identifier, label } => {
                    let bound = links == 0
                        && lookup
                            .footnote_definition(cx, text(identifier, source), &mut scratch)
                            .is_some();
                    let length = if bound {
                        1
                    } else {
                        let label = text(label.as_ref().unwrap_or(identifier), source);
                        characters(&crate::bindings::unbound_footnote_text(label))
                    };
                    let piece = Piece::Atom { language: false };
                    unit(&mut map, &mut position, piece, length);
                }
                EventKind::Start(Tag::Link(target) | Tag::Image(target))
                    if target.reference().is_some()
                        && lookup.definition_of(cx, &node.kind, &mut scratch).is_none() =>
                {
                    // A full reference's brackets and label are syntax, outside any attention,
                    // which holds its children. A shortcut or collapsed one's label is its text,
                    // so attention that changed its children would change its label: attention
                    // holds it whole, brackets and all, or not at all.
                    let image = matches!(node.kind, EventKind::Start(Tag::Image(_)));
                    let open = if image { 2 } else { 1 };
                    let full = target
                        .reference()
                        .is_some_and(|reference| reference.kind == crate::ReferenceKind::Full);
                    let piece = if full { Piece::Syntax } else { Piece::Bracket };
                    unit(&mut map, &mut position, piece, open);
                    whole = !full;
                    sealing.push(map.references.len());
                    map.references.push((id, start, start, !full));
                    work.push((id, Some(start)));
                    push_children(&mut work, id);
                }
                EventKind::Start(Tag::Image(_)) => {
                    unit(&mut map, &mut position, Piece::Atom { language: false }, 1);
                }
                EventKind::Start(Tag::Link(_)) if self.autolink_form(id) => {
                    let length = self.nodes().descendants(id).skip(1).map(|id| {
                        match &nodes[id.index()].kind {
                            EventKind::Text(value) => characters(text(value, source)),
                            _ => 0,
                        }
                    });
                    unit(
                        &mut map,
                        &mut position,
                        Piece::Atom { language: false },
                        length.sum(),
                    );
                }
                EventKind::Start(Tag::Link(_)) => {
                    // A link holds attention, rather than attention a link.
                    links += 1;
                    whole = false;
                    work.push((id, Some(start)));
                    push_children(&mut work, id);
                }
                EventKind::Start(_) => {
                    work.push((id, Some(start)));
                    push_children(&mut work, id);
                }
                // Inline HTML, and whatever else phrasing holds, as one character.
                _ => unit(&mut map, &mut position, Piece::Atom { language: false }, 1),
            }
            if let Some(extent) = map.extents.get_mut(id.index().wrapping_sub(base)) {
                *extent = (start, position, whole);
            }
        }
        map
    }

    // Whether the link `id` is written as an autolink, in angle brackets or bare, whose text has
    // no spelling cut in two.
    fn autolink_form(&self, id: NodeIndex) -> bool {
        let node = &self.nodes[id.index()];
        let form = self.syntax.get(id).or_infer(|| {
            crate::node_syntax::infer(self.source.as_ref(), node.span.clone(), &node.kind)
        });
        matches!(
            form,
            Some(NodeSyntax::Link {
                form: LinkForm::Angle | LinkForm::Bare
            })
        )
    }

    // A copy of the subtree under `root`, detached, with each node's kind, span and syntax.
    fn copy_detached(&mut self, root: NodeIndex) -> NodeIndex {
        let copy = NodeIndex::new(self.nodes.len());
        let node = &self.nodes[root.index()];
        let (kind, span) = (node.kind.clone(), node.span.clone());
        self.nodes.push(Node {
            kind,
            span,
            parent: None,
            first_child: None,
            next_sibling: None,
            previous: None,
        });
        let mut work = alloc::vec![(root, copy)];
        while let Some((original, parent)) = work.pop() {
            let mut last: Option<NodeIndex> = None;
            let mut child = self.nodes[original.index()].first_child;
            while let Some(id) = child {
                let node = &self.nodes[id.index()];
                let (kind, span) = (node.kind.clone(), node.span.clone());
                child = node.next_sibling;
                let new = push_node(&mut self.nodes, kind, parent);
                self.nodes[new.index()].span = span;
                match last {
                    Some(last) => self.nodes[last.index()].next_sibling = Some(new),
                    None => self.nodes[parent.index()].first_child = Some(new),
                }
                last = Some(new);
                let spelling = self.syntax.get(id).clone();
                self.syntax.set(new, spelling);
                work.push((id, new));
            }
        }
        copy
    }

    // The node of `block` that `id`, a node of `copy` other than text, copies. Splitting the copy's
    // text adds text alone, so the copy's other nodes are the block's, in document order. Only a
    // refusal asks, in time linear in the block.
    fn original(&self, block: NodeIndex, copy: NodeIndex, id: NodeIndex) -> NodeIndex {
        let others = |root| {
            let nodes = self.nodes();
            let text =
                |node: &NodeIndex| matches!(self.nodes[node.index()].kind, EventKind::Text(_));
            nodes.descendants(root).filter(move |node| !text(node))
        };
        let position = others(copy).position(|node| node == id);
        others(block)
            .nth(position.expect("a node of the copy"))
            .expect("the node it copies")
    }

    // Split the text that `at` falls strictly inside, if any, there.
    fn split_at(&mut self, map: &Map, at: usize) {
        let Some(unit) = map.inside(at).filter(|unit| unit.piece == Piece::Text) else {
            return;
        };
        let source = self.source.as_ref();
        let node = &mut self.nodes[unit.id.index()];
        let EventKind::Text(value) = &mut node.kind else {
            unreachable!("only text is split");
        };
        let resolved = text(value, source);
        let byte = resolved
            .char_indices()
            .nth(at - unit.start)
            .map_or(resolved.len(), |(byte, _)| byte);
        let tail = split_text(value, byte);
        let (parent, next) = (node.parent.expect("text has a parent"), node.next_sibling);
        let new = push_node(&mut self.nodes, EventKind::Text(tail), parent);
        self.nodes[new.index()].next_sibling = next;
        self.nodes[unit.id.index()].next_sibling = Some(new);
    }

    // Wrap, under `root`, each maximal run of siblings that one of `ranges`, which are apart,
    // covers whole, and that attention can hold whole, in attention of `kind`, one run for each
    // parent: attention added is held by a link and by a full reference, rather than holding it,
    // but attention given back to what it held before, where `again`, holds each node it covers
    // whole, as it did. A bound shortcut
    // or collapsed reference that this enters, to wrap some of its children, becomes a full
    // reference of its label, which shows and binds the same, so that it has a spelling with its
    // children changed. Each node is entered once, so this takes time linear in the block.
    fn wrap(
        &mut self,
        root: NodeIndex,
        map: &Map,
        (ranges, again): (&[Range<usize>], bool),
        kind: &Tag<'static>,
        lookup: &Lookup<'_>,
    ) {
        let mut parents = alloc::vec![root];
        let mut run: Vec<NodeIndex> = Vec::new();
        while let Some(parent) = parents.pop() {
            // The child before the run, and before the current child.
            let (mut before, mut previous) = (None, None);
            let mut child = self.nodes[parent.index()].first_child;
            while let Some(id) = child {
                child = self.nodes[id.index()].next_sibling;
                let (start, end, whole) = map.extent(id);
                let outside = ranges
                    .iter()
                    .all(|range| end <= range.start || start >= range.end);
                let covered = ranges
                    .iter()
                    .any(|range| range.start <= start && end <= range.end);
                if !outside && (whole || again) && covered {
                    if run.is_empty() {
                        before = previous;
                    }
                    run.push(id);
                } else {
                    self.wrap_run(parent, before, &mut run, kind);
                    if !outside && self.nodes[id.index()].first_child.is_some() {
                        self.make_full(id, lookup);
                        parents.push(id);
                    }
                }
                previous = Some(id);
            }
            self.wrap_run(parent, before, &mut run, kind);
        }
    }

    // Make `id` a full reference of its label where it is a bound shortcut or collapsed one.
    fn make_full(&mut self, id: NodeIndex, lookup: &Lookup<'_>) {
        let cx = Context {
            source: self.source.as_ref(),
            nodes: &self.nodes,
            root: NodeIndex::ROOT,
        };
        let kind = &self.nodes[id.index()].kind;
        let shortcut = match kind {
            EventKind::Start(Tag::Link(target) | Tag::Image(target)) => target
                .reference()
                .is_some_and(|reference| reference.kind != crate::ReferenceKind::Full),
            _ => false,
        };
        if shortcut
            && lookup
                .definition_of(cx, kind, &mut Scratch::default())
                .is_some()
        {
            let EventKind::Start(
                Tag::Link(crate::stream::Target::Reference(reference))
                | Tag::Image(crate::stream::Target::Reference(reference)),
            ) = &mut self.nodes[id.index()].kind
            else {
                unreachable!("a shortcut is a reference");
            };
            reference.kind = crate::ReferenceKind::Full;
        }
    }

    // Wrap `run`, the children of `parent` after `before`, in attention of `kind`, and clear it.
    fn wrap_run(
        &mut self,
        parent: NodeIndex,
        before: Option<NodeIndex>,
        run: &mut Vec<NodeIndex>,
        kind: &Tag<'static>,
    ) {
        let (Some(&first), Some(&last)) = (run.first(), run.last()) else {
            return;
        };
        let wrapper = push_node(&mut self.nodes, EventKind::Start(kind.clone()), parent);
        let nodes = &mut self.nodes;
        nodes[wrapper.index()].next_sibling = nodes[last.index()].next_sibling.take();
        nodes[wrapper.index()].first_child = Some(first);
        match before {
            Some(before) => nodes[before.index()].next_sibling = Some(wrapper),
            None => nodes[parent.index()].first_child = Some(wrapper),
        }
        for id in run.drain(..) {
            nodes[id.index()].parent = Some(wrapper);
        }
    }

    // Link each node of the subtree under `root` to the one before it, or a first child to its
    // parent's last child, as the parent and sibling links make it.
    fn relink_subtree(&mut self, root: NodeIndex) {
        let mut work = alloc::vec![root];
        while let Some(parent) = work.pop() {
            let mut previous = None;
            let mut child = self.nodes[parent.index()].first_child;
            while let Some(id) = child {
                self.nodes[id.index()].previous = previous;
                previous = Some(id);
                work.push(id);
                child = self.nodes[id.index()].next_sibling;
            }
            if let Some(first) = self.nodes[parent.index()].first_child {
                self.nodes[first.index()].previous = previous;
            }
        }
    }

    // Put the characters `range` of the visible text of `block` in attention of `kind`, or take
    // them out of it where `remove`, whose references `lookup` binds, as `Editor::emphasize` and
    // `Editor::unemphasize` state: plan on a copy of the block, merge it by normalizing its
    // phrasing, give the block the copy's children, and check that it has a spelling in its
    // place under `options`, returning the block's old ones, now detached, which the editor frees,
    // or putting them back.
    // A refusal leaves the document as it was, the arena too.
    pub(crate) fn attend(
        &mut self,
        block: NodeIndex,
        (range, remove): (Range<usize>, bool),
        kind: &Tag<'static>,
        lookup: Lookup<'_>,
        options: &MarkdownOptions,
    ) -> Result<Vec<NodeIndex>, Refused> {
        let holds = self.nodes().get(block).is_some_and(|node| {
            matches!(
                node.kind,
                EventKind::Start(Tag::Paragraph | Tag::Heading(_) | Tag::TableCell)
            )
        });
        if !holds {
            let reason = "the block is not a paragraph, heading or table cell";
            return Err(refuse(
                NO_PHRASING,
                reason,
                self.nodes().get(block).map(|_| block),
            ));
        }
        let wrapper = EventKind::Start(kind.clone());
        if wrapper
            .validate(Some(self.source.as_ref()), Some(&self.options))
            .is_err()
        {
            let reason = "the document's parse options read no attention of this kind";
            return Err(refuse(NOT_READ, reason, None));
        }
        let map = self.visible(block, &lookup, usize::MAX);
        if range.start >= range.end {
            return Err(refuse(EMPTY_RANGE, "the range is empty", None));
        }
        if range.end > map.length() {
            let reason = "the range ends after the block's visible text";
            return Err(refuse(OUTSIDE_RANGE, reason, None));
        }
        for at in [range.start, range.end] {
            let inside = map
                .inside(at)
                .filter(|unit| matches!(unit.piece, Piece::Atom { .. } | Piece::Label))
                .map(|unit| unit.id);
            // Attention of the kind that holds a full reference that nothing binds holds its
            // brackets and label, which are syntax, with it, so taking it out of part of the
            // reference would take it off them too.
            let held = || {
                let mut around = map.references_around(at);
                around
                    .find(|&(id, sealed)| remove && !sealed && self.held_by(id, block, kind))
                    .map(|(id, _)| id)
            };
            if let Some(id) = inside.or_else(|| map.sealed_around(at)).or_else(held) {
                let reason = "an end of the range falls inside a node with no spelling cut in two";
                return Err(refuse(END_INSIDE, reason, Some(id)));
            }
        }
        // Attention can leave out whitespace and syntax at the edges of the range it adds, and
        // cannot hold inline code with a language; taking it out of them is what they need.
        let range = if remove {
            range
        } else {
            let Some(range) = self.trimmed(&map, range) else {
                let reason = "the range holds only whitespace, breaks and syntax";
                return Err(refuse(NOTHING_VISIBLE, reason, None));
            };
            if let Some(unit) = map.units.iter().find(|unit| {
                unit.piece == Piece::Atom { language: true }
                    && range.start <= unit.start
                    && unit.end <= range.end
            }) {
                let reason =
                    "the range covers inline code with a language, which attention cannot hold";
                return Err(refuse(CODE_LANGUAGE, reason, Some(unit.id)));
            }
            range
        };
        // Plan on a copy.
        let base = self.nodes.len();
        let copy = self.copy_detached(block);
        let map = self.visible(copy, &lookup, base);
        self.split_at(&map, range.end);
        self.split_at(&map, range.start);
        let map = self.visible(copy, &lookup, base);
        if remove {
            let kept = match self.take_out(copy, &map, range, kind, &lookup) {
                Ok(kept) => kept,
                Err(mut refusal) => {
                    // The node in the way is the copy's, which goes, so the refusal names the
                    // block's node that it copies.
                    refusal.node = refusal.node.map(|id| self.original(block, copy, id));
                    self.nodes.truncate(base);
                    self.syntax.truncate(base);
                    return Err(refusal);
                }
            };
            let map = self.visible(copy, &lookup, base);
            self.wrap(copy, &map, (&kept, true), kind, &lookup);
        } else {
            self.wrap(copy, &map, (&[range], false), kind, &lookup);
        }
        // Merge, as normalizing does, which keeps the `previous` links that it is given.
        self.relink_subtree(copy);
        self.remove_subtree(copy, &mut Vec::new(), None, None);
        let task = is_task_paragraph(self.nodes.view(), block).then_some(copy);
        self.normalize_subtree(
            copy,
            task,
            Some(lookup.clone()),
            &mut Trailing::default(),
            false,
        );
        // A shortcut that nothing binds, which merging has put directly before a link or footnote
        // call, or a shortcut or collapsed reference directly after a call, reads back as text,
        // so it becomes text, as normalizing makes it.
        let shortcuts: Vec<NodeIndex> = self
            .nodes()
            .descendants(copy)
            .filter(|&id| super::text_reference(&self.nodes[id.index()].kind))
            .collect();
        if self.unbind_shortcuts(copy, &shortcuts, Some(lookup.clone())) {
            self.normalize_subtree(
                copy,
                task,
                Some(lookup.clone()),
                &mut Trailing::default(),
                false,
            );
        }
        // Give the block the copy's children, keeping the old ones linked as they were, and
        // check that it has a spelling in its place, as its container writes it.
        let old = self.nodes[block.index()].first_child;
        let plan = self.nodes[copy.index()].first_child.take();
        self.give_children(block, plan);
        if crate::markdown::check_in_place(self, block, options, lookup.clone()).is_err() {
            // An edit before the operation can have left the block a shape that has no spelling
            // there but that the commit repairs, as a hard break in a table cell, which becomes
            // text of its line ending, or a footnote call in a link, which becomes its text. So
            // the block is checked once more as the commit's walks leave it, on a copy, which goes
            // once checked, and the operation is refused only for what the commit cannot repair.
            // The block takes the plan as it is, which the commit repairs and reports, as after
            // any other edit. Only a refusal takes this copy, linear in the block, as the plan is.
            let at = self.nodes.len();
            let settled = self.copy_detached(block);
            self.relink_subtree(settled);
            self.commit_walks(
                settled,
                task.map(|_| settled),
                Some(lookup.clone()),
                &mut super::Scratch::default(),
            );
            let settled = self.nodes[settled.index()].first_child.take();
            self.give_children(block, settled);
            let checked = crate::markdown::check_in_place(self, block, options, lookup);
            self.give_children(block, plan);
            // The refusal is of what the commit leaves, which it cannot repair.
            if let Err(message) = checked {
                self.nodes[block.index()].first_child = old;
                self.nodes.truncate(base);
                self.syntax.truncate(base);
                return Err(Refused {
                    message,
                    node: None,
                });
            }
            self.nodes.truncate(at);
            self.syntax.truncate(at);
        }
        let old: Vec<NodeIndex> =
            core::iter::successors(old, |&id| self.nodes[id.index()].next_sibling).collect();
        for &id in &old {
            let node = &mut self.nodes[id.index()];
            (node.parent, node.next_sibling, node.previous) = (None, None, None);
            self.nodes.unlinked(id);
        }
        Ok(old)
    }

    // Give `block` the children from `first` on, without unlinking those it had.
    fn give_children(&mut self, block: NodeIndex, first: Option<NodeIndex>) {
        self.nodes[block.index()].first_child = first;
        let mut child = first;
        while let Some(id) = child {
            self.nodes[id.index()].parent = Some(block);
            child = self.nodes[id.index()].next_sibling;
        }
    }

    // Whether attention of `kind` between `id` and `block` holds `id`.
    fn held_by(&self, id: NodeIndex, block: NodeIndex, kind: &Tag<'static>) -> bool {
        let wrapper = EventKind::Start(kind.clone());
        let ancestors = core::iter::successors(self.nodes[id.index()].parent, |&at| {
            self.nodes[at.index()].parent
        });
        ancestors
            .take_while(|&at| at != block)
            .any(|at| self.nodes[at.index()].kind == wrapper)
    }

    // Take the attention of `kind` out of the characters `range` of the copy under `root`, of the
    // visible text `map`: unwrap each node of it that holds one of them, and return what it held
    // outside `range`, which is to be wrapped again, at most a stretch before `range` and one
    // after it. A bound shortcut or collapsed reference whose children this changes becomes full,
    // as `wrap` makes one; one that nothing binds, whose label is its text, is refused. Each node
    // is met once, so this takes time linear in the block.
    fn take_out(
        &mut self,
        root: NodeIndex,
        map: &Map,
        range: Range<usize>,
        kind: &Tag<'static>,
        lookup: &Lookup<'_>,
    ) -> Result<Vec<Range<usize>>, Refused> {
        let cx = Context {
            source: self.source.as_ref(),
            nodes: &self.nodes,
            root: NodeIndex::ROOT,
        };
        let mut scratch = Scratch::default();
        let mut unwrapped = alloc::vec![false; self.nodes.len() - map.base];
        let mut full = Vec::new();
        let (mut before, mut after) = (range.start, range.end);
        // The nodes to enter, and those to leave; the bound shortcuts around the node, with
        // whether each is made full already; and how many unbound ones are.
        let mut work = alloc::vec![(root, false)];
        let mut shortcuts: Vec<(NodeIndex, bool)> = Vec::new();
        let mut sealed = 0usize;
        while let Some((id, leaving)) = work.pop() {
            let node = &self.nodes[id.index()];
            let shortcut = match &node.kind {
                EventKind::Start(Tag::Link(target) | Tag::Image(target)) => target
                    .reference()
                    .filter(|reference| reference.kind != crate::ReferenceKind::Full)
                    .map(|_| lookup.definition_of(cx, &node.kind, &mut scratch).is_some()),
                _ => None,
            };
            if leaving {
                match shortcut {
                    Some(true) => {
                        shortcuts.pop();
                    }
                    _ => sealed -= 1,
                }
                continue;
            }
            let (start, end, _) = map.extent(id);
            if id != root && (end <= range.start || start >= range.end) {
                continue;
            }
            if id != root && node.kind == EventKind::Start(kind.clone()) {
                if sealed > 0 {
                    let reason = "the range holds attention inside a shortcut or collapsed \
                                  reference that nothing binds, whose label is its text";
                    return Err(refuse(IN_LABEL, reason, Some(id)));
                }
                unwrapped[id.index() - map.base] = true;
                before = before.min(start);
                after = after.max(end);
                for (shortcut, made) in shortcuts.iter_mut().rev() {
                    if *made {
                        break;
                    }
                    *made = true;
                    full.push(*shortcut);
                }
            }
            if let Some(bound) = shortcut {
                work.push((id, true));
                if bound {
                    shortcuts.push((id, false));
                } else {
                    sealed += 1;
                }
            }
            let mut child = node.first_child;
            while let Some(next) = child {
                work.push((next, false));
                child = self.nodes[next.index()].next_sibling;
            }
        }
        for id in full {
            self.make_full(id, lookup);
        }
        self.unwrap_marked(root, &unwrapped, map.base);
        let kept = [before..range.start, range.end..after];
        Ok(kept
            .iter()
            .filter(|kept| !kept.is_empty())
            .cloned()
            .collect())
    }

    // Replace each node under `root` that `marked` marks, by index from `base`, with its
    // children, which are then met in its place, so that each node is met once.
    fn unwrap_marked(&mut self, root: NodeIndex, marked: &[bool], base: usize) {
        let is_marked = |id: NodeIndex| marked.get(id.index() - base).copied().unwrap_or(false);
        let mut parents = alloc::vec![root];
        while let Some(parent) = parents.pop() {
            let mut previous: Option<NodeIndex> = None;
            let mut current = self.nodes[parent.index()].first_child;
            while let Some(id) = current {
                let next = self.nodes[id.index()].next_sibling;
                if !is_marked(id) {
                    if self.nodes[id.index()].first_child.is_some() {
                        parents.push(id);
                    }
                    previous = Some(id);
                    current = next;
                    continue;
                }
                let node = &mut self.nodes[id.index()];
                let first = node.first_child.take();
                (node.parent, node.next_sibling) = (None, None);
                self.nodes.unlinked(id);
                let mut last = None;
                let mut child = first;
                while let Some(moved) = child {
                    self.nodes[moved.index()].parent = Some(parent);
                    last = Some(moved);
                    child = self.nodes[moved.index()].next_sibling;
                }
                let resume = first.or(next);
                if let Some(last) = last {
                    self.nodes[last.index()].next_sibling = next;
                }
                match previous {
                    Some(previous) => self.nodes[previous.index()].next_sibling = resume,
                    None => self.nodes[parent.index()].first_child = resume,
                }
                current = resume;
            }
        }
    }

    // `range` without the whitespace and breaks at its edges, which attention leaves out, but
    // for a hard break at its start, which attention keeps, nor the syntax there, or `None`
    // where nothing else is left.
    fn trimmed(&self, map: &Map, range: Range<usize>) -> Option<Range<usize>> {
        let source = self.source.as_ref();
        // The characters of the range, with whether each is one that attention holds at its
        // start, and at its end.
        let mut held = Vec::new();
        for unit in &map.units {
            if unit.end <= range.start || unit.start >= range.end {
                continue;
            }
            let from = range.start.max(unit.start);
            let to = range.end.min(unit.end);
            match unit.piece {
                Piece::Text => {
                    let EventKind::Text(value) = &self.nodes[unit.id.index()].kind else {
                        unreachable!("a text unit is text");
                    };
                    let characters = text(value, source).chars().skip(from - unit.start);
                    for (offset, character) in characters.take(to - from).enumerate() {
                        let solid = !unicode_whitespace(character);
                        held.push((from + offset, solid, solid));
                    }
                }
                Piece::SoftBreak | Piece::Syntax | Piece::Label => {}
                // The reference holds attention whole, so its brackets are held as its text is.
                Piece::Bracket => held.extend((from..to).map(|at| (at, true, true))),
                Piece::HardBreak => held.push((from, true, false)),
                Piece::Atom { .. } => held.extend((from..to).map(|at| (at, true, true))),
            }
        }
        let start = held.iter().find(|(_, start, _)| *start)?.0;
        let end = held.iter().rev().find(|(_, _, end)| *end)?.0 + 1;
        (start < end).then_some(start..end)
    }
}
