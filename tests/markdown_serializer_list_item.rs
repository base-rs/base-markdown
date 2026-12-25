// Released under the MIT License.
// Copyright, 2024, by Bnchi.
// Copyright, 2024, by Titus Wormer.
// Copyright, 2026, by Samuel Williams.

mod support;
use base_markdown::markdown::{IndentOptions, Options};
use base_markdown::{
    stream::{EventKind, Reference, Tag, Target, Text as Value},
    Document, ParseOptions,
};
use pretty_assertions::assert_eq;
use support::fixture::to_markdown_with_options;
use support::fixture::{canonical, List, ListItem, Node, Paragraph, Root, Text, ThematicBreak};
use support::fixture::{to_markdown as to, to_markdown_with_options as to_md_with_opts};
use support::linear::{assert_linear, timed, SCALE};

#[test]
fn list_item() {
    assert_eq!(
        to(&Node::ListItem(ListItem {
            children: vec![],
            position: None,
            spread: false,
            checked: None
        }))
        .unwrap(),
        "-\n",
        "should support a list item"
    );

    assert_eq!(
        to_md_with_opts(
            &Node::ListItem(ListItem {
                children: Vec::new(),
                position: None,
                spread: false,
                checked: None
            }),
            &Options {
                bullet: '+',
                ..Default::default()
            }
        )
        .unwrap(),
        "+\n",
        "should serialize an item w/ a plus as bullet when `bullet: \" + \"`"
    );

    assert_eq!(
        to(&Node::ListItem(ListItem {
            children: vec![Node::Paragraph(Paragraph {
                children: vec![Node::Text(Text {
                    value: String::from("a"),
                    position: None
                })],
                position: None
            })],
            position: None,
            spread: false,
            checked: None
        }))
        .unwrap(),
        "- a\n",
        "should support a list item w/ a child"
    );

    assert_eq!(
        to(&Node::ListItem(ListItem {
            children: vec![
                Node::Paragraph(Paragraph {
                    children: vec![Node::Text(Text {
                        value: String::from("a"),
                        position: None
                    })],
                    position: None
                }),
                Node::ThematicBreak(ThematicBreak { position: None }),
                Node::Paragraph(Paragraph {
                    children: vec![Node::Text(Text {
                        value: String::from("b"),
                        position: None
                    })],
                    position: None
                }),
            ],
            position: None,
            spread: false,
            checked: None
        }))
        .unwrap(),
        "- a\n  ***\n  b\n",
        "should support a list item w/ children"
    );

    assert_eq!(
        to_md_with_opts(
            &Node::ListItem(ListItem {
                children: vec![
                    Node::Paragraph(Paragraph {
                        children: vec![Node::Text(Text {
                            value: String::from("a"),
                            position: None
                        })],
                        position: None
                    }),
                    Node::ThematicBreak(ThematicBreak { position: None })
                ],
                position: None,
                spread: false,
                checked: None
            }),
            &Options {
                list_item_indent: IndentOptions::One,
                ..Default::default()
            }
        )
        .unwrap(),
        "- a\n  ***\n",
        "should use one space after the bullet for `list_item_indent: \"IndentOptions::One\"`"
    );

    assert_eq!(
        to_md_with_opts(
            &Node::ListItem(ListItem {
                children: vec![Node::Paragraph(Paragraph {
                    children: vec![Node::Text(Text {
                        value: String::from("a"),
                        position: None
                    })],
                    position: None
                }),],
                position: None,
                spread: false,
                checked: None
            }),
            &Options {
                list_item_indent: IndentOptions::Mixed,
                ..Default::default()
            }
        )
        .unwrap(),
        "- a\n",
        "should use one space after the bullet for `list_item_indent: \"IndentOptions::Mixed\"`, when the item is not spread"
    );

    assert_eq!(
        to_md_with_opts(
            &Node::ListItem(ListItem {
                children: vec![Node::Paragraph(Paragraph {
                    children: vec![Node::Text(Text {
                        value: String::from("a"),
                        position: None
                    })],
                    position: None
                }),
                Node::ThematicBreak(ThematicBreak { position: None })],
                position: None,
                spread: true,
                checked: None
            }),
            &Options {
                list_item_indent: IndentOptions::Mixed,
                ..Default::default()
            }
        )
        .unwrap(),
        "-   a\n\n    ***\n",
        "should use a tab stop of spaces after the bullet for `list_item_indent: \"IndentOptions::Mixed\"`, when the item is spread"
    );

    assert_eq!(
        to(&Node::ListItem(ListItem {
            children: vec![
                Node::Paragraph(Paragraph {
                    children: vec![Node::Text(Text {
                        value: String::from("a"),
                        position: None
                    })],
                    position: None
                }),
                Node::ThematicBreak(ThematicBreak { position: None }),
            ],
            position: None,
            spread: false,
            checked: None
        }))
        .unwrap(),
        "- a\n  ***\n",
        "should not use blank lines between child blocks for items w/ `spread: false`"
    );

    assert_eq!(
        to_md_with_opts(
            &create_list(create_list(create_list::<Option<Node>>(None))),
            &Options {
                bullet: '*',
                bullet_other: '+',
                ..Default::default()
            }
        )
        .unwrap(),
        "* * +\n",
        "should support `bullet_other`"
    );

    assert_eq!(
        to_md_with_opts(
            &create_list(create_list(create_list::<Option<Node>>(None))),
            &Options {
                bullet: '-',
                ..Default::default()
            }
        )
        .unwrap(),
        "- - *\n",
        "should default to an `bullet_other` different from `bullet` (1)"
    );

    assert_eq!(
        to_md_with_opts(
            &create_list(create_list(create_list::<Option<Node>>(None))),
            &Options {
                bullet: '*',
                ..Default::default()
            }
        )
        .unwrap(),
        "* * -\n",
        "should default to an `bullet_other` different from `bullet` (2)"
    );

    assert_eq!(
        to(&Node::List(List {
            children: vec![
                Node::ListItem(ListItem {
                    children: vec![Node::Paragraph(Paragraph {
                        children: vec![Node::Text(Text {
                            value: String::from("a"),
                            position: None
                        })],
                        position: None
                    }),],
                    position: None,
                    spread: false,
                    checked: None
                }),
                Node::ListItem(ListItem {
                    children: vec![Node::ThematicBreak(ThematicBreak { position: None })],
                    position: None,
                    spread: false,
                    checked: None
                })
            ],
            position: None,
            ordered: false,
            start: None,
            spread: false
        }))
        .unwrap(),
        "- a\n- ***\n",
        "should use a different bullet than a thematic rule marker, if the first child of a list item is a thematic break (2)"
    );

    assert_eq!(
        to(&create_list(create_list::<Option<Node>>(None))).unwrap(),
        "- -\n",
        "should *not* use a different bullet for an empty list item in two lists"
    );

    assert_eq!(
        to(&create_list(create_list(create_list::<Option<Node>>(None)))).unwrap(),
        "- - *\n",
        "should use a different bullet for an empty list item in three lists (1)"
    );

    assert_eq!(
        to(&Node::List(List {
            children: vec![
                Node::ListItem(ListItem {
                    children: vec![],
                    position: None,
                    spread: false,
                    checked: None
                }),
                Node::ListItem(ListItem {
                    children: vec![create_list(create_list::<Option<Node>>(None))],
                    position: None,
                    spread: false,
                    checked: None
                })
            ],
            position: None,
            ordered: false,
            start: None,
            spread: false
        }))
        .unwrap(),
        "-\n- - *\n",
        "should use a different bullet for an empty list item in three lists (2)"
    );

    assert_eq!(
        to_md_with_opts(
            &create_list(create_list(create_list::<Option<Node>>(None))),
            &Options {
                bullet: '+',
                ..Default::default()
            }
        )
        .unwrap(),
        "+ + +\n",
        "should not use a different bullet for an empty list item in three lists if `bullet` isn’t a thematic rule marker"
    );

    assert_eq!(
        to(&create_list(create_list(create_list(create_list::<
            Option<Node>,
        >(None)))))
        .unwrap(),
        "- - - *\n",
        "should use a different bullet for an empty list item in four lists"
    );

    assert_eq!(
        to(&create_list(create_list(create_list(create_list(
            create_list::<Option<Node>>(None)
        )))))
        .unwrap(),
        "- - - - *\n",
        "should use a different bullet for an empty list item in five lists"
    );

    assert_eq!(
        to(&create_list(create_list(vec![
            create_list(Node::Paragraph(Paragraph {
                children: vec![Node::Text(Text {
                    value: String::from("a"),
                    position: None
                })],
                position: None
            })),
            create_list::<Option<Node>>(None)
        ])))
        .unwrap(),
        "- - - a\n    *\n",
        "should not use a different bullet for an empty list item at non-head in two lists"
    );

    assert_eq!(
        to_md_with_opts(
            &Node::List(List {
                children: vec![Node::ListItem(ListItem {
                    children: vec![],
                    position: None,
                    spread: false,
                    checked: None
                })],
                position: None,
                ordered: true,
                start: None,
                spread: false
            }),
            &Options {
                bullet_ordered: ')',
                ..Default::default()
            }
        )
        .unwrap(),
        "1)\n",
        "should support `bullet_ordered`"
    );

    assert_eq!(
        to_md_with_opts(
            &Node::Root(Root {
                children: vec![
                    Node::List(List {
                        children: vec![Node::ListItem(ListItem {
                            children: vec![],
                            position: None,
                            spread: false,
                            checked: None
                        })],
                        position: None,
                        ordered: true,
                        start: None,
                        spread: false
                    }),
                    Node::List(List {
                        children: vec![Node::ListItem(ListItem {
                            children: vec![],
                            position: None,
                            spread: false,
                            checked: None
                        })],
                        position: None,
                        ordered: true,
                        start: None,
                        spread: false
                    }),
                ],
                position: None
            }),
            &Options {
                bullet_ordered: ')',
                ..Default::default()
            }
        )
        .unwrap(),
        "1)\n\n1.\n",
        "should use a different bullet for adjacent ordered lists"
    );
}

