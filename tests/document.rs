// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

#[path = "helpers/document.rs"]
mod helpers;
mod support;
use base_markdown::{
    stream::{EventKind, Reference, Tag, Target, Text},
    CompileOptions, Document, Editor, HeadingOptions, LinkForm, NodeRef, NodeSyntax, Options,
    ParseOptions, ReferenceKind, View,
};
use helpers::empty;
use support::fixture::to_markdown;
use support::session::{edit, Read, Tree};

// Give the root of the document that `editor` edits the frontmatter body `body`, keeping its line
// ending.
fn set_frontmatter<S: AsRef<str>>(
    editor: &mut Editor<S>,
    body: &str,
) -> Result<(), base_markdown::stream::StreamError> {
    let view = editor.view();
    let root = view.root();
    let EventKind::Start(Tag::Document { line_ending, .. }) = root.kind() else {
        panic!("the root is a document");
    };
    let line_ending = line_ending.clone();
    editor.set_kind(
        root.id(),
        EventKind::Start(Tag::Document {
            line_ending,
            frontmatter: Some(body.to_owned().into()),
        }),
    )
}

#[test]
fn set_text_replaces_source_backed_constant_and_owned_values() {
    let source = "source";
    let document = Document::parse(source, &ParseOptions::default()).unwrap();
    edit(document, |mut editor| {
        let paragraph = editor.children(editor.root_id()).next().unwrap();
        let parsed = editor.children(paragraph).next().unwrap();
        let literal = editor
            .append_child(paragraph, EventKind::Text(Text::Literal("literal")))
            .unwrap();
        let owned = editor
            .append_child(
                paragraph,
                EventKind::Text(Text::from(String::from("owned"))),
            )
            .unwrap();
        for (id, original) in [(parsed, "source"), (literal, "literal"), (owned, "owned")] {
            assert_eq!(
                editor.view().resolve().node(id).unwrap().text_content(),
                original
            );
            let value = format!(
                "{}!?",
                editor.view().resolve().node(id).unwrap().text_content()
            );
            editor.set_text(id, value).unwrap();
        }
        assert_eq!(editor.view().source(), source);
        assert_eq!(editor.view().html(), "<p>source!?literal!?owned!?</p>");
    });
}

#[test]
fn node_ids_remain_stable_when_subtrees_are_reordered_detached_and_reattached() {
    let document = empty();
    let document = edit(document, |mut editor| {
        let root = editor.root_id();
        let first = editor
            .append_child(root, EventKind::Start(Tag::Paragraph))
            .unwrap();
        let a = editor
            .append_child(first, EventKind::Text(Text::Literal("a")))
            .unwrap();
        let second = editor
            .append_child(root, EventKind::Start(Tag::BlockQuote))
            .unwrap();
        let nested = editor
            .append_child(second, EventKind::Start(Tag::Paragraph))
            .unwrap();
        let b = editor
            .append_child(nested, EventKind::Text(Text::Literal("b")))
            .unwrap();
        let c = editor
            .append_child(first, EventKind::Text(Text::Literal("c")))
            .unwrap();
        assert_eq!(
            editor.view().html(),
            "<p>ac</p>\n<blockquote>\n<p>b</p>\n</blockquote>"
        );
        editor.attach(first, b, Some(c)).unwrap();
        assert_eq!(editor.view().children(first).collect::<Vec<_>>(), [a, b, c]);
        assert_eq!(
            editor.view().resolve().node(first).unwrap().text_content(),
            "abc"
        );
        editor.attach(first, b, Some(a)).unwrap();
        editor.attach(first, b, Some(b)).unwrap();
        editor.attach(first, b, None).unwrap();
        assert_eq!(editor.view().children(first).collect::<Vec<_>>(), [a, c, b]);
        editor.detach(a).unwrap();
        editor.detach(a).unwrap();
        assert_eq!(editor.view().resolve().node(a).unwrap().text_content(), "a");
        assert_eq!(editor.view().node(a).unwrap().parent(), None);
        let extracted = editor.extract_children(first).unwrap();
        assert_eq!(extracted, [c, b]);
        for id in extracted {
            editor.attach(nested, id, None).unwrap();
        }
        assert_eq!(
            editor.view().resolve().node(second).unwrap().text_content(),
            "cb"
        );
        editor.attach(root, second, Some(first)).unwrap();
        let view = editor.view();
        assert_eq!(
            view.descendants(root).collect::<Vec<_>>(),
            [root, second, nested, c, b, first]
        );
        assert_eq!(
            view.resolve()
                .node(second)
                .unwrap()
                .subtree_events()
                .count(),
            6
        );
        assert_eq!(
            view.html(),
            "<blockquote>\n<p>cb</p>\n</blockquote>\n<p></p>"
        );
        // A session's document is not cloned, so the committed one is, which, as the commit
        // normalizes, no longer holds the emptied paragraph.
        editor.commit()
    });
    assert_eq!(document.html(), "<blockquote>\n<p>cb</p>\n</blockquote>");
    let clone = document.clone();
    assert_eq!(clone.html(), document.html());
}

