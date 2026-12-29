// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

// Random sequences of edits keep each node's `previous` link what the other links make it, as a
// naive recomputation from the parent and sibling links finds it, a `Resolution` built after
// each binds every reference and footnote call as a naive walk of its tree does, and every item
// of an ordered list has a number.

extern crate std;

use super::{Document, NodeIndex};
use crate::stream::{EventKind, Tag, Target, Text};
use crate::{DocumentBuilder, InsertOptions, ParseOptions};
use alloc::{borrow::ToOwned, collections::BTreeMap, string::String, vec, vec::Vec};
use core::convert::TryFrom;

const SOURCES: &[&str] = &[
    "# H\n\nPara [^a] and [r] and *em*.\n\n[^a]: A [^b].\n\n[^b]: B.\n\n[r]: /r\n",
    "> # Q\n>\n> q [^a] [x][]\n>\n> [^a]: qa\n\n[x]: /x \"t\"\n\n- l1 [^c]\n- l2\n\n[^c]: c\n",
    "1. one\n\n   two [^a]\n\n2. three\n\n[^a]: loose\n",
    "- a\n  [d]: /d\n  [e]: /e\n- b [d] [e][]\n\n  c\n\n  [^f]: f\n\n  [g]: /g\n",
    "| a | b |\n|---|---|\n| [^t] | [r] |\n\n[^t]: in table\n\n[r]: /t\n\n## Two\n\ntext\n",
    "# A\n\na\n\n## B\n\nb\n\n# C\n\nc [^n]\n\n[^n]: note\n",
    "- [ ] task\n- [x] done\n\n  > quote\n  > more\n\n***\n\n```rs\ncode\n```\n",
    "text *a **b** c* [link](/u) ![img](/i) `code` <b>html</b>\\\nhard [r] [^z]\n",
    "- a\n- b\n  - c\n  - d\n\n    e\n- f\n\n# G\n\n> - h\n>   [^h]: in\n>\n>   i\n",
    "",
    // Nested footnote definitions of one identifier, the outer one binding it.
    "> x [^n]\n>\n> [^n]: outer [^n]\n>\n>     [^n]: inner [^n]\n>\n>     more [^n]\n\n[^n]: top\n",
    "[^n]: a [^n]\n\n    > [^n]: b [^n]\n    >\n    > [^m]: c [^m]\n\n    [^m]: d\n\nq [^n] [^m]\n",
    // Ordered lists, with leading zeros, another delimiter and a nested one.
    "003. a\n04. b\n5. c\n\n- z\n\n7) x\n   1. n\n   2. m\n8) y\n",
];

const FRAGMENTS: &[&str] = &[
    "a *b*",
    "# h\n\np",
    "- x\n- y",
    "[^q]: note\n\nc [^q]",
    "x [r] y",
    "",
    "a\n\nb",
    "> q",
    "1. x\n2. y",
];

// A xorshift generator.
struct Random(u64);

impl Random {
    fn below(&mut self, bound: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 % u64::try_from(bound).unwrap()).unwrap()
    }

    fn pick<'a>(&mut self, items: &[&'a str]) -> &'a str {
        items[self.below(items.len())]
    }
}

fn parse(source: &str) -> Document {
    Document::parse(source.to_owned(), &ParseOptions::gfm()).unwrap()
}

// Add or take out attention of the kind `which` numbers over `range` of `block`.
fn attend<'id>(
    editor: &mut crate::Editor<'id>,
    block: crate::NodeId<'id>,
    range: core::ops::Range<usize>,
    which: usize,
) -> Result<(), crate::Refusal<'id>> {
    match which {
        0 => editor.emphasize(block, range),
        1 => editor.strong(block, range),
        2 => editor.strike(block, range),
        3 => editor.unemphasize(block, range),
        4 => editor.unstrong(block, range),
        _ => editor.unstrike(block, range),
    }
}

