// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

// Attention on a range of a block's visible text (`design/semantic-api.md`). Over the blocks of
// corpus documents, parsed and normalized, and every range of a small block or random ranges of a
// larger one, an operation either refuses, changing nothing, or changes the block so that it
// writes, its visible text stays, the attention of its kind gains the range but for whitespace and
// syntax, and no other attention or block changes, by an oracle over the block's events; and a
// normalized document stays normalized, but for the spacing of its lists, and reads back as itself.

mod support;

use base_markdown::stream::{Event, EventKind, Reference, Tag, Target, Text};
use base_markdown::{
    to_markdown_node, Children, Descendants, Document, DocumentEvents, DocumentNode, Editor,
    LineWrapping, LinkForm, MarkdownOptions, NodeId, NodeSyntax, ParseOptions, ReferenceKind,
    Refusal, Resolution, View, ViewResolution,
};
use std::collections::BTreeMap;
use support::corpus::{self, Random};
use support::round_trip::{round_trip, Outcome};

// A character of a block's visible text, with the attention around it, emphasis, strong and
// strikethrough, the innermost span of each that holds it, and whether it is the syntax of a
// reference that nothing binds.
// What the tests read of a tree: a document's, or the one an editing session lends its view of.
trait Tree {
    fn root(&self) -> NodeId;
    fn node(&self, id: NodeId) -> Option<&DocumentNode>;
    fn descendants(&self, id: NodeId) -> Descendants<'_>;
    fn syntax(&self, id: NodeId) -> Option<NodeSyntax<'_>>;
    fn slots(&self) -> Vec<Option<&DocumentNode>>;
}

impl Tree for Document<String> {
    fn root(&self) -> NodeId {
        Document::root(self)
    }
    fn node(&self, id: NodeId) -> Option<&DocumentNode> {
        Document::node(self, id)
    }
    fn descendants(&self, id: NodeId) -> Descendants<'_> {
        Document::descendants(self, id)
    }
    fn syntax(&self, id: NodeId) -> Option<NodeSyntax<'_>> {
        Document::syntax(self, id)
    }
    fn slots(&self) -> Vec<Option<&DocumentNode>> {
        Document::slots(self).collect()
    }
}

impl Tree for View<'_, String> {
    fn root(&self) -> NodeId {
        View::root(self)
    }
    fn node(&self, id: NodeId) -> Option<&DocumentNode> {
        View::node(self, id)
    }
    fn descendants(&self, id: NodeId) -> Descendants<'_> {
        View::descendants(self, id)
    }
    fn syntax(&self, id: NodeId) -> Option<NodeSyntax<'_>> {
        View::syntax(self, id)
    }
    fn slots(&self) -> Vec<Option<&DocumentNode>> {
        View::slots(self).collect()
    }
}

// What the tests read of a resolution: a document's own, or an editing session's.
trait Resolves {
    fn source(&self) -> &str;
    fn node(&self, id: NodeId) -> Option<&DocumentNode>;
    fn children(&self, id: NodeId) -> Children<'_>;
    fn subtree_events(&self, id: NodeId) -> DocumentEvents<'_, String>;
}

impl Resolves for Resolution<'_, String> {
    fn source(&self) -> &str {
        self.document().source()
    }
    fn node(&self, id: NodeId) -> Option<&DocumentNode> {
        self.document().node(id)
    }
    fn children(&self, id: NodeId) -> Children<'_> {
        self.document().children(id)
    }
    fn subtree_events(&self, id: NodeId) -> DocumentEvents<'_, String> {
        Resolution::subtree_events(self, id)
    }
}