#[test]
fn rejected_structural_edits_preserve_the_tree() {
    let document = empty();
    edit(document, |mut editor| {
        let root = editor.root_id();
        let heading = editor
            .append_child(root, EventKind::Start(Tag::Heading(1)))
            .unwrap();
        let text = editor
            .append_child(heading, EventKind::Text(Text::Literal("title")))
            .unwrap();
        let footnote = editor
            .append_child(
                root,
                EventKind::Start(Tag::FootnoteDefinition {
                    identifier: Text::Literal("X"),
                    label: None,
                }),
            )
            .unwrap();
        let original = editor.view().html();
        assert!(editor.detach(root).is_err());
        assert!(editor.attach(heading, root, None).is_err());
        assert!(editor.attach(heading, heading, None).is_err());
        assert!(editor.attach(text, heading, None).is_err());
        assert!(editor.attach(heading, footnote, None).is_err());
        assert!(editor.attach(root, footnote, Some(text)).is_err());
        assert!(editor.append_child(text, EventKind::Rule).is_err());
        assert!(editor
            .append_child(
                root,
                EventKind::Start(Tag::Document {
                    line_ending: None,
                    frontmatter: None
                })
            )
            .is_err());
        assert!(editor
            .append_child(root, EventKind::Start(Tag::Heading(7)))
            .is_err());
        assert!(editor
            .append_child(root, EventKind::Start(Tag::Heading(0)))
            .is_err());
        assert!(editor
            .append_child(root, EventKind::Text(Text::Source(0..1)))
            .is_err());
        assert!(editor
            .append_child(heading, EventKind::Start(Tag::Heading(2)))
            .is_err());
        assert_eq!(editor.view().html(), original);
        // These IDs are outside this document's arena, found in a session of another.
        let foreign = edit(
            Document::parse("a *b* c **d** e", &ParseOptions::default()).unwrap(),
            |larger| larger.descendants(larger.root_id()).last().unwrap(),
        );
        let view = editor.view();
        assert!(view.node(foreign).is_none());
        assert_eq!(view.children(foreign).count(), 0);
        assert_eq!(view.descendants(foreign).count(), 0);
        assert!(view.syntax(foreign).is_none());
        assert!(editor.detach(foreign).is_err());
        assert!(editor.attach(root, foreign, None).is_err());
        assert!(editor.attach(root, text, Some(foreign)).is_err());
        assert!(editor.extract_children(foreign).is_err());
        assert!(editor.set_syntax(foreign, None).is_err());
        assert!(editor
            .replace_heading_section(foreign, 0, &empty(), true, true)
            .is_err());
    });
}

// Attaching a node below itself is rejected whichever is deeper, the new parent or the subtree
// being moved, and anything else in the nest moves.
#[test]
fn attaching_a_node_below_itself_is_rejected_at_any_depth() {
    let quotes = |document: View<'_, String>| -> Vec<_> {
        let mut quotes = Vec::new();
        let mut at = document.root();
        while let Some(quote) = at
            .children()
            .find(|node| matches!(node.kind(), EventKind::Start(Tag::BlockQuote)))
        {
            quotes.push(quote.id());
            at = quote;
        }
        quotes
    };
    let document = Document::parse(
        "> a\n> > b\n> > > c\n> > > > d\n> > > > > e\n".to_owned(),
        &ParseOptions::default(),
    )
    .unwrap();
    edit(document, |mut editor| {
        let nest = quotes(editor.view());
        assert_eq!(nest.len(), 5);
        let original = editor.view().html();
        for (outer, &quote) in nest.iter().enumerate() {
            for &inner in &nest[outer..] {
                assert!(matches!(
                    editor.attach(inner, quote, None),
                    Err(base_markdown::stream::StreamError::Unbalanced)
                ));
            }
        }
        assert_eq!(editor.view().html(), original);
        // The paragraph of the deepest quote moves to the top of the nest and back, and the deepest
        // quote moves up to the end of the second, after the quote that held it.
        let deepest = nest[4];
        let paragraph = editor.view().children(deepest).next().unwrap();
        editor.attach(nest[0], paragraph, None).unwrap();
        assert_eq!(editor.view().children(nest[0]).last(), Some(paragraph));
        editor.attach(deepest, paragraph, None).unwrap();
        editor.attach(nest[1], deepest, None).unwrap();
        assert_eq!(editor.view().children(nest[1]).last(), Some(deepest));
        assert_eq!(quotes(editor.view()), nest[..4]);
    });

    // In a chain of quotes that each hold only the next, down to an empty list, the list is as
    // deep below each quote as the quote's subtree is large, so finding the cycle is as late as
    // it can be. A list holds no quote, so a check that let the cycle through would give
    // `InvalidNesting`, not hang.
    let document = empty();
    edit(document, |mut editor| {
        let mut chain = vec![editor.root_id()];
        for _ in 0..5 {
            let parent = *chain.last().unwrap();
            chain.push(
                editor
                    .append_child(parent, EventKind::Start(Tag::BlockQuote))
                    .unwrap(),
            );
        }
        let parent = *chain.last().unwrap();
        let list = editor
            .append_child(
                parent,
                EventKind::Start(Tag::List {
                    start: None,
                    tight: true,
                }),
            )
            .unwrap();
        let original = editor.view().html();
        for &quote in &chain[1..] {
            assert!(matches!(
                editor.attach(list, quote, None),
                Err(base_markdown::stream::StreamError::Unbalanced)
            ));
        }
        assert_eq!(editor.view().html(), original);
    });
}

/// The form and label of the reference that link or image `node` of `tree` was written as.
fn reference<T: Tree>(
    tree: &T,
    node: NodeRef<'_, T::Marker, T::Text>,
) -> Option<(ReferenceKind, String)> {
    match node.kind() {
        EventKind::Start(Tag::Link(target) | Tag::Image(target)) => {
            target.reference().map(|reference| {
                (
                    reference.kind,
                    reference.label.resolve(tree.source()).unwrap().to_string(),
                )
            })
        }
        _ => None,
    }
}

