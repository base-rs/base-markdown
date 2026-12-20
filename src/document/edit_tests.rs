// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

// Random sequences of edits keep each node's `previous` link what the other links make it, as a
// naive recomputation from the parent and sibling links finds it, and the footnote calls counted
// and each node's reach what walks of the document find.

extern crate std;

use super::{Document, NodeId};
use crate::stream::{EventKind, Tag, Target, Text};
use crate::{AstBuilder, FootnotePolicy, InsertOptions, ParseOptions};
use alloc::{borrow::ToOwned, vec, vec::Vec};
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

// Each node's `previous` link as the parent and sibling links make it: none without a parent,
// and otherwise the child before it in its parent's list, or, for the first, the last child.
fn recomputed(document: &Document) -> Vec<Option<NodeId>> {
    let nodes = &document.nodes;
    // Each parent's list of children, and each child's place in it, as they are first needed.
    let mut lists: Vec<Option<Vec<NodeId>>> = vec![None; nodes.len()];
    let mut places = vec![usize::MAX; nodes.len()];
    let mut previous = Vec::with_capacity(nodes.len());
    for index in 0..nodes.len() {
        let Some(parent) = nodes[index].parent else {
            previous.push(None);
            continue;
        };
        let list = lists[parent.index()].get_or_insert_with(|| {
            let list: Vec<NodeId> = document.children(parent).collect();
            for (place, child) in list.iter().enumerate() {
                places[child.index()] = place;
            }
            list
        });
        let place = places[index];
        assert_eq!(
            list.get(place),
            Some(&NodeId::new(index)),
            "a child is in its parent's list"
        );
        previous.push(Some(list[place.checked_sub(1).unwrap_or(list.len() - 1)]));
    }
    previous
}

// Each node's reach as a walk of its ancestors finds it: the containers that restrict what is
// below them among it and its ancestors, up to and including the first that is not phrasing.
fn walked_reach(document: &Document, id: NodeId) -> crate::stream::Reach {
    let mut reach = crate::stream::Reach::default();
    for id in core::iter::successors(Some(id), |id| document.nodes[id.index()].parent) {
        let kind = &document.nodes[id.index()].kind;
        if let EventKind::Start(tag) = kind {
            reach.enter(tag);
        }
        if kind.class() != crate::stream::Class::Phrasing {
            break;
        }
    }
    reach
}

// The `previous` links agree with the other links, and the tree of each node, the index of each
// tree's definitions, the count of its footnote calls and the reach of each node, which the same
// edits keep, with those found again by walks of the document.
fn assert_linked(document: &Document, context: &str) {
    let stored: Vec<Option<NodeId>> = document.nodes.iter().map(|node| node.previous).collect();
    assert_eq!(stored, recomputed(document), "{context}");
    document
        .trees
        .assert_matches(document.source(), &document.nodes, context);
    let reach = |reach: crate::stream::Reach| (reach.link(), reach.cell(), reach.heading());
    for index in 0..document.nodes.len() {
        let id = NodeId::new(index);
        assert_eq!(
            reach(document.reach(id)),
            reach(walked_reach(document, id)),
            "{context}, reach of {id:?}"
        );
    }
}

