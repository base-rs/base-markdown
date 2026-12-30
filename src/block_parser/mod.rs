// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

// Copyright 2015-2018 Google Inc. and Google LLC.
// Copyright 2026 Samuel Williams.
// Block/container algorithms adapted from pulldown-cmark revision 38e4d08f14ec4bd9783270e9623db7681ebed968.

//! Compact block preparation with source fragments and deferred inline scanning.
mod definition;
pub(crate) mod frontmatter;
mod html;
mod scanners;
pub(crate) mod table;
use crate::definitions::Definitions;
use crate::stream::Text;
use crate::util::line_ending::terminal_ending_start;
use crate::ParseOptions;
use crate::{AlignKind, CodeFence};
use alloc::vec;
use alloc::vec::Vec;
use core::{convert::TryFrom, ops::Range};
use scanners::{
    is_ascii_whitespace_no_nl, scan_atx_heading, scan_blank_line, scan_closing_code_fence,
    scan_code_fence, scan_hrule, scan_nextline, scan_setext_heading, scan_whitespace_no_nl,
    LineStart,
};

/// The most cells that the rows of a table can lack, of its head's columns, before it stops
/// taking rows: once they lack more, the next line ends the table and is read again as whatever
/// it starts, usually a paragraph (`ParseOptions::table`). A row holds the cells written in it,
/// and the HTML renderer gives it an empty cell for each column it lacks, so this bounds the HTML.
///
/// This is cmark-gfm's rule, `MAX_AUTOCOMPLETED_CELLS` in its table extension, which fixed
/// GHSL-2023-118 (GHSA-w4qg-3vf7-m9x5, cmark-gfm 0.29.0.gfm.12): it counts the head's columns
/// times the rows, the head included, less the cells that the rows have, at most one per column,
/// and checks the count before each row, so the row that crosses the limit is still padded.
/// cmark-gfm, and GitHub, allow 524,288 cells. A limit `L` lets tables of about `√(L/2)` columns,
/// each just crossing it, have about `√L / 5.7` cells added to their HTML for each byte of
/// source: 128 for cmark-gfm's, which costs over 5 µs per byte to render, far above the cost per
/// byte that `design/linear-time.md` asks reviewers to judge. 16,384 allows about 23, with 232
/// bytes of HTML, about 0.2 µs per byte to render, and ordinary tables stay far below it. The
/// events, the nodes of a `Document` and the Markdown written from it hold only the cells written,
/// about 2 events, 1.3 nodes and 2.7 bytes for each byte of such a source; when the parser added
/// the cells, they were 47 events, 24 nodes and 70 bytes, and `normalize_markdown` took 20 times
/// as long (#342). The writer writes each row with its cells, so a table that the limit ended
/// reads back ending at the same line.
pub(crate) const PADDED_CELL_COUNT_LIMIT: usize = 0x4000;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Body {
    Root,
    Paragraph,
    Heading(u8),
    Quote,
    Footnote(usize),
    Opaque,
    List {
        tight: bool,
        marker: u8,
        start: u32,
    },
    /// A list item, its content indent, and whether it is spread: whether a blank line comes
    /// between two of its blocks, which also makes its list loose.
    Item(usize, bool),
    Code(usize),
    Definition(usize),
    Html(usize),
    /// A table, whose delimiter row starts at the index, after its containers' markers.
    Table(usize),
    TableHead,
    #[allow(clippy::enum_variant_names)] // This is the semantic HTML table body.
    TableBody,
    TableRow,
    TableCell,
    Rule,
    Fragment(usize),
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Node {
    pub start: usize,
    pub end: usize,
    pub child: usize,
    pub next: usize,
    pub parent: usize,
    pub body: Body,
}

impl Node {
    #[inline]
    pub fn span_end(&self, source: &str) -> usize {
        if matches!(
            self.body,
            Body::Table(_) | Body::TableHead | Body::TableBody | Body::TableRow
        ) {
            terminal_ending_start(source.as_bytes(), self.end)
        } else {
            self.end
        }
    }
}

pub(super) struct Code {
    pub info: Range<usize>,
    pub fence: Option<CodeFence>,
    pub unclosed: bool,
}

#[derive(Default)]
pub(super) struct Blocks {
    pub nodes: Vec<Node>,
    pub codes: Vec<Code>,
}

struct Builder<'a> {
    source: &'a str,
    options: &'a ParseOptions,
    /// Whether the document may continue after `source`, which then ends with a complete line:
    /// preparation suspends before the first decision that needs a line it does not have yet.
    partial: bool,
    /// Where the last line of a partial source starts, after which there may be lines that it
    /// does not have yet, or past the end of a whole document.
    last_line: usize,
    definitions: Definitions<'a>,
    state: State,
}

/// The state of block preparation that lasts from line to line, and, for incremental parsing,
/// from one push to the next (`Preparation`), as a whole.
#[derive(Default)]
struct State {
    blocks: Blocks,
    open: Vec<usize>,
    /// The positions in `open` of the open block quotes, in order: the only containers that a
    /// line at its end can fail to continue (`Builder::containers`).
    quotes: Vec<usize>,
    current: usize,
    blank: bool,
    empty_item: Option<usize>,
    /// The columns of the open table: the cells of its delimiter row.
    columns: usize,
    /// The lines of a paragraph whose definitions are being read, reused between paragraphs.
    lines: Vec<(Range<usize>, usize)>,
    /// Whether the paragraph before this line closed because this line heads a table, which then continues that paragraph's containers.
    table_header: bool,
    recorder: Option<Recorder>,
    /// Where preparation starts or resumes.
    resume: Resume,
    /// The work of preparation: the length of the lines examined, counting a line each time it
    /// is, the containers visited for each, and the length of the lines read for definitions,
    /// counting a line each time a definition's scan reads it.
    #[cfg(test)]
    examined: core::cell::Cell<usize>,
}

impl State {
    /// The state before the first line of a document, recording an outline when `record`.
    fn new(blocks: Blocks, record: bool) -> Self {
        Self {
            blocks,
            open: vec![0],
            // The first block is clean: no line precedes it.
            recorder: record.then(|| Recorder {
                clean: true,
                ..Recorder::default()
            }),
            ..Self::default()
        }
    }
}

/// Where preparation goes after a block or line.
#[must_use]
enum Next {
    /// To the line at the index.
    Line(usize),
    /// Nowhere yet: it suspended before a line that a partial source does not have yet, and
    /// resumes where `State::resume` says.
    Suspended,
}

/// Where preparation starts, or resumes after suspending, with the state that the rest of the
/// work reads: the head of a loop over lines, before that iteration changed anything, or, for
/// `Leaf`, partway through a line, after the changes that it and the lines before it decide on
/// their own. No line at or after the source position it holds has been needed, and no later line
/// can alter what was changed before it, so preparing a longer source from here makes the
/// decisions an uninterrupted preparation of that source makes.
#[derive(Clone, Copy, Default)]
enum Resume {
    /// The start of the document, where frontmatter may open.
    #[default]
    Start,
    /// Frontmatter opened with `fence`, whose closing fence is sought from the line at `at`.
    Frontmatter { fence: CodeFence, at: usize },
    /// The line at the index, which starts no block yet.
    Line(usize),
    /// The line at `start`, after its containers and their markers, whose text at `at`, after
    /// indentation from `indent`, starts a paragraph or heads a table, as the next line decides.
    Leaf {
        start: usize,
        at: usize,
        indent: usize,
    },
    /// The open `paragraph`, which may start with definitions (`Builder::paragraph`), before
    /// the line at `next`.
    Paragraph {
        paragraph: usize,
        definitions: Option<(usize, usize)>,
        next: usize,
    },
    /// The open HTML block of `kind`, waiting for the end condition of `awaited`, before the line
    /// at `next`, or before the blank lines from it, whose reading resumes at `blank`
    /// (`Builder::html_lines`).
    Html {
        kind: html::Html,
        awaited: html::Html,
        next: usize,
        blank: Option<usize>,
    },
    /// The open fenced code block `code`, before the line at `at`.
    Fenced {
        code: usize,
        indent: usize,
        marker: u8,
        length: usize,
        at: usize,
    },
    /// The open indented code block, before the line at `next`, whose last line that is not
    /// blank is the fragment `last_content`, ending at `end`.
    Indented {
        last_content: usize,
        end: usize,
        next: usize,
    },
    /// The open table, with a body when `body`, before the row at `at`, after rows that lacked
    /// `padded` cells in all (`PADDED_CELL_COUNT_LIMIT`).
    Table {
        body: bool,
        at: usize,
        padded: usize,
    },
}

/// Whether an HTML block continues over blank lines (`Builder::html_continuation`).
enum Continuation {
    /// It continues to the line at the index, which starts HTML of the kind.
    Continues(usize, html::Html),
    /// It ends before the blank lines.
    Ends,
    /// A partial source ends with blank lines, before the index.
    Waits(usize),
}

/// Outline state, maintained only when preparing for incremental parsing.
#[derive(Default)]
struct Recorder {
    outline: Outline,
    line: usize,
    clean: bool,
    interrupted: bool,
}

/// Block preparation of a document whose source arrives in complete lines, kept between
/// calls so that it resumes where the previous call stopped rather than starting again.
pub(crate) struct Preparation {
    state: State,
}

/// A document-level block and the line where its preparation began.
#[derive(Clone, Copy, Debug)]
pub(crate) struct TopLevel {
    /// The node index in the prepared blocks.
    pub node: usize,
    /// The start of the physical line whose preparation created the block.
    pub line: usize,
    /// The end of the block's source extent, once it has closed and is delivered
    /// (`Preparation::delivery`).
    pub end: usize,
    /// Whether no state from earlier lines influenced the preparation of this line, and no earlier block's lookahead can reinterpret it. Every earlier block is then closed, and preparing the source from `line` with only the earlier definitions reproduces this block and everything after it.
    pub clean: bool,
}

/// Document-level structure recorded for incremental parsing.
#[derive(Debug, Default)]
pub(crate) struct Outline {
    pub blocks: Vec<TopLevel>,
    /// Whether every block closed on the prepared lines, so no later line can extend or reinterpret them: the last line was blank and closed every container, or a clean document-level ATX heading, thematic break or closed fence ended it.
    pub closed: bool,
    /// The index of the last clean block.
    last_clean: Option<usize>,
}