#[test]
fn source_syntax_is_lazy_and_explicit_edits_can_disconnect_it() {
    for (source, kind, label) in [
        ("[a][N]\n\n[N]: /u", ReferenceKind::Full, "N"),
        ("![a][]\n\n[a]: /u", ReferenceKind::Collapsed, "a"),
        ("[a]\n\n[a]: /u", ReferenceKind::Shortcut, "a"),
        ("[a [nested]][r]\n\n[r]: /u", ReferenceKind::Full, "r"),
        ("[a\\]]\n\n[a\\]]: /u", ReferenceKind::Shortcut, "a\\]"),
    ] {
        let document = Document::parse(source, &ParseOptions::default()).unwrap();
        edit(document, |mut editor| {
            let id = editor
                .descendants(editor.root_id())
                .find(|id| {
                    matches!(
                        editor.node(*id).unwrap().kind(),
                        EventKind::Start(Tag::Link { .. } | Tag::Image { .. })
                    )
                })
                .unwrap();
            // The parser records the reference it read in the event, and a reference has no
            // other syntax.
            let Some((actual, value)) = reference(&editor, editor.view().node(id).unwrap()) else {
                panic!("{:?}", source)
            };
            assert_eq!(actual, kind);
            assert_eq!(value, label);
            assert!(editor.syntax(id).is_none());
            editor.set_syntax(id, None).unwrap();
            let view = editor.view();
            assert_eq!(
                reference(&view, view.node(id).unwrap()),
                Some((kind, label.to_string()))
            );
        });
    }
    for (source, form) in [
        ("[a](/u)", LinkForm::Explicit),
        ("[a](/u 't')", LinkForm::Explicit),
        ("<https://example.com>", LinkForm::Angle),
        ("<a@example.com>", LinkForm::Angle),
        ("www.example.com", LinkForm::Bare),
        ("https://example.com", LinkForm::Bare),
        ("a@example.com", LinkForm::Bare),
    ] {
        let document = Document::parse(source, &Options::gfm().parse).unwrap();
        edit(document, |mut editor| {
            let view = editor.view();
            let mut forms = view
                .root()
                .descendants()
                .filter_map(|node| node.syntax().map(|syntax| (node.id(), syntax)));
            let (id, syntax) = forms.next().unwrap();
            assert_eq!(syntax, NodeSyntax::Link { form }, "{source:?}");
            assert!(forms.next().is_none());
            editor
                .set_syntax(
                    id,
                    Some(NodeSyntax::Link {
                        form: LinkForm::Explicit,
                    }),
                )
                .unwrap();
            assert_eq!(
                editor.view().syntax(id),
                Some(NodeSyntax::Link {
                    form: LinkForm::Explicit
                })
            );
            editor.set_syntax(id, None).unwrap();
            assert!(editor.view().syntax(id).is_none());
        });
    }
    // Images are always written explicitly, so the form belongs to links only.
    let document = Document::parse("![a](/u)", &ParseOptions::default()).unwrap();
    edit(document, |mut editor| {
        let image = editor
            .descendants(editor.root_id())
            .find(|&id| {
                matches!(
                    editor.node(id).unwrap().kind(),
                    EventKind::Start(Tag::Image { .. })
                )
            })
            .unwrap();
        assert!(editor.syntax(image).is_none());
        assert!(editor
            .set_syntax(
                image,
                Some(NodeSyntax::Link {
                    form: LinkForm::Bare
                })
            )
            .is_err());
    });
    let document =
        Document::parse("```rust key=&amp;\\!\nx\n```", &ParseOptions::default()).unwrap();
    edit(document, |mut editor| {
        let id = editor.children(editor.root_id()).next().unwrap();
        let EventKind::CodeBlock {
            info: Some(info), ..
        } = editor.node(id).unwrap().kind()
        else {
            panic!()
        };
        assert_eq!(info.resolve(editor.source()).unwrap(), "rust key=&!");
        assert!(editor.syntax(id).is_none());
        let kind = editor.node(id).unwrap().kind().clone();
        editor.set_kind(id, kind).unwrap();
        assert!(editor.view().syntax(id).is_none());
    });
}

#[test]
fn frontmatter_edits_detach_the_body_and_keep_fence_metadata() {
    let options = ParseOptions {
        frontmatter: true,
        ..ParseOptions::default()
    };
    for source in [
        "--- yaml meta\na: b\n---",
        "+++\nx = 1\n+++",
        "--- json\n{}\n---\n",
        "+++toml\n{}\n+++ \n",
    ] {
        let document = Document::parse(source, &options).unwrap();
        let before = document.frontmatter().unwrap().to_owned();
        assert!(!before.contains("---"));
        assert!(matches!(
            document.root().syntax(),
            Some(NodeSyntax::Frontmatter { .. })
        ));
        // A body is its lines, each with its line ending, so one without a final line ending is
        // rejected, and the root keeps its fences.
        let edited = format!("{before}edited!");
        let document = edit(document, |mut editor| {
            assert!(matches!(
                set_frontmatter(&mut editor, &edited),
                Err(base_markdown::stream::StreamError::InvalidValue)
            ));
            set_frontmatter(&mut editor, &format!("{edited}\n")).unwrap();
            let view = editor.view();
            assert_eq!(
                view.frontmatter(),
                Some(format!("{before}edited!\n").as_str())
            );
            assert!(matches!(
                view.root().syntax(),
                Some(NodeSyntax::Frontmatter { .. })
            ));
            assert_eq!(view.html(), "");
            // A session's view writes no Markdown, so the committed document is written.
            editor.commit()
        });
        let output = support::fixture::to_markdown(&document).unwrap();
        let reparsed = Document::parse(output.as_str(), &options).unwrap();
        assert_eq!(
            reparsed.frontmatter(),
            Some(format!("{before}edited!\n").as_str())
        );
    }
    // A built document gets frontmatter through its root, and the fences through its syntax.
    let document = empty();
    assert!(document.frontmatter().is_none());
    edit(document, |mut editor| {
        let root = editor.root_id();
        editor
            .set_kind(
                root,
                EventKind::Start(Tag::Document {
                    line_ending: None,
                    frontmatter: Some(Text::Source(0..0)),
                }),
            )
            .unwrap();
        let syntax = NodeSyntax::Frontmatter {
            info: Text::Literal(""),
            fence: base_markdown::CodeFence {
                character: '-',
                length: 3,
                indent: 0,
            },
            closing_fence_length: 3,
        };
        editor.set_syntax(root, Some(syntax)).unwrap();
        assert_eq!(editor.view().frontmatter(), Some(""));
        assert_eq!(
            support::fixture::to_markdown(&editor.commit()).unwrap(),
            "---\n---\n"
        );
    });
}

#[test]
fn heading_anchors_follow_the_shared_html_writer_after_edits() {
    let document = Document::parse(
        "# Same\n\n## Same\n\n### Same-2\n\n# Same\n\n# ![alt *text*](u) and `code`\n\n## A<br>B",
        &ParseOptions::default(),
    )
    .unwrap();
    let headings = document.resolve().headings(&HeadingOptions::default());
    assert_eq!(
        headings
            .iter()
            .map(|entry| entry.anchor.as_str())
            .collect::<Vec<_>>(),
        [
            "same",
            "same-2",
            "same-2-2",
            "same-3",
            "alt-text-and-code",
            "a<br>b"
        ]
    );
    let filtered = document.resolve().headings(&HeadingOptions {
        minimum_level: 2,
        maximum_level: 3,
    });
    assert_eq!(filtered[0].anchor, "same-2");
    assert!(document
        .resolve()
        .headings(&HeadingOptions {
            minimum_level: 5,
            maximum_level: 2
        })
        .is_empty());
    let options = CompileOptions {
        heading_ids: true,
        ..CompileOptions::default()
    };
    let mut output = String::new();
    document.render_html(&options, &mut output).unwrap();
    for entry in headings {
        assert!(output.contains(&format!(
            "id=\"{}\"",
            entry.anchor.replace('<', "&lt;").replace('>', "&gt;")
        )));
    }
    edit(document, |mut editor| {
        let heading = editor.resolution().headings(&HeadingOptions {
            minimum_level: 2,
            maximum_level: 3,
        })[0]
            .node
            .id();
        let text = editor.children(heading).next().unwrap();
        let value = format!(
            "{} edited",
            editor.resolution().node(text).unwrap().text_content()
        );
        editor.set_text(text, value).unwrap();
        assert_eq!(
            editor.view().resolve().headings(&HeadingOptions::default())[1].anchor,
            "same-edited"
        );
    });
}

