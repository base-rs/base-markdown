// Released under the MIT License.
// Copyright, 2022, by Bernhard Berger.
// Copyright, 2022-2024, by Titus Wormer.
// Copyright, 2026, by Samuel Williams.

mod support;
use base_markdown::{
    message, to_html, to_html_with_options, CompileOptions, Options, ParseOptions,
};
use pretty_assertions::assert_eq;
use support::fixture::parse_fixture;
use support::fixture::Position;
use support::fixture::{Definition, LinkReference, Node, Paragraph, ReferenceKind, Root, Text};

#[test]
fn references_share_keys_across_borrowed_and_normalized_definitions() {
    let source = "[key] [SS] [θ] [a b]\n\n[KEY]: /first\n[key]: /second\n[ß]: /sharp\n[ss]: /ignored\n[ϴ]: /theta\n[θ]: /ignored\n[a  b]: /spaces\n[a b]: /ignored\n";
    let expected = "<p><a href=\"/first\">key</a> <a href=\"/sharp\">SS</a> <a href=\"/theta\">θ</a> <a href=\"/spaces\">a b</a></p>\n";
    assert_eq!(to_html(source), expected);
    let options = Options::default();
    let document = base_markdown::Document::parse(source, &options.parse).unwrap();
    let mut output = String::new();
    base_markdown::render_events(source, document.events(), &options.compile, &mut output).unwrap();
    assert_eq!(output, expected);
    assert_eq!(
        document
            .slots()
            .flatten()
            .filter(|node| matches!(
                node.kind,
                base_markdown::stream::EventKind::Definition { .. }
            ))
            .count(),
        8
    );
}

#[test]
fn reference_paragraphs_resolve_emphasis_like_other_compact_inlines() {
    for (label, html) in [("[a]", "<a href=\"/a\">a</a>"), ("[unknown]", "[unknown]")] {
        let source = format!("{label}*a**_\n\n[a]: /a");
        assert_eq!(to_html(&source), format!("<p>{html}<em>a</em>*_</p>\n"));
    }
}

#[test]
fn compact_references_preserve_resolution_and_event_roundtrips() {
    use base_markdown::{render_events, Document, EventParser};
    // Code metadata, on by default, must not change references without language prefixes.
    let options = Options {
        parse: ParseOptions {
            inline_code_info: false,
            ..ParseOptions::default()
        },
        ..Options::default()
    };
    let configured = Options::default();
    let mut sources = vec![
        "[b][z] [a] ![b][z] [x][]\n\n[z]: /z \"title\"\n[a]: /a\n[x]: /x\n[z]: /ignored"
            .to_string(),
        "[SS] [ϴ] [a  b] [a\tb][]\n\n[ẞ]: /ss\n[θ]: /theta\n[a b]: /space".to_string(),
        "[*formatted*][r] [outer [inner]][r] ![outer [inner]][r]\n\n[r]: /r".to_string(),
        "[outer [inner]][r] ![outer [inner]][r]\n\n[r]: /r\n[inner]: /inside".to_string(),
        "[a][missing] [a][ ] [a][[b]] [a][b\n\n[a]: /a".to_string(),
        "[a](broken [a][] [a] \\[a] [x][\\]]\n\n[a]: /a\n[\\]]: /bracket".to_string(),
        "[a][x\\\\y] [x\\\\y]\n\n[x\\\\y]: /slash".to_string(),
        "[a][x\\*y] [x\\*y]\n\n[x\\*y]: /star".to_string(),
        "> [a\n> b] [x][a\n> b]\n\n[a b]: /ab".to_string(),
        "[x][a\r\nb]\n\n[a b]: /ab".to_string(),
        "[a\nb][]\n\n[a b]: /ab".to_string(),
        "[a] ![a]\n\n[a]: /escaped\\*path \"a &amp; b\"".to_string(),
        "[undefined] ![undefined] [a][]\n\n[a]: /a".to_string(),
        "[a] [a] [b] [a]\n\n[b]: /b\n[a]: /first\n[A]: /second".to_string(),
        "[[a]] [outer [unknown]][]\n\n[a]: /a".to_string(),
        "[a][\tlabel\t]\n\n[label]: /label".to_string(),
        "[a][unfinished\n\n[a]: /a".to_string(),
    ];
    for length in [999, 1000, 1001] {
        let label = "x".repeat(length);
        sources.push(format!("[text][{label}]\n\n[{label}]: /length\n[a]: /a"));
    }
    for count in [997, 998, 999] {
        let tabs = "\t".repeat(count);
        for prefix in ["", "!", "> ", "> !", "- ", "- !"] {
            sources.push(format!("{prefix}[text][a{tabs}b]\n\n[a b]: /tabs"));
        }
    }
    for source in sources {
        let expected = to_html_with_options(&source, &configured);
        assert_eq!(to_html(&source), expected, "{source:?}");
        let mut checked = String::new();
        render_events(
            &source,
            EventParser::new(&source, &options.parse),
            &options.compile,
            &mut checked,
        )
        .unwrap();
        assert_eq!(checked, expected, "checked: {source:?}");
        let document = Document::parse(&source, &options.parse).unwrap();
        let mut arena = String::new();
        render_events(&source, document.events(), &options.compile, &mut arena).unwrap();
        assert_eq!(arena, expected, "arena: {source:?}");
    }
}

