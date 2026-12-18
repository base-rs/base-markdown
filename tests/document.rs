// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

use base_markdown::{
    stream::{EventKind, Reference, Tag, Target, Text},
    CompileOptions, Document, HeadingOptions, LinkForm, NodeSyntax, Options, ParseOptions,
    ReferenceKind,
};

fn html<S: AsRef<str>>(document: &Document<S>) -> String {
    let mut output = String::new();
    document
        .render_html(&CompileOptions::default(), &mut output)
        .unwrap();
    output
}
// Give the root of `document` the frontmatter body `body`, keeping its line ending.
fn set_frontmatter<S: AsRef<str>>(
    document: &mut Document<S>,
    body: &str,
) -> Result<(), base_markdown::stream::StreamError> {
    let root = document.root();
    let EventKind::Start(Tag::Document { line_ending, .. }) = &document.node(root).unwrap().kind
    else {
        panic!("the root is a document");
    };
    let line_ending = line_ending.clone();
    document.set_kind(
        root,
        EventKind::Start(Tag::Document {
            line_ending,
            frontmatter: Some(body.to_owned().into()),
        }),
    )
}

fn empty() -> Document {
    Document::parse(String::new(), &ParseOptions::default()).unwrap()
}

#[test]
fn set_text_replaces_source_backed_constant_and_owned_values() {
    let source = "source";
    let mut document = Document::parse(source, &ParseOptions::default()).unwrap();
    let paragraph = document.children(document.root()).next().unwrap();
    let parsed = document.children(paragraph).next().unwrap();
    let literal = document
        .append_child(paragraph, EventKind::Text(Text::Literal("literal")))
        .unwrap();
    let owned = document
        .append_child(
            paragraph,
            EventKind::Text(Text::from(String::from("owned"))),
        )
        .unwrap();
    for (id, original) in [(parsed, "source"), (literal, "literal"), (owned, "owned")] {
        assert_eq!(document.text_content(id), original);
        let value = format!("{}!?", document.text_content(id));
        document.set_text(id, value).unwrap();
    }
    assert_eq!(document.source(), source);
    assert_eq!(html(&document), "<p>source!?literal!?owned!?</p>");
}

#[test]
fn node_ids_remain_stable_when_subtrees_are_reordered_detached_and_reattached() {
    let mut document = empty();
    let root = document.root();
    let first = document
        .append_child(root, EventKind::Start(Tag::Paragraph))
        .unwrap();
    let a = document
        .append_child(first, EventKind::Text(Text::Literal("a")))
        .unwrap();
    let second = document
        .append_child(root, EventKind::Start(Tag::BlockQuote))
        .unwrap();
    let nested = document
        .append_child(second, EventKind::Start(Tag::Paragraph))
        .unwrap();
    let b = document
        .append_child(nested, EventKind::Text(Text::Literal("b")))
        .unwrap();
    let c = document
        .append_child(first, EventKind::Text(Text::Literal("c")))
        .unwrap();
    assert_eq!(
        html(&document),
        "<p>ac</p>\n<blockquote>\n<p>b</p>\n</blockquote>"
    );
    document.attach(first, b, Some(c)).unwrap();
    assert_eq!(document.children(first).collect::<Vec<_>>(), [a, b, c]);
    assert_eq!(document.text_content(first), "abc");
    document.attach(first, b, Some(a)).unwrap();
    document.attach(first, b, Some(b)).unwrap();
    document.attach(first, b, None).unwrap();
    assert_eq!(document.children(first).collect::<Vec<_>>(), [a, c, b]);
    document.detach(a).unwrap();
    document.detach(a).unwrap();
    assert_eq!(document.text_content(a), "a");
    assert_eq!(document.node(a).unwrap().parent(), None);
    let extracted = document.extract_children(first).unwrap();
    assert_eq!(extracted, [c, b]);
    for id in extracted {
        document.attach(nested, id, None).unwrap();
    }
    assert_eq!(document.text_content(second), "cb");
    document.attach(root, second, Some(first)).unwrap();
    assert_eq!(
        document.descendants(root).collect::<Vec<_>>(),
        [root, second, nested, c, b, first]
    );
    assert_eq!(document.subtree_events(second).count(), 6);
    let clone = document.clone();
    assert_eq!(html(&clone), html(&document));
}

#[test]
fn rejected_structural_edits_preserve_the_tree() {
    let mut document = empty();
    let root = document.root();
    let heading = document
        .append_child(root, EventKind::Start(Tag::Heading(1)))
        .unwrap();
    let text = document
        .append_child(heading, EventKind::Text(Text::Literal("title")))
        .unwrap();
    let footnote = document
        .append_child(
            root,
            EventKind::Start(Tag::FootnoteDefinition {
                identifier: Text::Literal("X"),
                label: None,
            }),
        )
        .unwrap();
    let original = html(&document);
    assert!(document.detach(root).is_err());
    assert!(document.attach(heading, root, None).is_err());
    assert!(document.attach(heading, heading, None).is_err());
    assert!(document.attach(text, heading, None).is_err());
    assert!(document.attach(heading, footnote, None).is_err());
    assert!(document.attach(root, footnote, Some(text)).is_err());
    assert!(document.append_child(text, EventKind::Rule).is_err());
    assert!(document
        .append_child(
            root,
            EventKind::Start(Tag::Document {
                line_ending: None,
                frontmatter: None
            })
        )
        .is_err());
    assert!(document
        .append_child(root, EventKind::Start(Tag::Heading(7)))
        .is_err());
    assert!(document
        .append_child(root, EventKind::Start(Tag::Heading(0)))
        .is_err());
    assert!(document
        .append_child(root, EventKind::Text(Text::Source(0..1)))
        .is_err());
    assert!(document
        .append_child(heading, EventKind::Start(Tag::Heading(2)))
        .is_err());
    assert_eq!(html(&document), original);
    // These IDs are outside this document's arena.
    let larger = Document::parse("a *b* c **d** e", &ParseOptions::default()).unwrap();
    let foreign = larger.descendants(larger.root()).last().unwrap();
    assert!(document.node(foreign).is_none());
    assert_eq!(document.children(foreign).count(), 0);
    assert_eq!(document.descendants(foreign).count(), 0);
    assert_eq!(document.subtree_events(foreign).count(), 0);
    assert!(document.syntax(foreign).is_none());
    assert!(document.detach(foreign).is_err());
    assert!(document.attach(root, foreign, None).is_err());
    assert!(document.attach(root, text, Some(foreign)).is_err());
    assert!(document.extract_children(foreign).is_err());
    assert!(document.set_syntax(foreign, None).is_err());
    assert!(document
        .render_node(foreign, &CompileOptions::default(), &mut String::new())
        .is_err());
    assert!(document
        .replace_heading_section(foreign, 0, &empty(), true, true)
        .is_err());
}

