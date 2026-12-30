// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! The plan of the columns that containers write their content at.
//!
//! An HTML block's first line holds its indentation, which is a different block at another
//! column: a tab reaches the next multiple of four, so at some columns it is indented code, and
//! a block before it may continue over a line indented as far (`HtmlFit`). The containers that
//! an HTML block is in move it: an item by the spaces before its marker, its padding, and
//! whether it starts with a blank line; a block quote by the spaces before its `>` on its first
//! line, or by starting with a line of `>` alone; and a footnote definition by whether its first
//! block starts on its label's line. A block quote's later lines take spaces before their `>`
//! too, which the HTML block chooses, the fewest that fit (`State::html_spaces`): on its first
//! line, and, only where no plan fits without them, on its other lines apart
//! (`State::first_plan`). Each container chooses from these finitely many plans the first, in
//! order of preference, under which everything it holds can be written, and the blocks
//! after it in its container too, where its plan reaches them: an item's width bounds the
//! spaces before the marker of the item after it and the indentation of an HTML block after its
//! list (`Position::prev`). So the search backtracks over the nesting, and a plan that only a
//! joint choice of an item and the items in it fits is found (#288).
//!
//! The search depends only on the tree and the options, as does each plan, so a second write
//! gives the same output. Whether a node can be written at a position depends on its columns
//! only by their remainder mod 4, so the answers are kept by node and that key, and each is
//! worked out once. The flow children after a node are worked out last first, so that the
//! search recurses only into the nesting, not along a run of siblings.

use super::local::{slot, Local};
use super::state::{flow_children, writes_blank_line, After, Position, State, NESTING_DEPTH_LIMIT};
use crate::{
    stream::{EventKind, Tag},
    Document, NodeIndex,
};
use alloc::vec::Vec;

/// How an item is written: the spaces before its marker, the padding after it, and whether it
/// starts with a blank line, after which its content starts one column after the marker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ItemPlan {
    pub(super) spaces: usize,
    pub(super) padding: usize,
    pub(super) blank: bool,
}

impl ItemPlan {
    /// The width of the item, with a marker `marker` wide.
    pub(super) fn width(self, marker: usize) -> usize {
        self.spaces + marker + self.padding
    }

    /// Where the first block of the item starts, which starts at `position`.
    pub(super) fn frame(self, position: Position, marker: usize) -> Position {
        let width = self.width(marker);
        Position {
            first: if self.blank {
                position.rest + width
            } else {
                position.first + width
            },
            rest: position.rest + width,
            after: if self.blank {
                After::Line
            } else {
                After::Marker
            },
            before: None,
            prev: None,
            shift: if self.blank {
                position.quoted
            } else {
                position.shift
            },
            quoted: position.quoted,
        }
    }
}

/// The plans an item can be written with, in order of preference: at most 4 spaces before its
/// marker, each with 5 paddings, and then 4 that start with a blank line.
#[derive(Default)]
pub(super) struct ItemPlans {
    /// Each plan's spaces, padding and whether it starts blank, which are small.
    plans: [(u8, u8, bool); 24],
    len: usize,
}

impl ItemPlans {
    pub(super) fn push(&mut self, plan: ItemPlan) {
        self.plans[self.len] = (plan.spaces as u8, plan.padding as u8, plan.blank);
        self.len += 1;
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = ItemPlan> + '_ {
        self.plans[..self.len]
            .iter()
            .map(|&(spaces, padding, blank)| ItemPlan {
                spaces: usize::from(spaces),
                padding: usize::from(padding),
                blank,
            })
    }

    /// The preferred plan, which an item is written with where none can be.
    pub(super) fn first(&self) -> ItemPlan {
        self.iter().next().unwrap()
    }
}

/// How a block quote's first line is written: with the spaces before its `>`, or as `>` alone,
/// after which its first block starts on the next line, whose `>` can take its own spaces.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum QuotePlan {
    Spaces(usize),
    Alone,
}

