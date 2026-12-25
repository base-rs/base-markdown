// Released under the MIT License.
// Copyright, 2024, by Bnchi.
// Copyright, 2024-2025, by Titus Wormer.
// Copyright, 2026, by Samuel Williams.

//! State.
//!
//! JS equivalent: <https://github.com/syntax-tree/mdast-util-to-markdown/blob/fd6a508/lib/types.js#L195>.
use crate::block_parser::{indentation_width, HtmlBlockShape};
use crate::markdown::{
    attention::{self, Edge, Piece},
    construct_name::ConstructName,
    local::{slot, Local},
    util::{
        format_code_as_indented::format_code_as_indented,
        format_heading_as_setext::{format_heading_as_setext, heading_as_setext},
        format_link_as_auto_link::{
            encodes_before, ends_at_boundary, is_email, underscores, written_link, WrittenLink,
        },
        safe::{self, EscapeInfos},
    },
    LineWrapping, Options,
};
use crate::util::attention::{pairs, Run as AttentionRun};
use crate::util::char::{classify, Kind};
use crate::{
    bindings::{Lookup, Scratch},
    message::Message,
    stream::{EventKind, Tag, Target, Text},
    util::line_ending::{line_endings, trim_terminal_ending},
    AlignKind, Document, NodeId, NodeSyntax, ParseOptions, ReferenceKind,
};
use alloc::{string::String, vec::Vec};
use core::ops::Range;

pub struct Info<'a> {
    pub after: &'a str,
    before: Before<'a>,
    /// Where the text siblings written directly before this text start in the output.
    text_run: Option<usize>,
}

#[derive(Clone)]
enum Before<'a> {
    Literal(&'a str),
    /// Output, after the text that the construct the output belongs to was written after.
    Output(&'a str, core::ops::Range<usize>),
}

/// What `State::trial` keeps to put back.
#[derive(Clone, Copy)]
struct Trial {
    output: usize,
    unwritable: Option<NodeId>,
    label_end: Option<(usize, bool)>,
    definition_colon: Option<usize>,
    defer_literals: bool,
    depth: usize,
    stack: usize,
    open: [usize; 3],
    index_stack: (usize, Option<usize>),
    runs: usize,
    open_labels: usize,
    open_emails: usize,
}

/// The bindings of the tree that holds what is being written, the document when it is
/// attached, and of the subtree being written when it is not that whole tree: a reference is
/// written as one only when the definition it is bound to is the one it would read back bound to.
#[derive(Debug)]
struct WrittenBindings<'a> {
    tree: Lookup<'a>,
    written: Option<Lookup<'a>>,
}

pub struct State<'a> {
    pub output: String,
    pub(super) scratch: String,
    escapes: Vec<(usize, EscapeInfos)>,
    /// Positions of `<` that need an escape only before an email autolink.
    email_candidates: Vec<usize>,
    /// Positions that receive an escape, in order.
    applied: Vec<usize>,
    /// Output offsets of the escapes written before `<` that would start an email autolink.
    email_escapes: Vec<usize>,
    /// Where text in the phrasing of the scopes being written left an email autolink open, in
    /// order: the offset of each `<` it wrote as it is, which what is written after the text,
    /// such as code, attention or more text, could complete (`open_email`).
    open_emails: Vec<usize>,
    /// Output offsets that make GFM literal autolinks of the text being written.
    literal_markers: Vec<usize>,
    /// Whether the text being written leaves literal autolinks to its caller, which edits its
    /// start first.
    defer_literals: bool,
    /// By node (`Local`), what the plan of the scope being written chose for attention and the
    /// text next to it (`attention::plan`).
    attention_plan: Vec<attention::Choice>,
    /// The index of each node that the write keeps something for, by which it keeps it.
    pub(super) local: Local,
    /// The runs of attention written in the scopes being written, in order, which `check_runs`
    /// checks once their scope is written, kept only where `runs_as_planned` asks.
    runs: Vec<WrittenRun>,
    /// Where the phrasing of the scope being written starts in the output (`phrasing`).
    phrasing_start: usize,
    /// Whether the runs of attention written so far are the ones their plans chose, where they
    /// are checked (`check_runs`), as `runs_as_planned` asks.
    pub(super) runs_planned: Option<bool>,
    pub bullet_current: Option<char>,
    pub bullet_last_used: Option<char>,
    /// The bullets that each list of a run of adjacent lists can take, worked out at the run's
    /// first list, with the next to write last.
    pub(super) bullet_plan: Vec<(NodeId, u8)>,
    /// The lists being written whose items' code is fenced, as no bullet reads back with it
    /// indented.
    pub(super) fenced_lists: Vec<NodeId>,
    /// Lists of children that writing is done with, to collect children into without allocating
    /// (#304).
    child_lists: Vec<Vec<NodeId>>,
    /// The pieces and their nodes that planning attention is done with, to plan into without
    /// allocating (#304).
    planning: attention::Scratch,
    pub index_stack: Vec<usize>,
    pub options: &'a Options,
    /// The options of the document being written, which its output reads back under (contract
    /// 3.3): escapes and fallbacks follow the constructs they turn on.
    pub(super) parse: ParseOptions,
    pub stack: Vec<ConstructName>,
    /// How many of the constructs on `stack` are link text, table cells and ATX headings, which
    /// `spells_here` reads, kept by `enter` and `exit` so that it reads no stack.
    open: [usize; 3],
    pub serialization_root: Option<NodeId>,
    /// Whether the node being written is written as in its place (`markdown::check_in_place`),
    /// where its references bind by name, as in the tree that holds it, rather than as resources
    /// to what is outside it.
    pub(super) in_place: bool,
    /// The bindings of what is being written, built at the first reference written.
    bindings: Option<WrittenBindings<'a>>,
    /// The lookup of the tree that holds what is written, where the caller has one: a
    /// `Resolution`'s. Without one, a table of that tree is made on first use.
    pub(super) tree: Option<Lookup<'a>>,
    /// Room for a reference key that is not the label itself.
    key: Scratch,
    /// Where the phrasing of the paragraph, heading or table cell being written starts. A prefix
    /// added later, such as a list item's indent, puts it at the start of a line.
    pub(super) line_start: usize,
    /// The paragraph, heading or table cell whose phrasing starts at `line_start`, whose first
    /// line starts with a checkbox where it is a task item's paragraph (`block_checkbox`).
    line_block: Option<NodeId>,
    /// Where the block being written starts, while its phrasing is written, where
    /// `separate_html_start` judges its first line, whose line ending is written `&#xA;` once the
    /// block is written if a complete tag is alone on it (`starts_first_line`).
    pub(super) tag_line: Option<usize>,
    /// Where the last label written as a whole reference ends, and whether it is a footnote
    /// reference, such as `[^1]`, rather than a shortcut reference, such as `[r]`. Followed by
    /// `:`, such a label at the start of a paragraph can read as a definition's.
    pub(super) label_end: Option<(usize, bool)>,
    /// Where the `:` after a shortcut reference that starts the paragraph being written is, to
    /// be escaped if the paragraph would otherwise start with a definition.
    definition_colon: Option<usize>,
    /// Whether the flow child being written is code that needs a fence whatever the options, as
    /// from `fences_code`. Set before each flow child is written.
    fence_code: bool,
    /// Whether the flow child being written is a heading written ATX whatever the options, as
    /// `setext_heading` decides. Set before each flow child is written.
    pub(super) atx_heading: bool,
    /// Whether the flow child being written is a rule on the line after a paragraph or
    /// definition, which a `---` rule would underline as a setext heading, so `thematic_break`
    /// writes it with `*` (#236). Set before each flow child is written.
    pub(super) rule_after_text: bool,
    /// The block quotes that `blockquote` ends with a line of `>` alone, innermost last, as
    /// `quote_end_within` finds for the flow children being written. `container_flow` pushes one
    /// before it writes the child that holds it and truncates to what it found after.
    pub(super) quote_ends: Vec<NodeId>,
    /// Where the definition that the paragraph or setext heading being written follows across a
    /// single line ending starts, if it does, and whether it has no title. Without a title, a
    /// `"`, `'` or `(` starting the block could read back as the definition's title, and with or
    /// without one, a delimiter row starting the block could make the definition's last line a
    /// table's head. Set before each flow child is written.
    joined_definition: Option<(usize, bool)>,
    /// The innermost item `list_item` is writing, and its task marker, if any.
    pub(super) task_item: Option<(NodeId, Option<NodeId>)>,
    /// How many nodes are open, which is the depth of the next node written: the serialized node
    /// is at depth 0. See `NESTING_DEPTH_LIMIT`.
    pub(super) depth: usize,
    /// The first node written with a spelling that does not read back under the document's
    /// options, as no other does, which `to_markdown` returns as `unwritable-node` (contract 3.3).
    pub(super) unwritable: Option<NodeId>,
    /// Whether a container has been written with its first plan as no plan fits it (`plan.rs`),
    /// which holds only where a block in it or after it does not fit, which the line writer
    /// records in `unwritable`, so that the search and the writer cannot disagree unseen.
    pub(super) misfit: bool,
    /// Where the flow child being written starts. Set before each flow child is written, and
    /// read first by the child, as the children of a container overwrite it.
    pub(super) position: Position,
    /// Where the children of each open list, item, block quote and footnote definition start,
    /// innermost last. The root's start at column 0.
    pub(super) frames: Vec<Position>,
    /// The item written last, and the width of its content, which a later line indented that far
    /// would continue: an item or block quote written after it, at that line's start, has fewer
    /// spaces before its marker.
    pub(super) last_item: Option<(NodeId, usize)>,
    /// The lines of the block quotes being written that start an HTML block after their first,
    /// by where they are in the output, with the spaces to write before their `>` so that the
    /// block's first line starts at a column where it is no indented code, innermost last.
    pub(super) quote_lines: Vec<(usize, usize)>,
    /// Where the content of each block quote being written starts in the output, innermost
    /// last. A quote writes its `>` before each line of its content after the content, so a
    /// line's markers before the innermost quote's start are outside it, past a `>` not yet
    /// written, and are on no line of its content (`unordered_bullet`).
    pub(super) quote_starts: Vec<usize>,
    /// What the plan of containers' columns has worked out (`plan.rs`).
    pub(super) plans: super::plan::Plans,
    /// By node (`Local`), the shape of each HTML block asked for (`html_parts`).
    shapes: core::cell::RefCell<Vec<Option<Option<HtmlBlockShape>>>>,
    /// By node (`Local`), for each loose list asked about, the item written spread to show that
    /// it is loose, if any (`spread_to_show_loose`).
    loose_spreads: core::cell::RefCell<Vec<Option<Option<NodeId>>>>,
    /// By node (`Local`), whether it writes nothing, for each asked about (`writes_nothing`).
    silent: core::cell::RefCell<Vec<Option<bool>>>,
    /// Whether the nodes written may hold one that writes nothing (`may_write_nothing`), which
    /// only an edit or a built tree gives, so that the writer looks for them only then.
    pub(super) may_write_nothing: bool,
    /// For each list being written, whether one of its joins, or one of its items', is written
    /// as a blank line, and whether one that would be is not, as an HTML block of kinds 1–5 that
    /// no line closes before it would take it.
    pub(super) looseness: Vec<(bool, bool)>,
    /// The labels written as the text of shortcut and collapsed references in the phrasing of
    /// the block being written that may leave a code span, autolink or HTML open, which what is
    /// written after them in the block could close (`OpenLabel`), in order.
    pub(super) open_labels: Vec<OpenLabel>,
    /// What the rest of the block is written to keep from closing what `open_labels` leave open:
    /// the sizes of the backtick runs of their labels, each with the number of labels that hold
    /// one, which no code span is delimited with and no text writes, as text writes each backtick
    /// as a character reference, and the number of labels that hold a `<`, after which text writes
    /// each `>` as a character reference, and code that holds one is padded (`State::pads_code`).
    /// Each label is counted in once and out once, so keeping them takes time linear in the
    /// labels.
    guard_ticks: alloc::collections::BTreeMap<usize, usize>,
    guard_angle: usize,
    /// The smallest size that is no key of `guard_ticks`, which only grows as labels are counted
    /// in, until one is counted out.
    guard_free: usize,
}

/// A label written as the text of a shortcut or collapsed reference that may leave open a code
/// span, an autolink or HTML, as `[a`b]` leaves a backtick run, which a run of its size after it
/// in its block would close, taking the `]` and the link with it. The label reads back as the
/// text alone (`label_text`), as the source of a parsed reference shows, whose block wrote
/// nothing after it that closes one. So the rest of the block is written so that it closes none
/// (`State::guard_ticks`), and then checked for what still would (`State::close_labels`). A
/// backtick run that the label closes itself, as the code in ``[<b c="`a`]`` does, is left out,
/// as nothing after it closes it.
pub(super) struct OpenLabel {
    /// The reference.
    pub(super) node: NodeId,
    /// Where the label starts and ends in the output, and where the reference ends, after its
    /// `]` or `][]`.
    pub(super) start: usize,
    pub(super) text_end: usize,
    pub(super) end: usize,
    /// The sizes of the backtick runs that it leaves open, sorted (`label_text::open_ticks`),
    /// and whether it holds a `<`.
    pub(super) ticks: Vec<usize>,
    pub(super) angle: bool,
}

/// Where a flow child starts: the absolute columns of its content on its first line and on its
/// other lines, as the prefixes of the containers it is in reach them, and what is before it on
/// its first line. The writer and its plan (`plan.rs`) derive each child's from its container's
/// the same way, and a block's fit depends on its columns only by their remainder mod 4.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Position {
    pub(super) first: usize,
    pub(super) rest: usize,
    pub(super) after: After,
    /// The flow child before it, or for the first item of a list, the one before the list.
    pub(super) before: Option<NodeId>,
    /// The width of the item that `before` is or ends in, which a line indented that far would
    /// continue, or `None` where there is none, or it is empty and a blank line ended it.
    pub(super) prev: Option<usize>,
    /// Whether its first line can take up to three spaces before the `>` of the block quote it
    /// is in, as a line of a block quote other than its first can.
    pub(super) shift: bool,
    /// Whether a block quote holds it, so that its other lines can take those spaces.
    pub(super) quoted: bool,
}

impl Position {
    /// Where the flow child after `before`, which starts at `position`, starts, where `prev` is
    /// what `before` leaves for it.
    pub(super) fn after(position: Position, before: NodeId, prev: Option<usize>) -> Self {
        Position {
            first: position.rest,
            rest: position.rest,
            after: After::Line,
            before: Some(before),
            prev,
            shift: position.quoted,
            quoted: position.quoted,
        }
    }
}

/// What a flow child follows on its first line.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum After {
    /// The start of a line, or a block quote's marker, after which spaces before a marker are
    /// indentation.
    #[default]
    Line,
    /// An item's marker, whose padding would take spaces before a marker as more padding, which
    /// widens the item.
    Marker,
    /// A footnote definition's label, which takes every space after it, so spaces before an
    /// item's marker would not count towards its width.
    Label,
}

impl<'a> Info<'a> {
    pub fn new(before: &'a str, after: &'a str) -> Self {
        Self {
            before: Before::Literal(before),
            after,
            text_run: None,
        }
    }
    pub fn at(start: usize, end: usize, after: &'a str) -> Self {
        Self {
            before: Before::Output("", start..end),
            after,
            text_run: None,
        }
    }
    /// The text before, in two parts that are read as one.
    pub fn before<'o>(&'o self, output: &'o str) -> [&'o str; 2] {
        match &self.before {
            Before::Literal(value) => ["", value],
            Before::Output(lead, range) => [lead, &output[range.clone()]],
        }
    }
}

