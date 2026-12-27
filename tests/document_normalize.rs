// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

mod support;

use support::session::{
    as_built, commit_unchanged, edit, normalize_and_commit, normalize_unchanged, Read,
};
use support::unchanged_by_normalize;

use base_markdown::stream::Target;
use base_markdown::{
    stream::{Event, EventKind, StreamError, Tag, TagKind, Text},
    to_markdown, AstBuilder, CompileOptions, Document, Editor, MarkdownOptions, NodeId, NodeSyntax,
    ParseOptions, View,
};
use std::borrow::Cow;
use std::time::Instant;
use support::fixture::canonical;
use support::linear::{assert_linear, timed};

// The sweep sizes, compiled only into the tests that size sweeps, which `cargo bake test:fuzz` finds
// by it and runs at their full size.
#[path = "support/sweep.rs"]
mod sweep;

fn event(
    kind: EventKind<'static>,
    span: std::ops::Range<usize>,
) -> Result<Event<'static>, StreamError> {
    Ok(Event { kind, span })
}

fn text(value: &str) -> Result<Event<'static>, StreamError> {
    event(EventKind::Text(Text::from(value.to_owned())), 0..0)
}

fn start(tag: Tag<'static>) -> Result<Event<'static>, StreamError> {
    event(EventKind::Start(tag), 0..0)
}

fn end(kind: TagKind) -> Result<Event<'static>, StreamError> {
    event(EventKind::End(kind), 0..0)
}

fn separator() -> Result<Event<'static>, StreamError> {
    event(
        EventKind::Separator {
            value: Text::Literal("\n"),
            conditional: false,
        },
        0..0,
    )
}

/// Wrap phrasing events in a document and paragraph, and build a document over `source`.
fn build_in(source: &str, phrasing: Vec<Result<Event<'static>, StreamError>>) -> Document<String> {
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
    let mut builder = AstBuilder::new();
    builder
        .consume(&mut events.into_iter(), usize::MAX)
        .unwrap();
    builder.finish(source.to_owned()).unwrap()
}

fn build(phrasing: Vec<Result<Event<'static>, StreamError>>) -> Document<String> {
    build_in("", phrasing)
}

fn attention(
    tag: Tag<'static>,
    kind: TagKind,
    children: Vec<Result<Event<'static>, StreamError>>,
) -> Vec<Result<Event<'static>, StreamError>> {
    let mut events = vec![start(tag)];
    events.extend(children);
    events.push(end(kind));
    events
}

fn emphasis(
    children: Vec<Result<Event<'static>, StreamError>>,
) -> Vec<Result<Event<'static>, StreamError>> {
    attention(Tag::Emphasis, TagKind::Emphasis, children)
}

fn strong(
    children: Vec<Result<Event<'static>, StreamError>>,
) -> Vec<Result<Event<'static>, StreamError>> {
    attention(Tag::Strong, TagKind::Strong, children)
}

fn delete(
    children: Vec<Result<Event<'static>, StreamError>>,
) -> Vec<Result<Event<'static>, StreamError>> {
    attention(Tag::Delete, TagKind::Delete, children)
}

