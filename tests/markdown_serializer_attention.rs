// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! Attention sequence selection and encoding, ported from the `attention`, `roundtrip attention` and `roundtrip underscores` tests of `mdast-util-to-markdown`.

mod support;
use base_markdown::{markdown::Options, Document, ParseOptions};
use pretty_assertions::assert_eq;
use support::fixture::{
    canonical, to_markdown as to, to_markdown_with_options as to_md_with_opts, Blockquote, Break,
    Delete, Emphasis, InlineCode, Link, Node, Paragraph, Root, Strong, Text,
};
use support::session::{Read, Tree};

fn text(value: &str) -> Node {
    Node::Text(Text {
        value: value.into(),
        position: None,
    })
}

fn emphasis(children: Vec<Node>) -> Node {
    Node::Emphasis(Emphasis {
        children,
        position: None,
    })
}

fn strong(children: Vec<Node>) -> Node {
    Node::Strong(Strong {
        children,
        position: None,
    })
}

fn delete(children: Vec<Node>) -> Node {
    Node::Delete(Delete {
        children,
        position: None,
    })
}

fn paragraph(children: Vec<Node>) -> Node {
    Node::Root(Root {
        children: vec![Node::Paragraph(Paragraph {
            children,
            position: None,
        })],
        position: None,
    })
}

fn markers(emphasis: char, strong: char) -> Options {
    Options {
        emphasis,
        strong,
        ..Default::default()
    }
}

/// Render HTML, counting adjacent attention of the same kind as one node, as the serializer writes it.
/// The HTML of `value` parsed and normalized, as contract 3.3 compares a document with what it
/// reads back as: normalizing merges adjacent attention and unwraps attention inside its own
/// kind, which changes where tags open and close (3.4).
fn html(value: &str) -> String {
    let document = support::normalized(Document::parse(value, &ParseOptions::gfm()).unwrap());
    support::round_trip::html(&document)
}

/// The canonical tree, counting adjacent attention of the same kind as one node.
fn merged<S: AsRef<str>>(document: &Document<S>) -> Vec<String> {
    let mut output: Vec<String> = Vec::new();
    for entry in canonical(document) {
        let boundary = output
            .last()
            .and_then(|last| last.strip_prefix("End(")?.strip_suffix(')'));
        if boundary == Some(entry.as_str()) {
            output.pop();
            continue;
        }
        let joined = output.last().and_then(|last| {
            let left = last.strip_prefix("text:\"")?.strip_suffix('"')?;
            let right = entry.strip_prefix("text:\"")?.strip_suffix('"')?;
            Some(format!("text:\"{left}{right}\""))
        });
        if let Some(joined) = joined {
            *output.last_mut().unwrap() = joined;
        } else {
            output.push(entry);
        }
    }
    output
}

fn to_markdown<S: AsRef<str> + Clone>(document: &Document<S>, options: &Options) -> String {
    let written = support::fixture::to_markdown_with_options(document, options).unwrap();
    support::fixture::assert_runs_as_planned(document, document.root(), options);
    written
}

/// Check that serializing `markdown` again changes nothing.
fn assert_stable(markdown: &str, options: &Options) {
    let parsed = support::normalized(Document::parse(markdown, &ParseOptions::gfm()).unwrap());
    assert_eq!(
        to_markdown(&parsed, options),
        markdown,
        "{markdown:?} should serialize to itself"
    );
}

/// Serialize phrasing in a paragraph and check that parsing the result gives the same tree.
fn serialize(children: Vec<Node>, options: &Options) -> String {
    let tree = paragraph(children);
    let markdown = to_md_with_opts(&tree, options).unwrap();
    let parsed = Document::parse(&markdown, &ParseOptions::gfm()).unwrap();
    let expected = support::normalized(tree.document());
    assert_eq!(
        merged(&parsed),
        merged(&expected),
        "{markdown:?} should parse to the serialized tree"
    );
    assert_stable(&markdown, options);
    markdown
}

/// Parse and serialize Markdown, checking the rendered HTML is unchanged.
fn roundtrip(source: &str, options: &Options) -> String {
    let document = support::normalized(Document::parse(source, &ParseOptions::gfm()).unwrap());
    let markdown = to_markdown(&document, options);
    assert_eq!(
        html(&markdown),
        html(source),
        "{source:?} serialized as {markdown:?} should render the same"
    );
    assert_stable(&markdown, options);
    markdown
}

