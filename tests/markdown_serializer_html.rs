// Released under the MIT License.
// Copyright, 2024, by Bnchi.
// Copyright, 2024, by Titus Wormer.
// Copyright, 2026, by Samuel Williams.

mod support;
use base_markdown::stream::{EventKind, Tag};
use base_markdown::{CompileOptions, Document, Editor, MarkdownOptions, ParseOptions};
use pretty_assertions::assert_eq;
use support::fixture::to_markdown as to;
use support::fixture::to_markdown;
use support::fixture::{Break, Html, Node, Paragraph, Text};
use support::round_trip::{round_trip, Outcome};
use support::session::commit_unchanged;

#[test]
fn html() {
    assert_eq!(
        to(&Node::Html(Html {
            value: String::from("<a>\nb"),
            position: None
        }))
        .unwrap(),
        "<a>\nb\n",
        "should support html"
    );

    assert_eq!(
        to(&Node::Paragraph(Paragraph {
            children: vec![
                Node::Text(Text {
                    value: "a\n".to_string(),
                    position: None
                }),
                Node::Html(Html {
                    value: "<div>".to_string(),
                    position: None
                })
            ],
            position: None
        }))
        .unwrap(),
        "a&#xA;<div>\n",
        "should prevent html (text) from becoming html (flow) (1), as a line ending in text is a reference"
    );

    assert_eq!(
        to(&Node::Paragraph(Paragraph {
            children: vec![
                Node::Text(Text {
                    value: "a\r".to_string(),
                    position: None
                }),
                Node::Html(Html {
                    value: "<div>".to_string(),
                    position: None
                })
            ],
            position: None
        }))
        .unwrap(),
        "a&#xD;<div>\n",
        "should prevent html (text) from becoming html (flow) (2), with a CR written as a reference, as output line endings are LF"
    );

    assert_eq!(
        to(&Node::Paragraph(Paragraph {
            children: vec![
                Node::Text(Text {
                    value: "a\r\n".to_string(),
                    position: None
                }),
                Node::Html(Html {
                    value: "<div>".to_string(),
                    position: None
                })
            ],
            position: None
        }))
        .unwrap(),
        "a&#xD;&#xA;<div>\n",
        "should prevent html (text) from becoming html (flow) (3)"
    );

    assert_eq!(
        to(&Node::Paragraph(Paragraph {
            children: vec![
                Node::Html(Html {
                    value: "<x>".to_string(),
                    position: None
                }),
                Node::Text(Text {
                    value: "a".to_string(),
                    position: None
                })
            ],
            position: None
        }))
        .unwrap(),
        "<x>a\n",
        "should serialize html (text)"
    );

    assert_eq!(
        to(&Node::Paragraph(Paragraph {
            children: vec![
                Node::Text(Text {
                    value: "a\n".to_string(),
                    position: None
                }),
                Node::Html(Html {
                    value: "<span>".to_string(),
                    position: None
                })
            ],
            position: None
        }))
        .unwrap(),
        "a&#xA;<span>\n",
        "should write the line ending before html (text) as a reference, as any in text"
    );

    assert_eq!(
        to(&Node::Paragraph(Paragraph {
            children: vec![
                Node::Text(Text {
                    value: "a".to_string(),
                    position: None
                }),
                Node::Break(Break { position: None }),
                Node::Text(Text {
                    value: String::new(),
                    position: None
                }),
                Node::Html(Html {
                    value: "<!-- m -->".to_string(),
                    position: None
                })
            ],
            position: None
        }))
        .unwrap(),
        "a\\\n    <!-- m -->\n",
        "should indent html (text) after a hard break so the break is kept"
    );
}

#[test]
fn html_text_after_phrasing_round_trips_unchanged() {
    for source in [
        "a <!-- m -->\n",
        "- `c` <!-- m -->\n",
        "plain <b>x</b>\n",
        "a<span>b</span>\n",
        "a\n<span>\n",
        "a\n<span\nx>\n",
        "a\\\n</span>\n",
        "a\\\n    <!-- m -->\n",
        "*a*\\\n    <?x?> b\n",
        "> a\\\n>     <div>\n",
        "- a\\\n      <![CDATA[x]]>\n",
    ] {
        let document = Document::parse(source, &ParseOptions::default()).unwrap();
        assert_eq!(to_markdown(&document).unwrap(), source, "{source:?}");
    }
}