#[test]
fn shortcut_reference_before_a_bracket_that_starts_no_label() {
    // A `[` after a reference's `]` that starts no label, as it has no `]`, holds a `[` or a blank
    // line or is too long, more than 1,000 bytes, leaves the shortcut reference before it, as in
    // cmark-gfm, comrak and the spec (#299). The HTML is cmark-gfm's.
    let long = format!("[r][{}]", "x".repeat(1001));
    let long_html = format!("<p><a href=\"/r\">r</a>[{}]</p>\n", "x".repeat(1001));
    for (input, html) in [
        ("[r][x", "<p><a href=\"/r\">r</a>[x</p>\n"),
        ("[r][", "<p><a href=\"/r\">r</a>[</p>\n"),
        ("![r][x", "<p><img src=\"/r\" alt=\"r\" />[x</p>\n"),
        ("[r][x[y]", "<p><a href=\"/r\">r</a>[x[y]</p>\n"),
        ("[r][\\\\[x]", "<p><a href=\"/r\">r</a>[\\[x]</p>\n"),
        ("[r][^x", "<p><a href=\"/r\">r</a>[^x</p>\n"),
        (
            "[(**)[r][~(**~",
            "<p>[(<strong>)<a href=\"/r\">r</a>[~(</strong>~</p>\n",
        ),
        (
            "[.>>http://http://[r][c.a.b(__(",
            "<p>[.&gt;&gt;http://http://<a href=\"/r\">r</a>[c.a.b(__(</p>\n",
        ),
        // A label that reads but matches no definition makes no reference.
        ("[r][x]", "<p>[r][x]</p>\n"),
        ("[r][x\ny]", "<p>[r][x\ny]</p>\n"),
        // A bracket in the link text keeps it from being a shortcut label.
        ("[a[r]][x", "<p>[a<a href=\"/r\">r</a>][x</p>\n"),
        // Brackets of only whitespace are read as `[]`, a collapsed reference, as in cmark-gfm.
        ("[r][ ]", "<p><a href=\"/r\">r</a></p>\n"),
        ("[r][  \n ]", "<p><a href=\"/r\">r</a></p>\n"),
        ("[r][\t]", "<p><a href=\"/r\">r</a></p>\n"),
        ("![r][ ]", "<p><img src=\"/r\" alt=\"r\" /></p>\n"),
        ("[x][ ]", "<p>[x][ ]</p>\n"),
        ("[a[r]][ ]", "<p>[a<a href=\"/r\">r</a>][ ]</p>\n"),
        (long.as_str(), long_html.as_str()),
    ] {
        let source = format!("{input}\n\n[r]: /r\n");
        for options in [Options::commonmark(), Options::gfm()] {
            assert_eq!(to_html_with_options(&source, &options), html, "{:?}", input);
        }
        // These read by the definitions, as `ParseOptions::gfm` does.
        let document =
            base_markdown::Document::parse(source.as_str(), &ParseOptions::gfm()).unwrap();
        let markdown = support::fixture::to_markdown(&document).unwrap();
        assert_eq!(
            to_html_with_options(&markdown, &Options::gfm()),
            html,
            "{:?} reads back from {:?}",
            input,
            markdown
        );
    }
}

