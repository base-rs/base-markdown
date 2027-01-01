// Released under the MIT License.
// Copyright, 2026-2027, by Samuel Williams.

//! One HTML writer for parser events and document traversal.
use crate::stream::{Class, Event, EventKind, StreamError, Tag, TagKind, Text};
use crate::util::{
    constant::{SAFE_PROTOCOL_HREF, SAFE_PROTOCOL_SRC},
    encode::{find_escape, write_escaped},
    sanitize_uri::{sanitize, write_sanitized},
};
use crate::{CompileOptions, LineEnding};
use alloc::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
    string::{String, ToString},
    vec::Vec,
};
use core::{
    borrow::Borrow,
    convert::TryFrom,
    fmt::{self, Write},
};

// Every u64, including the supported targets' usize counters, fits in 20 decimal digits.
fn decimal(mut value: u64, buffer: &mut [u8; 20]) -> &str {
    let mut start = buffer.len();
    loop {
        start -= 1;
        buffer[start] = b'0' + u8::try_from(value % 10).expect("a decimal digit fits in u8");
        value /= 10;
        if value == 0 {
            break;
        }
    }
    core::str::from_utf8(&buffer[start..]).expect("decimal digits are ASCII")
}

struct Frame {
    kind: TagKind,
    // What the container writes depends on: a paragraph's tightness, an ordered list, a heading
    // cell, an image's title, or, for an item, whether its closing tag needs a line break before
    // it, which each of its children that decides it sets as it starts, so the last decides.
    flag: bool,
    level: u8,
    end: usize,
    // The class of the container's first child, which decides what else the root can hold.
    first: Option<Class>,
}
struct HeadingCapture {
    output: String,
    text: String,
}
struct FootnoteCall {
    id: String,
    count: usize,
    definition: Option<usize>,
}
// A footnote call whose number waits on whether footnote definitions are rendered (#225): the
// innermost definition around it, by the order in which they start, or none for one outside
// them, while the output is held back. It writes its markup at the next placeholder in that
// definition's output or the output held back.
struct PendingCall {
    key: String,
    definition: Option<usize>,
}
// A footnote definition: its place among the notes once it ends, whether it is a copy, a later
// definition of its identifier, and whether it is rendered, as a call that counts binds it, and
// the calls in it, as places in the pending calls.
struct Definition {
    note: usize,
    copy: bool,
    rendered: bool,
    calls: Vec<usize>,
}
// What a footnote call in a footnote definition writes until it is counted. The renderer writes
// no NUL, as values hold none.
const PLACEHOLDER: &str = "\0";

/// The identifier of a called footnote, as the key of the index of calls.
///
/// A lookup by `&str` compares the key it looks for with the keys stored in the index through
/// [`Borrow`], so tests count those comparisons there (`COMPARED`).
#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct CallKey(String);

impl Borrow<str> for CallKey {
    fn borrow(&self) -> &str {
        #[cfg(test)]
        {
            let mut counting = COMPARED.lock().unwrap();
            counting.1 += usize::from(counting.0 == Some(std::thread::current().id()));
        }
        &self.0
    }
}

#[cfg(test)]
extern crate std;

/// The thread that a test counts on, while it counts, and the comparisons with stored keys that
/// lookups in indexes of footnote calls have made on that thread, which other tests running at
/// the same time do not change.
#[cfg(test)]
static COMPARED: std::sync::Mutex<(Option<std::thread::ThreadId>, usize)> =
    std::sync::Mutex::new((None, 0));

struct Capture {
    key: String,
    output: String,
    previous: Option<u8>,
}

/// Render semantic events directly into a caller-owned writer.
///
/// Parser output and [`crate::Document::events`] use exactly this renderer. The renderer retains nesting state and footnote bodies, never the full event stream. As only rendered footnote calls count (#225), and a footnote definition is rendered only where one binds it, the output after a footnote definition that holds calls and that no call has yet bound is held back, as a later call may bind it, and its calls then number footnotes before the calls after it: until a footnote definition ends when no such definition is left, or the document ends.
// The flags are independent states of one stream, not options.
#[allow(clippy::struct_excessive_bools)]
pub struct EventHtmlRenderer<'a, W> {
    output: &'a mut W,
    source: &'a str,
    options: &'a CompileOptions,
    line_ending: LineEnding,
    last: Option<u8>,
    // Whether the HTML block just written ends in an empty line, whose line ending the block's
    // final one, a separator where the parser gives one, follows.
    html_ending: bool,
    stack: Vec<Frame>,
    // How many frames of `stack` are links, in which a footnote call renders as its text, as a
    // link cannot hold another (contract 5.4). Counted only for events that are checked, as the
    // parser gives no call in a link.
    links: usize,
    images: usize,
    // The checkbox of the task item just opened, written at the start of its first paragraph.
    task: Option<bool>,
    // Whether a checkbox was just written, so that a space follows it before what the paragraph
    // holds, unless that is text that starts with a line ending, which follows it directly, as the
    // whitespace after the marker is task syntax, not text, which the renderer writes as one
    // space, as cmark-gfm does.
    checkbox_space: bool,
    // Whether the root is synthetic, around a subtree whose root it cannot hold.
    fragment: bool,
    // What the frames around a subtree rendered alone would have told of it, as its events start
    // below the synthetic root: for a subtree whose root is a paragraph, whether its parent is an
    // item of a tight list, and for one whose root is an item, whether its list is tight.
    fragment_tight: bool,
    image_titles: Vec<Text<'static>>,
    captures: Vec<Capture>,
    notes: Vec<(String, String)>,
    // The footnotes called, in the order of their first calls, which numbers them.
    calls: Vec<FootnoteCall>,
    // The position in `calls` of each identifier called.
    call_index: BTreeMap<CallKey, usize>,
    // Only the footnote calls that are rendered count (#225): those outside footnote definitions,
    // and those in a definition that is rendered, as a call that counts binds it; so none in a
    // copy, a later definition of its identifier, as the first of an identifier to end binds it,
    // nor in a definition that nothing calls, nor in an image's alternative text, which renders
    // only text. Footnotes are numbered by those calls in the order
    // of the stream. These are the footnote definitions started, in order, the open ones,
    // innermost last, the binding of each identifier defined, the identifiers called, and the
    // calls not yet counted, with how many definitions that have ended hold some of them and are
    // not yet known to be rendered. While there are such, the output is held back in a capture
    // under the others, `holding`, as a later call can render one, whose calls then come before
    // those after it; once there are none when a definition ends, and at the end of the
    // document, the calls are counted in order and the output written.
    definitions: Vec<Definition>,
    open_definitions: Vec<usize>,
    bindings: BTreeMap<String, usize>,
    called: BTreeSet<String>,
    pending: Vec<PendingCall>,
    waiting: usize,
    holding: bool,
    started: bool,
    ended: bool,
    heading: Option<HeadingCapture>,
    anchors: crate::headings::AnchorGenerator,
    // The open table: the alignments of its columns, borrowed for a fragment, its columns once
    // its first row, which defines them, has been rendered, the place of the next cell in its
    // row, and the cells that its rows so far lack of its columns, counting a row of no cells as
    // one, as it is written.
    alignments: Cow<'a, [crate::AlignKind]>,
    columns: Option<usize>,
    column: usize,
    padded: usize,
    // Whether the next node of the open table is its first part, whether the next node of that
    // part is its first row, which defines the table's columns, and whether the row being
    // rendered is that row. A separator before either is no part or row, so the table then
    // declares no columns.
    first_part: bool,
    first_row: bool,
    defining: bool,
    // Whether the cells being rendered are in a table head, and header cells.
    head: bool,
    // Whether a cell after the last column is being left out, with everything in it.
    skipping: bool,
}

