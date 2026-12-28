// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! The helpers that `tests/document_normalize.rs` and the crate's tests taken from it,
//! `src/markdown/tests/document_normalize.rs`, share, which each includes, so that each is written
//! once.

#![allow(dead_code)]

use crate::support;
use crate::support::linear::assert_linear;
use crate::support::session::{commit_unchanged, edit, Read};
use base_markdown::stream::Target;
use base_markdown::{
    stream::{Event, EventKind, StreamError, Tag, TagKind, Text},
    Document, DocumentBuilder, Editor, NodeId, ParseOptions, View,
};
use std::time::Instant;

pub(crate) fn event(
    kind: EventKind<'static>,
    span: std::ops::Range<usize>,
) -> Result<Event<'static>, StreamError> {
    Ok(Event { kind, span })
}

pub(crate) fn text(value: &str) -> Result<Event<'static>, StreamError> {
    event(EventKind::Text(Text::from(value.to_owned())), 0..0)
}

pub(crate) fn start(tag: Tag<'static>) -> Result<Event<'static>, StreamError> {
    event(EventKind::Start(tag), 0..0)
}

pub(crate) fn end(kind: TagKind) -> Result<Event<'static>, StreamError> {
    event(EventKind::End(kind), 0..0)
}

pub(crate) fn separator() -> Result<Event<'static>, StreamError> {
    event(
        EventKind::Separator {
            value: Text::Literal("\n"),
            conditional: false,
        },
        0..0,
    )
}

/// Wrap phrasing events in a document and paragraph, and build a document over `source`.
pub(crate) fn build_in(
    source: &str,
    phrasing: Vec<Result<Event<'static>, StreamError>>,
) -> base_markdown::Editor<String> {
    let mut events = vec![
        start(Tag::Document {
            line_ending: None,
            frontmatter: None,
        }),
        start(Tag::Paragraph),
    ];
    events.extend(phrasing);
    events.push(end(TagKind::Paragraph));
    events.push(end(TagKind::Document));
    let mut builder = DocumentBuilder::new();
    builder
        .consume(&mut events.into_iter(), usize::MAX)
        .unwrap();
    builder
        .finish(source.to_owned(), base_markdown::MarkdownOptions::default())
        .unwrap()
}

pub(crate) fn build(phrasing: Vec<Result<Event<'static>, StreamError>>) -> Editor<String> {
    build_in("", phrasing)
}

pub(crate) fn attention(
    tag: Tag<'static>,
    kind: TagKind,
    children: Vec<Result<Event<'static>, StreamError>>,
) -> Vec<Result<Event<'static>, StreamError>> {
    let mut events = vec![start(tag)];
    events.extend(children);
    events.push(end(kind));
    events
}

pub(crate) fn emphasis(
    children: Vec<Result<Event<'static>, StreamError>>,
) -> Vec<Result<Event<'static>, StreamError>> {
    attention(Tag::Emphasis, TagKind::Emphasis, children)
}

pub(crate) fn strong(
    children: Vec<Result<Event<'static>, StreamError>>,
) -> Vec<Result<Event<'static>, StreamError>> {
    attention(Tag::Strong, TagKind::Strong, children)
}

pub(crate) fn delete(
    children: Vec<Result<Event<'static>, StreamError>>,
) -> Vec<Result<Event<'static>, StreamError>> {
    attention(Tag::Delete, TagKind::Delete, children)
}

/// The destination of a link, read from a document or from a session through its view, which
/// commits nothing, so that what normalizing did is read before the commit normalizes again.
pub(crate) trait Destination: Read {
    /// The destination of the link `id`, its own or its definition's, or nothing.
    fn destination(&self, id: NodeId) -> String;
}

impl<S: AsRef<str>> Destination for Document<S> {
    fn destination(&self, id: NodeId) -> String {
        self.resolve()
            .destination(id)
            .map_or(String::new(), |(destination, _)| destination.to_owned())
    }
}

impl<S: AsRef<str>> Destination for View<'_, S> {
    fn destination(&self, id: NodeId) -> String {
        self.resolve()
            .destination(id)
            .map_or(String::new(), |(destination, _)| destination.to_owned())
    }
}

