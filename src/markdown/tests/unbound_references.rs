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
    let document = document.edit(MarkdownOptions::default(), |mut editor| {
        let paragraph = editor.children(editor.root_id()).next().unwrap();
        let between = editor.children(paragraph).nth(2).unwrap();
        editor.detach(between).unwrap();
        support::session::normalize_and_commit(editor)
    });
    let written = to_markdown(&document).unwrap();
    assert_eq!(written, "x [^n][^m] z\n\n[^n]: n\n\n[^m]: m\n");
    let reparsed = support::normalized(Document::parse(written.as_str(), &options).unwrap());
    assert_eq!(names(&reparsed), names(&document));
    assert_eq!(names(&reparsed), ["^N", "^M"]);
    // A full reference whose label an edit made a call's.
    let document = Document::parse("[t][a]\n\n[a]: /a\n", &options).unwrap();
    fn link_in<'id>(tree: &impl Read<'id>) -> base_markdown::NodeId<'id> {
        let mut nodes = tree.root_node().descendants();
        let link = nodes.find(|node| matches!(node.kind(), EventKind::Start(Tag::Link(_))));
        link.unwrap().id()
    }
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
    // With unbound references, the options read no such reference, as the call after the text's
    // `]` is read in its place, so the edit is refused, and so is a change to those options of a
    // document that holds one (decided by the maintainer on 2026-12-30).
    let definitions = ParseOptions {
        unbound_references: false,
        ..ParseOptions::default()
    };
    document.edit(MarkdownOptions::default(), |mut editor| {
        let link = link_in(&editor);
        assert!(matches!(
            editor.set_kind(link, call.clone()),
            Err(base_markdown::stream::StreamError::InvalidValue)
        ));
        editor.set_parse_options(definitions.clone()).unwrap();
        editor.set_kind(link, call.clone()).unwrap();
        assert!(matches!(
            editor.set_parse_options(options.clone()),
            Err(base_markdown::stream::StreamError::InvalidValue)
        ));
        // The commit normalizes, which makes the reference, which binds nothing by definitions,
        // text; so the writer meets the tree that the edits leave built from events instead.
        assert_eq!(
            to_markdown(&editor.commit()).unwrap(),
            "\\[t]\\[^n]\n\n[a]: /a\n"
        );
    });
    let mut builder = base_markdown::DocumentBuilder::with_options(definitions);
    builder
        .consume(&mut events.into_iter(), usize::MAX)
        .unwrap();
    let document = builder
        .finish(
            parsed.source(),
            base_markdown::MarkdownOptions::default(),
            unsettled,
        )
        .unwrap();
    assert_eq!(to_markdown(&document).unwrap(), "[t][^n]\n\n[a]: /a\n");
}