#[test]
fn serializes_checked_and_unchecked_task_list_items() {
    let item = |checked| {
        Node::ListItem(ListItem {
            children: vec![Node::Paragraph(Paragraph {
                children: vec![Node::Text(Text {
                    value: String::from("a task"),
                    position: None,
                })],
                position: None,
            })],
            position: None,
            spread: false,
            checked: Some(checked),
        })
    };

    assert_eq!(to(&item(true)).unwrap(), "- [x] a task\n");
    assert_eq!(to(&item(false)).unwrap(), "- [ ] a task\n");
}

#[test]
fn rejects_an_invalid_bullet_marker() {
    let item = Node::ListItem(ListItem {
        children: vec![],
        position: None,
        spread: false,
        checked: None,
    });
    let error = to_md_with_opts(
        &item,
        &Options {
            bullet: 'x',
            ..Options::default()
        },
    )
    .expect_err("unsupported list markers should be rejected");

    assert_eq!(error.rule_id, "unexpected-marker");
    // An item written alone checks its other bullet and its rule as its list does, which chooses
    // its bullet by them (#608).
    let document = Document::parse(String::from("- a\n"), &ParseOptions::default()).unwrap();
    let list = document.children(document.root()).next().unwrap();
    let item = document.children(list).next().unwrap();
    for (options, rule_id) in [
        (
            Options {
                bullet: '*',
                bullet_other: 'x',
                ..Options::default()
            },
            "unexpected-marker",
        ),
        (
            Options {
                bullet: '*',
                bullet_other: '*',
                ..Options::default()
            },
            "bullet-match-bullet_other",
        ),
        (
            Options {
                rule: 'x',
                ..Options::default()
            },
            "unexpected-marker",
        ),
    ] {
        let whole = to_markdown_with_options(&document, &options).unwrap_err();
        let alone = support::fixture::to_markdown_node(&document, item, &options).unwrap_err();
        assert_eq!(whole.rule_id, rule_id);
        assert_eq!(alone.rule_id, rule_id);
    }
    // An ordered item's marker is chosen by neither, so one written alone accepts them invalid,
    // as its list does.
    let document = Document::parse(String::from("1. a\n"), &ParseOptions::default()).unwrap();
    let list = document.children(document.root()).next().unwrap();
    let item = document.children(list).next().unwrap();
    let options = Options {
        bullet: '*',
        bullet_other: 'x',
        rule: 'x',
        ..Options::default()
    };
    assert_eq!(
        to_markdown_with_options(&document, &options).unwrap(),
        "1. a\n"
    );
    assert_eq!(
        support::fixture::to_markdown_node(&document, item, &options).unwrap(),
        "1. a\n"
    );
}

trait IntoVecNode {
    fn into_vec(self) -> Vec<Node>;
}

impl IntoVecNode for Node {
    fn into_vec(self) -> Vec<Node> {
        vec![self]
    }
}

impl IntoVecNode for Option<Node> {
    fn into_vec(self) -> Vec<Node> {
        self.map(|n| vec![n]).unwrap_or_default()
    }
}

impl IntoVecNode for Vec<Node> {
    fn into_vec(self) -> Vec<Node> {
        self
    }
}

fn create_list<T>(d: T) -> Node
where
    T: IntoVecNode,
{
    Node::List(List {
        children: vec![Node::ListItem(ListItem {
            children: d.into_vec(),
            position: None,
            spread: false,
            checked: None,
        })],
        position: None,
        ordered: false,
        start: None,
        spread: false,
    })
}

/// Assert that serializing the document `build` makes takes linear time with each of `options`.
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
fn task_item_after_definitions(size: usize) -> Document<String> {
    let mut document = Document::parse(String::new(), &ParseOptions::gfm()).unwrap();
    let root = document.root();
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
                checked: Some(true),
                spread: false,
            }),
        )
        .unwrap();
    for index in 0..size {
        document
            .append_child(
                item,
                EventKind::Definition {
                    // Each its own label, as an edit adds no second definition of one.
                    label: Value::from(format!("a{}", index)),
                    destination: Value::Literal("/u"),
                    title: None,
                },
            )
            .unwrap();
    }
    for _ in 0..4 * size {
        let paragraph = document
            .append_child(item, EventKind::Start(Tag::Paragraph))
            .unwrap();
        document
            .append_child(paragraph, EventKind::Text(Value::Literal(" a")))
            .unwrap();
    }
    document
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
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
                fences: false,
                list_item_indent: IndentOptions::Mixed,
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
fn writes_task_markers_outside_the_item_being_written() {
    let parse = ParseOptions::gfm();
    let options = Options::default();
    // The marker of a task item belongs to the item, which writes it, with the whitespace after
    // it, which is the marker's syntax, so its paragraph written on its own is its text alone.
    let document = Document::parse("- [x] a\n", &parse).unwrap();
    let paragraph = document
        .descendants(document.root())
        .find(|&id| {
            matches!(
                document.node(id).unwrap().kind,
                EventKind::Start(Tag::Paragraph { .. })
            )
        })
        .unwrap();
    assert_eq!(
        support::fixture::to_markdown_node(&document, paragraph, &options).unwrap(),
        "a\n"
    );
}