impl<'a> State<'a> {
    /// Whether `parent`, if it is a list or item, records a blank line between its blocks. An
    /// item's spread is read from its syntax, which scans its blocks, so it is read once for all
    /// its joins (#161). An item of a tight list records one only where a block takes in the blank
    /// line, as an HTML block of kinds 1–5 that no line closes does, which its joins then do not
    /// write, as a blank line between its blocks would make the list loose (#287). Other parents
    /// give `false`, which their joins do not read.
    pub(super) fn records_spread<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        parent: NodeId,
    ) -> bool {
        match document.node(parent).unwrap().kind {
            EventKind::Start(Tag::List { tight, .. }) => !tight,
            EventKind::Start(Tag::Item { .. }) => {
                self.item_spread(document, parent) && !in_tight_list(document, parent)
            }
            _ => false,
        }
    }

    /// Whether `item` is an item of a loose list that is written with a blank line between each of
    /// its blocks, whatever spread it records.
    ///
    /// An item with a paragraph or definition, which is read from a paragraph's text, directly
    /// followed by a list that cannot interrupt a paragraph,
    /// one that starts with an empty item or is ordered and starts at a number other than 1, needs
    /// a blank line between them, or the list would read back as text in the paragraph or, after
    /// `-`, as a setext heading. When the join would otherwise be a single line ending, the item is
    /// written spread: that blank line makes it read back spread, so each of its other joins that
    /// would be a single line ending is written as a blank line too, which the list being loose
    /// already renders.
    ///
    /// Any other blank line between two of its blocks, such as one between two paragraphs or one
    /// that `needs_blank_line` asks for, as between two block quotes or after an HTML block that
    /// ends only at a blank line, makes it read back spread too, and an item that
    /// records spread is written with a blank line between each of its blocks, so it is written
    /// spread now. So does a block before its last that ends in a blank line that an HTML block of
    /// kinds 1–5 took in (`ends_in_blank_line`), which the parser records as the item's spread, as
    /// it makes the list loose (#285): `- <pre>\n  -\n      <!--\n    \n  z`, its spread lost by an
    /// edit, is written with a blank line before the list, as it reads back spread.
    ///
    /// A loose list shows that it is loose by a blank line between two of its items, which each
    /// item but the last that ends in an HTML block that takes the blank line after it
    /// (`takes_blank_line`) cannot write, or between two blocks of an item. Where no join does,
    /// as for the only item of a loose list, the first item of two blocks or more is written
    /// spread (`spread_to_show_loose`): `1. <pre>\n2. >     a\n   >\n   b`, made loose by an edit,
    /// is written with a blank line before `b`. An item written alone is written without its list,
    /// so it is not written spread to show the list loose: only its own joins can show it.
    ///
    /// `spread` is what `records_spread` gives for `item`.
    pub(super) fn spreads_item<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        item: NodeId,
        spread: bool,
    ) -> bool {
        let node = document.node(item).unwrap();
        if !matches!(node.kind, EventKind::Start(Tag::Item { .. })) {
            return false;
        }
        let Some(list) = node.parent() else {
            return false;
        };
        if !matches!(
            document.node(list).unwrap().kind,
            EventKind::Start(Tag::List { tight: false, .. })
        ) {
            return false;
        }
        let (shows, joined, _) = self.item_joins(document, item, spread);
        // An item written alone (`to_markdown_node`) is written without its list, whose
        // looseness is the list's to show, so it is spread only where its own joins show it, and
        // the write reads no other item of its list (`design/linear-time.md`, #594).
        shows
            || joined
                && self.serialization_root != Some(item)
                && self.spread_to_show_loose(document, list) == Some(item)
    }

    /// Whether item `item`, of a loose list, is written with a blank line between two of its
    /// blocks by the rules of `spreads_item` before the last, whether it has two blocks or more,
    /// and whether written spread it would have such a blank line: a join after a block that takes
    /// the blank line after it (`takes_blank_line`), a definition's continuation line, or a join
    /// before a definition that would read as a footnote definition's, written as its continuation
    /// line, is no blank line whatever the item records, so an item whose joins are all such joins
    /// cannot show its list loose; each is asked of `join` as the item would be written spread.
    /// `spread` is what `records_spread` gives for it.
    fn item_joins<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        item: NodeId,
        spread: bool,
    ) -> (bool, bool, bool) {
        let mut joined = false;
        let mut showable = false;
        // How the item's definitions would be joined, written spread, once a join asks.
        let mut tight = None;
        let mut left = None;
        for right in flow_children(document, item) {
            if let Some(left) = left {
                let apart = matches!(
                    document.node(left).unwrap().kind,
                    EventKind::Start(Tag::Paragraph { .. }) | EventKind::Definition { .. }
                ) && !list_interrupts_paragraph(document, right);
                let written =
                    writes_blank_line(self.default_separator(document, left, right, item, spread));
                if apart || written || self.ends_in_blank_line(document, left) {
                    return (true, true, true);
                }
                joined = true;
                if !showable {
                    let tight =
                        *tight.get_or_insert_with(|| self.tight_definitions(document, item, true));
                    showable =
                        writes_blank_line(self.join(document, item, left, right, true, tight));
                }
            }
            left = Some(right);
        }
        (false, joined, showable)
    }

    /// Whether item `item` is written with a blank line between two of its blocks, which it reads
    /// back recording as spread: the spread that `Document::normalize` records, and that
    /// `IndentOptions::Mixed` pads by, so that a second write gives the same output. Only an item
    /// of a loose list is: one written spread (`records_spread`, `spreads_item`) where one of its
    /// joins is a blank line, as one after an HTML block that takes the blank line is not (#273),
    /// or where one of its blocks before the last ends in a blank line that an HTML block of kinds
    /// 1–5 took in (`ends_in_blank_line`), which the parser counts as one (#285). One that records
    /// spread but none of whose joins can show it reads back recording none, and so does an item
    /// of fewer than two blocks or of a tight list.
    pub(super) fn written_spread<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        item: NodeId,
    ) -> bool {
        // Most items hold one block, which no join follows, so that is looked at first.
        if !matches!(
            document.node(item).unwrap().kind,
            EventKind::Start(Tag::Item { .. })
        ) || flow_children(document, item).nth(1).is_none()
            || in_tight_list(document, item)
        {
            return false;
        }
        let (records, spread, tight_definitions) = self.joins(document, item);
        let spread = records || spread;
        let mut left = None;
        flow_children(document, item).any(|right| {
            let shown = left.is_some_and(|left| {
                self.ends_in_blank_line(document, left)
                    || writes_blank_line(self.join(
                        document,
                        item,
                        left,
                        right,
                        spread,
                        tight_definitions,
                    ))
            });
            left = Some(right);
            shown
        })
    }

    /// The item of loose list `list` that is written spread to show that the list is loose, where
    /// no join between its items can, as each item but the last ends in an HTML block that takes
    /// the blank line after it, and no item is written spread otherwise: the first with a join that
    /// is written as a blank line when it is spread, whatever its syntax records, so an item that
    /// records no spread shows it as well as one that records it; or, where no item has
    /// one, the first with two blocks or more, which cannot show it, so the list has no spelling.
    /// The items of a list are looked at once, so this takes time linear in the list.
    fn spread_to_show_loose<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        list: NodeId,
    ) -> Option<NodeId> {
        let known = self
            .local
            .get(list)
            .and_then(|at| self.loose_spreads.borrow().get(at).copied());
        if let Some(Some(item)) = known {
            return item;
        }
        let mut items = flow_children(document, list).peekable();
        let mut chosen = None;
        // The first item of two blocks or more, where none can show the list loose.
        let mut fallback = None;
        let mut shown = false;
        while let Some(item) = items.next() {
            if items.peek().is_some()
                && (!self.takes_blank_line(document, item)
                    || self.ends_in_blank_line(document, item))
            {
                shown = true;
                break;
            }
            let (shows, joined, showable) =
                self.item_joins(document, item, self.records_spread(document, item));
            // A block of the item but its last that ends in a blank line shows the list loose
            // as one after it would (`ends_in_blank_line`).
            let mut blocks = flow_children(document, item).peekable();
            while let Some(block) = blocks.next() {
                shown |= blocks.peek().is_some() && self.ends_in_blank_line(document, block);
            }
            shown |= shows;
            if showable && chosen.is_none() {
                chosen = Some(item);
            }
            if joined && fallback.is_none() {
                fallback = Some(item);
            }
        }
        let chosen = chosen.or(fallback).filter(|_| !shown);
        *slot(&mut self.loose_spreads.borrow_mut(), self.local.index(list)) = Some(chosen);
        chosen
    }

    /// Whether `id` is a definition whose label starts with `^`, and holds no whitespace, which
    /// reads back as a footnote definition where the options read those.
    pub(super) fn caret_definition<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        id: NodeId,
    ) -> bool {
        matches!(
            &document.node(id).unwrap().kind,
            EventKind::Definition { label, .. }
                if crate::block_parser::caret_definition_label(
                    label.resolve(document.source()).unwrap(),
                    &self.parse,
                )
        )
    }

    pub fn container_flow<S: AsRef<str>>(
        &mut self,
        document: &Document<S>,
        parent: NodeId,
    ) -> Result<(), Message> {
        let mut children = flow_children(document, parent).peekable();
        let (records_spread, spread, tight_definitions) = self.joins(document, parent);
        self.index_stack.push(0);
        let mut before = None;
        // Whether the join before the child is a blank line, which ends an empty item.
        let mut blank = false;
        for index in 0.. {
            let Some(child) = children.next() else { break };
            *self.index_stack.last_mut().unwrap() = index;
            if !matches!(
                document.node(child).unwrap().kind,
                EventKind::Start(Tag::List { .. })
            ) {
                self.bullet_last_used = None;
            }
            // Only code reads the flag, and only code walks into the block before it. The joins are
            // blank lines when the item records spread or is written spread.
            self.fence_code =
                matches!(
                    document.node(child).unwrap().kind,
                    EventKind::CodeBlock { .. }
                ) && self.fences(document, parent, before, child, records_spread || spread);
            self.atx_heading = matches!(
                document.node(child).unwrap().kind,
                EventKind::Start(Tag::Heading(_))
            ) && !self.setext_heading(document, parent, before, child);
            self.rule_after_text = matches!(document.node(child).unwrap().kind, EventKind::Rule)
                && before.is_some_and(|before| {
                    matches!(
                        document.node(before).unwrap().kind,
                        EventKind::Start(Tag::Paragraph { .. }) | EventKind::Definition { .. }
                    )
                })
                && !self.output.ends_with("\n\n");
            // A definition whose label starts with `^` reads back as a footnote definition at the
            // start of a line, so it is written only as a continuation line of the definition
            // before it, indented so it starts no footnote definition (#208).
            if self.caret_definition(document, child)
                && !before.is_some_and(|before| is_definition(document, before))
            {
                self.no_spelling_of(child);
            }
            let start = self.output.len();
            let frame = self.frames.last().copied().unwrap_or_default();
            // The first child starts on its container's first line, after what is before it there,
            // and the first item of a list where the list does.
            self.position = match before {
                None => frame,
                Some(before) => {
                    let width = self.last_item.map(|(_, width)| width);
                    Position::after(frame, before, left_width(document, before, width, blank))
                }
            };
            let quote_ends = self.quote_ends.len();
            if let Some(quote) = children.peek().and_then(|&next| {
                self.quote_end_within(document, parent, child, next, records_spread || spread)
            }) {
                self.quote_ends.push(quote);
            }
            let written = self.write_node(document, child, &Info::new("\n", "\n"));
            self.quote_ends.truncate(quote_ends);
            written?;
            self.joined_definition = None;
            if let Some(&next) = children.peek() {
                // An HTML block of kinds 1–5 that its last line does not close, or of kind 6 or 7
                // ending in one that continues it, takes the blocks after it, which
                // `Document::normalize` closes for that (#191). Under `html_block_blank_lines`,
                // one of kind 6 or 7 continues over the blank line before an HTML block of kind 6
                // or 7, which the parser so never gives after it in its container: a block of
                // kinds 1–5 written there, with less than four columns of indentation, as its
                // columns allow it, starts its own (`continues_html`).
                if let Some(shape) = self.shape(document, child) {
                    if shape.unclosed
                        || self.continues_over_blank_lines(shape)
                            && self
                                .shape(document, next)
                                .is_some_and(|next| next.starts_blank_terminated())
                    {
                        self.no_spelling_of(child);
                    }
                }
                let separator = self.join(
                    document,
                    parent,
                    child,
                    next,
                    records_spread || spread,
                    tight_definitions,
                );
                self.output.push_str(separator);
                blank = writes_blank_line(separator);
                // A blank line that an HTML block of kinds 1–5 that no line closes would take at
                // the end of an item or nested list does not show the list loose
                // (`takes_blank_line`), nor does one that a paragraph or setext heading that
                // continues a definition cannot have before it (`continues_definition`), but one
                // that it has taken does (`ends_in_blank_line`), which a tight list then cannot be
                // written with.
                if in_list(document, parent) {
                    let taken = self.ends_in_blank_line(document, child);
                    let shown = writes_blank_line(separator) || taken;
                    let lost = !shown
                        && (records_spread || spread)
                        && (self.takes_blank_line(document, child)
                            || self.continues_definition(document, parent, child, next));
                    if let Some(looseness) = self.looseness.last_mut() {
                        looseness.0 |= shown;
                        looseness.1 |= lost;
                    }
                    let list = match document.node(parent).unwrap().kind {
                        EventKind::Start(Tag::Item { .. }) => {
                            document.node(parent).unwrap().parent()
                        }
                        _ => Some(parent),
                    };
                    if taken
                        && list.is_some_and(|list| {
                            matches!(
                                document.node(list).unwrap().kind,
                                EventKind::Start(Tag::List { tight: true, .. })
                            )
                        })
                    {
                        self.no_spelling_of(child);
                    }
                }
                // A list whose first item starts with a blank line before an HTML block with
                // indentation (`item_starts_blank`) cannot interrupt a paragraph, which
                // `Document::normalize` leaves, unlike an empty one.
                if matches!(
                    document.node(child).unwrap().kind,
                    EventKind::Start(Tag::Paragraph { .. }) | EventKind::Definition { .. }
                ) && !writes_blank_line(separator)
                    && matches!(
                        document.node(next).unwrap().kind,
                        EventKind::Start(Tag::List { .. })
                    )
                    && flow_children(document, next).next().is_some_and(|item| {
                        item_starts_blank(document, item)
                            && flow_children(document, item).next().is_some()
                    })
                {
                    self.no_spelling_of(next);
                }
                if let EventKind::Definition { title, .. } = &document.node(child).unwrap().kind {
                    let joined = separator == "\n"
                        && match document.node(next).unwrap().kind {
                            EventKind::Start(Tag::Paragraph { .. }) => true,
                            EventKind::Start(Tag::Heading(_)) => {
                                self.setext_heading(document, parent, Some(child), next)
                            }
                            _ => false,
                        };
                    self.joined_definition = joined.then_some((start, title.is_none()));
                }
            }
            before = Some(child);
        }
        self.index_stack.pop();
        Ok(())
    }

    /// Whether adjacent definitions in `parent`, whose joins are blank lines where `spread`, are
    /// joined by a line ending. With `tight_definitions`, they are, and other blocks are joined as
    /// without it. In an item written spread, a blank line between its other blocks shows its
    /// spread; where none is, as where its only blocks are definitions, or where the others are
    /// joined by a line ending, as after an HTML block that would take a blank line, its
    /// definitions are joined by blank lines, which show it (#423).
    pub(super) fn tight_definitions<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        parent: NodeId,
        spread: bool,
    ) -> bool {
        if !self.options.tight_definitions || !spread {
            return self.options.tight_definitions;
        }
        let mut left = None;
        flow_children(document, parent).any(|right| {
            let shown = left.is_some_and(|left| {
                writes_blank_line(self.join(document, parent, left, right, spread, true))
            });
            left = Some(right);
            shown
        })
    }

    /// How the flow children of `parent` are joined: whether it records spread, whether it is
    /// written spread besides, and whether adjacent definitions are joined by a line ending.
    pub(super) fn joins<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        parent: NodeId,
    ) -> (bool, bool, bool) {
        let records = self.records_spread(document, parent);
        let spread = self.spreads_item(document, parent, records);
        let tight_definitions = self.tight_definitions(document, parent, records || spread);
        (records, spread, tight_definitions)
    }

    /// The join that `container_flow` writes between flow children `child` and `next` of
    /// `parent` (`joins`, `join`).
    pub(super) fn flow_join<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        parent: NodeId,
        child: NodeId,
        next: NodeId,
    ) -> &'static str {
        let (records, spread, tight_definitions) = self.joins(document, parent);
        self.join(
            document,
            parent,
            child,
            next,
            records || spread,
            tight_definitions,
        )
    }

    /// The join between flow children `child` and `next` of `parent`, where its
    /// joins are blank lines when `spread`, and adjacent definitions are joined by a line ending
    /// when `tight_definitions` (`tight_definitions`).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn join<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        parent: NodeId,
        child: NodeId,
        next: NodeId,
        spread: bool,
        tight_definitions: bool,
    ) -> &'static str {
        if self.caret_definition(document, next) && is_definition(document, child) {
            "\n    "
        } else if tight_definitions
            && is_definition(document, child)
            && is_definition(document, next)
        {
            "\n"
        } else {
            // In an item written spread, each of these joins is a blank line.
            self.default_separator(document, child, next, parent, spread)
        }
    }

    pub fn container_phrasing<S: AsRef<str>>(
        &mut self,
        document: &Document<S>,
        parent: NodeId,
        info: &Info,
    ) -> Result<(), Message> {
        let start = self.output.len();
        let kind = &document.node(parent).unwrap().kind;
        if matches!(
            kind,
            EventKind::Start(Tag::Paragraph { .. } | Tag::Heading(_) | Tag::TableCell)
        ) {
            self.line_start = start;
            self.line_block = Some(parent);
        }
        // Phrasing directly in the document is written as a paragraph. Link text is not a block.
        let block = matches!(
            kind,
            EventKind::Start(Tag::Paragraph { .. } | Tag::Heading(_) | Tag::Document { .. })
        );
        let children = self.written_children(document, parent);
        let result = self.phrasing_in(document, &children, block, info);
        self.done_with(children);
        result
    }

    /// The phrasing children of `parent` that write something, collected into a list that
    /// `done_with` takes back: what writes nothing (`writes_nothing`) is left out, so that the
    /// plan, the peek at what a child is written before (`after_child`) and the write see the
    /// children written on either side of it next to each other. They are looked for only where
    /// the nodes written may hold one (`may_write_nothing`), as no parsed tree does.
    #[inline]
    fn written_children<S: AsRef<str>>(
        &mut self,
        document: &Document<S>,
        parent: NodeId,
    ) -> Vec<NodeId> {
        let mut children = self.child_lists.pop().unwrap_or_default();
        if self.may_write_nothing {
            self.extend_written(document, parent, &mut children);
        } else {
            children.extend(flow_children(document, parent));
        }
        children
    }

    /// Add to `children` those of `parent` that write something (`written_children`).
    #[inline(never)]
    fn extend_written<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        parent: NodeId,
        children: &mut Vec<NodeId>,
    ) {
        children.extend(flow_children(document, parent).filter(|&child| {
            match &document.node(child).unwrap().kind {
                EventKind::Text(value)
                | EventKind::Html {
                    value,
                    block: false,
                } => !empty_value(value),
                EventKind::Start(Tag::Emphasis | Tag::Strong | Tag::Delete) => {
                    !self.attention_writes_nothing(document, child, 0)
                }
                _ => true,
            }
        }));
    }

    /// The nearest of phrasing node `from` and the siblings after it, or before it where `back`,
    /// that writes something. A link written on its own is judged by siblings outside the nodes
    /// written, which `may_write_nothing` does not cover, so each is asked (`writes_nothing`).
    /// Writing the whole document, the flag covers them: it is found over every node of the
    /// attached tree (`write`), every sibling of which is one, so where it is off, no sibling
    /// writes nothing and `from` is the nearest, as for every parsed or normalized tree.
    pub(super) fn nearest_written<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        from: Option<NodeId>,
        back: bool,
    ) -> Option<NodeId> {
        if !self.may_write_nothing && self.serialization_root == Some(document.root()) {
            return from;
        }
        core::iter::successors(from, |&id| {
            if back {
                document.previous_sibling(id)
            } else {
                document.node(id).unwrap().next_sibling()
            }
        })
        .find(|&id| !self.writes_nothing(document, id))
    }

    /// Whether phrasing node `id` writes nothing, as the tree says without writing it: empty text,
    /// inline HTML without a value, and attention whose children all write nothing, as attention
    /// without children does, which a normalized tree has none of. A leaf is judged by its value;
    /// attention whose first child writes something, as nearly all does, by that child, and other
    /// attention once in a write, as it is kept by node, so finding them takes time linear in the
    /// nodes asked about. Attention nested deeper than the writer writes is taken to write
    /// something, as the writer refuses it.
    #[inline]
    pub(super) fn writes_nothing<S: AsRef<str>>(&self, document: &Document<S>, id: NodeId) -> bool {
        self.writes_nothing_at(document, id, 0)
    }

    #[inline]
    fn writes_nothing_at<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        id: NodeId,
        depth: usize,
    ) -> bool {
        match &document.node(id).unwrap().kind {
            EventKind::Text(value)
            | EventKind::Html {
                value,
                block: false,
            } => empty_value(value),
            EventKind::Start(Tag::Emphasis | Tag::Strong | Tag::Delete)
                if depth < NESTING_DEPTH_LIMIT =>
            {
                self.attention_writes_nothing(document, id, depth)
            }
            _ => false,
        }
    }

    /// Whether attention `id`, at `depth`, writes nothing (`writes_nothing`): not where its first
    /// child is a leaf that writes something, as nearly always.
    #[inline]
    fn attention_writes_nothing<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        id: NodeId,
        depth: usize,
    ) -> bool {
        let Some(first) = document.node(id).unwrap().first_child() else {
            return true;
        };
        if !is_attention(document, first) && !self.writes_nothing_at(document, first, depth + 1) {
            return false;
        }
        self.attention_children_write_nothing(document, id, depth)
    }

    /// Whether the children of attention `id`, at `depth`, all write nothing, kept by node.
    #[inline(never)]
    fn attention_children_write_nothing<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        id: NodeId,
        depth: usize,
    ) -> bool {
        let at = self.local.index(id);
        if let Some(known) = self.silent.borrow().get(at).copied().flatten() {
            return known;
        }
        let silent = flow_children(document, id)
            .all(|child| self.writes_nothing_at(document, child, depth + 1));
        *slot(&mut self.silent.borrow_mut(), at) = Some(silent);
        silent
    }

    /// Take back a list of `children`, to collect others into.
    fn done_with(&mut self, mut children: Vec<NodeId>) {
        children.clear();
        self.child_lists.push(children);
    }

    /// Write phrasing node `id` on its own (`to_markdown_node`), as the content of an inline
    /// document that holds only it, so that it is escaped as a paragraph's content is.
    /// Attention is written by `write_node`, which writes it so too.
    pub fn phrasing_root<S: AsRef<str>>(
        &mut self,
        document: &Document<S>,
        id: NodeId,
        info: &Info,
    ) -> Result<String, Message> {
        if is_attention(document, id) {
            return self.handle(document, id, info);
        }
        self.inline_content(document, id, info)?;
        Ok(core::mem::take(&mut self.output))
    }

    /// Write phrasing node `id` as the content of an inline document that holds only it.
    fn inline_content<S: AsRef<str>>(
        &mut self,
        document: &Document<S>,
        id: NodeId,
        info: &Info,
    ) -> Result<(), Message> {
        self.enter(ConstructName::Phrasing);
        let written = self.phrasing_in(document, &[id], true, info);
        self.exit();
        self.inline_document_end(document, [id]);
        written
    }

    /// Record as having no spelling a hard break that ends the phrasing `children` of an inline
    /// document. The document is written as a paragraph's content, and a paragraph ends in no hard
    /// break, so it would read back as text `\`; normalizing removes one there, as at the end of a
    /// paragraph (#461). A soft break at its edges is written `&#xA;`, or a space under
    /// `LineWrapping::Unwrap`, which reads back as text that holds it, which contract 3.3 compares
    /// as the break, and a hard break that starts it reads back as it is.
    fn inline_document_end<S: AsRef<str>>(
        &mut self,
        document: &Document<S>,
        children: impl IntoIterator<Item = NodeId>,
    ) {
        if let Some(last) = children
            .into_iter()
            .last()
            .filter(|&last| matches!(document.node(last).unwrap().kind, EventKind::HardBreak))
        {
            self.no_spelling_of(last);
        }
    }

    /// Write phrasing `children`, as the content of a block if `block`.
    fn phrasing_in<S: AsRef<str>>(
        &mut self,
        document: &Document<S>,
        children: &[NodeId],
        block: bool,
        info: &Info,
    ) -> Result<(), Message> {
        let start = self.output.len();
        let joined_definition = if block {
            self.joined_definition.take()
        } else {
            None
        };
        if block {
            self.definition_colon = None;
            // A reference ends no label of an earlier block that the block's own phrasing
            // reads, and `indent_lines` moves earlier blocks without it.
            self.label_end = None;
        }
        let open_labels = self.open_labels.len();
        // Where `separate_html_start` is called below, as the line ending after a tag is written
        // `&#xA;` only there.
        let tag_line = (block && joined_definition.is_none())
            .then(|| self.starts_first_line(document, children))
            .flatten()
            .map(|_| start);
        let outer_tag_line = core::mem::replace(&mut self.tag_line, tag_line);
        let written = self.phrasing(document, children, info);
        self.tag_line = outer_tag_line;
        // The phrasing of a block ends here, and with it what a label it holds left open could
        // take, but for link text, which its block goes on after.
        if !self
            .stack
            .iter()
            .any(|name| matches!(name, ConstructName::Label | ConstructName::ImageLabel))
        {
            self.close_labels(open_labels);
        }
        written?;
        if block {
            if let Some(colon) = self.definition_colon.take() {
                if crate::block_parser::starts_definition(&self.output[start..]) {
                    self.escape_at(colon);
                }
            }
            // Escaped, the character reads back as text that starts the block (#173).
            if let Some((definition, true)) = joined_definition {
                if self.output[start..].starts_with(['"', '\'', '('])
                    && crate::block_parser::definition_has_title(&self.output[definition..])
                {
                    self.escape_at(start);
                }
            }
            if !self.stack.contains(&ConstructName::HeadingAtx) {
                if let Some(first) = self.starts_first_line(document, children) {
                    // Link text can hold the `]:` that makes the block start with a definition,
                    // or a footnote definition, which no escape keeps from it in code or inline
                    // HTML, as in ``[`]:x`](u)``, a `]` in text being escaped already, so the
                    // link has no spelling there (#493).
                    if matches!(
                        document.node(first).unwrap().kind,
                        EventKind::Start(Tag::Link(_))
                    ) && self.output[start..].starts_with('[')
                        && (crate::block_parser::starts_definition(&self.output[start..])
                            || self.parse.footnote
                                && crate::block_parser::starts_footnote_definition(
                                    &self.output.as_bytes()[start..],
                                ))
                    {
                        self.no_spelling_of(first);
                    }
                    if joined_definition.is_some() && self.starts_html_block(start) {
                        // Indented, the line continues the definition's paragraph (#193).
                        self.splice(start..start, "    ");
                    } else {
                        self.separate_html_start(document, first, start);
                        // Read where a block starts, a first line that starts an HTML block
                        // reads back as one, so the block has no spelling here, but on the line
                        // after a definition (#193, #296).
                        if self.starts_html_block(start) {
                            self.no_spelling_of(first);
                        }
                    }
                }
                self.escape_delimiter_rows(
                    document,
                    start,
                    joined_definition.map(|(definition, _)| definition),
                    self.line_block,
                );
            }
        }
        Ok(())
    }

    /// Set up the write of flow child `node` as its container writes it, after what comes before
    /// it, so that writing it alone finds the spelling it has in its place (`markdown::write`): a
    /// task item's paragraph follows its checkbox, and a paragraph or setext heading that the
    /// definition before it joins with a line ending follows that definition, which is written
    /// first, as `container_flow` writes them. Only these change how a block of phrasing starts
    /// with what comes before it; the rest of its place joins it with a blank line.
    pub(super) fn enter_place<S: AsRef<str>>(
        &mut self,
        document: &Document<S>,
        node: NodeId,
        info: &Info,
    ) {
        let parent = document.node(node).unwrap().parent();
        let task = parent.and_then(|item| super::handle::item_task(document, item));
        if task.is_some_and(|(first, _)| first == node) {
            self.task_item = parent.map(|item| (item, Some(node)));
        }
        let Some((parent, before)) = definition_before(document, node) else {
            return;
        };
        // A paragraph, or a heading the writer writes setext, as a cell follows no definition.
        let joined = self.flow_join(document, parent, before, node) == "\n"
            && (matches!(
                document.node(node).unwrap().kind,
                EventKind::Start(Tag::Paragraph { .. })
            ) || self.setext_heading(document, parent, Some(before), node));
        if joined {
            let EventKind::Definition { title, .. } = &document.node(before).unwrap().kind else {
                unreachable!("the block follows a definition");
            };
            // The definition's own spelling is its place's, which the block does not change, and
            // a write of it fails only where the options are invalid, which the block's then
            // returns.
            let unwritable = self.unwritable;
            let start = self.output.len();
            let _ = self.write_node(document, before, info);
            self.unwritable = unwritable;
            self.output.push('\n');
            self.joined_definition = Some((start, title.is_none()));
        }
    }

    /// Whether flow child `node`, a paragraph or setext heading, continues the definition before
    /// it on the line after it in an item written spread, which hides a blank line that would
    /// show the item's list loose (`container_flow`).
    pub(super) fn continues_spread_definition<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        node: NodeId,
    ) -> bool {
        let Some((parent, before)) = definition_before(document, node) else {
            return false;
        };
        let (records, spread, _) = self.joins(document, parent);
        in_list(document, parent)
            && (records || spread)
            && self.continues_definition(document, parent, before, node)
    }

    /// Whether the block written at `output[start..]` starts an HTML block on its first line, as
    /// read where a block starts.
    fn starts_html_block(&self, start: usize) -> bool {
        crate::block_parser::starts_html_block(&self.output.as_bytes()[start..], &self.parse)
    }

    /// The first of `children`, the phrasing of a block, where it starts the block's first line: in
    /// a task item's paragraph, the checkbox is written before it. Both `separate_html_start` and
    /// the `www.` literals it would keep from starting (`tag_line`) judge the line from it, so that
    /// the two agree (#531).
    fn starts_first_line<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        children: &[NodeId],
    ) -> Option<NodeId> {
        children.first().copied().filter(|&first| {
            !document
                .node(first)
                .unwrap()
                .parent()
                .is_some_and(|parent| self.is_task_paragraph(document, parent))
        })
    }

    /// Write the line ending after inline HTML that starts the block written at `output[start..]`
    /// as a character reference if the block would otherwise start with an HTML block: a complete
    /// tag alone on its first line starts one (#146). The indentation written after it, before
    /// inline HTML that would otherwise interrupt the paragraph, goes with it, as that HTML is
    /// then on the first line, where it would be text (#349).
    fn separate_html_start<S: AsRef<str>>(
        &mut self,
        document: &Document<S>,
        first: NodeId,
        start: usize,
    ) {
        let EventKind::Html { value, .. } = &document.node(first).unwrap().kind else {
            return;
        };
        let end = start + value.resolve(document.source()).unwrap().len();
        if self.output.as_bytes().get(end) == Some(&b'\n')
            && crate::block_parser::complete_tag_starts_html_block(
                &self.output.as_bytes()[start..],
                &self.parse,
            )
        {
            // Text writes no space or tab at the start of a line as it is, so spaces there are
            // the indentation that the phrasing writes before such HTML.
            let indented = self.output[end + 1..].starts_with("    <");
            let line_ending = end..end + 1 + if indented { 4 } else { 0 };
            self.splice(line_ending, "&#xA;");
        }
    }

    /// Escape the first character of each line of the block written at `output[start..]` that
    /// would read back as a table's delimiter row under the line before it, which can be the
    /// last line of the definition written at `definition` that the block follows across a line
    /// ending. Each line is read as `inline_html` reads one (`block_line`, `starts_table_under`).
    /// Text writes such a line as it is, and it reads back as text where it is a lazy line in
    /// the source, but not where a container prefix is written before it (#146). An escaped
    /// line is the head the next line is judged under. Without `ParseOptions::table`, no line is.
    /// The checkbox of `block`, where it is a task item's paragraph, is read at the start of its
    /// first line, before what is written of it at `start`, which no delimiter row starts with;
    /// it is looked for only where a line is judged under that line or as it (#370).
    fn escape_delimiter_rows<S: AsRef<str>>(
        &mut self,
        document: &Document<S>,
        start: usize,
        definition: Option<usize>,
        block: Option<NodeId>,
    ) {
        if !self.parse.table || definition.is_none() && !self.output[start..].contains('\n') {
            return;
        }
        let mut checkbox = None;
        let mut checkbox = || *checkbox.get_or_insert_with(|| self.block_checkbox(document, block));
        let mut header = definition.map(|definition| self.block_line(definition, start - 1));
        let mut header_escaped = false;
        let mut escapes = Vec::new();
        let mut at = start;
        loop {
            let end = self.output[at..]
                .find('\n')
                .map_or(self.output.len(), |index| at + index);
            let line = &self.output[at..end];
            let first = at == start;
            header_escaped = header.clone().is_some_and(|range| {
                if first {
                    self.starts_table_under(range, None, header_escaped, line)
                        && checkbox().is_none()
                } else {
                    let lead = if range.start == start {
                        checkbox()
                    } else {
                        None
                    };
                    self.starts_table_under(range, lead, header_escaped, line)
                }
            });
            if header_escaped {
                escapes.push(at);
            }
            if end == self.output.len() {
                break;
            }
            header = Some(at..end);
            at = end + 1;
        }
        if escapes.is_empty() {
            return;
        }
        let tail = self.output.split_off(escapes[0]);
        let mut cursor = escapes[0];
        for &position in &escapes {
            // A line tabulation has no reference that spells it, as `&#xB;` reads as U+FFFD, so
            // the character after the line tabulations that start the row is escaped (#403).
            let position = position
                + tail[position - escapes[0]..]
                    .bytes()
                    .take_while(|&byte| byte == 0x0b)
                    .count();
            self.output
                .push_str(&tail[cursor - escapes[0]..position - escapes[0]]);
            let character = tail[position - escapes[0]..]
                .chars()
                .next()
                .expect("a delimiter row holds a character other than line tabulations");
            safe::write_literal(&mut self.output, character, true);
            cursor = position + character.len_utf8();
        }
        self.output.push_str(&tail[cursor - escapes[0]..]);
    }

    fn attention_sequences<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        id: NodeId,
    ) -> Result<Option<&'static [&'static str]>, Message> {
        let kind = &document.node(id).unwrap().kind;
        let pick = |marker: char, asterisk, underscore| {
            if marker == '*' {
                asterisk
            } else {
                underscore
            }
        };
        Ok(match kind {
            EventKind::Start(Tag::Emphasis) => Some(pick(
                self.options.check_emphasis()?,
                attention::EMPHASIS_ASTERISK,
                attention::EMPHASIS_UNDERSCORE,
            )),
            EventKind::Start(Tag::Strong) => Some(pick(
                self.options.check_strong()?,
                attention::STRONG_ASTERISK,
                attention::STRONG_UNDERSCORE,
            )),
            EventKind::Start(Tag::Delete) => Some(attention::STRIKETHROUGH),
            _ => None,
        })
    }

    /// Write attention with the sequence its scope's plan chose, returning the edits for the text
    /// after it.
    ///
    /// Text written directly before may have its tildes escaped, as a tilde sequence follows.
    fn attention<S: AsRef<str>>(
        &mut self,
        document: &Document<S>,
        id: NodeId,
        sequences: &'static [&'static str],
        previous: &Previous,
    ) -> Result<Edge, Message> {
        if !self.open() {
            return Err(nesting_too_deep());
        }
        let spelling = attention::Spelling::of(self.planned(id));
        let sequence = sequences[spelling.sequence.min(sequences.len() - 1)];
        let tilde = sequence.starts_with('~');
        let marker = char::from(sequence.as_bytes()[0]);
        let children = self.written_children(document, id);
        if let (Previous::Text(start), true) = (previous, tilde) {
            self.escape_tilde_end(*start);
        }
        // The sizes of a run's levels are only needed for a run that is written (#304).
        if !spelling.joined {
            let opening = self.levels(document, id, sequence, false).sum();
            self.written_run(marker, opening, Side::Opening);
        }
        let edge = Edge {
            encode: None,
            tilde: true,
        };
        let last_text =
            self.phrasing_children(document, &children, &Info::new(sequence, sequence), &edge);
        self.done_with(children);
        if let Some(start) = last_text? {
            self.escape_tilde_end(start);
        }
        if !spelling.closed {
            let size = self.levels(document, id, sequence, true).sum();
            // Only `check_runs` reads the levels.
            let checked = self.runs_planned == Some(true);
            let closing = checked.then(|| self.levels(document, id, sequence, true).collect());
            self.written_run(marker, size, Side::Closing(closing.unwrap_or_default()));
        }
        self.depth -= 1;
        Ok(Edge {
            encode: None,
            tilde,
        })
    }

    /// The sizes of the levels of attention `id`'s opening run, or its `last`, closing run, the
    /// outermost first: its own, as `sequence` writes it, and those of the attention joined into
    /// it, or closed in it, as `id` writes their runs in its own. Only a child that is written can
    /// be: one that writes nothing (`writes_nothing`), which is not among the children written
    /// (`written_children`), or that the plan made `EMPTY`, is not written, so the first and last
    /// children are those the plan joined and closed, the first and last pieces that write
    /// anything, and each level of a run is one whose node writes no run of its own there.
    fn levels<'s, S: AsRef<str>>(
        &'s self,
        document: &'s Document<S>,
        id: NodeId,
        sequence: &'s str,
        last: bool,
    ) -> impl Iterator<Item = usize> + 's {
        let nested = core::iter::successors(Some(id), move |&at| {
            let mut children = flow_children(document, at);
            // Only what writes nothing is planned `EMPTY`, which the nodes written hold only
            // where they may (`may_write_nothing`).
            let child = if !self.may_write_nothing {
                if last {
                    children.last()
                } else {
                    children.next()
                }
            } else {
                let mut written = children.filter(|&child| {
                    self.planned(child) != attention::EMPTY && !self.writes_nothing(document, child)
                });
                if last {
                    written.last()
                } else {
                    written.next()
                }
            };
            child.filter(|&child| {
                let spelling = attention::Spelling::of(self.planned(child));
                is_attention(document, child)
                    && (spelling.closed && last || spelling.joined && !last)
            })
        });
        nested.map(move |at| match document.node(at).unwrap().kind {
            _ if at == id => sequence.len(),
            EventKind::Start(Tag::Strong) => 2,
            _ => 1,
        })
    }

    /// How many slots the write keeps by node, for the tests.
    #[cfg(test)]
    pub(super) fn kept_by_node(&self) -> usize {
        self.attention_plan.len()
            + self.plans.kept_by_node()
            + self.shapes.borrow().len()
            + self.silent.borrow().len()
            + self.loose_spreads.borrow().len()
    }

    /// The choice the plan of the scope being written made for `id` (`attention::plan`).
    #[inline]
    fn planned(&self, id: NodeId) -> attention::Choice {
        self.local
            .get(id)
            .and_then(|at| self.attention_plan.get(at))
            .copied()
            .unwrap_or(0)
    }

    /// Write an opening or closing sequence of attention, recording where it is so that `check_runs` can check it once its scope is written, where `runs_as_planned` asks.
    fn written_run(&mut self, marker: char, size: usize, side: Side) {
        // Only `check_runs` reads the runs, where `runs_as_planned` asks.
        if self.runs_planned == Some(true) {
            self.runs.push(WrittenRun {
                start: self.output.len(),
                marker: marker as u8,
                size,
                side,
            });
        }
        self.output.extend(core::iter::repeat_n(marker, size));
    }

    /// Plan the attention in the phrasing `children` of a scope (`attention::plan`): a
    /// paragraph, heading, table cell or link text, or attention written on its own, whose
    /// runs pair within it. The plan is kept per node, as each node is in one scope. Returns
    /// whether there is one; where there is none, the node is recorded as having no spelling.
    fn plan_attention<S: AsRef<str>>(
        &mut self,
        document: &Document<S>,
        children: &[NodeId],
        info: &Info,
        before: Option<char>,
        after: Option<char>,
    ) -> Result<bool, Message> {
        if !children.iter().any(|&child| is_attention(document, child)) {
            return Ok(true);
        }
        let mut planning = core::mem::take(&mut self.planning);
        let (pieces, ids) = (&mut planning.pieces, &mut planning.ids);
        let root = self.pieces(document, children, 0, info, pieces, ids);
        let planned = root
            .map(|root| self.plan_pieces(document, children, &mut planning, root, [before, after]));
        planning.pieces.clear();
        planning.ids.clear();
        self.planning = planning;
        planned
    }

    /// Plan the attention of `children` from their pieces and nodes in `planning`, between the
    /// characters `before` and `after` them, as `plan_attention`.
    fn plan_pieces<S: AsRef<str>>(
        &mut self,
        document: &Document<S>,
        children: &[NodeId],
        planning: &mut attention::Scratch,
        root: Range<usize>,
        [before, after]: [Option<char>; 2],
    ) -> bool {
        let before = before.map_or(Kind::Whitespace, classify);
        let after = after.map_or(Kind::Whitespace, classify);
        if !attention::plan(planning, root, before, after) {
            let first = children
                .iter()
                .copied()
                .find(|&child| is_attention(document, child))
                .expect("the scope has attention");
            self.no_spelling_of(first);
            for id in &planning.ids {
                if let Some(plan) = self
                    .local
                    .get(*id)
                    .and_then(|at| self.attention_plan.get_mut(at))
                {
                    *plan = 0;
                }
            }
            return false;
        }
        let choices = planning.choices.iter().copied();
        self.local
            .set_each(&mut self.attention_plan, &planning.ids, choices);
        true
    }

    /// Add the pieces of `children`, at attention `depth` in the scope, to `pieces`, with their
    /// nodes in `ids`, returning where they are. The pieces of each attention node's children
    /// follow its siblings'. `info` says what the children are written between, as for
    /// `phrasing_children`.
    ///
    /// Text and breaks are written as the writer writes them (`write_leaf`), next to what is
    /// written around them, and then removed, so the characters at their edges are those that
    /// will be written there: the plan and the writer get them from one function. What they are
    /// written next to is modelled only as far as escapes judge it: a run is its marker, as no
    /// escape of a space, tab or line ending depends on which marker is next to it, and a node
    /// other than text and breaks is punctuation, as each but text ends in punctuation.
    fn pieces<S: AsRef<str>>(
        &mut self,
        document: &Document<S>,
        children: &[NodeId],
        depth: usize,
        info: &Info,
        pieces: &mut Vec<Piece>,
        ids: &mut Vec<NodeId>,
    ) -> Result<Range<usize>, Message> {
        let start = pieces.len();
        for &child in children {
            pieces.push(match &document.node(child).unwrap().kind {
                // Written below, once what is written around them is known.
                EventKind::Text(_) | EventKind::SoftBreak(_) | EventKind::HardBreak => Piece::Empty,
                // Deeper attention is an error, which the writer returns.
                EventKind::Start(Tag::Emphasis | Tag::Strong | Tag::Delete)
                    if depth < NESTING_DEPTH_LIMIT =>
                {
                    Piece::Attention {
                        sequences: self
                            .attention_sequences(document, child)?
                            .expect("attention has sequences"),
                        children: 0..0,
                    }
                }
                _ => {
                    let (first, last, language) = Self::edges(document, child);
                    Piece::Other {
                        first,
                        last,
                        language,
                        underscore: false,
                    }
                }
            });
            ids.push(child);
        }
        let end = pieces.len();
        // The children are written on trial one after another, as the writer writes them, so
        // that each is written after what is written before it; attention, whose children are
        // planned with it, is written as the closing run it ends with.
        let scope = self.trial();
        let lead = match &info.before {
            Before::Literal(value) => *value,
            Before::Output(..) => "",
        };
        for (position, &child) in children.iter().enumerate() {
            let index = start + position;
            let kind = &document.node(child).unwrap().kind;
            let leaf = match (&pieces[index], kind) {
                (Piece::Attention { sequences, .. }, _) => {
                    // Its children are planned with it, written after its opening run.
                    let marker = &sequences[0][..1];
                    let children = self.written_children(document, child);
                    let opening = self.output.len();
                    self.output.push_str(marker);
                    let info = Info::new(marker, marker);
                    let range = self.pieces(document, &children, depth + 1, &info, pieces, ids);
                    self.done_with(children);
                    let Ok(range) = range else {
                        self.restore(scope);
                        return range;
                    };
                    self.output.push_str(marker);
                    let empty = pieces[range.clone()]
                        .iter()
                        .all(|piece| matches!(piece, Piece::Empty));
                    match &mut pieces[index] {
                        Piece::Attention { children, .. } if !empty => *children = range,
                        piece => {
                            // Attention that writes nothing is not written, so neither are its
                            // runs, and what is written after it is judged after what is before.
                            *piece = Piece::Empty;
                            self.output.truncate(opening);
                        }
                    }
                    continue;
                }
                // Code without a language starts and ends with a grave accent, and writing it
                // returns no error below the nesting limit (#304). Code without a value has no
                // spelling, so it takes the path that refuses it (#347).
                (
                    Piece::Other { .. },
                    EventKind::Code {
                        value,
                        language: None,
                    },
                ) if self.depth + depth + 2 < NESTING_DEPTH_LIMIT
                    && !value.resolve(document.source()).unwrap().is_empty() =>
                {
                    self.inline_code(value.resolve(document.source()).unwrap(), None);
                    continue;
                }
                (Piece::Other { language, .. }, _) => {
                    let language = *language;
                    if let Some(([first, last], underscore)) = self.link_ends(document, child) {
                        self.output.extend([first, last]);
                        pieces[index] = Piece::Other {
                            first: classify(first),
                            last: classify(last),
                            language,
                            underscore,
                        };
                        continue;
                    }
                    false
                }
                _ => true,
            };
            let before = if self.output.len() == scope.output {
                info.before.clone()
            } else {
                Before::Output(lead, scope.output..self.output.len())
            };
            // The sibling written next, which can edit the end of this one.
            let next = children.get(position + 1).copied();
            // Text that is written as it is needs no trial (#304).
            if let Some(piece) =
                self.verbatim_text(document, child, next, info, scope.output, depth)
            {
                pieces[index] = piece;
                continue;
            }
            // The child as the writer writes it, before `after`: text and breaks with the edits
            // the sibling after them makes, and other nodes as they are.
            let write = |state: &mut Self, before: Before, after: &str| {
                let info = Info {
                    before,
                    after,
                    text_run: None,
                };
                if leaf {
                    state.write_leaf(document, child, &info, &Edge::default(), 0, next)
                } else {
                    state.write_node(document, child, &info)
                }
            };
            // The child and the next are written `depth` levels below the scope, so that they
            // stop at the limit as the writer does.
            let scope_depth = self.depth;
            self.depth += depth;
            let mut buffer = [0u8; 5];
            // An error writing the next child or this one is the writer's too, which it returns
            // when it writes them, so the plan does without what it would tell.
            let after = self
                .after_child(
                    document,
                    children,
                    position,
                    &Info {
                        before: before.clone(),
                        after: info.after,
                        text_run: None,
                    },
                    &mut buffer,
                    (
                        |_: &mut Self| None,
                        |state: &mut Self| write(state, before.clone(), "\0"),
                    ),
                )
                .unwrap_or(info.after);
            let trial = self.trial();
            let checkpoint = trial.output;
            let result = write(self, before, after);
            self.depth = scope_depth;
            if result.is_err() {
                // The writer returns the error when it writes the child, which it reaches as
                // the child is not empty.
                self.restore(trial);
                self.depth = scope_depth;
                pieces[index] = Piece::Other {
                    first: Kind::Punctuation,
                    last: Kind::Punctuation,
                    language: false,
                    underscore: false,
                };
                continue;
            }
            let written = &self.output[checkpoint..];
            // What writes nothing is not among the children written (`written_children`), so
            // each trial write here writes something; one that wrote nothing would be no piece,
            // as the plan takes the attention around it to start or end with what is beside it.
            let edges = written.chars().next().zip(written.chars().next_back());
            pieces[index] = edges.map_or(Piece::Empty, |(first, last)| match pieces[index] {
                // Code with a language keeps it, which the plan separates from text before it.
                Piece::Other { language, .. } => Piece::Other {
                    first: classify(first),
                    last: classify(last),
                    language,
                    underscore: false,
                },
                _ if matches!(kind, EventKind::Text(_)) => Piece::Text {
                    first: classify(first),
                    last: classify(last),
                    single: first.len_utf8() == written.len(),
                },
                _ => Piece::Other {
                    first: classify(first),
                    last: classify(last),
                    language: false,
                    underscore: false,
                },
            });
        }
        self.restore(scope);
        Ok(start..end)
    }

    /// The piece of `child` if it is text that `pieces` would write as it is, which it then
    /// writes, without the trial write that `pieces` would make to learn its edges (#304). Text is
    /// written as it is where no escape can apply to it, as none of its bytes has a rule, a space or
    /// tab but at its edges, where it is judged next to what is written before it in the scope
    /// from `scope`, and `next`, the sibling written after it, or else what `info` says the scope
    /// is written before, and where no literal autolink can be in it, as it holds no `:`, `@` or
    /// `.`, nor is it edited for `next`. Text that may be edited otherwise, as in a table cell,
    /// an ATX heading or a task item's paragraph, or that is near the nesting limit, is written on
    /// trial.
    fn verbatim_text<S: AsRef<str>>(
        &mut self,
        document: &Document<S>,
        child: NodeId,
        next: Option<NodeId>,
        info: &Info,
        scope: usize,
        depth: usize,
    ) -> Option<Piece> {
        let node = document.node(child).unwrap();
        let EventKind::Text(text) = &node.kind else {
            return None;
        };
        let value = text.resolve(document.source()).unwrap();
        let Some(first) = value.chars().next() else {
            // Empty text is not among the children written (`written_children`) where the nodes
            // written may hold it (`may_write_nothing`); a state that has not looked writes it as
            // nothing, as release builds do here.
            #[cfg(debug_assertions)]
            unreachable!("empty text is not among the children written (`written_children`)");
            #[cfg(not(debug_assertions))]
            return None;
        };
        let last = value.chars().next_back().unwrap_or(first);
        let blank = |character: char| matches!(character, ' ' | '\t');
        // A `.` is escaped only after an ASCII digit, as it could end an ordered list marker, so
        // it is written as it is in text without one, after a character other than a digit.
        let dots = value.contains('.');
        let dots_written = dots && !value.bytes().any(|byte| byte.is_ascii_alphanumeric());
        if self.depth + depth + 2 >= NESTING_DEPTH_LIMIT
            || !value.bytes().all(|byte| {
                matches!(byte, b' ' | b'\t')
                    || byte == b'.' && dots_written
                    || !super::escape::has_rules(byte) && !matches!(byte, b':' | b'@')
            })
            || self
                .stack
                .iter()
                .any(|name| matches!(name, ConstructName::TableCell | ConstructName::HeadingAtx))
            || node
                .parent()
                .is_some_and(|parent| self.is_task_paragraph(document, parent))
        {
            return None;
        }
        if blank(first) || dots {
            let previous = if self.output.len() > scope {
                self.output[scope..].chars().next_back()
            } else {
                let [lead, before] = info.before(&self.output);
                lead.chars().chain(before.chars()).next_back()
            };
            if previous.is_none_or(|character| {
                matches!(character, '\n' | '\r' | ';') || dots && character.is_ascii_digit()
            }) {
                return None;
            }
        }
        // Whether what is written after the text is a line ending, or nothing, before which a
        // space or tab is escaped. Attention, code and a link start with a character other than
        // one, and the next sibling edits no text before them but a link before a letter or digit
        // that a scheme or email written bare would take (`encodes_before`).
        let line_end = match next.map(|next| (next, &document.node(next).unwrap().kind)) {
            None => info
                .after
                .chars()
                .next()
                .is_none_or(|character| matches!(character, '\n' | '\r')),
            Some((_, EventKind::Start(Tag::Emphasis | Tag::Strong | Tag::Delete)))
            | Some((_, EventKind::Code { language: None, .. })) => false,
            Some((next, EventKind::Start(Tag::Link(target))))
                if !target.destination().is_some_and(|(destination, _)| {
                    encodes_before(
                        document,
                        next,
                        destination.resolve(document.source()).unwrap(),
                        value,
                        self,
                    )
                }) =>
            {
                false
            }
            _ => return None,
        };
        if blank(last) && line_end {
            return None;
        }
        self.output.push_str(value);
        Some(Piece::Text {
            first: classify(first),
            last: classify(last),
            single: first.len_utf8() == value.len(),
        })
    }

    /// The kinds of the characters phrasing node `id`, which is neither text, a break nor attention, is
    /// written to start and end with, and whether it starts with the language of code, as far
    /// as they are known without writing it. Links, images and footnote calls start and end
    /// with punctuation, but for a bare link, which is written only between whitespace, never
    /// next to attention.
    fn edges<S: AsRef<str>>(document: &Document<S>, id: NodeId) -> (Kind, Kind, bool) {
        let punctuation = (Kind::Punctuation, Kind::Punctuation, false);
        let ends = |value: &str| {
            (
                value.chars().next().map_or(Kind::Punctuation, classify),
                value
                    .chars()
                    .next_back()
                    .map_or(Kind::Punctuation, classify),
                false,
            )
        };
        match &document.node(id).unwrap().kind {
            EventKind::Code {
                language: Some(language),
                ..
            } => {
                let language = language.resolve(document.source()).unwrap();
                (
                    language.chars().next().map_or(Kind::Punctuation, classify),
                    Kind::Punctuation,
                    !language.is_empty(),
                )
            }
            EventKind::Html { value, .. } => ends(value.resolve(document.source()).unwrap()),
            _ => punctuation,
        }
    }

    /// Whether the runs of attention written in the scope from `runs[first..]` read back as
    /// `attention::plan` chose them for the characters it expected, against the characters now
    /// next to them: that no two join, and no run of `*` or `_` joins its marker written next to
    /// it unescaped, as the `_` an email written bare starts with, that each opens or closes, and
    /// that each closing run takes its levels from the opening run it was written for. `before` and `after` are the
    /// characters around the scope, which starts at `start`. The plan models every character
    /// next to a run in a normalized tree, for which the tests and fuzz sweeps ask this
    /// (`runs_as_planned`); in a tree that is not normalized it need not hold (#512), though no
    /// such tree is known to break it, so runs that do not pair are fed to it in the tests. A
    /// closing level without an opening run held does not pair.
    fn check_runs(
        &self,
        first: usize,
        start: usize,
        before: Option<char>,
        after: Option<char>,
    ) -> bool {
        let runs = &self.runs[first..];
        // The opening runs the parser would hold, by marker, how many markers are left, how many
        // there were modulo 3, and whether they can close, as it resolves attention.
        let mut open: Vec<(u8, usize, AttentionRun)> = Vec::new();
        let mut previous_end = None;
        let mut failed = false;
        for run in runs {
            let byte = run.marker;
            let size = run.size;
            let end = run.start + size;
            let before = if run.start == start {
                before
            } else {
                self.output[..run.start].chars().next_back()
            };
            let next = self.output[end..].chars().next().or(after);
            let (opens, closes) = attention_sides(byte, before, next);
            // Text escapes every `*` and `_` that a run could touch, so one next to a run is
            // another node's, as the `_` an email written bare starts with, which would join it.
            // A `~` that cannot pair is text, which a tree that is not normalized can write next
            // to a run.
            let marker = (byte != b'~').then_some(char::from(byte));
            let joins = previous_end == Some((run.start, byte))
                || marker.is_some()
                    && (next == marker
                        || run.start > start
                            && before == marker
                            && !safe::escapes_next(&self.output[..run.start - 1]));
            let whole = AttentionRun::whole(size, opens, closes);
            let forms = match &run.side {
                Side::Opening => {
                    // A run that can close is tried as a closing run first.
                    let closes_open = closes
                        && open.iter().any(|&(marker, remaining, opening)| {
                            let opening = AttentionRun {
                                size: remaining,
                                ..opening
                            };
                            marker == byte && pairs(byte, opening, whole)
                        });
                    open.push((byte, size, whole));
                    opens && !closes_open
                }
                Side::Closing(sizes) => {
                    // Each level takes two markers or one from the opening run on top, which
                    // must pair with this one, the innermost first.
                    let mut left = size;
                    closes
                        && sizes.iter().rev().all(|&level| {
                            // Runs written as planned nest as their nodes do, so the levels'
                            // opening run is held; a level without one does not pair.
                            let Some(&mut (marker, ref mut remaining, opening)) = open.last_mut()
                            else {
                                return false;
                            };
                            let opening = AttentionRun {
                                size: *remaining,
                                ..opening
                            };
                            let closing = AttentionRun {
                                size: left,
                                ..whole
                            };
                            let fits = marker == byte
                                && pairs(byte, opening, closing)
                                && (*remaining).min(left).min(2) == level;
                            // Where it does not fit, the check fails, whatever is left.
                            *remaining = remaining.saturating_sub(level);
                            left = left.saturating_sub(level);
                            if *remaining == 0 {
                                open.pop();
                            }
                            fits
                        })
                }
            };
            failed |= !forms || joins;
            previous_end = Some((end, byte));
        }
        !failed
    }

    /// Encode the last character of text written at `output[start..]` if it is `character`, as
    /// `attention::encode_end` does. The reference is punctuation, so tildes before it that were
    /// judged against the character could now pair, and they are escaped.
    fn encode_end(&mut self, start: usize, character: char) {
        let Some((at, removed, added)) = attention::encode_end(&mut self.output, start, character)
        else {
            return;
        };
        self.moved_output(at, removed, added);
        let reference = self
            .output
            .rfind('&')
            .expect("an encoded character is written as a reference");
        let tail = self.output.split_off(reference);
        self.escape_tilde_end(start);
        // So are a `*` or `_` that text writes as it is between letters, which next to the
        // reference, punctuation, could close a run. Of a run of them, only the first can be
        // escaped already.
        let end = self.output.len();
        let mut run = end - self.output[start..].trim_end_matches(['*', '_']).len() - start;
        if run > 0 && safe::escapes_next(&self.output[..end - run]) {
            run -= 1;
        }
        self.escape_each(end - run..end);
        self.output.push_str(&tail);
    }

    /// Escape each character of `output[range]` with a backslash, as `attention::escape_each`
    /// does.
    fn escape_each(&mut self, range: core::ops::Range<usize>) {
        let length = self.output.len();
        attention::escape_each(&mut self.output, range.clone());
        self.moved_output(
            range.start,
            range.len(),
            range.len() + self.output.len() - length,
        );
    }

    /// Escape tildes at the end of text written at `output[start..]`, as
    /// `attention::escape_tilde_end` does.
    fn escape_tilde_end(&mut self, start: usize) {
        if let Some((at, removed, added)) = attention::escape_tilde_end(&mut self.output, start) {
            self.moved_output(at, removed, added);
        }
    }

    /// End text written at `output[start..]` so that a language prefix written after it reads
    /// back alone. The parser reads a language as the longest run of language characters before
    /// its `:`, so a last character that is one would join it, and it is encoded as a reference,
    /// which ends the run. An escaped one is encoded instead of its escape: the escape would
    /// start the run with punctuation, which no language starts with, so none would be read.
    fn separate_language(&mut self, start: usize) {
        let Some(last) = self.output[start..]
            .bytes()
            .next_back()
            .filter(|&byte| crate::util::inline_code_info::is_info_char(byte))
        else {
            return;
        };
        self.encode_last(start, char::from(last));
    }

    /// Encode `last`, the last character of text written at `output[start..]`, as a reference, in
    /// place of its escape if it is escaped.
    fn encode_last(&mut self, start: usize, last: char) {
        let end = self.output.len() - last.len_utf8();
        if last.is_ascii_punctuation() && safe::escapes_next(&self.output[start..end]) {
            self.splice(end - 1..end, "");
        }
        self.encode_end(start, last);
    }

    /// The checkbox that the first line of `block` starts with, where it is the paragraph of the
    /// task item being written, which a table's head read from that line starts with too. It is
    /// looked for only where a line is judged under that line or as it, which is rare, rather
    /// than for each block written.
    fn block_checkbox<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        block: Option<NodeId>,
    ) -> Option<&'static str> {
        block.and_then(|block| self.task_checkbox(document, block))
    }

    /// The line ending at `end` of the block written from `block`, as the parser reads it: from
    /// the later of its start in the output and `block`, as what is before a block on its first
    /// line is a container's marker or a footnote's label, which the parser reads it without, so
    /// that a `|` there adds no cell to a table's head read from it (#611). A quote's `>` is not
    /// written yet, as it is written after the quote's content.
    fn block_line(&self, block: usize, end: usize) -> Range<usize> {
        let block = block.min(end);
        let line = self.output[block..end]
            .rfind('\n')
            .map_or(block, |index| block + index + 1);
        line..end
    }

    /// Whether `line` would read back as a table's delimiter row under the line `header` of the
    /// output (`block_line`), read after `checkbox` and a space where it is a task item's
    /// paragraph's first line, and after a backslash where `escaped`, the escape that
    /// `escape_delimiter_rows` writes before it.
    fn starts_table_under(
        &self,
        header: Range<usize>,
        checkbox: Option<&str>,
        escaped: bool,
        line: &str,
    ) -> bool {
        let header = &self.output[header];
        if escaped || checkbox.is_some() {
            let checkbox = checkbox.unwrap_or_default();
            let mut written = String::with_capacity(checkbox.len() + header.len() + 2);
            if escaped {
                written.push('\\');
            }
            if !checkbox.is_empty() {
                written.push_str(checkbox);
                written.push(' ');
            }
            written.push_str(header);
            crate::block_parser::starts_table(&written, line)
        } else {
            crate::block_parser::starts_table(header, line)
        }
    }

    /// Write inline HTML, indenting each line after a line ending in it that would otherwise start
    /// a block, such as `</div>` or `# h` in a tag's attribute, or make a table's delimiter row
    /// after the line before it, so that it continues the paragraph: the parser strips the
    /// indentation of a paragraph's continuation lines, and indented code cannot interrupt a
    /// paragraph. The escape `escape_delimiter_rows` writes before other rows would be content
    /// here, so a line is judged as it judges one, from the line before it in the block
    /// (`block_line`) and, on its first line, after the checkbox of a task item's paragraph,
    /// which is looked for only there (`block_checkbox`); that line holds the HTML's `<`, so it
    /// is no delimiter row, which that escape would be written before.
    fn inline_html<S: AsRef<str>>(&mut self, document: &Document<S>, value: &str) {
        let mut lines = value.split('\n');
        self.output.push_str(lines.next().unwrap_or_default());
        let mut at = 0;
        for line in lines {
            at += value[at..].find('\n').unwrap() + 1;
            let row = self.parse.table && {
                let header = self.block_line(self.line_start, self.output.len());
                let checkbox = if header.start == self.line_start {
                    self.block_checkbox(document, self.line_block)
                } else {
                    None
                };
                self.starts_table_under(header, checkbox, false, line)
            };
            self.output.push('\n');
            if row
                || crate::block_parser::continuation_starts_block(
                    &value.as_bytes()[at..],
                    false,
                    &self.parse,
                )
            {
                self.output.push_str("    ");
            }
            self.output.push_str(line);
        }
    }

    /// Escape the `:` that text written last ends in when, with `ParseOptions::inline_code_info`,
    /// the code written next would read back with the language characters before it as its
    /// language (#180). Escaped, the `:` is still the character before the code, but the run
    /// before it ends at the backslash, which no language holds.
    ///
    /// The run is judged within the phrasing of the scope (`phrasing_start`), across the runs of
    /// attention the text is in, as `_` is a language character: what is before it in the
    /// output, such as a list item's marker, is separated from it by whitespace once the output
    /// is complete.
    fn separate_colon(&mut self) {
        let phrasing = &self.output.as_bytes()[self.phrasing_start..];
        if self.parse.inline_code_info
            && crate::util::inline_code_info::before(phrasing, phrasing.len()).is_some()
        {
            self.escape_at(self.output.len() - 1);
        }
    }

    /// Apply `edge` to text written at `output[start..]`, as `attention::edit_start` does. When
    /// the first character becomes a reference, which is punctuation, tildes after it that were
    /// judged against the character could now pair, and they are escaped.
    fn edit_start(&mut self, start: usize, edge: &Edge) {
        // A character attention encodes is never `~`, so the edge escapes tildes or encodes.
        let encodes = edge
            .encode
            .is_some_and(|character| self.output[start..].starts_with(character));
        if let Some((removed, added)) = attention::edit_start(&mut self.output, start, edge) {
            self.moved_output(start, removed, added);
        }
        if !encodes {
            return;
        }
        let reference = start
            + self.output[start..]
                .find(';')
                .expect("an encoded character is written as a reference")
            + 1;
        let run = self.output[reference..]
            .bytes()
            .take_while(|&byte| byte == b'~')
            .count();
        self.escape_each(reference..reference + run);
    }

    /// Serialize the phrasing children of a scope, whose attention pairs within it: a paragraph,
    /// heading, table cell or link text, or attention written on its own. The attention is
    /// planned first (`plan_attention`), and its runs are checked once written (`check_runs`)
    /// where `runs_planned` asks.
    fn phrasing<S: AsRef<str>>(
        &mut self,
        document: &Document<S>,
        children: &[NodeId],
        info: &Info,
    ) -> Result<(), Message> {
        let [lead, before] = info.before(&self.output);
        let before = before
            .chars()
            .next_back()
            .or_else(|| lead.chars().next_back());
        let after = info.after.chars().next();
        let start = self.output.len();
        let outer = core::mem::replace(&mut self.phrasing_start, start);
        let planned = self.plan_attention(document, children, info, before, after);
        let first = self.runs.len();
        let emails = self.open_emails.len();
        let written = planned.and_then(|planned| {
            self.phrasing_children(document, children, info, &Edge::default())?;
            // Once a scope's runs are not its plan's, no later scope is checked.
            if planned && self.runs_planned == Some(true) {
                self.runs_planned = Some(self.check_runs(first, start, before, after));
            }
            Ok(())
        });
        self.close_emails(emails);
        self.phrasing_start = outer;
        self.runs.truncate(first);
        written
    }

    /// What writing on trial can change, to put back once the trial is read (`restore`).
    fn trial(&self) -> Trial {
        Trial {
            output: self.output.len(),
            unwritable: self.unwritable,
            label_end: self.label_end,
            definition_colon: self.definition_colon,
            defer_literals: self.defer_literals,
            depth: self.depth,
            stack: self.stack.len(),
            open: self.open,
            index_stack: (self.index_stack.len(), self.index_stack.last().copied()),
            runs: self.runs.len(),
            open_labels: self.open_labels.len(),
            open_emails: self.open_emails.len(),
        }
    }

    /// Put back what was written on trial since `trial`, whether or not it was written without an
    /// error, which leaves nodes open.
    fn restore(&mut self, trial: Trial) {
        self.output.truncate(trial.output);
        self.unwritable = trial.unwritable;
        self.label_end = trial.label_end;
        self.definition_colon = trial.definition_colon;
        self.defer_literals = trial.defer_literals;
        self.depth = trial.depth;
        self.stack.truncate(trial.stack);
        self.open = trial.open;
        let (length, last) = trial.index_stack;
        self.index_stack.truncate(length);
        if let (Some(slot), Some(last)) = (self.index_stack.last_mut(), last) {
            *slot = last;
        }
        self.runs.truncate(trial.runs);
        // No link is written on trial, as its ends stand for it (`link_ends`), so a trial records
        // no label, and the guards stay those of the labels before it.
        self.drop_labels(trial.open_labels);
        self.open_emails.truncate(trial.open_emails);
    }

    /// What phrasing child `position` of `children` is written before, as escapes judge it: the
    /// first character the next child is written with, or the `after` of `context`, what the
    /// scope is written before, for the last child. A node without a fixed first character is
    /// written to see it, after the child, which `current` writes as the writer writes it after
    /// the `before` of `context`, so that the next child is written where the writer writes it;
    /// both are then removed.
    fn after_child<'b, S: AsRef<str>>(
        &mut self,
        document: &Document<S>,
        children: &[NodeId],
        position: usize,
        context: &Info<'b>,
        buffer: &'b mut [u8; 5],
        (last, current): (
            impl FnOnce(&mut Self) -> Option<char>,
            impl FnOnce(&mut Self) -> Result<(), Message>,
        ),
    ) -> Result<&'b str, Message> {
        let Some(&next) = children.get(position + 1) else {
            return Ok(context.after);
        };
        if let Some(first) = self.peek_node(document, next, children[position]) {
            return Ok(first.encode_utf8(buffer));
        }
        // A soft break that does not end the children is written as a line ending where line
        // endings in text are not encoded and lines are not unwrapped, or as `&#xA;` after one,
        // which the child then ends with, and whose escapes no character after it changes. The
        // NUL stands for the rest of the next node and after.
        if position + 2 < children.len()
            && matches!(document.node(next).unwrap().kind, EventKind::SoftBreak(_))
            && self.options.line_wrapping == LineWrapping::Preserve
            && !super::escape::line_endings_encoded(&self.stack)
        {
            return Ok("\n\0");
        }
        // Where the child ends with a character known without writing it, the next one is
        // judged after it (#304).
        let known = last(self).and_then(|last| self.blank_start(document, next, last));
        if let Some(first) = known {
            let length = first.encode_utf8(buffer).len();
            return Ok(core::str::from_utf8(&buffer[..length + 1]).expect("NUL is a character"));
        }
        let trial = self.trial();
        let start = trial.output;
        let result = current(self).and_then(|()| {
            let end = self.output.len();
            let written = self.output[start..].chars().next_back();
            if let Some(first) = written.and_then(|last| self.blank_start(document, next, last)) {
                return Ok(first);
            }
            let before = match &context.before {
                Before::Literal(value) => Before::Output(value, start..end),
                Before::Output(lead, range) => Before::Output(lead, range.start..end),
            };
            // A soft break that ends the children is written here as after them: one that ends an
            // inline document is written `&#xA;`, before which no marker starts a line and no
            // space ends one, as before the line ending of the text it reads back as, which is
            // escaped whatever is before it (#347). Unwrapped, it is a space, which the text before
            // it is judged before as written raw, as in the text it reads back as, though it ends
            // the document as `&#x20;`, which `write_safe` keeps a backslash from escaping.
            let closing = position + 2 == children.len()
                && self.options.line_wrapping == LineWrapping::Preserve
                && matches!(document.node(next).unwrap().kind, EventKind::SoftBreak(_));
            let info = Info {
                before,
                after: if closing { context.after } else { "" },
                text_run: None,
            };
            self.write_node(document, next, &info)
                .map(|()| self.output[end..].chars().next().unwrap_or_default())
        });
        self.restore(trial);
        let first = result?;
        // A line ending there is not the one that ends the block, so the NUL that follows it in
        // the buffer stands for the rest of the next node and after.
        let length = first.encode_utf8(buffer).len();
        Ok(core::str::from_utf8(&buffer[..length + 1]).expect("NUL is a character"))
    }

    /// The first character of text `next`, written after output that ends with `last`, if
    /// it is a space, tab or `.` that is written as it is, which `after_child` then need not write
    /// it to learn (#304). Text is written with its escapes alone (`text`), and no escape applies
    /// to a space or tab but before a line ending, after one, written or as `&#xA;`, or at the
    /// edge of a context, so one before a character other than whitespace, or alone, as `text`
    /// is written before nothing but outside a table cell, after output that ends in none of
    /// those, is written as it is, nor to a `.` but after an ASCII digit. Text near the nesting
    /// limit is written to learn it.
    fn blank_start<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        next: NodeId,
        last: char,
    ) -> Option<char> {
        let EventKind::Text(text) = &document.node(next).unwrap().kind else {
            return None;
        };
        let mut characters = text.resolve(document.source()).unwrap().chars();
        let Some(first) = characters.next() else {
            // Empty text is not among the children written (`written_children`) where the nodes
            // written may hold it (`may_write_nothing`); a state that has not looked writes it as
            // nothing, as release builds do here.
            #[cfg(debug_assertions)]
            unreachable!("empty text is not among the children written (`written_children`)");
            #[cfg(not(debug_assertions))]
            return None;
        };
        let written = match first {
            // Text is written on trial before nothing, where one alone is trimmed only at the
            // end of a table cell.
            ' ' | '\t' => {
                !matches!(last, '\r' | '\n' | ';')
                    && characters
                        .next()
                        .map_or(!self.stack.contains(&ConstructName::TableCell), |second| {
                            !matches!(second, ' ' | '\t' | '\r' | '\n')
                        })
            }
            '.' => !last.is_ascii_digit(),
            _ => false,
        };
        (written && self.depth + 2 < NESTING_DEPTH_LIMIT).then_some(first)
    }

    /// Write phrasing child `child`, text or a soft or hard break, as phrasing writes it: with
    /// `info`, then for text the edits attention makes to its edges, `edge` at its start and
    /// those `plan` chooses (`attention::plan`), and then the edits that `next`, the sibling
    /// written after it, makes to its end: code with a language encodes a language
    /// character before it (`separate_language`), and a scheme or email written bare before a
    /// language a letter or digit (`encodes_before`).
    ///
    /// The plan learns the characters at the edges of text and breaks by writing them with this
    /// and no edits of its own (`pieces`), so that it plans for the characters written.
    fn write_leaf<S: AsRef<str>>(
        &mut self,
        document: &Document<S>,
        child: NodeId,
        info: &Info,
        edge: &Edge,
        plan: attention::Choice,
        next: Option<NodeId>,
    ) -> Result<(), Message> {
        let start = self.output.len();
        let kind = &document.node(child).unwrap().kind;
        let text = matches!(kind, EventKind::Text(_));
        // Attention can encode the first character of text, which ends a literal there, so
        // literals are escaped once it has.
        self.defer_literals = text;
        self.write_node(document, child, info)?;
        self.defer_literals = false;
        if text {
            // The characters the plan encodes are those written, which it was planned for.
            let written = &self.output[start..];
            let first = written.chars().next();
            let last = written.chars().next_back();
            let edge = Edge {
                encode: first.filter(|_| plan & attention::ENCODE_FIRST != 0),
                tilde: edge.tilde,
            };
            self.edit_start(start, &edge);
            if let Some(character) = last.filter(|_| plan & attention::ENCODE_LAST != 0) {
                self.encode_end(start, character);
            }
        }
        // What is written before the child is not the child's to edit.
        match next
            .filter(|_| self.output.len() > start)
            .map(|next| &document.node(next).unwrap().kind)
        {
            Some(EventKind::Code {
                language: Some(_), ..
            }) if text => self.separate_language(start),
            Some(EventKind::Start(Tag::Link(target)))
                if text
                    && target.destination().is_some_and(|(destination, _)| {
                        encodes_before(
                            document,
                            next.unwrap(),
                            destination.resolve(document.source()).unwrap(),
                            &self.output[start..],
                            self,
                        )
                    }) =>
            {
                let last = self.output[start..].chars().next_back().unwrap();
                self.encode_last(start, last);
            }
            _ => {}
        }
        // Literals are escaped in the text as written, once every edit to its edges has been made:
        // an escape or reference there can end a domain that the character it replaced kept from
        // being one, as `\_` before a reference ends `a@b.c_` at `a@b.c`.
        if text && self.literals() {
            self.escape_literals(start, info);
        }
        if text {
            self.open_email(start);
        }
        Ok(())
    }

    /// Record the `<` of text written at `output[start..]`, its last, that leaves an email
    /// autolink open, if any: one written as it is, after which each byte the text writes goes on
    /// with an email that it does not complete. What is written after the text can complete it,
    /// as code, attention, a character reference or other text can, as in ``<3`x`@b.c>``, which
    /// `write_safe` cannot see, so it is judged once the phrasing of its scope is written
    /// (`close_emails`). Only the last `<` can be open, as no email holds a `<`. The scan reads
    /// the text after it and the backslashes before it once, which takes time linear in the text.
    /// Text is written in phrasing, outside the literal spans of destinations, titles and
    /// autolinks, which hold no text, so the `<` escape rule (`After::Email`) applies to it.
    fn open_email(&mut self, start: usize) {
        let output = self.output.as_bytes();
        let Some(at) = memchr::memrchr(b'<', &output[start..]).map(|at| start + at) else {
            return;
        };
        let backslashes = output[..at]
            .iter()
            .rev()
            .take_while(|&&byte| byte == b'\\')
            .count();
        if backslashes % 2 == 1 {
            return;
        }
        let cell = self.stack.contains(&ConstructName::TableCell);
        if email_from(&output[at + 1..], cell) == Some(false) {
            self.open_emails.push(at);
        }
    }

    /// Escape each `<` of `open_emails[first..]` that the output after it, the rest of the
    /// phrasing of the scope written, completes as an email autolink, and drop them: what follows
    /// the scope, such as the line ending after a paragraph or the `]` after link text, completes
    /// none. The scan from each stops at the `<` of the next, which no email holds, so the scans
    /// read the output once, and the escapes are written in one pass, which takes time linear in
    /// the output. The offsets after an escape that the writer still reads are moved with it
    /// (`move_offsets`).
    fn close_emails(&mut self, first: usize) {
        if self.open_emails.len() == first {
            return;
        }
        let output = self.output.as_bytes();
        let cell = self.stack.contains(&ConstructName::TableCell);
        let mut escaped = Vec::new();
        for &at in &self.open_emails[first..] {
            debug_assert_eq!(
                output.get(at),
                Some(&b'<'),
                "an open email starts at its `<`"
            );
            // A `<` written as it is is before no letter, which a scheme would start with, so
            // what completes from it is an email.
            if email_from(&output[at + 1..], cell) == Some(true) {
                escaped.push(at);
            }
        }
        self.open_emails.truncate(first);
        if let Some(&from) = escaped.first() {
            self.rewrite(from, |value, output| {
                let mut cursor = 0;
                for &at in &escaped {
                    output.push_str(&value[cursor..at - from]);
                    output.push('\\');
                    cursor = at - from;
                }
                output.push_str(&value[cursor..]);
            });
            // A backslash goes before each `<`, which moves with it, as what is after it does.
            self.move_offsets(
                from,
                |offset| offset + escaped.partition_point(|&at| at <= offset),
                |offset| offset + escaped.partition_point(|&at| at < offset),
            );
        }
    }

    /// Serialize phrasing children, returning where the last one begins if it is text.
    ///
    /// `edge` edits the first child if it is text.
    fn phrasing_children<S: AsRef<str>>(
        &mut self,
        document: &Document<S>,
        children: &[NodeId],
        info: &Info,
        edge: &Edge,
    ) -> Result<Option<usize>, Message> {
        let start = self.output.len();
        self.index_stack.push(0);
        let mut index = 0;
        let mut pending = Edge {
            encode: edge.encode,
            tilde: edge.tilde,
        };
        let mut previous = Previous::Start;
        // Where the text children written directly before the current child start.
        let mut run = None;
        // Where the previous child starts if it is a label that `:` can make a definition's,
        // whether it is a footnote reference, and whether it starts the block (#122).
        let mut definition_label = None;
        // A task item's checkbox is written before its paragraph, so the paragraph's first child
        // does not start the line.
        let task = children
            .first()
            .and_then(|&first| document.node(first).unwrap().parent())
            .is_some_and(|parent| self.is_task_paragraph(document, parent));
        for (position, &child) in children.iter().enumerate() {
            let kind = &document.node(child).unwrap().kind;
            // Planning the attention above has checked its options.
            let sequences = self.attention_sequences(document, child).ok().flatten();
            if sequences.is_some() && self.planned(child) == attention::EMPTY {
                index += 1;
                continue;
            }
            *self.index_stack.last_mut().unwrap() = index;
            let before = if self.output.len() == start {
                match &info.before {
                    Before::Literal(value) => Before::Literal(value),
                    Before::Output(lead, range) => Before::Output(lead, range.clone()),
                }
            } else if self.output.ends_with('\n')
                && matches!(kind, EventKind::Html { value, .. }
                if crate::block_parser::html_interrupts_paragraph(
                    value.resolve(document.source()).unwrap().as_bytes(),
                ))
            {
                // Indent the line so it continues the paragraph, keeping the soft or hard break
                // before it, as indented code cannot interrupt a paragraph (#193).
                self.output.push_str("    ");
                Before::Literal(" ")
            } else {
                // The children written so far follow what the container follows, such as the
                // start of a line, so where text sits in its line does not depend on how it is
                // split into nodes. A soft break written first in a task item's paragraph ends
                // the line that holds the checkbox and the space after it, which is not blank,
                // so a line ending in text after it makes a blank line (#369).
                let lead = match &info.before {
                    Before::Literal(_) if task && self.output[start..].starts_with('\n') => " ",
                    Before::Literal(value) => value,
                    Before::Output(..) => "",
                };
                Before::Output(lead, start..self.output.len())
            };
            let text = matches!(kind, EventKind::Text(_));
            let leaf = matches!(
                kind,
                EventKind::Text(_) | EventKind::SoftBreak(_) | EventKind::HardBreak
            );
            let next = children.get(position + 1).copied();
            let mut buffer = [0u8; 5];
            // The next child is written after this one as it is written here, but for the edits
            // this one makes to what is before it, which the next child is not written after.
            let after = self.after_child(
                document,
                children,
                position,
                &Info {
                    before: before.clone(),
                    after: info.after,
                    text_run: None,
                },
                &mut buffer,
                (
                    // The character the child ends with where it is known: attention's closing
                    // marker, code's grave accent and a link's last character.
                    |state| match sequences {
                        Some(sequences) => {
                            let spelling = attention::Spelling::of(state.planned(child));
                            let sequence = sequences[spelling.sequence.min(sequences.len() - 1)];
                            Some(char::from(sequence.as_bytes()[0]))
                        }
                        None if leaf => None,
                        None if matches!(kind, EventKind::Code { .. }) => Some('`'),
                        None => state.link_ends(document, child).map(|([_, last], _)| last),
                    },
                    |state| {
                        let info = Info {
                            before: before.clone(),
                            after: "\0",
                            text_run: run.filter(|_| text),
                        };
                        match sequences {
                            // Attention that is not the last child writes its own closing run last.
                            Some(sequences) => {
                                let spelling = attention::Spelling::of(state.planned(child));
                                let sequence =
                                    sequences[spelling.sequence.min(sequences.len() - 1)];
                                state.output.push(char::from(sequence.as_bytes()[0]));
                                Ok(())
                            }
                            None if leaf => {
                                let plan = state.planned(child);
                                state.write_leaf(document, child, &info, &pending, plan, next)
                            }
                            None => match state.link_ends(document, child) {
                                Some((ends, _)) => {
                                    state.output.extend(ends);
                                    Ok(())
                                }
                                None => state.write_node(document, child, &info),
                            },
                        }
                    },
                ),
            )?;
            let length = self.output.len();
            let info = Info {
                before,
                after,
                text_run: run.filter(|_| text),
            };
            if let Some(sequences) = sequences {
                pending = self.attention(document, child, sequences, &previous)?;
                previous = Previous::Attention;
            } else {
                if let (Previous::Text(_), EventKind::Code { language: None, .. }) =
                    (&previous, kind)
                {
                    self.separate_colon();
                }
                match kind {
                    EventKind::Text(_) | EventKind::SoftBreak(_) | EventKind::HardBreak => {
                        let plan = self.planned(child);
                        self.write_leaf(document, child, &info, &pending, plan, next)?;
                    }
                    _ => self.write_node(document, child, &info)?,
                }
                // Any node can write the `:`, such as inline HTML (#146).
                if self.output[length..].starts_with(':') {
                    match definition_label {
                        // `[^1]:` starts a footnote definition whatever follows, when its
                        // label is one a footnote definition can have.
                        Some((start, true, _))
                            if crate::block_parser::starts_footnote_definition(
                                &self.output.as_bytes()[start..],
                            ) =>
                        {
                            self.escape_at(length);
                        }
                        // `[r]:` starts a definition only if a destination follows, which
                        // can be in later children, so the paragraph is judged once written.
                        // So does a footnote reference whose label, such as `^ 1`, only a
                        // definition can have.
                        Some((_, _, true)) => self.definition_colon = Some(length),
                        _ => {}
                    }
                }
                if text {
                    pending = Edge::default();
                    previous = Previous::Text(length);
                } else if self.output.len() != length {
                    pending = Edge::default();
                    previous = Previous::Other;
                }
            }
            definition_label = self
                .label_end
                .filter(|&(end, _)| {
                    end == self.output.len()
                        && end != length
                        && !self.stack.iter().any(|name| {
                            matches!(name, ConstructName::HeadingAtx | ConstructName::TableCell)
                        })
                })
                .and_then(|(_, footnote)| {
                    // The first child of a paragraph or setext heading starts it, unless the
                    // paragraph is a task item's, whose checkbox is written before it.
                    let block_start = position == 0 && !task && length == self.line_start;
                    // A footnote definition also interrupts a paragraph, so a footnote reference
                    // after a line ending in the block, such as a soft or hard break, can start
                    // one too.
                    let line_start = footnote
                        && length > self.line_start
                        && self.output[..length].ends_with('\n');
                    (block_start || line_start).then_some((length, footnote, block_start))
                });
            if text {
                run = run.or(Some(length));
            } else if self.output.len() != length {
                run = None;
            }
            index += 1;
        }
        self.index_stack.pop();
        Ok(match previous {
            Previous::Text(start) => Some(start),
            _ => None,
        })
    }

    pub fn enter(&mut self, name: ConstructName) {
        if let Some(open) = counted(name) {
            self.open[open] += 1;
        }
        self.stack.push(name);
    }

    pub fn exit(&mut self) {
        if let Some(open) = self.stack.pop().and_then(counted) {
            self.open[open] -= 1;
        }
    }

    pub fn handle<S: AsRef<str>>(
        &mut self,
        document: &Document<S>,
        id: NodeId,
        info: &Info,
    ) -> Result<String, Message> {
        self.write_node(document, id, info)?;
        Ok(core::mem::take(&mut self.output))
    }

    /// Open a node at the current depth, unless it is deeper than `NESTING_DEPTH_LIMIT`, which the
    /// caller returns as an error before writing the node's children. The caller closes the node by
    /// decrementing `depth`; after an error, serializing stops, so it is not closed.
    fn open(&mut self) -> bool {
        let open = self.depth <= NESTING_DEPTH_LIMIT;
        self.depth += usize::from(open);
        open
    }

    /// Record the first node that has no spelling under the document's options.
    pub(super) fn no_spelling_of(&mut self, id: NodeId) {
        self.unwritable.get_or_insert(id);
    }

    /// Whether `kind` has a spelling inside the constructs being written, which `open` counts,
    /// so that no ancestor is looked up and no stack is read: no footnote call in link text, as the parser reads none
    /// there, no break in a table cell or an ATX heading, which are one line, but for a soft
    /// break that unwrapping writes as a space, and no inline code or HTML in a cell that would
    /// end it (contract 1.2 and 3.3). `write_node` asks it of those kinds of leaf alone.
    #[inline]
    fn spells_here(&self, kind: &EventKind<'_>, source: &str) -> bool {
        let [labels, cells, headings] = self.open;
        match kind {
            EventKind::FootnoteReference { .. } => labels == 0,
            EventKind::SoftBreak(_)
                if self.options.line_wrapping == crate::markdown::LineWrapping::Unwrap =>
            {
                true
            }
            EventKind::SoftBreak(_) | EventKind::HardBreak => cells == 0 && headings == 0,
            EventKind::Code { value, .. } => {
                cells == 0
                    || crate::block_parser::table::writable_with_pipes(
                        value.resolve(source).unwrap(),
                    )
            }
            EventKind::Html {
                value,
                block: false,
            } => cells == 0 || crate::stream::cell_html(value.resolve(source).unwrap()),
            _ => unreachable!("write_node asks this of the kinds of leaf a rule is about"),
        }
    }

    /// Escape the character at `position` in place, with a backslash or as a reference, moving the
    /// offsets after it (`moved_output`).
    pub(super) fn escape_at(&mut self, position: usize) {
        let character = self.output[position..]
            .chars()
            .next()
            .expect("an escaped position is a character boundary");
        let mut written = String::new();
        safe::write_literal(&mut written, character, true);
        self.splice(position..position + character.len_utf8(), &written);
    }

    /// Replace `output[range]` with `replacement`, moving the offsets after it (`moved_output`).
    pub(super) fn splice(&mut self, range: core::ops::Range<usize>, replacement: &str) {
        let (at, removed) = (range.start, range.len());
        self.output.replace_range(range, replacement);
        self.moved_output(at, removed, replacement.len());
    }

    /// Move the offsets into the output that the writer has recorded and reads later, after an
    /// edit replaced `removed` bytes at `at` with `added`, so that no edit leaves one where it
    /// no longer is: what is after the edit moves with it, a byte or start at `at` moves with an
    /// insertion there and is where a replacement starts, and an open email whose `<` it
    /// replaced is dropped. No other offset is inside what an edit replaces, as each replaces a
    /// character, or a run of markers or tildes, that no recorded offset is at. Each list of them
    /// is in output order, so only its entries after `at` are visited, which edits near the end
    /// of the output, as those of the text being written are, reach at once.
    pub(super) fn moved_output(&mut self, at: usize, removed: usize, added: usize) {
        if removed == 0 && added == 0 {
            return;
        }
        let end = at + removed;
        let open = self.open_emails.partition_point(|&offset| offset < at);
        let kept = self.open_emails.partition_point(|&offset| offset < end);
        self.open_emails.drain(open..kept);
        // A position of a byte, or the start of what is written: one at `at` moves with an
        // insertion, and is where a replacement starts.
        let start = |offset: usize| {
            if offset < at || offset == at && removed > 0 {
                offset
            } else {
                debug_assert!(offset >= end, "no offset is inside what an edit replaces");
                offset - removed + added
            }
        };
        // The end of what is written, which an insertion at it does not move.
        let finish = |offset: usize| {
            if offset <= at {
                offset
            } else {
                debug_assert!(offset >= end, "no offset is inside what an edit replaces");
                offset - removed + added
            }
        };
        self.move_offsets(at, start, finish);
    }

    /// Move the recorded offsets after `from` (`moved_output`), positions and starts with
    /// `start` and ends with `finish`. The lines of block quotes (`quote_lines`), which start HTML
    /// blocks, and the definition a paragraph follows (`joined_definition`) are before every
    /// edit made while they are recorded, and `indent_lines`, which moves output before them,
    /// moves the lines itself. `rewrite` leaves the starts of the quotes being written
    /// (`quote_starts`) where they are, as each of its callers rewrites the output from a place in
    /// the block being written, which is after the start of every quote that holds it.
    fn move_offsets(
        &mut self,
        from: usize,
        start: impl Fn(usize) -> usize,
        finish: impl Fn(usize) -> usize,
    ) {
        let first = self.open_emails.partition_point(|&offset| offset < from);
        for offset in &mut self.open_emails[first..] {
            *offset = start(*offset);
        }
        let first = self.email_escapes.partition_point(|&offset| offset < from);
        for offset in &mut self.email_escapes[first..] {
            *offset = start(*offset);
        }
        let first = self.open_labels.partition_point(|label| label.end < from);
        for label in &mut self.open_labels[first..] {
            label.start = start(label.start);
            label.text_end = finish(label.text_end);
            label.end = finish(label.end);
        }
        let first = self.runs.partition_point(|run| run.start < from);
        for run in &mut self.runs[first..] {
            run.start = start(run.start);
        }
        if let Some((end, _)) = &mut self.label_end {
            *end = finish(*end);
        }
        // What is written at a quote's start is its content, so an insertion there leaves it.
        let first = self.quote_starts.partition_point(|&offset| offset < from);
        for offset in &mut self.quote_starts[first..] {
            *offset = finish(*offset);
        }
        if let Some(colon) = &mut self.definition_colon {
            *colon = start(*colon);
        }
        self.line_start = start(self.line_start);
        self.phrasing_start = start(self.phrasing_start);
    }

    fn write_node<S: AsRef<str>>(
        &mut self,
        document: &Document<S>,
        id: NodeId,
        info: &Info,
    ) -> Result<(), Message> {
        if !self.open() {
            return Err(nesting_too_deep());
        }
        let node = document
            .node(id)
            .expect("serialization uses existing arena nodes");
        let source = document.source();
        if matches!(
            node.kind,
            EventKind::FootnoteReference { .. }
                | EventKind::SoftBreak(_)
                | EventKind::HardBreak
                | EventKind::Code { .. }
                | EventKind::Html { block: false, .. }
        ) && !self.spells_here(&node.kind, source)
        {
            self.no_spelling_of(id);
        }
        let result = match &node.kind {
            EventKind::Start(tag) => match tag {
                Tag::Document { frontmatter, .. } => {
                    if let Some(body) = frontmatter {
                        let syntax = document.syntax(id);
                        let (info, fence) = match &syntax {
                            // Without recorded fences, frontmatter is written with `---`.
                            Some(NodeSyntax::Frontmatter { info, fence, .. }) => {
                                (info.resolve(source).unwrap(), *fence)
                            }
                            _ => (
                                "",
                                crate::CodeFence {
                                    character: '-',
                                    length: 3,
                                    indent: 0,
                                },
                            ),
                        };
                        self.frontmatter(body.resolve(source).unwrap(), info, fence)?;
                        if flow_children(document, id).next().is_some() {
                            self.output.push_str("\n\n");
                        }
                    }
                    let start = self.output.len();
                    let first = flow_children(document, id).next();
                    if flow_children(document, id)
                        .all(|child| is_phrasing(&document.node(child).unwrap().kind))
                    {
                        // An inline document is written as a paragraph's content, so its text
                        // is escaped as a paragraph's is, every `*` and `_` that a run could
                        // touch with it, which the runs of its attention are planned and checked
                        // for.
                        self.enter(ConstructName::Phrasing);
                        let written = self.container_phrasing(document, id, info);
                        self.exit();
                        written?;
                        // Its end is that of the children written, as what writes nothing
                        // after a hard break leaves the break at the end.
                        let children = self.written_children(document, id);
                        self.inline_document_end(document, children.iter().copied());
                        self.done_with(children);
                    } else {
                        self.container_flow(document, id)?;
                    }
                    // A first line of `---` or `+++` opens frontmatter if a later line, such as
                    // another rule, a line of text or a line of code, closes it. A `---` rule is
                    // written with `*` then (#236), and text, whose `-` is escaped already where
                    // it would start a rule or underline, gets its first `+` escaped (#244).
                    if frontmatter.is_none()
                        && crate::block_parser::frontmatter::scan(self.output.as_bytes(), start)
                            .is_some()
                    {
                        if first.is_some_and(|first| {
                            matches!(document.node(first).unwrap().kind, EventKind::Rule)
                        }) {
                            self.splice(start..start + 3, "***");
                        } else if self.parse.frontmatter {
                            self.splice(start..start, "\\");
                        }
                    }
                    Ok(())
                }
                Tag::Paragraph { .. } => self.paragraph(document, id, info),
                Tag::Heading(level) => self.heading(document, id, *level),
                Tag::BlockQuote => self.blockquote(document, id),
                Tag::List { start, .. } => self.list(document, id, start.is_some()),
                Tag::Item { .. } => self.list_item(document, id),
                Tag::Emphasis | Tag::Strong | Tag::Delete => {
                    // Attention written on its own (`to_markdown_node`) is written as the inline
                    // document that holds only it is, and opened by `attention`, so it is not
                    // counted twice. No edit puts attention among blocks, as a root holds
                    // phrasing or blocks, never both (#231, #336).
                    self.depth -= 1;
                    let written = self.inline_content(document, id, info);
                    self.depth += 1;
                    // Attention that writes no character, as with no children, is written as
                    // nothing, which reads back as no attention. Normalizing removes it from a
                    // child list, but never the root of a detached tree, so it has no spelling
                    // there (#351).
                    if self.planned(id) == attention::EMPTY {
                        self.no_spelling_of(id);
                    }
                    written
                }
                Tag::Link(target) | Tag::Image(target) => {
                    let image = matches!(tag, Tag::Image(_));
                    let (destination, title) = match self.written_target(document, id, target) {
                        Ok(written) => written,
                        Err(definition) => {
                            let reference = target
                                .reference()
                                .expect("only a reference has no destination");
                            let label = reference.label.resolve(source).unwrap();
                            // An unbound reference reads back as text however it is written, so
                            // one whose label does not fit its form is written as a full one.
                            // With `ParseOptions::unbound_references`, it reads back as a
                            // reference, so it is written as a bound one is, and one whose label
                            // is too long to make one has no spelling.
                            let unbound_references = self.parse.unbound_references;
                            let unfit =
                                definition.is_none() && !crate::node_syntax::label_fits(label);
                            // With unbound references and footnotes, a label that is a footnote
                            // call's makes no full reference after a `]`
                            // (`InlineParser::call_label`).
                            let call = unbound_references
                                && self.parse.footnote
                                && reference.kind == ReferenceKind::Full
                                && call_label(label);
                            if unfit && unbound_references || call {
                                self.no_spelling_of(id);
                            }
                            let kind = if unfit {
                                ReferenceKind::Full
                            } else {
                                reference.kind
                            };
                            if self.reference(
                                document,
                                id,
                                kind,
                                label,
                                image,
                                info.after,
                                definition.is_some() || unbound_references,
                            )? {
                                self.depth -= 1;
                                return Ok(());
                            }
                            Self::definition_target(
                                document,
                                definition.expect("an unbound reference is written"),
                            )
                        }
                    };
                    self.resource(document, id, destination, title, image)
                }
                Tag::Table { .. } => self.render_table(document, id),
                Tag::TableRow => self.render_table_row(document, id),
                Tag::TableCell => self.container_phrasing(document, id, info),
                Tag::TableHead | Tag::TableBody => {
                    let rows = flow_children(document, id).map(|row| (row, false));
                    self.render_table_rows(document, rows, None)
                }
                Tag::FootnoteDefinition { identifier, label } => {
                    let label = label
                        .as_ref()
                        .unwrap_or(identifier)
                        .resolve(source)
                        .unwrap();
                    self.output.push_str("[^");
                    self.output.push_str(label);
                    self.output.push_str("]:");
                    if flow_children(document, id).next().is_some() {
                        let position = self.position;
                        let width = label.len() + 5;
                        let next_line = self.footnote_plan(document, id, position, width);
                        self.frames
                            .push(super::plan::footnote_frame(position, width, next_line));
                        self.output.push(if next_line { '\n' } else { ' ' });
                        let start = self.output.len();
                        let result = self.container_flow(document, id);
                        self.frames.pop();
                        result?;
                        self.indent_lines(start, |line, index, blank, output| {
                            if (next_line || index > 0) && !blank {
                                output.push_str("    ");
                            }
                            output.push_str(line);
                        });
                    }
                    Ok(())
                }
            },
            EventKind::Text(text) => self.text(text.resolve(source).unwrap(), info),
            // A soft break is a line ending, which is LF whatever value a constructed one has.
            // First in a task item's paragraph, it follows the checkbox and its space, which the
            // parser reads as the line's trailing whitespace, so it is written as it is, unless
            // unwrapping writes it as a space, as any other.
            EventKind::SoftBreak(_)
                if self.options.line_wrapping != crate::markdown::LineWrapping::Unwrap
                    && node.parent().is_some_and(|parent| {
                        document.node(parent).unwrap().first_child() == Some(id)
                            && self.is_task_paragraph(document, parent)
                    }) =>
            {
                self.output.push('\n');
                Ok(())
            }
            // In image text, where a line ending in text is written as a reference, a soft break
            // is written as a line ending (`ImageBreak`). It is in the image's label or in link
            // text in it, the innermost context.
            EventKind::SoftBreak(_)
                if match self.stack.last() {
                    Some(ConstructName::ImageLabel) => true,
                    Some(ConstructName::Label) => self.stack.contains(&ConstructName::ImageLabel),
                    _ => false,
                } =>
            {
                self.enter(ConstructName::ImageBreak);
                let written = self.text("\n", info);
                self.exit();
                written
            }
            EventKind::SoftBreak(_) => self.text("\n", info),
            EventKind::HardBreak => {
                self.hard_break();
                Ok(())
            }
            EventKind::Rule => self.thematic_break(),
            EventKind::Code { value, language } => {
                let value = value.resolve(source).unwrap();
                // Code without a value has no spelling, as a run of backticks with nothing
                // between reads back as text. Normalizing removes it, but not yet directly in an
                // inline document (#347).
                if value.is_empty() {
                    self.no_spelling_of(id);
                }
                self.inline_code(
                    value,
                    language
                        .as_ref()
                        .map(|language| language.resolve(source).unwrap()),
                );
                Ok(())
            }
            EventKind::CodeBlock { value, info, .. } => {
                let value = value.resolve(source).unwrap();
                let info = info.as_ref().map(|info| info.resolve(source).unwrap());
                let fence = core::mem::take(&mut self.fence_code);
                self.code(value, info, fence)
            }
            EventKind::Html { value, block: true } => {
                let value = value.resolve(source).unwrap();
                self.html_block(document, id);
                self.output.push_str(value);
                Ok(())
            }
            // A cell holds no HTML with a line ending, and its `|` are written escaped (#477).
            EventKind::Html { value, .. } if self.stack.contains(&ConstructName::TableCell) => {
                super::handle::push_piped(&mut self.output, value.resolve(source).unwrap(), true);
                Ok(())
            }
            EventKind::Html { value, .. } => {
                self.inline_html(document, value.resolve(source).unwrap());
                Ok(())
            }
            EventKind::Definition {
                label,
                destination,
                title,
            } => {
                let start = self.output.len();
                self.definition(
                    label.resolve(source).unwrap(),
                    destination.resolve(source).unwrap(),
                    title.as_ref().map(|value| value.resolve(source).unwrap()),
                )?;
                // A line of its title that would read back as a delimiter row under the line
                // before it would make the definition a table, so it is escaped, as in a
                // paragraph (#264). Its first line, which starts with `[`, is no delimiter row.
                self.escape_delimiter_rows(document, start, None, None);
                Ok(())
            }
            EventKind::FootnoteReference { identifier, label } => {
                let identifier = identifier.resolve(source).unwrap();
                let label = label
                    .as_ref()
                    .map_or(identifier, |label| label.resolve(source).unwrap());
                let start = self.output.len();
                self.output.push_str("[^");
                // In a cell, it is written so that it binds there (#209).
                if self.stack.contains(&ConstructName::TableCell) {
                    if !self.write_cell_label(start, label, Some(identifier)) {
                        self.no_spelling_of(id);
                    }
                } else {
                    self.output.push_str(label);
                }
                self.output.push(']');
                self.label_end = Some((self.output.len(), true));
                Ok(())
            }
            EventKind::Separator { .. } => Ok(()),
            EventKind::End(_) => unreachable!("arena nodes store starts and leaves only"),
        };
        self.depth -= 1;
        result
    }

    /// Check that HTML block `id` starts where it is written at a column it fits, and record the
    /// spaces before `>` that its line takes for that, which `blockquote` writes (`html_spaces`).
    fn html_block<S: AsRef<str>>(&mut self, document: &Document<S>, id: NodeId) {
        match self.html_spaces(document, id, self.position) {
            Some(0) => {}
            Some(spaces) => self.quote_lines.push((self.output.len(), spaces)),
            None => self.no_spelling_of(id),
        }
    }

    fn render_table<S: AsRef<str>>(
        &mut self,
        document: &Document<S>,
        id: NodeId,
    ) -> Result<(), Message> {
        // Each row, in a head or body, a level between it and the table.
        let rows = flow_children(document, id)
            .flat_map(|group| flow_children(document, group).map(|row| (row, true)));
        self.render_table_rows(document, rows, Some(id))
    }

    /// Write `rows`, each with the cells it has, or one empty cell for a row of none, and, for the
    /// rows of `table`, the first as its head, which defines its columns, and the table's
    /// delimiter row after it, with a cell for each column, aligned as the table aligns it, or
    /// not where it has no alignment for it, as normalizing gives it.
    fn render_table_rows<S: AsRef<str>>(
        &mut self,
        document: &Document<S>,
        rows: impl Iterator<Item = (NodeId, bool)>,
        table: Option<NodeId>,
    ) -> Result<(), Message> {
        let alignments = table.map(|table| table_alignments(document, table));
        let mut columns = 1;
        // The cells that the rows written lack, which a limit caps (`table_full`).
        let mut padded = 0;
        for (index, (row, grouped)) in rows.enumerate() {
            if index > 0 {
                self.output.push('\n');
            }
            // A row in a head or body opens that first, a level between the row and the table.
            if grouped && !self.open() || !self.open() {
                return Err(nesting_too_deep());
            }
            let start = self.output.len();
            let cells = flow_children(document, row).count().max(1);
            let head = index == 0 && alignments.is_some();
            if head {
                columns = cells;
            } else if let Some(table) = table {
                // The parser ends the table before this row once the rows before it lack too
                // many cells, so the row has no spelling in it.
                if padded > crate::block_parser::PADDED_CELL_COUNT_LIMIT {
                    self.no_spelling_of(table);
                }
                padded += columns.saturating_sub(cells);
            }
            self.render_table_row(document, row)?;
            self.depth -= 1 + usize::from(grouped);
            if let (true, Some(alignments)) = (head, alignments) {
                // A head row shaped like a delimiter row would read back as the delimiter row of
                // a table headed by the line before it, which a paragraph or definition can
                // continue to, so its first cell starts with an escape. Every cell of such a row
                // is `-` with optional colons, so the first starts after `| `, or after the line
                // tabulations that start a row written without its first pipe, which no reference
                // spells (#403).
                if crate::block_parser::delimiter_row(&self.output.as_bytes()[start..]) {
                    let skipped = self.output.as_bytes()[start..]
                        .iter()
                        .take_while(|&&byte| matches!(byte, b'|' | b' ' | 0x0b))
                        .count();
                    self.escape_at(start + skipped);
                }
                self.output.push_str("\n| ");
                for index in 0..columns {
                    if index > 0 {
                        self.output.push_str(" | ");
                    }
                    self.output.push_str(
                        match alignments.get(index).copied().unwrap_or(AlignKind::None) {
                            AlignKind::Left => ":---",
                            AlignKind::Right => "---:",
                            AlignKind::Center => ":---:",
                            AlignKind::None => "---",
                        },
                    );
                }
                self.output.push_str(" |");
            }
        }
        Ok(())
    }

    /// Write `row` with its cells, or one empty cell for a row of none, which cannot be written.
    fn render_table_row<S: AsRef<str>>(
        &mut self,
        document: &Document<S>,
        row: NodeId,
    ) -> Result<(), Message> {
        let row_start = self.output.len();
        self.output.push_str("| ");
        // A row of no cells is written as one empty cell, `|  |`.
        for (index, cell) in flow_children(document, row).enumerate() {
            if index > 0 {
                self.output.push_str(" | ");
            }
            self.enter(ConstructName::TableCell);
            self.enter(ConstructName::Phrasing);
            if !self.open() {
                return Err(nesting_too_deep());
            }
            let cell_start = self.output.len();
            self.container_phrasing(document, cell, &Info::new("", ""))?;
            // A pipe takes the line tabulations after it, as a space, and no reference spells
            // one, as `&#xB;` reads as U+FFFD, so a cell that starts with one is written first in
            // its row without a pipe before it, as the parser gives it, and has no spelling
            // after another (#403).
            if self.output.as_bytes().get(cell_start) == Some(&0x0b) {
                if index == 0 {
                    self.splice(row_start..cell_start, "");
                } else {
                    self.no_spelling_of(cell);
                }
            }
            self.depth -= 1;
            self.exit();
            self.exit();
        }
        self.output.push_str(" |");
        Ok(())
    }

    // Transform only the newly written range; nested formatting reuses this buffer after its children finish.
    pub(super) fn rewrite(
        &mut self,
        start: usize,
        transform: impl FnOnce(&mut String, &mut String),
    ) {
        let mut scratch = core::mem::take(&mut self.scratch);
        scratch.clear();
        scratch.push_str(&self.output[start..]);
        self.output.truncate(start);
        transform(&mut scratch, &mut self.output);
        self.scratch = scratch;
    }

    /// Rewrite each line of the output from `start` with `map`, which is given the line, its
    /// index, and whether it is empty, and writes the line last. The lines that a block quote
    /// being written records spaces for (`quote_lines`) are moved with their lines, so that it
    /// counts them where they end up.
    pub fn indent_lines(&mut self, start: usize, map: impl Fn(&str, usize, bool, &mut String)) {
        let moved = self
            .quote_lines
            .partition_point(|&(offset, _)| offset < start);
        let mut lines = core::mem::take(&mut self.quote_lines);
        let mut pending = lines[moved..].iter_mut().peekable();
        self.rewrite(start, |value, output| {
            let mut from = 0;
            let mut line = 0;
            // The last line counts as blank only where the whole value is empty, as a value ending
            // in a line ending has nothing after it that its container would indent.
            let mut write =
                |slice: &str, end: usize, line: usize, blank: bool, output: &mut String| {
                    map(slice, line, blank, output);
                    let content = output.len() - slice.len();
                    while let Some(entry) =
                        pending.next_if(|&&mut (offset, _)| offset - start <= end)
                    {
                        entry.0 = content + (entry.0 - start - (end - slice.len()));
                    }
                };
            for ending in line_endings(value) {
                let slice = &value[from..ending.start];
                write(slice, ending.start, line, slice.is_empty(), output);
                output.push_str(&value[ending.clone()]);
                from = ending.end;
                line += 1;
            }
            write(&value[from..], value.len(), line, value.is_empty(), output);
        });
        self.quote_lines = lines;
    }

    /// Whether flow child `right` of `parent` is a paragraph or setext heading whose first line
    /// would start an HTML block, after `left`, a definition. It has no other spelling than on the
    /// line after the definition, which leaves the parser's paragraph open to continue with it,
    /// indented so it starts no block (#193), so the join between them is a line ending, even
    /// where it would otherwise be a blank line, which then shows no list loose (#420).
    fn continues_definition<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        parent: NodeId,
        left: NodeId,
        right: NodeId,
    ) -> bool {
        matches!(
            document.node(left).unwrap().kind,
            EventKind::Definition { .. }
        ) && match document.node(right).unwrap().kind {
            EventKind::Start(Tag::Paragraph { .. }) => true,
            EventKind::Start(Tag::Heading(_)) => {
                self.setext_heading(document, parent, Some(left), right)
            }
            _ => false,
        } && starts_with_block_html(
            document,
            flow_children(document, right),
            self.options.line_wrapping == LineWrapping::Unwrap,
        )
    }

    pub(super) fn default_separator<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        left: NodeId,
        right: NodeId,
        parent: NodeId,
        spread: bool,
    ) -> &'static str {
        let left_kind = &document.node(left).unwrap().kind;
        let unclosed = self.takes_blank_line(document, left);
        if unclosed {
            return "\n";
        }
        if self.continues_definition(document, parent, left, right) {
            return "\n";
        }
        if in_list(document, parent) {
            // A block that would otherwise continue the one before it, or a block quote or table
            // after another, needs a blank line. That blank line makes the item read back spread, though
            // a list or footnote definition takes it into its span (#157), so `spreads_item`
            // writes the item's other blocks spread too, and `Document::normalize` makes a tight
            // list with such an item loose (#168).
            let setext = |heading| self.setext_heading(document, parent, Some(left), heading);
            if needs_blank_line(document, left, right, setext) {
                return "\n\n";
            }
            // A line of `>` alone ends a block quote's last paragraph, through any lists and
            // footnote definitions in the quote, without a blank line in the item, so the item
            // stays tight: `- > p\n  >\n  p` (#154) and `- > - p\n  >\n  p` (#421). After a list
            // or footnote definition whose last blocks lead to such a quote, `blockquote` writes
            // that line as the quote's last (`quote_end_within`, #474). In a loose list, a blank
            // line is written after any list that a block which cannot interrupt a paragraph
            // follows.
            let continues = || continues_lazily(document, right, setext);
            match left_kind {
                EventKind::Start(Tag::List { .. })
                    if !in_tight_list(document, parent) && continues() =>
                {
                    return "\n\n";
                }
                EventKind::Start(Tag::BlockQuote)
                    if !spread && ends_in_paragraph(document, left) && continues() =>
                {
                    return QUOTE_END;
                }
                _ => {}
            }
            return if spread { "\n\n" } else { "\n" };
        }
        "\n\n"
    }

    /// The block quote that flow child `left` of `parent` ends with, through its last blocks
    /// (`quote_ending`), which is written with a line of `>` alone as its last line where
    /// `default_separator` joins `left` to flow child `right` with a single line ending though
    /// `right` would lazily continue the quote's paragraph: `left` is a list, of a tight list's
    /// item, or a footnote definition, in an item whose blocks are not joined by blank lines
    /// (`spread` is false). That line ends the paragraph within the quote, so `right` follows on
    /// the next line, and `needs_blank_line` finds no blank line needed. It is found before `left`
    /// is written, which the line is part of.
    fn quote_end_within<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        parent: NodeId,
        left: NodeId,
        right: NodeId,
        spread: bool,
    ) -> Option<NodeId> {
        let fits = match document.node(left).unwrap().kind {
            EventKind::Start(Tag::List { .. }) => in_tight_list(document, parent),
            EventKind::Start(Tag::FootnoteDefinition { .. }) => true,
            _ => false,
        };
        if !fits || spread || !in_list(document, parent) || self.takes_blank_line(document, left) {
            return None;
        }
        let setext = |heading| self.setext_heading(document, parent, Some(left), heading);
        continues_lazily(document, right, setext)
            .then(|| quote_ending(document, left))
            .flatten()
    }

    /// Whether heading `heading`, a flow child of `parent` after flow child `before`, if any, is
    /// written as a setext heading, as only one with a line ending in its text must be
    /// (`format_heading_as_setext`). In an item of a tight list, a setext heading after a block it
    /// would otherwise continue, as `needs_blank_line` finds, could be written only after a blank
    /// line, which would make the list loose. An ATX heading interrupts a paragraph and ends the
    /// containers it would lazily continue, so a heading is written ATX there, with a line ending
    /// in its text written as `&#xA;`, unless it holds a soft or hard break, which only a setext
    /// heading can write, and for which `Document::normalize` makes the list loose instead:
    /// `- a\n  # h&#xA;i\n- q` (#168).
    fn setext_heading<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        parent: NodeId,
        before: Option<NodeId>,
        heading: NodeId,
    ) -> bool {
        format_heading_as_setext(document, heading, self)
            && !(in_tight_list(document, parent)
                && before
                    .is_some_and(|before| needs_blank_line(document, before, heading, |_| true))
                && !heading_as_setext(
                    document,
                    heading,
                    self.options.line_wrapping == LineWrapping::Unwrap,
                    true,
                ))
    }

    /// Whether code in `parent` after `before` needs a fence whatever the options: as
    /// [`fences_code`] says, or as the first block of an item whose list has no bullet that
    /// reads back with the code indented.
    fn fences<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        parent: NodeId,
        before: Option<NodeId>,
        code: NodeId,
        spread: bool,
    ) -> bool {
        self.fences_code(document, parent, before, code, spread)
            // Indented code after it would continue it, so of a run of code that can be written
            // indented, all but the last are fenced (#157).
            || flow_next(document, code).is_some_and(|next| indentable_code(document, next, self))
            || before.is_none()
                && document
                    .node(parent)
                    .unwrap()
                    .parent()
                    .is_some_and(|list| self.fenced_lists.contains(&list))
    }

    /// Whether flow child `id` of `parent`, after flow child `before`, if any, is code written
    /// indented. `spread` is whether `parent`'s blocks are joined by blank lines, as for
    /// `fences_code`.
    pub(super) fn indented_code<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        parent: NodeId,
        spread: bool,
        before: Option<NodeId>,
        id: NodeId,
    ) -> bool {
        if let EventKind::CodeBlock { value, info, .. } = &document.node(id).unwrap().kind {
            !self.fences(document, parent, before, id, spread)
                && format_code_as_indented(
                    trim_terminal_ending(value.resolve(document.source()).unwrap()),
                    info.is_none(),
                    self,
                )
        } else {
            false
        }
    }

    /// No JS equivalent.
    pub fn new(options: &'a Options) -> Self {
        State {
            output: String::new(),
            scratch: String::new(),
            escapes: Vec::new(),
            email_candidates: Vec::new(),
            applied: Vec::new(),
            email_escapes: Vec::new(),
            open_emails: Vec::new(),
            literal_markers: Vec::new(),
            defer_literals: false,
            attention_plan: Vec::new(),
            local: Local::arena(),
            runs: Vec::new(),
            phrasing_start: 0,
            runs_planned: None,
            bullet_current: None,
            bullet_last_used: None,
            bullet_plan: Vec::new(),
            fenced_lists: Vec::new(),
            child_lists: Vec::new(),
            planning: attention::Scratch::default(),
            index_stack: Vec::new(),
            options,
            parse: ParseOptions::default(),
            stack: Vec::new(),
            open: [0; 3],
            serialization_root: None,
            in_place: false,
            bindings: None,
            tree: None,
            key: Scratch::default(),
            line_start: 0,
            line_block: None,
            tag_line: None,
            label_end: None,
            definition_colon: None,
            fence_code: false,
            atx_heading: false,
            rule_after_text: false,
            quote_ends: Vec::new(),
            joined_definition: None,
            task_item: None,
            depth: 0,
            unwritable: None,
            misfit: false,
            position: Position::default(),
            frames: Vec::new(),
            last_item: None,
            quote_lines: Vec::new(),
            quote_starts: Vec::new(),
            plans: super::plan::Plans::default(),
            shapes: core::cell::RefCell::new(Vec::new()),
            loose_spreads: core::cell::RefCell::new(Vec::new()),
            silent: core::cell::RefCell::new(Vec::new()),
            may_write_nothing: false,
            looseness: Vec::new(),
            open_labels: Vec::new(),
            guard_ticks: alloc::collections::BTreeMap::new(),
            guard_angle: 0,
            guard_free: 1,
        }
    }

    /// Record `label`, written as the text of a reference, which may leave something open, and
    /// guard the rest of its block.
    pub(super) fn open_label(&mut self, label: OpenLabel) {
        for &size in &label.ticks {
            *self.guard_ticks.entry(size).or_default() += 1;
        }
        while self.guard_ticks.contains_key(&self.guard_free) {
            self.guard_free += 1;
        }
        self.guard_angle += usize::from(label.angle);
        self.open_labels.push(label);
    }

    /// Drop the labels in `open_labels[first..]`, and count them out of the guards.
    fn drop_labels(&mut self, first: usize) {
        for label in self.open_labels.drain(first..) {
            for size in &label.ticks {
                let count = self
                    .guard_ticks
                    .get_mut(size)
                    .expect("labels are counted in");
                *count -= 1;
                if *count == 0 {
                    self.guard_ticks.remove(size);
                    self.guard_free = self.guard_free.min(*size);
                }
            }
            self.guard_angle -= usize::from(label.angle);
        }
    }

    /// Whether a code span of `content` is padded with a space at either end, which the parser
    /// strips, after labels that hold a `<` (`OpenLabel`), as an autolink that one starts could
    /// otherwise run on through the code's opening backticks to a `>` in it: in a cell, a label's
    /// `<mailto:a\|b@c?` is an address whose query runs on so (#477). No autolink holds a space, so
    /// the space after the backticks ends it. Only code that holds a `>` is padded, as only a `>`
    /// completes one, and that code holds a character that is not a space, so the parser strips
    /// the padding. Inline HTML in the label is not ended so, which `close_labels` checks.
    pub(super) fn pads_code(&self, content: &str) -> bool {
        self.guard_angle > 0 && content.contains('>')
    }

    /// The size of the delimiter of a code span of `content`, which no backtick run in it has. After
    /// labels that the rest of the block keeps open (`OpenLabel`), no run of theirs has it either:
    /// it is the smallest size that neither the code nor a label holds a run of. Every size below
    /// `guard_free` is a label's, so it is looked for from there, a step for each size that one of
    /// them holds a run of, which takes time linear in the delimiter it finds. That is no longer
    /// than the delimiter of the code in a source whose labels read as they are written, as that
    /// has a size that neither holds a run of, so writing a parsed document does not grow its code.
    pub(super) fn code_delimiter(&self, content: &str) -> usize {
        if self.guard_ticks.is_empty() {
            return super::util::scan::delimiter_size(content, b'`');
        }
        let mut runs: Vec<usize> = super::util::scan::marker_runs(content.as_bytes(), b'`')
            .map(|run| run.len())
            .collect();
        runs.sort_unstable();
        runs.dedup();
        let mut size = self.guard_free;
        while runs.binary_search(&size).is_ok() || self.guard_ticks.contains_key(&size) {
            size += 1;
        }
        size
    }

    /// Check the labels in `open_labels[first..]` against the rest of their block, which is
    /// written, and drop them: a backtick run after a label of a size that the label leaves a run
    /// of open, or a `<` in the label that the output from it to the end of the block completes
    /// as an autolink or HTML after the label ends, would close what the label leaves open, and
    /// the reference has no spelling there. The check is conservative, as it asks of every `<`,
    /// though one that the label closes itself closes nothing after it. It reads the block once
    /// for all of its labels, so that it takes time linear in the block.
    fn close_labels(&mut self, first: usize) {
        if self.open_labels.len() == first {
            return;
        }
        let labels = &self.open_labels[first..];
        let output = self.output.as_bytes();
        let start = labels[0].start;
        // Where the last backtick run of each size starts.
        let mut last = alloc::collections::BTreeMap::new();
        for run in super::util::scan::marker_runs(&output[start..], b'`') {
            last.insert(run.len(), start + run.start);
        }
        let ticks = labels.iter().find(|label| {
            label
                .ticks
                .iter()
                .any(|size| last.get(size).is_some_and(|&at| at >= label.end))
        });
        let angle = closes_after(
            output,
            labels,
            self.parse.html_tag_namespaces,
            self.stack.contains(&ConstructName::TableCell),
        );
        if let Some(node) = ticks.map(|label| label.node).or(angle) {
            self.no_spelling_of(node);
        }
        self.drop_labels(first);
    }

    /// The definition the reference `id` is bound to, and whether it is the one the reference
    /// reads back bound to once written: the first of its label in the subtree being written. A
    /// reference bound elsewhere is written as a resource to where it leads, and an unbound one,
    /// which reads back as text, as a reference.
    fn binding<S: AsRef<str>>(
        &mut self,
        document: &Document<S>,
        id: NodeId,
    ) -> Option<(NodeId, bool)> {
        let cx = document.context();
        let (bindings, key) = self.written_bindings(document);
        let kind = &cx.nodes[id.index()].kind;
        let definition = bindings.tree.definition_of(cx, kind, key)?;
        let Some(written) = &mut bindings.written else {
            return Some((definition, true));
        };
        let first = written.definition_of(cx, kind, key);
        Some((definition, first == Some(definition)))
    }

    /// The definitions that references in the tree being written, and in what is written, bind
    /// to, found on first use, and the key to look them up with.
    fn written_bindings<S: AsRef<str>>(
        &mut self,
        document: &Document<S>,
    ) -> (&mut WrittenBindings<'a>, &mut Scratch) {
        let cx = document.context();
        let root = self.serialization_root.unwrap_or(cx.root);
        let in_place = self.in_place;
        let given = &mut self.tree;
        let bindings = self.bindings.get_or_insert_with(|| {
            // A subtree that is not a whole tree, whose root has a parent, is written with the
            // references that the first definitions of their labels in it bind, but where it is
            // written as in its place, where they bind as in the tree.
            let whole = in_place || document.node(root).unwrap().parent().is_none();
            WrittenBindings {
                tree: given
                    .take()
                    .unwrap_or_else(|| Lookup::new(cx, document.tree_root(root))),
                written: (!whole).then(|| Lookup::new(cx, root)),
            }
        });
        (bindings, &mut self.key)
    }

    /// Whether `label`, written as a full reference's label, binds once written: it is a label,
    /// and a definition written with it has that label. With
    /// `ParseOptions::unbound_references`, every label makes a reference, bound or not, but,
    /// with footnotes, a footnote call's, which is the call (`InlineParser::call_label`).
    pub(super) fn label_binds<S: AsRef<str>>(
        &mut self,
        document: &Document<S>,
        label: &str,
    ) -> bool {
        if !crate::node_syntax::valid_label(label, true) {
            return false;
        }
        if self.parse.unbound_references {
            return !(self.parse.footnote && call_label(label));
        }
        let cx = document.context();
        let (bindings, key) = self.written_bindings(document);
        bindings
            .written
            .as_mut()
            .unwrap_or(&mut bindings.tree)
            .definition(cx, label, key)
            .is_some()
    }

    /// Whether a footnote call labelled `label`, as written, would read back calling a footnote
    /// definition: one that what is written binds it to, or, with
    /// `ParseOptions::unbound_references`, any whose identifier, which drops the whitespace at
    /// the label's ends, is not empty and holds none, as the parser reads one.
    pub(super) fn calls_footnote<S: AsRef<str>>(
        &mut self,
        document: &Document<S>,
        label: &str,
    ) -> bool {
        let identifier = crate::util::normalize_identifier::normalize_identifier(label);
        if self.parse.unbound_references {
            return crate::inline_parser::identifies(&identifier);
        }
        let cx = document.context();
        let bindings = self
            .bindings
            .as_mut()
            .expect("a reference is looked up before it is written");
        bindings
            .written
            .as_mut()
            .unwrap_or(&mut bindings.tree)
            .footnote_definition(cx, &identifier, &mut self.key)
            .is_some()
    }

    /// The destination and title of definition `id`.
    fn definition_target<S: AsRef<str>>(
        document: &Document<S>,
        id: NodeId,
    ) -> (&str, Option<&str>) {
        let source = document.source();
        let EventKind::Definition {
            destination, title, ..
        } = &document.node(id).unwrap().kind
        else {
            unreachable!("a binding is a definition")
        };
        (
            destination.resolve(source).unwrap(),
            title.as_ref().map(|value| value.resolve(source).unwrap()),
        )
    }

    /// The destination and title link or image `id`, of `target`, is written with as a resource:
    /// its own, or those of the definition it is bound to, or `None` for a reference written as
    /// one.
    fn written_target<'d, S: AsRef<str>>(
        &mut self,
        document: &'d Document<S>,
        id: NodeId,
        target: &'d Target<'static>,
    ) -> Result<(&'d str, Option<&'d str>), Option<NodeId>> {
        let source = document.source();
        if let Some((destination, title)) = target.destination() {
            return Ok((
                destination.resolve(source).unwrap(),
                title.map(|value| value.resolve(source).unwrap()),
            ));
        }
        match self.binding(document, id) {
            Some((definition, false)) => Ok(Self::definition_target(document, definition)),
            Some((definition, true)) => Err(Some(definition)),
            None => Err(None),
        }
    }

    /// The first character `id` writes, when it is known without writing it. `previous` is the node
    /// written before it.
    fn peek_node<S: AsRef<str>>(
        &mut self,
        document: &Document<S>,
        id: NodeId,
        previous: NodeId,
    ) -> Option<char> {
        match &document.node(id).unwrap().kind {
            // A soft break is written as a line ending, which is never a literal prefix.
            EventKind::Text(value) => {
                super::escape::literal_prefix(value.resolve(document.source()).unwrap())
            }
            EventKind::Start(Tag::Emphasis) => Some(self.options.emphasis),
            EventKind::Start(Tag::Strong) => Some(self.options.strong),
            EventKind::Start(Tag::Delete) => Some('~'),
            EventKind::Start(Tag::Image { .. }) => Some('!'),
            EventKind::Start(Tag::Link(target)) => Some(
                if let Ok((destination, title)) = self.written_target(document, id, target) {
                    match written_link(
                        document,
                        id,
                        destination,
                        title.is_some(),
                        ends_at_boundary(document, previous),
                        self,
                    ) {
                        WrittenLink::Bare(text) => return text.chars().next(),
                        WrittenLink::Angle(_) => '<',
                        WrittenLink::Explicit => '[',
                    }
                } else {
                    '['
                },
            ),
            EventKind::Html { .. } => Some('<'),
            // Code with a language starts with it (#185), which attention next to it judges.
            EventKind::Code { language, .. } => Some(
                language
                    .as_ref()
                    .and_then(|language| {
                        language.resolve(document.source()).unwrap().chars().next()
                    })
                    .unwrap_or('`'),
            ),
            _ => None,
        }
    }

    /// The first and last characters the writer writes link or image `id` with, after the
    /// output, by the choices it writes it by: its target, a reference or a resource, and the
    /// form of the link (`written_link`), and whether it is written bare as an email that holds a
    /// `_` the parser reads as a delimiter, which it does before it finds emails (`underscores`,
    /// `Piece::Other`). A `www.` or scheme literal is read before attention, so its `_` is not
    /// one. Trial writes take
    /// them without writing its text, which plans and writes the links in it again at every
    /// level.
    fn link_ends<S: AsRef<str>>(
        &mut self,
        document: &Document<S>,
        id: NodeId,
    ) -> Option<([char; 2], bool)> {
        let (EventKind::Start(Tag::Link(target)) | EventKind::Start(Tag::Image(target))) =
            &document.node(id).unwrap().kind
        else {
            return None;
        };
        let image = matches!(
            document.node(id).unwrap().kind,
            EventKind::Start(Tag::Image(_))
        );
        let start = if image { '!' } else { '[' };
        Some(match self.written_target(document, id, target) {
            Ok((destination, title)) if !image => {
                let after_boundary = self.after_boundary();
                match written_link(
                    document,
                    id,
                    destination,
                    title.is_some(),
                    after_boundary,
                    self,
                ) {
                    WrittenLink::Bare(text) => (
                        [
                            text.chars().next().unwrap_or(start),
                            text.chars().next_back().unwrap_or(')'),
                        ],
                        // The character before it is whitespace or punctuation, as it starts.
                        is_email(destination, text)
                            && [Kind::Whitespace, Kind::Punctuation]
                                .iter()
                                .any(|&before| underscores(text, before).1),
                    ),
                    WrittenLink::Angle(_) => (['<', '>'], false),
                    WrittenLink::Explicit => ([start, ')'], false),
                }
            }
            Ok(_) => ([start, ')'], false),
            // A reference ends with its label.
            Err(_) => ([start, ']'], false),
        })
    }

    pub fn write_safe(&mut self, input: &str, info: &Info, encode: Option<char>) {
        let before = info.before(&self.output);
        let start = before[0].len() + before[1].len();
        let end = start + input.len();
        self.escapes.clear();
        super::escape::collect(before, input, info.after, &self.stack, &mut self.escapes);
        self.escapes.sort_unstable_by_key(|entry| entry.0);
        self.escapes.dedup_by(|right, left| {
            if right.0 == left.0 {
                left.1.before &= right.1.before;
                left.1.after &= right.1.after;
                left.1.email &= right.1.email;
                left.1.attention &= right.1.attention;
                true
            } else {
                false
            }
        });
        self.email_candidates.clear();
        let candidates = &mut self.email_candidates;
        self.escapes.retain(|&(position, ref flags)| {
            if flags.email {
                candidates.push(position);
            }
            !flags.email
        });
        self.applied.clear();
        let mut skip_until = 0;
        let before_last = before[1]
            .chars()
            .next_back()
            .or_else(|| before[0].chars().next_back());
        for (index, &(position, ref flags)) in self.escapes.iter().enumerate() {
            if position < start || position >= end || position < skip_until {
                continue;
            }
            if let Some(run_end) =
                intraword_underscores(&self.escapes, index, start, before_last, input, info.after)
            {
                skip_until = run_end;
                continue;
            }
            if self.escapes.get(index + 1).is_some_and(|next| {
                position + 1 < end
                    && next.0 == position + 1
                    && flags.after
                    && !next.1.before
                    && !next.1.after
            }) || index > 0
                // An escape before the input is in output already written, where it was not
                // applied, so it cannot stand in for this one.
                && self.escapes[index - 1].0 >= start
                && self.escapes[index - 1].0 + 1 == position
                && flags.before
                && !self.escapes[index - 1].1.before
                && !self.escapes[index - 1].1.after
            {
                continue;
            }
            self.applied.push(position);
        }
        // Whether a run of `*` or `_` can open or close, and whether a `~` pairs, depend on their
        // neighbours as written, so decide them afterwards.
        let after_written = info.after.chars().next();
        inert_runs(
            &self.escapes,
            &mut self.applied,
            start,
            input,
            [before_last, after_written],
        );
        if super::escape::strikethrough(&self.stack) {
            super::escape::tildes(
                input,
                start,
                [before_last, after_written],
                self.parse.strikethrough == crate::Strikethrough::SingleOrDouble,
                &mut self.applied,
            );
        }
        // Email-only escapes depend on which other escapes apply, so decide them afterwards.
        let applied = self.applied.len();
        let cell = self.stack.contains(&ConstructName::TableCell);
        for &position in &self.email_candidates {
            if position >= start
                && position < end
                && starts_email(
                    &input[position - start..],
                    position,
                    &self.applied[..applied],
                    cell,
                )
            {
                self.applied.push(position);
            }
        }
        // After a label that may leave something open, text writes no backtick and no `>`, which
        // could close it (`OpenLabel`), as each is written as a character reference.
        let (ticks, angle) = (!self.guard_ticks.is_empty(), self.guard_angle > 0);
        let guarded = |character: u8| character == b'`' && ticks || character == b'>' && angle;
        if ticks || angle {
            for (offset, &byte) in input.as_bytes().iter().enumerate() {
                if guarded(byte) {
                    self.applied.push(start + offset);
                }
            }
            self.applied.sort_unstable();
            self.applied.dedup();
        } else if self.applied.len() > applied {
            self.applied.sort_unstable();
        }
        // An escape or character reference that starts the input starts with punctuation, which a
        // backslash that ends the output before it would escape. Text doubles such a backslash
        // for what it is written before, which is this, but for an unwrapped soft break that
        // ends an inline document, which it is written before as a space (#347).
        if self.applied.first() == Some(&start) && safe::escapes_next(&self.output) {
            self.output.push('\\');
        }
        let written = self.output.len();
        self.email_escapes.clear();
        let mut cursor = start;
        for &position in &self.applied {
            safe::write_backslashes(
                &input[cursor - start..position - start],
                "\\",
                &mut self.output,
            );
            cursor = position;
            let character = input[position - start..]
                .chars()
                .next()
                .expect("escape positions are character boundaries");
            if character.is_ascii_punctuation()
                && encode != Some(character)
                && !(character.is_ascii() && guarded(character as u8))
            {
                if self.email_candidates.binary_search(&position).is_ok() {
                    self.email_escapes.push(self.output.len());
                }
                self.output.push('\\');
            } else {
                safe::write_literal(&mut self.output, character, false);
                cursor += character.len_utf8();
            }
        }
        safe::write_backslashes(&input[cursor - start..], info.after, &mut self.output);
        if !self.defer_literals && self.literals() {
            self.escape_literals(written, info);
        }
    }

    /// Escape literal autolinks in phrasing even when the extension is off, so the
    /// text stays text under other presets too.
    pub(super) fn literals(&self) -> bool {
        super::escape::autolink_literals(&self.stack)
    }

    /// Escape what makes literal autolinks of the text written from `start`. Text is literal, so
    /// it never reads back as a link. A literal can start in text siblings written before it,
    /// which a parsed tree that is not normalized has at escapes, such as `www\\.a`.
    ///
    /// An escape in an email autolink keeps it from forming, so the escape before its `<` is
    /// dropped when one of these is in it.
    fn escape_literals(&mut self, start: usize, info: &Info) {
        let run = info.text_run.unwrap_or(start);
        let before = match &info.before {
            Before::Literal(value) if run == start => value.chars().next_back(),
            Before::Output(lead, range) if run == range.start => lead.chars().next_back(),
            _ => self.output[..run].chars().next_back(),
        };
        let mut markers = core::mem::take(&mut self.literal_markers);
        markers.clear();
        crate::inline_parser::literal_markers(
            &self.output[run..],
            start - run,
            before.is_none_or(|character| {
                character.is_ascii() && crate::inline_parser::www_previous(character as u8)
            }),
            self.stack.contains(&ConstructName::TableCell),
            &mut markers,
        );
        if !markers.is_empty() {
            let shift = start - run;
            for marker in &mut markers {
                *marker -= shift;
            }
            let output = &self.output[start..];
            let mut dropped = core::mem::take(&mut self.email_escapes);
            // The escapes are where they are in the output, as edits to the text since it was
            // written move them (`moved_output`), and are judged from `start` here.
            dropped.retain(|&escape| escape >= start);
            for escape in &mut dropped {
                *escape -= start;
            }
            // Drop the escapes before autolinks that a marker is in. The autolink holds no other
            // escapes, so it runs to the next `>`.
            let mut next = 0;
            dropped.retain(|&escape| {
                let end = output[escape..]
                    .find('>')
                    .map_or(output.len(), |end| escape + end);
                while markers.get(next).is_some_and(|&marker| marker < escape) {
                    next += 1;
                }
                markers.get(next).is_some_and(|&marker| marker < end)
            });
            self.rewrite(start, |value, output| {
                let mut dropped = dropped.iter().peekable();
                let mut cursor = 0;
                for &marker in &markers {
                    while let Some(&escape) = dropped.next_if(|&&escape| escape < marker) {
                        output.push_str(&value[cursor..escape]);
                        cursor = escape + 1;
                    }
                    output.push_str(&value[cursor..marker]);
                    let character = char::from(value.as_bytes()[marker]);
                    safe::write_literal(output, character, true);
                    cursor = marker + 1;
                }
                output.push_str(&value[cursor..]);
            });
            dropped.clear();
            self.email_escapes = dropped;
        }
        self.literal_markers = markers;
    }

    /// Write a label as it is: a label in a document is one the parser reads, as
    /// `node_syntax::valid_label` checks, a normalized one reads back as itself when written
    /// so, and an escape would change it.
    pub(super) fn write_label(&mut self, label: &str) {
        self.output.push_str(label);
    }
}

