// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! The tests of `tests/document_normalize.rs` that write a tree that is not normalized (`super`).

#[allow(unused_imports)]
use super::{as_built, built, unsettled};
use crate::support;
use crate::test_sweep as sweep;
use crate::tests::helpers::document_normalize::{
    attention, build, build_blocks, build_list, code, delete, describe, emphasis, hard, heading,
    html, link, new_session, paragraph, rendered, separator, soft, strong, table, text, Block,
};
// Only the timing tests use these.
#[cfg_attr(not(linear_time), allow(unused_imports))]
use crate::tests::helpers::document_normalize::{
    assert_normalize_only_linear, concat, end, shaped_table, start,
};
use base_markdown::stream::Target;
use base_markdown::{
    stream::{Event, EventKind, StreamError, Tag, TagKind, Text},
    to_markdown, Committed, CompileOptions, Document, Editor, NodeId, NodeRef, ParseOptions,
};
#[cfg_attr(not(linear_time), allow(unused_imports))]
use std::time::Instant;
use support::linear::{assert_linear, timed};
use support::session::{commit_unchanged, edit, normalize_and_commit, Read};
use support::unchanged_by_normalize;

#[test]
fn normalize_makes_any_tree_normalized_and_is_idempotent() {
    let mut random = Random(0x9E37_79B9_7F4A_7C15);
    let mut unnormalized = 0;
    // 500 trees reach what 20,000 did that no other test reaches, in a fraction of the time.
    for _ in 0..500 {
        let document = random_document(&mut random);
        let normal = unchanged_by_normalize(&document);
        unnormalized += usize::from(!normal);
        // Serializing a tree that is not normalized may be wrong, but it must not panic.
        written(to_markdown(&document));
        let before = describe(&document, document.root());
        let document = edit(document, normalize_and_commit);
        assert!(unchanged_by_normalize(&document), "{}", before);
        let once = describe(&document, document.root());
        // A tree is reported as normalized exactly when normalizing changes nothing.
        assert_eq!(normal, once == before, "{before}");
        let markdown = written(to_markdown(&document));
        let document = edit(document, normalize_and_commit);
        assert_eq!(describe(&document, document.root()), once);
        assert_eq!(written(to_markdown(&document)), markdown);
    }
    assert!(unnormalized > 250, "{}", unnormalized);
}

// The serializer does nothing for trees that are not normalized beyond not panicking: write deeper random trees, unnormalized, across options.
#[test]
fn serializing_unnormalized_trees_does_not_panic() {
    let mut random = Random(0x2545_F491_4F6C_DD1D);
    let options = [
        base_markdown::MarkdownOptions::default(),
        base_markdown::MarkdownOptions {
            emphasis: '_',
            strong: '_',
            ..base_markdown::MarkdownOptions::default()
        },
    ];
    // As above, 500 trees cover what 20,000 did that no other test covers.
    for _ in 0..500 {
        let mut events = Vec::new();
        for _ in 0..1 + random.below(3) {
            let phrasing = random_phrasing(&mut random, 6);
            events.extend(match random.below(3) {
                0 => heading(phrasing),
                1 => table(without_breaks(phrasing)),
                _ => paragraph(phrasing),
            });
        }
        let document = build_blocks(events, unsettled);
        for options in &options {
            written(support::fixture::to_markdown_with_options(
                &document, options,
            ));
        }
    }
}

#[test]
#[cfg(linear_time)]
fn joining_text_is_linear() {
    // Joining copies each text once. Copying what was joined so far on each join is cheap at small sizes, so this one is larger. The spaces that hard breaks in a table cell become are joined the same way.
    assert_normalize_linear("text", 1 << 14, |size| {
        build((0..size).map(|_| text("a")).collect(), unsettled)
    });
}

#[test]
#[cfg(linear_time)]
fn joining_code_is_linear() {
    // Code joins like text, but takes its own arm of the join.
    assert_normalize_linear("code", 1 << 10, |size| {
        build((0..size).map(|_| code("a", None)).collect(), unsettled)
    });
}

#[test]
#[cfg(linear_time)]
fn merging_attention_is_linear() {
    assert_normalize_linear("attention", 1 << 11, |size| {
        build(
            concat((0..size).map(|_| emphasis(vec![text("a"), text("b")]))),
            unsettled,
        )
    });
}

#[test]
#[cfg(linear_time)]
fn removing_empty_attention_is_linear() {
    assert_normalize_linear("empty attention", 1 << 11, |size| {
        build(
            concat([
                vec![text("a")],
                concat((0..size / 4).map(|_| {
                    concat([
                        emphasis(vec![text("")]),
                        strong(vec![]),
                        delete(emphasis(vec![])),
                    ])
                })),
                vec![text("b")],
            ]),
            unsettled,
        )
    });
}

#[test]
#[cfg(linear_time)]
fn removing_empty_children_between_kept_ones_is_linear() {
    // Removing continues from the child kept before what was removed, not from the first child.
    assert_normalize_linear("empty text after text", 1 << 10, |size| {
        build(
            concat((0..size).map(|_| vec![text("a"), text("")])),
            unsettled,
        )
    });
    assert_normalize_linear("empty attention after text", 1 << 10, |size| {
        build(
            concat((0..size).map(|_| concat([vec![text("a")], strong(vec![])]))),
            unsettled,
        )
    });
}

#[test]
#[cfg(linear_time)]
fn unwrapping_nested_emphasis_is_linear() {
    // Each unwrapping links the children in place and passes over them once more, as they would
    // have been at their own level.
    assert_linear("emphasis in emphasis", 1 << 11, |size| {
        let mut events: Vec<_> = (0..size).map(|_| start(Tag::Emphasis)).collect();
        events.push(text("a"));
        events.extend((0..size).map(|_| end(TagKind::Emphasis)));
        build(events, |mut editor| {
            let started = Instant::now();
            editor.normalize();
            let elapsed = started.elapsed();
            let document = commit_unchanged(editor);
            assert!(unchanged_by_normalize(&document));
            assert_eq!(document.root().descendants().count(), 4);
            elapsed
        })
    });
    // Strong that holds strong, merged into one, which is then unwrapped.
    assert_normalize_linear("merged strong in strong", 1 << 11, |size| {
        build(
            strong(concat((0..size).map(|_| strong(vec![text("a")])))),
            unsettled,
        )
    });
}

/// Asking whether each unbound shortcut in an item would read as its checkbox, which normalizing
/// makes text of (#627), takes time linear in the document: each walks back over what writes
/// nothing before it, or the empty paragraphs before its own, only to the node before that writes
/// something, so a long run of either before many shortcuts is passed once.
#[test]
#[cfg(linear_time)]
fn asking_whether_shortcuts_read_as_checkboxes_is_linear() {
    // Empty `values` of the inline HTML or text in `source`, in a session, which normalizing
    // then meets as the edits left it.
    fn emptied<R>(
        source: String,
        values: &[&str],
        session: impl for<'id> FnOnce(Editor<'id, String>) -> R,
    ) -> R {
        let document = Document::parse(source, &ParseOptions::default()).unwrap();
        edit(document, |mut editor| {
            let ids: Vec<NodeId> = editor
                .descendants(editor.root_id())
                .filter(|&id| match editor.node(id).unwrap().kind() {
                    EventKind::Text(value) | EventKind::Html { value, .. } => {
                        values.contains(&value.resolve(editor.view().source()).unwrap())
                    }
                    _ => false,
                })
                .collect();
            for id in ids {
                let kind = match *editor.view().node(id).unwrap().kind() {
                    EventKind::Html { block, .. } => EventKind::Html {
                        value: Text::Literal(""),
                        block,
                    },
                    _ => EventKind::Text(Text::Literal("")),
                };
                editor.set_kind(id, kind).unwrap();
            }
            session(editor)
        })
    }
    // The first shortcut is made text, and the others stay.
    for (source, values, written) in [
        ("- <a><a>[x] b [x] b\n", &["<a>"], "- \\[x] b [x] b\n"),
        (
            "- a\n\n  a\n\n  [x] b\n\n  [x] b\n",
            &["a"],
            "- \\[x] b\n\n  [x] b\n",
        ),
    ] {
        let document = emptied(source.to_owned(), values, normalize_and_commit);
        assert_eq!(to_markdown(&document).unwrap(), written, "{:?}", source);
    }
    assert_normalize_linear("shortcuts after emptied HTML", 1 << 9, |size| {
        emptied(
            format!("- {}{}\n", "<a>".repeat(size), "[x] b ".repeat(size)),
            &["<a>"],
            unsettled,
        )
    });
    assert_normalize_linear("shortcuts after emptied paragraphs", 1 << 8, |size| {
        emptied(
            format!(
                "- {}{}\n",
                "a\n\n  ".repeat(size),
                "[x] b\n\n  ".repeat(size)
            ),
            &["a"],
            unsettled,
        )
    });
}

