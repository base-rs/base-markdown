// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

#![allow(dead_code)]

pub mod corpus;
pub mod fixture;
pub mod linear;
pub mod parallel;
pub mod round_trip;
pub mod session;

use base_markdown::Document;

/// `document`, normalized once in an editing session, checking that the commit's own normalize
/// then changes nothing (`session::normalize_and_commit`).
///
/// # Panics
/// Where normalizing the normalized tree changes it, which contract 3.2 rules out.
pub fn normalized<S: AsRef<str>>(document: Document<S>) -> Document<S> {
    session::normalize_and_commit(session::edit(document))
}

/// Whether normalizing `document` changes nothing, as normalizing a normalized tree does
/// (contract 3.2): a clone of it, normalized in a session whose view is then read, holds the same
/// nodes, each with the same kind, span and links, and the attached tree's nodes the same syntax,
/// so not the tree, not an ID and not a value changes.
pub fn unchanged_by_normalize<S: AsRef<str> + Clone>(document: &Document<S>) -> bool {
    let mut editor = session::edit(document.clone());
    session::normalize_unchanged(&mut editor)
}
