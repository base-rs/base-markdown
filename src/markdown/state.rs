// Released under the MIT License.
// Copyright, 2024, by Bnchi.
// Copyright, 2024-2025, by Titus Wormer.
// Copyright, 2025, by bnchi.
// Copyright, 2026-2027, by Samuel Williams.

//! State.
//!
//! JS equivalent: <https://github.com/syntax-tree/mdast-util-to-markdown/blob/fd6a508/lib/types.js#L195>.
use crate::block_parser::{indentation_width, HtmlBlockShape};
use crate::markdown::{
    attention::{self, Edge, Piece},
    construct_name::ConstructName,
    local::{slot, Local},
    util::{
        format_heading_as_setext::{format_heading_as_setext, Setext},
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
    util::line_ending::line_endings,
    AlignKind, Document, NodeIndex, NodeSyntax, ParseOptions, ReferenceKind,
};
use alloc::{borrow::Cow, string::String, vec::Vec};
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
    unwritable: Option<NodeIndex>,
    label_end: Option<(usize, bool)>,
    definition_colon: Option<usize>,
    defer_literals: bool,
    depth: usize,
    stack: usize,
    open: [usize; 3],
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

/// The bits of `State::edge_lines` and `State::text_runs`.
const FIRST_LINE: u8 = 1;
const LAST_LINE: u8 = 2;

/// The bit of `State::text_runs` that marks a text's line endings at its edges known, beside the
/// `FIRST_LINE` and `LAST_LINE` that it holds of them.
const EDGES_KNOWN: u8 = 4;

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
    /// start first, and once it is written whether it can have one, which `write_safe` sets.
    defer_literals: bool,
    /// Which line endings at the edges of the text written next it writes as `&#xA;`, which
    /// `write_safe` takes, one bit for each, in one byte that it tests once: `FIRST_LINE`, one that
    /// starts it, as after a tag that would start an HTML block alone on its line
    /// (`tag_alone_before`) or first among the children of attention, and `LAST_LINE`, one that
    /// ends it, as the last child of attention or before text that starts with one, each past
    /// spaces and tabs that keep it from sibling attention (`line_edges`).
    edge_lines: u8,
    /// The positions of the line endings of the text being written that are written as `&#xA;`
    /// (`escape::collect`), kept to reuse.
    encoded_lines: Vec<usize>,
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
    /// Lists of children that writing is done with, to collect children into without allocating
    /// (#304).
    child_lists: Vec<Vec<NodeIndex>>,
    /// The pieces and their nodes that planning attention is done with, to plan into without
    /// allocating (#304).
    planning: attention::Scratch,
    pub options: &'a Options,
    /// The options of the document being written, which its output reads back under (contract
    /// 3.3): escapes and fallbacks follow the constructs they turn on.
    pub(super) parse: ParseOptions,
    pub stack: Vec<ConstructName>,
    /// How many of the constructs on `stack` are link text, table cells and ATX headings, which
    /// `spells_here` reads, kept by `enter` and `exit` so that it reads no stack.
    open: [usize; 3],
    pub serialization_root: Option<NodeIndex>,
    /// Whether the node being written is written as in its place (`markdown::check_in_place`),
    /// where its references bind by name, as in the tree that holds it, rather than as resources
    /// to what is outside it.
    pub(super) in_place: bool,
    /// Whether a block was written whose first line reads as another block, an HTML block or a
    /// definition, which it has no spelling for, and which normalizing gives a leading space
    /// (`markdown::first_line_reads_as_block`).
    pub(super) first_line_block: bool,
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
    line_block: Option<NodeIndex>,
    /// Where the last label written as a whole reference ends, and whether it is a footnote
    /// reference, such as `[^1]`, rather than a shortcut reference, such as `[r]`. Followed by
    /// `:`, such a label at the start of a paragraph can read as a definition's.
    pub(super) label_end: Option<(usize, bool)>,
    /// Where the `:` after a shortcut reference that starts the paragraph being written is, to
    /// be escaped if the paragraph would otherwise start with a definition.
    definition_colon: Option<usize>,
    /// Where the block being written starts, until a link or image whose `[` is written there
    /// takes it: only the text of such a link, the block's first child, can hold the end of the
    /// label of a definition that the block reads as (`in_first_link`, #493).
    pub(super) first_link: Option<usize>,
    /// Whether the text being written is that of the link that starts the block (`first_link`),
    /// outside the images in it: a `]` that code or inline HTML in it writes, which no escape keeps
    /// from ending the label of a definition, can (`record_quotes`, `label_code`).
    pub(super) in_first_link: bool,
    /// Where the content, between its delimiters, of the first code span of the link that starts
    /// the block being written whose content holds a `]` and is written without the spaces inside
    /// its delimiters that the parser strips is in the output. The block can read as a definition
    /// whose label ends at that `]`, and those spaces, which leave the code's value as it is, end
    /// the destination before the delimiter that follows it, which starts no title
    /// (`respell_definition_start`).
    pub(super) label_code: Option<(usize, usize)>,
    /// Whether the link that starts the block being written has written code or inline HTML with
    /// a `]` so far, where a definition's label can end, and so its title open (`text_quotes`,
    /// `link_title`).
    pub(super) record_quotes: bool,
    /// Where each `"`, `'` and `)` that text writes after `record_quotes` holds is in the output,
    /// but in text that spells a label: one that would close the title of a definition that the
    /// block reads as is escaped, which in code or inline HTML none can be
    /// (`respell_definition_start`).
    text_quotes: Vec<usize>,
    /// Where the quotes around the first title that a link or image writes after `record_quotes`
    /// holds are in the output: requoted with the quote that opened a definition's title before
    /// it, it closes that title with more on its line (`respell_definition_start`).
    pub(super) link_title: Option<(usize, usize)>,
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
    pub(super) quote_ends: Vec<NodeIndex>,
    /// Where the definition that the paragraph or setext heading being written follows across a
    /// single line ending starts, if it does, and whether it has no title. Without a title, a
    /// `"`, `'` or `(` starting the block could read back as the definition's title, and with or
    /// without one, a delimiter row starting the block could make the definition's last line a
    /// table's head. Set before each flow child is written.
    joined_definition: Option<(usize, bool)>,
    /// The innermost item `list_item` is writing, and its task marker, if any.
    pub(super) task_item: Option<(NodeIndex, Option<NodeIndex>)>,
    /// How many nodes are open, which is the depth of the next node written: the serialized node
    /// is at depth 0. See `NESTING_DEPTH_LIMIT`.
    pub(super) depth: usize,
    /// The first node written with a spelling that does not read back under the document's
    /// options, as no other does, which `to_markdown` returns as `unwritable-node` (contract 3.3).
    pub(super) unwritable: Option<NodeIndex>,
    /// Whether a container has been written with its first plan as no plan fits it (`plan.rs`),
    /// which holds only where a block in it or after it does not fit, which the line writer
    /// records in `unwritable`, so that the search and the writer cannot disagree unseen.
    pub(super) misfit: bool,
    /// Whether the plan being searched lets the lines of an HTML block after its first take
    /// spaces before the `>` of the block quote they are in (`html_spaces`): a plan without them
    /// is preferred, so a container lets them only where none fits without (`first_plan`).
    pub(super) other_line_spaces: bool,
    /// Where the flow child being written starts. Set before each flow child is written, and
    /// read first by the child, as the children of a container overwrite it.
    pub(super) position: Position,
    /// Where the children of each open list, item, block quote and footnote definition start,
    /// innermost last. The root's start at column 0.
    pub(super) frames: Vec<Position>,
    /// The item written last, and the width of its content, which a later line indented that far
    /// would continue: an item or block quote written after it, at that line's start, has fewer
    /// spaces before its marker.
    pub(super) last_item: Option<(NodeIndex, usize)>,
    /// The lines of the block quotes being written that an HTML block writes, after the quote's
    /// first, by where they are in the output, with the spaces to write before their `>` that the
    /// block's first line and its other lines take apart, so that each starts at a column it
    /// fits (`State::html_spaces`), innermost last.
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
    /// By node (`Local`), whether it writes nothing, for each asked about (`writes_nothing`).
    silent: core::cell::RefCell<Vec<Option<bool>>>,
    /// By text (`Local`), the line endings at its edges that are written `&#xA;`, found for its
    /// run of text siblings (`edge_line_bits`).
    text_runs: core::cell::RefCell<Vec<u8>>,
    /// Under `LineWrapping::Unwrap`, the values the phrasing block last asked about is written
    /// with, where they differ from the tree (`text_value`). They are found once per block, as a
    /// block is written whole before the next.
    unwrapped: core::cell::RefCell<Unwrapped>,
    /// Whether the nodes written may hold one that writes nothing (`may_write_nothing`), which
    /// only an edit or a built tree gives, so that the writer looks for them only then.
    pub(super) may_write_nothing: bool,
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

/// The text values of a phrasing block that `LineWrapping::Unwrap` writes otherwise than they
/// are (`handle::unwrapped_values`), by node, sorted, with the block they are of.
#[derive(Default)]
struct Unwrapped {
    block: Option<NodeIndex>,
    values: Vec<(NodeIndex, String)>,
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
    pub(super) node: NodeIndex,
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
    pub(super) before: Option<NodeIndex>,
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
    pub(super) fn after(position: Position, before: NodeIndex, prev: Option<usize>) -> Self {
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
    /// Whether `parent`, a list or item, asks for blank lines between its blocks: a loose list
    /// does, and an item of one, or one without a list, that records spread. An item of a tight list
    /// does not, as one would make the list loose. Other parents give `false`, which their joins do
    /// not read. The writer puts a blank line where this asks for one and one can go, and where two
    /// blocks need one (`needs_blank_line`), and does nothing else to show a list's spacing, which
    /// is a preference (`design/round-trip.md`).
    pub(super) fn records_spread<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        parent: NodeIndex,
    ) -> bool {
        match document.linked(parent).kind {
            EventKind::Start(Tag::List { tight, .. }) => !tight,
            EventKind::Start(Tag::Item { .. }) => {
                self.item_spread(document, parent) && !in_tight_list(document, parent)
            }
            _ => false,
        }
    }

    /// Whether item `item` is written with a blank line between two of its blocks, or one of its
    /// blocks before the last ends in one that an HTML block took in (`ends_in_blank_line`), either
    /// of which it reads back as spread.
    fn written_spread<S: AsRef<str>>(&self, document: &Document<S>, item: NodeIndex) -> bool {
        let spread = self.records_spread(document, item);
        let mut left = None;
        flow_children(document, item).any(|right| {
            left.replace(right).is_some_and(|left| {
                self.ends_in_blank_line(document, left)
                    || writes_blank_line(self.join(document, item, left, right, spread, false))
            })
        })
    }

    /// Whether `id` is a definition whose label starts with `^`, and holds no whitespace, which
    /// reads back as a footnote definition where the options read those
    /// (`document::caret_definition`).
    pub(super) fn caret_definition<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        id: NodeIndex,
    ) -> bool {
        crate::document::caret_definition(&document.linked(id).kind, document.source(), &self.parse)
    }

    pub fn container_flow<S: AsRef<str>>(
        &mut self,
        document: &Document<S>,
        parent: NodeIndex,
    ) -> Result<(), Message> {
        let mut children = flow_children(document, parent).peekable();
        let spread = self.records_spread(document, parent);
        let tight_definitions = self.tight_definitions(document, parent, spread);
        let mut before = None;
        // Whether the join before the child is a blank line, which ends an empty item.
        let mut blank = false;
        while let Some(child) = children.next() {
            if !matches!(
                document.linked(child).kind,
                EventKind::Start(Tag::List { .. })
            ) {
                self.bullet_last_used = None;
            }
            self.atx_heading = matches!(
                document.linked(child).kind,
                EventKind::Start(Tag::Heading(_))
            ) && !self.setext_heading(document, child);
            self.rule_after_text = matches!(document.linked(child).kind, EventKind::Rule)
                && before.is_some_and(|before| {
                    matches!(
                        document.linked(before).kind,
                        EventKind::Start(Tag::Paragraph { .. }) | EventKind::Definition { .. }
                    )
                })
                && !self.output.ends_with("\n\n");
            // A definition whose label starts with `^` reads back as a footnote definition at the
            // start of a line, so it is written only as a continuation line of the definition
            // before it, indented so it starts no footnote definition (#208).
            if crate::document::caret_definition_alone(
                &document.linked(child).kind,
                before.is_some_and(|before| is_definition(document, before)),
                document.source(),
                &self.parse,
            ) {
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
                    Position::after(
                        frame,
                        before,
                        self.left_width(document, before, width, || blank),
                    )
                }
            };
            let quote_ends = self.quote_ends.len();
            if let Some(quote) = children
                .peek()
                .and_then(|&next| self.quote_end_within(document, parent, child, next, spread))
            {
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
                // columns allow it, starts its own (`block_parser::continuing_html`).
                if let Some(shape) = self.shape(document, child) {
                    if shape.unclosed
                        || self
                            .shape(document, next)
                            .is_some_and(|next| shape.continued_by(next, &self.parse))
                    {
                        self.no_spelling_of(child);
                    }
                }
                let separator = self.join(document, parent, child, next, spread, tight_definitions);
                self.output.push_str(separator);
                blank = writes_blank_line(separator);
                if let EventKind::Definition { title, .. } = &document.linked(child).kind {
                    let joined = separator == "\n"
                        && match document.linked(next).kind {
                            EventKind::Start(Tag::Paragraph { .. }) => true,
                            EventKind::Start(Tag::Heading(_)) => {
                                self.setext_heading(document, next)
                            }
                            _ => false,
                        };
                    self.joined_definition = joined.then_some((start, title.is_none()));
                }
            }
            before = Some(child);
        }
        Ok(())
    }

    /// Whether adjacent definitions in `parent`, whose joins are blank lines where `spread`, are
    /// joined by a line ending. With `Options::tight_definitions`, they are, but where no other
    /// join of an item that is spread is a blank line, as where it holds only definitions (#423).
    pub(super) fn tight_definitions<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        parent: NodeIndex,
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

    /// The join between flow children `child` and `next` of `parent`, where its
    /// joins are blank lines when `spread`, and adjacent definitions are joined by a line ending
    /// when `tight_definitions` (`tight_definitions`).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn join<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        parent: NodeIndex,
        child: NodeIndex,
        next: NodeIndex,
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
            self.default_separator(document, child, next, parent, spread)
        }
    }

    pub fn container_phrasing<S: AsRef<str>>(
        &mut self,
        document: &Document<S>,
        parent: NodeIndex,
        info: &Info,
    ) -> Result<(), Message> {
        let start = self.output.len();
        let kind = &document.linked(parent).kind;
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
        parent: NodeIndex,
    ) -> Vec<NodeIndex> {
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
        parent: NodeIndex,
        children: &mut Vec<NodeIndex>,
    ) {
        children.extend(flow_children(document, parent).filter(|&child| {
            match &document.linked(child).kind {
                EventKind::Text(value) => !self.text_writes_nothing(document, child, value),
                EventKind::Html {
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
        from: Option<NodeIndex>,
        back: bool,
    ) -> Option<NodeIndex> {
        if !self.may_write_nothing && self.serialization_root == Some(NodeIndex::ROOT) {
            return from;
        }
        core::iter::successors(from, |&id| {
            if back {
                document.previous_sibling(id)
            } else {
                document.linked(id).next_sibling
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
    pub(super) fn writes_nothing<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        id: NodeIndex,
    ) -> bool {
        self.writes_nothing_at(document, id, 0)
    }

    #[inline]
    fn writes_nothing_at<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        id: NodeIndex,
        depth: usize,
    ) -> bool {
        match &document.linked(id).kind {
            EventKind::Text(value) => self.text_writes_nothing(document, id, value),
            EventKind::Html {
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

    /// Whether text `id`, of `value`, writes nothing: where it is empty, or where a run that
    /// `LineWrapping::Unwrap` writes as one space goes on through it to sibling text after it
    /// (`text_value`), which the writer then looks for (`may_write_nothing`).
    #[inline]
    fn text_writes_nothing<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        id: NodeIndex,
        value: &Text<'_>,
    ) -> bool {
        // Only text of spaces, tabs and line endings alone can be written as nothing, so other text
        // asks for no unwrapped values, which may be of a block other than the one written.
        empty_value(value)
            || self.options.line_wrapping != LineWrapping::Preserve && {
                let value = value.resolve(document.source()).unwrap();
                spaces_tabs_and_line_endings(value)
                    && self.text_value(document, id, value).is_empty()
            }
    }

    /// Whether attention `id`, at `depth`, writes nothing (`writes_nothing`): not where its first
    /// child is a leaf that writes something, as nearly always.
    #[inline]
    fn attention_writes_nothing<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        id: NodeIndex,
        depth: usize,
    ) -> bool {
        let Some(first) = document.linked(id).first_child else {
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
        id: NodeIndex,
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

    /// Whether no sibling before phrasing node `id` writes anything (`writes_nothing`). The walk
    /// back stops at the nearest that does, so asking it of each child that writes something takes
    /// time linear in the children.
    pub(super) fn is_written_first<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        id: NodeIndex,
    ) -> bool {
        self.nearest_written(document, document.previous_sibling(id), true)
            .is_none()
    }

    /// Take back a list of `children`, to collect others into.
    fn done_with(&mut self, mut children: Vec<NodeIndex>) {
        children.clear();
        self.child_lists.push(children);
    }

    /// Write phrasing node `id` on its own (`to_markdown_node`), as the content of an inline
    /// document that holds only it, so that it is escaped as a paragraph's content is.
    /// Attention is written by `write_node`, which writes it so too.
    pub fn phrasing_root<S: AsRef<str>>(
        &mut self,
        document: &Document<S>,
        id: NodeIndex,
        info: &Info,
    ) -> Result<String, Message> {
        if is_attention(document, id) {
            return self.handle(document, id, info);
        }
        self.inline_content(document, id, info)?;
        // Written alone, the node starts the output, as the inline document that holds only it
        // does, so a first line of `+++` that a later line closes gets its `+` escaped as there
        // (`Tag::Document`, #244): one text can hold those lines, as its line endings are in it.
        // Attention, written first above, starts with its run, which opens no frontmatter.
        if self.parse.frontmatter
            && crate::block_parser::frontmatter::scan(self.output.as_bytes(), 0).is_some()
        {
            self.splice(0..0, "\\");
        }
        Ok(core::mem::take(&mut self.output))
    }

    /// Write phrasing node `id` as the content of an inline document that holds only it.
    fn inline_content<S: AsRef<str>>(
        &mut self,
        document: &Document<S>,
        id: NodeIndex,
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
    /// paragraph (#461). A line ending in text at its edges is written `&#xA;`, which reads back as
    /// it, and a hard break that starts it reads back as it is.
    fn inline_document_end<S: AsRef<str>>(
        &mut self,
        document: &Document<S>,
        children: impl IntoIterator<Item = NodeIndex>,
    ) {
        if let Some(last) = children
            .into_iter()
            .last()
            .filter(|&last| matches!(document.linked(last).kind, EventKind::HardBreak))
        {
            self.no_spelling_of(last);
        }
    }

    /// Write phrasing `children`, as the content of a block if `block`.
    fn phrasing_in<S: AsRef<str>>(
        &mut self,
        document: &Document<S>,
        children: &[NodeIndex],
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
            self.label_code = None;
            // Each block clears what it recorded once it is written, and a link records only
            // where its `[` is the block's first byte, as only the block's first child writes
            // there (`link_label`).
            debug_assert!(
                !self.record_quotes && self.text_quotes.is_empty() && self.link_title.is_none()
            );
            self.first_link = Some(start);
            // A reference ends no label of an earlier block that the block's own phrasing
            // reads, and `indent_lines` moves earlier blocks without it.
            self.label_end = None;
        }
        let open_labels = self.open_labels.len();
        let written = self.phrasing(document, children, info);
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
            let label_code = self.label_code.take();
            if !self.stack.contains(&ConstructName::HeadingAtx) {
                if let Some(first) = self.starts_first_line(document, children) {
                    // Link text can hold the `]:` that makes the block start with a definition,
                    // or a footnote definition, which no escape keeps from it in code or inline
                    // HTML, as in ``[`]:x`](u)``, a `]` in text being escaped already (#493).
                    if matches!(document.linked(first).kind, EventKind::Start(Tag::Link(_)))
                        && self.output[start..].starts_with('[')
                    {
                        let starts = match self.definition_at(start) {
                            Some((label, _)) => {
                                self.respell_definition_start(start, label, label_code);
                                self.definition_at(start).is_some()
                            }
                            // A footnote definition needs a `^` first in the link's text, which
                            // `link_label` escapes where the dialect reads one.
                            None => {
                                self.parse.footnote
                                    && crate::block_parser::starts_footnote_definition(
                                        &self.output.as_bytes()[start..],
                                    )
                            }
                        };
                        if starts {
                            self.first_line_starts_block(first);
                        }
                    }
                    if joined_definition.is_some() && self.starts_html_block(start) {
                        // Indented, the line continues the definition's paragraph (#193).
                        self.splice(start..start, "    ");
                    } else if self.starts_html_block(start) {
                        // Read where a block starts, a first line that starts an HTML block
                        // reads back as one, so the block has no spelling here, but on the line
                        // after a definition (#193, #296). A line ending in text after a tag
                        // first on it is written `&#xA;`, so the tag is not alone on its line
                        // (`tag_alone_before`, #609).
                        self.first_line_starts_block(first);
                    }
                }
                self.escape_delimiter_rows(
                    document,
                    start,
                    joined_definition.map(|(definition, _)| definition),
                    self.line_block,
                );
            }
            // Nothing after the block reads what it recorded for a definition, which only a
            // link that started it records.
            if self.record_quotes {
                self.record_quotes = false;
                self.text_quotes.clear();
                self.link_title = None;
            }
            self.first_link = None;
        }
        Ok(())
    }

    /// Respell the block written from `start`, which starts with a link that reads as a
    /// definition whose label ends at `label`, so that it reads as none where it can, which only
    /// the code and inline HTML in the link's text make it (`phrasing_in`, #493). Where the label
    /// ends in code written without padding (`label_code`), a space inside each of its
    /// delimiters, which the parser strips, puts a space in the label, which no footnote label
    /// holds, and ends the destination before the closing delimiter, which starts no title, as
    /// ``[` ]:x `](u)`` is a link, unless the delimiter is the destination, as for code `]:`.
    /// Where a definition is still read and its title opens in quotes and goes on over the title
    /// of a link or image (`link_title`), that title is rewritten in the same quotes, at the
    /// first of which the definition's title closes with more on its line, so no definition is
    /// read: ``[` ]:x ' `](u '1')\n<i c='\n'>`` is a link, where a title written with `"` would
    /// let the definition's close at the end of the inline HTML's first line. Otherwise, where it
    /// has a title, each `"`, `'` or `)` that text writes (`text_quotes`) and that would close it
    /// is escaped, after which the title goes on, as ``[` ]:x ' `](u)\na\'`` is a link: the scan
    /// goes on after each, so it passes over the block once, and the escapes are written in one
    /// pass. What is left has no spelling: a definition with no title whose label ends in inline
    /// HTML or whose destination is the code's closing delimiter, and a title that a quote or `)`
    /// in inline HTML, or in a reference's label, closes, with no title of a link or image in it,
    /// or with one that starts with a line ending, at whose opening quote, rewritten, it still
    /// closes.
    fn respell_definition_start(
        &mut self,
        start: usize,
        label: usize,
        label_code: Option<(usize, usize)>,
    ) {
        if let Some((open, close)) =
            label_code.filter(|&(open, close)| (open..close).contains(&label))
        {
            self.splice(close..close, " ");
            self.splice(open..open, " ");
        }
        let Some((_, Some(mut end))) = self.definition_at(start) else {
            return;
        };
        let mut marker = self.output.as_bytes()[end];
        // The splice replaces the title, so it is taken first. A title that opens before the
        // definition's, in an angle destination, is requoted too, which leaves the definition's
        // as it was, and the walk goes on from where that closes.
        if let Some((open, close)) = self.link_title.take().filter(|&(open, _)| {
            open < end && marker != b')' && self.output.as_bytes()[open] != marker
        }) {
            let title = requoted(&self.output[open + 1..close], marker);
            self.splice(open..close + 1, &title);
            // Where the definition's title opened before it, it closes at its opening quote now,
            // which no text writes, so the walk below escapes nothing and the check after
            // refuses, as nothing follows that quote on its line.
            let Some((_, Some(after))) = self.definition_at(start) else {
                return;
            };
            end = after;
            marker = self.output.as_bytes()[end];
        }
        let quotes = core::mem::take(&mut self.text_quotes);
        let mut escaped = Vec::new();
        let mut next = 0;
        loop {
            while quotes.get(next).is_some_and(|&quote| quote < end) {
                next += 1;
            }
            if quotes.get(next) != Some(&end) {
                break;
            }
            escaped.push(end);
            match crate::block_parser::definition_title_end(&self.output, end + 1, marker) {
                Some(after) => end = after,
                None => break,
            }
        }
        // The list is kept for the next block, and read no more in this one, so the escapes move
        // none of it.
        let mut quotes = quotes;
        quotes.clear();
        self.text_quotes = quotes;
        self.escape_at_each(&escaped);
    }

    /// Set up the write of flow child `node` as its container writes it, after what comes before
    /// it, so that writing it alone finds the spelling it has in its place (`markdown::write`): a
    /// task item's paragraph follows its checkbox, and a paragraph or setext heading that continues
    /// the definition before it follows that definition, which is written first, as
    /// `container_flow` writes them. Any other block that follows a definition on the next line,
    /// in an item that asks for no blank line, is written as after one all the same: that changes
    /// only its spelling, not whether it has one.
    pub(super) fn enter_place<S: AsRef<str>>(
        &mut self,
        document: &Document<S>,
        node: NodeIndex,
        info: &Info,
    ) {
        let parent = document.linked(node).parent;
        if crate::document::is_task_paragraph(document.arena().view(), node) {
            self.task_item = parent.map(|item| (item, Some(node)));
        }
        let Some((_, before)) = definition_before(document, node)
            .filter(|&(_, before)| self.continues_definition(document, before, node))
        else {
            return;
        };
        let EventKind::Definition { title, .. } = &document.linked(before).kind else {
            unreachable!("the block follows a definition");
        };
        // The definition's own spelling is its place's, which the block does not change, and a write
        // of it fails only where the options are invalid, which a write of the document returns.
        let unwritable = self.unwritable;
        let start = self.output.len();
        let _ = self.write_node(document, before, info);
        self.unwritable = unwritable;
        self.output.push('\n');
        self.joined_definition = Some((start, title.is_none()));
    }

    /// Where the `]` that ends the label of the definition that the output from `start` starts
    /// is, and the marker that closes its title, where it has one, or `None` where it starts
    /// none.
    #[inline(always)]
    fn definition_at(&self, start: usize) -> Option<(usize, Option<usize>)> {
        crate::block_parser::definition_ends(&self.output[start..])
            .map(|(label, title)| (start + label, title.map(|title| start + title)))
    }

    /// Whether the block written at `output[start..]` starts an HTML block on its first line, as
    /// read where a block starts.
    fn starts_html_block(&self, start: usize) -> bool {
        crate::block_parser::starts_html_block(&self.output.as_bytes()[start..], &self.parse)
    }

    /// The first of `children`, the phrasing of a block, where it starts the block's first line: in
    /// a task item's paragraph, the checkbox is written before it.
    fn starts_first_line<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        children: &[NodeIndex],
    ) -> Option<NodeIndex> {
        children.first().copied().filter(|&first| {
            !document
                .linked(first)
                .parent
                .is_some_and(|parent| self.is_task_paragraph(document, parent))
        })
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
        block: Option<NodeIndex>,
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
        id: NodeIndex,
    ) -> Result<Option<&'static [&'static str]>, Message> {
        let kind = &document.linked(id).kind;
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
        id: NodeIndex,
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
        id: NodeIndex,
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
        nested.map(move |at| match document.linked(at).kind {
            _ if at == id => sequence.len(),
            EventKind::Start(Tag::Strong) => 2,
            _ => 1,
        })
    }

    /// How many slots the write keeps by node, for the tests.
    #[cfg(test)]
    pub(super) fn kept_by_node(&self) -> usize {
        self.attention_plan.len()
            + self.text_runs.borrow().len()
            + self.plans.kept_by_node()
            + self.shapes.borrow().len()
            + self.silent.borrow().len()
    }

    /// The choice the plan of the scope being written made for `id` (`attention::plan`).
    #[inline]
    fn planned(&self, id: NodeIndex) -> attention::Choice {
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
        children: &[NodeIndex],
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
        children: &[NodeIndex],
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
        children: &[NodeIndex],
        depth: usize,
        info: &Info,
        pieces: &mut Vec<Piece>,
        ids: &mut Vec<NodeIndex>,
    ) -> Result<Range<usize>, Message> {
        let start = pieces.len();
        for &child in children {
            pieces.push(match &document.linked(child).kind {
                // Written below, once what is written around them is known.
                EventKind::Text(_) | EventKind::HardBreak => Piece::Empty,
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
            let kind = &document.linked(child).kind;
            let leaf = match (&pieces[index], kind) {
                (Piece::Attention { sequences, .. }, _) => {
                    // Its children are planned with it, written after its opening run.
                    let marker = &sequences[0][..1];
                    // One ASCII byte, pushed as a character, which needs no copy of a slice.
                    let byte = char::from(marker.as_bytes()[0]);
                    let children = self.written_children(document, child);
                    let opening = self.output.len();
                    self.output.push(byte);
                    let info = Info::new(marker, marker);
                    let range = self.pieces(document, &children, depth + 1, &info, pieces, ids);
                    self.done_with(children);
                    let Ok(range) = range else {
                        self.restore(scope);
                        return range;
                    };
                    self.output.push(byte);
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
        child: NodeIndex,
        next: Option<NodeIndex>,
        info: &Info,
        scope: usize,
        depth: usize,
    ) -> Option<Piece> {
        let EventKind::Text(text) = &document.linked(child).kind else {
            return None;
        };
        let value = text.resolve(document.source()).unwrap();
        // Text that `LineWrapping::Unwrap` writes other than as it is (`text_value`) is written on
        // trial, which is rare enough that this need not carry the value written.
        if self.options.line_wrapping != LineWrapping::Preserve
            && self.unwrapping_changes(document, child, value)
        {
            return None;
        }
        let node = document.linked(child);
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
                .parent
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
                matches!(character, '\n' | '\r') || dots && character.is_ascii_digit()
            }) {
                return None;
            }
        }
        // Whether what is written after the text is a line ending, or nothing, before which a
        // space or tab is escaped. Attention, code and a link start with a character other than
        // one, and the next sibling edits no text before them but a link before a letter or digit
        // that a scheme or email written bare would take (`encodes_before`).
        let line_end = match next.map(|next| (next, &document.linked(next).kind)) {
            // No character other than these starts with their bytes.
            None => info
                .after
                .as_bytes()
                .first()
                .is_none_or(|&byte| matches!(byte, b'\n' | b'\r')),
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
    fn edges<S: AsRef<str>>(document: &Document<S>, id: NodeIndex) -> (Kind, Kind, bool) {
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
        match &document.linked(id).kind {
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
        block: Option<NodeIndex>,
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
        if self.in_first_link && !self.record_quotes && value.contains(']') {
            self.record_quotes = true;
        }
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
        children: &[NodeIndex],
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
        // What the block's code and text recorded on trial is after where the trial started. A
        // trial writes no link or image, so it takes no `first_link`, and one that set
        // `record_quotes` leaves it so, which records more but drops nothing, until the block
        // clears it.
        self.drop_definition_offsets(trial.output);
        self.defer_literals = trial.defer_literals;
        self.depth = trial.depth;
        self.stack.truncate(trial.stack);
        self.open = trial.open;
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
        children: &[NodeIndex],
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
        let text = match &document.linked(next).kind {
            EventKind::Text(value) => Some(
                value
                    .resolve(document.source())
                    .expect("document text is valid"),
            ),
            _ => None,
        };
        // As in `verbatim_text`, the value written (`text_value`) is told once.
        let unwrapped;
        let text = if self.options.line_wrapping == LineWrapping::Preserve {
            text
        } else {
            unwrapped = text.map(|text| self.unwrapped_value(document, next, text));
            unwrapped.as_deref()
        };
        // Whether the child at `index`, of `value`, is a line ending alone that ends the children,
        // which is written as after them.
        let ends_children =
            |index: usize, value: &str| index + 1 == children.len() && value == "\n";
        match text.map(str::as_bytes) {
            Some([b'\n', ..]) => {
                // A line ending that starts text is written `&#xA;` where its edges write it so
                // (`line_edges`).
                if self.edge_line_bits(document, next) & FIRST_LINE != 0 {
                    return Ok("&\0");
                }
                // Text that starts with a line ending that does not end the children is written
                // with it as a line ending where line endings in text are not encoded and lines
                // are not unwrapped, or as `&#xA;` after one, which the child then ends with, and
                // whose escapes no character after it changes. The NUL stands for the rest of the
                // next node and after.
                if !ends_children(position + 1, text.unwrap())
                    && !super::escape::line_endings_encoded(&self.stack)
                {
                    return Ok("\n\0");
                }
            }
            Some([b' ' | b'\t', ..]) => {
                // Spaces and tabs alone in text before such a line ending, which text that starts
                // with one is not, end a line, so they are written as references, which start
                // with `&`, as neither the trial below, which writes them before nothing, nor
                // `blank_start` sees.
                let line = children.get(position + 2).and_then(|&line| {
                    let EventKind::Text(value) = &document.linked(line).kind else {
                        return None;
                    };
                    Some(self.text_value(document, line, value.resolve(document.source()).unwrap()))
                });
                if line.is_some_and(|line| {
                    line.starts_with('\n') && !ends_children(position + 2, &line)
                }) && text.is_some_and(spaces_and_tabs)
                    && !super::escape::line_endings_encoded(&self.stack)
                    && self.edge_line_bits(document, children[position + 2]) & FIRST_LINE == 0
                {
                    return Ok("&\0");
                }
            }
            _ => {}
        }
        // Where the child ends with a character known without writing it, the next one is
        // judged after it (#304).
        let known = last(self).and_then(|last| self.blank_start(text, last));
        if let Some(first) = known {
            let length = first.encode_utf8(buffer).len();
            return Ok(core::str::from_utf8(&buffer[..length + 1]).expect("NUL is a character"));
        }
        let trial = self.trial();
        let start = trial.output;
        let result = current(self).and_then(|()| {
            let end = self.output.len();
            let written = self.output[start..].chars().next_back();
            if let Some(first) = written.and_then(|last| self.blank_start(text, last)) {
                return Ok(first);
            }
            let before = match &context.before {
                Before::Literal(value) => Before::Output(value, start..end),
                Before::Output(lead, range) => Before::Output(lead, range.start..end),
            };
            // Text that starts with a line ending, after spaces and tabs, if any, and ends the
            // children is written here as after them: a line ending that ends a block is written
            // `&#xA;`, before which no marker starts a line and no space ends one, as before the
            // line ending of the text it reads back as, which is escaped whatever is before it
            // (#347), and the spaces and tabs before it as they are.
            let closing = position + 2 == children.len()
                && text.is_some_and(|text| text.trim_start_matches([' ', '\t']).starts_with('\n'));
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

    /// The first character of `next`, the next sibling where it is text, written after output
    /// that ends with `last`, if it is a space, tab or `.` that is written as it is, which
    /// `after_child` then need not write it to learn (#304). Text is written with its escapes
    /// alone (`text`), and no escape applies to a space or tab but before a line ending, after
    /// one, or at the edge of a context, so one before a character other than whitespace, or
    /// alone, as `text` is written before nothing but outside a table cell, after output that
    /// ends in none of those, is written as it is, nor to a `.` but after an ASCII digit. Text
    /// near the nesting limit is written to learn it.
    fn blank_start(&self, next: Option<&str>, last: char) -> Option<char> {
        let mut characters = next?.chars();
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
                !matches!(last, '\r' | '\n')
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
        child: NodeIndex,
        info: &Info,
        edge: &Edge,
        plan: attention::Choice,
        next: Option<NodeIndex>,
    ) -> Result<(), Message> {
        let start = self.output.len();
        let kind = &document.linked(child).kind;
        let text = matches!(kind, EventKind::Text(_));
        // Attention can encode the first character of text, which ends a literal there, so
        // literals are escaped once it has.
        self.defer_literals = text;
        self.write_node(document, child, info)?;
        // Only text has its edges edited after it is written.
        if !text {
            return Ok(());
        }
        let literals = core::mem::replace(&mut self.defer_literals, false);
        // A line ending written as it is, alone in its run of text, as between two links, has no
        // edge that the plan encodes, no character that a link or code after it, or an email,
        // can need edited, and no literal, so nothing below edits it.
        if self.output.len() == start + 1
            && self.output.as_bytes()[start] == b'\n'
            && plan & (attention::ENCODE_FIRST | attention::ENCODE_LAST) == 0
            && info.text_run.is_none_or(|run| run == start)
        {
            return Ok(());
        }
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
        // What is written before the child is not the child's to edit.
        match next
            .filter(|_| self.output.len() > start)
            .map(|next| &document.linked(next).kind)
        {
            Some(EventKind::Code {
                language: Some(_), ..
            }) => self.separate_language(start),
            Some(EventKind::Start(Tag::Link(target)))
                if target.destination().is_some_and(|(destination, _)| {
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
        // The edits to its edges write a reference or an escape, so no `:`, `.` or `@` either.
        debug_assert!(literals || !self.output[start..].contains([':', '.', '@']));
        if literals && self.literals() {
            self.escape_literals(start, info);
        }
        self.open_email(start);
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
        self.escape_at_each(&escaped);
    }

    /// Write a backslash before each character at `escaped`, in output order, in one pass over
    /// the output after the first. The character moves with its backslash, as what is after it
    /// does.
    fn escape_at_each(&mut self, escaped: &[usize]) {
        let Some(&from) = escaped.first() else {
            return;
        };
        self.rewrite(from, |value, output| {
            let mut cursor = 0;
            for &at in escaped {
                output.push_str(&value[cursor..at - from]);
                output.push('\\');
                cursor = at - from;
            }
            output.push_str(&value[cursor..]);
        });
        self.move_offsets(
            from,
            |offset| offset + escaped.partition_point(|&at| at <= offset),
            |offset| offset + escaped.partition_point(|&at| at < offset),
        );
    }

    /// Serialize phrasing children, returning where the last one begins if it is text.
    ///
    /// `edge` edits the first child if it is text.
    fn phrasing_children<S: AsRef<str>>(
        &mut self,
        document: &Document<S>,
        children: &[NodeIndex],
        info: &Info,
        edge: &Edge,
    ) -> Result<Option<usize>, Message> {
        let start = self.output.len();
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
            .and_then(|&first| document.linked(first).parent)
            .is_some_and(|parent| self.is_task_paragraph(document, parent));
        for (position, &child) in children.iter().enumerate() {
            let kind = &document.linked(child).kind;
            // Planning the attention above has checked its options.
            let sequences = self.attention_sequences(document, child).ok().flatten();
            if sequences.is_some() && self.planned(child) == attention::EMPTY {
                continue;
            }
            let before = if self.output.len() == start {
                match &info.before {
                    // A line ending that starts a task item's paragraph ends the line that holds
                    // the checkbox and the space after it, which the parser reads as the line's
                    // trailing whitespace, so it is written as it is (#369).
                    Before::Literal(_) if task && self.starts_with_line(document, child) => {
                        Before::Literal(" ")
                    }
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
                // split into nodes. A line ending written first in a task item's paragraph ends
                // the line that holds the checkbox and the space after it, which is not blank
                // (#369).
                let lead = match &info.before {
                    Before::Literal(_) if task && self.output[start..].starts_with('\n') => " ",
                    Before::Literal(value) => value,
                    Before::Output(..) => "",
                };
                Before::Output(lead, start..self.output.len())
            };
            let text = matches!(kind, EventKind::Text(_));
            let leaf = matches!(kind, EventKind::Text(_) | EventKind::HardBreak);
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
                    EventKind::Text(_) | EventKind::HardBreak => {
                        let plan = self.planned(child);
                        self.write_leaf(document, child, &info, &pending, plan, next)?;
                        if self.record_quotes && matches!(kind, EventKind::Text(_)) {
                            let written = &self.output.as_bytes()[length..];
                            self.text_quotes.extend(
                                memchr::memchr3_iter(b'"', b'\'', b')', written)
                                    .map(|at| length + at),
                            );
                        }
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
        }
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
        id: NodeIndex,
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
    pub(super) fn no_spelling_of(&mut self, id: NodeIndex) {
        self.unwritable.get_or_insert(id);
    }

    /// Record that the block being written starts with a first line that reads as another block,
    /// an HTML block or a definition, which it has no spelling for, as `first` starts it. Written
    /// in its place, as an edit checks a block it has changed (`markdown::check_in_place`), the
    /// block is not refused for it, as the commit gives such a block a leading space, which
    /// writes it (`markdown::first_line_reads_as_block`).
    fn first_line_starts_block(&mut self, first: NodeIndex) {
        self.first_line_block = true;
        if !self.in_place {
            self.no_spelling_of(first);
        }
    }

    /// Whether `kind` has a spelling inside the constructs being written, which `open` counts,
    /// so that no ancestor is looked up and no stack is read: no footnote call in link text, as the
    /// parser reads none there, and in a table cell or an ATX heading, which are one line, what
    /// the commit's repairs judge the same way (`stream::spells_on_one_line`), but for a soft
    /// break that unwrapping writes as a space (contract 1.2 and 3.3). `write_node` asks it of
    /// those kinds of leaf alone.
    #[inline]
    fn spells_here(&self, kind: &EventKind<'_>, source: &str) -> bool {
        let [labels, cells, headings] = self.open;
        match kind {
            EventKind::FootnoteReference { .. } => labels == 0,
            _ => {
                cells == 0 && headings == 0
                    || crate::stream::spells_on_one_line(kind, source, cells > 0)
            }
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

    /// Drop what the block being written has recorded in its code and text from `at` on, for a
    /// link that reads as a definition (`respell_definition_start`): where a trial that started
    /// there is put back, where text there spells a label or is checked against one, and where it
    /// is replaced, as by the label of a reference as authored, or is not written at all. What
    /// it held is then judged as written, which refuses where it would have been respelled.
    pub(super) fn drop_definition_offsets(&mut self, at: usize) {
        // Only a link that starts a block records them, and it sets `record_quotes` first.
        if !self.record_quotes {
            return;
        }
        if self.label_code.is_some_and(|(open, _)| open >= at) {
            self.label_code = None;
        }
        let first = from_the_end(&self.text_quotes, at);
        self.text_quotes.truncate(first);
        if self.link_title.is_some_and(|(open, _)| open >= at) {
            self.link_title = None;
        }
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
    /// `start` and ends with `finish`. The lines of block quotes (`quote_lines`) that HTML blocks
    /// write, and the definition a paragraph follows (`joined_definition`) are before every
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
        // Only a link that starts a block records these, and it sets `record_quotes` first.
        if self.record_quotes {
            if let Some((open, close)) = &mut self.label_code {
                *open = start(*open);
                *close = finish(*close);
            }
            let first = from_the_end(&self.text_quotes, from);
            for offset in &mut self.text_quotes[first..] {
                *offset = start(*offset);
            }
            if let Some((open, close)) = &mut self.link_title {
                *open = start(*open);
                *close = start(*close);
            }
        }
        self.line_start = start(self.line_start);
        self.phrasing_start = start(self.phrasing_start);
    }

    /// Write text `id` as `value`, the value it is written with (`text_value`), with the line
    /// endings at its edges that are written `&#xA;` marked (`line_edges`).
    #[inline]
    fn write_text<S: AsRef<str>>(
        &mut self,
        document: &Document<S>,
        id: NodeIndex,
        value: &str,
        info: &Info,
    ) -> Result<(), Message> {
        // Few texts start or end with a line ending, past spaces and tabs.
        if edge_lines(value.as_bytes()) {
            self.line_edges(document, id);
        }
        self.text(value, info)
    }

    fn write_node<S: AsRef<str>>(
        &mut self,
        document: &Document<S>,
        id: NodeIndex,
        info: &Info,
    ) -> Result<(), Message> {
        if !self.open() {
            return Err(nesting_too_deep());
        }
        let node = document.linked(id);
        let source = document.source();
        if matches!(
            node.kind,
            EventKind::FootnoteReference { .. }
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
                        let syntax = document.syntax_at(id);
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
                        .all(|child| is_phrasing(&document.linked(child).kind))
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
                            matches!(document.linked(first).kind, EventKind::Rule)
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
                    // nothing, which reads back as no attention. Normalizing removes it from the
                    // document's child lists, but leaves a detached tree as it is, so it has no
                    // spelling there (#351).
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
                                && crate::node_syntax::call_label(label);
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
                                (
                                    definition.is_some() || unbound_references,
                                    definition.is_some(),
                                ),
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
            EventKind::Text(text) => {
                let value = text.resolve(source).unwrap();
                // As in `verbatim_text`, the value written (`text_value`) is told once.
                if self.options.line_wrapping == LineWrapping::Preserve {
                    self.write_text(document, id, value, info)
                } else {
                    let value = self.unwrapped_value(document, id, value);
                    self.write_text(document, id, &value, info)
                }
            }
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
                self.code(value, info)
            }
            EventKind::Html { value, block: true } => {
                self.html_block(document, id, value.resolve(source).unwrap());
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

    /// Write HTML block `id` of `value`, checking that its lines start where they are written at
    /// columns they fit, and record the spaces before `>` that its lines take for that, its first
    /// and each of its others, which `blockquote` writes (`html_spaces`).
    fn html_block<S: AsRef<str>>(&mut self, document: &Document<S>, id: NodeIndex, value: &str) {
        let (first, rest) = self
            .html_spaces(document, id, self.position, true)
            .unwrap_or_else(|| {
                self.no_spelling_of(id);
                (0, 0)
            });
        let start = self.output.len();
        if first > 0 {
            self.quote_lines.push((start, first));
        }
        self.output.push_str(value);
        if rest > 0 {
            // A value's line endings are LF (contract 1.4).
            self.quote_lines.extend(
                memchr::memchr_iter(b'\n', value.as_bytes())
                    .map(|ending| (start + ending + 1, rest)),
            );
        }
    }

    fn render_table<S: AsRef<str>>(
        &mut self,
        document: &Document<S>,
        id: NodeIndex,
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
        rows: impl Iterator<Item = (NodeIndex, bool)>,
        table: Option<NodeIndex>,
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
        row: NodeIndex,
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

    /// Whether flow child `right` is a paragraph or setext heading whose first line
    /// would start an HTML block, after `left`, a definition. It has no other spelling than on the
    /// line after the definition, which leaves the parser's paragraph open to continue with it,
    /// indented so it starts no block (#193), so the join between them is a line ending, even
    /// where a blank line is asked for (#420).
    fn continues_definition<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        left: NodeIndex,
        right: NodeIndex,
    ) -> bool {
        matches!(document.linked(left).kind, EventKind::Definition { .. })
            && match document.linked(right).kind {
                EventKind::Start(Tag::Paragraph { .. }) => true,
                EventKind::Start(Tag::Heading(_)) => self.setext_heading(document, right),
                _ => false,
            }
            && starts_with_block_html(document, flow_children(document, right))
    }

    /// Whether flow child `block` writes nothing, as only one of a tree that is not normalized
    /// does: a list without items, or a paragraph whose children all write nothing
    /// (`writes_nothing`), if it has any, but not a task item's, which has the checkbox on its
    /// line. An item that starts with one starts as an empty item does, with nothing after its
    /// marker. `Document::normalize` asks this too (`Spacing`), before it has the links back
    /// between siblings right again, so this follows only the links forward.
    fn block_writes_nothing<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        block: NodeIndex,
    ) -> bool {
        // The paragraph after the checkbox is known for the item being written, so that this takes
        // no time in the separators before it for each block of that item.
        let checkbox = || {
            let item = document.linked(block).parent;
            let paragraph = match self.task_item {
                Some((written, paragraph)) if item == Some(written) => paragraph,
                _ => item
                    .and_then(|item| super::handle::item_task(document, item))
                    .map(|(paragraph, _)| paragraph),
            };
            paragraph == Some(block)
        };
        match document.linked(block).kind {
            EventKind::Start(Tag::List { .. }) => flow_children(document, block).next().is_none(),
            EventKind::Start(Tag::Paragraph { .. }) => {
                flow_children(document, block).all(|child| self.writes_nothing(document, child))
                    && !checkbox()
            }
            _ => false,
        }
    }

    /// Whether item `item` is written as an empty one, which a blank line ends: it holds no block
    /// that writes something (`block_writes_nothing`).
    fn empty_item<S: AsRef<str>>(&self, document: &Document<S>, item: NodeIndex) -> bool {
        flow_children(document, item).all(|block| self.block_writes_nothing(document, block))
    }

    pub(super) fn default_separator<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        left: NodeIndex,
        right: NodeIndex,
        parent: NodeIndex,
        spread: bool,
    ) -> &'static str {
        let left_kind = &document.linked(left).kind;
        let unclosed = self.takes_blank_line(document, left);
        if unclosed {
            return "\n";
        }
        if self.continues_definition(document, left, right) {
            return "\n";
        }
        if in_list(document, parent) {
            // What writes nothing leaves its line blank, so nothing need be kept from it, and at
            // the start of an item, a blank line after it would end the item: `-\n  10. a`.
            if self.block_writes_nothing(document, left) {
                return "\n";
            }
            if self.needs_blank_line(document, left, right) {
                return "\n\n";
            }
            // A line of `>` alone ends a block quote's last paragraph, through any lists and
            // footnote definitions in the quote, without a blank line in the item, so the item
            // stays tight: `- > p\n  >\n  p` (#154) and `- > - p\n  >\n  p` (#421). After a list
            // or footnote definition whose last blocks lead to such a quote, `blockquote` writes
            // that line as the quote's last (`quote_end_within`, #474). In a loose list, a blank
            // line is written after any list that a block which cannot interrupt a paragraph
            // follows.
            let continues = || self.continues_lazily(document, right);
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
        parent: NodeIndex,
        left: NodeIndex,
        right: NodeIndex,
        spread: bool,
    ) -> Option<NodeIndex> {
        let fits = match document.linked(left).kind {
            EventKind::Start(Tag::List { .. }) => in_tight_list(document, parent),
            EventKind::Start(Tag::FootnoteDefinition { .. }) => true,
            _ => false,
        };
        if !fits || spread || !in_list(document, parent) || self.takes_blank_line(document, left) {
            return None;
        }
        self.continues_lazily(document, right)
            .then(|| quote_ending(document, left))
            .flatten()
    }

    /// Whether heading `heading` is written as a setext heading (`format_heading_as_setext`). After a
    /// block that it would otherwise continue, it then needs a blank line (`needs_blank_line`), so
    /// that `Document::normalize` makes a tight list whose item holds the two loose (#168), where
    /// a hard break or inline HTML with a line ending needs one. One that holds a line ending in
    /// text alone is written setext where it fits, and ATX with the line ending as `&#xA;` where
    /// setext would need that blank line in an item of a tight list, as the tree says, so the
    /// list stays tight, decided by the maintainer on 2026-12-31: `- a\n  # h&#xA;i\n- q`
    /// (#609). That blank line is judged here of the heading as setext would write it, as text
    /// that its first line continues; the list, which asks for its blank lines with this answer,
    /// then judges the heading as written, ATX, and finds none needed, so it stays tight.
    pub(super) fn setext_heading<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        heading: NodeIndex,
    ) -> bool {
        self.setext_as(
            document,
            heading,
            format_heading_as_setext(document, heading, self),
        )
    }

    /// [`State::setext_heading`], for heading `heading` judged `form`. One whose reference's
    /// label keeps a line ending at an edge ([`Setext::Label`]) is setext where it fits, as one
    /// that holds a line ending in text is, and is otherwise written ATX, where that reference has
    /// no spelling (`State::heading`).
    pub(super) fn setext_as<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        heading: NodeIndex,
        form: Setext,
    ) -> bool {
        match form {
            Setext::No => false,
            Setext::Needed => true,
            Setext::Fits | Setext::Label(_) => {
                // Only in an item of a tight list is the block before it asked about, so a
                // heading without a parent, as a detached one that an edit checks in its place,
                // has none to find.
                !document.linked(heading).parent.is_some_and(|item| {
                    matches!(
                        document.linked(item).kind,
                        EventKind::Start(Tag::Item { .. })
                    ) && in_tight_list(document, item)
                        && {
                            // The block before it, past at most one separator, as
                            // `Document::normalize` leaves at most one between two blocks
                            // (`definition_before`).
                            let previous =
                                document.previous_sibling(heading).and_then(|previous| {
                                    if matches!(
                                        document.linked(previous).kind,
                                        EventKind::Separator { .. }
                                    ) {
                                        document.previous_sibling(previous)
                                    } else {
                                        Some(previous)
                                    }
                                });
                            previous.is_some_and(|left| {
                                self.needs_blank_line_before(document, left, heading, || true)
                            })
                        }
                })
            }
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
            edge_lines: 0,
            encoded_lines: Vec::new(),
            attention_plan: Vec::new(),
            local: Local::arena(),
            runs: Vec::new(),
            phrasing_start: 0,
            runs_planned: None,
            bullet_current: None,
            bullet_last_used: None,
            child_lists: Vec::new(),
            planning: attention::Scratch::default(),
            options,
            parse: ParseOptions::default(),
            stack: Vec::new(),
            open: [0; 3],
            serialization_root: None,
            in_place: false,
            first_line_block: false,
            bindings: None,
            tree: None,
            key: Scratch::default(),
            line_start: 0,
            line_block: None,
            label_end: None,
            definition_colon: None,
            label_code: None,
            record_quotes: false,
            text_quotes: Vec::new(),
            link_title: None,
            first_link: None,
            in_first_link: false,
            atx_heading: false,
            rule_after_text: false,
            quote_ends: Vec::new(),
            joined_definition: None,
            task_item: None,
            depth: 0,
            unwritable: None,
            misfit: false,
            other_line_spaces: false,
            position: Position::default(),
            frames: Vec::new(),
            last_item: None,
            quote_lines: Vec::new(),
            quote_starts: Vec::new(),
            plans: super::plan::Plans::default(),
            shapes: core::cell::RefCell::new(Vec::new()),
            silent: core::cell::RefCell::new(Vec::new()),
            text_runs: core::cell::RefCell::default(),
            unwrapped: core::cell::RefCell::default(),
            may_write_nothing: false,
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
        id: NodeIndex,
    ) -> Option<(NodeIndex, bool)> {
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
            let whole = in_place || document.linked(root).parent.is_none();
            WrittenBindings {
                tree: given
                    .take()
                    .unwrap_or_else(|| Lookup::new(cx, NodeIndex::ROOT)),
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
            return !(self.parse.footnote && crate::node_syntax::call_label(label));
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
        id: NodeIndex,
    ) -> (&str, Option<&str>) {
        let source = document.source();
        let EventKind::Definition {
            destination, title, ..
        } = &document.linked(id).kind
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
        id: NodeIndex,
        target: &'d Target<'static>,
    ) -> Result<(&'d str, Option<&'d str>), Option<NodeIndex>> {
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
        id: NodeIndex,
        previous: NodeIndex,
    ) -> Option<char> {
        match &document.linked(id).kind {
            EventKind::Text(value) => {
                let value = value.resolve(document.source()).unwrap();
                if self.options.line_wrapping == LineWrapping::Preserve {
                    super::escape::literal_prefix(value)
                } else {
                    super::escape::literal_prefix(&self.unwrapped_value(document, id, value))
                }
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
                        ends_at_boundary(document, previous, self),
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
        id: NodeIndex,
    ) -> Option<([char; 2], bool)> {
        let (EventKind::Start(Tag::Link(target)) | EventKind::Start(Tag::Image(target))) =
            &document.linked(id).kind
        else {
            return None;
        };
        let image = matches!(document.linked(id).kind, EventKind::Start(Tag::Image(_)));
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

    /// The value that text `id`, of `value`, is written with: as it is, but under
    /// `LineWrapping::Unwrap`, as that writes it (`handle::unwrapped_values`). What is written
    /// around text is judged by this value, as without unwrapping, so that a line ending that
    /// unwrapping keeps is written as it would be without.
    #[inline]
    pub(super) fn text_value<'d, S: AsRef<str>>(
        &self,
        document: &Document<S>,
        id: NodeIndex,
        value: &'d str,
    ) -> Cow<'d, str> {
        if self.options.line_wrapping == LineWrapping::Preserve {
            Cow::Borrowed(value)
        } else {
            self.unwrapped_value(document, id, value)
        }
    }

    /// The value that `LineWrapping::Unwrap` writes text `id`, of `value`, with (`text_value`).
    #[inline(never)]
    fn unwrapped_value<'d, S: AsRef<str>>(
        &self,
        document: &Document<S>,
        id: NodeIndex,
        value: &'d str,
    ) -> Cow<'d, str> {
        self.unwrapped_of(document, id, value, |written| {
            written.map_or(Cow::Borrowed(value), |written| {
                Cow::Owned(String::from(written))
            })
        })
    }

    /// Whether text `id`, of `value`, is written other than as it is (`text_value`), as only
    /// `LineWrapping::Unwrap` writes text, without the copy that `unwrapped_value` makes.
    #[inline(never)]
    pub(super) fn unwrapping_changes<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        id: NodeIndex,
        value: &str,
    ) -> bool {
        self.options.line_wrapping != LineWrapping::Preserve
            && self.unwrapped_of(document, id, value, |written| written.is_some())
    }

    /// `answer` of the value that `LineWrapping::Unwrap` writes text `id`, of `value`, with, where
    /// it is not `value` (`handle::unwrapped_values`), found once for each block. Text without a
    /// line ending that starts and ends with neither a space nor a tab is in no run that holds one.
    fn unwrapped_of<S: AsRef<str>, R>(
        &self,
        document: &Document<S>,
        id: NodeIndex,
        value: &str,
        answer: impl FnOnce(Option<&str>) -> R,
    ) -> R {
        let blank = |byte: &u8| matches!(byte, b' ' | b'\t');
        let bytes = value.as_bytes();
        if !bytes.contains(&b'\n')
            && !bytes.first().is_some_and(blank)
            && !bytes.last().is_some_and(blank)
        {
            return answer(None);
        }
        // The phrasing block that holds the text, or the node written on its own that does.
        let mut block = id;
        while let Some(parent) = document
            .linked(block)
            .parent
            .filter(|_| self.serialization_root != Some(block))
        {
            block = parent;
            if !is_phrasing(&document.linked(block).kind) {
                break;
            }
        }
        // A state writes one document.
        let mut unwrapped = self.unwrapped.borrow_mut();
        if unwrapped.block != Some(block) {
            *unwrapped = Unwrapped {
                block: Some(block),
                values: super::handle::unwrapped_values(document, block),
            };
        }
        let written = unwrapped
            .values
            .binary_search_by_key(&id, |&(id, _)| id)
            .ok()
            .map(|at| unwrapped.values[at].1.as_str());
        answer(written)
    }

    /// Whether phrasing node `id` is text written starting with a line ending (`text_value`).
    fn starts_with_line<S: AsRef<str>>(&self, document: &Document<S>, id: NodeIndex) -> bool {
        match &document.linked(id).kind {
            EventKind::Text(value) if self.options.line_wrapping == LineWrapping::Preserve => {
                value.starts_with_line_ending(document.source())
            }
            EventKind::Text(value) => self
                .text_value(document, id, value.resolve(document.source()).unwrap())
                .starts_with('\n'),
            _ => false,
        }
    }

    /// Mark the line endings at the edges of text `id` that are written `&#xA;` (`edge_line_bits`)
    /// to be written so (`write_safe`). The plan's own edits to the edges of text
    /// (`attention::ENCODE_FIRST`, `ENCODE_LAST`) do not serve here: it chooses them for the
    /// characters it finds written, which must be the reference already, and only where a run of
    /// markers needs one. Each write of the text marks it, the trial writes that plan the runs (`pieces`)
    /// and those that judge what is next to text (`after_child`) among them, so they write it as
    /// the writer then does, and its neighbours are judged next to what is written.
    #[cold]
    fn line_edges<S: AsRef<str>>(&mut self, document: &Document<S>, id: NodeIndex) {
        self.edge_lines |= self.edge_line_bits(document, id);
    }

    /// The offsets in `value`, text `id` as it is written (`text_value`), of the line endings at its
    /// edges that are written `&#xA;` (`edge_line_bits`), in order, as a heading judges them
    /// (`format_heading_as_setext`).
    pub(super) fn edge_line_endings<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        id: NodeIndex,
        value: &str,
    ) -> [Option<usize>; 2] {
        if !edge_lines(value.as_bytes()) {
            return [None; 2];
        }
        edge_line_positions(self.edge_line_bits(document, id), value, 0)
    }

    /// Of text `id`, whether its first line ending, or its last where `last`, is written `&#xA;`
    /// (`edge_line_bits`), where line endings in text are written as they are, as a link next to
    /// the text judges (`format_link_as_auto_link`).
    pub(super) fn edge_line_encoded<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        id: NodeIndex,
        last: bool,
    ) -> bool {
        self.edge_line_bits(document, id) & if last { LAST_LINE } else { FIRST_LINE } != 0
    }

    /// The line endings at the edges of text `id` that are written `&#xA;`, its first after the
    /// spaces and tabs it starts with (`FIRST_LINE`) and its last before those it ends with
    /// (`LAST_LINE`), as its run of text siblings judges them (`find_text_run`), found once for
    /// each run and kept by text (`text_runs`). The run reads each text as it is written
    /// (`text_value`), which is fixed for the write, so the first answer holds for the whole write.
    /// Every cause needs text, attention or inline HTML written next to the text, or attention
    /// around it, so text with none of them, as a line ending between two links, is answered
    /// without finding its run.
    fn edge_line_bits<S: AsRef<str>>(&self, document: &Document<S>, id: NodeIndex) -> u8 {
        let node = document.linked(id);
        let near = |next: Option<NodeIndex>, back: bool| {
            self.nearest_written(document, next, back)
                .is_some_and(|next| match &document.linked(next).kind {
                    EventKind::Text(_) | EventKind::Html { block: false, .. } => true,
                    _ => is_attention(document, next),
                })
        };
        if !near(document.previous_sibling(id), true)
            && !near(node.next_sibling, false)
            && !node
                .parent
                .is_some_and(|parent| is_attention(document, parent))
        {
            return 0;
        }
        let at = self.local.index(id);
        if self.text_runs.borrow().get(at).copied().unwrap_or(0) & EDGES_KNOWN == 0 {
            self.find_text_run(document, id);
        }
        self.text_runs.borrow()[at] & (FIRST_LINE | LAST_LINE)
    }

    /// Find the run of text siblings that text `id` is in, the texts with nothing written between
    /// them, as a tree as parsed splits one text at each character reference where its normalized
    /// tree holds one, and keep the line endings at the edges of each of its texts that are
    /// written `&#xA;` (`edge_line_bits`), judged by where they are in the run, as in one text.
    ///
    /// A run of attention before a line ending cannot open, nor one after it close, as the line
    /// ending is whitespace, but either can next to the reference, which reads back as a line
    /// ending in text. So a line ending that is the run's first character other than a space or
    /// tab is written `&#xA;` where it starts the run after a tag that would start an HTML block
    /// alone on its line (`tag_alone_before`) or at the start of the children of attention, or
    /// follows spaces and tabs, at least one, after attention; and the same of its last, before
    /// the run's end at the end of those children, or before spaces and tabs before attention.
    /// The spaces and tabs are then written as they are, as whitespace next to the run: starting
    /// or ending a line, they would be written as references, whose `;` or `&` the run would have
    /// next to it as punctuation, which can leave its attention no spelling.
    ///
    /// Escapes write text by text, and write a line ending after another as `&#xA;`, as of two in a
    /// row only the first can be written as it is, the second leaving a blank line, so of a
    /// text's line ending before one that starts the next text, escapes write the first as it is
    /// and the second as a reference. Where the run goes on from the second in line endings and then spaces and tabs,
    /// at least one, to the end of attention's children, a space or tab after the last would be
    /// written next to its closing run, which it could not flank, unless it starts a line, where
    /// it is written as a reference: so there the first is written `&#xA;` too, except where it is
    /// the run's first character other than a space or tab, after spaces and tabs, at least one,
    /// that start the children, as these are then written next to the opening run unless they
    /// end a line.
    ///
    /// Three walks go over the run: back to its first text, from there to its last, and back.
    #[cold]
    #[inline(never)]
    fn find_text_run<S: AsRef<str>>(&self, document: &Document<S>, id: NodeIndex) {
        let value = |at: NodeIndex| match &document.linked(at).kind {
            EventKind::Text(value) => {
                self.text_value(document, at, value.resolve(document.source()).unwrap())
            }
            _ => unreachable!("a run holds text alone"),
        };
        let blank = |byte: &u8| matches!(byte, b' ' | b'\t');
        // The nearest sibling that writes something, and whether it is text of the run.
        let sibling = |at: NodeIndex, back: bool| {
            let next = if back {
                document.previous_sibling(at)
            } else {
                document.linked(at).next_sibling
            };
            let next = self.nearest_written(document, next, back);
            (
                next,
                next.is_some_and(|next| matches!(document.linked(next).kind, EventKind::Text(_))),
            )
        };
        let mut first = id;
        let before = loop {
            match sibling(first, true) {
                (Some(previous), true) => first = previous,
                (before, _) => break before,
            }
        };
        // The run's length, and where its first character other than a space or tab is, and
        // where its last ends.
        let (mut length, mut lead, mut trail) = (0, None, 0);
        let mut last = first;
        let after = loop {
            let text = value(last);
            let bytes = text.as_bytes();
            if let Some(at) = bytes.iter().position(|byte| !blank(byte)) {
                lead.get_or_insert(length + at);
            }
            if let Some(at) = bytes.iter().rposition(|byte| !blank(byte)) {
                trail = length + at + 1;
            }
            length += bytes.len();
            match sibling(last, false) {
                (Some(next), true) => last = next,
                (after, _) => break after,
            }
        };
        let lead = lead.unwrap_or(length);
        let in_attention = document
            .linked(id)
            .parent
            .is_some_and(|parent| is_attention(document, parent));
        let attention =
            |node: Option<NodeIndex>| node.is_some_and(|node| is_attention(document, node));
        let (attention_before, attention_after) = (attention(before), attention(after));
        let (starts, ends) = (
            before.is_none() && in_attention,
            after.is_none() && in_attention,
        );
        // What a line ending that starts the run is written `&#xA;` after.
        let opens = starts
            || self.serialization_root != Some(first)
                && before.is_some_and(|before| {
                    self.tag_alone_before(document, before)
                        && self.is_written_first(document, before)
                });
        // Back from the last text: whether the run from the text after on is line endings and
        // then spaces and tabs, at least one, that end attention's children, whether it is spaces
        // and tabs alone, and whether it starts with a line ending.
        let (mut ending, mut blanks, mut line) = (false, true, false);
        let (mut end, mut at) = (length, last);
        loop {
            let text = value(at);
            let bytes = text.as_bytes();
            let start = end - bytes.len();
            let mut bits = EDGES_KNOWN;
            if let Some(offset) = bytes.iter().position(|byte| !blank(byte)) {
                let position = start + offset;
                if bytes[offset] == b'\n'
                    && position == lead
                    && if position == 0 {
                        opens
                    } else {
                        attention_before
                    }
                {
                    bits |= FIRST_LINE;
                }
            }
            if let Some(offset) = bytes.iter().rposition(|byte| !blank(byte)) {
                let position = start + offset;
                if bytes[offset] == b'\n'
                    && position + 1 == trail
                    && if trail == length {
                        ends
                    } else {
                        attention_after
                    }
                    || offset + 1 == bytes.len()
                        && bytes[offset] == b'\n'
                        && line
                        && ending
                        && !(position == lead && lead > 0 && starts)
                {
                    bits |= LAST_LINE;
                }
            }
            // One line ending between spaces and tabs is the text's first and its last.
            if bits != EDGES_KNOWN && text.trim_matches([' ', '\t']) == "\n" {
                bits |= FIRST_LINE | LAST_LINE;
            }
            *slot(&mut self.text_runs.borrow_mut(), self.local.index(at)) = bits;
            let rest = text.trim_start_matches('\n');
            ending = ends && spaces_and_tabs(rest) && if rest.is_empty() { ending } else { blanks };
            blanks &= spaces_and_tabs(&text);
            line = bytes.first() == Some(&b'\n');
            if at == first {
                break;
            }
            end = start;
            at = sibling(at, true).0.expect("the run holds it");
        }
    }

    /// Apply the escapes of the line endings that `mark_edge_lines` marked, and clear its marks. A
    /// line ending after a tag alone (`State::tag_alone_before`), or at an edge of the children of
    /// attention or before sibling text that starts with one (`State::line_edges`), is written
    /// `&#xA;`, which the runs next to it and the email addresses judge as the punctuation it ends
    /// with.
    #[cold]
    #[inline(never)]
    fn apply_edge_lines(&mut self, input: &str, start: usize) {
        let edges = core::mem::take(&mut self.edge_lines);
        for line in edge_line_positions(edges, input, start)
            .iter()
            .flatten()
            .copied()
        {
            let at = self.applied.partition_point(|&position| position < line);
            if self.applied.get(at) != Some(&line) {
                self.applied.insert(at, line);
            }
        }
    }

    pub fn write_safe(&mut self, input: &str, info: &Info, encode: Option<char>) {
        let before = info.before(&self.output);
        let start = before[0].len() + before[1].len();
        let end = start + input.len();
        self.escapes.clear();
        let scopes = super::escape::scopes(&self.stack);
        self.encoded_lines.clear();
        // Few texts start or end with a line ending written so, which are marked apart.
        let edges = self.edge_lines != 0;
        if edges {
            mark_edge_lines(&mut self.encoded_lines, self.edge_lines, input, start);
        }
        let bytes = super::escape::collect(
            before,
            input,
            info.after,
            scopes,
            &mut self.escapes,
            &mut self.encoded_lines,
        );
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
        if edges {
            self.apply_edge_lines(input, start);
        }
        // Whether a run of `*` or `_` can open or close, and whether a `~` pairs, depend on their
        // neighbours as written, so decide them afterwards.
        let after_written = info.after.chars().next();
        if bytes.contains(b'*') || bytes.contains(b'_') {
            inert_runs(
                &self.escapes,
                &mut self.applied,
                start,
                input,
                [before_last, after_written],
            );
        }
        if bytes.contains(b'~') && super::escape::strikethrough(scopes) {
            super::escape::tildes(
                input,
                start,
                [before_last, after_written],
                (
                    self.parse.strikethrough == crate::Strikethrough::SingleOrDouble,
                    before_last == Some('~') && tildes_split_before(info.before(&self.output)),
                ),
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
        // for what it is written before, which is this (#347).
        if self.applied.first() == Some(&start) && safe::escapes_next(&self.output) {
            self.output.push('\\');
        }
        let written = self.output.len();
        self.email_escapes.clear();
        let mut cursor = start;
        // Only a backslash in the input can be doubled (`write_backslashes`).
        let backslashes = bytes.contains(b'\\');
        let write = |value: &str, after: &str, output: &mut String| {
            if backslashes {
                safe::write_backslashes(value, after, output);
            } else {
                output.push_str(value);
            }
        };
        for &position in &self.applied {
            write(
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
        write(&input[cursor - start..], info.after, &mut self.output);
        // A literal autolink is marked at a `:`, `.` or `@` (`literal_markers`), none of which an
        // escape writes, so text without them has none.
        let literals = bytes.contains(b':') || bytes.contains(b'.') || bytes.contains(b'@');
        if self.defer_literals {
            self.defer_literals = literals;
        } else if literals && super::escape::autolink_literals(scopes) {
            self.escape_literals(written, info);
        }
    }

    /// Escape literal autolinks in phrasing even when the extension is off, so the
    /// text stays text under other presets too.
    pub(super) fn literals(&self) -> bool {
        super::escape::autolink_literals(super::escape::scopes(&self.stack))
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

/// The first of `offsets`, in output order, at or after `at`, found from the end, as the edits
/// that move them are near the end of the output: in time linear in those after it.
fn from_the_end(offsets: &[usize], at: usize) -> usize {
    offsets.len()
        - offsets
            .iter()
            .rev()
            .take_while(|&&offset| offset >= at)
            .count()
}

/// The title written between other quotes as `content`, written between `quote`s: each `quote`
/// in it that no backslash escapes takes one, and the rest reads back as it is, as a title's
/// escapes differ by its quotes only in those quotes (`escape.rs`). It is rewritten as written,
/// not written again from its value, which would lose what the block's guards wrote there, as a
/// backtick or `>` written as a character reference while a label leaves code or HTML open
/// (`OpenLabel`), as the block's labels are closed by then.
fn requoted(content: &str, quote: u8) -> String {
    let quote = char::from(quote);
    let mut title = String::with_capacity(content.len() + 2);
    title.push(quote);
    let mut backslashes = 0;
    for character in content.chars() {
        if character == quote && backslashes % 2 == 0 {
            title.push('\\');
        }
        backslashes = if character == '\\' {
            backslashes + 1
        } else {
            0
        };
        title.push(character);
    }
    title.push(quote);
    title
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
) -> Option<NodeIndex> {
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
    let mut scans: Vec<(Scan, usize, NodeIndex)> = Vec::new();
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
        EventKind::Start(Tag::Emphasis | Tag::Strong | Tag::Delete) => node.first_child.is_none(),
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

/// Whether `value` is spaces and tabs alone, or nothing.
fn spaces_and_tabs(value: &str) -> bool {
    value.bytes().all(|byte| matches!(byte, b' ' | b'\t'))
}

/// Whether `value` is spaces, tabs and line endings alone, or nothing.
fn spaces_tabs_and_line_endings(value: &str) -> bool {
    value
        .bytes()
        .all(|byte| matches!(byte, b' ' | b'\t' | b'\n'))
}

/// Whether `id` is emphasis, strong or strikethrough.
fn is_attention<S: AsRef<str>>(document: &Document<S>, id: NodeIndex) -> bool {
    matches!(
        document.linked(id).kind,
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
            | EventKind::FootnoteReference { .. }
            | EventKind::Code { .. }
            | EventKind::Text(_)
            | EventKind::Html { block: false, .. }
    )
}

impl State<'_> {
    /// Whether `first`, the first child written of what is written on the lines of a paragraph,
    /// heading or inline document, but a task item's paragraph, whose checkbox is written before
    /// it, is a complete tag that would start an HTML block of kind 7 alone on its line. A line
    /// ending in text after it is written `&#xA;`, which keeps it inline, as the parser reads it
    /// there from `&#xA;` (#609), and its block keeps its first line (`starts_with_block_html`).
    pub(super) fn tag_alone_before<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        first: NodeIndex,
    ) -> bool {
        let node = document.linked(first);
        let EventKind::Html { value, .. } = &node.kind else {
            return false;
        };
        node.parent.is_some_and(|parent| {
            matches!(
                document.linked(parent).kind,
                EventKind::Start(Tag::Paragraph { .. } | Tag::Heading(_) | Tag::Document { .. })
            ) && !self.is_task_paragraph(document, parent)
        }) && crate::block_parser::complete_tag_starts_html_block(
            value.resolve(document.source()).unwrap().as_bytes(),
            document.parse_options(),
        )
    }

    /// Whether `id`, if it is a list, can interrupt a paragraph: its first item has something on
    /// its marker's line, if only a checkbox (`item_starts_blank`), and, if ordered, it starts at
    /// 1. A node that is not a list counts as one that can.
    fn list_interrupts_paragraph<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        id: NodeIndex,
    ) -> bool {
        let EventKind::Start(Tag::List { start, .. }) = document.linked(id).kind else {
            return true;
        };
        start.is_none_or(|start| start == 1)
            && flow_children(document, id)
                .next()
                .is_none_or(|item| !self.item_starts_blank(document, item))
    }

    /// Whether item `item` must start with a blank line: whether its first line cannot hold its
    /// first block where that block starts. On the first line, the spaces after the marker are its
    /// padding, so the first block starts at the item's content; after a blank line, it can start
    /// up to three columns further in, and keeps its indentation. Its content then starts one
    /// column after the marker. An item must, then, where it is empty, or its first block writes
    /// nothing (`block_writes_nothing`), or where that block needs columns after the content to
    /// start in:
    ///
    /// - an HTML block with indentation, which the padding would take;
    /// - a list before an HTML block with indentation, the only block written with its own, that
    ///   the list's last item would take, as a line indented as far as an item's content continues
    ///   it. An item's content is as far after its marker as its padding, which the writer widens
    ///   to as much as four columns, further than the HTML block is indented, but for an item that
    ///   must start with a blank line itself, by this rule, whose content is one column after its
    ///   marker. On the item's first line, the list's first marker is at the item's content, and
    ///   each marker after it can be moved further in only short of the content of the item before,
    ///   so that content is at most two columns in after one such bullet item, `- -\n    <b>`, and
    ///   three after two, `- -\n   -\n     <b>`, in one list or in two in a row; after three, it is
    ///   past any HTML block. After a blank line, the first marker takes spaces before it too, which
    ///   puts the content past the HTML block. An empty item ends at a blank line, so one takes
    ///   nothing, and holds back no marker, where a list or item that asks for a blank line has one
    ///   after it.
    ///
    /// The HTML block's indentation counts a tab as one column, the fewest it takes, as where its
    /// stop falls depends on the columns the containers are written at. At most two items are
    /// followed down at each level, where such an HTML block comes after them, and no further than
    /// content can be nested and written (`NESTING_DEPTH_LIMIT`).
    pub(super) fn item_starts_blank<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        item: NodeIndex,
    ) -> bool {
        self.starts_blank_within(document, item, NESTING_DEPTH_LIMIT)
    }

    /// Whether item `item` must start with a blank line (`item_starts_blank`), following items down
    /// at most `levels` more.
    fn starts_blank_within<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        item: NodeIndex,
        levels: usize,
    ) -> bool {
        let mut blocks = flow_children(document, item);
        let Some(first) = blocks
            .next()
            .filter(|&first| !self.block_writes_nothing(document, first))
        else {
            return true;
        };
        // The columns an HTML block's value starts with, the only block written with its own
        // indentation.
        let indentation = |block: NodeIndex| match &document.linked(block).kind {
            EventKind::Html { value, block: true } => {
                let value = value.resolve(document.source()).unwrap().as_bytes();
                value
                    .iter()
                    .take_while(|&&byte| matches!(byte, b' ' | b'\t'))
                    .count()
            }
            _ => 0,
        };
        match &document.linked(first).kind {
            EventKind::Html { block: true, .. } => indentation(first) > 0,
            EventKind::Start(Tag::List { .. }) if levels > 0 => {
                // Whether empty item `last` ends at a blank line after it, between blocks of
                // `parent`.
                let ended = |last: Option<NodeIndex>, parent| {
                    self.records_spread(document, parent)
                        && last.is_some_and(|last| self.empty_item(document, last))
                };
                let mut items = [None; 2];
                let mut last = None;
                // The furthest in that the content of the last item can start.
                let mut content = 1;
                for block in core::iter::once(first).chain(blocks) {
                    let EventKind::Start(Tag::List { .. }) = document.linked(block).kind else {
                        return indentation(block) >= content
                            && !ended(last, item)
                            && items.iter().flatten().all(|&inner| {
                                self.starts_blank_within(document, inner, levels - 1)
                            });
                    };
                    for (index, inner) in flow_children(document, block).enumerate() {
                        content +=
                            super::plan::marker_width(super::plan::item_number(document, inner));
                        // No HTML block is indented further, and only a bullet item comes second.
                        if content > 3 || ended(last, if index == 0 { item } else { block }) {
                            return false;
                        }
                        items[usize::from(last.is_some())] = Some(inner);
                        last = Some(inner);
                    }
                }
                false
            }
            _ => false,
        }
    }
}

/// Whether text of `bytes` has a line ending at an edge, past spaces and tabs alone, if any, which
/// `State::line_edges` judges. Each edge is looked past only where it is one of those, which in
/// most text neither is.
#[inline]
fn edge_lines(bytes: &[u8]) -> bool {
    fn line<'a>(mut bytes: impl Iterator<Item = &'a u8>) -> bool {
        bytes.find(|&&byte| !matches!(byte, b' ' | b'\t')) == Some(&b'\n')
    }
    let edge = |byte: Option<&u8>| matches!(byte, Some(b'\n' | b' ' | b'\t'));
    edge(bytes.first()) && line(bytes.iter()) || edge(bytes.last()) && line(bytes.iter().rev())
}

/// The line endings of `input`, at `start`, that are written `&#xA;` at its edges, of `edges`
/// (`State::edge_lines`), in order: for `FIRST_LINE`, its first, after spaces and tabs alone, if
/// any, and for `LAST_LINE`, its last, before spaces and tabs alone, if any.
/// Whether `before`, two parts read as one, ends with tildes, one of them escaped, that the run
/// starting the text after it continues, as sibling texts that a tree as parsed splits a run into
/// (`escape::tildes`). An odd number of backslashes before a tilde escapes it; more than one ends
/// the run, as the others are text.
#[inline(never)]
fn tildes_split_before(before: [&str; 2]) -> bool {
    let mut rest = before[1]
        .chars()
        .rev()
        .chain(before[0].chars().rev())
        .peekable();
    let (mut escaped, mut run) = (false, true);
    while run && rest.next_if_eq(&'~').is_some() {
        let mut backslashes = 0;
        while rest.next_if_eq(&'\\').is_some() {
            backslashes += 1;
        }
        escaped |= backslashes % 2 == 1;
        run = backslashes < 2;
    }
    escaped
}

fn edge_line_positions(edges: u8, input: &str, start: usize) -> [Option<usize>; 2] {
    let (first, last) = (edges & FIRST_LINE != 0, edges & LAST_LINE != 0);
    let first = Some(input.trim_start_matches([' ', '\t']))
        .filter(|rest| first && rest.starts_with('\n'))
        .map(|rest| start + input.len() - rest.len());
    let last = Some(input.trim_end_matches([' ', '\t']))
        .filter(|rest| last && rest.ends_with('\n'))
        .map(|rest| start + rest.len() - 1)
        .filter(|&line| first != Some(line));
    [first, last]
}

/// Add to `lines`, the line endings that the escapes judge as written `&#xA;`, in order, those
/// of `input`, at `start`, that are written so at its edges (`edge_line_positions`).
#[cold]
#[inline(never)]
fn mark_edge_lines(lines: &mut Vec<usize>, edges: u8, input: &str, start: usize) {
    lines.extend(edge_line_positions(edges, input, start).iter().flatten());
}

/// Whether `parent`, whose flow children are being joined, is a list or item, whose joins are a
/// single line ending when it records no blank line between its blocks.
pub(super) fn in_list<S: AsRef<str>>(document: &Document<S>, parent: NodeIndex) -> bool {
    matches!(
        document.linked(parent).kind,
        EventKind::Start(Tag::Item { .. } | Tag::List { .. })
    )
}

/// Whether phrasing `children`, of a paragraph or heading, would start an HTML block if written at
/// the start of a line: the first is inline HTML of kinds 1–6, or a complete tag with nothing
/// after it, which starts one of kind 7. A line ending in text after it is written `&#xA;`, which
/// keeps the tag inline (`State::tag_alone_before`, #609).
fn starts_with_block_html<S: AsRef<str>>(
    document: &Document<S>,
    mut children: impl Iterator<Item = NodeIndex>,
) -> bool {
    let source = document.source();
    let Some(EventKind::Html { value, .. }) =
        children.next().map(|first| &document.linked(first).kind)
    else {
        return false;
    };
    let value = value.resolve(source).unwrap().as_bytes();
    let options = document.parse_options();
    crate::block_parser::html_interrupts_paragraph(value)
        || crate::block_parser::complete_tag_starts_html_block(value, options)
            && children.next().is_none()
}

/// Whether flow child `id` is a link reference definition.
fn is_definition<S: AsRef<str>>(document: &Document<S>, id: NodeIndex) -> bool {
    matches!(document.linked(id).kind, EventKind::Definition { .. })
}

/// The join after a block quote whose last paragraph the next block would lazily continue, in an
/// item that asks for no blank lines: a line of `>` alone, which ends the paragraph inside
/// the quote rather than with a blank line in the item.
const QUOTE_END: &str = "\n>\n";

/// Whether a join between flow children writes a blank line, which an item records as spread.
/// `QUOTE_END` does not: its line of `>` is inside the block quote.
pub(super) fn writes_blank_line(separator: &str) -> bool {
    separator.starts_with("\n\n")
}

/// Whether `item`, an item or list whose blocks are being joined, is in a tight list. Only an item
/// holds a list as one of its blocks.
fn in_tight_list<S: AsRef<str>>(document: &Document<S>, item: NodeIndex) -> bool {
    document.linked(item).parent.is_some_and(|list| {
        matches!(
            document.linked(list).kind,
            EventKind::Start(Tag::List { tight: true, .. })
        )
    })
}

/// Whether the last block of container `id`, through the last blocks of any containers in it, is a
/// paragraph or a link reference definition, which a following line could lazily continue. Only
/// last children are visited, which never come before another block, so each node is visited for
/// at most one container.
fn ends_in_paragraph<S: AsRef<str>>(document: &Document<S>, mut id: NodeIndex) -> bool {
    while let Some(last) = document.last_flow_child(id) {
        match document.linked(last).kind {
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
fn quote_ending<S: AsRef<str>>(document: &Document<S>, mut id: NodeIndex) -> Option<NodeIndex> {
    loop {
        let last = document.last_flow_child(id)?;
        match document.linked(last).kind {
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

/// The spacing that lists read back with from the canonical write.
pub(crate) struct Spacing<'a>(State<'a>);

impl<'a> Spacing<'a> {
    /// A judge under `options`, the writer's, and `document`'s parse options, of the tree under
    /// `root`, which a walk that reached `reached` nodes found. It keeps what it learns of each node
    /// by the node's place in the arena where the arena is at most twice that, as in a parsed
    /// document, and otherwise by the tree's own nodes (`Local::subtree`), one walk more, so that it
    /// takes room and time in the tree, not in what edits left in the arena.
    pub(crate) fn new<S: AsRef<str>>(
        options: &'a Options,
        document: &Document<S>,
        root: NodeIndex,
        reached: usize,
    ) -> Self {
        let mut state = State::new(options);
        state.parse = document.parse_options().clone();
        if document.arena().len() > 2 * reached {
            state.local = Local::subtree(document, root, |_| {});
        }
        Spacing(state)
    }

    /// Whether `list` reads back loose: whether a blank line is written between two of its items,
    /// or in one, or an HTML block that ends an item before the last took one in
    /// (`ends_in_blank_line`). Each item that reads back with another spread than it records is
    /// pushed onto `unsettled`, with that spread.
    pub(crate) fn read_back<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        list: NodeIndex,
        unsettled: &mut Vec<(NodeIndex, bool)>,
    ) -> bool {
        let apart = self.0.records_spread(document, list);
        let mut loose = false;
        let mut items = document.nodes().children(list).peekable();
        while let Some(item) = items.next() {
            let EventKind::Start(Tag::Item { spread, .. }) = document.linked(item).kind else {
                unreachable!("a list holds only items");
            };
            let written = self.0.written_spread(document, item);
            if spread != written {
                unsettled.push((item, written));
            }
            loose = loose
                || written
                || items.peek().is_some()
                    && (self.0.ends_in_blank_line(document, item)
                        || apart && !self.0.takes_blank_line(document, item));
        }
        loose
    }
}

impl State<'_> {
    /// Whether flow children `left` and `right` of an item, in a row, can be kept apart only by a
    /// blank line between them, which makes the item read back spread and so its list loose,
    /// whatever they ask for.
    ///
    /// - Two block quotes in a row would read back as one, and so would two tables, the second's
    ///   head and delimiter row read as rows of the first.
    /// - A paragraph, link reference definition, setext heading or HTML block of kind 7 cannot
    ///   interrupt a paragraph: after one, it would continue it, as text, a title, the heading's
    ///   content or inline HTML (#232). After a table, each line of the first three would be a row,
    ///   but an HTML block can start there, unless the parser ends the table after its last row, as
    ///   it does once the rows lack more cells of its columns than it lets a table add
    ///   (`table_full`). That is the only way the parser gives one after a table, so a table that
    ///   it ends needs no blank line after it, and an item of a tight list that holds one stays
    ///   tight (#342); an edit can give one after any table.
    /// - A link reference definition is read from the front of a paragraph when the paragraph
    ///   closes, so the line after it continues that paragraph unless it interrupts one (#249). A
    ///   paragraph, definition or setext heading after it is read as before, but an HTML block of
    ///   kind 7 would be inline HTML in the paragraph's text. A table after it is read as before,
    ///   as the writer escapes a head row that would be read as a delimiter row under the line
    ///   before.
    /// - Nor can a list that starts with an empty item, or at a number other than 1, interrupt
    ///   either (`list_interrupts_paragraph`): it would be text, or, after `-`, a setext underline.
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
    /// A list or definition that ends in anything else, such as a heading, is ended by the next
    /// line, so the block after it is written on that line: `- a\n  - # h\n  b` (#157).
    fn needs_blank_line<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        left: NodeIndex,
        right: NodeIndex,
    ) -> bool {
        self.needs_blank_line_before(document, left, right, || {
            self.continues_text(document, right)
        })
    }

    /// `needs_blank_line`, where `text` says whether `right` continues text (`continues_text`), as
    /// `setext_heading` asks it of a heading written setext.
    fn needs_blank_line_before<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        left: NodeIndex,
        right: NodeIndex,
        text: impl Fn() -> bool,
    ) -> bool {
        let right_kind = &document.linked(right).kind;
        let lazy = || {
            self.continues_lazily_after(document, right, &text)
                && ends_in_paragraph(document, left)
                && quote_ending(document, left).is_none()
        };
        // Whether a paragraph's next line, `right`'s first, starts a list or HTML block that cannot
        // interrupt it.
        let cannot_interrupt = || {
            !self.list_interrupts_paragraph(document, right)
                || matches!(right_kind, EventKind::Html { value, block: true }
                if !crate::block_parser::html_interrupts_paragraph(
                    value.resolve(document.source()).unwrap()
                        .trim_start_matches([' ', '\t']).as_bytes(),
                ))
        };
        match &document.linked(left).kind {
            EventKind::Start(Tag::Paragraph { .. }) => text() || cannot_interrupt(),
            // A definition is read from the front of a paragraph, which the next line continues
            // unless it interrupts it.
            EventKind::Definition { .. } => cannot_interrupt(),
            // Unless the parser ends the table after its last row, which it then does whatever the
            // line after it starts.
            EventKind::Start(Tag::Table { .. }) => {
                (text() || matches!(right_kind, EventKind::Start(Tag::Table { .. })))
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
}

/// The alignments of the columns of `table`.
pub(super) fn table_alignments<S: AsRef<str>>(
    document: &Document<S>,
    table: NodeIndex,
) -> &[AlignKind] {
    let EventKind::Start(Tag::Table { alignments }) = &document.linked(table).kind else {
        unreachable!("only a table has columns");
    };
    alignments
}

/// Whether the parser ends `table`, written as the writer writes it, after its last row, so that it
/// reads no line after it as a row: its rows after the head lack more cells of its columns than the
/// limit lets a table add (`block_parser::PADDED_CELL_COUNT_LIMIT`). Each row is written with the
/// cells it has, or one, and the first, its head, defines its columns.
pub(crate) fn table_full<S: AsRef<str>>(document: &Document<S>, table: NodeIndex) -> bool {
    let mut rows = flow_children(document, table).flat_map(|group| flow_children(document, group));
    let cells = |row: NodeIndex| flow_children(document, row).count().max(1);
    let columns = rows.next().map_or(0, cells);
    rows.map(|row| columns.saturating_sub(cells(row)))
        .sum::<usize>()
        > crate::block_parser::PADDED_CELL_COUNT_LIMIT
}

/// The content columns an HTML block's first line can start at where it is written: those its
/// shape fits, and, after a block that a line indented as far as its first line would continue,
/// those where that indentation is narrower (`below`): an item takes a line indented as wide as
/// it is (`Position::prev`, #229, #262). Its other lines fit columns of their own
/// (`HtmlBlockShape::rest_fits`).
#[derive(Clone, Copy)]
pub(super) struct HtmlFit<'a> {
    pub(super) shape: HtmlBlockShape,
    value: &'a [u8],
    /// The indentation from which the block before it would continue over its first line.
    below: Option<usize>,
}

impl HtmlFit<'_> {
    /// The width of its first line's indentation at `column`.
    pub(super) fn indentation(self, column: usize) -> usize {
        indentation_width(self.value, column)
    }

    /// Whether its first line fits at content column `column`.
    pub(super) fn fits(self, column: usize) -> bool {
        self.shape.first_fits(column)
            && self
                .below
                .is_none_or(|below| self.indentation(column) < below)
    }
}

impl State<'_> {
    /// What flow child `before`, whose last item, if it is or ends in one, is `width` wide, leaves
    /// for the line after it (`Position::prev`): that width, unless that item is empty and the join
    /// after it is a `blank` line, which ends it.
    pub(super) fn left_width<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        before: NodeIndex,
        width: Option<usize>,
        blank: impl FnOnce() -> bool,
    ) -> Option<usize> {
        let last = match document.linked(before).kind {
            EventKind::Start(Tag::Item { .. }) => before,
            EventKind::Start(Tag::List { .. }) => document.last_flow_child(before)?,
            _ => return None,
        };
        width.filter(|_| !(self.empty_item(document, last) && blank()))
    }

    /// Whether flow child `right` is a paragraph, link reference definition or a heading written as
    /// a setext heading, as `setext_heading` says, none of which can interrupt a paragraph.
    fn continues_text<S: AsRef<str>>(&self, document: &Document<S>, right: NodeIndex) -> bool {
        match document.linked(right).kind {
            EventKind::Start(Tag::Paragraph { .. }) | EventKind::Definition { .. } => true,
            EventKind::Start(Tag::Heading(_)) => self.setext_heading(document, right),
            _ => false,
        }
    }

    /// Whether flow child `right`, written on the line after a paragraph that it would continue
    /// lazily, would continue it: a paragraph, link reference definition or setext heading
    /// (`continues_text`), a table, whose rows cannot interrupt a paragraph, or an HTML block that
    /// cannot interrupt one either, of kind 7, which reads back as inline HTML in the paragraph
    /// (#420).
    fn continues_lazily<S: AsRef<str>>(&self, document: &Document<S>, right: NodeIndex) -> bool {
        self.continues_lazily_after(document, right, || self.continues_text(document, right))
    }

    /// `continues_lazily`, where `text` says whether `right` continues text (`continues_text`).
    fn continues_lazily_after<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        right: NodeIndex,
        text: impl FnOnce() -> bool,
    ) -> bool {
        text()
            || match &document.linked(right).kind {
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
}

/// The parent of `node` and the definition before it, if it has one: the previous sibling, past
/// at most one separator, as `Document::normalize` leaves at most one between two blocks. So an
/// edit's check of a block in its place takes no time in the siblings before it (#605); in a tree
/// that is not normalized, a definition before a longer run of separators counts as none.
fn definition_before<S: AsRef<str>>(
    document: &Document<S>,
    node: NodeIndex,
) -> Option<(NodeIndex, NodeIndex)> {
    let kind = |id: NodeIndex| &document.linked(id).kind;
    // A detached block, which an edit can be given, has no siblings.
    let parent = document.linked(node).parent?;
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
    id: NodeIndex,
) -> impl Iterator<Item = NodeIndex> + Clone + '_ {
    document
        .nodes()
        .children(id)
        .filter(move |child| !matches!(document.linked(*child).kind, EventKind::Separator { .. }))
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

pub(super) fn unwritable_node<S: AsRef<str>>(document: &Document<S>, id: NodeIndex) -> Message {
    let node = document.linked(id);
    Message {
        span: Some(node.span.clone()),
        // `NodeId(n)`, as contract 5.3 names the node (`NodeIndex`'s `Debug`).
        reason: alloc::format!(
            "{id:?} has no spelling that reads back under the document's parse options"
        )
        .into(),
        rule_id: "unwritable-node",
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
        id: NodeIndex,
    ) -> Option<(&'d str, HtmlBlockShape)> {
        let EventKind::Html { value, block: true } = &document.linked(id).kind else {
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
        id: NodeIndex,
    ) -> Option<HtmlBlockShape> {
        self.html_parts(document, id).map(|(_, shape)| shape)
    }

    /// Where HTML block `id`, starting at `position`, can start, or `None` where it is no HTML block.
    pub(super) fn html_fit<'d, S: AsRef<str>>(
        &self,
        document: &'d Document<S>,
        id: NodeIndex,
        position: Position,
    ) -> Option<HtmlFit<'d>> {
        self.html_parts(document, id).map(|(value, shape)| HtmlFit {
            shape,
            value: value.as_bytes(),
            below: position.prev,
        })
    }

    /// The spaces before the `>` of the block quote it is in that HTML block `id` takes so that its
    /// lines start at columns they fit from `position` (`HtmlFit`), on its first line and on each
    /// of its others, as few as can, or `None` where none does. Each line of a block quote can
    /// take up to three, and its lines fit apart from its first (`HtmlBlockShape::rest_fits`), so
    /// its other lines take theirs where a block quote holds them (`Position::quoted`) and
    /// `other_lines` lets them, and its first line only where `Position::shift` says it can: in
    /// `> <div>\n>\n> \t<!-- x -->`, the tab after `> ` spans two columns, and `<!-- x -->`
    /// starts a block of its own rather than continuing the first, so its other lines, the blank
    /// one too, take two spaces each, after which the tab spans four columns, as in the value. A
    /// plan lets them only where none fits without (`State::other_line_spaces`), and the block,
    /// written, takes as few as fit, none where a plan without them was found. After a footnote
    /// definition's label, which would take the indentation, a block with indentation fits no
    /// column, nor after an item's marker, whose padding would take it.
    pub(super) fn html_spaces<S: AsRef<str>>(
        &self,
        document: &Document<S>,
        id: NodeIndex,
        position: Position,
        other_lines: bool,
    ) -> Option<(usize, usize)> {
        self.html_fit(document, id, position).and_then(|fit| {
            let indented = matches!(fit.value.first(), Some(b' ' | b'\t'));
            if indented && position.after != After::Line {
                return None;
            }
            let first = (0..=if position.shift { 3 } else { 0 })
                .find(|&spaces| fit.fits(position.first + spaces))?;
            let rest = (0..=if position.quoted && other_lines { 3 } else { 0 })
                .find(|&spaces| fit.shape.rest_fits(position.rest + spaces))?;
            Some((first, rest))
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
        mut node: NodeIndex,
    ) -> Option<(HtmlBlockShape, bool)> {
        let mut quoted = false;
        while let Some(last) = document.last_flow_child(node) {
            quoted |= matches!(
                document.linked(node).kind,
                EventKind::Start(Tag::BlockQuote)
            );
            node = last;
        }
        self.shape(document, node).map(|shape| (shape, quoted))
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
        mut node: NodeIndex,
    ) -> bool {
        loop {
            let item = match document.linked(node).kind {
                EventKind::Start(Tag::Item { .. }) => true,
                EventKind::Start(Tag::List { .. } | Tag::FootnoteDefinition { .. }) => false,
                _ => return false,
            };
            let Some(last) = document.last_flow_child(node) else {
                return false;
            };
            if let Some((value, shape)) = self.html_parts(document, last) {
                return item
                    && shape.unclosed
                    && value
                        .rsplit_once('\n')
                        .is_some_and(|(_, line)| spaces_and_tabs(line));
            }
            node = last;
        }
    }

    /// Whether `node` is a list, item or footnote definition whose last block, outside any block
    /// quote, is an HTML block that takes a blank line after it: one of kinds 1–5 that no line closes,
    /// as more of that block, which a line indented less than that item ends instead, as the parser
    /// reads it: `- <pre>\nx`, `- - <pre>\n  x` in an item (#191), and `1. <!--x\n2. a` between items
    /// (#273). So the join after it is a single line ending, whatever is asked for.
    fn takes_blank_line<S: AsRef<str>>(&self, document: &Document<S>, node: NodeIndex) -> bool {
        matches!(
            document.linked(node).kind,
            EventKind::Start(Tag::List { .. } | Tag::Item { .. } | Tag::FootnoteDefinition { .. })
        ) && self
            .trailing_html(document, node)
            .is_some_and(|(shape, quoted)| shape.unclosed && !quoted)
    }
}
