// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

// `Editor::insert_from` copies content from another document into the one its session edits
// (#224).

#[path = "helpers/insert_from.rs"]
mod helpers;
mod support;
use helpers::{check, failed, html, parse};

use base_markdown::{
    stream::{EventKind, StreamError, Tag},
    CompileOptions, Document, Editor, HeadingOptions, InsertOptions, NodeId, NodeRef, View,
};
use support::fixture::to_markdown;
use support::linear::timed;
use support::session::{commit_unchanged, edit, Read};

fn heading(editor: &mut Editor, text: &str) -> NodeId {
    editor
        .resolution()
        .headings(&HeadingOptions::default())
        .into_iter()
        .find(|heading| heading.text == text)
        .unwrap()
        .node
        .id()
}

// Insert all of `source`'s root children at the end of the section of the heading `text`.
fn insert_under(
    editor: &mut Editor,
    text: &str,
    source: &Document,
    options: &InsertOptions,
) -> Result<base_markdown::Inserted, StreamError> {
    let heading = heading(editor, text);
    let last = editor
        .view()
        .node(heading)
        .unwrap()
        .heading_section_last(true)
        .map(|node| node.id())
        .unwrap();
    let root = editor.view().root();
    editor.insert_from(root.id(), Some(last), source.root().children(), options)
}

/// Inserting is pasting, for names: the copies keep the names and definitions written in them,
/// and each binds here as the first of its label in document order (contract 2.2, 6.3), so a
/// copied footnote definition of an identifier defined before it is a copy, which renders
/// nothing, and the calls copied with it call the one defined here.
#[test]
fn inserted_names_and_definitions_bind_as_pasted() {
    let (document, other) = edit(
        parse("# A\n\nText.[^n]\n\n# B\n\nMore.\n\n[^n]: Mine.\n"),
        |mut document| {
            let other = parse("New.[^n] [^m]\n\n[^n]: Theirs.\n\n[^m]: Also.\n");
            let inserted =
                insert_under(&mut document, "A", &other, &InsertOptions::default()).unwrap();
            // The paragraph, its separator and the two footnote definitions, which hold the blank line
            // after them, so no separator follows them.
            assert_eq!(inserted.nodes.len(), 4);
            // The copy of `n` comes first in document order, so it binds; `m` is new.
            let resolution = document.resolution();
            let theirs = inserted.nodes[2];
            let footnote = |identifier| {
                resolution
                    .footnote_definition(identifier)
                    .map(|node| node.id())
            };
            assert_eq!(footnote("N"), Some(theirs));
            assert_eq!(footnote("M"), Some(inserted.nodes[3]));
            (document.commit(), other)
        },
    );
    assert_eq!(
        to_markdown(&document).unwrap(),
        "# A\n\nText.[^n]\n\nNew.[^n] [^m]\n\n[^n]: Theirs.\n\n[^m]: Also.\n\n# B\n\nMore.\n\n\
         [^n]: Mine.\n"
    );
    check(&document, "pasted");
    // Inserted after the definition here, it is a copy, and `n` keeps calling `Mine.`.
    let document = parse("# A\n\nText.[^n]\n\n[^n]: Mine.\n\n# B\n");
    edit(document, |mut document| {
        let mine = document.resolution().footnote_definition("N").unwrap().id();
        insert_under(&mut document, "B", &other, &InsertOptions::default()).unwrap();
        let bound = document
            .resolution()
            .footnote_definition("N")
            .map(|node| node.id());
        assert_eq!(bound, Some(mine));
        check(&document.commit(), "a copy");
    });
}

#[test]
fn headings_shift_and_a_level_out_of_range_is_rejected() {
    let other = parse("# One\n\n## Two\n\n[^n]\n\n[^n]: ### Three\n");
    for (shift, result) in [
        (0, Some([1, 2, 3])),
        (2, Some([3, 4, 5])),
        (3, Some([4, 5, 6])),
        (4, None),
        (-1, None),
        (i8::MIN, None),
        (i8::MAX, None),
    ] {
        let document = parse("# A\n");
        let before = format!("{:?}", document);
        edit(document, |mut document| {
            let options = InsertOptions {
                heading_shift: shift,
            };
            let inserted = insert_under(&mut document, "A", &other, &options);
            match result {
                Some(levels) => {
                    inserted.unwrap();
                    let found: Vec<u8> = document
                        .resolution()
                        .headings(&HeadingOptions::default())
                        .into_iter()
                        .skip(1)
                        .map(|heading| heading.level)
                        .collect();
                    assert_eq!(found, levels, "{}", shift);
                }
                None => {
                    assert_eq!(failed(inserted), "InvalidValue", "{}", shift);
                    // A session in which no edit succeeded gives the document back as it was.
                    assert_eq!(format!("{:?}", document.commit()), before);
                }
            }
        });
    }
}

