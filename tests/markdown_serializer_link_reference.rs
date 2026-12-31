// Released under the MIT License.
// Copyright, 2024, by Bnchi.
// Copyright, 2024, by Titus Wormer.
// Copyright, 2026-2027, by Samuel Williams.

#[path = "helpers/markdown_serializer_link_reference.rs"]
mod helpers;
mod support;
use helpers::{assert_round_trip, by_definitions};
use support::session::{commit_unchanged, Read, Tree};

use base_markdown::stream::Target;
use base_markdown::stream::{EventKind, Tag, Text as EventText};
use base_markdown::{Document, LineWrapping, MarkdownOptions, ParseOptions};
use pretty_assertions::assert_eq;
use support::fixture::canonical;
use support::fixture::rejected;
use support::fixture::ReplaceChildren;
use support::fixture::{to_markdown, to_markdown_with_options};

#[test]
fn reference_before_colon_round_trip() {
    for (source, expected) in [
        // A shortcut or footnote reference that starts a paragraph would read as a definition's
        // label before `:` (#122).
        ("[r]\\://a.b\n\n[r]: /u", "[r]\\://a.b\n\n[r]: /u\n"),
        ("[r]\\: x\n\n[r]: /u", "[r]\\: x\n\n[r]: /u\n"),
        ("[r]\\::x\n\n[r]: /u", "[r]\\::x\n\n[r]: /u\n"),
        ("[*r*]\\:x\n\n[*r*]: /u", "[*r*]\\:x\n\n[*r*]: /u\n"),
        ("[a\\]b]\\:x\n\n[a\\]b]: /u", "[a\\]b]\\:x\n\n[a\\]b]: /u\n"),
        // `[^1]:` always starts a footnote definition.
        ("[^1]\\: x\n\n[^1]: n", "[^1]\\: x\n\n[^1]: n\n"),
        ("[^1]\\:x\n\n[^1]: n", "[^1]\\:x\n\n[^1]: n\n"),
        ("[^1]\\: a b\n\n[^1]: n", "[^1]\\: a b\n\n[^1]: n\n"),
        // The destination or title can come from later children.
        (
            "[r]\\: <https://a.b>\n\n[r]: /u",
            "[r]\\: <https://a.b>\n\n[r]: /u\n",
        ),
        ("[r]\\: `x`\n\n[r]: /u", "[r]\\: `x`\n\n[r]: /u\n"),
        ("[r]\\: [a](u)\n\n[r]: /u", "[r]\\: [a](u)\n\n[r]: /u\n"),
        ("[r]\\: x [a](u)\n\n[r]: /u", "[r]: x [a](u)\n\n[r]: /u\n"),
        ("[r]\\: x \"t\"\n\n[r]: /u", "[r]\\: x \"t\"\n\n[r]: /u\n"),
        ("[r]\\:\nx\n\n[r]: /u", "[r]\\:\nx\n\n[r]: /u\n"),
        ("[r]\\: x\ny\n\n[r]: /u", "[r]\\: x\ny\n\n[r]: /u\n"),
        ("[r]\\: <a\n\n[r]: /u", "[r]\\: \\<a\n\n[r]: /u\n"),
        // A `[r]:` without a destination, followed on its line only by a title, is not a definition,
        // so it is written as it is.
        ("[r]\\: a b\n\n[r]: /u", "[r]: a b\n\n[r]: /u\n"),
        ("[r]\\: x \"t\" y\n\n[r]: /u", "[r]: x \"t\" y\n\n[r]: /u\n"),
        ("[r]\\: x *\"t\"*\n\n[r]: /u", "[r]: x *\"t\"*\n\n[r]: /u\n"),
        ("[r]\\:\n\n[r]: /u", "[r]:\n\n[r]: /u\n"),
        ("[r]\\: a)\n\n[r]: /u", "[r]: a)\n\n[r]: /u\n"),
        ("- [r]\\: a b\n\n[r]: /u", "- [r]: a b\n\n[r]: /u\n"),
        // Indentation is not written, and containers start a line.
        ("   [r]\\:x\n\n[r]: /u", "[r]\\:x\n\n[r]: /u\n"),
        ("- [r]\\:x\n\n[r]: /u", "- [r]\\:x\n\n[r]: /u\n"),
        ("> [r]\\:x\n\n[r]: /u", "> [r]\\:x\n\n[r]: /u\n"),
        ("[^1]: [r]\\:x\n\n[r]: /u", "[^1]: [r]\\:x\n\n[r]: /u\n"),
        (
            "[^1]: a\n\n    [r]\\:x\n\n[r]: /u",
            "[^1]: a\n\n    [r]\\:x\n\n[r]: /u\n",
        ),
        // Definitions are taken from the start of a setext heading's content too.
        ("[r]\\:x\nb\n===\n\n[r]: /u", "[r]\\:x\nb\n=\n\n[r]: /u\n"),
        // A task marker is written before the item's content, so a paragraph that starts with one
        // cannot start with a definition.
        ("- [ ] [r]\\:x\n\n[r]: /u", "- [ ] [r]:x\n\n[r]: /u\n"),
        ("- [ ] [r]: /u\n\n[r]: /u", "- [ ] [r]: /u\n\n[r]: /u\n"),
        ("- [ ] [r]: <u>\n\n[r]: /u", "- [ ] [r]: <u>\n\n[r]: /u\n"),
        ("- [x] [^1]: x\n\n[^1]: n", "- [x] [^1]: x\n\n[^1]: n\n"),
        // A footnote definition interrupts a paragraph, so a footnote reference starting any line
        // is escaped before `:`, after a soft or hard break, also in a container or attention.
        ("a\n[^1]\\: u\n\n[^1]: n", "a\n[^1]\\: u\n\n[^1]: n\n"),
        ("a\\\n[^1]\\: u\n\n[^1]: n", "a\\\n[^1]\\: u\n\n[^1]: n\n"),
        ("a  \n[^1]\\: u\n\n[^1]: n", "a\\\n[^1]\\: u\n\n[^1]: n\n"),
        ("> a\n[^1]\\: u\n\n[^1]: n", "> a\n> [^1]\\: u\n\n[^1]: n\n"),
        (
            "- a\n  [^1]\\: x\n\n[^1]: n",
            "- a\n  [^1]\\: x\n\n[^1]: n\n",
        ),
        (
            "- [ ] a\n  [^1]\\: x\n\n[^1]: n",
            "- [ ] a\n  [^1]\\: x\n\n[^1]: n\n",
        ),
        ("*a\n[^1]\\: x*\n\n[^1]: n", "*a\n[^1]\\: x*\n\n[^1]: n\n"),
        ("a&#xA;[^1]\\: x\n\n[^1]: n", "a\n[^1]\\: x\n\n[^1]: n\n"),
        (
            "a\n[^a\\]b]\\: x\n\n[^a\\]b]: n",
            "a\n[^a\\]b]\\: x\n\n[^a\\]b]: n\n",
        ),
        // Not at the start of a line, in a table cell, where line endings are references, or with a
        // label that a footnote definition cannot have, it is written as it is.
        ("a\nb [^1]\\: x\n\n[^1]: n", "a\nb [^1]: x\n\n[^1]: n\n"),
        ("a\n[^1] \\: x\n\n[^1]: n", "a\n[^1] : x\n\n[^1]: n\n"),
        (
            "| a |\n| - |\n| b<br>[^1]\\: x |\n\n[^1]: n",
            "| a |\n| --- |\n| b<br>[^1]: x |\n\n[^1]: n\n",
        ),
        ("a\n[^ 1]\\: x\n\n[^1]: n", "a\n[^ 1]: x\n\n[^1]: n\n"),
        // At the start of a paragraph, such a label can still start a link definition.
        ("[^ 1]\\: x\n\n[^1]: n", "[^ 1]\\: x\n\n[^1]: n\n"),
        ("[^ 1]\\: a b\n\n[^1]: n", "[^ 1]: a b\n\n[^1]: n\n"),
        // Only the start of a paragraph can hold a definition.
        (
            "[r]\\:x\n[s]\\:y\n\n[r]: /u\n[s]: /v",
            "[r]\\:x\n[s]:y\n\n[r]: /u\n\n[s]: /v\n",
        ),
        ("a\n[r]\\:x\n\n[r]: /u", "a\n[r]:x\n\n[r]: /u\n"),
        ("x [r]\\:x\n\n[r]: /u", "x [r]:x\n\n[r]: /u\n"),
        ("*[r]*\\:x\n\n[r]: /u", "*[r]*:x\n\n[r]: /u\n"),
        ("# [r]\\:x\n\n[r]: /u", "# [r]:x\n\n[r]: /u\n"),
        (
            "| a |\n| - |\n| [r]\\:x |\n\n[r]: /u",
            "| a |\n| --- |\n| [r]:x |\n\n[r]: /u\n",
        ),
        // A definition's label is followed by `:` directly, and is one label.
        ("[r] \\:x\n\n[r]: /u", "[r] :x\n\n[r]: /u\n"),
        ("[r][]\\:x\n\n[r]: /u", "[r][]:x\n\n[r]: /u\n"),
        ("[t][r]\\:x\n\n[r]: /u", "[t][r]:x\n\n[r]: /u\n"),
        ("![r]\\:x\n\n[r]: /u", "![r]:x\n\n[r]: /u\n"),
        ("[a](u)\\:x", "[a](u):x\n"),
    ] {
        for options in [ParseOptions::default(), ParseOptions::gfm()] {
            let document = Document::parse(source.to_string(), &options).unwrap();
            assert_round_trip(document, &options, expected);
        }
    }
    // Text brackets at the start of a line are escaped already. With
    // `ParseOptions::unbound_references`, the brackets are a reference that no definition binds,
    // which is escaped before `:` as a bound one is.
    for (options, expected) in [
        (ParseOptions::gfm(), "\\[r]:x\n"),
        (ParseOptions::default(), "[r]\\:x\n"),
    ] {
        let document = Document::parse("[r]\\:x".to_string(), &options).unwrap();
        assert_round_trip(document, &options, expected);
    }
}

