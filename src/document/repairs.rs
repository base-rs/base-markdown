// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! What a commit repaired: the kinds of repair, each transparent or structural by its kind
//! alone, and the report that lists them ([`crate::Editor::commit_into`]).
use super::{NodeIndex, Nodes};
use alloc::vec::Vec;
use core::fmt;

/// Whether a kind of repair can change what the document renders ([`RepairKind::class`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RepairClass {
    /// A transparent fix: guaranteed not to change the document's HTML.
    Transparent,
    /// A structural change: it may change what the document renders.
    Structural,
}

/// A kind of repair that a commit makes where its session left the tree unwritable, as
/// [`Editor::normalize`](crate::Editor::normalize) describes each rule. Each kind is transparent
/// or structural by what it does, whatever the document ([`RepairKind::class`]): there is one kind
/// for each rule and construct, and a rule that only sometimes keeps the HTML is structural, or
/// split into kinds by what tells the cases apart where it applies. Every kind today is a rule of
/// the interim `normalize`, which settling replaces construct by construct (`design/spelling.md`),
/// so kinds may be added.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[non_exhaustive]
pub enum RepairKind {
    /// Text directly after text is joined into it. Transparent: text renders escaped piece by
    /// piece, so the joined text renders as the two did.
    JoinText,
    /// A code block's value without a final line ending gets one, but the last node's, in a document
    /// whose line ending is LF. Transparent: the renderer ends a value that lacks one with the
    /// document's line ending, LF.
    CodeFinalLineEnding,
    /// An item records the spread it is written with. Transparent: an item's spread does not
    /// render; its list's tightness does.
    ItemSpread,
    /// A task item whose first block is not a paragraph becomes an ordinary item. Transparent: the
    /// renderer writes a checkbox only before an item's first paragraph.
    ClearTask,
    /// A link or image reference that no definition binds, and that cannot be written as itself,
    /// becomes its text: one whose label does not fit, a shortcut directly before a link or
    /// footnote call, a shortcut or collapsed reference directly after a footnote call, and one in
    /// a table cell whose label no spelling keeps there. Transparent: an unbound reference renders
    /// as that text already.
    UnbindReference,
    /// A footnote call that renders as its text, and that cannot be written as itself, becomes
    /// that text: one that no footnote definition binds, and one inside a link that renders as a
    /// link, where the parser reads no call. A call that a footnote definition binds, where every
    /// link around it is a reference that no definition binds, which renders as its text, renders
    /// as a call, so it stays. Transparent: such a call renders as that text already.
    UnbindFootnoteCall,
    /// A reference that cannot be written where it is becomes a resource, with its definition's
    /// destination and title: one whose label is too long, one in a table cell whose label no
    /// spelling keeps there, one bound to a definition whose label starts with `^`, which
    /// reads back as a footnote definition and is removed (`RemoveCaretDefinition`), and, with
    /// footnotes, a shortcut or collapsed image whose label starts with `^`, as `![^` starts no
    /// image. Transparent: it leads where it did, which is what renders.
    LabelToResource,
    /// The label of a definition, or of a reference or footnote call that a definition binds, but a
    /// call in a link, takes the shape that reads back where it is written. Transparent: none of
    /// them renders its label, and its normalized label, which binds it, stays.
    ReshapeLabel,
    /// Text or inline HTML without a value, but in a task item's paragraph, is removed. Transparent: it
    /// renders nothing.
    RemoveEmptyPhrasing,
    /// A soft break in a table cell, or in a heading of level 3 to 6, which are written on one
    /// line, becomes text of its value, or of a space in an image's text in a cell. Transparent: a
    /// soft break renders as its value, and as a space in an image's alternative text. In an
    /// image in such a heading it is `HeadingAltSoftBreakToText`.
    SoftBreakToText,
    /// A link reference definition whose label starts with `^`, with no definition before it in
    /// its container, which reads back as a footnote definition, is removed, once each reference
    /// bound to it is a resource (`LabelToResource`). Transparent: a definition renders nothing.
    RemoveCaretDefinition,
    /// An HTML block of kind 6 or 7 directly after one, under
    /// [`ParseOptions::html_block_blank_lines`](crate::ParseOptions::html_block_blank_lines), which
    /// continues the first over the blank line between them, is joined into it with a line ending,
    /// and the separators between them go. Transparent: the renderer writes that line ending
    /// between two blocks that one line feed separates; where other separators did, removing them
    /// is reported too (`Separators`).
    JoinHtmlBlocks,
    /// The label of a reference or footnote call that nothing binds takes the shape that reads
    /// back where it is written. Structural: its label renders as text, as an unbound full
    /// reference's or call's does, and on one line every run of its whitespace becomes one space.
    ReshapeRenderedLabel,
    /// A code block's value without a final line ending gets an LF, but the last node's, in a
    /// document that records no line ending or one other than LF. Structural: the renderer ends a
    /// value that lacks one with the output's line ending, which may not be LF.
    CodeFinalLineEndingNotLf,
    /// Text or inline HTML without a value in a task item's paragraph is removed. Structural: the
    /// renderer writes a space after the checkbox before what comes first, but before a soft
    /// break, so what comes first may change it.
    RemoveEmptyPhrasingInTask,
    /// Inline code without a language directly after inline code is joined into it, with a space
    /// between them in a table cell where the joined value would not be a cell's. Structural: two
    /// code elements render as one.
    JoinCode,
    /// A soft break directly after a break is joined into it. Structural: its line ending goes.
    JoinBreaks,
    /// A hard break in a table cell, or in a heading of level 3 to 6, which are written on one
    /// line, becomes text of a line ending. Structural: its `<br />` goes, and inside an image the
    /// space it renders in the alternative text becomes a line ending.
    HardBreakToText,
    /// A soft break in an image's text in a heading of level 3 to 6, which is written on one line,
    /// becomes text of its value, a line ending, as outside the image. Structural: the
    /// alternative text renders a line ending where it rendered a space; the heading's anchor,
    /// which reads a soft break as a line ending, stays, where a space would change it at the
    /// heading's end.
    HeadingAltSoftBreakToText,
    /// Inline code in a table cell that holds a `|` after an odd number of backslashes gets a space
    /// before each such `|`. Structural: the space renders.
    SpaceCellCodePipe,
    /// Inline HTML in a table cell or a heading of level 3 to 6, which are written on one line,
    /// that holds a line ending, or in a cell a `|` after an odd number of backslashes, is
    /// respelled: in an attribute value, each becomes a character reference, `&#xA;` or `&#x7C;`,
    /// and elsewhere a line ending becomes a space and such a `|` gets a space before it.
    /// Structural: escaped, it shows the references, and the spaces show in a comment,
    /// processing instruction, declaration or CDATA section, and after an unclosed `<style>` or
    /// `<script>` in the same container, a browser reads the tag as text and shows the references.
    RespellInlineHtml,
    /// The line tabulations that start a table cell after its row's first are removed.
    /// Structural: they render.
    DropCellLineTabulations,
    /// A paragraph, a heading of level 1 or 2, or an inline document, whose first line would read as
    /// another block, an HTML block or a link reference definition, written under some
    /// [`MarkdownOptions`](crate::MarkdownOptions), starts with text of a space, which is written
    /// `&#x20;`. Structural: the space renders at the start of its element.
    FirstLineReadsAsBlock,
    /// Attention directly after attention of its kind is merged into it. Structural: two elements
    /// render as one.
    MergeAttention,
    /// Strikethrough, emphasis or strong inside attention of its kind is unwrapped. Structural: the
    /// inner element goes.
    UnwrapNestedAttention,
    /// A link inside a link, but an autolink, is unwrapped. Structural: the inner link goes.
    UnwrapLinkInLink,
    /// Whitespace at the edges of attention moves out of it. Structural: it renders outside the
    /// element.
    MoveWhitespaceOutOfAttention,
    /// Soft breaks at either edge, and hard breaks at the end, of a paragraph, heading, table cell or
    /// inline document are removed. Structural: their line endings go.
    TrimBreaks,
    /// Attention without children is removed. Structural: its empty element goes.
    RemoveEmptyAttention,
    /// Inline code without a value is removed. Structural: its empty element goes.
    RemoveEmptyCode,
    /// A paragraph without children is removed. Structural: its empty element goes.
    RemoveEmptyParagraph,
    /// A list without items is removed. Structural: its empty element goes.
    RemoveEmptyList,
    /// A table without a row is removed. Structural: its element goes.
    RemoveEmptyTable,
    /// A list directly after a paragraph or link reference definition in an item of a tight list
    /// loses its leading empty items. Structural: their elements go.
    RemoveLeadingEmptyItems,
    /// A table takes the parser's shape: a head of its first row and a body of the others.
    /// Structural: rows move between head and body, and cells and alignments are added or go.
    ShapeTable,
    /// An HTML block that a block follows, and that its last line does not close, gets a line of
    /// its end condition. Structural: the line renders.
    CloseHtmlBlock,
    /// A fence left unclosed that a block or separator follows is closed. Structural: the line
    /// ending that the renderer adds after an unclosed fence goes.
    CloseFence,
    /// An ordered list directly after a paragraph or link reference definition in an item of a tight
    /// list starts at 1. Structural: its first number renders.
    RenumberList,
    /// A list becomes tight or loose, as it reads back. Structural: its paragraphs render with or
    /// without their elements.
    ListTightness,
    /// The places before, between and after blocks get the separators the parser puts there.
    /// Structural: the line endings between blocks render.
    Separators,
}