impl Blocks {
    /// Walk authored children in source order without collecting their indexes.
    pub fn children(&self, index: usize) -> impl Iterator<Item = (usize, &Node)> + Clone + '_ {
        let mut next = self.nodes[index].child;
        core::iter::from_fn(move || {
            if next == 0 {
                None
            } else {
                let index = next;
                let node = &self.nodes[index];
                next = node.next;
                Some((index, node))
            }
        })
    }

    /// Only paragraphs directly inside a tight list item omit their own tags.
    #[inline]
    pub fn tight_paragraph(&self, node: &Node) -> bool {
        if node.body != Body::Paragraph {
            return false;
        }
        let parent = &self.nodes[node.parent];
        matches!(parent.body, Body::Item(..))
            && matches!(
                self.nodes[parent.parent].body,
                Body::List { tight: true, .. }
            )
    }
    /// Prepare `source` in these blocks' arrays, emptied, so that blocks kept from an earlier
    /// document lend it their room (`Buffer`), with `seed` holding the definitions of
    /// another document, which precede its own.
    pub fn prepare<'a>(
        self,
        source: &'a str,
        options: &'a ParseOptions,
        seed: Definitions<'a>,
    ) -> (Self, Definitions<'a>) {
        let mut builder = Builder {
            source,
            options,
            partial: false,
            last_line: usize::MAX,
            definitions: seed,
            state: State::new(self.root(source.len() / 64 + 1), false),
        };
        builder.run();
        (builder.state.blocks, builder.definitions)
    }

    /// These blocks' arrays holding only the document root, with room for at least `capacity`
    /// nodes, and exactly that when they had less.
    fn root(mut self, capacity: usize) -> Self {
        self.nodes.clear();
        self.codes.clear();
        self.nodes.reserve_exact(capacity);
        self.nodes.push(Node {
            start: 0,
            end: 0,
            child: 0,
            next: 0,
            parent: 0,
            body: Body::Root,
        });
        self
    }
}

impl Preparation {
    /// Preparation of an empty document.
    pub fn new() -> Self {
        Self {
            state: State::new(Blocks::default().root(0), true),
        }
    }

    /// Prepare `source`, which extends the source of every earlier call, from where the last call
    /// stopped, with `definitions` holding the definitions authored before it. When `partial`,
    /// the document may continue after `source`, which ends with a complete line, and
    /// preparation stops before the first decision that needs a later line. Otherwise `source`
    /// is the whole document, whose preparation completes. Returns the definitions authored in
    /// the prepared lines after those given.
    pub fn advance<'a>(
        &mut self,
        source: &'a str,
        options: &'a ParseOptions,
        definitions: Definitions<'a>,
        partial: bool,
    ) -> Definitions<'a> {
        let mut builder = Builder {
            source,
            options,
            partial,
            last_line: if partial {
                last_line(source.as_bytes())
            } else {
                usize::MAX
            },
            definitions,
            state: core::mem::take(&mut self.state),
        };
        builder.run();
        self.state = builder.state;
        builder.definitions
    }

    fn recorder(&self) -> &Recorder {
        self.state
            .recorder
            .as_ref()
            .expect("incremental preparation records an outline")
    }

    /// The last document-level block that no appended line can change, if any: every block when
    /// the prepared lines ended closed, and otherwise the block before the last clean one, which
    /// may be the block that the line where preparation waits begins.
    pub fn settled(&self) -> Option<usize> {
        let recorder = self.recorder();
        let outline = &recorder.outline;
        if outline.closed {
            return outline.blocks.len().checked_sub(1);
        }
        let clean = if matches!(self.state.resume, Resume::Leaf { .. })
            && self.state.open.len() == 1
            && recorder.clean
        {
            Some(outline.blocks.len())
        } else {
            outline.last_clean
        };
        clean?.checked_sub(1)
    }

    /// Fix the ends of the document-level blocks from `from` through `until`, or to the last
    /// block, which must have closed, to deliver their events from `Preparation::blocks`.
    pub fn delivery(&mut self, from: usize, until: Option<usize>) {
        let state = &mut self.state;
        let blocks = &mut state
            .recorder
            .as_mut()
            .expect("incremental preparation records an outline")
            .outline
            .blocks;
        let until = until.unwrap_or(blocks.len().saturating_sub(1));
        for block in blocks.iter_mut().take(until + 1).skip(from) {
            block.end = state.blocks.nodes[block.node].end;
        }
    }

    /// The document-level blocks, whose ends `Preparation::delivery` fixes.
    pub fn outline(&self) -> &[TopLevel] {
        &self.recorder().outline.blocks
    }

    /// The prepared blocks.
    pub fn blocks(&self) -> &Blocks {
        &self.state.blocks
    }

    /// Drop the document-level blocks before block `keep`, which have been delivered, when they
    /// hold at least as many nodes as the blocks from `keep` on, so that the arena holds at most
    /// twice the nodes of those blocks. Returns how many blocks it dropped, by which the index of
    /// each later block decreases.
    pub fn release(&mut self, keep: usize) -> usize {
        let state = &mut self.state;
        let outline = &mut state
            .recorder
            .as_mut()
            .expect("incremental preparation records an outline")
            .outline;
        // Each document-level block's nodes follow its own, before the next block's.
        let first = outline.blocks[keep].node;
        let nodes = &mut state.blocks.nodes;
        if first - 1 < nodes.len() - first {
            return 0;
        }
        // Codes are recorded in the order of their nodes.
        let codes = nodes[first..]
            .iter()
            .find_map(|node| match node.body {
                Body::Code(code) => Some(code),
                _ => None,
            })
            .unwrap_or(state.blocks.codes.len());
        nodes.drain(1..first);
        state.blocks.codes.drain(..codes);
        let node = |index: usize| {
            debug_assert!(
                index == 0 || index >= first,
                "only dropped blocks refer to their nodes"
            );
            index.saturating_sub(first - 1)
        };
        nodes[0].child = 1;
        for kept in &mut nodes[1..] {
            kept.child = node(kept.child);
            kept.next = node(kept.next);
            kept.parent = node(kept.parent);
            if let Body::Code(code) = &mut kept.body {
                *code -= codes;
            }
        }
        for open in &mut state.open {
            *open = node(*open);
        }
        state.current = node(state.current);
        match &mut state.resume {
            Resume::Paragraph {
                paragraph,
                definitions,
                ..
            } => {
                *paragraph = node(*paragraph);
                if let Some((before, _)) = definitions {
                    *before = node(*before);
                }
            }
            Resume::Fenced { code, .. } => *code -= codes,
            Resume::Indented { last_content, .. } => *last_content = node(*last_content),
            _ => {}
        }
        outline.blocks.drain(..keep);
        for block in &mut outline.blocks {
            block.node = node(block.node);
        }
        outline.last_clean = outline.last_clean.and_then(|clean| clean.checked_sub(keep));
        // Give back the room of what was dropped, which costs no more than renumbering what is
        // left, so that the allocation follows the nodes.
        shrink(nodes);
        shrink(&mut state.blocks.codes);
        shrink(&mut outline.blocks);
        keep
    }

    /// How many nodes and document-level blocks preparation retains.
    #[cfg(test)]
    pub fn retained(&self) -> (usize, usize) {
        (
            self.state.blocks.nodes.len(),
            self.recorder().outline.blocks.len(),
        )
    }

    /// The work of preparation so far (`State::examined`).
    #[cfg(test)]
    pub fn examined(&self) -> usize {
        self.state.examined.get()
    }

    /// Count work outside preparation, such as delivering events, with that of preparation.
    #[cfg(test)]
    pub fn count(&self, work: usize) {
        self.state.examined.set(self.state.examined.get() + work);
    }
}

impl Builder<'_> {
    /// Prepare from where preparation starts or resumes to the end of the source, unless it
    /// suspends before a line that a partial source does not have yet.
    fn run(&mut self) {
        // Expect a node for every 64 bytes, as a whole document does (`Blocks::prepare`).
        let root = &mut self.state.blocks.nodes[0];
        let added = self.source.len() - root.end;
        root.end = self.source.len();
        self.state.blocks.nodes.reserve(added / 64);
        let mut next = self.resume();
        let index = loop {
            match next {
                Next::Line(index) if index < self.source.len() => next = self.block(index),
                Next::Line(index) => break index,
                Next::Suspended => return,
            }
        };
        if self.partial {
            self.state.resume = Resume::Line(index);
            return;
        }
        while self.state.open.len() > 1 {
            self.pop(index);
        }
        self.definitions.finish();
    }

    /// Record where preparation resumes, and stop it.
    fn suspend(&mut self, resume: Resume) -> Next {
        self.state.resume = resume;
        Next::Suspended
    }

    /// Whether preparation must wait for the line after the one at `at`, which a partial source
    /// does not have yet.
    fn waits(&self, at: usize) -> bool {
        at >= self.last_line
    }

    /// Continue preparation from where it starts or resumes, returning the next line to prepare.
    fn resume(&mut self) -> Next {
        match self.state.resume {
            Resume::Start => {
                let index = usize::from(self.source.starts_with('\u{feff}')) * 3;
                if self.options.frontmatter {
                    if let Some((fence, first)) = frontmatter::open(self.source.as_bytes(), index) {
                        return self.frontmatter(fence, first);
                    }
                }
                Next::Line(index)
            }
            Resume::Frontmatter { fence, at } => self.frontmatter(fence, at),
            Resume::Line(index) => Next::Line(index),
            Resume::Leaf { start, at, indent } => self.leaf(start, at, indent),
            Resume::Paragraph {
                paragraph,
                definitions,
                next,
            } => self.paragraph_lines(paragraph, definitions, next),
            Resume::Html {
                kind,
                awaited,
                next,
                blank,
            } => self.html_lines(kind, awaited, next, blank),
            Resume::Fenced {
                code,
                indent,
                marker,
                length,
                at,
            } => self.fenced_lines(code, indent, marker, length, at),
            Resume::Indented {
                last_content,
                end,
                next,
            } => self.indented_lines(last_content, end, next),
            Resume::Table { body, at, padded } => self.table_rows(body, at, padded),
        }
    }

    /// Read the frontmatter opened with `fence`, seeking its closing fence from the line at
    /// `at`. Without one, the document has no frontmatter, and its first line starts a block.
    fn frontmatter(&mut self, fence: CodeFence, at: usize) -> Next {
        let bytes = self.source.as_bytes();
        let start = usize::from(self.source.starts_with('\u{feff}')) * 3;
        let close = frontmatter::close(bytes, fence, at);
        #[cfg(test)]
        self.state
            .examined
            .set(self.state.examined.get() + close.map_or(bytes.len(), |(_, next)| next) - at);
        if let Some((end, next)) = close {
            self.append(start, end, Body::Opaque);
            return Next::Line(next);
        }
        if self.partial {
            return self.suspend(Resume::Frontmatter {
                fence,
                at: bytes.len(),
            });
        }
        Next::Line(start)
    }
}

