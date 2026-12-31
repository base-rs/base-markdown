// Released under the MIT License.
// Copyright, 2026-2027, by Samuel Williams.

//! Labels of references, definitions and footnotes: every label the parser reads is one that can
//! be assigned, and normalizing gives each the shape that reads back wherever it is written.

mod support;

use base_markdown::stream::Target;
use base_markdown::{
    markdown::to_markdown,
    stream::{EventKind, Reference, Tag, Text},
    to_html, Document, Editor, LineWrapping, MarkdownOptions, NodeId, ParseOptions, ReferenceKind,
    View,
};
use support::fixture::to_markdown_with_options;
use support::linear::timed;
use support::session::Read;
use support::unchanged_by_normalize;

/// The label a node is written with, if it has one.
fn label_of<'id, 'a>(document: &'a impl Read<'id>, kind: &'a EventKind<'_>) -> Option<&'a str> {
    label_in(document.source(), kind)
}

/// The label a node is written with, if it has one, over `source`.
fn label_in<'a>(source: &'a str, kind: &'a EventKind<'_>) -> Option<&'a str> {
    let label = match kind {
        EventKind::Start(Tag::Link(target) | Tag::Image(target)) => &target.reference()?.label,
        EventKind::Definition { label, .. } => label,
        EventKind::FootnoteReference { identifier, label }
        | EventKind::Start(Tag::FootnoteDefinition { identifier, label }) => {
            label.as_ref().unwrap_or(identifier)
        }
        _ => return None,
    };
    Some(label.resolve(source).unwrap())
}

/// The nodes of `document` with a label, in document order.
fn labelled<'id>(document: &impl Read<'id>) -> Vec<NodeId<'id>> {
    document
        .descendants(document.root_id())
        .filter(|&id| label_of(document, document.node(id).unwrap().kind()).is_some())
        .collect()
}

/// The nodes with a label of the document that `view` reads, in document order.
fn labelled_in<'id>(view: View<'_, 'id, String>) -> Vec<NodeId<'id>> {
    view.root()
        .descendants()
        .filter(|node| label_in(view.source(), node.kind()).is_some())
        .map(|node| node.id())
        .collect()
}

/// The labels of `document`, in document order.
fn labels(document: &Document<String>) -> Vec<String> {
    document
        .root()
        .descendants()
        .filter_map(|node| label_in(document.source(), node.kind()).map(str::to_owned))
        .collect()
}

fn parse(source: &str) -> Document<String> {
    Document::parse(source.to_owned(), &ParseOptions::default()).unwrap()
}

/// Normalize `document`, which then reads back from its Markdown as the same labels and the same
/// Markdown, and return that Markdown.
fn normalized(document: Document<String>) -> String {
    let document = support::normalized(document);
    assert!(unchanged_by_normalize(&document));
    let markdown = to_markdown(&document).unwrap();
    let reparsed = support::normalized(parse(&markdown));
    assert_eq!(labels(&reparsed), labels(&document), "{:?}", markdown);
    assert_eq!(to_markdown(&reparsed).unwrap(), markdown);
    markdown
}