impl<'a, W: Write> EventHtmlRenderer<'a, W> {
    /// Construct a renderer writing directly into `output`.
    pub fn new(source: &'a str, options: &'a CompileOptions, output: &'a mut W) -> Self {
        Self {
            output,
            source,
            options,
            line_ending: options.default_line_ending.clone(),
            last: None,
            html_ending: false,
            stack: Vec::new(),
            links: 0,
            images: 0,
            task: None,
            checkbox_space: false,
            fragment: false,
            fragment_tight: false,
            image_titles: Vec::new(),
            captures: Vec::new(),
            notes: Vec::new(),
            calls: Vec::new(),
            call_index: BTreeMap::new(),
            definitions: Vec::new(),
            open_definitions: Vec::new(),
            bindings: BTreeMap::new(),
            called: BTreeSet::new(),
            pending: Vec::new(),
            waiting: 0,
            holding: false,
            started: false,
            ended: false,
            heading: None,
            anchors: crate::headings::AnchorGenerator::default(),
            alignments: Cow::Borrowed(&[]),
            columns: None,
            column: 0,
            padded: 0,
            first_part: false,
            first_row: false,
            defining: false,
            head: false,
            skipping: false,
        }
    }

    // Paired mixed-document benchmarks justify inlining these small writes.
    #[allow(clippy::inline_always)]
    #[inline(always)]
    fn write(&mut self, value: &str) -> Result<(), StreamError> {
        if let Some(heading) = self.heading.as_mut() {
            heading.output.push_str(value);
        } else if let Some(capture) = self.captures.last_mut() {
            capture.output.push_str(value);
        } else {
            self.output.write_str(value)?;
        }
        if let Some(&byte) = value.as_bytes().last() {
            self.last = Some(byte);
        }
        Ok(())
    }

    fn escaped(&mut self, value: &str, encode: bool) -> Result<(), StreamError> {
        let index = if encode {
            find_escape(value.as_bytes())
        } else {
            value.len()
        };
        // Ordinary spans need only one write; select a destination for the replacement loop only when an escape is present.
        if index == value.len() {
            return self.write(value);
        }
        if let Some(heading) = self.heading.as_mut() {
            write_escaped(&mut heading.output, &mut self.last, value, index)
        } else if let Some(capture) = self.captures.last_mut() {
            write_escaped(&mut capture.output, &mut self.last, value, index)
        } else {
            write_escaped(self.output, &mut self.last, value, index)
        }
        .map_err(StreamError::Write)
    }

    fn newline(&mut self) -> Result<(), StreamError> {
        let value = self.line_ending.clone();
        self.write(value.as_str())
    }
    fn number(&mut self, value: u64) -> Result<(), StreamError> {
        self.write(decimal(value, &mut [0; 20]))
    }
    fn terminate(&mut self) -> Result<(), StreamError> {
        if !matches!(self.last, None | Some(b'\r' | b'\n')) {
            self.newline()?;
        }
        Ok(())
    }

    fn destination(&mut self, value: &str, image: bool) -> Result<(), StreamError> {
        let protocols =
            if self.options.allow_dangerous_protocol || (image && self.options.allow_any_img_src) {
                None
            } else if image {
                Some(SAFE_PROTOCOL_SRC.as_slice())
            } else {
                Some(SAFE_PROTOCOL_HREF.as_slice())
            };
        write_sanitized(value, protocols, |value| self.write(value))
    }