#[test]
#[cfg(linear_time)]
fn removing_break_chains_is_linear() {
    // At the end of a block, where the whole run is cut off at once.
    assert_normalize_linear("breaks at the end of a block", 1 << 9, |size| {
        build(
            concat([vec![text("a")], (0..size).map(|_| hard()).collect()]),
            unsettled,
        )
    });
    // At the end of attention, followed by more text, where the whole run moves out at once. In a table cell, each becomes a space and is joined, as `joining_text_is_linear` checks.
    assert_normalize_linear("breaks at the end of attention", 1 << 9, |size| {
        build(
            concat([
                emphasis(concat([
                    vec![text("a")],
                    (0..size).map(|_| hard()).collect(),
                ])),
                vec![text("b")],
            ]),
            unsettled,
        )
    });
}

#[test]
#[cfg(linear_time)]
fn tightening_lone_loose_items_is_linear() {
    // Lone loose items nested in each other, each left with one block once its empty paragraph is removed. Appending nests in time linear in the depth, and serializing nests too deeply for the stack, so the tree is built from events and only normalizing is timed.
    assert_linear("nested lone loose items", 1 << 8, |size| {
        let mut events = Vec::new();
        for _ in 0..size {
            events.extend([
                start(Tag::List {
                    start: None,
                    tight: false,
                }),
                start(Tag::Item {
                    checked: None,
                    spread: false,
                }),
            ]);
            events.extend(paragraph(vec![]));
        }
        events.extend(paragraph(vec![text("a")]));
        for _ in 0..size {
            events.extend([end(TagKind::Item), end(TagKind::List)]);
        }
        // The session is opened and committed outside the timed parts, as the tree is built.
        build_blocks(events, |mut editor| {
            let normalizing = timed(|| editor.normalize());
            let document = commit_unchanged(editor);
            normalizing + timed(|| assert!(unchanged_by_normalize(&document)))
        })
    });
    // A lone item of many empty paragraphs and one that is not.
    assert_normalize_linear("a lone item of empty paragraphs", 1 << 8, |size| {
        let mut blocks: Vec<Block> = (0..size).map(|_| Block::Paragraph(vec![])).collect();
        blocks.push(Block::Paragraph(vec![EventKind::Text(Text::from(
            "a".to_owned(),
        ))]));
        build_list(&Block::List(None, false, vec![(false, blocks)]), |editor| {
            as_built(editor.view())
        })
    });
    // A lone item of many blocks.
    assert_normalize_linear("a lone item of many blocks", 1 << 8, |size| {
        build_list(
            &Block::List(
                None,
                false,
                vec![(false, (0..size).map(|_| Block::Code).collect())],
            ),
            |editor| as_built(editor.view()),
        )
    });
}

#[test]
#[cfg(linear_time)]
fn loosening_lists_for_the_blocks_of_tight_items_is_linear() {
    use Block::{List, Paragraph, Quote, Separator};
    let text = || EventKind::Text(Text::from("a".to_owned()));
    let tight = |items: Vec<(bool, Vec<Block>)>| List(None, true, items);
    // An item of many paragraphs of a few children each, and a paragraph after many block quotes that end in a paragraph through block quotes in them. Serializing these is slow next to normalizing them, so normalizing is timed alone too.
    let paragraphs = |size: usize| {
        let blocks = (0..size)
            .flat_map(|_| {
                [
                    Paragraph(vec![text(), EventKind::HardBreak, text()]),
                    Separator,
                ]
            })
            .collect();
        build_list(&tight(vec![(false, blocks)]), |editor| {
            as_built(editor.view())
        })
    };
    assert_normalize_only_linear(
        "paragraphs in a row in a tight item",
        1 << 8,
        |size, session| edit(paragraphs(size), session),
        |_, _| {},
    );
    assert_normalize_linear("serializing paragraphs in a row", 1 << 6, paragraphs);
    let quotes = |size: usize| {
        let blocks = (0..size)
            .flat_map(|_| {
                [
                    Quote(vec![Quote(vec![Paragraph(vec![text()])])]),
                    Separator,
                    Paragraph(vec![text()]),
                    Separator,
                ]
            })
            .collect();
        build_list(&tight(vec![(false, blocks)]), |editor| {
            as_built(editor.view())
        })
    };
    assert_normalize_only_linear(
        "block quotes and paragraphs in a tight item",
        1 << 8,
        |size, session| edit(quotes(size), session),
        |_, _| {},
    );
    // Each paragraph after a block quote is written after a line of `>`, and each pair of block quotes in a row in a spread item of a loose list is checked for a blank line, which is linear only if each join looks at a bounded number of blocks.
    assert_normalize_linear("serializing block quotes and paragraphs", 1 << 8, quotes);
    assert_normalize_linear(
        "serializing block quotes in a row in a loose list",
        1 << 8,
        |size| {
            let blocks = (0..size)
                .flat_map(|_| [Quote(vec![Paragraph(vec![text()])]), Separator])
                .collect();
            build_list(
                &List(
                    None,
                    false,
                    vec![(true, blocks), (false, vec![Paragraph(vec![text()])])],
                ),
                |editor| as_built(editor.view()),
            )
        },
    );
    // Each heading with a line ending in its text after a paragraph is written ATX, which is linear only if each looks at the block before it alone.
    assert_linear(
        "serializing headings with line endings after paragraphs in a tight item",
        1 << 8,
        |size| {
            let blocks = (0..size)
                .flat_map(|_| {
                    [
                        Paragraph(vec![text()]),
                        Block::Heading(vec![EventKind::Text(Text::from("a\nb".to_owned()))]),
                    ]
                })
                .collect();
            // The session is opened and committed outside the timed parts, as the tree is built.
            build_list(&tight(vec![(false, blocks)]), |editor| {
                support::session::as_built(editor.view(), |mut editor| {
                    let normalizing = timed(|| editor.normalize());
                    let document = commit_unchanged(editor);
                    normalizing
                        + timed(|| {
                            assert!(unchanged_by_normalize(&document));
                            base_markdown::to_markdown(&document).unwrap();
                        })
                })
            })
        },
    );
    // A tight list of many items, of which only the last needs it to be loose.
    assert_normalize_only_linear(
        "a tight list made loose by its last item",
        1 << 8,
        |size, session| {
            let mut items: Vec<(bool, Vec<Block>)> = (0..size)
                .map(|_| (false, vec![Paragraph(vec![text()])]))
                .collect();
            items.push((false, vec![Quote(vec![]), Separator, Quote(vec![])]));
            build_list(&tight(items), |editor| {
                support::session::as_built(editor.view(), session)
            })
        },
        |_, _| {},
    );
}

