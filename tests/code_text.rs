// Released under the MIT License.
// Copyright, 2022, by Bernhard Berger.
// Copyright, 2022-2024, by Titus Wormer.
// Copyright, 2024, by Yuval Shavit.
// Copyright, 2026, by Samuel Williams.

mod support;
use base_markdown::markdown::to_markdown;
use base_markdown::{
    message, to_html, to_html_with_options, CompileOptions, Document, Options, ParseOptions,
};
use pretty_assertions::assert_eq;
use support::fixture::parse_fixture;
use support::fixture::Position;
use support::fixture::{InlineCode, Node, Paragraph, Root, Text};
use support::linear::{assert_linear, timed};

#[test]
fn code_text() -> Result<(), message::Message> {
    let danger = Options {
        compile: CompileOptions {
            allow_dangerous_html: true,
            allow_dangerous_protocol: true,
            ..Default::default()
        },
        ..Default::default()
    };

    assert_eq!(
        to_html("`foo`"),
        "<p><code>foo</code></p>",
        "should support code"
    );

    assert_eq!(
        to_html("`` foo ` bar ``"),
        "<p><code>foo ` bar</code></p>",
        "should support code w/ more accents"
    );

    assert_eq!(
        to_html("` `` `"),
        "<p><code>``</code></p>",
        "should support code w/ fences inside, and padding"
    );

    assert_eq!(
        to_html("`  ``  `"),
        "<p><code> `` </code></p>",
        "should support code w/ extra padding"
    );

    assert_eq!(
        to_html("` a`"),
        "<p><code> a</code></p>",
        "should support code w/ unbalanced padding"
    );

    assert_eq!(
        to_html("`\u{a0}b\u{a0}`"),
        "<p><code>\u{a0}b\u{a0}</code></p>",
        "should support code w/ non-padding whitespace"
    );

    assert_eq!(
        to_html("` `\n`  `"),
        "<p><code> </code>\n<code>  </code></p>",
        "should support code w/o data"
    );

    assert_eq!(
        to_html("``\nfoo\nbar  \nbaz\n``"),
        "<p><code>foo bar   baz</code></p>",
        "should support code w/o line endings (1)"
    );

    assert_eq!(
        to_html("``\nfoo \n``"),
        "<p><code>foo </code></p>",
        "should support code w/o line endings (2)"
    );

    assert_eq!(
        to_html("`foo   bar \nbaz`"),
        "<p><code>foo   bar  baz</code></p>",
        "should not support whitespace collapsing"
    );

    assert_eq!(
        to_html("`foo\\`bar`"),
        "<p><code>foo\\</code>bar`</p>",
        "should not support character escapes"
    );

    assert_eq!(
        to_html("``foo`bar``"),
        "<p><code>foo`bar</code></p>",
        "should support more accents"
    );

    assert_eq!(
        to_html("` foo `` bar `"),
        "<p><code>foo `` bar</code></p>",
        "should support less accents"
    );

    assert_eq!(
        to_html("*foo`*`"),
        "<p>*foo<code>*</code></p>",
        "should precede over emphasis"
    );

    assert_eq!(
        to_html("[not a `link](/foo`)"),
        "<p>[not a <code>link](/foo</code>)</p>",
        "should precede over links"
    );

    assert_eq!(
        to_html("`<a href=\"`\">`"),
        "<p><code>&lt;a href=&quot;</code>&quot;&gt;`</p>",
        "should have same precedence as HTML (1)"
    );

    assert_eq!(
        to_html_with_options("<a href=\"`\">`", &danger),
        "<p><a href=\"`\">`</p>",
        "should have same precedence as HTML (2)"
    );

    assert_eq!(
        to_html("`<http://foo.bar.`baz>`"),
        "<p><code>&lt;http://foo.bar.</code>baz&gt;`</p>",
        "should have same precedence as autolinks (1)"
    );

    assert_eq!(
        to_html("<http://foo.bar.`baz>`"),
        "<p><a href=\"http://foo.bar.%60baz\">http://foo.bar.`baz</a>`</p>",
        "should have same precedence as autolinks (2)"
    );

    assert_eq!(
        to_html("```foo``"),
        "<p>```foo``</p>",
        "should not support more accents before a fence"
    );

    assert_eq!(
        to_html("`foo"),
        "<p>`foo</p>",
        "should not support no closing fence (1)"
    );

    assert_eq!(
        to_html("`foo``bar``"),
        "<p>`foo<code>bar</code></p>",
        "should not support no closing fence (2)"
    );

    // Extra:
    assert_eq!(
        to_html("`foo\t\tbar`"),
        "<p><code>foo\t\tbar</code></p>",
        "should support tabs in code"
    );

    assert_eq!(
        to_html("\\``x`"),
        "<p>`<code>x</code></p>",
        "should support an escaped initial grave accent"
    );

    assert_eq!(
        parse_fixture("a `alpha` b.", &Default::default())?,
        Node::Root(Root {
            children: vec![Node::Paragraph(Paragraph {
                children: vec![
                    Node::Text(Text {
                        value: "a ".into(),
                        position: Some(Position::new(1, 1, 0, 1, 3, 2))
                    }),
                    Node::InlineCode(InlineCode {
                        value: "alpha".into(),
                        position: Some(Position::new(1, 3, 2, 1, 10, 9)),
                        lang: None,
                    }),
                    Node::Text(Text {
                        value: " b.".into(),
                        position: Some(Position::new(1, 10, 9, 1, 13, 12))
                    })
                ],
                position: Some(Position::new(1, 1, 0, 1, 13, 12))
            })],
            position: Some(Position::new(1, 1, 0, 1, 13, 12))
        }),
        "should support code (text) as `InlineCode`s in mdast"
    );

    assert_eq!(
        parse_fixture("`  alpha `", &Default::default())?,
        Node::Root(Root {
            children: vec![Node::Paragraph(Paragraph {
                children: vec![Node::InlineCode(InlineCode {
                    value: " alpha".into(),
                    position: Some(Position::new(1, 1, 0, 1, 11, 10)),
                    lang: None,
                }),],
                position: Some(Position::new(1, 1, 0, 1, 11, 10))
            })],
            position: Some(Position::new(1, 1, 0, 1, 11, 10))
        }),
        "should strip one space from each side of `InlineCode` if the value starts and ends with space"
    );

    assert_eq!(
        parse_fixture("`   `", &Default::default())?,
        Node::Root(Root {
            children: vec![Node::Paragraph(Paragraph {
                children: vec![Node::InlineCode(InlineCode {
                    value: "   ".into(),
                    position: Some(Position::new(1, 1, 0, 1, 6, 5)),
                    lang: None,
                }),],
                position: Some(Position::new(1, 1, 0, 1, 6, 5))
            })],
            position: Some(Position::new(1, 1, 0, 1, 6, 5))
        }),
        "should not strip any whitespace if `InlineCode` is all whitespace"
    );

    Ok(())
}

