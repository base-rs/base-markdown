// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

// Each path that builds or edits a tree checks the one content model (#194).

mod support;

use base_markdown::stream::Target;
use base_markdown::{
    render_events,
    stream::{Event, EventKind, StreamError, Tag, TagKind, Text},
    Document, NodeId, Options, ParseOptions,
};
use support::fixture::{to_markdown, to_markdown_node};
use support::round_trip::assert_refused_and_rendered;
use support::session::{as_built, edit, Read};
use support::unchanged_by_normalize;

fn empty() -> Document {
    Document::parse(String::new(), &ParseOptions::default()).unwrap()
}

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

fn first(document: &Document, id: NodeId) -> NodeId {
    document.children(id).next().unwrap()
}

#[test]
fn a_root_that_holds_blocks_holds_no_phrasing() {
    let document = empty();
    let root = document.root();
    let mut document = edit(document);
    for _ in 0..2 {
        document
            .append_child(root, EventKind::Start(Tag::Paragraph))
            .unwrap();
    }
    // Nor can an empty one hold an item.
    let other = empty();
    let other_root = other.root();
    let mut other = edit(other);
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
    assert!(matches!(
        document.append_child(root, EventKind::Text(Text::Literal("a"))),
        Err(StreamError::InvalidNesting)
    ));
}