/// How the output after a `<`, `bytes`, goes on with an email autolink from it: `Some(true)` where
/// it completes one, `None` where it ends it first, and `Some(false)` where it goes on with one to
/// its end. In a table cell (`cell`), the parser reads `\|` as `|` in an autolink, as cmark-gfm
/// takes the backslash before each `|` out of the cell (#477). The scan stops at the first byte
/// that ends the email, at the latest the next `<`, which no email holds.
fn email_from(bytes: &[u8], cell: bool) -> Option<bool> {
    let mut link = crate::util::autolink::Autolink::default();
    for (index, &byte) in bytes.iter().enumerate() {
        if cell && byte == b'\\' && bytes.get(index + 1) == Some(&b'|') {
            continue;
        }
        if link.advance(byte)? {
            return Some(true);
        }
    }
    Some(false)
}

/// Whether the `<` that starts `rest`, at output `position`, opens an email autolink within this
/// text as written. An applied escape inserts a backslash, which ends the autolink, but for one
/// before a `|` in a table cell (`cell`), which the parser takes out of an autolink there, as
/// cmark-gfm takes it out of the cell (#477), and the scan stops at the next `<` because no
/// autolink contains one.
fn starts_email(rest: &str, position: usize, applied: &[usize], cell: bool) -> bool {
    let mut link = crate::util::autolink::Autolink::default();
    for (offset, &byte) in rest.as_bytes().iter().enumerate().skip(1) {
        if applied.binary_search(&(position + offset)).is_ok() && !(cell && byte == b'|') {
            return false;
        }
        match link.advance(byte) {
            None => return false,
            Some(true) => return link.email(),
            Some(false) => {}
        }
    }
    false
}

