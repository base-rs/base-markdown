// Released under the MIT License.
// Copyright, 2022, by Bernhard Berger.
// Copyright, 2022-2024, by Titus Wormer.
// Copyright, 2026, by Samuel Williams.

mod support;
use base_markdown::stream::{EventKind, Tag};
use base_markdown::{
    message, to_html, to_html_with_options, CompileOptions, Document, MarkdownOptions, NodeId,
    Options, ParseOptions,
};
use pretty_assertions::assert_eq;
use support::fixture::parse_fixture;
use support::fixture::to_markdown;
use support::fixture::Position;
use support::fixture::{
    Blockquote, FootnoteDefinition, Heading, List, ListItem, Node, Paragraph, Root, Text,
};
use support::linear::{assert_linear, timed};
use support::normalized;
use support::session::Read;

#[test]
fn list() -> Result<(), message::Message> {
    let danger = Options {
        compile: CompileOptions {
            allow_dangerous_html: true,
            allow_dangerous_protocol: true,
            ..Default::default()
        },
        ..Default::default()
    };

    assert_eq!(
        to_html(
            "A paragraph\nwith two lines.\n\n    indented code\n\n> A block quote."),
        "<p>A paragraph\nwith two lines.</p>\n<pre><code>indented code\n</code></pre>\n<blockquote>\n<p>A block quote.</p>\n</blockquote>",
        "should support documents"
    );

    assert_eq!(
        to_html("1.  a\n    b.\n\n        c\n\n    > d."),
        "<ol>\n<li>\n<p>a\nb.</p>\n<pre><code>c\n</code></pre>\n<blockquote>\n<p>d.</p>\n</blockquote>\n</li>\n</ol>",
        "should support documents in list items"
    );

    assert_eq!(
        to_html("- one\n\n two"),
        "<ul>\n<li>one</li>\n</ul>\n<p>two</p>",
        "should not support 1 space for a two-character list prefix"
    );

    assert_eq!(
        to_html("- a\n\n  b"),
        "<ul>\n<li>\n<p>a</p>\n<p>b</p>\n</li>\n</ul>",
        "should support blank lines in list items"
    );

    assert_eq!(
        to_html(" -    one\n\n     two"),
        "<ul>\n<li>one</li>\n</ul>\n<pre><code> two\n</code></pre>",
        "should support indented code after lists"
    );

    assert_eq!(
        to_html("   > > 1.  one\n>>\n>>     two"),
        "<blockquote>\n<blockquote>\n<ol>\n<li>\n<p>one</p>\n<p>two</p>\n</li>\n</ol>\n</blockquote>\n</blockquote>",
        "should support proper indent mixed w/ block quotes (1)"
    );

    assert_eq!(
        to_html(">>- one\n>>\n  >  > two"),
        "<blockquote>\n<blockquote>\n<ul>\n<li>one</li>\n</ul>\n<p>two</p>\n</blockquote>\n</blockquote>",
        "should support proper indent mixed w/ block quotes (2)"
    );

    assert_eq!(
        to_html("-one\n\n2.two"),
        "<p>-one</p>\n<p>2.two</p>",
        "should not support a missing space after marker"
    );

    assert_eq!(
        to_html("- foo\n\n\n  bar"),
        "<ul>\n<li>\n<p>foo</p>\n<p>bar</p>\n</li>\n</ul>",
        "should support multiple blank lines between items"
    );

    assert_eq!(
        to_html("1.  foo\n\n    ```\n    bar\n    ```\n\n    baz\n\n    > bam"),
        "<ol>\n<li>\n<p>foo</p>\n<pre><code>bar\n</code></pre>\n<p>baz</p>\n<blockquote>\n<p>bam</p>\n</blockquote>\n</li>\n</ol>",
        "should support flow in items"
    );

    assert_eq!(
        to_html("- Foo\n\n      bar\n\n\n      baz"),
        "<ul>\n<li>\n<p>Foo</p>\n<pre><code>bar\n\n\nbaz\n</code></pre>\n</li>\n</ul>",
        "should support blank lines in indented code in items"
    );

    assert_eq!(
        to_html("123456789. ok"),
        "<ol start=\"123456789\">\n<li>ok</li>\n</ol>",
        "should support start on the first list item"
    );

    assert_eq!(
        to_html("1234567890. not ok"),
        "<p>1234567890. not ok</p>",
        "should not support ordered item values over 10 digits"
    );

    assert_eq!(
        to_html("0. ok"),
        "<ol start=\"0\">\n<li>ok</li>\n</ol>",
        "should support ordered item values of `0`"
    );

    assert_eq!(
        to_html("003. ok"),
        "<ol start=\"3\">\n<li>ok</li>\n</ol>",
        "should support ordered item values starting w/ `0`s"
    );

    assert_eq!(
        to_html("-1. not ok"),
        "<p>-1. not ok</p>",
        "should not support “negative” ordered item values"
    );

    assert_eq!(
        to_html("- foo\n\n      bar"),
        "<ul>\n<li>\n<p>foo</p>\n<pre><code>bar\n</code></pre>\n</li>\n</ul>",
        "should support indented code in list items (1)"
    );

    assert_eq!(
        to_html("  10.  foo\n\n           bar"),
        "<ol start=\"10\">\n<li>\n<p>foo</p>\n<pre><code>bar\n</code></pre>\n</li>\n</ol>",
        "should support indented code in list items (2)"
    );

    assert_eq!(
        to_html("    indented code\n\nparagraph\n\n    more code"),
        "<pre><code>indented code\n</code></pre>\n<p>paragraph</p>\n<pre><code>more code\n</code></pre>",
        "should support indented code in list items (3)"
    );

    assert_eq!(
        to_html("1.     indented code\n\n   paragraph\n\n       more code"),
        "<ol>\n<li>\n<pre><code>indented code\n</code></pre>\n<p>paragraph</p>\n<pre><code>more code\n</code></pre>\n</li>\n</ol>",
        "should support indented code in list items (4)"
    );

    assert_eq!(
        to_html("1.      indented code\n\n   paragraph\n\n       more code"),
        "<ol>\n<li>\n<pre><code> indented code\n</code></pre>\n<p>paragraph</p>\n<pre><code>more code\n</code></pre>\n</li>\n</ol>",
        "should support indented code in list items (5)"
    );

    assert_eq!(
        to_html("   foo\n\nbar"),
        "<p>foo</p>\n<p>bar</p>",
        "should support indented code in list items (6)"
    );

    assert_eq!(
        to_html("-    foo\n\n  bar"),
        "<ul>\n<li>foo</li>\n</ul>\n<p>bar</p>",
        "should support indented code in list items (7)"
    );

    assert_eq!(
        to_html("-  foo\n\n   bar"),
        "<ul>\n<li>\n<p>foo</p>\n<p>bar</p>\n</li>\n</ul>",
        "should support indented code in list items (8)"
    );

    assert_eq!(
        to_html("-\n  foo\n-\n  ```\n  bar\n  ```\n-\n      baz"),
        "<ul>\n<li>foo</li>\n<li>\n<pre><code>bar\n</code></pre>\n</li>\n<li>\n<pre><code>baz\n</code></pre>\n</li>\n</ul>",
        "should support blank first lines (1)"
    );

    assert_eq!(
        to_html("-   \n  foo"),
        "<ul>\n<li>foo</li>\n</ul>",
        "should support blank first lines (2)"
    );

    assert_eq!(
        to_html("-\n\n  foo"),
        "<ul>\n<li></li>\n</ul>\n<p>foo</p>",
        "should support empty only items"
    );

    assert_eq!(
        to_html("- foo\n-\n- bar"),
        "<ul>\n<li>foo</li>\n<li></li>\n<li>bar</li>\n</ul>",
        "should support empty continued items"
    );

    assert_eq!(
        to_html("- foo\n-   \n- bar"),
        "<ul>\n<li>foo</li>\n<li></li>\n<li>bar</li>\n</ul>",
        "should support blank continued items"
    );

    assert_eq!(
        to_html("1. foo\n2.\n3. bar"),
        "<ol>\n<li>foo</li>\n<li></li>\n<li>bar</li>\n</ol>",
        "should support empty continued items (ordered)"
    );

    assert_eq!(
        to_html("*"),
        "<ul>\n<li></li>\n</ul>",
        "should support a single empty item"
    );

    assert_eq!(
        to_html("foo\n*\n\nfoo\n1."),
        "<p>foo\n*</p>\n<p>foo\n1.</p>",
        "should not support empty items to interrupt paragraphs"
    );

    assert_eq!(
        to_html(
            " 1.  A paragraph\n     with two lines.\n\n         indented code\n\n     > A block quote."),
        "<ol>\n<li>\n<p>A paragraph\nwith two lines.</p>\n<pre><code>indented code\n</code></pre>\n<blockquote>\n<p>A block quote.</p>\n</blockquote>\n</li>\n</ol>",
        "should support indenting w/ 1 space"
    );

    assert_eq!(
        to_html(
            "  1.  A paragraph\n      with two lines.\n\n          indented code\n\n      > A block quote."),
        "<ol>\n<li>\n<p>A paragraph\nwith two lines.</p>\n<pre><code>indented code\n</code></pre>\n<blockquote>\n<p>A block quote.</p>\n</blockquote>\n</li>\n</ol>",
        "should support indenting w/ 2 spaces"
    );

    assert_eq!(
        to_html(
            "   1.  A paragraph\n       with two lines.\n\n           indented code\n\n       > A block quote."),
        "<ol>\n<li>\n<p>A paragraph\nwith two lines.</p>\n<pre><code>indented code\n</code></pre>\n<blockquote>\n<p>A block quote.</p>\n</blockquote>\n</li>\n</ol>",
        "should support indenting w/ 3 spaces"
    );

    assert_eq!(
        to_html(
            "    1.  A paragraph\n        with two lines.\n\n            indented code\n\n        > A block quote."),
        "<pre><code>1.  A paragraph\n    with two lines.\n\n        indented code\n\n    &gt; A block quote.\n</code></pre>",
        "should not support indenting w/ 4 spaces"
    );

    assert_eq!(
        to_html(
            "  1.  A paragraph\nwith two lines.\n\n          indented code\n\n      > A block quote."),
        "<ol>\n<li>\n<p>A paragraph\nwith two lines.</p>\n<pre><code>indented code\n</code></pre>\n<blockquote>\n<p>A block quote.</p>\n</blockquote>\n</li>\n</ol>",
        "should support lazy lines"
    );

    assert_eq!(
        to_html("  1.  A paragraph\n    with two lines."),
        "<ol>\n<li>A paragraph\nwith two lines.</li>\n</ol>",
        "should support partially lazy lines"
    );

    assert_eq!(
        to_html("> 1. > Blockquote\ncontinued here."),
        "<blockquote>\n<ol>\n<li>\n<blockquote>\n<p>Blockquote\ncontinued here.</p>\n</blockquote>\n</li>\n</ol>\n</blockquote>",
        "should support lazy lines combined w/ other containers"
    );

    assert_eq!(
        to_html("> 1. > Blockquote\n> continued here."),
        "<blockquote>\n<ol>\n<li>\n<blockquote>\n<p>Blockquote\ncontinued here.</p>\n</blockquote>\n</li>\n</ol>\n</blockquote>",
        "should support partially continued, partially lazy lines combined w/ other containers"
    );

    assert_eq!(
        to_html("- [\na"),
        "<ul>\n<li>[\na</li>\n</ul>",
        "should support lazy, definition-like lines"
    );

    assert_eq!(
        to_html("- [a]: b\nc"),
        "<ul>\n<li>c</li>\n</ul>",
        "should support a definition, followed by a lazy paragraph"
    );

    assert_eq!(
        to_html("- foo\n  - bar\n    - baz\n      - boo"),
        "<ul>\n<li>foo\n<ul>\n<li>bar\n<ul>\n<li>baz\n<ul>\n<li>boo</li>\n</ul>\n</li>\n</ul>\n</li>\n</ul>\n</li>\n</ul>",
        "should support sublists w/ enough spaces (1)"
    );

    assert_eq!(
        to_html("- foo\n - bar\n  - baz\n   - boo"),
        "<ul>\n<li>foo</li>\n<li>bar</li>\n<li>baz</li>\n<li>boo</li>\n</ul>",
        "should not support sublists w/ too few spaces"
    );

    assert_eq!(
        to_html("10) foo\n    - bar"),
        "<ol start=\"10\">\n<li>foo\n<ul>\n<li>bar</li>\n</ul>\n</li>\n</ol>",
        "should support sublists w/ enough spaces (2)"
    );

    assert_eq!(
        to_html("10) foo\n   - bar"),
        "<ol start=\"10\">\n<li>foo</li>\n</ol>\n<ul>\n<li>bar</li>\n</ul>",
        "should not support sublists w/ too few spaces (2)"
    );

    assert_eq!(
        to_html("- - foo"),
        "<ul>\n<li>\n<ul>\n<li>foo</li>\n</ul>\n</li>\n</ul>",
        "should support sublists (1)"
    );

    assert_eq!(
        to_html("1. - 2. foo"),
        "<ol>\n<li>\n<ul>\n<li>\n<ol start=\"2\">\n<li>foo</li>\n</ol>\n</li>\n</ul>\n</li>\n</ol>",
        "should support sublists (2)"
    );

    assert_eq!(
        to_html("- # Foo\n- Bar\n  ---\n  baz"),
        "<ul>\n<li>\n<h1>Foo</h1>\n</li>\n<li>\n<h2>Bar</h2>\nbaz</li>\n</ul>",
        "should support headings in list items"
    );

    assert_eq!(
        to_html("- foo\n- bar\n+ baz"),
        "<ul>\n<li>foo</li>\n<li>bar</li>\n</ul>\n<ul>\n<li>baz</li>\n</ul>",
        "should support a new list by changing the marker (unordered)"
    );

    assert_eq!(
        to_html("1. foo\n2. bar\n3) baz"),
        "<ol>\n<li>foo</li>\n<li>bar</li>\n</ol>\n<ol start=\"3\">\n<li>baz</li>\n</ol>",
        "should support a new list by changing the marker (ordered)"
    );

    assert_eq!(
        to_html("Foo\n- bar\n- baz"),
        "<p>Foo</p>\n<ul>\n<li>bar</li>\n<li>baz</li>\n</ul>",
        "should support interrupting a paragraph"
    );

    assert_eq!(
        to_html("a\n2. b"),
        "<p>a\n2. b</p>",
        "should not support interrupting a paragraph with a non-1 numbered item"
    );

    assert_eq!(
        to_html("\n2. a"),
        "<ol start=\"2\">\n<li>a</li>\n</ol>",
        "should “interrupt” a blank line (1)"
    );

    assert_eq!(
        to_html("a\n\n2. b"),
        "<p>a</p>\n<ol start=\"2\">\n<li>b</li>\n</ol>",
        "should “interrupt” a blank line (2)"
    );

    assert_eq!(
        to_html("a\n1. b"),
        "<p>a</p>\n<ol>\n<li>b</li>\n</ol>",
        "should support interrupting a paragraph with a 1 numbered item"
    );

    assert_eq!(
        to_html("- foo\n\n- bar\n\n\n- baz"),
        "<ul>\n<li>\n<p>foo</p>\n</li>\n<li>\n<p>bar</p>\n</li>\n<li>\n<p>baz</p>\n</li>\n</ul>",
        "should support blank lines between items (1)"
    );

    assert_eq!(
        to_html("- foo\n  - bar\n    - baz\n\n\n      bim"),
        "<ul>\n<li>foo\n<ul>\n<li>bar\n<ul>\n<li>\n<p>baz</p>\n<p>bim</p>\n</li>\n</ul>\n</li>\n</ul>\n</li>\n</ul>",
        "should support blank lines between items (2)"
    );

    assert_eq!(
        to_html_with_options("- foo\n- bar\n\n<!-- -->\n\n- baz\n- bim", &danger),
        "<ul>\n<li>foo</li>\n<li>bar</li>\n</ul>\n<!-- -->\n<ul>\n<li>baz</li>\n<li>bim</li>\n</ul>",
        "should support HTML comments between lists"
    );

    assert_eq!(
        to_html_with_options("-   foo\n\n    notcode\n\n-   foo\n\n<!-- -->\n\n    code", &danger),
        "<ul>\n<li>\n<p>foo</p>\n<p>notcode</p>\n</li>\n<li>\n<p>foo</p>\n</li>\n</ul>\n<!-- -->\n<pre><code>code\n</code></pre>",
        "should support HTML comments between lists and indented code"
    );

    assert_eq!(
        to_html("- a\n - b\n  - c\n   - d\n  - e\n - f\n- g"),
        "<ul>\n<li>a</li>\n<li>b</li>\n<li>c</li>\n<li>d</li>\n<li>e</li>\n<li>f</li>\n<li>g</li>\n</ul>",
        "should not support lists in lists w/ too few spaces (1)"
    );

    assert_eq!(
        to_html("1. a\n\n  2. b\n\n   3. c"),
        "<ol>\n<li>\n<p>a</p>\n</li>\n<li>\n<p>b</p>\n</li>\n<li>\n<p>c</p>\n</li>\n</ol>",
        "should not support lists in lists w/ too few spaces (2)"
    );

    assert_eq!(
        to_html("- a\n - b\n  - c\n   - d\n    - e"),
        "<ul>\n<li>a</li>\n<li>b</li>\n<li>c</li>\n<li>d\n- e</li>\n</ul>",
        "should not support lists in lists w/ too few spaces (3)"
    );

    assert_eq!(
        to_html("1. a\n\n  2. b\n\n    3. c"),
        "<ol>\n<li>\n<p>a</p>\n</li>\n<li>\n<p>b</p>\n</li>\n</ol>\n<pre><code>3. c\n</code></pre>",
        "should not support lists in lists w/ too few spaces (3)"
    );

    assert_eq!(
        to_html("- a\n- b\n\n- c"),
        "<ul>\n<li>\n<p>a</p>\n</li>\n<li>\n<p>b</p>\n</li>\n<li>\n<p>c</p>\n</li>\n</ul>",
        "should support loose lists w/ a blank line between (1)"
    );

    assert_eq!(
        to_html("* a\n*\n\n* c"),
        "<ul>\n<li>\n<p>a</p>\n</li>\n<li></li>\n<li>\n<p>c</p>\n</li>\n</ul>",
        "should support loose lists w/ a blank line between (2)"
    );

    assert_eq!(
        to_html("- a\n- b\n\n  c\n- d"),
        "<ul>\n<li>\n<p>a</p>\n</li>\n<li>\n<p>b</p>\n<p>c</p>\n</li>\n<li>\n<p>d</p>\n</li>\n</ul>",
        "should support loose lists w/ a blank line in an item (1)"
    );

    assert_eq!(
        to_html("- a\n- b\n\n  [ref]: /url\n- d"),
        "<ul>\n<li>\n<p>a</p>\n</li>\n<li>\n<p>b</p>\n</li>\n<li>\n<p>d</p>\n</li>\n</ul>",
        "should support loose lists w/ a blank line in an item (2)"
    );

    assert_eq!(
        to_html("- a\n- ```\n  b\n\n\n  ```\n- c"),
        "<ul>\n<li>a</li>\n<li>\n<pre><code>b\n\n\n</code></pre>\n</li>\n<li>c</li>\n</ul>",
        "should support tight lists w/ a blank line in fenced code"
    );

    assert_eq!(
        to_html("- a\n  - b\n\n    c\n- d"),
        "<ul>\n<li>a\n<ul>\n<li>\n<p>b</p>\n<p>c</p>\n</li>\n</ul>\n</li>\n<li>d</li>\n</ul>",
        "should support tight lists w/ a blank line in a sublist"
    );

    assert_eq!(
        to_html("* a\n  > b\n  >\n* c"),
        "<ul>\n<li>a\n<blockquote>\n<p>b</p>\n</blockquote>\n</li>\n<li>c</li>\n</ul>",
        "should support tight lists w/ a blank line in a block quote"
    );

    assert_eq!(
        to_html("- a\n  > b\n  ```\n  c\n  ```\n- d"),
        "<ul>\n<li>a\n<blockquote>\n<p>b</p>\n</blockquote>\n<pre><code>c\n</code></pre>\n</li>\n<li>d</li>\n</ul>",
        "should support tight lists w/ flow w/o blank line"
    );

    assert_eq!(
        to_html("- a"),
        "<ul>\n<li>a</li>\n</ul>",
        "should support tight lists w/ a single content"
    );

    assert_eq!(
        to_html("- a\n  - b"),
        "<ul>\n<li>a\n<ul>\n<li>b</li>\n</ul>\n</li>\n</ul>",
        "should support tight lists w/ a sublist"
    );

    assert_eq!(
        to_html("1. ```\n   foo\n   ```\n\n   bar"),
        "<ol>\n<li>\n<pre><code>foo\n</code></pre>\n<p>bar</p>\n</li>\n</ol>",
        "should support loose lists w/ a blank line in an item"
    );

    assert_eq!(
        to_html("* foo\n  * bar\n\n  baz"),
        "<ul>\n<li>\n<p>foo</p>\n<ul>\n<li>bar</li>\n</ul>\n<p>baz</p>\n</li>\n</ul>",
        "should support loose lists w/ tight sublists (1)"
    );

    assert_eq!(
        to_html("- a\n  - b\n  - c\n\n- d\n  - e\n  - f"),
        "<ul>\n<li>\n<p>a</p>\n<ul>\n<li>b</li>\n<li>c</li>\n</ul>\n</li>\n<li>\n<p>d</p>\n<ul>\n<li>e</li>\n<li>f</li>\n</ul>\n</li>\n</ul>",
        "should support loose lists w/ tight sublists (2)"
    );

    // Extra.
    assert_eq!(
        to_html("* a\n*\n\n  \n\t\n* b"),
        "<ul>\n<li>\n<p>a</p>\n</li>\n<li></li>\n<li>\n<p>b</p>\n</li>\n</ul>",
        "should support continued list items after an empty list item w/ many blank lines"
    );

    assert_eq!(
        to_html("*\n  ~~~p\n\n  ~~~"),
        "<ul>\n<li>\n<pre><code class=\"language-p\">\n</code></pre>\n</li>\n</ul>",
        "should support blank lines in code after an initial blank line"
    );

    assert_eq!(
        to_html(
            "* a tight item that ends with an html element: `x`\n\nParagraph"),
        "<ul>\n<li>a tight item that ends with an html element: <code>x</code></li>\n</ul>\n<p>Paragraph</p>",
        "should ignore line endings after tight items ending in tags"
    );

    assert_eq!(
        to_html("*   foo\n\n*\n\n*   bar"),
        "<ul>\n<li>\n<p>foo</p>\n</li>\n<li></li>\n<li>\n<p>bar</p>\n</li>\n</ul>",
        "should support empty items in a spread list"
    );

    assert_eq!(
        to_html("- ```\n\n  ```"),
        "<ul>\n<li>\n<pre><code>\n</code></pre>\n</li>\n</ul>",
        "should remove indent of code (fenced) in list (0 space)"
    );

    assert_eq!(
        to_html("- ```\n \n  ```"),
        "<ul>\n<li>\n<pre><code>\n</code></pre>\n</li>\n</ul>",
        "should remove indent of code (fenced) in list (1 space)"
    );

    assert_eq!(
        to_html("- ```\n  \n  ```"),
        "<ul>\n<li>\n<pre><code>\n</code></pre>\n</li>\n</ul>",
        "should remove indent of code (fenced) in list (2 spaces)"
    );

    assert_eq!(
        to_html("- ```\n   \n  ```"),
        "<ul>\n<li>\n<pre><code> \n</code></pre>\n</li>\n</ul>",
        "should remove indent of code (fenced) in list (3 spaces)"
    );

    assert_eq!(
        to_html("- ```\n    \n  ```"),
        "<ul>\n<li>\n<pre><code>  \n</code></pre>\n</li>\n</ul>",
        "should remove indent of code (fenced) in list (4 spaces)"
    );

    assert_eq!(
        to_html("- ```\n\t\n  ```"),
        "<ul>\n<li>\n<pre><code>  \n</code></pre>\n</li>\n</ul>",
        "should remove indent of code (fenced) in list (1 tab)"
    );

    assert_eq!(
        to_html("- +\n-"),
        "<ul>\n<li>\n<ul>\n<li></li>\n</ul>\n</li>\n<li></li>\n</ul>",
        "should support complex nested and empty lists (1)"
    );

    assert_eq!(
        to_html("- 1.\n-"),
        "<ul>\n<li>\n<ol>\n<li></li>\n</ol>\n</li>\n<li></li>\n</ul>",
        "should support complex nested and empty lists (2)"
    );

    assert_eq!(
        to_html("* - +\n* -"),
        "<ul>\n<li>\n<ul>\n<li>\n<ul>\n<li></li>\n</ul>\n</li>\n</ul>\n</li>\n<li>\n<ul>\n<li></li>\n</ul>\n</li>\n</ul>",
        "should support complex nested and empty lists (3)"
    );

    assert_eq!(
        to_html_with_options("* a\n\n<!---->\n\n* b", &danger),
        "<ul>\n<li>a</li>\n</ul>\n<!---->\n<ul>\n<li>b</li>\n</ul>",
        "should support the common list breaking comment method"
    );

    assert_eq!(
        parse_fixture("* a", &Default::default())?,
        Node::Root(Root {
            children: vec![Node::List(List {
                ordered: false,
                spread: false,
                start: None,
                children: vec![Node::ListItem(ListItem {
                    checked: None,
                    spread: false,
                    children: vec![Node::Paragraph(Paragraph {
                        children: vec![Node::Text(Text {
                            value: "a".into(),
                            position: Some(Position::new(1, 3, 2, 1, 4, 3))
                        }),],
                        position: Some(Position::new(1, 3, 2, 1, 4, 3))
                    })],
                    position: Some(Position::new(1, 1, 0, 1, 4, 3))
                })],
                position: Some(Position::new(1, 1, 0, 1, 4, 3))
            })],
            position: Some(Position::new(1, 1, 0, 1, 4, 3))
        }),
        "should support lists, list items as `List`, `ListItem`s in mdast"
    );

    assert_eq!(
        parse_fixture("3. a\n4. b", &Default::default())?,
        Node::Root(Root {
            children: vec![Node::List(List {
                ordered: true,
                spread: false,
                start: Some(3),
                children: vec![
                    Node::ListItem(ListItem {
                        checked: None,
                        spread: false,
                        children: vec![Node::Paragraph(Paragraph {
                            children: vec![Node::Text(Text {
                                value: "a".into(),
                                position: Some(Position::new(1, 4, 3, 1, 5, 4))
                            }),],
                            position: Some(Position::new(1, 4, 3, 1, 5, 4))
                        })],
                        position: Some(Position::new(1, 1, 0, 1, 5, 4))
                    }),
                    Node::ListItem(ListItem {
                        checked: None,
                        spread: false,
                        children: vec![Node::Paragraph(Paragraph {
                            children: vec![Node::Text(Text {
                                value: "b".into(),
                                position: Some(Position::new(2, 4, 8, 2, 5, 9))
                            }),],
                            position: Some(Position::new(2, 4, 8, 2, 5, 9))
                        })],
                        position: Some(Position::new(2, 1, 5, 2, 5, 9))
                    })
                ],
                position: Some(Position::new(1, 1, 0, 2, 5, 9))
            })],
            position: Some(Position::new(1, 1, 0, 2, 5, 9))
        }),
        "should support `start` fields on `List` w/ `ordered: true` in mdast"
    );

    assert_eq!(
        parse_fixture("* a\n\n  b\n* c", &Default::default())?,
        Node::Root(Root {
            children: vec![Node::List(List {
                ordered: false,
                spread: false,
                start: None,
                children: vec![
                    Node::ListItem(ListItem {
                        checked: None,
                        spread: true,
                        children: vec![
                            Node::Paragraph(Paragraph {
                                children: vec![Node::Text(Text {
                                    value: "a".into(),
                                    position: Some(Position::new(1, 3, 2, 1, 4, 3))
                                }),],
                                position: Some(Position::new(1, 3, 2, 1, 4, 3))
                            }),
                            Node::Paragraph(Paragraph {
                                children: vec![Node::Text(Text {
                                    value: "b".into(),
                                    position: Some(Position::new(3, 3, 7, 3, 4, 8))
                                }),],
                                position: Some(Position::new(3, 3, 7, 3, 4, 8))
                            })
                        ],
                        position: Some(Position::new(1, 1, 0, 3, 4, 8))
                    }),
                    Node::ListItem(ListItem {
                        checked: None,
                        spread: false,
                        children: vec![Node::Paragraph(Paragraph {
                            children: vec![Node::Text(Text {
                                value: "c".into(),
                                position: Some(Position::new(4, 3, 11, 4, 4, 12))
                            }),],
                            position: Some(Position::new(4, 3, 11, 4, 4, 12))
                        })],
                        position: Some(Position::new(4, 1, 9, 4, 4, 12))
                    })
                ],
                position: Some(Position::new(1, 1, 0, 4, 4, 12))
            })],
            position: Some(Position::new(1, 1, 0, 4, 4, 12))
        }),
        "should support `spread` fields on `List`, `ListItem`s in mdast"
    );

    Ok(())
}