impl Builder<'_> {
    fn append(&mut self, start: usize, end: usize, body: Body) -> usize {
        let parent = *self.state.open.last().unwrap();
        let index = self.state.blocks.nodes.len();
        self.state.blocks.nodes.push(Node {
            start,
            end,
            body,
            parent,
            child: 0,
            next: 0,
        });
        if parent == 0 {
            if let Some(recorder) = &mut self.state.recorder {
                if recorder.clean {
                    recorder.outline.last_clean = Some(recorder.outline.blocks.len());
                }
                recorder.outline.blocks.push(TopLevel {
                    node: index,
                    line: recorder.line,
                    end,
                    clean: recorder.clean,
                });
            }
        }
        if self.state.current == 0 {
            self.state.blocks.nodes[parent].child = index;
        } else {
            self.state.blocks.nodes[self.state.current].next = index;
        }
        self.state.current = index;
        index
    }
    fn push(&mut self) {
        if self.state.blocks.nodes[self.state.current].body == Body::Quote {
            self.state.quotes.push(self.state.open.len());
        }
        self.state.open.push(self.state.current);
        self.state.current = 0;
    }
    fn pop(&mut self, end: usize) {
        let index = self.state.open.pop().unwrap();
        self.state.blocks.nodes[index].end = end;
        self.state.current = index;
        match self.state.blocks.nodes[index].body {
            // The empty item that a blank line may end is the innermost open block until it
            // holds one, so it closes before any list or quote around it, and with it what a blank
            // line would otherwise end in the block it was in (#228).
            Body::Item(..) => self.state.empty_item = None,
            Body::Quote => {
                let quote = self.state.quotes.pop();
                debug_assert_eq!(
                    quote,
                    Some(self.state.open.len()),
                    "`quotes` holds the open quotes"
                );
                // A blank line in a block quote does not end what holds the quote with a blank
                // line, so it makes no list outside the quote loose, as in cmark, which looks for
                // one only through the last children of lists and items (#421).
                self.state.blank = false;
            }
            _ => {}
        }
    }
    /// Take the prefixes of the open containers that `line` continues from its start, and return
    /// how many open blocks, counting the root, it continues.
    fn containers(&self, line: &mut LineStart<'_>) -> usize {
        #[cfg(test)]
        self.state
            .examined
            .set(self.state.examined.get() + line.line_length());
        let open = &self.state.open;
        // The document root is always open and never consumes a line prefix.
        let mut count = 1;
        // How many open block quotes the line has continued.
        let mut quotes = 0;
        while let Some(&index) = open.get(count) {
            #[cfg(test)]
            self.state.examined.set(self.state.examined.get() + 1);
            let indent = match self.state.blocks.nodes[index].body {
                Body::Quote => {
                    let save = line.clone();
                    line.scan_space(3);
                    if !line.scan_blockquote_marker() {
                        *line = save;
                        break;
                    }
                    quotes += 1;
                    count += 1;
                    continue;
                }
                Body::Footnote(_) => 4,
                Body::Item(indent, _) => indent,
                _ => {
                    count += 1;
                    continue;
                }
            };
            let save = line.clone();
            if !line.scan_space(indent) {
                if !line.is_at_eol() {
                    *line = save;
                    break;
                }
                // SECURITY: The line has ended, and its spaces, with the columns of any tab, are
                // all taken, as `scan_space` takes them all before it fails. Every open container
                // after this one then continues the line without taking any of it, but for a
                // block quote, which needs its marker. So the line continues those before the next
                // open block quote, found without visiting them, which keeps a blank line in a
                // deep nest of list items or footnote definitions from taking time in its depth
                // (#319).
                debug_assert_eq!(line.remaining_space(), 0);
                return self.state.quotes.get(quotes).copied().unwrap_or(open.len());
            }
            count += 1;
        }
        count
    }
    fn finish_empty(&mut self) {
        if let Some(end) = self.state.empty_item.take() {
            if self.state.blank
                && matches!(
                    self.state.blocks.nodes[*self.state.open.last().unwrap()].body,
                    Body::Item(..)
                )
            {
                self.pop(end);
            }
        }
    }
    fn finish_list(&mut self, end: usize) {
        self.finish_empty();
        if matches!(
            self.state.blocks.nodes[*self.state.open.last().unwrap()].body,
            Body::List { .. }
        ) {
            self.pop(end);
        }
        if self.state.blank {
            // A block after a blank line in an item makes the item spread and its list loose.
            let parent = *self.state.open.last().unwrap();
            if let Body::Item(_, spread) = &mut self.state.blocks.nodes[parent].body {
                *spread = true;
            }
            if self.state.open.len() > 1 {
                let grandparent = self.state.open[self.state.open.len() - 2];
                if let Body::List { tight, .. } = &mut self.state.blocks.nodes[grandparent].body {
                    *tight = false;
                }
            }
            self.state.blank = false;
        }
    }
    fn list(&mut self, start: usize, marker: u8, number: u64, line_start: usize) {
        self.finish_empty();
        let parent = *self.state.open.last().unwrap();
        if let Body::List {
            marker: previous,
            tight,
            ..
        } = &mut self.state.blocks.nodes[parent].body
        {
            if *previous == marker {
                if self.state.blank {
                    *tight = false;
                    self.state.blank = false;
                }
                return;
            }
        }
        self.finish_list(line_start);
        self.append(
            start,
            start,
            Body::List {
                tight: true,
                marker,
                start: u32::try_from(number).expect("ordered markers have at most nine digits"),
            },
        );
        self.push();
        self.state.blank = false;
    }
    fn fragment(&mut self, start: usize, end: usize, spaces: usize) {
        if start < end || spaces > 0 {
            self.append(start, end, Body::Fragment(spaces));
        }
    }
    fn block(&mut self, start: usize) -> Next {
        let bytes = self.source.as_bytes();
        let mut line = LineStart::new(&bytes[start..]);
        let header = core::mem::take(&mut self.state.table_header);
        if let Some(recorder) = &mut self.state.recorder {
            recorder.line = start;
            // A line that interrupted a paragraph was classified before the following line, which can still make it a table header.
            recorder.clean = !header && !core::mem::take(&mut recorder.interrupted);
            recorder.outline.closed = false;
        }
        let mut continued = self.containers(&mut line);
        // The paragraph before found that this line would continue it, lazily or not.
        if header {
            continued = self.state.open.len();
        }
        while self.state.open.len() > continued {
            self.pop(start);
        }
        // A line that the paragraph before found heads a table heads it, before anything else it
        // could start, such as an item of an ordered list that does not start at 1, which cannot
        // interrupt a paragraph, or indented code (#343), as in cmark-gfm, whose table takes its
        // head from the paragraph's text. The paragraph checked this line and the next from where
        // its containers end, and the head starts there too, or at the tab they took part of,
        // which no cell holds.
        if header {
            self.finish_list(start);
            let head = start + line.bytes_scanned() - usize::from(line.remaining_space() > 0);
            let (delimiter_end, delimiter) = self
                .table_head(head)
                .expect("the paragraph found that this line heads a table");
            return self.table(head, delimiter_end, delimiter);
        }
        // Where the line starts after its containers, and the columns of a tab they took only
        // part of, before it.
        let (definition_start, indent, spaces) = loop {
            let spaces = line.remaining_space();
            let definition_start = start + line.bytes_scanned() - usize::from(spaces > 0);
            let indent = line.scan_space_upto(4);
            if indent == 4 {
                break (definition_start, indent, spaces);
            }
            let at = start + line.bytes_scanned();
            if bytes.get(at) == Some(&b'[') && self.options.footnote {
                if let Some((label, end)) = footnote_prefix(bytes, at) {
                    self.finish_list(start);
                    line.advance(end - at);
                    line.scan_all_space();
                    let content = start + line.bytes_scanned();
                    let index =
                        self.definitions
                            .push_footnote(self.source, at, &Text::Source(label));
                    self.append(at, content, Body::Footnote(index));
                    self.push();
                    if let Some(length) = scan_blank_line(&bytes[content..]) {
                        return Next::Line(content + length);
                    }
                    continue;
                }
            }
            let marker = if matches!(bytes.get(at), Some(b'*' | b'-' | b'+' | b'0'..=b'9')) {
                line.scan_list_marker_with_indent(indent)
            } else {
                None
            };
            if let Some((marker, number, width)) = marker {
                let content = start + line.bytes_scanned();
                // An ordered item's number is read back from its span, which starts here, as its
                // syntax (`node_syntax::item_number`): the number read here, with the zeros
                // written before its digits.
                debug_assert_eq!(
                    matches!(marker, b'.' | b')').then(|| {
                        let digits = bytes[at..]
                            .iter()
                            .take_while(|b| b.is_ascii_digit())
                            .count();
                        let width = number.checked_ilog10().unwrap_or(0) as usize + 1;
                        (
                            u32::try_from(number).unwrap(),
                            u8::try_from(digits - width).unwrap(),
                        )
                    }),
                    crate::node_syntax::item_number(self.source, definition_start..content)
                        .filter(|_| matches!(marker, b'.' | b')')),
                    "an item's number is read back from its span"
                );
                // The item starts where its indent does, at `definition_start`: `indent` counts columns, and a tab is one byte of up to four.
                self.list(definition_start, marker, number, start);
                self.append(definition_start, content, Body::Item(width, false));
                self.push();
                if let Some(length) = scan_blank_line(&bytes[content..]) {
                    self.state.empty_item = Some(content + length);
                    return Next::Line(content + length);
                }
            } else if line.scan_blockquote_marker() {
                self.finish_list(start);
                self.append(at, at, Body::Quote);
                self.push();
            } else {
                // Failed marker scans leave the cursor after indentation. Keep that work for the block classifiers below.
                break (definition_start, indent, spaces);
            }
        };
        let at = start + line.bytes_scanned();
        if let Some(length) = scan_blank_line(&bytes[at..]) {
            if let Some(recorder) = &mut self.state.recorder {
                recorder.outline.closed = self.state.open.len() == 1;
            }
            let parent = *self.state.open.last().unwrap();
            match &mut self.state.blocks.nodes[parent].body {
                Body::Quote => {}
                Body::Item(indent, _) if self.state.empty_item.is_some() => {
                    *indent = 0;
                    self.state.blank = true;
                }
                _ => self.state.blank = true,
            }
            return Next::Line(at + length);
        }
        if indent == 4 {
            self.finish_list(start);
            return self.indented(at, line.remaining_space());
        }
        if bytes[at] == b'<' {
            if let Some(html) =
                html::Html::start(&bytes[at..], self.options.html_tag_namespaces, true)
            {
                self.finish_list(start);
                // The block keeps its line from where its containers end, as cmark does, with
                // what is left of a tab they took part of as spaces.
                return self.html(definition_start, spaces, html);
            }
        }
        match bytes[at] {
            b'*' | b'_' | b'-' => {
                if let Ok(length) = scan_hrule(&bytes[at..]) {
                    self.finish_list(start);
                    self.append(at, at + length, Body::Rule);
                    self.settle();
                    return Next::Line(at + length);
                }
            }
            b'#' => {
                if let Some(level) = scan_atx_heading(&bytes[at..]) {
                    self.finish_list(start);
                    let end = self.heading(at, level);
                    self.settle();
                    return Next::Line(end);
                }
            }
            b'`' | b'~' => {
                if let Some((length, marker)) = scan_code_fence(&bytes[at..]) {
                    self.finish_list(start);
                    return self.fenced(at, indent, marker, length);
                }
            }
            _ => {}
        }
        // Closing a list first leaves the containers that the next line continues as they are
        // for whether the line heads a table: a list continues every line, and so does an empty
        // item after a blank line, whose indent is then zero.
        self.finish_list(start);
        self.leaf(start, at, definition_start)
    }
    /// Start the table that the line at `start` heads, or the paragraph whose text starts at
    /// `at`, after indentation from `indent`.
    fn leaf(&mut self, start: usize, at: usize, indent: usize) -> Next {
        if self.options.table {
            if self.waits(start) {
                return self.suspend(Resume::Leaf { start, at, indent });
            }
            if let Some((delimiter_end, delimiter)) = self.table_head(indent) {
                return self.table(indent, delimiter_end, delimiter);
            }
        }
        self.paragraph(at, indent)
    }
    fn interrupts(&self, bytes: &[u8], current_container: bool) -> bool {
        interrupts(self.options, bytes, current_container)
    }
    /// Prepare the paragraph whose first line has its text at `start`, after indentation that
    /// starts at `indent`. A paragraph that starts with `[` may start with link reference
    /// definitions, which are read from the front of its text when it closes, or when an underline
    /// would make it a heading, as in `CommonMark`: its lines are judged as paragraph lines first.
    fn paragraph(&mut self, start: usize, indent: usize) -> Next {
        let bytes = self.source.as_bytes();
        let definitions = (bytes[start] == b'[').then_some((self.state.current, indent));
        let paragraph = self.append(start, start, Body::Paragraph);
        self.push();
        let next = start + scan_nextline(&bytes[start..]);
        self.fragment(start, next, 0);
        self.paragraph_lines(paragraph, definitions, next)
    }
    /// Continue `paragraph`, whose lines end before the line at `next`, while lines continue it.
    /// When `definitions` holds its previous sibling and the start of its indentation, it may
    /// start with definitions (`paragraph`).
    fn paragraph_lines(
        &mut self,
        mut paragraph: usize,
        mut definitions: Option<(usize, usize)>,
        mut next: usize,
    ) -> Next {
        let bytes = self.source.as_bytes();
        loop {
            if self.partial && next == bytes.len() {
                return self.suspend(Resume::Paragraph {
                    paragraph,
                    definitions,
                    next,
                });
            }
            let mut line = LineStart::new(&bytes[next..]);
            let continued = self.containers(&mut line) == self.state.open.len();
            let content_start = next + line.bytes_scanned();
            // The columns of a tab that a container prefix only partly consumed, before the text.
            let spaces = line.remaining_space();
            let indented = line.scan_space(4);
            line.scan_all_space();
            if line.is_at_eol() {
                self.close_paragraph(paragraph, definitions, next);
                return Next::Line(next);
            }
            if !indented {
                let content = next + line.bytes_scanned();
                if matches!(bytes.get(content), Some(b'=' | b'-')) && continued {
                    if let Some((length, level)) = scan_setext_heading(&bytes[content..]) {
                        if let Some((before, indent)) = definitions {
                            // Without text after its definitions, the line after the underline
                            // decides whether it heads a table.
                            if self.options.table && self.waits(next) {
                                return self.suspend(Resume::Paragraph {
                                    paragraph,
                                    definitions,
                                    next,
                                });
                            }
                            definitions = None;
                            if let Some(rest) = self.definitions(paragraph, before, indent) {
                                paragraph = rest;
                            } else {
                                // With no text left, the underline is not one: it heads a table or starts the paragraph's text.
                                if let Some(recorder) = &mut self.state.recorder {
                                    recorder.line = next;
                                    recorder.clean = false;
                                }
                                let header = content_start - usize::from(spaces > 0);
                                if self.options.table {
                                    if let Some((end, delimiter)) = self.table_head(header) {
                                        return self.table(header, end, delimiter);
                                    }
                                }
                                paragraph = self.append(content, content, Body::Paragraph);
                                self.push();
                                next = content + scan_nextline(&bytes[content..]);
                                self.fragment(content, next, 0);
                                continue;
                            }
                        }
                        self.trim_fragment();
                        self.state.blocks.nodes[paragraph].body = Body::Heading(level);
                        self.pop(content + length);
                        return Next::Line(content + length);
                    }
                }
                // An HTML block of kind 7 cannot interrupt a paragraph, so a lazy line continues
                // it too, as in cmark: `- x\n<x>` is one paragraph of `x` and inline HTML (#420).
                if self.interrupts(&bytes[content..], continued) {
                    if let Some(recorder) = &mut self.state.recorder {
                        recorder.interrupted = true;
                    }
                    self.close_paragraph(paragraph, definitions, next);
                    return Next::Line(next);
                }
            }
            // As in cmark-gfm, a delimiter row only claims a line that would otherwise continue
            // the paragraph, indented or not, as the paragraph's text holds it without its
            // indentation (#343). A lazy line indented four columns or more heads none: cmark-gfm
            // keeps the indentation of a lazy line in the paragraph's text, so for it such a line
            // that starts with a pipe has an empty cell before that pipe (see `Options::gfm`).
            if self.options.table && (continued || !indented) {
                if self.waits(next) {
                    return self.suspend(Resume::Paragraph {
                        paragraph,
                        definitions,
                        next,
                    });
                }
                if self.table_delimiter(content_start).is_some() {
                    self.state.table_header = true;
                    self.close_paragraph(paragraph, definitions, next);
                    return Next::Line(next);
                }
            }
            let end = content_start + scan_nextline(&bytes[content_start..]);
            self.fragment(content_start, end, spaces);
            next = end;
        }
    }
    /// Close `paragraph` before the line at `next`, after reading the definitions it starts with
    /// when `definitions` holds its previous sibling and the start of its indentation.
    fn close_paragraph(
        &mut self,
        paragraph: usize,
        definitions: Option<(usize, usize)>,
        next: usize,
    ) {
        let paragraph = match definitions {
            Some((before, indent)) => self.definitions(paragraph, before, indent),
            None => Some(paragraph),
        };
        if paragraph.is_some() {
            self.trim_fragment();
            self.pop(next);
        }
    }
    /// Read the link reference definitions at the front of `paragraph`, the open block whose
    /// fragments are the last nodes, whose previous sibling is `before`, and whose first line's
    /// indentation starts at `indent`. Each definition becomes a block before the paragraph, which
    /// keeps the lines after them: the paragraph, rebuilt when any definition was read, stays open,
    /// unless no line is left, when it is removed.
    fn definitions(&mut self, paragraph: usize, before: usize, indent: usize) -> Option<usize> {
        let source = self.source;
        let bytes = source.as_bytes();
        let mut lines = core::mem::take(&mut self.state.lines);
        lines.clear();
        lines.extend(self.state.blocks.nodes[paragraph + 1..].iter().map(|node| {
            let Body::Fragment(spaces) = node.body else {
                unreachable!("a paragraph holds only fragments")
            };
            (node.start..node.end, spaces)
        }));
        #[cfg(test)]
        self.state.examined.set(
            self.state.examined.get() + lines.iter().map(|(range, _)| range.len()).sum::<usize>(),
        );
        let mut first = 0;
        let mut found = Vec::new();
        while first < lines.len() {
            let range = &lines[first].0;
            let text = range.start
                + bytes[range.clone()]
                    .iter()
                    .take_while(|&&byte| matches!(byte, b' ' | b'\t'))
                    .count();
            if bytes.get(text) != Some(&b'[') {
                break;
            }
            let remaining = lines[first..].iter().cloned();
            // Count each line that the definition's scan reads, including its lookahead.
            #[cfg(test)]
            let remaining = remaining.inspect(|(range, _)| {
                self.state
                    .examined
                    .set(self.state.examined.get() + range.len());
            });
            let Some(metadata) = definition::scan(source, remaining) else {
                break;
            };
            let start = if first == 0 {
                indent
            } else {
                range.start - usize::from(lines[first].1 > 0)
            };
            let line = range.start;
            while first < lines.len() && lines[first].0.end <= metadata.end {
                first += 1;
            }
            found.push((start, line, metadata));
        }
        if found.is_empty() {
            self.state.lines = lines;
            return Some(paragraph);
        }
        // Rebuild the blocks from the paragraph's place: its first block keeps the paragraph's outline entry.
        let popped = self.state.open.pop();
        // `pop` would also keep `quotes`, which the paragraph is not in.
        debug_assert!(
            popped.is_some_and(|index| self.state.blocks.nodes[index].body != Body::Quote),
            "the open paragraph is popped"
        );
        self.state.blocks.nodes.truncate(paragraph);
        self.state.current = before;
        let mut first_line = None;
        if let Some(recorder) = &mut self.state.recorder {
            if let Some(block) = recorder
                .outline
                .blocks
                .pop_if(|block| block.node == paragraph)
            {
                first_line = Some((block.line, block.clean));
            }
        }
        for (count, (start, line, metadata)) in found.into_iter().enumerate() {
            self.record(count == 0, first_line, line);
            let index = self.definitions.push(
                source,
                start,
                metadata.label,
                metadata.destination,
                metadata.title,
            );
            self.append(start, metadata.end, Body::Definition(index));
        }
        let rest = (first < lines.len()).then(|| {
            let (range, _) = lines[first].clone();
            self.record(false, first_line, range.start);
            let text = range.start
                + bytes[range.clone()]
                    .iter()
                    .take_while(|&&byte| matches!(byte, b' ' | b'\t'))
                    .count();
            let paragraph = self.append(text, text, Body::Paragraph);
            self.push();
            self.fragment(text, range.end, 0);
            for (range, spaces) in &lines[first + 1..] {
                self.fragment(range.start, range.end, *spaces);
            }
            paragraph
        });
        self.state.lines = lines;
        rest
    }
    /// Set the outline line of the next document-level block that rebuilding a paragraph appends: the paragraph's own for its first block, and otherwise that of `line`, after the first, which is not clean.
    fn record(&mut self, first: bool, paragraph: Option<(usize, bool)>, line: usize) {
        if let Some(recorder) = &mut self.state.recorder {
            match paragraph {
                Some((start, clean)) if first => {
                    recorder.line = start;
                    recorder.clean = clean;
                }
                _ => {
                    recorder.line = line;
                    recorder.clean = false;
                }
            }
        }
    }
    fn trim_fragment(&mut self) {
        let node = &mut self.state.blocks.nodes[self.state.current];
        while node.end > node.start
            && matches!(
                self.source.as_bytes()[node.end - 1],
                b' ' | b'\t' | b'\r' | b'\n'
            )
        {
            node.end -= 1;
        }
    }
    /// Recognize the delimiter row before allocating any table nodes.
    fn table_delimiter(&self, start: usize) -> Option<(usize, Range<usize>)> {
        let bytes = self.source.as_bytes();
        let next = start + scan_nextline(&bytes[start..]);
        let mut line = LineStart::new(&bytes[next..]);
        if self.containers(&mut line) != self.state.open.len() || line.scan_space(4) {
            return None;
        }
        let at = next + line.bytes_scanned();
        if !matches!(bytes.get(at), Some(b'|' | b'-' | b':' | 0x0b | 0x0c))
            || LineStart::new(&bytes[at..])
                .scan_list_marker_with_indent(0)
                .is_some()
        {
            return None;
        }
        let end = at + scan_nextline(&bytes[at..]);
        let delimiter_end = terminal_ending_start(bytes, end);
        let header_end = terminal_ending_start(bytes, next);
        table_start(&bytes[start..header_end], &bytes[at..delimiter_end])
            .then_some((end, at..delimiter_end))
    }
    fn table_head(&mut self, start: usize) -> Option<(usize, usize)> {
        let (end, delimiter) = self.table_delimiter(start)?;
        self.state.columns = table::Cells::new(self.source.as_bytes(), delimiter.clone()).count();
        Some((end, delimiter.start))
    }
    /// Read the row from `start` to `next`, with the cells it has, and return how many columns of
    /// the head it lacks, which the HTML renderer gives it empty.
    fn table_row(&mut self, start: usize, next: usize) -> usize {
        let bytes = self.source.as_bytes();
        let end = terminal_ending_start(bytes, next);
        self.append(start, next, Body::TableRow);
        self.push();
        let mut cells = 0;
        for (span, content) in table::Cells::new(bytes, start..end) {
            cells += 1;
            self.append(span.start, span.end, Body::TableCell);
            self.push();
            self.fragment(content.start, content.end, 0);
            self.pop(span.end);
        }
        self.pop(next);
        self.state.columns.saturating_sub(cells)
    }
    fn table(&mut self, start: usize, delimiter_end: usize, delimiter: usize) -> Next {
        let bytes = self.source.as_bytes();
        let header_end = start + scan_nextline(&bytes[start..]);
        self.append(start, delimiter_end, Body::Table(delimiter));
        self.push();
        self.append(start, delimiter_end, Body::TableHead);
        self.push();
        // The head has a cell for every column, as `table_start` checked, so it lacks none.
        self.table_row(start, header_end);
        self.pop(delimiter_end);
        self.table_rows(false, delimiter_end, 0)
    }
    /// Continue the open table, with a body when `body`, with the rows from `at`, after rows that
    /// lacked `padded` cells of the head's columns in all.
    fn table_rows(&mut self, mut body: bool, mut at: usize, mut padded: usize) -> Next {
        let bytes = self.source.as_bytes();
        loop {
            if at == bytes.len() {
                if self.partial {
                    return self.suspend(Resume::Table { body, at, padded });
                }
                break;
            }
            // SECURITY: The HTML renderer gives each row a cell for every column of the head, so
            // rows narrower than it would give HTML quadratic in the source. Once the rows lack
            // more than `PADDED_CELL_COUNT_LIMIT` cells in all the table ends, as cmark-gfm's does,
            // and the line is read again, as a paragraph or whatever else starts there.
            if padded > PADDED_CELL_COUNT_LIMIT {
                break;
            }
            let mut line = LineStart::new(&bytes[at..]);
            if self.containers(&mut line) != self.state.open.len() {
                break;
            }
            let row = at + line.bytes_scanned();
            if line.scan_space(4) {
                break;
            }
            let content = at + line.bytes_scanned();
            if self.interrupts(&bytes[content..], false)
                || bytes.get(content) == Some(&b'<')
                    && html::Html::start(&bytes[content..], self.options.html_tag_namespaces, true)
                        .is_some()
            {
                break;
            }
            let next = content + scan_nextline(&bytes[content..]);
            // A line of only a pipe has no cell, so, as in cmark-gfm, it is no row: the table
            // ends, and the line is read again, as a paragraph (#343).
            if lone_pipe(&bytes[content..terminal_ending_start(bytes, next)]) {
                break;
            }
            if !body {
                self.append(row, row, Body::TableBody);
                self.push();
                body = true;
            }
            padded += self.table_row(row, next);
            at = next;
        }
        if body {
            self.pop(at);
        }
        self.pop(at);
        Next::Line(at)
    }
    /// Read the HTML block of `kind` whose first line starts at `start`, a tab that its
    /// containers took part of when `spaces`, the columns of that tab left for the block.
    fn html(&mut self, start: usize, spaces: usize, kind: html::Html) -> Next {
        self.append(start, start, Body::Html(start));
        self.push();
        // The kind whose end condition the block waits for: its own, or that of a block of kinds
        // 1–5 that continues a block of kind 6 or 7 over blank lines, until a line closes it.
        let mut awaited = kind;
        match self.html_line(kind, &mut awaited, start + usize::from(spaces > 0), spaces) {
            Ok(next) => self.html_lines(kind, awaited, next, None),
            Err(next) => self.finish_html(next),
        }
    }
    /// Take the line at `at` into the open HTML block of `kind`, which waits for the end condition
    /// of `awaited`, with `spaces` left of a tab that its containers took part of. Returns the
    /// end of the line, as an error when the line closes the block.
    fn html_line(
        &mut self,
        kind: html::Html,
        awaited: &mut html::Html,
        at: usize,
        spaces: usize,
    ) -> Result<usize, usize> {
        let bytes = self.source.as_bytes();
        let next = at + scan_nextline(&bytes[at..]);
        self.fragment(at, next, spaces);
        if !awaited.closed(&bytes[at..next]) {
            Ok(next)
        } else if *awaited != kind {
            // The block of kinds 1–5 ends, and the block of kind 6 or 7 goes on.
            *awaited = kind;
            Ok(next)
        } else {
            Err(next)
        }
    }
    /// Continue the open HTML block of `kind`, which waits for the end condition of `awaited`,
    /// with the lines from `next` that continue it. When `blank` holds where reading resumes in
    /// a run of blank lines from `next`, which continue the block's containers, the block
    /// continues over them only if a line after them continues it (`html_continuation`).
    fn html_lines(
        &mut self,
        kind: html::Html,
        mut awaited: html::Html,
        mut next: usize,
        mut blank: Option<usize>,
    ) -> Next {
        let bytes = self.source.as_bytes();
        loop {
            let taken = if let Some(blank) = blank.take() {
                self.html_blank_lines(kind, &mut awaited, next, blank)
            } else {
                if next == bytes.len() {
                    if self.partial {
                        return self.suspend(Resume::Html {
                            kind,
                            awaited,
                            next,
                            blank: None,
                        });
                    }
                    return self.finish_html(next);
                }
                let mut line = LineStart::new(&bytes[next..]);
                if self.containers(&mut line) != self.state.open.len() {
                    return self.finish_html(next);
                }
                let content = next + line.bytes_scanned();
                if !awaited.blank_terminated() || scan_blank_line(&bytes[content..]).is_none() {
                    // The line keeps what is left of a tab its containers took part of (#274).
                    Ok((content, line.remaining_space()))
                } else if self.options.html_block_blank_lines {
                    self.html_blank_lines(kind, &mut awaited, next, next)
                } else {
                    return self.finish_html(next);
                }
            };
            let (at, spaces) = match taken {
                Ok(line) => line,
                Err(index) => return index,
            };
            match self.html_line(kind, &mut awaited, at, spaces) {
                Ok(end) => next = end,
                Err(end) => return self.finish_html(end),
            }
        }
    }
    /// Continue the open HTML block of `kind`, which waits for the end condition of `awaited`,
    /// over the blank lines from `next`, reading them from `blank`, under
    /// `ParseOptions::html_block_blank_lines`, when a line after them continues it
    /// (`html_continuation`). Returns where that line's content starts in the block and the
    /// columns left of a tab its containers took part of, or else the index to return from
    /// preparing the block.
    fn html_blank_lines(
        &mut self,
        kind: html::Html,
        awaited: &mut html::Html,
        next: usize,
        blank: usize,
    ) -> Result<(usize, usize), Next> {
        let bytes = self.source.as_bytes();
        let (after, continuing) = match self.html_continuation(blank) {
            Continuation::Continues(after, continuing) => (after, continuing),
            Continuation::Ends => return Err(self.finish_html(next)),
            Continuation::Waits(blank) => {
                return Err(self.suspend(Resume::Html {
                    kind,
                    awaited: *awaited,
                    next,
                    blank: Some(blank),
                }));
            }
        };
        let mut at = next;
        while at < after {
            let mut prefix = LineStart::new(&bytes[at..]);
            self.containers(&mut prefix);
            let begin = at + prefix.bytes_scanned();
            let end = begin + scan_nextline(&bytes[begin..]);
            self.fragment(begin, end, prefix.remaining_space());
            at = end;
        }
        let mut line = LineStart::new(&bytes[after..]);
        self.containers(&mut line);
        if !continuing.blank_terminated() {
            *awaited = continuing;
        }
        // The line keeps what is left of a tab its containers took part of.
        Ok((after + line.bytes_scanned(), line.remaining_space()))
    }
    /// Whether an HTML block of kind 6 or 7 before blank lines continues over them, reading them
    /// from the blank line at `blank`, under `ParseOptions::html_block_blank_lines`: it continues
    /// to a line after them that continues every container and, after all the spaces and tabs at
    /// its start, starts an HTML block of kind 6 or 7, or of kinds 1–5 when they span four
    /// columns or more from where its containers end, where it would otherwise be indented code
    /// (`continuing_html`). A line that starts one of kinds 1–5 with less starts its own block,
    /// as in `CommonMark`. The block ends before blank lines that the end of a container or of
    /// the document follows; a partial source that ends with them waits for a later line to
    /// decide.
    // SECURITY: This looks ahead over each run of blank lines after an HTML block of kind 6 or 7.
    // That is not quadratic: a run is scanned here, then as the block's fragments or by the block
    // parser after the block ends, a constant number of times, and a partial source resumes the
    // scan where it stopped (`Resume::Html`). Taking the prefixes of the open containers on each
    // of those lines takes time in the line's length, not in their depth (`containers`).
    fn html_continuation(&mut self, mut blank: usize) -> Continuation {
        let bytes = self.source.as_bytes();
        loop {
            if blank == bytes.len() {
                return if self.partial {
                    Continuation::Waits(blank)
                } else {
                    Continuation::Ends
                };
            }
            let mut prefix = LineStart::new(&bytes[blank..]);
            if self.containers(&mut prefix) != self.state.open.len() {
                return Continuation::Ends;
            }
            let content = blank + prefix.bytes_scanned();
            if scan_blank_line(&bytes[content..]).is_none() {
                // Four columns from where the containers end, as indented code takes them, with
                // what is left of a tab they took part of and tabs to their true columns.
                let wide = prefix.scan_space(4);
                return continuing_html(&bytes[content..], wide, self.options.html_tag_namespaces)
                    .map_or(Continuation::Ends, |kind| {
                        Continuation::Continues(blank, kind)
                    });
            }
            blank = content + scan_nextline(&bytes[content..]);
        }
    }
    fn finish_html(&mut self, next: usize) -> Next {
        let last = &mut self.state.blocks.nodes[self.state.current];
        let bytes = self.source.as_bytes();
        // A block of kinds 1–5 takes the blank lines before its end condition, and where its item
        // ends it after them, the last is a blank line in that item still, which makes a list
        // loose there, as in cmark, whose HTML block keeps that the line it took last was blank
        // (#285). The block's first line is never blank.
        let blank = scan_blank_line(&bytes[last.start..last.end]).is_some();
        last.end = terminal_ending_start(bytes, last.end);
        let end = last.end;
        self.pop(next);
        self.state.blocks.nodes[self.state.current].body = Body::Html(end);
        // Only an item passes it on, as in cmark, which looks for it through the last children of
        // lists and items alone, so not in a block quote or footnote definition.
        let parent = *self.state.open.last().unwrap();
        if blank && matches!(self.state.blocks.nodes[parent].body, Body::Item(..)) {
            self.state.blank = true;
        }
        Next::Line(next)
    }
    fn heading(&mut self, start: usize, level: u8) -> usize {
        let bytes = self.source.as_bytes();
        let end = start + scan_nextline(&bytes[start..]);
        let mut content = start + usize::from(level);
        content += scan_whitespace_no_nl(&bytes[content..end]);
        let mut last = end;
        while last > content && matches!(bytes[last - 1], b' ' | b'\t' | b'\r' | b'\n') {
            last -= 1;
        }
        let mut closer = last;
        while closer > content && bytes[closer - 1] == b'#' {
            closer -= 1;
        }
        if closer == content || (closer < last && matches!(bytes[closer - 1], b' ' | b'\t')) {
            last = closer;
            while last > content && matches!(bytes[last - 1], b' ' | b'\t') {
                last -= 1;
            }
        }
        self.append(start, end, Body::Heading(level));
        self.push();
        self.fragment(content, last, 0);
        self.pop(end);
        end
    }
    /// Record that a clean document-level block closed on its own lines. Later lines are prepared as if the document began after it.
    fn settle(&mut self) {
        if let Some(recorder) = &mut self.state.recorder {
            recorder.outline.closed = recorder.clean && self.state.open.len() == 1;
        }
    }
    fn fenced(&mut self, start: usize, indent: usize, marker: u8, length: usize) -> Next {
        let bytes = self.source.as_bytes();
        let mut info = start + length;
        info += scan_whitespace_no_nl(&bytes[info..]);
        let at = info + scan_nextline(&bytes[info..]);
        // The info string is the rest of the line, trimmed of spaces and tabs at both edges.
        let mut info_end = info
            + bytes[info..at]
                .iter()
                .position(|byte| matches!(byte, b'\r' | b'\n'))
                .unwrap_or(at - info);
        while info_end > info && is_ascii_whitespace_no_nl(bytes[info_end - 1]) {
            info_end -= 1;
        }
        let code = self.state.blocks.codes.len();
        self.state.blocks.codes.push(Code {
            info: info..info_end,
            fence: Some(CodeFence {
                character: char::from(marker),
                length,
                indent,
            }),
            unclosed: true,
        });
        self.append(start, start, Body::Code(code));
        self.push();
        self.fenced_lines(code, indent, marker, length, at)
    }
    /// Continue the open fenced code block `code`, opened with `length` of `marker` after
    /// `indent` columns, with the lines from `at` until its closing fence.
    fn fenced_lines(
        &mut self,
        code: usize,
        indent: usize,
        marker: u8,
        length: usize,
        mut at: usize,
    ) -> Next {
        let bytes = self.source.as_bytes();
        loop {
            if at == bytes.len() {
                if self.partial {
                    return self.suspend(Resume::Fenced {
                        code,
                        indent,
                        marker,
                        length,
                        at,
                    });
                }
                self.pop(at);
                return Next::Line(at);
            }
            let mut line = LineStart::new(&bytes[at..]);
            if self.containers(&mut line) != self.state.open.len() {
                self.pop(at);
                return Next::Line(at);
            }
            line.scan_space(indent);
            let mut closer = line.clone();
            if !closer.scan_space(4usize.saturating_sub(indent)) {
                let close = at + closer.bytes_scanned();
                if let Some(length) = scan_closing_code_fence(&bytes[close..], marker, length) {
                    let end = close + length;
                    let next = end + scan_blank_line(&bytes[end..]).unwrap_or(0);
                    self.state.blocks.codes[code].unclosed = false;
                    self.pop(next);
                    self.settle();
                    return Next::Line(next);
                }
            }
            let content = at + line.bytes_scanned();
            let next = content + scan_nextline(&bytes[content..]);
            self.fragment(content, next, line.remaining_space());
            at = next;
        }
    }
    fn indented(&mut self, start: usize, spaces: usize) -> Next {
        let code = self.state.blocks.codes.len();
        self.state.blocks.codes.push(Code {
            info: start..start,
            fence: None,
            unclosed: false,
        });
        self.append(start, start, Body::Code(code));
        self.push();
        let bytes = self.source.as_bytes();
        self.state.blank = false;
        let next = start + scan_nextline(&bytes[start..]);
        // The first line is not blank, so every indented block has a content fragment.
        self.fragment(start, next, spaces);
        self.indented_lines(self.state.current, next, next)
    }
    /// Continue the open indented code block with the lines from `next` that continue it. Its
    /// last line that is not blank is the fragment `last_content`, which ends at `end`; the blank
    /// lines after it are left out of the block when no line follows them in it.
    fn indented_lines(&mut self, mut last_content: usize, mut end: usize, mut next: usize) -> Next {
        let bytes = self.source.as_bytes();
        let at = loop {
            if self.partial && next == bytes.len() {
                return self.suspend(Resume::Indented {
                    last_content,
                    end,
                    next,
                });
            }
            let mut line = LineStart::new(&bytes[next..]);
            if self.containers(&mut line) != self.state.open.len()
                || !(line.scan_space(4) || line.is_at_eol())
            {
                break next;
            }
            let at = next + line.bytes_scanned();
            if at == bytes.len() {
                break at;
            }
            self.state.blank = scan_blank_line(&bytes[at..]).is_some();
            next = at + scan_nextline(&bytes[at..]);
            self.fragment(at, next, line.remaining_space());
            if !self.state.blank {
                last_content = self.state.current;
                end = next;
            }
        };
        self.state.blocks.nodes[last_content].next = 0;
        self.pop(end);
        Next::Line(at)
    }
}