    fn start(&mut self, tag: &Tag<'_>, end: usize) -> Result<(), StreamError> {
        let kind = tag.kind();
        if kind == TagKind::Document {
            // A document inside another is a node that nothing holds, as `DocumentBuilder` and
            // `Document::append_child` reject it. One after the first ends is an event after the
            // end, which `render` rejects as unbalanced.
            if !self.stack.is_empty() {
                return Err(StreamError::InvalidNesting);
            }
            self.started = true;
        } else if self.stack.is_empty() {
            return Err(StreamError::Unbalanced);
        }
        let mut frame = Frame {
            kind,
            flag: false,
            level: 0,
            end,
            first: None,
        };
        // Tags inside image alternative text contribute only their text content. Alt text holds
        // only phrasing, so only phrasing tags check this.
        let tags = self.images == 0;
        match tag {
            Tag::Document { line_ending, .. } => {
                if let Some(value) = line_ending {
                    self.line_ending = value.clone();
                }
                // Frontmatter is a block before the root's first child. See `Tag::first_class`.
                frame.first = tag.first_class(None);
            }
            Tag::Paragraph => {
                let tight = self.tight();
                // A tight paragraph after another block of its item, other than a tight
                // paragraph, starts a line, as the parser's separator between them makes it do,
                // and as it reads back once written, where an edit leaves none.
                let after_block = self
                    .stack
                    .last()
                    .is_some_and(|item| item.kind == TagKind::Item && item.flag);
                frame.flag = tight;
                self.ends_item(true, tight);
                if !tight || after_block {
                    self.terminate()?;
                }
                if !tight {
                    self.write("<p>")?;
                }
                if let Some(checked) = self.task.take() {
                    self.write(match (self.options.task_list_item_checkable, checked) {
                        (false, false) => "<input type=\"checkbox\" disabled=\"\" />",
                        (false, true) => "<input type=\"checkbox\" disabled=\"\" checked=\"\" />",
                        (true, false) => "<input type=\"checkbox\" />",
                        (true, true) => "<input type=\"checkbox\" checked=\"\" />",
                    })?;
                    self.checkbox_space = true;
                }
            }
            Tag::Heading(level) => {
                frame.level = *level;
                self.ends_item(false, false);
                self.terminate()?;
                if self.options.heading_ids {
                    self.heading = Some(HeadingCapture {
                        output: String::new(),
                        text: String::new(),
                    });
                } else {
                    self.write(
                        ["<h1>", "<h2>", "<h3>", "<h4>", "<h5>", "<h6>"][usize::from(*level - 1)],
                    )?;
                }
            }
            Tag::BlockQuote => {
                self.ends_item(false, false);
                self.terminate()?;
                self.write("<blockquote>")?;
            }
            Tag::List { start, tight } => {
                frame.flag = start.is_some();
                frame.level = u8::from(*tight);
                self.ends_item(false, false);
                self.terminate()?;
                match start {
                    None => self.write("<ul>")?,
                    Some(1) => self.write("<ol>")?,
                    Some(start) => {
                        self.write("<ol start=\"")?;
                        self.number(u64::from(*start))?;
                        self.write("\">")?;
                    }
                }
            }
            Tag::Item { checked, .. } => {
                // Whether the item's list is tight, which makes its paragraphs tight.
                frame.level = match self.stack.last() {
                    Some(list) if list.kind == TagKind::List => list.level,
                    _ => u8::from(self.fragment_tight && self.stack.len() == 1),
                };
                self.terminate()?;
                self.write("<li>")?;
                self.task = *checked;
            }
            Tag::Emphasis => {
                if tags {
                    self.write("<em>")?;
                }
            }
            Tag::Strong => {
                if tags {
                    self.write("<strong>")?;
                }
            }
            Tag::Delete => {
                if tags {
                    self.write("<del>")?;
                }
            }
            // A stream carries resolved targets only: a reference by name leads nowhere without
            // the definitions of a document.
            Tag::Link(crate::stream::Target::Reference(_))
            | Tag::Image(crate::stream::Target::Reference(_)) => {
                return Err(StreamError::InvalidValue);
            }
            Tag::Link(target) => {
                let (destination, title) = target
                    .destination()
                    .expect("a reference by name is handled above");
                if tags {
                    self.write("<a href=\"")?;
                    self.destination(
                        destination
                            .resolve(self.source)
                            .expect("event values are source-valid"),
                        false,
                    )?;
                    if let Some(title) = title {
                        self.write("\" title=\"")?;
                        self.escaped(
                            title
                                .resolve(self.source)
                                .expect("event values are source-valid"),
                            true,
                        )?;
                    }
                    self.write("\">")?;
                }
            }
            Tag::Image(target) => {
                let (destination, title) = target
                    .destination()
                    .expect("a reference by name is handled above");
                frame.flag = tags;
                if tags {
                    self.write("<img src=\"")?;
                    self.destination(
                        destination
                            .resolve(self.source)
                            .expect("event values are source-valid"),
                        true,
                    )?;
                    self.write("\" alt=\"")?;
                }
                // The title belongs after alt. Retain its value until the image closes.
                if tags {
                    if let Some(title) = title {
                        frame.level = 1;
                        self.image_titles.push(title.borrowed().owned());
                    }
                }
                self.images += 1;
            }
            Tag::Table { alignments } => {
                self.ends_item(false, false);
                match &mut self.alignments {
                    Cow::Owned(owned) => {
                        owned.clear();
                        owned.extend_from_slice(alignments);
                    }
                    borrowed @ Cow::Borrowed(_) => *borrowed = Cow::Owned(alignments.to_vec()),
                }
                self.columns = None;
                self.padded = 0;
                self.first_part = true;
                self.first_row = false;
                self.terminate()?;
                self.write("<table>")?;
            }
            Tag::TableHead => {
                self.head = true;
                self.first_row = core::mem::take(&mut self.first_part);
                self.terminate()?;
                self.write("<thead>")?;
            }
            Tag::TableBody => {
                self.first_row = core::mem::take(&mut self.first_part);
                self.write("<tbody>")?;
            }
            Tag::TableRow => {
                self.column = 0;
                self.defining = core::mem::take(&mut self.first_row);
                self.terminate()?;
                self.write("<tr>")?;
            }
            Tag::TableCell => {
                let column = self.column;
                self.column += 1;
                // GFM leaves a cell after the last column out of the HTML, so everything in it
                // is written to a capture that is dropped, and calls no footnote.
                if self.columns.is_some_and(|columns| column >= columns) {
                    frame.level = 1;
                    self.skipping = true;
                    self.captures.push(Capture {
                        key: String::new(),
                        output: String::new(),
                        previous: self.last,
                    });
                    self.stack.push(frame);
                    return Ok(());
                }
                frame.flag = self.head;
                self.cell(self.head, self.alignment(column))?;
            }
            Tag::FootnoteDefinition { identifier, .. } => {
                let key = identifier
                    .resolve(self.source)
                    .expect("event values are source-valid")
                    .to_string();
                self.captures.push(Capture {
                    key,
                    output: String::new(),
                    previous: self.last,
                });
                self.last = None;
                self.open_definitions.push(self.definitions.len());
                self.definitions.push(Definition {
                    note: 0,
                    copy: false,
                    rendered: false,
                    calls: Vec::new(),
                });
            }
        }
        self.stack.push(frame);
        Ok(())
    }

