// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! The helpers that `tests/editor_attention.rs` and the crate's tests taken from it,
//! `src/markdown/tests/editor_attention.rs`, share, which each includes, so that each is written
//! once.

#![allow(dead_code)]

use crate::support::session::{edit, NodeData, Read};
use base_markdown::stream::{Event, EventKind, Tag, Target, Text};
use base_markdown::{
    Document, DocumentEvents, Editor, NodeId, NodeRef, ParseOptions, Refusal, Resolution,
    ViewResolution,
};

// What the tests read of a resolution: a document's own, or an editing session's.
pub(crate) trait Resolves {
    fn source(&self) -> &str;
    fn node(&self, id: NodeId) -> Option<NodeData<'_>>;
    fn children(&self, id: NodeId) -> Box<dyn Iterator<Item = NodeId> + '_>;
    fn subtree_events(&self, id: NodeId) -> DocumentEvents<'_, String>;
}

impl Resolves for Resolution<'_, String> {
    fn source(&self) -> &str {
        self.document().source()
    }
    fn node(&self, id: NodeId) -> Option<NodeData<'_>> {
        self.document().node(id).map(NodeData::from)
    }
    fn children(&self, id: NodeId) -> Box<dyn Iterator<Item = NodeId> + '_> {
        Box::new(self.document().children(id))
    }
    fn subtree_events(&self, id: NodeId) -> DocumentEvents<'_, String> {
        Resolution::subtree_events(self, id)
    }
}

impl Resolves for ViewResolution<'_, String> {
    fn source(&self) -> &str {
        self.view().source()
    }
    fn node(&self, id: NodeId) -> Option<NodeData<'_>> {
        self.view().node(id).map(NodeData::from)
    }
    fn children(&self, id: NodeId) -> Box<dyn Iterator<Item = NodeId> + '_> {
        let children = self.view().node(id).into_iter().flat_map(NodeRef::children);
        Box::new(children.map(NodeRef::id))
    }
    fn subtree_events(&self, id: NodeId) -> DocumentEvents<'_, String> {
        ViewResolution::subtree_events(self, id)
    }
}

// A character of a block's visible text, with the attention around it, emphasis, strong and
// strikethrough, the innermost span of each that holds it, and whether it is the syntax of a
// reference that nothing binds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Visible {
    pub(crate) character: char,
    pub(crate) attention: [bool; 3],
    pub(crate) span: [Option<NodeId>; 3],
    pub(crate) syntax: bool,
}

pub(crate) fn attention_index(tag: &Tag<'_>) -> Option<usize> {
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
pub(crate) fn visible(resolution: &impl Resolves, block: NodeId) -> Vec<Visible> {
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
                EventKind::End(_) => match document.node(id).unwrap().kind() {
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
        let node = &document.node(id).unwrap().kind();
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
pub(crate) fn snapshot(document: &impl Read) -> Vec<String> {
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
pub(crate) fn blocks<T: Read + ?Sized>(document: &T) -> Vec<NodeId> {
    document
        .descendants(document.root())
        .filter(|&id| {
            matches!(
                document.node(id).unwrap().kind(),
                EventKind::Start(Tag::Paragraph | Tag::Heading(_) | Tag::TableCell)
            )
        })
        .collect()
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Kind {
    Emphasis,
    Strong,
    Strike,
    Unemphasis,
    Unstrong,
    Unstrike,
}

impl Kind {
    pub(crate) fn apply(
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
}

// Attention of each kind, nested, adjacent and around links, references and code, and blocks
// whose first line starts with inline HTML once attention is taken out of it, after a definition,
// in a task item and after other blocks.
pub(crate) const ATTENTION: &[&str] = &[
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

pub(crate) fn paragraph_of(editor: &mut Editor<String>) -> NodeId {
    let root = editor.view().root();
    editor
        .append_child(root.id(), EventKind::Start(Tag::Paragraph))
        .unwrap()
}

pub(crate) fn text(editor: &mut Editor<String>, parent: NodeId, value: &'static str) {
    editor
        .append_child(parent, EventKind::Text(Text::Literal(value)))
        .unwrap();
}

// `a [b [^n] c](/u) d` with the footnote defined, and a bound call outside the link, in the
// session that built it, as its commit would make the call in the link text.
pub(crate) fn built_calls_in_links() -> Editor<String> {
    let options = ParseOptions::gfm();
    let document = Document::parse(String::from("[^n]: x\n"), &options).unwrap();
    let mut editor = edit(document);
    let paragraph = paragraph_of(&mut editor);
    text(&mut editor, paragraph, "a ");
    let target = Target::Resource {
        destination: Text::Literal("/u"),
        title: None,
    };
    let link = editor
        .append_child(paragraph, EventKind::Start(Tag::Link(target)))
        .unwrap();
    text(&mut editor, link, "b ");
    let call = EventKind::FootnoteReference {
        identifier: Text::Literal("N"),
        label: Some(Text::Literal("n")),
    };
    editor.append_child(link, call.clone()).unwrap();
    text(&mut editor, link, " c");
    text(&mut editor, paragraph, " d ");
    editor.append_child(paragraph, call).unwrap();
    editor
}