/// Shrink the capacity of `vector` to twice its length when it is more than four times that, so
/// that releasing delivered blocks gives back their room.
fn shrink<T>(vector: &mut Vec<T>) {
    if vector.capacity() > 4 * vector.len() {
        vector.shrink_to(2 * vector.len());
    }
}

/// Where the last line of `bytes`, which ends with a line ending, starts.
fn last_line(bytes: &[u8]) -> usize {
    let ending = if bytes.ends_with(b"\r\n") { 2 } else { 1 };
    memchr::memrchr2(b'\r', b'\n', &bytes[..bytes.len().saturating_sub(ending)])
        .map_or(0, |index| index + 1)
}

/// The extent of the frontmatter that `source` starts with, after a byte order mark, from its
/// opening fence through its closing fence, not counting the line ending after that.
pub(crate) fn frontmatter_extent(source: &str) -> Option<core::ops::Range<usize>> {
    let start = usize::from(source.starts_with('\u{feff}')) * 3;
    frontmatter::scan(source.as_bytes(), start).map(|(end, _)| start..end)
}

/// Whether `source`, which starts with `[` at the start of a paragraph and has no container
/// prefixes, starts with a definition.
pub(crate) fn starts_definition(source: &str) -> bool {
    definition_ends(source).is_some()
}

