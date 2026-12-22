// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

use super::{Info, OpenLabel, State};
use crate::{
    markdown::Options,
    stream::{EventKind, Tag, Text},
    Document, NodeId, ParseOptions,
};
use alloc::string::String;

fn empty() -> Document<String> {
    Document::parse(String::new(), &ParseOptions::default()).unwrap()
}
fn paragraph(document: &mut Document<String>, parent: NodeId, value: &str) -> NodeId {
    let node = document
        .append_child(parent, EventKind::Start(Tag::Paragraph))
        .unwrap();
    document
        .append_child(node, EventKind::Text(Text::from(String::from(value))))
        .unwrap();
    node
}

#[test]
fn serializes_inline_documents_and_footnote_subtrees() {
    let options = Options::default();
    let mut state = State::new(&options);
    let mut document = empty();
    let root = document.root();
    document
        .append_child(root, EventKind::Text(Text::Literal("inline")))
        .unwrap();
    assert_eq!(
        state.handle(&document, root, &Info::new("", "")).unwrap(),
        "inline"
    );

    let mut document = empty();
    let note = document
        .append_child(
            document.root(),
            EventKind::Start(Tag::FootnoteDefinition {
                identifier: Text::Literal("NOTE"),
                label: Some(Text::Literal("note")),
            }),
        )
        .unwrap();
    paragraph(&mut document, note, "first");
    paragraph(&mut document, note, "second");
    let rendered = state.handle(&document, note, &Info::new("", "")).unwrap();
    assert!(rendered.contains("    second"), "{:?}", rendered);
}

#[test]
fn handles_adjacent_text_nodes_and_phrasing_lookahead_errors() {
    let options = Options::default();
    let mut state = State::new(&options);
    let mut document = empty();
    let root = document.root();
    let node = paragraph(&mut document, root, "first");
    document
        .append_child(node, EventKind::Text(Text::Literal("second")))
        .unwrap();
    state
        .container_phrasing(&document, node, &Info::new("", ""))
        .unwrap();
    assert_eq!(core::mem::take(&mut state.output), "firstsecond");

    let emphasis = document
        .append_child(node, EventKind::Start(Tag::Emphasis))
        .unwrap();
    document
        .append_child(emphasis, EventKind::Text(Text::Literal("third")))
        .unwrap();
    let options = Options {
        emphasis: 'x',
        ..Options::default()
    };
    let error = State::new(&options)
        .container_phrasing(&document, node, &Info::new("", ""))
        .unwrap_err();
    assert_eq!(error.rule_id, "unexpected-marker");
}

#[test]
fn literal_lookahead_matches_rendering_across_scopes_and_wrapping_modes() {
    use crate::markdown::{construct_name::ConstructName, LineWrapping};
    let mut document = empty();
    let text = document
        .append_child(document.root(), EventKind::Text(Text::Literal("")))
        .unwrap();
    assert_eq!(
        State::new(&Options::default()).peek_node(&document, text, document.root()),
        None
    );
    let scopes = [
        ConstructName::Phrasing,
        ConstructName::Label,
        ConstructName::DestinationRaw,
        ConstructName::HeadingAtx,
        ConstructName::CodeFencedInfoGraveAccent,
    ];
    for line_wrapping in [LineWrapping::Preserve, LineWrapping::Unwrap] {
        let options = Options {
            line_wrapping,
            ..Options::default()
        };
        for scope in scopes {
            // Text holds no NUL, which the parser stores as U+FFFD.
            for first in (1..=127).map(char::from).chain(['é', 'α', '\u{a0}', '世']) {
                for after in ["", "ordinary", "*", "\\!", "\r\n# two", "\n12. two"] {
                    document
                        .set_kind(
                            text,
                            EventKind::Text(Text::from(alloc::format!("{first}{after}"))),
                        )
                        .unwrap();
                    let mut state = State::new(&options);
                    state.enter(scope);
                    if let Some(prefix) = state.peek_node(&document, text, document.root()) {
                        state
                            .write_node(&document, text, &Info::new("", ""))
                            .unwrap();
                        assert_eq!(state.output.chars().next(), Some(prefix));
                    }
                }
            }
        }
    }
}

