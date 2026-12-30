// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

// Every operation takes time linear in its input (`design/linear-time.md`). These cover the entry
// points and adversarial shapes that the other scaling tests do not. A shape that is not linear
// yet is ignored with the issue that tracks it, and the change that fixes it un-ignores it. Where
// the work or the output can be counted, the counts are compared, which needs no clock.

#[path = "helpers/linear_time.rs"]
mod helpers;
mod support;
use helpers::{children, paragraph, parse};

use support::session::{edit, Read, Tree};
use support::{normalized, unchanged_by_normalize};

use base_markdown::stream::{EventKind, Tag, Target, Text};
use base_markdown::{
    normalize_markdown, normalize_markdown_with_options, render_events, to_html,
    to_html_with_options, to_markdown, to_markdown_with_options, BuildProgress, CompileOptions,
    Document, DocumentBuilder, Editor, EventHtmlRenderer, EventParser, HeadingOptions,
    IncrementalParser, IndentOptions, LineWrapping, LinkForm, MarkdownOptions, NodeId, NodeRef,
    NodeSyntax, Options, ParseOptions, Report,
};
use std::hint::black_box;
use std::time::Duration;
use support::linear::{assert_against_control, assert_linear, timed};

/// Assert that rendering `unit` repeated `size` times, after `prefix`, as HTML is linear.
fn assert_html_linear(prefix: &str, unit: &str, size: usize) {
    assert_linear((prefix, unit), size, |count| {
        let source = prefix.to_owned() + &unit.repeat(count);
        timed(|| {
            black_box(to_html(&source));
        })
    });
}

/// Assert that parsing, normalizing and writing `source(size)` as a document is linear. It is
/// normalized once (`support::session::normalized_once`).
fn assert_document_linear(label: &str, size: usize, source: impl Fn(usize) -> String) {
    assert_linear(label, size, |count| {
        let source = source(count);
        timed(|| {
            let document = support::session::normalized_once(parse(&source));
            // Content nested deeper than the writer writes returns an error.
            black_box(to_markdown(&document).ok());
        })
    });
}

/// Assert that pushing the pieces `pieces(size)` to an incremental parser, one per push, and
/// finishing is linear.
fn assert_incremental_linear(label: &str, size: usize, pieces: impl Fn(usize) -> Vec<String>) {
    assert_linear(label, size, |count| {
        let pieces = pieces(count);
        let options = ParseOptions::default();
        timed(|| {
            let mut parser = IncrementalParser::new(&options);
            let mut events = 0;
            for piece in &pieces {
                events += parser.push(piece).count();
            }
            events += parser.finish().count();
            black_box(events);
        })
    });
}

/// A document of `count` repetitions of most constructs, each with its own labels.
fn mixed(count: usize) -> String {
    (0..count)
        .map(|index| {
            format!(
                "# h{index}\n\na *b* __c__ ~~d~~ `e` [f][a{index}] [g](/u) <h@i.j> www.k.l[^f{index}]\n\n\
                 - [ ] m\n  > n\n\n1. o\n\n   ```rust\n   p\n   ```\n\n| q | r |\n| - | :-: |\n| s | t |\n\n\
                 <div>\n\n<p>u</p>\n\n[a{index}]: /v 'w'\n\n[^f{index}]: x\n\n***\n\n"
            )
        })
        .collect()
}

/// The lines of `source`, each with its line ending.
fn lines(source: &str) -> Vec<String> {
    source.split_inclusive('\n').map(str::to_owned).collect()
}