/// Copies into a detached tree bind there, by document order, as in any tree, and the tree can
/// then be attached where its labels are defined too: its definitions bind as the first of
/// their labels in the document they join.
#[test]
fn inserting_into_a_detached_tree_binds_in_it() {
    let document = parse("> [^n]\n>\n> [^n]: Mine.\n\n[^m]\n\n[^m]: Other.\n");
    edit(document, |mut document| {
        let quote = document.children(document.root_id()).next().unwrap();
        document.detach(quote).unwrap();
        let other = parse("[^n] [^m]\n\n[^n]: Theirs.\n\n[^m]: Theirs too.\n");
        let last = document
            .view()
            .node(quote)
            .unwrap()
            .children()
            .map(|node| node.id())
            .last();
        let inserted = document
            .insert_from(
                quote,
                last,
                other.root().children(),
                &InsertOptions::default(),
            )
            .unwrap();
        let view = document.view();
        let calls: Vec<NodeId> = view
            .node(quote)
            .unwrap()
            .descendants()
            .filter(|node| matches!(node.kind(), EventKind::FootnoteReference { .. }))
            .map(|node| node.id())
            .collect();
        // In the detached tree, `n` is bound by `Mine.`, which comes first, and `m` by the copy.
        let resolution = document.resolution();
        let view = resolution.view();
        let mine = view
            .node(quote)
            .unwrap()
            .descendants()
            .find(|&node| resolution.at(node).unwrap().text_content() == "Mine.")
            .unwrap();
        let html = |id: NodeId| {
            let mut output = String::new();
            resolution
                .node(id)
                .unwrap()
                .render_node(&CompileOptions::default(), &mut output)
                .unwrap();
            output
        };
        assert!(html(quote).contains("Mine."));
        assert!(!html(quote).contains("Theirs.<"));
        assert_eq!(calls.len(), 3);
        assert!(view
            .node(inserted.nodes[inserted.nodes.len() - 1])
            .unwrap()
            .descendants()
            .any(|node| resolution.at(node).unwrap().text_content() == "Theirs too."));
        let _ = mine;
        // Attached before the document's `m`, its copy of `m` binds it there.
        let root = view.root().id();
        let first = view.root().first_child().map(|node| node.id());
        document.attach(root, quote, first).unwrap();
        let resolution = document.resolution();
        let bound = resolution.footnote_definition("M").unwrap();
        assert!(resolution
            .view()
            .node(quote)
            .unwrap()
            .descendants()
            .any(|node| node == bound));
        check(&document.commit(), "detached");
    });
}

/// Replacing a section copies the replacement's root children as they are, its definitions
/// too, which bind as the first of their labels in document order, so here `m` is bound by the
/// copy, which comes first.
#[test]
fn replacing_a_section_copies_its_definitions() {
    let document = parse("# A\n\nOld.[^n]\n\n[^n]: Old.\n\n# B\n\n[^m]\n\n[^m]: Keep.\n");
    let replacement = parse("# A\n\nNew.[^n] [^m]\n\n[^n]: New.\n\n[^m]: Clash.\n\n[r]: /r\n");
    let document = edit(document, |mut document| {
        let root = document.root_id();
        assert!(document
            .replace_heading_section(root, 0, &replacement, true, false)
            .unwrap());
        let resolution = document.resolution();
        let clash = resolution.footnote_definition("M").unwrap();
        assert_eq!(resolution.at(clash).unwrap().text_content(), "Clash.");
        assert!(resolution.definition("r").is_some());
        document.commit()
    });
    assert_eq!(
        to_markdown(&document).unwrap(),
        "# A\n\nNew.[^n] [^m]\n\n[^n]: New.\n\n[^m]: Clash.\n\n[r]: /r\n\n# B\n\n[^m]\n\n[^m]: Keep.\n"
    );
    check(&document, "replace");
}

