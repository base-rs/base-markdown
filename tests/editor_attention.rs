// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

// Attention on a range of a block's visible text (`design/semantic-api.md`). Over the blocks of
// corpus documents, parsed and normalized, and every range of a small block or random ranges of a
// larger one, an operation either refuses, changing nothing, or changes the block so that it
// writes, its visible text stays, the attention of its kind gains the range but for whitespace and
// syntax, and no other attention or block changes, by an oracle over the block's events; and a
// normalized document stays normalized and reads back as itself.

mod support;

use base_markdown::stream::{Event, EventKind, Reference, Tag, Target, Text};
use base_markdown::{
    to_markdown_node, Document, Editor, LineWrapping, MarkdownOptions, NodeId, ParseOptions,
    ReferenceKind, Refusal, Resolution,
};
use std::collections::BTreeMap;
use support::corpus::{self, Random};
use support::round_trip::{round_trip, Outcome};
use support::unchanged_by_normalize;

// A character of a block's visible text, with the attention around it, emphasis, strong and
// strikethrough, and whether it is the syntax of a reference that nothing binds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Visible {
    character: char,
    attention: [bool; 3],
    syntax: bool,
}

fn attention_index(tag: &Tag<'_>) -> Option<usize> {
    match tag {
        Tag::Emphasis => Some(0),
        Tag::Strong => Some(1),
        Tag::Delete => Some(2),
        _ => None,
    }
}

// The visible text of `block`, by walking its tree and its events in step: each node starts with
// an event, a container's start and end, or for a reference that nothing binds the text of its
// brackets in their place, which marks them as syntax. Text and inline code count each character,
// a break one, and an image, inline HTML and a footnote call that renders a number one each; a
// footnote call inside a link renders as its text.
fn visible<S: AsRef<str>>(resolution: &Resolution<'_, S>, block: NodeId) -> Vec<Visible> {
    let document = resolution.document();
    let source = document.source();
    let resolve = |value: &Text<'_>| value.resolve(source).unwrap().to_owned();
    let mut events = resolution.subtree_events(block).map(Result::unwrap);
    let mut next = || -> Event<'_> { events.next().expect("an event for each node") };
    assert!(matches!(next().kind, EventKind::Start(_)));
    let mut output = Vec::new();
    let mut depth = [0usize; 3];
    let (mut links, mut images) = (0usize, 0usize);
    let mut work: Vec<(NodeId, bool)> = document.children(block).map(|id| (id, false)).collect();
    work.reverse();
    while let Some((id, leaving)) = work.pop() {
        let event = next();
        let push = |output: &mut Vec<Visible>, value: &str, syntax: bool| {
            if images == 0 {
                let attention = depth.map(|depth| depth > 0);
                output.extend(value.chars().map(|character| Visible {
                    character,
                    attention,
                    syntax,
                }));
            }
        };
        if leaving {
            match &event.kind {
                EventKind::Text(close) => push(&mut output, &resolve(close), true),
                EventKind::End(_) => match &document.node(id).unwrap().kind {
                    EventKind::Start(tag) => match (tag, attention_index(tag)) {
                        (_, Some(index)) => depth[index] -= 1,
                        (Tag::Link(_), _) => links -= 1,
                        (Tag::Image(_), _) => images -= 1,
                        _ => {}
                    },
                    _ => unreachable!(),
                },
                other => panic!("{:?} closes a node", other),
            }
            continue;
        }
        let node = &document.node(id).unwrap().kind;
        match (&event.kind, node) {
            // The opening bracket of a reference that nothing binds.
            (EventKind::Text(open), EventKind::Start(_)) => {
                push(&mut output, &resolve(open), true);
                work.push((id, true));
            }
            (EventKind::Text(value), _) | (EventKind::Code { value, .. }, _) => {
                push(&mut output, &resolve(value), false)
            }
            (EventKind::SoftBreak(_) | EventKind::HardBreak, _) => push(&mut output, "\n", false),
            (EventKind::FootnoteReference { identifier, label }, _) if links > 0 => {
                let label = resolve(label.as_ref().unwrap_or(identifier));
                push(&mut output, &format!("[^{}]", label), false)
            }
            (EventKind::Start(tag), _) => {
                match (tag, attention_index(tag)) {
                    (_, Some(index)) => depth[index] += 1,
                    (Tag::Link(_), _) => links += 1,
                    (Tag::Image(_), _) => {
                        push(&mut output, "\u{fffc}", false);
                        images += 1;
                    }
                    _ => {}
                }
                work.push((id, true));
            }
            _ => push(&mut output, "\u{fffc}", false),
        }
        let at = work.len();
        work.extend(document.children(id).map(|child| (child, false)));
        work[at..].reverse();
    }
    output
}

