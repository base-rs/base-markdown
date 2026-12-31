// Released under the MIT License.
// Copyright, 2022-2025, by Titus Wormer.
// Copyright, 2023, by Rafael Bachmann.
// Copyright, 2024, by Bnchi.
// Copyright, 2025, by George Fischer.
// Copyright, 2026-2027, by Samuel Williams.

//! A pull parser, source-backed document AST, and shared HTML writer.
//!
//! Use [`to_html`] for direct rendering, a [`Buffer`] to render many documents, [`EventParser`] for custom pull consumers, and [`Document::parse`] when inspecting or editing a syntax tree. Documents traverse the same semantic event contract as the parser. [`to_markdown`] serializes documents, and [`normalize_markdown`] rewrites source into canonical Markdown; [`render_events`] accepts parser or document events.
//!
//! ## Pull events and build a source-backed AST
//!
//! [`EventParser`] yields resolved semantic events on demand. Direct HTML rendering and the source-backed [`Document`] AST use this same contract. A document can own the input buffer, while ordinary text values retain byte ranges into it:
//!
//! ```
//! use base_markdown::{render_events, CompileOptions, Document, ParseOptions};
//!
//! let source = String::from("# Introduction\n\nHello, *world*!");
//! let document = Document::parse(source, &ParseOptions::default()).unwrap();
//! let mut html = String::new();
//! render_events(document.source(), document.events(), &CompileOptions::default(), &mut html).unwrap();
//! assert_eq!(html, "<h1>Introduction</h1>\n<p>Hello, <em>world</em>!</p>");
//! ```
//!
//! [`DocumentBuilder::consume`] accepts an event budget so callers can build the AST over several steps without collecting the complete stream, and [`DocumentBuilder::finish`] gives it in an editing session, whose [`Editor::commit`] normalizes it. Parsing accepts a complete UTF-8 buffer and prepares block structure before yielding events; inline resolution is deferred until consumption. [`IncrementalParser`] accepts text in pieces, such as a streamed reply, and emits the events of each document-level block once later text can no longer change it.
//!
//! ## Edit and serialize a document
//!
//! A document is edited in a session: [`Document::edit`] gives its closure an [`Editor`], which owns the document until [`Editor::commit`] gives it back. Nodes use [`NodeId`] indices, stable for the session, which carry the session's brand, a lifetime that its closure is generic over, so that no ID leaves the closure for another session or past the commit. Setting text with [`Editor::set_text`] checks the new value and changes nothing else; detaching or moving a subtree retains its IDs and source metadata, and a detached subtree stays readable through the session's view, while the nodes that normalizing removes are freed, and their IDs refused. The commit numbers each node of the document's tree by its place in document order, and leaves behind the trees that the session left detached, so that no ID survives it, as no code past it can name one, and a document outside a session is exactly its tree:
//!
//! ```
//! use base_markdown::{to_markdown, Document, HeadingOptions, MarkdownOptions, ParseOptions};
//!
//! let document = Document::parse(String::from("# Introduction\n\nHello"), &ParseOptions::default()).unwrap();
//! let document = document.edit(MarkdownOptions::default(), |mut editor| {
//!     let heading = editor.resolution().headings(&HeadingOptions::default())[0].node;
//!     let text = heading.first_child().unwrap().id();
//!     editor.set_text(text, "Introduction updated").unwrap();
//!     editor.commit()
//! });
//! assert!(to_markdown(&document).unwrap().starts_with("# Introduction updated"));
//! ```
//!
//! [`Editor::append_child`], [`Editor::detach`], and [`Editor::attach`] edit structure without rebuilding the tree, and [`Editor::replace_heading_section`] copies replacement content from another document. [`Document::resolve`] gives a [`Resolution`], which binds each tree's references once, in time linear in the document; [`Resolution::at`] resolves one of the document's nodes, whose queries, such as [`ResolvedRef::render_node`], [`ResolvedRef::text_content`] and [`ResolvedRef::to_markdown_node`], read its subtree in time linear in what they read. The [`Editor`] lends a read view of the document, keeps a resolution's bindings valid across the edits made through it, and gives the document back, settled, from [`Editor::commit`]. [`NodeSyntax`] carries optional authored formatting, such as reference style and frontmatter fences, so Markdown serialization can preserve it.
//!
//! The [`contract`] module states, as numbered clauses, what a document holds and what [`Editor::normalize`], [`to_markdown`] and HTML rendering guarantee.
//!
//! ## Parsing options
//!
//! `CommonMark` is the core syntax, and each extension is a [`ParseOptions`] field documented once there. [`Options::default`] enables the GFM extensions (tables, task list items, footnotes, `~~` strikethrough and literal autolinks), frontmatter, inline code languages ([`ParseOptions::inline_code_info`], which reads ``rust:`main()` `` as code in Rust where `CommonMark` reads `rust:` as text) and robust raw HTML ([`ParseOptions::html_block_blank_lines`], which continues HTML blocks across blank lines before more HTML, and [`ParseOptions::html_tag_namespaces`], which accepts namespace-prefixed tags such as `<svg:circle/>`), [`Options::gfm`] matches GitHub more closely, with single-tilde strikethrough ([`Strikethrough::SingleOrDouble`]), and [`Options::commonmark`] enables no extensions; the [`Options`] documentation lists what each preset enables and where it differs from its namesake. HTML output escapes raw HTML by default. MDX, JSX, and JavaScript expression parsing are not supported. Angle-bracket autolinks deliberately accept only a fixed table of link schemes and email addresses (see [`Options::commonmark`]). [`ParseOptions::frontmatter`] accepts language-agnostic frontmatter, and [`CodeFence`] describes authored code fences.
// The library is `no_std`; its own tests, which share the integration tests' support files, link
// the standard library, whose prelude those files and the writer's tests that moved into the crate
// read (`markdown::tests`).
#![cfg_attr(not(test), no_std)]
#![deny(clippy::pedantic)]
#![allow(clippy::doc_link_with_quotes)]
#![allow(clippy::missing_panics_doc)]
#![allow(clippy::must_use_candidate)]
#![allow(clippy::too_many_lines)]
#![allow(clippy::result_large_err)]
#![doc(
    html_logo_url = "https://raw.githubusercontent.com/wooorm/markdown-rs/8924580/media/logo-monochromatic.svg?sanitize=true"
)]

