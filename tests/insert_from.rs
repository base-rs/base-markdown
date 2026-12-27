// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

// `Editor::insert_from` copies content from another document into the one its session edits
// (#224).

mod support;

use support::unchanged_by_normalize;

use base_markdown::{
    stream::{Event, EventKind, StreamError, Tag, TagKind, Text},
    AstBuilder, CompileOptions, Document, Editor, HeadingOptions, InsertOptions, NodeId,
    ParseOptions, View,
};
use support::fixture::canonical;
use support::fixture::to_markdown;
use support::linear::timed;
use support::session::{as_built, commit_unchanged, edit, Read};

fn parse(source: &str) -> Document {
    Document::parse(source.to_owned(), &ParseOptions::gfm()).unwrap()
}

/// The HTML that `document`'s tree, or a session's, renders as under GFM's options.
fn html(document: &impl Read) -> String {
    document.html_with(&CompileOptions::gfm())
}

fn definition(kind: &EventKind<'_>) -> bool {
    matches!(
        kind,
        EventKind::Definition { .. } | EventKind::Start(Tag::FootnoteDefinition { .. })
    )
}

// `source` parsed, its definitions and footnote definitions, anywhere in its tree, detached in a
// session, and its tree then built as a document of its own (`as_built`), so that nothing binds
// the references and calls of them, which a commit, normalizing, would make text.
fn without_definitions(source: &str) -> Document<String> {
    detached_where(source, |_, _| true)
}

// `source` parsed, each node of its attached tree that is a definition or footnote definition
// and for which `accept` holds, given the session's view, detached in a session, and the tree then
// built as a document of its own (`as_built`).
fn detached_where(source: &str, accept: impl Fn(View<'_>, NodeId) -> bool) -> Document<String> {
    let mut editor = edit(parse(source));
    loop {
        let view = editor.view();
        let Some(id) = view
            .descendants(view.root())
            .find(|&id| definition(&view.node(id).unwrap().kind) && accept(view, id))
        else {
            break;
        };
        editor.detach(id).unwrap();
    }
    as_built(editor.view())
}

// A document of the events `kinds`, each with an empty span, built without normalizing them.
fn build(kinds: Vec<EventKind<'static>>) -> Document {
    let mut builder = AstBuilder::with_options(ParseOptions::gfm());
    builder
        .consume(
            &mut kinds.into_iter().map(|kind| Ok(Event { kind, span: 0..0 })),
            usize::MAX,
        )
        .unwrap();
    builder.finish(String::new()).unwrap()
}

fn document_start() -> EventKind<'static> {
    EventKind::Start(Tag::Document {
        line_ending: None,
        frontmatter: None,
    })
}

// The error `result` is, as written.
fn failed<T>(result: Result<T, StreamError>) -> String {
    match result {
        Ok(_) => String::from("Ok"),
        Err(error) => format!("{:?}", error),
    }
}

