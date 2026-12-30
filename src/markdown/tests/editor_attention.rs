// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! The tests of `tests/editor_attention.rs` that write a tree that is not normalized (`super`).

#[allow(unused_imports)]
use super::{as_built, built, unsettled};
use crate::support;
use crate::tests::helpers::editor_attention::{
    blocks, built_calls_in_links, paragraph_of, snapshot, text, visible, Kind, Visible, ATTENTION,
};
use base_markdown::stream::{EventKind, Reference, Tag, Target, Text};
use base_markdown::{
    Document, Editor, LineWrapping, MarkdownOptions, NodeId, NodeRef, ParseOptions, ReferenceKind,
    ViewResolution,
};
use std::collections::BTreeMap;
use support::corpus::{self, Random};
use support::normalized;
use support::round_trip::{round_trip, Outcome};
use support::session::edit;

#[test]
fn attention_on_a_range_refuses_or_gives_what_the_oracle_expects() {
    let mut tally = Tally::default();
    let corpora = [
        corpus::REALISTIC,
        corpus::EDGE,
        corpus::STRIKE,
        corpus::LANGUAGE,
        corpus::BLOCKY,
        corpus::HTML,
        ATTENTION,
    ];
    for seed in 0..900u64 {
        let mut random = Random(seed * 2 + 1);
        let options = random.parse_options();
        let pieces = corpora[seed as usize % corpora.len()];
        let source = random.concatenate(pieces, 8);
        let document = Document::parse(source, &options).unwrap();
        sweep(&document, &mut random, &mut tally);
    }
    // Documents of attention alone, for the operations that take it out.
    for seed in 0..600u64 {
        let mut random = Random(seed * 2 + 2);
        let options = random.parse_options();
        let source = random.concatenate(ATTENTION, 10);
        let document = Document::parse(source, &options).unwrap();
        sweep(&document, &mut random, &mut tally);
    }
    // Built trees: footnote calls inside links, and references that nothing binds.
    for (seed, build) in [
        (|| built_calls_in_links(|editor| as_built(editor.view()))) as fn() -> Document<String>,
        built_unbound_references,
    ]
    .iter()
    .enumerate()
    {
        sweep(&build(), &mut Random(seed as u64 + 7), &mut tally);
    }
    eprintln!(
        "changed {}, taken out {}, spaced {}, refused {:?}",
        tally.changed, tally.taken_out, tally.spaced, tally.refused
    );
    assert!(tally.changed > 1000, "{} changed", tally.changed);
    assert!(tally.taken_out > 1000, "{} taken out", tally.taken_out);
    // Some operations leave a first line that would read as another block, which the commit
    // spaces rather than the operation refusing, decided by the maintainer on 2026-12-30.
    assert!(tally.spaced > 0, "{} spaced", tally.spaced);
}

#[derive(Default)]
struct Tally {
    changed: usize,
    // The operations that took attention out of a character of their range.
    taken_out: usize,
    // The commits that gave a block a leading space (`FirstLineReadsAsBlock`).
    spaced: usize,
    refused: BTreeMap<&'static str, usize>,
}

// Each block of `document` and ranges of it, as parsed and as normalized, under the default
// options and with unwrapping, for each kind of attention.
fn sweep(document: &Document<String>, random: &mut Random, tally: &mut Tally) {
    let normalized = normalized(document.clone());
    let unwrap = MarkdownOptions {
        line_wrapping: LineWrapping::Unwrap,
        ..MarkdownOptions::default()
    };
    for (document, normal) in [(document, false), (&normalized, true)] {
        // The blocks' visible text is read in a session, which `check` opens again for each
        // operation.
        edit(document.clone(), |reader| {
            for (position, block) in blocks(&reader).into_iter().enumerate() {
                let length = visible(&reader.view().resolve(), block).len();
                let mut ranges = Vec::new();
                if length <= 8 {
                    for start in 0..=length {
                        ranges.extend((start..=length + 1).map(|end| start..end));
                    }
                } else {
                    for _ in 0..12 {
                        let start = random.below(length);
                        ranges.push(start..start + 1 + random.below(length - start));
                    }
                }
                for range in ranges {
                    let kind = KINDS[random.below(KINDS.len())];
                    let options = if random.below(2) == 0 {
                        &unwrap
                    } else {
                        &MarkdownOptions::default()
                    };
                    check(document, normal, options, kind, position, range, tally);
                }
            }
        });
    }
}