// The items of `document`, in document order, and whether each records spread.
fn item_spreads<S: AsRef<str>>(document: &Document<S>) -> Vec<bool> {
    items(document, document.root())
        .map(|item| spread(document, item))
        .collect()
}

fn items<S: AsRef<str>>(document: &Document<S>, root: NodeId) -> impl Iterator<Item = NodeId> + '_ {
    document.descendants(root).filter(move |&id| {
        matches!(
            document.node(id).unwrap().kind,
            EventKind::Start(Tag::Item { .. })
        )
    })
}

/// The items under `root` of any tree that `Read` reads, a session's among them. `items` stays on
/// `Document` so that the timing test times what it did.
fn items_in(tree: &impl Read, root: NodeId) -> impl Iterator<Item = NodeId> + '_ {
    tree.descendants(root).filter(move |&id| {
        matches!(
            tree.node(id).unwrap().kind(),
            EventKind::Start(Tag::Item { .. })
        )
    })
}

fn spread<S: AsRef<str>>(document: &Document<S>, item: NodeId) -> bool {
    matches!(
        document.node(item).unwrap().kind,
        EventKind::Start(Tag::Item { spread: true, .. })
    )
}

// Whether every item that records spread is in a loose list, and the only item of each loose list records spread, as the parser makes a list loose for a blank line between the blocks of an item, and otherwise only for one between items.
fn spread_agrees_with_lists<S: AsRef<str>>(document: &Document<S>) -> bool {
    document.descendants(document.root()).all(|list| {
        let EventKind::Start(Tag::List { tight, .. }) = document.node(list).unwrap().kind else {
            return true;
        };
        let spreads: Vec<_> = document
            .children(list)
            .filter(|&item| {
                matches!(
                    document.node(item).unwrap().kind,
                    EventKind::Start(Tag::Item { .. })
                )
            })
            .map(|item| spread(document, item))
            .collect();
        if tight {
            !spreads.contains(&true)
        } else {
            spreads != [false]
        }
    })
}

