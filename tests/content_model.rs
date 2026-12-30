// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

// Each path that builds or edits a tree checks the one content model (#194).

#[path = "helpers/content_model.rs"]
mod helpers;
mod support;
use helpers::{build_and_render, document_start, empty, first};

use base_markdown::stream::Target;
use base_markdown::{
    render_events,
    stream::{Event, EventKind, StreamError, Tag, TagKind, Text},
    Document, Options, ParseOptions,
};
use support::fixture::{to_markdown, to_markdown_node};
use support::session::{edit, rebuilt, Read, Tree};
use support::unchanged_by_normalize;

fn link() -> EventKind<'static> {
    EventKind::Start(Tag::Link(Target::Resource {
        destination: Text::Literal("u"),
        title: None,
    }))
}

fn note() -> EventKind<'static> {
    EventKind::FootnoteReference {
        identifier: Text::Literal("N"),
        label: None,
    }
}

#[test]
fn a_root_that_holds_blocks_holds_no_phrasing() {
    let document = empty();
    edit(document, |mut document| {
        let root = document.root_id();
        for _ in 0..2 {
            document
                .append_child(root, EventKind::Start(Tag::Paragraph))
                .unwrap();
        }
        // Nor can an empty one hold an item.
        let other = empty();
        edit(other, |mut other| {
            let other_root = other.root_id();
            assert!(matches!(
                other.append_child(
                    other_root,
                    EventKind::Start(Tag::Item {
                        checked: None,
                        spread: false
                    }),
                ),
                Err(StreamError::InvalidNesting)
            ));
        });
        assert!(matches!(
            document.append_child(root, EventKind::Text(Text::Literal("a"))),
            Err(StreamError::InvalidNesting)
        ));
    });
}

// A link holds no footnote call, as its HTML would nest a link in a link, but that rule looks at
// ancestors, so it is one of spellability (contract 1.2): an edit adds a call below a link at
// any depth, the renderer gives the text of the call, and the commit makes it that text
// (`UnbindFootnoteCall`), decided by the maintainer on 2026-12-30, which the writer writes.
#[test]
fn a_footnote_reference_inside_a_link_is_added_and_renders_as_text() {
    let document = empty();
    let document = edit(document, |mut document| {
        let root = document.root_id();
        let paragraph = document
            .append_child(root, EventKind::Start(Tag::Paragraph))
            .unwrap();
        let outer = document.append_child(paragraph, link()).unwrap();
        let emphasis = document
            .append_child(outer, EventKind::Start(Tag::Emphasis))
            .unwrap();
        document.append_child(emphasis, note()).unwrap();
        // A subtree that holds one is attached there too.
        let strong = document
            .append_child(paragraph, EventKind::Start(Tag::Strong))
            .unwrap();
        document.append_child(strong, note()).unwrap();
        document.attach(emphasis, strong, None).unwrap();
        let mut html = String::new();
        document
            .view()
            .render_html(&base_markdown::CompileOptions::default(), &mut html)
            .unwrap();
        assert_eq!(
            html,
            "<p><a href=\"u\"><em>[^N]<strong>[^N]</strong></em></a></p>"
        );
        document.commit()
    });
    assert_eq!(
        support::round_trip::assert_repaired_and_written(document),
        "[*\\[^N\\]__\\[^N\\]__*](u)\n"
    );
    // The HTML writer gives the same text for events.
    let events = vec![
        EventKind::Start(Tag::Document {
            line_ending: None,
            frontmatter: None,
        }),
        EventKind::Start(Tag::Paragraph),
        link(),
        EventKind::Start(Tag::Emphasis),
        note(),
        EventKind::End(TagKind::Emphasis),
        EventKind::End(TagKind::Link),
        EventKind::End(TagKind::Paragraph),
        EventKind::End(TagKind::Document),
    ]
    .into_iter()
    .map(|kind| Ok(Event { kind, span: 0..0 }));
    let mut output = String::new();
    render_events("", events, &Options::default().compile, &mut output).unwrap();
    assert_eq!(output, "<p><a href=\"u\"><em>[^N]</em></a></p>");
}