// What a kind of repair is: its class, rule ID, what it fixed and why.
struct Info {
    class: RepairClass,
    rule_id: &'static str,
    fixed: &'static str,
    why: &'static str,
}

impl RepairKind {
    /// Whether this kind of repair is transparent or structural.
    pub const fn class(self) -> RepairClass {
        self.info().class
    }

    /// The kind's stable rule ID, such as `join-text`.
    pub const fn rule_id(self) -> &'static str {
        self.info().rule_id
    }

    /// What the repair fixed, such as "text directly after text".
    pub const fn fixed(self) -> &'static str {
        self.info().fixed
    }

    /// Why it needed fixing, such as "the parser reads them as one".
    pub const fn why(self) -> &'static str {
        self.info().why
    }

    const fn info(self) -> Info {
        use RepairClass::{Structural, Transparent};
        let (class, rule_id, fixed, why) = match self {
            Self::JoinText => (
                Transparent,
                "join-text",
                "text directly after text",
                "the parser reads them as one",
            ),
            Self::CodeFinalLineEnding => (
                Transparent,
                "code-final-line-ending",
                "a code block's value without a final line ending",
                "the parser stores one with it",
            ),
            Self::ItemSpread => (
                Transparent,
                "item-spread",
                "an item's spread",
                "it is not the spacing the item is written with",
            ),
            Self::ClearTask => (
                Transparent,
                "clear-task",
                "a task item whose first block is not a paragraph",
                "the parser reads a checkbox only before a paragraph",
            ),
            Self::UnbindReference => (
                Transparent,
                "unbind-reference",
                "a reference that no definition binds",
                "it reads back as text where it is",
            ),
            Self::UnbindFootnoteCall => (
                Transparent,
                "unbind-footnote-call",
                "a footnote call that no footnote definition binds, or one in a link that renders as a link",
                "it reads back as text where it is",
            ),
            Self::LabelToResource => (
                Transparent,
                "label-to-resource",
                "a reference that cannot be written where it is",
                "its label is too long or a table cell cannot hold it, its definition reads back as a footnote definition, or it is an image whose label starts with `^`, which starts no image",
            ),
            Self::ReshapeLabel => (
                Transparent,
                "reshape-label",
                "a label's whitespace",
                "a line of it would start a block, or it holds a line ending where it is written on one line",
            ),
            Self::RemoveEmptyPhrasing => (
                Transparent,
                "remove-empty-phrasing",
                "text or inline HTML without a value",
                "Markdown cannot write one",
            ),
            Self::SoftBreakToText => (
                Transparent,
                "soft-break-to-text",
                "a soft break in a table cell or a heading of level 3 to 6",
                "they are written on one line",
            ),
            Self::RemoveCaretDefinition => (
                Transparent,
                "remove-caret-definition",
                "a link reference definition whose label starts with `^`, with no definition before it",
                "it reads back as a footnote definition",
            ),
            Self::JoinHtmlBlocks => (
                Transparent,
                "join-html-blocks",
                "an HTML block of kind 6 or 7 directly after one",
                "the parser reads them as one",
            ),
            Self::ReshapeRenderedLabel => (
                Structural,
                "reshape-rendered-label",
                "a label's whitespace, where the label renders as text",
                "a line of it would start a block, or it holds a line ending where it is written on one line",
            ),
            Self::CodeFinalLineEndingNotLf => (
                Structural,
                "code-final-line-ending-not-lf",
                "a code block's value without a final line ending, in a document whose line ending is not LF",
                "the parser stores one with it",
            ),
            Self::RemoveEmptyPhrasingInTask => (
                Structural,
                "remove-empty-phrasing-in-task",
                "text or inline HTML without a value, in a task item's paragraph",
                "Markdown cannot write one",
            ),
            Self::JoinCode => (
                Structural,
                "join-code",
                "inline code without a language directly after inline code",
                "the parser reads them as one",
            ),
            Self::JoinBreaks => (
                Structural,
                "join-breaks",
                "a soft break directly after a break",
                "the parser reads them as one",
            ),
            Self::HardBreakToText => (
                Structural,
                "hard-break-to-text",
                "a hard break in a table cell or a heading of level 3 to 6",
                "they are written on one line",
            ),
            Self::HeadingAltSoftBreakToText => (
                Structural,
                "heading-alt-soft-break-to-text",
                "a soft break in an image's text in a heading of level 3 to 6",
                "the heading is written on one line, and a space would change its anchor",
            ),
            Self::SpaceCellCodePipe => (
                Structural,
                "space-cell-code-pipe",
                "inline code in a table cell with a `|` after an odd number of backslashes",
                "the parser takes the backslash out of `\\|` in a cell before it reads code",
            ),
            Self::RespellInlineHtml => (
                Structural,
                "respell-inline-html",
                "inline HTML with a line ending in a table cell or a heading of level 3 to 6, or with a `|` after an odd number of backslashes in a cell",
                "they are written on one line, and the parser takes the backslash out of `\\|` in a cell before it reads HTML",
            ),
            Self::DropCellLineTabulations => (
                Structural,
                "drop-cell-line-tabulations",
                "line tabulations that start a table cell after its row's first",
                "the pipe before them takes them as whitespace",
            ),
            Self::FirstLineReadsAsBlock => (
                Structural,
                "first-line-reads-as-block",
                "a paragraph, a heading of level 1 or 2 or an inline document whose first line would read as another block",
                "the parser reads an HTML block or a link reference definition there",
            ),
            Self::MergeAttention => (
                Structural,
                "merge-attention",
                "attention directly after attention of its kind",
                "the parser reads them as one",
            ),
            Self::UnwrapNestedAttention => (
                Structural,
                "unwrap-nested-attention",
                "attention inside attention of its kind",
                "its delimiters would read back as the outer attention's",
            ),
            Self::UnwrapLinkInLink => (
                Structural,
                "unwrap-link-in-link",
                "a link inside a link",
                "the parser reads no link inside a link",
            ),
            Self::MoveWhitespaceOutOfAttention => (
                Structural,
                "move-whitespace-out-of-attention",
                "whitespace at the edge of attention",
                "delimiters next to it would not read back as attention",
            ),
            Self::TrimBreaks => (
                Structural,
                "trim-breaks",
                "soft breaks at either edge, and hard breaks at the end, of a paragraph, heading, table cell or inline document",
                "the parser reads none there",
            ),
            Self::RemoveEmptyAttention => (
                Structural,
                "remove-empty-attention",
                "attention without children",
                "Markdown cannot write one",
            ),
            Self::RemoveEmptyCode => (
                Structural,
                "remove-empty-code",
                "inline code without a value",
                "Markdown cannot write one",
            ),
            Self::RemoveEmptyParagraph => (
                Structural,
                "remove-empty-paragraph",
                "a paragraph without children",
                "Markdown cannot write one",
            ),
            Self::RemoveEmptyList => (
                Structural,
                "remove-empty-list",
                "a list without items",
                "Markdown cannot write one",
            ),
            Self::RemoveEmptyTable => (
                Structural,
                "remove-empty-table",
                "a table without a row",
                "Markdown cannot write one",
            ),
            Self::RemoveLeadingEmptyItems => (
                Structural,
                "remove-leading-empty-items",
                "empty items that start a list after a paragraph or definition in an item of a tight list",
                "an empty item cannot interrupt a paragraph",
            ),
            Self::ShapeTable => (
                Structural,
                "shape-table",
                "a table's rows, heads and bodies",
                "the parser reads a head of the first row and one body",
            ),
            Self::CloseHtmlBlock => (
                Structural,
                "close-html-block",
                "an HTML block that a block follows and that does not end",
                "it would take that block as more of its lines",
            ),
            Self::CloseFence => (
                Structural,
                "close-fence",
                "an unclosed fence that a block or separator follows",
                "the renderer ends it with a line ending of its own",
            ),
            Self::RenumberList => (
                Structural,
                "renumber-list",
                "an ordered list after a paragraph or definition in an item of a tight list that does not start at 1",
                "only a list that starts at 1 can interrupt a paragraph",
            ),
            Self::ListTightness => (
                Structural,
                "list-tightness",
                "a list's tightness",
                "it is not the spacing the list reads back with",
            ),
            Self::Separators => (
                Structural,
                "separators",
                "the separators between blocks",
                "they are not the ones the parser puts there",
            ),
        };
        Info {
            class,
            rule_id,
            fixed,
            why,
        }
    }
}

