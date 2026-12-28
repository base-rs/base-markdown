// Released under the MIT License.
// Copyright, 2022, by Bernhard Berger.
// Copyright, 2022-2024, by Titus Wormer.
// Copyright, 2026, by Samuel Williams.

mod support;
use base_markdown::{
    message,
    stream::{EventKind, Tag},
    to_html, to_html_with_options, Committed, CompileOptions, Document, NodeRef, Options,
    ParseOptions,
};
use pretty_assertions::assert_eq;
use support::fixture::parse_fixture;
use support::fixture::Position;
use support::fixture::{Html, Node, Root};
use support::session::Read;

#[test]
fn html_flow() -> Result<(), message::Message> {
    let danger = Options {
        compile: CompileOptions {
            allow_dangerous_html: true,
            allow_dangerous_protocol: true,
            ..Default::default()
        },
        ..Default::default()
    };

    let namespaced = Options {
        parse: ParseOptions {
            html_tag_namespaces: true,
            ..ParseOptions::default()
        },
        compile: CompileOptions {
            allow_dangerous_html: true,
            allow_dangerous_protocol: true,
            ..Default::default()
        },
    };

    assert_eq!(
        to_html("<!-- asd -->"),
        "&lt;!-- asd --&gt;",
        "should support a heading w/ rank 1"
    );

    assert_eq!(
        to_html_with_options("<!-- asd -->", &danger),
        "<!-- asd -->",
        "should support a heading w/ rank 1"
    );

    assert_eq!(
        to_html_with_options("<svg:circle />", &namespaced),
        "<svg:circle />",
        "should support namespace-prefixed flow tags when enabled"
    );

    assert_eq!(
        parse_fixture("<div>\nstuff\n</div>", &Default::default())?,
        Node::Root(Root {
            children: vec![Node::Html(Html {
                value: "<div>\nstuff\n</div>".into(),
                position: Some(Position::new(1, 1, 0, 3, 7, 18))
            })],
            position: Some(Position::new(1, 1, 0, 3, 7, 18))
        }),
        "should support HTML (flow) as `Html`s in mdast"
    );

    Ok(())
}

/// Under `html_block_blank_lines`, an HTML block of kind 6 or 7 continues over blank lines when
/// the next line, after all its spaces and tabs, starts an HTML block of kind 6 or 7, or of kinds
/// 1–5 indented four columns or more; otherwise it ends at the blank line, as in `CommonMark`.
#[test]
fn html_flow_continues_across_blank_lines_before_html() {
    let options = ParseOptions {
        html_block_blank_lines: true,
        ..ParseOptions::default()
    };
    for (source, values) in [
        // Text is Markdown, and text indented four columns indented code.
        ("<div>\n\n  text\n", &["<div>"][..]),
        ("<div>\n\n    text\n", &["<div>"]),
        ("<div>\n\n", &["<div>"]),
        // A tag of kind 6 or 7, at any indentation.
        ("<div>\n\n<p>\n", &["<div>\n\n<p>"]),
        ("<div>\n\n    <p>\n", &["<div>\n\n    <p>"]),
        ("<div>\n  \n\t<p>\n", &["<div>\n  \n\t<p>"]),
        ("<b>\n\n\n        <x-y/>\n", &["<b>\n\n\n        <x-y/>"]),
        // A block of kinds 1–5 starts its own, as in `CommonMark`, but where it would be
        // indented code.
        ("<div>\n\n<!-- c -->\n", &["<div>", "<!-- c -->"]),
        ("<div>\n\n   <pre>\n", &["<div>", "   <pre>"]),
        ("<div>\n\n    <!-- c -->\n", &["<div>\n\n    <!-- c -->"]),
        // Blocks of kinds 1–5 are unchanged.
        ("<!-- a\n\n    <p>\n", &["<!-- a\n\n    <p>"]),
        (
            "<pre>\n\n<p>\n</pre>\n\n    <p>\n",
            &["<pre>\n\n<p>\n</pre>"],
        ),
    ] {
        let values: Vec<String> = values.iter().map(|value| value.to_string()).collect();
        let document = base_markdown::Document::parse(source, &options).unwrap();
        let found: Vec<String> = document
            .root()
            .children()
            .filter_map(|node| match node.kind() {
                base_markdown::stream::EventKind::Html { value, .. } => {
                    Some(value.resolve(document.source()).unwrap().to_owned())
                }
                _ => None,
            })
            .collect();
        assert_eq!(found, values, "{:?}", source);
    }
}