#[test]
fn a_heading_section_is_not_replaced_with_phrasing() {
    let document = Document::parse("# a\n\nb".to_owned(), &ParseOptions::default()).unwrap();
    // An inline document, whose root holds phrasing.
    let inline = empty();
    let inline = edit(inline, |mut inline| {
        let inline_root = inline.root_id();
        inline
            .append_child(inline_root, EventKind::Text(Text::Literal("c")))
            .unwrap();
        inline.commit()
    });
    assert!(inline
        .root()
        .children()
        .all(|node| matches!(node.kind(), EventKind::Text(_))));
    edit(document, |mut document| {
        let root = document.root_id();
        assert!(matches!(
            document.replace_heading_section(root, 0, &inline, true, true),
            Err(StreamError::InvalidNesting)
        ));
    });
}

#[test]
fn kinds_change_only_within_their_class() {
    let document = Document::parse(
        "- [ ] a\n\n*b* <i>\n\n<div>\n".to_owned(),
        &ParseOptions::gfm(),
    )
    .unwrap();
    edit(document, |mut document| {
        let list = first(&document, document.root_id());
        let item = first(&document, list);
        let paragraph = document.children(document.root_id()).nth(2).unwrap();
        let emphasis = first(&document, paragraph);
        let inline = document.children(paragraph).last().unwrap();
        let block = document.children(document.root_id()).last().unwrap();
        let block = if matches!(
            document.node(block).unwrap().kind(),
            EventKind::Separator { .. }
        ) {
            document.children(document.root_id()).nth(4).unwrap()
        } else {
            block
        };
        document
            .set_kind(
                item,
                EventKind::Start(Tag::Item {
                    checked: Some(true),
                    spread: false,
                }),
            )
            .unwrap();
        assert!(document.view().html().contains("checked"));
        document
            .set_kind(emphasis, EventKind::Start(Tag::Strong))
            .unwrap();
        let html_kind = |block| EventKind::Html {
            value: Text::Literal("<p>"),
            block,
        };
        document.set_kind(inline, html_kind(false)).unwrap();
        document.set_kind(block, html_kind(true)).unwrap();
        assert!(matches!(
            document.set_kind(inline, html_kind(true)),
            Err(StreamError::InvalidNesting)
        ));
        assert!(matches!(
            document.set_kind(block, html_kind(false)),
            Err(StreamError::InvalidNesting)
        ));
        assert!(document.view().html().contains("<strong>b</strong>"));
    });
}

#[test]
fn table_parts_are_written_on_their_own() {
    let document =
        Document::parse("| a | b |\n| - | - |\n".to_owned(), &ParseOptions::gfm()).unwrap();
    let table = document.root().first_child().unwrap();
    let head = table.first_child().unwrap();
    let row = head.first_child().unwrap();
    let cell = row.first_child().unwrap();
    let options = base_markdown::markdown::Options::default();
    assert_eq!(
        to_markdown_node(&document, row, &options).unwrap(),
        "| a | b |\n"
    );
    assert_eq!(to_markdown_node(&document, cell, &options).unwrap(), "a\n");
    assert!(matches!(cell.kind(), EventKind::Start(Tag::TableCell)));
}

#[test]
fn frontmatter_without_recorded_fences_is_written_with_dashes() {
    let mut builder = base_markdown::DocumentBuilder::new();
    let events = vec![
        EventKind::Start(Tag::Document {
            line_ending: None,
            frontmatter: Some(Text::Literal("a: 1\n")),
        }),
        EventKind::Start(Tag::Paragraph),
        EventKind::Text(Text::Literal("b")),
        EventKind::End(TagKind::Paragraph),
        EventKind::End(TagKind::Document),
    ];
    builder
        .consume(
            &mut events
                .into_iter()
                .map(|kind| Ok(Event { kind, span: 0..0 })),
            usize::MAX,
        )
        .unwrap();
    let document = builder
        .finish(
            String::new(),
            base_markdown::MarkdownOptions::default(),
            |editor| editor.commit(),
        )
        .unwrap();
    assert_eq!(to_markdown(&document).unwrap(), "---\na: 1\n---\n\nb\n");
}