/// A label on several lines in a container is what the parser read, without the container
/// prefixes on its lines, which are written again before them, so it is written as authored and
/// does not grow. In a block quote it is written as a reference rather than a link (#146).
#[test]
fn multiline_labels_in_containers_round_trip() {
    for (source, expected) in [
        ("1. [ r\n] u\n\n[r]: /u", "1. [ r\n   ] u\n\n[r]: /u\n"),
        ("1. [ r\n   ] u\n\n[r]: /u", "1. [ r\n   ] u\n\n[r]: /u\n"),
        ("- [a\n  b]\n\n[a b]: /u", "- [a\n  b]\n\n[a b]: /u\n"),
        (
            "- [a][r\n      s]\n\n[r s]: /u",
            "- [a][r\n      s]\n\n[r s]: /u\n",
        ),
        // The item takes two of the tab's columns; the label keeps the other two.
        (
            "- [a][r\n\ts]\n\n[r s]: /u",
            "- [a][r\n    s]\n\n[r s]: /u\n",
        ),
        (
            "- ![a][r\n  s]\n\n[r s]: /u",
            "- ![a][r\n  s]\n\n[r s]: /u\n",
        ),
        (
            "1. [a\n   b][ r\n   ] u\n\n[r]: /u",
            "1. [a\n   b][ r\n   ] u\n\n[r]: /u\n",
        ),
        (
            "- - [a][r\n    s]\n\n[r s]: /u",
            "- - [a][r\n    s]\n\n[r s]: /u\n",
        ),
        (
            "[^1]: [a][r\n    s]\n\n[r s]: /u",
            "[^1]: [a][r\n    s]\n\n[r s]: /u\n",
        ),
        ("> [a][r\n> s]\n\n[r s]: /u", "> [a][r\n> s]\n\n[r s]: /u\n"),
        ("> [r\n> s]\n\n[r s]: /u", "> [r\n> s]\n\n[r s]: /u\n"),
        // The paragraph's span is the reference's.
        ("[r s]: /u\n\n> [a][r\n> s]", "[r s]: /u\n\n> [a][r\n> s]\n"),
        ("> [a][r\ns]\n\n[r s]: /u", "> [a][r\n> s]\n\n[r s]: /u\n"),
        // The quote takes one of the tab's three columns; the label keeps the other two.
        (
            ">\t[a][r\n>\ts]\n\n[r s]: /u",
            "> [a][r\n>   s]\n\n[r s]: /u\n",
        ),
        (
            "> > ![a][r\n> > s]\n\n[r s]: /u",
            "> > ![a][r\n> > s]\n\n[r s]: /u\n",
        ),
        (
            "- > [a][r\n  >   s]\n\n[r s]: /u",
            "- > [a][r\n  >   s]\n\n[r s]: /u\n",
        ),
        ("> [^1\n> ]\n\n[^1]: n", "> [^1\n> ]\n\n[^1]: n\n"),
        // Outside a container, a label is written as authored.
        (
            "[a][r\n      s]\n\n[r s]: /u",
            "[a][r\n      s]\n\n[r s]: /u\n",
        ),
    ] {
        for options in [ParseOptions::default(), ParseOptions::gfm()] {
            let document = Document::parse(source.to_string(), &options).unwrap();
            assert_round_trip(document, &options, expected);
        }
    }
}

/// Set the inferred label of the first link in `document` back, in a session, whose commit
/// normalizes the document, and return the document and the label.
fn set_label_back(document: Document<String>) -> (Document<String>, String) {
    use base_markdown::stream::{EventKind, Reference, Tag, Text as Value};
    document.edit(MarkdownOptions::default(), |mut editor| {
        let link = editor
            .descendants(editor.root_id())
            .find(|&id| {
                matches!(
                    editor.node(id).unwrap().kind(),
                    EventKind::Start(Tag::Link { .. })
                )
            })
            .expect("the reference is read");
        let EventKind::Start(Tag::Link(Target::Reference(reference))) =
            editor.node(link).unwrap().kind().clone()
        else {
            panic!("a reference has its reference");
        };
        let Reference { kind, label } = *reference;
        let label = label.resolve(editor.source()).unwrap().to_string();
        support::fixture::set_reference(&mut editor, link, kind, Value::from(label.clone()))
            .unwrap();
        (editor.commit(), label)
    })
}

/// The label of a parsed reference in a block quote is what the parser read, without the `>`
/// prefixes of the lines it continues on, so one the parser read at its limit of 999 bytes can be
/// set back as it is (#146).
#[test]
fn parsed_labels_in_block_quotes_can_be_set_back() {
    for depth in 1..=3 {
        let prefix = "> ".repeat(depth);
        let source = format!(
            "{prefix}[x][{}\n{prefix}{}]\n\n[{}\n{}]: /u",
            "a".repeat(500),
            "b".repeat(499),
            "a".repeat(500),
            "b".repeat(499),
        );
        let document = Document::parse(source.clone(), &ParseOptions::default()).unwrap();
        let (document, label) = set_label_back(document);
        assert_eq!(label, format!("{}\n{}", "a".repeat(500), "b".repeat(499)));
        assert_round_trip(document, &ParseOptions::default(), &format!("{source}\n"));
    }
    // Spread over many lines, the prefixes alone would pass the limit.
    let source = format!(
        "> [x][{}]\n\n[{}]: /u",
        vec!["a"; 400].join("\n> "),
        vec!["a"; 400].join(" ")
    );
    let document = Document::parse(source.clone(), &ParseOptions::default()).unwrap();
    let (document, label) = set_label_back(document);
    assert_eq!(label, vec!["a"; 400].join("\n"));
    assert_round_trip(document, &ParseOptions::default(), &format!("{source}\n"));
}

/// The `:` after a reference that starts a paragraph, or a footnote reference that starts a line,
/// was escaped when inline HTML wrote it (#146). Inline HTML is now one HTML construct (#193), so
/// no node but text can write it, and those values are rejected where they are assigned.
#[test]
fn reference_before_colon_from_other_nodes_reads_back() {
    for value in [": /u", ": a b", ":x"] {
        assert!(rejected(
            EventKind::Html {
                value: EventText::Literal(value),
                block: false,
            },
            true
        ));
    }
}

/// A label is read up to 999 bytes, so a longer one cannot be written, and it is rejected where
/// it is assigned (#146). One of 999 bytes as written round-trips.
#[test]
fn labels_up_to_the_parser_limit_round_trip() {
    for label in [
        "a".repeat(999),
        format!("{}\nb", "a".repeat(998)),
        format!("{}\\]", "a".repeat(997)),
    ] {
        let source = format!("[{label}] x\n\n[{label}]: /u");
        let document = Document::parse(source, &ParseOptions::default()).unwrap();
        let expected = format!("[{label}] x\n\n[{label}]: /u\n");
        assert_round_trip(document, &ParseOptions::default(), &expected);
    }
    let source = format!("[^{0}] x\n\n[^{0}]: n", "a".repeat(999));
    let document = Document::parse(source.clone(), &ParseOptions::default()).unwrap();
    assert_round_trip(document, &ParseOptions::default(), &format!("{source}\n"));
}

/// `source` parsed with `options`, normalized and written with `markdown`, after checking that the
/// output reads back as the same tree, references of the same kinds, unwrapped under
/// `LineWrapping::Unwrap`, and is written again as it is.
fn written(source: &str, options: &ParseOptions, markdown: &MarkdownOptions) -> String {
    let document = support::normalized(Document::parse(source.to_string(), options).unwrap());
    let output = to_markdown_with_options(&document, markdown).unwrap();
    let reparsed = support::normalized(Document::parse(output.clone(), options).unwrap());
    let expected = if markdown.line_wrapping == LineWrapping::Unwrap {
        support::round_trip::unwrapped(&document)
    } else {
        document
    };
    assert_eq!(
        canonical(&reparsed),
        canonical(&expected),
        "{source:?}: {output:?}"
    );
    assert_eq!(
        to_markdown_with_options(&reparsed, markdown).unwrap(),
        output,
        "{source:?}"
    );
    output
}