// Each node's `previous` link as the parent and sibling links make it: none without a parent,
// and otherwise the child before it in its parent's list, or, for the first, the last child.
fn recomputed(document: &Document) -> Vec<Option<NodeIndex>> {
    let nodes = &document.nodes;
    // Each parent's list of children, and each child's place in it, as they are first needed.
    let mut lists: Vec<Option<Vec<NodeIndex>>> = vec![None; nodes.len()];
    let mut places = vec![usize::MAX; nodes.len()];
    let mut previous = Vec::with_capacity(nodes.len());
    for index in 0..nodes.len() {
        let Some(parent) = nodes
            .get(NodeIndex::new(index))
            .and_then(|node| node.parent)
        else {
            previous.push(None);
            continue;
        };
        let list = lists[parent.index()].get_or_insert_with(|| {
            let list: Vec<NodeIndex> = document.nodes().children(parent).collect();
            for (place, child) in list.iter().enumerate() {
                places[child.index()] = place;
            }
            list
        });
        let place = places[index];
        assert_eq!(
            list.get(place),
            Some(&NodeIndex::new(index)),
            "a child is in its parent's list"
        );
        previous.push(Some(list[place.checked_sub(1).unwrap_or(list.len() - 1)]));
    }
    previous
}

// The binding of each reference by name and footnote call in the arena, as a naive walk of the
// tree that holds it finds it: the first definition of its label in preorder, and the first
// footnote definition of its identifier to end, the order in which a traversal closes nodes.
fn bindings_recomputed(document: &Document) -> BTreeMap<NodeIndex, Option<NodeIndex>> {
    let (nodes, source) = (&document.nodes, document.source());
    let resolve = |value: &Text<'_>| String::from(value.resolve(source).unwrap());
    let key = |label: &str| {
        let mut scratch = String::new();
        String::from(crate::definitions::scratch_reference_key(
            label,
            &mut scratch,
        ))
    };
    let mut bindings = BTreeMap::new();
    for (index, node) in nodes.live() {
        if node.parent.is_some() {
            continue;
        }
        let root = NodeIndex::new(index);
        let mut definitions = BTreeMap::new();
        let mut footnotes = BTreeMap::new();
        let mut names = Vec::new();
        // Each node, opened and then closed, as a traversal meets them.
        let mut stack = vec![(root, false)];
        while let Some((id, closing)) = stack.pop() {
            let kind = &nodes[id.index()].kind;
            if closing {
                if let EventKind::Start(Tag::FootnoteDefinition { identifier, .. }) = kind {
                    footnotes.entry(resolve(identifier)).or_insert(id);
                }
                continue;
            }
            match kind {
                EventKind::Definition { label, .. } => {
                    definitions.entry(key(&resolve(label))).or_insert(id);
                }
                EventKind::Start(
                    Tag::Link(Target::Reference(_)) | Tag::Image(Target::Reference(_)),
                )
                | EventKind::FootnoteReference { .. } => names.push(id),
                _ => {}
            }
            stack.push((id, true));
            let children: Vec<NodeIndex> = document.nodes().children(id).collect();
            stack.extend(children.into_iter().rev().map(|child| (child, false)));
        }
        for id in names {
            let binding = match &nodes[id.index()].kind {
                EventKind::FootnoteReference { identifier, .. } => {
                    footnotes.get(&resolve(identifier)).copied()
                }
                EventKind::Start(Tag::Link(target) | Tag::Image(target)) => definitions
                    .get(&key(&resolve(&target.reference().unwrap().label)))
                    .copied(),
                _ => unreachable!("only names are bound"),
            };
            bindings.insert(id, binding);
        }
    }
    bindings
}

// The `previous` links agree with the other links, and a resolution binds each reference and
// footnote call as `bindings_recomputed` finds it.
fn assert_linked(document: &Document, context: &str) {
    let stored: Vec<Option<NodeIndex>> = (document.nodes.slots())
        .map(|node| node.and_then(|node| node.previous))
        .collect();
    assert_eq!(stored, recomputed(document), "{context}");
    let resolution = document.resolve();
    assert_bound(document, |id| resolution.lookup(id), context);
    assert_numbered(document, context);
}