#[test]
fn item_spread_counts_a_blank_line_that_a_nested_block_takes_in() {
    // A nested list or footnote definition takes the blank lines after its last block into its span, so they are not between it and the next block of the item, but the parser counts them as a blank line between the two, as CommonMark does, and makes the list loose. The item records spread for them too (#157).
    for (source, spreads) in [
        ("- - a\n\n  b\n", vec![true, false]),
        ("- - a\n\n  b\n- c\n", vec![true, false, false]),
        ("- 1.\n\n  ## h\n\n-\n", vec![true, false, false]),
        ("- - - a\n\n  # h\n", vec![true, false, false]),
        ("- - a\n\n        x\n\n  b\n", vec![true, true]),
        ("- - | a |\n    | - |\n\n  b\n", vec![true, false]),
        ("- [^1]: a\n\n  b\n", vec![true]),
        ("- [^1]:\n\n  b\n", vec![true]),
        ("- [^1]: - a\n\n  b\n", vec![true, false]),
        ("> - - a\n>\n>   # h\n", vec![true, false]),
        // A line of `>` alone in a block quote is not, though it is a blank line in a list or
        // footnote definition that ends the quote, as a blank line in a block quote makes no list
        // outside it loose, as in cmark (#421), and neither are lines in code.
        ("- > - a\n  >\n  b\n", vec![false, false]),
        ("- > [^1]: a\n  >\n  b\n", vec![false]),
        ("- > a\n  >\n  b\n", vec![false]),
        ("- - > a\n    >\n  b\n", vec![false, false]),
        ("- - ```\n    x\n\n  b\n", vec![false, false]),
        ("- [^1]:\n  b\n", vec![false]),
        ("- - a\n  # h\n", vec![false, false]),
        ("- - a\n\n    b\n  # h\n", vec![false, true]),
        // A nested list after a tab starts at the tab, so the blank line before it counts (#171).
        ("- a\n\n\t-\n", vec![true, false]),
        ("- a\n\n\t - b\n", vec![true, false]),
    ] {
        let document = Document::parse(source, &ParseOptions::default()).unwrap();
        assert_eq!(item_spreads(&document), spreads, "{:?}", source);
        assert!(spread_agrees_with_lists(&document), "{:?}", source);
    }
}