#[test]
fn heading_anchors_reserve_authored_and_generated_suffixes() {
    let titles = [
        "A", "A-2", "A", "A-3", "A", "A-2", "A-2-2", "A-2", "", "", "-2", "",
    ];
    let source = titles.map(|title| format!("# {title}\n\n")).concat();
    let document = Document::parse(&source, &ParseOptions::default()).unwrap();
    let anchors: Vec<_> = document
        .resolve()
        .headings(&HeadingOptions::default())
        .into_iter()
        .map(|heading| heading.anchor)
        .collect();
    assert_eq!(
        anchors,
        ["a", "a-2", "a-3", "a-3-2", "a-4", "a-2-2", "a-2-2-2", "a-2-3", "", "-2", "-2-2", "-3",]
    );
    let options = CompileOptions {
        heading_ids: true,
        ..CompileOptions::default()
    };
    let mut output = String::new();
    document.render_html(&options, &mut output).unwrap();
    for anchor in anchors {
        assert!(output.contains(&format!("id=\"{anchor}\"")));
    }
}

#[test]
fn structural_edits_refresh_list_tightness_and_item_endings() {
    let document =
        Document::parse("- first\n- second\n\noutside", &ParseOptions::default()).unwrap();
    assert!(document.html().starts_with("<ul>\n<li>first</li>"));
    edit(document, |mut editor| {
        let root = editor.root_id();
        let list = editor.children(root).next().unwrap();
        let first = editor.children(list).next().unwrap();
        let paragraph = editor.children(first).next().unwrap();
        editor.attach(root, paragraph, None).unwrap();
        assert!(editor.view().html().ends_with("<p>first</p>"));
        editor.attach(first, paragraph, None).unwrap();
        assert!(editor.view().html().contains("<li>first</li>"));
        let code = editor
            .append_child(
                first,
                EventKind::CodeBlock {
                    value: Text::Literal("x\n"),
                    info: None,
                    fence: None,
                    unclosed: false,
                },
            )
            .unwrap();
        assert!(editor.view().html().contains("</code></pre>\n</li>"));
        editor.detach(code).unwrap();
        assert!(editor.view().html().contains("<li>first</li>"));
        editor
            .set_kind(
                list,
                EventKind::Start(Tag::List {
                    start: None,
                    tight: false,
                }),
            )
            .unwrap();
        assert!(editor.view().html().contains("<li>\n<p>first</p>\n</li>"));
        editor.detach(paragraph).unwrap();
        let mut output = String::new();
        editor
            .view()
            .resolve()
            .node(paragraph)
            .unwrap()
            .render_node(&CompileOptions::default(), &mut output)
            .unwrap();
        assert_eq!(output, "<p>first</p>");
    });
}

#[test]
fn authored_metadata_handles_custom_provenance_without_assuming_markdown_syntax() {
    use base_markdown::{
        stream::{Event, TagKind},
        DocumentBuilder,
    };
    fn with_frontmatter(raw: &str, body: std::ops::Range<usize>) -> Document<String> {
        let events = vec![
            Ok(Event {
                kind: EventKind::Start(Tag::Document {
                    line_ending: None,
                    frontmatter: Some(Text::Source(body)),
                }),
                span: 0..raw.len(),
            }),
            Ok(Event {
                kind: EventKind::End(TagKind::Document),
                span: raw.len()..raw.len(),
            }),
        ];
        let mut builder = DocumentBuilder::new();
        builder
            .consume(&mut events.into_iter(), usize::MAX)
            .unwrap();
        builder
            .finish(
                String::from(raw),
                base_markdown::MarkdownOptions::default(),
                base_markdown::Editor::commit,
            )
            .unwrap()
    }
    fn custom(raw: &str, kind: EventKind<'static>) -> Document<String> {
        let end = if let EventKind::Start(tag) = &kind {
            Some(EventKind::End(tag.kind()))
        } else {
            None
        };
        let mut events = vec![
            Ok(Event {
                kind: EventKind::Start(Tag::Document {
                    line_ending: None,
                    frontmatter: None,
                }),
                span: 0..raw.len(),
            }),
            Ok(Event {
                kind,
                span: 0..raw.len(),
            }),
        ];
        if let Some(end) = end {
            events.push(Ok(Event {
                kind: end,
                span: raw.len()..raw.len(),
            }));
        }
        events.push(Ok(Event {
            kind: EventKind::End(TagKind::Document),
            span: raw.len()..raw.len(),
        }));
        let mut builder = DocumentBuilder::new();
        builder
            .consume(&mut events.into_iter(), usize::MAX)
            .unwrap();
        builder
            .finish(
                String::from(raw),
                base_markdown::MarkdownOptions::default(),
                base_markdown::Editor::commit,
            )
            .unwrap()
    }
    // An autolink's form needs a destination that derives from its text.
    for (raw, destination) in [
        ("plain", Text::Literal("u")),
        ("[text)", Text::Literal("u")),
        ("[x\\]", Text::Literal("u")),
        ("<x>", Text::Literal("u")),
    ] {
        let document = custom(
            raw,
            EventKind::Start(Tag::Link(Target::Resource {
                destination,
                title: None,
            })),
        );
        let node = document.root().first_child().unwrap();
        assert!(node.syntax().is_none(), "{:?}", raw);
    }
    for raw in ["plain", "[^missing", "[^a\\]"] {
        let document = custom(
            raw,
            EventKind::FootnoteReference {
                identifier: Text::Literal("X"),
                label: None,
            },
        );
        assert!(document.root().first_child().unwrap().syntax().is_none());
    }
    for raw in ["plain", "`x`", "``"] {
        let document = custom(
            raw,
            EventKind::CodeBlock {
                value: Text::Literal("x"),
                info: None,
                fence: Some(base_markdown::CodeFence {
                    character: '`',
                    length: 3,
                    indent: 0,
                }),
                unclosed: true,
            },
        );
        assert!(document.root().first_child().unwrap().syntax().is_none());
    }
    for raw in [
        "",
        "plain",
        "--\nx\n--",
        "----\nx\n----",
        "---",
        "---\n",
        "---\nno close",
        "---\nx\n--",
        "---\nx\n----",
        "~~~\nx\n~~~",
        "```a`b\nx\n```",
        "---\nx\n--- extra",
    ] {
        // A body ends in a line ending, as the parser stores each line with its own.
        let raw = if raw.ends_with('\n') {
            raw.to_owned()
        } else {
            format!("{raw}\n")
        };
        let document = with_frontmatter(&raw, 0..raw.len());
        assert!(document.root().syntax().is_none(), "{:?}", raw);
    }
    // A custom producer can supply a body range and explicit fences without storing fenced source.
    let document = with_frontmatter("prebody\n", 3..8);
    edit(document, |mut editor| {
        let root = editor.root_id();
        editor
            .set_syntax(
                root,
                Some(NodeSyntax::Frontmatter {
                    info: Text::Literal(""),
                    fence: base_markdown::CodeFence {
                        character: '-',
                        length: 3,
                        indent: 0,
                    },
                    closing_fence_length: 3,
                }),
            )
            .unwrap();
        assert_eq!(editor.view().frontmatter(), Some("body\n"));
    });
    // Frontmatter at the start of the source has its fences inferred.
    let document = with_frontmatter("---\nbody\n---", 4..9);
    assert!(matches!(
        document.root().syntax(),
        Some(NodeSyntax::Frontmatter { .. })
    ));
}