/// The HTML of paragraph `id` in `document`, rendered on its own, without the `<p>` that a
/// paragraph of a tight item does not have.
fn rendered<S: AsRef<str>>(document: &Document<S>, id: base_markdown::NodeId) -> String {
    let mut html = String::new();
    document
        .resolve()
        .render_node(id, &Default::default(), &mut html)
        .unwrap();
    let html = html.trim_end();
    let html = html.strip_prefix("<p>").unwrap_or(html);
    html.strip_suffix("</p>").unwrap_or(html).to_owned()
}

/// The paragraph of the first item of `document`.
fn first_paragraph<S: AsRef<str>>(document: &Document<S>) -> base_markdown::NodeId {
    document
        .descendants(document.root())
        .find(|&id| {
            matches!(
                document.node(id).unwrap().kind,
                EventKind::Start(Tag::Paragraph { .. })
            )
        })
        .unwrap()
}

#[test]
fn writes_a_task_paragraph_alone_with_the_space_after_its_marker() {
    let parse = ParseOptions::gfm();
    let options = Options::default();
    // The item writes its marker and the space after it, which is the marker's syntax, so a task
    // paragraph or its text written on its own writes the whitespace that the text starts with
    // after that space, which it reads back with.
    for (source, item, paragraph, text) in [
        // The spaces after the marker are its syntax, and an encoded one is text.
        ("- [x]    x\n", "- [x] x\n", "x\n", "x"),
        (
            "- [x] &#x20;  x\n",
            "- [x] &#x20;  x\n",
            "&#x20;  x\n",
            "&#x20;",
        ),
        ("- [ ] t\n", "- [ ] t\n", "t\n", "t"),
    ] {
        let document = Document::parse(source, &parse).unwrap();
        let id = first_paragraph(&document);
        let first = document.children(id).next().unwrap();
        assert_eq!(
            support::fixture::to_markdown_node(&document, id, &options).unwrap(),
            paragraph,
            "{source:?}"
        );
        assert_eq!(
            support::fixture::to_markdown_node(&document, first, &options).unwrap(),
            text,
            "{source:?}"
        );
        let read = Document::parse(paragraph, &parse).unwrap();
        assert_eq!(
            rendered(&read, first_paragraph(&read)),
            rendered(&document, id),
            "{source:?}"
        );
        // The item writes the marker and the space after it.
        assert_eq!(
            to_markdown_with_options(&document, &options).unwrap(),
            item,
            "{source:?}"
        );
    }
    // A task paragraph that starts with a soft break is written after the marker as it is, but on
    // its own its line ending starts it, before inline HTML that would otherwise start a line
    // indented four spaces, as indented code.
    let mut document = Document::parse("- [ ] t\n", &parse).unwrap();
    let id = first_paragraph(&document);
    document.extract_children(id).unwrap();
    document
        .append_child(id, EventKind::SoftBreak(Value::Literal("\n")))
        .unwrap();
    document
        .append_child(
            id,
            EventKind::Html {
                value: Value::Literal("<!-- c -->"),
                block: false,
            },
        )
        .unwrap();
    let output = support::fixture::to_markdown_node(&document, id, &options).unwrap();
    let read = Document::parse(output.as_str(), &parse).unwrap();
    assert_eq!(
        rendered(&read, first_paragraph(&read)),
        rendered(&document, id),
        "{output:?}"
    );
}

