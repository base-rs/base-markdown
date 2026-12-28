// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! The tests of `tests/unbound_references.rs` that write a tree that is not normalized (`super`).

#[allow(unused_imports)]
use super::{as_built, built, unsettled};
use crate::support;
use crate::tests::helpers::unbound_references::names;
use base_markdown::stream::{EventKind, Tag, Target};
use base_markdown::{to_markdown, Document, MarkdownOptions, Options, ParseOptions};
use pretty_assertions::assert_eq;
use support::session::Read;

/// Footnote calls that an edit puts next to each other are written so, and read back as calls,
/// which a full reference to a label that is a call's would not: with unbound references, such a
/// reference has no spelling.
#[test]
fn calls_next_to_each_other_and_labels_that_are_calls() {
    let options = Options::default().parse;
    let document = Document::parse("x [^n] y [^m] z\n\n[^n]: n\n\n[^m]: m\n", &options).unwrap();
    let mut editor = document.edit(MarkdownOptions::default());
    let paragraph = editor.children(editor.root()).next().unwrap();
    let between = editor.children(paragraph).nth(2).unwrap();
    editor.detach(between).unwrap();
    let document = support::session::normalize_and_commit(editor);
    let written = to_markdown(&document).unwrap();
    assert_eq!(written, "x [^n][^m] z\n\n[^n]: n\n\n[^m]: m\n");
    let reparsed = support::normalized(Document::parse(written.as_str(), &options).unwrap());
    assert_eq!(names(&reparsed), names(&document));
    assert_eq!(names(&reparsed), ["^N", "^M"]);
    // A full reference whose label an edit made a call's.
    let document = Document::parse("[t][a]\n\n[a]: /a\n", &options).unwrap();
    let link_in = |tree: &dyn Read| {
        tree.descendants(tree.root())
            .find(|&id| {
                matches!(
                    tree.node(id).unwrap().kind(),
                    EventKind::Start(Tag::Link(_))
                )
            })
            .unwrap()
    };
    let call = EventKind::Start(Tag::Link(Target::Reference(Box::new(
        base_markdown::stream::Reference {
            kind: base_markdown::ReferenceKind::Full,
            label: base_markdown::stream::Text::Literal("^n"),
        },
    ))));
    // The parsed tree's events with the link given the label, as the edit gives it, which the
    // tree's own events cannot carry once it has it, as they give a reference with no spelling
    // as its text.
    let parsed = document.clone();
    let events: Vec<_> = parsed
        .events()
        .map(|event| {
            let mut event = event.unwrap();
            if matches!(event.kind, EventKind::Start(Tag::Link(_))) {
                event.kind = call.clone();
            }
            Ok(event)
        })
        .collect();
    let mut editor = document.edit(MarkdownOptions::default());
    let link = link_in(&editor);
    editor.set_kind(link, call).unwrap();
    let document = editor.commit();
    assert_eq!(
        to_markdown(&document).unwrap_err().rule_id,
        "unwritable-node"
    );
    // By definitions, it is written full.
    let definitions = ParseOptions {
        unbound_references: false,
        ..ParseOptions::default()
    };
    let mut editor = document.clone().edit(MarkdownOptions::default());
    let link = link_in(&editor);
    editor.set_parse_options(definitions.clone()).unwrap();
    assert!(matches!(
        editor.view().node(link).unwrap().kind(),
        EventKind::Start(Tag::Link(_))
    ));
    // The commit normalizes, which makes the reference, which binds nothing by definitions,
    // text; so the writer meets the tree that the edits leave built from events instead.
    assert_eq!(
        to_markdown(&editor.commit()).unwrap(),
        "\\[t]\\[^n]\n\n[a]: /a\n"
    );
    let mut builder = base_markdown::DocumentBuilder::with_options(definitions);
    builder
        .consume(&mut events.into_iter(), usize::MAX)
        .unwrap();
    let document = builder
        .finish(parsed.source(), base_markdown::MarkdownOptions::default())
        .map(unsettled)
        .unwrap();
    assert_eq!(to_markdown(&document).unwrap(), "[t][^n]\n\n[a]: /a\n");
}