// Every node of the arena, its kind, span and links, which a refused operation leaves as they
// were.
fn snapshot<S: AsRef<str>>(document: &Document<S>) -> Vec<String> {
    document
        .nodes()
        .iter()
        .map(|node| {
            format!(
                "{:?} {:?} {:?} {:?} {:?}",
                node.kind,
                node.span,
                node.parent(),
                node.first_child(),
                node.next_sibling()
            )
        })
        .collect()
}

// The blocks that hold phrasing, in document order.
fn blocks<S: AsRef<str>>(document: &Document<S>) -> Vec<NodeId> {
    document
        .descendants(document.root())
        .filter(|&id| {
            matches!(
                document.node(id).unwrap().kind,
                EventKind::Start(Tag::Paragraph | Tag::Heading(_) | Tag::TableCell)
            )
        })
        .collect()
}

fn events<S: AsRef<str>>(resolution: &Resolution<'_, S>, id: NodeId) -> String {
    let events: Vec<_> = resolution.subtree_events(id).collect();
    format!("{:?}", events)
}

// What each node of the attached document leads to and holds, which the editor's bindings give
// as a fresh resolution does.
fn assert_bindings(editor: &mut Editor<'_, String>, context: &str) {
    let document = editor.document();
    let ids: Vec<_> = document.descendants(document.root()).collect();
    let fresh: Vec<_> = {
        let resolution = document.resolve();
        ids.iter()
            .map(|&id| {
                format!(
                    "{:?} {}",
                    resolution.destination(id),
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
                resolution.destination(id),
                events(&resolution, id)
            )
        })
        .collect();
    assert_eq!(kept, fresh, "bindings {}", context);
}

#[derive(Clone, Copy, Debug)]
enum Kind {
    Emphasis,
    Strong,
    Strike,
}

impl Kind {
    fn apply(
        self,
        editor: &mut Editor<'_, String>,
        block: NodeId,
        range: std::ops::Range<usize>,
    ) -> Result<(), Refusal> {
        match self {
            Kind::Emphasis => editor.emphasize(block, range),
            Kind::Strong => editor.strong(block, range),
            Kind::Strike => editor.strike(block, range),
        }
    }

    fn index(self) -> usize {
        self as usize
    }
}

// Why `block` can have no spelling with attention in it, where it is a reason the design knows:
// it has none under `options` already, as a footnote call in a link; or it holds inline code with
// a language (contract 3.3). A shortcut or collapsed reference that nothing binds, whose label is
// its text, holds attention whole or is refused before the write (`end-inside`).
fn known_unwritable(
    document: &Document<String>,
    block: NodeId,
    options: &MarkdownOptions,
) -> Option<&'static str> {
    let resolution = document.resolve();
    if to_markdown_node(&resolution, block, options).is_err() {
        return Some("unwritable before");
    }
    let kinds = |id: NodeId| match &document.node(id).unwrap().kind {
        EventKind::Code {
            language: Some(_), ..
        } => Some("code with a language"),
        _ => None,
    };
    let mut found: Vec<_> = document.descendants(block).filter_map(kinds).collect();
    found.sort_unstable();
    found.first().copied()
}

#[derive(Default)]
struct Tally {
    changed: usize,
    refused: BTreeMap<&'static str, usize>,
}

