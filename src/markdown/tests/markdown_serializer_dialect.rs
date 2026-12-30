// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! The tests of `tests/markdown_serializer_dialect.rs` that write a tree that is not normalized (`super`).

#[allow(unused_imports)]
use super::{as_built, built, unsettled};
use crate::support;
use crate::tests::helpers::markdown_serializer_dialect::{heading, options, unwritable};
use base_markdown::{
    stream::{EventKind, Tag, Text},
    Document, MarkdownOptions, ParseOptions,
};
use pretty_assertions::assert_eq;
use support::fixture::to_markdown;
use support::round_trip::{round_trip, Outcome};
use support::session::Read;
use support::unchanged_by_normalize;

/// A heading ending in a hard break has no spelling until normalized (#271).
#[test]
fn headings_without_spelling() {
    let options = ParseOptions::default();
    let document = heading(
        &options,
        vec![EventKind::Text(Text::Literal("ab")), EventKind::HardBreak],
        unsettled,
    );
    assert!(unwritable(&document));
    let document = support::normalized(document);
    let markdown = to_markdown(&document).unwrap();
    assert_eq!(markdown, "# ab\n");
    assert!(heading(
        &ParseOptions::default(),
        vec![EventKind::HardBreak],
        |editor| unwritable(&unsettled(editor))
    ));
}

/// An HTML block of kinds 1–5 that its last line does not close takes the blocks after it, so it
/// has no spelling there, and `normalize` closes it with a line of its end condition (#191).
#[test]
fn unclosed_html_blocks() {
    for (source, expected) in [
        ("<pre>\n", "<pre>\n</pre>\n\na\n"),
        ("- <PRE>\n- b\n", "- <PRE>\n  </PRE>\n  a\n- b\n"),
        ("> <!-- x\n", "> <!-- x\n> -->\n>\n> a\n"),
        ("<?\n", "<?\n?>\n\na\n"),
        ("<!A\n", "<!A\n>\n\na\n"),
        ("<![CDATA[\n", "<![CDATA[\n]]>\n\na\n"),
    ] {
        let document = Document::parse(String::from(source), &ParseOptions::default()).unwrap();
        let document = document.edit(MarkdownOptions::default(), |mut editor| {
            let html = editor
                .descendants(editor.root_id())
                .find(|&id| matches!(editor.node(id).unwrap().kind(), EventKind::Html { .. }))
                .unwrap();
            let parent = editor.node(html).unwrap().parent().unwrap().id();
            let item = matches!(
                editor.node(parent).unwrap().kind(),
                EventKind::Start(Tag::Item { .. })
            );
            // The line ending a tight item renders between its blocks is a separator's.
            if item {
                editor
                    .append_child(
                        parent,
                        EventKind::Separator {
                            value: Text::Literal("\n"),
                            conditional: false,
                        },
                    )
                    .unwrap();
            }
            let paragraph = editor
                .append_child(parent, EventKind::Start(Tag::Paragraph))
                .unwrap();
            editor
                .append_child(paragraph, EventKind::Text(Text::Literal("a")))
                .unwrap();
            // The writer and `normalize` meet the tree as the edits built it in a copy of it.
            let built = as_built(editor.view());
            assert!(unwritable(&built), "{:?}", source);
            assert!(!unchanged_by_normalize(&built), "{:?}", source);
            editor.commit()
        });
        assert!(unchanged_by_normalize(&document), "{:?}", source);
        assert_eq!(to_markdown(&document).unwrap(), expected, "{:?}", source);
        assert!(
            matches!(
                round_trip(document, &MarkdownOptions::default(), false),
                Outcome::Pass
            ),
            "{:?} does not round trip",
            source
        );
    }
}

/// With footnotes, a link reference definition whose label reads as a footnote definition's, as
/// `[^n]`, has no spelling but as the continuation line of the link reference definition before
/// it, through the separators between them, which the writer writes nothing for there. Whether
/// one has a spelling depends on its siblings, so edits and options accept one anywhere, the
/// writer refuses one elsewhere in a tree that is not normalized, which still serializes and
/// rebuilds (#281), and the commit removes one there, once each reference bound to it is a
/// resource (`RemoveCaretDefinition`), decided by the maintainer on 2026-12-30.
#[test]
fn a_caret_definition_is_written_only_after_a_definition() {
    let definition = |label: &'static str| EventKind::Definition {
        label: Text::Literal(label),
        destination: Text::Literal("#"),
        title: None,
    };
    let unwritable = |document: &Document| {
        to_markdown(document).map_err(|error| error.rule_id) == Err("unwritable-node")
    };
    // Appended after a definition, through separators, it is written as its continuation line.
    let document = Document::parse("p\n".to_owned(), &ParseOptions::default()).unwrap();
    document.edit(MarkdownOptions::default(), |mut editor| {
        let root = editor.root_id();
        let before = editor.append_child(root, definition("a")).unwrap();
        for _ in 0..2 {
            let separator = EventKind::Separator {
                value: Text::Literal("\n"),
                conditional: false,
            };
            editor.append_child(root, separator).unwrap();
        }
        let caret = editor.append_child(root, definition("^n")).unwrap();
        // The writer meets the separators, which normalizing removes, in a copy of the tree that the
        // edits built.
        assert_eq!(
            to_markdown(&as_built(editor.view())).unwrap(),
            "p\n\n[a]: #\n    [^n]: #\n"
        );
        // After a paragraph, it is refused, relabelled too.
        editor.detach(before).unwrap();
        assert!(unwritable(&as_built(editor.view())));
        editor.set_kind(caret, definition("^m")).unwrap();
        let document = as_built(editor.view());
        assert!(unwritable(&document));
        // The tree as the edits built it still rebuilds from its events.
        let mut builder = base_markdown::DocumentBuilder::new();
        builder
            .consume(&mut editor.view().events(), usize::MAX)
            .unwrap();
        builder
            .finish(
                editor.view().source(),
                base_markdown::MarkdownOptions::default(),
                unsettled,
            )
            .unwrap();
    });
    // First in a container, the commit removes it.
    let item = Document::parse("- [c]: /v\n".to_owned(), &ParseOptions::default()).unwrap();
    let item = item.edit(MarkdownOptions::default(), |mut editor| {
        let first = editor
            .descendants(editor.root_id())
            .find(|&id| {
                matches!(
                    editor.node(id).unwrap().kind(),
                    EventKind::Definition { .. }
                )
            })
            .unwrap();
        editor.set_kind(first, definition("^b")).unwrap();
        editor.commit()
    });
    assert_eq!(to_markdown(&item).unwrap(), "-\n");
    // Without footnotes, it is an ordinary definition, written anywhere, and turning them on
    // makes it one that only a definition before it writes, which the commit removes elsewhere.
    for (source, written) in [
        ("x\n\n[^n]: #\n", "x\n"),
        ("[a]: /u\n[^n]: #\n", "[a]: /u\n    [^n]: #\n"),
    ] {
        let off = Document::parse(source.to_owned(), &options(&["!footnote"])).unwrap();
        assert!(to_markdown(&off).is_ok(), "{:?}", source);
        let off = off.edit(MarkdownOptions::default(), |mut editor| {
            editor.set_parse_options(ParseOptions::default()).unwrap();
            editor.commit()
        });
        assert_eq!(to_markdown(&off).unwrap(), written);
    }
}