    fn end(&mut self, kind: TagKind, end: usize) -> Result<(), StreamError> {
        let frame = self.stack.pop().ok_or(StreamError::Unbalanced)?;
        if frame.kind != kind {
            return Err(StreamError::Unbalanced);
        }
        if end < frame.end {
            return Err(StreamError::InvalidRange);
        }
        if kind == TagKind::Image {
            self.images -= 1;
            if frame.flag {
                if frame.level != 0 {
                    let title = self.image_titles.pop().unwrap();
                    self.write("\" title=\"")?;
                    self.escaped(
                        title
                            .resolve(self.source)
                            .expect("event values are source-valid"),
                        true,
                    )?;
                }
                self.write("\" />")?;
            }
            return Ok(());
        }
        if self.images != 0 {
            return Ok(());
        }
        match kind {
            TagKind::Document => {
                self.count_pending()?;
                self.footnotes()?;
                self.ended = true;
            }
            TagKind::Paragraph => {
                if !frame.flag {
                    self.write("</p>")?;
                }
            }
            TagKind::Heading => {
                if let Some(heading) = self.heading.take() {
                    let text = crate::util::line_ending::trim_terminal_ending(&heading.text);
                    let anchor = self.anchors.anchor_for(text);
                    self.write(
                        [
                            "<h1 id=\"",
                            "<h2 id=\"",
                            "<h3 id=\"",
                            "<h4 id=\"",
                            "<h5 id=\"",
                            "<h6 id=\"",
                        ][usize::from(frame.level - 1)],
                    )?;
                    self.escaped(&anchor, true)?;
                    self.write("\">")?;
                    self.write(&heading.output)?;
                }
                self.write(
                    ["</h1>", "</h2>", "</h3>", "</h4>", "</h5>", "</h6>"]
                        [usize::from(frame.level - 1)],
                )?;
            }
            TagKind::BlockQuote => {
                self.terminate()?;
                self.write("</blockquote>")?;
            }
            TagKind::List => {
                self.newline()?;
                self.write(if frame.flag { "</ol>" } else { "</ul>" })?;
            }
            TagKind::Item => {
                if frame.flag {
                    self.terminate()?;
                }
                self.write("</li>")?;
            }
            TagKind::Emphasis => self.write("</em>")?,
            TagKind::Strong => self.write("</strong>")?,
            TagKind::Delete => self.write("</del>")?,
            TagKind::Link => self.write("</a>")?,
            TagKind::Table => {
                self.columns = None;
                self.first_part = false;
                self.first_row = false;
                // The table's start made its alignments owned, which this keeps for the next.
                self.alignments.to_mut().clear();
                self.terminate()?;
                self.write("</table>")?;
            }
            TagKind::TableHead => {
                self.head = false;
                self.terminate()?;
                self.write("</thead>")?;
            }
            TagKind::TableBody => {
                self.terminate()?;
                self.write("</tbody>")?;
            }
            TagKind::TableRow => {
                // The table's first row defines its columns, at least one, as a row of no cells
                // is written with one. GFM gives every other row an empty cell for each column it
                // lacks, aligned as the column.
                let cells = self.column.max(1);
                let columns = if core::mem::take(&mut self.defining) {
                    self.columns = Some(cells);
                    Some(cells)
                } else {
                    self.columns
                };
                if let Some(columns) = columns {
                    // SECURITY: A built table of `n` columns and `n` rows of no cells would give
                    // HTML quadratic in its size, so once its rows before this one lack more cells
                    // than the parser lets a table's rows lack, the bound that ends a parsed table
                    // there (`PADDED_CELL_COUNT_LIMIT`), a row gets only the one cell that a row of
                    // none is written with. A parsed table has no row after that, so its HTML is
                    // the same.
                    let end = if self.padded <= crate::block_parser::PADDED_CELL_COUNT_LIMIT {
                        columns
                    } else {
                        1
                    };
                    for column in self.column..end {
                        self.cell(self.head, self.alignment(column))?;
                        self.write(if self.head { "</th>" } else { "</td>" })?;
                    }
                    self.padded += columns.saturating_sub(cells);
                }
                self.terminate()?;
                self.write("</tr>")?;
            }
            TagKind::TableCell if frame.level != 0 => {
                let capture = self
                    .captures
                    .pop()
                    .expect("a skipped cell captures its output");
                self.last = capture.previous;
                self.skipping = false;
            }
            TagKind::TableCell => self.write(if frame.flag { "</th>" } else { "</td>" })?,
            TagKind::FootnoteDefinition => {
                let capture = self.captures.pop().unwrap();
                self.last = capture.previous;
                let definition = self
                    .open_definitions
                    .pop()
                    .expect("a footnote definition is open");
                let copy = self.bindings.contains_key(&capture.key);
                let entry = &mut self.definitions[definition];
                entry.note = self.notes.len();
                entry.copy = copy;
                if !copy {
                    if !entry.calls.is_empty() {
                        self.waiting += 1;
                    }
                    self.bindings.insert(capture.key.clone(), definition);
                    if self.called.contains(&capture.key) {
                        self.render_definition(definition);
                    }
                }
                self.notes.push((capture.key, capture.output));
                if self.open_definitions.is_empty() {
                    self.settle()?;
                }
            }
            TagKind::Image => {
                unreachable!("images were handled before suppressing tags in alt text")
            }
        }
        Ok(())
    }