// `see [a] and [b][c] and [d][]`, none of them bound, as nodes.
fn built_unbound_references() -> Document<String> {
    let document = Document::parse(String::from("x\n"), &ParseOptions::default()).unwrap();
    edit(document, |mut editor| {
        let paragraph = paragraph_of(&mut editor);
        text(&mut editor, paragraph, "see ");
        for (index, &(kind, children, label)) in [
            (ReferenceKind::Shortcut, "a", "a"),
            (ReferenceKind::Full, "b", "c"),
            (ReferenceKind::Collapsed, "d", "d"),
        ]
        .iter()
        .enumerate()
        {
            if index > 0 {
                text(&mut editor, paragraph, " and ");
            }
            let reference = Target::Reference(Box::new(Reference {
                kind,
                label: Text::Literal(label),
            }));
            let link = editor
                .append_child(paragraph, EventKind::Start(Tag::Link(reference)))
                .unwrap();
            text(&mut editor, link, children);
        }
        as_built(editor.view())
    })
}

const KINDS: [Kind; 6] = [
    Kind::Emphasis,
    Kind::Strong,
    Kind::Strike,
    Kind::Unemphasis,
    Kind::Unstrong,
    Kind::Unstrike,
];

// The blocks of a committed document that hold phrasing, in document order, as `blocks` gives a
// session's.
fn committed_blocks(document: &Document<String>) -> Vec<NodeRef<'_>> {
    document
        .root()
        .descendants()
        .filter(|node| {
            matches!(
                node.kind(),
                EventKind::Start(Tag::Paragraph | Tag::Heading(_) | Tag::TableCell)
            )
        })
        .collect()
}

