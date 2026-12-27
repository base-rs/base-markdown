// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

mod support;
use base_markdown::{
    stream::{EventKind, Reference, Tag, Target, Text},
    CompileOptions, Document, Editor, HeadingOptions, LinkForm, NodeSyntax, Options, ParseOptions,
    ReferenceKind, View,
};
use support::fixture::to_markdown;
use support::session::{edit, Read};

// Give the root of the document that `editor` edits the frontmatter body `body`, keeping its line
// ending.
fn set_frontmatter<S: AsRef<str>>(
    editor: &mut Editor<S>,
    body: &str,
) -> Result<(), base_markdown::stream::StreamError> {
    let view = editor.view();
    let root = view.root();
    let EventKind::Start(Tag::Document { line_ending, .. }) = &view.node(root).unwrap().kind else {
        panic!("the root is a document");
    };
    let line_ending = line_ending.clone();
    editor.set_kind(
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
    let document = Document::parse(source, &ParseOptions::default()).unwrap();
    let paragraph = document.children(document.root()).next().unwrap();
    let parsed = document.children(paragraph).next().unwrap();
    let mut editor = edit(document);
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
        assert_eq!(editor.view().resolve().text_content(id), original);
        let value = format!("{}!?", editor.view().resolve().text_content(id));
        editor.set_text(id, value).unwrap();
    }
    assert_eq!(editor.view().source(), source);
    assert_eq!(editor.view().html(), "<p>source!?literal!?owned!?</p>");
}

#[test]
fn node_ids_remain_stable_when_subtrees_are_reordered_detached_and_reattached() {
    let document = empty();
    let root = document.root();
    let mut editor = edit(document);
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
    assert_eq!(editor.view().resolve().text_content(first), "abc");
    editor.attach(first, b, Some(a)).unwrap();
    editor.attach(first, b, Some(b)).unwrap();
    editor.attach(first, b, None).unwrap();
    assert_eq!(editor.view().children(first).collect::<Vec<_>>(), [a, c, b]);
    editor.detach(a).unwrap();
    editor.detach(a).unwrap();
    assert_eq!(editor.view().resolve().text_content(a), "a");
    assert_eq!(editor.view().node(a).unwrap().parent(), None);
    let extracted = editor.extract_children(first).unwrap();
    assert_eq!(extracted, [c, b]);
    for id in extracted {
        editor.attach(nested, id, None).unwrap();
    }
    assert_eq!(editor.view().resolve().text_content(second), "cb");
    editor.attach(root, second, Some(first)).unwrap();
    let view = editor.view();
    assert_eq!(
        view.descendants(root).collect::<Vec<_>>(),
        [root, second, nested, c, b, first]
    );
    assert_eq!(view.resolve().subtree_events(second).count(), 6);
    assert_eq!(
        view.html(),
        "<blockquote>\n<p>cb</p>\n</blockquote>\n<p></p>"
    );
    // A session's document is not cloned, so the committed one is, which frees `a` and, as the
    // commit normalizes, no longer holds the emptied paragraph.
    let document = editor.commit();
    assert!(document.node(a).is_none());
    assert!(document.node(first).is_none());
    assert_eq!(document.html(), "<blockquote>\n<p>cb</p>\n</blockquote>");
    let clone = document.clone();
    assert_eq!(clone.html(), document.html());
}

#[test]
fn rejected_structural_edits_preserve_the_tree() {
    let document = empty();
    let root = document.root();
    let mut editor = edit(document);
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
    // These IDs are outside this document's arena.
    let larger = Document::parse("a *b* c **d** e", &ParseOptions::default()).unwrap();
    let foreign = larger.descendants(larger.root()).last().unwrap();
    let view = editor.view();
    assert!(view.node(foreign).is_none());
    assert_eq!(view.children(foreign).count(), 0);
    assert_eq!(view.descendants(foreign).count(), 0);
    assert_eq!(view.resolve().subtree_events(foreign).count(), 0);
    assert!(view.syntax(foreign).is_none());
    assert!(editor.detach(foreign).is_err());
    assert!(editor.attach(root, foreign, None).is_err());
    assert!(editor.attach(root, text, Some(foreign)).is_err());
    assert!(editor.extract_children(foreign).is_err());
    assert!(editor.set_syntax(foreign, None).is_err());
    assert!(editor
        .view()
        .resolve()
        .render_node(foreign, &CompileOptions::default(), &mut String::new())
        .is_err());
    assert!(editor
        .replace_heading_section(foreign, 0, &empty(), true, true)
        .is_err());
}