/// Documents dense with labels, from a linear congruential generator seeded with `seed`, so each
/// run tests the same documents: labels of pieces that start a block on a line of one, interrupt
/// one or are tabs, in definitions, references and footnotes, in containers whose prefixes, such
/// as `>` before a tab, can consume only part of a tab, with lazy lines.
fn sources(count: usize, seed: u64) -> Vec<String> {
    let pieces = [
        "a", "b", "ΐ", "\\", "\\]", "\\[", "\\\\", "]", "[", "\t", " ", "  ", "\n", "\r\n", "\n\n",
        "\n\t", "\n    ", "\n  \t", "\n\t  ", "# ", "#", "> ", "- ", "-", "+ ", "* ", "1. ", "2. ",
        "```", "~~~", "===", "---", "***", "<div>", "<span>", "<!--", "|", "| - |", "|-|", ":-:",
        "^", ":", "\t\t\t\t", "    ",
    ];
    // What the first line of each construct starts with, and what each line after it does,
    // unless it is lazy.
    let containers = [
        ("", ""),
        ("", ""),
        ("> ", "> "),
        (">", ">"),
        (">", ">\t"),
        ("> ", ">\t"),
        ("- ", "  "),
        ("- ", "\t"),
        ("1. ", "   "),
        ("1. ", "\t"),
        ("  ", "  "),
        ("\t", "\t"),
        ("   ", "   "),
    ];
    let mut state = seed;
    let mut next = |bound: usize| {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (state >> 33) as usize % bound
    };
    (0..count)
        .map(|_| {
            let mut label = String::new();
            for _ in 0..1 + next(8) {
                label.push_str(pieces[next(pieces.len())]);
            }
            let mut source = String::new();
            for _ in 0..1 + next(6) {
                let construct = match next(7) {
                    0 => format!("[{}]: /u", label),
                    1 => format!("[x][{}]", label),
                    2 => format!("[{}][]", label),
                    3 => format!("[{}]", label),
                    4 => format!("![x][{}]", label),
                    5 => format!("[^{}]", label),
                    _ => format!("[^{}]: x", label),
                };
                let (first, rest) = containers[next(containers.len())];
                for (index, line) in construct.split('\n').enumerate() {
                    if index > 0 {
                        source.push('\n');
                        if next(3) > 0 {
                            source.push_str(rest);
                        }
                    } else {
                        source.push_str(first);
                    }
                    source.push_str(line);
                }
                source.push_str(["\n", "\n\n", " ", "\n===\n", "\n# a\n", "\n| - |\n"][next(6)]);
            }
            source
        })
        .collect()
}

/// Assign each label of the document that `editor` edits back to its node, which must accept it,
/// and return how many.
fn reassign(editor: &mut Editor<'_, String>, source: &str) -> usize {
    let ids = labelled_in(editor.view());
    for &id in &ids {
        let kind = editor.view().node(id).unwrap().kind().clone();
        editor
            .set_kind(id, kind.clone())
            .unwrap_or_else(|error| panic!("{:?}: {:?}: {:?}", source, kind, error));
    }
    ids.len()
}

/// Every label the parser reads can be assigned back to its node: the rule that rejects a label
/// at assignment admits each the parser produces (#192). Normalizing then gives labels that read
/// back as themselves.
#[test]
fn every_parsed_label_is_valid() {
    let mut seen = 0;
    for source in sources(2000, 0x2545_f491_4f6c_dd1d) {
        let document = parse(&source).edit(MarkdownOptions::default(), |mut editor| {
            seen += reassign(&mut editor, &source);
            // Normalized in the session, so that a document with no label, in which nothing is
            // reassigned and whose commit alone gives it back as it is, is normalized too.
            support::session::normalize_and_commit(editor)
        });
        assert!(unchanged_by_normalize(&document), "{:?}", source);
        // A definition whose label starts with `^` reads back as a footnote definition where it
        // starts a block, which it does unless it continues another definition lazily.
        let footnote_like = document.root().descendants().any(|node| {
            matches!(
                node.kind(),
                EventKind::Definition { label, .. }
                    if label.resolve(document.source()).unwrap().starts_with('^')
            )
        });
        if !footnote_like {
            let normalized =
                to_markdown(&document).unwrap_or_else(|e| panic!("{:?} {:?}", source, e));
            let reparsed = support::normalized(parse(&normalized));
            assert_eq!(
                labels(&reparsed),
                labels(&document),
                "{:?} {:?}",
                source,
                normalized
            );
        }
        document.edit(MarkdownOptions::default(), |mut editor| {
            reassign(&mut editor, &source)
        });
    }
    assert!(seen > 1000, "{}", seen);
}