#[test]
fn html_flow_1_raw() {
    // `CommonMark`'s HTML blocks, which end at a blank line.
    let danger = Options {
        compile: CompileOptions {
            allow_dangerous_html: true,
            allow_dangerous_protocol: true,
            ..Default::default()
        },
        ..Options::commonmark()
    };

    assert_eq!(
        to_html_with_options(
            "<pre language=\"haskell\"><code>
import Text.HTML.TagSoup

main :: IO ()
main = print $ parseTags tags
</code></pre>
okay",
            &danger
        ),
        "<pre language=\"haskell\"><code>
import Text.HTML.TagSoup

main :: IO ()
main = print $ parseTags tags
</code></pre>
<p>okay</p>",
        "should support raw pre tags (type 1)"
    );

    assert_eq!(
        to_html_with_options(
            "<script type=\"text/javascript\">
// JavaScript example

document.getElementById(\"demo\").innerHTML = \"Hello JavaScript!\";
</script>
okay",
            &danger
        ),
        "<script type=\"text/javascript\">
// JavaScript example

document.getElementById(\"demo\").innerHTML = \"Hello JavaScript!\";
</script>
<p>okay</p>",
        "should support raw script tags"
    );

    assert_eq!(
        to_html_with_options(
            "<style
  type=\"text/css\">
h1 {color:red;}

p {color:blue;}
</style>
okay",
            &danger
        ),
        "<style
  type=\"text/css\">
h1 {color:red;}

p {color:blue;}
</style>
<p>okay</p>",
        "should support raw style tags"
    );

    assert_eq!(
        to_html_with_options("<style\n  type=\"text/css\">\n\nfoo", &danger),
        "<style\n  type=\"text/css\">\n\nfoo",
        "should support raw tags w/o ending"
    );

    assert_eq!(
        to_html_with_options("<style>p{color:red;}</style>\n*foo*", &danger),
        "<style>p{color:red;}</style>\n<p><em>foo</em></p>",
        "should support raw tags w/ start and end on a single line"
    );

    assert_eq!(
        to_html_with_options("<script>\nfoo\n</script>1. *bar*", &danger),
        "<script>\nfoo\n</script>1. *bar*",
        "should support raw tags w/ more data on ending line"
    );

    assert_eq!(
        to_html_with_options("<script", &danger),
        "<script",
        "should support an eof directly after a raw tag name"
    );

    assert_eq!(
        to_html_with_options("</script\nmore", &danger),
        "<p>&lt;/script\nmore</p>",
        "should not support a raw closing tag"
    );

    assert_eq!(
        to_html_with_options("<script/", &danger),
        "<p>&lt;script/</p>",
        "should not support an eof after a self-closing slash"
    );

    assert_eq!(
        to_html_with_options("<script/\n*asd*", &danger),
        "<p>&lt;script/\n<em>asd</em></p>",
        "should not support a line ending after a self-closing slash"
    );

    assert_eq!(
        to_html_with_options("<script/>", &danger),
        "<script/>",
        "should support an eof after a self-closing tag"
    );

    assert_eq!(
        to_html_with_options("<script/>\na", &danger),
        "<script/>\na",
        "should support a line ending after a self-closing tag"
    );

    assert_eq!(
        to_html_with_options("<script/>a", &danger),
        "<p><script/>a</p>",
        "should not support other characters after a self-closing tag"
    );

    assert_eq!(
        to_html_with_options("<script>a", &danger),
        "<script>a",
        "should support other characters after a raw opening tag"
    );

    // Extra.
    assert_eq!(
        to_html_with_options("Foo\n<script", &danger),
        "<p>Foo</p>\n<script",
        "should support interrupting paragraphs w/ raw tags"
    );

    assert_eq!(
        to_html_with_options("<script>a</script\nb", &danger),
        "<script>a</script\nb",
        "should not support stopping raw if the closing tag does not have a `>`"
    );

    assert_eq!(
        to_html_with_options("<script>\n  \n  \n</script>", &danger),
        "<script>\n  \n  \n</script>",
        "should support blank lines in raw"
    );

    assert_eq!(
        to_html_with_options("> <script>\na", &danger),
        "<blockquote>\n<script>\n</blockquote>\n<p>a</p>",
        "should not support lazyness (1)"
    );

    assert_eq!(
        to_html_with_options("> a\n<script>", &danger),
        "<blockquote>\n<p>a</p>\n</blockquote>\n<script>",
        "should not support lazyness (2)"
    );
}

#[test]
fn html_flow_2_comment() {
    // `CommonMark`'s HTML blocks, which end at a blank line.
    let danger = Options {
        compile: CompileOptions {
            allow_dangerous_html: true,
            allow_dangerous_protocol: true,
            ..Default::default()
        },
        ..Options::commonmark()
    };

    assert_eq!(
        to_html_with_options("<!-- Foo\n\nbar\n   baz -->\nokay", &danger),
        "<!-- Foo\n\nbar\n   baz -->\n<p>okay</p>",
        "should support comments (type 2)"
    );

    assert_eq!(
        to_html_with_options("<!-- foo -->*bar*\n*baz*", &danger),
        "<!-- foo -->*bar*\n<p><em>baz</em></p>",
        "should support comments w/ start and end on a single line"
    );

    assert_eq!(
        to_html_with_options("<!-asd-->", &danger),
        "<p>&lt;!-asd--&gt;</p>",
        "should not support a single dash to start comments"
    );

    assert_eq!(
        to_html_with_options("<!-->", &danger),
        "<!-->",
        "should support comments where the start dashes are the end dashes (1)"
    );

    assert_eq!(
        to_html_with_options("<!--->", &danger),
        "<!--->",
        "should support comments where the start dashes are the end dashes (2)"
    );

    assert_eq!(
        to_html_with_options("<!---->", &danger),
        "<!---->",
        "should support empty comments"
    );

    // If the `\"` is encoded, we’re in text. If it remains, we’re in HTML.
    assert_eq!(
        to_html_with_options("<!--\n->\n\"", &danger),
        "<!--\n->\n\"",
        "should not end a comment at one dash (`->`)"
    );
    assert_eq!(
        to_html_with_options("<!--\n-->\n\"", &danger),
        "<!--\n-->\n<p>&quot;</p>",
        "should end a comment at two dashes (`-->`)"
    );
    assert_eq!(
        to_html_with_options("<!--\n--->\n\"", &danger),
        "<!--\n--->\n<p>&quot;</p>",
        "should end a comment at three dashes (`--->`)"
    );
    assert_eq!(
        to_html_with_options("<!--\n---->\n\"", &danger),
        "<!--\n---->\n<p>&quot;</p>",
        "should end a comment at four dashes (`---->`)"
    );

    assert_eq!(
        to_html_with_options("  <!-- foo -->", &danger),
        "  <!-- foo -->",
        "should support comments w/ indent"
    );

    assert_eq!(
        to_html_with_options("    <!-- foo -->", &danger),
        "<pre><code>&lt;!-- foo --&gt;\n</code></pre>",
        "should not support comments w/ a 4 character indent"
    );

    // Extra.
    assert_eq!(
        to_html_with_options("Foo\n<!--", &danger),
        "<p>Foo</p>\n<!--",
        "should support interrupting paragraphs w/ comments"
    );

    assert_eq!(
        to_html_with_options("<!--\n  \n  \n-->", &danger),
        "<!--\n  \n  \n-->",
        "should support blank lines in comments"
    );

    assert_eq!(
        to_html_with_options("> <!--\na", &danger),
        "<blockquote>\n<!--\n</blockquote>\n<p>a</p>",
        "should not support lazyness (1)"
    );

    assert_eq!(
        to_html_with_options("> a\n<!--", &danger),
        "<blockquote>\n<p>a</p>\n</blockquote>\n<!--",
        "should not support lazyness (2)"
    );
}

#[test]
fn html_flow_3_instruction() {
    // `CommonMark`'s HTML blocks, which end at a blank line.
    let danger = Options {
        compile: CompileOptions {
            allow_dangerous_html: true,
            allow_dangerous_protocol: true,
            ..Default::default()
        },
        ..Options::commonmark()
    };

    assert_eq!(
        to_html_with_options("<?php\n\n  echo \">\";\n\n?>\nokay", &danger),
        "<?php\n\n  echo \">\";\n\n?>\n<p>okay</p>",
        "should support instructions (type 3)"
    );

    assert_eq!(
        to_html_with_options("<?>", &danger),
        "<?>",
        "should support empty instructions where the `?` is part of both the start and the end"
    );

    assert_eq!(
        to_html_with_options("<??>", &danger),
        "<??>",
        "should support empty instructions"
    );

    // Extra.
    assert_eq!(
        to_html_with_options("Foo\n<?", &danger),
        "<p>Foo</p>\n<?",
        "should support interrupting paragraphs w/ instructions"
    );

    assert_eq!(
        to_html_with_options("<?\n  \n  \n?>", &danger),
        "<?\n  \n  \n?>",
        "should support blank lines in instructions"
    );

    assert_eq!(
        to_html_with_options("> <?\na", &danger),
        "<blockquote>\n<?\n</blockquote>\n<p>a</p>",
        "should not support lazyness (1)"
    );

    assert_eq!(
        to_html_with_options("> a\n<?", &danger),
        "<blockquote>\n<p>a</p>\n</blockquote>\n<?",
        "should not support lazyness (2)"
    );
}

#[test]
fn html_flow_4_declaration() {
    // `CommonMark`'s HTML blocks, which end at a blank line.
    let danger = Options {
        compile: CompileOptions {
            allow_dangerous_html: true,
            allow_dangerous_protocol: true,
            ..Default::default()
        },
        ..Options::commonmark()
    };

    assert_eq!(
        to_html_with_options("<!DOCTYPE html>", &danger),
        "<!DOCTYPE html>",
        "should support declarations (type 4)"
    );

    assert_eq!(
        to_html_with_options("<!123>", &danger),
        "<p>&lt;!123&gt;</p>",
        "should not support declarations that start w/o an alpha"
    );

    assert_eq!(
        to_html_with_options("<!>", &danger),
        "<p>&lt;!&gt;</p>",
        "should not support declarations w/o an identifier"
    );

    assert_eq!(
        to_html_with_options("<!a>", &danger),
        "<!a>",
        "should support declarations w/o a single alpha as identifier"
    );

    // Extra.
    assert_eq!(
        to_html_with_options("Foo\n<!d", &danger),
        "<p>Foo</p>\n<!d",
        "should support interrupting paragraphs w/ declarations"
    );

    // Note about the lower letter:
    // <https://github.com/commonmark/commonmark-spec/pull/621>
    assert_eq!(
        to_html_with_options("<!a\n  \n  \n>", &danger),
        "<!a\n  \n  \n>",
        "should support blank lines in declarations"
    );

    assert_eq!(
        to_html_with_options("> <!a\nb", &danger),
        "<blockquote>\n<!a\n</blockquote>\n<p>b</p>",
        "should not support lazyness (1)"
    );

    assert_eq!(
        to_html_with_options("> a\n<!b", &danger),
        "<blockquote>\n<p>a</p>\n</blockquote>\n<!b",
        "should not support lazyness (2)"
    );
}

#[test]
fn html_flow_5_cdata() {
    // `CommonMark`'s HTML blocks, which end at a blank line.
    let danger = Options {
        compile: CompileOptions {
            allow_dangerous_html: true,
            allow_dangerous_protocol: true,
            ..Default::default()
        },
        ..Options::commonmark()
    };

    assert_eq!(
        to_html_with_options(
            "<![CDATA[\nfunction matchwo(a,b)\n{\n  if (a < b && a < 0) then {\n    return 1;\n\n  } else {\n\n    return 0;\n  }\n}\n]]>\nokay",
            &danger
        ),
        "<![CDATA[\nfunction matchwo(a,b)\n{\n  if (a < b && a < 0) then {\n    return 1;\n\n  } else {\n\n    return 0;\n  }\n}\n]]>\n<p>okay</p>",
        "should support cdata (type 5)"
    );

    assert_eq!(
        to_html_with_options("<![CDATA[]]>", &danger),
        "<![CDATA[]]>",
        "should support empty cdata"
    );

    assert_eq!(
        to_html_with_options("<![CDATA]]>", &danger),
        "<p>&lt;![CDATA]]&gt;</p>",
        "should not support cdata w/ a missing `[`"
    );

    assert_eq!(
        to_html_with_options("<![CDATA[]]]>", &danger),
        "<![CDATA[]]]>",
        "should support cdata w/ a single `]` as content"
    );

    // Extra.
    assert_eq!(
        to_html_with_options("Foo\n<![CDATA[", &danger),
        "<p>Foo</p>\n<![CDATA[",
        "should support interrupting paragraphs w/ cdata"
    );

    // Note: cmjs parses this differently.
    // See: <https://github.com/commonmark/commonmark.js/issues/193>
    assert_eq!(
        to_html_with_options("<![cdata[]]>", &danger),
        "<p>&lt;![cdata[]]&gt;</p>",
        "should not support lowercase cdata"
    );

    assert_eq!(
        to_html_with_options("<![CDATA[\n  \n  \n]]>", &danger),
        "<![CDATA[\n  \n  \n]]>",
        "should support blank lines in cdata"
    );

    assert_eq!(
        to_html_with_options("> <![CDATA[\na", &danger),
        "<blockquote>\n<![CDATA[\n</blockquote>\n<p>a</p>",
        "should not support lazyness (1)"
    );

    assert_eq!(
        to_html_with_options("> a\n<![CDATA[", &danger),
        "<blockquote>\n<p>a</p>\n</blockquote>\n<![CDATA[",
        "should not support lazyness (2)"
    );
}

#[test]
fn html_flow_6_basic() {
    // `CommonMark`'s HTML blocks, which end at a blank line.
    let danger = Options {
        compile: CompileOptions {
            allow_dangerous_html: true,
            allow_dangerous_protocol: true,
            ..Default::default()
        },
        ..Options::commonmark()
    };

    assert_eq!(
        to_html_with_options(
            "<table><tr><td>\n<pre>\n**Hello**,\n\n_world_.\n</pre>\n</td></tr></table>",
            &danger
        ),
        "<table><tr><td>\n<pre>\n**Hello**,\n<p><em>world</em>.\n</pre></p>\n</td></tr></table>",
        "should support html (basic)"
    );

    assert_eq!(
        to_html_with_options(
            "<table>
  <tr>
    <td>
           hi
    </td>
  </tr>
</table>

okay.",
            &danger
        ),
        "<table>
  <tr>
    <td>
           hi
    </td>
  </tr>
</table>
<p>okay.</p>",
        "should support html of type 6 (1)"
    );

    assert_eq!(
        to_html_with_options(" <div>\n  *hello*\n         <foo><a>", &danger),
        " <div>\n  *hello*\n         <foo><a>",
        "should support html of type 6 (2)"
    );

    assert_eq!(
        to_html_with_options("</div>\n*foo*", &danger),
        "</div>\n*foo*",
        "should support html starting w/ a closing tag"
    );

    assert_eq!(
        to_html_with_options("<DIV CLASS=\"foo\">\n\n*Markdown*\n\n</DIV>", &danger),
        "<DIV CLASS=\"foo\">\n<p><em>Markdown</em></p>\n</DIV>",
        "should support html w/ markdown in between"
    );

    assert_eq!(
        to_html_with_options("<div id=\"foo\"\n  class=\"bar\">\n</div>", &danger),
        "<div id=\"foo\"\n  class=\"bar\">\n</div>",
        "should support html w/ line endings (1)"
    );

    assert_eq!(
        to_html_with_options("<div id=\"foo\" class=\"bar\n  baz\">\n</div>", &danger),
        "<div id=\"foo\" class=\"bar\n  baz\">\n</div>",
        "should support html w/ line endings (2)"
    );

    assert_eq!(
        to_html_with_options("<div>\n*foo*\n\n*bar*", &danger),
        "<div>\n*foo*\n<p><em>bar</em></p>",
        "should support an unclosed html element"
    );

    assert_eq!(
        to_html_with_options("<div id=\"foo\"\n*hi*", &danger),
        "<div id=\"foo\"\n*hi*",
        "should support garbage html (1)"
    );

    assert_eq!(
        to_html_with_options("<div class\nfoo", &danger),
        "<div class\nfoo",
        "should support garbage html (2)"
    );

    assert_eq!(
        to_html_with_options("<div *???-&&&-<---\n*foo*", &danger),
        "<div *???-&&&-<---\n*foo*",
        "should support garbage html (3)"
    );

    assert_eq!(
        to_html_with_options("<div><a href=\"bar\">*foo*</a></div>", &danger),
        "<div><a href=\"bar\">*foo*</a></div>",
        "should support other tags in the opening (1)"
    );

    assert_eq!(
        to_html_with_options("<table><tr><td>\nfoo\n</td></tr></table>", &danger),
        "<table><tr><td>\nfoo\n</td></tr></table>",
        "should support other tags in the opening (2)"
    );

    assert_eq!(
        to_html_with_options("<div></div>\n``` c\nint x = 33;\n```", &danger),
        "<div></div>\n``` c\nint x = 33;\n```",
        "should include everything ’till a blank line"
    );

    assert_eq!(
        to_html_with_options("> <div>\n> foo\n\nbar", &danger),
        "<blockquote>\n<div>\nfoo\n</blockquote>\n<p>bar</p>",
        "should support basic tags w/o ending in containers (1)"
    );

    assert_eq!(
        to_html_with_options("- <div>\n- foo", &danger),
        "<ul>\n<li>\n<div>\n</li>\n<li>foo</li>\n</ul>",
        "should support basic tags w/o ending in containers (2)"
    );

    assert_eq!(
        to_html_with_options("  <div>", &danger),
        "  <div>",
        "should support basic tags w/ indent"
    );

    assert_eq!(
        to_html_with_options("    <div>", &danger),
        "<pre><code>&lt;div&gt;\n</code></pre>",
        "should not support basic tags w/ a 4 character indent"
    );

    assert_eq!(
        to_html_with_options("Foo\n<div>\nbar\n</div>", &danger),
        "<p>Foo</p>\n<div>\nbar\n</div>",
        "should support interrupting paragraphs w/ basic tags"
    );

    assert_eq!(
        to_html_with_options("<div>\nbar\n</div>\n*foo*", &danger),
        "<div>\nbar\n</div>\n*foo*",
        "should require a blank line to end"
    );

    assert_eq!(
        to_html_with_options("<div>\n\n*Emphasized* text.\n\n</div>", &danger),
        "<div>\n<p><em>Emphasized</em> text.</p>\n</div>",
        "should support interleaving w/ blank lines"
    );

    assert_eq!(
        to_html_with_options("<div>\n*Emphasized* text.\n</div>", &danger),
        "<div>\n*Emphasized* text.\n</div>",
        "should not support interleaving w/o blank lines"
    );

    assert_eq!(
        to_html_with_options(
            "<table>\n\n<tr>\n\n<td>\nHi\n</td>\n\n</tr>\n\n</table>",
            &danger
        ),
        "<table>\n<tr>\n<td>\nHi\n</td>\n</tr>\n</table>",
        "should support blank lines between adjacent html"
    );

    assert_eq!(
        to_html_with_options(
            "<table>

  <tr>

    <td>
      Hi
    </td>

  </tr>

</table>",
            &danger
        ),
        "<table>
  <tr>
<pre><code>&lt;td&gt;
  Hi
&lt;/td&gt;
</code></pre>
  </tr>
</table>",
        "should not support indented, blank-line delimited, adjacent html"
    );

    assert_eq!(
        to_html_with_options("</1>", &danger),
        "<p>&lt;/1&gt;</p>",
        "should not support basic tags w/ an incorrect name start character"
    );

    assert_eq!(
        to_html_with_options("<div", &danger),
        "<div",
        "should support an eof directly after a basic tag name"
    );

    assert_eq!(
        to_html_with_options("<div\n", &danger),
        "<div\n",
        "should support a line ending directly after a tag name"
    );

    assert_eq!(
        to_html_with_options("<div ", &danger),
        "<div ",
        "should support an eof after a space directly after a tag name"
    );

    assert_eq!(
        to_html_with_options("<div/", &danger),
        "<p>&lt;div/</p>",
        "should not support an eof directly after a self-closing slash"
    );

    assert_eq!(
        to_html_with_options("<div/\n*asd*", &danger),
        "<p>&lt;div/\n<em>asd</em></p>",
        "should not support a line ending after a self-closing slash"
    );

    assert_eq!(
        to_html_with_options("<div/>", &danger),
        "<div/>",
        "should support an eof after a self-closing tag"
    );

    assert_eq!(
        to_html_with_options("<div/>\na", &danger),
        "<div/>\na",
        "should support a line ending after a self-closing tag"
    );

    assert_eq!(
        to_html_with_options("<div/>a", &danger),
        "<div/>a",
        "should support another character after a self-closing tag"
    );

    assert_eq!(
        to_html_with_options("<div>a", &danger),
        "<div>a",
        "should support another character after a basic opening tag"
    );

    // Extra.
    assert_eq!(
        to_html_with_options("Foo\n<div/>", &danger),
        "<p>Foo</p>\n<div/>",
        "should support interrupting paragraphs w/ self-closing basic tags"
    );

    assert_eq!(
        to_html_with_options("<div\n  \n  \n>", &danger),
        "<div\n<blockquote>\n</blockquote>",
        "should not support blank lines in basic"
    );

    assert_eq!(
        to_html_with_options("> <div\na", &danger),
        "<blockquote>\n<div\n</blockquote>\n<p>a</p>",
        "should not support lazyness (1)"
    );

    assert_eq!(
        to_html_with_options("> a\n<div", &danger),
        "<blockquote>\n<p>a</p>\n</blockquote>\n<div",
        "should not support lazyness (2)"
    );
}

#[test]
fn html_flow_7_complete() {
    // `CommonMark`'s HTML blocks, which end at a blank line.
    let danger = Options {
        compile: CompileOptions {
            allow_dangerous_html: true,
            allow_dangerous_protocol: true,
            ..Default::default()
        },
        ..Options::commonmark()
    };

    assert_eq!(
        to_html_with_options("<a href=\"foo\">\n*bar*\n</a>", &danger),
        "<a href=\"foo\">\n*bar*\n</a>",
        "should support complete tags (type 7)"
    );

    assert_eq!(
        to_html_with_options("<Warning>\n*bar*\n</Warning>", &danger),
        "<Warning>\n*bar*\n</Warning>",
        "should support non-html tag names"
    );

    assert_eq!(
        to_html_with_options("<i class=\"foo\">\n*bar*\n</i>", &danger),
        "<i class=\"foo\">\n*bar*\n</i>",
        "should support non-“block” html tag names (1)"
    );

    assert_eq!(
        to_html_with_options("<del>\n*foo*\n</del>", &danger),
        "<del>\n*foo*\n</del>",
        "should support non-“block” html tag names (2)"
    );

    assert_eq!(
        to_html_with_options("</ins>\n*bar*", &danger),
        "</ins>\n*bar*",
        "should support closing tags"
    );

    assert_eq!(
        to_html_with_options("<del>\n\n*foo*\n\n</del>", &danger),
        "<del>\n<p><em>foo</em></p>\n</del>",
        "should support interleaving"
    );

    assert_eq!(
        to_html_with_options("<del>*foo*</del>", &danger),
        "<p><del><em>foo</em></del></p>",
        "should not support interleaving w/o blank lines"
    );

    assert_eq!(
        to_html_with_options("<div>\n  \nasd", &danger),
        "<div>\n<p>asd</p>",
        "should support interleaving w/ whitespace-only blank lines"
    );

    assert_eq!(
        to_html_with_options("Foo\n<a href=\"bar\">\nbaz", &danger),
        "<p>Foo\n<a href=\"bar\">\nbaz</p>",
        "should not support interrupting paragraphs w/ complete tags"
    );

    assert_eq!(
        to_html_with_options("<x", &danger),
        "<p>&lt;x</p>",
        "should not support an eof directly after a tag name"
    );

    assert_eq!(
        to_html_with_options("<x/", &danger),
        "<p>&lt;x/</p>",
        "should not support an eof directly after a self-closing slash"
    );

    assert_eq!(
        to_html_with_options("<x\n", &danger),
        "<p>&lt;x</p>\n",
        "should not support a line ending directly after a tag name"
    );

    assert_eq!(
        to_html_with_options("<x ", &danger),
        "<p>&lt;x</p>",
        "should not support an eof after a space directly after a tag name"
    );

    assert_eq!(
        to_html_with_options("<x/", &danger),
        "<p>&lt;x/</p>",
        "should not support an eof directly after a self-closing slash"
    );

    assert_eq!(
        to_html_with_options("<x/\n*asd*", &danger),
        "<p>&lt;x/\n<em>asd</em></p>",
        "should not support a line ending after a self-closing slash"
    );

    assert_eq!(
        to_html_with_options("<x/>", &danger),
        "<x/>",
        "should support an eof after a self-closing tag"
    );

    assert_eq!(
        to_html_with_options("<x/>\na", &danger),
        "<x/>\na",
        "should support a line ending after a self-closing tag"
    );

    assert_eq!(
        to_html_with_options("<x/>a", &danger),
        "<p><x/>a</p>",
        "should not support another character after a self-closing tag"
    );

    assert_eq!(
        to_html_with_options("<x>a", &danger),
        "<p><x>a</p>",
        "should not support another character after an opening tag"
    );

    assert_eq!(
        to_html_with_options("<x y>", &danger),
        "<x y>",
        "should support boolean attributes in a complete tag"
    );

    assert_eq!(
        to_html_with_options("<x\ny>", &danger),
        "<p><x\ny></p>",
        "should not support a line ending before an attribute name"
    );

    assert_eq!(
        to_html_with_options("<x\n  y>", &danger),
        "<p><x\ny></p>",
        "should not support a line ending w/ whitespace before an attribute name"
    );

    assert_eq!(
        to_html_with_options("<x\n  \ny>", &danger),
        "<p>&lt;x</p>\n<p>y&gt;</p>",
        "should not support a line ending w/ whitespace and another line ending before an attribute name"
    );

    assert_eq!(
        to_html_with_options("<x y\nz>", &danger),
        "<p><x y\nz></p>",
        "should not support a line ending between attribute names"
    );

    assert_eq!(
        to_html_with_options("<x y   z>", &danger),
        "<x y   z>",
        "should support whitespace between attribute names"
    );

    assert_eq!(
        to_html_with_options("<x:y>", &danger),
        "<p>&lt;x:y&gt;</p>",
        "should not support a colon in a tag name"
    );

    assert_eq!(
        to_html_with_options("<x_y>", &danger),
        "<p>&lt;x_y&gt;</p>",
        "should not support an underscore in a tag name"
    );

    assert_eq!(
        to_html_with_options("<x.y>", &danger),
        "<p>&lt;x.y&gt;</p>",
        "should not support a dot in a tag name"
    );

    assert_eq!(
        to_html_with_options("<x :y>", &danger),
        "<x :y>",
        "should support a colon to start an attribute name"
    );

    assert_eq!(
        to_html_with_options("<x _y>", &danger),
        "<x _y>",
        "should support an underscore to start an attribute name"
    );

    assert_eq!(
        to_html_with_options("<x .y>", &danger),
        "<p>&lt;x .y&gt;</p>",
        "should not support a dot to start an attribute name"
    );

    assert_eq!(
        to_html_with_options("<x y:>", &danger),
        "<x y:>",
        "should support a colon to end an attribute name"
    );

    assert_eq!(
        to_html_with_options("<x y_>", &danger),
        "<x y_>",
        "should support an underscore to end an attribute name"
    );

    assert_eq!(
        to_html_with_options("<x y.>", &danger),
        "<x y.>",
        "should support a dot to end an attribute name"
    );

    assert_eq!(
        to_html_with_options("<x y123>", &danger),
        "<x y123>",
        "should support numbers to end an attribute name"
    );

    assert_eq!(
        to_html_with_options("<x data->", &danger),
        "<x data->",
        "should support a dash to end an attribute name"
    );

    assert_eq!(
        to_html_with_options("<x y=>", &danger),
        "<p>&lt;x y=&gt;</p>",
        "should not upport an initializer w/o a value"
    );

    assert_eq!(
        to_html_with_options("<x y==>", &danger),
        "<p>&lt;x y==&gt;</p>",
        "should not support an equals to as an initializer"
    );

    assert_eq!(
        to_html_with_options("<x y=z>", &danger),
        "<x y=z>",
        "should support a single character as an unquoted attribute value"
    );

    assert_eq!(
        to_html_with_options("<x y=\"\">", &danger),
        "<x y=\"\">",
        "should support an empty double quoted attribute value"
    );

    assert_eq!(
        to_html_with_options("<x y=\"\">", &danger),
        "<x y=\"\">",
        "should support an empty single quoted attribute value"
    );

    assert_eq!(
        to_html_with_options("<x y=\"\n\">", &danger),
        "<p><x y=\"\n\"></p>",
        "should not support a line ending in a double quoted attribute value"
    );

    assert_eq!(
        to_html_with_options("<x y=\"\n\">", &danger),
        "<p><x y=\"\n\"></p>",
        "should not support a line ending in a single quoted attribute value"
    );

    assert_eq!(
        to_html_with_options("<w x=y\nz>", &danger),
        "<p><w x=y\nz></p>",
        "should not support a line ending in/after an unquoted attribute value"
    );

    assert_eq!(
        to_html_with_options("<w x=y\"z>", &danger),
        "<p>&lt;w x=y&quot;z&gt;</p>",
        "should not support a double quote in/after an unquoted attribute value"
    );

    assert_eq!(
        to_html_with_options("<w x=y'z>", &danger),
        "<p>&lt;w x=y'z&gt;</p>",
        "should not support a single quote in/after an unquoted attribute value"
    );

    assert_eq!(
        to_html_with_options("<x y=\"\"z>", &danger),
        "<p>&lt;x y=&quot;&quot;z&gt;</p>",
        "should not support an attribute after a double quoted attribute value"
    );

    assert_eq!(
        to_html_with_options("<x>\n  \n  \n>", &danger),
        "<x>\n<blockquote>\n</blockquote>",
        "should not support blank lines in complete"
    );

    assert_eq!(
        to_html_with_options("> <a>\n*bar*", &danger),
        "<blockquote>\n<a>\n</blockquote>\n<p><em>bar</em></p>",
        "should not support lazyness (1)"
    );

    // As in cmark: a complete tag cannot interrupt a paragraph, so the line is paragraph
    // continuation text, which continues the paragraph lazily (#420).
    assert_eq!(
        to_html_with_options("> a\n<a>", &danger),
        "<blockquote>\n<p>a\n<a></p>\n</blockquote>",
        "should support lazyness after a paragraph, which complete HTML cannot interrupt (2)"
    );
}

/// A line after blank lines continues an HTML block only where it continues every container the
/// block is in, and its blank lines are those of that container.
#[test]
fn html_blocks_continue_only_inside_their_containers() {
    use base_markdown::{render_events, stream::EventKind, Document, EventParser};
    let options = Options {
        parse: ParseOptions {
            html_block_blank_lines: true,
            ..ParseOptions::default()
        },
        ..Options::default()
    };
    for (source, values, expected) in [
        (
            "> <v>\n>\n\n    <p>",
            &["<v>"][..],
            "<blockquote>\n&lt;v&gt;\n</blockquote>\n<pre><code>&lt;p&gt;\n</code></pre>",
        ),
        (
            "- <v>\n\n<p>",
            &["<v>", "<p>"],
            "<ul>\n<li>\n&lt;v&gt;\n</li>\n</ul>\n&lt;p&gt;",
        ),
        (
            "- <v>\n\n  <p>",
            &["<v>\n\n<p>"],
            "<ul>\n<li>\n&lt;v&gt;\n\n&lt;p&gt;\n</li>\n</ul>",
        ),
        (
            "> <v>\n>\n>    <p>",
            &["<v>\n\n   <p>"],
            "<blockquote>\n&lt;v&gt;\n\n   &lt;p&gt;\n</blockquote>",
        ),
        (
            "> - <v>\n>\n>   <p>\n> outside",
            &["<v>\n\n<p>"],
            "<blockquote>\n<ul>\n<li>\n&lt;v&gt;\n\n&lt;p&gt;\n</li>\n</ul>\n<p>outside</p>\n</blockquote>",
        ),
        (
            "> > <v>\n> >\n>  <p>",
            &["<v>", " <p>"],
            "<blockquote>\n<blockquote>\n&lt;v&gt;\n</blockquote>\n &lt;p&gt;\n</blockquote>",
        ),
    ] {
        let found: Vec<String> = EventParser::new(source, &options.parse)
            .filter_map(|event| match event.unwrap().kind {
                EventKind::Html { value, block: true } => {
                    Some(value.resolve(source).unwrap().to_owned())
                }
                _ => None,
            })
            .collect();
        assert_eq!(found, values, "{:?}", source);
        let output = to_html_with_options(source, &options);
        assert_eq!(output, expected, "{:?}", source);
        let document = Document::parse(source, &options.parse).unwrap();
        let mut arena = String::new();
        render_events(source, document.events(), &options.compile, &mut arena).unwrap();
        assert_eq!(arena, output);
    }
}

#[test]
fn retained_html_preserves_adjacent_sibling_list_items() {
    use base_markdown::{render_events, Document, EventParser};
    let options = Options {
        parse: ParseOptions {
            html_block_blank_lines: true,
            ..ParseOptions::default()
        },
        ..Options::default()
    };
    for source in [
        "- <v>\n\n-",
        "- <v>\n\n\n-",
        "- >\r\t<x>\n-",
        "- >\r\t<x>\n\n-",
        "- >\r\t<x>\n\n\n-",
    ] {
        let output = to_html_with_options(source, &options);
        assert_eq!(output.matches("<ul>").count(), 1, "{source:?}");
        assert_eq!(output.matches("<li>").count(), 2, "{source:?}");
        assert!(
            output
                .replace('\r', "\n")
                .ends_with("</li>\n<li></li>\n</ul>"),
            "{:?}",
            output
        );
        let mut checked = String::new();
        render_events(
            source,
            EventParser::new(source, &options.parse),
            &options.compile,
            &mut checked,
        )
        .unwrap();
        assert_eq!(checked, output);
        let document = Document::parse(source, &options.parse).unwrap();
        let mut arena = String::new();
        render_events(source, document.events(), &options.compile, &mut arena).unwrap();
        assert_eq!(arena, output);
    }
}

#[test]
fn compact_html_preserves_values_spans_and_rendering_paths() {
    use base_markdown::{render_events, stream::EventKind, Document, EventParser};

    let mut options = Options::default();
    options.compile.allow_dangerous_html = true;
    let mut configured = Options::default();
    configured.compile.allow_dangerous_html = true;
    // None of these sources starts with frontmatter. Enabling it must preserve HTML
    // blank-line and namespace semantics.
    configured.parse.frontmatter = true;
    let blocks = [
        "<!-- comment -->",
        "<!-->",
        "<!--->",
        "<!-- --x\n\n  --> tail",
        "<!-- -x -->",
        "<!-- unclosed\n\nlast",
        "<?target?> tail",
        "<?>\ntext",
        "<?target\n\n?>",
        "<!DOCTYPE html>",
        "<!D\n>",
        "<![CDATA[<x>]]>",
        "<![CDATA[\n]\n]]>",
        "<script>x</StYlE> tail",
        "<PRE>\n\ncode\n</pre>",
        "<textarea\ntext",
        "<style>x</notraw><x></textarea>",
        "<script></123></abcdefghi></script>",
        "<div>\n**literal**\n</div>",
        "</DIV> tail",
        "<div/>\nmore",
        "<div/ >",
        "<divx>",
        "<custom key='value'>\ntext",
        "<https://example.com>",
        "<",
        "</",
        "<!?x>",
        "<!-- nul\0 -->",
        "  <!-- indented -->",
        "   <div>\n   content",
        "<!-- first -->\n<!-- second -->",
        "<!-- first -->\n[a]: /a\n[a]",
    ];
    for block in blocks {
        for ending in ["", "\n", "\n\n", "\r", "\r\n"] {
            for source in [
                format!("{block}{ending}"),
                format!("before\n{block}{ending}"),
                format!("> before\n{block}{ending}"),
                format!("- before\n{block}{ending}"),
                format!("{block}\n\nafter{ending}"),
                format!("> {}{ending}", block.replace('\n', "\n> ")),
                format!("- {}{ending}", block.replace('\n', "\n  ")),
                format!("-\t{}{ending}", block.replace('\n', "\n    ")),
                format!("- {}{ending}", block.replace('\n', "\n\t")),
                format!("- before\n\n  {}{ending}", block.replace('\n', "\n  ")),
            ] {
                let expected = to_html_with_options(&source, &configured);
                let direct = to_html_with_options(&source, &options);
                // Ordinary paragraphs outside the HTML block use the existing compact
                // container-tab normalization. HTML values and spans remain exact below.
                if !source.contains('\t') {
                    assert_eq!(direct, expected, "source: {source:?}");
                }
                let html = |parse: &ParseOptions| {
                    EventParser::new(&source, parse)
                        .filter_map(|event| {
                            let event = event.unwrap();
                            match event.kind {
                                EventKind::Html { value, block } => Some((
                                    value.resolve(&source).unwrap().to_owned(),
                                    block,
                                    event.span,
                                )),
                                _ => None,
                            }
                        })
                        .collect::<Vec<_>>()
                };
                assert_eq!(
                    html(&options.parse),
                    html(&configured.parse),
                    "HTML: {source:?}"
                );
                let mut checked = String::new();
                render_events(
                    &source,
                    EventParser::new(&source, &options.parse),
                    &options.compile,
                    &mut checked,
                )
                .unwrap();
                assert_eq!(checked, direct, "checked: {source:?}");
                let document = Document::parse(source.as_str(), &options.parse).unwrap();
                let mut arena = String::new();
                render_events(&source, document.events(), &options.compile, &mut arena).unwrap();
                assert_eq!(arena, direct, "arena: {source:?}");
            }
        }
    }
}

#[test]
fn unclosed_html_container_boundaries_preserve_terminal_source_endings() {
    use base_markdown::{stream::EventKind, EventParser};
    let mut options = Options::default();
    options.compile.allow_dangerous_html = true;
    let mut configured = Options::default();
    configured.compile.allow_dangerous_html = true;
    configured.parse.frontmatter = true;
    for opening in ["<script>", "<!--", "<?target", "<!DOCTYPE", "<![CDATA["] {
        for prefix in ["- ", "> "] {
            for between in ["", "  \n", "  \n  \n"] {
                for following in ["- x", "> x", "text", "", "\ntext"] {
                    for ending in ["\n", "\r", "\r\n"] {
                        let source = format!("{prefix}{opening}\n{between}{following}")
                            .replace('\n', ending);
                        assert_eq!(
                            to_html_with_options(&source, &options),
                            to_html_with_options(&source, &configured),
                            "{source:?}"
                        );
                        let values = |parse: &ParseOptions| {
                            EventParser::new(&source, parse)
                                .map(Result::unwrap)
                                .filter_map(|event| match event.kind {
                                    EventKind::Html { value, block } => Some((
                                        event.span,
                                        value.resolve(&source).unwrap().to_string(),
                                        block,
                                    )),
                                    _ => None,
                                })
                                .collect::<Vec<_>>()
                        };
                        assert_eq!(
                            values(&options.parse),
                            values(&configured.parse),
                            "{source:?}"
                        );
                    }
                }
            }
        }
    }
}

/// A namespaced tag name, as `html_tag_namespaces` reads it by default, is a prefix and a local
/// name divided by one `:`, each an ASCII letter followed by ASCII letters, digits and `-`, in open
/// and closing tags. Such a tag alone on its line starts an HTML block of kind 7, and any other
/// name with a `:` starts none, as `CommonMark` reads every name with one.
#[test]
fn namespaced_tag_names_start_html_blocks() {
    use base_markdown::{
        render_events,
        stream::{Event, EventKind, Text},
        Document,
    };
    let danger = |options: Options| Options {
        compile: CompileOptions {
            allow_dangerous_html: true,
            ..CompileOptions::default()
        },
        ..options
    };
    let (default, commonmark) = (danger(Options::default()), danger(Options::commonmark()));
    let accepted = [
        "<svg:circle/>",
        "</m:math>",
        "<a-b:c-d1>",
        "<A1:B-2 x=\"y\">",
        "</svg:rect >",
    ];
    let rejected = [
        "<a::b>", "<a:>", "<:a>", "<a:1>", "<a:b:c>", "<a:-b>", "</a::b>", "</a:>", "</:a>",
        "</a:1>", "</a:b:c>",
    ];
    let escaped = |source: &str| {
        source
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&quot;")
    };
    for source in accepted {
        assert_eq!(to_html_with_options(source, &default), source, "{source:?}");
        assert_eq!(
            to_html_with_options(source, &commonmark),
            format!("<p>{}</p>", escaped(source)),
            "{source:?}"
        );
    }
    for source in rejected {
        for options in [&default, &commonmark] {
            assert_eq!(
                to_html_with_options(source, options),
                format!("<p>{}</p>", escaped(source)),
                "{source:?}"
            );
        }
    }
    // A namespaced tag starts a block only alone on its line, so it interrupts no paragraph.
    assert_eq!(
        to_html_with_options("a\n<svg:circle/>", &default),
        "<p>a\n<svg:circle/></p>"
    );
    // A document's HTML block and a renderer's take the names the block parser reads.
    let document = Document::parse("<div>\n", &default.parse).unwrap();
    document.edit(base_markdown::MarkdownOptions::default(), |mut document| {
        let block = document.children(document.root_id()).next().unwrap();
        let html = |value: &'static str| EventKind::Html {
            value: Text::Literal(value),
            block: true,
        };
        let render = |value: &'static str| {
            let events = vec![
                EventKind::Start(base_markdown::stream::Tag::Document {
                    line_ending: None,
                    frontmatter: None,
                }),
                html(value),
                EventKind::End(base_markdown::stream::TagKind::Document),
            ];
            render_events(
                "",
                events
                    .into_iter()
                    .map(|kind| Ok(Event { kind, span: 0..0 })),
                &CompileOptions::default(),
                &mut String::new(),
            )
        };
        for value in accepted {
            document.set_kind(block, html(value)).unwrap();
            render(value).unwrap();
        }
        for value in rejected {
            assert!(
                matches!(
                    document.set_kind(block, html(value)),
                    Err(base_markdown::stream::StreamError::InvalidValue)
                ),
                "{:?}",
                value
            );
            assert!(
                matches!(
                    render(value),
                    Err(base_markdown::stream::StreamError::InvalidValue)
                ),
                "{:?}",
                value
            );
        }
    });
}