// The lookups that `lookup` gives bind each reference and footnote call of `document` as
// `bindings_recomputed` finds it.
fn assert_bound<'a>(
    document: &'a Document,
    lookup: impl Fn(NodeIndex) -> crate::bindings::Lookup<'a>,
    context: &str,
) {
    let cx = document.context();
    let mut scratch = crate::bindings::Scratch::default();
    for (id, expected) in bindings_recomputed(document) {
        let kind = &document.nodes[id.index()].kind;
        let lookup = lookup(id);
        let binding = match kind {
            EventKind::FootnoteReference { identifier, .. } => lookup.footnote_definition(
                cx,
                identifier.resolve(document.source()).unwrap(),
                &mut scratch,
            ),
            kind => lookup.definition_of(cx, kind, &mut scratch),
        };
        assert_eq!(binding, expected, "{context}: {id:?}");
    }
}

// Every item of an ordered list, attached or not, has a number: the first shows its list's
// start, and a later one its explicit number, the one its span spells, or else the start. An item
// of any other list has none.
fn assert_numbered(document: &Document, context: &str) {
    for (_, list) in document.nodes.live() {
        let EventKind::Start(Tag::List { start, .. }) = list.kind else {
            continue;
        };
        let mut item = list.first_child;
        let mut first = true;
        while let Some(id) = item {
            let syntax = document.syntax_at(id);
            match start {
                None => assert_eq!(syntax, None, "{context}: {id:?}"),
                Some(start) if first => assert!(
                    matches!(syntax, Some(crate::NodeSyntax::Item { number, .. }) if number == start),
                    "{}: {:?} {:?}",
                    context,
                    id,
                    syntax
                ),
                Some(_) => assert!(
                    matches!(syntax, Some(crate::NodeSyntax::Item { .. })),
                    "{}: {:?} {:?}",
                    context,
                    id,
                    syntax
                ),
            }
            first = false;
            item = document.nodes[id.index()].next_sibling;
        }
    }
}

fn kind(random: &mut Random) -> EventKind<'static> {
    let label = random.pick(&["d", "r", "a", "n"]);
    // A footnote identifier is the label normalized, which is in capitals.
    let identifier = random.pick(&["D", "R", "A", "N"]);
    match random.below(17) {
        0 => EventKind::Start(Tag::Paragraph),
        // A heading of level 3 to 6 has no spelling for a break, which one of level 1 or 2 has.
        1 => EventKind::Start(Tag::Heading(if random.below(2) == 0 { 2 } else { 4 })),
        2 => EventKind::Start(Tag::BlockQuote),
        3 => EventKind::Start(Tag::List {
            start: [None, Some(1), Some(7)][random.below(3)],
            tight: random.below(2) == 0,
        }),
        4 => EventKind::Start(Tag::Item {
            checked: None,
            spread: false,
        }),
        5 => EventKind::Start(Tag::Emphasis),
        6 | 7 => EventKind::Text(Text::Literal("x")),
        8 => EventKind::SoftBreak(Text::Literal("\n")),
        9 | 10 => EventKind::Separator {
            value: Text::Literal("\n"),
            conditional: false,
        },
        11 => EventKind::Definition {
            label: Text::Literal(label),
            destination: Text::Literal("/u"),
            title: None,
        },
        12 => EventKind::Start(Tag::FootnoteDefinition {
            identifier: Text::Literal(identifier),
            label: None,
        }),
        13 => EventKind::FootnoteReference {
            identifier: Text::Literal(identifier),
            label: None,
        },
        14 => EventKind::Start(Tag::Link(Target::Resource {
            destination: Text::Literal("/l"),
            title: None,
        })),
        15 => EventKind::Start(Tag::TableCell),
        _ => EventKind::Rule,
    }
}

// A node of the attached document, or now and then one that was detached, or, `inside`
// detached trees, mostly a node anywhere in the tree of one that was detached.
fn node(
    random: &mut Random,
    document: &Document,
    detached: &[NodeIndex],
    inside: bool,
) -> NodeIndex {
    if !detached.is_empty() && (random.below(4) == 0) != inside {
        let id = detached[random.below(detached.len())];
        if !inside {
            return id;
        }
        let mut root = id;
        while let Some(parent) = document.nodes()[root.index()].parent {
            root = parent;
        }
        let tree: Vec<NodeIndex> = document.nodes().descendants(root).collect();
        return tree[random.below(tree.len())];
    }
    let attached: Vec<NodeIndex> = document.nodes().descendants(NodeIndex::ROOT).collect();
    attached[random.below(attached.len())]
}