/// Every parsed label can be assigned back before and after normalizing (#192).
#[test]
fn labels_parsed_with_any_options_are_valid() {
    let mut options = vec![
        ParseOptions::default(),
        ParseOptions::gfm(),
        ParseOptions::commonmark(),
    ];
    for index in 0..5 {
        let mut off = ParseOptions::default();
        *[
            &mut off.frontmatter,
            &mut off.autolink_literal,
            &mut off.footnote,
            &mut off.table,
            &mut off.task_list_item,
        ][index] = false;
        options.push(off);
    }
    // Strikethrough off keeps its place after `footnote`, as each entry's corpus is
    // seeded by its index.
    let off = ParseOptions {
        strikethrough: base_markdown::Strikethrough::Off,
        ..ParseOptions::default()
    };
    options.insert(6, off);
    let off = ParseOptions {
        inline_code_info: false,
        ..ParseOptions::default()
    };
    options.push(off);
    // Appended, so each earlier entry keeps its index and corpus.
    let off = ParseOptions {
        html_block_blank_lines: false,
        ..ParseOptions::default()
    };
    options.push(off);
    let off = ParseOptions {
        html_tag_namespaces: false,
        ..ParseOptions::default()
    };
    options.push(off);
    let cases: Vec<(&ParseOptions, String)> = options
        .iter()
        .enumerate()
        .flat_map(|(index, options)| {
            sources(450, 0x9e37_79b9_7f4a_7c15 ^ index as u64)
                .into_iter()
                .map(move |source| (options, source))
        })
        .collect();
    let seen: usize = support::parallel::map(cases.len(), |case| {
        let (options, source) = &cases[case];
        let source = source.clone();
        {
            let document = Document::parse(source.clone(), options)
                .unwrap_or_else(|error| panic!("{:?} {:?}: {:?}", options, source, error));
            let compile = base_markdown::Options::default().compile;
            let mut rendered = String::new();
            let mut renderer =
                base_markdown::EventHtmlRenderer::new(&source, &compile, &mut rendered);
            for event in base_markdown::EventParser::new(&source, options) {
                renderer
                    .event(event.unwrap())
                    .unwrap_or_else(|error| panic!("{:?} {:?}: {:?}", options, source, error));
            }
            let mut html = String::new();
            document
                .render_html(&base_markdown::Options::default().compile, &mut html)
                .unwrap();
            let (seen, document) = document.edit(MarkdownOptions::default(), |mut editor| {
                let seen = reassign(&mut editor, &source);
                let document = support::session::normalize_and_commit(editor);
                assert!(
                    unchanged_by_normalize(&document),
                    "{:?} {:?}",
                    options,
                    source
                );
                (seen, document)
            });
            // Reassigned after normalizing, the labels are written as the session leaves them,
            // which its commit, normalizing a normalized tree, does not change.
            let (document, unchanged) = document.edit(MarkdownOptions::default(), |mut editor| {
                reassign(&mut editor, &source);
                support::session::normalize_and_compare(editor)
            });
            assert!(unchanged, "{:?} {:?}", options, source);
            to_markdown(&document).unwrap_or_else(|e| panic!("{:?} {:?}", source, e));
            seen
        }
    })
    .into_iter()
    .sum();
    assert!(seen > 2000, "{}", seen);
}

/// A container prefix can consume only part of a tab, and the columns it leaves are part of the
/// line, so the parser writes them into a label as spaces: a line indented four columns in the
/// source is indented four in its label, and continues it however it is written (#192).
#[test]
fn labels_keep_the_columns_of_tabs_that_containers_partly_consume() {
    for (source, label) in [
        (">[\n>\t  ```]:/", "\n    ```"),
        ("> [x][a\n>\t  ```]\n\n[a ```]: /u", "a\n    ```"),
        ("> [x][a\n>\t  # b]\n\n[a # b]: /u", "a\n    # b"),
        ("- [x][a\n\t  > b]\n\n[a > b]: /u", "a\n    > b"),
        (">[a\n>\t  - b]: /u", "a\n    - b"),
        ("- [a\n\t  # b]: /u", "a\n    # b"),
        ("> [^a\n>\t  b]\n\n[^a b]: x", "^a\n    b"),
        ("> [x][a\n>\t\tb]\n\n[a b]: /u", "a\n  \tb"),
    ] {
        let document = parse(source);
        assert_eq!(labels(&document)[0], label, "{:?}", source);
        // Normalizing changes nothing but how text is split: a paragraph in a container holds its
        // text split at each line ending, which it joins.
        let (document, before) = document.edit(MarkdownOptions::default(), |mut editor| {
            reassign(&mut editor, source);
            let before = support::fixture::canonical_of_view(editor.view());
            (support::session::normalize_and_commit(editor), before)
        });
        assert_eq!(
            support::fixture::canonical(&document),
            before,
            "{:?}",
            source
        );
        let markdown = to_markdown(&document).unwrap();
        assert_eq!(normalized(document), markdown);
        assert_eq!(
            to_html(&markdown).trim_end(),
            to_html(source).trim_end(),
            "{:?}",
            source
        );
    }
}