#[test]
fn link_reference() -> Result<(), message::Message> {
    let danger = Options {
        compile: CompileOptions {
            allow_dangerous_html: true,
            allow_dangerous_protocol: true,
            ..Default::default()
        },
        ..Default::default()
    };

    assert_eq!(
        to_html("[bar]: /url \"title\"\n\n[foo][bar]"),
        "<p><a href=\"/url\" title=\"title\">foo</a></p>",
        "should support link references"
    );

    assert_eq!(
        to_html("[ref]: /uri\n\n[link [foo [bar]]][ref]"),
        "<p><a href=\"/uri\">link [foo [bar]]</a></p>",
        "should support balanced brackets in link references"
    );

    assert_eq!(
        to_html("[ref]: /uri\n\n[link \\[bar][ref]"),
        "<p><a href=\"/uri\">link [bar</a></p>",
        "should support escaped brackets in link references"
    );

    assert_eq!(
        to_html("[ref]: /uri\n\n[link *foo **bar** `#`*][ref]"),
        "<p><a href=\"/uri\">link <em>foo <strong>bar</strong> <code>#</code></em></a></p>",
        "should support content in link references"
    );

    assert_eq!(
        to_html("[ref]: /uri\n\n[![moon](moon.jpg)][ref]"),
        "<p><a href=\"/uri\"><img src=\"moon.jpg\" alt=\"moon\" /></a></p>",
        "should support images in link references"
    );

    assert_eq!(
        to_html("[ref]: /uri\n\n[foo [bar](/uri)][ref]"),
        "<p>[foo <a href=\"/uri\">bar</a>]<a href=\"/uri\">ref</a></p>",
        "should not support links in link references"
    );

    assert_eq!(
        to_html_with_options(
            "[ref]: /uri\n\n[foo *bar [baz][ref]*][ref]",
            &Options::gfm()
        ),
        "<p>[foo <em>bar <a href=\"/uri\">baz</a></em>]<a href=\"/uri\">ref</a></p>",
        "should not support deep links in link references"
    );

    assert_eq!(
        to_html("[ref]: /uri\n\n[foo *bar [baz][ref]*][ref]"),
        "<p><a href=\"/uri\">foo <em>bar [baz][ref]</em></a></p>",
        "should read a reference inside another link's text as text, with unbound references"
    );

    assert_eq!(
        to_html("[ref]: /uri\n\n*[foo*][ref]"),
        "<p>*<a href=\"/uri\">foo*</a></p>",
        "should prefer link references over emphasis (1)"
    );

    assert_eq!(
        to_html("[ref]: /uri\n\n[foo *bar][ref]"),
        "<p><a href=\"/uri\">foo *bar</a></p>",
        "should prefer link references over emphasis (2)"
    );

    assert_eq!(
        to_html_with_options("[ref]: /uri\n\n[foo <bar attr=\"][ref]\">", &danger),
        "<p>[foo <bar attr=\"][ref]\"></p>",
        "should prefer HTML over link references"
    );

    assert_eq!(
        to_html("[ref]: /uri\n\n[foo`][ref]`"),
        "<p>[foo<code>][ref]</code></p>",
        "should prefer code over link references"
    );

    assert_eq!(
        to_html("[ref]: /uri\n\n[foo<http://example.com/?search=][ref]>"),
        "<p>[foo<a href=\"http://example.com/?search=%5D%5Bref%5D\">http://example.com/?search=][ref]</a></p>",
        "should prefer autolinks over link references"
    );

    assert_eq!(
        to_html("[bar]: /url \"title\"\n\n[foo][BaR]"),
        "<p><a href=\"/url\" title=\"title\">foo</a></p>",
        "should match references to definitions case-insensitively"
    );

    assert_eq!(
        to_html("[ТОЛПОЙ]: /url\n\n[Толпой][Толпой] is a Russian word."),
        "<p><a href=\"/url\">Толпой</a> is a Russian word.</p>",
        "should match references to definitions w/ unicode case-folding"
    );

    assert_eq!(
        to_html("[Foo\n  bar]: /url\n\n[Baz][Foo bar]"),
        "<p><a href=\"/url\">Baz</a></p>",
        "should match references to definitions w/ collapsing"
    );

    assert_eq!(
        to_html("[bar]: /url \"title\"\n\n[foo] [bar]"),
        "<p>[foo] <a href=\"/url\" title=\"title\">bar</a></p>",
        "should not support whitespace between label and reference (1)"
    );

    assert_eq!(
        to_html("[bar]: /url \"title\"\n\n[foo]\n[bar]"),
        "<p>[foo]\n<a href=\"/url\" title=\"title\">bar</a></p>",
        "should not support whitespace between label and reference (2)"
    );

    assert_eq!(
        to_html("[foo]: /url1\n\n[foo]: /url2\n\n[bar][foo]"),
        "<p><a href=\"/url1\">bar</a></p>",
        "should prefer earlier definitions"
    );

    assert_eq!(
        to_html("[foo!]: /url\n\n[bar][foo\\!]"),
        "<p>[bar][foo!]</p>",
        "should not match references to definitions w/ escapes"
    );

    assert_eq!(
        to_html("[ref[]: /uri\n\n[foo][ref[]"),
        "<p>[ref[]: /uri</p>\n<p>[foo][ref[]</p>",
        "should not support references w/ brackets (1)"
    );

    assert_eq!(
        to_html("[ref[bar]]: /uri\n\n[foo][ref[bar]]"),
        "<p>[ref[bar]]: /uri</p>\n<p>[foo][ref[bar]]</p>",
        "should not support references w/ brackets (2)"
    );

    assert_eq!(
        to_html("[[[foo]]]: /url\n\n[[[foo]]]"),
        "<p>[[[foo]]]: /url</p>\n<p>[[[foo]]]</p>",
        "should not support references w/ brackets (3)"
    );

    assert_eq!(
        to_html("[ref\\[]: /uri\n\n[foo][ref\\[]"),
        "<p><a href=\"/uri\">foo</a></p>",
        "should match references to definitions w/ matching escapes"
    );

    assert_eq!(
        to_html("[bar\\\\]: /uri\n\n[bar\\\\]"),
        "<p><a href=\"/uri\">bar\\</a></p>",
        "should support escapes"
    );

    assert_eq!(
        to_html("[]: /uri\n\n[]"),
        "<p>[]: /uri</p>\n<p>[]</p>",
        "should not support empty references"
    );

    assert_eq!(
        to_html("[\n ]: /uri\n\n[\n ]"),
        "<p>[\n]: /uri</p>\n<p>[\n]</p>",
        "should not support blank references"
    );

    assert_eq!(
        to_html("[foo]: /url \"title\"\n\n[foo][]"),
        "<p><a href=\"/url\" title=\"title\">foo</a></p>",
        "should support collaped references"
    );

    assert_eq!(
        to_html("[*foo* bar]: /url \"title\"\n\n[*foo* bar][]"),
        "<p><a href=\"/url\" title=\"title\"><em>foo</em> bar</a></p>",
        "should support content in collaped references"
    );

    assert_eq!(
        to_html("[foo]: /url \"title\"\n\n[Foo][]"),
        "<p><a href=\"/url\" title=\"title\">Foo</a></p>",
        "should match references to definitions case-insensitively"
    );

    assert_eq!(
        to_html("[foo]: /url \"title\"\n\n[foo] \n[]"),
        "<p><a href=\"/url\" title=\"title\">foo</a>\n[]</p>",
        "should not support whitespace between label and collaped reference"
    );

    assert_eq!(
        to_html("[foo]: /url \"title\"\n\n[foo]"),
        "<p><a href=\"/url\" title=\"title\">foo</a></p>",
        "should support shortcut references"
    );

    assert_eq!(
        to_html("[*foo* bar]: /url \"title\"\n\n[*foo* bar]"),
        "<p><a href=\"/url\" title=\"title\"><em>foo</em> bar</a></p>",
        "should support content in shortcut references (1)"
    );

    assert_eq!(
        to_html("[*foo* bar]: /url \"title\"\n\n[[*foo* bar]]"),
        "<p>[<a href=\"/url\" title=\"title\"><em>foo</em> bar</a>]</p>",
        "should support content in shortcut references (2)"
    );

    assert_eq!(
        to_html("[foo]: /url\n\n[[bar [foo]"),
        "<p>[[bar <a href=\"/url\">foo</a></p>",
        "should support content in shortcut references (3)"
    );

    assert_eq!(
        to_html("[foo]: /url \"title\"\n\n[Foo]"),
        "<p><a href=\"/url\" title=\"title\">Foo</a></p>",
        "should match shortcut references to definitions case-insensitively"
    );

    assert_eq!(
        to_html("[foo]: /url\n\n[foo] bar"),
        "<p><a href=\"/url\">foo</a> bar</p>",
        "should support whitespace after a shortcut reference"
    );

    assert_eq!(
        to_html("[foo]: /url \"title\"\n\n\\[foo]"),
        "<p>[foo]</p>",
        "should “support” an escaped shortcut reference"
    );

    assert_eq!(
        to_html("[foo*]: /url\n\n*[foo*]"),
        "<p>*<a href=\"/url\">foo*</a></p>",
        "should prefer shortcut references over emphasis"
    );

    assert_eq!(
        to_html("[foo]: /url1\n[bar]: /url2\n\n[foo][bar]"),
        "<p><a href=\"/url2\">foo</a></p>",
        "should prefer full references over shortcut references"
    );

    assert_eq!(
        to_html("[foo]: /url1\n\n[foo][]"),
        "<p><a href=\"/url1\">foo</a></p>",
        "should prefer collapsed references over shortcut references"
    );

    assert_eq!(
        to_html("[foo]: /url\n\n[foo]()"),
        "<p><a href=\"\">foo</a></p>",
        "should prefer resources over shortcut references (1)"
    );

    assert_eq!(
        to_html("[foo]: /url \"title\"\n\n[foo]()"),
        "<p><a href=\"\">foo</a></p>",
        "should prefer resources over shortcut references (2)"
    );

    assert_eq!(
        to_html("[foo]: /url1\n\n[foo](not a link)"),
        "<p><a href=\"/url1\">foo</a>(not a link)</p>",
        "should support shortcut references when followed by nonconforming resources"
    );

    let gfm = Options::gfm();
    assert_eq!(
        to_html_with_options("[baz]: /url\n\n[foo][bar][baz]", &gfm),
        "<p>[foo]<a href=\"/url\">bar</a></p>",
        "stable/unstable (1)"
    );

    assert_eq!(
        to_html("[baz]: /url1\n[bar]: /url2\n\n[foo][bar][baz]"),
        "<p><a href=\"/url2\">foo</a><a href=\"/url1\">baz</a></p>",
        "stable/unstable (2)"
    );

    assert_eq!(
        to_html_with_options("[baz]: /url1\n[foo]: /url2\n\n[foo][bar][baz]", &gfm),
        "<p>[foo]<a href=\"/url1\">bar</a></p>",
        "stable/unstable (3)"
    );

    // With unbound references, `[foo][bar]` is a full reference whatever the definitions, unbound
    // in both.
    for (definitions, html) in [
        ("[baz]: /url", "<p>[foo][bar]<a href=\"/url\">baz</a></p>"),
        (
            "[baz]: /url1\n[foo]: /url2",
            "<p>[foo][bar]<a href=\"/url1\">baz</a></p>",
        ),
    ] {
        assert_eq!(
            to_html(&format!("{definitions}\n\n[foo][bar][baz]")),
            html,
            "stable/unstable with unbound references: {definitions:?}"
        );
    }

    // Extra
    // As in cmark and cmark-gfm, which trim a label before they find it empty, brackets of only
    // whitespace are read as `[]`, a collapsed reference, though the spec gives a label no such
    // content. See: <https://github.com/commonmark/commonmark-spec/issues/653>
    assert_eq!(
        to_html("[x]: /url\n\n[x][ ], [x][\t], [x][\n], [x][]"),
        "<p><a href=\"/url\">x</a>, <a href=\"/url\">x</a>, <a href=\"/url\">x</a>, <a href=\"/url\">x</a></p>",
        "should read whitespace-only brackets as a collapsed reference"
    );

    // See also: <https://github.com/commonmark/commonmark-spec/issues/616>
    assert_eq!(
        to_html("[+]: example.com\n[\\;]: example.com\n\nWill it link? [\\+], [;]"),
        "<p>Will it link? [+], [;]</p>",
        "should not support mismatched character escapes in shortcuts"
    );

    assert_eq!(
        to_html("[©]: example.com\n[&amp;]: example.com\n\nWill it link? [&copy;], [&]"),
        "<p>Will it link? [©], [&amp;]</p>",
        "should not support mismatched character references in shortcuts"
    );

    assert_eq!(
        to_html("[+]: example.com\n[\\;]: example.com\n\nWill it link? [\\+][], [;][]"),
        "<p>Will it link? [+][], [;][]</p>",
        "should not support mismatched character escapes in collapsed"
    );

    assert_eq!(
        to_html("[©]: example.com\n[&amp;]: example.com\n\nWill it link? [&copy;][], [&][]"),
        "<p>Will it link? [©][], [&amp;][]</p>",
        "should not support mismatched character references in collapsed"
    );

    assert_eq!(
        to_html("[+]: example.com\n[\\;]: example.com\n\nWill it link? [a][ \\+ ], [b][ ; ]"),
        "<p>Will it link? [a][ + ], [b][ ; ]</p>",
        "should not support mismatched character escapes in fulls"
    );

    assert_eq!(
        to_html("[©]: example.com\n[&amp;]: example.com\n\nWill it link? [a][ &copy; ], [b][ & ]"),
        "<p>Will it link? [a][ © ], [b][ &amp; ]</p>",
        "should not support mismatched character references in fulls"
    );

    assert_eq!(
        to_html(
            "[*f*][]
[&semi;][]
[\\;][]
[;][]
[*f*&semi;][]
[*f*\\;][]
[*f*;][]

[*f*]: alpha
[&semi;]: bravo
[\\;]: charlie
[;]: delta
[*f*&semi;]: echo
[*f*\\;]: foxtrot
[*f*;]: golf"
        ),
        "<p><a href=\"alpha\"><em>f</em></a>
<a href=\"bravo\">;</a>
<a href=\"charlie\">;</a>
<a href=\"delta\">;</a>
<a href=\"echo\"><em>f</em>;</a>
<a href=\"foxtrot\"><em>f</em>;</a>
<a href=\"golf\"><em>f</em>;</a></p>
",
        "should properly handle labels w/ character references and -escapes, and phrasing"
    );

    // 1,000 `x` characters, as cmark-gfm allows, where the spec says 999.
    let longest_label = "x".repeat(1000);

    assert_eq!(
        to_html(format!("[{}]: a\n[y][{}]", longest_label, longest_label).as_str()),
        "<p><a href=\"a\">y</a></p>",
        "should support 1000 characters in a reference"
    );

    assert_eq!(
        to_html(format!("[{}x]: a\n[y][{}x]", longest_label, longest_label).as_str()),
        format!("<p>[{}x]: a\n[y][{}x]</p>", longest_label, longest_label),
        "should not support 1001 characters in a reference"
    );

    assert_eq!(
        to_html("[x] missing-colon\n\nWill it link? [x]"),
        "<p>[x] missing-colon</p>\n<p>Will it link? [x]</p>",
        "should not fail on a missing colon in a definition"
    );

    assert_eq!(
        parse_fixture("[x]: y\n\na [x] b [x][] c [d][x] e.", &Default::default())?,
        Node::Root(Root {
            children: vec![
                Node::Definition(Definition {
                    identifier: "x".into(),
                    label: Some("x".into()),
                    url: "y".into(),
                    title: None,
                    position: Some(Position::new(1, 1, 0, 1, 7, 6))
                }),
                Node::Paragraph(Paragraph {
                    children: vec![
                        Node::Text(Text {
                            value: "a ".into(),
                            position: Some(Position::new(3, 1, 8, 3, 3, 10))
                        }),
                        Node::LinkReference(LinkReference {
                            reference_kind: ReferenceKind::Shortcut,
                            identifier: "x".into(),
                            label: Some("x".into()),
                            children: vec![Node::Text(Text {
                                value: "x".into(),
                                position: Some(Position::new(3, 4, 11, 3, 5, 12))
                            }),],
                            position: Some(Position::new(3, 3, 10, 3, 6, 13))
                        }),
                        Node::Text(Text {
                            value: " b ".into(),
                            position: Some(Position::new(3, 6, 13, 3, 9, 16))
                        }),
                        Node::LinkReference(LinkReference {
                            reference_kind: ReferenceKind::Collapsed,
                            identifier: "x".into(),
                            label: Some("x".into()),
                            children: vec![Node::Text(Text {
                                value: "x".into(),
                                position: Some(Position::new(3, 10, 17, 3, 11, 18))
                            }),],
                            position: Some(Position::new(3, 9, 16, 3, 14, 21))
                        }),
                        Node::Text(Text {
                            value: " c ".into(),
                            position: Some(Position::new(3, 14, 21, 3, 17, 24))
                        }),
                        Node::LinkReference(LinkReference {
                            reference_kind: ReferenceKind::Full,
                            identifier: "x".into(),
                            label: Some("x".into()),
                            children: vec![Node::Text(Text {
                                value: "d".into(),
                                position: Some(Position::new(3, 18, 25, 3, 19, 26))
                            }),],
                            position: Some(Position::new(3, 17, 24, 3, 23, 30))
                        }),
                        Node::Text(Text {
                            value: " e.".into(),
                            position: Some(Position::new(3, 23, 30, 3, 26, 33))
                        }),
                    ],
                    position: Some(Position::new(3, 1, 8, 3, 26, 33))
                }),
            ],
            position: Some(Position::new(1, 1, 0, 3, 26, 33))
        }),
        "should support link (reference) as `LinkReference`s in mdast"
    );

    Ok(())
}