// Check one operation on a clone of `document` against the oracle.
fn check(
    document: &Document<String>,
    normalized: bool,
    options: &MarkdownOptions,
    kind: Kind,
    block: NodeId,
    range: std::ops::Range<usize>,
    tally: &mut Tally,
) {
    let context = format!(
        "{:?} {:?} {:?} {:?} in {:?}",
        kind,
        range,
        options.line_wrapping,
        block,
        document.source()
    );
    let mut edited = document.clone();
    let before_snapshot = snapshot(&edited);
    let others: Vec<_> = blocks(&edited)
        .into_iter()
        .filter(|&id| id != block)
        .collect();
    let mut editor = edited.edit(options.clone());
    let (before, before_others) = {
        let resolution = editor.resolution();
        let others: Vec<_> = others.iter().map(|&id| events(&resolution, id)).collect();
        (visible(&resolution, block), others)
    };
    match kind.apply(&mut editor, block, range.clone()) {
        Err(refusal) => {
            let mut rule = refusal.message.rule_id;
            if rule == "unwritable-node" {
                rule = known_unwritable(document, block, options)
                    .unwrap_or_else(|| panic!("{} refused {}", context, refusal));
            }
            *tally.refused.entry(rule).or_default() += 1;
            assert_eq!(snapshot(editor.document()), before_snapshot, "{}", context);
            assert_bindings(&mut editor, &context);
        }
        Ok(()) => {
            tally.changed += 1;
            let resolution = editor.resolution();
            let after = visible(&resolution, block);
            let text = |visible: &[Visible]| -> Vec<(char, bool)> {
                visible.iter().map(|v| (v.character, v.syntax)).collect()
            };
            assert_eq!(text(&after), text(&before), "visible text {}", context);
            let index = kind.index();
            for (at, (old, new)) in before.iter().zip(&after).enumerate() {
                // Merging normalizes the block's phrasing, which moves whitespace and breaks out
                // of attention's edges, so in a block that is not normalized attention can lose
                // them; in a normalized one it has none to lose.
                let blank = new.character.is_whitespace();
                for other in 0..3 {
                    let lost = old.attention[other] && !new.attention[other];
                    assert!(
                        !lost || (blank && !normalized),
                        "{} at {} lost {}",
                        context,
                        at,
                        other
                    );
                    let gained = !old.attention[other] && new.attention[other];
                    assert!(
                        !gained || (other == index && range.contains(&at)),
                        "{} at {} gained {}",
                        context,
                        at,
                        other
                    );
                }
                if range.contains(&at) && !new.syntax && !blank {
                    assert!(new.attention[index], "{} at {} not covered", context, at);
                }
            }
            assert!(
                to_markdown_node(&resolution, block, options).is_ok(),
                "{} unwritable",
                context
            );
            let now: Vec<_> = others.iter().map(|&id| events(&resolution, id)).collect();
            assert_eq!(now, before_others, "other blocks {}", context);
            assert_bindings(&mut editor, &context);
            drop(editor);
            if normalized {
                assert!(
                    unchanged_by_normalize(&edited),
                    "{} not normalized",
                    context
                );
                if matches!(round_trip(document.clone(), options, false), Outcome::Pass) {
                    match round_trip(edited.clone(), options, false) {
                        Outcome::Pass => {}
                        Outcome::Fail(failure) => panic!("{} round trip {}", context, failure.kind),
                        Outcome::Unwritable(message) => {
                            panic!("{} round trip {}", context, message)
                        }
                        Outcome::Rejected => panic!("{} round trip rejected", context),
                    }
                }
            }
        }
    }
}

