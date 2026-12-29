// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! The tests of `tests/linear_time.rs` that write a tree that is not normalized (`super`).
//! They are all timing tests, run by `cargo bake test:linear-time` (design/linear-time.md), so
//! the file is compiled only under the cfg that it sets.

#![cfg(linear_time)]

use super::as_built;
use crate::support;
use crate::tests::helpers::timing::{children, paragraph, parse};
use base_markdown::stream::{EventKind, Tag, Text};
use base_markdown::{
    to_markdown, to_markdown_with_options, Document, Editor, LineWrapping, MarkdownOptions, NodeId,
    ParseOptions,
};
use std::hint::black_box;
use support::linear::{assert_linear, timed};
use support::session::{edit, Read};

/// A backslash that ends the output before an escape or character reference is escaped after
/// a look back over the backslashes that end it, which text written for what follows it has
/// already escaped but for an unwrapped soft break that ends an inline document (#347), and a
/// document not normalized, whose text is split at escapes and character references.
#[test]
fn escaping_a_backslash_before_an_escape_is_linear() {
    let unwrap = MarkdownOptions {
        line_wrapping: LineWrapping::Unwrap,
        ..MarkdownOptions::default()
    };
    assert_linear(
        "backslashes before an unwrapped soft break",
        1 << 9,
        |count| {
            let document = edit(parse(""), |mut editor| {
                let root = editor.view().root().id();
                editor
                    .append_child(
                        root,
                        EventKind::Text(base_markdown::stream::Text::Value(
                            "\\".repeat(count).into(),
                        )),
                    )
                    .unwrap();
                editor
                    .append_child(
                        root,
                        EventKind::SoftBreak(base_markdown::stream::Text::Literal("\n")),
                    )
                    .unwrap();
                // As built: the commit would remove the soft break that ends the inline document.
                as_built(editor.view())
            });
            timed(|| {
                black_box(to_markdown_with_options(&document, &unwrap).unwrap());
            })
        },
    );
    assert_linear("escapes after backslashes", 1 << 9, |count| {
        let document = parse(&"\\\\&amp;#x".repeat(count));
        timed(|| {
            black_box(to_markdown(&document).unwrap());
        })
    });
}

/// A run of siblings that write nothing, which only an edit leaves, is passed over once for the
/// run as each child before it looks for the sibling written after it, not once for each child
/// (#473): empty text in a paragraph, with and without attention to plan, in emphasis, a heading,
/// link text and a table cell, and separators after a list that an HTML block follows, which
/// each of its items looks past.
#[test]
fn writing_runs_of_siblings_that_write_nothing_is_linear() {
    let text = |value: &'static str| EventKind::Text(Text::Literal(value));
    let empty = || text("");
    // The container of the run in a document of `count` nodes that write nothing.
    type Container = for<'id> fn(&mut Editor<'id>) -> NodeId<'id>;
    let shapes: [(&str, Container); 6] = [
        ("paragraph", |editor| {
            let root = editor.view().root().id();
            editor
                .append_child(root, EventKind::Start(Tag::Paragraph))
                .unwrap()
        }),
        ("paragraph with attention", |editor| {
            let root = editor.view().root().id();
            let paragraph = editor
                .append_child(root, EventKind::Start(Tag::Paragraph))
                .unwrap();
            let emphasis = editor
                .append_child(paragraph, EventKind::Start(Tag::Emphasis))
                .unwrap();
            editor
                .append_child(emphasis, EventKind::Text(Text::Literal("a")))
                .unwrap();
            paragraph
        }),
        ("emphasis", |editor| {
            let root = editor.view().root().id();
            let paragraph = editor
                .append_child(root, EventKind::Start(Tag::Paragraph))
                .unwrap();
            editor
                .append_child(paragraph, EventKind::Start(Tag::Emphasis))
                .unwrap()
        }),
        ("heading", |editor| {
            let root = editor.view().root().id();
            editor
                .append_child(root, EventKind::Start(Tag::Heading(2)))
                .unwrap()
        }),
        ("link text", |editor| {
            let root = editor.view().root().id();
            let paragraph = editor
                .append_child(root, EventKind::Start(Tag::Paragraph))
                .unwrap();
            editor
                .append_child(
                    paragraph,
                    EventKind::Start(Tag::Link(base_markdown::stream::Target::Resource {
                        destination: Text::Literal("/u"),
                        title: None,
                    })),
                )
                .unwrap()
        }),
        ("table cell", |editor| {
            let root = editor.view().root().id();
            let table = editor
                .append_child(
                    root,
                    EventKind::Start(Tag::Table {
                        alignments: Vec::new().into(),
                    }),
                )
                .unwrap();
            let head = editor
                .append_child(table, EventKind::Start(Tag::TableHead))
                .unwrap();
            let row = editor
                .append_child(head, EventKind::Start(Tag::TableRow))
                .unwrap();
            editor
                .append_child(row, EventKind::Start(Tag::TableCell))
                .unwrap()
        }),
    ];
    for (label, container) in shapes {
        assert_linear(label, 1 << 9, |count| {
            let document = Document::parse(String::new(), &ParseOptions::gfm()).unwrap();
            let document = edit(document, |mut editor| {
                let parent = container(&mut editor);
                editor.append_child(parent, text("*a")).unwrap();
                for _ in 0..count {
                    editor.append_child(parent, empty()).unwrap();
                }
                editor.append_child(parent, text("b*")).unwrap();
                // As built: the commit would remove the empty text.
                as_built(editor.view())
            });
            timed(|| {
                black_box(to_markdown(&document).ok());
            })
        });
    }
    assert_linear("separators after a list", 1 << 9, |count| {
        let document = Document::parse(String::new(), &ParseOptions::default()).unwrap();
        let document = edit(document, |mut editor| {
            let root = editor.root_id();
            let list = editor
                .append_child(
                    root,
                    EventKind::Start(Tag::List {
                        start: None,
                        tight: true,
                    }),
                )
                .unwrap();
            for _ in 0..count {
                let item = editor
                    .append_child(
                        list,
                        EventKind::Start(Tag::Item {
                            checked: None,
                            spread: false,
                        }),
                    )
                    .unwrap();
                let paragraph = editor
                    .append_child(item, EventKind::Start(Tag::Paragraph))
                    .unwrap();
                editor.append_child(paragraph, text("a")).unwrap();
            }
            for _ in 0..count {
                editor
                    .append_child(
                        root,
                        EventKind::Separator {
                            value: Text::Literal("\n"),
                            conditional: false,
                        },
                    )
                    .unwrap();
            }
            editor
                .append_child(
                    root,
                    EventKind::Html {
                        value: Text::Literal("<div>"),
                        block: true,
                    },
                )
                .unwrap();
            // As built: the commit would keep one separator of the run.
            as_built(editor.view())
        });
        timed(|| {
            black_box(to_markdown(&document).ok());
        })
    });
}

