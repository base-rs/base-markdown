// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! The helpers that `tests/markdown_serializer_literal_edits.rs` and the crate's tests taken from
//! it, `src/markdown/tests/markdown_serializer_literal_edits.rs`, share, which each includes, so
//! that each is written once.

#![allow(dead_code)]

use crate::support;
use crate::support::fixture::canonical;
use crate::support::session::Read;
use base_markdown::stream::{EventKind, Tag};
use base_markdown::{Document, LinkForm, NodeId, NodeSyntax, ParseOptions};
use pretty_assertions::assert_eq;

pub(crate) fn parse(source: &str) -> Document<String> {
    Document::parse(source.to_owned(), &ParseOptions::gfm()).unwrap()
}

pub(crate) fn links(document: &impl Read) -> Vec<NodeId> {
    document
        .descendants(document.root_id())
        .filter(|&id| {
            matches!(
                document.node(id).unwrap().kind(),
                EventKind::Start(Tag::Link { .. })
            )
        })
        .collect()
}

pub(crate) fn paragraphs(document: &impl Read) -> Vec<NodeId> {
    document
        .children(document.root_id())
        .filter(|&id| {
            matches!(
                document.node(id).unwrap().kind(),
                EventKind::Start(Tag::Paragraph { .. })
            )
        })
        .collect()
}

pub(crate) fn markdown(document: &Document<String>) -> String {
    support::fixture::to_markdown(document).unwrap()
}

/// Serializing an edited tree gives `expected`, which reads back as the same tree and serializes
/// back to itself.
pub(crate) fn assert_serializes(document: &Document<String>, expected: &str) {
    let markdown = markdown(document);
    assert_eq!(markdown, expected);
    let reparsed = parse(&markdown);
    assert_eq!(canonical(&reparsed), canonical(document), "{markdown:?}");
    assert_eq!(self::markdown(&reparsed), markdown);
}

pub(crate) fn bare() -> Option<NodeSyntax<'static>> {
    Some(NodeSyntax::Link {
        form: LinkForm::Bare,
    })
}