extern crate alloc;
// The crate's own tests read the library through its name, as the integration tests do, so that
// the support files they share, and tests moved from them, read it as they do there.
#[cfg(test)]
extern crate self as base_markdown;
mod align_kind;
mod bindings;
mod block_parser;
mod buffer;
mod byte_scan;
mod code_fence;
// The misuses of a session's brand that the compiler refuses, which only doctests build.
#[cfg(doctest)]
mod compile_fail_tests;
mod configuration;
pub mod contract;
mod definitions;
mod document;
mod editor;
mod event_html_renderer;
mod event_parser;
mod headings;
mod incremental_parser;
mod inline_parser;
pub mod markdown;
pub mod node_ref;
mod node_syntax;
mod reference_kind;
mod resolution;
pub mod stream;
mod util;
mod value_builder;
// The tests' helper for running a sweep's cases on a few threads, shared with the integration tests.
#[cfg(test)]
#[allow(dead_code)]
#[path = "../tests/support/parallel.rs"]
mod test_parallel;
// The sweeps' sizes, shared with the integration tests, which `cargo bake test:fuzz` runs at full
// size, as it runs every test binary that includes this file.
#[cfg(test)]
#[path = "../tests/support/sweep.rs"]
mod test_sweep;
// The integration tests' support, for the tests that need a document that normalizing would
// change, which only the crate can give (`tests`, `markdown::tests`): their files, as
// `tests/support/mod.rs` declares them, but for `parallel`, which the crate's tests have already
// (`test_parallel`), and `unsettled`, which only the crate can give.
#[cfg(test)]
#[allow(clippy::pedantic, dead_code)]
#[path = "../tests/support"]
mod support {
    pub mod corpus;
    pub mod fixture;
    pub mod linear;
    mod normalize;
    pub(crate) use crate::test_parallel as parallel;
    pub mod round_trip;
    pub mod session;