#[test]
fn heading_anchors_collapse_adjacent_unicode_whitespace() {
    let document = Document::parse("# A \t\u{2003} B", &ParseOptions::default()).unwrap();
    let headings = document.resolve().headings(&HeadingOptions::default());
    assert_eq!(headings[0].anchor, "a-b");
    let options = CompileOptions {
        heading_ids: true,
        ..CompileOptions::default()
    };
    let mut output = String::new();
    document.render_html(&options, &mut output).unwrap();
    assert!(output.contains("id=\"a-b\""));
}

#[test]
fn escaped_footnote_labels_and_nul_code_info_roundtrip() {
    let options = Options::gfm();
    let source = "Call.[^a\\]b].\n\n[^a\\]b]: y\n";
    let document = Document::parse(source, &options.parse).unwrap();
    let markdown = support::fixture::to_markdown(&document).unwrap();
    assert!(markdown.contains("[^a\\]b]"));
    assert_eq!(
        document.html(),
        base_markdown::to_html_with_options(&markdown, &options)
    );
    let source = "```r\0ust extra &amp;\nx\n```\n";
    let document = Document::parse(source, &ParseOptions::default()).unwrap();
    let node = document.root().first_child().unwrap();
    let EventKind::CodeBlock {
        info: Some(info), ..
    } = node.kind()
    else {
        panic!()
    };
    // NUL is replaced in the info string, and so in the language (#144).
    assert_eq!(info.resolve(source).unwrap(), "r\u{FFFD}ust extra &");
    let markdown = support::fixture::to_markdown(&document).unwrap();
    assert!(
        markdown.contains("extra &"),
        "{:?}; {:?}",
        markdown,
        node.kind()
    );
    assert_eq!(document.html(), base_markdown::to_html(&markdown));
}

#[test]
fn copied_references_keep_their_names() {
    for missing in [false, true] {
        let document = Document::parse(
            "# Keep\n\n[ref]: /old\n\n# Replace\n\nold\n",
            &ParseOptions::default(),
        )
        .unwrap();
        let mut replacement = Document::parse(
            "[x][ref] ![y][ref] <https://a.b>\n\n[ref]: /new \"title\"\n",
            &ParseOptions::default(),
        )
        .unwrap();
        if missing {
            // The commit frees the detached definitions, which the copy, of the root's
            // children, left out as detached.
            replacement = edit(replacement, |mut editor| {
                let definitions: Vec<_> = editor
                    .children(editor.root_id())
                    .filter(|id| {
                        matches!(
                            editor.node(*id).unwrap().kind(),
                            EventKind::Definition { .. }
                        )
                    })
                    .collect();
                for id in definitions {
                    editor.detach(id).unwrap();
                }
                editor.commit()
            });
        }
        edit(document, |mut editor| {
            let root = editor.root_id();
            let index = editor
                .children(root)
                .position(|id| {
                    editor.view().resolve().node(id).unwrap().text_content() == "Replace"
                })
                .unwrap();
            editor
                .replace_heading_section(root, index, &replacement, true, true)
                .unwrap();
            drop(replacement);
            // The tree as the edit leaves it renders as it did; a session's view writes no Markdown,
            // so the committed document is written.
            let rendered = editor.view().html();
            let document = editor.commit();
            let markdown = support::fixture::to_markdown(&document).unwrap();
            // A reference is copied as its name, bound in the replacement or not, which binds here as
            // this document binds it: to its own definition, which comes before any copy of the
            // replacement's.
            assert!(markdown.contains("[x][ref] ![y][ref]"), "{:?}", markdown);
            assert!(rendered.contains("<a href=\"/old\">x</a>"));
            assert_eq!(
                markdown.contains("[ref]: /new \"title\"\n"),
                !missing,
                "{:?}",
                markdown
            );
            assert!(markdown.contains("[ref]: /old\n"), "{:?}", markdown);
            // A link's form is its own, so it is copied.
            assert!(markdown.contains("<https://a.b>"));
            assert_eq!(
                rendered.trim_end(),
                base_markdown::to_html(&markdown).trim_end()
            );
            assert_eq!(document.html(), rendered);
        });
    }
}

