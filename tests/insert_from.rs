// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

// `Document::insert_from` copies content from another document into this one (#224).

mod support;

use support::unchanged_by_normalize;

use base_markdown::{
    stream::{Event, EventKind, StreamError, Tag, TagKind, Text},
    CompileOptions, Document, HeadingOptions, InsertOptions, NodeId, ParseOptions,
};
use support::fixture::canonical;
use support::fixture::to_markdown;
use support::linear::timed;

fn parse(source: &str) -> Document {
    Document::parse(source.to_owned(), &ParseOptions::gfm()).unwrap()
}

fn html<S: AsRef<str>>(document: &Document<S>) -> String {
    let mut output = String::new();
    document
        .render_html(&CompileOptions::gfm(), &mut output)
        .unwrap();
    output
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

fn heading(document: &Document, text: &str) -> NodeId {
    document
        .resolve()
        .headings(&HeadingOptions::default())
        .into_iter()
        .find(|heading| heading.text == text)
        .unwrap()
        .node
}

// Insert all of `source`'s root children at the end of the section of the heading `text`.
fn insert_under(
    document: &mut Document,
    text: &str,
    source: &Document,
    options: &InsertOptions,
) -> Result<base_markdown::Inserted, StreamError> {
    let last = document
        .heading_section_last(heading(document, text), true)
        .unwrap();
    let root = document.root();
    document.insert_from(
        root,
        Some(last),
        source,
        source.children(source.root()),
        options,
    )
}

// Check the invariants an edit keeps: normalizing reads back as it is written and is
// idempotent.
fn check(document: &Document, context: &str) {
    let mut normalized = document.clone();
    normalized.normalize();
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
    let mut again = normalized.clone();
    again.normalize();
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
    let mut document = parse("# A\n\nText.[^n]\n\n# B\n\nMore.\n\n[^n]: Mine.\n");
    let other = parse("New.[^n] [^m]\n\n[^n]: Theirs.\n\n[^m]: Also.\n");
    let inserted = insert_under(&mut document, "A", &other, &InsertOptions::default()).unwrap();
    // The paragraph, its separator and the two footnote definitions, which hold the blank line
    // after them, so no separator follows them.
    assert_eq!(inserted.nodes.len(), 4);
    assert_eq!(
        to_markdown(&document).unwrap(),
        "# A\n\nText.[^n]\n\nNew.[^n] [^m]\n\n[^n]: Theirs.\n\n[^m]: Also.\n\n# B\n\nMore.\n\n\
         [^n]: Mine.\n"
    );
    // The copy of `n` comes first in document order, so it binds; `m` is new.
    let resolution = document.resolve();
    let theirs = inserted.nodes[2];
    assert_eq!(resolution.footnote_definition("N"), Some(theirs));
    assert_eq!(resolution.footnote_definition("M"), Some(inserted.nodes[3]));
    check(&document, "pasted");
    // Inserted after the definition here, it is a copy, and `n` keeps calling `Mine.`.
    let mut document = parse("# A\n\nText.[^n]\n\n[^n]: Mine.\n\n# B\n");
    let mine = document.resolve().footnote_definition("N").unwrap();
    insert_under(&mut document, "B", &other, &InsertOptions::default()).unwrap();
    assert_eq!(document.resolve().footnote_definition("N"), Some(mine));
    check(&document, "a copy");
}

/// A reference is copied as a name, which binds here as this document's definitions bind its
/// label, whatever the definition it was bound to in the source: one already here, or none, when
/// it renders as its text, as an unbound reference does (2.5), and is written as it was.
#[test]
fn a_copied_reference_binds_as_this_document_binds_it() {
    let mut document = parse("# A\n\n[x]: /mine\n");
    let other = parse("[x] [y][] [z]\n\n[x]: /theirs \"t\"\n\n[y]: /y\n");
    let paragraph = other.children(other.root()).next().unwrap();
    let last = document.children(document.root()).last();
    let root = document.root();
    let inserted = document
        .insert_from(root, last, &other, [paragraph], &InsertOptions::default())
        .unwrap();
    assert_eq!(inserted.nodes.len(), 1);
    let copy = inserted.nodes[0];
    let resolution = document.resolve();
    let links: Vec<NodeId> = document
        .descendants(copy)
        .filter(|&id| {
            matches!(
                document.node(id).unwrap().kind,
                EventKind::Start(Tag::Link(_))
            )
        })
        .collect();
    // `[z]`, which nothing binds in the source, is text there, and so here.
    assert_eq!(links.len(), 2);
    assert_eq!(resolution.destination(links[0]), Some(("/mine", None)));
    assert_eq!(resolution.destination(links[1]), None);
    assert_eq!(
        to_markdown(&document).unwrap(),
        "# A\n\n[x]: /mine\n\n[x] [y][] \\[z]\n"
    );
    check(&document, "names");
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
        let mut document = parse("# A\n");
        let before = format!("{:?}", document);
        let options = InsertOptions {
            heading_shift: shift,
        };
        let inserted = insert_under(&mut document, "A", &other, &options);
        match result {
            Some(levels) => {
                inserted.unwrap();
                let found: Vec<u8> = document
                    .resolve()
                    .headings(&HeadingOptions::default())
                    .into_iter()
                    .skip(1)
                    .map(|heading| heading.level)
                    .collect();
                assert_eq!(found, levels, "{}", shift);
            }
            None => {
                assert_eq!(failed(inserted), "InvalidValue", "{}", shift);
                assert_eq!(format!("{:?}", document), before);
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
    let mut document = parse("Before [link](/u) after.\n\n- item\n");
    let before = format!("{:?}", document);
    let target = find(&document, |kind| {
        matches!(kind, EventKind::Start(Tag::Paragraph { .. }))
    });
    let link = find(&document, |kind| {
        matches!(kind, EventKind::Start(Tag::Link(_)))
    });
    let list = find(&document, |kind| {
        matches!(kind, EventKind::Start(Tag::List { .. }))
    });
    let text = document.children(target).next().unwrap();
    let options = InsertOptions::default();
    for (parent, nodes, error) in [
        // A block in a paragraph.
        (target, vec![paragraph], StreamError::InvalidNesting),
        // A paragraph in a list.
        (list, vec![paragraph], StreamError::InvalidNesting),
        // The root.
        (
            document.root(),
            vec![other.root()],
            StreamError::InvalidNesting,
        ),
        // Phrasing in the root.
        (
            document.root(),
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
    let mut edited = document.clone();
    edited
        .insert_from(
            link,
            None,
            &other,
            other.children(paragraph).collect::<Vec<_>>(),
            &options,
        )
        .unwrap();
    support::round_trip::assert_refused_and_rendered(&edited);
    // `after` must be a child of the parent.
    assert_eq!(
        failed(document.insert_from(target, Some(list), &other, vec![], &options)),
        "InvalidRange"
    );
    assert_eq!(format!("{:?}", document), before);
    // A node of a detached tree of the source is copied as one of its attached document is.
    let mut detached = other.clone();
    detached.detach(paragraph).unwrap();
    let mut from_detached = document.clone();
    let root = from_detached.root();
    from_detached
        .insert_from(root, None, &detached, vec![paragraph], &options)
        .unwrap();
    check(&from_detached, "detached source");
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
    assert_eq!(
        to_markdown(&document).unwrap(),
        "Before Some *text*[^n].[link](/u) after.\n\n- item\n"
    );
    check(&document, "phrasing");
}

#[test]
fn copies_into_containers_keep_separators_and_spread() {
    let other = parse("One.\n\n[x]: /x\n\nTwo.\n\n[^n]: n\n");
    // Into an item of a loose list that records no spread: only the blocks that need a blank line
    // between them get one until normalizing records that it reads back spread.
    let mut document = parse("- a\n\n- b\n");
    let item = find(&document, |kind| {
        matches!(kind, EventKind::Start(Tag::Item { .. }))
    });
    let first = document.children(item).next();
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
    let kinds: Vec<bool> = document
        .children(item)
        .map(|id| matches!(document.node(id).unwrap().kind, EventKind::Separator { .. }))
        .collect();
    assert_eq!(kinds, [false, true, false, true, false, false, true, false]);
    assert_eq!(
        to_markdown(&document).unwrap(),
        "- a\n\n  One.\n\n  [x]: /x\n  Two.\n  [^n]: n\n\n- b\n"
    );
    check(&document, "loose item");
    document.normalize();
    assert_eq!(
        to_markdown(&document).unwrap(),
        "- a\n\n  One.\n\n  [x]: /x\n\n  Two.\n\n  [^n]: n\n\n- b\n"
    );
    // Into an item of a tight list, a paragraph takes a separator only before another.
    let mut document = parse("- a\n- b\n");
    let item = find(&document, |kind| {
        matches!(kind, EventKind::Start(Tag::Item { .. }))
    });
    let first = document.children(item).next();
    let other = parse("> q\n\n> r\n");
    document
        .insert_from(
            item,
            first,
            &other,
            other.children(other.root()),
            &InsertOptions::default(),
        )
        .unwrap();
    check(&document, "tight item");
    // Into a block quote, at its start.
    let mut document = parse("> a\n");
    let quote = find(&document, |kind| {
        matches!(kind, EventKind::Start(Tag::BlockQuote))
    });
    let other = parse("# h\n\nb[^n]\n\n[^n]: c\n");
    document
        .insert_from(
            quote,
            None,
            &other,
            other.children(other.root()),
            &InsertOptions::default(),
        )
        .unwrap();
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
    let mut document = parse("> [^n]\n>\n> [^n]: Mine.\n\n[^m]\n\n[^m]: Other.\n");
    let quote = document.children(document.root()).next().unwrap();
    document.detach(quote).unwrap();
    let other = parse("[^n] [^m]\n\n[^n]: Theirs.\n\n[^m]: Theirs too.\n");
    let last = document.children(quote).last();
    let inserted = document
        .insert_from(
            quote,
            last,
            &other,
            other.children(other.root()),
            &InsertOptions::default(),
        )
        .unwrap();
    let calls: Vec<NodeId> = document
        .descendants(quote)
        .filter(|&id| {
            matches!(
                document.node(id).unwrap().kind,
                EventKind::FootnoteReference { .. }
            )
        })
        .collect();
    let mine = document
        .descendants(quote)
        .find(|&id| document.resolve().text_content(id) == "Mine.")
        .unwrap();
    // In the detached tree, `n` is bound by `Mine.`, which comes first, and `m` by the copy.
    let resolution = document.resolve();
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
    assert!(document
        .descendants(inserted.nodes[inserted.nodes.len() - 1])
        .any(|id| document.resolve().text_content(id) == "Theirs too."));
    let _ = mine;
    // Attached before the document's `m`, its copy of `m` binds it there.
    let root = document.root();
    let first = document.children(root).next();
    document.attach(root, quote, first).unwrap();
    let resolution = document.resolve();
    let bound = resolution.footnote_definition("M").unwrap();
    assert!(document.descendants(quote).any(|id| id == bound));
    check(&document, "detached");
}

/// Replacing a section copies the replacement's root children as they are, its definitions
/// too, which bind as the first of their labels in document order, so here `m` is bound by the
/// copy, which comes first.
#[test]
fn replacing_a_section_copies_its_definitions() {
    let mut document = parse("# A\n\nOld.[^n]\n\n[^n]: Old.\n\n# B\n\n[^m]\n\n[^m]: Keep.\n");
    let replacement = parse("# A\n\nNew.[^n] [^m]\n\n[^n]: New.\n\n[^m]: Clash.\n\n[r]: /r\n");
    let root = document.root();
    assert!(document
        .replace_heading_section(root, 0, &replacement, true, false)
        .unwrap());
    assert_eq!(
        to_markdown(&document).unwrap(),
        "# A\n\nNew.[^n] [^m]\n\n[^n]: New.\n\n[^m]: Clash.\n\n[r]: /r\n\n# B\n\n[^m]\n\n[^m]: Keep.\n"
    );
    let resolution = document.resolve();
    let clash = resolution.footnote_definition("M").unwrap();
    assert_eq!(resolution.text_content(clash), "Clash.");
    assert!(resolution.definition("r").is_some());
    check(&document, "replace");
}

// Replacing a section leaves the references outside it bound when what it defined is still
// bound, and makes text, on normalizing, of those whose definition left with it and that no copy
// defines again, and of those in the replaced section that its own definitions bound.
#[test]
fn replacing_a_section_unbinds_what_its_definitions_bound() {
    // The text of the document once its first section is replaced, and its Markdown once
    // normalized, after which the replaced section's call is text.
    let replaced = |source: &str, replacement: &str| {
        let mut document = parse(source);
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
        assert!(document
            .replace_heading_section(root, heading, &parse(replacement), true, false)
            .unwrap());
        let text = document.resolve().text_content(root);
        document.normalize();
        // The section's call is in a detached tree of its own, without its definition.
        assert!(document.descendants(old).all(|id| !matches!(
            document.node(id).unwrap().kind,
            EventKind::FootnoteReference { .. }
        )));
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
        let mut documents: Vec<Document> = (0..documents).map(|_| parse("# A\n")).collect();
        timed(|| {
            for document in &mut documents {
                let root = document.root();
                let mut last = document.children(root).last();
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
        let mut document = parse("x\n");
        let paragraph = document.children(document.root()).next().unwrap();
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
fn rendered_alone(document: &Document, id: NodeId) -> String {
    let document_tag = |start: bool| Event {
        kind: if start {
            EventKind::Start(Tag::Document {
                line_ending: None,
                frontmatter: None,
            })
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
fn shape(document: &Document, id: NodeId) -> Vec<String> {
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
    // The same documents with their definitions detached, whose references and calls nothing
    // binds.
    for source in sources {
        let mut document = parse(source);
        let definitions: Vec<NodeId> = document
            .descendants(document.root())
            .filter(|&id| {
                matches!(
                    document.node(id).unwrap().kind,
                    EventKind::Definition { .. } | EventKind::Start(Tag::FootnoteDefinition { .. })
                )
            })
            .collect();
        for id in definitions {
            if document.node(id).unwrap().parent().is_some() {
                document.detach(id).unwrap();
            }
        }
        documents.push(document);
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
            match document.insert_from(parent, after, source, selected.iter().copied(), &options) {
                Err(_) => assert_eq!(format!("{:?}", document), before, "{}", context),
                Ok(inserted) => {
                    let context = format!(
                        "{}: {:?} from {:?}",
                        context,
                        to_markdown(&document),
                        to_markdown(source)
                    );
                    check(&document, &context);
                    if options.heading_shift != 0 {
                        continue;
                    }
                    let originals = selected.iter().copied().filter(|&id| {
                        !matches!(source.node(id).unwrap().kind, EventKind::Separator { .. })
                    });
                    let copies = inserted.nodes.iter().copied().filter(|&id| {
                        !matches!(document.node(id).unwrap().kind, EventKind::Separator { .. })
                    });
                    for (copy, original) in copies.zip(originals) {
                        assert_eq!(
                            shape(&document, copy),
                            shape(source, original),
                            "{}",
                            context
                        );
                    }
                    // The parent renders as its children do apart: no copy runs into a child
                    // beside it.
                    if matches!(
                        document.node(parent).unwrap().kind,
                        EventKind::Start(Tag::Document { .. } | Tag::BlockQuote | Tag::Item { .. })
                    ) {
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
                            .filter(|&id| {
                                !matches!(
                                    document.node(id).unwrap().kind,
                                    EventKind::Definition { .. }
                                        | EventKind::Start(Tag::FootnoteDefinition { .. })
                                )
                            })
                            .flat_map(|id| text(rendered_alone(&document, id)))
                            .collect();
                        // A definition, which renders nothing where it is, can now stand between
                        // two paragraphs of a tight item, which render with nothing between
                        // them, as cmark renders them, so the words are compared joined.
                        let whole = text(rendered_alone(&document, container)).concat();
                        assert_eq!(whole, apart.concat(), "{}", context);
                    }
                }
            }
        }
    }
}

#[test]
fn invalid_targets_and_sources_are_rejected() {
    let large = parse("# a\n\nb\n\nc\n\nd\n");
    let far = large.descendants(large.root()).last().unwrap();
    let mut document = parse("x\n");
    let source = parse("y\n");
    let before = to_markdown(&document).unwrap();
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
    assert_eq!(to_markdown(&document).unwrap(), before);
    // Only a heading has a section.
    assert_eq!(document.heading_section_last(far, true), None);
    let paragraph = document.children(document.root()).next().unwrap();
    assert_eq!(document.heading_section_last(paragraph, true), None);
}

#[test]
fn inserting_into_an_empty_document() {
    let mut document = parse("");
    let source = parse("# a\n\nb[^1]\n\n[^1]: c\n");
    let root = document.root();
    document
        .insert_from(
            root,
            None,
            &source,
            source.children(source.root()),
            &InsertOptions::default(),
        )
        .unwrap();
    assert_eq!(to_markdown(&document).unwrap(), "# a\n\nb[^1]\n\n[^1]: c\n");
    check(&document, "empty");
}

#[test]
fn an_unbound_call_is_copied_as_written() {
    // A call that binds nothing in its own document renders as its text there, and so here.
    let mut source = parse("a\n");
    let paragraph = source.children(source.root()).next().unwrap();
    source
        .append_child(
            paragraph,
            EventKind::FootnoteReference {
                identifier: Text::Literal("NONE"),
                label: None,
            },
        )
        .unwrap();
    let mut document = parse("b\n");
    let root = document.root();
    document
        .insert_from(
            root,
            None,
            &source,
            source.children(source.root()),
            &InsertOptions::default(),
        )
        .unwrap();
    assert_eq!(html(&document), "<p>a[^NONE]</p>\n<p>b</p>\n");
}

#[test]
fn a_separator_before_a_block_stays_apart_in_a_tight_item() {
    let mut document = parse("- # h\n  # i\n- b\n");
    let list = document.children(document.root()).next().unwrap();
    let item = document.children(list).next().unwrap();
    let heading = document.children(item).next().unwrap();
    let source = parse("x\n\ny\n");
    let selected: Vec<NodeId> = source.children(source.root()).take(2).collect();
    document
        .insert_from(
            item,
            Some(heading),
            &source,
            selected,
            &InsertOptions::default(),
        )
        .unwrap();
    check(&document, "tight");
    assert_eq!(to_markdown(&document).unwrap(), "- # h\n  x\n  # i\n- b\n");
}

#[test]
fn adjacent_blocks_keep_an_item_tight_in_a_loose_list() {
    let mut document = parse("- a\n\n- b\n");
    let list = document.children(document.root()).next().unwrap();
    let item = document.children(list).next().unwrap();
    let paragraph = document.children(item).next().unwrap();
    let source = parse("# h\ntext\n");
    document
        .insert_from(
            item,
            Some(paragraph),
            &source,
            source.children(source.root()),
            &InsertOptions::default(),
        )
        .unwrap();
    check(&document, "loose");
}

// `document` with its definitions and footnote definitions at the root detached, so that
// nothing binds the references and calls of them.
fn unbound(source: &str) -> Document {
    let mut document = parse(source);
    let definitions: Vec<NodeId> = document
        .children(document.root())
        .filter(|&id| {
            matches!(
                document.node(id).unwrap().kind,
                EventKind::Definition { .. } | EventKind::Start(Tag::FootnoteDefinition { .. })
            )
        })
        .collect();
    for id in definitions {
        document.detach(id).unwrap();
    }
    document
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
        let mut document = parse("T\n");
        let target = document.children(document.root()).next().unwrap();
        let last = document.children(target).last();
        let inserted = document
            .insert_from(target, last, &source, selected, &InsertOptions::default())
            .unwrap();
        assert_eq!(html(&document), expected);
        // The listed nodes are the paragraph's children after the one that was there.
        let children: Vec<NodeId> = document.children(target).skip(1).collect();
        assert_eq!(inserted.nodes, children);
        check(&document, text);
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
        let mut document = parse("- a\n- b\n");
        let list = document.children(document.root()).next().unwrap();
        let item = document.children(list).next().unwrap();
        let after = first.then(|| document.children(item).next().unwrap());
        let inserted = document
            .insert_from(
                item,
                after,
                &source,
                source.children(source.root()),
                &InsertOptions::default(),
            )
            .unwrap();
        assert_eq!(html(&document), expected);
        assert_eq!(inserted.nodes.len(), 2);
        check(&document, expected);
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
        let mut document = parse(text);
        let list = document.children(document.root()).next().unwrap();
        let item = document.children(list).next().unwrap();
        assert!(document
            .replace_heading_section(item, 0, &parse("new"), false, true)
            .unwrap());
        let written = to_markdown(&document).unwrap();
        assert_eq!(written, expected);
        assert_eq!(html(&document), html(&parse(&written)));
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
        let mut document = parse(&"- a\n\n".repeat(items));
        let list = document.children(document.root()).next().unwrap();
        let items: Vec<NodeId> = document.children(list).collect();
        timed(|| {
            for &item in &items {
                let mut last = document.children(item).last();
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

/// Phrasing copied into an inline document, whose root holds phrasing, gets no separator, which
/// only goes between blocks, so the document stays one that its own events and its JSON rebuild,
/// before and after normalizing (#336).
#[test]
fn phrasing_copied_into_an_inline_document_gets_no_separator() {
    let source = parse("b *c*\n");
    let paragraph = source.children(source.root()).next().unwrap();
    for after in [false, true] {
        let mut document = parse("");
        let root = document.root();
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
        let names: Vec<bool> = document
            .children(root)
            .map(|id| matches!(document.node(id).unwrap().kind, EventKind::Separator { .. }))
            .collect();
        assert_eq!(names, [false, false, false], "{after}");
        assert_eq!(
            html(&document),
            if after {
                "ab <em>c</em>"
            } else {
                "b <em>c</em>a"
            }
        );
        for normalize in [false, true] {
            let mut document = document.clone();
            if normalize {
                document.normalize();
                assert!(unchanged_by_normalize(&document));
            }
            let mut builder = base_markdown::AstBuilder::new();
            let events: Vec<Event<'_>> = document.events().map(Result::unwrap).collect();
            builder
                .consume(&mut events.into_iter().map(Ok), usize::MAX)
                .unwrap();
            let rebuilt = builder.finish(document.source()).unwrap();
            assert_eq!(html(&rebuilt), html(&document));
            #[cfg(feature = "serde")]
            {
                let json = serde_json::to_string(&document).unwrap();
                let read: Document = serde_json::from_str(&json).unwrap();
                assert_eq!(html(&read), html(&document));
            }
        }
    }
    // A separator copied there is rejected, as the root holds phrasing, wherever it would go.
    let mut document = parse("");
    let root = document.root();
    document
        .append_child(root, EventKind::Text(Text::Literal("x")))
        .unwrap();
    let blocks = parse("a\n\n[^n]: b\n\nc\n");
    let separators: Vec<NodeId> = blocks
        .children(blocks.root())
        .filter(|&id| matches!(blocks.node(id).unwrap().kind, EventKind::Separator { .. }))
        .collect();
    let x = document.children(root).next();
    for after in [None, x] {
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
    assert_eq!(html(&document), "x");
    // A clone's strong after the strong of an inline document: no separator between them, so
    // detaching the first leaves a root that holds phrasing alone, which takes no block (#231).
    let mut document = parse("");
    let root = document.root();
    let strong = document
        .append_child(root, EventKind::Start(Tag::Strong))
        .unwrap();
    document
        .append_child(strong, EventKind::Text(Text::Literal("a")))
        .unwrap();
    let clone = document.clone();
    document
        .insert_from(
            root,
            Some(strong),
            &clone,
            [strong],
            &InsertOptions::default(),
        )
        .unwrap();
    assert_eq!(document.children(root).count(), 2);
    document.detach(strong).unwrap();
    assert_eq!(
        failed(document.append_child(root, EventKind::Rule)),
        "InvalidNesting"
    );
    // Into an empty inline document too, where the first copy decides that the root holds
    // phrasing.
    let mut document = parse("");
    let root = document.root();
    let source = parse("b *c*\n");
    let paragraph = source.children(source.root()).next().unwrap();
    document
        .insert_from(
            root,
            None,
            &source,
            source.children(paragraph),
            &InsertOptions::default(),
        )
        .unwrap();
    assert_eq!(html(&document), "b <em>c</em>");
}

/// A copied item keeps the spread its kind records, and an item of a bullet list has no syntax.
#[test]
fn a_copied_item_keeps_its_spread() {
    let spreads = |document: &Document| -> Vec<bool> {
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
    let mut document = parse("x\n");
    let root = document.root();
    let inserted = document
        .insert_from(root, None, &other, [list], &InsertOptions::default())
        .unwrap();
    assert_eq!(spreads(&document), [true, false, true]);
    assert!(document
        .descendants(inserted.nodes[0])
        .all(|id| document.syntax(id).is_none()));
}