/// A shortcut or collapsed reference takes its label from its text as written, so the writer
/// writes its text so that it reads back as the text and is the label once normalized, with
/// whitespace collapsed and case folded (#211). Where its own spelling of the text escapes what
/// the label does not, spells a character as a reference or a marker otherwise, it writes the
/// label as authored, which reads back as the text, as the source of a parsed reference shows.
#[test]
fn shortcut_text_is_written_as_its_label() {
    for (source, expected) in [
        ("[a*b]\n\n[a*b]: /u\n", "[a*b]\n\n[a*b]: /u\n"),
        ("[a<b]\n\n[a<b]: /u\n", "[a<b]\n\n[a<b]: /u\n"),
        ("[a&b]\n\n[a&b]: /u\n", "[a&b]\n\n[a&b]: /u\n"),
        (
            "[PR \\#51] x\n\n[PR \\#51]: /u\n",
            "[PR \\#51] x\n\n[PR \\#51]: /u\n",
        ),
        ("[_a_]\n\n[_a_]: /u\n", "[_a_]\n\n[_a_]: /u\n"),
        (
            "[RFC&nbsp;9111][]\n\n[RFC&nbsp;9111]: /u\n",
            "[RFC&nbsp;9111][]\n\n[RFC&nbsp;9111]: /u\n",
        ),
        ("![a*b] x\n\n[a*b]: /u\n", "![a*b] x\n\n[a*b]: /u\n"),
        ("[a*b][] x\n\n[a*b]: /u\n", "[a*b][] x\n\n[a*b]: /u\n"),
        // Whitespace that the writer's spelling would change is kept.
        ("[a\n  b]\n\n[a b]: /u\n", "[a\n  b]\n\n[a b]: /u\n"),
        // The tab that the quote takes part of is written as the spaces the label keeps.
        ("> [a\n>\tb]\n\n[a b]: /u\n", "> [a\n>   b]\n\n[a b]: /u\n"),
        // Normalizing unwraps the emphasis in the link's text, as it is in emphasis, which the
        // label still reads back as, through the image it is in too.
        ("*[*a*]*\n\n[*a*]: /u\n", "*[*a*]*\n\n[*a*]: /u\n"),
        (
            "*![x [*a*]](u)*\n\n[*a*]: /u\n",
            "*![x [*a*]](u)*\n\n[*a*]: /u\n",
        ),
        (
            "| h |\n| - |\n| [a*b] |\n\n[a*b]: /u\n",
            "| h |\n| --- |\n| [a*b] |\n\n[a*b]: /u\n",
        ),
        // In an ATX heading, which is one line, the code's line ending is written as a space.
        (
            "[a*`b\nc`]\n===\n\n[a*`b c`]: /u\n",
            "# [a*`b c`]\n\n[a*`b c`]: /u\n",
        ),
        // Written `[^b]`, the text reads as a footnote call's label before a `:` that starts a
        // line, as a footnote definition, so the `:` is escaped (#280).
        (
            "u\n    [^b]:\n\n[a]: u\n    [^b]: #\n",
            "u\n[^b]\\:\n\n[a]: u\n    [^b]: #\n",
        ),
    ] {
        let markdown = MarkdownOptions::default();
        assert_eq!(written(source, &by_definitions(), &markdown), expected);
        // With `ParseOptions::unbound_references`, `[^b]` is a footnote call, so the last
        // is written otherwise, but reads back all the same.
        for options in [
            ParseOptions::default(),
            ParseOptions::gfm(),
            ParseOptions::commonmark(),
        ] {
            written(source, &options, &markdown);
        }
        let unwrap = MarkdownOptions {
            line_wrapping: LineWrapping::Unwrap,
            ..MarkdownOptions::default()
        };
        written(source, &ParseOptions::default(), &unwrap);
    }
}

/// The round trip is defined after normalizing what is read back (contract 3.3): a shortcut or
/// collapsed reference in attention of its kind, whose text normalizing unwraps, is written with
/// its label as authored, which read back without normalizing renders the nesting again, and
/// normalized is the tree. Only the markup's nesting differs, not what it shows, for bound and
/// unbound references alike.
#[test]
fn shortcut_text_written_as_authored_reads_back_nested_until_normalized() {
    let tags = |html: &str| {
        ["<em>", "</em>", "<strong>", "</strong>", "<del>", "</del>"]
            .iter()
            .fold(html.to_owned(), |html, tag| html.replace(tag, ""))
    };
    for (marker, tag) in [("*", "em"), ("**", "strong"), ("~~", "del")] {
        for collapsed in ["", "[]"] {
            for bound in [false, true] {
                let reference = format!("[q {marker}z{marker}]{collapsed}");
                let line = format!("{marker}a {reference} b{marker}");
                let source = if bound {
                    format!("{line}\n\n[q {marker}z{marker}]: /u\n")
                } else {
                    format!("{line}\n")
                };
                // Unbound, the reference is a reference only under `unbound_references`.
                let presets = if bound {
                    vec![
                        ParseOptions::default(),
                        ParseOptions::gfm(),
                        ParseOptions::commonmark(),
                    ]
                } else {
                    vec![ParseOptions::default()]
                };
                for options in presets {
                    // CommonMark reads no strikethrough.
                    if marker == "~~" && options.strikethrough == base_markdown::Strikethrough::Off
                    {
                        continue;
                    }
                    let (open, close) = if bound {
                        (String::from("<a href=\"/u\">"), "</a>")
                    } else {
                        (
                            String::from("["),
                            if collapsed.is_empty() { "]" } else { "][]" },
                        )
                    };
                    let document =
                        support::normalized(Document::parse(source.clone(), &options).unwrap());
                    let normalized = support::round_trip::html(&document);
                    assert_eq!(
                        normalized,
                        format!("<p><{tag}>a {open}q z{close} b</{tag}></p>"),
                        "{source:?}"
                    );
                    let output = to_markdown(&document).unwrap();
                    assert_eq!(output.lines().next(), Some(line.as_str()), "{source:?}");
                    // Read back without normalizing, it renders the nesting of its source.
                    let reparsed = Document::parse(output.clone(), &options).unwrap();
                    let raw = support::round_trip::html(&reparsed);
                    assert_eq!(
                        raw,
                        format!("<p><{tag}>a {open}q <{tag}>z</{tag}>{close} b</{tag}></p>"),
                        "{source:?}"
                    );
                    assert_eq!(tags(&raw), tags(&normalized), "{source:?}");
                    // Normalized, it is the tree.
                    let reparsed = support::normalized(reparsed);
                    assert_eq!(canonical(&reparsed), canonical(&document), "{source:?}");
                    assert_eq!(
                        support::round_trip::html(&reparsed),
                        normalized,
                        "{source:?}"
                    );
                }
            }
        }
    }
}

/// A label holds a code span, an autolink or HTML that it does not close where what follows
/// it in its source closes none: code after it is delimited with a run of another size, and
/// text writes its backticks and `>` as character references, so that the rest of the block
/// closes none either (#211).
#[test]
fn shortcut_text_that_leaves_code_or_html_open() {
    for (source, expected) in [
        (
            "[a\\\\`b] ``c`` &#96; d\n\n[a\\\\`b]: /u\n",
            "[a\\\\`b] ``c`` &#x60; d\n\n[a\\\\`b]: /u\n",
        ),
        // Of the sizes the code holds and those it may not take, the first free one.
        (
            "[a\\\\`b] ```c``d```\n\n[a\\\\`b]: /u\n",
            "[a\\\\`b] ```c``d```\n\n[a\\\\`b]: /u\n",
        ),
        (
            "[<!--] -\\-> b\n\n[<!--]: /u\n",
            "[<!--] --&#x3E; b\n\n[<!--]: /u\n",
        ),
        (
            "[<http://a] b\\>\n\n[<http://a]: /u\n",
            "[<http://a] b&#x3E;\n\n[<http://a]: /u\n",
        ),
        // An autolink or HTML that the label closes, or that a scan of its text ends, leaves
        // nothing open.
        (
            "[<b> *] `c` >\n\n[<b> *]: /u\n",
            "[<b> *] `c` >\n\n[<b> *]: /u\n",
        ),
        // HTML after it that is written as it is closes no comment, and no autolink that a
        // space ends.
        ("[<!--] <b>\n\n[<!--]: /u\n", "[<!--] <b>\n\n[<!--]: /u\n"),
        (
            "[<!--] x [<!--] <b>\n\n[<!--]: /u\n",
            "[<!--] x [<!--] <b>\n\n[<!--]: /u\n",
        ),
        (
            "[<http://a] <b>\n\n[<http://a]: /u\n",
            "[<http://a] <b>\n\n[<http://a]: /u\n",
        ),
    ] {
        assert_eq!(
            written(
                source,
                &ParseOptions::default(),
                &MarkdownOptions::default()
            ),
            expected
        );
    }
}

/// What the writer writes as it is after a label that leaves something open, as another label,
/// can still close it, and the reference then has no spelling (#211).
#[test]
fn shortcut_text_closed_by_a_later_label_is_unwritable() {
    use base_markdown::stream::{EventKind, Reference, Tag, Text as Value};
    for (source, label) in [
        ("[a\\\\`b] [c][d]\n\n[a\\\\`b]: /u\n[d]: /d\n", "d`e"),
        ("[<http://a][][c][d]\n\n[<http://a]: /u\n[d]: /d\n", "e>"),
    ] {
        let document = Document::parse(source.to_string(), &ParseOptions::default()).unwrap();
        let document = document.edit(MarkdownOptions::default(), |mut editor| {
            let link = editor
                .descendants(editor.root_id())
                .filter(|&id| {
                    matches!(
                        editor.node(id).unwrap().kind(),
                        EventKind::Start(Tag::Link(_))
                    )
                })
                .nth(1)
                .unwrap();
            let root = editor.root_id();
            editor
                .set_kind(
                    link,
                    EventKind::Start(Tag::Link(Target::Reference(Box::new(Reference {
                        kind: base_markdown::ReferenceKind::Full,
                        label: Value::from(String::from(label)),
                    })))),
                )
                .unwrap();
            editor
                .append_child(
                    root,
                    EventKind::Definition {
                        label: Value::from(String::from(label)),
                        destination: Value::Literal("/e"),
                        title: None,
                    },
                )
                .unwrap();
            // The commit normalizes the tree before it is written.
            editor.commit()
        });
        let error = to_markdown(&document).unwrap_err();
        assert!(
            support::round_trip::refuses_reference_text(&document, &error),
            "{:?}: {}",
            source,
            error
        );
    }
}