#[test]
fn copied_sections_materialize_frontmatter_footnotes_and_edited_values() {
    let mut options = Options::gfm();
    options.parse.frontmatter = true;
    let replacement=Document::parse("--- custom\nbody\n---\n\n- a\n\n  b\n\nNote[^Mixed] &amp;.\n\n[^Mixed]: Body.\n\n```rust meta\nx\n```\n".to_owned(),&options.parse).unwrap();
    // The replacement's edits are committed before it is copied, as a session lends no document.
    let replacement = edit(replacement, |mut editor| {
        let text = editor
            .descendants(editor.root_id())
            .find(|id| matches!(editor.node(*id).unwrap().kind(), EventKind::Text(_)))
            .unwrap();
        let value = format!(
            "{}!",
            editor.resolution().node(text).unwrap().text_content()
        );
        set_frontmatter(&mut editor, "body\nedited\n").unwrap();
        editor.set_text(text, value).unwrap();
        editor.commit()
    });
    let document = Document::parse("# Old".to_owned(), &options.parse).unwrap();
    edit(document, |mut editor| {
        let root = editor.root_id();
        editor
            .replace_heading_section(root, 0, &replacement, true, true)
            .unwrap();
        // The tree as the edit leaves it renders as it did; a session's view writes no Markdown, so
        // the committed document is written.
        let rendered = editor.view().html();
        assert_eq!(editor.view().frontmatter(), None);
        let document = editor.commit();
        let markdown = support::fixture::to_markdown(&document).unwrap();
        drop(replacement);
        // The frontmatter belongs to the replacement's root, not to its content, so it is not copied.
        assert!(!markdown.contains("custom"));
        assert!(markdown.contains("[^Mixed]"));
        assert!(markdown.contains("rust meta"));
        assert_eq!(document.frontmatter(), None);
        assert_eq!(
            rendered.trim_end(),
            base_markdown::to_html_with_options(&markdown, &options).trim_end()
        );
        assert_eq!(document.html(), rendered);
    });
}

#[test]
fn custom_heading_helpers_capture_the_same_leaf_set_and_line_endings_as_html() {
    let document = empty();
    edit(document, |mut editor| {
        let root = editor.root_id();
        let title = editor
            .append_child(root, EventKind::Start(Tag::Heading(1)))
            .unwrap();
        editor
            .append_child(title, EventKind::Text(Text::Literal("Title")))
            .unwrap();
        // A heading holds only phrasing.
        assert!(matches!(
            editor.append_child(
                title,
                EventKind::CodeBlock {
                    value: Text::Literal("body\n"),
                    info: None,
                    fence: None,
                    unclosed: false,
                },
            ),
            Err(base_markdown::stream::StreamError::InvalidNesting)
        ));
        for ending in ["Crème\r\n", "Other\r", "Final\n"] {
            let heading = editor
                .append_child(root, EventKind::Start(Tag::Heading(2)))
                .unwrap();
            editor
                .append_child(heading, EventKind::Text(Text::Literal(ending)))
                .unwrap();
        }
        // A heading of level 3 to 6 holds no break, which only a setext heading has.
        let heading = editor
            .append_child(root, EventKind::Start(Tag::Heading(2)))
            .unwrap();
        editor
            .append_child(
                heading,
                EventKind::Code {
                    value: Text::Literal("x"),
                    language: None,
                },
            )
            .unwrap();
        editor.append_child(heading, EventKind::HardBreak).unwrap();
        let view = editor.view();
        let resolution = view.resolve();
        assert_eq!(resolution.node(title).unwrap().text_content(), "Title");
        let headings = resolution.headings(&HeadingOptions::default());
        assert_eq!(
            headings
                .iter()
                .map(|entry| entry.anchor.as_str())
                .collect::<Vec<_>>(),
            ["title", "crème", "other", "final", "x"]
        );
        let options = CompileOptions {
            heading_ids: true,
            ..CompileOptions::default()
        };
        let mut output = String::new();
        resolution
            .node(root)
            .unwrap()
            .render_node(&options, &mut output)
            .unwrap();
        for entry in headings {
            assert!(output.contains(&format!("id=\"{}\"", entry.anchor)));
        }
    });
}

/// An item's spread is what the parser records in its kind: whether the source has a blank line
/// between two of its blocks, under every line ending. Edits leave it alone, whatever blocks they
/// add to the item, move into or out of it, or remove. An item's syntax is at most its number, so
/// `set_kind` is the one way to change its spread. A document built from its events keeps it.
#[test]
fn an_items_spread_is_recorded_and_edits_leave_it_alone() {
    use base_markdown::DocumentBuilder;
    fn spread<B, S: AsRef<str>>(node: NodeRef<'_, B, S>) -> bool {
        match *node.kind() {
            EventKind::Start(Tag::Item { spread, .. }) => spread,
            ref other => panic!("{:?}", other),
        }
    }
    for ending in ["\n", "\r", "\r\n"] {
        let document = Document::parse(
            format!("- a{ending}{ending}  b{ending}- c{ending}"),
            &ParseOptions::gfm(),
        )
        .unwrap();
        let list = document.root().first_child().unwrap();
        let items: Vec<_> = list.children().filter(|&node| !separator(node)).collect();
        assert_eq!((spread(items[0]), spread(items[1])), (true, false));
    }
    let document =
        Document::parse("- a\n\n  b\n- c\n  - d\n".to_owned(), &ParseOptions::gfm()).unwrap();
    edit(document, |mut editor| {
        let view = editor.view();
        let list = view.root().first_child().unwrap();
        let items: Vec<_> = list.children().filter(|&node| !separator(node)).collect();
        let (loose, tight) = (items[0].id(), items[1].id());
        // Moving a block between the items, appending one and detaching one change no spread.
        let b = items[0]
            .children()
            .filter(|&node| !separator(node))
            .last()
            .unwrap()
            .id();
        editor.detach(b).unwrap();
        editor.attach(tight, b, None).unwrap();
        editor
            .append_child(loose, EventKind::Start(Tag::Paragraph))
            .unwrap();
        let view = editor.view();
        let d = view
            .node(tight)
            .unwrap()
            .children()
            .filter(|&node| !separator(node))
            .nth(1)
            .unwrap()
            .id();
        editor.detach(d).unwrap();
        editor.extract_children(tight).unwrap();
        let view = editor.view();
        assert_eq!(
            (
                spread(view.node(loose).unwrap()),
                spread(view.node(tight).unwrap())
            ),
            (true, false)
        );
        // An item of a bullet list has no syntax to set, and its new kind gives it a new spread.
        assert!(matches!(
            editor.set_syntax(tight, None),
            Err(base_markdown::stream::StreamError::InvalidRange)
        ));
        assert_eq!(editor.view().syntax(tight), None);
        editor
            .set_kind(
                tight,
                EventKind::Start(Tag::Item {
                    checked: None,
                    spread: true,
                }),
            )
            .unwrap();
        let view = editor.view();
        assert!(spread(view.node(tight).unwrap()));
        assert_eq!(view.syntax(tight), None);
        // Built from its events, the document keeps each item's spread.
        let mut builder = DocumentBuilder::new();
        builder.consume(&mut view.events(), usize::MAX).unwrap();
        let source = view.source().to_owned();
        let options = base_markdown::MarkdownOptions::default();
        builder
            .finish(source, options, |rebuilt| {
                let list = rebuilt.view().root().first_child().unwrap();
                let items: Vec<_> = list.children().filter(|&node| !separator(node)).collect();
                assert_eq!((spread(items[0]), spread(items[1])), (true, true));
            })
            .unwrap();
    });
}