#[test]
fn adjacent_attention_from_markdown() {
    for (source, expected) in [
        ("*a*_b_", "*ab*\n"),
        ("*a*_b_*c*", "*abc*\n"),
        ("**a**__b__", "**ab**\n"),
        ("_a_*b*", "*ab*\n"),
        ("__a__**b**", "**ab**\n"),
        ("*a*__b__", "*a*__b__\n"),
        ("**a***b*", "**a**_b_\n"),
        ("*a*_b_**c**", "*ab*__c__\n"),
        ("*a*_**b**_", "_a**b**_\n"),
        ("[*a*](b)*c*", "[*a*](b)*c*\n"),
        ("> *a*_b_\n> - **c**__d__", "> *ab*\n>\n> - **cd**\n"),
        ("# *a*_b_", "# *ab*\n"),
        ("| *a*_b_ |\n| - |", "| *ab* |\n| --- |\n"),
        ("~~a~~ ~b~", "~~a~~ ~~b~~\n"),
    ] {
        assert_eq!(
            roundtrip(source, &Options::default()),
            expected,
            "{source:?}"
        );
    }

    assert_eq!(
        roundtrip("*a*_b_", &markers('_', '_')),
        "_ab_\n",
        "should merge with the configured marker"
    );
    assert_eq!(
        roundtrip("*a*__b__", &markers('_', '_')),
        "_a_**b**\n",
        "should keep the configured marker first"
    );
}

#[test]
fn merge_attention() {
    assert_eq!(
        serialize(
            vec![
                emphasis(vec![emphasis(vec![text("a")])]),
                emphasis(vec![emphasis(vec![text("b")])]),
            ],
            &Options::default()
        ),
        "*ab*\n",
        "should merge the children of merged attention too, and unwrap the emphasis left alone in emphasis"
    );

    assert_eq!(
        serialize(
            vec![
                emphasis(vec![text("a ")]),
                text(""),
                emphasis(vec![text("b")]),
            ],
            &Options::default()
        ),
        "*a b*\n",
        "should merge attention separated by empty text, which normalization removes"
    );

    assert_eq!(
        serialize(
            vec![delete(vec![text("a ")]), text(""), delete(vec![text("b")]),],
            &Options::default()
        ),
        "~~a b~~\n",
        "should merge strikethrough separated by empty text"
    );

    assert_eq!(
        serialize(
            vec![
                emphasis(vec![text("a")]),
                strong(vec![text("b")]),
                emphasis(vec![text("c")]),
            ],
            &Options::default()
        ),
        "*a*__b__*c*\n",
        "should not merge attention separated by other nodes"
    );
}

#[test]
fn join_opening() {
    for (children, options, expected) in [
        // Attention starting attention takes the other marker, so the runs stay apart.
        (
            vec![emphasis(vec![strong(vec![text("a")]), text(" b")])],
            markers('*', '*'),
            "*__a__ b*\n",
        ),
        (
            vec![emphasis(vec![strong(vec![text("a")]), text(".")])],
            markers('*', '*'),
            "*__a__.*\n",
        ),
        // `__` cannot close between letters, so the inner strong takes `**`.
        (
            vec![emphasis(vec![strong(vec![text("a")]), text("b")])],
            markers('*', '*'),
            "_**a**b_\n",
        ),
        // `**` cannot close between punctuation and a letter either, so the letter is encoded.
        (
            vec![emphasis(vec![strong(vec![text(".")]), text("b")])],
            markers('*', '*'),
            "*__.__&#x62;*\n",
        ),
        (
            vec![emphasis(vec![strong(vec![text(".")]), text(".")])],
            markers('_', '_'),
            "_**.**._\n",
        ),
        (
            vec![strong(vec![emphasis(vec![text("a")]), text(" b")])],
            markers('*', '*'),
            "**_a_ b**\n",
        ),
        // Emphasis in emphasis is unwrapped, so it is written once.
        (
            vec![emphasis(vec![
                emphasis(vec![emphasis(vec![text("[")]), text("(")]),
                text("-"),
            ])],
            markers('*', '*'),
            "*\\[(-*\n",
        ),
    ] {
        assert_eq!(serialize(children, &options), expected);
    }

    assert_eq!(
        serialize(
            vec![emphasis(vec![
                Node::Break(Break { position: None }),
                text("a")
            ])],
            &Options::default()
        ),
        "*\\\na*\n",
        "should count a hard break starting attention as punctuation"
    );

    assert_eq!(
        to(&paragraph(vec![emphasis(vec![
            text("a"),
            Node::Break(Break { position: None })
        ])]))
        .unwrap(),
        "*a*\n",
        "should move a hard break ending attention out, where it ends the paragraph and is removed"
    );
}

