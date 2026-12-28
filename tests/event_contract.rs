// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

use base_markdown::stream::Target;
use base_markdown::{
    render_events,
    stream::{Event, EventKind, StreamError, Tag, TagKind, Text},
    BuildProgress, Document, DocumentBuilder, Editor, EventHtmlRenderer, MarkdownOptions, Options,
    ParseOptions,
};

fn event(kind: EventKind<'static>) -> Result<Event<'static>, StreamError> {
    Ok(Event { kind, span: 0..0 })
}
fn document(body: Vec<EventKind<'static>>) -> Vec<Result<Event<'static>, StreamError>> {
    let mut events = vec![event(EventKind::Start(Tag::Document {
        line_ending: None,
        frontmatter: None,
    }))];
    events.extend(body.into_iter().map(event));
    events.push(event(EventKind::End(TagKind::Document)));
    events
}

#[test]
fn footnotes_keep_call_order_and_the_first_completed_definition() {
    let definition = |key| {
        EventKind::Start(Tag::FootnoteDefinition {
            identifier: Text::Literal(key),
            label: None,
        })
    };
    let end = || EventKind::End(TagKind::FootnoteDefinition);
    let paragraph = |inner: Vec<EventKind<'static>>| {
        let mut events = vec![EventKind::Start(Tag::Paragraph)];
        events.extend(inner);
        events.push(EventKind::End(TagKind::Paragraph));
        events
    };
    let text = |value| vec![EventKind::Text(Text::Literal(value))];
    let body = [
        vec![definition("UNUSED")],
        paragraph(text("hidden")),
        vec![end()],
        paragraph(vec![
            EventKind::FootnoteReference {
                identifier: Text::Literal("B"),
                label: None,
            },
            EventKind::FootnoteReference {
                identifier: Text::Literal("Z"),
                label: None,
            },
            EventKind::FootnoteReference {
                identifier: Text::Literal("ΟΣ"),
                label: None,
            },
            EventKind::FootnoteReference {
                identifier: Text::Literal("B"),
                label: None,
            },
        ]),
        vec![definition("Z"), end(), definition("Z")],
        paragraph(text("ignored")),
        vec![end(), definition("B")],
        paragraph(text("outer")),
        vec![definition("B")],
        paragraph(text("inner")),
        vec![end(), end(), definition("ΟΣ")],
        paragraph(text("unicode")),
        vec![end()],
    ]
    .concat();
    let mut output = String::new();
    render_events("", document(body), &Options::default().compile, &mut output).unwrap();
    assert!(output.contains("id=\"user-content-fnref-b-2\""));
    assert!(output.contains("id=\"user-content-fn-%CE%BF%CF%82\""));
    let first = output.find("<li id=\"user-content-fn-b\"").unwrap();
    let second = output.find("<li id=\"user-content-fn-z\"").unwrap();
    let third = output
        .find("<li id=\"user-content-fn-%CE%BF%CF%82\"")
        .unwrap();
    assert!(first < second && second < third);
    assert!(output.contains("inner"));
    assert!(output.contains("unicode"));
    for omitted in ["hidden", "ignored", "outer"] {
        assert!(!output.contains(omitted));
    }
}

#[test]
fn footnote_ids_survive_a_call_writer_failure() {
    struct Writer {
        calls: usize,
        fail_at: usize,
        output: String,
    }
    impl std::fmt::Write for Writer {
        fn write_str(&mut self, value: &str) -> std::fmt::Result {
            let call = self.calls;
            self.calls += 1;
            if call == self.fail_at {
                return Err(std::fmt::Error);
            }
            self.output.push_str(value);
            Ok(())
        }
    }
    let options = Options::default();
    let start = [
        EventKind::Start(Tag::Document {
            line_ending: None,
            frontmatter: None,
        }),
        EventKind::Start(Tag::Paragraph),
    ];
    // The calls the start makes, and the calls up to the end of the reference.
    let calls = |reference: bool| {
        let mut writer = Writer {
            calls: 0,
            fail_at: usize::MAX,
            output: String::new(),
        };
        let mut renderer = base_markdown::EventHtmlRenderer::new("", &options.compile, &mut writer);
        for kind in start.clone() {
            renderer.event(event(kind).unwrap()).unwrap();
        }
        if reference {
            renderer
                .event(
                    event(EventKind::FootnoteReference {
                        identifier: Text::Literal("É"),
                        label: None,
                    })
                    .unwrap(),
                )
                .unwrap();
        }
        drop(renderer);
        writer.calls
    };
    let (before, writes) = (calls(false), calls(true));
    for fail_at in before..writes {
        let mut writer = Writer {
            calls: 0,
            fail_at,
            output: String::new(),
        };
        let mut renderer = base_markdown::EventHtmlRenderer::new("", &options.compile, &mut writer);
        for kind in start.clone() {
            renderer.event(event(kind).unwrap()).unwrap();
        }
        assert!(matches!(
            renderer.event(
                event(EventKind::FootnoteReference {
                    identifier: Text::Literal("É"),
                    label: None
                })
                .unwrap()
            ),
            Err(StreamError::Write(_))
        ));
        for kind in [
            EventKind::FootnoteReference {
                identifier: Text::Literal("É"),
                label: None,
            },
            EventKind::End(TagKind::Paragraph),
            EventKind::Start(Tag::FootnoteDefinition {
                identifier: Text::Literal("É"),
                label: None,
            }),
            EventKind::Start(Tag::Paragraph),
            EventKind::Text(Text::Literal("body")),
            EventKind::End(TagKind::Paragraph),
            EventKind::End(TagKind::FootnoteDefinition),
            EventKind::End(TagKind::Document),
        ] {
            renderer.event(event(kind).unwrap()).unwrap();
        }
        assert!(writer.output.contains("id=\"user-content-fnref-%C3%A9-2\""));
        assert!(writer.output.contains("<li id=\"user-content-fn-%C3%A9\""));
    }
}

#[test]
fn all_invalid_metadata_is_rejected_before_rendering_or_editing() {
    let bad = || Text::Source(1..2);
    let kinds = vec![
        EventKind::Start(Tag::Link(Target::Resource {
            destination: bad(),
            title: None,
        })),
        EventKind::Start(Tag::Image(Target::Resource {
            destination: Text::Literal("x"),
            title: Some(bad()),
        })),
        EventKind::Start(Tag::FootnoteDefinition {
            identifier: bad(),
            label: None,
        }),
        EventKind::Code {
            value: bad(),
            language: None,
        },
        EventKind::Code {
            value: bad(),
            language: Some(Text::Literal("rust")),
        },
        EventKind::Code {
            value: Text::Literal("x"),
            language: Some(bad()),
        },
        EventKind::CodeBlock {
            value: Text::Literal("x"),
            info: Some(bad()),
            fence: None,
            unclosed: false,
        },
        EventKind::Definition {
            label: bad(),
            destination: Text::Literal("x"),
            title: None,
        },
        EventKind::Definition {
            label: Text::Literal("x"),
            destination: bad(),
            title: None,
        },
        EventKind::Definition {
            label: Text::Literal("x"),
            destination: Text::Literal("x"),
            title: Some(bad()),
        },
        EventKind::Start(Tag::Heading(7)),
    ];
    let kinds = kinds
        .into_iter()
        .chain(INVALID_LANGUAGES.iter().map(|&language| code(language)));
    let options = Options::default();
    let ast = Document::parse("x", &options.parse).unwrap();
    let leaf = ast.events().count();
    assert!(leaf > 0);
    ast.edit(MarkdownOptions::default(), |mut editor| {
        let paragraph = editor.view().root().first_child().unwrap();
        let text = paragraph.first_child().unwrap().id();
        for kind in kinds {
            assert!(editor.set_kind(text, kind.clone()).is_err());
            assert!(render_events(
                "x",
                document(vec![kind]),
                &options.compile,
                &mut String::new()
            )
            .is_err());
        }
    });
    for span in [2..2, std::ops::Range { start: 1, end: 0 }] {
        let input = vec![Ok(Event {
            kind: EventKind::Start(Tag::Document {
                line_ending: None,
                frontmatter: None,
            }),
            span,
        })];
        assert!(render_events("x", input, &options.compile, &mut String::new()).is_err());
    }
    let input = vec![
        Ok(Event {
            kind: EventKind::Start(Tag::Document {
                line_ending: None,
                frontmatter: None,
            }),
            span: 0..1,
        }),
        event(EventKind::End(TagKind::Document)),
    ];
    assert!(matches!(
        render_events("x", input, &options.compile, &mut String::new()),
        Err(StreamError::InvalidRange)
    ));
}

/// Inline code languages the prefix grammar of `inline_code_info` rejects (#138).
const INVALID_LANGUAGES: [&str; 7] = ["a\nb", "a`b", "", "-a", "a b", "a:b", "é"];
const VALID_LANGUAGES: [&str; 5] = ["rust", "c++", "c#", "objective-c", "a.b_c"];

fn code(language: &'static str) -> EventKind<'static> {
    EventKind::Code {
        value: Text::Literal("v"),
        language: Some(Text::Literal(language)),
    }
}

fn paragraph(kind: EventKind<'static>) -> Vec<Result<Event<'static>, StreamError>> {
    document(vec![
        EventKind::Start(Tag::Paragraph),
        kind,
        EventKind::End(TagKind::Paragraph),
    ])
}

fn build(source: &str, kind: EventKind<'static>) -> Result<(), StreamError> {
    let mut builder = DocumentBuilder::new();
    builder.consume(&mut paragraph(kind).into_iter(), usize::MAX)?;
    builder
        .finish(
            source,
            base_markdown::MarkdownOptions::default(),
            base_markdown::Editor::commit,
        )
        .map(drop)
}

/// An inline code language that would not read back as one is rejected wherever an event enters
/// a document or renderer, whether its text is a literal, an owned value or a source range (#138).
#[test]
fn inline_code_languages_outside_the_prefix_grammar_are_rejected() {
    let options = Options::default();
    // Options without inline code languages read none, valid or not.
    let ast = Document::parse("`x`", &ParseOptions::gfm()).unwrap();
    ast.edit(MarkdownOptions::default(), |mut editor| {
        let paragraph_id = editor.view().root().first_child().unwrap().id();
        let text = editor
            .view()
            .node(paragraph_id)
            .unwrap()
            .first_child()
            .unwrap()
            .id();
        assert!(matches!(
            editor.set_kind(text, code("rust")),
            Err(StreamError::InvalidValue)
        ));
    });
    let ast = Document::parse("`x`", &ParseOptions::default()).unwrap();
    ast.edit(MarkdownOptions::default(), |mut editor| {
        let paragraph_id = editor.view().root().first_child().unwrap().id();
        let text = editor
            .view()
            .node(paragraph_id)
            .unwrap()
            .first_child()
            .unwrap()
            .id();
        let invalid = |result: Result<(), StreamError>| {
            assert!(
                matches!(result, Err(StreamError::InvalidValue)),
                "{:?}",
                result
            );
        };
        for language in INVALID_LANGUAGES {
            let owned = EventKind::Code {
                value: Text::Literal("v"),
                language: Some(Text::from(String::from(language))),
            };
            for kind in [code(language), owned] {
                invalid(editor.set_kind(text, kind.clone()));
                invalid(editor.append_child(paragraph_id, kind.clone()).map(drop));
                invalid(render_events(
                    "x",
                    paragraph(kind.clone()),
                    &options.compile,
                    &mut String::new(),
                ));
                // A literal or owned language is checked as it is consumed.
                let mut builder = DocumentBuilder::new();
                invalid(
                    builder
                        .consume(&mut paragraph(kind).into_iter(), usize::MAX)
                        .map(drop),
                );
            }
            // A source-backed one is checked once the source is known.
            let source = format!("{language}:`v`");
            let kind = EventKind::Code {
                value: Text::Literal("v"),
                language: Some(Text::Source(0..language.len())),
            };
            invalid(build(&source, kind.clone()));
            invalid(render_events(
                &source,
                paragraph(kind),
                &options.compile,
                &mut String::new(),
            ));
        }
        assert_eq!(StreamError::InvalidValue.to_string(), "invalid event value");
        for language in VALID_LANGUAGES {
            editor.set_kind(text, code(language)).unwrap();
            editor.append_child(paragraph_id, code(language)).unwrap();
            let mut html = String::new();
            render_events("x", paragraph(code(language)), &options.compile, &mut html).unwrap();
            assert_eq!(
                html,
                format!("<p><code class=\"language-{language}\">v</code></p>")
            );
            let source = format!("{language}:`v`");
            let kind = EventKind::Code {
                value: Text::Literal("v"),
                language: Some(Text::Source(0..language.len())),
            };
            build(&source, kind).unwrap();
        }
    });
}

fn block(info: Option<Text<'static>>) -> EventKind<'static> {
    EventKind::CodeBlock {
        value: Text::Literal("v\n"),
        info,
        fence: None,
        unclosed: false,
    }
}

/// A code block info string that cannot be written is rejected wherever an event enters a
/// document or renderer (#144, #188): an empty one, which the parser reads as no info string.
/// Every other info string is written with the spaces and tabs at its edges, line endings,
/// backticks and a `~` at its start encoded, so it is accepted.
#[test]
fn code_block_info_strings_that_cannot_be_written_are_rejected() {
    let options = Options::default();
    let source = "x\n\n```\n```\n";
    let ast = Document::parse(source, &options.parse).unwrap();
    ast.edit(MarkdownOptions::default(), |mut editor| {
        let root = editor.view().root();
        let code = root
            .descendants()
            .find(|node| matches!(node.kind(), EventKind::CodeBlock { .. }))
            .unwrap()
            .id();
        let root = root.id();
        let check = |editor: &mut Editor<&str>, kind: EventKind<'static>, valid: bool| {
            let results = [
                editor.set_kind(code, kind.clone()),
                editor.append_child(root, kind.clone()).map(drop),
                render_events(
                    source,
                    document(vec![kind.clone()]),
                    &options.compile,
                    &mut String::new(),
                ),
                DocumentBuilder::new()
                    .consume(&mut document(vec![kind.clone()]).into_iter(), usize::MAX)
                    .map(drop),
            ];
            for result in results {
                if valid {
                    assert!(result.is_ok(), "{:?}: {:?}", kind, result);
                } else {
                    assert!(
                        matches!(result, Err(StreamError::InvalidValue)),
                        "{:?}: {:?}",
                        kind,
                        result
                    );
                }
            }
        };
        for empty in [
            Text::Literal(""),
            Text::from(String::new()),
            Text::Source(1..1),
        ] {
            check(&mut editor, block(Some(empty)), false);
        }
        for info in [
            "x", "~x", "`x", "a b", " x\t", "a\nb", "\r", "&amp;", "\\", "math", " ",
        ] {
            check(&mut editor, block(Some(Text::Literal(info))), true);
        }
        check(&mut editor, block(Some(Text::Source(0..1))), true);
        // Out-of-range text is reported as such, in the info string or the value.
        let out_of_range = EventKind::CodeBlock {
            value: Text::Source(0..99),
            info: Some(Text::Literal("x")),
            fence: None,
            unclosed: false,
        };
        for kind in [block(Some(Text::Source(0..99))), out_of_range] {
            assert!(matches!(
                editor.set_kind(code, kind),
                Err(StreamError::InvalidRange)
            ));
        }
        check(&mut editor, block(None), true);
    });
}

#[test]
fn builder_failures_are_permanent_and_completion_does_not_pull_again() {
    let cases = vec![
        vec![],
        vec![event(EventKind::Text(Text::Literal("x")))],
        vec![event(EventKind::Start(Tag::Document {
            line_ending: None,
            frontmatter: None,
        }))],
        vec![
            event(EventKind::Start(Tag::Document {
                line_ending: None,
                frontmatter: None,
            })),
            event(EventKind::Start(Tag::Document {
                line_ending: None,
                frontmatter: None,
            })),
        ],
        vec![
            event(EventKind::Start(Tag::Document {
                line_ending: None,
                frontmatter: None,
            })),
            event(EventKind::End(TagKind::Paragraph)),
        ],
        vec![
            event(EventKind::Start(Tag::Document {
                line_ending: None,
                frontmatter: None,
            })),
            event(EventKind::End(TagKind::Document)),
            event(EventKind::Start(Tag::Document {
                line_ending: None,
                frontmatter: None,
            })),
        ],
        vec![Ok(Event {
            kind: EventKind::Start(Tag::Document {
                line_ending: None,
                frontmatter: None,
            }),
            span: std::ops::Range { start: 1, end: 0 },
        })],
        vec![Err(StreamError::InvalidRange)],
    ];
    for input in cases {
        let mut builder = DocumentBuilder::new();
        assert!(builder.consume(&mut input.into_iter(), usize::MAX).is_err());
        assert!(builder.consume(&mut std::iter::empty(), 0).is_err());
        assert!(builder
            .finish(
                "",
                base_markdown::MarkdownOptions::default(),
                base_markdown::Editor::commit
            )
            .is_err());
    }
    let mut builder = DocumentBuilder::new();
    builder
        .consume(&mut document(vec![]).into_iter(), usize::MAX)
        .unwrap();
    let mut forbidden = std::iter::from_fn(|| -> Option<Result<Event<'_>, StreamError>> {
        panic!("completed builder pulled again")
    });
    assert_eq!(
        builder.consume(&mut forbidden, 1).unwrap(),
        BuildProgress::Complete
    );
    assert_eq!(
        builder
            .finish(
                "",
                base_markdown::MarkdownOptions::default(),
                base_markdown::Editor::commit
            )
            .unwrap()
            .slots()
            .len(),
        1
    );
}

#[test]
fn builder_links_siblings_across_nested_and_empty_containers() {
    let input = document(vec![
        EventKind::Start(Tag::BlockQuote),
        EventKind::Start(Tag::Paragraph),
        EventKind::Text(Text::Literal("a")),
        EventKind::Start(Tag::Strong),
        EventKind::Text(Text::Literal("b")),
        EventKind::End(TagKind::Strong),
        EventKind::Text(Text::Literal("c")),
        EventKind::End(TagKind::Paragraph),
        EventKind::Start(Tag::Paragraph),
        EventKind::End(TagKind::Paragraph),
        EventKind::End(TagKind::BlockQuote),
        EventKind::Rule,
        EventKind::Start(Tag::Paragraph),
        EventKind::Text(Text::Literal("tail")),
        EventKind::End(TagKind::Paragraph),
    ]);
    let input: Vec<_> = input.into_iter().map(Result::unwrap).collect();
    for budget in [1, 2, 3, 7, usize::MAX] {
        let mut builder = DocumentBuilder::new();
        let mut events = input.iter().cloned().map(Ok);
        while builder.consume(&mut events, budget).unwrap() == BuildProgress::Pending {}
        // Read in the session, as the builder leaves the tree, which its commit would change.
        builder
            .finish("", base_markdown::MarkdownOptions::default(), |editor| {
                let ast = editor.view();
                assert_eq!(
                    ast.events().map(Result::unwrap).collect::<Vec<_>>(),
                    input,
                    "budget {budget}"
                );
                // Every child in each sibling chain keeps its own parent, including after closing nested and empty containers.
                let mut parents = vec![ast.root()];
                let mut visited = 0;
                while let Some(parent) = parents.pop() {
                    visited += 1;
                    let mut child = parent.first_child();
                    while let Some(node) = child {
                        assert_eq!(node.parent(), Some(parent));
                        parents.push(node);
                        child = node.next_sibling();
                    }
                }
                assert_eq!(visited, ast.slots().len());
            })
            .unwrap();
    }
}

#[test]
fn edits_detach_every_supported_leaf_and_preserve_arena_links() {
    use std::borrow::Cow;
    // Phrasing and flow cannot share a parent, so each group is a document of its own.
    let groups = vec![vec![
        EventKind::Text(Text::Source(0..1)),
        EventKind::SoftBreak(Text::Literal("\n")),
        EventKind::Text(Text::Value(Cow::Borrowed("x"))),
    ]];
    for kinds in groups {
        let mut builder = DocumentBuilder::new();
        builder
            .consume(&mut document(kinds).into_iter(), usize::MAX)
            .unwrap();
        builder
            .finish("x", base_markdown::MarkdownOptions::default(), |mut ast| {
                let root = ast.view().root();
                assert!(root.parent().is_none());
                let root = root.id();
                assert!(ast.set_text(root, "").is_err());
                let mut id = ast.view().root().first_child().map(|node| node.id());
                while let Some(current) = id {
                    let node = ast.view().node(current).unwrap();
                    assert_eq!(node.parent().map(|parent| parent.id()), Some(root));
                    id = node.next_sibling().map(|next| next.id());
                    if matches!(node.kind(), EventKind::Text(_)) {
                        let resolution = ast.resolution();
                        let value =
                            format!("{}!", resolution.node(current).unwrap().text_content());
                        ast.set_text(current, value).unwrap();
                    } else {
                        ast.set_text(current, "\n").unwrap();
                    }
                }
                let view = ast.view();
                for event in view.events() {
                    match event.unwrap().kind {
                        EventKind::Text(value) => {
                            assert!(value.resolve(view.source()).unwrap().ends_with('!'))
                        }
                        EventKind::SoftBreak(value) => {
                            assert_eq!(value.resolve(view.source()).unwrap(), "\n")
                        }
                        _ => {}
                    }
                }
            })
            .unwrap();
    }
    // Other values keep the form the parser stores, so they are set through `set_kind`.
    let ast = Document::parse("`x`\n\n```\nx\n```\n\n<div>\n", &Options::default().parse).unwrap();
    ast.edit(MarkdownOptions::default(), |mut ast| {
        let ids = ast
            .view()
            .root()
            .descendants()
            .map(|node| node.id())
            .collect::<Vec<_>>();
        for id in ids {
            if matches!(
                ast.view().node(id).unwrap().kind(),
                EventKind::Code { .. } | EventKind::CodeBlock { .. } | EventKind::Html { .. }
            ) {
                assert!(matches!(
                    ast.set_text(id, "x"),
                    Err(StreamError::InvalidRange)
                ));
            }
        }
    });
    // IDs from another arena, found in a session of it, are checked before indexing.
    let other = Document::parse("a *b* c", &Options::default().parse).unwrap();
    let id = other.edit(MarkdownOptions::default(), |other| {
        let mut node = other.view().root().first_child().unwrap();
        node = node.first_child().unwrap();
        while let Some(next) = node.next_sibling() {
            node = next;
        }
        node.id()
    });
    let tiny = Document::parse("", &Options::default().parse).unwrap();
    tiny.edit(MarkdownOptions::default(), |mut tiny| {
        assert!(tiny.set_text(id, "x").is_err());
        assert!(tiny.set_kind(id, EventKind::Rule).is_err());
    });
}

#[test]
fn writer_failures_propagate_from_every_output_position() {
    use std::fmt::{self, Write};
    struct Writer {
        remaining: usize,
        writes: usize,
    }
    impl Write for Writer {
        fn write_str(&mut self, _: &str) -> fmt::Result {
            if self.remaining == 0 {
                return Err(fmt::Error);
            }
            self.remaining -= 1;
            self.writes += 1;
            Ok(())
        }
    }
    let cases = [
        "# A &amp; `b` <i>c</i> ![d](x \"t\")\n\n> - *a* **b** ~~c~~\n\n42. next\n\n---",
        "| a | b | c | d |\n| :- | -: | :-: | - |\n| & | < | > | x |",
        "[a](x%20y/?a=b&c=d \"t&\\\"\") ![a *b*](x \"t&\")\n\n- [x] a\n- [ ] b\n\nline  \nbreak\\\nend",
        "ruby:`<&>` $x&y$\n\n```rust\n<&>\n```\n\n```math\nx&y\n```\n\n<script>x\0</script>",
        "Note[^x], again[^x], code[^y].\n\n[^x]: a &amp; b\n\n[^y]:\n    ```\n    a\n    ```",
        "1. ordinary\n\n9. numbered",
        "a [x](xé \"&\")\n\n```\nraw",
    ];
    for (heading_ids, checkable) in [(false, false), (false, true), (true, false), (true, true)] {
        let mut options = Options::gfm();
        options.parse.inline_code_info = true;
        options.compile.heading_ids = heading_ids;
        options.compile.task_list_item_checkable = checkable;
        options.compile.allow_dangerous_html = true;
        for source in cases {
            let render = |writer: &mut Writer| {
                render_events(
                    source,
                    base_markdown::EventParser::new(source, &options.parse),
                    &options.compile,
                    writer,
                )
            };
            let mut writer = Writer {
                remaining: usize::MAX,
                writes: 0,
            };
            render(&mut writer).unwrap();
            for remaining in 0..writer.writes {
                assert!(
                    matches!(
                        render(&mut Writer {
                            remaining,
                            writes: 0
                        }),
                        Err(StreamError::Write(_))
                    ),
                    "{:?}, write {}",
                    source,
                    remaining
                );
            }
        }
    }
    let error = render_events(
        "",
        vec![Err(StreamError::InvalidRange)],
        &Options::default().compile,
        &mut String::new(),
    )
    .unwrap_err();
    assert!(matches!(error, StreamError::InvalidRange));
    let missing = document(vec![EventKind::FootnoteReference {
        identifier: Text::Literal("MISSING"),
        label: None,
    }]);
    assert!(matches!(
        render_events("", missing, &Options::default().compile, &mut String::new()),
        Err(StreamError::Unbalanced)
    ));
}

#[test]
fn heading_ids_use_normalized_semantic_code_text() {
    let mut options = Options::default();
    options.compile.heading_ids = true;
    for (source, expected) in [
        ("`\nb `\n---", "<h2 id=\"b\"><code>b</code></h2>"),
        ("a`\nb `\n---", "<h2 id=\"ab\">a<code>b</code></h2>"),
    ] {
        assert_eq!(
            base_markdown::to_html_with_options(source, &options),
            expected
        );
        let ast = Document::parse(source, &options.parse).unwrap();
        let mut output = String::new();
        render_events(source, ast.events(), &options.compile, &mut output).unwrap();
        assert_eq!(output, expected);
    }
}

#[test]
fn document_completion_yields_one_terminal_separator_and_end() {
    let options = Options::default();
    for (source, expected_separator) in [
        ("", None),
        ("a", None),
        ("a\n", Some(("\n", false))),
        ("a\r\n", Some(("\n", false))),
        ("a\r\n\r\nb\n", Some(("\n", false))),
        ("- a\n\n", Some(("", true))),
        (">\n", Some(("", true))),
        ("a\n\n[x]: /a\n", None),
        ("```\ncode\n", None),
        ("> ```\n> code\n", Some(("\n", false))),
        ("    code\n ", None),
        ("<!--\nbody\n", Some(("\n", false))),
        ("> <!--\n> body\n", Some(("\n", false))),
        ("<!-- closed -->\r\n", Some(("\n", false))),
    ] {
        let mut parser = base_markdown::EventParser::new(source, &options.parse);
        assert!(matches!(
            parser.next().unwrap().unwrap().kind,
            EventKind::Start(Tag::Document { .. })
        ));
        let mut terminal_separator = None;
        loop {
            let event = parser.next().expect("document end event").unwrap();
            if matches!(event.kind, EventKind::End(TagKind::Document)) {
                assert_eq!(event.span, source.len()..source.len());
                break;
            }
            terminal_separator = match event.kind {
                EventKind::Separator { value, conditional } => {
                    Some((value.resolve(source).unwrap().to_owned(), conditional))
                }
                _ => None,
            };
        }
        assert_eq!(
            terminal_separator
                .as_ref()
                .map(|(value, conditional)| (value.as_str(), *conditional)),
            expected_separator,
            "{source:?}"
        );
        assert!(parser.next().is_none(), "{:?}", source);
        assert!(parser.next().is_none(), "{:?}", source);
    }
}

/// A paragraph is tight, without `<p>`, exactly when its parent is an item of a tight list, so
/// a paragraph in a block quote or nested list in a tight item has its own list's tightness, as
/// the parser's events render, the document's and each paragraph alone.
#[test]
fn paragraph_tightness_follows_its_own_list() {
    let options = Options::default();
    for (source, expected) in [
        ("text", "<p>text</p>"),
        (
            "- a\n  > b\n  - c\n- d",
            "<ul>\n<li>a\n<blockquote>\n<p>b</p>\n</blockquote>\n<ul>\n<li>c</li>\n</ul>\n</li>\n<li>d</li>\n</ul>",
        ),
        (
            "- a\n\n  > b\n\n  - c\n- d",
            "<ul>\n<li>\n<p>a</p>\n<blockquote>\n<p>b</p>\n</blockquote>\n<ul>\n<li>c</li>\n</ul>\n</li>\n<li>\n<p>d</p>\n</li>\n</ul>",
        ),
        (
            "- a\n\n  b\n- c",
            "<ul>\n<li>\n<p>a</p>\n<p>b</p>\n</li>\n<li>\n<p>c</p>\n</li>\n</ul>",
        ),
    ] {
        assert_eq!(base_markdown::to_html(source), expected, "{source:?}");
        let document = base_markdown::Document::parse(source, &options.parse).unwrap();
        let mut html = String::new();
        document.render_html(&options.compile, &mut html).unwrap();
        assert_eq!(html, expected, "{source:?}");
        let resolution = document.resolve();
        for node in document.root().descendants() {
            if matches!(node.kind(), EventKind::Start(Tag::Paragraph)) {
                let mut alone = String::new();
                let paragraph = resolution.at(node).unwrap();
                paragraph.render_node(&options.compile, &mut alone).unwrap();
                let text = paragraph.text_content();
                let wrapped = format!("<p>{text}</p>");
                assert!(
                    alone == text || alone == wrapped,
                    "{:?}: {:?}",
                    source,
                    alone
                );
                assert!(expected.contains(&alone), "{:?}: {:?}", source, alone);
            }
        }
    }
}

#[test]
fn mixed_list_kinds_after_unclosed_fences_are_siblings() {
    let output = base_markdown::to_html("1. ~~~\n-");
    assert_eq!(
        output,
        "<ol>\n<li>\n<pre><code></code></pre>\n</li>\n</ol>\n<ul>\n<li></li>\n</ul>"
    );
}

#[test]
fn capture_nesting_is_checked_during_construction_rendering_and_edits() {
    let options = Options::gfm();
    for parent in [
        Tag::Heading(1),
        Tag::Image(Target::Resource {
            destination: Text::Literal("x"),
            title: None,
        }),
    ] {
        for child in [
            Tag::Heading(2),
            Tag::FootnoteDefinition {
                identifier: Text::Literal("X"),
                label: None,
            },
        ] {
            // Directly inside the parent, and inside a non-capturing container in it.
            for wrap in [false, true] {
                let mut body = vec![EventKind::Start(parent.clone())];
                if wrap {
                    body.push(EventKind::Start(Tag::Emphasis));
                }
                body.extend([
                    EventKind::Start(child.clone()),
                    EventKind::Text(Text::Literal("text")),
                    EventKind::End(child.kind()),
                ]);
                if wrap {
                    body.push(EventKind::End(TagKind::Emphasis));
                }
                body.push(EventKind::End(parent.kind()));
                let input = document(body);
                let mut builder = DocumentBuilder::new();
                assert!(builder
                    .consume(
                        &mut input.iter().map(|e| Ok(e.as_ref().unwrap().clone())),
                        usize::MAX
                    )
                    .is_err());
                assert!(render_events("", input, &options.compile, &mut String::new()).is_err());
            }
        }
    }
    let ast = Document::parse("> # h", &options.parse).unwrap();
    ast.edit(MarkdownOptions::default(), |mut editor| {
        let quote = editor.view().root().first_child().unwrap().id();
        assert!(editor
            .set_kind(quote, EventKind::Start(Tag::Heading(1)))
            .is_err());
        let heading = editor
            .view()
            .node(quote)
            .unwrap()
            .first_child()
            .unwrap()
            .id();
        let text = editor
            .view()
            .node(heading)
            .unwrap()
            .first_child()
            .unwrap()
            .id();
        assert!(editor
            .set_kind(text, EventKind::Start(Tag::Heading(2)))
            .is_err());
    });
    // A block cannot become phrasing, which its place and its children could not hold.
    let ast = Document::parse("> a\n\n# h", &options.parse).unwrap();
    ast.edit(MarkdownOptions::default(), |mut editor| {
        let quote = editor.view().root().first_child().unwrap().id();
        assert!(matches!(
            editor.set_kind(
                quote,
                EventKind::Start(Tag::Image(Target::Resource {
                    destination: Text::Literal("x"),
                    title: None
                })),
            ),
            Err(StreamError::InvalidNesting)
        ));
    });
}

#[test]
fn custom_phrasing_inside_images_contributes_only_alt_text() {
    let image = |inner: Vec<EventKind<'static>>| {
        let mut events = vec![EventKind::Start(Tag::Image(Target::Resource {
            destination: Text::Literal("x"),
            title: None,
        }))];
        events.extend(inner);
        events.push(EventKind::End(TagKind::Image));
        document(events)
    };
    let options = Options::default();
    let mut output = String::new();
    render_events(
        "",
        image(vec![
            EventKind::Text(Text::Literal("<&")),
            EventKind::Code {
                value: Text::Literal("code\""),
                language: None,
            },
            EventKind::HardBreak,
        ]),
        &options.compile,
        &mut output,
    )
    .unwrap();
    // A hard break is a space there, as a parsed one is, whatever made it (#528).
    assert_eq!(output, "<img src=\"x\" alt=\"&lt;&amp;code&quot; \" />");
    // Blocks inside an image are rejected, as by the builder.
    for block in [
        vec![
            EventKind::Start(Tag::Table {
                alignments: Box::new([base_markdown::AlignKind::None]),
            }),
            EventKind::End(TagKind::Table),
        ],
        vec![EventKind::Rule],
    ] {
        let mut output = String::new();
        assert!(matches!(
            render_events("", image(block.clone()), &options.compile, &mut output),
            Err(StreamError::InvalidNesting)
        ));
        let mut builder = DocumentBuilder::new();
        assert!(matches!(
            builder.consume(&mut image(block).into_iter(), usize::MAX),
            Err(StreamError::InvalidNesting)
        ));
    }
}

#[test]
fn extensions_and_unclosed_container_fences_keep_their_boundaries() {
    let mut options = Options::gfm();
    options.parse.inline_code_info = true;
    options.parse.frontmatter = true;
    for source in [
        "> ```\r> a",
        "> ```\r\n> a",
        "\\ruby:`x`",
        "a\\-ruby:`x`",
        // A valid raw prefix can cross emphasis; its start is outside the final Data token.
        // Preserve the formatted text rather than creating a backwards source range.
        "a-_b_:`x`",
        "---\nx\n---\n\n>",
        "+++\nx\n+++\n\n>",
    ] {
        let output = base_markdown::to_html_with_options(source, &options);
        let ast = Document::parse(source, &options.parse).unwrap();
        let mut actual = String::new();
        render_events(source, ast.events(), &options.compile, &mut actual).unwrap();
        assert_eq!(actual, output, "{source:?}");
    }
}

#[test]
fn synthetic_consumers_terminate_blocks_and_propagate_write_errors() {
    use std::fmt;
    struct Writer(usize);
    impl fmt::Write for Writer {
        fn write_str(&mut self, _: &str) -> fmt::Result {
            if self.0 == 0 {
                return Err(fmt::Error);
            }
            self.0 -= 1;
            Ok(())
        }
    }
    let text = || EventKind::Text(Text::Literal("x"));
    // Each container, holding text in a paragraph where it holds blocks.
    let wrap = |tags: &[Tag<'static>], inner: Vec<EventKind<'static>>| {
        let mut events: Vec<_> = tags.iter().cloned().map(EventKind::Start).collect();
        events.extend(inner);
        events.extend(tags.iter().rev().map(|tag| EventKind::End(tag.kind())));
        events
    };
    let paragraph = || Tag::Paragraph;
    let body = [
        wrap(&[paragraph()], vec![text()]),
        wrap(&[Tag::Heading(2)], vec![text()]),
        wrap(&[Tag::BlockQuote, paragraph()], vec![text()]),
        wrap(
            &[
                Tag::List {
                    start: None,
                    tight: false,
                },
                Tag::Item {
                    checked: None,
                    spread: false,
                },
                paragraph(),
            ],
            vec![text()],
        ),
        wrap(
            &[
                Tag::Table {
                    alignments: Box::new([base_markdown::AlignKind::None]),
                },
                Tag::TableHead,
                Tag::TableRow,
                Tag::TableCell,
            ],
            vec![text()],
        ),
        vec![EventKind::CodeBlock {
            value: Text::Literal("x"),
            info: None,
            fence: None,
            unclosed: false,
        }],
        wrap(
            &[paragraph()],
            vec![
                text(),
                EventKind::Code {
                    value: Text::Literal("x"),
                    language: None,
                },
                text(),
            ],
        ),
        vec![EventKind::Html {
            value: Text::Literal("<div><&>"),
            block: true,
        }],
        // An unclosed block ending in an empty line, whose line ending is written before the
        // next block.
        vec![EventKind::Html {
            value: Text::Literal("<pre>\n"),
            block: true,
        }],
        wrap(
            &[Tag::Heading(1)],
            vec![
                EventKind::SoftBreak(Text::Literal("\n")),
                EventKind::Code {
                    value: Text::Literal("x"),
                    language: None,
                },
                EventKind::HardBreak,
            ],
        ),
        wrap(
            &[
                Tag::FootnoteDefinition {
                    identifier: Text::Literal("X"),
                    label: None,
                },
                paragraph(),
            ],
            vec![text()],
        ),
        wrap(
            &[paragraph()],
            vec![EventKind::FootnoteReference {
                identifier: Text::Literal("X"),
                label: None,
            }],
        ),
    ]
    .concat();
    let mut options = Options::default();
    options.compile.heading_ids = true;
    let input = document(body);
    let mut writer = Writer(usize::MAX);
    render_events(
        "",
        input.iter().map(|e| Ok(e.as_ref().unwrap().clone())),
        &options.compile,
        &mut writer,
    )
    .unwrap();
    let writes = usize::MAX - writer.0;
    for remaining in 0..writes {
        assert!(matches!(
            render_events(
                "",
                input.iter().map(|e| Ok(e.as_ref().unwrap().clone())),
                &options.compile,
                &mut Writer(remaining)
            ),
            Err(StreamError::Write(_))
        ));
    }
    // Every container that an image can hold contributes only its textual children.
    let mut body = vec![EventKind::Start(Tag::Image(Target::Resource {
        destination: Text::Literal("x"),
        title: None,
    }))];
    for tag in [
        Tag::Emphasis,
        Tag::Strong,
        Tag::Delete,
        Tag::Link(Target::Resource {
            destination: Text::Literal("y"),
            title: None,
        }),
    ] {
        let kind = tag.kind();
        body.extend([EventKind::Start(tag), text(), EventKind::End(kind)]);
    }
    body.extend([
        EventKind::Code {
            value: Text::Literal("m"),
            language: None,
        },
        EventKind::End(TagKind::Image),
    ]);
    let mut output = String::new();
    render_events("", document(body), &options.compile, &mut output).unwrap();
    assert_eq!(output, "<img src=\"x\" alt=\"xxxxm\" />");
    assert!(render_events(
        "",
        vec![event(EventKind::Start(Tag::Paragraph))],
        &options.compile,
        &mut String::new()
    )
    .is_err());
}

/// `set_text` reads nothing of the value it replaces, so a buffer that changes under the document
/// does not stop it.
#[test]
fn set_text_reads_nothing_of_a_buffer_with_interior_mutability() {
    use std::{cell::Cell, rc::Rc};
    struct Source(Rc<Cell<bool>>);
    impl AsRef<str> for Source {
        fn as_ref(&self) -> &str {
            if self.0.get() {
                ""
            } else {
                "abc"
            }
        }
    }
    let changed = Rc::new(Cell::new(false));
    let ast = Document::parse(Source(changed.clone()), &Options::default().parse).unwrap();
    ast.edit(MarkdownOptions::default(), |mut ast| {
        let paragraph = ast.view().root().first_child().unwrap();
        let text = paragraph.first_child().unwrap().id();
        changed.set(true);
        ast.set_text(text, "x").unwrap();
        assert!(matches!(
            &ast.view().node(text).unwrap().kind(),
            EventKind::Text(value) if value.resolve("").unwrap() == "x"
        ));
    });
}

#[test]
fn reference_labels_keep_significant_collapsed_spaces() {
    let options = Options::default();
    let source = "[a b] [ab]\n\n[a b]: /spaced\n[ab]: /compact";
    let expected = "<p><a href=\"/spaced\">a b</a> <a href=\"/compact\">ab</a></p>\n";
    assert_eq!(base_markdown::to_html(source), expected);
    let ast = Document::parse(source, &options.parse).unwrap();
    let mut output = String::new();
    render_events(source, ast.events(), &options.compile, &mut output).unwrap();
    assert_eq!(output, expected);
}

#[test]
fn individual_event_delivery_matches_whole_stream_rendering() {
    use base_markdown::{EventHtmlRenderer, EventParser};
    let source = "# Incremental *events*\n\nA [link](url).";
    let options = Options::default();
    let mut output = String::new();
    let mut renderer = EventHtmlRenderer::new(source, &options.compile, &mut output);
    for event in EventParser::new(source, &options.parse) {
        renderer.event(event.unwrap()).unwrap();
    }
    assert_eq!(output, base_markdown::to_html(source));
    let mut output = String::new();
    let mut renderer = EventHtmlRenderer::new(source, &options.compile, &mut output);
    assert!(renderer
        .event(Event {
            kind: EventKind::Start(Tag::Document {
                line_ending: None,
                frontmatter: None
            }),
            span: 0..source.len() + 1,
        })
        .is_err());
    assert!(output.is_empty());
}

#[test]
fn deferred_image_titles_retain_values_until_the_image_closes() {
    use std::borrow::Cow;
    let source = "<&\"\u{FFFD}é";
    let options = Options::default();
    for title in [
        Text::Source(0..source.len()),
        Text::Literal("<&\"\u{FFFD}é"),
        Text::from(source.to_string()),
    ] {
        let body = vec![
            EventKind::Start(Tag::Image(Target::Resource {
                destination: Text::Literal("image"),
                title: Some(title),
            })),
            EventKind::Text(Text::Literal("outer ")),
            EventKind::Start(Tag::Image(Target::Resource {
                destination: Text::Literal("nested"),
                title: Some(Text::Literal("ignored")),
            })),
            EventKind::Text(Text::Literal("inner")),
            EventKind::End(TagKind::Image),
            EventKind::End(TagKind::Image),
        ];
        let mut output = String::new();
        render_events(source, document(body), &options.compile, &mut output).unwrap();
        assert_eq!(
            output,
            "<img src=\"image\" alt=\"outer inner\" title=\"&lt;&amp;&quot;�é\" />"
        );
    }

    let mut output = String::new();
    let mut renderer = base_markdown::EventHtmlRenderer::new("", &options.compile, &mut output);
    renderer
        .event(
            event(EventKind::Start(Tag::Document {
                line_ending: None,
                frontmatter: None,
            }))
            .unwrap(),
        )
        .unwrap();
    {
        // A custom producer may discard the borrowed title immediately after this call.
        let title = String::from("temporary & title");
        renderer
            .event(Event {
                span: 0..0,
                kind: EventKind::Start(Tag::Image(Target::Resource {
                    destination: Text::Literal("image"),
                    title: Some(Text::Value(Cow::Borrowed(&title))),
                })),
            })
            .unwrap();
    }
    renderer
        .event(event(EventKind::End(TagKind::Image)).unwrap())
        .unwrap();
    renderer
        .event(event(EventKind::End(TagKind::Document)).unwrap())
        .unwrap();
    assert_eq!(
        output,
        "<img src=\"image\" alt=\"\" title=\"temporary &amp; title\" />"
    );
}

#[test]
fn a_mismatched_end_still_closes_a_capturing_frame() {
    // The renderer keeps accepting events after an error, so the popped heading must stop
    // capturing.
    let options = Options::gfm();
    let mut output = String::new();
    let mut renderer = EventHtmlRenderer::new("", &options.compile, &mut output);
    renderer
        .event(
            event(EventKind::Start(Tag::Document {
                line_ending: None,
                frontmatter: None,
            }))
            .unwrap(),
        )
        .unwrap();
    renderer
        .event(event(EventKind::Start(Tag::Heading(1))).unwrap())
        .unwrap();
    assert!(renderer
        .event(event(EventKind::End(TagKind::Paragraph)).unwrap())
        .is_err());
    renderer
        .event(
            event(EventKind::Start(Tag::FootnoteDefinition {
                identifier: Text::Literal("X"),
                label: None,
            }))
            .unwrap(),
        )
        .unwrap();
}

fn definition(label: Text<'static>) -> EventKind<'static> {
    EventKind::Definition {
        label,
        destination: Text::Literal("/u"),
        title: None,
    }
}

/// A definition label that does not read back as itself, such as one longer than the parser reads,
/// would be written as text, so it is rejected wherever an event enters a document or renderer,
/// counting its line endings and the indentation after them as nothing (#146, #192).
#[test]
fn definition_labels_longer_than_the_parser_reads_are_rejected() {
    let options = Options::default();
    let ast = Document::parse("[r]: /u", &options.parse).unwrap();
    ast.edit(MarkdownOptions::default(), |mut ast| {
        let id = ast.view().root().first_child().unwrap().id();
        let a = |count: usize| "a".repeat(count);
        let render = |source: &str, kind: EventKind<'static>| {
            render_events(
                source,
                document(vec![kind]),
                &options.compile,
                &mut String::new(),
            )
        };
        // At most 1,000 bytes, as cmark-gfm reads them, a line ending one and the spaces and tabs
        // after it none.
        let fits = [
            a(1000),
            format!("{}\n   \t{}", a(500), a(499)),
            format!("{}\t{}", a(500), a(499)),
            format!("{}\\]", a(998)),
            format!("{}\\\\", a(998)),
        ];
        let long = [
            a(1001),
            format!("{}\\]", a(999)),
            format!("{}]", a(997)),
            format!("{}\\", a(997)),
            format!("{}\n{}", a(500), a(500)),
            format!("{}\t{}", a(500), a(500)),
        ];
        let mut check = |label: &String, valid: bool| {
            let kind = definition(Text::from(label.clone()));
            let results = [
                ast.set_kind(id, kind.clone()),
                // A fresh document, as an edit adds no second definition of a label.
                {
                    let fresh = Document::parse("", &options.parse).unwrap();
                    fresh.edit(MarkdownOptions::default(), |mut fresh| {
                        let root = fresh.view().root().id();
                        fresh.append_child(root, kind.clone()).map(drop)
                    })
                },
                render("", kind.clone()),
                DocumentBuilder::new()
                    .consume(&mut document(vec![kind]).into_iter(), usize::MAX)
                    .map(drop),
                // A source-backed label is checked once the source is known.
                {
                    let mut builder = DocumentBuilder::new();
                    builder
                        .consume(
                            &mut document(vec![definition(Text::Source(0..label.len()))])
                                .into_iter(),
                            usize::MAX,
                        )
                        .and_then(|_| {
                            builder
                                .finish(
                                    label,
                                    base_markdown::MarkdownOptions::default(),
                                    base_markdown::Editor::commit,
                                )
                                .map(drop)
                        })
                },
                render(label, definition(Text::Source(0..label.len()))),
            ];
            for result in results {
                if valid {
                    assert!(result.is_ok(), "{:?}: {:?}", label, result);
                } else {
                    assert!(
                        matches!(result, Err(StreamError::InvalidValue)),
                        "{:?}: {:?}",
                        label,
                        result
                    );
                }
            }
        };
        for label in &fits {
            check(label, true);
        }
        for label in &long {
            check(label, false);
        }
    });
}
