// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

mod support;
use support::session::commit_unchanged;

use base_markdown::{
    stream::{EventKind, Tag, Text},
    to_html_with_options, to_markdown, AlignKind, Document, Options, ParseOptions, ReferenceKind,
};
use pretty_assertions::assert_eq;
use support::linear::{assert_linear, timed};
use support::unchanged_by_normalize;

#[test]
fn table_cells_escape_like_paragraphs() {
    for (source, expected) in [
        ("| \\_a\\_ |\n| - |\n", "| \\_a\\_ |\n| --- |\n"),
        ("| a \\*b\\* |\n| - |\n", "| a \\*b\\* |\n| --- |\n"),
        ("| \\[a\\](b) |\n| - |\n", "| \\[a]\\(b) |\n| --- |\n"),
        ("| \\<span> |\n| - |\n", "| \\<span> |\n| --- |\n"),
        ("| a_b |\n| - |\n", "| a_b |\n| --- |\n"),
        ("| a \\| b |\n| - |\n", "| a \\| b |\n| --- |\n"),
        ("| `a\\|b` |\n| - |\n", "| `a\\|b` |\n| --- |\n"),
        ("| ``a\\|`b`` |\n| - |\n", "| ``a\\|`b`` |\n| --- |\n"),
        (
            "| <span title=\"`a\\|b`\"> |\n| - |\n",
            "| <span title=\"`a\\|b`\"> |\n| --- |\n",
        ),
        (
            "| <!-- `a\\|b` --> |\n| - |\n",
            "| <!-- `a\\|b` --> |\n| --- |\n",
        ),
        ("| [a](b\\|c) |\n| - |\n", "| [a](b\\|c) |\n| --- |\n"),
        ("| a\\\\\\|b |\n| - |\n", "| a\\\\\\|b |\n| --- |\n"),
    ] {
        let document = Document::parse(source, &ParseOptions::gfm()).unwrap();
        let markdown = to_markdown(&document).unwrap();
        assert_eq!(markdown, expected, "{source:?}");
        let html = |value: &str| to_html_with_options(value, &Options::gfm());
        assert_eq!(
            html(&markdown),
            html(source),
            "{source:?} should round-trip"
        );
    }
}

#[test]
fn table_cells_encode_whitespace_at_their_edges() {
    // #109: the parser trims spaces and tabs at the edges of a cell, so they are encoded there.
    for (source, expected) in [
        ("| a&#x20; |\n| - |\n", "| a&#x20; |\n| --- |\n"),
        ("| &#x20;a |\n| - |\n", "| &#x20;a |\n| --- |\n"),
        ("| &#x9;a&#x9; |\n| - |\n", "| &#x9;a&#x9; |\n| --- |\n"),
        ("| &#x20; |\n| - |\n", "| &#x20; |\n| --- |\n"),
        ("| a &#x20; b |\n| - |\n", "| a   b |\n| --- |\n"),
        (
            "| www.a.b.&#x20; |\n| - |\n",
            "| www.a.b.&#x20; |\n| --- |\n",
        ),
        ("| www.&#x20; |\n| - |\n", "| www.&#x20; |\n| --- |\n"),
        ("| www\\.w&#x20; |\n| - |\n", "| www\\.w&#x20; |\n| --- |\n"),
        ("| a\\\\&#x20; |\n| - |\n", "| a\\\\&#x20; |\n| --- |\n"),
        ("| *a*&#x20; |\n| - |\n", "| *a*&#x20; |\n| --- |\n"),
        ("| `a`&#x20; |\n| - |\n", "| `a`&#x20; |\n| --- |\n"),
        (
            "| a | &#x20;b |\n| - | - |\n",
            "| a | &#x20;b |\n| --- | --- |\n",
        ),
    ] {
        let document = support::normalized(Document::parse(source, &ParseOptions::gfm()).unwrap());
        let markdown = to_markdown(&document).unwrap();
        assert_eq!(markdown, expected, "{source:?}");
        let html = |value: &str| to_html_with_options(value, &Options::gfm());
        assert_eq!(
            html(&markdown),
            html(source),
            "{source:?} should round-trip"
        );
        let reparsed =
            support::normalized(Document::parse(markdown.as_str(), &ParseOptions::gfm()).unwrap());
        assert_eq!(to_markdown(&reparsed).unwrap(), markdown, "{source:?}");
    }
}