/// By default, an HTML block of kind 6 or 7 continues across blank lines only before more HTML
/// (`ParseOptions::html_block_blank_lines`), so README shapes that mix HTML and Markdown render as
/// `CommonMark` renders them, and HTML that agents write with blank lines between nested
/// elements, which `CommonMark` reads in part as indented code, stays one HTML block. The
/// README fixtures are written for this test after shapes found in crate READMEs.
#[test]
fn html_blocks_continue_across_blank_lines_only_before_html() {
    let options = Options {
        compile: CompileOptions {
            allow_dangerous_html: true,
            ..CompileOptions::default()
        },
        ..Options::default()
    };
    let commonmark = Options {
        parse: ParseOptions::commonmark(),
        compile: options.compile.clone(),
    };
    // Rendered as `CommonMark` renders them.
    for source in [
        // Badges indented in a centered block.
        "<div align=\"center\">\n\n  [![Build](https://ci.example/badge.svg)](https://ci.example)\n  [![Crate](https://img.example/crate.svg)](https://crates.example)\n\n</div>\n",
        // A heading at the margin after a closing tag.
        "<div align=\"center\">\n  <img src=\"logo.png\">\n</div>\n\n### Supported functions\n\n- a\n",
        // A paragraph that starts with inline HTML after a blank line in a block.
        "<p align=\"center\">\n  <img src=\"logo.png\" width=\"100\">\n\n  <strong>A project of the example foundation</strong>\n</p>\n",
        // Markdown inside `<details>`, at the margin and indented.
        "<details>\n<summary>More</summary>\n\n**bold**\n\n</details>\n",
        "<details>\n  <summary>Example</summary>\n\n  Run `cargo test`.\n\n  ```sh\n  cargo test\n  ```\n</details>\n",
        // An image and a caption in an item, which a blank line makes loose.
        "- <img src=\"a.png\">\n\n  Caption\n- Next\n",
        // A `<pre>` with a blank line after a block starts its own block.
        "<div>\n\n<pre>\na\n\nb\n</pre>\n",
    ] {
        assert_eq!(
            to_html_with_options(source, &options),
            to_html_with_options(source, &commonmark),
            "{:?}",
            source
        );
    }
    // Agent HTML stays one HTML block, as written, where `CommonMark` reads indented code.
    for source in [
        "<div class=\"card\">\n  <div class=\"body\">\n    <p>a</p>\n\n    <p>b</p>\n  </div>\n</div>",
        "<div class=\"card\">\n\t<div class=\"body\">\n\t\t<p>a</p>\n\n\t\t<p>b</p>\n\t</div>\n</div>",
        "<table>\n  <tr>\n    <td>a</td>\n\n    <td>b</td>\n  </tr>\n</table>",
        "<table>\n\t<tr>\n\t\t<td>a</td>\n\n\t\t<td>b</td>\n\t</tr>\n</table>",
        "<div>\n  <section>\n    <p>a</p>\n\n    <!-- next -->\n    <p>b</p>\n  </section>\n</div>",
        // The `CommonMark` example of indented, blank-line delimited HTML.
        "<table>\n\n  <tr>\n\n    <td>\n      Hi\n    </td>\n\n  </tr>\n\n</table>",
    ] {
        assert_eq!(to_html_with_options(source, &options), source);
        assert!(
            to_html_with_options(source, &commonmark).contains("<pre><code>"),
            "{:?}",
            source
        );
    }
}