/// A label is at most 1,000 bytes as it is stored, which is how cmark-gfm counts it, having
/// replaced each NUL with U+FFFD first: a NUL is three bytes of the limit. The parser counts a
/// label so, as the checks of a document's values and the writer do, so a label of 334 NULs, 1,002
/// bytes as stored, is too long for a definition, a full reference or a footnote, and one of 333 is
/// read, under every preset, where the parser read the first as one and the document refused it,
/// in debug builds a panic. Each shape reads as cmark-gfm reads it, and writes and reads back.
#[test]
fn a_label_counts_each_nul_as_the_replacement_character_it_is_stored_as() {
    let presets = [
        ("default", ParseOptions::default()),
        ("gfm", ParseOptions::gfm()),
        ("commonmark", ParseOptions::commonmark()),
    ];
    // A definition and a reference to it, as a shortcut, collapsed and full reference, where the
    // reference is a link exactly where the label fits.
    let shapes = [
        "[{0}]\n\n[{0}]: /u\n",
        "[{0}][]\n\n[{0}]: /u\n",
        "[x][{0}]\n\n[{0}]: /u\n",
    ];
    for (name, options) in &presets {
        for (label, fits) in [
            ("\0".repeat(333), true),
            ("\0".repeat(334), false),
            ("a".repeat(997) + "\0", true),
            ("a".repeat(998) + "\0", false),
        ] {
            for shape in shapes {
                let source = shape.replace("{0}", &label);
                let html = to_html_with_options(
                    &source,
                    &Options {
                        parse: options.clone(),
                        ..Options::default()
                    },
                );
                assert_eq!(
                    html.contains("<a href=\"/u\""),
                    fits,
                    "{name} {shape:?} {} bytes",
                    label.len()
                );
                let document = support::normalized(
                    base_markdown::Document::parse(source.as_str(), options).unwrap(),
                );
                let written = base_markdown::to_markdown(&document).unwrap();
                let reparsed = support::normalized(
                    base_markdown::Document::parse(written.as_str(), options).unwrap(),
                );
                let render = |document: &base_markdown::Document<&str>| {
                    let mut html = String::new();
                    document
                        .render_html(&CompileOptions::default(), &mut html)
                        .unwrap();
                    html
                };
                assert_eq!(render(&reparsed), render(&document), "{name} {shape:?}");
                assert_eq!(base_markdown::to_markdown(&reparsed).unwrap(), written);
            }
        }
        // Footnote calls and definitions, and a definition alone, parse whatever their size.
        for count in [333, 334] {
            let label = "\0".repeat(count);
            for shape in [
                "[^{0}]\n\n[^{0}]: n\n",
                "[^{0}]: n\n",
                "[{0}]: /u\n",
                "[][e{0}]",
            ] {
                let source = shape.replace("{0}", &label);
                base_markdown::Document::parse(source.as_str(), options).unwrap();
            }
        }
    }
}

