// Released under the MIT License.
// Copyright, 2022, by Bernhard Berger.
// Copyright, 2022, by Christian Murphy.
// Copyright, 2022-2024, by Titus Wormer.
// Copyright, 2023, by Mick van Gelderen.
// Copyright, 2026-2027, by Samuel Williams.

use base_markdown::{to_html_with_options, Document, Options};
use pretty_assertions::assert_eq;

#[test]
fn fuzz() {
    assert_eq!(
        to_html_with_options("[\n~\na\n-\n\n", &Options::commonmark()),
        "<h2>[\n~\na</h2>\n",
        "1: label, blank lines, and code"
    );

    // The first link is stopped by the `+` (so it’s `a@b.c`), but the next
    // link overlaps it (`b.c+d@e.f`).
    assert_eq!(
        to_html_with_options("a@b.c+d@e.f", &Options::gfm()),
        "<p><a href=\"mailto:a@b.c\">a@b.c</a><a href=\"mailto:+d@e.f\">+d@e.f</a></p>",
        "2: gfm: email autolink literals running into each other"
    );

    assert_eq!(
        to_html_with_options("    x\n*    ", &Options::commonmark()),
        "<pre><code>x\n</code></pre>\n<ul>\n<li></li>\n</ul>",
        "3-a: containers should not pierce into indented code"
    );

    assert_eq!(
        to_html_with_options("    a\n*     b", &Options::commonmark()),
        "<pre><code>a\n</code></pre>\n<ul>\n<li>\n<pre><code>b\n</code></pre>\n</li>\n</ul>",
        "3-b: containers should not pierce into indented code"
    );

    assert_eq!(
        to_html_with_options("a * ", &Options::commonmark()),
        "<p>a *</p>",
        "4-a: trailing whitespace and broken data"
    );

    assert_eq!(
        to_html_with_options("_  ", &Options::commonmark()),
        "<p>_</p>",
        "4-b: trailing whitespace and broken data (GH-13)"
    );

    assert_eq!(
        to_html_with_options("a ~ ", &Options::gfm()),
        "<p>a ~</p>",
        "4-c: trailing whitespace and broken data (GH-14)"
    );

    assert!(
        Document::parse("123456789. ok", &Default::default()).is_ok(),
        "5: lists should support high start numbers (GH-17)"
    );

    assert_eq!(
        to_html_with_options("> ```\n", &Options::commonmark()),
        "<blockquote>\n<pre><code></code></pre>\n</blockquote>\n",
        "6-a: container close after unclosed fenced code, with eol (block quote, GH-16)"
    );

    assert_eq!(
        to_html_with_options("- ```\n", &Options::commonmark()),
        "<ul>\n<li>\n<pre><code></code></pre>\n</li>\n</ul>\n",
        "6-b: container close after unclosed fenced code, with eol (list, GH-16)"
    );

    // An incomplete fence does not interrupt a lazy paragraph continuation.
    // GFM now shares the compact CommonMark behavior here (also matching Comrak).
    assert_eq!(
        to_html_with_options("> x\n``", &Options::gfm()),
        "<blockquote>\n<p>x\n``</p>\n</blockquote>",
        "7: lazy container lines almost starting fenced code (GH-19)"
    );

    assert_eq!(
        to_html_with_options("a\tb@c.d", &Options::gfm()),
        "<p>a\t<a href=\"mailto:b@c.d\">b@c.d</a></p>",
        "8-a: autolink literals after tabs (GH-18)"
    );

    assert_eq!(
        to_html_with_options("aa\tb@c.d", &Options::gfm()),
        "<p>aa\t<a href=\"mailto:b@c.d\">b@c.d</a></p>",
        "8-b: autolink literals after tabs (GH-18)"
    );

    assert_eq!(
        to_html_with_options("aaa\tb@c.d", &Options::gfm()),
        "<p>aaa\t<a href=\"mailto:b@c.d\">b@c.d</a></p>",
        "8-c: autolink literals after tabs (GH-18)"
    );

    assert_eq!(
        to_html_with_options("aaaa\tb@c.d", &Options::gfm()),
        "<p>aaaa\t<a href=\"mailto:b@c.d\">b@c.d</a></p>",
        "8-d: autolink literals after tabs (GH-18)"
    );

    assert_eq!(
        to_html_with_options("| a |\n| - |\n| www.a|", &Options::gfm()),
        "<table>\n<thead>\n<tr>\n<th>a</th>\n</tr>\n</thead>\n<tbody>\n<tr>\n<td><a href=\"https://www.a\">www.a</a></td>\n</tr>\n</tbody>\n</table>",
        "9: autolink literals that end in table cell delimiter (GH-20)"
    );

    assert_eq!(
        to_html_with_options("[*]() [*]()", &Options::gfm()),
        "<p><a href=\"\">*</a> <a href=\"\">*</a></p>",
        "10: attention in different links (GH-21)"
    );

    assert!(
        Document::parse("* [ ]\na", &Default::default()).is_ok(),
        "11: gfm task list items followed by eols (GH-24)"
    );

    assert_eq!(
        base_markdown::to_html_with_options(
            "<",
            &base_markdown::Options {
                parse: base_markdown::ParseOptions::commonmark(),
                ..Options::commonmark()
            }
        ),
        "<p>&lt;</p>".to_string(),
        "12: incomplete HTML without panic (GH-26)"
    );
}

/// An email literal that holds an escape, on a line that the paragraph runs across container
/// prefixes onto, as an unclosed backtick before it in a list item or block quote gives, is
/// decoded in the text its offsets index: its destination panicked, or named other bytes of the
/// paragraph, as `mailto:z%20and` (#506). The HTML is cmark-gfm's.
#[test]
fn emails_with_escapes_after_container_prefixes() {
    for (source, html) in [
        (
            "- `\n  \\-@y.z\n",
            "<ul>\n<li>`\n<a href=\"mailto:-@y.z\">-@y.z</a></li>\n</ul>\n",
        ),
        (
            "> `\n> \\-@y.z\n",
            "<blockquote>\n<p>`\n<a href=\"mailto:-@y.z\">-@y.z</a></p>\n</blockquote>\n",
        ),
        (
            "1. `\n   \\.@y.z\n",
            "<ol>\n<li>`\n<a href=\"mailto:.@y.z\">.@y.z</a></li>\n</ol>\n",
        ),
        (
            "- `\n  \\_@y.z and more\n",
            "<ul>\n<li>`\n<a href=\"mailto:_@y.z\">_@y.z</a> and more</li>\n</ul>\n",
        ),
        (
            "> `\n> a&amp;b@c.d x\n",
            "<blockquote>\n<p>`\na&amp;<a href=\"mailto:b@c.d\">b@c.d</a> x</p>\n</blockquote>\n",
        ),
    ] {
        assert_eq!(
            to_html_with_options(source, &Options::gfm()),
            html,
            "{:?}",
            source
        );
        for options in [
            base_markdown::ParseOptions::default(),
            base_markdown::ParseOptions::gfm(),
            base_markdown::ParseOptions::commonmark(),
        ] {
            assert!(Document::parse(source, &options).is_ok(), "{:?}", source);
        }
    }
}
