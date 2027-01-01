// Released under the MIT License.
// Copyright, 2026-2027, by Samuel Williams.

//! Line endings in text, which are written as they are, but as character references where a raw
//! line ending would change what reads back: a second one in a row, which is a blank line, one
//! right after a hard break, which writes its own, one at either edge of a block, and one in a
//! table cell or an ATX heading, which are one line. A CR is written as a reference too, as output
//! line endings would turn it into LF. Parsed values store LF for every source line ending, so a CR
//! in a value comes from a character reference.

#[path = "helpers/markdown_serializer_line_ending.rs"]
mod helpers;
mod support;
use helpers::{assert_round_trip, assert_source};

use base_markdown::stream::Target;
use base_markdown::{
    markdown::to_markdown,
    stream::{EventKind, Tag, Text as Value},
    Document, ParseOptions,
};
use pretty_assertions::assert_eq;
use support::fixture::{
    canonical, AlignKind, Break, Node, Paragraph, Root, Table, TableCell, TableRow, Text,
};
use support::linear::{assert_linear, timed};
use support::session::Read;

fn text(value: &str) -> Node {
    Node::Text(Text {
        value: value.into(),
        position: None,
    })
}

fn paragraph(children: Vec<Node>) -> Node {
    Node::Paragraph(Paragraph {
        children,
        position: None,
    })
}

fn hard_break() -> Node {
    Node::Break(Break { position: None })
}

fn table(rows: Vec<Vec<&str>>) -> Node {
    let columns = rows[0].len();
    Node::Table(Table {
        children: rows
            .into_iter()
            .map(|row| {
                Node::TableRow(TableRow {
                    children: row
                        .into_iter()
                        .map(|value| {
                            Node::TableCell(TableCell {
                                children: vec![text(value)],
                                position: None,
                            })
                        })
                        .collect(),
                    position: None,
                })
            })
            .collect(),
        position: None,
        align: vec![AlignKind::None; columns],
    })
}

fn assert_tree(node: Node, expected: &str) {
    let label = format!("{node:?}");
    assert_round_trip(node.document(), expected, &label);
}

#[test]
fn issue_repros_round_trip() {
    for (source, expected) in [
        // #112.
        ("a&#xA;&#xA;b", "a\n&#xA;b\n"),
        ("a &#xA;&#xA; b", "a&#x20;\n&#xA; b\n"),
        ("x ~~a &#xA;&#xA; b~~", "x ~~a&#x20;\n&#xA; b~~\n"),
        // Normalizing moves the whitespace out of the strikethrough, and the serializer writes the
        // space next to its closing run as it is, before a line ending written as a reference.
        (
            "x ~~a ~~&#xA;&#xA;~~&#x20;&#xA;~~",
            "x ~~a~~ &#xA;\n&#x20;&#xA;\n",
        ),
        ("a&#xA;", "a&#xA;\n"),
        ("&#xA;a", "&#xA;a\n"),
        ("*a*&#xA;", "*a*&#xA;\n"),
        // A line ending at the end of a heading is written as a reference, and the heading ATX.
        ("# a&#xA;", "# a&#xA;\n"),
        ("- [ ] a&#xA;", "- [ ] a&#xA;\n"),
        // #116.
        ("| a&#xA;b |\n| - |", "| a&#xA;b |\n| --- |\n"),
        ("| a |\n| - |\n| a&#xA;b |", "| a |\n| --- |\n| a&#xA;b |\n"),
        ("a\\\n&#xA;b", "a\\\n&#xA;b\n"),
    ] {
        assert_source(source, expected);
    }
}

#[test]
fn line_endings_in_text_in_a_row_alternate_with_references() {
    for (source, expected) in [
        ("a&#xA;&#xA;&#xA;b", "a\n&#xA;\nb\n"),
        ("a&#xA;&#xA;&#xA;&#xA;b", "a\n&#xA;\n&#xA;b\n"),
        ("a&#xA;&#xA;&#xA;&#xA;&#xA;b", "a\n&#xA;\n&#xA;\nb\n"),
        ("a&#xA;&#xA;", "a\n&#xA;\n"),
        ("a&#xA;&#xA;&#xA;", "a\n&#xA;&#xA;\n"),
        // Raw line endings in the source are text too, which reads back the same.
        ("a\n&#xA;\nb", "a\n&#xA;\nb\n"),
        ("a&#xA;\nb", "a\n&#xA;b\n"),
        ("a\n&#xA;b", "a\n&#xA;b\n"),
        // A backslash before an encoded line ending is escaped once.
        ("a\\\\&#xA;", "a\\\\&#xA;\n"),
        ("a\\\\&#xA;&#xA;b", "a\\\\\n&#xA;b\n"),
    ] {
        assert_source(source, expected);
    }
}