/// The serializer writes a label as it is, as escaping it would change it: a line of one that
/// starts with what would start a block only where it is not, such as `#b`, reads back (#192).
#[test]
fn labels_are_written_as_they_are() {
    for source in [
        "[a #b]: /u\n\n[x][a\n#b]\n",
        "[a =b]: /u\n\n[x][a\n=b]\n",
        "[a <b]: /u\n\n[x][a\n<b]\n",
        "[a 2. b]: /u\n\n[x][a\n2. b]\n",
        "[a\n#b]: /u\n\n[x][a #b]\n",
        "[a\\[b]: /u\n\n[x][a\\[b]\n",
        "[^a]: x\n\n[^a\n]\n",
    ] {
        let document = parse(source);
        assert_eq!(to_markdown(&document).unwrap(), source);
        assert_eq!(normalized(document), source);
        assert_eq!(
            to_html(source),
            to_html(&to_markdown(&parse(source)).unwrap())
        );
    }
}

/// A tab in a label counts as one byte towards the 1,000 the parser reads, as cmark-gfm counts
/// it, wherever it is, so a label of tabs reads back as it is and normalizing keeps it.
#[test]
fn tabs_in_labels_count_as_one_byte() {
    let tabs = "\t".repeat(996);
    let source = format!("[{tabs}aaaa]: /u\n\n[xx][{tabs}aaaa]\n\n[^{tabs}aaaa]\n\n[^aaaa]: x\n");
    let document = parse(&source);
    assert_eq!(
        labels(&document),
        [
            format!("{tabs}aaaa"),
            format!("{tabs}aaaa"),
            format!("{tabs}aaaa"),
            "aaaa".into(),
        ]
    );
    assert!(unchanged_by_normalize(&document));
    assert_eq!(normalized(document), source);
    // One more is too long, and the reference is text, but for `[xx]` before the `[` that starts
    // no label, which is a shortcut reference with unbound references, bound or not.
    let source = format!("[\t{tabs}aaaa]: /u\n\n[xx][\t{tabs}aaaa]\n");
    assert_eq!(labels(&parse(&source)), ["xx"]);
}

/// A line of a label after the first that starts with a tab starts a block where the tab spans
/// fewer than four columns, so normalizing makes its tabs four spaces each (#192).
#[test]
fn normalizing_indents_label_lines_that_start_a_block_at_some_columns() {
    let source = "[a\n\t# b]: /u\n[a #b]: /v\n\n[x][a\n\t# b] [y][a\n\t#b]\n";
    let document = parse(source);
    assert!(!unchanged_by_normalize(&document));
    let markdown = normalized(document);
    assert_eq!(
        markdown,
        "[a\n    # b]: /u\n\n[a #b]: /v\n\n[x][a\n    # b] [y][a\n\t#b]\n"
    );
    // Written in a list item, where the tab would span two columns, it still reads back.
    let document = support::normalized(parse(&format!("- {}", markdown.replace('\n', "\n  "))));
    assert_eq!(
        labels(&document),
        ["a\n    # b", "a #b", "a\n    # b", "a\n\t#b"]
    );
}

/// A label is written as it is, so a heading that holds one with a line ending is written setext,
/// even when line endings are unwrapped (#192).
#[test]
fn headings_with_labels_that_hold_line_endings_are_setext() {
    let source = "[a b]: /u\n\n[x][a\nb]\n===\n";
    let document = parse(source);
    let expected = "[a b]: /u\n\n[x][a\nb]\n==\n";
    assert_eq!(to_markdown(&document).unwrap(), expected);
    let unwrap = MarkdownOptions {
        line_wrapping: LineWrapping::Unwrap,
        ..MarkdownOptions::default()
    };
    assert_eq!(
        to_markdown_with_options(&document, &unwrap).unwrap(),
        expected
    );
    assert_eq!(to_html(expected), to_html(source));
    assert_eq!(normalized(document), expected);
    // A footnote call's label too.
    let document = parse("[^a]\n===\n\n[^a]: x\n");
    document.edit(MarkdownOptions::default(), |mut editor| {
        let call = labelled(&editor)[0];
        editor
            .set_kind(
                call,
                EventKind::FootnoteReference {
                    identifier: Text::Literal("A"),
                    label: Some(Text::Literal("a\n")),
                },
            )
            .unwrap();
        assert_eq!(
            normalized(support::session::normalize_and_commit(editor)),
            "[^a\n]\n=\n\n[^a]: x\n"
        );
    });
    // In an item of a tight list, a setext heading after a paragraph needs a blank line, so
    // normalizing makes the list loose.
    let document = parse("- p\n\n  [x][a\n  b]\n  ===\n\n[a b]: /u\n");
    let (document, unchanged) = document.edit(MarkdownOptions::default(), |mut editor| {
        let list = editor.children(editor.root_id()).next().unwrap();
        editor
            .set_kind(
                list,
                EventKind::Start(Tag::List {
                    tight: true,
                    start: None,
                }),
            )
            .unwrap();
        support::session::normalize_and_compare(editor)
    });
    assert!(!unchanged);
    assert_eq!(
        normalized(document),
        "- p\n\n  [x][a\n  b]\n  ==\n\n[a b]: /u\n"
    );
}

