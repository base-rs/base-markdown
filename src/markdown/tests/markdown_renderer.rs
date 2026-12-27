// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! The tests of `tests/markdown_renderer.rs` that write a tree that is not normalized (`super`).

#[allow(unused_imports)]
use super::{as_built, built, unsettled};
use crate::support;
use base_markdown::MarkdownOptions;
use pretty_assertions::assert_eq;
use support::fixture::{to_markdown as markdown, to_markdown_with_options};
use support::fixture::{
    AlignKind, Blockquote, Break, Code, Definition, Delete, Emphasis, FootnoteDefinition,
    FootnoteReference, Frontmatter, Heading, Html, Image, ImageReference, InlineCode, Link,
    LinkReference, List, ListItem, Node, Paragraph, ReferenceKind, Root, Table, TableCell,
    TableRow, Text, ThematicBreak,
};

#[test]
fn serializes_ast_variants_and_custom_markdown_options() {
    let variants = vec![
        Node::Blockquote(Blockquote {
            children: vec![paragraph(vec![text("quote")])],
            position: None,
        }),
        Node::Code(Code {
            fence: None,
            value: "code".into(),
            position: None,
            lang: Some("rust".into()),
            meta: Some("ignore".into()),
        }),
        Node::Definition(Definition {
            position: None,
            url: "/guide".into(),
            title: Some("Guide".into()),
            identifier: "guide".into(),
            label: Some("Guide".into()),
        }),
        Node::Delete(Delete {
            children: vec![text("deleted")],
            position: None,
        }),
        Node::FootnoteDefinition(FootnoteDefinition {
            children: vec![paragraph(vec![text("details")])],
            position: None,
            identifier: "note".into(),
            label: Some("Note".into()),
        }),
        Node::FootnoteDefinition(FootnoteDefinition {
            children: vec![],
            position: None,
            identifier: "empty".into(),
            label: None,
        }),
        Node::FootnoteReference(FootnoteReference {
            position: None,
            identifier: "note".into(),
            label: Some("Note".into()),
        }),
        Node::Heading(Heading {
            children: vec![text("setext heading")],
            position: None,
            depth: 2,
        }),
        Node::Html(Html {
            value: "<div>raw</div>".into(),
            position: None,
        }),
        Node::Image(Image {
            position: None,
            alt: "image".into(),
            url: "/image.png".into(),
            title: Some("Image".into()),
        }),
        Node::ImageReference(ImageReference {
            position: None,
            alt: "reference image".into(),
            reference_kind: ReferenceKind::Full,
            identifier: "image".into(),
            label: Some("Image".into()),
        }),
        Node::InlineCode(InlineCode {
            value: " has ` ticks ` ".into(),
            position: None,
            lang: Some("ruby".into()),
        }),
        Node::Link(Link {
            children: vec![text("https://example.com")],
            position: None,
            url: "https://example.com".into(),
            title: None,
        }),
        Node::Link(Link {
            children: vec![text("two"), text(" children")],
            position: None,
            url: "/path with spaces".into(),
            title: Some("A \"title\"".into()),
        }),
        Node::LinkReference(LinkReference {
            children: vec![text("label")],
            position: None,
            reference_kind: ReferenceKind::Full,
            identifier: "one &#32; two".into(),
            label: None,
        }),
        Node::LinkReference(LinkReference {
            children: vec![text("hex")],
            position: None,
            reference_kind: ReferenceKind::Shortcut,
            identifier: "one &#X20; two".into(),
            label: None,
        }),
        Node::List(List {
            children: vec![Node::ListItem(ListItem {
                children: vec![paragraph(vec![text("item")])],
                position: None,
                spread: false,
                checked: Some(true),
            })],
            position: None,
            ordered: true,
            start: Some(7),
            spread: true,
        }),
        Node::List(List {
            children: vec![
                Node::ListItem(ListItem {
                    children: vec![paragraph(vec![text("first")])],
                    position: None,
                    spread: false,
                    checked: None,
                }),
                Node::ListItem(ListItem {
                    children: vec![Node::ThematicBreak(ThematicBreak { position: None })],
                    position: None,
                    spread: false,
                    checked: None,
                }),
            ],
            position: None,
            ordered: false,
            start: None,
            spread: false,
        }),
        Node::ListItem(ListItem {
            children: vec![paragraph(vec![
                text("loose item"),
                Node::Break(Break { position: None }),
            ])],
            position: None,
            spread: true,
            checked: Some(false),
        }),
        Node::Table(Table {
            children: vec![
                Node::TableRow(TableRow {
                    children: vec![
                        Node::TableCell(TableCell {
                            children: vec![text("plain | pipe")],
                            position: None,
                        }),
                        Node::TableCell(TableCell {
                            children: vec![Node::InlineCode(InlineCode {
                                value: "inside|code".into(),
                                position: None,
                                lang: None,
                            })],
                            position: None,
                        }),
                        Node::TableCell(TableCell {
                            children: vec![text("escaped \\| pipe")],
                            position: None,
                        }),
                    ],
                    position: None,
                }),
                Node::TableRow(TableRow {
                    children: vec![Node::TableCell(TableCell {
                        children: vec![text("row")],
                        position: None,
                    })],
                    position: None,
                }),
            ],
            position: None,
            align: vec![AlignKind::Left, AlignKind::Center, AlignKind::None],
        }),
        Node::TableRow(TableRow {
            children: vec![Node::TableCell(TableCell {
                children: vec![text("standalone")],
                position: None,
            })],
            position: None,
        }),
        Node::TableCell(TableCell {
            children: vec![text("cell")],
            position: None,
        }),
        Node::ThematicBreak(ThematicBreak { position: None }),
        Node::Frontmatter(Frontmatter {
            info: String::new(),
            fence: '+',
            fence_length: 3,
            closing_fence_length: 3,
            value: "title = 'example'\n".into(),
            position: None,
        }),
        Node::Frontmatter(Frontmatter {
            info: String::new(),
            fence: '-',
            fence_length: 3,
            closing_fence_length: 3,
            value: "title: example\n".into(),
            position: None,
        }),
    ];

    for node in variants {
        let markdown = markdown(&node).unwrap();
        assert!(!markdown.is_empty(), "failed to serialize {:?}", node);
    }

    let custom_options = MarkdownOptions {
        fence: '~',
        close_atx: true,
        rule: '_',
        rule_repetition: 4,
        rule_spaces: true,
        quote: '\'',
        ..MarkdownOptions::default()
    };
    let custom = Node::Root(Root {
        position: None,
        children: vec![
            Node::Heading(Heading {
                children: vec![Node::Emphasis(Emphasis {
                    children: vec![text("a\nb")],
                    position: None,
                })],
                position: None,
                depth: 2,
            }),
            Node::Code(Code {
                fence: None,
                value: "~~~\ncode".into(),
                position: None,
                lang: Some("rust".into()),
                meta: Some("a ` b".into()),
            }),
            Node::ThematicBreak(ThematicBreak { position: None }),
        ],
    });
    let output =
        to_markdown_with_options(&custom, &custom_options).expect("custom options serialize");
    assert_eq!(
        output,
        "## *a&#xA;b* ##\n\n~~~~rust a ` b\n~~~\ncode\n~~~~\n\n_ _ _ _\n"
    );

    let nested_heading = Node::Heading(Heading {
        children: vec![Node::Emphasis(Emphasis {
            children: vec![text("no line break")],
            position: None,
        })],
        position: None,
        depth: 2,
    });
    assert!(markdown(&nested_heading).unwrap().starts_with("## "));
}