// A child of `parent`, or `None` now and then.
fn child(random: &mut Random, document: &Document, parent: NodeIndex) -> Option<NodeIndex> {
    let children: Vec<NodeIndex> = document.nodes().children(parent).collect();
    (!children.is_empty() && random.below(5) != 0).then(|| children[random.below(children.len())])
}

// What to copy from: a parsed source, or, now and then, the edited document's tree, compacted as
// a commit compacts it, as a document outside a session is exactly its tree, with a link reference
// definition taken out, so that the references it bound are copied without it.
fn insert_source(random: &mut Random, document: &Document) -> Document {
    if random.below(3) != 0 {
        return parse(random.pick(SOURCES));
    }
    let mut source = document.clone();
    let definitions: Vec<NodeIndex> = source
        .nodes()
        .descendants(NodeIndex::ROOT)
        .filter(|&id| matches!(source.nodes[id.index()].kind, EventKind::Definition { .. }))
        .collect();
    if !definitions.is_empty() {
        let definition = definitions[random.below(definitions.len())];
        source.detach(definition).unwrap();
    }
    source.compact();
    source
}

// The seeds each random edit sweep takes, 1,000, enough to catch #336, which 400 did not, and
// 20,000 under `cargo bake test:fuzz`.
pub(crate) fn edit_seeds() -> usize {
    crate::test_sweep::size(1_000, 20_000)
}

#[test]
fn random_edits_keep_the_previous_links() {
    random_edits(edit_seeds(), false);
}

// Edits mostly inside detached trees move subtrees between them, whose definitions bind in the
// tree they land in.
#[test]
fn random_edits_inside_detached_trees_keep_the_bindings() {
    random_edits(edit_seeds(), true);
}