/// An ATX heading or a table cell is written on one line, so normalizing makes each run of
/// whitespace with a line ending in a label there one space, which matches the same (#192).
#[test]
fn normalizing_spaces_line_endings_in_labels_written_on_one_line() {
    let reference = |label: &str| {
        EventKind::Start(Tag::Link(Target::Reference(Box::new(Reference {
            kind: ReferenceKind::Full,
            label: Text::from(label.to_owned()),
        }))))
    };
    let document = parse("### [x][a b]\n\n[a b]: /u\n");
    let (document, unchanged) = document.edit(MarkdownOptions::default(), |mut editor| {
        let link = labelled(&editor)[0];
        editor.set_kind(link, reference("a\n  b")).unwrap();
        support::session::normalize_and_compare(editor)
    });
    assert!(!unchanged);
    assert_eq!(normalized(document), "### [x][a b]\n\n[a b]: /u\n");
    // On one line, a label is no longer than it was, as each run of whitespace becomes one space,
    // where a line ending counted one and the whitespace after it none.
    // A footnote call in a table cell.
    let document = parse("| [^a] |\n| - |\n\n[^a]: x\n");
    let (document, unchanged) = document.edit(MarkdownOptions::default(), |mut editor| {
        let call = labelled(&editor)[0];
        editor
            .set_kind(
                call,
                EventKind::FootnoteReference {
                    identifier: Text::Literal("A"),
                    label: Some(Text::Literal("\na\n")),
                },
            )
            .unwrap();
        support::session::normalize_and_compare(editor)
    });
    assert!(!unchanged);
    assert_eq!(normalized(document), "| [^ a ] |\n| --- |\n\n[^a]: x\n");
}

/// Indent lines of edited labels that could start a block (#192).
#[test]
fn normalizing_indents_label_lines_that_start_a_block() {
    let document = parse("[a # b]: /u\n\n[a > b]: /u\n\n[x][a > b] [^```]\n\n[^```]: x\n");
    let (document, unchanged) = document.edit(MarkdownOptions::default(), |mut editor| {
        let ids = labelled(&editor);
        for (&id, kind) in [ids[0], ids[2], ids[3]].iter().zip([
            EventKind::Definition {
                label: Text::Literal("a\n# b"),
                destination: Text::Literal("/u"),
                title: None,
            },
            EventKind::Start(Tag::Link(Target::Reference(Box::new(Reference {
                kind: ReferenceKind::Full,
                label: Text::Literal("a\n  > b"),
            })))),
            EventKind::FootnoteReference {
                identifier: Text::Literal("```"),
                label: Some(Text::Literal("\n ```")),
            },
        ]) {
            editor.set_kind(id, kind).unwrap();
        }
        support::session::normalize_and_compare(editor)
    });
    assert!(!unchanged);
    assert_eq!(
        normalized(document),
        "[a\n    # b]: /u\n\n[a > b]: /u\n\n[x][a\n    > b] [^\n    ```]\n\n[^```]: x\n"
    );
}