#[test]
fn propagates_errors_from_nested_markdown_nodes() {
    let invalid_emphasis = Node::Emphasis(Emphasis {
        children: vec![text("nested")],
        position: None,
    });
    let paragraph_with_invalid_emphasis = paragraph(vec![invalid_emphasis.clone()]);
    let list_item = Node::ListItem(ListItem {
        children: vec![paragraph_with_invalid_emphasis.clone()],
        position: None,
        spread: false,
        checked: None,
    });
    let table_cell = Node::TableCell(TableCell {
        children: vec![invalid_emphasis.clone()],
        position: None,
    });
    let table_row = Node::TableRow(TableRow {
        children: vec![table_cell.clone()],
        position: None,
    });

    let nodes = vec![
        Node::Blockquote(Blockquote {
            children: vec![paragraph_with_invalid_emphasis.clone()],
            position: None,
        }),
        Node::Delete(Delete {
            children: vec![invalid_emphasis.clone()],
            position: None,
        }),
        Node::FootnoteDefinition(FootnoteDefinition {
            children: vec![paragraph_with_invalid_emphasis.clone()],
            position: None,
            identifier: "note".into(),
            label: None,
        }),
        Node::Heading(Heading {
            children: vec![invalid_emphasis.clone()],
            position: None,
            depth: 2,
        }),
        Node::Link(Link {
            children: vec![invalid_emphasis.clone()],
            position: None,
            url: "/resource".into(),
            title: None,
        }),
        Node::LinkReference(LinkReference {
            children: vec![invalid_emphasis.clone()],
            position: None,
            reference_kind: ReferenceKind::Shortcut,
            identifier: "reference".into(),
            label: None,
        }),
        Node::List(List {
            children: vec![list_item.clone()],
            position: None,
            ordered: false,
            start: None,
            spread: false,
        }),
        list_item,
        paragraph_with_invalid_emphasis,
        Node::Strong(support::fixture::Strong {
            children: vec![invalid_emphasis.clone()],
            position: None,
        }),
        Node::Table(Table {
            children: vec![table_row.clone()],
            position: None,
            align: vec![],
        }),
        table_row,
        table_cell,
    ];

    let invalid_emphasis_options = MarkdownOptions {
        emphasis: 'x',
        ..MarkdownOptions::default()
    };

    for node in nodes {
        assert!(
            to_markdown_with_options(&node, &invalid_emphasis_options).is_err(),
            "expected nested emphasis to fail for {:?}",
            node
        );
    }

    let nested_strong = Node::Emphasis(Emphasis {
        children: vec![Node::Strong(support::fixture::Strong {
            children: vec![text("nested")],
            position: None,
        })],
        position: None,
    });
    let invalid_strong_options = MarkdownOptions {
        strong: 'x',
        ..MarkdownOptions::default()
    };
    // A heading with a line ending is written setext, and fails the same way.
    for children in [
        vec![nested_strong.clone()],
        vec![text("a\nb"), nested_strong.clone()],
    ] {
        let heading = Node::Heading(Heading {
            children,
            position: None,
            depth: 2,
        });
        assert!(to_markdown_with_options(&heading, &invalid_strong_options).is_err());
    }

    for node in [
        Node::Image(Image {
            position: None,
            alt: "image".into(),
            url: "/image.png".into(),
            title: None,
        }),
        Node::Definition(Definition {
            position: None,
            url: "/resource".into(),
            title: None,
            identifier: "reference".into(),
            label: None,
        }),
    ] {
        let options = MarkdownOptions {
            quote: 'x',
            ..MarkdownOptions::default()
        };
        assert!(to_markdown_with_options(&node, &options).is_err());
    }

    let list = Node::List(List {
        children: vec![Node::ListItem(ListItem {
            children: vec![paragraph(vec![text("item")])],
            position: None,
            spread: false,
            checked: None,
        })],
        position: None,
        ordered: false,
        start: None,
        spread: false,
    });
    let invalid_rule_options = MarkdownOptions {
        rule: 'x',
        ..MarkdownOptions::default()
    };
    assert!(to_markdown_with_options(&list, &invalid_rule_options).is_err());
}

fn text(value: &str) -> Node {
    Node::Text(Text {
        value: value.into(),
        position: None,
    })
}

fn paragraph(children: Vec<Node>) -> Node {
    Node::Paragraph(Paragraph {
        children,
        position: None,
    })
}