// Each block of `document` and ranges of it, as parsed and as normalized, under the default
// options and with unwrapping, for each kind of attention.
fn sweep(document: &Document<String>, random: &mut Random, tally: &mut Tally) {
    let mut normalized = document.clone();
    normalized.normalize();
    let unwrap = MarkdownOptions {
        line_wrapping: LineWrapping::Unwrap,
        ..MarkdownOptions::default()
    };
    for (document, normal) in [(document, false), (&normalized, true)] {
        for block in blocks(document) {
            let length = visible(&document.resolve(), block).len();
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
                let kind = [Kind::Emphasis, Kind::Strong, Kind::Strike][random.below(3)];
                let options = if random.below(2) == 0 {
                    &unwrap
                } else {
                    &MarkdownOptions::default()
                };
                check(document, normal, options, kind, block, range, tally);
            }
        }
    }
}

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
    ];
    for seed in 0..900u64 {
        let mut random = Random(seed * 2 + 1);
        let options = random.parse_options();
        let pieces = corpora[seed as usize % corpora.len()];
        let source = random.concatenate(pieces, 8);
        let document = Document::parse(source, &options).unwrap();
        sweep(&document, &mut random, &mut tally);
    }
    // Built trees: footnote calls inside links, and references that nothing binds.
    for (seed, build) in [
        built_calls_in_links as fn() -> Document<String>,
        built_unbound_references,
    ]
    .iter()
    .enumerate()
    {
        sweep(&build(), &mut Random(seed as u64 + 7), &mut tally);
    }
    eprintln!("changed {}, refused {:?}", tally.changed, tally.refused);
    assert!(tally.changed > 1000, "{} changed", tally.changed);
}

fn paragraph_of(document: &mut Document<String>) -> NodeId {
    let root = document.root();
    document
        .append_child(root, EventKind::Start(Tag::Paragraph))
        .unwrap()
}

fn text(document: &mut Document<String>, parent: NodeId, value: &'static str) {
    document
        .append_child(parent, EventKind::Text(Text::Literal(value)))
        .unwrap();
}

// `a [b [^n] c](/u) d` with the footnote defined, and a bound call outside the link.
fn built_calls_in_links() -> Document<String> {
    let options = ParseOptions::gfm();
    let mut document = Document::parse(String::from("[^n]: x\n"), &options).unwrap();
    let paragraph = paragraph_of(&mut document);
    text(&mut document, paragraph, "a ");
    let target = Target::Resource {
        destination: Text::Literal("/u"),
        title: None,
    };
    let link = document
        .append_child(paragraph, EventKind::Start(Tag::Link(target)))
        .unwrap();
    text(&mut document, link, "b ");
    let call = EventKind::FootnoteReference {
        identifier: Text::Literal("N"),
        label: Some(Text::Literal("n")),
    };
    document.append_child(link, call.clone()).unwrap();
    text(&mut document, link, " c");
    text(&mut document, paragraph, " d ");
    document.append_child(paragraph, call).unwrap();
    document
}

// `see [a] and [b][c] and [d][]`, none of them bound, as nodes.
fn built_unbound_references() -> Document<String> {
    let mut document = Document::parse(String::from("x\n"), &ParseOptions::default()).unwrap();
    let paragraph = paragraph_of(&mut document);
    text(&mut document, paragraph, "see ");
    for (index, &(kind, children, label)) in [
        (ReferenceKind::Shortcut, "a", "a"),
        (ReferenceKind::Full, "b", "c"),
        (ReferenceKind::Collapsed, "d", "d"),
    ]
    .iter()
    .enumerate()
    {
        if index > 0 {
            text(&mut document, paragraph, " and ");
        }
        let reference = Target::Reference(Box::new(Reference {
            kind,
            label: Text::Literal(label),
        }));
        let link = document
            .append_child(paragraph, EventKind::Start(Tag::Link(reference)))
            .unwrap();
        text(&mut document, link, children);
    }
    document
}

// Emphasize `ranges` of the first paragraph of `source`, parsed under `options` and normalized
// where `normalize` holds, in one session, and write the document, or give the kind of the first
// refusal and whether it names a node.
fn emphasized(
    source: &str,
    options: &ParseOptions,
    normalize: bool,
    ranges: &[std::ops::Range<usize>],
) -> Result<String, (&'static str, bool)> {
    let mut document = Document::parse(source.to_owned(), options).unwrap();
    if normalize {
        document.normalize();
    }
    let block = blocks(&document)[0];
    let mut editor = document.edit(MarkdownOptions::default());
    for range in ranges {
        editor
            .emphasize(block, range.clone())
            .map_err(|refusal| (refusal.message.rule_id, refusal.node.is_some()))?;
    }
    drop(editor);
    Ok(base_markdown::to_markdown(&document).unwrap())
}

