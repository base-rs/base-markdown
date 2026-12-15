// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

// Random sequences of edits keep each node's `previous` link what the other links make it, as a
// naive recomputation from the parent and sibling links finds it, and the footnote calls counted
// and each node's reach what walks of the document find.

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

// The `previous` links agree with the other links, and the count of footnote calls and the reach
// of each node, which the same edits keep, with walks of the document.
fn assert_linked(document: &Document, context: &str) {
    let stored: Vec<Option<NodeId>> = document.nodes.iter().map(|node| node.previous).collect();
    assert_eq!(stored, recomputed(document), "{context}");
    let walked =
        crate::bindings::Calls::of_tree(document.source(), &document.nodes, document.root());
    assert_eq!(document.calls.counts(), walked.counts(), "{context}");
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
        0 => EventKind::Start(Tag::Paragraph { tight: false }),
        // A heading of level 3 to 6 holds no break, which one of level 1 or 2 may.
        1 => EventKind::Start(Tag::Heading(if random.below(2) == 0 { 2 } else { 4 })),
        2 => EventKind::Start(Tag::BlockQuote),
        3 => EventKind::Start(Tag::List {
            start: None,
            tight: random.below(2) == 0,
        }),
        4 => EventKind::Start(Tag::Item {
            block_end: random.below(2) == 0,
            checked: None,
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
        15 => EventKind::Start(Tag::TableCell {
            alignment: crate::AlignKind::None,
            header: random.below(2) == 0,
        }),
        _ => EventKind::Rule,
    }
}

// A node of the attached document, or now and then one that was detached.
fn node(random: &mut Random, document: &Document, detached: &[NodeId]) -> NodeId {
    if !detached.is_empty() && random.below(4) == 0 {
        return detached[random.below(detached.len())];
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

#[test]
fn random_edits_keep_the_previous_links() {
    for seed in 1..=400 {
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
                _ => document.normalize(),
            }
            assert_linked(&document, &alloc::format!("seed {seed}, step {step}"));
        }
        // A document built from the edited one's events links its nodes too. Some edited
        // documents nest what a stream cannot, as they do not read back from JSON either (#336).
        let mut builder = AstBuilder::with_options(ParseOptions::gfm());
        if builder.consume(&mut document.events(), usize::MAX).is_ok() {
            let built = builder.finish(document.source().to_owned()).unwrap();
            assert_linked(&built, &alloc::format!("seed {seed}, built"));
        }
        #[cfg(feature = "serde")]
        {
            let json = serde_json::to_string(&document).unwrap();
            // Some edited documents do not read back (#336).
            if let Ok(read) = serde_json::from_str::<Document>(&json) {
                assert_linked(&read, &alloc::format!("seed {seed}, deserialized"));
            }
        }
    }
}