#[test]
fn joins_code_and_spread_items_consistently() {
    let options = Options {
        fences: false,
        ..Options::default()
    };
    let state = State::new(&options);
    let mut document = empty();
    let root = document.root();
    let code = document
        .append_child(
            root,
            EventKind::CodeBlock {
                value: Text::Literal("indented\n"),
                info: None,
                fence: None,
                unclosed: false,
            },
        )
        .unwrap();
    // Code after code that can be written indented is fenced, so a blank line is enough (#157).
    assert!(matches!(
        state.default_separator(&document, code, code, root, false),
        "\n\n"
    ));
    let list = document
        .append_child(
            root,
            EventKind::Start(Tag::List {
                start: None,
                tight: true,
            }),
        )
        .unwrap();
    let item = document
        .append_child(
            list,
            EventKind::Start(Tag::Item {
                checked: None,
                spread: false,
            }),
        )
        .unwrap();
    let left = paragraph(&mut document, item, "one");
    let right = document.append_child(item, EventKind::Rule).unwrap();
    assert!(matches!(
        state.default_separator(
            &document,
            left,
            right,
            item,
            state.records_spread(&document, item)
        ),
        "\n"
    ));
    document
        .set_kind(
            item,
            EventKind::Start(Tag::Item {
                checked: None,
                spread: true,
            }),
        )
        .unwrap();
    // In a tight list, the spread an item records is a blank line a block took in, which its
    // joins do not write (#287).
    assert!(matches!(
        state.default_separator(
            &document,
            left,
            right,
            item,
            state.records_spread(&document, item)
        ),
        "\n"
    ));
    document
        .set_kind(
            list,
            EventKind::Start(Tag::List {
                start: None,
                tight: false,
            }),
        )
        .unwrap();
    assert!(matches!(
        state.default_separator(
            &document,
            left,
            right,
            item,
            state.records_spread(&document, item)
        ),
        "\n\n"
    ));
    let right = paragraph(&mut document, item, "two");
    assert!(matches!(
        state.default_separator(
            &document,
            left,
            right,
            item,
            state.records_spread(&document, item)
        ),
        "\n\n"
    ));
}

#[test]
fn inline_code_is_padded_where_the_parser_strips_spaces() {
    let options = Options::default();
    let mut state = State::new(&options);
    state.inline_code(" one ", None);
    assert_eq!(core::mem::take(&mut state.output), "`  one  `");
    state.inline_code(" ", None);
    assert_eq!(core::mem::take(&mut state.output), "` `");
    // A tab is not a space, so content of spaces and a tab is padded.
    state.inline_code(" \t ", None);
    assert_eq!(core::mem::take(&mut state.output), "`  \t  `");
    state.inline_code("  ", None);
    assert_eq!(core::mem::take(&mut state.output), "`  `");
    state.inline_code("é ` α", None);
    assert_eq!(core::mem::take(&mut state.output), "``é ` α``");
    state.inline_code(" `α` ", None);
    assert_eq!(core::mem::take(&mut state.output), "``  `α`  ``");
}

#[test]
fn serializes_table_cells_with_escaped_pipes() {
    let mut document = empty();
    let mut row = document.root();
    for tag in [
        Tag::Table {
            alignments: alloc::boxed::Box::new([]),
        },
        Tag::TableHead,
        Tag::TableRow,
    ] {
        row = document.append_child(row, EventKind::Start(tag)).unwrap();
    }
    for kind in [
        EventKind::Text(Text::Literal("plain α")),
        EventKind::Code {
            value: Text::Literal("a`b"),
            language: None,
        },
        EventKind::Text(Text::Literal("a|b")),
        EventKind::Code {
            value: Text::Literal("a|b"),
            language: None,
        },
        EventKind::Text(Text::Literal("")),
    ] {
        let cell = document
            .append_child(row, EventKind::Start(Tag::TableCell))
            .unwrap();
        document.append_child(cell, kind).unwrap();
    }
    let options = Options::default();
    let mut state = State::new(&options);
    state.render_table_row(&document, row).unwrap();
    assert_eq!(state.output, "| plain α | ``a`b`` | a\\|b | `a\\|b` |  |");
}

#[test]
fn html_block_shapes_record_the_columns_their_first_line_starts_at() {
    use crate::block_parser::HtmlBlockShape;
    let options = ParseOptions::default();
    // Spaces alone fit every column up to three, and a tab fits only where it is at most three
    // columns wide, to the next multiple of four (#263, #266).
    for (value, residues) in [
        ("<div>", 0b1111),
        ("   <div>", 0b1111),
        ("    <div>", 0),
        ("\t<div>", 0b1110),
        (" \t<div>", 0b0110),
        ("  \t<div>", 0b0010),
        ("   \t<div>", 0),
        ("\t <div>", 0b1100),
    ] {
        let shape = HtmlBlockShape::of(value, &options).unwrap();
        assert_eq!(shape.residues, residues, "{:?}", value);
        assert_eq!(
            (0..8).filter(|&column| shape.fits(column, 0)).count(),
            2 * residues.count_ones() as usize,
            "{:?}",
            value
        );
    }
    assert!(HtmlBlockShape::of("  text", &options).is_none());
}

#[test]
fn html_block_shapes_record_the_columns_their_other_lines_start_at() {
    use crate::block_parser::HtmlBlockShape;
    let options = ParseOptions::default();
    // A line after blank lines that starts a block of kinds 1–5 continues one of kind 6 or 7
    // only where it is indented four columns or more, which a tab reaches at some columns only.
    for (value, rest_residues) in [
        ("<div>\n\n<p>", 0b1111),
        ("<div>\n  <!-- c -->", 0b1111),
        ("<div>\n\n    <!-- c -->", 0b1111),
        ("<div>\n\n\t<!-- c -->", 0b0001),
        ("<div>\n\n  \t<!-- c -->", 0b1101),
        ("<div>\n\n \t<!-- c -->\n\n\t<?x?>", 0b0001),
        ("<div>\n\n \t<!-- c -->\n\n  \t<?x?>", 0b1001),
    ] {
        let shape = HtmlBlockShape::of(value, &options).unwrap();
        assert_eq!(shape.rest_residues, rest_residues, "{:?}", value);
        assert_eq!(
            (0..8).filter(|&column| shape.fits(0, column)).count(),
            2 * rest_residues.count_ones() as usize,
            "{:?}",
            value
        );
    }
}