/// Under `LineWrapping::Unwrap`, the label's line endings are written as spaces, as the text's
/// are, and a reference whose unwrapped text has no spelling that is its label, as where an
/// encoded line ending becomes a space, is written full, as contract 3.3 allows.
#[test]
fn shortcut_text_under_unwrap() {
    let unwrap = MarkdownOptions {
        line_wrapping: LineWrapping::Unwrap,
        ..MarkdownOptions::default()
    };
    assert_eq!(
        written(
            "[a*b\nc]\n\n[a*b c]: /u\n",
            &ParseOptions::default(),
            &unwrap
        ),
        "[a*b c]\n\n[a*b c]: /u\n"
    );
    // A line ending in code is part of it.
    assert_eq!(
        written(
            "[`a\nb` *]\n\n[`a b` *]: /u\n",
            &ParseOptions::default(),
            &unwrap
        ),
        "[`a b` *]\n\n[`a b` *]: /u\n"
    );
    // A hard break stays.
    assert_eq!(
        written(
            "[a*  \nb][]\n\n[a* b]: /u\n",
            &ParseOptions::default(),
            &unwrap
        ),
        "[a*  \nb][]\n\n[a* b]: /u\n"
    );
    for (source, expected) in [
        (
            "[a&#xA;b]\n\n[a&#xA;b]: /u\n",
            "[a b][a&#xA;b]\n\n[a&#xA;b]: /u\n",
        ),
        // The line ending at the edge of the heading is kept, and the label spells it `&#xA;`, so
        // the heading is ATX, where the label's spelling, with the line ending between content a
        // space, spells the text. The label's line ending between content does not make it
        // setext, as written so it is a space, and the heading written again stays ATX.
        (
            "[a\nb&#xA;]\n===\n\n[a\nb&#xA;]: /u\n",
            "# [a b&#xA;]\n\n[a\nb&#xA;]: /u\n",
        ),
    ] {
        let document = support::normalized(
            Document::parse(source.to_string(), &ParseOptions::default()).unwrap(),
        );
        assert_eq!(
            to_markdown_with_options(&document, &unwrap).unwrap(),
            expected
        );
    }
}

/// Under `LineWrapping::Unwrap`, a spelling reads back as the text as the writer writes it: each
/// text value unwrapped on its own, and each soft break a space, so spaces before a soft break
/// stay. And a reference is written full only where unwrapping is what took its spelling, as the
/// label spells the text as it is; one whose text an edit left without a spelling either way is
/// refused, as under `LineWrapping::Preserve` (#211).
#[test]
fn shortcut_text_under_unwrap_is_the_text_as_written() {
    use base_markdown::stream::{EventKind, Tag};
    let unwrap = MarkdownOptions {
        line_wrapping: LineWrapping::Unwrap,
        ..MarkdownOptions::default()
    };
    let options = ParseOptions::default();
    // The reference's space, text of its own, and the line ending after it are one run, which
    // unwrapping writes as one space, as normalizing joins them, so the text no longer spells the
    // label and the reference is written full.
    assert_eq!(
        written("[a&#x20;\nb]\n\n[a&#x20; b]: /u\n", &options, &unwrap),
        "[a b][a&#x20;\nb]\n\n[a&#x20; b]: /u\n"
    );
    // What unwrapping joins on the line after a hard break, `+ b`, would start a list there, so
    // that line is indented.
    assert_eq!(
        written("[a\\\n+\nb]\n\n[a\\\n+\nb]: /u\n", &options, &unwrap),
        "[a\\\n    + b]\n\n[a\\\n    +\nb]: /u\n"
    );
    // A line ending after a tab and spaces is a hard break, as two spaces end the line (#401),
    // which only a setext heading holds, so the heading stays one.
    assert_eq!(
        written("[x\t  \n][]\n===\n\n[x\t  \n]: /u\n", &options, &unwrap),
        "[x\t  \n][]\n===\n\n[x\t  \n]: /u\n"
    );
    // After a tab and one space, it is a line ending in text, which unwrapping keeps at the edge
    // of the heading, and the reference is written as its label spells it, so the heading stays
    // setext.
    assert_eq!(
        written("[x\t \n][]\n===\n\n[x\t \n]: /u\n", &options, &unwrap),
        "[x\t \n][]\n===\n\n[x\t \n]: /u\n"
    );
    // The first link's first text, edited to `value`, or its children, to `markdown`.
    let edited = |source: &str, value: Option<&str>, markdown: &str| {
        let document = Document::parse(source.to_string(), &options).unwrap();
        document.edit(MarkdownOptions::default(), |mut editor| {
            let link = editor
                .descendants(editor.root_id())
                .find(|&id| {
                    matches!(
                        editor.node(id).unwrap().kind(),
                        EventKind::Start(Tag::Link(_))
                    )
                })
                .unwrap();
            let text = editor.children(link).next().unwrap();
            let children: Vec<_> = editor.children(link).collect();
            if let Some(value) = value {
                editor.set_text(text, value.to_string()).unwrap();
            } else {
                for child in children {
                    editor.detach(child).unwrap();
                }
                editor.replace_children(link, markdown).unwrap();
            }
            // The commit normalizes, as the closure did.
            editor.commit()
        })
    };
    // `x  ⏎a` is `x a` unwrapped, which its own spelling is a spelling of `x a`, the label, while
    // without unwrapping, two spaces before the line ending would be a hard break.
    let document = edited("[x\na]\n\n[x a]: /u\n", Some("x  \na"), "");
    let output = to_markdown_with_options(&document, &unwrap).unwrap();
    assert_eq!(output, "[x a]\n\n[x a]: /u\n");
    let reparsed = support::normalized(Document::parse(output, &options).unwrap());
    assert_eq!(
        canonical(&reparsed),
        canonical(&support::round_trip::unwrapped(&document))
    );
    let error = to_markdown(&document).unwrap_err();
    assert!(support::round_trip::refuses_reference_text(
        &document, &error
    ));
    // A shortcut that nothing binds, whose text starts with a line ending, at the start of the
    // paragraph, which unwrapping keeps, is written as itself, and the expected tree keeps it so:
    // its text is its children's, not the bracketed text it renders as.
    let document = edited("[a]\n", Some("\na"), "");
    let output = to_markdown_with_options(&document, &unwrap).unwrap();
    assert_eq!(output, "[\na]\n");
    let reparsed = support::normalized(Document::parse(output, &options).unwrap());
    assert_eq!(
        canonical(&reparsed),
        canonical(&support::round_trip::unwrapped(&document))
    );
    // No spelling with or without unwrapping.
    for (source, markdown) in [
        ("[a]\n\n[a]: /x\n", "a\n \t b"),
        ("[a b]\n\n[a b]: /u\n", "a\nc"),
    ] {
        let document = edited(source, None, markdown);
        for options in [&unwrap, &MarkdownOptions::default()] {
            let error = to_markdown_with_options(&document, options).unwrap_err();
            assert!(
                support::round_trip::refuses_reference_text(&document, &error),
                "{:?}",
                markdown
            );
        }
    }
}

/// Code after a label that leaves a long backtick run open is delimited by the smallest size that
/// neither it nor the label holds a run of, which is no longer than the delimiter it has in its
/// source, so writing it does not grow it by the label's run, as taking a size above every
/// label's would, here about 180 times (#211).
#[test]
fn code_after_a_long_open_run_keeps_its_size() {
    let label = format!("a*`x{}b", "`".repeat(990));
    let source = format!(
        "[{label}] {}\n\n[{label}]: /u\n",
        " ```a``b```".repeat(200),
        label = label
    );
    let output = written(
        &source,
        &ParseOptions::default(),
        &MarkdownOptions::default(),
    );
    assert!(output.contains(" ```a``b```"), "{:?}", &output[..1100]);
    assert!(
        output.len() <= source.len() + 16,
        "{} {}",
        output.len(),
        source.len()
    );
}

/// A label that leaves HTML or an autolink open is checked against the rest of its block only
/// for the backtick runs that it leaves open too, not those it closes itself as code, so a code
/// span after it may hold one of their size (#211).
#[test]
fn shortcut_text_that_closes_its_own_code() {
    for source in [
        "[<x y=\" `a`] `` b`c ``\n\n[<x y=\" `a`]: /u\n",
        "> *a [|` `Σ_<!--] b*?> [\t\\]`` a`b ``]\n\n[|` `Σ_<!--]: /u\n",
        "![l [\\#<x y=\"<b>``x`` ][] m](/i) <http://q.r> [k:`v`&#96;`` a`b ``]\n\n[\\#<x y=\"<b>``x`` ]: /u\n[w]: /w\n",
        // A run in HTML in the label is no code delimiter, so the one after it is left open.
        "[<b title=\"`\">x`y] z\n\n[<b title=\"`\">x`y]: /u\n",
        // Nor is one in an autolink.
        "[<http://a.b/`> c`d] z\n\n[<http://a.b/`> c`d]: /u\n",
    ] {
        for options in [ParseOptions::default(), ParseOptions::gfm()] {
            written(source, &options, &MarkdownOptions::default());
        }
    }
    // That run is left open, so a code span after it is delimited apart from it.
    assert_eq!(
        written(
            "[<b title=\"`\">x`y] `` z ``\n\n[<b title=\"`\">x`y]: /u\n",
            &ParseOptions::default(),
            &MarkdownOptions::default()
        ),
        "[<b title=\"`\">x`y] ``z``\n\n[<b title=\"`\">x`y]: /u\n"
    );
    // Code that an edit gives a run of its size has no delimiter that keeps the run open.
    let document = Document::parse(
        "[<b title=\"`\">x`y] ``z``\n\n[<b title=\"`\">x`y]: /u\n",
        &ParseOptions::default(),
    )
    .unwrap();
    let document = document.edit(MarkdownOptions::default(), |mut editor| {
        let code = editor
            .descendants(editor.root_id())
            .find(|&id| matches!(editor.node(id).unwrap().kind(), EventKind::Code { .. }))
            .unwrap();
        editor
            .set_kind(
                code,
                EventKind::Code {
                    value: EventText::Literal("a`b"),
                    language: None,
                },
            )
            .unwrap();
        // The commit normalizes the tree before it is written.
        editor.commit()
    });
    let error = to_markdown(&document).unwrap_err();
    assert!(support::round_trip::refuses_reference_text(
        &document, &error
    ));
}