    /// Pull an entire event source into the output writer.
    ///
    /// # Errors
    /// Propagates parse, source-range, malformed-stream, and output errors.
    pub fn render<'e>(
        &mut self,
        events: impl IntoIterator<Item = Result<Event<'e>, StreamError>>,
    ) -> Result<(), StreamError> {
        self.render_inner::<true>(events)
    }

    /// Internal parser rendering uses the producer's range and tag invariants.
    /// Keep arbitrary public event sources on the checked path above.
    /// The parser prepares its blocks in the arrays of `blocks`, and leaves them there.
    pub(crate) fn render_markdown(
        &mut self,
        options: &crate::ParseOptions,
        blocks: &mut crate::block_parser::Blocks,
    ) -> Result<(), StreamError> {
        // The renderer never reads labels, so the parser need not build them.
        let events = crate::EventParser::reusing(self.source, options, blocks).skip_labels();
        self.render_inner::<false>(events)
    }

    fn render_inner<'e, const CHECK: bool>(
        &mut self,
        events: impl IntoIterator<Item = Result<Event<'e>, StreamError>>,
    ) -> Result<(), StreamError> {
        for event in events {
            self.event_ref::<CHECK>(&event?)?;
        }
        if !self.started || !self.ended || !self.stack.is_empty() {
            return Err(StreamError::Unbalanced);
        }
        Ok(())
    }

    /// Consume one event without retaining it.
    ///
    /// # Errors
    /// Propagates invalid source ranges, malformed streams, and writer errors. Rejects invalid
    /// values with [`StreamError::InvalidValue`], including a reference by name,
    /// [`Target::Reference`][crate::stream::Target::Reference], as a stream carries resolved
    /// targets only.
    // Consume the public event while borrowing it through internal helpers to avoid copies.
    #[allow(clippy::needless_pass_by_value)]
    pub fn event(&mut self, event: Event<'_>) -> Result<(), StreamError> {
        self.event_ref::<true>(&event)
    }

    // Paired mixed-document benchmarks justify inlining this event boundary.
    #[allow(clippy::inline_always)]
    #[inline(always)]
    fn event_ref<const CHECK: bool>(&mut self, event: &Event<'_>) -> Result<(), StreamError> {
        if self.ended {
            return Err(StreamError::Unbalanced);
        }
        if CHECK {
            event.validate(Some(self.source), None)?;
            self.check_nesting(&event.kind)?;
        }
        // A task item's checkbox waits for its paragraph, its first block, past separators.
        if self.task.is_some()
            && !matches!(
                event.kind,
                EventKind::Start(Tag::Paragraph { .. }) | EventKind::Separator { .. }
            )
        {
            self.task = None;
        }
        if core::mem::take(&mut self.checkbox_space)
            && !matches!(&event.kind, EventKind::Text(value)
                if value.starts_with_line_ending(self.source))
        {
            self.write(" ")?;
        }
        if let Some(heading) = &mut self.heading {
            crate::headings::append_text::<true>(
                &event.kind,
                self.source,
                self.links != 0,
                &mut heading.text,
            );
        }
        if core::mem::take(&mut self.html_ending)
            && !matches!(
                event.kind,
                EventKind::Separator {
                    conditional: false,
                    ..
                }
            )
        {
            self.newline()?;
        }
        match &event.kind {
            EventKind::Start(tag) => self.start(tag, event.span.end),
            EventKind::End(kind) => self.end(*kind, event.span.end),
            kind => {
                if self.stack.is_empty() {
                    return Err(StreamError::Unbalanced);
                }
                match kind {
                    EventKind::Text(value) => {
                        let value = value
                            .resolve(self.source)
                            .expect("event values are source-valid");
                        if self.images != 0 && value.contains('\n') {
                            // A line ending in an image's alternative text is a space in the
                            // attribute, as in cmark-gfm, whether the source wrote it as one or
                            // as a character reference, as alternative text is one line of
                            // description; so is a hard break (#528).
                            for (index, line) in value.split('\n').enumerate() {
                                if index != 0 {
                                    self.write(" ")?;
                                }
                                self.escaped(line, true)?;
                            }
                            Ok(())
                        } else {
                            self.escaped(value, true)
                        }
                    }
                    EventKind::Separator { value, conditional } => {
                        // A separator first in a table or its first part leaves it no first
                        // part or row, so the table declares no columns.
                        self.first_part = false;
                        self.first_row = false;
                        if *conditional {
                            self.terminate()
                        } else {
                            self.escaped(
                                value
                                    .resolve(self.source)
                                    .expect("event values are source-valid"),
                                true,
                            )
                        }
                    }
                    // A hard break holds its line ending ([`EventKind::HardBreak`]).
                    EventKind::HardBreak => {
                        self.write(if self.images == 0 { "<br />\n" } else { " " })
                    }
                    EventKind::Rule => {
                        self.ends_item(false, false);
                        self.terminate()?;
                        self.write("<hr />")
                    }
                    EventKind::Code { value, language } => {
                        if self.images == 0 {
                            if let Some(language) = language {
                                self.write("<code class=\"language-")?;
                                self.escaped(
                                    language
                                        .resolve(self.source)
                                        .expect("event values are source-valid"),
                                    true,
                                )?;
                                self.write("\">")?;
                            } else {
                                self.write("<code>")?;
                            }
                        }
                        self.escaped(
                            value
                                .resolve(self.source)
                                .expect("event values are source-valid"),
                            true,
                        )?;
                        if self.images == 0 {
                            self.write("</code>")?;
                        }
                        Ok(())
                    }
                    EventKind::CodeBlock {
                        value,
                        info,
                        unclosed,
                        ..
                    } => {
                        self.ends_item(false, false);
                        self.terminate()?;
                        let language = info.as_ref().and_then(|info| {
                            crate::stream::code_language(
                                info.resolve(self.source)
                                    .expect("event values are source-valid"),
                            )
                        });
                        if let Some(language) = language {
                            self.write("<pre><code class=\"language-")?;
                            self.escaped(language, true)?;
                            self.write("\">")?;
                        } else {
                            self.write("<pre><code>")?;
                        }
                        let value = value
                            .resolve(self.source)
                            .expect("event values are source-valid");
                        self.escaped(value, true)?;
                        if !value.is_empty() {
                            self.terminate()?;
                        }
                        self.write("</code></pre>")?;
                        if *unclosed {
                            self.terminate()?;
                        }
                        Ok(())
                    }
                    EventKind::Html { value, block } => {
                        if *block {
                            self.ends_item(false, false);
                            self.terminate()?;
                        }
                        let value = value
                            .resolve(self.source)
                            .expect("event values are source-valid");
                        // An empty line that a block of kinds 1–5 ends in, as any options read it.
                        self.html_ending = *block
                            && crate::block_parser::HtmlBlockShape::of(
                                value,
                                &crate::block_parser::HtmlBlockShape::any_options(),
                            )
                            .is_some_and(|shape| shape.ends_in_empty_line);
                        // SECURITY: An image's alternative text is plain text in an attribute,
                        // so HTML in it is escaped whatever the HTML options, as in cmark-gfm:
                        // written as it is, its quote would end the attribute (#483).
                        if self.images != 0 {
                            self.escaped(value, true)
                        } else if self.options.allow_dangerous_html && self.options.tagfilter {
                            crate::util::tagfilter::write_filtered(value, |part| {
                                self.escaped(part, false)
                            })
                        } else {
                            self.escaped(value, !self.options.allow_dangerous_html)
                        }
                    }
                    EventKind::Definition { .. } => Ok(()),
                    // A call in a link renders as the text of the call, as one that nothing binds
                    // does, and counts for nothing, as a link cannot hold the link it renders.
                    EventKind::FootnoteReference { identifier, label } if self.links != 0 => {
                        let label = label.as_ref().unwrap_or(identifier);
                        let text = crate::bindings::unbound_footnote_text(
                            label
                                .resolve(self.source)
                                .expect("event values are source-valid"),
                        );
                        self.escaped(&text, true)
                    }
                    EventKind::FootnoteReference { identifier, .. } => self.footnote_call(
                        identifier
                            .resolve(self.source)
                            .expect("event values are source-valid"),
                    ),
                    EventKind::Start(_) | EventKind::End(_) => {
                        unreachable!("containers were handled above")
                    }
                }
            }
        }
    }

    // Whether a paragraph that starts in the open container is tight: when that is an item of a
    // tight list, or, for the root of a subtree rendered alone, when its parent is.
    fn tight(&self) -> bool {
        match self.stack.last() {
            Some(item) if item.kind == TagKind::Item => item.level != 0,
            _ => self.fragment_tight && self.stack.len() == 1,
        }
    }

    // Record that a block starts in the open container, when that is an item, as the item's last
    // child so far that decides how it ends: its closing tag needs a line break before it unless
    // that child is a `paragraph` that is `tight`, as an item of a tight list makes it, which
    // renders without `<p>`, so the item's text ends on the line of its closing tag. Each block
    // that an item holds calls this when it starts but separators, definitions and footnote
    // definitions, which write nothing after the item's last line.
    #[inline]
    fn ends_item(&mut self, paragraph: bool, tight: bool) {
        if let Some(frame) = self
            .stack
            .last_mut()
            .filter(|frame| frame.kind == TagKind::Item)
        {
            frame.flag = !(paragraph && tight);
        }
    }

    // Check a node against the one content model: its parent must hold it. Balance is checked
    // where tags open and close.
    fn check_nesting(&mut self, kind: &EventKind<'_>) -> Result<(), StreamError> {
        match kind {
            EventKind::End(kind) => {
                if *kind == TagKind::Link
                    && self.stack.last().is_some_and(|frame| frame.kind == *kind)
                {
                    self.links -= 1;
                }
                return Ok(());
            }
            EventKind::Start(Tag::Document { .. }) => return Ok(()),
            EventKind::Start(Tag::Link(_)) => self.links += 1,
            _ => {}
        }
        let fragment = self.fragment && self.stack.len() == 1;
        let Some(frame) = self.stack.last_mut() else {
            return Ok(());
        };
        let class = kind.class();
        if !fragment && !frame.kind.holds(class, frame.first) {
            return Err(StreamError::InvalidNesting);
        }
        frame.first.get_or_insert(class);
        Ok(())
    }

    fn prefix(&mut self) -> Result<(), StreamError> {
        self.escaped(
            self.options
                .footnote_clobber_prefix
                .as_deref()
                .unwrap_or("user-content-"),
            true,
        )
    }

    // The alignment of the open table's column `column`, which is unaligned when the table has no
    // alignment for it.
    fn alignment(&self, column: usize) -> crate::AlignKind {
        self.alignments
            .get(column)
            .copied()
            .unwrap_or(crate::AlignKind::None)
    }

    // Open a table cell, a header cell when `header`.
    fn cell(&mut self, header: bool, alignment: crate::AlignKind) -> Result<(), StreamError> {
        self.terminate()?;
        self.write(match (header, alignment) {
            (true, crate::AlignKind::Left) => "<th align=\"left\">",
            (true, crate::AlignKind::Right) => "<th align=\"right\">",
            (true, crate::AlignKind::Center) => "<th align=\"center\">",
            (true, crate::AlignKind::None) => "<th>",
            (false, crate::AlignKind::Left) => "<td align=\"left\">",
            (false, crate::AlignKind::Right) => "<td align=\"right\">",
            (false, crate::AlignKind::Center) => "<td align=\"center\">",
            (false, crate::AlignKind::None) => "<td>",
        })
    }

    fn footnote_call(&mut self, key: &str) -> Result<(), StreamError> {
        // A call in a cell that HTML leaves out, or in an image's alt text, which holds only
        // text, is not rendered, so it counts for nothing: it numbers no footnote, has no back
        // reference and renders no definition.
        if self.skipping || self.images != 0 {
            return Ok(());
        }
        let definition = self.open_definitions.last().copied();
        if definition.is_some() || self.holding {
            if let Some(definition) = definition {
                self.definitions[definition].calls.push(self.pending.len());
            }
            self.pending.push(PendingCall {
                key: key.to_string(),
                definition,
            });
            self.write(PLACEHOLDER)
                .expect("a capture takes every write while calls wait");
            // The output stays held back until a footnote definition ends, or the document does,
            // as a heading's own output, where this may be, is not yet in it.
            if definition.is_none() {
                self.call_counts(key);
            }
            return Ok(());
        }
        self.call_counts(key);
        let (index, count) = self.count_call(key);
        // Temporarily move the cached ID out so writes can borrow the renderer. Restore it even when the caller's writer fails.
        let call = &mut self.calls[index];
        let safe = core::mem::take(&mut call.id);
        let result = self.write_footnote_call(&safe, index + 1, count);
        self.calls[index].id = safe;
        result
    }

    // Count a call of `key`, and give its footnote's place in `calls` and how many calls it has
    // had.
    fn count_call(&mut self, key: &str) -> (usize, usize) {
        let index = if let Some(&index) = self.call_index.get(key) {
            index
        } else {
            let index = self.calls.len();
            self.calls.push(FootnoteCall {
                id: sanitize(&key.to_lowercase()),
                count: 0,
                definition: None,
            });
            self.call_index.insert(CallKey(key.into()), index);
            index
        };
        let call = &mut self.calls[index];
        call.count += 1;
        (index, call.count)
    }

    // Record that a call of `key` counts, which renders its binding, if it has ended, and in
    // turn what the calls in that binding bind.
    fn call_counts(&mut self, key: &str) {
        if !self.called.insert(key.to_string()) {
            return;
        }
        if let Some(&definition) = self.bindings.get(key) {
            self.render_definition(definition);
        }
    }

    // Render the footnote definition `definition`, which binds its identifier, so that the calls
    // in it count, once each, as a definition is rendered once.
    fn render_definition(&mut self, definition: usize) {
        let mut rendering = Vec::from([definition]);
        // Each is rendered once, as an identifier is called once, and has one binding.
        while let Some(definition) = rendering.pop() {
            let entry = &mut self.definitions[definition];
            debug_assert!(!entry.rendered, "a definition is rendered once");
            entry.rendered = true;
            if !entry.calls.is_empty() {
                self.waiting -= 1;
            }
            for index in 0..self.definitions[definition].calls.len() {
                let key = &self.pending[self.definitions[definition].calls[index]].key;
                if self.called.insert(key.clone()) {
                    rendering.extend(self.bindings.get(key));
                }
            }
        }
    }

    // Once no footnote definition is open, hold the output back while one that has ended holds
    // calls and is not yet known to be rendered, and otherwise count the calls waiting.
    fn settle(&mut self) -> Result<(), StreamError> {
        if self.waiting == 0 {
            return self.count_pending();
        }
        if !self.holding {
            // No definition is open, so no capture is either.
            self.holding = true;
            self.captures.push(Capture {
                key: String::new(),
                output: String::new(),
                previous: self.last,
            });
        }
        Ok(())
    }

    // Count the calls waiting, in order, but those in a footnote definition that is a copy or is
    // not rendered, write each in place of its placeholder, in its definition's output or the
    // output held back, and write what was held back.
    fn count_pending(&mut self) -> Result<(), StreamError> {
        // Where each call is written: the output held back, as `None`, or a definition's note.
        let mut written: Vec<(Option<usize>, String)> = Vec::new();
        let last = self.last;
        for pending in core::mem::take(&mut self.pending) {
            let note = match pending.definition {
                Some(definition) => {
                    let definition = &self.definitions[definition];
                    if definition.copy || !definition.rendered {
                        continue;
                    }
                    Some(definition.note)
                }
                None => None,
            };
            let (index, count) = self.count_call(&pending.key);
            // The markup is written to a capture of its own, above any other.
            self.captures.push(Capture {
                key: String::new(),
                output: String::new(),
                previous: None,
            });
            let safe = core::mem::take(&mut self.calls[index].id);
            self.write_footnote_call(&safe, index + 1, count)
                .expect("a capture takes every write");
            self.calls[index].id = safe;
            let markup = self.captures.pop().expect("pushed above").output;
            written.push((note, markup));
        }
        self.last = last;
        self.waiting = 0;
        // Each place's calls are in order, so its placeholders are filled in order.
        written.sort_by_key(|&(note, _)| note);
        let mut written = written.into_iter().peekable();
        let mut held = if self.holding {
            self.holding = false;
            Some(self.captures.pop().expect("the output held back").output)
        } else {
            None
        };
        while let Some((note, first)) = written.next() {
            let output = match note {
                Some(note) => core::mem::take(&mut self.notes[note].1),
                None => held
                    .take()
                    .expect("a call outside definitions waits while held"),
            };
            let mut filled = String::with_capacity(output.len());
            let mut parts = output.split(PLACEHOLDER);
            filled.push_str(parts.next().unwrap_or_default());
            let mut markup = Some(first);
            for part in parts {
                filled.push_str(&markup.take().expect("each placeholder has its call"));
                filled.push_str(part);
                markup = written
                    .next_if(|&(at, _)| at == note)
                    .map(|(_, markup)| markup);
            }
            debug_assert!(markup.is_none(), "each call has its placeholder");
            match note {
                Some(note) => self.notes[note].1 = filled,
                None => held = Some(filled),
            }
        }
        // The placeholders of definitions that are not rendered stay, as nothing of them is
        // written.
        if let Some(held) = held {
            self.output.write_str(&held)?;
        }
        Ok(())
    }

    fn write_footnote_call(
        &mut self,
        safe: &str,
        number: usize,
        count: usize,
    ) -> Result<(), StreamError> {
        self.write("<sup><a href=\"#")?;
        self.prefix()?;
        self.write("fn-")?;
        self.write(safe)?;
        self.write("\" id=\"")?;
        self.prefix()?;
        self.write("fnref-")?;
        self.write(safe)?;
        if count > 1 {
            self.write("-")?;
            self.number(count as u64)?;
        }
        self.write("\" data-footnote-ref=\"\" aria-describedby=\"footnote-label\">")?;
        self.number(number as u64)?;
        self.write("</a></sup>")
    }

    fn backreferences(&mut self, key: &str, count: usize) -> Result<(), StreamError> {
        for reference in 1..=count {
            if reference != 1 {
                self.write(" ")?;
            }
            let mut buffer = [0; 20];
            let number = (reference > 1).then(|| decimal(reference as u64, &mut buffer));
            self.write("<a href=\"#")?;
            self.prefix()?;
            self.write("fnref-")?;
            self.write(key)?;
            if let Some(number) = number {
                self.write("-")?;
                self.write(number)?;
            }
            self.write("\" data-footnote-backref=\"\" aria-label=\"")?;
            self.escaped(
                self.options
                    .footnote_back_label
                    .as_deref()
                    .unwrap_or("Back to content"),
                true,
            )?;
            self.write("\" class=\"data-footnote-backref\">↩")?;
            if let Some(number) = number {
                self.write("<sup>")?;
                self.write(number)?;
                self.write("</sup>")?;
            }
            self.write("</a>")?;
        }
        Ok(())
    }

    fn footnotes(&mut self) -> Result<(), StreamError> {
        if self.calls.is_empty() {
            return Ok(());
        }
        self.terminate()?;
        self.write("<section data-footnotes=\"\" class=\"footnotes\"><")?;
        // A name that `HtmlTagName` checked, which needs no escaping.
        let tag = self
            .options
            .footnote_label_tag_name
            .as_ref()
            .map_or("h2", crate::HtmlTagName::as_str);
        self.write(tag)?;
        self.write(" id=\"footnote-label\" ")?;
        self.write(
            self.options
                .footnote_label_attributes
                .as_deref()
                .unwrap_or("class=\"sr-only\""),
        )?;
        self.write(">")?;
        self.escaped(
            self.options
                .footnote_label
                .as_deref()
                .unwrap_or("Footnotes"),
            true,
        )?;
        self.write("</")?;
        self.write(tag)?;
        self.write(">")?;
        self.newline()?;
        self.write("<ol>")?;
        // Match definitions to called labels in completion order. Unused labels need no index storage, and the first matching body wins.
        let mut remaining = self.calls.len();
        for (index, (key, _)) in self.notes.iter().enumerate() {
            if let Some(&call) = self.call_index.get(key.as_str()) {
                if self.calls[call].definition.is_none() {
                    self.calls[call].definition = Some(index);
                    remaining -= 1;
                    if remaining == 0 {
                        break;
                    }
                }
            }
        }
        for index in 0..self.calls.len() {
            let call = &self.calls[index];
            let note = call.definition.ok_or(StreamError::Unbalanced)?;
            let count = call.count;
            let safe = core::mem::take(&mut self.calls[index].id);
            let value = core::mem::take(&mut self.notes[note].1);
            self.newline()?;
            self.write("<li id=\"")?;
            self.prefix()?;
            self.write("fn-")?;
            self.write(&safe)?;
            self.write("\">")?;
            self.newline()?;
            let trimmed = value.trim_end_matches(['\r', '\n']);
            if let Some(before) = trimmed.strip_suffix("</p>") {
                self.write(before)?;
                self.write(" ")?;
                self.backreferences(&safe, count)?;
                self.write(&value[before.len()..])?;
            } else {
                self.write(&value)?;
                self.terminate()?;
                self.backreferences(&safe, count)?;
            }
            self.terminate()?;
            self.write("</li>")?;
        }
        self.newline()?;
        self.write("</ol>")?;
        self.newline()?;
        self.write("</section>")?;
        self.newline()
    }
}