// Each label that a block keeps open is counted into the guards of the rest of the block once,
// and out once, so opening labels takes time linear in them: a block of 8 times as many grows
// the time as much as 8 times as many blocks of 64 do. Rebuilding the guards from every open
// label at each, as the writer once did, grows it 8 times more, which dominates at these sizes
// in a debug build too, as the work of writing the labels does not count here (#211).
// Run by `cargo bake test:linear-time` (design/linear-time.md).
#[cfg(linear_time)]
#[test]
fn opening_labels_takes_linear_time() {
    extern crate std;
    let options = Options::default();
    let node = empty().root();
    let time = |blocks: usize, labels: usize| {
        (0..5)
            .map(|_| {
                let mut state = State::new(&options);
                // Only the timing tests time code (design/linear-time.md).
                const { assert!(cfg!(linear_time)) };
                let start = std::time::Instant::now();
                for _ in 0..blocks {
                    for index in 0..labels {
                        state.open_label(OpenLabel {
                            node,
                            start: 0,
                            text_end: 0,
                            end: 0,
                            ticks: alloc::vec![1 + index % 3, 4],
                            angle: index % 2 == 0,
                        });
                    }
                    assert_eq!(state.code_delimiter("`````"), 6);
                    state.drop_labels(0);
                }
                let elapsed = start.elapsed().as_secs_f64();
                assert!(state.guard_ticks.is_empty() && state.guard_angle == 0);
                assert_eq!((state.guard_free, state.code_delimiter("`")), (1, 2));
                elapsed
            })
            .fold(f64::MAX, f64::min)
    };
    let ratio = || (time(1, 1 << 13) / time(1, 1 << 10)) / (time(1 << 7, 64) / time(1 << 4, 64));
    assert!((0..3).any(|_| ratio() < 2.5));
}

// After open labels, a code span is delimited by the smallest size that neither it nor a label
// holds a run of, not one above every label's, which would grow the code by the longest of them.
#[test]
fn code_after_open_labels_is_delimited_apart_from_them() {
    let options = Options::default();
    let node = empty().root();
    let mut state = State::new(&options);
    for ticks in [alloc::vec![1, 2], alloc::vec![2, 5]] {
        state.open_label(OpenLabel {
            node,
            start: 0,
            text_end: 0,
            end: 0,
            ticks,
            angle: false,
        });
    }
    assert_eq!(state.guard_free, 3);
    assert_eq!(state.code_delimiter("a"), 3);
    assert_eq!(state.code_delimiter("```"), 4);
    assert_eq!(state.code_delimiter("``` ````"), 6);
    assert_eq!(state.code_delimiter("``` ```` `````` ```````"), 8);
    // Counting out the label that holds the only run of 1 frees it.
    state.drop_labels(1);
    state.drop_labels(0);
    assert_eq!(state.guard_free, 1);
}

/// The check of the runs written in a scope (`check_runs`, which `runs_as_planned` asks) says
/// that runs which do not pair as written are not the plan's, without panicking: a closing run
/// with more levels than the opening runs held, as an empty emphasis closed in its parent's run
/// once gave (#512), one with no opening run at all, and one of another marker. No tree is known to
/// write such runs since what writes nothing is left out of the runs and of the plan, so this
/// feeds them to it, and checks a pair that does pair too.
#[test]
fn runs_that_do_not_pair_are_not_the_plan() {
    use super::{Side, WrittenRun};
    let options = Options::default();
    let run = |start: usize, marker: u8, size: usize, side: Side| WrittenRun {
        start,
        marker,
        size,
        side,
    };
    let cases = [
        (
            "*a*",
            alloc::vec![(0, b'*', 1, None), (2, b'*', 1, Some(alloc::vec![1]))],
            true,
        ),
        (
            "*a**",
            alloc::vec![(0, b'*', 1, None), (2, b'*', 2, Some(alloc::vec![1, 1]))],
            false,
        ),
        ("a*", alloc::vec![(1, b'*', 1, Some(alloc::vec![1]))], false),
        (
            "*a_",
            alloc::vec![(0, b'*', 1, None), (2, b'_', 1, Some(alloc::vec![1]))],
            false,
        ),
    ];
    for (output, runs, planned) in cases {
        let mut state = State::new(&options);
        state.output.push_str(output);
        state.runs = runs
            .into_iter()
            .map(|(start, marker, size, closing)| {
                run(
                    start,
                    marker,
                    size,
                    closing.map_or(Side::Opening, Side::Closing),
                )
            })
            .collect();
        assert_eq!(state.check_runs(0, 0, None, None), planned, "{output:?}");
    }
}