/// Where the `]` that ends the label of the definition that `source`, with no container
/// prefixes, starts is, and the marker that closes its title, where it has one, or `None` where
/// it starts none (`starts_definition`).
pub(crate) fn definition_ends(source: &str) -> Option<(usize, Option<usize>)> {
    definition::scan(source, core::iter::once((0..source.len(), 0)))
        .map(|definition| (definition.label_end, definition.title_end))
}

/// Where the `marker` that closes a definition's title that goes on at `source[from..]` is, where
/// one does and ends its line, as a definition's title ends (`definition_ends`).
pub(crate) fn definition_title_end(source: &str, from: usize, marker: u8) -> Option<usize> {
    definition::title_end(source, from, marker)
}

/// Whether `source`, a definition without a title on its first line and the lines of a block
/// after it, with no container prefixes, reads back as a definition with a title
/// from those lines.
pub(crate) fn definition_has_title(source: &str) -> bool {
    let lines = source.split_inclusive('\n').scan(0, |at, line| {
        let range = *at..*at + line.len();
        *at = range.end;
        Some((range, 0))
    });
    definition::scan(source, lines).is_some_and(|definition| definition.title.is_some())
}

/// Whether `bytes`, at the start of a line, starts a footnote definition, which can interrupt a
/// paragraph.
pub(crate) fn starts_footnote_definition(bytes: &[u8]) -> bool {
    footnote_prefix(bytes, 0).is_some()
}