#[test]
fn item_spread_agrees_with_list_looseness() {
    // Small generated documents of list, quote, footnote, code, table and definition starts, and tabs.
    const TOKENS: &[&str] = &[
        "- ",
        "\t",
        "1. ",
        "> ",
        "  ",
        "    ",
        "a",
        "\n",
        "\n\n",
        "[^1]: ",
        "```",
        "# h",
        "[x]: /u",
        "| a |\n| - |",
        "<div>",
        "-",
        "b\n",
    ];
    let mut state = 0x9E37_79B9_7F4A_7C15_u64;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    for _ in 0..20_000 {
        let length = 4 + next() % 12;
        let source: String = (0..length)
            .map(|_| TOKENS[(next() % TOKENS.len() as u64) as usize])
            .collect();
        let document = Document::parse(source.as_str(), &ParseOptions::default()).unwrap();
        assert!(spread_agrees_with_lists(&document), "{:?}", source);
    }
}

#[test]
fn a_list_after_a_tab_starts_at_the_tab() {
    // The list starts at the byte where its tab-expanded indent starts (#171).
    for (source, start) in [("- a\n\n\t-", 5), ("- a\n\n\t - b", 5)] {
        let options = ParseOptions::default();
        let document = Document::parse(source, &options).unwrap();
        let item = items(&document, document.root()).last().unwrap();
        let list = document.node(item).unwrap().parent().unwrap();
        let starts = [list, item].map(|id| document.node(id).unwrap().span.start);
        assert_eq!(starts, [start, start], "{:?}", source);
        assert!(spread_agrees_with_lists(&document), "{:?}", source);
        to_html_with_options(
            source,
            &Options {
                parse: options,
                ..Options::default()
            },
        );
    }
}