#[test]
fn table_cells_escape_pipes_in_reference_labels() {
    // In a cell, `\|` is a pipe in a label too, as cmark-gfm takes the backslash before each
    // pipe out of a cell before reading it (#209), so a label is written with its pipes escaped
    // and binds the definition whose label has them bare.
    for (source, expected, linked) in [
        (
            "| [x][a\\|b] |\n| - |\n\n[a|b]: c\n",
            "| [x][a\\|b] |\n| --- |\n\n[a|b]: c\n",
            true,
        ),
        (
            "| [x][a\\|b] |\n| - |\n\n[a\\|b]: c\n",
            "| \\[x]\\[a\\|b] |\n| --- |\n\n[a\\|b]: c\n",
            false,
        ),
        (
            "| [x][a\\\\\\|b] |\n| - |\n\n[a\\\\|b]: c\n",
            "| [x][a\\\\\\|b] |\n| --- |\n\n[a\\\\|b]: c\n",
            true,
        ),
        (
            "| [a\\\\\\|b] |\n| - |\n\n[a\\\\|b]: c\n",
            "| [a\\\\\\|b] |\n| --- |\n\n[a\\\\|b]: c\n",
            true,
        ),
    ] {
        let document = Document::parse(source, &ParseOptions::gfm()).unwrap();
        let markdown = to_markdown(&document).unwrap();
        assert_eq!(markdown, expected, "{:?}", source);
        let html = to_html_with_options(&markdown, &Options::gfm());
        assert!(
            html.starts_with("<table>"),
            "a pipe in the label should not split the cell: {:?}",
            html
        );
        assert_eq!(html.contains("<a href=\"c\">"), linked, "{:?}", html);
        let reparsed = Document::parse(&markdown, &ParseOptions::gfm()).unwrap();
        assert_eq!(to_markdown(&reparsed).unwrap(), expected, "{:?}", source);
    }
}

/// A bare pipe in an edited label is written escaped, so that it does not split the cell, and the
/// reference is written only where the dialect reads the escaped pipe back as the label holds it,
/// as cmark-gfm does, and refused where it keeps the escape in the label (#209).
#[test]
fn table_cells_escape_bare_pipes_in_edited_reference_labels() {
    let document = Document::parse("| [x][a] |\n| - |\n\n[a]: c\n", &ParseOptions::gfm()).unwrap();
    let link = document
        .descendants(document.root())
        .find(|&id| {
            matches!(
                document.node(id).unwrap().kind,
                EventKind::Start(Tag::Link { .. })
            )
        })
        .unwrap();
    let definition = document
        .descendants(document.root())
        .find(|&id| {
            matches!(
                document.node(id).unwrap().kind,
                EventKind::Definition { .. }
            )
        })
        .unwrap();
    let mut editor = document.edit(Default::default());
    support::fixture::set_reference(&mut editor, link, ReferenceKind::Full, Text::Literal("a|b"))
        .unwrap();
    editor
        .set_kind(
            definition,
            EventKind::Definition {
                label: Text::Literal("a|b"),
                destination: Text::Literal("c"),
                title: None,
            },
        )
        .unwrap();
    let document = commit_unchanged(editor);
    let decodes = to_html_with_options("| [x][a\\|b] |\n| - |\n\n[a|b]: c\n", &Options::gfm())
        .contains("<a href");
    match to_markdown(&document) {
        Ok(markdown) => {
            assert!(decodes, "{:?}", markdown);
            assert_eq!(markdown, "| [x][a\\|b] |\n| --- |\n\n[a|b]: c\n");
            let html = to_html_with_options(&markdown, &Options::gfm());
            assert!(html.contains("<th><a href=\"c\">x</a></th>"), "{:?}", html);
        }
        Err(error) => {
            assert!(!decodes);
            assert_eq!(error.rule_id, "unwritable-node");
        }
    }
}