// Attaching a node below itself is rejected whichever is deeper, the new parent or the subtree
// being moved, and anything else in the nest moves.
#[test]
fn attaching_a_node_below_itself_is_rejected_at_any_depth() {
    let quotes = |document: &Document| -> Vec<_> {
        let mut quotes = Vec::new();
        let mut at = document.root();
        while let Some(quote) = document.children(at).find(|&id| {
            matches!(
                document.node(id).unwrap().kind,
                EventKind::Start(Tag::BlockQuote)
            )
        }) {
            quotes.push(quote);
            at = quote;
        }
        quotes
    };
    let mut document = Document::parse(
        "> a\n> > b\n> > > c\n> > > > d\n> > > > > e\n".to_owned(),
        &ParseOptions::default(),
    )
    .unwrap();
    let nest = quotes(&document);
    assert_eq!(nest.len(), 5);
    let original = html(&document);
    for (outer, &quote) in nest.iter().enumerate() {
        for &inner in &nest[outer..] {
            assert!(matches!(
                document.attach(inner, quote, None),
                Err(base_markdown::stream::StreamError::Unbalanced)
            ));
        }
    }
    assert_eq!(html(&document), original);
    // The paragraph of the deepest quote moves to the top of the nest and back, and the deepest
    // quote moves up to the end of the second, after the quote that held it.
    let deepest = nest[4];
    let paragraph = document.children(deepest).next().unwrap();
    document.attach(nest[0], paragraph, None).unwrap();
    assert_eq!(document.children(nest[0]).last(), Some(paragraph));
    document.attach(deepest, paragraph, None).unwrap();
    document.attach(nest[1], deepest, None).unwrap();
    assert_eq!(document.children(nest[1]).last(), Some(deepest));
    assert_eq!(quotes(&document), nest[..4]);

    // In a chain of quotes that each hold only the next, down to an empty list, the list is as
    // deep below each quote as the quote's subtree is large, so finding the cycle is as late as
    // it can be. A list holds no quote, so a check that let the cycle through would give
    // `InvalidNesting`, not hang.
    let mut document = empty();
    let mut chain = vec![document.root()];
    for _ in 0..5 {
        let parent = *chain.last().unwrap();
        chain.push(
            document
                .append_child(parent, EventKind::Start(Tag::BlockQuote))
                .unwrap(),
        );
    }
    let parent = *chain.last().unwrap();
    let list = document
        .append_child(
            parent,
            EventKind::Start(Tag::List {
                start: None,
                tight: true,
            }),
        )
        .unwrap();
    let original = html(&document);
    for &quote in &chain[1..] {
        assert!(matches!(
            document.attach(list, quote, None),
            Err(base_markdown::stream::StreamError::Unbalanced)
        ));
    }
    assert_eq!(html(&document), original);
}