#[test]
fn line_endings_in_containers_and_phrasing() {
    for (source, expected) in [
        // At the start of a paragraph after a block boundary.
        ("p\n\n&#xA;a", "p\n\n&#xA;a\n"),
        ("- &#xA;a", "- &#xA;a\n"),
        ("> &#xA;a", "> &#xA;a\n"),
        // A setext heading with a line ending inside it stays setext, and one with a line ending
        // only at its end is written ATX.
        ("a&#xA;&#xA;b\n===", "a\n&#xA;b\n======\n"),
        ("a&#xA;\n===", "# a&#xA;\n"),
        // In containers.
        ("- a&#xA;&#xA;b", "- a\n  &#xA;b\n"),
        ("1. a&#xA;&#xA;&#xA;b", "1. a\n   &#xA;\n   b\n"),
        ("> a&#xA;&#xA;b", "> a\n> &#xA;b\n"),
        ("> - a&#xA;&#xA;b", "> - a\n>   &#xA;b\n"),
        ("- [ ] a&#xA;&#xA;", "- [ ] a\n  &#xA;\n"),
        // Links, image text and attention in the middle of a paragraph.
        ("x [a&#xA;&#xA;b](u) y", "x [a\n&#xA;b](u) y\n"),
        // In image text too, where the alternative text renders each as a space (#483).
        ("x ![a&#xA;&#xA;b](u) y", "x ![a\n&#xA;b](u) y\n"),
        ("x *a&#xA;&#xA;b* y", "x *a\n&#xA;b* y\n"),
        ("x **a&#xA;&#xA;b** y", "x **a\n&#xA;b** y\n"),
        ("x *a\\\n&#xA;b*", "x *a\\\n&#xA;b*\n"),
        ("*a*\\\n&#xA;b", "*a*\\\n&#xA;b\n"),
        ("a\\\n&#xA;&#xA;b", "a\\\n&#xA;\nb\n"),
        // Table cells.
        (
            "| a | b&#xA;&#xA; |\n| - | - |",
            "| a | b&#xA;&#xA; |\n| --- | --- |\n",
        ),
        (
            "| a | b&#xA;&#xA;c |\n| - | - |",
            "| a | b&#xA;&#xA;c |\n| --- | --- |\n",
        ),
        ("| a\\\\&#xA;b |\n| - |", "| a\\\\&#xA;b |\n| --- |\n"),
    ] {
        assert_source(source, expected);
    }
}

#[test]
fn carriage_returns_are_encoded() {
    // Output line endings are LF, so a CR in text is written as a reference, as its LF is.
    for (source, expected) in [
        ("a&#xD;&#xA;&#xD;&#xA;b", "a&#xD;\n&#xD;\nb\n"),
        ("a&#xD;&#xA;b", "a&#xD;\nb\n"),
        ("a&#xA;&#xD;&#xA;b", "a\n&#xD;\nb\n"),
        ("a&#xD;&#xD;b", "a&#xD;&#xD;b\n"),
        ("a&#xA;&#xD;b", "a\n&#xD;b\n"),
        ("a&#xD;&#xA;&#xA;b", "a&#xD;\n&#xA;b\n"),
        ("a&#xD;", "a&#xD;\n"),
        ("a&#xD;&#xA;", "a&#xD;&#xA;\n"),
        ("&#xD;a&#xD;", "&#xD;a&#xD;\n"),
        ("a\\\n&#xD;b", "a\\\n&#xD;b\n"),
        ("a\\\n&#xD;&#xA;b", "a\\\n&#xD;\nb\n"),
        ("| a&#xD;&#xA;b |\n| - |", "| a&#xD;&#xA;b |\n| --- |\n"),
        ("- a&#xD;&#xA;&#xD;&#xA;b", "- a&#xD;\n  &#xD;\n  b\n"),
    ] {
        assert_source(source, expected);
    }
}