/// Render events with the shared HTML writer.
///
/// A stream carries resolved targets only, as a parser's and a document's events do: a link or
/// image whose target is a [`Target::Reference`][crate::stream::Target::Reference] by name is
/// rejected. A footnote call is rendered from the stream alone, so one that no footnote definition
/// in the stream calls fails the render with [`StreamError::Unbalanced`], while a tree built from
/// such a stream, with [`DocumentBuilder`][crate::DocumentBuilder], keeps the call and renders it
/// as the text it reads back as, as it does any unbound call, which its commit makes it (contract
/// 2.5).
///
/// # Errors
/// Returns parser, malformed-stream, invalid-range, or output errors, and
/// [`StreamError::InvalidValue`] for a reference by name.
pub fn render_events<'a>(
    source: &str,
    events: impl IntoIterator<Item = Result<Event<'a>, StreamError>>,
    options: &CompileOptions,
    output: &mut impl fmt::Write,
) -> Result<(), StreamError> {
    EventHtmlRenderer::new(source, options, output).render(events)
}

/// Render a subtree's events inside a synthetic root, which does not check that it can hold the
/// subtree's root, as a subtree can be any node, such as a list item or a table row. `table` is
/// what the table around a subtree in one renders its cells by, and `tight` whether the
/// subtree's root, a paragraph, is in an item of a tight list, or, an item, is in a tight list,
/// as the events around it would have told.
pub(crate) fn render_fragment<'a>(
    source: &'a str,
    events: impl IntoIterator<Item = Result<Event<'a>, StreamError>>,
    options: &'a CompileOptions,
    output: &mut impl fmt::Write,
    table: FragmentTable<'a>,
    tight: bool,
) -> Result<(), StreamError> {
    let mut renderer = EventHtmlRenderer::new(source, options, output);
    renderer.fragment = true;
    renderer.fragment_tight = tight;
    renderer.alignments = Cow::Borrowed(table.alignments);
    renderer.columns = table.columns;
    renderer.head = table.head;
    renderer.first_part = table.first_part;
    renderer.first_row = table.first_row;
    renderer.render(events)
}