// Attaching a node below itself is rejected whichever is deeper, the new parent or the subtree
// being moved, and anything else in the nest moves.
#[test]
fn attaching_a_node_below_itself_is_rejected_at_any_depth() {
    let quotes = |document: View<'_, String>| -> Vec<_> {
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
    let document = Document::parse(
        "> a\n> > b\n> > > c\n> > > > d\n> > > > > e\n".to_owned(),
        &ParseOptions::default(),
    )
    .unwrap();
    let mut editor = edit(document);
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

    // In a chain of quotes that each hold only the next, down to an empty list, the list is as
    // deep below each quote as the quote's subtree is large, so finding the cycle is as late as
    // it can be. A list holds no quote, so a check that let the cycle through would give
    // `InvalidNesting`, not hang.
    let document = empty();
    let mut chain = vec![document.root()];
    let mut editor = edit(document);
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
}

/// The form and label of the reference that link or image `id` was written as.
fn reference(document: &impl Read, id: base_markdown::NodeId) -> Option<(ReferenceKind, String)> {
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
        let document = Document::parse(source, &ParseOptions::default()).unwrap();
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
        let mut editor = edit(document);
        editor.set_syntax(id, None).unwrap();
        assert_eq!(
            reference(&editor.view(), id),
            Some((kind, label.to_string()))
        );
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
        let mut forms = document
            .descendants(document.root())
            .filter_map(|id| document.syntax(id).map(|syntax| (id, syntax)));
        let (id, syntax) = forms.next().unwrap();
        assert_eq!(syntax, NodeSyntax::Link { form }, "{source:?}");
        assert!(forms.next().is_none());
        let mut editor = edit(document);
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
    }
    // Images are always written explicitly, so the form belongs to links only.
    let document = Document::parse("![a](/u)", &ParseOptions::default()).unwrap();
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
    assert!(edit(document)
        .set_syntax(
            image,
            Some(NodeSyntax::Link {
                form: LinkForm::Bare
            })
        )
        .is_err());
    let document =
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
    let mut editor = edit(document);
    editor.set_kind(id, kind).unwrap();
    assert!(editor.view().syntax(id).is_none());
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
        let mut editor = edit(document);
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
            view.syntax(root),
            Some(NodeSyntax::Frontmatter { .. })
        ));
        assert_eq!(view.html(), "");
        // A session's view writes no Markdown, so the committed document is written.
        let document = editor.commit();
        let output = support::fixture::to_markdown(&document).unwrap();
        let reparsed = Document::parse(output.as_str(), &options).unwrap();
        assert_eq!(
            reparsed.frontmatter(),
            Some(format!("{before}edited!\n").as_str())
        );
    }
    // A built document gets frontmatter through its root, and the fences through its syntax.
    let document = empty();
    let root = document.root();
    assert!(document.frontmatter().is_none());
    let mut editor = edit(document);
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
}