/// An edit that leaves the text a spelling of the label once normalized keeps the reference
/// writable: the writer's own spelling where only case or whitespace differs, and the label with
/// its code written from the text's where only the code's whitespace differs (#211).
#[test]
fn shortcut_whose_text_an_edit_respelled_keeps_its_kind() {
    use base_markdown::stream::{EventKind, Tag, Text as Value};
    for (source, value, expected) in [
        (
            "[a]\n\n[a]: /u\n",
            EventKind::Text(Value::Literal("A")),
            "[A]\n\n[a]: /u\n",
        ),
        (
            "[`` `a ``]\n\n[`` `a ``]: /u\n",
            EventKind::Code {
                value: Value::Literal("`a "),
                language: None,
            },
            "[`` `a  ``]\n\n[`` `a ``]: /u\n",
        ),
        (
            // In a cell, `\|` is a pipe in the label too (#209).
            "| h |\n| - |\n| [`a\\|b c`] |\n\n[`a|b c`]: /u\n",
            EventKind::Code {
                value: Value::Literal("a|b  c"),
                language: None,
            },
            "| h |\n| --- |\n| [`a\\|b  c`] |\n\n[`a|b c`]: /u\n",
        ),
    ] {
        let document = Document::parse(source.to_string(), &ParseOptions::default()).unwrap();
        let document = document.edit(MarkdownOptions::default(), |mut editor| {
            let link = editor
                .descendants(editor.root_id())
                .find(|&id| {
                    matches!(
                        editor.node(id).unwrap().kind(),
                        EventKind::Start(Tag::Link(_))
                    )
                })
                .unwrap();
            let child = editor.children(link).next().unwrap();
            editor.set_kind(child, value).unwrap();
            // The round trip normalizes first, as the commit does.
            editor.commit()
        });
        assert_round_trip(document, &ParseOptions::default(), expected);
    }
}

/// A shortcut or collapsed reference whose label starts with `^`, which only a definition written
/// as another's continuation line gives, is written with its label as its text, `[^b]`, though the
/// writer's own spelling escapes the `^` (#215): with footnotes, `[^b]` reads as a footnote call
/// only where a footnote definition binds it, which none written does here, so it reads back as
/// the same reference, and written full, as `[\^b][^b]`, it would read back as another kind
/// (#388). With `ParseOptions::unbound_references`, `[^b]` is a footnote call whatever the
/// definitions, before `[]` too, so it is written as one, and the `[]` after it is text.
#[test]
fn shortcut_text_that_starts_with_a_caret_keeps_its_kind() {
    use support::round_trip::{round_trip, Outcome};
    let definitions = "\n\n[a]: /a\n    [^b]: /u\n";
    let mut without_footnotes = ParseOptions::gfm();
    without_footnotes.footnote = false;
    for (body, expected) in [
        ("[^b]", "[^b]"),
        ("[^b][]", "[^b][]"),
        ("x[^b][]", "x[^b][]"),
        ("[^b][][]", "[^b][]\\[]"),
        ("*[^b]* [^b][]", "*[^b]* [^b][]"),
        ("> [^b]", "> [^b]"),
        ("# [^b]", "# [^b]"),
        ("| h |\n| - |\n| [^b] |", "| h |\n| --- |\n| [^b] |"),
    ] {
        let source = format!("{}{}", body, definitions);
        let unbound = expected.replace("[^b][]", "[^b]\\[]");
        for options in [
            ParseOptions::gfm(),
            by_definitions(),
            ParseOptions::default(),
            ParseOptions::commonmark(),
            without_footnotes.clone(),
        ] {
            let expected = if options.unbound_references {
                unbound.as_str()
            } else {
                expected
            };
            let document = support::normalized(Document::parse(source.clone(), &options).unwrap());
            for markdown in [
                MarkdownOptions::default(),
                MarkdownOptions {
                    line_wrapping: LineWrapping::Unwrap,
                    ..MarkdownOptions::default()
                },
                MarkdownOptions {
                    resource_link: true,
                    ..MarkdownOptions::default()
                },
            ] {
                let output = to_markdown_with_options(&document, &markdown).unwrap();
                if options.table || !body.starts_with('|') {
                    // The body is written so under every option; without footnotes, `[^b]: /u` is a
                    // definition of its own, written apart.
                    assert!(
                        output.starts_with(&format!("{}\n\n[a]: /a\n", expected)),
                        "{:?} {:?}",
                        source,
                        output
                    );
                }
                assert!(
                    matches!(
                        round_trip(document.clone(), &markdown, false),
                        Outcome::Pass
                    ),
                    "{:?} {:?}",
                    source,
                    output
                );
            }
        }
    }
}

/// A label in a table cell is written with each `|` escaped, as one would split the cell, so it
/// binds there only as the dialect reads an escaped pipe in a cell: the parser here, as cmark-gfm,
/// takes the escape out of the cell first. The writer asks the parser which, and refuses a label
/// that no cell spells rather than write one that reads back as another, or as text (#209). The
/// commit makes a reference with such a label a resource to its definition's destination
/// (`LabelToResource`), decided by the maintainer on 2026-12-30, so only a call is refused.
#[test]
fn labels_with_pipes_in_cells_bind_or_are_refused() {
    use base_markdown::stream::{EventKind, Reference, Tag, Text as Value};
    let options = ParseOptions::gfm();
    // Whether the parser takes the escape out of a cell before reading a label in it.
    let decodes = base_markdown::to_html_with_options(
        "| h |\n| - |\n| [x][a\\|b] |\n\n[a|b]: /u\n",
        &base_markdown::Options::gfm(),
    )
    .contains("<a href");
    // Whether `\\|` ends a cell, as an escaped backslash before a pipe that ends it.
    let splits = base_markdown::to_html_with_options(
        "| h | i |\n| - | - |\n| a\\\\|b |\n",
        &base_markdown::Options::gfm(),
    )
    .contains("<td>b</td>");
    for (label, footnote) in [
        ("a|b", false),
        ("a|b", true),
        ("a\\|b", false),
        ("a\\|b", true),
    ] {
        let source = if footnote {
            format!("| h |\n| - |\n| x [^q] |\n\n[^{label}]: n\n[^q]: q\n")
        } else {
            format!("| h |\n| - |\n| [x][q] |\n\n[{label}]: /u\n[q]: /q\n")
        };
        let document = Document::parse(source, &options).unwrap();
        let document = document.edit(MarkdownOptions::default(), |mut editor| {
            let id = editor
                .descendants(editor.root_id())
                .find(|&id| {
                    matches!(
                        editor.node(id).unwrap().kind(),
                        EventKind::Start(Tag::Link(_)) | EventKind::FootnoteReference { .. }
                    )
                })
                .unwrap();
            let kind = if footnote {
                EventKind::FootnoteReference {
                    identifier: Value::from(label.to_uppercase()),
                    label: Some(Value::from(String::from(label))),
                }
            } else {
                EventKind::Start(Tag::Link(Target::Reference(Box::new(Reference {
                    kind: base_markdown::ReferenceKind::Full,
                    label: Value::from(String::from(label)),
                }))))
            };
            editor.set_kind(id, kind).unwrap();
            // The commit normalizes the tree before it is written.
            editor.commit()
        });
        // A label that holds an escaped pipe keeps it where the parser keeps the escape, and is
        // written with another before it where it does not; one that holds a pipe alone is
        // written escaped where the parser takes the escape out, and has no spelling otherwise.
        // A backslash before the escape, as `a\\|b`, is one only where `\\|` does not end the cell.
        let written = match (label, decodes) {
            ("a|b", true) | ("a\\|b", false) => Some("a\\|b"),
            ("a\\|b", true) if !splits => Some("a\\\\|b"),
            _ => None,
        };
        match (to_markdown(&document), written) {
            (Ok(output), Some(written)) => {
                let call = if footnote {
                    format!("[^{written}]")
                } else {
                    format!("[x][{written}]")
                };
                assert!(output.contains(&call), "{:?}: {:?}", label, output);
                let reparsed =
                    support::normalized(Document::parse(output.clone(), &options).unwrap());
                assert_eq!(canonical(&reparsed), canonical(&document), "{output:?}");
            }
            (Err(error), None) if footnote => assert_eq!(error.rule_id, "unwritable-node"),
            (Ok(output), None) if !footnote => {
                assert!(output.contains("| [x](/u) |"), "{:?}: {:?}", label, output);
                assert!(matches!(
                    support::round_trip::round_trip(document, &MarkdownOptions::default(), false),
                    support::round_trip::Outcome::Pass
                ));
            }
            (result, _) => panic!("{:?} {}: {:?}", label, footnote, result),
        }
    }
    // A shortcut reference whose label holds a pipe alone, as only an edit gives one in a cell
    // here, is refused where no cell spells it, and one parsed in a cell keeps its kind.
    let document = Document::parse(
        "| h |\n| - |\n| [a] |\n\n[a]: /u\n[a|b]: /v\n".to_string(),
        &options,
    )
    .unwrap();
    let document = document.edit(MarkdownOptions::default(), |mut editor| {
        let link = editor
            .descendants(editor.root_id())
            .find(|&id| {
                matches!(
                    editor.node(id).unwrap().kind(),
                    EventKind::Start(Tag::Link(_))
                )
            })
            .unwrap();
        let text = editor.children(link).next().unwrap();
        editor
            .set_kind(
                link,
                EventKind::Start(Tag::Link(Target::Reference(Box::new(Reference {
                    kind: base_markdown::ReferenceKind::Shortcut,
                    label: Value::Literal("a|b"),
                })))),
            )
            .unwrap();
        editor
            .set_kind(text, EventKind::Text(Value::Literal("a|b")))
            .unwrap();
        // The commit normalizes the tree before it is written.
        editor.commit()
    });
    match to_markdown(&document) {
        Ok(output) => {
            assert!(decodes, "{:?}", output);
            assert!(
                output.starts_with("| h |\n| --- |\n| [a\\|b] |\n"),
                "{:?}",
                output
            );
        }
        Err(error) => {
            assert!(!decodes);
            assert!(support::round_trip::refuses_reference_text(
                &document, &error
            ));
        }
    }
    if !decodes {
        assert_eq!(
            written(
                "| h |\n| - |\n| [a\\|b] |\n\n[a\\|b]: /u\n",
                &options,
                &MarkdownOptions::default()
            ),
            "| h |\n| --- |\n| [a\\|b] |\n\n[a\\|b]: /u\n"
        );
    }
    // A cell reads its `\|` as a pipe, so `[^\ta\|b]` there is no call to the footnote `a\|b`,
    // whose definition is outside the table, and reads back as text (#209).
    let source = "| h |\n| - |\n| [^\ta\\|b] |\n\n[^a\\|b]: n\n";
    let parsed = Document::parse(source, &options).unwrap();
    assert!(!parsed
        .root()
        .descendants()
        .any(|node| matches!(node.kind(), EventKind::FootnoteReference { .. })));
    assert_eq!(
        written(source, &options, &MarkdownOptions::default()),
        "| h |\n| --- |\n| \\[^\ta\\|b] |\n\n[^a\\|b]: n\n"
    );
    // An image's text in a cell, which binds whichever way the parser reads its escaped pipe.
    let source = "| h |\n| - |\n| ![a\\|b] |\n\n[a|b]: /u\n[a\\|b]: /v\n";
    assert_eq!(
        written(source, &options, &MarkdownOptions::default()),
        "| h |\n| --- |\n| ![a\\|b] |\n\n[a|b]: /u\n\n[a\\|b]: /v\n"
    );
}

