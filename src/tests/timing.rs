// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! The tests of `tests/linear_time.rs` that need a document that normalizing would change (`super`).
//! They are all timing tests, run by `cargo bake test:linear-time` (design/linear-time.md), so
//! the file is compiled only under the cfg that it sets.

#![cfg(linear_time)]

use super::as_built;
use crate::support;
use crate::tests::helpers::timing::{children, paragraph, parse};
use base_markdown::stream::{EventKind, Tag};
use base_markdown::{Document, NodeId};
use support::linear::{assert_linear, timed};
use support::session::{edit, Read};

#[test]
fn copying_a_nest_of_links_is_linear() {
    // A copy is checked against its parent alone (contract 1.2), so copying a nest of links, each
    // in emphasis in the one before, takes time linear in its depth: a check that looked at a
    // node's ancestors, such as whether it is below a link, would walk the nest for each node.
    assert_linear("insert_from", 1 << 9, |depth| {
        let (source, paragraph) = nested_unbound_links(depth);
        let mut editor = edit(parse("a\n"));
        let root = editor.view().root().id();
        timed(|| {
            editor
                .insert_from(
                    root,
                    None,
                    &source,
                    [paragraph],
                    &base_markdown::InsertOptions::default(),
                )
                .unwrap();
        })
    });
    assert_linear("replace_heading_section", 1 << 9, |depth| {
        let (replacement, _) = nested_unbound_links(depth);
        let mut editor = edit(parse("# a\n\nb\n"));
        let root = editor.view().root().id();
        timed(|| {
            editor
                .replace_heading_section(root, 0, &replacement, true, false)
                .unwrap();
        })
    });
}

/// A paragraph of `depth` links that nothing binds, each holding emphasis that holds the next,
/// under a heading, built through the API, as a parse gives no link in a link, and given as
/// events, as the commit would unwrap the links and make them text.
fn nested_unbound_links(depth: usize) -> (Document, NodeId) {
    use base_markdown::stream::{Reference, Target, Text};
    let document = parse("# r\n\np\n");
    let mut editor = edit(document);
    let paragraph = children(&editor, editor.root(), paragraph)[0];
    let mut at = paragraph;
    for _ in 0..depth {
        let link = editor
            .append_child(
                at,
                EventKind::Start(Tag::Link(Target::Reference(Box::new(Reference {
                    kind: base_markdown::ReferenceKind::Shortcut,
                    label: Text::Literal("zz"),
                })))),
            )
            .unwrap();
        at = editor
            .append_child(link, EventKind::Start(Tag::Emphasis))
            .unwrap();
    }
    editor
        .append_child(at, EventKind::Text(Text::Literal("x")))
        .unwrap();
    (as_built(editor.view()), paragraph)
}