/// `document` with the first block of its root that `block` accepts moved to the end of the root,
/// as `attach(root, block, None)` moves it, built from its events, so that no edit, and no
/// commit, normalizes it. The block takes no separator with it, as `attach` moves none.
fn moved_to_the_end(
    document: &Document<&str>,
    block: impl Fn(&EventKind<'_>) -> bool,
) -> Document<String> {
    use base_markdown::AstBuilder;
    let events: Vec<_> = document.events().map(Result::unwrap).collect();
    let start = events
        .iter()
        .position(|event| block(&event.kind))
        .expect("a block to move");
    // The block's events run to the end that closes its start.
    let mut depth = 0;
    let mut end = start;
    for (at, event) in events.iter().enumerate().skip(start) {
        match event.kind {
            EventKind::Start(_) => depth += 1,
            EventKind::End(_) => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            end = at;
            break;
        }
    }
    let mut moved: Vec<_> = events[..start].to_vec();
    moved.extend_from_slice(&events[end + 1..events.len() - 1]);
    moved.extend_from_slice(&events[start..=end]);
    moved.push(events.last().unwrap().clone());
    let mut builder = AstBuilder::with_options(document.parse_options().clone());
    builder
        .consume(&mut moved.into_iter().map(Ok), usize::MAX)
        .unwrap();
    builder.finish(document.source().to_owned()).unwrap()
}

#[test]
fn section_replacement_copies_values_without_retaining_another_source_buffer() {
    for (replace_heading, remove_subsections, expected) in [
        (false, false, "TitleNEWNestednestedOtherend"),
        (false, true, "TitleNEWOtherend"),
        (true, false, "NEWNestednestedOtherend"),
        (true, true, "NEWOtherend"),
    ] {
        let document = Document::parse(
            "# Title\n\nold\n\n## Nested\n\nnested\n\n# Other\n\nend".to_owned(),
            &ParseOptions::default(),
        )
        .unwrap();
        let root = document.root();
        let replacement = Document::parse("NEW".to_owned(), &ParseOptions::default()).unwrap();
        let mut editor = edit(document);
        assert!(editor
            .replace_heading_section(root, 0, &replacement, replace_heading, remove_subsections)
            .unwrap());
        drop(replacement);
        assert_eq!(editor.view().resolve().text_content(root), expected);
        assert!(!editor
            .replace_heading_section(root, 999, &empty(), true, true)
            .unwrap());
        let view = editor.view();
        let text = view
            .descendants(root)
            .find(|id| matches!(view.node(*id).unwrap().kind, EventKind::Text(_)))
            .unwrap();
        assert!(!editor
            .replace_heading_section(text, 0, &empty(), true, true)
            .unwrap());
    }
    let document = Document::parse("# Last", &ParseOptions::default()).unwrap();
    let root = document.root();
    let mut editor = edit(document);
    assert!(editor
        .replace_heading_section(root, 0, &empty(), false, true)
        .unwrap());
    assert_eq!(editor.view().resolve().text_content(root), "Last");
    // The replacement's paragraph moved to the end of its root, which is given as its events,
    // as a commit would normalize the replacement before it is copied.
    let replacement = Document::parse(
        "## New\n\n[link][Ref]\n\n[Ref]: /u\n\n```rust meta\nx\n```",
        &ParseOptions::default(),
    )
    .unwrap();
    let replacement = moved_to_the_end(&replacement, |kind| {
        matches!(kind, EventKind::Start(Tag::Paragraph { .. }))
    });
    editor
        .replace_heading_section(root, 0, &replacement, true, true)
        .unwrap();
    let document = editor.commit();
    let markdown = support::fixture::to_markdown(&document).unwrap();
    assert!(markdown.contains("[link][Ref]"), "{:?}", markdown);
    assert!(markdown.contains("[Ref]: /u"), "{:?}", markdown);
    assert!(support::fixture::to_markdown(&document)
        .unwrap()
        .contains("rust meta"));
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
    let heading = filtered[0].node;
    let text = document.children(heading).next().unwrap();
    let value = format!("{} edited", document.resolve().text_content(text));
    let mut editor = edit(document);
    editor.set_text(text, value).unwrap();
    assert_eq!(
        editor.view().resolve().headings(&HeadingOptions::default())[1].anchor,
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
    let root = document.root();
    let list = document.children(root).next().unwrap();
    let first = document.children(list).next().unwrap();
    let paragraph = document.children(first).next().unwrap();
    assert!(document.html().starts_with("<ul>\n<li>first</li>"));
    let mut editor = edit(document);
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
    let document = with_frontmatter("prebody\n", 3..8);
    let root = document.root();
    let mut editor = edit(document);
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
    let id = document.children(document.root()).next().unwrap();
    let EventKind::CodeBlock {
        info: Some(info), ..
    } = &document.node(id).unwrap().kind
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
        document.node(id).unwrap().kind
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
            let definitions: Vec<_> = replacement
                .children(replacement.root())
                .filter(|id| {
                    matches!(
                        replacement.node(*id).unwrap().kind,
                        EventKind::Definition { .. }
                    )
                })
                .collect();
            // The commit frees the detached definitions, which the copy, of the root's
            // children, left out as detached.
            let mut editor = edit(replacement);
            for id in definitions {
                editor.detach(id).unwrap();
            }
            replacement = editor.commit();
        }
        let root = document.root();
        let index = document
            .children(root)
            .position(|id| document.resolve().text_content(id) == "Replace")
            .unwrap();
        let mut editor = edit(document);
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
    }
}

