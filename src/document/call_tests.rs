// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

// Random sequences of edits keep the count of the attached document's footnote calls by
// identifier what a walk of the document finds.

use super::{Document, NodeId};
use crate::stream::{EventKind, Tag, Target, Text};
use crate::{AstBuilder, FootnotePolicy, InsertOptions, ParseOptions};
use alloc::{borrow::ToOwned, vec::Vec};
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
    "[r] [^n] [^f]\n\n# A\n\nOld.[^n]\n\n[r]: /a\n\n[^n]: Old.\n\n[^f]: F.\n\n# B\n\nb [^f]\n",
    "# A\n\nNew.[^n] [^f]\n\n[^n]: New.\n\n[^f]: G.\n",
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

// Whether the document's count of each tree's footnote calls, with the tree of each node and the
// index of each tree's definitions, is what a walk of each tree finds.
fn assert_counted(document: &Document, context: &str) {
    document
        .trees
        .assert_matches(document.source(), &document.nodes, context);
}

fn kind(random: &mut Random) -> EventKind<'static> {
    let label = random.pick(&["d", "r", "a", "n", "z"]);
    // A footnote identifier is the label normalized, which is in capitals.
    let identifier = random.pick(&["A", "N", "Z"]);
    match random.below(16) {
        0 => EventKind::Start(Tag::Paragraph),
        1 => EventKind::Start(Tag::Heading(2)),
        2 => EventKind::Start(Tag::BlockQuote),
        3 => EventKind::Start(Tag::List {
            start: None,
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

// What to copy from: a parsed source, or, now and then, the edited document with a definition or
// footnote definition detached, so that the references or calls it bound are copied as text.
fn insert_source(random: &mut Random, document: &Document) -> Document {
    if random.below(3) != 0 {
        return parse(random.pick(SOURCES));
    }
    let mut source = document.clone();
    let definitions: Vec<NodeId> = source
        .descendants(source.root())
        .filter(|&id| {
            matches!(
                source.nodes[id.index()].kind,
                EventKind::Definition { .. } | EventKind::Start(Tag::FootnoteDefinition { .. })
            )
        })
        .collect();
    if !definitions.is_empty() {
        let definition = definitions[random.below(definitions.len())];
        source.detach(definition).unwrap();
    }
    source
}

#[test]
fn random_edits_keep_the_calls_counted() {
    // Each seed draws its own edits, so the seeds are taken on a few threads.
    crate::test_parallel::map(super::edit_tests::edit_seeds(), |index| {
        let seed = index as u64 + 1;
        let mut random = Random(seed * 0x9E37_79B9);
        let mut document = parse(random.pick(SOURCES));
        assert_counted(&document, "parsed");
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
                    // A call given another identifier.
                    let calls: Vec<NodeId> = document
                        .descendants(document.root())
                        .filter(|&id| {
                            matches!(
                                document.nodes[id.index()].kind,
                                EventKind::FootnoteReference { .. }
                            )
                        })
                        .collect();
                    if !calls.is_empty() {
                        let call = calls[random.below(calls.len())];
                        let identifier = Text::Literal(random.pick(&["A", "N", "Z"]));
                        let call_kind = EventKind::FootnoteReference {
                            identifier,
                            label: None,
                        };
                        let _ = document.set_kind(call, call_kind);
                    }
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
            assert_counted(&document, &alloc::format!("seed {seed}, step {step}"));
        }
        // A document built from the edited one's events, or read back from its JSON, counts its calls
        // too, as every edited document is one a stream and JSON give (#336).
        let mut builder = AstBuilder::with_options(ParseOptions::gfm());
        builder
            .consume(&mut document.events(), usize::MAX)
            .unwrap_or_else(|error| panic!("seed {}, built: {:?}", seed, error));
        let built = builder.finish(document.source().to_owned()).unwrap();
        assert_counted(&built, &alloc::format!("seed {seed}, built"));
        #[cfg(feature = "serde")]
        {
            let json = serde_json::to_string(&document).unwrap();
            let read = serde_json::from_str::<Document>(&json)
                .unwrap_or_else(|error| panic!("seed {}, deserialized: {}", seed, error));
            assert_counted(&read, &alloc::format!("seed {seed}, deserialized"));
        }
    });
}