    #[allow(unused_imports)]
    pub use normalize::{normalized, unchanged_by_normalize, view_unchanged_by_normalize};

    /// Ending an editing session without its commit, which gives its tree as it is, not
    /// normalized, as only the crate can (`tests/support/unsettled.rs`).
    pub mod unsettled {
        use crate::{Document, Editor};

        /// `editor`'s tree as it is, not normalized.
        pub fn end<S: AsRef<str>>(editor: Editor<S>) -> Document<S> {
            editor.end()
        }
    }
}
// The tests that need a document that normalizing would change, which only the crate can give,
// moved from the integration tests as they are, under their lints (`markdown::tests` too).
#[cfg(test)]
#[allow(clippy::pedantic)]
mod tests;

pub mod message; // To do: externalize.

#[doc(hidden)]
pub use util::sanitize_uri::sanitize;

pub use util::line_ending::LineEnding;

pub use align_kind::AlignKind;
pub use buffer::Buffer;
pub use code_fence::CodeFence;
pub use configuration::{
    CompileOptions, HtmlTagName, InvalidHtmlTagName, Options, ParseOptions, Strikethrough,
};
pub(crate) use document::NodeIndex;
pub use document::{
    BuildProgress, Document, DocumentBuilder, DocumentEvents, InsertOptions, Inserted, NodeId,
    Repair, RepairClass, RepairKind, Report,
};
// A slot of the arena, which only the hidden `Document::slots` and `View::slots` give, for tests
// and measurements: a caller reads a node through its `NodeRef`.
#[doc(hidden)]
pub use document::Node as DocumentNode;
pub use editor::{EditFailure, Editor, Refusal, View, ViewResolution};
pub use event_html_renderer::{render_events, EventHtmlRenderer};
pub use event_parser::EventParser;
pub use headings::{HeadingEntry, HeadingOptions};
pub use incremental_parser::IncrementalParser;
pub use markdown::{normalize_markdown, normalize_markdown_with_options};
pub use markdown::{to_markdown, to_markdown_with_options};
pub use markdown::{IndentOptions, LineWrapping, Options as MarkdownOptions};
pub use node_ref::{Committed, NodeRef, Session};
pub use node_syntax::{LinkForm, NodeSyntax};
pub use reference_kind::ReferenceKind;
pub use resolution::{Resolution, ResolvedRef};

use alloc::string::String;

/// Turn markdown into HTML.
///
/// Compiles markdown to HTML with the default options, `CommonMark` with the
/// GFM extensions, frontmatter, inline code languages, HTML blocks that
/// continue across blank lines before more HTML, and namespaced tags (see
/// [`Options`]).
/// Use [`to_html_with_options()`][] to configure how markdown is turned into
/// HTML.
///
/// ## Examples
///
/// ```
/// use base_markdown::to_html;
///
/// assert_eq!(to_html("# Hi Mercury!"), "<h1>Hi Mercury!</h1>");
/// ```
pub fn to_html(value: &str) -> String {
    to_html_with_options(value, &Options::default())
}

/// Turn markdown into HTML, with configuration.
///
/// Markdown has no syntax errors, so this returns the rendered string directly. To convert many
/// documents in one process, a [`Buffer`] keeps the buffers each conversion needs.
///
/// ## Examples
///
/// ```
/// use base_markdown::{to_html_with_options, CompileOptions, Options};
///
/// // Use GFM:
/// let result = to_html_with_options("~Venus~Mars!", &Options::gfm());
///
/// assert_eq!(result, "<p><del>Venus</del>Mars!</p>");
///
/// // Live dangerously / trust the author:
/// let result = to_html_with_options("<div>\n\n# Hi Jupiter!\n\n</div>", &Options {
///     compile: CompileOptions {
///       allow_dangerous_html: true,
///       allow_dangerous_protocol: true,
///       ..CompileOptions::default()
///     },
///     ..Options::default()
/// });
///
/// assert_eq!(result, "<div>\n<h1>Hi Jupiter!</h1>\n</div>");
/// ```
pub fn to_html_with_options(value: &str, options: &Options) -> String {
    buffer::to_html(value, options)
}