fn find(document: &Document, accept: impl Fn(&EventKind<'_>) -> bool) -> NodeId {
    document
        .descendants(document.root())
        .find(|&id| accept(&document.node(id).unwrap().kind))
        .unwrap()
}

fn heading(editor: &mut Editor, text: &str) -> NodeId {
    editor
        .resolution()
        .headings(&HeadingOptions::default())
        .into_iter()
        .find(|heading| heading.text == text)
        .unwrap()
        .node
}

// Insert all of `source`'s root children at the end of the section of the heading `text`.
fn insert_under(
    editor: &mut Editor,
    text: &str,
    source: &Document,
    options: &InsertOptions,
) -> Result<base_markdown::Inserted, StreamError> {
    let heading = heading(editor, text);
    let last = editor.view().heading_section_last(heading, true).unwrap();
    let root = editor.view().root();
    editor.insert_from(
        root,
        Some(last),
        source,
        source.children(source.root()),
        options,
    )
}

// Check the invariants an edit keeps: normalizing reads back as it is written and is
// idempotent. `document` is what the commit of a session whose edit succeeded gives back,
// normalized once, so normalizing it again changes nothing.
fn check(document: &Document, context: &str) {
    assert!(unchanged_by_normalize(document), "{}", context);
    let normalized = support::normalized(document.clone());
    assert!(unchanged_by_normalize(&normalized), "{}", context);
    // A shortcut or collapsed reference whose text an edit changed has no spelling that binds as
    // its label, and is refused (#211).
    let written = match to_markdown(&normalized) {
        Ok(written) => written,
        Err(error) => {
            assert!(
                support::round_trip::refuses_reference_text(&normalized, &error)
                    || support::round_trip::refuses_ancestor_rule(&normalized, &error),
                "{}: {}",
                context,
                error
            );
            return;
        }
    };
    let again = support::normalized(normalized.clone());
    assert_eq!(to_markdown(&again).unwrap(), written, "{}", context);
    let read = parse(&written);
    assert_eq!(
        canonical(&read),
        canonical(&normalized),
        "{}: {:?}",
        context,
        written
    );
    assert_eq!(
        words(&html(&read)),
        words(&html(&normalized)),
        "{}: {:?}",
        context,
        written
    );
}

// `html` with each run of whitespace one space, and none next to a tag. The renderer writes a
// separator at the root's edge as a line ending, which reads back as none, and the line endings
// around a tight item's blocks as they were met, which the text does not depend on, but two
// words apart stay apart.
fn words(html: &str) -> String {
    html.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace("> ", ">")
        .replace(" <", "<")
}

/// Inserting is pasting, for names: the copies keep the names and definitions written in them,
/// and each binds here as the first of its label in document order (contract 2.2, 6.3), so a
/// copied footnote definition of an identifier defined before it is a copy, which renders
/// nothing, and the calls copied with it call the one defined here.
#[test]
fn inserted_names_and_definitions_bind_as_pasted() {
    let mut document = edit(parse("# A\n\nText.[^n]\n\n# B\n\nMore.\n\n[^n]: Mine.\n"));
    let other = parse("New.[^n] [^m]\n\n[^n]: Theirs.\n\n[^m]: Also.\n");
    let inserted = insert_under(&mut document, "A", &other, &InsertOptions::default()).unwrap();
    // The paragraph, its separator and the two footnote definitions, which hold the blank line
    // after them, so no separator follows them.
    assert_eq!(inserted.nodes.len(), 4);
    // The copy of `n` comes first in document order, so it binds; `m` is new.
    let resolution = document.resolution();
    let theirs = inserted.nodes[2];
    assert_eq!(resolution.footnote_definition("N"), Some(theirs));
    assert_eq!(resolution.footnote_definition("M"), Some(inserted.nodes[3]));
    let document = document.commit();
    assert_eq!(
        to_markdown(&document).unwrap(),
        "# A\n\nText.[^n]\n\nNew.[^n] [^m]\n\n[^n]: Theirs.\n\n[^m]: Also.\n\n# B\n\nMore.\n\n\
         [^n]: Mine.\n"
    );
    check(&document, "pasted");
    // Inserted after the definition here, it is a copy, and `n` keeps calling `Mine.`.
    let document = parse("# A\n\nText.[^n]\n\n[^n]: Mine.\n\n# B\n");
    let mine = document.resolve().footnote_definition("N").unwrap();
    let mut document = edit(document);
    insert_under(&mut document, "B", &other, &InsertOptions::default()).unwrap();
    assert_eq!(document.resolution().footnote_definition("N"), Some(mine));
    check(&document.commit(), "a copy");
}

/// A reference is copied as a name, which binds here as this document's definitions bind its
/// label, whatever the definition it was bound to in the source: one already here, or none, when
/// it renders as its text, as an unbound reference does (2.5), and is written as it was.
#[test]
fn a_copied_reference_binds_as_this_document_binds_it() {
    let document = parse("# A\n\n[x]: /mine\n");
    let other = parse("[x] [y][] [z]\n\n[x]: /theirs \"t\"\n\n[y]: /y\n");
    let paragraph = other.children(other.root()).next().unwrap();
    let last = document.children(document.root()).last();
    let root = document.root();
    let mut document = edit(document);
    let inserted = document
        .insert_from(root, last, &other, [paragraph], &InsertOptions::default())
        .unwrap();
    assert_eq!(inserted.nodes.len(), 1);
    let copy = inserted.nodes[0];
    let view = document.view();
    let links: Vec<NodeId> = view
        .descendants(copy)
        .filter(|&id| matches!(view.node(id).unwrap().kind, EventKind::Start(Tag::Link(_))))
        .collect();
    let resolution = document.resolution();
    // `[z]`, which nothing binds in the source, is text there, and so here.
    assert_eq!(links.len(), 2);
    assert_eq!(resolution.destination(links[0]), Some(("/mine", None)));
    assert_eq!(resolution.destination(links[1]), None);
    // Written as the insert leaves it, before the commit makes text of `[y][]`.
    assert_eq!(
        to_markdown(&as_built(document.view())).unwrap(),
        "# A\n\n[x]: /mine\n\n[x] [y][] \\[z]\n"
    );
    check(&document.commit(), "names");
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
        let mut document = edit(document);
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
    }
}

#[test]
fn copies_follow_the_content_model() {
    let other = parse("# h\n\nSome *text*[^n].\n\n[^n]: Note.\n");
    let paragraph = find(&other, |kind| {
        matches!(kind, EventKind::Start(Tag::Paragraph { .. }))
    });
    let original = parse("Before [link](/u) after.\n\n- item\n");
    let target = find(&original, |kind| {
        matches!(kind, EventKind::Start(Tag::Paragraph { .. }))
    });
    let link = find(&original, |kind| {
        matches!(kind, EventKind::Start(Tag::Link(_)))
    });
    let list = find(&original, |kind| {
        matches!(kind, EventKind::Start(Tag::List { .. }))
    });
    let text = original.children(target).next().unwrap();
    let root = original.root();
    let options = InsertOptions::default();
    let mut document = edit(original.clone());
    // The session as it is, which a refused insert leaves as it was.
    let before = format!("{:?}", document);
    for (parent, nodes, error) in [
        // A block in a paragraph.
        (target, vec![paragraph], StreamError::InvalidNesting),
        // A paragraph in a list.
        (list, vec![paragraph], StreamError::InvalidNesting),
        // The root.
        (root, vec![other.root()], StreamError::InvalidNesting),
        // Phrasing in the root.
        (
            root,
            other.children(paragraph).collect(),
            StreamError::InvalidNesting,
        ),
        // A leaf parent.
        (text, vec![paragraph], StreamError::Unbalanced),
    ] {
        assert_eq!(
            failed(document.insert_from(parent, None, &other, nodes, &options)),
            format!("{:?}", error)
        );
        assert_eq!(format!("{:?}", document), before);
    }
    // A footnote call in a link breaks a rule that looks at ancestors, which is spellability: the
    // copy is made, and the writer refuses it (contract 1.2).
    let mut edited = edit(original.clone());
    edited
        .insert_from(
            link,
            None,
            &other,
            other.children(paragraph).collect::<Vec<_>>(),
            &options,
        )
        .unwrap();
    support::round_trip::assert_refused_and_rendered(&as_built(edited.view()));
    // `after` must be a child of the parent.
    assert_eq!(
        failed(document.insert_from(target, Some(list), &other, vec![], &options)),
        "InvalidRange"
    );
    assert_eq!(format!("{:?}", document), before);
    // A node of a detached tree of the source is copied as one of its attached document is. Only
    // a loaded document holds a detached tree outside a session, whose commit frees it.
    #[cfg(feature = "serde")]
    {
        let detached = detached(&other, paragraph);
        assert_eq!(detached.node(paragraph).unwrap().parent(), None);
        let mut from_detached = edit(original.clone());
        from_detached
            .insert_from(root, None, &detached, vec![paragraph], &options)
            .unwrap();
        check(&from_detached.commit(), "detached source");
    }
    // Phrasing goes into a paragraph; its call is copied as a name, which nothing defines here.
    document
        .insert_from(
            target,
            Some(text),
            &other,
            other.children(paragraph),
            &options,
        )
        .unwrap();
    // Written as the insert leaves it, before the commit makes text of the call.
    assert_eq!(
        to_markdown(&as_built(document.view())).unwrap(),
        "Before Some *text*[^n].[link](/u) after.\n\n- item\n"
    );
    check(&document.commit(), "phrasing");
}

