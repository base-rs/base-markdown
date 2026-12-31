// Released under the MIT License.
// Copyright, 2026-2027, by Samuel Williams.

#[path = "helpers/document_normalize.rs"]
mod helpers;
mod support;
use helpers::{
    append_block, assert_normalize_only_linear, attention, build, build_blocks, build_blocks_with,
    build_in, build_list, code, concat, delete, describe, emphasis, end, event, hard, heading,
    html, link, new_session, paragraph, rendered, separator, shaped_table, start, strong, table,
    text, Block,
};

use support::session::{
    as_built, commit_unchanged, edit, normalize_and_commit, normalize_unchanged, rebuilt, Read,
    Tree,
};

use base_markdown::stream::Target;
use base_markdown::{
    stream::{Event, EventKind, StreamError, Tag, TagKind, Text},
    to_markdown, Committed, CompileOptions, Document, DocumentBuilder, Editor, MarkdownOptions,
    NodeId, NodeRef, NodeSyntax, ParseOptions,
};
use std::borrow::Cow;
use std::time::Instant;
use support::fixture::canonical;
use support::linear::{assert_linear, timed};

// The sweep sizes, compiled only into the tests that size sweeps, which `cargo bake test:fuzz` finds
// by it and runs at their full size.
#[path = "support/sweep.rs"]
mod sweep;

/// Normalize the tree of `editor`'s session once, and describe it as normalizing left it, read
/// before the commit, whose own normalize is checked to change nothing.
fn described_normalized(mut editor: Editor<'_, String>) -> String {
    editor.normalize();
    let view = editor.view();
    let described = describe(&view, view.root());
    let document = commit_unchanged(editor);
    assert!(unchanged_by_normalize(&document));
    described
}

#[test]
fn removes_empty_text() {
    assert_eq!(
        build(
            vec![text(""), text(""), text("a"), text("")],
            described_normalized
        ),
        r#"paragraph("a")"#
    );
    assert_eq!(
        build(
            concat([emphasis(vec![text("")]), vec![text("")]]),
            described_normalized
        ),
        ""
    );
}

#[test]
fn removes_empty_attention() {
    // Empty attention between text, which then joins.
    assert_eq!(
        build(
            concat([vec![text("a")], emphasis(vec![]), vec![text("b")],]),
            described_normalized
        ),
        r#"paragraph("ab")"#
    );
    // Attention that is empty once its empty text is removed.
    assert_eq!(
        build(
            concat([
                vec![text("a")],
                strong(vec![text("")]),
                delete(vec![text("")]),
                vec![text("b")],
            ]),
            described_normalized
        ),
        r#"paragraph("ab")"#
    );
    // Empty attention between attention of the same kind, which then merges.
    assert_eq!(
        build(
            concat([
                emphasis(vec![text("a")]),
                strong(vec![]),
                emphasis(vec![text("b")]),
            ]),
            described_normalized
        ),
        r#"paragraph(emphasis("ab"))"#
    );
    assert_eq!(
        build(
            concat([
                delete(vec![text("a")]),
                emphasis(vec![text("")]),
                vec![text("")],
                delete(vec![text("b")]),
            ]),
            described_normalized
        ),
        r#"paragraph(delete("ab"))"#
    );
    // Empty attention of the same kind as its neighbours.
    assert_eq!(
        build(
            concat([
                strong(vec![text("a")]),
                strong(vec![]),
                strong(vec![text("b")]),
            ]),
            described_normalized
        ),
        r#"paragraph(strong("ab"))"#
    );
}

#[test]
fn removes_nested_empty_attention() {
    assert_eq!(
        build(
            concat([
                vec![text("a")],
                strong(concat([
                    emphasis(delete(vec![text("")])),
                    emphasis(vec![]),
                    vec![text("")],
                ])),
                vec![text("b")],
            ]),
            described_normalized
        ),
        r#"paragraph("ab")"#
    );
    // Empty attention at the seam of merged attention, so the children on either side of it meet.
    assert_eq!(
        build(
            concat([
                emphasis(concat([
                    vec![text("a")],
                    strong(vec![text("b")]),
                    delete(vec![])
                ])),
                emphasis(concat([
                    strong(emphasis(vec![text("")])),
                    strong(vec![text("c")]),
                    vec![text("d")],
                ])),
            ]),
            described_normalized
        ),
        r#"paragraph(emphasis("a" strong("bc") "d"))"#
    );
    // Attention that holds other content stays.
    assert_eq!(
        build(
            concat([
                emphasis(vec![event(
                    EventKind::Code {
                        value: Text::Literal("c"),
                        language: None,
                    },
                    0..0
                )]),
                strong(emphasis(vec![text("a")])),
            ]),
            described_normalized
        ),
        r#"paragraph(emphasis(code "c") strong(emphasis("a")))"#
    );
}

#[test]
fn unwraps_strikethrough_in_strikethrough() {
    assert_eq!(
        build(
            delete(concat([
                vec![text("a")],
                delete(vec![text("b")]),
                vec![text("c")],
            ])),
            described_normalized
        ),
        r#"paragraph(delete("abc"))"#
    );
    // At depth 2, through emphasis.
    assert_eq!(
        build(
            delete(concat([
                vec![text("a")],
                emphasis(concat([
                    vec![text("b")],
                    delete(vec![text("c")]),
                    vec![text("d")]
                ])),
                vec![text("e")],
            ])),
            described_normalized
        ),
        r#"paragraph(delete("a" emphasis("bcd") "e"))"#
    );
    // Through a link, and several levels at once.
    assert_eq!(
        build(
            delete(link(delete(delete(delete(vec![text("a")]))))),
            described_normalized
        ),
        r#"paragraph(delete(link "http://a.b"("a")))"#
    );
    // Adjacent strikethrough inside strikethrough is unwrapped rather than merged.
    assert_eq!(
        build(
            delete(concat([delete(vec![text("a")]), delete(vec![text("b")]),])),
            described_normalized
        ),
        r#"paragraph(delete("ab"))"#
    );
    // Strikethrough next to strikethrough with nested strikethrough is merged, and then unwrapped inside.
    assert_eq!(
        build(
            concat([delete(vec![text("a")]), delete(delete(vec![text("b")])),]),
            described_normalized
        ),
        r#"paragraph(delete("ab"))"#
    );
    // Strikethrough outside strikethrough stays, though emphasis in emphasis does not.
    assert_eq!(
        build(
            emphasis(delete(emphasis(vec![text("a")]))),
            described_normalized
        ),
        r#"paragraph(emphasis(delete("a")))"#
    );
}

#[test]
fn unwraps_emphasis_and_strong_inside_their_own_kind() {
    // Emphasis inside emphasis renders as the emphasis around it, and so does strong inside
    // strong, at any depth, so they are unwrapped as strikethrough is, and what meets is joined.
    assert_eq!(
        build(
            emphasis(emphasis(emphasis(vec![text("a")]))),
            described_normalized
        ),
        r#"paragraph(emphasis("a"))"#
    );
    assert_eq!(
        build(
            emphasis(concat([
                vec![text("a ")],
                emphasis(vec![text("b")]),
                vec![text(" c")],
            ])),
            described_normalized
        ),
        r#"paragraph(emphasis("a b c"))"#
    );
    assert_eq!(
        build(
            strong(concat([
                strong(vec![text("a")]),
                vec![text("b")],
                strong(vec![text("")]),
            ])),
            described_normalized
        ),
        r#"paragraph(strong("ab"))"#
    );
    // Through the other kind, which stays, as emphasis and strong render differently, and
    // through strikethrough, a link and an image, which render inside the attention around them.
    assert_eq!(
        build(
            emphasis(strong(emphasis(strong(vec![text("a")])))),
            described_normalized
        ),
        r#"paragraph(emphasis(strong("a")))"#
    );
    assert_eq!(
        build(
            delete(emphasis(delete(emphasis(vec![text("a")])))),
            described_normalized
        ),
        r#"paragraph(delete(emphasis("a")))"#
    );
    assert_eq!(
        build(
            emphasis(link(emphasis(vec![text("a")]))),
            described_normalized
        ),
        r#"paragraph(emphasis(link "http://a.b"("a")))"#
    );
    assert_eq!(
        build(strong(image(strong(vec![text("a")]))), described_normalized),
        r#"paragraph(strong(Start(Image(Resource { destination: Literal("http://a.b"), title: None }))("a")))"#
    );
    // Whitespace moves out first, through the attention nested at each edge, and attention
    // merged into attention is unwrapped inside it.
    assert_eq!(
        build(
            emphasis(concat([
                vec![text(" ")],
                emphasis(vec![text("a")]),
                vec![text(" ")],
            ])),
            described_normalized
        ),
        r#"paragraph(" " emphasis("a") " ")"#
    );
    assert_eq!(
        build(
            concat([
                emphasis(emphasis(vec![text("a")])),
                emphasis(vec![text("b")]),
            ]),
            described_normalized
        ),
        r#"paragraph(emphasis("ab"))"#
    );
    assert!(!build(
        emphasis(strong(emphasis(vec![text("a")]))),
        |editor| unchanged_by_normalize(&editor)
    ));
    // Parsed, it is written once.
    for (source, expected) in [
        ("*_a_*", "*a*\n"),
        ("**__a__**", "**a**\n"),
        ("*a _b_ c*", "*a b c*\n"),
        ("*[_a_](u)*", "*[a](u)*\n"),
    ] {
        let document = Document::parse(source, &ParseOptions::default()).unwrap();
        assert!(!unchanged_by_normalize(&document));
        let document = edit(document, normalize_and_commit);
        assert_eq!(to_markdown(&document).unwrap(), expected, "{source:?}");
    }
}

#[test]
fn unwrapped_strikethrough_joins_its_neighbours() {
    // The first and last children of the unwrapped strikethrough meet the children around it.
    assert_eq!(
        build(
            delete(concat([
                emphasis(vec![text("a")]),
                delete(concat([
                    emphasis(vec![text("b")]),
                    strong(vec![text("c")]),
                    vec![text("d")],
                ])),
                vec![text("e")],
                strong(vec![text("f")]),
            ])),
            described_normalized
        ),
        r#"paragraph(delete(emphasis("ab") strong("c") "de" strong("f")))"#
    );
    // Its first child is strikethrough too, and an empty one is removed.
    assert_eq!(
        build(
            delete(concat([
                vec![text("a")],
                delete(concat([delete(vec![text("b")]), vec![text("c")]])),
                delete(vec![text("")]),
                emphasis(vec![text("d")]),
                delete(emphasis(vec![text("e")])),
            ])),
            described_normalized
        ),
        r#"paragraph(delete("abc" emphasis("de")))"#
    );
}

#[test]
fn unwraps_links_in_links_that_are_not_autolinks() {
    // A link in a link's text is written as an autolink or not at all, so any other is unwrapped, at any depth, and an empty one removed.
    assert_eq!(
        build(
            link(concat([
                vec![text("a")],
                link(vec![text("b")]),
                emphasis(link(vec![text("c")])),
                link(vec![]),
                vec![text("d")],
            ])),
            described_normalized
        ),
        r#"paragraph(link "http://a.b"("ab" emphasis("c") "d"))"#
    );
    assert!(!build(link(link(vec![text("x")])), |editor| {
        unchanged_by_normalize(&editor)
    }));
    // Moved out of a link, a node is outside it, but a link in it stays in one, so the nodes
    // in that link keep their reach.
    // The moves are made in a session, which normalizing leaves as it is, so its commit does too.
    let document = Document::parse("[*<http://a.b>*](m)", &ParseOptions::gfm()).unwrap();
    let document = edit(document, |mut editor| {
        let paragraph = editor.children(editor.root_id()).next().unwrap();
        let outer = editor.children(paragraph).next().unwrap();
        let emphasis = editor.children(outer).next().unwrap();
        editor.detach(emphasis).unwrap();
        editor.attach(paragraph, emphasis, None).unwrap();
        assert!(normalize_unchanged(&mut editor));
        commit_unchanged(editor)
    });
    assert_eq!(to_markdown(&document).unwrap(), "[](m)*<http://a.b>*\n");
    // A parsed autolink in a link stays, and reads back.
    for source in ["[<http://a.b>](m)\n", "[x <a@b.c> y](m)\n"] {
        let document = Document::parse(source, &ParseOptions::gfm()).unwrap();
        assert!(unchanged_by_normalize(&document), "{:?}", source);
        let document = edit(document, normalize_and_commit);
        assert_eq!(to_markdown(&document).unwrap(), source);
    }
    // Text that no longer reads back as its autolink is unwrapped, and so is a title, as an autolink cannot hold one.
    let document = Document::parse("[<http://a.b>](m)", &ParseOptions::gfm()).unwrap();
    let document = edit(document, |mut editor| {
        let paragraph = editor.children(editor.root_id()).next().unwrap();
        let outer = editor.children(paragraph).next().unwrap();
        let inner = editor.children(outer).next().unwrap();
        let text_id = editor.children(inner).next().unwrap();
        let value = format!(
            "{}x",
            editor
                .view()
                .resolve()
                .node(text_id)
                .unwrap()
                .text_content()
        );
        editor.set_text(text_id, value).unwrap();
        assert!(!normalize_unchanged(&mut editor));
        commit_unchanged(editor)
    });
    assert_eq!(to_markdown(&document).unwrap(), "[http://a.bx](m)\n");
    let document = Document::parse("[<http://a.b>](m)", &ParseOptions::gfm()).unwrap();
    let document = edit(document, |mut editor| {
        let paragraph = editor.children(editor.root_id()).next().unwrap();
        let outer = editor.children(paragraph).next().unwrap();
        let inner = editor.children(outer).next().unwrap();
        editor
            .set_kind(
                inner,
                EventKind::Start(Tag::Link(Target::Resource {
                    destination: Text::Literal("http://a.b"),
                    title: Some(Text::Literal("t")),
                })),
            )
            .unwrap();
        normalize_and_commit(editor)
    });
    assert_eq!(to_markdown(&document).unwrap(), "[http://a.b](m)\n");
    // An inner link whose recorded form is cleared is no longer an autolink, and one recorded as
    // an autolink is kept.
    let document = Document::parse("[<http://a.b>](m)", &ParseOptions::gfm()).unwrap();
    let document = edit(document, |mut editor| {
        let paragraph = editor.children(editor.root_id()).next().unwrap();
        let outer = editor.children(paragraph).next().unwrap();
        let inner = editor.children(outer).next().unwrap();
        editor.set_syntax(inner, None).unwrap();
        normalize_and_commit(editor)
    });
    assert_eq!(to_markdown(&document).unwrap(), "[http://a.b](m)\n");
    let document = build(link(link(vec![text("http://a.b")])), |mut editor| {
        let paragraph = editor.children(editor.root_id()).next().unwrap();
        let outer = editor.children(paragraph).next().unwrap();
        let inner = editor.children(outer).next().unwrap();
        editor
            .set_syntax(
                inner,
                Some(NodeSyntax::Link {
                    form: base_markdown::LinkForm::Angle,
                }),
            )
            .unwrap();
        assert!(normalize_unchanged(&mut editor));
        commit_unchanged(editor)
    });
    assert_eq!(
        to_markdown(&document).unwrap(),
        "[<http://a.b>](http://a.b)\n"
    );
    // In a table cell, an autolink with a pipe is written as a resource, so it is unwrapped too.
    let document = edit(
        Document::parse("|[<http://a.b/\\|>](m)|\n|-|\n", &ParseOptions::gfm()).unwrap(),
        normalize_and_commit,
    );
    assert!(unchanged_by_normalize(&document));
    let markdown = to_markdown(&document).unwrap();
    let reparsed = edit(
        Document::parse(markdown.as_str(), &ParseOptions::gfm()).unwrap(),
        normalize_and_commit,
    );
    assert_eq!(canonical(&reparsed), canonical(&document), "{markdown:?}");
}

