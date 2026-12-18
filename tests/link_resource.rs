// Released under the MIT License.
// Copyright, 2022, by Bernhard Berger.
// Copyright, 2022-2024, by Titus Wormer.
// Copyright, 2023, by Fedor Sheremetyev.
// Copyright, 2026, by Samuel Williams.

mod support;
use base_markdown::{message, to_html, to_html_with_options, CompileOptions, Options};
use pretty_assertions::assert_eq;
use support::fixture::parse_fixture;
use support::fixture::Position;
use support::fixture::{Image, Link, Node, Paragraph, Root, Text};

#[test]
fn destination_boundaries_preserve_escapes_controls_and_unicode() {
    // Place significant bytes on either side of each vector and tail boundary.
    for length in 0..65 {
        let prefix = "a".repeat(length);
        for (suffix, encoded) in [
            ("z", "z"),
            ("(z)", "(z)"),
            ("\\(z\\)", "(z)"),
            ("\\q", "%5Cq"),
            ("\0", "%EF%BF%BD"),
            ("é", "%C3%A9"),
            ("🦀", "%F0%9F%A6%80"),
        ] {
            assert_eq!(
                to_html(&format!("[x]({prefix}{suffix})")),
                format!("<p><a href=\"{prefix}{encoded}\">x</a></p>"),
                "length {length}, suffix {suffix:?}"
            );
        }
        assert_eq!(
            to_html(&format!("[x]({prefix}z \"title\")")),
            format!("<p><a href=\"{prefix}z\" title=\"title\">x</a></p>")
        );
        for control in (1_u8..=32).chain(core::iter::once(127)) {
            let source = format!("[x](a{prefix}{}z)", char::from(control));
            assert!(
                !to_html(&source).contains("<a "),
                "length {}, control {}",
                length,
                control
            );
        }
        for suffix in ["z", "(z", "z\\"] {
            let source = format!("[x]({prefix}{suffix}");
            assert!(!to_html(&source).contains("<a "));
        }
    }
}