impl<S: AsRef<str>> Destination for Editor<S> {
    fn destination(&self, id: NodeId) -> String {
        self.view().destination(id)
    }
}

/// A tree for a check to normalize: a document, which it opens a session over, or a session
/// whose edits built the tree, in which it normalizes, so that normalizing meets the tree as the
/// edits left it, where a commit would have normalized it first.
pub(crate) trait IntoSession<S> {
    fn session(self) -> Editor<S>;
}

impl<S: AsRef<str>> IntoSession<S> for Document<S> {
    fn session(self) -> Editor<S> {
        edit(self)
    }
}

impl<S: AsRef<str>> IntoSession<S> for Editor<S> {
    fn session(self) -> Editor<S> {
        self
    }
}

/// A session over an empty document, for edits to build a tree in.
pub(crate) fn new_session() -> Editor<String> {
    edit(Document::parse(String::new(), &ParseOptions::default()).unwrap())
}

/// A compact description of the subtree at `id`.
pub(crate) fn describe<T: Destination + ?Sized>(document: &T, id: NodeId) -> String {
    let node = document.node(id).unwrap();
    let children = || {
        document
            .children(id)
            .map(|child| describe(document, child))
            .collect::<Vec<_>>()
            .join(" ")
    };
    match &node.kind {
        EventKind::Text(value) => format!("{:?}", value.resolve(document.source()).unwrap()),
        EventKind::Separator { .. } => "separator".into(),
        EventKind::HardBreak => "break".into(),
        EventKind::Start(Tag::Emphasis) => format!("emphasis({})", children()),
        EventKind::Start(Tag::Strong) => format!("strong({})", children()),
        EventKind::Start(Tag::Delete) => format!("delete({})", children()),
        EventKind::Start(Tag::Paragraph { .. }) => format!("paragraph({})", children()),
        EventKind::Start(Tag::Item { checked, spread }) => format!(
            "item{}{}({})",
            if checked.is_some() { " task" } else { "" },
            if *spread { " spread" } else { "" },
            children()
        ),
        EventKind::Start(Tag::Document { .. }) => children(),
        EventKind::Start(Tag::Heading(_)) => format!("heading({})", children()),
        EventKind::Start(Tag::TableCell) => format!("cell({})", children()),
        EventKind::SoftBreak(_) => "soft".into(),
        EventKind::Code { value, language } => format!(
            "code {:?}{}",
            value.resolve(document.source()).unwrap(),
            language.as_ref().map_or(String::new(), |language| format!(
                " {:?}",
                language.resolve(document.source()).unwrap()
            ))
        ),
        EventKind::Start(Tag::Link(target)) => format!(
            "link {:?}({})",
            match target.destination() {
                Some((destination, _)) =>
                    destination.resolve(document.source()).unwrap().to_owned(),
                None => document.destination(id),
            },
            children()
        ),
        kind => format!("{kind:?}({})", children()),
    }
}

pub(crate) fn concat<T>(parts: impl IntoIterator<Item = Vec<T>>) -> Vec<T> {
    parts.into_iter().flatten().collect()
}

pub(crate) fn link(
    children: Vec<Result<Event<'static>, StreamError>>,
) -> Vec<Result<Event<'static>, StreamError>> {
    attention(
        Tag::Link(Target::Resource {
            destination: Text::Literal("http://a.b"),
            title: None,
        }),
        TagKind::Link,
        children,
    )
}

pub(crate) fn code(
    value: &'static str,
    language: Option<&'static str>,
) -> Result<Event<'static>, StreamError> {
    event(
        EventKind::Code {
            value: Text::Literal(value),
            language: language.map(Text::Literal),
        },
        0..0,
    )
}

pub(crate) fn soft() -> Result<Event<'static>, StreamError> {
    event(EventKind::SoftBreak(Text::Literal("\n")), 0..0)
}

pub(crate) fn hard() -> Result<Event<'static>, StreamError> {
    event(EventKind::HardBreak, 0..0)
}

/// Build a document of block events.
pub(crate) fn build_blocks(blocks: Vec<Result<Event<'static>, StreamError>>) -> Editor<String> {
    build_blocks_with(blocks, ParseOptions::default())
}

