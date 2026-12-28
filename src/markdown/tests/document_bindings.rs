// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! The tests of `tests/document_bindings.rs` that write a tree that is not normalized (`super`).

#[allow(unused_imports)]
use super::{as_built, built, unsettled};
use crate::support;
use crate::tests::helpers::document_bindings::{
    definition, html, parse, parsed_events, round_trip, round_trip_normalized,
};
use base_markdown::{
    markdown::to_markdown,
    stream::{EventKind, Reference, Tag, Target, Text},
    to_html, Document, DocumentBuilder, ParseOptions, ReferenceKind,
};
use support::session::{edit, Tree};

/// The edges of binding: footnote definitions with an edited identifier, labels that end with a
/// line ending, lookups of nodes that are not references, a renderer whose output fails, an
/// unbound shortcut whose text no longer fits its label, and a titled definition written outside
/// the subtree that uses it.
#[test]
fn binding_edges() {
    // A footnote definition can take an identifier another one has: coming first, it binds the
    // calls of the identifier, and the other is a copy.
    let document = parse("[^n] [^m]\n\n[^n]: note\n\n[^m]: other\n");
    let written = edit(document, |mut editor| {
        let note = editor
            .find(|kind| matches!(kind, EventKind::Start(Tag::FootnoteDefinition { .. })))
            .id();
        let renamed = EventKind::Start(Tag::FootnoteDefinition {
            identifier: Text::Value("M".into()),
            label: Some(Text::Value("m".into())),
        });
        let other = editor
            .view()
            .resolve()
            .footnote_definition("M")
            .unwrap()
            .id();
        editor.set_kind(note, renamed).unwrap();
        assert_eq!(
            editor
                .view()
                .resolve()
                .footnote_definition("M")
                .map(|node| node.id()),
            Some(note)
        );
        assert_ne!(other, note);
        assert!(!support::session::normalize_unchanged(&mut editor));
        round_trip_normalized(editor)
    });
    assert!(written.starts_with("\\[^n] [^m]\n"), "{:?}", written);

    // A label that ends with a line ending reads back with a space for it.
    let document = parse("[a][b\n]\n\n[b\n]: /u\n");
    let written = edit(document, |mut editor| {
        let b = definition(&editor, "b").id();
        editor.detach(b).unwrap();
        assert_eq!(html(&editor.view()), "<p>[a][b ]</p>\n");
        round_trip(editor)
    });
    assert_eq!(written, "\\[a]\\[b ]\n");

    // A resource leads where it says; a node that is not a link leads nowhere.
    let document = parse("[a](/r \"t\") b\n");
    let link = document.find(|kind| matches!(kind, EventKind::Start(Tag::Link(_))));
    assert_eq!(
        document.resolve().at(link).unwrap().destination(),
        Some(("/r", Some("t")))
    );
    assert_eq!(
        document.resolve().at(link).unwrap().destination(),
        Some(("/r", Some("t")))
    );
    let paragraph = document.root().first_child().unwrap();
    assert_eq!(
        document.resolve().at(paragraph).unwrap().destination(),
        None
    );

    // An unbound reference's text that fails to be written fails the render.
    struct Failing;
    impl std::fmt::Write for Failing {
        fn write_str(&mut self, value: &str) -> std::fmt::Result {
            if value.contains('[') {
                Err(std::fmt::Error)
            } else {
                Ok(())
            }
        }
    }
    let document = parse("[a]\n\n[a]: /u\n");
    edit(document, |mut editor| {
        let a = definition(&editor, "a").id();
        editor.detach(a).unwrap();
        assert!(editor
            .view()
            .render_html(&base_markdown::Options::gfm().compile, &mut Failing)
            .is_err());
    });

    // An unbound shortcut whose text is no longer its label is written as a full reference, which
    // reads back as the same text.
    let source = "[foo]\n\n[foo]: /u\n";
    let document = parse(source);
    edit(document, |mut editor| {
        let foo = definition(&editor, "foo").id();
        let text = editor.find(|kind| matches!(kind, EventKind::Text(_))).id();
        let link = editor
            .find(|kind| matches!(kind, EventKind::Start(Tag::Link(_))))
            .id();
        editor.detach(foo).unwrap();
        editor
            .set_kind(text, EventKind::Text(Text::Literal("bar")))
            .unwrap();
        assert_eq!(html(&editor.view()), "<p>[bar]</p>\n");
        // A session's tree is written only once committed, which makes the unbound reference text,
        // so what is written is the tree the edits leave given as the parsed events with the same
        // edits, which a builder keeps unbound: the reference to `label`, its text `bar`, and no
        // definition.
        let unbound = |label: Text<'static>| -> Document {
            let events: Vec<_> = parsed_events(source, |kind| match kind {
                EventKind::Start(Tag::Link(_)) => {
                    *kind = EventKind::Start(Tag::Link(Target::Reference(Box::new(Reference {
                        kind: ReferenceKind::Shortcut,
                        label: label.clone(),
                    }))));
                }
                EventKind::Text(_) => *kind = EventKind::Text(Text::Literal("bar")),
                _ => {}
            })
            .into_iter()
            .filter(|event| !matches!(event.kind, EventKind::Definition { .. }))
            .collect();
            let mut builder = DocumentBuilder::with_options(ParseOptions::gfm());
            builder
                .consume(&mut events.into_iter().map(Ok), usize::MAX)
                .unwrap();
            builder
                .finish(
                    String::from(source),
                    base_markdown::MarkdownOptions::default(),
                    unsettled,
                )
                .unwrap()
        };
        let built = unbound(Text::Literal("foo"));
        assert_eq!(html(&built), html(&editor.view()));
        assert_eq!(to_markdown(&built).unwrap(), "[bar][foo]\n");

        // One whose label is too long for a full reference to read back is written as one all the
        // same, as text reads back as text. Its label is then part of that text, which the document
        // does not render, so a document is normalized before it is written to read back as itself.
        let label = "a".repeat(1000);
        editor
            .set_kind(
                link,
                EventKind::Start(Tag::Link(Target::Reference(Box::new(Reference {
                    kind: ReferenceKind::Shortcut,
                    label: Text::Value(label.clone().into()),
                })))),
            )
            .unwrap();
        let built = unbound(Text::Value(label.clone().into()));
        let written = to_markdown(&built).unwrap();
        assert_eq!(written, format!("[bar][{}]\n", label));
        assert_eq!(to_html(&written), format!("<p>[bar][{}]</p>\n", label));
        assert_eq!(html(&editor.view()), "<p>[bar]</p>\n");
        assert_eq!(html(&built), html(&editor.view()));
        assert_eq!(round_trip(editor), "\\[bar]\n");
    });

    // A reference bound outside the written subtree is written as a resource with its title.
    let document = parse("[a]: /outer \"T\"\n\n> [a]\n");
    let quote = document.find(|kind| matches!(kind, EventKind::Start(Tag::BlockQuote)));
    assert_eq!(
        document
            .resolve()
            .at(quote)
            .unwrap()
            .to_markdown_node(&Default::default())
            .unwrap(),
        "> [a](/outer \"T\")\n"
    );
}