/// Writing lists beside paragraphs that write nothing takes linear time: many lists after one long
/// paragraph of empty text, or of empty attention nested in attention, which each list's place asks
/// about, many lists that each start with one, one item that starts with many, and many detached
/// lists, whose attention the judge of their spacing keeps by node (`State::block_writes_nothing`).
#[test]
fn writing_blocks_that_write_nothing_is_linear() {
    /// Append a paragraph of `count` nodes that write nothing to `parent`.
    fn silent<'id>(editor: &mut Editor<'id>, parent: NodeId<'id>, count: usize, attention: bool) {
        let paragraph = editor
            .append_child(parent, EventKind::Start(Tag::Paragraph))
            .unwrap();
        for _ in 0..count {
            if attention {
                let outer = editor
                    .append_child(paragraph, EventKind::Start(Tag::Emphasis))
                    .unwrap();
                editor
                    .append_child(outer, EventKind::Start(Tag::Strong))
                    .unwrap();
            } else {
                editor
                    .append_child(paragraph, EventKind::Text(Text::Literal("")))
                    .unwrap();
            }
        }
    }
    /// Append a list of one item to `parent`, and return the item.
    fn list<'id>(editor: &mut Editor<'id>, parent: NodeId<'id>) -> NodeId<'id> {
        let list = Tag::List {
            start: None,
            tight: false,
        };
        let item = Tag::Item {
            checked: None,
            spread: false,
        };
        let list = editor.append_child(parent, EventKind::Start(list)).unwrap();
        editor.append_child(list, EventKind::Start(item)).unwrap()
    }
    for attention in [false, true] {
        type Build = for<'id> fn(&mut Editor<'id>, NodeId<'id>, usize, bool);
        let shapes: [(&str, Build); 4] = [
            (
                "one paragraph before many lists",
                |document, item, count, attention| {
                    silent(document, item, count, attention);
                    for _ in 0..count {
                        list(document, item);
                    }
                },
            ),
            (
                "many lists that start with one",
                |document, item, count, attention| {
                    for _ in 0..count {
                        let inner = list(document, item);
                        silent(document, inner, 1, attention);
                    }
                },
            ),
            ("one item of many", |document, item, count, attention| {
                let inner = list(document, item);
                for _ in 0..count {
                    silent(document, inner, 1, attention);
                }
                list(document, item);
            }),
            ("first items nested", |document, item, count, attention| {
                let mut inner = item;
                for _ in 0..50 {
                    inner = list(document, inner);
                }
                silent(document, inner, count, attention);
            }),
        ];
        for (label, build) in shapes {
            assert_linear(label, 1 << 10, |count| {
                let document = edit(parse(""), |mut editor| {
                    let root = editor.view().root().id();
                    let item = list(&mut editor, root);
                    build(&mut editor, item, count, attention);
                    // As built: the commit would remove what writes nothing.
                    as_built(editor.view())
                });
                timed(|| {
                    black_box(to_markdown(&document).unwrap());
                })
            });
        }
    }
    assert_linear(
        "a task item of many after many separators",
        1 << 10,
        |count| {
            let document = parse("- [ ] a\n");
            let document = edit(document, |mut editor| {
                let item = children(&editor, editor.root_id(), |_| true)[0];
                let item = children(&editor, item, |_| true)[0];
                let task = children(&editor, item, paragraph)[0];
                editor.detach(task).unwrap();
                for _ in 0..count {
                    let separator = EventKind::Separator {
                        value: Text::Literal("\n"),
                        conditional: false,
                    };
                    editor.append_child(item, separator).unwrap();
                }
                editor.attach(item, task, None).unwrap();
                for _ in 0..count {
                    silent(&mut editor, item, 1, false);
                }
                // As built: the commit would remove the separators and the empty paragraphs.
                as_built(editor.view())
            });
            timed(|| {
                black_box(to_markdown(&document).unwrap());
            })
        },
    );
    assert_linear("many detached lists", 1 << 10, |count| {
        let document = parse(&"- ***a***\n  - ***b***\n\n***\n\n".repeat(count));
        // Detached and normalized in one session, which keeps them until its commit.
        edit(document, |mut editor| {
            let lists = children(&editor, editor.root_id(), |kind| {
                matches!(kind, EventKind::Start(Tag::List { .. }))
            });
            for list in lists {
                editor.detach(list).unwrap();
            }
            timed(|| editor.normalize())
        })
    });
}
