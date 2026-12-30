// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

// `ResolvedRef::parse_children` reads Markdown as a node's children, which `insert_from` copies in
// (#121).

mod support;
use support::fixture::ReplaceChildren;

use base_markdown::{
    stream::{EventKind, StreamError, Tag, Target, Text},
    CompileOptions, Document, Editor, NodeId, NodeRef, NodeSyntax, ParseOptions, ReferenceKind,
};
use support::fixture::canonical;
use support::fixture::to_markdown;
use support::linear::timed;
use support::session::{edit, normalize_and_commit, Read, Tree};

fn gfm() -> ParseOptions {
    ParseOptions::gfm()
}

fn parse(source: &str) -> Document {
    Document::parse(source.to_owned(), &gfm()).unwrap()
}

fn rendered(document: &impl Tree) -> String {
    document.html_with(&CompileOptions::gfm())
}

/// The tree of `editor`'s session as `canonical` describes it, before the commit normalizes the
/// tree.
fn canonical_in(editor: &Editor<'_>) -> Vec<String> {
    support::fixture::canonical_of_view(editor.view())
}

/// Normalize `document`, serialize it, and assert that it reads back as the same tree and HTML
/// and is written the same again. Returns the Markdown.
fn reads_back(document: Document) -> String {
    let document = support::normalized(document);
    let markdown = to_markdown(&document).unwrap();
    let reparsed = support::normalized(Document::parse(markdown.as_str(), &gfm()).unwrap());
    assert_eq!(canonical(&reparsed), canonical(&document), "{markdown:?}");
    assert_eq!(rendered(&reparsed), rendered(&document), "{markdown:?}");
    assert_eq!(to_markdown(&reparsed).unwrap(), markdown);
    markdown
}

/// Replace the children of each parent with what its Markdown reads as there, as pasting over
/// them would: every parent's children are extracted first, then every fragment is read with one
/// `Resolution`, as the edits that copy them in end its borrow, so the fragments read against the
/// document without any of the replaced children. A `Resolution` takes time linear in the
/// document to build, so the per-call bound that the timing tests check is the parse given one,
/// and the copy.
fn replace_each<'id>(editor: &mut Editor<'id>, edits: &[(NodeId<'id>, &str)]) {
    for &(parent, _) in edits {
        editor.extract_children(parent).unwrap();
    }
    let fragments: Vec<Document> = {
        let resolution = editor.resolution();
        edits
            .iter()
            .map(|&(parent, markdown)| {
                resolution
                    .node(parent)
                    .unwrap()
                    .parse_children(markdown)
                    .unwrap()
            })
            .collect()
    };
    for (&(parent, _), fragment) in edits.iter().zip(&fragments) {
        copy_in(editor, parent, fragment);
    }
}

/// Replace the children of `parent` with a copy of `fragment`'s.
fn copy_in<'id>(editor: &mut Editor<'id>, parent: NodeId<'id>, fragment: &Document) {
    editor.extract_children(parent).unwrap();
    let children = fragment.root().children();
    editor
        .insert_from(
            parent,
            None,
            children,
            &base_markdown::InsertOptions::default(),
        )
        .unwrap();
}

fn kinds<B, S: AsRef<str>>(parent: NodeRef<'_, B, S>) -> Vec<String> {
    parent
        .descendants()
        .skip(1)
        .map(|node| format!("{:?}", node.kind()))
        .collect()
}

/// Where each link of the tree, in document order, leads, bound references included, and
/// `unbound` for a reference that nothing binds.
fn destinations(document: &impl Tree) -> Vec<String> {
    document
        .root_node()
        .descendants()
        .filter_map(|node| match node.kind() {
            EventKind::Start(Tag::Link(_)) => Some(
                document
                    .destination(node)
                    .unwrap_or_else(|| "unbound".to_owned()),
            ),
            _ => None,
        })
        .collect()
}

fn footnote_references(document: &impl Tree) -> usize {
    document
        .root_node()
        .descendants()
        .filter(|node| matches!(node.kind(), EventKind::FootnoteReference { .. }))
        .count()
}

#[test]
fn a_paragraph_takes_the_parsed_phrasing_of_its_new_content() {
    let document = parse("Old *text*.\n\nNext.\n");
    let document = edit(document, |mut editor| {
        let paragraph = editor.children(editor.root_id()).next().unwrap();
        let old: Vec<_> = editor.children(paragraph).collect();
        editor
            .replace_children(paragraph, "Visit www.google.com for more details.")
            .unwrap();
        let view = editor.view();
        let link = view.children(paragraph).nth(1).unwrap();
        assert_eq!(destinations(&view), ["https://www.google.com"]);
        assert_eq!(
            view.syntax(link),
            Some(NodeSyntax::Link {
                form: base_markdown::LinkForm::Bare
            })
        );
        // The replaced children are detached and keep their IDs, until the commit leaves them
        // behind.
        for &id in &old {
            assert_eq!(view.node(id).unwrap().parent(), None);
        }
        normalize_and_commit(editor)
    });
    assert_eq!(
        reads_back(document),
        "Visit www.google.com for more details.\n\nNext.\n"
    );
}