#[test]
fn attention() {
    let text_a = || vec![text("a")];
    let text_b = || vec![text("b")];

    assert_eq!(
        serialize(
            vec![emphasis(text_a()), emphasis(text_b())],
            &Options::default()
        ),
        "*ab*\n",
        "should merge emphasis next to emphasis"
    );

    assert_eq!(
        serialize(
            vec![emphasis(vec![emphasis(text_a())])],
            &Options::default()
        ),
        "*a*\n",
        "should write emphasis that is the only child of emphasis once"
    );

    assert_eq!(
        serialize(
            vec![strong(text_a()), strong(text_b())],
            &Options::default()
        ),
        "**ab**\n",
        "should merge strong next to strong"
    );

    assert_eq!(
        serialize(vec![strong(vec![emphasis(text_a())])], &Options::default()),
        "**_a_**\n",
        "should use the other marker for emphasis in strong"
    );

    assert_eq!(
        serialize(vec![emphasis(vec![strong(text_a())])], &Options::default()),
        "*__a__*\n",
        "should use the other marker for strong in emphasis, so the runs stay apart"
    );

    assert_eq!(
        serialize(vec![emphasis(vec![strong(text_a())])], &markers('_', '_')),
        "_**a**_\n",
        "should use the other marker for strong in emphasis w/ `_`, so the runs stay apart"
    );

    assert_eq!(
        serialize(
            vec![strong(vec![strong(text_a()), text(" b")])],
            &Options::default()
        ),
        "**a b**\n",
        "should unwrap strong in strong, which renders as the strong around it"
    );

    assert_eq!(
        serialize(
            vec![emphasis(vec![strong(text_a()), text(" b")])],
            &Options::default()
        ),
        "*__a__ b*\n",
        "should use the other marker for attention starting attention, rather than join the runs"
    );

    assert_eq!(
        serialize(
            vec![emphasis(vec![strong(text_a()), text("b")])],
            &Options::default()
        ),
        "_**a**b_\n",
        "should use `**` inside, where `__` would be between letters"
    );

    assert_eq!(
        serialize(
            vec![emphasis(text_a()), emphasis(text_b())],
            &markers('_', '*')
        ),
        "_ab_\n",
        "should merge with the configured marker"
    );

    assert_eq!(
        serialize(
            vec![
                emphasis(text_a()),
                emphasis(text_b()),
                emphasis(vec![text("c")]),
                emphasis(vec![text("d")]),
            ],
            &Options::default()
        ),
        "*abcd*\n",
        "should merge several nodes"
    );

    assert_eq!(
        serialize(
            vec![strong(text_a()), emphasis(text_b())],
            &Options::default()
        ),
        "**a**_b_\n",
        "should use the other marker for emphasis after strong"
    );

    assert_eq!(
        serialize(
            vec![emphasis(text_a()), strong(text_b())],
            &markers('_', '_')
        ),
        "_a_**b**\n",
        "should use the other marker for strong after emphasis"
    );

    assert_eq!(
        serialize(
            vec![text("a"), emphasis(text_b()), text("c")],
            &markers('_', '_')
        ),
        "a*b*c\n",
        "should use the other marker if underscores cannot form between words"
    );

    assert_eq!(
        serialize(
            vec![strong(vec![emphasis(vec![
                delete(vec![text(".a")]),
                text("b"),
            ])])],
            &markers('_', '_')
        ),
        "__*~~.a~~b*__\n",
        "should use other markers if sequences would pair partially"
    );

    let mut nested = emphasis(vec![text("x")]);
    for _ in 0..5 {
        nested = emphasis(vec![nested]);
    }
    // Emphasis nested this deeply with nothing between would have no spelling, as a third
    // opening run apart could close the first of its marker, and joined, the closing runs take
    // the wrong sizes, but normalizing leaves it one emphasis.
    assert_eq!(
        to(&nested).unwrap(),
        "*x*\n",
        "should write emphasis nested deeply with nothing between once"
    );

    assert_eq!(
        serialize(
            vec![
                text("a "),
                delete(vec![text("b "), delete(vec![text("c")]), text(" d")]),
                text(" e"),
            ],
            &Options::default()
        ),
        "a ~~b c d~~ e\n",
        "should unwrap strikethrough in strikethrough"
    );

    assert_eq!(
        serialize(
            vec![
                text("a"),
                delete(text_b()),
                text("c "),
                emphasis(vec![text("d")]),
                emphasis(vec![text("e")]),
            ],
            &Options::default()
        ),
        "a~~b~~c *de*\n",
        "should support strikethrough inside words"
    );

    assert_eq!(
        serialize(
            vec![delete(text_a()), delete(text_b())],
            &Options::default()
        ),
        "~~ab~~\n",
        "should merge strikethrough next to strikethrough"
    );
}

