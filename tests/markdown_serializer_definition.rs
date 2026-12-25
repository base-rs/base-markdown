// Released under the MIT License.
// Copyright, 2024, by Bnchi.
// Copyright, 2024, by Titus Wormer.
// Copyright, 2026, by Samuel Williams.

mod support;
use base_markdown::markdown::Options;
use base_markdown::stream::{EventKind, Text as EventText};
use pretty_assertions::assert_eq;
use support::fixture::{rejected, Definition, Node};
use support::fixture::{to_markdown as to, to_markdown_with_options as to_md_with_opts};

#[test]
fn defintion() {
    // An empty label does not read back as one, so it is rejected (#192).
    assert!(rejected(
        EventKind::Definition {
            label: EventText::Literal(""),
            destination: EventText::Literal(""),
            title: None,
        },
        false
    ));

    assert_eq!(
        to(&Node::Definition(Definition {
            url: String::new(),
            title: None,
            identifier: String::new(),
            position: None,
            label: Some(String::from("a"))
        }))
        .unwrap(),
        "[a]: <>\n",
        "should support a definition w/ label"
    );

    assert_eq!(
        to(&Node::Definition(Definition {
            url: String::new(),
            title: None,
            identifier: String::new(),
            position: None,
            label: Some(String::from("\\"))
        }))
        .unwrap(),
        "[\\\\]: <>\n",
        "should escape a backslash in `label`"
    );

    assert_eq!(
        to(&Node::Definition(Definition {
            url: String::new(),
            title: None,
            identifier: String::new(),
            position: None,
            label: Some(String::from("["))
        }))
        .unwrap(),
        "[\\[]: <>\n",
        "should escape an opening bracket in `label`"
    );

    assert_eq!(
        to(&Node::Definition(Definition {
            url: String::new(),
            title: None,
            identifier: String::new(),
            position: None,
            label: Some(String::from("]"))
        }))
        .unwrap(),
        "[\\]]: <>\n",
        "should escape a closing bracket in `label`"
    );

    assert_eq!(
        to(&Node::Definition(Definition {
            url: String::new(),
            title: None,
            identifier: String::from("a"),
            position: None,
            label: None
        }))
        .unwrap(),
        "[a]: <>\n",
        "should support a definition w/ identifier"
    );

    assert_eq!(
        to(&Node::Definition(Definition {
            url: String::new(),
            title: None,
            identifier: String::from(r"\\"),
            position: None,
            label: None
        }))
        .unwrap(),
        "[\\\\]: <>\n",
        "should escape a backslash in `identifier`"
    );

    assert_eq!(
        to(&Node::Definition(Definition {
            url: String::new(),
            title: None,
            identifier: String::from("["),
            position: None,
            label: None
        }))
        .unwrap(),
        "[\\[]: <>\n",
        "should escape an opening bracket in `identifier`"
    );

    assert_eq!(
        to(&Node::Definition(Definition {
            url: String::new(),
            title: None,
            identifier: String::from("]"),
            position: None,
            label: None
        }))
        .unwrap(),
        "[\\]]: <>\n",
        "should escape a closing bracket in `identifier`"
    );

    assert_eq!(
        to(&Node::Definition(Definition {
            url: String::from("b"),
            title: None,
            identifier: String::from("a"),
            position: None,
            label: None
        }))
        .unwrap(),
        "[a]: b\n",
        "should support a definition w/ url"
    );

    assert_eq!(
        to(&Node::Definition(Definition {
            url: String::from("b c"),
            title: None,
            identifier: String::from("a"),
            position: None,
            label: None
        }))
        .unwrap(),
        "[a]: <b c>\n",
        "should support a definition w/ enclosed url w/ whitespace in url"
    );

    assert_eq!(
        to(&Node::Definition(Definition {
            url: String::from("b <c"),
            title: None,
            identifier: String::from("a"),
            position: None,
            label: None
        }))
        .unwrap(),
        "[a]: <b \\<c>\n",
        "should escape an opening angle bracket in `url` in an enclosed url"
    );

    assert_eq!(
        to(&Node::Definition(Definition {
            url: String::from("b >c"),
            title: None,
            identifier: String::from("a"),
            position: None,
            label: None
        }))
        .unwrap(),
        "[a]: <b \\>c>\n",
        "should escape a closing angle bracket in `url` in an enclosed url"
    );

    assert_eq!(
        to(&Node::Definition(Definition {
            url: String::from("b \\.c"),
            title: None,
            identifier: String::from("a"),
            position: None,
            label: None
        }))
        .unwrap(),
        "[a]: <b \\\\.c>\n",
        "should escape a backslash in `url` in an enclosed url"
    );

    assert_eq!(
        to(&Node::Definition(Definition {
            url: String::from("b\nc"),
            title: None,
            identifier: String::from("a"),
            position: None,
            label: None
        }))
        .unwrap(),
        "[a]: <b&#xA;c>\n",
        "should encode a line ending in `url` in an enclosed url"
    );

    assert_eq!(
        to(&Node::Definition(Definition {
            url: String::from("\x0C"),
            title: None,
            identifier: String::from("a"),
            position: None,
            label: None
        }))
        .unwrap(),
        "[a]: <\x0C>\n",
        "should encode a line ending in `url` in an enclosed url"
    );

    assert_eq!(
        to(&Node::Definition(Definition {
            url: String::from("b(c"),
            title: None,
            identifier: String::from("a"),
            position: None,
            label: None
        }))
        .unwrap(),
        "[a]: b\\(c\n",
        "should escape an opening paren in `url` in a raw url"
    );

    assert_eq!(
        to(&Node::Definition(Definition {
            url: String::from("b)c"),
            title: None,
            identifier: String::from("a"),
            position: None,
            label: None
        }))
        .unwrap(),
        "[a]: b\\)c\n",
        "should escape a closing paren in `url` in a raw url"
    );

    assert_eq!(
        to(&Node::Definition(Definition {
            url: String::from("b\\?c"),
            title: None,
            identifier: String::from("a"),
            position: None,
            label: None
        }))
        .unwrap(),
        "[a]: b\\\\?c\n",
        "should escape a backslash in `url` in a raw url"
    );

    assert_eq!(
        to(&Node::Definition(Definition {
            url: String::new(),
            title: String::from("b").into(),
            identifier: String::from("a"),
            position: None,
            label: None
        }))
        .unwrap(),
        "[a]: <> \"b\"\n",
        "should support a definition w/ title"
    );

    assert_eq!(
        to(&Node::Definition(Definition {
            url: String::from("b"),
            title: String::from("c").into(),
            identifier: String::from("a"),
            position: None,
            label: None
        }))
        .unwrap(),
        "[a]: b \"c\"\n",
        "should support a definition w/ url & title"
    );

    assert_eq!(
        to(&Node::Definition(Definition {
            url: String::new(),
            title: String::from("\"").into(),
            identifier: String::from("a"),
            position: None,
            label: None
        }))
        .unwrap(),
        "[a]: <> \"\\\"\"\n",
        "should escape a quote in `title` in a title"
    );

    assert_eq!(
        to(&Node::Definition(Definition {
            url: String::new(),
            title: String::from("\\").into(),
            identifier: String::from("a"),
            position: None,
            label: None
        }))
        .unwrap(),
        "[a]: <> \"\\\\\"\n",
        "should escape a backslash in `title` in a title"
    );

    assert_eq!(
        to_md_with_opts(
            &Node::Definition(Definition {
                url: String::new(),
                title: String::from("b").into(),
                identifier: String::from("a"),
                position: None,
                label: None
            }),
            &Options {
                quote: '\'',
                ..Default::default()
            }
        )
        .unwrap(),
        "[a]: <> 'b'\n",
        "should support a definition w/ title when `quote: \"\'\"`"
    );

    assert_eq!(
        to_md_with_opts(
            &Node::Definition(Definition {
                url: String::new(),
                title: String::from("'").into(),
                identifier: String::from("a"),
                position: None,
                label: None
            }),
            &Options {
                quote: '\'',
                ..Default::default()
            }
        )
        .unwrap(),
        "[a]: <> '\\''\n",
        "should escape a quote in `title` in a title when `quote: \"\'\"`"
    );
}

