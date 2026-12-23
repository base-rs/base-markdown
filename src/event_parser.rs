// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! Pull semantic events from compact source-backed block records.
use crate::block_parser::{Blocks, Body};
use crate::definitions::Definitions;
use crate::inline_parser::InlineParser;
use crate::stream::{Event, EventKind, StreamError, Tag, TagKind, Text};
use crate::util::line_ending::terminal_ending_start;
use crate::value_builder::ValueBuilder;
use crate::{LineEnding, ParseOptions};
use alloc::string::ToString;

/// What delivery resumed after a document-level block yields first
/// (`EventParser::resume_after`).
pub(crate) enum Resumed {
    /// The block's end event, then any separator after it.
    End,
    /// The block's own events again, as it has no end event, then any separator after it.
    Again,
    /// The events of the block after it.
    Next,
}

/// A pull producer of resolved semantic events. Preparation records block structure; inline syntax is scanned only when its containing block is consumed.
pub struct EventParser<'a> {
    blocks: Blocks,
    cursor: Cursor<'a>,
    /// Where the parser leaves its blocks when it is dropped, for another parse to reuse.
    home: Option<&'a mut Blocks>,
}

impl Drop for EventParser<'_> {
    fn drop(&mut self) {
        if let Some(home) = self.home.take() {
            *home = core::mem::take(&mut self.blocks);
        }
    }
}

/// Where delivery of events from prepared blocks has reached, with what it needs but the blocks,
/// which it only reads, so that the incremental parser can deliver from blocks that it keeps.
pub(crate) struct Cursor<'a> {
    source: &'a str,
    options: &'a ParseOptions,
    definitions: Definitions<'a>,
    inline: InlineParser,
    /// Whether any extension is enabled; without one, inline parsing takes its `CommonMark` fast
    /// path. See `Cursor::new`.
    extensions: bool,
    /// The node that delivery is at, starting or, when `closing`, ending it.
    node: usize,
    closing: bool,
    /// The block that delivery last left for its parent, as it leaves each container's last
    /// block: at the document's end, the last document-level block (`document_boundary`).
    up: usize,
    phase: Phase,
    // Whether the source has a CR or NUL, so that values need the form the parser stores.
    raw: bool,
    /// How many times `next` was called, a measure of delivery work.
    #[cfg(test)]
    pub(crate) pulled: usize,
}
impl<'a> EventParser<'a> {
    /// Prepare Markdown for pull consumption.
    /// Built-in Markdown preparation has no syntax errors.
    pub fn new(source: &'a str, options: &'a ParseOptions) -> Self {
        Self::new_in(source, options, Blocks::default())
    }

    /// Prepare Markdown in the arrays of `home`, emptied, and leave them there when dropped.
    pub(crate) fn reusing(
        source: &'a str,
        options: &'a ParseOptions,
        home: &'a mut Blocks,
    ) -> Self {
        let mut parser = Self::new_in(source, options, core::mem::take(home));
        parser.home = Some(home);
        parser
    }

    fn new_in(source: &'a str, options: &'a ParseOptions, blocks: Blocks) -> Self {
        let (blocks, definitions) = blocks.prepare(source, options, Definitions::default());
        let raw = crate::util::line_ending::needs_normalizing(source);
        Self::from_blocks(source, options, blocks, definitions, raw)
    }