// Replacing a section leaves the references outside it bound when what it defined is still
// bound, and makes text, on normalizing, of those whose definition left with it and that no copy
// defines again. The replaced section, detached, is left as it is.
#[test]
fn replacing_a_section_unbinds_what_its_definitions_bound() {
    // The text of the document once its first section is replaced, and its Markdown once
    // normalized, which leaves the replaced section's call as it is.
    let replaced = |source: &str, replacement: &str| {
        let document = parse(source);
        let (document, text) = edit(document, |mut document| {
            let root = document.root_id();
            let heading = document
                .children(root)
                .position(|id| {
                    matches!(
                        document.node(id).unwrap().kind(),
                        EventKind::Start(Tag::Heading(1))
                    )
                })
                .unwrap();
            let old = document.children(root).nth(heading + 2).unwrap();
            assert!(document
                .replace_heading_section(root, heading, &parse(replacement), true, false)
                .unwrap());
            let text = document.resolution().node(root).unwrap().text_content();
            document.normalize();
            // The section's call is in a detached tree of its own, without its definition, until the
            // commit frees it.
            let view = document.view();
            assert!(view
                .node(old)
                .unwrap()
                .descendants()
                .any(|node| matches!(node.kind(), EventKind::FootnoteReference { .. })));
            // The commit frees it, and its own normalize changes nothing.
            (commit_unchanged(document), text)
        });
        (text, to_markdown(&document).unwrap())
    };
    let replacement = "# A\n\nNew.[^n]\n\n[^n]: New.\n";
    // The copy takes `n`, but `r` and `f` are bound no more.
    assert_eq!(
        replaced(
            "[r] [^n] [^f]\n\n# A\n\nOld.[^n]\n\n[r]: /a\n\n[^n]: Old.\n\n[^f]: F.\n\n# B\n\nb [^f]\n",
            replacement
        ),
        (
            "[r]  [^f]ANew.New.Bb [^f]".to_owned(),
            "\\[r] [^n] \\[^f]\n\n# A\n\nNew.[^n]\n\n[^n]: New.\n\n# B\n\nb \\[^f]\n".to_owned()
        )
    );
    // The copy takes `n`, so every reference outside the section stays bound.
    assert_eq!(
        replaced(
            "[^n]\n\n# A\n\nOld.[^n]\n\n[^n]: Old.\n\n# B\n\nb\n",
            replacement
        ),
        (
            "ANew.New.Bb".to_owned(),
            "[^n]\n\n# A\n\nNew.[^n]\n\n[^n]: New.\n\n# B\n\nb\n".to_owned()
        )
    );
}

/// Many inserts of a document with footnotes into one document, each after the last, take time
/// linear in the inserts, against the same inserts into many documents.
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn many_inserts_are_linear() {
    let other = parse("# h\n\nText [r] [^n].\n\n[^n]: Note.\n\n[r]: /r\n");
    let time = |documents: usize, inserts: usize| {
        // Each document's session opens outside the timed part, as the document is parsed there,
        // and the times of the sessions are added.
        (0..documents)
            .map(|_| {
                edit(parse("# A\n"), |mut document| {
                    timed(|| {
                        let root = document.view().root().id();
                        let mut last = document
                            .view()
                            .root()
                            .children()
                            .last()
                            .map(|node| node.id());
                        for _ in 0..inserts {
                            let inserted = document
                                .insert_from(
                                    root,
                                    last,
                                    other.root().children(),
                                    &InsertOptions::default(),
                                )
                                .unwrap();
                            last = inserted.nodes.last().copied();
                        }
                    })
                })
            })
            .sum::<std::time::Duration>()
    };
    support::linear::assert_against_control(
        "many inserts into one document",
        1 << 8,
        |size| time(1, size),
        |size| time(size, 1),
    );
}