#[test]
fn writes_the_only_item_of_a_loose_list_spread() {
    let mut document = Document::parse(String::new(), &ParseOptions::default()).unwrap();
    let root = document.root();
    let list = document
        .append_child(
            root,
            EventKind::Start(Tag::List {
                start: None,
                tight: false,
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
    for tag in [Tag::Paragraph, Tag::Heading(1)] {
        let block = document.append_child(item, EventKind::Start(tag)).unwrap();
        document
            .append_child(block, EventKind::Text(Value::Literal("a")))
            .unwrap();
    }
    // A list holds only items, so no separator can follow the item.
    assert!(document
        .append_child(
            list,
            EventKind::Separator {
                value: Value::Literal("\n"),
                conditional: false,
            },
        )
        .is_err());
    assert_eq!(
        to_markdown_with_options(&document, &Options::default()).unwrap(),
        "- a\n\n  # a\n"
    );
}

/// An item written alone (`to_markdown_node`) is written without its list, so it is not written
/// spread to show the list loose, as the whole document writes it, but as its own joins and the
/// spread it records say, and reads back with that spread: here a list made loose by an edit, of
/// one item of two blocks that records none, which it read the items of the list to find (#594).
#[test]
fn an_item_written_alone_is_not_spread_to_show_its_list_loose() {
    let parse = ParseOptions::default();
    let mut document = Document::parse(String::from("- a\n  # a\n"), &parse).unwrap();
    let list = document.children(document.root()).next().unwrap();
    document
        .set_kind(
            list,
            EventKind::Start(Tag::List {
                start: None,
                tight: false,
            }),
        )
        .unwrap();
    let item = document.children(list).next().unwrap();
    assert_eq!(
        to_markdown_with_options(&document, &Options::default()).unwrap(),
        "- a\n\n  # a\n"
    );
    let alone = support::fixture::to_markdown_node(&document, item, &Options::default()).unwrap();
    assert_eq!(alone, "- a\n  # a\n");
    let read = Document::parse(alone.as_str(), &parse).unwrap();
    let read_item = read
        .descendants(read.root())
        .find(|&id| {
            matches!(
                read.node(id).unwrap().kind,
                EventKind::Start(Tag::Item { .. })
            )
        })
        .unwrap();
    assert_eq!(
        read.node(read_item).unwrap().kind,
        EventKind::Start(Tag::Item {
            checked: None,
            spread: false
        })
    );
}

/// An item written alone (`to_markdown_node`) takes its bullet by the rule a list takes its
/// items' bullets by, from its own first line, as no list writes it: a bullet that is the rule's
/// character, before an item that starts with a rule, as `* ***`, or one that would make a line of
/// its code written indented a thematic break, as `*     ***`, is ruled out, so it reads back as
/// the item, where it read back as a thematic break (#608), and as writing its list writes it.
#[test]
fn an_item_written_alone_takes_no_bullet_that_makes_its_first_line_a_rule() {
    use base_markdown::MarkdownOptions;
    let parse = ParseOptions::default();
    for (source, bullet, rule, fences, alone) in [
        ("- ***\n", '*', '*', true, "- ***\n"),
        ("- ***\n", '-', '-', true, "* ---\n"),
        ("- ***\n", '+', '*', true, "+ ***\n"),
        ("- ___\n", '*', '*', true, "- ***\n"),
        ("-   ***\n", '*', '*', true, "- ***\n"),
        ("-\n  ***\n", '*', '*', true, "- ***\n"),
        ("- - ***\n", '*', '*', true, "- ***\n"),
        ("-     ***\n", '*', '-', false, "-     ***\n"),
        ("-     ***\n", '-', '-', false, "-     ***\n"),
        ("*     ---\n", '-', '-', false, "*     ---\n"),
    ] {
        let options = MarkdownOptions {
            bullet,
            rule,
            fences,
            ..MarkdownOptions::default()
        };
        let mut document = Document::parse(String::from(source), &parse).unwrap();
        document.normalize();
        let item = document
            .descendants(document.root())
            .filter(|&id| {
                matches!(
                    document.node(id).unwrap().kind,
                    EventKind::Start(Tag::Item { .. })
                )
            })
            .last()
            .unwrap();
        let written = support::fixture::to_markdown_node(&document, item, &options).unwrap();
        assert_eq!(written, alone, "{source:?} {bullet} {rule}");
        let read = Document::parse(written.as_str(), &parse).unwrap();
        let list = read
            .children(read.root())
            .find(|&id| !matches!(read.node(id).unwrap().kind, EventKind::Separator { .. }))
            .unwrap();
        assert!(
            matches!(
                read.node(list).unwrap().kind,
                EventKind::Start(Tag::List { .. })
            ),
            "{:?}",
            written
        );
        // A list of this one item is written as the item alone, but for the nested one.
        if !source.starts_with("- - ") {
            assert_eq!(
                support::fixture::to_markdown_with_options(&document, &options).unwrap(),
                written
            );
        }
    }
}

/// A block of a tight item, before the block `next` builds after it and an item `q`.
enum Before {
    Definition(&'static str),
    Paragraph,
    /// A block quote holding a definition.
    Quote,
    /// A list of one item holding a definition.
    List,
}

/// Writes a tight list whose first item holds `before` and the block `next` adds to it, then
/// checks the Markdown reads back as the same tree, with the list tight, and writes the same.
fn assert_tight_join(
    before: Before,
    next: impl Fn(&mut Document<String>, base_markdown::NodeId),
    options: &Options,
    expected: &str,
) {
    assert_join(true, before, next, options, expected);
}

/// Writes a list whose first item holds `before` and the block `next` adds to it, then, when the
/// list is `tight`, an item `q`. A loose list has only that first item, which is written spread.
/// Checks the Markdown reads back as the same tree, with the same spread, and writes the same.
fn assert_join(
    tight: bool,
    before: Before,
    next: impl Fn(&mut Document<String>, base_markdown::NodeId),
    options: &Options,
    expected: &str,
) {
    let mut document = Document::parse(String::new(), &ParseOptions::default()).unwrap();
    let root = document.root();
    let list = document
        .append_child(root, EventKind::Start(Tag::List { start: None, tight }))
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
    let definition = |destination| EventKind::Definition {
        label: Value::Literal("c"),
        destination: Value::Literal(destination),
        title: None,
    };
    match before {
        Before::Definition(destination) => {
            document
                .append_child(item, definition(destination))
                .unwrap();
        }
        Before::Paragraph => {
            let paragraph = document
                .append_child(item, EventKind::Start(Tag::Paragraph))
                .unwrap();
            document
                .append_child(paragraph, EventKind::Text(Value::Literal("a")))
                .unwrap();
        }
        Before::Quote | Before::List => {
            let (tag, inner) = match before {
                Before::Quote => (Tag::BlockQuote, None),
                _ => (
                    Tag::List {
                        start: None,
                        tight: true,
                    },
                    Some(Tag::Item {
                        checked: None,
                        spread: false,
                    }),
                ),
            };
            let mut container = document.append_child(item, EventKind::Start(tag)).unwrap();
            if let Some(inner) = inner {
                container = document
                    .append_child(container, EventKind::Start(inner))
                    .unwrap();
            }
            document.append_child(container, definition("/u")).unwrap();
        }
    }
    next(&mut document, item);
    if tight {
        let item = document
            .append_child(
                list,
                EventKind::Start(Tag::Item {
                    checked: None,
                    spread: false,
                }),
            )
            .unwrap();
        let paragraph = document
            .append_child(item, EventKind::Start(Tag::Paragraph))
            .unwrap();
        document
            .append_child(paragraph, EventKind::Text(Value::Literal("q")))
            .unwrap();
    }
    document.normalize();
    let markdown = to_markdown_with_options(&document, options).unwrap();
    assert_eq!(markdown, expected);
    let mut reparsed = Document::parse(markdown.clone(), &ParseOptions::default()).unwrap();
    reparsed.normalize();
    assert_eq!(canonical(&reparsed), canonical(&document), "{markdown:?}");
    assert_eq!(
        to_markdown_with_options(&reparsed, options).unwrap(),
        markdown
    );
}

fn add_block(
    tag: Tag<'static>,
    text: &'static str,
) -> impl Fn(&mut Document<String>, base_markdown::NodeId) {
    move |document, item| {
        let block = document
            .append_child(item, EventKind::Start(tag.clone()))
            .unwrap();
        document
            .append_child(block, EventKind::Text(Value::Literal(text)))
            .unwrap();
    }
}

#[test]
fn escapes_a_title_after_an_untitled_definition_in_a_tight_item() {
    // Joined to a definition without a title by one line ending, a paragraph or setext heading
    // starting with `"`, `'` or `(` would read back as its title (#173). A blank line would make
    // the list loose, so the character is escaped. Text that would not read as a title is not. A
    // heading with a line ending in its text is written setext there.
    let paragraph = Tag::Paragraph;
    let tight_definitions = Options {
        tight_definitions: true,
        ..Options::default()
    };
    for (destination, text, expected) in [
        ("/u", "\"x\"", "- [c]: /u\n  \\\"x\"\n- q\n"),
        ("/u", "'x'", "- [c]: /u\n  \\'x'\n- q\n"),
        ("/u", "(x)", "- [c]: /u\n  \\(x)\n- q\n"),
        ("/u", "\"x\ny\"", "- [c]: /u\n  \\\"x&#xA;y\"\n- q\n"),
        ("", "\"x\"", "- [c]: <>\n  \\\"x\"\n- q\n"),
        ("/u", "\"x\" y", "- [c]: /u\n  \"x\" y\n- q\n"),
    ] {
        for options in [&Options::default(), &tight_definitions] {
            assert_tight_join(
                Before::Definition(destination),
                add_block(paragraph.clone(), text),
                options,
                expected,
            );
        }
    }
    assert_tight_join(
        Before::Definition("/u"),
        add_block(Tag::Heading(1), "\"x\ny\""),
        &Options::default(),
        "- [c]: /u\n  # \"x&#xA;y\"\n- q\n",
    );
}

#[test]
fn fences_code_joined_by_a_line_ending_to_text_in_a_tight_item() {
    // Indented code after a definition or paragraph, or a container ending in one, would continue
    // it, lazily through the container, and `<!---->` would make the list loose (#173).
    let options = Options {
        fences: false,
        ..Options::default()
    };
    let code = |document: &mut Document<String>, item| {
        document
            .append_child(
                item,
                EventKind::CodeBlock {
                    value: Value::Literal("x"),
                    info: None,
                    fence: None,
                    unclosed: false,
                },
            )
            .unwrap();
    };
    for (before, expected) in [
        (
            Before::Definition("/u"),
            "- [c]: /u\n  ```\n  x\n  ```\n- q\n",
        ),
        (Before::Paragraph, "- a\n  ```\n  x\n  ```\n- q\n"),
        (Before::Quote, "- > [c]: /u\n  ```\n  x\n  ```\n- q\n"),
        (Before::List, "- - [c]: /u\n  ```\n  x\n  ```\n- q\n"),
    ] {
        assert_tight_join(before, code, &options, expected);
    }
}

#[test]
fn indents_code_after_text_in_an_item_written_spread() {
    // The only item of a loose list is written spread, so a blank line ends the text before the
    // code, which stays indented: fenced, it would read back as an item recording spread and be
    // written indented the second time (#184).
    let options = Options {
        fences: false,
        ..Options::default()
    };
    let code = |value: &'static str| {
        move |document: &mut Document<String>, item| {
            document
                .append_child(
                    item,
                    EventKind::CodeBlock {
                        value: Value::Literal(value),
                        info: None,
                        fence: None,
                        unclosed: false,
                    },
                )
                .unwrap();
        }
    };
    for (before, expected) in [
        (Before::Paragraph, "- a\n\n      x\n"),
        (Before::Definition("/u"), "- [c]: /u\n\n      x\n"),
        (Before::Quote, "- > [c]: /u\n\n      x\n"),
    ] {
        assert_join(false, before, code("x"), &options, expected);
    }
    // Of two code blocks, the first is fenced, as the second written indented would continue
    // it (#157), and the item is written spread, which reads back the same.
    let mut document = Document::parse(String::new(), &ParseOptions::default()).unwrap();
    let root = document.root();
    let list = document
        .append_child(
            root,
            EventKind::Start(Tag::List {
                start: None,
                tight: false,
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
    let paragraph = document
        .append_child(item, EventKind::Start(Tag::Paragraph))
        .unwrap();
    document
        .append_child(paragraph, EventKind::Text(Value::Literal("a")))
        .unwrap();
    code("x")(&mut document, item);
    code("y")(&mut document, item);
    document.normalize();
    let markdown = to_markdown_with_options(&document, &options).unwrap();
    assert_eq!(markdown, "- a\n\n  ```\n  x\n  ```\n\n      y\n");
    let mut reparsed = Document::parse(markdown.clone(), &ParseOptions::default()).unwrap();
    reparsed.normalize();
    assert_eq!(
        to_markdown_with_options(&reparsed, &options).unwrap(),
        markdown
    );
    // A parsed loose item keeps its code indented.
    let source = "- a\n\n      x\n\n- b\n";
    let mut document = Document::parse(source.to_string(), &ParseOptions::default()).unwrap();
    document.normalize();
    assert_eq!(
        to_markdown_with_options(&document, &options).unwrap(),
        source
    );
}

#[test]
fn indented_code_that_starts_an_item_follows_its_marker_by_one_space() {
    use base_markdown::MarkdownOptions;
    use support::round_trip::{round_trip, Outcome};
    // Indented code that starts an item puts the item's content one column after its marker,
    // whatever the padding, so the padding before the code is one space under any indent
    // option, and the code's four columns follow it (#277). Fenced code keeps the padding.
    let options = |list_item_indent, fences| MarkdownOptions {
        list_item_indent,
        fences,
        ..MarkdownOptions::default()
    };
    for (source, indent, fences, written) in [
        ("-     a\n", IndentOptions::Tab, false, "-     a\n"),
        ("1.     code\n", IndentOptions::Tab, false, "1.     code\n"),
        (
            "- a\n\n-     b\n\n  c\n",
            IndentOptions::Mixed,
            false,
            "-   a\n\n-     b\n\n  c\n",
        ),
        (
            "-     a\n",
            IndentOptions::Tab,
            true,
            "-   ```\n    a\n    ```\n",
        ),
    ] {
        let options = options(indent, fences);
        let mut document = Document::parse(source, &ParseOptions::default()).unwrap();
        document.normalize();
        assert_eq!(
            to_markdown_with_options(&document, &options).unwrap(),
            written,
            "{:?}",
            source
        );
        assert!(
            matches!(round_trip(document, &options, false), Outcome::Pass),
            "{:?}",
            source
        );
    }
}

#[test]
fn escapes_a_delimiter_row_under_a_task_paragraph_headed_with_its_checkbox() {
    use support::round_trip::{round_trip, Outcome};
    // The parser reads a task item's checkbox on its paragraph's first line, so a line after it
    // is judged as a delimiter row under the line with the checkbox (#370).
    for (source, written) in [
        ("- [ ] |\n| - |\n", "- [ ] |\n  \\| - |\n"),
        ("- [ ] |x\n  \\-|-\n", "- [ ] |x\n  \\-|-\n"),
        ("- [ ] |x\n      \\-|-\n", "- [ ] |x\n  \\-|-\n"),
        // The writer writes the separator as a space, whatever the source had (#199).
        ("- [x]\t|x\n  \\-|-\n", "- [x] |x\n  \\-|-\n"),
        ("> 1. [ ] |x\n>    \\-|-\n", "> 1. [ ] |x\n>    \\-|-\n"),
        // A line that is no delimiter row under it is written as it is.
        ("- [ ] |x\n  -|-|-\n", "- [ ] |x\n  -|-|-\n"),
    ] {
        for options in [ParseOptions::default(), ParseOptions::gfm()] {
            let mut document = Document::parse(source, &options).unwrap();
            document.normalize();
            assert_eq!(
                support::fixture::to_markdown(&document).unwrap(),
                written,
                "{:?}",
                source
            );
            assert!(
                matches!(
                    round_trip(document, &base_markdown::MarkdownOptions::default(), false),
                    Outcome::Pass
                ),
                "{:?}",
                source
            );
        }
    }
}

#[test]
fn an_item_of_a_tight_list_writes_no_blank_line_that_a_block_took_in() {
    use base_markdown::MarkdownOptions;
    use support::round_trip::{round_trip, Outcome};
    // A blank line that an HTML block of kinds 1–5 takes in, at the end of a footnote definition
    // in an item, leaves the list tight and the item not spread, as a footnote definition passes on
    // no blank line its block took last, as in cmark-gfm (#285), so its joins are single line
    // endings, where a blank line would make the list loose, under any indent option (#287).
    for (source, written) in [
        (
            "- a\n  [^1]: <!X\n\n  b\n",
            "- a\n  [^1]: <!X\n      \n  b\n",
        ),
        (
            "- a\n  > b\n  [^1]: <pre>\n\n  <pre>\n- c\n",
            "- a\n  > b\n  [^1]: <pre>\n      \n  <pre>\n- c\n",
        ),
        (
            "- a\n   > 1. a\n   > \n   > 2. b\n  [^1]: <!X\n\n\t <pre>\n\n",
            "- a\n  > 1. a\n  >\n  > 2. b\n  [^1]: <!X\n      \n     <pre>\n  \n",
        ),
    ] {
        for indent in [IndentOptions::One, IndentOptions::Tab, IndentOptions::Mixed] {
            let options = MarkdownOptions {
                list_item_indent: indent,
                ..MarkdownOptions::default()
            };
            let mut document = Document::parse(source, &ParseOptions::default()).unwrap();
            document.normalize();
            let list = document.children(document.root()).next().unwrap();
            let item = document.children(list).next().unwrap();
            assert!(
                matches!(
                    document.node(list).unwrap().kind,
                    base_markdown::stream::EventKind::Start(base_markdown::stream::Tag::List {
                        tight: true,
                        ..
                    })
                ) && matches!(
                    document.node(item).unwrap().kind,
                    base_markdown::stream::EventKind::Start(base_markdown::stream::Tag::Item {
                        spread: false,
                        ..
                    })
                ),
                "{:?} is tight with an item that records no spread",
                source
            );
            if indent == IndentOptions::One {
                assert_eq!(
                    to_markdown_with_options(&document, &options).unwrap(),
                    written,
                    "{:?}",
                    source
                );
            }
            assert!(
                matches!(round_trip(document, &options, false), Outcome::Pass),
                "{:?} {:?}",
                source,
                indent
            );
        }
    }
    // A nested list whose item ends in such a block passes its blank line on, so the list
    // around it reads loose, as in cmark (#285), and round trips so.
    for source in [
        "- a\n  - <!X\n\n  b\n",
        "- a\n  > b\n  - <pre>\n\n  <pre>\n- c\n",
        "- a\n   > 1. a\n   > \n   > 2. b\n  10.   <!X\n\n\t <pre>\n\n",
    ] {
        let document = Document::parse(source, &ParseOptions::default()).unwrap();
        let list = document.children(document.root()).next().unwrap();
        assert!(
            matches!(
                document.node(list).unwrap().kind,
                base_markdown::stream::EventKind::Start(base_markdown::stream::Tag::List {
                    tight: false,
                    ..
                })
            ),
            "{:?}",
            source
        );
        assert!(
            matches!(
                round_trip(document, &MarkdownOptions::default(), false),
                Outcome::Pass
            ),
            "{:?}",
            source
        );
    }
}

/// The whitespace after a task's checkbox is the marker's syntax, not the paragraph's text, so a
/// task whose text is whitespace, or starts with a break, reads back as itself under every writer
/// option, unwrapped too, where a line ending in its text becomes a space, which is content and
/// keeps the checkbox (#199).
#[test]
fn task_items_round_trip_whatever_follows_the_checkbox() {
    use base_markdown::stream::{EventKind, Text as EventText};
    use base_markdown::LineWrapping;
    use support::round_trip::{round_trip, Outcome};
    let mut writer_options = Vec::new();
    for line_wrapping in [LineWrapping::Preserve, LineWrapping::Unwrap] {
        for (bullet, bullet_ordered) in [('-', '.'), ('*', ')'), ('+', '.')] {
            for list_item_indent in [IndentOptions::One, IndentOptions::Tab, IndentOptions::Mixed] {
                writer_options.push(Options {
                    line_wrapping,
                    bullet,
                    bullet_ordered,
                    list_item_indent,
                    ..Options::default()
                });
            }
        }
    }
    let pass = |outcome: Outcome| match outcome {
        Outcome::Pass => true,
        Outcome::Rejected => {
            eprintln!("rejected");
            false
        }
        Outcome::Unwritable(message) => {
            eprintln!("unwritable: {}", message.reason);
            false
        }
        Outcome::Fail(failure) => {
            eprintln!(
                "{}: {:?}\n  before {:?}\n  after  {:?}",
                failure.kind, failure.output, failure.before, failure.after
            );
            false
        }
    };
    for source in [
        "- [ ] &#xA;\n",
        "- [x]  &#9;&#xA;\n",
        "- [ ] \n  b\n",
        "- [ ]\n  b\n",
        "- [ ]  \n  b\n",
        "1. [x]   \na\n",
        "1. [ ]   \na\n",
        "- [ ] &#x20;\n",
        "- [ ] &#x20;a\n",
        "- [x] \\\n  a\n",
        "- [ ]\ta\n",
        "- [ ]\u{b}a\n",
        "- [ ]    x\n",
        "- [ ]   \n  b\n",
        "- [x] \t \n  b\n",
        "- [ ]   \\\n  b\n",
        "- [ ]  \t\u{b} \n  b\n",
        "- [ ] &#x20; \n  b\n",
        "> - [x] a  \n>   b\n",
    ] {
        let document = Document::parse(source, &ParseOptions::gfm()).unwrap();
        for options in &writer_options {
            assert!(
                pass(round_trip(document.clone(), options, false)),
                "{:?} {:?}",
                source,
                options
            );
        }
    }
    // Unwrapped, `&#xA;` is a space, which is content after the checkbox, so the task stays.
    let mut document = Document::parse("- [ ] &#xA;\n", &ParseOptions::gfm()).unwrap();
    document.normalize();
    let unwrap = Options {
        line_wrapping: LineWrapping::Unwrap,
        ..Options::default()
    };
    assert_eq!(
        support::fixture::to_markdown_with_options(&document, &unwrap).unwrap(),
        "- [ ] &#x20;\n"
    );
    // Built, a task paragraph of whitespace keeps its checkbox, and one of breaks alone loses it,
    // and either is written.
    let space = || EventKind::Text(EventText::Value(" ".to_owned().into()));
    let soft_break = || EventKind::SoftBreak(EventText::Literal("\n"));
    for children in [
        vec![space()],
        vec![EventKind::Text(EventText::Value("\t".to_owned().into()))],
        vec![soft_break()],
        vec![EventKind::HardBreak],
        vec![soft_break(), space()],
        vec![EventKind::HardBreak, space()],
    ] {
        let mut document = Document::parse("- [ ] a\n", &ParseOptions::gfm()).unwrap();
        let paragraph = first_paragraph(&document);
        let text = document.node(paragraph).unwrap().first_child().unwrap();
        document.detach(text).unwrap();
        for child in &children {
            document.append_child(paragraph, child.clone()).unwrap();
        }
        for options in &writer_options {
            assert!(
                pass(round_trip(document.clone(), options, true)),
                "{:?} {:?}",
                children,
                options
            );
        }
    }
}

#[test]
fn an_edited_item_of_a_tight_list_writes_no_blank_line_from_its_spread() {
    use base_markdown::MarkdownOptions;
    use support::round_trip::{round_trip, Outcome};
    // An item keeps the spread it records whatever blocks an edit detaches (#284) or appends
    // (#222), though no blank line is left between them; in a tight list, that spread writes no
    // blank line.
    let mut document =
        Document::parse("* - c\n    <div>\n  b\n  > d\n", &ParseOptions::default()).unwrap();
    let b = document
        .descendants(document.root())
        .find(|&id| {
            matches!(
                document.node(id).unwrap().kind,
                EventKind::Start(Tag::Paragraph { .. })
            ) && document.resolve().text_content(id) == "b"
        })
        .unwrap();
    document.detach(b).unwrap();
    document.normalize();
    assert_eq!(
        support::fixture::to_markdown(&document).unwrap(),
        "- - c\n    <div>\n  > d\n"
    );
    assert!(matches!(
        round_trip(document, &MarkdownOptions::default(), true),
        Outcome::Pass
    ));
    let mut document = Document::parse("a\n\n\n- [n]\n- x\n", &ParseOptions::default()).unwrap();
    let item = document
        .descendants(document.root())
        .find(|&id| {
            matches!(
                document.node(id).unwrap().kind,
                EventKind::Start(Tag::Item { .. })
            )
        })
        .unwrap();
    let paragraph = document.children(item).next().unwrap();
    let definition = document
        .append_child(
            item,
            EventKind::Definition {
                label: Value::Literal("b"),
                destination: Value::Literal("/m"),
                title: Some(Value::Literal("t")),
            },
        )
        .unwrap();
    document.detach(definition).unwrap();
    document.attach(item, definition, Some(paragraph)).unwrap();
    document.normalize();
    assert_eq!(
        support::fixture::to_markdown(&document).unwrap(),
        "a\n\n- [b]: /m \"t\"\n  [n]\n- x\n"
    );
    assert!(matches!(
        round_trip(document, &MarkdownOptions::default(), true),
        Outcome::Pass
    ));
}

/// A shortcut reference whose text is `x` or `X`, written first in the paragraph that starts an
/// item before whitespace or the paragraph's end, would read back as the item's checkbox, so it is
/// written collapsed there (#508). Before other text, after a task item's own checkbox, or under
/// CommonMark, it is written as a shortcut.
#[test]
fn writes_a_reference_that_would_read_as_a_checkbox_collapsed() {
    use support::round_trip::{round_trip, Outcome};
    for (source, options, written) in [
        (
            "[x]: /0\n\n- b [x]\n",
            ParseOptions::gfm(),
            "[x]: /0\n\n- [x][]\n",
        ),
        (
            "[X]: /0\n\n- b [X] c\n",
            ParseOptions::gfm(),
            "[X]: /0\n\n- [X][] c\n",
        ),
        (
            "[x]: /0\n\n1. b [x] c\n",
            ParseOptions::default(),
            "[x]: /0\n\n1. [x][] c\n",
        ),
        (
            "[x]: /0\n\n- [ ] b [x]\n",
            ParseOptions::gfm(),
            "[x]: /0\n\n- [ ] [x]\n",
        ),
        (
            "[x]: /0\n\n- b [x]a\n",
            ParseOptions::gfm(),
            "[x]: /0\n\n- [x]a\n",
        ),
        (
            "[x]: /0\n\n- b [x].\n",
            ParseOptions::gfm(),
            "[x]: /0\n\n- [x].\n",
        ),
        (
            "[x]: /0\n\n- b [x]\tc\n",
            ParseOptions::gfm(),
            "[x]: /0\n\n- [x][]\tc\n",
        ),
        (
            "[x]: /0\n\n- b [x]\n",
            ParseOptions::commonmark(),
            "[x]: /0\n\n- [x]\n",
        ),
    ] {
        let mut document = Document::parse(source.to_string(), &options).unwrap();
        let text = document
            .descendants(document.root())
            .find(|&id| {
                matches!(&document.node(id).unwrap().kind,
                    EventKind::Text(value) if value.resolve(document.source()).unwrap() == "b ")
            })
            .unwrap();
        document.detach(text).unwrap();
        document.normalize();
        assert_eq!(
            to_markdown_with_options(&document, &Options::default()).unwrap(),
            written,
            "{:?}",
            source
        );
        assert!(
            matches!(
                round_trip(document, &Options::default(), true),
                Outcome::Pass
            ),
            "{:?}",
            source
        );
    }
}

/// An item of a loose list that records no spread, whose block before its last ends in a blank
/// line that an HTML block of kinds 1–5 took in, is written spread: the parser records that blank
/// line as the item's spread, as it makes the list loose (#285), so the write is stable only if it
/// is written with a blank line between each of the item's blocks, as an item that records spread.
#[test]
fn an_item_whose_block_ends_in_a_blank_line_an_html_block_took_in_is_written_spread() {
    use base_markdown::MarkdownOptions;
    use support::round_trip::{round_trip, Outcome};
    for (source, expected) in [
        (
            "- a\n\n- <pre>\n  </pre>\n\n  -\n      <PRE>\n    \n  z\n",
            "- a\n\n- <pre>\n  </pre>\n\n  -\n      <PRE>\n    \n  z\n",
        ),
        (
            "-\n\n- [x]: /2\n\n  - <!-- c\n    \n  1. a\n\n  <pre>\n",
            "-\n\n- [x]: /2\n\n  - <!-- c\n    \n  1. a\n\n  <pre>\n",
        ),
    ] {
        let mut document = Document::parse(source, &ParseOptions::gfm()).unwrap();
        let list = document.children(document.root()).next().unwrap();
        let item = document
            .children(list)
            .filter(|&id| {
                matches!(
                    document.node(id).unwrap().kind,
                    EventKind::Start(Tag::Item { .. })
                )
            })
            .nth(1)
            .unwrap();
        assert!(
            matches!(
                document.node(item).unwrap().kind,
                EventKind::Start(Tag::Item { spread: true, .. })
            ),
            "{:?}",
            source
        );
        document
            .set_kind(
                item,
                EventKind::Start(Tag::Item {
                    checked: None,
                    spread: false,
                }),
            )
            .unwrap();
        document.normalize();
        assert_eq!(
            support::fixture::to_markdown(&document).unwrap(),
            expected,
            "{:?}",
            source
        );
        assert!(
            matches!(
                round_trip(document, &MarkdownOptions::default(), false),
                Outcome::Pass
            ),
            "{:?}",
            source
        );
    }
}

/// An item that starts with a blank line cannot interrupt a paragraph, so the first item of a
/// list on the line after a paragraph or definition does not start with one, but where the two
/// are joined by a blank line, outside lists and in an item that records spread, it can, as an
/// item that holds a list whose item starts with indented HTML must (#490).
#[test]
fn an_item_after_a_blank_line_after_a_paragraph_can_start_with_one() {
    use support::round_trip::{round_trip, Outcome};
    for source in [
        "x\n\n-\n   -\n    <b>\n",
        "[d]: /u\n\n-\n   -\n    <b>\n",
        "> x\n>\n> -\n>    -\n>     <b>\n",
        "- x\n\n  -\n     -\n      <b>\n",
        "x\n\n-\n   -\n    <b>\n\ny\n",
    ] {
        for options in [ParseOptions::default(), ParseOptions::commonmark()] {
            let document = Document::parse(source, &options).unwrap();
            assert!(
                matches!(
                    round_trip(document, &Default::default(), false),
                    Outcome::Pass
                ),
                "{:?}",
                source
            );
        }
    }
}

/// An item whose first block is a list whose first item must start with a blank line, before an
/// HTML block with as much indentation as that item's content, must start with one too: on its own
/// first line, that item's content would take the HTML block's line, as in `- -\n    <b>`. So it
/// cannot interrupt a paragraph, and the first item of a loose list that holds just a paragraph and
/// such a list is spread, which `Document::normalize` settles as the writer writes it, rather than
/// refused, as it was where the item recorded no spread.
#[test]
fn an_item_whose_list_takes_its_html_starts_with_a_blank_line() {
    use base_markdown::InsertOptions;
    use support::round_trip::{round_trip, Outcome};
    let gfm = ParseOptions::gfm();
    let first = |document: &Document<String>| {
        document
            .children(document.root())
            .find(|&child| {
                !matches!(
                    document.node(child).unwrap().kind,
                    EventKind::Separator { .. }
                )
            })
            .unwrap()
    };
    for before in ["x", "x\ny", "<b>x</b>"] {
        for list in [
            "-\n   -\n    <b>",
            "*\n   *\n    <b>",
            "+\n   +\n    <b>",
            "-\n   -\n    <b>\n-\n   -\n    <b>",
        ] {
            for target in ["- q\n\n- r\n", "- - q\n\n  - r\n"] {
                // The first item of the target's loose list, holding the paragraph and the list.
                let before = Document::parse(before.to_owned(), &gfm).unwrap();
                let list = Document::parse(list.to_owned(), &gfm).unwrap();
                let mut document = Document::parse(target.to_owned(), &gfm).unwrap();
                let paragraph = document
                    .descendants(document.root())
                    .find(|&id| {
                        matches!(
                            document.node(id).unwrap().kind,
                            EventKind::Start(Tag::Paragraph)
                        )
                    })
                    .unwrap();
                let item = document.node(paragraph).unwrap().parent().unwrap();
                document.extract_children(item).unwrap();
                let inserted = document
                    .insert_from(
                        item,
                        None,
                        &before,
                        [first(&before)],
                        &InsertOptions::default(),
                    )
                    .unwrap();
                document
                    .insert_from(
                        item,
                        inserted.nodes.last().copied(),
                        &list,
                        [first(&list)],
                        &InsertOptions::default(),
                    )
                    .unwrap();
                document.normalize();
                assert!(
                    matches!(
                        document.node(item).unwrap().kind,
                        EventKind::Start(Tag::Item { spread: true, .. })
                    ),
                    "{:?}",
                    target
                );
                for options in [
                    Options::default(),
                    Options {
                        tight_definitions: true,
                        list_item_indent: IndentOptions::Tab,
                        ..Options::default()
                    },
                ] {
                    assert!(
                        matches!(round_trip(document.clone(), &options, true), Outcome::Pass),
                        "{:?}",
                        to_markdown_with_options(&document, &options)
                    );
                }
            }
        }
    }
}

/// Whether an item must start with a blank line follows the first items of the lists that start
/// it down only as far as content can be nested and written, so normalizing and writing a chain
/// of items, each holding a list and an HTML block with indentation, whose first items it would
/// follow to the bottom, takes time linear in the chain, after a paragraph in an item of a loose
/// list, where `normalize` and the writer ask it of each item.
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn whether_a_chain_of_items_starts_with_a_blank_line_is_linear() {
    assert_linear(
        "items each holding a list and indented HTML",
        1 << 9,
        |size| {
            let mut document =
                Document::parse("- q\n\n- r\n".to_owned(), &ParseOptions::gfm()).unwrap();
            let paragraph = document
                .descendants(document.root())
                .find(|&id| {
                    matches!(
                        document.node(id).unwrap().kind,
                        EventKind::Start(Tag::Paragraph)
                    )
                })
                .unwrap();
            let mut parent = document.node(paragraph).unwrap().parent().unwrap();
            let mut items = Vec::new();
            for _ in 0..size {
                let list = document
                    .append_child(
                        parent,
                        EventKind::Start(Tag::List {
                            start: None,
                            tight: true,
                        }),
                    )
                    .unwrap();
                parent = document
                    .append_child(
                        list,
                        EventKind::Start(Tag::Item {
                            checked: None,
                            spread: false,
                        }),
                    )
                    .unwrap();
                items.push(parent);
            }
            for &item in items.iter().rev().skip(1) {
                document
                    .append_child(
                        item,
                        EventKind::Html {
                            value: Value::Literal("  <b>"),
                            block: true,
                        },
                    )
                    .unwrap();
            }
            timed(|| {
                document.normalize();
                let _ = base_markdown::to_markdown(&document);
            })
        },
    );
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
        let mut document = Document::parse(source.to_owned(), &ParseOptions::default()).unwrap();
        let link = document
            .descendants(document.root())
            .find(|&id| {
                matches!(
                    document.node(id).unwrap().kind,
                    EventKind::Start(Tag::Link(_))
                )
            })
            .unwrap();
        let paragraph = document.node(link).unwrap().parent().unwrap();
        let shortcut = EventKind::Start(Tag::Link(Target::Reference(Box::new(Reference {
            kind: base_markdown::ReferenceKind::Shortcut,
            label: Value::Literal("x"),
        }))));
        document.set_kind(link, shortcut).unwrap();
        let mut parent = paragraph;
        for (depth, kind) in kinds.iter().enumerate() {
            let node = document.append_child(parent, kind.clone()).unwrap();
            if depth == 0 {
                document.detach(node).unwrap();
                document.attach(paragraph, node, Some(link)).unwrap();
            }
            parent = node;
        }
        assert_eq!(
            base_markdown::to_markdown(&document).unwrap(),
            source,
            "{kinds:?}"
        );
    }
}

/// A soft break first in a task item's paragraph is written as a line ending after the checkbox
/// whatever nodes that write nothing are before it.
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
        let mut document = Document::parse(source.to_owned(), &ParseOptions::default()).unwrap();
        let first = document
            .descendants(document.root())
            .find(|&id| matches!(document.node(id).unwrap().kind, EventKind::Text(_)))
            .unwrap();
        let paragraph = document.node(first).unwrap().parent().unwrap();
        document.detach(first).unwrap();
        if let Some(kind) = kind.clone() {
            let next = document.children(paragraph).next();
            let node = document.append_child(paragraph, kind).unwrap();
            document.detach(node).unwrap();
            document.attach(paragraph, node, next).unwrap();
        }
        assert_eq!(
            base_markdown::to_markdown(&document).unwrap(),
            "- [ ]\n  b\n",
            "{kind:?}"
        );
    }
}

/// Only what is written first in an item is judged so: a reference after text, whatever writes
/// nothing between them, is no checkbox and stays a shortcut, and a second soft break after a
/// checkbox is written as a reference, as a line ending there would end the paragraph.
#[test]
fn what_is_written_after_another_node_is_not_first_in_an_item() {
    let mut document = Document::parse(
        "- a [x] b\n\n[x]: /u\n".to_owned(),
        &ParseOptions::default(),
    )
    .unwrap();
    let link = document
        .descendants(document.root())
        .find(|&id| {
            matches!(
                document.node(id).unwrap().kind,
                EventKind::Start(Tag::Link(_))
            )
        })
        .unwrap();
    let paragraph = document.node(link).unwrap().parent().unwrap();
    let empty = document
        .append_child(paragraph, EventKind::Text(Value::Literal("")))
        .unwrap();
    document.detach(empty).unwrap();
    document.attach(paragraph, empty, Some(link)).unwrap();
    assert_eq!(
        base_markdown::to_markdown(&document).unwrap(),
        "- a [x] b\n\n[x]: /u\n"
    );

    let mut document =
        Document::parse("- [ ] a\n  b\n".to_owned(), &ParseOptions::default()).unwrap();
    let first = document
        .descendants(document.root())
        .find(|&id| matches!(document.node(id).unwrap().kind, EventKind::Text(_)))
        .unwrap();
    let paragraph = document.node(first).unwrap().parent().unwrap();
    let next = document.node(first).unwrap().next_sibling();
    let soft = document
        .append_child(paragraph, EventKind::SoftBreak(Value::Literal("\n")))
        .unwrap();
    document.detach(soft).unwrap();
    document.attach(paragraph, soft, next).unwrap();
    document.detach(first).unwrap();
    assert_eq!(
        base_markdown::to_markdown(&document).unwrap(),
        "- [ ]\n  &#xA;b\n"
    );
}

/// Nothing is written for a soft break that is all a task item's paragraph holds but nodes that
/// write nothing, as normalizing removes it: a line ending would leave a blank line before the list
/// after it, which makes the list loose, and a reference would read back as text.
#[test]
fn a_break_alone_after_a_checkbox_is_not_written() {
    let empty = || EventKind::Text(Value::Literal(""));
    let soft = || EventKind::SoftBreak(Value::Literal("\n"));
    for kinds in [
        vec![soft()],
        vec![empty(), soft()],
        vec![soft(), empty()],
        vec![empty(), soft(), EventKind::Start(Tag::Emphasis)],
    ] {
        let mut document =
            Document::parse("1. [x] a\n   - b\n".to_owned(), &ParseOptions::default()).unwrap();
        let first = document
            .descendants(document.root())
            .find(|&id| matches!(document.node(id).unwrap().kind, EventKind::Text(_)))
            .unwrap();
        let paragraph = document.node(first).unwrap().parent().unwrap();
        document.detach(first).unwrap();
        for kind in &kinds {
            document.append_child(paragraph, kind.clone()).unwrap();
        }
        assert_eq!(
            base_markdown::to_markdown(&document).unwrap(),
            "1. [x]\n   - b\n",
            "{kinds:?}"
        );
    }
}