    /// Pull events from blocks that have already been prepared from `source`. `raw` must be true if `source` has a CR or NUL; it may be true when it has none, which only costs a check of each value.
    pub(crate) fn from_blocks(
        source: &'a str,
        options: &'a ParseOptions,
        blocks: Blocks,
        definitions: Definitions<'a>,
        raw: bool,
    ) -> Self {
        Self {
            blocks,
            cursor: Cursor::new(source, options, definitions, raw),
            home: None,
        }
    }
}
impl<'a> Cursor<'a> {
    /// Deliver the events of blocks prepared from `source` from the document start. `raw` must
    /// be true if `source` has a CR or NUL; it may be true when it has none, which only costs a
    /// check of each value.
    pub(crate) fn new(
        source: &'a str,
        options: &'a ParseOptions,
        definitions: Definitions<'a>,
        raw: bool,
    ) -> Self {
        // The `CommonMark` fast path is taken when no extension is enabled, which is when the
        // options equal `ParseOptions::commonmark()`, as every field selects an extension. This
        // pattern names every field, so adding one fails to compile here until it is decided
        // whether it is an extension; one that is not, such as a limit, must be left out of the
        // comparison.
        let ParseOptions {
            frontmatter: _,
            autolink_literal: _,
            footnote: _,
            strikethrough: _,
            inline_code_info: _,
            html_block_blank_lines: _,
            html_tag_namespaces: _,
            // Not an extension: both scans read it.
            unbound_references: _,
            table: _,
            task_list_item: _,
        } = options;
        Self {
            source,
            options,
            definitions,
            inline: InlineParser::default(),
            extensions: ParseOptions {
                unbound_references: false,
                ..options.clone()
            } != ParseOptions::commonmark(),
            node: 0,
            closing: false,
            up: 0,
            phase: Phase::Start,
            raw,
            #[cfg(test)]
            pulled: 0,
        }
    }
}
impl EventParser<'_> {
    /// Leave the labels of references and footnote calls out of events, as `None`, for a consumer
    /// that never reads them, such as the HTML renderer.
    pub(crate) fn skip_labels(mut self) -> Self {
        self.cursor.inline.targets = crate::inline_parser::Targets::Destinations;
        self
    }

    /// Give each reference as its name alone, as `Target::Reference`, for a document, which stores
    /// it so.
    pub(crate) fn names(mut self) -> Self {
        self.cursor.inline.targets = crate::inline_parser::Targets::Names;
        self
    }
}
impl Iterator for EventParser<'_> {
    type Item = Result<Event<'static>, StreamError>;
    // Paired mixed-document benchmarks justify inlining this event boundary.
    #[allow(clippy::inline_always)]
    #[inline(always)]
    fn next(&mut self) -> Option<Self::Item> {
        self.cursor.next(&self.blocks)
    }
}
impl Cursor<'_> {
    /// Resolve references and footnote calls in subsequently consumed blocks only against definitions starting before `limit`.
    pub(crate) fn set_definition_limit(&mut self, limit: Option<usize>) {
        self.definitions.set_limit(limit);
    }

    /// Continue delivery after the document-level block at node `index` of `blocks`, which has
    /// been delivered, without starting the document, and return what comes first.
    pub(crate) fn resume_after(&mut self, blocks: &Blocks, index: usize) -> Resumed {
        let node = blocks.nodes[index];
        self.phase = Phase::Body;
        self.node = index;
        self.closing = false;
        match node.body {
            Body::Paragraph
            | Body::Heading(_)
            | Body::Quote
            | Body::Footnote(_)
            | Body::List { .. }
            | Body::Table(_) => {
                self.closing = true;
                Resumed::End
            }
            // Frontmatter is carried on the document start, with no separator after it.
            Body::Opaque => {
                // The first block, and the last if nothing follows it.
                self.up = index;
                self.node = node.next;
                Resumed::Next
            }
            _ => Resumed::Again,
        }
    }

    /// The next event of `blocks`, which must be those the cursor has delivered from.
    // Paired mixed-document benchmarks justify inlining this event boundary.
    #[allow(clippy::inline_always)]
    #[inline(always)]
    pub(crate) fn next(&mut self, blocks: &Blocks) -> Option<Result<Event<'static>, StreamError>> {
        #[cfg(test)]
        {
            self.pulled += 1;
        }
        let event = self.next_event(blocks);
        if !self.raw {
            return event;
        }
        // Line endings are structure, so every value stores LF, whichever the source used, and
        // no value holds NUL, which is U+FFFD, as CommonMark asks. Separators are already LF when
        // yielded.
        let source = self.source;
        event.map(|event| {
            event.map(|event| Event {
                kind: event.kind.map_text(|text| text.normalized(source)),
                span: event.span,
            })
        })
    }
}
// Pending separators are delivery states, mutually exclusive with inline consumption.
enum Phase {
    Start,
    Body,
    Inline,
    Separator(usize),
    DocumentEnd,
    Done,
}
impl Cursor<'_> {
    fn prepare_inline<const EXTENSIONS: bool>(
        &mut self,
        blocks: &Blocks,
        index: usize,
        task: bool,
        table: bool,
    ) {
        let fragments = blocks.children(index).map(|(_, node)| {
            let Body::Fragment(spaces) = node.body else {
                unreachable!("inline block children are source fragments");
            };
            (node.start..node.end, spaces)
        });
        // With unbound references, every bracket shape is a reference, bound or not.
        if self.definitions.is_empty() && !self.options.unbound_references {
            self.inline.prepare::<false, EXTENSIONS>(
                self.source,
                fragments,
                &mut self.definitions,
                self.options,
                task,
                table,
            );
        } else {
            self.inline.prepare::<true, EXTENSIONS>(
                self.source,
                fragments,
                &mut self.definitions,
                self.options,
                task,
                table,
            );
        }
    }
    fn advance(&mut self, blocks: &Blocks) {
        let node = blocks.nodes[self.node];
        if node.next != 0 {
            self.node = node.next;
            self.closing = false;
        } else {
            self.up = self.node;
            self.node = node.parent;
            self.closing = true;
        }
    }
    fn value(&self, blocks: &Blocks, index: usize) -> Text<'static> {
        let mut value = ValueBuilder::new(self.source);
        for (_, node) in blocks.children(index) {
            let Body::Fragment(spaces) = node.body else {
                unreachable!("literal block children are source fragments");
            };
            if spaces > 0 {
                value.append(Text::Literal(&"   "[..spaces]));
            }
            value.append(Text::Source(node.start..node.end));
        }
        value.finish()
    }
    fn separator(&self, end: usize) -> Event<'static> {
        let bytes = self.source.as_bytes();
        // Block boundaries passed here end at a physical line ending, never at container padding or a trimmed inline fragment.
        // Like every value, the separator stores LF, so it points at the source only when the source has LF.
        let value = match bytes[end - 1] {
            b'\n' if end == 1 || bytes[end - 2] != b'\r' => Text::Source(end - 1..end),
            b'\n' | b'\r' => Text::Literal("\n"),
            _ => unreachable!("authored block separators end at a source newline"),
        };
        Event {
            kind: EventKind::Separator {
                value,
                conditional: false,
            },
            span: end..end,
        }
    }
    fn end_document(&mut self) -> Event<'static> {
        self.phase = Phase::Done;
        Event {
            kind: EventKind::End(TagKind::Document),
            span: self.source.len()..self.source.len(),
        }
    }
    // Document bookends are infrequent; keep their state transitions out of the hot body loop.
    #[cold]
    fn document_boundary(
        &mut self,
        blocks: &Blocks,
    ) -> Option<Result<Event<'static>, StreamError>> {
        match self.phase {
            Phase::Start => {
                self.phase = Phase::Body;
                // Frontmatter is the first block when there is any. It is carried on the root
                // rather than written as a child, so delivery starts after it.
                let mut first = blocks.nodes[0].child;
                let mut frontmatter = None;
                if first != 0 && blocks.nodes[first].body == Body::Opaque {
                    let node = blocks.nodes[first];
                    let (_, _, _, body) =
                        crate::node_syntax::frontmatter(&self.source[node.start..node.end]);
                    frontmatter = Some(
                        Text::Source(node.start + body.start..node.start + body.end)
                            .normalized(self.source),
                    );
                    first = node.next;
                }
                self.node = first;
                self.closing = self.node == 0;
                // With no block to deliver, the frontmatter, if any, is the last.
                self.up = blocks.nodes[0].child;
                // Parsed values store every line ending as LF, so the output line ending is LF too, and
                // only a document without line endings leaves it to the renderer's default. The
                // incremental parser prepares a source that ends in a line ending on every push
                // that completes a line, so that is checked first rather than searching from a
                // long first line each time.
                let line_ending = (self.source.ends_with(['\r', '\n'])
                    || memchr::memchr2(b'\r', b'\n', self.source.as_bytes()).is_some())
                .then_some(LineEnding::LineFeed);
                Some(Ok(Event {
                    kind: EventKind::Start(Tag::Document {
                        line_ending,
                        frontmatter,
                    }),
                    span: 0..self.source.len(),
                }))
            }
            Phase::DocumentEnd => Some(Ok(self.end_document())),
            Phase::Done => None,
            Phase::Body => {
                self.phase = Phase::DocumentEnd;
                // Delivery reaches the end by leaving the last document-level block for the root.
                let last = self.up;
                let mut leaf = last;
                while matches!(
                    blocks.nodes[leaf].body,
                    Body::Quote | Body::List { .. } | Body::Item(..)
                ) {
                    let Some((child, _)) = blocks.children(leaf).last() else {
                        break;
                    };
                    leaf = child;
                }
                let last = blocks.nodes[last];
                let leaf = blocks.nodes[leaf];
                let populated = matches!(
                    leaf.body,
                    Body::Paragraph
                        | Body::Heading(_)
                        | Body::Rule
                        | Body::Code(_)
                        | Body::Html(_)
                        | Body::Table(_)
                );
                let suppress_separator = match leaf.body {
                    Body::Html(end) => end == leaf.end && leaf.end == self.source.len(),
                    Body::Code(metadata) if leaf.parent == 0 => {
                        let code = &blocks.codes[metadata];
                        code.unclosed && leaf.end == self.source.len()
                            || code.fence.is_none()
                                && self.source[leaf.end..].trim().is_empty()
                                && !self.source.ends_with(['\r', '\n'])
                    }
                    _ => false,
                };
                if !suppress_separator
                    && blocks.nodes[0].child != 0
                    && (!matches!(last.body, Body::Definition(_)) || last.end < self.source.len())
                    && (self.source.ends_with(['\r', '\n'])
                        || (matches!(
                            last.body,
                            Body::Paragraph | Body::Heading(_) | Body::Rule | Body::Table(_)
                        ) || last.body == Body::Quote && populated)
                            && self.source[..last.end]
                                .trim_end_matches([' ', '\t'])
                                .ends_with(['\r', '\n']))
                {
                    // Populated containers retain their final semantic line ending. Empty containers and lists followed by blank lines use the document style.
                    return Some(Ok(
                        if !populated
                            || matches!(last.body, Body::List { .. })
                                && leaf.end != self.source.len()
                            || matches!(leaf.body, Body::Table(_)) && last.end > leaf.end
                        {
                            Event {
                                kind: EventKind::Separator {
                                    value: Text::Literal(""),
                                    conditional: true,
                                },
                                span: last.end..last.end,
                            }
                        } else {
                            self.separator(leaf.end)
                        },
                    ));
                }
                Some(Ok(self.end_document()))
            }
            Phase::Inline | Phase::Separator(_) => {
                unreachable!("active body delivery bypasses document boundary handling")
            }
        }
    }
    // Paired mixed-document benchmarks justify inlining this event boundary.
    #[allow(clippy::inline_always)]
    #[inline(always)]
    fn next_event(&mut self, blocks: &Blocks) -> Option<Result<Event<'static>, StreamError>> {
        match self.phase {
            Phase::Inline => {
                if let Some(event) = self.inline.next(self.source, &self.definitions).map(Ok) {
                    return Some(event);
                }
                self.phase = Phase::Body;
                self.closing = true;
            }
            Phase::Body => {}
            Phase::Separator(end) => {
                self.phase = Phase::Body;
                return Some(Ok(self.separator(end)));
            }
            _ => return self.document_boundary(blocks),
        }
        if self.node == 0 {
            return self.document_boundary(blocks);
        }
        let index = self.node;
        let node = blocks.nodes[index];
        if self.closing {
            let tag = match node.body {
                Body::Paragraph => TagKind::Paragraph,
                Body::Heading(_) => TagKind::Heading,
                Body::Quote => TagKind::BlockQuote,
                Body::Footnote(_) => TagKind::FootnoteDefinition,
                Body::List { .. } => TagKind::List,
                Body::Item(..) => TagKind::Item,
                Body::Table(_) => TagKind::Table,
                Body::TableHead => TagKind::TableHead,
                Body::TableBody => TagKind::TableBody,
                Body::TableRow => TagKind::TableRow,
                Body::TableCell => TagKind::TableCell,
                _ => unreachable!("only block containers yield closing events"),
            };
            // Definitions are invisible; a following visible block terminates the output itself.
            if !blocks.tight_paragraph(&node)
                && !matches!(
                    node.body,
                    Body::Item(..) | Body::Footnote(_) | Body::TableCell
                )
                && (node.next != 0
                    || node.body == Body::TableRow
                        && blocks.nodes[node.parent].body == Body::TableHead
                    || matches!(node.body, Body::Table(_))
                        && node.parent != 0
                        && blocks.nodes[node.parent].end > node.end)
            {
                self.phase = Phase::Separator(node.end);
            }
            self.advance(blocks);
            let end = node.span_end(self.source);
            return Some(Ok(Event {
                kind: EventKind::End(tag),
                span: end..end,
            }));
        }
        let kind = match node.body {
            Body::Paragraph | Body::Heading(_) | Body::TableCell => {
                let nodes = &blocks.nodes;
                let task = self.options.task_list_item
                    && matches!(node.body, Body::Paragraph)
                    && matches!(nodes[node.parent].body, Body::Item(..))
                    && self.source[node.start..node.end].starts_with('[')
                    // The item's first block, as `Body::Item` reads its checkbox (#403).
                    && blocks.children(node.parent).next().map(|(first, _)| first) == Some(index);
                let table = node.body == Body::TableCell;
                if self.extensions {
                    self.prepare_inline::<true>(blocks, index, task, table);
                } else {
                    self.prepare_inline::<false>(blocks, index, task, table);
                }
                self.phase = Phase::Inline;
                match node.body {
                    Body::Heading(level) => EventKind::Start(Tag::Heading(level)),
                    Body::Paragraph => EventKind::Start(Tag::Paragraph),
                    Body::TableCell => EventKind::Start(Tag::TableCell),
                    _ => unreachable!("this branch handles inline block containers"),
                }
            }
            Body::Quote => EventKind::Start(Tag::BlockQuote),
            Body::Footnote(index) => {
                let (label, _) =
                    crate::block_parser::footnote_prefix(self.source.as_bytes(), node.start)
                        .expect("a footnote definition starts with its label");
                EventKind::Start(Tag::FootnoteDefinition {
                    identifier: Text::from(self.definitions.footnote_key(index).to_string()),
                    label: Some(Text::Source(label)),
                })
            }
            Body::Opaque => unreachable!("frontmatter is delivered on the document start"),
            Body::Table(delimiter) => EventKind::Start(Tag::Table {
                alignments: crate::block_parser::table_alignments(self.source, delimiter),
            }),
            Body::TableHead => EventKind::Start(Tag::TableHead),
            Body::TableBody => EventKind::Start(Tag::TableBody),
            Body::TableRow => EventKind::Start(Tag::TableRow),
            Body::List {
                tight,
                marker,
                start,
            } => EventKind::Start(Tag::List {
                tight,
                start: matches!(marker, b'.' | b')').then_some(start),
            }),
            Body::Item(_, spread) => {
                // A task item's checkbox starts its first block, a paragraph, as the GFM spec
                // and cmark-gfm read it, so a marker after a definition is text (#403).
                let checked = self
                    .options
                    .task_list_item
                    .then(|| blocks.children(index).next())
                    .flatten()
                    .filter(|(_, child)| {
                        matches!(child.body, Body::Paragraph)
                            && self.source[child.start..child.end].starts_with('[')
                    })
                    .and_then(|(paragraph, _)| {
                        crate::inline_parser::task_checked(
                            self.source,
                            blocks
                                .children(paragraph)
                                .map(|(_, node)| node.start..node.end),
                        )
                    });
                EventKind::Start(Tag::Item { checked, spread })
            }
            Body::Rule => {
                if node.next != 0 {
                    self.phase = Phase::Separator(node.end);
                }
                self.advance(blocks);
                EventKind::Rule
            }
            Body::Definition(index) => {
                let definition = self.definitions.entry(index);
                let kind = EventKind::Definition {
                    label: definition.label.clone(),
                    destination: definition.destination.clone(),
                    title: definition.title.clone(),
                };
                self.advance(blocks);
                let end = terminal_ending_start(self.source.as_bytes(), node.end);
                return Some(Ok(Event {
                    kind,
                    span: node.start..end,
                }));
            }
            Body::Html(end) => {
                let kind = EventKind::Html {
                    value: self.value(blocks, index),
                    block: true,
                };
                if node.next != 0 && end < node.end {
                    self.phase = Phase::Separator(node.end);
                }
                self.advance(blocks);
                return Some(Ok(Event {
                    kind,
                    span: node.start..end,
                }));
            }
            Body::Code(metadata) => {
                let code = &blocks.codes[metadata];
                let value = self.value(blocks, index);
                let kind = EventKind::CodeBlock {
                    value,
                    // A raw info string decodes to a nonempty one: escapes and references
                    // decode to at least one character.
                    info: (!code.info.is_empty()).then(|| {
                        crate::value_builder::decode_string(self.source, code.info.clone())
                    }),
                    fence: code.fence,
                    unclosed: code.unclosed,
                };
                if node.next != 0 && !code.unclosed {
                    self.phase = Phase::Separator(node.end);
                }
                self.advance(blocks);
                kind
            }
            _ => unreachable!("root and source fragments are not semantic blocks"),
        };
        if matches!(
            node.body,
            Body::Quote
                | Body::Footnote(_)
                | Body::List { .. }
                | Body::Item(..)
                | Body::Table(_)
                | Body::TableHead
                | Body::TableBody
                | Body::TableRow
        ) {
            if node.child == 0 {
                self.closing = true;
            } else {
                self.node = node.child;
            }
        }
        Some(Ok(Event {
            kind,
            span: node.start..node.span_end(self.source),
        }))
    }
}