#[test]
fn copied_sections_materialize_frontmatter_footnotes_and_edited_values() {
    let mut options = Options::gfm();
    options.parse.frontmatter = true;
    let replacement=Document::parse("--- custom\nbody\n---\n\n- a\n\n  b\n\nNote[^Mixed] &amp;.\n\n[^Mixed]: Body.\n\n```rust meta\nx\n```\n".to_owned(),&options.parse).unwrap();
    let text = replacement
        .descendants(replacement.root())
        .find(|id| matches!(replacement.node(*id).unwrap().kind, EventKind::Text(_)))
        .unwrap();
    let value = format!("{}!", replacement.resolve().text_content(text));
    // The replacement's edits are committed before it is copied, as a session lends no document.
    let mut editor = edit(replacement);
    set_frontmatter(&mut editor, "body\nedited\n").unwrap();
    editor.set_text(text, value).unwrap();
    let replacement = editor.commit();
    let document = Document::parse("# Old".to_owned(), &options.parse).unwrap();
    let root = document.root();
    let mut editor = edit(document);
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
}

#[test]
fn custom_heading_helpers_capture_the_same_leaf_set_and_line_endings_as_html() {
    let document = empty();
    let root = document.root();
    let mut editor = edit(document);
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
    assert_eq!(resolution.text_content(title), "Title");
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
    resolution.render_node(root, &options, &mut output).unwrap();
    for entry in headings {
        assert!(output.contains(&format!("id=\"{}\"", entry.anchor)));
    }
}