/// A line of a label after its first that could be a table's delimiter row would start a table
/// under the right line before it, which for the second line is what is written before the
/// label, so normalizing indents every such line four columns, whatever the line before it, and
/// the reference reads back as itself (#192).
#[test]
fn label_lines_that_would_be_delimiter_rows_read_back() {
    let reference = |label: &'static str| {
        EventKind::Start(Tag::Link(Target::Reference(Box::new(Reference {
            kind: ReferenceKind::Full,
            label: Text::Literal(label),
        }))))
    };
    let document = parse(
        "[x][a b |-| c] [x][a b :-: c] [x][a | - | c] [^a]\n\n[a b |-| c]: /u\n\n[a b :-: c]: /u\n\n[a | - | c]: /u\n\n[d]: /u\n\n[^a]: x\n",
    );
    let (document, unchanged) = document.edit(MarkdownOptions::default(), |mut editor| {
        let ids = labelled(&editor);
        for (&id, kind) in ids.iter().zip([
            reference("a\nb\n|-|\nc"),
            reference("a\nb\n:-:\nc"),
            reference("a\n| - |\nc"),
            EventKind::FootnoteReference {
                identifier: Text::Literal("A |-| C"),
                label: Some(Text::Literal("a\n|-|\nc")),
            },
        ]) {
            editor.set_kind(id, kind).unwrap();
        }
        editor
            .set_kind(
                ids[7],
                EventKind::Definition {
                    label: Text::Literal("a\n|-|\nc"),
                    destination: Text::Literal("/u"),
                    title: None,
                },
            )
            .unwrap();
        support::session::normalize_and_compare(editor)
    });
    assert!(!unchanged);
    // No footnote definition's label holds whitespace, so a footnote call whose label does is
    // unbound, and becomes the text it reads back as, with each line ending a space.
    assert_eq!(
        to_markdown(&document).unwrap(),
        "[x][a\nb\n    |-|\nc] [x][a\nb\n    :-:\nc] [x][a\n    | - |\nc] \\[^a |-| c]\n\n[a b |-| c]: /u\n\n[a b :-: c]: /u\n\n[a | - | c]: /u\n\n[a\n    |-|\nc]: /u\n\n[^a]: x\n"
    );
    // A parsed label can hold such a line: as a lazy line in a block quote, under a head with
    // another number of cells, or parsed without tables. It is indented too, wherever the label
    // is, and then reads back as the same reference, which `normalized` checks.
    for (source, expected) in [
        (
            "> [x][a\n|-|\nb]\n\n[a |-| b]: /u",
            "> [x][a\n>     |-|\n> b]\n\n[a |-| b]: /u\n",
        ),
        (
            "> t [x][a\n|-|\nb]\n\n[a |-| b]: /u",
            "> t [x][a\n>     |-|\n> b]\n\n[a |-| b]: /u\n",
        ),
        (
            "- [x][a\n|-|\nb]\n\n[a |-| b]: /u",
            "- [x][a\n      |-|\n  b]\n\n[a |-| b]: /u\n",
        ),
        (
            "[x][a\nb|c\n|-|\nd]\n\n[a b|c |-| d]: /u",
            "[x][a\nb|c\n    |-|\nd]\n\n[a b|c |-| d]: /u\n",
        ),
        // Indented three columns, a line is still a delimiter row, so it takes four.
        (
            "> c | [x][a\n   |-|-|\nb]\n\n[a |-|-| b]: /u",
            "> c | [x][a\n>     |-|-|\n> b]\n\n[a |-|-| b]: /u\n",
        ),
    ] {
        let document = parse(source);
        assert!(!unchanged_by_normalize(&document), "{:?}", source);
        assert_eq!(normalized(document), expected);
        assert_eq!(to_html(expected), to_html(source), "{:?}", source);
    }
    // The closing bracket after the last line keeps it from being a delimiter row, so it stays.
    let source = "[x][a\nb\n|-|]\n\n[a b |-|]: /u\n";
    assert_eq!(labels(&parse(source))[0], "a\nb\n|-|");
    assert!(unchanged_by_normalize(&parse(source)));
    assert_eq!(normalized(parse(source)), source);
    let source = "[x][a\n|-|\nc]\n\n[a |-| c]: /u\n";
    let document = Document::parse(source.to_owned(), &ParseOptions::commonmark()).unwrap();
    assert_eq!(labels(&document)[0], "a\n|-|\nc");
    let markdown = normalized(document);
    assert_eq!(markdown, "[x][a\n    |-|\nc]\n\n[a |-| c]: /u\n");
    assert_eq!(
        to_html(&markdown),
        base_markdown::to_html_with_options(source, &base_markdown::Options::commonmark())
    );
}