/// Build a document of block events, valid under `options`, which it records.
pub(crate) fn build_blocks_with(
    blocks: Vec<Result<Event<'static>, StreamError>>,
    options: ParseOptions,
) -> Editor<String> {
    let mut events = vec![start(Tag::Document {
        line_ending: None,
        frontmatter: None,
    })];
    events.extend(blocks);
    events.push(end(TagKind::Document));
    let mut builder = DocumentBuilder::with_options(options);
    builder
        .consume(&mut events.into_iter(), usize::MAX)
        .unwrap();
    builder
        .finish(String::new(), base_markdown::MarkdownOptions::default())
        .unwrap()
}

pub(crate) fn paragraph(
    children: Vec<Result<Event<'static>, StreamError>>,
) -> Vec<Result<Event<'static>, StreamError>> {
    attention(Tag::Paragraph, TagKind::Paragraph, children)
}

pub(crate) fn heading(
    children: Vec<Result<Event<'static>, StreamError>>,
) -> Vec<Result<Event<'static>, StreamError>> {
    attention(Tag::Heading(1), TagKind::Heading, children)
}

/// A table of one cell holding `children`, with the separator the parser puts after its row.
pub(crate) fn table(
    children: Vec<Result<Event<'static>, StreamError>>,
) -> Vec<Result<Event<'static>, StreamError>> {
    let mut row = attention(
        Tag::TableRow,
        TagKind::TableRow,
        attention(Tag::TableCell, TagKind::TableCell, children),
    );
    row.push(separator());
    attention(
        Tag::Table {
            alignments: Box::new([base_markdown::AlignKind::None]),
        },
        TagKind::Table,
        attention(Tag::TableHead, TagKind::TableHead, row),
    )
}

