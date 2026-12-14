// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

use base_markdown::{
    normalize_markdown, to_html, to_html_with_options, Constructs, Options, ParseOptions,
};

#[test]
fn presets_enable_their_extensions() {
    let cases = [
        // (source, default, gfm, commonmark)
        (
            "~~a~~ ~b~",
            "<p><del>a</del> ~b~</p>",
            "<p><del>a</del> <del>b</del></p>",
            "<p>~~a~~ ~b~</p>",
        ),
        (
            "| a |\n| - |",
            "<table>\n<thead>\n<tr>\n<th>a</th>\n</tr>\n</thead>\n</table>",
            "<table>\n<thead>\n<tr>\n<th>a</th>\n</tr>\n</thead>\n</table>",
            "<p>| a |\n| - |</p>",
        ),
        (
            "www.a.com",
            "<p><a href=\"https://www.a.com\">www.a.com</a></p>",
            "<p><a href=\"https://www.a.com\">www.a.com</a></p>",
            "<p>www.a.com</p>",
        ),
        (
            "---\na: b\n---\nc",
            "<p>c</p>",
            "<hr />\n<h2>a: b</h2>\n<p>c</p>",
            "<hr />\n<h2>a: b</h2>\n<p>c</p>",
        ),
        ("$a$", "<p>$a$</p>", "<p>$a$</p>", "<p>$a$</p>"),
        (
            "rust:`a`",
            "<p><code class=\"language-rust\">a</code></p>",
            "<p>rust:<code>a</code></p>",
            "<p>rust:<code>a</code></p>",
        ),
        // An HTML block continues across a blank line before an indented line, and its raw HTML
        // is escaped by default.
        (
            "<div>\n  <p>a</p>\n\n    <p>b</p>\n</div>",
            "&lt;div&gt;\n  &lt;p&gt;a&lt;/p&gt;\n\n    &lt;p&gt;b&lt;/p&gt;\n&lt;/div&gt;",
            "&lt;div&gt;\n  &lt;p&gt;a&lt;/p&gt;\n<pre><code>&lt;p&gt;b&lt;/p&gt;\n</code></pre>\n&lt;/div&gt;",
            "&lt;div&gt;\n  &lt;p&gt;a&lt;/p&gt;\n<pre><code>&lt;p&gt;b&lt;/p&gt;\n</code></pre>\n&lt;/div&gt;",
        ),
        // A namespaced tag starts an HTML block, where GFM and `CommonMark` read text.
        (
            "<svg:circle/>",
            "&lt;svg:circle/&gt;",
            "<p>&lt;svg:circle/&gt;</p>",
            "<p>&lt;svg:circle/&gt;</p>",
        ),
    ];

    for (source, default, gfm, commonmark) in cases {
        assert_eq!(to_html(source), default, "default: {source:?}");
        assert_eq!(
            to_html_with_options(source, &Options::gfm()),
            gfm,
            "gfm: {source:?}"
        );
        assert_eq!(
            to_html_with_options(source, &Options::commonmark()),
            commonmark,
            "commonmark: {source:?}"
        );
    }
}

/// The tilde setting is part of the constructs, which are all that parse options hold, so parse
/// options read tildes as their constructs' preset does.
#[test]
fn constructs_bring_their_tilde_setting() {
    let html = |parse: ParseOptions| {
        to_html_with_options(
            "~a~ ~~b~~",
            &Options {
                parse,
                ..Options::default()
            },
        )
    };
    assert_eq!(
        html(ParseOptions {
            constructs: Constructs::gfm(),
        }),
        "<p><del>a</del> <del>b</del></p>"
    );
    assert_eq!(
        html(ParseOptions {
            constructs: Constructs::default(),
        }),
        "<p>~a~ <del>b</del></p>"
    );
}

#[test]
fn normalize_markdown_reads_the_default_options() {
    assert_eq!(
        normalize_markdown("costs $5 and ~5 min, see www.a.com").unwrap(),
        "costs $5 and ~5 min, see www.a.com\n"
    );
}