/// The first of `labels` that holds a `<` that `output`, from it to the end, completes as an
/// autolink or HTML that ends after the label does, if any. Each `<` starts a scan of both, and
/// scans that reach the same state go on alike, so they are kept once, with the label that ends
/// first, which bounds them by the scanners' states and keeps this linear in the output. In a
/// table cell (`cell`), the scans read `\|` as `|`, as the parser reads it in an autolink or HTML
/// there (#477). That matters in an address's local part, where `\` ends the address and `|` does
/// not: a label is written as it is, so its `<` is not escaped, and `<mailto:a\|b@c?` in one is
/// an address whose query runs on past the `]` to a `>` after the label. Text after the label
/// writes no `>`, and code that holds one is padded (`State::pads_code`), so such an address ends
/// at the space after the code's backticks, and what this finds is HTML, or a `>` that is in
/// neither.
fn closes_after(
    output: &[u8],
    labels: &[OpenLabel],
    namespaces: bool,
    cell: bool,
) -> Option<NodeId> {
    #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    enum Scan {
        Html(crate::util::html_text::HtmlText),
        Link(crate::util::autolink::Autolink),
    }
    let labels: Vec<&OpenLabel> = labels.iter().filter(|label| label.angle).collect();
    let first = labels.first()?;
    // Only a `>` completes either.
    memchr::memchr(b'>', &output[first.end..])?;
    // The scans, by state, and where the label each started in ends, and its reference.
    let mut scans: Vec<(Scan, usize, NodeId)> = Vec::new();
    let mut next = 0;
    for (offset, &byte) in output.iter().enumerate().skip(first.start) {
        if cell && byte == b'\\' && output.get(offset + 1) == Some(&b'|') {
            continue;
        }
        let mut closed = None;
        scans.retain_mut(|(scan, end, node)| {
            let advanced = match scan {
                Scan::Html(html) => html.advance(byte, namespaces),
                Scan::Link(link) => link.advance(byte),
            };
            if advanced == Some(true) && offset >= *end {
                closed = closed.or(Some(*node));
            }
            advanced == Some(false)
        });
        if closed.is_some() {
            return closed;
        }
        while labels
            .get(next)
            .is_some_and(|label| offset >= label.text_end)
        {
            next += 1;
        }
        match labels.get(next) {
            Some(label) if offset >= label.start => {
                if byte == b'<' {
                    for scan in [
                        Scan::Html(crate::util::html_text::HtmlText::default()),
                        Scan::Link(crate::util::autolink::Autolink::default()),
                    ] {
                        scans.push((scan, label.text_end, label.node));
                    }
                }
            }
            Some(_) => {}
            None if scans.is_empty() => return None,
            None => {}
        }
        scans.sort_unstable_by_key(|&(scan, end, _)| (scan, end));
        scans.dedup_by_key(|&mut (scan, _, _)| scan);
    }
    None
}

