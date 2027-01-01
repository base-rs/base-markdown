// Released under the MIT License.
// Copyright, 2026-2027, by Samuel Williams.

//! The tests of `tests/markdown_serializer_list_item.rs` that write a tree that is not normalized (`super`).

#[allow(unused_imports)]
use super::{as_built, built, unsettled};
use crate::support;
use base_markdown::markdown::Options;
use base_markdown::{
    stream::{EventKind, Reference, Tag, Target, Text as Value},
    Document, ParseOptions,
};
use pretty_assertions::assert_eq;
use support::fixture::to_markdown_with_options;
use support::linear::{assert_linear, timed, SCALE};
use support::session::Read;

#[test]
#[cfg(linear_time)]
fn serializing_list_items_is_linear() {
    let default = [("default", Options::default())];
    type Build = fn(usize) -> String;
    let cases: [(&str, Build); 4] = [
        ("headings in one item", |size| {
            format!("- {}", "# a\n  ".repeat(size))
        }),
        ("footnote definitions in one item", |size| {
            format!("- {}", "[^a]: b\n  ".repeat(size))
        }),
        ("nested lists between paragraphs", |size| {
            format!("- a\n{}", "  - b\n\n  c\n".repeat(size))
        }),
        ("nested items with several blocks", |size| {
            format!("- a\n  - b\n{}", "    # c\n    d\n    - e\n".repeat(size))
        }),
    ];
    let parse = ParseOptions::gfm();
    for (label, build) in cases {
        assert_serializes_linear(label, 1 << 8, &default, |size| {
            Document::parse(build(size), &parse).unwrap()
        });
    }
    // Finding the task marker does not depend on the options. With these, definitions are joined
    // without a blank line.
    let both = [
        ("default", Options::default()),
        (
            "combination",
            Options {
                list_item_indent: base_markdown::markdown::IndentOptions::Mixed,
                tight_definitions: true,
                ..Options::default()
            },
        ),
    ];
    assert_serializes_linear(
        "task markers after definitions",
        1 << 8,
        &both,
        task_item_after_definitions,
    );
}

#[test]
fn writes_the_only_item_of_a_loose_list_as_spread_as_it_records() {
    let document = Document::parse(String::new(), &ParseOptions::default()).unwrap();
    document.edit(Options::default(), |mut editor| {
        let root = editor.root_id();
        let list = editor
            .append_child(
                root,
                EventKind::Start(Tag::List {
                    start: None,
                    tight: false,
                }),
            )
            .unwrap();
        let item = editor
            .append_child(
                list,
                EventKind::Start(Tag::Item {
                    checked: None,
                    spread: false,
                }),
            )
            .unwrap();
        for tag in [Tag::Paragraph, Tag::Heading(1)] {
            let block = editor.append_child(item, EventKind::Start(tag)).unwrap();
            editor
                .append_child(block, EventKind::Text(Value::Literal("a")))
                .unwrap();
        }
        // A list holds only items, so no separator can follow the item.
        assert!(editor
            .append_child(
                list,
                EventKind::Separator {
                    value: Value::Literal("\n"),
                    conditional: false,
                },
            )
            .is_err());
        for (spread, written) in [(false, "- a\n  # a\n"), (true, "- a\n\n  # a\n")] {
            let kind = Tag::Item {
                checked: None,
                spread,
            };
            editor.set_kind(item, EventKind::Start(kind)).unwrap();
            // The writer meets the item's spread as the edit set it, which normalizing settles, in a
            // copy of the tree.
            assert_eq!(
                to_markdown_with_options(&as_built(editor.view()), &Options::default()).unwrap(),
                written
            );
        }
    });
}

