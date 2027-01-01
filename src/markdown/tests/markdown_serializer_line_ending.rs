// Released under the MIT License.
// Copyright, 2026-2027, by Samuel Williams.

//! The tests of `tests/markdown_serializer_line_ending.rs` that write a tree that is not normalized (`super`).

#[allow(unused_imports)]
use super::{as_built, built, unsettled};
use crate::support;
use crate::tests::helpers::markdown_serializer_line_ending::assert_source;
use base_markdown::{
    markdown::to_markdown,
    stream::{EventKind, Tag, Text as Value},
    Document, ParseOptions,
};
use pretty_assertions::assert_eq;
use support::session::Read;

#[test]
fn whitespace_after_an_encoded_line_ending_is_written_as_it_is() {
    // A line ending in text after another is written as `&#xA;`, as two raw would make a blank
    // line, which reads back as text `\n` and ends no line, so whitespace after it is written as it
    // is. After a raw line ending it is encoded. Each line ending here is a text of its own, which
    // normalizing would join.
    for (children, expected) in [
        (&[Some("a"), None, None, Some(" b")][..], "a\n&#xA; b\n"),
        (&[Some("a"), None, None, Some("\tb")], "a\n&#xA;\tb\n"),
        (
            &[Some("a"), None, None, None, Some(" b")],
            "a\n&#xA;\n&#x20;b\n",
        ),
        (
            &[Some("a"), None, None, Some("\n b")],
            "a\n&#xA;\n&#x20;b\n",
        ),
    ] {
        // The texts read back joined, so compare the HTML rather than the trees.
        let built = with_line_endings(children);
        let output = to_markdown(&built).unwrap();
        assert_eq!(output, expected, "{children:?}");
        let reparsed =
            support::normalized(Document::parse(output.clone(), &ParseOptions::default()).unwrap());
        let render = |document: &Document<String>| {
            let mut html = String::new();
            document
                .render_html(&base_markdown::CompileOptions::default(), &mut html)
                .unwrap();
            html.trim_end().to_owned()
        };
        assert_eq!(render(&reparsed), render(&built), "{children:?}");
        assert_eq!(to_markdown(&reparsed).unwrap(), output, "{children:?}");
    }
    // In a table cell every line ending is a reference, which reads back as one, so whitespace
    // next to it stays as it is.
    for (children, expected) in [
        (&[Some("a"), None, Some(" b")][..], "| a&#xA; b |"),
        (&[Some("a"), None, Some("\tb")], "| a&#xA;\tb |"),
        (&[Some("a"), None, None, Some(" b")], "| a&#xA;&#xA; b |"),
        (&[Some("a\n b")], "| a&#xA; b |"),
        (&[Some("a "), None, Some("b")], "| a &#xA;b |"),
        (
            &[Some("a"), None, Some(" "), None, Some("b")],
            "| a&#xA; &#xA;b |",
        ),
        (&[Some("a\n \nb")], "| a&#xA; &#xA;b |"),
        (&[Some("a\t\n\tb")], "| a\t&#xA;\tb |"),
        (&[Some("a"), None, Some("~~~ b")], "| a&#xA;~~~ b |"),
        (&[Some("a\n# b")], "| a&#xA;# b |"),
    ] {
        let text: Vec<_> = children
            .iter()
            .map(|child| Some(child.unwrap_or("\n")))
            .collect();
        let document = support::normalized(in_cell(with_line_endings(&text)));
        let output = to_markdown(&document).unwrap();
        assert_eq!(output, format!("{expected}\n| --- |\n"), "{children:?}");
        let reparsed =
            support::normalized(Document::parse(output.clone(), &ParseOptions::default()).unwrap());
        assert_eq!(to_markdown(&reparsed).unwrap(), output, "{children:?}");
    }
    // A line ending moved out of emphasis is written the same.
    assert_source("a\n&#xA;&#x20;*b*", "a\n&#xA; *b*\n");
    // So is literal text that reads `&#xA;`.
    assert_source("\\&#xA; b", "\\&#xA; b\n");
}

#[test]
fn a_marker_before_text_that_ends_the_block_is_escaped() {
    // A list marker that starts a line before a space or tab and a line ending that ends the
    // block, which is written `&#xA;`, is escaped, the space or tab written as it is, whether
    // they are in the marker's text or, as here, the next.
    let unwrap = base_markdown::MarkdownOptions {
        line_wrapping: base_markdown::LineWrapping::Unwrap,
        ..base_markdown::MarkdownOptions::default()
    };
    for (options, children, expected) in [
        (None, ["a\n-", " \n"], "a\n\\- &#xA;\n"),
        (None, ["a\n-", "\t\n"], "a\n\\-\t&#xA;\n"),
        (None, ["a\n1.", " \n"], "a\n1\\. &#xA;\n"),
        (Some(&unwrap), [" \n-", " \n"], "&#x20;\n\\- &#xA;\n"),
    ] {
        let write = |children: &[Option<&str>]| {
            let document = with_line_endings(children);
            match options {
                Some(options) => base_markdown::to_markdown_with_options(&document, options),
                None => to_markdown(&document),
            }
            .unwrap()
        };
        let joined = children.concat();
        assert_eq!(write(&[Some(&joined)]), expected, "{children:?}");
        assert_eq!(write(&children.map(Some)), expected, "{children:?}");
    }
}