/// What a phrasing child was written after.
enum Previous {
    /// Attention, whose closing sequence ends the output.
    Attention,
    /// Text, which begins at this output offset.
    Text(usize),
    /// Nothing: the child starts its parent.
    Start,
    /// Anything else.
    Other,
}

/// An opening or closing run of attention, written at `start` in the output.
struct WrittenRun {
    start: usize,
    marker: u8,
    size: usize,
    side: Side,
}

/// Which run of attention a `WrittenRun` is: an opening run, or a closing run with the sizes of
/// the levels of attention it closes, the outermost first (`attention::Spelling`).
enum Side {
    Opening,
    Closing(Vec<usize>),
}

/// Whether `node` writes nothing on its own, as empty text, inline HTML without a value and
/// attention without children do, without which no attention writes nothing either: whether a
/// tree holds one tells whether it may hold anything that writes nothing (`writes_nothing`).
#[inline]
pub(super) fn may_write_nothing(node: &crate::document::Node) -> bool {
    match &node.kind {
        EventKind::Text(value)
        | EventKind::Html {
            value,
            block: false,
        } => empty_value(value),
        EventKind::Start(Tag::Emphasis | Tag::Strong | Tag::Delete) => node.first_child().is_none(),
        _ => false,
    }
}

/// Whether `value`, of text or inline HTML, is empty, which its length tells without resolving it.
#[inline]
fn empty_value(value: &Text<'_>) -> bool {
    match value {
        Text::Source(range) => range.is_empty(),
        Text::Literal(value) => value.is_empty(),
        Text::Value(value) => value.is_empty(),
    }
}

