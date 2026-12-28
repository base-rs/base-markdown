// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! The helpers that `tests/document_bindings.rs` and the crate's tests taken from it,
//! `src/markdown/tests/document_bindings.rs`, share, which each includes, so that each is written
//! once.

#![allow(dead_code)]

use crate::support::fixture::canonical;
use crate::support::session::{commit_unchanged, normalize_and_commit, Read};
use crate::support::unchanged_by_normalize;
use base_markdown::{
    markdown::to_markdown,
    stream::{Event, EventKind},
    to_html, Document, Editor, EventParser, NodeId, ParseOptions, View,
};

pub(crate) fn parse(source: &str) -> Document {
    Document::parse(source.to_owned(), &ParseOptions::gfm()).unwrap()
}

/// What the helpers read of a tree beyond `Read`, a document's or the one that a session's view
/// reads, so that a session's tree is read before its commit, which frees what it detaches and
/// normalizes it: where a label's definition is.
pub(crate) trait Lookup: Read {
    fn definition(&self, label: &str) -> Option<NodeId>;
}

impl<S: AsRef<str>> Lookup for Document<S> {
    fn definition(&self, label: &str) -> Option<NodeId> {
        self.resolve().definition(label)
    }
}

impl<S: AsRef<str>> Lookup for View<'_, S> {
    fn definition(&self, label: &str) -> Option<NodeId> {
        self.resolve().definition(label)
    }
}

// A session's tree, as its view reads it.
impl<S: AsRef<str>> Lookup for Editor<S> {
    fn definition(&self, label: &str) -> Option<NodeId> {
        self.view().definition(label)
    }
}

pub(crate) fn html(document: &impl Read) -> String {
    document.html_with(&base_markdown::Options::gfm().compile)
}

/// The first node of `document`'s attached tree, in document order, for which `find` holds.
pub(crate) fn find(document: &impl Lookup, find: impl Fn(&EventKind<'_>) -> bool) -> NodeId {
    document
        .descendants(document.root())
        .find(|&id| find(document.node(id).unwrap().kind()))
        .unwrap()
}

/// The definition of `label`, as the parser reads its label.
pub(crate) fn definition(document: &impl Lookup, label: &str) -> NodeId {
    document.definition(label).unwrap()
}

/// Normalize the tree of `editor`'s session once and commit it, checking that the commit's own
/// normalize then changes nothing, and write it as `reads_back` does, returning what was written.
pub(crate) fn round_trip(editor: Editor<String>) -> String {
    reads_back(normalize_and_commit(editor))
}

/// `round_trip` for a session whose tree is normalized once already, by `Editor::normalize` or
/// `support::session::normalize_unchanged`: the commit, whose own normalize is then the second, is checked to
/// change nothing.
pub(crate) fn round_trip_normalized(editor: Editor<String>) -> String {
    reads_back(commit_unchanged(editor))
}

/// Check that normalizing `document` changes nothing, write it, and check that it reads back as
/// the same tree and renders the same, and return what was written.
pub(crate) fn reads_back(document: Document) -> String {
    assert!(unchanged_by_normalize(&document));
    let written = to_markdown(&document).unwrap();
    let reparsed = parse(&written);
    assert_eq!(canonical(&reparsed), canonical(&document), "{:?}", written);
    assert_eq!(html(&reparsed), html(&document), "{:?}", written);
    assert_eq!(to_html(&written), html(&document), "{:?}", written);
    written
}

/// The events of `source`, from the parser, with `edit` applied to each.
pub(crate) fn parsed_events(source: &str, edit: impl Fn(&mut EventKind<'_>)) -> Vec<Event<'_>> {
    EventParser::new(source, &ParseOptions::gfm())
        .map(Result::unwrap)
        .map(|mut event| {
            edit(&mut event.kind);
            event
        })
        .collect()
}
