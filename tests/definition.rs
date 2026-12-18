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
use support::fixture::{Definition, Node, Root};

#[test]
fn definitions_use_the_same_compact_container_rules_as_other_blocks() {
    assert_eq!(
        to_html("[a]:\n    ```\n\n[a]"),
        "<p><a href=\"%60%60%60\">a</a></p>"
    );
    assert_eq!(
        to_html("[a]: /a\n- item\n\n\n[a]"),
        "<ul>\n<li>item</li>\n</ul>\n<p><a href=\"/a\">a</a></p>"
    );
    assert_eq!(
        to_html(">\t \t[a]: /a\n> [a]: /two"),
        "<blockquote>\n<pre><code>  [a]: /a\n</code></pre>\n</blockquote>"
    );
}

#[test]
fn indented_code_starts_a_container_opened_after_a_definition() {
    use base_markdown::{render_events, Document, EventParser};

    // A container opened on the line after a definition closes the definition, so indented code at its start is code, as it is after a paragraph or a blank line (#246). Lines that open no container still continue the definition's content, and are paragraph text. The expected HTML is comrak's.
    for (source, expected) in [
        (
            "[x]: /u\n-     c\n",
            "<ul>\n<li>\n<pre><code>c\n</code></pre>\n</li>\n</ul>",
        ),
        (
            "[x]: /u\n*     c\n",
            "<ul>\n<li>\n<pre><code>c\n</code></pre>\n</li>\n</ul>",
        ),
        (
            "[x]: /u\n1.     c\n",
            "<ol>\n<li>\n<pre><code>c\n</code></pre>\n</li>\n</ol>",
        ),
        (
            "[x]: /u\n1)     c\n",
            "<ol>\n<li>\n<pre><code>c\n</code></pre>\n</li>\n</ol>",
        ),
        (
            "[x]: /u\n>     c\n",
            "<blockquote>\n<pre><code>c\n</code></pre>\n</blockquote>",
        ),
        (
            "[x]: /u \"t\"\n-     c\n",
            "<ul>\n<li>\n<pre><code>c\n</code></pre>\n</li>\n</ul>",
        ),
        (
            "[x]:\n/u\n\"t\"\n-     c\n",
            "<ul>\n<li>\n<pre><code>c\n</code></pre>\n</li>\n</ul>",
        ),
        (
            "[x]: /u 't\nu'\n>     c\n",
            "<blockquote>\n<pre><code>c\n</code></pre>\n</blockquote>",
        ),
        (
            "[x]: /u\n[y]: /v\n-     c\n",
            "<ul>\n<li>\n<pre><code>c\n</code></pre>\n</li>\n</ul>",
        ),
        (
            "> [x]: /u\n> -     c\n",
            "<blockquote>\n<ul>\n<li>\n<pre><code>c\n</code></pre>\n</li>\n</ul>\n</blockquote>",
        ),
        (
            "- [x]: /u\n  >     c\n",
            "<ul>\n<li>\n<blockquote>\n<pre><code>c\n</code></pre>\n</blockquote>\n</li>\n</ul>",
        ),
        (
            "> [x]: /u\n-     c\n",
            "<blockquote>\n</blockquote>\n<ul>\n<li>\n<pre><code>c\n</code></pre>\n</li>\n</ul>",
        ),
        (
            "[x]: /u\n- >     c\n",
            "<ul>\n<li>\n<blockquote>\n<pre><code>c\n</code></pre>\n</blockquote>\n</li>\n</ul>",
        ),
        (
            "[x]: /u\n-     c\n      d\n",
            "<ul>\n<li>\n<pre><code>c\nd\n</code></pre>\n</li>\n</ul>",
        ),
        (
            "[x]: /u\n-     [y]: /v\n",
            "<ul>\n<li>\n<pre><code>[y]: /v\n</code></pre>\n</li>\n</ul>",
        ),
        (
            "[x]: /u\n-\t    c\n",
            "<ul>\n<li>\n<pre><code>  c\n</code></pre>\n</li>\n</ul>",
        ),
        (
            "[x]: /u\n1.\t\tc\n",
            "<ol>\n<li>\n<pre><code> c\n</code></pre>\n</li>\n</ol>",
        ),
        (
            "[x]: /u\n>\t\tc\n",
            "<blockquote>\n<pre><code>  c\n</code></pre>\n</blockquote>",
        ),
        ("[x]: /u\n>\tc\n", "<blockquote>\n<p>c</p>\n</blockquote>"),
        ("[x]: /u\n    c\n", "<p>c</p>"),
        ("[x]: /u\n\t c\n", "<p>c</p>"),
        (
            "> [x]: /u\n>     c\n",
            "<blockquote>\n<p>c</p>\n</blockquote>",
        ),
        ("- [x]: /u\n      c\n", "<ul>\n<li>c</li>\n</ul>"),
    ] {
        assert_eq!(
            to_html(source).trim_end(),
            expected,
            "to_html of {source:?}"
        );
        let options = ParseOptions::default();
        let compile = CompileOptions::default();
        let mut events = String::new();
        render_events(
            source,
            EventParser::new(source, &options),
            &compile,
            &mut events,
        )
        .unwrap();
        assert_eq!(events.trim_end(), expected, "events of {source:?}");
        let document = Document::parse(source, &options).unwrap();
        let mut html = String::new();
        document.render_html(&compile, &mut html).unwrap();
        assert_eq!(html.trim_end(), expected, "document of {source:?}");
    }
}

