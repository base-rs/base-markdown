// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! The crate's tests that need a document that normalizing would change and that the parser does
//! not give, other than the writer's (`markdown::tests`): as the source of a copy
//! (`Editor::insert_from`, `Editor::replace_heading_section`) or serialized. No public path but
//! deserialization gives one:
//! `AstBuilder::finish` gives an editing session, whose commit normalizes its tree. So these tests,
//! which the integration tests held until then, are the crate's own: each builds its document as
//! they did, through the shared rebuild of a session's tree (`support::session::as_built`), or from
//! events, and ends that session without its commit (`Editor::end`).

pub(crate) mod contract;
mod document;
pub(crate) mod insert_from;
// The timing tests of `tests/linear_time.rs`.
mod timing;

use crate::support;
use base_markdown::{Document, Editor, View};

/// The tree of `view`'s root as a document of its own, as `support::session::as_built` rebuilds it,
/// not normalized, as the session that rebuild opens is ended without its commit.
pub(crate) fn as_built<S: AsRef<str>>(view: View<'_, S>) -> Document<String> {
    support::unsettled::end(support::session::as_built(view))
}

/// The tree of `node`, a fixture, as a document, not normalized, as its session is ended without
/// its commit (`support::fixture::Node::editor`).
pub(crate) fn built(node: &support::fixture::Node) -> Document {
    support::unsettled::end(node.editor())
}

/// End `editor` without its commit, giving its tree as it is, not normalized.
pub(crate) fn unsettled<S: AsRef<str>>(editor: Editor<S>) -> Document<S> {
    support::unsettled::end(editor)
}

// The helpers that these tests and `markdown::tests` share with the integration tests they were
// taken from, one file for each (`tests/helpers/`), compiled once for both.
#[path = "../tests/helpers"]
pub(crate) mod helpers {
    pub(crate) mod content_model;
    pub(crate) mod contract;
    pub(crate) mod document;
    pub(crate) mod document_bindings;
    pub(crate) mod document_normalize;
    pub(crate) mod editor_attention;
    pub(crate) mod insert_from;
    pub(crate) mod markdown_document;
    pub(crate) mod markdown_serializer_attention_plan;
    pub(crate) mod markdown_serializer_dialect;
    pub(crate) mod markdown_serializer_line_ending;
    pub(crate) mod markdown_serializer_link_reference;
    pub(crate) mod markdown_serializer_literal_edits;
    pub(crate) mod markdown_serializer_nesting;
    pub(crate) mod markdown_serializer_table;
    #[path = "linear_time.rs"]
    pub(crate) mod timing;
    pub(crate) mod unbound_references;
}