#[test]
fn removing_unwritable_html_and_lists_is_removing_them_by_hand() {
    // Normalizing a tree gives the same tree as normalizing it with the unwritable nodes taken out first, so one pass removes them and everything their removal leaves to remove. Serializing the tree before normalizing must not panic.
    let mut random = Random(0x6A09_E667_F3BC_C908);
    let mut removed = 0;
    for _ in 0..5_000 {
        let blocks = Block::Quote(random_flow(&mut random, 3));
        let document = build_list(&blocks, |editor| as_built(editor.view()));
        // Two HTML blocks of kind 6 or 7 in a row, which the parser never reads apart, have no
        // spelling.
        if let Err(error) = to_markdown(&document) {
            assert_eq!(error.rule_id, "unwritable-node");
        }
        let expected = build_list(&without_unwritable(&blocks).unwrap(), |editor| {
            as_built(editor.view())
        });
        let normal = unchanged_by_normalize(&document);
        let before = describe(&document, document.root());
        let document = edit(document, normalize_and_commit);
        let expected = edit(expected, normalize_and_commit);
        let once = describe(&document, document.root());
        assert!(unchanged_by_normalize(&document), "{}", before);
        assert_eq!(normal, once == before, "{before}");
        assert_eq!(once, describe(&expected, expected.root()), "{before}");
        let unnormalized = build_list(&blocks, |editor| as_built(editor.view()));
        removed += usize::from(once != describe(&unnormalized, unnormalized.root()));
        let document = edit(document, normalize_and_commit);
        assert_eq!(describe(&document, document.root()), once);
    }
    assert!(removed > 1_000, "{}", removed);
}

#[test]
fn serializing_html_without_a_value_after_a_line_ending_does_not_panic() {
    // Inline HTML at the start of a line is checked for whether it would start an HTML block, which an empty value cannot.
    for value in ["", "<b>"] {
        let document = build(vec![text("a"), soft(), html(value), text("b")], unsettled);
        assert_eq!(to_markdown(&document).unwrap(), format!("a\n{value}b\n"));
    }
}

#[test]
#[cfg(linear_time)]
fn shaping_tables_is_linear() {
    use base_markdown::AlignKind::None as Plain;
    assert_normalize_linear("unshaped tables", 1 << 10, |size| {
        let rows = (0..size).map(|index| vec!["a"; index % 3]).collect();
        shaped_table(&[Plain], vec![(TagKind::TableBody, rows)], unsettled)
    });
}

/// The runs of attention written in a tree that is not normalized need not be the plan's, which
/// the writer checks only where the tests ask it of a normalized tree, so writing such a tree
/// does not panic, in debug builds either (#512). This one's were not, while the empty
/// strikethrough's markers stayed in the write that the plan judged the text after them in,
/// though no run of it is written; now they are.
#[test]
fn writing_attention_that_is_not_normalized_does_not_panic() {
    // The tree is built in a session; it is written as `as_built` rebuilds it, as the commit
    // would normalize it, and normalized in the session.
    new_session(|mut editor| {
        let root = editor.view().root().id();
        append_unnormalized_attention(&mut editor, root);
        let document = as_built(editor.view());
        let options = base_markdown::MarkdownOptions::default();
        assert!(base_markdown::markdown::runs_as_planned(document.root(), &options).unwrap());
        to_markdown(&document).unwrap();
        let document = normalize_and_commit(editor);
        assert!(base_markdown::markdown::runs_as_planned(document.root(), &options).unwrap());
    });
}

/// Attention that writes no character is not written, and the run around it is planned and
/// written without it, so the runs written are those recorded: an empty emphasis that is the last
/// child of another is in no closing run, and one that is the first child in no opening run.
#[test]
fn empty_attention_at_an_edge_is_in_no_run() {
    for empty_first in [false, true] {
        // Built by edits in a session, and rebuilt by `as_built`, as the commit would normalize it.
        let document = new_session(|mut editor| {
            let root = editor.view().root().id();
            let paragraph = editor
                .append_child(root, EventKind::Start(Tag::Paragraph))
                .unwrap();
            let outer = editor
                .append_child(paragraph, EventKind::Start(Tag::Emphasis))
                .unwrap();
            if empty_first {
                editor
                    .append_child(outer, EventKind::Start(Tag::Emphasis))
                    .unwrap();
            }
            editor
                .append_child(outer, EventKind::Text(Text::Literal("b")))
                .unwrap();
            if !empty_first {
                editor
                    .append_child(outer, EventKind::Start(Tag::Emphasis))
                    .unwrap();
            }
            as_built(editor.view())
        });
        let options = base_markdown::MarkdownOptions::default();
        assert!(base_markdown::markdown::runs_as_planned(document.root(), &options).unwrap());
        assert_eq!(to_markdown(&document).unwrap(), "*b*\n");
    }
}

/// Inline HTML without a value writes nothing, so it is in no run either: attention that holds
/// only it is not written, and attention that ends in such attention ends with what is written
/// before it, so each reads back as normalizing leaves it, as no stray markers are written.
#[test]
fn inline_html_that_writes_nothing_is_in_no_run() {
    let html = || EventKind::Html {
        value: Text::Literal(""),
        block: false,
    };
    let rendered = |document: &Document<String>| {
        let mut output = String::new();
        document
            .render_html(&CompileOptions::default(), &mut output)
            .unwrap();
        output.trim_end().to_owned()
    };
    for (case, expected) in [(0, ""), (1, "x  y\n"), (2, "*a*\n")] {
        // Built by edits in a session, and rebuilt by `as_built`, as the commit would normalize it.
        new_session(|mut editor| {
            let root = editor.view().root().id();
            let paragraph = editor
                .append_child(root, EventKind::Start(Tag::Paragraph))
                .unwrap();
            if case == 1 {
                editor
                    .append_child(paragraph, EventKind::Text(Text::Literal("x ")))
                    .unwrap();
            }
            let emphasis = editor
                .append_child(paragraph, EventKind::Start(Tag::Emphasis))
                .unwrap();
            if case == 2 {
                editor
                    .append_child(emphasis, EventKind::Text(Text::Literal("a")))
                    .unwrap();
                let inner = editor
                    .append_child(emphasis, EventKind::Start(Tag::Emphasis))
                    .unwrap();
                editor.append_child(inner, html()).unwrap();
            } else {
                editor.append_child(emphasis, html()).unwrap();
            }
            if case == 1 {
                editor
                    .append_child(paragraph, EventKind::Text(Text::Literal(" y")))
                    .unwrap();
            }
            let document = as_built(editor.view());
            let options = base_markdown::MarkdownOptions::default();
            assert!(base_markdown::markdown::runs_as_planned(document.root(), &options).unwrap());
            let written = to_markdown(&document).unwrap();
            assert_eq!(written, expected, "case {case}");
            let reparsed = Document::parse(written, &ParseOptions::default()).unwrap();
            // Normalized in the session, which meets the tree as the edits left it.
            let document = normalize_and_commit(editor);
            assert_eq!(rendered(&reparsed), rendered(&document), "case {case}");
        });
    }
}

