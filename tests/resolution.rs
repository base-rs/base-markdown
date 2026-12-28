// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! Each query of a [`Resolution`], on the attached document and on a detached tree.

mod support;

use base_markdown::stream::{EventKind, Tag};
use base_markdown::{
    to_markdown_with_options, CompileOptions, Document, HeadingOptions, InsertOptions,
    MarkdownOptions, NodeId, NodeRef, ParseOptions, Resolution, ViewResolution,
};

fn parse(source: &str) -> Document {
    Document::parse(source.to_owned(), &ParseOptions::gfm()).unwrap()
}

fn find<'a>(root: NodeRef<'a>, accept: impl Fn(&EventKind<'_>) -> bool) -> NodeRef<'a> {
    root.descendants().find(|node| accept(node.kind())).unwrap()
}

fn is_link(kind: &EventKind<'_>) -> bool {
    matches!(kind, EventKind::Start(Tag::Link(_)))
}

fn is_quote(kind: &EventKind<'_>) -> bool {
    matches!(kind, EventKind::Start(Tag::BlockQuote))
}

fn rendered(resolution: &Resolution<'_>, node: NodeRef<'_>) -> String {
    let mut html = String::new();
    resolution
        .at(node)
        .unwrap()
        .render_node(&CompileOptions::gfm(), &mut html)
        .unwrap();
    html
}

// `rendered`, through the resolution of a session's view.
fn rendered_in_session(resolution: &ViewResolution<'_>, id: NodeId) -> String {
    let mut html = String::new();
    resolution
        .node(id)
        .unwrap()
        .render_node(&CompileOptions::gfm(), &mut html)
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
    let quote = find(root, is_quote);
    let resolution = document.resolve();
    assert!(core::ptr::eq(resolution.document(), &document));
    let inner = resolution.definition("A").unwrap();
    assert_eq!(resolution.definition("a"), Some(inner));
    let note = resolution.footnote_definition("N").unwrap();
    assert_eq!(resolution.at(note).unwrap().text_content(), "note");
    assert_eq!(resolution.definition("b"), None);
    assert_eq!(resolution.footnote_definition("M"), None);
    let link = find(quote, is_link);
    assert_eq!(
        resolution.at(link).unwrap().destination(),
        Some(("/inner", None))
    );
    let headings = resolution.headings(&HeadingOptions::default());
    assert_eq!(headings.len(), 1);
    assert_eq!(headings[0].text, "Title a");
    // A bound footnote call renders as its number, which is no text of the subtree's.
    assert_eq!(resolution.at(quote).unwrap().text_content(), "a ");
    // Detached, the block quote binds its own `a`, and calls no footnote definition. The
    // detached tree is read in the session, as its commit frees it, and so is the definition
    // that the attached document binds `a` to.
    document.edit(MarkdownOptions::default(), |mut editor| {
        let inner = editor.resolution().definition("a").unwrap().id();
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
        assert_eq!(
            resolution.node(link).unwrap().destination(),
            Some(("/inner", None))
        );
        let outer = resolution.definition("a").unwrap();
        assert_ne!(outer.id(), inner);
        let html = rendered_in_session(&resolution, quote);
        assert!(html.contains("href=\"/inner\""), "{}", html);
        assert!(html.contains("[^n]"), "{}", html);
        assert_eq!(resolution.node(quote).unwrap().text_content(), "a [^n]");
        // The events of a subtree start and end with it.
        let events: Vec<_> = resolution
            .node(quote)
            .unwrap()
            .subtree_events()
            .map(Result::unwrap)
            .collect();
        assert!(matches!(events[0].kind, EventKind::Start(Tag::BlockQuote)));
        assert!(matches!(
            events.last().unwrap().kind,
            EventKind::End(base_markdown::stream::TagKind::BlockQuote)
        ));
    });
}

/// Rendering and writing the whole document with a resolution give what the document's own
/// operations give.
#[test]
fn whole_document_queries_match_the_documents() {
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
    let root = resolution.at(document.root()).unwrap();
    assert_eq!(
        root.to_markdown_node(&markdown).unwrap(),
        to_markdown_with_options(&document, &markdown).unwrap()
    );
    assert_eq!(
        root.subtree_events()
            .map(Result::unwrap)
            .collect::<Vec<_>>(),
        document.events().map(Result::unwrap).collect::<Vec<_>>()
    );
}

/// A resolution resolves its own document's nodes and no other's, though the other is a copy, and
/// a session's resolution its session's nodes and no other session's, and by ID, as its view
/// reads it, only an ID that names a live node. A resolved node is `Copy`, and formats as its node.
#[test]
fn a_resolution_resolves_only_its_own_nodes() {
    let document = parse("[a]\n\n[a]: /u\n");
    let copy = document.clone();
    let resolution = document.resolve();
    assert!(resolution.at(find(document.root(), is_link)).is_some());
    assert!(resolution.at(copy.root()).is_none());
    assert!(resolution.at(find(copy.root(), is_link)).is_none());
    document
        .clone()
        .edit(MarkdownOptions::default(), |mut editor| {
            copy.edit(MarkdownOptions::default(), |other| {
                let resolution = editor.resolution();
                assert!(resolution.at(resolution.view().root()).is_some());
                assert!(resolution.at(other.view().root()).is_none());
                let root = resolution.view().root();
                assert_eq!(resolution.node(root.id()).unwrap().node(), root);
                let outside = parse(&"a\n\n".repeat(8))
                    .edit(MarkdownOptions::default(), |larger| {
                        larger.view().root().descendants().last().unwrap().id()
                    });
                assert!(resolution.node(outside).is_none());
                let resolved = resolution.node(root.id()).unwrap();
                fn cloned<T: Clone>(value: &T) -> T {
                    value.clone()
                }
                assert_eq!(cloned(&resolved).node(), root);
                assert_eq!(
                    format!("{:?}", resolved),
                    format!("ResolvedRef({:?})", root)
                );
            });
        });
}

/// A resolved node's destination and node borrow for the document's lifetime, not the
/// resolution's, so they outlive a resolution made for one read, and in a session a destination
/// lives as long as the borrow of the editor.
#[test]
fn a_destination_borrows_for_the_documents_lifetime() {
    let document = parse("[a]\n\n[a]: /u\n");
    let link = find(document.root(), is_link);
    let destination = {
        let resolution = document.resolve();
        resolution.at(link).unwrap().destination()
    };
    assert_eq!(destination, Some(("/u", None)));
    let node = {
        let resolution = document.resolve();
        resolution.at(link).unwrap().node()
    };
    assert_eq!(node, link);
    document
        .clone()
        .edit(MarkdownOptions::default(), |mut editor| {
            let resolution = editor.resolution();
            let mut nodes = resolution.view().root().descendants();
            let link = nodes.find(|node| is_link(node.kind())).unwrap();
            let destination = resolution.at(link).unwrap().destination();
            assert_eq!(destination, Some(("/u", None)));
        });
}

/// A fragment is read against the definitions of the tree that holds its parent, as the
/// resolution binds them: the attached document's for a node in it, and a detached tree's own
/// for a node in that, and copying it in keeps each reference a name.
#[test]
fn parse_children_reads_against_the_tree_of_the_parent() {
    let document = parse("p\n\n> q\n>\n> [d]: /detached\n\n[a]: /attached\n");
    // The detached tree is read in the session, as its commit frees it.
    let document = document.edit(MarkdownOptions::default(), |mut editor| {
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
        let attached = resolution
            .node(paragraph)
            .unwrap()
            .parse_children("[a] [d]")
            .unwrap();
        let detached = resolution
            .node(inner)
            .unwrap()
            .parse_children("[a] [d]")
            .unwrap();
        let links = |fragment: &Document| {
            fragment
                .root()
                .descendants()
                .filter(|node| is_link(node.kind()))
                .count()
        };
        assert_eq!(links(&attached), 1);
        assert_eq!(links(&detached), 1);
        // Copied in, the reference keeps its name, which binds where it lands.
        editor.extract_children(paragraph).unwrap();
        editor
            .insert_from(
                paragraph,
                None,
                attached.root().children(),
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
        let resolution = view.resolve();
        assert_eq!(
            resolution.node(link).unwrap().destination(),
            Some(("/attached", None))
        );
        // A session's view writes no Markdown, so the document is written once committed, where the
        // link is found again in its paragraph, the first block.
        editor.commit()
    });
    let resolution = document.resolve();
    let link = find(document.root().first_child().unwrap(), is_link);
    assert_eq!(
        resolution.at(link).unwrap().destination(),
        Some(("/attached", None))
    );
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
    let outer = find(root, |kind| {
        matches!(kind, EventKind::Start(Tag::FootnoteDefinition { .. }))
    });
    let inner = outer
        .descendants()
        .skip(1)
        .find(|node| {
            matches!(
                node.kind(),
                EventKind::Start(Tag::FootnoteDefinition { .. })
            )
        })
        .unwrap();
    let paragraph = outer.first_child().unwrap();
    assert_eq!(document.resolve().footnote_definition("A"), Some(inner));
    let attached = rendered(&document.resolve(), paragraph);
    assert!(attached.contains("inner"), "{}", attached);
    // The detached tree is read in the session, as its commit frees it.
    document.edit(MarkdownOptions::default(), |mut editor| {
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
    });
}