/// What a fragment whose root is in a table renders its cells by: the alignments of the table's
/// columns, its columns, unless the fragment holds the table's first row, which defines them,
/// whether it is the table's first part or that row, and whether its cells are header cells.
#[derive(Clone, Copy, Default)]
pub(crate) struct FragmentTable<'a> {
    pub alignments: &'a [crate::AlignKind],
    pub columns: Option<usize>,
    pub head: bool,
    pub first_part: bool,
    pub first_row: bool,
}

#[cfg(test)]
mod tests {
    use super::std::thread;
    use super::EventHtmlRenderer;
    use crate::stream::{Event, EventKind, Tag, Text};
    use crate::CompileOptions;
    use alloc::string::String;
    use core::fmt::{self, Write};

    #[test]
    fn decimal_formats_zero_boundaries_and_full_width_values() {
        let mut buffer = [0; 20];
        for value in [0, 1, 9, 10, 99, 100, u64::from(u32::MAX), u64::MAX] {
            assert_eq!(
                super::decimal(value, &mut buffer),
                alloc::format!("{value}")
            );
        }
        for exponent in 1..=19 {
            let power = 10_u64.pow(exponent);
            for value in [power - 1, power, power + 1] {
                assert_eq!(
                    super::decimal(value, &mut buffer),
                    alloc::format!("{value}")
                );
            }
        }
    }