/// Attention that writes nothing leaves nothing in the write that the plan judges what follows it
/// in, so what follows is planned for the characters written before it: here a tab, which starts
/// the paragraph once the empty emphasis or strikethrough before it is not written, and is written
/// as a character reference, punctuation, as if nothing were before it.
#[test]
fn empty_attention_leaves_nothing_before_what_follows() {
    let write = |empty: Option<Tag<'static>>| {
        // Built by edits in a session, and rebuilt by `as_built`, as the commit would normalize it.
        let document = new_session(|mut editor| {
            let root = editor.view().root().id();
            let paragraph = editor
                .append_child(root, EventKind::Start(Tag::Paragraph))
                .unwrap();
            if let Some(empty) = empty {
                editor
                    .append_child(paragraph, EventKind::Start(empty))
                    .unwrap();
            }
            editor
                .append_child(paragraph, EventKind::Text(Text::Literal("\t")))
                .unwrap();
            let outer = editor
                .append_child(paragraph, EventKind::Start(Tag::Emphasis))
                .unwrap();
            let middle = editor
                .append_child(outer, EventKind::Start(Tag::Emphasis))
                .unwrap();
            let inner = editor
                .append_child(middle, EventKind::Start(Tag::Emphasis))
                .unwrap();
            editor
                .append_child(
                    inner,
                    EventKind::Html {
                        value: Text::Literal("<b>"),
                        block: false,
                    },
                )
                .unwrap();
            editor
                .append_child(inner, EventKind::Text(Text::Literal("x_y")))
                .unwrap();
            editor
                .append_child(middle, EventKind::Text(Text::Literal("x_y")))
                .unwrap();
            editor
                .append_child(
                    outer,
                    EventKind::Code {
                        value: Text::Literal("c"),
                        language: None,
                    },
                )
                .unwrap();
            as_built(editor.view())
        });
        let options = base_markdown::MarkdownOptions::default();
        assert!(base_markdown::markdown::runs_as_planned(document.root(), &options).unwrap());
        to_markdown(&document).unwrap()
    };
    let alone = write(None);
    assert_eq!(alone, "&#x9;***<b>x_y*x_y*`c`*\n");
    for empty in [Tag::Emphasis, Tag::Delete] {
        assert_eq!(write(Some(empty)), alone);
    }
}

/// What is written before a node that writes nothing is judged before what is written after it,
/// as it is written next to it: text is escaped for the next child written, or for the end of
/// the paragraph where none is, so a node that writes nothing, attention without children or
/// holding only such nodes, empty text or inline HTML without a value, changes nothing written
/// around it. `x!` before a link stays text, a trailing space stays, and a soft break that then
/// starts the paragraph is written `&#xA;` there, as it is without the node before it.
#[test]
fn what_writes_nothing_changes_nothing_written_around_it() {
    let text = |value: &'static str| (EventKind::Text(Text::Literal(value)), None);
    let link = || {
        (
            EventKind::Start(Tag::Link(Target::Resource {
                destination: Text::Literal("/u"),
                title: None,
            })),
            Some("l"),
        )
    };
    let soft = || (EventKind::SoftBreak(Text::Literal("\n")), None);
    let html = || EventKind::Html {
        value: Text::Literal(""),
        block: false,
    };
    // Each node that writes nothing, as kinds of its node and children.
    let silent: [(EventKind<'static>, Vec<EventKind<'static>>); 7] = [
        (EventKind::Start(Tag::Emphasis), Vec::new()),
        (EventKind::Start(Tag::Strong), Vec::new()),
        (EventKind::Start(Tag::Delete), Vec::new()),
        (html(), Vec::new()),
        (EventKind::Text(Text::Literal("")), Vec::new()),
        (EventKind::Start(Tag::Emphasis), vec![html()]),
        (
            EventKind::Start(Tag::Emphasis),
            vec![EventKind::Text(Text::Literal("")), html()],
        ),
    ];
    let cases = [
        (vec![text("x!")], vec![link()], "x\\![l](/u)\n"),
        (vec![text("a ")], vec![], "a&#x20;\n"),
        (vec![text("1.")], vec![], "1\\.\n"),
        (vec![text("a\t")], vec![], "a&#x9;\n"),
        (vec![], vec![soft(), text("a")], "&#xA;a\n"),
    ];
    let write = |before: &[(EventKind<'static>, Option<&'static str>)],
                 silent: Option<&(EventKind<'static>, Vec<EventKind<'static>>)>,
                 after: &[(EventKind<'static>, Option<&'static str>)]| {
        // Built by edits in a session, and rebuilt by `as_built`, as the commit would normalize it.
        let document = new_session(|mut editor| {
            let root = editor.view().root().id();
            let paragraph = editor
                .append_child(root, EventKind::Start(Tag::Paragraph))
                .unwrap();
            fn append<'id>(
                editor: &mut Editor<'id>,
                paragraph: NodeId<'id>,
                (kind, inner): &(EventKind<'static>, Option<&'static str>),
            ) {
                let node = editor.append_child(paragraph, kind.clone()).unwrap();
                if let Some(inner) = inner {
                    editor
                        .append_child(node, EventKind::Text(Text::Literal(inner)))
                        .unwrap();
                }
            }
            before
                .iter()
                .for_each(|node| append(&mut editor, paragraph, node));
            if let Some((kind, children)) = silent {
                let node = editor.append_child(paragraph, kind.clone()).unwrap();
                for child in children {
                    editor.append_child(node, child.clone()).unwrap();
                }
            }
            after
                .iter()
                .for_each(|node| append(&mut editor, paragraph, node));
            as_built(editor.view())
        });
        to_markdown(&document).unwrap()
    };
    for (before, after, expected) in &cases {
        assert_eq!(write(before, None, after), *expected);
        for node in &silent {
            assert_eq!(write(before, Some(node), after), *expected, "{node:?}");
        }
    }
}

/// An inline document is written as a paragraph's content, which no hard break ends, so one that
/// ends in a hard break has no spelling (#461), whatever writes nothing after it: `a` and a hard
/// break, with or without an empty emphasis or inline HTML without a value after them, is refused
/// rather than written `a\`, which reads back as text.
#[test]
fn an_inline_document_ends_with_what_it_writes() {
    let empty = [
        None,
        Some(EventKind::Start(Tag::Emphasis)),
        Some(EventKind::Html {
            value: Text::Literal(""),
            block: false,
        }),
    ];
    for after in empty {
        // Built by edits in a session, and rebuilt by `as_built`, as the commit would normalize it.
        let document = new_session(|mut editor| {
            let root = editor.view().root().id();
            editor
                .append_child(root, EventKind::Text(Text::Literal("a")))
                .unwrap();
            editor.append_child(root, EventKind::HardBreak).unwrap();
            if let Some(after) = after.clone() {
                editor.append_child(root, after).unwrap();
            }
            as_built(editor.view())
        });
        let error = to_markdown(&document).unwrap_err();
        assert_eq!(error.rule_id, "unwritable-node", "{after:?}");
    }
}