/// Whether a link reference definition labelled `label` reads, written alone at a line's start,
/// as a footnote definition under `options`: its label starts with `^`, which only a definition
/// on a lazy line after another one has.
pub(crate) fn caret_definition_label(label: &str, options: &crate::ParseOptions) -> bool {
    options.footnote
        && label.starts_with('^')
        && starts_footnote_definition(alloc::format!("[{label}]:").as_bytes())
}

/// Whether `delimiter`, the content of a line after its indentation that starts with `|`, `-` or
/// `:` and is not a list item, is a delimiter row with as many cells as the row `header` on the
/// line before it, so that the two lines start a table. Neither includes its line ending.
fn table_start(header: &[u8], delimiter: &[u8]) -> bool {
    delimiter_columns(delimiter).is_some_and(|columns| {
        !lone_pipe(header) && table::Cells::new(header, 0..header.len()).count() == columns
    })
}

/// Whether the row `line`, without its line ending, is only a pipe after spaces and tabs, and
/// before spaces, tabs, line tabulations and form feeds,
/// which has no cell, so it is neither a head nor a row, as in cmark-gfm.
fn lone_pipe(line: &[u8]) -> bool {
    // After the pipe, a line tabulation or form feed is space too, as cmark-gfm takes
    // `[|] spacechar*` as a pipe, but not before it, where it starts a cell (#403).
    let mut content = &line[table::trim(line, 0..line.len())];
    while let [rest @ .., last] = content {
        if !table::delimiter_space(*last) {
            break;
        }
        content = rest;
    }
    content == b"|"
}