/// Copying the text of a deep nest of emphasis, whose parents differ from one text to the next,
/// takes time linear in the nest, as does selecting deep and shallow nodes in turn: nothing
/// climbs from the selected nodes to their root (the review of #539).
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn copying_the_text_of_a_deep_nest_is_linear() {
    let nest = |depth: usize| parse(&("*a ".repeat(depth) + "z" + &"* c".repeat(depth) + "\n"));
    fn texts(source: &Document) -> Vec<NodeRef<'_>> {
        source
            .root()
            .descendants()
            .filter(|node| matches!(node.kind(), EventKind::Text(_)))
            .collect()
    }
    let insert = |nodes: Vec<NodeRef>| {
        let document = parse("x\n");
        // The session opens outside the timed part, as the document is parsed there.
        edit(document, |mut document| {
            let paragraph = document.children(document.root_id()).next().unwrap();
            timed(|| {
                document
                    .insert_from(paragraph, None, nodes, &InsertOptions::default())
                    .unwrap();
            })
        })
    };
    support::linear::assert_linear("insert_from of every text of a nest", 1 << 11, |depth| {
        let source = nest(depth);
        insert(texts(&source))
    });
    // The innermost text and the outermost, in turn, as many times as the nest is deep.
    support::linear::assert_linear("insert_from of deep and shallow texts", 1 << 11, |depth| {
        let source = nest(depth);
        let nodes = texts(&source);
        // A text before each level's inner emphasis and one after it, and the innermost's one.
        assert_eq!(nodes.len(), 2 * depth);
        let (shallow, deep) = (nodes[0], nodes[depth - 1]);
        // The innermost: its parent holds no emphasis.
        let mut siblings = deep.parent().unwrap().children();
        assert!(siblings.all(|node| !matches!(node.kind(), EventKind::Start(Tag::Emphasis))));
        insert((0..depth).flat_map(|_| [deep, shallow]).collect())
    });
}

#[test]
fn invalid_targets_and_sources_are_rejected() {
    let far = edit(parse("# a\n\nb\n\nc\n\nd\n"), |large| {
        large.descendants(large.root_id()).last().unwrap()
    });
    let document = parse("x\n");
    let source = parse("y\n");
    let before = to_markdown(&document).unwrap();
    let document = edit(document, |mut document| {
        assert_eq!(
            failed(document.insert_from(
                far,
                None,
                source.root().children(),
                &InsertOptions::default(),
            )),
            "InvalidRange"
        );
        document.commit()
    });
    assert_eq!(to_markdown(&document).unwrap(), before);
    // Only a heading has a section.
    let paragraph = document.root().first_child().unwrap();
    assert_eq!(paragraph.heading_section_last(true), None);
}

#[test]
fn inserting_into_an_empty_document() {
    let document = parse("");
    let source = parse("# a\n\nb[^1]\n\n[^1]: c\n");
    let document = edit(document, |mut document| {
        let root = document.root_id();
        document
            .insert_from(
                root,
                None,
                source.root().children(),
                &InsertOptions::default(),
            )
            .unwrap();
        document.commit()
    });
    assert_eq!(to_markdown(&document).unwrap(), "# a\n\nb[^1]\n\n[^1]: c\n");
    check(&document, "empty");
}

#[test]
fn a_separator_before_a_block_stays_apart_in_a_tight_item() {
    let document = parse("- # h\n  # i\n- b\n");
    let document = edit(document, |mut document| {
        let list = document.children(document.root_id()).next().unwrap();
        let item = document.children(list).next().unwrap();
        let heading = document.children(item).next().unwrap();
        let source = parse("x\n\ny\n");
        let selected: Vec<NodeRef> = source.root().children().take(2).collect();
        document
            .insert_from(item, Some(heading), selected, &InsertOptions::default())
            .unwrap();
        document.commit()
    });
    check(&document, "tight");
    assert_eq!(to_markdown(&document).unwrap(), "- # h\n  x\n  # i\n- b\n");
}

#[test]
fn adjacent_blocks_keep_an_item_tight_in_a_loose_list() {
    let document = parse("- a\n\n- b\n");
    edit(document, |mut document| {
        let list = document.children(document.root_id()).next().unwrap();
        let item = document.children(list).next().unwrap();
        let paragraph = document.children(item).next().unwrap();
        let source = parse("# h\ntext\n");
        document
            .insert_from(
                item,
                Some(paragraph),
                source.root().children(),
                &InsertOptions::default(),
            )
            .unwrap();
        check(&document.commit(), "loose");
    });
}