    struct Writer {
        remaining: usize,
        output: String,
    }
    impl Write for Writer {
        fn write_str(&mut self, value: &str) -> fmt::Result {
            if self.remaining == 0 {
                return Err(fmt::Error);
            }
            self.remaining -= 1;
            self.output.push_str(value);
            Ok(())
        }
    }

    #[test]
    fn filtered_html_preserves_written_prefix_when_a_writer_fails() {
        let options = CompileOptions {
            allow_dangerous_html: true,
            tagfilter: true,
            ..CompileOptions::default()
        };
        for (remaining, expected) in ["", "<div>prefix", "<div>prefix&lt;"]
            .iter()
            .copied()
            .enumerate()
        {
            let mut writer = Writer {
                remaining,
                output: String::new(),
            };
            let mut renderer = EventHtmlRenderer::new("", &options, &mut writer);
            renderer
                .event(Event {
                    kind: EventKind::Start(Tag::Document {
                        line_ending: None,
                        frontmatter: None,
                    }),
                    span: 0..0,
                })
                .unwrap();
            renderer
                .event(Event {
                    kind: EventKind::Html {
                        value: Text::Literal("<div>prefix<script>tail"),
                        block: true,
                    },
                    span: 0..0,
                })
                .unwrap_err();
            assert_eq!(renderer.last, expected.as_bytes().last().copied());
            assert_eq!(writer.output, expected);
        }
    }

    #[test]
    fn padding_a_table_row_propagates_each_write_failure() {
        // A row narrower than the head is padded at its end, with a write for each cell; a writer
        // that fails at any write fails the render, with what it took before.
        let source = "| a | b | c |\n| - | :- | -: |\n| d |\n";
        let options = CompileOptions::default();
        let html = crate::to_html(source);
        let mut remaining = 0;
        loop {
            let mut writer = Writer {
                remaining,
                output: String::new(),
            };
            let result = EventHtmlRenderer::new(source, &options, &mut writer).render_markdown(
                &crate::ParseOptions::default(),
                &mut crate::block_parser::Blocks::default(),
            );
            assert!(html.starts_with(&writer.output));
            if result.is_ok() {
                assert_eq!(writer.output, html);
                break;
            }
            remaining += 1;
        }
    }

    #[test]
    fn writing_held_back_output_propagates_each_write_failure() {
        // The output after `a`, which holds a call, waits until `a` is called, and is written
        // when `b` ends, or at the end when nothing calls `a`; a writer that fails at any write
        // fails the render, with what it took before.
        for source in [
            "p\n\n[^a]: x [^b]\n\nq [^a]\n\n[^b]: b\n",
            "p\n\n[^a]: x [^b]\n\nq\n\n[^b]: b\n",
        ] {
            let options = CompileOptions::default();
            let html = crate::to_html(source);
            let mut remaining = 0;
            loop {
                let mut writer = Writer {
                    remaining,
                    output: String::new(),
                };
                let result = EventHtmlRenderer::new(source, &options, &mut writer).render_markdown(
                    &crate::ParseOptions::default(),
                    &mut crate::block_parser::Blocks::default(),
                );
                assert!(html.starts_with(&writer.output));
                if result.is_ok() {
                    assert_eq!(writer.output, html);
                    break;
                }
                remaining += 1;
            }
        }
    }

    #[test]
    fn footnote_backreferences_escape_options_and_propagate_each_write_failure() {
        let options = CompileOptions {
            footnote_clobber_prefix: Some("<&é".into()),
            footnote_back_label: Some("back \"<&".into()),
            ..CompileOptions::default()
        };
        let expected = "<a href=\"#&lt;&amp;éfnref-note\" data-footnote-backref=\"\" aria-label=\"back &quot;&lt;&amp;\" class=\"data-footnote-backref\">↩</a> <a href=\"#&lt;&amp;éfnref-note-2\" data-footnote-backref=\"\" aria-label=\"back &quot;&lt;&amp;\" class=\"data-footnote-backref\">↩<sup>2</sup></a>";
        let mut complete = false;
        for remaining in 0..64 {
            let mut writer = Writer {
                remaining,
                output: String::new(),
            };
            let mut renderer = EventHtmlRenderer::new("", &options, &mut writer);
            let result = renderer.backreferences("note", 2);
            let last = renderer.last;
            assert_eq!(last, writer.output.as_bytes().last().copied());
            assert!(expected.starts_with(&writer.output));
            if result.is_ok() {
                assert_eq!(writer.output, expected);
                complete = true;
            }
        }
        assert!(
            complete,
            "backreferences should finish within the write budget"
        );
    }

    // Rendering `count` distinct footnotes compares keys a number of times that grows as
    // `count log count`: 8 times the footnotes takes about 11 times the comparisons at these
    // sizes, where a search of every footnote called before each call takes 64 times.
    #[test]
    fn rendering_many_footnotes_compares_keys_logarithmically() {
        // Each shape writes the source for one index; a source is the shape for each index.
        let shapes: [fn(&mut String, usize) -> fmt::Result; 3] = [
            // A footnote called and then defined.
            |source, index| write!(source, "[^{index}]\n\n[^{index}]: x\n\n"),
            // A footnote called twice in a list item, and then defined.
            |source, index| write!(source, "- [^{index}] [^{index}]\n\n[^{index}]: x\n\n"),
            // A footnote defined twice, and then called.
            |source, index| write!(source, "[^{index}]: x\n\n[^{index}]: y\n\n[^{index}]\n\n"),
        ];
        for (shape, write) in shapes.iter().enumerate() {
            let compared = |count: usize| {
                let mut source = String::new();
                for index in 0..count {
                    write(&mut source, index).unwrap();
                }
                *super::COMPARED.lock().unwrap() = (Some(thread::current().id()), 0);
                let html = crate::to_html(&source);
                let (_, compared) = core::mem::take(&mut *super::COMPARED.lock().unwrap());
                let last = alloc::format!("<li id=\"user-content-fn-{}\">", count - 1);
                assert!(html.contains(&last), "shape {}", shape);
                compared
            };
            let small = compared(512);
            let large = compared(8 * 512);
            assert!(small > 0, "shape {}", shape);
            assert!(
                large < 16 * small,
                "shape {}: 8 times the footnotes took {} comparisons against {}",
                shape,
                large,
                small
            );
        }
    }
}