/// Whether `id` is emphasis, strong or strikethrough.
fn is_attention<S: AsRef<str>>(document: &Document<S>, id: NodeId) -> bool {
    matches!(
        document.node(id).unwrap().kind,
        EventKind::Start(Tag::Emphasis | Tag::Strong | Tag::Delete)
    )
}

/// Whether a run of `marker` between `before` and `after` can open and close, where `None` is
/// the edge of a block, which counts as whitespace.
fn attention_sides(marker: u8, before: Option<char>, after: Option<char>) -> (bool, bool) {
    crate::util::attention::sides(
        marker,
        before.map_or(Kind::Whitespace, classify),
        after.map_or(Kind::Whitespace, classify),
    )
}

pub(crate) fn is_phrasing(kind: &EventKind<'_>) -> bool {
    matches!(
        kind,
        EventKind::Start(
            Tag::Delete | Tag::Emphasis | Tag::Image { .. } | Tag::Link { .. } | Tag::Strong
        ) | EventKind::HardBreak
            | EventKind::SoftBreak(_)
            | EventKind::FootnoteReference { .. }
            | EventKind::Code { .. }
            | EventKind::Text(_)
            | EventKind::Html { block: false, .. }
    )
}

/// Whether `id`, if it is a list, can interrupt a paragraph: it starts with an item that is not
/// empty, not counting separators and empty paragraphs, and not written with a blank line first,
/// as `item_starts_blank` says, and, if ordered, starts at 1. A node that is not a list counts as
/// one that can.
fn list_interrupts_paragraph<S: AsRef<str>>(document: &Document<S>, id: NodeId) -> bool {
    let EventKind::Start(Tag::List { start, .. }) = document.node(id).unwrap().kind else {
        return true;
    };
    start.is_none_or(|start| start == 1)
        && flow_children(document, id).next().is_none_or(|item| {
            !item_starts_blank(document, item)
                && flow_children(document, item).any(|block| {
                    !matches!(
                        document.node(block).unwrap().kind,
                        EventKind::Start(Tag::Paragraph { .. })
                    ) || document.children(block).next().is_some()
                })
        })
}