// `document` with `id`, a child of its root, detached, as its JSON gives it: a loaded document
// can hold a detached tree, which no session leaves.
#[cfg(feature = "serde")]
fn detached(document: &Document, id: NodeId) -> Document {
    let mut wire = serde_json::to_value(document).unwrap();
    let index = serde_json::to_value(id).unwrap();
    let nodes = wire["nodes"].as_array_mut().unwrap();
    let at = index.as_u64().unwrap() as usize - 1;
    let next = nodes[at]["next_sibling"].clone();
    for node in nodes.iter_mut() {
        if node["first_child"] == index {
            node["first_child"] = next.clone();
        }
        if node["next_sibling"] == index {
            node["next_sibling"] = next.clone();
        }
    }
    nodes[at]["parent"] = serde_json::Value::Null;
    nodes[at]["next_sibling"] = serde_json::Value::Null;
    serde_json::from_value(wire).unwrap()
}

#[test]
fn copies_into_containers_keep_separators_and_spread() {
    let other = parse("One.\n\n[x]: /x\n\nTwo.\n\n[^n]: n\n");
    // Into an item of a loose list that records no spread: only the blocks that need a blank line
    // between them get one until normalizing records that it reads back spread.
    let document = parse("- a\n\n- b\n");
    let item = find(&document, |kind| {
        matches!(kind, EventKind::Start(Tag::Item { .. }))
    });
    let first = document.children(item).next();
    let mut document = edit(document);
    document
        .insert_from(
            item,
            first,
            &other,
            other.children(other.root()),
            &InsertOptions::default(),
        )
        .unwrap();
    // The definitions are copied, holding the blank line after them, so no separator follows
    // them; those after the last block are dropped, as the parser writes none at the end of an
    // item, and one goes between the item's paragraph and the first copy, as the parser writes
    // one there.
    let view = document.view();
    let kinds: Vec<bool> = view
        .children(item)
        .map(|id| matches!(view.node(id).unwrap().kind, EventKind::Separator { .. }))
        .collect();
    assert_eq!(kinds, [false, true, false, true, false, false, true, false]);
    // Written as the insert leaves it, before normalizing.
    assert_eq!(
        to_markdown(&as_built(document.view())).unwrap(),
        "- a\n\n  One.\n\n  [x]: /x\n  Two.\n  [^n]: n\n\n- b\n"
    );
    let document = document.commit();
    check(&document, "loose item");
    assert_eq!(
        to_markdown(&document).unwrap(),
        "- a\n\n  One.\n\n  [x]: /x\n\n  Two.\n\n  [^n]: n\n\n- b\n"
    );
    // Into an item of a tight list, a paragraph takes a separator only before another.
    let document = parse("- a\n- b\n");
    let item = find(&document, |kind| {
        matches!(kind, EventKind::Start(Tag::Item { .. }))
    });
    let first = document.children(item).next();
    let other = parse("> q\n\n> r\n");
    let mut document = edit(document);
    document
        .insert_from(
            item,
            first,
            &other,
            other.children(other.root()),
            &InsertOptions::default(),
        )
        .unwrap();
    check(&document.commit(), "tight item");
    // Into a block quote, at its start.
    let document = parse("> a\n");
    let quote = find(&document, |kind| {
        matches!(kind, EventKind::Start(Tag::BlockQuote))
    });
    let other = parse("# h\n\nb[^n]\n\n[^n]: c\n");
    let mut document = edit(document);
    document
        .insert_from(
            quote,
            None,
            &other,
            other.children(other.root()),
            &InsertOptions::default(),
        )
        .unwrap();
    let document = document.commit();
    assert_eq!(
        to_markdown(&document).unwrap(),
        "> # h\n>\n> b[^n]\n>\n> [^n]: c\n>\n> a\n"
    );
    check(&document, "quote");
}

