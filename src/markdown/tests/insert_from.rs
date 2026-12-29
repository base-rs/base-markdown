// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! The tests of `tests/insert_from.rs` that write a tree that is not normalized (`super`).

#[allow(unused_imports)]
use super::{as_built, built, unsettled};
use crate::support;
use crate::tests::helpers::insert_from::{check, failed, parse};
use crate::tests::insert_from::{definition, detached_where, document_start};
use base_markdown::{
    stream::{Event, EventKind, StreamError, Tag, TagKind, Text},
    CompileOptions, Document, InsertOptions, NodeId, NodeRef, View,
};
use support::fixture::to_markdown;
use support::session::{edit, Read, Tree};

/// A reference is copied as a name, which binds here as this document's definitions bind its
/// label, whatever the definition it was bound to in the source: one already here, or none, when
/// it renders as its text, as an unbound reference does (2.5), and is written as it was.
#[test]
fn a_copied_reference_binds_as_this_document_binds_it() {
    let document = parse("# A\n\n[x]: /mine\n");
    let other = parse("[x] [y][] [z]\n\n[x]: /theirs \"t\"\n\n[y]: /y\n");
    let paragraph = other.root().first_child().unwrap();
    edit(document, |mut document| {
        let last = document.children(document.root_id()).last();
        let root = document.root_id();
        let inserted = document
            .insert_from(root, last, [paragraph], &InsertOptions::default())
            .unwrap();
        assert_eq!(inserted.nodes.len(), 1);
        let copy = inserted.nodes[0];
        let view = document.view();
        let links: Vec<NodeId> = view
            .descendants(copy)
            .filter(|&id| {
                matches!(
                    view.node(id).unwrap().kind(),
                    EventKind::Start(Tag::Link(_))
                )
            })
            .collect();
        let resolution = document.resolution();
        // `[z]`, which nothing binds in the source, is text there, and so here.
        assert_eq!(links.len(), 2);
        assert_eq!(
            resolution.node(links[0]).unwrap().destination(),
            Some(("/mine", None))
        );
        assert_eq!(resolution.node(links[1]).unwrap().destination(), None);
        // Written as the insert leaves it, before the commit makes text of `[y][]`.
        assert_eq!(
            to_markdown(&as_built(document.view())).unwrap(),
            "# A\n\n[x]: /mine\n\n[x] [y][] \\[z]\n"
        );
        check(&document.commit(), "names");
    });
}

#[test]
fn copies_follow_the_content_model() {
    let other = parse("# h\n\nSome *text*[^n].\n\n[^n]: Note.\n");
    let paragraph = other.find(|kind| matches!(kind, EventKind::Start(Tag::Paragraph { .. })));
    let original = parse("Before [link](/u) after.\n\n- item\n");
    edit(original.clone(), |mut document| {
        let target = document
            .find(|kind| matches!(kind, EventKind::Start(Tag::Paragraph { .. })))
            .id();
        let list = document
            .find(|kind| matches!(kind, EventKind::Start(Tag::List { .. })))
            .id();
        let text = document.children(target).next().unwrap();
        let root = document.root_id();
        let options = InsertOptions::default();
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
                paragraph.children().collect(),
                StreamError::InvalidNesting,
            ),
            // A leaf parent.
            (text, vec![paragraph], StreamError::Unbalanced),
        ] {
            assert_eq!(
                failed(document.insert_from(parent, None, nodes, &options)),
                format!("{:?}", error)
            );
            assert_eq!(format!("{:?}", document), before);
        }
        // A footnote call in a link breaks a rule that looks at ancestors, which is spellability: the
        // copy is made, and the writer refuses it (contract 1.2).
        edit(original.clone(), |mut edited| {
            let link = edited
                .find(|kind| matches!(kind, EventKind::Start(Tag::Link(_))))
                .id();
            edited
                .insert_from(
                    link,
                    None,
                    paragraph.children().collect::<Vec<_>>(),
                    &options,
                )
                .unwrap();
            support::round_trip::assert_refused_and_rendered(&as_built(edited.view()));
        });
        // `after` must be a child of the parent.
        assert_eq!(
            failed(document.insert_from(target, Some(list), Vec::<NodeRef>::new(), &options)),
            "InvalidRange"
        );
        assert_eq!(format!("{:?}", document), before);
        // Phrasing goes into a paragraph; its call is copied as a name, which nothing defines here.
        document
            .insert_from(target, Some(text), paragraph.children(), &options)
            .unwrap();
        // Written as the insert leaves it, before the commit makes text of the call.
        assert_eq!(
            to_markdown(&as_built(document.view())).unwrap(),
            "Before Some *text*[^n].[link](/u) after.\n\n- item\n"
        );
        check(&document.commit(), "phrasing");
    });
}