/// A shortcut or collapsed reference whose text holds a hard break, which the writer writes with a
/// backslash, keeps its kind: its label spells the break as authored, with two spaces or more or
/// a backslash before the line ending, and normalizes as the label does, and where an edit gave
/// the text the break, the writer's own spelling with the break as two spaces does (#210).
#[test]
fn reference_text_with_a_hard_break_is_written_as_its_label() {
    for (source, expected) in [
        (
            "[bB  \nc][]\n\n[bb\nc]: /u\n",
            "[bB  \nc][]\n\n[bb\nc]: /u\n",
        ),
        (
            "[bB\\\nc][]\n\n[bb\\\nc]: /u\n",
            "[bB\\\nc][]\n\n[bb\\\nc]: /u\n",
        ),
        ("[a*   \nb]\n\n[a* b]: /u\n", "[a*   \nb]\n\n[a* b]: /u\n"),
        (
            "![a*  \nb][]\n\n[a* b]: /u\n",
            "![a*  \nb][]\n\n[a* b]: /u\n",
        ),
        (
            "*[a*  \nb][]*\n\n[a* b]: /u\n",
            "*[a*  \nb][]*\n\n[a* b]: /u\n",
        ),
        (
            "> [a*  \n> b][]\n\n[a* b]: /u\n",
            "> [a*  \n> b][]\n\n[a* b]: /u\n",
        ),
        (
            "- [a*  \n  b][] x\n\n[a* b]: /u\n",
            "- [a*  \n  b][] x\n\n[a* b]: /u\n",
        ),
        // A heading that holds a break is setext.
        (
            "[a  \nb][]\n===\n\n[a b]: /u\n",
            "[a  \nb][]\n====\n\n[a b]: /u\n",
        ),
    ] {
        assert_eq!(
            written(
                source,
                &ParseOptions::default(),
                &MarkdownOptions::default()
            ),
            expected
        );
        for options in [ParseOptions::gfm(), ParseOptions::commonmark()] {
            written(source, &options, &MarkdownOptions::default());
        }
        let unwrap = MarkdownOptions {
            line_wrapping: LineWrapping::Unwrap,
            ..MarkdownOptions::default()
        };
        assert_eq!(written(source, &ParseOptions::default(), &unwrap), expected);
    }
    // An edit gives the text of `[a b]` a break, which the label does not spell, but the
    // writer's own spelling of it with two spaces is `a b` once normalized, and one with a
    // backslash, `a\\ b`, is not.
    for (source, edited, expected) in [
        ("[a b]\n\n[a b]: /u\n", "a\\\nb", "[a  \nb]\n\n[a b]: /u\n"),
        (
            "> [a b][]\n>\n> [a b]: /u\n",
            "a  \nb",
            "> [a  \n> b][]\n>\n> [a b]: /u\n",
        ),
        // The label spells it with a backslash.
        (
            "[a\\\nb]\n\n[a\\ b]: /u\n",
            "a  \nb",
            "[a\\\nb]\n\n[a\\ b]: /u\n",
        ),
    ] {
        let document = Document::parse(source.to_string(), &ParseOptions::default()).unwrap();
        let document = document.edit(MarkdownOptions::default(), |mut editor| {
            let link = editor
                .descendants(editor.root_id())
                .find(|&id| {
                    matches!(
                        editor.node(id).unwrap().kind(),
                        EventKind::Start(Tag::Link(_))
                    )
                })
                .unwrap();
            let children: Vec<_> = editor.children(link).collect();
            for child in children {
                editor.detach(child).unwrap();
            }
            editor.replace_children(link, edited).unwrap();
            // The commit normalizes the tree before it is written.
            editor.commit()
        });
        for options in [
            MarkdownOptions::default(),
            MarkdownOptions {
                line_wrapping: LineWrapping::Unwrap,
                ..MarkdownOptions::default()
            },
        ] {
            let output = to_markdown_with_options(&document, &options).unwrap();
            assert_eq!(output, expected);
            let reparsed =
                support::normalized(Document::parse(output, &ParseOptions::default()).unwrap());
            assert_eq!(canonical(&reparsed), canonical(&document));
        }
    }
}

#[test]
fn links_after_footnote_calls_respell_text_after_html_and_autolinks() {
    use support::round_trip::{round_trip, Outcome};
    // The characters of HTML, an autolink or code have no other spelling, so they use up no try,
    // and a line feed, which the writer writes as a line ending, is spelled as a reference, so the
    // text after a footnote call is still spelled so that it binds no label (#373).
    for (text, label) in [
        (
            "<b title=\"xxxxxxxxxxxx\">&#9;",
            "<b title=\"xxxxxxxxxxxx\">",
        ),
        ("<https://example.com/a>&#9;", "<https://example.com/a>"),
        ("<!-- c --><a@b.c>&#9;", "<!-- c --><a@b.c>"),
        ("<b>&#10;", "<b>"),
        ("<a@b.c>&#10;", "<a@b.c>"),
        ("<http://a>&#10;", "<http://a>"),
    ] {
        let source = format!("[^n][{text}](/u)\n\n[{label}]: /d\n\n[^n]: note\n");
        for options in [ParseOptions::default(), ParseOptions::gfm()] {
            let document = support::normalized(Document::parse(source.as_str(), &options).unwrap());
            let written = to_markdown(&document);
            assert!(written.is_ok(), "{:?} {:?}", source, written);
            assert!(
                matches!(
                    round_trip(document, &base_markdown::MarkdownOptions::default(), false),
                    Outcome::Pass
                ),
                "{:?} {:?}",
                source,
                written
            );
        }
    }
}

/// Under `LineWrapping::Unwrap`, a shortcut or collapsed reference whose label holds an encoded
/// line ending is written full, as its unwrapped text, where the line ending is a space, is no
/// spelling of the label, and it reads back so, as contract 3.3 compares the round trip (#504).
/// One whose text holds a raw line ending stays a shortcut, as the label holds a line ending
/// there.
#[test]
fn a_reference_whose_label_holds_an_encoded_line_ending_is_written_full_when_unwrapped() {
    use support::round_trip::{round_trip, Outcome};
    let unwrap = MarkdownOptions {
        line_wrapping: LineWrapping::Unwrap,
        ..MarkdownOptions::default()
    };
    for (source, written) in [
        (
            "![a&#10;b]\n\n[a&#10;b]: /u\n",
            "![a b][a&#10;b]\n\n[a&#10;b]: /u\n",
        ),
        (
            "[a&#10;b]\n\n[a&#10;b]: /u\n",
            "[a b][a&#10;b]\n\n[a&#10;b]: /u\n",
        ),
        (
            "![a&#10;b][]\n\n[a&#10;b]: /u\n",
            "![a b][a&#10;b]\n\n[a&#10;b]: /u\n",
        ),
        (
            "*![a&#10;b]*\n\n[a&#10;b]: /u\n",
            "*![a b][a&#10;b]*\n\n[a&#10;b]: /u\n",
        ),
        ("![a\nb]\n\n[a b]: /u\n", "![a b]\n\n[a b]: /u\n"),
        ("[a\nb]\n\n[a b]: /u\n", "[a b]\n\n[a b]: /u\n"),
    ] {
        let document = Document::parse(source, &ParseOptions::default()).unwrap();
        assert!(
            matches!(round_trip(document.clone(), &unwrap, false), Outcome::Pass),
            "{:?}",
            source
        );
        let document = support::normalized(document);
        assert_eq!(
            to_markdown_with_options(&document, &unwrap).unwrap(),
            written,
            "{:?}",
            source
        );
    }
}