fn separator<B, S: AsRef<str>>(node: NodeRef<'_, B, S>) -> bool {
    matches!(node.kind(), EventKind::Separator { .. })
}

#[test]
fn section_removal_splices_item_children_and_retains_detached_subtrees() {
    for keep_suffix in [false, true] {
        let document = empty();
        edit(document, |mut editor| {
            let root = editor.root_id();
            let list = editor
                .append_child(
                    root,
                    EventKind::Start(Tag::List {
                        start: None,
                        tight: true,
                    }),
                )
                .unwrap();
            let item = editor
                .append_child(
                    list,
                    EventKind::Start(Tag::Item {
                        checked: None,
                        spread: false,
                    }),
                )
                .unwrap();
            let paragraph = editor
                .append_child(item, EventKind::Start(Tag::Paragraph))
                .unwrap();
            editor
                .append_child(paragraph, EventKind::Text(Text::Literal("prefix")))
                .unwrap();
            let heading = editor
                .append_child(item, EventKind::Start(Tag::Heading(2)))
                .unwrap();
            let quote = editor
                .append_child(item, EventKind::Start(Tag::BlockQuote))
                .unwrap();
            let body = editor
                .append_child(quote, EventKind::Start(Tag::Paragraph))
                .unwrap();
            editor
                .append_child(body, EventKind::Text(Text::Literal("detached")))
                .unwrap();
            let suffix = keep_suffix.then(|| {
                editor
                    .append_child(item, EventKind::Start(Tag::Heading(2)))
                    .unwrap()
            });
            let original_subtree: Vec<_> = editor.view().descendants(quote).collect();
            editor
                .replace_heading_section(item, 1, &empty(), true, true)
                .unwrap();
            // The removed blocks are detached trees, read in the session, as its commit frees them.
            let view = editor.view();
            assert_eq!(
                view.children(item).collect::<Vec<_>>(),
                core::iter::once(paragraph)
                    .chain(suffix)
                    .collect::<Vec<_>>()
            );
            for id in [heading, quote] {
                assert_eq!(view.node(id).unwrap().parent(), None);
                assert_eq!(view.node(id).unwrap().next_sibling(), None);
            }
            assert_eq!(
                view.descendants(quote).collect::<Vec<_>>(),
                original_subtree
            );
            let resolution = view.resolve();
            assert_eq!(resolution.node(quote).unwrap().text_content(), "detached");
            // The item's closing tag has a line break before it when the heading ends it.
            let mut rendered = String::new();
            resolution
                .node(item)
                .unwrap()
                .render_node(&CompileOptions::default(), &mut rendered)
                .unwrap();
            assert_eq!(rendered.ends_with("\n</li>"), keep_suffix, "{}", rendered);
            // The paragraph is in an item of a tight list, alone too.
            let mut rendered = String::new();
            resolution
                .node(paragraph)
                .unwrap()
                .render_node(&CompileOptions::default(), &mut rendered)
                .unwrap();
            assert_eq!(rendered, "prefix");
            editor.attach(item, quote, suffix).unwrap();
            assert_eq!(
                editor.view().resolve().node(item).unwrap().text_content(),
                "prefixdetached"
            );
            // The committed document renders as the session did.
            let edited = editor.view().html();
            let document = editor.commit();
            assert_eq!(document.html(), edited);
        });
    }
}

#[test]
fn reference_syntax_preserves_backslash_runs_and_authored_offsets() {
    for count in [0, 1, 2, 31, 32, 255, 256, 900] {
        let label = format!("é{}z", "\\".repeat(count));
        for (authored, kind) in [
            (format!("[{label}]"), ReferenceKind::Shortcut),
            (format!("![{label}][]"), ReferenceKind::Collapsed),
            (format!("[label][{label}]"), ReferenceKind::Full),
        ] {
            let source = format!("prefix {authored}\n\n[{label}]: /target");
            let document = Document::parse(source.as_str(), &ParseOptions::default()).unwrap();
            let node = document
                .root()
                .descendants()
                .find(|node| {
                    matches!(
                        node.kind(),
                        EventKind::Start(Tag::Link { .. } | Tag::Image { .. })
                    )
                })
                .unwrap();
            let EventKind::Start(
                Tag::Link(Target::Reference(reference)) | Tag::Image(Target::Reference(reference)),
            ) = node.kind().clone()
            else {
                panic!("missing reference for {:?}", authored);
            };
            let Reference {
                kind: actual,
                label: actual_label,
            } = *reference;
            assert_eq!(actual, kind);
            assert_eq!(actual_label.resolve(document.source()).unwrap(), label);
            let Text::Source(range) = actual_label else {
                panic!("authored labels remain source-backed")
            };
            assert_eq!(&source[range], label);
        }
    }
}

#[test]
fn reference_syntax_distinguishes_escaped_brackets_after_backslash_runs() {
    for pairs in [0, 1, 16, 128] {
        let slashes = "\\".repeat(pairs * 2);
        for label in [
            format!("a{slashes}"),
            format!("a{slashes}\\]z"),
            format!("a{slashes}\\[z"),
        ] {
            for (authored, expected) in [
                (format!("[{label}]"), ReferenceKind::Shortcut),
                (format!("![{label}][]"), ReferenceKind::Collapsed),
                (format!("![image][{label}]"), ReferenceKind::Full),
            ] {
                let source = format!("{authored}\n\n[{label}]: /target");
                let document = Document::parse(source.as_str(), &ParseOptions::default()).unwrap();
                let node = document
                    .root()
                    .descendants()
                    .find(|node| {
                        matches!(
                            node.kind(),
                            EventKind::Start(Tag::Link { .. } | Tag::Image { .. })
                        )
                    })
                    .unwrap();
                let Some((kind, actual)) = reference(&document, node) else {
                    panic!("missing reference for {:?}", authored)
                };
                assert_eq!(kind, expected);
                assert_eq!(actual, label);
            }
        }
    }
}