impl fmt::Display for RepairKind {
    /// "a transparent fix of …, as …", or "a structural change to fix …, as …".
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let class = match self.class() {
            RepairClass::Transparent => "a transparent fix of",
            RepairClass::Structural => "a structural change to fix",
        };
        write!(f, "{class} {}, as {}", self.fixed(), self.why())
    }
}

/// A kind of repair that a commit made in one top-level block ([`Report`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Repair {
    block: usize,
    kind: RepairKind,
}

impl Repair {
    /// The index of the top-level block that the repair was made in, among the committed
    /// document's root's children other than separators. A repair that removed a top-level block,
    /// or was made only in a block removed after it, names the block now in its place, the one
    /// after it, or the last block where none follows; a repair to the separators between top-level
    /// blocks names the block after them, or the last block. An inline document, whose root holds
    /// phrasing, and a document with no block have only block 0.
    pub fn block(&self) -> usize {
        self.block
    }

    /// The kind of repair.
    pub fn kind(&self) -> RepairKind {
        self.kind
    }

    /// Whether the kind is transparent or structural ([`RepairKind::class`]).
    pub fn class(&self) -> RepairClass {
        self.kind.class()
    }
}

impl fmt::Display for Repair {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "block {}: {}", self.block, self.kind)
    }
}