/// Whether item `item` must start with a blank line: whether its first line cannot hold its first
/// block where that block starts. On the first line, the spaces after the marker are its padding,
/// so the first block starts at the item's content; after a blank line, it can start up to three
/// columns further in, and keeps its indentation. Its content then starts one column after the
/// marker. An item must, then, where it is empty, or where its first block needs columns after
/// the content to start in:
///
/// - an HTML block with indentation, which the padding would take;
/// - a list whose first item's content would take the line of the block after the list: on the
///   item's first line, that item's marker is at the item's content, and a line indented as far as
///   that item's content continues it. That item's content is as far after its marker as its
///   padding, which the writer widens to as much as four columns, further than any block after the
///   list is indented, but for an item that must start with a blank line itself, whose content is
///   one column after its marker. One that starts with indented code is written with a fence there,
///   which takes any padding. After the list, only an HTML block is written with indentation of its
///   own. So the item must start blank where that list's first item must, by this rule, and the
///   HTML block's indentation reaches that item's content, as in `- -\n    <b>`; after a blank
///   line, the list's marker takes spaces before it, which puts that content past the HTML block.
///   An empty item ends at a blank line, so it takes the HTML block only where nothing but a line
///   ending is written between them, as in an item of a tight list, which `normalize` settles
///   before the spread of any item; one with content goes on after a blank line.
///
/// The HTML block's indentation counts a tab as one column, the fewest it takes, as where its stop
/// falls depends on the columns the containers are written at. The first items are followed down
/// no further than content can be nested and written (`NESTING_DEPTH_LIMIT`), so each call takes
/// constant time.
pub(super) fn item_starts_blank<S: AsRef<str>>(document: &Document<S>, item: NodeId) -> bool {
    starts_blank_within(document, item, NESTING_DEPTH_LIMIT)
}

/// Whether item `item` must start with a blank line (`item_starts_blank`), following first items
/// down at most `levels` more.
fn starts_blank_within<S: AsRef<str>>(document: &Document<S>, item: NodeId, levels: usize) -> bool {
    let mut blocks = flow_children(document, item);
    let Some(first) = blocks.next() else {
        return true;
    };
    // The columns an HTML block's value starts with, the only block written with its own
    // indentation.
    let indentation = |block: NodeId| match &document.node(block).unwrap().kind {
        EventKind::Html { value, block: true } => {
            let value = value.resolve(document.source()).unwrap().as_bytes();
            value
                .iter()
                .take_while(|&&byte| matches!(byte, b' ' | b'\t'))
                .count()
        }
        _ => 0,
    };
    match &document.node(first).unwrap().kind {
        EventKind::Html { block: true, .. } => indentation(first) > 0,
        EventKind::Start(Tag::List { start, .. }) if levels > 0 => {
            // The marker, and the one column after it where its content starts.
            let content = start.map_or(1, |start| {
                start
                    .checked_ilog10()
                    .map_or(1, |digits| digits as usize + 1)
                    + 1
            }) + 1;
            blocks
                .next()
                .is_some_and(|next| indentation(next) >= content)
                && flow_children(document, first).next().is_some_and(|inner| {
                    let empty = flow_children(document, inner).next().is_none();
                    (!empty || in_tight_list(document, item))
                        && starts_blank_within(document, inner, levels - 1)
                })
        }
        _ => false,
    }
}

/// Whether `parent`, whose flow children are being joined, is a list or item, whose joins are a
/// single line ending when it records no blank line between its blocks.
pub(super) fn in_list<S: AsRef<str>>(document: &Document<S>, parent: NodeId) -> bool {
    matches!(
        document.node(parent).unwrap().kind,
        EventKind::Start(Tag::Item { .. } | Tag::List { .. })
    )
}

/// Whether the first child of `parent` is inline HTML of kinds 1–6, which starts an HTML block at
/// the start of a line whatever follows it.
pub(super) fn starts_with_interrupting_html<S: AsRef<str>>(
    document: &Document<S>,
    parent: NodeId,
) -> bool {
    flow_children(document, parent).next().is_some_and(|first| {
        matches!(&document.node(first).unwrap().kind, EventKind::Html { value, .. }
        if crate::block_parser::html_interrupts_paragraph(
            value.resolve(document.source()).unwrap().as_bytes(),
        ))
    })
}

/// Whether phrasing `children`, of a paragraph or heading, would start an HTML block if written at
/// the start of a line: the first is inline HTML of kinds 1–6, or a complete tag with nothing
/// after it on its line but whitespace, which starts one of kind 7. With `unwrap`, a soft break or
/// a line ending in text is written as a space, which does not end the line.
fn starts_with_block_html<S: AsRef<str>>(
    document: &Document<S>,
    mut children: impl Iterator<Item = NodeId>,
    unwrap: bool,
) -> bool {
    let source = document.source();
    let Some(EventKind::Html { value, .. }) = children
        .next()
        .map(|first| &document.node(first).unwrap().kind)
    else {
        return false;
    };
    let value = value.resolve(source).unwrap().as_bytes();
    let options = document.parse_options();
    crate::block_parser::html_interrupts_paragraph(value)
        || crate::block_parser::complete_tag_starts_html_block(value, options)
            && match children
                .next()
                .map(|next| &document.node(next).unwrap().kind)
            {
                None => true,
                Some(EventKind::SoftBreak(_)) => !unwrap,
                Some(EventKind::Text(text)) => {
                    // Spaces or tabs before the line ending are encoded, so they
                    // stay on the tag's line and it is no longer alone there.
                    !unwrap && text.resolve(source).unwrap().starts_with('\n')
                }
                Some(_) => false,
            }
}

/// Whether flow child `id` is a link reference definition.
fn is_definition<S: AsRef<str>>(document: &Document<S>, id: NodeId) -> bool {
    matches!(
        document.node(id).unwrap().kind,
        EventKind::Definition { .. }
    )
}

/// The join after a block quote whose last paragraph the next block would lazily continue, in an
/// item whose blocks are not written spread: a line of `>` alone, which ends the paragraph inside
/// the quote rather than with a blank line in the item.
const QUOTE_END: &str = "\n>\n";

/// Whether a join between flow children writes a blank line, which an item records as spread.
/// `QUOTE_END` does not: its line of `>` is inside the block quote.
pub(super) fn writes_blank_line(separator: &str) -> bool {
    separator.starts_with("\n\n")
}

/// Whether `item`, an item or list whose blocks are being joined, is in a tight list. Only an item
/// holds a list as one of its blocks.
fn in_tight_list<S: AsRef<str>>(document: &Document<S>, item: NodeId) -> bool {
    document.node(item).unwrap().parent().is_some_and(|list| {
        matches!(
            document.node(list).unwrap().kind,
            EventKind::Start(Tag::List { tight: true, .. })
        )
    })
}

/// Whether the last block of container `id`, through the last blocks of any containers in it, is a
/// paragraph or a link reference definition, which a following line could lazily continue. Only
/// last children are visited, which never come before another block, so each node is visited for
/// at most one container.
fn ends_in_paragraph<S: AsRef<str>>(document: &Document<S>, mut id: NodeId) -> bool {
    while let Some(last) = flow_children(document, id).last() {
        match document.node(last).unwrap().kind {
            EventKind::Start(Tag::Paragraph { .. }) | EventKind::Definition { .. } => return true,
            EventKind::Start(
                Tag::BlockQuote
                | Tag::List { .. }
                | Tag::Item { .. }
                | Tag::FootnoteDefinition { .. },
            ) => id = last,
            _ => return false,
        }
    }
    false
}

/// The first block quote on the chain of last blocks of container `id`, through lists, items and
/// footnote definitions, if the chain reaches one and the quote ends in a paragraph or link
/// reference definition (`ends_in_paragraph`). A line of `>` alone written as the quote's last
/// line ends that paragraph inside the quote and continues each container around it, so the line
/// after it continues no paragraph and holds no blank line (#421, #474). Like `ends_in_paragraph`,
/// it visits only last children.
fn quote_ending<S: AsRef<str>>(document: &Document<S>, mut id: NodeId) -> Option<NodeId> {
    loop {
        let last = flow_children(document, id).last()?;
        match document.node(last).unwrap().kind {
            EventKind::Start(Tag::BlockQuote) => {
                return ends_in_paragraph(document, last).then_some(last);
            }
            EventKind::Start(
                Tag::List { .. } | Tag::Item { .. } | Tag::FootnoteDefinition { .. },
            ) => {
                id = last;
            }
            _ => return None,
        }
    }
}

/// The spread that the canonical write gives each item (`State::written_spread`), judged one list
/// at a time, with the writer's state kept across the lists of a walk.
pub(crate) struct Spreads<'a>(State<'a>);

impl<'a> Spreads<'a> {
    /// A judge under `options`, the writer's, and the document's parse options `parse`.
    pub(crate) fn new(options: &'a Options, parse: &ParseOptions) -> Self {
        let mut state = State::new(options);
        state.parse = parse.clone();
        Spreads(state)
    }

    /// Push onto `unsettled` each item of `list` whose kind records another
    /// spread than the one it is written with, with that spread. The items of a list are judged together, before any of them
    /// changes, as the writer judges them, and the spread of an item depends on what no other
    /// list's items record, so a walk settles them all in whatever order it settles the lists.
    pub(crate) fn unsettled<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        list: NodeId,
        unsettled: &mut Vec<(NodeId, bool)>,
    ) {
        for item in document.children(list) {
            let EventKind::Start(Tag::Item { spread, .. }) = document.node(item).unwrap().kind
            else {
                unreachable!("a list holds only items");
            };
            let written = self.0.written_spread(document, item);
            if spread != written {
                unsettled.push((item, written));
            }
        }
    }
}