// A source, the options it is parsed under, whether it is normalized, a range of its first
// paragraph, and what emphasizing it gives.
type Case<'a> = (
    &'a str,
    &'a ParseOptions,
    bool,
    std::ops::Range<usize>,
    Result<&'a str, (&'a str, bool)>,
);

/// Each rule of the coordinates: a break counts as one character, a task item's checkbox is
/// not visible text, a reference that nothing binds shows its brackets and a full one its label,
/// with no end inside it, where it is a node, and they are text where normalizing made it text;
/// a bound image, an image reference, inline HTML and a bound footnote call count as one, and an
/// unbound call as its text, with no end inside it, nor inside inline code or an autolink; and an
/// end inside a grapheme cluster is accepted.
#[test]
fn ranges_count_the_characters_of_the_visible_text() {
    let gfm = ParseOptions::gfm();
    // With unbound references, a reference that nothing binds stays a node.
    let unbound = ParseOptions::default();
    let languages = ParseOptions {
        inline_code_info: true,
        ..ParseOptions::gfm()
    };
    let cases: &[Case<'_>] = &[
        ("a\nb\n", &gfm, true, 2..3, Ok("a\n*b*\n")),
        ("a\\\nb\n", &gfm, true, 2..3, Ok("a\\\n*b*\n")),
        ("- [ ] ab\n", &gfm, true, 0..1, Ok("- [ ] *a*b\n")),
        (
            "see [a][bc] x\n",
            &unbound,
            false,
            4..12,
            Ok("see [*a*][bc] x\n"),
        ),
        (
            "see [a][bc] x\n",
            &unbound,
            false,
            4..9,
            Err(("end-inside", true)),
        ),
        ("see [1]\n", &gfm, true, 0..6, Ok("*see \\[1*]\n")),
        // A shortcut or collapsed reference that nothing binds is held whole or not at all.
        (
            "Use the [x] flag.\n",
            &unbound,
            true,
            0..17,
            Ok("*Use the [x] flag.*\n"),
        ),
        (
            "Use the [x] flag.\n",
            &unbound,
            true,
            8..11,
            Ok("Use the *[x]* flag.\n"),
        ),
        (
            "Use the [x] flag.\n",
            &unbound,
            true,
            9..10,
            Err(("end-inside", true)),
        ),
        ("a [x][] b\n", &unbound, true, 2..7, Ok("a *[x][]* b\n")),
        (
            "a [x][] b\n",
            &unbound,
            true,
            0..4,
            Err(("end-inside", true)),
        ),
        (
            "![a] x\n\n[a]: /u\n",
            &gfm,
            true,
            0..1,
            Ok("*![a]* x\n\n[a]: /u\n"),
        ),
        ("![b][c] x\n", &unbound, false, 2..3, Ok("![*b*][c] x\n")),
        (
            "a ![i](u) <b> c\n",
            &gfm,
            true,
            2..5,
            Ok("a *![i](u) <b>* c\n"),
        ),
        (
            "a ![i](u) <b> c\n",
            &gfm,
            true,
            4..5,
            Ok("a ![i](u) *<b>* c\n"),
        ),
        (
            "a [^n] b\n\n[^n]: x\n",
            &gfm,
            true,
            0..3,
            Ok("*a [^n]* b\n\n[^n]: x\n"),
        ),
        ("a [^n] b\n", &unbound, false, 2..6, Ok("a *[^n]* b\n")),
        (
            "a [^n] b\n",
            &unbound,
            false,
            2..4,
            Err(("end-inside", true)),
        ),
        ("a `cd` e\n", &gfm, true, 2..3, Err(("end-inside", true))),
        (
            "a <http://x.y> e\n",
            &gfm,
            true,
            3..5,
            Err(("end-inside", true)),
        ),
        ("e\u{301}x\n", &gfm, true, 0..1, Ok("*e*\u{301}x\n")),
        ("a b \n", &gfm, true, 1..2, Err(("nothing-visible", false))),
        ("ab\n", &gfm, true, 1..1, Err(("empty-range", false))),
        ("ab\n", &gfm, true, 1..3, Err(("outside-range", false))),
        (
            "a c:`b` d\n",
            &languages,
            true,
            2..3,
            Err(("code-language", true)),
        ),
    ];
    for (source, options, normalize, range, expected) in cases {
        let expected = expected.map(str::to_owned);
        let ranges = std::slice::from_ref(range);
        assert_eq!(
            emphasized(source, options, *normalize, ranges),
            expected,
            "{:?} {:?}",
            source,
            range
        );
    }
    // A footnote call inside a link renders as its text, bound or not: in `a b [^n] c d` and a
    // bound call, the call in the link is the characters 4 to 8, and the one after it one.
    let document = built_calls_in_links();
    let block = *blocks(&document).last().unwrap();
    let mut edited = document.clone();
    let mut editor = edited.edit(MarkdownOptions::default());
    let rule = |result: Result<(), Refusal>| result.err().map(|refusal| refusal.message.rule_id);
    assert_eq!(rule(editor.emphasize(block, 2..5)), Some("end-inside"));
    assert_eq!(rule(editor.emphasize(block, 13..15)), Some("outside-range"));
    assert_eq!(visible(&editor.resolution(), block).len(), 14);
}

