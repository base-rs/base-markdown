// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! Declarative test inputs, converted to the public document AST before rendering.
//! These types describe fixtures only; there is no parser or renderer implementation here.
#![allow(dead_code)]
use base_markdown::stream::Text as EventText;
pub use base_markdown::{AlignKind, CodeFence, ReferenceKind};
use base_markdown::{Document, NodeId, NodeSyntax, ParseOptions};

use base_markdown::stream::{EventKind, Reference, Tag, Target};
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
    /// The tree as a document, under the default options, which read the inline code languages
    /// that a fixture can hold, but with references read by their definitions, as mdast, which
    /// the fixtures come from, reads them: an unbound reference reads back as text
    /// (`ParseOptions::unbound_references`).
    pub fn document(&self) -> Document {
        let options = ParseOptions {
            unbound_references: false,
            ..ParseOptions::default()
        };
        let mut document = Document::parse(String::new(), &options).unwrap();
        let root = document.root();
        if matches!(self, Self::Root(_) | Self::Fragment(_)) {
            let children = self.children().unwrap();
            // Phrasing among blocks is put in paragraphs, as in any container of blocks.
            let blocks = !children.iter().all(phrasing);
            for child in children {
                let parent = if blocks && phrasing(child) {
                    document
                        .append_child(root, EventKind::Start(Tag::Paragraph))
                        .unwrap()
                } else {
                    root
                };
                append(&mut document, parent, child, false);
            }
        } else if let Self::ListItem(n) = self {
            // An item is only ever in a list, so a lone item is the only item of one, which is
            // tight unless the item records spread.
            let list = document
                .append_child(
                    root,
                    EventKind::Start(Tag::List {
                        start: None,
                        tight: !n.spread,
                    }),
                )
                .unwrap();
            append(&mut document, list, self, !n.spread);
        } else if matches!(self, Self::TableRow(_) | Self::TableCell(_)) {
            // A row is only ever in a table, so a lone row is a table's head row, and a lone cell
            // its only cell.
            let mut parent = root;
            for tag in [
                Tag::Table {
                    alignments: Box::new([]),
                },
                Tag::TableHead,
            ] {
                parent = document
                    .append_child(parent, EventKind::Start(tag))
                    .unwrap();
            }
            if matches!(self, Self::TableCell(_)) {
                parent = document
                    .append_child(parent, EventKind::Start(Tag::TableRow))
                    .unwrap();
            }
            append(&mut document, parent, self, false);
        } else {
            append(&mut document, root, self, false);
        }
        document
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
        document.resolve().text_content(document.root())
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
    let mut document = Document::parse(String::new(), &ParseOptions::default()).unwrap();
    let mut parent = document.root();
    if phrasing {
        parent = document
            .append_child(parent, EventKind::Start(Tag::Paragraph))
            .unwrap();
    }
    matches!(
        document.append_child(parent, kind),
        Err(base_markdown::stream::StreamError::InvalidValue)
    )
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

fn append(document: &mut Document, parent: NodeId, node: &Node, tight: bool) -> NodeId {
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
                document.node(parent).unwrap().kind,
                EventKind::Start(
                    Tag::Paragraph { .. }
                        | Tag::Heading(_)
                        | Tag::Emphasis
                        | Tag::Strong
                        | Tag::Delete
                        | Tag::Link { .. }
                        | Tag::Image { .. }
                        | Tag::TableCell
                )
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
        Node::Frontmatter(n) => {
            let root = document.root();
            let line_ending = match &document.node(root).unwrap().kind {
                EventKind::Start(Tag::Document { line_ending, .. }) => line_ending.clone(),
                _ => unreachable!("the root is a document"),
            };
            document
                .set_kind(
                    root,
                    EventKind::Start(Tag::Document {
                        line_ending,
                        frontmatter: Some(value(&n.value)),
                    }),
                )
                .unwrap();
            document
                .set_syntax(
                    root,
                    Some(NodeSyntax::Frontmatter {
                        info: value(&n.info),
                        fence: CodeFence {
                            character: n.fence,
                            length: n.fence_length,
                            indent: 0,
                        },
                        closing_fence_length: n.closing_fence_length,
                    }),
                )
                .unwrap();
            return root;
        }
    };
    let id = document
        .append_child(parent, kind.clone())
        .unwrap_or_else(|e| {
            panic!(
                "{e:?} {kind:?} in {:?}",
                document.node(parent).unwrap().kind
            )
        });
    if let Node::Image(n) = node {
        document
            .append_child(id, EventKind::Text(value(&n.alt)))
            .unwrap();
    }
    if let Node::ImageReference(n) = node {
        document
            .append_child(id, EventKind::Text(value(&n.alt)))
            .unwrap();
    }
    if let Node::Table(n) = node {
        let head = document
            .append_child(id, EventKind::Start(Tag::TableHead))
            .unwrap();
        if let Some(row) = n.children.first() {
            append(document, head, row, false);
        }
        if n.children.len() > 1 {
            let body = document
                .append_child(id, EventKind::Start(Tag::TableBody))
                .unwrap();
            for row in &n.children[1..] {
                append(document, body, row, false);
            }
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
            let parent = if blocks && phrasing(child) {
                document
                    .append_child(id, EventKind::Start(Tag::Paragraph))
                    .unwrap()
            } else {
                id
            };
            append(document, parent, child, child_tight);
        }
    }
    id
}