/// `runs_as_planned` answers for any tree, normalized or not, without panicking, as the runs
/// it checks are those written, whatever the plan chose (#512): over parsed documents of the
/// attention, strikethrough, language, realistic, soup and edge corpora, each given a paragraph
/// of attention that the first paragraph's last child is moved into, then random moves of nodes
/// into other nodes and appends of attention, with text or without, and of inline HTML without a
/// value, under two writer options, it is asked of every node.
#[test]
fn runs_are_checked_after_random_moves_and_appends() {
    use support::corpus::{self, Random};
    let corpora: [fn(&mut Random) -> String; 6] = [
        corpus::attention,
        corpus::strike,
        corpus::language,
        corpus::realistic,
        corpus::soup,
        corpus::edge,
    ];
    let samples = sweep::size(60, 1_500);
    let writers = [
        base_markdown::MarkdownOptions::default(),
        base_markdown::MarkdownOptions {
            emphasis: '_',
            strong: '_',
            line_wrapping: base_markdown::LineWrapping::Unwrap,
            ..base_markdown::MarkdownOptions::default()
        },
    ];
    let attention = [Tag::Emphasis, Tag::Strong, Tag::Delete];
    support::parallel::map(corpora.len() * samples, |index| {
        let mut random = Random((index as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let source = corpora[index / samples](&mut random);
        // The edits are made in a session; the tree they leave is checked as `as_built`
        // rebuilds it, as the commit would normalize it.
        let document = Document::parse(source.as_str(), &ParseOptions::gfm()).unwrap();
        let document = document.edit(base_markdown::MarkdownOptions::default(), |mut editor| {
            let root = editor.root_id();
            if let Ok(paragraph) = editor.append_child(root, EventKind::Start(Tag::Paragraph)) {
                let _ = editor.append_child(paragraph, EventKind::Text(Text::Literal("a ")));
                if let Ok(emphasis) =
                    editor.append_child(paragraph, EventKind::Start(Tag::Emphasis))
                {
                    let _ = editor.append_child(emphasis, EventKind::Text(Text::Literal("b")));
                }
                let first = editor
                    .view()
                    .node(root)
                    .unwrap()
                    .descendants()
                    .find(|node| matches!(node.kind(), EventKind::Start(Tag::Paragraph)))
                    .map(|node| node.id());
                if let Some(last) = first.and_then(|first| {
                    editor
                        .view()
                        .node(first)
                        .unwrap()
                        .children()
                        .map(|node| node.id())
                        .last()
                }) {
                    let _ = editor.attach(paragraph, last, None);
                }
            }
            for _ in 0..24 {
                let ids: Vec<_> = editor
                    .view()
                    .node(root)
                    .unwrap()
                    .descendants()
                    .map(|node| node.id())
                    .collect();
                let from = ids[random.below(ids.len())];
                let to = ids[random.below(ids.len())];
                match random.below(7) {
                    // Attention without children, which writes nothing.
                    0 => {
                        let kind = attention[random.below(attention.len())].clone();
                        let _ = editor.append_child(to, EventKind::Start(kind));
                    }
                    // Inline HTML without a value, which writes nothing too.
                    1 => {
                        let _ = editor.append_child(
                            to,
                            EventKind::Html {
                                value: Text::Literal(""),
                                block: false,
                            },
                        );
                    }
                    2 | 3 => {
                        let kind = attention[random.below(attention.len())].clone();
                        if let Ok(added) = editor.append_child(to, EventKind::Start(kind)) {
                            let _ = editor.append_child(added, EventKind::Text(Text::Literal("n")));
                        }
                    }
                    _ => {
                        let before = editor
                            .view()
                            .node(to)
                            .unwrap()
                            .children()
                            .map(|node| node.id())
                            .nth(random.below(3));
                        let _ = editor.attach(to, from, before);
                    }
                }
            }
            as_built(editor.view())
        });
        for options in &writers {
            for node in document.root().descendants() {
                // An error is the writer's to return; a panic fails the sweep.
                let _ = base_markdown::markdown::runs_as_planned(node, options);
            }
        }
    });
}

/// A block that writes nothing, a list without items or a paragraph holding only what writes
/// nothing, leaves its line empty, so in an item nothing is kept from it: an item that starts with
/// one is written as one that starts with an empty line, which cannot interrupt a paragraph and
/// which a blank line would end. A task item's checkbox is on its paragraph's line, so an empty
/// task's paragraph is no such block. Normalizing removes these blocks, so only writing a tree that
/// is not normalized, which is best effort (5.2), meets them.
#[test]
fn blocks_that_write_nothing_leave_an_empty_line() {
    let list = |start, tight| EventKind::Start(Tag::List { start, tight });
    let item = |checked| {
        EventKind::Start(Tag::Item {
            checked,
            spread: false,
        })
    };
    let paragraph = || EventKind::Start(Tag::Paragraph);
    let text = |value| EventKind::Text(Text::Literal(value));
    let html = |value| EventKind::Html {
        value: Text::Literal(value),
        block: true,
    };
    let definition = || EventKind::Definition {
        label: Text::Literal("a"),
        destination: Text::Literal("/d"),
        title: None,
    };
    // Each tree, as the depth and kind of its nodes in document order, `None` for a block that
    // writes nothing, and what it is written as.
    type Tree = Vec<(usize, Option<EventKind<'static>>)>;
    let trees: Vec<(Tree, &str)> = vec![
        (
            vec![
                (0, Some(list(None, true))),
                (1, Some(item(None))),
                (2, None),
                (2, Some(list(Some(10), true))),
                (3, Some(item(None))),
                (4, Some(paragraph())),
                (5, Some(text("a"))),
            ],
            "-\n  10. a\n",
        ),
        (
            vec![
                (0, Some(list(None, false))),
                (1, Some(item(None))),
                (2, Some(definition())),
                (2, Some(list(None, true))),
                (3, Some(item(None))),
                (4, None),
                (4, Some(html("<!-- c"))),
            ],
            "- [a]: /d\n\n  -\n    <!-- c\n",
        ),
        (
            vec![
                (0, Some(list(None, false))),
                (1, Some(item(None))),
                (2, Some(paragraph())),
                (3, Some(text("a"))),
                (2, Some(list(None, true))),
                (3, Some(item(None))),
                (4, None),
                (1, Some(item(None))),
                (2, Some(paragraph())),
                (3, Some(text("b"))),
            ],
            "- a\n\n  -\n\n- b\n",
        ),
        // The spaces after a marker alone on its line do not move the item's content.
        (
            vec![
                (0, Some(list(None, true))),
                (1, Some(item(None))),
                (2, Some(list(None, true))),
                (3, Some(item(None))),
                (4, None),
                (2, Some(html("  <div>"))),
            ],
            "-\n   -\n    <div>\n",
        ),
        // The empty paragraph is no text that the list after it would have to interrupt.
        (
            vec![
                (0, Some(list(None, true))),
                (1, Some(item(None))),
                (2, None),
                (2, Some(list(None, true))),
                (3, Some(item(None))),
                (4, Some(list(None, true))),
                (5, Some(item(None))),
                (4, Some(html("   <div>"))),
            ],
            "-\n  -\n      -\n       <div>\n",
        ),
        // An empty item takes the HTML block after its list where the item around both asks for no
        // blank line, in a loose list too, so that item starts with an empty line as well, which
        // cannot interrupt the definition.
        (
            vec![
                (0, Some(list(None, false))),
                (1, Some(item(None))),
                (2, Some(definition())),
                (2, Some(list(None, false))),
                (3, Some(item(None))),
                (4, Some(list(None, false))),
                (5, Some(item(None))),
                (4, Some(html("   <div>"))),
            ],
            "- [a]: /d\n\n  -\n      -\n       <div>\n",
        ),
        // An item that holds only what writes nothing ends at a blank line, as an empty one does, so
        // it takes no HTML block after one.
        (
            vec![
                (0, Some(list(None, false))),
                (1, Some(item(None))),
                (2, Some(paragraph())),
                (3, Some(text("a"))),
                (2, Some(list(None, false))),
                (
                    3,
                    Some(EventKind::Start(Tag::Item {
                        checked: None,
                        spread: true,
                    })),
                ),
                (4, Some(list(None, false))),
                (5, Some(item(None))),
                (6, None),
                (4, Some(html("   <div>"))),
            ],
            "- a\n  - -\n\n       <div>\n",
        ),
        // An empty task's checkbox is text on the line.
        (
            vec![
                (0, Some(list(None, false))),
                (1, Some(item(Some(false)))),
                (2, None),
                (2, Some(list(Some(10), true))),
                (3, Some(item(None))),
                (4, Some(paragraph())),
                (5, Some(text("a"))),
            ],
            "- [ ]\n\n  10. a\n",
        ),
    ];
    let emphasis = || EventKind::Start(Tag::Emphasis);
    let empty_html = || EventKind::Html {
        value: Text::Literal(""),
        block: false,
    };
    // Each block that writes nothing, as its nodes below it.
    let silent: Vec<Tree> = vec![
        vec![(0, Some(paragraph()))],
        vec![(0, Some(paragraph())), (1, Some(text("")))],
        vec![
            (0, Some(paragraph())),
            (1, Some(empty_html())),
            (1, Some(emphasis())),
            (2, Some(EventKind::Start(Tag::Strong))),
            (3, Some(text(""))),
        ],
        vec![(0, Some(list(None, true)))],
    ];
    for (tree, written) in trees {
        for block in &silent {
            let task = tree.iter().any(|(_, kind)| {
                matches!(
                    kind,
                    Some(EventKind::Start(Tag::Item {
                        checked: Some(_),
                        ..
                    }))
                )
            });
            if task && matches!(block[0].1, Some(EventKind::Start(Tag::List { .. }))) {
                continue;
            }
            // Built by edits in a session; written as `as_built` rebuilds it, as the commit
            // would normalize it, and normalized in the session.
            new_session(|mut editor| {
                let mut parents = vec![editor.view().root().id()];
                for (depth, kind) in &tree {
                    let nodes = match kind {
                        Some(kind) => vec![(0, Some(kind.clone()))],
                        None => block.clone(),
                    };
                    for (below, kind) in nodes {
                        parents.truncate(depth + below + 1);
                        let parent = *parents.last().unwrap();
                        parents.push(editor.append_child(parent, kind.unwrap()).unwrap());
                    }
                }
                // A list after one without items takes the other bullet.
                let output = markdown(&editor).unwrap().replace('*', "-");
                assert_eq!(output, written, "{:?}", block);
                let read = edit(
                    Document::parse(written, &ParseOptions::default()).unwrap(),
                    normalize_and_commit,
                );
                let document = normalize_and_commit(editor);
                assert_eq!(rendered(&read), rendered(&document), "{:?}", written);
                assert!(to_markdown(&document).is_ok(), "{:?}", written);
            });
        }
    }
}

/// An item that starts with one or two empty items before an HTML block that the last would take
/// starts with an empty line, which lets their markers move past the HTML block: after one, an HTML
/// block indented two columns or more, and after two, in one list or two, one indented three. After
/// a definition or paragraph, which such an item cannot interrupt, its list is then written after a
/// blank line, whether an item asks for one or not, so each of these trees is written.
#[test]
fn an_item_starts_empty_before_html_that_the_empty_items_in_it_would_take() {
    let build = |definition: bool, tight: bool, spread: bool, lists: &[usize], html| {
        // Built by edits in a session, in which normalizing meets the tree as they left it.
        new_session(|mut editor| {
            // Append a list of `count` items to `parent`, and return the last.
            fn list<'id>(
                editor: &mut Editor<'id>,
                parent: NodeId<'id>,
                (tight, spread): (bool, bool),
                count: usize,
            ) -> NodeId<'id> {
                let list = EventKind::Start(Tag::List { start: None, tight });
                let list = editor.append_child(parent, list).unwrap();
                let mut last = list;
                for _ in 0..count {
                    let item = EventKind::Start(Tag::Item {
                        checked: None,
                        spread,
                    });
                    last = editor.append_child(list, item).unwrap();
                }
                last
            }
            let root = editor.view().root().id();
            let outer = list(&mut editor, root, (tight, spread), 1);
            if definition {
                let definition = EventKind::Definition {
                    label: Text::Literal("a"),
                    destination: Text::Literal("/d"),
                    title: None,
                };
                editor.append_child(outer, definition).unwrap();
            } else {
                let paragraph = EventKind::Start(Tag::Paragraph);
                let paragraph = editor.append_child(outer, paragraph).unwrap();
                let text = EventKind::Text(Text::Literal("p"));
                editor.append_child(paragraph, text).unwrap();
            }
            let inner = list(&mut editor, outer, (tight, false), 1);
            for &count in lists {
                list(&mut editor, inner, (tight, false), count);
            }
            let html = EventKind::Html {
                value: Text::Literal(html),
                block: true,
            };
            editor.append_child(inner, html).unwrap();
            markdown(&editor).unwrap();
            normalize_and_commit(editor)
        })
    };
    // Each inner item's lists, as the items each holds, and HTML block, and what follows the text
    // in a tight list. Where the last marker can move past the HTML block, the list interrupts the
    // text.
    for (lists, html, written) in [
        (&[1][..], " <div>", "\n  - -\n     <div>\n"),
        (&[1], "  <div>", "\n\n  -\n     -\n      <div>\n"),
        (&[1], "   <div>", "\n\n  -\n      -\n       <div>\n"),
        (&[2], "  <div>", "\n  - -\n     -\n      <div>\n"),
        (&[2], "   <div>", "\n\n  -\n     -\n      -\n       <div>\n"),
        (&[1, 1], "  <div>", "\n  - -\n     *\n      <div>\n"),
        (
            &[1, 1],
            "   <div>",
            "\n\n  -\n     -\n      *\n       <div>\n",
        ),
        (&[3], "   <div>", "\n  - -\n     -\n      -\n       <div>\n"),
    ] {
        for (definition, before) in [(true, "[a]: /d"), (false, "p")] {
            for (tight, spread) in [(true, false), (false, false), (false, true)] {
                let document = build(definition, tight, spread, lists, html);
                let output = to_markdown(&document).unwrap();
                if tight {
                    assert_eq!(output, format!("- {before}{written}"));
                }
                let read = Document::parse(output.clone(), &ParseOptions::default()).unwrap();
                assert_eq!(rendered(&read), rendered(&document), "{output:?}");
                let read = edit(read, normalize_and_commit);
                assert_eq!(rendered(&read), rendered(&document), "{output:?}");
                assert_eq!(to_markdown(&read).unwrap(), output);
            }
        }
    }
}

/// A link is written in the form it has without the nodes that write nothing in it and around it:
/// bare or in angle brackets as its source, and bare before a language, where no other form has a
/// spelling. A link written alone is judged by the siblings around it too, which are not among the
/// nodes written.
#[test]
fn what_writes_nothing_changes_no_form_of_a_link() {
    // The first link of `document`.
    fn link_of<S: AsRef<str>>(document: &Document<S>) -> NodeRef<'_, Committed, S> {
        document
            .root()
            .descendants()
            .find(|node| matches!(node.kind(), EventKind::Start(Tag::Link(_))))
            .unwrap()
    }
    // `node`, a node of `document`, written alone.
    fn alone(document: &Document<String>, node: NodeRef<'_, Committed, String>) -> String {
        let resolution = document.resolve();
        let written = resolution
            .at(node)
            .unwrap()
            .to_markdown_node(&Default::default());
        written.unwrap()
    }
    let html = || EventKind::Html {
        value: Text::Literal(""),
        block: false,
    };
    let silent = [
        (EventKind::Text(Text::Literal("")), None),
        (html(), None),
        (EventKind::Start(Tag::Emphasis), None),
        (EventKind::Start(Tag::Strong), Some(html())),
    ];
    for source in [
        "see https://a.bc now\n",
        "https://a.bc\nnext\n",
        "<https://a.bc> x\n",
        "*https://a.bc*rust:`v`\n",
        "x *y www.a.bc*k:`c`\n",
        "x ***a@b.cd***k:`c`\n",
        "| https://a.bc |\n| --- |\n",
    ] {
        let parsed = Document::parse(source.to_owned(), &ParseOptions::default()).unwrap();
        assert_eq!(to_markdown(&parsed).unwrap(), source);
        // The edits are made in a session, whose tree is written as `as_built` rebuilds it, as
        // the commit would normalize it: without the syntax the parser recorded, so the tree is
        // compared with the parsed one rebuilt so without edits.
        let unedited = edit(parsed.clone(), |editor| as_built(editor.view()));
        assert_eq!(to_markdown(&unedited).unwrap(), source);
        let link = link_of(&parsed);
        // The nodes of the tree of `root` that hold phrasing, in document order.
        fn parents<B, S: AsRef<str>>(root: NodeRef<'_, B, S>) -> Vec<NodeRef<'_, B, S>> {
            root.descendants()
                .filter(|node| {
                    matches!(
                        node.kind(),
                        EventKind::Start(
                            Tag::Paragraph
                                | Tag::TableCell
                                | Tag::Emphasis
                                | Tag::Strong
                                | Tag::Link(_)
                        )
                    )
                })
                .collect()
        }
        for (index, parent) in parents(parsed.root()).into_iter().enumerate() {
            // Each place is before a child, by its position, or at the end.
            for place in 0..=parent.children().count() {
                for (kind, child) in &silent {
                    edit(parsed.clone(), |mut editor| {
                        let parent = parents(editor.view().root())[index].id();
                        let before = editor.children(parent).nth(place);
                        let node = editor.append_child(parent, kind.clone()).unwrap();
                        if let Some(child) = child {
                            editor.append_child(node, child.clone()).unwrap();
                        }
                        editor.detach(node).unwrap();
                        editor.attach(parent, node, before).unwrap();
                        let document = as_built(editor.view());
                        let context = format!("{source:?}, {kind:?} in {parent:?} at {before:?}");
                        assert_eq!(to_markdown(&document).unwrap(), source, "{context}");
                        assert_eq!(
                            alone(&document, link_of(&document)),
                            alone(&unedited, link_of(&unedited)),
                            "{context}"
                        );
                        assert_eq!(
                            alone(&unedited, link_of(&unedited)),
                            alone(&parsed, link),
                            "{context}"
                        );
                    });
                }
            }
        }
    }
}

/// What writes nothing after whitespace that follows a link does not hide that the whitespace ends
/// the paragraph, where it is written as a reference, which a bare link would take.
#[test]
fn what_writes_nothing_after_whitespace_keeps_a_link_from_it() {
    let html = || EventKind::Html {
        value: Text::Literal(""),
        block: false,
    };
    // The link's source, the text that replaces what follows it on its line, if any, and what the
    // paragraph is then written as.
    for (source, text, expected) in [
        ("https://a.bc x", Some(" "), "<https://a.bc>&#x20;\n"),
        ("https://a.bc\nx", None, "<https://a.bc>&#xA;\n"),
    ] {
        for silent in [false, true] {
            let document = Document::parse(source.to_owned(), &ParseOptions::default()).unwrap();
            // The edits are made in a session, whose tree is written as `as_built` rebuilds it,
            // as the commit would normalize it, without the syntax the parser recorded.
            edit(document, |mut editor| {
                let paragraph = editor.children(editor.root_id()).next().unwrap();
                let last = editor.children(paragraph).last().unwrap();
                if let Some(text) = text {
                    editor.set_text(last, text).unwrap();
                } else {
                    editor.detach(last).unwrap();
                }
                if silent {
                    editor.append_child(paragraph, html()).unwrap();
                }
                assert_eq!(
                    to_markdown(&as_built(editor.view())).unwrap(),
                    expected,
                    "{source:?}, {silent}"
                );
            });
        }
    }
}

/// A link before a language is judged by what is written around it in time linear in the nodes
/// between them that write nothing.
#[test]
#[cfg(linear_time)]
fn writing_a_link_among_what_writes_nothing_is_linear() {
    assert_linear("to_markdown of a link among empty nodes", 64, |count| {
        let source = "*x https://a.bc*rust:`v`\n";
        let document = Document::parse(source.to_owned(), &ParseOptions::default()).unwrap();
        // The edits are made in a session outside the timed part, whose tree is written as
        // `as_built` rebuilds it, as the commit would normalize it, without the syntax the
        // parser recorded.
        let document = edit(document, |mut editor| {
            let paragraph = editor.children(editor.root_id()).next().unwrap();
            let emphasis = editor.children(paragraph).next().unwrap();
            let code = editor.children(paragraph).last();
            let link = editor.children(emphasis).last();
            // The runs go before a link, and before code with a language.
            let kind = |id: Option<_>| editor.node(id.unwrap()).unwrap().kind().clone();
            assert!(matches!(kind(link), EventKind::Start(Tag::Link(_))));
            assert!(matches!(
                kind(code),
                EventKind::Code {
                    language: Some(_),
                    ..
                }
            ));
            for (parent, before) in [(emphasis, link), (emphasis, None), (paragraph, code)] {
                for _ in 0..count {
                    let node = editor
                        .append_child(parent, EventKind::Start(Tag::Strong))
                        .unwrap();
                    editor.detach(node).unwrap();
                    editor.attach(parent, node, before).unwrap();
                }
            }
            as_built(editor.view())
        });
        timed(|| assert_eq!(to_markdown(&document).unwrap(), source))
    });
}

/// Writing a long run of nodes that write nothing between two that do, and attention that holds
/// only such a run, takes time linear in the run: each is found to write nothing once, and left
/// out of the children written before anything peeks past it.
#[test]
#[cfg(linear_time)]
fn writing_runs_of_what_writes_nothing_is_linear() {
    assert_linear("to_markdown of runs that write nothing", 64, |count| {
        // Built by edits in a session outside the timed part, and written as `as_built`
        // rebuilds it, as the commit would normalize it.
        let document = new_session(|mut editor| {
            let root = editor.view().root().id();
            let paragraph = editor
                .append_child(root, EventKind::Start(Tag::Paragraph))
                .unwrap();
            editor
                .append_child(paragraph, EventKind::Text(Text::Literal("x!")))
                .unwrap();
            let html = || EventKind::Html {
                value: Text::Literal(""),
                block: false,
            };
            for _ in 0..count {
                editor
                    .append_child(paragraph, EventKind::Start(Tag::Emphasis))
                    .unwrap();
                editor.append_child(paragraph, html()).unwrap();
            }
            let holding = editor
                .append_child(paragraph, EventKind::Start(Tag::Strong))
                .unwrap();
            for _ in 0..count {
                let empty = editor
                    .append_child(holding, EventKind::Start(Tag::Delete))
                    .unwrap();
                editor.append_child(empty, html()).unwrap();
            }
            let link = editor
                .append_child(
                    paragraph,
                    EventKind::Start(Tag::Link(Target::Resource {
                        destination: Text::Literal("/u"),
                        title: None,
                    })),
                )
                .unwrap();
            editor
                .append_child(link, EventKind::Text(Text::Literal("l")))
                .unwrap();
            as_built(editor.view())
        });
        timed(|| {
            assert_eq!(to_markdown(&document).unwrap(), "x\\![l](/u)\n");
        })
    });
}

/// Writing each node of a document of attention that is not normalized, one at a time, takes
/// time linear in the document: no write walks more than the subtree it writes, in debug builds
/// either (#512).
#[test]
#[cfg(linear_time)]
fn writing_each_node_of_unnormalized_attention_is_linear() {
    assert_linear("to_markdown_node on each node", 64, |count| {
        // Built in a session outside the timed part, and written as `as_built` rebuilds it.
        let document = new_session(|mut editor| {
            let root = editor.view().root().id();
            for _ in 0..count {
                append_unnormalized_attention(&mut editor, root);
            }
            as_built(editor.view())
        });
        let nodes: Vec<_> = document.root().descendants().collect();
        timed(|| {
            let resolution = document.resolve();
            for &node in &nodes {
                let _ = resolution
                    .at(node)
                    .unwrap()
                    .to_markdown_node(&Default::default());
            }
        })
    });
}

fn random_phrasing(random: &mut Random, depth: u32) -> Vec<Result<Event<'static>, StreamError>> {
    let mut events = Vec::new();
    for _ in 0..random.below(6) {
        let choice = random.below(if depth == 0 { 7 } else { 11 });
        match choice {
            0 => events.push(text("")),
            1 => events.push(text(
                ["a", "*", " ", "_", "\u{a0}", "\t", "\n", " a\t", "b\n "]
                    [random.below(9) as usize],
            )),
            2 => events.push(text("~")),
            3 => events.push(hard()),
            4 => events.push(soft()),
            5 => events.push(code(
                ["a", " "][random.below(2) as usize],
                [None, Some("x")][random.below(2) as usize],
            )),
            6 => events.push(code("m", None)),
            7 => events.extend(emphasis(random_phrasing(random, depth - 1))),
            8 => events.extend(strong(random_phrasing(random, depth - 1))),
            9 => events.extend(link(random_phrasing(random, depth - 1))),
            _ => events.extend(delete(random_phrasing(random, depth - 1))),
        }
    }
    events
}