/// A built node whose span is not in the source the document is finished with is rejected.
#[test]
fn built_spans_outside_the_source_are_rejected() {
    let events = vec![
        (document_start(None), 0..0),
        (EventKind::Start(Tag::Paragraph), 0..4),
        (EventKind::Text(Text::Literal("b")), 0..4),
        (EventKind::End(TagKind::Paragraph), 4..4),
        (EventKind::End(TagKind::Document), 4..4),
    ];
    let mut builder = base_markdown::DocumentBuilder::new();
    builder
        .consume(
            &mut events
                .into_iter()
                .map(|(kind, span)| Ok(Event { kind, span })),
            usize::MAX,
        )
        .unwrap();
    assert!(matches!(
        builder.finish("ab", base_markdown::MarkdownOptions::default(), |editor| {
            editor.commit()
        }),
        Err(StreamError::InvalidRange)
    ));
}

#[test]
fn text_content_includes_code_blocks() {
    let document =
        Document::parse("```\ncode\n```\n".to_owned(), &ParseOptions::default()).unwrap();
    let resolution = document.resolve();
    assert_eq!(
        resolution.at(document.root()).unwrap().text_content(),
        "code\n"
    );
}

fn nesting(result: &Result<(), StreamError>) -> bool {
    matches!(result, Err(StreamError::InvalidNesting))
}

#[test]
fn a_footnote_reference_is_built_inside_emphasis_in_a_link() {
    let (built, rendered) = build_and_render(&[
        document_start(None),
        EventKind::Start(Tag::Paragraph),
        link(),
        EventKind::Start(Tag::Emphasis),
        note(),
        EventKind::End(TagKind::Emphasis),
        EventKind::End(TagKind::Link),
        EventKind::End(TagKind::Paragraph),
        EventKind::End(TagKind::Document),
    ]);
    assert!(built.is_ok(), "{:?}", built);
    assert!(rendered.is_ok(), "{:?}", rendered);
}

#[test]
fn an_inline_root_holds_no_block() {
    let (built, rendered) = build_and_render(&[
        document_start(None),
        EventKind::Text(Text::Literal("a")),
        EventKind::Start(Tag::Paragraph),
        EventKind::End(TagKind::Paragraph),
        EventKind::End(TagKind::Document),
    ]);
    assert!(nesting(&built), "{:?}", built);
    assert!(nesting(&rendered), "{:?}", rendered);
    let document = empty();
    edit(document, |mut document| {
        let root = document.root_id();
        document
            .append_child(root, EventKind::Text(Text::Literal("a")))
            .unwrap();
        assert!(matches!(
            document.append_child(root, EventKind::Start(Tag::Paragraph)),
            Err(StreamError::InvalidNesting)
        ));
    });
    // Nor can a detached block be attached to it.
    let document = empty();
    edit(document, |mut document| {
        let root = document.root_id();
        let paragraph = document
            .append_child(root, EventKind::Start(Tag::Paragraph))
            .unwrap();
        document.detach(paragraph).unwrap();
        document
            .append_child(root, EventKind::Text(Text::Literal("a")))
            .unwrap();
        assert!(matches!(
            document.attach(root, paragraph, None),
            Err(StreamError::InvalidNesting)
        ));
    });
}