pub(crate) fn html(value: &'static str) -> Result<Event<'static>, StreamError> {
    event(
        EventKind::Html {
            value: Text::Literal(value),
            block: false,
        },
        0..0,
    )
}

/// Time normalizing the document from `build`, without serializing, for trees nested deeper than the serializer recurses comfortably, and check what is left with `check`.
pub(crate) fn assert_normalize_only_linear(
    label: &str,
    size: usize,
    build: impl Fn(usize) -> Editor<String>,
    check: impl Fn(&Document<String>, usize),
) {
    assert_linear(label, size, |size| {
        let mut editor = build(size);
        let started = Instant::now();
        editor.normalize();
        let elapsed = started.elapsed();
        let document = commit_unchanged(editor);
        assert!(support::unchanged_by_normalize(&document));
        check(&document, size);
        elapsed
    });
}

/// A block of a list tree built through the document API, which keeps paragraph and item rendering hints in step with the list.
pub(crate) enum Block {
    Paragraph(Vec<EventKind<'static>>),
    /// A paragraph that, first in an item, makes it an unchecked task.
    Task(Vec<EventKind<'static>>),
    /// A list's start and tightness, and each item's recorded spread and blocks.
    List(Option<u32>, bool, Vec<(bool, Vec<Block>)>),
    Code,
    Quote(Vec<Block>),
    Footnote(Vec<Block>),
    /// A heading of rank 1 and its phrasing.
    Heading(Vec<EventKind<'static>>),
    /// A table of a head row of one cell, `x`.
    Table,
    Leaf(EventKind<'static>),
    Separator,
}

pub(crate) fn append_block(editor: &mut Editor<String>, parent: NodeId, block: &Block) {
    match block {
        Block::Paragraph(phrasing) | Block::Task(phrasing) => {
            let id = editor
                .append_child(parent, EventKind::Start(Tag::Paragraph))
                .unwrap();
            for kind in phrasing {
                editor.append_child(id, kind.clone()).unwrap();
            }
        }
        Block::List(start, tight, items) => {
            let list = editor
                .append_child(
                    parent,
                    EventKind::Start(Tag::List {
                        start: *start,
                        tight: *tight,
                    }),
                )
                .unwrap();
            for (spread, blocks) in items {
                let checked = matches!(blocks.first(), Some(Block::Task(_))).then_some(false);
                let item = editor
                    .append_child(
                        list,
                        EventKind::Start(Tag::Item {
                            checked,
                            spread: *spread,
                        }),
                    )
                    .unwrap();
                for block in blocks {
                    append_block(editor, item, block);
                }
            }
        }
        Block::Quote(blocks) => {
            let quote = editor
                .append_child(parent, EventKind::Start(Tag::BlockQuote))
                .unwrap();
            for block in blocks {
                append_block(editor, quote, block);
            }
        }
        Block::Footnote(blocks) => {
            // Numbered in order, as an edit adds no second definition of an identifier.
            let number = 1 + editor
                .view()
                .slots()
                .flatten()
                .filter(|node| {
                    matches!(node.kind, EventKind::Start(Tag::FootnoteDefinition { .. }))
                })
                .count();
            let definition = editor
                .append_child(
                    parent,
                    EventKind::Start(Tag::FootnoteDefinition {
                        identifier: Text::from(number.to_string()),
                        label: None,
                    }),
                )
                .unwrap();
            for block in blocks {
                append_block(editor, definition, block);
            }
        }
        Block::Heading(phrasing) => {
            let id = editor
                .append_child(parent, EventKind::Start(Tag::Heading(1)))
                .unwrap();
            for kind in phrasing {
                editor.append_child(id, kind.clone()).unwrap();
            }
        }
        Block::Table => {
            let mut id = parent;
            for tag in [
                Tag::Table {
                    alignments: Box::new([base_markdown::AlignKind::None]),
                },
                Tag::TableHead,
                Tag::TableRow,
                Tag::TableCell,
            ] {
                id = editor.append_child(id, EventKind::Start(tag)).unwrap();
            }
            editor
                .append_child(id, EventKind::Text(Text::from("x".to_owned())))
                .unwrap();
            // The separator the parser puts after the head's row.
            let head = editor.view().node(id).unwrap().parent().unwrap();
            let head = editor.view().node(head).unwrap().parent().unwrap();
            editor
                .append_child(
                    head,
                    EventKind::Separator {
                        value: Text::Literal("\n"),
                        conditional: false,
                    },
                )
                .unwrap();
        }
        Block::Leaf(kind) => {
            editor.append_child(parent, kind.clone()).unwrap();
        }
        Block::Separator => {
            editor
                .append_child(
                    parent,
                    EventKind::Separator {
                        value: Text::Literal("\n"),
                        conditional: false,
                    },
                )
                .unwrap();
        }
        Block::Code => {
            editor
                .append_child(
                    parent,
                    EventKind::CodeBlock {
                        value: Text::from("x\n".to_owned()),
                        info: None,
                        fence: None,
                        unclosed: false,
                    },
                )
                .unwrap();
        }
    }
}

/// The tree of `block`, built by edits in a session, which is given before its commit, as the
/// commit would normalize it, so that what is checked of it meets it as the edits left it.
pub(crate) fn build_list(block: &Block) -> Editor<String> {
    let mut editor = new_session();
    let root = editor.view().root();
    append_block(&mut editor, root, block);
    editor
}

pub(crate) fn rendered<T: Read + ?Sized>(document: &T) -> String {
    document.html().trim_end().to_owned()
}

/// The cells of a row, each with its text.
pub(crate) type Row = Vec<&'static str>;

/// A table of columns aligned as `alignments`, and of `groups`, each a head or body of rows of
/// cells, each with its text.
pub(crate) fn shaped_table(
    alignments: &[base_markdown::AlignKind],
    groups: Vec<(TagKind, Vec<Row>)>,
) -> Editor<String> {
    let mut events = Vec::new();
    for (kind, rows) in groups {
        let tag = match kind {
            TagKind::TableHead => Tag::TableHead,
            _ => Tag::TableBody,
        };
        let mut group = Vec::new();
        for row in rows {
            let mut cells = Vec::new();
            for value in row {
                let children = if value.is_empty() {
                    vec![]
                } else {
                    vec![text(value)]
                };
                cells.extend(attention(Tag::TableCell, TagKind::TableCell, children));
            }
            group.extend(attention(Tag::TableRow, TagKind::TableRow, cells));
            group.push(separator());
        }
        events.extend(attention(tag, kind, group));
        events.push(separator());
    }
    build_blocks(attention(
        Tag::Table {
            alignments: alignments.into(),
        },
        TagKind::Table,
        events,
    ))
}
