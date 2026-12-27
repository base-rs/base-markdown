// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! The writer's tests on trees that are not normalized and that the parser does not give, as
//! only a producer's events or edits make. No public path but deserialization gives the writer
//! such a tree: `AstBuilder::finish` gives an editing session, whose commit normalizes it, and a
//! session's view writes no Markdown. So these tests, which the integration tests held
//! until then, are the crate's own, as are the others that need such a document (`crate::tests`),
//! whose helpers they share: each builds its tree as they did, through the shared rebuild of a
//! session's tree (`support::session::as_built`) or a fixture's session
//! (`support::fixture::Node::editor`), and ends that session without its commit (`Editor::end`).

mod content_model;
mod contract;
mod document;
mod document_bindings;
mod document_normalize;
mod editor_attention;
mod insert_from;
mod markdown_document;
mod markdown_renderer;
mod markdown_serializer_attention_plan;
mod markdown_serializer_blockquote;
mod markdown_serializer_break;
mod markdown_serializer_dialect;
mod markdown_serializer_html;
mod markdown_serializer_image_reference;
mod markdown_serializer_inline_code;
mod markdown_serializer_line_ending;
mod markdown_serializer_link_reference;
mod markdown_serializer_list_item;
mod markdown_serializer_literal_edits;
mod markdown_serializer_nesting;
mod markdown_serializer_table;
mod table;
// The timing tests of `tests/linear_time.rs`.
mod timing;
mod unbound_references;

pub(crate) use crate::tests::{as_built, built, unsettled};
