// Released under the MIT License.
// Copyright, 2022, by Bernhard Berger.
// Copyright, 2022-2024, by Titus Wormer.
// Copyright, 2026, by Samuel Williams.

mod support;

use base_markdown::{
    message, to_html, to_html_with_options, to_markdown, CompileOptions, Document, MarkdownOptions,
    Options, ParseOptions,
};
use pretty_assertions::assert_eq;
use support::fixture::parse_fixture;
use support::fixture::Position;
use support::fixture::{AlignKind, InlineCode, Node, Root, Table, TableCell, TableRow, Text};
use support::linear::{assert_linear, timed};
use support::round_trip::{round_trip, Outcome};
use support::session::{as_built, edit, normalize_and_commit};
use support::{normalized, unchanged_by_normalize};

// The document of `events`, built over `source` without normalizing it.
fn build(
    options: ParseOptions,
    source: &str,
    events: Vec<base_markdown::stream::Event<'static>>,
) -> Document {
    let mut builder = base_markdown::AstBuilder::with_options(options);
    builder
        .consume(&mut events.into_iter().map(Ok), usize::MAX)
        .unwrap();
    builder.finish(source.to_owned()).unwrap()
}

#[test]
fn table() -> Result<(), message::Message> {
    assert_eq!(
        to_html_with_options("| a |\n| - |\n| b |", &Options::commonmark()),
        "<p>| a |\n| - |\n| b |</p>",
        "should ignore tables in CommonMark"
    );

    assert_eq!(
        to_html("| a |\n| - |\n| b |"),
        to_html_with_options("| a |\n| - |\n| b |", &Options::gfm()),
        "should support tables by default"
    );

    assert_eq!(
        to_html_with_options("| a |\n| - |\n| b |", &Options::gfm()),
        "<table>\n<thead>\n<tr>\n<th>a</th>\n</tr>\n</thead>\n<tbody>\n<tr>\n<td>b</td>\n</tr>\n</tbody>\n</table>",
        "should support tables"
    );

    assert_eq!(
        to_html_with_options("| a |", &Options::gfm()),
        "<p>| a |</p>",
        "should not support a table w/ the head row ending in an eof (1)"
    );

    assert_eq!(
        to_html_with_options("| a", &Options::gfm()),
        "<p>| a</p>",
        "should not support a table w/ the head row ending in an eof (2)"
    );

    assert_eq!(
        to_html_with_options("a |", &Options::gfm()),
        "<p>a |</p>",
        "should not support a table w/ the head row ending in an eof (3)"
    );

    assert_eq!(
        to_html_with_options("| a |\n| - |", &Options::gfm()),
        "<table>\n<thead>\n<tr>\n<th>a</th>\n</tr>\n</thead>\n</table>",
        "should support a table w/ a delimiter row ending in an eof (1)"
    );

    assert_eq!(
        to_html_with_options("| a\n| -", &Options::gfm()),
        "<table>\n<thead>\n<tr>\n<th>a</th>\n</tr>\n</thead>\n</table>",
        "should support a table w/ a delimiter row ending in an eof (2)"
    );

    assert_eq!(
        to_html_with_options("| a |\n| - |\n| b |", &Options::gfm()),
        "<table>\n<thead>\n<tr>\n<th>a</th>\n</tr>\n</thead>\n<tbody>\n<tr>\n<td>b</td>\n</tr>\n</tbody>\n</table>",
        "should support a table w/ a body row ending in an eof (1)"
    );

    assert_eq!(
        to_html_with_options("| a\n| -\n| b", &Options::gfm()),
        "<table>\n<thead>\n<tr>\n<th>a</th>\n</tr>\n</thead>\n<tbody>\n<tr>\n<td>b</td>\n</tr>\n</tbody>\n</table>",
        "should support a table w/ a body row ending in an eof (2)"
    );

    assert_eq!(
        to_html_with_options("a|b\n-|-\nc|d", &Options::gfm()),
        "<table>\n<thead>\n<tr>\n<th>a</th>\n<th>b</th>\n</tr>\n</thead>\n<tbody>\n<tr>\n<td>c</td>\n<td>d</td>\n</tr>\n</tbody>\n</table>",
        "should support a table w/ a body row ending in an eof (3)"
    );

    assert_eq!(
        to_html_with_options("| a  \n| -\t\n| b |     ", &Options::gfm()),
        "<table>\n<thead>\n<tr>\n<th>a</th>\n</tr>\n</thead>\n<tbody>\n<tr>\n<td>b</td>\n</tr>\n</tbody>\n</table>",
        "should support rows w/ trailing whitespace (1)"
    );

    assert_eq!(
        to_html_with_options("| a | \n| - |", &Options::gfm()),
        "<table>\n<thead>\n<tr>\n<th>a</th>\n</tr>\n</thead>\n</table>",
        "should support rows w/ trailing whitespace (2)"
    );

    assert_eq!(
        to_html_with_options("| a |\n| - | ", &Options::gfm()),
        "<table>\n<thead>\n<tr>\n<th>a</th>\n</tr>\n</thead>\n</table>",
        "should support rows w/ trailing whitespace (3)"
    );

    assert_eq!(
        to_html_with_options("| a |\n| - |\n| b | ", &Options::gfm()),
        "<table>\n<thead>\n<tr>\n<th>a</th>\n</tr>\n</thead>\n<tbody>\n<tr>\n<td>b</td>\n</tr>\n</tbody>\n</table>",
        "should support rows w/ trailing whitespace (4)"
    );

    assert_eq!(
        to_html_with_options("||a|\n|-|-|", &Options::gfm()),
        "<table>\n<thead>\n<tr>\n<th></th>\n<th>a</th>\n</tr>\n</thead>\n</table>",
        "should support empty first header cells"
    );

    assert_eq!(
        to_html_with_options("|a||\n|-|-|", &Options::gfm()),
        "<table>\n<thead>\n<tr>\n<th>a</th>\n<th></th>\n</tr>\n</thead>\n</table>",
        "should support empty last header cells"
    );

    assert_eq!(
        to_html_with_options("a||b\n-|-|-", &Options::gfm()),
        "<table>\n<thead>\n<tr>\n<th>a</th>\n<th></th>\n<th>b</th>\n</tr>\n</thead>\n</table>",
        "should support empty header cells"
    );

    assert_eq!(
        to_html_with_options("|a|b|\n|-|-|\n||c|", &Options::gfm()),
        "<table>\n<thead>\n<tr>\n<th>a</th>\n<th>b</th>\n</tr>\n</thead>\n<tbody>\n<tr>\n<td></td>\n<td>c</td>\n</tr>\n</tbody>\n</table>",
        "should support empty first body cells"
    );

    assert_eq!(
        to_html_with_options("|a|b|\n|-|-|\n|c||", &Options::gfm()),
        "<table>\n<thead>\n<tr>\n<th>a</th>\n<th>b</th>\n</tr>\n</thead>\n<tbody>\n<tr>\n<td>c</td>\n<td></td>\n</tr>\n</tbody>\n</table>",
        "should support empty last body cells"
    );

    assert_eq!(
        to_html_with_options("a|b|c\n-|-|-\nd||e", &Options::gfm()),
        "<table>\n<thead>\n<tr>\n<th>a</th>\n<th>b</th>\n<th>c</th>\n</tr>\n</thead>\n<tbody>\n<tr>\n<td>d</td>\n<td></td>\n<td>e</td>\n</tr>\n</tbody>\n</table>",
        "should support empty body cells"
    );

    assert_eq!(
        to_html_with_options(":\n|-|\n|a|\n\nb\n|-|\n|c|\n\n|\n|-|\n|d|\n\n|\n|-|\n|e|\n\n|:\n|-|\n|f|\n\n||\n|-|\n|g|\n\n| |\n|-|\n|h|\n", &Options::gfm()),
        "<table>\n<thead>\n<tr>\n<th>:</th>\n</tr>\n</thead>\n<tbody>\n<tr>\n<td>a</td>\n</tr>\n</tbody>\n</table>\n<table>\n<thead>\n<tr>\n<th>b</th>\n</tr>\n</thead>\n<tbody>\n<tr>\n<td>c</td>\n</tr>\n</tbody>\n</table>\n<p>|\n|-|\n|d|</p>\n<p>|\n|-|\n|e|</p>\n<table>\n<thead>\n<tr>\n<th>:</th>\n</tr>\n</thead>\n<tbody>\n<tr>\n<td>f</td>\n</tr>\n</tbody>\n</table>\n<table>\n<thead>\n<tr>\n<th></th>\n</tr>\n</thead>\n<tbody>\n<tr>\n<td>g</td>\n</tr>\n</tbody>\n</table>\n<table>\n<thead>\n<tr>\n<th></th>\n</tr>\n</thead>\n<tbody>\n<tr>\n<td>h</td>\n</tr>\n</tbody>\n</table>\n",
        "should need any character other than a single pipe in the header row"
    );

    assert_eq!(
        to_html_with_options("a\n|-\n\nb\n||\n\nc\n|-|\n\nd\n|:|\n\ne\n| |\n\nf\n| -|\n\ng\n|- |\n", &Options::gfm()),
        "<table>\n<thead>\n<tr>\n<th>a</th>\n</tr>\n</thead>\n</table>\n<p>b\n||</p>\n<table>\n<thead>\n<tr>\n<th>c</th>\n</tr>\n</thead>\n</table>\n<p>d\n|:|</p>\n<p>e\n| |</p>\n<table>\n<thead>\n<tr>\n<th>f</th>\n</tr>\n</thead>\n</table>\n<table>\n<thead>\n<tr>\n<th>g</th>\n</tr>\n</thead>\n</table>\n",
        "should need a dash in the delimimter row"
    );

    assert_eq!(
        to_html_with_options("|\n|", &Options::gfm()),
        "<p>|\n|</p>",
        "should need something"
    );

    assert_eq!(
        to_html_with_options("| a |\n| - |\n- b", &Options::gfm()),
        "<table>\n<thead>\n<tr>\n<th>a</th>\n</tr>\n</thead>\n</table>\n<ul>\n<li>b</li>\n</ul>",
        "should support a list after a table"
    );

    assert_eq!(
        to_html_with_options("> | a |\n| - |", &Options::gfm()),
        "<blockquote>\n<p>| a |\n| - |</p>\n</blockquote>",
        "should not support a lazy delimiter row (1)"
    );

    assert_eq!(
        to_html_with_options("> a\n> | b |\n| - |", &Options::gfm()),
        "<blockquote>\n<p>a\n| b |\n| - |</p>\n</blockquote>",
        "should not support a lazy delimiter row (2)"
    );

    assert_eq!(
        to_html_with_options("| a |\n> | - |", &Options::gfm()),
        "<p>| a |</p>\n<blockquote>\n<p>| - |</p>\n</blockquote>",
        "should not support a piercing delimiter row"
    );

    assert_eq!(
        to_html_with_options("> a\n> | b |\n|-", &Options::gfm()),
        "<blockquote>\n<p>a\n| b |\n|-</p>\n</blockquote>",
        "should not support a lazy body row (2)"
    );

    assert_eq!(
        to_html_with_options("> | a |\n> | - |\n| b |", &Options::gfm()),
        "<blockquote>\n<table>\n<thead>\n<tr>\n<th>a</th>\n</tr>\n</thead>\n</table>\n</blockquote>\n<p>| b |</p>",
        "should not support a lazy body row (1)"
    );

    assert_eq!(
        to_html_with_options("> a\n> | b |\n> | - |\n| c |", &Options::gfm()),
        "<blockquote>\n<p>a</p>\n<table>\n<thead>\n<tr>\n<th>b</th>\n</tr>\n</thead>\n</table>\n</blockquote>\n<p>| c |</p>",
        "should not support a lazy body row (2)"
    );

    assert_eq!(
        to_html_with_options("> | A |\n> | - |\n> | 1 |\n| 2 |", &Options::gfm()),
        "<blockquote>\n<table>\n<thead>\n<tr>\n<th>A</th>\n</tr>\n</thead>\n<tbody>\n<tr>\n<td>1</td>\n</tr>\n</tbody>\n</table>\n</blockquote>\n<p>| 2 |</p>",
        "should not support a lazy body row (3)"
    );

    assert_eq!(
        to_html_with_options("   - d\n    - e", &Options::gfm()),
        to_html_with_options("   - d\n    - e", &Options::commonmark()),
        "should not change how lists and lazyness work"
    );

    assert_eq!(
        to_html_with_options("| a |\n   | - |", &Options::gfm()),
        "<table>\n<thead>\n<tr>\n<th>a</th>\n</tr>\n</thead>\n</table>",
        "should form a table if the delimiter row is indented w/ 3 spaces"
    );

    assert_eq!(
        to_html_with_options("| a |\n    | - |", &Options::gfm()),
        "<p>| a |\n| - |</p>",
        "should not form a table if the delimiter row is indented w/ 4 spaces"
    );

    assert_eq!(
        to_html_with_options("| a |\n| - |\n> block quote?", &Options::gfm()),
        "<table>\n<thead>\n<tr>\n<th>a</th>\n</tr>\n</thead>\n</table>\n<blockquote>\n<p>block quote?</p>\n</blockquote>",
        "should be interrupted by a block quote"
    );

    assert_eq!(
        to_html_with_options("| a |\n| - |\n>", &Options::gfm()),
        "<table>\n<thead>\n<tr>\n<th>a</th>\n</tr>\n</thead>\n</table>\n<blockquote>\n</blockquote>",
        "should be interrupted by a block quote (empty)"
    );

    assert_eq!(
        to_html_with_options("| a |\n| - |\n- list?", &Options::gfm()),
        "<table>\n<thead>\n<tr>\n<th>a</th>\n</tr>\n</thead>\n</table>\n<ul>\n<li>list?</li>\n</ul>",
        "should be interrupted by a list"
    );

    assert_eq!(
        to_html_with_options("| a |\n| - |\n-", &Options::gfm()),
        "<table>\n<thead>\n<tr>\n<th>a</th>\n</tr>\n</thead>\n</table>\n<ul>\n<li></li>\n</ul>",
        "should be interrupted by a list (empty)"
    );

    assert_eq!(
        to_html_with_options(
            "| a |\n| - |\n<!-- HTML? -->",
            &Options {
                compile: CompileOptions {
                    allow_dangerous_html: true,
                    allow_dangerous_protocol: true,
                    ..CompileOptions::gfm()
                },
                ..Options::gfm()
            }
        ),
        "<table>\n<thead>\n<tr>\n<th>a</th>\n</tr>\n</thead>\n</table>\n<!-- HTML? -->",
        "should be interrupted by HTML (flow)"
    );

    assert_eq!(
        to_html_with_options("| a |\n| - |\n\tcode?", &Options {
                compile: CompileOptions {
                    allow_dangerous_html: true,
                    allow_dangerous_protocol: true,
                    ..CompileOptions::gfm()
                },
                ..Options::gfm()
            }),
        "<table>\n<thead>\n<tr>\n<th>a</th>\n</tr>\n</thead>\n</table>\n<pre><code>code?\n</code></pre>",
        "should be interrupted by code (indented)"
    );

    assert_eq!(
        to_html_with_options("| a |\n| - |\n```js\ncode?", &Options {
                compile: CompileOptions {
                    allow_dangerous_html: true,
                    allow_dangerous_protocol: true,
                    ..CompileOptions::gfm()
                },
                ..Options::gfm()
            }),
        "<table>\n<thead>\n<tr>\n<th>a</th>\n</tr>\n</thead>\n</table>\n<pre><code class=\"language-js\">code?\n</code></pre>\n",
        "should be interrupted by code (fenced)"
    );

    assert_eq!(
        to_html_with_options(
            "| a |\n| - |\n***",
            &Options {
                compile: CompileOptions {
                    allow_dangerous_html: true,
                    allow_dangerous_protocol: true,
                    ..CompileOptions::gfm()
                },
                ..Options::gfm()
            }
        ),
        "<table>\n<thead>\n<tr>\n<th>a</th>\n</tr>\n</thead>\n</table>\n<hr />",
        "should be interrupted by a thematic break"
    );

    assert_eq!(
        to_html_with_options("| a |\n| - |\n# heading?", &Options::gfm()),
        "<table>\n<thead>\n<tr>\n<th>a</th>\n</tr>\n</thead>\n</table>\n<h1>heading?</h1>",
        "should be interrupted by a heading (ATX)"
    );

    assert_eq!(
        to_html_with_options("| a |\n| - |\nheading\n=", &Options::gfm()),
        "<table>\n<thead>\n<tr>\n<th>a</th>\n</tr>\n</thead>\n<tbody>\n<tr>\n<td>heading</td>\n</tr>\n<tr>\n<td>=</td>\n</tr>\n</tbody>\n</table>",
        "should *not* be interrupted by a heading (setext)"
    );

    assert_eq!(
        to_html_with_options("| a |\n| - |\nheading\n---", &Options::gfm()),
        "<table>\n<thead>\n<tr>\n<th>a</th>\n</tr>\n</thead>\n<tbody>\n<tr>\n<td>heading</td>\n</tr>\n</tbody>\n</table>\n<hr />",
        "should *not* be interrupted by a heading (setext), but interrupt if the underline is also a thematic break"
    );

    assert_eq!(
        to_html_with_options("| a |\n| - |\nheading\n-", &Options::gfm()),
        "<table>\n<thead>\n<tr>\n<th>a</th>\n</tr>\n</thead>\n<tbody>\n<tr>\n<td>heading</td>\n</tr>\n</tbody>\n</table>\n<ul>\n<li></li>\n</ul>",
        "should *not* be interrupted by a heading (setext), but interrupt if the underline is also an empty list item bullet"
    );

    assert_eq!(
        to_html_with_options("a\nb\n-:", &Options::gfm()),
        "<p>a</p>\n<table>\n<thead>\n<tr>\n<th align=\"right\">b</th>\n</tr>\n</thead>\n</table>",
        "should support a single head row"
    );

    assert_eq!(
        to_html_with_options("> | a |\n> | - |", &Options::gfm()),
        "<blockquote>\n<table>\n<thead>\n<tr>\n<th>a</th>\n</tr>\n</thead>\n</table>\n</blockquote>",
        "should support a table in a container"
    );

    assert_eq!(
        to_html_with_options("> | a |\n| - |", &Options::gfm()),
        "<blockquote>\n<p>| a |\n| - |</p>\n</blockquote>",
        "should not support a lazy delimiter row if the head row is in a container"
    );

    assert_eq!(
        to_html_with_options("| a |\n> | - |", &Options::gfm()),
        "<p>| a |</p>\n<blockquote>\n<p>| - |</p>\n</blockquote>",
        "should not support a “piercing” container for the delimiter row, if the head row was not in that container"
    );

    assert_eq!(
        to_html_with_options("> | a |\n> | - |\n| c |", &Options::gfm()),
        "<blockquote>\n<table>\n<thead>\n<tr>\n<th>a</th>\n</tr>\n</thead>\n</table>\n</blockquote>\n<p>| c |</p>",
        "should not support a lazy body row if the head row and delimiter row are in a container"
    );

    assert_eq!(
        to_html_with_options("> | a |\n| - |\n> | c |", &Options::gfm()),
        "<blockquote>\n<p>| a |\n| - |\n| c |</p>\n</blockquote>",
        "should not support a lazy delimiter row if the head row and a further body row are in a container"
    );

    assert_eq!(
        to_html_with_options("[\na\n:-\n]: b", &Options::gfm()),
        "<p>[</p>\n<table>\n<thead>\n<tr>\n<th align=\"left\">a</th>\n</tr>\n</thead>\n<tbody>\n<tr>\n<td align=\"left\">]: b</td>\n</tr>\n</tbody>\n</table>",
        "should prefer GFM tables over definitions"
    );

    assert_eq!(
        to_html_with_options(
            r###"# Align

## An empty initial cell

| | a|c|
|--|:----:|:---|
|a|b|c|
|a|b|c|

## Missing alignment characters

| a | b | c |
|   |---|---|
| d | e | f |

* * *

| a | b | c |
|---|---|   |
| d | e | f |

## Incorrect characters

| a | b | c |
|---|-*-|---|
| d | e | f |

## Two alignments

|a|
|::|

|a|
|:-:|

## Two at the start or end

|a|
|::-|

|a|
|-::|

## In the middle

|a|
|-:-|

## A space in the middle

|a|
|- -|

## No pipe

a
:-:

a
:-

a
-:

## A single colon

|a|
|:|

a
:

## Alignment on empty cells

| a | b | c | d | e |
| - | - | :- | -: | :-: |
| f |
"###,
            &Options::gfm()
        ),
        r#"<h1>Align</h1>
<h2>An empty initial cell</h2>
<table>
<thead>
<tr>
<th></th>
<th align="center">a</th>
<th align="left">c</th>
</tr>
</thead>
<tbody>
<tr>
<td>a</td>
<td align="center">b</td>
<td align="left">c</td>
</tr>
<tr>
<td>a</td>
<td align="center">b</td>
<td align="left">c</td>
</tr>
</tbody>
</table>
<h2>Missing alignment characters</h2>
<p>| a | b | c |
|   |---|---|
| d | e | f |</p>
<hr />
<p>| a | b | c |
|---|---|   |
| d | e | f |</p>
<h2>Incorrect characters</h2>
<p>| a | b | c |
|---|-*-|---|
| d | e | f |</p>
<h2>Two alignments</h2>
<p>|a|
|::|</p>
<table>
<thead>
<tr>
<th align="center">a</th>
</tr>
</thead>
</table>
<h2>Two at the start or end</h2>
<p>|a|
|::-|</p>
<p>|a|
|-::|</p>
<h2>In the middle</h2>
<p>|a|
|-:-|</p>
<h2>A space in the middle</h2>
<p>|a|
|- -|</p>
<h2>No pipe</h2>
<table>
<thead>
<tr>
<th align="center">a</th>
</tr>
</thead>
</table>
<table>
<thead>
<tr>
<th align="left">a</th>
</tr>
</thead>
</table>
<table>
<thead>
<tr>
<th align="right">a</th>
</tr>
</thead>
</table>
<h2>A single colon</h2>
<p>|a|
|:|</p>
<p>a
:</p>
<h2>Alignment on empty cells</h2>
<table>
<thead>
<tr>
<th>a</th>
<th>b</th>
<th align="left">c</th>
<th align="right">d</th>
<th align="center">e</th>
</tr>
</thead>
<tbody>
<tr>
<td>f</td>
<td></td>
<td align="left"></td>
<td align="right"></td>
<td align="center"></td>
</tr>
</tbody>
</table>
"#,
        "should match alignment like GitHub"
    );

    assert_eq!(
        to_html_with_options(
            r###"# Tables

| a | b | c |
| - | - | - |
| d | e | f |

## No body

| a | b | c |
| - | - | - |

## One column

| a |
| - |
| b |
"###,
            &Options::gfm()
        ),
        r###"<h1>Tables</h1>
<table>
<thead>
<tr>
<th>a</th>
<th>b</th>
<th>c</th>
</tr>
</thead>
<tbody>
<tr>
<td>d</td>
<td>e</td>
<td>f</td>
</tr>
</tbody>
</table>
<h2>No body</h2>
<table>
<thead>
<tr>
<th>a</th>
<th>b</th>
<th>c</th>
</tr>
</thead>
</table>
<h2>One column</h2>
<table>
<thead>
<tr>
<th>a</th>
</tr>
</thead>
<tbody>
<tr>
<td>b</td>
</tr>
</tbody>
</table>
"###,
        "should match basic like GitHub"
    );

    assert_eq!(
        to_html_with_options(
            r###"# Tables in things

## In lists

*   Unordered:

    | A | B |
    | - | - |
    | 1 | 2 |

1.  Ordered:

    | A | B |
    | - | - |
    | 1 | 2 |

*   Lazy?
    | A | B |
    | - | - |
   | 1 | 2 |
  | 3 | 4 |
 | 5 | 6 |
| 7 | 8 |

## In block quotes

> W/ space:
> | A | B |
> | - | - |
> | 1 | 2 |

>W/o space:
>| A | B |
>| - | - |
>| 1 | 2 |

> Lazy?
> | A | B |
> | - | - |
> | 1 | 2 |
>| 3 | 4 |
| 5 | 6 |

### List interrupting delimiters

a |
- |

a
-|

a
|-
"###,
            &Options::gfm()
        ),
        r###"<h1>Tables in things</h1>
<h2>In lists</h2>
<ul>
<li>
<p>Unordered:</p>
<table>
<thead>
<tr>
<th>A</th>
<th>B</th>
</tr>
</thead>
<tbody>
<tr>
<td>1</td>
<td>2</td>
</tr>
</tbody>
</table>
</li>
</ul>
<ol>
<li>
<p>Ordered:</p>
<table>
<thead>
<tr>
<th>A</th>
<th>B</th>
</tr>
</thead>
<tbody>
<tr>
<td>1</td>
<td>2</td>
</tr>
</tbody>
</table>
</li>
</ol>
<ul>
<li>Lazy?
<table>
<thead>
<tr>
<th>A</th>
<th>B</th>
</tr>
</thead>
</table>
</li>
</ul>
<p>| 1 | 2 |
| 3 | 4 |
| 5 | 6 |
| 7 | 8 |</p>
<h2>In block quotes</h2>
<blockquote>
<p>W/ space:</p>
<table>
<thead>
<tr>
<th>A</th>
<th>B</th>
</tr>
</thead>
<tbody>
<tr>
<td>1</td>
<td>2</td>
</tr>
</tbody>
</table>
</blockquote>
<blockquote>
<p>W/o space:</p>
<table>
<thead>
<tr>
<th>A</th>
<th>B</th>
</tr>
</thead>
<tbody>
<tr>
<td>1</td>
<td>2</td>
</tr>
</tbody>
</table>
</blockquote>
<blockquote>
<p>Lazy?</p>
<table>
<thead>
<tr>
<th>A</th>
<th>B</th>
</tr>
</thead>
<tbody>
<tr>
<td>1</td>
<td>2</td>
</tr>
<tr>
<td>3</td>
<td>4</td>
</tr>
</tbody>
</table>
</blockquote>
<p>| 5 | 6 |</p>
<h3>List interrupting delimiters</h3>
<p>a |</p>
<ul>
<li>|</li>
</ul>
<table>
<thead>
<tr>
<th>a</th>
</tr>
</thead>
</table>
<table>
<thead>
<tr>
<th>a</th>
</tr>
</thead>
</table>
"###,
        "should match containers like GitHub"
    );

    assert_eq!(
        to_html_with_options(
            r###"| a |
| - |
| - |
| 1 |
"###,
            &Options::gfm()
        ),
        r###"<table>
<thead>
<tr>
<th>a</th>
</tr>
</thead>
<tbody>
<tr>
<td>-</td>
</tr>
<tr>
<td>1</td>
</tr>
</tbody>
</table>
"###,
        "should match a double delimiter row like GitHub"
    );

    assert_eq!(
        to_html_with_options(
            r"# Examples from GFM

## A

| foo | bar |
| --- | --- |
| baz | bim |

## B

| abc | defghi |
:-: | -----------:
bar | baz

## C

| f\|oo  |
| ------ |
| b `\|` az |
| b **\|** im |

## D

| abc | def |
| --- | --- |
| bar | baz |
> bar

## E

| abc | def |
| --- | --- |
| bar | baz |
bar

bar

## F

| abc | def |
| --- |
| bar |

## G

| abc | def |
| --- | --- |
| bar |
| bar | baz | boo |

## H

| abc | def |
| --- | --- |
",
            &Options::gfm()
        ),
        r#"<h1>Examples from GFM</h1>
<h2>A</h2>
<table>
<thead>
<tr>
<th>foo</th>
<th>bar</th>
</tr>
</thead>
<tbody>
<tr>
<td>baz</td>
<td>bim</td>
</tr>
</tbody>
</table>
<h2>B</h2>
<table>
<thead>
<tr>
<th align="center">abc</th>
<th align="right">defghi</th>
</tr>
</thead>
<tbody>
<tr>
<td align="center">bar</td>
<td align="right">baz</td>
</tr>
</tbody>
</table>
<h2>C</h2>
<table>
<thead>
<tr>
<th>f|oo</th>
</tr>
</thead>
<tbody>
<tr>
<td>b <code>|</code> az</td>
</tr>
<tr>
<td>b <strong>|</strong> im</td>
</tr>
</tbody>
</table>
<h2>D</h2>
<table>
<thead>
<tr>
<th>abc</th>
<th>def</th>
</tr>
</thead>
<tbody>
<tr>
<td>bar</td>
<td>baz</td>
</tr>
</tbody>
</table>
<blockquote>
<p>bar</p>
</blockquote>
<h2>E</h2>
<table>
<thead>
<tr>
<th>abc</th>
<th>def</th>
</tr>
</thead>
<tbody>
<tr>
<td>bar</td>
<td>baz</td>
</tr>
<tr>
<td>bar</td>
<td></td>
</tr>
</tbody>
</table>
<p>bar</p>
<h2>F</h2>
<p>| abc | def |
| --- |
| bar |</p>
<h2>G</h2>
<table>
<thead>
<tr>
<th>abc</th>
<th>def</th>
</tr>
</thead>
<tbody>
<tr>
<td>bar</td>
<td></td>
</tr>
<tr>
<td>bar</td>
<td>baz</td>
</tr>
</tbody>
</table>
<h2>H</h2>
<table>
<thead>
<tr>
<th>abc</th>
<th>def</th>
</tr>
</thead>
</table>
"#,
        "should match examples from the GFM spec like GitHub"
    );

    assert_eq!(
        to_html_with_options(
            r"# Grave accents

## Grave accent in cell

| A            | B |
|--------------|---|
| <kbd>`</kbd> | C |

## Escaped grave accent in “inline code” in cell

| A   |
|-----|
| `\` |

## “Empty” inline code

| 1 | 2    | 3  |
|---|------|----|
| a |   `` |    |
| b |   `` | `` |
| c |    ` | `  |
| d |     `|`   |
| e | `\|` |    |
| f |   \| |    |

## Escaped pipes in code in cells

| `\|\\` |
| --- |
| `\|\\` |

`\|\\`
",
            &Options {
                compile: CompileOptions {
                    allow_dangerous_html: true,
                    allow_dangerous_protocol: true,
                    ..CompileOptions::gfm()
                },
                ..Options::gfm()
            }
        ),
        r"<h1>Grave accents</h1>
<h2>Grave accent in cell</h2>
<table>
<thead>
<tr>
<th>A</th>
<th>B</th>
</tr>
</thead>
<tbody>
<tr>
<td><kbd>`</kbd></td>
<td>C</td>
</tr>
</tbody>
</table>
<h2>Escaped grave accent in “inline code” in cell</h2>
<table>
<thead>
<tr>
<th>A</th>
</tr>
</thead>
<tbody>
<tr>
<td><code>\</code></td>
</tr>
</tbody>
</table>
<h2>“Empty” inline code</h2>
<table>
<thead>
<tr>
<th>1</th>
<th>2</th>
<th>3</th>
</tr>
</thead>
<tbody>
<tr>
<td>a</td>
<td>``</td>
<td></td>
</tr>
<tr>
<td>b</td>
<td>``</td>
<td>``</td>
</tr>
<tr>
<td>c</td>
<td>`</td>
<td>`</td>
</tr>
<tr>
<td>d</td>
<td>`</td>
<td>`</td>
</tr>
<tr>
<td>e</td>
<td><code>|</code></td>
<td></td>
</tr>
<tr>
<td>f</td>
<td>|</td>
<td></td>
</tr>
</tbody>
</table>
<h2>Escaped pipes in code in cells</h2>
<table>
<thead>
<tr>
<th><code>|\\</code></th>
</tr>
</thead>
<tbody>
<tr>
<td><code>|\\</code></td>
</tr>
</tbody>
</table>
<p><code>\|\\</code></p>
",
        "should match grave accent like GitHub"
    );

    assert_eq!(
        to_html_with_options(
            r###"# Code

## Indented delimiter row

a
   |-

a
    |-

## Indented body

| a |
 | - |
  | C |
   | D |
    | E |
"###,
            &Options::gfm()
        ),
        r###"<h1>Code</h1>
<h2>Indented delimiter row</h2>
<table>
<thead>
<tr>
<th>a</th>
</tr>
</thead>
</table>
<p>a
|-</p>
<h2>Indented body</h2>
<table>
<thead>
<tr>
<th>a</th>
</tr>
</thead>
<tbody>
<tr>
<td>C</td>
</tr>
<tr>
<td>D</td>
</tr>
</tbody>
</table>
<pre><code>| E |
</code></pre>
"###,
        "should match indent like GitHub"
    );

    assert_eq!(
        to_html_with_options(
            r###"## Blank line

a
:-
b

c

## Block quote

a
:-
b
> c

## Code (fenced)

a
:-
b
```
c
```

## Code (indented)

a
:-
b
    c

## Definition

a
:-
b
[c]: d

## Heading (atx)

a
:-
b
# c


## Heading (setext) (rank 1)

a
:-
b
==
c

## Heading (setext) (rank 2)

a
:-
b
--
c

## HTML (flow, kind 1: raw)

a
:-
b
<pre>
  a
</pre>

## HTML (flow, kind 2: comment)

a
:-
b
<!-- c -->

## HTML (flow, kind 3: instruction)

a
:-
b
<? c ?>

## HTML (flow, kind 4: declaration)

a
:-
b
<!C>

## HTML (flow, kind 5: cdata)

a
:-
b
<![CDATA[c]]>

## HTML (flow, kind 6: basic)

a
:-
b
<div>

## HTML (flow, kind 7: complete)

a
:-
b
<x>

## List (ordered, 1)

a
:-
b
1. c

## List (ordered, other)

a
:-
b
2. c

## List (unordered)

a
:-
b
* c

## List (unordered, blank)

a
:-
b
*
c

## List (unordered, blank start)

a
:-
b
*
  c

## Thematic break

a
:-
b
***
"###,
            &Options {
                compile: CompileOptions {
                    allow_dangerous_html: true,
                    allow_dangerous_protocol: true,
                    ..CompileOptions::gfm()
                },
                ..Options::gfm()
            }
        ),
        r#"<h2>Blank line</h2>
<table>
<thead>
<tr>
<th align="left">a</th>
</tr>
</thead>
<tbody>
<tr>
<td align="left">b</td>
</tr>
</tbody>
</table>
<p>c</p>
<h2>Block quote</h2>
<table>
<thead>
<tr>
<th align="left">a</th>
</tr>
</thead>
<tbody>
<tr>
<td align="left">b</td>
</tr>
</tbody>
</table>
<blockquote>
<p>c</p>
</blockquote>
<h2>Code (fenced)</h2>
<table>
<thead>
<tr>
<th align="left">a</th>
</tr>
</thead>
<tbody>
<tr>
<td align="left">b</td>
</tr>
</tbody>
</table>
<pre><code>c
</code></pre>
<h2>Code (indented)</h2>
<table>
<thead>
<tr>
<th align="left">a</th>
</tr>
</thead>
<tbody>
<tr>
<td align="left">b</td>
</tr>
</tbody>
</table>
<pre><code>c
</code></pre>
<h2>Definition</h2>
<table>
<thead>
<tr>
<th align="left">a</th>
</tr>
</thead>
<tbody>
<tr>
<td align="left">b</td>
</tr>
<tr>
<td align="left">[c]: d</td>
</tr>
</tbody>
</table>
<h2>Heading (atx)</h2>
<table>
<thead>
<tr>
<th align="left">a</th>
</tr>
</thead>
<tbody>
<tr>
<td align="left">b</td>
</tr>
</tbody>
</table>
<h1>c</h1>
<h2>Heading (setext) (rank 1)</h2>
<table>
<thead>
<tr>
<th align="left">a</th>
</tr>
</thead>
<tbody>
<tr>
<td align="left">b</td>
</tr>
<tr>
<td align="left">==</td>
</tr>
<tr>
<td align="left">c</td>
</tr>
</tbody>
</table>
<h2>Heading (setext) (rank 2)</h2>
<table>
<thead>
<tr>
<th align="left">a</th>
</tr>
</thead>
<tbody>
<tr>
<td align="left">b</td>
</tr>
<tr>
<td align="left">--</td>
</tr>
<tr>
<td align="left">c</td>
</tr>
</tbody>
</table>
<h2>HTML (flow, kind 1: raw)</h2>
<table>
<thead>
<tr>
<th align="left">a</th>
</tr>
</thead>
<tbody>
<tr>
<td align="left">b</td>
</tr>
</tbody>
</table>
<pre>
  a
</pre>
<h2>HTML (flow, kind 2: comment)</h2>
<table>
<thead>
<tr>
<th align="left">a</th>
</tr>
</thead>
<tbody>
<tr>
<td align="left">b</td>
</tr>
</tbody>
</table>
<!-- c -->
<h2>HTML (flow, kind 3: instruction)</h2>
<table>
<thead>
<tr>
<th align="left">a</th>
</tr>
</thead>
<tbody>
<tr>
<td align="left">b</td>
</tr>
</tbody>
</table>
<? c ?>
<h2>HTML (flow, kind 4: declaration)</h2>
<table>
<thead>
<tr>
<th align="left">a</th>
</tr>
</thead>
<tbody>
<tr>
<td align="left">b</td>
</tr>
</tbody>
</table>
<!C>
<h2>HTML (flow, kind 5: cdata)</h2>
<table>
<thead>
<tr>
<th align="left">a</th>
</tr>
</thead>
<tbody>
<tr>
<td align="left">b</td>
</tr>
</tbody>
</table>
<![CDATA[c]]>
<h2>HTML (flow, kind 6: basic)</h2>
<table>
<thead>
<tr>
<th align="left">a</th>
</tr>
</thead>
<tbody>
<tr>
<td align="left">b</td>
</tr>
</tbody>
</table>
<div>
<h2>HTML (flow, kind 7: complete)</h2>
<table>
<thead>
<tr>
<th align="left">a</th>
</tr>
</thead>
<tbody>
<tr>
<td align="left">b</td>
</tr>
</tbody>
</table>
<x>
<h2>List (ordered, 1)</h2>
<table>
<thead>
<tr>
<th align="left">a</th>
</tr>
</thead>
<tbody>
<tr>
<td align="left">b</td>
</tr>
</tbody>
</table>
<ol>
<li>c</li>
</ol>
<h2>List (ordered, other)</h2>
<table>
<thead>
<tr>
<th align="left">a</th>
</tr>
</thead>
<tbody>
<tr>
<td align="left">b</td>
</tr>
</tbody>
</table>
<ol start="2">
<li>c</li>
</ol>
<h2>List (unordered)</h2>
<table>
<thead>
<tr>
<th align="left">a</th>
</tr>
</thead>
<tbody>
<tr>
<td align="left">b</td>
</tr>
</tbody>
</table>
<ul>
<li>c</li>
</ul>
<h2>List (unordered, blank)</h2>
<table>
<thead>
<tr>
<th align="left">a</th>
</tr>
</thead>
<tbody>
<tr>
<td align="left">b</td>
</tr>
</tbody>
</table>
<ul>
<li></li>
</ul>
<p>c</p>
<h2>List (unordered, blank start)</h2>
<table>
<thead>
<tr>
<th align="left">a</th>
</tr>
</thead>
<tbody>
<tr>
<td align="left">b</td>
</tr>
</tbody>
</table>
<ul>
<li>c</li>
</ul>
<h2>Thematic break</h2>
<table>
<thead>
<tr>
<th align="left">a</th>
</tr>
</thead>
<tbody>
<tr>
<td align="left">b</td>
</tr>
</tbody>
</table>
<hr />
"#,
        "should match interrupt like GitHub"
    );

    assert_eq!(
        to_html_with_options(
            r###"# Loose

## Loose

Header 1 | Header 2
-------- | --------
Cell 1   | Cell 2
Cell 3   | Cell 4

## One “column”, loose

a
-
b

## No pipe in first row

a
| - |
"###,
            &Options::gfm()
        ),
        r###"<h1>Loose</h1>
<h2>Loose</h2>
<table>
<thead>
<tr>
<th>Header 1</th>
<th>Header 2</th>
</tr>
</thead>
<tbody>
<tr>
<td>Cell 1</td>
<td>Cell 2</td>
</tr>
<tr>
<td>Cell 3</td>
<td>Cell 4</td>
</tr>
</tbody>
</table>
<h2>One “column”, loose</h2>
<h2>a</h2>
<p>b</p>
<h2>No pipe in first row</h2>
<table>
<thead>
<tr>
<th>a</th>
</tr>
</thead>
</table>
"###,
        "should match loose tables like GitHub"
    );

    assert_eq!(
        to_html_with_options(
            r"# Some more escapes

| Head          |
| ------------- |
| A | Alpha     |
| B \| Bravo    |
| C \\| Charlie |
| D \\\| Delta  |
| E \\\\| Echo  |

Note: GH has a bug where in case C and E, the escaped escape is treated as a
normal escape: <https://github.com/github/cmark-gfm/issues/277>.
",
            &Options::gfm()
        ),
        r#"<h1>Some more escapes</h1>
<table>
<thead>
<tr>
<th>Head</th>
</tr>
</thead>
<tbody>
<tr>
<td>A</td>
</tr>
<tr>
<td>B | Bravo</td>
</tr>
<tr>
<td>C \</td>
</tr>
<tr>
<td>D \| Delta</td>
</tr>
<tr>
<td>E \\</td>
</tr>
</tbody>
</table>
<p>Note: GH has a bug where in case C and E, the escaped escape is treated as a
normal escape: <a href="https://github.com/github/cmark-gfm/issues/277">https://github.com/github/cmark-gfm/issues/277</a>.</p>
"#,
        "should match loose escapes like GitHub"
    );

    assert_eq!(
        parse_fixture(
            "| none | left | right | center |\n| - | :- | -: | :-: |\n| a |\n| b | c | d | e | f |",
            &ParseOptions::gfm()
        )?,
        Node::Root(Root {
            children: vec![Node::Table(Table {
                align: vec![
                    AlignKind::None,
                    AlignKind::Left,
                    AlignKind::Right,
                    AlignKind::Center
                ],
                children: vec![
                    Node::TableRow(TableRow {
                        children: vec![
                            Node::TableCell(TableCell {
                                children: vec![Node::Text(Text {
                                    value: "none".into(),
                                    position: Some(Position::new(1, 3, 2, 1, 7, 6))
                                }),],
                                position: Some(Position::new(1, 1, 0, 1, 8, 7))
                            }),
                            Node::TableCell(TableCell {
                                children: vec![Node::Text(Text {
                                    value: "left".into(),
                                    position: Some(Position::new(1, 10, 9, 1, 14, 13))
                                }),],
                                position: Some(Position::new(1, 8, 7, 1, 15, 14))
                            }),
                            Node::TableCell(TableCell {
                                children: vec![Node::Text(Text {
                                    value: "right".into(),
                                    position: Some(Position::new(1, 17, 16, 1, 22, 21))
                                }),],
                                position: Some(Position::new(1, 15, 14, 1, 23, 22))
                            }),
                            Node::TableCell(TableCell {
                                children: vec![Node::Text(Text {
                                    value: "center".into(),
                                    position: Some(Position::new(1, 25, 24, 1, 31, 30))
                                }),],
                                position: Some(Position::new(1, 23, 22, 1, 33, 32))
                            }),
                        ],
                        position: Some(Position::new(1, 1, 0, 1, 33, 32))
                    }),
                    Node::TableRow(TableRow {
                        children: vec![Node::TableCell(TableCell {
                            children: vec![Node::Text(Text {
                                value: "a".into(),
                                position: Some(Position::new(3, 3, 57, 3, 4, 58))
                            }),],
                            position: Some(Position::new(3, 1, 55, 3, 6, 60))
                        }),],
                        position: Some(Position::new(3, 1, 55, 3, 6, 60))
                    }),
                    Node::TableRow(TableRow {
                        children: vec![
                            Node::TableCell(TableCell {
                                children: vec![Node::Text(Text {
                                    value: "b".into(),
                                    position: Some(Position::new(4, 3, 63, 4, 4, 64))
                                }),],
                                position: Some(Position::new(4, 1, 61, 4, 5, 65))
                            }),
                            Node::TableCell(TableCell {
                                children: vec![Node::Text(Text {
                                    value: "c".into(),
                                    position: Some(Position::new(4, 7, 67, 4, 8, 68))
                                }),],
                                position: Some(Position::new(4, 5, 65, 4, 9, 69))
                            }),
                            Node::TableCell(TableCell {
                                children: vec![Node::Text(Text {
                                    value: "d".into(),
                                    position: Some(Position::new(4, 11, 71, 4, 12, 72))
                                }),],
                                position: Some(Position::new(4, 9, 69, 4, 13, 73))
                            }),
                            Node::TableCell(TableCell {
                                children: vec![Node::Text(Text {
                                    value: "e".into(),
                                    position: Some(Position::new(4, 15, 75, 4, 16, 76))
                                }),],
                                position: Some(Position::new(4, 13, 73, 4, 17, 77))
                            }),
                            Node::TableCell(TableCell {
                                children: vec![Node::Text(Text {
                                    value: "f".into(),
                                    position: Some(Position::new(4, 19, 79, 4, 20, 80))
                                }),],
                                position: Some(Position::new(4, 17, 77, 4, 22, 82))
                            }),
                        ],
                        position: Some(Position::new(4, 1, 61, 4, 22, 82))
                    }),
                ],
                position: Some(Position::new(1, 1, 0, 4, 22, 82))
            })],
            position: Some(Position::new(1, 1, 0, 4, 22, 82))
        }),
        "should support GFM tables as `Table`, `TableRow`, `TableCell`s in mdast"
    );

    assert_eq!(
        parse_fixture("| `a\\|b` |\n| - |", &ParseOptions::gfm())?,
        Node::Root(Root {
            children: vec![Node::Table(Table {
                align: vec![AlignKind::None,],
                children: vec![Node::TableRow(TableRow {
                    children: vec![Node::TableCell(TableCell {
                        children: vec![Node::InlineCode(InlineCode {
                            value: "a|b".into(),
                            position: Some(Position::new(1, 3, 2, 1, 9, 8)),
                            lang: None,
                        }),],
                        position: Some(Position::new(1, 1, 0, 1, 11, 10))
                    }),],
                    position: Some(Position::new(1, 1, 0, 1, 11, 10))
                }),],
                position: Some(Position::new(1, 1, 0, 2, 6, 16))
            })],
            position: Some(Position::new(1, 1, 0, 2, 6, 16))
        }),
        "should support weird pipe escapes in code in tables"
    );

    Ok(())
}

#[test]
fn compact_tables_preserve_cells_spans_and_rendering_paths() {
    use base_markdown::{
        render_events,
        stream::{EventKind, TagKind},
        Document, EventParser,
    };
    let cases = [
        "| a | b |\n| :- | -: |\n| c | d |",
        "a|b\n--|--",
        "a|b\n--|--\nx\n|\nx|y|ignored",
        "a|b\n--|--\n2. list",
        "a|b\n--|--\n# heading",
        "a|b\n--|--\n[x]: /x",
        "intro\na|b\n--|--\nx",
        "intro\nsingle\n:-\nbody",
        "||\n|-|\n|",
        "| |\n|-|\n|",
        "|\n|-|\n|",
        "  a | b\n  --- | ---\n  c",
        "  a | b\n  - | -\n  c",
        "a|b\n---\ntext",
        "a|b\n-:|:-:\n~~old~~|[link](https://example.com)",
        "a|b\n-|\ntext",
        "a|b\n-|:x\ntext",
        "a|b\n-|:|--\ntext",
        "a\\|b|c\n---|---\nx|y",
        "a|b\n--|--\n`a\\|b`|c",
        "a|b\n--|--\n`a|b`|c",
        "a|b\n--|--\n|one|\n\nparagraph",
        "a\0b|c\n--|--\nx|y",
        "a|b\n--|--\n<!-- html -->",
        "a|b\n--|--\n[^note]: note",
        "item|text\n--|--\na|b",
        "a|b\n--|--\nitem|text",
        "[a]: /a\n:-\nbody",
        "-\ta|b\n    -|-\n    x|y",
        "- intro\n\ta|b\n  -|-\n  x|y",
        "- a|b\n  -|-\n\tx|y",
        "> a|b\n> -|-\nx|y",
        "intro\n    a|b\n    -|-",
        "a|b\n-x|-",
        "> --|--\n--|--\n> --|--",
        "- x\na|b\n  --|--",
    ];
    let options = Options::gfm();
    let mut configured = Options::gfm();
    configured.parse.frontmatter = true;
    for case in cases {
        for ending in ["", "\n", "\n\n", "\r\n"] {
            let case = format!("{case}{ending}");
            for source in [
                case.clone(),
                case.replace('\n', "\r\n"),
                format!("> {}", case.replace('\n', "\n> ")),
                format!("- {}", case.replace('\n', "\n  ")),
                format!(">\t{}", case.replace('\n', "\n>\t")),
            ] {
                let direct = to_html_with_options(&source, &options);
                let expected = to_html_with_options(&source, &configured);
                // Enabling unrelated frontmatter must preserve table output. Full
                // rendering-path parity is checked below.
                let table_html = |html: &str| {
                    html.split("<table>")
                        .skip(1)
                        .map(|tail| tail.split("</table>").next().unwrap().to_string())
                        .collect::<Vec<_>>()
                };
                assert_eq!(
                    table_html(&direct),
                    table_html(&expected),
                    "table output: {source:?}"
                );
                let tables = |parse: &ParseOptions| {
                    EventParser::new(&source, parse)
                        .filter_map(|event| {
                            let event = event.unwrap();
                            let kind = match &event.kind {
                                EventKind::Start(tag) => tag.kind(),
                                EventKind::End(kind) => *kind,
                                _ => return None,
                            };
                            matches!(
                                kind,
                                TagKind::Table
                                    | TagKind::TableHead
                                    | TagKind::TableBody
                                    | TagKind::TableRow
                                    | TagKind::TableCell
                            )
                            .then_some(event)
                        })
                        .collect::<Vec<_>>()
                };
                assert_eq!(
                    tables(&options.parse),
                    tables(&configured.parse),
                    "table metadata: {source:?}"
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
fn delimiter_rows_only_claim_paragraph_continuation_lines() {
    // As in cmark-gfm, setext underlines and other interrupting lines take precedence over a following delimiter row.
    for (source, expected) in [
        ("a\n===\n|-", "<h1>a</h1>\n<p>|-</p>"),
        ("a\n---\n|-", "<h2>a</h2>\n<p>|-</p>"),
        ("a\n===\n|-|-|", "<h1>a</h1>\n<p>|-|-|</p>"),
        ("a\n===\n|-\nb", "<h1>a</h1>\n<p>|-\nb</p>"),
        ("a\n  ===\n|-", "<h1>a</h1>\n<p>|-</p>"),
        (
            "- a\n---\n  |-",
            "<ul>\n<li>a</li>\n</ul>\n<hr />\n<p>|-</p>",
        ),
        (
            "- a\n  ---\n  |-",
            "<ul>\n<li>\n<h2>a</h2>\n|-</li>\n</ul>",
        ),
        // A lazy line cannot be an underline, so it remains a header candidate.
        (
            "- a\n===\n  |-",
            "<ul>\n<li>a\n<table>\n<thead>\n<tr>\n<th>===</th>\n</tr>\n</thead>\n</table>\n</li>\n</ul>",
        ),
        (
            "> a\n===\n> |-",
            "<blockquote>\n<p>a</p>\n<table>\n<thead>\n<tr>\n<th>===</th>\n</tr>\n</thead>\n</table>\n</blockquote>",
        ),
        // After a definition, an underline-shaped line is a header when a delimiter row follows, and text otherwise.
        (
            "[a]: /u\n===\n|-",
            "<table>\n<thead>\n<tr>\n<th>===</th>\n</tr>\n</thead>\n</table>",
        ),
        (
            "[a]: /u\n---\n|-",
            "<table>\n<thead>\n<tr>\n<th>---</th>\n</tr>\n</thead>\n</table>",
        ),
        ("[a]: /u\n---\n", "<p>---</p>\n"),
        ("[a]: /u\n# h\n|-", "<h1>h</h1>\n<p>|-</p>"),
        // On a line that closes or opens containers, the line is a thematic break.
        (
            "- [a]: /u\n---\n:-:",
            "<ul>\n<li></li>\n</ul>\n<hr />\n<p>:-:</p>",
        ),
        (
            "[a]: /u\n> ---\n> |-",
            "<blockquote>\n<hr />\n<p>|-</p>\n</blockquote>",
        ),
        (
            "[a]: /u\n1. ---\n   |-",
            "<ol>\n<li>\n<hr />\n|-</li>\n</ol>",
        ),
        ("[a]: /u\n> ---", "<blockquote>\n<hr />\n</blockquote>"),
        (
            "[a]: /u\n> ===\n> |-",
            "<blockquote>\n<table>\n<thead>\n<tr>\n<th>===</th>\n</tr>\n</thead>\n</table>\n</blockquote>",
        ),
        // cmark-gfm leaves this definition as literal text because the table splits its paragraph; base-markdown keeps extracting it (#377).
        (
            "- [a]: /u\n===\n  |-",
            "<ul>\n<li>\n<table>\n<thead>\n<tr>\n<th>===</th>\n</tr>\n</thead>\n</table>\n</li>\n</ul>",
        ),
        (
            "a\nb\n|-",
            "<p>a</p>\n<table>\n<thead>\n<tr>\n<th>b</th>\n</tr>\n</thead>\n</table>",
        ),
    ] {
        assert_eq!(
            to_html_with_options(source, &Options::gfm()),
            expected,
            "{:?}",
            source
        );
    }
}

/// A head of 129 columns, then rows of one cell, `r0`, `r1` and so on, after `prefix` on the first
/// line and `indent` on the others, then the lines of `after`. Each row lacks 128 cells, so the
/// first 128 rows lack 16,384, the most that a table adds, and the 129th, which crosses that, is
/// still filled: the 130th ends the table.
fn narrow_rows(prefix: &str, indent: &str, rows: usize, after: &str) -> String {
    let mut source = format!(
        "{prefix}{}\n{indent}{}\n",
        "|a".repeat(129),
        "|-".repeat(129)
    );
    for row in 0..rows {
        source += &format!("{indent}r{row}\n");
    }
    for line in after.lines() {
        source += &format!("{indent}{line}\n");
    }
    source
}

/// The table of `narrow_rows` that holds `rows` rows, each `r` and its number with 128 empty
/// cells, without the line ending after it.
fn narrow_table(rows: usize) -> String {
    let mut html = format!(
        "<table>\n<thead>\n<tr>\n{}</tr>\n</thead>\n<tbody>\n",
        "<th>a</th>\n".repeat(129)
    );
    for row in 0..rows {
        html += &format!(
            "<tr>\n<td>r{row}</td>\n{}</tr>\n",
            "<td></td>\n".repeat(128)
        );
    }
    html + "</tbody>\n</table>"
}

#[test]
fn table_cells_added_to_narrow_rows_are_limited() {
    for (source, expected) in [
        // The 129th row crosses the limit and is still filled.
        (narrow_rows("", "", 129, ""), narrow_table(129)),
        // The next row ends the table, as in cmark-gfm, and starts a paragraph that takes the
        // lines after it, which the table would have taken as rows.
        (
            narrow_rows("", "", 131, "|x|y\nz"),
            narrow_table(129) + "\n<p>r129\nr130\n|x|y\nz</p>",
        ),
        // The line that ends the table can head another, which counts its own cells.
        (
            narrow_rows("", "", 129, "|x|y\n|-|-\nz"),
            narrow_table(129)
                + "\n<table>\n<thead>\n<tr>\n<th>x</th>\n<th>y</th>\n</tr>\n</thead>\n<tbody>\n<tr>\n<td>z</td>\n<td></td>\n</tr>\n</tbody>\n</table>",
        ),
        // Or anything else that starts there.
        (
            narrow_rows("", "", 129, "# h\nz"),
            narrow_table(129) + "\n<h1>h</h1>\n<p>z</p>",
        ),
        // In containers, the paragraph stays in them.
        (
            narrow_rows("> ", "> ", 130, ""),
            format!(
                "<blockquote>\n{}\n<p>r129</p>\n</blockquote>",
                narrow_table(129)
            ),
        ),
        (
            narrow_rows("- ", "  ", 130, "z"),
            format!("<ul>\n<li>\n{}\nr129\nz</li>\n</ul>", narrow_table(129)),
        ),
    ] {
        let expected = expected + "\n";
        assert_eq!(to_html(&source), expected, "{source:?}");
        let document = Document::parse(source.as_str(), &ParseOptions::default()).unwrap();
        let mut html = String::new();
        document
            .render_html(&CompileOptions::default(), &mut html)
            .unwrap();
        assert_eq!(html, expected, "{source:?}");
    }
}

#[test]
fn table_rows_wider_than_the_head_do_not_raise_the_limit() {
    // cmark-gfm counts at most one cell per column of a row, so rows wider than the head do not
    // make up for narrow ones: 64 narrow rows, 4 rows of 300 cells and 65 narrow rows fill the
    // table, and the next row ends it.
    let wide = "|w".repeat(300);
    let mut source = format!("{}\n{}\n", "|a".repeat(129), "|-".repeat(129));
    source += &"n\n".repeat(64);
    source += &format!("{wide}\n").repeat(4);
    source += &"n\n".repeat(65);
    source += "end\n";
    let html = to_html(&source);
    assert_eq!(html.matches("<tr>").count(), 1 + 64 + 4 + 65, "{}", html);
    assert!(html.ends_with("</table>\n<p>end</p>\n"), "{}", html);
}

#[test]
fn tables_ended_by_the_limit_round_trip() {
    // The writer writes each row with the cells it has, so the table reads back with the same
    // rows, which lack as many cells, and the limit ends it at the same line. A paragraph,
    // definition or table after it is written on the next line, so an item of a tight list stays
    // tight, normalizing keeps the HTML, and the output is about the size of the source (#342).
    let tight = |after: &str| narrow_rows("- ", "  ", 129, after) + "- next\n";
    for source in [
        narrow_rows("", "", 129, ""),
        narrow_rows("", "", 131, "|x|y\nz"),
        narrow_rows("", "", 129, "|x|y\n|-|-\nz"),
        narrow_rows("", "", 129, "[d]: /u\nz"),
        narrow_rows("", "", 129, "z\n==="),
        narrow_rows("> ", "> ", 130, ""),
        narrow_rows("> ", "> ", 129, "[d]: /u\nx|y\n-|-"),
        narrow_rows("- > ", "  > ", 129, "[d]: /u") + "- next\n",
        narrow_rows("- ", "  ", 130, "z"),
        tight("z"),
        tight("[d]: /u"),
        tight("x|y\n-|-"),
        tight("z\n---"),
        narrow_rows("- - ", "    ", 129, "z") + "  - next\n- last\n",
        narrow_rows("[^n]: ", "    ", 129, "z") + "x[^n]\n",
        narrow_rows("", "", 130, "") + "\n" + &narrow_rows("", "", 140, ""),
    ] {
        let document = Document::parse(source.as_str(), &ParseOptions::default()).unwrap();
        let normalized = normalized(document.clone());
        let html = |document: &Document<&str>| {
            let mut html = String::new();
            document
                .render_html(&CompileOptions::default(), &mut html)
                .unwrap();
            html
        };
        assert_eq!(html(&normalized), html(&document), "{:?}", source);
        assert!(
            !html(&document).contains("<li>\n<p>"),
            "{:?} has a loose item",
            source
        );
        let output = to_markdown(&normalized).unwrap();
        assert!(output.contains("| r128 |\n"), "{}", output);
        assert!(output.len() < 4 * source.len(), "{}", output);
        assert!(
            matches!(
                round_trip(document, &MarkdownOptions::default(), false),
                Outcome::Pass
            ),
            "{:?}",
            source
        );
    }
}

/// The number of cells in each row of the first table of `document`, in order.
fn row_widths<S: AsRef<str>>(document: &Document<S>) -> Vec<usize> {
    use base_markdown::stream::{EventKind, Tag};
    document
        .descendants(document.root())
        .filter(|&id| {
            matches!(
                document.node(id).unwrap().kind,
                EventKind::Start(Tag::TableRow)
            )
        })
        .map(|row| document.children(row).count())
        .collect()
}

#[test]
fn rows_hold_the_cells_written_in_them() {
    use base_markdown::stream::{EventKind, Tag};
    use base_markdown::EventParser;
    // A row narrower than the head holds the cells it has, one wider holds all of its own, and a
    // row of two pipes holds one empty cell, in the events and the tree. Only the HTML gives a row
    // a cell for each column it lacks, aligned as its column, and leaves out the cells after the
    // last column.
    let source = "| a | b |\n| :- | -: |\n| c |\n| d | e | *f* |\n||\n";
    let options = ParseOptions::default();
    let cells = EventParser::new(source, &options)
        .filter(|event| {
            matches!(
                event.as_ref().unwrap().kind,
                EventKind::Start(Tag::TableCell)
            )
        })
        .count();
    assert_eq!(cells, 7);
    let document = Document::parse(source, &options).unwrap();
    assert_eq!(row_widths(&document), [2, 1, 3, 1]);
    let table = document.children(document.root()).next().unwrap();
    assert_eq!(
        document.node(table).unwrap().kind,
        EventKind::Start(Tag::Table {
            alignments: Box::new([AlignKind::Left, AlignKind::Right]),
        })
    );
    assert_eq!(document.resolve().text_content(table), "abcdef");
    let expected = "<table>\n<thead>\n<tr>\n<th align=\"left\">a</th>\n<th align=\"right\">b</th>\n</tr>\n</thead>\n<tbody>\n<tr>\n<td align=\"left\">c</td>\n<td align=\"right\"></td>\n</tr>\n<tr>\n<td align=\"left\">d</td>\n<td align=\"right\">e</td>\n</tr>\n<tr>\n<td align=\"left\"></td>\n<td align=\"right\"></td>\n</tr>\n</tbody>\n</table>\n";
    assert_eq!(to_html(source), expected);
    let mut html = String::new();
    document
        .render_html(&CompileOptions::default(), &mut html)
        .unwrap();
    assert_eq!(html, expected);
    // The rows are written as they are, and read back so.
    assert_eq!(
        to_markdown(&normalized(document.clone())).unwrap(),
        "| a | b |\n| :--- | ---: |\n| c |\n| d | e | *f* |\n|  |\n"
    );
    assert!(matches!(
        round_trip(document, &MarkdownOptions::default(), false),
        Outcome::Pass
    ));
}

#[test]
fn rows_split_as_in_cmark_gfm() {
    // A line of only a pipe has no cell, so it is no row: the table ends and the line is read
    // again, as a paragraph. A line that continues a paragraph heads a table however far it is
    // indented, as the paragraph's text holds it without its indentation (#343). The HTML is
    // cmark-gfm's.
    let head = "<table>\n<thead>\n<tr>\n<th>a</th>\n<th>b</th>\n</tr>\n</thead>\n";
    let xy = "<table>\n<thead>\n<tr>\n<th>x</th>\n<th>y</th>\n</tr>\n</thead>\n</table>\n";
    let cases = [
        ("a|b\n-|-\n|\nc\n", format!("{head}</table>\n<p>|\nc</p>\n")),
        (
            "a|b\n-|-\n | \t\nc\n",
            format!("{head}</table>\n<p>|\nc</p>\n"),
        ),
        (
            "a|b\n-|-\nx\n|\n",
            format!(
                "{head}<tbody>\n<tr>\n<td>x</td>\n<td></td>\n</tr>\n</tbody>\n</table>\n<p>|</p>\n"
            ),
        ),
        // Two pipes hold an empty cell.
        (
            "a|b\n-|-\n||\n",
            format!("{head}<tbody>\n<tr>\n<td></td>\n<td></td>\n</tr>\n</tbody>\n</table>\n"),
        ),
        ("z\n    |x|y\n|-|-\n", format!("<p>z</p>\n{xy}")),
        ("z\n    x|y\n-|-\n", format!("<p>z</p>\n{xy}")),
        ("z\n\t|x|y\n|-|-\n", format!("<p>z</p>\n{xy}")),
        ("z\n        |x|y\n|-|-\n", format!("<p>z</p>\n{xy}")),
        (
            "> z\n>     |x|y\n> |-|-\n",
            format!("<blockquote>\n<p>z</p>\n{xy}</blockquote>\n"),
        ),
        (
            "- z\n      |x|y\n  |-|-\n",
            format!("<ul>\n<li>z\n{xy}</li>\n</ul>\n"),
        ),
        // A head is read as one before anything else it could start, such as an item of an
        // ordered list that does not start at 1, which cannot interrupt a paragraph.
        (
            "a\n2. x|y\n-|-\n",
            format!("<p>a</p>\n{}", xy.replace("<th>x</th>", "<th>2. x</th>")),
        ),
        (
            "a\n2.     x|y\n-|-\n",
            format!(
                "<p>a</p>\n{}",
                xy.replace("<th>x</th>", "<th>2.     x</th>")
            ),
        ),
        (
            "a\n2.\t\tx|y\n-|-\n",
            format!("<p>a</p>\n{}", xy.replace("<th>x</th>", "<th>2.\t\tx</th>")),
        ),
        (
            "a\n0)     |y\n-|-\n",
            format!("<p>a</p>\n{}", xy.replace("<th>x</th>", "<th>0)</th>")),
        ),
        (
            "- a\n  2.     x|y\n  -|-\n",
            format!(
                "<ul>\n<li>a\n{}</li>\n</ul>\n",
                xy.replace("<th>x</th>", "<th>2.     x</th>")
            ),
        ),
        (
            "> a\n> 0)     |y\n> -|-\n",
            format!(
                "<blockquote>\n<p>a</p>\n{}</blockquote>\n",
                xy.replace("<th>x</th>", "<th>0)</th>")
            ),
        ),
        // A lazy line indented four columns heads no table.
        (
            "> z\n    |x|y\n> |-|-\n",
            "<blockquote>\n<p>z\n|x|y\n|-|-</p>\n</blockquote>\n".into(),
        ),
        // A delimiter row indented four columns is no delimiter row, and a paragraph's first line
        // indented four columns is code.
        ("z\n|x|y\n    |-|-\n", "<p>z\n|x|y\n|-|-</p>\n".into()),
        (
            "    |x|y\n|-|-\n",
            "<pre><code>|x|y\n</code></pre>\n<p>|-|-</p>\n".into(),
        ),
    ];
    for (source, expected) in &cases {
        for options in [Options::gfm(), Options::default()] {
            assert_eq!(
                &to_html_with_options(source, &options),
                expected,
                "{:?}",
                source
            );
        }
        let document = Document::parse(*source, &ParseOptions::default()).unwrap();
        assert!(
            matches!(
                round_trip(document, &MarkdownOptions::default(), false),
                Outcome::Pass
            ),
            "{:?} round trips",
            source
        );
    }
}

#[test]
fn cells_after_the_last_column_call_no_footnote() {
    // HTML leaves out a cell after the last column with everything in it, so a footnote call in
    // it neither numbers nor shows its footnote, as when the parser dropped the cell.
    let gfm = Options::gfm();
    assert_eq!(
        to_html_with_options("| a |\n| - |\n| b | c[^n] |\n\n[^n]: note\n", &gfm),
        "<table>\n<thead>\n<tr>\n<th>a</th>\n</tr>\n</thead>\n<tbody>\n<tr>\n<td>b</td>\n</tr>\n</tbody>\n</table>\n"
    );
    let source = "| a |\n| - |\n| b | c[^m] |\n\nx[^n] y[^m]\n\n[^m]: m\n[^n]: n\n";
    let html = to_html_with_options(source, &gfm);
    assert!(html.contains("<sup><a href=\"#user-content-fn-n\" id=\"user-content-fnref-n\" data-footnote-ref=\"\" aria-describedby=\"footnote-label\">1</a></sup>"), "{}", html);
    assert!(html.contains("id=\"user-content-fnref-m\" data-footnote-ref=\"\" aria-describedby=\"footnote-label\">2</a>"), "{}", html);
    assert!(!html.contains("fnref-m-2"), "{}", html);
    // The tree holds the call, which a document renders as the parser does.
    let document = Document::parse(source, &gfm.parse).unwrap();
    let mut rendered = String::new();
    document.render_html(&gfm.compile, &mut rendered).unwrap();
    assert_eq!(rendered, html);
}

/// A document of one table of columns aligned as `alignments`, of `parts`, each a head or body
/// of rows of cells of those texts, and the rows' IDs. It is given as events, which build it as
/// they give it, where edits, whose commit normalizes, would not leave it so.
fn built_table(
    alignments: &[AlignKind],
    parts: &[(bool, &[&[&str]])],
) -> (Document, Vec<base_markdown::NodeId>) {
    use base_markdown::stream::{Event, EventKind, Tag, TagKind, Text};
    let event = |kind| Event { kind, span: 0..0 };
    let mut events = vec![
        event(EventKind::Start(Tag::Document {
            line_ending: None,
            frontmatter: None,
        })),
        event(EventKind::Start(Tag::Table {
            alignments: alignments.into(),
        })),
    ];
    for (head, part_rows) in parts {
        let (tag, kind) = if *head {
            (Tag::TableHead, TagKind::TableHead)
        } else {
            (Tag::TableBody, TagKind::TableBody)
        };
        events.push(event(EventKind::Start(tag)));
        for cells in *part_rows {
            events.push(event(EventKind::Start(Tag::TableRow)));
            for value in *cells {
                events.push(event(EventKind::Start(Tag::TableCell)));
                events.push(event(EventKind::Text(Text::from(value.to_string()))));
                events.push(event(EventKind::End(TagKind::TableCell)));
            }
            events.push(event(EventKind::End(TagKind::TableRow)));
        }
        events.push(event(EventKind::End(kind)));
    }
    events.push(event(EventKind::End(TagKind::Table)));
    events.push(event(EventKind::End(TagKind::Document)));
    let document = build(ParseOptions::default(), "", events);
    let rows = document
        .descendants(document.root())
        .filter(|&id| {
            matches!(
                document.node(id).unwrap().kind,
                EventKind::Start(Tag::TableRow)
            )
        })
        .collect();
    (document, rows)
}

/// The HTML of `id` in `document`.
fn node_html(document: &Document, id: base_markdown::NodeId) -> String {
    let mut html = String::new();
    document
        .resolve()
        .render_node(id, &CompileOptions::default(), &mut html)
        .unwrap();
    html
}

/// The HTML of `id` in the session's tree, before the commit normalizes it.
fn session_html(editor: &mut base_markdown::Editor, id: base_markdown::NodeId) -> String {
    let mut html = String::new();
    editor
        .resolution()
        .render_node(id, &CompileOptions::default(), &mut html)
        .unwrap();
    html
}

#[test]
fn built_tables_render_their_rows_by_their_columns() {
    // The table's first row, its head row, defines its columns: every other row is padded and
    // cut to them, and a column takes the table's alignment for it, or none.
    let (document, rows) = built_table(
        &[AlignKind::Center, AlignKind::None],
        &[
            (true, &[&["a", "b", "c"]]),
            (false, &[&[], &["d", "e", "f", "g[^n]"]]),
        ],
    );
    let root = document.root();
    assert_eq!(
        node_html(&document, root),
        "<table>\n<thead>\n<tr>\n<th align=\"center\">a</th>\n<th>b</th>\n<th>c</th>\n</tr>\n</thead><tbody>\n<tr>\n<td align=\"center\"></td>\n<td></td>\n<td></td>\n</tr>\n<tr>\n<td align=\"center\">d</td>\n<td>e</td>\n<td>f</td>\n</tr>\n</tbody>\n</table>"
    );
    // A row or part rendered alone is rendered by its table's columns, and a cell alone has no
    // column, so it is not aligned, but is a header cell in a head, and shows its content even
    // after the last column.
    assert_eq!(
        node_html(&document, rows[2]),
        "<tr>\n<td align=\"center\">d</td>\n<td>e</td>\n<td>f</td>\n</tr>"
    );
    assert_eq!(
        node_html(&document, rows[0]),
        "<tr>\n<th align=\"center\">a</th>\n<th>b</th>\n<th>c</th>\n</tr>"
    );
    let first = document.children(rows[0]).next().unwrap();
    assert_eq!(node_html(&document, first), "<th>a</th>");
    let last = document.children(rows[2]).last().unwrap();
    assert_eq!(node_html(&document, last), "<td>g[^n]</td>");
    let table = document.children(root).next().unwrap();
    let body = document.children(table).last().unwrap();
    assert_eq!(node_html(&document, body).matches("<td").count(), 6);
    // A row outside a table has no columns, so its cells are rendered as they are, until the
    // commit frees it.
    let mut alone = edit(document.clone());
    alone.detach(rows[2]).unwrap();
    assert_eq!(
        session_html(&mut alone, rows[2]),
        "<tr>\n<td>d</td>\n<td>e</td>\n<td>f</td>\n<td>g[^n]</td>\n</tr>"
    );
    // Normalizing gives the empty row a cell and the table an alignment for each column, and
    // keeps the HTML, as the writer writes it.
    let before = node_html(&document, root);
    let document = normalized(document);
    assert_eq!(row_widths(&document), [3, 1, 4]);
    let after = node_html(&document, root);
    assert_eq!(after.replace('\n', ""), before.replace('\n', ""));
    let read = Document::parse(to_markdown(&document).unwrap(), &ParseOptions::default()).unwrap();
    assert_eq!(node_html(&read, read.root()).trim_end(), after);
    // A table without alignments is unaligned, and is padded and cut to its head row, as is one
    // whose first row is in a body, which normalizing makes its head; a head row of no cells has
    // one column, as it is written with one cell; and a table whose first part has no row
    // declares no columns, so its rows render as written, until normalizing makes its first row
    // define them. Each is written as normalizing makes it.
    let cells = |html: &str| {
        html.replace('\n', "")
            .replace("<thead>", "")
            .replace("</thead>", "")
            .replace("<tbody>", "")
            .replace("</tbody>", "")
            .replace("<th", "<td")
            .replace("</th>", "</td>")
    };
    for (alignments, parts, expected, normalized) in [
        (
            &[][..],
            &[(true, &[&["x"][..]][..]), (false, &[&["y", "z"]])][..],
            "<table>\n<thead>\n<tr>\n<th>x</th>\n</tr>\n</thead><tbody>\n<tr>\n<td>y</td>\n</tr>\n</tbody>\n</table>",
            None,
        ),
        (
            &[AlignKind::Right],
            &[(false, &[&["x", "w"][..], &["y"], &["z", "v", "u"]][..])],
            "<table><tbody>\n<tr>\n<td align=\"right\">x</td>\n<td>w</td>\n</tr>\n<tr>\n<td align=\"right\">y</td>\n<td></td>\n</tr>\n<tr>\n<td align=\"right\">z</td>\n<td>v</td>\n</tr>\n</tbody>\n</table>",
            None,
        ),
        (
            &[AlignKind::Left],
            &[(true, &[&[][..]][..]), (false, &[&["y", "z"]])],
            "<table>\n<thead>\n<tr>\n<th align=\"left\"></th>\n</tr>\n</thead><tbody>\n<tr>\n<td align=\"left\">y</td>\n</tr>\n</tbody>\n</table>",
            None,
        ),
        (
            &[AlignKind::Right],
            &[(true, &[][..]), (false, &[&["x", "w"][..], &["y", "z", "v"]][..])],
            "<table>\n<thead>\n</thead><tbody>\n<tr>\n<td align=\"right\">x</td>\n<td>w</td>\n</tr>\n<tr>\n<td align=\"right\">y</td>\n<td>z</td>\n<td>v</td>\n</tr>\n</tbody>\n</table>",
            Some("<table><tr><td align=\"right\">x</td><td>w</td></tr><tr><td align=\"right\">y</td><td>z</td></tr></table>"),
        ),
        // A table whose rows hold no cells is kept, each row given the cell it renders with.
        (
            &[],
            &[(true, &[&[][..]][..]), (false, &[&[], &[]])],
            "<table>\n<thead>\n<tr>\n<th></th>\n</tr>\n</thead><tbody>\n<tr>\n<td></td>\n</tr>\n<tr>\n<td></td>\n</tr>\n</tbody>\n</table>",
            None,
        ),
    ] {
        let (document, _) = built_table(alignments, parts);
        let root = document.root();
        assert_eq!(node_html(&document, root), expected);
        let document = support::normalized(document);
        let after = node_html(&document, root);
        assert_eq!(
            cells(&after),
            normalized.map_or_else(|| cells(expected), str::to_string),
            "{:?}",
            parts
        );
        let read =
            Document::parse(to_markdown(&document).unwrap(), &ParseOptions::default()).unwrap();
        assert_eq!(node_html(&read, read.root()).trim_end(), after);
    }
    // A separator first in a table, or in its first part, leaves it no first row, so it declares
    // no columns, and rendering it, or any of its rows or parts alone, takes its rows as written.
    use base_markdown::stream::{EventKind, Text};
    let separator = || EventKind::Separator {
        value: Text::Literal("\n"),
        conditional: false,
    };
    for in_part in [false, true] {
        let (document, rows) = built_table(&[], &[(false, &[&["x"][..], &["y", "z"]][..])]);
        let root = document.root();
        let table = document.children(root).next().unwrap();
        let body = document.children(table).next().unwrap();
        let (parent, before) = if in_part {
            (body, rows[0])
        } else {
            (table, body)
        };
        // Rendered in the session, before the commit normalizes the separator away.
        let mut document = edit(document);
        let id = document.append_child(parent, separator()).unwrap();
        document.attach(parent, id, Some(before)).unwrap();
        let html = session_html(&mut document, root);
        assert!(html.contains("<td>y</td>\n<td>z</td>"), "{}", html);
        assert!(session_html(&mut document, rows[1]).contains("<td>z</td>"));
        assert!(session_html(&mut document, body).contains("<td>z</td>"));
    }
}

#[test]
fn built_tables_get_the_separators_the_parser_gives_a_table() {
    use base_markdown::stream::{EventKind, Tag, Text};
    // A table built with a head as wide as its columns, but without the separators the parser
    // puts after the head's row, between the head and the body, and between rows, is reshaped
    // by normalizing, so it renders as it reads back. It is given as events, which build it as
    // they give it, where edits, whose commit normalizes, would not leave it so.
    let event = |kind| base_markdown::stream::Event { kind, span: 0..0 };
    let mut events = vec![
        event(EventKind::Start(Tag::Document {
            line_ending: None,
            frontmatter: None,
        })),
        event(EventKind::Start(Tag::Table {
            alignments: Box::new([AlignKind::None]),
        })),
    ];
    use base_markdown::stream::TagKind;
    for (part, values) in [(true, &["a"][..]), (false, &["b", "c"])] {
        let (tag, kind) = if part {
            (Tag::TableHead, TagKind::TableHead)
        } else {
            (Tag::TableBody, TagKind::TableBody)
        };
        events.push(event(EventKind::Start(tag)));
        for value in values {
            events.push(event(EventKind::Start(Tag::TableRow)));
            events.push(event(EventKind::Start(Tag::TableCell)));
            events.push(event(EventKind::Text(Text::from(value.to_string()))));
            events.push(event(EventKind::End(TagKind::TableCell)));
            events.push(event(EventKind::End(TagKind::TableRow)));
        }
        events.push(event(EventKind::End(kind)));
    }
    events.push(event(EventKind::End(TagKind::Table)));
    events.push(event(EventKind::End(TagKind::Document)));
    let document = build(ParseOptions::default(), "", events);
    let root = document.root();
    let table = document.children(root).next().unwrap();
    let [head, body] = document.children(table).collect::<Vec<_>>()[..] else {
        unreachable!("a head and a body")
    };
    assert!(!unchanged_by_normalize(&document));
    let document = normalized(document);
    assert!(unchanged_by_normalize(&document));
    // The tree a session's view gives, built again, is the document itself.
    assert!(unchanged_by_normalize(&as_built(
        edit(document.clone()).view()
    )));
    let html = |document: &Document| {
        let mut html = String::new();
        document
            .render_html(&CompileOptions::default(), &mut html)
            .unwrap();
        // The line ending at the end, which a built tree has no source for, is not compared.
        html.trim_end().to_string()
    };
    let output = to_markdown(&document).unwrap();
    let read = Document::parse(output.clone(), &ParseOptions::default()).unwrap();
    assert_eq!(html(&document), html(&read));
    assert!(html(&document).contains("</thead>\n<tbody>"));
    // Each missing or extra separator is reshaped too.
    for (parent, remove) in [(head, true), (table, true), (body, true), (body, false)] {
        let mut edited = edit(document.clone());
        if remove {
            let separator = document
                .children(parent)
                .find(|&id| matches!(document.node(id).unwrap().kind, EventKind::Separator { .. }))
                .unwrap();
            edited.detach(separator).unwrap();
        } else {
            edited
                .append_child(
                    parent,
                    EventKind::Separator {
                        value: Text::Literal("\n"),
                        conditional: false,
                    },
                )
                .unwrap();
        }
        assert!(!unchanged_by_normalize(&as_built(edited.view())));
        let edited = edited.commit();
        assert_eq!(html(&edited), html(&read));
    }
}

#[test]
fn labels_in_cells_read_escaped_pipes_as_pipes() {
    use base_markdown::stream::{EventKind, Reference, Tag, Target};
    // cmark-gfm takes the backslash before each pipe out of a cell before reading it, so in a
    // cell `\|` is a pipe in the label of a reference or footnote call too, which binds the
    // definition whose label has it bare, as the code span's value has it (#209). The HTML is
    // cmark-gfm's.
    let row = |cell: &str| {
        format!("<table>\n<thead>\n<tr>\n<th>h</th>\n</tr>\n</thead>\n<tbody>\n<tr>\n<td>{cell}</td>\n</tr>\n</tbody>\n</table>\n")
    };
    for (cell, definition, html) in [
        ("[x][a\\|b]", "[a|b]: /u", row("<a href=\"/u\">x</a>")),
        ("[x][A\\|B]", "[a|b]: /u", row("<a href=\"/u\">x</a>")),
        ("[x][a\\|b]", "[a\\|b]: /u", row("[x][a|b]")),
        ("[a\\|b]", "[a|b]: /u", row("<a href=\"/u\">a|b</a>")),
        ("[a\\|b][]", "[a|b]: /u", row("<a href=\"/u\">a|b</a>")),
        (
            "![x][a\\|b]",
            "[a|b]: /u",
            row("<img src=\"/u\" alt=\"x\" />"),
        ),
        (
            "`a\\|b` [x][a\\|b]",
            "[a|b]: /u",
            row("<code>a|b</code> <a href=\"/u\">x</a>"),
        ),
        // Three backslashes are an escaped backslash and an escaped pipe.
        (
            "[x][a\\\\\\|b]",
            "[a\\\\|b]: /u",
            row("<a href=\"/u\">x</a>"),
        ),
    ] {
        let source = format!("| h |\n| - |\n| {cell} |\n\n{definition}\n");
        assert_eq!(
            to_html_with_options(&source, &Options::gfm()),
            html,
            "{:?}",
            source
        );
    }
    // The label holds the pipe bare, and so does a footnote call's.
    let document = Document::parse(
        "| h |\n| - |\n| [x][a\\|b] [^c\\|d] |\n\n[a|b]: /u\n\n[^c|d]: n\n",
        &ParseOptions::gfm(),
    )
    .unwrap();
    let mut labels = Vec::new();
    for id in document.descendants(document.root()) {
        match &document.node(id).unwrap().kind {
            EventKind::Start(Tag::Link(Target::Reference(reference))) => {
                let Reference { label, .. } = reference.as_ref();
                labels.push(label.resolve(document.source()).unwrap().to_string());
            }
            EventKind::FootnoteReference { identifier, label } => {
                labels.push(identifier.resolve(document.source()).unwrap().to_string());
                labels.push(
                    label
                        .as_ref()
                        .unwrap()
                        .resolve(document.source())
                        .unwrap()
                        .to_string(),
                );
            }
            _ => {}
        }
    }
    assert_eq!(labels, ["a|b", "C|D", "c|d"]);
    // Outside a table, the escape stays in the label.
    assert_eq!(
        to_html_with_options("[x][a\\|b]\n\n[a|b]: /u\n", &Options::gfm()),
        "<p>[x][a|b]</p>\n"
    );
}

#[test]
fn autolinks_and_html_in_cells_read_escaped_pipes_as_pipes() {
    // cmark-gfm takes the backslash before each pipe out of a cell before reading it, so in a
    // cell `\|` is a pipe in an autolink, `<…>` or literal, and in inline HTML, as it is in code
    // and labels (#209). Each is written with its pipes escaped again, so normalizing keeps an
    // autolink that holds one in link text (#477). The HTML is cmark-gfm's, but for the `www.`
    // literal, which links to `https://` (see `Options::gfm`). A literal next to punctuation is
    // written as `<…>`, as it is anywhere.
    let options = Options {
        compile: CompileOptions {
            allow_dangerous_html: true,
            ..CompileOptions::gfm()
        },
        ..Options::gfm()
    };
    let row = |cell: &str| {
        format!("<table>\n<thead>\n<tr>\n<th>h</th>\n</tr>\n</thead>\n<tbody>\n<tr>\n<td>{cell}</td>\n</tr>\n</tbody>\n</table>\n")
    };
    let html = |document: &Document<String>| {
        let mut output = String::new();
        base_markdown::render_events(
            document.source(),
            document.events(),
            &options.compile,
            &mut output,
        )
        .unwrap();
        output
    };
    for (cell, expected, written) in [
        (
            "<http://a.b/\\|>",
            "<a href=\"http://a.b/%7C\">http://a.b/|</a>",
            None,
        ),
        (
            "a <http://a.b/\\|c> d",
            "a <a href=\"http://a.b/%7Cc\">http://a.b/|c</a> d",
            None,
        ),
        (
            "<a\\|b@c.d>",
            "<a href=\"mailto:a%7Cb@c.d\">a|b@c.d</a>",
            None,
        ),
        (
            "[<http://a.b/\\|>](m)",
            "<a href=\"m\"><a href=\"http://a.b/%7C\">http://a.b/|</a></a>",
            None,
        ),
        (
            "[<a\\|b@c.d>](m)",
            "<a href=\"m\"><a href=\"mailto:a%7Cb@c.d\">a|b@c.d</a></a>",
            None,
        ),
        (
            "![<http://a.b/\\|>](m)",
            "<img src=\"m\" alt=\"http://a.b/|\" />",
            None,
        ),
        (
            "<http://a.b/\\|\\|>",
            "<a href=\"http://a.b/%7C%7C\">http://a.b/||</a>",
            None,
        ),
        ("<b title=\"\\|\">x</b>", "<b title=\"|\">x</b>", None),
        (
            "[<b title=\"\\|\">x</b>](m)",
            "<a href=\"m\"><b title=\"|\">x</b></a>",
            None,
        ),
        ("<!-- \\| -->", "<!-- | -->", None),
        (
            "http://a.b/c\\|d",
            "<a href=\"http://a.b/c%7Cd\">http://a.b/c|d</a>",
            None,
        ),
        (
            "http://a\\|b.c/d",
            "<a href=\"http://a%7Cb.c/d\">http://a|b.c/d</a>",
            None,
        ),
        (
            "http://a.b/(c\\|d)",
            "<a href=\"http://a.b/(c%7Cd)\">http://a.b/(c|d)</a>",
            None,
        ),
        (
            "http://a.b/c.\\|",
            "<a href=\"http://a.b/c.%7C\">http://a.b/c.|</a>",
            None,
        ),
        (
            "http://a.b/c\\|.",
            "<a href=\"http://a.b/c%7C\">http://a.b/c|</a>.",
            Some("<http://a.b/c\\|>."),
        ),
        (
            "*http://a.b/c\\|*",
            "<em><a href=\"http://a.b/c%7C\">http://a.b/c|</a></em>",
            Some("*<http://a.b/c\\|>*"),
        ),
        (
            "www.a.b/\\|c",
            "<a href=\"https://www.a.b/%7Cc\">www.a.b/|c</a>",
            None,
        ),
        // An email ends at a pipe, escaped or not, and none starts at one.
        (
            "a@b.c\\|d",
            "<a href=\"mailto:a@b.c\">a@b.c</a>|d",
            Some("<a@b.c>\\|d"),
        ),
        (
            "x\\|http://a.b",
            "x|<a href=\"http://a.b\">http://a.b</a>",
            Some("x\\|<http://a.b>"),
        ),
    ] {
        let source = format!("| h |\n| - |\n| {cell} |\n");
        let rendered = to_html_with_options(&source, &options);
        assert_eq!(rendered, row(expected), "{:?}", source);
        let document = normalized(Document::parse(source.clone(), &options.parse).unwrap());
        assert!(unchanged_by_normalize(&document), "{:?}", source);
        assert_eq!(html(&document), rendered, "{:?}", source);
        let markdown = to_markdown(&document).unwrap();
        assert_eq!(
            markdown,
            format!("| h |\n| --- |\n| {} |\n", written.unwrap_or(cell)),
            "{:?}",
            source
        );
        assert_eq!(to_html_with_options(&markdown, &options), rendered);
    }
    // Outside a table, the escape stays, and a backslash ends a literal, where GitHub links
    // through it (see `Options::gfm`).
    assert_eq!(
        to_html_with_options("<http://a.b/\\|> <b title=\"\\|\"> http://a.b/c\\|d\n", &options),
        "<p><a href=\"http://a.b/%5C%7C\">http://a.b/\\|</a> <b title=\"\\|\"> <a href=\"http://a.b/c\">http://a.b/c</a>|d</p>\n"
    );
}

#[test]
fn cell_text_that_would_read_as_an_email_through_an_escaped_pipe_stays_text() {
    use base_markdown::stream::{EventKind, Tag, Target, Text as Value};
    // In a cell, the parser reads `\|` as `|` in an autolink, so text with a `<` before a local
    // part that holds a `|` and an address would read back as an email were its `<` not escaped.
    // A local part that starts with a letter has its `<` escaped anyway, as it could start HTML,
    // but one that starts with other characters has it escaped only before an email (#477).
    let cell_of = |document: &Document<String>| {
        document
            .descendants(document.root())
            .filter(|&id| {
                matches!(
                    document.node(id).unwrap().kind,
                    EventKind::Start(Tag::TableCell)
                )
            })
            .last()
            .unwrap()
    };
    for (value, written) in [
        ("<&|@b>", "\\<&\\|@b>"),
        ("<-|@b>", "\\<-\\|@b>"),
        ("<.|.@b>", "\\<.\\|.@b>"),
        ("<9|b@c>", "\\<9\\|b@c>"),
        ("<|@b.c>", "\\<\\|@b.c>"),
    ] {
        for link in [false, true] {
            let document =
                Document::parse("| h |\n| - |\n| x |\n".to_owned(), &ParseOptions::gfm()).unwrap();
            let cell = cell_of(&document);
            let old = document.children(cell).next().unwrap();
            let mut document = edit(document);
            document.detach(old).unwrap();
            let parent = if link {
                document
                    .append_child(
                        cell,
                        EventKind::Start(Tag::Link(Target::Resource {
                            destination: Value::Literal("m"),
                            title: None,
                        })),
                    )
                    .unwrap()
            } else {
                cell
            };
            document
                .append_child(parent, EventKind::Text(Value::from(value.to_owned())))
                .unwrap();
            let expected = if link {
                format!("| h |\n| --- |\n| [{written}](m) |\n")
            } else {
                format!("| h |\n| --- |\n| {written} |\n")
            };
            // Written as the edits leave it, and normalized once in the session before the round
            // trip.
            assert_eq!(
                to_markdown(&as_built(document.view())).unwrap(),
                expected,
                "{:?}",
                value
            );
            assert!(
                matches!(
                    round_trip(
                        normalize_and_commit(document),
                        &MarkdownOptions::default(),
                        true
                    ),
                    Outcome::Pass
                ),
                "{:?}",
                value
            );
        }
    }
    // Such text parsed from escapes and character references is written so too.
    for source in [
        "| <\\|\\@c> |\n|-|\n",
        "| <\\|&amp;@b> |\n|-|\n",
        "| <&amp;\\|@c> |\n|-|\n",
    ] {
        let document = Document::parse(source.to_owned(), &ParseOptions::gfm()).unwrap();
        assert!(
            matches!(
                round_trip(document, &MarkdownOptions::default(), false),
                Outcome::Pass
            ),
            "{:?}",
            source
        );
    }
    // A reference's label is written as it is, so its `<` is not escaped, and in a cell
    // `<mailto:a\|b@c?` in one is an address whose query runs on past the `]` to a `>` after it.
    // Code that holds one is padded there, so the space after its backticks ends the address,
    // and the parser strips the padding; in a paragraph, `<mailto:a@c?` runs on so too.
    for (source, written) in [
        (
            "| h |\n| - |\n| [<mailto:a\\|b@c?] |\n\n[<mailto:a|b@c?]: /u\n",
            "| [<mailto:a\\|b@c?]` > ` |",
        ),
        (
            "[<mailto:a@c?]\n\n[<mailto:a@c?]: /u\n",
            "[<mailto:a@c?]` > `",
        ),
    ] {
        let document = Document::parse(source.to_owned(), &ParseOptions::gfm()).unwrap();
        let parent = document
            .descendants(document.root())
            .filter(|&id| {
                matches!(
                    document.node(id).unwrap().kind,
                    EventKind::Start(Tag::TableCell | Tag::Paragraph)
                )
            })
            .last()
            .unwrap();
        let mut document = edit(document);
        document
            .append_child(
                parent,
                EventKind::Code {
                    value: Value::Literal(">"),
                    language: None,
                },
            )
            .unwrap();
        // Written as the edit leaves it, and normalized once in the session before the round
        // trip.
        let markdown = to_markdown(&as_built(document.view())).unwrap();
        assert!(
            markdown.lines().any(|line| line == written),
            "{:?}",
            markdown
        );
        assert!(
            matches!(
                round_trip(
                    normalize_and_commit(document),
                    &MarkdownOptions::default(),
                    true
                ),
                Outcome::Pass
            ),
            "{:?}",
            markdown
        );
    }
    // A parsed document whose source is that spelling is written so too.
    let document = Document::parse(
        "| h |\n| - |\n| [<mailto:a\\|b@c?]` > ` |\n\n[<mailto:a|b@c?]: /u\n".to_owned(),
        &ParseOptions::gfm(),
    )
    .unwrap();
    assert!(matches!(
        round_trip(document, &MarkdownOptions::default(), false),
        Outcome::Pass
    ));
}

#[test]
fn cells_hold_no_code_with_a_pipe_after_an_odd_number_of_backslashes() {
    use base_markdown::stream::{EventKind, Tag, Text as Value};
    // Code is written in a cell with a backslash before each pipe, which the parser takes out of
    // code there, so a pipe after an odd number of backslashes, which reads back as an escaped
    // pipe or ends the cell, has no spelling there (#477). The rule looks at ancestors, so the
    // edit is made, and the writer refuses it (contract 1.2).
    let source = "| h |\n| - |\n| a |\n";
    let document = Document::parse(source.to_owned(), &ParseOptions::gfm()).unwrap();
    let cell = document
        .descendants(document.root())
        .filter(|&id| {
            matches!(
                document.node(id).unwrap().kind,
                EventKind::Start(Tag::TableCell)
            )
        })
        .last()
        .unwrap();
    let code = |value: &'static str| EventKind::Code {
        value: Value::Literal(value),
        language: None,
    };
    for value in ["a\\|b", "a\\\\\\|b"] {
        let mut edited = edit(document.clone());
        edited.append_child(cell, code(value)).unwrap();
        support::round_trip::assert_refused_and_rendered(&as_built(edited.view()));
    }
    for (value, written) in [("a|b", "`a\\|b`"), ("a\\\\|b", "`a\\\\\\|b`")] {
        let mut edited = edit(document.clone());
        edited.append_child(cell, code(value)).unwrap();
        let markdown = to_markdown(&as_built(edited.view())).unwrap();
        assert_eq!(markdown, format!("| h |\n| --- |\n| a{written} |\n"));
        let read = Document::parse(markdown.clone(), &ParseOptions::gfm()).unwrap();
        assert!(
            read.descendants(read.root()).any(|id| matches!(
                &read.node(id).unwrap().kind,
                EventKind::Code { value: read_value, .. }
                    if read_value.resolve(read.source()).ok() == Some(value)
            )),
            "{:?}",
            markdown
        );
    }
}

#[test]
fn cell_shortcuts_whose_label_holds_an_escaped_pipe_are_refused() {
    use base_markdown::stream::{EventKind, Reference, Tag, Target, Text as Value};
    // A cell's `\|` is a pipe in a label, so a shortcut reference whose label holds `\|`, which
    // only an edit gives, has no text that is its label in a cell: `a\\\|b` reads `a\\|b`, and
    // `a\\|b` ends the cell. The writer refuses it (#209).
    let document = Document::parse(
        "| h |\n| - |\n| [a] |\n\n[a]: /u\n[a\\|b]: /v\n",
        &ParseOptions::gfm(),
    )
    .unwrap();
    let link = document
        .descendants(document.root())
        .find(|&id| {
            matches!(
                document.node(id).unwrap().kind,
                EventKind::Start(Tag::Link(_))
            )
        })
        .unwrap();
    let text = document.children(link).next().unwrap();
    let mut document = edit(document);
    document
        .set_kind(
            link,
            EventKind::Start(Tag::Link(Target::Reference(Box::new(Reference {
                kind: base_markdown::ReferenceKind::Shortcut,
                label: Value::Literal("a\\|b"),
            })))),
        )
        .unwrap();
    document
        .set_kind(text, EventKind::Text(Value::Literal("a\\|b")))
        .unwrap();
    let document = document.commit();
    let error = to_markdown(&document).unwrap_err();
    assert_eq!(error.rule_id, "unwritable-node");
    assert!(support::round_trip::refuses_reference_text(
        &document, &error
    ));
}

#[test]
fn delimiter_rows_take_line_tabulations_and_form_feeds_as_space() {
    // As in cmark-gfm, whose `table_marker` takes `[ \t\v\f]` around a delimiter cell's hyphens
    // and colons, as the GFM spec's whitespace does, a line tabulation or form feed there is space,
    // and a row of hyphens with one is no setext underline (#403). The HTML is cmark-gfm's, but for
    // line endings at its end, and for the alignment beside such a character, a listed difference.
    let head = |align: &str| {
        format!("<table>\n<thead>\n<tr>\n<th{align}>a</th>\n</tr>\n</thead>\n</table>")
    };
    let head_cell =
        |cell: &str| format!("<table>\n<thead>\n<tr>\n<th>{cell}</th>\n</tr>\n</thead>\n</table>");
    for (source, expected) in [
        ("a\n\u{c}-", head("")),
        ("a\n-\u{c}", head("")),
        ("a\n\u{b}---", head("")),
        ("a\n|\u{c}-", head("")),
        ("a\n \u{c}\u{c}-", head("")),
        ("> a\n> \u{c}-", format!("<blockquote>\n{}\n</blockquote>", head(""))),
        ("a\n:-\u{c}", head(" align=\"left\"")),
        // A colon beside the form feed, which cmark-gfm aligns none before the colon that starts a
        // row without a leading pipe and after a closing colon, a listed difference.
        ("a\n\u{c}:-", head(" align=\"left\"")),
        ("a\n\u{c}:-|", head(" align=\"left\"")),
        ("a\n\u{b}:-", head(" align=\"left\"")),
        ("a\n-:\u{c}", head(" align=\"right\"")),
        ("a\n|-:\u{c}", head(" align=\"right\"")),
        // With a colon on each side, cmark-gfm aligns to the other side.
        ("a\n:-:\u{c}", head(" align=\"center\"")),
        ("a\n|:-:\u{c}|", head(" align=\"center\"")),
        ("a\n\u{c}:-:", head(" align=\"center\"")),
        // Which it aligns after a pipe, which takes the form feed, and after an opening colon, as
        // here.
        ("a\n|\u{c}:-|", head(" align=\"left\"")),
        ("a\n|\u{c}-:|", head(" align=\"right\"")),
        ("a\n|:-\u{c}", head(" align=\"left\"")),
        ("a\n\u{c}|-", String::from("<p>a\n\u{c}|-</p>")),
        // A pipe takes the line tabulations and form feeds after it, so a row of a pipe and them
        // alone is a lone pipe, which no head is and which ends a table, but one before a pipe is
        // a cell's content.
        ("|\u{c}\n|-|", String::from("<p>|\u{c}\n|-|</p>")),
        (
            "a\n-|\n|\u{b}\u{c}\nb",
            format!("{}\n<p>|\u{b}\u{c}\nb</p>", head("")),
        ),
        // A line tabulation that starts a row's first cell, which no reference spells, is written
        // with no pipe before it, and a head row shaped like a delimiter row then escapes the
        // character after it, as does a line of a paragraph.
        (
            "\u{b}|\n-:",
            String::from("<table>\n<thead>\n<tr>\n<th align=\"right\">\u{b}</th>\n</tr>\n</thead>\n</table>"),
        ),
        ("\u{b}-\n-\u{b}", head_cell("\u{b}-")),
        ("a\u{c}\n\t\u{b}-", String::from("<p>a\u{c}\n\u{b}-</p>")),
        (
            "\u{c}|\n-|",
            String::from("<table>\n<thead>\n<tr>\n<th>\u{c}</th>\n</tr>\n</thead>\n</table>"),
        ),
        ("a\n-", String::from("<h2>a</h2>")),
        (
            "a|b\n-\u{b}|\u{c}-\nc\u{c}|d",
            String::from("<table>\n<thead>\n<tr>\n<th>a</th>\n<th>b</th>\n</tr>\n</thead>\n<tbody>\n<tr>\n<td>c\u{c}</td>\n<td>d</td>\n</tr>\n</tbody>\n</table>"),
        ),
    ] {
        let html = to_html_with_options(source, &Options::gfm());
        assert_eq!(html.trim_end(), expected, "{source:?}");
        let document = Document::parse(source, &ParseOptions::gfm()).unwrap();
        let markdown = to_markdown(&document).unwrap();
        assert_eq!(
            to_html_with_options(&markdown, &Options::gfm()).trim_end(),
            expected,
            "{source:?} reads back from {markdown:?}"
        );
    }
}

#[test]
fn a_cell_that_starts_with_a_line_tabulation_after_another_has_no_spelling() {
    // A pipe takes the line tabulation after it, and no reference spells one, so such a cell,
    // which only an edit gives, is refused (#403).
    let document = Document::parse("a|b\n-|-\n", &ParseOptions::gfm()).unwrap();
    let cell = document
        .descendants(document.root())
        .filter(|&id| {
            matches!(
                document.node(id).unwrap().kind,
                base_markdown::stream::EventKind::Text(_)
            )
        })
        .nth(1)
        .unwrap();
    let mut document = edit(document);
    document.set_text(cell, "\u{b}b").unwrap();
    let error = to_markdown(&as_built(document.view())).unwrap_err();
    assert_eq!(error.rule_id, "unwritable-node");
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn escaped_pipes_in_cells_after_many_autolink_starts_are_linear() {
    // Each `<` in a cell is read with the backslash of each `\|` after it taken out as far as an
    // autolink could run, not to the end of the cell (#477). A search of the rest of the cell for
    // `\|` is fast, so only a long run of `<` shows it.
    for (unit, size) in [
        ("<", 1 << 14),
        ("<a\\|", 1 << 11),
        ("<a:\\|", 1 << 11),
        ("http://a\\|", 1 << 11),
        ("www.a\\|<b c=\"\\|\">", 1 << 11),
    ] {
        assert_linear(unit, size, |size| {
            let source = format!("| h |\n| - |\n| {} \\| |\n", unit.repeat(size));
            timed(|| {
                let document = Document::parse(source.as_str(), &ParseOptions::gfm()).unwrap();
                to_markdown(&document).unwrap();
            })
        });
    }
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn delimiter_rows_with_form_feeds_are_linear() {
    for unit in ["a\n\u{c}-\n\n", "a|b\n|\u{b}:-\u{c}|-\u{c}|\n\u{c}|\n\n"] {
        assert_linear(unit, 1 << 9, |size| {
            let source = unit.repeat(size);
            timed(|| {
                let document = Document::parse(source.as_str(), &ParseOptions::gfm()).unwrap();
                to_markdown(&document).unwrap();
            })
        });
    }
}