/// Copies into a detached tree bind there, by document order, as in any tree, and the tree can
/// then be attached where its labels are defined too: its definitions bind as the first of
/// their labels in the document they join.
#[test]
fn inserting_into_a_detached_tree_binds_in_it() {
    let document = parse("> [^n]\n>\n> [^n]: Mine.\n\n[^m]\n\n[^m]: Other.\n");
    let quote = document.children(document.root()).next().unwrap();
    let mut document = edit(document);
    document.detach(quote).unwrap();
    let other = parse("[^n] [^m]\n\n[^n]: Theirs.\n\n[^m]: Theirs too.\n");
    let last = document.view().children(quote).last();
    let inserted = document
        .insert_from(
            quote,
            last,
            &other,
            other.children(other.root()),
            &InsertOptions::default(),
        )
        .unwrap();
    let view = document.view();
    let calls: Vec<NodeId> = view
        .descendants(quote)
        .filter(|&id| {
            matches!(
                view.node(id).unwrap().kind,
                EventKind::FootnoteReference { .. }
            )
        })
        .collect();
    // In the detached tree, `n` is bound by `Mine.`, which comes first, and `m` by the copy.
    let resolution = document.resolution();
    let view = resolution.view();
    let mine = view
        .descendants(quote)
        .find(|&id| resolution.text_content(id) == "Mine.")
        .unwrap();
    let html = |id: NodeId| {
        let mut output = String::new();
        resolution
            .render_node(id, &CompileOptions::default(), &mut output)
            .unwrap();
        output
    };
    assert!(html(quote).contains("Mine."));
    assert!(!html(quote).contains("Theirs.<"));
    assert_eq!(calls.len(), 3);
    assert!(view
        .descendants(inserted.nodes[inserted.nodes.len() - 1])
        .any(|id| resolution.text_content(id) == "Theirs too."));
    let _ = mine;
    // Attached before the document's `m`, its copy of `m` binds it there.
    let root = view.root();
    let first = view.children(root).next();
    document.attach(root, quote, first).unwrap();
    let resolution = document.resolution();
    let bound = resolution.footnote_definition("M").unwrap();
    assert!(resolution.view().descendants(quote).any(|id| id == bound));
    check(&document.commit(), "detached");
}

/// Replacing a section copies the replacement's root children as they are, its definitions
/// too, which bind as the first of their labels in document order, so here `m` is bound by the
/// copy, which comes first.
#[test]
fn replacing_a_section_copies_its_definitions() {
    let document = parse("# A\n\nOld.[^n]\n\n[^n]: Old.\n\n# B\n\n[^m]\n\n[^m]: Keep.\n");
    let replacement = parse("# A\n\nNew.[^n] [^m]\n\n[^n]: New.\n\n[^m]: Clash.\n\n[r]: /r\n");
    let root = document.root();
    let mut document = edit(document);
    assert!(document
        .replace_heading_section(root, 0, &replacement, true, false)
        .unwrap());
    let resolution = document.resolution();
    let clash = resolution.footnote_definition("M").unwrap();
    assert_eq!(resolution.text_content(clash), "Clash.");
    assert!(resolution.definition("r").is_some());
    let document = document.commit();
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
        let root = document.root();
        let heading = document
            .children(root)
            .position(|id| {
                matches!(
                    document.node(id).unwrap().kind,
                    EventKind::Start(Tag::Heading(1))
                )
            })
            .unwrap();
        let old = document.children(root).nth(heading + 2).unwrap();
        let mut document = edit(document);
        assert!(document
            .replace_heading_section(root, heading, &parse(replacement), true, false)
            .unwrap());
        let text = document.resolution().text_content(root);
        document.normalize();
        // The section's call is in a detached tree of its own, without its definition, until the
        // commit frees it.
        let view = document.view();
        assert!(view.descendants(old).any(|id| matches!(
            view.node(id).unwrap().kind,
            EventKind::FootnoteReference { .. }
        )));
        // The commit frees it, and its own normalize changes nothing.
        let document = commit_unchanged(document);
        assert!(document.node(old).is_none());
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
        // The sessions open outside the timed part, as the documents are parsed there.
        let mut documents: Vec<Editor> = (0..documents).map(|_| edit(parse("# A\n"))).collect();
        timed(|| {
            for document in &mut documents {
                let root = document.view().root();
                let mut last = document.view().children(root).last();
                for _ in 0..inserts {
                    let inserted = document
                        .insert_from(
                            root,
                            last,
                            &other,
                            other.children(other.root()),
                            &InsertOptions::default(),
                        )
                        .unwrap();
                    last = inserted.nodes.last().copied();
                }
            }
        })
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
    let texts = |source: &Document| -> Vec<NodeId> {
        source
            .descendants(source.root())
            .filter(|&id| matches!(source.node(id).unwrap().kind, EventKind::Text(_)))
            .collect()
    };
    let insert = |source: &Document, nodes: Vec<NodeId>| {
        let document = parse("x\n");
        let paragraph = document.children(document.root()).next().unwrap();
        // The session opens outside the timed part, as the document is parsed there.
        let mut document = edit(document);
        timed(|| {
            document
                .insert_from(paragraph, None, source, nodes, &InsertOptions::default())
                .unwrap();
        })
    };
    support::linear::assert_linear("insert_from of every text of a nest", 1 << 11, |depth| {
        let source = nest(depth);
        let nodes = texts(&source);
        insert(&source, nodes)
    });
    // The innermost text and the outermost, in turn, as many times as the nest is deep.
    support::linear::assert_linear("insert_from of deep and shallow texts", 1 << 11, |depth| {
        let source = nest(depth);
        let nodes = texts(&source);
        let (shallow, deep) = (nodes[0], nodes[nodes.len() / 2]);
        insert(&source, (0..depth).flat_map(|_| [deep, shallow]).collect())
    });
}