/// The number of columns of the table whose delimiter row `delimiter` would be, if its cells are
/// one's.
fn delimiter_columns(delimiter: &[u8]) -> Option<usize> {
    // A row of only hyphens is a setext underline, unless a line tabulation or form feed, which
    // no underline holds, stands among them.
    if !delimiter.contains(&b'|')
        && !delimiter.contains(&b':')
        && !delimiter.iter().any(|&byte| matches!(byte, 0x0b | 0x0c))
    {
        return None;
    }
    let mut columns = 0;
    for (_, content) in table::Cells::new(delimiter, 0..delimiter.len()) {
        table::alignment(&delimiter[content])?;
        columns += 1;
    }
    Some(columns)
}

/// Whether the line `delimiter`, without container prefixes, indentation or line ending, would be
/// a table's delimiter row under a header with as many cells, with the default options.
pub(crate) fn delimiter_row(delimiter: &[u8]) -> bool {
    matches!(delimiter.first(), Some(b'|' | b'-' | b':' | 0x0b | 0x0c))
        && LineStart::new(delimiter)
            .scan_list_marker_with_indent(0)
            .is_none()
        && delimiter_columns(delimiter).is_some()
}

/// Whether the line `delimiter` after the line `header`, both without container prefixes or line
/// endings, would make the two lines start a table, which can interrupt a paragraph.
pub(crate) fn starts_table(header: &str, delimiter: &str) -> bool {
    let delimiter = delimiter.as_bytes();
    matches!(delimiter.first(), Some(b'|' | b'-' | b':' | 0x0b | 0x0c))
        && LineStart::new(delimiter)
            .scan_list_marker_with_indent(0)
            .is_none()
        && table_start(header.as_bytes(), delimiter)
}

/// The alignments of the columns of the table whose delimiter row starts at `at` in `source`,
/// after its containers' markers, one for each of its cells.
pub(crate) fn table_alignments(source: &str, at: usize) -> alloc::boxed::Box<[AlignKind]> {
    let bytes = source.as_bytes();
    let end = terminal_ending_start(bytes, at + scan_nextline(&bytes[at..]));
    table::Cells::new(bytes, at..end)
        .map(|(_, content)| {
            table::alignment(&bytes[content]).expect("the delimiter row was recognized")
        })
        .collect()
}

/// Whether `bytes`, at the start of a block, would start an HTML block only because the rest
/// of its first line is blank (kind 7), so that a line ending written as a character reference
/// keeps it from starting one.
///
/// Namespaced tag names are recognized with `ParseOptions::html_tag_namespaces`.
pub(crate) fn complete_tag_starts_html_block(bytes: &[u8], options: &ParseOptions) -> bool {
    let namespaces = options.html_tag_namespaces;
    bytes.first() == Some(&b'<')
        && html::Html::start(bytes, namespaces, false).is_none()
        && html::Html::start(bytes, namespaces, true).is_some()
}

/// Whether `bytes`, at the start of a line where a block can start, starts an HTML block of any
/// kind, as the parser reads one there under `options`.
pub(crate) fn starts_html_block(bytes: &[u8], options: &ParseOptions) -> bool {
    bytes.first() == Some(&b'<')
        && html::Html::start(bytes, options.html_tag_namespaces, true).is_some()
}

/// Whether HTML at the start of a line interrupts a paragraph (kinds 1–6).
pub(crate) fn html_interrupts_paragraph(bytes: &[u8]) -> bool {
    bytes.first() == Some(&b'<') && html::Html::start(bytes, false, false).is_some()
}

/// What the writer and the checks of a value read from the value of an HTML block under some
/// options: how it starts and ends, and the columns its lines can start at.
#[derive(Clone, Copy)]
pub(crate) struct HtmlBlockShape {
    /// The kind whose end condition the block waits for at its end: its own, or, under
    /// `ParseOptions::html_block_blank_lines`, that of a block of kinds 1–5 that continues it.
    awaited: html::Html,
    /// Where the line that starts `awaited` starts in the value.
    awaited_at: usize,
    /// The kind its first line starts.
    kind: html::Html,
    /// Whether it waits for the end condition of kinds 1–5 that its last line does not hold, so
    /// that it takes every line after it in its container, blank or not, until one does.
    pub(crate) unclosed: bool,
    /// Whether it ends in an empty line whose line ending is not in it, which it took waiting
    /// for the end condition of kinds 1–5.
    pub(crate) ends_in_empty_line: bool,
    /// The content columns, by their remainder mod 4 as bits, at which the indentation of its
    /// first line is at most three columns wide, so that it starts an HTML block there rather
    /// than indented code: every column where that indentation is spaces alone, at most three,
    /// and only some where it holds a tab, which
    /// reaches the next multiple of four.
    pub(crate) residues: u8,
    /// The content columns, by their remainder mod 4 as bits, at which its other lines read as
    /// they do in it: where each line after blank lines that starts a block of kinds 1–5 is
    /// indented four columns or more, so that it continues the block (`continuing_html`).
    pub(crate) rest_residues: u8,
    /// Whether the lines read as one block at some columns, `read_html_block`.
    valid: bool,
}

impl HtmlBlockShape {
    /// The shape of an HTML block whose value is `value` under `options`, or `None` where its
    /// first line, after its indentation, starts no HTML block, which only a hand-built value
    /// does. Namespace prefixes start a block of kind 7 under `ParseOptions::html_tag_namespaces`.
    ///
    /// Its lines are read as the block parser reads them (`Builder::html`): a block of kinds
    /// 1–5 waits for the line that holds its end condition, which ends it, so no line before
    /// its last holds it, and one that no line closes takes every line to the end of its
    /// container, blank or not, so its last line may be blank. A block of kind 6 or 7 ends before
    /// a blank line, so it holds none, but under `ParseOptions::html_block_blank_lines`, which
    /// continues it over a run of blank lines before a line that starts HTML
    /// (`continuing_html`), so it never ends in one; one of kinds 1–5 that so continues it
    /// waits for the line that holds its end condition, and blank lines before it are its
    /// content.
    pub(crate) fn of(value: &str, options: &ParseOptions) -> Option<Self> {
        let bytes = value.as_bytes();
        let namespaces = options.html_tag_namespaces;
        let indent = bytes
            .iter()
            .take_while(|&&byte| matches!(byte, b' ' | b'\t'))
            .count();
        if bytes.get(indent) != Some(&b'<') {
            return None;
        }
        let kind = html::Html::start(&bytes[indent..], namespaces, true)?;
        let mut shape = Self {
            awaited: kind,
            awaited_at: 0,
            kind,
            unclosed: false,
            ends_in_empty_line: false,
            residues: columns(|column| indentation_width(&bytes[..indent], column) <= 3),
            rest_residues: 0b1111,
            valid: true,
        };
        let mut at = 0;
        let mut after_blank = false;
        let mut closed = false;
        for line in value.split('\n') {
            let blank = line.bytes().all(|byte| matches!(byte, b' ' | b'\t'));
            if at > 0 && shape.blank_terminated() {
                if blank {
                    // A blank line ends the block, unless the option continues it over the
                    // blank lines to a line that starts HTML.
                    shape.valid &= options.html_block_blank_lines;
                } else if after_blank {
                    let wide = |column| indentation_width(line.as_bytes(), column) >= 4;
                    match html_start(line.as_bytes(), namespaces) {
                        Some(continuing) if continuing.blank_terminated() => {}
                        Some(continuing) => {
                            // The block of kinds 1–5 continues it where it is indented four
                            // columns or more, and is waited for.
                            shape.rest_residues &= columns(wide);
                            shape.awaited = continuing;
                            shape.awaited_at = at;
                        }
                        None => shape.valid = false,
                    }
                }
            }
            // A line that holds the end condition of kinds 1–5 ends the block, unless the block
            // waited for continues one of kind 6 or 7, which goes on after it.
            closed = shape.awaited.closed(line.as_bytes());
            if closed && shape.awaited != kind {
                shape.awaited = kind;
                closed = false;
            }
            at += line.len() + 1;
            shape.valid &= !closed || at > value.len();
            after_blank = blank;
        }
        // A block of kind 6 or 7 never ends in a blank line, which ends it.
        let blank_terminated = shape.blank_terminated();
        shape.valid &= !(blank_terminated && after_blank);
        shape.unclosed = !blank_terminated && !closed;
        shape.ends_in_empty_line = !blank_terminated && value.ends_with('\n');
        Some(shape)
    }

