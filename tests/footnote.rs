// Released under the MIT License.
// Copyright, 2022, by Bernhard Berger.
// Copyright, 2022-2024, by Titus Wormer.
// Copyright, 2026, by Samuel Williams.

mod support;
use base_markdown::markdown::to_markdown;
use base_markdown::{
    message, to_html, to_html_with_options, CompileOptions, Document, Options, ParseOptions,
};
use pretty_assertions::assert_eq;
use support::fixture::parse_fixture;
use support::fixture::Position;
use support::fixture::{FootnoteDefinition, FootnoteReference, Node, Paragraph, Root, Text};
use support::linear::{assert_linear, timed};

#[test]
fn footnote() -> Result<(), message::Message> {
    assert_eq!(
        to_html_with_options("A call.[^a]\n\n[^a]: whatevs", &Options::commonmark()),
        "<p>A call.<a href=\"whatevs\">^a</a></p>\n",
        "should ignore footnotes in CommonMark"
    );

    assert_eq!(
        to_html("A call.[^a]\n\n[^a]: whatevs"),
        to_html_with_options("A call.[^a]\n\n[^a]: whatevs", &Options::gfm()),
        "should support footnotes by default"
    );

    assert_eq!(
        to_html_with_options("A call.[^a]\n\n[^a]: whatevs", &Options::gfm()),
        "<p>A call.<sup><a href=\"#user-content-fn-a\" id=\"user-content-fnref-a\" data-footnote-ref=\"\" aria-describedby=\"footnote-label\">1</a></sup></p>
<section data-footnotes=\"\" class=\"footnotes\"><h2 id=\"footnote-label\" class=\"sr-only\">Footnotes</h2>
<ol>
<li id=\"user-content-fn-a\">
<p>whatevs <a href=\"#user-content-fnref-a\" data-footnote-backref=\"\" aria-label=\"Back to content\" class=\"data-footnote-backref\">↩</a></p>
</li>
</ol>
</section>
",
        "should support footnotes"
    );

    assert_eq!(
        to_html_with_options(
            "Noot.[^a]\n\n[^a]: dingen",
            &Options {
                parse: ParseOptions::gfm(),
                compile: CompileOptions {
                    footnote_label: Some("Voetnoten".into()),
                    footnote_back_label: Some("Terug naar de inhoud".into()),
                    ..CompileOptions::gfm()
                }
            }
        ),
        "<p>Noot.<sup><a href=\"#user-content-fn-a\" id=\"user-content-fnref-a\" data-footnote-ref=\"\" aria-describedby=\"footnote-label\">1</a></sup></p>
<section data-footnotes=\"\" class=\"footnotes\"><h2 id=\"footnote-label\" class=\"sr-only\">Voetnoten</h2>
<ol>
<li id=\"user-content-fn-a\">
<p>dingen <a href=\"#user-content-fnref-a\" data-footnote-backref=\"\" aria-label=\"Terug naar de inhoud\" class=\"data-footnote-backref\">↩</a></p>
</li>
</ol>
</section>
",
        "should support `options.footnote_label`, `options.footnote_back_label`"
    );

    assert_eq!(
        to_html_with_options(
            "[^a]\n\n[^a]: b",
            &Options {
                parse: ParseOptions::gfm(),
                compile: CompileOptions {
                    footnote_label_tag_name: Some(base_markdown::HtmlTagName::new("h1").unwrap()),
                    ..CompileOptions::gfm()
                }
            }
        ),
        "<p><sup><a href=\"#user-content-fn-a\" id=\"user-content-fnref-a\" data-footnote-ref=\"\" aria-describedby=\"footnote-label\">1</a></sup></p>
<section data-footnotes=\"\" class=\"footnotes\"><h1 id=\"footnote-label\" class=\"sr-only\">Footnotes</h1>
<ol>
<li id=\"user-content-fn-a\">
<p>b <a href=\"#user-content-fnref-a\" data-footnote-backref=\"\" aria-label=\"Back to content\" class=\"data-footnote-backref\">↩</a></p>
</li>
</ol>
</section>
",
        "should support `options.footnote_label_tag_name`"
    );

    assert_eq!(
        to_html_with_options(
            "[^a]\n\n[^a]: b",
            &Options {
                parse: ParseOptions::gfm(),
                compile: CompileOptions {
                    footnote_label_attributes: Some("class=\"footnote-heading\"".into()),
                    ..CompileOptions::gfm()
                }
            }
        ),
        "<p><sup><a href=\"#user-content-fn-a\" id=\"user-content-fnref-a\" data-footnote-ref=\"\" aria-describedby=\"footnote-label\">1</a></sup></p>
<section data-footnotes=\"\" class=\"footnotes\"><h2 id=\"footnote-label\" class=\"footnote-heading\">Footnotes</h2>
<ol>
<li id=\"user-content-fn-a\">
<p>b <a href=\"#user-content-fnref-a\" data-footnote-backref=\"\" aria-label=\"Back to content\" class=\"data-footnote-backref\">↩</a></p>
</li>
</ol>
</section>
",
        "should support `options.footnote_label_attributes`"
    );

    assert_eq!(
        to_html_with_options(
            "[^a]\n\n[^a]: b",
            &Options {
                parse: ParseOptions::gfm(),
                compile: CompileOptions {
                    footnote_clobber_prefix: Some("".into()),
                    ..CompileOptions::gfm()
                }
            }
        ),
        "<p><sup><a href=\"#fn-a\" id=\"fnref-a\" data-footnote-ref=\"\" aria-describedby=\"footnote-label\">1</a></sup></p>
<section data-footnotes=\"\" class=\"footnotes\"><h2 id=\"footnote-label\" class=\"sr-only\">Footnotes</h2>
<ol>
<li id=\"fn-a\">
<p>b <a href=\"#fnref-a\" data-footnote-backref=\"\" aria-label=\"Back to content\" class=\"data-footnote-backref\">↩</a></p>
</li>
</ol>
</section>
",
        "should support `options.footnote_clobber_prefix`"
    );

    assert_eq!(
        to_html_with_options("A paragraph.\n\n[^a]: whatevs", &Options::gfm()),
        "<p>A paragraph.</p>\n",
        "should ignore definitions w/o calls"
    );

    assert_eq!(
        to_html_with_options("a[^b]", &Options::gfm()),
        "<p>a[^b]</p>",
        "should ignore calls w/o definitions"
    );

    assert_eq!(
        to_html_with_options("a[^b]\n\n[^b]: c\n[^b]: d", &Options::gfm()),
        "<p>a<sup><a href=\"#user-content-fn-b\" id=\"user-content-fnref-b\" data-footnote-ref=\"\" aria-describedby=\"footnote-label\">1</a></sup></p>
<section data-footnotes=\"\" class=\"footnotes\"><h2 id=\"footnote-label\" class=\"sr-only\">Footnotes</h2>
<ol>
<li id=\"user-content-fn-b\">
<p>c <a href=\"#user-content-fnref-b\" data-footnote-backref=\"\" aria-label=\"Back to content\" class=\"data-footnote-backref\">↩</a></p>
</li>
</ol>
</section>
",
        "should use the first of duplicate definitions"
    );

    assert_eq!(
        to_html_with_options("a[^b], c[^b]\n\n[^b]: d", &Options::gfm()),
        "<p>a<sup><a href=\"#user-content-fn-b\" id=\"user-content-fnref-b\" data-footnote-ref=\"\" aria-describedby=\"footnote-label\">1</a></sup>, c<sup><a href=\"#user-content-fn-b\" id=\"user-content-fnref-b-2\" data-footnote-ref=\"\" aria-describedby=\"footnote-label\">1</a></sup></p>
<section data-footnotes=\"\" class=\"footnotes\"><h2 id=\"footnote-label\" class=\"sr-only\">Footnotes</h2>
<ol>
<li id=\"user-content-fn-b\">
<p>d <a href=\"#user-content-fnref-b\" data-footnote-backref=\"\" aria-label=\"Back to content\" class=\"data-footnote-backref\">↩</a> <a href=\"#user-content-fnref-b-2\" data-footnote-backref=\"\" aria-label=\"Back to content\" class=\"data-footnote-backref\">↩<sup>2</sup></a></p>
</li>
</ol>
</section>
",
        "should supports multiple calls to the same definition"
    );

    assert_eq!(
        to_html_with_options("![^a](b)", &Options::gfm()),
        "<p>!<a href=\"b\">^a</a></p>",
        "should not support images starting w/ `^` (but see it as a link?!, 1)"
    );

    assert_eq!(
        to_html_with_options("![^a][b]\n\n[b]: c", &Options::gfm()),
        "<p>!<a href=\"c\">^a</a></p>\n",
        "should not support images starting w/ `^` (but see it as a link?!, 2)"
    );

    assert_eq!(
        to_html_with_options("[^]()", &Options::gfm()),
        "<p><a href=\"\">^</a></p>",
        "should support an empty link with caret"
    );

    assert_eq!(
        to_html_with_options("![^]()", &Options::gfm()),
        "<p>!<a href=\"\">^</a></p>",
        "should support an empty image with caret (as link)"
    );

    // <https://github.com/github/cmark-gfm/issues/239>
    assert_eq!(
        to_html_with_options("Call.[^a\\+b].\n\n[^a\\+b]: y", &Options::gfm()),
        "<p>Call.<sup><a href=\"#user-content-fn-a%5C+b\" id=\"user-content-fnref-a%5C+b\" data-footnote-ref=\"\" aria-describedby=\"footnote-label\">1</a></sup>.</p>
<section data-footnotes=\"\" class=\"footnotes\"><h2 id=\"footnote-label\" class=\"sr-only\">Footnotes</h2>
<ol>
<li id=\"user-content-fn-a%5C+b\">
<p>y <a href=\"#user-content-fnref-a%5C+b\" data-footnote-backref=\"\" aria-label=\"Back to content\" class=\"data-footnote-backref\">↩</a></p>
</li>
</ol>
</section>
",
        "should support a character escape in a call / definition"
    );

    assert_eq!(
        to_html_with_options("Call.[^a&copy;b].\n\n[^a&copy;b]: y", &Options::gfm()),
        "<p>Call.<sup><a href=\"#user-content-fn-a&amp;copy;b\" id=\"user-content-fnref-a&amp;copy;b\" data-footnote-ref=\"\" aria-describedby=\"footnote-label\">1</a></sup>.</p>
<section data-footnotes=\"\" class=\"footnotes\"><h2 id=\"footnote-label\" class=\"sr-only\">Footnotes</h2>
<ol>
<li id=\"user-content-fn-a&amp;copy;b\">
<p>y <a href=\"#user-content-fnref-a&amp;copy;b\" data-footnote-backref=\"\" aria-label=\"Back to content\" class=\"data-footnote-backref\">↩</a></p>
</li>
</ol>
</section>
",
        "should support a character reference in a call / definition"
    );

    // <https://github.com/github/cmark-gfm/issues/239>
    // <https://github.com/github/cmark-gfm/issues/240>
    assert_eq!(
        to_html_with_options("Call.[^a\\]b].\n\n[^a\\]b]: y", &Options::gfm()),
        "<p>Call.<sup><a href=\"#user-content-fn-a%5C%5Db\" id=\"user-content-fnref-a%5C%5Db\" data-footnote-ref=\"\" aria-describedby=\"footnote-label\">1</a></sup>.</p>
<section data-footnotes=\"\" class=\"footnotes\"><h2 id=\"footnote-label\" class=\"sr-only\">Footnotes</h2>
<ol>
<li id=\"user-content-fn-a%5C%5Db\">
<p>y <a href=\"#user-content-fnref-a%5C%5Db\" data-footnote-backref=\"\" aria-label=\"Back to content\" class=\"data-footnote-backref\">↩</a></p>
</li>
</ol>
</section>
",
        "should support a useful character escape in a call / definition"
    );

    assert_eq!(
        to_html_with_options("Call.[^a&#91;b].\n\n[^a&#91;b]: y", &Options::gfm()),
        "<p>Call.<sup><a href=\"#user-content-fn-a&amp;#91;b\" id=\"user-content-fnref-a&amp;#91;b\" data-footnote-ref=\"\" aria-describedby=\"footnote-label\">1</a></sup>.</p>
<section data-footnotes=\"\" class=\"footnotes\"><h2 id=\"footnote-label\" class=\"sr-only\">Footnotes</h2>
<ol>
<li id=\"user-content-fn-a&amp;#91;b\">
<p>y <a href=\"#user-content-fnref-a&amp;#91;b\" data-footnote-backref=\"\" aria-label=\"Back to content\" class=\"data-footnote-backref\">↩</a></p>
</li>
</ol>
</section>
",
        "should support a useful character reference in a call / definition"
    );

    assert_eq!(
        to_html_with_options("Call.[^a\\+b].\n\n[^a+b]: y", &Options::gfm()),
        "<p>Call.[^a+b].</p>\n",
        "should match calls to definitions on the source of the label, not on resolved escapes"
    );

    assert_eq!(
        to_html_with_options("Call.[^a&#91;b].\n\n[^a\\[b]: y", &Options::gfm()),
        "<p>Call.[^a[b].</p>\n",
        "should match calls to definitions on the source of the label, not on resolved references"
    );

    assert_eq!(
        to_html_with_options("[^1].\n\n[^1]: a\nb", &Options::gfm()),
        "<p><sup><a href=\"#user-content-fn-1\" id=\"user-content-fnref-1\" data-footnote-ref=\"\" aria-describedby=\"footnote-label\">1</a></sup>.</p>
<section data-footnotes=\"\" class=\"footnotes\"><h2 id=\"footnote-label\" class=\"sr-only\">Footnotes</h2>
<ol>
<li id=\"user-content-fn-1\">
<p>a
b <a href=\"#user-content-fnref-1\" data-footnote-backref=\"\" aria-label=\"Back to content\" class=\"data-footnote-backref\">↩</a></p>
</li>
</ol>
</section>
",
        "should support lazyness (1)"
    );

    assert_eq!(
        to_html_with_options("[^1].\n\n> [^1]: a\nb", &Options::gfm()),
        "<p><sup><a href=\"#user-content-fn-1\" id=\"user-content-fnref-1\" data-footnote-ref=\"\" aria-describedby=\"footnote-label\">1</a></sup>.</p>
<blockquote>
</blockquote>
<section data-footnotes=\"\" class=\"footnotes\"><h2 id=\"footnote-label\" class=\"sr-only\">Footnotes</h2>
<ol>
<li id=\"user-content-fn-1\">
<p>a
b <a href=\"#user-content-fnref-1\" data-footnote-backref=\"\" aria-label=\"Back to content\" class=\"data-footnote-backref\">↩</a></p>
</li>
</ol>
</section>
",
        "should support lazyness (2)"
    );

    assert_eq!(
        to_html_with_options("[^1].\n\n> [^1]: a\n> b", &Options::gfm()),
        "<p><sup><a href=\"#user-content-fn-1\" id=\"user-content-fnref-1\" data-footnote-ref=\"\" aria-describedby=\"footnote-label\">1</a></sup>.</p>
<blockquote>
</blockquote>
<section data-footnotes=\"\" class=\"footnotes\"><h2 id=\"footnote-label\" class=\"sr-only\">Footnotes</h2>
<ol>
<li id=\"user-content-fn-1\">
<p>a
b <a href=\"#user-content-fnref-1\" data-footnote-backref=\"\" aria-label=\"Back to content\" class=\"data-footnote-backref\">↩</a></p>
</li>
</ol>
</section>
",
        "should support lazyness (3)"
    );

    assert_eq!(
        to_html_with_options("[^1].\n\n[^1]: a\n\n    > b", &Options::gfm()),
        "<p><sup><a href=\"#user-content-fn-1\" id=\"user-content-fnref-1\" data-footnote-ref=\"\" aria-describedby=\"footnote-label\">1</a></sup>.</p>
<section data-footnotes=\"\" class=\"footnotes\"><h2 id=\"footnote-label\" class=\"sr-only\">Footnotes</h2>
<ol>
<li id=\"user-content-fn-1\">
<p>a</p>
<blockquote>
<p>b</p>
</blockquote>
<a href=\"#user-content-fnref-1\" data-footnote-backref=\"\" aria-label=\"Back to content\" class=\"data-footnote-backref\">↩</a>
</li>
</ol>
</section>
",
        "should support lazyness (4)"
    );

    // 1,000 `x` characters, as cmark-gfm allows, where the spec says 999 for a label.
    let longest_label = "x".repeat(1000);

    assert_eq!(
        to_html_with_options(format!("Call.[^{}].\n\n[^{}]: y", longest_label, longest_label).as_str(), &Options::gfm()),
        format!("<p>Call.<sup><a href=\"#user-content-fn-{}\" id=\"user-content-fnref-{}\" data-footnote-ref=\"\" aria-describedby=\"footnote-label\">1</a></sup>.</p>
<section data-footnotes=\"\" class=\"footnotes\"><h2 id=\"footnote-label\" class=\"sr-only\">Footnotes</h2>
<ol>
<li id=\"user-content-fn-{}\">
<p>y <a href=\"#user-content-fnref-{}\" data-footnote-backref=\"\" aria-label=\"Back to content\" class=\"data-footnote-backref\">↩</a></p>
</li>
</ol>
</section>
", longest_label, longest_label, longest_label, longest_label),
        "should support 1000 characters in a call / definition"
    );

    assert_eq!(
        to_html_with_options(
            format!("Call.[^a{}].\n\n[^a{}]: y", longest_label, longest_label).as_str(),
            &Options::gfm()
        ),
        format!(
            "<p>Call.[^a{}].</p>\n<p>[^a{}]: y</p>",
            longest_label, longest_label
        ),
        "should not support 1001 characters in a call / definition"
    );

    assert_eq!(
        to_html_with_options(
            "[^a]\n\n[^a]: b\n  \n    c",
            &Options::gfm()
        ),
        "<p><sup><a href=\"#user-content-fn-a\" id=\"user-content-fnref-a\" data-footnote-ref=\"\" aria-describedby=\"footnote-label\">1</a></sup></p>
<section data-footnotes=\"\" class=\"footnotes\"><h2 id=\"footnote-label\" class=\"sr-only\">Footnotes</h2>
<ol>
<li id=\"user-content-fn-a\">
<p>b</p>
<p>c <a href=\"#user-content-fnref-a\" data-footnote-backref=\"\" aria-label=\"Back to content\" class=\"data-footnote-backref\">↩</a></p>
</li>
</ol>
</section>\n",
        "should support blank lines in footnote definitions"
    );

    assert_eq!(
        to_html_with_options(
            r"a![i](#)
a\![i](#)
a![i][]
a![^1]
[^1]
^1]

[^1]: b

[i]: c",
            &Options::gfm()
        ),
        r##"<p>a<img src="#" alt="i" />
a!<a href="#">i</a>
a<img src="c" alt="i" />
a!<sup><a href="#user-content-fn-1" id="user-content-fnref-1" data-footnote-ref="" aria-describedby="footnote-label">1</a></sup>
<sup><a href="#user-content-fn-1" id="user-content-fnref-1-2" data-footnote-ref="" aria-describedby="footnote-label">1</a></sup>
^1]</p>
<section data-footnotes="" class="footnotes"><h2 id="footnote-label" class="sr-only">Footnotes</h2>
<ol>
<li id="user-content-fn-1">
<p>b <a href="#user-content-fnref-1" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a> <a href="#user-content-fnref-1-2" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩<sup>2</sup></a></p>
</li>
</ol>
</section>
"##,
        "should match bang/caret interplay like GitHub"
    );

    assert_eq!(
        to_html_with_options("a![^1]", &Options::gfm()),
        "<p>a![^1]</p>",
        "should match bang/caret interplay (undefined) like GitHub"
    );

    assert_eq!(
        to_html_with_options(
            r###"a![^1]

[^1]: b
"###,
            &Options::gfm()
        ),
        r##"<p>a!<sup><a href="#user-content-fn-1" id="user-content-fnref-1" data-footnote-ref="" aria-describedby="footnote-label">1</a></sup></p>
<section data-footnotes="" class="footnotes"><h2 id="footnote-label" class="sr-only">Footnotes</h2>
<ol>
<li id="user-content-fn-1">
<p>b <a href="#user-content-fnref-1" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a></p>
</li>
</ol>
</section>
"##,
        "should match bang/caret like GitHub"
    );

    assert_eq!(
        to_html_with_options(
            r###"Calls may not be empty: [^].

Calls cannot contain whitespace only: [^ ].

Calls cannot contain whitespace at all: [^ ], [^	], [^
].

Calls can contain other characters, such as numbers [^1234567890], or [^^]
even another caret.

[^]: empty

[^ ]: space

[^	]: tab

[^
]&#x3A; line feed

[^1234567890]: numbers

[^^]: caret
"###,
            &Options::gfm()
        ),
        r##"<p>Calls may not be empty: <a href="empty">^</a>.</p>
<p>Calls cannot contain whitespace only: <a href="empty">^ </a>.</p>
<p>Calls cannot contain whitespace at all: <a href="empty">^ </a>, <a href="empty">^	</a>, <a href="empty">^
</a>.</p>
<p>Calls can contain other characters, such as numbers <sup><a href="#user-content-fn-1234567890" id="user-content-fnref-1234567890" data-footnote-ref="" aria-describedby="footnote-label">1</a></sup>, or <sup><a href="#user-content-fn-%5E" id="user-content-fnref-%5E" data-footnote-ref="" aria-describedby="footnote-label">2</a></sup>
even another caret.</p>
<p><a href="empty">^
</a>: line feed</p>
<section data-footnotes="" class="footnotes"><h2 id="footnote-label" class="sr-only">Footnotes</h2>
<ol>
<li id="user-content-fn-1234567890">
<p>numbers <a href="#user-content-fnref-1234567890" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a></p>
</li>
<li id="user-content-fn-%5E">
<p>caret <a href="#user-content-fnref-%5E" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a></p>
</li>
</ol>
</section>
"##,
        "should match calls like GitHub"
    );

    // Note:
    // * GH does not support line ending in call.
    //   See: <https://github.com/github/cmark-gfm/issues/282>
    //   Here line endings don’t make text disappear.
    assert_eq!(
        to_html_with_options(
            r###"[^a]: # b

[^c d]: # e

[^f	g]: # h

[^i
j]: # k

[^ l]: # l

[^m ]: # m

xxx[^a], [^c d], [^f	g], [^i
j], [^ l], [^m ]

---

Some calls.[^ w][^x ][^y][^z]

[^w]: # w

[^x]: # x

[^ y]: # y

[^x ]: # z
"###,
            &Options::gfm()
        ),
        r##"<p>[^c d]: # e</p>
<p>[^f	g]: # h</p>
<p>[^i
j]: # k</p>
<p>[^ l]: # l</p>
<p>[^m ]: # m</p>
<p>xxx<sup><a href="#user-content-fn-a" id="user-content-fnref-a" data-footnote-ref="" aria-describedby="footnote-label">1</a></sup>, [^c d], [^f	g], [^i
j], [^ l], [^m ]</p>
<hr />
<p>Some calls.<sup><a href="#user-content-fn-w" id="user-content-fnref-w" data-footnote-ref="" aria-describedby="footnote-label">2</a></sup><sup><a href="#user-content-fn-x" id="user-content-fnref-x" data-footnote-ref="" aria-describedby="footnote-label">3</a></sup>[^y][^z]</p>
<p>[^ y]: # y</p>
<p><sup><a href="#user-content-fn-x" id="user-content-fnref-x-2" data-footnote-ref="" aria-describedby="footnote-label">3</a></sup>: # z</p>
<section data-footnotes="" class="footnotes"><h2 id="footnote-label" class="sr-only">Footnotes</h2>
<ol>
<li id="user-content-fn-a">
<h1>b</h1>
<a href="#user-content-fnref-a" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a>
</li>
<li id="user-content-fn-w">
<h1>w</h1>
<a href="#user-content-fnref-w" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a>
</li>
<li id="user-content-fn-x">
<h1>x</h1>
<a href="#user-content-fnref-x" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a> <a href="#user-content-fnref-x-2" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩<sup>2</sup></a>
</li>
</ol>
</section>
"##,
        "should match whitespace in calls like GitHub (except for the bugs)"
    );

    assert_eq!(
        to_html_with_options(
            r###"[^*emphasis*]

[^**strong**]

[^`code`]

[^www.example.com]

[^https://example.com]

[^://example.com]

[^[link](#)]

[^![image](#)]

[^*emphasis*]: a

[^**strong**]: a

[^`code`]: a

[^www.example.com]: a

[^https://example.com]: a

[^://example.com]: a

[^[link](#)]: a

[^![image](#)]: a
"###,
            &Options::gfm()
        ),
        // Note:
        // * GH does not support colons.
        //   See: <https://github.com/github/cmark-gfm/issues/250>
        //   Here identifiers that include colons *do* work (so they’re added below).
        // * GH does not support footnote-like brackets around an image.
        //   See: <https://github.com/github/cmark-gfm/issues/275>
        //   Here images are fine.
        r##"<p><sup><a href="#user-content-fn-*emphasis*" id="user-content-fnref-*emphasis*" data-footnote-ref="" aria-describedby="footnote-label">1</a></sup></p>
<p><sup><a href="#user-content-fn-**strong**" id="user-content-fnref-**strong**" data-footnote-ref="" aria-describedby="footnote-label">2</a></sup></p>
<p><sup><a href="#user-content-fn-%60code%60" id="user-content-fnref-%60code%60" data-footnote-ref="" aria-describedby="footnote-label">3</a></sup></p>
<p><sup><a href="#user-content-fn-www.example.com" id="user-content-fnref-www.example.com" data-footnote-ref="" aria-describedby="footnote-label">4</a></sup></p>
<p><sup><a href="#user-content-fn-https://example.com" id="user-content-fnref-https://example.com" data-footnote-ref="" aria-describedby="footnote-label">5</a></sup></p>
<p><sup><a href="#user-content-fn-://example.com" id="user-content-fnref-://example.com" data-footnote-ref="" aria-describedby="footnote-label">6</a></sup></p>
<p>[^<a href="#">link</a>]</p>
<p>[^<img src="#" alt="image" />]</p>
<p>[^<a href="#">link</a>]: a</p>
<p>[^<img src="#" alt="image" />]: a</p>
<section data-footnotes="" class="footnotes"><h2 id="footnote-label" class="sr-only">Footnotes</h2>
<ol>
<li id="user-content-fn-*emphasis*">
<p>a <a href="#user-content-fnref-*emphasis*" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a></p>
</li>
<li id="user-content-fn-**strong**">
<p>a <a href="#user-content-fnref-**strong**" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a></p>
</li>
<li id="user-content-fn-%60code%60">
<p>a <a href="#user-content-fnref-%60code%60" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a></p>
</li>
<li id="user-content-fn-www.example.com">
<p>a <a href="#user-content-fnref-www.example.com" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a></p>
</li>
<li id="user-content-fn-https://example.com">
<p>a <a href="#user-content-fnref-https://example.com" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a></p>
</li>
<li id="user-content-fn-://example.com">
<p>a <a href="#user-content-fnref-://example.com" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a></p>
</li>
</ol>
</section>
"##,
        "should match construct identifiers like GitHub (except for its bugs)"
    );

    assert_eq!(
        to_html_with_options(
            r###"Call[^1][^2][^3][^4]

> [^1]: Defined in a block quote.
>
> More.
[^2]: Directly after a block quote.

* [^3]: Defined in a list item.

  More.
[^4]: Directly after a list item.
"###,
            &Options::gfm()
        ),
        r##"<p>Call<sup><a href="#user-content-fn-1" id="user-content-fnref-1" data-footnote-ref="" aria-describedby="footnote-label">1</a></sup><sup><a href="#user-content-fn-2" id="user-content-fnref-2" data-footnote-ref="" aria-describedby="footnote-label">2</a></sup><sup><a href="#user-content-fn-3" id="user-content-fnref-3" data-footnote-ref="" aria-describedby="footnote-label">3</a></sup><sup><a href="#user-content-fn-4" id="user-content-fnref-4" data-footnote-ref="" aria-describedby="footnote-label">4</a></sup></p>
<blockquote>
<p>More.</p>
</blockquote>
<ul>
<li>
<p>More.</p>
</li>
</ul>
<section data-footnotes="" class="footnotes"><h2 id="footnote-label" class="sr-only">Footnotes</h2>
<ol>
<li id="user-content-fn-1">
<p>Defined in a block quote. <a href="#user-content-fnref-1" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a></p>
</li>
<li id="user-content-fn-2">
<p>Directly after a block quote. <a href="#user-content-fnref-2" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a></p>
</li>
<li id="user-content-fn-3">
<p>Defined in a list item. <a href="#user-content-fnref-3" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a></p>
</li>
<li id="user-content-fn-4">
<p>Directly after a list item. <a href="#user-content-fnref-4" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a></p>
</li>
</ol>
</section>
"##,
        "should match containers like GitHub"
    );

    assert_eq!(
        to_html_with_options(
            r###"[^1][^2][^3][^4]

[^1]: Paragraph
…continuation

# Heading

[^2]: Paragraph
…continuation

    “code”, which is paragraphs…

    …because of the indent!

[^3]: Paragraph
…continuation

> block quote

[^4]: Paragraph
…continuation

- list
"###,
            &Options::gfm()
        ),
        r##"<p><sup><a href="#user-content-fn-1" id="user-content-fnref-1" data-footnote-ref="" aria-describedby="footnote-label">1</a></sup><sup><a href="#user-content-fn-2" id="user-content-fnref-2" data-footnote-ref="" aria-describedby="footnote-label">2</a></sup><sup><a href="#user-content-fn-3" id="user-content-fnref-3" data-footnote-ref="" aria-describedby="footnote-label">3</a></sup><sup><a href="#user-content-fn-4" id="user-content-fnref-4" data-footnote-ref="" aria-describedby="footnote-label">4</a></sup></p>
<h1>Heading</h1>
<blockquote>
<p>block quote</p>
</blockquote>
<ul>
<li>list</li>
</ul>
<section data-footnotes="" class="footnotes"><h2 id="footnote-label" class="sr-only">Footnotes</h2>
<ol>
<li id="user-content-fn-1">
<p>Paragraph
…continuation <a href="#user-content-fnref-1" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a></p>
</li>
<li id="user-content-fn-2">
<p>Paragraph
…continuation</p>
<p>“code”, which is paragraphs…</p>
<p>…because of the indent! <a href="#user-content-fnref-2" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a></p>
</li>
<li id="user-content-fn-3">
<p>Paragraph
…continuation <a href="#user-content-fnref-3" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a></p>
</li>
<li id="user-content-fn-4">
<p>Paragraph
…continuation <a href="#user-content-fnref-4" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a></p>
</li>
</ol>
</section>
"##,
        "should match continuation like GitHub"
    );

    assert_eq!(
        to_html_with_options(
            r###"Call[^1][^2][^3][^4][^5].

[^1]:
    ---

[^2]:
    Paragraph.

[^3]:
Lazy?

[^4]:

    Another blank.

[^5]:

Lazy!
"###,
            &Options::gfm()
        ),
        r##"<p>Call<sup><a href="#user-content-fn-1" id="user-content-fnref-1" data-footnote-ref="" aria-describedby="footnote-label">1</a></sup><sup><a href="#user-content-fn-2" id="user-content-fnref-2" data-footnote-ref="" aria-describedby="footnote-label">2</a></sup><sup><a href="#user-content-fn-3" id="user-content-fnref-3" data-footnote-ref="" aria-describedby="footnote-label">3</a></sup><sup><a href="#user-content-fn-4" id="user-content-fnref-4" data-footnote-ref="" aria-describedby="footnote-label">4</a></sup><sup><a href="#user-content-fn-5" id="user-content-fnref-5" data-footnote-ref="" aria-describedby="footnote-label">5</a></sup>.</p>
<p>Lazy?</p>
<p>Lazy!</p>
<section data-footnotes="" class="footnotes"><h2 id="footnote-label" class="sr-only">Footnotes</h2>
<ol>
<li id="user-content-fn-1">
<hr />
<a href="#user-content-fnref-1" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a>
</li>
<li id="user-content-fn-2">
<p>Paragraph. <a href="#user-content-fnref-2" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a></p>
</li>
<li id="user-content-fn-3">
<a href="#user-content-fnref-3" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a>
</li>
<li id="user-content-fn-4">
<p>Another blank. <a href="#user-content-fnref-4" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a></p>
</li>
<li id="user-content-fn-5">
<a href="#user-content-fnref-5" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a>
</li>
</ol>
</section>
"##,
        "should match definitions initial blank like GitHub"
    );

    assert_eq!(
        to_html_with_options(
            r###"Note![^0][^1][^2][^3][^4][^5][^6][^7][^8][^9][^10]

[^0]: alpha

[^1]: bravo

[^2]: charlie
    indented delta

[^3]:    echo

[^4]:     foxtrot

[^5]:> golf

[^6]:    > hotel

[^7]:     > india

[^8]: # juliett

[^9]: ---

[^10]:- - - kilo
"###,
            &Options::gfm()
        ),
        r##"<p>Note!<sup><a href="#user-content-fn-0" id="user-content-fnref-0" data-footnote-ref="" aria-describedby="footnote-label">1</a></sup><sup><a href="#user-content-fn-1" id="user-content-fnref-1" data-footnote-ref="" aria-describedby="footnote-label">2</a></sup><sup><a href="#user-content-fn-2" id="user-content-fnref-2" data-footnote-ref="" aria-describedby="footnote-label">3</a></sup><sup><a href="#user-content-fn-3" id="user-content-fnref-3" data-footnote-ref="" aria-describedby="footnote-label">4</a></sup><sup><a href="#user-content-fn-4" id="user-content-fnref-4" data-footnote-ref="" aria-describedby="footnote-label">5</a></sup><sup><a href="#user-content-fn-5" id="user-content-fnref-5" data-footnote-ref="" aria-describedby="footnote-label">6</a></sup><sup><a href="#user-content-fn-6" id="user-content-fnref-6" data-footnote-ref="" aria-describedby="footnote-label">7</a></sup><sup><a href="#user-content-fn-7" id="user-content-fnref-7" data-footnote-ref="" aria-describedby="footnote-label">8</a></sup><sup><a href="#user-content-fn-8" id="user-content-fnref-8" data-footnote-ref="" aria-describedby="footnote-label">9</a></sup><sup><a href="#user-content-fn-9" id="user-content-fnref-9" data-footnote-ref="" aria-describedby="footnote-label">10</a></sup><sup><a href="#user-content-fn-10" id="user-content-fnref-10" data-footnote-ref="" aria-describedby="footnote-label">11</a></sup></p>
<section data-footnotes="" class="footnotes"><h2 id="footnote-label" class="sr-only">Footnotes</h2>
<ol>
<li id="user-content-fn-0">
<p>alpha <a href="#user-content-fnref-0" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a></p>
</li>
<li id="user-content-fn-1">
<p>bravo <a href="#user-content-fnref-1" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a></p>
</li>
<li id="user-content-fn-2">
<p>charlie
indented delta <a href="#user-content-fnref-2" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a></p>
</li>
<li id="user-content-fn-3">
<p>echo <a href="#user-content-fnref-3" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a></p>
</li>
<li id="user-content-fn-4">
<p>foxtrot <a href="#user-content-fnref-4" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a></p>
</li>
<li id="user-content-fn-5">
<blockquote>
<p>golf</p>
</blockquote>
<a href="#user-content-fnref-5" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a>
</li>
<li id="user-content-fn-6">
<blockquote>
<p>hotel</p>
</blockquote>
<a href="#user-content-fnref-6" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a>
</li>
<li id="user-content-fn-7">
<blockquote>
<p>india</p>
</blockquote>
<a href="#user-content-fnref-7" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a>
</li>
<li id="user-content-fn-8">
<h1>juliett</h1>
<a href="#user-content-fnref-8" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a>
</li>
<li id="user-content-fn-9">
<hr />
<a href="#user-content-fnref-9" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a>
</li>
<li id="user-content-fn-10">
<ul>
<li>
<ul>
<li>
<ul>
<li>kilo</li>
</ul>
</li>
</ul>
</li>
</ul>
<a href="#user-content-fnref-10" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a>
</li>
</ol>
</section>
"##,
        "should match definitions like GitHub"
    );

    assert_eq!(
        to_html_with_options(
            r###"Call[^1][^1]

[^1]: Recursion[^1][^1]
"###,
            &Options::gfm()
        ),
        r##"<p>Call<sup><a href="#user-content-fn-1" id="user-content-fnref-1" data-footnote-ref="" aria-describedby="footnote-label">1</a></sup><sup><a href="#user-content-fn-1" id="user-content-fnref-1-2" data-footnote-ref="" aria-describedby="footnote-label">1</a></sup></p>
<section data-footnotes="" class="footnotes"><h2 id="footnote-label" class="sr-only">Footnotes</h2>
<ol>
<li id="user-content-fn-1">
<p>Recursion<sup><a href="#user-content-fn-1" id="user-content-fnref-1-3" data-footnote-ref="" aria-describedby="footnote-label">1</a></sup><sup><a href="#user-content-fn-1" id="user-content-fnref-1-4" data-footnote-ref="" aria-describedby="footnote-label">1</a></sup> <a href="#user-content-fnref-1" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a> <a href="#user-content-fnref-1-2" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩<sup>2</sup></a> <a href="#user-content-fnref-1-3" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩<sup>3</sup></a> <a href="#user-content-fnref-1-4" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩<sup>4</sup></a></p>
</li>
</ol>
</section>
"##,
        "should match duplicate calls and recursion like GitHub"
    );

    assert_eq!(
        to_html_with_options(
            r###"Call[^1]

[^1]: a

[^1]: b
"###,
            &Options::gfm()
        ),
        r##"<p>Call<sup><a href="#user-content-fn-1" id="user-content-fnref-1" data-footnote-ref="" aria-describedby="footnote-label">1</a></sup></p>
<section data-footnotes="" class="footnotes"><h2 id="footnote-label" class="sr-only">Footnotes</h2>
<ol>
<li id="user-content-fn-1">
<p>a <a href="#user-content-fnref-1" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a></p>
</li>
</ol>
</section>
"##,
        "should match duplicate definitions like GitHub"
    );

    // Note:
    // * GH “supports” footnotes inside links.
    //   This breaks an HTML parser, as it is not allowed.
    //   See: <https://github.com/github/cmark-gfm/issues/275>
    //   CommonMark has mechanisms in place to prevent links in links.
    //   These mechanisms are in place here too.
    // * GH counts the call in the image's alternative text, which renders nothing of it, so it
    //   gives `4` an entry whose back reference leads nowhere. Here only rendered calls count
    //   (#225).
    assert_eq!(
        to_html_with_options(
            r###"*emphasis[^1]*

**strong[^2]**

`code[^3]`

![image[^4]](#)

[link[^5]](#)

[^1]: a

[^2]: b

[^3]: c

[^4]: d

[^5]: e
"###,
            &Options::gfm()
        ),
        r##"<p><em>emphasis<sup><a href="#user-content-fn-1" id="user-content-fnref-1" data-footnote-ref="" aria-describedby="footnote-label">1</a></sup></em></p>
<p><strong>strong<sup><a href="#user-content-fn-2" id="user-content-fnref-2" data-footnote-ref="" aria-describedby="footnote-label">2</a></sup></strong></p>
<p><code>code[^3]</code></p>
<p><img src="#" alt="image" /></p>
<p>[link<sup><a href="#user-content-fn-5" id="user-content-fnref-5" data-footnote-ref="" aria-describedby="footnote-label">3</a></sup>](#)</p>
<section data-footnotes="" class="footnotes"><h2 id="footnote-label" class="sr-only">Footnotes</h2>
<ol>
<li id="user-content-fn-1">
<p>a <a href="#user-content-fnref-1" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a></p>
</li>
<li id="user-content-fn-2">
<p>b <a href="#user-content-fnref-2" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a></p>
</li>
<li id="user-content-fn-5">
<p>e <a href="#user-content-fnref-5" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a></p>
</li>
</ol>
</section>
"##,
        "should match footnotes in constructs like GitHub (without the bugs)"
    );

    assert_eq!(
        to_html_with_options(
            r###"What are these![^1], ![^2][], and ![this][^3].

[^1]: a

[^2]: b

[^3]: c
"###,
            &Options::gfm()
        ),
        r##"<p>What are these!<sup><a href="#user-content-fn-1" id="user-content-fnref-1" data-footnote-ref="" aria-describedby="footnote-label">1</a></sup>, !<sup><a href="#user-content-fn-2" id="user-content-fnref-2" data-footnote-ref="" aria-describedby="footnote-label">2</a></sup>[], and ![this]<sup><a href="#user-content-fn-3" id="user-content-fnref-3" data-footnote-ref="" aria-describedby="footnote-label">3</a></sup>.</p>
<section data-footnotes="" class="footnotes"><h2 id="footnote-label" class="sr-only">Footnotes</h2>
<ol>
<li id="user-content-fn-1">
<p>a <a href="#user-content-fnref-1" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a></p>
</li>
<li id="user-content-fn-2">
<p>b <a href="#user-content-fnref-2" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a></p>
</li>
<li id="user-content-fn-3">
<p>c <a href="#user-content-fnref-3" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a></p>
</li>
</ol>
</section>
"##,
        "should match images/footnotes like GitHub"
    );

    assert_eq!(
        to_html_with_options(
            r###"[^0][^1][^2][^3][^4][^5]

[^0]: Paragraph
…continuation
[^1]: Another
[^2]: Paragraph
…continuation
# Heading
[^3]: Paragraph
…continuation
    “code”, which is paragraphs…

    …because of the indent!
[^4]: Paragraph
…continuation
> block quote
[^5]: Paragraph
…continuation
*   list
"###,
            &Options::gfm()
        ),
        r##"<p><sup><a href="#user-content-fn-0" id="user-content-fnref-0" data-footnote-ref="" aria-describedby="footnote-label">1</a></sup><sup><a href="#user-content-fn-1" id="user-content-fnref-1" data-footnote-ref="" aria-describedby="footnote-label">2</a></sup><sup><a href="#user-content-fn-2" id="user-content-fnref-2" data-footnote-ref="" aria-describedby="footnote-label">3</a></sup><sup><a href="#user-content-fn-3" id="user-content-fnref-3" data-footnote-ref="" aria-describedby="footnote-label">4</a></sup><sup><a href="#user-content-fn-4" id="user-content-fnref-4" data-footnote-ref="" aria-describedby="footnote-label">5</a></sup><sup><a href="#user-content-fn-5" id="user-content-fnref-5" data-footnote-ref="" aria-describedby="footnote-label">6</a></sup></p>
<h1>Heading</h1>
<blockquote>
<p>block quote</p>
</blockquote>
<ul>
<li>list</li>
</ul>
<section data-footnotes="" class="footnotes"><h2 id="footnote-label" class="sr-only">Footnotes</h2>
<ol>
<li id="user-content-fn-0">
<p>Paragraph
…continuation <a href="#user-content-fnref-0" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a></p>
</li>
<li id="user-content-fn-1">
<p>Another <a href="#user-content-fnref-1" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a></p>
</li>
<li id="user-content-fn-2">
<p>Paragraph
…continuation <a href="#user-content-fnref-2" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a></p>
</li>
<li id="user-content-fn-3">
<p>Paragraph
…continuation
“code”, which is paragraphs…</p>
<p>…because of the indent! <a href="#user-content-fnref-3" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a></p>
</li>
<li id="user-content-fn-4">
<p>Paragraph
…continuation <a href="#user-content-fnref-4" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a></p>
</li>
<li id="user-content-fn-5">
<p>Paragraph
…continuation <a href="#user-content-fnref-5" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a></p>
</li>
</ol>
</section>
"##,
        "should match interrupt like GitHub"
    );

    assert_eq!(
        to_html_with_options(
            r###"What are these[^1], [^2][], and [this][^3].

[^1]: a

[^2]: b

[^3]: c
"###,
            &Options::gfm()
        ),
        r##"<p>What are these<sup><a href="#user-content-fn-1" id="user-content-fnref-1" data-footnote-ref="" aria-describedby="footnote-label">1</a></sup>, <sup><a href="#user-content-fn-2" id="user-content-fnref-2" data-footnote-ref="" aria-describedby="footnote-label">2</a></sup>[], and [this]<sup><a href="#user-content-fn-3" id="user-content-fnref-3" data-footnote-ref="" aria-describedby="footnote-label">3</a></sup>.</p>
<section data-footnotes="" class="footnotes"><h2 id="footnote-label" class="sr-only">Footnotes</h2>
<ol>
<li id="user-content-fn-1">
<p>a <a href="#user-content-fnref-1" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a></p>
</li>
<li id="user-content-fn-2">
<p>b <a href="#user-content-fnref-2" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a></p>
</li>
<li id="user-content-fn-3">
<p>c <a href="#user-content-fnref-3" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a></p>
</li>
</ol>
</section>
"##,
        "should match links/footnotes like GitHub"
    );

    assert_eq!(
        to_html_with_options(
            r###"[^1][^2][^3][^4]

[^1]: Paragraph


# Heading


[^2]: Paragraph


    “code”, which is paragraphs…


    …because of the indent!


[^3]: Paragraph


> block quote


[^4]: Paragraph


- list
"###,
            &Options::gfm()
        ),
        r##"<p><sup><a href="#user-content-fn-1" id="user-content-fnref-1" data-footnote-ref="" aria-describedby="footnote-label">1</a></sup><sup><a href="#user-content-fn-2" id="user-content-fnref-2" data-footnote-ref="" aria-describedby="footnote-label">2</a></sup><sup><a href="#user-content-fn-3" id="user-content-fnref-3" data-footnote-ref="" aria-describedby="footnote-label">3</a></sup><sup><a href="#user-content-fn-4" id="user-content-fnref-4" data-footnote-ref="" aria-describedby="footnote-label">4</a></sup></p>
<h1>Heading</h1>
<blockquote>
<p>block quote</p>
</blockquote>
<ul>
<li>list</li>
</ul>
<section data-footnotes="" class="footnotes"><h2 id="footnote-label" class="sr-only">Footnotes</h2>
<ol>
<li id="user-content-fn-1">
<p>Paragraph <a href="#user-content-fnref-1" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a></p>
</li>
<li id="user-content-fn-2">
<p>Paragraph</p>
<p>“code”, which is paragraphs…</p>
<p>…because of the indent! <a href="#user-content-fnref-2" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a></p>
</li>
<li id="user-content-fn-3">
<p>Paragraph <a href="#user-content-fnref-3" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a></p>
</li>
<li id="user-content-fn-4">
<p>Paragraph <a href="#user-content-fnref-4" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a></p>
</li>
</ol>
</section>
"##,
        "should match many blank lines/no indent like GitHub"
    );

    assert_eq!(
        to_html_with_options(
            r###"[^1][^2][^3][^4]

[^1]: Paragraph


    # Heading


[^2]: Paragraph


        code


        more code


[^3]: Paragraph


    > block quote


[^4]: Paragraph


    - list
"###,
            &Options::gfm()
        ),
        r##"<p><sup><a href="#user-content-fn-1" id="user-content-fnref-1" data-footnote-ref="" aria-describedby="footnote-label">1</a></sup><sup><a href="#user-content-fn-2" id="user-content-fnref-2" data-footnote-ref="" aria-describedby="footnote-label">2</a></sup><sup><a href="#user-content-fn-3" id="user-content-fnref-3" data-footnote-ref="" aria-describedby="footnote-label">3</a></sup><sup><a href="#user-content-fn-4" id="user-content-fnref-4" data-footnote-ref="" aria-describedby="footnote-label">4</a></sup></p>
<section data-footnotes="" class="footnotes"><h2 id="footnote-label" class="sr-only">Footnotes</h2>
<ol>
<li id="user-content-fn-1">
<p>Paragraph</p>
<h1>Heading</h1>
<a href="#user-content-fnref-1" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a>
</li>
<li id="user-content-fn-2">
<p>Paragraph</p>
<pre><code>code


more code
</code></pre>
<a href="#user-content-fnref-2" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a>
</li>
<li id="user-content-fn-3">
<p>Paragraph</p>
<blockquote>
<p>block quote</p>
</blockquote>
<a href="#user-content-fnref-3" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a>
</li>
<li id="user-content-fn-4">
<p>Paragraph</p>
<ul>
<li>list</li>
</ul>
<a href="#user-content-fnref-4" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a>
</li>
</ol>
</section>
"##,
        "should match many blank lines like GitHub"
    );

    assert_eq!(
        to_html_with_options(
            r###"Note![^1][^2][^3][^4]

- [^1]: Paragraph

> [^2]: Paragraph

[^3]: [^4]: Paragraph
"###,
            &Options::gfm()
        ),
        r##"<p>Note!<sup><a href="#user-content-fn-1" id="user-content-fnref-1" data-footnote-ref="" aria-describedby="footnote-label">1</a></sup><sup><a href="#user-content-fn-2" id="user-content-fnref-2" data-footnote-ref="" aria-describedby="footnote-label">2</a></sup><sup><a href="#user-content-fn-3" id="user-content-fnref-3" data-footnote-ref="" aria-describedby="footnote-label">3</a></sup><sup><a href="#user-content-fn-4" id="user-content-fnref-4" data-footnote-ref="" aria-describedby="footnote-label">4</a></sup></p>
<ul>
<li></li>
</ul>
<blockquote>
</blockquote>
<section data-footnotes="" class="footnotes"><h2 id="footnote-label" class="sr-only">Footnotes</h2>
<ol>
<li id="user-content-fn-1">
<p>Paragraph <a href="#user-content-fnref-1" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a></p>
</li>
<li id="user-content-fn-2">
<p>Paragraph <a href="#user-content-fnref-2" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a></p>
</li>
<li id="user-content-fn-3">
<a href="#user-content-fnref-3" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a>
</li>
<li id="user-content-fn-4">
<p>Paragraph <a href="#user-content-fnref-4" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a></p>
</li>
</ol>
</section>
"##,
        "should match nest like GitHub"
    );

    assert_eq!(
        to_html_with_options(
            r###"[^1][^2][^3][^4]

[^1]: Paragraph

# Heading

[^2]: Paragraph

    “code”, which is paragraphs…

    …because of the indent!

[^3]: Paragraph

> block quote

[^4]: Paragraph

- list
"###,
            &Options::gfm()
        ),
        r##"<p><sup><a href="#user-content-fn-1" id="user-content-fnref-1" data-footnote-ref="" aria-describedby="footnote-label">1</a></sup><sup><a href="#user-content-fn-2" id="user-content-fnref-2" data-footnote-ref="" aria-describedby="footnote-label">2</a></sup><sup><a href="#user-content-fn-3" id="user-content-fnref-3" data-footnote-ref="" aria-describedby="footnote-label">3</a></sup><sup><a href="#user-content-fn-4" id="user-content-fnref-4" data-footnote-ref="" aria-describedby="footnote-label">4</a></sup></p>
<h1>Heading</h1>
<blockquote>
<p>block quote</p>
</blockquote>
<ul>
<li>list</li>
</ul>
<section data-footnotes="" class="footnotes"><h2 id="footnote-label" class="sr-only">Footnotes</h2>
<ol>
<li id="user-content-fn-1">
<p>Paragraph <a href="#user-content-fnref-1" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a></p>
</li>
<li id="user-content-fn-2">
<p>Paragraph</p>
<p>“code”, which is paragraphs…</p>
<p>…because of the indent! <a href="#user-content-fnref-2" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a></p>
</li>
<li id="user-content-fn-3">
<p>Paragraph <a href="#user-content-fnref-3" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a></p>
</li>
<li id="user-content-fn-4">
<p>Paragraph <a href="#user-content-fnref-4" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a></p>
</li>
</ol>
</section>
"##,
        "should match normal blank lines/no indent like GitHub"
    );

    assert_eq!(
        to_html_with_options(
            r###"[^1][^2][^3][^4]

[^1]: Paragraph

    # Heading

[^2]: Paragraph

        code

        more code

[^3]: Paragraph

    > block quote

[^4]: Paragraph

    - list
"###,
            &Options::gfm()
        ),
        r##"<p><sup><a href="#user-content-fn-1" id="user-content-fnref-1" data-footnote-ref="" aria-describedby="footnote-label">1</a></sup><sup><a href="#user-content-fn-2" id="user-content-fnref-2" data-footnote-ref="" aria-describedby="footnote-label">2</a></sup><sup><a href="#user-content-fn-3" id="user-content-fnref-3" data-footnote-ref="" aria-describedby="footnote-label">3</a></sup><sup><a href="#user-content-fn-4" id="user-content-fnref-4" data-footnote-ref="" aria-describedby="footnote-label">4</a></sup></p>
<section data-footnotes="" class="footnotes"><h2 id="footnote-label" class="sr-only">Footnotes</h2>
<ol>
<li id="user-content-fn-1">
<p>Paragraph</p>
<h1>Heading</h1>
<a href="#user-content-fnref-1" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a>
</li>
<li id="user-content-fn-2">
<p>Paragraph</p>
<pre><code>code

more code
</code></pre>
<a href="#user-content-fnref-2" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a>
</li>
<li id="user-content-fn-3">
<p>Paragraph</p>
<blockquote>
<p>block quote</p>
</blockquote>
<a href="#user-content-fnref-3" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a>
</li>
<li id="user-content-fn-4">
<p>Paragraph</p>
<ul>
<li>list</li>
</ul>
<a href="#user-content-fnref-4" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a>
</li>
</ol>
</section>
"##,
        "should match normal blank lines like GitHub"
    );

    assert_eq!(
        to_html_with_options(
            r###"Here is a footnote reference,[^1] and another.[^longnote]

[^1]: Here is the footnote.

[^longnote]: Here’s one with multiple blocks.

    Subsequent paragraphs are indented to show that they
belong to the previous footnote.

        { some.code }

    The whole paragraph can be indented, or just the first
    line.  In this way, multi-paragraph footnotes work like
    multi-paragraph list items.

This paragraph won’t be part of the note, because it
isn’t indented.
"###,
            &Options::gfm()
        ),
        r##"<p>Here is a footnote reference,<sup><a href="#user-content-fn-1" id="user-content-fnref-1" data-footnote-ref="" aria-describedby="footnote-label">1</a></sup> and another.<sup><a href="#user-content-fn-longnote" id="user-content-fnref-longnote" data-footnote-ref="" aria-describedby="footnote-label">2</a></sup></p>
<p>This paragraph won’t be part of the note, because it
isn’t indented.</p>
<section data-footnotes="" class="footnotes"><h2 id="footnote-label" class="sr-only">Footnotes</h2>
<ol>
<li id="user-content-fn-1">
<p>Here is the footnote. <a href="#user-content-fnref-1" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a></p>
</li>
<li id="user-content-fn-longnote">
<p>Here’s one with multiple blocks.</p>
<p>Subsequent paragraphs are indented to show that they
belong to the previous footnote.</p>
<pre><code>{ some.code }
</code></pre>
<p>The whole paragraph can be indented, or just the first
line.  In this way, multi-paragraph footnotes work like
multi-paragraph list items. <a href="#user-content-fnref-longnote" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a></p>
</li>
</ol>
</section>
"##,
        "should match pandoc like GitHub"
    );

    assert_eq!(
        to_html_with_options(
            r###"Call[^1][^2][^3][^4][^5][^6][^7][^8][^9][^10][^11][^12].

     [^1]: 5

    [^2]: 4

   [^3]: 3

  [^4]: 2

 [^5]: 1

[^6]: 0

***

   [^7]: 3

     5

   [^8]: 3

    4

   [^9]: 3

   3

  [^10]: 2

     5

  [^11]: 2

    4

  [^12]: 2

   3
"###,
            &Options::gfm()
        ),
        r##"<p>Call[^1][^2]<sup><a href="#user-content-fn-3" id="user-content-fnref-3" data-footnote-ref="" aria-describedby="footnote-label">1</a></sup><sup><a href="#user-content-fn-4" id="user-content-fnref-4" data-footnote-ref="" aria-describedby="footnote-label">2</a></sup><sup><a href="#user-content-fn-5" id="user-content-fnref-5" data-footnote-ref="" aria-describedby="footnote-label">3</a></sup><sup><a href="#user-content-fn-6" id="user-content-fnref-6" data-footnote-ref="" aria-describedby="footnote-label">4</a></sup><sup><a href="#user-content-fn-7" id="user-content-fnref-7" data-footnote-ref="" aria-describedby="footnote-label">5</a></sup><sup><a href="#user-content-fn-8" id="user-content-fnref-8" data-footnote-ref="" aria-describedby="footnote-label">6</a></sup><sup><a href="#user-content-fn-9" id="user-content-fnref-9" data-footnote-ref="" aria-describedby="footnote-label">7</a></sup><sup><a href="#user-content-fn-10" id="user-content-fnref-10" data-footnote-ref="" aria-describedby="footnote-label">8</a></sup><sup><a href="#user-content-fn-11" id="user-content-fnref-11" data-footnote-ref="" aria-describedby="footnote-label">9</a></sup><sup><a href="#user-content-fn-12" id="user-content-fnref-12" data-footnote-ref="" aria-describedby="footnote-label">10</a></sup>.</p>
<pre><code> [^1]: 5

[^2]: 4
</code></pre>
<hr />
<p>3</p>
<p>3</p>
<section data-footnotes="" class="footnotes"><h2 id="footnote-label" class="sr-only">Footnotes</h2>
<ol>
<li id="user-content-fn-3">
<p>3 <a href="#user-content-fnref-3" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a></p>
</li>
<li id="user-content-fn-4">
<p>2 <a href="#user-content-fnref-4" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a></p>
</li>
<li id="user-content-fn-5">
<p>1 <a href="#user-content-fnref-5" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a></p>
</li>
<li id="user-content-fn-6">
<p>0 <a href="#user-content-fnref-6" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a></p>
</li>
<li id="user-content-fn-7">
<p>3</p>
<p>5 <a href="#user-content-fnref-7" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a></p>
</li>
<li id="user-content-fn-8">
<p>3</p>
<p>4 <a href="#user-content-fnref-8" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a></p>
</li>
<li id="user-content-fn-9">
<p>3 <a href="#user-content-fnref-9" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a></p>
</li>
<li id="user-content-fn-10">
<p>2</p>
<p>5 <a href="#user-content-fnref-10" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a></p>
</li>
<li id="user-content-fn-11">
<p>2</p>
<p>4 <a href="#user-content-fnref-11" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a></p>
</li>
<li id="user-content-fn-12">
<p>2 <a href="#user-content-fnref-12" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a></p>
</li>
</ol>
</section>
"##,
        "should match prefix before like GitHub"
    );

    assert_eq!(
        to_html_with_options(
            r###"Call[^1][^2][^3][^4][^5][^6][^7][^8][^9].

[^1]: a

        8

[^2]: a

       7

[^3]: a

      6

[^4]: a

     5

[^5]: a

    4

[^6]: a

   3

[^7]: a

  2

[^8]: a

 1

[^9]: a

0
"###,
            &Options::gfm()
        ),
        r##"<p>Call<sup><a href="#user-content-fn-1" id="user-content-fnref-1" data-footnote-ref="" aria-describedby="footnote-label">1</a></sup><sup><a href="#user-content-fn-2" id="user-content-fnref-2" data-footnote-ref="" aria-describedby="footnote-label">2</a></sup><sup><a href="#user-content-fn-3" id="user-content-fnref-3" data-footnote-ref="" aria-describedby="footnote-label">3</a></sup><sup><a href="#user-content-fn-4" id="user-content-fnref-4" data-footnote-ref="" aria-describedby="footnote-label">4</a></sup><sup><a href="#user-content-fn-5" id="user-content-fnref-5" data-footnote-ref="" aria-describedby="footnote-label">5</a></sup><sup><a href="#user-content-fn-6" id="user-content-fnref-6" data-footnote-ref="" aria-describedby="footnote-label">6</a></sup><sup><a href="#user-content-fn-7" id="user-content-fnref-7" data-footnote-ref="" aria-describedby="footnote-label">7</a></sup><sup><a href="#user-content-fn-8" id="user-content-fnref-8" data-footnote-ref="" aria-describedby="footnote-label">8</a></sup><sup><a href="#user-content-fn-9" id="user-content-fnref-9" data-footnote-ref="" aria-describedby="footnote-label">9</a></sup>.</p>
<p>3</p>
<p>2</p>
<p>1</p>
<p>0</p>
<section data-footnotes="" class="footnotes"><h2 id="footnote-label" class="sr-only">Footnotes</h2>
<ol>
<li id="user-content-fn-1">
<p>a</p>
<pre><code>8
</code></pre>
<a href="#user-content-fnref-1" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a>
</li>
<li id="user-content-fn-2">
<p>a</p>
<p>7 <a href="#user-content-fnref-2" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a></p>
</li>
<li id="user-content-fn-3">
<p>a</p>
<p>6 <a href="#user-content-fnref-3" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a></p>
</li>
<li id="user-content-fn-4">
<p>a</p>
<p>5 <a href="#user-content-fnref-4" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a></p>
</li>
<li id="user-content-fn-5">
<p>a</p>
<p>4 <a href="#user-content-fnref-5" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a></p>
</li>
<li id="user-content-fn-6">
<p>a <a href="#user-content-fnref-6" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a></p>
</li>
<li id="user-content-fn-7">
<p>a <a href="#user-content-fnref-7" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a></p>
</li>
<li id="user-content-fn-8">
<p>a <a href="#user-content-fnref-8" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a></p>
</li>
<li id="user-content-fn-9">
<p>a <a href="#user-content-fnref-9" data-footnote-backref="" aria-label="Back to content" class="data-footnote-backref">↩</a></p>
</li>
</ol>
</section>
"##,
        "should match prefix like GitHub"
    );

    assert_eq!(
        to_html_with_options(
            r###"Here is a short reference,[1], a collapsed one,[2][], and a full [one][3].

[1]: a

[2]: b

[3]: c
"###,
            &Options::gfm()
        ),
        r#"<p>Here is a short reference,<a href="a">1</a>, a collapsed one,<a href="b">2</a>, and a full <a href="c">one</a>.</p>
"#,
        "should match references and definitions like GitHub"
    );

    assert_eq!(
        parse_fixture("[^a]: b\n\tc\n\nd [^a] e.", &ParseOptions::gfm())?,
        Node::Root(Root {
            children: vec![
                Node::FootnoteDefinition(FootnoteDefinition {
                    children: vec![Node::Paragraph(Paragraph {
                        children: vec![Node::Text(Text {
                            value: "b\nc".into(),
                            position: Some(Position::new(1, 7, 6, 2, 6, 10))
                        })],
                        position: Some(Position::new(1, 7, 6, 2, 6, 10))
                    })],
                    identifier: "a".into(),
                    label: Some("a".into()),
                    position: Some(Position::new(1, 1, 0, 3, 1, 11))
                }),
                Node::Paragraph(Paragraph {
                    children: vec![
                        Node::Text(Text {
                            value: "d ".into(),
                            position: Some(Position::new(4, 1, 12, 4, 3, 14))
                        }),
                        Node::FootnoteReference(FootnoteReference {
                            identifier: "a".into(),
                            label: Some("a".into()),
                            position: Some(Position::new(4, 3, 14, 4, 7, 18))
                        }),
                        Node::Text(Text {
                            value: " e.".into(),
                            position: Some(Position::new(4, 7, 18, 4, 10, 21))
                        })
                    ],
                    position: Some(Position::new(4, 1, 12, 4, 10, 21))
                })
            ],
            position: Some(Position::new(1, 1, 0, 4, 10, 21))
        }),
        "should support GFM footnotes as `FootnoteDefinition`, `FootnoteReference`s in mdast"
    );

    Ok(())
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn nesting_footnote_definitions_is_linear() {
    // A footnote definition cannot start in a heading or an image. The HTML renderer and the document builder count the open headings and images rather than looking through every open container at each start, which made a deep nest of footnote definitions quadratic (#171).
    assert_linear("to_html", 1 << 9, |size| {
        let source = "- [^1]: ".repeat(size);
        timed(|| {
            to_html(&source);
        })
    });
    assert_linear("Document::parse", 1 << 9, |size| {
        let source = "- [^1]: ".repeat(size);
        timed(|| {
            Document::parse(source.as_str(), &ParseOptions::default()).unwrap();
        })
    });
}

/// A footnote call in a footnote definition counts once that definition is known to bind its
/// identifier, in the order of the calls, and one in a copy, a later definition of the
/// identifier, which renders nothing, counts for nothing (#225). Nor does a call in an image's
/// alternative text, which renders nothing of it.
#[test]
fn calls_in_copies_count_for_nothing() {
    let strip = |html: String| {
        html.replace(" data-footnote-ref=\"\" aria-describedby=\"footnote-label\"", "")
            .replace(
                " data-footnote-backref=\"\" aria-label=\"Back to content\" class=\"data-footnote-backref\"",
                "",
            )
    };
    // The copy's call to `b` would make it the first footnote, and give it a second back
    // reference to a call that is not shown.
    assert_eq!(
        strip(to_html("[^a]: x\n\n[^a]: y [^b]\n\n[^c] [^b]\n\n[^b]: b\n[^c]: c\n")),
        "<p><sup><a href=\"#user-content-fn-c\" id=\"user-content-fnref-c\">1</a></sup> <sup><a href=\"#user-content-fn-b\" id=\"user-content-fnref-b\">2</a></sup></p>\n<section data-footnotes=\"\" class=\"footnotes\"><h2 id=\"footnote-label\" class=\"sr-only\">Footnotes</h2>\n<ol>\n<li id=\"user-content-fn-c\">\n<p>c <a href=\"#user-content-fnref-c\">↩</a></p>\n</li>\n<li id=\"user-content-fn-b\">\n<p>b <a href=\"#user-content-fnref-b\">↩</a></p>\n</li>\n</ol>\n</section>\n"
    );
    // A definition is a copy when one of its identifier nested in it ends first, which is known
    // only once it ends, after its calls: the outer `a`'s call to `b` counts for nothing, and the
    // inner one's does.
    let html = strip(to_html(
        "x [^a]\n\n[^a]: outer [^b]\n\n    [^a]: inner [^b] ![i [^b]](/u)\n\n[^b]: b\n",
    ));
    assert!(html.contains("<p>inner <sup><a href=\"#user-content-fn-b\" id=\"user-content-fnref-b\">2</a></sup> <img src=\"/u\" alt=\"i \" /> <a href=\"#user-content-fnref-a\">↩</a></p>"), "{}", html);
    // Neither the image's call nor the outer copy's is a second call of `b`.
    assert!(!html.contains("fnref-b-2"), "{}", html);
}

/// A footnote call in an image's alternative text, which renders only text, counts for nothing:
/// it numbers no footnote, has no back reference and renders no definition, so that no back
/// reference leads to an anchor that is not rendered, as cmark-gfm's does (#225).
#[test]
fn calls_in_alternative_text_count_for_nothing() {
    let html = to_html("x ![a [^B]](/i) [^B]\n\n[^B]: b\n");
    assert!(html.contains("<img src=\"/i\" alt=\"a \" />"), "{}", html);
    assert!(
        html.contains("id=\"user-content-fnref-b\"") && !html.contains("fnref-b-2"),
        "{}",
        html
    );
    assert_eq!(
        to_html("x ![a [^B]](/i)\n\n[^B]: b\n"),
        "<p>x <img src=\"/i\" alt=\"a \" /></p>\n"
    );
    // Nor does one in a footnote definition's image, or a link's image, nested or in a heading.
    for source in [
        "x [^a]\n\n[^a]: a ![i [^b]](/u)\n\n[^b]: b\n",
        "x [![i [^b]](/u)](/v)\n\n[^b]: b\n",
        "# x ![i ![j [^b]](/w)](/u)\n\n[^b]: b\n",
    ] {
        let html = to_html(source);
        assert!(!html.contains("fn-b"), "{:?}: {}", source, html);
    }
    // A call after one in alternative text is the first of its footnote.
    let html = to_html("![i [^a]](/u) [^b]\n\n[^a]: a\n\n[^b]: b\n");
    assert!(
        html.contains("id=\"user-content-fnref-b\" data-footnote-ref=\"\" aria-describedby=\"footnote-label\">1</a>")
            && !html.contains("fn-a"),
        "{}",
        html
    );
}

/// Only rendered footnote calls count: none in a footnote definition that no rendered call
/// binds, as one that only calls itself, or two that only call each other. A call in a
/// definition that a later call binds counts in its place in the document, so the output after
/// that definition waits for the call, and keeps the numbers of a document without such
/// definitions (#225).
#[test]
fn calls_in_footnote_definitions_nothing_calls_count_for_nothing() {
    let strip = |html: String| {
        html.replace(" data-footnote-ref=\"\" aria-describedby=\"footnote-label\"", "")
            .replace(
                " data-footnote-backref=\"\" aria-label=\"Back to content\" class=\"data-footnote-backref\"",
                "",
            )
    };
    assert_eq!(to_html("[^b]: b [^b]\n"), "");
    assert_eq!(to_html("[^a]: a [^b]\n\n[^b]: b [^a]\n"), "");
    // `c` is called only from `b`, which nothing calls, so it gets no entry, and `a` has one
    // back reference.
    let html = strip(to_html(
        "x [^a]\n\n[^a]: a\n\n[^b]: b [^a] [^c]\n\n[^c]: c\n",
    ));
    assert!(
        !html.contains("fn-c") && !html.contains("fnref-a-2"),
        "{}",
        html
    );
    // `a` calls `b` before `p` does, and `q` calls `a` after, so `b` is the first footnote and
    // `p`'s call its second, in a heading too, as in the source; the call in the image's
    // alternative text, which renders nothing of it, counts for nothing.
    let html = strip(to_html(
        "[^a]: x [^b]\n\n# p [^b] ![i [^b]](/u)\n\nq [^a]\n\n[^b]: b\n",
    ));
    assert!(
        html.starts_with("<h1>p <sup><a href=\"#user-content-fn-b\" id=\"user-content-fnref-b-2\">1</a></sup> <img src=\"/u\" alt=\"i \" /></h1>\n<p>q <sup><a href=\"#user-content-fn-a\" id=\"user-content-fnref-a\">2</a></sup></p>"),
        "{}",
        html
    );
    assert!(
        html.contains(
            "<p>x <sup><a href=\"#user-content-fn-b\" id=\"user-content-fnref-b\">1</a></sup>"
        ),
        "{}",
        html
    );
    assert!(
        html.contains("<a href=\"#user-content-fnref-b-2\">↩<sup>2</sup></a>")
            && !html.contains("fnref-b-3"),
        "{}",
        html
    );
    // Released when a definition ends with none waiting: `c` comes after `a` is called.
    let html = strip(to_html(
        "[^a]: x [^b]\n\nq [^a]\n\n[^c]: c\n\nr [^c] [^b]\n\n[^b]: b\n",
    ));
    assert!(html.starts_with("<p>q <sup><a href=\"#user-content-fn-a\" id=\"user-content-fnref-a\">2</a></sup></p>\n<p>r <sup><a href=\"#user-content-fn-c\" id=\"user-content-fnref-c\">3</a></sup> <sup><a href=\"#user-content-fn-b\" id=\"user-content-fnref-b-2\">1</a></sup></p>"), "{}", html);
}

#[test]
fn footnote_calls_are_read_where_no_link_forms() {
    // As in cmark-gfm, a footnote call is read only where no link forms after its `]`: an inline
    // link, or a full reference to a label that binds, makes the brackets a link's text, as GitHub
    // reads them, in and out of tables (#373). The HTML is cmark-gfm's, but for the markup of
    // footnote calls and the section of footnotes, which is left out.
    for (input, html) in [
        ("[^n][ab]", "<p><a href=\"/u\">^n</a></p>\n"),
        ("[^n][AB]", "<p><a href=\"/u\">^n</a></p>\n"),
        ("[^n][ab\n]", "<p><a href=\"/u\">^n</a></p>\n"),
        ("[^ n][ab]", "<p><a href=\"/u\">^ n</a></p>\n"),
        ("[^n](u)", "<p><a href=\"u\">^n</a></p>\n"),
        ("![^n][ab]", "<p>!<a href=\"/u\">^n</a></p>\n"),
        ("![^n](u)", "<p>!<a href=\"u\">^n</a></p>\n"),
        ("*[^n][ab]*", "<p><em><a href=\"/u\">^n</a></em></p>\n"),
        ("[a[^n][ab]]", "<p>[a<a href=\"/u\">^n</a>]</p>\n"),
        ("[^n][ab][ab]", "<p><a href=\"/u\">^n</a><a href=\"/u\">ab</a></p>\n"),
        ("[^n][ab](u)", "<p><a href=\"/u\">^n</a>(u)</p>\n"),
        ("| h |\n| - |\n| [^n][ab] |", "<table>\n<thead>\n<tr>\n<th>h</th>\n</tr>\n</thead>\n<tbody>\n<tr>\n<td><a href=\"/u\">^n</a></td>\n</tr>\n</tbody>\n</table>\n"),
        ("| [^n](u) |\n| - |", "<table>\n<thead>\n<tr>\n<th><a href=\"u\">^n</a></th>\n</tr>\n</thead>\n</table>\n"),
        // The inline link is read once the lines are joined.
        ("[^n](u\n\"t\")", "<p><a href=\"u\" title=\"t\">^n</a></p>\n"),
        // No link forms after these, so they are footnote calls.
        ("[^n][]", "<p><sup><a href=\"#user-content-fn-n\" id=\"user-content-fnref-n\" data-footnote-ref=\"\" aria-describedby=\"footnote-label\">1</a></sup>[]</p>\n"),
        ("[^n][xx]", "<p><sup><a href=\"#user-content-fn-n\" id=\"user-content-fnref-n\" data-footnote-ref=\"\" aria-describedby=\"footnote-label\">1</a></sup>[xx]</p>\n"),
        ("[^n] [ab]", "<p><sup><a href=\"#user-content-fn-n\" id=\"user-content-fnref-n\" data-footnote-ref=\"\" aria-describedby=\"footnote-label\">1</a></sup> <a href=\"/u\">ab</a></p>\n"),
        ("[^n]\n[ab]", "<p><sup><a href=\"#user-content-fn-n\" id=\"user-content-fnref-n\" data-footnote-ref=\"\" aria-describedby=\"footnote-label\">1</a></sup>\n<a href=\"/u\">ab</a></p>\n"),
        ("[^n](u", "<p><sup><a href=\"#user-content-fn-n\" id=\"user-content-fnref-n\" data-footnote-ref=\"\" aria-describedby=\"footnote-label\">1</a></sup>(u</p>\n"),
        // A `[` after the call that starts no label, at the end of the paragraph, or of a cell.
        ("[^n][a", "<p><sup><a href=\"#user-content-fn-n\" id=\"user-content-fnref-n\" data-footnote-ref=\"\" aria-describedby=\"footnote-label\">1</a></sup>[a</p>\n"),
        ("[^n][a [b] c", "<p><sup><a href=\"#user-content-fn-n\" id=\"user-content-fnref-n\" data-footnote-ref=\"\" aria-describedby=\"footnote-label\">1</a></sup>[a [b] c</p>\n"),
        ("| [^n][a |\n| - |", "<table>\n<thead>\n<tr>\n<th><sup><a href=\"#user-content-fn-n\" id=\"user-content-fnref-n\" data-footnote-ref=\"\" aria-describedby=\"footnote-label\">1</a></sup>[a</th>\n</tr>\n</thead>\n</table>\n"),
        ("![^n]", "<p>!<sup><a href=\"#user-content-fn-n\" id=\"user-content-fnref-n\" data-footnote-ref=\"\" aria-describedby=\"footnote-label\">1</a></sup></p>\n"),
    ] {
        let source = format!("{input}\n\n[ab]: /u\n\n[^n]: note\n");
        let output = to_html_with_options(&source, &Options::gfm());
        assert_eq!(output.split("<section").next().unwrap(), html, "{input:?}");
        let document = Document::parse(source.as_str(), &ParseOptions::gfm()).unwrap();
        let markdown = to_markdown(&document).unwrap();
        assert_eq!(
            to_html_with_options(&markdown, &Options::gfm()),
            output,
            "{input:?} reads back from {markdown:?}"
        );
    }
}

#[test]
fn footnote_calls_in_cells_read_the_label_after_them_as_the_cell_does() {
    // In a table cell, the label after a footnote call is read with `\\|` as a pipe, as the
    // label of any reference there is (#209), to learn whether a link forms after the call. The
    // HTML is cmark-gfm's, but for the markup of footnote calls and the section of footnotes.
    for (cell, definition, html) in [
        ("[^n][a\\|b]", "[a|b]: /r", "<th><a href=\"/r\">^n</a></th>"),
        ("[^n][a\\|b]", "[a\\|b]: /r", "<th><sup><a href=\"#user-content-fn-n\" id=\"user-content-fnref-n\" data-footnote-ref=\"\" aria-describedby=\"footnote-label\">1</a></sup>[a|b]</th>"),
        // The text binds once written with an escaped pipe, so it is spelled otherwise.
        ("[^n][a&#124;b](/l)", "[a|b]: /r", "<th><sup><a href=\"#user-content-fn-n\" id=\"user-content-fnref-n\" data-footnote-ref=\"\" aria-describedby=\"footnote-label\">1</a></sup><a href=\"/l\">a|b</a></th>"),
    ] {
        let source = format!("| {cell} |\n| - |\n\n{definition}\n\n[^n]: note\n");
        let output = to_html_with_options(&source, &Options::gfm());
        assert_eq!(
            output.split("<section").next().unwrap(),
            format!("<table>\n<thead>\n<tr>\n{html}\n</tr>\n</thead>\n</table>\n"),
            "{cell:?}"
        );
        let document = Document::parse(source.as_str(), &ParseOptions::gfm()).unwrap();
        let markdown = to_markdown(&document).unwrap();
        assert_eq!(
            to_html_with_options(&markdown, &Options::gfm()),
            output,
            "{cell:?} reads back from {markdown:?}"
        );
    }
}

#[test]
fn links_after_footnote_calls_spell_a_tab_otherwise() {
    // The text of a link after a footnote call that would bind as written is spelled otherwise,
    // and where it holds a tab beside HTML or a hard break, which have no other spelling, the tab
    // is written `&#9;` (#373). The HTML is cmark-gfm's, but for the markup of footnote calls.
    for (input, definition, html) in [
        (
            "[^n][&#9;<b>](/u)",
            "[<b>]: /d",
            "<p>{fn}<a href=\"/u\">\t&lt;b&gt;</a></p>",
        ),
        (
            "[^n][<b>&#9;](/u)",
            "[<b>]: /d",
            "<p>{fn}<a href=\"/u\">&lt;b&gt;\t</a></p>",
        ),
        (
            "[^n][&#9;\\\n](/u)",
            "[\\\n]: /d",
            "<p>{fn}<a href=\"/u\">\t<br />\n</a></p>",
        ),
        (
            "[^n][&#9;r](/u)",
            "[r]: /d",
            "<p>{fn}<a href=\"/u\">\tr</a></p>",
        ),
    ] {
        let source = format!("{input}\n\n{definition}\n\n[^n]: note\n");
        let call = "<sup><a href=\"#user-content-fn-n\" id=\"user-content-fnref-n\" data-footnote-ref=\"\" aria-describedby=\"footnote-label\">1</a></sup>";
        let output = to_html_with_options(&source, &Options::gfm());
        assert_eq!(
            output.split("<section").next().unwrap().trim_end(),
            html.replace("{fn}", call),
            "{input:?}"
        );
        let document = Document::parse(source.as_str(), &ParseOptions::gfm()).unwrap();
        let markdown = to_markdown(&document).unwrap();
        assert_eq!(
            to_html_with_options(&markdown, &Options::gfm()),
            output,
            "{input:?} reads back from {markdown:?}"
        );
    }
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn footnote_calls_before_links_are_linear() {
    // The label or resource after a footnote call is read once more, by its `]`, where a link
    // forms, and a label's columns from the start of its line only once it crosses lines (#373).
    for unit in [
        "[^n][a\tb]",
        "[^n][a\n\tb]",
        "[^n](u)",
        "[^n](u \"",
        "[^n][x\tx]",
    ] {
        assert_linear(unit, 1 << 8, |size| {
            let source = unit.repeat(size) + "\n\n[a b]: /u\n\n[^n]: note\n";
            timed(|| {
                let document = Document::parse(source.as_str(), &ParseOptions::gfm()).unwrap();
                to_markdown(&document).unwrap();
            })
        });
    }
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn respelling_link_text_after_footnote_calls_is_linear() {
    // Link text after a footnote call that binds as written is spelled otherwise, trying only the
    // characters that the parser reads as text, after one parse of the text, so HTML, autolinks
    // and code before them cost no try (#373).
    for unit in [
        "[^n][<b title=\"xxxxxxxxxxxx\">&#9;](/u) ",
        "[^n][<https://example.com/a>&#10;](/u) ",
        "[^n][`c` *a*](/u) ",
    ] {
        assert_linear(unit, 1 << 7, |size| {
            let source = unit.repeat(size)
                + "\n\n[<b title=\"xxxxxxxxxxxx\">]: /d\n\n[<https://example.com/a>]: /d\n\n[`c` *a*]: /d\n\n[^n]: note\n";
            timed(|| {
                let document = support::session::normalized_once(
                    Document::parse(source.as_str(), &ParseOptions::gfm()).unwrap(),
                );
                to_markdown(&document).unwrap();
            })
        });
    }
}
