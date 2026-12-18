// Released under the MIT License.
// Copyright, 2022, by Bernhard Berger.
// Copyright, 2022-2024, by Titus Wormer.
// Copyright, 2023, by cel.
// Copyright, 2026, by Samuel Williams.

mod support;
use base_markdown::markdown::to_markdown;
use base_markdown::{
    message, to_html, to_html_with_options, CompileOptions, Document, Options, ParseOptions,
};
use pretty_assertions::assert_eq;
use support::fixture::parse_fixture;
use support::fixture::Position;
use support::fixture::{Emphasis, List, ListItem, Node, Paragraph, Root, Text};
use support::linear::{assert_linear, timed};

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
        "<ul>\n<li>[x]</li>\n</ul>",
        "should not support laziness (1)"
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
<li>[ ]</li>
</ul>
<p>Space after:</p>
<ul>
<li>[ ]</li>
</ul>
<ul>
<li><input type="checkbox" disabled="" /> Text.</li>
</ul>
<p>Tab after:</p>
<ul>
<li>[ ]</li>
</ul>
<ul>
<li><input type="checkbox" disabled="" />	Text.</li>
</ul>
<p>EOL after:</p>
<ul>
<li>[ ]</li>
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
                                value: "  b".into(),
                                position: Some(Position::new(3, 7, 17, 3, 10, 20))
                            }),],
                            position: Some(Position::new(3, 7, 17, 3, 10, 20))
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
    // (#403). The HTML is cmark-gfm's, but for line endings at its end, the space that cmark-gfm
    // writes after the checkbox, before the line tabulation or form feed, which it keeps as text
    // (#199), and the looseness of a list with a definition after a blank line, a listed
    // difference.
    for (source, expected) in [
        (
            "- [ ]\u{b}a",
            "<ul>\n<li><input type=\"checkbox\" disabled=\"\" />\u{b}a</li>\n</ul>",
        ),
        (
            "- [x]\u{c}a",
            "<ul>\n<li><input type=\"checkbox\" disabled=\"\" checked=\"\" />\u{c}a</li>\n</ul>",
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