/// A label is keyed as it is stored, with each NUL as U+FFFD, whichever form the parser holds it
/// in: as source, for a label within one line, or as a value built from pieces, for one that
/// crosses a container's prefix or a tab partly read as indentation, which holds U+FFFD. So a
/// definition whose label crosses a block quote's or list item's prefix and holds a NUL binds its
/// references, as in cmark-gfm, under every preset, where it bound none and, with unbound
/// references, the tree, whose links bind by their stored labels, rendered a link where the
/// parser's HTML had text, and was written as a shape that read back as a link. The parser's HTML
/// is the tree's, and each writes and reads back as itself. A footnote's call and definition, one
/// with the NUL and one with U+FFFD, are the same label too.
#[test]
fn a_label_holding_nul_keys_alike_in_source_and_built_from_pieces() {
    let presets = [
        ("default", ParseOptions::default()),
        ("gfm", ParseOptions::gfm()),
        ("gfm with unbound references", {
            let mut options = ParseOptions::gfm();
            options.unbound_references = true;
            options
        }),
        ("commonmark", ParseOptions::commonmark()),
    ];
    let sources = [
        // The definition's label crosses a block quote's prefix, and the references' do not.
        "> [a\n> \0]: /u\n>\n> [a \0]\n",
        "> [a\n> \0]: /u\n>\n> [a \0][]\n",
        "> [a\n> \0]: /u\n>\n> [x][a \0]\n",
        "> [a\n> \0]: /u\n>\n> ![a \0]\n",
        "> [a\n> \0]: /u\n\n[a \0]\n",
        "> [\0\n> \0]: /u\n>\n> [\0 \0]\n",
        "> [A\n> \0B]: /u\n>\n> [a \0b]\n",
        // A reference's label crosses one, and the definition's does not.
        "> [a \0]: /u\n>\n> [a\n> \0]\n",
        // The label holds U+FFFD itself on one side.
        "> [a\n> \u{FFFD}]: /u\n>\n> [a \0]\n",
        "> [a\n> \0]: /u\n>\n> [a \u{FFFD}]\n",
        // A tab partly read as a list item's indentation.
        "- [\n\t\0]:u\n  [\n\t\0]\n",
        "- [\n\t\0]:u\n  [\0]\n",
        "- [\0\n\tb]: /u\n\n  [\0 b]\n",
        // A footnote's call and definition, one written with U+FFFD.
        "[^\u{FFFD}]\n\n[^\0]: n\n",
        "[^\0]\n\n[^\u{FFFD}]: n\n",
        "> [^a\0]\n>\n> [^A\u{FFFD}]: n\n",
    ];
    for (name, options) in &presets {
        let options_html = Options {
            parse: options.clone(),
            ..Options::default()
        };
        for source in sources {
            let html = to_html_with_options(source, &options_html);
            // A footnote's sources bind where footnotes are read, and the others always.
            let bound = if source.contains("[^") {
                !options.footnote || html.contains("data-footnote-ref")
            } else {
                ["<a href=\"u\"", "<a href=\"/u\"", "<img src=\"/u\""]
                    .iter()
                    .any(|form| html.contains(form))
            };
            assert!(bound, "{} {:?}: {}", name, source, html);
            let render = |document: &base_markdown::Document<&str>| {
                let mut html = String::new();
                document
                    .render_html(&CompileOptions::default(), &mut html)
                    .unwrap();
                html
            };
            let document = base_markdown::Document::parse(source, options).unwrap();
            assert_eq!(render(&document), html, "{name} {source:?}");
            let document = support::normalized(document);
            let written = base_markdown::to_markdown(&document).unwrap();
            assert_eq!(
                to_html_with_options(&written, &options_html),
                html,
                "{name} {source:?}"
            );
            let reparsed = support::normalized(
                base_markdown::Document::parse(written.as_str(), options).unwrap(),
            );
            assert_eq!(render(&reparsed), render(&document), "{name} {source:?}");
            assert_eq!(base_markdown::to_markdown(&reparsed).unwrap(), written);
        }
    }
}