#[test]
fn encode() {
    assert_eq!(
        serialize(
            vec![text("a"), emphasis(vec![text("💡b")])],
            &markers('_', '*')
        ),
        "&#x61;_💡b_\n",
        "should keep astral characters whole when encoding next to emphasis"
    );

    assert_eq!(
        serialize(
            vec![emphasis(vec![text("b💡")]), text("a")],
            &markers('_', '*')
        ),
        "_b💡_&#x61;\n",
        "should keep astral characters whole when encoding after emphasis"
    );

    assert_eq!(
        serialize(
            vec![text("a"), emphasis(vec![text(" b ")]), text("c")],
            &markers('_', '*')
        ),
        "a _b_ c\n",
        "should move whitespace out of emphasis rather than encode it"
    );

    assert_eq!(
        serialize(
            vec![text("a"), emphasis(vec![text("b c")]), text("d")],
            &markers('_', '*')
        ),
        "a*b c*d\n",
        "should use the other marker if it needs nothing encoded"
    );

    assert_eq!(
        serialize(
            vec![strong(vec![
                text("a"),
                emphasis(vec![text("b c")]),
                text("d")
            ])],
            &Options::default()
        ),
        "**a*b c*d**\n",
        "should use `*` between letters, where it needs nothing encoded"
    );

    // Empty attention cannot be written, so normalizing removes it and joins the text around it.
    assert_eq!(
        serialize(
            vec![text("a"), emphasis(Vec::new()), text("b")],
            &markers('_', '*')
        ),
        "ab\n",
        "should remove empty emphasis"
    );

    assert_eq!(
        serialize(
            vec![text("a"), strong(Vec::new()), text("b")],
            &markers('*', '_')
        ),
        "ab\n",
        "should remove empty strong"
    );

    assert_eq!(
        serialize(
            vec![
                Node::Break(Break { position: None }),
                emphasis(vec![text(" x")])
            ],
            &markers('_', '*')
        ),
        "\\\n&#x20;_x_\n",
        "should move whitespace out of emphasis after a hard break, where it starts a line"
    );

    assert_eq!(
        serialize(
            vec![text("a"), text(""), strong(vec![text(" b")])],
            &Options::default()
        ),
        "a **b**\n",
        "should move whitespace out of strong, joining it to text before empty text"
    );

    assert_eq!(
        serialize(vec![strong(vec![text(" a ")])], &Options::default()),
        "&#x20;**a**&#x20;\n",
        "should move whitespace out of strong, and encode it at the edges of the paragraph"
    );

    assert_eq!(
        serialize(
            vec![text("a"), emphasis(vec![text(" ")]), text("b")],
            &Options::default()
        ),
        "a b\n",
        "should remove attention that holds only whitespace"
    );

    assert_eq!(
        serialize(
            vec![text("\\a"), emphasis(vec![text("!")])],
            &Options::default()
        ),
        "\\\\&#x61;*!*\n",
        "should escape a backslash before a letter that is encoded for attention"
    );

    assert_eq!(
        serialize(
            vec![emphasis(vec![text("d"), strong(vec![text("a_bc")])])],
            &Options::default()
        ),
        "_d**a_bc**_\n",
        "should write `**` inside `_` where that encodes no letter"
    );

    assert_eq!(
        serialize(
            vec![emphasis(vec![text(".")]), text("a_bc")],
            &Options::default()
        ),
        "*.*&#x61;\\_bc\n",
        "should escape `_` after a letter that is encoded for attention"
    );

    assert_eq!(
        serialize(
            vec![emphasis(vec![strong(vec![text("ab_c")]), text("d")])],
            &Options::default()
        ),
        "_**ab_c**d_\n",
        "should write `**` inside `_`, between letters, where that encodes no letter"
    );

    assert_eq!(
        serialize(
            vec![
                text("y"),
                emphasis(vec![text("ab_c"), strong(vec![text(".x")])])
            ],
            &Options::default()
        ),
        "y*ab\\_&#x63;__.x__*\n",
        "should escape `_` before a letter that is encoded for attention"
    );

    assert_eq!(
        serialize(
            vec![emphasis(vec![text("a__b"), strong(vec![text("x")])])],
            &Options::default()
        ),
        "_a__b**x**_\n",
        "should leave an underscore run between letters as it is where no letter is encoded"
    );

    assert_eq!(
        serialize(
            vec![
                text("y"),
                emphasis(vec![text("a__b"), strong(vec![text(".x")])])
            ],
            &Options::default()
        ),
        "y*a\\_\\_&#x62;__.x__*\n",
        "should escape an underscore run before a letter encoded for attention"
    );

    assert_eq!(
        serialize(
            vec![emphasis(vec![text("a\\_b"), strong(vec![text("x")])])],
            &Options::default()
        ),
        "_a\\\\\\_b**x**_\n",
        "should escape a backslash and the underscore after it, which can open there"
    );

    assert_eq!(
        serialize(
            vec![
                text("y"),
                emphasis(vec![text("a\\_b"), strong(vec![text(".x")])])
            ],
            &Options::default()
        ),
        "y*a\\\\\\_&#x62;__.x__*\n",
        "should not escape an escaped underscore before a letter encoded for attention again"
    );

    assert_eq!(
        to(&Node::Blockquote(Blockquote {
            children: vec![emphasis(vec![text("*")])],
            position: None
        }))
        .unwrap(),
        "> *\\**\n",
        "should serialize emphasis outside phrasing"
    );

    assert_eq!(
        to_md_with_opts(
            &Node::Blockquote(Blockquote {
                children: vec![delete(Vec::new())],
                position: None
            }),
            &Options::default()
        )
        .unwrap(),
        ">\n",
        "should remove empty strikethrough outside phrasing"
    );

    for options in [markers('x', '*'), markers('*', 'x')] {
        assert!(
            to_md_with_opts(
                &Node::Blockquote(Blockquote {
                    children: vec![emphasis(vec![strong(vec![text("a")])])],
                    position: None
                }),
                &options
            )
            .is_err(),
            "should fail on an invalid marker outside phrasing"
        );
    }
}

