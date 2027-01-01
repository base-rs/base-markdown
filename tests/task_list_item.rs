// Released under the MIT License.
// Copyright, 2022, by Bernhard Berger.
// Copyright, 2022-2024, by Titus Wormer.
// Copyright, 2023, by cel.
// Copyright, 2026-2027, by Samuel Williams.

mod support;

use base_markdown::markdown::to_markdown;
use base_markdown::stream::{self, EventKind, Tag};
use base_markdown::{
    message, to_html, to_html_with_options, CompileOptions, Document, MarkdownOptions, NodeId,
    Options, ParseOptions,
};
use pretty_assertions::assert_eq;
use support::corpus::Random;
use support::fixture::parse_fixture;
use support::fixture::Position;
use support::fixture::ReplaceChildren;
use support::fixture::{Emphasis, List, ListItem, Node, Paragraph, Root, Text};
use support::linear::{assert_linear, timed};
use support::session::Read;
use support::{normalized, unchanged_by_normalize};

#[test]
fn task_list_item() -> Result<(), message::Message> {
    assert_eq!(
        to_html_with_options("* [x] y.", &Options::commonmark()),
        "<ul>\n<li>[x] y.</li>\n</ul>",
        "should ignore task list item checks in CommonMark"
    );

    assert_eq!(
        to_html("* [x] y."),
        "<ul>\n<li><input type=\"checkbox\" disabled=\"\" checked=\"\" /> y.</li>\n</ul>",
        "should support task list item checks by default"
    );

    assert_eq!(
        to_html_with_options("* [x] y.", &Options::gfm()),
        "<ul>\n<li><input type=\"checkbox\" disabled=\"\" checked=\"\" /> y.</li>\n</ul>",
        "should support task list item checks"
    );

    assert_eq!(
        to_html_with_options("* [ ] z.", &Options::gfm()),
        "<ul>\n<li><input type=\"checkbox\" disabled=\"\" /> z.</li>\n</ul>",
        "should support unchecked task list item checks"
    );

    assert_eq!(
        to_html_with_options(
            "* [x] y.",
            &Options {
                parse: ParseOptions::gfm(),
                compile: CompileOptions {
                    task_list_item_checkable: true,
                    ..CompileOptions::gfm()
                }
            }
        ),
        "<ul>\n<li><input type=\"checkbox\" checked=\"\" /> y.</li>\n</ul>",
        "should support option for enabled (checkable) task list item checks"
    );

    assert_eq!(
        to_html_with_options("*\n    [x]", &Options::gfm()),
        "<ul>\n<li><input type=\"checkbox\" disabled=\"\" checked=\"\" /> </li>\n</ul>",
        "should support a marker that starts the item's first block, after a blank first line, and ends its paragraph, an empty task, where GitHub reads text, a listed difference (#199)"
    );

    assert_eq!(
        to_html_with_options("*\n[x]", &Options::gfm()),
        "<ul>\n<li></li>\n</ul>\n<p>[x]</p>",
        "should not support laziness (2)"
    );

    assert_eq!(
        to_html_with_options(
            &r###"
* [ ] foo
* [x] bar

- [x] foo
  - [ ] bar
  - [x] baz
- [ ] bim

+ [ ] Unchecked?

* [x] Checked?

+ [y] What is this even?

- [n]: #
  [ ] After a definition

+ [ ] In a setext heading
  =======================

* In the…

  [ ] Second paragraph

- [	] With a tab

+ [X] With an upper case `x`

* [
] In a lazy line

- [  ] With two spaces

+  [x] Two spaces indent

*   [x] Three spaces indent

-    [x] Four spaces indent

+     [x] Five spaces indent

[ ] here?

* > [ ] here?

- [ ]No space?

Empty?

+ [ ]

Space after:

+ [ ]␠

* [ ]␠Text.

Tab after:

+ [ ]␉

* [ ]␉Text.

EOL after:

+ [ ]

* [ ]
  Text.

-
  [ ] after blank?

+ # [ ] ATX Heading

> * [x] In a list in a block quote
"###
            .replace('␠', " ")
            .replace('␉', "\t"),
            &Options::gfm()
        ),
        r#"<ul>
<li><input type="checkbox" disabled="" /> foo</li>
<li><input type="checkbox" disabled="" checked="" /> bar</li>
</ul>
<ul>
<li><input type="checkbox" disabled="" checked="" /> foo
<ul>
<li><input type="checkbox" disabled="" /> bar</li>
<li><input type="checkbox" disabled="" checked="" /> baz</li>
</ul>
</li>
<li><input type="checkbox" disabled="" /> bim</li>
</ul>
<ul>
<li><input type="checkbox" disabled="" /> Unchecked?</li>
</ul>
<ul>
<li><input type="checkbox" disabled="" checked="" /> Checked?</li>
</ul>
<ul>
<li>[y] What is this even?</li>
</ul>
<ul>
<li>[ ] After a definition</li>
</ul>
<ul>
<li>
<h1>[ ] In a setext heading</h1>
</li>
</ul>
<ul>
<li>
<p>In the…</p>
<p>[ ] Second paragraph</p>
</li>
</ul>
<ul>
<li>[	] With a tab</li>
</ul>
<ul>
<li><input type="checkbox" disabled="" checked="" /> With an upper case <code>x</code></li>
</ul>
<ul>
<li>[
] In a lazy line</li>
</ul>
<ul>
<li>[  ] With two spaces</li>
</ul>
<ul>
<li><input type="checkbox" disabled="" checked="" /> Two spaces indent</li>
</ul>
<ul>
<li><input type="checkbox" disabled="" checked="" /> Three spaces indent</li>
</ul>
<ul>
<li><input type="checkbox" disabled="" checked="" /> Four spaces indent</li>
</ul>
<ul>
<li>
<pre><code>[x] Five spaces indent
</code></pre>
</li>
</ul>
<p>[ ] here?</p>
<ul>
<li>
<blockquote>
<p>[ ] here?</p>
</blockquote>
</li>
</ul>
<ul>
<li>[ ]No space?</li>
</ul>
<p>Empty?</p>
<ul>
<li><input type="checkbox" disabled="" /> </li>
</ul>
<p>Space after:</p>
<ul>
<li><input type="checkbox" disabled="" /> </li>
</ul>
<ul>
<li><input type="checkbox" disabled="" /> Text.</li>
</ul>
<p>Tab after:</p>
<ul>
<li><input type="checkbox" disabled="" /> </li>
</ul>
<ul>
<li><input type="checkbox" disabled="" /> Text.</li>
</ul>
<p>EOL after:</p>
<ul>
<li><input type="checkbox" disabled="" /> </li>
</ul>
<ul>
<li><input type="checkbox" disabled="" />
Text.</li>
</ul>
<ul>
<li><input type="checkbox" disabled="" /> after blank?</li>
</ul>
<ul>
<li>
<h1>[ ] ATX Heading</h1>
</li>
</ul>
<blockquote>
<ul>
<li><input type="checkbox" disabled="" checked="" /> In a list in a block quote</li>
</ul>
</blockquote>
"#,
        // A marker that ends its paragraph is an empty task, after a space or tab, which the
        // paragraph's trimming removes, as on GitHub, and alone, where GitHub reads text, a listed
        // difference (#199).
        "should handle things like GitHub"
    );

    assert_eq!(
        parse_fixture("* [x] a\n* [ ] b\n* c", &ParseOptions::gfm())?,
        Node::Root(Root {
            children: vec![Node::List(List {
                ordered: false,
                spread: false,
                start: None,
                children: vec![
                    Node::ListItem(ListItem {
                        checked: Some(true),
                        spread: false,
                        children: vec![Node::Paragraph(Paragraph {
                            children: vec![Node::Text(Text {
                                value: "a".into(),
                                position: Some(Position::new(1, 7, 6, 1, 8, 7))
                            }),],
                            position: Some(Position::new(1, 7, 6, 1, 8, 7))
                        })],
                        position: Some(Position::new(1, 1, 0, 1, 8, 7))
                    }),
                    Node::ListItem(ListItem {
                        checked: Some(false),
                        spread: false,
                        children: vec![Node::Paragraph(Paragraph {
                            children: vec![Node::Text(Text {
                                value: "b".into(),
                                position: Some(Position::new(2, 7, 14, 2, 8, 15))
                            }),],
                            position: Some(Position::new(2, 7, 14, 2, 8, 15))
                        })],
                        position: Some(Position::new(2, 1, 8, 2, 8, 15))
                    }),
                    Node::ListItem(ListItem {
                        checked: None,
                        spread: false,
                        children: vec![Node::Paragraph(Paragraph {
                            children: vec![Node::Text(Text {
                                value: "c".into(),
                                position: Some(Position::new(3, 3, 18, 3, 4, 19))
                            }),],
                            position: Some(Position::new(3, 3, 18, 3, 4, 19))
                        })],
                        position: Some(Position::new(3, 1, 16, 3, 4, 19))
                    }),
                ],
                position: Some(Position::new(1, 1, 0, 3, 4, 19))
            })],
            position: Some(Position::new(1, 1, 0, 3, 4, 19))
        }),
        "should support task list items as `checked` fields on `ListItem`s in mdast"
    );

    assert_eq!(
        parse_fixture(
            "* [x]\r\n  a\n* [ ]   b\n* [x]\t \r*c*",
            &ParseOptions::gfm()
        )?,
        Node::Root(Root {
            children: vec![Node::List(List {
                ordered: false,
                spread: false,
                start: None,
                children: vec![
                    Node::ListItem(ListItem {
                        checked: Some(true),
                        spread: false,
                        children: vec![Node::Paragraph(Paragraph {
                            children: vec![Node::Text(Text {
                                value: "a".into(),
                                position: Some(Position::new(2, 1, 7, 2, 4, 10))
                            }),],
                            position: Some(Position::new(2, 1, 7, 2, 4, 10))
                        })],
                        position: Some(Position::new(1, 1, 0, 2, 4, 10))
                    }),
                    Node::ListItem(ListItem {
                        checked: Some(false),
                        spread: false,
                        children: vec![Node::Paragraph(Paragraph {
                            children: vec![Node::Text(Text {
                                value: "b".into(),
                                position: Some(Position::new(3, 9, 19, 3, 10, 20))
                            }),],
                            position: Some(Position::new(3, 9, 19, 3, 10, 20))
                        })],
                        position: Some(Position::new(3, 1, 11, 3, 10, 20))
                    }),
                    Node::ListItem(ListItem {
                        checked: Some(true),
                        spread: false,
                        children: vec![Node::Paragraph(Paragraph {
                            children: vec![Node::Emphasis(Emphasis {
                                children: vec![Node::Text(Text {
                                    value: "c".into(),
                                    position: Some(Position::new(5, 2, 30, 5, 3, 31))
                                }),],
                                position: Some(Position::new(5, 1, 29, 5, 4, 32))
                            })],
                            position: Some(Position::new(5, 1, 29, 5, 4, 32))
                        })],
                        position: Some(Position::new(4, 1, 21, 5, 4, 32))
                    }),
                ],
                position: Some(Position::new(1, 1, 0, 5, 4, 32))
            })],
            position: Some(Position::new(1, 1, 0, 5, 4, 32))
        }),
        "should handle lots of whitespace after checkbox, and non-text"
    );

    Ok(())
}