/// Into an item of a tight list, a copied paragraph beside one of the item's gets the separator
/// between them that keeps them two paragraphs, before the first copy and after the last.
#[test]
fn copied_paragraphs_stay_apart_in_a_tight_item() {
    let source = parse("Para\n");
    for (first, expected) in [
        (true, "<ul>\n<li>a\nPara</li>\n<li>b</li>\n</ul>\n"),
        (false, "<ul>\n<li>Para\na</li>\n<li>b</li>\n</ul>\n"),
    ] {
        let document = parse("- a\n- b\n");
        edit(document, |mut document| {
            let list = document.children(document.root_id()).next().unwrap();
            let item = document.children(list).next().unwrap();
            let after = first.then(|| document.children(item).next().unwrap());
            let inserted = document
                .insert_from(
                    item,
                    after,
                    source.root().children(),
                    &InsertOptions::default(),
                )
                .unwrap();
            assert_eq!(html(&document.view()), expected);
            assert_eq!(inserted.nodes.len(), 2);
            check(&document.commit(), expected);
        });
    }
}

/// Replacing a section of an item writes what reads back as the same document, loose or tight.
/// The item keeps the spread it records, so a spread item is written with a blank line between
/// its blocks, and the writer shows a loose list loose by the blank line between its items.
#[test]
fn replacing_a_section_of_an_item_reads_back() {
    for (text, expected) in [
        ("- # A\n\n  old\n- x\n", "- # A\n\n  new\n\n- x\n"),
        ("- # A\n  old\n- x\n", "- # A\n  new\n- x\n"),
    ] {
        let document = parse(text);
        let (document, rendered) = edit(document, |mut document| {
            let list = document.children(document.root_id()).next().unwrap();
            let item = document.children(list).next().unwrap();
            assert!(document
                .replace_heading_section(item, 0, &parse("new"), false, true)
                .unwrap());
            let rendered = html(&document.view());
            (document.commit(), rendered)
        });
        let written = to_markdown(&document).unwrap();
        assert_eq!(written, expected);
        assert_eq!(rendered, html(&parse(&written)));
        check(&document, text);
    }
}

/// Many inserts into one item, each after the last, take time linear in the inserts, against the
/// same inserts into many items, though the footnote definitions each brings collect after them.
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn many_inserts_into_one_item_are_linear() {
    let other = parse("x [^n]\n\n[^n]: n\n");
    let time = |items: usize, inserts: usize| {
        let document = parse(&"- a\n\n".repeat(items));
        // The session opens outside the timed part, as the document is parsed there.
        edit(document, |mut document| {
            let list = document.children(document.root_id()).next().unwrap();
            let items: Vec<NodeId> = document.children(list).collect();
            timed(|| {
                for &item in &items {
                    let mut last = document
                        .view()
                        .node(item)
                        .unwrap()
                        .children()
                        .map(|node| node.id())
                        .last();
                    for _ in 0..inserts {
                        let inserted = document
                            .insert_from(
                                item,
                                last,
                                other.root().children(),
                                &InsertOptions::default(),
                            )
                            .unwrap();
                        last = inserted.nodes.last().copied();
                    }
                }
            })
        })
    };
    support::linear::assert_against_control(
        "many inserts into one item",
        1 << 10,
        |size| time(1, size),
        |size| time(size, 1),
    );
}

/// A copied item keeps the spread its kind records, and an item of a bullet list has no syntax.
#[test]
fn a_copied_item_keeps_its_spread() {
    let spreads = |document: View<'_>| -> Vec<bool> {
        document
            .root()
            .descendants()
            .map(|node| node.id())
            .filter_map(|id| match *document.node(id).unwrap().kind() {
                EventKind::Start(Tag::Item { spread, .. }) => Some(spread),
                _ => None,
            })
            .collect()
    };
    let other = parse("- a\n\n  b\n- c\n- d\n\n  e\n");
    let list = other.root().first_child().unwrap();
    let document = parse("x\n");
    edit(document, |mut document| {
        let root = document.root_id();
        let inserted = document
            .insert_from(root, None, [list], &InsertOptions::default())
            .unwrap();
        let view = document.view();
        assert_eq!(spreads(view), [true, false, true]);
        assert!(view
            .node(inserted.nodes[0])
            .unwrap()
            .descendants()
            .all(|node| node.syntax().is_none()));
    });
}