#[test]
fn parses_inline_code_info_and_removes_its_prefix() {
    let options = Options {
        parse: ParseOptions {
            inline_code_info: true,
            ..ParseOptions::default()
        },
        ..Options::default()
    };
    assert_eq!(
        to_html_with_options("`plain code`", &options),
        "<p><code>plain code</code></p>"
    );

    for (source, expected_prefix) in [("rust:`code`", ""), ("before rust:`code`", "before ")] {
        let tree = base_markdown::Document::parse(source, &options.parse).unwrap();
        let paragraph = tree.root().first_child().unwrap();
        let children: Vec<_> = paragraph.children().collect();
        let code = *children.last().unwrap();
        let base_markdown::stream::EventKind::Code {
            value,
            language: Some(language),
        } = code.kind()
        else {
            panic!("expected rich inline code");
        };
        assert_eq!(value.resolve(source).unwrap(), "code");
        assert_eq!(language.resolve(source).unwrap(), "rust");
        let resolution = tree.resolve();
        assert_eq!(
            resolution.at(paragraph).unwrap().text_content(),
            format!("{expected_prefix}code")
        );
    }
}

#[test]
fn code_spans_drop_the_padding_of_continuation_lines() {
    // CommonMark strips each paragraph line's leading spaces and tabs before inline parsing, so a
    // line ending in a code span is one space, without the next line's padding (#402). The HTML
    // is cmark-gfm's, but for line endings at its end, and for a lazy line, whose padding
    // cmark-gfm keeps, a listed difference.
    for (source, expected) in [
        ("`a\n b`", "<p><code>a b</code></p>"),
        ("`a\n   b`", "<p><code>a b</code></p>"),
        ("`a\n\t b`", "<p><code>a b</code></p>"),
        ("`a\r\n  b`", "<p><code>a b</code></p>"),
        ("`a \n b`", "<p><code>a  b</code></p>"),
        ("x `\\\n b`", "<p>x <code>\\ b</code></p>"),
        (
            "> `a\n>   b`",
            "<blockquote>\n<p><code>a b</code></p>\n</blockquote>",
        ),
        ("- `a\n     b`", "<ul>\n<li><code>a b</code></li>\n</ul>"),
        ("`a\n b\n  c`", "<p><code>a b c</code></p>"),
        ("`` a\n ``", "<p><code>a</code></p>"),
        // A span after an unclosed run, which cmark-gfm reads as text, a listed difference.
        ("`` `x` `y`", "<p>`` <code>x</code> <code>y</code></p>"),
        // Lazy lines, which cmark-gfm keeps the padding of.
        (
            "> `a\n   b`",
            "<blockquote>\n<p><code>a b</code></p>\n</blockquote>",
        ),
        ("- `a\n b`", "<ul>\n<li><code>a b</code></li>\n</ul>"),
    ] {
        for options in [Options::gfm(), Options::commonmark()] {
            let html = to_html_with_options(source, &options);
            assert_eq!(html.trim_end(), expected, "{source:?}");
            let document = Document::parse(source, &options.parse).unwrap();
            let markdown = to_markdown(&document).unwrap();
            assert_eq!(
                to_html_with_options(&markdown, &options).trim_end(),
                expected,
                "{source:?} reads back from {markdown:?}"
            );
        }
    }
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn code_spans_across_padded_lines_are_linear() {
    for unit in ["`a\n   b` ", "x\n \t `", "> `a\n   b`\n"] {
        assert_linear(unit, 1 << 9, |size| {
            let source = unit.repeat(size) + "`\n";
            timed(|| {
                let document = Document::parse(source.as_str(), &ParseOptions::gfm()).unwrap();
                to_markdown(&document).unwrap();
            })
        });
    }
}