impl QuotePlan {
    /// Where the first block of the block quote starts, which starts at `position`.
    pub(super) fn frame(self, position: Position) -> Position {
        Position {
            first: match self {
                QuotePlan::Spaces(spaces) => position.first + spaces + 2,
                QuotePlan::Alone => position.rest + 2,
            },
            rest: position.rest + 2,
            after: After::Line,
            before: None,
            prev: None,
            shift: self == QuotePlan::Alone,
            quoted: true,
        }
    }
}

/// Where the first block of a footnote definition starts, which starts at `position` with a label
/// `width` wide with its `[^`, `]:` and space, on that line or the next.
pub(super) fn footnote_frame(position: Position, width: usize, next_line: bool) -> Position {
    Position {
        first: if next_line {
            position.rest + 4
        } else {
            position.first + width
        },
        rest: position.rest + 4,
        after: if next_line { After::Line } else { After::Label },
        before: None,
        prev: None,
        shift: if next_line {
            position.quoted
        } else {
            position.shift
        },
        quoted: position.quoted,
    }
}

/// The widest an item is: three spaces, a marker of nine digits and a delimiter, and a padding
/// of four.
const ITEM_WIDTH_LIMIT: usize = 3 + 10 + 4;

/// What the search keeps for the write of one document.
#[derive(Default)]
pub(super) struct Plans {
    /// By node (`Local`), whether it or a flow sibling after it holds an HTML block.
    html: Option<Vec<bool>>,
    /// By node (`Local`), the last entry of `entries` for it, plus one, or 0 for none.
    known: Vec<u32>,
    /// Whether a node and the flow siblings after it can be written, by position (`key`), with
    /// the entry before it for the same node, plus one. A node is asked at few positions, so
    /// each has a short chain, and all share one allocation.
    entries: Vec<(u16, bool, u32)>,
}

impl Plans {
    /// How many slots the plans keep by node (`State::kept_by_node`).
    #[cfg(test)]
    pub(super) fn kept_by_node(&self) -> usize {
        self.known.len() + self.html.as_ref().map_or(0, Vec::len)
    }

    fn get(&self, local: &Local, node: NodeIndex, key: u16) -> Option<bool> {
        let mut at = *local.get(node).and_then(|at| self.known.get(at))?;
        while let Some(&(known, result, before)) =
            at.checked_sub(1).map(|at| &self.entries[at as usize])
        {
            if known == key {
                return Some(result);
            }
            at = before;
        }
        None
    }

    fn set(&mut self, local: &Local, node: NodeIndex, key: u16, result: bool) {
        let known = slot(&mut self.known, local.index(node));
        let before = *known;
        *known = self.entries.len() as u32 + 1;
        self.entries.push((key, result, before));
    }
}

/// The widths of the item before `node` that whether `node` can be written depends on, after
/// `None`, which the others are worked out with too (`prev`): an item, list or block quote
/// takes fewer spaces before its marker than the width, and at most 3, so a width of 4 or more
/// is the same as none, and an HTML block is indented less than the width. The flow siblings
/// after `node` depend on the width that it leaves, not on this one.
fn widths<S: AsRef<str>>(document: &Document<S>, node: NodeIndex) -> usize {
    match document.linked(node).kind {
        EventKind::Start(Tag::Item { .. } | Tag::List { .. } | Tag::BlockQuote) => 3,
        EventKind::Html { block: true, .. } => ITEM_WIDTH_LIMIT + 1,
        _ => 0,
    }
}

/// `position.prev` as far as whether `node` can be written there depends on it (`widths`).
fn prev<S: AsRef<str>>(document: &Document<S>, node: NodeIndex, position: Position) -> u16 {
    position
        .prev
        .filter(|&prev| prev <= widths(document, node))
        .map_or(0, |prev| prev as u16)
}

