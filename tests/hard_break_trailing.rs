// Released under the MIT License.
// Copyright, 2022, by Bernhard Berger.
// Copyright, 2022-2024, by Titus Wormer.
// Copyright, 2026, by Samuel Williams.

mod support;
use base_markdown::markdown::to_markdown;
use base_markdown::{message, to_html, to_html_with_options, Document, Options, ParseOptions};
use pretty_assertions::assert_eq;
use support::fixture::parse_fixture;
use support::fixture::Position;
use support::fixture::{Break, Node, Paragraph, Root, Text};
use support::linear::{assert_linear, timed};

#[test]
fn hard_break_trailing() -> Result<(), message::Message> {
    assert_eq!(
        to_html("foo  \nbaz"),
        "<p>foo<br />\nbaz</p>",
        "should support two trailing spaces to form a hard break"
    );

    assert_eq!(
        to_html("foo       \nbaz"),
        "<p>foo<br />\nbaz</p>",
        "should support multiple trailing spaces"
    );

    assert_eq!(
        to_html("foo  \n     bar"),
        "<p>foo<br />\nbar</p>",
        "should support leading spaces after a trailing hard break"
    );

    assert_eq!(
        to_html("*foo  \nbar*"),
        "<p><em>foo<br />\nbar</em></p>",
        "should support trailing hard breaks in emphasis"
    );

    assert_eq!(
        to_html("`code  \ntext`"),
        "<p><code>code   text</code></p>",
        "should not support trailing hard breaks in code"
    );

    assert_eq!(
        to_html("foo  "),
        "<p>foo</p>",
        "should not support trailing hard breaks at the end of a paragraph"
    );

    assert_eq!(
        to_html("### foo  "),
        "<h3>foo</h3>",
        "should not support trailing hard breaks at the end of a heading"
    );

    assert_eq!(
        to_html("aaa  \t\nbb"),
        "<p>aaa\nbb</p>",
        "should support a mixed line suffix (1)"
    );

    assert_eq!(
        to_html("aaa\t  \nbb"),
        "<p>aaa<br />\nbb</p>",
        "should support a mixed line suffix (2), a hard break as two spaces end it, after a tab too, as CommonMark says (#401)"
    );

    assert_eq!(
        to_html("aaa  \t  \nbb"),
        "<p>aaa<br />\nbb</p>",
        "should support a mixed line suffix (3), a hard break as two spaces end it, after a tab too, as CommonMark says (#401)"
    );

    assert_eq!(
        to_html("aaa\0  \nbb"),
        "<p>aaa�<br />\nbb</p>",
        "should support a hard break after a replacement character"
    );

    assert_eq!(
        to_html("aaa\0\t\nbb"),
        "<p>aaa�\nbb</p>",
        "should support a line suffix after a replacement character"
    );

    assert_eq!(
        to_html("*a*  \nbb"),
        "<p><em>a</em><br />\nbb</p>",
        "should support a hard break after a span"
    );

    assert_eq!(
        to_html("*a*\t\nbb"),
        "<p><em>a</em>\nbb</p>",
        "should support a line suffix after a span"
    );

    assert_eq!(
        to_html("*a*  \t\nbb"),
        "<p><em>a</em>\nbb</p>",
        "should support a mixed line suffix after a span (1)"
    );

    assert_eq!(
        to_html("*a*\t  \nbb"),
        "<p><em>a</em><br />\nbb</p>",
        "should support a mixed line suffix after a span (2), a hard break as two spaces end it, after a tab too, as CommonMark says (#401)"
    );

    assert_eq!(
        to_html("*a*  \t  \nbb"),
        "<p><em>a</em><br />\nbb</p>",
        "should support a mixed line suffix after a span (3), a hard break as two spaces end it, after a tab too, as CommonMark says (#401)"
    );

    assert_eq!(
        parse_fixture("a  \nb.", &Default::default())?,
        Node::Root(Root {
            children: vec![Node::Paragraph(Paragraph {
                children: vec![
                    Node::Text(Text {
                        value: "a".into(),
                        position: Some(Position::new(1, 1, 0, 1, 2, 1))
                    }),
                    Node::Break(Break {
                        position: Some(Position::new(1, 2, 1, 2, 1, 4))
                    }),
                    Node::Text(Text {
                        value: "b.".into(),
                        position: Some(Position::new(2, 1, 4, 2, 3, 6))
                    }),
                ],
                position: Some(Position::new(1, 1, 0, 2, 3, 6))
            })],
            position: Some(Position::new(1, 1, 0, 2, 3, 6))
        }),
        "should support hard break (trailing) as `Break`s in mdast"
    );

    Ok(())
}

#[test]
fn two_spaces_after_a_tab_end_a_line_with_a_hard_break() {
    // A line ending after two spaces or more is a hard break, as CommonMark says, whatever is
    // before the spaces, a tab too, as cmark-gfm reads it (#401). The HTML is cmark-gfm's, but
    // for line endings at its end.
    for (source, expected) in [
        ("b\t  \nc", "<p>b<br />\nc</p>"),
        ("b \t  \nc", "<p>b<br />\nc</p>"),
        ("b\t   \nc", "<p>b<br />\nc</p>"),
        ("b\t  \r\nc", "<p>b<br />\nc</p>"),
        ("*b\t  \nc*", "<p><em>b<br />\nc</em></p>"),
        ("[b\t  \nc](u)", "<p><a href=\"u\">b<br />\nc</a></p>"),
        ("- b\t  \n  c", "<ul>\n<li>b<br />\nc</li>\n</ul>"),
        (
            "> b\t  \nc",
            "<blockquote>\n<p>b<br />\nc</p>\n</blockquote>",
        ),
        // A tab last, or one space, is no hard break.
        ("b  \t\nc", "<p>b\nc</p>"),
        ("b\t \nc", "<p>b\nc</p>"),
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
fn hard_breaks_after_tabs_are_linear() {
    for unit in ["a\t  \n", "*a*\t \t  \n", "a \t  \t  \n"] {
        assert_linear(unit, 1 << 9, |size| {
            let source = unit.repeat(size) + "b\n";
            timed(|| {
                let document = Document::parse(source.as_str(), &ParseOptions::gfm()).unwrap();
                to_markdown(&document).unwrap();
            })
        });
    }
}