// Check one operation on a clone of `document`, on its block at `position` among its blocks
// (`blocks`), against the oracle.
fn check(
    document: &Document<String>,
    normalized: bool,
    options: &MarkdownOptions,
    kind: Kind,
    position: usize,
    range: std::ops::Range<usize>,
    tally: &mut Tally,
) {
    let block = committed_blocks(document)[position];
    let context = format!(
        "{:?} {:?} {:?} {:?} in {:?}",
        kind,
        range,
        options.line_wrapping,
        block,
        document.source()
    );
    let edited = document.clone();
    edited.edit(options.clone(), |mut editor| {
        let before_snapshot = snapshot(&editor);
        let session_block = blocks(&editor)[position];
        let others: Vec<_> = blocks(&editor)
            .into_iter()
            .filter(|&id| id != session_block)
            .collect();
        let (before, before_others) = {
            let resolution = editor.resolution();
            let others: Vec<_> = others.iter().map(|&id| events(&resolution, id)).collect();
            (visible(&resolution, session_block), others)
        };
        match kind.apply(&mut editor, session_block, range.clone()) {
            Err(refusal) => {
                let mut rule = refusal.message.rule_id;
                if rule == "unwritable-node" {
                    rule = known_unwritable(document, block, options)
                        .unwrap_or_else(|| panic!("{} refused {}", context, refusal));
                }
                *tally.refused.entry(rule).or_default() += 1;
                assert_eq!(snapshot(&editor.view()), before_snapshot, "{}", context);
                assert_bindings(&mut editor, &context);
            }
            Ok(()) => {
                tally.changed += 1;
                let resolution = editor.resolution();
                let after = visible(&resolution, session_block);
                // The characters, not whether each is syntax: a shortcut that nothing binds, left
                // directly before a link, a footnote call or another reference, becomes text, which
                // renders the same.
                let text = |visible: &[Visible]| -> Vec<char> {
                    visible.iter().map(|v| v.character).collect()
                };
                assert_eq!(text(&after), text(&before), "visible text {}", context);
                let (index, removes) = (kind.index(), kind.removes());
                for (at, (old, new)) in before.iter().zip(&after).enumerate() {
                    // Merging normalizes the block's phrasing, which moves whitespace and breaks out
                    // of attention's edges, so in a block that is not normalized attention can lose
                    // them; in a normalized one it has none to lose. Taking attention out of a range
                    // leaves whitespace at the new edges of spans, next to the range or where a span
                    // ends at a link that the range cuts, which loses it too.
                    let blank = new.character.is_whitespace();
                    let inside = range.contains(&at);
                    for other in 0..3 {
                        let lost = old.attention[other] && !new.attention[other];
                        let edge = blank && at_edge(&after, at, other);
                        let may_lose = if removes && other == index {
                            inside || edge
                        } else {
                            edge && !normalized
                        };
                        assert!(!lost || may_lose, "{} at {} lost {}", context, at, other);
                        let gained = !old.attention[other] && new.attention[other];
                        assert!(
                            !gained || (!removes && other == index && inside),
                            "{} at {} gained {}",
                            context,
                            at,
                            other
                        );
                    }
                    if inside && !removes && !new.syntax && !blank {
                        assert!(new.attention[index], "{} at {} not covered", context, at);
                    }
                    if inside && removes {
                        assert!(!new.attention[index], "{} at {} not taken out", context, at);
                    }
                }
                if removes
                    && range
                        .clone()
                        .any(|at| before.get(at).is_some_and(|v| v.attention[index]))
                {
                    tally.taken_out += 1;
                }
                let now: Vec<_> = others.iter().map(|&id| events(&resolution, id)).collect();
                assert_eq!(now, before_others, "other blocks {}", context);
                assert_bindings(&mut editor, &context);
                let before_commit = attached(editor.view().root());
                let kinds_before = attached_kinds(editor.view().root());
                let (edited, spaced) = support::session::commit_spaced(editor);
                tally.spaced += usize::from(spaced);
                // The committed document writes, as it did where it did before.
                if base_markdown::to_markdown_with_options(document, options).is_ok() {
                    let written = base_markdown::to_markdown_with_options(&edited, options);
                    assert!(written.is_ok(), "{} unwritable {:?}", context, written);
                }
                if normalized {
                    // The commit normalizes, and changes nothing of the attached tree but its lists'
                    // spacing and the leading space it gives a block whose first line would read
                    // as another block, as an operation on a normalized document leaves it
                    // normalized but for those.
                    if spaced {
                        // The tree but for one text of a space, which the commit added, as the
                        // links of every node after it move.
                        let kinds = attached_kinds(edited.root());
                        let space = (0..kinds.len()).find(|&at| {
                            kinds[at].starts_with("Text(")
                                && kinds[at].ends_with("(\" \"))")
                                && kinds[..at]
                                    .iter()
                                    .chain(&kinds[at + 1..])
                                    .eq(kinds_before.iter())
                        });
                        assert!(space.is_some(), "{} spaced {:?}", context, kinds);
                    } else {
                        let after_commit = attached(edited.root());
                        assert_eq!(after_commit, before_commit, "{} not normalized", context);
                    }
                    if matches!(round_trip(document.clone(), options, false), Outcome::Pass) {
                        match round_trip(edited, options, false) {
                            Outcome::Pass => {}
                            Outcome::Fail(failure) => {
                                panic!("{} round trip {}", context, failure.kind)
                            }
                            Outcome::Unwritable(message) => {
                                panic!("{} round trip {}", context, message)
                            }
                            Outcome::Rejected => panic!("{} round trip rejected", context),
                        }
                    }
                }
            }
        }
    });
}

// Whether the whitespace at `at` of `visible` is at an edge of a span of attention of kind
// `index`: the run of whitespace around it has the block's edge, a character without that
// attention, or two different spans of it on its two sides.
fn at_edge(visible: &[Visible], at: usize, index: usize) -> bool {
    let blank = |v: &&Visible| v.character.is_whitespace();
    let before = visible[..at].iter().rev().find(|v| !blank(v));
    let after = visible[at..].iter().find(|v| !blank(v));
    match (before, after) {
        (Some(before), Some(after)) => {
            !before.attention[index]
                || !after.attention[index]
                || before.span[index] != after.span[index]
        }
        _ => true,
    }
}

