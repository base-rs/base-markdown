// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! The tests of `tests/markdown_document.rs` that write a tree that is not normalized (`super`).

#[allow(unused_imports)]
use super::{as_built, built, unsettled};
use crate::support;
use crate::tests::helpers::markdown_document::empty;
use base_markdown::{
    stream::{Event, EventKind, StreamError, Tag, Text},
    Document, DocumentBuilder, ParseOptions,
};
use support::fixture::{to_markdown, to_markdown_node};
use support::session::{edit, Read};

#[test]
fn serialized_fragments_support_table_sections_and_nonrendered_metadata() {
    let document = Document::parse(
        "| A | B |\n| --- | --- |\n| x | y |\n",
        &ParseOptions::gfm(),
    )
    .unwrap();
    for (tag, expected) in [
        (Tag::TableHead, "| A | B |\n"),
        (Tag::TableBody, "| x | y |\n"),
    ] {
        let node = document
            .root()
            .descendants()
            .find(|node| *node.kind() == EventKind::Start(tag.clone()))
            .unwrap();
        assert_eq!(
            to_markdown_node(&document, node, &Default::default()).unwrap(),
            expected
        );
    }
    for (kind, expected) in [
        (
            EventKind::FootnoteReference {
                identifier: Text::Literal("NOTE"),
                label: None,
            },
            "[^NOTE]",
        ),
        (
            EventKind::Separator {
                value: Text::Literal("\n\n"),
                conditional: false,
            },
            "",
        ),
    ] {
        // Built from events, as normalizing removes a separator alone in a root, and a commit
        // normalizes.
        let document = build(vec![
            EventKind::Start(Tag::Document {
                line_ending: None,
                frontmatter: None,
            }),
            kind,
            EventKind::End(base_markdown::stream::TagKind::Document),
        ]);
        let node = document.root().first_child().unwrap();
        assert_eq!(
            to_markdown_node(&document, node, &Default::default()).unwrap(),
            expected
        );
    }
}

#[test]
fn table_separator_metadata_does_not_add_empty_rows_or_cells() {
    use base_markdown::AlignKind;
    let document = empty();
    edit(document, |mut document| {
        let root = document.root_id();
        let table = document
            .append_child(
                root,
                EventKind::Start(Tag::Table {
                    alignments: Box::new([AlignKind::Left]),
                }),
            )
            .unwrap();
        let group = document
            .append_child(table, EventKind::Start(Tag::TableHead))
            .unwrap();
        let row = document
            .append_child(group, EventKind::Start(Tag::TableRow))
            .unwrap();
        let cell = document
            .append_child(row, EventKind::Start(Tag::TableCell))
            .unwrap();
        document
            .append_child(cell, EventKind::Text(Text::Literal("value")))
            .unwrap();
        let separator = || EventKind::Separator {
            value: Text::Literal("\n"),
            conditional: false,
        };
        // Separators sit between a table's parts and rows, where the parser writes them, and not in a
        // row or cell.
        for parent in [table, group] {
            document.append_child(parent, separator()).unwrap();
        }
        for parent in [row, cell] {
            assert!(matches!(
                document.append_child(parent, separator()),
                Err(StreamError::InvalidNesting)
            ));
        }
        assert_eq!(
            to_markdown(&as_built(document.view())).unwrap(),
            "| value |\n| :--- |\n"
        );
    });
}

#[test]
fn empty_item_paragraphs_and_code_without_info_serialize() {
    let document = empty();
    edit(document, |mut document| {
        let root = document.root_id();
        let list = document
            .append_child(
                root,
                EventKind::Start(Tag::List {
                    start: None,
                    tight: true,
                }),
            )
            .unwrap();
        let item = document
            .append_child(
                list,
                EventKind::Start(Tag::Item {
                    checked: None,
                    spread: false,
                }),
            )
            .unwrap();
        document
            .append_child(item, EventKind::Start(Tag::Paragraph))
            .unwrap();
        assert_eq!(to_markdown(&as_built(document.view())).unwrap(), "-\n");
    });
    let document = empty();
    edit(document, |mut document| {
        let root = document.root_id();
        document
            .append_child(
                root,
                EventKind::CodeBlock {
                    value: Text::Literal("x\n"),
                    info: None,
                    fence: None,
                    unclosed: false,
                },
            )
            .unwrap();
        assert_eq!(
            to_markdown(&as_built(document.view())).unwrap(),
            "```\nx\n```\n"
        );
    });
}

// A document of the events `kinds`, each with an empty span, built without normalizing them.
fn build(kinds: Vec<EventKind<'static>>) -> Document {
    let mut builder = DocumentBuilder::new();
    builder
        .consume(
            &mut kinds.into_iter().map(|kind| Ok(Event { kind, span: 0..0 })),
            usize::MAX,
        )
        .unwrap();
    builder
        .finish(
            String::new(),
            base_markdown::MarkdownOptions::default(),
            unsettled,
        )
        .unwrap()
}