#[test]
fn item_spread_ignores_lines_of_detached_blocks() {
    // Once the last block of a nested item or footnote definition is detached, the lines it took up are still in the container's span, but they are not blank.
    for source in ["- - a\n\n    b\n  # h\n", "- [^1]: a\n\n      b\n  # h\n"] {
        let document = Document::parse(source, &ParseOptions::default()).unwrap();
        // Read in the session, as each detach leaves the tree.
        let mut document = document.edit(MarkdownOptions::default());
        let outer = items_in(&document, document.root()).next().unwrap();
        let nested = document.children(outer).next().unwrap();
        let inner = items_in(&document, nested).next().unwrap_or(nested);
        let blocks: Vec<NodeId> = document.children(inner).collect();
        for block in blocks.into_iter().rev() {
            document.detach(block).unwrap();
            assert!(
                matches!(
                    document.view().node(outer).unwrap().kind(),
                    EventKind::Start(Tag::Item { spread: false, .. })
                ),
                "{:?}",
                source
            );
        }
    }
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn item_spread_counts_a_blank_line_after_a_nested_list_in_linear_time() {
    // The blank line is found through the last blocks of nested lists, each looked through once.
    assert_linear("blank line after nested lists", 1 << 9, |size| {
        let source = format!("{}a\n\n  # h\n", "- ".repeat(size));
        let document = Document::parse(source.as_str(), &ParseOptions::default()).unwrap();
        timed(|| {
            assert_eq!(
                items(&document, document.root())
                    .filter(|&item| spread(&document, item))
                    .count(),
                1
            );
        })
    });
}

#[test]
fn a_blank_line_after_a_nested_list_is_written_stably() {
    let text = |value: &str| {
        Node::Text(Text {
            value: value.into(),
            position: None,
        })
    };
    let p = |value: &str| {
        Node::Paragraph(Paragraph {
            children: vec![text(value)],
            position: None,
        })
    };
    let item = |spread: bool, children: Vec<Node>| {
        Node::ListItem(ListItem {
            children,
            position: None,
            spread,
            checked: None,
        })
    };
    let list = |spread: bool, ordered: bool, children: Vec<Node>| {
        Node::List(List {
            children,
            position: None,
            ordered,
            start: ordered.then_some(1),
            spread,
        })
    };
    let footnote = |children: Vec<Node>| {
        Node::FootnoteDefinition(FootnoteDefinition {
            children,
            position: None,
            identifier: "1".into(),
            label: Some("1".into()),
        })
    };
    let heading = Node::Heading(Heading {
        children: vec![text("h")],
        position: None,
        depth: 2,
    });
    // A blank line written after a nested list or footnote definition, or between two paragraphs, reads back as spread, so an item with one is written with a blank line between each of its blocks, as it is when written again (#157).
    for (tree, expected) in [
        (
            list(
                true,
                false,
                vec![
                    item(
                        true,
                        vec![list(false, true, vec![item(false, vec![])]), heading],
                    ),
                    item(false, vec![]),
                ],
            ),
            "- 1.\n\n  ## h\n\n-\n",
        ),
        (
            list(
                true,
                false,
                vec![
                    item(
                        false,
                        vec![
                            p("b"),
                            p("b"),
                            list(false, false, vec![item(false, vec![p("x")])]),
                        ],
                    ),
                    item(false, vec![p("c")]),
                ],
            ),
            "- b\n\n  b\n\n  - x\n\n- c\n",
        ),
        (
            list(
                true,
                false,
                vec![
                    item(
                        false,
                        vec![
                            p("a"),
                            list(false, false, vec![item(false, vec![p("b")])]),
                            p("c"),
                        ],
                    ),
                    item(false, vec![p("d")]),
                ],
            ),
            "- a\n\n  - b\n\n  c\n\n- d\n",
        ),
        (
            list(
                true,
                false,
                vec![
                    item(false, vec![p("a"), footnote(vec![p("b")]), p("c")]),
                    item(false, vec![p("d")]),
                ],
            ),
            "- a\n\n  [^1]: b\n\n  c\n\n- d\n",
        ),
    ] {
        let document = normalized(
            Node::Root(Root {
                children: vec![tree],
                position: None,
            })
            .document(),
        );
        let written = to_markdown(&document).unwrap();
        assert_eq!(written, expected);
        let read = Document::parse(written.as_str(), &ParseOptions::default()).unwrap();
        assert!(spread(&read, items(&read, read.root()).next().unwrap()));
        let read = normalized(read);
        assert_eq!(to_markdown(&read).unwrap(), expected);
    }
}

#[test]
fn a_block_after_a_nested_list_in_a_block_quote_is_written_after_a_line_of_quote_marker() {
    let text = |value: &str| {
        Node::Text(Text {
            value: value.into(),
            position: None,
        })
    };
    let p = |value: &str| {
        Node::Paragraph(Paragraph {
            children: vec![text(value)],
            position: None,
        })
    };
    let item = |spread: bool, children: Vec<Node>| {
        Node::ListItem(ListItem {
            children,
            position: None,
            spread,
            checked: None,
        })
    };
    let list = |spread: bool, children: Vec<Node>| {
        Node::List(List {
            children,
            position: None,
            ordered: false,
            start: None,
            spread,
        })
    };
    let quote = |children: Vec<Node>| {
        Node::Blockquote(Blockquote {
            children,
            position: None,
        })
    };
    let footnote = |children: Vec<Node>| {
        Node::FootnoteDefinition(FootnoteDefinition {
            children,
            position: None,
            identifier: "1".into(),
            label: Some("1".into()),
        })
    };
    // A heading with a soft break can be written only as a setext heading.
    let setext = MarkdownOptions::default();
    // A line of `>` alone after a list or footnote definition that ends a block quote is a blank line in that list's last item or in the definition, but a blank line in a block quote makes no list outside it loose, as in cmark (#421), so it ends the quote's paragraph without one between the quote and the next block of its item, as after a quote that ends in a paragraph.
    for (source, expected) in [
        (
            "- > - a\n  >\n  h\n  i\n  =\n\n- q\n",
            "- > - a\n  >\n  h\n  i\n  =\n\n- q\n",
        ),
        (
            "- > [^1]: a\n  >\n  h\n  i\n  =\n\n- q\n",
            "- > [^1]: a\n  >\n  h\n  i\n  =\n\n- q\n",
        ),
        // A list in a nested block quote does not take the line in.
        (
            "- > > - a\n  >\n  h\n  i\n  =\n\n- q\n",
            "- > > - a\n  >\n  h\n  i\n  =\n\n- q\n",
        ),
    ] {
        let document = normalized(Document::parse(source, &ParseOptions::default()).unwrap());
        let written = support::fixture::to_markdown_with_options(&document, &setext).unwrap();
        assert_eq!(written, expected, "{source:?}");
        let read = normalized(Document::parse(written.as_str(), &ParseOptions::default()).unwrap());
        assert_eq!(
            support::fixture::to_markdown_with_options(&read, &setext).unwrap(),
            expected,
            "{source:?}"
        );
    }
    for (last, expected) in [
        (
            list(false, vec![item(false, vec![p("b")])]),
            "- > - b\n  >\n  c\n\n- d\n",
        ),
        (footnote(vec![p("b")]), "- > [^1]: b\n  >\n  c\n\n- d\n"),
    ] {
        let document = normalized(
            Node::Root(Root {
                children: vec![list(
                    true,
                    vec![
                        item(false, vec![quote(vec![last]), p("c")]),
                        item(false, vec![p("d")]),
                    ],
                )],
                position: None,
            })
            .document(),
        );
        for options in [MarkdownOptions::default(), setext.clone()] {
            let written = support::fixture::to_markdown_with_options(&document, &options).unwrap();
            assert_eq!(written, expected);
            let read = Document::parse(written.as_str(), &ParseOptions::default()).unwrap();
            assert!(!spread(&read, items(&read, read.root()).next().unwrap()));
            let read = normalized(read);
            assert_eq!(
                support::fixture::to_markdown_with_options(&read, &options).unwrap(),
                expected
            );
        }
    }
}