/// A line of inline HTML that would read back as a table's delimiter row under the line before
/// it is indented, so that it continues the paragraph, and is judged as the escape of delimiter
/// rows judges a line of text: under the line before it as the parser reads it, without the
/// marker of an item or the label of a footnote that is before the paragraph on its first line,
/// and with a task item's checkbox. Read with the marker, `- | a` has a cell more than `|-|`, so
/// the HTML's line was not indented, and the escape was written in the HTML, where it reads back
/// as a backslash (#611).
#[test]
fn inline_html_lines_shaped_like_delimiter_rows_are_judged_in_their_block() {
    for (source, written) in [
        (
            "- | a <!--\n      |-|\n  -->\n",
            "- | a <!--\n      |-|\n  -->\n",
        ),
        (
            "1. | a <!--\n       |-|\n   -->\n",
            "1. | a <!--\n       |-|\n   -->\n",
        ),
        (
            "- > | a <!--\n  >     |-|\n  > -->\n",
            "- > | a <!--\n  >     |-|\n  > -->\n",
        ),
        (
            "> - | a <!--\n>       |-|\n>   -->\n",
            "> - | a <!--\n>       |-|\n>   -->\n",
        ),
        (
            "x[^a]\n\n[^a]: | a <!--\n        |-|\n    -->\n",
            "x[^a]\n\n[^a]: | a <!--\n        |-|\n    -->\n",
        ),
        // The checkbox is a cell of the head, so `|-|` is no delimiter row under it.
        (
            "- [ ] | a <!--\n      |-|\n  -->\n",
            "- [ ] | a <!--\n  |-|\n  -->\n",
        ),
        (
            "- [x] a <!--\n      |-|-|\n  -->\n",
            "- [x] a <!--\n  |-|-|\n  -->\n",
        ),
    ] {
        let document = support::normalized(Document::parse(source, &ParseOptions::gfm()).unwrap());
        assert_eq!(to_markdown(&document).unwrap(), written, "{:?}", source);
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

#[test]
fn trailing_space_hard_break_before_html_text_is_kept() {
    let document = Document::parse("a  \n</span>\n", &ParseOptions::default()).unwrap();
    assert_eq!(to_markdown(&document).unwrap(), "a\\\n</span>\n");
}

/// A complete tag alone on the first line of a paragraph would start an HTML block, which it
/// cannot after other text (#146). A line ending in text is written `&#xA;`, so a tag before one
/// is not alone on its line (#609).
#[test]
fn complete_tag_alone_on_a_paragraph_first_line_stays_inline() {
    let html = |value: &str| {
        Node::Html(Html {
            value: value.to_string(),
            position: None,
        })
    };
    let text = |value: &str| {
        Node::Text(Text {
            value: value.to_string(),
            position: None,
        })
    };
    for (children, expected) in [
        (vec![html("<b>"), text("\nx")], "<b>&#xA;x\n"),
        (vec![html("<b>"), text(" \nx")], "<b> &#xA;x\n"),
        (vec![html("</b>"), text("\nx")], "</b>&#xA;x\n"),
        (
            vec![html("<b a=\"1\">"), text("\nx")],
            "<b a=\"1\">&#xA;x\n",
        ),
        // Other text on its line, or text before it, keeps it inline.
        (vec![html("<b>"), text("x\ny")], "<b>x&#xA;y\n"),
        (
            vec![text("a\n"), html("<b>"), text("\nx")],
            "a&#xA;<b>&#xA;x\n",
        ),
    ] {
        let markdown = to(&Node::Paragraph(Paragraph {
            children,
            position: None,
        }))
        .unwrap();
        assert_eq!(markdown, expected);
        let document = Document::parse(markdown.as_str(), &ParseOptions::default()).unwrap();
        let mut rendered = String::new();
        document
            .render_html(&Default::default(), &mut rendered)
            .unwrap();
        assert!(rendered.starts_with("<p>"), "{:?}", rendered);
        assert_eq!(to_markdown(&document).unwrap(), markdown);
    }
}

/// Parse `source`, write it, and check that the output is `written` and reads back as the same
/// tree and HTML (contract 3.3).
fn assert_written(source: &str, written: &str) {
    let document = Document::parse(source, &ParseOptions::default()).unwrap();
    assert_eq!(to_markdown(&document).unwrap(), written, "{:?}", source);
    match round_trip(document, &MarkdownOptions::default(), false) {
        Outcome::Pass => {}
        Outcome::Fail(failure) => panic!(
            "{} {:?}: {:?}\n{}\n{}",
            failure.kind, source, failure.output, failure.before, failure.after
        ),
        Outcome::Rejected | Outcome::Unwritable(_) => panic!("rejected {:?}", source),
    }
}

#[test]
fn html_block_indentation_keeps_its_columns() {
    let html = |source: &str| {
        let mut output = String::new();
        let options = CompileOptions {
            allow_dangerous_html: true,
            ..CompileOptions::default()
        };
        // Without blank lines in HTML blocks, which would keep the final line ending of a
        // block at the end of the document.
        Document::parse(source, &parse_options(false, true))
            .unwrap()
            .render_html(&options, &mut output)
            .unwrap();
        output
    };
    // What is left of a tab a container takes part of is the block's, as cmark keeps it (#263,
    // #274). markdown-rs 1.0.0 drops it after an item's content column.
    assert_eq!(
        html("> \t<div>\n"),
        "<blockquote>\n\t<div>\n</blockquote>\n"
    );
    assert_eq!(
        html("> [a]: /u\n> \t<div>\n"),
        "<blockquote>\n\t<div>\n</blockquote>\n"
    );
    assert_eq!(
        html("> a\n>\n> \t<div>\n"),
        "<blockquote>\n<p>a</p>\n\t<div>\n</blockquote>\n"
    );
    assert_eq!(
        html("- <pre>\n\tx</pre>\n"),
        "<ul>\n<li>\n<pre>\n  x</pre>\n</li>\n</ul>\n"
    );
    for (source, written) in [
        ("> \t<div>\n", "> \t<div>\n"),
        ("- <pre>\n\tx</pre>\n", "- <pre>\n    x</pre>\n"),
        // The item keeps the column at which the tab is no wider than the block's indentation
        // allows (#266).
        ("-    a\n\n       \t<div>\n", "-    a\n\n       \t<div>\n"),
        ("1.   a\n\n      \t<div>\n", "1.   a\n\n      \t<div>\n"),
        ("- a\n\n  \t<div>\n", "- a\n\n  \t<div>\n"),
        ("   >   \t<pre>\n", "   >   \t<pre>\n"),
        // A list before an indented HTML block is written wider than its indentation (#262).
        ("  - i\n  <div>\n", "-  i\n\n  <div>\n"),
        ("-\tc\n  <!A\n", "-  c\n\n  <!A\n"),
        ("1.   a\n   <div>\n", "1.  a\n\n   <div>\n"),
        ("-   <!-- x -->\n  <textarea>\n", "-  <!-- x -->\n\n  <textarea>\n"),
        // An unclosed block of kinds 1–5 ending an item is joined to the next by a line ending,
        // and the list shows that it is loose by another join (#273).
        ("1. <!--x\n2. a\n\n   b\n", "1. <!--x\n2. a\n\n   b\n"),
        // A footnote definition's label takes the whitespace after it.
        ("[^1]:\n     <v>", "[^1]:\n     <v>\n"),
        (
            "-\t-\t  <a:b c=\"d\">\n       \t<![CDATA[\n1.    \t</style>\n  <a:b>\n",
            // Under the default `html_tag_namespaces`, `<a:b>` is an HTML block, which the
            // last item, three columns wide, leaves at two. The inner item, which starts with a
            // fence, takes the padding that keeps the CDATA block after its list out of it, so
            // the outer item keeps its own (#423).
            "- -  ```\n     <a:b c=\"d\">\n     ```\n      \t<![CDATA[\n1. ```\n    </style>\n   ```\n\n  <a:b>\n",
        ),
    ] {
        assert_written(source, written);
    }
}

/// Parses `source` under `options`, and checks that it round trips when written with `markdown`
/// and renders `html`.
fn assert_round_trips(
    source: &str,
    options: &ParseOptions,
    markdown: &MarkdownOptions,
    html: &str,
) {
    let document = Document::parse(source, options).unwrap();
    let compile = CompileOptions {
        allow_dangerous_html: true,
        ..CompileOptions::default()
    };
    let mut output = String::new();
    document.render_html(&compile, &mut output).unwrap();
    assert_eq!(output, html, "{:?}", source);
    match round_trip(document, markdown, false) {
        Outcome::Pass => {}
        Outcome::Fail(failure) => panic!(
            "{} {:?}: {:?}\n{}\n{}",
            failure.kind, source, failure.output, failure.before, failure.after
        ),
        Outcome::Rejected | Outcome::Unwritable(_) => panic!("rejected {:?}", source),
    }
}

#[test]
fn html_blocks_continue_no_block_before_them() {
    // Blocks that end at a blank line, which they do not keep, as `CommonMark` reads them.
    let options = parse_options(false, true);
    // A footnote definition takes a line indented 4 columns or more after a blank line, so the
    // item keeps the block indented less, whatever its preferred padding.
    for indent in [
        base_markdown::IndentOptions::One,
        base_markdown::IndentOptions::Tab,
        base_markdown::IndentOptions::Mixed,
    ] {
        let markdown = MarkdownOptions {
            list_item_indent: indent,
            ..MarkdownOptions::default()
        };
        assert_round_trips(
            "- [^ab]: a\n\n  \t<div>\n",
            &options,
            &markdown,
            "<ul>\n<li>\n\t<div>\n</li>\n</ul>\n",
        );
        assert_round_trips(
            " 10. [^a]: a\n\n     \t<div>\n",
            &options,
            &markdown,
            "<ol start=\"10\">\n<li>\n\t<div>\n</li>\n</ol>\n",
        );
    }
    // Under `html_block_blank_lines`, an HTML block before a blank line and a block quote or
    // list ends there, as in `CommonMark`.
    let blank_lines = ParseOptions {
        html_block_blank_lines: true,
        ..base_markdown::ParseOptions::default()
    };
    for (source, html) in [
        (
            "  > <div>\n  >\n  > > \t<p>\n",
            "<blockquote>\n<div>\n<blockquote>\n\t<p>\n</blockquote>\n</blockquote>\n",
        ),
        (
            "-  <div>\n\n   -\n     \t<p>\n",
            "<ul>\n<li>\n<div>\n<ul>\n<li>\n\t<p>\n</li>\n</ul>\n</li>\n</ul>\n",
        ),
        (
            "- <div>\n    x\n\n   - a\n",
            "<ul>\n<li>\n<div>\n  x\n<ul>\n<li>a</li>\n</ul>\n</li>\n</ul>\n",
        ),
    ] {
        assert_round_trips(source, &blank_lines, &MarkdownOptions::default(), html);
    }
}

#[test]
fn html_blocks_with_no_column_are_unwritable() {
    let options = ParseOptions::default();
    // A tab after a space is 4 columns wide at the root.
    let document = Document::parse("<div>", &options).unwrap();
    let block = document.children(document.root()).next().unwrap();
    let mut editor = document.edit(MarkdownOptions::default());
    editor
        .set_kind(
            block,
            base_markdown::stream::EventKind::Html {
                value: base_markdown::stream::Text::Literal(" \t<div>"),
                block: true,
            },
        )
        .unwrap();
    let document = commit_unchanged(editor);
    assert_eq!(
        to_markdown(&document).unwrap_err().rule_id,
        "unwritable-node"
    );
}

/// Sets the kind of the HTML block at `path`, by child index from the root, to one of `value`.
fn set_html(editor: &mut Editor, path: &[usize], value: &'static str) {
    let view = editor.view();
    let mut id = view.root();
    for &index in path {
        id = view.children(id).nth(index).unwrap();
    }
    editor
        .set_kind(
            id,
            base_markdown::stream::EventKind::Html {
                value: base_markdown::stream::Text::Literal(value),
                block: true,
            },
        )
        .unwrap();
}

#[test]
fn html_block_containers_that_cannot_be_written_are_unwritable() {
    let options = ParseOptions::default();
    // An item that starts with a blank line cannot interrupt the paragraph before its list, so a
    // blank line comes between them, which makes the list around them loose.
    let document = Document::parse(String::from("- a\n  - <pre>\n"), &options).unwrap();
    let mut editor = document.edit(MarkdownOptions::default());
    set_html(&mut editor, &[0, 0, 1, 0, 0], " <pre>");
    // The commit normalizes the tree before it is written.
    let document = editor.commit();
    assert_eq!(to_markdown(&document).unwrap(), "- a\n\n  -\n     <pre>\n");
    assert!(matches!(
        round_trip(document, &MarkdownOptions::default(), true),
        Outcome::Pass
    ));
    // The block in the item fits only the columns that a line indented 3 columns, which the
    // item must be wider than, takes.
    let document = Document::parse(String::from("- <div>\n\n<div>\n"), &options).unwrap();
    let mut editor = document.edit(MarkdownOptions::default());
    set_html(&mut editor, &[0, 0, 0], "\t <div>");
    set_html(&mut editor, &[2], "   <div>");
    let document = commit_unchanged(editor);
    assert_eq!(
        to_markdown(&document).unwrap_err().rule_id,
        "unwritable-node"
    );
}

/// Each indentation, kind of HTML block, open or closed, and container, with a list before or
/// after, round trips (#275).
#[test]
fn html_blocks_round_trip_in_every_container() {
    let indents = ["", " ", "  ", "   ", " \t", "  \t", "\t", " \t "];
    let blocks = [
        "<pre>",
        "<pre></pre>",
        "<!-- x",
        "<!-- x -->",
        "<?x",
        "<?x?>",
        "<!X",
        "<!X>",
        "<![CDATA[",
        "<![CDATA[]]>",
        "<div>",
        "<a href=\"x\">",
    ];
    // Where each container starts the block, first in it or after a paragraph, and the prefix of
    // the line after it.
    let mut containers = Vec::new();
    for pre in 0..4 {
        for pad in 1..5 {
            let marker = format!("{}-{}", " ".repeat(pre), " ".repeat(pad));
            let rest = " ".repeat(pre + 1 + pad);
            containers.push((marker.clone(), rest.clone()));
            containers.push((format!("{}a\n\n{}", marker, rest), rest));
        }
    }
    for spaces in 0..4 {
        let marker = format!("{}> ", " ".repeat(spaces));
        containers.push((marker.clone(), marker.clone()));
        containers.push((format!("{}a\n>\n{}", marker, marker), marker));
    }
    containers.push(("[^1]:\n    ".into(), "    ".into()));
    containers.push(("[^1]: a\n\n    ".into(), "    ".into()));
    // No list, or a tight or loose one before or after.
    let lists = [
        ("", ""),
        ("- a\n", ""),
        ("1. a\n\n2. b\n", ""),
        ("", "- a\n"),
        ("", "1. a\n\n2. b\n"),
    ];
    let options = ParseOptions::default();
    let mut sources = Vec::new();
    for indent in indents {
        for block in blocks {
            for (start, rest) in &containers {
                for (before, after) in lists {
                    sources.push(format!(
                        "{}{}{}{}\n{}c\n\n{}",
                        before, start, indent, block, rest, after
                    ));
                }
            }
        }
    }
    support::parallel::each(&sources, |source| {
        let document = Document::parse(source.as_str(), &options).unwrap();
        match round_trip(document, &MarkdownOptions::default(), false) {
            Outcome::Pass => {}
            Outcome::Unwritable(_) | Outcome::Rejected => {
                panic!("rejected {:?}", source)
            }
            Outcome::Fail(failure) => panic!(
                "{} {:?}: {:?}\n{}\n{}",
                failure.kind, source, failure.output, failure.before, failure.after
            ),
        }
    });
}

/// Parses `source` under `options` and checks that it round trips, and writes again the same,
/// when written with `markdown`.
fn assert_writes(source: &str, options: &ParseOptions, markdown: &MarkdownOptions) {
    let document = Document::parse(source, options).unwrap();
    match round_trip(document, markdown, false) {
        Outcome::Pass => {}
        Outcome::Fail(failure) => panic!(
            "{} {:?}: {:?}\n{}\n{}",
            failure.kind, source, failure.output, failure.before, failure.after
        ),
        Outcome::Rejected | Outcome::Unwritable(_) => panic!("rejected {:?}", source),
    }
}

fn parse_options(html_block_blank_lines: bool, footnotes: bool) -> ParseOptions {
    ParseOptions {
        footnote: footnotes,
        html_block_blank_lines,
        ..base_markdown::ParseOptions::default()
    }
}

fn indent(list_item_indent: base_markdown::IndentOptions) -> MarkdownOptions {
    MarkdownOptions {
        list_item_indent,
        ..MarkdownOptions::default()
    }
}

#[test]
fn html_blocks_after_nested_containers_find_a_spelling() {
    use base_markdown::IndentOptions::{Mixed, One, Tab};
    let default = ParseOptions::default();
    let without_footnotes = parse_options(false, false);
    let footnotes = parse_options(false, true);
    let kept = parse_options(true, true);
    // A list ending in an empty item and written with a blank line after it.
    for source in [
        "- -\n\n    <div>\n",
        "- *\n\n    <div>",
        "- 1.\n\n      <div>",
    ] {
        assert_writes(source, &default, &MarkdownOptions::default());
    }
    assert_writes(
        "- a\n  -\n\n       <?",
        &default,
        &MarkdownOptions::default(),
    );
    for source in [
        "- - a\n  -\n\n      <div>",
        "-\n\n-\n    -\n\n    <div>\n\n    \tw",
    ] {
        assert_writes(source, &without_footnotes, &MarkdownOptions::default());
    }
    // An item starting with indented HTML after an empty item.
    for source in [
        "*\n\n*\n  \t<div>\ny\n",
        "*\n*\n  \t<v>",
        " *\n\n *\n   \t<?x\n   a\n",
    ] {
        assert_writes(source, &kept, &indent(One));
    }
    // A footnote definition in an item starting with an HTML block.
    for source in [
        "x[^1]\n\n- [^1]:\n      \t<b>\n",
        " 10.\n     [^1]:\n         \t<v>",
    ] {
        assert_writes(source, &footnotes, &indent(Tab));
    }
    // Spaces before the `>` of a quote holding the item.
    assert_writes(">-\n>*\n  >   \t <b>\n", &default, &indent(One));
    assert_writes(" *\n  * \t<!x", &without_footnotes, &indent(Mixed));
    for source in ["-  >\n  - \t<?", "-     -\n\t<x>"] {
        assert_writes(source, &without_footnotes, &indent(One));
    }
    assert_writes("- 1.\n  \t<!--", &kept, &indent(Tab));
    // The outer item leaves the inner one the columns the later blocks need, and the padding does
    // not depend on how the source was spaced, so the write is stable.
    assert_writes(
        "-   1.   <pre>x\n\n         <div>\n\n            w\n\n       \t<!-- c -->\n",
        &without_footnotes,
        &indent(Mixed),
    );
    // #288: the inner item takes padding that keeps the HTML block after it in the outer item.
    for list_item_indent in [One, Tab, Mixed] {
        assert_writes(
            "-    -   a\n           \t<div>\n\n        <p>\n",
            &default,
            &indent(list_item_indent),
        );
    }
    // #423: an inner item that starts with a fence takes padding too, so that its unclosed fence
    // does not take the HTML block after its list.
    assert_written("c\n- -  ~~~\n    <!y", "c\n\n- -  ```\n     ```\n    <!y\n");
    for source in ["c\n- -  ~~~\n    <!y", "`\n1. -\t```\n\t <? "] {
        for list_item_indent in [One, Tab, Mixed] {
            for options in [&default, &kept] {
                assert_writes(source, options, &indent(list_item_indent));
            }
        }
    }
}

#[test]
fn a_loose_list_after_detaching_an_item_is_written_loose() {
    // Detaching the item whose blank line made the list loose leaves the blank line before the
    // last item, as an HTML block of kind 6 or 7 ends before a blank line that no HTML follows.
    let options = parse_options(true, false);
    let document = Document::parse("1. <div>\n   y\n\n2. x\n\n3. q\n", &options).unwrap();
    let list = document.children(document.root()).next().unwrap();
    let third = document.children(list).nth(2).unwrap();
    assert!(matches!(
        document.node(third).unwrap().kind,
        base_markdown::stream::EventKind::Start(base_markdown::stream::Tag::Item { .. })
    ));
    let mut editor = document.edit(MarkdownOptions::default());
    editor.detach(third).unwrap();
    // The commit normalizes the tree before it is written.
    let document = editor.commit();
    assert_eq!(to_markdown(&document).unwrap(), "1. <div>\n   y\n\n2. x\n");
    assert!(matches!(
        round_trip(document, &MarkdownOptions::default(), false),
        Outcome::Pass
    ));
}

#[test]
fn html_block_plans_cover_every_container() {
    let footnotes = parse_options(false, true);
    // An empty footnote definition before an HTML block in an item.
    assert_writes(
        "- [^a]:\n\n  <div>\n",
        &footnotes,
        &MarkdownOptions::default(),
    );
    // Ordered items keep their numbers, and so their markers' width.
    assert_writes(
        "1. a\n1. - b\n     \t<div>\n",
        &parse_options(false, false),
        &MarkdownOptions::default(),
    );
    // At column four the tab reaches column eight, so this HTML block fits neither
    // layout of the footnote, whether it starts the definition or follows a paragraph.
    for source in ["[^a]: <div>\n", "[^a]: text\n\n    <div>\n"] {
        let document = Document::parse(source, &footnotes).unwrap();
        let definition = document.children(document.root()).next().unwrap();
        let block = document
            .children(definition)
            .find(|&id| {
                matches!(
                    document.node(id).unwrap().kind,
                    base_markdown::stream::EventKind::Html { .. }
                )
            })
            .unwrap();
        let mut editor = document.edit(MarkdownOptions::default());
        editor
            .set_kind(
                block,
                base_markdown::stream::EventKind::Html {
                    value: base_markdown::stream::Text::Literal(" \t<div>"),
                    block: true,
                },
            )
            .unwrap();
        // The round trip normalizes first, as the commit does.
        let document = editor.commit();
        assert!(matches!(
            round_trip(document, &MarkdownOptions::default(), false),
            Outcome::Unwritable(_)
        ));
    }
}

#[test]
fn an_html_block_whose_last_line_is_blank_keeps_it_in_an_item() {
    // The last line of the HTML block is blank but for the item's indentation, which is kept, so
    // the item stays tight (third review, R1).
    assert_written(
        "- a\n  [^l]: <!--\n      \n  b",
        "- a\n  [^l]: <!--\n      \n  b\n",
    );
    assert_written(
        "- :\n  [^l]:<!--\n \n  h",
        "- :\n  [^l]: <!--\n      \n  h\n",
    );
    assert_written(
        "- [^b]:[^b]:<?\n\n      [^a]:\n  f",
        "- [^b]: [^b]: <?\n          \n      [^a]:\n  f\n",
    );
}

#[test]
fn a_blank_line_after_an_html_block_in_an_item_shows_the_list_loose() {
    use base_markdown::IndentOptions::{Mixed, One, Tab};
    // Under `html_block_blank_lines`, an HTML block ends before a blank line that no HTML follows,
    // which shows the list loose where a block follows in the same item (R2).
    let kept = parse_options(true, false);
    let footnotes = |options: &ParseOptions| ParseOptions {
        footnote: true,
        ..options.clone()
    };
    for options in [&kept, &footnotes(&kept)] {
        for source in [
            "- <e>\n- <e>\n\n  h",
            "- <div>\n- <div>\n\n  a",
            "9. <div>\n9.\t<a f=\"\">\n\n    y",
            ">- <y>\n>\n>   <e>\n>-",
            "- 9. <!x\n  <y>\n\n  .",
            "*\t[^b]:<y>\n    <v>\n\n    >",
        ] {
            for indent_option in [One, Tab, Mixed] {
                assert_writes(source, options, &indent(indent_option));
            }
        }
    }
}

#[test]
fn nested_items_that_start_blank_are_no_thematic_break() {
    // Items that each start with a blank line would write `- - -`, a thematic break, so the
    // innermost takes another bullet (R3).
    assert_written("-\n  -\n    -\n      \t<y>", "- - *\n      \t<y>\n");
    assert_written("-\n  -\n    -\n        <y>", "- - *\n        <y>\n");
    assert_writes(
        "[^bb]:[^a]:[^n]:\n+  [^bb]:\n      +   [^bb]:\n             +   [^n]:\n                \t<y>",
        &parse_options(false, true),
        &indent(base_markdown::IndentOptions::Mixed),
    );
}

#[test]
fn containers_serialized_on_their_own_plan_only_themselves() {
    // A serialized node is planned without the blocks after it, which are not written. Blocks
    // end at a blank line, which they do not keep, as `CommonMark` reads them.
    let options = MarkdownOptions::default();
    let parse = parse_options(false, true);
    let document = Document::parse("- <div>\n\n  a\n- b\n\nc\n", &parse).unwrap();
    let list = document.children(document.root()).next().unwrap();
    let item = document.children(list).next().unwrap();
    assert_eq!(
        support::fixture::to_markdown_node(&document, item, &options).unwrap(),
        "- <div>\n\n  a\n"
    );
    assert_eq!(
        support::fixture::to_markdown_node(&document, list, &options).unwrap(),
        "- <div>\n\n  a\n\n- b\n"
    );
    // The last item's width reaches no block after the serialized list.
    let document = Document::parse("- <div>\n\n<div>\n", &parse).unwrap();
    let list = document.children(document.root()).next().unwrap();
    assert_eq!(
        support::fixture::to_markdown_node(&document, list, &options).unwrap(),
        "- <div>\n"
    );
    let document = Document::parse("> <div>\n\nc\n", &parse).unwrap();
    let quote = document.children(document.root()).next().unwrap();
    assert_eq!(
        support::fixture::to_markdown_node(&document, quote, &options).unwrap(),
        "> <div>\n"
    );
    // A node moved after its parent was made sits past the parent in the arena, and its plan
    // stops at it.
    let document = Document::parse("> <div>\n\n- x\n", &parse).unwrap();
    let mut flow = document.children(document.root());
    let (quote, list) = (flow.next().unwrap(), flow.nth(1).unwrap());
    let item = document.children(list).next().unwrap();
    let mut editor = document.edit(MarkdownOptions::default());
    editor.detach(quote).unwrap();
    editor.attach(item, quote, None).unwrap();
    // The commit normalizes the tree before it is written.
    let document = editor.commit();
    assert_eq!(
        support::fixture::to_markdown(&document).unwrap(),
        "- x\n  > <div>\n"
    );
    assert_eq!(
        support::fixture::to_markdown_node(&document, quote, &options).unwrap(),
        "> <div>\n"
    );
}

/// A loose list shows that it is loose by a blank line between two of its items, which an HTML
/// block of kinds 1–5 that no line closes at the end of an item takes. Where none is written, and
/// no item records spread, it reads back tight.
#[test]
fn loose_lists_show_that_they_are_loose_between_their_items() {
    // Each list reads tight, as in cmark, as a line of `>` alone in a block quote is no blank line
    // in the item around the quote (#421), and is made loose here.
    for (source, written) in [
        (
            "1. >     a\n   >\n   <div>\n2.",
            "1. > ```\n   > a\n   > ```\n   <div>\n\n2.\n",
        ),
        (
            "1. <pre>\n2. >     a\n   >\n   b",
            "1. <pre>\n2. > ```\n   > a\n   > ```\n   b\n",
        ),
        (
            "- <pre>\n- <!--\n- >     c\n  >\n  d",
            "- <pre>\n- <!--\n- > ```\n  > c\n  > ```\n  d\n",
        ),
        // The join after the second item shows it.
        (
            "- <pre>\n- >     a\n  >\n  b\n- <!--\n- >     c\n  >\n  d",
            "- <pre>\n- > ```\n  > a\n  > ```\n  b\n\n- <!--\n- > ```\n  > c\n  > ```\n  d\n",
        ),
        // As does the one after the second here.
        (
            "1. > a\n   <!--x\n2. b\n\n3. c",
            "1. > a\n   <!--x\n2. b\n\n3. c\n",
        ),
    ] {
        for options in [ParseOptions::default(), ParseOptions::gfm()] {
            assert_writes(source, &options, &MarkdownOptions::default());
            let document = Document::parse(source, &options).unwrap();
            let list = document.children(document.root()).next().unwrap();
            let EventKind::Start(Tag::List { start, .. }) = document.node(list).unwrap().kind
            else {
                panic!("{:?} starts with a list", source);
            };
            let mut editor = document.edit(MarkdownOptions::default());
            editor
                .set_kind(
                    list,
                    EventKind::Start(Tag::List {
                        start,
                        tight: false,
                    }),
                )
                .unwrap();
            // The commit normalizes the tree before it is written.
            let document = editor.commit();
            let output = to_markdown(&document).unwrap();
            assert_eq!(output, written, "{:?}", source);
            let read = Document::parse(output.as_str(), &options).unwrap();
            let rendered = |document: &Document<_>| {
                let mut html = String::new();
                document
                    .render_html(&CompileOptions::default(), &mut html)
                    .unwrap();
                html.trim_end().to_owned()
            };
            assert_eq!(rendered(&read), rendered(&document), "{:?}", source);
        }
    }
}

/// Under `html_block_blank_lines`, a copy between two HTML blocks of kind 6 or 7 stays, as without
/// it the first would continue over the blank line to the second, and it renders nothing.
#[test]
fn copies_between_html_blocks_stay() {
    for source in [
        "[a]: /u\n<div>\n\n[a]: /u\n\n<div>",
        "[a]: /u\n<div>\n\n[a]: /u\n[a]: /u\n\n<p>",
    ] {
        let document = Document::parse(source, &ParseOptions::default()).unwrap();
        let mut before = String::new();
        document
            .render_html(&CompileOptions::default(), &mut before)
            .unwrap();
        let document = support::normalized(document);
        let mut after = String::new();
        document
            .render_html(&CompileOptions::default(), &mut after)
            .unwrap();
        assert_eq!(after, before);
        assert!(to_markdown(&document)
            .unwrap()
            .starts_with("[a]: /u\n\n<div>\n\n[a]: /u\n\n"));
        assert_writes(
            source,
            &ParseOptions::default(),
            &MarkdownOptions::default(),
        );
    }
}

/// Under `html_block_blank_lines`, as by default, a line after blank lines in an HTML block of
/// kind 6 or 7 that starts one of kinds 1–5 continues it where it is indented four columns or
/// more, with tabs to their true columns from where its containers end, as indented code is, and
/// otherwise starts its own block, as in `CommonMark`; one of kind 6 or 7 always continues it.
/// Every container, indentation and kind reads so, and round trips under every item
/// indentation, as it is and with a copy of a definition between the blocks, which normalizing
/// keeps (#509).
#[test]
fn html_after_blank_lines_in_every_container_and_indentation() {
    use base_markdown::stream::EventKind;
    use base_markdown::IndentOptions::{Mixed, One, Tab};
    // Each container's first line, and its content column.
    let containers = [
        ("", 0),
        ("- ", 2),
        ("-  ", 3),
        ("1. ", 3),
        ("10. ", 4),
        ("> ", 2),
        (">\t", 2),
        ("- > ", 4),
        ("> - ", 4),
    ];
    let indents = [
        "", " ", "  ", "   ", "    ", "\t", " \t", "  \t", "   \t", "\t ",
    ];
    // Blocks of kinds 1–5, then of kinds 6 and 7.
    let seconds = [
        "<!-- c -->",
        "<pre>\nx\n\ny\n</pre>",
        "<?x?>",
        "<!X>",
        "<![CDATA[x]]>",
        "<script>",
        "<p>",
        "<x-y/>",
    ];
    let commonmark = ParseOptions {
        html_block_blank_lines: false,
        ..ParseOptions::default()
    };
    let html_blocks = |document: &Document<&str>| {
        document
            .descendants(document.root())
            .filter(|&id| {
                matches!(
                    document.node(id).unwrap().kind,
                    EventKind::Html { block: true, .. }
                )
            })
            .count()
    };
    let render = |source: &str, options: &ParseOptions| {
        let document = Document::parse(source, options).unwrap();
        let mut html = String::new();
        document
            .render_html(&CompileOptions::default(), &mut html)
            .unwrap();
        html
    };
    for (container, column) in containers {
        let next: String = container
            .chars()
            .map(|character| if character == '>' { '>' } else { ' ' })
            .collect();
        let blank = next.trim_end();
        for indent in indents {
            let width = indent.chars().fold(0, |width, character| match character {
                '\t' => width + 4 - (column + width) % 4,
                _ => width + 1,
            });
            for (kind, second) in seconds.iter().enumerate() {
                let lines: Vec<String> = second
                    .split('\n')
                    .enumerate()
                    .map(|(index, line)| match index {
                        0 => format!("{}{}{}", next, indent, line),
                        _ if line.is_empty() => blank.to_owned(),
                        _ => format!("{}{}", next, line),
                    })
                    .collect();
                let second = lines.join("\n");
                let continues = kind >= 6 || width >= 4;
                let source = format!("{}<div>\n{}\n{}\n", container, blank, second);
                let copied = format!(
                    "[a]: /x\n\n{}<div>\n{}\n{}[a]: /u\n{}\n{}\n",
                    container, blank, next, blank, second
                );
                let document = Document::parse(source.as_str(), &ParseOptions::default()).unwrap();
                assert_eq!(
                    html_blocks(&document),
                    if continues { 1 } else { 2 },
                    "{:?}",
                    source
                );
                if !continues {
                    assert_eq!(
                        render(&source, &ParseOptions::default()),
                        render(&source, &commonmark),
                        "{:?}",
                        source
                    );
                }
                for source in [&source, &copied] {
                    for list_item_indent in [One, Tab, Mixed] {
                        let options = MarkdownOptions {
                            list_item_indent,
                            ..MarkdownOptions::default()
                        };
                        let document =
                            Document::parse(source.as_str(), &ParseOptions::default()).unwrap();
                        match round_trip(document, &options, false) {
                            Outcome::Pass => {}
                            Outcome::Fail(failure) => panic!(
                                "{} {:?}: {:?}\n{}\n{}",
                                failure.kind, source, failure.output, failure.before, failure.after
                            ),
                            Outcome::Rejected | Outcome::Unwritable(_) => {
                                panic!("unwritable {:?}", source)
                            }
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn a_block_whose_first_line_starts_an_html_block_is_written_only_after_a_definition() {
    use base_markdown::stream::{EventKind, Tag, Text as Value};
    let unwritable = |document: &Document<String>| {
        to_markdown(document).is_err_and(|message| message.rule_id == "unwritable-node")
    };
    // Inline HTML that starts a paragraph or setext heading and would start an HTML block there,
    // of kinds 1–6 or a complete tag alone on its line, reads back as one, so it is written only on
    // the line after a definition, which the paragraph continues, and has no spelling elsewhere
    // (#193), as a comment before code (#296).
    let paragraph = |children: &[EventKind<'static>]| {
        let document = Document::parse(String::new(), &ParseOptions::default()).unwrap();
        let root = document.root();
        let mut editor = document.edit(MarkdownOptions::default());
        let paragraph = editor
            .append_child(root, EventKind::Start(Tag::Paragraph {}))
            .unwrap();
        for child in children {
            editor.append_child(paragraph, child.clone()).unwrap();
        }
        commit_unchanged(editor)
    };
    let html = |value: &'static str| EventKind::Html {
        value: Value::Literal(value),
        block: false,
    };
    let code = EventKind::Code {
        value: Value::Literal("y"),
        language: None,
    };
    for children in [
        vec![html("<b>")],
        vec![html("</b>")],
        vec![html("<div>"), EventKind::Text(Value::Literal("x"))],
        vec![html("<!-- c -->"), code.clone()],
        vec![html("<?p?>")],
    ] {
        assert!(unwritable(&paragraph(&children)), "{:?}", children);
    }
    // Text after a tag on its line keeps it inline, as does the line ending after it written as
    // a reference.
    let written = to_markdown(&paragraph(&[
        html("<b>"),
        EventKind::Text(Value::Literal("x")),
    ]))
    .unwrap();
    assert_eq!(written, "<b>x\n");
    // Normalizing keeps every copy (contract 2.3), so such a paragraph that continues one is
    // written after it, as after any definition.
    for (source, written) in [
        (
            "[x]: /1\n\n- [x]: /2\n      <div>\n",
            "[x]: /1\n\n- [x]: /2\n      <div>\n",
        ),
        (
            "> [x]: /1\n\n> [x]: /2\n> <b>\n",
            "> [x]: /1\n\n> [x]: /2\n>     <b>\n",
        ),
    ] {
        let document = support::normalized(
            Document::parse(source.to_owned(), &ParseOptions::default()).unwrap(),
        );
        assert_eq!(to_markdown(&document).unwrap(), written, "{:?}", source);
    }
    // After a definition, it continues the definition's paragraph, indented.
    for (source, written) in [
        ("[a]: /u\n    <div>\n", "[a]: /u\n    <div>\n"),
        ("[a]: /u\n\t<!-- c -->`y`\n", "[a]: /u\n    <!-- c -->`y`\n"),
        ("> [a]: /u\n> <b>\n", "> [a]: /u\n>     <b>\n"),
    ] {
        assert_written(source, written);
    }
    // A task item's checkbox comes before its paragraph's first line.
    assert_written("- [ ] <div>\n", "- [ ] <div>\n");
}

#[test]
fn html_after_a_line_ending_written_as_a_reference_is_not_indented() {
    use base_markdown::stream::{EventKind, Tag, Text as Value};
    // A line ending in text after a complete tag on a paragraph's first line is written `&#xA;`,
    // which puts the HTML after it on that line, where the indentation that keeps it from
    // interrupting the paragraph would be text (#349). A soft break there is a line ending, after
    // which the tag is alone on its line, so the paragraph has no spelling (#609).
    let html = |value: &'static str| EventKind::Html {
        value: Value::Literal(value),
        block: false,
    };
    let paragraph = |children: [EventKind<'static>; 3]| {
        let document = Document::parse(String::new(), &ParseOptions::default()).unwrap();
        let root = document.root();
        let mut editor = document.edit(MarkdownOptions::default());
        let paragraph = editor
            .append_child(root, EventKind::Start(Tag::Paragraph {}))
            .unwrap();
        for child in children {
            editor.append_child(paragraph, child).unwrap();
        }
        commit_unchanged(editor)
    };
    for (first, then, written) in [
        ("</b>", "<!-- c -->", "</b>&#xA;<!-- c -->\n"),
        ("<a href=\"x\">", "<div>", "<a href=\"x\">&#xA;<div>\n"),
        ("<b>", "<i>", "<b>&#xA;<i>\n"),
    ] {
        let soft_break = paragraph([
            html(first),
            EventKind::SoftBreak(Value::Literal("\n")),
            html(then),
        ]);
        assert_eq!(
            to_markdown(&soft_break).unwrap_err().rule_id,
            "unwritable-node",
            "{:?}",
            written
        );
        let document = paragraph([
            html(first),
            EventKind::Text(Value::Literal("\n")),
            html(then),
        ]);
        assert_eq!(to_markdown(&document).unwrap(), written);
        assert!(
            matches!(
                round_trip(document, &MarkdownOptions::default(), true),
                Outcome::Pass
            ),
            "{:?}",
            written
        );
    }
}

/// An HTML block of kinds 1–5 that its item ends after blank lines it took ends in a blank line
/// of that item, which makes a list loose where a blank line there would, as in cmark: the list
/// of the item when another item follows, and the list around it when a block follows the item's
/// list in an item. Only an item passes that on, not a block quote or a footnote definition. The
/// join after the block, a single line ending, shows the list loose, so a tight list with one,
/// which only an edit gives, is made loose (#285).
#[test]
fn a_blank_line_that_an_html_block_takes_last_shows_a_list_loose() {
    let options = base_markdown::Options {
        compile: CompileOptions {
            allow_dangerous_html: true,
            ..CompileOptions::default()
        },
        ..base_markdown::Options::default()
    };
    // cmark 0.29.0's HTML for each.
    for (source, html) in [
        (
            "- - <pre>\n\n  x\n",
            "<ul>\n<li>\n<ul>\n<li>\n<pre>\n\n</li>\n</ul>\n<p>x</p>\n</li>\n</ul>\n",
        ),
        (
            "- <pre>\n\n- b\n",
            "<ul>\n<li>\n<pre>\n\n</li>\n<li>\n<p>b</p>\n</li>\n</ul>\n",
        ),
        (
            "- - <pre>\n\n- b\n",
            "<ul>\n<li>\n<ul>\n<li>\n<pre>\n\n</li>\n</ul>\n</li>\n<li>\n<p>b</p>\n</li>\n</ul>\n",
        ),
        (
            "- - <pre>\n  \n  x\n",
            "<ul>\n<li>\n<ul>\n<li>\n<pre>\n\n</li>\n</ul>\n<p>x</p>\n</li>\n</ul>\n",
        ),
        // Lines after the blank lines in the block leave it no blank line last.
        (
            "- a\n- <pre>\n\n  x</pre>\n- b\n",
            "<ul>\n<li>a</li>\n<li>\n<pre>\n\nx</pre>\n</li>\n<li>b</li>\n</ul>\n",
        ),
        // A block quote passes on none, also from an item in it (#421).
        (
            "- > <pre>\n  >\n- b\n",
            "<ul>\n<li>\n<blockquote>\n<pre>\n\n</blockquote>\n</li>\n<li>b</li>\n</ul>\n",
        ),
        (
            "- > - <pre>\n  >\n  q\n",
            "<ul>\n<li>\n<blockquote>\n<ul>\n<li>\n<pre>\n\n</li>\n</ul>\n</blockquote>\nq</li>\n</ul>\n",
        ),
        (
            "- > - <pre>\n  >\n- b\n",
            "<ul>\n<li>\n<blockquote>\n<ul>\n<li>\n<pre>\n\n</li>\n</ul>\n</blockquote>\n</li>\n<li>b</li>\n</ul>\n",
        ),
        // Nor does a block that its end condition closes, or one that ends at a blank line.
        (
            "- - <div>\n\n  x\n",
            "<ul>\n<li>\n<ul>\n<li>\n<div>\n</li>\n</ul>\n<p>x</p>\n</li>\n</ul>\n",
        ),
    ] {
        assert_eq!(
            base_markdown::to_html_with_options(source, &options),
            html,
            "{:?}",
            source
        );
        for parse in [
            ParseOptions::default(),
            ParseOptions::gfm(),
            ParseOptions::commonmark(),
        ] {
            for markdown in [
                MarkdownOptions::default(),
                MarkdownOptions {
                    line_wrapping: base_markdown::LineWrapping::Unwrap,
                    ..MarkdownOptions::default()
                },
            ] {
                assert_writes(source, &parse, &markdown);
            }
        }
    }
    // A footnote definition passes on none either, as cmark-gfm reads it.
    let html = base_markdown::to_html_with_options(
        "- a\n  [^l]: <!--\n      \n  b",
        &base_markdown::Options {
            compile: options.compile.clone(),
            ..base_markdown::Options::gfm()
        },
    );
    assert!(html.starts_with("<ul>\n<li>ab</li>\n</ul>"), "{:?}", html);
    // The writer writes the loose list as it is, the join after the block showing it loose.
    assert_written("- <pre>\n  c\n\n- a\n", "- <pre>\n  c\n  \n- a\n");
    // A tight list with such a block, which only an edit gives, reads back loose.
    for source in [
        "- - <pre>\n\n  x\n",
        "- <pre>\n\n- b\n",
        "- - <pre>\n\n- b\n",
    ] {
        let document = Document::parse(source, &ParseOptions::default()).unwrap();
        let list = document
            .descendants(document.root())
            .find(|&id| {
                matches!(
                    document.node(id).unwrap().kind,
                    base_markdown::stream::EventKind::Start(base_markdown::stream::Tag::List {
                        tight: false,
                        ..
                    })
                )
            })
            .unwrap();
        let base_markdown::stream::EventKind::Start(base_markdown::stream::Tag::List {
            start, ..
        }) = document.node(list).unwrap().kind
        else {
            unreachable!("the node is a list");
        };
        let mut editor = document.edit(MarkdownOptions::default());
        editor
            .set_kind(
                list,
                base_markdown::stream::EventKind::Start(base_markdown::stream::Tag::List {
                    start,
                    tight: true,
                }),
            )
            .unwrap();
        // The commit normalizes, which makes the list loose again.
        let document = editor.commit();
        assert!(matches!(
            document.node(list).unwrap().kind,
            EventKind::Start(Tag::List { tight: false, .. })
        ));
        assert!(
            matches!(
                round_trip(document, &MarkdownOptions::default(), true),
                Outcome::Pass
            ),
            "{:?}",
            source
        );
    }
}

/// The blank line that an HTML block of kinds 1–5 takes last in an item passes on through a
/// footnote definition around that item as through a list, so the join after the definition
/// shows a list loose, and a parsed list that only it shows loose is written so, as its source
/// writes it (#476). A footnote definition whose own last block is the HTML block passes on none.
#[test]
fn a_blank_line_that_an_html_block_takes_last_passes_through_a_footnote_definition() {
    let unwrap = MarkdownOptions {
        line_wrapping: base_markdown::LineWrapping::Unwrap,
        ..MarkdownOptions::default()
    };
    let tab = MarkdownOptions {
        list_item_indent: base_markdown::IndentOptions::Tab,
        ..MarkdownOptions::default()
    };
    for source in [
        "2) [^1]:* <!--\n\n   -\n",
        "- [^1]:* <pre\n\n  - a\n",
        "- [^1]:1. <?x\n\n  a\n",
        "- [^1]:* <![CDATA[\n\n- b\n",
        "- [^1]: [^2]:* <!X\n\n  -\n",
    ] {
        let document = Document::parse(source, &ParseOptions::default()).unwrap();
        let loose = document.descendants(document.root()).any(|id| {
            matches!(
                document.node(id).unwrap().kind,
                EventKind::Start(Tag::List { tight: false, .. })
            )
        });
        assert!(loose, "{:?}", source);
        for parse in [ParseOptions::default(), ParseOptions::gfm()] {
            for markdown in [MarkdownOptions::default(), unwrap.clone(), tab.clone()] {
                assert_writes(source, &parse, &markdown);
            }
        }
    }
    assert_written(
        "2) [^1]:* <!--\n\n   -\n",
        "2. [^1]: - <!--\n         \n   *\n",
    );
    // Its own HTML block passes on none: the list is tight, and is written so.
    assert_writes(
        "- [^1]: <!--\n\n- a\n",
        &ParseOptions::default(),
        &MarkdownOptions::default(),
    );
    // A tight list whose join after a definition shows it loose, which only an edit gives, is made
    // loose.
    let document = Document::parse("- [^1]:* <!--\n\n  -\n", &ParseOptions::default()).unwrap();
    let list = document.children(document.root()).next().unwrap();
    let mut editor = document.edit(MarkdownOptions::default());
    editor
        .set_kind(
            list,
            EventKind::Start(Tag::List {
                start: None,
                tight: true,
            }),
        )
        .unwrap();
    // The commit normalizes, which makes the list loose again.
    let document = editor.commit();
    assert!(matches!(
        document.node(list).unwrap().kind,
        EventKind::Start(Tag::List { tight: false, .. })
    ));
    assert!(matches!(
        round_trip(document, &MarkdownOptions::default(), true),
        Outcome::Pass
    ));
    // Normalizing keeps the copy of a footnote definition that holds its own binding, so the list
    // is written as its source writes it (#480).
    for source in [
        "1. [^1]: > [^1]: <!--\n\n   -\n",
        "1. [^1]: [^1]: 1. <!--\n\n        [^2]: b\n",
    ] {
        assert_writes(
            source,
            &ParseOptions::default(),
            &MarkdownOptions::default(),
        );
    }
}

/// A loose list that no join between its items can show loose is shown loose by an item that asks
/// for a blank line between its blocks and can have one: the first item here ends in an HTML block
/// that takes the blank line after it, and its only join follows a list that ends in one too, so
/// the second item, which records spread and whose block an edit moved into the first, shows it.
#[test]
fn a_loose_list_is_shown_loose_by_an_item_that_records_spread() {
    for (source, expected) in [
        (
            "- 1. [x]:2\n  <pre\n-\n  ***\n\n  r\n  <pre",
            "- 1. [x]: 2\n     <pre\n  <pre\n- ***\n\n  r\n",
        ),
        (
            "1. - [x]:2\n   <pre\n2.\n   ***\n\n   r\n   <pre",
            "1. - [x]: 2\n     <pre\n   <pre\n2. ***\n\n   r\n",
        ),
        (
            "- 1. [x]:2\n  <pre\n-\n  # h\n\n  r\n  <pre",
            "- 1. [x]: 2\n     <pre\n  <pre\n- # h\n\n  r\n",
        ),
        (
            "- - [x]:2\n  <pre\n-\n  > q\n\n  r\n  <pre",
            "- - [x]: 2\n    <pre\n  <pre\n- > q\n\n  r\n",
        ),
        (
            "- 1. [x]:2\n  <!--\n-\n  ***\n\n  r\n  <pre",
            "- 1. [x]: 2\n     <pre\n  <!--\n- ***\n\n  r\n",
        ),
        (
            "* 1. [x]:2\n  <pre\n*\n  ```\n  c\n  ```\n\n  r\n  <pre",
            "- 1. [x]: 2\n     <pre\n  <pre\n- ```\n  c\n  ```\n\n  r\n",
        ),
    ] {
        let document = Document::parse(source, &ParseOptions::gfm()).unwrap();
        let all: Vec<_> = document.descendants(document.root()).collect();
        let html = *all
            .iter()
            .rev()
            .find(|&&id| {
                matches!(
                    document.node(id).unwrap().kind,
                    EventKind::Html { block: true, .. }
                )
            })
            .unwrap();
        let definition = *all
            .iter()
            .find(|&&id| {
                matches!(
                    document.node(id).unwrap().kind,
                    EventKind::Definition { .. }
                )
            })
            .unwrap();
        let item = document.node(definition).unwrap().parent().unwrap();
        let after = document.node(definition).unwrap().next_sibling();
        let mut editor = document.edit(MarkdownOptions::default());
        editor.attach(item, html, after).unwrap();
        // The commit normalizes the tree, as the round trip does before it writes.
        let document = editor.commit();
        assert!(
            matches!(
                round_trip(document.clone(), &MarkdownOptions::default(), true),
                Outcome::Pass
            ),
            "{:?}",
            source
        );
        assert_eq!(to_markdown(&document).unwrap(), expected, "{:?}", source);
    }
}

/// The blank line that an item asks for after a list that ends in an empty item ends that item, so
/// an HTML block after it can be indented past the item, and is planned so: written as it is, not in
/// an item that starts with a blank line to make room for it.
#[test]
fn html_after_an_empty_item_and_a_blank_line_is_planned_so() {
    for source in ["- -\n\n    <div\n", "- -\n\n    <div>\n"] {
        assert_written(source, source);
    }
}

/// A loose list that no blank line shows loose, which only an edit gives, is written all the same,
/// and reads back tight, as normalizing makes it: one of a definition and a paragraph that starts
/// with inline HTML, which has no spelling but on the line after it (#420), of an item that ends in
/// an HTML block that takes the blank line after it (#273), or of blocks that ask for none. One that
/// a blank line shows stays loose.
#[test]
fn a_loose_list_that_nothing_shows_loose_reads_back_tight() {
    for (source, tight, written) in [
        ("- [x]: /u\n  <x>\n", true, "- [x]: /u\n      <x>\n"),
        (
            "- [x]: /u\n  <x>\n  b\n",
            true,
            "- [x]: /u\n      <x>\n  b\n",
        ),
        ("1. [x]: /u\n   <x>\n", true, "1. [x]: /u\n       <x>\n"),
        ("- <pre>\n- a\n", true, "- <pre>\n- a\n"),
        ("- [x]: /u\n  x\n", true, "- [x]: /u\n  x\n"),
        (
            "- [x]: /u\n  <x>\n- q\n",
            false,
            "- [x]: /u\n      <x>\n\n- q\n",
        ),
    ] {
        let document = Document::parse(source, &ParseOptions::default()).unwrap();
        let list = document.children(document.root()).next().unwrap();
        let kind = document.node(list).unwrap().kind.clone();
        let EventKind::Start(Tag::List { start, .. }) = kind else {
            panic!("{:?} starts with a list", source);
        };
        let loose = EventKind::Start(Tag::List {
            start,
            tight: false,
        });
        // The writer meets the loose list before normalizing in a copy given as events, as an
        // edit, whose commit normalizes, leaves the list as normalizing records it.
        let mut first = true;
        let copy = rebuilt(&document, |event| {
            let list = first && matches!(event, EventKind::Start(Tag::List { .. }));
            first &= !list;
            list.then(|| loose.clone())
        });
        assert_eq!(to_markdown(&copy).unwrap(), written, "{:?}", source);
        let mut editor = document.edit(MarkdownOptions::default());
        editor.set_kind(list, loose.clone()).unwrap();
        let document = editor.commit();
        let expected = if tight { &kind } else { &loose };
        assert_eq!(&document.node(list).unwrap().kind, expected, "{:?}", source);
        assert_eq!(to_markdown(&document).unwrap(), written, "{:?}", source);
        assert!(
            matches!(
                round_trip(document, &MarkdownOptions::default(), true),
                Outcome::Pass
            ),
            "{:?}",
            source
        );
    }
}

/// The tree of `document` given as events to an `AstBuilder`, each event's kind replaced by the
/// one that `replace` gives for it, where it gives one, so that the tree need not be normalized,
/// as an edit's, whose commit normalizes, would be.
fn rebuilt(
    document: &Document<&str>,
    mut replace: impl FnMut(&EventKind<'_>) -> Option<EventKind<'static>>,
) -> Document<String> {
    let mut events = document.events().map(|event| {
        event.map(|mut event| {
            if let Some(kind) = replace(&event.kind) {
                event.kind = kind;
            }
            event
        })
    });
    let mut builder = base_markdown::AstBuilder::with_options(document.parse_options().clone());
    builder.consume(&mut events, usize::MAX).unwrap();
    builder.finish(document.source().to_owned()).unwrap()
}

/// A line ending in text after a complete tag on a paragraph's first line is written `&#xA;`,
/// after which a `www.` literal written bare would not start, as it starts only after whitespace
/// or the start of a line, so a link there is written as a resource, which reads back as the same
/// link (#531). Inserting a list between a definition and the paragraph whose `<a>` was its
/// continuation line, and making the soft break after it text, gives one. A scheme or email
/// literal is written bare only after a boundary, which `;` is not, so those are written as
/// `<…>`, and parsed documents with a `www.` after such a tag keep reading back as they are. With the soft break, which is written
/// as a line ending, the tag is alone on its line, so the paragraph has no spelling there (#609).
#[test]
fn a_www_literal_after_a_tag_alone_on_the_first_line_reads_back() {
    use base_markdown::stream::{EventKind, Tag, Text};
    for (source, written) in [
        (
            "[b]:n\n\t<a>\rwww.x",
            "[b]: n\n\n- i\n\n<a>&#xA;[www.x](https://www.x)\n",
        ),
        ("[b]:n\n\t<a>\rx", "[b]: n\n\n- i\n\n<a>&#xA;x\n"),
        (
            "[b]:n\n\t<a>\rhttps://x.y",
            "[b]: n\n\n- i\n\n<a>&#xA;<https://x.y>\n",
        ),
        ("[b]:n\n\t<a>\rx@y.z", "[b]: n\n\n- i\n\n<a>&#xA;<x@y.z>\n"),
    ] {
        let document =
            Document::parse(source.to_owned(), &base_markdown::ParseOptions::gfm()).unwrap();
        let paragraph = document
            .descendants(document.root())
            .find(|&id| {
                matches!(
                    document.node(id).unwrap().kind,
                    EventKind::Start(Tag::Paragraph)
                )
            })
            .unwrap();
        let root = document.root();
        let mut editor = document.edit(MarkdownOptions::default());
        let list = editor
            .append_child(
                root,
                EventKind::Start(Tag::List {
                    start: None,
                    tight: true,
                }),
            )
            .unwrap();
        let item = editor
            .append_child(
                list,
                EventKind::Start(Tag::Item {
                    checked: None,
                    spread: false,
                }),
            )
            .unwrap();
        let text = editor
            .append_child(item, EventKind::Start(Tag::Paragraph))
            .unwrap();
        editor
            .append_child(text, EventKind::Text(Text::Literal("i")))
            .unwrap();
        editor.attach(root, list, Some(paragraph)).unwrap();
        // The commit normalizes the tree before it is written.
        let document = editor.commit();
        assert_eq!(
            base_markdown::to_markdown(&document).unwrap_err().rule_id,
            "unwritable-node",
            "{:?}",
            source
        );
        let soft_break = document
            .descendants(paragraph)
            .find(|&id| matches!(document.node(id).unwrap().kind, EventKind::SoftBreak(_)))
            .unwrap();
        let mut editor = document.edit(MarkdownOptions::default());
        let line_ending = editor
            .append_child(paragraph, EventKind::Text(Text::Literal("\n")))
            .unwrap();
        editor
            .attach(paragraph, line_ending, Some(soft_break))
            .unwrap();
        editor.detach(soft_break).unwrap();
        // The commit normalizes the tree before it is written.
        let document = editor.commit();
        assert_eq!(
            base_markdown::to_markdown(&document).unwrap(),
            written,
            "{:?}",
            source
        );
        assert!(
            matches!(
                round_trip(document, &Default::default(), true),
                Outcome::Pass
            ),
            "{:?}",
            source
        );
    }
    let unwrap = MarkdownOptions {
        line_wrapping: base_markdown::LineWrapping::Unwrap,
        ..MarkdownOptions::default()
    };
    for source in [
        "<b>&#xA;www.\n",
        "<b>&#xA;www.[l](/u)\n",
        "<b>&#xA;WWW.*e*\n",
        "<b>&#xA;www.`c`\n",
        "> <b>&#xA;www.\n",
        "- </b>&#xA;www. a\n",
        "<b>&#10;www.\n",
        "<b>&#xA;www.x.y\n",
    ] {
        for parse in [
            ParseOptions::gfm(),
            ParseOptions::default(),
            ParseOptions::commonmark(),
        ] {
            for options in [MarkdownOptions::default(), unwrap.clone()] {
                let document = Document::parse(source, &parse).unwrap();
                assert!(
                    matches!(round_trip(document, &options, false), Outcome::Pass),
                    "{:?}",
                    source
                );
            }
        }
    }
}

/// A line ending in text is written `&#xA;` and a soft break as a line ending, so a tag before
/// either reads back with what follows it as it was: before text the tag is not alone on its line,
/// so a paragraph after a definition need not be the definition's continuation, and before a soft
/// break it is, so the paragraph is, as it is parsed (#609). Inline HTML, a soft break and text
/// read back as just that, not as HTML and text `\nx` (`support::fixture::canonical` tells soft
/// breaks and text apart).
#[test]
fn a_tag_before_a_line_ending_reads_back_with_what_follows_it() {
    for (source, written) in [
        ("[b]: n\n    <b>\n    x\n", "[b]: n\n    <b>\nx\n"),
        ("[b]: n\n    <b>&#xA;x\n", "[b]: n\n\n<b>&#xA;x\n"),
        ("[b]: n\n\n<b>&#xA;x\n", "[b]: n\n\n<b>&#xA;x\n"),
        ("# <b>&#xA;x\n", "# <b>&#xA;x\n"),
        ("<b>\nx\n===\n", "<b>\nx\n===\n"),
        (
            "- [x]: /u\n  <x>&#xA;b\n- c\n",
            "- [x]: /u\n  <x>&#xA;b\n- c\n",
        ),
    ] {
        let document = Document::parse(source.to_owned(), &ParseOptions::default()).unwrap();
        let normalized = support::normalized(document.clone());
        assert_eq!(to_markdown(&normalized).unwrap(), written, "{source:?}");
        assert!(
            matches!(
                round_trip(document, &Default::default(), false),
                Outcome::Pass
            ),
            "{:?}",
            source
        );
    }
    // An item that asks for a blank line has one after the definition, which shows its list loose,
    // but where the tag is alone on the paragraph's first line, as before a soft break, which
    // leaves the list to read back tight (#420, 3.1, rule 11).
    for (source, tight, written) in [
        (
            "- [x]: /u\n  <x>&#xA;b\n",
            false,
            "- [x]: /u\n\n  <x>&#xA;b\n",
        ),
        (
            "- [x]: /u\n  <x>\n  b\n",
            true,
            "- [x]: /u\n      <x>\n  b\n",
        ),
    ] {
        let document = Document::parse(source.to_owned(), &ParseOptions::default()).unwrap();
        let list = document.children(document.root()).next().unwrap();
        let item = document.children(list).next().unwrap();
        let mut editor = document.edit(MarkdownOptions::default());
        for (id, kind) in [
            (
                list,
                Tag::List {
                    start: None,
                    tight: false,
                },
            ),
            (
                item,
                Tag::Item {
                    checked: None,
                    spread: true,
                },
            ),
        ] {
            editor.set_kind(id, EventKind::Start(kind)).unwrap();
        }
        // The commit normalizes the tree before it is written.
        let document = editor.commit();
        assert_eq!(to_markdown(&document).unwrap(), written, "{source:?}");
        assert_eq!(
            document.node(list).unwrap().kind,
            EventKind::Start(Tag::List { start: None, tight }),
            "{source:?}"
        );
        assert!(
            matches!(
                round_trip(document, &Default::default(), true),
                Outcome::Pass
            ),
            "{:?}",
            source
        );
    }
}