/// A document of random blocks, each holding random phrasing: paragraphs, headings, table cells, task items and block quotes, with separators between some of them.
fn random_document(random: &mut Random) -> Document<String> {
    let mut events = Vec::new();
    for _ in 0..1 + random.below(3) {
        let phrasing = random_phrasing(random, 4);
        let block = match random.below(6) {
            0 => heading(phrasing),
            1 => table(without_breaks(phrasing)),
            2 => attention(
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
                    paragraph(phrasing),
                ),
            ),
            3 => attention(Tag::BlockQuote, TagKind::BlockQuote, paragraph(phrasing)),
            _ => paragraph(phrasing),
        };
        events.extend(block);
        if random.below(2) == 0 {
            events.push(separator());
        }
    }
    build_blocks(events, unsettled)
}

/// The Markdown for `result`, or `None` where it has a node with no spelling that reads back,
/// which is an answer too.
fn written(result: Result<String, base_markdown::message::Message>) -> Option<String> {
    match result {
        Ok(markdown) => Some(markdown),
        Err(error) if error.rule_id == "unwritable-node" => None,
        Err(error) => panic!("{}", error),
    }
}

/// A table with a head row of one cell holding `children`.
/// Phrasing without its soft and hard breaks, which a table cell cannot hold.
fn without_breaks(
    events: Vec<Result<Event<'static>, StreamError>>,
) -> Vec<Result<Event<'static>, StreamError>> {
    events
        .into_iter()
        .filter(|event| {
            !matches!(
                event,
                Ok(Event {
                    kind: EventKind::SoftBreak(_) | EventKind::HardBreak,
                    ..
                })
            )
        })
        .collect()
}

