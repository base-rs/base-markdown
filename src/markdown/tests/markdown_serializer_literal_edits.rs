// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! The tests of `tests/markdown_serializer_literal_edits.rs` that write a tree that is not normalized (`super`).

#[allow(unused_imports)]
use super::{as_built, built, unsettled};
use crate::support::session::Read;
use crate::tests::helpers::markdown_serializer_literal_edits::{
    assert_serializes, bare, links, paragraphs, parse,
};
use base_markdown::stream::Target;
use base_markdown::stream::{EventKind, Tag, Text};
use base_markdown::{Document, MarkdownOptions, NodeRef};
use pretty_assertions::assert_eq;

/// The links of a committed `document`, in document order, as `links` finds a session's.
fn document_links(document: &Document<String>) -> Vec<NodeRef<'_>> {
    document
        .root()
        .descendants()
        .filter(|node| matches!(node.kind(), EventKind::Start(Tag::Link { .. })))
        .collect()
}

#[test]
fn constructed_links_are_explicit() {
    for (destination, text, expected) in [
        ("", None, "www.a.b\n\n[]()\n"),
        ("", Some(""), "www.a.b\n\n[]()\n"),
        ("http://", None, "www.a.b\n\n[](http://)\n"),
        ("http://", Some(""), "www.a.b\n\n[](http://)\n"),
        (
            "https://www.c.d",
            Some("www.c.d"),
            "www.a.b\n\n[www.c.d](https://www.c.d)\n",
        ),
        (
            "https://c.d",
            Some("https://c.d"),
            "www.a.b\n\n[https://c.d](https://c.d)\n",
        ),
    ] {
        let document = parse("www.a.b\n");
        document.edit(MarkdownOptions::default(), |mut editor| {
            let root = editor.root_id();
            let paragraph = editor
                .append_child(root, EventKind::Start(Tag::Paragraph))
                .unwrap();
            let link = editor
                .append_child(
                    paragraph,
                    EventKind::Start(Tag::Link(Target::Resource {
                        destination: Text::from(destination.to_owned()),
                        title: None,
                    })),
                )
                .unwrap();
            if let Some(text) = text {
                editor
                    .append_child(link, EventKind::Text(Text::from(text.to_owned())))
                    .unwrap();
            }
            assert!(editor.view().node(link).unwrap().syntax().is_none());
            // The writer meets the empty text, which normalizing removes, in a copy of the tree.
            assert_serializes(&as_built(editor.view()), expected);
        });
    }
}

#[test]
fn bare_links_in_table_cells_with_a_pipe_stay_bare() {
    let document = parse("www.a.b/x|y\n\n| a |\n| - |\n| b |\n");
    let document = document.edit(MarkdownOptions::default(), |mut editor| {
        let link = links(&editor)[0];
        let cell = editor
            .descendants(editor.root_id())
            .filter(|&id| {
                matches!(
                    editor.node(id).unwrap().kind(),
                    EventKind::Start(Tag::TableCell)
                )
            })
            .last()
            .unwrap();
        let text = editor.children(cell).next().unwrap();
        let paragraph = paragraphs(&editor)[0];
        editor.detach(text).unwrap();
        editor.attach(cell, link, None).unwrap();
        editor.detach(paragraph).unwrap();
        assert_eq!(editor.view().node(link).unwrap().syntax(), bare());
        // The writer meets the separator before the table, which normalizing removes, in a copy of
        // the tree, whose link keeps the form that its source shows.
        as_built(editor.view())
    });
    assert_eq!(document_links(&document)[0].syntax(), bare());
    assert_serializes(
        &document,
        // The literal there reads `\\|` as `|`, as cmark-gfm does (#477).
        "| a |\n| --- |\n| www.a.b/x\\|y |\n",
    );
}

#[test]
fn empty_text_after_a_bare_link_writes_nothing_beside_it() {
    let document = parse("www.a.b\n");
    document.edit(MarkdownOptions::default(), |mut editor| {
        let paragraph = paragraphs(&editor)[0];
        let link = links(&editor)[0];
        let empty = editor
            .append_child(paragraph, EventKind::Text(Text::from(String::new())))
            .unwrap();
        assert_eq!(
            editor
                .view()
                .node(paragraph)
                .unwrap()
                .children()
                .map(|node| node.id())
                .collect::<Vec<_>>(),
            [link, empty]
        );
        // The writer meets the empty text, which normalizing removes, in a copy of the tree.
        assert_serializes(&as_built(editor.view()), "www.a.b\n");
    });
}

#[test]
fn text_moved_after_strong_around_a_bare_link_makes_it_fall_back() {
    let document = parse("**bold www.x.y**\n\n-x\n");
    document.edit(MarkdownOptions::default(), |mut editor| {
        let paragraphs = paragraphs(&editor);
        let moved = editor.children(paragraphs[1]).next().unwrap();
        editor.detach(moved).unwrap();
        editor.attach(paragraphs[0], moved, None).unwrap();
        editor.detach(paragraphs[1]).unwrap();
        // The writer meets the two separators in a row, which normalizing joins, in a copy of the
        // tree.
        assert_serializes(
            &as_built(editor.view()),
            "**bold [www.x.y](https://www.x.y)**-x\n",
        );
    });
}

#[test]
fn literal_autolinks_moved_into_image_text_are_written_explicitly() {
    // No literal forms while a link or image opener is pending, so a bare link moved into image
    // text keeps its form but is written explicitly, which reads back as the same link.
    let document = parse("![x ](i)\n\nwww.a.b\n");
    let document = document.edit(MarkdownOptions::default(), |mut editor| {
        let image = editor
            .descendants(editor.root_id())
            .find(|&id| {
                matches!(
                    editor.node(id).unwrap().kind(),
                    EventKind::Start(Tag::Image { .. })
                )
            })
            .unwrap();
        let link = links(&editor)[0];
        let paragraph = paragraphs(&editor)[1];
        editor.attach(image, link, None).unwrap();
        editor.detach(paragraph).unwrap();
        assert_eq!(editor.view().node(link).unwrap().syntax(), bare());
        // The writer meets the two separators in a row, which normalizing joins, in a copy of the
        // tree, whose link keeps the form that its source shows.
        as_built(editor.view())
    });
    assert_eq!(document_links(&document)[0].syntax(), bare());
    assert_serializes(&document, "![x [www.a.b](https://www.a.b)](i)\n");
}