#[test]
fn link_resource() -> Result<(), message::Message> {
    let danger = Options {
        compile: CompileOptions {
            allow_dangerous_html: true,
            allow_dangerous_protocol: true,
            ..Default::default()
        },
        ..Default::default()
    };

    assert_eq!(
        to_html("[link](/uri \"title\")"),
        "<p><a href=\"/uri\" title=\"title\">link</a></p>",
        "should support links"
    );

    assert_eq!(
        to_html("[link](/uri)"),
        "<p><a href=\"/uri\">link</a></p>",
        "should support links w/o title"
    );

    assert_eq!(
        to_html("[link]()"),
        "<p><a href=\"\">link</a></p>",
        "should support links w/o destination"
    );

    assert_eq!(
        to_html("[link](<>)"),
        "<p><a href=\"\">link</a></p>",
        "should support links w/ empty enclosed destination"
    );

    assert_eq!(
        to_html("[link](/my uri)"),
        "<p>[link](/my uri)</p>",
        "should not support links w/ spaces in destination"
    );

    assert_eq!(
        to_html("[link](</my uri>)"),
        "<p><a href=\"/my%20uri\">link</a></p>",
        "should support links w/ spaces in enclosed destination"
    );

    assert_eq!(
        to_html("[link](foo\nbar)"),
        "<p>[link](foo\nbar)</p>",
        "should not support links w/ line endings in destination"
    );

    assert_eq!(
        to_html_with_options("[link](<foo\nbar>)", &danger),
        "<p>[link](<foo\nbar>)</p>",
        "should not support links w/ line endings in enclosed destination"
    );

    assert_eq!(
        to_html("[a](<b)c>)"),
        "<p><a href=\"b)c\">a</a></p>",
        "should support links w/ closing parens in destination"
    );

    assert_eq!(
        to_html("[link](<foo\\>)"),
        "<p>[link](&lt;foo&gt;)</p>",
        "should not support links w/ enclosed destinations w/o end"
    );

    assert_eq!(
        to_html_with_options("[a](<b)c\n[a](<b)c>\n[a](<b>c)", &danger),
        "<p>[a](&lt;b)c\n[a](&lt;b)c&gt;\n[a](<b>c)</p>",
        "should not support links w/ unmatched enclosed destinations"
    );

    assert_eq!(
        to_html("[link](\\(foo\\))"),
        "<p><a href=\"(foo)\">link</a></p>",
        "should support links w/ destinations w/ escaped parens"
    );

    assert_eq!(
        to_html("[link](foo(and(bar)))"),
        "<p><a href=\"foo(and(bar))\">link</a></p>",
        "should support links w/ destinations w/ balanced parens"
    );

    assert_eq!(
        to_html("[link](foo\\(and\\(bar\\))"),
        "<p><a href=\"foo(and(bar)\">link</a></p>",
        "should support links w/ destinations w/ escaped parens"
    );

    assert_eq!(
        to_html("[link](<foo(and(bar)>)"),
        "<p><a href=\"foo(and(bar)\">link</a></p>",
        "should support links w/ enclosed destinations w/ parens"
    );

    assert_eq!(
        to_html_with_options("[link](foo\\)\\:)", &danger),
        "<p><a href=\"foo):\">link</a></p>",
        "should support links w/ escapes in destinations"
    );

    assert_eq!(
        to_html("[link](#fragment)"),
        "<p><a href=\"#fragment\">link</a></p>",
        "should support links w/ destinations to fragments"
    );

    assert_eq!(
        to_html("[link](http://example.com#fragment)"),
        "<p><a href=\"http://example.com#fragment\">link</a></p>",
        "should support links w/ destinations to URLs w/ fragments"
    );

    assert_eq!(
        to_html("[link](http://example.com?foo=3#frag)"),
        "<p><a href=\"http://example.com?foo=3#frag\">link</a></p>",
        "should support links w/ destinations to URLs w/ search and fragments"
    );

    assert_eq!(
        to_html("[link](foo\\bar)"),
        "<p><a href=\"foo%5Cbar\">link</a></p>",
        "should not support non-punctuation character escapes in links"
    );

    assert_eq!(
        to_html("[link](foo%20b&auml;)"),
        "<p><a href=\"foo%20b%C3%A4\">link</a></p>",
        "should support character references in links"
    );

    assert_eq!(
        to_html("[link](\"title\")"),
        "<p><a href=\"%22title%22\">link</a></p>",
        "should not support links w/ only a title"
    );

    assert_eq!(
        to_html("[link](/url \"title\")"),
        "<p><a href=\"/url\" title=\"title\">link</a></p>",
        "should support titles w/ double quotes"
    );

    assert_eq!(
        to_html("[link](/url 'title')"),
        "<p><a href=\"/url\" title=\"title\">link</a></p>",
        "should support titles w/ single quotes"
    );

    assert_eq!(
        to_html("[link](/url (title))"),
        "<p><a href=\"/url\" title=\"title\">link</a></p>",
        "should support titles w/ parens"
    );

    assert_eq!(
        to_html("[link](/url \"title \\\"&quot;\")"),
        "<p><a href=\"/url\" title=\"title &quot;&quot;\">link</a></p>",
        "should support character references and escapes in titles"
    );

    assert_eq!(
        to_html("[link](/url \"title\")"),
        "<p><a href=\"/url%C2%A0%22title%22\">link</a></p>",
        "should not support unicode whitespace between destination and title"
    );

    assert_eq!(
        to_html("[link](/url \"title \"and\" title\")"),
        "<p>[link](/url &quot;title &quot;and&quot; title&quot;)</p>",
        "should not support nested balanced quotes in title"
    );

    assert_eq!(
        to_html("[link](/url 'title \"and\" title')"),
        "<p><a href=\"/url\" title=\"title &quot;and&quot; title\">link</a></p>",
        "should support the other quotes in titles"
    );

    assert_eq!(
        to_html("[link](   /uri\n  \"title\"  )"),
        "<p><a href=\"/uri\" title=\"title\">link</a></p>",
        "should support whitespace around destination and title (1)"
    );

    assert_eq!(
        to_html("[link](\t\n/uri \"title\")"),
        "<p><a href=\"/uri\" title=\"title\">link</a></p>",
        "should support whitespace around destination and title (2)"
    );

    assert_eq!(
        to_html("[link](/uri  \"title\"\t\n)"),
        "<p><a href=\"/uri\" title=\"title\">link</a></p>",
        "should support whitespace around destination and title (3)"
    );

    assert_eq!(
        to_html("[link] (/uri)"),
        "<p>[link] (/uri)</p>",
        "should not support whitespace between label and resource"
    );

    assert_eq!(
        to_html("[link [foo [bar]]](/uri)"),
        "<p><a href=\"/uri\">link [foo [bar]]</a></p>",
        "should support balanced brackets"
    );

    assert_eq!(
        to_html("[link] bar](/uri)"),
        "<p>[link] bar](/uri)</p>",
        "should not support unbalanced brackets (1)"
    );

    assert_eq!(
        to_html("[link [bar](/uri)"),
        "<p>[link <a href=\"/uri\">bar</a></p>",
        "should not support unbalanced brackets (2)"
    );

    assert_eq!(
        to_html("[link \\[bar](/uri)"),
        "<p><a href=\"/uri\">link [bar</a></p>",
        "should support characer escapes"
    );

    assert_eq!(
        to_html("[link *foo **bar** `#`*](/uri)"),
        "<p><a href=\"/uri\">link <em>foo <strong>bar</strong> <code>#</code></em></a></p>",
        "should support content"
    );

    assert_eq!(
        to_html("[![moon](moon.jpg)](/uri)"),
        "<p><a href=\"/uri\"><img src=\"moon.jpg\" alt=\"moon\" /></a></p>",
        "should support an image as content"
    );

    assert_eq!(
        to_html("[foo [bar](/uri)](/uri)"),
        "<p>[foo <a href=\"/uri\">bar</a>](/uri)</p>",
        "should not support links in links (1)"
    );

    assert_eq!(
        to_html("[foo *[bar [baz](/uri)](/uri)*](/uri)"),
        "<p>[foo <em>[bar <a href=\"/uri\">baz</a>](/uri)</em>](/uri)</p>",
        "should not support links in links (2)"
    );

    assert_eq!(
        to_html("![[[foo](uri1)](uri2)](uri3)"),
        "<p><img src=\"uri3\" alt=\"[foo](uri2)\" /></p>",
        "should not support links in links (3)"
    );

    assert_eq!(
        to_html("*[foo*](/uri)"),
        "<p>*<a href=\"/uri\">foo*</a></p>",
        "should prefer links over emphasis (1)"
    );

    assert_eq!(
        to_html("[foo *bar](baz*)"),
        "<p><a href=\"baz*\">foo *bar</a></p>",
        "should prefer links over emphasis (2)"
    );

    assert_eq!(
        to_html_with_options("[foo <bar attr=\"](baz)\">", &danger),
        "<p>[foo <bar attr=\"](baz)\"></p>",
        "should prefer HTML over links"
    );

    assert_eq!(
        to_html("[foo`](/uri)`"),
        "<p>[foo<code>](/uri)</code></p>",
        "should prefer code over links"
    );

    assert_eq!(
        to_html("[foo<http://example.com/?search=](uri)>"),
        "<p>[foo<a href=\"http://example.com/?search=%5D(uri)\">http://example.com/?search=](uri)</a></p>",
        "should prefer autolinks over links"
    );

    assert_eq!(
        to_html("[foo<http://example.com/?search=](uri)>"),
        "<p>[foo<a href=\"http://example.com/?search=%5D(uri)\">http://example.com/?search=](uri)</a></p>",
        "should prefer autolinks over links"
    );

    // Extra
    assert_eq!(
        to_html("[]()"),
        "<p><a href=\"\"></a></p>",
        "should support an empty link"
    );

    // See: <https://github.com/commonmark/commonmark.js/issues/192>
    assert_eq!(
        to_html("[](<> \"\")"),
        "<p><a href=\"\"></a></p>",
        "should ignore an empty title"
    );

    assert_eq!(
        to_html_with_options("[a](<b>\"c\")", &danger),
        "<p>[a](<b>&quot;c&quot;)</p>",
        "should require whitespace between enclosed destination and title"
    );

    assert_eq!(
        to_html("[](<"),
        "<p>[](&lt;</p>",
        "should not support an unclosed enclosed destination"
    );

    assert_eq!(
        to_html("[]("),
        "<p>[](</p>",
        "should not support an unclosed destination"
    );

    assert_eq!(
        to_html("[](\\<)"),
        "<p><a href=\"%3C\"></a></p>",
        "should support unenclosed link destination starting w/ escapes"
    );

    assert_eq!(
        to_html("[](<\\<>)"),
        "<p><a href=\"%3C\"></a></p>",
        "should support enclosed link destination starting w/ escapes"
    );

    assert_eq!(
        to_html("[](\\"),
        "<p>[](\\</p>",
        "should not support unenclosed link destination starting w/ an incorrect escape"
    );

    assert_eq!(
        to_html("[](<\\"),
        "<p>[](&lt;\\</p>",
        "should not support enclosed link destination starting w/ an incorrect escape"
    );

    assert_eq!(
        to_html("[](a \""),
        "<p>[](a &quot;</p>",
        "should not support an eof in a link title (1)"
    );

    assert_eq!(
        to_html("[](a '"),
        "<p>[](a '</p>",
        "should not support an eof in a link title (2)"
    );

    assert_eq!(
        to_html("[](a ("),
        "<p>[](a (</p>",
        "should not support an eof in a link title (3)"
    );

    assert_eq!(
        to_html("[](a \"\\"),
        "<p>[](a &quot;\\</p>",
        "should not support an eof in a link title escape (1)"
    );

    assert_eq!(
        to_html("[](a '\\"),
        "<p>[](a '\\</p>",
        "should not support an eof in a link title escape (2)"
    );

    assert_eq!(
        to_html("[](a (\\"),
        "<p>[](a (\\</p>",
        "should not support an eof in a link title escape (3)"
    );

    assert_eq!(
        to_html("[](a \"\\\"\")"),
        "<p><a href=\"a\" title=\"&quot;\"></a></p>",
        "should support a character escape to start a link title (1)"
    );

    assert_eq!(
        to_html("[](a '\\'')"),
        "<p><a href=\"a\" title=\"\'\"></a></p>",
        "should support a character escape to start a link title (2)"
    );

    assert_eq!(
        to_html("[](a (\\)))"),
        "<p><a href=\"a\" title=\")\"></a></p>",
        "should support a character escape to start a link title (3)"
    );

    assert_eq!(
        to_html("[&amp;&copy;&](example.com/&amp;&copy;& \"&amp;&copy;&\")"),
        "<p><a href=\"example.com/&amp;%C2%A9&amp;\" title=\"&amp;©&amp;\">&amp;©&amp;</a></p>",
        "should support character references in links"
    );

    assert_eq!(
        to_html("[a](1())"),
        "<p><a href=\"1()\">a</a></p>",
        "should support 1 set of parens"
    );

    assert_eq!(
        to_html("[a](1(2()))"),
        "<p><a href=\"1(2())\">a</a></p>",
        "should support 2 sets of parens"
    );

    assert_eq!(
        to_html(
            "[a](1(2(3(4(5(6(7(8(9(10(11(12(13(14(15(16(17(18(19(20(21(22(23(24(25(26(27(28(29(30(31(32()))))))))))))))))))))))))))))))))"),
        "<p><a href=\"1(2(3(4(5(6(7(8(9(10(11(12(13(14(15(16(17(18(19(20(21(22(23(24(25(26(27(28(29(30(31(32())))))))))))))))))))))))))))))))\">a</a></p>",
        "should support 32 sets of parens"
    );

    assert_eq!(
        to_html(
            "[a](1(2(3(4(5(6(7(8(9(10(11(12(13(14(15(16(17(18(19(20(21(22(23(24(25(26(27(28(29(30(31(32(33())))))))))))))))))))))))))))))))))"),
        "<p>[a](1(2(3(4(5(6(7(8(9(10(11(12(13(14(15(16(17(18(19(20(21(22(23(24(25(26(27(28(29(30(31(32(33())))))))))))))))))))))))))))))))))</p>",
        "should not support 33 or more sets of parens"
    );

    assert_eq!(
        to_html("[a](b \"\n c\")"),
        "<p><a href=\"b\" title=\"\nc\">a</a></p>",
        "should support an eol at the start of a title"
    );

    assert_eq!(
        to_html("[a](b( \"c\")"),
        "<p>[a](b( &quot;c&quot;)</p>",
        "should not support whitespace when unbalanced in a raw destination"
    );

    assert_eq!(
        to_html("[a](\0)"),
        "<p><a href=\"%EF%BF%BD\">a</a></p>",
        "should support a single NUL character as a link resource"
    );

    assert_eq!(
        parse_fixture(
            "a [alpha]() b [bravo](charlie 'delta') c.",
            &Default::default()
        )?,
        Node::Root(Root {
            children: vec![Node::Paragraph(Paragraph {
                children: vec![
                    Node::Text(Text {
                        value: "a ".into(),
                        position: Some(Position::new(1, 1, 0, 1, 3, 2))
                    }),
                    Node::Link(Link {
                        url: String::new(),
                        title: None,
                        children: vec![Node::Text(Text {
                            value: "alpha".into(),
                            position: Some(Position::new(1, 4, 3, 1, 9, 8))
                        }),],
                        position: Some(Position::new(1, 3, 2, 1, 12, 11))
                    }),
                    Node::Text(Text {
                        value: " b ".into(),
                        position: Some(Position::new(1, 12, 11, 1, 15, 14))
                    }),
                    Node::Link(Link {
                        url: "charlie".into(),
                        title: Some("delta".into()),
                        children: vec![Node::Text(Text {
                            value: "bravo".into(),
                            position: Some(Position::new(1, 16, 15, 1, 21, 20))
                        }),],
                        position: Some(Position::new(1, 15, 14, 1, 39, 38))
                    }),
                    Node::Text(Text {
                        value: " c.".into(),
                        position: Some(Position::new(1, 39, 38, 1, 42, 41))
                    })
                ],
                position: Some(Position::new(1, 1, 0, 1, 42, 41))
            })],
            position: Some(Position::new(1, 1, 0, 1, 42, 41))
        }),
        "should support link (resource) as `Link`s in mdast"
    );

    assert_eq!(
        parse_fixture("[![name](image)](url)", &Default::default())?,
        Node::Root(Root {
            children: vec![Node::Paragraph(Paragraph {
                children: vec![Node::Link(Link {
                    children: vec![Node::Image(Image {
                        alt: "name".into(),
                        url: "image".into(),
                        title: None,
                        position: Some(Position::new(1, 2, 1, 1, 16, 15)),
                    }),],
                    url: "url".into(),
                    title: None,
                    position: Some(Position::new(1, 1, 0, 1, 22, 21)),
                }),],
                position: Some(Position::new(1, 1, 0, 1, 22, 21)),
            }),],
            position: Some(Position::new(1, 1, 0, 1, 22, 21))
        }),
        "should support nested links in mdast"
    );

    Ok(())
}