#[test]
fn labels_keep_their_raw_text() {
    for source in [
        "[a\\]b]\n\n[a\\]b]: c\n",
        "[x][a\\*b\\\\]\n\n[a\\*b\\\\]: c\n",
        "[a|b]\n\n[a|b]: c\n",
        "| [x][a|b] |\n| - |\n\n[a|b]: c\n",
    ] {
        let document = Document::parse(source, &ParseOptions::gfm()).unwrap();
        let markdown = to_markdown(&document).unwrap();
        assert_eq!(markdown, source);
    }
}

/// A label is written as it is, so an edited one with a bracket without a backslash before it, or
/// a final backslash, which would not read back, is rejected, and one that escapes them is written
/// as it is (#192).
#[test]
fn edited_labels_are_written_as_they_are() {
    let document = Document::parse("[a]: c\n", &ParseOptions::gfm()).unwrap();
    let definition = document
        .descendants(document.root())
        .find(|&id| {
            matches!(
                document.node(id).unwrap().kind,
                EventKind::Definition { .. }
            )
        })
        .unwrap();
    let definition_of = |label| EventKind::Definition {
        label: Text::Literal(label),
        destination: Text::Literal("c"),
        title: None,
    };
    let mut editor = document.edit(Default::default());
    assert!(matches!(
        editor.set_kind(definition, definition_of("a[b\\")),
        Err(base_markdown::stream::StreamError::InvalidValue)
    ));
    editor
        .set_kind(definition, definition_of("a\\[b\\\\"))
        .unwrap();
    let document = commit_unchanged(editor);
    let markdown = to_markdown(&document).unwrap();
    assert_eq!(markdown, "[a\\[b\\\\]: c\n");
    let reparsed = Document::parse(markdown.as_str(), &ParseOptions::gfm()).unwrap();
    assert_eq!(to_markdown(&reparsed).unwrap(), markdown);
}

/// A lazy line that would be a delimiter row reads as text after a paragraph in a container, but
/// once the container is written before it, it would start a table, so its first character is
/// escaped. This is also the case after a definition, whose last line is the header (#146).
#[test]
fn lazy_delimiter_rows_in_containers_stay_text() {
    for (source, expected) in [
        ("[^r]: u\n| - |", "[^r]: u\n    \\| - |\n"),
        ("- [R]: u\n| - |", "- [R]: u\n  \\| - |\n"),
        ("- u\n| - |", "- u\n  \\| - |\n"),
        ("> u\n| - |", "> u\n> \\| - |\n"),
        ("- a\n  b\n| - |", "- a\n  b\n  \\| - |\n"),
        ("- a\n| b\n| - |", "- a\n  | b\n  \\| - |\n"),
        ("- a\n|b|\n:-", "- a\n  |b|\n  \\:-\n"),
        ("- a\n  b | c\n| - | - |", "- a\n  b | c\n  \\| - | - |\n"),
        ("- a\n\\| - |", "- a\n  \\| - |\n"),
        // A row with other cells than its header, or a table, is written as it is.
        ("- a\n| - | - |", "- a\n  | - | - |\n"),
        ("- | a |\n  | - |", "- | a |\n  | --- |\n"),
        ("> a\n> | - |", "> | a |\n> | --- |\n"),
    ] {
        let document = Document::parse(source, &ParseOptions::gfm()).unwrap();
        let markdown = to_markdown(&document).unwrap();
        assert_eq!(markdown, expected, "{source:?}");
        let html = |value: &str| to_html_with_options(value, &Options::gfm());
        assert_eq!(
            html(&markdown).trim_end(),
            html(source).trim_end(),
            "{source:?}"
        );
        let reparsed = Document::parse(markdown.as_str(), &ParseOptions::gfm()).unwrap();
        assert_eq!(to_markdown(&reparsed).unwrap(), markdown, "{source:?}");
    }
}

