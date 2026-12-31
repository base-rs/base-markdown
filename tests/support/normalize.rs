// Released under the MIT License.
// Copyright, 2026-2027, by Samuel Williams.

//! Normalizing a document in a session, and asking whether that changes it.

use super::session;
use base_markdown::{Document, View};

/// `document`, normalized once in an editing session, checking that the commit's own normalize
/// then changes nothing (`session::normalize_and_commit`).
///
/// # Panics
/// Where normalizing the normalized tree changes it, which contract 3.2 rules out.
pub fn normalized<S: AsRef<str>>(document: Document<S>) -> Document<S> {
    session::edit(document, session::normalize_and_commit)
}

/// Whether normalizing `document` changes nothing, as normalizing a normalized tree does
/// (contract 3.2): a clone of it, normalized in a session whose view is then read, holds the same
/// nodes, each with the same kind, span and links, and the attached tree's nodes the same syntax,
/// so not the tree, not an ID and not a value changes.
pub fn unchanged_by_normalize<S: AsRef<str> + Clone>(document: &Document<S>) -> bool {
    session::edit(document.clone(), |mut editor| {
        session::normalize_unchanged(&mut editor)
    })
}

/// Whether normalizing `document` changes at most how its text is split, as it does for a parsed
/// paragraph in a container, which holds its text split at each line ending, which normalizing
/// joins: the normalized tree is the same once adjacent text is joined (`fixture::canonical`).
pub fn joined_by_normalize<S: AsRef<str> + Clone>(document: &Document<S>) -> bool {
    super::fixture::canonical(&normalized(document.clone())) == super::fixture::canonical(document)
}

/// [`unchanged_by_normalize`] of the tree of `view`'s session, as the session leaves it, through a
/// copy of it built in a session of its own (`session::as_built`), so `view`'s is not normalized.
pub fn view_unchanged_by_normalize<S: AsRef<str>>(view: View<'_, '_, S>) -> bool {
    session::as_built(view, |mut copy| session::normalize_unchanged(&mut copy))
}