#[test]
fn title_lines_shaped_like_delimiter_rows_are_escaped() {
    use base_markdown::{Document, MarkdownOptions, ParseOptions};
    use support::round_trip::{round_trip, Outcome};
    // A line of a title that would be a delimiter row under the line before it would read back
    // as a table, whose head is that line, so its first character is escaped (#264).
    for (source, expected) in [
        (
            "[d]: /d \"|\n\\| - |\n|\"\n\n[d]\n",
            "[d]: /d \"|\n\\| - |\n|\"\n\n[d]\n",
        ),
        // An escaped line is the head the next line is judged under.
        (
            "[d]: /d \"|\n\\| - |\n\\| - |\n\\:-\n\"\n\n[d]\n",
            "[d]: /d \"|\n\\| - |\n\\| - |\n\\:-\n\"\n\n[d]\n",
        ),
        (
            "[d]: /d '&#xA;\\|-|\n'\n\n[d]\n",
            "[d]: /d \"\n\\|-|\n\"\n\n[d]\n",
        ),
        // In an item and in a block quote.
        (
            "- [d]: /d '|\n  | \\- |\n  |'\n- z\n",
            "- [d]: /d \"|\n  \\| - |\n  |\"\n- z\n",
        ),
        (
            "> [d]: /d \"|\n> \\| - |\n> |\"\n>\n> [d]\n",
            "> [d]: /d \"|\n> \\| - |\n> |\"\n>\n> [d]\n",
        ),
        // A line with another count of cells than the one before it, or no `-`, starts no table.
        (
            "[d]: /d \"a|b\n| - |\n|\"\n\n[d]\n",
            "[d]: /d \"a|b\n| - |\n|\"\n\n[d]\n",
        ),
        (
            "[d]: /d \"|\n| a |\n|\"\n\n[d]\n",
            "[d]: /d \"|\n| a |\n|\"\n\n[d]\n",
        ),
    ] {
        for options in [ParseOptions::default(), ParseOptions::gfm()] {
            let mut document = Document::parse(source, &options).unwrap();
            document.normalize();
            assert_eq!(
                support::fixture::to_markdown(&document).unwrap(),
                expected,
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
    // The last line of a definition that a paragraph follows on the next line is its head, read
    // without the marker of an item or the label of a footnote before it, whose `|` added a cell,
    // so `|-|`, which reads back as a delimiter row under `[c]: /u`, was not escaped (#611).
    let source = "x[^a|b]\n\n[^a|b]: - [c]: /u\n      \\|-|\n";
    let mut document = Document::parse(source, &ParseOptions::gfm()).unwrap();
    document.normalize();
    assert_eq!(support::fixture::to_markdown(&document).unwrap(), source);
    assert!(matches!(
        round_trip(document, &MarkdownOptions::default(), false),
        Outcome::Pass
    ));
    // Without tables, no line is.
    let source = "[d]: /d \"|\n| - |\n|\"\n\n[d]\n";
    let mut document = Document::parse(source, &ParseOptions::commonmark()).unwrap();
    document.normalize();
    assert_eq!(support::fixture::to_markdown(&document).unwrap(), source);
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn escaping_title_lines_shaped_like_delimiter_rows_is_linear() {
    use base_markdown::{Document, ParseOptions};
    use support::linear::{assert_linear, timed};
    // Each line of the title is judged once, under the line before it, as written (#264).
    assert_linear("title lines shaped like delimiter rows", 1 << 7, |count| {
        let source = format!("[d]: /d \"|{}\n\"\n\n[d]\n", "\n\\| - |".repeat(count));
        let mut document = Document::parse(source, &ParseOptions::default()).unwrap();
        document.normalize();
        timed(|| {
            base_markdown::to_markdown(&document).unwrap();
        })
    });
}

#[test]
fn ampersands_that_would_start_a_reference_are_escaped() {
    use base_markdown::{Document, MarkdownOptions, ParseOptions};
    use support::round_trip::{round_trip, Outcome};
    // A destination or title decodes character references as text does, so an `&` that starts
    // one that the parser decodes is escaped there too (#368). A link's are escaped as text's
    // are, as phrasing holds them.
    for (source, written) in [
        ("[x]: \\&#10;\n\n[x]\n", "[x]: \\&#10;\n\n[x]\n"),
        (
            "[x]: /u \"\\&#10;\"\n\n[x]\n",
            "[x]: /u \"\\&#10;\"\n\n[x]\n",
        ),
        (
            "[x]: /u '\\&copy;'\n\n[x]\n",
            "[x]: /u \"\\&copy;\"\n\n[x]\n",
        ),
        ("[x]: <a b\\&amp;>\n\n[x]\n", "[x]: <a b\\&amp;>\n\n[x]\n"),
        // An `&` that starts no reference that the parser decodes is written as it is.
        ("[x]: /a&#x26;b\n\n[x]\n", "[x]: /a&b\n\n[x]\n"),
        (
            "[x]: /?a=1&b=2&copy \"a & b &c; \\&amp;\"\n\n[x]\n",
            "[x]: /?a=1&b=2&copy \"a & b &c; \\&amp;\"\n\n[x]\n",
        ),
        ("[x](\\&#10; \"\\&amp;\")\n", "[x](\\&#10; \"\\&amp;\")\n"),
    ] {
        for options in [
            ParseOptions::default(),
            ParseOptions::gfm(),
            ParseOptions::commonmark(),
        ] {
            let mut document = Document::parse(source, &options).unwrap();
            document.normalize();
            assert_eq!(
                support::fixture::to_markdown(&document).unwrap(),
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