#[test]
fn copies_into_containers_keep_separators_and_spread() {
    let other = parse("One.\n\n[x]: /x\n\nTwo.\n\n[^n]: n\n");
    // Into an item of a loose list that records no spread: only the blocks that need a blank line
    // between them get one until normalizing records that it reads back spread.
    let document = parse("- a\n\n- b\n");
    let document = edit(document, |mut document| {
        let item = document
            .find(|kind| matches!(kind, EventKind::Start(Tag::Item { .. })))
            .id();
        let first = document.children(item).next();
        document
            .insert_from(
                item,
                first,
                other.root().children(),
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
            .map(|id| matches!(view.node(id).unwrap().kind(), EventKind::Separator { .. }))
            .collect();
        assert_eq!(kinds, [false, true, false, true, false, false, true, false]);
        // Written as the insert leaves it, before normalizing.
        assert_eq!(
            to_markdown(&as_built(document.view())).unwrap(),
            "- a\n\n  One.\n\n  [x]: /x\n  Two.\n  [^n]: n\n\n- b\n"
        );
        document.commit()
    });
    check(&document, "loose item");
    assert_eq!(
        to_markdown(&document).unwrap(),
        "- a\n\n  One.\n\n  [x]: /x\n\n  Two.\n\n  [^n]: n\n\n- b\n"
    );
    // Into an item of a tight list, a paragraph takes a separator only before another.
    let document = parse("- a\n- b\n");
    edit(document, |mut document| {
        let item = document
            .find(|kind| matches!(kind, EventKind::Start(Tag::Item { .. })))
            .id();
        let first = document.children(item).next();
        let other = parse("> q\n\n> r\n");
        document
            .insert_from(
                item,
                first,
                other.root().children(),
                &InsertOptions::default(),
            )
            .unwrap();
        check(&document.commit(), "tight item");
    });
    // Into a block quote, at its start.
    let document = parse("> a\n");
    let document = edit(document, |mut document| {
        let quote = document
            .find(|kind| matches!(kind, EventKind::Start(Tag::BlockQuote)))
            .id();
        let other = parse("# h\n\nb[^n]\n\n[^n]: c\n");
        document
            .insert_from(
                quote,
                None,
                other.root().children(),
                &InsertOptions::default(),
            )
            .unwrap();
        document.commit()
    });
    assert_eq!(
        to_markdown(&document).unwrap(),
        "> # h\n>\n> b[^n]\n>\n> [^n]: c\n>\n> a\n"
    );
    check(&document, "quote");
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
            let children: Vec<NodeRef> = from.children().collect();
            if children.is_empty() {
                continue;
            }
            let start = next(children.len());
            let end = start + 1 + next(children.len() - start);
            let selected = &children[start..end];
            let before = format!("{:?}", document);
            // Each insert is a session of its own, whose commit is checked: the next insert
            // edits the document that it gives back, normalized.
            document = edit(document, |mut editor| {
                let parents: Vec<NodeId> =
                    containers(&editor).into_iter().map(NodeRef::id).collect();
                let parent = if next(2) == 0 {
                    editor.root_id()
                } else {
                    parents[next(parents.len())]
                };
                let siblings: Vec<NodeId> = editor.children(parent).collect();
                let after = match next(siblings.len() + 1) {
                    0 => None,
                    index => Some(siblings[index - 1]),
                };
                let options = InsertOptions {
                    heading_shift: [0, 0, 0, 1, -1][next(5)],
                };
                let result = editor.insert_from(parent, after, selected.iter().copied(), &options);
                match result {
                    Err(_) => {
                        let document = editor.commit();
                        assert_eq!(format!("{:?}", document), before, "{}", context);
                        document
                    }
                    Ok(inserted) => {
                        // The shapes and renders of the insert, before the commit normalizes it.
                        let unsettled = format!("{}: from {:?}", context, to_markdown(source));
                        if options.heading_shift == 0 {
                            copies_and_parent(editor.view(), source, selected, &inserted, parent)
                                .unwrap_or_else(|error| panic!("{}: {}", unsettled, error));
                        }
                        let document = editor.commit();
                        let context = format!(
                            "{}: {:?} from {:?}",
                            context,
                            to_markdown(&document),
                            to_markdown(source)
                        );
                        check(&document, &context);
                        document
                    }
                }
            });
        }
    }
}