// Parsing.

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn parsing_adversarial_inline_shapes_is_linear() {
    // Each unit, repeated on one line, opens a construct that a scan from it could follow to the
    // end of the paragraph, or that a later unit could close. Definitions bind `[a]`.
    let definitions = "[a]: /u\n\n[^a]: x\n\n";
    for unit in [
        "[",
        "[a",
        "![",
        "[a](",
        "[a](b \"",
        "](b)",
        "[[a]]",
        "[a] ",
        "[^a] ",
        "*a",
        "a**b*",
        "**_*a",
        "~~a",
        "`a",
        "``a",
        "<a b=",
        "<http://a",
        "<a@b",
        "www.",
        "a@",
        "a.b@c.d ",
        "\\",
        "&#",
        "&aaaaaaaaaaaaaaaaaaaa",
        "a:`b` ",
        "x:`",
    ] {
        assert_html_linear(definitions, unit, 1 << 9);
    }
    // A nest of brackets, a link nested in each, and closers after openers.
    for (open, close) in [("[", "]"), ("[a", "](b)"), ("*a ", " a*"), ("_a ", "a_")] {
        assert_linear((open, close), 1 << 9, |count| {
            let source = String::from(definitions) + &open.repeat(count) + &close.repeat(count);
            timed(|| {
                black_box(to_html(&source));
            })
        });
    }
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn parsing_adversarial_block_shapes_is_linear() {
    type Source = fn(usize) -> String;
    // Each with a size that keeps the writer's share of the time small.
    let shapes: [(&str, usize, Source); 16] = [
        ("deep quotes", 1 << 8, |n| ">".repeat(n) + " a\n"),
        ("deep lists", 1 << 8, |n| "- ".repeat(n) + "a\n"),
        ("deep ordered lists", 1 << 8, |n| "1. ".repeat(n) + "a\n"),
        ("lazy lines in deep quotes", 1 << 6, |n| {
            "> ".repeat(16) + "a\n" + &"b\n".repeat(n)
        }),
        ("items after a deep list", 1 << 7, |n| {
            "- ".repeat(64) + "a\n" + &"- b\n".repeat(n)
        }),
        ("tabs before a list", 1 << 8, |n| "-\t".repeat(n) + "a\n"),
        ("an open fence", 1 << 8, |n| {
            "```\n".to_owned() + &"a\n".repeat(n)
        }),
        ("blank lines in an HTML block", 1 << 8, |n| {
            "<div>\n".to_owned() + &"\n".repeat(n) + "x\n"
        }),
        ("HTML blocks after blank lines", 1 << 8, |n| {
            "<div>\n\n".repeat(n)
        }),
        ("an open comment", 1 << 8, |n| {
            "<!--\n".to_owned() + &"a\n".repeat(n)
        }),
        ("a tall table", 1 << 5, |n| {
            "|a|b|\n|-|-|\n".to_owned() + &"|c|d|\n".repeat(n)
        }),
        ("definitions with open titles", 1 << 8, |n| {
            "[a]: /u '\n".repeat(n)
        }),
        ("lines after an open title", 1 << 5, |n| {
            "[a]: /u '\n".to_owned() + &"b\n".repeat(n)
        }),
        ("setext headings", 1 << 5, |n| "a\n=\n".repeat(n)),
        ("task items", 1 << 5, |n| "- [ ] a\n".repeat(n)),
        ("open frontmatter", 1 << 5, |n| {
            "---\n".to_owned() + &"a: b\n".repeat(n)
        }),
    ];
    for (label, size, source) in shapes {
        assert_document_linear(label, size, source);
    }
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn building_with_a_small_budget_is_linear() {
    for budget in [1, usize::MAX] {
        assert_linear(("budget", budget), 1 << 6, |count| {
            let source =
                "# h\n\na *b* [c][d] `e`\n\n- f\n  > g\n\n[d]: /u\n[^x]: y [^x]\n".repeat(count);
            let options = ParseOptions::default();
            timed(|| {
                let mut builder = DocumentBuilder::with_options(options.clone());
                let mut events = EventParser::new(&source, &options);
                while builder.consume(&mut events, budget).unwrap() == BuildProgress::Pending {}
                // The session, which the commit would normalize, as only building is timed.
                builder
                    .finish(
                        source.as_str(),
                        base_markdown::MarkdownOptions::default(),
                        |editor| drop(black_box(editor)),
                    )
                    .unwrap();
            })
        });
    }
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn unclosed_inline_html_is_linear() {
    // Openers of each kind of ending, on one line and over lines, and over the lines of a block
    // quote, whose paragraph the inline parser scans again as one text without the prefixes.
    // Only the namespace option reaches these scans, and it reads tags, whose scans are linear
    // anyway, so the default options stand for every preset. This guards the inline parser's use
    // of one record of unclosed HTML for each pass; `src/util/html_text.rs` counts the bytes the
    // record reads, tags included.
    for (prefix, unit) in [
        ("a ", "<?"),
        ("a ", "<!--"),
        ("a ", "<![CDATA["),
        ("a ", "<!A"),
        ("a ", "<?\nb "),
        ("> a ", "<!--\n> b "),
    ] {
        assert_html_linear(prefix, unit, 1 << 8);
    }
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn tabs_in_labels_on_one_line_are_linear() {
    // `src/inline_parser/tests.rs` counts the bytes read to find the columns of these tabs.
    assert_html_linear("", "[^\t]", 1 << 10);
    assert_html_linear("[a]: /u\n\n", "[x][\ta] ", 1 << 10);
    // A row as wide as its head, whose cells the parser scans one after another.
    assert_linear("table row", 1 << 10, |count| {
        let source = format!(
            "[a]: /u\n\n{}|\n{}|\n{}|\n",
            "|a".repeat(count),
            "|-".repeat(count),
            "|[x][\ta]".repeat(count)
        );
        timed(|| {
            black_box(to_html(&source));
        })
    });
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn indented_table_heads_and_lone_pipes_are_linear() {
    // Each line that continues a paragraph, indented or not, is checked once as a table head
    // with the line after it, and each row once for a lone pipe (#343).
    for unit in [
        "    a|b|c\n-|-\n",
        "    a|b\n-|-\n|\n",
        "x\n\ta|b\n-|-\nc\n|\n\n",
    ] {
        assert_html_linear("p\n", unit, 1 << 10);
        assert_document_linear(unit, 1 << 9, |count| format!("p\n{}", unit.repeat(count)));
    }
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn shortcut_references_before_brackets_that_start_no_label_are_linear() {
    // Each `[` after a reference's `]` is read as a label up to the next bracket, and, when it
    // starts none, leaves the shortcut reference before it (#299), so the reads do not overlap.
    for unit in ["[r][x", "[r][x[", "[a[r]][x", "![r][\n"] {
        assert_html_linear("[r]: /r\n\n", unit, 1 << 10);
        assert_document_linear(unit, 1 << 9, |count| {
            format!("[r]: /r\n\n{}", unit.repeat(count))
        });
    }
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn references_that_wait_inside_pending_openers_are_linear() {
    // With unbound references, a reference closed while link openers before it are pending waits
    // until they close: each waits once, the openers are counted rather than walked, and the
    // references inside a link that forms are made text once, whether a link forms around them, an
    // image waits with them, or no opener that could is left.
    for (open, unit, close) in [
        ("[", "[a *b] ", "](/u)"),
        ("[", "[a][b *c] ", "]"),
        ("[p ", "![i [a* b] *c](/i) ", "](/u)"),
        ("[p ", "[x [a] y][c] ", ""),
        ("[", "[a] [b](/v) ", "](/u)"),
    ] {
        assert_linear((open, unit), 1 << 9, |count| {
            let source = open.repeat(count) + &unit.repeat(count) + &close.repeat(count);
            timed(|| {
                black_box(to_html(&source));
            })
        });
        assert_document_linear(unit, 1 << 8, |count| {
            open.repeat(count) + &unit.repeat(count) + &close.repeat(count)
        });
    }
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn images_that_wait_inside_a_pending_opener_are_linear() {
    // With unbound references, images formed around a reference that waits inside a pending link
    // opener wait with it, each with the delimiters of its text, which hold those of the images
    // inside it: each delimiter is paired and turned off once, whether the opener stays open, a
    // link forms around them, or the images are references.
    for (unit, close, last) in [
        ("![*", "*](u)", ""),
        ("![*", "*](u)", "](v)"),
        ("![*", "*][r]", ""),
    ] {
        let source = |count: usize| {
            String::from("[") + &unit.repeat(count) + "[a]" + &close.repeat(count) + last
        };
        assert_linear((unit, close), 1 << 9, |count| {
            let source = source(count);
            timed(|| {
                black_box(to_html(&source));
            })
        });
        assert_document_linear(close, 1 << 8, source);
    }
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn blank_lines_in_deep_containers_are_linear() {
    for opener in ["- ", "1. ", "[^a]: "] {
        assert_linear(opener, 1 << 9, |count| {
            let source = opener.repeat(count) + "a\n" + &"\n".repeat(count);
            timed(|| {
                black_box(to_html(&source));
            })
        });
    }
    // Blank lines of spaces and tabs, block quote lines without text, and blank lines in code
    // and in an HTML block that continues over them.
    let options = Options {
        parse: ParseOptions {
            html_block_blank_lines: true,
            ..ParseOptions::gfm()
        },
        ..Options::default()
    };
    for (prefix, content, blank) in [
        ("", "a\n", " \t \n"),
        ("> ", "a\n", ">\n"),
        ("", "```\n", "\n"),
        ("", "    x\n", "\n"),
        ("", "<div>\n", "\n"),
    ] {
        assert_linear((prefix, content, blank), 1 << 9, |count| {
            let source = prefix.to_owned() + &"- ".repeat(count) + content + &blank.repeat(count);
            timed(|| {
                black_box(to_html_with_options(&source, &options));
            })
        });
    }
}

#[test]
fn rows_narrower_than_their_head_are_linear() {
    // The events, and the bytes of HTML, are counted, so this needs no clock: a cell for every
    // column in every row gives 64 times as many for eight times the source.
    let source = |count: usize| {
        "|a".repeat(count) + "\n" + &"|-".repeat(count) + "\n" + &"b\n".repeat(count)
    };
    let options = ParseOptions::default();
    let counts = |count: usize| {
        let source = source(count);
        let events = EventParser::new(&source, &options).count();
        (source.len(), events, to_html(&source).len())
    };
    let (small, large) = (counts(1 << 6), counts(1 << 9));
    assert!(large.0 <= 8 * small.0, "{:?} {:?}", small, large);
    assert!(
        large.1 <= 9 * small.1,
        "events: {:?} then {:?}",
        small,
        large
    );
    assert!(large.2 <= 9 * small.2, "HTML: {:?} then {:?}", small, large);
}

/// Tables that each just cross the limit on the cells that the HTML renderer gives rows narrower
/// than their head, of `width` columns and rows of one cell, four times, and a single table of
/// rows as many as its columns: the shapes with the most such cells per byte.
fn narrow_tables(width: usize) -> [String; 2] {
    let rows = (1 << 14) / (width - 1) + 1;
    let table = "|a".repeat(width) + "\n" + &"|-".repeat(width) + "\n" + &"b\n".repeat(rows);
    [
        (table + "\n").repeat(4),
        "|a".repeat(width) + "\n" + &"|-".repeat(width) + "\n" + &"b\n".repeat(width),
    ]
}

#[test]
fn cells_added_to_narrow_rows_are_bounded_per_byte() {
    // The HTML renderer gives a row an empty cell for each column of the head it lacks, until the
    // rows of a table lack more than 16,384, when the next line ends the table. The most such
    // cells per byte come from tables that each just cross that limit: about 22 cells and 232
    // bytes of HTML per byte at the worst width, about 91, and no more at any width, or for any
    // number of tables, or for a single table of rows as many as its columns.
    for width in [2, 16, 64, 91, 128, 512, 4096] {
        for source in narrow_tables(width) {
            let html = to_html(&source).len();
            assert!(
                html <= 250 * source.len(),
                "width {}: {} bytes, {} bytes of HTML",
                width,
                source.len(),
                html
            );
        }
    }
}

#[test]
fn rows_narrower_than_their_head_hold_only_their_cells() {
    // Rows hold the cells written in the source, and only the HTML renderer adds the cells they
    // lack, so the events, the nodes of a document and the Markdown written from it are about
    // the size of the source on the shapes with the most such cells. Padding them, as the parser
    // did, gave 47 events and 24 nodes per byte at width 91, and the writer wrote 70 bytes for
    // each byte of the source (#342).
    let options = ParseOptions::default();
    let cases: Vec<_> = [2, 16, 64, 91, 128, 512, 4096]
        .iter()
        .copied()
        .flat_map(|width| {
            IntoIterator::into_iter(narrow_tables(width)).map(move |source| (width, source))
        })
        .collect();
    support::parallel::each(&cases, |(width, source)| {
        let events = EventParser::new(source, &options).count();
        let document = parse(source);
        let nodes = document.root().descendants().count();
        let document = normalized(document);
        let written = to_markdown(&document).unwrap().len();
        let normalized = normalize_markdown(source).unwrap().len();
        assert!(
            events <= 4 * source.len()
                && nodes <= 3 * source.len()
                && written <= 4 * source.len()
                && normalized <= 4 * source.len(),
            "width {}: {} bytes, {} events, {} nodes, {} written, {} normalized",
            width,
            source.len(),
            events,
            nodes,
            written,
            normalized
        );
    });
}

#[test]
fn normalizing_a_built_table_of_narrow_rows_is_linear() {
    // A table built with a head of `count` cells and `count` rows of one cell: normalizing it
    // adds no cells, so its nodes and the Markdown written from it grow as the table does, where
    // padding each row to the widest gave `count` squared (#340). The counts need no clock.
    let counts = |count: usize| {
        let document = edit(parse(""), |mut editor| {
            let root = editor.view().root().id();
            let table = editor
                .append_child(
                    root,
                    EventKind::Start(Tag::Table {
                        alignments: vec![base_markdown::AlignKind::None; count].into(),
                    }),
                )
                .unwrap();
            let body = editor
                .append_child(table, EventKind::Start(Tag::TableBody))
                .unwrap();
            for index in 0..=count {
                let row = editor
                    .append_child(body, EventKind::Start(Tag::TableRow))
                    .unwrap();
                for _ in 0..if index == 0 { count } else { 1 } {
                    let cell = editor
                        .append_child(row, EventKind::Start(Tag::TableCell))
                        .unwrap();
                    editor
                        .append_child(
                            cell,
                            EventKind::Text(base_markdown::stream::Text::Literal("a")),
                        )
                        .unwrap();
                }
            }
            // The commit normalizes the table.
            editor.commit()
        });
        assert!(unchanged_by_normalize(&document));
        (
            document.root().descendants().count(),
            to_markdown(&document).map(|output| output.len()),
        )
    };
    let (small, large) = (counts(1 << 6), counts(1 << 9));
    assert!(
        large.0 <= 9 * small.0,
        "nodes: {:?} then {:?}",
        small,
        large
    );
    // The rows of the larger table lack more cells before its last row than the parser lets a
    // table add, so it would end the table there, and the writer refuses it rather than write a
    // table that reads back cut.
    assert!(small.1.is_ok(), "{:?}", small);
    assert!(
        large
            .1
            .as_ref()
            .is_err_and(|error| error.rule_id == "unwritable-node"),
        "{:?}",
        large
    );
}

#[test]
fn rendering_a_built_table_of_narrow_rows_is_linear() {
    // A table built with a head row of `count` cells, which defines its columns, and `count` rows
    // of no cells: the renderer gives a row an empty cell for each column it lacks only until the
    // rows before it lack more than the parser lets a table's rows lack, so the HTML, through a
    // document and through `render_events`, grows as the table does, where padding every row gave
    // `count` squared cells. The bytes are counted, so this needs no clock.
    let sizes = |count: usize| {
        edit(parse(""), |mut editor| {
            let root = editor.view().root().id();
            let table = editor
                .append_child(
                    root,
                    EventKind::Start(Tag::Table {
                        alignments: vec![base_markdown::AlignKind::Left; count].into(),
                    }),
                )
                .unwrap();
            let head = editor
                .append_child(table, EventKind::Start(Tag::TableHead))
                .unwrap();
            let row = editor
                .append_child(head, EventKind::Start(Tag::TableRow))
                .unwrap();
            for _ in 0..count {
                editor
                    .append_child(row, EventKind::Start(Tag::TableCell))
                    .unwrap();
            }
            let body = editor
                .append_child(table, EventKind::Start(Tag::TableBody))
                .unwrap();
            for _ in 0..count {
                editor
                    .append_child(body, EventKind::Start(Tag::TableRow))
                    .unwrap();
            }
            // Rendered through the session's view, as built: the commit would give each row a cell.
            let view = editor.view();
            let mut html = String::new();
            view.render_html(&CompileOptions::default(), &mut html)
                .unwrap();
            let events: Vec<_> = view.events().collect();
            let mut rendered = String::new();
            render_events(
                view.source(),
                events,
                &CompileOptions::default(),
                &mut rendered,
            )
            .unwrap();
            assert_eq!(rendered, html);
            html.len()
        })
    };
    let (small, large) = (sizes(1 << 6), sizes(1 << 9));
    assert!(large <= 9 * small, "HTML: {} then {}", small, large);
}

// HTML rendering.

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn rendering_filtered_html_and_repeated_calls_is_linear() {
    let options = Options {
        compile: CompileOptions {
            allow_dangerous_html: true,
            tagfilter: true,
            ..CompileOptions::default()
        },
        ..Options::default()
    };
    assert_linear("tag filter", 1 << 9, |count| {
        let source = "<div>".to_owned() + &"<scrip<script<h:style".repeat(count) + "\n";
        timed(|| {
            black_box(to_html_with_options(&source, &options));
        })
    });
    // One footnote called many times, with a back reference for each call.
    assert_html_linear("[^a]: x\n\n", "[^a] ", 1 << 9);
}

/// The text that every heading of `heading_anchors_are_linear` starts with, so that each anchor
/// shares a long prefix with every other, which a comparison of two of them reads whole.
const ANCHOR_PREFIX_LENGTH: usize = 512;

/// Checks the bound of the *Parsing* clause of `design/linear-time.md`, not strict linearity:
/// the anchors of headings, which the renderer makes with `heading_ids` and
/// `Resolution::headings` lists, are kept in a map ordered by slug, so `count` headings whose
/// slugs share a long prefix take time logarithmic in `count` for each byte of their text, which
/// that clause allows. The headings are distinct ones, then numbered ones, then repeated ones,
/// whose anchors take the numbers after the numbered ones, so that finding a free number passes
/// each taken one once. This measures about 8 times at 8 times the headings, which
/// `assert_linear` passes, while a map searched in turn, quadratic in `count`, measured about 37
/// times for the renderer and 50 for `Resolution::headings`, which fails it.
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn heading_anchors_are_linear() {
    let options = Options {
        compile: CompileOptions {
            heading_ids: true,
            ..CompileOptions::default()
        },
        ..Options::default()
    };
    let prefix = "a".repeat(ANCHOR_PREFIX_LENGTH);
    let source = |count: usize| -> String {
        let distinct = (0..count).map(|index| format!("# {prefix} x{index}\n"));
        let numbered = (2..count + 2).map(|index| format!("# {prefix}-{index}\n"));
        let repeated = (0..count).map(|_| format!("# {prefix}\n"));
        distinct.chain(numbered).chain(repeated).collect()
    };
    assert_linear("rendered anchors", 1 << 9, |count| {
        let text = source(count);
        timed(|| {
            black_box(to_html_with_options(&text, &options));
        })
    });
    assert_linear("listed anchors", 1 << 9, |count| {
        let document = parse(&source(count));
        let resolution = document.resolve();
        timed(|| {
            black_box(resolution.headings(&HeadingOptions::default()));
        })
    });
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn rendering_events_directly_is_linear() {
    let options = CompileOptions::default();
    let parse = ParseOptions::default();
    assert_linear("render_events", 1 << 5, |count| {
        let source = mixed(count);
        let events: Vec<_> = EventParser::new(&source, &parse)
            .map(Result::unwrap)
            .collect();
        timed(|| {
            let mut html = String::new();
            render_events(&source, events.iter().cloned().map(Ok), &options, &mut html).unwrap();
            black_box(html);
        })
    });
    assert_linear("EventHtmlRenderer::event", 1 << 5, |count| {
        let source = mixed(count);
        let events: Vec<_> = EventParser::new(&source, &parse)
            .map(Result::unwrap)
            .collect();
        timed(|| {
            let mut html = String::new();
            let mut renderer = EventHtmlRenderer::new(&source, &options, &mut html);
            for event in &events {
                renderer.event(event.clone()).unwrap();
            }
            black_box(html);
        })
    });
}

/// Checks the bound of the *Parsing* clause of `design/linear-time.md`, not strict linearity:
/// rendering distinct footnotes takes time `n log n` in them, which that clause allows, as the
/// renderer keeps its footnote calls and bindings in maps ordered by key, so its comparisons grow
/// about 10 times at 8 times the footnotes at these sizes, which `assert_linear` passes, while a
/// search of every footnote called before each call, 64 times, fails it. The renderer's own test,
/// `rendering_many_footnotes_compares_keys_logarithmically`, counts the comparisons that its
/// lookups of footnote calls make.
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn rendering_many_footnotes_is_linear() {
    assert_linear("distinct footnotes", 1 << 11, |count| {
        let source: String = (0..count)
            .map(|index| format!("[^{index}]\n\n[^{index}]: x\n\n"))
            .collect();
        timed(|| {
            black_box(to_html(&source));
        })
    });
}

// Documents.

// The blocks that `writing_a_late_block_is_linear_in_the_block` writes, each after the filler:
// a paragraph of attention, and a block quote that holds an HTML block, which only this test
// writes alone; the writing of lists and items alone is timed by the tests after it.
const LATE_BLOCKS: [(&str, &str); 2] = [
    ("paragraph", "a *b* c\n"),
    ("quote of HTML", "> <div>\n> x\n>\n> a *b* c\n"),
];

/// Whether the writer's table of nodes as v0.8.0 released it, an unseeded Fibonacci hash of each
/// node's arena index with linear probing over a power of two of slots, at most half full, started
/// the search for the node at `index` in the first sixteenth of its `slots`. An input that put
/// every node it wrote at such an index, an arena sixteen times as long as them, made one cluster
/// of them, so that each search passed every node before it, and a write took time quadratic in
/// them. The writer now numbers its nodes in a radix trie, which no index slows.
fn clustered(index: usize, slots: usize) -> bool {
    let mixed = (index as u64 + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    ((mixed >> 32) as usize & (slots - 1)) < slots / 16
}

/// The slots of that table once it held `nodes` nodes.
fn clustered_slots(nodes: usize) -> usize {
    let mut slots = 16;
    while 2 * nodes > slots {
        slots *= 2;
    }
    slots
}

/// The arena index of `id`, which its `Debug` form counts from 1.
fn arena_index(id: NodeId<'_>) -> usize {
    let debug = format!("{id:?}");
    let digits = debug.trim_start_matches("NodeId(").trim_end_matches(')');
    digits.parse::<usize>().unwrap() - 1
}

/// A commit takes time linear in the session's tree and in what the session made, as it compacts
/// the tree, in document order, and drops the rest of the arena (`design/spelling.md`, *The
/// commit's compaction*): after one edit of a document of many paragraphs, emptying a text that
/// normalizing then removes; after a session that added paragraphs and kept those at indices that
/// once made one cluster of the writer's table (`clustered`), detaching the others, which the
/// compaction leaves behind, so that the commit's tree is its kept paragraphs among detached ones;
/// and after one detach in a nest of block quotes, whose compaction climbs back from each level.
/// Each case checks that its commit compacted, as one that unlinks and makes nothing would not.
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn committing_a_session_is_linear_in_its_tree_and_what_it_made() {
    fn paragraph<'id>(editor: &mut Editor<'id>, quote: NodeId<'id>) -> NodeId<'id> {
        let paragraph = editor
            .append_child(quote, EventKind::Start(Tag::Paragraph))
            .unwrap();
        editor
            .append_child(paragraph, EventKind::Text(Text::Literal("y")))
            .unwrap();
        paragraph
    }
    assert_linear("a commit after one edit", 1 << 12, |paragraphs| {
        edit(parse(&"x *y*\n\n".repeat(paragraphs)), |mut editor| {
            let text = editor
                .view()
                .root()
                .first_child()
                .unwrap()
                .first_child()
                .unwrap()
                .id();
            editor.set_text(text, "").unwrap();
            let slots = editor.view().slots().len();
            let mut committed = None;
            let time = timed(|| committed = Some(editor.commit()));
            assert!(committed.unwrap().slots().len() < slots);
            time
        })
    });
    assert_linear("kept paragraphs, committed", 1 << 10, |kept| {
        // A quote of the kept paragraphs, with a separator between paragraphs once the commit's
        // normalize adds them.
        let slots = clustered_slots(4 * kept);
        kept_clustered(
            EventKind::Start(Tag::BlockQuote),
            paragraph,
            kept,
            slots,
            |editor, _| {
                let tree = editor.view().root().descendants().count();
                assert!(editor.view().slots().len() > 2 * tree);
                let mut committed = None;
                let time = timed(|| committed = Some(editor.commit()));
                let document = committed.unwrap();
                assert_eq!(
                    document.slots().len(),
                    document.root().descendants().count()
                );
                time
            },
        )
    });
    assert_linear(
        "a commit after a detach in a nest of quotes",
        1 << 7,
        |depth| {
            edit(quote_nest(depth), |mut editor| {
                let innermost = *block_quotes(&editor).last().unwrap();
                let paragraph = editor.children(innermost).next().unwrap();
                editor.detach(paragraph).unwrap();
                let slots = editor.view().slots().len();
                let mut committed = None;
                let time = timed(|| committed = Some(editor.commit()));
                assert!(committed.unwrap().slots().len() < slots);
                time
            })
        },
    );
}

/// A commit that fills in a report finds each repair's top-level block once for each node it
/// climbs past, so a repair at every level of a nest of block quotes, a join of text appended to
/// each level's paragraph, costs time linear in the nest, not in its depth for each repair.
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn committing_into_a_report_is_linear_in_a_nest() {
    assert_linear("a report of a join at every level", 1 << 8, |depth| {
        edit(quote_nest(depth), |mut editor| {
            for quote in block_quotes(&editor) {
                let paragraph = editor.children(quote).next().unwrap();
                editor
                    .append_child(paragraph, EventKind::Text(Text::Literal("b")))
                    .unwrap();
            }
            let mut report = Report::new();
            let mut committed = None;
            let time = timed(|| committed = Some(editor.commit_into(&mut report)));
            assert_eq!(report.entries().len(), 1);
            time
        })
    });
}

/// What `then` gives of a session over a document of `x` and then a `container` whose children,
/// each made by `child`, the session kept where their arena index is one that `clustered` holds
/// for a table of `slots`, until it kept `kept`, detaching the others, which stay in its arena, so
/// that the container's tree is its kept children among detached ones: `then` is given the
/// session's editor and the container.
fn kept_clustered<R>(
    container: EventKind<'static>,
    child: impl for<'id> Fn(&mut Editor<'id>, NodeId<'id>) -> NodeId<'id>,
    kept: usize,
    slots: usize,
    then: impl for<'id> FnOnce(Editor<'id>, NodeId<'id>) -> R,
) -> R {
    let document = parse("x\n");
    document.edit(MarkdownOptions::default(), |mut editor| {
        let root = editor.root_id();
        let container = editor.append_child(root, container).unwrap();
        let mut count = 0;
        while count < kept {
            let made = child(&mut editor, container);
            if clustered(arena_index(made), slots) {
                count += 1;
            } else {
                editor.detach(made).unwrap();
            }
        }
        then(editor, container)
    })
}

/// Normalizing a list takes time linear in it wherever the edits that made it placed its nodes:
/// a loose list whose items a session kept at indices that once made one cluster of the table
/// that the judge of its spacing numbered them in (`kept_clustered`), normalized in that session,
/// as a commit leaves no such arena.
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn normalizing_an_edited_list_is_linear_wherever_its_nodes_are() {
    fn item<'id>(editor: &mut Editor<'id>, list: NodeId<'id>) -> NodeId<'id> {
        let item = editor
            .append_child(
                list,
                EventKind::Start(Tag::Item {
                    checked: None,
                    spread: true,
                }),
            )
            .unwrap();
        for text in ["a", "b"] {
            let paragraph = editor
                .append_child(item, EventKind::Start(Tag::Paragraph))
                .unwrap();
            editor
                .append_child(paragraph, EventKind::Text(Text::Literal(text)))
                .unwrap();
        }
        item
    }
    assert_linear("kept items, normalized", 1 << 10, |kept| {
        let list = EventKind::Start(Tag::List {
            start: None,
            tight: false,
        });
        // The tree holds the root, the paragraph and text of `x`, a separator and the list, and
        // each kept item, its two paragraphs and their text, `5 * kept + 5` nodes, to which
        // normalizing adds a separator between each item's paragraphs, so that the judge's table
        // has `16 * kept` slots; and the arena is more than twice as long, so that the judge
        // numbers them by the tree's own nodes (`Spacing::new`).
        kept_clustered(
            list,
            item,
            kept,
            clustered_slots(8 * kept),
            |mut editor, _| {
                let reached = editor.view().root().descendants().count();
                assert_eq!(reached, 5 * kept + 5);
                assert!(editor.view().slots().len() > 2 * (6 * kept + 5));
                timed(|| editor.normalize())
            },
        )
    });
}

/// Writing one block takes time linear in the block, not in the arena around it: the writer keeps
/// what it works out by node by an index of its own for each node it writes. Each block of
/// `LATE_BLOCKS`, last in a document of `paragraphs` paragraphs before it, so that its nodes are
/// last in the arena, as a parse and a commit number them in document order, written a hundred
/// times, takes as long after many paragraphs as after one. The room the write keeps, which a
/// loose list clears too fast for this to catch, is counted by a test of the library's
/// (`markdown::local`).
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn writing_a_late_block_is_linear_in_the_block() {
    let options = MarkdownOptions::default();
    for (name, block) in LATE_BLOCKS {
        let write = |paragraphs: usize| {
            let document = parse(&("x *y*\n\n".repeat(paragraphs) + block));
            let block = document.root().children();
            let block = block.filter(|node| matches!(node.kind(), EventKind::Start(_)));
            let block = block.last().unwrap();
            let resolution = document.resolve();
            let written = resolution
                .at(block)
                .unwrap()
                .to_markdown_node(&options)
                .unwrap();
            assert!(written.contains("a *b* c"), "{}: {:?}", name, written);
            timed(|| {
                for _ in 0..100 {
                    black_box(
                        resolution
                            .at(block)
                            .unwrap()
                            .to_markdown_node(&options)
                            .unwrap(),
                    );
                }
            })
        };
        assert_against_control(name, 1 << 13, write, |_| write(1));
    }
}

/// Writing each list or each item of a document alone takes time linear in what it writes, not
/// in the lists or items beside it (#594): a list's bullet depends on no list after it, and an
/// item written alone asks nothing of its list's other items. The shapes are a run of lists of
/// `* a` and `- b`, each of which a write of the whole document gives the bullet that alternates
/// with the one before, and a loose list of items that each end in a comment that no line
/// closes, so that no join between them shows the list loose; the controls keep the lists apart
/// with paragraphs and close the comments.
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn writing_each_list_or_item_alone_is_linear() {
    let options = MarkdownOptions::default();
    let each = |source: String, lists: bool| {
        let document = normalized(parse(&source));
        let resolution = document.resolve();
        let nodes: Vec<NodeRef> = document
            .root()
            .descendants()
            .filter(|node| match node.kind() {
                EventKind::Start(Tag::List { .. }) => lists,
                EventKind::Start(Tag::Item { .. }) => !lists,
                _ => false,
            })
            .collect();
        timed(|| {
            for &node in &nodes {
                black_box(
                    resolution
                        .at(node)
                        .unwrap()
                        .to_markdown_node(&options)
                        .unwrap(),
                );
            }
        })
    };
    assert_against_control(
        "lists",
        1 << 9,
        |count| each("* a\n- b\n".repeat(count), true),
        |count| each("* a\n\np\n\n- b\n\np\n\n".repeat(count), true),
    );
    assert_against_control(
        "items",
        1 << 9,
        |count| each("- # h\n  <!--\n".repeat(count) + "- x\n\n  y\n", false),
        |count| each("- # h\n  <!-- -->\n".repeat(count) + "- x\n\n  y\n", false),
    );
}

/// Writing each item of a long ordered list alone takes time linear in the list, as for a bullet
/// list: the writer copies an item's number, its syntax, rather than walking the items before it
/// for its position (#595). The numbers are a parsed list's, inferred from the items' spans, or a
/// list's that `set_syntax` numbered, read from the table of explicit spellings.
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn writing_each_item_of_an_ordered_list_alone_is_linear() {
    let options = MarkdownOptions::default();
    let each = |document: &Document<String>| {
        let resolution = document.resolve();
        let list = document.root().first_child().unwrap();
        let items: Vec<NodeRef> = list.children().collect();
        timed(|| {
            for &item in &items {
                black_box(
                    resolution
                        .at(item)
                        .unwrap()
                        .to_markdown_node(&options)
                        .unwrap(),
                );
            }
        })
    };
    let bullets = |count: usize| parse(&"- a\n".repeat(count));
    assert_against_control(
        "parsed",
        1 << 11,
        |count| each(&parse(&"1. a\n".repeat(count))),
        |count| each(&bullets(count)),
    );
    // Numbered in a session, whose commit normalizes the list, which leaves it as it is.
    let numbered = |count: usize| {
        let document = bullets(count);
        edit(document, |mut editor| {
            let list = editor.children(editor.root_id()).next().unwrap();
            let items: Vec<NodeId> = editor.children(list).collect();
            editor
                .set_kind(
                    list,
                    EventKind::Start(Tag::List {
                        start: Some(1),
                        tight: true,
                    }),
                )
                .unwrap();
            for (number, &id) in (1..).zip(&items).skip(1) {
                let syntax = NodeSyntax::Item {
                    number,
                    leading_zeros: 0,
                };
                editor.set_syntax(id, Some(syntax)).unwrap();
            }
            editor.commit()
        })
    };
    assert_against_control(
        "explicit",
        1 << 11,
        |count| each(&numbered(count)),
        |count| each(&bullets(count)),
    );
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
// The queries of a node take time in the subtree they read, given a `Resolution`, which one
// linear pass over the document builds, and which every query of an unchanged document shares.
fn per_node_queries_and_edits_on_a_wide_document_are_linear() {
    let source = |count: usize| "# h [a]\n\n[a] *b*\n\n".repeat(count) + "[a]: /u\n";
    assert_linear("queries", 1 << 4, |count| {
        let document = parse(&source(count));
        let nodes: Vec<NodeRef> = document.root().descendants().collect();
        let options = CompileOptions::default();
        let markdown = MarkdownOptions::default();
        timed(|| {
            let resolution = document.resolve();
            for &node in &nodes {
                let query = resolution.at(node).unwrap();
                black_box(query.subtree_events().count());
                black_box(query.text_content());
                black_box(query.destination());
                black_box(node.syntax());
                let mut html = String::new();
                black_box(query.render_node(&options, &mut html).is_ok());
                black_box(query.to_markdown_node(&markdown).is_ok());
            }
        })
    });
    assert_linear("edits", 1 << 7, |count| {
        let document = parse(&source(count));
        edit(document, |mut editor| {
            let nodes: Vec<NodeId> = editor.descendants(editor.root_id()).collect();
            timed(|| {
                for &id in &nodes {
                    match editor.view().node(id).unwrap().kind() {
                        EventKind::Start(Tag::Heading(_)) => editor
                            .set_kind(id, EventKind::Start(Tag::Heading(2)))
                            .unwrap(),
                        EventKind::Text(ref text) => {
                            let value =
                                format!("{}x", text.resolve(editor.view().source()).unwrap());
                            editor.set_text(id, value).unwrap()
                        }
                        _ => {}
                    }
                }
            })
        })
    });
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn whole_document_operations_are_linear() {
    let source = |count: usize| {
        "# h\n\na *b* [c][d] `e`\n\n- f\n  > g\n\n[d]: /u\n\n| a | b |\n| - | - |\n| c | d |\n"
            .repeat(count)
    };
    assert_linear("whole", 1 << 6, |count| {
        let document = parse(&source(count));
        edit(document, |mut editor| {
            let root = editor.root_id();
            timed(|| {
                editor.set_parse_options(ParseOptions::gfm()).unwrap();
                black_box(editor.view().resolve().headings(&HeadingOptions::default()));
                black_box(editor.view().events().count());
                black_box(editor.extract_children(root).unwrap());
            })
        })
    });
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn per_call_lookups_sections_and_syntax_are_linear() {
    assert_linear("per call", 1 << 7, |count| {
        let document = parse(&mixed(count));
        edit(document, |mut editor| {
            let root = editor.root_id();
            let headings = children(&editor, root, |kind| {
                matches!(kind, EventKind::Start(Tag::Heading(_)))
            });
            let links: Vec<NodeId> = editor
                .descendants(root)
                .filter(|&id| {
                    matches!(editor.node(id).unwrap().kind(), EventKind::Start(Tag::Link(target))
                        if target.reference().is_none())
                })
                .collect();
            timed(|| {
                let resolution = editor.view().resolve();
                for index in 0..count {
                    black_box(resolution.definition(&format!("A{index}")));
                    black_box(resolution.footnote_definition(&format!("F{index}")));
                }
                for &heading in &headings {
                    black_box(
                        editor
                            .view()
                            .node(heading)
                            .unwrap()
                            .heading_section_last(true)
                            .map(|node| node.id()),
                    );
                    black_box(
                        editor
                            .view()
                            .node(heading)
                            .unwrap()
                            .heading_section_last(false)
                            .map(|node| node.id()),
                    );
                }
                for &link in &links {
                    editor
                        .set_syntax(
                            link,
                            Some(NodeSyntax::Link {
                                form: LinkForm::Explicit,
                            }),
                        )
                        .unwrap();
                }
            })
        })
    });
}

/// Giving every node of a built document an explicit spelling, taking each link's back, which
/// writes its entry in place, and writing the document, take time linear in it, as each spelling is
/// looked up by the node's index.
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn writing_a_built_document_spelled_explicitly_throughout_is_linear() {
    assert_linear("spelled", 1 << 6, |count| {
        let source = mixed(count);
        let options = ParseOptions::default();
        let mut builder = DocumentBuilder::with_options(options.clone());
        let mut events = EventParser::new(&source, &options);
        while builder.consume(&mut events, usize::MAX).unwrap() == BuildProgress::Pending {}
        builder
            .finish(
                source.as_str(),
                base_markdown::MarkdownOptions::default(),
                |mut editor| {
                    let ids: Vec<NodeId> = {
                        let view = editor.view();
                        view.root().descendants().map(|node| node.id()).collect()
                    };
                    let spell = timed(|| {
                        let mut links = Vec::new();
                        for &id in &ids {
                            let syntax = match editor.view().node(id).unwrap().kind() {
                                EventKind::Start(Tag::Item { .. }) => continue,
                                EventKind::Start(Tag::Link(_)) => {
                                    links.push(id);
                                    Some(NodeSyntax::Link {
                                        form: LinkForm::Explicit,
                                    })
                                }
                                _ => None,
                            };
                            editor.set_syntax(id, syntax).unwrap();
                        }
                        for &link in links.iter().step_by(2) {
                            editor.set_syntax(link, None).unwrap();
                        }
                    });
                    // The commit, which writing needs, normalizes the tree, which it leaves as it is: it is
                    // not timed, as the edits and the write before it were timed without it.
                    let document = editor.commit();
                    let write = timed(|| {
                        black_box(to_markdown(&document).ok());
                    });
                    spell + write
                },
            )
            .unwrap()
    });
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn replacing_sections_without_footnotes_is_linear() {
    // Each replacement of the first section takes time in what it replaces and copies, so `count`
    // of them, into a document of `count` sections, take time linear in `count`.
    let replacement = parse("# r\n\nc *d*\n");
    assert_linear("replace", 1 << 7, |count| {
        edit(parse(&"# a\n\nb\n\n".repeat(count)), |mut editor| {
            let root = editor.view().root().id();
            timed(|| {
                for _ in 0..count {
                    editor
                        .replace_heading_section(root, 0, &replacement, true, false)
                        .unwrap();
                }
            })
        })
    });
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn writing_with_other_options_and_normalizing_markdown_is_linear() {
    let options = [
        MarkdownOptions {
            list_item_indent: IndentOptions::Mixed,
            tight_definitions: true,
            ..MarkdownOptions::default()
        },
        MarkdownOptions {
            line_wrapping: LineWrapping::Unwrap,
            list_item_indent: IndentOptions::Tab,
            bullet: '*',
            bullet_ordered: ')',
            emphasis: '_',
            strong: '_',
            fence: '~',
            rule: '-',
            close_atx: true,
            resource_link: true,
            quote: '\'',
            ..MarkdownOptions::default()
        },
        MarkdownOptions {
            list_item_indent: IndentOptions::One,
            rule_repetition: 5,
            rule_spaces: true,
            ..MarkdownOptions::default()
        },
    ];
    for (index, options) in options.iter().enumerate() {
        assert_linear(("options", index), 1 << 2, |count| {
            let document = normalized(parse(&mixed(count)));
            timed(|| {
                black_box(to_markdown_with_options(&document, options).unwrap());
            })
        });
    }
    assert_linear("normalize_markdown", 1 << 2, |count| {
        let source = mixed(count);
        timed(|| {
            black_box(normalize_markdown(&source).unwrap());
            black_box(normalize_markdown_with_options(&source, &ParseOptions::gfm()).unwrap());
        })
    });
}

// Writing attention and literals, the writer's later paths: each shape is repeated in one
// paragraph, block, list or quote, which the writer plans or searches as a whole.

/// Assert that writing `source(size)`, parsed and normalized, with `options` takes linear time.
/// The document is built outside the timed region, and a shape with no spelling is timed until
/// the writer returns the error.
fn assert_writes_linear(
    label: &str,
    size: usize,
    options: &MarkdownOptions,
    source: impl Fn(usize) -> String,
) {
    assert_linear(label, size, |count| {
        let document = normalized(parse(&source(count)));
        timed(|| {
            black_box(to_markdown_with_options(&document, options).ok());
        })
    });
}

/// `assert_writes_linear` with the default options, of `unit` repeated after `prefix`.
fn assert_repeated_writes_linear(label: &str, size: usize, prefix: &str, unit: &str) {
    assert_writes_linear(label, size, &MarkdownOptions::default(), |count| {
        prefix.to_owned() + &unit.repeat(count)
    });
}

/// Unwrapped, whether a literal autolink is followed by a boundary is judged over the soft breaks
/// and the text of spaces after it, up to the next node that is neither, which the next literal
/// is (#207, #245).
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn judging_what_follows_unwrapped_literals_is_linear() {
    let unwrap = MarkdownOptions {
        line_wrapping: LineWrapping::Unwrap,
        ..MarkdownOptions::default()
    };
    assert_writes_linear("literals before soft breaks", 1 << 7, &unwrap, |count| {
        "x@y.z\n&#x20;\n&#x20;\nwww.a.b\n&#x20;\n".repeat(count)
    });
    assert_writes_linear("soft breaks after a literal", 1 << 7, &unwrap, |count| {
        format!("x@y.z{}b\n", "\n&#x20;".repeat(count))
    });
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn writing_attention_is_linear() {
    assert_repeated_writes_linear("chain", 32, "", "***a* b** c ");
    assert_repeated_writes_linear("emphasis in emphasis", 64, "", "*a *b* c* ");
    // Shapes with no spelling, which the planner searches all of before it fails.
    assert_repeated_writes_linear("closing before a language", 8, "", "*__.__*k:`c`** ");
    assert_repeated_writes_linear("languages on both sides", 8, "", "_*k:`c`*_**k:`c`** ");
    // Text the plan learns the edges of without writing it, which it judges once (#304).
    assert_repeated_writes_linear("dots after attention", 1 << 12, "*a*", ".");
    assert_repeated_writes_linear("runs between dots", 1 << 9, "", "***.___.___***");
    // Normalizing unwraps emphasis nested to any depth, which the parser reads in linear time.
    assert_document_linear("deep emphasis in emphasis", 1 << 9, |count| {
        "*a ".repeat(count) + "b" + &" c*".repeat(count)
    });
}

/// Checking the runs of attention written against their plan, which the tests ask of every
/// normalized tree they write (`markdown::runs_as_planned`, #512), takes time linear in a long
/// paragraph of attention, as writing it does.
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn checking_the_runs_of_attention_is_linear() {
    for (label, size, unit) in [
        ("chain", 32, "***a* b** c "),
        ("emphasis in emphasis", 64, "*a *b* c* "),
        ("runs between dots", 1 << 9, "***.___.___***"),
    ] {
        assert_linear(label, size, |count| {
            let document = normalized(parse(&unit.repeat(count)));
            let options = MarkdownOptions::default();
            let mut planned = None;
            let time = timed(|| {
                planned = Some(base_markdown::markdown::runs_as_planned(
                    document.root(),
                    &options,
                ));
            });
            assert_eq!(planned, Some(Ok(true)), "{label}");
            time
        });
    }
}

/// An item that holds many lists that end in an empty item, before an HTML block, is written in
/// time linear in it: the planner asks of each list whether a blank line ends its empty item, which
/// it tells from that list, the block after it and what the item records, not from the item's other
/// blocks. The item of the first shape records no spread, the second does, and the third is in a
/// tight list.
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn writing_many_lists_that_end_in_an_empty_item_is_linear() {
    for (prefix, unit, suffix) in [
        ("- a\n  - b\n", "  *\n  -\n", "  <div>\n\n- c\n"),
        ("- a\n\n  - b\n", "  *\n  -\n", "  <div>\n- c\n"),
        ("- a\n  - b\n", "  *\n  -\n", "  <div>\n- c\n"),
    ] {
        assert_linear("normalize_markdown", 1 << 8, |count| {
            let source = format!("{prefix}{}{suffix}", unit.repeat(count));
            timed(|| {
                black_box(normalize_markdown(&source).unwrap());
            })
        });
    }
}

/// Whether a block ends in a blank line that an HTML block took last is looked for through the
/// last blocks of the lists, items and footnote definitions in it, at each level of a nest of
/// them, which the writer's nesting limit bounds, so a deep nest and a long list of such items
/// write in linear time (#476).
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn writing_blank_lines_that_html_blocks_take_last_is_linear() {
    assert_document_linear("deep nest", 1 << 5, |count| {
        (0..count)
            .map(|level| format!("- [^{level}]:"))
            .collect::<String>()
            + "* <!--\n\n-\n"
    });
    assert_document_linear("long list", 1 << 8, |count| {
        "- [^a]:* <!--\n\n  -\n".repeat(count)
    });
}

/// A `<` that text leaves an email autolink open from is judged once the phrasing of its scope
/// is written, by a scan of what follows it that stops at the next `<`, so emails that later
/// siblings complete, emails left open, one open across many siblings, and a long one write in
/// linear time (#485).
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn writing_emails_that_later_siblings_complete_is_linear() {
    assert_document_linear("completed", 1 << 8, |count| "\\<3`x`@b.c> ".repeat(count));
    assert_document_linear("open", 1 << 8, |count| "\\<3`x` ".repeat(count));
    assert_document_linear("across siblings", 1 << 8, |count| {
        format!("\\<3{}@b.c>", "`x`*y*".repeat(count))
    });
    assert_document_linear("long", 1 << 10, |count| {
        format!("\\<{}`x`@b.c>", "3".repeat(count))
    });
}

/// Edits to the output move the offsets the writer recorded after them, each list of which is
/// visited from where the edit is, so texts whose first character attention encodes before the
/// escapes of emails, and labels left open after escaped `<`, write in linear time (#485, #489).
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn moving_recorded_offsets_is_linear() {
    let commonmark = base_markdown::ParseOptions::commonmark();
    assert_linear("encoded starts", 1 << 7, |count| {
        let source = "*]*&#97;@b.c&gt;&lt;-x@b.c&gt; ".repeat(count);
        // Normalized once, as in `assert_document_linear`.
        timed(|| {
            let document = support::session::normalized_once(
                Document::parse(source.as_str(), &commonmark).unwrap(),
            );
            black_box(to_markdown(&document).ok());
        })
    });
    assert_document_linear("open labels", 1 << 7, |count| {
        "\\<3`x`@b.c> [a`b] ".repeat(count) + "\n\n[a`b]: u\n"
    });
}

/// A shortcut reference whose text the writer spells otherwise is written as its label, which it
/// parses to check (#211), and one that leaves a comment or backtick open is checked against the
/// rest of its block, which a block of many reads once for all of them.
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn writing_references_as_their_labels_is_linear() {
    assert_repeated_writes_linear("labels", 1 << 7, "[a*b]: /u\n\n", "[a*b] ");
    assert_writes_linear(
        "open labels",
        1 << 7,
        &MarkdownOptions::default(),
        |count| "[<!--]: /u\n\n".to_owned() + &"[<!--] ".repeat(count) + "<b>",
    );
    assert_writes_linear(
        "open backticks",
        1 << 7,
        &MarkdownOptions::default(),
        |count| "[a\\\\`b]: /u\n\n[a\\\\`b] ".to_owned() + &"``c`` ".repeat(count),
    );
}

/// escaped in linear time: one paragraph with a run of `size` markers grows as the same markers
/// do split into paragraphs of 64, so that work repeated per marker over the run shows. A
/// backslash inserted before each marker moves the rest of the run with `memmove`, which only an
/// optimized build's writer is fast enough beside to show at these sizes, so in a debug build
/// `escape_each`'s own test in `src/markdown/attention.rs` checks the escape alone.
fn assert_run_escaped_linear(
    label: &str,
    options: &MarkdownOptions,
    marker: &str,
    shape: fn(&str) -> String,
) {
    let write = |paragraphs: usize, length: usize| {
        let source = vec![shape(&marker.repeat(length)); paragraphs].join("\n\n");
        let document = normalized(parse(&source));
        timed(|| {
            black_box(to_markdown_with_options(&document, options).unwrap());
        })
    };
    assert_against_control(
        label,
        1 << 14,
        |count| write(1, count),
        |count| write(count / 64, 64),
    );
}

/// A run of `*` or `_` between whitespace, which can neither open nor close, and a single `~` in
/// a word where `~~` forms strikethrough, are written as they are, judged from their neighbours
/// once each (#293): many in a paragraph, and one long run, which grows as the same markers do
/// split into paragraphs, and a long run before a letter, which is escaped once judged.
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn judging_runs_that_cannot_open_or_close_is_linear() {
    assert_repeated_writes_linear("runs between whitespace", 1 << 7, "", "a * b __ c a~b ");
    for (label, marker, shape) in [
        (
            "a long run between spaces",
            "*",
            (|run| format!("a {run} b")) as fn(&str) -> String,
        ),
        ("a long run before a letter", "_", |run| format!("a {run}b")),
    ] {
        assert_run_escaped_linear(label, &MarkdownOptions::default(), marker, shape);
    }
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn escaping_runs_next_to_an_encoded_letter_is_linear() {
    // The plan encodes the edge letter of text next to a run of attention as a reference,
    // punctuation, so a run that text writes as it is next to it is escaped: `_` at the end of
    // text, which a `www.` literal's domain keeps as it is, and `~` at the start.
    let underscore = MarkdownOptions {
        emphasis: '_',
        strong: '_',
        ..MarkdownOptions::default()
    };
    assert_run_escaped_linear("`_` before an encoded letter", &underscore, "_", |run| {
        format!("*WWW.b{run}&#x78;**.a***")
    });
    assert_run_escaped_linear(
        "`~` after an encoded letter",
        &MarkdownOptions::default(),
        "~",
        |run| format!("**a.**&#x78;{run}"),
    );
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn literals_next_to_attention_are_linear() {
    assert_repeated_writes_linear("email after attention", 64, "", "*a*x@y.z ");
    assert_repeated_writes_linear("literal before a language", 64, "", "*www.a.b*k:`c` ");
    assert_repeated_writes_linear("email starting with `_`", 128, "", "_a@b.c ");
    assert_repeated_writes_linear(
        "email starting with `_` in attention",
        32,
        "",
        "*x _a@b.c y* ",
    );
    // Where a scope has no spelling, the planner fails on all of it, so judging each link in it
    // by its siblings must not scan them all for each.
    assert_repeated_writes_linear(
        "links without a spelling",
        1024,
        "*__.__*k:`c`** ",
        "x@y.z ",
    );
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn colons_before_code_are_linear() {
    assert_repeated_writes_linear("colon before code", 32, "", "_x.**:`c`**_ ");
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn html_continued_over_blank_lines_is_linear() {
    assert_repeated_writes_linear("indented html", 1024, "<div>", "\n\n    <p>a</p>");
    assert_repeated_writes_linear(
        "continued comments",
        512,
        "<div>",
        "\n\n    <!--\n    a\n\n    b\n    -->",
    );
    assert_repeated_writes_linear("items of html", 128, "", "- <div>\n\n  x\n");
    assert_repeated_writes_linear(
        "quoted comments",
        256,
        "",
        "> - <div>\n>\n>   \t<!-- c -->\n",
    );
}

/// Normalizing settles each list once, on leaving it, so a nest of lists takes time linear in its
/// depth: one of loose lists of one item each, which each read back tight, around a table, whose
/// separator their chain of last blocks passes up to the top of the nest to settle, and one of
/// tight lists whose items each hold a list and a paragraph after it, which each make their list
/// loose, as the paragraph would otherwise continue the list's last one.
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn normalizing_a_nest_of_lists_that_change_is_linear() {
    let source = parse("|a|\n|-|\n");
    let table = source.root().first_child().unwrap();
    for loosen in [false, true] {
        assert_linear(("nest of lists", loosen), 1 << 8, |depth| {
            let document = parse(&("- ".repeat(depth) + "a\n"));
            // Edited in a session, whose tree the timed part normalizes.
            edit(document, |mut editor| {
                let nodes: Vec<_> = editor.descendants(editor.root_id()).collect();
                for id in nodes {
                    match *editor.view().node(id).unwrap().kind() {
                        EventKind::Start(Tag::List { start, .. }) if !loosen => {
                            let tight = false;
                            let kind = EventKind::Start(Tag::List { start, tight });
                            editor.set_kind(id, kind).unwrap();
                        }
                        EventKind::Start(Tag::Item { .. }) if loosen => {
                            let paragraph = editor
                                .append_child(id, EventKind::Start(Tag::Paragraph))
                                .unwrap();
                            let text = EventKind::Text(Text::Literal("b"));
                            editor.append_child(paragraph, text).unwrap();
                        }
                        EventKind::Start(Tag::Paragraph) if !loosen => {
                            let item = editor.view().node(id).unwrap().parent().unwrap().id();
                            let options = base_markdown::InsertOptions::default();
                            editor.insert_from(item, None, [table], &options).unwrap();
                            editor.detach(id).unwrap();
                        }
                        _ => {}
                    }
                }
                timed(|| {
                    editor.normalize();
                    black_box(&editor);
                })
            })
        });
    }
}

/// A table at the bottom of a chain of `depth` containers, its chain passed up through each: in
/// `Flip`, lists that alternate tight and loose, of one item each, every fourth with a paragraph
/// before the next list, and a separator after the table; in `Mixed`, block quotes, items of loose
/// ordered lists and footnote definitions in turn. Built in a session, which `session` is given
/// before a commit, so that its tree is normalized only when `session` normalizes it.
fn table_chain<R>(depth: usize, mixed: bool, session: impl for<'id> FnOnce(Editor<'id>) -> R) -> R {
    let document = Document::parse(String::from("x\n"), &ParseOptions::gfm()).unwrap();
    edit(document, |mut editor| {
        let mut at = editor.root_id();
        for level in 0..depth {
            let kind = match (mixed, level % 3) {
                (true, 0) => EventKind::Start(Tag::BlockQuote),
                (true, 2) => EventKind::Start(Tag::FootnoteDefinition {
                    identifier: Text::Literal("n"),
                    label: None,
                }),
                (true, _) => EventKind::Start(Tag::List {
                    start: Some(3),
                    tight: false,
                }),
                (false, _) => EventKind::Start(Tag::List {
                    start: None,
                    tight: level % 2 == 0,
                }),
            };
            let Ok(container) = editor.append_child(at, kind) else {
                continue;
            };
            at = container;
            if matches!(
                editor.view().node(at).unwrap().kind(),
                EventKind::Start(Tag::List { .. })
            ) {
                let checked = mixed.then_some(true);
                let spread = mixed || level % 3 == 0;
                at = editor
                    .append_child(at, EventKind::Start(Tag::Item { checked, spread }))
                    .unwrap();
                if !mixed && level % 4 == 1 {
                    append_paragraph(&mut editor, at);
                }
            }
        }
        append_table(&mut editor, at);
        if !mixed {
            let separator = EventKind::Separator {
                value: Text::Literal("\n"),
                conditional: false,
            };
            editor.append_child(at, separator).unwrap();
        }
        session(editor)
    })
}

fn append_paragraph<'id>(editor: &mut Editor<'id>, at: NodeId<'id>) {
    let paragraph = editor
        .append_child(at, EventKind::Start(Tag::Paragraph))
        .unwrap();
    let text = EventKind::Text(Text::Literal("a"));
    editor.append_child(paragraph, text).unwrap();
}

fn append_table<'id>(editor: &mut Editor<'id>, at: NodeId<'id>) {
    let source = Document::parse(String::from("| t |\n| - |\n"), &ParseOptions::gfm()).unwrap();
    let tables: Vec<_> = source.root().children().collect();
    let last = editor.view().children(at).last();
    let options = base_markdown::InsertOptions::default();
    editor.insert_from(at, last, tables, &options).unwrap();
}

/// Chains of containers that end in a table, as `table_chain` builds them, and a wide tight list
/// whose items each hold a paragraph and a list of an empty item and one of a paragraph and a
/// table, normalize in time linear in their size. Each is normalized in the session that built
/// it, which cannot be cloned, so where a clone of the document was normalized, the session's own
/// tree is.
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn normalizing_chains_and_wide_lists_ending_in_tables_is_linear() {
    for mixed in [false, true] {
        assert_linear(("table chain", mixed), 1 << 8, |depth| {
            table_chain(depth, mixed, |mut editor| {
                timed(|| {
                    black_box(&mut editor).normalize();
                })
            })
        });
    }
    assert_linear("wide list", 1 << 8, |width| {
        let document = Document::parse(String::from("x\n"), &ParseOptions::gfm()).unwrap();
        edit(document, |mut editor| {
            let root = editor.root_id();
            let tight = true;
            let list = EventKind::Start(Tag::List { start: None, tight });
            let list = editor.append_child(root, list).unwrap();
            for index in 0..width {
                let (checked, spread) = (None, false);
                let item = EventKind::Start(Tag::Item { checked, spread });
                let item = editor.append_child(list, item).unwrap();
                append_paragraph(&mut editor, item);
                let tight = index % 2 == 0;
                let inner = EventKind::Start(Tag::List {
                    start: Some(4),
                    tight,
                });
                let inner = editor.append_child(item, inner).unwrap();
                let empty = EventKind::Start(Tag::Item { checked, spread });
                let empty = editor.append_child(inner, empty).unwrap();
                editor
                    .append_child(empty, EventKind::Start(Tag::Paragraph))
                    .unwrap();
                let spread = true;
                let full = EventKind::Start(Tag::Item { checked, spread });
                let full = editor.append_child(inner, full).unwrap();
                append_paragraph(&mut editor, full);
                append_table(&mut editor, full);
            }
            timed(|| {
                black_box(&mut editor).normalize();
            })
        })
    });
}

/// An editing session keeps its bindings across edits that change none, so a loop of such edits,
/// each followed by a read of the bindings, takes time linear in the document, where resolving it
/// again after each edit would take quadratic time; and a batch of edits that mark the bindings
/// to be rebuilt, then a batch of reads of them, costs one rebuild.
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn editing_in_one_session_is_linear() {
    let source = |count: usize| "[a] b\n\n".repeat(count) + "[a]: /u\n";
    for batch in [false, true] {
        assert_linear(("one session", batch), 1 << 8, |count| {
            let document = parse(&source(count));
            document.edit(MarkdownOptions::default(), |mut editor| {
                let root = editor.root_id();
                let paragraphs = children(&editor, root, paragraph);
                let links: Vec<_> = paragraphs
                    .iter()
                    .map(|&id| editor.children(id).next().unwrap())
                    .collect();
                let definition = editor.children(root).last().unwrap();
                let kind = editor.node(definition).unwrap().kind().clone();
                assert!(matches!(kind, EventKind::Definition { .. }));
                timed(move || {
                    for (&paragraph, &link) in paragraphs.iter().zip(&links) {
                        if batch {
                            editor.set_kind(definition, kind.clone()).unwrap();
                        } else {
                            let text = EventKind::Text(Text::Literal("c"));
                            editor.append_child(paragraph, text).unwrap();
                            black_box(editor.resolution().node(link).unwrap().destination());
                        }
                    }
                    for &link in &links {
                        black_box(editor.resolution().node(link).unwrap().destination());
                    }
                })
            })
        });
    }
}

/// Emphasis on a range takes time linear in its block: in a session whose bindings are built,
/// emphasizing a range of one block of a large document takes time independent of the other
/// blocks, a loop of it over every block of a document takes time linear in the document, and so
/// does a batch of edits that mark the bindings to be rebuilt followed by a batch of emphasis,
/// which rebuilds them once. A block of attention nested `count` deep, each level holding some of
/// the range, is entered once at each level, though the writer refuses so deep a nest. A table
/// cell or heading of level 3 to 6 that an edit left holding a hard break, which the commit
/// repairs, is checked a second time, on a copy as the commit's walks leave it, which is linear in
/// the block too.
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn emphasizing_ranges_is_linear() {
    assert_linear("one block", 1 << 6, |count| {
        let source = "a [b](/u) `c` *d* e ".repeat(count) + "\n";
        let document = parse(&source);
        document.edit(MarkdownOptions::default(), |mut editor| {
            let block = editor.children(editor.root_id()).next().unwrap();
            timed(move || {
                editor.emphasize(block, 1..9 * count).unwrap();
            })
        })
    });
    assert_linear("nested", 1 << 9, |count| {
        let mut source = String::new();
        for level in 0..count {
            source.push_str(if level % 2 == 0 { "*a " } else { "**a " });
        }
        source.push('z');
        for level in (0..count).rev() {
            source.push_str(if level % 2 == 0 { " a*" } else { " a**" });
        }
        let document = parse(&(source + "\n"));
        document.edit(MarkdownOptions::default(), |mut editor| {
            let block = editor.children(editor.root_id()).next().unwrap();
            assert!(paragraph(editor.node(block).unwrap().kind()));
            let attention = editor
                .descendants(block)
                .filter(|&id| {
                    matches!(
                        editor.node(id).unwrap().kind(),
                        EventKind::Start(Tag::Emphasis | Tag::Strong)
                    )
                })
                .count();
            assert_eq!(attention, count);
            // From `z` to the end of the block.
            let (z, end) = (2 * count, 4 * count + 1);
            timed(move || {
                black_box(editor.strike(block, z..end).is_ok());
            })
        })
    });
    // Emphasizing the first paragraph, of one character, a hundred times, in a document of
    // `count` paragraphs more, against the same in a document of one: the operation and the write
    // of its block take room for the nodes they add, not for the arena before them.
    let emphasize = |paragraphs: usize| {
        let source = String::from("x\n\n") + &"[a] b c\n\n".repeat(paragraphs) + "[a]: /u\n";
        let document = parse(&source);
        document.edit(MarkdownOptions::default(), |mut editor| {
            let block = editor.children(editor.root_id()).next().unwrap();
            black_box(editor.resolution());
            timed(|| {
                for _ in 0..100 {
                    editor.emphasize(block, 0..1).unwrap();
                }
            })
        })
    };
    assert_against_control("one block of many", 1 << 11, emphasize, |_| emphasize(1));
    let source = |count: usize| "[a] b c\n\n".repeat(count) + "[a]: /u\n";
    for batch in [false, true] {
        assert_linear(("every block", batch), 1 << 8, |count| {
            let document = parse(&source(count));
            document.edit(MarkdownOptions::default(), |mut editor| {
                let root = editor.root_id();
                let paragraphs = children(&editor, root, paragraph);
                let definition = editor.children(root).last().unwrap();
                let kind = editor.node(definition).unwrap().kind().clone();
                assert!(matches!(kind, EventKind::Definition { .. }));
                timed(move || {
                    if batch {
                        for _ in &paragraphs {
                            editor.set_kind(definition, kind.clone()).unwrap();
                        }
                    }
                    for &paragraph in &paragraphs {
                        editor.emphasize(paragraph, 2..5).unwrap();
                    }
                })
            })
        });
    }
    for heading in [false, true] {
        let label = if heading {
            "a heading the commit repairs"
        } else {
            "a cell the commit repairs"
        };
        assert_linear(label, 1 << 10, |count| {
            // Two nodes for each, code and the text after it.
            let words = "`c` d ".repeat(count);
            let source = if heading {
                format!("### {words}x\n")
            } else {
                format!("| h |\n| - |\n| {words}x |\n")
            };
            let document = parse(&source);
            document.edit(MarkdownOptions::default(), |mut editor| {
                let block = editor
                    .descendants(editor.root_id())
                    .filter(|&id| {
                        matches!(
                            editor.node(id).unwrap().kind(),
                            EventKind::Start(Tag::TableCell | Tag::Heading(_))
                        )
                    })
                    .last()
                    .unwrap();
                editor.append_child(block, EventKind::HardBreak).unwrap();
                editor
                    .append_child(block, EventKind::Text(Text::Literal("b")))
                    .unwrap();
                timed(move || {
                    editor.emphasize(block, 0..1).unwrap();
                })
            })
        });
    }
}

/// Emphasis on a block whose reference that nothing binds holds links that render as links, and in
/// them a footnote call, which the commit unwraps, so that the operation checks the block a second
/// time as the commit's walks leave it, making those calls text first, takes time linear in the
/// block: an operation on each block of a document takes time linear in the document, and a
/// hundred on one block take time independent of the other blocks, as the walks keep nothing as
/// large as the arena. The second is at a size where taking room for the arena, even a byte for
/// each node, would grow about four times as much as the control does.
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn emphasizing_beside_calls_in_links_in_a_reference_that_nothing_binds_is_linear() {
    // Give the reference that starts `block` a link holding a link holding text and a call.
    fn nest<'id>(editor: &mut Editor<'id, String>, block: NodeId<'id>) {
        let reference = editor.children(block).next().unwrap();
        let link = || {
            EventKind::Start(Tag::Link(Target::Resource {
                destination: Text::Literal("/u"),
                title: None,
            }))
        };
        let outer = editor.append_child(reference, link()).unwrap();
        let inner = editor.append_child(outer, link()).unwrap();
        editor
            .append_child(inner, EventKind::Text(Text::Literal("z")))
            .unwrap();
        let call = EventKind::FootnoteReference {
            identifier: Text::Literal("N"),
            label: Some(Text::Literal("n")),
        };
        editor.append_child(inner, call).unwrap();
    }
    let source = |count: usize| "[a][q] x y\n\n".repeat(count) + "[^n]: y\n";
    assert_linear("every block", 1 << 7, |count| {
        let document = parse(&source(count));
        document.edit(MarkdownOptions::default(), |mut editor| {
            let paragraphs = children(&editor, editor.root_id(), paragraph);
            for &block in &paragraphs {
                nest(&mut editor, block);
            }
            timed(move || {
                for &block in &paragraphs {
                    editor.emphasize(block, 1..2).unwrap();
                }
            })
        })
    });
    let emphasize = |paragraphs: usize| {
        let document = parse(&(String::from("[a][q] x y\n\n") + &source(paragraphs)));
        document.edit(MarkdownOptions::default(), |mut editor| {
            let block = editor.children(editor.root_id()).next().unwrap();
            nest(&mut editor, block);
            black_box(editor.resolution());
            timed(|| {
                for _ in 0..100 {
                    editor.emphasize(block, 1..2).unwrap();
                }
            })
        })
    };
    assert_against_control("one block of many", 1 << 13, emphasize, |_| emphasize(1));
}

/// Normalizing footnote calls in images beside each other below many nested images in a reference
/// that nothing binds takes time linear in them: the walk finds the link around each call by going
/// up from it, through the images, which nothing unwraps, and it goes up through each image once.
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn normalizing_calls_below_nested_images_in_a_reference_that_nothing_binds_is_linear() {
    assert_linear("calls below nested images", 1 << 9, |count| {
        let document = parse("[a][q]\n\n[^n]: y\n");
        document.edit(MarkdownOptions::default(), |mut editor| {
            let block = editor.children(editor.root_id()).next().unwrap();
            let image = || {
                EventKind::Start(Tag::Image(Target::Resource {
                    destination: Text::Literal("/i"),
                    title: None,
                }))
            };
            let call = || EventKind::FootnoteReference {
                identifier: Text::Literal("N"),
                label: Some(Text::Literal("n")),
            };
            let mut at = editor.children(block).next().unwrap();
            for _ in 0..count {
                at = editor.append_child(at, image()).unwrap();
            }
            for _ in 0..count {
                let beside = editor.append_child(at, image()).unwrap();
                editor.append_child(beside, call()).unwrap();
            }
            black_box(editor.resolution());
            timed(|| editor.normalize())
        })
    });
}

/// An attention edit takes time in its block, not in its item or its list, whatever they record of
/// their spacing: blocks of one large item of a loose list that asks for no blank lines (#593), or
/// that come to continue the definitions before them, in one item, in as many items of one list, in
/// as many lists, and one after many items that end in HTML that takes the blank line after it.
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn editing_blocks_of_one_large_list_is_linear() {
    let edit = |label: &str, size: usize, taking: bool, source: &dyn Fn(usize) -> String| {
        assert_linear(label, size, |count| {
            let document = normalized(parse(&source(count)));
            document.edit(MarkdownOptions::default(), |mut editor| {
                let blocks: Vec<_> = editor
                    .descendants(editor.root_id())
                    .filter(|&id| {
                        matches!(
                            editor.node(id).unwrap().kind(),
                            EventKind::Start(Tag::Paragraph | Tag::Heading(_))
                        )
                    })
                    .collect();
                black_box(editor.resolution());
                timed(|| {
                    // One block is edited as often as the list is long.
                    for &block in blocks.iter().cycle().take(blocks.len().max(count)) {
                        if taking {
                            editor.unemphasize(block, 0..1).unwrap();
                        }
                        editor.emphasize(block, 0..1).unwrap();
                    }
                })
            })
        });
    };
    edit("one item that records no spread", 1 << 9, false, &|count| {
        format!(
            "- ***\n{}\n- c\n",
            "  [a]: /u\n  x\n  y\n  ===\n".repeat(count)
        )
    });
    edit("one item of continued headings", 1 << 9, true, &|count| {
        format!(
            "- ***\n{}\n- c\n",
            "  [a]: /u\n  *<div>* x\n  y\n  ===\n".repeat(count)
        )
    });
    edit("one spread item", 1 << 9, true, &|count| {
        "- p\n".to_owned() + &"\n  [a]: /u\n\n  *<div>* x\n".repeat(count)
    });
    edit("many items of one list", 1 << 9, true, &|count| {
        "- [a]: /u\n\n  *<div>* x\n\n".repeat(count)
    });
    edit("many lists", 1 << 9, true, &|count| {
        "- [a]: /u\n\n  *<div>* x\n\n***\n\n".repeat(count)
    });
    edit("one block after many items", 1 << 9, true, &|count| {
        "- <!--\n".repeat(count) + "- [a]: /u\n\n  *<div>* x\n"
    });
}

/// Normalizing and writing lists whose tightness an edit has flipped takes linear time:
/// one of many items, many of one item, and many nested in one another.
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn settling_the_spacing_of_lists_is_linear() {
    let settle = |label: &str, size: usize, source: &dyn Fn(usize) -> String| {
        assert_linear(label, size, |count| {
            let document = parse(&source(count));
            edit(document, |mut editor| {
                let ids = editor.descendants(editor.root_id()).collect::<Vec<_>>();
                for id in ids {
                    if let EventKind::Start(Tag::List { start, tight }) =
                        *editor.view().node(id).unwrap().kind()
                    {
                        let kind = Tag::List {
                            start,
                            tight: !tight,
                        };
                        editor.set_kind(id, EventKind::Start(kind)).unwrap();
                    }
                }
                // The commit normalizes the tree, with nothing detached to free; the document is
                // dropped after the timed part.
                let mut committed = None;
                timed(|| {
                    let document = committed.insert(editor.commit());
                    black_box(to_markdown(document).ok());
                })
            })
        });
    };
    settle("many items", 1 << 10, &|count| "- <!--\n".repeat(count));
    settle("many loose items", 1 << 10, &|count| {
        "- a\n  - b\n".repeat(count)
    });
    settle("many lists", 1 << 10, &|count| {
        "- [a]: /u\n      <div> x\n\n***\n\n".repeat(count)
    });
    settle("one item of many lists", 1 << 10, &|count| {
        "- ***\n".to_owned() + &"  - <!--\n  * <!--\n".repeat(count)
    });
    settle("nested lists", 1 << 9, &|count| {
        "- ".repeat(count) + "<!--\n"
    });
}

/// Edits that leave the tree as it was, each followed by `normalize`, take time linear in the
/// number of cycles, though each cycle leaves its garbage in the arena, as `normalize` walks only
/// the document's tree, and so do its checks in debug builds (#640): adding an item that ends in an
/// HTML block to a list and detaching its first, as the judge of the list's spacing keeps the shape
/// of each block by node. #640's cycle of emphasis ending in whitespace, in one session, is
/// `editing_and_committing_again_and_again_is_linear`'s.
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn editing_and_normalizing_again_and_again_is_linear() {
    // In one session, opened before the timed part, which normalizes through the editor.
    assert_linear("items ending in HTML", 1 << 10, |cycles| {
        let document = parse("- a\n- <div>\n");
        edit(document, |mut editor| {
            let list = editor.children(editor.root_id()).next().unwrap();
            timed(|| {
                for _ in 0..cycles {
                    let item = editor
                        .append_child(
                            list,
                            EventKind::Start(Tag::Item {
                                checked: None,
                                spread: false,
                            }),
                        )
                        .unwrap();
                    editor
                        .append_child(
                            item,
                            EventKind::Html {
                                value: Text::Literal("<div>"),
                                block: true,
                            },
                        )
                        .unwrap();
                    let first = editor.view().children(list).next().unwrap();
                    editor.detach(first).unwrap();
                    editor.normalize();
                    assert_eq!(editor.view().children(list).count(), 2);
                }
            })
        })
    });
}

/// Add a paragraph of `texts` texts to the root and detach it, which the commit leaves behind.
fn detach_a_paragraph(editor: &mut Editor<'_>, texts: usize) {
    let root = editor.view().root().id();
    let paragraph = editor
        .append_child(root, EventKind::Start(Tag::Paragraph))
        .unwrap();
    for _ in 0..texts {
        editor
            .append_child(paragraph, EventKind::Text(Text::Literal("x")))
            .unwrap();
    }
    editor.detach(paragraph).unwrap();
}

/// The first block of `editor`'s tree, found through its view in constant time, so that a timed
/// loop that opens a session each cycle can find it in each.
fn first_block<'id>(editor: &Editor<'id>) -> NodeId<'id> {
    editor.view().root().first_child().unwrap().id()
}

/// Sessions that read bindings, each after the commits of the ones before it, take time linear in
/// the number of cycles, though every commit leaves its garbage in the arena, as the bindings are
/// built over the document's tree and the trees detached in the session, never over the arena:
/// emphasis and then none, each in a session of its own, which released versions took time
/// quadratic in the cycles over, as each session's emphasis built its bindings over the whole
/// arena; and a paragraph added and detached in each session, whose bindings are then read
/// through the session's resolution and its view's, whose parse options are set, which check the
/// document's tree and the detached one, and whose document is resolved and its events read once
/// committed, which walk its tree, never the arena.
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn reading_bindings_after_commits_again_and_again_is_linear() {
    assert_linear("emphasis, then none, a session each", 1 << 10, |cycles| {
        let mut document = parse("a b\n");
        timed(|| {
            for _ in 0..cycles {
                document = document.edit(MarkdownOptions::default(), |mut editor| {
                    editor.emphasize(first_block(&editor), 0..1).unwrap();
                    editor.commit()
                });
                document = document.edit(MarkdownOptions::default(), |mut editor| {
                    editor.unemphasize(first_block(&editor), 0..1).unwrap();
                    editor.commit()
                });
                let paragraph = document.root().first_child().unwrap();
                assert_eq!(paragraph.children().count(), 1);
            }
        })
    });
    assert_linear(
        "a tree detached in each session, its bindings read",
        1 << 10,
        |cycles| {
            let mut document = parse("[a]\n\n[a]: /u\n");
            timed(|| {
                for _ in 0..cycles {
                    document = document.edit(MarkdownOptions::default(), |mut editor| {
                        detach_a_paragraph(&mut editor, 16);
                        assert!(editor.resolution().definition("a").is_some());
                        assert!(editor.view().resolve().definition("a").is_some());
                        editor.set_parse_options(ParseOptions::default()).unwrap();
                        editor.commit()
                    });
                    assert!(document.resolve().definition("a").is_some());
                    black_box(document.events().count());
                }
            })
        },
    );
}

/// What each cycle of `reading_bindings_in_a_session_again_and_again_is_linear` does before it
/// reads the bindings.
#[derive(Clone, Copy, PartialEq)]
enum SessionCycle {
    /// A tree detached and attached again.
    Move,
    /// A move, then `Editor::normalize`, which frees nothing.
    MoveAndNormalize,
    /// A move, after texts that the session detached and attached again were joined by
    /// `Editor::normalize` before the cycles, which freed all but one of what the list held.
    MoveAfterJoining,
    /// An operation of attention refused after it planned on a copy.
    Refusal,
}

/// A session over 64 paragraphs of `x` and a definition, given to `session` with the first
/// paragraph, which `attend_and` emphasizes and unemphasizes in turn.
fn attention_session<R>(session: impl for<'id> FnOnce(Editor<'id>, NodeId<'id>) -> R) -> R {
    let document = parse(&("x\n\n".repeat(64) + "[a]: /u\n"));
    edit(document, |editor| {
        let paragraph = editor.children(editor.root_id()).next().unwrap();
        session(editor, paragraph)
    })
}

/// `count` operations of attention on `paragraph` in one session, emphasis and then none in turn,
/// so that the document's tree keeps its size, each followed by `read`.
fn attend_and(count: usize, read: impl for<'id> Fn(&mut Editor<'id>)) -> Duration {
    attention_session(|mut editor, paragraph| {
        timed(|| {
            for at in 0..count {
                if at % 2 == 0 {
                    editor.emphasize(paragraph, 0..1).unwrap();
                } else {
                    editor.unemphasize(paragraph, 0..1).unwrap();
                }
                read(&mut editor);
            }
        })
    })
}

/// In one session, operations of attention, each followed by a read of the view's bindings, take
/// time linear in the operations, as each frees what it leaves of its own, the old children it
/// replaces, the copy it planned on and what its merge left over, so that the view's resolution,
/// which builds its own bindings over every live tree, never walks them: the live content stays
/// the same size, so each read costs the same.
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn reading_the_views_bindings_after_each_operation_of_attention_is_linear() {
    assert_linear("attention, then the view's bindings", 1 << 10, |count| {
        attend_and(count, |editor| {
            black_box(editor.view().resolve().definition("a"));
        })
    });
}

/// In one session, operations of attention, each followed by `Editor::set_parse_options`, which
/// checks every node of every live tree, take time linear in the operations, as each frees what it
/// leaves of its own, so that no check walks it.
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn setting_parse_options_after_each_operation_of_attention_is_linear() {
    assert_linear("attention, then set_parse_options", 1 << 10, |count| {
        attend_and(count, |editor| {
            editor.set_parse_options(ParseOptions::default()).unwrap();
        })
    });
}

/// Reading a session's bindings takes time linear in its trees wherever the nodes of the trees it
/// detached are in the arena: the session detaches paragraphs of `x` whose text is at an index that
/// `clustered` holds, so that, were the bindings to file the nodes of detached trees in a table
/// hashed as the writer's was in v0.8.0, each would pass every one filed before it. They file them
/// in the radix trie that the writer numbers its nodes in, which no index slows. The session
/// empties the other paragraphs, which normalizing removes and frees, so that the read walks little
/// more than the chosen ones: a session renumbers nothing, where a commit would.
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn reading_bindings_after_detaching_chosen_paragraphs_is_linear() {
    assert_linear(
        "bindings after detaching chosen paragraphs",
        1 << 10,
        |count| {
            let document = parse(&("x\n\n".repeat(48 * count) + "[a]: /u\n"));
            edit(document, |mut editor| {
                let (chosen, others): (Vec<NodeId>, Vec<NodeId>) =
                    children(&editor, editor.root_id(), paragraph)
                        .into_iter()
                        .partition(|&id| {
                            clustered(arena_index(editor.children(id).next().unwrap()), 4 * count)
                        });
                assert!(chosen.len() >= count);
                for paragraph in others {
                    let text = editor.children(paragraph).next().unwrap();
                    editor.set_text(text, "").unwrap();
                }
                editor.normalize();
                let tree = editor.view().root().descendants().count();
                assert!(tree <= 3 * chosen.len() + 4, "{} nodes", tree);
                for &paragraph in &chosen[..count] {
                    editor.detach(paragraph).unwrap();
                }
                timed(|| {
                    black_box(editor.resolution().definition("a"));
                })
            })
        },
    );
}

/// In one session, reading the bindings after each of a run of edits takes time linear in the
/// number of edits, while the trees that the session detached before stay detached, as reading them
/// walks the trees that the session's list holds, which is kept within a constant of those trees,
/// never every node the session unlinked: through the session's resolution, which rebuilds the
/// bindings the session keeps, and through its view's, which builds its own. The session detaches a
/// paragraph of its own, which stays detached, and emphasizes one, which frees what it replaces.
/// The edits are moves, moves each followed by a normalize, which gives the list back with the
/// limit it had, moves after a normalize that freed what the list held, which compacts it, and
/// refused operations of attention, which take back what they listed.
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn reading_bindings_in_a_session_again_and_again_is_linear() {
    let cases = [
        (
            "moves, the session's bindings read",
            SessionCycle::Move,
            false,
        ),
        ("moves, the view's bindings read", SessionCycle::Move, true),
        (
            "moves and normalizing, the view's bindings read",
            SessionCycle::MoveAndNormalize,
            true,
        ),
        (
            "moves after texts joined by normalizing, the view's bindings read",
            SessionCycle::MoveAfterJoining,
            true,
        ),
        (
            "refusals, the session's bindings read",
            SessionCycle::Refusal,
            false,
        ),
        (
            "refusals, the view's bindings read",
            SessionCycle::Refusal,
            true,
        ),
    ];
    for (label, cycle, view) in cases {
        assert_linear(label, 1 << 10, |cycles| {
            let document = parse("a b\n\n[a]\n\nc\n\nx [*a* b] y\n\n[a]: /u\n");
            document.edit(MarkdownOptions::default(), |mut editor| {
                let root = editor.root_id();
                let blocks: Vec<NodeId> = editor
                    .children(root)
                    .filter(|&id| matches!(editor.node(id).unwrap().kind(), EventKind::Start(_)))
                    .collect();
                let (first, moved, kept, refused) = (blocks[0], blocks[1], blocks[2], blocks[3]);
                editor.emphasize(first, 0..1).unwrap();
                editor.detach(kept).unwrap();
                if cycle == SessionCycle::MoveAfterJoining {
                    let texts: Vec<NodeId> = (0..cycles)
                        .map(|_| {
                            let text = EventKind::Text(Text::Literal("x"));
                            editor.append_child(moved, text).unwrap()
                        })
                        .collect();
                    for &text in &texts {
                        editor.detach(text).unwrap();
                    }
                    // A read, which keeps the list to the texts and the trees detached before, so
                    // that it is not compacted again until as many more are listed.
                    assert!(editor.resolution().definition("a").is_some());
                    for &text in &texts {
                        editor.attach(moved, text, None).unwrap();
                    }
                    editor.normalize();
                }
                timed(|| {
                    for _ in 0..cycles {
                        if cycle == SessionCycle::Refusal {
                            assert!(editor.unemphasize(refused, 0..7).is_err());
                        } else {
                            editor.detach(moved).unwrap();
                            editor.attach(root, moved, None).unwrap();
                        }
                        if cycle == SessionCycle::MoveAndNormalize {
                            editor.normalize();
                        }
                        let bound = if view {
                            editor.view().resolve().definition("a").is_some()
                        } else {
                            editor.resolution().definition("a").is_some()
                        };
                        assert!(bound);
                    }
                })
            })
        });
    }
}

/// Edit and commit cycles that leave the tree as it was take time linear in the number of cycles,
/// as a commit normalizes the document's tree and compacts it, leaving behind what its session left
/// detached, so that no session's garbage outlasts its commit (`design/spelling.md`, *Time*):
/// #640's cycle of emphasis ending in whitespace, then that text emptied, each in a session of its
/// own; and an item that ends in an HTML block added to a list and its first detached, which the
/// compaction leaves behind, so the arena stays as long as the tree; and #640's cycle in one
/// session, normalized through the editor at each step, as a loop of edits and `format` is.
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn editing_and_committing_again_and_again_is_linear() {
    // The arena's slots, which a commit leaves exactly the tree's nodes, counted once a run.
    let arena_len = |document: &Document| document.slots().len();
    assert_linear("emphasis ending in whitespace", 1 << 10, |cycles| {
        let mut document = parse("*a*\n");
        timed(|| {
            for _ in 0..cycles {
                document = document.edit(MarkdownOptions::default(), |mut editor| {
                    let paragraph = first_block(&editor);
                    let emphasis = editor.view().children(paragraph).next().unwrap();
                    let text = editor.view().children(emphasis).next().unwrap();
                    editor.set_text(text, "a ").unwrap();
                    editor.commit()
                });
                document = document.edit(MarkdownOptions::default(), |mut editor| {
                    let space = editor.view().children(first_block(&editor)).last().unwrap();
                    editor.set_text(space, "").unwrap();
                    editor.commit()
                });
                let paragraph = document.root().first_child().unwrap();
                assert_eq!(paragraph.children().count(), 1);
            }
        })
    });
    assert_linear(
        "emphasis ending in whitespace, in one session",
        1 << 10,
        |cycles| {
            let document = parse("*a*\n");
            document.edit(MarkdownOptions::default(), |mut editor| {
                let paragraph = editor.children(editor.root_id()).next().unwrap();
                timed(|| {
                    for _ in 0..cycles {
                        let emphasis = editor.view().children(paragraph).next().unwrap();
                        let text = editor.view().children(emphasis).next().unwrap();
                        editor.set_text(text, "a ").unwrap();
                        editor.normalize();
                        let space = editor.view().children(paragraph).last().unwrap();
                        editor.set_text(space, "").unwrap();
                        editor.normalize();
                        assert_eq!(editor.view().children(paragraph).count(), 1);
                    }
                })
            })
        },
    );
    assert_linear("items ending in HTML", 1 << 10, |cycles| {
        let mut document = parse("- a\n- <div>\n");
        let nodes = arena_len(&document) - 1;
        timed(|| {
            for _ in 0..cycles {
                document = document.edit(MarkdownOptions::default(), |mut editor| {
                    let list = first_block(&editor);
                    let item = editor
                        .append_child(
                            list,
                            EventKind::Start(Tag::Item {
                                checked: None,
                                spread: false,
                            }),
                        )
                        .unwrap();
                    editor
                        .append_child(
                            item,
                            EventKind::Html {
                                value: Text::Literal("<div>"),
                                block: true,
                            },
                        )
                        .unwrap();
                    let first_item = editor.view().children(list).next().unwrap();
                    editor.detach(first_item).unwrap();
                    editor.commit()
                });
                let list = document.root().first_child().unwrap();
                assert_eq!(list.children().count(), 2);
                assert_eq!(to_markdown(&document).unwrap(), "- <div>\n- <div>\n");
            }
            // The item and its paragraph and text gone, the item and its HTML come.
            assert_eq!(arena_len(&document), nodes);
        })
    });
}

/// Taking attention out of a range takes time linear in its block, as putting it in does: a range
/// in the middle of one span of a long block, one from the innermost text to the end of attention
/// nested `count` deep, each level of which keeps what it holds before the range, one block of a
/// large document against one of a small one, and a loop over every block of a document in one
/// session.
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn unemphasizing_ranges_is_linear() {
    assert_linear("one span", 1 << 6, |count| {
        let source = String::from("*") + &"a [b](/u) `c` d ".repeat(count) + "e*\n";
        let document = parse(&source);
        document.edit(MarkdownOptions::default(), |mut editor| {
            let block = editor.children(editor.root_id()).next().unwrap();
            timed(move || {
                editor.unemphasize(block, 2 * count..6 * count).unwrap();
            })
        })
    });
    assert_linear("nested", 1 << 9, |count| {
        let mut source = String::new();
        for level in 0..count {
            source.push_str(if level % 2 == 0 { "*a " } else { "**a " });
        }
        source.push('z');
        for level in (0..count).rev() {
            source.push_str(if level % 2 == 0 { " a*" } else { " a**" });
        }
        let document = parse(&(source + "\n"));
        document.edit(MarkdownOptions::default(), |mut editor| {
            let block = editor.children(editor.root_id()).next().unwrap();
            let (z, end) = (2 * count, 4 * count + 1);
            timed(move || {
                black_box(editor.unemphasize(block, z..end).is_ok());
            })
        })
    });
    let unemphasize = |paragraphs: usize| {
        let source = String::from("*x*\n\n") + &"*[a] b* c\n\n".repeat(paragraphs) + "[a]: /u\n";
        let document = parse(&source);
        document.edit(MarkdownOptions::default(), |mut editor| {
            let block = editor.children(editor.root_id()).next().unwrap();
            black_box(editor.resolution());
            timed(|| {
                for _ in 0..100 {
                    editor.unemphasize(block, 0..1).unwrap();
                }
            })
        })
    };
    assert_against_control("one block of many", 1 << 11, unemphasize, |_| {
        unemphasize(1)
    });
    assert_linear("every block", 1 << 8, |count| {
        let document = parse(&("*[a] b* c\n\n".repeat(count) + "[a]: /u\n"));
        document.edit(MarkdownOptions::default(), |mut editor| {
            let paragraphs = children(&editor, editor.root_id(), paragraph);
            timed(move || {
                for &paragraph in &paragraphs {
                    editor.unemphasize(paragraph, 1..4).unwrap();
                }
            })
        })
    });
    // A definition, a run of `separators` separators, which a built or edited tree can hold, and
    // a paragraph, whose check looks back past at most one of them (#605).
    // Built in the session that edits it, before the timed part, which builds its bindings, as
    // in a session opened after the build.
    let after_separators = |separators: usize| {
        let document = parse("[a]: /u\n");
        edit(document, |mut editor| {
            let root = editor.root_id();
            for _ in 0..separators {
                let separator = EventKind::Separator {
                    value: Text::Literal("\n"),
                    conditional: false,
                };
                editor.append_child(root, separator).unwrap();
            }
            let block = editor
                .append_child(root, EventKind::Start(Tag::Paragraph))
                .unwrap();
            editor
                .append_child(block, EventKind::Text(Text::Literal("x y")))
                .unwrap();
            timed(|| {
                for _ in 0..100 {
                    editor.emphasize(block, 0..1).unwrap();
                    editor.unemphasize(block, 0..1).unwrap();
                }
            })
        })
    };
    assert_against_control("after separators", 1 << 10, after_separators, |_| {
        after_separators(1)
    });
    // A task item of a tight list, holding a run of `separators` separators and then its
    // paragraph, whose check looks past at most one of them for the checkbox (#615), against
    // the same item without a checkbox.
    let in_task = |separators: usize, source: &str| {
        let document = Document::parse(source.to_owned(), &ParseOptions::gfm()).unwrap();
        edit(document, |mut editor| {
            let block = children(&editor, editor.root_id(), |_| true)[0];
            let item = editor.children(block).next().unwrap();
            let block = editor.children(item).next().unwrap();
            for _ in 0..separators {
                let separator = EventKind::Separator {
                    value: Text::Literal("\n"),
                    conditional: false,
                };
                let separator = editor.append_child(item, separator).unwrap();
                editor.detach(separator).unwrap();
                editor.attach(item, separator, Some(block)).unwrap();
            }
            timed(|| {
                for _ in 0..50 {
                    editor.emphasize(block, 0..1).unwrap();
                    editor.unemphasize(block, 0..1).unwrap();
                }
            })
        })
    };
    assert_against_control(
        "in a task item",
        1 << 10,
        |count| in_task(count, "- [ ] abc\n"),
        |count| in_task(count, "- abc\n"),
    );
}

/// A nest of `depth` block quotes, each holding a paragraph and the next.
fn quote_nest(depth: usize) -> Document {
    let source = (0..depth)
        .map(|level| ">".repeat(level + 1) + " a\n" + &">".repeat(level + 1) + "\n")
        .collect::<String>();
    parse(&source)
}

/// The block quotes of `tree`, outermost first.
fn block_quotes<'id>(tree: &impl Read<'id>) -> Vec<NodeId<'id>> {
    tree.descendants(tree.root_id())
        .filter(|&id| {
            matches!(
                tree.node(id).unwrap().kind(),
                EventKind::Start(Tag::BlockQuote)
            )
        })
        .collect()
}

/// Moving a container of blocks walks none of the blocks below it: a paragraph stores no
/// tightness to refresh, as the renderer finds it from the item and list around it (#353).
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn detaching_a_nest_of_block_quotes_outside_in_is_linear() {
    assert_linear("detach block quotes outside in", 1 << 7, |depth| {
        edit(quote_nest(depth), |mut editor| {
            let quotes = block_quotes(&editor);
            timed(|| {
                for &quote in &quotes {
                    editor.detach(quote).unwrap();
                }
            })
        })
    });
    assert_linear("extract_children down block quotes", 1 << 7, |depth| {
        edit(quote_nest(depth), |mut editor| {
            let quotes = block_quotes(&editor);
            timed(|| {
                for &quote in &quotes {
                    editor.extract_children(quote).unwrap();
                }
            })
        })
    });
    // Each new block quote is attached around the nest, detached, as the next wraps it.
    assert_linear("wrap block quotes in a block quote", 1 << 7, |count| {
        edit(quote_nest(count), |mut editor| {
            let root = editor.root_id();
            let quotes = block_quotes(&editor);
            editor.detach(quotes[0]).unwrap();
            let mut tree = quotes[0];
            timed(|| {
                for _ in 0..count {
                    let wrapper = editor
                        .append_child(root, EventKind::Start(Tag::BlockQuote))
                        .unwrap();
                    editor.detach(wrapper).unwrap();
                    editor.attach(wrapper, tree, None).unwrap();
                    tree = wrapper;
                }
            })
        })
    });
}

/// Wrap the nest of `count` block quotes of `document`, attached, in one new block quote after
/// another, timed.
fn wrap_attached_quotes(document: Document, count: usize) -> Duration {
    edit(document, |mut editor| {
        let root = editor.root_id();
        let mut tree = block_quotes(&editor)[0];
        timed(|| {
            for _ in 0..count {
                let wrapper = editor
                    .append_child(root, EventKind::Start(Tag::BlockQuote))
                    .unwrap();
                editor.attach(wrapper, tree, None).unwrap();
                tree = wrapper;
            }
        })
    })
}

/// Moving a subtree within the attached document checks nothing below it, as no move looks a
/// definition up or keeps a record of bindings (#357).
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn wrapping_an_attached_nest_of_block_quotes_is_linear() {
    assert_linear("wrap an attached nest of block quotes", 1 << 7, |count| {
        wrap_attached_quotes(quote_nest(count), count)
    });
}

/// A tree that holds a copy of a definition is moved in as one without: a moved definition binds
/// as the first of its label in document order wherever it lands, so nothing walks the blocks
/// moved for copies, which wrapping a nest again and again would walk each time (#357).
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn wrapping_an_attached_nest_of_block_quotes_beside_a_copy_is_linear() {
    assert_linear("wrap an attached nest beside a copy", 1 << 7, |count| {
        let nest = quote_nest(count);
        let source = String::from("[c]: /1\n\n[c]: /2\n\n") + nest.source();
        wrap_attached_quotes(parse(&source), count)
    });
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn detaching_and_attaching_among_many_siblings_is_linear() {
    assert_linear("detach last first", 1 << 9, |count| {
        let document = parse(&"a\n\n".repeat(count));
        edit(document, |mut editor| {
            let nodes: Vec<NodeId> = editor.children(editor.root_id()).collect();
            timed(|| {
                for &id in nodes.iter().rev() {
                    editor.detach(id).unwrap();
                }
            })
        })
    });
    assert_linear("attach before the last", 1 << 9, |count| {
        let document = parse(&"a\n\n".repeat(count));
        edit(document, |mut editor| {
            let root = editor.root_id();
            let nodes: Vec<NodeId> = editor.children(root).collect();
            let (&last, moved) = nodes.split_last().unwrap();
            for &id in moved {
                editor.detach(id).unwrap();
            }
            timed(|| {
                for &id in moved {
                    editor.attach(root, id, Some(last)).unwrap();
                }
            })
        })
    });
    assert_linear("detach from a wide item", 1 << 9, |count| {
        let document = parse(&("- a\n".to_owned() + &"\n  b\n".repeat(count)));
        edit(document, |mut editor| {
            let list = editor.children(editor.root_id()).next().unwrap();
            let item = editor.children(list).next().unwrap();
            assert!(matches!(
                editor.node(item).unwrap().kind(),
                EventKind::Start(Tag::Item { .. })
            ));
            let nodes: Vec<NodeId> = editor.children(item).collect();
            assert_eq!(nodes.len(), 2 * count + 1);
            timed(|| {
                for &id in &nodes {
                    editor.detach(id).unwrap();
                }
            })
        })
    });
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn editing_deep_in_phrasing_is_linear() {
    // The innermost emphasis of the nest in `tree`.
    fn innermost_of<T: Tree>(tree: &T) -> NodeRef<'_, T::Marker, T::Text> {
        let mut innermost = tree.root_node();
        while let Some(emphasis) = innermost.children().find(|node| {
            matches!(
                node.kind(),
                EventKind::Start(Tag::Emphasis | Tag::Paragraph { .. })
            )
        }) {
            innermost = emphasis;
        }
        innermost
    }
    // A document of one paragraph, a nest of emphasis `depth` deep around text.
    let nest = |depth: usize| parse(&("*a ".repeat(depth) + "x" + &" a*".repeat(depth)));
    // Reading a fragment deep in phrasing takes time in the fragment, given a `Resolution`, which
    // takes time in the document to build, once for every read of an unchanged document. An edit
    // ends the borrow, so a read after one builds a fresh `Resolution`, in time in the document.
    assert_linear("parse_children deep in phrasing", 1 << 9, |depth| {
        let document = nest(depth);
        let innermost = innermost_of(&document);
        timed(|| {
            let resolution = document.resolve();
            let innermost = resolution.at(innermost).unwrap();
            for _ in 0..depth {
                black_box(innermost.parse_children("[r]").unwrap());
            }
        })
    });
    // Copying each fragment in, in place of the children, takes time in the fragment.
    assert_linear("replacing children deep in phrasing", 1 << 9, |depth| {
        let document = nest(depth);
        let resolution = document.resolve();
        let fragment = resolution
            .at(innermost_of(&document))
            .unwrap()
            .parse_children("[r]")
            .unwrap();
        let children: Vec<NodeRef> = fragment.root().children().collect();
        let options = base_markdown::InsertOptions::default();
        edit(document, |mut editor| {
            let innermost = innermost_of(&editor).id();
            timed(|| {
                for _ in 0..depth {
                    editor.extract_children(innermost).unwrap();
                    editor
                        .insert_from(innermost, None, children.iter().copied(), &options)
                        .unwrap();
                }
            })
        })
    });
    assert_linear("attach deep in phrasing", 1 << 9, |depth| {
        edit(nest(depth), |mut editor| {
            let innermost = innermost_of(&editor).id();
            let text = editor.children(innermost).next().unwrap();
            timed(|| {
                for _ in 0..depth {
                    editor.attach(innermost, text, None).unwrap();
                }
            })
        })
    });
}

// The rules that look at ancestors, no footnote call in a link and no break in a table cell or a
// heading of level 3 to 6, are spellability (contract 1.2), so an edit at the bottom of a nest
// under one checks the parent alone and climbs nothing: adding what the rule is about, moving a
// node there and changing the heading's level take constant time each.
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn editing_the_bottom_of_a_nest_under_an_ancestor_rule_is_linear() {
    // A session of a nest of `depth` emphasis between `open` and `close`, with its innermost.
    fn nest<R>(
        depth: usize,
        open: &str,
        close: &str,
        session: impl for<'id> FnOnce(Editor<'id>, NodeId<'id>) -> R,
    ) -> R {
        let source = format!(
            "{open}{}x{}{close}",
            "*a ".repeat(depth),
            " a*".repeat(depth)
        );
        edit(
            Document::parse(source, &ParseOptions::gfm()).unwrap(),
            |editor| {
                let mut innermost = editor.root_id();
                while let Some(child) = editor.children(innermost).find(|&child| {
                    matches!(editor.node(child).unwrap().kind(), EventKind::Start(_))
                        && !matches!(
                            editor.node(child).unwrap().kind(),
                            EventKind::Start(Tag::Image(_))
                        )
                }) {
                    innermost = child;
                }
                session(editor, innermost)
            },
        )
    }
    let call = || EventKind::FootnoteReference {
        identifier: Text::Literal("N"),
        label: None,
    };
    for (open, close, kind) in [
        ("[", "](/u)\n", call()),
        ("| ", " |\n| - |\n", EventKind::HardBreak),
        ("### ", "\n", EventKind::HardBreak),
    ] {
        assert_linear(("append_child at the bottom of", open), 1 << 9, |depth| {
            nest(depth, open, close, |mut editor, innermost| {
                timed(|| {
                    for _ in 0..depth {
                        editor.append_child(innermost, kind.clone()).unwrap();
                    }
                })
            })
        });
        assert_linear(("attach at the bottom of", open), 1 << 9, |depth| {
            nest(depth, open, close, |mut editor, innermost| {
                let added = editor.append_child(innermost, kind.clone()).unwrap();
                timed(|| {
                    for _ in 0..depth {
                        editor.attach(innermost, added, None).unwrap();
                    }
                })
            })
        });
    }
    assert_linear("set_kind of a heading over a nest", 1 << 9, |depth| {
        nest(depth, "### ", "\n", |mut editor, innermost| {
            let heading = editor.children(editor.root_id()).next().unwrap();
            editor
                .append_child(innermost, EventKind::HardBreak)
                .unwrap();
            timed(|| {
                for level in 0..depth {
                    editor
                        .set_kind(
                            heading,
                            EventKind::Start(Tag::Heading(2 + (level % 2) as u8)),
                        )
                        .unwrap();
                }
            })
        })
    });
}

/// A detached nest of `depth` emphasis nodes, each holding text, a footnote call and the next, in
/// a paragraph, so that each tree a move makes has names to move too; and the emphasis nodes,
/// outermost first. Phrasing, as detaching a container of blocks refreshes the paragraphs in it
/// (`refresh_context`), which a nest of block quotes would time instead. Built in a session,
/// which `session` is given before a commit, as the commit would free the nest.
fn detached_nest<R>(
    depth: usize,
    session: impl for<'id> FnOnce(Editor<'id>, Vec<NodeId<'id>>) -> R,
) -> R {
    use base_markdown::stream::Text;
    let document = parse("p\n\n[^N]: n\n");
    edit(document, |mut editor| {
        let paragraph = editor.children(editor.root_id()).next().unwrap();
        let mut parent = paragraph;
        let mut nest = Vec::new();
        for _ in 0..depth {
            let emphasis = editor
                .append_child(parent, EventKind::Start(Tag::Emphasis))
                .unwrap();
            editor
                .append_child(emphasis, EventKind::Text(Text::Literal("a ")))
                .unwrap();
            editor
                .append_child(
                    emphasis,
                    EventKind::FootnoteReference {
                        identifier: Text::Literal("N"),
                        label: None,
                    },
                )
                .unwrap();
            nest.push(emphasis);
            parent = emphasis;
        }
        editor.detach(nest[0]).unwrap();
        session(editor, nest)
    })
}

// Moves between detached trees renumber the smaller side of each move.
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn detaching_a_detached_nest_outside_in_is_linear() {
    // Each detach leaves one emphasis's own nodes behind, which are renumbered, not the nest
    // below.
    assert_linear("detach a detached nest outside in", 1 << 8, |depth| {
        detached_nest(depth, |mut editor, nest| {
            timed(|| {
                for &emphasis in &nest[1..] {
                    editor.detach(emphasis).unwrap();
                }
            })
        })
    });
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn extracting_children_down_a_detached_nest_is_linear() {
    assert_linear("extract_children down a detached nest", 1 << 8, |depth| {
        detached_nest(depth, |mut editor, nest| {
            timed(|| {
                for &emphasis in &nest {
                    editor.extract_children(emphasis).unwrap();
                }
            })
        })
    });
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn wrapping_a_detached_tree_again_and_again_is_linear() {
    // Each new container joins the tree it wraps, which keeps its number.
    assert_linear("wrap a detached tree again and again", 1 << 8, |count| {
        detached_nest(count, |mut editor, nest| {
            let paragraph = editor
                .view()
                .children(editor.view().root().id())
                .next()
                .unwrap();
            let mut tree = nest[0];
            timed(|| {
                for _ in 0..count {
                    let wrapper = editor
                        .append_child(paragraph, EventKind::Start(Tag::Emphasis))
                        .unwrap();
                    editor.detach(wrapper).unwrap();
                    editor.attach(wrapper, tree, None).unwrap();
                    tree = wrapper;
                }
            })
        })
    });
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn taking_a_detached_tree_apart_in_a_random_order_is_quasilinear() {
    // Each node is renumbered only when it ends in a tree at most half as large, so taking a
    // tree apart in any order takes time `n log n`, which grows at most about 11 times here.
    assert_linear(
        "take a detached tree apart in a random order",
        1 << 8,
        |depth| {
            detached_nest(depth, |mut editor, nest| {
                let mut ids: Vec<NodeId> = editor.view().descendants(nest[0]).skip(1).collect();
                let mut state = 0x9E37_79B9_u64;
                for at in (1..ids.len()).rev() {
                    state ^= state << 13;
                    state ^= state >> 7;
                    state ^= state << 17;
                    ids.swap(at, (state % (at as u64 + 1)) as usize);
                }
                timed(|| {
                    for &id in &ids {
                        editor.detach(id).unwrap();
                    }
                })
            })
        },
    );
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn editing_an_item_that_ends_in_many_definitions_is_linear() {
    let item = |count: usize| {
        let definitions: String = (0..count).map(|i| format!("  [d{}]: /u\n", i)).collect();
        parse(&("- a\n\n".to_owned() + &definitions))
    };
    assert_linear("detach each definition", 1 << 9, |count| {
        let document = item(count);
        edit(document, |mut editor| {
            let list = editor.children(editor.root_id()).next().unwrap();
            let item = editor.children(list).next().unwrap();
            let definitions = children(&editor, item, |kind| {
                matches!(kind, EventKind::Definition { .. })
            });
            assert_eq!(definitions.len(), count);
            timed(|| {
                for &id in &definitions {
                    editor.detach(id).unwrap();
                }
            })
        })
    });
    assert_linear("set the kind of its paragraph", 1 << 9, |count| {
        let document = item(count);
        edit(document, |mut editor| {
            let list = editor.children(editor.root_id()).next().unwrap();
            let item = editor.children(list).next().unwrap();
            let paragraph = children(&editor, item, paragraph)[0];
            timed(|| {
                for _ in 0..count {
                    editor
                        .set_kind(paragraph, EventKind::Start(Tag::Paragraph))
                        .unwrap();
                }
            })
        })
    });
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn appending_to_two_wide_parents_is_linear() {
    assert_linear("append", 1 << 9, |count| {
        let document = parse(&("> a\n".repeat(count) + "\n" + &"b\n\n".repeat(count)));
        edit(document, |mut editor| {
            let root = editor.root_id();
            let quote = editor.children(root).next().unwrap();
            timed(|| {
                for _ in 0..count {
                    editor
                        .append_child(quote, EventKind::Start(Tag::Paragraph))
                        .unwrap();
                    editor
                        .append_child(root, EventKind::Start(Tag::Paragraph))
                        .unwrap();
                }
            })
        })
    });
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn attaching_deep_in_block_containers_is_linear() {
    assert_linear("attach deep", 1 << 8, |count| {
        let document = parse(&("> ".repeat(count) + "a\n" + &"\nx\n".repeat(count)));
        edit(document, |mut editor| {
            let root = editor.root_id();
            let mut bottom = editor.children(root).next().unwrap();
            while let Some(&quote) = children(&editor, bottom, |kind| {
                matches!(kind, EventKind::Start(Tag::BlockQuote))
            })
            .first()
            {
                bottom = quote;
            }
            let paragraphs = children(&editor, root, paragraph);
            timed(|| {
                for &id in &paragraphs {
                    editor.attach(bottom, id, None).unwrap();
                }
            })
        })
    });
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn replacing_sections_with_footnotes_is_linear() {
    let replacement = parse("# r\n\nc[^z]\n\n[^z]: w\n");
    assert_linear("replace", 1 << 7, |count| {
        edit(parse(&"# a\n\nb\n\n".repeat(count)), |mut editor| {
            let root = editor.view().root().id();
            timed(|| {
                for _ in 0..count {
                    editor
                        .replace_heading_section(root, 0, &replacement, true, false)
                        .unwrap();
                }
            })
        })
    });
    // After an edit, and after a replacement that leaves a call outside the section without its
    // definition, a replacement looks nothing up, as its copies keep their names.
    assert_linear("replace after an unrelated edit", 1 << 7, |count| {
        let document = parse(&"# a\n\nb\n\n".repeat(count));
        edit(document, |mut editor| {
            let root = editor.root_id();
            let paragraph = children(&editor, root, paragraph)[0];
            editor.detach(paragraph).unwrap();
            timed(|| {
                for _ in 0..count {
                    editor
                        .replace_heading_section(root, 0, &replacement, true, false)
                        .unwrap();
                }
            })
        })
    });
    assert_linear("replace after a call loses its binding", 1 << 7, |count| {
        let document = parse(
            &("x[^gone]\n\n# a\n\nb\n\n[^gone]: g\n\n".to_owned() + &"# a\n\nb\n\n".repeat(count)),
        );
        edit(document, |mut editor| {
            let root = editor.root_id();
            let heading = editor
                .children(root)
                .position(|id| {
                    matches!(
                        editor.node(id).unwrap().kind(),
                        EventKind::Start(Tag::Heading(_))
                    )
                })
                .unwrap();
            timed(|| {
                for _ in 0..count {
                    editor
                        .replace_heading_section(root, heading, &replacement, true, false)
                        .unwrap();
                }
            })
        })
    });
}

// Incremental parsing.

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn incremental_parsing_after_a_long_first_line_is_linear() {
    // Each push completes a line, so each prepares a parser, which must not search the long first
    // line for a line ending again.
    assert_incremental_linear("long first line", 1 << 7, |count| {
        let mut pieces = vec!["# ".to_owned() + &"a".repeat(count * 64) + "\n"];
        pieces.extend((0..count).map(|_| String::from("b\n\n")));
        pieces
    });
    assert_incremental_linear("one character per push", 1 << 8, |count| {
        "a *b*\n\n"
            .repeat(count)
            .chars()
            .map(String::from)
            .collect()
    });
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn incremental_parsing_of_open_blocks_is_linear() {
    type Source = fn(usize) -> String;
    let shapes: [(&str, Source); 4] = [
        ("open fence", |n| "```\n".to_owned() + &"a\n".repeat(n)),
        ("paragraph", |n| "a\n".repeat(n)),
        ("list", |n| "- a\n".repeat(n)),
        ("definitions", |n| {
            (0..n).map(|index| format!("[a{index}]: /u\n")).collect()
        }),
    ];
    for (label, source) in shapes {
        assert_incremental_linear(label, 1 << 8, |count| lines(&source(count)));
    }
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn incremental_parsing_of_an_open_block_a_character_at_a_time_is_linear() {
    for (label, line) in [
        ("open fence", "a\n"),
        ("paragraph", "a\n"),
        ("list", "- a\n"),
    ] {
        let head = if label == "open fence" { "```\n" } else { "" };
        assert_incremental_linear(label, 1 << 8, |count| {
            (head.to_owned() + &line.repeat(count))
                .chars()
                .map(String::from)
                .collect()
        });
    }
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn writing_lazy_lines_in_deep_quotes_is_linear() {
    // Each enclosing container writes its prefix on every line, so the output is the depth times
    // the lines, which the writer's nesting limit bounds (#327).
    assert_linear("lazy lines", 1 << 7, |count| {
        let document = normalized(parse(&("> ".repeat(32) + "a\n" + &"b\n".repeat(count))));
        timed(|| {
            black_box(to_markdown(&document).unwrap());
        })
    });
}

#[test]
fn timing_tests_are_named_for_their_suite() {
    // `cargo bake test:linear-time` runs the tests whose names hold `linear` under
    // `--cfg linear_time`, so a test marked to run only there but named otherwise would run
    // nowhere. A test that times code but is not marked fails in the other tests
    // (`support::linear::timing`); this checks the marked ones. Each `linear_time` in the code is
    // read in one of the forms in use, and any other fails, rather than being passed over: a test
    // ignored without the cfg, or, among the library's own tests, a test, a test module or a file
    // of tests compiled only under it, a helper or an import that only those tests use, allowed to
    // be unused without it, and the checks that the cfg is set (design/linear-time.md).
    use regex::Regex;
    fn files(directory: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(directory).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                files(&path, out);
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                out.push(path);
            }
        }
    }
    // The source with its comments, and the contents of its strings and characters, blanked,
    // keeping every offset, so that only code is read.
    fn code(source: &str) -> String {
        let raw_string = Regex::new(r##"^b?r(#*)""##).unwrap();
        let bytes = source.as_bytes();
        let mut out = bytes.to_vec();
        let blank = |out: &mut Vec<u8>, range: std::ops::Range<usize>| {
            for byte in &mut out[range] {
                if *byte != b'\n' {
                    *byte = b' ';
                }
            }
        };
        let ident =
            |at: usize| at > 0 && (bytes[at - 1].is_ascii_alphanumeric() || bytes[at - 1] == b'_');
        let mut at = 0;
        while at < bytes.len() {
            let rest = &source[at..];
            if rest.starts_with("//") {
                let end = rest.find('\n').map_or(bytes.len(), |end| at + end);
                blank(&mut out, at..end);
                at = end;
            } else if rest.starts_with("/*") {
                let (mut depth, mut end) = (0, at);
                while end < bytes.len() {
                    if source[end..].starts_with("/*") {
                        depth += 1;
                        end += 2;
                    } else if source[end..].starts_with("*/") {
                        depth -= 1;
                        end += 2;
                        if depth == 0 {
                            break;
                        }
                    } else {
                        end += 1;
                    }
                }
                blank(&mut out, at..end);
                at = end;
            } else if let Some(raw) = (!ident(at)).then(|| raw_string.captures(rest)).flatten() {
                let open = raw.get(0).unwrap().end();
                let close = format!("\"{}", &raw[1]);
                let end = at + open + rest[open..].find(&close).unwrap() + close.len();
                blank(&mut out, at + open..end - close.len());
                at = end;
            } else if bytes[at] == b'"' {
                let mut end = at + 1;
                while bytes[end] != b'"' {
                    end += if bytes[end] == b'\\' { 2 } else { 1 };
                }
                blank(&mut out, at + 1..end);
                at = end + 1;
            } else if bytes[at] == b'\'' {
                // A character, escaped or not, or else a lifetime, which is code.
                let length = rest[1..].chars().next().map_or(0, char::len_utf8);
                let end = if rest[1..].starts_with('\\') {
                    rest[2..].find('\'').map(|end| at + 2 + end)
                } else {
                    rest[1 + length..]
                        .starts_with('\'')
                        .then_some(at + 1 + length)
                };
                match end {
                    Some(end) => {
                        blank(&mut out, at + 1..end);
                        at = end + 1;
                    }
                    None => at += 1,
                }
            } else {
                at += 1;
            }
        }
        String::from_utf8(out).unwrap()
    }
    let forms = Regex::new(
        r#"(?x)
        (?P<ignored>\#\[\s*cfg_attr\s*\(\s*not\s*\(\s*linear_time\s*\)\s*,\s*ignore\s*=\s*"\s*"\s*\)\s*\])
        | (?P<compiled>\#\[\s*cfg\s*\(\s*linear_time\s*\)\s*\])
        | (?P<module>\#\[\s*cfg\s*\(\s*all\s*\(\s*(?:test\s*,\s*linear_time|linear_time\s*,\s*test)\s*\)\s*\)\s*\])
        | (?P<check>cfg!\s*\(\s*linear_time\s*\))
        | (?P<file>\#!\[\s*cfg\s*\(\s*linear_time\s*\)\s*\])
        | (?P<helper>\#\[\s*cfg_attr\s*\(\s*not\s*\(\s*linear_time\s*\)\s*,\s*allow\s*\(\s*(?:dead_code|unused_imports)\s*\)\s*\)\s*\])
        "#,
    )
    .unwrap();
    // The item after `at`, past whitespace and other attributes: its keyword and name, and where
    // its name ends.
    let item = Regex::new(
        r"^(?:\s|\#\[[^\]]*\])*(?:pub(?:\s*\([^)]*\))?\s+)?(?:(?:const|async|unsafe)\s+)*(fn|mod)\s+(\w+)",
    )
    .unwrap();
    let test = Regex::new(r"\#\[\s*test\s*\]").unwrap();
    let out_of_line = Regex::new(r"\bmod\s+\w+\s*;").unwrap();
    let mention = Regex::new(r"\blinear_time\b").unwrap();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut paths = Vec::new();
    files(&root.join("src"), &mut paths);
    files(&root.join("tests"), &mut paths);
    let mut timing = 0;
    for path in paths {
        let code = code(&std::fs::read_to_string(&path).unwrap());
        let line = |at: usize| code[..at].matches('\n').count() + 1;
        let place = |at: usize| format!("{}:{}", path.display(), line(at));
        let name_after = |at: usize, keyword: &str| {
            let captures = item
                .captures(&code[at..])
                .filter(|captures| &captures[1] == keyword)
                .unwrap_or_else(|| panic!("{}: no `{}` read after it", place(at), keyword));
            (
                String::from(&captures[2]),
                at + captures.get(0).unwrap().end(),
            )
        };
        let mut read = Vec::new();
        for form in forms.captures_iter(&code) {
            let whole = form.get(0).unwrap();
            read.push(whole.range());
            let mut names = Vec::new();
            if form.name("ignored").is_some() || form.name("compiled").is_some() {
                names.push(name_after(whole.end(), "fn").0);
            } else if form.name("module").is_some() {
                let (_, end) = name_after(whole.end(), "mod");
                let open = end + code[end..].find('{').unwrap();
                let mut depth = 0;
                let close = (open..code.len())
                    .find(|&at| {
                        depth += match code.as_bytes()[at] {
                            b'{' => 1,
                            b'}' => -1,
                            _ => 0,
                        };
                        depth == 0
                    })
                    .unwrap();
                for found in test.find_iter(&code[open..close]) {
                    names.push(name_after(open + found.end(), "fn").0);
                }
                assert!(!names.is_empty(), "{}: a module of no tests", place(open));
            } else if form.name("file").is_some() {
                // A file compiled only under the cfg, whose every test is a timing test. A module
                // in a file of its own would be compiled only under it too, unread here.
                assert!(
                    !out_of_line.is_match(&code),
                    "{}: a module out of line",
                    place(whole.start())
                );
                for found in test.find_iter(&code) {
                    names.push(name_after(found.end(), "fn").0);
                }
                assert!(
                    !names.is_empty(),
                    "{}: a file of no tests",
                    place(whole.start())
                );
            }
            for name in names {
                timing += 1;
                assert!(
                    name.contains("linear"),
                    "{}: {}",
                    place(whole.start()),
                    name
                );
            }
        }
        for found in mention.find_iter(&code) {
            assert!(
                read.iter().any(|range| range.contains(&found.start())),
                "{}: `linear_time` in a form this does not read",
                place(found.start())
            );
        }
    }
    assert!(timing > 0);
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn joining_definitions_in_a_spread_item_is_linear() {
    // Whether a spread item's other joins show its spread is worked out over its blocks once for
    // each time its joins are asked for, not once for each join (#423).
    let options = MarkdownOptions {
        tight_definitions: true,
        ..MarkdownOptions::default()
    };
    for (label, first) in [
        ("after a paragraph", "p"),
        ("after an HTML block", "- <pre>"),
    ] {
        assert_writes_linear(label, 1 << 10, &options, |count| {
            let definitions: String = (0..count)
                .map(|index| format!("\n  [d{index}]: /u{index}\n"))
                .collect();
            format!("- {first}\n{definitions}\n- q\n")
        });
    }
}

/// The calls in footnote definitions are counted once it is known whether the definitions around
/// them are rendered, each once, and each output is filled in once, so calls in copies and in
/// definitions nothing calls, which count for nothing, calls in deeply nested definitions and
/// output held back take linear time (#225).
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn counting_calls_in_footnote_definitions_is_linear() {
    assert_linear("calls in copies", 1 << 9, |count| {
        let source = "[^a]\n\n".to_owned() + &"[^a]: x [^a] [^b]\n\n".repeat(count) + "[^b]: b\n";
        timed(|| {
            black_box(to_html(&source));
        })
    });
    // The output after `a` is held back until `q` calls it, and filled in once.
    assert_linear("output held back", 1 << 9, |count| {
        let source =
            "[^a]: x [^b]\n\n".to_owned() + &"p [^b]\n\n".repeat(count) + "q [^a]\n\n[^b]: b\n";
        timed(|| {
            black_box(to_html(&source));
        })
    });
    // A chain of definitions that nothing calls, each calling the next, is rendered by none.
    assert_linear("definitions nothing calls", 1 << 9, |count| {
        let source = (0..count)
            .map(|index| format!("[^{}]: [^{}]\n\n", index, index + 1))
            .collect::<String>()
            + &format!("[^{}]: end\n", count);
        timed(|| {
            black_box(to_html(&source));
        })
    });
    assert_linear("calls in nested definitions", 1 << 8, |count| {
        // Each definition is in the one before, and the innermost calls every one.
        let source = "[^0]\n\n".to_owned()
            + &(0..count)
                .map(|index| format!("- [^{}]: ", index))
                .collect::<String>()
            + &(0..count)
                .map(|index| format!("[^{}] ", index))
                .collect::<String>();
        timed(|| {
            black_box(to_html(&source));
        })
    });
}

/// Normalizing removes many lists of an empty task item, each left after a paragraph in a tight
/// item of a list that comes after them, in linear time, and frees each.
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn removing_many_lists_of_an_empty_task_item_is_linear() {
    assert_linear("lists of an empty task item", 1 << 8, |count| {
        let source = (0..count)
            .map(|index| {
                if index % 2 == 0 {
                    "- [x] q\n\n"
                } else {
                    "* [x] q\n\n"
                }
            })
            .collect::<String>()
            + &"1. a\n".repeat(count);
        let document = parse(&source);
        // Edited and normalized in one session, whose `normalize` frees what it removes.
        edit(document, |mut editor| {
            let root = editor.root_id();
            let lists: Vec<NodeId> = editor
                .children(root)
                .filter(|&id| {
                    matches!(
                        editor.node(id).unwrap().kind(),
                        EventKind::Start(Tag::List { .. })
                    )
                })
                .collect();
            let (tasks, last) = (&lists[..count], lists[count]);
            let items: Vec<NodeId> = editor.children(last).collect();
            for (&list, &item) in tasks.iter().zip(&items) {
                let task = editor.view().children(list).next().unwrap();
                let paragraph = editor.view().children(task).next().unwrap();
                editor.detach(paragraph).unwrap();
                editor.detach(list).unwrap();
                editor.attach(item, list, None).unwrap();
            }
            let time = timed(|| {
                editor.normalize();
                black_box(&editor);
            });
            assert!(tasks.iter().all(|&list| editor.view().node(list).is_none()));
            time
        })
    });
}

/// Normalizing many items of two paragraphs in a tight list, which make it loose, takes linear
/// time.
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn normalizing_items_whose_blocks_change_is_linear() {
    assert_linear("items whose blocks change", 1 << 9, |count| {
        let source = "[x]: /0\n\n".to_owned()
            + &(0..count)
                .map(|index| format!("- a\n\n  [x]: /{index}\n\n  b\n"))
                .collect::<String>()
            + "\n***\n\n"
            + &"- c\n".repeat(count);
        let document = parse(&source);
        edit(document, |mut editor| {
            let tight = editor
                .children(editor.root_id())
                .filter(|&id| {
                    matches!(
                        editor.node(id).unwrap().kind(),
                        EventKind::Start(Tag::List { .. })
                    )
                })
                .last()
                .unwrap();
            let items: Vec<NodeId> = editor.children(tight).collect();
            for item in items {
                let paragraph = editor
                    .append_child(item, EventKind::Start(Tag::Paragraph))
                    .unwrap();
                editor
                    .append_child(paragraph, EventKind::Text(Text::Literal("d")))
                    .unwrap();
            }
            timed(|| {
                editor.normalize();
                black_box(&editor);
            })
        })
    });
}

/// Numbering the ordered lists after paragraphs in tight lists takes linear time, whether the list
/// around them stays tight or ends loose, which gives each its number back: many in one item, one in
/// each of many items, and nested in one another.
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn numbering_lists_after_paragraphs_is_linear() {
    let number = |label: &str, size: usize, source: &dyn Fn(usize) -> String| {
        assert_linear(label, size, |count| {
            let document = parse(&source(count));
            edit(document, |mut editor| {
                let ids = editor.descendants(editor.root_id()).collect::<Vec<_>>();
                for id in ids {
                    if let EventKind::Start(Tag::List { start, .. }) =
                        *editor.view().node(id).unwrap().kind()
                    {
                        let list = Tag::List { start, tight: true };
                        editor.set_kind(id, EventKind::Start(list)).unwrap();
                    }
                }
                timed(|| {
                    editor.normalize();
                    black_box(&editor);
                })
            })
        });
    };
    for end in ["", "- x\n\n  y\n"] {
        number("lists in one item", 1 << 9, &|count| {
            "- [a]: /u\n\n".to_owned() + &"  3. b\n\n  [a]: /u\n\n".repeat(count) + end
        });
        number("a list in each item", 1 << 9, &|count| {
            "- a\n\n  3. b\n\n".repeat(count) + end
        });
    }
    number("nested lists", 1 << 7, &|count| {
        (0..count)
            .map(|depth| format!("{}3. a\n\n", "   ".repeat(depth)))
            .collect()
    });
}

/// An edit at the bottom of a deep nest of last blocks touches nothing above it, as each item
/// records its own spread, so editing the bottom item again and again takes constant time each.
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn editing_the_bottom_of_a_nest_of_last_blocks_is_linear() {
    assert_linear("edits at the bottom of a nest", 1 << 9, |count| {
        let source = "- ".repeat(count) + "a\n\n  b\n";
        let document = parse(&source);
        edit(document, |mut editor| {
            let mut bottom = editor.root_id();
            while let Some(child) = editor.children(bottom).find(|&id| {
                matches!(
                    editor.node(id).unwrap().kind(),
                    EventKind::Start(Tag::List { .. } | Tag::Item { .. })
                )
            }) {
                bottom = child;
            }
            timed(|| {
                for _ in 0..count {
                    editor
                        .append_child(bottom, EventKind::Start(Tag::Paragraph))
                        .unwrap();
                }
                black_box(&editor);
            })
        })
    });
}

/// Normalizing joins adjacent inline code, which in a table cell gets a space where the join
/// puts a `|` after an odd number of backslashes (#494). Only the join point is judged, as each
/// part holds no such `|`, so a cell of alternating code `\` and `|`, or `\` and `\\|`, whose
/// backslashes before the `|` are counted too, normalizes in linear time, where judging each
/// joined value whole took time quadratic in the cell.
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn joining_code_in_a_table_cell_is_linear() {
    let code = |value: &'static str| EventKind::Code {
        value: Text::Literal(value),
        language: None,
    };
    for pipe in ["|", "\\\\|"] {
        assert_linear(
            ("alternating code joined in a cell", pipe),
            1 << 11,
            |count| {
                let document = parse("| h |\n| - |\n| x |\n");
                edit(document, |mut editor| {
                    let cell = editor
                        .descendants(editor.root_id())
                        .filter(|&id| {
                            matches!(
                                editor.node(id).unwrap().kind(),
                                EventKind::Start(Tag::TableCell)
                            )
                        })
                        .last()
                        .unwrap();
                    for index in 0..count {
                        let value = if index % 2 == 0 { "\\" } else { pipe };
                        editor.append_child(cell, code(value)).unwrap();
                    }
                    timed(|| editor.normalize())
                })
            },
        );
    }
}

// An ordered list of `count` items, each of a paragraph of `a`, as Markdown.
fn numbered(count: usize) -> String {
    (0..count)
        .map(|index| format!("{}. a\n", index % 7))
        .collect()
}

// The items of the first ordered list of `document`.
fn first_items<T: Tree>(tree: &T) -> Vec<NodeRef<'_, T::Marker, T::Text>> {
    let list = tree
        .root_node()
        .descendants()
        .find(|node| {
            matches!(
                node.kind(),
                EventKind::Start(Tag::List { start: Some(_), .. })
            )
        })
        .unwrap();
    list.children().collect()
}

// A document of one ordered list of `count` items, made as `how` names: parsed, built from the
// parser's events or from events without spans, appended, attached or copied, in an editing
// session, which `session` is given before a commit, so that the list is as made, which the
// commit would normalize.
fn numbered_list<R>(how: &str, count: usize, session: impl for<'id> FnOnce(Editor<'id>) -> R) -> R {
    let source = numbered(count);
    let options = ParseOptions::gfm();
    let item = EventKind::Start(Tag::Item {
        checked: None,
        spread: false,
    });
    let ordered = EventKind::Start(Tag::List {
        start: Some(3),
        tight: true,
    });
    let build = |spans: bool| {
        let mut builder = DocumentBuilder::with_options(options.clone());
        // Without spans, its values still read from the source.
        let mut events = EventParser::new(&source, &options).map(|event| {
            event.map(|mut event| {
                if !spans {
                    event.span = 0..0;
                }
                event
            })
        });
        while builder.consume(&mut events, usize::MAX).unwrap() == BuildProgress::Pending {}
        builder
    };
    match how {
        "parsed" => edit(parse(&source), session),
        // The builder's own session, whose edits are for the default options, as `edit` opens.
        "built" | "built without spans" => build(how == "built")
            .finish(
                source.clone(),
                base_markdown::MarkdownOptions::default(),
                session,
            )
            .unwrap(),
        "appended" | "attached" => edit(parse(""), |mut editor| {
            let root = editor.view().root().id();
            let list = editor.append_child(root, ordered.clone()).unwrap();
            for _ in 0..count {
                let item = editor.append_child(list, item.clone()).unwrap();
                if how == "attached" {
                    // Each new item goes first, so the one before it keeps the start explicitly.
                    let first = editor.view().children(list).next();
                    editor.attach(list, item, first).unwrap();
                }
            }
            session(editor)
        }),
        "copied" => {
            let other = parse(&source);
            let list = document_list(&other);
            edit(parse("x\n"), |mut editor| {
                let root = editor.view().root().id();
                editor
                    .insert_from(root, None, [list], &Default::default())
                    .unwrap();
                session(editor)
            })
        }
        // The appended list, committed, which normalizes it, and opened again. The commit is a
        // function, of one type, as a closure here would be a new type at each level of
        // `numbered_list`'s recursion.
        "committed" => {
            fn commit(editor: Editor<'_>) -> Document {
                editor.commit()
            }
            edit(numbered_list("appended", count, commit), session)
        }
        _ => unreachable!("{}", how),
    }
}

fn document_list<T: Tree>(tree: &T) -> NodeRef<'_, T::Marker, T::Text> {
    tree.root_node()
        .children()
        .find(|node| matches!(node.kind(), EventKind::Start(Tag::List { .. })))
        .unwrap()
}

/// Looking up the number of every item of a long ordered list takes time linear in the list,
/// however the list was made, as each lookup takes constant time.
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn looking_up_every_items_number_is_linear() {
    let ways = [
        "parsed",
        "built",
        "built without spans",
        "appended",
        "attached",
        "copied",
        "committed",
    ];
    for how in ways {
        assert_linear(how, 1 << 10, |count| {
            numbered_list(how, count, |editor| {
                let document = editor.view();
                let items: Vec<NodeId> = first_items(&document)
                    .into_iter()
                    .map(NodeRef::id)
                    .collect();
                assert_eq!(items.len(), count);
                timed(|| {
                    for _ in 0..8 {
                        for &item in &items {
                            black_box(document.syntax(item));
                        }
                    }
                })
            })
        });
    }
}

/// Numbering every item of a large built list takes time linear in it: appending each item, to a
/// new list or to a long parsed one, whose first numbered item grows the table of spellings once,
/// attaching each into the middle of a long list, copying them into its middle, replacing a
/// section with them, and finishing a list built without spans.
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn numbering_every_item_of_a_large_built_list_is_linear() {
    assert_linear("appended", 1 << 10, |count| {
        timed(|| {
            numbered_list("appended", count, |editor| drop(black_box(editor)));
        })
    });
    let item = EventKind::Start(Tag::Item {
        checked: None,
        spread: false,
    });
    assert_linear("appended to a parsed list", 1 << 10, |count| {
        let document = parse(&numbered(count));
        edit(document, |mut editor| {
            let list = document_list(&editor).id();
            timed(|| {
                for _ in 0..count {
                    editor.append_child(list, item.clone()).unwrap();
                }
            })
        })
    });
    assert_linear("attached into the middle", 1 << 10, |count| {
        let document = parse(&numbered(count));
        edit(document, |mut editor| {
            let list = document_list(&editor).id();
            let middle = editor.children(list).nth(count / 2);
            let root = editor.root_id();
            let bullets = EventKind::Start(Tag::List {
                start: None,
                tight: true,
            });
            let other = editor.append_child(root, bullets).unwrap();
            let moved: Vec<NodeId> = (0..count)
                .map(|_| editor.append_child(other, item.clone()).unwrap())
                .collect();
            timed(|| {
                for &id in &moved {
                    editor.attach(list, id, middle).unwrap();
                }
            })
        })
    });
    assert_linear("copied into the middle", 1 << 10, |count| {
        let other = parse(&numbered(count));
        let copies = first_items(&other);
        let document = parse(&numbered(count));
        edit(document, |mut editor| {
            let list = document_list(&editor).id();
            let middle = editor.children(list).nth(count / 2);
            timed(|| {
                black_box(
                    editor
                        .insert_from(list, middle, copies.iter().copied(), &Default::default())
                        .unwrap(),
                );
            })
        })
    });
    assert_linear("replaced a section", 1 << 10, |count| {
        let replacement = parse(&numbered(count));
        edit(parse("# a\n\nb\n"), |mut editor| {
            let root = editor.view().root().id();
            timed(|| {
                assert!(editor
                    .replace_heading_section(root, 0, &replacement, false, false)
                    .unwrap());
            })
        })
    });
    assert_linear("finished", 1 << 10, |count| {
        timed(|| {
            numbered_list("built without spans", count, |editor| {
                drop(black_box(editor))
            });
        })
    });
}

/// Switching a list of many items between bullet and ordered as many times takes time linear in
/// them, as each switch takes constant time: a list made ordered numbers none of its items, whose
/// number is then its start, and keeps the numbers its items were given.
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn switching_a_long_list_between_bullet_and_ordered_is_linear() {
    let kinds = [
        EventKind::Start(Tag::List {
            start: None,
            tight: true,
        }),
        EventKind::Start(Tag::List {
            start: Some(1),
            tight: true,
        }),
    ];
    for how in ["parsed bullets", "appended"] {
        assert_linear(how, 1 << 10, |count| {
            let time = |mut editor: Editor| {
                let list = document_list(&editor.view()).id();
                timed(|| {
                    for index in 0..count {
                        editor.set_kind(list, kinds[index % 2].clone()).unwrap();
                    }
                })
            };
            match how {
                "parsed bullets" => edit(parse(&"- a\n".repeat(count)), time),
                // Its items numbered as they were appended.
                _ => numbered_list("appended", count, time),
            }
        });
    }
}