#[test]
fn tasks_preserve_markers_and_whitespace_across_options() {
    use base_markdown::{stream::EventKind, EventParser};
    let options = Options::gfm();
    let mut configured = Options::gfm();
    configured.parse.frontmatter = true;
    for source in [
        "- [x] checked\n- [X] upper\n- [ ] unchecked",
        "- [x]   three spaces\n- [x] \t mixed spaces",
        "- [x] **bold** and [link](https://example.com)",
        "- [x] ~~old~~ www.example.com",
        "- [x]\n  next line\n- [\t] tab\n- [\n] multiline",
        "- [x]\n- [x]   \n- [y] literal\n- [x]no space",
        "- [x] first\n\n  [x] second paragraph",
        "- [a]: /a\n  [x] after definition",
        "- - [x] nested\n\n> - [ ] quote",
    ] {
        assert_eq!(
            to_html_with_options(source, &options),
            to_html_with_options(source, &configured),
            "{source:?}"
        );
        let markers = |parse: &ParseOptions| {
            EventParser::new(source, parse)
                .filter_map(|event| {
                    let event = event.unwrap();
                    matches!(
                        event.kind,
                        EventKind::Start(base_markdown::stream::Tag::Item { .. })
                    )
                    .then_some(event)
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(
            markers(&options.parse),
            markers(&configured.parse),
            "{source:?}"
        );
    }
}

#[test]
fn task_markers_hold_a_space_or_x_only() {
    // As in cmark-gfm, whose scanner takes `[ ]` or `[x]`, in either case, so a tab or line
    // ending in the brackets is text. The HTML is cmark-gfm's, but for its final line ending.
    for (source, expected) in [
        ("- [\t] a", "<ul>\n<li>[\t] a</li>\n</ul>"),
        ("- [\n] a", "<ul>\n<li>[\n] a</li>\n</ul>"),
        ("- [\r\n] a", "<ul>\n<li>[\n] a</li>\n</ul>"),
        ("- [\t]\ta\n- [X] b", "<ul>\n<li>[\t]\ta</li>\n<li><input type=\"checkbox\" disabled=\"\" checked=\"\" /> b</li>\n</ul>"),
    ] {
        let html = to_html_with_options(source, &Options::gfm());
        assert_eq!(html, expected, "{source:?}");
        let document = Document::parse(source, &ParseOptions::gfm()).unwrap();
        let markdown = to_markdown(&document).unwrap();
        assert_eq!(
            to_html_with_options(&markdown, &Options::gfm()).trim_end(),
            html,
            "{source:?} reads back from {markdown:?}"
        );
    }
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn reading_task_markers_is_linear() {
    // Each item's marker is read in constant time, whether or not it is one.
    for unit in ["- [ ] a\n", "- [\t] a\n", "- [\n] a\n", "> - [x]\ta\n"] {
        assert_linear(unit, 1 << 9, |size| {
            let source = unit.repeat(size);
            timed(|| {
                let document = Document::parse(source.as_str(), &ParseOptions::gfm()).unwrap();
                to_markdown(&document).unwrap();
            })
        });
    }
}

#[test]
fn task_markers_follow_whitespace_and_start_the_first_block() {
    // As the GFM spec and cmark-gfm read them, a line tabulation or form feed after the marker is
    // whitespace, and the marker starts the item's first block, so one after a definition is text
    // (#403). The HTML is cmark-gfm's, but for line endings at its end, and the looseness of a
    // list with a definition after a blank line, a listed difference.
    for (source, expected) in [
        (
            "- [ ]\u{b}a",
            "<ul>\n<li><input type=\"checkbox\" disabled=\"\" /> \u{b}a</li>\n</ul>",
        ),
        (
            "- [x]\u{c}a",
            "<ul>\n<li><input type=\"checkbox\" disabled=\"\" checked=\"\" /> \u{c}a</li>\n</ul>",
        ),
        ("- [n]: #\n  [ ] a", "<ul>\n<li>[ ] a</li>\n</ul>"),
        (
            "- [n]: #\n  [x] a\n- [ ] b",
            "<ul>\n<li>[x] a</li>\n<li><input type=\"checkbox\" disabled=\"\" /> b</li>\n</ul>",
        ),
        (
            "- [n]: #\n\n  [ ] a",
            "<ul>\n<li>\n<p>[ ] a</p>\n</li>\n</ul>",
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
#[cfg_attr(not(linear_time), ignore = "timing")]
fn task_markers_after_definitions_are_linear() {
    for unit in ["- [r]: /u\n  [ ] a\n", "- [ ]\u{b}a\n", "- [x]\u{c}\n"] {
        assert_linear(unit, 1 << 9, |size| {
            let source = unit.repeat(size) + "\n[r]: /v\n";
            timed(|| {
                let document = Document::parse(source.as_str(), &ParseOptions::gfm()).unwrap();
                to_markdown(&document).unwrap();
            })
        });
    }
}

#[test]
fn a_checkbox_renders_with_one_space_after_it() {
    // The whitespace after the marker is its syntax, not text, so the renderer writes one space
    // after the checkbox whatever the source had, as cmark-gfm does, but before text that starts
    // with a line ending, which follows the checkbox directly.
    let checkbox = "<input type=\"checkbox\" disabled=\"\" />";
    for (source, after) in [
        ("- [ ] a", " a"),
        ("- [ ]\ta", " a"),
        // A line tabulation or form feed stays text after the space, as in cmark-gfm.
        ("- [ ]\u{c}a", " \u{c}a"),
        ("- [ ]\u{b}a", " \u{b}a"),
        ("- [ ] \u{b}a", " \u{b}a"),
        // All the spaces and tabs after the marker are its syntax, as in cmark-gfm.
        ("- [ ]   a", " a"),
        ("- [ ] \t a", " a"),
        ("- [ ]\n  a", "\na"),
        ("- [ ] \n  a", "\na"),
        ("- [ ] \\\n  a", " <br />\na"),
        // The spaces before a line ending right after the marker are its syntax too, so they make
        // no hard break, as in cmark-gfm, which writes a space where the line ending is.
        ("- [ ]  \n  a", "\na"),
        ("- [ ]   \n  a", "\na"),
        ("- [ ] *a*", " <em>a</em>"),
    ] {
        assert_eq!(
            to_html_with_options(source, &Options::gfm()),
            format!("<ul>\n<li>{checkbox}{after}</li>\n</ul>"),
            "{source:?}"
        );
    }
}

#[test]
fn a_marker_that_ends_the_paragraph_is_an_empty_task() {
    // A marker counts before whitespace or the end of the paragraph, so `- [ ]` is an empty task,
    // as `- [ ] ` is, which the paragraph's trimming makes the same (#199). The HTML is cmark-gfm's
    // for each source with a space after the marker, where GitHub, which looks for the space, reads
    // the bare marker as text, a listed difference; every other source gives cmark-gfm's HTML as
    // it is. A marker before anything else, a link or a definition stays what it was.
    let unchecked = "<input type=\"checkbox\" disabled=\"\" />";
    let checked = "<input type=\"checkbox\" disabled=\"\" checked=\"\" />";
    let list = |item: &str| format!("<ul>\n<li>{item}</li>\n</ul>");
    for (source, gfm, commonmark) in [
        ("- [ ]", list(&format!("{unchecked} ")), list("[ ]")),
        ("- [x]", list(&format!("{checked} ")), list("[x]")),
        ("- [X]\n", list(&format!("{checked} ")), list("[X]")),
        (
            "- [ ] content",
            list(&format!("{unchecked} content")),
            list("[ ] content"),
        ),
        ("- [ ]x", list("[ ]x"), list("[ ]x")),
        (
            "- [x](u)",
            list("<a href=\"u\">x</a>"),
            list("<a href=\"u\">x</a>"),
        ),
        (
            "- [X](https://x.com)",
            list("<a href=\"https://x.com\">X</a>"),
            list("<a href=\"https://x.com\">X</a>"),
        ),
        (
            "- [x][r]\n\n[r]: /r",
            list("<a href=\"/r\">x</a>"),
            list("<a href=\"/r\">x</a>"),
        ),
        (
            "- [ ](/u)",
            list("<a href=\"/u\"> </a>"),
            list("<a href=\"/u\"> </a>"),
        ),
        ("- [x]: /u", list(""), list("")),
        // The block level wins over a definition that the marker's brackets would refer to.
        (
            "- [x]\n\n[x]: /d",
            list(&format!("{checked} ")),
            list("<a href=\"/d\">x</a>"),
        ),
        (
            "- [ ]\n- [x] b\n- [X]",
            format!(
                "<ul>\n<li>{unchecked} </li>\n<li>{checked} b</li>\n<li>{checked} </li>\n</ul>"
            ),
            String::from("<ul>\n<li>[ ]</li>\n<li>[x] b</li>\n<li>[X]</li>\n</ul>"),
        ),
        (
            "> 1. [ ]",
            format!("<blockquote>\n<ol>\n<li>{unchecked} </li>\n</ol>\n</blockquote>"),
            String::from("<blockquote>\n<ol>\n<li>[ ]</li>\n</ol>\n</blockquote>"),
        ),
        (
            "- [ ]\n  - a",
            list(&format!("{unchecked} \n<ul>\n<li>a</li>\n</ul>\n")),
            list("[ ]\n<ul>\n<li>a</li>\n</ul>\n"),
        ),
    ] {
        for (options, parse, expected) in [
            (Options::gfm(), ParseOptions::gfm(), &gfm),
            (Options::default(), ParseOptions::default(), &gfm),
            (
                Options::commonmark(),
                ParseOptions::commonmark(),
                &commonmark,
            ),
        ] {
            assert_eq!(
                to_html_with_options(source, &options).trim_end(),
                expected,
                "{source:?}"
            );
            // Written, normalized or not, it reads back the same.
            let mut document = Document::parse(source, &parse).unwrap();
            for _ in 0..2 {
                let markdown = to_markdown(&document).unwrap();
                assert_eq!(
                    to_html_with_options(&markdown, &options).trim_end(),
                    expected,
                    "{source:?} reads back from {markdown:?}"
                );
                document = normalized(document);
            }
        }
    }
    // An empty task is written as its checkbox alone.
    for (source, written) in [
        ("- [ ]", "- [ ]\n"),
        ("* [X] ", "- [x]\n"),
        ("- [x]\n\n[x]: /d", "- [x]\n\n[x]: /d\n"),
        ("- [ ]\n\n  b", "- [ ]\n\n  b\n"),
    ] {
        let document = Document::parse(source, &ParseOptions::gfm()).unwrap();
        assert!(unchanged_by_normalize(&document), "{:?}", source);
        let document = normalized(document);
        assert_eq!(to_markdown(&document).unwrap(), written, "{source:?}");
    }
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn empty_tasks_are_linear() {
    for unit in ["- [ ]\n", "- [x]\n\n", "> - [ ]\n>\n", "- [ ]\n  - [x]\n"] {
        assert_linear(unit, 1 << 9, |size| {
            let source = unit.repeat(size);
            timed(|| {
                let document = support::session::normalized_once(
                    Document::parse(source.as_str(), &ParseOptions::gfm()).unwrap(),
                );
                to_markdown(&document).unwrap();
                to_html_with_options(&source, &Options::gfm());
            })
        });
    }
}

#[test]
fn a_checkbox_renders_in_its_paragraph_in_a_loose_list() {
    // The checkbox renders at the start of the first paragraph, where the Markdown writes it, in
    // a loose list too, where cmark-gfm renders it before the `<p>`, a listed difference.
    let checkbox = "<input type=\"checkbox\" disabled=\"\" />";
    for (source, expected) in [
        (
            "- [ ] a\n\n- b",
            format!("<ul>\n<li>\n<p>{checkbox} a</p>\n</li>\n<li>\n<p>b</p>\n</li>\n</ul>"),
        ),
        (
            "- [ ] \n\n- b",
            format!("<ul>\n<li>\n<p>{checkbox} </p>\n</li>\n<li>\n<p>b</p>\n</li>\n</ul>"),
        ),
        (
            "- [ ]\n\n  b",
            format!("<ul>\n<li>\n<p>{checkbox} </p>\n<p>b</p>\n</li>\n</ul>"),
        ),
    ] {
        assert_eq!(
            to_html_with_options(source, &Options::gfm()).trim_end(),
            expected,
            "{source:?}"
        );
    }
}

#[test]
fn task_markers_that_github_reads_otherwise() {
    // Listed differences from GitHub: a marker after a line tabulation or form feed, which is
    // text before it, and a marker on the first line of a table's head or a definition, or before
    // a line that GitHub starts the item's first block on, as it reads the marker's line as blank.
    let checkbox = "<input type=\"checkbox\" disabled=\"\" />";
    for (source, expected) in [
        ("- \u{c}[ ] a", String::from("<ul>\n<li>\u{c}[ ] a</li>\n</ul>")),
        (
            "- [ ] a|b\n  -|-",
            String::from(
                "<ul>\n<li>\n<table>\n<thead>\n<tr>\n<th>[ ] a</th>\n<th>b</th>\n</tr>\n</thead>\n</table>\n</li>\n</ul>",
            ),
        ),
        (
            "- [ ] |a|\n  |-|",
            format!("<ul>\n<li>{checkbox} |a|\n|-|</li>\n</ul>"),
        ),
        ("- [ ] [d]: /d", format!("<ul>\n<li>{checkbox} [d]: /d</li>\n</ul>")),
        (
            "- [ ] \n  [x]: /u",
            format!("<ul>\n<li>{checkbox}\n[x]: /u</li>\n</ul>"),
        ),
        ("- [ ] \n  ===", String::from("<ul>\n<li>\n<h1>[ ]</h1>\n</li>\n</ul>")),
    ] {
        assert_eq!(
            to_html_with_options(source, &Options::gfm()).trim_end(),
            expected,
            "{source:?}"
        );
    }
}

/// `- [ ]`, or `- [x]`, with a paragraph of each of `paragraphs`, parsed as phrasing, after its
/// empty task paragraph, which only an edit or the removal of a copy between them gives in a tight
/// item. The edits are a session's, whose commit normalizes the tree, as each caller does.
fn empty_task_then(paragraphs: &[&str], checked: bool) -> Document<String> {
    let source = if checked { "- [x]\n" } else { "- [ ]\n" };
    let document = Document::parse(source.to_owned(), &ParseOptions::gfm()).unwrap();
    document.edit(MarkdownOptions::default(), |mut document| {
        let item = document
            .descendants(document.root_id())
            .find(|&id| {
                matches!(
                    document.node(id).unwrap().kind(),
                    EventKind::Start(Tag::Item { .. })
                )
            })
            .unwrap();
        for phrasing in paragraphs {
            let paragraph = document
                .append_child(item, EventKind::Start(Tag::Paragraph))
                .unwrap();
            document.replace_children(paragraph, phrasing).unwrap();
        }
        document.commit()
    })
}

/// An empty task and a paragraph after it stay two blocks, and the blank line that keeps them apart
/// makes the list loose; joining them panicked before (#448).
#[test]
fn an_empty_task_keeps_the_paragraph_after_it_apart() {
    for (paragraphs, checked, written) in [
        (&["a"][..], false, "- [ ]\n\n  a\n"),
        (&["a"][..], true, "- [x]\n\n  a\n"),
        (&["*a* b"][..], false, "- [ ]\n\n  *a* b\n"),
        (&["a", "b"][..], false, "- [ ]\n\n  a\n\n  b\n"),
        (&["[ ] a"][..], false, "- [ ]\n\n  \\[ ] a\n"),
    ] {
        let document = normalized(empty_task_then(paragraphs, checked));
        assert!(unchanged_by_normalize(&document), "{:?}", paragraphs);
        assert_eq!(to_markdown(&document).unwrap(), written, "{paragraphs:?}");
        assert!(
            matches!(
                support::round_trip::round_trip(document, &MarkdownOptions::default(), false),
                support::round_trip::Outcome::Pass
            ),
            "{:?} reads back as itself",
            paragraphs
        );
    }
}

/// Task-heavy sources: checkboxes alone and before text, in items, nested, quoted and after
/// definitions, with definitions and footnote definitions and their copies, and continuation lines.
const TASK_PIECES: &[&str] = &[
    "- [ ]",
    "- [x]",
    "* [X] a",
    "1. [ ] b",
    "- [ ] ",
    "  - [ ]",
    "  [^m]:",
    "[^m]:",
    "[x]: /d",
    "  [x]: /d",
    "  a",
    "a",
    "b *c*",
    "\n",
    "\n",
    "\n",
    "\n\n",
    "> ",
    "  ",
    "    ",
    "\t",
    "- ",
    "[ ]",
    "[x]",
    "\\",
    "  \n",
    "- [ ] a",
    "  [ ]",
    "[^m]",
    "[x]",
];

/// Blocks and phrasing an edit appends.
fn task_leaf(random: &mut Random) -> EventKind<'static> {
    match random.below(9) {
        0 => EventKind::Start(Tag::Paragraph),
        1 => EventKind::Text(stream::Text::Literal("a")),
        2 => EventKind::Text(stream::Text::Literal(" ")),
        3 => EventKind::Text(stream::Text::Literal("\n")),
        4 => EventKind::HardBreak,
        5 => EventKind::Start(Tag::Item {
            checked: Some(false),
            spread: false,
        }),
        6 => EventKind::Start(Tag::Item {
            checked: None,
            spread: false,
        }),
        7 => EventKind::Start(Tag::List {
            start: None,
            tight: true,
        }),
        _ => EventKind::Definition {
            label: stream::Text::Literal("x"),
            destination: stream::Text::Literal("/x"),
            title: None,
        },
    }
}

/// One random edit of `document`, which may be refused: half the time of a node in or of a task
/// item, so that tasks are detached, moved, emptied and filled, and given blocks around them.
fn task_edit(document: &mut base_markdown::Editor<'_>, random: &mut Random) {
    let view = document.view();
    let ids: Vec<NodeId> = view.root().descendants().map(|node| node.id()).collect();
    let in_tasks: Vec<NodeId> = ids
        .iter()
        .copied()
        .filter(|&id| {
            core::iter::successors(view.node(id), |node| node.parent()).any(|node| {
                matches!(
                    node.kind(),
                    EventKind::Start(Tag::Item {
                        checked: Some(_),
                        ..
                    })
                )
            })
        })
        .collect();
    let pick = |random: &mut Random| {
        if !in_tasks.is_empty() && random.below(2) == 0 {
            in_tasks[random.below(in_tasks.len())]
        } else {
            ids[random.below(ids.len())]
        }
    };
    let (id, other) = (pick(random), pick(random));
    let fragments = [
        "- [ ]\n",
        "- [x] a\n  b\n",
        "[^m]:\n",
        "a\n",
        "- [ ]\n  [^m]:\n  a\n",
        "[ ]",
    ];
    let _ = match random.below(10) {
        0 | 1 => document.detach(id),
        2..=4 => {
            // Move `id` under `other`, before one of its children or last.
            let children: Vec<NodeId> = document
                .view()
                .node(other)
                .unwrap()
                .children()
                .map(|node| node.id())
                .collect();
            let before = (!children.is_empty() && random.below(2) == 0)
                .then(|| children[random.below(children.len())])
                .filter(|&before| before != id);
            document
                .detach(id)
                .and_then(|()| document.attach(other, id, before))
        }
        5 => document.append_child(id, task_leaf(random)).map(|_| ()),
        6 => {
            let checked = [None, Some(false), Some(true)][random.below(3)];
            document.set_kind(
                id,
                EventKind::Start(Tag::Item {
                    checked,
                    spread: false,
                }),
            )
        }
        7 => document.extract_children(id).map(|_| ()),
        _ => document
            .replace_children(id, fragments[random.below(fragments.len())])
            .map(|_| ()),
    };
}

#[test]
fn normalizing_edited_tasks_never_panics() {
    // Random edits of task-heavy documents, detaching and moving tasks, their paragraphs and the
    // blocks around them most: whatever valid tree they leave, normalizing neither panics nor
    // leaves it unnormalized, normalizing again changes nothing, and writing does not panic. An
    // empty task's paragraph with a paragraph after it in a tight item panicked (#448).
    // `TASK_EDITS` sets the runs.
    let runs: u64 = std::env::var("TASK_EDITS")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(3_000);
    let options = [ParseOptions::gfm(), ParseOptions::default()];
    for run in 0..runs {
        let mut random = Random((run + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let count = 1 + random.below(12);
        let source: String = (0..count)
            .map(|_| TASK_PIECES[random.below(TASK_PIECES.len())])
            .collect();
        let document = Document::parse(source.clone(), &options[random.below(2)]).unwrap();
        let (document, edited) = document.edit(MarkdownOptions::default(), |mut document| {
            for _ in 0..random.below(7) {
                task_edit(&mut document, &mut random);
            }
            // The edited tree's events, as the session's view gives them, unnormalized.
            let edited = format!(
                "{:?}",
                document
                    .view()
                    .events()
                    .map(|event| event.map(|event| event.kind))
                    .collect::<Vec<_>>()
            );
            // Normalized once in the session, so that a session whose every edit was refused is
            // normalized too, and committed, checking that the commit's own normalize then changes
            // nothing.
            (support::session::normalize_and_commit(document), edited)
        });
        assert!(
            unchanged_by_normalize(&document),
            "run {}, {:?} edited to {}",
            run,
            source,
            edited
        );
        let once = format!("{document:?}");
        let document = normalized(document);
        assert_eq!(
            format!("{document:?}"),
            once,
            "run {run}, {source:?} edited to {edited}"
        );
        let _ = to_markdown(&document);
    }
}