/// The tree of `block` with what normalizing removes as unwritable taken out by hand: inline HTML without a value, and lists without items.
fn without_unwritable(block: &Block) -> Option<Block> {
    let blocks = |blocks: &[Block]| blocks.iter().filter_map(without_unwritable).collect();
    Some(match block {
        Block::Task(phrasing) => Block::Task(phrasing.clone()),
        Block::Paragraph(phrasing) => Block::Paragraph(
            phrasing
                .iter()
                .filter(|kind| {
                    !matches!(kind, EventKind::Html { value, .. } if value.resolve("").unwrap().is_empty())
                })
                .cloned()
                .collect(),
        ),
        Block::List(_, _, items) if items.is_empty() => return None,
        Block::List(start, tight, items) => Block::List(
            *start,
            *tight,
            items
                .iter()
                .map(|(spread, children)| (*spread, blocks(children)))
                .collect(),
        ),
        Block::Quote(children) => Block::Quote(blocks(children)),
        Block::Footnote(children) => Block::Footnote(blocks(children)),
        Block::Heading(phrasing) => Block::Heading(phrasing.clone()),
        Block::Table => Block::Table,
        Block::Leaf(kind) => Block::Leaf(kind.clone()),
        Block::Code => Block::Code,
        Block::Separator => Block::Separator,
    })
}