fn events<'id>(resolution: &ViewResolution<'_, 'id, String>, id: NodeId<'id>) -> String {
    let events: Vec<_> = resolution.node(id).unwrap().subtree_events().collect();
    format!("{:?}", events)
}

// What each node of the attached document leads to and holds, which the editor's bindings give
// as a fresh resolution does.
fn assert_bindings(editor: &mut Editor<'_, String>, context: &str) {
    let document = editor.view();
    let ids: Vec<_> = document
        .root()
        .descendants()
        .map(|node| node.id())
        .collect();
    let fresh: Vec<_> = {
        let resolution = document.resolve();
        ids.iter()
            .map(|&id| {
                format!(
                    "{:?} {}",
                    resolution.node(id).unwrap().destination(),
                    events(&resolution, id)
                )
            })
            .collect()
    };
    let resolution = editor.resolution();
    let kept: Vec<_> = ids
        .iter()
        .map(|&id| {
            format!(
                "{:?} {}",
                resolution.node(id).unwrap().destination(),
                events(&resolution, id)
            )
        })
        .collect();
    assert_eq!(kept, fresh, "bindings {}", context);
}

// Why `block` can have no spelling with attention in it, or out of it, where it is a reason the
// design knows: it has none under `options` already, as a footnote call in a link, or it holds
// inline code with a language (contract 3.3). A first line that taking attention out leaves
// starting another block is no reason, as the commit gives such a block a leading space
// (`FirstLineReadsAsBlock`), decided by the maintainer on 2026-12-30. A shortcut or collapsed
// reference that nothing binds, whose label is its text, holds attention whole or is refused
// before the write (`end-inside`).
fn known_unwritable(
    document: &Document<String>,
    block: NodeRef<'_>,
    options: &MarkdownOptions,
) -> Option<&'static str> {
    let resolution = document.resolve();
    if resolution
        .at(block)
        .unwrap()
        .to_markdown_node(options)
        .is_err()
    {
        return Some("unwritable before");
    }
    let kinds = |node: NodeRef<'_>| match node.kind() {
        EventKind::Code {
            language: Some(_), ..
        } => Some("code with a language"),
        _ => None,
    };
    let mut found: Vec<_> = block.descendants().filter_map(kinds).collect();
    found.sort_unstable();
    found.first().copied()
}

// Each node of the attached tree that `root` holds, a committed document's or a session's, with
// its links, span, kind and spelling, but its lists' spacing, which normalizing can change where
// an operation on a normalized document leaves the rest as it is: the old children that the
// operation frees are not in it. A node prints alike for both, as `support::session::tree_state`
// prints it.
fn attached<B, S: AsRef<str>>(root: NodeRef<'_, B, S>) -> Vec<String> {
    crate::support::session::tree_state_by(root, |kind| match kind {
        EventKind::Start(Tag::List { start, .. }) => EventKind::Start(Tag::List {
            start: *start,
            tight: true,
        }),
        EventKind::Start(Tag::Item { checked, .. }) => EventKind::Start(Tag::Item {
            checked: *checked,
            spread: false,
        }),
        kind => kind.clone(),
    })
}

// The kinds of the nodes of the tree under `root`, in document order, as `attached` gives them.
fn attached_kinds<B, S: AsRef<str>>(root: NodeRef<'_, B, S>) -> Vec<String> {
    root.descendants()
        .map(|node| match node.kind() {
            EventKind::Start(Tag::List { start, .. }) => format!("List({:?})", start),
            EventKind::Start(Tag::Item { checked, .. }) => format!("Item({:?})", checked),
            kind => format!("{:?}", kind),
        })
        .collect()
}

// What only these tests ask of a kind of operation, which the integration tests share
// (`tests/helpers/editor_attention.rs`).
impl Kind {
    // The kind of attention, as `visible` indexes it.
    fn index(self) -> usize {
        self as usize % 3
    }

    // Whether the operation takes attention out.
    fn removes(self) -> bool {
        self as usize >= 3
    }
}