/// Assert, where `document` is normalized, that writing `node` writes each run of attention as
/// its plan chose it, as the writer guarantees for a normalized tree (#512). A write that fails
/// is the caller's to judge, and a tree that is not normalized is written as best it can.
pub fn assert_runs_as_planned<S: AsRef<str> + Clone>(
    document: &Document<S>,
    node: NodeId,
    options: &base_markdown::MarkdownOptions,
) {
    if super::unchanged_by_normalize(document) {
        if let Ok(planned) = base_markdown::markdown::runs_as_planned(document, node, options) {
            assert!(
                planned,
                "the runs of attention of a normalized tree are its plan's"
            );
        }
    }
}

/// `to_markdown_node`, checking the runs of attention where the document is normalized
/// (`assert_runs_as_planned`).
pub fn to_markdown_node<S: AsRef<str> + Clone>(
    document: &Document<S>,
    node: NodeId,
    options: &base_markdown::MarkdownOptions,
) -> Result<String, base_markdown::message::Message> {
    let written = base_markdown::to_markdown_node(&document.resolve(), node, options);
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
        // a reference, which reads back as text, and normalizing would make it that text first.
        let mut document = self.document();
        let bindings = document.resolve();
        let unbound = document.descendants(document.root()).any(|id| {
            matches!(&document.node(id).unwrap().kind,
                EventKind::Start(Tag::Link(target) | Tag::Image(target))
                    if target.reference().is_some() && bindings.destination(id).is_none())
        });
        if !unbound {
            document.normalize();
        }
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
/// The fixture's document with every link given `form`, as a parser records it.
pub fn with_link_form(node: &Node, form: base_markdown::LinkForm) -> Document {
    let mut document = node.document();
    let links: Vec<_> = document
        .descendants(document.root())
        .filter(|&id| {
            matches!(
                document.node(id).unwrap().kind,
                EventKind::Start(Tag::Link { .. })
            )
        })
        .collect();
    for link in links {
        document
            .set_syntax(link, Some(NodeSyntax::Link { form }))
            .unwrap();
    }
    document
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
        let actual = fixture_canonical(&self.0);
        let fixture = other.document();
        let expected = fixture_canonical(&fixture);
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
fn fixture_canonical<S: AsRef<str>>(document: &Document<S>) -> (Vec<String>, Vec<String>) {
    let mut syntax = Vec::new();
    for id in document.descendants(document.root()) {
        let node = document.node(id).unwrap();
        match &node.kind {
            EventKind::CodeBlock { fence, .. } => syntax.push(format!("fence:{fence:?}")),
            EventKind::Start(Tag::Link(target) | Tag::Image(target))
                if target.reference().is_some() =>
            {
                let reference = target.reference().unwrap();
                syntax.push(format!(
                    "reference:{:?}:{:?}",
                    reference.kind,
                    normalize(reference.label.resolve(document.source()).unwrap())
                ));
            }
            EventKind::Start(Tag::FootnoteDefinition {
                label: Some(label), ..
            })
            | EventKind::FootnoteReference {
                label: Some(label), ..
            } => syntax.push(format!(
                "footnote-label:{:?}",
                normalize(label.resolve(document.source()).unwrap())
            )),
            _ => {}
        }
        if let Some(NodeSyntax::Frontmatter {
            info,
            fence,
            closing_fence_length,
        }) = document.syntax(id)
        {
            syntax.push(format!(
                "frontmatter:{:?}:{fence:?}:{closing_fence_length}",
                info.resolve(document.source()).unwrap()
            ));
        }
    }
    (canonical_merging_soft_breaks(document), syntax)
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
    canonical_with(document, true)
}

/// [`canonical`] with each soft break part of the text around it: for a tree that `Node`, which
/// holds no soft break, builds, and for a soft break at the edge of an inline document, which reads
/// back as text that holds it (3.3).
pub fn canonical_merging_soft_breaks<S: AsRef<str>>(document: &Document<S>) -> Vec<String> {
    canonical_with(document, false)
}

fn canonical_with<S: AsRef<str>>(document: &Document<S>, soft_breaks: bool) -> Vec<String> {
    let source = document.source();
    let mut output: Vec<String> = Vec::new();
    let text = |v: &EventText<'_>| v.resolve(source).unwrap().to_string();
    let mut pending = String::new();
    // Whether the last events start a task item, and then its first paragraph.
    let mut after_task: Option<bool> = None;
    // The signature of the last node of the document so far, when it is a code block without a final line ending, with that line ending added. The serializer closes every fence, so a last block that the parser stores without one, from an unclosed fence or indented code at the end of the source, reads back with one.
    let mut last_code: Option<(usize, String)> = None;
    for event in document.events() {
        let event = event.unwrap();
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

/// Set link or image `id` of `document` to the reference `kind` with `label`.
///
/// # Errors
/// Returns what [`Document::set_kind`] returns.
pub fn set_reference<S: AsRef<str>>(
    document: &mut Document<S>,
    id: NodeId,
    kind: ReferenceKind,
    label: EventText<'static>,
) -> Result<(), base_markdown::stream::StreamError> {
    let target = Target::Reference(Box::new(Reference { kind, label }));
    let kind = match document.node(id).unwrap().kind {
        EventKind::Start(Tag::Link(_)) => Tag::Link(target),
        EventKind::Start(Tag::Image(_)) => Tag::Image(target),
        ref kind => panic!("not a link or image: {:?}", kind),
    };
    document.set_kind(id, EventKind::Start(kind))
}

/// Replace the children of a node with what Markdown reads as there, as pasting over them
/// would: the old children are detached first, as they are left, so that the fragment that
/// [`base_markdown::Resolution::parse_children`] reads is read against the document without
/// them, and it is copied in with [`Document::insert_from`]. Nothing changes when the fragment
/// is refused, as reading it before detaching them refuses what reading it after would: a parent
/// of blocks is refused only for its kind, and a parent of phrasing, which is refused for the
/// fragment's shape too, holds no definition, so detaching its children changes nothing that
/// the fragment reads against.
pub trait ReplaceChildren {
    fn replace_children(
        &mut self,
        parent: NodeId,
        markdown: &str,
    ) -> Result<(), base_markdown::stream::StreamError>;
}

impl<S: AsRef<str>> ReplaceChildren for Document<S> {
    fn replace_children(
        &mut self,
        parent: NodeId,
        markdown: &str,
    ) -> Result<(), base_markdown::stream::StreamError> {
        self.resolve().parse_children(parent, markdown)?;
        self.extract_children(parent)?;
        let fragment = self
            .resolve()
            .parse_children(parent, markdown)
            .expect("a fragment read once is read again without the old children");
        let children: Vec<NodeId> = fragment.children(fragment.root()).collect();
        self.insert_from(
            parent,
            None,
            &fragment,
            children,
            &base_markdown::InsertOptions::default(),
        )
        .map(|_| ())
    }
}