/// Under `html_block_blank_lines`, as by default, a comment, `<pre>`, `<script>` or other block
/// of kinds 1–5 that continues an HTML block of kind 6 or 7 after a blank line runs to its own
/// end condition, over blank lines in it, as in `CommonMark`, and the block of kind 6 or 7 goes
/// on after it; one that no line closes runs to the end of its container.
#[test]
fn continued_html_of_kinds_1_to_5_runs_to_its_end() {
    let options = Options {
        compile: CompileOptions {
            allow_dangerous_html: true,
            ..CompileOptions::default()
        },
        ..Options::default()
    };
    for (source, expected) in [
        (
            "<div>\n\n    <!--\n    a\n\n    b\n    -->\n\nTail paragraph.",
            "<div>\n\n    <!--\n    a\n\n    b\n    -->\n<p>Tail paragraph.</p>",
        ),
        (
            "<div>\n\n    <script>\n    let a = 1;\n\n    let b = 2;\n    </script>\n</div>",
            "<div>\n\n    <script>\n    let a = 1;\n\n    let b = 2;\n    </script>\n</div>",
        ),
        (
            "<details>\n\n    <pre>\n    one\n\n    two\n    </pre>\n</details>",
            "<details>\n\n    <pre>\n    one\n\n    two\n    </pre>\n</details>",
        ),
        (
            "<div>\n\n    <style>\n\n    </style>\n\ntext",
            "<div>\n\n    <style>\n\n    </style>\n<p>text</p>",
        ),
        (
            "<div>\n\n    <textarea>\n\n    </textarea>\n\ntext",
            "<div>\n\n    <textarea>\n\n    </textarea>\n<p>text</p>",
        ),
        (
            "<div>\n\n    <?php\n\n    ?>\n\ntext",
            "<div>\n\n    <?php\n\n    ?>\n<p>text</p>",
        ),
        (
            "<div>\n\n    <!DOCTYPE\n\n    html>\n\ntext",
            "<div>\n\n    <!DOCTYPE\n\n    html>\n<p>text</p>",
        ),
        (
            "<div>\n\n    <![CDATA[\n\n    ]]>\n\ntext",
            "<div>\n\n    <![CDATA[\n\n    ]]>\n<p>text</p>",
        ),
        // After its end condition, the block of kind 6 or 7 takes the lines up to a blank line,
        // and continues over blank lines only before more HTML.
        (
            "<div>\n\n    <!-- a\n\n    b -->\n    text\n  <p>x</p>\n\n  <p>y</p>\n\ntext",
            "<div>\n\n    <!-- a\n\n    b -->\n    text\n  <p>x</p>\n\n  <p>y</p>\n<p>text</p>",
        ),
        // One that no line closes runs to the end of its container, or of the document.
        (
            "- <div>\n\n      <!--\n\n      a\n- b",
            "<ul>\n<li>\n<div>\n\n    <!--\n\n    a\n</li>\n<li>b</li>\n</ul>",
        ),
        (
            "> <div>\n>\n>     <pre>\n>\n> a\n\nb",
            "<blockquote>\n<div>\n\n    <pre>\n\na\n</blockquote>\n<p>b</p>",
        ),
        ("<div>\n\n    <!--\n\ntext", "<div>\n\n    <!--\n\ntext"),
    ] {
        assert_eq!(
            to_html_with_options(source, &options),
            expected,
            "{:?}",
            source
        );
    }
}