/// The repairs that a commit made, which [`Editor::commit_into`](crate::Editor::commit_into)
/// fills in: one entry for each top-level block and each kind of repair made in it, in document
/// order, and in the order of [`RepairKind`] within a block. Each entry names a position in the
/// document that the commit gave, as no ID outlives its session, so a report read against another
/// document names a block that may be unrelated.
///
/// The repairs that [`Editor::normalize`](crate::Editor::normalize) makes are not listed, nor a
/// commit's after it, as it leaves nothing to repair until the next edit. Debug builds check, at
/// every commit whose repairs are all transparent, that the document renders the same HTML as it
/// did before them, with the default options and with each option that the renderer branches on
/// the other way, so a kind that is classed wrongly is a bug that fails tests.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub(super) entries: Vec<Repair>,
}

impl Report {
    /// An empty report, to pass to a commit.
    pub fn new() -> Self {
        Self::default()
    }

    /// The entries, one for each top-level block and each kind of repair made in it.
    pub fn entries(&self) -> &[Repair] {
        &self.entries
    }

    /// Whether the commit made no repair.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Whether every repair is transparent, so that the whole document renders the same HTML as
    /// before the commit, as when there is none. A node rendered alone is outside this: its
    /// fragment records no line ending, so a code block's renders with the options' default.
    pub fn transparent(&self) -> bool {
        self.entries
            .iter()
            .all(|entry| entry.class() == RepairClass::Transparent)
    }
}