#[test]
fn constructed_trees_round_trip() {
    // The hard break writes its own line ending, so a line ending in text after it is written
    // `&#xA;`, as two would make a blank line.
    assert_tree(
        paragraph(vec![text("a"), hard_break(), text("\nb")]),
        "a\\\n&#xA;b\n",
    );
    assert_tree(
        paragraph(vec![text("a"), hard_break(), text("\r\nb")]),
        "a\\\n&#xD;\nb\n",
    );
    assert_tree(paragraph(vec![text("a\n\nb")]), "a\n&#xA;b\n");
    assert_tree(paragraph(vec![text("a\r\n\r\nb")]), "a&#xD;\n&#xD;\nb\n");
    assert_tree(
        Node::Root(Root {
            children: vec![table(vec![vec!["a\nb", "c"], vec!["d", "e\r\nf"]])],
            position: None,
        }),
        "| a&#xA;b | c |\n| --- | --- |\n| d | e&#xD;&#xA;f |\n",
    );
}

#[test]
fn line_starts_after_an_escaped_line_start_are_escaped() {
    // A line ending in text is written as it is, and still starts a line after a marker that is
    // escaped before it, so the marker after it is judged and escaped too, as it is in a title,
    // whose line endings are written as they are (#348).
    for (source, expected) in [
        // A list that would interrupt the paragraph.
        ("\\-\n\\- a", "\\-\n\\- a\n"),
        ("\\+\n\\+ a", "\\+\n\\+ a\n"),
        ("\\*\n\\* a", "\\*\n\\* a\n"),
        ("1\\.\n1\\. a", "1\\.\n1\\. a\n"),
        // A setext underline.
        ("\\-\n\\---", "\\-\n\\---\n"),
        ("\\-\n\\-", "\\-\n\\-\n"),
        ("1\\.\n2\\. a", "1\\.\n2\\. a\n"),
        ("\\-\n\\-\n\\-\n\\- a", "\\-\n\\-\n\\-\n\\- a\n"),
        // In containers.
        ("> \\-\n> \\- a", "> \\-\n> \\- a\n"),
        ("- \\-\n  \\- a", "- \\-\n  \\- a\n"),
        // In a title, which a list would end.
        (
            "[d]: /d \"a&#xA;-&#xA;- a\"\n\n[d]",
            "[d]: /d \"a\n\\-\n\\- a\"\n\n[d]\n",
        ),
        // Text.
        ("-&#xA;- a", "\\-\n\\- a\n"),
        ("1.&#xA;1. a", "1\\.\n1\\. a\n"),
        ("-&#xA;---", "\\-\n\\---\n"),
    ] {
        assert_source(source, expected);
    }
}

/// The values of `kind` that hold content, which excludes a separator, the line ending the HTML
/// renderer writes between blocks.
fn values<'a>(kind: &'a EventKind<'a>) -> Vec<&'a Value<'a>> {
    match kind {
        EventKind::Text(value)
        | EventKind::Html { value, .. }
        | EventKind::FootnoteReference {
            identifier: value, ..
        }
        | EventKind::Start(Tag::FootnoteDefinition {
            identifier: value, ..
        }) => vec![value],
        EventKind::Code { value, language }
        | EventKind::CodeBlock {
            value,
            info: language,
            ..
        } => IntoIterator::into_iter([Some(value), language.as_ref()])
            .flatten()
            .collect(),
        EventKind::Start(Tag::Link(target) | Tag::Image(target)) => match target.destination() {
            Some((destination, title)) => IntoIterator::into_iter([Some(destination), title])
                .flatten()
                .collect(),
            None => Vec::new(),
        },
        EventKind::Definition {
            label,
            destination,
            title,
        } => IntoIterator::into_iter([Some(label), Some(destination), title.as_ref()])
            .flatten()
            .collect(),
        _ => Vec::new(),
    }
}

/// A document with every kind of value that can span lines, one line per item.
const RICH: &[&str] = &[
    "---",
    "title: a",
    "---",
    "",
    "# a",
    "",
    "b",
    "c  ",
    "d\\",
    "e [f",
    "g] ![h",
    "i](u \"j",
    "k\") [l](u 'm",
    "n') `o",
    "p` <span",
    "q> $r",
    "s$ [^t",
    "u]",
    "",
    "> v",
    "> w",
    "",
    "- x",
    "  y",
    "",
    "```js",
    "z",
    "",
    "```",
    "",
    "    indented",
    "    code",
    "",
    "<div>",
    "html",
    "</div>",
    "",
    "| a |",
    "| - |",
    "| b |",
    "",
    "[f",
    "g]: /d \"title",
    "line\"",
    "",
    "[^t",
    "u]: note",
    "",
];