/// The part of `position` that whether `node` can be written there depends on: its columns
/// modulo 4, as a tab reaches the next multiple of 4, what it follows on its line, whether its
/// lines can take spaces before a `>`, and the width of the item before it (`prev`), which
/// takes five bits, as it is at most `ITEM_WIDTH_LIMIT` plus one; and whether the plan lets the
/// other lines of an HTML block take spaces before a `>` (`State::other_line_spaces`).
fn key<S: AsRef<str>>(
    document: &Document<S>,
    node: NodeIndex,
    position: Position,
    other_lines: bool,
) -> u16 {
    let after = match position.after {
        After::Line => 0,
        After::Marker => 1,
        After::Label => 2,
    };
    (position.first % 4) as u16
        | ((position.rest % 4) as u16) << 2
        | after << 4
        | u16::from(position.shift) << 6
        | u16::from(position.quoted) << 7
        | prev(document, node, position) << 8
        | u16::from(other_lines) << 13
}

// `prev` takes the five bits from 8 that `key` gives it.
const _: () = assert!(ITEM_WIDTH_LIMIT + 1 < 1 << 5);

fn next_flow<S: AsRef<str>>(document: &Document<S>, node: NodeIndex) -> Option<NodeIndex> {
    core::iter::successors(document.linked(node).next_sibling, |&id| {
        document.linked(id).next_sibling
    })
    .find(|&id| !matches!(document.linked(id).kind, EventKind::Separator { .. }))
}

/// Whether `node` is or ends in an item that a line indented as wide as it is would continue, so
/// that the position after it has a `Position::prev`.
fn leaves_width<S: AsRef<str>>(document: &Document<S>, node: NodeIndex) -> bool {
    matches!(
        document.linked(node).kind,
        EventKind::Start(Tag::Item { .. } | Tag::List { .. })
    )
}

/// The number that item `node` is written with, and the leading zeros before its digits, as its
/// syntax records them ([`crate::NodeSyntax::Item`]), or `None` for an item of a list that is not
/// ordered, or of none. A recorded number of up to nine digits is always valid, so the writer
/// copies it, in constant time; `list_item` and the planner both read it here.
pub(super) fn item_number<S: AsRef<str>>(
    document: &Document<S>,
    node: NodeIndex,
) -> Option<(u32, u8)> {
    match document.syntax_at(node) {
        Some(crate::NodeSyntax::Item {
            number,
            leading_zeros,
        }) => Some((number, leading_zeros)),
        _ => None,
    }
}

/// The width of an item's marker: a bullet, or `number`, its leading zeros and its delimiter.
pub(super) fn marker_width(number: Option<(u32, u8)>) -> usize {
    number.map_or(1, |(number, zeros)| {
        number.checked_ilog10().unwrap_or(0) as usize + 2 + usize::from(zeros)
    })
}

/// By node, as `index` indexes each node under `root`, whether it or a flow sibling after it
/// holds an HTML block (`State::holds_html`), for the nodes up to the last that does, so empty
/// where none does.
///
/// Those are each HTML block, and from it up to `root`, each node that holds it and the siblings
/// before each. Each is marked once: a node marked has its siblings before it and the nodes that
/// hold it marked already, so a walk from an HTML block stops at the first.
fn html_table<S: AsRef<str>>(
    document: &Document<S>,
    root: NodeIndex,
    index: impl Fn(NodeIndex) -> usize,
) -> Vec<bool> {
    let mut after = Vec::new();
    let mut mark = |id: NodeIndex| {
        let at = index(id);
        if after.len() <= at {
            after.resize(at + 1, false);
        }
        !core::mem::replace(&mut after[at], true)
    };
    for block in document.nodes().descendants(root) {
        if !matches!(
            document.linked(block).kind,
            EventKind::Html { block: true, .. }
        ) {
            continue;
        }
        // Back through the siblings before each node, and up from the first, to the root, whose
        // siblings and parent are outside the write.
        let mut at = block;
        while mark(at) && at != root {
            at = document
                .previous_sibling(at)
                .unwrap_or_else(|| document.linked(at).parent.unwrap());
        }
    }
    after
}

