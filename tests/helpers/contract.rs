// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! The helpers that `tests/contract.rs` and the crate's tests taken from it,
//! `src/markdown/tests/contract.rs` and `src/tests/contract.rs`, share, which each includes, so
//! that each is written once.

#![allow(dead_code)]

use crate::support;
use crate::support::session::Read;
use base_markdown::{
    stream::{Event, EventKind, StreamError, Tag, TagKind, Text},
    CompileOptions, Document, Editor, NodeId, ParseOptions,
};

pub(crate) fn parse(source: &str) -> Document<&str> {
    Document::parse(source, &ParseOptions::default()).unwrap()
}

pub(crate) fn html<S: AsRef<str>>(document: &Document<S>) -> String {
    let mut output = String::new();
    document
        .render_html(&CompileOptions::default(), &mut output)
        .unwrap();
    output
}

pub(crate) fn normalized(source: &str) -> Document<&str> {
    support::normalized(parse(source))
}

pub(crate) fn first<'id>(document: &impl Read<'id>, id: NodeId<'id>) -> NodeId<'id> {
    document.children(id).next().unwrap()
}

/// The first node in document order, attached, that `matches`.
pub(crate) fn find<'id>(
    document: &impl Read<'id>,
    matches: impl Fn(&EventKind) -> bool,
) -> NodeId<'id> {
    document
        .descendants(document.root_id())
        .find(|&id| matches(document.node(id).unwrap().kind()))
        .unwrap()
}

pub(crate) fn all<'id>(
    document: &impl Read<'id>,
    matches: impl Fn(&EventKind) -> bool,
) -> Vec<NodeId<'id>> {
    document
        .descendants(document.root_id())
        .filter(|&id| matches(document.node(id).unwrap().kind()))
        .collect()
}

pub(crate) fn is_paragraph(kind: &EventKind) -> bool {
    matches!(kind, EventKind::Start(Tag::Paragraph { .. }))
}

pub(crate) fn is_item(kind: &EventKind) -> bool {
    matches!(kind, EventKind::Start(Tag::Item { .. }))
}

pub(crate) fn text(value: &'static str) -> EventKind<'static> {
    EventKind::Text(Text::Literal(value))
}

pub(crate) fn paragraph() -> EventKind<'static> {
    EventKind::Start(Tag::Paragraph)
}

/// Assert that `edit` fails with `error` and changes nothing (6.1): not the document, and not the
/// session's state, which a session in which no edit succeeded commits as it was.
pub(crate) fn assert_rejected<'id, S: AsRef<str> + core::fmt::Debug, T: core::fmt::Debug>(
    editor: &mut Editor<'id, S>,
    error: StreamError,
    edit: impl FnOnce(&mut Editor<'id, S>) -> Result<T, StreamError>,
) {
    // The session's bindings are built first, so that an edit that reads them builds none.
    editor.resolution();
    let before = format!("{:?}", editor);
    let result = edit(editor);
    assert!(
        matches!(&result, Err(found) if core::mem::discriminant(found) == core::mem::discriminant(&error)),
        "expected {:?}, got {:?}",
        error,
        result
    );
    assert_eq!(
        format!("{:?}", editor),
        before,
        "a failed edit changed the document"
    );
}

/// A paragraph of `kinds`, built rather than parsed, in the session that `session` is given.
pub(crate) fn built_paragraph<R>(
    kinds: Vec<EventKind<'static>>,
    session: impl for<'id> FnOnce(base_markdown::Editor<'id, &'static str>) -> R,
) -> R {
    let mut events = vec![
        EventKind::Start(Tag::Document {
            line_ending: None,
            frontmatter: None,
        }),
        EventKind::Start(Tag::Paragraph),
    ];
    events.extend(kinds);
    events.extend([
        EventKind::End(TagKind::Paragraph),
        EventKind::End(TagKind::Document),
    ]);
    let mut builder = base_markdown::DocumentBuilder::new();
    builder
        .consume(
            &mut events
                .into_iter()
                .map(|kind| Ok(Event { kind, span: 0..0 })),
            usize::MAX,
        )
        .unwrap();
    builder
        .finish("", base_markdown::MarkdownOptions::default(), session)
        .unwrap()
}
