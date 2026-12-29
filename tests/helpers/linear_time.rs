// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! The helpers that `tests/linear_time.rs` and the crate's tests taken from it,
//! `src/markdown/tests/timing.rs` and `src/tests/timing.rs`, share, which each includes, so that
//! each is written once.

#![allow(dead_code)]

use crate::support::session::Read;
use base_markdown::stream::{EventKind, Tag};
use base_markdown::{Document, NodeId, ParseOptions};

pub(crate) fn parse(source: &str) -> Document {
    Document::parse(source.to_owned(), &ParseOptions::default()).unwrap()
}

/// The children of `id` whose kind `keep` accepts.
pub(crate) fn children<'id>(
    document: &impl Read<'id>,
    id: NodeId<'id>,
    keep: fn(&EventKind<'_>) -> bool,
) -> Vec<NodeId<'id>> {
    document
        .children(id)
        .filter(|&child| keep(document.node(child).unwrap().kind()))
        .collect()
}

pub(crate) fn paragraph(kind: &EventKind<'_>) -> bool {
    matches!(kind, EventKind::Start(Tag::Paragraph { .. }))
}