#[test]
fn encode_split_text() {
    // Unmatched delimiter runs stay in text next to attention, whose boundary escaping cannot see when the text is written.
    for (source, expected) in [
        ("_x**a_b**_", "_x**a_b**_\n"),
        ("_x**ab_c**d_", "*x**ab_c**d*\n"),
        ("_a_b**x**_", "_a_b**x**_\n"),
        ("_a\\_b**x**_", "_a_b**x**_\n"),
    ] {
        assert_eq!(
            roundtrip(source, &Options::default()),
            expected,
            "{source:?}"
        );
    }
}

#[test]
fn encode_after_empty_text() {
    // Normalization removes empty text, so the character attention is encoded against is that of the next node that writes something.
    fn inline_code(value: &str) -> Node {
        Node::InlineCode(InlineCode {
            value: value.into(),
            position: None,
            lang: None,
        })
    }
    type Wrap = fn(Vec<Node>) -> Node;
    // A closing sequence after punctuation does not flank before a letter, so the letter is encoded.
    let kinds: [(Wrap, &str); 3] = [(emphasis, "*"), (strong, "**"), (delete, "~~")];
    for (wrap, marker) in kinds {
        for (after, expected) in [
            (
                vec![text(""), text("b")],
                format!("{marker}a.{marker}&#x62;\n"),
            ),
            (
                vec![text(""), text(""), text(""), text("b")],
                format!("{marker}a.{marker}&#x62;\n"),
            ),
            (
                vec![text(""), inline_code("b")],
                format!("{marker}a.{marker}`b`\n"),
            ),
            (vec![text(""), text("")], format!("{marker}a.{marker}\n")),
        ] {
            let mut children = vec![wrap(vec![text("a.")])];
            children.extend(after);
            let markdown = to_md_with_opts(&paragraph(children), &Options::default()).unwrap();
            assert_eq!(markdown, expected, "{marker:?}");
            assert_stable(&markdown, &Options::default());
        }
    }
}

#[test]
fn encode_after_cleared_text() {
    // Clearing the text a reference was split off keeps the reference for the text after it.
    let document =
        Document::parse("see *old.*&#x6E;ew text\n".to_owned(), &ParseOptions::gfm()).unwrap();
    let document = document.edit(Default::default(), |mut editor| {
        let cleared = editor
            .descendants(editor.root_id())
            .find(|&id| {
                matches!(
                    editor.node(id).unwrap().kind(),
                    base_markdown::stream::EventKind::Text(value)
                        if value.resolve(editor.source()).ok() == Some("n")
                )
            })
            .unwrap();
        editor.set_text(cleared, "").unwrap();
        // The commit normalizes the tree before it is written.
        editor.commit()
    });
    let markdown = to_markdown(&document, &Options::default());
    assert_eq!(markdown, "see *old.*&#x65;w text\n");
    assert_stable(&markdown, &Options::default());
}

