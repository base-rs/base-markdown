// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! Buffers that last from one conversion to the next.
use crate::block_parser::Blocks;
use crate::event_html_renderer::EventHtmlRenderer;
use crate::{CompileOptions, Document, EventParser, Options, ParseOptions};
use alloc::string::String;

/// Buffers reused across conversions: the parser's block arrays and the output.
///
/// [`to_html_with_options`](crate::to_html_with_options) allocates the parser's block arrays
/// and the output for each conversion, and frees them before the next. A buffer keeps them,
/// emptied, so that a process converting many documents allocates them once, for the largest, and
/// later conversions reuse memory already in use, however the allocator treats memory that is
/// freed. Use one where a process converts many documents, such as a server or a site generator;
/// a single conversion gains nothing from one. Its methods are named after the functions they
/// mirror, and each writes into the buffer and returns a borrow of it, valid until the next call,
/// as `itoa::Buffer` does; copy what it returns to keep it.
///
/// A buffer keeps what its largest document needed until it is dropped: its block arrays and
/// output, about six bytes for each byte of the largest document on the comparison harness's
/// mixed documents, three and a half of them the block arrays, which documents with more lines or
/// containers per byte need more of. To reclaim that memory, drop it or replace it with a new one.
///
/// ```
/// use base_markdown::{Buffer, Options};
///
/// let mut buffer = Buffer::new();
/// let options = Options::default();
/// assert_eq!(buffer.to_html("# Venus", &options), "<h1>Venus</h1>");
/// assert_eq!(buffer.to_html("*Mars*", &options), "<p><em>Mars</em></p>");
/// ```
#[derive(Default)]
pub struct Buffer {
    blocks: Blocks,
    output: String,
}

impl core::fmt::Debug for Buffer {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        // Its buffers hold only what earlier conversions left.
        formatter.debug_struct("Buffer").finish_non_exhaustive()
    }
}

impl Buffer {
    /// A buffer that holds nothing yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// The HTML of `source`, as [`to_html_with_options`](crate::to_html_with_options) gives it,
    /// valid until the next call.
    pub fn to_html(&mut self, source: &str, options: &Options) -> &str {
        self.output.clear();
        self.render(source, options);
        &self.output
    }

    /// The HTML of `document`, as [`Document::render_html`] writes it, valid until the next call.
    /// Only the output is reused, as rendering a document allocates little else.
    pub fn render_html<S: AsRef<str>>(
        &mut self,
        document: &Document<S>,
        options: &CompileOptions,
    ) -> &str {
        self.output.clear();
        if document.render_html(options, &mut self.output).is_err() {
            unreachable!("a document's events are valid; writing to String cannot fail");
        }
        &self.output
    }

    /// The events of `source`, as [`EventParser::new`] gives them, from a parser that prepares its
    /// blocks in this buffer's block arrays, which it holds until it is dropped, and then gives
    /// back, so that a pipeline of its own, as one that changes events before rendering them,
    /// reuses them too. It does not use the buffer's output.
    ///
    /// ```
    /// use base_markdown::stream::{EventKind, Text};
    /// use base_markdown::{Buffer, CompileOptions, EventHtmlRenderer, ParseOptions};
    ///
    /// let mut buffer = Buffer::new();
    /// let source = "Hello, Venus!";
    /// let options = ParseOptions::default();
    /// // Every text value in upper case.
    /// let events = buffer.events(source, &options).map(|event| {
    ///     event.map(|mut event| {
    ///         if let EventKind::Text(text) = &event.kind {
    ///             let upper = text.resolve(source).unwrap().to_uppercase();
    ///             event.kind = EventKind::Text(Text::from(upper));
    ///         }
    ///         event
    ///     })
    /// });
    /// let mut html = String::new();
    /// EventHtmlRenderer::new(source, &CompileOptions::default(), &mut html)
    ///     .render(events)
    ///     .unwrap();
    /// assert_eq!(html, "<p>HELLO, VENUS!</p>");
    /// ```
    ///
    /// The parser borrows the buffer, so the buffer cannot convert anything else until it is
    /// dropped:
    ///
    /// ```compile_fail,E0499
    /// use base_markdown::{Buffer, Options};
    ///
    /// let mut buffer = Buffer::new();
    /// let options = Options::default();
    /// let events = buffer.events("a", &options.parse);
    /// buffer.to_html("b", &options);
    /// drop(events);
    /// ```
    pub fn events<'a>(&'a mut self, source: &'a str, options: &'a ParseOptions) -> EventParser<'a> {
        EventParser::reusing(source, options, &mut self.blocks)
    }

    /// Append the HTML of `source` to the output.
    fn render(&mut self, source: &str, options: &Options) {
        let result = EventHtmlRenderer::new(source, &options.compile, &mut self.output)
            .render_markdown(&options.parse, &mut self.blocks);
        if result.is_err() {
            unreachable!(
                "parser events are balanced and source-valid; writing to String cannot fail"
            );
        }
    }
}

/// The HTML of `source`, by a buffer used once, whose output is returned.
pub(crate) fn to_html(source: &str, options: &Options) -> String {
    let mut buffer = Buffer {
        blocks: Blocks::default(),
        // Skip early growth steps while bounding spare capacity for mostly invisible input.
        output: String::with_capacity(source.len().min(4096)),
    };
    buffer.render(source, options);
    buffer.output
}