/// Whether flow children `left` and `right` of an item, in a row, can be kept apart only by a blank
/// line between them, which makes the item read back spread and so its list loose. `setext` is
/// whether a heading is written as a setext heading after `left`.
///
/// This is the one rule for these joins: the serializer writes a blank line for them, and
/// `Document::normalize` makes a tight list loose when one of its items holds such a pair, other
/// than two paragraphs, which it joins (#154, #168). So the two cannot disagree.
///
/// - Two block quotes in a row would read back as one, and so would two tables, the second's head
///   and delimiter row read as rows of the first.
/// - A paragraph, link reference definition, setext heading or HTML block of kind 7 cannot
///   interrupt a paragraph: after one, it would continue it, as text, a title, the heading's
///   content or inline HTML (#232). After a table, each line of the first three would be a row,
///   but an HTML block can start there, unless the parser ends the table after its last row, as
///   it does once the rows lack more cells of its columns than it lets a table add
///   (`table_full`). That is the only way the parser gives one after a table, so a table that it
///   ends needs no blank line after it, and an item of a tight list that holds one stays tight
///   (#342); an edit can give one after any table.
/// - A link reference definition is read from the front of a paragraph when the paragraph
///   closes, so the line after it continues that paragraph unless it interrupts one (#249). A
///   paragraph, definition or setext heading after it is read as before, but an HTML block of
///   kind 7 would be inline HTML in the paragraph's text. A table after it is read as before, as
///   the writer escapes a head row that would be read as a delimiter row under the line before.
/// - An HTML block of kind 6 or 7 ends only at a blank line, and one of kinds 1–5 at the line
///   that holds its end condition, so unless that is its last line, it would take any block
///   after it as more of its lines (#191).
/// - After a nested list or footnote definition that ends in a paragraph or definition, through
///   the last blocks of any containers in it, any of those, a table or an HTML block of kind 7
///   would continue that paragraph lazily, as neither a table's rows nor such a block can
///   interrupt a lazy paragraph (`continues_lazily`, #420). After a block quote that ends in
///   one, through lists and footnote definitions too, a line of `>` alone (`QUOTE_END`) ends it
///   instead: a blank line in a block quote makes no list outside the quote loose, as in cmark
///   (#421). So does one written as the last line of the first block quote on the way to it
///   from a list or footnote definition (`quote_ending`), as in `- - > a\n    >\n  b` (#474).
///
/// A list or definition that ends in anything else, such as a heading, is ended by the next line,
/// so the block after it is written on that line: `- a\n  - # h\n  b` (#157).
pub(crate) fn needs_blank_line<S: AsRef<str>>(
    document: &Document<S>,
    left: NodeId,
    right: NodeId,
    setext: impl Fn(NodeId) -> bool,
) -> bool {
    let right_kind = &document.node(right).unwrap().kind;
    let lazy = || {
        continues_lazily(document, right, &setext)
            && ends_in_paragraph(document, left)
            && quote_ending(document, left).is_none()
    };
    match &document.node(left).unwrap().kind {
        EventKind::Start(Tag::Paragraph { .. }) => {
            continues_text(document, right, &setext)
                || matches!(right_kind, EventKind::Html { value, block: true }
                if !crate::block_parser::html_interrupts_paragraph(
                    value.resolve(document.source()).unwrap()
                        .trim_start_matches([' ', '\t']).as_bytes(),
                ))
        }
        // A definition is read from the front of a paragraph, which the next line continues
        // unless it interrupts it, as an HTML block of kind 7 written there does not.
        EventKind::Definition { .. } => {
            matches!(right_kind, EventKind::Html { value, block: true }
            if !crate::block_parser::html_interrupts_paragraph(
                value.resolve(document.source()).unwrap()
                    .trim_start_matches([' ', '\t']).as_bytes(),
            ))
        }
        // Unless the parser ends the table after its last row, which it then does whatever the
        // line after it starts.
        EventKind::Start(Tag::Table { .. }) => {
            (continues_text(document, right, &setext)
                || matches!(right_kind, EventKind::Start(Tag::Table { .. })))
                && !table_full(document, left)
        }
        EventKind::Html { value, block: true } => !HtmlBlockShape::of(
            value.resolve(document.source()).unwrap(),
            document.parse_options(),
        )
        .is_some_and(HtmlBlockShape::ends_on_last_line),
        EventKind::Start(Tag::BlockQuote) => {
            matches!(right_kind, EventKind::Start(Tag::BlockQuote))
        }
        EventKind::Start(Tag::List { .. } | Tag::FootnoteDefinition { .. }) => lazy(),
        _ => false,
    }
}

/// The alignments of the columns of `table`.
pub(super) fn table_alignments<S: AsRef<str>>(
    document: &Document<S>,
    table: NodeId,
) -> &[AlignKind] {
    let EventKind::Start(Tag::Table { alignments }) = &document.node(table).unwrap().kind else {
        unreachable!("only a table has columns");
    };
    alignments
}

/// Whether the parser ends `table`, written as the writer writes it, after its last row, so that it
/// reads no line after it as a row: its rows after the head lack more cells of its columns than the
/// limit lets a table add (`block_parser::PADDED_CELL_COUNT_LIMIT`). Each row is written with the
/// cells it has, or one, and the first, its head, defines its columns.
pub(crate) fn table_full<S: AsRef<str>>(document: &Document<S>, table: NodeId) -> bool {
    let mut rows = flow_children(document, table).flat_map(|group| flow_children(document, group));
    let cells = |row: NodeId| flow_children(document, row).count().max(1);
    let columns = rows.next().map_or(0, cells);
    rows.map(|row| columns.saturating_sub(cells(row)))
        .sum::<usize>()
        > crate::block_parser::PADDED_CELL_COUNT_LIMIT
}

/// The content columns an HTML block can start at where it is written: those its shape fits,
/// and, after a block that a line indented as far as its first line would continue, those where
/// that indentation is narrower (`below`): an item takes a line indented as wide as it is
/// (`Position::prev`, #229, #262).
#[derive(Clone, Copy)]
pub(super) struct HtmlFit<'a> {
    pub(super) shape: HtmlBlockShape,
    value: &'a [u8],
    /// The indentation from which the block before it would continue over its first line.
    below: Option<usize>,
    /// The content column of its other lines.
    rest: usize,
}

impl HtmlFit<'_> {
    /// The width of its first line's indentation at `column`.
    pub(super) fn indentation(self, column: usize) -> usize {
        indentation_width(self.value, column)
    }

    /// Whether it fits with its first line at content column `column`.
    pub(super) fn fits(self, column: usize) -> bool {
        self.shape.fits(column, self.rest)
            && self
                .below
                .is_none_or(|below| self.indentation(column) < below)
    }
}

/// What flow child `before`, whose last item, if it is or ends in one, is `width` wide, leaves
/// for the line after it (`Position::prev`): that width, unless that item is empty and the join
/// after it is a `blank` line, which ends it.
pub(super) fn left_width<S: AsRef<str>>(
    document: &Document<S>,
    before: NodeId,
    width: Option<usize>,
    blank: bool,
) -> Option<usize> {
    let last = match document.node(before).unwrap().kind {
        EventKind::Start(Tag::Item { .. }) => before,
        EventKind::Start(Tag::List { .. }) => flow_children(document, before).last()?,
        _ => return None,
    };
    width.filter(|_| !(blank && flow_children(document, last).next().is_none()))
}

/// Whether flow child `right` is a paragraph, link reference definition or a heading written as a
/// setext heading, as `setext` says, none of which can interrupt a paragraph.
fn continues_text<S: AsRef<str>>(
    document: &Document<S>,
    right: NodeId,
    setext: impl Fn(NodeId) -> bool,
) -> bool {
    match document.node(right).unwrap().kind {
        EventKind::Start(Tag::Paragraph { .. }) | EventKind::Definition { .. } => true,
        EventKind::Start(Tag::Heading(_)) => setext(right),
        _ => false,
    }
}

/// Whether flow child `right`, written on the line after a paragraph that it would continue
/// lazily, would continue it: a paragraph, link reference definition or setext heading
/// (`continues_text`), a table, whose rows cannot interrupt a paragraph, or an HTML block that
/// cannot interrupt one either, of kind 7, which reads back as inline HTML in the paragraph (#420).
fn continues_lazily<S: AsRef<str>>(
    document: &Document<S>,
    right: NodeId,
    setext: impl Fn(NodeId) -> bool,
) -> bool {
    continues_text(document, right, &setext)
        || match &document.node(right).unwrap().kind {
            EventKind::Start(Tag::Table { .. }) => true,
            EventKind::Html { value, block: true } => {
                !crate::block_parser::html_interrupts_paragraph(
                    value
                        .resolve(document.source())
                        .unwrap()
                        .trim_start_matches([' ', '\t'])
                        .as_bytes(),
                )
            }
            _ => false,
        }
}

/// The parent of `node` and the definition before it, if it has one: the previous sibling, past
/// at most one separator, as `Document::normalize` leaves at most one between two blocks. So an
/// edit's check of a block in its place takes no time in the siblings before it (#605); in a tree
/// that is not normalized, a definition before a longer run of separators counts as none.
fn definition_before<S: AsRef<str>>(
    document: &Document<S>,
    node: NodeId,
) -> Option<(NodeId, NodeId)> {
    let kind = |id: NodeId| &document.node(id).unwrap().kind;
    // A detached block, which an edit can be given, has no siblings.
    let parent = document.node(node).unwrap().parent()?;
    document
        .previous_sibling(node)
        .and_then(|before| match kind(before) {
            EventKind::Separator { .. } => document.previous_sibling(before),
            _ => Some(before),
        })
        .filter(|&before| matches!(kind(before), EventKind::Definition { .. }))
        .map(|before| (parent, before))
}

pub(super) fn flow_children<S: AsRef<str>>(
    document: &Document<S>,
    id: NodeId,
) -> impl Iterator<Item = NodeId> + Clone + '_ {
    document.children(id).filter(move |child| {
        !matches!(
            document.node(*child).unwrap().kind,
            EventKind::Separator { .. }
        )
    })
}

/// How deep the serializer nests: a node more than this many levels below the serialized node,
/// counting every block and inline node between them, is an error rather than a deeper recursion
/// that could overflow the stack.
pub(super) const NESTING_DEPTH_LIMIT: usize = 128;

fn nesting_too_deep() -> Message {
    Message {
        span: None,
        reason: alloc::format!(
            "Content nested more than {NESTING_DEPTH_LIMIT} levels deep cannot be serialized"
        )
        .into(),
        rule_id: "nesting-too-deep",
        source: "markdown",
    }
}

/// A node that no spelling writes so that it reads back under the document's options, as
/// contract 3.3 lists.
/// Which of `State::open` counts `name`: link text, a table cell or an ATX heading.
fn counted(name: ConstructName) -> Option<usize> {
    match name {
        ConstructName::Label => Some(0),
        ConstructName::TableCell => Some(1),
        ConstructName::HeadingAtx => Some(2),
        _ => None,
    }
}

pub(super) fn unwritable_node<S: AsRef<str>>(document: &Document<S>, id: NodeId) -> Message {
    let node = document.node(id).expect("an unwritable node exists");
    Message {
        span: Some(node.span.clone()),
        reason: alloc::format!(
            "{id:?} has no spelling that reads back under the document's parse options"
        )
        .into(),
        rule_id: "unwritable-node",
        source: "markdown",
    }
}

pub(super) fn invalid_node() -> Message {
    Message {
        span: None,
        reason: "Node does not belong to the document".into(),
        rule_id: "invalid-node",
        source: "markdown",
    }
}

#[cfg(test)]
#[path = "state/tests.rs"]
mod tests;

/// Returns the end of a run of underscores between word characters (`a_b`, `a__b`).
/// Such runs cannot form attention, so they stay unescaped, as in `mdast-util-to-markdown`.
fn intraword_underscores(
    escapes: &[(usize, EscapeInfos)],
    index: usize,
    start: usize,
    before_last: Option<char>,
    input: &str,
    after: &str,
) -> Option<usize> {
    use crate::util::char::{classify, Kind};
    let end = start + input.len();
    let position = escapes[index].0;
    if input.as_bytes()[position - start] != b'_' {
        return None;
    }
    let escaped = |at: usize| escapes.binary_search_by_key(&at, |entry| entry.0).is_ok();
    let previous = if position > start {
        input[..position - start].chars().next_back()
    } else {
        before_last
    }?;
    // Underscores next to characters that attention encodes as references are escaped by `attention::encode_end` and `attention::edit_start`.
    if classify(previous) != Kind::Other || escaped(position - previous.len_utf8()) {
        return None;
    }
    let run_end = position
        + input.as_bytes()[position - start..]
            .iter()
            .take_while(|&&byte| byte == b'_')
            .count();
    // A missing next character counts as whitespace, so the run stays escaped.
    let next = if run_end < end {
        input[run_end - start..].chars().next()
    } else {
        after.chars().next()
    }
    .unwrap_or(' ');
    let skip = run_end - position - 1;
    (escapes.get(index + skip).map(|entry| entry.0) == Some(run_end - 1)
        && classify(next) == Kind::Other
        && !escaped(run_end))
    .then_some(run_end)
}

/// Remove from `applied` the escapes of each run of `*` or `_` in `input`, written at output
/// position `start`, that is neither left- nor right-flanking as written, so that it can neither
/// open nor close attention, and whose markers are escaped only for attention, which they then
/// need no escape for (#293): whitespace written as it is comes before and after it, as `a * b`
/// writes it. Neighbours are judged as written, against the escapes that apply, an escaped or
/// encoded one as punctuation, and `before` and `after` are the characters written before and
/// after `input`, or `None` where nothing or a reference is, or what is is not known. The start
/// and end of a line are whitespace, but nothing, at an edge of what is written, is not judged,
/// and a marker that another rule escapes, as at the start of a line, keeps its escape.
fn inert_runs(
    escapes: &[(usize, EscapeInfos)],
    applied: &mut Vec<usize>,
    start: usize,
    input: &str,
    [before, after]: [Option<char>; 2],
) {
    use crate::util::char::{classify, Kind};
    let is_applied = |applied: &[usize], at: usize| applied.binary_search(&at).is_ok();
    let attention = |at: usize| {
        escapes
            .binary_search_by_key(&at, |entry| entry.0)
            .is_ok_and(|index| escapes[index].1.attention)
    };
    let mut inert = Vec::new();
    for &marker in b"*_" {
        for run in super::util::scan::marker_runs(input.as_bytes(), marker) {
            let previous = match input[..run.start].chars().next_back() {
                Some(character) => (!is_applied(applied, start + run.start - character.len_utf8()))
                    .then_some(character),
                None => before,
            };
            let next = match input[run.end..].chars().next() {
                Some(character) => (!is_applied(applied, start + run.end)).then_some(character),
                None => after,
            };
            let whitespace = |character: Option<char>| {
                character.is_some_and(|c| classify(c) == Kind::Whitespace)
            };
            if whitespace(previous)
                && whitespace(next)
                && run
                    .clone()
                    .all(|at| is_applied(applied, start + at) && attention(start + at))
            {
                inert.extend(run.map(|at| start + at));
            }
        }
    }
    if !inert.is_empty() {
        inert.sort_unstable();
        let mut cursor = 0;
        applied.retain(|&at| {
            while cursor < inert.len() && inert[cursor] < at {
                cursor += 1;
            }
            !(cursor < inert.len() && inert[cursor] == at)
        });
    }
}

impl State<'_> {
    /// The value of HTML block `id` and its shape under the options of `document`, or `None`
    /// where `id` is no HTML block or its value starts none, which only a hand-built tree has,
    /// kept for the write, as the separators and the plan ask for it often.
    pub(super) fn html_parts<'d, S: AsRef<str>>(
        &self,
        document: &'d Document<S>,
        id: NodeId,
    ) -> Option<(&'d str, HtmlBlockShape)> {
        let EventKind::Html { value, block: true } = &document.node(id).unwrap().kind else {
            return None;
        };
        let value = value.resolve(document.source()).unwrap();
        let mut shapes = self.shapes.borrow_mut();
        let shape = *slot(&mut shapes, self.local.index(id))
            .get_or_insert_with(|| HtmlBlockShape::of(value, document.parse_options()));
        shape.map(|shape| (value, shape))
    }

    /// The shape of HTML block `id` (`html_parts`).
    pub(super) fn shape<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        id: NodeId,
    ) -> Option<HtmlBlockShape> {
        self.html_parts(document, id).map(|(_, shape)| shape)
    }

    /// Where HTML block `id`, starting at `position`, can start, or `None` where it is no HTML block.
    pub(super) fn html_fit<'d, S: AsRef<str>>(
        &self,
        document: &'d Document<S>,
        id: NodeId,
        position: Position,
    ) -> Option<HtmlFit<'d>> {
        self.html_parts(document, id).map(|(value, shape)| HtmlFit {
            shape,
            value: value.as_bytes(),
            below: position.prev,
            rest: position.rest,
        })
    }

    /// The spaces before the `>` of the block quote it is in that HTML block `id` takes to start at a
    /// column it fits from `position` (`HtmlFit`), as few as can, or `None` where none does. Only a
    /// line that `Position::shift` says can take them has any. After a footnote definition's label,
    /// which would take the indentation, a block with indentation fits no column, nor after an
    /// item's marker, whose padding would take it.
    pub(super) fn html_spaces<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        id: NodeId,
        position: Position,
    ) -> Option<usize> {
        self.html_fit(document, id, position).and_then(|fit| {
            let indented = matches!(fit.value.first(), Some(b' ' | b'\t'));
            if indented && position.after != After::Line {
                return None;
            }
            (0..=if position.shift { 3 } else { 0 }).find(|&spaces| {
                let column = position.first + spaces;
                fit.fits(column)
            })
        })
    }

    /// The most spaces that an item or block quote starting at `position` can be written with
    /// before its marker: up to three, but none after an item's marker, whose padding would take
    /// them, or after a footnote definition's label for an item, which would not count them in its
    /// width (`After`), and fewer than the width of the item before it, which a line indented that
    /// far would continue (`Position::prev`).
    pub(super) fn marker_spaces(position: Position, item: bool) -> usize {
        match position.after {
            After::Marker => return 0,
            After::Label if item => return 0,
            _ => {}
        }
        position
            .prev
            .map_or(3, |width| width.saturating_sub(1).min(3))
    }

    /// The shape of the HTML block that `node` is or ends in, through the last blocks of the
    /// containers in it, and whether a block quote holds it, which a line without `>` ends, blank or
    /// not. This is the one walk for what the end of a block leaves open: the blank lines an HTML
    /// block of kinds 1–5 that no line closes would take (#191, #273), a block of kind 6 or 7 that
    /// `ParseOptions::html_block_blank_lines` continues over blank lines to code after it, and the
    /// empty line a block ends in, which the final line ending must not take.
    pub(super) fn trailing_html<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        mut node: NodeId,
    ) -> Option<(HtmlBlockShape, bool)> {
        let mut quoted = false;
        while let Some(last) = flow_children(document, node).last() {
            quoted |= matches!(
                document.node(node).unwrap().kind,
                EventKind::Start(Tag::BlockQuote)
            );
            node = last;
        }
        self.shape(document, node).map(|shape| (shape, quoted))
    }

    /// Whether `node` is a list, item or footnote definition whose last block, outside any block
    /// quote, is an HTML block that takes a blank line after it: one of kinds 1–5 that no line closes,
    /// as more of that block, which a line indented less than that item ends instead, as the parser
    /// reads it: `- <pre>\nx`, `- - <pre>\n  x` in an item (#191), and `1. <!--x\n2. a` between items
    /// (#273). So the join after it is a single line ending, and a list it is in shows that it is
    /// loose only by another join.
    /// Whether HTML block of `shape` is one of kind 6 or 7 that, under
    /// `ParseOptions::html_block_blank_lines`, continues over blank lines to a line that starts HTML
    /// (`block_parser::continues_html`).
    pub(super) fn continues_over_blank_lines(&self, shape: HtmlBlockShape) -> bool {
        shape.blank_terminated() && self.parse.html_block_blank_lines
    }

    /// Whether `node`, a list, item or footnote definition, ends, through the last blocks of the
    /// lists, items and footnote definitions in it, in an HTML block of kinds 1–5 whose last line
    /// is blank, which it took waiting for its end condition, and which an item holds. The parser
    /// reads that line as a blank line at the end of the item, so the join after `node`, a single
    /// line ending (`takes_blank_line`), shows a list loose where a blank line there would, as in
    /// cmark, whose HTML block keeps that the line it took last was blank, and looks for that
    /// through the last blocks of lists and items (#285). The parser passes it on through a
    /// footnote definition too, which only a block quote stops, so a footnote definition that ends
    /// in such an item shows a list loose as well: `2) [^1]:* <!--\n\n   -` (#476). One whose own
    /// last block is the HTML block does not, as only an item passes the line on.
    pub(super) fn ends_in_blank_line<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        mut node: NodeId,
    ) -> bool {
        loop {
            let item = match document.node(node).unwrap().kind {
                EventKind::Start(Tag::Item { .. }) => true,
                EventKind::Start(Tag::List { .. } | Tag::FootnoteDefinition { .. }) => false,
                _ => return false,
            };
            let Some(last) = flow_children(document, node).last() else {
                return false;
            };
            if let Some((value, shape)) = self.html_parts(document, last) {
                return item
                    && shape.unclosed
                    && value.rsplit_once('\n').is_some_and(|(_, line)| {
                        line.bytes().all(|byte| matches!(byte, b' ' | b'\t'))
                    });
            }
            node = last;
        }
    }

    fn takes_blank_line<S: AsRef<str>>(&self, document: &Document<S>, node: NodeId) -> bool {
        matches!(
            document.node(node).unwrap().kind,
            EventKind::Start(Tag::List { .. } | Tag::Item { .. } | Tag::FootnoteDefinition { .. })
        ) && self
            .trailing_html(document, node)
            .is_some_and(|(shape, quoted)| shape.unclosed && !quoted)
    }

    /// Whether code as a flow child of `parent` after flow child `before`, if any, needs a fence
    /// whatever the options. After a list or a footnote definition, indented code would continue
    /// it. After an HTML block of kind 6 or 7, under
    /// `ParseOptions::html_block_blank_lines`, indented code whose first line starts HTML would
    /// continue it (`code_starts_html`). Directly after a footnote definition, indented code would continue the
    /// definition, which takes in indented lines after a blank line.
    ///
    /// In a list or item whose blocks are not joined by blank lines (`spread` is false: it records no
    /// blank line between them and, when it is being written, `spreads_item` does not write it
    /// spread), code after a paragraph or definition, or a container ending in one, is joined to it by
    /// a single line ending, where indented code would continue it as text, lazily through the
    /// container. A blank line would make the list loose, so the code is fenced, which
    /// interrupts the paragraph and ends the containers (#173). In an item written spread, the blank
    /// line ends them and the code stays indented: that item reads back recording spread, so a fence
    /// would not be written again.
    fn fences_code<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        parent: NodeId,
        before: Option<NodeId>,
        code: NodeId,
        spread: bool,
    ) -> bool {
        before.is_some_and(|before| match document.node(before).unwrap().kind {
            // The HTML block of kind 6 or 7 that `before` ends in would continue over the blank
            // line to code indented after it whose first line starts HTML, unless a block quote,
            // which a blank line ends, holds it.
            _ if self
                .trailing_html(document, before)
                .is_some_and(|(shape, quoted)| {
                    self.continues_over_blank_lines(shape) && !quoted
                })
                && code_starts_html(document, code, &self.parse) =>
            {
                true
            }
            // Indented code would continue a footnote definition or the last item of a list,
            // which take in indented lines after a blank line (#157).
            EventKind::Start(Tag::FootnoteDefinition { .. } | Tag::List { .. }) => true,
            EventKind::Start(Tag::Paragraph { .. }) | EventKind::Definition { .. } => {
                !spread && in_list(document, parent)
            }
            _ => !spread && in_list(document, parent) && ends_in_paragraph(document, before),
        })
    }
}

/// The flow sibling after `id`, if any.
fn flow_next<S: AsRef<str>>(document: &Document<S>, id: NodeId) -> Option<NodeId> {
    let mut next = document.node(id).unwrap().next_sibling();
    while let Some(sibling) = next {
        if !matches!(
            document.node(sibling).unwrap().kind,
            EventKind::Separator { .. }
        ) {
            return Some(sibling);
        }
        next = document.node(sibling).unwrap().next_sibling();
    }
    None
}

/// Whether `id` is code that the options let be written indented, wherever it is.
fn indentable_code<S: AsRef<str>>(document: &Document<S>, id: NodeId, state: &State) -> bool {
    matches!(&document.node(id).unwrap().kind, EventKind::CodeBlock { value, info, .. }
    if format_code_as_indented(
        trim_terminal_ending(value.resolve(document.source()).unwrap()),
        info.is_none(),
        state,
    ))
}

/// Whether the first line of code block `code` that is not blank, written indented, would
/// continue an HTML block of kind 6 or 7 before it over the blank line between them under
/// `options` (`block_parser::continues_html`).
fn code_starts_html<S: AsRef<str>>(
    document: &Document<S>,
    code: NodeId,
    options: &ParseOptions,
) -> bool {
    let EventKind::CodeBlock { value, .. } = &document.node(code).unwrap().kind else {
        unreachable!("only code is fenced");
    };
    value
        .resolve(document.source())
        .unwrap()
        .split('\n')
        .find(|line| !line.trim_matches([' ', '\t']).is_empty())
        .is_some_and(|line| {
            crate::block_parser::continues_html(line.as_bytes(), true, options.html_tag_namespaces)
        })
}

/// Whether `label` is a footnote call's, with `ParseOptions::unbound_references`: `^` and an
/// identifier that holds something and no whitespace, which after a `]` the parser reads as the
/// call, not a full reference's label (`InlineParser::call_label`).
pub(super) fn call_label(label: &str) -> bool {
    label.strip_prefix('^').is_some_and(|call| {
        crate::inline_parser::identifies(&crate::util::normalize_identifier::normalize_identifier(
            call,
        ))
    })
}