/// Escapes and character references in fence info are decoded under every preset (#188).
#[test]
fn code_info_is_decoded_under_every_preset() {
    for options in &[
        ParseOptions::default(),
        ParseOptions::gfm(),
        ParseOptions::commonmark(),
    ] {
        let source = "```\\~&amp; y\nv\n```\n";
        let info = "~& y";
        let markdown = "```~& y\nv\n```\n";
        let document = Document::parse(source, options).unwrap();
        let node = document.root().first_child().unwrap();
        let EventKind::CodeBlock {
            info: Some(parsed), ..
        } = node.kind()
        else {
            panic!("{:?}", source);
        };
        assert_eq!(parsed.resolve(source).unwrap(), info, "{:?}", source);
        let written = support::fixture::to_markdown(&document).unwrap();
        assert_eq!(written, markdown, "{:?}", source);
        let reread = Document::parse(written.as_str(), options).unwrap();
        let node = reread.root().first_child().unwrap();
        let EventKind::CodeBlock {
            info: Some(reread_info),
            ..
        } = node.kind()
        else {
            panic!("{:?}", written);
        };
        assert_eq!(reread_info.resolve(&written).unwrap(), info, "{:?}", source);
    }
}

#[test]
fn every_parser_path_builds_the_document_that_parsing_does() {
    use base_markdown::{DocumentBuilder, EventParser, IncrementalParser};
    let options = ParseOptions::default();
    let label = "a".repeat(997);
    for source in [
        // The reference's source span holds the `>` its label continues after, which the
        // parser does not read as part of it (#192).
        format!("[{label} b]: /u\n\n> [x][{label}\n> b]\n"),
        "[a b]: /u\n\n> [a\n> b] [c][a\n> b] ![a\n> b][]\n".to_string(),
        "[^1]: n\n\n> [^1\n> ] [^1]\n".to_string(),
    ] {
        let parsed = Document::parse(source.clone(), &options).unwrap();
        let nodes = |document: &Document<String>| {
            document
                .slots()
                .flatten()
                .map(|node| format!("{:?} {:?}", node.kind, node.span))
                .collect::<Vec<_>>()
        };
        let events: Vec<_> = EventParser::new(&source, &options)
            .map(Result::unwrap)
            .collect();
        let mut builder = DocumentBuilder::new();
        builder
            .consume(&mut events.iter().cloned().map(Ok), usize::MAX)
            .unwrap();
        let built = builder
            .finish(
                source.clone(),
                base_markdown::MarkdownOptions::default(),
                base_markdown::Editor::commit,
            )
            .unwrap();
        assert_eq!(nodes(&built), nodes(&parsed), "{:?}", source);
        let mut parser = IncrementalParser::new(&options);
        let mut incremental = vec![events[0].clone()];
        for line in source.split_inclusive('\n') {
            incremental.extend(parser.push(line));
        }
        incremental.extend(parser.finish());
        incremental.push(events.last().unwrap().clone());
        let mut builder = DocumentBuilder::new();
        builder
            .consume(&mut incremental.into_iter().map(Ok), usize::MAX)
            .unwrap();
        let built = builder
            .finish(
                source.clone(),
                base_markdown::MarkdownOptions::default(),
                base_markdown::Editor::commit,
            )
            .unwrap();
        assert_eq!(nodes(&built), nodes(&parsed), "{:?}", source);
        assert_eq!(to_markdown(&built).unwrap(), source);
    }
}

/// `set_text` checks a value as every path that adds a value checks one: text holds any text but
/// NUL, and a soft break `\n`, the line ending the parser stores for one, as the writer writes it
/// as a line ending whatever it holds. Any other is rejected with `StreamError::InvalidValue`, and
/// the node left as it was, whether a range of the source, a constant or a value set before, so a
/// failed edit changes nothing (#257).
#[test]
fn set_text_rejects_an_invalid_value_and_changes_nothing() {
    use base_markdown::stream::StreamError;
    let document = Document::parse("a\nb\n".to_owned(), &ParseOptions::default()).unwrap();
    edit(document, |mut editor| {
        let paragraph = editor.children(editor.root_id()).next().unwrap();
        let children: Vec<_> = editor.children(paragraph).collect();
        let (parsed, soft_break) = (children[0], children[1]);
        let literal = editor
            .append_child(paragraph, EventKind::Text(Text::Literal("c")))
            .unwrap();
        let set = editor
            .append_child(paragraph, EventKind::Text(Text::Literal("d")))
            .unwrap();
        editor.set_text(set, "de").unwrap();
        editor.set_text(soft_break, "\n").unwrap();
        // The arena, as it shows whether each value is still a range of the source.
        let state =
            |editor: &Editor<String>| format!("{:?}", editor.view().slots().collect::<Vec<_>>());
        let before = state(&editor);
        for id in [parsed, soft_break, literal, set] {
            assert!(matches!(
                editor.set_text(id, "x\0y"),
                Err(StreamError::InvalidValue)
            ));
            assert_eq!(state(&editor), before);
        }
        for value in ["", " ", "\r\n", "\r", "\n\n", "x"] {
            assert!(
                matches!(
                    editor.set_text(soft_break, value),
                    Err(StreamError::InvalidValue)
                ),
                "{:?}",
                value
            );
            assert!(
                matches!(
                    editor.set_kind(soft_break, EventKind::SoftBreak(Text::Literal(value))),
                    Err(StreamError::InvalidValue)
                ),
                "{:?}",
                value
            );
            assert_eq!(state(&editor), before);
        }
        assert_eq!(editor.view().html(), "<p>a\nbcde</p>\n");
        // A node that is not text or a soft break is rejected.
        assert!(matches!(
            editor.set_text(paragraph, "x"),
            Err(StreamError::InvalidRange)
        ));
        assert_eq!(state(&editor), before);
    });
}