// A sweep's edits are made in an editing session, as every edit is, with the edits behind the
// editor's on the session's document (`Editor::document_mut`), so that its list records what
// they detach, as it does for the editor's, and every tree they leave detached is the session's.
fn random_edits(seeds: usize, inside: bool) {
    let node = |random: &mut Random, document: &Document, detached: &[NodeIndex]| {
        node(random, document, detached, inside)
    };
    // Each seed draws its own edits, so the seeds are taken on a few threads.
    crate::test_parallel::map(seeds, |index| {
        let seed = index as u64 + 1;
        let mut random = Random(seed * 0x9E37_79B9);
        let parsed = parse(random.pick(SOURCES));
        assert_linked(&parsed, "parsed");
        let (mut document, mut detached, mut steps) = (parsed, Vec::new(), 0..60);
        // Each session takes the steps until one commits it, and the last ends without committing.
        let document = loop {
            let (edited, ended) = document.edit(crate::MarkdownOptions::default(), |mut editor| {
                for step in steps.by_ref() {
                    let document = editor.document_mut();
                    // Now and then the session's list compacted, as the session compacts it once it
                    // has grown long, which the sweep's short sessions rarely reach: every root it
                    // lists is kept, as the next step's build of the bindings checks in debug
                    // builds.
                    if random.below(8) == 0 {
                        document.nodes.compact_unlinked();
                    }
                    match random.below(14) {
                        0 | 1 => {
                            let parent = node(&mut random, document, &detached);
                            let _ = document.append_child(parent, kind(&mut random));
                        }
                        2..=4 => {
                            let parent = node(&mut random, document, &detached);
                            let id = node(&mut random, document, &detached);
                            let before = child(&mut random, document, parent);
                            let _ = document.attach(parent, id, before);
                        }
                        5 => {
                            let id = node(&mut random, document, &detached);
                            if document.detach(id).is_ok() {
                                detached.push(id);
                            }
                        }
                        6 => {
                            let id = node(&mut random, document, &detached);
                            detached.extend(document.extract_children(id).unwrap());
                        }
                        7 => {
                            let id = node(&mut random, document, &detached);
                            let _ = document.set_kind(id, kind(&mut random));
                        }
                        8 => {
                            let parent = node(&mut random, document, &detached);
                            let after = child(&mut random, document, parent);
                            let source = insert_source(&mut random, document);
                            let nodes: Vec<_> = source
                                .root()
                                .children()
                                .filter(|_| random.below(4) != 0)
                                .collect();
                            let options = InsertOptions { heading_shift: 0 };
                            let _ = document.insert_from(parent, after, nodes, &options);
                        }
                        9 => {
                            let parent = node(&mut random, document, &detached);
                            let replacement = parse(random.pick(SOURCES));
                            let (heading, subsections) =
                                (random.below(2) == 0, random.below(2) == 0);
                            let index = random.below(8);
                            let _ = document.replace_heading_section(
                                parent,
                                index,
                                &replacement,
                                heading,
                                subsections,
                            );
                        }
                        10 => {
                            let parent = node(&mut random, document, &detached);
                            let resolution = document.resolve();
                            let node = crate::NodeRef::new(&*document, parent);
                            let resolved = resolution.at(node).unwrap();
                            if let Ok(fragment) = resolved.parse_children(random.pick(FRAGMENTS)) {
                                detached.extend(document.extract_children(parent).unwrap());
                                let children = fragment.root().children();
                                let options = InsertOptions::default();
                                let _ = document.insert_from(parent, None, children, &options);
                            }
                        }
                        11 => {
                            // Attention added or taken out over a few characters of the block that
                            // holds a node, which normalizes a copy of the block.
                            let id = node(&mut random, document, &detached);
                            let block = core::iter::successors(Some(id), |&id| {
                                document.nodes().get(id).unwrap().parent
                            })
                            .find(|&id| {
                                matches!(
                                    document.nodes().get(id).unwrap().kind,
                                    EventKind::Start(Tag::Paragraph | Tag::Heading(_))
                                )
                            });
                            let start = random.below(4);
                            let range = start..start + 1 + random.below(4);
                            let which = random.below(6);
                            if let Some(block) = block {
                                let _ =
                                    attend(&mut editor, crate::NodeId::new(block), range, which);
                            }
                            // An operation of attention frees the old children it replaces at once.
                            detached.retain(|&id| editor.document().nodes().get(id).is_some());
                        }
                        12 => {
                            // A few more edits through the editor, some of them in the trees left
                            // detached, then the session committed, which leaves behind every tree
                            // that it left detached and what normalizing took out, so the document
                            // is exactly its tree, numbered in document order; half the time
                            // normalized first, so that the commit is checked to keep the tree as
                            // it was; then a session of its own for the steps after. After each
                            // edit the bindings the session keeps, where an edit that keeps them
                            // left them, bind as a naive walk does, read now and then after a
                            // rebuild, which an edit that marked them asks for.
                            let tree: Vec<NodeIndex> =
                                document.nodes().descendants(NodeIndex::ROOT).collect();
                            let mut outside: Vec<bool> =
                                document.nodes.slots().map(|node| node.is_some()).collect();
                            for &id in &tree {
                                outside[id.index()] = false;
                            }
                            let others: Vec<NodeIndex> = (0..outside.len())
                                .filter(|&index| outside[index])
                                .map(NodeIndex::new)
                                .collect();
                            let touches = !others.is_empty() && random.below(2) == 0;
                            let other = parse("# h\n\n- x\n\n[a]: /u\n");
                            for _ in 0..=random.below(4) {
                                let pick = |random: &mut Random| {
                                    if touches && random.below(3) == 0 {
                                        others[random.below(others.len())]
                                    } else {
                                        tree[random.below(tree.len())]
                                    }
                                };
                                let id = crate::NodeId::new(pick(&mut random));
                                let to = crate::NodeId::new(pick(&mut random));
                                match random.below(8) {
                                    5 => {
                                        let _ = editor.attach(to, id, None);
                                    }
                                    6 => {
                                        let from = other.root().children();
                                        let options = crate::InsertOptions::default();
                                        let _ = editor.insert_from(to, None, from, &options);
                                    }
                                    7 => {
                                        let _ = editor
                                            .replace_heading_section(id, 0, &other, true, false);
                                    }
                                    0 => {
                                        let _ = editor.detach(id);
                                    }
                                    1 => {
                                        let _ = editor.extract_children(id);
                                    }
                                    2 => {
                                        let _ = editor.append_child(id, kind(&mut random));
                                    }
                                    3 => {
                                        let _ = editor.set_kind(id, kind(&mut random));
                                    }
                                    _ => {
                                        let start = random.below(4);
                                        let range = start..start + 1 + random.below(4);
                                        let which = random.below(6);
                                        let view = editor.view();
                                        let block = core::iter::successors(Some(id), |&id| {
                                            Some(view.node(id)?.parent()?.id())
                                        })
                                        .find(|&id| {
                                            view.node(id).is_some_and(|node| {
                                                matches!(
                                                    node.kind(),
                                                    EventKind::Start(
                                                        Tag::Paragraph | Tag::Heading(_)
                                                    )
                                                )
                                            })
                                        });
                                        if let Some(block) = block {
                                            let _ = attend(&mut editor, block, range, which);
                                        }
                                    }
                                }
                                if random.below(2) == 0 {
                                    let _ = editor.resolution();
                                }
                                if let Some(kept) = editor.kept() {
                                    assert_bound(
                                        editor.document(),
                                        |id| kept.lookup(id),
                                        &alloc::format!("seed {seed}, step {step}, kept"),
                                    );
                                }
                            }
                            let document = if random.below(2) == 0 {
                                crate::support::session::normalize_and_commit(editor)
                            } else {
                                let document = editor.commit();
                                crate::support::session::assert_numbered_in_document_order(
                                    &document,
                                );
                                document
                            };
                            document.validate_storage().unwrap_or_else(|error| {
                                panic!("seed {}, step {}, committed: {:?}", seed, step, error)
                            });
                            assert_linked(
                                &document,
                                &alloc::format!("seed {seed}, step {step}, committed"),
                            );
                            detached.clear();
                            return (document, false);
                        }
                        _ if inside && random.below(4) != 0 => {
                            let id = node(&mut random, document, &detached);
                            if document.detach(id).is_ok() {
                                detached.push(id);
                            }
                        }
                        _ => {
                            let tree: Vec<NodeIndex> =
                                document.nodes().descendants(NodeIndex::ROOT).collect();
                            let mut outside: Vec<bool> =
                                document.nodes.slots().map(|node| node.is_some()).collect();
                            for &id in &tree {
                                outside[id.index()] = false;
                            }
                            editor.normalize();
                            let document = editor.document_mut();
                            // Normalizing frees exactly what it took out of the tree: a node that
                            // the tree held is in it still or freed, and every node outside it
                            // stays.
                            let mut attached = alloc::vec![false; document.nodes.len()];
                            for id in document.nodes().descendants(NodeIndex::ROOT) {
                                attached[id.index()] = true;
                            }
                            for id in tree {
                                assert!(
                                    attached[id.index()] || document.nodes().get(id).is_none(),
                                    "seed {}, step {}: {:?} is left detached, not freed",
                                    seed,
                                    step,
                                    id
                                );
                            }
                            for (index, outside) in outside.into_iter().enumerate() {
                                assert!(
                                    !outside || document.nodes.get(NodeIndex::new(index)).is_some(),
                                    "seed {}, step {}: arena index {} is freed",
                                    seed,
                                    step,
                                    index
                                );
                            }
                            // `normalize` checks only the tree it normalized, so the sweep checks
                            // the whole arena, the spellings of detached nodes too.
                            document.validate_storage().unwrap_or_else(|error| {
                                panic!("seed {}, step {}, normalized: {:?}", seed, step, error)
                            });
                            // A tree that an edit attached again, and normalizing removed, is
                            // freed.
                            detached.retain(|&id| document.nodes().get(id).is_some());
                        }
                    }
                    assert_linked(
                        editor.document(),
                        &alloc::format!("seed {seed}, step {step}"),
                    );
                }
                // Ended without committing, so that what the session left detached stays.
                (editor.end(), true)
            });
            document = edited;
            if ended {
                break document;
            }
        };
        // A document built from the edited one's events links its nodes too, as every edited
        // document is one a stream gives (#336).
        let mut builder = DocumentBuilder::with_options(ParseOptions::gfm());
        builder
            .consume(&mut document.events(), usize::MAX)
            .unwrap_or_else(|error| panic!("seed {}, built: {:?}", seed, error));
        builder
            .finish(
                String::from(document.source()),
                base_markdown::MarkdownOptions::default(),
                |built| {
                    assert_linked(built.document(), &alloc::format!("seed {seed}, built"));
                },
            )
            .unwrap();
    });
}