/// A paragraph built with a line that would be a delimiter row, after a soft break, has it escaped,
/// also outside a container (#146). A line ending in text is written `&#xA;`, which starts no line
/// (#609).
#[test]
fn synthetic_delimiter_rows_in_paragraphs_stay_text() {
    for (value, soft, expected) in [
        ("a\n| - |", true, "a\n\\| - |\n"),
        ("a\n- | -", true, "a\n\\- | -\n"),
        ("a\n:-:|", true, "a\n\\:-:|\n"),
        ("a\nb\n| - |\n| - |", true, "a\nb\n\\| - |\n\\| - |\n"),
        ("a\n| - |", false, "a&#xA;| - |\n"),
    ] {
        let document = Document::parse("", &ParseOptions::gfm()).unwrap();
        let root = document.root();
        let mut editor = document.edit(Default::default());
        let paragraph = editor
            .append_child(root, EventKind::Start(Tag::Paragraph))
            .unwrap();
        let lines: Vec<_> = if soft {
            value.split('\n').collect()
        } else {
            vec![value]
        };
        for (index, line) in lines.into_iter().enumerate() {
            if index > 0 {
                editor
                    .append_child(paragraph, EventKind::SoftBreak(Text::Literal("\n")))
                    .unwrap();
            }
            editor
                .append_child(paragraph, EventKind::Text(Text::from(line.to_string())))
                .unwrap();
        }
        let document = commit_unchanged(editor);
        let markdown = to_markdown(&document).unwrap();
        assert_eq!(markdown, expected, "{value:?}");
        let reparsed = Document::parse(markdown.as_str(), &ParseOptions::gfm()).unwrap();
        assert_eq!(to_markdown(&reparsed).unwrap(), markdown, "{value:?}");
        let html = to_html_with_options(&markdown, &Options::gfm());
        assert!(!html.contains("<table>"), "{}", html);
    }
}

/// Checking each line of a block for a delimiter row, and escaping the ones that are, takes time
/// linear in the block (#146).
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn delimiter_row_escapes_scale_linearly() {
    type Build = fn(usize) -> String;
    let cases: [(&str, Build); 3] = [
        ("rows", |count| format!("- a\n{}", "| - |\n".repeat(count))),
        ("headers", |count| {
            format!("- a\n{}| - |\n", "| b\n".repeat(count))
        }),
        ("quoted", |count| {
            format!("> a\n{}", "| - |\n".repeat(count))
        }),
    ];
    for (label, build) in cases {
        assert_linear(label, 1 << 7, |count| {
            let document = Document::parse(build(count), &ParseOptions::gfm()).unwrap();
            timed(|| {
                to_markdown(&document).unwrap();
            })
        });
    }
}

/// Output is read with the document's own options (#257), so a table parsed as text without
/// them is written as it is, and reads back as text under them; under options with tables, its
/// delimiter row is escaped, as it would otherwise read back as a table.
#[test]
fn tables_parsed_as_text_stay_text() {
    let source = "| a | b |\n| --- | :-: |\n| c | d |\n";
    let document = Document::parse(source, &ParseOptions::commonmark()).unwrap();
    let markdown = to_markdown(&document).unwrap();
    assert_eq!(markdown, source);
    let html = to_html_with_options(&markdown, &Options::commonmark());
    assert!(!html.contains("<table>"), "{}", html);

    let source = "| a | b |\n\\| --- | :-: |\n";
    let document = support::normalized(Document::parse(source, &ParseOptions::default()).unwrap());
    let markdown = to_markdown(&document).unwrap();
    assert_eq!(markdown, "| a | b |\n\\| --- | :-: |\n");
    let html = to_html_with_options(&markdown, &Options::default());
    assert!(!html.contains("<table>"), "{}", html);
}

