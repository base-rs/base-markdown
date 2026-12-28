// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! The tests of `tests/content_model.rs` that write a tree that is not normalized (`super`).

#[allow(unused_imports)]
use super::{as_built, built, unsettled};
use crate::support;
use crate::tests::helpers::content_model::{build_and_render, document_start, empty, first};
use base_markdown::{
    stream::{EventKind, Tag, TagKind, Text},
    Document, ParseOptions,
};
use support::fixture::to_markdown;
use support::round_trip::assert_refused_and_rendered;
use support::session::{edit, Read};
use support::unchanged_by_normalize;

#[test]
fn a_task_item_without_a_first_paragraph_has_no_checkbox() {
    let document = empty();
    let root = document.root();
    let mut document = edit(document);
    let list = document
        .append_child(
            root,
            EventKind::Start(Tag::List {
                start: None,
                tight: true,
            }),
        )
        .unwrap();
    let task = EventKind::Start(Tag::Item {
        checked: Some(true),
        spread: false,
    });
    let item = document.append_child(list, task.clone()).unwrap();
    document
        .append_child(
            item,
            EventKind::CodeBlock {
                value: Text::Literal("a\n"),
                info: None,
                fence: None,
                unclosed: false,
            },
        )
        .unwrap();
    document.append_child(list, task).unwrap();
    assert!(!document.view().html().contains("checkbox"));
    let unsettled = as_built(document.view());
    let markdown = to_markdown(&unsettled).unwrap();
    assert!(!markdown.contains('['), "{:?}", markdown);
    assert!(!unchanged_by_normalize(&unsettled));
    let document = document.commit();
    assert!(document.descendants(document.root()).all(|id| !matches!(
        document.node(id).unwrap().kind,
        EventKind::Start(Tag::Item {
            checked: Some(_),
            ..
        })
    )));
}

// A table cell is one line, so it holds no soft or hard break at any depth, which the parser never
// reads there, on every path (#214).
// A table cell is one line, so it has no spelling for a soft or hard break at any depth, which the
// parser never reads there (#214). The rule looks at ancestors, so it is one of spellability
// (contract 1.2): every path adds the break, the writer refuses it, and the renderer writes it.
#[test]
fn a_break_inside_a_table_cell_is_added_and_refused_when_written() {
    for line_break in [
        EventKind::HardBreak,
        EventKind::SoftBreak(Text::Literal("\n")),
    ] {
        let document = Document::parse("| a |\n| - |\n".to_owned(), &ParseOptions::gfm()).unwrap();
        let table = first(&document, document.root());
        let cell = first(&document, first(&document, first(&document, table)));
        let root = document.root();
        let mut document = edit(document);
        let emphasis = document
            .append_child(cell, EventKind::Start(Tag::Emphasis))
            .unwrap();
        document
            .append_child(emphasis, EventKind::Text(Text::Literal("b")))
            .unwrap();
        document.append_child(emphasis, line_break.clone()).unwrap();
        document
            .append_child(emphasis, EventKind::Text(Text::Literal("d")))
            .unwrap();
        // A subtree that holds one is attached there too.
        let paragraph = document
            .append_child(root, EventKind::Start(Tag::Paragraph))
            .unwrap();
        let strong = document
            .append_child(paragraph, EventKind::Start(Tag::Strong))
            .unwrap();
        document
            .append_child(strong, EventKind::Text(Text::Literal("c")))
            .unwrap();
        document.append_child(strong, line_break.clone()).unwrap();
        document
            .append_child(strong, EventKind::Text(Text::Literal("e")))
            .unwrap();
        document.attach(emphasis, strong, None).unwrap();
        assert_refused_and_rendered(&as_built(document.view()));
        let (built, rendered) = build_and_render(&[
            document_start(None),
            EventKind::Start(Tag::Table {
                alignments: Box::new([base_markdown::AlignKind::None]),
            }),
            EventKind::Start(Tag::TableHead),
            EventKind::Start(Tag::TableRow),
            header_cell(),
            EventKind::Start(Tag::Delete),
            line_break,
            EventKind::End(TagKind::Delete),
            EventKind::End(TagKind::TableCell),
            EventKind::End(TagKind::TableRow),
            EventKind::End(TagKind::TableHead),
            EventKind::End(TagKind::Table),
            EventKind::End(TagKind::Document),
        ]);
        assert!(built.is_ok(), "{:?}", built);
        assert!(rendered.is_ok(), "{:?}", rendered);
    }
}

#[cfg(feature = "serde")]
#[test]
fn a_serialized_break_in_a_table_cell_is_read_and_refused_when_written() {
    let document = Document::parse("| *a* b |\n| - |\n".to_owned(), &ParseOptions::gfm()).unwrap();
    let mut wire = serde_json::to_value(&document).unwrap();
    let text = wire["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .rposition(|node| node["kind"].get("Text").is_some())
        .unwrap();
    wire["nodes"][text]["kind"] = serde_json::json!("HardBreak");
    let document = serde_json::from_value::<Document>(wire).unwrap();
    assert_refused_and_rendered(&document);
}

fn header_cell() -> EventKind<'static> {
    EventKind::Start(Tag::TableCell)
}