// A link holds no footnote call, as its HTML would nest a link in a link, but that rule looks at
// ancestors, so it is one of spellability (contract 1.2): an edit adds a call below a link at
// any depth, the writer refuses it, and the renderer gives the text of the call.
#[test]
fn a_footnote_reference_inside_a_link_is_added_and_renders_as_text() {
    let document = empty();
    let root = document.root();
    let mut document = edit(document);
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
    let document = as_built(document.view());
    assert_eq!(
        assert_refused_and_rendered(&document),
        "<p><a href=\"u\"><em>[^N]<strong>[^N]</strong></em></a></p>"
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

#[cfg(feature = "serde")]
#[test]
fn a_serialized_footnote_reference_in_a_link_is_read_and_refused_when_written() {
    let document = Document::parse("[*a*](b)".to_owned(), &ParseOptions::default()).unwrap();
    let mut wire = serde_json::to_value(&document).unwrap();
    let text = wire["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .position(|node| node["kind"].get("Text").is_some())
        .unwrap();
    wire["nodes"][text]["kind"] = serde_json::json!({"FootnoteReference": {"identifier": {"Value": "N"}, "label": {"Value": "n"}}});
    let document = serde_json::from_value::<Document>(wire).unwrap();
    assert_eq!(
        assert_refused_and_rendered(&document),
        "<p><a href=\"b\"><em>[^n]</em></a></p>"
    );
}

#[test]
fn a_heading_section_is_not_replaced_with_phrasing() {
    let document = Document::parse("# a\n\nb".to_owned(), &ParseOptions::default()).unwrap();
    // An inline document, whose root holds phrasing.
    let inline = empty();
    let inline_root = inline.root();
    let mut inline = edit(inline);
    inline
        .append_child(inline_root, EventKind::Text(Text::Literal("c")))
        .unwrap();
    let inline = inline.commit();
    assert!(inline
        .children(inline_root)
        .all(|id| matches!(inline.node(id).unwrap().kind, EventKind::Text(_))));
    let root = document.root();
    let mut document = edit(document);
    assert!(matches!(
        document.replace_heading_section(root, 0, &inline, true, true),
        Err(StreamError::InvalidNesting)
    ));
}

#[test]
fn kinds_change_only_within_their_class() {
    let document = Document::parse(
        "- [ ] a\n\n*b* <i>\n\n<div>\n".to_owned(),
        &ParseOptions::gfm(),
    )
    .unwrap();
    let list = first(&document, document.root());
    let item = first(&document, list);
    let paragraph = document.children(document.root()).nth(2).unwrap();
    let emphasis = first(&document, paragraph);
    let inline = document.children(paragraph).last().unwrap();
    let block = document.children(document.root()).last().unwrap();
    let block = if matches!(
        document.node(block).unwrap().kind,
        EventKind::Separator { .. }
    ) {
        document.children(document.root()).nth(4).unwrap()
    } else {
        block
    };
    let mut document = edit(document);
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
}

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

#[test]
fn table_parts_are_written_on_their_own() {
    let document =
        Document::parse("| a | b |\n| - | - |\n".to_owned(), &ParseOptions::gfm()).unwrap();
    let table = first(&document, document.root());
    let head = first(&document, table);
    let row = first(&document, head);
    let cell = first(&document, row);
    let options = base_markdown::markdown::Options::default();
    assert_eq!(
        to_markdown_node(&document, row, &options).unwrap(),
        "| a | b |\n"
    );
    assert_eq!(to_markdown_node(&document, cell, &options).unwrap(), "a\n");
    assert!(matches!(
        document.node(cell).unwrap().kind,
        EventKind::Start(Tag::TableCell)
    ));
}

#[test]
fn frontmatter_without_recorded_fences_is_written_with_dashes() {
    let mut builder = base_markdown::AstBuilder::new();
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
    let document = builder.finish(String::new()).unwrap();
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
    let mut builder = base_markdown::AstBuilder::new();
    builder
        .consume(
            &mut events
                .into_iter()
                .map(|(kind, span)| Ok(Event { kind, span })),
            usize::MAX,
        )
        .unwrap();
    assert!(matches!(
        builder.finish("ab".to_owned()),
        Err(StreamError::InvalidRange)
    ));
}

#[test]
fn text_content_includes_code_blocks() {
    let document =
        Document::parse("```\ncode\n```\n".to_owned(), &ParseOptions::default()).unwrap();
    assert_eq!(document.resolve().text_content(document.root()), "code\n");
}

fn document_start(frontmatter: Option<&'static str>) -> EventKind<'static> {
    EventKind::Start(Tag::Document {
        line_ending: None,
        frontmatter: frontmatter.map(Text::Literal),
    })
}

// Build and render the events, returning what the builder and the HTML writer report.
fn build_and_render(
    kinds: &[EventKind<'static>],
) -> (Result<(), StreamError>, Result<(), StreamError>) {
    let events = || {
        kinds
            .iter()
            .cloned()
            .map(|kind| Ok(Event { kind, span: 0..0 }))
    };
    let mut builder = base_markdown::AstBuilder::new();
    let built = builder
        .consume(&mut events(), usize::MAX)
        .and_then(|_| builder.finish(String::new()).map(drop));
    let mut output = String::new();
    let rendered = render_events("", events(), &Options::default().compile, &mut output);
    (built, rendered)
}

fn nesting(result: &Result<(), StreamError>) -> bool {
    matches!(result, Err(StreamError::InvalidNesting))
}

#[cfg(feature = "serde")]
fn deserialize_fails_nesting(nodes: serde_json::Value) {
    let wire = serde_json::json!({"source": "", "nodes": nodes, "syntax": {}});
    let error = serde_json::from_value::<Document>(wire).unwrap_err();
    assert!(error.to_string().contains("invalid nesting"), "{}", error);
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
    let root = document.root();
    let mut document = edit(document);
    document
        .append_child(root, EventKind::Text(Text::Literal("a")))
        .unwrap();
    assert!(matches!(
        document.append_child(root, EventKind::Start(Tag::Paragraph)),
        Err(StreamError::InvalidNesting)
    ));
    // Nor can a detached block be attached to it.
    let document = empty();
    let root = document.root();
    let mut document = edit(document);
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
}

#[cfg(feature = "serde")]
#[test]
fn a_serialized_inline_root_holds_no_block() {
    deserialize_fails_nesting(serde_json::json!([
        {"kind": {"Start": {"Document": {"line_ending": null, "frontmatter": null}}}, "span": {"start": 0, "end": 0}, "parent": null, "first_child": 2, "next_sibling": null},
        {"kind": {"Text": {"Value": "a"}}, "span": {"start": 0, "end": 0}, "parent": 1, "first_child": null, "next_sibling": 3},
        {"kind": {"Start": {"Paragraph": {"tight": false}}}, "span": {"start": 0, "end": 0}, "parent": 1, "first_child": null, "next_sibling": null},
    ]));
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
    let root = document.root();
    let mut document = edit(document);
    document
        .append_child(root, EventKind::Text(Text::Literal("a")))
        .unwrap();
    assert!(matches!(
        document.set_kind(root, document_start(Some("x\n"))),
        Err(StreamError::InvalidNesting)
    ));
    assert_eq!(document.view().frontmatter(), None);
    // Nor is phrasing appended to a root with frontmatter, though a block is.
    let document = empty();
    let root = document.root();
    let mut document = edit(document);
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
}

#[cfg(feature = "serde")]
#[test]
fn a_serialized_root_with_frontmatter_holds_no_phrasing() {
    deserialize_fails_nesting(serde_json::json!([
        {"kind": {"Start": {"Document": {"line_ending": null, "frontmatter": {"Value": "x\n"}}}}, "span": {"start": 0, "end": 0}, "parent": null, "first_child": 2, "next_sibling": null},
        {"kind": {"Text": {"Value": "a"}}, "span": {"start": 0, "end": 0}, "parent": 1, "first_child": null, "next_sibling": null},
    ]));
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
    let root = document.root();
    let mut document = edit(document);
    assert!(matches!(
        document.append_child(root, document_start(None)),
        Err(StreamError::InvalidNesting)
    ));
}

#[cfg(feature = "serde")]
#[test]
fn a_serialized_document_starts_inside_no_other() {
    deserialize_fails_nesting(serde_json::json!([
        {"kind": {"Start": {"Document": {"line_ending": null, "frontmatter": null}}}, "span": {"start": 0, "end": 0}, "parent": null, "first_child": 2, "next_sibling": null},
        {"kind": {"Start": {"Document": {"line_ending": null, "frontmatter": null}}}, "span": {"start": 0, "end": 0}, "parent": 1, "first_child": null, "next_sibling": null},
    ]));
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
        let root = document.root();
        let mut document = edit(document);
        document.set_kind(root, document_start(Some(body))).unwrap();
        let paragraph = document
            .append_child(root, EventKind::Start(Tag::Paragraph))
            .unwrap();
        document
            .append_child(paragraph, EventKind::Text(Text::Literal("b")))
            .unwrap();
        let document = as_built(document.view());
        assert!(unchanged_by_normalize(&document), "{:?}", body);
        let markdown = to_markdown(&document).unwrap();
        assert_eq!(markdown, written);
        let reparsed = Document::parse(markdown, &ParseOptions::default()).unwrap();
        assert_eq!(reparsed.frontmatter(), Some(body));
    }
    for body in ["a", "a\rb\n", "a\r\nb\n", "a\r", "a\0\n"] {
        let document = empty();
        let root = document.root();
        let mut document = edit(document);
        assert!(
            matches!(
                document.set_kind(root, document_start(Some(body))),
                Err(StreamError::InvalidValue)
            ),
            "{:?}",
            body
        );
        assert_eq!(document.view().frontmatter(), None);
    }
}

fn header_cell() -> EventKind<'static> {
    EventKind::Start(Tag::TableCell)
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
