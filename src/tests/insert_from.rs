// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! The tests of `tests/insert_from.rs` that need a document that normalizing would change (`super`).

#[allow(unused_imports)]
use super::{as_built, built, unsettled};
use crate::support;
use crate::tests::helpers::insert_from::{check, failed, html, parse};
use base_markdown::{
    stream::{Event, EventKind, Tag, TagKind, Text},
    Document, DocumentBuilder, InsertOptions, NodeId, NodeRef, ParseOptions, View,
};
use support::session::{edit, Read};
use support::unchanged_by_normalize;

#[test]
fn an_unbound_call_is_copied_as_written() {
    // A call that binds nothing in its own document renders as its text there, and so here. The
    // source is built from events, as a commit would normalize the call into text.
    let source = build(vec![
        document_start(),
        EventKind::Start(Tag::Paragraph),
        EventKind::Text(Text::Literal("a")),
        EventKind::FootnoteReference {
            identifier: Text::Literal("NONE"),
            label: None,
        },
        EventKind::End(TagKind::Paragraph),
        EventKind::End(TagKind::Document),
    ]);
    let paragraph = source.root().first_child().unwrap();
    assert!(matches!(
        paragraph.children().last().unwrap().kind(),
        EventKind::FootnoteReference { .. }
    ));
    let document = parse("b\n");
    edit(document, |mut document| {
        let root = document.root_id();
        document
            .insert_from(
                root,
                None,
                source.root().children(),
                &InsertOptions::default(),
            )
            .unwrap();
        assert_eq!(html(&document.view()), "<p>a[^NONE]</p>\n<p>b</p>\n");
    });
}

/// A selected reference that nothing binds is copied as it is, a name, which nothing binds here
/// either, so it renders as its text around its children, and is listed.
#[test]
fn an_unbound_reference_is_copied_whole() {
    for (text, twice, expected) in [
        ("A [x][a] B\n\n[a]: /u\n", false, "<p>TA [x][a] B</p>\n"),
        (
            "![alt *em*][a]\n\n[a]: /u\n",
            true,
            "<p>T![alt <em>em</em>][a]![alt <em>em</em>][a]</p>\n",
        ),
    ] {
        let source = unbound(text);
        let paragraph = source.root().first_child().unwrap();
        let mut selected: Vec<NodeRef> = paragraph.children().collect();
        if twice {
            selected.extend(selected.clone());
        }
        let document = parse("T\n");
        edit(document, |mut document| {
            let target = document.children(document.root_id()).next().unwrap();
            let last = document.children(target).last();
            let inserted = document
                .insert_from(target, last, selected, &InsertOptions::default())
                .unwrap();
            assert_eq!(html(&document.view()), expected);
            // The listed nodes are the paragraph's children after the one that was there.
            let children: Vec<NodeId> = document
                .view()
                .node(target)
                .unwrap()
                .children()
                .map(|node| node.id())
                .skip(1)
                .collect();
            assert_eq!(inserted.nodes, children);
            check(&document.commit(), text);
        });
    }
}

