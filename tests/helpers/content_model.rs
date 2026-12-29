// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! The helpers that `tests/content_model.rs` and the crate's tests taken from it,
//! `src/markdown/tests/content_model.rs`, share, which each includes, so that each is written once.

#![allow(dead_code)]

use crate::support::session::Read;
use base_markdown::{
    render_events,
    stream::{Event, EventKind, StreamError, Tag, Text},
    Document, NodeId, Options, ParseOptions,
};

pub(crate) fn empty() -> Document {
    Document::parse(String::new(), &ParseOptions::default()).unwrap()
}

pub(crate) fn first<'id>(document: &impl Read<'id>, id: NodeId<'id>) -> NodeId<'id> {
    document.children(id).next().unwrap()
}

pub(crate) fn document_start(frontmatter: Option<&'static str>) -> EventKind<'static> {
    EventKind::Start(Tag::Document {
        line_ending: None,
        frontmatter: frontmatter.map(Text::Literal),
    })
}

// Build and render the events, returning what the builder and the HTML writer report.
pub(crate) fn build_and_render(
    kinds: &[EventKind<'static>],
) -> (Result<(), StreamError>, Result<(), StreamError>) {
    let events = || {
        kinds
            .iter()
            .cloned()
            .map(|kind| Ok(Event { kind, span: 0..0 }))
    };
    let mut builder = base_markdown::DocumentBuilder::new();
    // Only whether the builder accepts the events is asked, so its session is dropped.
    let built = builder.consume(&mut events(), usize::MAX).and_then(|_| {
        builder.finish(
            String::new(),
            base_markdown::MarkdownOptions::default(),
            |_| (),
        )
    });
    let mut output = String::new();
    let rendered = render_events("", events(), &Options::default().compile, &mut output);
    (built, rendered)
}
