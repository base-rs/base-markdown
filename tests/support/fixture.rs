// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! Declarative test inputs, converted to the public document AST before rendering.
//! These types describe fixtures only; there is no parser or renderer implementation here.
#![allow(dead_code)]
use super::session::Read;
use base_markdown::stream::Text as EventText;
pub use base_markdown::{AlignKind, CodeFence, ReferenceKind};
use base_markdown::{
    Committed, Document, DocumentBuilder, Editor, MarkdownOptions, NodeId, NodeRef, NodeSyntax,
    ParseOptions,
};

use base_markdown::stream::{Event, EventKind, Reference, Tag, Target};
/// Historical source coordinates retained only as fixture descriptions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Position([usize; 6]);

impl Position {
    pub fn new(a: usize, b: usize, c: usize, d: usize, e: usize, f: usize) -> Self {
        Self([a, b, c, d, e, f])
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Node {
    Fragment(Fragment),
    Root(Root),
    Paragraph(Paragraph),
    Heading(Heading),
    ThematicBreak(ThematicBreak),
    Blockquote(Blockquote),
    List(List),
    ListItem(ListItem),
    Html(Html),
    Definition(Definition),
    Text(Text),
    Emphasis(Emphasis),
    Strong(Strong),
    InlineCode(InlineCode),
    Break(Break),
    Link(Link),
    Image(Image),
    LinkReference(LinkReference),
    ImageReference(ImageReference),
    FootnoteDefinition(FootnoteDefinition),
    FootnoteReference(FootnoteReference),
    Table(Table),
    TableRow(TableRow),
    TableCell(TableCell),
    Delete(Delete),
    Code(Code),
    Frontmatter(Frontmatter),
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fragment {
    pub children: Vec<Node>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Root {
    pub children: Vec<Node>,
    pub position: Option<Position>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Paragraph {
    pub children: Vec<Node>,
    pub position: Option<Position>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Heading {
    pub children: Vec<Node>,
    pub position: Option<Position>,
    pub depth: u8,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThematicBreak {
    pub position: Option<Position>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Blockquote {
    pub children: Vec<Node>,
    pub position: Option<Position>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct List {
    pub children: Vec<Node>,
    pub position: Option<Position>,
    pub ordered: bool,
    pub start: Option<u32>,
    pub spread: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListItem {
    pub children: Vec<Node>,
    pub position: Option<Position>,
    pub spread: bool,
    pub checked: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Html {
    pub value: String,
    pub position: Option<Position>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Definition {
    pub position: Option<Position>,
    pub url: String,
    pub title: Option<String>,
    pub identifier: String,
    pub label: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Text {
    pub value: String,
    pub position: Option<Position>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Emphasis {
    pub children: Vec<Node>,
    pub position: Option<Position>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Strong {
    pub children: Vec<Node>,
    pub position: Option<Position>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InlineCode {
    pub value: String,
    pub position: Option<Position>,
    pub lang: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Break {
    pub position: Option<Position>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub children: Vec<Node>,
    pub position: Option<Position>,
    pub url: String,
    pub title: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    pub position: Option<Position>,
    pub alt: String,
    pub url: String,
    pub title: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkReference {
    pub children: Vec<Node>,
    pub position: Option<Position>,
    pub reference_kind: ReferenceKind,
    pub identifier: String,
    pub label: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImageReference {
    pub position: Option<Position>,
    pub alt: String,
    pub reference_kind: ReferenceKind,
    pub identifier: String,
    pub label: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FootnoteDefinition {
    pub children: Vec<Node>,
    pub position: Option<Position>,
    pub identifier: String,
    pub label: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FootnoteReference {
    pub position: Option<Position>,
    pub identifier: String,
    pub label: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Table {
    pub children: Vec<Node>,
    pub position: Option<Position>,
    pub align: Vec<AlignKind>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TableRow {
    pub children: Vec<Node>,
    pub position: Option<Position>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TableCell {
    pub children: Vec<Node>,
    pub position: Option<Position>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Delete {
    pub children: Vec<Node>,
    pub position: Option<Position>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Code {
    pub value: String,
    pub position: Option<Position>,
    pub lang: Option<String>,
    pub meta: Option<String>,
    pub fence: Option<CodeFence>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frontmatter {
    pub value: String,
    pub info: String,
    pub fence: char,
    pub fence_length: usize,
    pub closing_fence_length: usize,
    pub position: Option<Position>,
}

impl Node {
    pub fn to_markdown(&self) -> String {
        to_markdown(self).unwrap()
    }
    pub fn children(&self) -> Option<&Vec<Node>> {
        match self {
            Self::Fragment(n) => Some(&n.children),
            Self::Root(n) => Some(&n.children),
            Self::Paragraph(n) => Some(&n.children),
            Self::Heading(n) => Some(&n.children),
            Self::Blockquote(n) => Some(&n.children),
            Self::List(n) => Some(&n.children),
            Self::ListItem(n) => Some(&n.children),
            Self::Emphasis(n) => Some(&n.children),
            Self::Strong(n) => Some(&n.children),
            Self::Link(n) => Some(&n.children),
            Self::LinkReference(n) => Some(&n.children),
            Self::FootnoteDefinition(n) => Some(&n.children),
            Self::Table(n) => Some(&n.children),
            Self::TableRow(n) => Some(&n.children),
            Self::TableCell(n) => Some(&n.children),
            Self::Delete(n) => Some(&n.children),
            _ => None,
        }
    }
    /// The tree as a document, under the default options, which read the inline code languages that
    /// a fixture can hold, but with references read by their definitions, as mdast, which the
    /// fixtures come from, reads them: an unbound reference reads back as text
    /// (`ParseOptions::unbound_references`). The tree is given to a `DocumentBuilder` as events, in
    /// the session that `DocumentBuilder::finish` opens over it, whose view reads it as the events
    /// give it, not normalized. The frontmatter, which the fixture holds as a node at the top or
    /// among the top's children, becomes the root's; a fence the builder does not give is set in
    /// that session, which `edit` is given, and what it returns. Only the crate's own tests, of
    /// writing trees that are not normalized, end the session without its commit
    /// (`src/markdown/tests.rs`).
    pub fn edit<R>(&self, edit: impl for<'id> FnOnce(Editor<'id>) -> R) -> R {
        let options = ParseOptions {
            unbound_references: false,
            ..ParseOptions::default()
        };
        // The tree is given as events, as a producer gives one, so that the session's view reads
        // it as the fixture describes it, which edits would not leave.
        let empty = Document::parse(String::new(), &options).unwrap();
        let EventKind::Start(Tag::Document { line_ending, .. }) = empty.root().kind().clone()
        else {
            unreachable!("the root is a document")
        };
        let frontmatter = match self {
            Self::Frontmatter(n) => Some(n),
            _ => self.children().and_then(|children| {
                children.iter().find_map(|child| match child {
                    Node::Frontmatter(n) => Some(n),
                    _ => None,
                })
            }),
        };
        let mut tree = Tree::default();
        tree.add(EventKind::Start(Tag::Document {
            line_ending,
            frontmatter: frontmatter.map(|n| value(&n.value)),
        }));
        if matches!(self, Self::Root(_) | Self::Fragment(_)) {
            let children = self.children().unwrap();
            // Phrasing among blocks is put in paragraphs, as in any container of blocks.
            let blocks = !children.iter().all(phrasing);
            for child in children {
                let paragraph = blocks && phrasing(child);
                if paragraph {
                    tree.add(EventKind::Start(Tag::Paragraph));
                }
                append(&mut tree, child, false);
                if paragraph {
                    tree.close();
                }
            }
        } else if let Self::ListItem(n) = self {
            // An item is only ever in a list, so a lone item is the only item of one, which is
            // tight unless the item records spread.
            tree.add(EventKind::Start(Tag::List {
                start: None,
                tight: !n.spread,
            }));
            append(&mut tree, self, !n.spread);
            tree.close();
        } else if matches!(self, Self::TableRow(_) | Self::TableCell(_)) {
            // A row is only ever in a table, so a lone row is a table's head row, and a lone cell
            // its only cell.
            tree.add(EventKind::Start(Tag::Table {
                alignments: Box::new([]),
            }));
            tree.add(EventKind::Start(Tag::TableHead));
            let cell = matches!(self, Self::TableCell(_));
            if cell {
                tree.add(EventKind::Start(Tag::TableRow));
            }
            append(&mut tree, self, false);
            for _ in 0..2 + usize::from(cell) {
                tree.close();
            }
        } else {
            append(&mut tree, self, false);
        }
        tree.close();
        let mut builder = DocumentBuilder::with_options(options);
        builder
            .consume(&mut tree.events.into_iter().map(Ok), usize::MAX)
            .unwrap_or_else(|error| panic!("{:?} building {:?}", error, self));
        let options = base_markdown::MarkdownOptions::default();
        builder
            .finish(String::new(), options, |mut editor| {
                let Some(n) = frontmatter else {
                    return edit(editor);
                };
                let syntax = NodeSyntax::Frontmatter {
                    info: value(&n.info),
                    fence: CodeFence {
                        character: n.fence,
                        length: n.fence_length,
                        indent: 0,
                    },
                    closing_fence_length: n.closing_fence_length,
                };
                let root = editor.view().root();
                // Events carry no syntax, so a fence other than the one the root shows is set.
                if root.syntax() != Some(syntax.clone()) {
                    let root = root.id();
                    editor.set_syntax(root, Some(syntax)).unwrap();
                }
                edit(editor)
            })
            .unwrap()
    }

    /// The tree as a document, as the commit of its session (`Node::edit`) gives it, normalized.
    pub fn document(&self) -> Document {
        self.edit(|editor| editor.commit())
    }
}

// The events of a tree as it is built, with the kinds of the containers open.
#[derive(Default)]
struct Tree {
    events: Vec<Event<'static>>,
    open: Vec<Tag<'static>>,
}

impl Tree {
    // Add `kind`, opening it where it is a container's start.
    fn add(&mut self, kind: EventKind<'static>) {
        if let EventKind::Start(tag) = &kind {
            self.open.push(tag.clone());
        }
        self.events.push(Event { kind, span: 0..0 });
    }

    // Close the innermost container open.
    fn close(&mut self) {
        let tag = self.open.pop().expect("a container is open");
        self.events.push(Event {
            kind: EventKind::End(tag.kind()),
            span: 0..0,
        });
    }

    // The innermost container open.
    fn parent(&self) -> &Tag<'static> {
        self.open.last().expect("a container is open")
    }
}

fn normalize(value: &str) -> String {
    value
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_uppercase()
}

/// The stored value of a code block whose `mdast` value is `value`: each line ends in a line ending, so an empty body is `""` and a body of one blank line is `"\n"`.
fn block_value(value: &str) -> EventText<'static> {
    if value.is_empty() {
        self::value("")
    } else {
        format!("{value}\n").into()
    }
}

// An mdast inline code value keeps its line endings, which the parser reads as spaces and stores
// as such, so each becomes one.
fn code_value(value: &str) -> EventText<'static> {
    value.replace("\r\n", " ").replace(['\r', '\n'], " ").into()
}

fn value(value: &str) -> EventText<'static> {
    value.to_string().into()
}
fn title(value: &Option<String>) -> Option<EventText<'static>> {
    value.as_ref().map(|s| self::value(s))
}
/// The label of a reference or definition, as written: mdast's label is the text the label
/// reads as, which the serializer escaped, but a label here is written as it is, so a bracket
/// without a backslash before it, and a final backslash, are escaped here.
fn association(label: Option<&str>, identifier: &str) -> EventText<'static> {
    if let Some(label) = label {
        return value(&escape_label(label));
    }
    let pattern = regex::RegexBuilder::new(
        r"\\([!-/:-@\[-`{-~])|&(#(?:\d{1,7}|x[\da-f]{1,6})|[\da-z]{1,31});",
    )
    .case_insensitive(true)
    .build()
    .unwrap();
    let decoded = pattern.replace_all(identifier, |captures: &regex::Captures<'_>| {
        if let Some(escaped) = captures.get(1) {
            return escaped.as_str().to_owned();
        }
        let document = Document::parse(captures[0].to_owned(), &ParseOptions::default()).unwrap();
        let resolution = document.resolve();
        resolution.at(document.root()).unwrap().text_content()
    });
    value(&escape_label(&decoded))
}
fn escape_label(label: &str) -> String {
    let mut escaped = String::with_capacity(label.len());
    let mut backslash = false;
    for character in label.chars() {
        if matches!(character, '[' | ']') && !backslash {
            escaped.push('\\');
        }
        backslash = character == '\\' && !backslash;
        escaped.push(character);
    }
    if backslash {
        escaped.push('\\');
    }
    escaped
}
/// Whether `kind`, appended to an empty document, in a paragraph if it is phrasing, is rejected as
/// an invalid value.
pub fn rejected(kind: EventKind<'static>, phrasing: bool) -> bool {
    let document = Document::parse(String::new(), &ParseOptions::default()).unwrap();
    document.edit(MarkdownOptions::default(), |mut editor| {
        let mut parent = editor.root_id();
        if phrasing {
            parent = editor
                .append_child(parent, EventKind::Start(Tag::Paragraph))
                .unwrap();
        }
        matches!(
            editor.append_child(parent, kind),
            Err(base_markdown::stream::StreamError::InvalidValue)
        )
    })
}
fn list_spread(list: &List) -> bool {
    list.spread
        || list
            .children
            .iter()
            .any(|child| matches!(child,Node::ListItem(item) if item.spread))
}

/// Whether `node` is phrasing, which in a tree of this crate is only ever in phrasing.
fn phrasing(node: &Node) -> bool {
    matches!(
        node,
        Node::Text(_)
            | Node::Emphasis(_)
            | Node::Strong(_)
            | Node::Delete(_)
            | Node::InlineCode(_)
            | Node::Break(_)
            | Node::Link(_)
            | Node::Image(_)
            | Node::LinkReference(_)
            | Node::ImageReference(_)
            | Node::FootnoteReference(_)
    )
}

fn append(tree: &mut Tree, node: &Node, tight: bool) {
    let kind = match node {
        Node::Root(_) | Node::Fragment(_) => unreachable!("only the fixture root is transparent"),
        Node::Paragraph(_) => EventKind::Start(Tag::Paragraph),
        Node::Heading(n) => EventKind::Start(Tag::Heading(n.depth)),
        Node::ThematicBreak(_) => EventKind::Rule,
        Node::Blockquote(_) => EventKind::Start(Tag::BlockQuote),
        Node::List(n) => EventKind::Start(Tag::List {
            start: n.ordered.then_some(n.start.unwrap_or(1)),
            tight: !list_spread(n),
        }),
        Node::ListItem(n) => EventKind::Start(Tag::Item {
            checked: n
                .checked
                .filter(|_| matches!(n.children.first(), Some(Node::Paragraph(_)))),
            spread: n.spread,
        }),
        Node::Html(n) => EventKind::Html {
            value: value(&n.value),
            block: !matches!(
                tree.parent(),
                Tag::Paragraph { .. }
                    | Tag::Heading(_)
                    | Tag::Emphasis
                    | Tag::Strong
                    | Tag::Delete
                    | Tag::Link { .. }
                    | Tag::Image { .. }
                    | Tag::TableCell
            ),
        },
        Node::Text(n) => EventKind::Text(value(&n.value)),
        Node::Code(n) => EventKind::CodeBlock {
            value: block_value(&n.value),
            info: n.lang.as_ref().map(|lang| {
                value(&match &n.meta {
                    Some(meta) => format!("{lang} {meta}"),
                    None => lang.clone(),
                })
            }),
            fence: n.fence,
            unclosed: false,
        },
        Node::Definition(n) => EventKind::Definition {
            label: association(n.label.as_deref(), &n.identifier),
            destination: value(&n.url),
            title: title(&n.title),
        },
        Node::Emphasis(_) => EventKind::Start(Tag::Emphasis),
        Node::Strong(_) => EventKind::Start(Tag::Strong),
        Node::Delete(_) => EventKind::Start(Tag::Delete),
        Node::InlineCode(n) => EventKind::Code {
            value: code_value(&n.value),
            language: title(&n.lang),
        },
        Node::Break(_) => EventKind::HardBreak,
        Node::Link(n) => EventKind::Start(Tag::Link(Target::Resource {
            destination: value(&n.url),
            title: title(&n.title),
        })),
        Node::Image(n) => EventKind::Start(Tag::Image(Target::Resource {
            destination: value(&n.url),
            title: title(&n.title),
        })),
        Node::LinkReference(n) => {
            EventKind::Start(Tag::Link(Target::Reference(Box::new(Reference {
                kind: n.reference_kind,
                label: association(n.label.as_deref(), &n.identifier),
            }))))
        }
        Node::ImageReference(n) => {
            EventKind::Start(Tag::Image(Target::Reference(Box::new(Reference {
                kind: n.reference_kind,
                label: association(n.label.as_deref(), &n.identifier),
            }))))
        }
        Node::FootnoteDefinition(n) => EventKind::Start(Tag::FootnoteDefinition {
            identifier: value(&normalize(&n.identifier)),
            label: Some(value(n.label.as_deref().unwrap_or(&n.identifier))),
        }),
        Node::FootnoteReference(n) => EventKind::FootnoteReference {
            identifier: value(&normalize(&n.identifier)),
            label: Some(value(n.label.as_deref().unwrap_or(&n.identifier))),
        },
        Node::Table(n) => EventKind::Start(Tag::Table {
            alignments: n.align.clone().into(),
        }),
        Node::TableRow(_) => EventKind::Start(Tag::TableRow),
        Node::TableCell(_) => EventKind::Start(Tag::TableCell),
        // The root's kind holds it (`Node::document`).
        Node::Frontmatter(_) => return,
    };
    let container = matches!(kind, EventKind::Start(_));
    tree.add(kind);
    let alt = match node {
        Node::Image(n) => Some(&n.alt),
        Node::ImageReference(n) => Some(&n.alt),
        _ => None,
    };
    if let Some(alt) = alt {
        tree.add(EventKind::Text(value(alt)));
    }
    if let Node::Table(n) = node {
        tree.add(EventKind::Start(Tag::TableHead));
        if let Some(row) = n.children.first() {
            append(tree, row, false);
        }
        tree.close();
        if n.children.len() > 1 {
            tree.add(EventKind::Start(Tag::TableBody));
            for row in &n.children[1..] {
                append(tree, row, false);
            }
            tree.close();
        }
    } else if let Some(children) = node.children() {
        let child_tight = if let Node::List(n) = node {
            !list_spread(n)
        } else {
            tight
        };
        // mdast lets phrasing stand among blocks, where it is written as a block of its own, so
        // each such child is put in a paragraph of its own, as phrasing and blocks cannot share a
        // parent.
        let blocks = matches!(
            node,
            Node::Blockquote(_) | Node::ListItem(_) | Node::FootnoteDefinition(_)
        );
        for child in children {
            let paragraph = blocks && phrasing(child);
            if paragraph {
                tree.add(EventKind::Start(Tag::Paragraph));
            }
            append(tree, child, child_tight);
            if paragraph {
                tree.close();
            }
        }
    }
    if container {
        tree.close();
    }
}

/// Assert, where `document` is normalized, that writing `node`, one of its nodes, writes each run
/// of attention as its plan chose it, as the writer guarantees for a normalized tree (#512). A
/// write that fails is the caller's to judge, and a tree that is not normalized is written as best
/// it can.
pub fn assert_runs_as_planned<S: AsRef<str> + Clone>(
    document: &Document<S>,
    node: NodeRef<'_, Committed, S>,
    options: &base_markdown::MarkdownOptions,
) {
    if super::unchanged_by_normalize(document) {
        if let Ok(planned) = base_markdown::markdown::runs_as_planned(node, options) {
            assert!(
                planned,
                "the runs of attention of a normalized tree are its plan's"
            );
        }
    }
}

/// `ResolvedRef::to_markdown_node` of `node`, one of `document`'s nodes, checking the runs of
/// attention where the document is normalized (`assert_runs_as_planned`).
pub fn to_markdown_node<S: AsRef<str> + Clone>(
    document: &Document<S>,
    node: NodeRef<'_, Committed, S>,
    options: &base_markdown::MarkdownOptions,
) -> Result<String, base_markdown::message::Message> {
    let resolution = document.resolve();
    let written = resolution.at(node).unwrap().to_markdown_node(options);
    assert_runs_as_planned(document, node, options);
    written
}

pub trait MarkdownFixture {
    fn markdown(
        &self,
        options: &base_markdown::MarkdownOptions,
    ) -> Result<String, base_markdown::message::Message>;
}
impl MarkdownFixture for Node {
    fn markdown(
        &self,
        options: &base_markdown::MarkdownOptions,
    ) -> Result<String, base_markdown::message::Message> {
        // A constructed tree is normalized before serializing, as the serializer requires, unless
        // it holds a reference that no definition binds: these fixtures, from mdast, write one as
        // a reference, which reads back as text, and normalizing would make it that text first. A
        // tree that is not normalized is written only by the crate's own tests (`unsettled`).
        let document = self.edit(|editor| {
            let view = editor.view();
            let bindings = view.resolve();
            let unbound = view.root().descendants().any(|node| {
                matches!(node.kind(),
                    EventKind::Start(Tag::Link(target) | Tag::Image(target))
                        if target.reference().is_some()
                            && bindings.at(node).unwrap().destination().is_none())
            });
            if unbound {
                super::unsettled::end(editor)
            } else {
                super::session::normalize_and_commit(editor)
            }
        });
        let written = base_markdown::to_markdown_with_options(&document, options);
        assert_runs_as_planned(&document, document.root(), options);
        written
    }
}
impl<S: AsRef<str> + Clone> MarkdownFixture for Document<S> {
    fn markdown(
        &self,
        options: &base_markdown::MarkdownOptions,
    ) -> Result<String, base_markdown::message::Message> {
        let written = base_markdown::to_markdown_with_options(self, options);
        assert_runs_as_planned(self, self.root(), options);
        written
    }
}
/// The fixture's document with every link given `form`, as a parser records it, set in a
/// session, whose commit must leave the tree as the fixture describes it.
pub fn with_link_form(node: &Node, form: base_markdown::LinkForm) -> Document {
    let document = node.document();
    document.edit(MarkdownOptions::default(), |mut editor| {
        let links: Vec<_> = editor
            .descendants(editor.root_id())
            .filter(|&id| {
                matches!(
                    editor.node(id).unwrap().kind(),
                    EventKind::Start(Tag::Link { .. })
                )
            })
            .collect();
        for link in links {
            editor
                .set_syntax(link, Some(NodeSyntax::Link { form }))
                .unwrap();
        }
        super::session::commit_unchanged(editor)
    })
}
pub fn to_markdown(node: &impl MarkdownFixture) -> Result<String, base_markdown::message::Message> {
    node.markdown(&Default::default())
}
pub fn to_markdown_with_options(
    node: &impl MarkdownFixture,
    options: &base_markdown::MarkdownOptions,
) -> Result<String, base_markdown::message::Message> {
    node.markdown(options)
}

/// The parsed document retains its actual source and nodes; comparisons project both
/// parser output and declarative fixture into the same semantic event contract.
#[derive(Debug)]
pub struct ParsedDocument(pub Document);
pub fn parse_fixture(
    source: &str,
    options: &ParseOptions,
) -> Result<ParsedDocument, base_markdown::message::Message> {
    Ok(ParsedDocument(
        Document::parse(source.to_owned(), options).expect("valid parser stream"),
    ))
}
impl PartialEq<Node> for ParsedDocument {
    fn eq(&self, other: &Node) -> bool {
        let document = &self.0;
        let semantics = canonical_merging_soft_breaks(document);
        let actual = fixture_canonical(document.root(), document.source(), semantics);
        // The fixture's tree as it builds it, not normalized, read through its session's view.
        let expected = other.edit(|fixture| {
            let view = fixture.view();
            let events = canonical_with(view.source(), view.events().map(Result::unwrap), false);
            fixture_canonical(view.root(), view.source(), events)
        });
        if actual != expected {
            eprintln!("actual semantics: {actual:#?}\nexpected semantics: {expected:#?}");
        }
        actual == expected
    }
}
impl PartialEq<ParsedDocument> for Node {
    fn eq(&self, other: &ParsedDocument) -> bool {
        other == self
    }
}

/// Retain authored fields covered by construct fixtures without requiring syntax
/// choices to be equal during semantic Markdown round trips.
fn fixture_canonical<B, S: AsRef<str>>(
    root: NodeRef<'_, B, S>,
    source: &str,
    semantics: Vec<String>,
) -> (Vec<String>, Vec<String>) {
    let mut syntax = Vec::new();
    for node in root.descendants() {
        match node.kind() {
            EventKind::CodeBlock { fence, .. } => syntax.push(format!("fence:{fence:?}")),
            EventKind::Start(Tag::Link(target) | Tag::Image(target))
                if target.reference().is_some() =>
            {
                let reference = target.reference().unwrap();
                syntax.push(format!(
                    "reference:{:?}:{:?}",
                    reference.kind,
                    normalize(reference.label.resolve(source).unwrap())
                ));
            }
            EventKind::Start(Tag::FootnoteDefinition {
                label: Some(label), ..
            })
            | EventKind::FootnoteReference {
                label: Some(label), ..
            } => syntax.push(format!(
                "footnote-label:{:?}",
                normalize(label.resolve(source).unwrap())
            )),
            _ => {}
        }
        if let Some(NodeSyntax::Frontmatter {
            info,
            fence,
            closing_fence_length,
        }) = node.syntax()
        {
            syntax.push(format!(
                "frontmatter:{:?}:{fence:?}:{closing_fence_length}",
                info.resolve(source).unwrap()
            ));
        }
    }
    (semantics, syntax)
}

/// Source extents and text chunking are deliberately independent of AST semantics.
/// Focused document tests assert spans directly, while this projection keeps the
/// long-established construct fixtures useful without retaining a second AST.
/// Whether a reference is full, and what its label matches. A shortcut and a collapsed reference
/// are alike, as both take their label from their text, and the serializer writes a shortcut
/// collapsed before a `[`, where it would otherwise read as a full reference (#146).
fn reference_signature(
    reference: &base_markdown::stream::Reference<'_>,
    text: &impl Fn(&EventText<'_>) -> String,
) -> (bool, String) {
    (
        reference.kind == base_markdown::ReferenceKind::Full,
        normalize(&text(&reference.label)),
    )
}

/// The tree of `document` as contract 3.3 compares it, with each soft break apart from the text
/// around it, as the writer writes a soft break as a line ending and a line ending in text as
/// `&#xA;`, so that each reads back as what it is (#609).
pub fn canonical<S: AsRef<str>>(document: &Document<S>) -> Vec<String> {
    canonical_with(
        document.source(),
        document.events().map(Result::unwrap),
        true,
    )
}

/// [`canonical`] of the tree of `view`'s root, as a session leaves it, from the view's events,
/// which give it as a document's do.
pub fn canonical_of_view<S: AsRef<str>>(view: base_markdown::View<'_, '_, S>) -> Vec<String> {
    canonical_with(view.source(), view.events().map(Result::unwrap), true)
}

/// [`canonical`] with each soft break part of the text around it: for a tree that `Node`, which
/// holds no soft break, builds, and for a soft break at the edge of an inline document, which reads
/// back as text that holds it (3.3).
pub fn canonical_merging_soft_breaks<S: AsRef<str>>(document: &Document<S>) -> Vec<String> {
    canonical_with(
        document.source(),
        document.events().map(Result::unwrap),
        false,
    )
}

fn canonical_with<'a>(
    source: &str,
    events: impl Iterator<Item = Event<'a>>,
    soft_breaks: bool,
) -> Vec<String> {
    let mut output: Vec<String> = Vec::new();
    let text = |v: &EventText<'_>| v.resolve(source).unwrap().to_string();
    let mut pending = String::new();
    // Whether the last events start a task item, and then its first paragraph.
    let mut after_task: Option<bool> = None;
    // The signature of the last node of the document so far, when it is a code block without a final line ending, with that line ending added. The serializer closes every fence, so a last block that the parser stores without one, from an unclosed fence or indented code at the end of the source, reads back with one.
    let mut last_code: Option<(usize, String)> = None;
    for event in events {
        if !matches!(event.kind, EventKind::End(_) | EventKind::Separator { .. }) {
            last_code = None;
        }
        // A task's checkbox is followed by whitespace, which is its syntax, not text, or by a line
        // ending that a soft break holds, which mdast does not keep.
        let task_paragraph = after_task == Some(true);
        match event.kind {
            EventKind::Separator { .. } => continue,
            EventKind::SoftBreak(_) if task_paragraph => {
                after_task = None;
                continue;
            }
            EventKind::SoftBreak(_) if soft_breaks => {
                after_task = None;
                if !pending.is_empty() {
                    output.push(format!("text:{pending:?}"));
                    pending.clear();
                }
                output.push("SoftBreak".into());
                continue;
            }
            EventKind::Text(v) | EventKind::SoftBreak(v) => {
                after_task = None;
                pending.push_str(&text(&v));
                continue;
            }
            _ => {}
        }
        after_task = match event.kind {
            EventKind::Start(Tag::Item {
                checked: Some(_), ..
            }) => Some(false),
            EventKind::Definition { .. } if after_task == Some(false) => Some(false),
            EventKind::Start(Tag::Paragraph { .. }) if after_task == Some(false) => Some(true),
            _ => None,
        };
        if !pending.is_empty() {
            output.push(format!("text:{pending:?}"));
            pending.clear();
        }
        let signature = match event.kind {
            EventKind::Start(Tag::Paragraph { .. }) => "Paragraph".into(),
            // An item's spread is what `normalize` settles it to, which it reads back with.
            EventKind::Start(Tag::Item { checked, spread }) => {
                let spread = if spread { ":spread" } else { "" };
                match checked {
                    Some(checked) => format!("Item:{checked}{spread}"),
                    None => format!("Item{spread}"),
                }
            }
            EventKind::Start(Tag::Document { frontmatter, .. }) => match frontmatter {
                Some(value) => format!("Document:{:?}", text(&value)),
                None => "Document".into(),
            },
            // A reference keeps its form and what its label matches, so a reference that reads
            // back as a resource, or in another form, is caught. An unbound reference has no
            // destination.
            EventKind::Start(ref tag @ (Tag::Link(ref target) | Tag::Image(ref target))) => {
                let (destination, title) = target.destination().unzip();
                format!(
                    "{}:{:?}:{:?}:{:?}",
                    if matches!(tag, Tag::Link(_)) {
                        "Link"
                    } else {
                        "Image"
                    },
                    destination.map(text),
                    title.flatten().map(text),
                    target
                        .reference()
                        .map(|reference| reference_signature(reference, &text))
                )
            }
            EventKind::Start(Tag::FootnoteDefinition { identifier, .. }) => {
                format!("FootnoteDefinition:{:?}", normalize(&text(&identifier)))
            }
            EventKind::Start(tag) => format!("{tag:?}"),
            EventKind::Code { value, language } => {
                format!("Code:{:?}:{:?}", text(&value), language.as_ref().map(text))
            }
            EventKind::CodeBlock { value, info, .. } => {
                let body = text(&value);
                let info = info.as_ref().map(text);
                if !body.is_empty() && !body.ends_with('\n') {
                    last_code = Some((
                        output.len(),
                        format!("CodeBlock:{:?}:{info:?}", format!("{body}\n")),
                    ));
                }
                format!("CodeBlock:{body:?}:{info:?}")
            }
            EventKind::Html { value, .. } => {
                let body = text(&value);
                format!("Html:{body:?}")
            }
            EventKind::Definition {
                label,
                destination,
                title,
            } => format!(
                "Definition:{:?}:{:?}:{:?}",
                normalize(&text(&label)),
                text(&destination),
                title.as_ref().map(text)
            ),
            EventKind::FootnoteReference { identifier, .. } => {
                format!("FootnoteReference:{:?}", normalize(&text(&identifier)))
            }
            kind => format!("{kind:?}"),
        };
        output.push(signature);
    }
    if !pending.is_empty() {
        output.push(format!("text:{pending:?}"));
    }
    if let Some((index, signature)) = last_code {
        output[index] = signature;
    }
    output
}

impl Frontmatter {
    pub fn language(&self) -> Option<&str> {
        self.info
            .split_ascii_whitespace()
            .next()
            .or(match self.fence {
                '-' => Some("yaml"),
                '+' => Some("toml"),
                _ => None,
            })
    }
}

/// Set link or image `id` of the document that `editor` edits to the reference `kind` with
/// `label`.
///
/// # Errors
/// Returns what [`Editor::set_kind`] returns.
pub fn set_reference<'id, S: AsRef<str>>(
    editor: &mut Editor<'id, S>,
    id: NodeId<'id>,
    kind: ReferenceKind,
    label: EventText<'static>,
) -> Result<(), base_markdown::stream::StreamError> {
    let target = Target::Reference(Box::new(Reference { kind, label }));
    let kind = match editor.view().node(id).unwrap().kind() {
        EventKind::Start(Tag::Link(_)) => Tag::Link(target),
        EventKind::Start(Tag::Image(_)) => Tag::Image(target),
        ref kind => panic!("not a link or image: {:?}", kind),
    };
    editor.set_kind(id, EventKind::Start(kind))
}

/// Replace the children of a node with what Markdown reads as there, as pasting over them
/// would: the old children are detached first, as they are left, so that the fragment that
/// [`base_markdown::ResolvedRef::parse_children`] reads is read against the document without
/// them, and it is copied in with [`Editor::insert_from`]. Nothing changes when the fragment
/// is refused, as reading it before detaching them refuses what reading it after would: a parent
/// of blocks is refused only for its kind, and a parent of phrasing, which is refused for the
/// fragment's shape too, holds no definition, so detaching its children changes nothing that
/// the fragment reads against.
pub trait ReplaceChildren<'id> {
    fn replace_children(
        &mut self,
        parent: NodeId<'id>,
        markdown: &str,
    ) -> Result<(), base_markdown::stream::StreamError>;
}

impl<'id, S: AsRef<str>> ReplaceChildren<'id> for Editor<'id, S> {
    fn replace_children(
        &mut self,
        parent: NodeId<'id>,
        markdown: &str,
    ) -> Result<(), base_markdown::stream::StreamError> {
        // An ID that names no live node of the session is refused, as the session's edits refuse
        // it.
        self.resolution()
            .node(parent)
            .ok_or(base_markdown::stream::StreamError::InvalidRange)?
            .parse_children(markdown)?;
        self.extract_children(parent)?;
        let fragment = self
            .resolution()
            .node(parent)
            .unwrap()
            .parse_children(markdown)
            .expect("a fragment read once is read again without the old children");
        let options = base_markdown::InsertOptions::default();
        self.insert_from(parent, None, fragment.root().children(), &options)
            .map(|_| ())
    }
}