// `source` parsed, its definitions and footnote definitions, anywhere in its tree, detached in a
// session, and its tree then built as a document of its own (`as_built`), so that nothing binds
// the references and calls of them, which a commit, normalizing, would make text.
fn without_definitions(source: &str) -> Document<String> {
    detached_where(source, |_, _| true)
}

// The containers of `document`'s attached tree.
fn containers<T: Tree>(document: &T) -> Vec<NodeRef<'_, T::Marker, T::Text>> {
    document
        .root_node()
        .descendants()
        .filter(|node| matches!(node.kind(), EventKind::Start(_)))
        .collect()
}

// Whether each copy of `inserted` has its original's shape, and the parent renders as its
// children do apart: no copy runs into a child beside it.
fn copies_and_parent<'id>(
    document: View<'_, 'id>,
    source: &Document,
    selected: &[NodeRef<'_>],
    inserted: &base_markdown::Inserted<'id>,
    parent: NodeId<'id>,
) -> Result<(), String> {
    let originals = selected
        .iter()
        .copied()
        .filter(|node| !matches!(node.kind(), EventKind::Separator { .. }));
    let copies = inserted.nodes.iter().copied().filter(|&id| {
        !matches!(
            document.node(id).unwrap().kind(),
            EventKind::Separator { .. }
        )
    });
    for (copy, original) in copies.zip(originals) {
        let copy = document.node(copy).unwrap();
        let (copy, original) = (shape(&document, copy), shape(source, original));
        if copy != original {
            return Err(format!("{:?} != {:?}", copy, original));
        }
    }
    if !matches!(
        document.node(parent).unwrap().kind(),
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
    let node = document.node(parent).unwrap();
    let item = node
        .parent()
        .filter(|_| matches!(node.kind(), EventKind::Start(Tag::Item { .. })));
    let container = item.unwrap_or(node).id();
    let parents: Vec<_> = match item {
        Some(list) => list.children().collect(),
        None => vec![node],
    };
    let apart: Vec<String> = parents
        .iter()
        .flat_map(|parent| parent.children())
        .filter(|child| !definition(child.kind()))
        .map(|child| child.id())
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

// `id` rendered alone, with each footnote call, whose number and anchor are the document's, as
// the text `<call>`, without the definitions and footnote definitions it holds, which render
// nothing where they are, and the footnote definition it is, if it is one, and without the
// paragraphs that a tight list leaves out, with whitespace collapsed.
fn rendered_alone<'id>(document: View<'_, 'id>, id: NodeId<'id>) -> String {
    let document_tag = |start: bool| Event {
        kind: if start {
            document_start()
        } else {
            EventKind::End(TagKind::Document)
        },
        span: 0..0,
    };
    // The root's events are a document's already.
    let root = id == document.root().id();
    let mut events = if root {
        vec![]
    } else {
        vec![document_tag(true)]
    };
    let mut skipped = 0;
    let resolution = document.resolve();
    for (index, event) in resolution.node(id).unwrap().subtree_events().enumerate() {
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

// The shape of the subtree under `node`, a node of `document`: each node's kind in preorder, with
// each value as the text it holds, wherever it is stored, so that a copy, whose values are its
// own, has its original's.
fn shape<T: Tree>(document: &T, node: NodeRef<'_, T::Marker, T::Text>) -> Vec<String> {
    let source = document.source();
    let ranges = regex::Regex::new(r"Source\((\d+)\.\.(\d+)\)").unwrap();
    let values = regex::Regex::new(r#"(?:Value|Literal)\(("(?:[^"\\]|\\.)*")\)"#).unwrap();
    node.descendants()
        .map(|node| {
            let kind = format!("{:?}", node.kind());
            let kind = ranges.replace_all(&kind, |found: &regex::Captures<'_>| {
                let (start, end): (usize, usize) =
                    (found[1].parse().unwrap(), found[2].parse().unwrap());
                format!("{:?}", &source[start..end])
            });
            values.replace_all(&kind, "$1").into_owned()
        })
        .collect()
}