/// Emphasis merges rather than nests: a range emphasized twice is emphasized once, a range that
/// overlaps emphasis gives one span, and one between two spans joins them.
#[test]
fn emphasis_merges() {
    let gfm = ParseOptions::gfm();
    let cases: &[(&str, &[std::ops::Range<usize>], &str)] = &[
        ("abc def\n", &[0..3, 0..3], "*abc* def\n"),
        ("abcdef\n", &[0..3, 2..6], "*abcdef*\n"),
        ("*a*b*c*\n", &[1..2, 1..2], "*abc*\n"),
        ("x **a b** y\n", &[0..5, 0..5], "*x __a b__* y\n"),
    ];
    for (source, ranges, expected) in cases {
        assert_eq!(
            emphasized(source, &gfm, true, ranges).as_deref(),
            Ok(*expected),
            "{:?} {:?}",
            source,
            ranges
        );
    }
}

/// An operation refuses a block that holds no phrasing, the root, a list or an ID that the
/// document does not have, naming the node where there is one; and an autolink, whatever it
/// holds and wherever its syntax comes from, has no end inside it.
#[test]
fn refusals_name_what_is_in_the_way() {
    let gfm = ParseOptions::gfm();
    let large = Document::parse("a\n\nb\n\nc\n\nd\n".repeat(8), &gfm).unwrap();
    let beyond = large.descendants(large.root()).last().unwrap();
    let mut document = Document::parse(String::from("- a\n\nb <http://x.y> c\n"), &gfm).unwrap();
    let root = document.root();
    let list = document.children(root).next().unwrap();
    let paragraph = *blocks(&document).last().unwrap();
    let link = document
        .children(paragraph)
        .find(|&id| {
            matches!(
                document.node(id).unwrap().kind,
                EventKind::Start(Tag::Link(_))
            )
        })
        .unwrap();
    // An autolink with syntax of its own, and attention in its text.
    let syntax = base_markdown::NodeSyntax::Link {
        form: base_markdown::LinkForm::Angle,
    };
    document.set_syntax(link, Some(syntax)).unwrap();
    let emphasis = document
        .append_child(link, EventKind::Start(Tag::Emphasis))
        .unwrap();
    document
        .append_child(emphasis, EventKind::Text(Text::Literal("z")))
        .unwrap();
    let mut editor = document.edit(MarkdownOptions::default());
    let refused = |result: Result<(), Refusal>| {
        let refusal = result.unwrap_err();
        (refusal.message.rule_id, refusal.node)
    };
    assert_eq!(
        refused(editor.emphasize(root, 0..1)),
        ("no-phrasing", Some(root))
    );
    let empty = editor.emphasize(paragraph, 1..1).unwrap_err();
    assert_eq!(empty.to_string(), "the range is empty (editor:empty-range)");
    assert_eq!(
        refused(editor.strong(list, 0..1)),
        ("no-phrasing", Some(list))
    );
    assert_eq!(refused(editor.strike(beyond, 0..1)), ("no-phrasing", None));
    // `b http://x.yz c`: the autolink is the characters 2 to 13.
    assert_eq!(
        refused(editor.emphasize(paragraph, 0..5)),
        ("end-inside", Some(link))
    );
    let refusal = editor.emphasize(paragraph, 0..13).err();
    assert!(refusal.is_none_or(|refusal| refusal.message.rule_id == "unwritable-node"));
}