fn kind(random: &mut Random) -> EventKind<'static> {
    let label = random.pick(&["d", "r", "a", "n"]);
    // A footnote identifier is the label normalized, which is in capitals.
    let identifier = random.pick(&["D", "R", "A", "N"]);
    match random.below(17) {
        0 => EventKind::Start(Tag::Paragraph),
        // A heading of level 3 to 6 holds no break, which one of level 1 or 2 may.
        1 => EventKind::Start(Tag::Heading(if random.below(2) == 0 { 2 } else { 4 })),
        2 => EventKind::Start(Tag::BlockQuote),
        3 => EventKind::Start(Tag::List {
            start: None,
            tight: random.below(2) == 0,
        }),
        4 => EventKind::Start(Tag::Item { checked: None }),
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
fn node(random: &mut Random, document: &Document, detached: &[NodeId], inside: bool) -> NodeId {
    if !detached.is_empty() && (random.below(4) == 0) != inside {
        let id = detached[random.below(detached.len())];
        if !inside {
            return id;
        }
        let tree: Vec<NodeId> = document.descendants(document.tree_of(id)).collect();
        return tree[random.below(tree.len())];
    }
    let attached: Vec<NodeId> = document.descendants(document.root()).collect();
    attached[random.below(attached.len())]
}

// A child of `parent`, or `None` now and then.
fn child(random: &mut Random, document: &Document, parent: NodeId) -> Option<NodeId> {
    let children: Vec<NodeId> = document.children(parent).collect();
    (!children.is_empty() && random.below(5) != 0).then(|| children[random.below(children.len())])
}

// What to copy from: a parsed source, or, now and then, the edited document with a link
// reference definition detached, so that the references it bound are copied as text.
fn insert_source(random: &mut Random, document: &Document) -> Document {
    if random.below(3) != 0 {
        return parse(random.pick(SOURCES));
    }
    let mut source = document.clone();
    let definitions: Vec<NodeId> = source
        .descendants(source.root())
        .filter(|&id| matches!(source.nodes[id.index()].kind, EventKind::Definition { .. }))
        .collect();
    if !definitions.is_empty() {
        let definition = definitions[random.below(definitions.len())];
        source.detach(definition).unwrap();
    }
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

// Edits mostly inside detached trees move subtrees between them, renumbering whichever side of
// each move is smaller.
#[test]
fn random_edits_inside_detached_trees_keep_the_trees() {
    random_edits(edit_seeds(), true);
}

fn random_edits(seeds: usize, inside: bool) {
    let node = |random: &mut Random, document: &Document, detached: &[NodeId]| {
        node(random, document, detached, inside)
    };
    // Each seed draws its own edits, so the seeds are taken on a few threads.
    crate::test_parallel::map(seeds, |index| {
        let seed = index as u64 + 1;
        let mut random = Random(seed * 0x9E37_79B9);
        let mut document = parse(random.pick(SOURCES));
        assert_linked(&document, "parsed");
        let mut detached = Vec::new();
        for step in 0..60 {
            match random.below(12) {
                0 | 1 => {
                    let parent = node(&mut random, &document, &detached);
                    let _ = document.append_child(parent, kind(&mut random));
                }
                2..=4 => {
                    let parent = node(&mut random, &document, &detached);
                    let id = node(&mut random, &document, &detached);
                    let before = child(&mut random, &document, parent);
                    let _ = document.attach(parent, id, before);
                }
                5 => {
                    let id = node(&mut random, &document, &detached);
                    if document.detach(id).is_ok() {
                        detached.push(id);
                    }
                }
                6 => {
                    let id = node(&mut random, &document, &detached);
                    detached.extend(document.extract_children(id).unwrap());
                }
                7 => {
                    let id = node(&mut random, &document, &detached);
                    let _ = document.set_kind(id, kind(&mut random));
                }
                8 => {
                    let parent = node(&mut random, &document, &detached);
                    let after = child(&mut random, &document, parent);
                    let source = insert_source(&mut random, &document);
                    let nodes: Vec<NodeId> = source
                        .children(source.root())
                        .filter(|_| random.below(4) != 0)
                        .collect();
                    let options = InsertOptions {
                        footnotes: FootnotePolicy::Relabel,
                        heading_shift: 0,
                    };
                    let _ = document.insert_from(parent, after, &source, nodes, &options);
                }
                9 => {
                    let parent = node(&mut random, &document, &detached);
                    let replacement = parse(random.pick(SOURCES));
                    let (heading, subsections) = (random.below(2) == 0, random.below(2) == 0);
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
                    let parent = node(&mut random, &document, &detached);
                    let _ = document.parse_children(parent, random.pick(FRAGMENTS));
                }
                _ if inside && random.below(4) != 0 => {
                    let id = node(&mut random, &document, &detached);
                    if document.detach(id).is_ok() {
                        detached.push(id);
                    }
                }
                _ => document.normalize(),
            }
            assert_linked(&document, &alloc::format!("seed {seed}, step {step}"));
        }
        // A document built from the edited one's events, or read back from its JSON, links its nodes
        // too, as every edited document is one a stream and JSON give (#336).
        let mut builder = AstBuilder::with_options(ParseOptions::gfm());
        builder
            .consume(&mut document.events(), usize::MAX)
            .unwrap_or_else(|error| panic!("seed {}, built: {:?}", seed, error));
        let built = builder.finish(document.source().to_owned()).unwrap();
        assert_linked(&built, &alloc::format!("seed {seed}, built"));
        #[cfg(feature = "serde")]
        {
            let json = serde_json::to_string(&document).unwrap();
            let read = serde_json::from_str::<Document>(&json)
                .unwrap_or_else(|error| panic!("seed {}, deserialized: {}", seed, error));
            assert_linked(&read, &alloc::format!("seed {seed}, deserialized"));
        }
    });
}

// Taking a detached tree apart, one node at a time in a random order, renumbers each node only
// when it ends in a tree at most half as large, so the nodes walked and renumbered are at most a
// few times `n log n`: of a wide tree of shallow blocks, and of a deep nest, of which renumbering
// each subtree detached would take time quadratic in its depth.
#[test]
fn taking_a_tree_apart_in_any_order_takes_n_log_n() {
    let mut wide = alloc::string::String::new();
    for index in 0..300 {
        wide.push_str(match index % 4 {
            0 => "- a *b* [^n]\n  > c\n  > - d\n",
            1 => "> e **f** g\n>\n> 1. h\n",
            2 => "\n[^n]: i *j*\n\n",
            _ => "k\n\n",
        });
    }
    let deep = "*a [^n] ".repeat(800) + "b" + &"*".repeat(800) + "\n\n[^n]: x\n";
    for (source, container) in [(wide.as_str(), true), (deep.as_str(), false)] {
        // Seed 0 takes the tree apart in preorder, from the outside in.
        for seed in 0..=4 {
            let mut random = Random(seed * 0x9E37_79B9);
            let mut document = parse(source);
            let root = document.root();
            // The tree to take apart: a block quote holding the document's blocks, or the
            // outermost emphasis of the nest.
            let tree = if container {
                let quote = document
                    .append_child(root, EventKind::Start(Tag::BlockQuote))
                    .unwrap();
                for child in document.children(root).collect::<Vec<_>>() {
                    if child != quote && document.attach(quote, child, None).is_err() {
                        document.detach(child).unwrap();
                    }
                }
                quote
            } else {
                let paragraph = document.children(root).next().unwrap();
                document.children(paragraph).next().unwrap()
            };
            document.detach(tree).unwrap();
            let mut ids: Vec<NodeId> = document.descendants(tree).skip(1).collect();
            let n = ids.len() + 1;
            if seed != 0 {
                for at in (1..ids.len()).rev() {
                    ids.swap(at, random.below(at + 1));
                }
            }
            document.trees.work = 0;
            for id in ids {
                document.detach(id).unwrap();
            }
            assert_linked(&document, "taken apart");
            let log = usize::try_from(usize::BITS - n.leading_zeros()).unwrap();
            let work = document.trees.work;
            std::eprintln!(
                "{n} nodes: {work} walked and renumbered, n log n = {}",
                n * log
            );
            assert!(work <= 3 * n * log, "{} for {} nodes", work, n);
        }
    }
}

// A footnote definition that becomes the root of its tree binds its identifier there, before the
// definitions of it nested in it, which ended first while it was not the root: so when it is
// detached as the larger side, the rest of its tree renumbered, it is put first of its key, as a
// fresh index puts it.
#[test]
fn a_footnote_definition_detached_as_the_larger_side_binds_its_identifier() {
    let source = "> x\n>\n> [^n]: outer [^n]\n>\n>     [^n]: inner\n>\n>     more\n";
    let mut document = parse(source);
    let quote = document.children(document.root()).next().unwrap();
    document.detach(quote).unwrap();
    let outer = document
        .descendants(quote)
        .find(|&id| {
            matches!(
                document.nodes[id.index()].kind,
                EventKind::Start(Tag::FootnoteDefinition { .. })
            )
        })
        .unwrap();
    // The outer definition and what it holds outnumber the rest of the quote.
    assert!(document.descendants(outer).count() * 2 > document.descendants(quote).count());
    document.detach(outer).unwrap();
    assert_linked(&document, "detached");
    assert_eq!(document.tree_of(outer), outer);
    let mut html = alloc::string::String::new();
    document
        .render_node(outer, &crate::CompileOptions::default(), &mut html)
        .unwrap();
    document.normalize();
    assert_linked(&document, "normalized");
    let kept = document
        .descendants(outer)
        .filter(|&id| {
            matches!(
                document.nodes[id.index()].kind,
                EventKind::Start(Tag::FootnoteDefinition { .. })
            )
        })
        .collect::<Vec<_>>();
    // The root binds, and the nested definition stays as its copy.
    assert_eq!(kept.len(), 2);
    assert_eq!(kept[0], outer);
}

// Attaching part of a detached tree to another detached tree, when the part is larger than the
// tree it joins and the rest of the tree it leaves, renumbers those two and keeps the part's
// number, so its references and calls stay bound to what binds them in its new tree.
#[test]
fn a_larger_part_of_a_detached_tree_attached_to_another_keeps_its_number() {
    let source = "> a\n>\n> b *c* *d* *e* *f* [r] [^n]\n\n[r]: /u\n\n[^n]: note\n";
    let mut document = parse(source);
    let root = document.root();
    let quote = document.children(root).next().unwrap();
    document.detach(quote).unwrap();
    let part = document.children(quote).nth(2).unwrap();
    let target = document
        .append_child(root, EventKind::Start(Tag::BlockQuote))
        .unwrap();
    document.detach(target).unwrap();
    // The part outnumbers the tree it joins and the rest of the quote together.
    assert!(
        document.descendants(part).count()
            > document.descendants(target).count() + document.descendants(quote).count()
                - document.descendants(part).count()
    );
    document.attach(target, part, None).unwrap();
    assert_linked(&document, "attached");
    assert_eq!(document.tree_of(part), target);
    assert_eq!(document.tree_of(quote), quote);
    // Its tree defines neither name, so they read back as text.
    let mut html = alloc::string::String::new();
    document
        .render_node(target, &crate::CompileOptions::default(), &mut html)
        .unwrap();
    assert!(html.contains("[r]"), "{}", html);
    document.normalize();
    assert_linked(&document, "normalized");
}

// The names that detached trees empty are kept for reuse, but only so many, so that moving many
// subtrees with calls out and back allocates no more than once each, and keeps little.
#[test]
fn emptied_names_are_kept_for_reuse_up_to_a_bound() {
    let mut document = parse(&("p [^n]\n\n".repeat(40) + "[^n]: note\n"));
    let root = document.root();
    let paragraphs: Vec<NodeId> = document
        .children(root)
        .filter(|&id| {
            matches!(
                document.nodes[id.index()].kind,
                EventKind::Start(Tag::Paragraph { .. })
            )
        })
        .collect();
    for &id in &paragraphs {
        document.detach(id).unwrap();
    }
    assert!(document.trees.pool.is_empty());
    for &id in &paragraphs {
        document.attach(root, id, None).unwrap();
    }
    assert_eq!(document.trees.pool.len(), crate::bindings::POOLED);
    assert_linked(&document, "reattached");
}