#[test]
fn line_starts_after_an_encoded_line_ending_are_written_as_they_are() {
    // A line ending in text after another is written as `&#xA;`, which reads back as text `\n` and
    // starts no line, so what follows is not escaped, as it was (#125).
    let list = Tag::List {
        start: None,
        tight: true,
    };
    let item = Tag::Item {
        checked: None,
        spread: false,
    };
    let blocks: [(&[Tag<'static>], &str, &str); 4] = [
        (&[], "", ""),
        (&[Tag::Heading(1)], "# ", ""),
        (&[list, item], "- ", "  "),
        (&[Tag::BlockQuote], "> ", "> "),
    ];
    for (containers, first, rest) in blocks {
        for (value, written) in [
            ("#", "#"),
            (">", ">"),
            ("- x", "- x"),
            ("+ x", "+ x"),
            // As attention that could close after `;`.
            ("* x", "\\* x"),
            ("1. x", "1. x"),
            ("1) x", "1) x"),
            ("=", "="),
            ("---", "---"),
            ("~x", "~x"),
            ("~~~", "~~~"),
            // As inline HTML.
            ("<div>", "\\<div>"),
            ("  # x", "  # x"),
            ("\t12. x", "\t12. x"),
            ("a#", "a#"),
        ] {
            let document = in_block(&[Some("a"), None, None, Some(value)], containers);
            // Written as it is, as the texts would be once joined.
            let output = to_markdown(&document).unwrap();
            // A heading of more than one line is written as a setext heading.
            let lines = format!("{first}a\n{rest}&#xA;{written}\n");
            if first == "# " {
                assert!(
                    output.starts_with(&lines[2..]) && output[lines.len() - 2..].starts_with('='),
                    "{:?}",
                    output
                );
            } else {
                assert_eq!(output, lines, "{containers:?} {value:?}");
            }
            let reparsed = support::normalized(
                Document::parse(output.clone(), &ParseOptions::default()).unwrap(),
            );
            let render = |document: &Document<String>| {
                let mut html = String::new();
                document
                    .render_html(&base_markdown::CompileOptions::default(), &mut html)
                    .unwrap();
                html.trim_end().to_owned()
            };
            assert_eq!(
                render(&reparsed),
                render(&document),
                "{containers:?} {value:?}"
            );
            assert_eq!(
                to_markdown(&reparsed).unwrap(),
                output,
                "{containers:?} {value:?}"
            );
        }
    }
    // So is literal text that reads `&#xA;`.
    for (source, expected) in [
        ("\\&#xA;# a", "\\&#xA;# a\n"),
        ("a \\&#xA;1. b", "a \\&#xA;1. b\n"),
        ("a \\&#xA;- b", "a \\&#xA;- b\n"),
        ("&amp;#xA;~~~", "\\&#xA;~~~\n"),
    ] {
        assert_source(source, expected);
    }
}

/// A paragraph built from `children`, where `None` is text of a line ending, unnormalized, which
/// the fixture cannot build.
fn with_line_endings(children: &[Option<&str>]) -> Document<String> {
    in_block(children, &[])
}

/// A document of a paragraph built from `children`, where `None` is text of a line ending, in
/// nested `containers`, or of a heading of that phrasing, where the last container is a heading.
/// It is given as events, as `Node::document` gives a fixture's tree, so that the writer meets
/// texts in a row, which edits, whose commit normalizes them into one, would not leave.
fn in_block(children: &[Option<&str>], containers: &[Tag<'static>]) -> Document<String> {
    use base_markdown::stream::Event;
    let options = ParseOptions {
        unbound_references: false,
        ..ParseOptions::default()
    };
    let empty = Document::parse(String::new(), &options).unwrap();
    let EventKind::Start(Tag::Document { line_ending, .. }) = empty.root().kind().clone() else {
        unreachable!("the root is a document")
    };
    let mut open = vec![Tag::Document {
        line_ending,
        frontmatter: None,
    }];
    open.extend(containers.iter().cloned());
    if !matches!(containers.last(), Some(Tag::Heading(_))) {
        open.push(Tag::Paragraph);
    }
    let mut events: Vec<EventKind<'static>> = open.iter().cloned().map(EventKind::Start).collect();
    for child in children {
        events.push(match child {
            Some(value) => EventKind::Text(Value::from(value.to_string())),
            None => EventKind::Text(Value::Literal("\n")),
        });
    }
    events.extend(open.iter().rev().map(|tag| EventKind::End(tag.kind())));
    let mut builder = base_markdown::DocumentBuilder::with_options(options);
    builder
        .consume(
            &mut events
                .into_iter()
                .map(|kind| Ok(Event { kind, span: 0..0 })),
            usize::MAX,
        )
        .unwrap();
    builder
        .finish(
            String::new(),
            base_markdown::MarkdownOptions::default(),
            unsettled,
        )
        .unwrap()
}

/// The phrasing of the paragraph of `document` moved into the one cell of a table that replaces
/// it, in a session, whose commit normalizes the document.
fn in_cell(document: Document<String>) -> Document<String> {
    document.edit(Default::default(), |mut editor| {
        let root = editor.root_id();
        let paragraph = editor.children(root).next().unwrap();
        let children: Vec<_> = editor.children(paragraph).collect();
        let table = editor
            .append_child(
                root,
                EventKind::Start(Tag::Table {
                    alignments: Box::new([base_markdown::AlignKind::None]),
                }),
            )
            .unwrap();
        let head = editor
            .append_child(table, EventKind::Start(Tag::TableHead))
            .unwrap();
        let row = editor
            .append_child(head, EventKind::Start(Tag::TableRow))
            .unwrap();
        let cell = editor
            .append_child(row, EventKind::Start(Tag::TableCell))
            .unwrap();
        for child in children {
            editor.attach(cell, child, None).unwrap();
        }
        editor.detach(paragraph).unwrap();
        editor.commit()
    })
}