// The containers of `document`'s attached tree.
fn containers(document: &Document) -> Vec<NodeId> {
    document
        .descendants(document.root())
        .filter(|&id| matches!(document.node(id).unwrap().kind, EventKind::Start(_)))
        .collect()
}

// `id` rendered alone, with each footnote call, whose number and anchor are the document's, as
// the text `<call>`, without the definitions and footnote definitions it holds, which render
// nothing where they are, and the footnote definition it is, if it is one, and without the
// paragraphs that a tight list leaves out, with whitespace collapsed.
fn rendered_alone(document: View<'_>, id: NodeId) -> String {
    let document_tag = |start: bool| Event {
        kind: if start {
            document_start()
        } else {
            EventKind::End(TagKind::Document)
        },
        span: 0..0,
    };
    // The root's events are a document's already.
    let root = id == document.root();
    let mut events = if root {
        vec![]
    } else {
        vec![document_tag(true)]
    };
    let mut skipped = 0;
    let resolution = document.resolve();
    for (index, event) in resolution.subtree_events(id).enumerate() {
        let event = event.unwrap();
        match &event.kind {
            EventKind::Start(Tag::FootnoteDefinition { .. }) => {
                if index != 0 {
                    skipped += 1;
                }
            }
            EventKind::End(TagKind::FootnoteDefinition) => {
                skipped = usize::saturating_sub(skipped, 1);
            }
            _ if skipped > 0 => {}
            EventKind::Definition { .. } => {}
            EventKind::FootnoteReference { .. } => events.push(Event {
                kind: EventKind::Text(Text::Literal("<call>")),
                span: 0..0,
            }),
            _ => events.push(event),
        }
    }
    if !root {
        events.push(document_tag(false));
    }
    let mut output = String::new();
    if let Err(error) = base_markdown::render_events(
        document.source(),
        events.into_iter().map(Ok),
        &CompileOptions::gfm(),
        &mut output,
    ) {
        return format!("{:?}", error);
    }
    output
        .replace("<p>", " ")
        .replace("</p>", " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

// The shape of the subtree under `id`: each node's kind in preorder, with each value as the text
// it holds, wherever it is stored, so that a copy, whose values are its own, has its original's.
fn shape(document: &impl Read, id: NodeId) -> Vec<String> {
    let source = document.source();
    let ranges = regex::Regex::new(r"Source\((\d+)\.\.(\d+)\)").unwrap();
    let values = regex::Regex::new(r#"(?:Value|Literal)\(("(?:[^"\\]|\\.)*")\)"#).unwrap();
    document
        .descendants(id)
        .map(|id| {
            let kind = format!("{:?}", document.node(id).unwrap().kind);
            let kind = ranges.replace_all(&kind, |found: &regex::Captures<'_>| {
                let (start, end): (usize, usize) =
                    (found[1].parse().unwrap(), found[2].parse().unwrap());
                format!("{:?}", &source[start..end])
            });
            values.replace_all(&kind, "$1").into_owned()
        })
        .collect()
}

/// Random inserts of random runs of nodes from documents of footnotes, references, lists, quotes
/// and tables into random places of others: after each, normalizing reads back and is
/// idempotent, each copy has its original's shape, as pasting gives it, the parent renders as
/// its children do apart, and a rejected insert changes nothing.
#[test]
fn random_inserts_copy_their_sources() {
    let sources = [
        "# H\n\nPara [^a] and [r] and *em [^b]*.\n\n[^a]: A [^b].\n\n[^b]: B.\n\n[r]: /r\n",
        "> # Q\n>\n> q [^a] [x][]\n>\n> [^a]: qa\n\n[x]: /x \"t\"\n\n- l1 [^c]\n- l2\n\n[^c]: c\n",
        "1. one\n\n   two [^a]\n\n2. three\n\n[^a]: loose\n",
        "| a | b |\n|---|---|\n| [^t] | [r] |\n\n[^t]: in table\n\n[r]: /t\n\n## Two\n\ntext\n",
        "Line [^self]\n\n[^self]: Self [^self] and [^other]\n\n[^other]: O\n\n### Deep\n",
        "plain [^a-2] [^A]\n\n[^a-2]: dash\n\n[^a]: base\n",
        "- a\n- b [^z]\n  > quote\n\n[^z]: z\n",
        "Text with [link](/u) and ![img][r] [^nope] [nope]\n\n[r]: /i\n",
        "# A\n\nSome [^a].\n\n[^a]: mine\n\n## B\n\n> [^b]: nested\n>\n> b [^b]\n",
        "A [x][a] B ![alt *em*][a] [c] [^u]\n\n- [x][a]\n\n[a]: /u\n\n[c]: /c\n\n[^u]: U\n",
    ];
    let seeds: u64 = std::env::var("INSERT_SEEDS")
        .ok()
        .and_then(|seeds| seeds.parse().ok())
        .unwrap_or(48);
    let mut documents: Vec<Document> = sources.iter().map(|source| parse(source)).collect();
    // The same documents without their definitions, whose references and calls nothing binds.
    for source in sources {
        documents.push(without_definitions(source));
    }
    for seed in 0..seeds {
        let mut state = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
        let mut next = |bound: usize| -> usize {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            std::convert::TryFrom::try_from(state % bound as u64).unwrap()
        };
        let mut document = documents[next(documents.len())].clone();
        for step in 0..24 {
            let context = format!("seed {} step {}", seed, step);
            let source = &documents[next(documents.len())];
            let source_parents = containers(source);
            // The root most often, as copying a document's content is the common case.
            let from = if next(2) == 0 {
                source.root()
            } else {
                source_parents[next(source_parents.len())]
            };
            let children: Vec<NodeId> = source.children(from).collect();
            if children.is_empty() {
                continue;
            }
            let start = next(children.len());
            let end = start + 1 + next(children.len() - start);
            let selected = &children[start..end];
            let parents = containers(&document);
            let parent = if next(2) == 0 {
                document.root()
            } else {
                parents[next(parents.len())]
            };
            let siblings: Vec<NodeId> = document.children(parent).collect();
            let after = match next(siblings.len() + 1) {
                0 => None,
                index => Some(siblings[index - 1]),
            };
            let options = InsertOptions {
                heading_shift: [0, 0, 0, 1, -1][next(5)],
            };
            let before = format!("{:?}", document);
            // Each insert is a session of its own, whose commit is checked: the next insert
            // edits the document that it gives back, normalized.
            let mut editor = edit(document);
            let result =
                editor.insert_from(parent, after, source, selected.iter().copied(), &options);
            match result {
                Err(_) => {
                    document = editor.commit();
                    assert_eq!(format!("{:?}", document), before, "{}", context);
                }
                Ok(inserted) => {
                    // The shapes and renders of the insert, before the commit normalizes it.
                    let unsettled = format!("{}: from {:?}", context, to_markdown(source));
                    if options.heading_shift == 0 {
                        copies_and_parent(editor.view(), source, selected, &inserted, parent)
                            .unwrap_or_else(|error| panic!("{}: {}", unsettled, error));
                    }
                    document = editor.commit();
                    let context = format!(
                        "{}: {:?} from {:?}",
                        context,
                        to_markdown(&document),
                        to_markdown(source)
                    );
                    check(&document, &context);
                }
            }
        }
    }
}

// Whether each copy of `inserted` has its original's shape, and the parent renders as its
// children do apart: no copy runs into a child beside it.
fn copies_and_parent(
    document: View<'_>,
    source: &Document,
    selected: &[NodeId],
    inserted: &base_markdown::Inserted,
    parent: NodeId,
) -> Result<(), String> {
    let originals = selected
        .iter()
        .copied()
        .filter(|&id| !matches!(source.node(id).unwrap().kind, EventKind::Separator { .. }));
    let copies = inserted
        .nodes
        .iter()
        .copied()
        .filter(|&id| !matches!(document.node(id).unwrap().kind, EventKind::Separator { .. }));
    for (copy, original) in copies.zip(originals) {
        let (copy, original) = (shape(&document, copy), shape(source, original));
        if copy != original {
            return Err(format!("{:?} != {:?}", copy, original));
        }
    }
    if !matches!(
        document.node(parent).unwrap().kind,
        EventKind::Start(Tag::Document { .. } | Tag::BlockQuote | Tag::Item { .. })
    ) {
        return Ok(());
    }
    let text = |html: String| -> Vec<String> {
        let mut text = String::new();
        let mut tag = false;
        for character in html.chars() {
            match character {
                '<' => tag = true,
                '>' => {
                    tag = false;
                    text.push(' ');
                }
                _ if tag => {}
                _ => text.push(character),
            }
        }
        text.split_whitespace().map(String::from).collect()
    };
    // An item renders in its list, and its siblings with it.
    let item = document.node(parent).unwrap().parent().filter(|_| {
        matches!(
            document.node(parent).unwrap().kind,
            EventKind::Start(Tag::Item { .. })
        )
    });
    let container = item.unwrap_or(parent);
    let parents: Vec<NodeId> = match item {
        Some(list) => document.children(list).collect(),
        None => vec![parent],
    };
    let apart: Vec<String> = parents
        .iter()
        .flat_map(|&parent| document.children(parent))
        .filter(|&id| !definition(&document.node(id).unwrap().kind))
        .flat_map(|id| text(rendered_alone(document, id)))
        .collect();
    // A definition, which renders nothing where it is, can stand between two paragraphs of a
    // tight item, which render with nothing between them, as cmark renders them, so the words
    // are compared joined.
    let whole = text(rendered_alone(document, container)).concat();
    if whole != apart.concat() {
        return Err(format!("{:?} != {:?}", whole, apart.concat()));
    }
    Ok(())
}

#[test]
fn invalid_targets_and_sources_are_rejected() {
    let large = parse("# a\n\nb\n\nc\n\nd\n");
    let far = large.descendants(large.root()).last().unwrap();
    let document = parse("x\n");
    let source = parse("y\n");
    let before = to_markdown(&document).unwrap();
    let mut document = edit(document);
    assert_eq!(
        failed(document.insert_from(
            far,
            None,
            &source,
            source.children(source.root()),
            &InsertOptions::default(),
        )),
        "InvalidRange"
    );
    let document = document.commit();
    assert_eq!(to_markdown(&document).unwrap(), before);
    // Only a heading has a section.
    assert_eq!(document.heading_section_last(far, true), None);
    let paragraph = document.children(document.root()).next().unwrap();
    assert_eq!(document.heading_section_last(paragraph, true), None);
}

#[test]
fn inserting_into_an_empty_document() {
    let document = parse("");
    let source = parse("# a\n\nb[^1]\n\n[^1]: c\n");
    let root = document.root();
    let mut document = edit(document);
    document
        .insert_from(
            root,
            None,
            &source,
            source.children(source.root()),
            &InsertOptions::default(),
        )
        .unwrap();
    let document = document.commit();
    assert_eq!(to_markdown(&document).unwrap(), "# a\n\nb[^1]\n\n[^1]: c\n");
    check(&document, "empty");
}

#[test]
fn an_unbound_call_is_copied_as_written() {
    // A call that binds nothing in its own document renders as its text there, and so here. The
    // source is built from events, as a commit would normalize the call into text.
    let source = build(vec![
        document_start(),
        EventKind::Start(Tag::Paragraph),
        EventKind::Text(Text::Literal("a")),
        EventKind::FootnoteReference {
            identifier: Text::Literal("NONE"),
            label: None,
        },
        EventKind::End(TagKind::Paragraph),
        EventKind::End(TagKind::Document),
    ]);
    let paragraph = source.children(source.root()).next().unwrap();
    assert!(matches!(
        source
            .node(source.children(paragraph).last().unwrap())
            .unwrap()
            .kind,
        EventKind::FootnoteReference { .. }
    ));
    let document = parse("b\n");
    let root = document.root();
    let mut document = edit(document);
    document
        .insert_from(
            root,
            None,
            &source,
            source.children(source.root()),
            &InsertOptions::default(),
        )
        .unwrap();
    assert_eq!(html(&document.view()), "<p>a[^NONE]</p>\n<p>b</p>\n");
}

#[test]
fn a_separator_before_a_block_stays_apart_in_a_tight_item() {
    let document = parse("- # h\n  # i\n- b\n");
    let list = document.children(document.root()).next().unwrap();
    let item = document.children(list).next().unwrap();
    let heading = document.children(item).next().unwrap();
    let source = parse("x\n\ny\n");
    let selected: Vec<NodeId> = source.children(source.root()).take(2).collect();
    let mut document = edit(document);
    document
        .insert_from(
            item,
            Some(heading),
            &source,
            selected,
            &InsertOptions::default(),
        )
        .unwrap();
    let document = document.commit();
    check(&document, "tight");
    assert_eq!(to_markdown(&document).unwrap(), "- # h\n  x\n  # i\n- b\n");
}

#[test]
fn adjacent_blocks_keep_an_item_tight_in_a_loose_list() {
    let document = parse("- a\n\n- b\n");
    let list = document.children(document.root()).next().unwrap();
    let item = document.children(list).next().unwrap();
    let paragraph = document.children(item).next().unwrap();
    let source = parse("# h\ntext\n");
    let mut document = edit(document);
    document
        .insert_from(
            item,
            Some(paragraph),
            &source,
            source.children(source.root()),
            &InsertOptions::default(),
        )
        .unwrap();
    check(&document.commit(), "loose");
}

// `source` parsed, its definitions and footnote definitions at the root detached in a session,
// and its tree then built as a document of its own (`as_built`), so that nothing binds the
// references and calls of them, which a commit, normalizing, would make text.
fn unbound(source: &str) -> Document<String> {
    detached_where(source, |view, id| {
        view.node(id).unwrap().parent() == Some(view.root())
    })
}

/// A selected reference that nothing binds is copied as it is, a name, which nothing binds here
/// either, so it renders as its text around its children, and is listed.
#[test]
fn an_unbound_reference_is_copied_whole() {
    for (text, twice, expected) in [
        ("A [x][a] B\n\n[a]: /u\n", false, "<p>TA [x][a] B</p>\n"),
        (
            "![alt *em*][a]\n\n[a]: /u\n",
            true,
            "<p>T![alt <em>em</em>][a]![alt <em>em</em>][a]</p>\n",
        ),
    ] {
        let source = unbound(text);
        let paragraph = source.children(source.root()).next().unwrap();
        let mut selected: Vec<NodeId> = source.children(paragraph).collect();
        if twice {
            selected.extend(selected.clone());
        }
        let document = parse("T\n");
        let target = document.children(document.root()).next().unwrap();
        let last = document.children(target).last();
        let mut document = edit(document);
        let inserted = document
            .insert_from(target, last, &source, selected, &InsertOptions::default())
            .unwrap();
        assert_eq!(html(&document.view()), expected);
        // The listed nodes are the paragraph's children after the one that was there.
        let children: Vec<NodeId> = document.view().children(target).skip(1).collect();
        assert_eq!(inserted.nodes, children);
        check(&document.commit(), text);
    }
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
        let list = document.children(document.root()).next().unwrap();
        let item = document.children(list).next().unwrap();
        let after = first.then(|| document.children(item).next().unwrap());
        let mut document = edit(document);
        let inserted = document
            .insert_from(
                item,
                after,
                &source,
                source.children(source.root()),
                &InsertOptions::default(),
            )
            .unwrap();
        assert_eq!(html(&document.view()), expected);
        assert_eq!(inserted.nodes.len(), 2);
        check(&document.commit(), expected);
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
        let list = document.children(document.root()).next().unwrap();
        let item = document.children(list).next().unwrap();
        let mut document = edit(document);
        assert!(document
            .replace_heading_section(item, 0, &parse("new"), false, true)
            .unwrap());
        let rendered = html(&document.view());
        let document = document.commit();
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
        let list = document.children(document.root()).next().unwrap();
        let items: Vec<NodeId> = document.children(list).collect();
        // The session opens outside the timed part, as the document is parsed there.
        let mut document = edit(document);
        timed(|| {
            for &item in &items {
                let mut last = document.view().children(item).last();
                for _ in 0..inserts {
                    let inserted = document
                        .insert_from(
                            item,
                            last,
                            &other,
                            other.children(other.root()),
                            &InsertOptions::default(),
                        )
                        .unwrap();
                    last = inserted.nodes.last().copied();
                }
            }
        })
    };
    support::linear::assert_against_control(
        "many inserts into one item",
        1 << 10,
        |size| time(1, size),
        |size| time(size, 1),
    );
}

// Whether `document`, whose HTML is `expected`, is rebuilt by its own events, and, with serde,
// read back from its JSON, rendering the same.
fn rebuilds(document: &Document, events: Vec<Event<'_>>, expected: &str) {
    let mut builder = AstBuilder::new();
    builder
        .consume(&mut events.into_iter().map(Ok), usize::MAX)
        .unwrap();
    let rebuilt = builder.finish(document.source()).unwrap();
    assert_eq!(html(&rebuilt), expected);
    #[cfg(feature = "serde")]
    {
        let json = serde_json::to_string(document).unwrap();
        let read: Document = serde_json::from_str(&json).unwrap();
        assert_eq!(html(&read), expected);
    }
}

/// Phrasing copied into an inline document, whose root holds phrasing, gets no separator, which
/// only goes between blocks, so the document stays one that its own events and its JSON rebuild,
/// before and after normalizing (#336).
#[test]
fn phrasing_copied_into_an_inline_document_gets_no_separator() {
    let source = parse("b *c*\n");
    let paragraph = source.children(source.root()).next().unwrap();
    for after in [false, true] {
        let document = parse("");
        let root = document.root();
        let mut document = edit(document);
        let a = document
            .append_child(root, EventKind::Text(Text::Literal("a")))
            .unwrap();
        document
            .insert_from(
                root,
                after.then_some(a),
                &source,
                source.children(paragraph),
                &InsertOptions::default(),
            )
            .unwrap();
        let view = document.view();
        let names: Vec<bool> = view
            .children(root)
            .map(|id| matches!(view.node(id).unwrap().kind, EventKind::Separator { .. }))
            .collect();
        assert_eq!(names, [false, false, false], "{after}");
        let expected = if after {
            "ab <em>c</em>"
        } else {
            "b <em>c</em>a"
        };
        assert_eq!(html(&view), expected);
        // Before normalizing: the session's events, and the JSON of its tree as it is.
        let events: Vec<Event<'_>> = view.events().map(Result::unwrap).collect();
        rebuilds(&as_built(view), events, expected);
        // After.
        let document = document.commit();
        assert!(unchanged_by_normalize(&document));
        assert_eq!(html(&document), expected);
        let events: Vec<Event<'_>> = document.events().map(Result::unwrap).collect();
        rebuilds(&document, events, expected);
    }
    // A separator copied there is rejected, as the root holds phrasing, wherever it would go.
    let document = parse("");
    let root = document.root();
    let mut document = edit(document);
    let x = document
        .append_child(root, EventKind::Text(Text::Literal("x")))
        .unwrap();
    let blocks = parse("a\n\n[^n]: b\n\nc\n");
    let separators: Vec<NodeId> = blocks
        .children(blocks.root())
        .filter(|&id| matches!(blocks.node(id).unwrap().kind, EventKind::Separator { .. }))
        .collect();
    for after in [None, Some(x)] {
        assert_eq!(
            failed(document.insert_from(
                root,
                after,
                &blocks,
                separators.iter().copied(),
                &InsertOptions::default()
            )),
            "InvalidNesting"
        );
    }
    assert_eq!(html(&document.view()), "x");
    // A clone's strong after the strong of an inline document: no separator between them, so
    // detaching the first leaves a root that holds phrasing alone, which takes no block (#231).
    // The inline document is built from events, as an edit's session would normalize it.
    let document = build(vec![
        document_start(),
        EventKind::Start(Tag::Strong),
        EventKind::Text(Text::Literal("a")),
        EventKind::End(TagKind::Strong),
        EventKind::End(TagKind::Document),
    ]);
    let root = document.root();
    let strong = document.children(root).next().unwrap();
    let clone = document.clone();
    let mut document = edit(document);
    document
        .insert_from(
            root,
            Some(strong),
            &clone,
            [strong],
            &InsertOptions::default(),
        )
        .unwrap();
    assert_eq!(document.view().children(root).count(), 2);
    document.detach(strong).unwrap();
    assert_eq!(
        failed(document.append_child(root, EventKind::Rule)),
        "InvalidNesting"
    );
    // Into an empty inline document too, where the first copy decides that the root holds
    // phrasing.
    let document = parse("");
    let root = document.root();
    let source = parse("b *c*\n");
    let paragraph = source.children(source.root()).next().unwrap();
    let mut document = edit(document);
    document
        .insert_from(
            root,
            None,
            &source,
            source.children(paragraph),
            &InsertOptions::default(),
        )
        .unwrap();
    assert_eq!(html(&document.view()), "b <em>c</em>");
}

/// A copied item keeps the spread its kind records, and an item of a bullet list has no syntax.
#[test]
fn a_copied_item_keeps_its_spread() {
    let spreads = |document: View<'_>| -> Vec<bool> {
        document
            .descendants(document.root())
            .filter_map(|id| match document.node(id).unwrap().kind {
                EventKind::Start(Tag::Item { spread, .. }) => Some(spread),
                _ => None,
            })
            .collect()
    };
    let other = parse("- a\n\n  b\n- c\n- d\n\n  e\n");
    let list = other.children(other.root()).next().unwrap();
    let document = parse("x\n");
    let root = document.root();
    let mut document = edit(document);
    let inserted = document
        .insert_from(root, None, &other, [list], &InsertOptions::default())
        .unwrap();
    let view = document.view();
    assert_eq!(spreads(view), [true, false, true]);
    assert!(view
        .descendants(inserted.nodes[0])
        .all(|id| view.syntax(id).is_none()));
}