/// Under `LineWrapping::Unwrap`, a shortcut or collapsed reference whose text holds a line ending
/// and inline HTML with a line ending, where the writer's own spelling escapes a character the
/// label does not, is written with its label unwrapped as `Unwrap` writes text: the line ending in
/// text between content a space, and the line ending in the HTML, whose value is raw, kept. It was
/// written full, as each spelling tried made both spaces, and so read back with other HTML (#625).
/// A line ending in text at the edge of the block is kept too, as it is in text.
#[test]
fn an_unwrapped_label_keeps_the_line_endings_of_its_inline_html() {
    use support::round_trip::{round_trip, Outcome};
    let unwrap = MarkdownOptions {
        line_wrapping: LineWrapping::Unwrap,
        ..MarkdownOptions::default()
    };
    for (source, written) in [
        ("x [\n<a\na>`]", "x [ <a\na>`]\n"),
        ("x [\n<a\na>*]", "x [ <a\na>*]\n"),
        ("x [\n<a\na><a]", "x [ <a\na><a]\n"),
        ("[<a\na=''>\n<a]", "[<a\na=''> <a]\n"),
        ("[x\n<a\na>` y]", "[x <a\na>` y]\n"),
        ("x [\n<a\na>`][]", "x [ <a\na>`][]\n"),
        ("*x [\n<a\na>`]*", "*x [ <a\na>`]*\n"),
        (
            "x [\n<a\na>`]\n\n[<a a>`]: /u",
            "x [ <a\na>`]\n\n[<a a>`]: /u\n",
        ),
        // Two spaces before a line ending in the HTML make no hard break there.
        ("x [\n<a  \na>*]", "x [ <a  \na>*]\n"),
        // In containers, the HTML's next line keeps their markers.
        ("- x [\n  <a\n  a>`]", "- x [ <a\n  a>`]\n"),
        ("> x [\n> <a\n> a>`]", "> x [ <a\n> a>`]\n"),
        // At the start of the paragraph, the line ending in text is kept.
        ("[\n<a\na>`]", "[\n<a\na>`]\n"),
    ] {
        let document = Document::parse(source, &ParseOptions::default()).unwrap();
        assert!(
            matches!(round_trip(document.clone(), &unwrap, false), Outcome::Pass),
            "{:?}",
            source
        );
        let document = support::normalized(document);
        assert_eq!(
            to_markdown_with_options(&document, &unwrap).unwrap(),
            written,
            "{:?}",
            source
        );
    }
}

/// Under `LineWrapping::Unwrap`, a shortcut or collapsed reference whose text starts or ends with
/// a line ending at an edge of the block, which unwrapping keeps, and whose writer's own spelling
/// escapes a character that the label does not, is written with its label unwrapped and that line
/// ending kept, as the text is. Each spelling tried made it a space, so the reference was written
/// full, which an unbound one, as the default options keep, reads back as its text and the label
/// in brackets. A line ending between content is a space, as it is in text.
#[test]
fn an_unwrapped_label_keeps_a_line_ending_at_an_edge_of_the_block() {
    use support::round_trip::{round_trip, Outcome};
    let unwrap = MarkdownOptions {
        line_wrapping: LineWrapping::Unwrap,
        ..MarkdownOptions::default()
    };
    for (source, written) in [
        ("[<a\nb\n]", "[<a b\n]\n"),
        ("[\n<a\nb]", "[\n<a b]\n"),
        ("[\n<a\nb\n]", "[\n<a b\n]\n"),
        ("x [<a\nb\n]", "x [<a b\n]\n"),
        ("*[<a\nb\n]*", "*[<a b\n]*\n"),
        ("[<a\nb\n][]", "[<a b\n][]\n"),
        ("![<a\nb\n]", "![<a b\n]\n"),
        ("> [<a\nb\n]", "> [<a b\n> ]\n"),
        ("[<a\nb\n]\n\n[<a b]: /u", "[<a b\n]\n\n[<a b]: /u\n"),
        // The run of line endings at the edge is kept, as the text's own spelling writes it,
        // with `&#xA;` after a line ending, and as the label writes it.
        ("[a\nb&#xA;\n]", "[a b&#xA;\n]\n"),
        ("[a\nb\n&#xA;]", "[a b\n&#xA;]\n"),
        ("[\n&#xA;a\nb]", "[\n&#xA;a b]\n"),
        ("[&#xA;\na\nb]", "[&#xA;\na b]\n"),
        ("[ &#9;\n &#xA;\na\nb]", "[ &#9;\n &#xA;\na b]\n"),
        ("[<a\nb&#xA;\n]", "[<a b&#xA;\n]\n"),
        ("x [a\nb&#xA;\n]", "x [a b&#xA;\n]\n"),
        // Not at an edge of the block, the line ending is a space.
        ("[<a\nb\n] x", "[<a b ] x\n"),
    ] {
        let document = Document::parse(source, &ParseOptions::default()).unwrap();
        assert!(
            matches!(round_trip(document.clone(), &unwrap, false), Outcome::Pass),
            "{:?}",
            source
        );
        // The tree as parsed, whose texts a character reference splits, is written so too.
        assert_eq!(
            to_markdown_with_options(&document, &unwrap).unwrap(),
            written,
            "{:?} as parsed",
            source
        );
        let document = support::normalized(document);
        assert_eq!(
            to_markdown_with_options(&document, &unwrap).unwrap(),
            written,
            "{:?}",
            source
        );
    }
}

/// Under `LineWrapping::Unwrap`, a shortcut or collapsed reference that no definition binds, whose
/// text unwrapping leaves no spelling of its label, though the label spells its text as it is, is
/// written as without unwrapping, so it reads back as its text, and has its HTML: where a line
/// ending kept at an edge of the block would start a block, as `*` or `1.` after it, and where the
/// label holds `&#xA;`, which unwrapping makes a space. Written full, it would read back as its
/// text and its label in brackets. A bound one is still written full, and in an ATX heading,
/// which is one line, one whose label holds a line ending is too, as before, but not in a heading
/// that is setext.
#[test]
fn an_unbound_reference_that_unwrapping_leaves_no_spelling_is_written_as_without_it() {
    use support::round_trip::{round_trip, Outcome};
    let unwrap = MarkdownOptions {
        line_wrapping: LineWrapping::Unwrap,
        ..MarkdownOptions::default()
    };
    for (source, written) in [
        ("[\n*\n]&b]", "[\n*\n]\\&b]\n"),
        ("![\n1.\n]*", "![\n1.\n]\\*\n"),
        ("[\n*\n][]&b]", "[\n*\n][]\\&b]\n"),
        ("[\n1.\na\n] y", "[\n1.\na\n] y\n"),
        ("[a&#xA;b]", "[a&#xA;b]\n"),
        ("[a&#xA;b] x", "[a&#xA;b] x\n"),
        ("x [&#xA;\na\nb]", "x [&#xA;\na\nb]\n"),
        // Bound, it is written full, which binds.
        ("[\n*\n]&b]\n\n[*]: /u", "[\n\\* ][\n*\n]\\&b]\n\n[*]: /u\n"),
        (
            "[a&#xA;b]\n\n[a&#xA;b]: /u",
            "[a b][a&#xA;b]\n\n[a&#xA;b]: /u\n",
        ),
        // In an ATX heading, which is one line, it is written full.
        ("x [&#xA;\na\nb]\n===", "# x [ a b][&#xA; a b]\n"),
        ("y [a&#xA;\nb]\n===", "# y [a b][a&#xA; b]\n"),
        // In a heading that is setext for another reason, here a hard break, it is written as in
        // a paragraph, which the round trip's oracle takes the heading's form for from the output.
        ("x\\\ny [a&#xA;\nb]\n===", "x\\\ny [a&#xA;\nb]\n==\n"),
        (
            "> x\\\n> y [a&#xA;\n> b]\n> ===",
            "> x\\\n> y [a&#xA;\n> b]\n> ==\n",
        ),
        (
            "- x\\\n  y [a&#xA;\n  b]\n  ---",
            "- x\\\n  y [a&#xA;\n  b]\n  --\n",
        ),
        // Where unwrapping leaves a spelling, it is unwrapped.
        ("[x\n*\n]&b]", "[x * ]\\&b]\n"),
    ] {
        let document = Document::parse(source, &ParseOptions::default()).unwrap();
        assert!(
            matches!(round_trip(document.clone(), &unwrap, false), Outcome::Pass),
            "{:?}",
            source
        );
        let document = support::normalized(document);
        assert_eq!(
            to_markdown_with_options(&document, &unwrap).unwrap(),
            written,
            "{:?}",
            source
        );
    }
}