#[test]
fn nested_strikethrough_from_markdown_reads_back() {
    for (source, expected, tree) in [
        ("~a~~b~~c~", "~~abc~~\n", r#"paragraph(delete("abc"))"#),
        (
            "~5a~~del~~(*foo~",
            "~~5adel(\\*foo~~\n",
            r#"paragraph(delete("5adel(*foo"))"#,
        ),
    ] {
        let document = Document::parse(source, &ParseOptions::gfm()).unwrap();
        assert!(!unchanged_by_normalize(&document));
        let document = edit(document, normalize_and_commit);
        assert_eq!(describe(&document, document.root()), tree, "{source:?}");
        let markdown = to_markdown(&document).unwrap();
        assert_eq!(markdown, expected, "{source:?}");
        let reparsed = edit(
            Document::parse(markdown.as_str(), &ParseOptions::gfm()).unwrap(),
            normalize_and_commit,
        );
        // The serialized Markdown ends with a line ending, which is a separator after the paragraph.
        assert_eq!(
            describe(&reparsed, reparsed.root()),
            format!("{tree} separator"),
            "{markdown:?}"
        );
        assert_eq!(to_markdown(&reparsed).unwrap(), markdown, "{markdown:?}");
    }
}

#[test]
fn joins_adjacent_text() {
    assert_eq!(
        build(
            vec![text("a"), text(""), text("b"), text("c")],
            described_normalized
        ),
        r#"paragraph("abc")"#
    );
}

#[test]
fn joins_contiguous_source_text_without_copying() {
    let source = "abc";
    let document = build_in(
        source,
        vec![
            event(EventKind::Text(Text::Source(0..1)), 0..1),
            event(EventKind::Text(Text::Source(1..3)), 1..3),
        ],
        normalize_and_commit,
    );
    let paragraph = document.root().first_child().unwrap();
    let joined = paragraph.first_child().unwrap();
    assert!(matches!(joined.kind(), EventKind::Text(Text::Source(range)) if *range == (0..3)));
    assert_eq!(joined.span(), 0..3);
    assert_eq!(paragraph.children().count(), 1);
}

#[test]
fn parsed_text_is_one_node_per_source_slice() {
    // Markers that stay literal do not split text.
    let document = Document::parse("a.b_c:d*e~f@g <h", &ParseOptions::gfm()).unwrap();
    assert!(unchanged_by_normalize(&document));
    assert_eq!(
        describe(&document, document.root()),
        r#"paragraph("a.b_c:d*e~f@g <h")"#
    );
}

#[test]
fn joins_text_split_by_parsing() {
    // An escape splits parsed text, because its value is not one slice of the source.
    let document = Document::parse("a\\*b&amp;c", &ParseOptions::default()).unwrap();
    assert!(!unchanged_by_normalize(&document));
    let document = edit(document, normalize_and_commit);
    assert!(unchanged_by_normalize(&document));
    assert_eq!(
        describe(&document, document.root()),
        r#"paragraph("a*b&c")"#
    );
    let joined = document
        .root()
        .first_child()
        .unwrap()
        .first_child()
        .unwrap();
    assert_eq!(joined.span(), 0..10);
}

#[test]
fn joined_span_keeps_the_nonempty_span() {
    let source = "abcd";
    let spans = |left: std::ops::Range<usize>, right: std::ops::Range<usize>| {
        let document = build_in(
            source,
            vec![
                event(EventKind::Text(Text::Literal("x")), left),
                event(EventKind::Text(Text::Literal("y")), right),
            ],
            normalize_and_commit,
        );
        let paragraph = document.root().first_child().unwrap();
        let joined = paragraph.first_child().unwrap();
        let resolution = document.resolve();
        assert_eq!(resolution.at(paragraph).unwrap().text_content(), "xy");
        joined.span()
    };
    assert_eq!(spans(0..0, 1..3), 1..3);
    assert_eq!(spans(1..2, 0..0), 1..2);
    assert_eq!(spans(2..4, 0..1), 0..4);
}

#[test]
fn merges_adjacent_attention_of_the_same_kind() {
    assert_eq!(
        build(
            concat([
                emphasis(vec![text("a")]),
                emphasis(vec![text("b")]),
                emphasis(vec![text("c")]),
            ]),
            described_normalized
        ),
        r#"paragraph(emphasis("abc"))"#
    );
    assert_eq!(
        build(
            concat([
                strong(vec![text("a")]),
                vec![text("")],
                strong(vec![text("b")]),
            ]),
            described_normalized
        ),
        r#"paragraph(strong("ab"))"#
    );
    assert_eq!(
        build(
            concat([delete(vec![]), delete(vec![text("b")]), delete(vec![])]),
            described_normalized
        ),
        r#"paragraph(delete("b"))"#
    );
    // Different kinds stay apart.
    assert_eq!(
        build(
            concat([
                emphasis(vec![text("a")]),
                strong(vec![text("b")]),
                emphasis(vec![text("c")]),
            ]),
            described_normalized
        ),
        r#"paragraph(emphasis("a") strong("b") emphasis("c"))"#
    );
}

#[test]
fn merging_applies_the_rules_again_at_the_join() {
    assert_eq!(
        build(
            concat([
                strong(concat([
                    vec![text("a")],
                    emphasis(vec![text("b")]),
                    vec![text("")]
                ])),
                strong(concat([emphasis(vec![text("c")]), vec![text("d")]])),
            ]),
            described_normalized
        ),
        r#"paragraph(strong("a" emphasis("bc") "d"))"#
    );
}

#[test]
fn rejects_separators_in_phrasing() {
    let mut builder = DocumentBuilder::new();
    let events = vec![
        start(Tag::Document {
            line_ending: None,
            frontmatter: None,
        }),
        start(Tag::Paragraph),
        text("a"),
        separator(),
    ];
    assert!(matches!(
        builder.consume(&mut events.into_iter(), usize::MAX),
        Err(StreamError::InvalidNesting)
    ));
    build(concat([emphasis(vec![text("a")])]), |mut editor| {
        let paragraph = editor.children(editor.root_id()).next().unwrap();
        let emphasis = editor.children(paragraph).next().unwrap();
        for parent in [paragraph, emphasis] {
            assert!(matches!(
                editor.append_child(
                    parent,
                    EventKind::Separator {
                        value: Text::Literal("\n"),
                        conditional: false,
                    },
                ),
                Err(StreamError::InvalidNesting)
            ));
        }
    });
}

#[test]
fn keeps_separators_between_blocks() {
    let document = Document::parse(
        "a\\

b

> c
",
        &ParseOptions::default(),
    )
    .unwrap();
    let events = |document: &Document<&str>| {
        document
            .events()
            .map(|event| format!("{:?}", event.unwrap()))
            .collect::<Vec<_>>()
    };
    let before = events(&document);
    assert!(before.iter().any(|event| event.contains("Separator")));
    let document = edit(document, normalize_and_commit);
    assert_eq!(events(&document), before);
    // Text cannot sit beside a separator directly in a quote.
    build(vec![], |mut editor| {
        let root = editor.root_id();
        let quote = editor
            .append_child(root, EventKind::Start(Tag::BlockQuote))
            .unwrap();
        assert!(matches!(
            editor.append_child(quote, EventKind::Text(Text::Literal("a"))),
            Err(StreamError::InvalidNesting)
        ));
    });
}

#[test]
fn leaves_detached_trees_as_they_are() {
    // Only the document's tree is normalized: a detached one, whatever it holds, is left as it
    // is, and so are the roots that the tree's normalizing detaches.
    // The trees are detached and normalized in a session, whose view shows them until the commit
    // frees them.
    build(
        concat([
            vec![text("a"), text("b")],
            emphasis(vec![text(""), text("")]),
            delete(concat([vec![text("c")], delete(vec![text("d")])])),
            emphasis(concat([
                vec![text(" e")],
                strong(vec![text(" f ")]),
                vec![text(" ")],
            ])),
        ]),
        |mut editor| {
            let root = editor.root_id();
            let paragraph = editor.children(root).next().unwrap();
            let children: Vec<NodeId> = editor.children(paragraph).collect();
            for &child in &children[2..] {
                editor.detach(child).unwrap();
            }
            let view = editor.view();
            let detached: Vec<String> = children[2..]
                .iter()
                .map(|&id| describe(&view, view.node(id).unwrap()))
                .collect();
            assert_eq!(
                detached,
                [
                    r#"emphasis("" "")"#,
                    r#"delete("c" delete("d"))"#,
                    r#"emphasis(" e" strong(" f ") " ")"#,
                ]
            );
            editor.detach(paragraph).unwrap();
            let view = editor.view();
            let before = describe(&view, view.node(paragraph).unwrap());
            editor.normalize();
            assert!(normalize_unchanged(&mut editor));
            let view = editor.view();
            assert_eq!(describe(&view, view.node(paragraph).unwrap()), before);
            assert_eq!(
                children[2..]
                    .iter()
                    .map(|&id| describe(&view, view.node(id).unwrap()))
                    .collect::<Vec<_>>(),
                detached
            );
            // Attached, the same paragraph is normalized.
            editor.attach(root, paragraph, None).unwrap();
            editor.normalize();
            let view = editor.view();
            assert_eq!(
                describe(&view, view.node(paragraph).unwrap()),
                r#"paragraph("ab")"#
            );
            commit_unchanged(editor);
        },
    );
    // What normalizing removes from the tree is freed, and normalizing again changes no slot of
    // the arena.
    build(
        concat([
            vec![text("a")],
            strong(concat([vec![text("")], emphasis(vec![text("")])])),
        ]),
        |mut editor| {
            let paragraph = editor.children(editor.root_id()).next().unwrap();
            let removed = editor.children(paragraph).nth(1).unwrap();
            editor.normalize();
            let view = editor.view();
            assert!(view.node(removed).is_none());
            assert_eq!(view.syntax(removed), None);
            let once = format!("{:?}", view.slots().collect::<Vec<_>>());
            editor.normalize();
            assert_eq!(
                format!("{:?}", editor.view().slots().collect::<Vec<_>>()),
                once
            );
        },
    );
}

#[test]
fn refreshes_the_item_it_changes() {
    let events = vec![
        start(Tag::Document {
            line_ending: None,
            frontmatter: None,
        }),
        start(Tag::List {
            start: None,
            tight: true,
        }),
        start(Tag::Item {
            checked: None,
            spread: false,
        }),
        start(Tag::Paragraph),
        text("a"),
        end(TagKind::Paragraph),
        start(Tag::Paragraph),
        end(TagKind::Paragraph),
        end(TagKind::Item),
        end(TagKind::List),
        end(TagKind::Document),
    ];
    let mut builder = DocumentBuilder::new();
    builder
        .consume(&mut events.into_iter(), usize::MAX)
        .unwrap();
    let (document, expected) = builder
        .finish(
            String::new(),
            base_markdown::MarkdownOptions::default(),
            |document| {
                let list = document.children(document.root_id()).next().unwrap();
                let item = document.children(list).next().unwrap();
                // The item ends in its empty tight paragraph, which renders nothing, as it does once
                // normalizing removes it and the item ends in the paragraph before it.
                let expected = "<ul>\n<li>a</li>\n</ul>";
                assert_eq!(rendered(&document), expected);
                let mut item_html = String::new();
                document
                    .view()
                    .resolve()
                    .node(item)
                    .unwrap()
                    .render_node(&CompileOptions::default(), &mut item_html)
                    .unwrap();
                assert_eq!(item_html, "<li>a</li>");
                (normalize_and_commit(document), expected)
            },
        )
        .unwrap();
    let item = document
        .root()
        .first_child()
        .unwrap()
        .first_child()
        .unwrap();
    assert_eq!(item.children().count(), 1);
    assert_eq!(rendered(&document), expected);
}

#[test]
fn normalize_changes_each_shape() {
    assert!(build(vec![text("a")], |editor| unchanged_by_normalize(
        &editor
    )));
    assert!(build(
        concat([emphasis(vec![text("a")]), strong(vec![text("b")])]),
        |editor| unchanged_by_normalize(&editor)
    ));
    assert!(!build(vec![text("")], |editor| unchanged_by_normalize(
        &editor
    )));
    assert!(!build(vec![text("a"), text("b")], |editor| {
        unchanged_by_normalize(&editor)
    }));
    assert!(!build(
        concat([delete(vec![text("a")]), delete(vec![text("b")])]),
        |editor| unchanged_by_normalize(&editor)
    ));
    assert!(!build(emphasis(vec![text("a"), text("")]), |editor| {
        unchanged_by_normalize(&editor)
    }));
    assert!(!build(
        concat([vec![text("a")], strong(vec![])]),
        |editor| unchanged_by_normalize(&editor)
    ));
    assert!(!build(
        delete(emphasis(delete(vec![text("a")]))),
        |editor| unchanged_by_normalize(&editor)
    ));
    assert!(build(delete(emphasis(vec![text("a")])), |editor| {
        unchanged_by_normalize(&editor)
    }));
    assert!(build(
        concat([delete(vec![text("a")]), emphasis(delete(vec![text("b")]))]),
        |editor| unchanged_by_normalize(&editor)
    ));
}

#[test]
fn normalizing_a_normalized_document_changes_nothing() {
    let source =
        "# Title\n\nSome *emphasis*, **strong** and ~~struck~~ text.\n\n- [x] item\n- other\n";
    let document = Document::parse(source, &ParseOptions::gfm()).unwrap();
    assert!(unchanged_by_normalize(&document));
    let events = |document: &Document<&str>| {
        document
            .events()
            .map(|event| format!("{:?}", event.unwrap()))
            .collect::<Vec<_>>()
    };
    let before = events(&document);
    let document = edit(document, normalize_and_commit);
    assert_eq!(events(&document), before);
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn merging_nested_attention_is_linear() {
    // Each merge exposes another pair to merge one level down. The serializer recurses per level, so only normalizing is timed.
    let nested = |depth: usize| {
        let mut events = Vec::new();
        for _ in 0..depth {
            events.push(start(Tag::Strong));
            events.push(start(Tag::Emphasis));
        }
        events.push(text("a"));
        for _ in 0..depth {
            events.push(end(TagKind::Emphasis));
            events.push(end(TagKind::Strong));
        }
        events
    };
    assert_linear("nested attention", 1 << 11, |size| {
        build(
            concat([nested(size / 4), nested(size / 4)]),
            |mut editor| {
                let started = Instant::now();
                editor.normalize();
                let elapsed = started.elapsed();
                let document = commit_unchanged(editor);
                assert!(unchanged_by_normalize(&document));
                // The emphasis in emphasis and strong in strong are unwrapped, and the text joined.
                assert_eq!(document.root().descendants().count(), 5);
                elapsed
            },
        )
    });
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn removing_nested_empty_attention_is_linear() {
    // The serializer recurses per level, so only normalizing is timed.
    assert_linear("nested empty attention", 1 << 11, |size| {
        let mut events = vec![text("a")];
        events.extend((0..size).map(|_| start(Tag::Emphasis)));
        events.push(text(""));
        events.extend((0..size).map(|_| end(TagKind::Emphasis)));
        events.push(text("b"));
        build(events, |mut editor| {
            let started = Instant::now();
            editor.normalize();
            let elapsed = started.elapsed();
            let document = commit_unchanged(editor);
            assert!(unchanged_by_normalize(&document));
            assert_eq!(document.root().descendants().count(), 3);
            elapsed
        })
    });
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn unwrapping_nested_strikethrough_is_linear() {
    // Whether a node is inside strikethrough, emphasis or strong is counted on the way down, not found by searching its ancestors, so a deep chain of them in turn is unwrapped to one of each in linear time. Only normalizing is timed, as the serializer recurses per level.
    assert_linear(
        "strikethrough in turn with strong and emphasis",
        1 << 11,
        |size| {
            let cycles = size / 3;
            let mut events = Vec::new();
            for _ in 0..cycles {
                events.push(start(Tag::Delete));
                events.push(start(Tag::Strong));
                events.push(start(Tag::Emphasis));
            }
            events.push(text("a"));
            for _ in 0..cycles {
                events.push(end(TagKind::Emphasis));
                events.push(end(TagKind::Strong));
                events.push(end(TagKind::Delete));
            }
            build(events, |mut editor| {
                let started = Instant::now();
                editor.normalize();
                let elapsed = started.elapsed();
                let document = commit_unchanged(editor);
                assert!(unchanged_by_normalize(&document));
                assert_eq!(document.root().descendants().count(), 6);
                elapsed
            })
        },
    );
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn appending_to_an_item_is_linear() {
    // Appending finds the parent's last child from the child appended before, rather than walking its children, and refreshes an item's ending from the appended child alone. An item takes both paths.
    assert_linear("appending to an item", 1 << 11, |size| {
        // The session is opened before the timed part, as parsing is.
        let document = Document::parse("- a\n", &ParseOptions::default()).unwrap();
        edit(document, |mut editor| {
            let list = editor.children(editor.root_id()).next().unwrap();
            let item = editor.children(list).next().unwrap();
            let started = Instant::now();
            for _ in 0..size {
                let paragraph = editor
                    .append_child(item, EventKind::Start(Tag::Paragraph))
                    .unwrap();
                editor
                    .append_child(paragraph, EventKind::Text(Text::Literal("b")))
                    .unwrap();
            }
            let elapsed = started.elapsed();
            assert_eq!(editor.view().children(item).count(), size + 1);
            elapsed
        })
    });
}

// An item's closing tag has a line break before it unless the last child that can end it is a
// tight paragraph, as its children decide when it is rendered, however it was edited.
#[test]
fn an_item_ends_as_its_last_block_does() {
    // The edits are made in a session, whose view renders the tree as they leave it.
    let html = |editor: &Editor<&str>| editor.view().html();
    let document = Document::parse("- a\n", &ParseOptions::default()).unwrap();
    edit(document, |mut editor| {
        let list = editor.children(editor.root_id()).next().unwrap();
        let item = editor.children(list).next().unwrap();
        assert_eq!(html(&editor), "<ul>\n<li>a</li>\n</ul>\n");
        let rule = editor.append_child(item, EventKind::Rule).unwrap();
        assert_eq!(html(&editor), "<ul>\n<li>a\n<hr />\n</li>\n</ul>\n");
        // A definition writes nothing after the item's last line, so the item still ends as before.
        editor
            .append_child(
                item,
                EventKind::Definition {
                    label: Text::Literal("x"),
                    destination: Text::Literal("y"),
                    title: None,
                },
            )
            .unwrap();
        assert_eq!(html(&editor), "<ul>\n<li>a\n<hr />\n</li>\n</ul>\n");
        let paragraph = editor
            .append_child(item, EventKind::Start(Tag::Paragraph))
            .unwrap();
        editor
            .append_child(paragraph, EventKind::Text(Text::Literal("b")))
            .unwrap();
        // The paragraph after the rule starts a line, as it would after the parser's separator.
        assert_eq!(html(&editor), "<ul>\n<li>a\n<hr />\nb</li>\n</ul>\n");
        // Moving the rule after the paragraph makes it the item's last block again.
        editor.attach(item, rule, None).unwrap();
        assert_eq!(html(&editor), "<ul>\n<li>ab\n<hr />\n</li>\n</ul>\n");
        editor.detach(rule).unwrap();
        assert_eq!(html(&editor), "<ul>\n<li>ab</li>\n</ul>\n");
    });
}

// A tight paragraph after a leaf block and a definition in an item renders on a line of its own,
// as the parser renders those blocks, and as the item reads back once written, though no
// separator follows the block once it is moved in, as the parser would put one there.
#[test]
fn a_tight_paragraph_after_a_block_and_a_definition_starts_a_line() {
    let html = |document: &Document<String>| {
        let mut output = String::new();
        document
            .render_html(&CompileOptions::default(), &mut output)
            .unwrap();
        output
    };
    let options = ParseOptions::gfm();
    for (block, rendered) in [
        ("***", "<hr />"),
        ("# h", "<h1>h</h1>"),
        ("h\n=", "<h1>h</h1>"),
        ("```\nc\n```", "<pre><code>c\n</code></pre>"),
        ("    c", "<pre><code>c\n</code></pre>"),
        ("<!-- x -->", "&lt;!-- x --&gt;"),
        (
            "| a |\n| - |\n| b |",
            "<table>\n<thead>\n<tr>\n<th>a</th>\n</tr>\n</thead>\n<tbody>\n<tr>\n<td>b</td>\n</tr>\n</tbody>\n</table>",
        ),
    ] {
        let document = Document::parse(format!("{block}\n\n- q\n- z\n"), &options).unwrap();
        // The edits are made in a session, whose view renders the tree as they leave it.
        let document = edit(document, |mut editor| {
            let (moved, separator, list) = {
                let mut children = editor.children(editor.root_id());
                (
                    children.next().unwrap(),
                    children.next().unwrap(),
                    children.next().unwrap(),
                )
            };
            let item = editor.children(list).next().unwrap();
            let paragraph = editor.children(item).next().unwrap();
            editor.detach(separator).unwrap();
            editor.attach(item, moved, Some(paragraph)).unwrap();
            let definition = editor
                .append_child(
                    item,
                    EventKind::Definition {
                        label: Text::Literal("d"),
                        destination: Text::Literal("/d"),
                        title: None,
                    },
                )
                .unwrap();
            editor.attach(item, definition, Some(paragraph)).unwrap();
            let expected = format!("<ul>\n<li>\n{rendered}\nq</li>\n<li>z</li>\n</ul>\n");
            assert_eq!(editor.view().html(), expected, "{block:?}");
            // A table cannot be followed by a definition in a tight item, which would read as its
            // row, so only the other blocks are parsed there.
            if !block.starts_with('|') {
                let indented = block.replace('\n', "\n  ");
                let parsed =
                    Document::parse(format!("- {indented}\n  [d]: /d\n  q\n- z\n"), &options).unwrap();
                assert_eq!(html(&parsed), expected, "{block:?}");
            }
            normalize_and_commit(editor)
        });
        let written = to_markdown(&document).unwrap();
        let read = Document::parse(written.clone(), &options).unwrap();
        assert_eq!(html(&read), html(&document), "{block:?} {written:?}");
    }
}

#[test]
fn appending_after_an_edit_elsewhere_finds_the_last_child() {
    // The edits are made in a session, whose view shows the tree as they leave it, which the
    // commit would normalize.
    build(vec![], |mut editor| {
        let root = editor.root_id();
        let paragraph = editor.children(root).next().unwrap();
        let first = editor
            .append_child(paragraph, EventKind::Start(Tag::Emphasis))
            .unwrap();
        editor
            .append_child(first, EventKind::Text(Text::Literal("a")))
            .unwrap();
        // The last appended node is in another parent, so the paragraph's last child is found by walking.
        editor
            .append_child(paragraph, EventKind::Text(Text::Literal("b")))
            .unwrap();
        // The last appended node is no longer last once a node is attached after it.
        let moved = editor
            .append_child(first, EventKind::Text(Text::Literal("d")))
            .unwrap();
        let last = editor
            .append_child(paragraph, EventKind::Text(Text::Literal("c")))
            .unwrap();
        editor.attach(paragraph, moved, None).unwrap();
        assert!(editor.view().node(last).unwrap().next_sibling().is_some());
        editor
            .append_child(paragraph, EventKind::Text(Text::Literal("e")))
            .unwrap();
        let view = editor.view();
        assert_eq!(
            describe(&view, view.root()),
            r#"paragraph(emphasis("a") "b" "c" "d" "e")"#
        );
    });
}

fn image(
    children: Vec<Result<Event<'static>, StreamError>>,
) -> Vec<Result<Event<'static>, StreamError>> {
    attention(
        Tag::Image(Target::Resource {
            destination: Text::Literal("http://a.b"),
            title: None,
        }),
        TagKind::Image,
        children,
    )
}

// The serializer no longer skips empty text, reads across text nodes, or merges attention. Each shape it used to handle serializes, once normalized, exactly as the normal tree written directly.
#[test]
fn normalizing_replaces_serializer_coping() {
    let cases = [
        // Empty text between attention, which the serializer skipped when looking ahead.
        (
            concat([
                emphasis(vec![text("a ")]),
                vec![text(""), text("")],
                emphasis(vec![text("b")]),
            ]),
            emphasis(vec![text("a b")]),
        ),
        // Empty text at the edge of attention, which the serializer skipped to find the edge character.
        (
            concat([
                vec![text("a")],
                emphasis(vec![text(""), text("*b"), text("")]),
                vec![text("c")],
            ]),
            concat([vec![text("a")], emphasis(vec![text("*b")]), vec![text("c")]]),
        ),
        // Adjacent attention of the same kind, which the serializer wrote as one node.
        (
            concat([strong(vec![text("a")]), strong(vec![text("b")])]),
            strong(vec![text("ab")]),
        ),
        // Text split before a tilde run, whose start the serializer carried over to the next text.
        (
            concat([delete(vec![text("a")]), vec![text("~"), text("~b")]]),
            concat([delete(vec![text("a")]), vec![text("~~b")]]),
        ),
        // Spaces after a link split over several texts, which the serializer read in turn.
        (
            concat([
                link(vec![text("http://a.b")]),
                vec![text(" "), text(""), text(" x")],
            ]),
            concat([link(vec![text("http://a.b")]), vec![text("  x")]]),
        ),
    ];
    for (unnormalized, normal) in cases {
        let (document, normal) = build(unnormalized, |document| {
            let normal = build(normal, |normal| {
                assert!(!unchanged_by_normalize(&document));
                assert!(unchanged_by_normalize(&normal));
                commit_unchanged(normal)
            });
            (normalize_and_commit(document), normal)
        });
        assert_eq!(
            describe(&document, document.root()),
            describe(&normal, normal.root())
        );
        let markdown = to_markdown(&normal).unwrap();
        assert_eq!(to_markdown(&document).unwrap(), markdown);
        // The normal tree reads back from its Markdown.
        let reparsed = edit(
            Document::parse(markdown.as_str(), &ParseOptions::gfm()).unwrap(),
            normalize_and_commit,
        );
        let paragraph = reparsed.root().first_child().unwrap();
        let expected = normal.root().first_child().unwrap();
        assert_eq!(
            describe(&reparsed, paragraph),
            describe(&normal, expected),
            "{markdown:?}"
        );
    }
}

/// Normalize the tree of `editor`'s session, which normalizing changes, and describe it
/// (`described_normalized`).
fn normalizes_to(editor: Editor<'_, String>) -> String {
    assert!(!unchanged_by_normalize(&editor));
    described_normalized(editor)
}

#[test]
fn joins_adjacent_code() {
    assert_eq!(
        build(
            vec![
                code("a", None),
                code("b", None),
                code("c", Some("rust")),
                text("z"),
                code("d", Some("rust")),
                code("e", None),
            ],
            normalizes_to
        ),
        r#"paragraph(code "ab" code "c" "rust" "z" code "de" "rust")"#
    );
    // Code joins across what is removed between it, and once a merge brings it together.
    assert_eq!(
        build(
            concat([
                vec![code("a", None), text("")],
                emphasis(vec![]),
                vec![code("b", None)],
                emphasis(vec![code("c", None)]),
                emphasis(vec![code("d", None)]),
            ]),
            normalizes_to
        ),
        r#"paragraph(code "ab" emphasis(code "cd"))"#
    );
}

#[test]
fn moves_whitespace_out_of_attention() {
    assert_eq!(
        build(
            concat([
                vec![text("a")],
                emphasis(vec![text(" b ")]),
                vec![text("c")],
            ]),
            normalizes_to
        ),
        r#"paragraph("a " emphasis("b") " c")"#
    );
    // Through nested attention, joining what moved to the text beside it.
    assert_eq!(
        build(
            concat([
                vec![text("a")],
                strong(concat([
                    emphasis(vec![text("\u{a0}\u{3000}b")]),
                    vec![text("c")],
                    delete(vec![text("d\t"), text("\n")]),
                ])),
                vec![text("e")],
            ]),
            normalizes_to
        ),
        r#"paragraph("a\u{a0}\u{3000}" strong(emphasis("b") "c" delete("d")) "\t\ne")"#
    );
    // Attention of whitespace alone is removed, and the whitespace takes its place.
    assert_eq!(
        build(
            concat([
                vec![text("a")],
                emphasis(strong(vec![text(" "), text("\n")])),
                vec![text("b")],
            ]),
            normalizes_to
        ),
        r#"paragraph("a \nb")"#
    );
    // A hard break at the start stays; one at the end moves out.
    assert_eq!(
        build(
            concat([
                vec![text("a")],
                emphasis(vec![hard(), text("b"), hard()]),
                vec![text("c")],
            ]),
            normalizes_to
        ),
        r#"paragraph("a" emphasis(break "b") break "c")"#
    );
    // Links and images keep whitespace at their edges.
    assert_eq!(
        build(
            concat([vec![text("a")], link(vec![text(" b ")]), vec![text("c")],]),
            described_normalized
        ),
        r#"paragraph("a" link "http://a.b"(" b ") "c")"#
    );
    // Whitespace inside a link at the edge of attention stays in the link.
    assert_eq!(
        build(
            concat([
                vec![text("a")],
                emphasis(concat([link(vec![text(" b")]), vec![text(" ")]])),
            ]),
            normalizes_to
        ),
        r#"paragraph("a" emphasis(link "http://a.b"(" b")) " ")"#
    );
}

#[test]
fn whitespace_moved_out_merges_what_it_separated() {
    // Once the whitespace moves out, the strong it left empty is removed and the emphasis on either side meets.
    assert_eq!(
        build(
            concat([
                emphasis(vec![text("a")]),
                strong(vec![text(" ")]),
                emphasis(vec![text("b")]),
            ]),
            normalizes_to
        ),
        r#"paragraph(emphasis("a") " " emphasis("b"))"#
    );
    // Attention that meets once empty attention is removed merges first, so whitespace between the two stays inside.
    assert_eq!(
        build(
            concat([
                emphasis(vec![text("a")]),
                strong(vec![text("")]),
                emphasis(vec![text(" b")]),
            ]),
            normalizes_to
        ),
        r#"paragraph(emphasis("a b"))"#
    );
}

#[test]
fn keeps_whitespace_at_the_edges_of_blocks() {
    // Whitespace is text, which normalizing never changes, so it stays at the edges of a paragraph, heading or table cell, where the serializer encodes it, a line ending too.
    assert_eq!(
        build(
            vec![text("\n"), text(" \t\na b\n "), text("\n")],
            normalizes_to
        ),
        r#"paragraph("\n \t\na b\n \n")"#
    );
    for blocks in [
        paragraph(vec![text("\r a\r\n")]),
        paragraph(vec![text(" "), html("<b>"), text(" ")]),
        paragraph(vec![hard(), text(" a")]),
        heading(vec![text(" \u{a0}a\u{a0} ")]),
        table(vec![text("\ta ")]),
    ] {
        build_blocks(blocks, |document| {
            assert!(
                unchanged_by_normalize(&document),
                "{}",
                describe(&document, document.root_node())
            );
        });
    }
    // Whitespace that moved out of attention stays too.
    assert_eq!(
        build_blocks(
            table(concat([
                emphasis(vec![text(" a")]),
                strong(vec![text("b ")]),
            ])),
            normalizes_to
        ),
        r#"Start(Table { alignments: [None] })(Start(TableHead)(Start(TableRow)(cell(" " emphasis("a") strong("b") " ")) separator))"#
    );
    assert_eq!(
        build(
            concat([emphasis(vec![text(" ")]), vec![html("<b>")]]),
            normalizes_to
        ),
        r#"paragraph(" " Html { value: Literal("<b>"), block: false }())"#
    );
    // The serializer writes the whitespace so that it reads back, including before inline HTML, which would otherwise start a line, where it can start an HTML block.
    for (source, expected) in [
        ("&#x20;hi&#x20;", "&#x20;hi&#x20;\n"),
        ("&#x9;", "&#x9;\n"),
        ("# &#x20;a&#x20;", "# &#x20;a&#x20;\n"),
        ("| &#x20;a&#x20; |\n| - |", "| &#x20;a&#x20; |\n| --- |\n"),
        ("*&#x20;a&#x20;*", "&#x20;*a*&#x20;\n"),
        ("&#x20;<b>", "&#x20;<b>\n"),
        ("<b>&#x20;", "<b>&#x20;\n"),
        ("&#x20;&#x20;<b>\n- a", "&#x20; <b>\n\n- a\n"),
        ("- <b>&#x20;", "- <b>&#x20;\n"),
        ("&#xA;<div>", "&#xA;<div>\n"),
    ] {
        let document = edit(
            Document::parse(source.to_owned(), &ParseOptions::default()).unwrap(),
            normalize_and_commit,
        );
        assert!(unchanged_by_normalize(&document), "{}", source);
        let output = to_markdown(&document).unwrap();
        assert_eq!(output, expected, "{source}");
        let reparsed = edit(
            Document::parse(output.clone(), &ParseOptions::default()).unwrap(),
            normalize_and_commit,
        );
        assert!(unchanged_by_normalize(&reparsed), "{}", source);
        let html = |document: &Document<String>| {
            let mut html = String::new();
            document
                .render_html(&CompileOptions::default(), &mut html)
                .unwrap();
            // The final line ending follows the output's, and the source has none.
            html.trim_end().to_owned()
        };
        assert_eq!(html(&reparsed), html(&document), "{source}");
        assert_eq!(to_markdown(&reparsed).unwrap(), output, "{source}");
    }
}

#[test]
fn removes_hard_breaks_at_the_end_of_a_block() {
    assert_eq!(
        build(
            concat([
                vec![text("a"), hard(), text(" "), hard()],
                emphasis(vec![text("b"), hard(), text("\n")]),
                vec![hard()],
            ]),
            normalizes_to
        ),
        r#"paragraph("a" break " " break emphasis("b") break "\n")"#
    );
    // A line ending in text is not a break, so the breaks before it stay.
    assert!(build(vec![text("a"), hard(), text("\n")], |editor| {
        unchanged_by_normalize(&editor)
    }));
    // Breaks alone are trimmed away, and the paragraph left empty with them.
    assert_eq!(
        build_blocks(
            concat([
                paragraph(vec![text("a")]),
                vec![separator()],
                paragraph(concat([vec![hard()], emphasis(vec![hard()]), vec![hard()]])),
            ]),
            normalizes_to
        ),
        r#"paragraph("a")"#
    );
}

// A table cell is one line, so a break in one has no spelling, as the parser never reads one there
// (#214). The rule looks at ancestors, so a cell can be built with one, which normalizing makes
// text of a line ending, written `&#xA;`, as a line ending in text is (`HardBreakToText`), decided
// by the maintainer on 2026-12-30, so the writer writes it (contract 1.2).
#[test]
fn table_cells_hold_no_breaks() {
    for (cell, written) in [
        (vec![text("a"), hard(), text("b")], "a&#xA;b"),
        (
            emphasis(vec![text("a"), text("\n"), text("c")]),
            "*a&#xA;c*",
        ),
        (
            delete(emphasis(vec![text("d"), hard(), text("e")])),
            "~~*d&#xA;e*~~",
        ),
        // At an edge, a hard break is trimmed as in a paragraph only at the end, so a hard break
        // first stays, and is text, and a line ending in text is content, which stays at either.
        (vec![hard(), text("f"), text("\n")], "&#xA;f&#xA;"),
        // A hard break at the start of attention, which stays there in a paragraph, moves out of
        // it first, through each level, so that its text is not at the attention's edge, and the
        // line endings in text at the attention's edges move out to the cell's.
        (
            concat([vec![text("x")], emphasis(vec![hard(), text("g")])]),
            "x&#xA;*g*",
        ),
        (strong(emphasis(vec![hard(), text("h")])), "&#xA;**_h_**"),
        (
            emphasis(vec![text("\n"), text("i"), text("\n")]),
            "&#xA;*i*&#xA;",
        ),
    ] {
        let mut events = vec![start(Tag::Document {
            line_ending: None,
            frontmatter: None,
        })];
        events.extend(table(cell));
        events.push(end(TagKind::Document));
        let mut builder = DocumentBuilder::new();
        builder
            .consume(&mut events.into_iter(), usize::MAX)
            .unwrap();
        let document = builder
            .finish(
                String::new(),
                base_markdown::MarkdownOptions::default(),
                normalize_and_commit,
            )
            .unwrap();
        assert_eq!(
            base_markdown::to_markdown(&document).unwrap(),
            format!("| {} |\n| --- |\n", written)
        );
    }
}

// A line ending in text at an edge of a table cell or a heading of level 3 to 6 is content, which
// normalizing keeps, as at a paragraph's, decided by the maintainer on 2026-12-31: the HTML and the
// text content hold it, and so does a heading's anchor, and it is written `&#xA;`. A hard break that
// ends one is trimmed, as at a paragraph's end.
#[test]
fn line_endings_at_the_edges_of_one_line_blocks_stay() {
    let options = ParseOptions::gfm();
    let html = |document: &Document<String>| {
        let mut out = String::new();
        document
            .render_html(
                &CompileOptions {
                    heading_ids: true,
                    ..CompileOptions::default()
                },
                &mut out,
            )
            .unwrap();
        out
    };
    let cell = |content: &str| {
        format!("<table>\n<thead>\n<tr>\n<th>a</th>\n</tr>\n</thead>\n<tbody>\n<tr>\n<td>{content}</td>\n</tr>\n</tbody>\n</table>\n")
    };
    let heading = |id: &str, content: &str| format!("<h3 id=\"{id}\">{content}</h3>\n");
    // The source, the text the break is added next to, whether it is a hard break, whether it is
    // added first, and what the block then renders, holds and is written as.
    for (source, target, hard, first, rendered, content, written) in [
        (
            "| a |\n| - |\n| c |\n",
            "c",
            false,
            true,
            cell("\nc"),
            "\nc",
            "| a |\n| --- |\n| &#xA;c |\n",
        ),
        (
            "| a |\n| - |\n| c |\n",
            "c",
            false,
            false,
            cell("c\n"),
            "c\n",
            "| a |\n| --- |\n| c&#xA; |\n",
        ),
        (
            "| a |\n| - |\n| c |\n",
            "c",
            true,
            false,
            cell("c"),
            "c",
            "| a |\n| --- |\n| c |\n",
        ),
        (
            "### Real documents\n",
            "Real documents",
            false,
            true,
            heading("-real-documents", "\nReal documents"),
            "\nReal documents",
            "### &#xA;Real documents\n",
        ),
        (
            "### Real documents\n",
            "Real documents",
            false,
            false,
            heading("real-documents", "Real documents\n"),
            "Real documents\n",
            "### Real documents&#xA;\n",
        ),
        (
            "### Real documents\n",
            "Real documents",
            true,
            false,
            heading("real-documents", "Real documents"),
            "Real documents",
            "### Real documents\n",
        ),
    ] {
        let case = format!(
            "{:?} {} {}",
            source,
            if hard { "hard" } else { "soft" },
            first
        );
        let document = Document::parse(source.to_owned(), &options).unwrap();
        let document = edit(document, |mut editor| {
            let text = editor
                .view()
                .root()
                .descendants()
                .find(|node| matches!(node.kind(), EventKind::Text(value) if value.resolve(source).unwrap() == target))
                .unwrap();
            let (parent, at) = (text.parent().unwrap().id(), text.id());
            let kind = if hard {
                EventKind::HardBreak
            } else {
                EventKind::Text(Text::Literal("\n"))
            };
            let added = editor.append_child(parent, kind).unwrap();
            if first {
                editor.attach(parent, added, Some(at)).unwrap();
            }
            editor.commit()
        });
        assert_eq!(html(&document), rendered, "{}", case);
        let block = document
            .root()
            .descendants()
            .find(|node| {
                matches!(
                    node.kind(),
                    EventKind::Start(Tag::Heading(_)) | EventKind::Start(Tag::TableCell)
                ) && node.descendants().any(|node| matches!(node.kind(), EventKind::Text(_)))
                    && !node.descendants().any(|node| matches!(node.kind(), EventKind::Text(value) if value.resolve(document.source()).unwrap() == "a"))
            })
            .unwrap();
        assert_eq!(
            document.resolve().at(block).unwrap().text_content(),
            content,
            "{}",
            case
        );
        assert_eq!(to_markdown(&document).unwrap(), written, "{}", case);
    }
}

#[test]
fn removes_empty_paragraphs_with_one_separator() {
    let blank = || paragraph(vec![text(""), hard()]);
    assert_eq!(
        build_blocks(
            concat([
                blank(),
                vec![separator()],
                paragraph(vec![text("a")]),
                vec![separator()],
                blank(),
                vec![separator()],
                paragraph(vec![]),
                vec![separator()],
                paragraph(vec![text("b")]),
                vec![separator()],
                blank(),
            ]),
            normalizes_to
        ),
        r#"paragraph("a") separator paragraph("b")"#
    );
    // Adjacent separators lose only one each.
    assert_eq!(
        build_blocks(
            concat([
                paragraph(vec![text("a")]),
                vec![separator(), separator()],
                blank(),
                blank(),
            ]),
            normalizes_to
        ),
        r#"paragraph("a")"#
    );
}

#[test]
fn keeps_task_markers_with_nothing_written_after_them() {
    let item = |children| {
        attention(
            Tag::List {
                start: None,
                tight: true,
            },
            TagKind::List,
            attention(
                Tag::Item {
                    checked: Some(false),
                    spread: false,
                },
                TagKind::Item,
                paragraph(children),
            ),
        )
    };
    let task = |inner: &str| {
        format!(r#"Start(List {{ start: None, tight: true }})(item task(paragraph({inner})))"#)
    };
    let normal = |document: Editor<String>| {
        let document = normalize_and_commit(document);
        assert!(unchanged_by_normalize(&document));
        describe(&document, document.root())
    };
    // A hard break after text is trimmed, as after any paragraph's phrasing; one before a line
    // ending in text, which is content, stays.
    assert_eq!(
        build_blocks(item(vec![text("a"), hard()]), normalizes_to),
        task(r#""a""#)
    );
    assert!(build_blocks(
        item(vec![text("a"), hard(), text("\n")]),
        |editor| unchanged_by_normalize(&editor)
    ));
    // So is a hard break that moves out of attention at the end.
    assert_eq!(
        build_blocks(
            item(concat(
                [vec![text("a")], emphasis(vec![text("b"), hard()]),]
            )),
            normalizes_to
        ),
        task(r#""a" emphasis("b")"#)
    );
    // A marker followed by nothing is an empty task, which the parser reads where the marker
    // ends the paragraph (#199), so it stays, and the hard breaks after it are removed, as at the
    // end of any paragraph, which leaves an empty task.
    build_blocks(item(vec![]), |empty| {
        assert!(unchanged_by_normalize(&empty));
        assert_eq!(normal(empty), task(""));
    });
    assert_eq!(build_blocks(item(vec![hard()]), normalizes_to), task(""));
    // A line ending in text after it is content, which stays, with a hard break before it.
    for (after, expected) in [
        (vec![text("\n")], r#""\n""#),
        (vec![hard(), text("\n")], r#"break "\n""#),
    ] {
        build_blocks(item(after), |editor| {
            assert!(unchanged_by_normalize(&editor));
            assert_eq!(normal(editor), task(expected));
        });
    }
    assert_eq!(
        build_blocks(
            item(concat([vec![], emphasis(vec![hard()])])),
            normalizes_to
        ),
        task("")
    );
    // Anything else after the marker is content, which is written after it, so the marker stays,
    // whitespace too, which the serializer encodes; trailing hard breaks are still removed, and
    // whitespace moved out of attention counts as text.
    for (after, expected) in [
        (vec![text(" ")], r#"" ""#),
        (vec![text("\t")], r#""\t""#),
        (vec![text(" "), text("\n")], r#"" \n""#),
        (vec![text("\t"), hard()], r#""\t""#),
        (
            vec![text(" "), hard(), text("\n"), text("\n")],
            r#"" " break "\n\n""#,
        ),
        (vec![hard(), text(" ")], r#"break " ""#),
        (vec![text("  ")], r#""  ""#),
        (vec![text(" \t")], r#"" \t""#),
        (vec![text(" \u{a0}"), hard()], r#"" \u{a0}""#),
        (vec![text(" \u{3000}"), text("\n")], r#"" \u{3000}\n""#),
        (vec![text(" \n")], r#"" \n""#),
        (vec![text(" "), text("\n"), text(" ")], r#"" \n ""#),
        (vec![text(" "), text(" ")], r#""  ""#),
        (vec![text("\u{a0}"), hard()], r#""\u{a0}""#),
        (
            concat([vec![text(" ")], emphasis(vec![text("\n")])]),
            r#"" \n""#,
        ),
        (
            concat([vec![], emphasis(vec![text(" ")]), vec![text("\n")]]),
            r#"" \n""#,
        ),
        (
            concat([vec![text(" ")], emphasis(vec![text(" ")])]),
            r#""  ""#,
        ),
    ] {
        assert_eq!(build_blocks(item(after), normal), task(expected));
    }
    // A marker followed by anything else stays, such as code or a link.
    for after in [
        vec![text(" "), code("c", None)],
        concat([vec![text(" ")], link(vec![text(" ")])]),
    ] {
        let mut children = vec![];
        children.extend(after);
        assert!(build_blocks(item(children), |editor| {
            unchanged_by_normalize(&editor)
        }));
    }
    // Attention in it still moves its whitespace out.
    assert_eq!(
        build_blocks(
            item(concat([vec![text(" ")], emphasis(vec![text("a ")]),])),
            normalizes_to
        ),
        task(r#"" " emphasis("a") " ""#)
    );
}

/// Normalize the tree of `editor`'s session, serialize it, and check the output is `expected` and serializes the same once read back.
fn serializes_stably(editor: Editor<'_, String>, expected: &str) {
    let document = normalize_and_commit(editor);
    let output = to_markdown(&document).unwrap();
    assert_eq!(output, expected);
    let reparsed = edit(
        Document::parse(output.clone(), &ParseOptions::default()).unwrap(),
        normalize_and_commit,
    );
    let html = |document: &Document<String>| {
        let mut html = String::new();
        document
            .render_html(&CompileOptions::default(), &mut html)
            .unwrap();
        // A built paragraph in a tight list may not be tight, which renders it in `<p>`, and the
        // item's closing tag after it on a line of its own.
        html.trim_end()
            .replace("<li>\n<p>", "<li>")
            .replace("</p>\n</li>", "</li>")
            .replace("</p></li>", "</li>")
    };
    assert_eq!(html(&reparsed), html(&document));
    assert_eq!(to_markdown(&reparsed).unwrap(), output);
}

#[test]
fn trimmed_shapes_serialize_stably() {
    let item = |children| {
        attention(
            Tag::List {
                start: None,
                tight: true,
            },
            TagKind::List,
            attention(
                Tag::Item {
                    checked: Some(false),
                    spread: false,
                },
                TagKind::Item,
                paragraph(children),
            ),
        )
    };
    build_blocks(item(vec![text("a"), hard()]), |editor| {
        serializes_stably(editor, "- [ ] a\n")
    });
    build_blocks(
        item(concat([vec![text("a")], emphasis(vec![text("b"), hard()])])),
        |editor| serializes_stably(editor, "- [ ] a*b*\n"),
    );
    // A marker with nothing after it but hard breaks is an empty task, written as the marker alone
    // (#199). Whitespace text after it, a line ending too, is content, which is encoded, as the
    // whitespace that is the marker's syntax is not part of it.
    for (after, expected) in [
        (vec![], "- [ ]\n"),
        (vec![text("\n")], "- [ ] &#xA;\n"),
        (vec![text(" ")], "- [ ] &#x20;\n"),
        (vec![text(" "), text("\n")], "- [ ] &#x20;&#xA;\n"),
        (vec![text(" "), hard()], "- [ ] &#x20;\n"),
        (vec![text("\t"), hard()], "- [ ] &#x9;\n"),
    ] {
        build_blocks(item(after), |editor| serializes_stably(editor, expected));
    }
    // Anything else after the marker keeps it, and is written whole after the space that is the
    // marker's syntax, encoded where it would be trimmed or read as that space.
    for (after, expected) in [
        (vec![text("  ")], "- [ ] &#x20;&#x20;\n"),
        (vec![text(" \t")], "- [ ] &#x20;&#x9;\n"),
        (vec![text(" \u{a0}"), hard()], "- [ ] &#x20;\u{a0}\n"),
        (vec![text(" \u{3000}")], "- [ ] &#x20;\u{3000}\n"),
        (vec![text(" \n")], "- [ ] &#x20;&#xA;\n"),
        (
            vec![text(" "), text("\n"), text(" ")],
            "- [ ] &#x20;\n  &#x20;\n",
        ),
        (vec![text("\t ")], "- [ ] &#x9;&#x20;\n"),
        (vec![text("\ta")], "- [ ] &#x9;a\n"),
    ] {
        build_blocks(item(after), |editor| serializes_stably(editor, expected));
    }
    build(
        concat([
            vec![text("a"), text("\n")],
            emphasis(vec![text("\n"), text(" b")]),
        ]),
        |editor| serializes_stably(editor, "a\n&#xA; *b*\n"),
    );
}

#[test]
fn splitting_text_keeps_the_node_and_its_span() {
    // Source text, a literal, and borrowed and owned values each split.
    let source = " a ";
    let texts = [
        Text::Source(0..3),
        Text::Literal(" a "),
        Text::Value(Cow::Borrowed(" a ")),
        Text::Value(Cow::Owned(" a ".to_owned())),
    ];
    for value in texts {
        let document = build_in(
            source,
            concat([
                vec![text("x")],
                emphasis(vec![event(EventKind::Text(Text::Literal("b")), 0..3)]),
                vec![text("y")],
            ]),
            |mut editor| {
                let root = editor.root_id();
                let paragraph = editor.children(root).next().unwrap();
                let attention = editor.children(paragraph).nth(1).unwrap();
                let inner = editor.children(attention).next().unwrap();
                // Building copies borrowed values, so set the value in place, in a session, which
                // normalizing then meets as the edit left it, to keep it as it is.
                editor.set_kind(inner, EventKind::Text(value)).unwrap();
                editor.normalize();
                let view = editor.view();
                assert_eq!(
                    describe(&view, view.root()),
                    r#"paragraph("x " emphasis("a") " y")"#
                );
                // The text keeps its ID and span, and the whitespace split off joined the text beside it.
                assert_eq!(view.children(attention).next(), Some(inner));
                assert_eq!(view.node(inner).unwrap().span(), 0..3);
                commit_unchanged(editor)
            },
        );
        assert!(unchanged_by_normalize(&document));
    }
}

#[test]
fn moved_whole_nodes_keep_their_ids() {
    build(
        concat([
            vec![text("a")],
            emphasis(vec![text("b"), text("\n")]),
            vec![text("c")],
        ]),
        |mut editor| {
            let paragraph = editor.children(editor.root_id()).next().unwrap();
            let attention = editor.children(paragraph).nth(1).unwrap();
            let soft = editor.children(attention).nth(1).unwrap();
            // The IDs are a session's, so normalizing is read in the session, before its commit.
            editor.normalize();
            let view = editor.view();
            assert_eq!(
                describe(&view, view.node(paragraph).unwrap()),
                r#"paragraph("a" emphasis("b") "\nc")"#
            );
            // The line ending moved whole, and "c" joined it.
            assert_eq!(view.children(paragraph).nth(2), Some(soft));
            commit_unchanged(editor);
        },
    );
}

#[test]
fn normalize_changes_each_edge_shape() {
    let shapes = [
        paragraph(vec![code("a", None), code("b", None)]),
        paragraph(emphasis(vec![text(" a")])),
        paragraph(concat([vec![text("a")], emphasis(vec![text("b\u{a0}")])])),
        paragraph(concat([
            vec![text("a")],
            emphasis(vec![text("\n"), text("b")]),
        ])),
        paragraph(concat([
            vec![text("a")],
            strong(vec![text("b"), hard()]),
            vec![text("c")],
        ])),
        paragraph(vec![text("\n"), text("a")]),
        paragraph(vec![text("a"), text("\n")]),
        paragraph(vec![text("a"), hard()]),
        heading(vec![text("\n"), text("a")]),
        paragraph(vec![]),
    ];
    for blocks in shapes {
        build_blocks(blocks, |document| {
            assert!(
                !unchanged_by_normalize(&document),
                "{}",
                describe(&document, document.root_node())
            );
        });
    }
    let normal = [
        paragraph(vec![code("a", None), code("b", Some("rust"))]),
        paragraph(concat([
            vec![text("a ")],
            emphasis(vec![hard(), text("b")]),
            vec![text(" c")],
        ])),
        paragraph(vec![text("\u{a0}a\u{a0}")]),
        paragraph(vec![text(" a ")]),
        paragraph(vec![hard(), text("a")]),
        heading(vec![text("\ta")]),
        table(vec![text("a\n")]),
        paragraph(concat([
            vec![text("a")],
            link(vec![text(" b ")]),
            vec![text("c")],
        ])),
        heading(vec![]),
        table(vec![]),
    ];
    for blocks in normal {
        build_blocks(blocks, |document| {
            assert!(
                unchanged_by_normalize(&document),
                "{}",
                describe(&document, document.root_node())
            );
        });
    }
}

/// Attention nested `depth` deep, alternating emphasis and strong, each level holding `before`, the next level and `after`, around `inner`.
fn nested_edges(
    depth: usize,
    before: impl Fn() -> Vec<Result<Event<'static>, StreamError>>,
    inner: Vec<Result<Event<'static>, StreamError>>,
    after: impl Fn() -> Vec<Result<Event<'static>, StreamError>>,
) -> Vec<Result<Event<'static>, StreamError>> {
    let mut events = Vec::new();
    for level in 0..depth {
        events.push(start(if level % 2 == 0 {
            Tag::Emphasis
        } else {
            Tag::Strong
        }));
        events.extend(before());
    }
    events.extend(inner);
    for level in (0..depth).rev() {
        events.extend(after());
        events.push(end(if level % 2 == 0 {
            TagKind::Emphasis
        } else {
            TagKind::Strong
        }));
    }
    events
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn moving_whitespace_out_of_deep_attention_is_linear() {
    // Each level starts and ends with whitespace, which moves out through every level outside it. Attention already holds no whitespace at its edges once its parent has moved it out, so it is not searched again. Hard breaks at the end of each level take the same path.
    assert_normalize_only_linear(
        "whitespace at the edges of each level",
        1 << 9,
        |size, session| {
            let events = concat([
                vec![text("x")],
                nested_edges(
                    size / 4,
                    || vec![text(" "), text("\n")],
                    vec![text("a")],
                    || vec![text(" ")],
                ),
                vec![text("y")],
            ]);
            build(events, session)
        },
        |document, size| {
            // Before the levels, the text that moved out, line endings too, all joins "x"; after them, it all joins "y". The levels are unwrapped to one emphasis and one strong: the root, the paragraph, the two texts, the two levels and "a".
            assert_eq!(document.root().descendants().count(), 7, "{size}");
        },
    );
    // Whitespace alone inside: every level is emptied and removed, and moving out continues from the level above, not from the outermost.
    assert_normalize_only_linear(
        "whitespace alone inside",
        1 << 9,
        |size, session| {
            let events = concat([
                vec![text("x")],
                nested_edges(
                    size / 4,
                    || vec![text(" ")],
                    vec![text("\n")],
                    || vec![text("\t")],
                ),
                vec![text("y")],
            ]);
            build(events, session)
        },
        |document, _| {
            let paragraph = document.root().first_child().unwrap();
            // The spaces, the line ending and the tabs all join "x" and "y" into one text.
            assert_eq!(paragraph.children().count(), 1);
        },
    );
    // Whitespace at an edge of each of many sibling attention children: normalizing continues from what moved, not from the first child.
    let siblings = |label: &str, unit: &dyn Fn() -> Vec<Result<Event<'static>, StreamError>>| {
        assert_normalize_only_linear(
            label,
            1 << 9,
            |size, session| build(concat((0..size).map(|_| unit())), session),
            |document, size| {
                let paragraph = document.root().first_child().unwrap();
                assert_eq!(paragraph.children().count(), 2 * size);
            },
        );
    };
    siblings("whitespace leading each sibling", &|| {
        concat([vec![text("b")], emphasis(vec![text(" a")])])
    });
    siblings("whitespace trailing each sibling", &|| {
        concat([emphasis(vec![text("a ")]), vec![text("b")]])
    });
}

#[test]
fn line_endings_in_code_are_rejected() {
    // The parser reads each line ending in inline code as one space, so a value with one is not one the parser stores, and normalizing rewrites no characters, so it is rejected where it is given (#257).
    for value in ["a\nb", "a\r\nb", "a\rb", "\n", "a\0b"] {
        let mut builder = DocumentBuilder::new();
        let events = vec![
            start(Tag::Document {
                line_ending: None,
                frontmatter: None,
            }),
            start(Tag::Paragraph),
            code(value, None),
            end(TagKind::Paragraph),
            end(TagKind::Document),
        ];
        assert!(
            matches!(
                builder.consume(&mut events.into_iter(), usize::MAX),
                Err(StreamError::InvalidValue)
            ),
            "{:?}",
            value
        );
    }
    // Flow code keeps its line endings.
    let document = build_blocks(
        vec![event(
            EventKind::CodeBlock {
                value: Text::Literal("a\nb\n"),
                info: None,
                fence: None,
                unclosed: false,
            },
            0..0,
        )],
        |document| {
            assert!(unchanged_by_normalize(&document));
            normalize_and_commit(document)
        },
    );
    assert_eq!(to_markdown(&document).unwrap(), "```\na\nb\n```\n");
}

#[test]
fn empty_code_is_removed() {
    // A run of backticks with nothing between them is not code, so empty code cannot be written: it is valid, not normalized, and normalizing removes it, as it does inline HTML without a value, and what was on either side meets.
    assert_eq!(
        build(
            vec![text("a"), code("", Some("rust")), text("b")],
            normalizes_to
        ),
        r#"paragraph("ab")"#
    );
    assert_eq!(build(vec![code("", None)], normalizes_to), "");
}

#[test]
fn code_reads_back_and_is_stable() {
    let values = [
        // Spaces at the edges, which the parser strips one of when the value is not only spaces.
        " a ", "  ", " ", " `", "`", "$",
        // A tab is not a space, so the parser strips the spaces around it.
        " \t ", "\t", " \u{a0} ",
    ];
    let mut trees = Vec::new();
    for value in values {
        for (prefix, literal) in [("x ", code(value, None)), ("x | y ", code(value, None))] {
            trees.push(paragraph(vec![text(prefix), literal]));
        }
        trees.push(heading(vec![code(value, None)]));
        trees.push(heading(vec![text("x "), code(value, None)]));
        trees.push(table(vec![text("x "), code(value, None)]));
    }
    for events in trees {
        build_blocks(events, |tree| {
            // The tree as built, which normalizing leaves as it is, written before it is normalized.
            let unnormalized = to_markdown(&rebuilt(tree.view())).unwrap();
            let normal = normalize_and_commit(tree);
            assert!(unchanged_by_normalize(&normal));
            let markdown = to_markdown(&normal).unwrap();
            assert_eq!(unnormalized, markdown);
            let reparsed = Document::parse(markdown.as_str(), &ParseOptions::default()).unwrap();
            assert_eq!(to_markdown(&reparsed).unwrap(), markdown);
            let reparsed = edit(reparsed, normalize_and_commit);
            let reparsed_block = reparsed.root().first_child().unwrap();
            let normal_block = normal.root().first_child().unwrap();
            assert_eq!(
                describe(&reparsed, reparsed_block),
                describe(&normal, normal_block),
                "{markdown:?}"
            );
            assert_eq!(to_markdown(&reparsed).unwrap(), markdown);
        });
    }
}

#[test]
fn code_of_spaces_around_a_tab_is_stable() {
    // The parser strips one space from each side of `  \t  `, as it is not only spaces, so the serializer pads it. Whitespace with a tab at an edge is not stripped, so it is written as it is.
    for source in ["x `  \t  `\n", "x ` \t`\n", "x `\t`\n", "x ` \ta\t `\n"] {
        let document = Document::parse(source, &ParseOptions::default()).unwrap();
        assert_eq!(to_markdown(&document).unwrap(), source);
    }
}

/// A tree that a check normalizes a copy of: a document, or a session's tree, which is copied
/// into a session of its own (`as_built`), so that normalizing meets it as the edits left it.
trait Normalizes {
    /// The text of the copy's source.
    type Text: AsRef<str>;
    /// The tree, normalized in a session over a copy of it.
    fn normalized_copy(&self) -> Document<Self::Text>;
    /// The tree, as [`canonical`] describes it.
    fn canonical(&self) -> Vec<String>;
    /// Whether normalizing the tree changes nothing (`support::unchanged_by_normalize`).
    fn unchanged(&self) -> bool;
}

/// Whether normalizing `tree`, a document or a session's tree, changes nothing.
fn unchanged_by_normalize(tree: &impl Normalizes) -> bool {
    tree.unchanged()
}

impl<S: AsRef<str> + Clone> Normalizes for Document<S> {
    type Text = S;
    fn normalized_copy(&self) -> Document<S> {
        edit(self.clone(), normalize_and_commit)
    }
    fn canonical(&self) -> Vec<String> {
        canonical(self)
    }
    fn unchanged(&self) -> bool {
        support::unchanged_by_normalize(self)
    }
}

impl<'id, S: AsRef<str>> Normalizes for Editor<'id, S> {
    type Text = String;
    fn normalized_copy(&self) -> Document<String> {
        as_built(self.view(), normalize_and_commit)
    }
    fn canonical(&self) -> Vec<String> {
        support::fixture::canonical_of_view(self.view())
    }
    fn unchanged(&self) -> bool {
        support::view_unchanged_by_normalize(self.view())
    }
}

/// Whether normalizing `document` changes nothing but its separators, which a tree built by
/// appending blocks lacks between them where the parser puts them.
fn normalized_but_separators(document: &impl Normalizes) -> bool {
    canonical(&document.normalized_copy()) == document.canonical()
}

/// Whether normalizing `document` changes nothing but its separators and the spread its items
/// record, which `normalize` settles to what each is written with, and whether the first item
/// records spread once it has.
fn normalized_but_separators_and_spread(document: &impl Normalizes) -> (bool, bool) {
    let normalized = document.normalized_copy();
    let but_spread = |lines: Vec<String>| {
        lines
            .into_iter()
            .map(|line| line.replace(":spread", ""))
            .collect::<Vec<_>>()
    };
    let first = normalized
        .root()
        .descendants()
        .find_map(|node| match *node.kind() {
            EventKind::Start(Tag::Item { spread, .. }) => Some(spread),
            _ => None,
        });
    (
        but_spread(canonical(&normalized)) == but_spread(document.canonical()),
        first == Some(true),
    )
}

/// Normalize the tree of `editor`'s session, serialize it, and assert that it reads back as the same tree and HTML and is written the same again. Returns the Markdown. The session is normalized in, so that normalizing meets its tree as its edits left it.
fn reads_back<S: AsRef<str> + Clone>(editor: Editor<'_, S>) -> String {
    let document = normalize_and_commit(editor);
    assert!(unchanged_by_normalize(&document));
    let markdown = support::fixture::to_markdown(&document).unwrap();
    let reparsed = edit(
        Document::parse(markdown.as_str(), &ParseOptions::default()).unwrap(),
        normalize_and_commit,
    );
    assert!(unchanged_by_normalize(&reparsed));
    assert_eq!(rendered(&reparsed), rendered(&document), "{markdown:?}");
    assert_eq!(canonical(&reparsed), canonical(&document), "{markdown:?}");
    assert_eq!(support::fixture::to_markdown(&reparsed).unwrap(), markdown);
    markdown
}

fn tight_of_first_list<T: Tree + ?Sized>(document: &T) -> bool {
    let list = document.root_node().first_child().unwrap();
    match *list.kind() {
        EventKind::Start(Tag::List { tight, .. }) => tight,
        _ => unreachable!("the first block is a list"),
    }
}

#[test]
fn a_loose_list_records_how_it_reads_back_after_empty_paragraphs_are_removed() {
    use Block::{Code, List, Paragraph, Task};
    let text = |value: &str| EventKind::Text(Text::from(value.to_owned()));
    let p = |value: &str| Paragraph(vec![text(value)]);
    let empties = || {
        [
            Paragraph(vec![]),
            Paragraph(vec![EventKind::Text(Text::Literal(""))]),
            Paragraph(vec![EventKind::HardBreak]),
        ]
    };
    let nested = || List(None, true, vec![(false, vec![p("c")])]);
    // Each item records its spread both ways: as the parser infers it, from a blank line between its blocks, and as a hand-built tree may leave it, unset.
    for spread in [false, true] {
        let lone = |blocks: Vec<Block>| List(None, false, vec![(spread, blocks)]);
        for empty in empties() {
            let expected = "- b\n";
            // The only item of a loose list, left with one paragraph, cannot be written loose: no blank line can separate items or blocks, so normalizing makes the list tight (#128).
            let document = build_list(&lone(vec![empty, p("b")]), |document| {
                assert!(!unchanged_by_normalize(&document));
                assert_eq!(as_built(document.view(), reads_back), expected);
                normalize_and_commit(document)
            });
            assert!(tight_of_first_list(&document));
        }
        for (blocks, expected) in [
            (vec![p("b"), Paragraph(vec![])], "- b\n"),
            (vec![Paragraph(vec![])], "-\n"),
            (vec![Paragraph(vec![]), Code], "- ```\n  x\n  ```\n"),
            (vec![Paragraph(vec![]), nested()], "- - c\n"),
            // A task marker with text after it stays.
            (vec![Task(vec![text("x")]), Paragraph(vec![])], "- [ ] x\n"),
            // An empty task is its item's first block, written as its checkbox alone, so the
            // item holds two blocks and the list stays loose (#199).
            (vec![Task(vec![]), p("x")], "- [ ]\n\n  x\n"),
            // So is a lone item that was never emptied.
            (vec![p("b")], "- b\n"),
            (vec![], "-\n"),
            (vec![Code], "- ```\n  x\n  ```\n"),
        ] {
            assert_eq!(build_list(&lone(blocks), reads_back), expected);
        }
        assert_eq!(
            build_list(
                &List(
                    Some(3),
                    false,
                    vec![(spread, vec![Paragraph(vec![]), p("b")])]
                ),
                reads_back
            ),
            "3. b\n"
        );
        // An item left with two blocks or more is written with a blank line between them where it records spread or they need one, as two paragraphs do, and the list stays loose; otherwise it reads back tight.
        for (blocks, needed, expected) in [
            (
                vec![Paragraph(vec![]), p("b"), p("c")],
                true,
                "- b\n\n  c\n",
            ),
            (
                vec![p("b"), Paragraph(vec![]), nested()],
                false,
                "- b\n\n  - c\n",
            ),
            (
                vec![Paragraph(vec![]), p("b"), Code],
                false,
                "- b\n\n  ```\n  x\n  ```\n",
            ),
            (
                vec![Paragraph(vec![]), Code, Code],
                false,
                "- ```\n  x\n  ```\n\n  ```\n  x\n  ```\n",
            ),
            (
                vec![Paragraph(vec![]), nested(), p("b")],
                true,
                "- - c\n\n  b\n",
            ),
            (
                vec![Task(vec![text("x")]), Paragraph(vec![]), p("b")],
                true,
                "- [ ] x\n\n  b\n",
            ),
            (vec![p("a"), nested()], false, "- a\n\n  - c\n"),
        ] {
            let (document, loose) = build_list(&lone(blocks), |document| {
                let loose = spread || needed;
                let expected = match loose {
                    true => expected.to_owned(),
                    false => expected.replace("\n\n", "\n"),
                };
                assert_eq!(as_built(document.view(), reads_back), expected);
                (normalize_and_commit(document), loose)
            });
            assert_eq!(tight_of_first_list(&document), !loose);
        }
        // With other items, the blank lines between items keep the list loose, wherever the emptied item is.
        for (items, expected) in [
            (
                vec![
                    (spread, vec![Paragraph(vec![]), p("b")]),
                    (false, vec![p("a")]),
                ],
                "- b\n\n- a\n",
            ),
            (
                vec![
                    (false, vec![p("a")]),
                    (spread, vec![Paragraph(vec![]), p("b")]),
                ],
                "- a\n\n- b\n",
            ),
            (
                vec![
                    (false, vec![p("a")]),
                    (spread, vec![Paragraph(vec![]), p("b")]),
                    (false, vec![p("c")]),
                ],
                "- a\n\n- b\n\n- c\n",
            ),
            (
                vec![(spread, vec![Paragraph(vec![])]), (false, vec![p("a")])],
                "-\n\n- a\n",
            ),
            (
                vec![
                    (spread, vec![Paragraph(vec![])]),
                    (spread, vec![Paragraph(vec![])]),
                ],
                "-\n\n-\n",
            ),
        ] {
            let document = build_list(&List(None, false, items), |document| {
                assert_eq!(as_built(document.view(), reads_back), expected);
                normalize_and_commit(document)
            });
            assert!(!tight_of_first_list(&document));
        }
        let ordered = List(
            Some(1),
            false,
            vec![
                (false, vec![p("a")]),
                (spread, vec![Paragraph(vec![]), p("b")]),
                (false, vec![p("c")]),
            ],
        );
        assert_eq!(build_list(&ordered, reads_back), "1. a\n\n2. b\n\n3. c\n");
        // A nested list is made tight on its own, and a loose list around it stays loose while it has other items.
        let inner = || List(None, false, vec![(spread, vec![Paragraph(vec![]), p("b")])]);
        for (list, expected) in [
            (
                List(None, true, vec![(false, vec![p("a"), inner()])]),
                "- a\n  - b\n",
            ),
            (
                List(
                    None,
                    false,
                    vec![(false, vec![p("a")]), (false, vec![p("a"), inner()])],
                ),
                "- a\n\n- a\n  - b\n",
            ),
            (lone(vec![Paragraph(vec![]), inner()]), "- - b\n"),
        ] {
            assert_eq!(build_list(&list, reads_back), expected);
        }
        // A tight list is left as it is.
        assert_eq!(
            build_list(
                &List(None, true, vec![(spread, vec![Paragraph(vec![]), p("b")])]),
                reads_back
            ),
            "- b\n"
        );
    }
}

#[test]
fn normalize_changes_a_loose_list_that_reads_back_tight() {
    use Block::{Code, List, Paragraph};
    let p = || Paragraph(vec![EventKind::Text(Text::from("a".to_owned()))]);
    let lone = |blocks: Vec<Block>| List(None, false, vec![(true, blocks)]);
    assert!(!build_list(&lone(vec![p()]), |editor| {
        unchanged_by_normalize(&editor)
    }));
    assert!(!build_list(&lone(vec![]), |editor| unchanged_by_normalize(
        &editor
    )));
    assert!(!build_list(&lone(vec![Code]), |editor| {
        unchanged_by_normalize(&editor)
    }));
    assert!(build_list(&lone(vec![p(), Code]), |editor| {
        normalized_but_separators(&editor)
    }));
    assert!(build_list(
        &List(None, false, vec![(false, vec![p()]), (false, vec![p()])]),
        |editor| unchanged_by_normalize(&editor)
    ));
    assert!(build_list(
        &List(None, true, vec![(false, vec![p()])]),
        |editor| unchanged_by_normalize(&editor)
    ));
    // A list holds only items, and separators sit between blocks, never between items.
    build_list(&List(None, false, vec![]), |mut editor| {
        let list = editor.children(editor.root_id()).next().unwrap();
        for kind in [
            EventKind::Start(Tag::Paragraph),
            EventKind::Separator {
                value: Text::Literal("\n"),
                conditional: false,
            },
        ] {
            assert!(matches!(
                editor.append_child(list, kind),
                Err(StreamError::InvalidNesting)
            ));
        }
    });
    // Separators between the blocks of an item are not counted. The separator is appended in a
    // session, in which normalizing meets it.
    let document = build_list(&lone(vec![p()]), |mut editor| {
        let list = editor.children(editor.root_id()).next().unwrap();
        let item = editor.children(list).next().unwrap();
        editor
            .append_child(
                item,
                EventKind::Separator {
                    value: Text::Literal("\n"),
                    conditional: false,
                },
            )
            .unwrap();
        assert!(!normalize_unchanged(&mut editor));
        commit_unchanged(editor)
    });
    assert!(unchanged_by_normalize(&document));
    assert!(tight_of_first_list(&document));
}

#[test]
fn parsed_lone_loose_items_keep_their_output() {
    // The parser infers an item's spread from a blank line between its blocks in the source, including one that a nested list or footnote definition takes in at its end, as CommonMark does. So an item with a blank line after a nested list records spread, as its loose list does, and is written with a blank line between each of its blocks (#157). One with no other joins is written unchanged.
    for (source, expected) in [
        ("- a\n  - b\n\n  c\n", "- a\n\n  - b\n\n  c\n"),
        ("- [^1]: x\n\n  y\n", "- [^1]: x\n\n  y\n"),
        ("- a\n\n  [x]: /u\n", "- a\n\n  [x]: /u\n"),
        ("- a\n\n  b\n", "- a\n\n  b\n"),
    ] {
        let document = Document::parse(source, &ParseOptions::default()).unwrap();
        assert!(unchanged_by_normalize(&document));
        assert!(!tight_of_first_list(&document));
        assert_eq!(edit(document, reads_back), expected);
    }
}

#[test]
fn an_empty_item_after_a_paragraph_in_a_tight_list_is_removed() {
    use Block::{List, Paragraph, Quote, Separator, Task};
    let text = |value: &str| EventKind::Text(Text::from(value.to_owned()));
    let p = |value: &str| Paragraph(vec![text(value)]);
    let tight = |items: Vec<Vec<Block>>| {
        List(
            None,
            true,
            items.into_iter().map(|blocks| (false, blocks)).collect(),
        )
    };
    let ordered = |start: u32, items: Vec<Vec<Block>>| {
        List(
            Some(start),
            true,
            items.into_iter().map(|blocks| (false, blocks)).collect(),
        )
    };
    let after_p = |list: Block| tight(vec![vec![p("p"), list]]);
    // An empty item cannot interrupt a paragraph, and `-` alone under one is a setext underline, so in a tight list, where no blank line can come between them, a list after a paragraph cannot start with an empty item: `- p\n  -` reads back as a heading, and `- p\n  1.` and `- p\n  *` as text (#129). Normalizing removes the leading empty items of such a list, and the list itself when none is left.
    for (block, expected) in [
        (after_p(tight(vec![vec![]])), "- p\n"),
        (
            tight(vec![vec![p("p"), tight(vec![vec![]])], vec![p("q")]]),
            "- p\n- q\n",
        ),
        (after_p(ordered(1, vec![vec![]])), "- p\n"),
        (
            after_p(ordered(1, vec![vec![], vec![p("a")]])),
            "- p\n  1. a\n",
        ),
        (after_p(tight(vec![vec![], vec![p("a")]])), "- p\n  - a\n"),
        (after_p(tight(vec![vec![], vec![]])), "- p\n"),
        (
            after_p(tight(vec![vec![], vec![], vec![p("a")], vec![]])),
            "- p\n  - a\n  -\n",
        ),
        // An empty paragraph between them is removed first.
        (
            tight(vec![vec![p("p"), Paragraph(vec![]), tight(vec![vec![]])]]),
            "- p\n",
        ),
        // Separators are not counted, and one goes with the list.
        (
            tight(vec![vec![p("p"), Separator, tight(vec![vec![Separator]])]]),
            "- p\n",
        ),
        (
            tight(vec![vec![
                p("p"),
                Separator,
                tight(vec![vec![]]),
                Separator,
                Block::Code,
            ]]),
            "- p\n  ```\n  x\n  ```\n",
        ),
        // A list that then follows the paragraph is handled in turn.
        (
            tight(vec![vec![
                p("p"),
                tight(vec![vec![]]),
                ordered(1, vec![vec![]]),
            ]]),
            "- p\n",
        ),
        (
            tight(vec![vec![
                p("p"),
                tight(vec![vec![]]),
                ordered(1, vec![vec![p("a")]]),
            ]]),
            "- p\n  1. a\n",
        ),
        // A loose nested list left with one item of one block reads back tight, so it is made tight.
        (
            after_p(List(
                None,
                false,
                vec![(true, vec![]), (true, vec![p("a")])],
            )),
            "- p\n  - a\n",
        ),
        // In a block quote, and at any depth.
        (Quote(vec![after_p(tight(vec![vec![]]))]), "> - p\n"),
        (
            after_p(tight(vec![vec![p("q"), tight(vec![vec![]])]])),
            "- p\n  - q\n",
        ),
        (
            tight(vec![vec![Quote(vec![after_p(tight(vec![
                vec![],
                vec![p("a")],
            ]))])]]),
            "- > - p\n  >   - a\n",
        ),
    ] {
        build_list(&block, |document| {
            assert!(!unchanged_by_normalize(&document), "{:?}", expected);
            assert_eq!(reads_back(document), expected);
        });
    }
    // Shapes that can be written are left as they are: an empty item after another item, an item whose only block is a list, an item of a task marker and its separator, which keeps the separator as text, a loose list, where a blank line comes before the nested list, and an empty item after a paragraph outside an item.
    for (block, expected) in [
        (
            after_p(tight(vec![vec![p("a")], vec![]])),
            "- p\n  - a\n  -\n",
        ),
        (
            after_p(tight(vec![vec![p("a")], vec![], vec![]])),
            "- p\n  - a\n  -\n  -\n",
        ),
        (
            after_p(tight(vec![vec![tight(vec![vec![]])]])),
            "- p\n  - -\n",
        ),
        (tight(vec![vec![p("p")], vec![]]), "- p\n-\n"),
        (
            List(None, false, vec![(true, vec![p("p"), tight(vec![vec![]])])]),
            "- p\n\n  -\n",
        ),
        (
            List(
                None,
                false,
                vec![
                    (true, vec![p("p"), tight(vec![vec![]])]),
                    (false, vec![p("q")]),
                ],
            ),
            "- p\n\n  -\n\n- q\n",
        ),
        (Quote(vec![p("p"), tight(vec![vec![]])]), "> p\n>\n> -\n"),
    ] {
        build_list(&block, |document| {
            assert!(normalized_but_separators(&document), "{:?}", expected);
            assert_eq!(reads_back(document), expected);
        });
    }
    // An empty task, its paragraph left empty once its hard breaks are removed, is written as its
    // checkbox alone, which reads as a task, so its item is not empty (#126, #199). A line ending in
    // text is content, written `&#xA;` after the checkbox.
    for (block, expected) in [
        (after_p(tight(vec![vec![Task(vec![])]])), "- p\n  - [ ]\n"),
        (
            after_p(tight(vec![vec![Task(vec![EventKind::HardBreak])]])),
            "- p\n  - [ ]\n",
        ),
        (
            after_p(tight(vec![vec![Task(vec![EventKind::Text(
                Text::Literal("\n"),
            )])]])),
            "- p\n  - [ ] &#xA;\n",
        ),
        (
            after_p(tight(vec![vec![Task(vec![])], vec![p("a")]])),
            "- p\n  - [ ]\n  - a\n",
        ),
    ] {
        assert_eq!(build_list(&block, reads_back), expected);
    }
    // Whitespace after the marker is text, which a task writes, as the whitespace that is the
    // marker's syntax is not part of it.
    for (phrasing, expected) in [
        (" ", "- p\n  - [ ] &#x20;\n"),
        ("\t", "- p\n  - [ ] &#x9;\n"),
    ] {
        let block = after_p(tight(vec![vec![Task(vec![text(phrasing)])]]));
        assert_eq!(build_list(&block, reads_back), expected);
    }
    new_session(|mut editor| {
        let root = editor.view().root().id();
        append_block(&mut editor, root, &p("p"));
        append_block(&mut editor, root, &tight(vec![vec![]]));
        as_built(editor.view(), |document| {
            assert!(normalized_but_separators(&document));
            assert_eq!(reads_back(document), "p\n\n-\n");
        })
    });
    // An ordered list after a paragraph in a tight list cannot start at any number but 1 either, so once its leading empty items are removed, it starts at 1 (#152).
    let document = build_list(&after_p(ordered(3, vec![vec![], vec![p("a")]])), |editor| {
        normalize_and_commit(editor)
    });
    assert!(unchanged_by_normalize(&document));
    let outer = document.root().first_child().unwrap();
    let item = outer.first_child().unwrap();
    let list = item.children().nth(1).unwrap();
    assert!(matches!(
        list.kind(),
        EventKind::Start(Tag::List {
            start: Some(1),
            tight: true
        })
    ));
    assert_eq!(list.children().count(), 1);
}

#[test]
fn an_ordered_list_after_a_paragraph_in_a_tight_list_starts_at_1() {
    use Block::{List, Paragraph, Quote, Separator};
    let text = |value: &str| EventKind::Text(Text::from(value.to_owned()));
    let p = |value: &str| Paragraph(vec![text(value)]);
    let tight = |items: Vec<Vec<Block>>| {
        List(
            None,
            true,
            items.into_iter().map(|blocks| (false, blocks)).collect(),
        )
    };
    let ordered = |start: u32, items: Vec<Vec<Block>>| {
        List(
            Some(start),
            true,
            items.into_iter().map(|blocks| (false, blocks)).collect(),
        )
    };
    let after_p = |list: Block| tight(vec![vec![p("p"), list]]);
    // Only an ordered list that starts at 1 can interrupt a paragraph, so in a tight list, where no blank line can come between them, `- p\n  3. a` reads back as text `p 3. a` (#152). Normalizing makes such a list start at 1, and keeps its items, and their numbers.
    for (block, expected) in [
        (after_p(ordered(3, vec![vec![p("a")]])), "- p\n  1. a\n"),
        (after_p(ordered(0, vec![vec![p("a")]])), "- p\n  1. a\n"),
        (after_p(ordered(2, vec![vec![p("a")]])), "- p\n  1. a\n"),
        (
            after_p(ordered(999_999_999, vec![vec![p("a")]])),
            "- p\n  1. a\n",
        ),
        // Its later items keep the numbers they were given, as renumbering is formatting (#634).
        (
            after_p(ordered(3, vec![vec![p("a")], vec![p("b")], vec![]])),
            "- p\n  1. a\n  4. b\n  5.\n",
        ),
        (
            tight(vec![
                vec![p("p"), ordered(3, vec![vec![p("a")]])],
                vec![p("q")],
            ]),
            "- p\n  1. a\n- q\n",
        ),
        (
            ordered(5, vec![vec![p("p"), ordered(5, vec![vec![p("a")]])]]),
            "5. p\n   1. a\n",
        ),
        // Removing the leading empty items of a list after a paragraph can leave it starting at another number, so this runs after that (#150).
        (
            after_p(ordered(2, vec![vec![], vec![p("a")]])),
            "- p\n  1. a\n",
        ),
        (
            after_p(ordered(5, vec![vec![Paragraph(vec![])], vec![p("a")]])),
            "- p\n  1. a\n",
        ),
        (
            tight(vec![vec![
                p("p"),
                tight(vec![vec![]]),
                Separator,
                ordered(4, vec![vec![p("a")]]),
            ]]),
            "- p\n  1. a\n",
        ),
        // Separators and empty paragraphs are not counted, and a list after another block keeps its start.
        (
            tight(vec![vec![
                p("p"),
                Separator,
                Paragraph(vec![]),
                ordered(3, vec![vec![p("a")]]),
                Separator,
                Block::Code,
                ordered(7, vec![vec![p("b")]]),
            ]]),
            "- p\n  1. a\n  ```\n  x\n  ```\n  7. b\n",
        ),
        // In a block quote, and at any depth.
        (
            Quote(vec![after_p(ordered(3, vec![vec![p("a")]]))]),
            "> - p\n>   1. a\n",
        ),
        (
            after_p(tight(vec![vec![p("q"), ordered(3, vec![vec![p("a")]])]])),
            "- p\n  - q\n    1. a\n",
        ),
        (
            tight(vec![vec![Quote(vec![after_p(ordered(
                3,
                vec![vec![p("a")]],
            ))])]]),
            "- > - p\n  >   1. a\n",
        ),
    ] {
        build_list(&block, |document| {
            assert!(!unchanged_by_normalize(&document), "{:?}", expected);
            let once = as_built(document.view(), normalize_and_commit);
            let twice = edit(once.clone(), normalize_and_commit);
            assert_eq!(canonical(&twice), canonical(&once), "{:?}", expected);
            assert_eq!(reads_back(document), expected);
        });
    }
    // Shapes that can be written are left as they are: an ordered list that starts at 1, a bullet list, an ordered list after a block other than a paragraph or as an item's first block, and an ordered list after a paragraph in a loose list or outside an item, where a blank line comes between them.
    for (block, expected) in [
        (after_p(ordered(1, vec![vec![p("a")]])), "- p\n  1. a\n"),
        (after_p(tight(vec![vec![p("a")]])), "- p\n  - a\n"),
        (
            tight(vec![vec![ordered(3, vec![vec![p("a")]])]]),
            "- 3. a\n",
        ),
        (
            tight(vec![vec![
                p("p"),
                Block::Code,
                ordered(3, vec![vec![p("a")]]),
            ]]),
            "- p\n  ```\n  x\n  ```\n  3. a\n",
        ),
        (
            tight(vec![vec![
                p("p"),
                Quote(vec![p("q")]),
                ordered(3, vec![vec![p("a")]]),
            ]]),
            "- p\n  > q\n  3. a\n",
        ),
        (
            List(
                None,
                false,
                vec![(true, vec![p("p"), ordered(3, vec![vec![p("a")]])])],
            ),
            "- p\n\n  3. a\n",
        ),
        (
            List(
                None,
                false,
                vec![
                    (true, vec![p("p"), ordered(3, vec![vec![p("a")]])]),
                    (false, vec![p("q")]),
                ],
            ),
            "- p\n\n  3. a\n\n- q\n",
        ),
        (
            Quote(vec![p("p"), ordered(3, vec![vec![p("a")]])]),
            "> p\n>\n> 3. a\n",
        ),
    ] {
        build_list(&block, |document| {
            assert!(normalized_but_separators(&document), "{:?}", expected);
            assert_eq!(reads_back(document), expected);
        });
    }
    // Outside a list, a blank line is written between a paragraph and an ordered list.
    new_session(|mut editor| {
        let root = editor.view().root().id();
        append_block(&mut editor, root, &p("p"));
        append_block(&mut editor, root, &ordered(3, vec![vec![p("a")]]));
        as_built(editor.view(), |document| {
            assert!(normalized_but_separators(&document));
            assert_eq!(reads_back(document), "p\n\n3. a\n");
        })
    });
    // Parsed ordered lists after a paragraph in a tight item start at 1, also when written `01.` or `1)`, and are left as they are; other numbers are read as text, which normalizing only joins, as the item's paragraph holds it split at its line ending.
    for source in [
        "- p\n  1. a\n",
        "- p\n  01. a\n",
        "- p\n  1) a\n",
        "- p\n  3. a\n",
    ] {
        let document = Document::parse(source, &ParseOptions::default()).unwrap();
        assert!(support::joined_by_normalize(&document), "{:?}", source);
    }
    // In a footnote definition, as in a block quote, a blank line is written between them.
    let source = "[^1]: p\n\n    3. a\n";
    let document = Document::parse(source, &ParseOptions::gfm()).unwrap();
    assert!(unchanged_by_normalize(&document));
    let before = canonical(&document);
    let document = edit(document, normalize_and_commit);
    assert_eq!(canonical(&document), before);
    assert_eq!(to_markdown(&document).unwrap(), source);
}

#[test]
fn a_footnote_definition_in_a_list_item_keeps_the_blank_line_before_a_paragraph() {
    // A footnote definition takes in the blank line after it. A parsed item of a definition and a paragraph records spread for that blank line, as its loose list does (#157), but the paragraph needs it whatever spread the item records, or it would read back as part of the definition (#148). An item with other blocks is then written with a blank line between each of them. The same holds when the definition ends in a block quote or list, or has several paragraphs, and before a definition or table, which cannot interrupt a paragraph either.
    for (source, expected) in [
        ("- [^1]: a\n\n  b\n- c", "- [^1]: a\n\n  b\n\n- c\n"),
        ("- c\n- [^1]: a\n\n  b", "- c\n\n- [^1]: a\n\n  b\n"),
        ("1. [^1]: a\n\n   b\n2. c", "1. [^1]: a\n\n   b\n\n2. c\n"),
        (
            "- x\n  [^1]: a\n\n  b\n- c",
            "- x\n\n  [^1]: a\n\n  b\n\n- c\n",
        ),
        (
            "- [^1]: a\n\n      b\n\n  c\n- d",
            "- [^1]: a\n\n      b\n\n  c\n\n- d\n",
        ),
        ("- [^1]: > q\n\n  b\n- c", "- [^1]: > q\n\n  b\n\n- c\n"),
        (
            "- [^1]: a\n\n      > q\n\n  b\n- c",
            "- [^1]: a\n\n      > q\n\n  b\n\n- c\n",
        ),
        ("- [^1]: - a\n\n  c\n- d", "- [^1]: - a\n\n  c\n\n- d\n"),
        (
            "- [^1]: a\n\n  [r]: /u\n- c",
            "- [^1]: a\n\n  [r]: /u\n\n- c\n",
        ),
        (
            "- [^1]: a\n\n  | x |\n  | - |\n- c",
            "- [^1]: a\n\n  | x |\n  | --- |\n\n- c\n",
        ),
        (
            "- a\n\n  - [^1]: x\n\n    y\n  - z",
            "- a\n\n  - [^1]: x\n\n    y\n\n  - z\n",
        ),
    ] {
        for source in [source, expected] {
            let document = Document::parse(source, &ParseOptions::default()).unwrap();
            assert!(!tight_of_first_list(&document), "{:?}", source);
            assert_eq!(edit(document, reads_back), expected, "{:?}", source);
        }
    }
}

#[test]
fn a_footnote_definition_in_a_list_item_is_written_unchanged_otherwise() {
    // A line after a definition that does not end in a paragraph, or before a block that can interrupt a paragraph, ends the definition, so no blank line is added and a tight list stays tight. Outside a list, a blank line is always written between blocks.
    for (source, tight) in [
        ("- [^1]: # h\n  b\n- c\n", true),
        ("- [^1]:\n  b\n- c\n", true),
        ("- [^1]: | x |\n      | --- |\n  b\n- c\n", true),
        ("- [^1]: a\n  # h\n- c\n", true),
        ("- [^1]: a\n  [^2]: b\n- c\n", true),
        ("- [^1]: a\n  > b\n- c\n", true),
        ("- [^1]: a\n  # h\n\n- c\n", false),
        ("- [^1]: a\n  ```\n  x\n  ```\n\n- c\n", false),
        ("- [^1]: a\n  - b\n\n- c\n", false),
        ("- [^1]: a\n\n  b\n", false),
        ("- a\n\n  - b\n\n  c\n\n- d\n", false),
        ("> [^1]: a\n>\n> b\n", true),
        ("[^1]: a\n\nb\n", true),
        ("[^1]: a\n\n    b\n\nc\n", true),
        ("[^1]: a\n\n# h\n\n```\nx\n```\n\n- b\n\n[^2]: c\n", true),
    ] {
        let document = Document::parse(source, &ParseOptions::default()).unwrap();
        assert!(unchanged_by_normalize(&document), "{:?}", source);
        if source.starts_with('-') {
            assert_eq!(tight_of_first_list(&document), tight, "{:?}", source);
        }
        assert_eq!(edit(document, reads_back), source);
    }
}

#[test]
fn a_built_footnote_definition_in_a_list_item_keeps_a_paragraph_after_it() {
    use Block::{Code, Footnote, List, Paragraph, Quote};
    let text = |value: &str| EventKind::Text(Text::from(value.to_owned()));
    let p = |value: &str| Paragraph(vec![text(value)]);
    // Whatever spread the item records, a paragraph after a definition that ends in a paragraph is written after a blank line, so it reads back outside the definition.
    for spread in [false, true] {
        let list =
            |first: Vec<Block>| List(None, false, vec![(spread, first), (false, vec![p("c")])]);
        for (blocks, expected) in [
            (
                vec![Footnote(vec![p("a")]), p("b")],
                "- [^1]: a\n\n  b\n\n- c\n",
            ),
            (
                vec![Footnote(vec![p("a"), p("d")]), p("b")],
                "- [^1]: a\n\n      d\n\n  b\n\n- c\n",
            ),
            (
                vec![
                    Footnote(vec![List(None, true, vec![(false, vec![p("a")])])]),
                    p("b"),
                ],
                "- [^1]: - a\n\n  b\n\n- c\n",
            ),
        ] {
            assert_eq!(build_list(&list(blocks), reads_back), expected);
        }
        // Where the definition ends in a block quote that ends in one, a line of `>` alone ends
        // it instead, unless the item asks for a blank line (#474).
        let blocks = vec![Footnote(vec![Quote(vec![p("a")])]), p("b")];
        assert_eq!(
            build_list(&list(blocks), reads_back),
            if spread {
                "- [^1]: > a\n\n  b\n\n- c\n"
            } else {
                "- [^1]: > a\n      >\n  b\n\n- c\n"
            }
        );
    }
    // A definition that ends in a code block, or is empty, is ended by the paragraph's line, so no blank line is needed between them.
    for (blocks, expected) in [
        (
            vec![Footnote(vec![Code]), p("b")],
            "- [^1]: ```\n      x\n      ```\n  b\n\n- c\n",
        ),
        (vec![Footnote(vec![]), p("b")], "- [^1]:\n  b\n\n- c\n"),
    ] {
        let list = List(None, false, vec![(false, blocks), (false, vec![p("c")])]);
        assert_eq!(build_list(&list, reads_back), expected);
    }
}

#[test]
fn a_footnote_definition_in_the_only_item_of_a_loose_list_keeps_the_item_spread() {
    use Block::{Footnote, Leaf, List, Paragraph};
    let text = |value: &str| EventKind::Text(Text::from(value.to_owned()));
    let p = |value: &str| Paragraph(vec![text(value)]);
    let definition = || {
        Leaf(EventKind::Definition {
            label: Text::from("r".to_owned()),
            destination: Text::from("/u".to_owned()),
            title: None,
        })
    };
    // The blank line written after a footnote definition is taken in by the definition when read back, but comes between two blocks of the item all the same, so it reads back spread, and its list loose, whatever it records, and each of its blocks comes after a blank line.
    for spread in [false, true] {
        for (blocks, expected) in [
            (
                vec![
                    Footnote(vec![p("a")]),
                    p("b"),
                    List(Some(3), true, vec![(false, vec![p("c")])]),
                ],
                "- [^1]: a\n\n  b\n\n  3. c\n",
            ),
            (
                vec![
                    Footnote(vec![p("a")]),
                    p("b"),
                    List(None, true, vec![(false, vec![]), (false, vec![p("c")])]),
                ],
                "- [^1]: a\n\n  b\n\n  -\n  - c\n",
            ),
            (
                vec![Footnote(vec![]), Footnote(vec![p("x")]), definition()],
                "- [^1]:\n\n  [^2]: x\n\n  [r]: /u\n",
            ),
        ] {
            assert_eq!(
                build_list(&List(None, false, vec![(spread, blocks)]), reads_back),
                expected
            );
        }
    }
    // Parsed, these are written as they were.
    for source in [
        "- [^2]: q\n\n  [^1]: a\n\n  b\n",
        "- [^x]: q\n\n  a\n\n  | \\- |\n  | --- |\n",
        "- [^1]: a\n\n  b\n\n  3. c\n",
    ] {
        let document = Document::parse(source, &ParseOptions::default()).unwrap();
        assert!(!tight_of_first_list(&document), "{:?}", source);
        assert_eq!(edit(document, reads_back), source);
    }
    // A table whose header row lazily continues the item is written after a blank line, so it does not join the paragraph before it.
    let source = "- [^x]: q\n\n  a\n| - |\n  | - |\n";
    let document = Document::parse(source, &ParseOptions::default()).unwrap();
    assert_eq!(
        edit(document, reads_back),
        "- [^x]: q\n\n  a\n\n  | \\- |\n  | --- |\n"
    );
}

/// Clear the recorded spread of each item of the first list, as a hand-built tree may leave it.
/// The kinds are set in the session, whose tree `session` is given as events build it
/// (`as_built`), before a commit, as a commit would normalize it.
fn unset_spread<R>(
    mut editor: Editor<'_, String>,
    session: impl for<'copy> FnOnce(Editor<'copy, String>) -> R,
) -> R {
    let list = editor.children(editor.root_id()).next().unwrap();
    let items: Vec<NodeId> = editor.children(list).collect();
    for item in items {
        if let EventKind::Start(Tag::Item { checked, .. }) =
            *editor.view().node(item).unwrap().kind()
        {
            editor
                .set_kind(
                    item,
                    EventKind::Start(Tag::Item {
                        checked,
                        spread: false,
                    }),
                )
                .unwrap();
        }
    }
    as_built(editor.view(), session)
}

#[test]
fn a_list_that_cannot_interrupt_a_paragraph_in_a_loose_item_is_written_after_a_blank_line() {
    use Block::{Code, List, Paragraph, Quote};
    let text = |value: &str| EventKind::Text(Text::from(value.to_owned()));
    let p = |value: &str| Paragraph(vec![text(value)]);
    let tight = |start: Option<u32>, items: Vec<Vec<Block>>| {
        List(
            start,
            true,
            items.into_iter().map(|blocks| (false, blocks)).collect(),
        )
    };
    // A list that starts with an empty item, or is ordered and starts at a number other than 1, cannot interrupt a paragraph, so in a loose list a blank line comes between them, whatever the item records: `- p\n  -` would read back as a heading and `- p\n  3. a` as text (#151). The item reads back spread, as normalizing records.
    for spread in [None, Some(false), Some(true)] {
        let loose = |first: Vec<Block>| {
            List(
                None,
                false,
                vec![
                    (spread == Some(true), first),
                    (spread == Some(true), vec![p("q")]),
                ],
            )
        };
        for (block, expected) in [
            (
                loose(vec![p("p"), tight(None, vec![vec![]])]),
                "- p\n\n  -\n\n- q\n",
            ),
            (
                loose(vec![p("p"), tight(Some(3), vec![vec![p("a")]])]),
                "- p\n\n  3. a\n\n- q\n",
            ),
            (
                loose(vec![p("p"), tight(Some(0), vec![vec![p("a")]])]),
                "- p\n\n  0. a\n\n- q\n",
            ),
            (
                loose(vec![p("p"), tight(Some(1), vec![vec![]])]),
                "- p\n\n  1.\n\n- q\n",
            ),
            (
                loose(vec![p("p"), tight(Some(1), vec![vec![], vec![p("a")]])]),
                "- p\n\n  1.\n  2. a\n\n- q\n",
            ),
            (
                loose(vec![p("p"), tight(None, vec![vec![], vec![p("a")]])]),
                "- p\n\n  -\n  - a\n\n- q\n",
            ),
            (
                loose(vec![p("p"), tight(None, vec![vec![Paragraph(vec![])]])]),
                "- p\n\n  -\n\n- q\n",
            ),
            // The item then records spread, so a blank line comes before its other blocks too.
            (
                loose(vec![p("p"), tight(Some(3), vec![vec![p("a")]]), Code]),
                "- p\n\n  3. a\n\n  ```\n  x\n  ```\n\n- q\n",
            ),
            (
                loose(vec![
                    Code,
                    p("p"),
                    tight(None, vec![vec![]]),
                    tight(Some(1), vec![vec![p("a")]]),
                ]),
                "- ```\n  x\n  ```\n\n  p\n\n  -\n\n  1. a\n\n- q\n",
            ),
            (
                List(
                    None,
                    false,
                    vec![
                        (spread == Some(true), vec![p("q")]),
                        (
                            spread == Some(true),
                            vec![p("p"), tight(None, vec![vec![]])],
                        ),
                    ],
                ),
                "- q\n\n- p\n\n  -\n",
            ),
            (
                List(
                    Some(1),
                    false,
                    vec![
                        (
                            spread == Some(true),
                            vec![p("p"), tight(Some(3), vec![vec![p("a")]])],
                        ),
                        (spread == Some(true), vec![p("q")]),
                    ],
                ),
                "1. p\n\n   3. a\n\n2. q\n",
            ),
            (
                Quote(vec![loose(vec![p("p"), tight(None, vec![vec![]])])]),
                "> - p\n>\n>   -\n>\n> - q\n",
            ),
            (
                Quote(vec![loose(vec![
                    p("p"),
                    tight(Some(3), vec![vec![p("a")]]),
                ])]),
                "> - p\n>\n>   3. a\n>\n> - q\n",
            ),
            // A list that can interrupt a paragraph is written as before.
            (
                loose(vec![p("p"), tight(None, vec![vec![p("a")]])]),
                if spread == Some(true) {
                    "- p\n\n  - a\n\n- q\n"
                } else {
                    "- p\n  - a\n\n- q\n"
                },
            ),
            (
                loose(vec![p("p"), tight(Some(1), vec![vec![p("a")], vec![]])]),
                if spread == Some(true) {
                    "- p\n\n  1. a\n  2.\n\n- q\n"
                } else {
                    "- p\n  1. a\n  2.\n\n- q\n"
                },
            ),
            (
                loose(vec![Code, tight(Some(3), vec![vec![p("a")]])]),
                if spread == Some(true) {
                    "- ```\n  x\n  ```\n\n  3. a\n\n- q\n"
                } else {
                    "- ```\n  x\n  ```\n  3. a\n\n- q\n"
                },
            ),
        ] {
            let written = build_list(&block, |document| {
                if spread.is_none() && matches!(block, Block::List(..)) {
                    unset_spread(document, reads_back)
                } else {
                    reads_back(document)
                }
            });
            assert_eq!(written, expected, "{:?}", spread);
        }
        // So does the only item of a loose list, also with a block after the list, which any loose list has a blank line before.
        for (blocks, expected) in [
            (
                vec![p("p"), tight(Some(3), vec![vec![p("a")]])],
                "- p\n\n  3. a\n",
            ),
            (vec![p("p"), tight(None, vec![vec![]])], "- p\n\n  -\n"),
            (
                vec![p("p"), tight(Some(3), vec![vec![p("a")]]), p("b")],
                "- p\n\n  3. a\n\n  b\n",
            ),
        ] {
            let list = List(None, false, vec![(spread == Some(true), blocks)]);
            let written = build_list(&list, |document| {
                if spread.is_none() {
                    unset_spread(document, reads_back)
                } else {
                    reads_back(document)
                }
            });
            assert_eq!(written, expected, "{:?}", spread);
        }
    }
    // Parsed, an item with a blank line before such a list records spread, and is written as it was. One where the list can interrupt the paragraph stays as it was too.
    for (source, expected) in [
        ("- p\n\n  -\n\n- q\n", "- p\n\n  -\n\n- q\n"),
        ("- p\n\n  3. a\n\n- q\n", "- p\n\n  3. a\n\n- q\n"),
        ("- p\n\n  3. a\n- q\n", "- p\n\n  3. a\n\n- q\n"),
        (
            "- p\n\n  1.\n  2. a\n\n- q\n",
            "- p\n\n  1.\n  2. a\n\n- q\n",
        ),
        ("> - p\n>\n>   -\n>\n> - q\n", "> - p\n>\n>   -\n>\n> - q\n"),
        ("- p\n  - a\n\n- q\n", "- p\n  - a\n\n- q\n"),
    ] {
        let document = Document::parse(source, &ParseOptions::default()).unwrap();
        if !source.starts_with('>') {
            assert!(!tight_of_first_list(&document), "{:?}", source);
        }
        assert_eq!(edit(document, reads_back), expected, "{:?}", source);
    }
}

#[test]
fn a_tight_list_after_a_paragraph_in_a_tight_item_stays_tight() {
    use Block::{List, Paragraph};
    let text = |value: &str| EventKind::Text(Text::from(value.to_owned()));
    let p = |value: &str| Paragraph(vec![text(value)]);
    // In a tight list, normalizing removes the leading empty items and renumbers the list, so no blank line is written and the list stays tight (#150, #153).
    for (start, items, expected) in [
        (None, vec![vec![], vec![p("a")]], "- p\n  - a\n- q\n"),
        (Some(3), vec![vec![p("a")]], "- p\n  1. a\n- q\n"),
    ] {
        let nested = List(
            start,
            true,
            items.into_iter().map(|blocks| (false, blocks)).collect(),
        );
        let list = List(
            None,
            true,
            vec![(false, vec![p("p"), nested]), (false, vec![p("q")])],
        );
        let document = build_list(&list, reads_back);
        assert_eq!(document, expected);
        assert!(tight_of_first_list(
            &Document::parse(document.as_str(), &ParseOptions::default()).unwrap()
        ));
    }
}

#[test]
fn a_spread_item_fences_code_after_a_nested_list() {
    // An item that is spread, here by the blank line before an ordered list that starts at 3, keeps the blank line before code after the list, which is fenced (#157).
    // With `tight_definitions`, which does not change this join, it is the same (#160).
    for (source, expected, tight_definitions) in [false, true].iter().flat_map(|&tight| {
        [
            (
                "- p\n\n  3. a\n\n  ```\n  x\n  ```\n\n- q\n",
                "- p\n\n  3. a\n\n  ```\n  x\n  ```\n\n- q\n",
                tight,
            ),
            (
                "- p\n\n  3. a\n\n  ```\n  x\n  ```\n",
                "- p\n\n  3. a\n\n  ```\n  x\n  ```\n",
                tight,
            ),
        ]
    }) {
        let options = base_markdown::MarkdownOptions {
            tight_definitions,
            ..base_markdown::MarkdownOptions::default()
        };
        let document = edit(
            Document::parse(source, &ParseOptions::default()).unwrap(),
            normalize_and_commit,
        );
        let markdown = support::fixture::to_markdown_with_options(&document, &options).unwrap();
        assert_eq!(markdown, expected, "{:?}", source);
        let reparsed = Document::parse(markdown.as_str(), &ParseOptions::default()).unwrap();
        assert_eq!(rendered(&reparsed), rendered(&document), "{:?}", source);
    }
}

#[test]
fn a_spread_item_keeps_tight_definitions() {
    // With `tight_definitions`, adjacent definitions in a spread item are joined by a line ending,
    // and its other blocks by blank lines, which show its spread. Where no other join is a blank
    // line, as where definitions are its only blocks, or where the others are joined by a line
    // ending after an HTML block that would take a blank line, the definitions are joined by
    // blank lines, which show it (#423).
    let options = base_markdown::MarkdownOptions {
        tight_definitions: true,
        ..base_markdown::MarkdownOptions::default()
    };
    for (source, expected) in [
        (
            "- p\n\n  3. a\n\n  [r]: /u\n  [s]: /v\n\n- q\n",
            "- p\n\n  3. a\n\n  [r]: /u\n  [s]: /v\n\n- q\n",
        ),
        (
            "- p\n\n    -\n  [r]: /u\n  [s]: /v",
            "- p\n\n  -\n\n  [r]: /u\n  [s]: /v\n",
        ),
        (
            "- [r]: /u\n\n  [s]: /v\n\n  p\n- q\n",
            "- [r]: /u\n  [s]: /v\n\n  p\n\n- q\n",
        ),
        (
            "- - <pre>\n   \n   [r]: /u\n   \n   [s]: /v\n",
            "- - <pre>\n    \n  [r]: /u\n\n  [s]: /v\n",
        ),
        (
            "- [r]: /u\n\n  [s]: /v\n- q\n",
            "- [r]: /u\n\n  [s]: /v\n\n- q\n",
        ),
        ("- [r]: /u\n\n  [s]: /v\n", "- [r]: /u\n\n  [s]: /v\n"),
        (
            "- [r]: /u\n  [s]: /v\n\n- q\n",
            "- [r]: /u\n  [s]: /v\n\n- q\n",
        ),
    ] {
        let document = Document::parse(source, &ParseOptions::default()).unwrap();
        assert_eq!(
            edit(document, |editor| reads_back_with(
                editor,
                &ParseOptions::default(),
                &options
            )),
            expected,
            "{:?}",
            source
        );
    }
}

#[test]
fn tight_definitions_joins_other_blocks_as_without_it() {
    // Only adjacent definitions are joined differently, so a tight list stays tight, and code after a list is joined as without it (#157, #160).
    let tight = base_markdown::MarkdownOptions {
        tight_definitions: true,
        ..base_markdown::MarkdownOptions::default()
    };
    for source in [
        "- c\n- c\n",
        "1. a\n2. b\n",
        "- a\n  # h\n",
        "- [r]: /u\n  [s]: /v\n- q\n",
        "> [r]: /u\n> [s]: /v\n\np\n",
    ] {
        let document = Document::parse(source, &ParseOptions::default()).unwrap();
        assert_eq!(
            edit(document, |editor| reads_back_with(
                editor,
                &ParseOptions::default(),
                &tight
            )),
            source
        );
    }
    // An item that records no spread, with two blocks that need a blank line between them, here two paragraphs, reads back spread, as normalizing records, so the join after a definition is a blank line too, and the item is written the same again (#157).
    use Block::{Leaf, List, Paragraph};
    let text = |value: &str| EventKind::Text(Text::from(value.to_owned()));
    let p = |value: &str| Paragraph(vec![text(value)]);
    let definition = Leaf(EventKind::Definition {
        label: Text::from("c".to_owned()),
        destination: Text::from("/u".to_owned()),
        title: None,
    });
    let nested = List(None, true, vec![(false, vec![p("x")])]);
    for (blocks, expected) in [
        (
            vec![definition, p("p"), p("r")],
            "- [c]: /u\n\n  p\n\n  r\n\n- q\n",
        ),
        (vec![p("b"), p("b"), nested], "- b\n\n  b\n\n  - x\n\n- q\n"),
    ] {
        let list = List(None, false, vec![(false, blocks), (false, vec![p("q")])]);
        assert_eq!(
            build_list(&list, |editor| reads_back_with(
                editor,
                &ParseOptions::default(),
                &tight
            )),
            expected
        );
    }
    let source = "- p\n  - a\n\n  ```\n  x\n  ```\n";
    let document = Document::parse(source, &ParseOptions::default()).unwrap();
    for options in [base_markdown::MarkdownOptions::default(), tight] {
        assert_eq!(
            support::fixture::to_markdown_with_options(&document, &options).unwrap(),
            "- p\n\n  - a\n\n  ```\n  x\n  ```\n"
        );
    }
}

/// As `reads_back`, but serialized with `options` and read back with `parse`.
fn reads_back_with<S: AsRef<str> + Clone>(
    editor: Editor<'_, S>,
    parse: &ParseOptions,
    options: &base_markdown::MarkdownOptions,
) -> String {
    let document = normalize_and_commit(editor);
    assert!(unchanged_by_normalize(&document));
    let markdown = support::fixture::to_markdown_with_options(&document, options).unwrap();
    let reparsed = edit(
        Document::parse(markdown.as_str(), parse).unwrap(),
        normalize_and_commit,
    );
    assert!(unchanged_by_normalize(&reparsed));
    assert_eq!(rendered(&reparsed), rendered(&document), "{markdown:?}");
    assert_eq!(canonical(&reparsed), canonical(&document), "{markdown:?}");
    assert_eq!(
        support::fixture::to_markdown_with_options(&reparsed, options).unwrap(),
        markdown
    );
    markdown
}

#[test]
fn code_that_starts_a_footnote_definition_is_fenced_on_its_line() {
    // Code that starts a footnote definition is fenced on the definition's first line, where indented code would read back as a paragraph, as `[^a]:     a` (#142).
    for parse in [ParseOptions::default(), ParseOptions::gfm()] {
        for (source, expected) in [
            // Issue #142.
            (
                "[^a]: ~~~\n    a\n    ~~~\n\nb[^a]",
                "[^a]: ```\n    a\n    ```\n\nb[^a]\n",
            ),
            ("[^1]:\n        x\n", "[^1]: ```\n    x\n    ```\n"),
            (
                "- [^1]:\n          x\n- a\n",
                "- [^1]: ```\n      x\n      ```\n- a\n",
            ),
            (
                "> [^1]:\n>         x\n",
                "> [^1]: ```\n>     x\n>     ```\n",
            ),
            (
                "[^1]: [^2]:\n            x\n",
                "[^1]: [^2]: ```\n        x\n        ```\n",
            ),
            (
                "[^1]:\n        x\n\n    a\n",
                "[^1]: ```\n    x\n    ```\n\n    a\n",
            ),
            (
                "- [^a]: ~~~\n      a\n      ~~~\n\n- b[^a]\n",
                "- [^a]: ```\n      a\n      ```\n\n- b[^a]\n",
            ),
            (
                "[^a]: ~~~\n    a\n\n    b\n    ~~~\n",
                "[^a]: ```\n    a\n\n    b\n    ```\n",
            ),
            // As is code that indented code could not write.
            ("[^a]: ~~~\n    ~~~\n", "[^a]: ```\n    ```\n"),
            (
                "[^a]: ~~~\n\n    a\n    ~~~\n",
                "[^a]: ```\n\n    a\n    ```\n",
            ),
            (
                "[^a]: ~~~ rs\n    a\n    ~~~\n",
                "[^a]: ```rs\n    a\n    ```\n",
            ),
        ] {
            let document = Document::parse(source, &parse).unwrap();
            assert_eq!(
                edit(document, |editor| reads_back_with(
                    editor,
                    &parse,
                    &base_markdown::MarkdownOptions::default()
                )),
                expected,
                "{source:?}"
            );
        }
    }
}

#[test]
fn two_code_blocks_that_start_a_footnote_definition_are_kept_apart() {
    // Two code blocks in a row are two fences, also at the start of a definition (#157).
    let parse = ParseOptions::default();
    let source = "[^1]:\n        x\n\n    ```\n    y\n    ```\n";
    let expected = "[^1]: ```\n    x\n    ```\n\n    ```\n    y\n    ```\n";
    let document = edit(
        Document::parse(source, &parse).unwrap(),
        normalize_and_commit,
    );
    let markdown = support::fixture::to_markdown_with_options(
        &document,
        &base_markdown::MarkdownOptions::default(),
    )
    .unwrap();
    assert_eq!(markdown, expected);
    let reparsed = Document::parse(markdown.as_str(), &parse).unwrap();
    assert_eq!(rendered(&reparsed), rendered(&document));
}

#[test]
fn code_after_a_footnote_definition_reads_back() {
    // A fence after a footnote definition ends the definition, which takes in indented lines after a blank line.
    let parse = ParseOptions::default();
    for (source, expected) in [
        ("[^1]: f\n\n~~~\nx\n~~~\n", "[^1]: f\n\n```\nx\n```\n"),
        (
            "> [^1]: f\n>\n> ~~~\n> x\n> ~~~\n",
            "> [^1]: f\n>\n> ```\n> x\n> ```\n",
        ),
        (
            "- p\n\n  3. a\n\n  [^1]: f\n\n  ```\n  x\n  ```\n\n- q\n",
            "- p\n\n  3. a\n\n  [^1]: f\n\n  ```\n  x\n  ```\n\n- q\n",
        ),
        // Two fences in a row after the definition are joined by a blank line.
        (
            "[^1]: f\n\n~~~\nx\n~~~\n~~~\ny\n~~~\n",
            "[^1]: f\n\n```\nx\n```\n\n```\ny\n```\n",
        ),
    ] {
        let document = Document::parse(source, &parse).unwrap();
        assert_eq!(
            edit(document, |editor| reads_back_with(
                editor,
                &parse,
                &base_markdown::MarkdownOptions::default()
            )),
            expected,
            "{source:?}"
        );
    }
}

#[test]
fn built_code_in_or_after_a_footnote_definition_reads_back() {
    use Block::{Code, Footnote, List, Paragraph, Quote};
    let text = |value: &str| EventKind::Text(Text::from(value.to_owned()));
    let p = |value: &str| Paragraph(vec![text(value)]);
    let parse = ParseOptions::default();
    let list = |spread: bool, first: Vec<Block>| {
        List(None, false, vec![(spread, first), (false, vec![p("c")])])
    };
    for (block, expected) in [
        // Issue #157: this was written `- [^1]: a\n      x\n\n- c\n`, where `x` joins the definition.
        (
            list(false, vec![Footnote(vec![p("a")]), Code]),
            "- [^1]: a\n  ```\n  x\n  ```\n\n- c\n",
        ),
        (
            list(false, vec![Footnote(vec![Code]), p("b")]),
            "- [^1]: ```\n      x\n      ```\n  b\n\n- c\n",
        ),
        (
            list(false, vec![Footnote(vec![p("a")]), Code, Code]),
            "- [^1]: a\n  ```\n  x\n  ```\n  ```\n  x\n  ```\n\n- c\n",
        ),
        // The blank line between the two code blocks shows the item is spread, so it reads back spread.
        (
            list(true, vec![Footnote(vec![p("a")]), Code, Code]),
            "- [^1]: a\n\n  ```\n  x\n  ```\n\n  ```\n  x\n  ```\n\n- c\n",
        ),
    ] {
        assert_eq!(
            build_list(&block, |editor| reads_back_with(
                editor,
                &parse,
                &base_markdown::MarkdownOptions::default()
            )),
            expected
        );
    }
    for (block, expected) in [
        (Footnote(vec![Code]), "[^1]: ```\n    x\n    ```\n"),
        (
            Quote(vec![Footnote(vec![p("a")]), Code]),
            "> [^1]: a\n>\n> ```\n> x\n> ```\n",
        ),
        (
            Quote(vec![Footnote(vec![Code, p("b")])]),
            "> [^1]: ```\n>     x\n>     ```\n>\n>     b\n",
        ),
        // And code after a paragraph, with no definition.
        (Quote(vec![p("a"), Code]), "> a\n>\n> ```\n> x\n> ```\n"),
    ] {
        assert_eq!(
            build_list(&block, |editor| reads_back_with(
                editor,
                &parse,
                &base_markdown::MarkdownOptions::default()
            )),
            expected
        );
    }
}

/// What someone wrote does not change for a list's spacing: paragraphs in a row in an item of a
/// tight list stay as they are, each keeping its ID and children, and as only a blank line keeps
/// them apart, the list is made loose, so its other items' paragraphs get `<p>` too.
#[test]
fn paragraphs_in_a_row_in_a_tight_item_make_the_list_loose() {
    use Block::{Code, List, Paragraph, Quote, Separator};
    let text = |value: &str| EventKind::Text(Text::from(value.to_owned()));
    let code = |value: &'static str| {
        Paragraph(vec![EventKind::Code {
            value: Text::Literal(value),
            language: None,
        }])
    };
    let p = |value: &str| Paragraph(vec![text(value)]);
    let list = |tight, items: Vec<Vec<Block>>| {
        List(
            None,
            tight,
            items.into_iter().map(|blocks| (false, blocks)).collect(),
        )
    };
    let tight = |items| list(true, items);
    for (block, expected) in [
        (tight(vec![vec![p("a"), p("b")]]), "- a\n\n  b\n"),
        (tight(vec![vec![p("a"), Separator, p("b")]]), "- a\n\n  b\n"),
        // Paragraphs that write nothing are removed first, so they part none.
        (
            tight(vec![vec![
                p("a"),
                Separator,
                Paragraph(vec![]),
                Separator,
                p("b"),
            ]]),
            "- a\n\n  b\n",
        ),
        (
            tight(vec![vec![
                p("a"),
                Paragraph(vec![EventKind::Text(Text::Literal("\n"))]),
            ]]),
            "- a\n\n  &#xA;\n",
        ),
        (
            tight(vec![vec![p("a"), p("b"), p("c")], vec![p("d")], vec![Code]]),
            "- a\n\n  b\n\n  c\n\n- d\n\n- ```\n  x\n  ```\n",
        ),
        // A list removed after a paragraph leaves the paragraphs on either side of it in a row (#129).
        (
            tight(vec![vec![p("a"), tight(vec![vec![]]), Separator, p("b")]]),
            "- a\n\n  b\n",
        ),
        (tight(vec![vec![code("a"), code("b")]]), "- `a`\n\n  `b`\n"),
        // In a block quote, and at any depth, where a list around it stays tight.
        (
            Quote(vec![tight(vec![vec![p("a"), p("b")]])]),
            "> - a\n>\n>   b\n",
        ),
        (
            tight(vec![
                vec![p("x"), tight(vec![vec![p("a"), p("b")]])],
                vec![p("y")],
            ]),
            "- x\n  - a\n\n    b\n- y\n",
        ),
    ] {
        let document = build_list(&block, |mut editor| {
            let kept: Vec<_> = editor
                .descendants(editor.root_id())
                .filter(|&id| {
                    matches!(
                        editor.node(id).unwrap().kind(),
                        EventKind::Start(Tag::Paragraph)
                    ) && editor.children(id).next().is_some()
                })
                .map(|id| (id, editor.children(id).collect::<Vec<_>>()))
                .collect();
            // The IDs are the session's, so the paragraphs are read in it once normalized, before
            // the commit.
            editor.normalize();
            let paragraphs: Vec<_> = editor
                .descendants(editor.root_id())
                .filter(|&id| {
                    matches!(
                        editor.node(id).unwrap().kind(),
                        EventKind::Start(Tag::Paragraph)
                    )
                })
                .map(|id| (id, editor.children(id).collect::<Vec<_>>()))
                .collect();
            assert_eq!(paragraphs, kept, "{:?}", expected);
            commit_unchanged(editor)
        });
        assert!(unchanged_by_normalize(&document), "{:?}", expected);
        assert_eq!(edit(document, reads_back), expected);
    }
    // In a loose list, a block quote and the document, paragraphs in a row need nothing changed but the spread that a loose list's item reads back with.
    for (block, expected) in [
        (
            List(None, false, vec![(true, vec![p("a"), p("b")])]),
            "- a\n\n  b\n",
        ),
        (
            list(false, vec![vec![p("a"), p("b")], vec![p("c")]]),
            "- a\n\n  b\n\n- c\n",
        ),
        (Quote(vec![p("a"), p("b")]), "> a\n>\n> b\n"),
    ] {
        build_list(&block, |document| {
            let (but_spread, spread) = normalized_but_separators_and_spread(&document);
            assert!(
                but_spread && (spread || matches!(block, Quote(_))),
                "{:?}",
                expected
            );
            assert_eq!(reads_back(document), expected);
        });
    }
    new_session(|mut editor| {
        let root = editor.view().root().id();
        append_block(&mut editor, root, &p("a"));
        append_block(&mut editor, root, &p("b"));
        as_built(editor.view(), |document| {
            assert!(normalized_but_separators(&document));
            assert_eq!(reads_back(document), "a\n\nb\n");
        })
    });
}

/// An ordered list after a paragraph or definition in an item of a tight list is made to start at
/// 1 only where the list stays tight. Where anything else in it needs a blank line, or shows one,
/// it is made loose, and a blank line comes before the ordered list too, which keeps its number.
#[test]
fn an_ordered_list_keeps_its_number_where_the_list_around_it_ends_loose() {
    for (source, expected) in [
        ("- a\n\n  3. b\n", "- a\n  1. b\n"),
        ("- a\n\n  0. b\n\n- c\n", "- a\n  1. b\n- c\n"),
        ("- [a]: /u\n\n  3. b\n", "- [a]: /u\n  1. b\n"),
        // In an item other than the first.
        ("- a\n- b\n\n  3. c\n", "- a\n- b\n  1. c\n"),
        // The HTML block takes the blank line after it, which shows the list loose.
        ("- <!--\n\n- a\n\n  3. b\n", "- <!--\n  \n- a\n\n  3. b\n"),
        ("- <!--\n\n- a\n\n  0. b\n", "- <!--\n  \n- a\n\n  0. b\n"),
        // Before the ordered list, after it, and in its own item.
        (
            "- x\n\n  y\n\n- a\n\n  3. b\n",
            "- x\n\n  y\n\n- a\n\n  3. b\n",
        ),
        (
            "- a\n\n  3. b\n\n- > x\n\n  > y\n",
            "- a\n\n  3. b\n\n- > x\n\n  > y\n",
        ),
        (
            "- a\n\n  3. b\n\n  c\n\n  4) d\n",
            "- a\n\n  3. b\n\n  c\n\n  4. d\n",
        ),
        // Each list decides for the lists in its own items.
        (
            "- a\n\n  3. b\n\n     4. c\n\n     d\n\n- e\n",
            "- a\n  1. b\n\n     4. c\n\n     d\n- e\n",
        ),
        (
            "- x\n\n  y\n\n- a\n\n  3. b\n\n     4. c\n",
            "- x\n\n  y\n\n- a\n\n  3. b\n     1. c\n",
        ),
    ] {
        // The kinds are set in a session, in which normalizing meets them.
        let document = Document::parse(source.to_owned(), &ParseOptions::default()).unwrap();
        let document = edit(document, |mut editor| {
            let ids = editor.descendants(editor.root_id()).collect::<Vec<_>>();
            for id in ids {
                if let EventKind::Start(Tag::List { start, .. }) =
                    *editor.view().node(id).unwrap().kind()
                {
                    let list = Tag::List { start, tight: true };
                    editor.set_kind(id, EventKind::Start(list)).unwrap();
                }
            }
            normalize_and_commit(editor)
        });
        assert!(unchanged_by_normalize(&document), "{:?}", source);
        assert_eq!(edit(document, reads_back), expected, "{source:?}");
    }
}

/// A paragraph after a block quote that ends in a list or footnote definition ending in a
/// paragraph is kept apart by a line of `>` alone, which ends that paragraph in the quote. It is a
/// blank line in the list or definition, but a blank line in a block quote makes no list outside
/// it loose, as in cmark (#421), so the item's list stays tight and normalizing keeps it so.
#[test]
fn a_paragraph_after_a_quote_that_ends_in_a_list_keeps_a_tight_list_tight() {
    use Block::{Footnote, List, Paragraph, Quote, Separator};
    let text = |value: &str| EventKind::Text(Text::from(value.to_owned()));
    let p = |value: &str| Paragraph(vec![text(value)]);
    let tight = |items: Vec<Vec<Block>>| {
        List(
            None,
            true,
            items.into_iter().map(|blocks| (false, blocks)).collect(),
        )
    };
    for (block, expected) in [
        (
            tight(vec![vec![
                Quote(vec![tight(vec![vec![p("a")]])]),
                Separator,
                p("p"),
            ]]),
            "- > - a\n  >\n  p\n",
        ),
        (
            tight(vec![vec![
                Quote(vec![Footnote(vec![p("a")])]),
                Separator,
                p("p"),
            ]]),
            "- > [^1]: a\n  >\n  p\n",
        ),
        (
            tight(vec![
                vec![Quote(vec![tight(vec![vec![p("a")]])]), Separator, p("p")],
                vec![p("q")],
            ]),
            "- > - a\n  >\n  p\n- q\n",
        ),
    ] {
        let written = build_list(&block, |document| {
            assert!(unchanged_by_normalize(&document), "{:?}", expected);
            reads_back(document)
        });
        assert_eq!(written, expected);
        let read = Document::parse(written.as_str(), &ParseOptions::default()).unwrap();
        assert!(unchanged_by_normalize(&read), "{:?}", expected);
        assert_eq!(edit(read, reads_back), expected);
    }
}

#[test]
fn blocks_that_need_a_blank_line_in_a_tight_item_make_the_list_loose() {
    use Block::{Code, Footnote, List, Paragraph, Quote, Separator};
    let text = |value: &str| EventKind::Text(Text::from(value.to_owned()));
    let p = |value: &str| Paragraph(vec![text(value)]);
    let tight = |items: Vec<Vec<Block>>| {
        List(
            None,
            true,
            items.into_iter().map(|blocks| (false, blocks)).collect(),
        )
    };
    let quote = |value: &str| Quote(vec![p(value)]);
    // In an item of a tight list, a paragraph after a list or footnote definition that ends in a paragraph would continue that paragraph without a blank line, and two block quotes in a row would read back as one. Each needs a blank line, which makes the list loose, so normalizing makes it loose (#154). Its other items' paragraphs in a row stay apart, as a loose list can write them.
    for (block, expected) in [
        (
            tight(vec![
                vec![tight(vec![vec![p("a")]]), Separator, p("p")],
                vec![p("q"), Separator, p("r")],
            ]),
            "- - a\n\n  p\n\n- q\n\n  r\n",
        ),
        (
            tight(vec![vec![quote("a"), Separator, quote("b")]]),
            "- > a\n\n  > b\n",
        ),
        (
            tight(vec![vec![Quote(vec![]), Separator, quote("b")]]),
            "- >\n\n  > b\n",
        ),
        (
            tight(vec![vec![quote("a"), Separator, quote("b")], vec![p("q")]]),
            "- > a\n\n  > b\n\n- q\n",
        ),
        (
            tight(vec![vec![p("q")], vec![quote("a"), Separator, quote("b")]]),
            "- q\n\n- > a\n\n  > b\n",
        ),
        (
            tight(vec![vec![Footnote(vec![p("a")]), Separator, p("p")]]),
            "- [^1]: a\n\n  p\n",
        ),
        // Separators and empty paragraphs are not counted.
        (
            tight(vec![vec![
                quote("a"),
                Separator,
                Paragraph(vec![]),
                Separator,
                quote("b"),
            ]]),
            "- > a\n\n  > b\n",
        ),
        // Only the list that holds the item is made loose.
        (
            tight(vec![vec![
                p("x"),
                Separator,
                tight(vec![vec![quote("a"), Separator, quote("b")]]),
            ]]),
            "- x\n  - > a\n\n    > b\n",
        ),
        (
            Quote(vec![tight(vec![vec![quote("a"), Separator, quote("b")]])]),
            "> - > a\n>\n>   > b\n",
        ),
    ] {
        build_list(&block, |document| {
            assert!(!unchanged_by_normalize(&document), "{:?}", expected);
            let once = as_built(document.view(), normalize_and_commit);
            let twice = edit(once.clone(), normalize_and_commit);
            assert_eq!(canonical(&twice), canonical(&once), "{:?}", expected);
            assert_eq!(reads_back(document), expected);
        });
    }
    // The list and every paragraph of its items are made loose.
    let document = build_list(
        &tight(vec![vec![quote("a"), Separator, quote("b")], vec![p("q")]]),
        normalize_and_commit,
    );
    let list = document.root().first_child().unwrap();
    assert!(matches!(
        list.kind(),
        EventKind::Start(Tag::List { tight: false, .. })
    ));
    assert!(rendered(&document).contains("<li>\n<p>q</p>\n</li>"));
    // Shapes that can be written tight are left as they are: a paragraph after a list that does not end in a paragraph, such as one whose last item is empty, which the parser gives for `* *\n  p`, on the next line; a paragraph after a block quote that ends in a paragraph, through block quotes in it, which a line of `>` ends, or in a list in a block quote in it, which that line closes; blocks other than a paragraph after a list or block quote; and a paragraph after a block quote that ends in a list that does not end in a paragraph.
    for (block, expected) in [
        (
            tight(vec![vec![tight(vec![vec![]]), Separator, p("p")]]),
            "- -\n  p\n",
        ),
        (
            tight(vec![vec![
                tight(vec![vec![p("a")], vec![Code]]),
                Separator,
                p("p"),
            ]]),
            "- - a\n  - ```\n    x\n    ```\n  p\n",
        ),
        (
            tight(vec![vec![quote("a"), Separator, p("p")]]),
            "- > a\n  >\n  p\n",
        ),
        (
            tight(vec![vec![Quote(vec![quote("a")]), Separator, p("p")]]),
            "- > > a\n  >\n  p\n",
        ),
        (
            tight(vec![vec![
                Quote(vec![Quote(vec![tight(vec![vec![p("a")]])])]),
                Separator,
                p("p"),
            ]]),
            "- > > - a\n  >\n  p\n",
        ),
        (
            tight(vec![vec![tight(vec![vec![p("a")]]), Code]]),
            "- - a\n  ```\n  x\n  ```\n",
        ),
        (
            tight(vec![vec![quote("a"), Code]]),
            "- > a\n  ```\n  x\n  ```\n",
        ),
        (
            tight(vec![vec![
                Quote(vec![tight(vec![vec![Code]])]),
                Separator,
                p("p"),
            ]]),
            "- > - ```\n  >   x\n  >   ```\n  p\n",
        ),
        (
            tight(vec![vec![p("p"), Separator, quote("a"), Separator, p("q")]]),
            "- p\n  > a\n  >\n  q\n",
        ),
    ] {
        build_list(&block, |document| {
            assert!(normalized_but_separators(&document), "{:?}", expected);
            assert_eq!(reads_back(document), expected);
        });
    }
    for source in ["* *\n  p\n", "- 1.\n  p\n", "- - a\n  -\n  p\n"] {
        let document = Document::parse(source, &ParseOptions::default()).unwrap();
        assert!(unchanged_by_normalize(&document), "{:?}", source);
        assert!(tight_of_first_list(&document), "{:?}", source);
        edit(document, reads_back);
    }
    // In a loose list, these have a blank line between them too, whatever their item records, so it reads back spread, as normalizing records.
    for (block, expected) in [
        (
            List(
                None,
                false,
                vec![
                    (false, vec![quote("a"), Separator, quote("b"), Code]),
                    (false, vec![p("q")]),
                ],
            ),
            "- > a\n\n  > b\n\n  ```\n  x\n  ```\n\n- q\n",
        ),
        (
            List(
                None,
                false,
                vec![(false, vec![quote("a"), Separator, quote("b")])],
            ),
            "- > a\n\n  > b\n",
        ),
        (
            List(
                None,
                false,
                vec![
                    (false, vec![tight(vec![vec![p("a")]]), Separator, p("p")]),
                    (false, vec![p("q")]),
                ],
            ),
            "- - a\n\n  p\n\n- q\n",
        ),
        // A blank line is written after a list in a loose list whatever it ends in, as before.
        (
            List(
                None,
                false,
                vec![
                    (false, vec![tight(vec![vec![]]), Separator, p("p")]),
                    (false, vec![p("q")]),
                ],
            ),
            "- -\n\n  p\n\n- q\n",
        ),
    ] {
        build_list(&block, |document| {
            assert_eq!(
                normalized_but_separators_and_spread(&document),
                (true, true),
                "{:?}",
                expected
            );
            assert_eq!(reads_back(document), expected);
        });
    }
}

#[test]
fn a_paragraph_after_a_block_quote_in_an_item_is_written_after_a_line_of_quote_marker() {
    // In an item that asks for no blank line, a paragraph directly after a block quote that ends in a paragraph would continue it lazily: `- > a\n  p` reads back as one quote of `a p` (#154). A line of `>` alone ends the quote's paragraph without a blank line in the item, so a tight list stays tight. This holds for a table, a definition and a setext heading, which would continue it too, for block quotes and lists in the item, and for a quote that ends in a list, where the line is a blank line in the list's last item, which makes no list outside the quote loose (#421).
    for source in [
        "- > a\n  >\n  p\n",
        "- > a\n  >\n  p\n- q\n",
        "- > > a\n  >\n  p\n",
        "- > a\n  >\n  | a |\n  | --- |\n",
        "- > a\n  >\n  [x]: y\n",
        "> - > a\n>   >\n>   p\n",
        "- q\n  - > a\n    >\n    p\n",
        "1. > a\n   >\n   p\n",
        "- > - a\n  >\n  p\n",
        "- > - a\n  >\n  p\n- q\n",
        // In a loose list, an item that does not record spread is written the same.
        "- > a\n  >\n  p\n\n- q\n",
        "- > - a\n  >\n  p\n\n- q\n",
    ] {
        let document = Document::parse(source, &ParseOptions::default()).unwrap();
        assert!(unchanged_by_normalize(&document), "{:?}", source);
        assert_eq!(edit(document, reads_back), source);
    }
    // A spread item and the only item of a loose list are written with a blank line instead.
    for source in [
        "- > a\n\n  p\n",
        "- > - a\n\n  p\n\n- q\n",
        "- > a\n\n  p\n\n  ```\n  x\n  ```\n\n- q\n",
    ] {
        let document = Document::parse(source, &ParseOptions::default()).unwrap();
        assert!(unchanged_by_normalize(&document), "{:?}", source);
        assert_eq!(edit(document, reads_back), source);
    }
    // A heading of one line is written ATX, which is not continued, so nothing is written between them.
    let source = "- > a\n  >\n  b\n  -\n";
    let document = Document::parse(source, &ParseOptions::default()).unwrap();
    assert_eq!(edit(document, reads_back), "- > a\n  ## b\n");
    // The line is indented as the item's other lines are.
    for (indent, expected) in [
        (base_markdown::IndentOptions::Tab, "-   > a\n    >\n    p\n"),
        (base_markdown::IndentOptions::Mixed, "- > a\n  >\n  p\n"),
    ] {
        let options = base_markdown::MarkdownOptions {
            list_item_indent: indent,
            ..base_markdown::MarkdownOptions::default()
        };
        let document = Document::parse("- > a\n  >\n  p\n", &ParseOptions::default()).unwrap();
        assert_eq!(
            edit(document, |editor| reads_back_with(
                editor,
                &ParseOptions::default(),
                &options
            )),
            expected
        );
    }
    // With `tight_definitions`, blocks other than adjacent definitions are joined as without it, here by a blank line, since the item is spread.
    let options = base_markdown::MarkdownOptions {
        tight_definitions: true,
        ..base_markdown::MarkdownOptions::default()
    };
    let document = Document::parse("- > a\n\n  p\n", &ParseOptions::default()).unwrap();
    assert_eq!(
        edit(document, |editor| reads_back_with(
            editor,
            &ParseOptions::default(),
            &options
        )),
        "- > a\n\n  p\n"
    );
}

/// A nested list or footnote definition whose last blocks lead to a block quote that ends in a
/// paragraph is ended by a line of `>` alone as that quote's last line, which ends its paragraph,
/// continues each container around it and is no blank line in the item, so a tight list stays
/// tight, as the parser reads it and as after a block quote itself (#421). Normalizing made the
/// list loose, which changed the HTML of a parsed document (#474).
#[test]
fn a_block_after_a_list_that_ends_in_a_block_quote_keeps_a_tight_list_tight() {
    use Block::{Footnote, List, Paragraph, Quote, Separator};
    for source in [
        "- - > a\n    >\n  b\n",
        "- - > a\n    >\n  b\n- q\n",
        "- - - > a\n      >\n  b\n",
        "- - > - a\n    >\n  b\n",
        "- - > > a\n    >\n  b\n",
        "- - a\n  - > b\n    >\n  c\n",
        "- [^1]: > a\n      >\n  b\n",
        "- - [^1]: > a\n        >\n  b\n",
        "- - > a\n    >\n  | a |\n  | --- |\n",
        "- - > a\n    >\n  [x]: y\n",
        "1. - > a\n     >\n   b\n",
        "> - - > a\n>     >\n>   b\n",
        // In a loose list, an item that does not record spread is written the same after a
        // footnote definition, which needs no blank line otherwise.
        "- [^1]: > a\n      >\n  b\n\n- q\n",
    ] {
        let parsed = Document::parse(source, &ParseOptions::default()).unwrap();
        let document = edit(parsed.clone(), normalize_and_commit);
        assert_eq!(rendered(&document), rendered(&parsed), "{:?}", source);
        assert!(unchanged_by_normalize(&parsed), "{:?}", source);
        assert_eq!(edit(parsed, reads_back), source);
    }
    // In a loose list, a blank line comes after the nested list, as after any there, so the item
    // reads back spread, which normalizing records.
    let source = "- - > a\n    >\n  b\n\n- q\n";
    let parsed = Document::parse(source, &ParseOptions::default()).unwrap();
    assert!(!unchanged_by_normalize(&parsed));
    assert_eq!(edit(parsed, reads_back), "- - > a\n\n  b\n\n- q\n");
    // A heading of one line is written ATX, which is not continued, so nothing is written between
    // them, and one with a line ending in text setext after the line of `>`.
    for (source, expected) in [
        ("- - > a\n    >\n  b\n  -\n", "- - > a\n  ## b\n"),
        (
            "- - > a\n  # x&#10;y\n- q\n",
            "- - > a\n    >\n  x\n  y\n  =\n- q\n",
        ),
        (
            "- - > a\n    >\n  x\n  y\n  =\n- q\n",
            "- - > a\n    >\n  x\n  y\n  =\n- q\n",
        ),
    ] {
        let document = edit(
            Document::parse(source, &ParseOptions::default()).unwrap(),
            normalize_and_commit,
        );
        assert!(tight_of_first_list(&document), "{:?}", source);
        assert_eq!(edit(document, reads_back), expected);
    }
    // The same for a tree an edit gives.
    let p = |value: &str| Paragraph(vec![EventKind::Text(Text::from(value.to_owned()))]);
    let tight = |blocks: Vec<Block>| List(None, true, vec![(false, blocks)]);
    for (left, before) in [
        (tight(vec![Quote(vec![p("a")])]), "- > a\n    >"),
        (
            tight(vec![tight(vec![Quote(vec![tight(vec![p("a")])])])]),
            "- - > - a\n      >",
        ),
        (Footnote(vec![Quote(vec![p("a")])]), "[^1]: > a\n      >"),
        (
            List(
                None,
                true,
                vec![(false, vec![p("a")]), (false, vec![Quote(vec![p("x")])])],
            ),
            "- a\n  - > x\n    >",
        ),
    ] {
        build_list(&tight_before_q(vec![left, Separator, p("b")]), |document| {
            assert!(normalized_but_separators(&document), "{}", before);
            assert_eq!(reads_back(document), format!("- {before}\n  b\n- q\n"));
        });
    }
}

#[test]
fn a_link_reference_definition_ending_a_block_in_a_tight_item_is_continued_like_a_paragraph() {
    use Block::{Footnote, Leaf, List, Paragraph, Quote, Separator};
    let text = |value: &str| EventKind::Text(Text::from(value.to_owned()));
    let p = |value: &str| Paragraph(vec![text(value)]);
    let tight = |blocks: Vec<Block>| List(None, true, vec![(false, blocks)]);
    let definition = || {
        Leaf(EventKind::Definition {
            label: Text::from("d".to_owned()),
            destination: Text::from("u".to_owned()),
            title: None,
        })
    };
    // A line after a link reference definition continues it lazily like a paragraph: as its title, `- - [d]: u\n  "t"` reads back with the paragraph gone, and as a paragraph in the nested item, `- - [d]: u\n  p` moves `p` into it. So a paragraph after a list or footnote definition ending in a definition makes the list loose, and one after a block quote ending in a definition is written after a line of `>`.
    for (block, expected) in [
        (
            tight(vec![tight(vec![definition()]), Separator, p("p")]),
            "- - [d]: u\n\n  p\n",
        ),
        (
            tight(vec![tight(vec![definition()]), Separator, p("\"t\"")]),
            "- - [d]: u\n\n  \"t\"\n",
        ),
        (
            tight(vec![Footnote(vec![definition()]), Separator, p("p")]),
            "- [^1]: [d]: u\n\n  p\n",
        ),
        (
            tight(vec![
                Quote(vec![tight(vec![definition()])]),
                Separator,
                p("p"),
            ]),
            "- > - [d]: u\n  >\n  p\n",
        ),
        (
            tight(vec![Quote(vec![definition()]), Separator, p("p")]),
            "- > [d]: u\n  >\n  p\n",
        ),
        (
            tight(vec![Quote(vec![definition()]), Separator, p("\"t\"")]),
            "- > [d]: u\n  >\n  \"t\"\n",
        ),
    ] {
        assert_eq!(build_list(&block, reads_back), expected);
    }
    for source in ["- > [d]: u\n  >\n  p\n", "- - [d]: u\n\n  p\n"] {
        let document = Document::parse(source, &ParseOptions::default()).unwrap();
        assert!(unchanged_by_normalize(&document), "{:?}", source);
        assert_eq!(edit(document, reads_back), source);
    }
}

/// The blocks before a block in a tight item for the tests of #168, each with how it is written there.
fn blocks_before() -> Vec<(Block, &'static str)> {
    use Block::{Footnote, List, Paragraph};
    let p = || Paragraph(vec![EventKind::Text(Text::from("a".to_owned()))]);
    let tight = |blocks: Vec<Block>| List(None, true, vec![(false, blocks)]);
    vec![
        (p(), "a"),
        (tight(vec![p()]), "- a"),
        (tight(vec![definition_block()]), "- [d]: u"),
        (Footnote(vec![p()]), "[^1]: a"),
    ]
}

/// Block quotes that end in a list or footnote definition that ends in a paragraph, each with how it
/// is written in an item. A line of `>` alone after one ends that paragraph, and is a blank line in
/// the list or definition, which makes no list outside the quote loose (#421).
fn quotes_ending_in_paragraphs() -> Vec<(Block, &'static str)> {
    use Block::{Footnote, List, Paragraph, Quote};
    let p = || Paragraph(vec![EventKind::Text(Text::from("a".to_owned()))]);
    let tight = |blocks: Vec<Block>| List(None, true, vec![(false, blocks)]);
    vec![
        (Quote(vec![tight(vec![p()])]), "> - a"),
        (Quote(vec![Footnote(vec![p()])]), "> [^1]: a"),
    ]
}

fn definition_block() -> Block {
    Block::Leaf(EventKind::Definition {
        label: Text::from("d".to_owned()),
        destination: Text::from("u".to_owned()),
        title: None,
    })
}

/// A tight list of an item of `blocks` and an item `q`.
fn tight_before_q(blocks: Vec<Block>) -> Block {
    let q = Block::Paragraph(vec![EventKind::Text(Text::from("q".to_owned()))]);
    Block::List(None, true, vec![(false, blocks), (false, vec![q])])
}

#[test]
fn tables_definitions_and_setext_headings_that_need_a_blank_line_in_a_tight_item_make_the_list_loose(
) {
    use Block::{Heading, Leaf, Paragraph, Quote, Separator, Table};
    let text = |value: &str| EventKind::Text(Text::from(value.to_owned()));
    // Only a setext heading can hold a hard break.
    let setext_only = || Heading(vec![text("x"), EventKind::HardBreak, text("y")]);
    let gfm = ParseOptions::gfm();
    // A definition or setext heading cannot interrupt a paragraph, and after a nested list or footnote definition that ends in one, through a block quote around it, a table, definition or setext heading would continue it lazily, as a paragraph would (#154). Without a blank line, which makes the item read back spread, each would read back as part of that paragraph, so the serializer writes one, and normalizing makes the list loose, as it does for a paragraph there, whatever the serializer's options (#168). The rule leads each item, so that one of only a footnote definition and a definition renders the same once read back.
    let afters = || {
        vec![
            (
                Leaf(EventKind::Definition {
                    label: Text::from("e".to_owned()),
                    destination: Text::from("u".to_owned()),
                    title: None,
                }),
                "[e]: u",
            ),
            (setext_only(), "x\\\n  y\n  ="),
            (Table, "| x |\n  | --- |"),
        ]
    };
    for (left, (_, before)) in blocks_before().into_iter().enumerate() {
        // A table interrupts a paragraph.
        for (right, (_, after)) in afters().into_iter().enumerate() {
            if left == 0 && right == 2 {
                continue;
            }
            let block = || {
                let left = blocks_before().swap_remove(left).0;
                let right = afters().swap_remove(right).0;
                tight_before_q(vec![Leaf(EventKind::Rule), left, Separator, right])
            };
            assert!(
                !build_list(&block(), |editor| unchanged_by_normalize(&editor)),
                "{} {}",
                before,
                after
            );
            let document = build_list(&block(), normalize_and_commit);
            assert!(!tight_of_first_list(&document));
            assert_eq!(
                edit(document, |editor| reads_back_with(
                    editor,
                    &gfm,
                    &base_markdown::MarkdownOptions::default()
                )),
                format!("- ***\n\n  {}\n\n  {}\n\n- q\n", before, after)
            );
        }
    }
    // These can be written on the next line, so the list stays tight: a block after a list that ends in a heading, which no line continues (#157), a table after a paragraph, which it interrupts, and blocks after a block quote that ends in a paragraph, after a line of `>`, or after a definition.
    let h = || Heading(vec![text("h")]);
    for (blocks, expected) in [
        (
            vec![tight_list_of(h()), Separator, Paragraph(vec![text("b")])],
            "- - # h\n  b\n- q\n",
        ),
        (
            vec![tight_list_of(h()), Table],
            "- - # h\n  | x |\n  | --- |\n- q\n",
        ),
        (
            vec![tight_list_of(h()), definition_block()],
            "- - # h\n  [d]: u\n- q\n",
        ),
        (
            vec![Paragraph(vec![text("a")]), Table],
            "- a\n  | x |\n  | --- |\n- q\n",
        ),
        (
            vec![Quote(vec![Paragraph(vec![text("a")])]), Table],
            "- > a\n  >\n  | x |\n  | --- |\n- q\n",
        ),
        (
            vec![Quote(vec![Paragraph(vec![text("a")])]), setext_only()],
            "- > a\n  >\n  x\\\n  y\n  =\n- q\n",
        ),
        (
            vec![definition_block(), setext_only()],
            "- [d]: u\n  x\\\n  y\n  =\n- q\n",
        ),
    ] {
        build_list(&tight_before_q(blocks), |document| {
            assert!(normalized_but_separators(&document), "{:?}", expected);
            assert!(tight_of_first_list(&document));
            assert_eq!(
                reads_back_with(document, &gfm, &base_markdown::MarkdownOptions::default()),
                expected
            );
        });
    }
    // After a block quote that ends in a list or footnote definition, they are written after a
    // line of `>` too (#421).
    for (left, (_, before)) in quotes_ending_in_paragraphs().into_iter().enumerate() {
        for (right, (_, after)) in afters().into_iter().enumerate() {
            build_list(
                &tight_before_q(vec![
                    quotes_ending_in_paragraphs().swap_remove(left).0,
                    Separator,
                    afters().swap_remove(right).0,
                ]),
                |document| {
                    assert!(unchanged_by_normalize(&document), "{} {}", before, after);
                    assert!(tight_of_first_list(&document));
                    assert_eq!(
                        reads_back_with(document, &gfm, &base_markdown::MarkdownOptions::default()),
                        format!("- {}\n  >\n  {}\n- q\n", before, after)
                    );
                },
            );
        }
    }
    let source = "- a\n  - # h\n  b\n- c\n";
    let document = Document::parse(source, &ParseOptions::default()).unwrap();
    assert!(unchanged_by_normalize(&document));
    assert_eq!(edit(document, reads_back), source);
}

/// An HTML block of kind 7 cannot interrupt a paragraph, so after a nested list or footnote
/// definition that ends in one, it would continue it lazily and read back as inline HTML in it,
/// as cmark reads it (#420). The serializer writes a blank line before it, and normalizing makes
/// the list loose, as for a paragraph there. After a block quote that ends in a paragraph it is
/// written after a line of `>`, and after a list that ends in a heading on the next line, so the
/// list stays tight.
#[test]
fn complete_html_that_would_continue_a_paragraph_lazily_makes_a_tight_list_loose() {
    use Block::{Heading, Leaf, Paragraph, Quote, Separator};
    let html = || {
        Leaf(EventKind::Html {
            value: Text::from("<x>".to_owned()),
            block: true,
        })
    };
    for (left, (_, before)) in blocks_before().into_iter().enumerate() {
        let block = || {
            let left = blocks_before().swap_remove(left).0;
            tight_before_q(vec![Leaf(EventKind::Rule), left, Separator, html()])
        };
        assert!(
            !build_list(&block(), |editor| unchanged_by_normalize(&editor)),
            "{}",
            before
        );
        let document = build_list(&block(), normalize_and_commit);
        assert!(!tight_of_first_list(&document), "{}", before);
        assert_eq!(
            edit(document, reads_back),
            format!("- ***\n\n  {}\n\n  <x>\n\n- q\n", before)
        );
    }
    let text = |value: &str| EventKind::Text(Text::from(value.to_owned()));
    for (blocks, expected) in [
        (
            vec![Quote(vec![Paragraph(vec![text("a")])]), Separator, html()],
            "- > a\n  >\n  <x>\n- q\n",
        ),
        (
            vec![tight_list_of(Heading(vec![text("h")])), Separator, html()],
            "- - # h\n  <x>\n- q\n",
        ),
    ] {
        build_list(&tight_before_q(blocks), |document| {
            assert!(unchanged_by_normalize(&document), "{:?}", expected);
            assert_eq!(reads_back(document), expected);
        });
    }
}

fn tight_list_of(block: Block) -> Block {
    Block::List(None, true, vec![(false, vec![block])])
}

#[test]
fn a_heading_is_written_atx_where_a_setext_heading_would_need_a_blank_line_in_a_tight_item() {
    use Block::{Heading, Paragraph, Quote, Separator};
    let x = || EventKind::Text(Text::from("x\ny".to_owned()));
    // A heading of level 1 or 2 with a line ending in text is written setext, which writes it as it is, but a setext heading after a block it would continue needs a blank line, which would make the list read back loose and the output change on the next write (#184). An ATX heading interrupts a paragraph and ends the containers around it, and holds a line ending in text written as `&#xA;`, so there the heading is written ATX, and the list stays tight, decided by the maintainer on 2026-12-31. After a line of `>` here a setext heading needs no blank line, so it is written setext.
    for (left, (_, before)) in blocks_before().into_iter().enumerate() {
        let block = || {
            tight_before_q(vec![
                blocks_before().swap_remove(left).0,
                Separator,
                Heading(vec![x()]),
            ])
        };
        build_list(&block(), |document| {
            assert!(normalized_but_separators(&document), "{}", before);
            assert_eq!(
                reads_back_with(
                    document,
                    &ParseOptions::gfm(),
                    &base_markdown::MarkdownOptions::default()
                ),
                format!("- {}\n  # x&#xA;y\n- q\n", before)
            );
        });
    }
    build_list(
        &tight_before_q(vec![
            Quote(vec![Paragraph(vec![EventKind::Text(Text::from(
                "a".to_owned(),
            ))])]),
            Heading(vec![x()]),
        ]),
        |document| {
            assert_eq!(reads_back(document), "- > a\n  >\n  x\n  y\n  =\n- q\n");
        },
    );
    // So does one after a block quote that ends in a list or footnote definition (#421).
    for (quote, before) in quotes_ending_in_paragraphs() {
        build_list(
            &tight_before_q(vec![quote, Separator, Heading(vec![x()])]),
            |document| {
                assert!(unchanged_by_normalize(&document), "{}", before);
                assert_eq!(
                    reads_back(document),
                    format!("- {}\n  >\n  x\n  y\n  =\n- q\n", before)
                );
            },
        );
    }
    // A line ending in inline HTML cannot be written as `&#xA;`, so such a heading stays setext, and normalizing makes the list loose.
    build_list(
        &tight_before_q(vec![
            Paragraph(vec![EventKind::Text(Text::from("a".to_owned()))]),
            Heading(vec![
                x(),
                EventKind::Html {
                    value: Text::from("<a\nb>".to_owned()),
                    block: false,
                },
            ]),
        ]),
        |document| {
            assert_eq!(
                reads_back(document),
                "- a\n\n  x\n  y<a\n  b>\n  ==\n\n- q\n"
            );
        },
    );
    // A parsed ATX heading holds a line ending only from a character reference, which is written as `&#xA;` where a setext heading would need a blank line, so the list stays tight. It was written setext after a blank line, which read back loose and was written differently the next time.
    for (source, expected) in [
        ("- a\n  # x&#10;y\n- q\n", "- a\n  # x&#xA;y\n- q\n"),
        ("- - a\n  # x&#10;y\n- q\n", "- - a\n  # x&#xA;y\n- q\n"),
        (
            "- a\n  # ![x&#10;y](u)\n- q\n",
            "- a\n  # ![x&#xA;y](u)\n- q\n",
        ),
    ] {
        let document = edit(
            Document::parse(source, &ParseOptions::default()).unwrap(),
            normalize_and_commit,
        );
        assert!(tight_of_first_list(&document), "{:?}", source);
        assert_eq!(edit(document, reads_back), expected);
    }
    // After a block quote, a line of `>` alone ends what a setext heading would continue, so it is
    // written there, and the list stays tight, also where the quote ends in a list (#421).
    for (source, expected) in [
        (
            "- > a\n  >\n  x\n  y\n  =\n- q\n",
            "- > a\n  >\n  x\n  y\n  =\n- q\n",
        ),
        (
            "- > - a\n  >\n  x\n  y\n  =\n- q\n",
            "- > - a\n  >\n  x\n  y\n  =\n- q\n",
        ),
        // A parsed ATX heading with a line ending is written setext where that fits.
        (
            "- > a\n  # x&#10;y\n- q\n",
            "- > a\n  >\n  x\n  y\n  =\n- q\n",
        ),
    ] {
        let document = edit(
            Document::parse(source, &ParseOptions::default()).unwrap(),
            normalize_and_commit,
        );
        assert!(tight_of_first_list(&document), "{:?}", source);
        assert_eq!(edit(document, reads_back), expected);
    }
    let document = Document::parse("# x&#10;y\n", &ParseOptions::default()).unwrap();
    assert_eq!(edit(document, reads_back), "x\ny\n=\n");
}

fn code_block(value: &str) -> EventKind<'static> {
    EventKind::CodeBlock {
        value: Text::from(value.to_owned()),
        info: None,
        fence: None,
        unclosed: false,
    }
}

fn code_block_value<S: AsRef<str>>(
    document: &Document<S>,
    node: NodeRef<'_, Committed, S>,
) -> String {
    let EventKind::CodeBlock { value, .. } = node.kind() else {
        unreachable!("the node is a code block");
    };
    value.resolve(document.source()).unwrap().to_owned()
}

#[test]
fn canonical_ignores_a_missing_final_line_ending_only_on_the_last_node() {
    let parse = ParseOptions::default();
    // The tree is built by edits in a session, and rebuilt by `as_built`, as the commit would
    // normalize it.
    let build = |value: &str, after: bool| {
        Document::parse(String::new(), &parse).unwrap().edit(
            MarkdownOptions::default(),
            |mut editor| {
                let root = editor.view().root().id();
                editor.append_child(root, code_block(value)).unwrap();
                if after {
                    let paragraph = editor
                        .append_child(root, EventKind::Start(Tag::Paragraph))
                        .unwrap();
                    editor
                        .append_child(paragraph, EventKind::Text(Text::Literal("x")))
                        .unwrap();
                }
                support::fixture::canonical_of_view(editor.view())
            },
        )
    };
    assert_eq!(build("a", false), build("a\n", false));
    assert_ne!(build("a", true), build("a\n", true));
}

#[test]
fn code_block_values_get_the_line_endings_the_parser_stores() {
    let parse = ParseOptions::default();
    let options = base_markdown::MarkdownOptions::default();
    // The value, then what it normalizes to before another block, and as the last node of the document. A closed fence stores its last line with a line ending.
    let values = [
        ("a", "a\n", "a"),
        ("\na", "\na\n", "\na"),
        (" ", " \n", " "),
        ("```", "```\n", "```"),
        ("a\nb", "a\nb\n", "a\nb"),
        // An empty value is written as a fence with no lines, and one blank line as a fence with one.
        ("", "", ""),
        ("\n", "\n", "\n"),
        ("a\n", "a\n", "a\n"),
    ];
    for (value, before, last) in values {
        // The trees are built by edits in a session, and rebuilt by `as_built`, as the commit
        // would normalize them. The code block is the first block of each.
        let document = Document::parse(String::new(), &parse).unwrap();
        document.edit(MarkdownOptions::default(), |mut editor| {
            let root = editor.view().root().id();
            editor.append_child(root, code_block(value)).unwrap();
            editor
                .append_child(root, EventKind::Start(Tag::Paragraph))
                .unwrap();
            // The paragraph is empty, so normalizing removes it, and the block is then the last
            // node.
            let at_end = as_built(editor.view(), normalize_and_commit);
            let paragraph = editor.view().children(root).nth(1).unwrap();
            editor
                .append_child(paragraph, EventKind::Text(Text::Literal("x")))
                .unwrap();
            as_built(editor.view(), |document| {
                assert_eq!(
                    normalized_but_separators(&document),
                    value == before,
                    "{value:?}"
                );
                as_built(document.view(), |copy| {
                    reads_back_with(copy, &parse, &options)
                });
                let document = normalize_and_commit(document);
                let code = document.root().first_child().unwrap();
                assert_eq!(code_block_value(&document, code), before, "{value:?}");
            });
            let code = at_end.root().first_child().unwrap();
            assert_eq!(code_block_value(&at_end, code), last, "{value:?} last");
            assert!(unchanged_by_normalize(&at_end));
        });
    }
    // The parser stores every line ending as LF, and NUL as U+FFFD, so a value with a CR or NUL is rejected rather than rewritten (#257).
    for value in ["\r", "\r\n", "a\rb\n", "a\0\n"] {
        Document::parse(String::new(), &parse).unwrap().edit(
            MarkdownOptions::default(),
            |mut editor| {
                let root = editor.view().root().id();
                assert!(
                    matches!(
                        editor.append_child(root, code_block(value)),
                        Err(StreamError::InvalidValue)
                    ),
                    "{:?}",
                    value
                );
            },
        );
    }
}

#[test]
fn code_blocks_that_end_a_parsed_document_keep_their_values() {
    let parse = ParseOptions::default();
    // An unclosed fence or indented code at the end of the source stores its last line without a line ending.
    for source in [
        "```\na",
        "    a",
        "- ```\n  a",
        "> - ```\n>   a",
        "[^a]: x\n\n        b",
        "```\r\na\r\n```\r\n\r\n    b\r\n",
        "```\n```",
        "```\n\n```",
        "```",
    ] {
        let document = Document::parse(source, &parse).unwrap();
        let normalized = edit(document.clone(), normalize_and_commit);
        assert!(unchanged_by_normalize(&normalized));
        // The values of the code blocks, in document order.
        let values = |document: &Document<&str>| {
            document
                .root()
                .descendants()
                .filter(|node| matches!(node.kind(), EventKind::CodeBlock { .. }))
                .map(|node| code_block_value(document, node))
                .collect::<Vec<_>>()
        };
        assert_eq!(values(&normalized), values(&document), "{source:?}");
    }
    // Only the last node of the document keeps a value without a final line ending: a block before it, nested too, gets one.
    // The code is the last node of the list, the first block.
    let value = |document: &Document<&str>| {
        let list = document.root().first_child().unwrap();
        code_block_value(document, list.descendants().last().unwrap())
    };
    let document = Document::parse("- ```\n  a", &ParseOptions::default()).unwrap();
    let document = edit(document, normalize_and_commit);
    assert_eq!(value(&document), "a");
    // The block is appended in a session, in which normalizing meets it.
    let document = edit(document, |mut editor| {
        let root = editor.root_id();
        editor.append_child(root, code_block("c")).unwrap();
        assert!(!normalize_unchanged(&mut editor));
        commit_unchanged(editor)
    });
    assert_eq!(value(&document), "a\n");
}

fn unclosed<B, S: AsRef<str>>(node: NodeRef<'_, B, S>) -> bool {
    matches!(node.kind(), EventKind::CodeBlock { unclosed: true, .. })
}

/// An unclosed fence runs to the end of its container, so the parser gives no block or separator
/// after one, and the renderer ends it with a line ending in place of the separator after a closed
/// one. Where an edit puts a block after one, normalizing closes it, as the writer writes it, so it
/// renders as it reads back, without a blank line more before the block (#478).
#[test]
fn an_unclosed_fence_with_a_block_after_it_is_closed() {
    let parse = ParseOptions::default();
    // The source, and how deep the container of its code is.
    for (source, depth) in [
        ("```\nx", 0),
        ("```\nx\n", 0),
        ("```", 0),
        ("~~~\nx", 0),
        ("- ```\n  x", 2),
        ("> ```\n> x", 1),
        ("[^1]: ```\n    x", 1),
    ] {
        let document = Document::parse(source, &parse).unwrap();
        // The container of the code, `depth` first children below `root`, and the code, its
        // first child.
        fn container_and_code<B, S: AsRef<str>>(
            root: NodeRef<'_, B, S>,
            depth: usize,
        ) -> (NodeRef<'_, B, S>, NodeRef<'_, B, S>) {
            let mut parent = root;
            for _ in 0..depth {
                parent = parent.first_child().unwrap();
            }
            (parent, parent.first_child().unwrap())
        }
        let (_, code) = container_and_code(document.root(), depth);
        assert!(unclosed(code), "{:?}", source);
        // The block is appended in a session, in which normalizing meets it; `reads_back`
        // normalizes the normalized tree again.
        edit(document, |mut editor| {
            let (parent, code) = container_and_code(editor.view().root(), depth);
            let (parent, code) = (parent.id(), code.id());
            let paragraph = editor
                .append_child(parent, EventKind::Start(Tag::Paragraph))
                .unwrap();
            editor
                .append_child(paragraph, EventKind::Text(Text::Literal("z")))
                .unwrap();
            assert!(!normalize_unchanged(&mut editor), "{:?}", source);
            let normalized = editor.view();
            assert!(!unclosed(normalized.node(code).unwrap()), "{:?}", source);
            assert!(
                !rendered(&normalized).contains("</pre>\n\n"),
                "{:?}",
                source
            );
            edit(commit_unchanged(editor), reads_back);
        });
    }
    // A separator after it is as foreign to the parser: here the fence is moved out of its item
    // before the separator after the list, and the block after that is detached.
    let document = Document::parse("- ```\n  x\n\nb\n", &parse).unwrap();
    let document = edit(document, |mut editor| {
        let root = editor.root_id();
        let children: Vec<NodeId> = editor.children(root).collect();
        let code = editor.descendants(children[0]).last().unwrap();
        editor.attach(root, code, Some(children[1])).unwrap();
        editor.detach(children[2]).unwrap();
        // The code's ID is the session's, so it is read once normalized, before the commit.
        editor.normalize();
        assert!(!unclosed(editor.view().node(code).unwrap()));
        commit_unchanged(editor)
    });
    assert!(unchanged_by_normalize(&document));
    assert_eq!(edit(document, reads_back), "-\n\n```\nx\n\n```\n");
    // Where the parser leaves one unclosed, nothing follows it in its container, and it stays so.
    for source in [
        "```\nx",
        "- ```\n  x\n- b\n",
        "> ```\n> x\n\nz\n",
        "```\n\n",
    ] {
        let document = Document::parse(source, &parse).unwrap();
        assert!(unchanged_by_normalize(&document), "{:?}", source);
        assert!(document.root().descendants().any(unclosed), "{:?}", source);
        let normalized = edit(document.clone(), normalize_and_commit);
        // Each source holds one code block, which is found again in the normalized document.
        let code = normalized
            .root()
            .descendants()
            .find(|node| matches!(node.kind(), EventKind::CodeBlock { .. }))
            .unwrap();
        assert!(unclosed(code), "{:?}", source);
    }
}

fn html_block(value: &'static str) -> Result<Event<'static>, StreamError> {
    event(
        EventKind::Html {
            value: Text::Literal(value),
            block: true,
        },
        0..0,
    )
}

#[test]
fn removes_html_that_cannot_be_written() {
    // Inline HTML without a value writes nothing, so it is removed and what was on either side meets: text joins, attention merges, and attention or a paragraph left empty is removed.
    assert_eq!(
        build(
            vec![html(""), text("a"), html(""), text("b"), html("")],
            normalizes_to
        ),
        r#"paragraph("ab")"#
    );
    assert_eq!(
        build(
            concat([
                emphasis(vec![text("a")]),
                vec![html("")],
                emphasis(vec![text("b")]),
                strong(vec![html("")]),
            ]),
            normalizes_to
        ),
        r#"paragraph(emphasis("ab"))"#
    );
    assert_eq!(
        build_blocks(
            concat([
                paragraph(vec![text("a")]),
                vec![separator()],
                paragraph(vec![html("")]),
                vec![separator()],
                heading(vec![html("")]),
            ]),
            normalizes_to
        ),
        r#"paragraph("a") separator heading()"#
    );
    // A reference after inline HTML without a value is the first thing written in its paragraph, so it is escaped as one, and does not read back as a definition (#146).
    // The edits are made in a session, in which normalizing meets them; `reads_back` normalizes
    // the normalized tree again.
    let document =
        Document::parse("[r]\n\n[r]: /u\n".to_owned(), &ParseOptions::default()).unwrap();
    edit(document, |mut editor| {
        let first = editor.children(editor.root_id()).next().unwrap();
        let reference = editor.children(first).next();
        let empty = editor
            .append_child(
                first,
                EventKind::Html {
                    value: Text::Literal(""),
                    block: false,
                },
            )
            .unwrap();
        editor.attach(first, empty, reference).unwrap();
        editor
            .append_child(first, EventKind::Text(Text::Literal(": /u")))
            .unwrap();
        assert!(!normalize_unchanged(&mut editor));
        assert_eq!(
            edit(commit_unchanged(editor), reads_back),
            "[r]\\: /u\n\n[r]: /u\n"
        );
    });
    // An HTML block is one HTML block construct, so one of only spaces, tabs and line endings, which would be written as blank lines, is rejected rather than removed (#257).
    for value in ["", "\n", " ", "\t", "\r\n", " \n\t\n", "x"] {
        let mut builder = DocumentBuilder::new();
        let events = concat([
            vec![start(Tag::Document {
                line_ending: None,
                frontmatter: None,
            })],
            vec![html_block(value)],
            vec![end(TagKind::Document)],
        ]);
        assert!(
            matches!(
                builder.consume(&mut events.into_iter(), usize::MAX),
                Err(StreamError::InvalidValue)
            ),
            "{:?}",
            value
        );
    }
    // HTML that can be written stays: an HTML block, and inline HTML with a value, which is one HTML construct (#193).
    let events = || {
        concat([
            vec![html_block("<div>"), separator(), html_block(" <b>")],
            vec![separator(), html_block("<!-- x -->")],
        ])
    };
    // Under `html_block_blank_lines`, as by default, a block of kind 6 or 7 continues over the
    // blank line before an HTML block of kind 6 or 7, so the parser never reads ` <b>` apart
    // from `<div>` before it: the tree has no spelling, and normalizing joins the two, as the
    // parser reads them, which renders as it did (`JoinHtmlBlocks`), decided by the maintainer on
    // 2026-12-30.
    build_blocks(events(), |mut document| {
        assert!(!normalize_unchanged(&mut document));
        assert_eq!(
            to_markdown(&commit_unchanged(document)).unwrap(),
            "<div>\n <b>\n\n<!-- x -->\n"
        );
    });
    // Built with the options, which the builder records, as setting them would.
    let options = ParseOptions {
        html_block_blank_lines: false,
        ..ParseOptions::default()
    };
    build_blocks_with(events(), options, |document| {
        assert!(unchanged_by_normalize(&document));
    });
    for blocks in [
        paragraph(vec![
            text("a"),
            html("<b>"),
            text("b"),
            html("<c\nd>"),
            text("c"),
        ]),
        paragraph(vec![text("a"), html("<b>")]),
    ] {
        build_blocks(blocks, |document| {
            assert!(unchanged_by_normalize(&document));
        });
    }
}

#[test]
fn removes_lists_without_items() {
    use Block::{List, Paragraph, Quote, Separator};
    let text = |value: &str| EventKind::Text(Text::from(value.to_owned()));
    let p = |value: &str| Paragraph(vec![text(value)]);
    let tight = |items: Vec<Vec<Block>>| {
        List(
            None,
            true,
            items.into_iter().map(|blocks| (false, blocks)).collect(),
        )
    };
    let empty = || List(None, true, vec![]);
    // A list without items is written as nothing, or as a lone `-` in an item, so it is removed, and the rules for what that leaves apply in turn: `- p\n  -` read back as a heading (#149).
    for (block, expected) in [
        (empty(), ""),
        (Quote(vec![empty()]), ">\n"),
        (
            Quote(vec![p("a"), Separator, empty(), Separator, p("b")]),
            "> a\n>\n> b\n",
        ),
        (tight(vec![vec![empty()]]), "-\n"),
        (
            tight(vec![vec![p("p"), tight(vec![vec![empty()]])]]),
            "- p\n",
        ),
        (
            tight(vec![vec![p("p"), tight(vec![vec![empty()], vec![p("a")]])]]),
            "- p\n  - a\n",
        ),
        (
            tight(vec![vec![
                p("p"),
                tight(vec![vec![p("q"), tight(vec![vec![empty()]])]]),
            ]]),
            "- p\n  - q\n",
        ),
        (tight(vec![vec![p("p"), Separator, empty()]]), "- p\n"),
        // Blocks that meet where it was and can be written apart only with a blank line make the list loose.
        (tight(vec![vec![p("a"), empty(), p("b")]]), "- a\n\n  b\n"),
        (
            tight(vec![vec![
                Quote(vec![p("a")]),
                empty(),
                Quote(vec![p("b")]),
            ]]),
            "- > a\n\n  > b\n",
        ),
        // A loose list whose only item is left with one block is made tight.
        (
            List(None, false, vec![(true, vec![p("a"), Separator, empty()])]),
            "- a\n",
        ),
        (
            List(None, false, vec![(true, vec![empty(), Separator, p("a")])]),
            "- a\n",
        ),
    ] {
        build_list(&block, |document| {
            assert!(!unchanged_by_normalize(&document), "{:?}", expected);
            assert_eq!(reads_back(document), expected);
        });
    }
    // A detached list without items is left as it is, not removed: it is detached and normalized
    // in a session, whose view shows it until the commit leaves it behind.
    build_list(&tight(vec![vec![p("p")]]), |mut editor| {
        let root = editor.root_id();
        let detached = editor
            .append_child(
                root,
                EventKind::Start(Tag::List {
                    start: None,
                    tight: true,
                }),
            )
            .unwrap();
        editor.detach(detached).unwrap();
        editor.normalize();
        assert!(normalize_unchanged(&mut editor));
        assert!(editor
            .view()
            .node(detached)
            .unwrap()
            .first_child()
            .is_none());
    });
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn removing_unwritable_html_and_lists_is_linear() {
    // Each is removed with one separator in one pass over its parent's children, and inline HTML in the pass over its paragraph's.
    assert_linear("unwritable blocks", 1 << 10, |size| {
        let mut events = Vec::new();
        for _ in 0..size / 4 {
            events.extend(attention(
                Tag::List {
                    start: None,
                    tight: true,
                },
                TagKind::List,
                vec![],
            ));
            events.push(separator());
            events.extend(paragraph(vec![html(""), text("a"), html("")]));
        }
        // The session is opened and committed outside the timed parts, as the tree is built.
        build_blocks(events, |mut editor| {
            let normalizing = timed(|| editor.normalize());
            let document = commit_unchanged(editor);
            let elapsed = normalizing
                + timed(|| {
                    assert!(unchanged_by_normalize(&document));
                    to_markdown(&document).unwrap();
                });
            // The paragraphs left, with a separator between each two.
            assert_eq!(document.root().children().count(), size / 2 - 1);
            elapsed
        })
    });
}

#[test]
fn shapes_tables_as_the_parser_does() {
    use base_markdown::AlignKind::{Center, Left, None as Plain, Right};
    use TagKind::{TableBody as Body, TableHead as Head};
    // A parsed table is shaped already, with its rows as written.
    let parsed = Document::parse(
        "| a | b |\n| :- | -: |\n| c |\n| d | e | f |\n|\n",
        &ParseOptions::gfm(),
    )
    .unwrap();
    assert!(unchanged_by_normalize(&parsed));
    for (alignments, table, expected) in [
        // Rows keep the cells they have, and one without a cell gets an empty one, which renders
        // as it did.
        (
            &[Left][..],
            vec![
                (Head, vec![vec!["a"]]),
                (Body, vec![vec!["b", "c"], vec![]]),
            ],
            "| a |\n| :--- |\n| b | c |\n|  |\n",
        ),
        // The head defines the columns: alignments after its last cell go, and its cells after
        // the last alignment get none.
        (
            &[Center, Plain, Right],
            vec![(Head, vec![vec!["a"]]), (Body, vec![vec!["c", "d"]])],
            "| a |\n| :---: |\n| c | d |\n",
        ),
        (
            &[Left],
            vec![(Head, vec![vec!["a", "b"]])],
            "| a | b |\n| :--- | --- |\n",
        ),
        (&[], vec![(Head, vec![vec!["a"]])], "| a |\n| --- |\n"),
        (
            &[],
            vec![(Head, vec![vec![]]), (Body, vec![vec!["a"]])],
            "|  |\n| --- |\n| a |\n",
        ),
        // A head of two rows keeps the first, and the second starts the body.
        (
            &[Plain],
            vec![(Head, vec![vec!["a"], vec!["b"]]), (Body, vec![vec!["c"]])],
            "| a |\n| --- |\n| b |\n| c |\n",
        ),
        // A body before the head, several bodies and empty parts: rows are taken in order.
        (
            &[Plain],
            vec![
                (Body, vec![vec!["a"]]),
                (Head, vec![]),
                (Head, vec![vec!["b"]]),
                (Body, vec![]),
                (Body, vec![vec!["c"]]),
            ],
            "| a |\n| --- |\n| b |\n| c |\n",
        ),
        // A head of two rows without a body, and two heads: a body is made for the rest.
        (
            &[Plain],
            vec![(Head, vec![vec!["a"], vec!["b"]])],
            "| a |\n| --- |\n| b |\n",
        ),
        (
            &[Plain],
            vec![(Head, vec![vec!["a"]]), (Head, vec![vec!["b"]])],
            "| a |\n| --- |\n| b |\n",
        ),
        // A body alone becomes the head.
        (&[Plain], vec![(Body, vec![vec!["a"]])], "| a |\n| --- |\n"),
        // A head without a body loses an empty body.
        (
            &[Plain],
            vec![(Head, vec![vec!["a"]]), (Body, vec![])],
            "| a |\n| --- |\n",
        ),
        // A table without a row cannot be written, so it is removed, and one whose rows hold no
        // cells gets a cell in each, which it renders with.
        (&[Plain], vec![], ""),
        (
            &[Plain],
            vec![(Head, vec![vec![]]), (Body, vec![vec![], vec![]])],
            "|  |\n| --- |\n|  |\n|  |\n",
        ),
    ] {
        shaped_table(alignments, table, |document| {
            assert!(!unchanged_by_normalize(&document), "{:?}", expected);
            assert_eq!(reads_back(document), expected);
        });
    }
}

/// A definition whose label would read as a footnote definition's is written as a continuation
/// line of the definition before it, with no blank line between them, so a loose list whose only
/// item holds them and nothing else is made tight, as it reads back (#281).
#[test]
fn a_caret_definition_continuing_another_counts_as_part_of_it_for_tightness() {
    let options = base_markdown::MarkdownOptions::default();
    // The list is loosened in a session, in which normalizing then meets it; `reads_back_with`
    // normalizes the normalized tree again.
    let loosened = |source: &str, parse: &ParseOptions| {
        let document = Document::parse(source.to_owned(), parse).unwrap();
        edit(document, |mut editor| {
            let list = editor.children(editor.root_id()).next().unwrap();
            let &EventKind::Start(Tag::List { start, .. }) = editor.node(list).unwrap().kind()
            else {
                unreachable!("the first block is a list")
            };
            editor
                .set_kind(
                    list,
                    EventKind::Start(Tag::List {
                        start,
                        tight: false,
                    }),
                )
                .unwrap();
            // Whether normalizing changed the tree, and whether its list is then tight.
            let unchanged = normalize_unchanged(&mut editor);
            let tight = tight_of_first_list(&editor.view());
            (unchanged, tight, commit_unchanged(editor))
        })
    };
    for (source, tight, written) in [
        (
            "- [a]: /u\n      [^b]: #\n",
            true,
            "- [a]: /u\n      [^b]: #\n",
        ),
        (
            "1. [a]: /u\n       [^b]: #\n",
            true,
            "1. [a]: /u\n       [^b]: #\n",
        ),
        (
            "- [a]: /u\n      [^b]: #\n      [^c]: #\n",
            true,
            "- [a]: /u\n      [^b]: #\n      [^c]: #\n",
        ),
        (
            "- [a]: /u\n      [^b]: #\n\n  p\n",
            false,
            "- [a]: /u\n      [^b]: #\n\n  p\n",
        ),
    ] {
        let (unchanged, loosened_tight, document) = loosened(source, &ParseOptions::default());
        assert_eq!(unchanged, !tight, "{:?}", source);
        assert_eq!(loosened_tight, tight, "{:?}", source);
        assert_eq!(
            edit(document, |editor| reads_back_with(
                editor,
                &ParseOptions::default(),
                &options
            )),
            written
        );
    }
    // Without footnotes, `[^b]` is an ordinary definition, written on a line of its own.
    let parse = ParseOptions {
        footnote: false,
        ..ParseOptions::default()
    };
    let (unchanged, _, document) = loosened("- [a]: /u\n  [^b]: #\n", &parse);
    assert!(!unchanged);
    assert_eq!(
        edit(document, |editor| reads_back_with(editor, &parse, &options)),
        "- [a]: /u\n  [^b]: #\n"
    );
}

/// The names of the children of `parent`, a separator as `Sep`.
fn child_names<B, S: AsRef<str>>(parent: NodeRef<'_, B, S>) -> Vec<String> {
    parent
        .children()
        .map(|child| {
            let kind = format!("{:?}", child.kind());
            if kind.starts_with("Separator") {
                return "Sep".to_owned();
            }
            let name = kind.trim_start_matches("Start(");
            name[..name
                .find(|c: char| !c.is_alphanumeric())
                .unwrap_or(name.len())]
                .to_owned()
        })
        .collect()
}

/// Every place before, between and after the blocks of a container gets as many separators as
/// the parser puts there, whatever an edit left: none before the first block (#231), one
/// between two blocks the parser parts (#149, #283), none between others or after the last
/// block of a container (#216), and at most one at the end of the document. The HTML then
/// gains or loses the line endings they render, and is what the written output reads back as.
#[test]
fn normalizing_gives_each_place_the_separators_the_parser_puts_there() {
    let line = || EventKind::Separator {
        value: Text::Literal("\n"),
        conditional: false,
    };
    let reads_back_as = |document: &Document<String>| {
        assert!(unchanged_by_normalize(document));
        let written = to_markdown(document).unwrap();
        let read = Document::parse(written.as_str(), &ParseOptions::default()).unwrap();
        assert_eq!(rendered(&read), rendered(document), "{written:?}");
        written
    };
    // Each edit is made in a session, whose view shows the tree as the edits left it, and in
    // which normalizing meets it.
    // #283: two separators after a detach become one.
    let document = Document::parse("- x\n\nb\n\nc\n".to_owned(), &ParseOptions::default()).unwrap();
    let document = edit(document, |mut editor| {
        let root = editor.root_id();
        let b = editor.children(root).nth(2).unwrap();
        editor.detach(b).unwrap();
        assert_eq!(
            child_names(editor.view().root()),
            ["List", "Sep", "Sep", "Paragraph", "Sep"]
        );
        assert!(!normalize_unchanged(&mut editor));
        commit_unchanged(editor)
    });
    assert_eq!(
        child_names(document.root()),
        ["List", "Sep", "Paragraph", "Sep"]
    );
    assert_eq!(rendered(&document), "<ul>\n<li>x</li>\n</ul>\n<p>c</p>");
    assert_eq!(reads_back_as(&document), "- x\n\nc\n");
    // #149: code then a paragraph appended in a tight item get the separator between them. The
    // renderer starts the paragraph on a line of its own with or without it (#449), so the HTML
    // stays as it was.
    let document =
        Document::parse("- ```\n  x\n  ```\n".to_owned(), &ParseOptions::default()).unwrap();
    let document = edit(document, |mut editor| {
        let item = editor.descendants(editor.root_id()).nth(2).unwrap();
        let paragraph = editor
            .append_child(item, EventKind::Start(Tag::Paragraph))
            .unwrap();
        editor
            .append_child(paragraph, EventKind::Text(Text::Literal("b")))
            .unwrap();
        assert_eq!(
            rendered(&editor.view()),
            "<ul>\n<li>\n<pre><code>x\n</code></pre>\nb</li>\n</ul>"
        );
        assert!(!normalize_unchanged(&mut editor));
        // The item's ID is the session's, so its children are read before the commit.
        assert_eq!(
            child_names(editor.view().node(item).unwrap()),
            ["CodeBlock", "Sep", "Paragraph"]
        );
        commit_unchanged(editor)
    });
    assert_eq!(
        rendered(&document),
        "<ul>\n<li>\n<pre><code>x\n</code></pre>\nb</li>\n</ul>"
    );
    assert_eq!(reads_back_as(&document), "- ```\n  x\n  ```\n  b\n");
    // #216: a separator appended at the end of an item goes.
    let document = Document::parse("- a\n- b\n".to_owned(), &ParseOptions::default()).unwrap();
    let document = edit(document, |mut editor| {
        let item = editor.descendants(editor.root_id()).nth(2).unwrap();
        editor.append_child(item, line()).unwrap();
        assert_eq!(
            rendered(&editor.view()),
            "<ul>\n<li>a\n</li>\n<li>b</li>\n</ul>"
        );
        editor.normalize();
        assert_eq!(
            child_names(editor.view().node(item).unwrap()),
            ["Paragraph"]
        );
        commit_unchanged(editor)
    });
    assert_eq!(reads_back_as(&document), "- a\n- b\n");
    // #231: a separator left first in the root goes.
    let document =
        Document::parse("```\nc\n```\n\nd\n".to_owned(), &ParseOptions::default()).unwrap();
    let document = edit(document, |mut editor| {
        let root = editor.root_id();
        let code = editor.children(root).next().unwrap();
        editor.detach(code).unwrap();
        editor.attach(root, code, None).unwrap();
        assert_eq!(
            child_names(editor.view().root()),
            ["Sep", "Paragraph", "Sep", "CodeBlock"]
        );
        assert!(rendered(&editor.view()).starts_with('\n'));
        normalize_and_commit(editor)
    });
    assert_eq!(
        child_names(document.root()),
        ["Paragraph", "Sep", "CodeBlock"]
    );
    assert_eq!(reads_back_as(&document), "d\n\n```\nc\n```\n");
    // Between blocks that the parser does not part, as after a definition or a tight paragraph,
    // and after the last block of a block quote, separators go; at the end of the document one
    // stays.
    let document = Document::parse(
        "[d]: /u\n\n> q\n\n- a\n  > b\n".to_owned(),
        &ParseOptions::default(),
    )
    .unwrap();
    let document = edit(document, |mut editor| {
        let root = editor.root_id();
        let quote = editor.children(root).nth(1).unwrap();
        let after_quote = editor.children(root).nth(2).unwrap();
        let list = editor.children(root).nth(3).unwrap();
        let item = editor.children(list).next().unwrap();
        let in_item = editor.children(item).nth(1);
        // The separator after the quote, moved before it.
        editor.attach(root, after_quote, Some(quote)).unwrap();
        editor.append_child(quote, line()).unwrap();
        let extra = editor.append_child(root, line()).unwrap();
        editor.detach(extra).unwrap();
        editor.attach(item, extra, in_item).unwrap();
        assert_eq!(
            child_names(editor.view().node(item).unwrap()),
            ["Paragraph", "Sep", "BlockQuote"]
        );
        editor.append_child(root, line()).unwrap();
        assert_eq!(
            child_names(editor.view().root()),
            ["Definition", "Sep", "BlockQuote", "List", "Sep", "Sep"]
        );
        // The quote's and the item's IDs are the session's, so they are read before the commit.
        editor.normalize();
        let view = editor.view();
        assert_eq!(
            child_names(view.root()),
            ["Definition", "BlockQuote", "Sep", "List", "Sep"]
        );
        assert_eq!(child_names(view.node(quote).unwrap()), ["Paragraph"]);
        assert_eq!(
            child_names(view.node(item).unwrap()),
            ["Paragraph", "BlockQuote"]
        );
        commit_unchanged(editor)
    });
    reads_back_as(&document);
    // A separator of another value or kind than the parser gives in its place takes the
    // parser's: a line ending between blocks, which renders one, and an empty conditional one
    // after a final definition, which a line ending there would add before the footnotes.
    let document = Document::parse("a\n\nb\n".to_owned(), &ParseOptions::default()).unwrap();
    let document = edit(document, |mut editor| {
        let root = editor.root_id();
        let between = editor.children(root).nth(1).unwrap();
        editor
            .set_kind(
                between,
                EventKind::Separator {
                    value: Text::Literal("\n\n\n"),
                    conditional: false,
                },
            )
            .unwrap();
        assert_eq!(rendered(&editor.view()), "<p>a</p>\n\n\n<p>b</p>");
        assert!(!normalize_unchanged(&mut editor));
        assert_eq!(*editor.view().node(between).unwrap().kind(), line());
        commit_unchanged(editor)
    });
    assert_eq!(reads_back_as(&document), "a\n\nb\n");
    let source = "a [^A]\n\n[^A]: x\n\n[r]: /r\n";
    let document = Document::parse(source.to_owned(), &ParseOptions::default()).unwrap();
    let document = edit(document, |mut editor| {
        let root = editor.root_id();
        let ends: Vec<NodeId> = editor
            .children(root)
            .filter(|&id| matches!(editor.node(id).unwrap().kind(), EventKind::Separator { .. }))
            .collect();
        for id in ends.into_iter().skip(1) {
            editor.detach(id).unwrap();
        }
        let last = editor.view().children(root).last().unwrap();
        if matches!(
            editor.view().node(last).unwrap().kind(),
            EventKind::Separator { .. }
        ) {
            editor.detach(last).unwrap();
        }
        editor.append_child(root, line()).unwrap();
        assert!(!normalize_unchanged(&mut editor));
        commit_unchanged(editor)
    });
    let last = document.root().children().last().unwrap();
    assert_eq!(
        *last.kind(),
        EventKind::Separator {
            value: Text::Literal(""),
            conditional: true,
        }
    );
    reads_back_as(&document);
    // A root emptied of its children keeps no separator, as the parser gives none for a document
    // of no blocks, so it takes phrasing; only frontmatter alone keeps a conditional one.
    let document = Document::parse("a\n".to_owned(), &ParseOptions::default()).unwrap();
    edit(document, |mut editor| {
        let root = editor.root_id();
        let paragraph = editor.children(root).next().unwrap();
        editor.detach(paragraph).unwrap();
        editor.normalize();
        assert_eq!(editor.view().children(root).count(), 0);
        editor
            .append_child(root, EventKind::Text(Text::Literal("t")))
            .unwrap();
    });
    // A parsed document keeps its separators, also where the parser's choice depends on the
    // source, at the end of the document and after a table in an item.
    for source in [
        "a",
        "a\n",
        "a\n\n\n",
        "- a\n\n  b\n",
        "---\nx\n---\n",
        "- | a |\n  | - |\n\n  b\n",
    ] {
        let parsed = Document::parse(source.to_owned(), &ParseOptions::gfm()).unwrap();
        let normalized = edit(parsed.clone(), normalize_and_commit);
        assert_eq!(rendered(&normalized), rendered(&parsed), "{source:?}");
        assert_eq!(
            child_names(normalized.root()),
            child_names(parsed.root()),
            "{source:?}"
        );
    }
}

/// An inline document is written as a paragraph's content, so its phrasing is normalized as a
/// paragraph's: hard breaks at the end are removed, a hard break at the start and line endings in
/// text stay, and inline code and HTML without a value are removed (#347). Each then reads back as
/// the content of a paragraph.
#[test]
fn an_inline_document_is_normalized_as_a_paragraph_is() {
    let soft = || EventKind::Text(Text::Literal("\n"));
    let text = |value: &'static str| EventKind::Text(Text::Literal(value));
    let code = || EventKind::Code {
        value: Text::Literal(""),
        language: None,
    };
    let html = || EventKind::Html {
        value: Text::Literal(""),
        block: false,
    };
    for (children, written) in [
        (vec![text("a"), EventKind::HardBreak], "a\n"),
        (vec![soft(), text("a")], "&#xA;a\n"),
        (vec![text("a"), soft()], "a&#xA;\n"),
        (
            vec![text("a"), soft(), EventKind::HardBreak, soft()],
            "a\n\\\n&#xA;\n",
        ),
        (vec![text("a"), code(), text("b")], "ab\n"),
        (vec![code(), text("a"), html()], "a\n"),
        (vec![EventKind::HardBreak, text("a")], "\\\na\n"),
        (vec![soft(), EventKind::HardBreak], "&#xA;\n"),
        (vec![EventKind::HardBreak], ""),
    ] {
        // The phrasing is appended in a session, in which normalizing meets it.
        let document = new_session(|mut editor| {
            let root = editor.view().root().id();
            for kind in &children {
                editor.append_child(root, kind.clone()).unwrap();
            }
            // Text beside text is joined, so only a hard break before text is kept as it is.
            let kept = children.first() == Some(&EventKind::HardBreak) && children.len() > 1;
            assert_eq!(normalize_unchanged(&mut editor), kept, "{children:?}");
            commit_unchanged(editor)
        });
        assert!(unchanged_by_normalize(&document), "{:?}", children);
        let output = to_markdown(&document).unwrap();
        assert_eq!(output, written, "{children:?}");
        let read = Document::parse(output.as_str(), &ParseOptions::default()).unwrap();
        let paragraph = read.root().first_child();
        let html = rendered(&read);
        if written.is_empty() {
            assert_eq!(paragraph, None);
        } else {
            // The paragraph's HTML holds the root's, a line ending that ends it too.
            assert_eq!(html, format!("<p>{}</p>", document.html()), "{children:?}");
        }
    }
}

/// Normalize the tree of `editor`'s session once, and assert that the result is normalized, that
/// normalizing it again changes nothing, and that it reads back. Returns the Markdown. The session
/// is normalized in, so that normalizing meets its tree as its edits left it.
fn normalizes_once<S: AsRef<str> + Clone>(editor: Editor<'_, S>) -> String {
    let document = normalize_and_commit(editor);
    assert!(
        unchanged_by_normalize(&document),
        "{:?}",
        support::fixture::to_markdown(&document)
    );
    let again = edit(document.clone(), normalize_and_commit);
    assert_eq!(canonical(&again), canonical(&document));
    assert_eq!(
        support::fixture::to_markdown(&again).unwrap(),
        support::fixture::to_markdown(&document).unwrap()
    );
    edit(document, reads_back)
}

// The children of `id` but separators.
fn flow_of<'id, T: Read<'id> + ?Sized>(document: &T, id: NodeId<'id>) -> Vec<NodeId<'id>> {
    document
        .children(id)
        .filter(|&id| {
            !matches!(
                document.node(id).unwrap().kind(),
                EventKind::Separator { .. }
            )
        })
        .collect()
}

/// An HTML block that a copy follows is closed, as the copy is a block after it (#467), so here the
/// join between the items shows the list loose, and the item, which records spread, is written with
/// a blank line between its blocks.
#[test]
fn an_html_block_before_a_copy_is_closed_whether_the_copy_stays() {
    let parse = |source: &str| Document::parse(source.to_owned(), &ParseOptions::gfm()).unwrap();
    let document = parse("[x]: /0\n\n- p\n\n  [x]: /2\n\n- <pre>\n");
    // The edits are made in a session, in which normalizing meets them.
    edit(document, |mut editor| {
        let list = flow_of(&editor, editor.root_id())[1];
        let item = flow_of(&editor, list)[0];
        let paragraph = flow_of(&editor, item)[0];
        let html = parse("<pre>\n\n-\n");
        editor
            .insert_from(
                item,
                None,
                html.root().children(),
                &base_markdown::InsertOptions::default(),
            )
            .unwrap();
        editor.detach(paragraph).unwrap();
        assert_eq!(
            normalizes_once(editor),
            "[x]: /0\n\n- <pre>\n\n  -\n  </pre>\n\n  [x]: /2\n\n- <pre>\n"
        );
    });
}

/// A table that ends an item or footnote definition gets the separator the parser puts after it
/// once an edit makes the list it ends in tight or loose: one only where a blank line follows it
/// in its container, before the next item of a loose list or a block after its list in a
/// container that writes one, and none where nothing follows it there (rules 8 and 11). Here
/// detaching the item `x` leaves a loose list of one item of one block, which is made tight.
#[test]
fn a_table_that_ends_an_item_gets_its_separator_when_its_list_changes() {
    for (source, written) in [
        // At the end of the document, and beside a list that nothing changes.
        (
            "- | a |\n  | - |\n\n- x\n\n***\n\n- | c |\n  | - |\n",
            "- | a |\n  | --- |\n\n***\n\n- | c |\n  | --- |\n",
        ),
        // Before the next item of a tight list, and of a loose one.
        (
            "- - | a |\n    | - |\n\n  - x\n- b\n",
            "- - | a |\n    | --- |\n- b\n",
        ),
        (
            "- - | a |\n    | - |\n\n  - x\n\n- b\n",
            "- - | a |\n    | --- |\n\n- b\n",
        ),
        // Before a paragraph after the list, in an item and in a footnote definition.
        (
            "- - | a |\n    | - |\n\n  - x\n\n  p\n",
            "- - | a |\n    | --- |\n\n  p\n",
        ),
        (
            "[^f]\n\n[^f]:\n    - | a |\n      | - |\n\n    - x\n\n    p\n",
            "[^f]\n\n[^f]: - | a |\n      | --- |\n\n    p\n",
        ),
        // At the end of a block quote, which ends the chain.
        (
            "> - | a |\n>   | - |\n>\n> - x\n",
            "> - | a |\n>   | --- |\n",
        ),
    ] {
        let document = Document::parse(source.to_owned(), &ParseOptions::gfm()).unwrap();
        // Detached in a session, in which normalizing meets the tree as the detach left it.
        edit(document, |mut editor| {
            let x = editor
                .descendants(editor.root_id())
                .find(|&id| {
                    matches!(
                        editor.node(id).unwrap().kind(),
                        EventKind::Start(Tag::Item { .. })
                    ) && editor.view().resolve().node(id).unwrap().text_content() == "x"
                })
                .unwrap();
            editor.detach(x).unwrap();
            assert_eq!(normalizes_once(editor), written, "{:?}", source);
        });
    }
}

/// Where normalizing makes a list tight or loose, a table that ends one of its items has a separator
/// after it exactly where it has one read back, so that the tree has the events it reads back with.
#[test]
fn a_table_that_ends_an_item_has_the_separator_it_reads_back_with() {
    let separated = |document: &Document<String>| -> Vec<bool> {
        document
            .root()
            .descendants()
            .filter(|node| matches!(node.kind(), EventKind::Start(Tag::Table { .. })))
            .map(|node| node.next_sibling().is_some())
            .collect()
    };
    // The edit is made in a session, in which normalizing meets it.
    let check = |editor: Editor<String>, tight: bool, expected: &[bool]| {
        let document = normalize_and_commit(editor);
        assert_eq!(tight_of_first_list(&document), tight);
        assert_eq!(separated(&document), expected);
        let written = edit(document, reads_back);
        let read = edit(
            Document::parse(written, &ParseOptions::default()).unwrap(),
            normalize_and_commit,
        );
        assert_eq!(separated(&read), expected);
    };
    // Detaching the second item leaves a loose list that nothing shows loose.
    let source = "- | a |\n  | - |\n\n- x\n".to_owned();
    let document = Document::parse(source, &ParseOptions::default()).unwrap();
    edit(document, |mut editor| {
        let list = editor.children(editor.root_id()).next().unwrap();
        let last = editor.children(list).last().unwrap();
        editor.detach(last).unwrap();
        check(editor, true, &[false]);
    });
    // An HTML block that ends in a blank line makes a tight list loose.
    let source = "- | a |\n  | - |\n- <!--\n- b\n".to_owned();
    let document = Document::parse(source, &ParseOptions::default()).unwrap();
    edit(document, |mut editor| {
        let html = editor
            .descendants(editor.root_id())
            .find(|&id| matches!(editor.node(id).unwrap().kind(), EventKind::Html { .. }))
            .unwrap();
        let kind = EventKind::Html {
            value: Text::Literal("<!--\n"),
            block: true,
        };
        editor.set_kind(html, kind).unwrap();
        check(editor, false, &[true]);
    });
}

/// Whether each list of a document is tight, and each item of it spread, in document order.
fn spacing_of(document: &Document<String>) -> Vec<(char, bool)> {
    document
        .root()
        .descendants()
        .filter_map(|node| match *node.kind() {
            EventKind::Start(Tag::List { tight, .. }) => Some(('t', tight)),
            EventKind::Start(Tag::Item { spread, .. }) => Some(('s', spread)),
            _ => None,
        })
        .collect()
}

/// `source`, parsed, with every list `tight` and every item `spread`, set in a session, in which
/// normalizing then meets them.
fn with_spacing<R>(
    source: &str,
    tight: bool,
    spread: bool,
    session: impl for<'id> FnOnce(Editor<'id, String>) -> R,
) -> R {
    let document = Document::parse(source.to_owned(), &ParseOptions::default()).unwrap();
    edit(document, |mut editor| {
        let ids = editor.descendants(editor.root_id()).collect::<Vec<_>>();
        for id in ids {
            let kind = match *editor.view().node(id).unwrap().kind() {
                EventKind::Start(Tag::List { start, .. }) => Tag::List { start, tight },
                EventKind::Start(Tag::Item { checked, .. }) => Tag::Item { checked, spread },
                _ => continue,
            };
            editor.set_kind(id, EventKind::Start(kind)).unwrap();
        }
        session(editor)
    })
}

/// A list that cannot interrupt a definition, which is read from a paragraph's text, comes after a
/// blank line whatever its item records, or it would read back as that paragraph's text.
#[test]
fn a_list_that_cannot_interrupt_a_definition_comes_after_a_blank_line() {
    for source in ["- [a]: /u\n\n  3. b\n", "- [a]: /u\n\n  -\n"] {
        assert_eq!(with_spacing(source, false, false, reads_back), source);
    }
}

/// Making a tight list loose lets its items ask for the blank lines they record, so what each reads
/// back with is judged again: here the first item's HTML takes in a blank line that makes the list
/// loose, and the second's nested list needs none before `x`, in a loose list, unless it asks.
#[test]
fn items_are_judged_by_the_tightness_that_their_list_ends_with() {
    let source = "- <!--\n\n- -\n  x\n";
    for spread in [false, true] {
        let document = with_spacing(source, true, spread, normalize_and_commit);
        assert!(unchanged_by_normalize(&document), "{:?}", spread);
        assert_eq!(
            spacing_of(&document),
            [
                ('t', false),
                ('s', false),
                ('s', true),
                ('t', true),
                ('s', false)
            ],
            "{:?}",
            spread
        );
        edit(document, reads_back);
    }
}

/// A definition whose label would read as a footnote definition's is written on the line after the
/// definition before it, which it continues, whatever its item records, so an item that holds no
/// other blocks reads back not spread, and its list tight (#281).
#[test]
fn a_definition_that_continues_another_shows_no_item_spread() {
    let document = with_spacing(
        "- [a]: u\n      [^a]: x\n",
        false,
        true,
        normalize_and_commit,
    );
    assert_eq!(spacing_of(&document), [('t', true), ('s', false)]);
    assert_eq!(edit(document, reads_back), "- [a]: u\n      [^a]: x\n");
}

/// Inline code in a table cell holds no `|` after an odd number of backslashes (contract 1.2), so
/// adjacent code that normalizing joins there, which cannot be written apart, is joined with a
/// space between where the join would give one: `\` and `|` become `\ |`, which is written
/// `` `\ \|` ``, and `\` and `\\|`, whose `|` the three backslashes would then precede, become
/// `\ \\|` (#494). Elsewhere, and where no such `|` results, it is joined as it is.
#[test]
fn adjacent_code_in_a_table_cell_is_joined_into_a_value_the_cell_holds() {
    for (first, second, written) in [
        ("\\", "|", "| h |\n| --- |\n| `\\ \\|` |\n"),
        ("\\\\\\", "|a", "| h |\n| --- |\n| `\\\\\\ \\|a` |\n"),
        ("\\\\", "|", "| h |\n| --- |\n| `\\\\\\|` |\n"),
        ("\\", "x", "| h |\n| --- |\n| `\\x` |\n"),
        ("\\", "\\\\|", "| h |\n| --- |\n| `\\ \\\\\\|` |\n"),
        (
            "\\\\\\",
            "\\\\|a",
            "| h |\n| --- |\n| `\\\\\\ \\\\\\|a` |\n",
        ),
        ("\\\\", "\\\\|", "| h |\n| --- |\n| `\\\\\\\\\\|` |\n"),
        ("\\", "\\\\a", "| h |\n| --- |\n| `\\\\\\a` |\n"),
    ] {
        let document =
            Document::parse("| h |\n| - |\n| `x` |\n".to_owned(), &ParseOptions::gfm()).unwrap();
        // The edits are made in a session, in which normalizing meets them.
        edit(document, |mut editor| {
            let code = editor
                .descendants(editor.root_id())
                .find(|&id| matches!(editor.node(id).unwrap().kind(), EventKind::Code { .. }))
                .unwrap();
            let cell = editor.node(code).unwrap().parent().unwrap().id();
            let value = |value: &str| EventKind::Code {
                value: Text::Value(value.to_owned().into()),
                language: None,
            };
            editor.set_kind(code, value(first)).unwrap();
            editor.append_child(cell, value(second)).unwrap();
            assert_eq!(normalizes_once(editor), written, "{:?}", (first, second));
        });
    }
    // In a paragraph, the join gives `\|` as it is.
    let document = Document::parse("`x`\n".to_owned(), &ParseOptions::gfm()).unwrap();
    edit(document, |mut editor| {
        let code = editor
            .descendants(editor.root_id())
            .find(|&id| matches!(editor.node(id).unwrap().kind(), EventKind::Code { .. }))
            .unwrap();
        let paragraph = editor.node(code).unwrap().parent().unwrap().id();
        let value = |value: &'static str| EventKind::Code {
            value: Text::Literal(value),
            language: None,
        };
        editor.set_kind(code, value("\\")).unwrap();
        editor.append_child(paragraph, value("|")).unwrap();
        assert_eq!(normalizes_once(editor), "`\\|`\n");
    });
}

/// A line ending in text right after another, which the parser reads only from `&#xA;`, as a line
/// ending after a line ending ends the paragraph, is content, which normalizing keeps, joining the
/// text, in alternative text too, and the writer writes the second `&#xA;` (#492). A hard break
/// between them stays.
#[test]
fn line_endings_in_text_in_a_row_stay() {
    let soft = || EventKind::Text(Text::Literal("\n"));
    let hard = || EventKind::HardBreak;
    for (source, container, breaks, written) in [
        (
            "![a](/u)\n",
            "image",
            vec![soft(), soft()],
            "![a\n&#xA;b](/u)\n",
        ),
        (
            "a\n",
            "paragraph",
            vec![soft(), soft(), soft()],
            "a\n&#xA;\nb\n",
        ),
        ("*a*\n", "emphasis", vec![soft(), soft()], "*a\n&#xA;b*\n"),
        (
            "[a](/u)\n",
            "link",
            vec![soft(), soft()],
            "[a\n&#xA;b](/u)\n",
        ),
        (
            "a\n=\n",
            "heading",
            vec![soft(), soft()],
            "a\n&#xA;b\n======\n",
        ),
        (
            "a\n",
            "paragraph",
            vec![hard(), soft(), soft()],
            "a\\\n&#xA;\nb\n",
        ),
        (
            "a\n",
            "paragraph",
            vec![soft(), soft(), hard(), soft(), soft()],
            "a\n&#xA;\\\n&#xA;\nb\n",
        ),
    ] {
        let document = Document::parse(source.to_owned(), &ParseOptions::gfm()).unwrap();
        // The breaks are appended in a session, in which normalizing meets them.
        edit(document, |mut editor| {
            let parent = editor
                .descendants(editor.root_id())
                .find(|&id| {
                    matches!(
                        (container, editor.node(id).unwrap().kind()),
                        ("image", EventKind::Start(Tag::Image(_)))
                            | ("paragraph", EventKind::Start(Tag::Paragraph))
                            | ("emphasis", EventKind::Start(Tag::Emphasis))
                            | ("link", EventKind::Start(Tag::Link(_)))
                            | ("heading", EventKind::Start(Tag::Heading(_)))
                    )
                })
                .unwrap();
            let joins = breaks
                .windows(2)
                .any(|pair| matches!(pair, [EventKind::Text(_), EventKind::Text(_)]));
            for kind in breaks {
                editor.append_child(parent, kind).unwrap();
            }
            editor
                .append_child(parent, EventKind::Text(Text::Literal("b")))
                .unwrap();
            assert_eq!(
                normalize_unchanged(&mut editor),
                !joins,
                "{:?}",
                (source, container)
            );
            assert_eq!(
                edit(commit_unchanged(editor), normalizes_once),
                written,
                "{:?}",
                (source, container)
            );
        });
    }
}

/// An empty task whose paragraph comes first only once normalizing has removed what was before it,
/// a list without items, keeps its checkbox apart from what follows, and its list records that.
#[test]
fn an_empty_task_after_a_removed_list_is_normalized() {
    // Built by edits in a session, in which normalizing meets the tree as they left it.
    let document = new_session(|mut editor| {
        let list = |tight| EventKind::Start(Tag::List { start: None, tight });
        let separator = || EventKind::Separator {
            value: Text::Literal("\n"),
            conditional: false,
        };
        let root = editor.view().root().id();
        let tasks = editor.append_child(root, list(false)).unwrap();
        let item = EventKind::Start(Tag::Item {
            checked: Some(false),
            spread: true,
        });
        let item = editor.append_child(tasks, item).unwrap();
        for kind in [
            separator(),
            list(true),
            separator(),
            separator(),
            EventKind::Start(Tag::Paragraph),
        ] {
            editor.append_child(item, kind).unwrap();
        }
        let paragraph = EventKind::Start(Tag::Paragraph);
        let paragraph = editor.append_child(item, paragraph).unwrap();
        let text = EventKind::Text(Text::Literal("a"));
        editor.append_child(paragraph, text).unwrap();
        normalize_and_commit(editor)
    });
    assert_eq!(to_markdown(&document).unwrap(), "- [ ]\n\n  a\n");
    assert!(unchanged_by_normalize(&document));
}

/// A list of empty items before an HTML block that they do not take, as the source has moved the
/// later markers further in, interrupts the paragraph before it, so its list stays tight and no
/// blank line or empty line is added.
#[test]
fn html_after_empty_items_that_do_not_take_it_adds_no_blank_line() {
    for source in [
        "- a\n  - -\n     -\n      <div>\n\n  -\n",
        "- -\n   -\n    <div>\n\n-\n",
        "- a\n  - -\n     -\n      <div>\n",
        "- -\n   -\n    <div>\n",
        "- a\n  - -\n     *\n      <div>\n",
        "- a\n  - -\n\n      *\n         <b>\n\n       <div>\n",
    ] {
        let mut document = Document::parse(source, &ParseOptions::default()).unwrap();
        let html = rendered(&document);
        for _ in 0..2 {
            assert_eq!(to_markdown(&document).unwrap(), source);
            document = edit(document, normalize_and_commit);
            assert_eq!(rendered(&document), html, "{source:?}");
        }
    }
}

/// An item after an empty one, before an HTML block that is indented as far as its content could
/// start, does not take the HTML where it holds a block, as its padding then puts its content
/// further in, so nothing is added before the list.
#[test]
fn html_after_an_item_with_content_that_follows_an_empty_one_adds_no_blank_line() {
    let source = "- a\n  - -\n    -   # h\n       <div>\n";
    let document = Document::parse(source, &ParseOptions::default()).unwrap();
    let html = rendered(&document);
    let document = edit(document, normalize_and_commit);
    assert_eq!(rendered(&document), html);
    let written = to_markdown(&document).unwrap();
    let read = Document::parse(written.clone(), &ParseOptions::default()).unwrap();
    assert_eq!(rendered(&read), html, "{written:?}");
}

/// Normalizing leaves what a parsed document renders as, and it is written and reads back so,
/// where empty items nested in one another come before an HTML block, each marker and the HTML
/// block at each indentation, after text or not, and before another item or not.
#[test]
fn normalizing_keeps_nested_empty_items_before_html_as_parsed() {
    for lead in ["", "- a\n", "- [a]: /u\n"] {
        let from = if lead.is_empty() { 0 } else { 2 };
        for first in ["-", "- -", "- *", "- - -", "- 1."] {
            let seconds = (0..6).flat_map(|column| {
                ["", "\n"].iter().flat_map(move |blank| {
                    ["-", "*", "- -"]
                        .map(|marker| format!("{blank}{}{marker}\n", " ".repeat(from + column)))
                })
            });
            for second in core::iter::once(String::new()).chain(seconds) {
                for column in 0..8 {
                    for end in ["", "\n  -\n", "\n-\n"] {
                        let source = format!(
                            "{lead}{}{first}\n{second}{}<div>\n{end}",
                            " ".repeat(from),
                            " ".repeat(from + column)
                        );
                        let document =
                            Document::parse(source.as_str(), &ParseOptions::default()).unwrap();
                        let html = rendered(&document);
                        let document = edit(document, normalize_and_commit);
                        assert_eq!(rendered(&document), html, "{source:?}");
                        let written = to_markdown(&document).unwrap();
                        let read =
                            Document::parse(written.as_str(), &ParseOptions::default()).unwrap();
                        assert_eq!(rendered(&read), html, "{source:?}");
                        let read = edit(read, normalize_and_commit);
                        assert_eq!(to_markdown(&read).unwrap(), written, "{source:?}");
                    }
                }
            }
        }
    }
}

/// Normalizing gives each item the spread it is written with, which it reads back with, as
/// recorded spread is part of the tree that the write reads back as (contract 3.3): a parsed item
/// of a loose list that the write spreads, as it puts a blank line after a nested list before a
/// paragraph, and an edited item whose blocks no longer show the spread it records.
#[test]
fn normalizing_gives_each_item_the_spread_it_reads_back_with() {
    // The spread of each item of the tree of `root`, in document order.
    fn spreads<B, S: AsRef<str>>(root: NodeRef<'_, B, S>) -> Vec<bool> {
        root.descendants()
            .filter_map(|node| match *node.kind() {
                EventKind::Start(Tag::Item { spread, .. }) => Some(spread),
                _ => None,
            })
            .collect()
    }
    let parsed = Document::parse(
        "- a\n\n- q r\n  - b\n  -\n  p\n".to_owned(),
        &ParseOptions::gfm(),
    )
    .unwrap();
    assert!(!unchanged_by_normalize(&parsed));
    let document = edit(parsed.clone(), normalize_and_commit);
    assert_ne!(spreads(document.root()), spreads(parsed.root()));
    let written = support::fixture::to_markdown(&document).unwrap();
    let reread = edit(
        Document::parse(written, &ParseOptions::gfm()).unwrap(),
        normalize_and_commit,
    );
    assert_eq!(spreads(reread.root()), spreads(document.root()));
    assert_eq!(canonical(&reread), canonical(&document));
    // Detaching `b` leaves the first item one block, which no blank line can be between.
    // Detached in a session, in which normalizing meets the tree as the detach left it.
    let document = Document::parse("- a\n\n  b\n- c".to_owned(), &ParseOptions::gfm()).unwrap();
    let document = edit(document, |mut editor| {
        let list = editor.children(editor.root_id()).next().unwrap();
        let item = editor.children(list).next().unwrap();
        let b = editor
            .children(item)
            .filter(|&id| editor.view().resolve().node(id).unwrap().text_content() == "b")
            .last()
            .unwrap();
        editor.detach(b).unwrap();
        assert!(spreads(editor.view().root())[0]);
        assert!(!normalize_unchanged(&mut editor));
        commit_unchanged(editor)
    });
    assert!(unchanged_by_normalize(&document));
    assert_eq!(spreads(document.root()), [false, false]);
    assert_eq!(
        support::fixture::to_markdown(&document).unwrap(),
        "- a\n\n- c\n"
    );
}

/// Normalizing frees what it takes out of the tree, and every entry point that takes an ID
/// refuses a freed one, in each place that an ID goes, with `InvalidRange` where it gives a
/// `StreamError` (contract 6.2), and changes nothing.
#[test]
fn entry_points_refuse_a_freed_node() {
    use base_markdown::InsertOptions;
    use support::fixture::ReplaceChildren;
    let options = ParseOptions::default();
    let document = Document::parse("a\n\n# h\n".to_owned(), &options).unwrap();
    // Nodes appended and then freed by normalizing, and a live tree of its own, to attach, which
    // the commit leaves behind too: the first paragraph, the loose tree and the freed nodes.
    fn freed<'id>(editor: &mut Editor<'id>) -> (NodeId<'id>, NodeId<'id>, [NodeId<'id>; 4]) {
        let root = editor.root_id();
        let paragraph = editor.children(root).next().unwrap();
        // Emphasis without children, and empty text, which normalizing removes.
        let container = editor
            .append_child(paragraph, EventKind::Start(Tag::Emphasis))
            .unwrap();
        let leaf = editor
            .append_child(paragraph, EventKind::Text(Text::Literal("")))
            .unwrap();
        // A table without a row, which is removed with its head and body.
        let table = editor
            .append_child(
                root,
                EventKind::Start(Tag::Table {
                    alignments: Box::new([]),
                }),
            )
            .unwrap();
        let parts = [
            editor
                .append_child(table, EventKind::Start(Tag::TableHead))
                .unwrap(),
            editor
                .append_child(table, EventKind::Start(Tag::TableBody))
                .unwrap(),
        ];
        editor.normalize();
        let view = editor.view();
        for freed in [container, leaf, table, parts[0], parts[1]] {
            assert!(view.node(freed).is_none());
        }
        let loose = editor
            .append_child(paragraph, EventKind::Text(Text::Literal("c")))
            .unwrap();
        editor.detach(loose).unwrap();
        // Childless nodes, and a table and its head, which had children when they were removed.
        (paragraph, loose, [container, leaf, table, parts[0]])
    }
    fn invalid<T>(result: Result<T, StreamError>) -> bool {
        matches!(result, Err(StreamError::InvalidRange))
    }
    let other = Document::parse("b\n".to_owned(), &options).unwrap();
    let copied = other.root().children();
    let text = || EventKind::Text(Text::Literal("b"));
    let state = |document: &Document| format!("{:?}", document);
    let insert = InsertOptions::default();
    // The session refuses each edit and changes nothing, in the session and once committed, as
    // against the same session without them.
    let before = state(&edit(document.clone(), |mut editor| {
        freed(&mut editor);
        editor.commit()
    }));
    let document = edit(document, |mut editor| {
        let (paragraph, loose, freed) = freed(&mut editor);
        let in_session = support::session::arena_state(editor.view());
        for freed in freed {
            assert!(editor.emphasize(freed, 0..1).is_err());
            assert!(editor.strong(freed, 0..1).is_err());
            assert!(editor.strike(freed, 0..1).is_err());
            assert!(editor.unemphasize(freed, 0..1).is_err());
            assert!(editor.unstrong(freed, 0..1).is_err());
            assert!(editor.unstrike(freed, 0..1).is_err());
            assert!(invalid(editor.set_kind(freed, text())));
            assert!(invalid(editor.set_text(freed, "b")));
            assert!(invalid(editor.set_syntax(freed, None)));
            assert!(invalid(editor.append_child(freed, text())));
            assert!(invalid(editor.detach(freed)));
            assert!(invalid(editor.attach(paragraph, freed, None)));
            assert!(invalid(editor.attach(freed, loose, None)));
            assert!(invalid(editor.attach(paragraph, loose, Some(freed))));
            assert!(invalid(editor.extract_children(freed)));
            // The tests' own entry point, which parses into the node's place.
            assert!(invalid(editor.replace_children(freed, "b")));
            assert!(invalid(
                editor.replace_heading_section(freed, 0, &other, true, true)
            ));
            assert!(invalid(editor.insert_from(
                freed,
                None,
                copied.clone(),
                &insert
            )));
            assert!(invalid(editor.insert_from(
                paragraph,
                Some(freed),
                copied.clone(),
                &insert
            )));
        }
        assert_eq!(support::session::arena_state(editor.view()), in_session);
        editor.commit()
    });
    assert_eq!(state(&document), before);
    // The heading is still live, and the section edits still work beside the freed nodes.
    let heading = document
        .root()
        .descendants()
        .find(|node| matches!(node.kind(), EventKind::Start(Tag::Heading(_))))
        .unwrap();
    assert!(heading.heading_section_last(true).is_some());
}

/// A link reference definition whose label starts with `^`, with no definition before it in its
/// container, reads back as a footnote definition where it sits, as content from CommonMark,
/// which has no footnotes, can hold once the options read footnotes. The commit makes each
/// reference bound to it a resource to its destination and title, links and images in any
/// container, and then removes it, both transparent: anywhere in an item, of a tight list or a
/// loose one, where the list's spacing is settled after, in a block quote, between blocks and
/// alone, under the default options and `gfm()`. Under the default options, which read unbound
/// references, no reference can have a caret label that is a call's (#12), so none is bound to it,
/// and `set_parse_options` refuses a document that holds one. A definition that continues one
/// before it reads as one and stays, and a shortcut image bound to it, which `![^` keeps from
/// being written, becomes a resource; of two with the label, the references lead where the first
/// did, and both are removed, decided by the maintainer on 2026-12-30.
#[test]
fn a_caret_definition_that_would_read_as_a_footnote_definition_is_removed() {
    use base_markdown::RepairKind;
    let commonmark = ParseOptions {
        footnote: false,
        ..ParseOptions::default()
    };
    let definition = "[^a]: /d \"t\"";
    // Each place, and what is written there once the definition is removed, or `None` where
    // it stays.
    let places: Vec<(String, Option<&str>)> = vec![
        (format!("- {}\n- b\n", definition), Some("-\n- b\n")),
        (format!("- {}\n\n- b\n", definition), Some("-\n\n- b\n")),
        (format!("- {}\n  b\n- c\n", definition), Some("- b\n- c\n")),
        (
            format!("- {}\n  b\n\n- c\n", definition),
            Some("- b\n\n- c\n"),
        ),
        (
            format!("- # h\n  {}\n  b\n- c\n", definition),
            Some("- # h\n  b\n- c\n"),
        ),
        (
            format!("- a\n\n  {}\n\n  b\n- c\n", definition),
            Some("- a\n\n  b\n\n- c\n"),
        ),
        (
            format!("- # h\n  {}\n- c\n", definition),
            Some("- # h\n- c\n"),
        ),
        (
            format!("- a\n\n  {}\n- c\n", definition),
            Some("- a\n\n- c\n"),
        ),
        (format!("- b\n- {}\n", definition), Some("- b\n-\n")),
        (format!("> {}\n> b\n", definition), Some("> b\n")),
        (format!("{}\n", definition), Some("")),
        (format!("x\n\n{}\n\ny\n", definition), Some("x\n\ny\n")),
        (format!("{}\n\n[^a]: /e\n", definition), Some("")),
        (format!("[d]: /u\n{}\n\ny\n", definition), None),
    ];
    let gfm = ParseOptions::gfm();
    for (place, _) in &places {
        let source = format!("[^a] ![^a]\n\n{}", place);
        let document = Document::parse(source.clone(), &commonmark).unwrap();
        document.edit(MarkdownOptions::default(), |mut editor| {
            let set = editor.set_parse_options(ParseOptions::default());
            assert!(set.is_err(), "{:?}", source);
        });
    }
    for (options, references) in [
        (ParseOptions::default(), vec![""]),
        (
            gfm.clone(),
            vec!["", "[^a] ![^a]\n\n", "[t][^a] ![i][^a] [^a]\n\n"],
        ),
    ] {
        for references in &references {
            for (place, written) in &places {
                let source = format!("{}{}", references, place);
                let context = format!("{:?} {:?}", source, options == gfm);
                let document = Document::parse(source.clone(), &commonmark).unwrap();
                let document = document.edit(MarkdownOptions::default(), |mut editor| {
                    editor.set_parse_options(options.clone()).unwrap();
                    let (document, kinds) = support::session::commit_reported(editor);
                    let removed = kinds.contains(&RepairKind::RemoveCaretDefinition);
                    assert_eq!(removed, written.is_some(), "{} {:?}", context, kinds);
                    // A kept definition leaves resources only of shortcut images.
                    let resources = kinds.contains(&RepairKind::LabelToResource);
                    let images = references.contains("![^a]");
                    let expected = !references.is_empty() && (removed || images);
                    assert_eq!(resources, expected, "{} {:?}", context, kinds);
                    document
                });
                let markdown = support::round_trip::assert_repaired_and_written(document);
                match written {
                    Some(written) => {
                        assert!(markdown.ends_with(written), "{} {:?}", context, markdown);
                        assert!(!markdown.contains("]:"), "{} {:?}", context, markdown);
                        // Each reference leads where the first definition did.
                        let resources = markdown.matches("](/d \"t\")").count();
                        assert_eq!(resources, references.matches("^a]").count(), "{}", context);
                    }
                    None => {
                        let kept = "[d]: /u\n    [^a]: /d \"t\"\n\ny\n";
                        assert!(markdown.ends_with(kept), "{} {:?}", context, markdown);
                    }
                }
            }
        }
    }
}

/// A shortcut or collapsed reference that nothing binds, directly after a footnote call, would
/// read back as the text of a full reference, so it becomes its text, as one directly before a
/// link or call does (`UnbindReference`), which renders as it did: under the default options,
/// where the parser reads such a reference, as detaching the space between gives, or appending
/// one, and under `gfm()`, where any reference that nothing binds becomes its text, decided by
/// the maintainer on 2026-12-30.
#[test]
fn an_unbound_reference_directly_after_a_footnote_call_becomes_its_text() {
    use base_markdown::stream::Reference;
    use base_markdown::{ReferenceKind, RepairKind};
    for options in [ParseOptions::default(), ParseOptions::gfm()] {
        for (kind, written) in [
            (ReferenceKind::Shortcut, "[^n]\\[zz]\n\n[^n]: note\n"),
            (ReferenceKind::Collapsed, "[^n]\\[zz]\\[]\n\n[^n]: note\n"),
        ] {
            let context = format!("{:?} {:?}", kind, options == ParseOptions::gfm());
            // The space between detached.
            let spelled = match kind {
                ReferenceKind::Collapsed => "[zz][]",
                _ => "[zz]",
            };
            let source = format!("[^n] {}\n\n[^n]: note\n", spelled);
            let document = Document::parse(source, &options).unwrap();
            let document = document.edit(MarkdownOptions::default(), |mut editor| {
                let space = editor
                    .descendants(editor.root_id())
                    .find(|&id| {
                        matches!(editor.node(id).unwrap().kind(), EventKind::Text(text)
                            if text.resolve(editor.source()).ok().is_some_and(|t| t.starts_with(' ')))
                    })
                    .unwrap();
                match editor.node(space).unwrap().kind() {
                    EventKind::Text(text) if text.resolve(editor.source()).unwrap() == " " => {
                        editor.detach(space).unwrap();
                    }
                    // Under `gfm()`, the reference is text already, after the space.
                    _ => {
                        let rest = spelled.to_owned();
                        editor.set_text(space, rest).unwrap();
                    }
                }
                let (document, kinds) = support::session::commit_reported(editor);
                let reference = kinds.contains(&RepairKind::UnbindReference);
                assert_eq!(reference, options == ParseOptions::default(), "{} {:?}", context, kinds);
                document
            });
            let markdown = support::round_trip::assert_repaired_and_written(document);
            assert_eq!(markdown, written, "{}", context);
            // A reference appended after the call.
            let document = Document::parse(String::from("[^n]\n\n[^n]: note\n"), &options).unwrap();
            let document = document.edit(MarkdownOptions::default(), |mut editor| {
                let paragraph = editor.view().root().first_child().unwrap().id();
                let target = Target::Reference(Box::new(Reference {
                    kind,
                    label: Text::Literal("zz"),
                }));
                let link = editor
                    .append_child(paragraph, EventKind::Start(Tag::Link(target)))
                    .unwrap();
                editor
                    .append_child(link, EventKind::Text(Text::Literal("zz")))
                    .unwrap();
                let (document, kinds) = support::session::commit_reported(editor);
                assert!(
                    kinds.contains(&RepairKind::UnbindReference),
                    "{} {:?}",
                    context,
                    kinds
                );
                document
            });
            let markdown = support::round_trip::assert_repaired_and_written(document);
            assert_eq!(markdown, written, "{}", context);
        }
    }
}

/// A block whose first line would read as another block, an HTML block of kind 6, of kind 7 as a
/// closing tag or a tag with attributes alone on the line, or a link reference definition, gets a
/// leading space at the commit (`FirstLineReadsAsBlock`), at the top level and in a list item, a
/// block quote and a footnote definition, where its first line starts as a block's does, and it
/// is written, reading back as itself, under each line wrapping and quote, which are the options
/// that change that first line, decided by the maintainer on 2026-12-30.
#[test]
fn a_first_line_that_would_read_as_another_block_gets_a_leading_space_in_any_container() {
    use base_markdown::{LineWrapping, RepairKind};
    let html = |value: &'static str| EventKind::Html {
        value: Text::Literal(value),
        block: false,
    };
    let text = |value: &'static str| EventKind::Text(Text::Literal(value));
    let link = || {
        EventKind::Start(Tag::Link(Target::Resource {
            destination: Text::Literal("/u"),
            title: Some(Text::Literal("t")),
        }))
    };
    // Each shape, its paragraph's children, at depth 0 or, at depth 1, the last one's. A line
    // ending in text after a tag is written `&#xA;`, so the tag is alone on its line only alone in
    // the paragraph.
    let shapes: Vec<Vec<(u8, EventKind<'static>)>> = vec![
        vec![(0, html("<div>")), (0, text(" a"))],
        vec![(0, html("</b>"))],
        vec![(0, html("<a href=\"x\">"))],
        vec![(0, link()), (1, html("<!--]:x\n-->"))],
    ];
    let containers = ["", "- ", "> ", "[^f]: "];
    for container in &containers {
        for shape in &shapes {
            let source = if container.starts_with("[^") {
                format!("[^f]\n\n{}x\n", container)
            } else {
                format!("{}x\n", container)
            };
            let options = ParseOptions::default();
            let document = Document::parse(source.clone(), &options).unwrap();
            let context = format!("{:?} {:?}", source, shape);
            let document = document.edit(MarkdownOptions::default(), |mut editor| {
                let x = editor
                    .descendants(editor.root_id())
                    .find(|&id| {
                        matches!(editor.node(id).unwrap().kind(), EventKind::Text(text)
                            if text.resolve(editor.source()).ok() == Some("x"))
                    })
                    .unwrap();
                let paragraph = editor.node(x).unwrap().parent().unwrap().id();
                editor.detach(x).unwrap();
                let mut last = paragraph;
                for (depth, kind) in shape {
                    let parent = if *depth == 0 { paragraph } else { last };
                    let id = editor.append_child(parent, kind.clone()).unwrap();
                    if *depth == 0 {
                        last = id;
                    }
                }
                let (document, kinds) = support::session::commit_reported(editor);
                let spaced = kinds.contains(&RepairKind::FirstLineReadsAsBlock);
                assert!(spaced, "{} {:?}", context, kinds);
                document
            });
            for &line_wrapping in &[LineWrapping::Preserve, LineWrapping::Unwrap] {
                for &quote in &['"', '\''] {
                    let markdown = MarkdownOptions {
                        line_wrapping,
                        quote,
                        ..MarkdownOptions::default()
                    };
                    let outcome =
                        support::round_trip::round_trip(document.clone(), &markdown, false);
                    assert!(
                        matches!(outcome, support::round_trip::Outcome::Pass),
                        "{} {:?} {:?}: {:?}",
                        context,
                        line_wrapping,
                        quote,
                        base_markdown::to_markdown_with_options(&document, &markdown)
                    );
                }
            }
        }
    }
}

/// A parsed document's first lines read as the blocks they start, so a commit that normalizes it
/// gives no block a leading space (`FirstLineReadsAsBlock`), under any parse options, and under
/// each line wrapping and quote of the session, which change no repair.
#[test]
fn a_parsed_document_gets_no_leading_space() {
    use base_markdown::{LineWrapping, RepairKind, Report};
    let mut random = support::corpus::Random(0x5eed_1600);
    let mut checked = 0;
    let mut report = Report::new();
    for (name, source) in support::corpus::inputs(150) {
        for options in [
            random.parse_options(),
            ParseOptions::default(),
            ParseOptions::gfm(),
        ] {
            let document = Document::parse(source.clone(), &options).unwrap();
            for &line_wrapping in &[LineWrapping::Preserve, LineWrapping::Unwrap] {
                for &quote in &['"', '\''] {
                    let markdown = MarkdownOptions {
                        line_wrapping,
                        quote,
                        ..MarkdownOptions::default()
                    };
                    document.clone().edit(markdown, |mut editor| {
                        // Marks the session changed, so that the commit normalizes.
                        editor.set_parse_options(options.clone()).unwrap();
                        editor.commit_into(&mut report);
                    });
                    let spaced = report
                        .entries()
                        .iter()
                        .any(|entry| entry.kind() == RepairKind::FirstLineReadsAsBlock);
                    assert!(!spaced, "{} {:?} {:?}", name, source, options);
                    checked += 1;
                }
            }
        }
    }
    assert!(checked > 1000, "{}", checked);
}