/// Phrasing copied into an inline document, whose root holds phrasing, gets no separator, which
/// only goes between blocks, so the document stays one that its own events rebuild, before and
/// after normalizing (#336).
#[test]
fn phrasing_copied_into_an_inline_document_gets_no_separator() {
    let source = parse("b *c*\n");
    let paragraph = source.root().first_child().unwrap();
    for after in [false, true] {
        let document = parse("");
        let (document, expected) = edit(document, |mut document| {
            let root = document.root_id();
            let a = document
                .append_child(root, EventKind::Text(Text::Literal("a")))
                .unwrap();
            document
                .insert_from(
                    root,
                    after.then_some(a),
                    paragraph.children(),
                    &InsertOptions::default(),
                )
                .unwrap();
            let view = document.view();
            let names: Vec<bool> = view
                .node(root)
                .unwrap()
                .children()
                .map(|node| node.id())
                .map(|id| matches!(view.node(id).unwrap().kind(), EventKind::Separator { .. }))
                .collect();
            assert_eq!(names, [false, false, false], "{after}");
            let expected = if after {
                "ab <em>c</em>"
            } else {
                "b <em>c</em>a"
            };
            assert_eq!(html(&view), expected);
            // Before normalizing: the events of the session's tree as it is.
            let events: Vec<Event<'_>> = view.events().map(Result::unwrap).collect();
            rebuilds(&as_built(view), events, expected);
            // After.
            (document.commit(), expected)
        });
        assert!(unchanged_by_normalize(&document));
        assert_eq!(html(&document), expected);
        let events: Vec<Event<'_>> = document.events().map(Result::unwrap).collect();
        rebuilds(&document, events, expected);
    }
    // A separator copied there is rejected, as the root holds phrasing, wherever it would go.
    let document = parse("");
    edit(document, |mut document| {
        let root = document.root_id();
        let x = document
            .append_child(root, EventKind::Text(Text::Literal("x")))
            .unwrap();
        let blocks = parse("a\n\n[^n]: b\n\nc\n");
        let separators: Vec<NodeRef> = blocks
            .root()
            .children()
            .filter(|node| matches!(node.kind(), EventKind::Separator { .. }))
            .collect();
        for after in [None, Some(x)] {
            assert_eq!(
                failed(document.insert_from(
                    root,
                    after,
                    separators.iter().copied(),
                    &InsertOptions::default()
                )),
                "InvalidNesting"
            );
        }
        assert_eq!(html(&document.view()), "x");
    });
    // A clone's strong after the strong of an inline document: no separator between them, so
    // detaching the first leaves a root that holds phrasing alone, which takes no block (#231).
    // The inline document is built from events, as an edit's session would normalize it.
    let document = build(vec![
        document_start(),
        EventKind::Start(Tag::Strong),
        EventKind::Text(Text::Literal("a")),
        EventKind::End(TagKind::Strong),
        EventKind::End(TagKind::Document),
    ]);
    let clone = document.clone();
    let copied = clone.root().first_child().unwrap();
    edit(document, |mut document| {
        let root = document.root_id();
        let strong = document.children(root).next().unwrap();
        document
            .insert_from(root, Some(strong), [copied], &InsertOptions::default())
            .unwrap();
        assert_eq!(document.view().node(root).unwrap().children().count(), 2);
        document.detach(strong).unwrap();
        assert_eq!(
            failed(document.append_child(root, EventKind::Rule)),
            "InvalidNesting"
        );
    });
    // Into an empty inline document too, where the first copy decides that the root holds
    // phrasing.
    let document = parse("");
    edit(document, |mut document| {
        let root = document.root_id();
        let source = parse("b *c*\n");
        let paragraph = source.root().first_child().unwrap();
        document
            .insert_from(root, None, paragraph.children(), &InsertOptions::default())
            .unwrap();
        assert_eq!(html(&document.view()), "b <em>c</em>");
    });
}

// A document of the events `kinds`, each with an empty span, built without normalizing them.
fn build(kinds: Vec<EventKind<'static>>) -> Document {
    let mut builder = DocumentBuilder::with_options(ParseOptions::gfm());
    builder
        .consume(
            &mut kinds.into_iter().map(|kind| Ok(Event { kind, span: 0..0 })),
            usize::MAX,
        )
        .unwrap();
    builder
        .finish(
            String::new(),
            base_markdown::MarkdownOptions::default(),
            unsettled,
        )
        .unwrap()
}

pub(crate) fn document_start() -> EventKind<'static> {
    EventKind::Start(Tag::Document {
        line_ending: None,
        frontmatter: None,
    })
}

// `source` parsed, its definitions and footnote definitions at the root detached in a session,
// and its tree then built as a document of its own (`as_built`), so that nothing binds the
// references and calls of them, which a commit, normalizing, would make text.
fn unbound(source: &str) -> Document<String> {
    detached_where(source, |view, id| {
        view.node(id).unwrap().parent() == Some(view.root())
    })
}

// Whether `document`, whose HTML is `expected`, is rebuilt by its own events, rendering the same.
fn rebuilds(document: &Document, events: Vec<Event<'_>>, expected: &str) {
    let mut builder = DocumentBuilder::new();
    builder
        .consume(&mut events.into_iter().map(Ok), usize::MAX)
        .unwrap();
    let rebuilt = builder
        .finish(
            document.source(),
            base_markdown::MarkdownOptions::default(),
            unsettled,
        )
        .unwrap();
    assert_eq!(html(&rebuilt), expected);
}

// `source` parsed, each node of its attached tree that is a definition or footnote definition
// and for which `accept` holds, given the session's view, detached in a session, and the tree then
// built as a document of its own (`as_built`).
pub(crate) fn detached_where(
    source: &str,
    accept: impl for<'id> Fn(View<'_, 'id>, NodeId<'id>) -> bool,
) -> Document<String> {
    edit(parse(source), |mut editor| {
        loop {
            let view = editor.view();
            let Some(id) = view
                .root()
                .descendants()
                .map(|node| node.id())
                .find(|&id| definition(view.node(id).unwrap().kind()) && accept(view, id))
            else {
                break;
            };
            editor.detach(id).unwrap();
        }
        as_built(editor.view())
    })
}

pub(crate) fn definition(kind: &EventKind<'_>) -> bool {
    matches!(
        kind,
        EventKind::Definition { .. } | EventKind::Start(Tag::FootnoteDefinition { .. })
    )
}