/// Markdown files on this machine, such as crate READMEs, render with the default options as
/// `CommonMark` renders them, but for whitespace, as `html_block_blank_lines` keeps blank lines
/// inside HTML, and for HTML that `CommonMark` reads as indented code: every file with another
/// difference is listed. Each difference is classified on its own: the two readings are aligned
/// on block boundaries, the runs of blocks that end at the same place in the source in both,
/// and a run of one container that each reads the same way is compared block by block in it,
/// so a difference where `CommonMark` reads indented code hides no other in the same file. It
/// reads the `.md` files under the directories in `MARKDOWN_CORPUS`, divided by `:`, or
/// `~/.cargo/registry/src`, and commits none. Run it with
/// `CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS=true MARKDOWN_CORPUS=~/.cargo/registry/src:~/Developer
/// cargo test --release --test html_flow -- --ignored local_markdown`, with debug assertions so
/// that each parsed document's values are still checked, which release builds trust (#212).
#[test]
#[ignore = "reads Markdown files outside the repository"]
fn local_markdown_renders_as_commonmark() {
    use std::path::PathBuf;
    fn files(directory: PathBuf, found: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(&directory) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name();
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => {
                    if ![".git", "target", "node_modules"]
                        .iter()
                        .any(|skip| name == *skip)
                    {
                        files(path, found);
                    }
                }
                Ok(kind)
                    if kind.is_file()
                        && path
                            .extension()
                            .is_some_and(|extension| extension.eq_ignore_ascii_case("md")) =>
                {
                    found.push(path);
                }
                _ => {}
            }
        }
    }
    let home = std::env::var("HOME").unwrap_or_default();
    let corpus = std::env::var("MARKDOWN_CORPUS")
        .unwrap_or_else(|_| format!("{}/.cargo/registry/src", home));
    let mut found = Vec::new();
    for directory in corpus.split(':') {
        let directory = match directory.strip_prefix("~/") {
            Some(rest) => format!("{}/{}", home, rest),
            None => directory.to_owned(),
        };
        files(PathBuf::from(directory), &mut found);
    }
    let options = Options {
        compile: CompileOptions {
            allow_dangerous_html: true,
            ..CompileOptions::default()
        },
        ..Options::default()
    };
    let mut commonmark = Options {
        compile: options.compile.clone(),
        ..Options::default()
    };
    commonmark.parse.html_block_blank_lines = false;
    let (mut read, mut whitespace, mut code, mut code_runs) = (0, 0, 0, 0);
    let mut differ = Vec::new();
    for path in found {
        let Ok(source) = std::fs::read_to_string(&path) else {
            continue;
        };
        read += 1;
        if to_html_with_options(&source, &options) == to_html_with_options(&source, &commonmark) {
            continue;
        }
        let default = Document::parse(source.as_str(), &options.parse).unwrap();
        let strict = Document::parse(source.as_str(), &commonmark.parse).unwrap();
        let mut runs = Runs::default();
        runs.compare(
            (&default, blocks(default.root())),
            (&strict, blocks(strict.root())),
            &options.compile,
        );
        if !runs.other.is_empty() {
            differ.push((path, runs.other));
        } else if runs.code > 0 {
            code += 1;
            code_runs += runs.code;
        } else {
            whitespace += 1;
        }
    }
    eprintln!(
        "{} files: {} differ in whitespace, {} where CommonMark reads indented code ({} runs), {} otherwise",
        read,
        whitespace,
        code,
        code_runs,
        differ.len()
    );
    assert!(differ.is_empty(), "{:#?}", differ);
}