#[test]
fn source_line_endings_are_stored_as_line_feeds() {
    let source = RICH;
    let options = ParseOptions::default();
    let parse =
        |ending: &str| support::normalized(Document::parse(source.join(ending), &options).unwrap());
    let expected = to_markdown(&parse("\n")).unwrap();
    // The shortcut reference, whose label has a line ending, stays a shortcut.
    assert!(expected.contains("e [f\ng] ![h"), "{}", expected);
    for ending in ["\r\n", "\r"] {
        let document = parse(ending);
        for event in document.events() {
            let event = event.unwrap();
            for value in values(&event.kind) {
                let value = value.resolve(document.source()).unwrap();
                assert!(
                    !value.contains('\r'),
                    "{:?}: {:?} in {:?}",
                    ending,
                    value,
                    event.kind
                );
            }
        }
        let output = to_markdown(&document).unwrap();
        assert_eq!(output, expected, "{:?}", ending);
        assert!(!output.contains("&#xD;"), "{:?}", ending);
        assert_eq!(
            canonical(&document),
            canonical(&parse("\n")),
            "{:?}",
            ending
        );
    }
}

#[test]
fn carriage_return_references_round_trip_in_text_and_titles() {
    for (source, expected) in [
        ("a&#xD;b", "a&#xD;b\n"),
        ("[a](u \"t&#xD;\")", "[a](u \"t&#xD;\")\n"),
        ("![a&#xD;b](u 't&#xD;')", "![a&#xD;b](u \"t&#xD;\")\n"),
        ("[a]: u \"t&#xD;\"\n\n[a]", "[a]: u \"t&#xD;\"\n\n[a]\n"),
        ("[a]: u \"t&#xD;\"\r\n\r\n[a]", "[a]: u \"t&#xD;\"\n\n[a]\n"),
        ("# a&#xD;b", "# a&#xD;b\n"),
    ] {
        assert_source(source, expected);
    }
    // Unwrapping line endings keeps a CR, which is not a line ending in a value.
    assert_eq!(
        base_markdown::normalize_markdown("a&#xD;\r\nb").unwrap(),
        "a&#xD; b\n"
    );
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn encoding_line_endings_is_linear() {
    let options = ParseOptions::default();
    type Build = fn(usize) -> String;
    // Whether a line ending is followed only by the end of the text is decided without scanning the rest, each cell of a wide table is written without scanning back to the start of its line, and each line that starts with a marker is judged once, whatever the line before it starts with (#348).
    let cases: [(&str, Build); 4] = [
        ("consecutive line endings", |count| {
            format!("a{}b\n", "&#xA;".repeat(count))
        }),
        ("line starts after escaped line starts", |count| {
            format!("{}a\n", "-&#xA;+&#xA;10.&#xA;".repeat(count))
        }),
        ("indented line starts in a title", |count| {
            format!(
                "[d]: /d \"a{}\"\n\n[d]\n",
                "&#xA; - &#xA;  10.".repeat(count)
            )
        }),
        ("table cells", |count| {
            format!(
                "{}|\n{}|\n{}|\n",
                "| a ".repeat(count),
                "| - ".repeat(count),
                "| &#xA;a&#xA;&#xA;b&#xA; ".repeat(count)
            )
        }),
    ];
    for (label, build) in cases {
        assert_linear(label, 1 << 7, |count| {
            let document = support::normalized(Document::parse(build(count), &options).unwrap());
            timed(|| {
                to_markdown(&document).unwrap();
            })
        });
    }
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn placing_line_endings_beside_whitespace_at_the_edges_of_attention_is_linear() {
    let options = ParseOptions::gfm();
    type Build = fn(usize) -> String;
    // In a tree as parsed, each line ending of a run is text of its own, and which of them are written as they are depends on whether spaces or tabs at the edges of attention are beside the run, which is learned once for each of the siblings (`State::line_before_line`). Two spaces at the end cannot be written, so that tree is refused, after the same walks.
    let cases: [(&str, Build); 4] = [
        ("before a space that ends attention", |count| {
            format!("*a{}\n&#x20;*\n", "&#xA;".repeat(count))
        }),
        ("after a space that starts attention", |count| {
            format!("*&#x20;\n{}a*\n", "&#xA;".repeat(count))
        }),
        ("between spaces at both edges", |count| {
            format!("*&#x20;\n{}\n&#x20;*\n", "&#xA;".repeat(count))
        }),
        ("before many spaces that end attention", |count| {
            format!("*a{}\n{}*\n", "&#xA;".repeat(count), "&#x20;".repeat(count))
        }),
    ];
    for (label, build) in cases {
        assert_linear(label, 1 << 9, |count| {
            let document = Document::parse(build(count), &options).unwrap();
            timed(|| {
                let _ = to_markdown(&document);
            })
        });
    }
}

/// The parser stores each line ending in a label as LF, and a label is written as it is, so a
/// constructed label with a carriage return is rejected rather than written with it (#192).
#[test]
fn carriage_returns_in_constructed_labels_are_rejected() {
    use base_markdown::{stream::StreamError, ReferenceKind};
    for label in ["l\rm", "l\r\nm", "\\\r", "\rl\r"] {
        let document = Document::parse(String::new(), &ParseOptions::default()).unwrap();
        document.edit(Default::default(), |mut editor| {
            let root = editor.root_id();
            let paragraph = editor
                .append_child(root, EventKind::Start(Tag::Paragraph))
                .unwrap();
            let link = editor
                .append_child(
                    paragraph,
                    EventKind::Start(Tag::Link(Target::Resource {
                        destination: Value::Literal("/u"),
                        title: None,
                    })),
                )
                .unwrap();
            assert!(matches!(
                support::fixture::set_reference(
                    &mut editor,
                    link,
                    ReferenceKind::Full,
                    Value::Value(label.to_string().into()),
                ),
                Err(StreamError::InvalidValue)
            ));
            assert!(matches!(
                editor.append_child(
                    root,
                    EventKind::Definition {
                        label: Value::Value(label.to_string().into()),
                        destination: Value::Literal("/u"),
                        title: None,
                    },
                ),
                Err(StreamError::InvalidValue)
            ));
        });
    }
}

#[test]
fn html_line_endings_are_line_feeds_whichever_the_source_used() {
    let mut options = base_markdown::Options::gfm();
    options.parse = ParseOptions::default();
    options.compile.allow_dangerous_html = true;
    // Also end without a final line ending, after indented code and after a paragraph.
    for lines in [
        RICH,
        &RICH[..RICH.len() - 1],
        &["    a", "    b"],
        &["a", "b"],
    ] {
        let render = |ending: &str| {
            let source = lines.join(ending);
            let html = base_markdown::to_html_with_options(&source, &options);
            let mut events = String::new();
            base_markdown::render_events(
                &source,
                base_markdown::EventParser::new(&source, &options.parse),
                &options.compile,
                &mut events,
            )
            .unwrap();
            assert_eq!(events, html, "{:?}", source);
            let mut arena = String::new();
            Document::parse(source.as_str(), &options.parse)
                .unwrap()
                .render_html(&options.compile, &mut arena)
                .unwrap();
            assert_eq!(arena, html, "{:?}", source);
            html
        };
        let expected = render("\n");
        assert!(!expected.contains('\r'), "{:?}", expected);
        for ending in ["\r\n", "\r"] {
            assert_eq!(render(ending), expected, "{:?}", ending);
        }
    }
}

#[test]
fn encodes_a_line_ending_in_text_after_one_that_starts_a_task_paragraph() {
    use base_markdown::{Document, MarkdownOptions, ParseOptions};
    use support::round_trip::{round_trip, Outcome};
    // A line ending in text first in a task item's paragraph is written as it is, and ends the line
    // that holds the checkbox, which is not blank, so a second one right after it would make a
    // blank line (#369). It is written as a reference, as any second one is, after which no line
    // starts.
    for (source, written) in [
        ("- [ ]\n&#xA;> a\n", "- [ ]\n  &#xA;> a\n"),
        ("- [ ]\n&#xA;a\n", "- [ ]\n  &#xA;a\n"),
        ("- [x]\n&#10;- b\n", "- [x]\n  &#xA;- b\n"),
        (
            "> 1. [ ]\n>    &#xA;&#xA;a\n",
            "> 1. [ ]\n>    &#xA;\n>    a\n",
        ),
        // A line that is not the checkbox's is judged as any other.
        ("- [ ]\n  1\\. a\n", "- [ ]\n  1\\. a\n"),
    ] {
        for parse in [ParseOptions::default(), ParseOptions::gfm()] {
            let document = Document::parse(source, &parse).unwrap();
            let normalized = support::normalized(document.clone());
            assert_eq!(
                support::fixture::to_markdown(&normalized).unwrap(),
                written,
                "{:?}",
                source
            );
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
}