/// Under `LineWrapping::Unwrap`, whether a heading of level 1 or 2 is written setext for its
/// shortcut or collapsed reference is the tree's, not its spelling's: only a line ending that the
/// label spells as it is at an edge where unwrapping keeps the text's counts. So `x [⏎&&#xA;]⏎===`,
/// whose label's line ending as it is falls between content, which unwrapping makes a space, and
/// whose kept line ending the label spells `&#xA;`, is written ATX, and written again it stays so.
/// It was written setext, and written again ATX, as the respelled label holds no line ending.
/// Under `LineWrapping::Unwrap`, a reference that no definition binds, whose label holds a line
/// ending, and that unwrapping leaves no spelling of, is written full in an ATX heading, its label
/// on one line, which it normalizes as. So a tight list whose item holds a table and then that
/// heading, which an edit gives, stays tight, as the round trip's oracle expects it, which took
/// the label as it is, and so judged the heading setext and the list loose (#168).
#[test]
fn an_unbound_reference_written_full_in_an_atx_heading_keeps_a_list_tight() {
    use base_markdown::stream::Reference;
    use support::round_trip::{round_trip, Outcome};
    let unwrap = MarkdownOptions {
        line_wrapping: LineWrapping::Unwrap,
        ..MarkdownOptions::default()
    };
    let source = "- | a |\n  | - |\n  # x [b]\n";
    let document = Document::parse(source, &ParseOptions::default()).unwrap();
    let document = document.edit(MarkdownOptions::default(), |mut editor| {
        let link = editor
            .find(|kind| matches!(kind, EventKind::Start(Tag::Link(_))))
            .id();
        let text = editor
            .descendants(link)
            .find(|&id| matches!(editor.node(id).unwrap().kind(), EventKind::Text(_)))
            .unwrap();
        editor
            .set_kind(
                link,
                EventKind::Start(Tag::Link(Target::Reference(Box::new(Reference {
                    kind: base_markdown::ReferenceKind::Shortcut,
                    label: EventText::from(String::from("&#xA;\na\nb")),
                })))),
            )
            .unwrap();
        editor.set_text(text, "\n\na\nb").unwrap();
        editor.commit()
    });
    assert!(canonical(&document)
        .iter()
        .any(|line| line.starts_with("List") && line.contains("tight: true")));
    assert_eq!(
        to_markdown_with_options(&document, &unwrap).unwrap(),
        "- | a |\n  | --- |\n  # x [ a b][&#xA; a b]\n"
    );
    assert!(matches!(
        round_trip(document, &unwrap, false),
        Outcome::Pass
    ));
}

/// Under `LineWrapping::Unwrap`, a heading whose shortcut reference's label spells a line ending
/// that unwrapping keeps at an edge is setext, as its label spells it, where it fits. After a
/// table in an item of a tight list, which an edit gives, setext would need a blank line, which
/// makes the list loose, and an ATX heading cannot hold the line ending, where `&#xA;` would spell
/// another label, so the reference has no spelling, as under `LineWrapping::Preserve`, which
/// writes the text's line endings `&#xA;` there (contract 3.3). Elsewhere it is written setext.
#[test]
fn a_reference_that_keeps_a_line_ending_in_a_heading_after_a_table_in_a_tight_list_is_unwritable() {
    use support::fixture::{
        AlignKind, Definition, Heading, LinkReference, List, ListItem, Node, ReferenceKind, Root,
        Table, TableCell, TableRow, Text,
    };
    use support::round_trip::{round_trip, Outcome};
    let text = |value: &str| {
        Node::Text(Text {
            value: value.to_owned(),
            position: None,
        })
    };
    let tree = |first: bool, spread: bool| {
        let cell = Node::TableCell(TableCell {
            children: vec![text("a")],
            position: None,
        });
        let row = Node::TableRow(TableRow {
            children: vec![cell],
            position: None,
        });
        let table = Node::Table(Table {
            children: vec![row],
            position: None,
            align: vec![AlignKind::None],
        });
        let reference = Node::LinkReference(LinkReference {
            children: vec![text("a\nb\n")],
            position: None,
            reference_kind: ReferenceKind::Shortcut,
            identifier: String::from("a\nb\n"),
            label: Some(String::from("a\nb\n")),
        });
        let heading = Node::Heading(Heading {
            children: vec![text("x "), reference],
            position: None,
            depth: 1,
        });
        let children = if first {
            vec![heading, table]
        } else {
            vec![table, heading]
        };
        let item = Node::ListItem(ListItem {
            children,
            position: None,
            spread,
            checked: None,
        });
        let list = Node::List(List {
            children: vec![item],
            position: None,
            ordered: false,
            start: None,
            spread,
        });
        let definition = Node::Definition(Definition {
            position: None,
            url: String::from("/u"),
            title: None,
            identifier: String::from("a\nb\n"),
            label: Some(String::from("a\nb\n")),
        });
        Node::Root(Root {
            children: vec![list, definition],
            position: None,
        })
        .document()
    };
    let unwrap = MarkdownOptions {
        line_wrapping: LineWrapping::Unwrap,
        ..MarkdownOptions::default()
    };
    let document = support::normalized(tree(false, false));
    assert!(canonical(&document)
        .iter()
        .any(|line| line.starts_with("List") && line.contains("tight: true")));
    for options in [&unwrap, &MarkdownOptions::default()] {
        let error = to_markdown_with_options(&document, options).unwrap_err();
        assert_eq!(error.rule_id, "unwritable-node");
    }
    // In a loose list, and first in its item, it is written setext.
    for (first, spread, written) in [
        (
            false,
            true,
            "- | a |\n  | --- |\n\n  x [a b\n  ]\n  =\n\n[a\nb\n]: /u\n",
        ),
        (
            true,
            false,
            "- x [a b\n  ]\n  =\n  | a |\n  | --- |\n\n[a\nb\n]: /u\n",
        ),
    ] {
        let document = support::normalized(tree(first, spread));
        assert_eq!(
            to_markdown_with_options(&document, &unwrap).unwrap(),
            written
        );
        assert!(matches!(
            round_trip(document, &unwrap, false),
            Outcome::Pass
        ));
    }
}

#[test]
fn a_heading_with_an_unwrapped_reference_is_written_stably() {
    use support::round_trip::{round_trip, Outcome};
    let unwrap = MarkdownOptions {
        line_wrapping: LineWrapping::Unwrap,
        ..MarkdownOptions::default()
    };
    for (source, written) in [
        ("x [\n&&#xA;]\n===", "# x [ &&#xA;]\n"),
        ("x [ &&#xA;]\n===", "# x [ &&#xA;]\n"),
        ("x [a\nb&#xA;]\n===", "# x [a b&#xA;]\n"),
        // A line ending as it is at the kept edge makes it setext, written again too.
        ("x [a\nb\n]\n===", "x [a b\n]\n=\n"),
        ("x [\na\nb\n]\n===", "x [ a b\n]\n=\n"),
        ("x *[a\nb\n]*\n===", "x *[a b\n]*\n==\n"),
        ("x [a\nb\n]\n---", "x [a b\n]\n-\n"),
    ] {
        let document = Document::parse(source, &ParseOptions::default()).unwrap();
        assert!(
            matches!(round_trip(document.clone(), &unwrap, false), Outcome::Pass),
            "{:?}",
            source
        );
        let document = support::normalized(document);
        let once = to_markdown_with_options(&document, &unwrap).unwrap();
        assert_eq!(once, written, "{:?}", source);
        let again = Document::parse(once.as_str(), &ParseOptions::default()).unwrap();
        assert_eq!(
            to_markdown_with_options(&support::normalized(again), &unwrap).unwrap(),
            once,
            "{:?}",
            source
        );
    }
}

/// A line ending in text is written as it is, in a reference's text too, where it reads back as the
/// same text and the label with whitespace there, so a shortcut or collapsed reference whose text an
/// edit gives a line ending, under a label with whitespace there, is written as it is and reads
/// back bound, as a full reference is, which spells its label apart from its text (#504, #609).
/// Unwrapped, the text is its label again.
#[test]
fn a_line_ending_an_edit_gives_a_shortcut_reference_is_written_as_it_is() {
    for (source, unwrapped) in [
        ("[a b]\n\n[a b]: u\n", "[a b]\n\n[a b]: u\n"),
        ("[a b][]\n\n[a b]: u\n", "[a b][]\n\n[a b]: u\n"),
        ("![a b]\n\n[a b]: u\n", "![a b]\n\n[a b]: u\n"),
        ("x [a b] y\n\n[a b]: u\n", "x [a b] y\n\n[a b]: u\n"),
        ("[a b][c]\n\n[c]: u\n", "[a b][c]\n\n[c]: u\n"),
    ] {
        let document = Document::parse(source, &ParseOptions::default()).unwrap();
        let document = document.edit(MarkdownOptions::default(), |mut editor| {
            let text = editor
                .descendants(editor.root_id())
                .find(|&id| {
                    matches!(editor.node(id).unwrap().kind(),
                        EventKind::Text(value) if value.resolve(editor.source()).unwrap().contains("a b"))
                })
                .unwrap();
            let value = editor.node(text).unwrap().kind().clone();
            let EventKind::Text(value) = value else {
                unreachable!()
            };
            let value = value
                .resolve(editor.source())
                .unwrap()
                .replace("a b", "a\nb");
            editor.set_text(text, value).unwrap();
            commit_unchanged(editor)
        });
        let written = to_markdown(&document).map_err(|error| error.rule_id);
        assert_eq!(written, Ok(source.replacen("a b", "a\nb", 1)), "{source:?}");
        let options = MarkdownOptions {
            line_wrapping: LineWrapping::Unwrap,
            ..MarkdownOptions::default()
        };
        assert_eq!(
            to_markdown_with_options(&document, &options).unwrap(),
            unwrapped,
            "{source:?}"
        );
    }
}
