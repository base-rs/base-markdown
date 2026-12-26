// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

#![allow(dead_code)]

pub mod corpus;
pub mod fixture;
pub mod linear;
pub mod parallel;
pub mod round_trip;

use base_markdown::Document;

/// Whether normalizing `document` changes nothing, as normalizing a normalized tree does
/// (contract 3.2): a clone of it, normalized, holds the same nodes, each with the same kind, span
/// and links, and the attached tree's nodes the same syntax, so not the tree, not an ID and not a
/// value changes.
pub fn unchanged_by_normalize<S: AsRef<str> + Clone>(document: &Document<S>) -> bool {
    let mut normalized = document.clone();
    normalized.normalize();
    normalized.slots().len() == document.slots().len()
        && normalized
            .slots()
            .zip(document.slots())
            .all(|slots| match slots {
                (Some(after), Some(before)) => {
                    (after.parent(), after.first_child(), after.next_sibling())
                        == (before.parent(), before.first_child(), before.next_sibling())
                        && after.span == before.span
                        && after.kind == before.kind
                }
                (after, before) => after.is_none() && before.is_none(),
            })
        && document
            .descendants(document.root())
            .all(|id| normalized.syntax(id) == document.syntax(id))
}