    /// Whether its first line starts a block of kind 6 or 7, which such a block before it
    /// continues over a blank line under `ParseOptions::html_block_blank_lines`.
    pub(crate) fn starts_blank_terminated(self) -> bool {
        self.kind.blank_terminated()
    }

    /// Whether an HTML block of shape `next` after one of this shape in its container, with a
    /// blank line between, continues it under `options`, so that the parser never gives the two
    /// apart: under `ParseOptions::html_block_blank_lines`, one of kind 6 or 7 continues over blank
    /// lines to a line that starts one of kind 6 or 7 (`continuing_html`). The writer has no
    /// spelling of such a pair, and normalizing joins it (`Document::join_html_blocks`).
    pub(crate) fn continued_by(self, next: Self, options: &ParseOptions) -> bool {
        options.html_block_blank_lines && self.blank_terminated() && next.starts_blank_terminated()
    }

    /// Whether it ends only at a blank line: it is of kind 6 or 7, and no block of kinds 1–5
    /// that continues it is left open.
    pub(crate) fn blank_terminated(self) -> bool {
        self.awaited.blank_terminated()
    }

    /// The options under which a renderer, which has none, reads a value: those that read the
    /// most values as HTML blocks, with namespaced tag names, blank lines in blocks of kinds 6
    /// and 7.
    pub(crate) fn any_options() -> ParseOptions {
        ParseOptions {
            html_tag_namespaces: true,
            html_block_blank_lines: true,
            ..ParseOptions::default()
        }
    }

    /// Whether the block's first line starts an HTML block at content column `first`.
    pub(crate) fn first_fits(self, first: usize) -> bool {
        self.residues & 1 << (first % 4) != 0
    }

    /// Whether the block's other lines read as they do in it at content column `rest`, which,
    /// the residues being of their own, does not depend on where its first line starts.
    pub(crate) fn rest_fits(self, rest: usize) -> bool {
        self.rest_residues & 1 << (rest % 4) != 0
    }

    /// Whether the line after the block can start another block: it waits for no end condition
    /// that its last line does not hold, and is not of kind 6 or 7, which ends only at a blank
    /// line.
    pub(crate) fn ends_on_last_line(self) -> bool {
        !self.blank_terminated() && !self.unclosed
    }
}

/// The remainders mod 4, as bits, of the columns where `fits`.
fn columns(fits: impl Fn(usize) -> bool) -> u8 {
    (0..4).fold(0, |residues, column| {
        if fits(column) {
            residues | 1 << column
        } else {
            residues
        }
    })
}

/// The end condition that closes an HTML block whose value is `value`, when it is one of kinds
/// 1–5 that its last line does not close: `</pre>`, with the name of the tag it opens, for kind 1,
/// and `-->`, `?>`, `>` or `]]>` for kinds 2–5. Namespaces change only which tags start a block
/// of kind 7, which no line closes.
pub(crate) fn html_block_end(value: &str) -> Option<alloc::string::String> {
    let shape = HtmlBlockShape::of(value, &HtmlBlockShape::any_options())
        .expect("a document's HTML block starts one");
    if !shape.unclosed {
        return None;
    }
    let value = &value[shape.awaited_at..];
    Some(match shape.awaited {
        html::Html::Comment => "-->".into(),
        html::Html::Instruction => "?>".into(),
        html::Html::Declaration => ">".into(),
        html::Html::Cdata => "]]>".into(),
        _ => {
            let name = &value.trim_start_matches([' ', '\t'])[1..];
            let end = name
                .find(|character: char| !character.is_ascii_alphanumeric())
                .unwrap_or(name.len());
            alloc::format!("</{}>", &name[..end])
        }
    })
}

/// The width of the spaces and tabs that start `bytes` at column `column`, with a tab to the next
/// multiple of four.
pub(crate) fn indentation_width(bytes: &[u8], column: usize) -> usize {
    let mut width = 0;
    for &byte in bytes {
        match byte {
            b' ' => width += 1,
            b'\t' => width += 4 - (column + width) % 4,
            _ => break,
        }
    }
    width
}

/// Whether `value`, which holds no CR, is the value of one HTML block as the parser stores it.
///
/// It starts with the indentation the parser keeps before a block, from where its containers end,
/// which is at most three columns wide at some content column, as `HtmlBlockShape::residues`
/// says. HTML that starts a block follows, then the lines the block takes, with no line ending
/// after the last, as `HtmlBlockShape::of` reads them, which read as they do in it at some
/// content column (`HtmlBlockShape::rest_residues`). Without `options`, each of these is read as
/// some options read it, `HtmlBlockShape::any_options`.
pub(crate) fn html_block_value(value: &str, options: Option<&ParseOptions>) -> bool {
    let any;
    let options = if let Some(options) = options {
        options
    } else {
        any = HtmlBlockShape::any_options();
        &any
    };
    HtmlBlockShape::of(value, options)
        .is_some_and(|shape| shape.valid && shape.residues != 0 && shape.rest_residues != 0)
}

/// The kind of HTML block that `line`, which is not blank, from where its containers end,
/// starts after all its spaces and tabs, if any.
fn html_start(line: &[u8], namespaces: bool) -> Option<html::Html> {
    let text = line
        .iter()
        .position(|&byte| !matches!(byte, b' ' | b'\t'))
        .expect("the line is not blank");
    if line[text] != b'<' {
        return None;
    }
    html::Html::start(&line[text..], namespaces, true)
}

/// The kind of HTML block that `line`, which is not blank, from where its containers end, starts
/// when it continues an HTML block of kind 6 or 7 after blank lines under
/// `ParseOptions::html_block_blank_lines`, its indentation `wide` when it spans four columns or
/// more: after all its spaces and tabs, one of kind 6 or 7, or of kinds 1–5 where it is `wide`,
/// where it would otherwise be indented code. One of kinds 1–5 indented less starts a block of
/// its own, as in `CommonMark`, as after the line that closes it a line of text would continue
/// the block it continued.
fn continuing_html(line: &[u8], wide: bool, namespaces: bool) -> Option<html::Html> {
    html_start(line, namespaces).filter(|kind| kind.blank_terminated() || wide)
}

pub(crate) fn footnote_prefix(bytes: &[u8], start: usize) -> Option<(Range<usize>, usize)> {
    if !bytes[start..].starts_with(b"[^") {
        return None;
    }
    let begin = start + 2;
    let mut at = begin;
    // Counted as a label is, as it is stored (`label_byte_length`).
    let mut length = 0;
    while at < bytes.len() && length <= crate::util::constant::LINK_LABEL_LENGTH_LIMIT {
        match bytes[at] {
            b']' if at > begin && bytes.get(at + 1) == Some(&b':') => {
                return Some((begin..at, at + 2))
            }
            b']' | b'[' | b' ' | b'\t' | b'\r' | b'\n' => return None,
            b'\\' if matches!(bytes.get(at + 1), Some(b'[' | b']' | b'\\')) => {
                at += 1;
                length += 1;
            }
            _ => {}
        }
        length += crate::node_syntax::label_byte_length(bytes[at]);
        at += 1;
    }
    None
}

fn interrupts(options: &ParseOptions, bytes: &[u8], current_container: bool) -> bool {
    match bytes.first().copied() {
        None | Some(b'\r' | b'\n' | b'>') => true,
        Some(b'<') => html::Html::start(bytes, options.html_tag_namespaces, false).is_some(),
        Some(b'[') => options.footnote && footnote_prefix(bytes, 0).is_some(),
        Some(b'#') => scan_atx_heading(bytes).is_some(),
        Some(b'`' | b'~') => scan_code_fence(bytes).is_some(),
        Some(b'*' | b'_' | b'-') if scan_hrule(bytes).is_ok() => true,
        Some(b'*' | b'-' | b'+' | b'0'..=b'9') => list_interrupts(bytes, current_container),
        _ => false,
    }
}
// List lookahead needs an aligned line cursor; ordinary interruption dispatch does not need its stack frame.
#[inline(never)]
fn list_interrupts(bytes: &[u8], current_container: bool) -> bool {
    let mut line = LineStart::new(bytes);
    line.scan_list_marker_with_indent(0)
        .is_some_and(|(marker, number, _)| {
            !current_container
                || ((matches!(marker, b'*' | b'-' | b'+') || number == 1)
                    && scan_blank_line(&bytes[line.bytes_scanned()..]).is_none())
        })
}

/// Whether a line that continues a paragraph in the same containers, from its first byte other
/// than a space or tab, starts a block instead, as `paragraph` decides under `options`: a setext
/// underline, or a block that interrupts a paragraph. A line that continues
/// a `definition` counts any list item as interrupting it. The parser reads a definition from a
/// paragraph's text, where only a list item that may interrupt a paragraph does (#249), so this
/// is the stricter reading, which rejects a label that either would end. Indentation, which keeps
/// any of these from starting, is not counted here.
pub(crate) fn continuation_starts_block(
    bytes: &[u8],
    definition: bool,
    options: &ParseOptions,
) -> bool {
    (matches!(bytes.first(), Some(b'=' | b'-')) && scan_setext_heading(bytes).is_some())
        || interrupts(options, bytes, !definition)
}