/// A shortcut reference that starts an item, which would read as its checkbox, is written
/// collapsed whatever nodes that write nothing are before it.
#[test]
fn what_writes_nothing_before_a_reference_leaves_it_no_checkbox() {
    let html = || EventKind::Html {
        value: Value::Literal(""),
        block: false,
    };
    let silent = [
        vec![],
        vec![EventKind::Text(Value::Literal(""))],
        vec![html()],
        vec![EventKind::Start(Tag::Emphasis)],
        vec![EventKind::Start(Tag::Strong), html()],
    ];
    let source = "- [x][] a\n\n[x]: /u\n";
    for kinds in &silent {
        let document = Document::parse(source.to_owned(), &ParseOptions::default()).unwrap();
        document.edit(Options::default(), |mut editor| {
            let link = editor
                .descendants(editor.root_id())
                .find(|&id| {
                    matches!(
                        editor.node(id).unwrap().kind(),
                        EventKind::Start(Tag::Link(_))
                    )
                })
                .unwrap();
            let paragraph = editor.node(link).unwrap().parent().unwrap().id();
            let shortcut = EventKind::Start(Tag::Link(Target::Reference(Box::new(Reference {
                kind: base_markdown::ReferenceKind::Shortcut,
                label: Value::Literal("x"),
            }))));
            editor.set_kind(link, shortcut).unwrap();
            let mut parent = paragraph;
            for (depth, kind) in kinds.iter().enumerate() {
                let node = editor.append_child(parent, kind.clone()).unwrap();
                if depth == 0 {
                    editor.detach(node).unwrap();
                    editor.attach(paragraph, node, Some(link)).unwrap();
                }
                parent = node;
            }
            // The writer meets the nodes that write nothing, which normalizing removes, in a copy of
            // the tree.
            assert_eq!(
                base_markdown::to_markdown(&as_built(editor.view())).unwrap(),
                source,
                "{kinds:?}"
            );
        });
    }
}

/// A line ending in text first in a task item's paragraph, before other text, is written as it is
/// after the checkbox whatever nodes that write nothing are before it.
#[test]
fn what_writes_nothing_before_a_break_after_a_checkbox_leaves_it() {
    let source = "- [ ] a\n  b\n";
    for kind in [
        None,
        Some(EventKind::Text(Value::Literal(""))),
        Some(EventKind::Html {
            value: Value::Literal(""),
            block: false,
        }),
        Some(EventKind::Start(Tag::Emphasis)),
    ] {
        let document = Document::parse(source.to_owned(), &ParseOptions::default()).unwrap();
        document.edit(Options::default(), |mut editor| {
            let first = editor
                .descendants(editor.root_id())
                .find(|&id| matches!(editor.node(id).unwrap().kind(), EventKind::Text(_)))
                .unwrap();
            let paragraph = editor.node(first).unwrap().parent().unwrap().id();
            editor.detach(first).unwrap();
            let line_ending = editor
                .append_child(paragraph, EventKind::Text(Value::Literal("\n")))
                .unwrap();
            editor.detach(line_ending).unwrap();
            let next = editor
                .view()
                .node(paragraph)
                .unwrap()
                .children()
                .map(|node| node.id())
                .next();
            editor.attach(paragraph, line_ending, next).unwrap();
            if let Some(kind) = kind.clone() {
                let next = editor
                    .view()
                    .node(paragraph)
                    .unwrap()
                    .children()
                    .map(|node| node.id())
                    .next();
                let node = editor.append_child(paragraph, kind).unwrap();
                editor.detach(node).unwrap();
                editor.attach(paragraph, node, next).unwrap();
            }
            // The writer meets the line ending that starts the paragraph, and what writes nothing,
            // which normalizing removes, in a copy of the tree.
            assert_eq!(
                base_markdown::to_markdown(&as_built(editor.view())).unwrap(),
                "- [ ]\n  b\n",
                "{kind:?}"
            );
        });
    }
}

/// Only what is written first in an item is judged so: a reference after text, whatever writes
/// nothing between them, is no checkbox and stays a shortcut, and a second line ending in text
/// after a checkbox is written as a reference, as a line ending there would end the paragraph.
#[test]
fn what_is_written_after_another_node_is_not_first_in_an_item() {
    let document = Document::parse(
        "- a [x] b\n\n[x]: /u\n".to_owned(),
        &ParseOptions::default(),
    )
    .unwrap();
    document.edit(Options::default(), |mut editor| {
        let link = editor
            .descendants(editor.root_id())
            .find(|&id| {
                matches!(
                    editor.node(id).unwrap().kind(),
                    EventKind::Start(Tag::Link(_))
                )
            })
            .unwrap();
        let paragraph = editor.node(link).unwrap().parent().unwrap().id();
        let empty = editor
            .append_child(paragraph, EventKind::Text(Value::Literal("")))
            .unwrap();
        editor.detach(empty).unwrap();
        editor.attach(paragraph, empty, Some(link)).unwrap();
        // The writer meets the empty text, which normalizing removes, in a copy of the tree, here and
        // below.
        assert_eq!(
            base_markdown::to_markdown(&as_built(editor.view())).unwrap(),
            "- a [x] b\n\n[x]: /u\n"
        );
    });

    let document = Document::parse("- [ ] a\n  b\n".to_owned(), &ParseOptions::default()).unwrap();
    document.edit(Options::default(), |mut editor| {
        let first = editor
            .descendants(editor.root_id())
            .find(|&id| matches!(editor.node(id).unwrap().kind(), EventKind::Text(_)))
            .unwrap();
        let paragraph = editor.node(first).unwrap().parent().unwrap().id();
        let next = editor
            .node(first)
            .unwrap()
            .next_sibling()
            .map(|node| node.id());
        for _ in 0..2 {
            let line_ending = editor
                .append_child(paragraph, EventKind::Text(Value::Literal("\n")))
                .unwrap();
            editor.detach(line_ending).unwrap();
            editor.attach(paragraph, line_ending, next).unwrap();
        }
        editor.detach(first).unwrap();
        assert_eq!(
            base_markdown::to_markdown(&as_built(editor.view())).unwrap(),
            "- [ ]\n  &#xA;b\n"
        );
    });
}