#[test]
fn encode_tilde() {
    for (children, expected) in [
        (vec![delete(vec![text("~a~")])], "~~\\~a\\~~~\n"),
        (vec![text("a~"), delete(vec![text("b")])], "a\\~~~b~~\n"),
        (vec![delete(vec![text("a")]), text("~b")], "~~a~~\\~b\n"),
        (vec![delete(vec![text("a\\~")])], "~~a\\\\\\~~~\n"),
    ] {
        assert_eq!(serialize(children, &Options::default()), expected);
    }

    for (children, expected) in [
        (vec![emphasis(vec![text("~a~")])], "*\\~a\\~*\n"),
        (vec![delete(vec![text("~~a~~")])], "~~\\~\\~a\\~\\~~~\n"),
        (vec![delete(vec![text("a\\~~")])], "~~a\\\\\\~\\~~~\n"),
    ] {
        assert_eq!(serialize(children, &Options::default()), expected);
    }

    for source in [
        "~\\~~\"a@b.c<www.a.b*",
        "~~b~~~c",
        "~a\\~~",
        "a\\~~~b~~",
        "*\\~a\\~*",
        "**\\~w!\\~**",
        "__\"a~1-~~__~~",
        "`__:_*\\\"~:~~_💡",
    ] {
        roundtrip(source, &Options::default());
    }
}

#[test]
fn encode_literal_domain() {
    // The underscore before a reference is escaped, as next to it, punctuation, it could close a
    // run. Escaped, it ends the domain early, which would link it, so the literal is escaped
    // too.
    for (source, expected) in [
        (
            "\\*\\*www.a.bx_&#x62;_\\~b_",
            "\\*\\*www\\.a.bx\\_&#x62;_\\~b_\n",
        ),
        (
            "\\*\\*http://a.bx_&#x62;_\\~b_",
            "\\*\\*http\\://a.bx\\_&#x62;_\\~b_\n",
        ),
        (
            "\\*\\*https://a.bx_&#x62;_\\~b_",
            "\\*\\*https\\://a.bx\\_&#x62;_\\~b_\n",
        ),
        ("*www\\.a\\_1*", "_www.a_1_\n"),
        ("*http\\://www\\.a\\_b*", "_http://www.a_b_\n"),
    ] {
        assert_eq!(
            roundtrip(source, &markers('_', '*')),
            expected,
            "{source:?}"
        );
    }
}

#[test]
fn roundtrip_attention() {
    for kind in ["emphasis", "strong"] {
        for marker in ['*', '_'] {
            for open in [true, false] {
                for inside in [".", " ", "a"] {
                    for outside in [".", " ", "a"] {
                        let value = if open {
                            format!("{inside}y")
                        } else {
                            format!("y{inside}")
                        };
                        let attention = if kind == "emphasis" {
                            emphasis(vec![text(&value)])
                        } else {
                            strong(vec![text(&value)])
                        };
                        let children = if open {
                            vec![text(&format!("x{outside}")), attention]
                        } else {
                            vec![attention, text(&format!("{outside}z"))]
                        };
                        serialize(children, &markers(marker, marker));
                    }
                }
            }
        }
    }
}

#[test]
fn roundtrip_underscores() {
    for place in ["text", "after", "before", "start", "end"] {
        for kind in ["emphasis", "strong"] {
            for marker in ['*', '_'] {
                // Attention does not matter for underscores in plain text.
                if place == "text" && (kind != "emphasis" || marker != '*') {
                    continue;
                }
                for before in [".", " ", "a"] {
                    for after in [".", " ", "a"] {
                        let value = format!(
                            "{}{before}_{after}{}",
                            if matches!(place, "after" | "start") {
                                ""
                            } else {
                                "x"
                            },
                            if matches!(place, "before" | "end") {
                                ""
                            } else {
                                "y"
                            }
                        );
                        let attention = |children| {
                            if kind == "emphasis" {
                                emphasis(children)
                            } else {
                                strong(children)
                            }
                        };
                        let mut children = Vec::new();
                        if place == "after" {
                            children.push(attention(vec![text("z")]));
                        }
                        if matches!(place, "start" | "end") {
                            children.push(attention(vec![text(&value)]));
                        } else {
                            children.push(text(&value));
                        }
                        if place == "before" {
                            children.push(attention(vec![text("z")]));
                        }
                        serialize(children, &markers(marker, marker));
                    }
                }
            }
        }
    }
}