/// Writing the labels of a line of many footnote calls takes time linear in the line, however
/// long the line is before each (#192). The line is timed against the same text with a line
/// ending for the space after each call, a control of the same size whose lines are short, so the
/// ratio of the two growths shows only work that depends on the length of the line: scanning
/// back over the line for each call grew 1.7 times the control's growth here.
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn writing_many_labels_on_a_line_is_linear() {
    let _timing = support::linear::TIMING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let text = "a".repeat(64);
    let document = |count: usize, end: char| {
        parse(&format!(
            "{}\n\n[^a]: x\n",
            format!("[^a] {text}{end}").repeat(count)
        ))
    };
    let documents = [
        document(1 << 12, ' '),
        document(1 << 14, ' '),
        document(1 << 12, '\n'),
        document(1 << 14, '\n'),
    ];
    let mut ratios = Vec::new();
    // Noise makes linear work look slower only now and then, so a ratio over the bound is
    // measured again up to twice.
    for _ in 0..3 {
        let times: Vec<f64> = documents
            .iter()
            .map(|document| {
                timed(|| {
                    to_markdown(document).unwrap();
                })
                .as_secs_f64()
            })
            .collect();
        let ratio = (times[1] / times[0]) / (times[3] / times[2]);
        eprintln!("linear: {times:?}, {ratio:.2}x the control's growth");
        if ratio < 1.4 {
            return;
        }
        ratios.push(ratio);
    }
    panic!("the line grew {:?} times the control's growth", ratios);
}