/// A line ending in text that is all a task item's paragraph holds but nodes that write nothing is
/// content, which normalizing keeps, written as a reference after the checkbox, as a line ending
/// there would leave a blank line before the list after it, which makes the list loose.
#[test]
fn a_line_ending_alone_after_a_checkbox_is_written_as_a_reference() {
    let empty = || EventKind::Text(Value::Literal(""));
    let soft = || EventKind::Text(Value::Literal("\n"));
    for kinds in [
        vec![soft()],
        vec![empty(), soft()],
        vec![soft(), empty()],
        vec![empty(), soft(), EventKind::Start(Tag::Emphasis)],
    ] {
        let document =
            Document::parse("1. [x] a\n   - b\n".to_owned(), &ParseOptions::default()).unwrap();
        document.edit(Options::default(), |mut editor| {
            let first = editor
                .descendants(editor.root_id())
                .find(|&id| matches!(editor.node(id).unwrap().kind(), EventKind::Text(_)))
                .unwrap();
            let paragraph = editor.node(first).unwrap().parent().unwrap().id();
            editor.detach(first).unwrap();
            for kind in &kinds {
                editor.append_child(paragraph, kind.clone()).unwrap();
            }
            // The writer meets what writes nothing, which normalizing removes, in a copy of the tree.
            assert_eq!(
                base_markdown::to_markdown(&as_built(editor.view())).unwrap(),
                "1. [x] &#xA;\n   - b\n",
                "{kinds:?}"
            );
        });
    }
}

/// Assert that serializing the document `build` makes takes linear time with each of `options`.
#[cfg_attr(not(linear_time), allow(dead_code))]
fn assert_serializes_linear(
    label: &str,
    size: usize,
    options: &[(&str, Options)],
    build: impl Fn(usize) -> Document<String>,
) {
    let small = build(size);
    let large = build(SCALE * size);
    for (name, options) in options {
        assert_linear((label, name), size, |count| {
            let document = if count == size { &small } else { &large };
            timed(|| {
                to_markdown_with_options(document, options).unwrap();
            })
        });
    }
}

/// A task item of `size` definitions and then `4 * size` paragraphs, each holding a task marker.
/// It is given as events, as a producer gives one, so that the writer meets the item as it is
/// built, which edits, whose commit normalizes, would not leave.
#[cfg_attr(not(linear_time), allow(dead_code))]
fn task_item_after_definitions(size: usize) -> Document<String> {
    use base_markdown::stream::{Event, TagKind};
    let options = ParseOptions::gfm();
    let empty = Document::parse(String::new(), &options).unwrap();
    let mut events = vec![
        empty.root().kind().clone(),
        EventKind::Start(Tag::List {
            start: None,
            tight: true,
        }),
        EventKind::Start(Tag::Item {
            checked: Some(true),
            spread: false,
        }),
    ];
    for index in 0..size {
        events.push(EventKind::Definition {
            // Each its own label, as an edit adds no second definition of one.
            label: Value::from(format!("a{}", index)),
            destination: Value::Literal("/u"),
            title: None,
        });
    }
    for _ in 0..4 * size {
        events.push(EventKind::Start(Tag::Paragraph));
        events.push(EventKind::Text(Value::Literal(" a")));
        events.push(EventKind::End(TagKind::Paragraph));
    }
    for tag in [TagKind::Item, TagKind::List, TagKind::Document] {
        events.push(EventKind::End(tag));
    }
    let mut builder = base_markdown::DocumentBuilder::with_options(options);
    builder
        .consume(
            &mut events
                .into_iter()
                .map(|kind| Ok(Event { kind, span: 0..0 })),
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