#[test]
fn titles_in_parentheses_end_at_the_first_unescaped_close() {
    // A title in parentheses ends at the first `)` after it that no backslash escapes, which is
    // found once for the titles that start before it (#431). The HTML is cmark-gfm's.
    for (source, expected) in [
        (
            "[a](u (b\\) c))",
            "<p><a href=\"u\" title=\"b) c\">a</a></p>",
        ),
        ("[a](u (b\\\\) c)", "<p>[a](u (b\\) c)</p>"),
        // The second title starts before the `)` that ends the first, which ended no link, and
        // ends there too, so ends none either.
        ("[a](u (b [c](v (d)x)", "<p>[a](u (b [c](v (d)x)</p>"),
        (
            "[a](u (b [c](v (d)x) [e](w (f))",
            "<p>[a](u (b [c](v (d)x) <a href=\"w\" title=\"f\">e</a></p>",
        ),
        ("[a](u (b) [c](v (d)x)", "<p>[a](u (b) [c](v (d)x)</p>"),
    ] {
        assert_eq!(to_html(source), expected, "{source:?}");
    }
}

#[test]
fn an_unescaped_open_parenthesis_makes_no_title() {
    // A title in parentheses holds `(` or `)` only escaped, as the CommonMark spec has it, so an
    // unescaped `(` before its `)` makes it no title, and the link none, as a definition reads it
    // (#436). The HTML is cmark-gfm's, but for `<u>`, raw HTML, which cmark-gfm omits by default
    // and this escapes.
    for (source, expected) in [
        ("[a](u (b(c)))", "<p>[a](u (b(c)))</p>"),
        ("[a](u (b(c))", "<p>[a](u (b(c))</p>"),
        ("[a](u (()))", "<p>[a](u (()))</p>"),
        ("[a](u\n(b(c)))", "<p>[a](u\n(b(c)))</p>"),
        ("[a](<u> (b(c))", "<p>[a](&lt;u&gt; (b(c))</p>"),
        ("![a](u (b(c)))", "<p>![a](u (b(c)))</p>"),
        ("[a]\n\n[a]: u (b(c))", "<p>[a]</p>\n<p>[a]: u (b(c))</p>"),
        // Escaped, either parenthesis is the title's.
        (
            "[a](u (b\\(c\\)))",
            "<p><a href=\"u\" title=\"b(c)\">a</a></p>",
        ),
        ("[a](u (b) )", "<p><a href=\"u\" title=\"b\">a</a></p>"),
        // A quoted title holds parentheses as they are.
        ("[a](u \"b(c\")", "<p><a href=\"u\" title=\"b(c\">a</a></p>"),
        // A backslash escaped by the one before it escapes nothing, so the `(` after it ends the
        // title, as in a definition, where GitHub reads the title `\(`, and so does a `)` or a
        // quote, where GitHub reads `b\)c` and `b\"c`; and a `)` after it closes the title, where
        // GitHub reads text but for a definition, as cmark does (a listed difference).
        ("[a](u (\\\\))", "<p><a href=\"u\" title=\"\\\">a</a></p>"),
        ("[a](u (b\\\\))", "<p><a href=\"u\" title=\"b\\\">a</a></p>"),
        (
            "[x]\n\n[x]: u (\\\\)",
            "<p><a href=\"u\" title=\"\\\">x</a></p>\n",
        ),
        ("[a](u (b\\\\)c))", "<p>[a](u (b\\)c))</p>"),
        (
            "[a](u \"b\\\\\"c\")",
            "<p>[a](u &quot;b\\&quot;c&quot;)</p>",
        ),
        ("[a](u (\\\\())", "<p>[a](u (\\())</p>"),
        ("[a]\n\n[a]: u (\\\\()", "<p>[a]</p>\n<p>[a]: u (\\()</p>"),
    ] {
        assert_eq!(to_html(source), expected, "{source:?}");
    }
}