// What a commit's normalizing repaired, which the arena keeps while it runs
// (`Arena::repaired`): in debug builds, the kinds and whether any was structural, for their check;
// with a report, each repair with the top-level node it was made in or under.
#[derive(Default)]
pub(crate) struct Recorder {
    #[cfg(debug_assertions)]
    kinds: u64,
    #[cfg(debug_assertions)]
    structural: bool,
    listed: Option<Listed>,
}

// The repairs of a report, each with the root's child that is or holds the node it was made at,
// and that child for each node met on the way up to it, by arena index, so that each node is
// climbed past once: no rule moves a node out of its top-level block, so what is found stays
// right, and a report costs time linear in the nodes the repairs are under, however deep. The
// arena holds the last commit's tree and what the session and normalizing made, so the table is
// within what the commit may read (`design/spelling.md`, *Time*).
#[derive(Default)]
struct Listed {
    repairs: Vec<(NodeIndex, RepairKind)>,
    tops: Vec<Option<NodeIndex>>,
    climbed: Vec<NodeIndex>,
}

// One bit for each kind, which `Recorder::kinds` holds.
#[cfg(any(test, debug_assertions))]
const _: () = assert!(KINDS.len() <= u64::BITS as usize);

impl Recorder {
    // A recorder that lists each repair where `report`, to fill one in.
    pub(crate) fn new(report: bool) -> Self {
        Self {
            #[cfg(debug_assertions)]
            kinds: 0,
            #[cfg(debug_assertions)]
            structural: false,
            listed: report.then(Listed::default),
        }
    }