#[test]
fn roundtrip_documents() {
    assert_eq!(
        roundtrip("&#x1F4A1;**a**&#x1F4A1;\n", &Options::default()),
        "💡**a**💡\n",
        "should roundtrip astral characters around attention"
    );

    for marker in ["*", "_"] {
        let value = [
            "Separate paragraphs:",
            "",
            "a * is this emphasis? *",
            "",
            "a ** is this emphasis? **",
            "",
            "a *** is this emphasis? ***",
            "",
            "a *\\* is this emphasis? *\\*",
            "",
            "a \\** is this emphasis? \\**",
            "",
            "a **\\* is this emphasis? **\\*",
            "",
            "a *\\** is this emphasis? *\\**",
            "",
            "One paragraph:",
            "",
            "a * is this emphasis? *",
            "a ** is this emphasis? **",
            "a *** is this emphasis? ***",
            "a *\\* is this emphasis? *\\*",
            "a \\** is this emphasis? \\**",
            "a **\\* is this emphasis? **\\*",
            "a *\\** is this emphasis? *\\**",
        ]
        .join("\n")
        .replace('*', marker);
        let document = Document::parse(&value, &ParseOptions::gfm()).unwrap();
        let markdown = base_markdown::markdown::to_markdown(&document).unwrap();
        assert_eq!(
            canonical(&Document::parse(&markdown, &ParseOptions::gfm()).unwrap()),
            canonical(&document),
            "should roundtrip `{marker}` (tree)"
        );
        roundtrip(&value, &Options::default());
    }

    assert_eq!(
        roundtrip("***x**__y__*", &Options::default()),
        "*__xy__*\n",
        "should merge strong in emphasis"
    );

    for value in [
        "**x_a\\@b.**",
        "**é\\_a\\@b.\\éwww\\.a:\\_`a`**",
        "(____",
        "Once activated, a service worker ______, then transitions to idle…",
    ] {
        let once = roundtrip(value, &Options::default());
        assert_eq!(roundtrip(&once, &Options::default()), once, "{value:?}");
    }
}

/// Serialize phrasing in a paragraph, returning the Markdown and whether it parses back to the same tree and serializes to itself again.
fn exact(children: Vec<Node>, options: &Options) -> (String, bool) {
    let tree = paragraph(children);
    let markdown = to_md_with_opts(&tree, options).unwrap();
    let parsed = Document::parse(&markdown, &ParseOptions::gfm()).unwrap();
    // The serializer writes the normalized tree, so that is what the output must parse back to.
    let expected = support::normalized(tree.document());
    let same = merged(&parsed) == merged(&expected);
    let parsed = support::normalized(parsed);
    let stable = to_markdown(&parsed, options) == markdown;
    (markdown, same && stable)
}

/// Parse, normalize and serialize Markdown, checking the result parses to the same tree and serializes to itself again.
fn exact_roundtrip(source: &str, options: &Options) -> String {
    let document = support::normalized(Document::parse(source, &ParseOptions::gfm()).unwrap());
    let markdown = to_markdown(&document, options);
    let parsed = Document::parse(&markdown, &ParseOptions::gfm()).unwrap();
    assert_eq!(
        merged(&parsed),
        merged(&document),
        "{source:?} serialized as {markdown:?} should parse to the same tree"
    );
    assert_stable(&markdown, options);
    markdown
}

#[test]
fn nested_attention_sharing_an_edge() {
    // The enclosing sequence at the other edge would fail the rule of 3 against the joined run.
    for (source, expected) in [
        ("***a**~*", "*__a__\\~*\n"),
        ("***a**.*", "*__a__.*\n"),
        ("***a**.*.", "*__a__.*.\n"),
        ("*.**a***.", "*.__a__*.\n"),
    ] {
        assert_eq!(
            exact_roundtrip(source, &Options::default()),
            expected,
            "{source:?}"
        );
    }

    for (children, expected) in [
        (
            vec![
                text("."),
                emphasis(vec![text("."), strong(vec![text("a")])]),
                text("."),
            ],
            ".*.__a__*.\n",
        ),
        (
            vec![
                strong(vec![emphasis(vec![text("a")]), text(".")]),
                text("."),
            ],
            "**_a_.**.\n",
        ),
        (
            vec![
                text("."),
                strong(vec![text("."), emphasis(vec![text("a")])]),
                text("."),
            ],
            ".**._a_**.\n",
        ),
        // Where the rule of 3 would not keep them apart either, the runs stay apart.
        (
            vec![strong(vec![emphasis(vec![text("a")]), text(" b")])],
            "**_a_ b**\n",
        ),
        (
            vec![emphasis(vec![text("a "), strong(vec![text("b")])])],
            "*a __b__*\n",
        ),
        (
            vec![
                emphasis(vec![strong(vec![text("a")]), text(".")]),
                text("."),
            ],
            "*__a__.*.\n",
        ),
    ] {
        assert_eq!(serialize(children, &Options::default()), expected);
    }

    // Attention at both edges of attention in its own kind is unwrapped, so it is written once.
    let children = vec![
        emphasis(vec![strong(vec![
            emphasis(vec![text("c")]),
            text(" "),
            strong(vec![text(".")]),
        ])]),
        text("a"),
    ];
    assert_eq!(serialize(children, &markers('*', '*')), "*__c .__*&#x61;\n");
}