#[test]
fn titles_holding_parentheses_round_trip() {
    use base_markdown::markdown::to_markdown;
    use base_markdown::{Document, MarkdownOptions, ParseOptions};
    // The writer writes a title in quotes, so one holding parentheses, escaped in the source,
    // reads back as itself (#436).
    for (source, written) in [
        ("[a](u (b\\(c\\)))", "[a](u \"b(c)\")\n"),
        ("[a](u (\\(\\(\\())", "[a](u \"(((\")\n"),
        ("[a](u (b\\)c))", "[a](u \"b)c\")\n"),
        (
            "![a](u (\\())\n\n[b]: v (\\))",
            "![a](u \"(\")\n\n[b]: v \")\"\n",
        ),
    ] {
        let mut document = Document::parse(source, &ParseOptions::gfm()).unwrap();
        document.normalize();
        assert_eq!(to_markdown(&document).unwrap(), written, "{source:?}");
        assert!(
            matches!(
                support::round_trip::round_trip(document, &MarkdownOptions::default(), false),
                support::round_trip::Outcome::Pass
            ),
            "{:?} reads back as itself",
            source
        );
    }
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn unclosed_titles_in_parentheses_are_linear() {
    use support::linear::{assert_linear, timed};
    // Each link's title in parentheses looked for its `)` to the end of the paragraph, so
    // paragraphs of unclosed titles, or of titles that one `)` at the end closes, were quadratic
    // (#431).
    for (unit, tail) in [
        ("[a](u (", ""),
        ("[a](u (", ")"),
        ("[a](<u> (", ""),
        ("[a](u\n(", ""),
        ("[^n](u (", "\n\n[^n]: note\n"),
        // Each title stops at the next `(` (#436).
        ("[a](u (b(", ""),
        ("[a](u (b(", ")"),
        // A quoted title ends at the next quote of its kind, which a later title opens.
        ("[a](u \"", ""),
        ("[a](u '", ""),
    ] {
        assert_linear(unit, 1 << 10, |size| {
            let source = unit.repeat(size) + tail;
            timed(|| {
                to_html_with_options(&source, &Options::gfm());
            })
        });
    }
}