    // Record a repair of `kind` made at `at`, a node of the document's tree: in a report, with the
    // root's child that is or holds it, found through `nodes`. It is out of line, so that each
    // rule's hook is only the arena's check for a recorder.
    #[cold]
    #[inline(never)]
    pub(crate) fn record(&mut self, nodes: Nodes<'_>, kind: RepairKind, at: NodeIndex) {
        #[cfg(debug_assertions)]
        {
            self.kinds |= 1 << kind as u64;
            self.structural |= kind.class() == RepairClass::Structural;
        }
        if let Some(listed) = &mut self.listed {
            let top = listed.top(nodes, at);
            listed.repairs.push((top, kind));
        }
    }

    // Whether every repair recorded is transparent, as when there is none.
    #[cfg(debug_assertions)]
    pub(crate) fn transparent(&self) -> bool {
        !self.structural
    }

    // The kinds recorded, for a debug message.
    #[cfg(debug_assertions)]
    pub(crate) fn kinds(&self) -> Vec<RepairKind> {
        KINDS
            .iter()
            .copied()
            .filter(|&kind| self.kinds & (1 << kind as u64) != 0)
            .collect()
    }

    // Add the report's entries to `entries`, which is empty, given `order`, the root's children
    // other than separators before normalizing, and `nodes`, the arena after it, whose removed
    // nodes have no parent, where `inline` tells that the root held phrasing. Each is positioned
    // as `Repair::block` says.
    pub(crate) fn entries(
        self,
        nodes: Nodes<'_>,
        order: &[NodeIndex],
        inline: bool,
        entries: &mut Vec<Repair>,
    ) {
        // A recorder for a report lists its repairs.
        let listed = self.listed.map(|listed| listed.repairs).unwrap_or_default();
        if listed.is_empty() {
            return;
        }
        // Each top-level block's index in the committed document, or a removed one's successor's.
        let mut index = Vec::with_capacity(order.len());
        let mut blocks = 0;
        for &id in order {
            index.push((id, blocks));
            blocks += usize::from(nodes[id.index()].parent == Some(NodeIndex::ROOT));
        }
        let last = blocks.saturating_sub(1);
        index.sort_unstable_by_key(|&(id, _)| id);
        entries.extend(listed.into_iter().map(|(top, kind)| {
            let found = index.binary_search_by_key(&top, |&(id, _)| id);
            debug_assert!(
                inline || top == NodeIndex::ROOT || found.is_ok(),
                "a repair is under a top-level block that the tree held before normalizing"
            );
            let block = match found {
                Ok(at) if !inline => index[at].1.min(last),
                _ => 0,
            };
            Repair { block, kind }
        }));
        entries.sort_unstable();
        entries.dedup();
    }
}

impl Listed {
    // The root's child that is or holds `at`, a node of the document's tree, or the root itself.
    fn top(&mut self, nodes: Nodes<'_>, at: NodeIndex) -> NodeIndex {
        // The root, or one of its children, is its own, with nothing to climb.
        match nodes[at.index()].parent {
            None => {
                debug_assert_eq!(at, NodeIndex::ROOT, "a repair is recorded in the tree");
                return at;
            }
            Some(parent) if parent == NodeIndex::ROOT => return at,
            _ => {}
        }
        let mut id = at;
        let top = loop {
            if let Some(Some(top)) = self.tops.get(id.index()) {
                break *top;
            }
            match nodes[id.index()].parent {
                Some(parent) if parent != NodeIndex::ROOT => {
                    self.climbed.push(id);
                    id = parent;
                }
                _ => break id,
            }
        };
        debug_assert!(
            top == NodeIndex::ROOT || nodes[top.index()].parent == Some(NodeIndex::ROOT),
            "a repair is recorded where it is made, in the document's tree"
        );
        for id in self.climbed.drain(..).chain([at]) {
            if self.tops.len() <= id.index() {
                self.tops.resize(nodes.len().max(id.index() + 1), None);
            }
            self.tops[id.index()] = Some(top);
        }
        top
    }
}