#[test]
fn nested_attention_edges() {
    let attention = |strong_kind: bool, children: Vec<Node>| {
        if strong_kind {
            strong(children)
        } else {
            emphasis(children)
        }
    };
    let name = |strong_kind: bool| if strong_kind { "strong" } else { "emphasis" };
    // An empty neighbour is the edge of the block.
    let neighbours = [".", "~", "a", " ", ""];
    // The cases, in order, checked on a few threads.
    let all_options = [markers('*', '*'), markers('_', '_')];
    let mut cases = Vec::new();
    for options in &all_options {
        for outer in [false, true] {
            for inner in [false, true] {
                for edge in ["opening", "closing", "both"] {
                    for content in neighbours.iter().filter(|value| !value.is_empty()) {
                        // The text between the inner attention and the other edge of the outer one.
                        for middle in neighbours {
                            if (edge == "both") != middle.is_empty() {
                                continue;
                            }
                            for before in neighbours {
                                for after in neighbours {
                                    cases.push((
                                        options, outer, inner, edge, *content, middle, before,
                                        after,
                                    ));
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    // For each case that does not round-trip, whether a character reference keeps a sequence
    // from flanking, or what fails.
    let results = support::parallel::map(cases.len(), |index| {
        let (options, outer, inner, edge, content, middle, before, after) = cases[index];
        let nested = attention(inner, vec![text(content)]);
        let children = match edge {
            "opening" => vec![nested, text(middle)],
            "closing" => vec![text(middle), nested],
            _ => vec![nested],
        };
        let mut phrasing = Vec::new();
        if !before.is_empty() {
            phrasing.push(text(before));
        }
        phrasing.push(attention(outer, children));
        if !after.is_empty() {
            phrasing.push(text(after));
        }
        let (markdown, same) = exact(phrasing, options);
        if same {
            return None;
        }
        // A character reference next to a sequence can keep it from flanking, which is not checked again (#101).
        if [";*", ";_", "*&", "_&"]
            .iter()
            .any(|pair| markdown.contains(pair))
        {
            return Some(Err(()));
        }
        Some(Ok(format!(
            "{} in {} at the {edge} edge, with {content:?} inside, {middle:?} between, {before:?} before and {after:?} after, with `{}`: {markdown:?}",
            name(inner),
            name(outer),
            options.emphasis,
        )))
    });
    let encoded = results
        .iter()
        .flatten()
        .filter(|result| result.is_err())
        .count();
    let failures: Vec<String> = results
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .collect();
    assert!(
        failures.is_empty(),
        "{} cases do not round-trip:\n{}",
        failures.len(),
        failures.join("\n")
    );
    // Lower this as cases with character references next to sequences are fixed.
    assert!(
        encoded <= 336,
        "{} cases with character references",
        encoded
    );
}

fn link(children: Vec<Node>) -> Node {
    Node::Link(Link {
        children,
        position: None,
        url: "u".into(),
        title: None,
    })
}

#[test]
fn attention_after_literal_shaped_link_text() {
    // No literal forms in link text, so attention and code after text shaped like one are
    // written with plain markers and read back (#295).
    let code = |value: &str| {
        Node::InlineCode(InlineCode {
            value: value.into(),
            lang: None,
            position: None,
        })
    };
    for (children, options, expected) in [
        (
            vec![link(vec![text("http://a.b"), strong(vec![text("b")])])],
            markers('*', '*'),
            "[http://a.b**b**](u)\n",
        ),
        (
            vec![link(vec![text("www.a.b"), emphasis(vec![text("c")])])],
            markers('*', '*'),
            "[www.a.b*c*](u)\n",
        ),
        (
            vec![link(vec![emphasis(vec![
                text("http://a.b"),
                strong(vec![text("a")]),
            ])])],
            markers('_', '*'),
            "[_http://a.b**a**_](u)\n",
        ),
        (
            vec![link(vec![emphasis(vec![text("http://b")]), text("a")])],
            markers('*', '*'),
            "[*http://b*a](u)\n",
        ),
        (
            vec![link(vec![text("x http://a.b"), code("*")])],
            markers('*', '*'),
            "[x http://a.b`*`](u)\n",
        ),
        (
            vec![link(vec![text("a@b.c"), emphasis(vec![text("d")])])],
            markers('*', '*'),
            "[a@b.c*d*](u)\n",
        ),
    ] {
        assert_eq!(serialize(children, &options), expected);
    }
    // An escape after literal-shaped link text keeps the emphasis after it (#205).
    for source in ["[www.x.com\\!_e_](/l)", "[![www.x.com\\!_e_](u)](/l)"] {
        roundtrip(source, &Options::default());
    }
}