/// The form and label of the reference that link or image `id` was written as.
fn reference<S: AsRef<str>>(
    document: &Document<S>,
    id: base_markdown::NodeId,
) -> Option<(ReferenceKind, String)> {
    match &document.node(id)?.kind {
        EventKind::Start(Tag::Link(target) | Tag::Image(target)) => {
            target.reference().map(|reference| {
                (
                    reference.kind,
                    reference
                        .label
                        .resolve(document.source())
                        .unwrap()
                        .to_string(),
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
        let mut document = Document::parse(source, &ParseOptions::default()).unwrap();
        let id = document
            .descendants(document.root())
            .find(|id| {
                matches!(
                    document.node(*id).unwrap().kind,
                    EventKind::Start(Tag::Link { .. } | Tag::Image { .. })
                )
            })
            .unwrap();
        // The parser records the reference it read in the event, and a reference has no
        // other syntax.
        let Some((actual, value)) = reference(&document, id) else {
            panic!("{:?}", source)
        };
        assert_eq!(actual, kind);
        assert_eq!(value, label);
        assert!(document.syntax(id).is_none());
        document.set_syntax(id, None).unwrap();
        assert_eq!(reference(&document, id), Some((kind, label.to_string())));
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
        let mut document = Document::parse(source, &Options::gfm().parse).unwrap();
        let mut forms = document
            .descendants(document.root())
            .filter_map(|id| document.syntax(id).map(|syntax| (id, syntax)));
        let (id, syntax) = forms.next().unwrap();
        assert_eq!(syntax, NodeSyntax::Link { form }, "{source:?}");
        assert!(forms.next().is_none());
        document
            .set_syntax(
                id,
                Some(NodeSyntax::Link {
                    form: LinkForm::Explicit,
                }),
            )
            .unwrap();
        assert_eq!(
            document.syntax(id),
            Some(NodeSyntax::Link {
                form: LinkForm::Explicit
            })
        );
        document.set_syntax(id, None).unwrap();
        assert!(document.syntax(id).is_none());
    }
    // Images are always written explicitly, so the form belongs to links only.
    let mut document = Document::parse("![a](/u)", &ParseOptions::default()).unwrap();
    let image = document
        .descendants(document.root())
        .find(|&id| {
            matches!(
                document.node(id).unwrap().kind,
                EventKind::Start(Tag::Image { .. })
            )
        })
        .unwrap();
    assert!(document.syntax(image).is_none());
    assert!(document
        .set_syntax(
            image,
            Some(NodeSyntax::Link {
                form: LinkForm::Bare
            })
        )
        .is_err());
    let mut document =
        Document::parse("```rust key=&amp;\\!\nx\n```", &ParseOptions::default()).unwrap();
    let id = document.children(document.root()).next().unwrap();
    let EventKind::CodeBlock {
        info: Some(info), ..
    } = &document.node(id).unwrap().kind
    else {
        panic!()
    };
    assert_eq!(info.resolve(document.source()).unwrap(), "rust key=&!");
    assert!(document.syntax(id).is_none());
    let kind = document.node(id).unwrap().kind.clone();
    document.set_kind(id, kind).unwrap();
    assert!(document.syntax(id).is_none());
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
        let mut document = Document::parse(source, &options).unwrap();
        let root = document.root();
        let before = document.frontmatter().unwrap().to_owned();
        assert!(!before.contains("---"));
        assert!(matches!(
            document.syntax(root),
            Some(NodeSyntax::Frontmatter { .. })
        ));
        // A body is its lines, each with its line ending, so one without a final line ending is
        // rejected, and the root keeps its fences.
        let edited = format!("{before}edited!");
        assert!(matches!(
            set_frontmatter(&mut document, &edited),
            Err(base_markdown::stream::StreamError::InvalidValue)
        ));
        set_frontmatter(&mut document, &format!("{edited}\n")).unwrap();
        assert_eq!(
            document.frontmatter(),
            Some(format!("{before}edited!\n").as_str())
        );
        assert!(matches!(
            document.syntax(root),
            Some(NodeSyntax::Frontmatter { .. })
        ));
        assert_eq!(html(&document), "");
        let output = base_markdown::to_markdown(&document).unwrap();
        let reparsed = Document::parse(output.as_str(), &options).unwrap();
        assert_eq!(
            reparsed.frontmatter(),
            Some(format!("{before}edited!\n").as_str())
        );
    }
    // A built document gets frontmatter through its root, and the fences through its syntax.
    let mut document = empty();
    let root = document.root();
    assert!(document.frontmatter().is_none());
    document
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
    document.set_syntax(root, Some(syntax)).unwrap();
    assert_eq!(document.frontmatter(), Some(""));
    assert_eq!(base_markdown::to_markdown(&document).unwrap(), "---\n---\n");
}

#[test]
fn section_replacement_copies_values_without_retaining_another_source_buffer() {
    for (replace_heading, remove_subsections, expected) in [
        (false, false, "TitleNEWNestednestedOtherend"),
        (false, true, "TitleNEWOtherend"),
        (true, false, "NEWNestednestedOtherend"),
        (true, true, "NEWOtherend"),
    ] {
        let mut document = Document::parse(
            "# Title\n\nold\n\n## Nested\n\nnested\n\n# Other\n\nend".to_owned(),
            &ParseOptions::default(),
        )
        .unwrap();
        let root = document.root();
        let replacement = Document::parse("NEW".to_owned(), &ParseOptions::default()).unwrap();
        assert!(document
            .replace_heading_section(root, 0, &replacement, replace_heading, remove_subsections)
            .unwrap());
        drop(replacement);
        assert_eq!(document.text_content(root), expected);
        assert!(!document
            .replace_heading_section(root, 999, &empty(), true, true)
            .unwrap());
        let text = document
            .descendants(root)
            .find(|id| matches!(document.node(*id).unwrap().kind, EventKind::Text(_)))
            .unwrap();
        assert!(!document
            .replace_heading_section(text, 0, &empty(), true, true)
            .unwrap());
    }
    let mut document = Document::parse("# Last", &ParseOptions::default()).unwrap();
    let root = document.root();
    assert!(document
        .replace_heading_section(root, 0, &empty(), false, true)
        .unwrap());
    assert_eq!(document.text_content(root), "Last");
    let mut replacement = Document::parse(
        "## New\n\n[link][Ref]\n\n[Ref]: /u\n\n```rust meta\nx\n```",
        &ParseOptions::default(),
    )
    .unwrap();
    let paragraph = replacement
        .children(replacement.root())
        .find(|id| {
            matches!(
                replacement.node(*id).unwrap().kind,
                EventKind::Start(Tag::Paragraph { .. })
            )
        })
        .unwrap();
    replacement
        .attach(replacement.root(), paragraph, None)
        .unwrap();
    document
        .replace_heading_section(root, 0, &replacement, true, true)
        .unwrap();
    assert!(base_markdown::to_markdown(&document)
        .unwrap()
        .contains("[link](/u)"));
    assert!(base_markdown::to_markdown(&document)
        .unwrap()
        .contains("rust meta"));
}

#[test]
fn heading_anchors_follow_the_shared_html_writer_after_edits() {
    let mut document = Document::parse(
        "# Same\n\n## Same\n\n### Same-2\n\n# Same\n\n# ![alt *text*](u) and `code`\n\n## A<br>B",
        &ParseOptions::default(),
    )
    .unwrap();
    let headings = document.headings(&HeadingOptions::default());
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
    let filtered = document.headings(&HeadingOptions {
        minimum_level: 2,
        maximum_level: 3,
    });
    assert_eq!(filtered[0].anchor, "same-2");
    assert!(document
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
    let heading = filtered[0].node;
    let text = document.children(heading).next().unwrap();
    let value = format!("{} edited", document.text_content(text));
    document.set_text(text, value).unwrap();
    assert_eq!(
        document.headings(&HeadingOptions::default())[1].anchor,
        "same-edited"
    );
}

#[test]
fn heading_anchors_reserve_authored_and_generated_suffixes() {
    let titles = [
        "A", "A-2", "A", "A-3", "A", "A-2", "A-2-2", "A-2", "", "", "-2", "",
    ];
    let source = titles.map(|title| format!("# {title}\n\n")).concat();
    let document = Document::parse(&source, &ParseOptions::default()).unwrap();
    let anchors: Vec<_> = document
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
    let mut document =
        Document::parse("- first\n- second\n\noutside", &ParseOptions::default()).unwrap();
    let root = document.root();
    let list = document.children(root).next().unwrap();
    let first = document.children(list).next().unwrap();
    let paragraph = document.children(first).next().unwrap();
    assert!(html(&document).starts_with("<ul>\n<li>first</li>"));
    document.attach(root, paragraph, None).unwrap();
    assert!(html(&document).ends_with("<p>first</p>"));
    document.attach(first, paragraph, None).unwrap();
    assert!(html(&document).contains("<li>first</li>"));
    let code = document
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
    assert!(html(&document).contains("</code></pre>\n</li>"));
    document.detach(code).unwrap();
    assert!(html(&document).contains("<li>first</li>"));
    document
        .set_kind(
            list,
            EventKind::Start(Tag::List {
                start: None,
                tight: false,
            }),
        )
        .unwrap();
    assert!(html(&document).contains("<li>\n<p>first</p>\n</li>"));
    document.detach(paragraph).unwrap();
    let mut output = String::new();
    document
        .render_node(paragraph, &CompileOptions::default(), &mut output)
        .unwrap();
    assert_eq!(output, "<p>first</p>");
}

#[test]
fn authored_metadata_handles_custom_provenance_without_assuming_markdown_syntax() {
    use base_markdown::{
        stream::{Event, TagKind},
        AstBuilder,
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
        let mut builder = AstBuilder::new();
        builder
            .consume(&mut events.into_iter(), usize::MAX)
            .unwrap();
        builder.finish(raw.to_owned()).unwrap()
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
        let mut builder = AstBuilder::new();
        builder
            .consume(&mut events.into_iter(), usize::MAX)
            .unwrap();
        builder.finish(raw.to_owned()).unwrap()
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
        let id = document.children(document.root()).next().unwrap();
        assert!(document.syntax(id).is_none(), "{:?}", raw);
    }
    for raw in ["plain", "[^missing", "[^a\\]"] {
        let document = custom(
            raw,
            EventKind::FootnoteReference {
                identifier: Text::Literal("X"),
                label: None,
            },
        );
        assert!(document
            .syntax(document.children(document.root()).next().unwrap())
            .is_none());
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
        assert!(document
            .syntax(document.children(document.root()).next().unwrap())
            .is_none());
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
        assert!(document.syntax(document.root()).is_none(), "{:?}", raw);
    }
    // A custom producer can supply a body range and explicit fences without storing fenced source.
    let mut document = with_frontmatter("prebody\n", 3..8);
    let root = document.root();
    document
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
    assert_eq!(document.frontmatter(), Some("body\n"));
    // Frontmatter at the start of the source has its fences inferred.
    let document = with_frontmatter("---\nbody\n---", 4..9);
    assert!(matches!(
        document.syntax(document.root()),
        Some(NodeSyntax::Frontmatter { .. })
    ));
}

#[test]
fn heading_anchors_collapse_adjacent_unicode_whitespace() {
    let document = Document::parse("# A \t\u{2003} B", &ParseOptions::default()).unwrap();
    let headings = document.headings(&HeadingOptions::default());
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
    let markdown = base_markdown::to_markdown(&document).unwrap();
    assert!(markdown.contains("[^a\\]b]"));
    assert_eq!(
        html(&document),
        base_markdown::to_html_with_options(&markdown, &options)
    );
    let source = "```r\0ust extra &amp;\nx\n```\n";
    let document = Document::parse(source, &ParseOptions::default()).unwrap();
    let id = document.children(document.root()).next().unwrap();
    let EventKind::CodeBlock {
        info: Some(info), ..
    } = &document.node(id).unwrap().kind
    else {
        panic!()
    };
    // NUL is replaced in the info string, and so in the language (#144).
    assert_eq!(info.resolve(source).unwrap(), "r\u{FFFD}ust extra &");
    let markdown = base_markdown::to_markdown(&document).unwrap();
    assert!(
        markdown.contains("extra &"),
        "{:?}; {:?}",
        markdown,
        document.node(id).unwrap().kind
    );
    assert_eq!(html(&document), base_markdown::to_html(&markdown));
}

#[test]
fn copied_references_keep_bound_targets_and_unbound_text() {
    for missing in [false, true] {
        let mut document = Document::parse(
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
            let definitions: Vec<_> = replacement
                .children(replacement.root())
                .filter(|id| {
                    matches!(
                        replacement.node(*id).unwrap().kind,
                        EventKind::Definition { .. }
                    )
                })
                .collect();
            for id in definitions {
                replacement.detach(id).unwrap();
            }
        }
        let root = document.root();
        let index = document
            .children(root)
            .position(|id| document.text_content(id) == "Replace")
            .unwrap();
        document
            .replace_heading_section(root, index, &replacement, true, true)
            .unwrap();
        drop(replacement);
        let markdown = base_markdown::to_markdown(&document).unwrap();
        // A bound reference leads where it did, whatever this document defines; an unbound one
        // is copied as the text it rendered as, which this document's definition does not bind.
        if missing {
            assert!(!markdown.contains("[x][ref]"), "{:?}", markdown);
            assert!(html(&document).contains("<p>[x][ref] ![y][ref] <a"));
            assert!(!html(&document).contains("/old\">x"));
        } else {
            assert!(markdown.contains("[x](/new \"title\") ![y](/new \"title\")"));
            assert!(html(&document).contains("<a href=\"/new\" title=\"title\">x</a>"));
        }
        // The replacement's definition is not copied, as nothing copied names it, so this
        // document's stays the only one.
        assert!(markdown.contains("[ref]: /old\n"), "{:?}", markdown);
        assert!(!markdown.contains("[ref]: /new"), "{:?}", markdown);
        // A link's form is its own, so it is copied.
        assert!(markdown.contains("<https://a.b>"));
        assert_eq!(
            html(&document).trim_end(),
            base_markdown::to_html(&markdown).trim_end()
        );
    }
}

#[test]
fn copied_sections_materialize_frontmatter_footnotes_and_edited_values() {
    let mut options = Options::gfm();
    options.parse.frontmatter = true;
    let mut replacement=Document::parse("--- custom\nbody\n---\n\n- a\n\n  b\n\nNote[^Mixed] &amp;.\n\n[^Mixed]: Body.\n\n```rust meta\nx\n```\n".to_owned(),&options.parse).unwrap();
    set_frontmatter(&mut replacement, "body\nedited\n").unwrap();
    let text = replacement
        .descendants(replacement.root())
        .find(|id| matches!(replacement.node(*id).unwrap().kind, EventKind::Text(_)))
        .unwrap();
    let value = format!("{}!", replacement.text_content(text));
    replacement.set_text(text, value).unwrap();
    let mut document = Document::parse("# Old".to_owned(), &options.parse).unwrap();
    document
        .replace_heading_section(document.root(), 0, &replacement, true, true)
        .unwrap();
    let markdown = base_markdown::to_markdown(&document).unwrap();
    drop(replacement);
    // The frontmatter belongs to the replacement's root, not to its content, so it is not copied.
    assert!(!markdown.contains("custom"));
    assert!(markdown.contains("[^Mixed]"));
    assert!(markdown.contains("rust meta"));
    assert_eq!(document.frontmatter(), None);
    assert_eq!(
        html(&document).trim_end(),
        base_markdown::to_html_with_options(&markdown, &options).trim_end()
    );
}

#[test]
fn custom_heading_helpers_capture_the_same_leaf_set_and_line_endings_as_html() {
    let mut document = empty();
    let root = document.root();
    let title = document
        .append_child(root, EventKind::Start(Tag::Heading(1)))
        .unwrap();
    document
        .append_child(title, EventKind::Text(Text::Literal("Title")))
        .unwrap();
    // A heading holds only phrasing.
    assert!(matches!(
        document.append_child(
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
        let heading = document
            .append_child(root, EventKind::Start(Tag::Heading(2)))
            .unwrap();
        document
            .append_child(heading, EventKind::Text(Text::Literal(ending)))
            .unwrap();
    }
    // A heading of level 3 to 6 holds no break, which only a setext heading has.
    let heading = document
        .append_child(root, EventKind::Start(Tag::Heading(2)))
        .unwrap();
    document
        .append_child(
            heading,
            EventKind::Code {
                value: Text::Literal("x"),
                language: None,
            },
        )
        .unwrap();
    document
        .append_child(heading, EventKind::HardBreak)
        .unwrap();
    assert_eq!(document.text_content(title), "Title");
    let headings = document.headings(&HeadingOptions::default());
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
    document.render_node(root, &options, &mut output).unwrap();
    for entry in headings {
        assert!(output.contains(&format!("id=\"{}\"", entry.anchor)));
    }
}

#[test]
fn item_source_spacing_preserves_crlf_boundaries_and_detached_hints() {
    use base_markdown::{
        stream::{Event, TagKind},
        AstBuilder,
    };

    // Custom producers may end sibling provenance before, within, or after CRLF.
    // A previous span ending in CR/LF still requires only one ending in the gap.
    for (source, previous_end, next_start, spread) in [
        ("a\r\nb", 1, 3, false),
        ("a\r\nb", 2, 3, true),
        ("a\r\nb", 3, 3, false),
        ("a\r\n\r\nb", 1, 5, true),
        ("a\r\n\r\nb", 3, 5, true),
        ("a\r\r\nb", 1, 4, true),
        ("a\rb", 1, 2, false),
        ("a\nb", 1, 2, false),
        ("a\n\nb", 2, 3, true),
    ] {
        let paragraph = || EventKind::Start(Tag::Paragraph);
        let end = source.len()..source.len();
        let kinds = [
            (
                EventKind::Start(Tag::Document {
                    line_ending: None,
                    frontmatter: None,
                }),
                0..0,
            ),
            (
                EventKind::Start(Tag::List {
                    start: None,
                    tight: true,
                }),
                0..0,
            ),
            (EventKind::Start(Tag::Item { checked: None }), 0..0),
            (paragraph(), 0..previous_end),
            (EventKind::Text(Text::Literal("a")), 0..previous_end),
            (
                EventKind::End(TagKind::Paragraph),
                previous_end..previous_end,
            ),
            (paragraph(), next_start..source.len()),
            (
                EventKind::Text(Text::Literal("b")),
                next_start..source.len(),
            ),
            (EventKind::End(TagKind::Paragraph), end.clone()),
            (EventKind::End(TagKind::Item), end.clone()),
            (EventKind::End(TagKind::List), end.clone()),
            (
                EventKind::End(TagKind::Document),
                source.len()..source.len(),
            ),
        ];
        let mut events =
            IntoIterator::into_iter(kinds).map(|(kind, span)| Ok(Event { kind, span }));
        let mut builder = AstBuilder::new();
        builder.consume(&mut events, usize::MAX).unwrap();
        let mut document = builder.finish(source).unwrap();
        let list = document.children(document.root()).next().unwrap();
        let item = document.children(list).next().unwrap();
        for detached in [false, true] {
            if detached {
                document.detach(item).unwrap();
            }
            assert_eq!(
                document.syntax(item),
                Some(NodeSyntax::ListItem { spread }),
                "{source:?}, {previous_end}..{next_start}, detached={detached}"
            );
        }
    }
}

fn separator<S: AsRef<str>>(document: &Document<S>, id: base_markdown::NodeId) -> bool {
    matches!(document.node(id).unwrap().kind, EventKind::Separator { .. })
}

// An edit of the items of a list, which reports whether it changes the first item's blocks.
type Edit = fn(&mut Document<String>, &[base_markdown::NodeId]) -> bool;

/// An edit that adds, moves or removes a block of an item disconnects the item's syntax, as the
/// source between its blocks no longer separates them as it did, so no edited item reports a
/// spread that the source gave other blocks. A separator is no block, so adding or removing one
/// keeps it, and so does normalizing a parsed document, whose items lose at most copies.
#[test]
fn edits_of_an_items_blocks_disconnect_its_syntax() {
    let spread = Some(NodeSyntax::ListItem { spread: true });
    let parse = |source: &str| Document::parse(source.to_owned(), &ParseOptions::gfm()).unwrap();
    let items = |document: &Document<String>| -> Vec<_> {
        let list = document.children(document.root()).next().unwrap();
        document
            .children(list)
            .filter(|&id| !separator(document, id))
            .collect()
    };
    let source = "- a\n\n  b\n\n- c\n\n  d\n";
    let edits: [(&str, Edit); 9] = [
        ("append a block", |document, items| {
            document
                .append_child(items[0], EventKind::Start(Tag::Paragraph))
                .unwrap();
            true
        }),
        ("append a separator", |document, items| {
            document
                .append_child(
                    items[0],
                    EventKind::Separator {
                        value: Text::Literal("\n"),
                        conditional: false,
                    },
                )
                .unwrap();
            false
        }),
        ("detach a block", |document, items| {
            let last = document
                .children(items[0])
                .filter(|&id| !separator(document, id))
                .last()
                .unwrap();
            document.detach(last).unwrap();
            true
        }),
        ("detach a separator", |document, items| {
            let separator = document
                .children(items[0])
                .find(|&id| separator(document, id))
                .unwrap();
            document.detach(separator).unwrap();
            false
        }),
        ("move a block between items", |document, items| {
            let last = document
                .children(items[0])
                .filter(|&id| !separator(document, id))
                .last()
                .unwrap();
            document.attach(items[1], last, None).unwrap();
            assert_eq!(document.syntax(items[1]), None);
            true
        }),
        ("extract the blocks", |document, items| {
            document.extract_children(items[0]).unwrap();
            true
        }),
        ("parse blocks", |document, items| {
            document.parse_children(items[0], "x\n\ny\n").unwrap();
            true
        }),
        ("insert blocks", |document, items| {
            let source = Document::parse("x\n\ny\n".to_owned(), &ParseOptions::gfm()).unwrap();
            document
                .insert_from(
                    items[0],
                    None,
                    &source,
                    source.children(source.root()),
                    &base_markdown::InsertOptions::default(),
                )
                .unwrap();
            true
        }),
        ("replace a section", |document, items| {
            document.parse_children(items[0], "# h\n\nx\n").unwrap();
            document
                .set_syntax(items[0], Some(NodeSyntax::ListItem { spread: true }))
                .unwrap();
            let replacement = Document::parse("y\n".to_owned(), &ParseOptions::gfm()).unwrap();
            assert!(document
                .replace_heading_section(items[0], 0, &replacement, false, true)
                .unwrap());
            true
        }),
    ];
    for (name, edit) in edits {
        let mut document = parse(source);
        let items = items(&document);
        assert_eq!(document.syntax(items[0]), spread, "{name}");
        let disconnects = edit(&mut document, &items);
        let expected = if disconnects { None } else { spread.clone() };
        assert_eq!(document.syntax(items[0]), expected, "{name}");
        // The reset is an override, which serializes with the others.
        #[cfg(feature = "serde")]
        {
            let read: Document<String> =
                serde_json::from_value(serde_json::to_value(&document).unwrap()).unwrap();
            assert_eq!(read.syntax(items[0]), expected, "{name}");
        }
    }
    // Normalizing a parsed document keeps its items' spread, though it removes a copy from an item
    // or puts a definition that a copy held in its place.
    for source in [
        "- a\n\n  [x]: /u\n  [x]: /v\n\n  b\n",
        "- a\n\n  [^f]: x\n\n  [^f]:\n      [d]: /u\n\n  b\n",
    ] {
        let mut document = parse(source);
        let item = items(&document)[0];
        assert_eq!(document.syntax(item), spread, "{source:?}");
        assert!(!document.is_normalized());
        document.normalize();
        assert_eq!(document.syntax(item), spread, "{source:?}");
    }
    // Normalizing that joins an item's blocks disconnects its syntax, and an item that it
    // removes has none.
    let mut document = parse("- a\n- b\n");
    let items = items(&document);
    document.parse_children(items[0], "x\n\ny\n").unwrap();
    document
        .set_syntax(items[0], Some(NodeSyntax::ListItem { spread: false }))
        .unwrap();
    document.normalize();
    assert_eq!(document.syntax(items[0]), None);
}

/// An item's spread reads whether each block but its last ends with a blank line through the
/// last blocks of the lists, items and footnote definitions that block ends in, so an edit that
/// changes the last block of one of them disconnects the item whose spread reads through it,
/// where that spread is read from the source: inferred, or pinned by normalizing or copying.
/// Syntax set by hand stays. An edit of a block before the last changes no such chain, and the
/// item keeps what was read.
#[test]
fn edits_of_a_chain_of_last_blocks_disconnect_the_item_above_it() {
    let spread = Some(NodeSyntax::ListItem { spread: true });
    let parse = |source: &str| Document::parse(source.to_owned(), &ParseOptions::gfm()).unwrap();
    let items = |document: &Document<String>| -> Vec<base_markdown::NodeId> {
        document
            .descendants(document.root())
            .filter(|&id| {
                matches!(
                    document.node(id).unwrap().kind,
                    EventKind::Start(Tag::Item { .. })
                )
            })
            .collect()
    };
    let paragraph = |document: &mut Document<String>, parent| {
        let paragraph = document
            .append_child(parent, EventKind::Start(Tag::Paragraph))
            .unwrap();
        document
            .append_child(paragraph, EventKind::Text(Text::Literal("z")))
            .unwrap();
    };
    for source in [
        "- - a\n\n  b\n",
        "- - a\n\n  b\n- c\n",
        "1. - a\n\n   [x]: /2\n",
    ] {
        for edit in 0..4 {
            let mut document = parse(source);
            let [outer, inner, ..] = items(&document)[..] else {
                panic!("{:?} holds two items", source);
            };
            assert_eq!(document.syntax(outer), spread, "{source:?}");
            match edit {
                0 => paragraph(&mut document, inner),
                1 => {
                    let first = document.children(inner).next().unwrap();
                    document.detach(first).unwrap();
                }
                2 => {
                    document.extract_children(inner).unwrap();
                }
                _ => {
                    // A new last item of the inner list.
                    let list = document.node(inner).unwrap().parent().unwrap();
                    document
                        .append_child(list, EventKind::Start(Tag::Item { checked: None }))
                        .unwrap();
                }
            }
            assert_eq!(document.syntax(outer), None, "{source:?} {edit}");
            // Syntax set by hand stays through the next edit below, of the inner list's last item.
            document.set_syntax(outer, spread.clone()).unwrap();
            let list = document.node(inner).unwrap().parent().unwrap();
            let last = document
                .children(list)
                .filter(|&id| !separator(&document, id))
                .last()
                .unwrap();
            paragraph(&mut document, last);
            assert_eq!(document.syntax(outer), spread, "{source:?} {edit}");
        }
    }
    // An item before the last of the inner list ends no chain that the outer item reads through.
    let mut document = parse("- - a\n  - b\n\n  c\n");
    let [outer, inner, ..] = items(&document)[..] else {
        panic!("two items");
    };
    paragraph(&mut document, inner);
    assert_eq!(document.syntax(outer), spread);
    // Syntax set by hand before keeps too.
    let mut document = parse("- - a\n\n  b\n");
    let [outer, inner, ..] = items(&document)[..] else {
        panic!("two items");
    };
    let unspread = Some(NodeSyntax::ListItem { spread: false });
    document.set_syntax(outer, unspread.clone()).unwrap();
    paragraph(&mut document, inner);
    assert_eq!(document.syntax(outer), unspread);
    // But an edit of the item's own blocks disconnects it.
    paragraph(&mut document, outer);
    assert_eq!(document.syntax(outer), None);
    // So does the spread that normalizing pins on an item above a copy that it removes.
    let mut document = parse("- - a\n\n    [x]: /1\n    [x]: /2\n\n  b\n");
    let [outer, inner, ..] = items(&document)[..] else {
        panic!("two items");
    };
    document.normalize();
    assert_eq!(document.syntax(outer), spread);
    // Read back from JSON, which holds no pins, the spread is as if set by hand, and stays.
    #[cfg(feature = "serde")]
    {
        let mut read: Document<String> =
            serde_json::from_value(serde_json::to_value(&document).unwrap()).unwrap();
        // So is its copy, which `insert_from` makes from a document read back from JSON.
        let mut copied = parse("");
        let root = copied.root();
        copied
            .insert_from(
                root,
                None,
                &read,
                read.children(read.root()),
                &base_markdown::InsertOptions::default(),
            )
            .unwrap();
        let [copied_outer, copied_inner, ..] = items(&copied)[..] else {
            panic!("two items");
        };
        paragraph(&mut copied, copied_inner);
        assert_eq!(copied.syntax(copied_outer), spread);
        paragraph(&mut read, inner);
        assert_eq!(read.syntax(outer), spread);
    }
    paragraph(&mut document, inner);
    assert_eq!(document.syntax(outer), None);
    // Set by hand over a pin, it stays.
    let mut document = parse("- - a\n\n    [x]: /1\n    [x]: /2\n\n  b\n");
    let [outer, inner, ..] = items(&document)[..] else {
        panic!("two items");
    };
    document.normalize();
    document.set_syntax(outer, spread.clone()).unwrap();
    paragraph(&mut document, inner);
    assert_eq!(document.syntax(outer), spread);
    // So does the spread that copying pins on a copied item, read from its source.
    let source = parse("- - a\n\n  b\n");
    let mut document = parse("");
    let root = document.root();
    document
        .insert_from(
            root,
            None,
            &source,
            source.children(source.root()),
            &base_markdown::InsertOptions::default(),
        )
        .unwrap();
    let [outer, inner, ..] = items(&document)[..] else {
        panic!("two items");
    };
    assert_eq!(document.syntax(outer), spread);
    paragraph(&mut document, inner);
    assert_eq!(document.syntax(outer), None);
    // A copy of an item whose syntax was set by hand has it as set by hand, and keeps it.
    let mut source = parse("- - a\n\n  b\n");
    let source_outer = items(&source)[0];
    source.set_syntax(source_outer, unspread.clone()).unwrap();
    let mut document = parse("");
    let root = document.root();
    document
        .insert_from(
            root,
            None,
            &source,
            source.children(source.root()),
            &base_markdown::InsertOptions::default(),
        )
        .unwrap();
    let [outer, inner, ..] = items(&document)[..] else {
        panic!("two items");
    };
    assert_eq!(document.syntax(outer), unspread);
    paragraph(&mut document, inner);
    assert_eq!(document.syntax(outer), unspread);
    // A block that stops being the last of an item makes that item the one whose spread the
    // chain below the block reads through; syntax set on it by hand stays through edits below.
    let mut document = parse("- - - a\n\n  b\n");
    let [outer, middle, bottom, ..] = items(&document)[..] else {
        panic!("three items");
    };
    paragraph(&mut document, bottom);
    assert_eq!(document.syntax(outer), None);
    paragraph(&mut document, middle);
    assert_eq!(document.syntax(middle), None);
    document.set_syntax(middle, spread.clone()).unwrap();
    paragraph(&mut document, bottom);
    assert_eq!(document.syntax(middle), spread);
    // Normalizing that removes the last block of the chain, as a paragraph an edit emptied,
    // disconnects the item above it too.
    let mut document = parse("- - a\n\n    x\n\n  b\n");
    let [outer, inner, ..] = items(&document)[..] else {
        panic!("two items");
    };
    let last = document.children(inner).last().unwrap();
    let text = document.children(last).next().unwrap();
    document.detach(text).unwrap();
    assert_eq!(document.syntax(outer), spread);
    document.normalize();
    assert_eq!(document.syntax(outer), None);
    // Normalizing that removes a copy that ends the chain keeps the spread the item had, as a
    // copy renders nothing, so a parsed document keeps its own.
    let mut document = parse("- - a\n\n    [x]: /1\n    [x]: /2\n\n  b\n");
    let [outer, ..] = items(&document)[..] else {
        panic!("two items");
    };
    assert_eq!(document.syntax(outer), spread);
    document.normalize();
    assert_eq!(document.syntax(outer), spread);
    // `AstBuilder` rebuilds from events, which hold no syntax, so a rebuilt document reads the
    // spread of every item from the source again.
    let mut document = parse("- - a\n\n  b\n");
    let [outer, inner, ..] = items(&document)[..] else {
        panic!("two items");
    };
    paragraph(&mut document, inner);
    assert_eq!(document.syntax(outer), None);
    let mut builder = base_markdown::AstBuilder::with_options(ParseOptions::gfm());
    builder.consume(&mut document.events(), usize::MAX).unwrap();
    let rebuilt = builder.finish(document.source().to_owned()).unwrap();
    assert!(rebuilt.syntax(outer).is_some());
}

/// A loose list keeps showing that it is loose whatever its items record: a lone item of two
/// blocks is written with a blank line between them, whether it records no spread or none at all.
#[test]
fn a_loose_list_is_written_loose_whatever_its_items_record() {
    for syntax in [Some(NodeSyntax::ListItem { spread: false }), None] {
        let mut document =
            Document::parse("- a\n\n  - x\n".to_owned(), &ParseOptions::gfm()).unwrap();
        let list = document.children(document.root()).next().unwrap();
        let item = document.children(list).next().unwrap();
        document.set_syntax(item, syntax).unwrap();
        let written = base_markdown::to_markdown(&document).unwrap();
        assert_eq!(written, "- a\n\n  - x\n");
    }
}

#[test]
fn item_source_spacing_handles_all_line_endings_and_reordered_provenance() {
    for ending in ["\n", "\r", "\r\n"] {
        let source = format!("- a{ending}{ending}  b{ending}");
        let mut document = Document::parse(source, &ParseOptions::default()).unwrap();
        let list = document.children(document.root()).next().unwrap();
        let item = document.children(list).next().unwrap();
        assert!(matches!(
            document.syntax(item),
            Some(NodeSyntax::ListItem { spread: true })
        ));
        let blocks: Vec<_> = document
            .children(item)
            .filter(|id| {
                matches!(
                    document.node(*id).unwrap().kind,
                    EventKind::Start(Tag::Paragraph { .. })
                )
            })
            .collect();
        // Reordering its blocks disconnects the item's syntax, as the source between them no
        // longer separates them as it did.
        document.attach(item, blocks[1], Some(blocks[0])).unwrap();
        assert!(document.syntax(item).is_none());
    }
    let mut document = empty();
    let root = document.root();
    let paragraph = document
        .append_child(root, EventKind::Start(Tag::Paragraph))
        .unwrap();
    assert!(!document
        .replace_heading_section(root, 0, &empty(), true, true)
        .unwrap());
    assert!(document.node(paragraph).is_some());
}

#[test]
fn section_copy_preserves_nested_siblings_empty_containers_and_insertion_boundaries() {
    let mut replacement = Document::parse(
        "a *b **c** d* e\n\n> q\n>\n> > r\n>\n> s\n\n- u\n  - v\n- w\n\nz".to_owned(),
        &ParseOptions::default(),
    )
    .unwrap();
    let root = replacement.root();
    let empty_quote = replacement
        .append_child(root, EventKind::Start(Tag::BlockQuote))
        .unwrap();
    replacement
        .append_child(empty_quote, EventKind::Start(Tag::Paragraph))
        .unwrap();
    let tail = replacement
        .append_child(root, EventKind::Start(Tag::Paragraph))
        .unwrap();
    replacement
        .append_child(tail, EventKind::Text(Text::Literal("tail")))
        .unwrap();
    let expected = html(&replacement);
    for (prefix, suffix) in [("", ""), ("# Keep\n\nprefix\n\n", "# End\n\nsuffix")] {
        let source = format!("{prefix}# Old\n\nold\n\n{suffix}");
        let mut document = Document::parse(source, &ParseOptions::default()).unwrap();
        let root = document.root();
        let index = document
            .children(root)
            .position(|id| document.text_content(id) == "Old")
            .unwrap();
        let existing: Vec<_> = document.descendants(root).collect();
        document
            .replace_heading_section(root, index, &replacement, true, true)
            .unwrap();
        let prefix_html = base_markdown::to_html(prefix);
        let suffix_html = base_markdown::to_html(suffix);
        let expected = format!("{prefix_html}{expected}\n{suffix_html}");
        assert_eq!(html(&document).trim_end(), expected.trim_end());
        let copied: Vec<_> = document
            .descendants(root)
            .filter(|id| !existing.contains(id))
            .collect();
        // The appended blocks, which have no separator between them, get the one the parser
        // writes there.
        let separators = |document: &Document, ids: &[base_markdown::NodeId]| {
            ids.iter()
                .filter(|&&id| {
                    matches!(document.node(id).unwrap().kind, EventKind::Separator { .. })
                })
                .count()
        };
        let originals: Vec<_> = replacement.descendants(replacement.root()).collect();
        assert_eq!(
            copied.len() - separators(&document, &copied),
            originals.len() - 1 - separators(&replacement, &originals)
        );
        assert!(copied
            .iter()
            .all(|id| document.node(*id).unwrap().span.is_empty()));
    }
}

#[test]
fn section_removal_splices_item_children_and_retains_detached_subtrees() {
    for keep_suffix in [false, true] {
        let mut document = empty();
        let list = document
            .append_child(
                document.root(),
                EventKind::Start(Tag::List {
                    start: None,
                    tight: true,
                }),
            )
            .unwrap();
        let item = document
            .append_child(list, EventKind::Start(Tag::Item { checked: None }))
            .unwrap();
        let paragraph = document
            .append_child(item, EventKind::Start(Tag::Paragraph))
            .unwrap();
        document
            .append_child(paragraph, EventKind::Text(Text::Literal("prefix")))
            .unwrap();
        let heading = document
            .append_child(item, EventKind::Start(Tag::Heading(2)))
            .unwrap();
        let quote = document
            .append_child(item, EventKind::Start(Tag::BlockQuote))
            .unwrap();
        let body = document
            .append_child(quote, EventKind::Start(Tag::Paragraph))
            .unwrap();
        document
            .append_child(body, EventKind::Text(Text::Literal("detached")))
            .unwrap();
        let suffix = keep_suffix.then(|| {
            document
                .append_child(item, EventKind::Start(Tag::Heading(2)))
                .unwrap()
        });
        let original_subtree: Vec<_> = document.descendants(quote).collect();
        document
            .replace_heading_section(item, 1, &empty(), true, true)
            .unwrap();
        assert_eq!(
            document.children(item).collect::<Vec<_>>(),
            core::iter::once(paragraph)
                .chain(suffix)
                .collect::<Vec<_>>()
        );
        for id in [heading, quote] {
            assert_eq!(document.node(id).unwrap().parent(), None);
            assert_eq!(document.node(id).unwrap().next_sibling(), None);
        }
        assert_eq!(
            document.descendants(quote).collect::<Vec<_>>(),
            original_subtree
        );
        assert_eq!(document.text_content(quote), "detached");
        // The item's closing tag has a line break before it when the heading ends it.
        let mut rendered = String::new();
        document
            .render_node(item, &CompileOptions::default(), &mut rendered)
            .unwrap();
        assert_eq!(rendered.ends_with("\n</li>"), keep_suffix, "{}", rendered);
        // The paragraph is in an item of a tight list, alone too.
        let mut rendered = String::new();
        document
            .render_node(paragraph, &CompileOptions::default(), &mut rendered)
            .unwrap();
        assert_eq!(rendered, "prefix");
        document.attach(item, quote, suffix).unwrap();
        assert_eq!(document.text_content(item), "prefixdetached");
        #[cfg(feature = "serde")]
        {
            let restored: Document =
                serde_json::from_value(serde_json::to_value(&document).unwrap()).unwrap();
            assert_eq!(html(&restored), html(&document));
        }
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
            let id = document
                .descendants(document.root())
                .find(|id| {
                    matches!(
                        document.node(*id).unwrap().kind,
                        EventKind::Start(Tag::Link { .. } | Tag::Image { .. })
                    )
                })
                .unwrap();
            let EventKind::Start(
                Tag::Link(Target::Reference(reference)) | Tag::Image(Target::Reference(reference)),
            ) = document.node(id).unwrap().kind.clone()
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
                let id = document
                    .descendants(document.root())
                    .find(|id| {
                        matches!(
                            document.node(*id).unwrap().kind,
                            EventKind::Start(Tag::Link { .. } | Tag::Image { .. })
                        )
                    })
                    .unwrap();
                let Some((kind, actual)) = reference(&document, id) else {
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
        let id = document.children(document.root()).next().unwrap();
        let EventKind::CodeBlock {
            info: Some(parsed), ..
        } = &document.node(id).unwrap().kind
        else {
            panic!("{:?}", source);
        };
        assert_eq!(parsed.resolve(source).unwrap(), info, "{:?}", source);
        let written = base_markdown::markdown::to_markdown(&document).unwrap();
        assert_eq!(written, markdown, "{:?}", source);
        let reread = Document::parse(written.as_str(), options).unwrap();
        let id = reread.children(reread.root()).next().unwrap();
        let EventKind::CodeBlock {
            info: Some(reread_info),
            ..
        } = &reread.node(id).unwrap().kind
        else {
            panic!("{:?}", written);
        };
        assert_eq!(reread_info.resolve(&written).unwrap(), info, "{:?}", source);
    }
}

#[test]
fn every_parser_path_builds_the_document_that_parsing_does() {
    use base_markdown::{markdown::to_markdown, AstBuilder, EventParser, IncrementalParser};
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
                .nodes()
                .iter()
                .map(|node| format!("{:?} {:?}", node.kind, node.span))
                .collect::<Vec<_>>()
        };
        let events: Vec<_> = EventParser::new(&source, &options)
            .map(Result::unwrap)
            .collect();
        let mut builder = AstBuilder::new();
        builder
            .consume(&mut events.iter().cloned().map(Ok), usize::MAX)
            .unwrap();
        let built = builder.finish(source.clone()).unwrap();
        assert_eq!(nodes(&built), nodes(&parsed), "{:?}", source);
        let mut parser = IncrementalParser::new(&options);
        let mut incremental = vec![events[0].clone()];
        for line in source.split_inclusive('\n') {
            incremental.extend(parser.push(line));
        }
        incremental.extend(parser.finish());
        incremental.push(events.last().unwrap().clone());
        let mut builder = AstBuilder::new();
        builder
            .consume(&mut incremental.into_iter().map(Ok), usize::MAX)
            .unwrap();
        let built = builder.finish(source.clone()).unwrap();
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
    let mut document = Document::parse("a\nb\n".to_owned(), &ParseOptions::default()).unwrap();
    let paragraph = document.children(document.root()).next().unwrap();
    let children: Vec<_> = document.children(paragraph).collect();
    let (parsed, soft_break) = (children[0], children[1]);
    let literal = document
        .append_child(paragraph, EventKind::Text(Text::Literal("c")))
        .unwrap();
    let set = document
        .append_child(paragraph, EventKind::Text(Text::Literal("d")))
        .unwrap();
    document.set_text(set, "de").unwrap();
    document.set_text(soft_break, "\n").unwrap();
    // The arena, as it shows whether each value is still a range of the source.
    let state = |document: &Document<String>| format!("{:?}", document.nodes());
    let before = state(&document);
    for id in [parsed, soft_break, literal, set] {
        assert!(matches!(
            document.set_text(id, "x\0y"),
            Err(StreamError::InvalidValue)
        ));
        assert_eq!(state(&document), before);
    }
    for value in ["", " ", "\r\n", "\r", "\n\n", "x"] {
        assert!(
            matches!(
                document.set_text(soft_break, value),
                Err(StreamError::InvalidValue)
            ),
            "{:?}",
            value
        );
        assert!(
            matches!(
                document.set_kind(soft_break, EventKind::SoftBreak(Text::Literal(value))),
                Err(StreamError::InvalidValue)
            ),
            "{:?}",
            value
        );
        assert_eq!(state(&document), before);
    }
    assert_eq!(html(&document), "<p>a\nbcde</p>\n");
    // A node that is not text or a soft break is rejected.
    assert!(matches!(
        document.set_text(paragraph, "x"),
        Err(StreamError::InvalidRange)
    ));
    assert_eq!(state(&document), before);
}