// Every kind, in the order of its bit, to name the kinds of a debug message.
#[cfg(any(test, debug_assertions))]
const KINDS: [RepairKind; 40] = [
    RepairKind::JoinText,
    RepairKind::CodeFinalLineEnding,
    RepairKind::ItemSpread,
    RepairKind::ClearTask,
    RepairKind::UnbindReference,
    RepairKind::UnbindFootnoteCall,
    RepairKind::LabelToResource,
    RepairKind::ReshapeLabel,
    RepairKind::RemoveEmptyPhrasing,
    RepairKind::SoftBreakToText,
    RepairKind::RemoveCaretDefinition,
    RepairKind::JoinHtmlBlocks,
    RepairKind::ReshapeRenderedLabel,
    RepairKind::CodeFinalLineEndingNotLf,
    RepairKind::RemoveEmptyPhrasingInTask,
    RepairKind::JoinCode,
    RepairKind::JoinBreaks,
    RepairKind::HardBreakToText,
    RepairKind::HeadingAltSoftBreakToText,
    RepairKind::SpaceCellCodePipe,
    RepairKind::RespellInlineHtml,
    RepairKind::DropCellLineTabulations,
    RepairKind::FirstLineReadsAsBlock,
    RepairKind::MergeAttention,
    RepairKind::UnwrapNestedAttention,
    RepairKind::UnwrapLinkInLink,
    RepairKind::MoveWhitespaceOutOfAttention,
    RepairKind::TrimBreaks,
    RepairKind::RemoveEmptyAttention,
    RepairKind::RemoveEmptyCode,
    RepairKind::RemoveEmptyParagraph,
    RepairKind::RemoveEmptyList,
    RepairKind::RemoveEmptyTable,
    RepairKind::RemoveLeadingEmptyItems,
    RepairKind::ShapeTable,
    RepairKind::CloseHtmlBlock,
    RepairKind::CloseFence,
    RepairKind::RenumberList,
    RepairKind::ListTightness,
    RepairKind::Separators,
];

#[cfg(test)]
mod tests {
    use super::{Repair, RepairKind, KINDS};

    // Each kind's bit is its place in `KINDS`, and each rule ID is distinct.
    #[test]
    fn kinds_are_listed_in_the_order_of_their_bits() {
        for (bit, kind) in KINDS.iter().enumerate() {
            assert_eq!(*kind as usize, bit, "{kind:?}");
        }
        let mut ids: alloc::vec::Vec<_> = KINDS.iter().map(|kind| kind.rule_id()).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), KINDS.len());
    }

    #[test]
    fn display_gives_the_class_what_it_fixed_and_why() {
        assert_eq!(
            alloc::format!("{}", RepairKind::JoinText),
            "a transparent fix of text directly after text, as the parser reads them as one"
        );
        assert_eq!(
            alloc::format!("{}", RepairKind::RemoveEmptyParagraph),
            "a structural change to fix a paragraph without children, as Markdown cannot write one"
        );
        let repair = Repair {
            block: 2,
            kind: RepairKind::JoinText,
        };
        assert_eq!(
            alloc::format!("{repair}"),
            "block 2: a transparent fix of text directly after text, as the parser reads them as one"
        );
    }

    // The debug message names the kinds recorded, in the order of their bits.
    #[cfg(debug_assertions)]
    #[test]
    fn a_recorder_names_its_kinds() {
        use super::Recorder;

        let recorder = Recorder {
            kinds: 1 << RepairKind::JoinCode as u64 | 1 << RepairKind::JoinText as u64,
            structural: true,
            listed: None,
        };
        assert_eq!(
            recorder.kinds(),
            [RepairKind::JoinText, RepairKind::JoinCode]
        );
        assert!(!recorder.transparent());
    }
}