/// With footnotes and unbound references, the parser reads a footnote call's label as the call,
/// whatever binds it: after a `]`, so `[x][^b]` is text and a call, and alone, so `[^b]` and
/// `[^b][]` are a call; and `![^` starts no image, so `![^b c]` is `!` and a link. No full
/// reference or shortcut or collapsed link has a call's label under those options, nor a shortcut
/// or collapsed image a label that starts with `^`, and each way into a tree refuses one there,
/// `append_child`, `set_kind`, `insert_from`, `DocumentBuilder` and `set_parse_options`, with
/// `StreamError::InvalidValue`, changing nothing. A label whose identifier is empty or holds
/// whitespace is no call's, and other options, `gfm()` among them, accept each of these, which
/// the commit leaves written, an image that a definition binds becoming a resource there, as
/// whether it has a spelling depends on its binding (#12). The refusal was decided by the
/// maintainer on 2026-12-30.
#[test]
fn a_reference_whose_label_is_a_calls_is_refused_where_the_options_read_calls() {
    use base_markdown::stream::{Event, StreamError, TagKind};
    use base_markdown::{DocumentBuilder, InsertOptions};
    let calls = ParseOptions::default();
    let unbound = ParseOptions {
        unbound_references: false,
        ..ParseOptions::default()
    };
    let no_footnotes = ParseOptions {
        footnote: false,
        ..ParseOptions::default()
    };
    let gfm = ParseOptions::gfm();
    fn reference(image: bool, kind: ReferenceKind, label: &'static str) -> EventKind<'static> {
        let target = Target::Reference(Box::new(Reference {
            kind,
            label: Text::Literal(label),
        }));
        EventKind::Start(if image {
            Tag::Image(target)
        } else {
            Tag::Link(target)
        })
    }
    // The first descendant of the root of `kind`.
    fn first<'id>(tree: &impl Read<'id>, kind: &dyn Fn(&EventKind<'_>) -> bool) -> NodeId<'id> {
        tree.descendants(tree.root_id())
            .find(|&id| kind(tree.node(id).unwrap().kind()))
            .unwrap()
    }
    let paragraph = |kind: &EventKind<'_>| matches!(kind, EventKind::Start(Tag::Paragraph));
    // `Err(true)` for `StreamError::InvalidValue`, which has no `PartialEq`.
    let invalid = |error: StreamError| matches!(error, StreamError::InvalidValue);
    let kinds = [
        ReferenceKind::Full,
        ReferenceKind::Shortcut,
        ReferenceKind::Collapsed,
    ];
    let labels = ["^b", "^B", "^", "^b c", "b"];
    let mut cases = Vec::new();
    for &image in &[false, true] {
        for &kind in &kinds {
            for &label in &labels {
                cases.push((image, kind, label));
            }
        }
    }
    for (image, kind, label) in cases {
        // A call's label, `^` and an identifier with no whitespace.
        let call = matches!(label, "^b" | "^B");
        let full = kind == ReferenceKind::Full;
        let refused_label = if image && !full {
            label.starts_with('^')
        } else {
            call
        };
        // A document that binds the reference, parsed without footnotes, its definition spelled
        // as the continuation of one, so that it is a link definition under any options.
        let text = if full { "x" } else { label };
        let written = match kind {
            ReferenceKind::Full => format!("[x][{}]", label),
            ReferenceKind::Shortcut => format!("[{}]", label),
            ReferenceKind::Collapsed => format!("[{}][]", label),
        };
        let bang = if image { "!" } else { "" };
        let source = format!("{}{}\n\n[d]: /e\n    [{}]: /u\n", bang, written, label);
        let bound = Document::parse(source.clone(), &no_footnotes).unwrap();
        for (options, reads) in [
            (&calls, true),
            (&unbound, false),
            (&no_footnotes, false),
            (&gfm, false),
        ] {
            let context = format!("{:?} {:?}", source, options);
            let expected = if reads && refused_label {
                Err(true)
            } else {
                Ok(())
            };
            let document = Document::parse(String::from("[y](/v) ![y](/v)\n"), options).unwrap();
            document.edit(MarkdownOptions::default(), |mut editor| {
                let block = first(&editor, &paragraph);
                let resource = first(&editor, &|node: &EventKind<'_>| {
                    matches!(
                        (node, image),
                        (EventKind::Start(Tag::Link(_)), false)
                            | (EventKind::Start(Tag::Image(_)), true)
                    )
                });
                let before = editor.view().root().descendants().count();
                let appended = editor
                    .append_child(block, reference(image, kind, label))
                    .map(drop)
                    .map_err(invalid);
                assert_eq!(appended, expected, "append_child {}", context);
                let set = editor
                    .set_kind(resource, reference(image, kind, label))
                    .map_err(invalid);
                assert_eq!(set, expected, "set_kind {}", context);
                let root = editor.root_id();
                let inserted = editor
                    .insert_from(
                        root,
                        Some(block),
                        bound.root().children(),
                        &InsertOptions::default(),
                    )
                    .map(drop)
                    .map_err(invalid);
                assert_eq!(inserted, expected, "insert_from {}", context);
                if expected.is_err() {
                    let after = editor.view().root().descendants().count();
                    assert_eq!(after, before, "{}", context);
                }
            });
            let end = |kind| {
                Ok(Event {
                    kind: EventKind::End(kind),
                    span: 0..0,
                })
            };
            let start = |kind| Ok(Event { kind, span: 0..0 });
            let events: Vec<Result<Event<'static>, StreamError>> = vec![
                start(EventKind::Start(Tag::Document {
                    line_ending: None,
                    frontmatter: None,
                })),
                start(EventKind::Start(Tag::Paragraph)),
                start(reference(image, kind, label)),
                start(EventKind::Text(Text::Literal(text))),
                end(if image { TagKind::Image } else { TagKind::Link }),
                end(TagKind::Paragraph),
                end(TagKind::Document),
            ];
            let mut builder = DocumentBuilder::with_options(options.clone());
            let built = builder
                .consume(&mut events.into_iter(), usize::MAX)
                .map(drop)
                .map_err(invalid);
            assert_eq!(built, expected, "DocumentBuilder {}", context);
            // The bound document under `options`, which, where they accept it, the commit leaves
            // written, reading back as itself.
            let committed = bound
                .clone()
                .edit(MarkdownOptions::default(), |mut editor| {
                    let set = editor.set_parse_options(options.clone()).map_err(invalid);
                    assert_eq!(set, expected, "set_parse_options {}", context);
                    let kept = if expected.is_err() {
                        &no_footnotes
                    } else {
                        options
                    };
                    assert_eq!(editor.view().parse_options(), kept, "{}", context);
                    editor.commit()
                });
            support::round_trip::assert_repaired_and_written(committed);
        }
    }
}