/// An item's spread is what the parser records in its kind: whether the source has a blank line
/// between two of its blocks, under every line ending. Edits leave it alone, whatever blocks they
/// add to the item, move into or out of it, or remove. An item's syntax is at most its number, so
/// `set_kind` is the one way to change its spread. A document built from its events keeps it.
#[test]
fn an_items_spread_is_recorded_and_edits_leave_it_alone() {
    use base_markdown::AstBuilder;
    let spread = |document: &dyn Read, id| match document.node(id).unwrap().kind {
        EventKind::Start(Tag::Item { spread, .. }) => spread,
        ref other => panic!("{:?}", other),
    };
    for ending in ["\n", "\r", "\r\n"] {
        let document = Document::parse(
            format!("- a{ending}{ending}  b{ending}- c{ending}"),
            &ParseOptions::gfm(),
        )
        .unwrap();
        let list = document.children(document.root()).next().unwrap();
        let items: Vec<_> = document
            .children(list)
            .filter(|&id| !separator(&document, id))
            .collect();
        assert_eq!(
            (spread(&document, items[0]), spread(&document, items[1])),
            (true, false)
        );
    }
    let document =
        Document::parse("- a\n\n  b\n- c\n  - d\n".to_owned(), &ParseOptions::gfm()).unwrap();
    let list = document.children(document.root()).next().unwrap();
    let items: Vec<_> = document
        .children(list)
        .filter(|&id| !separator(&document, id))
        .collect();
    let (loose, tight) = (items[0], items[1]);
    // Moving a block between the items, appending one and detaching one change no spread.
    let b = document
        .children(loose)
        .filter(|&id| !separator(&document, id))
        .last()
        .unwrap();
    let mut editor = edit(document);
    editor.detach(b).unwrap();
    editor.attach(tight, b, None).unwrap();
    editor
        .append_child(loose, EventKind::Start(Tag::Paragraph))
        .unwrap();
    let view = editor.view();
    let d = view
        .children(tight)
        .filter(|&id| !separator(&view, id))
        .nth(1)
        .unwrap();
    editor.detach(d).unwrap();
    editor.extract_children(tight).unwrap();
    assert_eq!(
        (spread(&editor.view(), loose), spread(&editor.view(), tight)),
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
    assert!(spread(&view, tight));
    assert_eq!(view.syntax(tight), None);
    // Built from its events, the document keeps each item's spread.
    let mut builder = AstBuilder::new();
    builder.consume(&mut view.events(), usize::MAX).unwrap();
    let rebuilt = builder.finish(view.source().to_owned()).unwrap();
    let list = rebuilt.children(rebuilt.root()).next().unwrap();
    let items: Vec<_> = rebuilt
        .children(list)
        .filter(|&id| !separator(&rebuilt, id))
        .collect();
    assert_eq!(
        (spread(&rebuilt, items[0]), spread(&rebuilt, items[1])),
        (true, true)
    );
}

fn separator(document: &dyn Read, id: base_markdown::NodeId) -> bool {
    matches!(document.node(id).unwrap().kind, EventKind::Separator { .. })
}

/// The only item of a loose list is written with a blank line between its blocks where it records
/// spread, which shows the list loose, and without one where it records none.
#[test]
fn a_lone_item_is_written_as_spread_as_it_records() {
    use base_markdown::AstBuilder;
    for (spread, expected) in [(false, "- a\n  - x\n"), (true, "- a\n\n  - x\n")] {
        let document = Document::parse("- a\n\n  - x\n".to_owned(), &ParseOptions::gfm()).unwrap();
        let list = document.children(document.root()).next().unwrap();
        let item = document.children(list).next().unwrap();
        let kind = EventKind::Start(Tag::Item {
            checked: None,
            spread,
        });
        // The parsed tree's events with the item given the kind, as `set_kind` gives it, which
        // the writer meets as it is: the commit would normalize the item's spread.
        let mut first = true;
        let events: Vec<_> = document
            .events()
            .map(|event| {
                let mut event = event.unwrap();
                if first && matches!(event.kind, EventKind::Start(Tag::Item { .. })) {
                    event.kind = kind.clone();
                    first = false;
                }
                Ok(event)
            })
            .collect();
        let mut editor = edit(document.clone());
        editor.set_kind(item, kind).unwrap();
        assert!(matches!(
            editor.view().node(item).unwrap().kind,
            EventKind::Start(Tag::Item { spread: recorded, .. }) if recorded == spread
        ));
        let mut builder = AstBuilder::with_options(document.parse_options().clone());
        builder
            .consume(&mut events.into_iter(), usize::MAX)
            .unwrap();
        let built = builder.finish(document.source().to_owned()).unwrap();
        let written = support::fixture::to_markdown(&built).unwrap();
        assert_eq!(written, expected);
    }
}

#[test]
fn section_copy_preserves_nested_siblings_empty_containers_and_insertion_boundaries() {
    // The parsed replacement with an empty paragraph in an empty quote, and a paragraph, appended
    // to its root, as `append_child` appends them, without a separator before them, given as
    // events, so that no commit normalizes them away.
    let replacement = {
        use base_markdown::{
            stream::{Event, TagKind},
            AstBuilder,
        };
        let source = "a *b **c** d* e\n\n> q\n>\n> > r\n>\n> s\n\n- u\n  - v\n- w\n\nz";
        let parsed = Document::parse(source.to_owned(), &ParseOptions::default()).unwrap();
        let mut events: Vec<_> = parsed.events().map(Result::unwrap).collect();
        let end = events.pop().unwrap();
        let at = source.len()..source.len();
        for kind in [
            EventKind::Start(Tag::BlockQuote),
            EventKind::Start(Tag::Paragraph),
            EventKind::End(TagKind::Paragraph),
            EventKind::End(TagKind::BlockQuote),
            EventKind::Start(Tag::Paragraph),
            EventKind::Text(Text::Literal("tail")),
            EventKind::End(TagKind::Paragraph),
        ] {
            events.push(Event {
                kind,
                span: at.clone(),
            });
        }
        events.push(end);
        let mut builder = AstBuilder::with_options(ParseOptions::default());
        builder
            .consume(&mut events.into_iter().map(Ok), usize::MAX)
            .unwrap();
        builder.finish(source.to_owned()).unwrap()
    };
    let expected = replacement.html();
    // The appends, made in a session, build the same tree.
    {
        let parsed = Document::parse(
            "a *b **c** d* e\n\n> q\n>\n> > r\n>\n> s\n\n- u\n  - v\n- w\n\nz".to_owned(),
            &ParseOptions::default(),
        )
        .unwrap();
        let root = parsed.root();
        let mut editor = edit(parsed);
        let empty_quote = editor
            .append_child(root, EventKind::Start(Tag::BlockQuote))
            .unwrap();
        editor
            .append_child(empty_quote, EventKind::Start(Tag::Paragraph))
            .unwrap();
        let tail = editor
            .append_child(root, EventKind::Start(Tag::Paragraph))
            .unwrap();
        editor
            .append_child(tail, EventKind::Text(Text::Literal("tail")))
            .unwrap();
        let view = editor.view();
        assert_eq!(view.html(), expected);
        let kinds = |document: &dyn Read, ids: Vec<base_markdown::NodeId>| -> Vec<String> {
            ids.into_iter()
                .map(|id| format!("{:?}", document.node(id).unwrap().kind))
                .collect()
        };
        assert_eq!(
            kinds(&view, view.descendants(root).collect()),
            kinds(&replacement, replacement.descendants(root).collect())
        );
    }
    for (prefix, suffix) in [("", ""), ("# Keep\n\nprefix\n\n", "# End\n\nsuffix")] {
        let source = format!("{prefix}# Old\n\nold\n\n{suffix}");
        let document = Document::parse(source, &ParseOptions::default()).unwrap();
        let root = document.root();
        let index = document
            .children(root)
            .position(|id| document.resolve().text_content(id) == "Old")
            .unwrap();
        let existing: Vec<_> = document.descendants(root).collect();
        let mut editor = edit(document);
        editor
            .replace_heading_section(root, index, &replacement, true, true)
            .unwrap();
        let document = editor.view();
        let prefix_html = base_markdown::to_html(prefix);
        let suffix_html = base_markdown::to_html(suffix);
        let expected = format!("{prefix_html}{expected}\n{suffix_html}");
        assert_eq!(document.html().trim_end(), expected.trim_end());
        let copied: Vec<_> = document
            .descendants(root)
            .filter(|id| !existing.contains(id))
            .collect();
        // The appended blocks, which have no separator between them, get the one the parser
        // writes there.
        let separators = |document: &dyn Read, ids: &[base_markdown::NodeId]| {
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
        let document = empty();
        let root = document.root();
        let mut editor = edit(document);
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
        assert_eq!(resolution.text_content(quote), "detached");
        // The item's closing tag has a line break before it when the heading ends it.
        let mut rendered = String::new();
        resolution
            .render_node(item, &CompileOptions::default(), &mut rendered)
            .unwrap();
        assert_eq!(rendered.ends_with("\n</li>"), keep_suffix, "{}", rendered);
        // The paragraph is in an item of a tight list, alone too.
        let mut rendered = String::new();
        resolution
            .render_node(paragraph, &CompileOptions::default(), &mut rendered)
            .unwrap();
        assert_eq!(rendered, "prefix");
        editor.attach(item, quote, suffix).unwrap();
        assert_eq!(editor.view().resolve().text_content(item), "prefixdetached");
        // A session's document is not serialized, so the committed one is, which no longer holds
        // the detached heading.
        let edited = editor.view().html();
        let document = editor.commit();
        assert!(document.node(heading).is_none());
        assert_eq!(document.html(), edited);
        #[cfg(feature = "serde")]
        {
            let restored: Document =
                serde_json::from_value(serde_json::to_value(&document).unwrap()).unwrap();
            assert_eq!(restored.html(), document.html());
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
        let written = support::fixture::to_markdown(&document).unwrap();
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
    use base_markdown::{AstBuilder, EventParser, IncrementalParser};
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
    let document = Document::parse("a\nb\n".to_owned(), &ParseOptions::default()).unwrap();
    let paragraph = document.children(document.root()).next().unwrap();
    let children: Vec<_> = document.children(paragraph).collect();
    let (parsed, soft_break) = (children[0], children[1]);
    let mut editor = edit(document);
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
}