#[test]
fn an_inline_root_takes_no_frontmatter() {
    let (built, rendered) = build_and_render(&[
        document_start(Some("x\n")),
        EventKind::Text(Text::Literal("a")),
        EventKind::End(TagKind::Document),
    ]);
    assert!(nesting(&built), "{:?}", built);
    assert!(nesting(&rendered), "{:?}", rendered);
    // Frontmatter is not set on an inline root.
    let document = empty();
    edit(document, |mut document| {
        let root = document.root_id();
        document
            .append_child(root, EventKind::Text(Text::Literal("a")))
            .unwrap();
        assert!(matches!(
            document.set_kind(root, document_start(Some("x\n"))),
            Err(StreamError::InvalidNesting)
        ));
        assert_eq!(document.view().frontmatter(), None);
    });
    // Nor is phrasing appended to a root with frontmatter, though a block is.
    let document = empty();
    edit(document, |mut document| {
        let root = document.root_id();
        document
            .set_kind(root, document_start(Some("x\n")))
            .unwrap();
        assert!(matches!(
            document.append_child(root, EventKind::Text(Text::Literal("a"))),
            Err(StreamError::InvalidNesting)
        ));
        document
            .append_child(root, EventKind::Start(Tag::Paragraph))
            .unwrap();
    });
}

#[test]
fn no_document_starts_inside_another() {
    let (built, rendered) = build_and_render(&[
        document_start(None),
        document_start(None),
        EventKind::End(TagKind::Document),
        EventKind::End(TagKind::Document),
    ]);
    assert!(nesting(&built), "{:?}", built);
    assert!(nesting(&rendered), "{:?}", rendered);
    // A second document after the first is unbalanced instead.
    let (_, rendered) = build_and_render(&[
        document_start(None),
        EventKind::End(TagKind::Document),
        document_start(None),
        EventKind::End(TagKind::Document),
    ]);
    assert!(
        matches!(rendered, Err(StreamError::Unbalanced)),
        "{:?}",
        rendered
    );
    let document = empty();
    edit(document, |mut document| {
        let root = document.root_id();
        assert!(matches!(
            document.append_child(root, document_start(None)),
            Err(StreamError::InvalidNesting)
        ));
    });
}

#[test]
fn frontmatter_values_have_the_form_the_parser_stores() {
    // The parser stores each line of the body with its line ending, as LF, so a body is empty or
    // ends in LF, and holds no CR or NUL; normalizing rewrites none of them, so others are
    // rejected.
    for (body, written) in [
        ("a\n", "---\na\n---\n\nb\n"),
        ("\n", "---\n\n---\n\nb\n"),
        ("", "---\n---\n\nb\n"),
    ] {
        let document = empty();
        let document = edit(document, |mut document| {
            let root = document.root_id();
            document.set_kind(root, document_start(Some(body))).unwrap();
            let paragraph = document
                .append_child(root, EventKind::Start(Tag::Paragraph))
                .unwrap();
            document
                .append_child(paragraph, EventKind::Text(Text::Literal("b")))
                .unwrap();
            rebuilt(document.view())
        });
        assert!(unchanged_by_normalize(&document), "{:?}", body);
        let markdown = to_markdown(&document).unwrap();
        assert_eq!(markdown, written);
        let reparsed = Document::parse(markdown, &ParseOptions::default()).unwrap();
        assert_eq!(reparsed.frontmatter(), Some(body));
    }
    for body in ["a", "a\rb\n", "a\r\nb\n", "a\r", "a\0\n"] {
        let document = empty();
        edit(document, |mut document| {
            let root = document.root_id();
            assert!(
                matches!(
                    document.set_kind(root, document_start(Some(body))),
                    Err(StreamError::InvalidValue)
                ),
                "{:?}",
                body
            );
            assert_eq!(document.view().frontmatter(), None);
        });
    }
}

// The parser reads no break in a table cell, under any options.
#[test]
fn the_parser_builds_no_break_in_a_cell() {
    for source in [
        "| a\\\n| - |\n",
        "| a  \n| - |\n",
        "| a | b\nc |\n| - | - |\n",
        "| a |\n| - |\n| b  \nc |\n",
        "| [a\nb](/u) |\n| - |\n",
    ] {
        for options in [ParseOptions::gfm(), ParseOptions::default()] {
            // Building checks the rule, so a parse that built a break in a cell would panic.
            let document = Document::parse(source.to_owned(), &options).unwrap();
            to_markdown(&document).unwrap();
        }
    }
}
