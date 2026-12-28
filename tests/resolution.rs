// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! Each query of a [`Resolution`], on the attached document and on a detached tree.

use base_markdown::stream::{EventKind, StreamError, Tag};
use base_markdown::{
    to_markdown_node, to_markdown_with_options, CompileOptions, Document, HeadingOptions,
    InsertOptions, MarkdownOptions, NodeId, ParseOptions, Resolution, ViewResolution,
};

fn parse(source: &str) -> Document {
    Document::parse(source.to_owned(), &ParseOptions::gfm()).unwrap()
}

fn find(document: &Document, root: NodeId, accept: impl Fn(&EventKind<'_>) -> bool) -> NodeId {
    document
        .descendants(root)
        .find(|&id| accept(&document.node(id).unwrap().kind))
        .unwrap()
}

fn is_link(kind: &EventKind<'_>) -> bool {
    matches!(kind, EventKind::Start(Tag::Link(_)))
}

fn is_quote(kind: &EventKind<'_>) -> bool {
    matches!(kind, EventKind::Start(Tag::BlockQuote))
}

fn rendered(resolution: &Resolution<'_>, id: NodeId) -> String {
    let mut html = String::new();
    resolution
        .render_node(id, &CompileOptions::gfm(), &mut html)
        .unwrap();
    html
}

// `rendered`, through the resolution of a session's view.
fn rendered_in_session(resolution: &ViewResolution<'_>, id: NodeId) -> String {
    let mut html = String::new();
    resolution
        .render_node(id, &CompileOptions::gfm(), &mut html)
        .unwrap();
    html
}

/// One resolution answers every query of an unchanged document, the attached document's lookups
/// by label and identifier, and each reference's destination in the tree that holds it, which for
/// a detached tree is its own definitions alone.
#[test]
fn queries_bind_in_the_tree_that_holds_each_node() {
    let document = parse(
        "# Title [a]\n\n> [a] [^n]\n>\n> [a]: /inner\n\n[a] [^n]\n\n[a]: /outer\n\n[^n]: note\n",
    );
    let root = document.root();
    let quote = find(&document, root, is_quote);
    let resolution = document.resolve();
    assert!(core::ptr::eq(resolution.document(), &document));
    let inner = resolution.definition("A").unwrap();
    assert_eq!(resolution.definition("a"), Some(inner));
    let note = resolution.footnote_definition("N").unwrap();
    assert_eq!(resolution.text_content(note), "note");
    assert_eq!(resolution.definition("b"), None);
    assert_eq!(resolution.footnote_definition("M"), None);
    let link = find(&document, quote, is_link);
    assert_eq!(resolution.destination(link), Some(("/inner", None)));
    let headings = resolution.headings(&HeadingOptions::default());
    assert_eq!(headings.len(), 1);
    assert_eq!(headings[0].text, "Title a");
    // A bound footnote call renders as its number, which is no text of the subtree's.
    assert_eq!(resolution.text_content(quote), "a ");
    // Detached, the block quote binds its own `a`, and calls no footnote definition. The
    // detached tree is read in the session, as its commit frees it.
    let mut editor = document.edit(MarkdownOptions::default());
    let quote = editor
        .view()
        .root()
        .descendants()
        .find(|node| is_quote(node.kind()))
        .unwrap();
    let link = quote
        .descendants()
        .find(|node| is_link(node.kind()))
        .unwrap()
        .id();
    let quote = quote.id();
    editor.detach(quote).unwrap();
    let view = editor.view();
    let resolution = view.resolve();
    assert_eq!(resolution.destination(link), Some(("/inner", None)));
    let outer = resolution.definition("a").unwrap();
    assert_ne!(outer, inner);
    let html = rendered_in_session(&resolution, quote);
    assert!(html.contains("href=\"/inner\""), "{}", html);
    assert!(html.contains("[^n]"), "{}", html);
    assert_eq!(resolution.text_content(quote), "a [^n]");
    // The events of a subtree start and end with it.
    let events: Vec<_> = resolution
        .subtree_events(quote)
        .map(Result::unwrap)
        .collect();
    assert!(matches!(events[0].kind, EventKind::Start(Tag::BlockQuote)));
    assert!(matches!(
        events.last().unwrap().kind,
        EventKind::End(base_markdown::stream::TagKind::BlockQuote)
    ));
}

/// Rendering and writing the whole document with a resolution give what the document's own
/// operations give, and a node that is not in the arena gives nothing or is rejected.
#[test]
fn whole_document_queries_match_the_documents_and_invalid_ids_are_rejected() {
    let document =
        parse("# h\n\n[a] [b][] x[^n]\n\n- [ ] item\n\n| a |\n| - |\n| b |\n\n[a]: /1\n\n[b]: /2 \"t\"\n\n[^n]: note\n");
    let resolution = document.resolve();
    let options = CompileOptions::gfm();
    let mut expected = String::new();
    document.render_html(&options, &mut expected).unwrap();
    let mut html = String::new();
    resolution.render_html(&options, &mut html).unwrap();
    assert_eq!(html, expected);
    let markdown = MarkdownOptions::default();
    assert_eq!(
        resolution.to_markdown(&markdown).unwrap(),
        to_markdown_with_options(&document, &markdown).unwrap()
    );
    assert_eq!(
        to_markdown_node(&resolution, document.root(), &markdown).unwrap(),
        to_markdown_with_options(&document, &markdown).unwrap()
    );
    assert_eq!(
        resolution
            .subtree_events(document.root())
            .map(Result::unwrap)
            .collect::<Vec<_>>(),
        document.events().map(Result::unwrap).collect::<Vec<_>>()
    );
    // An ID from a larger arena is in none of this document's trees.
    let larger = parse(&"a\n\n".repeat(50));
    let outside = larger.descendants(larger.root()).last().unwrap();
    assert!(document.node(outside).is_none());
    assert_eq!(resolution.destination(outside), None);
    assert_eq!(resolution.text_content(outside), "");
    assert_eq!(resolution.subtree_events(outside).count(), 0);
    let mut output = String::new();
    assert!(matches!(
        resolution.render_node(outside, &options, &mut output),
        Err(StreamError::InvalidRange)
    ));
    assert!(output.is_empty());
    assert!(matches!(
        resolution.parse_children(outside, "x"),
        Err(StreamError::InvalidRange)
    ));
}

/// A fragment is read against the definitions of the tree that holds its parent, as the
/// resolution binds them: the attached document's for a node in it, and a detached tree's own
/// for a node in that, and copying it in keeps each reference a name.
#[test]
fn parse_children_reads_against_the_tree_of_the_parent() {
    let document = parse("p\n\n> q\n>\n> [d]: /detached\n\n[a]: /attached\n");
    // The detached tree is read in the session, as its commit frees it.
    let mut editor = document.edit(MarkdownOptions::default());
    let root = editor.view().root().id();
    let paragraph = editor
        .view()
        .node(root)
        .unwrap()
        .children()
        .next()
        .unwrap()
        .id();
    let quote = editor
        .view()
        .root()
        .descendants()
        .find(|node| is_quote(node.kind()))
        .unwrap()
        .id();
    let inner = editor
        .view()
        .node(quote)
        .unwrap()
        .children()
        .next()
        .unwrap()
        .id();
    editor.detach(quote).unwrap();
    let view = editor.view();
    let resolution = view.resolve();
    let attached = resolution.parse_children(paragraph, "[a] [d]").unwrap();
    let detached = resolution.parse_children(inner, "[a] [d]").unwrap();
    let links = |fragment: &Document| {
        fragment
            .descendants(fragment.root())
            .filter(|&id| is_link(&fragment.node(id).unwrap().kind))
            .count()
    };
    assert_eq!(links(&attached), 1);
    assert_eq!(links(&detached), 1);
    // Copied in, the reference keeps its name, which binds where it lands.
    editor.extract_children(paragraph).unwrap();
    let children: Vec<NodeId> = attached.children(attached.root()).collect();
    editor
        .insert_from(
            paragraph,
            None,
            &attached,
            children,
            &InsertOptions::default(),
        )
        .unwrap();
    let view = editor.view();
    let link = view
        .node(paragraph)
        .unwrap()
        .descendants()
        .find(|node| is_link(node.kind()))
        .map(|node| node.id())
        .unwrap();
    assert_eq!(view.resolve().destination(link), Some(("/attached", None)));
    // A session's view writes no Markdown, so the document is written once committed.
    let document = editor.commit();
    let resolution = document.resolve();
    let link = find(&document, paragraph, is_link);
    assert_eq!(resolution.destination(link), Some(("/attached", None)));
    assert_eq!(
        resolution.to_markdown(&MarkdownOptions::default()).unwrap(),
        "[a] \\[d]\n\n[a]: /attached\n"
    );
}

/// A tree whose root is a footnote definition binds by the order rule as any tree does (contract
/// 2.2): a footnote definition of the root's identifier nested in it ends first, so it binds, and
/// a call in the root's paragraph renders with it, detached as attached.
#[test]
fn a_footnote_definition_root_binds_by_the_order_rule() {
    let document = parse("x [^a]\n\n[^a]: outer [^a]\n\n    [^a]: inner\n");
    let root = document.root();
    let outer = find(&document, root, |kind| {
        matches!(kind, EventKind::Start(Tag::FootnoteDefinition { .. }))
    });
    let inner = document
        .descendants(outer)
        .skip(1)
        .find(|&id| {
            matches!(
                document.node(id).unwrap().kind,
                EventKind::Start(Tag::FootnoteDefinition { .. })
            )
        })
        .unwrap();
    let paragraph = document.children(outer).next().unwrap();
    assert_eq!(document.resolve().footnote_definition("A"), Some(inner));
    let attached = rendered(&document.resolve(), paragraph);
    assert!(attached.contains("inner"), "{}", attached);
    // The detached tree is read in the session, as its commit frees it.
    let mut editor = document.edit(MarkdownOptions::default());
    let outer = editor
        .view()
        .root()
        .descendants()
        .find(|node| {
            matches!(
                node.kind(),
                EventKind::Start(Tag::FootnoteDefinition { .. })
            )
        })
        .unwrap();
    let paragraph = outer.children().next().unwrap().id();
    let outer = outer.id();
    editor.detach(outer).unwrap();
    assert_eq!(
        rendered_in_session(&editor.view().resolve(), paragraph),
        attached
    );
}