/// The HTML of `source` through `to_html`, the event parser and `Document::parse`, which must agree.
fn html_three_ways(source: &str, options: &Options) -> String {
    use base_markdown::{render_events, Document, EventParser};

    let html = to_html_with_options(source, options);
    let mut events = String::new();
    render_events(
        source,
        EventParser::new(source, &options.parse),
        &options.compile,
        &mut events,
    )
    .unwrap();
    assert_eq!(events, html, "events of {source:?}");
    let document = Document::parse(source, &options.parse).unwrap();
    let mut rendered = String::new();
    document
        .render_html(&options.compile, &mut rendered)
        .unwrap();
    assert_eq!(rendered, html, "document of {source:?}");
    html
}

#[test]
fn definitions_are_read_from_a_paragraph_when_it_closes() {
    // A line starting with `[` starts a paragraph, and definitions are taken from the front of
    // its text when it closes, so the lines after a definition continue that paragraph unless
    // they interrupt one (#249, #252, #257). The expected HTML is comrak's, or markdown-rs's where
    // comrak keeps a lazy line's indentation in a block quote.
    for (source, expected) in [
        // An ordered list that does not start at 1 and an empty item cannot interrupt a paragraph.
        ("[x]: /u\n2. c\n", "<p>2. c</p>"),
        ("[x]: /u\n2)     c\n", "<p>2)     c</p>"),
        ("[x]: /u\n-\n", "<p>-</p>"),
        ("[x]: /u\n-  \n", "<p>-</p>"),
        ("[x]: /u\n- \n    c\n", "<p>-\nc</p>"),
        ("[x]: /u\n1. c\n", "<ol>\n<li>c</li>\n</ol>"),
        // A lazy line continues the paragraph in the block quote.
        (
            "> [a]: /u\n\t<div>\n",
            "<blockquote>\n<p>&lt;div&gt;</p>\n</blockquote>",
        ),
        (
            "> [a]: /u\n    <div>\n",
            "<blockquote>\n<p>&lt;div&gt;</p>\n</blockquote>",
        ),
        // An HTML block of kind 7 cannot interrupt a paragraph.
        ("[a]: /u\n<b>\n", "<p>&lt;b&gt;</p>"),
        ("[a]: /u\n<div>\n", "&lt;div&gt;"),
        // A setext underline with nothing left before it is text.
        ("[a]: /u\n===\n", "<p>===</p>"),
        ("[a]: /u\nb\n===\n", "<h1>b</h1>"),
        (
            "[a]: /u\n[b]: /v\n\n[a] [b]\n",
            "<p><a href=\"/u\">a</a> <a href=\"/v\">b</a></p>",
        ),
    ] {
        assert_eq!(
            html_three_ways(source, &Options::default()).trim_end(),
            expected,
            "{source:?}"
        );
    }
    // A setext underline with nothing left before it heads a table, as paragraph text would.
    assert_eq!(
        html_three_ways("[a]: /u\n-\n| - |\n", &Options::gfm()).trim_end(),
        "<table>\n<thead>\n<tr>\n<th>-</th>\n</tr>\n</thead>\n</table>"
    );
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn definitions_read_at_paragraph_close_scale_linearly() {
    use support::linear::{assert_linear, timed};

    for (label, unit) in [
        ("definitions", "[a]: /u\n"),
        ("failing titles", "[a]: /u\n'x\n"),
        ("unclosed labels", "[a\n"),
        ("lists that cannot interrupt", "[a]: /u\n2. c\n"),
    ] {
        assert_linear(label, 1 << 11, |size| {
            let source = unit.repeat(size);
            timed(|| {
                to_html(&source);
            })
        });
    }
}

#[test]
fn definitions_preserve_values_across_parser_options() {
    use base_markdown::{render_events, stream::EventKind, Document, EventParser};

    let options = Options::default();
    let configured = Options {
        parse: ParseOptions {
            // Retaining HTML blank lines, as the default options do, must not change inputs
            // without HTML blocks.
            html_block_blank_lines: false,
            ..ParseOptions::default()
        },
        ..Options::default()
    };
    let mut sources = vec![
        "[b] [a]\n\n[b]: /first 'one'\n[B]: /second \"two\"\n[a]: <> ''".to_string(),
        "[θ] [SS] [a b]\n\n[ϴ]: /theta\n[ẞ]: /ss\n[a\tb]: /space".to_string(),
        "[a]: /a\n[b]: /b\n[a] [b]".to_string(),
        "before\n\n[a]: /a\n\n".to_string(),
        "[a]: /a\n".to_string(),
        "  [a]: /a  \r\n\r\n[a]".to_string(),
        "[a]: /a\r[a]".to_string(),
        "[a]: /a\n---".to_string(),
        "> [a]: /a\n> ---".to_string(),
        "- [a]: /a\n  ===\n  ---".to_string(),
        ">\t[a]: /a\n\n[a]".to_string(),
        ">\t [a]: /a\n\n[a]".to_string(),
        "> [a]: /a\nlazy [a]".to_string(),
        "> [a]: /a\n\"lazy title\"\n\n[a]".to_string(),
        "-\t[a]: /a\n\n[a]".to_string(),
        "-\t[a]: /a\n\t[b]: /b".to_string(),
        "-\ttext\n\n\t[a]: /a".to_string(),
        "-\t# heading\n\t[a]: /a".to_string(),
        "> 1. # head\n  >\t[b]: /b".to_string(),
        "> - # head\n>\t[b]: /b".to_string(),
        "- - # head\n\t[b]: /b".to_string(),
        "- a\n\n[a]: /a\n".to_string(),
        "- a\n\n[a]: /a\n\n".to_string(),
        "- a\n\n[a]: /a\nnext".to_string(),
        "- [a]: /a\n- next\n\n[a]".to_string(),
        "> [a]: /a\n> [b]: /b\n\n[a] [b]".to_string(),
        "- text\n\n  [a]: /a\n\n  next [a]".to_string(),
        "[a]: /a\n    [b]: /b\n\n[b]".to_string(),
        "[a]: /a\n\ttext [a]".to_string(),
        "[a]: /a\n  'next-line title'\n[a]".to_string(),
        "[a]: /a \"\"\n'ordinary paragraph' [a]".to_string(),
        "[x\\]]: /escaped\\*path \"a &amp; b\"\n\n[x\\]]".to_string(),
        "[a]: <a\\>b> (title \\) here)\n\n[a]".to_string(),
        "[a]: a(b(c))\n\n[a]".to_string(),
        "[a]: a\\(b\\)\n\n[a]".to_string(),
        "[a]: <a\0b>\n\n[a]".to_string(),
        "[a\0]: /a".to_string(),
        "[a]: <unterminated".to_string(),
        "[a]: /a \"unterminated".to_string(),
        "[a]: /a 'unterminated\n\n[a]".to_string(),
        "[a]: /a 'title' suffix\n\n[a]".to_string(),
        "[a]: /a)\n\n[a]".to_string(),
        "text <i>inline HTML</i> [a]\n\n[a]: /a".to_string(),
        "first <i>inline HTML</i> [a]\n\nsecond <i>inline HTML</i> [a]\n\n[a]: /a".to_string(),
        "compact [a]\n\nfirst <i>HTML</i> [a]\n\ncompact again [a]\n\nsecond <b>HTML</b> [a]\n\n[a]: /a".to_string(),
        "`a\nb` [a]\n\n[a]: /a".to_string(),
        "> [a\n> b]\n\n[a b]: /ab".to_string(),
        "[a]\0 [a]\n\n[a]: /a".to_string(),
    ];
    let mut many = "[ref0] [ref999]\n\n".to_string();
    for index in (0..1000).rev() {
        many.push_str(&format!("[ref{index}]: /{index}\n"));
    }
    many.push_str("[REF0]: /ignored\n");
    sources.push(many);
    for source in sources {
        let expected = to_html_with_options(&source, &configured);
        assert_eq!(to_html(&source), expected, "{source:?}");
        let definitions = |parse: &ParseOptions| {
            EventParser::new(&source, parse)
                .filter_map(|event| {
                    let event = event.unwrap();
                    if let EventKind::Definition {
                        label,
                        destination,
                        title,
                    } = event.kind
                    {
                        Some((
                            event.span,
                            label.resolve(&source).unwrap().to_string(),
                            destination.resolve(&source).unwrap().to_string(),
                            title.map(|value| value.resolve(&source).unwrap().to_string()),
                        ))
                    } else {
                        None
                    }
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(
            definitions(&options.parse),
            definitions(&configured.parse),
            "definitions: {source:?}"
        );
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
fn definition() -> Result<(), message::Message> {
    let danger = Options {
        compile: CompileOptions {
            allow_dangerous_html: true,
            allow_dangerous_protocol: true,
            ..Default::default()
        },
        ..Default::default()
    };

    assert_eq!(
        to_html("[foo]: /url \"title\"\n\n[foo]"),
        "<p><a href=\"/url\" title=\"title\">foo</a></p>",
        "should support link definitions"
    );

    assert_eq!(
        to_html("[foo]:\n\n/url\n\n[foo]"),
        "<p>[foo]:</p>\n<p>/url</p>\n<p>[foo]</p>",
        "should not support blank lines before destination"
    );

    assert_eq!(
        to_html("   [foo]: \n      /url  \n           'the title'  \n\n[foo]"),
        "<p><a href=\"/url\" title=\"the title\">foo</a></p>",
        "should support whitespace and line endings in definitions"
    );

    assert_eq!(
        to_html("[a]:b 'c'\n\n[a]"),
        "<p><a href=\"b\" title=\"c\">a</a></p>",
        "should support no whitespace after `:` in definitions"
    );

    assert_eq!(
        to_html("[Foo*bar\\]]:my_(url) 'title (with parens)'\n\n[Foo*bar\\]]"),
        "<p><a href=\"my_(url)\" title=\"title (with parens)\">Foo*bar]</a></p>",
        "should support complex definitions (1)"
    );

    assert_eq!(
        to_html("[Foo bar]:\n<my url>\n'title'\n\n[Foo bar]"),
        "<p><a href=\"my%20url\" title=\"title\">Foo bar</a></p>",
        "should support complex definitions (2)"
    );

    assert_eq!(
        to_html("[foo]: /url '\ntitle\nline1\nline2\n'\n\n[foo]"),
        "<p><a href=\"/url\" title=\"\ntitle\nline1\nline2\n\">foo</a></p>",
        "should support line endings in titles"
    );

    assert_eq!(
        to_html("[foo]: /url 'title\n\nwith blank line'\n\n[foo]"),
        "<p>[foo]: /url 'title</p>\n<p>with blank line'</p>\n<p>[foo]</p>",
        "should not support blank lines in titles"
    );

    assert_eq!(
        to_html("[foo]:\n/url\n\n[foo]"),
        "<p><a href=\"/url\">foo</a></p>",
        "should support definitions w/o title"
    );

    assert_eq!(
        to_html("[foo]:\n\n[foo]"),
        "<p>[foo]:</p>\n<p>[foo]</p>",
        "should not support definitions w/o destination"
    );

    assert_eq!(
        to_html("[foo]: <>\n\n[foo]"),
        "<p><a href=\"\">foo</a></p>",
        "should support definitions w/ explicit empty destinations"
    );

    assert_eq!(
        to_html_with_options("[foo]: <bar>(baz)\n\n[foo]", &danger),
        "<p>[foo]: <bar>(baz)</p>\n<p>[foo]</p>",
        "should not support definitions w/ no whitespace between destination and title"
    );

    assert_eq!(
        to_html("[foo]: /url\\bar\\*baz \"foo\\\"bar\\baz\"\n\n[foo]"),
        "<p><a href=\"/url%5Cbar*baz\" title=\"foo&quot;bar\\baz\">foo</a></p>",
        "should support character escapes in destinations and titles"
    );

    assert_eq!(
        to_html("[foo]\n\n[foo]: url"),
        "<p><a href=\"url\">foo</a></p>\n",
        "should support a link before a definition"
    );

    assert_eq!(
        to_html("[foo]: first\n[foo]: second\n\n[foo]"),
        "<p><a href=\"first\">foo</a></p>",
        "should match w/ the first definition"
    );

    assert_eq!(
        to_html("[FOO]: /url\n\n[Foo]"),
        "<p><a href=\"/url\">Foo</a></p>",
        "should match w/ case-insensitive (1)"
    );

    assert_eq!(
        to_html("[ΑΓΩ]: /φου\n\n[αγω]"),
        "<p><a href=\"/%CF%86%CE%BF%CF%85\">αγω</a></p>",
        "should match w/ case-insensitive (2)"
    );

    assert_eq!(
        to_html("[ı]: a\n\n[I]"),
        "<p><a href=\"a\">I</a></p>",
        "should match w/ undotted turkish i (1)"
    );
    assert_eq!(
        to_html("[I]: a\n\n[ı]"),
        "<p><a href=\"a\">ı</a></p>",
        "should match w/ undotted turkish i (2)"
    );
    // Ref: <https://spec.commonmark.org/dingus/?text=%5Bi%5D%3A%20a%0A%0A%5Bİ%5D>
    // GFM parses the same (last checked: 2022-07-11).
    assert_eq!(
        to_html("[i]: a\n\n[İ]"),
        "<p>[İ]</p>",
        "should *not* match w/ dotted turkish i (1)"
    );
    // Ref: <https://spec.commonmark.org/dingus/?text=%5Bİ%5D%3A%20a%0A%0A%5Bi%5D>
    // GFM parses the same (last checked: 2022-07-11).
    assert_eq!(
        to_html("[İ]: a\n\n[i]"),
        "<p>[i]</p>",
        "should *not* match w/ dotted turkish i (2)"
    );

    assert_eq!(
        to_html("[foo]: /url"),
        "",
        "should not contribute anything w/o reference (1)"
    );

    assert_eq!(
        to_html("[\nfoo\n]: /url\nbar"),
        "<p>bar</p>",
        "should not contribute anything w/o reference (2)"
    );

    assert_eq!(
        to_html("[foo]: /url \"title\"  \n\n[foo]"),
        "<p><a href=\"/url\" title=\"title\">foo</a></p>",
        "should support whitespace after title"
    );

    assert_eq!(
        to_html("[foo]: /url\n\"title\"  \n\n[foo]"),
        "<p><a href=\"/url\" title=\"title\">foo</a></p>",
        "should support whitespace after title on a separate line"
    );

    assert_eq!(
        to_html("[foo]: /url \"title\" ok"),
        "<p>[foo]: /url &quot;title&quot; ok</p>",
        "should not support non-whitespace content after definitions (1)"
    );

    assert_eq!(
        to_html("[foo]: /url\n\"title\" ok"),
        "<p>&quot;title&quot; ok</p>",
        "should not support non-whitespace content after definitions (2)"
    );

    assert_eq!(
        to_html("    [foo]: /url \"title\"\n\n[foo]"),
        "<pre><code>[foo]: /url &quot;title&quot;\n</code></pre>\n<p>[foo]</p>",
        "should prefer indented code over definitions"
    );

    assert_eq!(
        to_html("```\n[foo]: /url\n```\n\n[foo]"),
        "<pre><code>[foo]: /url\n</code></pre>\n<p>[foo]</p>",
        "should not support definitions in fenced code"
    );

    assert_eq!(
        to_html("Foo\n[bar]: /baz\n\n[bar]"),
        "<p>Foo\n[bar]: /baz</p>\n<p>[bar]</p>",
        "should not support definitions in paragraphs"
    );

    assert_eq!(
        to_html("# [Foo]\n[foo]: /url\n> bar"),
        "<h1><a href=\"/url\">Foo</a></h1>\n<blockquote>\n<p>bar</p>\n</blockquote>",
        "should not support definitions in headings"
    );

    assert_eq!(
        to_html("[foo]: /url\nbar\n===\n[foo]"),
        "<h1>bar</h1>\n<p><a href=\"/url\">foo</a></p>",
        "should support setext headings after definitions"
    );

    assert_eq!(
        to_html("[a]: b\n="),
        "<p>=</p>",
        "should not support setext heading underlines after definitions (1)"
    );

    assert_eq!(
        to_html("[foo]: /url\n===\n[foo]"),
        "<p>===\n<a href=\"/url\">foo</a></p>",
        "should not support setext heading underlines after definitions (2)"
    );

    assert_eq!(
        to_html(
            "[foo]: /foo-url \"foo\"\n[bar]: /bar-url\n  \"bar\"\n[baz]: /baz-url\n\n[foo],\n[bar],\n[baz]"),
        "<p><a href=\"/foo-url\" title=\"foo\">foo</a>,\n<a href=\"/bar-url\" title=\"bar\">bar</a>,\n<a href=\"/baz-url\">baz</a></p>",
        "should support definitions after definitions"
    );

    assert_eq!(
        to_html("> [foo]: /url\n\n[foo]"),
        "<blockquote>\n</blockquote>\n<p><a href=\"/url\">foo</a></p>",
        "should support definitions in block quotes (1)"
    );

    assert_eq!(
        to_html("> [a]: <> 'b\n> c'"),
        "<blockquote>\n</blockquote>",
        "should support definitions in block quotes (2)"
    );

    assert_eq!(
        to_html("> [a]\n\n[a]: b (c\n)"),
        "<blockquote>\n<p><a href=\"b\" title=\"c\n\">a</a></p>\n</blockquote>\n",
        "should support definitions in block quotes (3)"
    );

    // Extra
    assert_eq!(
        to_html("[\\[\\+\\]]: example.com\n\nLink: [\\[\\+\\]]."),
        "<p>Link: <a href=\"example.com\">[+]</a>.</p>",
        "should match w/ character escapes"
    );

    assert_eq!(
        to_html("[x]: \\\"&#x20;\\(\\)\\\"\n\n[x]"),
        "<p><a href=\"%22%20()%22\">x</a></p>",
        "should support character escapes & references in unenclosed destinations"
    );

    assert_eq!(
        to_html("[x]: <\\>&#x20;\\+\\>>\n\n[x]"),
        "<p><a href=\"%3E%20+%3E\">x</a></p>",
        "should support character escapes & references in enclosed destinations"
    );

    assert_eq!(
        to_html("[x]: <\n\n[x]"),
        "<p>[x]: &lt;</p>\n<p>[x]</p>",
        "should not support a line ending at start of enclosed destination"
    );

    assert_eq!(
        to_html("[x]: <x\n\n[x]"),
        "<p>[x]: &lt;x</p>\n<p>[x]</p>",
        "should not support a line ending in enclosed destination"
    );

    assert_eq!(
        to_html("[x]: \u{000b}a\n\n[x]"),
        "<p>[x]: \u{000b}a</p>\n<p>[x]</p>",
        "should not support ascii control characters at the start of destination"
    );

    assert_eq!(
        to_html("[x]: a\u{000b}b\n\n[x]"),
        "<p>[x]: a\u{000b}b</p>\n<p>[x]</p>",
        "should not support ascii control characters in destination"
    );

    assert_eq!(
        to_html("[x]: <\u{000b}a>\n\n[x]"),
        "<p><a href=\"%0Ba\">x</a></p>",
        "should support ascii control characters at the start of enclosed destination"
    );

    assert_eq!(
        to_html("[x]: <a\u{000b}b>\n\n[x]"),
        "<p><a href=\"a%0Bb\">x</a></p>",
        "should support ascii control characters in enclosed destinations"
    );

    assert_eq!(
        to_html("[x]: a \"\\\"\"\n\n[x]"),
        "<p><a href=\"a\" title=\"&quot;\">x</a></p>",
        "should support character escapes at the start of a title"
    );

    assert_eq!(
        to_html("[x]: a \"'\"\n\n[x]"),
        "<p><a href=\"a\" title=\"'\">x</a></p>",
        "should support double quoted titles"
    );

    assert_eq!(
        to_html("[x]: a '\"'\n\n[x]"),
        "<p><a href=\"a\" title=\"&quot;\">x</a></p>",
        "should support single quoted titles"
    );

    assert_eq!(
        to_html("[x]: a (\"')\n\n[x]"),
        "<p><a href=\"a\" title=\"&quot;'\">x</a></p>",
        "should support paren enclosed titles"
    );

    assert_eq!(
        to_html("[x]: a(()\n\n[x]"),
        "<p>[x]: a(()</p>\n<p>[x]</p>",
        "should not support more opening than closing parens in the destination"
    );

    assert_eq!(
        to_html("[x]: a(())\n\n[x]"),
        "<p><a href=\"a(())\">x</a></p>",
        "should support balanced opening and closing parens in the destination"
    );

    assert_eq!(
        to_html("[x]: a())\n\n[x]"),
        "<p>[x]: a())</p>\n<p>[x]</p>",
        "should not support more closing than opening parens in the destination"
    );

    assert_eq!(
        to_html("[x]: a  \t\n\n[x]"),
        "<p><a href=\"a\">x</a></p>",
        "should support trailing whitespace after a destination"
    );

    assert_eq!(
        to_html("[x]: a \"X\" \t\n\n[x]"),
        "<p><a href=\"a\" title=\"X\">x</a></p>",
        "should support trailing whitespace after a title"
    );

    assert_eq!(
        to_html("[&amp;&copy;&]: example.com/&amp;&copy;& \"&amp;&copy;&\"\n\n[&amp;&copy;&]"),
        "<p><a href=\"example.com/&amp;%C2%A9&amp;\" title=\"&amp;©&amp;\">&amp;©&amp;</a></p>",
        "should support character references in definitions"
    );

    assert_eq!(
        to_html("[x]:\nexample.com\n\n[x]"),
        "<p><a href=\"example.com\">x</a></p>",
        "should support a line ending before a destination"
    );

    assert_eq!(
        to_html("[x]: \t\nexample.com\n\n[x]"),
        "<p><a href=\"example.com\">x</a></p>",
        "should support whitespace before a destination"
    );

    // See: <https://github.com/commonmark/commonmark.js/issues/192>
    assert_eq!(
        to_html("[x]: <> \"\"\n[][x]"),
        "<p><a href=\"\"></a></p>",
        "should ignore an empty title"
    );

    assert_eq!(
        to_html_with_options("[a]\n\n[a]: <b<c>", &danger),
        "<p>[a]</p>\n<p>[a]: &lt;b<c></p>",
        "should not support a less than in an enclosed destination"
    );

    assert_eq!(
        to_html("[a]\n\n[a]: b(c"),
        "<p>[a]</p>\n<p>[a]: b(c</p>",
        "should not support an extra left paren (`(`) in a raw destination"
    );

    assert_eq!(
        to_html("[a]\n\n[a]: b)c"),
        "<p>[a]</p>\n<p>[a]: b)c</p>",
        "should not support an extra right paren (`)`) in a raw destination"
    );

    assert_eq!(
        to_html("[a]\n\n[a]: b)c"),
        "<p>[a]</p>\n<p>[a]: b)c</p>",
        "should not support an extra right paren (`)`) in a raw destination"
    );

    assert_eq!(
        to_html("[a]\n\n[a]: a(1(2(3(4()))))b"),
        "<p><a href=\"a(1(2(3(4()))))b\">a</a></p>\n",
        "should support 4 or more sets of parens in a raw destination (link resources don’t)"
    );

    assert_eq!(
        to_html("[a]\n\n[a]: aaa)"),
        "<p>[a]</p>\n<p>[a]: aaa)</p>",
        "should not support a final (unbalanced) right paren in a raw destination"
    );

    assert_eq!(
        to_html("[a]\n\n[a]: aaa) \"a\""),
        "<p>[a]</p>\n<p>[a]: aaa) &quot;a&quot;</p>",
        "should not support a final (unbalanced) right paren in a raw destination “before” a title"
    );

    assert_eq!(
        to_html(" [a]: b \"c\"\n  [d]: e\n   [f]: g \"h\"\n    [i]: j\n\t[k]: l (m)\n\t n [k] o"),
        "<p>n <a href=\"l\" title=\"m\">k</a> o</p>",
        "should support subsequent indented definitions"
    );

    assert_eq!(
        to_html("[a\n  b]: c\n\n[a\n  b]"),
        "<p><a href=\"c\">a\nb</a></p>",
        "should support line prefixes in definition labels"
    );

    assert_eq!(
        to_html("[a]: )\n\n[a]"),
        "<p>[a]: )</p>\n<p>[a]</p>",
        "should not support definitions w/ only a closing paren as a raw destination"
    );

    assert_eq!(
        to_html("[a]: )b\n\n[a]"),
        "<p>[a]: )b</p>\n<p>[a]</p>",
        "should not support definitions w/ closing paren + more text as a raw destination"
    );

    assert_eq!(
        to_html("[a]: b)\n\n[a]"),
        "<p>[a]: b)</p>\n<p>[a]</p>",
        "should not support definitions w/ text + a closing paren as a raw destination"
    );

    assert_eq!(
        to_html("[\na\n=\n]: b"),
        "<h1>[\na</h1>\n<p>]: b</p>",
        "should prefer setext headings over definition labels"
    );

    assert_eq!(
        to_html("[a]: b '\nc\n=\n'"),
        "<h1>[a]: b '\nc</h1>\n<p>'</p>",
        "should prefer setext headings over definition titles"
    );

    assert_eq!(
        to_html("[\n***\n]: b"),
        "<p>[</p>\n<hr />\n<p>]: b</p>",
        "should prefer thematic breaks over definition labels"
    );

    assert_eq!(
        to_html("[a]: b '\n***\n'"),
        "<p>[a]: b '</p>\n<hr />\n<p>'</p>",
        "should prefer thematic breaks over definition titles"
    );

    assert_eq!(
        to_html("[\n```\n]: b"),
        "<p>[</p>\n<pre><code>]: b\n</code></pre>\n",
        "should prefer code (fenced) over definition labels"
    );

    assert_eq!(
        to_html("[a]: b '\n```\n'"),
        "<p>[a]: b '</p>\n<pre><code>'\n</code></pre>\n",
        "should prefer code (fenced) over definition titles"
    );

    assert_eq!(
        parse_fixture("[a]: <b> 'c'", &Default::default())?,
        Node::Root(Root {
            children: vec![Node::Definition(Definition {
                url: "b".into(),
                identifier: "a".into(),
                label: Some("a".into()),
                title: Some("c".into()),
                position: Some(Position::new(1, 1, 0, 1, 13, 12))
            })],
            position: Some(Position::new(1, 1, 0, 1, 13, 12))
        }),
        "should support definitions as `Definition`s in mdast"
    );

    Ok(())
}

#[test]
fn inline_regions_share_prepared_references_across_options() {
    use base_markdown::{render_events, Document, EventParser};
    let source = "[MiXeD]: /first\n[mixed]: /ignored\n[STRASSE]: /unicode\n\nbefore <i\n title=\"x\"> [a][mixed] and [b][straße] ![alt][MIXED] [missing]\n\nnext [MiXeD]\n";
    let expected = "<p>before <i\ntitle=\"x\"> <a href=\"/first\">a</a> and <a href=\"/unicode\">b</a> <img src=\"/first\" alt=\"alt\" /> [missing]</p>\n<p>next <a href=\"/first\">MiXeD</a></p>\n";
    for extended_options in [false, true] {
        let mut options = Options::default();
        options.compile.allow_dangerous_html = true;
        options.parse.html_tag_namespaces = extended_options;
        options.parse.inline_code_info = extended_options;
        assert_eq!(to_html_with_options(source, &options), expected);
        let mut checked = String::new();
        render_events(
            source,
            EventParser::new(source, &options.parse),
            &options.compile,
            &mut checked,
        )
        .unwrap();
        assert_eq!(checked, expected);
        let document = Document::parse(source, &options.parse).unwrap();
        let mut arena = String::new();
        document.render_html(&options.compile, &mut arena).unwrap();
        assert_eq!(arena, expected);
    }
}

/// A list's HTML ends with a line ending whatever follows it, a definition too, which renders
/// nothing, so a tight paragraph after definitions after a list starts on its own line, and a list
/// that definitions end the document after still ends with one, as in cmark-gfm (#260).
#[test]
fn a_list_before_a_definition_ends_with_a_line_ending() {
    let options = base_markdown::Options::gfm();
    // cmark-gfm 0.29.0's HTML for each.
    for (source, html) in [
        (
            "- \n  -\n  [a]: /u\n  c\n  > q\n",
            "<ul>\n<li>\n<ul>\n<li></li>\n</ul>\nc\n<blockquote>\n<p>q</p>\n</blockquote>\n</li>\n</ul>\n",
        ),
        (
            "- [b]: /v \"x|y\"\n  - z\n  -\n  [b]: /v \"x|y\"\n  /w\n- z\n",
            "<ul>\n<li>\n<ul>\n<li>z</li>\n<li></li>\n</ul>\n/w</li>\n<li>z</li>\n</ul>\n",
        ),
        (
            "[b]: /v \"x|y\"\n===\n\n-\n[b]: /v \"x|y\"\n",
            "<p>===</p>\n<ul>\n<li></li>\n</ul>\n",
        ),
        ("1. a\n   -\n[a]: /u\n", "<ol>\n<li>\n<h2>a</h2>\n</li>\n</ol>\n"),
        (
            "* 1. a\n     -\n  [a]: /u\n  /w\n",
            "<ul>\n<li>\n<ol>\n<li>\n<h2>a</h2>\n</li>\n</ol>\n/w</li>\n</ul>\n",
        ),
    ] {
        assert_eq!(
            base_markdown::to_html_with_options(source, &options),
            html,
            "{:?}",
            source
        );
        // Normalizing, which removes the copy of `[b]`, keeps it.
        let mut document = base_markdown::Document::parse(source, &options.parse).unwrap();
        document.normalize();
        let mut normalized = String::new();
        document
            .render_html(&options.compile, &mut normalized)
            .unwrap();
        assert_eq!(normalized, html, "{:?}", source);
    }
}