/// A document of one table of columns aligned as `alignments`, whose head is the first of `rows`
/// and body the others, each of cells of those texts. It is given as events, as a producer gives
/// one, so that the writer meets the table as it is built, which edits, whose commit normalizes,
/// would not leave.
fn built_table(alignments: &[AlignKind], rows: &[&[&str]]) -> Document<String> {
    use base_markdown::stream::{Event, TagKind};
    let mut events = vec![
        EventKind::Start(Tag::Document {
            line_ending: None,
            frontmatter: None,
        }),
        EventKind::Start(Tag::Table {
            alignments: alignments.into(),
        }),
        EventKind::Start(Tag::TableHead),
    ];
    for (index, cells) in rows.iter().enumerate() {
        if index == 1 {
            events.push(EventKind::End(TagKind::TableHead));
            events.push(EventKind::Start(Tag::TableBody));
        }
        events.push(EventKind::Start(Tag::TableRow));
        for value in *cells {
            events.push(EventKind::Start(Tag::TableCell));
            events.push(EventKind::Text(Text::from(value.to_string())));
            events.push(EventKind::End(TagKind::TableCell));
        }
        events.push(EventKind::End(TagKind::TableRow));
    }
    if rows.len() > 1 {
        events.push(EventKind::End(TagKind::TableBody));
    } else {
        events.push(EventKind::End(TagKind::TableHead));
        events.push(EventKind::Start(Tag::TableBody));
        events.push(EventKind::End(TagKind::TableBody));
    }
    events.push(EventKind::End(TagKind::Table));
    events.push(EventKind::End(TagKind::Document));
    let mut builder = base_markdown::AstBuilder::new();
    builder
        .consume(
            &mut events
                .into_iter()
                .map(|kind| Ok(Event { kind, span: 0..0 })),
            usize::MAX,
        )
        .unwrap();
    builder.finish(String::new()).unwrap()
}

#[test]
fn rows_are_written_with_the_cells_they_have() {
    // Each row is written with its cells, and a row of none with one empty cell, and the
    // delimiter row has a cell for each cell of the head, which defines the columns, aligned as
    // the table aligns its column, or not where it has no alignment for it, as normalizing gives
    // them, so that the table reads back as the normalized one.
    for (alignments, rows, expected) in [
        (
            &[AlignKind::Left, AlignKind::Right][..],
            &[&["a"][..], &[], &["b", "c", "d"]][..],
            "| a |\n| :--- |\n|  |\n| b | c | d |\n",
        ),
        (
            &[AlignKind::Center],
            &[&["a", "b"][..], &["c"]],
            "| a | b |\n| :---: | --- |\n| c |\n",
        ),
        (&[], &[&[][..], &["c"]], "|  |\n| --- |\n| c |\n"),
    ] {
        let document = built_table(alignments, rows);
        let output = to_markdown(&document).unwrap();
        assert_eq!(output, expected);
        let normalized = support::normalized(document.clone());
        assert_eq!(to_markdown(&normalized).unwrap(), output);
        let read = Document::parse(output.as_str(), &ParseOptions::default()).unwrap();
        assert!(unchanged_by_normalize(&read));
        assert_eq!(to_markdown(&read).unwrap(), output);
    }
}

#[test]
fn tables_that_the_limit_would_end_early_are_refused() {
    // The parser ends a table once the rows before a row lack more than 16,384 cells of its
    // columns. A built table whose rows lack that many before its last row would read back cut,
    // so the writer refuses it; one that lacks that many only with its last row reads back whole,
    // and the parser then ends it there.
    let head = vec!["h"; 129];
    let mut rows: Vec<&[&str]> = vec![&head];
    let narrow: &[&str] = &["r"];
    rows.extend(std::iter::repeat_n(narrow, 129));
    let whole = built_table(&[], &rows);
    let normalized = support::normalized(whole.clone());
    let mut output = to_markdown(&normalized).unwrap();
    assert!(output.ends_with("| r |\n| r |\n"), "{}", output);
    rows.push(narrow);
    let cut = support::normalized(built_table(&[], &rows));
    let error = to_markdown(&cut).unwrap_err();
    assert_eq!(error.rule_id, "unwritable-node");
    // A paragraph after the whole table reads back after it.
    let root = normalized.root();
    let mut editor = normalized.edit(Default::default());
    let paragraph = editor
        .append_child(root, EventKind::Start(Tag::Paragraph))
        .unwrap();
    editor
        .append_child(paragraph, EventKind::Text(Text::Literal("z")))
        .unwrap();
    // The commit normalizes the tree before it is written.
    let normalized = editor.commit();
    output = to_markdown(&normalized).unwrap();
    assert!(output.ends_with("| r |\n\nz\n"), "{}", output);
    let read = Document::parse(output.as_str(), &ParseOptions::default()).unwrap();
    assert_eq!(to_markdown(&read).unwrap(), output);
}