#[test]
fn every_container_that_holds_phrasing_reads_a_paragraphs_content() {
    let source = "# Heading\n\n*a* **b** ~~c~~ [d](/d) ![e](/e)\n\n| f |\n| - |\n| g |\n";
    let containers: [fn(&EventKind<'_>) -> bool; 7] = [
        |kind| matches!(kind, EventKind::Start(Tag::Heading(_))),
        |kind| matches!(kind, EventKind::Start(Tag::Paragraph { .. })),
        |kind| matches!(kind, EventKind::Start(Tag::Emphasis)),
        |kind| matches!(kind, EventKind::Start(Tag::Strong)),
        |kind| matches!(kind, EventKind::Start(Tag::Delete)),
        |kind| matches!(kind, EventKind::Start(Tag::Link { .. })),
        |kind| matches!(kind, EventKind::Start(Tag::TableCell)),
    ];
    for container in containers {
        let document = parse(source);
        edit(document, |mut editor| {
            let parent = editor.find(container).id();
            editor
                .replace_children(parent, "  x _y_ `z` <b>h</b> \\* &amp;  ")
                .unwrap();
            let view = editor.view();
            // Link text is read as written in a link, where whitespace at its edges stays.
            let link = matches!(
                view.node(parent).unwrap().kind(),
                EventKind::Start(Tag::Link { .. })
            );
            assert_eq!(
                view.resolve().node(parent).unwrap().text_content(),
                if link {
                    "  x y z <b>h</b> * &  "
                } else {
                    "x y z <b>h</b> * &"
                },
                "{:?}",
                view.node(parent).unwrap().kind()
            );
            reads_back(normalize_and_commit(editor));
        });
    }
    // An image's alternative text is written as plain text.
    let document = parse(source);
    edit(document, |mut editor| {
        let image = editor
            .find(|kind| matches!(kind, EventKind::Start(Tag::Image { .. })))
            .id();
        editor.replace_children(image, "x &amp; y").unwrap();
        assert_eq!(
            editor.view().resolve().node(image).unwrap().text_content(),
            "x & y"
        );
        reads_back(normalize_and_commit(editor));
    });
}

/// A fragment is exactly its tree, as every document outside a session is (contract 1.1): what
/// held a phrasing fragment's content while it was read is left behind, so its arena holds no
/// detached tree and no freed slot.
#[test]
fn a_fragment_is_exactly_its_tree() {
    let source = "# Heading\n\n*a* [d](/d)\n\n> q\n\n| f |\n| - |\n| g |\n";
    let containers: [fn(&EventKind<'_>) -> bool; 5] = [
        |kind| matches!(kind, EventKind::Start(Tag::Document { .. })),
        |kind| matches!(kind, EventKind::Start(Tag::BlockQuote)),
        |kind| matches!(kind, EventKind::Start(Tag::Paragraph { .. })),
        |kind| matches!(kind, EventKind::Start(Tag::Link { .. })),
        |kind| matches!(kind, EventKind::Start(Tag::TableCell)),
    ];
    let document = parse(source);
    for container in containers {
        let parent = document.find(container);
        let resolution = document.resolve();
        let fragment = resolution
            .at(parent)
            .unwrap()
            .parse_children("x *y*")
            .unwrap();
        // Each slot holds a node of the root's tree, so none holds a detached or freed one.
        let slots = fragment.slots().len();
        let tree = fragment.root().descendants().count();
        assert_eq!(slots, tree, "{:?}", parent.kind());
    }
}

#[test]
fn a_container_that_holds_phrasing_rejects_block_syntax_and_is_left_unchanged() {
    for fragment in [
        "# h",
        "a\n\nb",
        "- x",
        "1. x",
        "a\n===",
        "a\n---",
        "[a]: /b",
        "[^a]: b",
        "    code",
        "```\ncode\n```",
        "> q",
        "***",
        "<div>\n",
        "| a |\n| - |",
        "---\nk: v\n---\n",
    ] {
        let document = parse("Some *old* text.\n");
        edit(document, |mut editor| {
            let paragraph = editor.children(editor.root_id()).next().unwrap();
            let before = kinds(editor.view().root());
            assert!(
                matches!(
                    editor.replace_children(paragraph, fragment),
                    Err(StreamError::InvalidNesting)
                ),
                "{:?}",
                fragment
            );
            let view = editor.view();
            assert_eq!(kinds(view.root()), before);
            // A session in which no edit succeeded gives the document back as it was.
            let document = editor.commit();
            assert_eq!(kinds(document.root()), before);
            assert_eq!(to_markdown(&document).unwrap(), "Some *old* text.\n");
        });
    }
}

#[test]
fn a_fragment_of_nothing_empties_the_parent() {
    for fragment in ["", "\n\n", "  \n \n"] {
        let document = parse("A [*b*](/c).\n\n> Quote.\n");
        edit(document, |mut editor| {
            let link = editor
                .find(|kind| matches!(kind, EventKind::Start(Tag::Link { .. })))
                .id();
            editor.replace_children(link, fragment).unwrap();
            assert_eq!(editor.view().children(link).count(), 0);
            let quote = editor
                .view()
                .find(|kind| matches!(kind, EventKind::Start(Tag::BlockQuote)))
                .id();
            editor.replace_children(quote, fragment).unwrap();
            assert_eq!(editor.view().children(quote).count(), 0);
            reads_back(normalize_and_commit(editor));
        });
    }
}

#[test]
fn every_container_that_holds_blocks_reads_blocks() {
    let source = "> Quote.\n\n- Item.\n\nCall.[^n]\n\n[^n]: Note.\n";
    let fragment = "# Title\n\nText with `code`.\n\n- a\n- b\n\n```rust\nfn main() {}\n```\n";
    let containers: [fn(&EventKind<'_>) -> bool; 4] = [
        |kind| matches!(kind, EventKind::Start(Tag::Document { .. })),
        |kind| matches!(kind, EventKind::Start(Tag::BlockQuote)),
        |kind| matches!(kind, EventKind::Start(Tag::Item { .. })),
        |kind| matches!(kind, EventKind::Start(Tag::FootnoteDefinition { .. })),
    ];
    for container in containers {
        let document = parse(source);
        edit(document, |mut editor| {
            let parent = editor.find(container).id();
            editor.replace_children(parent, fragment).unwrap();
            let view = editor.view();
            let blocks: Vec<_> = view
                .children(parent)
                .map(|id| view.node(id).unwrap().kind().clone())
                .filter(|kind| !matches!(kind, EventKind::Separator { .. }))
                .collect();
            assert!(matches!(
                blocks.as_slice(),
                [
                    EventKind::Start(Tag::Heading(1)),
                    EventKind::Start(Tag::Paragraph { .. }),
                    EventKind::Start(Tag::List { .. }),
                    EventKind::CodeBlock { .. },
                ]
            ));
            reads_back(normalize_and_commit(editor));
        });
    }
}

#[test]
fn lists_tables_and_their_parts_and_leaves_are_rejected() {
    let document = parse("- a\n\n| b |\n| - |\n| c |\n");
    edit(document, |mut editor| {
        let before = kinds(editor.view().root());
        let containers: [fn(&EventKind<'_>) -> bool; 5] = [
            |kind| matches!(kind, EventKind::Start(Tag::List { .. })),
            |kind| matches!(kind, EventKind::Start(Tag::Table { .. })),
            |kind| matches!(kind, EventKind::Start(Tag::TableHead)),
            |kind| matches!(kind, EventKind::Start(Tag::TableBody)),
            |kind| matches!(kind, EventKind::Start(Tag::TableRow)),
        ];
        for container in containers {
            let parent = editor.view().find(container).id();
            assert!(matches!(
                editor.replace_children(parent, "- x"),
                Err(StreamError::InvalidNesting)
            ));
        }
        let text = editor
            .view()
            .find(|kind| matches!(kind, EventKind::Text(_)))
            .id();
        assert!(matches!(
            editor.replace_children(text, "x"),
            Err(StreamError::Unbalanced)
        ));
        let view = editor.view();
        assert_eq!(kinds(view.root()), before);
    });
}

#[test]
fn references_and_footnote_calls_resolve_against_the_documents_definitions() {
    let document = parse("Old.\n\n[r]: /u \"t\"\n\n[^n]: Note.\n");
    edit(document, |mut editor| {
        let paragraph = editor.children(editor.root_id()).next().unwrap();
        editor
            .replace_children(
                paragraph,
                "[x][R], [r][], [r], [y][missing], [^n] and [^missing].",
            )
            .unwrap();
        let view = editor.view();
        assert_eq!(destinations(&view), ["/u", "/u", "/u"]);
        assert_eq!(footnote_references(&view), 1);
        let link = view.find(|kind| matches!(kind, EventKind::Start(Tag::Link { .. })));
        // A reference is stored by its name, as in a parsed document.
        assert!(matches!(
            link.kind(),
            EventKind::Start(Tag::Link(Target::Reference(reference)))
                if reference.kind == ReferenceKind::Full
                    && reference.label.resolve(view.source()).ok() == Some("R")
        ));
        assert_eq!(
            reads_back(normalize_and_commit(editor)),
            "[x][R], [r][], [r], \\[y]\\[missing], [^n] and \\[^missing].\n\n[r]: /u \"t\"\n\n[^n]: Note.\n"
        );
    });
}

#[test]
fn a_fragment_without_definitions_or_references_needs_no_definitions() {
    let document = parse("Old.\n\n[r]: /u\n");
    edit(document, |mut editor| {
        let paragraph = editor.children(editor.root_id()).next().unwrap();
        editor.replace_children(paragraph, "r] x").unwrap();
        assert_eq!(
            editor
                .view()
                .resolve()
                .node(paragraph)
                .unwrap()
                .text_content(),
            "r] x"
        );
    });
}

#[test]
fn a_footnote_call_inside_a_link_stays_text_as_the_parser_leaves_it() {
    // The parser reads the call and leaves the link's brackets text instead.
    let whole = parse("[a [^n]](/u)\n\n[^n]: Note.\n");
    assert_eq!(footnote_references(&whole), 1);
    assert!(destinations(&whole).is_empty());
    let document = parse("[a *b*](/u)\n\n[^n]: Note.\n");
    edit(document, |mut editor| {
        let link = editor
            .find(|kind| matches!(kind, EventKind::Start(Tag::Link { .. })))
            .id();
        editor.replace_children(link, "[^n] d").unwrap();
        assert_eq!(footnote_references(&editor.view()), 0);
        reads_back(normalize_and_commit(editor));
    });
    // Deeper in a link, the parent alone decides how the fragment is read, so that the edit climbs
    // no ancestors: the call is read, which the renderer writes as text, and the commit makes it
    // that text (`UnbindFootnoteCall`, contract 1.2, 5.4), decided by the maintainer on
    // 2026-12-30.
    let document = parse("[a *b*](/u)\n\n[^n]: Note.\n");
    let document = edit(document, |mut editor| {
        let emphasis = editor
            .find(|kind| matches!(kind, EventKind::Start(Tag::Emphasis)))
            .id();
        editor.replace_children(emphasis, "c [^n]").unwrap();
        assert_eq!(footnote_references(&editor.view()), 1);
        editor.commit()
    });
    assert_eq!(footnote_references(&document), 0);
    assert!(support::round_trip::html(&document)
        .starts_with("<p><a href=\"/u\">a <em>c [^n]</em></a></p>"));
    assert_eq!(
        support::round_trip::assert_repaired_and_written(document),
        "[a *c \\[^n\\]*](/u)\n\n[^n]: Note.\n"
    );
}

/// The parent alone decides how a fragment is read in a cell too: deeper in a cell, as in its
/// emphasis, it is read as a paragraph's phrasing, so `` `a\|b` `` gives code `a\|b`, which a
/// cell has no spelling for, so the commit puts a space before the `|` (`SpaceCellCodePipe`,
/// contract 1.2), decided by the maintainer on 2026-12-30.
#[test]
fn a_fragment_deeper_in_a_cell_is_read_as_a_paragraphs() {
    let document = Document::parse("| *x* |\n| - |\n".to_owned(), &ParseOptions::gfm()).unwrap();
    let document = edit(document, |mut editor| {
        let emphasis = editor
            .find(|kind| matches!(kind, EventKind::Start(Tag::Emphasis)))
            .id();
        editor.replace_children(emphasis, "`a\\|b`").unwrap();
        let view = editor.view();
        let code = view.children(emphasis).next().unwrap();
        assert!(matches!(
            &view.node(code).unwrap().kind(),
            EventKind::Code { value, .. } if value.resolve(view.source()).ok() == Some("a\\|b")
        ));
        editor.commit()
    });
    let code = document.find(|kind| matches!(kind, EventKind::Code { .. }));
    assert!(matches!(
        code.kind(),
        EventKind::Code { value, .. } if value.resolve(document.source()).ok() == Some("a\\ |b")
    ));
    support::round_trip::assert_repaired_and_written(document);
    // Read in the cell itself, the same fragment is the cell's code `a|b`.
    let document = Document::parse("| *x* |\n| - |\n".to_owned(), &ParseOptions::gfm()).unwrap();
    edit(document, |mut editor| {
        let cell = editor
            .find(|kind| matches!(kind, EventKind::Start(Tag::TableCell)))
            .id();
        editor.replace_children(cell, "`a\\|b`").unwrap();
        let view = editor.view();
        let code = view.children(cell).next().unwrap();
        assert!(matches!(
            &view.node(code).unwrap().kind(),
            EventKind::Code { value, .. } if value.resolve(view.source()).ok() == Some("a|b")
        ));
    });
    // An image outside a link can hold a call.
    let document = parse("![a](/u)\n\n[^n]: Note.\n");
    edit(document, |mut editor| {
        let image = editor
            .find(|kind| matches!(kind, EventKind::Start(Tag::Image { .. })))
            .id();
        editor.replace_children(image, "b [^n]").unwrap();
        assert_eq!(footnote_references(&editor.view()), 1);
    });
}

#[test]
fn a_block_fragments_definitions_bind_for_the_rest_of_the_document() {
    let source =
        "[r]: /before\n\n[x][old] [y][s]\n\n> Old [x][old].\n>\n> [old]: /old\n\n[^n]: Note.\n";
    let document = parse(source);
    edit(document, |mut editor| {
        let quote = editor
            .find(|kind| matches!(kind, EventKind::Start(Tag::BlockQuote)))
            .id();
        // `[y][s]` was text, and stays text: being a name, it does not become a reference by an edit.
        editor
            .replace_children(
                quote,
                "[a][r] [b][s] [c][old] [^n]\n\n[s]: /own-s\n[old]: /new-old\n",
            )
            .unwrap();
        // A definition outside the parent binds, the fragment's own bind, and so do they the
        // reference before the parent, as a definition among the replaced children no longer does.
        assert_eq!(
            destinations(&editor.view()),
            ["/new-old", "/before", "/own-s", "/new-old"]
        );
        assert_eq!(footnote_references(&editor.view()), 1);
        reads_back(normalize_and_commit(editor));
    });
}

/// A fragment can define a label or footnote identifier that the document defines outside the
/// replaced children, or define one twice, in an attached tree or a detached one: the first
/// definition in document order binds it (contract 2.2), and the others are copies.
#[test]
fn a_fragment_can_define_a_label_again_and_the_first_binds() {
    let source = "[r]: /before\n\n> Old.\n>\n> [old]: /old\n\n[^n]: After.\n";
    for (fragment, label, footnote, bound) in [
        ("[r]: /own\n", "r", false, "/before"),
        ("[R]: /own\n", "r", false, "/before"),
        ("Call.[^n]\n\n[^n]: Own.\n", "N", true, "Own."),
        ("[s]: /one\n[s]: /two\n", "s", false, "/one"),
        ("[^m]: One.\n\n[^m]: Two.\n", "M", true, "One."),
        ("> [r]: /deep\n", "r", false, "/before"),
    ] {
        let document = parse(source);
        edit(document, |mut editor| {
            let quote = editor
                .find(|kind| matches!(kind, EventKind::Start(Tag::BlockQuote)))
                .id();
            editor.replace_children(quote, fragment).unwrap();
            let view = editor.view();
            let resolution = view.resolve();
            let found = if footnote {
                let node = resolution.footnote_definition(label).unwrap();
                resolution.at(node).unwrap().text_content()
            } else {
                match resolution.definition(label).unwrap().kind() {
                    EventKind::Definition { destination, .. } => {
                        destination.resolve(view.source()).unwrap().to_owned()
                    }
                    _ => unreachable!(),
                }
            };
            assert_eq!(found, bound, "{:?}", fragment);
            reads_back(normalize_and_commit(editor));
        });
    }
    let document = parse(source);
    edit(document, |mut editor| {
        let quote = editor
            .find(|kind| matches!(kind, EventKind::Start(Tag::BlockQuote)))
            .id();
        editor.replace_children(quote, "[old]: /again\n").unwrap();
        editor.detach(quote).unwrap();
        let inner = editor
            .append_child(quote, EventKind::Start(Tag::BlockQuote))
            .unwrap();
        editor
            .replace_children(inner, "[old]: /one\n\n[old]: /two\n")
            .unwrap();
        // The detached tree is read in the session, as its commit leaves it behind.
        assert_eq!(editor.view().descendants(quote).count(), 5);
    });
}

#[test]
fn an_existing_reference_binds_to_the_definition_that_replaces_its_own() {
    let document = parse("[x][r]\n\n> [r]: /a\n");
    edit(document, |mut editor| {
        let quote = editor
            .find(|kind| matches!(kind, EventKind::Start(Tag::BlockQuote)))
            .id();
        editor.replace_children(quote, "[r]: /b").unwrap();
        assert_eq!(destinations(&editor.view()), ["/b"]);
        assert_eq!(
            reads_back(normalize_and_commit(editor)),
            "[x][r]\n\n> [r]: /b\n"
        );
    });
}

#[test]
fn frontmatter_is_never_read_and_the_documents_own_is_kept() {
    let mut options = gfm();
    options.frontmatter = true;
    let document = Document::parse("---\nk: v\n---\n\nOld.\n".to_owned(), &options).unwrap();
    edit(document, |mut editor| {
        let root = editor.root_id();
        editor
            .replace_children(root, "---\ntitle: x\n---\n")
            .unwrap();
        let view = editor.view();
        assert_eq!(view.frontmatter(), Some("k: v\n"));
        let blocks: Vec<_> = view
            .children(root)
            .map(|id| view.node(id).unwrap().kind().clone())
            .filter(|kind| !matches!(kind, EventKind::Separator { .. }))
            .collect();
        assert!(matches!(
            blocks.as_slice(),
            [EventKind::Rule, EventKind::Start(Tag::Heading(2))]
        ));
        // The tree as the edit leaves it, which a session's view writes no Markdown of, so the
        // committed document is written.
        let edited = canonical_in(&editor);
        let document = editor.commit();
        assert_eq!(document.frontmatter(), Some("k: v\n"));
        let markdown = to_markdown(&document).unwrap();
        let reparsed = Document::parse(markdown.as_str(), &options).unwrap();
        assert_eq!(canonical(&reparsed), edited, "{markdown:?}");
        assert_eq!(canonical(&reparsed), canonical(&document), "{markdown:?}");
    });
}

#[test]
fn an_item_and_its_paragraphs_follow_the_lists_tightness() {
    let document = parse("- a\n- b\n");
    edit(document, |mut editor| {
        let item = editor
            .find(|kind| matches!(kind, EventKind::Start(Tag::Item { .. })))
            .id();
        editor.replace_children(item, "c").unwrap();
        assert_eq!(
            rendered(&editor.view()),
            "<ul>\n<li>c</li>\n<li>b</li>\n</ul>\n"
        );
        editor.replace_children(item, "c\n\n```\nd\n```").unwrap();
        // The item now ends in a code block, so its closing tag is on a line of its own.
        assert_eq!(
            rendered(&editor.view()),
            "<ul>\n<li>c\n<pre><code>d\n</code></pre>\n</li>\n<li>b</li>\n</ul>\n"
        );
        reads_back(normalize_and_commit(editor));
    });
}

#[test]
fn an_inline_root_becomes_a_root_of_blocks() {
    let document = Document::parse(String::new(), &gfm()).unwrap();
    edit(document, |mut editor| {
        let root = editor.root_id();
        editor
            .append_child(root, EventKind::Text(Text::Literal("inline")))
            .unwrap();
        editor.replace_children(root, "# h\n\np").unwrap();
        // The tree as the edits leave it, which a session's view writes no Markdown of, so the
        // committed document is written.
        let edited = canonical_in(&editor);
        let document = editor.commit();
        let markdown = to_markdown(&document).unwrap();
        assert_eq!(markdown, "# h\n\np\n");
        let reparsed = Document::parse(markdown.as_str(), &gfm()).unwrap();
        assert_eq!(canonical(&reparsed), edited);
        assert_eq!(canonical(&reparsed), canonical(&document));
    });
}

#[test]
fn values_are_owned_and_line_endings_stored_as_line_feeds() {
    let document = parse("> Old.\n");
    edit(document, |mut editor| {
        let quote = editor
            .find(|kind| matches!(kind, EventKind::Start(Tag::BlockQuote)))
            .id();
        let fragment = String::from("a\r\nb [c](/d)\r\n\r\n    code\r\n");
        editor.replace_children(quote, &fragment).unwrap();
        drop(fragment);
        assert_eq!(editor.view().source(), "> Old.\n");
        assert_eq!(
            reads_back(normalize_and_commit(editor)),
            "> a\n> b [c](/d)\n>\n> ```\n> code\n> ```\n"
        );
    });
}

#[test]
fn a_table_cell_rejects_a_line_ending_and_is_left_unchanged() {
    for fragment in ["a\nb", "a  \nb", "a\\\nb", "a\r\nb"] {
        let document = parse("| b |\n| - |\n");
        edit(document, |mut editor| {
            let cell = editor
                .find(|kind| matches!(kind, EventKind::Start(Tag::TableCell)))
                .id();
            assert!(
                matches!(
                    editor.replace_children(cell, fragment),
                    Err(StreamError::InvalidNesting)
                ),
                "{:?}",
                fragment
            );
            assert_eq!(
                editor.view().resolve().node(cell).unwrap().text_content(),
                "b"
            );
        });
    }
    // Other phrasing parents take one.
    let document = parse("c\n");
    edit(document, |mut editor| {
        let paragraph = editor.children(editor.root_id()).next().unwrap();
        editor.replace_children(paragraph, "a\nb").unwrap();
        reads_back(normalize_and_commit(editor));
    });
}

#[test]
fn labels_resolve_exactly_as_the_parser_reads_them() {
    // A label with an escaped bracket, and one continued on a line of a block quote.
    let document = parse("Old.\n\n> Quote.\n\n[a\\]b]: /escaped\n\n[a b]: /quoted\n");
    edit(document, |mut editor| {
        let paragraph = editor.children(editor.root_id()).next().unwrap();
        editor
            .replace_children(paragraph, "[a\\]b] and [x][A\\]B]")
            .unwrap();
        assert_eq!(destinations(&editor.view()), ["/escaped", "/escaped"]);
        let quote = editor
            .view()
            .find(|kind| matches!(kind, EventKind::Start(Tag::BlockQuote)))
            .id();
        editor.replace_children(quote, "> [x][a\n> b]").unwrap();
        assert_eq!(
            destinations(&editor.view()),
            ["/escaped", "/escaped", "/quoted"]
        );
        reads_back(normalize_and_commit(editor));
    });
}

#[test]
fn a_fragments_own_footnote_definition_binds_its_calls() {
    let document = parse("> Old.\n\n[^m]: After.\n");
    edit(document, |mut editor| {
        let quote = editor
            .find(|kind| matches!(kind, EventKind::Start(Tag::BlockQuote)))
            .id();
        editor
            .replace_children(quote, "Call.[^n] [^m]\n\n[^n]: Own.\n")
            .unwrap();
        let view = editor.view();
        let resolution = view.resolve();
        let own = resolution.footnote_definition("N").unwrap();
        assert_eq!(resolution.at(own).unwrap().text_content(), "Own.");
        assert_eq!(footnote_references(&view), 2);
        reads_back(normalize_and_commit(editor));
    });
}

/// Parsing into the container of a label's first definition binds the fragment's references to
/// the next definition of the label, which a parsed document may have, as the first leaves.
#[test]
fn parsing_into_the_container_of_the_first_definition_binds_the_next_outside_it() {
    let document = parse("> [a]: /first\n\nText.\n\n[a]: /second\n");
    edit(document, |mut editor| {
        let quote = editor
            .find(|kind| matches!(kind, EventKind::Start(Tag::BlockQuote)))
            .id();
        editor.replace_children(quote, "[a]").unwrap();
        assert_eq!(destinations(&editor.view()), ["/second"]);
        let view = editor.view();
        let paragraph = view.root().children().nth(2).unwrap().id();
        editor.replace_children(paragraph, "[a]").unwrap();
        assert_eq!(destinations(&editor.view()), ["/second", "/second"]);
        reads_back(normalize_and_commit(editor));
    });
}

/// The definitions a fragment adds are indexed, and those of the replaced children are not, in
/// the attached document only.
#[test]
fn parsing_children_adds_and_removes_definitions() {
    let document = parse("> [b]: /old\n\n[x][b] [x][c]\n");
    edit(document, |mut editor| {
        let quote = editor
            .find(|kind| matches!(kind, EventKind::Start(Tag::BlockQuote)))
            .id();
        let old = editor.view().resolve().definition("b").unwrap().id();
        editor
            .replace_children(quote, "[c]: /c\n\n[^n]: Note.\n")
            .unwrap();
        let view = editor.view();
        assert_eq!(view.resolve().definition("b"), None);
        let c = view.resolve().definition("c").unwrap();
        assert_eq!(c.parent().map(|node| node.id()), Some(quote));
        assert!(view.resolve().footnote_definition("N").is_some());
        // `[x][b]` is a name that nothing binds now, and `[x][c]` was read as text.
        assert_eq!(destinations(&view), ["unbound"]);
        // A detached parent's fragment is not indexed.
        editor.detach(quote).unwrap();
        editor.replace_children(quote, "[d]: /d\n").unwrap();
        let view = editor.view();
        assert_eq!(view.resolve().definition("d"), None);
        assert_eq!(view.resolve().definition("c"), None);
        // The old definition is detached, as `extract_children` leaves it, until the commit leaves
        // it behind.
        assert_eq!(view.node(old).unwrap().parent(), None);
    });
}

/// An item whose blocks a fragment replaces keeps the spread it records, as after any edit of its
/// blocks, and the writer lays it out as its list needs, so it reads back.
#[test]
fn an_item_whose_blocks_are_parsed_keeps_its_spread() {
    for fragment in ["b\n\n<b>\n", "b\n> q\n"] {
        let document = parse("- old\n\n- z\n");
        edit(document, |mut editor| {
            let item = editor
                .find(|kind| matches!(kind, EventKind::Start(Tag::Item { .. })))
                .id();
            editor.replace_children(item, fragment).unwrap();
            assert!(
                matches!(
                    editor.view().node(item).unwrap().kind(),
                    EventKind::Start(Tag::Item { spread: false, .. })
                ),
                "{:?}",
                fragment
            );
            reads_back(normalize_and_commit(editor));
        });
    }
}

#[test]
fn a_detached_parent_resolves_against_the_trees_definitions() {
    let document = parse("> Old.\n>\n> [r]: /u\n\n[s]: /s\n");
    // The detached tree is read in the session, as its commit leaves it behind.
    edit(document, |mut editor| {
        let quote = editor
            .find(|kind| matches!(kind, EventKind::Start(Tag::BlockQuote)))
            .id();
        let paragraph = editor.children(quote).next().unwrap();
        editor.detach(quote).unwrap();
        // A detached tree binds only its own references, so `[s]` stays text.
        editor.replace_children(paragraph, "[r] [s]").unwrap();
        let view = editor.view();
        let link = view.children(paragraph).next().unwrap();
        assert!(matches!(
            &view.node(link).unwrap().kind(),
            EventKind::Start(Tag::Link(Target::Reference(_)))
        ));
        let resolution = view.resolve();
        assert_eq!(
            resolution.node(link).unwrap().destination(),
            Some(("/u", None))
        );
        assert_eq!(resolution.node(paragraph).unwrap().text_content(), "r [s]");
        // Parsing into the quote, its definition no longer binds.
        editor.replace_children(quote, "[r] [s]").unwrap();
        assert_eq!(
            editor.view().resolve().node(quote).unwrap().text_content(),
            "[r] [s]"
        );
    });
}

/// Parsing into every paragraph of a document takes time linear in the document, given one
/// `Resolution`: each parse looks up the definitions its fragment refers to, without searching
/// the document (#121), and copying each fragment in takes time in it. The
/// paragraphs of one large document are timed against the same paragraphs, one in each of as
/// many small documents, a control of the same work whose documents are short, so the ratio of
/// the two growths shows only work that depends on the size of the document: searching the
/// document's blocks in each parse grew 2.7 times the control's growth here.
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn parsing_into_every_paragraph_of_a_document_is_linear() {
    let _timing = support::linear::TIMING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let definitions = "[r]: /u\n\n[^n]: Note.\n\n";
    let large = |count: usize| vec![parse(&(String::from(definitions) + &"p\n\n".repeat(count)))];
    let small = |count: usize| {
        (0..count)
            .map(|_| parse(&(String::from(definitions) + "p\n")))
            .collect::<Vec<_>>()
    };
    let time = |documents: &[Document]| {
        // Each document's session opens before its timed part, as the copies were made before it,
        // and the times of the sessions are added.
        let each = |document: Document| {
            edit(document, |mut editor| {
                let paragraphs: Vec<NodeId> = editor
                    .children(editor.root_id())
                    .filter(|id| {
                        matches!(
                            editor.node(*id).unwrap().kind(),
                            EventKind::Start(Tag::Paragraph { .. })
                        )
                    })
                    .collect();
                timed(|| {
                    let edits: Vec<(NodeId, &str)> = paragraphs
                        .iter()
                        .map(|&paragraph| (paragraph, "q [r] *s* [^n]"))
                        .collect();
                    replace_each(&mut editor, &edits);
                })
            })
        };
        let times = documents.iter().cloned().map(each);
        times.sum::<std::time::Duration>().as_secs_f64()
    };
    let documents = [
        large(1 << 10),
        large(1 << 12),
        small(1 << 10),
        small(1 << 12),
    ];
    let mut ratios = Vec::new();
    // Noise makes linear work look slower only now and then, so a ratio over the bound is
    // measured again up to twice.
    for _ in 0..3 {
        let times: Vec<f64> = documents.iter().map(|documents| time(documents)).collect();
        let ratio = (times[1] / times[0]) / (times[3] / times[2]);
        eprintln!("linear: {times:?}, {ratio:.2}x the control's growth");
        if ratio < 1.4 {
            return;
        }
        ratios.push(ratio);
    }
    panic!("the document grew {:?} times the control's growth", ratios);
}

/// Parsing into each of many sections, each a block quote that defines a label of its own, which
/// the fragment defines again and refers to, takes time linear in the sections, given one
/// `Resolution`: each parse looks up the labels its fragment uses, without searching the
/// document, and copying each fragment in takes time in it. Timed against the same sections, one in each of as
/// many small documents.
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn parsing_into_every_section_of_a_document_is_linear() {
    let section = |index: usize| format!("> [d{index}]: /old\n>\n> [d{index}] [r]\n\n");
    let build = |sections: usize, first: usize| {
        let mut source = String::from("[r]: /u\n\n");
        for index in first..first + sections {
            source.push_str(&section(index));
        }
        parse(&source)
    };
    let time = |documents: Vec<Document>| {
        // Each document's session opens before its timed part, and the times of the sessions are
        // added.
        let each = |document: Document| {
            edit(document, |mut editor| {
                let quotes: Vec<(NodeId, usize)> = editor
                    .children(editor.root_id())
                    .filter(|id| quote(editor.node(*id).unwrap().kind()))
                    .map(|id| {
                        let definition = editor.children(id).next().unwrap();
                        let label = match editor.node(definition).unwrap().kind() {
                            EventKind::Definition { label, .. } => label
                                .resolve(editor.source())
                                .unwrap()
                                .trim_start_matches('d')
                                .parse()
                                .unwrap(),
                            _ => unreachable!(),
                        };
                        (id, label)
                    })
                    .collect();
                let fragments: Vec<String> = quotes
                    .iter()
                    .map(|(_, label)| format!("[d{label}] [r] [^n]\n\n[d{label}]: /new\n"))
                    .collect();
                timed(|| {
                    let edits: Vec<(NodeId, &str)> = quotes
                        .iter()
                        .zip(&fragments)
                        .map(|((quote, _), fragment)| (*quote, fragment.as_str()))
                        .collect();
                    replace_each(&mut editor, &edits);
                })
            })
        };
        documents.into_iter().map(each).sum::<std::time::Duration>()
    };
    support::linear::assert_against_control(
        "parse_children into each section",
        1 << 9,
        |size| time(vec![build(size, 0)]),
        |size| time((0..size).map(|index| build(1, index)).collect()),
    );
}

/// Parsing into the innermost paragraph and block quote of a deep nest of block quotes, again and
/// again, given one `Resolution`, and copying each fragment in, takes time linear in the parses
/// whatever the depth: the parent's kind alone decides how a fragment reads, so nothing looks at
/// the quotes around it. Timed
/// against the same parses into a nest of one.
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn parsing_deep_into_a_nest_is_linear() {
    let time = |depth: usize, parses: usize| {
        let mut source = String::from("[r]: /u\n\n");
        source.push_str(&">".repeat(depth));
        source.push_str(" p\n");
        let document = parse(&source);
        // The session opens before the timed part; its bindings are built by the first read of
        // them, inside it, as `resolve` built them there.
        edit(document, |mut editor| {
            let paragraph = editor
                .find(|kind| matches!(kind, EventKind::Start(Tag::Paragraph { .. })))
                .id();
            let quote = editor.node(paragraph).unwrap().parent().unwrap().id();
            timed(|| {
                let fragments: Vec<(Document, Document)> = {
                    let resolution = editor.resolution();
                    (0..parses)
                        .map(|_| {
                            (
                                resolution
                                    .node(quote)
                                    .unwrap()
                                    .parse_children("q [r] [d]\n\n[d]: /d\n")
                                    .unwrap(),
                                resolution
                                    .node(paragraph)
                                    .unwrap()
                                    .parse_children("s [r] [d]")
                                    .unwrap(),
                            )
                        })
                        .collect()
                };
                for (blocks, phrasing) in &fragments {
                    copy_in(&mut editor, quote, blocks);
                    let paragraph = editor.view().children(quote).next().unwrap();
                    copy_in(&mut editor, paragraph, phrasing);
                }
            })
        })
    };
    support::linear::assert_against_control(
        "parse_children deep in a nest",
        1 << 8,
        |size| time(size, size),
        |size| time(1, size),
    );
}

/// Assert that parsing `fragment` into the first node of `source` that `parent` accepts builds the
/// tree that `source` with `PLACEHOLDER` replaced by `spliced` reads as, the fragment written there.
fn assert_splices(
    source: &str,
    parent: impl Fn(&EventKind<'_>) -> bool,
    fragment: &str,
    spliced: &str,
) {
    let document = parse(source);
    edit(document, |mut editor| {
        let id = editor.find(parent).id();
        editor.replace_children(id, fragment).unwrap();
        let written = parse(&source.replacen("PLACEHOLDER", spliced, 1));
        assert_eq!(canonical_in(&editor), canonical(&written), "{fragment:?}");
        assert_eq!(rendered(&editor.view()), rendered(&written), "{fragment:?}");
    });
}

fn quote(kind: &EventKind<'_>) -> bool {
    matches!(kind, EventKind::Start(Tag::BlockQuote))
}

/// Each footnote call of a chain is found only once the one around it resolves, so recording the
/// keys a parse looks up and parsing again with them would take a parse for each; resolving each
/// lookup as the parser makes it takes one (#121).
#[test]
fn a_chain_of_references_resolves_in_one_parse() {
    let definitions: String = (0..33)
        .map(|index| format!("[^n{index}]: Note.\n\n[n{index}]: /u{index}\n\n"))
        .collect();
    let source = format!("> PLACEHOLDER\n\n{definitions}");
    for wrap in ["[^n{}]({})", "[{}][n{}]", "[[^n{}] {}]"] {
        let fragment = (0..33).fold(String::from("x"), |inner, index| {
            wrap.replacen("{}", &index.to_string(), 1)
                .replacen("{}", &inner, 1)
        });
        assert_splices(&source, quote, &fragment, &fragment);
    }
}

/// A fragment read in an item gains no separator that the parser writes only at the root: not
/// after its last block, and not after a paragraph that the item's tight list makes tight. A
/// separator between two paragraphs stays, as only one makes them two, though a tight list cannot
/// write them apart, so normalizing joins them.
#[test]
fn a_fragment_read_in_an_item_adds_no_separator_the_parser_would_not() {
    let item = |kind: &EventKind<'_>| matches!(kind, EventKind::Start(Tag::Item { .. }));
    for (fragment, spliced) in [
        ("a\n", "a"),
        ("a\n\n", "a"),
        ("a\n[^c]: x", "a\n  [^c]: x"),
        ("a\n[^c]: x\n", "a\n  [^c]: x"),
        ("a\n> q\n", "a\n  > q"),
        ("> q\n", "> q"),
        ("a\n- b\n", "a\n  - b"),
        ("# h\n", "# h"),
    ] {
        assert_splices("- PLACEHOLDER\n- z\n", item, fragment, spliced);
        assert_splices("- PLACEHOLDER\n\n- z\n", item, fragment, spliced);
    }
    let document = parse("- PLACEHOLDER\n");
    edit(document, |mut editor| {
        let id = editor.find(item).id();
        editor.replace_children(id, "a\n\nb\n").unwrap();
        assert_eq!(
            kinds(editor.view().node(id).unwrap())
                .iter()
                .filter(|kind| kind.starts_with("Separator"))
                .count(),
            1
        );
    });
}

/// Phrasing in a link is read as the text of a link, so a fragment that the parser would read as a
/// link in place of the one around it is rejected, as is one whose brackets would take the link's
/// own, such as `[a` or `a\`, and literal autolinks do not form there; an angle autolink is not a
/// link the parser reads as ending the one around it, so it stays. The parent alone decides, so
/// deeper in a link, as in its emphasis, a fragment is read as a paragraph's (contract 1.2).
#[test]
fn a_link_rejects_a_fragment_that_holds_a_link() {
    let source = "[*t*](/u)\n\n[a]: /a\n\n[^n]: Note.\n";
    let link = |kind: &EventKind<'_>| matches!(kind, EventKind::Start(Tag::Link { .. }));
    let emphasis = |kind: &EventKind<'_>| matches!(kind, EventKind::Start(Tag::Emphasis));
    for fragment in [
        "[a]",
        "x [b](/b) y",
        "[^n][a]",
        "[x][a]",
        "*[a]*",
        "[a",
        "\\[a]",
        "a\\",
    ] {
        let document = parse(source);
        edit(document, |mut editor| {
            let id = editor.find(link).id();
            assert!(
                matches!(
                    editor.replace_children(id, fragment),
                    Err(StreamError::InvalidNesting)
                ),
                "{:?}",
                fragment
            );
            // A session in which no edit succeeded gives the document back as it was.
            assert_eq!(to_markdown(&editor.commit()).unwrap(), source);
        });
        let document = parse(source);
        edit(document, |mut editor| {
            let id = editor.find(emphasis).id();
            assert!(
                editor.replace_children(id, fragment).is_ok(),
                "{:?}",
                fragment
            );
        });
    }
    let source = "[PLACEHOLDER](/u)\n\n[a]: /a\n\n[^n]: Note.\n";
    for fragment in ["<http://a>", "www.a.com", "`[a]`", "\\[a\\]", "![i](/i)"] {
        assert_splices(source, link, fragment, fragment);
    }
    // Link text is read in a link: a run of delimiters next to the brackets can close, edge
    // spaces stay, and a block start is text.
    for fragment in ["*====(**", "**a(**", " *a* ", "# h", "- x", "***"] {
        assert_splices(source, link, fragment, fragment);
    }
}

/// Phrasing in a table cell is read as the content of a cell, so a `|` ends it unless it is
/// escaped, in code too, and the result is the cell the fragment written there reads as.
#[test]
fn a_cell_reads_a_fragment_as_written_in_a_cell() {
    let source = "| PLACEHOLDER |\n| - |\n\n[a]: /a\n";
    let cell = |kind: &EventKind<'_>| matches!(kind, EventKind::Start(Tag::TableCell));
    for fragment in [
        ")a`\\|[a]`a\t",
        "a\\|b",
        "`a\\|b`",
        "[a\\|b](/u)",
        "[a]",
        " *a* ",
        "www.a.com",
        "a\\",
        "&#124;",
        "\\",
    ] {
        assert_splices(source, cell, fragment, fragment);
    }
    for fragment in ["a | b", "`a|b`", "a\nb", "|", "a |\n|-|\n| b"] {
        let document = parse(source);
        edit(document, |mut editor| {
            let id = editor.find(cell).id();
            assert!(
                matches!(
                    editor.replace_children(id, fragment),
                    Err(StreamError::InvalidNesting)
                ),
                "{:?}",
                fragment
            );
        });
    }
    let document = parse(source);
    edit(document, |mut editor| {
        let id = editor.find(cell).id();
        editor.replace_children(id, "a\\|b").unwrap();
        assert_eq!(
            editor.view().resolve().node(id).unwrap().text_content(),
            "a|b"
        );
    });
    // Phrasing inside a cell reads as in the cell too.
    let document = parse("| *x* |\n| - |\n");
    edit(document, |mut editor| {
        let emphasis = editor
            .find(|kind| matches!(kind, EventKind::Start(Tag::Emphasis)))
            .id();
        editor.replace_children(emphasis, "a\\|b").unwrap();
        assert_eq!(
            editor
                .view()
                .resolve()
                .node(emphasis)
                .unwrap()
                .text_content(),
            "a|b"
        );
        reads_back(normalize_and_commit(editor));
    });
}

/// A fragment read at the end of a document and copied there gives, for names, the tree that
/// parsing the two texts joined gives, once both are normalized: its references read against the
/// document's definitions and its own, and its definitions join the document's, the first in
/// document order binding. No fragment here defines a label that text already in the document
/// names without binding, which the joined text would read again (`design/names.md`).
#[test]
fn a_fragment_copied_at_the_end_binds_as_the_joined_text() {
    let target = "a [x] [^n]\n\n[x]: /1\n\n[^n]: note\n";
    for fragment in [
        "b [x] [y]\n\n[y]: /2\n",
        "[x]: /3\n\nc [x] [X][]\n",
        "[^n]: other\n\nd [^n] [^m]\n\n[^m]: m\n",
        "> [^m]\n>\n> [^m]: m\n\n- [x]\n",
        "e\n\n[y]: /4\n\n[y]: /5\n\n[y]\n",
    ] {
        let document = parse(target);
        let document = edit(document, |mut editor| {
            let root = editor.root_id();
            let read = editor
                .view()
                .resolve()
                .node(root)
                .unwrap()
                .parse_children(fragment)
                .unwrap();
            let last = editor.children(root).last();
            let children = read.root().children();
            editor
                .insert_from(
                    root,
                    last,
                    children,
                    &base_markdown::InsertOptions::default(),
                )
                .unwrap();
            normalize_and_commit(editor)
        });
        let joined = support::normalized(parse(&format!("{target}\n{fragment}")));
        assert_eq!(canonical(&document), canonical(&joined), "{fragment:?}");
        assert_eq!(rendered(&document), rendered(&joined), "{fragment:?}");
        assert_eq!(
            to_markdown(&document).unwrap(),
            to_markdown(&joined).unwrap(),
            "{fragment:?}"
        );
    }
}

/// Replacing children is pasting over them: they are gone before the fragment is read, so the
/// definitions they held bind nothing in it, and bracket shapes that only those definitions made
/// references read as text, with the emphasis that the brackets no longer take (the review of
/// #539).
#[test]
fn a_replacement_reads_without_the_definitions_it_replaces() {
    let document = parse("[a *b]: /u\n");
    edit(document, |mut editor| {
        let root = editor.root_id();
        editor.replace_children(root, "[a *b]* c\n").unwrap();
        assert_eq!(rendered(&editor.view()), "<p>[a <em>b]</em> c</p>\n");
        reads_back(normalize_and_commit(editor));
    });
    // A block quote's own definition binds nothing in what replaces the quote's children.
    let document = parse("> [r]: /old\n\n[r]\n");
    edit(document, |mut editor| {
        let quote = editor
            .find(|kind| matches!(kind, EventKind::Start(Tag::BlockQuote)))
            .id();
        editor.replace_children(quote, "[r] x\n").unwrap();
        // The fragment's `[r]` is text; the one after the quote, read as a reference when parsed,
        // is unbound now, and normalizing makes it text.
        let view = editor.view();
        assert!(view.descendants(quote).all(|id| !matches!(
            view.node(id).unwrap().kind(),
            EventKind::Start(Tag::Link(_))
        )));
        assert_eq!(
            reads_back(normalize_and_commit(editor)),
            "> \\[r] x\n\n\\[r]\n"
        );
    });
}
