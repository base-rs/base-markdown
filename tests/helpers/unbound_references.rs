// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! The helpers that `tests/unbound_references.rs` and the crate's tests taken from it,
//! `src/markdown/tests/unbound_references.rs`, share, which each includes, so that each is written
//! once.

#![allow(dead_code)]

use base_markdown::stream::{EventKind, Tag, Target};
use base_markdown::Document;

/// The references and footnote calls of `document`, each with its kind and label.
pub(crate) fn names<S: AsRef<str>>(document: &Document<S>) -> Vec<String> {
    let source = document.source();
    document
        .descendants(document.root())
        .filter_map(|id| match &document.node(id).unwrap().kind {
            EventKind::Start(Tag::Link(Target::Reference(reference)))
            | EventKind::Start(Tag::Image(Target::Reference(reference))) => Some(format!(
                "{:?} {}",
                reference.kind,
                reference.label.resolve(source).unwrap()
            )),
            EventKind::FootnoteReference { identifier, .. } => {
                Some(format!("^{}", identifier.resolve(source).unwrap()))
            }
            _ => None,
        })
        .collect()
}