impl State<'_> {
    /// Whether `node` or a flow sibling after it holds an HTML block, or, for an item, a block
    /// after its list does. Without one, the first plan of each container is written.
    pub(super) fn holds_html<S: AsRef<str>>(
        &mut self,
        document: &Document<S>,
        node: NodeIndex,
    ) -> bool {
        let root = self.serialization_root.unwrap_or(NodeIndex::ROOT);
        let local = &self.local;
        let html = self.plans.html.get_or_insert_with(|| {
            // A write of the whole document indexes each node by its place in the arena, which
            // needs no lookup.
            if local.is_arena() {
                html_table(document, root, NodeIndex::index)
            } else {
                html_table(document, root, |id| local.index(id))
            }
        });
        let holds = |id: NodeIndex| {
            local
                .get(id)
                .and_then(|at| html.get(at))
                .copied()
                .unwrap_or(false)
        };
        // Whether a block after an item's list holds one is the table's answer for the list's
        // next sibling, as a separator holds none, so no item walks the separators after its
        // list (#473).
        holds(node)
            || matches!(
                document.linked(node).kind,
                EventKind::Start(Tag::Item { .. })
            ) && document
                .linked(node)
                .parent
                .and_then(|list| document.linked(list).next_sibling)
                .is_some_and(holds)
    }

    /// Whether flow child `node` and the flow siblings after it can be written, `node` at
    /// `position`, `depth` levels below the node being written.
    pub(super) fn writable<S: AsRef<str>>(
        &mut self,
        document: &Document<S>,
        node: NodeIndex,
        position: Position,
        depth: usize,
    ) -> bool {
        // Content nested too deeply is an error of its own.
        if !self.holds_html(document, node) || self.depth + depth > NESTING_DEPTH_LIMIT {
            return true;
        }
        if let Some(known) = self.plans.get(
            &self.local,
            node,
            key(document, node, position, self.other_line_spaces),
        ) {
            return known;
        }
        // The siblings after `node` are worked out first, last first, at each `Position::prev`
        // they can be given, as far as one is not known yet. Every sibling after one that is
        // known is known too, at every `prev`, as `fill` works them out together, so the answer
        // for a sibling is known when the one before it asks (`after_writable`), and the
        // recursion goes only into the nesting.
        let mut after = Vec::new();
        let mut current = node;
        while let Some(next) = next_flow(document, current) {
            let rest = Position::after(position, current, None);
            if self
                .plans
                .get(
                    &self.local,
                    next,
                    key(document, next, rest, self.other_line_spaces),
                )
                .is_some()
            {
                break;
            }
            after.push((current, next));
            current = next;
        }
        for &(before, next) in after.iter().rev() {
            self.fill(
                document,
                next,
                Position::after(position, before, None),
                depth,
            );
        }
        if position
            .before
            .is_some_and(|before| leaves_width(document, before))
        {
            self.fill(document, node, position, depth);
        } else {
            let result = self.writable_here(document, node, position, depth);
            self.plans.set(
                &self.local,
                node,
                key(document, node, position, self.other_line_spaces),
                result,
            );
        }
        self.plans
            .get(
                &self.local,
                node,
                key(document, node, position, self.other_line_spaces),
            )
            .expect("fill works out every prev")
    }

    /// Work out whether `node` can be written at `position`, with each `Position::prev` that
    /// the block before it can leave. A narrower item before leaves fewer spaces before a marker
    /// and less indentation for an HTML block, never more, so the answer is no for every width
    /// where it is no for none, and otherwise yes from the narrowest width that it is yes for.
    fn fill<S: AsRef<str>>(
        &mut self,
        document: &Document<S>,
        node: NodeIndex,
        position: Position,
        depth: usize,
    ) {
        let widths = position
            .before
            .filter(|&before| leaves_width(document, before))
            .map_or(0, |_| widths(document, node));
        let alone = Position {
            prev: None,
            ..position
        };
        // An item that needs no spaces before its marker is written the same after any width.
        let (none, free) = match document.linked(node).kind {
            EventKind::Start(Tag::Item { .. }) => {
                let marker = marker_width(item_number(document, node));
                let plan = self.item_choice(document, node, alone, marker, depth);
                (plan.is_some(), plan.is_some_and(|plan| plan.spaces == 0))
            }
            _ => (self.writable_here(document, node, alone, depth), false),
        };
        self.plans.set(
            &self.local,
            node,
            key(document, node, alone, self.other_line_spaces),
            none,
        );
        let mut result = free;
        for prev in 1..=widths {
            let position = Position {
                prev: Some(prev),
                ..position
            };
            if none && !result {
                result = self.writable_here(document, node, position, depth);
            }
            self.plans.set(
                &self.local,
                node,
                key(document, node, position, self.other_line_spaces),
                result,
            );
        }
    }

    /// Whether `node` can be written at `position`, with the siblings after it, whose answers are
    /// known.
    fn writable_here<S: AsRef<str>>(
        &mut self,
        document: &Document<S>,
        node: NodeIndex,
        position: Position,
        depth: usize,
    ) -> bool {
        if !self.holds_html(document, node) {
            return true;
        }
        match document.linked(node).kind {
            EventKind::Start(Tag::Item { .. }) => {
                let marker = marker_width(item_number(document, node));
                self.item_choice(document, node, position, marker, depth)
                    .is_some()
            }
            EventKind::Start(Tag::List { .. }) => match flow_children(document, node).next() {
                Some(item) => self.writable(document, item, position, depth + 1),
                None => self.after_writable(document, node, position, None, depth),
            },
            EventKind::Html { block: true, .. } => {
                self.html_spaces(document, node, position, self.other_line_spaces)
                    .is_some()
                    && self.after_writable(document, node, position, None, depth)
            }
            EventKind::Start(Tag::BlockQuote) => {
                self.quote_choice(document, node, position, depth + 1)
                    .is_some()
                    && self.after_writable(document, node, position, None, depth)
            }
            EventKind::Start(Tag::FootnoteDefinition {
                ref identifier,
                ref label,
            }) => {
                let label = label.as_ref().unwrap_or(identifier);
                let width = label.resolve(document.source()).unwrap().len() + 5;
                self.footnote_choice(document, node, position, width, depth + 1)
                    .is_some()
                    && self.after_writable(document, node, position, None, depth)
            }
            _ => self.after_writable(document, node, position, None, depth),
        }
    }

    /// Whether the flow siblings after `node`, which starts at `position` and, if it is or ends in
    /// an item, leaves that item's `width`, can be written.
    fn after_writable<S: AsRef<str>>(
        &mut self,
        document: &Document<S>,
        node: NodeIndex,
        position: Position,
        width: Option<usize>,
        depth: usize,
    ) -> bool {
        if self.serialization_root == Some(node) {
            return true;
        }
        let Some(next) = next_flow(document, node) else {
            return true;
        };
        let blank = || self.blank_between(document, node, next);
        let prev = self.left_width(document, node, width, blank);
        self.writable(document, next, Position::after(position, node, prev), depth)
    }

    /// The first plan under which item `node` at `position`, with a marker `marker` wide, can be
    /// written, with what its width reaches after it, or `None` where none can.
    pub(super) fn item_choice<S: AsRef<str>>(
        &mut self,
        document: &Document<S>,
        node: NodeIndex,
        position: Position,
        marker: usize,
        depth: usize,
    ) -> Option<ItemPlan> {
        let plans = self.item_plans(document, node, position, marker);
        let plan = plans
            .iter()
            .find(|&plan| self.item_writable(document, node, position, plan, marker, depth));
        plan
    }

    /// Whether item `node` at `position`, with a marker `marker` wide, can be written with `plan`,
    /// with the items and blocks after it that its width reaches.
    pub(super) fn item_writable<S: AsRef<str>>(
        &mut self,
        document: &Document<S>,
        node: NodeIndex,
        position: Position,
        plan: ItemPlan,
        marker: usize,
        depth: usize,
    ) -> bool {
        if let Some(first) = flow_children(document, node).next() {
            if !self.writable(document, first, plan.frame(position, marker), depth + 1) {
                return false;
            }
        }
        if self.serialization_root == Some(node) {
            return true;
        }
        // The last item's width reaches the blocks after its list.
        let after = match next_flow(document, node) {
            Some(_) => node,
            None => document.linked(node).parent.unwrap_or(node),
        };
        self.after_writable(document, after, position, Some(plan.width(marker)), depth)
    }

    /// The first plan that `choose` gives where the lines of HTML blocks after their first take
    /// no spaces before a `>` (`html_spaces`), and only where it gives none, the first where they
    /// take them: a plan without them is preferred, so that one that fits only with them is
    /// written at all, as `> 1.    <div>\n>\n>       \t<!-- x -->` is written with a padding of
    /// four, where a padding of one would fit only with three spaces before its other lines' `>`.
    /// Each search is bounded (`key`), so the second at most doubles the work. Only a container
    /// being written chooses so: a search inside another's keeps the plan that the search is for,
    /// and a container in it, written, chooses again, with what its plan reaches.
    pub(super) fn first_plan<T>(
        &mut self,
        mut choose: impl FnMut(&mut Self) -> Option<T>,
    ) -> Option<T> {
        debug_assert!(
            !self.other_line_spaces,
            "a container being written chooses its plan"
        );
        choose(self).or_else(|| {
            self.other_line_spaces = true;
            let plan = choose(self);
            self.other_line_spaces = false;
            plan
        })
    }

    /// The first plan, of the spaces before its `>` or a line of `>` alone, under which block
    /// quote `node` at `position` can be written, or `None` where none can.
    pub(super) fn quote_choice<S: AsRef<str>>(
        &mut self,
        document: &Document<S>,
        node: NodeIndex,
        position: Position,
        depth: usize,
    ) -> Option<QuotePlan> {
        let Some(first) = flow_children(document, node).next() else {
            return Some(QuotePlan::Spaces(0));
        };
        let most = State::marker_spaces(position, false);
        (0..=most)
            .map(QuotePlan::Spaces)
            .chain([QuotePlan::Alone])
            .find(|&plan| self.writable(document, first, plan.frame(position), depth))
    }

    /// Whether the first block of footnote definition `node` at `position`, with a label `width`
    /// wide, starts on the next line: the first of the label's line and the next under which the
    /// definition can be written, or `None` where neither can.
    pub(super) fn footnote_choice<S: AsRef<str>>(
        &mut self,
        document: &Document<S>,
        node: NodeIndex,
        position: Position,
        width: usize,
        depth: usize,
    ) -> Option<bool> {
        let Some(first) = flow_children(document, node).next() else {
            return Some(false);
        };
        [false, true].iter().copied().find(|&next_line| {
            self.writable(
                document,
                first,
                footnote_frame(position, width, next_line),
                depth,
            )
        })
    }

    /// Whether the first block of footnote definition `node`, written at `position` with a label
    /// `width` wide, starts on the next line (`footnote_choice`). Where neither line fits, one
    /// that starts with an HTML block starts on the next, and the block that does not fit is the
    /// error.
    pub(super) fn footnote_plan<S: AsRef<str>>(
        &mut self,
        document: &Document<S>,
        node: NodeIndex,
        position: Position,
        width: usize,
    ) -> bool {
        self.first_plan(|state| state.footnote_choice(document, node, position, width, 0))
            .unwrap_or_else(|| {
                flow_children(document, node).next().is_some_and(|first| {
                    matches!(
                        document.linked(first).kind,
                        EventKind::Html { block: true, .. }
                    )
                })
            })
    }

    /// Whether `left`, a list or item that ends in an empty item, and the flow sibling after it,
    /// `right`, are joined by a blank line, which ends the empty item, as `container_flow` joins
    /// them.
    fn blank_between<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        left: NodeIndex,
        right: NodeIndex,
    ) -> bool {
        let parent = document.linked(left).parent.unwrap();
        let spread = self.records_spread(document, parent);
        writes_blank_line(self.default_separator(document, left, right, parent, spread))
    }
}
