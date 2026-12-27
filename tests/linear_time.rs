// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

// Every operation takes time linear in its input (`design/linear-time.md`). These cover the entry
// points and adversarial shapes that the other scaling tests do not. A shape that is not linear
// yet is ignored with the issue that tracks it, and the change that fixes it un-ignores it. Where
// the work or the output can be counted, the counts are compared, which needs no clock.

mod support;

use support::session::{as_built, edit, Read};
use support::{normalized, unchanged_by_normalize};

use base_markdown::stream::{EventKind, Tag, Text};
use base_markdown::{
    normalize_markdown, normalize_markdown_with_options, render_events, to_html,
    to_html_with_options, to_markdown, to_markdown_with_options, AstBuilder, BuildProgress,
    CompileOptions, Document, Editor, EventHtmlRenderer, EventParser, HeadingOptions,
    IncrementalParser, IndentOptions, LineWrapping, LinkForm, MarkdownOptions, NodeId, NodeSyntax,
    Options, ParseOptions,
};
use std::hint::black_box;
use std::time::Duration;
use support::linear::{assert_against_control, assert_linear, timed};

fn parse(source: &str) -> Document {
    Document::parse(source.to_owned(), &ParseOptions::default()).unwrap()
}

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

/// The children of `id` whose kind `keep` accepts.
fn children(document: &impl Read, id: NodeId, keep: fn(&EventKind<'_>) -> bool) -> Vec<NodeId> {
    document
        .children(id)
        .filter(|&child| keep(&document.node(child).unwrap().kind))
        .collect()
}

fn paragraph(kind: &EventKind<'_>) -> bool {
    matches!(kind, EventKind::Start(Tag::Paragraph { .. }))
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
                let mut builder = AstBuilder::with_options(options.clone());
                let mut events = EventParser::new(&source, &options);
                while builder.consume(&mut events, budget).unwrap() == BuildProgress::Pending {}
                black_box(builder.finish(source.as_str()).unwrap());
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
        let nodes = document.descendants(document.root()).count();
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
        let mut editor = edit(parse(""));
        let root = editor.view().root();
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
        let document = editor.commit();
        assert!(unchanged_by_normalize(&document));
        (
            document.descendants(document.root()).count(),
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
    // A table built, or deserialized, with a head row of `count` cells, which defines its
    // columns, and `count` rows of no cells: the renderer gives a row an empty cell for each
    // column it lacks only until the rows before it lack more than the parser lets a table's rows
    // lack, so the HTML, through a document and through `render_events`, grows as the table does,
    // where padding every row gave `count` squared cells. The bytes are counted, so this needs no
    // clock.
    let sizes = |count: usize| {
        let mut editor = edit(parse(""));
        let root = editor.view().root();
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
    // Headings whose anchors collide with numbered ones.
    assert_linear("anchors", 1 << 8, |count| {
        let source: String = (2..count + 2)
            .map(|index| format!("# a-{index}\n"))
            .chain((0..count).map(|_| String::from("# a\n")))
            .collect();
        let document = parse(&source);
        timed(|| {
            black_box(to_html(&source));
            black_box(document.resolve().headings(&HeadingOptions::default()));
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

// The renderer's own test, `rendering_many_footnotes_compares_keys_logarithmically`, counts the
// comparisons that its lookups of footnote calls make.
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

// The shapes of `late_block`.
const LATE_BLOCKS: [&str; 7] = [
    "parsed",
    "paragraph",
    "loose list",
    "quote of HTML",
    "item of HTML",
    "early edited",
    "early moved",
];

// A block of shape `name` in a document of `paragraphs` paragraphs before it: its last paragraph
// as parsed; a paragraph of attention, a loose list, and a block quote and an item that hold an
// HTML block, built at the end of the arena, as an edit adds them; the first paragraph, with
// attention added at the end of the arena; and a paragraph built there that holds a node of the
// first, moved. Each is built in a session, whose commit normalizes it, which adds the separators
// that the blocks lack at the end of the arena too, and keeps the blocks where they are in it.
fn late_block(name: &str, paragraphs: usize) -> (Document, NodeId) {
    fn add(editor: &mut Editor, parent: NodeId, kind: EventKind<'static>) -> NodeId {
        editor.append_child(parent, kind).unwrap()
    }
    // A paragraph of `a *b* c` at the end of `parent`.
    fn attention(editor: &mut Editor, parent: NodeId) -> NodeId {
        let paragraph = add(editor, parent, EventKind::Start(Tag::Paragraph));
        add(editor, paragraph, EventKind::Text(Text::Literal("a ")));
        let emphasis = add(editor, paragraph, EventKind::Start(Tag::Emphasis));
        add(editor, emphasis, EventKind::Text(Text::Literal("b")));
        add(editor, paragraph, EventKind::Text(Text::Literal(" c")));
        paragraph
    }
    let html = |value: &'static str| EventKind::Html {
        value: Text::Literal(value),
        block: true,
    };
    let filler = "x *y*\n\n".repeat(paragraphs);
    if name == "parsed" {
        let document = parse(&(filler + "a *b* c\n"));
        let last = *children(&document, document.root(), paragraph)
            .last()
            .unwrap();
        return (document, last);
    }
    let mut editor = edit(parse(&filler));
    let root = editor.view().root();
    let block = match name {
        "paragraph" => attention(&mut editor, root),
        "loose list" => {
            let list = EventKind::Start(Tag::List {
                start: None,
                tight: false,
            });
            let list = add(&mut editor, root, list);
            for _ in 0..2 {
                let item = EventKind::Start(Tag::Item {
                    checked: None,
                    spread: true,
                });
                let item = add(&mut editor, list, item);
                attention(&mut editor, item);
                attention(&mut editor, item);
            }
            list
        }
        "quote of HTML" => {
            let quote = add(&mut editor, root, EventKind::Start(Tag::BlockQuote));
            add(&mut editor, quote, html("<div>\nx"));
            attention(&mut editor, quote);
            quote
        }
        "item of HTML" => {
            let list = EventKind::Start(Tag::List {
                start: Some(1),
                tight: true,
            });
            let list = add(&mut editor, root, list);
            let item = EventKind::Start(Tag::Item {
                checked: None,
                spread: false,
            });
            let item = add(&mut editor, list, item);
            attention(&mut editor, item);
            add(&mut editor, item, html("<!-- c -->"));
            list
        }
        "early edited" => {
            // Strong, which the commit keeps beside the emphasis before it, where emphasis would
            // merge into it, and its text into the emphasis's, leaving no node of the edit.
            let first = editor.view().children(root).next().unwrap();
            let strong = add(&mut editor, first, EventKind::Start(Tag::Strong));
            add(&mut editor, strong, EventKind::Text(Text::Literal("z")));
            first
        }
        "early moved" => {
            let first = editor.view().children(root).next().unwrap();
            let early = editor.view().children(first).last().unwrap();
            let late = attention(&mut editor, root);
            editor.attach(late, early, None).unwrap();
            late
        }
        _ => unreachable!("a shape of the test"),
    };
    (editor.commit(), block)
}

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
fn arena_index(id: NodeId) -> usize {
    let debug = format!("{id:?}");
    let digits = debug.trim_start_matches("NodeId(").trim_end_matches(')');
    digits.parse::<usize>().unwrap() - 1
}

/// `document`, stored with each node of the subtree at arena index `root` (0 for the whole
/// document) at an index that `clustered` holds for a table of as many nodes, in walk order, with
/// tombstones between them, and the others after them, as a stored document may place them.
#[cfg(feature = "serde")]
fn stored_clustered(document: &Document, root: usize) -> Document {
    use serde_json::Value;
    let mut json = serde_json::to_value(document).unwrap();
    let nodes = json["nodes"].as_array().unwrap().clone();
    // A node's links count from 1, as `NodeId`'s serialized form does.
    let parents: Vec<Option<usize>> = nodes
        .iter()
        .map(|node| node["parent"].as_u64().map(|id| id as usize - 1))
        .collect();
    // Each node under `root`, but the document's root, which stays first.
    let chosen: Vec<bool> = (0..nodes.len())
        .map(|node| {
            let mut index = node;
            loop {
                if index == root {
                    break node != 0;
                }
                match parents[index] {
                    Some(parent) => index = parent,
                    None => break false,
                }
            }
        })
        .collect();
    let slots = clustered_slots(chosen.iter().filter(|&&chosen| chosen).count());
    let mut place = vec![0; nodes.len()];
    let mut next = 1;
    for index in (1..nodes.len()).filter(|&index| chosen[index]) {
        while !clustered(next, slots) {
            next += 1;
        }
        place[index] = next;
        next += 1;
    }
    for index in (1..nodes.len()).filter(|&index| !chosen[index]) {
        place[index] = next;
        next += 1;
    }
    let mut slots = vec![Value::Null; next];
    for (index, mut node) in nodes.into_iter().enumerate() {
        for link in ["parent", "first_child", "next_sibling"] {
            if let Some(id) = node[link].as_u64() {
                node[link] = Value::from(place[id as usize - 1] + 1);
            }
        }
        slots[place[index]] = node;
    }
    json["nodes"] = Value::Array(slots);
    serde_json::from_value(json).unwrap()
}

/// Writing a stored document takes time linear in it wherever its arena places its nodes, among
/// tombstones: whole, with the nodes of its tree at indices that once made one cluster of the
/// writer's table (`clustered`), and one block of it, a block quote whose nodes are so placed.
#[cfg(feature = "serde")]
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn writing_a_stored_document_is_linear_wherever_its_nodes_are() {
    let quote = |paragraphs: usize| parse(&"> a\n>\n".repeat(paragraphs));
    assert_linear("a stored document, whole", 1 << 10, |paragraphs| {
        let document = stored_clustered(&quote(paragraphs), 0);
        timed(|| {
            black_box(to_markdown(&document).unwrap());
        })
    });
    assert_linear("a stored document's block", 1 << 10, |paragraphs| {
        let document = stored_clustered(&quote(paragraphs), 1);
        let block = document.children(document.root()).next().unwrap();
        let resolution = document.resolve();
        timed(|| {
            let options = MarkdownOptions::default();
            black_box(base_markdown::to_markdown_node(&resolution, block, &options).unwrap());
        })
    });
}

/// Normalizing a stored document takes time linear in it wherever its arena places its nodes,
/// among tombstones: a list whose nodes are at indices that once made one cluster of the table
/// that the judge of its spacing numbered them in (`clustered`).
#[cfg(feature = "serde")]
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn normalizing_a_stored_document_is_linear_wherever_its_nodes_are() {
    assert_linear("a stored list, normalized", 1 << 10, |items| {
        let document = stored_clustered(&parse(&"- a\n\n  b\n".repeat(items)), 0);
        timed(|| {
            let mut editor = document.edit(MarkdownOptions::default());
            editor.normalize();
            black_box(editor.commit());
        })
    });
}

/// Writing a document takes time linear in it wherever the edits that made it placed its nodes:
/// a session that adds paragraphs and keeps those at indices that once made one cluster of the
/// writer's table (`clustered`), detaching the others, which its commit frees, so that the
/// document's tree is its kept paragraphs among tombstones.
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn writing_an_edited_document_is_linear_wherever_its_nodes_are() {
    assert_linear("kept paragraphs, written", 1 << 10, |kept| {
        // The tree holds the root, the paragraph and text of `x`, each kept paragraph and its
        // text, and a separator between paragraphs, which is fewer than 4 times `kept`, and more
        // than twice, so that its table has `8 * kept` slots.
        let slots = clustered_slots(4 * kept);
        let document = parse("x\n");
        let root = document.root();
        let mut editor = document.edit(MarkdownOptions::default());
        let mut count = 0;
        while count < kept {
            let paragraph = editor
                .append_child(root, EventKind::Start(Tag::Paragraph))
                .unwrap();
            editor
                .append_child(paragraph, EventKind::Text(Text::Literal("y")))
                .unwrap();
            if clustered(arena_index(paragraph), slots) {
                count += 1;
            } else {
                editor.detach(paragraph).unwrap();
            }
        }
        let document = editor.commit();
        assert_eq!(document.children(root).count(), 2 * kept + 1);
        timed(|| {
            black_box(to_markdown(&document).unwrap());
        })
    });
}

/// Writing one block takes time linear in the block, not in the arena around it: the writer keeps
/// what it works out by node by an index of its own for each node it writes. Each block of
/// `late_block`, written a hundred times, takes as long after many paragraphs as after one. The
/// room the write keeps, which a loose list clears too fast for this to catch, is counted by a
/// test of the library's (`markdown::local`).
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn writing_a_late_block_is_linear_in_the_block() {
    let options = MarkdownOptions::default();
    for name in LATE_BLOCKS {
        let write = |paragraphs: usize| {
            let (document, block) = late_block(name, paragraphs);
            let resolution = document.resolve();
            timed(|| {
                for _ in 0..100 {
                    black_box(
                        base_markdown::to_markdown_node(&resolution, block, &options).unwrap(),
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
        let nodes: Vec<NodeId> = document
            .descendants(document.root())
            .filter(|&id| match document.node(id).unwrap().kind {
                EventKind::Start(Tag::List { .. }) => lists,
                EventKind::Start(Tag::Item { .. }) => !lists,
                _ => false,
            })
            .collect();
        timed(|| {
            for &id in &nodes {
                black_box(base_markdown::to_markdown_node(&resolution, id, &options).unwrap());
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
        let list = document.children(document.root()).next().unwrap();
        let items: Vec<NodeId> = document.children(list).collect();
        timed(|| {
            for &id in &items {
                black_box(base_markdown::to_markdown_node(&resolution, id, &options).unwrap());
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
        let list = document.children(document.root()).next().unwrap();
        let items: Vec<NodeId> = document.children(list).collect();
        let mut editor = edit(document);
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
        let nodes: Vec<NodeId> = document.descendants(document.root()).collect();
        let options = CompileOptions::default();
        let markdown = MarkdownOptions::default();
        timed(|| {
            let resolution = document.resolve();
            for &id in &nodes {
                black_box(resolution.subtree_events(id).count());
                black_box(resolution.text_content(id));
                black_box(resolution.destination(id));
                black_box(document.syntax(id));
                let mut html = String::new();
                black_box(resolution.render_node(id, &options, &mut html).is_ok());
                black_box(base_markdown::to_markdown_node(&resolution, id, &markdown).is_ok());
            }
        })
    });
    assert_linear("edits", 1 << 7, |count| {
        let document = parse(&source(count));
        let nodes: Vec<NodeId> = document.descendants(document.root()).collect();
        let mut editor = edit(document);
        timed(|| {
            for &id in &nodes {
                match editor.view().node(id).unwrap().kind {
                    EventKind::Start(Tag::Heading(_)) => editor
                        .set_kind(id, EventKind::Start(Tag::Heading(2)))
                        .unwrap(),
                    EventKind::Text(ref text) => {
                        let value = format!("{}x", text.resolve(editor.view().source()).unwrap());
                        editor.set_text(id, value).unwrap()
                    }
                    _ => {}
                }
            }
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
        let root = document.root();
        let mut editor = edit(document);
        timed(|| {
            editor.set_parse_options(ParseOptions::gfm()).unwrap();
            black_box(editor.view().resolve().headings(&HeadingOptions::default()));
            black_box(editor.view().events().count());
            black_box(editor.extract_children(root).unwrap());
        })
    });
    #[cfg(feature = "serde")]
    assert_linear("deserialize", 1 << 5, |count| {
        let json = serde_json::to_string(&parse(&source(count))).unwrap();
        timed(|| {
            black_box(serde_json::from_str::<Document>(&json).unwrap());
        })
    });
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn per_call_lookups_sections_and_syntax_are_linear() {
    assert_linear("per call", 1 << 7, |count| {
        let document = parse(&mixed(count));
        let root = document.root();
        let headings = children(&document, root, |kind| {
            matches!(kind, EventKind::Start(Tag::Heading(_)))
        });
        let links: Vec<NodeId> = document
            .descendants(root)
            .filter(|&id| {
                matches!(&document.node(id).unwrap().kind, EventKind::Start(Tag::Link(target))
                    if target.reference().is_none())
            })
            .collect();
        let mut editor = edit(document);
        timed(|| {
            let resolution = editor.view().resolve();
            for index in 0..count {
                black_box(resolution.definition(&format!("A{index}")));
                black_box(resolution.footnote_definition(&format!("F{index}")));
            }
            for &heading in &headings {
                black_box(editor.view().heading_section_last(heading, true));
                black_box(editor.view().heading_section_last(heading, false));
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
    });
}

/// Giving every node of a built document an explicit spelling, taking each link's back, which
/// writes its entry in place, and writing and serializing the document, take time linear in it,
/// as each spelling is looked up by the node's index.
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn writing_a_built_document_spelled_explicitly_throughout_is_linear() {
    assert_linear("spelled", 1 << 6, |count| {
        let source = mixed(count);
        let options = ParseOptions::default();
        let mut builder = AstBuilder::with_options(options.clone());
        let mut events = EventParser::new(&source, &options);
        while builder.consume(&mut events, usize::MAX).unwrap() == BuildProgress::Pending {}
        let document = builder.finish(source.as_str()).unwrap();
        let ids: Vec<NodeId> = document.descendants(document.root()).collect();
        let mut editor = document.edit(MarkdownOptions::default());
        let spell = timed(|| {
            let mut links = Vec::new();
            for &id in &ids {
                let syntax = match editor.view().node(id).unwrap().kind {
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
            // Reading it back checks the table, an entry for every node but the items.
            #[cfg(feature = "serde")]
            {
                let json = serde_json::to_string(&document).unwrap();
                black_box(serde_json::from_str::<base_markdown::Document>(&json).unwrap());
            }
        });
        spell + write
    });
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn replacing_sections_without_footnotes_is_linear() {
    // Each replacement of the first section takes time in what it replaces and copies, so `count`
    // of them, into a document of `count` sections, take time linear in `count`.
    let replacement = parse("# r\n\nc *d*\n");
    assert_linear("replace", 1 << 7, |count| {
        let mut editor = edit(parse(&"# a\n\nb\n\n".repeat(count)));
        let root = editor.view().root();
        timed(|| {
            for _ in 0..count {
                editor
                    .replace_heading_section(root, 0, &replacement, true, false)
                    .unwrap();
            }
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

/// A backslash that ends the output before an escape or character reference is escaped after
/// a look back over the backslashes that end it, which text written for what follows it has
/// already escaped but for an unwrapped soft break that ends an inline document (#347), and a
/// document not normalized, whose text is split at escapes and character references.
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn escaping_a_backslash_before_an_escape_is_linear() {
    let unwrap = MarkdownOptions {
        line_wrapping: LineWrapping::Unwrap,
        ..MarkdownOptions::default()
    };
    assert_linear(
        "backslashes before an unwrapped soft break",
        1 << 9,
        |count| {
            let mut editor = edit(parse(""));
            let root = editor.view().root();
            editor
                .append_child(
                    root,
                    EventKind::Text(base_markdown::stream::Text::Value(
                        "\\".repeat(count).into(),
                    )),
                )
                .unwrap();
            editor
                .append_child(
                    root,
                    EventKind::SoftBreak(base_markdown::stream::Text::Literal("\n")),
                )
                .unwrap();
            // As built: the commit would remove the soft break that ends the inline document.
            let document = as_built(editor.view());
            timed(|| {
                black_box(to_markdown_with_options(&document, &unwrap).unwrap());
            })
        },
    );
    assert_linear("escapes after backslashes", 1 << 9, |count| {
        let document = parse(&"\\\\&amp;#x".repeat(count));
        timed(|| {
            black_box(to_markdown(&document).unwrap());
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
                    &document,
                    document.root(),
                    &options,
                ));
            });
            assert_eq!(planned, Some(Ok(true)), "{label}");
            time
        });
    }
}

/// A run of siblings that write nothing, which only an edit leaves, is passed over once for the
/// run as each child before it looks for the sibling written after it, not once for each child
/// (#473): empty text in a paragraph, with and without attention to plan, in emphasis, a heading,
/// link text and a table cell, and separators after a list that an HTML block follows, which
/// each of its items looks past.
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn writing_runs_of_siblings_that_write_nothing_is_linear() {
    let text = |value: &'static str| EventKind::Text(Text::Literal(value));
    let empty = || text("");
    // The container of the run in a document of `count` nodes that write nothing.
    type Container = fn(&mut Editor) -> NodeId;
    let shapes: [(&str, Container); 6] = [
        ("paragraph", |editor| {
            let root = editor.view().root();
            editor
                .append_child(root, EventKind::Start(Tag::Paragraph))
                .unwrap()
        }),
        ("paragraph with attention", |editor| {
            let root = editor.view().root();
            let paragraph = editor
                .append_child(root, EventKind::Start(Tag::Paragraph))
                .unwrap();
            let emphasis = editor
                .append_child(paragraph, EventKind::Start(Tag::Emphasis))
                .unwrap();
            editor
                .append_child(emphasis, EventKind::Text(Text::Literal("a")))
                .unwrap();
            paragraph
        }),
        ("emphasis", |editor| {
            let root = editor.view().root();
            let paragraph = editor
                .append_child(root, EventKind::Start(Tag::Paragraph))
                .unwrap();
            editor
                .append_child(paragraph, EventKind::Start(Tag::Emphasis))
                .unwrap()
        }),
        ("heading", |editor| {
            let root = editor.view().root();
            editor
                .append_child(root, EventKind::Start(Tag::Heading(2)))
                .unwrap()
        }),
        ("link text", |editor| {
            let root = editor.view().root();
            let paragraph = editor
                .append_child(root, EventKind::Start(Tag::Paragraph))
                .unwrap();
            editor
                .append_child(
                    paragraph,
                    EventKind::Start(Tag::Link(base_markdown::stream::Target::Resource {
                        destination: Text::Literal("/u"),
                        title: None,
                    })),
                )
                .unwrap()
        }),
        ("table cell", |editor| {
            let root = editor.view().root();
            let table = editor
                .append_child(
                    root,
                    EventKind::Start(Tag::Table {
                        alignments: Vec::new().into(),
                    }),
                )
                .unwrap();
            let head = editor
                .append_child(table, EventKind::Start(Tag::TableHead))
                .unwrap();
            let row = editor
                .append_child(head, EventKind::Start(Tag::TableRow))
                .unwrap();
            editor
                .append_child(row, EventKind::Start(Tag::TableCell))
                .unwrap()
        }),
    ];
    for (label, container) in shapes {
        assert_linear(label, 1 << 9, |count| {
            let document = Document::parse(String::new(), &ParseOptions::gfm()).unwrap();
            let mut editor = edit(document);
            let parent = container(&mut editor);
            editor.append_child(parent, text("*a")).unwrap();
            for _ in 0..count {
                editor.append_child(parent, empty()).unwrap();
            }
            editor.append_child(parent, text("b*")).unwrap();
            // As built: the commit would remove the empty text.
            let document = as_built(editor.view());
            timed(|| {
                black_box(to_markdown(&document).ok());
            })
        });
    }
    assert_linear("separators after a list", 1 << 9, |count| {
        let document = Document::parse(String::new(), &ParseOptions::default()).unwrap();
        let root = document.root();
        let mut editor = edit(document);
        let list = editor
            .append_child(
                root,
                EventKind::Start(Tag::List {
                    start: None,
                    tight: true,
                }),
            )
            .unwrap();
        for _ in 0..count {
            let item = editor
                .append_child(
                    list,
                    EventKind::Start(Tag::Item {
                        checked: None,
                        spread: false,
                    }),
                )
                .unwrap();
            let paragraph = editor
                .append_child(item, EventKind::Start(Tag::Paragraph))
                .unwrap();
            editor.append_child(paragraph, text("a")).unwrap();
        }
        for _ in 0..count {
            editor
                .append_child(
                    root,
                    EventKind::Separator {
                        value: Text::Literal("\n"),
                        conditional: false,
                    },
                )
                .unwrap();
        }
        editor
            .append_child(
                root,
                EventKind::Html {
                    value: Text::Literal("<div>"),
                    block: true,
                },
            )
            .unwrap();
        // As built: the commit would keep one separator of the run.
        let document = as_built(editor.view());
        timed(|| {
            black_box(to_markdown(&document).ok());
        })
    });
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
    let table = source.node(source.root()).unwrap().first_child().unwrap();
    for loosen in [false, true] {
        assert_linear(("nest of lists", loosen), 1 << 8, |depth| {
            let document = parse(&("- ".repeat(depth) + "a\n"));
            let nodes: Vec<_> = document.descendants(document.root()).collect();
            // Edited in a session, whose tree the timed part normalizes.
            let mut editor = edit(document);
            for id in nodes {
                match editor.view().node(id).unwrap().kind {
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
                        let item = editor.view().node(id).unwrap().parent().unwrap();
                        let options = base_markdown::InsertOptions::default();
                        editor
                            .insert_from(item, None, &source, [table], &options)
                            .unwrap();
                        editor.detach(id).unwrap();
                    }
                    _ => {}
                }
            }
            timed(|| {
                editor.normalize();
                black_box(&editor);
            })
        });
    }
}

/// A table at the bottom of a chain of `depth` containers, its chain passed up through each: in
/// `Flip`, lists that alternate tight and loose, of one item each, every fourth with a paragraph
/// before the next list, and a separator after the table; in `Mixed`, block quotes, items of loose
/// ordered lists and footnote definitions in turn. Built in a session, which is left open, so
/// that its tree is normalized only when the caller normalizes it.
fn table_chain(depth: usize, mixed: bool) -> Editor {
    let document = Document::parse(String::from("x\n"), &ParseOptions::gfm()).unwrap();
    let mut at = document.root();
    let mut editor = edit(document);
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
            editor.view().node(at).unwrap().kind,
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
    editor
}

fn append_paragraph(editor: &mut Editor, at: NodeId) {
    let paragraph = editor
        .append_child(at, EventKind::Start(Tag::Paragraph))
        .unwrap();
    let text = EventKind::Text(Text::Literal("a"));
    editor.append_child(paragraph, text).unwrap();
}

fn append_table(editor: &mut Editor, at: NodeId) {
    let source = Document::parse(String::from("| t |\n| - |\n"), &ParseOptions::gfm()).unwrap();
    let tables: Vec<_> = source.children(source.root()).collect();
    let last = editor.view().children(at).last();
    let options = base_markdown::InsertOptions::default();
    editor
        .insert_from(at, last, &source, tables, &options)
        .unwrap();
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
            let mut editor = table_chain(depth, mixed);
            timed(|| {
                black_box(&mut editor).normalize();
            })
        });
    }
    assert_linear("wide list", 1 << 8, |width| {
        let document = Document::parse(String::from("x\n"), &ParseOptions::gfm()).unwrap();
        let root = document.root();
        let mut editor = edit(document);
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
            let root = document.root();
            let paragraphs = children(&document, root, paragraph);
            let links: Vec<_> = paragraphs
                .iter()
                .map(|&id| document.children(id).next().unwrap())
                .collect();
            let definition = document.children(root).last().unwrap();
            let kind = document.node(definition).unwrap().kind.clone();
            timed(|| {
                let mut editor = document.edit(MarkdownOptions::default());
                for (&paragraph, &link) in paragraphs.iter().zip(&links) {
                    if batch {
                        editor.set_kind(definition, kind.clone()).unwrap();
                    } else {
                        let text = EventKind::Text(Text::Literal("c"));
                        editor.append_child(paragraph, text).unwrap();
                        black_box(editor.resolution().destination(link));
                    }
                }
                for &link in &links {
                    black_box(editor.resolution().destination(link));
                }
            })
        });
    }
}

/// Emphasis on a range takes time linear in its block: in a session whose bindings are built,
/// emphasizing a range of one block of a large document takes time independent of the other
/// blocks, a loop of it over every block of a document takes time linear in the document, and so
/// does a batch of edits that mark the bindings to be rebuilt followed by a batch of emphasis,
/// which rebuilds them once. A block of attention nested `count` deep, each level holding some of
/// the range, is entered once at each level, though the writer refuses so deep a nest.
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn emphasizing_ranges_is_linear() {
    assert_linear("one block", 1 << 6, |count| {
        let source = "a [b](/u) `c` *d* e ".repeat(count) + "\n";
        let document = parse(&source);
        let block = document.children(document.root()).next().unwrap();
        timed(|| {
            let mut editor = document.edit(MarkdownOptions::default());
            editor.emphasize(block, 1..9 * count).unwrap();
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
        let block = document.children(document.root()).next().unwrap();
        // From `z` to the end of the block.
        let (z, end) = (2 * count, 4 * count + 1);
        timed(|| {
            let mut editor = document.edit(MarkdownOptions::default());
            black_box(editor.strike(block, z..end).is_ok());
        })
    });
    // Emphasizing the first paragraph, of one character, a hundred times, in a document of
    // `count` paragraphs more, against the same in a document of one: the operation and the write
    // of its block take room for the nodes they add, not for the arena before them.
    let emphasize = |paragraphs: usize| {
        let source = String::from("x\n\n") + &"[a] b c\n\n".repeat(paragraphs) + "[a]: /u\n";
        let document = parse(&source);
        let block = document.children(document.root()).next().unwrap();
        let mut editor = document.edit(MarkdownOptions::default());
        black_box(editor.resolution());
        timed(|| {
            for _ in 0..100 {
                editor.emphasize(block, 0..1).unwrap();
            }
        })
    };
    assert_against_control("one block of many", 1 << 11, emphasize, |_| emphasize(1));
    let source = |count: usize| "[a] b c\n\n".repeat(count) + "[a]: /u\n";
    for batch in [false, true] {
        assert_linear(("every block", batch), 1 << 8, |count| {
            let document = parse(&source(count));
            let root = document.root();
            let paragraphs = children(&document, root, paragraph);
            let definition = document.children(root).last().unwrap();
            let kind = document.node(definition).unwrap().kind.clone();
            timed(|| {
                let mut editor = document.edit(MarkdownOptions::default());
                if batch {
                    for _ in &paragraphs {
                        editor.set_kind(definition, kind.clone()).unwrap();
                    }
                }
                for &paragraph in &paragraphs {
                    editor.emphasize(paragraph, 2..5).unwrap();
                }
            })
        });
    }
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
            let blocks: Vec<_> = document
                .descendants(document.root())
                .filter(|&id| {
                    matches!(
                        document.node(id).unwrap().kind,
                        EventKind::Start(Tag::Paragraph | Tag::Heading(_))
                    )
                })
                .collect();
            let mut editor = document.edit(MarkdownOptions::default());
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
            let ids = document.descendants(document.root()).collect::<Vec<_>>();
            let mut editor = edit(document);
            for id in ids {
                if let EventKind::Start(Tag::List { start, tight }) =
                    editor.view().node(id).unwrap().kind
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
        let list = document.children(document.root()).next().unwrap();
        let mut editor = edit(document);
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
    });
}

/// Add a paragraph of `texts` texts to the root and detach it, which the commit frees.
fn detach_a_paragraph(editor: &mut Editor, texts: usize) {
    let root = editor.view().root();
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
        let paragraph = document.children(document.root()).next().unwrap();
        timed(|| {
            for _ in 0..cycles {
                let mut editor = document.edit(MarkdownOptions::default());
                editor.emphasize(paragraph, 0..1).unwrap();
                document = editor.commit();
                let mut editor = document.edit(MarkdownOptions::default());
                editor.unemphasize(paragraph, 0..1).unwrap();
                document = editor.commit();
                assert_eq!(document.children(paragraph).count(), 1);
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
                    let mut editor = document.edit(MarkdownOptions::default());
                    detach_a_paragraph(&mut editor, 16);
                    assert!(editor.resolution().definition("a").is_some());
                    assert!(editor.view().resolve().definition("a").is_some());
                    editor.set_parse_options(ParseOptions::default()).unwrap();
                    document = editor.commit();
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

/// A session over 64 paragraphs of `x` and a definition, with the first paragraph, which
/// `attend_and` emphasizes and unemphasizes in turn.
fn attention_session() -> (Editor, NodeId) {
    let document = parse(&("x\n\n".repeat(64) + "[a]: /u\n"));
    let paragraph = document.children(document.root()).next().unwrap();
    (edit(document), paragraph)
}

/// `count` operations of attention on `paragraph` in one session, emphasis and then none in turn,
/// so that the document's tree keeps its size, each followed by `read`.
fn attend_and(count: usize, read: impl Fn(&mut Editor)) -> Duration {
    let (mut editor, paragraph) = attention_session();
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
/// in the radix trie that the writer numbers its nodes in, which no index slows. A session before
/// detaches the other paragraphs and commits, freeing them, so that the read walks little but the
/// chosen trees.
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn reading_bindings_after_detaching_chosen_paragraphs_is_linear() {
    assert_linear(
        "bindings after detaching chosen paragraphs",
        1 << 10,
        |count| {
            let document = parse(&("x\n\n".repeat(48 * count) + "[a]: /u\n"));
            let paragraphs: Vec<NodeId> = document
                .children(document.root())
                .filter(|&id| {
                    matches!(
                        document.node(id).unwrap().kind,
                        EventKind::Start(Tag::Paragraph)
                    )
                })
                .collect();
            let (chosen, others): (Vec<NodeId>, Vec<NodeId>) =
                paragraphs.into_iter().partition(|&id| {
                    clustered(
                        arena_index(document.children(id).next().unwrap()),
                        4 * count,
                    )
                });
            assert!(chosen.len() >= count);
            let (chosen, extra) = chosen.split_at(count);
            let mut editor = edit(document);
            for &paragraph in others.iter().chain(extra) {
                editor.detach(paragraph).unwrap();
            }
            let mut editor = edit(editor.commit());
            for &paragraph in chosen {
                editor.detach(paragraph).unwrap();
            }
            timed(|| {
                black_box(editor.resolution().definition("a"));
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
            let root = document.root();
            let blocks: Vec<NodeId> = document
                .children(root)
                .filter(|&id| matches!(document.node(id).unwrap().kind, EventKind::Start(_)))
                .collect();
            let (first, moved, kept, refused) = (blocks[0], blocks[1], blocks[2], blocks[3]);
            let mut editor = document.edit(MarkdownOptions::default());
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
        });
    }
}

/// Sessions over a deserialized document take time linear in their number, though the arena it
/// was stored with holds the garbage of as many sessions before, and each commit adds more, as a
/// stored document is exactly its tree, so its sessions' bindings cost that tree and what they
/// detach, never the arena: emphasis and then none, each in a session of its own, whose bindings
/// are read.
#[cfg(feature = "serde")]
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn reading_bindings_of_a_deserialized_document_again_and_again_is_linear() {
    assert_linear("sessions over a deserialized document", 1 << 10, |cycles| {
        let mut document = parse("a b\n\n[a]\n\n[a]: /u\n");
        let paragraph = document.children(document.root()).next().unwrap();
        for _ in 0..cycles {
            let mut editor = document.edit(MarkdownOptions::default());
            detach_a_paragraph(&mut editor, 4);
            document = editor.commit();
        }
        let json = serde_json::to_string(&document).unwrap();
        timed(|| {
            let mut document: Document = serde_json::from_str(&json).unwrap();
            for _ in 0..cycles {
                let mut editor = document.edit(MarkdownOptions::default());
                editor.emphasize(paragraph, 0..1).unwrap();
                assert!(editor.resolution().definition("a").is_some());
                document = editor.commit();
                let mut editor = document.edit(MarkdownOptions::default());
                editor.unemphasize(paragraph, 0..1).unwrap();
                document = editor.commit();
            }
            assert_eq!(document.children(paragraph).count(), 1);
        })
    });
}

/// Edit and commit cycles that leave the tree as it was take time linear in the number of cycles,
/// though each session leaves its garbage in the arena, as a commit frees what its session left
/// detached and normalizes the document's tree, never walking the arena (`design/spelling.md`,
/// *Time*): #640's cycle of emphasis ending in whitespace, then that text emptied, each in a
/// session of its own; and an item that ends in an HTML block added to a list and its first
/// detached, which the commit frees, so the live nodes stay as many as the tree's, and the same,
/// writing the document after each commit, as the writer indexes the nodes of a document whose
/// arena is mostly freed by its tree, not by their places in the arena; and #640's cycle in one
/// session, normalized through the editor at each step, as a loop of edits and `format` is.
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn editing_and_committing_again_and_again_is_linear() {
    // The live nodes, counted over the whole arena, so once a run.
    let live = |document: &Document| document.slots().flatten().count();
    assert_linear("emphasis ending in whitespace", 1 << 10, |cycles| {
        let mut document = parse("*a*\n");
        let paragraph = document.children(document.root()).next().unwrap();
        timed(|| {
            for _ in 0..cycles {
                let mut editor = document.edit(MarkdownOptions::default());
                let emphasis = editor.view().children(paragraph).next().unwrap();
                let text = editor.view().children(emphasis).next().unwrap();
                editor.set_text(text, "a ").unwrap();
                document = editor.commit();
                let mut editor = document.edit(MarkdownOptions::default());
                let space = editor.view().children(paragraph).last().unwrap();
                editor.set_text(space, "").unwrap();
                document = editor.commit();
                assert_eq!(document.children(paragraph).count(), 1);
            }
        })
    });
    assert_linear(
        "emphasis ending in whitespace, in one session",
        1 << 10,
        |cycles| {
            let document = parse("*a*\n");
            let paragraph = document.children(document.root()).next().unwrap();
            let mut editor = document.edit(MarkdownOptions::default());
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
        },
    );
    assert_linear("items ending in HTML", 1 << 10, |cycles| {
        let mut document = parse("- a\n- <div>\n");
        let list = document.children(document.root()).next().unwrap();
        let nodes = live(&document) - 1;
        timed(|| {
            for _ in 0..cycles {
                let mut editor = document.edit(MarkdownOptions::default());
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
                document = editor.commit();
                assert_eq!(document.children(list).count(), 2);
            }
            // The item and its paragraph and text gone, the item and its HTML come.
            assert_eq!(live(&document), nodes);
        })
    });
    assert_linear("items ending in HTML, written", 1 << 10, |cycles| {
        let mut document = parse("- a\n- <div>\n");
        let list = document.children(document.root()).next().unwrap();
        timed(|| {
            for _ in 0..cycles {
                let mut editor = document.edit(MarkdownOptions::default());
                let item = editor
                    .append_child(
                        list,
                        EventKind::Start(Tag::Item {
                            checked: None,
                            spread: false,
                        }),
                    )
                    .unwrap();
                let value = Text::Literal("<div>");
                let html = EventKind::Html { value, block: true };
                editor.append_child(item, html).unwrap();
                let first = editor.view().children(list).next().unwrap();
                editor.detach(first).unwrap();
                document = editor.commit();
                assert_eq!(to_markdown(&document).unwrap(), "- <div>\n- <div>\n");
            }
        })
    });
}

/// Writing lists beside paragraphs that write nothing takes linear time: many lists after one long
/// paragraph of empty text, or of empty attention nested in attention, which each list's place asks
/// about, many lists that each start with one, one item that starts with many, and many detached
/// lists, whose attention the judge of their spacing keeps by node (`State::block_writes_nothing`).
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn writing_blocks_that_write_nothing_is_linear() {
    /// Append a paragraph of `count` nodes that write nothing to `parent`.
    fn silent(editor: &mut Editor, parent: NodeId, count: usize, attention: bool) {
        let paragraph = editor
            .append_child(parent, EventKind::Start(Tag::Paragraph))
            .unwrap();
        for _ in 0..count {
            if attention {
                let outer = editor
                    .append_child(paragraph, EventKind::Start(Tag::Emphasis))
                    .unwrap();
                editor
                    .append_child(outer, EventKind::Start(Tag::Strong))
                    .unwrap();
            } else {
                editor
                    .append_child(paragraph, EventKind::Text(Text::Literal("")))
                    .unwrap();
            }
        }
    }
    /// Append a list of one item to `parent`, and return the item.
    fn list(editor: &mut Editor, parent: NodeId) -> NodeId {
        let list = Tag::List {
            start: None,
            tight: false,
        };
        let item = Tag::Item {
            checked: None,
            spread: false,
        };
        let list = editor.append_child(parent, EventKind::Start(list)).unwrap();
        editor.append_child(list, EventKind::Start(item)).unwrap()
    }
    for attention in [false, true] {
        type Build = fn(&mut Editor, NodeId, usize, bool);
        let shapes: [(&str, Build); 4] = [
            (
                "one paragraph before many lists",
                |document, item, count, attention| {
                    silent(document, item, count, attention);
                    for _ in 0..count {
                        list(document, item);
                    }
                },
            ),
            (
                "many lists that start with one",
                |document, item, count, attention| {
                    for _ in 0..count {
                        let inner = list(document, item);
                        silent(document, inner, 1, attention);
                    }
                },
            ),
            ("one item of many", |document, item, count, attention| {
                let inner = list(document, item);
                for _ in 0..count {
                    silent(document, inner, 1, attention);
                }
                list(document, item);
            }),
            ("first items nested", |document, item, count, attention| {
                let mut inner = item;
                for _ in 0..50 {
                    inner = list(document, inner);
                }
                silent(document, inner, count, attention);
            }),
        ];
        for (label, build) in shapes {
            assert_linear(label, 1 << 10, |count| {
                let mut editor = edit(parse(""));
                let root = editor.view().root();
                let item = list(&mut editor, root);
                build(&mut editor, item, count, attention);
                // As built: the commit would remove what writes nothing.
                let document = as_built(editor.view());
                timed(|| {
                    black_box(to_markdown(&document).unwrap());
                })
            });
        }
    }
    assert_linear(
        "a task item of many after many separators",
        1 << 10,
        |count| {
            let document = parse("- [ ] a\n");
            let item = children(&document, document.root(), |_| true)[0];
            let item = children(&document, item, |_| true)[0];
            let task = children(&document, item, paragraph)[0];
            let mut editor = edit(document);
            editor.detach(task).unwrap();
            for _ in 0..count {
                let separator = EventKind::Separator {
                    value: Text::Literal("\n"),
                    conditional: false,
                };
                editor.append_child(item, separator).unwrap();
            }
            editor.attach(item, task, None).unwrap();
            for _ in 0..count {
                silent(&mut editor, item, 1, false);
            }
            // As built: the commit would remove the separators and the empty paragraphs.
            let document = as_built(editor.view());
            timed(|| {
                black_box(to_markdown(&document).unwrap());
            })
        },
    );
    assert_linear("many detached lists", 1 << 10, |count| {
        let document = parse(&"- ***a***\n  - ***b***\n\n***\n\n".repeat(count));
        let lists = children(&document, document.root(), |kind| {
            matches!(kind, EventKind::Start(Tag::List { .. }))
        });
        // Detached and normalized in one session, which keeps them until its commit.
        let mut editor = edit(document);
        for list in lists {
            editor.detach(list).unwrap();
        }
        timed(|| editor.normalize())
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
        let block = document.children(document.root()).next().unwrap();
        timed(|| {
            let mut editor = document.edit(MarkdownOptions::default());
            editor.unemphasize(block, 2 * count..6 * count).unwrap();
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
        let block = document.children(document.root()).next().unwrap();
        let (z, end) = (2 * count, 4 * count + 1);
        timed(|| {
            let mut editor = document.edit(MarkdownOptions::default());
            black_box(editor.unemphasize(block, z..end).is_ok());
        })
    });
    let unemphasize = |paragraphs: usize| {
        let source = String::from("*x*\n\n") + &"*[a] b* c\n\n".repeat(paragraphs) + "[a]: /u\n";
        let document = parse(&source);
        let block = document.children(document.root()).next().unwrap();
        let mut editor = document.edit(MarkdownOptions::default());
        black_box(editor.resolution());
        timed(|| {
            for _ in 0..100 {
                editor.unemphasize(block, 0..1).unwrap();
            }
        })
    };
    assert_against_control("one block of many", 1 << 11, unemphasize, |_| {
        unemphasize(1)
    });
    assert_linear("every block", 1 << 8, |count| {
        let document = parse(&("*[a] b* c\n\n".repeat(count) + "[a]: /u\n"));
        let paragraphs = children(&document, document.root(), paragraph);
        timed(|| {
            let mut editor = document.edit(MarkdownOptions::default());
            for &paragraph in &paragraphs {
                editor.unemphasize(paragraph, 1..4).unwrap();
            }
        })
    });
    // A definition, a run of `separators` separators, which a built or edited tree can hold, and
    // a paragraph, whose check looks back past at most one of them (#605).
    // Built in the session that edits it, before the timed part, which builds its bindings, as
    // in a session opened after the build.
    let after_separators = |separators: usize| {
        let document = parse("[a]: /u\n");
        let root = document.root();
        let mut editor = edit(document);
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
    };
    assert_against_control("after separators", 1 << 10, after_separators, |_| {
        after_separators(1)
    });
    // A task item of a tight list, holding a run of `separators` separators and then its
    // paragraph, whose check looks past at most one of them for the checkbox (#615), against
    // the same item without a checkbox.
    let in_task = |separators: usize, source: &str| {
        let document = Document::parse(source.to_owned(), &ParseOptions::gfm()).unwrap();
        let block = children(&document, document.root(), |_| true)[0];
        let item = document.children(block).next().unwrap();
        let block = document.children(item).next().unwrap();
        let mut editor = edit(document);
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
    };
    assert_against_control(
        "in a task item",
        1 << 10,
        |count| in_task(count, "- [ ] abc\n"),
        |count| in_task(count, "- abc\n"),
    );
}

/// A nest of `depth` block quotes, each holding a paragraph and the next, and the quotes,
/// outermost first.
fn quote_nest(depth: usize) -> (Document, Vec<NodeId>) {
    let source = (0..depth)
        .map(|level| ">".repeat(level + 1) + " a\n" + &">".repeat(level + 1) + "\n")
        .collect::<String>();
    let document = parse(&source);
    let quotes = document
        .descendants(document.root())
        .filter(|&id| {
            matches!(
                document.node(id).unwrap().kind,
                EventKind::Start(Tag::BlockQuote)
            )
        })
        .collect();
    (document, quotes)
}

/// Moving a container of blocks walks none of the blocks below it: a paragraph stores no
/// tightness to refresh, as the renderer finds it from the item and list around it (#353).
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn detaching_a_nest_of_block_quotes_outside_in_is_linear() {
    assert_linear("detach block quotes outside in", 1 << 7, |depth| {
        let (document, quotes) = quote_nest(depth);
        let mut editor = edit(document);
        timed(|| {
            for &quote in &quotes {
                editor.detach(quote).unwrap();
            }
        })
    });
    assert_linear("extract_children down block quotes", 1 << 7, |depth| {
        let (document, quotes) = quote_nest(depth);
        let mut editor = edit(document);
        timed(|| {
            for &quote in &quotes {
                editor.extract_children(quote).unwrap();
            }
        })
    });
    // Each new block quote is attached around the nest, detached, as the next wraps it.
    assert_linear("wrap block quotes in a block quote", 1 << 7, |count| {
        let (document, quotes) = quote_nest(count);
        let root = document.root();
        let mut editor = edit(document);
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
    });
}

/// Wrap the nest of `count` block quotes of `document`, attached, in one new block quote after
/// another, timed.
fn wrap_attached_quotes(document: Document, quotes: &[NodeId], count: usize) -> Duration {
    let root = document.root();
    let mut editor = edit(document);
    let mut tree = quotes[0];
    timed(|| {
        for _ in 0..count {
            let wrapper = editor
                .append_child(root, EventKind::Start(Tag::BlockQuote))
                .unwrap();
            editor.attach(wrapper, tree, None).unwrap();
            tree = wrapper;
        }
    })
}

/// Moving a subtree within the attached document checks nothing below it, as no move looks a
/// definition up or keeps a record of bindings (#357).
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn wrapping_an_attached_nest_of_block_quotes_is_linear() {
    assert_linear("wrap an attached nest of block quotes", 1 << 7, |count| {
        let (document, quotes) = quote_nest(count);
        wrap_attached_quotes(document, &quotes, count)
    });
}

/// A tree that holds a copy of a definition is moved in as one without: a moved definition binds
/// as the first of its label in document order wherever it lands, so nothing walks the blocks
/// moved for copies, which wrapping a nest again and again would walk each time (#357).
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn wrapping_an_attached_nest_of_block_quotes_beside_a_copy_is_linear() {
    assert_linear("wrap an attached nest beside a copy", 1 << 7, |count| {
        let (nest, _) = quote_nest(count);
        let source = String::from("[c]: /1\n\n[c]: /2\n\n") + nest.source();
        let document = parse(&source);
        let quotes: Vec<NodeId> = document
            .descendants(document.root())
            .filter(|&id| {
                matches!(
                    document.node(id).unwrap().kind,
                    EventKind::Start(Tag::BlockQuote)
                )
            })
            .collect();
        wrap_attached_quotes(document, &quotes, count)
    });
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn detaching_and_attaching_among_many_siblings_is_linear() {
    assert_linear("detach last first", 1 << 9, |count| {
        let document = parse(&"a\n\n".repeat(count));
        let nodes: Vec<NodeId> = document.children(document.root()).collect();
        let mut editor = edit(document);
        timed(|| {
            for &id in nodes.iter().rev() {
                editor.detach(id).unwrap();
            }
        })
    });
    assert_linear("attach before the last", 1 << 9, |count| {
        let document = parse(&"a\n\n".repeat(count));
        let root = document.root();
        let nodes: Vec<NodeId> = document.children(root).collect();
        let (&last, moved) = nodes.split_last().unwrap();
        let mut editor = edit(document);
        for &id in moved {
            editor.detach(id).unwrap();
        }
        timed(|| {
            for &id in moved {
                editor.attach(root, id, Some(last)).unwrap();
            }
        })
    });
    assert_linear("detach from a wide item", 1 << 9, |count| {
        let document = parse(&("- a\n".to_owned() + &"\n  b\n".repeat(count)));
        let list = document.children(document.root()).next().unwrap();
        let item = document.children(list).next().unwrap();
        let nodes: Vec<NodeId> = document.children(item).collect();
        let mut editor = edit(document);
        timed(|| {
            for &id in &nodes {
                editor.detach(id).unwrap();
            }
        })
    });
}

/// A paragraph of `depth` links that nothing binds, each holding emphasis that holds the next,
/// under a heading, built through the API, as a parse gives no link in a link, and given as
/// events, as the commit would unwrap the links and make them text.
fn nested_unbound_links(depth: usize) -> (Document, NodeId) {
    use base_markdown::stream::{Reference, Target, Text};
    let document = parse("# r\n\np\n");
    let paragraph = children(&document, document.root(), paragraph)[0];
    let mut editor = edit(document);
    let mut at = paragraph;
    for _ in 0..depth {
        let link = editor
            .append_child(
                at,
                EventKind::Start(Tag::Link(Target::Reference(Box::new(Reference {
                    kind: base_markdown::ReferenceKind::Shortcut,
                    label: Text::Literal("zz"),
                })))),
            )
            .unwrap();
        at = editor
            .append_child(link, EventKind::Start(Tag::Emphasis))
            .unwrap();
    }
    editor
        .append_child(at, EventKind::Text(Text::Literal("x")))
        .unwrap();
    (as_built(editor.view()), paragraph)
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn copying_a_nest_of_links_is_linear() {
    // A copy is checked against its parent alone (contract 1.2), so copying a nest of links, each
    // in emphasis in the one before, takes time linear in its depth: a check that looked at a
    // node's ancestors, such as whether it is below a link, would walk the nest for each node.
    assert_linear("insert_from", 1 << 9, |depth| {
        let (source, paragraph) = nested_unbound_links(depth);
        let mut editor = edit(parse("a\n"));
        let root = editor.view().root();
        timed(|| {
            editor
                .insert_from(
                    root,
                    None,
                    &source,
                    [paragraph],
                    &base_markdown::InsertOptions::default(),
                )
                .unwrap();
        })
    });
    assert_linear("replace_heading_section", 1 << 9, |depth| {
        let (replacement, _) = nested_unbound_links(depth);
        let mut editor = edit(parse("# a\n\nb\n"));
        let root = editor.view().root();
        timed(|| {
            editor
                .replace_heading_section(root, 0, &replacement, true, false)
                .unwrap();
        })
    });
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn editing_deep_in_phrasing_is_linear() {
    // The innermost emphasis of a nest of `depth`, with the paragraph's text and nest.
    let nest = |depth: usize| {
        let document = parse(&("*a ".repeat(depth) + "x" + &" a*".repeat(depth)));
        let mut innermost = document.root();
        while let Some(&emphasis) = children(&document, innermost, |kind| {
            matches!(
                kind,
                EventKind::Start(Tag::Emphasis | Tag::Paragraph { .. })
            )
        })
        .first()
        {
            innermost = emphasis;
        }
        (document, innermost)
    };
    // Reading a fragment deep in phrasing takes time in the fragment, given a `Resolution`, which
    // takes time in the document to build, once for every read of an unchanged document. An edit
    // ends the borrow, so a read after one builds a fresh `Resolution`, in time in the document.
    assert_linear("parse_children deep in phrasing", 1 << 9, |depth| {
        let (document, innermost) = nest(depth);
        timed(|| {
            let resolution = document.resolve();
            for _ in 0..depth {
                black_box(resolution.parse_children(innermost, "[r]").unwrap());
            }
        })
    });
    // Copying each fragment in, in place of the children, takes time in the fragment.
    assert_linear("replacing children deep in phrasing", 1 << 9, |depth| {
        let (document, innermost) = nest(depth);
        let fragment = document.resolve().parse_children(innermost, "[r]").unwrap();
        let children: Vec<NodeId> = fragment.children(fragment.root()).collect();
        let options = base_markdown::InsertOptions::default();
        let mut editor = edit(document);
        timed(|| {
            for _ in 0..depth {
                editor.extract_children(innermost).unwrap();
                editor
                    .insert_from(
                        innermost,
                        None,
                        &fragment,
                        children.iter().copied(),
                        &options,
                    )
                    .unwrap();
            }
        })
    });
    assert_linear("attach deep in phrasing", 1 << 9, |depth| {
        let (document, innermost) = nest(depth);
        let text = document.children(innermost).next().unwrap();
        let mut editor = edit(document);
        timed(|| {
            for _ in 0..depth {
                editor.attach(innermost, text, None).unwrap();
            }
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
    let nest = |depth: usize, open: &str, close: &str| {
        let source = format!(
            "{open}{}x{}{close}",
            "*a ".repeat(depth),
            " a*".repeat(depth)
        );
        let document = Document::parse(source, &ParseOptions::gfm()).unwrap();
        let mut innermost = document.root();
        while let Some(child) = document.children(innermost).find(|&child| {
            matches!(document.node(child).unwrap().kind, EventKind::Start(_))
                && !matches!(
                    document.node(child).unwrap().kind,
                    EventKind::Start(Tag::Image(_))
                )
        }) {
            innermost = child;
        }
        (document, innermost)
    };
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
            let (document, innermost) = nest(depth, open, close);
            let mut editor = edit(document);
            timed(|| {
                for _ in 0..depth {
                    editor.append_child(innermost, kind.clone()).unwrap();
                }
            })
        });
        assert_linear(("attach at the bottom of", open), 1 << 9, |depth| {
            let (document, innermost) = nest(depth, open, close);
            let mut editor = edit(document);
            let added = editor.append_child(innermost, kind.clone()).unwrap();
            timed(|| {
                for _ in 0..depth {
                    editor.attach(innermost, added, None).unwrap();
                }
            })
        });
    }
    assert_linear("set_kind of a heading over a nest", 1 << 9, |depth| {
        let (document, innermost) = nest(depth, "### ", "\n");
        let heading = document.children(document.root()).next().unwrap();
        let mut editor = edit(document);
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
    });
}

/// A detached nest of `depth` emphasis nodes, each holding text, a footnote call and the next, in
/// a paragraph, so that each tree a move makes has names to move too; and the emphasis nodes,
/// outermost first. Phrasing, as detaching a container of blocks refreshes the paragraphs in it
/// (`refresh_context`), which a nest of block quotes would time instead. Built in a session, left
/// open, as its commit would free the nest.
fn detached_nest(depth: usize) -> (Editor, Vec<NodeId>) {
    use base_markdown::stream::Text;
    let document = parse("p\n\n[^N]: n\n");
    let paragraph = document.children(document.root()).next().unwrap();
    let mut editor = edit(document);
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
    (editor, nest)
}

// Moves between detached trees renumber the smaller side of each move.
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn detaching_a_detached_nest_outside_in_is_linear() {
    // Each detach leaves one emphasis's own nodes behind, which are renumbered, not the nest
    // below.
    assert_linear("detach a detached nest outside in", 1 << 8, |depth| {
        let (mut editor, nest) = detached_nest(depth);
        timed(|| {
            for &emphasis in &nest[1..] {
                editor.detach(emphasis).unwrap();
            }
        })
    });
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn extracting_children_down_a_detached_nest_is_linear() {
    assert_linear("extract_children down a detached nest", 1 << 8, |depth| {
        let (mut editor, nest) = detached_nest(depth);
        timed(|| {
            for &emphasis in &nest {
                editor.extract_children(emphasis).unwrap();
            }
        })
    });
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn wrapping_a_detached_tree_again_and_again_is_linear() {
    // Each new container joins the tree it wraps, which keeps its number.
    assert_linear("wrap a detached tree again and again", 1 << 8, |count| {
        let (mut editor, nest) = detached_nest(count);
        let paragraph = editor.view().children(editor.view().root()).next().unwrap();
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
            let (mut editor, nest) = detached_nest(depth);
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
        let list = document.children(document.root()).next().unwrap();
        let item = document.children(list).next().unwrap();
        let definitions = children(&document, item, |kind| {
            matches!(kind, EventKind::Definition { .. })
        });
        let mut editor = edit(document);
        timed(|| {
            for &id in &definitions {
                editor.detach(id).unwrap();
            }
        })
    });
    assert_linear("set the kind of its paragraph", 1 << 9, |count| {
        let document = item(count);
        let list = document.children(document.root()).next().unwrap();
        let item = document.children(list).next().unwrap();
        let paragraph = children(&document, item, paragraph)[0];
        let mut editor = edit(document);
        timed(|| {
            for _ in 0..count {
                editor
                    .set_kind(paragraph, EventKind::Start(Tag::Paragraph))
                    .unwrap();
            }
        })
    });
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn appending_to_two_wide_parents_is_linear() {
    assert_linear("append", 1 << 9, |count| {
        let document = parse(&("> a\n".repeat(count) + "\n" + &"b\n\n".repeat(count)));
        let root = document.root();
        let quote = document.children(root).next().unwrap();
        let mut editor = edit(document);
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
    });
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn attaching_deep_in_block_containers_is_linear() {
    assert_linear("attach deep", 1 << 8, |count| {
        let document = parse(&("> ".repeat(count) + "a\n" + &"\nx\n".repeat(count)));
        let root = document.root();
        let mut bottom = document.children(root).next().unwrap();
        while let Some(&quote) = children(&document, bottom, |kind| {
            matches!(kind, EventKind::Start(Tag::BlockQuote))
        })
        .first()
        {
            bottom = quote;
        }
        let paragraphs = children(&document, root, paragraph);
        let mut editor = edit(document);
        timed(|| {
            for &id in &paragraphs {
                editor.attach(bottom, id, None).unwrap();
            }
        })
    });
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn replacing_sections_with_footnotes_is_linear() {
    let replacement = parse("# r\n\nc[^z]\n\n[^z]: w\n");
    assert_linear("replace", 1 << 7, |count| {
        let mut editor = edit(parse(&"# a\n\nb\n\n".repeat(count)));
        let root = editor.view().root();
        timed(|| {
            for _ in 0..count {
                editor
                    .replace_heading_section(root, 0, &replacement, true, false)
                    .unwrap();
            }
        })
    });
    // After an edit, and after a replacement that leaves a call outside the section without its
    // definition, a replacement looks nothing up, as its copies keep their names.
    assert_linear("replace after an unrelated edit", 1 << 7, |count| {
        let document = parse(&"# a\n\nb\n\n".repeat(count));
        let root = document.root();
        let paragraph = children(&document, root, paragraph)[0];
        let mut editor = edit(document);
        editor.detach(paragraph).unwrap();
        timed(|| {
            for _ in 0..count {
                editor
                    .replace_heading_section(root, 0, &replacement, true, false)
                    .unwrap();
            }
        })
    });
    assert_linear("replace after a call loses its binding", 1 << 7, |count| {
        let document = parse(
            &("x[^gone]\n\n# a\n\nb\n\n[^gone]: g\n\n".to_owned() + &"# a\n\nb\n\n".repeat(count)),
        );
        let root = document.root();
        let heading = document
            .children(root)
            .position(|id| {
                matches!(
                    document.node(id).unwrap().kind,
                    EventKind::Start(Tag::Heading(_))
                )
            })
            .unwrap();
        let mut editor = edit(document);
        timed(|| {
            for _ in 0..count {
                editor
                    .replace_heading_section(root, heading, &replacement, true, false)
                    .unwrap();
            }
        })
    });
}

#[cfg(feature = "serde")]
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn inserting_footnotes_into_a_deserialized_document_is_linear() {
    let source = parse("c[^z]\n\n[^z]: w\n");
    assert_linear("insert", 1 << 7, |count| {
        let json = serde_json::to_string(&parse(&"# a\n\nb\n\n".repeat(count))).unwrap();
        let document: Document = serde_json::from_str(&json).unwrap();
        let root = document.root();
        let mut editor = edit(document);
        timed(|| {
            for _ in 0..count {
                editor
                    .insert_from(
                        root,
                        None,
                        &source,
                        source.children(source.root()),
                        &base_markdown::InsertOptions::default(),
                    )
                    .unwrap();
            }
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
    // ignored without the cfg, or, among the library's own tests, a test or a test module compiled
    // only under it, and the checks that the cfg is set (design/linear-time.md).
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
        let root = document.root();
        let lists: Vec<NodeId> = document
            .children(root)
            .filter(|&id| {
                matches!(
                    document.node(id).unwrap().kind,
                    EventKind::Start(Tag::List { .. })
                )
            })
            .collect();
        let (tasks, last) = (&lists[..count], lists[count]);
        let items: Vec<NodeId> = document.children(last).collect();
        // Edited and normalized in one session, whose `normalize` frees what it removes.
        let mut editor = edit(document);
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
        let tight = document
            .children(document.root())
            .filter(|&id| {
                matches!(
                    document.node(id).unwrap().kind,
                    EventKind::Start(Tag::List { .. })
                )
            })
            .last()
            .unwrap();
        let items: Vec<NodeId> = document.children(tight).collect();
        let mut editor = edit(document);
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
            let ids = document.descendants(document.root()).collect::<Vec<_>>();
            let mut editor = edit(document);
            for id in ids {
                if let EventKind::Start(Tag::List { start, .. }) =
                    editor.view().node(id).unwrap().kind
                {
                    let list = Tag::List { start, tight: true };
                    editor.set_kind(id, EventKind::Start(list)).unwrap();
                }
            }
            timed(|| {
                editor.normalize();
                black_box(&editor);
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
        let mut bottom = document.root();
        while let Some(child) = document.children(bottom).find(|&id| {
            matches!(
                document.node(id).unwrap().kind,
                EventKind::Start(Tag::List { .. } | Tag::Item { .. })
            )
        }) {
            bottom = child;
        }
        let mut editor = edit(document);
        timed(|| {
            for _ in 0..count {
                editor
                    .append_child(bottom, EventKind::Start(Tag::Paragraph))
                    .unwrap();
            }
            black_box(&editor);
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
                let cell = document
                    .descendants(document.root())
                    .filter(|&id| {
                        matches!(
                            document.node(id).unwrap().kind,
                            EventKind::Start(Tag::TableCell)
                        )
                    })
                    .last()
                    .unwrap();
                let mut editor = edit(document);
                for index in 0..count {
                    let value = if index % 2 == 0 { "\\" } else { pipe };
                    editor.append_child(cell, code(value)).unwrap();
                }
                timed(|| editor.normalize())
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
fn first_items(document: &impl Read) -> Vec<NodeId> {
    let list = document
        .descendants(document.root())
        .find(|&id| {
            matches!(
                document.node(id).unwrap().kind,
                EventKind::Start(Tag::List { start: Some(_), .. })
            )
        })
        .unwrap();
    document.children(list).collect()
}

// A document of one ordered list of `count` items, made as `how` names: parsed, built from the
// parser's events or from events without spans, appended, attached, copied or deserialized, in an
// editing session, left open, so that the list is as made, which the commit would normalize.
fn numbered_list(how: &str, count: usize) -> Editor {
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
        let mut builder = AstBuilder::with_options(options.clone());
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
        builder.finish(source.clone()).unwrap()
    };
    match how {
        "parsed" => edit(parse(&source)),
        "built" => edit(build(true)),
        "built without spans" => edit(build(false)),
        "appended" | "attached" => {
            let mut editor = edit(parse(""));
            let root = editor.view().root();
            let list = editor.append_child(root, ordered.clone()).unwrap();
            for _ in 0..count {
                let item = editor.append_child(list, item.clone()).unwrap();
                if how == "attached" {
                    // Each new item goes first, so the one before it keeps the start explicitly.
                    let first = editor.view().children(list).next();
                    editor.attach(list, item, first).unwrap();
                }
            }
            editor
        }
        "copied" => {
            let other = parse(&source);
            let list = document_list(&other);
            let mut editor = edit(parse("x\n"));
            let root = editor.view().root();
            editor
                .insert_from(root, None, &other, [list], &Default::default())
                .unwrap();
            editor
        }
        // The appended list, committed so that it can be serialized, which leaves it as the edits
        // made it.
        #[cfg(feature = "serde")]
        "deserialized" => {
            let appended = numbered_list("appended", count).commit();
            edit(serde_json::from_value(serde_json::to_value(appended).unwrap()).unwrap())
        }
        _ => unreachable!("{}", how),
    }
}

fn document_list(document: &impl Read) -> NodeId {
    document
        .children(document.root())
        .find(|&id| {
            matches!(
                document.node(id).unwrap().kind,
                EventKind::Start(Tag::List { .. })
            )
        })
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
        #[cfg(feature = "serde")]
        "deserialized",
    ];
    for how in ways {
        assert_linear(how, 1 << 10, |count| {
            let editor = numbered_list(how, count);
            let document = editor.view();
            let items = first_items(&document);
            assert_eq!(items.len(), count);
            timed(|| {
                for _ in 0..8 {
                    for &item in &items {
                        black_box(document.syntax(item));
                    }
                }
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
            black_box(numbered_list("appended", count));
        })
    });
    let item = EventKind::Start(Tag::Item {
        checked: None,
        spread: false,
    });
    assert_linear("appended to a parsed list", 1 << 10, |count| {
        let document = parse(&numbered(count));
        let list = document_list(&document);
        let mut editor = edit(document);
        timed(|| {
            for _ in 0..count {
                editor.append_child(list, item.clone()).unwrap();
            }
        })
    });
    assert_linear("attached into the middle", 1 << 10, |count| {
        let document = parse(&numbered(count));
        let list = document_list(&document);
        let middle = document.children(list).nth(count / 2);
        let root = document.root();
        let bullets = EventKind::Start(Tag::List {
            start: None,
            tight: true,
        });
        let mut editor = edit(document);
        let other = editor.append_child(root, bullets).unwrap();
        let moved: Vec<NodeId> = (0..count)
            .map(|_| editor.append_child(other, item.clone()).unwrap())
            .collect();
        timed(|| {
            for &id in &moved {
                editor.attach(list, id, middle).unwrap();
            }
        })
    });
    assert_linear("copied into the middle", 1 << 10, |count| {
        let other = parse(&numbered(count));
        let copies = first_items(&other);
        let document = parse(&numbered(count));
        let list = document_list(&document);
        let middle = document.children(list).nth(count / 2);
        let mut editor = edit(document);
        timed(|| {
            black_box(
                editor
                    .insert_from(
                        list,
                        middle,
                        &other,
                        copies.iter().copied(),
                        &Default::default(),
                    )
                    .unwrap(),
            );
        })
    });
    assert_linear("replaced a section", 1 << 10, |count| {
        let replacement = parse(&numbered(count));
        let mut editor = edit(parse("# a\n\nb\n"));
        let root = editor.view().root();
        timed(|| {
            assert!(editor
                .replace_heading_section(root, 0, &replacement, false, false)
                .unwrap());
        })
    });
    assert_linear("finished", 1 << 10, |count| {
        timed(|| {
            black_box(numbered_list("built without spans", count));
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
            let mut editor = match how {
                "parsed bullets" => edit(parse(&"- a\n".repeat(count))),
                // Its items numbered as they were appended.
                _ => numbered_list("appended", count),
            };
            let list = document_list(&editor.view());
            timed(|| {
                for index in 0..count {
                    editor.set_kind(list, kinds[index % 2].clone()).unwrap();
                }
            })
        });
    }
}