/// The destination of a link, read from a document or from a session through its view, which
/// commits nothing, so that what normalizing did is read before the commit normalizes again.
trait Destination: Read {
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

/// A tree for a check to normalize: a document, which it opens a session over, or a session
/// whose edits built the tree, in which it normalizes, so that normalizing meets the tree as the
/// edits left it, where a commit would have normalized it first.
trait IntoSession<S> {
    fn session(self) -> Editor<S>;
    /// The tree written as it is, not normalized: a session's, which only a committed document
    /// writes, as `as_built` builds it.
    fn markdown(&self) -> Result<String, base_markdown::message::Message>;
}

impl<S: AsRef<str>> IntoSession<S> for Document<S> {
    fn session(self) -> Editor<S> {
        edit(self)
    }
    fn markdown(&self) -> Result<String, base_markdown::message::Message> {
        to_markdown(self)
    }
}

impl<S: AsRef<str>> IntoSession<S> for Editor<S> {
    fn session(self) -> Editor<S> {
        self
    }
    fn markdown(&self) -> Result<String, base_markdown::message::Message> {
        to_markdown(&as_built(self.view()))
    }
}

/// A session over an empty document, for edits to build a tree in.
fn new_session() -> Editor<String> {
    edit(Document::parse(String::new(), &ParseOptions::default()).unwrap())
}

/// A compact description of the subtree at `id`.
fn describe<T: Destination + ?Sized>(document: &T, id: NodeId) -> String {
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

/// Normalize `document` once in a session, and describe its tree as normalizing left it, read
/// before the commit, whose own normalize is checked to change nothing.
fn described_normalized(document: Document<String>) -> String {
    let mut editor = edit(document);
    editor.normalize();
    let view = editor.view();
    let described = describe(&view, view.root());
    let document = commit_unchanged(editor);
    assert!(unchanged_by_normalize(&document));
    described
}

fn concat<T>(parts: impl IntoIterator<Item = Vec<T>>) -> Vec<T> {
    parts.into_iter().flatten().collect()
}

#[test]
fn removes_empty_text() {
    assert_eq!(
        described_normalized(build(vec![text(""), text(""), text("a"), text("")])),
        r#"paragraph("a")"#
    );
    assert_eq!(
        described_normalized(build(concat([emphasis(vec![text("")]), vec![text("")]]))),
        ""
    );
}

#[test]
fn removes_empty_attention() {
    // Empty attention between text, which then joins.
    assert_eq!(
        described_normalized(build(concat([
            vec![text("a")],
            emphasis(vec![]),
            vec![text("b")],
        ]))),
        r#"paragraph("ab")"#
    );
    // Attention that is empty once its empty text is removed.
    assert_eq!(
        described_normalized(build(concat([
            vec![text("a")],
            strong(vec![text("")]),
            delete(vec![text("")]),
            vec![text("b")],
        ]))),
        r#"paragraph("ab")"#
    );
    // Empty attention between attention of the same kind, which then merges.
    assert_eq!(
        described_normalized(build(concat([
            emphasis(vec![text("a")]),
            strong(vec![]),
            emphasis(vec![text("b")]),
        ]))),
        r#"paragraph(emphasis("ab"))"#
    );
    assert_eq!(
        described_normalized(build(concat([
            delete(vec![text("a")]),
            emphasis(vec![text("")]),
            vec![text("")],
            delete(vec![text("b")]),
        ]))),
        r#"paragraph(delete("ab"))"#
    );
    // Empty attention of the same kind as its neighbours.
    assert_eq!(
        described_normalized(build(concat([
            strong(vec![text("a")]),
            strong(vec![]),
            strong(vec![text("b")]),
        ]))),
        r#"paragraph(strong("ab"))"#
    );
}

#[test]
fn removes_nested_empty_attention() {
    assert_eq!(
        described_normalized(build(concat([
            vec![text("a")],
            strong(concat([
                emphasis(delete(vec![text("")])),
                emphasis(vec![]),
                vec![text("")],
            ])),
            vec![text("b")],
        ]))),
        r#"paragraph("ab")"#
    );
    // Empty attention at the seam of merged attention, so the children on either side of it meet.
    assert_eq!(
        described_normalized(build(concat([
            emphasis(concat([
                vec![text("a")],
                strong(vec![text("b")]),
                delete(vec![])
            ])),
            emphasis(concat([
                strong(emphasis(vec![text("")])),
                strong(vec![text("c")]),
                vec![text("d")],
            ])),
        ]))),
        r#"paragraph(emphasis("a" strong("bc") "d"))"#
    );
    // Attention that holds other content stays.
    assert_eq!(
        described_normalized(build(concat([
            emphasis(vec![event(
                EventKind::Code {
                    value: Text::Literal("c"),
                    language: None,
                },
                0..0
            )]),
            strong(emphasis(vec![text("a")])),
        ]))),
        r#"paragraph(emphasis(code "c") strong(emphasis("a")))"#
    );
}

#[test]
fn unwraps_strikethrough_in_strikethrough() {
    assert_eq!(
        described_normalized(build(delete(concat([
            vec![text("a")],
            delete(vec![text("b")]),
            vec![text("c")],
        ])))),
        r#"paragraph(delete("abc"))"#
    );
    // At depth 2, through emphasis.
    assert_eq!(
        described_normalized(build(delete(concat([
            vec![text("a")],
            emphasis(concat([
                vec![text("b")],
                delete(vec![text("c")]),
                vec![text("d")]
            ])),
            vec![text("e")],
        ])))),
        r#"paragraph(delete("a" emphasis("bcd") "e"))"#
    );
    // Through a link, and several levels at once.
    assert_eq!(
        described_normalized(build(delete(link(delete(delete(delete(vec![text("a")]))))))),
        r#"paragraph(delete(link "http://a.b"("a")))"#
    );
    // Adjacent strikethrough inside strikethrough is unwrapped rather than merged.
    assert_eq!(
        described_normalized(build(delete(concat([
            delete(vec![text("a")]),
            delete(vec![text("b")]),
        ])))),
        r#"paragraph(delete("ab"))"#
    );
    // Strikethrough next to strikethrough with nested strikethrough is merged, and then unwrapped inside.
    assert_eq!(
        described_normalized(build(concat([
            delete(vec![text("a")]),
            delete(delete(vec![text("b")])),
        ]))),
        r#"paragraph(delete("ab"))"#
    );
    // Strikethrough outside strikethrough stays, though emphasis in emphasis does not.
    assert_eq!(
        described_normalized(build(emphasis(delete(emphasis(vec![text("a")]))))),
        r#"paragraph(emphasis(delete("a")))"#
    );
}

#[test]
fn unwraps_emphasis_and_strong_inside_their_own_kind() {
    // Emphasis inside emphasis renders as the emphasis around it, and so does strong inside
    // strong, at any depth, so they are unwrapped as strikethrough is, and what meets is joined.
    assert_eq!(
        described_normalized(build(emphasis(emphasis(emphasis(vec![text("a")]))))),
        r#"paragraph(emphasis("a"))"#
    );
    assert_eq!(
        described_normalized(build(emphasis(concat([
            vec![text("a ")],
            emphasis(vec![text("b")]),
            vec![text(" c")],
        ])))),
        r#"paragraph(emphasis("a b c"))"#
    );
    assert_eq!(
        described_normalized(build(strong(concat([
            strong(vec![text("a")]),
            vec![text("b")],
            strong(vec![text("")]),
        ])))),
        r#"paragraph(strong("ab"))"#
    );
    // Through the other kind, which stays, as emphasis and strong render differently, and
    // through strikethrough, a link and an image, which render inside the attention around them.
    assert_eq!(
        described_normalized(build(emphasis(strong(emphasis(strong(vec![text("a")])))))),
        r#"paragraph(emphasis(strong("a")))"#
    );
    assert_eq!(
        described_normalized(build(delete(emphasis(delete(emphasis(vec![text("a")])))))),
        r#"paragraph(delete(emphasis("a")))"#
    );
    assert_eq!(
        described_normalized(build(emphasis(link(emphasis(vec![text("a")]))))),
        r#"paragraph(emphasis(link "http://a.b"("a")))"#
    );
    assert_eq!(
        described_normalized(build(strong(image(strong(vec![text("a")]))))),
        r#"paragraph(strong(Start(Image(Resource { destination: Literal("http://a.b"), title: None }))("a")))"#
    );
    // Whitespace moves out first, through the attention nested at each edge, and attention
    // merged into attention is unwrapped inside it.
    assert_eq!(
        described_normalized(build(emphasis(concat([
            vec![text(" ")],
            emphasis(vec![text("a")]),
            vec![text(" ")],
        ])))),
        r#"paragraph(" " emphasis("a") " ")"#
    );
    assert_eq!(
        described_normalized(build(concat([
            emphasis(emphasis(vec![text("a")])),
            emphasis(vec![text("b")]),
        ]))),
        r#"paragraph(emphasis("ab"))"#
    );
    assert!(!unchanged_by_normalize(&build(emphasis(strong(emphasis(
        vec![text("a")]
    ))))));
    // Parsed, it is written once.
    for (source, expected) in [
        ("*_a_*", "*a*\n"),
        ("**__a__**", "**a**\n"),
        ("*a _b_ c*", "*a b c*\n"),
        ("*[_a_](u)*", "*[a](u)*\n"),
    ] {
        let document = Document::parse(source, &ParseOptions::default()).unwrap();
        assert!(!unchanged_by_normalize(&document));
        let document = normalize_and_commit(edit(document));
        assert_eq!(to_markdown(&document).unwrap(), expected, "{source:?}");
    }
}

#[test]
fn unwrapped_strikethrough_joins_its_neighbours() {
    // The first and last children of the unwrapped strikethrough meet the children around it.
    assert_eq!(
        described_normalized(build(delete(concat([
            emphasis(vec![text("a")]),
            delete(concat([
                emphasis(vec![text("b")]),
                strong(vec![text("c")]),
                vec![text("d")],
            ])),
            vec![text("e")],
            strong(vec![text("f")]),
        ])))),
        r#"paragraph(delete(emphasis("ab") strong("c") "de" strong("f")))"#
    );
    // Its first child is strikethrough too, and an empty one is removed.
    assert_eq!(
        described_normalized(build(delete(concat([
            vec![text("a")],
            delete(concat([delete(vec![text("b")]), vec![text("c")]])),
            delete(vec![text("")]),
            emphasis(vec![text("d")]),
            delete(emphasis(vec![text("e")])),
        ])))),
        r#"paragraph(delete("abc" emphasis("de")))"#
    );
}

#[test]
fn unwraps_links_in_links_that_are_not_autolinks() {
    // A link in a link's text is written as an autolink or not at all, so any other is unwrapped, at any depth, and an empty one removed.
    assert_eq!(
        described_normalized(build(link(concat([
            vec![text("a")],
            link(vec![text("b")]),
            emphasis(link(vec![text("c")])),
            link(vec![]),
            vec![text("d")],
        ])))),
        r#"paragraph(link "http://a.b"("ab" emphasis("c") "d"))"#
    );
    assert!(!unchanged_by_normalize(&build(link(link(vec![text("x")])))));
    // Moved out of a link, a node is outside it, but a link in it stays in one, so the nodes
    // in that link keep their reach.
    // The moves are made in a session, which normalizing leaves as it is, so its commit does too.
    let document = Document::parse("[*<http://a.b>*](m)", &ParseOptions::gfm()).unwrap();
    let paragraph = document.children(document.root()).next().unwrap();
    let outer = document.children(paragraph).next().unwrap();
    let emphasis = document.children(outer).next().unwrap();
    let mut editor = edit(document);
    editor.detach(emphasis).unwrap();
    editor.attach(paragraph, emphasis, None).unwrap();
    assert!(normalize_unchanged(&mut editor));
    let document = commit_unchanged(editor);
    assert_eq!(to_markdown(&document).unwrap(), "[](m)*<http://a.b>*\n");
    // A parsed autolink in a link stays, and reads back.
    for source in ["[<http://a.b>](m)\n", "[x <a@b.c> y](m)\n"] {
        let document = Document::parse(source, &ParseOptions::gfm()).unwrap();
        assert!(unchanged_by_normalize(&document), "{:?}", source);
        let document = normalize_and_commit(edit(document));
        assert_eq!(to_markdown(&document).unwrap(), source);
    }
    // Text that no longer reads back as its autolink is unwrapped, and so is a title, as an autolink cannot hold one.
    let document = Document::parse("[<http://a.b>](m)", &ParseOptions::gfm()).unwrap();
    let paragraph = document.children(document.root()).next().unwrap();
    let outer = document.children(paragraph).next().unwrap();
    let inner = document.children(outer).next().unwrap();
    let text_id = document.children(inner).next().unwrap();
    let value = format!("{}x", document.resolve().text_content(text_id));
    let mut editor = edit(document);
    editor.set_text(text_id, value).unwrap();
    assert!(!normalize_unchanged(&mut editor));
    let document = commit_unchanged(editor);
    assert_eq!(to_markdown(&document).unwrap(), "[http://a.bx](m)\n");
    let document = Document::parse("[<http://a.b>](m)", &ParseOptions::gfm()).unwrap();
    let paragraph = document.children(document.root()).next().unwrap();
    let outer = document.children(paragraph).next().unwrap();
    let inner = document.children(outer).next().unwrap();
    let mut editor = edit(document);
    editor
        .set_kind(
            inner,
            EventKind::Start(Tag::Link(Target::Resource {
                destination: Text::Literal("http://a.b"),
                title: Some(Text::Literal("t")),
            })),
        )
        .unwrap();
    let document = normalize_and_commit(editor);
    assert_eq!(to_markdown(&document).unwrap(), "[http://a.b](m)\n");
    // An inner link whose recorded form is cleared is no longer an autolink, and one recorded as
    // an autolink is kept.
    let document = Document::parse("[<http://a.b>](m)", &ParseOptions::gfm()).unwrap();
    let paragraph = document.children(document.root()).next().unwrap();
    let outer = document.children(paragraph).next().unwrap();
    let inner = document.children(outer).next().unwrap();
    let mut editor = edit(document);
    editor.set_syntax(inner, None).unwrap();
    let document = normalize_and_commit(editor);
    assert_eq!(to_markdown(&document).unwrap(), "[http://a.b](m)\n");
    let document = build(link(link(vec![text("http://a.b")])));
    let paragraph = document.children(document.root()).next().unwrap();
    let outer = document.children(paragraph).next().unwrap();
    let inner = document.children(outer).next().unwrap();
    let mut editor = edit(document);
    editor
        .set_syntax(
            inner,
            Some(NodeSyntax::Link {
                form: base_markdown::LinkForm::Angle,
            }),
        )
        .unwrap();
    assert!(normalize_unchanged(&mut editor));
    let document = commit_unchanged(editor);
    assert_eq!(
        to_markdown(&document).unwrap(),
        "[<http://a.b>](http://a.b)\n"
    );
    // In a table cell, an autolink with a pipe is written as a resource, so it is unwrapped too.
    let document = normalize_and_commit(edit(
        Document::parse("|[<http://a.b/\\|>](m)|\n|-|\n", &ParseOptions::gfm()).unwrap(),
    ));
    assert!(unchanged_by_normalize(&document));
    let markdown = to_markdown(&document).unwrap();
    let reparsed = normalize_and_commit(edit(
        Document::parse(markdown.as_str(), &ParseOptions::gfm()).unwrap(),
    ));
    assert_eq!(canonical(&reparsed), canonical(&document), "{markdown:?}");
}

#[test]
fn nested_strikethrough_from_markdown_reads_back() {
    for (source, expected, tree) in [
        ("~a~~b~~c~", "~~abc~~\n", r#"paragraph(delete("abc"))"#),
        (
            "~5a~~del~~(*foo~",
            "~~5adel(\\*foo~~\n",
            r#"paragraph(delete("5adel(*foo"))"#,
        ),
    ] {
        let document = Document::parse(source, &ParseOptions::gfm()).unwrap();
        assert!(!unchanged_by_normalize(&document));
        let document = normalize_and_commit(edit(document));
        assert_eq!(describe(&document, document.root()), tree, "{source:?}");
        let markdown = to_markdown(&document).unwrap();
        assert_eq!(markdown, expected, "{source:?}");
        let reparsed = normalize_and_commit(edit(
            Document::parse(markdown.as_str(), &ParseOptions::gfm()).unwrap(),
        ));
        // The serialized Markdown ends with a line ending, which is a separator after the paragraph.
        assert_eq!(
            describe(&reparsed, reparsed.root()),
            format!("{tree} separator"),
            "{markdown:?}"
        );
        assert_eq!(to_markdown(&reparsed).unwrap(), markdown, "{markdown:?}");
    }
}

#[test]
fn joins_adjacent_text() {
    assert_eq!(
        described_normalized(build(vec![text("a"), text(""), text("b"), text("c")])),
        r#"paragraph("abc")"#
    );
}

#[test]
fn joins_contiguous_source_text_without_copying() {
    let source = "abc";
    let document = build_in(
        source,
        vec![
            event(EventKind::Text(Text::Source(0..1)), 0..1),
            event(EventKind::Text(Text::Source(1..3)), 1..3),
        ],
    );
    let document = normalize_and_commit(edit(document));
    let paragraph = document.children(document.root()).next().unwrap();
    let joined = document.children(paragraph).next().unwrap();
    let node = document.node(joined).unwrap();
    assert!(matches!(node.kind, EventKind::Text(Text::Source(ref range)) if *range == (0..3)));
    assert_eq!(node.span, 0..3);
    assert_eq!(document.children(paragraph).count(), 1);
}

#[test]
fn parsed_text_is_one_node_per_source_slice() {
    // Markers that stay literal do not split text.
    let document = Document::parse("a.b_c:d*e~f@g <h", &ParseOptions::gfm()).unwrap();
    assert!(unchanged_by_normalize(&document));
    assert_eq!(
        describe(&document, document.root()),
        r#"paragraph("a.b_c:d*e~f@g <h")"#
    );
}

#[test]
fn joins_text_split_by_parsing() {
    // An escape splits parsed text, because its value is not one slice of the source.
    let document = Document::parse("a\\*b&amp;c", &ParseOptions::default()).unwrap();
    assert!(!unchanged_by_normalize(&document));
    let document = normalize_and_commit(edit(document));
    assert!(unchanged_by_normalize(&document));
    assert_eq!(
        describe(&document, document.root()),
        r#"paragraph("a*b&c")"#
    );
    let paragraph = document.children(document.root()).next().unwrap();
    let joined = document.children(paragraph).next().unwrap();
    assert_eq!(document.node(joined).unwrap().span, 0..10);
}

#[test]
fn joined_span_keeps_the_nonempty_span() {
    let source = "abcd";
    let spans = |left: std::ops::Range<usize>, right: std::ops::Range<usize>| {
        let document = build_in(
            source,
            vec![
                event(EventKind::Text(Text::Literal("x")), left),
                event(EventKind::Text(Text::Literal("y")), right),
            ],
        );
        let document = normalize_and_commit(edit(document));
        let paragraph = document.children(document.root()).next().unwrap();
        let joined = document.children(paragraph).next().unwrap();
        assert_eq!(document.resolve().text_content(paragraph), "xy");
        document.node(joined).unwrap().span.clone()
    };
    assert_eq!(spans(0..0, 1..3), 1..3);
    assert_eq!(spans(1..2, 0..0), 1..2);
    assert_eq!(spans(2..4, 0..1), 0..4);
}

#[test]
fn merges_adjacent_attention_of_the_same_kind() {
    assert_eq!(
        described_normalized(build(concat([
            emphasis(vec![text("a")]),
            emphasis(vec![text("b")]),
            emphasis(vec![text("c")]),
        ]))),
        r#"paragraph(emphasis("abc"))"#
    );
    assert_eq!(
        described_normalized(build(concat([
            strong(vec![text("a")]),
            vec![text("")],
            strong(vec![text("b")]),
        ]))),
        r#"paragraph(strong("ab"))"#
    );
    assert_eq!(
        described_normalized(build(concat([
            delete(vec![]),
            delete(vec![text("b")]),
            delete(vec![])
        ]))),
        r#"paragraph(delete("b"))"#
    );
    // Different kinds stay apart.
    assert_eq!(
        described_normalized(build(concat([
            emphasis(vec![text("a")]),
            strong(vec![text("b")]),
            emphasis(vec![text("c")]),
        ]))),
        r#"paragraph(emphasis("a") strong("b") emphasis("c"))"#
    );
}

#[test]
fn merging_applies_the_rules_again_at_the_join() {
    assert_eq!(
        described_normalized(build(concat([
            strong(concat([
                vec![text("a")],
                emphasis(vec![text("b")]),
                vec![text("")]
            ])),
            strong(concat([emphasis(vec![text("c")]), vec![text("d")]])),
        ]))),
        r#"paragraph(strong("a" emphasis("bc") "d"))"#
    );
}

#[test]
fn rejects_separators_in_phrasing() {
    let mut builder = AstBuilder::new();
    let events = vec![
        start(Tag::Document {
            line_ending: None,
            frontmatter: None,
        }),
        start(Tag::Paragraph),
        text("a"),
        separator(),
    ];
    assert!(matches!(
        builder.consume(&mut events.into_iter(), usize::MAX),
        Err(StreamError::InvalidNesting)
    ));
    let document = build(concat([emphasis(vec![text("a")])]));
    let paragraph = document.children(document.root()).next().unwrap();
    let emphasis = document.children(paragraph).next().unwrap();
    let mut editor = edit(document);
    for parent in [paragraph, emphasis] {
        assert!(matches!(
            editor.append_child(
                parent,
                EventKind::Separator {
                    value: Text::Literal("\n"),
                    conditional: false,
                },
            ),
            Err(StreamError::InvalidNesting)
        ));
    }
}

#[test]
fn keeps_separators_between_blocks() {
    let document = Document::parse(
        "a\\

b

> c
",
        &ParseOptions::default(),
    )
    .unwrap();
    let events = |document: &Document<&str>| {
        document
            .events()
            .map(|event| format!("{:?}", event.unwrap()))
            .collect::<Vec<_>>()
    };
    let before = events(&document);
    assert!(before.iter().any(|event| event.contains("Separator")));
    let document = normalize_and_commit(edit(document));
    assert_eq!(events(&document), before);
    // Text cannot sit beside a separator directly in a quote.
    let document = build(vec![]);
    let root = document.root();
    let mut editor = edit(document);
    let quote = editor
        .append_child(root, EventKind::Start(Tag::BlockQuote))
        .unwrap();
    assert!(matches!(
        editor.append_child(quote, EventKind::Text(Text::Literal("a"))),
        Err(StreamError::InvalidNesting)
    ));
}

#[test]
fn leaves_detached_trees_as_they_are() {
    // Only the document's tree is normalized: a detached one, whatever it holds, is left as it
    // is, and so are the roots that the tree's normalizing detaches.
    // The trees are detached and normalized in a session, whose view shows them until the commit
    // frees them.
    let document = build(concat([
        vec![text("a"), text("b")],
        emphasis(vec![text(""), text("")]),
        delete(concat([vec![text("c")], delete(vec![text("d")])])),
        emphasis(concat([
            vec![text(" e")],
            strong(vec![text(" f ")]),
            vec![text(" ")],
        ])),
    ]));
    let root = document.root();
    let paragraph = document.children(root).next().unwrap();
    let children: Vec<NodeId> = document.children(paragraph).collect();
    let mut editor = edit(document);
    for &child in &children[2..] {
        editor.detach(child).unwrap();
    }
    let view = editor.view();
    let detached: Vec<String> = children[2..]
        .iter()
        .map(|&id| describe(&view, id))
        .collect();
    assert_eq!(
        detached,
        [
            r#"emphasis("" "")"#,
            r#"delete("c" delete("d"))"#,
            r#"emphasis(" e" strong(" f ") " ")"#,
        ]
    );
    editor.detach(paragraph).unwrap();
    let before = describe(&editor.view(), paragraph);
    editor.normalize();
    assert!(normalize_unchanged(&mut editor));
    let view = editor.view();
    assert_eq!(describe(&view, paragraph), before);
    assert_eq!(
        children[2..]
            .iter()
            .map(|&id| describe(&view, id))
            .collect::<Vec<_>>(),
        detached
    );
    // Attached, the same paragraph is normalized.
    editor.attach(root, paragraph, None).unwrap();
    editor.normalize();
    assert_eq!(describe(&editor.view(), paragraph), r#"paragraph("ab")"#);
    let document = commit_unchanged(editor);
    assert!(children[2..].iter().all(|&id| document.node(id).is_none()));
    // What normalizing removes from the tree is freed, and normalizing again changes no slot of
    // the arena.
    let document = build(concat([
        vec![text("a")],
        strong(concat([vec![text("")], emphasis(vec![text("")])])),
    ]));
    let paragraph = document.children(document.root()).next().unwrap();
    let removed = document.children(paragraph).nth(1).unwrap();
    let mut editor = edit(document);
    editor.normalize();
    let view = editor.view();
    assert!(view.node(removed).is_none());
    assert_eq!(view.syntax(removed), None);
    let once = format!("{:?}", view.slots().collect::<Vec<_>>());
    editor.normalize();
    assert_eq!(
        format!("{:?}", editor.view().slots().collect::<Vec<_>>()),
        once
    );
}

#[test]
fn refreshes_the_item_it_changes() {
    let events = vec![
        start(Tag::Document {
            line_ending: None,
            frontmatter: None,
        }),
        start(Tag::List {
            start: None,
            tight: true,
        }),
        start(Tag::Item {
            checked: None,
            spread: false,
        }),
        start(Tag::Paragraph),
        text("a"),
        end(TagKind::Paragraph),
        start(Tag::Paragraph),
        end(TagKind::Paragraph),
        end(TagKind::Item),
        end(TagKind::List),
        end(TagKind::Document),
    ];
    let mut builder = AstBuilder::new();
    builder
        .consume(&mut events.into_iter(), usize::MAX)
        .unwrap();
    let document = builder.finish(String::new()).unwrap();
    let list = document.children(document.root()).next().unwrap();
    let item = document.children(list).next().unwrap();
    // The item ends in its empty tight paragraph, which renders nothing, as it does once
    // normalizing removes it and the item ends in the paragraph before it.
    let expected = "<ul>\n<li>a</li>\n</ul>";
    assert_eq!(rendered(&document), expected);
    let mut item_html = String::new();
    document
        .resolve()
        .render_node(item, &CompileOptions::default(), &mut item_html)
        .unwrap();
    assert_eq!(item_html, "<li>a</li>");
    let document = normalize_and_commit(edit(document));
    assert_eq!(document.children(item).count(), 1);
    assert_eq!(rendered(&document), expected);
}

#[test]
fn normalize_changes_each_shape() {
    assert!(unchanged_by_normalize(&build(vec![text("a")])));
    assert!(unchanged_by_normalize(&build(concat([
        emphasis(vec![text("a")]),
        strong(vec![text("b")])
    ]))));
    assert!(!unchanged_by_normalize(&build(vec![text("")])));
    assert!(!unchanged_by_normalize(&build(vec![text("a"), text("b")])));
    assert!(!unchanged_by_normalize(&build(concat([
        delete(vec![text("a")]),
        delete(vec![text("b")])
    ]))));
    assert!(!unchanged_by_normalize(&build(emphasis(vec![
        text("a"),
        text("")
    ]))));
    assert!(!unchanged_by_normalize(&build(concat([
        vec![text("a")],
        strong(vec![])
    ]))));
    assert!(!unchanged_by_normalize(&build(delete(emphasis(delete(
        vec![text("a")]
    ))))));
    assert!(unchanged_by_normalize(&build(delete(emphasis(vec![
        text("a")
    ])))));
    assert!(unchanged_by_normalize(&build(concat([
        delete(vec![text("a")]),
        emphasis(delete(vec![text("b")]))
    ]))));
}

#[test]
fn normalizing_a_normalized_document_changes_nothing() {
    let source =
        "# Title\n\nSome *emphasis*, **strong** and ~~struck~~ text.\n\n- [x] item\n- other\n";
    let document = Document::parse(source, &ParseOptions::gfm()).unwrap();
    assert!(unchanged_by_normalize(&document));
    let events = |document: &Document<&str>| {
        document
            .events()
            .map(|event| format!("{:?}", event.unwrap()))
            .collect::<Vec<_>>()
    };
    let before = events(&document);
    let document = normalize_and_commit(edit(document));
    assert_eq!(events(&document), before);
}

struct Random(u64);

impl Random {
    fn below(&mut self, bound: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % bound
    }
}

fn random_phrasing(random: &mut Random, depth: u32) -> Vec<Result<Event<'static>, StreamError>> {
    let mut events = Vec::new();
    for _ in 0..random.below(6) {
        let choice = random.below(if depth == 0 { 7 } else { 11 });
        match choice {
            0 => events.push(text("")),
            1 => events.push(text(
                ["a", "*", " ", "_", "\u{a0}", "\t", "\n", " a\t", "b\n "]
                    [random.below(9) as usize],
            )),
            2 => events.push(text("~")),
            3 => events.push(hard()),
            4 => events.push(soft()),
            5 => events.push(code(
                ["a", " "][random.below(2) as usize],
                [None, Some("x")][random.below(2) as usize],
            )),
            6 => events.push(code("m", None)),
            7 => events.extend(emphasis(random_phrasing(random, depth - 1))),
            8 => events.extend(strong(random_phrasing(random, depth - 1))),
            9 => events.extend(link(random_phrasing(random, depth - 1))),
            _ => events.extend(delete(random_phrasing(random, depth - 1))),
        }
    }
    events
}

/// A document of random blocks, each holding random phrasing: paragraphs, headings, table cells, task items and block quotes, with separators between some of them.
fn random_document(random: &mut Random) -> Document<String> {
    let mut events = Vec::new();
    for _ in 0..1 + random.below(3) {
        let phrasing = random_phrasing(random, 4);
        let block = match random.below(6) {
            0 => heading(phrasing),
            1 => table(without_breaks(phrasing)),
            2 => attention(
                Tag::List {
                    start: None,
                    tight: true,
                },
                TagKind::List,
                attention(
                    Tag::Item {
                        checked: Some(false),
                        spread: false,
                    },
                    TagKind::Item,
                    paragraph(phrasing),
                ),
            ),
            3 => attention(Tag::BlockQuote, TagKind::BlockQuote, paragraph(phrasing)),
            _ => paragraph(phrasing),
        };
        events.extend(block);
        if random.below(2) == 0 {
            events.push(separator());
        }
    }
    build_blocks(events)
}

/// The Markdown for `result`, or `None` where it has a node with no spelling that reads back,
/// which is an answer too.
fn written(result: Result<String, base_markdown::message::Message>) -> Option<String> {
    match result {
        Ok(markdown) => Some(markdown),
        Err(error) if error.rule_id == "unwritable-node" => None,
        Err(error) => panic!("{}", error),
    }
}

#[test]
fn normalize_makes_any_tree_normalized_and_is_idempotent() {
    let mut random = Random(0x9E37_79B9_7F4A_7C15);
    let mut unnormalized = 0;
    // 500 trees reach what 20,000 did that no other test reaches, in a fraction of the time.
    for _ in 0..500 {
        let document = random_document(&mut random);
        let normal = unchanged_by_normalize(&document);
        unnormalized += usize::from(!normal);
        // Serializing a tree that is not normalized may be wrong, but it must not panic.
        written(to_markdown(&document));
        let before = describe(&document, document.root());
        let document = normalize_and_commit(edit(document));
        assert!(unchanged_by_normalize(&document), "{}", before);
        let once = describe(&document, document.root());
        // A tree is reported as normalized exactly when normalizing changes nothing.
        assert_eq!(normal, once == before, "{before}");
        let markdown = written(to_markdown(&document));
        let document = normalize_and_commit(edit(document));
        assert_eq!(describe(&document, document.root()), once);
        assert_eq!(written(to_markdown(&document)), markdown);
    }
    assert!(unnormalized > 250, "{}", unnormalized);
}

// The serializer does nothing for trees that are not normalized beyond not panicking: write deeper random trees, unnormalized, across options.
#[test]
fn serializing_unnormalized_trees_does_not_panic() {
    let mut random = Random(0x2545_F491_4F6C_DD1D);
    let options = [
        base_markdown::MarkdownOptions::default(),
        base_markdown::MarkdownOptions {
            emphasis: '_',
            strong: '_',
            ..base_markdown::MarkdownOptions::default()
        },
    ];
    // As above, 500 trees cover what 20,000 did that no other test covers.
    for _ in 0..500 {
        let mut events = Vec::new();
        for _ in 0..1 + random.below(3) {
            let phrasing = random_phrasing(&mut random, 6);
            events.extend(match random.below(3) {
                0 => heading(phrasing),
                1 => table(without_breaks(phrasing)),
                _ => paragraph(phrasing),
            });
        }
        let document = build_blocks(events);
        for options in &options {
            written(support::fixture::to_markdown_with_options(
                &document, options,
            ));
        }
    }
}

/// Time normalizing the document from `build` and serializing the result, with `size` against eight times as many units. Serializing a small tree before normalizing checks that it does not panic, though it may have no spelling; that need not be linear, so it is not timed.
/// The tree is built, and its session opened and committed, outside the timed parts, so the work
/// timed is normalizing, and checking and serializing what it left.
fn assert_normalize_linear<T: IntoSession<String>>(
    label: &str,
    size: usize,
    build: impl Fn(usize) -> T,
) {
    let _ = build(size).markdown();
    assert_linear(label, size, |size| {
        let mut editor = build(size).session();
        let normalizing = timed(|| editor.normalize());
        let document = commit_unchanged(editor);
        normalizing
            + timed(|| {
                assert!(unchanged_by_normalize(&document));
                to_markdown(&document).unwrap();
            })
    });
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn joining_text_is_linear() {
    // Joining copies each text once. Copying what was joined so far on each join is cheap at small sizes, so this one is larger. The spaces that hard breaks in a table cell become are joined the same way.
    assert_normalize_linear("text", 1 << 14, |size| {
        build((0..size).map(|_| text("a")).collect())
    });
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn joining_code_is_linear() {
    // Code joins like text, but takes its own arm of the join.
    assert_normalize_linear("code", 1 << 10, |size| {
        build((0..size).map(|_| code("a", None)).collect())
    });
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn merging_attention_is_linear() {
    assert_normalize_linear("attention", 1 << 11, |size| {
        build(concat(
            (0..size).map(|_| emphasis(vec![text("a"), text("b")])),
        ))
    });
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn merging_nested_attention_is_linear() {
    // Each merge exposes another pair to merge one level down. The serializer recurses per level, so only normalizing is timed.
    let nested = |depth: usize| {
        let mut events = Vec::new();
        for _ in 0..depth {
            events.push(start(Tag::Strong));
            events.push(start(Tag::Emphasis));
        }
        events.push(text("a"));
        for _ in 0..depth {
            events.push(end(TagKind::Emphasis));
            events.push(end(TagKind::Strong));
        }
        events
    };
    assert_linear("nested attention", 1 << 11, |size| {
        let mut editor =
            build(concat([nested(size / 4), nested(size / 4)])).edit(MarkdownOptions::default());
        let started = Instant::now();
        editor.normalize();
        let elapsed = started.elapsed();
        let document = commit_unchanged(editor);
        assert!(unchanged_by_normalize(&document));
        // The emphasis in emphasis and strong in strong are unwrapped, and the text joined.
        assert_eq!(document.descendants(document.root()).count(), 5);
        elapsed
    });
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn removing_empty_attention_is_linear() {
    assert_normalize_linear("empty attention", 1 << 11, |size| {
        build(concat([
            vec![text("a")],
            concat((0..size / 4).map(|_| {
                concat([
                    emphasis(vec![text("")]),
                    strong(vec![]),
                    delete(emphasis(vec![])),
                ])
            })),
            vec![text("b")],
        ]))
    });
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn removing_empty_children_between_kept_ones_is_linear() {
    // Removing continues from the child kept before what was removed, not from the first child.
    assert_normalize_linear("empty text after text", 1 << 10, |size| {
        build(concat((0..size).map(|_| vec![text("a"), text("")])))
    });
    assert_normalize_linear("empty attention after text", 1 << 10, |size| {
        build(concat(
            (0..size).map(|_| concat([vec![text("a")], strong(vec![])])),
        ))
    });
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn removing_nested_empty_attention_is_linear() {
    // The serializer recurses per level, so only normalizing is timed.
    assert_linear("nested empty attention", 1 << 11, |size| {
        let mut events = vec![text("a")];
        events.extend((0..size).map(|_| start(Tag::Emphasis)));
        events.push(text(""));
        events.extend((0..size).map(|_| end(TagKind::Emphasis)));
        events.push(text("b"));
        let mut editor = edit(build(events));
        let started = Instant::now();
        editor.normalize();
        let elapsed = started.elapsed();
        let document = commit_unchanged(editor);
        assert!(unchanged_by_normalize(&document));
        assert_eq!(document.descendants(document.root()).count(), 3);
        elapsed
    });
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn unwrapping_nested_strikethrough_is_linear() {
    // Whether a node is inside strikethrough, emphasis or strong is counted on the way down, not found by searching its ancestors, so a deep chain of them in turn is unwrapped to one of each in linear time. Only normalizing is timed, as the serializer recurses per level.
    assert_linear(
        "strikethrough in turn with strong and emphasis",
        1 << 11,
        |size| {
            let cycles = size / 3;
            let mut events = Vec::new();
            for _ in 0..cycles {
                events.push(start(Tag::Delete));
                events.push(start(Tag::Strong));
                events.push(start(Tag::Emphasis));
            }
            events.push(text("a"));
            for _ in 0..cycles {
                events.push(end(TagKind::Emphasis));
                events.push(end(TagKind::Strong));
                events.push(end(TagKind::Delete));
            }
            let mut editor = edit(build(events));
            let started = Instant::now();
            editor.normalize();
            let elapsed = started.elapsed();
            let document = commit_unchanged(editor);
            assert!(unchanged_by_normalize(&document));
            assert_eq!(document.descendants(document.root()).count(), 6);
            elapsed
        },
    );
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn unwrapping_nested_emphasis_is_linear() {
    // Each unwrapping links the children in place and passes over them once more, as they would
    // have been at their own level.
    assert_linear("emphasis in emphasis", 1 << 11, |size| {
        let mut events: Vec<_> = (0..size).map(|_| start(Tag::Emphasis)).collect();
        events.push(text("a"));
        events.extend((0..size).map(|_| end(TagKind::Emphasis)));
        let mut editor = edit(build(events));
        let started = Instant::now();
        editor.normalize();
        let elapsed = started.elapsed();
        let document = commit_unchanged(editor);
        assert!(unchanged_by_normalize(&document));
        assert_eq!(document.descendants(document.root()).count(), 4);
        elapsed
    });
    // Strong that holds strong, merged into one, which is then unwrapped.
    assert_normalize_linear("merged strong in strong", 1 << 11, |size| {
        build(strong(concat((0..size).map(|_| strong(vec![text("a")])))))
    });
}

/// Asking whether each unbound shortcut in an item would read as its checkbox, which normalizing
/// makes text of (#627), takes time linear in the document: each walks back over what writes
/// nothing before it, or the empty paragraphs before its own, only to the node before that writes
/// something, so a long run of either before many shortcuts is passed once.
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn asking_whether_shortcuts_read_as_checkboxes_is_linear() {
    // Empty `values` of the inline HTML or text in `source`, in a session, which normalizing
    // then meets as the edits left it.
    fn emptied(source: String, values: &[&str]) -> Editor<String> {
        let document = Document::parse(source, &ParseOptions::default()).unwrap();
        let ids: Vec<NodeId> = document
            .descendants(document.root())
            .filter(|&id| match &document.node(id).unwrap().kind {
                EventKind::Text(value) | EventKind::Html { value, .. } => {
                    values.contains(&value.resolve(document.source()).unwrap())
                }
                _ => false,
            })
            .collect();
        let mut editor = edit(document);
        for id in ids {
            let kind = match editor.view().node(id).unwrap().kind {
                EventKind::Html { block, .. } => EventKind::Html {
                    value: Text::Literal(""),
                    block,
                },
                _ => EventKind::Text(Text::Literal("")),
            };
            editor.set_kind(id, kind).unwrap();
        }
        editor
    }
    // The first shortcut is made text, and the others stay.
    for (source, values, written) in [
        ("- <a><a>[x] b [x] b\n", &["<a>"], "- \\[x] b [x] b\n"),
        (
            "- a\n\n  a\n\n  [x] b\n\n  [x] b\n",
            &["a"],
            "- \\[x] b\n\n  [x] b\n",
        ),
    ] {
        let document = normalize_and_commit(emptied(source.to_owned(), values));
        assert_eq!(to_markdown(&document).unwrap(), written, "{:?}", source);
    }
    assert_normalize_linear("shortcuts after emptied HTML", 1 << 9, |size| {
        emptied(
            format!("- {}{}\n", "<a>".repeat(size), "[x] b ".repeat(size)),
            &["<a>"],
        )
    });
    assert_normalize_linear("shortcuts after emptied paragraphs", 1 << 8, |size| {
        emptied(
            format!(
                "- {}{}\n",
                "a\n\n  ".repeat(size),
                "[x] b\n\n  ".repeat(size)
            ),
            &["a"],
        )
    });
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn appending_to_an_item_is_linear() {
    // Appending finds the parent's last child from the child appended before, rather than walking its children, and refreshes an item's ending from the appended child alone. An item takes both paths.
    assert_linear("appending to an item", 1 << 11, |size| {
        // The session is opened before the timed part, as parsing is.
        let document = Document::parse("- a\n", &ParseOptions::default()).unwrap();
        let list = document.children(document.root()).next().unwrap();
        let item = document.children(list).next().unwrap();
        let mut editor = edit(document);
        let started = Instant::now();
        for _ in 0..size {
            let paragraph = editor
                .append_child(item, EventKind::Start(Tag::Paragraph))
                .unwrap();
            editor
                .append_child(paragraph, EventKind::Text(Text::Literal("b")))
                .unwrap();
        }
        let elapsed = started.elapsed();
        assert_eq!(editor.view().children(item).count(), size + 1);
        elapsed
    });
}

// An item's closing tag has a line break before it unless the last child that can end it is a
// tight paragraph, as its children decide when it is rendered, however it was edited.
#[test]
fn an_item_ends_as_its_last_block_does() {
    // The edits are made in a session, whose view renders the tree as they leave it.
    let html = |editor: &Editor<&str>| editor.view().html();
    let document = Document::parse("- a\n", &ParseOptions::default()).unwrap();
    let list = document.children(document.root()).next().unwrap();
    let item = document.children(list).next().unwrap();
    let mut editor = edit(document);
    assert_eq!(html(&editor), "<ul>\n<li>a</li>\n</ul>\n");
    let rule = editor.append_child(item, EventKind::Rule).unwrap();
    assert_eq!(html(&editor), "<ul>\n<li>a\n<hr />\n</li>\n</ul>\n");
    // A definition writes nothing after the item's last line, so the item still ends as before.
    editor
        .append_child(
            item,
            EventKind::Definition {
                label: Text::Literal("x"),
                destination: Text::Literal("y"),
                title: None,
            },
        )
        .unwrap();
    assert_eq!(html(&editor), "<ul>\n<li>a\n<hr />\n</li>\n</ul>\n");
    let paragraph = editor
        .append_child(item, EventKind::Start(Tag::Paragraph))
        .unwrap();
    editor
        .append_child(paragraph, EventKind::Text(Text::Literal("b")))
        .unwrap();
    // The paragraph after the rule starts a line, as it would after the parser's separator.
    assert_eq!(html(&editor), "<ul>\n<li>a\n<hr />\nb</li>\n</ul>\n");
    // Moving the rule after the paragraph makes it the item's last block again.
    editor.attach(item, rule, None).unwrap();
    assert_eq!(html(&editor), "<ul>\n<li>ab\n<hr />\n</li>\n</ul>\n");
    editor.detach(rule).unwrap();
    assert_eq!(html(&editor), "<ul>\n<li>ab</li>\n</ul>\n");
}

// A tight paragraph after a leaf block and a definition in an item renders on a line of its own,
// as the parser renders those blocks, and as the item reads back once written, though no
// separator follows the block once it is moved in, as the parser would put one there.
#[test]
fn a_tight_paragraph_after_a_block_and_a_definition_starts_a_line() {
    let html = |document: &Document<String>| {
        let mut output = String::new();
        document
            .render_html(&CompileOptions::default(), &mut output)
            .unwrap();
        output
    };
    let options = ParseOptions::gfm();
    for (block, rendered) in [
        ("***", "<hr />"),
        ("# h", "<h1>h</h1>"),
        ("h\n=", "<h1>h</h1>"),
        ("```\nc\n```", "<pre><code>c\n</code></pre>"),
        ("    c", "<pre><code>c\n</code></pre>"),
        ("<!-- x -->", "&lt;!-- x --&gt;"),
        (
            "| a |\n| - |\n| b |",
            "<table>\n<thead>\n<tr>\n<th>a</th>\n</tr>\n</thead>\n<tbody>\n<tr>\n<td>b</td>\n</tr>\n</tbody>\n</table>",
        ),
    ] {
        let document = Document::parse(format!("{block}\n\n- q\n- z\n"), &options).unwrap();
        let mut children = document.children(document.root());
        let (moved, separator, list) = (
            children.next().unwrap(),
            children.next().unwrap(),
            children.next().unwrap(),
        );
        let item = document.children(list).next().unwrap();
        let paragraph = document.children(item).next().unwrap();
        // The edits are made in a session, whose view renders the tree as they leave it.
        let mut editor = edit(document);
        editor.detach(separator).unwrap();
        editor.attach(item, moved, Some(paragraph)).unwrap();
        let definition = editor
            .append_child(
                item,
                EventKind::Definition {
                    label: Text::Literal("d"),
                    destination: Text::Literal("/d"),
                    title: None,
                },
            )
            .unwrap();
        editor.attach(item, definition, Some(paragraph)).unwrap();
        let expected = format!("<ul>\n<li>\n{rendered}\nq</li>\n<li>z</li>\n</ul>\n");
        assert_eq!(editor.view().html(), expected, "{block:?}");
        // A table cannot be followed by a definition in a tight item, which would read as its
        // row, so only the other blocks are parsed there.
        if !block.starts_with('|') {
            let indented = block.replace('\n', "\n  ");
            let parsed =
                Document::parse(format!("- {indented}\n  [d]: /d\n  q\n- z\n"), &options).unwrap();
            assert_eq!(html(&parsed), expected, "{block:?}");
        }
        let document = normalize_and_commit(editor);
        let written = to_markdown(&document).unwrap();
        let read = Document::parse(written.clone(), &options).unwrap();
        assert_eq!(html(&read), html(&document), "{block:?} {written:?}");
    }
}

#[test]
fn appending_after_an_edit_elsewhere_finds_the_last_child() {
    let document = build(vec![]);
    let root = document.root();
    let paragraph = document.children(root).next().unwrap();
    // The edits are made in a session, whose view shows the tree as they leave it, which the
    // commit would normalize.
    let mut editor = edit(document);
    let first = editor
        .append_child(paragraph, EventKind::Start(Tag::Emphasis))
        .unwrap();
    editor
        .append_child(first, EventKind::Text(Text::Literal("a")))
        .unwrap();
    // The last appended node is in another parent, so the paragraph's last child is found by walking.
    editor
        .append_child(paragraph, EventKind::Text(Text::Literal("b")))
        .unwrap();
    // The last appended node is no longer last once a node is attached after it.
    let moved = editor
        .append_child(first, EventKind::Text(Text::Literal("d")))
        .unwrap();
    let last = editor
        .append_child(paragraph, EventKind::Text(Text::Literal("c")))
        .unwrap();
    editor.attach(paragraph, moved, None).unwrap();
    assert!(editor.view().node(last).unwrap().next_sibling().is_some());
    editor
        .append_child(paragraph, EventKind::Text(Text::Literal("e")))
        .unwrap();
    assert_eq!(
        describe(&editor.view(), root),
        r#"paragraph(emphasis("a") "b" "c" "d" "e")"#
    );
}

fn image(
    children: Vec<Result<Event<'static>, StreamError>>,
) -> Vec<Result<Event<'static>, StreamError>> {
    attention(
        Tag::Image(Target::Resource {
            destination: Text::Literal("http://a.b"),
            title: None,
        }),
        TagKind::Image,
        children,
    )
}

fn link(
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

// The serializer no longer skips empty text, reads across text nodes, or merges attention. Each shape it used to handle serializes, once normalized, exactly as the normal tree written directly.
#[test]
fn normalizing_replaces_serializer_coping() {
    let cases = [
        // Empty text between attention, which the serializer skipped when looking ahead.
        (
            concat([
                emphasis(vec![text("a ")]),
                vec![text(""), text("")],
                emphasis(vec![text("b")]),
            ]),
            emphasis(vec![text("a b")]),
        ),
        // Empty text at the edge of attention, which the serializer skipped to find the edge character.
        (
            concat([
                vec![text("a")],
                emphasis(vec![text(""), text("*b"), text("")]),
                vec![text("c")],
            ]),
            concat([vec![text("a")], emphasis(vec![text("*b")]), vec![text("c")]]),
        ),
        // Adjacent attention of the same kind, which the serializer wrote as one node.
        (
            concat([strong(vec![text("a")]), strong(vec![text("b")])]),
            strong(vec![text("ab")]),
        ),
        // Text split before a tilde run, whose start the serializer carried over to the next text.
        (
            concat([delete(vec![text("a")]), vec![text("~"), text("~b")]]),
            concat([delete(vec![text("a")]), vec![text("~~b")]]),
        ),
        // Spaces after a link split over several texts, which the serializer read in turn.
        (
            concat([
                link(vec![text("http://a.b")]),
                vec![text(" "), text(""), text(" x")],
            ]),
            concat([link(vec![text("http://a.b")]), vec![text("  x")]]),
        ),
    ];
    for (unnormalized, normal) in cases {
        let document = build(unnormalized);
        let normal = build(normal);
        assert!(!unchanged_by_normalize(&document));
        assert!(unchanged_by_normalize(&normal));
        let document = normalize_and_commit(edit(document));
        assert_eq!(
            describe(&document, document.root()),
            describe(&normal, normal.root())
        );
        let markdown = to_markdown(&normal).unwrap();
        assert_eq!(to_markdown(&document).unwrap(), markdown);
        // The normal tree reads back from its Markdown.
        let reparsed = normalize_and_commit(edit(
            Document::parse(markdown.as_str(), &ParseOptions::gfm()).unwrap(),
        ));
        let paragraph = reparsed.children(reparsed.root()).next().unwrap();
        let expected = normal.children(normal.root()).next().unwrap();
        assert_eq!(
            describe(&reparsed, paragraph),
            describe(&normal, expected),
            "{markdown:?}"
        );
    }
}

fn code(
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

fn soft() -> Result<Event<'static>, StreamError> {
    event(EventKind::SoftBreak(Text::Literal("\n")), 0..0)
}

fn hard() -> Result<Event<'static>, StreamError> {
    event(EventKind::HardBreak, 0..0)
}

/// Build a document of block events.
fn build_blocks(blocks: Vec<Result<Event<'static>, StreamError>>) -> Document<String> {
    build_blocks_with(blocks, ParseOptions::default())
}

/// Build a document of block events, valid under `options`, which it records.
fn build_blocks_with(
    blocks: Vec<Result<Event<'static>, StreamError>>,
    options: ParseOptions,
) -> Document<String> {
    let mut events = vec![start(Tag::Document {
        line_ending: None,
        frontmatter: None,
    })];
    events.extend(blocks);
    events.push(end(TagKind::Document));
    let mut builder = AstBuilder::with_options(options);
    builder
        .consume(&mut events.into_iter(), usize::MAX)
        .unwrap();
    builder.finish(String::new()).unwrap()
}

fn paragraph(
    children: Vec<Result<Event<'static>, StreamError>>,
) -> Vec<Result<Event<'static>, StreamError>> {
    attention(Tag::Paragraph, TagKind::Paragraph, children)
}

fn heading(
    children: Vec<Result<Event<'static>, StreamError>>,
) -> Vec<Result<Event<'static>, StreamError>> {
    attention(Tag::Heading(1), TagKind::Heading, children)
}

/// A table with a head row of one cell holding `children`.
/// Phrasing without its soft and hard breaks, which a table cell cannot hold.
fn without_breaks(
    events: Vec<Result<Event<'static>, StreamError>>,
) -> Vec<Result<Event<'static>, StreamError>> {
    events
        .into_iter()
        .filter(|event| {
            !matches!(
                event,
                Ok(Event {
                    kind: EventKind::SoftBreak(_) | EventKind::HardBreak,
                    ..
                })
            )
        })
        .collect()
}

/// A table of one cell holding `children`, with the separator the parser puts after its row.
fn table(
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

/// Normalize `document`, which normalizing changes, check that normalizing the result again
/// changes nothing, and describe it. It normalizes once in a session, and describes the tree
/// before the commit, whose own normalize is checked to change nothing.
fn normalizes_to(document: Document<String>) -> String {
    assert!(!unchanged_by_normalize(&document));
    let mut editor = edit(document);
    editor.normalize();
    let view = editor.view();
    let once = describe(&view, view.root());
    let document = commit_unchanged(editor);
    assert!(unchanged_by_normalize(&document));
    let mut editor = edit(document);
    editor.normalize();
    let view = editor.view();
    assert_eq!(describe(&view, view.root()), once);
    once
}

#[test]
fn joins_adjacent_code() {
    assert_eq!(
        normalizes_to(build(vec![
            code("a", None),
            code("b", None),
            code("c", Some("rust")),
            text("z"),
            code("d", Some("rust")),
            code("e", None),
        ])),
        r#"paragraph(code "ab" code "c" "rust" "z" code "de" "rust")"#
    );
    // Code joins across what is removed between it, and once a merge brings it together.
    assert_eq!(
        normalizes_to(build(concat([
            vec![code("a", None), text("")],
            emphasis(vec![]),
            vec![code("b", None)],
            emphasis(vec![code("c", None)]),
            emphasis(vec![code("d", None)]),
        ]))),
        r#"paragraph(code "ab" emphasis(code "cd"))"#
    );
}

#[test]
fn moves_whitespace_out_of_attention() {
    assert_eq!(
        normalizes_to(build(concat([
            vec![text("a")],
            emphasis(vec![text(" b ")]),
            vec![text("c")],
        ]))),
        r#"paragraph("a " emphasis("b") " c")"#
    );
    // Through nested attention, joining what moved to the text beside it.
    assert_eq!(
        normalizes_to(build(concat([
            vec![text("a")],
            strong(concat([
                emphasis(vec![text("\u{a0}\u{3000}b")]),
                vec![text("c")],
                delete(vec![text("d\t"), soft()]),
            ])),
            vec![text("e")],
        ]))),
        r#"paragraph("a\u{a0}\u{3000}" strong(emphasis("b") "c" delete("d")) "\t" soft "e")"#
    );
    // Attention of whitespace alone is removed, and the whitespace takes its place.
    assert_eq!(
        normalizes_to(build(concat([
            vec![text("a")],
            emphasis(strong(vec![text(" "), soft()])),
            vec![text("b")],
        ]))),
        r#"paragraph("a " soft "b")"#
    );
    // A hard break at the start stays; one at the end moves out.
    assert_eq!(
        normalizes_to(build(concat([
            vec![text("a")],
            emphasis(vec![hard(), text("b"), hard()]),
            vec![text("c")],
        ]))),
        r#"paragraph("a" emphasis(break "b") break "c")"#
    );
    // Links and images keep whitespace at their edges.
    assert_eq!(
        described_normalized(build(concat([
            vec![text("a")],
            link(vec![text(" b ")]),
            vec![text("c")],
        ]))),
        r#"paragraph("a" link "http://a.b"(" b ") "c")"#
    );
    // Whitespace inside a link at the edge of attention stays in the link.
    assert_eq!(
        normalizes_to(build(concat([
            vec![text("a")],
            emphasis(concat([link(vec![text(" b")]), vec![text(" ")]])),
        ]))),
        r#"paragraph("a" emphasis(link "http://a.b"(" b")) " ")"#
    );
}

#[test]
fn whitespace_moved_out_merges_what_it_separated() {
    // Once the whitespace moves out, the strong it left empty is removed and the emphasis on either side meets.
    assert_eq!(
        normalizes_to(build(concat([
            emphasis(vec![text("a")]),
            strong(vec![text(" ")]),
            emphasis(vec![text("b")]),
        ]))),
        r#"paragraph(emphasis("a") " " emphasis("b"))"#
    );
    // Attention that meets once empty attention is removed merges first, so whitespace between the two stays inside.
    assert_eq!(
        normalizes_to(build(concat([
            emphasis(vec![text("a")]),
            strong(vec![text("")]),
            emphasis(vec![text(" b")]),
        ]))),
        r#"paragraph(emphasis("a b"))"#
    );
}

fn html(value: &'static str) -> Result<Event<'static>, StreamError> {
    event(
        EventKind::Html {
            value: Text::Literal(value),
            block: false,
        },
        0..0,
    )
}

#[test]
fn keeps_whitespace_at_the_edges_of_blocks() {
    // Whitespace is text, which normalizing never changes, so it stays at the edges of a paragraph, heading or table cell, where the serializer encodes it. Only soft breaks at either edge are removed.
    assert_eq!(
        normalizes_to(build(vec![soft(), text(" \t\na b\n "), soft()])),
        r#"paragraph(" \t\na b\n ")"#
    );
    for document in [
        build(vec![text("\r a\r\n")]),
        build(vec![text(" "), html("<b>"), text(" ")]),
        build(vec![hard(), text(" a")]),
        build_blocks(heading(vec![text(" \u{a0}a\u{a0} ")])),
        build_blocks(table(vec![text("\ta ")])),
    ] {
        assert!(
            unchanged_by_normalize(&document),
            "{}",
            describe(&document, document.root())
        );
    }
    // Whitespace that moved out of attention stays too.
    assert_eq!(
        normalizes_to(build_blocks(table(concat([
            emphasis(vec![text(" a")]),
            strong(vec![text("b ")]),
        ])))),
        r#"Start(Table { alignments: [None] })(Start(TableHead)(Start(TableRow)(cell(" " emphasis("a") strong("b") " ")) separator))"#
    );
    assert_eq!(
        normalizes_to(build(concat([
            emphasis(vec![text(" ")]),
            vec![html("<b>")]
        ]))),
        r#"paragraph(" " Html { value: Literal("<b>"), block: false }())"#
    );
    // The serializer writes the whitespace so that it reads back, including before inline HTML, which would otherwise start a line, where it can start an HTML block.
    for (source, expected) in [
        ("&#x20;hi&#x20;", "&#x20;hi&#x20;\n"),
        ("&#x9;", "&#x9;\n"),
        ("# &#x20;a&#x20;", "# &#x20;a&#x20;\n"),
        ("| &#x20;a&#x20; |\n| - |", "| &#x20;a&#x20; |\n| --- |\n"),
        ("*&#x20;a&#x20;*", "&#x20;*a*&#x20;\n"),
        ("&#x20;<b>", "&#x20;<b>\n"),
        ("<b>&#x20;", "<b>&#x20;\n"),
        ("&#x20;&#x20;<b>\n- a", "&#x20; <b>\n\n- a\n"),
        ("- <b>&#x20;", "- <b>&#x20;\n"),
        ("&#xA;<div>", "&#xA;<div>\n"),
    ] {
        let document = normalize_and_commit(edit(
            Document::parse(source.to_owned(), &ParseOptions::default()).unwrap(),
        ));
        assert!(unchanged_by_normalize(&document), "{}", source);
        let output = to_markdown(&document).unwrap();
        assert_eq!(output, expected, "{source}");
        let reparsed = normalize_and_commit(edit(
            Document::parse(output.clone(), &ParseOptions::default()).unwrap(),
        ));
        assert!(unchanged_by_normalize(&reparsed), "{}", source);
        let html = |document: &Document<String>| {
            let mut html = String::new();
            document
                .render_html(&CompileOptions::default(), &mut html)
                .unwrap();
            // The final line ending follows the output's, and the source has none.
            html.trim_end().to_owned()
        };
        assert_eq!(html(&reparsed), html(&document), "{source}");
        assert_eq!(to_markdown(&reparsed).unwrap(), output, "{source}");
    }
}

#[test]
fn removes_hard_breaks_at_the_end_of_a_block() {
    assert_eq!(
        normalizes_to(build(concat([
            vec![text("a"), hard(), text(" "), hard()],
            emphasis(vec![text("b"), hard(), soft()]),
            vec![hard()],
        ]))),
        r#"paragraph("a" break " " break emphasis("b"))"#
    );
    // A line ending in text is not a break, so the breaks before it stay.
    assert!(unchanged_by_normalize(&build(vec![
        text("a"),
        hard(),
        text("\n")
    ])));
    // Breaks alone are trimmed away, and the paragraph left empty with them.
    assert_eq!(
        normalizes_to(build_blocks(concat([
            paragraph(vec![text("a")]),
            vec![separator()],
            paragraph(concat([vec![hard()], emphasis(vec![hard()]), vec![hard()]])),
        ]))),
        r#"paragraph("a")"#
    );
}

// A table cell is one line, so a break in one has no spelling, as the parser never reads one there
// (#214). The rule looks at ancestors, so a cell can be built with one, which normalizing keeps and
// the writer refuses (contract 1.2).
#[test]
fn table_cells_hold_no_breaks() {
    for cell in [
        vec![text("a"), hard(), text("b")],
        emphasis(vec![text("a"), soft(), text("c")]),
        delete(emphasis(vec![text("d"), hard(), text("e")])),
    ] {
        let mut events = vec![start(Tag::Document {
            line_ending: None,
            frontmatter: None,
        })];
        events.extend(table(cell));
        events.push(end(TagKind::Document));
        let mut builder = AstBuilder::new();
        builder
            .consume(&mut events.into_iter(), usize::MAX)
            .unwrap();
        let document = normalize_and_commit(edit(builder.finish(String::new()).unwrap()));
        let error = base_markdown::to_markdown(&document).unwrap_err();
        assert_eq!(error.rule_id, "unwritable-node");
    }
}

#[test]
fn removes_empty_paragraphs_with_one_separator() {
    let blank = || paragraph(vec![soft(), hard()]);
    assert_eq!(
        normalizes_to(build_blocks(concat([
            blank(),
            vec![separator()],
            paragraph(vec![text("a")]),
            vec![separator()],
            blank(),
            vec![separator()],
            paragraph(vec![]),
            vec![separator()],
            paragraph(vec![text("b")]),
            vec![separator()],
            blank(),
        ]))),
        r#"paragraph("a") separator paragraph("b")"#
    );
    // Adjacent separators lose only one each.
    assert_eq!(
        normalizes_to(build_blocks(concat([
            paragraph(vec![text("a")]),
            vec![separator(), separator()],
            blank(),
            blank(),
        ]))),
        r#"paragraph("a")"#
    );
}

#[test]
fn keeps_task_markers_with_nothing_written_after_them() {
    let item = |children| {
        attention(
            Tag::List {
                start: None,
                tight: true,
            },
            TagKind::List,
            attention(
                Tag::Item {
                    checked: Some(false),
                    spread: false,
                },
                TagKind::Item,
                paragraph(children),
            ),
        )
    };
    let task = |inner: &str| {
        format!(r#"Start(List {{ start: None, tight: true }})(item task(paragraph({inner})))"#)
    };
    let normal = |document: Document<String>| {
        let document = normalize_and_commit(edit(document));
        assert!(unchanged_by_normalize(&document));
        describe(&document, document.root())
    };
    // Breaks after text are trimmed, as after any paragraph's phrasing.
    assert_eq!(
        normalizes_to(build_blocks(item(vec![text("a"), hard(), soft()]))),
        task(r#""a""#)
    );
    // So is a hard break that moves out of attention at the end.
    assert_eq!(
        normalizes_to(build_blocks(item(concat([
            vec![text("a")],
            emphasis(vec![text("b"), hard()]),
        ])))),
        task(r#""a" emphasis("b")"#)
    );
    // A marker followed by nothing is an empty task, which the parser reads where the marker
    // ends the paragraph (#199), so it stays, and the breaks after it are removed, as at the edges
    // of any paragraph, which leaves an empty task.
    let empty = build_blocks(item(vec![]));
    assert!(unchanged_by_normalize(&empty));
    assert_eq!(normal(empty), task(""));
    for after in [vec![soft()], vec![hard(), soft()]] {
        assert_eq!(normalizes_to(build_blocks(item(after))), task(""));
    }
    assert_eq!(
        normalizes_to(build_blocks(item(concat([vec![], emphasis(vec![hard()])])))),
        task("")
    );
    // Anything else after the marker is content, which is written after it, so the marker stays,
    // whitespace too, which the serializer encodes; trailing breaks are still removed, and
    // whitespace moved out of attention counts as text.
    for (after, expected) in [
        (vec![text(" ")], r#"" ""#),
        (vec![text("\t")], r#""\t""#),
        (vec![text(" "), soft()], r#"" ""#),
        (vec![text("\t"), hard()], r#""\t""#),
        (vec![text(" "), hard(), soft(), soft()], r#"" ""#),
        (vec![hard(), text(" ")], r#"break " ""#),
        (vec![text("  ")], r#""  ""#),
        (vec![text(" \t")], r#"" \t""#),
        (vec![text(" \u{a0}"), hard()], r#"" \u{a0}""#),
        (vec![text(" \u{3000}"), soft()], r#"" \u{3000}""#),
        (vec![text(" \n")], r#"" \n""#),
        (vec![text(" "), soft(), text(" ")], r#"" " soft " ""#),
        (vec![text(" "), text(" ")], r#""  ""#),
        (vec![text("\u{a0}"), hard()], r#""\u{a0}""#),
        (concat([vec![text(" ")], emphasis(vec![soft()])]), r#"" ""#),
        (
            concat([vec![], emphasis(vec![text(" ")]), vec![soft()]]),
            r#"" ""#,
        ),
        (
            concat([vec![text(" ")], emphasis(vec![text(" ")])]),
            r#""  ""#,
        ),
    ] {
        assert_eq!(normal(build_blocks(item(after))), task(expected));
    }
    // A marker followed by anything else stays, such as code or a link.
    for after in [
        vec![text(" "), code("c", None)],
        concat([vec![text(" ")], link(vec![text(" ")])]),
    ] {
        let mut children = vec![];
        children.extend(after);
        assert!(unchanged_by_normalize(&build_blocks(item(children))));
    }
    // Attention in it still moves its whitespace out.
    assert_eq!(
        normalizes_to(build_blocks(item(concat([
            vec![text(" ")],
            emphasis(vec![text("a ")]),
        ])))),
        task(r#"" " emphasis("a") " ""#)
    );
}

/// Normalize `document`, serialize it, and check the output is `expected` and serializes the same once read back.
fn serializes_stably(document: Document<String>, expected: &str) {
    let document = normalize_and_commit(edit(document));
    let output = to_markdown(&document).unwrap();
    assert_eq!(output, expected);
    let reparsed = normalize_and_commit(edit(
        Document::parse(output.clone(), &ParseOptions::default()).unwrap(),
    ));
    let html = |document: &Document<String>| {
        let mut html = String::new();
        document
            .render_html(&CompileOptions::default(), &mut html)
            .unwrap();
        // A built paragraph in a tight list may not be tight, which renders it in `<p>`, and the
        // item's closing tag after it on a line of its own.
        html.trim_end()
            .replace("<li>\n<p>", "<li>")
            .replace("</p>\n</li>", "</li>")
            .replace("</p></li>", "</li>")
    };
    assert_eq!(html(&reparsed), html(&document));
    assert_eq!(to_markdown(&reparsed).unwrap(), output);
}

#[test]
fn trimmed_shapes_serialize_stably() {
    let item = |children| {
        attention(
            Tag::List {
                start: None,
                tight: true,
            },
            TagKind::List,
            attention(
                Tag::Item {
                    checked: Some(false),
                    spread: false,
                },
                TagKind::Item,
                paragraph(children),
            ),
        )
    };
    serializes_stably(build_blocks(item(vec![text("a"), hard()])), "- [ ] a\n");
    serializes_stably(
        build_blocks(item(concat([
            vec![text("a")],
            emphasis(vec![text("b"), hard()]),
        ]))),
        "- [ ] a*b*\n",
    );
    // A marker with nothing after it but breaks is an empty task, written as the marker alone
    // (#199). Whitespace text after it is content, which is encoded, as the whitespace that is
    // the marker's syntax is not part of it.
    for (after, expected) in [
        (vec![], "- [ ]\n"),
        (vec![soft()], "- [ ]\n"),
        (vec![text(" ")], "- [ ] &#x20;\n"),
        (vec![text(" "), soft()], "- [ ] &#x20;\n"),
        (vec![text(" "), hard()], "- [ ] &#x20;\n"),
        (vec![text("\t"), hard()], "- [ ] &#x9;\n"),
    ] {
        serializes_stably(build_blocks(item(after)), expected);
    }
    // Anything else after the marker keeps it, and is written whole after the space that is the
    // marker's syntax, encoded where it would be trimmed or read as that space.
    for (after, expected) in [
        (vec![text("  ")], "- [ ] &#x20;&#x20;\n"),
        (vec![text(" \t")], "- [ ] &#x20;&#x9;\n"),
        (vec![text(" \u{a0}"), hard()], "- [ ] &#x20;\u{a0}\n"),
        (vec![text(" \u{3000}")], "- [ ] &#x20;\u{3000}\n"),
        (vec![text(" \n")], "- [ ] &#x20;&#xA;\n"),
        (
            vec![text(" "), soft(), text(" ")],
            "- [ ] &#x20;\n  &#x20;\n",
        ),
        (vec![text("\t ")], "- [ ] &#x9;&#x20;\n"),
        (vec![text("\ta")], "- [ ] &#x9;a\n"),
    ] {
        serializes_stably(build_blocks(item(after)), expected);
    }
    serializes_stably(
        build(concat([
            vec![text("a"), soft()],
            emphasis(vec![soft(), text(" b")]),
        ])),
        "a\n&#x20;*b*\n",
    );
}

#[test]
fn splitting_text_keeps_the_node_and_its_span() {
    // Source text, a literal, and borrowed and owned values each split.
    let source = " a ";
    let texts = [
        Text::Source(0..3),
        Text::Literal(" a "),
        Text::Value(Cow::Borrowed(" a ")),
        Text::Value(Cow::Owned(" a ".to_owned())),
    ];
    for value in texts {
        let document = build_in(
            source,
            concat([
                vec![text("x")],
                emphasis(vec![event(EventKind::Text(Text::Literal("b")), 0..3)]),
                vec![text("y")],
            ]),
        );
        let root = document.root();
        let paragraph = document.children(root).next().unwrap();
        let attention = document.children(paragraph).nth(1).unwrap();
        let inner = document.children(attention).next().unwrap();
        // Building copies borrowed values, so set the value in place, in a session, which
        // normalizing then meets as the edit left it, to keep it as it is.
        let mut editor = edit(document);
        editor.set_kind(inner, EventKind::Text(value)).unwrap();
        editor.normalize();
        let view = editor.view();
        assert_eq!(
            describe(&view, root),
            r#"paragraph("x " emphasis("a") " y")"#
        );
        // The text keeps its ID and span, and the whitespace split off joined the text beside it.
        assert_eq!(view.children(attention).next(), Some(inner));
        assert_eq!(view.node(inner).unwrap().span, 0..3);
        let document = commit_unchanged(editor);
        assert!(unchanged_by_normalize(&document));
    }
}

#[test]
fn moved_whole_nodes_keep_their_ids() {
    let document = build(concat([
        vec![text("a")],
        emphasis(vec![text("b"), soft()]),
        vec![text("c")],
    ]));
    let paragraph = document.children(document.root()).next().unwrap();
    let attention = document.children(paragraph).nth(1).unwrap();
    let soft = document.children(attention).nth(1).unwrap();
    let document = normalize_and_commit(edit(document));
    assert_eq!(
        describe(&document, paragraph),
        r#"paragraph("a" emphasis("b") soft "c")"#
    );
    // The soft break moved whole.
    assert_eq!(document.children(paragraph).nth(2), Some(soft));
}

#[test]
fn normalize_changes_each_edge_shape() {
    let shapes = [
        build(vec![code("a", None), code("b", None)]),
        build(emphasis(vec![text(" a")])),
        build(concat([vec![text("a")], emphasis(vec![text("b\u{a0}")])])),
        build(concat([vec![text("a")], emphasis(vec![soft(), text("b")])])),
        build(concat([
            vec![text("a")],
            strong(vec![text("b"), hard()]),
            vec![text("c")],
        ])),
        build(vec![soft(), text("a")]),
        build(vec![text("a"), soft()]),
        build(vec![text("a"), hard()]),
        build_blocks(heading(vec![soft(), text("a")])),
        build_blocks(paragraph(vec![])),
    ];
    for document in shapes {
        assert!(
            !unchanged_by_normalize(&document),
            "{}",
            describe(&document, document.root())
        );
    }
    let normal = [
        build(vec![code("a", None), code("b", Some("rust"))]),
        build(concat([
            vec![text("a ")],
            emphasis(vec![hard(), text("b")]),
            vec![text(" c")],
        ])),
        build(vec![text("\u{a0}a\u{a0}")]),
        build(vec![text(" a ")]),
        build(vec![hard(), text("a")]),
        build_blocks(heading(vec![text("\ta")])),
        build_blocks(table(vec![text("a\n")])),
        build(concat([
            vec![text("a")],
            link(vec![text(" b ")]),
            vec![text("c")],
        ])),
        build_blocks(heading(vec![])),
        build_blocks(table(vec![])),
    ];
    for document in normal {
        assert!(
            unchanged_by_normalize(&document),
            "{}",
            describe(&document, document.root())
        );
    }
}

/// Time normalizing the document from `build`, without serializing, for trees nested deeper than the serializer recurses comfortably, and check what is left with `check`.
fn assert_normalize_only_linear(
    label: &str,
    size: usize,
    build: impl Fn(usize) -> Document<String>,
    check: impl Fn(&Document<String>, usize),
) {
    assert_linear(label, size, |size| {
        let mut editor = edit(build(size));
        let started = Instant::now();
        editor.normalize();
        let elapsed = started.elapsed();
        let document = commit_unchanged(editor);
        assert!(unchanged_by_normalize(&document));
        check(&document, size);
        elapsed
    });
}

/// Attention nested `depth` deep, alternating emphasis and strong, each level holding `before`, the next level and `after`, around `inner`.
fn nested_edges(
    depth: usize,
    before: impl Fn() -> Vec<Result<Event<'static>, StreamError>>,
    inner: Vec<Result<Event<'static>, StreamError>>,
    after: impl Fn() -> Vec<Result<Event<'static>, StreamError>>,
) -> Vec<Result<Event<'static>, StreamError>> {
    let mut events = Vec::new();
    for level in 0..depth {
        events.push(start(if level % 2 == 0 {
            Tag::Emphasis
        } else {
            Tag::Strong
        }));
        events.extend(before());
    }
    events.extend(inner);
    for level in (0..depth).rev() {
        events.extend(after());
        events.push(end(if level % 2 == 0 {
            TagKind::Emphasis
        } else {
            TagKind::Strong
        }));
    }
    events
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn moving_whitespace_out_of_deep_attention_is_linear() {
    // Each level starts and ends with whitespace, which moves out through every level outside it. Attention already holds no whitespace at its edges once its parent has moved it out, so it is not searched again. Hard breaks at the end of each level take the same path.
    assert_normalize_only_linear(
        "whitespace at the edges of each level",
        1 << 9,
        |size| {
            build(concat([
                vec![text("x")],
                nested_edges(
                    size / 4,
                    || vec![text(" "), soft()],
                    vec![text("a")],
                    || vec![text(" ")],
                ),
                vec![text("y")],
            ]))
        },
        |document, size| {
            // Before the levels, the text that moved out stays apart between the soft breaks, the first joining "x"; after them, it all joins "y". The levels are unwrapped to one emphasis and one strong.
            assert_eq!(
                document.descendants(document.root()).count(),
                2 + size / 4 * 2 + 4
            );
        },
    );
    // Whitespace alone inside: every level is emptied and removed, and moving out continues from the level above, not from the outermost.
    assert_normalize_only_linear(
        "whitespace alone inside",
        1 << 9,
        |size| {
            build(concat([
                vec![text("x")],
                nested_edges(
                    size / 4,
                    || vec![text(" ")],
                    vec![soft()],
                    || vec![text("\t")],
                ),
                vec![text("y")],
            ]))
        },
        |document, _| {
            let paragraph = document.children(document.root()).next().unwrap();
            // The spaces join "x", the soft break stays apart, and the tabs join "y".
            assert_eq!(document.children(paragraph).count(), 3);
        },
    );
    // Whitespace at an edge of each of many sibling attention children: normalizing continues from what moved, not from the first child.
    let siblings = |label: &str, unit: &dyn Fn() -> Vec<Result<Event<'static>, StreamError>>| {
        assert_normalize_only_linear(
            label,
            1 << 9,
            |size| build(concat((0..size).map(|_| unit()))),
            |document, size| {
                let paragraph = document.children(document.root()).next().unwrap();
                assert_eq!(document.children(paragraph).count(), 2 * size);
            },
        );
    };
    siblings("whitespace leading each sibling", &|| {
        concat([vec![text("b")], emphasis(vec![text(" a")])])
    });
    siblings("whitespace trailing each sibling", &|| {
        concat([emphasis(vec![text("a ")]), vec![text("b")]])
    });
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn removing_break_chains_is_linear() {
    // At the end of a block, where the whole run is cut off at once.
    assert_normalize_linear("breaks at the end of a block", 1 << 9, |size| {
        build(concat([
            vec![text("a")],
            (0..size).map(|_| hard()).collect(),
        ]))
    });
    // At the end of attention, followed by more text, where the whole run moves out at once. In a table cell, each becomes a space and is joined, as `joining_text_is_linear` checks.
    assert_normalize_linear("breaks at the end of attention", 1 << 9, |size| {
        build(concat([
            emphasis(concat([
                vec![text("a")],
                (0..size).map(|_| hard()).collect(),
            ])),
            vec![text("b")],
        ]))
    });
}

#[test]
fn line_endings_in_code_are_rejected() {
    // The parser reads each line ending in inline code as one space, so a value with one is not one the parser stores, and normalizing rewrites no characters, so it is rejected where it is given (#257).
    for value in ["a\nb", "a\r\nb", "a\rb", "\n", "a\0b"] {
        let mut builder = AstBuilder::new();
        let events = vec![
            start(Tag::Document {
                line_ending: None,
                frontmatter: None,
            }),
            start(Tag::Paragraph),
            code(value, None),
            end(TagKind::Paragraph),
            end(TagKind::Document),
        ];
        assert!(
            matches!(
                builder.consume(&mut events.into_iter(), usize::MAX),
                Err(StreamError::InvalidValue)
            ),
            "{:?}",
            value
        );
    }
    // Flow code keeps its line endings.
    let document = build_blocks(vec![event(
        EventKind::CodeBlock {
            value: Text::Literal("a\nb\n"),
            info: None,
            fence: None,
            unclosed: false,
        },
        0..0,
    )]);
    assert!(unchanged_by_normalize(&document));
    let document = normalize_and_commit(edit(document));
    assert_eq!(to_markdown(&document).unwrap(), "```\na\nb\n```\n");
}

#[test]
fn empty_code_is_removed() {
    // A run of backticks with nothing between them is not code, so empty code cannot be written: it is valid, not normalized, and normalizing removes it, as it does inline HTML without a value, and what was on either side meets.
    assert_eq!(
        normalizes_to(build(vec![text("a"), code("", Some("rust")), text("b")])),
        r#"paragraph("ab")"#
    );
    assert_eq!(normalizes_to(build(vec![code("", None)])), "");
}

#[test]
fn code_reads_back_and_is_stable() {
    let values = [
        // Spaces at the edges, which the parser strips one of when the value is not only spaces.
        " a ", "  ", " ", " `", "`", "$",
        // A tab is not a space, so the parser strips the spaces around it.
        " \t ", "\t", " \u{a0} ",
    ];
    let mut trees = Vec::new();
    for value in values {
        for (prefix, literal) in [("x ", code(value, None)), ("x | y ", code(value, None))] {
            trees.push(build_blocks(paragraph(vec![text(prefix), literal])));
        }
        trees.push(build_blocks(heading(vec![code(value, None)])));
        trees.push(build_blocks(heading(vec![text("x "), code(value, None)])));
        trees.push(build_blocks(table(vec![text("x "), code(value, None)])));
    }
    for tree in trees {
        let unnormalized = to_markdown(&tree).unwrap();
        let normal = normalize_and_commit(edit(tree));
        assert!(unchanged_by_normalize(&normal));
        let markdown = to_markdown(&normal).unwrap();
        assert_eq!(unnormalized, markdown);
        let reparsed = Document::parse(markdown.as_str(), &ParseOptions::default()).unwrap();
        assert_eq!(to_markdown(&reparsed).unwrap(), markdown);
        let reparsed = normalize_and_commit(edit(reparsed));
        let reparsed_block = reparsed.children(reparsed.root()).next().unwrap();
        let normal_block = normal.children(normal.root()).next().unwrap();
        assert_eq!(
            describe(&reparsed, reparsed_block),
            describe(&normal, normal_block),
            "{markdown:?}"
        );
        assert_eq!(to_markdown(&reparsed).unwrap(), markdown);
    }
}

#[test]
fn code_of_spaces_around_a_tab_is_stable() {
    // The parser strips one space from each side of `  \t  `, as it is not only spaces, so the serializer pads it. Whitespace with a tab at an edge is not stripped, so it is written as it is.
    for source in ["x `  \t  `\n", "x ` \t`\n", "x `\t`\n", "x ` \ta\t `\n"] {
        let document = Document::parse(source, &ParseOptions::default()).unwrap();
        assert_eq!(to_markdown(&document).unwrap(), source);
    }
}

/// A block of a list tree built through the document API, which keeps paragraph and item rendering hints in step with the list.
enum Block {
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

fn append_block(editor: &mut Editor<String>, parent: NodeId, block: &Block) {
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

/// The tree of `block`, built by edits in a session and rebuilt by `as_built`, as the commit
/// would normalize it, so that what is checked of it meets it as the edits left it.
fn build_list(block: &Block) -> Document<String> {
    let mut editor = new_session();
    let root = editor.view().root();
    append_block(&mut editor, root, block);
    as_built(editor.view())
}

/// Whether normalizing `document` changes nothing but its separators, which a tree built by
/// appending blocks lacks between them where the parser puts them.
fn normalized_but_separators<S: AsRef<str> + Clone>(document: &Document<S>) -> bool {
    let normalized = normalize_and_commit(edit(document.clone()));
    canonical(&normalized) == canonical(document)
}

/// Whether normalizing `document` changes nothing but its separators and the spread its items
/// record, which `normalize` settles to what each is written with, and whether the first item
/// records spread once it has.
fn normalized_but_separators_and_spread<S: AsRef<str> + Clone>(
    document: &Document<S>,
) -> (bool, bool) {
    let normalized = normalize_and_commit(edit(document.clone()));
    let but_spread = |document: &Document<S>| {
        canonical(document)
            .into_iter()
            .map(|line| line.replace(":spread", ""))
            .collect::<Vec<_>>()
    };
    let first = normalized.descendants(normalized.root()).find_map(|id| {
        match normalized.node(id).unwrap().kind {
            EventKind::Start(Tag::Item { spread, .. }) => Some(spread),
            _ => None,
        }
    });
    (
        but_spread(&normalized) == but_spread(document),
        first == Some(true),
    )
}

fn rendered<T: Read + ?Sized>(document: &T) -> String {
    document.html().trim_end().to_owned()
}

/// Normalize `document`, serialize it, and assert that it reads back as the same tree and HTML and is written the same again. Returns the Markdown. A session is normalized in, so that normalizing meets its tree as its edits left it.
fn reads_back<S: AsRef<str> + Clone>(document: impl IntoSession<S>) -> String {
    let document = normalize_and_commit(document.session());
    assert!(unchanged_by_normalize(&document));
    let markdown = support::fixture::to_markdown(&document).unwrap();
    let reparsed = normalize_and_commit(edit(
        Document::parse(markdown.as_str(), &ParseOptions::default()).unwrap(),
    ));
    assert!(unchanged_by_normalize(&reparsed));
    assert_eq!(rendered(&reparsed), rendered(&document), "{markdown:?}");
    assert_eq!(canonical(&reparsed), canonical(&document), "{markdown:?}");
    assert_eq!(support::fixture::to_markdown(&reparsed).unwrap(), markdown);
    markdown
}

fn tight_of_first_list<T: Read + ?Sized>(document: &T) -> bool {
    let list = document.children(document.root()).next().unwrap();
    match document.node(list).unwrap().kind {
        EventKind::Start(Tag::List { tight, .. }) => tight,
        _ => unreachable!("the first block is a list"),
    }
}

#[test]
fn a_loose_list_records_how_it_reads_back_after_empty_paragraphs_are_removed() {
    use Block::{Code, List, Paragraph, Task};
    let text = |value: &str| EventKind::Text(Text::from(value.to_owned()));
    let p = |value: &str| Paragraph(vec![text(value)]);
    let empties = || {
        [
            Paragraph(vec![]),
            Paragraph(vec![EventKind::SoftBreak(Text::Literal("\n"))]),
            Paragraph(vec![EventKind::HardBreak]),
        ]
    };
    let nested = || List(None, true, vec![(false, vec![p("c")])]);
    // Each item records its spread both ways: as the parser infers it, from a blank line between its blocks, and as a hand-built tree may leave it, unset.
    for spread in [false, true] {
        let lone = |blocks: Vec<Block>| List(None, false, vec![(spread, blocks)]);
        for empty in empties() {
            let expected = "- b\n";
            // The only item of a loose list, left with one paragraph, cannot be written loose: no blank line can separate items or blocks, so normalizing makes the list tight (#128).
            let document = build_list(&lone(vec![empty, p("b")]));
            assert!(!unchanged_by_normalize(&document));
            assert_eq!(reads_back(document.clone()), expected);
            let document = normalize_and_commit(edit(document));
            assert!(tight_of_first_list(&document));
        }
        for (blocks, expected) in [
            (vec![p("b"), Paragraph(vec![])], "- b\n"),
            (vec![Paragraph(vec![])], "-\n"),
            (vec![Paragraph(vec![]), Code], "- ```\n  x\n  ```\n"),
            (vec![Paragraph(vec![]), nested()], "- - c\n"),
            // A task marker with text after it stays.
            (vec![Task(vec![text("x")]), Paragraph(vec![])], "- [ ] x\n"),
            // An empty task is its item's first block, written as its checkbox alone, so the
            // item holds two blocks and the list stays loose (#199).
            (vec![Task(vec![]), p("x")], "- [ ]\n\n  x\n"),
            // So is a lone item that was never emptied.
            (vec![p("b")], "- b\n"),
            (vec![], "-\n"),
            (vec![Code], "- ```\n  x\n  ```\n"),
        ] {
            assert_eq!(reads_back(build_list(&lone(blocks))), expected);
        }
        assert_eq!(
            reads_back(build_list(&List(
                Some(3),
                false,
                vec![(spread, vec![Paragraph(vec![]), p("b")])]
            ))),
            "3. b\n"
        );
        // An item left with two blocks or more is written with a blank line between them where it records spread or they need one, as two paragraphs do, and the list stays loose; otherwise it reads back tight.
        for (blocks, needed, expected) in [
            (
                vec![Paragraph(vec![]), p("b"), p("c")],
                true,
                "- b\n\n  c\n",
            ),
            (
                vec![p("b"), Paragraph(vec![]), nested()],
                false,
                "- b\n\n  - c\n",
            ),
            (
                vec![Paragraph(vec![]), p("b"), Code],
                false,
                "- b\n\n  ```\n  x\n  ```\n",
            ),
            (
                vec![Paragraph(vec![]), Code, Code],
                false,
                "- ```\n  x\n  ```\n\n  ```\n  x\n  ```\n",
            ),
            (
                vec![Paragraph(vec![]), nested(), p("b")],
                true,
                "- - c\n\n  b\n",
            ),
            (
                vec![Task(vec![text("x")]), Paragraph(vec![]), p("b")],
                true,
                "- [ ] x\n\n  b\n",
            ),
            (vec![p("a"), nested()], false, "- a\n\n  - c\n"),
        ] {
            let document = build_list(&lone(blocks));
            let loose = spread || needed;
            let expected = match loose {
                true => expected.to_owned(),
                false => expected.replace("\n\n", "\n"),
            };
            assert_eq!(reads_back(document.clone()), expected);
            let document = normalize_and_commit(edit(document));
            assert_eq!(tight_of_first_list(&document), !loose);
        }
        // With other items, the blank lines between items keep the list loose, wherever the emptied item is.
        for (items, expected) in [
            (
                vec![
                    (spread, vec![Paragraph(vec![]), p("b")]),
                    (false, vec![p("a")]),
                ],
                "- b\n\n- a\n",
            ),
            (
                vec![
                    (false, vec![p("a")]),
                    (spread, vec![Paragraph(vec![]), p("b")]),
                ],
                "- a\n\n- b\n",
            ),
            (
                vec![
                    (false, vec![p("a")]),
                    (spread, vec![Paragraph(vec![]), p("b")]),
                    (false, vec![p("c")]),
                ],
                "- a\n\n- b\n\n- c\n",
            ),
            (
                vec![(spread, vec![Paragraph(vec![])]), (false, vec![p("a")])],
                "-\n\n- a\n",
            ),
            (
                vec![
                    (spread, vec![Paragraph(vec![])]),
                    (spread, vec![Paragraph(vec![])]),
                ],
                "-\n\n-\n",
            ),
        ] {
            let document = build_list(&List(None, false, items));
            assert_eq!(reads_back(document.clone()), expected);
            let document = normalize_and_commit(edit(document));
            assert!(!tight_of_first_list(&document));
        }
        let ordered = List(
            Some(1),
            false,
            vec![
                (false, vec![p("a")]),
                (spread, vec![Paragraph(vec![]), p("b")]),
                (false, vec![p("c")]),
            ],
        );
        assert_eq!(reads_back(build_list(&ordered)), "1. a\n\n2. b\n\n3. c\n");
        // A nested list is made tight on its own, and a loose list around it stays loose while it has other items.
        let inner = || List(None, false, vec![(spread, vec![Paragraph(vec![]), p("b")])]);
        for (list, expected) in [
            (
                List(None, true, vec![(false, vec![p("a"), inner()])]),
                "- a\n  - b\n",
            ),
            (
                List(
                    None,
                    false,
                    vec![(false, vec![p("a")]), (false, vec![p("a"), inner()])],
                ),
                "- a\n\n- a\n  - b\n",
            ),
            (lone(vec![Paragraph(vec![]), inner()]), "- - b\n"),
        ] {
            assert_eq!(reads_back(build_list(&list)), expected);
        }
        // A tight list is left as it is.
        assert_eq!(
            reads_back(build_list(&List(
                None,
                true,
                vec![(spread, vec![Paragraph(vec![]), p("b")])]
            ))),
            "- b\n"
        );
    }
}

#[test]
fn normalize_changes_a_loose_list_that_reads_back_tight() {
    use Block::{Code, List, Paragraph};
    let p = || Paragraph(vec![EventKind::Text(Text::from("a".to_owned()))]);
    let lone = |blocks: Vec<Block>| List(None, false, vec![(true, blocks)]);
    assert!(!unchanged_by_normalize(&build_list(&lone(vec![p()]))));
    assert!(!unchanged_by_normalize(&build_list(&lone(vec![]))));
    assert!(!unchanged_by_normalize(&build_list(&lone(vec![Code]))));
    assert!(normalized_but_separators(&build_list(&lone(vec![
        p(),
        Code
    ]))));
    assert!(unchanged_by_normalize(&build_list(&List(
        None,
        false,
        vec![(false, vec![p()]), (false, vec![p()])]
    ))));
    assert!(unchanged_by_normalize(&build_list(&List(
        None,
        true,
        vec![(false, vec![p()])]
    ))));
    // A list holds only items, and separators sit between blocks, never between items.
    let document = build_list(&List(None, false, vec![]));
    let list = document.children(document.root()).next().unwrap();
    let mut editor = edit(document);
    for kind in [
        EventKind::Start(Tag::Paragraph),
        EventKind::Separator {
            value: Text::Literal("\n"),
            conditional: false,
        },
    ] {
        assert!(matches!(
            editor.append_child(list, kind),
            Err(StreamError::InvalidNesting)
        ));
    }
    // Separators between the blocks of an item are not counted. The separator is appended in a
    // session, in which normalizing meets it.
    let document = build_list(&lone(vec![p()]));
    let list = document.children(document.root()).next().unwrap();
    let item = document.children(list).next().unwrap();
    let mut editor = edit(document);
    editor
        .append_child(
            item,
            EventKind::Separator {
                value: Text::Literal("\n"),
                conditional: false,
            },
        )
        .unwrap();
    assert!(!normalize_unchanged(&mut editor));
    let document = commit_unchanged(editor);
    assert!(unchanged_by_normalize(&document));
    assert!(tight_of_first_list(&document));
}

#[test]
fn parsed_lone_loose_items_keep_their_output() {
    // The parser infers an item's spread from a blank line between its blocks in the source, including one that a nested list or footnote definition takes in at its end, as CommonMark does. So an item with a blank line after a nested list records spread, as its loose list does, and is written with a blank line between each of its blocks (#157). One with no other joins is written unchanged.
    for (source, expected) in [
        ("- a\n  - b\n\n  c\n", "- a\n\n  - b\n\n  c\n"),
        ("- [^1]: x\n\n  y\n", "- [^1]: x\n\n  y\n"),
        ("- a\n\n  [x]: /u\n", "- a\n\n  [x]: /u\n"),
        ("- a\n\n  b\n", "- a\n\n  b\n"),
    ] {
        let document = Document::parse(source, &ParseOptions::default()).unwrap();
        assert!(unchanged_by_normalize(&document));
        assert!(!tight_of_first_list(&document));
        assert_eq!(reads_back(document), expected);
    }
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn tightening_lone_loose_items_is_linear() {
    // Lone loose items nested in each other, each left with one block once its empty paragraph is removed. Appending nests in time linear in the depth, and serializing nests too deeply for the stack, so the tree is built from events and only normalizing is timed.
    assert_linear("nested lone loose items", 1 << 8, |size| {
        let mut events = Vec::new();
        for _ in 0..size {
            events.extend([
                start(Tag::List {
                    start: None,
                    tight: false,
                }),
                start(Tag::Item {
                    checked: None,
                    spread: false,
                }),
            ]);
            events.extend(paragraph(vec![]));
        }
        events.extend(paragraph(vec![text("a")]));
        for _ in 0..size {
            events.extend([end(TagKind::Item), end(TagKind::List)]);
        }
        // The session is opened and committed outside the timed parts, as the tree is built.
        let mut editor = build_blocks(events).session();
        let normalizing = timed(|| editor.normalize());
        let document = commit_unchanged(editor);
        normalizing + timed(|| assert!(unchanged_by_normalize(&document)))
    });
    // A lone item of many empty paragraphs and one that is not.
    assert_normalize_linear("a lone item of empty paragraphs", 1 << 8, |size| {
        let mut blocks: Vec<Block> = (0..size).map(|_| Block::Paragraph(vec![])).collect();
        blocks.push(Block::Paragraph(vec![EventKind::Text(Text::from(
            "a".to_owned(),
        ))]));
        build_list(&Block::List(None, false, vec![(false, blocks)]))
    });
    // A lone item of many blocks.
    assert_normalize_linear("a lone item of many blocks", 1 << 8, |size| {
        build_list(&Block::List(
            None,
            false,
            vec![(false, (0..size).map(|_| Block::Code).collect())],
        ))
    });
}

#[test]
fn an_empty_item_after_a_paragraph_in_a_tight_list_is_removed() {
    use Block::{List, Paragraph, Quote, Separator, Task};
    let text = |value: &str| EventKind::Text(Text::from(value.to_owned()));
    let p = |value: &str| Paragraph(vec![text(value)]);
    let tight = |items: Vec<Vec<Block>>| {
        List(
            None,
            true,
            items.into_iter().map(|blocks| (false, blocks)).collect(),
        )
    };
    let ordered = |start: u32, items: Vec<Vec<Block>>| {
        List(
            Some(start),
            true,
            items.into_iter().map(|blocks| (false, blocks)).collect(),
        )
    };
    let after_p = |list: Block| tight(vec![vec![p("p"), list]]);
    // An empty item cannot interrupt a paragraph, and `-` alone under one is a setext underline, so in a tight list, where no blank line can come between them, a list after a paragraph cannot start with an empty item: `- p\n  -` reads back as a heading, and `- p\n  1.` and `- p\n  *` as text (#129). Normalizing removes the leading empty items of such a list, and the list itself when none is left.
    for (block, expected) in [
        (after_p(tight(vec![vec![]])), "- p\n"),
        (
            tight(vec![vec![p("p"), tight(vec![vec![]])], vec![p("q")]]),
            "- p\n- q\n",
        ),
        (after_p(ordered(1, vec![vec![]])), "- p\n"),
        (
            after_p(ordered(1, vec![vec![], vec![p("a")]])),
            "- p\n  1. a\n",
        ),
        (after_p(tight(vec![vec![], vec![p("a")]])), "- p\n  - a\n"),
        (after_p(tight(vec![vec![], vec![]])), "- p\n"),
        (
            after_p(tight(vec![vec![], vec![], vec![p("a")], vec![]])),
            "- p\n  - a\n  -\n",
        ),
        // An empty paragraph between them is removed first.
        (
            tight(vec![vec![p("p"), Paragraph(vec![]), tight(vec![vec![]])]]),
            "- p\n",
        ),
        // Separators are not counted, and one goes with the list.
        (
            tight(vec![vec![p("p"), Separator, tight(vec![vec![Separator]])]]),
            "- p\n",
        ),
        (
            tight(vec![vec![
                p("p"),
                Separator,
                tight(vec![vec![]]),
                Separator,
                Block::Code,
            ]]),
            "- p\n  ```\n  x\n  ```\n",
        ),
        // A list that then follows the paragraph is handled in turn.
        (
            tight(vec![vec![
                p("p"),
                tight(vec![vec![]]),
                ordered(1, vec![vec![]]),
            ]]),
            "- p\n",
        ),
        (
            tight(vec![vec![
                p("p"),
                tight(vec![vec![]]),
                ordered(1, vec![vec![p("a")]]),
            ]]),
            "- p\n  1. a\n",
        ),
        // A loose nested list left with one item of one block reads back tight, so it is made tight.
        (
            after_p(List(
                None,
                false,
                vec![(true, vec![]), (true, vec![p("a")])],
            )),
            "- p\n  - a\n",
        ),
        // In a block quote, and at any depth.
        (Quote(vec![after_p(tight(vec![vec![]]))]), "> - p\n"),
        (
            after_p(tight(vec![vec![p("q"), tight(vec![vec![]])]])),
            "- p\n  - q\n",
        ),
        (
            tight(vec![vec![Quote(vec![after_p(tight(vec![
                vec![],
                vec![p("a")],
            ]))])]]),
            "- > - p\n  >   - a\n",
        ),
    ] {
        let document = build_list(&block);
        assert!(!unchanged_by_normalize(&document), "{:?}", expected);
        assert_eq!(reads_back(document), expected);
    }
    // Shapes that can be written are left as they are: an empty item after another item, an item whose only block is a list, an item of a task marker and its separator, which keeps the separator as text, a loose list, where a blank line comes before the nested list, and an empty item after a paragraph outside an item.
    for (block, expected) in [
        (
            after_p(tight(vec![vec![p("a")], vec![]])),
            "- p\n  - a\n  -\n",
        ),
        (
            after_p(tight(vec![vec![p("a")], vec![], vec![]])),
            "- p\n  - a\n  -\n  -\n",
        ),
        (
            after_p(tight(vec![vec![tight(vec![vec![]])]])),
            "- p\n  - -\n",
        ),
        (tight(vec![vec![p("p")], vec![]]), "- p\n-\n"),
        (
            List(None, false, vec![(true, vec![p("p"), tight(vec![vec![]])])]),
            "- p\n\n  -\n",
        ),
        (
            List(
                None,
                false,
                vec![
                    (true, vec![p("p"), tight(vec![vec![]])]),
                    (false, vec![p("q")]),
                ],
            ),
            "- p\n\n  -\n\n- q\n",
        ),
        (Quote(vec![p("p"), tight(vec![vec![]])]), "> p\n>\n> -\n"),
    ] {
        let document = build_list(&block);
        assert!(normalized_but_separators(&document), "{:?}", expected);
        assert_eq!(reads_back(document), expected);
    }
    // An empty task, its paragraph left empty once its breaks are removed, is written as its
    // checkbox alone, which reads as a task, so its item is not empty (#126, #199).
    for (block, expected) in [
        (after_p(tight(vec![vec![Task(vec![])]])), "- p\n  - [ ]\n"),
        (
            after_p(tight(vec![vec![Task(vec![EventKind::HardBreak])]])),
            "- p\n  - [ ]\n",
        ),
        (
            after_p(tight(vec![vec![Task(vec![EventKind::SoftBreak(
                Text::Literal("\n"),
            )])]])),
            "- p\n  - [ ]\n",
        ),
        (
            after_p(tight(vec![vec![Task(vec![])], vec![p("a")]])),
            "- p\n  - [ ]\n  - a\n",
        ),
    ] {
        assert_eq!(reads_back(build_list(&block)), expected);
    }
    // Whitespace after the marker is text, which a task writes, as the whitespace that is the
    // marker's syntax is not part of it.
    for (phrasing, expected) in [
        (" ", "- p\n  - [ ] &#x20;\n"),
        ("\t", "- p\n  - [ ] &#x9;\n"),
    ] {
        let block = after_p(tight(vec![vec![Task(vec![text(phrasing)])]]));
        assert_eq!(reads_back(build_list(&block)), expected);
    }
    let mut editor = new_session();
    let root = editor.view().root();
    append_block(&mut editor, root, &p("p"));
    append_block(&mut editor, root, &tight(vec![vec![]]));
    let document = as_built(editor.view());
    assert!(normalized_but_separators(&document));
    assert_eq!(reads_back(document), "p\n\n-\n");
    // An ordered list after a paragraph in a tight list cannot start at any number but 1 either, so once its leading empty items are removed, it starts at 1 (#152).
    let document = normalize_and_commit(edit(build_list(&after_p(ordered(
        3,
        vec![vec![], vec![p("a")]],
    )))));
    assert!(unchanged_by_normalize(&document));
    let outer = document.children(document.root()).next().unwrap();
    let item = document.children(outer).next().unwrap();
    let list = document.children(item).nth(1).unwrap();
    assert!(matches!(
        document.node(list).unwrap().kind,
        EventKind::Start(Tag::List {
            start: Some(1),
            tight: true
        })
    ));
    assert_eq!(document.children(list).count(), 1);
}

#[test]
fn an_ordered_list_after_a_paragraph_in_a_tight_list_starts_at_1() {
    use Block::{List, Paragraph, Quote, Separator};
    let text = |value: &str| EventKind::Text(Text::from(value.to_owned()));
    let p = |value: &str| Paragraph(vec![text(value)]);
    let tight = |items: Vec<Vec<Block>>| {
        List(
            None,
            true,
            items.into_iter().map(|blocks| (false, blocks)).collect(),
        )
    };
    let ordered = |start: u32, items: Vec<Vec<Block>>| {
        List(
            Some(start),
            true,
            items.into_iter().map(|blocks| (false, blocks)).collect(),
        )
    };
    let after_p = |list: Block| tight(vec![vec![p("p"), list]]);
    // Only an ordered list that starts at 1 can interrupt a paragraph, so in a tight list, where no blank line can come between them, `- p\n  3. a` reads back as text `p 3. a` (#152). Normalizing makes such a list start at 1, and keeps its items, and their numbers.
    for (block, expected) in [
        (after_p(ordered(3, vec![vec![p("a")]])), "- p\n  1. a\n"),
        (after_p(ordered(0, vec![vec![p("a")]])), "- p\n  1. a\n"),
        (after_p(ordered(2, vec![vec![p("a")]])), "- p\n  1. a\n"),
        (
            after_p(ordered(999_999_999, vec![vec![p("a")]])),
            "- p\n  1. a\n",
        ),
        // Its later items keep the numbers they were given, as renumbering is formatting (#634).
        (
            after_p(ordered(3, vec![vec![p("a")], vec![p("b")], vec![]])),
            "- p\n  1. a\n  4. b\n  5.\n",
        ),
        (
            tight(vec![
                vec![p("p"), ordered(3, vec![vec![p("a")]])],
                vec![p("q")],
            ]),
            "- p\n  1. a\n- q\n",
        ),
        (
            ordered(5, vec![vec![p("p"), ordered(5, vec![vec![p("a")]])]]),
            "5. p\n   1. a\n",
        ),
        // Removing the leading empty items of a list after a paragraph can leave it starting at another number, so this runs after that (#150).
        (
            after_p(ordered(2, vec![vec![], vec![p("a")]])),
            "- p\n  1. a\n",
        ),
        (
            after_p(ordered(5, vec![vec![Paragraph(vec![])], vec![p("a")]])),
            "- p\n  1. a\n",
        ),
        (
            tight(vec![vec![
                p("p"),
                tight(vec![vec![]]),
                Separator,
                ordered(4, vec![vec![p("a")]]),
            ]]),
            "- p\n  1. a\n",
        ),
        // Separators and empty paragraphs are not counted, and a list after another block keeps its start.
        (
            tight(vec![vec![
                p("p"),
                Separator,
                Paragraph(vec![]),
                ordered(3, vec![vec![p("a")]]),
                Separator,
                Block::Code,
                ordered(7, vec![vec![p("b")]]),
            ]]),
            "- p\n  1. a\n  ```\n  x\n  ```\n  7. b\n",
        ),
        // In a block quote, and at any depth.
        (
            Quote(vec![after_p(ordered(3, vec![vec![p("a")]]))]),
            "> - p\n>   1. a\n",
        ),
        (
            after_p(tight(vec![vec![p("q"), ordered(3, vec![vec![p("a")]])]])),
            "- p\n  - q\n    1. a\n",
        ),
        (
            tight(vec![vec![Quote(vec![after_p(ordered(
                3,
                vec![vec![p("a")]],
            ))])]]),
            "- > - p\n  >   1. a\n",
        ),
    ] {
        let document = build_list(&block);
        assert!(!unchanged_by_normalize(&document), "{:?}", expected);
        let once = normalize_and_commit(edit(document.clone()));
        let twice = normalize_and_commit(edit(once.clone()));
        assert_eq!(canonical(&twice), canonical(&once), "{:?}", expected);
        assert_eq!(reads_back(document), expected);
    }
    // Shapes that can be written are left as they are: an ordered list that starts at 1, a bullet list, an ordered list after a block other than a paragraph or as an item's first block, and an ordered list after a paragraph in a loose list or outside an item, where a blank line comes between them.
    for (block, expected) in [
        (after_p(ordered(1, vec![vec![p("a")]])), "- p\n  1. a\n"),
        (after_p(tight(vec![vec![p("a")]])), "- p\n  - a\n"),
        (
            tight(vec![vec![ordered(3, vec![vec![p("a")]])]]),
            "- 3. a\n",
        ),
        (
            tight(vec![vec![
                p("p"),
                Block::Code,
                ordered(3, vec![vec![p("a")]]),
            ]]),
            "- p\n  ```\n  x\n  ```\n  3. a\n",
        ),
        (
            tight(vec![vec![
                p("p"),
                Quote(vec![p("q")]),
                ordered(3, vec![vec![p("a")]]),
            ]]),
            "- p\n  > q\n  3. a\n",
        ),
        (
            List(
                None,
                false,
                vec![(true, vec![p("p"), ordered(3, vec![vec![p("a")]])])],
            ),
            "- p\n\n  3. a\n",
        ),
        (
            List(
                None,
                false,
                vec![
                    (true, vec![p("p"), ordered(3, vec![vec![p("a")]])]),
                    (false, vec![p("q")]),
                ],
            ),
            "- p\n\n  3. a\n\n- q\n",
        ),
        (
            Quote(vec![p("p"), ordered(3, vec![vec![p("a")]])]),
            "> p\n>\n> 3. a\n",
        ),
    ] {
        let document = build_list(&block);
        assert!(normalized_but_separators(&document), "{:?}", expected);
        assert_eq!(reads_back(document), expected);
    }
    // Outside a list, a blank line is written between a paragraph and an ordered list.
    let mut editor = new_session();
    let root = editor.view().root();
    append_block(&mut editor, root, &p("p"));
    append_block(&mut editor, root, &ordered(3, vec![vec![p("a")]]));
    let document = as_built(editor.view());
    assert!(normalized_but_separators(&document));
    assert_eq!(reads_back(document), "p\n\n3. a\n");
    // Parsed ordered lists after a paragraph in a tight item start at 1, also when written `01.` or `1)`, and are left as they are; other numbers are read as text.
    for source in [
        "- p\n  1. a\n",
        "- p\n  01. a\n",
        "- p\n  1) a\n",
        "- p\n  3. a\n",
    ] {
        let document = Document::parse(source, &ParseOptions::default()).unwrap();
        assert!(unchanged_by_normalize(&document), "{:?}", source);
    }
    // In a footnote definition, as in a block quote, a blank line is written between them.
    let source = "[^1]: p\n\n    3. a\n";
    let document = Document::parse(source, &ParseOptions::gfm()).unwrap();
    assert!(unchanged_by_normalize(&document));
    let before = canonical(&document);
    let document = normalize_and_commit(edit(document));
    assert_eq!(canonical(&document), before);
    assert_eq!(to_markdown(&document).unwrap(), source);
}

#[test]
fn a_footnote_definition_in_a_list_item_keeps_the_blank_line_before_a_paragraph() {
    // A footnote definition takes in the blank line after it. A parsed item of a definition and a paragraph records spread for that blank line, as its loose list does (#157), but the paragraph needs it whatever spread the item records, or it would read back as part of the definition (#148). An item with other blocks is then written with a blank line between each of them. The same holds when the definition ends in a block quote or list, or has several paragraphs, and before a definition or table, which cannot interrupt a paragraph either.
    for (source, expected) in [
        ("- [^1]: a\n\n  b\n- c", "- [^1]: a\n\n  b\n\n- c\n"),
        ("- c\n- [^1]: a\n\n  b", "- c\n\n- [^1]: a\n\n  b\n"),
        ("1. [^1]: a\n\n   b\n2. c", "1. [^1]: a\n\n   b\n\n2. c\n"),
        (
            "- x\n  [^1]: a\n\n  b\n- c",
            "- x\n\n  [^1]: a\n\n  b\n\n- c\n",
        ),
        (
            "- [^1]: a\n\n      b\n\n  c\n- d",
            "- [^1]: a\n\n      b\n\n  c\n\n- d\n",
        ),
        ("- [^1]: > q\n\n  b\n- c", "- [^1]: > q\n\n  b\n\n- c\n"),
        (
            "- [^1]: a\n\n      > q\n\n  b\n- c",
            "- [^1]: a\n\n      > q\n\n  b\n\n- c\n",
        ),
        ("- [^1]: - a\n\n  c\n- d", "- [^1]: - a\n\n  c\n\n- d\n"),
        (
            "- [^1]: a\n\n  [r]: /u\n- c",
            "- [^1]: a\n\n  [r]: /u\n\n- c\n",
        ),
        (
            "- [^1]: a\n\n  | x |\n  | - |\n- c",
            "- [^1]: a\n\n  | x |\n  | --- |\n\n- c\n",
        ),
        (
            "- a\n\n  - [^1]: x\n\n    y\n  - z",
            "- a\n\n  - [^1]: x\n\n    y\n\n  - z\n",
        ),
    ] {
        for source in [source, expected] {
            let document = Document::parse(source, &ParseOptions::default()).unwrap();
            assert!(!tight_of_first_list(&document), "{:?}", source);
            assert_eq!(reads_back(document), expected, "{:?}", source);
        }
    }
}

#[test]
fn a_footnote_definition_in_a_list_item_is_written_unchanged_otherwise() {
    // A line after a definition that does not end in a paragraph, or before a block that can interrupt a paragraph, ends the definition, so no blank line is added and a tight list stays tight. Outside a list, a blank line is always written between blocks.
    for (source, tight) in [
        ("- [^1]: # h\n  b\n- c\n", true),
        ("- [^1]:\n  b\n- c\n", true),
        ("- [^1]: | x |\n      | --- |\n  b\n- c\n", true),
        ("- [^1]: a\n  # h\n- c\n", true),
        ("- [^1]: a\n  [^2]: b\n- c\n", true),
        ("- [^1]: a\n  > b\n- c\n", true),
        ("- [^1]: a\n  # h\n\n- c\n", false),
        ("- [^1]: a\n  ```\n  x\n  ```\n\n- c\n", false),
        ("- [^1]: a\n  - b\n\n- c\n", false),
        ("- [^1]: a\n\n  b\n", false),
        ("- a\n\n  - b\n\n  c\n\n- d\n", false),
        ("> [^1]: a\n>\n> b\n", true),
        ("[^1]: a\n\nb\n", true),
        ("[^1]: a\n\n    b\n\nc\n", true),
        ("[^1]: a\n\n# h\n\n```\nx\n```\n\n- b\n\n[^2]: c\n", true),
    ] {
        let document = Document::parse(source, &ParseOptions::default()).unwrap();
        assert!(unchanged_by_normalize(&document), "{:?}", source);
        if source.starts_with('-') {
            assert_eq!(tight_of_first_list(&document), tight, "{:?}", source);
        }
        assert_eq!(reads_back(document), source);
    }
}

#[test]
fn a_built_footnote_definition_in_a_list_item_keeps_a_paragraph_after_it() {
    use Block::{Code, Footnote, List, Paragraph, Quote};
    let text = |value: &str| EventKind::Text(Text::from(value.to_owned()));
    let p = |value: &str| Paragraph(vec![text(value)]);
    // Whatever spread the item records, a paragraph after a definition that ends in a paragraph is written after a blank line, so it reads back outside the definition.
    for spread in [false, true] {
        let list =
            |first: Vec<Block>| List(None, false, vec![(spread, first), (false, vec![p("c")])]);
        for (blocks, expected) in [
            (
                vec![Footnote(vec![p("a")]), p("b")],
                "- [^1]: a\n\n  b\n\n- c\n",
            ),
            (
                vec![Footnote(vec![p("a"), p("d")]), p("b")],
                "- [^1]: a\n\n      d\n\n  b\n\n- c\n",
            ),
            (
                vec![
                    Footnote(vec![List(None, true, vec![(false, vec![p("a")])])]),
                    p("b"),
                ],
                "- [^1]: - a\n\n  b\n\n- c\n",
            ),
        ] {
            assert_eq!(reads_back(build_list(&list(blocks))), expected);
        }
        // Where the definition ends in a block quote that ends in one, a line of `>` alone ends
        // it instead, unless the item asks for a blank line (#474).
        let blocks = vec![Footnote(vec![Quote(vec![p("a")])]), p("b")];
        assert_eq!(
            reads_back(build_list(&list(blocks))),
            if spread {
                "- [^1]: > a\n\n  b\n\n- c\n"
            } else {
                "- [^1]: > a\n      >\n  b\n\n- c\n"
            }
        );
    }
    // A definition that ends in a code block, or is empty, is ended by the paragraph's line, so no blank line is needed between them.
    for (blocks, expected) in [
        (
            vec![Footnote(vec![Code]), p("b")],
            "- [^1]: ```\n      x\n      ```\n  b\n\n- c\n",
        ),
        (vec![Footnote(vec![]), p("b")], "- [^1]:\n  b\n\n- c\n"),
    ] {
        let list = List(None, false, vec![(false, blocks), (false, vec![p("c")])]);
        assert_eq!(reads_back(build_list(&list)), expected);
    }
}

#[test]
fn a_footnote_definition_in_the_only_item_of_a_loose_list_keeps_the_item_spread() {
    use Block::{Footnote, Leaf, List, Paragraph};
    let text = |value: &str| EventKind::Text(Text::from(value.to_owned()));
    let p = |value: &str| Paragraph(vec![text(value)]);
    let definition = || {
        Leaf(EventKind::Definition {
            label: Text::from("r".to_owned()),
            destination: Text::from("/u".to_owned()),
            title: None,
        })
    };
    // The blank line written after a footnote definition is taken in by the definition when read back, but comes between two blocks of the item all the same, so it reads back spread, and its list loose, whatever it records, and each of its blocks comes after a blank line.
    for spread in [false, true] {
        for (blocks, expected) in [
            (
                vec![
                    Footnote(vec![p("a")]),
                    p("b"),
                    List(Some(3), true, vec![(false, vec![p("c")])]),
                ],
                "- [^1]: a\n\n  b\n\n  3. c\n",
            ),
            (
                vec![
                    Footnote(vec![p("a")]),
                    p("b"),
                    List(None, true, vec![(false, vec![]), (false, vec![p("c")])]),
                ],
                "- [^1]: a\n\n  b\n\n  -\n  - c\n",
            ),
            (
                vec![Footnote(vec![]), Footnote(vec![p("x")]), definition()],
                "- [^1]:\n\n  [^2]: x\n\n  [r]: /u\n",
            ),
        ] {
            assert_eq!(
                reads_back(build_list(&List(None, false, vec![(spread, blocks)]))),
                expected
            );
        }
    }
    // Parsed, these are written as they were.
    for source in [
        "- [^2]: q\n\n  [^1]: a\n\n  b\n",
        "- [^x]: q\n\n  a\n\n  | \\- |\n  | --- |\n",
        "- [^1]: a\n\n  b\n\n  3. c\n",
    ] {
        let document = Document::parse(source, &ParseOptions::default()).unwrap();
        assert!(!tight_of_first_list(&document), "{:?}", source);
        assert_eq!(reads_back(document), source);
    }
    // A table whose header row lazily continues the item is written after a blank line, so it does not join the paragraph before it.
    let source = "- [^x]: q\n\n  a\n| - |\n  | - |\n";
    let document = Document::parse(source, &ParseOptions::default()).unwrap();
    assert_eq!(
        reads_back(document),
        "- [^x]: q\n\n  a\n\n  | \\- |\n  | --- |\n"
    );
}

/// Clear the recorded spread of each item of the first list, as a hand-built tree may leave it.
/// The kinds are set in a session, and the tree rebuilt by `as_built`, as its commit would
/// normalize it.
fn unset_spread(document: Document<String>) -> Document<String> {
    let list = document.children(document.root()).next().unwrap();
    let items: Vec<NodeId> = document.children(list).collect();
    let mut editor = edit(document);
    for item in items {
        if let EventKind::Start(Tag::Item { checked, .. }) = editor.view().node(item).unwrap().kind
        {
            editor
                .set_kind(
                    item,
                    EventKind::Start(Tag::Item {
                        checked,
                        spread: false,
                    }),
                )
                .unwrap();
        }
    }
    as_built(editor.view())
}

#[test]
fn a_list_that_cannot_interrupt_a_paragraph_in_a_loose_item_is_written_after_a_blank_line() {
    use Block::{Code, List, Paragraph, Quote};
    let text = |value: &str| EventKind::Text(Text::from(value.to_owned()));
    let p = |value: &str| Paragraph(vec![text(value)]);
    let tight = |start: Option<u32>, items: Vec<Vec<Block>>| {
        List(
            start,
            true,
            items.into_iter().map(|blocks| (false, blocks)).collect(),
        )
    };
    // A list that starts with an empty item, or is ordered and starts at a number other than 1, cannot interrupt a paragraph, so in a loose list a blank line comes between them, whatever the item records: `- p\n  -` would read back as a heading and `- p\n  3. a` as text (#151). The item reads back spread, as normalizing records.
    for spread in [None, Some(false), Some(true)] {
        let loose = |first: Vec<Block>| {
            List(
                None,
                false,
                vec![
                    (spread == Some(true), first),
                    (spread == Some(true), vec![p("q")]),
                ],
            )
        };
        for (block, expected) in [
            (
                loose(vec![p("p"), tight(None, vec![vec![]])]),
                "- p\n\n  -\n\n- q\n",
            ),
            (
                loose(vec![p("p"), tight(Some(3), vec![vec![p("a")]])]),
                "- p\n\n  3. a\n\n- q\n",
            ),
            (
                loose(vec![p("p"), tight(Some(0), vec![vec![p("a")]])]),
                "- p\n\n  0. a\n\n- q\n",
            ),
            (
                loose(vec![p("p"), tight(Some(1), vec![vec![]])]),
                "- p\n\n  1.\n\n- q\n",
            ),
            (
                loose(vec![p("p"), tight(Some(1), vec![vec![], vec![p("a")]])]),
                "- p\n\n  1.\n  2. a\n\n- q\n",
            ),
            (
                loose(vec![p("p"), tight(None, vec![vec![], vec![p("a")]])]),
                "- p\n\n  -\n  - a\n\n- q\n",
            ),
            (
                loose(vec![p("p"), tight(None, vec![vec![Paragraph(vec![])]])]),
                "- p\n\n  -\n\n- q\n",
            ),
            // The item then records spread, so a blank line comes before its other blocks too.
            (
                loose(vec![p("p"), tight(Some(3), vec![vec![p("a")]]), Code]),
                "- p\n\n  3. a\n\n  ```\n  x\n  ```\n\n- q\n",
            ),
            (
                loose(vec![
                    Code,
                    p("p"),
                    tight(None, vec![vec![]]),
                    tight(Some(1), vec![vec![p("a")]]),
                ]),
                "- ```\n  x\n  ```\n\n  p\n\n  -\n\n  1. a\n\n- q\n",
            ),
            (
                List(
                    None,
                    false,
                    vec![
                        (spread == Some(true), vec![p("q")]),
                        (
                            spread == Some(true),
                            vec![p("p"), tight(None, vec![vec![]])],
                        ),
                    ],
                ),
                "- q\n\n- p\n\n  -\n",
            ),
            (
                List(
                    Some(1),
                    false,
                    vec![
                        (
                            spread == Some(true),
                            vec![p("p"), tight(Some(3), vec![vec![p("a")]])],
                        ),
                        (spread == Some(true), vec![p("q")]),
                    ],
                ),
                "1. p\n\n   3. a\n\n2. q\n",
            ),
            (
                Quote(vec![loose(vec![p("p"), tight(None, vec![vec![]])])]),
                "> - p\n>\n>   -\n>\n> - q\n",
            ),
            (
                Quote(vec![loose(vec![
                    p("p"),
                    tight(Some(3), vec![vec![p("a")]]),
                ])]),
                "> - p\n>\n>   3. a\n>\n> - q\n",
            ),
            // A list that can interrupt a paragraph is written as before.
            (
                loose(vec![p("p"), tight(None, vec![vec![p("a")]])]),
                if spread == Some(true) {
                    "- p\n\n  - a\n\n- q\n"
                } else {
                    "- p\n  - a\n\n- q\n"
                },
            ),
            (
                loose(vec![p("p"), tight(Some(1), vec![vec![p("a")], vec![]])]),
                if spread == Some(true) {
                    "- p\n\n  1. a\n  2.\n\n- q\n"
                } else {
                    "- p\n  1. a\n  2.\n\n- q\n"
                },
            ),
            (
                loose(vec![Code, tight(Some(3), vec![vec![p("a")]])]),
                if spread == Some(true) {
                    "- ```\n  x\n  ```\n\n  3. a\n\n- q\n"
                } else {
                    "- ```\n  x\n  ```\n  3. a\n\n- q\n"
                },
            ),
        ] {
            let mut document = build_list(&block);
            if spread.is_none() && matches!(block, Block::List(..)) {
                document = unset_spread(document);
            }
            assert_eq!(reads_back(document), expected, "{:?}", spread);
        }
        // So does the only item of a loose list, also with a block after the list, which any loose list has a blank line before.
        for (blocks, expected) in [
            (
                vec![p("p"), tight(Some(3), vec![vec![p("a")]])],
                "- p\n\n  3. a\n",
            ),
            (vec![p("p"), tight(None, vec![vec![]])], "- p\n\n  -\n"),
            (
                vec![p("p"), tight(Some(3), vec![vec![p("a")]]), p("b")],
                "- p\n\n  3. a\n\n  b\n",
            ),
        ] {
            let mut document = build_list(&List(None, false, vec![(spread == Some(true), blocks)]));
            if spread.is_none() {
                document = unset_spread(document);
            }
            assert_eq!(reads_back(document), expected, "{:?}", spread);
        }
    }
    // Parsed, an item with a blank line before such a list records spread, and is written as it was. One where the list can interrupt the paragraph stays as it was too.
    for (source, expected) in [
        ("- p\n\n  -\n\n- q\n", "- p\n\n  -\n\n- q\n"),
        ("- p\n\n  3. a\n\n- q\n", "- p\n\n  3. a\n\n- q\n"),
        ("- p\n\n  3. a\n- q\n", "- p\n\n  3. a\n\n- q\n"),
        (
            "- p\n\n  1.\n  2. a\n\n- q\n",
            "- p\n\n  1.\n  2. a\n\n- q\n",
        ),
        ("> - p\n>\n>   -\n>\n> - q\n", "> - p\n>\n>   -\n>\n> - q\n"),
        ("- p\n  - a\n\n- q\n", "- p\n  - a\n\n- q\n"),
    ] {
        let document = Document::parse(source, &ParseOptions::default()).unwrap();
        if !source.starts_with('>') {
            assert!(!tight_of_first_list(&document), "{:?}", source);
        }
        assert_eq!(reads_back(document), expected, "{:?}", source);
    }
}

#[test]
fn a_tight_list_after_a_paragraph_in_a_tight_item_stays_tight() {
    use Block::{List, Paragraph};
    let text = |value: &str| EventKind::Text(Text::from(value.to_owned()));
    let p = |value: &str| Paragraph(vec![text(value)]);
    // In a tight list, normalizing removes the leading empty items and renumbers the list, so no blank line is written and the list stays tight (#150, #153).
    for (start, items, expected) in [
        (None, vec![vec![], vec![p("a")]], "- p\n  - a\n- q\n"),
        (Some(3), vec![vec![p("a")]], "- p\n  1. a\n- q\n"),
    ] {
        let nested = List(
            start,
            true,
            items.into_iter().map(|blocks| (false, blocks)).collect(),
        );
        let list = List(
            None,
            true,
            vec![(false, vec![p("p"), nested]), (false, vec![p("q")])],
        );
        let document = reads_back(build_list(&list));
        assert_eq!(document, expected);
        assert!(tight_of_first_list(
            &Document::parse(document.as_str(), &ParseOptions::default()).unwrap()
        ));
    }
}

#[test]
fn a_spread_item_fences_code_after_a_nested_list() {
    // An item that is spread, here by the blank line before an ordered list that starts at 3, keeps the blank line before code after the list, which is fenced (#157).
    // With `tight_definitions`, which does not change this join, it is the same (#160).
    for (source, expected, tight_definitions) in [false, true].iter().flat_map(|&tight| {
        [
            (
                "- p\n\n  3. a\n\n  ```\n  x\n  ```\n\n- q\n",
                "- p\n\n  3. a\n\n  ```\n  x\n  ```\n\n- q\n",
                tight,
            ),
            (
                "- p\n\n  3. a\n\n  ```\n  x\n  ```\n",
                "- p\n\n  3. a\n\n  ```\n  x\n  ```\n",
                tight,
            ),
        ]
    }) {
        let options = base_markdown::MarkdownOptions {
            tight_definitions,
            ..base_markdown::MarkdownOptions::default()
        };
        let document = normalize_and_commit(edit(
            Document::parse(source, &ParseOptions::default()).unwrap(),
        ));
        let markdown = support::fixture::to_markdown_with_options(&document, &options).unwrap();
        assert_eq!(markdown, expected, "{:?}", source);
        let reparsed = Document::parse(markdown.as_str(), &ParseOptions::default()).unwrap();
        assert_eq!(rendered(&reparsed), rendered(&document), "{:?}", source);
    }
}

#[test]
fn a_spread_item_keeps_tight_definitions() {
    // With `tight_definitions`, adjacent definitions in a spread item are joined by a line ending,
    // and its other blocks by blank lines, which show its spread. Where no other join is a blank
    // line, as where definitions are its only blocks, or where the others are joined by a line
    // ending after an HTML block that would take a blank line, the definitions are joined by
    // blank lines, which show it (#423).
    let options = base_markdown::MarkdownOptions {
        tight_definitions: true,
        ..base_markdown::MarkdownOptions::default()
    };
    for (source, expected) in [
        (
            "- p\n\n  3. a\n\n  [r]: /u\n  [s]: /v\n\n- q\n",
            "- p\n\n  3. a\n\n  [r]: /u\n  [s]: /v\n\n- q\n",
        ),
        (
            "- p\n\n    -\n  [r]: /u\n  [s]: /v",
            "- p\n\n  -\n\n  [r]: /u\n  [s]: /v\n",
        ),
        (
            "- [r]: /u\n\n  [s]: /v\n\n  p\n- q\n",
            "- [r]: /u\n  [s]: /v\n\n  p\n\n- q\n",
        ),
        (
            "- - <pre>\n   \n   [r]: /u\n   \n   [s]: /v\n",
            "- - <pre>\n    \n  [r]: /u\n\n  [s]: /v\n",
        ),
        (
            "- [r]: /u\n\n  [s]: /v\n- q\n",
            "- [r]: /u\n\n  [s]: /v\n\n- q\n",
        ),
        ("- [r]: /u\n\n  [s]: /v\n", "- [r]: /u\n\n  [s]: /v\n"),
        (
            "- [r]: /u\n  [s]: /v\n\n- q\n",
            "- [r]: /u\n  [s]: /v\n\n- q\n",
        ),
    ] {
        let document = Document::parse(source, &ParseOptions::default()).unwrap();
        assert_eq!(
            reads_back_with(document, &ParseOptions::default(), &options),
            expected,
            "{:?}",
            source
        );
    }
}

#[test]
fn tight_definitions_joins_other_blocks_as_without_it() {
    // Only adjacent definitions are joined differently, so a tight list stays tight, and code after a list is joined as without it (#157, #160).
    let tight = base_markdown::MarkdownOptions {
        tight_definitions: true,
        ..base_markdown::MarkdownOptions::default()
    };
    for source in [
        "- c\n- c\n",
        "1. a\n2. b\n",
        "- a\n  # h\n",
        "- [r]: /u\n  [s]: /v\n- q\n",
        "> [r]: /u\n> [s]: /v\n\np\n",
    ] {
        let document = Document::parse(source, &ParseOptions::default()).unwrap();
        assert_eq!(
            reads_back_with(document, &ParseOptions::default(), &tight),
            source
        );
    }
    // An item that records no spread, with two blocks that need a blank line between them, here two paragraphs, reads back spread, as normalizing records, so the join after a definition is a blank line too, and the item is written the same again (#157).
    use Block::{Leaf, List, Paragraph};
    let text = |value: &str| EventKind::Text(Text::from(value.to_owned()));
    let p = |value: &str| Paragraph(vec![text(value)]);
    let definition = Leaf(EventKind::Definition {
        label: Text::from("c".to_owned()),
        destination: Text::from("/u".to_owned()),
        title: None,
    });
    let nested = List(None, true, vec![(false, vec![p("x")])]);
    for (blocks, expected) in [
        (
            vec![definition, p("p"), p("r")],
            "- [c]: /u\n\n  p\n\n  r\n\n- q\n",
        ),
        (vec![p("b"), p("b"), nested], "- b\n\n  b\n\n  - x\n\n- q\n"),
    ] {
        let list = List(None, false, vec![(false, blocks), (false, vec![p("q")])]);
        assert_eq!(
            reads_back_with(build_list(&list), &ParseOptions::default(), &tight),
            expected
        );
    }
    let source = "- p\n  - a\n\n  ```\n  x\n  ```\n";
    let document = Document::parse(source, &ParseOptions::default()).unwrap();
    for options in [base_markdown::MarkdownOptions::default(), tight] {
        assert_eq!(
            support::fixture::to_markdown_with_options(&document, &options).unwrap(),
            "- p\n\n  - a\n\n  ```\n  x\n  ```\n"
        );
    }
}

/// As `reads_back`, but serialized with `options` and read back with `parse`.
fn reads_back_with<S: AsRef<str> + Clone>(
    document: impl IntoSession<S>,
    parse: &ParseOptions,
    options: &base_markdown::MarkdownOptions,
) -> String {
    let document = normalize_and_commit(document.session());
    assert!(unchanged_by_normalize(&document));
    let markdown = support::fixture::to_markdown_with_options(&document, options).unwrap();
    let reparsed = normalize_and_commit(edit(Document::parse(markdown.as_str(), parse).unwrap()));
    assert!(unchanged_by_normalize(&reparsed));
    assert_eq!(rendered(&reparsed), rendered(&document), "{markdown:?}");
    assert_eq!(canonical(&reparsed), canonical(&document), "{markdown:?}");
    assert_eq!(
        support::fixture::to_markdown_with_options(&reparsed, options).unwrap(),
        markdown
    );
    markdown
}

#[test]
fn code_that_starts_a_footnote_definition_is_fenced_on_its_line() {
    // Code that starts a footnote definition is fenced on the definition's first line, where indented code would read back as a paragraph, as `[^a]:     a` (#142).
    for parse in [ParseOptions::default(), ParseOptions::gfm()] {
        for (source, expected) in [
            // Issue #142.
            (
                "[^a]: ~~~\n    a\n    ~~~\n\nb[^a]",
                "[^a]: ```\n    a\n    ```\n\nb[^a]\n",
            ),
            ("[^1]:\n        x\n", "[^1]: ```\n    x\n    ```\n"),
            (
                "- [^1]:\n          x\n- a\n",
                "- [^1]: ```\n      x\n      ```\n- a\n",
            ),
            (
                "> [^1]:\n>         x\n",
                "> [^1]: ```\n>     x\n>     ```\n",
            ),
            (
                "[^1]: [^2]:\n            x\n",
                "[^1]: [^2]: ```\n        x\n        ```\n",
            ),
            (
                "[^1]:\n        x\n\n    a\n",
                "[^1]: ```\n    x\n    ```\n\n    a\n",
            ),
            (
                "- [^a]: ~~~\n      a\n      ~~~\n\n- b[^a]\n",
                "- [^a]: ```\n      a\n      ```\n\n- b[^a]\n",
            ),
            (
                "[^a]: ~~~\n    a\n\n    b\n    ~~~\n",
                "[^a]: ```\n    a\n\n    b\n    ```\n",
            ),
            // As is code that indented code could not write.
            ("[^a]: ~~~\n    ~~~\n", "[^a]: ```\n    ```\n"),
            (
                "[^a]: ~~~\n\n    a\n    ~~~\n",
                "[^a]: ```\n\n    a\n    ```\n",
            ),
            (
                "[^a]: ~~~ rs\n    a\n    ~~~\n",
                "[^a]: ```rs\n    a\n    ```\n",
            ),
        ] {
            let document = Document::parse(source, &parse).unwrap();
            assert_eq!(
                reads_back_with(document, &parse, &base_markdown::MarkdownOptions::default()),
                expected,
                "{source:?}"
            );
        }
    }
}

#[test]
fn two_code_blocks_that_start_a_footnote_definition_are_kept_apart() {
    // Two code blocks in a row are two fences, also at the start of a definition (#157).
    let parse = ParseOptions::default();
    let source = "[^1]:\n        x\n\n    ```\n    y\n    ```\n";
    let expected = "[^1]: ```\n    x\n    ```\n\n    ```\n    y\n    ```\n";
    let document = normalize_and_commit(edit(Document::parse(source, &parse).unwrap()));
    let markdown = support::fixture::to_markdown_with_options(
        &document,
        &base_markdown::MarkdownOptions::default(),
    )
    .unwrap();
    assert_eq!(markdown, expected);
    let reparsed = Document::parse(markdown.as_str(), &parse).unwrap();
    assert_eq!(rendered(&reparsed), rendered(&document));
}

#[test]
fn code_after_a_footnote_definition_reads_back() {
    // A fence after a footnote definition ends the definition, which takes in indented lines after a blank line.
    let parse = ParseOptions::default();
    for (source, expected) in [
        ("[^1]: f\n\n~~~\nx\n~~~\n", "[^1]: f\n\n```\nx\n```\n"),
        (
            "> [^1]: f\n>\n> ~~~\n> x\n> ~~~\n",
            "> [^1]: f\n>\n> ```\n> x\n> ```\n",
        ),
        (
            "- p\n\n  3. a\n\n  [^1]: f\n\n  ```\n  x\n  ```\n\n- q\n",
            "- p\n\n  3. a\n\n  [^1]: f\n\n  ```\n  x\n  ```\n\n- q\n",
        ),
        // Two fences in a row after the definition are joined by a blank line.
        (
            "[^1]: f\n\n~~~\nx\n~~~\n~~~\ny\n~~~\n",
            "[^1]: f\n\n```\nx\n```\n\n```\ny\n```\n",
        ),
    ] {
        let document = Document::parse(source, &parse).unwrap();
        assert_eq!(
            reads_back_with(document, &parse, &base_markdown::MarkdownOptions::default()),
            expected,
            "{source:?}"
        );
    }
}

#[test]
fn built_code_in_or_after_a_footnote_definition_reads_back() {
    use Block::{Code, Footnote, List, Paragraph, Quote};
    let text = |value: &str| EventKind::Text(Text::from(value.to_owned()));
    let p = |value: &str| Paragraph(vec![text(value)]);
    let parse = ParseOptions::default();
    let list = |spread: bool, first: Vec<Block>| {
        List(None, false, vec![(spread, first), (false, vec![p("c")])])
    };
    for (block, expected) in [
        // Issue #157: this was written `- [^1]: a\n      x\n\n- c\n`, where `x` joins the definition.
        (
            list(false, vec![Footnote(vec![p("a")]), Code]),
            "- [^1]: a\n  ```\n  x\n  ```\n\n- c\n",
        ),
        (
            list(false, vec![Footnote(vec![Code]), p("b")]),
            "- [^1]: ```\n      x\n      ```\n  b\n\n- c\n",
        ),
        (
            list(false, vec![Footnote(vec![p("a")]), Code, Code]),
            "- [^1]: a\n  ```\n  x\n  ```\n  ```\n  x\n  ```\n\n- c\n",
        ),
        // The blank line between the two code blocks shows the item is spread, so it reads back spread.
        (
            list(true, vec![Footnote(vec![p("a")]), Code, Code]),
            "- [^1]: a\n\n  ```\n  x\n  ```\n\n  ```\n  x\n  ```\n\n- c\n",
        ),
    ] {
        assert_eq!(
            reads_back_with(
                build_list(&block),
                &parse,
                &base_markdown::MarkdownOptions::default()
            ),
            expected
        );
    }
    for (block, expected) in [
        (Footnote(vec![Code]), "[^1]: ```\n    x\n    ```\n"),
        (
            Quote(vec![Footnote(vec![p("a")]), Code]),
            "> [^1]: a\n>\n> ```\n> x\n> ```\n",
        ),
        (
            Quote(vec![Footnote(vec![Code, p("b")])]),
            "> [^1]: ```\n>     x\n>     ```\n>\n>     b\n",
        ),
        // And code after a paragraph, with no definition.
        (Quote(vec![p("a"), Code]), "> a\n>\n> ```\n> x\n> ```\n"),
    ] {
        assert_eq!(
            reads_back_with(
                build_list(&block),
                &parse,
                &base_markdown::MarkdownOptions::default()
            ),
            expected
        );
    }
}

/// What someone wrote does not change for a list's spacing: paragraphs in a row in an item of a
/// tight list stay as they are, each keeping its ID and children, and as only a blank line keeps
/// them apart, the list is made loose, so its other items' paragraphs get `<p>` too.
#[test]
fn paragraphs_in_a_row_in_a_tight_item_make_the_list_loose() {
    use Block::{Code, List, Paragraph, Quote, Separator};
    let text = |value: &str| EventKind::Text(Text::from(value.to_owned()));
    let code = |value: &'static str| {
        Paragraph(vec![EventKind::Code {
            value: Text::Literal(value),
            language: None,
        }])
    };
    let p = |value: &str| Paragraph(vec![text(value)]);
    let list = |tight, items: Vec<Vec<Block>>| {
        List(
            None,
            tight,
            items.into_iter().map(|blocks| (false, blocks)).collect(),
        )
    };
    let tight = |items| list(true, items);
    for (block, expected) in [
        (tight(vec![vec![p("a"), p("b")]]), "- a\n\n  b\n"),
        (tight(vec![vec![p("a"), Separator, p("b")]]), "- a\n\n  b\n"),
        // Paragraphs that write nothing are removed first, so they part none.
        (
            tight(vec![vec![
                p("a"),
                Separator,
                Paragraph(vec![]),
                Separator,
                p("b"),
            ]]),
            "- a\n\n  b\n",
        ),
        (
            tight(vec![vec![
                p("a"),
                Paragraph(vec![EventKind::SoftBreak(Text::Literal("\n"))]),
            ]]),
            "- a\n",
        ),
        (
            tight(vec![vec![p("a"), p("b"), p("c")], vec![p("d")], vec![Code]]),
            "- a\n\n  b\n\n  c\n\n- d\n\n- ```\n  x\n  ```\n",
        ),
        // A list removed after a paragraph leaves the paragraphs on either side of it in a row (#129).
        (
            tight(vec![vec![p("a"), tight(vec![vec![]]), Separator, p("b")]]),
            "- a\n\n  b\n",
        ),
        (tight(vec![vec![code("a"), code("b")]]), "- `a`\n\n  `b`\n"),
        // In a block quote, and at any depth, where a list around it stays tight.
        (
            Quote(vec![tight(vec![vec![p("a"), p("b")]])]),
            "> - a\n>\n>   b\n",
        ),
        (
            tight(vec![
                vec![p("x"), tight(vec![vec![p("a"), p("b")]])],
                vec![p("y")],
            ]),
            "- x\n  - a\n\n    b\n- y\n",
        ),
    ] {
        let document = build_list(&block);
        let kept: Vec<_> = document
            .descendants(document.root())
            .filter(|&id| {
                matches!(
                    document.node(id).unwrap().kind,
                    EventKind::Start(Tag::Paragraph)
                ) && document
                    .children(id)
                    .any(|id| !matches!(document.node(id).unwrap().kind, EventKind::SoftBreak(_)))
            })
            .map(|id| (id, document.children(id).collect::<Vec<_>>()))
            .collect();
        let document = normalize_and_commit(edit(document));
        assert!(unchanged_by_normalize(&document), "{:?}", expected);
        let paragraphs: Vec<_> = document
            .descendants(document.root())
            .filter(|&id| {
                matches!(
                    document.node(id).unwrap().kind,
                    EventKind::Start(Tag::Paragraph)
                )
            })
            .map(|id| (id, document.children(id).collect::<Vec<_>>()))
            .collect();
        assert_eq!(paragraphs, kept, "{:?}", expected);
        assert_eq!(reads_back(document), expected);
    }
    // In a loose list, a block quote and the document, paragraphs in a row need nothing changed but the spread that a loose list's item reads back with.
    for (block, expected) in [
        (
            List(None, false, vec![(true, vec![p("a"), p("b")])]),
            "- a\n\n  b\n",
        ),
        (
            list(false, vec![vec![p("a"), p("b")], vec![p("c")]]),
            "- a\n\n  b\n\n- c\n",
        ),
        (Quote(vec![p("a"), p("b")]), "> a\n>\n> b\n"),
    ] {
        let document = build_list(&block);
        let (but_spread, spread) = normalized_but_separators_and_spread(&document);
        assert!(
            but_spread && (spread || matches!(block, Quote(_))),
            "{:?}",
            expected
        );
        assert_eq!(reads_back(document), expected);
    }
    let mut editor = new_session();
    let root = editor.view().root();
    append_block(&mut editor, root, &p("a"));
    append_block(&mut editor, root, &p("b"));
    let document = as_built(editor.view());
    assert!(normalized_but_separators(&document));
    assert_eq!(reads_back(document), "a\n\nb\n");
}

/// An ordered list after a paragraph or definition in an item of a tight list is made to start at
/// 1 only where the list stays tight. Where anything else in it needs a blank line, or shows one,
/// it is made loose, and a blank line comes before the ordered list too, which keeps its number.
#[test]
fn an_ordered_list_keeps_its_number_where_the_list_around_it_ends_loose() {
    for (source, expected) in [
        ("- a\n\n  3. b\n", "- a\n  1. b\n"),
        ("- a\n\n  0. b\n\n- c\n", "- a\n  1. b\n- c\n"),
        ("- [a]: /u\n\n  3. b\n", "- [a]: /u\n  1. b\n"),
        // In an item other than the first.
        ("- a\n- b\n\n  3. c\n", "- a\n- b\n  1. c\n"),
        // The HTML block takes the blank line after it, which shows the list loose.
        ("- <!--\n\n- a\n\n  3. b\n", "- <!--\n  \n- a\n\n  3. b\n"),
        ("- <!--\n\n- a\n\n  0. b\n", "- <!--\n  \n- a\n\n  0. b\n"),
        // Before the ordered list, after it, and in its own item.
        (
            "- x\n\n  y\n\n- a\n\n  3. b\n",
            "- x\n\n  y\n\n- a\n\n  3. b\n",
        ),
        (
            "- a\n\n  3. b\n\n- > x\n\n  > y\n",
            "- a\n\n  3. b\n\n- > x\n\n  > y\n",
        ),
        (
            "- a\n\n  3. b\n\n  c\n\n  4) d\n",
            "- a\n\n  3. b\n\n  c\n\n  4. d\n",
        ),
        // Each list decides for the lists in its own items.
        (
            "- a\n\n  3. b\n\n     4. c\n\n     d\n\n- e\n",
            "- a\n  1. b\n\n     4. c\n\n     d\n- e\n",
        ),
        (
            "- x\n\n  y\n\n- a\n\n  3. b\n\n     4. c\n",
            "- x\n\n  y\n\n- a\n\n  3. b\n     1. c\n",
        ),
    ] {
        // The kinds are set in a session, in which normalizing meets them.
        let document = Document::parse(source.to_owned(), &ParseOptions::default()).unwrap();
        let ids = document.descendants(document.root()).collect::<Vec<_>>();
        let mut editor = edit(document);
        for id in ids {
            if let EventKind::Start(Tag::List { start, .. }) = editor.view().node(id).unwrap().kind
            {
                let list = Tag::List { start, tight: true };
                editor.set_kind(id, EventKind::Start(list)).unwrap();
            }
        }
        let document = normalize_and_commit(editor);
        assert!(unchanged_by_normalize(&document), "{:?}", source);
        assert_eq!(reads_back(document), expected, "{source:?}");
    }
}

/// A paragraph after a block quote that ends in a list or footnote definition ending in a
/// paragraph is kept apart by a line of `>` alone, which ends that paragraph in the quote. It is a
/// blank line in the list or definition, but a blank line in a block quote makes no list outside
/// it loose, as in cmark (#421), so the item's list stays tight and normalizing keeps it so.
#[test]
fn a_paragraph_after_a_quote_that_ends_in_a_list_keeps_a_tight_list_tight() {
    use Block::{Footnote, List, Paragraph, Quote, Separator};
    let text = |value: &str| EventKind::Text(Text::from(value.to_owned()));
    let p = |value: &str| Paragraph(vec![text(value)]);
    let tight = |items: Vec<Vec<Block>>| {
        List(
            None,
            true,
            items.into_iter().map(|blocks| (false, blocks)).collect(),
        )
    };
    for (block, expected) in [
        (
            tight(vec![vec![
                Quote(vec![tight(vec![vec![p("a")]])]),
                Separator,
                p("p"),
            ]]),
            "- > - a\n  >\n  p\n",
        ),
        (
            tight(vec![vec![
                Quote(vec![Footnote(vec![p("a")])]),
                Separator,
                p("p"),
            ]]),
            "- > [^1]: a\n  >\n  p\n",
        ),
        (
            tight(vec![
                vec![Quote(vec![tight(vec![vec![p("a")]])]), Separator, p("p")],
                vec![p("q")],
            ]),
            "- > - a\n  >\n  p\n- q\n",
        ),
    ] {
        let document = build_list(&block);
        assert!(unchanged_by_normalize(&document), "{:?}", expected);
        let written = reads_back(document);
        assert_eq!(written, expected);
        let read = Document::parse(written.as_str(), &ParseOptions::default()).unwrap();
        assert!(unchanged_by_normalize(&read), "{:?}", expected);
        assert_eq!(reads_back(read), expected);
    }
}

#[test]
fn blocks_that_need_a_blank_line_in_a_tight_item_make_the_list_loose() {
    use Block::{Code, Footnote, List, Paragraph, Quote, Separator};
    let text = |value: &str| EventKind::Text(Text::from(value.to_owned()));
    let p = |value: &str| Paragraph(vec![text(value)]);
    let tight = |items: Vec<Vec<Block>>| {
        List(
            None,
            true,
            items.into_iter().map(|blocks| (false, blocks)).collect(),
        )
    };
    let quote = |value: &str| Quote(vec![p(value)]);
    // In an item of a tight list, a paragraph after a list or footnote definition that ends in a paragraph would continue that paragraph without a blank line, and two block quotes in a row would read back as one. Each needs a blank line, which makes the list loose, so normalizing makes it loose (#154). Its other items' paragraphs in a row stay apart, as a loose list can write them.
    for (block, expected) in [
        (
            tight(vec![
                vec![tight(vec![vec![p("a")]]), Separator, p("p")],
                vec![p("q"), Separator, p("r")],
            ]),
            "- - a\n\n  p\n\n- q\n\n  r\n",
        ),
        (
            tight(vec![vec![quote("a"), Separator, quote("b")]]),
            "- > a\n\n  > b\n",
        ),
        (
            tight(vec![vec![Quote(vec![]), Separator, quote("b")]]),
            "- >\n\n  > b\n",
        ),
        (
            tight(vec![vec![quote("a"), Separator, quote("b")], vec![p("q")]]),
            "- > a\n\n  > b\n\n- q\n",
        ),
        (
            tight(vec![vec![p("q")], vec![quote("a"), Separator, quote("b")]]),
            "- q\n\n- > a\n\n  > b\n",
        ),
        (
            tight(vec![vec![Footnote(vec![p("a")]), Separator, p("p")]]),
            "- [^1]: a\n\n  p\n",
        ),
        // Separators and empty paragraphs are not counted.
        (
            tight(vec![vec![
                quote("a"),
                Separator,
                Paragraph(vec![]),
                Separator,
                quote("b"),
            ]]),
            "- > a\n\n  > b\n",
        ),
        // Only the list that holds the item is made loose.
        (
            tight(vec![vec![
                p("x"),
                Separator,
                tight(vec![vec![quote("a"), Separator, quote("b")]]),
            ]]),
            "- x\n  - > a\n\n    > b\n",
        ),
        (
            Quote(vec![tight(vec![vec![quote("a"), Separator, quote("b")]])]),
            "> - > a\n>\n>   > b\n",
        ),
    ] {
        let document = build_list(&block);
        assert!(!unchanged_by_normalize(&document), "{:?}", expected);
        let once = normalize_and_commit(edit(document.clone()));
        let twice = normalize_and_commit(edit(once.clone()));
        assert_eq!(canonical(&twice), canonical(&once), "{:?}", expected);
        assert_eq!(reads_back(document), expected);
    }
    // The list and every paragraph of its items are made loose.
    let document = build_list(&tight(vec![
        vec![quote("a"), Separator, quote("b")],
        vec![p("q")],
    ]));
    let document = normalize_and_commit(edit(document));
    let list = document.children(document.root()).next().unwrap();
    assert!(matches!(
        document.node(list).unwrap().kind,
        EventKind::Start(Tag::List { tight: false, .. })
    ));
    assert!(rendered(&document).contains("<li>\n<p>q</p>\n</li>"));
    // Shapes that can be written tight are left as they are: a paragraph after a list that does not end in a paragraph, such as one whose last item is empty, which the parser gives for `* *\n  p`, on the next line; a paragraph after a block quote that ends in a paragraph, through block quotes in it, which a line of `>` ends, or in a list in a block quote in it, which that line closes; blocks other than a paragraph after a list or block quote; and a paragraph after a block quote that ends in a list that does not end in a paragraph.
    for (block, expected) in [
        (
            tight(vec![vec![tight(vec![vec![]]), Separator, p("p")]]),
            "- -\n  p\n",
        ),
        (
            tight(vec![vec![
                tight(vec![vec![p("a")], vec![Code]]),
                Separator,
                p("p"),
            ]]),
            "- - a\n  - ```\n    x\n    ```\n  p\n",
        ),
        (
            tight(vec![vec![quote("a"), Separator, p("p")]]),
            "- > a\n  >\n  p\n",
        ),
        (
            tight(vec![vec![Quote(vec![quote("a")]), Separator, p("p")]]),
            "- > > a\n  >\n  p\n",
        ),
        (
            tight(vec![vec![
                Quote(vec![Quote(vec![tight(vec![vec![p("a")]])])]),
                Separator,
                p("p"),
            ]]),
            "- > > - a\n  >\n  p\n",
        ),
        (
            tight(vec![vec![tight(vec![vec![p("a")]]), Code]]),
            "- - a\n  ```\n  x\n  ```\n",
        ),
        (
            tight(vec![vec![quote("a"), Code]]),
            "- > a\n  ```\n  x\n  ```\n",
        ),
        (
            tight(vec![vec![
                Quote(vec![tight(vec![vec![Code]])]),
                Separator,
                p("p"),
            ]]),
            "- > - ```\n  >   x\n  >   ```\n  p\n",
        ),
        (
            tight(vec![vec![p("p"), Separator, quote("a"), Separator, p("q")]]),
            "- p\n  > a\n  >\n  q\n",
        ),
    ] {
        let document = build_list(&block);
        assert!(normalized_but_separators(&document), "{:?}", expected);
        assert_eq!(reads_back(document), expected);
    }
    for source in ["* *\n  p\n", "- 1.\n  p\n", "- - a\n  -\n  p\n"] {
        let document = Document::parse(source, &ParseOptions::default()).unwrap();
        assert!(unchanged_by_normalize(&document), "{:?}", source);
        assert!(tight_of_first_list(&document), "{:?}", source);
        reads_back(document);
    }
    // In a loose list, these have a blank line between them too, whatever their item records, so it reads back spread, as normalizing records.
    for (block, expected) in [
        (
            List(
                None,
                false,
                vec![
                    (false, vec![quote("a"), Separator, quote("b"), Code]),
                    (false, vec![p("q")]),
                ],
            ),
            "- > a\n\n  > b\n\n  ```\n  x\n  ```\n\n- q\n",
        ),
        (
            List(
                None,
                false,
                vec![(false, vec![quote("a"), Separator, quote("b")])],
            ),
            "- > a\n\n  > b\n",
        ),
        (
            List(
                None,
                false,
                vec![
                    (false, vec![tight(vec![vec![p("a")]]), Separator, p("p")]),
                    (false, vec![p("q")]),
                ],
            ),
            "- - a\n\n  p\n\n- q\n",
        ),
        // A blank line is written after a list in a loose list whatever it ends in, as before.
        (
            List(
                None,
                false,
                vec![
                    (false, vec![tight(vec![vec![]]), Separator, p("p")]),
                    (false, vec![p("q")]),
                ],
            ),
            "- -\n\n  p\n\n- q\n",
        ),
    ] {
        let document = build_list(&block);
        assert_eq!(
            normalized_but_separators_and_spread(&document),
            (true, true),
            "{:?}",
            expected
        );
        assert_eq!(reads_back(document), expected);
    }
}

#[test]
fn a_paragraph_after_a_block_quote_in_an_item_is_written_after_a_line_of_quote_marker() {
    // In an item that asks for no blank line, a paragraph directly after a block quote that ends in a paragraph would continue it lazily: `- > a\n  p` reads back as one quote of `a p` (#154). A line of `>` alone ends the quote's paragraph without a blank line in the item, so a tight list stays tight. This holds for a table, a definition and a setext heading, which would continue it too, for block quotes and lists in the item, and for a quote that ends in a list, where the line is a blank line in the list's last item, which makes no list outside the quote loose (#421).
    for source in [
        "- > a\n  >\n  p\n",
        "- > a\n  >\n  p\n- q\n",
        "- > > a\n  >\n  p\n",
        "- > a\n  >\n  | a |\n  | --- |\n",
        "- > a\n  >\n  [x]: y\n",
        "> - > a\n>   >\n>   p\n",
        "- q\n  - > a\n    >\n    p\n",
        "1. > a\n   >\n   p\n",
        "- > - a\n  >\n  p\n",
        "- > - a\n  >\n  p\n- q\n",
        // In a loose list, an item that does not record spread is written the same.
        "- > a\n  >\n  p\n\n- q\n",
        "- > - a\n  >\n  p\n\n- q\n",
    ] {
        let document = Document::parse(source, &ParseOptions::default()).unwrap();
        assert!(unchanged_by_normalize(&document), "{:?}", source);
        assert_eq!(reads_back(document), source);
    }
    // A spread item and the only item of a loose list are written with a blank line instead.
    for source in [
        "- > a\n\n  p\n",
        "- > - a\n\n  p\n\n- q\n",
        "- > a\n\n  p\n\n  ```\n  x\n  ```\n\n- q\n",
    ] {
        let document = Document::parse(source, &ParseOptions::default()).unwrap();
        assert!(unchanged_by_normalize(&document), "{:?}", source);
        assert_eq!(reads_back(document), source);
    }
    // A heading of one line is written ATX, which is not continued, so nothing is written between them.
    let source = "- > a\n  >\n  b\n  -\n";
    let document = Document::parse(source, &ParseOptions::default()).unwrap();
    assert_eq!(reads_back(document), "- > a\n  ## b\n");
    // The line is indented as the item's other lines are.
    for (indent, expected) in [
        (base_markdown::IndentOptions::Tab, "-   > a\n    >\n    p\n"),
        (base_markdown::IndentOptions::Mixed, "- > a\n  >\n  p\n"),
    ] {
        let options = base_markdown::MarkdownOptions {
            list_item_indent: indent,
            ..base_markdown::MarkdownOptions::default()
        };
        let document = Document::parse("- > a\n  >\n  p\n", &ParseOptions::default()).unwrap();
        assert_eq!(
            reads_back_with(document, &ParseOptions::default(), &options),
            expected
        );
    }
    // With `tight_definitions`, blocks other than adjacent definitions are joined as without it, here by a blank line, since the item is spread.
    let options = base_markdown::MarkdownOptions {
        tight_definitions: true,
        ..base_markdown::MarkdownOptions::default()
    };
    let document = Document::parse("- > a\n\n  p\n", &ParseOptions::default()).unwrap();
    assert_eq!(
        reads_back_with(document, &ParseOptions::default(), &options),
        "- > a\n\n  p\n"
    );
}

/// A nested list or footnote definition whose last blocks lead to a block quote that ends in a
/// paragraph is ended by a line of `>` alone as that quote's last line, which ends its paragraph,
/// continues each container around it and is no blank line in the item, so a tight list stays
/// tight, as the parser reads it and as after a block quote itself (#421). Normalizing made the
/// list loose, which changed the HTML of a parsed document (#474).
#[test]
fn a_block_after_a_list_that_ends_in_a_block_quote_keeps_a_tight_list_tight() {
    use Block::{Footnote, List, Paragraph, Quote, Separator};
    for source in [
        "- - > a\n    >\n  b\n",
        "- - > a\n    >\n  b\n- q\n",
        "- - - > a\n      >\n  b\n",
        "- - > - a\n    >\n  b\n",
        "- - > > a\n    >\n  b\n",
        "- - a\n  - > b\n    >\n  c\n",
        "- [^1]: > a\n      >\n  b\n",
        "- - [^1]: > a\n        >\n  b\n",
        "- - > a\n    >\n  | a |\n  | --- |\n",
        "- - > a\n    >\n  [x]: y\n",
        "1. - > a\n     >\n   b\n",
        "> - - > a\n>     >\n>   b\n",
        // In a loose list, an item that does not record spread is written the same after a
        // footnote definition, which needs no blank line otherwise.
        "- [^1]: > a\n      >\n  b\n\n- q\n",
    ] {
        let parsed = Document::parse(source, &ParseOptions::default()).unwrap();
        let document = normalize_and_commit(edit(parsed.clone()));
        assert_eq!(rendered(&document), rendered(&parsed), "{:?}", source);
        assert!(unchanged_by_normalize(&parsed), "{:?}", source);
        assert_eq!(reads_back(parsed), source);
    }
    // In a loose list, a blank line comes after the nested list, as after any there, so the item
    // reads back spread, which normalizing records.
    let source = "- - > a\n    >\n  b\n\n- q\n";
    let parsed = Document::parse(source, &ParseOptions::default()).unwrap();
    assert!(!unchanged_by_normalize(&parsed));
    assert_eq!(reads_back(parsed), "- - > a\n\n  b\n\n- q\n");
    // A heading of one line is written ATX, which is not continued, so nothing is written between
    // them, as is one with a line ending in text, written `&#xA;` (#609), and one with a soft break
    // setext after the line of `>`.
    for (source, expected) in [
        ("- - > a\n    >\n  b\n  -\n", "- - > a\n  ## b\n"),
        ("- - > a\n  # x&#10;y\n- q\n", "- - > a\n  # x&#xA;y\n- q\n"),
        (
            "- - > a\n    >\n  x\n  y\n  =\n- q\n",
            "- - > a\n    >\n  x\n  y\n  =\n- q\n",
        ),
    ] {
        let document = normalize_and_commit(edit(
            Document::parse(source, &ParseOptions::default()).unwrap(),
        ));
        assert!(tight_of_first_list(&document), "{:?}", source);
        assert_eq!(reads_back(document), expected);
    }
    // The same for a tree an edit gives.
    let p = |value: &str| Paragraph(vec![EventKind::Text(Text::from(value.to_owned()))]);
    let tight = |blocks: Vec<Block>| List(None, true, vec![(false, blocks)]);
    for (left, before) in [
        (tight(vec![Quote(vec![p("a")])]), "- > a\n    >"),
        (
            tight(vec![tight(vec![Quote(vec![tight(vec![p("a")])])])]),
            "- - > - a\n      >",
        ),
        (Footnote(vec![Quote(vec![p("a")])]), "[^1]: > a\n      >"),
        (
            List(
                None,
                true,
                vec![(false, vec![p("a")]), (false, vec![Quote(vec![p("x")])])],
            ),
            "- a\n  - > x\n    >",
        ),
    ] {
        let document = build_list(&tight_before_q(vec![left, Separator, p("b")]));
        assert!(normalized_but_separators(&document), "{}", before);
        assert_eq!(reads_back(document), format!("- {before}\n  b\n- q\n"));
    }
}

#[test]
fn a_link_reference_definition_ending_a_block_in_a_tight_item_is_continued_like_a_paragraph() {
    use Block::{Footnote, Leaf, List, Paragraph, Quote, Separator};
    let text = |value: &str| EventKind::Text(Text::from(value.to_owned()));
    let p = |value: &str| Paragraph(vec![text(value)]);
    let tight = |blocks: Vec<Block>| List(None, true, vec![(false, blocks)]);
    let definition = || {
        Leaf(EventKind::Definition {
            label: Text::from("d".to_owned()),
            destination: Text::from("u".to_owned()),
            title: None,
        })
    };
    // A line after a link reference definition continues it lazily like a paragraph: as its title, `- - [d]: u\n  "t"` reads back with the paragraph gone, and as a paragraph in the nested item, `- - [d]: u\n  p` moves `p` into it. So a paragraph after a list or footnote definition ending in a definition makes the list loose, and one after a block quote ending in a definition is written after a line of `>`.
    for (block, expected) in [
        (
            tight(vec![tight(vec![definition()]), Separator, p("p")]),
            "- - [d]: u\n\n  p\n",
        ),
        (
            tight(vec![tight(vec![definition()]), Separator, p("\"t\"")]),
            "- - [d]: u\n\n  \"t\"\n",
        ),
        (
            tight(vec![Footnote(vec![definition()]), Separator, p("p")]),
            "- [^1]: [d]: u\n\n  p\n",
        ),
        (
            tight(vec![
                Quote(vec![tight(vec![definition()])]),
                Separator,
                p("p"),
            ]),
            "- > - [d]: u\n  >\n  p\n",
        ),
        (
            tight(vec![Quote(vec![definition()]), Separator, p("p")]),
            "- > [d]: u\n  >\n  p\n",
        ),
        (
            tight(vec![Quote(vec![definition()]), Separator, p("\"t\"")]),
            "- > [d]: u\n  >\n  \"t\"\n",
        ),
    ] {
        assert_eq!(reads_back(build_list(&block)), expected);
    }
    for source in ["- > [d]: u\n  >\n  p\n", "- - [d]: u\n\n  p\n"] {
        let document = Document::parse(source, &ParseOptions::default()).unwrap();
        assert!(unchanged_by_normalize(&document), "{:?}", source);
        assert_eq!(reads_back(document), source);
    }
}

/// The blocks before a block in a tight item for the tests of #168, each with how it is written there.
fn blocks_before() -> Vec<(Block, &'static str)> {
    use Block::{Footnote, List, Paragraph};
    let p = || Paragraph(vec![EventKind::Text(Text::from("a".to_owned()))]);
    let tight = |blocks: Vec<Block>| List(None, true, vec![(false, blocks)]);
    vec![
        (p(), "a"),
        (tight(vec![p()]), "- a"),
        (tight(vec![definition_block()]), "- [d]: u"),
        (Footnote(vec![p()]), "[^1]: a"),
    ]
}

/// Block quotes that end in a list or footnote definition that ends in a paragraph, each with how it
/// is written in an item. A line of `>` alone after one ends that paragraph, and is a blank line in
/// the list or definition, which makes no list outside the quote loose (#421).
fn quotes_ending_in_paragraphs() -> Vec<(Block, &'static str)> {
    use Block::{Footnote, List, Paragraph, Quote};
    let p = || Paragraph(vec![EventKind::Text(Text::from("a".to_owned()))]);
    let tight = |blocks: Vec<Block>| List(None, true, vec![(false, blocks)]);
    vec![
        (Quote(vec![tight(vec![p()])]), "> - a"),
        (Quote(vec![Footnote(vec![p()])]), "> [^1]: a"),
    ]
}

fn definition_block() -> Block {
    Block::Leaf(EventKind::Definition {
        label: Text::from("d".to_owned()),
        destination: Text::from("u".to_owned()),
        title: None,
    })
}

/// A tight list of an item of `blocks` and an item `q`.
fn tight_before_q(blocks: Vec<Block>) -> Block {
    let q = Block::Paragraph(vec![EventKind::Text(Text::from("q".to_owned()))]);
    Block::List(None, true, vec![(false, blocks), (false, vec![q])])
}

#[test]
fn tables_definitions_and_setext_headings_that_need_a_blank_line_in_a_tight_item_make_the_list_loose(
) {
    use Block::{Heading, Leaf, Paragraph, Quote, Separator, Table};
    let text = |value: &str| EventKind::Text(Text::from(value.to_owned()));
    // Only a setext heading can hold a line ending.
    let setext_only = || {
        Heading(vec![
            text("x"),
            EventKind::SoftBreak(Text::Literal("\n")),
            text("y"),
        ])
    };
    let gfm = ParseOptions::gfm();
    // A definition or setext heading cannot interrupt a paragraph, and after a nested list or footnote definition that ends in one, through a block quote around it, a table, definition or setext heading would continue it lazily, as a paragraph would (#154). Without a blank line, which makes the item read back spread, each would read back as part of that paragraph, so the serializer writes one, and normalizing makes the list loose, as it does for a paragraph there, whatever the serializer's options (#168). The rule leads each item, so that one of only a footnote definition and a definition renders the same once read back.
    let afters = || {
        vec![
            (
                Leaf(EventKind::Definition {
                    label: Text::from("e".to_owned()),
                    destination: Text::from("u".to_owned()),
                    title: None,
                }),
                "[e]: u",
            ),
            (setext_only(), "x\n  y\n  ="),
            (Table, "| x |\n  | --- |"),
        ]
    };
    for (left, (_, before)) in blocks_before().into_iter().enumerate() {
        // A table interrupts a paragraph.
        for (right, (_, after)) in afters().into_iter().enumerate() {
            if left == 0 && right == 2 {
                continue;
            }
            let block = || {
                let left = blocks_before().swap_remove(left).0;
                let right = afters().swap_remove(right).0;
                tight_before_q(vec![Leaf(EventKind::Rule), left, Separator, right])
            };
            assert!(
                !unchanged_by_normalize(&build_list(&block())),
                "{} {}",
                before,
                after
            );
            let document = normalize_and_commit(edit(build_list(&block())));
            assert!(!tight_of_first_list(&document));
            assert_eq!(
                reads_back_with(document, &gfm, &base_markdown::MarkdownOptions::default()),
                format!("- ***\n\n  {}\n\n  {}\n\n- q\n", before, after)
            );
        }
    }
    // These can be written on the next line, so the list stays tight: a block after a list that ends in a heading, which no line continues (#157), a table after a paragraph, which it interrupts, and blocks after a block quote that ends in a paragraph, after a line of `>`, or after a definition.
    let h = || Heading(vec![text("h")]);
    for (blocks, expected) in [
        (
            vec![tight_list_of(h()), Separator, Paragraph(vec![text("b")])],
            "- - # h\n  b\n- q\n",
        ),
        (
            vec![tight_list_of(h()), Table],
            "- - # h\n  | x |\n  | --- |\n- q\n",
        ),
        (
            vec![tight_list_of(h()), definition_block()],
            "- - # h\n  [d]: u\n- q\n",
        ),
        (
            vec![Paragraph(vec![text("a")]), Table],
            "- a\n  | x |\n  | --- |\n- q\n",
        ),
        (
            vec![Quote(vec![Paragraph(vec![text("a")])]), Table],
            "- > a\n  >\n  | x |\n  | --- |\n- q\n",
        ),
        (
            vec![Quote(vec![Paragraph(vec![text("a")])]), setext_only()],
            "- > a\n  >\n  x\n  y\n  =\n- q\n",
        ),
        (
            vec![definition_block(), setext_only()],
            "- [d]: u\n  x\n  y\n  =\n- q\n",
        ),
    ] {
        let document = build_list(&tight_before_q(blocks));
        assert!(normalized_but_separators(&document), "{:?}", expected);
        assert!(tight_of_first_list(&document));
        assert_eq!(
            reads_back_with(document, &gfm, &base_markdown::MarkdownOptions::default()),
            expected
        );
    }
    // After a block quote that ends in a list or footnote definition, they are written after a
    // line of `>` too (#421).
    for (left, (_, before)) in quotes_ending_in_paragraphs().into_iter().enumerate() {
        for (right, (_, after)) in afters().into_iter().enumerate() {
            let document = build_list(&tight_before_q(vec![
                quotes_ending_in_paragraphs().swap_remove(left).0,
                Separator,
                afters().swap_remove(right).0,
            ]));
            assert!(unchanged_by_normalize(&document), "{} {}", before, after);
            assert!(tight_of_first_list(&document));
            assert_eq!(
                reads_back_with(document, &gfm, &base_markdown::MarkdownOptions::default()),
                format!("- {}\n  >\n  {}\n- q\n", before, after)
            );
        }
    }
    let source = "- a\n  - # h\n  b\n- c\n";
    let document = Document::parse(source, &ParseOptions::default()).unwrap();
    assert!(unchanged_by_normalize(&document));
    assert_eq!(reads_back(document), source);
}

/// An HTML block of kind 7 cannot interrupt a paragraph, so after a nested list or footnote
/// definition that ends in one, it would continue it lazily and read back as inline HTML in it,
/// as cmark reads it (#420). The serializer writes a blank line before it, and normalizing makes
/// the list loose, as for a paragraph there. After a block quote that ends in a paragraph it is
/// written after a line of `>`, and after a list that ends in a heading on the next line, so the
/// list stays tight.
#[test]
fn complete_html_that_would_continue_a_paragraph_lazily_makes_a_tight_list_loose() {
    use Block::{Heading, Leaf, Paragraph, Quote, Separator};
    let html = || {
        Leaf(EventKind::Html {
            value: Text::from("<x>".to_owned()),
            block: true,
        })
    };
    for (left, (_, before)) in blocks_before().into_iter().enumerate() {
        let block = || {
            let left = blocks_before().swap_remove(left).0;
            tight_before_q(vec![Leaf(EventKind::Rule), left, Separator, html()])
        };
        assert!(!unchanged_by_normalize(&build_list(&block())), "{}", before);
        let document = normalize_and_commit(edit(build_list(&block())));
        assert!(!tight_of_first_list(&document), "{}", before);
        assert_eq!(
            reads_back(document),
            format!("- ***\n\n  {}\n\n  <x>\n\n- q\n", before)
        );
    }
    let text = |value: &str| EventKind::Text(Text::from(value.to_owned()));
    for (blocks, expected) in [
        (
            vec![Quote(vec![Paragraph(vec![text("a")])]), Separator, html()],
            "- > a\n  >\n  <x>\n- q\n",
        ),
        (
            vec![tight_list_of(Heading(vec![text("h")])), Separator, html()],
            "- - # h\n  <x>\n- q\n",
        ),
    ] {
        let document = build_list(&tight_before_q(blocks));
        assert!(unchanged_by_normalize(&document), "{:?}", expected);
        assert_eq!(reads_back(document), expected);
    }
}

fn tight_list_of(block: Block) -> Block {
    Block::List(None, true, vec![(false, vec![block])])
}

#[test]
fn a_heading_is_written_atx_where_a_setext_heading_would_need_a_blank_line_in_a_tight_item() {
    use Block::{Heading, Paragraph, Quote, Separator};
    let x = || EventKind::Text(Text::from("x\ny".to_owned()));
    let soft = || {
        vec![
            EventKind::Text(Text::from("x".to_owned())),
            EventKind::SoftBreak(Text::Literal("\n")),
            EventKind::Text(Text::from("y".to_owned())),
        ]
    };
    // A setext heading after a block it would continue needs a blank line, which would make the list read back loose and the output change on the next write (#184). An ATX heading interrupts a paragraph and ends the containers around it, and holds a line ending in text written as `&#xA;` (#609), so a heading with one is written ATX, and the list stays tight. A heading with a soft break is written setext, which after a line of `>` here needs no blank line.
    for (left, (_, before)) in blocks_before().into_iter().enumerate() {
        let block = || {
            tight_before_q(vec![
                blocks_before().swap_remove(left).0,
                Separator,
                Heading(vec![x()]),
            ])
        };
        let document = build_list(&block());
        assert!(normalized_but_separators(&document), "{}", before);
        assert_eq!(
            reads_back_with(
                document,
                &ParseOptions::gfm(),
                &base_markdown::MarkdownOptions::default()
            ),
            format!("- {}\n  # x&#xA;y\n- q\n", before)
        );
    }
    let document = build_list(&tight_before_q(vec![
        Quote(vec![Paragraph(vec![EventKind::Text(Text::from(
            "a".to_owned(),
        ))])]),
        Heading(soft()),
    ]));
    assert_eq!(reads_back(document), "- > a\n  >\n  x\n  y\n  =\n- q\n");
    // So does one after a block quote that ends in a list or footnote definition (#421).
    for (quote, before) in quotes_ending_in_paragraphs() {
        let document = build_list(&tight_before_q(vec![quote, Separator, Heading(soft())]));
        assert!(unchanged_by_normalize(&document), "{}", before);
        assert_eq!(
            reads_back(document),
            format!("- {}\n  >\n  x\n  y\n  =\n- q\n", before)
        );
    }
    // A line ending in inline HTML cannot be written as `&#xA;`, so such a heading stays setext, and normalizing makes the list loose.
    let document = build_list(&tight_before_q(vec![
        Paragraph(vec![EventKind::Text(Text::from("a".to_owned()))]),
        Heading(vec![
            x(),
            EventKind::Html {
                value: Text::from("<a\nb>".to_owned()),
                block: false,
            },
        ]),
    ]));
    assert_eq!(
        reads_back(document),
        "- a\n\n  x&#xA;y<a\n  b>\n  ==\n\n- q\n"
    );
    // A parsed ATX heading holds a line ending only from a character reference, which is written as `&#xA;` (#609), so it is not made setext, and the list stays tight. It was written setext after a blank line, which read back loose and was written differently the next time.
    for (source, expected) in [
        ("- a\n  # x&#10;y\n- q\n", "- a\n  # x&#xA;y\n- q\n"),
        ("- - a\n  # x&#10;y\n- q\n", "- - a\n  # x&#xA;y\n- q\n"),
        (
            "- a\n  # ![x&#10;y](u)\n- q\n",
            "- a\n  # ![x&#xA;y](u)\n- q\n",
        ),
    ] {
        let document = normalize_and_commit(edit(
            Document::parse(source, &ParseOptions::default()).unwrap(),
        ));
        assert!(tight_of_first_list(&document), "{:?}", source);
        assert_eq!(reads_back(document), expected);
    }
    // After a block quote, a line of `>` alone ends what a setext heading would continue, so it is
    // written there, and the list stays tight, also where the quote ends in a list (#421).
    for (source, expected) in [
        (
            "- > a\n  >\n  x\n  y\n  =\n- q\n",
            "- > a\n  >\n  x\n  y\n  =\n- q\n",
        ),
        (
            "- > - a\n  >\n  x\n  y\n  =\n- q\n",
            "- > - a\n  >\n  x\n  y\n  =\n- q\n",
        ),
        ("- > a\n  # x&#10;y\n- q\n", "- > a\n  # x&#xA;y\n- q\n"),
    ] {
        let document = normalize_and_commit(edit(
            Document::parse(source, &ParseOptions::default()).unwrap(),
        ));
        assert!(tight_of_first_list(&document), "{:?}", source);
        assert_eq!(reads_back(document), expected);
    }
    let document = Document::parse("# x&#10;y\n", &ParseOptions::default()).unwrap();
    assert_eq!(reads_back(document), "# x&#xA;y\n");
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn loosening_lists_for_the_blocks_of_tight_items_is_linear() {
    use Block::{List, Paragraph, Quote, Separator};
    let text = || EventKind::Text(Text::from("a".to_owned()));
    let tight = |items: Vec<(bool, Vec<Block>)>| List(None, true, items);
    // An item of many paragraphs of a few children each, and a paragraph after many block quotes that end in a paragraph through block quotes in them. Serializing these is slow next to normalizing them, so normalizing is timed alone too.
    let paragraphs = |size: usize| {
        let blocks = (0..size)
            .flat_map(|_| {
                [
                    Paragraph(vec![text(), EventKind::HardBreak, text()]),
                    Separator,
                ]
            })
            .collect();
        build_list(&tight(vec![(false, blocks)]))
    };
    assert_normalize_only_linear(
        "paragraphs in a row in a tight item",
        1 << 8,
        paragraphs,
        |_, _| {},
    );
    assert_normalize_linear("serializing paragraphs in a row", 1 << 6, paragraphs);
    let quotes = |size: usize| {
        let blocks = (0..size)
            .flat_map(|_| {
                [
                    Quote(vec![Quote(vec![Paragraph(vec![text()])])]),
                    Separator,
                    Paragraph(vec![text()]),
                    Separator,
                ]
            })
            .collect();
        build_list(&tight(vec![(false, blocks)]))
    };
    assert_normalize_only_linear(
        "block quotes and paragraphs in a tight item",
        1 << 8,
        quotes,
        |_, _| {},
    );
    // Each paragraph after a block quote is written after a line of `>`, and each pair of block quotes in a row in a spread item of a loose list is checked for a blank line, which is linear only if each join looks at a bounded number of blocks.
    assert_normalize_linear("serializing block quotes and paragraphs", 1 << 8, quotes);
    assert_normalize_linear(
        "serializing block quotes in a row in a loose list",
        1 << 8,
        |size| {
            let blocks = (0..size)
                .flat_map(|_| [Quote(vec![Paragraph(vec![text()])]), Separator])
                .collect();
            build_list(&List(
                None,
                false,
                vec![(true, blocks), (false, vec![Paragraph(vec![text()])])],
            ))
        },
    );
    // Each heading with a line ending in its text after a paragraph is written ATX, which is linear only if each looks at the block before it alone.
    assert_linear(
        "serializing headings with line endings after paragraphs in a tight item",
        1 << 8,
        |size| {
            let blocks = (0..size)
                .flat_map(|_| {
                    [
                        Paragraph(vec![text()]),
                        Block::Heading(vec![EventKind::Text(Text::from("a\nb".to_owned()))]),
                    ]
                })
                .collect();
            // The session is opened and committed outside the timed parts, as the tree is built.
            let mut editor = build_list(&tight(vec![(false, blocks)])).session();
            let normalizing = timed(|| editor.normalize());
            let document = commit_unchanged(editor);
            normalizing
                + timed(|| {
                    assert!(unchanged_by_normalize(&document));
                    base_markdown::to_markdown(&document).unwrap();
                })
        },
    );
    // A tight list of many items, of which only the last needs it to be loose.
    assert_normalize_only_linear(
        "a tight list made loose by its last item",
        1 << 8,
        |size| {
            let mut items: Vec<(bool, Vec<Block>)> = (0..size)
                .map(|_| (false, vec![Paragraph(vec![text()])]))
                .collect();
            items.push((false, vec![Quote(vec![]), Separator, Quote(vec![])]));
            build_list(&tight(items))
        },
        |_, _| {},
    );
}

fn code_block(value: &str) -> EventKind<'static> {
    EventKind::CodeBlock {
        value: Text::from(value.to_owned()),
        info: None,
        fence: None,
        unclosed: false,
    }
}

fn code_block_value<S: AsRef<str>>(document: &Document<S>, id: NodeId) -> String {
    let EventKind::CodeBlock { value, .. } = &document.node(id).unwrap().kind else {
        unreachable!("the node is a code block");
    };
    value.resolve(document.source()).unwrap().to_owned()
}

#[test]
fn canonical_ignores_a_missing_final_line_ending_only_on_the_last_node() {
    let parse = ParseOptions::default();
    // The tree is built by edits in a session, and rebuilt by `as_built`, as the commit would
    // normalize it.
    let build = |value: &str, after: bool| {
        let mut editor = Document::parse(String::new(), &parse)
            .unwrap()
            .edit(MarkdownOptions::default());
        let root = editor.view().root();
        editor.append_child(root, code_block(value)).unwrap();
        if after {
            let paragraph = editor
                .append_child(root, EventKind::Start(Tag::Paragraph))
                .unwrap();
            editor
                .append_child(paragraph, EventKind::Text(Text::Literal("x")))
                .unwrap();
        }
        canonical(&as_built(editor.view()))
    };
    assert_eq!(build("a", false), build("a\n", false));
    assert_ne!(build("a", true), build("a\n", true));
}

#[test]
fn code_block_values_get_the_line_endings_the_parser_stores() {
    let parse = ParseOptions::default();
    let options = base_markdown::MarkdownOptions::default();
    // The value, then what it normalizes to before another block, and as the last node of the document. A closed fence stores its last line with a line ending.
    let values = [
        ("a", "a\n", "a"),
        ("\na", "\na\n", "\na"),
        (" ", " \n", " "),
        ("```", "```\n", "```"),
        ("a\nb", "a\nb\n", "a\nb"),
        // An empty value is written as a fence with no lines, and one blank line as a fence with one.
        ("", "", ""),
        ("\n", "\n", "\n"),
        ("a\n", "a\n", "a\n"),
    ];
    for (value, before, last) in values {
        {
            // The trees are built by edits in a session, and rebuilt by `as_built`, as the
            // commit would normalize them; their nodes are numbered in the order they were
            // appended.
            let mut editor = Document::parse(String::new(), &parse)
                .unwrap()
                .edit(MarkdownOptions::default());
            let root = editor.view().root();
            let code = editor.append_child(root, code_block(value)).unwrap();
            editor
                .append_child(root, EventKind::Start(Tag::Paragraph))
                .unwrap();
            let at_end = as_built(editor.view());
            let paragraph = editor.view().children(root).nth(1).unwrap();
            editor
                .append_child(paragraph, EventKind::Text(Text::Literal("x")))
                .unwrap();
            let document = as_built(editor.view());
            assert_eq!(
                normalized_but_separators(&document),
                value == before,
                "{value:?}"
            );
            reads_back_with(document.clone(), &parse, &options);
            let document = normalize_and_commit(edit(document));
            assert_eq!(code_block_value(&document, code), before, "{value:?}");

            // The paragraph is empty, so normalizing removes it, and the block is then the last node.
            let document = normalize_and_commit(edit(at_end));
            assert_eq!(code_block_value(&document, code), last, "{value:?} last");
            assert!(unchanged_by_normalize(&document));
        }
    }
    // The parser stores every line ending as LF, and NUL as U+FFFD, so a value with a CR or NUL is rejected rather than rewritten (#257).
    for value in ["\r", "\r\n", "a\rb\n", "a\0\n"] {
        let mut editor = Document::parse(String::new(), &parse)
            .unwrap()
            .edit(MarkdownOptions::default());
        let root = editor.view().root();
        assert!(
            matches!(
                editor.append_child(root, code_block(value)),
                Err(StreamError::InvalidValue)
            ),
            "{:?}",
            value
        );
    }
}

#[test]
fn code_blocks_that_end_a_parsed_document_keep_their_values() {
    let parse = ParseOptions::default();
    // An unclosed fence or indented code at the end of the source stores its last line without a line ending.
    for source in [
        "```\na",
        "    a",
        "- ```\n  a",
        "> - ```\n>   a",
        "[^a]: x\n\n        b",
        "```\r\na\r\n```\r\n\r\n    b\r\n",
        "```\n```",
        "```\n\n```",
        "```",
    ] {
        let document = Document::parse(source, &parse).unwrap();
        let normalized = normalize_and_commit(edit(document.clone()));
        assert!(unchanged_by_normalize(&normalized));
        for id in document.descendants(document.root()) {
            if let EventKind::CodeBlock { .. } = document.node(id).unwrap().kind {
                assert_eq!(
                    code_block_value(&normalized, id),
                    code_block_value(&document, id),
                    "{source:?}"
                );
            }
        }
    }
    // Only the last node of the document keeps a value without a final line ending: a block before it, nested too, gets one.
    let document = Document::parse("- ```\n  a", &ParseOptions::default()).unwrap();
    let root = document.root();
    let list = document.children(root).next().unwrap();
    let code = document.descendants(list).last().unwrap();
    let document = normalize_and_commit(edit(document));
    assert_eq!(code_block_value(&document, code), "a");
    // The block is appended in a session, in which normalizing meets it.
    let mut editor = edit(document);
    editor.append_child(root, code_block("c")).unwrap();
    assert!(!normalize_unchanged(&mut editor));
    let document = commit_unchanged(editor);
    assert_eq!(code_block_value(&document, code), "a\n");
}

fn unclosed<T: Read + ?Sized>(document: &T, id: NodeId) -> bool {
    matches!(
        document.node(id).unwrap().kind,
        EventKind::CodeBlock { unclosed: true, .. }
    )
}

/// An unclosed fence runs to the end of its container, so the parser gives no block or separator
/// after one, and the renderer ends it with a line ending in place of the separator after a closed
/// one. Where an edit puts a block after one, normalizing closes it, as the writer writes it, so it
/// renders as it reads back, without a blank line more before the block (#478).
#[test]
fn an_unclosed_fence_with_a_block_after_it_is_closed() {
    let parse = ParseOptions::default();
    // The source, and how deep the container of its code is.
    for (source, depth) in [
        ("```\nx", 0),
        ("```\nx\n", 0),
        ("```", 0),
        ("~~~\nx", 0),
        ("- ```\n  x", 2),
        ("> ```\n> x", 1),
        ("[^1]: ```\n    x", 1),
    ] {
        let document = Document::parse(source, &parse).unwrap();
        let mut parent = document.root();
        for _ in 0..depth {
            parent = document.children(parent).next().unwrap();
        }
        let code = document.children(parent).next().unwrap();
        assert!(unclosed(&document, code), "{:?}", source);
        // The block is appended in a session, in which normalizing meets it; `reads_back`
        // normalizes the normalized tree again.
        let mut editor = edit(document);
        let paragraph = editor
            .append_child(parent, EventKind::Start(Tag::Paragraph))
            .unwrap();
        editor
            .append_child(paragraph, EventKind::Text(Text::Literal("z")))
            .unwrap();
        assert!(!normalize_unchanged(&mut editor), "{:?}", source);
        let normalized = editor.view();
        assert!(!unclosed(&normalized, code), "{:?}", source);
        assert!(
            !rendered(&normalized).contains("</pre>\n\n"),
            "{:?}",
            source
        );
        reads_back(commit_unchanged(editor));
    }
    // A separator after it is as foreign to the parser: here the fence is moved out of its item
    // before the separator after the list, and the block after that is detached.
    let document = Document::parse("- ```\n  x\n\nb\n", &parse).unwrap();
    let root = document.root();
    let children: Vec<NodeId> = document.children(root).collect();
    let code = document.descendants(children[0]).last().unwrap();
    let mut editor = edit(document);
    editor.attach(root, code, Some(children[1])).unwrap();
    editor.detach(children[2]).unwrap();
    let document = normalize_and_commit(editor);
    assert!(!unclosed(&document, code));
    assert!(unchanged_by_normalize(&document));
    assert_eq!(reads_back(document), "-\n\n```\nx\n\n```\n");
    // Where the parser leaves one unclosed, nothing follows it in its container, and it stays so.
    for source in [
        "```\nx",
        "- ```\n  x\n- b\n",
        "> ```\n> x\n\nz\n",
        "```\n\n",
    ] {
        let document = Document::parse(source, &parse).unwrap();
        assert!(unchanged_by_normalize(&document), "{:?}", source);
        let code = document
            .descendants(document.root())
            .find(|&id| unclosed(&document, id))
            .unwrap();
        let normalized = normalize_and_commit(edit(document.clone()));
        assert!(unclosed(&normalized, code), "{:?}", source);
    }
}

fn html_block(value: &'static str) -> Result<Event<'static>, StreamError> {
    event(
        EventKind::Html {
            value: Text::Literal(value),
            block: true,
        },
        0..0,
    )
}

#[test]
fn removes_html_that_cannot_be_written() {
    // Inline HTML without a value writes nothing, so it is removed and what was on either side meets: text joins, attention merges, and attention or a paragraph left empty is removed.
    assert_eq!(
        normalizes_to(build(vec![
            html(""),
            text("a"),
            html(""),
            text("b"),
            html("")
        ])),
        r#"paragraph("ab")"#
    );
    assert_eq!(
        normalizes_to(build(concat([
            emphasis(vec![text("a")]),
            vec![html("")],
            emphasis(vec![text("b")]),
            strong(vec![html("")]),
        ]))),
        r#"paragraph(emphasis("ab"))"#
    );
    assert_eq!(
        normalizes_to(build_blocks(concat([
            paragraph(vec![text("a")]),
            vec![separator()],
            paragraph(vec![html("")]),
            vec![separator()],
            heading(vec![html("")]),
        ]))),
        r#"paragraph("a") separator heading()"#
    );
    // A reference after inline HTML without a value is the first thing written in its paragraph, so it is escaped as one, and does not read back as a definition (#146).
    // The edits are made in a session, in which normalizing meets them; `reads_back` normalizes
    // the normalized tree again.
    let document =
        Document::parse("[r]\n\n[r]: /u\n".to_owned(), &ParseOptions::default()).unwrap();
    let first = document.children(document.root()).next().unwrap();
    let reference = document.children(first).next();
    let mut editor = edit(document);
    let empty = editor
        .append_child(
            first,
            EventKind::Html {
                value: Text::Literal(""),
                block: false,
            },
        )
        .unwrap();
    editor.attach(first, empty, reference).unwrap();
    editor
        .append_child(first, EventKind::Text(Text::Literal(": /u")))
        .unwrap();
    assert!(!normalize_unchanged(&mut editor));
    assert_eq!(
        reads_back(commit_unchanged(editor)),
        "[r]\\: /u\n\n[r]: /u\n"
    );
    // An HTML block is one HTML block construct, so one of only spaces, tabs and line endings, which would be written as blank lines, is rejected rather than removed (#257).
    for value in ["", "\n", " ", "\t", "\r\n", " \n\t\n", "x"] {
        let mut builder = AstBuilder::new();
        let events = concat([
            vec![start(Tag::Document {
                line_ending: None,
                frontmatter: None,
            })],
            vec![html_block(value)],
            vec![end(TagKind::Document)],
        ]);
        assert!(
            matches!(
                builder.consume(&mut events.into_iter(), usize::MAX),
                Err(StreamError::InvalidValue)
            ),
            "{:?}",
            value
        );
    }
    // HTML that can be written stays: an HTML block, and inline HTML with a value, which is one HTML construct (#193).
    let events = || {
        concat([
            vec![html_block("<div>"), separator(), html_block(" <b>")],
            vec![separator(), html_block("<!-- x -->")],
        ])
    };
    let blocks = || build_blocks(events());
    // Built with the options, which the builder records, as setting them would.
    let options = ParseOptions {
        html_block_blank_lines: false,
        ..ParseOptions::default()
    };
    let commonmark_blocks = build_blocks_with(events(), options);
    // Under `html_block_blank_lines`, as by default, a block of kind 6 or 7 continues over the
    // blank line before an HTML block of kind 6 or 7, so the parser never reads ` <b>` apart
    // from `<div>` before it: the tree is normalized, as normalizing converts nothing, but has no
    // spelling.
    let document = blocks();
    assert!(unchanged_by_normalize(&document));
    assert_eq!(
        to_markdown(&document).unwrap_err().rule_id,
        "unwritable-node"
    );
    for document in [
        commonmark_blocks,
        build(vec![
            text("a"),
            html("<b>"),
            text("b"),
            html("<c\nd>"),
            text("c"),
        ]),
        build(vec![text("a"), html("<b>")]),
    ] {
        assert!(unchanged_by_normalize(&document));
    }
}

#[test]
fn removes_lists_without_items() {
    use Block::{List, Paragraph, Quote, Separator};
    let text = |value: &str| EventKind::Text(Text::from(value.to_owned()));
    let p = |value: &str| Paragraph(vec![text(value)]);
    let tight = |items: Vec<Vec<Block>>| {
        List(
            None,
            true,
            items.into_iter().map(|blocks| (false, blocks)).collect(),
        )
    };
    let empty = || List(None, true, vec![]);
    // A list without items is written as nothing, or as a lone `-` in an item, so it is removed, and the rules for what that leaves apply in turn: `- p\n  -` read back as a heading (#149).
    for (block, expected) in [
        (empty(), ""),
        (Quote(vec![empty()]), ">\n"),
        (
            Quote(vec![p("a"), Separator, empty(), Separator, p("b")]),
            "> a\n>\n> b\n",
        ),
        (tight(vec![vec![empty()]]), "-\n"),
        (
            tight(vec![vec![p("p"), tight(vec![vec![empty()]])]]),
            "- p\n",
        ),
        (
            tight(vec![vec![p("p"), tight(vec![vec![empty()], vec![p("a")]])]]),
            "- p\n  - a\n",
        ),
        (
            tight(vec![vec![
                p("p"),
                tight(vec![vec![p("q"), tight(vec![vec![empty()]])]]),
            ]]),
            "- p\n  - q\n",
        ),
        (tight(vec![vec![p("p"), Separator, empty()]]), "- p\n"),
        // Blocks that meet where it was and can be written apart only with a blank line make the list loose.
        (tight(vec![vec![p("a"), empty(), p("b")]]), "- a\n\n  b\n"),
        (
            tight(vec![vec![
                Quote(vec![p("a")]),
                empty(),
                Quote(vec![p("b")]),
            ]]),
            "- > a\n\n  > b\n",
        ),
        // A loose list whose only item is left with one block is made tight.
        (
            List(None, false, vec![(true, vec![p("a"), Separator, empty()])]),
            "- a\n",
        ),
        (
            List(None, false, vec![(true, vec![empty(), Separator, p("a")])]),
            "- a\n",
        ),
    ] {
        let document = build_list(&block);
        assert!(!unchanged_by_normalize(&document), "{:?}", expected);
        assert_eq!(reads_back(document), expected);
    }
    // A detached list without items is left as it is, not removed: it is detached and normalized
    // in a session, whose view shows it until the commit frees it.
    let document = build_list(&tight(vec![vec![p("p")]]));
    let root = document.root();
    let mut editor = edit(document);
    let detached = editor
        .append_child(
            root,
            EventKind::Start(Tag::List {
                start: None,
                tight: true,
            }),
        )
        .unwrap();
    editor.detach(detached).unwrap();
    editor.normalize();
    assert!(normalize_unchanged(&mut editor));
    assert!(editor
        .view()
        .node(detached)
        .unwrap()
        .first_child()
        .is_none());
}

/// The tree of `block` with what normalizing removes as unwritable taken out by hand: inline HTML without a value, and lists without items.
fn without_unwritable(block: &Block) -> Option<Block> {
    let blocks = |blocks: &[Block]| blocks.iter().filter_map(without_unwritable).collect();
    Some(match block {
        Block::Task(phrasing) => Block::Task(phrasing.clone()),
        Block::Paragraph(phrasing) => Block::Paragraph(
            phrasing
                .iter()
                .filter(|kind| {
                    !matches!(kind, EventKind::Html { value, .. } if value.resolve("").unwrap().is_empty())
                })
                .cloned()
                .collect(),
        ),
        Block::List(_, _, items) if items.is_empty() => return None,
        Block::List(start, tight, items) => Block::List(
            *start,
            *tight,
            items
                .iter()
                .map(|(spread, children)| (*spread, blocks(children)))
                .collect(),
        ),
        Block::Quote(children) => Block::Quote(blocks(children)),
        Block::Footnote(children) => Block::Footnote(blocks(children)),
        Block::Heading(phrasing) => Block::Heading(phrasing.clone()),
        Block::Table => Block::Table,
        Block::Leaf(kind) => Block::Leaf(kind.clone()),
        Block::Code => Block::Code,
        Block::Separator => Block::Separator,
    })
}

fn random_flow(random: &mut Random, depth: u32) -> Vec<Block> {
    // Inline HTML is empty or one construct (#193), and an HTML block one block construct (#257).
    let html = |random: &mut Random, block: bool| EventKind::Html {
        value: Text::Literal(if block {
            ["<b>", "<div>", "<!-- x -->"][random.below(3) as usize]
        } else {
            ["", "", "<b>", "</b>", "<!---->", "<?x?>"][random.below(6) as usize]
        }),
        block,
    };
    (0..random.below(4))
        .map(|_| match random.below(if depth == 0 { 2 } else { 5 }) {
            0 => Block::Paragraph(
                (0..1 + random.below(3))
                    .map(|_| match random.below(3) {
                        0 => html(random, false),
                        _ => EventKind::Text(Text::from(
                            ["a", " ", "b"][random.below(3) as usize].to_owned(),
                        )),
                    })
                    .collect(),
            ),
            1 => Block::Leaf(html(random, true)),
            2 => Block::Quote(random_flow(random, depth - 1)),
            _ => {
                let tight = random.below(2) == 0;
                Block::List(
                    None,
                    tight,
                    (0..random.below(3))
                        .map(|_| (!tight, random_flow(random, depth - 1)))
                        .collect(),
                )
            }
        })
        .collect()
}

#[test]
fn removing_unwritable_html_and_lists_is_removing_them_by_hand() {
    // Normalizing a tree gives the same tree as normalizing it with the unwritable nodes taken out first, so one pass removes them and everything their removal leaves to remove. Serializing the tree before normalizing must not panic.
    let mut random = Random(0x6A09_E667_F3BC_C908);
    let mut removed = 0;
    for _ in 0..5_000 {
        let blocks = Block::Quote(random_flow(&mut random, 3));
        let document = build_list(&blocks);
        // Two HTML blocks of kind 6 or 7 in a row, which the parser never reads apart, have no
        // spelling.
        if let Err(error) = to_markdown(&document) {
            assert_eq!(error.rule_id, "unwritable-node");
        }
        let expected = build_list(&without_unwritable(&blocks).unwrap());
        let normal = unchanged_by_normalize(&document);
        let before = describe(&document, document.root());
        let document = normalize_and_commit(edit(document));
        let expected = normalize_and_commit(edit(expected));
        let once = describe(&document, document.root());
        assert!(unchanged_by_normalize(&document), "{}", before);
        assert_eq!(normal, once == before, "{before}");
        assert_eq!(once, describe(&expected, expected.root()), "{before}");
        removed += usize::from(once != describe(&build_list(&blocks), document.root()));
        let document = normalize_and_commit(edit(document));
        assert_eq!(describe(&document, document.root()), once);
    }
    assert!(removed > 1_000, "{}", removed);
}

#[test]
fn serializing_html_without_a_value_after_a_line_ending_does_not_panic() {
    // Inline HTML at the start of a line is checked for whether it would start an HTML block, which an empty value cannot.
    for value in ["", "<b>"] {
        let document = build(vec![text("a"), soft(), html(value), text("b")]);
        assert_eq!(to_markdown(&document).unwrap(), format!("a\n{value}b\n"));
    }
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn removing_unwritable_html_and_lists_is_linear() {
    // Each is removed with one separator in one pass over its parent's children, and inline HTML in the pass over its paragraph's.
    assert_linear("unwritable blocks", 1 << 10, |size| {
        let mut events = Vec::new();
        for _ in 0..size / 4 {
            events.extend(attention(
                Tag::List {
                    start: None,
                    tight: true,
                },
                TagKind::List,
                vec![],
            ));
            events.push(separator());
            events.extend(paragraph(vec![html(""), text("a"), html("")]));
        }
        // The session is opened and committed outside the timed parts, as the tree is built.
        let mut editor = edit(build_blocks(events));
        let normalizing = timed(|| editor.normalize());
        let document = commit_unchanged(editor);
        let elapsed = normalizing
            + timed(|| {
                assert!(unchanged_by_normalize(&document));
                to_markdown(&document).unwrap();
            });
        // The paragraphs left, with a separator between each two.
        assert_eq!(document.children(document.root()).count(), size / 2 - 1);
        elapsed
    });
}

/// The cells of a row, each with its text.
type Row = Vec<&'static str>;

/// A table of columns aligned as `alignments`, and of `groups`, each a head or body of rows of
/// cells, each with its text.
fn shaped_table(
    alignments: &[base_markdown::AlignKind],
    groups: Vec<(TagKind, Vec<Row>)>,
) -> Document<String> {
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

#[test]
fn shapes_tables_as_the_parser_does() {
    use base_markdown::AlignKind::{Center, Left, None as Plain, Right};
    use TagKind::{TableBody as Body, TableHead as Head};
    // A parsed table is shaped already, with its rows as written.
    let parsed = Document::parse(
        "| a | b |\n| :- | -: |\n| c |\n| d | e | f |\n|\n",
        &ParseOptions::gfm(),
    )
    .unwrap();
    assert!(unchanged_by_normalize(&parsed));
    for (alignments, table, expected) in [
        // Rows keep the cells they have, and one without a cell gets an empty one, which renders
        // as it did.
        (
            &[Left][..],
            vec![
                (Head, vec![vec!["a"]]),
                (Body, vec![vec!["b", "c"], vec![]]),
            ],
            "| a |\n| :--- |\n| b | c |\n|  |\n",
        ),
        // The head defines the columns: alignments after its last cell go, and its cells after
        // the last alignment get none.
        (
            &[Center, Plain, Right],
            vec![(Head, vec![vec!["a"]]), (Body, vec![vec!["c", "d"]])],
            "| a |\n| :---: |\n| c | d |\n",
        ),
        (
            &[Left],
            vec![(Head, vec![vec!["a", "b"]])],
            "| a | b |\n| :--- | --- |\n",
        ),
        (&[], vec![(Head, vec![vec!["a"]])], "| a |\n| --- |\n"),
        (
            &[],
            vec![(Head, vec![vec![]]), (Body, vec![vec!["a"]])],
            "|  |\n| --- |\n| a |\n",
        ),
        // A head of two rows keeps the first, and the second starts the body.
        (
            &[Plain],
            vec![(Head, vec![vec!["a"], vec!["b"]]), (Body, vec![vec!["c"]])],
            "| a |\n| --- |\n| b |\n| c |\n",
        ),
        // A body before the head, several bodies and empty parts: rows are taken in order.
        (
            &[Plain],
            vec![
                (Body, vec![vec!["a"]]),
                (Head, vec![]),
                (Head, vec![vec!["b"]]),
                (Body, vec![]),
                (Body, vec![vec!["c"]]),
            ],
            "| a |\n| --- |\n| b |\n| c |\n",
        ),
        // A head of two rows without a body, and two heads: a body is made for the rest.
        (
            &[Plain],
            vec![(Head, vec![vec!["a"], vec!["b"]])],
            "| a |\n| --- |\n| b |\n",
        ),
        (
            &[Plain],
            vec![(Head, vec![vec!["a"]]), (Head, vec![vec!["b"]])],
            "| a |\n| --- |\n| b |\n",
        ),
        // A body alone becomes the head.
        (&[Plain], vec![(Body, vec![vec!["a"]])], "| a |\n| --- |\n"),
        // A head without a body loses an empty body.
        (
            &[Plain],
            vec![(Head, vec![vec!["a"]]), (Body, vec![])],
            "| a |\n| --- |\n",
        ),
        // A table without a row cannot be written, so it is removed, and one whose rows hold no
        // cells gets a cell in each, which it renders with.
        (&[Plain], vec![], ""),
        (
            &[Plain],
            vec![(Head, vec![vec![]]), (Body, vec![vec![], vec![]])],
            "|  |\n| --- |\n|  |\n|  |\n",
        ),
    ] {
        let document = shaped_table(alignments, table);
        assert!(!unchanged_by_normalize(&document), "{:?}", expected);
        assert_eq!(reads_back(document), expected);
    }
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn shaping_tables_is_linear() {
    use base_markdown::AlignKind::None as Plain;
    assert_normalize_linear("unshaped tables", 1 << 10, |size| {
        let rows = (0..size).map(|index| vec!["a"; index % 3]).collect();
        shaped_table(&[Plain], vec![(TagKind::TableBody, rows)])
    });
}

/// A definition whose label would read as a footnote definition's is written as a continuation
/// line of the definition before it, with no blank line between them, so a loose list whose only
/// item holds them and nothing else is made tight, as it reads back (#281).
#[test]
fn a_caret_definition_continuing_another_counts_as_part_of_it_for_tightness() {
    let options = base_markdown::MarkdownOptions::default();
    // The list is loosened in a session, in which normalizing then meets it; `reads_back_with`
    // normalizes the normalized tree again.
    let loosened = |source: &str, parse: &ParseOptions| {
        let document = Document::parse(source.to_owned(), parse).unwrap();
        let list = document.children(document.root()).next().unwrap();
        let EventKind::Start(Tag::List { start, .. }) = document.node(list).unwrap().kind else {
            unreachable!("the first block is a list")
        };
        let mut editor = edit(document);
        editor
            .set_kind(
                list,
                EventKind::Start(Tag::List {
                    start,
                    tight: false,
                }),
            )
            .unwrap();
        editor
    };
    for (source, tight, written) in [
        (
            "- [a]: /u\n      [^b]: #\n",
            true,
            "- [a]: /u\n      [^b]: #\n",
        ),
        (
            "1. [a]: /u\n       [^b]: #\n",
            true,
            "1. [a]: /u\n       [^b]: #\n",
        ),
        (
            "- [a]: /u\n      [^b]: #\n      [^c]: #\n",
            true,
            "- [a]: /u\n      [^b]: #\n      [^c]: #\n",
        ),
        (
            "- [a]: /u\n      [^b]: #\n\n  p\n",
            false,
            "- [a]: /u\n      [^b]: #\n\n  p\n",
        ),
    ] {
        let mut editor = loosened(source, &ParseOptions::default());
        assert_eq!(normalize_unchanged(&mut editor), !tight, "{:?}", source);
        assert_eq!(tight_of_first_list(&editor.view()), tight, "{:?}", source);
        assert_eq!(
            reads_back_with(commit_unchanged(editor), &ParseOptions::default(), &options),
            written
        );
    }
    // Without footnotes, `[^b]` is an ordinary definition, written on a line of its own.
    let parse = ParseOptions {
        footnote: false,
        ..ParseOptions::default()
    };
    let mut editor = loosened("- [a]: /u\n  [^b]: #\n", &parse);
    assert!(!normalize_unchanged(&mut editor));
    assert_eq!(
        reads_back_with(commit_unchanged(editor), &parse, &options),
        "- [a]: /u\n  [^b]: #\n"
    );
}

/// The names of the children of `parent`, a separator as `Sep`.
fn child_names<T: Read + ?Sized>(document: &T, parent: NodeId) -> Vec<String> {
    document
        .children(parent)
        .map(|id| {
            let kind = format!("{:?}", document.node(id).unwrap().kind);
            if kind.starts_with("Separator") {
                return "Sep".to_owned();
            }
            let name = kind.trim_start_matches("Start(");
            name[..name
                .find(|c: char| !c.is_alphanumeric())
                .unwrap_or(name.len())]
                .to_owned()
        })
        .collect()
}

/// Every place before, between and after the blocks of a container gets as many separators as
/// the parser puts there, whatever an edit left: none before the first block (#231), one
/// between two blocks the parser parts (#149, #283), none between others or after the last
/// block of a container (#216), and at most one at the end of the document. The HTML then
/// gains or loses the line endings they render, and is what the written output reads back as.
#[test]
fn normalizing_gives_each_place_the_separators_the_parser_puts_there() {
    let line = || EventKind::Separator {
        value: Text::Literal("\n"),
        conditional: false,
    };
    let reads_back_as = |document: &Document<String>| {
        assert!(unchanged_by_normalize(document));
        let written = to_markdown(document).unwrap();
        let read = Document::parse(written.as_str(), &ParseOptions::default()).unwrap();
        assert_eq!(rendered(&read), rendered(document), "{written:?}");
        written
    };
    // Each edit is made in a session, whose view shows the tree as the edits left it, and in
    // which normalizing meets it.
    // #283: two separators after a detach become one.
    let document = Document::parse("- x\n\nb\n\nc\n".to_owned(), &ParseOptions::default()).unwrap();
    let root = document.root();
    let b = document.children(root).nth(2).unwrap();
    let mut editor = edit(document);
    editor.detach(b).unwrap();
    assert_eq!(
        child_names(&editor.view(), root),
        ["List", "Sep", "Sep", "Paragraph", "Sep"]
    );
    assert!(!normalize_unchanged(&mut editor));
    let document = commit_unchanged(editor);
    assert_eq!(
        child_names(&document, root),
        ["List", "Sep", "Paragraph", "Sep"]
    );
    assert_eq!(rendered(&document), "<ul>\n<li>x</li>\n</ul>\n<p>c</p>");
    assert_eq!(reads_back_as(&document), "- x\n\nc\n");
    // #149: code then a paragraph appended in a tight item get the separator between them. The
    // renderer starts the paragraph on a line of its own with or without it (#449), so the HTML
    // stays as it was.
    let document =
        Document::parse("- ```\n  x\n  ```\n".to_owned(), &ParseOptions::default()).unwrap();
    let item = document.descendants(document.root()).nth(2).unwrap();
    let mut editor = edit(document);
    let paragraph = editor
        .append_child(item, EventKind::Start(Tag::Paragraph))
        .unwrap();
    editor
        .append_child(paragraph, EventKind::Text(Text::Literal("b")))
        .unwrap();
    assert_eq!(
        rendered(&editor.view()),
        "<ul>\n<li>\n<pre><code>x\n</code></pre>\nb</li>\n</ul>"
    );
    assert!(!normalize_unchanged(&mut editor));
    let document = commit_unchanged(editor);
    assert_eq!(
        child_names(&document, item),
        ["CodeBlock", "Sep", "Paragraph"]
    );
    assert_eq!(
        rendered(&document),
        "<ul>\n<li>\n<pre><code>x\n</code></pre>\nb</li>\n</ul>"
    );
    assert_eq!(reads_back_as(&document), "- ```\n  x\n  ```\n  b\n");
    // #216: a separator appended at the end of an item goes.
    let document = Document::parse("- a\n- b\n".to_owned(), &ParseOptions::default()).unwrap();
    let item = document.descendants(document.root()).nth(2).unwrap();
    let mut editor = edit(document);
    editor.append_child(item, line()).unwrap();
    assert_eq!(
        rendered(&editor.view()),
        "<ul>\n<li>a\n</li>\n<li>b</li>\n</ul>"
    );
    let document = normalize_and_commit(editor);
    assert_eq!(child_names(&document, item), ["Paragraph"]);
    assert_eq!(reads_back_as(&document), "- a\n- b\n");
    // #231: a separator left first in the root goes.
    let document =
        Document::parse("```\nc\n```\n\nd\n".to_owned(), &ParseOptions::default()).unwrap();
    let root = document.root();
    let code = document.children(root).next().unwrap();
    let mut editor = edit(document);
    editor.detach(code).unwrap();
    editor.attach(root, code, None).unwrap();
    assert_eq!(
        child_names(&editor.view(), root),
        ["Sep", "Paragraph", "Sep", "CodeBlock"]
    );
    assert!(rendered(&editor.view()).starts_with('\n'));
    let document = normalize_and_commit(editor);
    assert_eq!(
        child_names(&document, root),
        ["Paragraph", "Sep", "CodeBlock"]
    );
    assert_eq!(reads_back_as(&document), "d\n\n```\nc\n```\n");
    // Between blocks that the parser does not part, as after a definition or a tight paragraph,
    // and after the last block of a block quote, separators go; at the end of the document one
    // stays.
    let document = Document::parse(
        "[d]: /u\n\n> q\n\n- a\n  > b\n".to_owned(),
        &ParseOptions::default(),
    )
    .unwrap();
    let root = document.root();
    let quote = document.children(root).nth(1).unwrap();
    let after_quote = document.children(root).nth(2).unwrap();
    let list = document.children(root).nth(3).unwrap();
    let item = document.children(list).next().unwrap();
    let in_item = document.children(item).nth(1);
    let mut editor = edit(document);
    // The separator after the quote, moved before it.
    editor.attach(root, after_quote, Some(quote)).unwrap();
    editor.append_child(quote, line()).unwrap();
    let extra = editor.append_child(root, line()).unwrap();
    editor.detach(extra).unwrap();
    editor.attach(item, extra, in_item).unwrap();
    assert_eq!(
        child_names(&editor.view(), item),
        ["Paragraph", "Sep", "BlockQuote"]
    );
    editor.append_child(root, line()).unwrap();
    assert_eq!(
        child_names(&editor.view(), root),
        ["Definition", "Sep", "BlockQuote", "List", "Sep", "Sep"]
    );
    let document = normalize_and_commit(editor);
    assert_eq!(
        child_names(&document, root),
        ["Definition", "BlockQuote", "Sep", "List", "Sep"]
    );
    assert_eq!(child_names(&document, quote), ["Paragraph"]);
    assert_eq!(child_names(&document, item), ["Paragraph", "BlockQuote"]);
    reads_back_as(&document);
    // A separator of another value or kind than the parser gives in its place takes the
    // parser's: a line ending between blocks, which renders one, and an empty conditional one
    // after a final definition, which a line ending there would add before the footnotes.
    let document = Document::parse("a\n\nb\n".to_owned(), &ParseOptions::default()).unwrap();
    let root = document.root();
    let between = document.children(root).nth(1).unwrap();
    let mut editor = edit(document);
    editor
        .set_kind(
            between,
            EventKind::Separator {
                value: Text::Literal("\n\n\n"),
                conditional: false,
            },
        )
        .unwrap();
    assert_eq!(rendered(&editor.view()), "<p>a</p>\n\n\n<p>b</p>");
    assert!(!normalize_unchanged(&mut editor));
    let document = commit_unchanged(editor);
    assert_eq!(document.node(between).unwrap().kind, line());
    assert_eq!(reads_back_as(&document), "a\n\nb\n");
    let source = "a [^A]\n\n[^A]: x\n\n[r]: /r\n";
    let document = Document::parse(source.to_owned(), &ParseOptions::default()).unwrap();
    let root = document.root();
    let ends: Vec<NodeId> = document
        .children(root)
        .filter(|&id| matches!(document.node(id).unwrap().kind, EventKind::Separator { .. }))
        .collect();
    let mut editor = edit(document);
    for id in ends.into_iter().skip(1) {
        editor.detach(id).unwrap();
    }
    let last = editor.view().children(root).last().unwrap();
    if matches!(
        editor.view().node(last).unwrap().kind,
        EventKind::Separator { .. }
    ) {
        editor.detach(last).unwrap();
    }
    editor.append_child(root, line()).unwrap();
    assert!(!normalize_unchanged(&mut editor));
    let document = commit_unchanged(editor);
    let last = document.children(root).last().unwrap();
    assert_eq!(
        document.node(last).unwrap().kind,
        EventKind::Separator {
            value: Text::Literal(""),
            conditional: true,
        }
    );
    reads_back_as(&document);
    // A root emptied of its children keeps no separator, as the parser gives none for a document
    // of no blocks, so it takes phrasing; only frontmatter alone keeps a conditional one.
    let document = Document::parse("a\n".to_owned(), &ParseOptions::default()).unwrap();
    let root = document.root();
    let paragraph = document.children(root).next().unwrap();
    let mut editor = edit(document);
    editor.detach(paragraph).unwrap();
    editor.normalize();
    assert_eq!(editor.view().children(root).count(), 0);
    editor
        .append_child(root, EventKind::Text(Text::Literal("t")))
        .unwrap();
    // A parsed document keeps its separators, also where the parser's choice depends on the
    // source, at the end of the document and after a table in an item.
    for source in [
        "a",
        "a\n",
        "a\n\n\n",
        "- a\n\n  b\n",
        "---\nx\n---\n",
        "- | a |\n  | - |\n\n  b\n",
    ] {
        let parsed = Document::parse(source.to_owned(), &ParseOptions::gfm()).unwrap();
        let normalized = normalize_and_commit(edit(parsed.clone()));
        assert_eq!(rendered(&normalized), rendered(&parsed), "{source:?}");
        assert_eq!(
            child_names(&normalized, normalized.root()),
            child_names(&parsed, parsed.root()),
            "{source:?}"
        );
    }
}

/// An inline document is written as a paragraph's content, so its phrasing is normalized as a
/// paragraph's: soft breaks at either edge and hard breaks at the end are removed, a hard break
/// at the start stays, and inline code and HTML without a value are removed (#347). Each then
/// reads back as the content of a paragraph.
#[test]
fn an_inline_document_is_normalized_as_a_paragraph_is() {
    let soft = || EventKind::SoftBreak(Text::Literal("\n"));
    let text = |value: &'static str| EventKind::Text(Text::Literal(value));
    let code = || EventKind::Code {
        value: Text::Literal(""),
        language: None,
    };
    let html = || EventKind::Html {
        value: Text::Literal(""),
        block: false,
    };
    for (children, written) in [
        (vec![text("a"), EventKind::HardBreak], "a\n"),
        (vec![soft(), text("a")], "a\n"),
        (vec![text("a"), soft()], "a\n"),
        (vec![text("a"), soft(), EventKind::HardBreak, soft()], "a\n"),
        (vec![text("a"), code(), text("b")], "ab\n"),
        (vec![code(), text("a"), html()], "a\n"),
        (vec![EventKind::HardBreak, text("a")], "\\\na\n"),
        (vec![soft(), EventKind::HardBreak], ""),
    ] {
        // The phrasing is appended in a session, in which normalizing meets it.
        let mut editor = new_session();
        let root = editor.view().root();
        for kind in &children {
            editor.append_child(root, kind.clone()).unwrap();
        }
        let kept = children.first() == Some(&EventKind::HardBreak);
        assert_eq!(normalize_unchanged(&mut editor), kept, "{children:?}");
        let document = commit_unchanged(editor);
        assert!(unchanged_by_normalize(&document), "{:?}", children);
        let output = to_markdown(&document).unwrap();
        assert_eq!(output, written, "{children:?}");
        let read = Document::parse(output.as_str(), &ParseOptions::default()).unwrap();
        let paragraph = read.children(read.root()).next();
        let html = rendered(&read);
        if written.is_empty() {
            assert_eq!(paragraph, None);
        } else {
            assert_eq!(
                html,
                format!("<p>{}</p>", rendered(&document)),
                "{children:?}"
            );
        }
    }
}

/// Normalize `document` once, and assert that the result is normalized, that normalizing it
/// again changes nothing, and that it reads back. Returns the Markdown. A session is normalized
/// in, so that normalizing meets its tree as its edits left it.
fn normalizes_once<S: AsRef<str> + Clone>(document: impl IntoSession<S>) -> String {
    let document = normalize_and_commit(document.session());
    assert!(
        unchanged_by_normalize(&document),
        "{:?}",
        support::fixture::to_markdown(&document)
    );
    let again = normalize_and_commit(edit(document.clone()));
    assert_eq!(canonical(&again), canonical(&document));
    assert_eq!(
        support::fixture::to_markdown(&again).unwrap(),
        support::fixture::to_markdown(&document).unwrap()
    );
    reads_back(document)
}

// The children of `id` but separators.
fn flow_of<T: Read + ?Sized>(document: &T, id: NodeId) -> Vec<NodeId> {
    document
        .children(id)
        .filter(|&id| !matches!(document.node(id).unwrap().kind, EventKind::Separator { .. }))
        .collect()
}

/// An HTML block that a copy follows is closed, as the copy is a block after it (#467), so here the
/// join between the items shows the list loose, and the item, which records spread, is written with
/// a blank line between its blocks.
#[test]
fn an_html_block_before_a_copy_is_closed_whether_the_copy_stays() {
    let parse = |source: &str| Document::parse(source.to_owned(), &ParseOptions::gfm()).unwrap();
    let document = parse("[x]: /0\n\n- p\n\n  [x]: /2\n\n- <pre>\n");
    let list = flow_of(&document, document.root())[1];
    let item = flow_of(&document, list)[0];
    let paragraph = flow_of(&document, item)[0];
    let html = parse("<pre>\n\n-\n");
    // The edits are made in a session, in which normalizing meets them.
    let mut editor = edit(document);
    editor
        .insert_from(
            item,
            None,
            &html,
            html.children(html.root()),
            &base_markdown::InsertOptions::default(),
        )
        .unwrap();
    editor.detach(paragraph).unwrap();
    assert_eq!(
        normalizes_once(editor),
        "[x]: /0\n\n- <pre>\n\n  -\n  </pre>\n\n  [x]: /2\n\n- <pre>\n"
    );
}

/// A table that ends an item or footnote definition gets the separator the parser puts after it
/// once an edit makes the list it ends in tight or loose: one only where a blank line follows it
/// in its container, before the next item of a loose list or a block after its list in a
/// container that writes one, and none where nothing follows it there (rules 8 and 11). Here
/// detaching the item `x` leaves a loose list of one item of one block, which is made tight.
#[test]
fn a_table_that_ends_an_item_gets_its_separator_when_its_list_changes() {
    for (source, written) in [
        // At the end of the document, and beside a list that nothing changes.
        (
            "- | a |\n  | - |\n\n- x\n\n***\n\n- | c |\n  | - |\n",
            "- | a |\n  | --- |\n\n***\n\n- | c |\n  | --- |\n",
        ),
        // Before the next item of a tight list, and of a loose one.
        (
            "- - | a |\n    | - |\n\n  - x\n- b\n",
            "- - | a |\n    | --- |\n- b\n",
        ),
        (
            "- - | a |\n    | - |\n\n  - x\n\n- b\n",
            "- - | a |\n    | --- |\n\n- b\n",
        ),
        // Before a paragraph after the list, in an item and in a footnote definition.
        (
            "- - | a |\n    | - |\n\n  - x\n\n  p\n",
            "- - | a |\n    | --- |\n\n  p\n",
        ),
        (
            "[^f]\n\n[^f]:\n    - | a |\n      | - |\n\n    - x\n\n    p\n",
            "[^f]\n\n[^f]: - | a |\n      | --- |\n\n    p\n",
        ),
        // At the end of a block quote, which ends the chain.
        (
            "> - | a |\n>   | - |\n>\n> - x\n",
            "> - | a |\n>   | --- |\n",
        ),
    ] {
        let document = Document::parse(source.to_owned(), &ParseOptions::gfm()).unwrap();
        let x = document
            .descendants(document.root())
            .find(|&id| {
                matches!(
                    document.node(id).unwrap().kind,
                    EventKind::Start(Tag::Item { .. })
                ) && document.resolve().text_content(id) == "x"
            })
            .unwrap();
        // Detached in a session, in which normalizing meets the tree as the detach left it.
        let mut editor = edit(document);
        editor.detach(x).unwrap();
        assert_eq!(normalizes_once(editor), written, "{:?}", source);
    }
}

/// Where normalizing makes a list tight or loose, a table that ends one of its items has a separator
/// after it exactly where it has one read back, so that the tree has the events it reads back with.
#[test]
fn a_table_that_ends_an_item_has_the_separator_it_reads_back_with() {
    let separated = |document: &Document<String>| -> Vec<bool> {
        document
            .descendants(document.root())
            .filter(|&id| {
                matches!(
                    document.node(id).unwrap().kind,
                    EventKind::Start(Tag::Table { .. })
                )
            })
            .map(|id| document.node(id).unwrap().next_sibling().is_some())
            .collect()
    };
    // The edit is made in a session, in which normalizing meets it.
    let check = |editor: Editor<String>, tight: bool, expected: &[bool]| {
        let document = normalize_and_commit(editor);
        assert_eq!(tight_of_first_list(&document), tight);
        assert_eq!(separated(&document), expected);
        let written = reads_back(document);
        let read = normalize_and_commit(edit(
            Document::parse(written, &ParseOptions::default()).unwrap(),
        ));
        assert_eq!(separated(&read), expected);
    };
    // Detaching the second item leaves a loose list that nothing shows loose.
    let source = "- | a |\n  | - |\n\n- x\n".to_owned();
    let document = Document::parse(source, &ParseOptions::default()).unwrap();
    let list = document.children(document.root()).next().unwrap();
    let last = document.children(list).last().unwrap();
    let mut editor = edit(document);
    editor.detach(last).unwrap();
    check(editor, true, &[false]);
    // An HTML block that ends in a blank line makes a tight list loose.
    let source = "- | a |\n  | - |\n- <!--\n- b\n".to_owned();
    let document = Document::parse(source, &ParseOptions::default()).unwrap();
    let html = document
        .descendants(document.root())
        .find(|&id| matches!(document.node(id).unwrap().kind, EventKind::Html { .. }))
        .unwrap();
    let kind = EventKind::Html {
        value: Text::Literal("<!--\n"),
        block: true,
    };
    let mut editor = edit(document);
    editor.set_kind(html, kind).unwrap();
    check(editor, false, &[true]);
}

/// Whether each list of a document is tight, and each item of it spread, in document order.
fn spacing_of(document: &Document<String>) -> Vec<(char, bool)> {
    document
        .descendants(document.root())
        .filter_map(|id| match document.node(id).unwrap().kind {
            EventKind::Start(Tag::List { tight, .. }) => Some(('t', tight)),
            EventKind::Start(Tag::Item { spread, .. }) => Some(('s', spread)),
            _ => None,
        })
        .collect()
}

/// `source`, parsed, with every list `tight` and every item `spread`, set in a session, in which
/// normalizing then meets them.
fn with_spacing(source: &str, tight: bool, spread: bool) -> Editor<String> {
    let document = Document::parse(source.to_owned(), &ParseOptions::default()).unwrap();
    let ids = document.descendants(document.root()).collect::<Vec<_>>();
    let mut editor = edit(document);
    for id in ids {
        let kind = match editor.view().node(id).unwrap().kind {
            EventKind::Start(Tag::List { start, .. }) => Tag::List { start, tight },
            EventKind::Start(Tag::Item { checked, .. }) => Tag::Item { checked, spread },
            _ => continue,
        };
        editor.set_kind(id, EventKind::Start(kind)).unwrap();
    }
    editor
}

/// A list that cannot interrupt a definition, which is read from a paragraph's text, comes after a
/// blank line whatever its item records, or it would read back as that paragraph's text.
#[test]
fn a_list_that_cannot_interrupt_a_definition_comes_after_a_blank_line() {
    for source in ["- [a]: /u\n\n  3. b\n", "- [a]: /u\n\n  -\n"] {
        assert_eq!(reads_back(with_spacing(source, false, false)), source);
    }
}

/// Making a tight list loose lets its items ask for the blank lines they record, so what each reads
/// back with is judged again: here the first item's HTML takes in a blank line that makes the list
/// loose, and the second's nested list needs none before `x`, in a loose list, unless it asks.
#[test]
fn items_are_judged_by_the_tightness_that_their_list_ends_with() {
    let source = "- <!--\n\n- -\n  x\n";
    for spread in [false, true] {
        let document = normalize_and_commit(with_spacing(source, true, spread));
        assert!(unchanged_by_normalize(&document), "{:?}", spread);
        assert_eq!(
            spacing_of(&document),
            [
                ('t', false),
                ('s', false),
                ('s', true),
                ('t', true),
                ('s', false)
            ],
            "{:?}",
            spread
        );
        reads_back(document);
    }
}

/// A definition whose label would read as a footnote definition's is written on the line after the
/// definition before it, which it continues, whatever its item records, so an item that holds no
/// other blocks reads back not spread, and its list tight (#281).
#[test]
fn a_definition_that_continues_another_shows_no_item_spread() {
    let document = normalize_and_commit(with_spacing("- [a]: u\n      [^a]: x\n", false, true));
    assert_eq!(spacing_of(&document), [('t', true), ('s', false)]);
    assert_eq!(reads_back(document), "- [a]: u\n      [^a]: x\n");
}

/// Inline code in a table cell holds no `|` after an odd number of backslashes (contract 1.2), so
/// adjacent code that normalizing joins there, which cannot be written apart, is joined with a
/// space between where the join would give one: `\` and `|` become `\ |`, which is written
/// `` `\ \|` ``, and `\` and `\\|`, whose `|` the three backslashes would then precede, become
/// `\ \\|` (#494). Elsewhere, and where no such `|` results, it is joined as it is.
#[test]
fn adjacent_code_in_a_table_cell_is_joined_into_a_value_the_cell_holds() {
    for (first, second, written) in [
        ("\\", "|", "| h |\n| --- |\n| `\\ \\|` |\n"),
        ("\\\\\\", "|a", "| h |\n| --- |\n| `\\\\\\ \\|a` |\n"),
        ("\\\\", "|", "| h |\n| --- |\n| `\\\\\\|` |\n"),
        ("\\", "x", "| h |\n| --- |\n| `\\x` |\n"),
        ("\\", "\\\\|", "| h |\n| --- |\n| `\\ \\\\\\|` |\n"),
        (
            "\\\\\\",
            "\\\\|a",
            "| h |\n| --- |\n| `\\\\\\ \\\\\\|a` |\n",
        ),
        ("\\\\", "\\\\|", "| h |\n| --- |\n| `\\\\\\\\\\|` |\n"),
        ("\\", "\\\\a", "| h |\n| --- |\n| `\\\\\\a` |\n"),
    ] {
        let document =
            Document::parse("| h |\n| - |\n| `x` |\n".to_owned(), &ParseOptions::gfm()).unwrap();
        let code = document
            .descendants(document.root())
            .find(|&id| matches!(document.node(id).unwrap().kind, EventKind::Code { .. }))
            .unwrap();
        let cell = document.node(code).unwrap().parent().unwrap();
        let value = |value: &str| EventKind::Code {
            value: Text::Value(value.to_owned().into()),
            language: None,
        };
        // The edits are made in a session, in which normalizing meets them.
        let mut editor = edit(document);
        editor.set_kind(code, value(first)).unwrap();
        editor.append_child(cell, value(second)).unwrap();
        assert_eq!(normalizes_once(editor), written, "{:?}", (first, second));
    }
    // In a paragraph, the join gives `\|` as it is.
    let document = Document::parse("`x`\n".to_owned(), &ParseOptions::gfm()).unwrap();
    let code = document
        .descendants(document.root())
        .find(|&id| matches!(document.node(id).unwrap().kind, EventKind::Code { .. }))
        .unwrap();
    let paragraph = document.node(code).unwrap().parent().unwrap();
    let value = |value: &'static str| EventKind::Code {
        value: Text::Literal(value),
        language: None,
    };
    let mut editor = edit(document);
    editor.set_kind(code, value("\\")).unwrap();
    editor.append_child(paragraph, value("|")).unwrap();
    assert_eq!(normalizes_once(editor), "`\\|`\n");
}

/// The parser never gives a soft break right after another, as a line ending after a line ending
/// ends the paragraph, so normalizing joins one into the soft break before it, in alternative
/// text too, where the writer would write it as text (#492). Breaks that the parser gives, as a
/// hard break between soft breaks, stay.
#[test]
fn a_soft_break_after_a_soft_break_joins_it() {
    let soft = || EventKind::SoftBreak(Text::Literal("\n"));
    let hard = || EventKind::HardBreak;
    for (source, container, breaks, written) in [
        ("![a](/u)\n", "image", vec![soft(), soft()], "![a\nb](/u)\n"),
        ("a\n", "paragraph", vec![soft(), soft(), soft()], "a\nb\n"),
        ("*a*\n", "emphasis", vec![soft(), soft()], "*a\nb*\n"),
        ("[a](/u)\n", "link", vec![soft(), soft()], "[a\nb](/u)\n"),
        ("a\n=\n", "heading", vec![soft(), soft()], "a\nb\n=\n"),
        ("a\n", "paragraph", vec![hard(), soft(), soft()], "a\\\nb\n"),
        (
            "a\n",
            "paragraph",
            vec![soft(), soft(), hard(), soft(), soft()],
            "a\n\\\nb\n",
        ),
    ] {
        let document = Document::parse(source.to_owned(), &ParseOptions::gfm()).unwrap();
        let parent = document
            .descendants(document.root())
            .find(|&id| {
                matches!(
                    (container, &document.node(id).unwrap().kind),
                    ("image", EventKind::Start(Tag::Image(_)))
                        | ("paragraph", EventKind::Start(Tag::Paragraph))
                        | ("emphasis", EventKind::Start(Tag::Emphasis))
                        | ("link", EventKind::Start(Tag::Link(_)))
                        | ("heading", EventKind::Start(Tag::Heading(_)))
                )
            })
            .unwrap();
        let joins = breaks
            .windows(2)
            .any(|pair| matches!(pair, [EventKind::SoftBreak(_), EventKind::SoftBreak(_)]));
        // The breaks are appended in a session, in which normalizing meets them.
        let mut editor = edit(document);
        for kind in breaks {
            editor.append_child(parent, kind).unwrap();
        }
        editor
            .append_child(parent, EventKind::Text(Text::Literal("b")))
            .unwrap();
        assert_eq!(
            normalize_unchanged(&mut editor),
            !joins,
            "{:?}",
            (source, container)
        );
        assert_eq!(
            normalizes_once(commit_unchanged(editor)),
            written,
            "{:?}",
            (source, container)
        );
    }
}

/// Append to `parent` a paragraph of attention that is not normalized: empty strikethrough and an
/// empty link beside nested emphasis that holds soft breaks in a row.
fn append_unnormalized_attention(editor: &mut Editor<String>, parent: NodeId) {
    let paragraph = editor
        .append_child(parent, EventKind::Start(Tag::Paragraph))
        .unwrap();
    let link = || {
        EventKind::Start(Tag::Link(Target::Resource {
            destination: Text::Literal("u"),
            title: None,
        }))
    };
    let soft = || EventKind::SoftBreak(Text::Literal("\n"));
    editor
        .append_child(paragraph, EventKind::Start(Tag::Delete))
        .unwrap();
    editor
        .append_child(paragraph, EventKind::Text(Text::Literal(" ")))
        .unwrap();
    let outer = editor
        .append_child(paragraph, EventKind::Start(Tag::Emphasis))
        .unwrap();
    let middle = editor
        .append_child(outer, EventKind::Start(Tag::Emphasis))
        .unwrap();
    let inner = editor
        .append_child(middle, EventKind::Start(Tag::Emphasis))
        .unwrap();
    editor
        .append_child(
            inner,
            EventKind::Code {
                value: Text::Literal("c"),
                language: None,
            },
        )
        .unwrap();
    editor.append_child(inner, soft()).unwrap();
    editor.append_child(inner, soft()).unwrap();
    let text_link = editor.append_child(middle, link()).unwrap();
    editor
        .append_child(text_link, EventKind::Text(Text::Literal("_")))
        .unwrap();
    editor
        .append_child(middle, EventKind::Text(Text::Literal("a")))
        .unwrap();
    editor.append_child(outer, link()).unwrap();
}

/// The runs of attention written in a tree that is not normalized need not be the plan's, which
/// the writer checks only where the tests ask it of a normalized tree, so writing such a tree
/// does not panic, in debug builds either (#512). This one's were not, while the empty
/// strikethrough's markers stayed in the write that the plan judged the text after them in,
/// though no run of it is written; now they are.
#[test]
fn writing_attention_that_is_not_normalized_does_not_panic() {
    // The tree is built in a session; it is written as `as_built` rebuilds it, as the commit
    // would normalize it, and normalized in the session.
    let mut editor = new_session();
    let root = editor.view().root();
    append_unnormalized_attention(&mut editor, root);
    let document = as_built(editor.view());
    let options = base_markdown::MarkdownOptions::default();
    assert!(
        base_markdown::markdown::runs_as_planned(&document, document.root(), &options).unwrap()
    );
    to_markdown(&document).unwrap();
    let document = normalize_and_commit(editor);
    assert!(
        base_markdown::markdown::runs_as_planned(&document, document.root(), &options).unwrap()
    );
}

/// Attention that writes no character is not written, and the run around it is planned and
/// written without it, so the runs written are those recorded: an empty emphasis that is the last
/// child of another is in no closing run, and one that is the first child in no opening run.
#[test]
fn empty_attention_at_an_edge_is_in_no_run() {
    for empty_first in [false, true] {
        // Built by edits in a session, and rebuilt by `as_built`, as the commit would normalize it.
        let mut editor = new_session();
        let root = editor.view().root();
        let paragraph = editor
            .append_child(root, EventKind::Start(Tag::Paragraph))
            .unwrap();
        let outer = editor
            .append_child(paragraph, EventKind::Start(Tag::Emphasis))
            .unwrap();
        if empty_first {
            editor
                .append_child(outer, EventKind::Start(Tag::Emphasis))
                .unwrap();
        }
        editor
            .append_child(outer, EventKind::Text(Text::Literal("b")))
            .unwrap();
        if !empty_first {
            editor
                .append_child(outer, EventKind::Start(Tag::Emphasis))
                .unwrap();
        }
        let document = as_built(editor.view());
        let options = base_markdown::MarkdownOptions::default();
        assert!(
            base_markdown::markdown::runs_as_planned(&document, document.root(), &options).unwrap()
        );
        assert_eq!(to_markdown(&document).unwrap(), "*b*\n");
    }
}

/// Inline HTML without a value writes nothing, so it is in no run either: attention that holds
/// only it is not written, and attention that ends in such attention ends with what is written
/// before it, so each reads back as normalizing leaves it, as no stray markers are written.
#[test]
fn inline_html_that_writes_nothing_is_in_no_run() {
    let html = || EventKind::Html {
        value: Text::Literal(""),
        block: false,
    };
    let rendered = |document: &Document<String>| {
        let mut output = String::new();
        document
            .render_html(&CompileOptions::default(), &mut output)
            .unwrap();
        output.trim_end().to_owned()
    };
    for (case, expected) in [(0, ""), (1, "x  y\n"), (2, "*a*\n")] {
        // Built by edits in a session, and rebuilt by `as_built`, as the commit would normalize it.
        let mut editor = new_session();
        let root = editor.view().root();
        let paragraph = editor
            .append_child(root, EventKind::Start(Tag::Paragraph))
            .unwrap();
        if case == 1 {
            editor
                .append_child(paragraph, EventKind::Text(Text::Literal("x ")))
                .unwrap();
        }
        let emphasis = editor
            .append_child(paragraph, EventKind::Start(Tag::Emphasis))
            .unwrap();
        if case == 2 {
            editor
                .append_child(emphasis, EventKind::Text(Text::Literal("a")))
                .unwrap();
            let inner = editor
                .append_child(emphasis, EventKind::Start(Tag::Emphasis))
                .unwrap();
            editor.append_child(inner, html()).unwrap();
        } else {
            editor.append_child(emphasis, html()).unwrap();
        }
        if case == 1 {
            editor
                .append_child(paragraph, EventKind::Text(Text::Literal(" y")))
                .unwrap();
        }
        let document = as_built(editor.view());
        let options = base_markdown::MarkdownOptions::default();
        assert!(
            base_markdown::markdown::runs_as_planned(&document, document.root(), &options).unwrap()
        );
        let written = to_markdown(&document).unwrap();
        assert_eq!(written, expected, "case {case}");
        let reparsed = Document::parse(written, &ParseOptions::default()).unwrap();
        // Normalized in the session, which meets the tree as the edits left it.
        let document = normalize_and_commit(editor);
        assert_eq!(rendered(&reparsed), rendered(&document), "case {case}");
    }
}

/// Attention that writes nothing leaves nothing in the write that the plan judges what follows it
/// in, so what follows is planned for the characters written before it: here a tab, which starts
/// the paragraph once the empty emphasis or strikethrough before it is not written, and is written
/// as a character reference, punctuation, as if nothing were before it.
#[test]
fn empty_attention_leaves_nothing_before_what_follows() {
    let write = |empty: Option<Tag<'static>>| {
        // Built by edits in a session, and rebuilt by `as_built`, as the commit would normalize it.
        let mut editor = new_session();
        let root = editor.view().root();
        let paragraph = editor
            .append_child(root, EventKind::Start(Tag::Paragraph))
            .unwrap();
        if let Some(empty) = empty {
            editor
                .append_child(paragraph, EventKind::Start(empty))
                .unwrap();
        }
        editor
            .append_child(paragraph, EventKind::Text(Text::Literal("\t")))
            .unwrap();
        let outer = editor
            .append_child(paragraph, EventKind::Start(Tag::Emphasis))
            .unwrap();
        let middle = editor
            .append_child(outer, EventKind::Start(Tag::Emphasis))
            .unwrap();
        let inner = editor
            .append_child(middle, EventKind::Start(Tag::Emphasis))
            .unwrap();
        editor
            .append_child(
                inner,
                EventKind::Html {
                    value: Text::Literal("<b>"),
                    block: false,
                },
            )
            .unwrap();
        editor
            .append_child(inner, EventKind::Text(Text::Literal("x_y")))
            .unwrap();
        editor
            .append_child(middle, EventKind::Text(Text::Literal("x_y")))
            .unwrap();
        editor
            .append_child(
                outer,
                EventKind::Code {
                    value: Text::Literal("c"),
                    language: None,
                },
            )
            .unwrap();
        let document = as_built(editor.view());
        let options = base_markdown::MarkdownOptions::default();
        assert!(
            base_markdown::markdown::runs_as_planned(&document, document.root(), &options).unwrap()
        );
        to_markdown(&document).unwrap()
    };
    let alone = write(None);
    assert_eq!(alone, "&#x9;***<b>x_y*x_y*`c`*\n");
    for empty in [Tag::Emphasis, Tag::Delete] {
        assert_eq!(write(Some(empty)), alone);
    }
}

/// What is written before a node that writes nothing is judged before what is written after it,
/// as it is written next to it: text is escaped for the next child written, or for the end of
/// the paragraph where none is, so a node that writes nothing, attention without children or
/// holding only such nodes, empty text or inline HTML without a value, changes nothing written
/// around it. `x!` before a link stays text, a trailing space stays, and a soft break that then
/// starts the paragraph is written `&#xA;` there, as it is without the node before it.
#[test]
fn what_writes_nothing_changes_nothing_written_around_it() {
    let text = |value: &'static str| (EventKind::Text(Text::Literal(value)), None);
    let link = || {
        (
            EventKind::Start(Tag::Link(Target::Resource {
                destination: Text::Literal("/u"),
                title: None,
            })),
            Some("l"),
        )
    };
    let soft = || (EventKind::SoftBreak(Text::Literal("\n")), None);
    let html = || EventKind::Html {
        value: Text::Literal(""),
        block: false,
    };
    // Each node that writes nothing, as kinds of its node and children.
    let silent: [(EventKind<'static>, Vec<EventKind<'static>>); 7] = [
        (EventKind::Start(Tag::Emphasis), Vec::new()),
        (EventKind::Start(Tag::Strong), Vec::new()),
        (EventKind::Start(Tag::Delete), Vec::new()),
        (html(), Vec::new()),
        (EventKind::Text(Text::Literal("")), Vec::new()),
        (EventKind::Start(Tag::Emphasis), vec![html()]),
        (
            EventKind::Start(Tag::Emphasis),
            vec![EventKind::Text(Text::Literal("")), html()],
        ),
    ];
    let cases = [
        (vec![text("x!")], vec![link()], "x\\![l](/u)\n"),
        (vec![text("a ")], vec![], "a&#x20;\n"),
        (vec![text("1.")], vec![], "1\\.\n"),
        (vec![text("a\t")], vec![], "a&#x9;\n"),
        (vec![], vec![soft(), text("a")], "&#xA;a\n"),
    ];
    let write = |before: &[(EventKind<'static>, Option<&'static str>)],
                 silent: Option<&(EventKind<'static>, Vec<EventKind<'static>>)>,
                 after: &[(EventKind<'static>, Option<&'static str>)]| {
        // Built by edits in a session, and rebuilt by `as_built`, as the commit would normalize it.
        let mut editor = new_session();
        let root = editor.view().root();
        let paragraph = editor
            .append_child(root, EventKind::Start(Tag::Paragraph))
            .unwrap();
        let append =
            |editor: &mut Editor<String>,
             (kind, inner): &(EventKind<'static>, Option<&'static str>)| {
                let node = editor.append_child(paragraph, kind.clone()).unwrap();
                if let Some(inner) = inner {
                    editor
                        .append_child(node, EventKind::Text(Text::Literal(inner)))
                        .unwrap();
                }
            };
        before.iter().for_each(|node| append(&mut editor, node));
        if let Some((kind, children)) = silent {
            let node = editor.append_child(paragraph, kind.clone()).unwrap();
            for child in children {
                editor.append_child(node, child.clone()).unwrap();
            }
        }
        after.iter().for_each(|node| append(&mut editor, node));
        let document = as_built(editor.view());
        to_markdown(&document).unwrap()
    };
    for (before, after, expected) in &cases {
        assert_eq!(write(before, None, after), *expected);
        for node in &silent {
            assert_eq!(write(before, Some(node), after), *expected, "{node:?}");
        }
    }
}

/// An inline document is written as a paragraph's content, which no hard break ends, so one that
/// ends in a hard break has no spelling (#461), whatever writes nothing after it: `a` and a hard
/// break, with or without an empty emphasis or inline HTML without a value after them, is refused
/// rather than written `a\`, which reads back as text.
#[test]
fn an_inline_document_ends_with_what_it_writes() {
    let empty = [
        None,
        Some(EventKind::Start(Tag::Emphasis)),
        Some(EventKind::Html {
            value: Text::Literal(""),
            block: false,
        }),
    ];
    for after in empty {
        // Built by edits in a session, and rebuilt by `as_built`, as the commit would normalize it.
        let mut editor = new_session();
        let root = editor.view().root();
        editor
            .append_child(root, EventKind::Text(Text::Literal("a")))
            .unwrap();
        editor.append_child(root, EventKind::HardBreak).unwrap();
        if let Some(after) = after.clone() {
            editor.append_child(root, after).unwrap();
        }
        let document = as_built(editor.view());
        let error = to_markdown(&document).unwrap_err();
        assert_eq!(error.rule_id, "unwritable-node", "{after:?}");
    }
}

/// `runs_as_planned` answers for any tree, normalized or not, without panicking, as the runs
/// it checks are those written, whatever the plan chose (#512): over parsed documents of the
/// attention, strikethrough, language, realistic, soup and edge corpora, each given a paragraph
/// of attention that the first paragraph's last child is moved into, then random moves of nodes
/// into other nodes and appends of attention, with text or without, and of inline HTML without a
/// value, under two writer options, it is asked of every node.
#[test]
fn runs_are_checked_after_random_moves_and_appends() {
    use support::corpus::{self, Random};
    let corpora: [fn(&mut Random) -> String; 6] = [
        corpus::attention,
        corpus::strike,
        corpus::language,
        corpus::realistic,
        corpus::soup,
        corpus::edge,
    ];
    let samples = sweep::size(60, 1_500);
    let writers = [
        base_markdown::MarkdownOptions::default(),
        base_markdown::MarkdownOptions {
            emphasis: '_',
            strong: '_',
            line_wrapping: base_markdown::LineWrapping::Unwrap,
            ..base_markdown::MarkdownOptions::default()
        },
    ];
    let attention = [Tag::Emphasis, Tag::Strong, Tag::Delete];
    support::parallel::map(corpora.len() * samples, |index| {
        let mut random = Random((index as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let source = corpora[index / samples](&mut random);
        // The edits are made in a session; the tree they leave is checked as `as_built`
        // rebuilds it, as the commit would normalize it.
        let document = Document::parse(source.as_str(), &ParseOptions::gfm()).unwrap();
        let root = document.root();
        let mut editor = document.edit(base_markdown::MarkdownOptions::default());
        if let Ok(paragraph) = editor.append_child(root, EventKind::Start(Tag::Paragraph)) {
            let _ = editor.append_child(paragraph, EventKind::Text(Text::Literal("a ")));
            if let Ok(emphasis) = editor.append_child(paragraph, EventKind::Start(Tag::Emphasis)) {
                let _ = editor.append_child(emphasis, EventKind::Text(Text::Literal("b")));
            }
            let first = editor.view().descendants(root).find(|&id| {
                matches!(
                    editor.view().node(id).unwrap().kind,
                    EventKind::Start(Tag::Paragraph)
                )
            });
            if let Some(last) = first.and_then(|first| editor.view().children(first).last()) {
                let _ = editor.attach(paragraph, last, None);
            }
        }
        for _ in 0..24 {
            let ids: Vec<_> = editor.view().descendants(root).collect();
            let from = ids[random.below(ids.len())];
            let to = ids[random.below(ids.len())];
            match random.below(7) {
                // Attention without children, which writes nothing.
                0 => {
                    let kind = attention[random.below(attention.len())].clone();
                    let _ = editor.append_child(to, EventKind::Start(kind));
                }
                // Inline HTML without a value, which writes nothing too.
                1 => {
                    let _ = editor.append_child(
                        to,
                        EventKind::Html {
                            value: Text::Literal(""),
                            block: false,
                        },
                    );
                }
                2 | 3 => {
                    let kind = attention[random.below(attention.len())].clone();
                    if let Ok(added) = editor.append_child(to, EventKind::Start(kind)) {
                        let _ = editor.append_child(added, EventKind::Text(Text::Literal("n")));
                    }
                }
                _ => {
                    let before = editor.view().children(to).nth(random.below(3));
                    let _ = editor.attach(to, from, before);
                }
            }
        }
        let document = as_built(editor.view());
        for options in &writers {
            for id in document.descendants(document.root()) {
                // An error is the writer's to return; a panic fails the sweep.
                let _ = base_markdown::markdown::runs_as_planned(&document, id, options);
            }
        }
    });
}

/// A block that writes nothing, a list without items or a paragraph holding only what writes
/// nothing, leaves its line empty, so in an item nothing is kept from it: an item that starts with
/// one is written as one that starts with an empty line, which cannot interrupt a paragraph and
/// which a blank line would end. A task item's checkbox is on its paragraph's line, so an empty
/// task's paragraph is no such block. Normalizing removes these blocks, so only writing a tree that
/// is not normalized, which is best effort (5.2), meets them.
#[test]
fn blocks_that_write_nothing_leave_an_empty_line() {
    let list = |start, tight| EventKind::Start(Tag::List { start, tight });
    let item = |checked| {
        EventKind::Start(Tag::Item {
            checked,
            spread: false,
        })
    };
    let paragraph = || EventKind::Start(Tag::Paragraph);
    let text = |value| EventKind::Text(Text::Literal(value));
    let html = |value| EventKind::Html {
        value: Text::Literal(value),
        block: true,
    };
    let definition = || EventKind::Definition {
        label: Text::Literal("a"),
        destination: Text::Literal("/d"),
        title: None,
    };
    // Each tree, as the depth and kind of its nodes in document order, `None` for a block that
    // writes nothing, and what it is written as.
    type Tree = Vec<(usize, Option<EventKind<'static>>)>;
    let trees: Vec<(Tree, &str)> = vec![
        (
            vec![
                (0, Some(list(None, true))),
                (1, Some(item(None))),
                (2, None),
                (2, Some(list(Some(10), true))),
                (3, Some(item(None))),
                (4, Some(paragraph())),
                (5, Some(text("a"))),
            ],
            "-\n  10. a\n",
        ),
        (
            vec![
                (0, Some(list(None, false))),
                (1, Some(item(None))),
                (2, Some(definition())),
                (2, Some(list(None, true))),
                (3, Some(item(None))),
                (4, None),
                (4, Some(html("<!-- c"))),
            ],
            "- [a]: /d\n\n  -\n    <!-- c\n",
        ),
        (
            vec![
                (0, Some(list(None, false))),
                (1, Some(item(None))),
                (2, Some(paragraph())),
                (3, Some(text("a"))),
                (2, Some(list(None, true))),
                (3, Some(item(None))),
                (4, None),
                (1, Some(item(None))),
                (2, Some(paragraph())),
                (3, Some(text("b"))),
            ],
            "- a\n\n  -\n\n- b\n",
        ),
        // The spaces after a marker alone on its line do not move the item's content.
        (
            vec![
                (0, Some(list(None, true))),
                (1, Some(item(None))),
                (2, Some(list(None, true))),
                (3, Some(item(None))),
                (4, None),
                (2, Some(html("  <div>"))),
            ],
            "-\n   -\n    <div>\n",
        ),
        // The empty paragraph is no text that the list after it would have to interrupt.
        (
            vec![
                (0, Some(list(None, true))),
                (1, Some(item(None))),
                (2, None),
                (2, Some(list(None, true))),
                (3, Some(item(None))),
                (4, Some(list(None, true))),
                (5, Some(item(None))),
                (4, Some(html("   <div>"))),
            ],
            "-\n  -\n      -\n       <div>\n",
        ),
        // An empty item takes the HTML block after its list where the item around both asks for no
        // blank line, in a loose list too, so that item starts with an empty line as well, which
        // cannot interrupt the definition.
        (
            vec![
                (0, Some(list(None, false))),
                (1, Some(item(None))),
                (2, Some(definition())),
                (2, Some(list(None, false))),
                (3, Some(item(None))),
                (4, Some(list(None, false))),
                (5, Some(item(None))),
                (4, Some(html("   <div>"))),
            ],
            "- [a]: /d\n\n  -\n      -\n       <div>\n",
        ),
        // An item that holds only what writes nothing ends at a blank line, as an empty one does, so
        // it takes no HTML block after one.
        (
            vec![
                (0, Some(list(None, false))),
                (1, Some(item(None))),
                (2, Some(paragraph())),
                (3, Some(text("a"))),
                (2, Some(list(None, false))),
                (
                    3,
                    Some(EventKind::Start(Tag::Item {
                        checked: None,
                        spread: true,
                    })),
                ),
                (4, Some(list(None, false))),
                (5, Some(item(None))),
                (6, None),
                (4, Some(html("   <div>"))),
            ],
            "- a\n  - -\n\n       <div>\n",
        ),
        // An empty task's checkbox is text on the line.
        (
            vec![
                (0, Some(list(None, false))),
                (1, Some(item(Some(false)))),
                (2, None),
                (2, Some(list(Some(10), true))),
                (3, Some(item(None))),
                (4, Some(paragraph())),
                (5, Some(text("a"))),
            ],
            "- [ ]\n\n  10. a\n",
        ),
    ];
    let emphasis = || EventKind::Start(Tag::Emphasis);
    let empty_html = || EventKind::Html {
        value: Text::Literal(""),
        block: false,
    };
    // Each block that writes nothing, as its nodes below it.
    let silent: Vec<Tree> = vec![
        vec![(0, Some(paragraph()))],
        vec![(0, Some(paragraph())), (1, Some(text("")))],
        vec![
            (0, Some(paragraph())),
            (1, Some(empty_html())),
            (1, Some(emphasis())),
            (2, Some(EventKind::Start(Tag::Strong))),
            (3, Some(text(""))),
        ],
        vec![(0, Some(list(None, true)))],
    ];
    for (tree, written) in trees {
        for block in &silent {
            let task = tree.iter().any(|(_, kind)| {
                matches!(
                    kind,
                    Some(EventKind::Start(Tag::Item {
                        checked: Some(_),
                        ..
                    }))
                )
            });
            if task && matches!(block[0].1, Some(EventKind::Start(Tag::List { .. }))) {
                continue;
            }
            // Built by edits in a session; written as `as_built` rebuilds it, as the commit
            // would normalize it, and normalized in the session.
            let mut editor = new_session();
            let mut parents = vec![editor.view().root()];
            for (depth, kind) in &tree {
                let nodes = match kind {
                    Some(kind) => vec![(0, Some(kind.clone()))],
                    None => block.clone(),
                };
                for (below, kind) in nodes {
                    parents.truncate(depth + below + 1);
                    let parent = *parents.last().unwrap();
                    parents.push(editor.append_child(parent, kind.unwrap()).unwrap());
                }
            }
            // A list after one without items takes the other bullet.
            let output = editor.markdown().unwrap().replace('*', "-");
            assert_eq!(output, written, "{:?}", block);
            let read = normalize_and_commit(edit(
                Document::parse(written, &ParseOptions::default()).unwrap(),
            ));
            let document = normalize_and_commit(editor);
            assert_eq!(rendered(&read), rendered(&document), "{:?}", written);
            assert!(to_markdown(&document).is_ok(), "{:?}", written);
        }
    }
}

/// An empty task whose paragraph comes first only once normalizing has removed what was before it,
/// a list without items, keeps its checkbox apart from what follows, and its list records that.
#[test]
fn an_empty_task_after_a_removed_list_is_normalized() {
    // Built by edits in a session, in which normalizing meets the tree as they left it.
    let mut editor = new_session();
    let list = |tight| EventKind::Start(Tag::List { start: None, tight });
    let separator = || EventKind::Separator {
        value: Text::Literal("\n"),
        conditional: false,
    };
    let root = editor.view().root();
    let tasks = editor.append_child(root, list(false)).unwrap();
    let item = EventKind::Start(Tag::Item {
        checked: Some(false),
        spread: true,
    });
    let item = editor.append_child(tasks, item).unwrap();
    for kind in [
        separator(),
        list(true),
        separator(),
        separator(),
        EventKind::Start(Tag::Paragraph),
    ] {
        editor.append_child(item, kind).unwrap();
    }
    let paragraph = EventKind::Start(Tag::Paragraph);
    let paragraph = editor.append_child(item, paragraph).unwrap();
    let text = EventKind::Text(Text::Literal("a"));
    editor.append_child(paragraph, text).unwrap();
    let document = normalize_and_commit(editor);
    assert_eq!(to_markdown(&document).unwrap(), "- [ ]\n\n  a\n");
    assert!(unchanged_by_normalize(&document));
}

/// An item that starts with one or two empty items before an HTML block that the last would take
/// starts with an empty line, which lets their markers move past the HTML block: after one, an HTML
/// block indented two columns or more, and after two, in one list or two, one indented three. After
/// a definition or paragraph, which such an item cannot interrupt, its list is then written after a
/// blank line, whether an item asks for one or not, so each of these trees is written.
#[test]
fn an_item_starts_empty_before_html_that_the_empty_items_in_it_would_take() {
    let build = |definition: bool, tight: bool, spread: bool, lists: &[usize], html| {
        // Built by edits in a session, in which normalizing meets the tree as they left it.
        let mut editor = new_session();
        // Append a list of `count` items to `parent`, and return the last.
        let list = |editor: &mut Editor, parent, spread, count| {
            let list = EventKind::Start(Tag::List { start: None, tight });
            let list = editor.append_child(parent, list).unwrap();
            let mut last = list;
            for _ in 0..count {
                let item = EventKind::Start(Tag::Item {
                    checked: None,
                    spread,
                });
                last = editor.append_child(list, item).unwrap();
            }
            last
        };
        let root = editor.view().root();
        let outer = list(&mut editor, root, spread, 1);
        if definition {
            let definition = EventKind::Definition {
                label: Text::Literal("a"),
                destination: Text::Literal("/d"),
                title: None,
            };
            editor.append_child(outer, definition).unwrap();
        } else {
            let paragraph = EventKind::Start(Tag::Paragraph);
            let paragraph = editor.append_child(outer, paragraph).unwrap();
            let text = EventKind::Text(Text::Literal("p"));
            editor.append_child(paragraph, text).unwrap();
        }
        let inner = list(&mut editor, outer, false, 1);
        for &count in lists {
            list(&mut editor, inner, false, count);
        }
        let html = EventKind::Html {
            value: Text::Literal(html),
            block: true,
        };
        editor.append_child(inner, html).unwrap();
        editor
    };
    // Each inner item's lists, as the items each holds, and HTML block, and what follows the text
    // in a tight list. Where the last marker can move past the HTML block, the list interrupts the
    // text.
    for (lists, html, written) in [
        (&[1][..], " <div>", "\n  - -\n     <div>\n"),
        (&[1], "  <div>", "\n\n  -\n     -\n      <div>\n"),
        (&[1], "   <div>", "\n\n  -\n      -\n       <div>\n"),
        (&[2], "  <div>", "\n  - -\n     -\n      <div>\n"),
        (&[2], "   <div>", "\n\n  -\n     -\n      -\n       <div>\n"),
        (&[1, 1], "  <div>", "\n  - -\n     *\n      <div>\n"),
        (
            &[1, 1],
            "   <div>",
            "\n\n  -\n     -\n      *\n       <div>\n",
        ),
        (&[3], "   <div>", "\n  - -\n     -\n      -\n       <div>\n"),
    ] {
        for (definition, before) in [(true, "[a]: /d"), (false, "p")] {
            for (tight, spread) in [(true, false), (false, false), (false, true)] {
                let editor = build(definition, tight, spread, lists, html);
                editor.markdown().unwrap();
                let document = normalize_and_commit(editor);
                let output = to_markdown(&document).unwrap();
                if tight {
                    assert_eq!(output, format!("- {before}{written}"));
                }
                let read = Document::parse(output.clone(), &ParseOptions::default()).unwrap();
                assert_eq!(rendered(&read), rendered(&document), "{output:?}");
                let read = normalize_and_commit(edit(read));
                assert_eq!(rendered(&read), rendered(&document), "{output:?}");
                assert_eq!(to_markdown(&read).unwrap(), output);
            }
        }
    }
}

/// A list of empty items before an HTML block that they do not take, as the source has moved the
/// later markers further in, interrupts the paragraph before it, so its list stays tight and no
/// blank line or empty line is added.
#[test]
fn html_after_empty_items_that_do_not_take_it_adds_no_blank_line() {
    for source in [
        "- a\n  - -\n     -\n      <div>\n\n  -\n",
        "- -\n   -\n    <div>\n\n-\n",
        "- a\n  - -\n     -\n      <div>\n",
        "- -\n   -\n    <div>\n",
        "- a\n  - -\n     *\n      <div>\n",
        "- a\n  - -\n\n      *\n         <b>\n\n       <div>\n",
    ] {
        let mut document = Document::parse(source, &ParseOptions::default()).unwrap();
        let html = rendered(&document);
        for _ in 0..2 {
            assert_eq!(to_markdown(&document).unwrap(), source);
            document = normalize_and_commit(edit(document));
            assert_eq!(rendered(&document), html, "{source:?}");
        }
    }
}

/// An item after an empty one, before an HTML block that is indented as far as its content could
/// start, does not take the HTML where it holds a block, as its padding then puts its content
/// further in, so nothing is added before the list.
#[test]
fn html_after_an_item_with_content_that_follows_an_empty_one_adds_no_blank_line() {
    let source = "- a\n  - -\n    -   # h\n       <div>\n";
    let document = Document::parse(source, &ParseOptions::default()).unwrap();
    let html = rendered(&document);
    let document = normalize_and_commit(edit(document));
    assert_eq!(rendered(&document), html);
    let written = to_markdown(&document).unwrap();
    let read = Document::parse(written.clone(), &ParseOptions::default()).unwrap();
    assert_eq!(rendered(&read), html, "{written:?}");
}

/// Normalizing leaves what a parsed document renders as, and it is written and reads back so,
/// where empty items nested in one another come before an HTML block, each marker and the HTML
/// block at each indentation, after text or not, and before another item or not.
#[test]
fn normalizing_keeps_nested_empty_items_before_html_as_parsed() {
    for lead in ["", "- a\n", "- [a]: /u\n"] {
        let from = if lead.is_empty() { 0 } else { 2 };
        for first in ["-", "- -", "- *", "- - -", "- 1."] {
            let seconds = (0..6).flat_map(|column| {
                ["", "\n"].iter().flat_map(move |blank| {
                    ["-", "*", "- -"]
                        .map(|marker| format!("{blank}{}{marker}\n", " ".repeat(from + column)))
                })
            });
            for second in core::iter::once(String::new()).chain(seconds) {
                for column in 0..8 {
                    for end in ["", "\n  -\n", "\n-\n"] {
                        let source = format!(
                            "{lead}{}{first}\n{second}{}<div>\n{end}",
                            " ".repeat(from),
                            " ".repeat(from + column)
                        );
                        let document =
                            Document::parse(source.as_str(), &ParseOptions::default()).unwrap();
                        let html = rendered(&document);
                        let document = normalize_and_commit(edit(document));
                        assert_eq!(rendered(&document), html, "{source:?}");
                        let written = to_markdown(&document).unwrap();
                        let read =
                            Document::parse(written.as_str(), &ParseOptions::default()).unwrap();
                        assert_eq!(rendered(&read), html, "{source:?}");
                        let read = normalize_and_commit(edit(read));
                        assert_eq!(to_markdown(&read).unwrap(), written, "{source:?}");
                    }
                }
            }
        }
    }
}

/// A link is written in the form it has without the nodes that write nothing in it and around it:
/// bare or in angle brackets as its source, and bare before a language, where no other form has a
/// spelling. A link written alone is judged by the siblings around it too, which are not among the
/// nodes written.
#[test]
fn what_writes_nothing_changes_no_form_of_a_link() {
    let is_link = |document: &Document<String>, id| {
        matches!(
            document.node(id).unwrap().kind,
            EventKind::Start(Tag::Link(_))
        )
    };
    let alone = |document: &Document<String>, id| {
        base_markdown::to_markdown_node(&document.resolve(), id, &Default::default()).unwrap()
    };
    let html = || EventKind::Html {
        value: Text::Literal(""),
        block: false,
    };
    let silent = [
        (EventKind::Text(Text::Literal("")), None),
        (html(), None),
        (EventKind::Start(Tag::Emphasis), None),
        (EventKind::Start(Tag::Strong), Some(html())),
    ];
    for source in [
        "see https://a.bc now\n",
        "https://a.bc\nnext\n",
        "<https://a.bc> x\n",
        "*https://a.bc*rust:`v`\n",
        "x *y www.a.bc*k:`c`\n",
        "x ***a@b.cd***k:`c`\n",
        "| https://a.bc |\n| --- |\n",
    ] {
        let parsed = Document::parse(source.to_owned(), &ParseOptions::default()).unwrap();
        assert_eq!(to_markdown(&parsed).unwrap(), source);
        // The edits are made in a session, whose tree is written as `as_built` rebuilds it, as
        // the commit would normalize it: without the syntax the parser recorded, so the tree is
        // compared with the parsed one rebuilt so without edits.
        let unedited = as_built(edit(parsed.clone()).view());
        let link_of = |document: &Document<String>| {
            document
                .descendants(document.root())
                .find(|&id| is_link(document, id))
                .unwrap()
        };
        assert_eq!(to_markdown(&unedited).unwrap(), source);
        let link = parsed
            .descendants(parsed.root())
            .find(|&id| is_link(&parsed, id))
            .unwrap();
        let parents = parsed.descendants(parsed.root()).filter(|&id| {
            matches!(
                parsed.node(id).unwrap().kind,
                EventKind::Start(
                    Tag::Paragraph | Tag::TableCell | Tag::Emphasis | Tag::Strong | Tag::Link(_)
                )
            )
        });
        for parent in parents {
            let places = parsed.children(parent).map(Some).chain([None]);
            for before in places {
                for (kind, child) in &silent {
                    let mut editor = edit(parsed.clone());
                    let node = editor.append_child(parent, kind.clone()).unwrap();
                    if let Some(child) = child {
                        editor.append_child(node, child.clone()).unwrap();
                    }
                    editor.detach(node).unwrap();
                    editor.attach(parent, node, before).unwrap();
                    let document = as_built(editor.view());
                    let context = format!("{source:?}, {kind:?} in {parent:?} at {before:?}");
                    assert_eq!(to_markdown(&document).unwrap(), source, "{context}");
                    assert_eq!(
                        alone(&document, link_of(&document)),
                        alone(&unedited, link_of(&unedited)),
                        "{context}"
                    );
                    assert_eq!(
                        alone(&unedited, link_of(&unedited)),
                        alone(&parsed, link),
                        "{context}"
                    );
                }
            }
        }
    }
}

/// What writes nothing after whitespace that follows a link does not hide that the whitespace ends
/// the paragraph, where it is written as a reference, which a bare link would take.
#[test]
fn what_writes_nothing_after_whitespace_keeps_a_link_from_it() {
    let html = || EventKind::Html {
        value: Text::Literal(""),
        block: false,
    };
    // The link's source, the text that replaces what follows it on its line, if any, and what the
    // paragraph is then written as.
    for (source, text, expected) in [
        ("https://a.bc x", Some(" "), "<https://a.bc>&#x20;\n"),
        ("https://a.bc\nx", None, "<https://a.bc>&#xA;\n"),
    ] {
        for silent in [false, true] {
            let document = Document::parse(source.to_owned(), &ParseOptions::default()).unwrap();
            let paragraph = document.children(document.root()).next().unwrap();
            let last = document.children(paragraph).last().unwrap();
            // The edits are made in a session, whose tree is written as `as_built` rebuilds it,
            // as the commit would normalize it, without the syntax the parser recorded.
            let mut editor = edit(document);
            if let Some(text) = text {
                editor.set_text(last, text).unwrap();
            } else {
                editor.detach(last).unwrap();
            }
            if silent {
                editor.append_child(paragraph, html()).unwrap();
            }
            assert_eq!(
                to_markdown(&as_built(editor.view())).unwrap(),
                expected,
                "{source:?}, {silent}"
            );
        }
    }
}

/// A link before a language is judged by what is written around it in time linear in the nodes
/// between them that write nothing.
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn writing_a_link_among_what_writes_nothing_is_linear() {
    assert_linear("to_markdown of a link among empty nodes", 64, |count| {
        let source = "*x https://a.bc*rust:`v`\n";
        let document = Document::parse(source.to_owned(), &ParseOptions::default()).unwrap();
        let paragraph = document.children(document.root()).next().unwrap();
        let emphasis = document.children(paragraph).next().unwrap();
        let code = document.children(paragraph).last();
        let link = document.children(emphasis).last();
        // The edits are made in a session outside the timed part, whose tree is written as
        // `as_built` rebuilds it, as the commit would normalize it, without the syntax the
        // parser recorded.
        let mut editor = edit(document);
        for (parent, before) in [(emphasis, link), (emphasis, None), (paragraph, code)] {
            for _ in 0..count {
                let node = editor
                    .append_child(parent, EventKind::Start(Tag::Strong))
                    .unwrap();
                editor.detach(node).unwrap();
                editor.attach(parent, node, before).unwrap();
            }
        }
        let document = as_built(editor.view());
        timed(|| assert_eq!(to_markdown(&document).unwrap(), source))
    });
}

/// Writing a long run of nodes that write nothing between two that do, and attention that holds
/// only such a run, takes time linear in the run: each is found to write nothing once, and left
/// out of the children written before anything peeks past it.
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn writing_runs_of_what_writes_nothing_is_linear() {
    assert_linear("to_markdown of runs that write nothing", 64, |count| {
        // Built by edits in a session outside the timed part, and written as `as_built`
        // rebuilds it, as the commit would normalize it.
        let mut editor = new_session();
        let root = editor.view().root();
        let paragraph = editor
            .append_child(root, EventKind::Start(Tag::Paragraph))
            .unwrap();
        editor
            .append_child(paragraph, EventKind::Text(Text::Literal("x!")))
            .unwrap();
        let html = || EventKind::Html {
            value: Text::Literal(""),
            block: false,
        };
        for _ in 0..count {
            editor
                .append_child(paragraph, EventKind::Start(Tag::Emphasis))
                .unwrap();
            editor.append_child(paragraph, html()).unwrap();
        }
        let holding = editor
            .append_child(paragraph, EventKind::Start(Tag::Strong))
            .unwrap();
        for _ in 0..count {
            let empty = editor
                .append_child(holding, EventKind::Start(Tag::Delete))
                .unwrap();
            editor.append_child(empty, html()).unwrap();
        }
        let link = editor
            .append_child(
                paragraph,
                EventKind::Start(Tag::Link(Target::Resource {
                    destination: Text::Literal("/u"),
                    title: None,
                })),
            )
            .unwrap();
        editor
            .append_child(link, EventKind::Text(Text::Literal("l")))
            .unwrap();
        let document = as_built(editor.view());
        timed(|| {
            assert_eq!(to_markdown(&document).unwrap(), "x\\![l](/u)\n");
        })
    });
}

/// Writing each node of a document of attention that is not normalized, one at a time, takes
/// time linear in the document: no write walks more than the subtree it writes, in debug builds
/// either (#512).
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn writing_each_node_of_unnormalized_attention_is_linear() {
    assert_linear("to_markdown_node on each node", 64, |count| {
        // Built in a session outside the timed part, and written as `as_built` rebuilds it.
        let mut editor = new_session();
        let root = editor.view().root();
        for _ in 0..count {
            append_unnormalized_attention(&mut editor, root);
        }
        let document = as_built(editor.view());
        let nodes: Vec<NodeId> = document.descendants(root).collect();
        timed(|| {
            let resolution = document.resolve();
            for &node in &nodes {
                let _ = base_markdown::to_markdown_node(&resolution, node, &Default::default());
            }
        })
    });
}

/// Normalizing gives each item the spread it is written with, which it reads back with, as
/// recorded spread is part of the tree that the write reads back as (contract 3.3): a parsed item
/// of a loose list that the write spreads, as it puts a blank line after a nested list before a
/// paragraph, and an edited item whose blocks no longer show the spread it records.
#[test]
fn normalizing_gives_each_item_the_spread_it_reads_back_with() {
    let spreads = |document: &dyn Read| -> Vec<bool> {
        document
            .descendants(document.root())
            .filter_map(|id| match document.node(id).unwrap().kind {
                EventKind::Start(Tag::Item { spread, .. }) => Some(spread),
                _ => None,
            })
            .collect()
    };
    let parsed = Document::parse(
        "- a\n\n- q r\n  - b\n  -\n  p\n".to_owned(),
        &ParseOptions::gfm(),
    )
    .unwrap();
    assert!(!unchanged_by_normalize(&parsed));
    let document = normalize_and_commit(edit(parsed.clone()));
    assert_ne!(spreads(&document), spreads(&parsed));
    let written = support::fixture::to_markdown(&document).unwrap();
    let reread = normalize_and_commit(edit(
        Document::parse(written, &ParseOptions::gfm()).unwrap(),
    ));
    assert_eq!(spreads(&reread), spreads(&document));
    assert_eq!(canonical(&reread), canonical(&document));
    // Detaching `b` leaves the first item one block, which no blank line can be between.
    // Detached in a session, in which normalizing meets the tree as the detach left it.
    let document = Document::parse("- a\n\n  b\n- c".to_owned(), &ParseOptions::gfm()).unwrap();
    let list = document.children(document.root()).next().unwrap();
    let item = document.children(list).next().unwrap();
    let b = document
        .children(item)
        .filter(|&id| document.resolve().text_content(id) == "b")
        .last()
        .unwrap();
    let mut editor = edit(document);
    editor.detach(b).unwrap();
    assert!(spreads(&editor.view())[0]);
    assert!(!normalize_unchanged(&mut editor));
    let document = commit_unchanged(editor);
    assert!(unchanged_by_normalize(&document));
    assert_eq!(spreads(&document), [false, false]);
    assert_eq!(
        support::fixture::to_markdown(&document).unwrap(),
        "- a\n\n- c\n"
    );
}

/// Normalizing frees what it takes out of the tree, and every entry point that takes an ID
/// refuses a freed one, in each place that an ID goes, and changes nothing.
#[test]
fn entry_points_refuse_a_freed_node() {
    use base_markdown::{to_markdown_node, InsertOptions, MarkdownOptions};
    let options = ParseOptions::default();
    let document = Document::parse("a\n\n# h\n".to_owned(), &options).unwrap();
    let root = document.root();
    let paragraph = document.children(root).next().unwrap();
    let heading = document
        .descendants(root)
        .find(|&id| {
            matches!(
                document.node(id).unwrap().kind,
                EventKind::Start(Tag::Heading(_))
            )
        })
        .unwrap();
    // The nodes are appended in a session, in which normalizing removes and frees them.
    let mut editor = edit(document);
    // Emphasis without children, and empty text, which normalizing removes.
    let container = editor
        .append_child(paragraph, EventKind::Start(Tag::Emphasis))
        .unwrap();
    let leaf = editor
        .append_child(paragraph, EventKind::Text(Text::Literal("")))
        .unwrap();
    // A table without a row, which is removed with its head and body.
    let table = editor
        .append_child(
            root,
            EventKind::Start(Tag::Table {
                alignments: Box::new([]),
            }),
        )
        .unwrap();
    let parts = [
        editor
            .append_child(table, EventKind::Start(Tag::TableHead))
            .unwrap(),
        editor
            .append_child(table, EventKind::Start(Tag::TableBody))
            .unwrap(),
    ];
    editor.normalize();
    let view = editor.view();
    for freed in [container, leaf, table, parts[0], parts[1]] {
        assert!(view.node(freed).is_none());
    }
    let mut document = commit_unchanged(editor);
    assert!(document.node(container).is_none());
    assert!(document.node(leaf).is_none());
    assert!(document.node(table).is_none());
    assert!(parts.iter().all(|&part| document.node(part).is_none()));
    // A live tree of its own, to attach: a session's, as a commit frees the trees its session
    // left detached, so each session makes its own, in the same place.
    let with_loose = |document: Document| {
        let mut editor = edit(document);
        let loose = editor
            .append_child(paragraph, EventKind::Text(Text::Literal("c")))
            .unwrap();
        editor.detach(loose).unwrap();
        (editor, loose)
    };
    let other = Document::parse("b\n".to_owned(), &options).unwrap();
    let copied: Vec<NodeId> = other.children(other.root()).collect();
    let stale = document.clone();
    let text = || EventKind::Text(Text::Literal("b"));
    let state = |document: &Document| format!("{:?}", document);
    let insert = InsertOptions::default();

    // Childless nodes, and a table and its head, which had children when they were removed.
    for freed in [container, leaf, table, parts[0]] {
        assert!(document.node(freed).is_none());
        assert_eq!(document.children(freed).count(), 0);
        assert_eq!(document.descendants(freed).count(), 0);
        assert_eq!(document.syntax(freed), None);
        assert_eq!(document.heading_section_last(freed, true), None);
        let resolution = document.resolve();
        assert_eq!(resolution.destination(freed), None);
        assert_eq!(resolution.subtree_events(freed).count(), 0);
        assert_eq!(resolution.text_content(freed), "");
        let mut html = String::new();
        assert!(resolution
            .render_node(freed, &CompileOptions::default(), &mut html)
            .is_err());
        assert!(resolution.parse_children(freed, "x").is_err());
        assert!(to_markdown_node(&resolution, freed, &MarkdownOptions::default()).is_err());
        assert!(base_markdown::markdown::runs_as_planned(
            &document,
            freed,
            &MarkdownOptions::default()
        )
        .is_err());

        // The session, its loose tree made, refuses each edit and changes nothing, in the session
        // and once committed, as against the same session without them, whose commit frees the
        // loose tree as well and so leaves its slot empty.
        let before = state(&with_loose(document.clone()).0.commit());
        let (mut editor, loose) = with_loose(document);
        let in_session = support::session::arena_state(&editor.view());
        assert!(editor.emphasize(freed, 0..1).is_err());
        assert!(editor.strong(freed, 0..1).is_err());
        assert!(editor.strike(freed, 0..1).is_err());
        assert!(editor.unemphasize(freed, 0..1).is_err());
        assert!(editor.unstrong(freed, 0..1).is_err());
        assert!(editor.unstrike(freed, 0..1).is_err());
        assert!(editor.set_kind(freed, text()).is_err());
        assert!(editor.set_text(freed, "b").is_err());
        assert!(editor.set_syntax(freed, None).is_err());
        assert!(editor.append_child(freed, text()).is_err());
        assert!(editor.detach(freed).is_err());
        assert!(editor.attach(paragraph, freed, None).is_err());
        assert!(editor.attach(freed, loose, None).is_err());
        assert!(editor.attach(paragraph, loose, Some(freed)).is_err());
        assert!(editor.extract_children(freed).is_err());
        assert!(editor
            .replace_heading_section(freed, 0, &other, true, true)
            .is_err());
        assert!(editor
            .insert_from(freed, None, &other, copied.clone(), &insert)
            .is_err());
        assert!(editor
            .insert_from(paragraph, Some(freed), &other, copied.clone(), &insert)
            .is_err());
        assert!(editor
            .insert_from(paragraph, None, &stale, [freed], &insert)
            .is_err());
        assert_eq!(support::session::arena_state(&editor.view()), in_session);
        document = editor.commit();
        assert_eq!(state(&document), before);
    }
    // The heading is still live, and the section edits still work beside the freed nodes.
    assert!(document.heading_section_last(heading, true).is_some());
}