fn random_flow(random: &mut Random, depth: u32) -> Vec<Block> {
    // Inline HTML is empty or one construct (#193), and an HTML block one block construct (#257).
    let html = |random: &mut Random, block: bool| EventKind::Html {
        value: Text::Literal(if block {
            ["<b>", "<div>", "<!-- x -->"][random.below(3) as usize]
        } else {
            ["", "", "<b>", "</b>", "<!---->", "<?x?>"][random.below(6) as usize]
        }),
        block,
    };
    (0..random.below(4))
        .map(|_| match random.below(if depth == 0 { 2 } else { 5 }) {
            0 => Block::Paragraph(
                (0..1 + random.below(3))
                    .map(|_| match random.below(3) {
                        0 => html(random, false),
                        _ => EventKind::Text(Text::from(
                            ["a", " ", "b"][random.below(3) as usize].to_owned(),
                        )),
                    })
                    .collect(),
            ),
            1 => Block::Leaf(html(random, true)),
            2 => Block::Quote(random_flow(random, depth - 1)),
            _ => {
                let tight = random.below(2) == 0;
                Block::List(
                    None,
                    tight,
                    (0..random.below(3))
                        .map(|_| (!tight, random_flow(random, depth - 1)))
                        .collect(),
                )
            }
        })
        .collect()
}

/// Append to `parent` a paragraph of attention that is not normalized: empty strikethrough and an
/// empty link beside nested emphasis that holds soft breaks in a row.
fn append_unnormalized_attention<'id>(editor: &mut Editor<'id, String>, parent: NodeId<'id>) {
    let paragraph = editor
        .append_child(parent, EventKind::Start(Tag::Paragraph))
        .unwrap();
    let link = || {
        EventKind::Start(Tag::Link(Target::Resource {
            destination: Text::Literal("u"),
            title: None,
        }))
    };
    let soft = || EventKind::SoftBreak(Text::Literal("\n"));
    editor
        .append_child(paragraph, EventKind::Start(Tag::Delete))
        .unwrap();
    editor
        .append_child(paragraph, EventKind::Text(Text::Literal(" ")))
        .unwrap();
    let outer = editor
        .append_child(paragraph, EventKind::Start(Tag::Emphasis))
        .unwrap();
    let middle = editor
        .append_child(outer, EventKind::Start(Tag::Emphasis))
        .unwrap();
    let inner = editor
        .append_child(middle, EventKind::Start(Tag::Emphasis))
        .unwrap();
    editor
        .append_child(
            inner,
            EventKind::Code {
                value: Text::Literal("c"),
                language: None,
            },
        )
        .unwrap();
    editor.append_child(inner, soft()).unwrap();
    editor.append_child(inner, soft()).unwrap();
    let text_link = editor.append_child(middle, link()).unwrap();
    editor
        .append_child(text_link, EventKind::Text(Text::Literal("_")))
        .unwrap();
    editor
        .append_child(middle, EventKind::Text(Text::Literal("a")))
        .unwrap();
    editor.append_child(outer, link()).unwrap();
}

struct Random(u64);

impl Random {
    fn below(&mut self, bound: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % bound
    }
}

/// Time normalizing the document from `build` and serializing the result, with `size` against eight times as many units. Serializing a small tree before normalizing checks that it does not panic, though it may have no spelling; that need not be linear, so it is not timed.
/// The tree is built, and its session opened and committed, outside the timed parts, so the work
/// timed is normalizing, and checking and serializing what it left.
#[cfg_attr(not(linear_time), allow(dead_code))]
fn assert_normalize_linear(label: &str, size: usize, build: impl Fn(usize) -> Document) {
    let _ = to_markdown(&build(size));
    assert_linear(label, size, |size| {
        edit(build(size), |mut editor| {
            let normalizing = timed(|| editor.normalize());
            let document = commit_unchanged(editor);
            normalizing
                + timed(|| {
                    assert!(unchanged_by_normalize(&document));
                    to_markdown(&document).unwrap();
                })
        })
    });
}

/// The tree of `editor`'s session written as it is, not normalized, which only a document writes,
/// so it is rebuilt by `as_built` and its session ended without its commit.
fn markdown<S: AsRef<str>>(
    editor: &Editor<'_, S>,
) -> Result<String, base_markdown::message::Message> {
    to_markdown(&as_built(editor.view()))
}