impl Resolves for ViewResolution<'_, String> {
    fn source(&self) -> &str {
        self.view().source()
    }
    fn node(&self, id: NodeId) -> Option<&DocumentNode> {
        self.view().node(id)
    }
    fn children(&self, id: NodeId) -> Children<'_> {
        self.view().children(id)
    }
    fn subtree_events(&self, id: NodeId) -> DocumentEvents<'_, String> {
        ViewResolution::subtree_events(self, id)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Visible {
    character: char,
    attention: [bool; 3],
    span: [Option<NodeId>; 3],
    syntax: bool,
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
fn visible(resolution: &impl Resolves, block: NodeId) -> Vec<Visible> {
    let document = resolution;
    let source = document.source();
    let resolve = |value: &Text<'_>| value.resolve(source).unwrap().to_owned();
    let mut events = resolution.subtree_events(block).map(Result::unwrap);
    let mut next = || -> Event<'_> { events.next().expect("an event for each node") };
    assert!(matches!(next().kind, EventKind::Start(_)));
    let mut output = Vec::new();
    let mut spans: [Vec<NodeId>; 3] = Default::default();
    let (mut links, mut images) = (0usize, 0usize);
    let mut work: Vec<(NodeId, bool)> = document.children(block).map(|id| (id, false)).collect();
    work.reverse();
    while let Some((id, leaving)) = work.pop() {
        let event = next();
        let push = |output: &mut Vec<Visible>, value: &str, syntax: bool| {
            if images == 0 {
                let span = [0, 1, 2].map(|index| spans[index].last().copied());
                let attention = span.map(|span| span.is_some());
                output.extend(value.chars().map(|character| Visible {
                    character,
                    attention,
                    span,
                    syntax,
                }));
            }
        };
        if leaving {
            match &event.kind {
                EventKind::Text(close) => push(&mut output, &resolve(close), true),
                EventKind::End(_) => match &document.node(id).unwrap().kind {
                    EventKind::Start(tag) => match (tag, attention_index(tag)) {
                        (_, Some(index)) => {
                            spans[index].pop();
                        }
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
                    (_, Some(index)) => spans[index].push(id),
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
fn snapshot(document: &impl Tree) -> Vec<String> {
    document
        .slots()
        .into_iter()
        .flatten()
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

fn events(resolution: &impl Resolves, id: NodeId) -> String {
    let events: Vec<_> = resolution.subtree_events(id).collect();
    format!("{:?}", events)
}

// What each node of the attached document leads to and holds, which the editor's bindings give
// as a fresh resolution does.
fn assert_bindings(editor: &mut Editor<String>, context: &str) {
    let document = editor.view();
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
    Unemphasis,
    Unstrong,
    Unstrike,
}

const KINDS: [Kind; 6] = [
    Kind::Emphasis,
    Kind::Strong,
    Kind::Strike,
    Kind::Unemphasis,
    Kind::Unstrong,
    Kind::Unstrike,
];

impl Kind {
    fn apply(
        self,
        editor: &mut Editor<String>,
        block: NodeId,
        range: std::ops::Range<usize>,
    ) -> Result<(), Refusal> {
        match self {
            Kind::Emphasis => editor.emphasize(block, range),
            Kind::Strong => editor.strong(block, range),
            Kind::Strike => editor.strike(block, range),
            Kind::Unemphasis => editor.unemphasize(block, range),
            Kind::Unstrong => editor.unstrong(block, range),
            Kind::Unstrike => editor.unstrike(block, range),
        }
    }

    // The kind of attention, as `visible` indexes it.
    fn index(self) -> usize {
        self as usize % 3
    }

    // Whether the operation takes attention out.
    fn removes(self) -> bool {
        self as usize >= 3
    }
}

// Why `block` can have no spelling with attention in it, or out of it, where it is a reason the
// design knows: it has none under `options` already, as a footnote call in a link; it holds
// inline code with a language (contract 3.3); or its first leaf is inline HTML, which taking
// attention out of can leave starting the block's first line, where it starts an HTML block. A shortcut or collapsed reference that nothing binds, whose label is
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
    let mut first = document.children(block).next();
    let attention = |id: NodeId| match &document.node(id).unwrap().kind {
        EventKind::Start(tag) => attention_index(tag).is_some(),
        _ => false,
    };
    while let Some(id) = first.filter(|&id| attention(id)) {
        first = document.children(id).next();
    }
    if first.is_some_and(|id| matches!(document.node(id).unwrap().kind, EventKind::Html { .. })) {
        return Some("html start");
    }
    let mut found: Vec<_> = document.descendants(block).filter_map(kinds).collect();
    found.sort_unstable();
    found.first().copied()
}

#[derive(Default)]
struct Tally {
    changed: usize,
    // The operations that took attention out of a character of their range.
    taken_out: usize,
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
    let edited = document.clone();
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
            assert_eq!(snapshot(&editor.view()), before_snapshot, "{}", context);
            assert_bindings(&mut editor, &context);
        }
        Ok(()) => {
            tally.changed += 1;
            let resolution = editor.resolution();
            let after = visible(&resolution, block);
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
            let before_commit = attached(&editor.view());
            let edited = editor.commit();
            // The committed document writes, as it did where it did before.
            if base_markdown::to_markdown_with_options(document, options).is_ok() {
                let written = base_markdown::to_markdown_with_options(&edited, options);
                assert!(written.is_ok(), "{} unwritable {:?}", context, written);
            }
            if normalized {
                // The commit normalizes, and changes nothing of the attached tree but its lists'
                // spacing, as an operation on a normalized document leaves it normalized.
                assert_eq!(
                    attached(&edited),
                    before_commit,
                    "{} not normalized",
                    context
                );
                if matches!(round_trip(document.clone(), options, false), Outcome::Pass) {
                    match round_trip(edited, options, false) {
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

// Each node of `tree`'s attached tree, with its links, span, kind and spelling, but its lists'
// spacing, which normalizing can change where an operation on a normalized document leaves the
// rest as it is: the old children that the operation detaches are not in it.
fn attached(tree: &impl Tree) -> Vec<String> {
    let shape = |id: NodeId| {
        let node = tree.node(id).unwrap();
        let links = (node.parent(), node.first_child(), node.next_sibling());
        let kind = match &node.kind {
            EventKind::Start(Tag::List { start, .. }) => EventKind::Start(Tag::List {
                start: *start,
                tight: true,
            }),
            EventKind::Start(Tag::Item { checked, .. }) => EventKind::Start(Tag::Item {
                checked: *checked,
                spread: false,
            }),
            kind => kind.clone(),
        };
        format!(
            "{:?} {:?} {:?} {:?} {:?}",
            id,
            links,
            node.span,
            kind,
            tree.syntax(id)
        )
    };
    tree.descendants(tree.root()).map(shape).collect()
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
                let kind = KINDS[random.below(KINDS.len())];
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

// Attention of each kind, nested, adjacent and around links, references and code, and blocks
// whose first line starts with inline HTML once attention is taken out of it, after a definition,
// in a task item and after other blocks.
const ATTENTION: &[&str] = &[
    "*a b*",
    "**c d**",
    "~~e~~",
    "*f **g** h*",
    "**i *j* k**",
    "_l_*m*",
    "*n [o p](/u) q*",
    "[*r* s](/u)",
    "*[t]*",
    "[*u*][t]",
    "*`v`*",
    "*w:`x`*",
    " ",
    " ",
    "y",
    "\n",
    "\n\n",
    "[t]: /t\n",
    "- [ ] ",
    "- ",
    "> ",
    "*<div>* z",
    "**<!-- c -->**",
    "~~<pre>~~ z",
    "*1.* z",
    "*#* z",
    "*---*",
    "*[z]: /z*",
];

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
        built_calls_in_links as fn() -> Document<String>,
        built_unbound_references,
    ]
    .iter()
    .enumerate()
    {
        sweep(&build(), &mut Random(seed as u64 + 7), &mut tally);
    }
    eprintln!(
        "changed {}, taken out {}, refused {:?}",
        tally.changed, tally.taken_out, tally.refused
    );
    assert!(tally.changed > 1000, "{} changed", tally.changed);
    assert!(tally.taken_out > 1000, "{} taken out", tally.taken_out);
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
    document = editor.commit();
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
    let edited = document.clone();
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
/// attention nested in attention of its kind is unwrapped; a shortcut that nothing binds directly
/// before a link anywhere in the block becomes text; and what no Markdown reads back as is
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
        document = editor.commit();
        assert_eq!(
            base_markdown::to_markdown(&document).unwrap(),
            expected,
            "{:?} {:?}",
            source,
            appended
        );
    }
    // A shortcut that nothing binds directly before a link, which an edit leaves, anywhere in
    // the block: `[x]` then `[l](/u)`, once the space between them is detached.
    let unbound = ParseOptions::default();
    let mut document = Document::parse(String::from("[x] [l](/u) *a*\n"), &unbound).unwrap();
    let block = blocks(&document)[0];
    let space = document.children(block).nth(1).unwrap();
    document.detach(space).unwrap();
    let mut editor = document.edit(MarkdownOptions::default());
    editor.unemphasize(block, 5..6).unwrap();
    document = editor.commit();
    assert_eq!(
        base_markdown::to_markdown(&document).unwrap(),
        "\\[x][l](/u) a\n"
    );
}

/// Taking attention out can change how a block's first line starts, which the operation checks
/// in the block's place: for each construct a line can start with, emphasized, in each place a
/// block can be, unemphasizing it succeeds exactly where the tree with the emphasis unwrapped by
/// hand, written whole, reads back, and gives that tree, once normalizing has settled the spacing
/// of its lists. Text that would start a block is escaped; inline HTML that would start an HTML
/// block has a spelling only after a definition, which it continues, or a task item's checkbox.
#[test]
fn taking_attention_out_checks_the_block_in_its_place() {
    let constructs = [
        "<div>",
        "<!-- c -->",
        "<pre>",
        "<?x?>",
        "<!X y>",
        "<![CDATA[x]]>",
        "<a href=\"x\">",
        "1. a",
        "- a",
        "+ a",
        "---",
        "# a",
        "===",
        "[a]: /u",
        "```",
        "~~~",
        "> a",
        "\"t\"",
        "(t)",
        "| a |",
        "    a",
    ];
    let places = [
        ("", ""),
        ("p\n\n", ""),
        ("[d]: /u\n", ""),
        ("[d]: /u \"x\"\n", ""),
        ("- ", ""),
        ("- [d]: /u\n  ", ""),
        ("- [d]: /u\n\n  ", ""),
        ("- [d]: /u\n\n  ", "\n\n- z"),
        ("- [ ] ", ""),
        ("> ", ""),
        ("> [d]: /u\n> ", ""),
        ("a\n", ""),
        ("", "\n==="),
        ("[d]: /u\n", "\n==="),
        // A heading with a soft break, which only a setext heading writes.
        ("[d]: /u\n", "\nc\n==="),
        ("| h |\n| - |\n| ", " |"),
    ];
    let html = |document: &Document<String>| {
        let mut html = String::new();
        document
            .render_html(&base_markdown::CompileOptions::default(), &mut html)
            .unwrap();
        html
    };
    let mut refused = 0;
    for options in [ParseOptions::default(), ParseOptions::gfm()] {
        // With text after the construct, and without, where a complete tag alone on its line
        // starts an HTML block of kind 7.
        let cases = places.iter().flat_map(|&(before, after)| {
            constructs.iter().flat_map(move |&construct| {
                [" b", ""].map(|tail| format!("{}*{}*{}{}\n", before, construct, tail, after))
            })
        });
        for source in cases {
            {
                let mut document = Document::parse(source.clone(), &options).unwrap();
                document.normalize();
                let Some(emphasis) = document.descendants(document.root()).find(|&id| {
                    matches!(
                        document.node(id).unwrap().kind,
                        EventKind::Start(Tag::Emphasis)
                    )
                }) else {
                    continue;
                };
                let block = document.node(emphasis).unwrap().parent().unwrap();
                // By hand: the emphasis unwrapped, normalized, written whole and read back.
                let mut expected = document.clone();
                for child in expected.children(emphasis).collect::<Vec<_>>() {
                    expected.attach(block, child, Some(emphasis)).unwrap();
                }
                expected.detach(emphasis).unwrap();
                expected.normalize();
                let reads_back =
                    base_markdown::to_markdown(&expected)
                        .ok()
                        .is_some_and(|written| {
                            html(&Document::parse(written, &options).unwrap()) == html(&expected)
                        });
                let length = visible(&document.resolve(), block).len();
                let snapshot_before = snapshot(&document);
                let mut editor = document.edit(MarkdownOptions::default());
                let result = editor.unemphasize(block, 0..length);
                document = editor.commit();
                let context = format!("{:?} {:?}", source, options.unbound_references);
                match result {
                    Ok(()) => {
                        assert!(reads_back, "{} taken out, but it has no spelling", context);
                        let edited = base_markdown::to_markdown(&document).unwrap();
                        document.normalize();
                        assert_eq!(html(&document), html(&expected), "{}", context);
                        let written = base_markdown::to_markdown(&document).unwrap();
                        assert_eq!(written, edited, "{} written before normalizing", context);
                        let back = Document::parse(written, &options).unwrap();
                        assert_eq!(html(&back), html(&document), "{} reads back", context);
                    }
                    Err(refusal) => {
                        assert_eq!(snapshot(&document), snapshot_before, "{}", context);
                        assert!(!reads_back, "{} refused {}", context, refusal);
                        refused += 1;
                    }
                }
            }
        }
    }
    assert!(refused > 0);
}

// The lists and items of `document`, as they record their spacing.
fn spacing(document: &impl Tree) -> Vec<(NodeId, EventKind<'static>)> {
    document
        .descendants(document.root())
        .map(|id| (id, document.node(id).unwrap().kind.clone()))
        .filter(|(_, kind)| matches!(kind, EventKind::Start(Tag::List { .. } | Tag::Item { .. })))
        .collect()
}

/// An operation is never refused for the spacing of a list, and never changes it: taking the
/// emphasis off a block so that it continues the definition before it takes the blank line between
/// them, and only the commit records whether that leaves the item spread and its list loose, as
/// the committed document writes (#575, #600, #601).
#[test]
fn an_operation_leaves_the_spacing_of_lists_to_the_commit() {
    let unwrap = MarkdownOptions {
        line_wrapping: LineWrapping::Unwrap,
        ..MarkdownOptions::default()
    };
    for (source, options, written, settled) in [
        // The only blank line.
        (
            "- [a]: /u\n\n  *<div>* x\n",
            MarkdownOptions::default(),
            "- [a]: /u\n      <div> x\n",
            &[(true, false)][..],
        ),
        // Others show the item spread, or the list loose (#575).
        (
            "- [a]: /u\n\n  *<div>* x\n\n  more\n",
            MarkdownOptions::default(),
            "- [a]: /u\n      <div> x\n\n  more\n",
            &[(false, true)],
        ),
        (
            "- x\n\n  more\n\n  [a]: /u\n\n  *<div>* x\n",
            MarkdownOptions::default(),
            "- x\n\n  more\n\n  [a]: /u\n      <div> x\n",
            &[(false, true)],
        ),
        (
            "- [a]: /u\n\n  *<div>* x\n- y\n",
            MarkdownOptions::default(),
            "- [a]: /u\n      <div> x\n\n- y\n",
            &[(false, false), (false, false)],
        ),
        // The item before ends in HTML that takes the blank line after it (#600).
        (
            "- <!--\n- [a]: /u\n\n  *<div>* x\n",
            MarkdownOptions::default(),
            "- <!--\n- [a]: /u\n      <div> x\n",
            &[(true, false), (true, false)],
        ),
        // Unwrapped, the paragraph starts no HTML block, so it needs no join (#601).
        (
            "- [a]: /u\n- [b]: /u\n\n  *<b>*\n  y\n",
            unwrap,
            "- [a]: /u\n\n- [b]: /u\n  <b> y\n",
            &[(false, false), (false, false)],
        ),
    ] {
        let mut document = Document::parse(source.to_owned(), &ParseOptions::default()).unwrap();
        document.normalize();
        let before = spacing(&document);
        let block = *blocks(&document)
            .iter()
            .find(|&&block| {
                document.children(block).any(|id| {
                    matches!(
                        document.node(id).unwrap().kind,
                        EventKind::Start(Tag::Emphasis)
                    )
                })
            })
            .unwrap();
        let mut editor = document.edit(options.clone());
        editor
            .unemphasize(block, 0..1)
            .unwrap_or_else(|refusal| panic!("{:?} refused {}", source, refusal));
        assert_eq!(spacing(&editor.view()), before, "{:?}", source);
        let document = editor.commit();
        assert_eq!(
            base_markdown::to_markdown_with_options(&document, &options).unwrap(),
            written
        );
        let lists: Vec<_> = spacing(&document)
            .windows(2)
            .filter_map(|pair| match (&pair[0].1, &pair[1].1) {
                (_, EventKind::Start(Tag::Item { spread, .. })) => Some(*spread),
                _ => None,
            })
            .collect();
        let tight = matches!(
            spacing(&document)[0].1,
            EventKind::Start(Tag::List { tight: true, .. })
        );
        let expected: Vec<_> = settled.iter().map(|&(_, spread)| spread).collect();
        assert_eq!((tight, lists), (settled[0].0, expected), "{:?}", source);
        assert!(
            matches!(round_trip(document, &options, false), Outcome::Pass),
            "{:?}",
            source
        );
    }
}

/// Taking attention off a complete tag before a soft break, which is written as a line ending,
/// leaves the tag alone on the block's first line, where it would start an HTML block. So the
/// operation is refused, changing nothing, where the block follows no definition (#609), is
/// accepted after one, which it continues, and under `LineWrapping::Unwrap`, which writes the
/// break as a space, anywhere.
#[test]
fn a_tag_before_a_soft_break_is_taken_out_only_where_it_has_a_spelling() {
    let unwrap = MarkdownOptions {
        line_wrapping: LineWrapping::Unwrap,
        ..MarkdownOptions::default()
    };
    for (source, written, unwrapped) in [
        ("*<b>*\ny\n", None, "<b> y\n"),
        ("- p\n\n  *<b>*\n  y\n", None, "- p\n\n  <b> y\n"),
        ("*<b>*\ny\n===\n", None, "# <b> y\n"),
        (
            "- [a]: /u\n\n  *<b>*\n  y\n\n  z\n",
            Some("- [a]: /u\n      <b>\n  y\n\n  z\n"),
            "- [a]: /u\n\n  <b> y\n\n  z\n",
        ),
    ] {
        let mut document = Document::parse(source.to_owned(), &ParseOptions::default()).unwrap();
        document.normalize();
        let block = *blocks(&document)
            .iter()
            .find(|&&block| {
                matches!(
                    document
                        .children(block)
                        .next()
                        .map(|id| &document.node(id).unwrap().kind),
                    Some(EventKind::Start(Tag::Emphasis))
                )
            })
            .unwrap();
        for (options, expected) in [
            (MarkdownOptions::default(), written),
            (unwrap.clone(), Some(unwrapped)),
        ] {
            let mut editor = document.clone().edit(options.clone());
            let result = editor.unemphasize(block, 0..1);
            match expected {
                None => {
                    assert_eq!(result.unwrap_err().message.rule_id, "unwritable-node");
                    assert_eq!(
                        snapshot(&editor.view()),
                        snapshot(&document),
                        "{:?}",
                        source
                    );
                }
                Some(expected) => {
                    result.unwrap();
                    let edited = editor.commit();
                    assert_eq!(
                        base_markdown::to_markdown_with_options(&edited, &options).unwrap(),
                        expected
                    );
                }
            }
        }
    }
}

/// Normalizing judges spacing under the default options, whatever the editor's, so it can take away
/// a blank line that those would keep: unwrapped, the paragraph starts no HTML block, but with its
/// soft break kept, a complete tag alone on its line does, and it continues the definition.
#[test]
fn normalizing_after_an_operation_judges_spacing_under_the_default_options() {
    let options = MarkdownOptions {
        line_wrapping: LineWrapping::Unwrap,
        ..MarkdownOptions::default()
    };
    let source = "- [a]: /u\n\n  *<b>*\n  y\n".to_owned();
    let mut document = Document::parse(source, &ParseOptions::default()).unwrap();
    document.normalize();
    let block = blocks(&document)[0];
    let mut editor = document.edit(options.clone());
    editor.unemphasize(block, 0..1).unwrap();
    document = editor.commit();
    assert_eq!(
        base_markdown::to_markdown_with_options(&document, &options).unwrap(),
        "- [a]: /u\n  <b> y\n"
    );
    assert!(matches!(
        round_trip(document, &options, false),
        Outcome::Pass
    ));
}

/// Committing an operation changes how one paragraph of the document at most renders, the
/// one that the operation was of: its list turns tight only where it is the last block of the only
/// item, which holds no other paragraph, as a blank line would come after it. The one exception is a
/// list each of whose items but the last ends in HTML that no line closes, which takes the blank
/// line after the item, so that nothing between them shows the list loose.
#[test]
fn an_operation_changes_the_spacing_of_no_other_paragraph() {
    let pieces = [
        "- p",
        "\n- q",
        "\n\n- q",
        "\n\n  p",
        "\n  - [d]: /d\n\n    *<div>* x",
        "\n\n  [d]: /d\n\n  *<div>* x",
        "\n\n  [d]: /d\n\n  **<b>**",
        "\n- [d]: /d\n\n  *<div>* x",
        "\n- [d]: /d\n\n  *<!-- c -->*\n  y\n  ===",
        "\n  - r",
        "\n\n1. [d]: /d\n\n   ~~<b>~~",
        "\n\n> - [d]: /d\n>\n>   *<div>*",
    ];
    // The paragraphs of a document, with whether each renders without `<p>`.
    let paragraphs = |document: &Document<String>| -> BTreeMap<NodeId, bool> {
        let tight = |id: NodeId| {
            let item = document.node(id).unwrap().parent();
            let list = item.and_then(|item| document.node(item).unwrap().parent());
            list.is_some_and(|list| {
                matches!(
                    document.node(list).unwrap().kind,
                    EventKind::Start(Tag::List { tight: true, .. })
                )
            })
        };
        document
            .descendants(document.root())
            .filter(|&id| {
                matches!(
                    document.node(id).unwrap().kind,
                    EventKind::Start(Tag::Paragraph)
                )
            })
            .map(|id| (id, tight(id)))
            .collect()
    };
    let (mut accepted, mut changed) = (0, 0);
    let mut random = Random(7);
    for _ in 0..4_000 {
        let source = random.concatenate(&pieces, 6);
        let mut document = Document::parse(source.clone(), &ParseOptions::default()).unwrap();
        document.normalize();
        for block in blocks(&document) {
            for operation in [Kind::Unemphasis, Kind::Unstrong, Kind::Unstrike] {
                let mut editor = document.clone().edit(MarkdownOptions::default());
                if operation.apply(&mut editor, block, 0..1).is_err() {
                    continue;
                }
                accepted += 1;
                assert_eq!(spacing(&editor.view()), spacing(&document), "{:?}", source);
                let edited = editor.commit();
                let after = paragraphs(&edited);
                for (id, tight) in paragraphs(&document) {
                    if after[&id] != tight {
                        assert_eq!(id, block, "{:?} changes another paragraph", source);
                        changed += 1;
                    }
                }
                assert!(
                    matches!(
                        round_trip(edited, &MarkdownOptions::default(), false),
                        Outcome::Pass
                    ),
                    "{:?}",
                    source
                );
            }
        }
    }
    assert!(
        accepted > 1_000 && changed > 100,
        "{} accepted, {} changed",
        accepted,
        changed
    );
    // The exception.
    let source = "- p\n  - <!--\n- [d]: /d\n\n  *<div>* x\n".to_owned();
    let document = Document::parse(source, &ParseOptions::default()).unwrap();
    let paragraph = blocks(&document)[1];
    let mut editor = document.edit(MarkdownOptions::default());
    editor.unemphasize(paragraph, 0..1).unwrap();
    let document = editor.commit();
    assert_eq!(
        paragraphs(&document).into_values().collect::<Vec<_>>(),
        [true, true]
    );
}

/// Emphasizing a range that holds no emphasis and then unemphasizing it gives the block it was,
/// normalized, for each kind of attention: the same events, the same text, but for a
/// bound shortcut or collapsed reference that the emphasis made full, which shows and binds the
/// same, and stays full.
#[test]
fn taking_out_what_was_put_in_gives_the_block_back() {
    // The events of `block`, without their spans, its text by its characters, however stored,
    // and with every reference of one kind.
    let shape = |document: &Document<String>, block: NodeId| -> String {
        let resolution = document.resolve();
        let kinds: Vec<_> = resolution
            .subtree_events(block)
            .map(|event| match event.unwrap().kind {
                EventKind::Text(value) => {
                    format!("Text({:?})", value.resolve(document.source()).unwrap())
                }
                kind => format!("{:?}", kind),
            })
            .collect();
        kinds
            .join(" ")
            .replace("kind: Shortcut", "kind: Full")
            .replace("kind: Collapsed", "kind: Full")
    };
    let mut checked = 0;
    for seed in 0..600u64 {
        let mut random = Random(seed * 2 + 3);
        let options = random.parse_options();
        let source = random.concatenate(ATTENTION, 8);
        let mut document = Document::parse(source, &options).unwrap();
        document.normalize();
        let blocks = blocks(&document);
        for block in blocks.iter().flat_map(|&block| [block; 3]) {
            let before = visible(&document.resolve(), block);
            if before.is_empty() {
                continue;
            }
            let start = random.below(before.len());
            let range = start..start + 1 + random.below(before.len() - start);
            let index = random.below(3);
            if range.clone().any(|at| before[at].attention[index]) {
                continue;
            }
            let (put, take): (Kind, Kind) = [
                (Kind::Emphasis, Kind::Unemphasis),
                (Kind::Strong, Kind::Unstrong),
                (Kind::Strike, Kind::Unstrike),
            ][index];
            let mut edited = document.clone();
            let mut editor = edited.edit(MarkdownOptions::default());
            if put.apply(&mut editor, block, range.clone()).is_err() {
                continue;
            }
            let context = format!("{:?} {:?} in {:?}", put, range, document.source());
            take.apply(&mut editor, block, range.clone())
                .unwrap_or_else(|refusal| panic!("{} refused {}", context, refusal));
            edited = editor.commit();
            assert_eq!(
                shape(&edited, block),
                shape(&document, block),
                "{}",
                context
            );
            checked += 1;
        }
    }
    assert!(checked > 500, "{} checked", checked);
}

// A source, the options it is parsed under, a range of its first paragraph, and what taking
// emphasis out of it writes, or the rule that refuses it.
type TakeOut<'a> = (
    &'a str,
    &'a ParseOptions,
    std::ops::Range<usize>,
    Result<&'a str, &'a str>,
);

/// Taking attention out of a range unwraps each span that holds a character of it and wraps
/// again what the span held outside it, so a span splits around the range, and whitespace at its
/// new edges is left outside it; a span inside the range goes, with the same kind nested in
/// another; a link cut by the range keeps the attention of its part outside it; a bound shortcut
/// whose text changes becomes full; and a range may be whitespace, hold no attention, or cover
/// code with a language. The range's ends are the coordinates of `emphasize`, and attention
/// inside a reference that nothing binds, whose label is its text, is refused.
#[test]
fn taking_attention_out_splits_spans_around_the_range() {
    let gfm = ParseOptions::gfm();
    let unbound = ParseOptions::default();
    let languages = ParseOptions {
        inline_code_info: true,
        ..ParseOptions::gfm()
    };
    let definition = "\n\n[*docs*]: /d\n";
    let cases: &[TakeOut<'_>] = &[
        ("*a b c*", &gfm, 2..3, Ok("*a* b *c*")),
        ("*a b*", &gfm, 1..2, Ok("*a* *b*")),
        ("*a b* c", &gfm, 4..5, Ok("*a b* c")),
        ("*a [b c](/u) d*", &gfm, 4..5, Ok("*a* [*b* c](/u) *d*")),
        ("*a [b c](/u) d*", &gfm, 2..7, Ok("*a* [b c](/u) d")),
        ("[*docs*] x", &gfm, 0..4, Ok("[docs][*docs*] x")),
        ("[*docs*] x", &gfm, 1..3, Ok("[*d*oc*s*][*docs*] x")),
        ("*[docs] x*", &unbound, 0..6, Ok("[docs] *x*")),
        ("[docs *em* more]", &unbound, 0..14, Err("in-label")),
        ("*w:`x` y*", &languages, 0..1, Ok("w:`x` *y*")),
        ("**a *b* c**", &gfm, 0..5, Ok("**a b c**")),
        ("~~a~~ *b*", &gfm, 0..3, Ok("~~a~~ b")),
        ("*a `bc` d*", &gfm, 3..4, Err("end-inside")),
        // An unbound full reference that the attention holds holds it whole, its brackets and
        // label too, so no end may cut it.
        ("x *[t][q] y* z", &unbound, 2..3, Err("end-inside")),
        ("x *[t][q] y* z", &unbound, 3..4, Err("end-inside")),
        ("x *[t][q] y* z", &unbound, 2..8, Ok("x [t][q] *y* z")),
        ("x [*t*][q] y", &unbound, 3..4, Ok("x [t][q] y")),
        // Whitespace at a new edge of a span loses the attention away from the range too: here
        // the space between the links, where the span now ends, four characters before `z`.
        (
            "*[a  b](/ab) [x y z](/u)*",
            &unbound,
            9..10,
            Ok("*[a  b](/ab)* [*x y* z](/u)"),
        ),
    ];
    for (source, options, range, expected) in cases {
        let with = |text: &str| {
            let tail = if text.contains("docs*]") {
                definition
            } else {
                "\n"
            };
            String::from(text) + tail
        };
        let mut document = Document::parse(with(source), options).unwrap();
        document.normalize();
        let block = blocks(&document)[0];
        let mut editor = document.edit(MarkdownOptions::default());
        let result = editor.unemphasize(block, range.clone());
        document = editor.commit();
        let got = result
            .map(|()| base_markdown::to_markdown(&document).unwrap())
            .map_err(|refusal| refusal.message.rule_id);
        let expected = expected.map(with);
        assert_eq!(got, expected, "{:?} {:?}", source, range);
    }
}

/// Taking attention out of two spans inside one bound shortcut makes it full once, and an empty
/// span inside the range, which only an edit gives, goes with the others.
#[test]
fn taking_attention_out_of_spans_inside_one_reference_and_empty_ones() {
    let gfm = ParseOptions::gfm();
    let source = "[*a* b *c*] x\n\n[*a* b *c*]: /d\n";
    let mut document = Document::parse(String::from(source), &gfm).unwrap();
    document.normalize();
    let block = blocks(&document)[0];
    let mut editor = document.edit(MarkdownOptions::default());
    editor.unemphasize(block, 0..5).unwrap();
    document = editor.commit();
    assert_eq!(
        base_markdown::to_markdown(&document).unwrap(),
        "[a b c][*a* b *c*] x\n\n[*a* b *c*]: /d\n"
    );
    // `a `, empty emphasis and `b`.
    let mut document = Document::parse(String::new(), &gfm).unwrap();
    let block = paragraph_of(&mut document);
    text(&mut document, block, "a ");
    document
        .append_child(block, EventKind::Start(Tag::Emphasis))
        .unwrap();
    text(&mut document, block, "b");
    let mut editor = document.edit(MarkdownOptions::default());
    editor.unemphasize(block, 0..3).unwrap();
    document = editor.commit();
    assert_eq!(base_markdown::to_markdown(&document).unwrap(), "a b\n");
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
        document = editor.commit();
        let output = base_markdown::to_markdown(&document).unwrap();
        assert_eq!(output, written, "{:?}", source);
        let mut back = Document::parse(output, &unbound).unwrap();
        back.normalize();
        assert_eq!(html(&back), html(&document), "{:?}", source);
    }
}

/// The check writes references by name, as they bind in the tree, so it sees what they join in
/// place: under `gfm()`, a footnote call that striking merges with the bound collapsed reference
/// after it would read back as a full reference, `[^n][r]`, which the check refuses, or the
/// whole document writes and reads back.
#[test]
fn the_check_writes_references_by_name_as_in_place() {
    let gfm = ParseOptions::gfm();
    let source = "- [ ] a**st**[q *z*][][^n]~~[r][]~~[R]z\n\n[r]: /r\n\n[^n]: note\n";
    let html = |document: &Document<String>| {
        let mut html = String::new();
        document
            .render_html(&base_markdown::CompileOptions::default(), &mut html)
            .unwrap();
        html
    };
    for range in [0..14, 0..12, 5..14] {
        let mut document = Document::parse(String::from(source), &gfm).unwrap();
        document.normalize();
        let block = blocks(&document)[0];
        let before = snapshot(&document);
        let mut editor = document.edit(MarkdownOptions::default());
        let result = editor.strike(block, range.clone());
        document = editor.commit();
        match result {
            Ok(()) => {
                let written = base_markdown::to_markdown(&document).unwrap();
                let mut back = Document::parse(written, &gfm).unwrap();
                back.normalize();
                assert_eq!(html(&back), html(&document), "{:?}", range);
            }
            Err(_) => assert_eq!(snapshot(&document), before, "{:?}", range),
        }
    }
}

/// The definition before a block is its previous sibling, past at most one separator, as
/// `normalize` leaves at most one between two blocks: past one, a block that would start an HTML
/// block has a spelling on the line after the definition, which it continues; past two, in a tree
/// that is not normalized, the definition counts as none, so it is refused, changing nothing.
#[test]
fn the_definition_before_a_block_is_past_at_most_one_separator() {
    for separators in 0..3 {
        let unbound = ParseOptions::default();
        let source = String::from("[d]: /u\n*<div>* a\n");
        let mut document = Document::parse(source, &unbound).unwrap();
        let root = document.root();
        let block = blocks(&document)[0];
        for _ in 0..separators {
            let separator = EventKind::Separator {
                value: Text::Literal("\n"),
                conditional: false,
            };
            let separator = document.append_child(root, separator).unwrap();
            document.detach(separator).unwrap();
            document.attach(root, separator, Some(block)).unwrap();
        }
        let before = snapshot(&document);
        let mut editor = document.edit(MarkdownOptions::default());
        let result = editor.unemphasize(block, 0..1);
        document = editor.commit();
        match separators {
            0 | 1 => {
                assert_eq!(result, Ok(()), "{}", separators);
                let written = base_markdown::to_markdown(&document).unwrap();
                assert_eq!(written, "[d]: /u\n    <div> a\n", "{}", separators);
            }
            _ => {
                let rule = result.unwrap_err().message.rule_id;
                assert_eq!(rule, "unwritable-node");
                assert_eq!(snapshot(&document), before);
            }
        }
    }
}

/// A block with no parent, detached or built and then detached, has no place, so it is checked
/// alone: it has no definition before it, and its edit is done as for a block alone, or
/// refused where alone it has no spelling.
#[test]
fn an_edit_of_a_detached_block_checks_it_alone() {
    let unbound = ParseOptions::default();
    for (source, expected) in [
        ("[d]: /u\n*a* b\n", Ok(())),
        ("[d]: /u\n*<div>* b\n", Err("unwritable-node")),
    ] {
        let mut document = Document::parse(String::from(source), &unbound).unwrap();
        let block = blocks(&document)[0];
        document.detach(block).unwrap();
        let before = snapshot(&document);
        let mut editor = document.edit(MarkdownOptions::default());
        let result = editor.unemphasize(block, 0..1);
        document = editor.commit();
        assert_eq!(result.map_err(|refusal| refusal.message.rule_id), expected);
        if expected.is_err() {
            assert_eq!(snapshot(&document), before, "{:?}", source);
        }
    }
    // Built with `append_child`, then detached.
    let mut document = Document::parse(String::from("[d]: /u\n"), &unbound).unwrap();
    let block = paragraph_of(&mut document);
    text(&mut document, block, "a b");
    document.detach(block).unwrap();
    let mut editor = document.edit(MarkdownOptions::default());
    editor.emphasize(block, 0..1).unwrap();
    editor.strong(block, 2..3).unwrap();
}

/// An edit that is refused once it has planned on a copy of the block takes back the copy and
/// its explicit spellings, and the block keeps its own.
#[test]
fn a_refused_edit_takes_back_the_spellings_of_its_copy() {
    let source = String::from("[d]: /u\n*<div>* <https://e> <https://f>\n");
    let mut document = Document::parse(source, &ParseOptions::default()).unwrap();
    let block = blocks(&document)[0];
    document.detach(block).unwrap();
    let links: Vec<NodeId> = document
        .descendants(block)
        .filter(|&id| {
            matches!(
                document.node(id).unwrap().kind,
                EventKind::Start(Tag::Link(_))
            )
        })
        .collect();
    let explicit = Some(NodeSyntax::Link {
        form: LinkForm::Explicit,
    });
    document.set_syntax(links[0], explicit.clone()).unwrap();
    document.set_syntax(links[1], None).unwrap();
    let before = snapshot(&document);
    let mut editor = document.edit(MarkdownOptions::default());
    let result = editor.unemphasize(block, 0..1);
    document = editor.commit();
    assert_eq!(
        result.map_err(|refusal| refusal.message.rule_id),
        Err("unwritable-node")
    );
    assert_eq!(snapshot(&document), before);
    assert_eq!(document.syntax(links[0]), explicit);
    assert_eq!(document.syntax(links[1]), None);
    // The table holds the block's spellings and no copy's.
    #[cfg(feature = "serde")]
    {
        let wire = serde_json::to_value(&document).unwrap();
        assert_eq!(wire["syntax"]["entries"].as_array().unwrap().len(), 2);
        assert!(
            wire["syntax"]["slots"].as_array().unwrap().len() <= document.slots().len(),
            "{}",
            wire["syntax"]
        );
    }
}

// Put `count` separators in `parent` before its child `before`, as a built or edited tree can
// hold them.
fn separators_before(
    document: &mut Document<String>,
    parent: NodeId,
    before: NodeId,
    count: usize,
) {
    for _ in 0..count {
        let separator = EventKind::Separator {
            value: Text::Literal("\n"),
            conditional: false,
        };
        let separator = document.append_child(parent, separator).unwrap();
        document.detach(separator).unwrap();
        document.attach(parent, separator, Some(before)).unwrap();
    }
}

/// A task item's paragraph, written after its checkbox, is the item's first child, past at most
/// one separator, as `normalize` leaves none before an item's first block: past one, a first line
/// that would start an HTML block has a spelling after the checkbox; past two, in a tree that is
/// not normalized, the paragraph is checked as no task's, where it has none, so it is refused,
/// changing nothing. A paragraph that is not the item's first block, or that has no item, is no
/// task's.
#[test]
fn a_task_paragraph_is_the_first_child_past_at_most_one_separator() {
    let gfm = ParseOptions::gfm();
    let item = |document: &Document<String>| {
        let block = blocks(document)[0];
        (document.node(block).unwrap().parent().unwrap(), block)
    };
    for separators in 0..3 {
        let source = String::from("- [ ] *<div>* a\n");
        let mut document = Document::parse(source, &gfm).unwrap();
        let (parent, block) = item(&document);
        separators_before(&mut document, parent, block, separators);
        let before = snapshot(&document);
        let mut editor = document.edit(MarkdownOptions::default());
        let result = editor.unemphasize(block, 0..1);
        document = editor.commit();
        if separators < 2 {
            assert_eq!(result, Ok(()), "{}", separators);
            let written = base_markdown::to_markdown(&document).unwrap();
            assert_eq!(written, "- [ ] <div> a\n", "{}", separators);
        } else {
            let rule = result.unwrap_err().message.rule_id;
            assert_eq!(rule, "unwritable-node");
            assert_eq!(snapshot(&document), before);
        }
    }
    // The item's second paragraph, after a separator and its first, and a detached task
    // paragraph, are each checked alone, where the first line has no spelling.
    let source = String::from("- [ ] a\n\n  *<div>* b\n");
    let mut document = Document::parse(source, &gfm).unwrap();
    let (parent, first) = item(&document);
    separators_before(&mut document, parent, first, 1);
    let second = blocks(&document)[1];
    let mut detached = Document::parse(String::from("- [ ] *<div>* a\n"), &gfm).unwrap();
    let block = item(&detached).1;
    detached.detach(block).unwrap();
    for (document, block) in [(document, second), (detached, block)] {
        let before = snapshot(&document);
        let mut editor = document.edit(MarkdownOptions::default());
        let rule = editor.unemphasize(block, 0..1).unwrap_err().message.rule_id;
        let document = editor.commit();
        assert_eq!(rule, "unwritable-node");
        assert_eq!(snapshot(&document), before);
    }
}