/// The flow children of `parent`, without separators.
fn blocks<S: AsRef<str>>(parent: NodeRef<'_, Committed, S>) -> Vec<NodeRef<'_, Committed, S>> {
    parent
        .children()
        .filter(|node| !matches!(node.kind(), EventKind::Separator { .. }))
        .collect()
}

/// How the runs of aligned blocks of two readings of one source differ.
#[derive(Default)]
struct Runs {
    /// Runs that differ where the second reading has indented code.
    code: usize,
    /// The HTML of each other run that differs, other than in whitespace, in both readings.
    other: Vec<(String, String)>,
}

impl Runs {
    /// Compare the blocks of two readings, aligned on the runs of them that end at the same
    /// place in the source, recursing into a run of one container that both read the same way.
    fn compare<'a, S: AsRef<str>>(
        &mut self,
        (first, mut left): (&'a Document<S>, Vec<NodeRef<'a, Committed, S>>),
        (second, mut right): (&'a Document<S>, Vec<NodeRef<'a, Committed, S>>),
        options: &CompileOptions,
    ) {
        left.reverse();
        right.reverse();
        while !left.is_empty() || !right.is_empty() {
            let (mut run_left, mut run_right) = (Vec::new(), Vec::new());
            run_left.extend(left.pop());
            run_right.extend(right.pop());
            // Take blocks from the side that ends first until both end at the same place.
            loop {
                let left_end = run_left.last().map_or(0, |node| node.span().end);
                let right_end = run_right.last().map_or(0, |node| node.span().end);
                if left_end == right_end {
                    break;
                }
                let taken = if left_end < right_end {
                    left.pop().map(|node| run_left.push(node))
                } else {
                    right.pop().map(|node| run_right.push(node))
                };
                if taken.is_none() {
                    // One side has no more blocks: the run takes the rest of the other.
                    run_left.extend(left.drain(..).rev());
                    run_right.extend(right.drain(..).rev());
                    break;
                }
            }
            self.run(first, &run_left, second, &run_right, options);
        }
    }

    fn run<'a, S: AsRef<str>>(
        &mut self,
        first: &'a Document<S>,
        left: &[NodeRef<'a, Committed, S>],
        second: &'a Document<S>,
        right: &[NodeRef<'a, Committed, S>],
        options: &CompileOptions,
    ) {
        // The HTML of `nodes`, each rendered in the start and end events of its ancestors, from
        // the document's down, as a list item renders only in its list, without whitespace.
        let html = |document: &'a Document<S>, nodes: &[NodeRef<'a, Committed, S>]| {
            let mut html = String::new();
            let resolution = document.resolve();
            for &node in nodes {
                let ancestors: Vec<_> =
                    core::iter::successors(node.parent(), |node| node.parent()).collect();
                let starts = ancestors.iter().rev().map(|&ancestor| {
                    resolution
                        .at(ancestor)
                        .unwrap()
                        .subtree_events()
                        .next()
                        .unwrap()
                });
                let ends = ancestors.iter().map(|&ancestor| {
                    resolution
                        .at(ancestor)
                        .unwrap()
                        .subtree_events()
                        .last()
                        .unwrap()
                });
                let events = starts
                    .chain(resolution.at(node).unwrap().subtree_events())
                    .chain(ends);
                let mut one = String::new();
                match base_markdown::render_events(document.source(), events, options, &mut one) {
                    Ok(()) => html.push_str(&one),
                    // A footnote call renders only with its definition, so a block that holds
                    // one is compared by its events, which come from the same source.
                    Err(_) => {
                        for event in resolution.at(node).unwrap().subtree_events() {
                            html.push_str(&format!("{:?} ", event.unwrap().kind));
                        }
                    }
                }
                // Blocks rendered apart are apart in the HTML too.
                html.push(' ');
            }
            html.split_whitespace().collect::<Vec<_>>().join(" ")
        };
        let (left_html, right_html) = (html(first, left), html(second, right));
        if left_html == right_html {
            return;
        }
        // One container of blocks that both read the same way: compare the blocks in it.
        if let ([one], [other]) = (left, right) {
            if matches!(
                one.kind(),
                EventKind::Start(
                    Tag::List { .. }
                        | Tag::Item { .. }
                        | Tag::BlockQuote
                        | Tag::FootnoteDefinition { .. }
                )
            ) && format!("{:?}", one.kind()) == format!("{:?}", other.kind())
                && one.span() == other.span()
            {
                self.compare((first, blocks(*one)), (second, blocks(*other)), options);
                return;
            }
        }
        let indented_code = right.iter().any(|&block| {
            block
                .descendants()
                .any(|node| matches!(node.kind(), EventKind::CodeBlock { fence: None, .. }))
        });
        if indented_code {
            self.code += 1;
        } else {
            self.other.push((left_html, right_html));
        }
    }
}