/// An operation on a block that is not normalized normalizes its phrasing, which changes its form,
/// not the attention of a character outside the range: adjacent attention of a kind merges, and
/// attention nested in attention of its kind is unwrapped; and what no Markdown reads back as is
/// removed, empty emphasis and a hard break that ends the paragraph, which the writer could only
/// write as best it could before.
#[test]
fn an_operation_normalizes_a_block_that_is_not_normalized() {
    let gfm = ParseOptions::gfm();
    let cases: [(&str, Option<EventKind<'static>>, usize, &str); 4] = [
        ("*a*_b_ x\n", None, 3, "*ab* *x*\n"),
        ("*a *b* c* x\n", None, 6, "*a b c* *x*\n"),
        ("a b\n", Some(EventKind::HardBreak), 2, "a *b*\n"),
        ("a b\n", Some(EventKind::Start(Tag::Emphasis)), 2, "a *b*\n"),
    ];
    for (source, appended, at, expected) in cases {
        let mut document = Document::parse(String::from(source), &gfm).unwrap();
        let block = blocks(&document)[0];
        if let Some(kind) = appended.clone() {
            document.append_child(block, kind).unwrap();
        }
        let mut editor = document.edit(MarkdownOptions::default());
        editor.emphasize(block, at..at + 1).unwrap();
        drop(editor);
        assert_eq!(
            base_markdown::to_markdown(&document).unwrap(),
            expected,
            "{:?} {:?}",
            source,
            appended
        );
    }
}

/// A shortcut that nothing binds, which merging puts directly before a link or footnote call,
/// reads back as text, as a collapsed reference with the link after it would not, so it becomes
/// text, which renders the same, as normalizing makes it: emphasizing `[x]` of `[x]*[l](/u) y*`
/// gives `*\[x][l](/u) y*`, which reads back as itself.
#[test]
fn a_shortcut_merged_before_a_link_becomes_text() {
    let html = |document: &Document<String>| {
        let mut html = String::new();
        document
            .render_html(&base_markdown::CompileOptions::default(), &mut html)
            .unwrap();
        html
    };
    let unbound = ParseOptions::default();
    for (source, written) in [
        ("[x]*[l](/u) y*\n", "*\\[x][l](/u) y*\n"),
        ("[x]*[^n] y*\n\n[^n]: n\n", "*\\[x][^n] y*\n\n[^n]: n\n"),
    ] {
        let mut document = Document::parse(String::from(source), &unbound).unwrap();
        document.normalize();
        let block = blocks(&document)[0];
        let mut editor = document.edit(MarkdownOptions::default());
        editor.emphasize(block, 0..3).unwrap();
        drop(editor);
        let output = base_markdown::to_markdown(&document).unwrap();
        assert_eq!(output, written, "{:?}", source);
        let mut back = Document::parse(output, &unbound).unwrap();
        back.normalize();
        assert_eq!(html(&back), html(&document), "{:?}", source);
    }
}
