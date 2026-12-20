// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! The clauses of `context/normalize-serialize.md`, the `base_markdown::contract` module, one or more tests each, named `clause_<section>_<clause>_…`. The known gaps of section 8 have ignored repros, named after their issue, with the issue in the reason.

mod support;
// The sweep sizes, compiled only into the tests that size sweeps, which `cargo bake test:fuzz` finds
// by it and runs at their full size.
#[path = "support/sweep.rs"]
mod sweep;

use base_markdown::{
    markdown::to_markdown_node,
    normalize_markdown, render_events,
    stream::{Event, EventKind, Reference, StreamError, Tag, TagKind, Target, Text},
    to_html_with_options, to_markdown, to_markdown_with_options, CompileOptions, Document,
    FootnotePolicy, InsertOptions, LineWrapping, MarkdownOptions, NodeId, NodeSyntax, Options,
    ParseOptions, ReferenceKind,
};
use regex::Regex;
use std::sync::LazyLock;
use support::corpus::{self, Random};
use support::fixture::canonical;
use support::linear::{assert_linear, timed};
use support::parallel;
use support::round_trip::{self, round_trip, unwrapped, Failure, Outcome};

/// How many inputs each corpus test takes from each corpus, and the sweeps of `INPUTS` where they run at their full size; the fuzz in `roundtrip_fuzz.rs` takes many more.
const SAMPLES: usize = 3000;

type Generator = fn(&mut Random) -> String;

const CORPORA: [(&str, u64, Generator); 7] = [
    ("realistic", 1, corpus::realistic),
    ("soup", 2, corpus::soup),
    ("edge", 3, corpus::edge),
    ("strike", 4, corpus::strike),
    ("blocky", 5, corpus::blocky),
    ("html", 6, corpus::html),
    ("html blocks", 7, corpus::html_blocks),
];

/// The inputs the sweeps share: of each corpus, with its name, generated once, in order, the first
/// 1,000 samples, or `SAMPLES` where the sweeps run at their full size, as `cargo bake test:fuzz`
/// runs them (#201).
static INPUTS: LazyLock<Vec<(&str, String)>> =
    LazyLock::new(|| inputs(sweep::size(1_000, SAMPLES)));

/// The first `samples` inputs of each corpus, with its name, in order.
fn inputs(samples: usize) -> Vec<(&'static str, String)> {
    let mut inputs = Vec::with_capacity(CORPORA.len() * samples);
    for (name, seed, generate) in CORPORA {
        let mut random = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        inputs.extend((0..samples).map(|_| (name, generate(&mut random))));
    }
    inputs
}

/// Each of `INPUTS` parsed with the default options and normalized, which the sweeps that start
/// from that share (`normalized_input`), or the message of the panic that parsing or normalizing
/// it raised. A panic is caught per input, so that it does not poison the whole fixture, and each
/// sweep that reaches the input fails with it.
static NORMALIZED: LazyLock<Vec<Result<Document<&str>, String>>> = LazyLock::new(|| {
    parallel::map(INPUTS.len(), |index| {
        std::panic::catch_unwind(|| normalized(&INPUTS[index].1)).map_err(|payload| {
            payload
                .downcast_ref::<&str>()
                .map(|message| (*message).to_owned())
                .or_else(|| payload.downcast_ref::<String>().cloned())
                .unwrap_or_default()
        })
    })
});

/// Input `index` of `INPUTS`, normalized (`NORMALIZED`), or a panic that names the input where
/// parsing or normalizing it panicked.
fn normalized_input(index: usize) -> &'static Document<&'static str> {
    NORMALIZED[index].as_ref().unwrap_or_else(|message| {
        let (name, source) = &INPUTS[index];
        panic!(
            "{} {:?}: parsing and normalizing panicked: {}",
            name, source, message
        )
    })
}

/// `check` applied to each of `INPUTS`, with its corpus's name, its source and its index in
/// `INPUTS` and `normalized_input`, on a few threads, and what each gives, in order.
fn each_input_map<T: Send>(check: impl Fn(&str, &str, usize) -> T + Sync) -> Vec<T> {
    parallel::map(INPUTS.len(), |index| {
        let (name, source) = &INPUTS[index];
        check(name, source, index)
    })
}

/// `check` applied to each of `INPUTS`, with its corpus's name and its source (`each_input_map`).
fn each_input(check: impl Fn(&str, &str) + Sync) {
    each_input_map(|name, source, _| check(name, source));
}

fn parse(source: &str) -> Document<&str> {
    Document::parse(source, &ParseOptions::default()).unwrap()
}

/// The default options, but with HTML blocks that end at a blank line, as `CommonMark` reads
/// them, for the tests that check what is written both ways.
fn blank_line_html_blocks() -> ParseOptions {
    ParseOptions {
        html_block_blank_lines: false,
        ..ParseOptions::default()
    }
}

fn html<S: AsRef<str>>(document: &Document<S>) -> String {
    let mut output = String::new();
    document
        .render_html(&CompileOptions::default(), &mut output)
        .unwrap();
    output
}

fn normalized(source: &str) -> Document<&str> {
    let mut document = parse(source);
    document.normalize();
    document
}

/// Everything about a document, IDs, values, the index and whether it is settled, for comparing before and after.
fn snapshot<S: AsRef<str> + core::fmt::Debug>(document: &Document<S>) -> String {
    format!("{:?}", document)
}

fn settled<S: AsRef<str> + core::fmt::Debug>(document: &Document<S>) -> bool {
    snapshot(document).contains("settled: true")
}

fn first<S: AsRef<str>>(document: &Document<S>, id: NodeId) -> NodeId {
    document.children(id).next().unwrap()
}

/// The first node in document order, attached, that `matches`.
fn find<S: AsRef<str>>(document: &Document<S>, matches: impl Fn(&EventKind) -> bool) -> NodeId {
    document
        .descendants(document.root())
        .find(|&id| matches(&document.node(id).unwrap().kind))
        .unwrap()
}

fn all<S: AsRef<str>>(document: &Document<S>, matches: impl Fn(&EventKind) -> bool) -> Vec<NodeId> {
    document
        .descendants(document.root())
        .filter(|&id| matches(&document.node(id).unwrap().kind))
        .collect()
}

fn is_definition(kind: &EventKind) -> bool {
    matches!(
        kind,
        EventKind::Definition { .. } | EventKind::Start(Tag::FootnoteDefinition { .. })
    )
}

fn is_paragraph(kind: &EventKind) -> bool {
    matches!(kind, EventKind::Start(Tag::Paragraph { .. }))
}

fn is_item(kind: &EventKind) -> bool {
    matches!(kind, EventKind::Start(Tag::Item { .. }))
}

fn text(value: &'static str) -> EventKind<'static> {
    EventKind::Text(Text::Literal(value))
}

fn definition(label: &'static str, destination: &'static str) -> EventKind<'static> {
    EventKind::Definition {
        label: Text::Literal(label),
        destination: Text::Literal(destination),
        title: None,
    }
}

fn paragraph() -> EventKind<'static> {
    EventKind::Start(Tag::Paragraph)
}

/// The tags of attention, which merging, unwrapping and moving whitespace out of attention move (3.4).
fn without_attention(html: &str) -> String {
    ["<em>", "</em>", "<strong>", "</strong>", "<del>", "</del>"]
        .iter()
        .fold(html.to_owned(), |html, tag| html.replace(tag, ""))
}

/// Assert that `edit` fails with `error` and changes nothing (6.1).
fn assert_rejected<S: AsRef<str> + core::fmt::Debug, T: core::fmt::Debug>(
    document: &mut Document<S>,
    error: StreamError,
    edit: impl FnOnce(&mut Document<S>) -> Result<T, StreamError>,
) {
    let before = snapshot(document);
    let result = edit(document);
    assert!(
        matches!(&result, Err(found) if core::mem::discriminant(found) == core::mem::discriminant(&error)),
        "expected {:?}, got {:?}",
        error,
        result
    );
    assert_eq!(
        snapshot(document),
        before,
        "a failed edit changed the document"
    );
}

// 1. The model.

#[test]
fn clause_1_1_detached_trees_render_write_and_attach_again() {
    let mut document = parse("a\n\n*b*\n\nc\n");
    let second = all(&document, is_paragraph)[1];
    let before = to_markdown(&document).unwrap();
    document.detach(second).unwrap();
    assert!(document.node(second).unwrap().parent().is_none());
    let mut fragment = String::new();
    document
        .render_node(second, &CompileOptions::default(), &mut fragment)
        .unwrap();
    assert_eq!(fragment, "<p><em>b</em></p>");
    assert_eq!(
        to_markdown_node(&document, second, &MarkdownOptions::default()).unwrap(),
        "*b*\n"
    );
    let third = all(&document, is_paragraph)[1];
    document
        .attach(document.root(), second, Some(third))
        .unwrap();
    assert_eq!(all(&document, is_paragraph)[1], second, "the ID stays");
    document.normalize();
    assert_eq!(to_markdown(&document).unwrap(), before);
}

#[test]
fn clause_1_1_detached_trees_bind_their_own_definitions() {
    let mut document = parse("> [a]\n>\n> [a]: /inner\n\n[a]: /outer\n");
    let quote = first(&document, document.root());
    let link = find(&document, |kind| {
        matches!(kind, EventKind::Start(Tag::Link(_)))
    });
    assert_eq!(document.destination(link).unwrap().0, "/inner");
    document.detach(quote).unwrap();
    assert_eq!(document.destination(link).unwrap().0, "/inner");
    let outer = parse("[a]\n\n[a]: /outer\n");
    let link = find(&outer, |kind| {
        matches!(kind, EventKind::Start(Tag::Link(_)))
    });
    assert_eq!(outer.destination(link).unwrap().0, "/outer");
}

#[test]
fn clause_1_2_content_model_rejects_invalid_trees() {
    let mut document = parse("a\n\n| x |\n| - |\n| y |\n\n[l](u)\n");
    let root = document.root();
    let paragraph_id = first(&document, root);
    let cell = find(&document, |kind| {
        matches!(kind, EventKind::Start(Tag::TableCell))
    });
    let link = find(&document, |kind| {
        matches!(kind, EventKind::Start(Tag::Link(_)))
    });
    // A block in phrasing, phrasing in a root of blocks.
    assert_rejected(&mut document, StreamError::InvalidNesting, |document| {
        document.append_child(paragraph_id, EventKind::Start(Tag::BlockQuote))
    });
    assert_rejected(&mut document, StreamError::InvalidNesting, |document| {
        document.append_child(root, text("x"))
    });
    // An item outside a list.
    assert_rejected(&mut document, StreamError::InvalidNesting, |document| {
        document.append_child(root, EventKind::Start(Tag::Item { checked: None }))
    });
    // Reach: no break in a table cell, no footnote call in a link.
    assert_rejected(&mut document, StreamError::InvalidNesting, |document| {
        document.append_child(cell, EventKind::HardBreak)
    });
    assert_rejected(&mut document, StreamError::InvalidNesting, |document| {
        document.append_child(
            link,
            EventKind::FootnoteReference {
                identifier: Text::Literal("N"),
                label: None,
            },
        )
    });
    // Values: a heading level and a label the parser cannot read.
    assert_rejected(&mut document, StreamError::InvalidValue, |document| {
        document.append_child(root, EventKind::Start(Tag::Heading(7)))
    });
    assert_rejected(&mut document, StreamError::InvalidValue, |document| {
        document.append_child(root, definition("", "/u"))
    });
}

fn inline_html(value: &'static str) -> EventKind<'static> {
    EventKind::Html {
        value: Text::Literal(value),
        block: false,
    }
}

/// A document of one paragraph holding `kind`.
fn paragraph_of(kind: EventKind<'static>) -> Vec<Event<'static>> {
    vec![
        EventKind::Start(Tag::Document {
            line_ending: None,
            frontmatter: None,
        }),
        EventKind::Start(Tag::Paragraph),
        kind,
        EventKind::End(TagKind::Paragraph),
        EventKind::End(TagKind::Document),
    ]
    .into_iter()
    .map(|kind| Event { kind, span: 0..0 })
    .collect()
}

#[test]
fn clause_1_2_inline_html_is_one_construct() {
    // One construct, with line endings where the parser reads them, or nothing, which normalizing
    // removes.
    let valid = [
        "",
        "<b>",
        "</b>",
        "</b\n>",
        "<b\nc=\"d\"\ne='f'\n/>",
        "<!-- c -->",
        "<?p?>",
        "<!X y>",
        "<![CDATA[x]]>",
        "<a:b>",
    ];
    // Text, which is written as it is: `(x)` after a reference would be written `[r](x)`, a link.
    // Leading or trailing text, two constructs, one unclosed, what the parser does not read, and a
    // blank line, which ends the paragraph, so it cannot be written in one.
    let invalid = [
        "(x)",
        "x",
        " ",
        "\n",
        " <b>",
        "<b> ",
        "<b>\n",
        "<b>x</b>",
        "<b><i>",
        "<b",
        "<",
        "<1>",
        "<!-- c",
        "<b c=<>",
        "<a\n\nb>",
        "<!--\n \t\n-->",
        "<a\r\n\r\nb>",
        "<a\r\rb>",
        // The parser stores each line ending as LF and NUL as U+FFFD, and a paragraph's continuation
        // line without its leading whitespace (#256).
        "<b\r\nc>",
        "<b\rc>",
        "<b c=\"\0\">",
        "<a\n  b>",
        "<a\n\tb>",
        "<!-- a\n b -->",
    ];
    // Namespaced tag names are read with `html_tag_namespaces`.
    let options = ParseOptions {
        html_tag_namespaces: true,
        ..ParseOptions::default()
    };
    let mut document = Document::parse("[r] <b>\n\n[r]: /u\n", &options).unwrap();
    let root = document.root();
    let paragraph_id = first(&document, root);
    let tag = find(&document, |kind| {
        matches!(kind, EventKind::Html { block: false, .. })
    });
    for value in valid {
        let mut edited = document.clone();
        edited.set_kind(tag, inline_html(value)).unwrap();
        edited
            .append_child(paragraph_id, inline_html(value))
            .unwrap();
        let mut builder = base_markdown::AstBuilder::with_options(options.clone());
        builder
            .consume(
                &mut paragraph_of(inline_html(value)).into_iter().map(Ok),
                usize::MAX,
            )
            .unwrap();
        builder.finish("").unwrap();
        let mut output = String::new();
        render_events(
            "",
            paragraph_of(inline_html(value)).into_iter().map(Ok),
            &CompileOptions::default(),
            &mut output,
        )
        .unwrap();
    }
    for value in invalid {
        assert_rejected(&mut document, StreamError::InvalidValue, |document| {
            document.set_kind(tag, inline_html(value))
        });
        assert_rejected(&mut document, StreamError::InvalidValue, |document| {
            document.append_child(paragraph_id, inline_html(value))
        });
        let mut builder = base_markdown::AstBuilder::with_options(options.clone());
        assert!(matches!(
            builder
                .consume(
                    &mut paragraph_of(inline_html(value)).into_iter().map(Ok),
                    usize::MAX
                )
                .and_then(|_| builder.finish("").map(|_| ())),
            Err(StreamError::InvalidValue)
        ));
        let mut output = String::new();
        assert!(matches!(
            render_events(
                "",
                paragraph_of(inline_html(value)).into_iter().map(Ok),
                &CompileOptions::default(),
                &mut output,
            ),
            Err(StreamError::InvalidValue)
        ));
    }
    // A source-backed value is checked against the source: here `r] ` is not HTML.
    let mut builder = base_markdown::AstBuilder::new();
    let source_backed = EventKind::Html {
        value: Text::Source(1..4),
        block: false,
    };
    builder
        .consume(
            &mut paragraph_of(source_backed).into_iter().map(Ok),
            usize::MAX,
        )
        .unwrap();
    assert!(matches!(
        builder.finish(document.source()),
        Err(StreamError::InvalidValue)
    ));
    // `set_text` sets only the values of text and soft breaks, so no HTML.
    assert_rejected(&mut document, StreamError::InvalidRange, |document| {
        document.set_text(tag, "x")
    });
    let mut block = parse("<div>\n");
    let block_id = first(&block, block.root());
    assert_rejected(&mut block, StreamError::InvalidRange, |document| {
        document.set_text(block_id, "x")
    });
    // The empty value is valid, not normalized: normalizing removes it.
    let mut empty = document.clone();
    empty.set_kind(tag, inline_html("")).unwrap();
    assert!(!empty.is_normalized());
    empty.normalize();
    assert!(all(&empty, |kind| matches!(kind, EventKind::Html { .. })).is_empty());
}

fn html_block(value: &'static str) -> EventKind<'static> {
    EventKind::Html {
        value: Text::Literal(value),
        block: true,
    }
}

/// A document of `blocks`, as events.
fn document_of(blocks: Vec<EventKind<'static>>) -> Vec<Event<'static>> {
    let mut events = vec![EventKind::Start(Tag::Document {
        line_ending: None,
        frontmatter: None,
    })];
    events.extend(blocks);
    events.push(EventKind::End(TagKind::Document));
    events
        .into_iter()
        .map(|kind| Event { kind, span: 0..0 })
        .collect()
}

#[test]
fn clause_3_3_a_block_after_a_list_ending_in_an_unclosed_html_block_round_trips() {
    // An HTML block of kinds 1–5 that no line closes takes the blank lines its item continues
    // over, so the block after the list is written on the next line, which ends the item, as the
    // parser read it.
    for source in [
        "- <pre>\nx",
        "* <script>\n~~~\na\n~~~",
        "- <!-- a\nx",
        "- a\n  - <pre>\nx",
        "- <!-- c\n\nx",
        "> - <pre>\n> x",
        "[^a]: <pre>\nx\n\n[^a]",
        "- <pre>\n* b",
        // In an item too.
        "- - <pre>\n\n  x",
        "- a\n\n  - <pre>\n  x",
        "- a\n\n  - <pre>\n\n  x",
        "- > - <pre>\n  > x",
    ] {
        assert_round_trips(source);
        let document = normalized(source);
        // A blank line the item itself holds after the block is written as a blank line.
        assert!(
            source.contains("<pre>\n\n") || !to_markdown(&document).unwrap().contains("<pre>\n\n"),
            "{:?}",
            source
        );
    }
    // A list ending in an empty item, a paragraph or a closed HTML block keeps its blank line.
    for source in ["-\n\nx", "- a\n\nx", "- <div>\n\nx", "- <pre>a</pre>\n\nx"] {
        assert_round_trips(source);
        let document = normalized(source);
        assert!(
            to_markdown(&document).unwrap().contains("\n\nx"),
            "{:?}",
            source
        );
    }
    // Indented code after such a list, which only an edit gives, is fenced, as the list would
    // take it in indented (#157).
    let options = MarkdownOptions {
        fences: false,
        ..MarkdownOptions::default()
    };
    for (source, expected) in [
        (
            "- <pre>\n<!---->\n\n    code\n",
            "- <pre>\n```\ncode\n```\n",
        ),
        (
            "- a\n  - <pre>\n  <!---->\n\n      code\n",
            // Normalizing makes the item loose, as the list and the code are apart.
            "- a\n\n  - <pre>\n  ```\n  code\n  ```\n",
        ),
    ] {
        let mut document = parse(source);
        // The comment is the block after the list, in the root or in the outer item.
        let mut parent = document.root();
        let comment = loop {
            let mut blocks = document.children(parent).filter(|&id| {
                !matches!(document.node(id).unwrap().kind, EventKind::Separator { .. })
            });
            let first = blocks.next().unwrap();
            match blocks.find(|&id| {
                matches!(
                    document.node(id).unwrap().kind,
                    EventKind::Html { block: true, .. }
                )
            }) {
                Some(comment) => break comment,
                None => parent = document.children(first).next().unwrap(),
            }
        };
        document.detach(comment).unwrap();
        document.normalize();
        assert_eq!(
            to_markdown_with_options(&document, &options).unwrap(),
            expected,
            "{source:?}"
        );
        assert_round_trips_with(expected, &options);
    }
}

#[test]
fn clause_1_2_html_block_values_keep_what_the_parser_reads() {
    for (source, blank_lines, values, html) in [
        // The blank lines an unclosed block of kinds 1–5 takes are its content, as in cmark, and
        // its final line ending follows them, as a separator or the end of its container.
        ("<!-- c\n\n", false, vec!["<!-- c\n"], "<!-- c\n\n"),
        ("<pre>\n\n", false, vec!["<pre>\n"], "<pre>\n\n"),
        ("<!X\n  \n", false, vec!["<!X\n  "], "<!X\n  \n"),
        (
            "- <!-- c\n\n",
            false,
            vec!["<!-- c\n"],
            "<ul>\n<li>\n<!-- c\n\n</li>\n</ul>\n",
        ),
        // The blank lines that it takes at the end of an item make its list loose, as in cmark
        // (#285).
        (
            "- <pre>\n  a\n\n  \n- b",
            false,
            vec!["<pre>\na\n\n"],
            "<ul>\n<li>\n<pre>\na\n\n\n</li>\n<li>\n<p>b</p>\n</li>\n</ul>",
        ),
        // The spaces and tab before a block that does not start with a tab are kept.
        (
            "- a\n\n   \t<div>",
            false,
            vec![" \t<div>"],
            "<ul>\n<li>\n<p>a</p>\n \t<div>\n</li>\n</ul>",
        ),
        // A line after blank lines that continues the block keeps what is left of a tab its
        // containers took part of.
        (
            "- <div>\n\n\t<b>",
            true,
            vec!["<div>\n\n  <b>"],
            "<ul>\n<li>\n<div>\n\n  <b>\n</li>\n</ul>",
        ),
        (
            "> <div>\n>\n>\t<b>",
            true,
            vec!["<div>\n\n  <b>"],
            "<blockquote>\n<div>\n\n  <b>\n</blockquote>",
        ),
        // Text after blank lines ends the block before them, as in `CommonMark`.
        (
            "<div>\n    a\n\n  b",
            true,
            vec!["<div>\n    a"],
            "<div>\n    a\n<p>b</p>",
        ),
    ] {
        let mut options = Options::default();
        options.parse.html_block_blank_lines = blank_lines;
        options.compile.allow_dangerous_html = true;
        let document = Document::parse(source, &options.parse)
            .unwrap_or_else(|error| panic!("{:?}: {}", source, error));
        let found: Vec<_> = all(&document, |kind| {
            matches!(kind, EventKind::Html { block: true, .. })
        })
        .into_iter()
        .map(|id| {
            let EventKind::Html { value, .. } = &document.node(id).unwrap().kind else {
                unreachable!("the node is HTML");
            };
            value.resolve(document.source()).unwrap().to_owned()
        })
        .collect();
        assert_eq!(found, values, "{:?}", source);
        assert_eq!(to_html_with_options(source, &options), html, "{:?}", source);
        // Every byte of the source is in an event.
        let mut covered = vec![false; source.len()];
        for event in base_markdown::EventParser::new(source, &options.parse) {
            let event = event.unwrap();
            for byte in &mut covered[event.span.start..event.span.end] {
                *byte = true;
            }
        }
        assert!(
            covered.iter().all(|&byte| byte),
            "{:?}: {:?}",
            source,
            covered
        );
    }
}

#[test]
fn clause_1_2_an_html_block_is_one_block_construct() {
    // One block, by the start and end conditions the block parser reads it with, without its
    // final line ending (#213), with the indentation the parser keeps before it, and with no blank
    // line where its kind ends at one, or, as `html_block_blank_lines` continues it, a blank line
    // only before a line that starts HTML of kind 6 or 7, or of kinds 1–5 indented four columns or
    // more.
    let valid = [
        "<!-- a\n",
        "<!-- a\n\n",
        " \t<div>",
        "  \t<div>",
        "<div>\n    a\n\n      <b>",
        "<div>\n\n<p>",
        "<div>\n\n\n\t<p>\n\n    <!-- c -->",
        // A block of kinds 1–5 that continues one of kind 6 or 7 runs to its end condition, over
        // blank lines, or, where no line closes it, to the end of its container, and blank lines
        // it takes may end the block; a tab reaches four columns at some content columns only.
        "<div>\n\n    <!-- a\n\n    b -->\n  b -->\n\n<p>",
        "<div>\n\n    <pre>\n\n",
        "<div>\n\n  \t<!-- c -->",
        "<div>",
        "<div>\na",
        "   <div>",
        "<b>",
        "</b>",
        "<!-- a -->",
        "<!-- a\n\nb -->",
        "<!-- a",
        "<pre>\n\nx\n</pre>",
        "<script>",
        "<?p?>",
        "<!X>",
        "<![CDATA[\n\n]]>",
        "<div>\t<&>",
        // A tab is narrower after a container that leaves the line at a column other than a
        // tab stop, where these are indented no more than 3 columns (#275).
        "\t<div>",
        "\t <div>",
    ];
    // Indentation that spans at least four columns at every starting column.
    let indented = [
        "    <div>",
        "   \t<div>",
        " \t  <div>",
        "\t\t<div>",
        "  \t <div>",
    ];
    // Text, a tag the block parser does not start a block with, a blank
    // line that ends the block, a line after the one that closes it, and what the parser does not
    // store: CR, which it stores as LF, and NUL, which it stores as U+FFFD.
    let invalid = [
        "",
        " ",
        "\n",
        "abc",
        "<b> x",
        "<b>x</b>",
        "<div>\n\nb",
        "<!-- a -->\nb",
        "<pre></pre>\nb",
        "<div>\n    a\n\n  b",
        "<div>\n  a\n\nb",
        "<div>\n\n    b",
        "<div>\n\n",
        "<div>\n",
        "<div>\n\n<p>\n\n",
        "<div>\n\n<!-- c -->",
        "<div>\n\n   <pre>",
        "<div>\n\n    <!-- a -->\n\n",
        "<div>\n\n    <!-- a -->\n\nb",
        "<div>\r\na",
        "<div>\ra",
        "<div>\0",
    ];
    // The parser gives no block its final line ending, which is a separator, so an unclosed block
    // at the end of a quote reads back as itself (#213). The blank lines an unclosed block of
    // kinds 1–5 takes are its content, and stay in its value; at the end of an item, the blank
    // line written before what follows the list is one more (#191). With and without
    // `html_block_blank_lines`, a block of kind 6 or 7 ends before blank lines that no HTML
    // follows.
    let commonmark_blocks = blank_line_html_blocks();
    for (source, expected) in [
        ("<!-- a\n\n\n", vec!["<!-- a\n\n"]),
        ("> <!-- a\n>\n\nb\n", vec!["<!-- a\n"]),
        ("- <div>\n\n  b\n", vec!["<div>"]),
        ("<div>\n", vec!["<div>"]),
        ("<div>\n\n", vec!["<div>"]),
        ("- a\n\n   \t<div>", vec![" \t<div>"]),
    ] {
        for options in [&commonmark_blocks, &ParseOptions::default()] {
            let expected = expected.clone();
            let document = Document::parse(source, options).unwrap();
            let values: Vec<_> = all(&document, |kind| {
                matches!(kind, EventKind::Html { block: true, .. })
            })
            .into_iter()
            .map(|id| {
                let EventKind::Html { value, .. } = &document.node(id).unwrap().kind else {
                    unreachable!("the node is HTML");
                };
                value.resolve(document.source()).unwrap().to_owned()
            })
            .collect();
            assert_eq!(values, expected, "{:?} {:?}", source, options);
            match round_trip(document, &MarkdownOptions::default(), false) {
                Outcome::Pass => {}
                Outcome::Rejected | Outcome::Unwritable(_) => {
                    panic!("rejected {:?} {:?}", source, options)
                }
                Outcome::Fail(failure) => panic!(
                    "{} {:?} {:?}: {:?}\n{}\n{}",
                    failure.kind, source, options, failure.output, failure.before, failure.after
                ),
            }
        }
    }
    // Blank lines are read in kinds 6 and 7 with `html_block_blank_lines`.
    let options = ParseOptions {
        html_block_blank_lines: true,
        ..ParseOptions::default()
    };
    let mut document = Document::parse("<div>\n", &options).unwrap();
    let root = document.root();
    let block = first(&document, root);
    for value in valid {
        let mut edited = document.clone();
        edited.set_kind(block, html_block(value)).unwrap();
        edited.append_child(root, html_block(value)).unwrap();
        let mut builder = base_markdown::AstBuilder::with_options(options.clone());
        builder
            .consume(
                &mut document_of(vec![html_block(value)]).into_iter().map(Ok),
                usize::MAX,
            )
            .and_then(|_| builder.finish("").map(|_| ()))
            .unwrap_or_else(|error| panic!("{:?}: {:?}", value, error));
    }
    for value in invalid {
        assert_rejected(&mut document, StreamError::InvalidValue, |document| {
            document.set_kind(block, html_block(value))
        });
        assert_rejected(&mut document, StreamError::InvalidValue, |document| {
            document.append_child(root, html_block(value))
        });
        let mut builder = base_markdown::AstBuilder::with_options(options.clone());
        assert!(
            matches!(
                builder
                    .consume(
                        &mut document_of(vec![html_block(value)]).into_iter().map(Ok),
                        usize::MAX
                    )
                    .and_then(|_| builder.finish("").map(|_| ())),
                Err(StreamError::InvalidValue)
            ),
            "{:?}",
            value
        );
        let mut output = String::new();
        assert!(matches!(
            render_events(
                "",
                document_of(vec![html_block(value)]).into_iter().map(Ok),
                &CompileOptions::default(),
                &mut output,
            ),
            Err(StreamError::InvalidValue)
        ));
    }
    for value in indented {
        assert_rejected(&mut document, StreamError::InvalidValue, |document| {
            document.set_kind(block, html_block(value))
        });
        assert!(matches!(
            render_events(
                "",
                document_of(vec![html_block(value)]).into_iter().map(Ok),
                &CompileOptions::default(),
                &mut String::new()
            ),
            Err(StreamError::InvalidValue)
        ));
    }
}

#[test]
fn clause_1_2_values_have_the_form_the_parser_stores() {
    // No value holds NUL, which the parser stores as U+FFFD, and a raw value, written as it is,
    // holds no CR, which it stores as LF; normalizing rewrites neither, so both are rejected.
    let code_block = |value: &'static str, info: Option<&'static str>| EventKind::CodeBlock {
        value: Text::Literal(value),
        info: info.map(Text::Literal),
        fence: None,
        unclosed: false,
    };
    let code = |value: &'static str| EventKind::Code {
        value: Text::Literal(value),
        language: None,
    };
    let mut document = parse("a\n\n```\nb\n```\n");
    let root = document.root();
    let paragraph_id = first(&document, root);
    let text_id = first(&document, paragraph_id);
    let block = all(&document, |kind| {
        matches!(kind, EventKind::CodeBlock { .. })
    })[0];
    for (id, kind) in [
        (text_id, text("a\0")),
        (text_id, code("a\r")),
        (text_id, code("a\nb")),
        (text_id, code("\0")),
        (block, code_block("a\r\n", None)),
        (block, code_block("a\0\n", None)),
        (block, code_block("a\n", Some("x\0"))),
        (block, definition("a\0", "/u")),
        (block, definition("a", "/u\0")),
    ] {
        assert_rejected(&mut document, StreamError::InvalidValue, |document| {
            document.set_kind(id, kind)
        });
    }
    // A decoded value, which the writer encodes, holds CR, which reads back from `&#xD;`.
    let mut document = parse("a\n\n```x\nb\n```\n\n[l](/u \"t\")\n");
    let text_id = first(&document, first(&document, document.root()));
    document.set_kind(text_id, text("a\rb")).unwrap();
    let block = all(&document, |kind| {
        matches!(kind, EventKind::CodeBlock { .. })
    })[0];
    document
        .set_kind(block, code_block("b\n", Some("x\ry")))
        .unwrap();
    let link = find(&document, |kind| {
        matches!(kind, EventKind::Start(Tag::Link(_)))
    });
    document
        .set_kind(
            link,
            EventKind::Start(Tag::Link(Target::Resource {
                destination: Text::Literal("/u\r"),
                title: Some(Text::Literal("t\r")),
            })),
        )
        .unwrap();
    document.normalize();
    let output = to_markdown(&document).unwrap();
    assert_eq!(
        output,
        "a&#xD;b\n\n```x&#xD;y\nb\n```\n\n[l](</u&#xD;> \"t&#xD;\")\n"
    );
    assert!(matches!(
        round_trip(document, &MarkdownOptions::default(), false),
        Outcome::Pass
    ));
}

#[test]
fn clause_1_2_nul_in_a_label_still_binds() {
    // The parser stores NUL as U+FFFD in labels too, so a reference and its definition agree.
    let document = parse("[a\0b]\n\n[a\0b]: /u\n");
    assert_eq!(html(&document), "<p><a href=\"/u\">a\u{FFFD}b</a></p>\n");
    assert_round_trips("[a\0b]\n\n[a\0b]: /u\n");
}

#[test]
fn clause_3_3_titles_and_destinations_round_trip() {
    // A blank line, or whitespace after a line ending, in a title would end the paragraph or be
    // stripped, so it is encoded, and a destination starting with `<` is written in the `<…>`
    // form, as written raw it would be read as that form.
    let document = parse("[l](/u)\n\n[d]: /v\n\n[d]\n");
    let link = find(&document, |kind| {
        matches!(kind, EventKind::Start(Tag::Link(Target::Resource { .. })))
    });
    let definition_id = find(&document, is_definition);
    for (destination, title) in [
        ("/u", Some("a\n\nb")),
        ("/u", Some("a\n b")),
        ("/u", Some("a\n\tb")),
        ("<a>", None),
        ("<a", Some("t")),
    ] {
        let mut edited = document.clone();
        edited
            .set_kind(
                link,
                EventKind::Start(Tag::Link(Target::Resource {
                    destination: Text::Literal(destination),
                    title: title.map(Text::Literal),
                })),
            )
            .unwrap();
        edited
            .set_kind(
                definition_id,
                EventKind::Definition {
                    label: Text::Literal("d"),
                    destination: Text::Literal(destination),
                    title: title.map(Text::Literal),
                },
            )
            .unwrap();
        edited.normalize();
        let output = to_markdown(&edited).unwrap();
        assert!(
            matches!(
                round_trip(edited, &MarkdownOptions::default(), false),
                Outcome::Pass
            ),
            "{:?}",
            output
        );
    }
}

/// Every value the parser gives is valid, in the form it stores, under the options it parsed with, which the document records, in any container, with any line endings and with NUL, so a parsed document always rebuilds under them, and its values need no rewriting: a value holds no NUL, a raw value no CR, inline HTML no whitespace after a line ending, and an HTML block is one block construct. Each input is also parsed with random options, each extension on or off (#257).
#[test]
fn clause_1_2_parsed_values_are_valid() {
    let options = [
        ParseOptions::default(),
        ParseOptions {
            html_tag_namespaces: false,
            ..ParseOptions::default()
        },
        ParseOptions {
            html_block_blank_lines: false,
            ..ParseOptions::default()
        },
        ParseOptions {
            inline_code_info: false,
            ..ParseOptions::default()
        },
        {
            let mut options = Options::gfm().parse;
            options.frontmatter = true;
            options
        },
        ParseOptions::gfm(),
        Options::commonmark().parse,
    ];
    let samples = std::env::var("FUZZ_INPUTS")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(SAMPLES);
    // The samples and their random options are drawn in order, and then checked on a few threads.
    let mut cases = Vec::new();
    for (name, seed, generate) in CORPORA {
        let mut random = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        for _ in 0..samples {
            let mut source = generate(&mut random);
            // Frontmatter, which some options read.
            if random.below(8) == 0 {
                source.insert_str(0, random.pick(&["---\na: b\n---\n", "+++\nx = 1\n+++\n\n"]));
            }
            let random_options = [random.parse_options(), random.parse_options()];
            cases.push((name, source, random_options));
        }
    }
    // Each sample is parsed under every option, in one of its four variants in turn, or in all of
    // them where the sweeps run at their full size, as `cargo bake test:fuzz` runs them (#201): a
    // variant only changes line endings or inserts NUL, whatever the sample holds, and each
    // corpus, variant and option meets about 750 times.
    let every_variant = sweep::full();
    let indexed: Vec<_> = cases.iter().enumerate().collect();
    parallel::each(&indexed, |&(index, (name, source, random_options))| {
        let source = source.clone();
        {
            let mut options = options.to_vec();
            options.extend(random_options.iter().cloned());
            // NUL after each `<`, `` ` ``, `[` and space reaches HTML, code, labels and text.
            let mut nul = String::with_capacity(source.len() * 2);
            for character in source.chars() {
                nul.push(character);
                if matches!(character, '<' | '`' | '[' | ' ') {
                    nul.push('\0');
                }
            }
            let variants = [
                source.replace('\n', "\r\n"),
                source.replace('\n', "\r"),
                nul,
                source,
            ];
            let variants = if every_variant {
                &variants[..]
            } else {
                &variants[index % variants.len()..][..1]
            };
            for source in variants {
                for options in &options {
                    let document =
                        Document::parse(source.as_str(), options).unwrap_or_else(|error| {
                            panic!("{} {:?} {:?}: {}", name, source, options, error)
                        });
                    assert_eq!(document.parse_options(), options);
                    let mut builder = base_markdown::AstBuilder::with_options(options.clone());
                    builder
                        .consume(&mut document.events(), usize::MAX)
                        .and_then(|_| builder.finish(document.source()).map(|_| ()))
                        .unwrap_or_else(|error| panic!("{} {:?}: {}", name, source, error));
                }
            }
        }
    });
}

#[test]
fn clause_1_3_valid_shapes_need_not_be_normalized() {
    let mut document = parse("a\n");
    let root = document.root();
    let paragraph_id = first(&document, root);
    // Adjacent text, empty text, an empty paragraph and a link in a link are valid.
    document.append_child(paragraph_id, text("b")).unwrap();
    document.append_child(paragraph_id, text("")).unwrap();
    let outer = document
        .append_child(
            paragraph_id,
            EventKind::Start(Tag::Link(Target::Resource {
                destination: Text::Literal("/o"),
                title: None,
            })),
        )
        .unwrap();
    let inner = document
        .append_child(
            outer,
            EventKind::Start(Tag::Link(Target::Resource {
                destination: Text::Literal("/i"),
                title: None,
            })),
        )
        .unwrap();
    document.append_child(inner, text("in")).unwrap();
    document.append_child(root, paragraph()).unwrap();
    assert!(!document.is_normalized());
    assert_eq!(
        html(&document),
        "<p>ab<a href=\"/o\"><a href=\"/i\">in</a></a></p>\n<p></p>"
    );
    document.normalize();
    assert!(document.is_normalized());
    assert_eq!(html(&document), "<p>ab<a href=\"/o\">in</a></p>");
}

#[test]
fn clause_1_4_values_are_source_ranges_with_lf_line_endings() {
    let source = "```\r\na\r\n```\r\n\r\nb\r\nc\r\n";
    let mut document = parse(source);
    let text_id = find(&document, |kind| matches!(kind, EventKind::Text(_)));
    let value = format!("{}!", document.text_content(text_id));
    document.set_text(text_id, value).unwrap();
    assert_eq!(document.source(), source, "the source stays immutable");
    let output = to_markdown(&document).unwrap();
    assert!(!output.contains('\r'));
    assert_eq!(output, "```\na\n```\n\nb!\nc\n");
}

/// Options that read everything the default options read, and inline code languages,
/// namespaced tags and blank lines in HTML blocks, which they enable too.
fn permissive() -> ParseOptions {
    ParseOptions {
        inline_code_info: true,
        html_tag_namespaces: true,
        html_block_blank_lines: true,
        ..ParseOptions::default()
    }
}

/// A document is valid under the options it records, which `Document::parse` records: a node of a
/// construct that they turn off, or a value that only other options read, is invalid, so
/// `set_parse_options` rejects options that do not read what the document holds, changing
/// nothing, and records those that do (#257).
#[test]
fn clause_1_2_values_are_valid_under_the_documents_options() {
    type Change = fn(&mut ParseOptions);
    let rejected: &[(&str, ParseOptions, Change)] = &[
        ("---\na: b\n---\n", permissive(), |o| o.frontmatter = false),
        ("- [x] a\n", permissive(), |o| o.task_list_item = false),
        ("~~a~~\n", permissive(), |o| {
            o.strikethrough = base_markdown::Strikethrough::Off
        }),
        ("| a |\n| - |\n", permissive(), |o| o.table = false),
        ("[^a]: b\n", permissive(), |o| o.footnote = false),
        ("a[^1]\n\n[^1]: b\n", permissive(), |o| o.footnote = false),
        ("c:`a`\n", permissive(), |o| o.inline_code_info = false),
        ("<a:b>\n", permissive(), |o| o.html_tag_namespaces = false),
        ("a <a:b>\n", permissive(), |o| o.html_tag_namespaces = false),
        // Blank lines in a block of kind 6 or 7.
        ("<div>\n  a\n\n  <b>\n", permissive(), |o| {
            o.html_block_blank_lines = false
        }),
    ];
    for (source, options, change) in rejected {
        let mut document = Document::parse(*source, options).unwrap();
        let mut other = options.clone();
        change(&mut other);
        assert_ne!(&other, options, "{:?}", source);
        assert_rejected(&mut document, StreamError::InvalidValue, |document| {
            document.set_parse_options(other.clone())
        });
        assert_eq!(document.parse_options(), options);
        // Detached nodes are valid under the options too.
        let first = first(&document, document.root());
        document.detach(first).unwrap();
        assert_rejected(&mut document, StreamError::InvalidValue, |document| {
            document.set_parse_options(other.clone())
        });
        // A document built under them rejects the same.
        let mut builder = base_markdown::AstBuilder::with_options(other.clone());
        let built = builder
            .consume(
                &mut Document::parse(*source, options).unwrap().events(),
                usize::MAX,
            )
            .and_then(|_| builder.finish(*source).map(|_| ()));
        assert!(
            matches!(built, Err(StreamError::InvalidValue)),
            "{:?}: {:?}",
            source,
            built
        );
    }
    // A footnote call is checked alone: a call without a definition, which a document builds,
    // rejects options without footnotes, attached and detached in its paragraph, as detached
    // nodes are checked too.
    let mut document = built_paragraph(vec![
        EventKind::Text(Text::Literal("a")),
        EventKind::FootnoteReference {
            identifier: Text::Literal("1"),
            label: None,
        },
    ]);
    assert!(!document
        .nodes()
        .iter()
        .any(|node| matches!(node.kind, EventKind::Start(Tag::FootnoteDefinition { .. }))));
    let call = find(&document, |kind| {
        matches!(kind, EventKind::FootnoteReference { .. })
    });
    let other = ParseOptions {
        footnote: false,
        ..ParseOptions::default()
    };
    assert_rejected(&mut document, StreamError::InvalidValue, |document| {
        document.set_parse_options(other.clone())
    });
    let paragraph = document.node(call).unwrap().parent().unwrap();
    document.detach(paragraph).unwrap();
    assert_rejected(&mut document, StreamError::InvalidValue, |document| {
        document.set_parse_options(other.clone())
    });
    // Without the call, they are accepted.
    let mut document = built_paragraph(vec![EventKind::Text(Text::Literal("a"))]);
    document.set_parse_options(other).unwrap();
    // A bare link can always be written explicitly or in angle brackets.
    let accepted: &[(&str, Change)] = &[
        ("www.a.com\n", |o| o.autolink_literal = false),
        ("<http://a>\n", |o| o.autolink_literal = false),
        ("[a](/b)\n", |o| o.footnote = false),
    ];
    for (source, change) in accepted {
        let mut document = Document::parse(*source, &permissive()).unwrap();
        let mut other = permissive();
        change(&mut other);
        document
            .set_parse_options(other.clone())
            .unwrap_or_else(|error| panic!("{:?}: {:?}", source, error));
        assert_eq!(document.parse_options(), &other);
    }
    // Every edit checks against the options: those without `html_tag_namespaces`, such as the
    // `gfm()` ones, read no namespaced tag, and the default ones read one. No options read an
    // angle autolink as inline HTML.
    for options in [ParseOptions::gfm(), ParseOptions::default()] {
        let mut document = Document::parse("a <b>\n", &options).unwrap();
        let paragraph = first(&document, document.root());
        let html = find(&document, |kind| matches!(kind, EventKind::Html { .. }));
        if options.html_tag_namespaces {
            document.set_kind(html, inline_html("<a:b>")).unwrap();
        } else {
            assert_rejected(&mut document, StreamError::InvalidValue, |document| {
                document.set_kind(html, inline_html("<a:b>"))
            });
        }
        for autolink in ["<tel:123>", "<a@b.c>", "<http://a>", "<mailto:a@b.c>"] {
            assert_rejected(&mut document, StreamError::InvalidValue, |document| {
                document.append_child(paragraph, inline_html(autolink))
            });
        }
    }
    // A renderer accepts namespaced tags, but an angle autolink is never inline HTML.
    let render = |value| {
        render_events(
            "",
            paragraph_of(inline_html(value)).into_iter().map(Ok),
            &CompileOptions::default(),
            &mut String::new(),
        )
    };
    render("<a:b>").unwrap();
    assert!(matches!(
        render("<tel:123>"),
        Err(StreamError::InvalidValue)
    ));
}

/// A heading of level 3 to 6 holds no soft or hard break at any depth, as only an ATX
/// heading gives those levels and it is one line (#217, #257).
#[test]
fn clause_1_2_no_break_in_a_heading_of_one_line() {
    let breaks = [
        EventKind::SoftBreak(Text::Literal("\n")),
        EventKind::HardBreak,
    ];
    let mut document = parse("### h *e*\n\nb\nc\n=\n");
    let heading = first(&document, document.root());
    let emphasis = find(&document, |kind| {
        matches!(kind, EventKind::Start(Tag::Emphasis))
    });
    let setext = all(&document, |kind| {
        matches!(kind, EventKind::Start(Tag::Heading(_)))
    })[1];
    for kind in &breaks {
        for parent in [heading, emphasis] {
            assert_rejected(&mut document, StreamError::InvalidNesting, |document| {
                document.append_child(parent, kind.clone())
            });
        }
        let mut builder = base_markdown::AstBuilder::new();
        let mut events: Vec<_> = document_of(vec![EventKind::Start(Tag::Heading(3))]);
        events.insert(
            2,
            Event {
                kind: kind.clone(),
                span: 0..0,
            },
        );
        events.insert(
            3,
            Event {
                kind: EventKind::End(TagKind::Heading),
                span: 0..0,
            },
        );
        events.remove(1);
        events.insert(
            1,
            Event {
                kind: EventKind::Start(Tag::Heading(3)),
                span: 0..0,
            },
        );
        let built = builder
            .consume(&mut events.clone().into_iter().map(Ok), usize::MAX)
            .and_then(|_| builder.finish("").map(|_| ()));
        assert!(
            matches!(built, Err(StreamError::InvalidNesting)),
            "{:?}",
            built
        );
        let mut output = String::new();
        assert!(matches!(
            render_events(
                "",
                events.into_iter().map(Ok),
                &CompileOptions::default(),
                &mut output
            ),
            Err(StreamError::InvalidNesting)
        ));
    }
    // A setext heading holds its break, and keeps it at level 2, but not at level 3.
    document
        .set_kind(setext, EventKind::Start(Tag::Heading(2)))
        .unwrap();
    assert_rejected(&mut document, StreamError::InvalidNesting, |document| {
        document.set_kind(setext, EventKind::Start(Tag::Heading(3)))
    });
    // A fragment is read into the heading as written there.
    assert_rejected(&mut document, StreamError::InvalidNesting, |document| {
        document.parse_children(heading, "a\nb")
    });
    assert_rejected(&mut document, StreamError::InvalidNesting, |document| {
        document.parse_children(emphasis, "a\\\nb")
    });
    document.parse_children(setext, "a\\\nb").unwrap();
    document.parse_children(heading, "a *b*").unwrap();
    document
        .set_parse_options(ParseOptions::commonmark())
        .unwrap();
}

/// A copy is checked against this document's options, which it is not converted to: a construct
/// that they turn off is rejected, a reference bound in the source becomes a resource, which they
/// must read, and one that nothing binds becomes text, which any options read (6.3, #257).
#[test]
fn clause_6_3_copies_are_checked_against_this_documents_options() {
    let gfm = ParseOptions::gfm();
    let commonmark = ParseOptions::commonmark();
    let insert = |document: &mut Document<&str>, source: &Document<&str>, shift: i8| {
        let root = document.root();
        let options = InsertOptions {
            heading_shift: shift,
            ..InsertOptions::default()
        };
        document
            .insert_from(root, None, source, source.children(source.root()), &options)
            .map(|_| ())
    };
    let mut document = Document::parse("a\n", &commonmark).unwrap();
    let source = Document::parse("~~a~~ [^1]\n\n[^1]: b\n", &gfm).unwrap();
    assert_rejected(&mut document, StreamError::InvalidValue, |document| {
        insert(document, &source, 0)
    });
    // A call that nothing binds is text.
    let mut source = Document::parse("a [^1]\n\n[^1]: b\n", &gfm).unwrap();
    let definition = find(&source, |kind| {
        matches!(kind, EventKind::Start(Tag::FootnoteDefinition { .. }))
    });
    source.detach(definition).unwrap();
    insert(&mut document, &source, 0).unwrap();
    // A bound reference becomes a resource under every preset.
    let source = Document::parse("[a]\n\n[a]: /u\n", &gfm).unwrap();
    let mut other = Document::parse("a\n", &commonmark).unwrap();
    // One that nothing binds becomes text.
    let mut unbound = source.clone();
    let definition = find(&unbound, |kind| {
        matches!(kind, EventKind::Definition { .. })
    });
    unbound.detach(definition).unwrap();
    insert(&mut other, &unbound, 0).unwrap();
    insert(&mut other, &source, 0).unwrap();
    let source = Document::parse("![a]\n\n[a]: /u\n", &gfm).unwrap();
    insert(&mut other, &source, 0).unwrap();
    // A shifted heading holds a break only at levels 1 and 2.
    let source = Document::parse("# a\n", &gfm).unwrap();
    insert(&mut other, &source, 1).unwrap();
    insert(&mut other, &source, 2).unwrap();
    let mut same = Document::parse("a\n", &gfm).unwrap();
    let source = Document::parse("a\nb\n-\n", &gfm).unwrap();
    insert(&mut same, &source, 0).unwrap();
    assert_rejected(&mut same, StreamError::InvalidNesting, |document| {
        insert(document, &source, 1)
    });
}

// 2. Names and bindings.

#[test]
fn clause_2_1_references_store_names_and_follow_edits() {
    let mut document = parse("[a]\n\n[a]: /1\n");
    let link = find(&document, |kind| {
        matches!(kind, EventKind::Start(Tag::Link(_)))
    });
    let EventKind::Start(Tag::Link(Target::Reference(reference))) =
        &document.node(link).unwrap().kind
    else {
        panic!("a reference stores its kind and label");
    };
    assert_eq!(reference.kind, ReferenceKind::Shortcut);
    let definition_id = find(&document, is_definition);
    document
        .set_kind(definition_id, definition("a", "/2"))
        .unwrap();
    assert_eq!(document.destination(link).unwrap().0, "/2");
    assert_eq!(html(&document), "<p><a href=\"/2\">a</a></p>\n");
}

#[test]
fn clause_2_2_the_first_definition_binds() {
    let document = parse("[A]\n\n[a]: /1\n[A]: /2\n");
    let link = find(&document, |kind| {
        matches!(kind, EventKind::Start(Tag::Link(_)))
    });
    assert_eq!(document.destination(link).unwrap().0, "/1");
}

#[test]
fn clause_2_2_the_first_footnote_definition_to_end_binds() {
    let source = "x[^a]\n\n[^a]: outer\n\n    [^a]: inner\n";
    let rendered = html(&parse(source));
    assert!(rendered.contains("inner"), "{}", rendered);
    assert!(!rendered.contains("outer"), "{}", rendered);
    let mut document = parse(source);
    document.normalize();
    assert_eq!(html(&document), rendered);
    assert!(!to_markdown(&document).unwrap().contains("outer"));
}

#[test]
fn clause_2_3_copies_are_accepted_and_render_nothing() {
    let with_copy = parse("[a]\n\n[a]: /1\n\n[a]: /2\n\n[^n]\n\n[^n]: one\n\n[^n]: two\n");
    assert_eq!(all(&with_copy, is_definition).len(), 4);
    let without = parse("[a]\n\n[a]: /1\n\n[^n]\n\n[^n]: one\n");
    assert_eq!(html(&with_copy), html(&without));
    let mut builder = base_markdown::AstBuilder::new();
    builder
        .consume(&mut with_copy.events(), usize::MAX)
        .unwrap();
    let built = builder.finish(with_copy.source()).unwrap();
    assert_eq!(all(&built, is_definition).len(), 4);
    assert_eq!(html(&built), html(&without));
}

fn note(identifier: &'static str, label: &'static str) -> EventKind<'static> {
    EventKind::Start(Tag::FootnoteDefinition {
        identifier: Text::Literal(identifier),
        label: Some(Text::Literal(label)),
    })
}

/// The definitions and footnote definitions that normalizing would remove as copies.
fn copies<S: AsRef<str> + Clone>(document: &Document<S>) -> usize {
    let mut normalized = document.clone();
    normalized.normalize();
    all(document, is_definition).len() - all(&normalized, is_definition).len()
}

#[test]
fn clause_2_4_no_edit_adds_a_copy_to_the_attached_document() {
    let mut document = parse(
        "[a]: /1\n\n[b]: /3\n\n[^n]: one\n\n[^m]: two\n\nx [^n] [^m]\n\n> q\n\n- [z]: /1\n\n  [z]: /2\n",
    );
    let root = document.root();
    let quote = find(&document, |kind| {
        matches!(kind, EventKind::Start(Tag::BlockQuote))
    });
    let definitions = all(&document, is_definition);
    // append_child, of a definition and of a footnote definition.
    assert_rejected(&mut document, StreamError::InvalidValue, |document| {
        document.append_child(root, definition("A", "/2"))
    });
    assert_rejected(&mut document, StreamError::InvalidValue, |document| {
        document.append_child(quote, note("N", "n"))
    });
    // set_kind, giving a definition a label that another has.
    assert_rejected(&mut document, StreamError::InvalidValue, |document| {
        document.set_kind(definitions[1], definition("A", "/3"))
    });
    assert_rejected(&mut document, StreamError::InvalidValue, |document| {
        document.set_kind(definitions[3], note("N", "n"))
    });
    // parse_children, of a label defined outside the replaced children, or defined twice.
    for fragment in [
        "[a]: /2\n",
        "[^n]: two\n",
        "[c]: /1\n\n[c]: /2\n",
        "[^c]: 1\n\n[^c]: 2\n",
    ] {
        assert_rejected(&mut document, StreamError::InvalidValue, |document| {
            document.parse_children(quote, fragment)
        });
    }
    // attach, of a detached tree that defines what the document defines, or holds a copy, which
    // a subtree that held one detaches as.
    for fragment in ["[a]: /2\n", "[^n]: two\n"] {
        let tree = document
            .append_child(root, EventKind::Start(Tag::BlockQuote))
            .unwrap();
        document.detach(tree).unwrap();
        document.parse_children(tree, fragment).unwrap();
        assert_rejected(&mut document, StreamError::InvalidValue, |document| {
            document.attach(root, tree, None)
        });
    }
    let list = find(&document, |kind| {
        matches!(kind, EventKind::Start(Tag::List { .. }))
    });
    document.detach(list).unwrap();
    assert_rejected(&mut document, StreamError::InvalidValue, |document| {
        document.attach(root, list, None)
    });
    // insert_from and replace_heading_section copy no link reference definition, and relabel a
    // footnote definition or, under Reject, reject it.
    let source = parse("s [r][a] [^n]\n\n[a]: /9\n\n[^n]: other\n");
    assert_rejected(&mut document, StreamError::InvalidValue, |document| {
        document.insert_from(
            root,
            None,
            &source,
            source.children(source.root()),
            &InsertOptions {
                footnotes: FootnotePolicy::Reject,
                ..InsertOptions::default()
            },
        )
    });
    document
        .insert_from(
            root,
            None,
            &source,
            source.children(source.root()),
            &InsertOptions::default(),
        )
        .unwrap();
    assert_eq!(copies(&document), 0);
    let mut sectioned = parse("[a]: /1\n\nx [^n]\n\n[^n]: one\n\n# h\n\ny\n");
    let root = sectioned.root();
    let heading = sectioned
        .children(root)
        .position(|id| {
            matches!(
                sectioned.node(id).unwrap().kind,
                EventKind::Start(Tag::Heading(_))
            )
        })
        .unwrap();
    let replacement = parse("# r\n\n[a]: /2\n\n[^n]\n\n[^n]: three\n");
    assert!(sectioned
        .replace_heading_section(root, heading, &replacement, true, true)
        .unwrap());
    assert_eq!(copies(&sectioned), 0);
}

#[test]
fn clause_2_4_no_edit_adds_a_copy_to_a_detached_tree() {
    let mut document = parse("> [a]: /1\n>\n> [^n]: one\n>\n> x [^n]\n>\n> > q\n\n[b]: /2\n");
    let root = document.root();
    let tree = first(&document, root);
    document.detach(tree).unwrap();
    let quote = document
        .descendants(tree)
        .skip(1)
        .find(|&id| {
            matches!(
                document.node(id).unwrap().kind,
                EventKind::Start(Tag::BlockQuote)
            )
        })
        .unwrap();
    let definitions: Vec<NodeId> = document
        .descendants(tree)
        .filter(|&id| is_definition(&document.node(id).unwrap().kind))
        .collect();
    // append_child, set_kind and parse_children, as into the attached document.
    assert_rejected(&mut document, StreamError::InvalidValue, |document| {
        document.append_child(tree, definition("A", "/2"))
    });
    assert_rejected(&mut document, StreamError::InvalidValue, |document| {
        document.append_child(quote, note("N", "n"))
    });
    let other = document.append_child(quote, definition("C", "/3")).unwrap();
    assert_rejected(&mut document, StreamError::InvalidValue, |document| {
        document.set_kind(other, definition("A", "/3"))
    });
    for fragment in ["[a]: /2\n", "[^n]: two\n", "[c]: /1\n\n[c]: /2\n"] {
        assert_rejected(&mut document, StreamError::InvalidValue, |document| {
            document.parse_children(quote, fragment)
        });
    }
    // attach, from another tree, of what the tree defines, which the attached document's own
    // definition of a label does not stop.
    let b = find(&document, is_definition);
    let one = document.append_child(root, definition("A", "/4")).unwrap();
    document.detach(one).unwrap();
    assert_rejected(&mut document, StreamError::InvalidValue, |document| {
        document.attach(quote, one, None)
    });
    document.attach(quote, b, None).unwrap();
    assert_eq!(document.destination(definitions[0]), None);
    // A tree that a subtree holding a copy was detached as keeps the copy, which binds nothing,
    // and its binding cannot move within it, as for the attached document.
    let mut document = parse("> [a]: /1\n>\n> > q\n>\n> [a]: /2\n>\n> [a]\n");
    let tree = first(&document, document.root());
    document.detach(tree).unwrap();
    let inner = document
        .descendants(tree)
        .skip(1)
        .find(|&id| {
            matches!(
                document.node(id).unwrap().kind,
                EventKind::Start(Tag::BlockQuote)
            )
        })
        .unwrap();
    let binding = document
        .descendants(tree)
        .find(|&id| is_definition(&document.node(id).unwrap().kind))
        .unwrap();
    let link = document
        .descendants(tree)
        .find(|&id| {
            matches!(
                document.node(id).unwrap().kind,
                EventKind::Start(Tag::Link(_))
            )
        })
        .unwrap();
    assert_eq!(document.destination(link).unwrap().0, "/1");
    assert_rejected(&mut document, StreamError::InvalidValue, |document| {
        document.attach(inner, binding, None)
    });
    // Detached on its own, it unbinds, and the copy binds.
    document.detach(binding).unwrap();
    assert_eq!(document.destination(link).unwrap().0, "/2");
}

#[test]
fn clause_2_4_a_detached_copy_cannot_be_attached() {
    let mut document = parse("[a]: /1\n\n[a]: /2\n");
    let root = document.root();
    let copy = all(&document, is_definition)[1];
    document.detach(copy).unwrap();
    assert_rejected(&mut document, StreamError::InvalidValue, |document| {
        document.attach(root, copy, None)
    });
    // The only definition of a label can be detached and attached again.
    let mut document = parse("[a]: /1\n\nx\n");
    let root = document.root();
    let only = find(&document, is_definition);
    document.detach(only).unwrap();
    document.attach(root, only, None).unwrap();
}

#[test]
fn clause_2_4_a_definition_whose_label_has_a_copy_cannot_move() {
    let mut document = parse("[a]: /1\n\n> q\n\n[a]: /2\n");
    let quote = find(&document, |kind| {
        matches!(kind, EventKind::Start(Tag::BlockQuote))
    });
    let binding = find(&document, is_definition);
    assert_rejected(&mut document, StreamError::InvalidValue, |document| {
        document.attach(quote, binding, None)
    });
    document.normalize();
    let binding = find(&document, is_definition);
    document.attach(quote, binding, None).unwrap();
}

#[test]
fn clause_2_5_unbound_references_render_as_text_until_normalized() {
    let mut document = parse("x [a] y\n\n[a]: /u\n");
    let definition_id = find(&document, is_definition);
    document.detach(definition_id).unwrap();
    assert_eq!(html(&document), "<p>x [a] y</p>\n");
    assert!(!document.is_normalized());
    document.normalize();
    assert!(document.is_normalized());
    assert_eq!(html(&document), "<p>x [a] y</p>\n");
    let paragraph_id = first(&document, document.root());
    assert_eq!(document.children(paragraph_id).count(), 1, "one text");
    assert_eq!(to_markdown(&document).unwrap(), "x \\[a] y\n");
}

// 3. Normalize.

#[test]
fn clause_3_1_normalize_covers_detached_trees() {
    let mut document = parse("a\n\nb\n");
    let second = all(&document, is_paragraph)[1];
    document.detach(second).unwrap();
    document.append_child(second, text("c")).unwrap();
    document
        .append_child(second, EventKind::Start(Tag::Emphasis))
        .unwrap();
    assert!(!document.is_normalized());
    document.normalize();
    assert!(document.is_normalized());
    assert_eq!(document.children(second).count(), 1);
    assert_eq!(
        to_markdown_node(&document, second, &MarkdownOptions::default()).unwrap(),
        "bc\n"
    );
}

#[test]
fn clause_3_1_unbound_references_become_text_before_joining() {
    let mut document = parse("[a]: /u\n\nx [a][b] *y*\n");
    let definition_id = find(&document, is_definition);
    document.detach(definition_id).unwrap();
    document.normalize();
    let paragraph_id = first(&document, document.root());
    let kinds: Vec<_> = document
        .children(paragraph_id)
        .map(|id| core::mem::discriminant(&document.node(id).unwrap().kind))
        .collect();
    assert_eq!(kinds.len(), 2, "one text, then emphasis");
    assert_eq!(html(&document), "<p>x [a][b] <em>y</em></p>\n");
}

#[test]
fn clause_3_1_a_reference_that_roots_a_detached_tree_stays_a_reference() {
    let mut document = parse("x\n");
    let paragraph_id = first(&document, document.root());
    let link = document
        .append_child(
            paragraph_id,
            EventKind::Start(Tag::Link(Target::Reference(Box::new(Reference {
                kind: ReferenceKind::Shortcut,
                label: Text::Literal("a"),
            })))),
        )
        .unwrap();
    document.append_child(link, text("a")).unwrap();
    let call = document
        .append_child(
            paragraph_id,
            EventKind::FootnoteReference {
                identifier: Text::Literal("N"),
                label: Some(Text::Literal("n")),
            },
        )
        .unwrap();
    document.detach(link).unwrap();
    document.detach(call).unwrap();
    document.normalize();
    assert!(document.is_normalized());
    assert!(matches!(
        document.node(link).unwrap().kind,
        EventKind::Start(Tag::Link(Target::Reference(_)))
    ));
    assert!(matches!(
        document.node(call).unwrap().kind,
        EventKind::FootnoteReference { .. }
    ));
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn clause_3_1_normalize_is_linear() {
    assert_linear("normalize", 400, |size| {
        let source = "a\\*b *c* _d_ [e][f] [^g]\n\n- h\n\n  [f]: /i\n".repeat(size);
        let mut document = Document::parse(source, &ParseOptions::default()).unwrap();
        timed(|| document.normalize())
    });
}

#[test]
fn clause_3_2_normalize_is_idempotent() {
    each_input_map(|name, source, index| {
        let mut document = normalized_input(index).clone();
        assert!(document.is_normalized(), "{} {:?}", name, source);
        let once = snapshot(&document);
        document.normalize();
        assert_eq!(snapshot(&document), once, "{} {:?}", name, source);
    });
}

/// Make one edit of a random kind at random nodes, which may fail.
fn random_edit(document: &mut Document<&str>, random: &mut Random) {
    let ids: Vec<NodeId> = document.descendants(document.root()).collect();
    let pick = |random: &mut Random| ids[random.below(ids.len())];
    let (id, other) = (pick(random), pick(random));
    let leaves = [
        text("*a* "),
        text(""),
        EventKind::Start(Tag::Emphasis),
        paragraph(),
        EventKind::SoftBreak(Text::Literal("\n")),
        EventKind::HardBreak,
        definition("X", "/x"),
    ];
    let fragments = [
        "a *b*",
        "- c\n- d\n",
        "[x]: /y\n",
        "> e\n\n[^f]: g\n",
        "h [x] [^f]",
    ];
    let _ = match random.below(6) {
        0 => document.detach(id),
        1 => document
            .detach(id)
            .and_then(|()| document.attach(other, id, None).map(|_| ())),
        2 => document
            .append_child(id, leaves[random.below(leaves.len())].clone())
            .map(|_| ()),
        3 => document.set_kind(id, text("b")),
        4 => document.extract_children(id).map(|_| ()),
        _ => document
            .parse_children(id, fragments[random.below(fragments.len())])
            .map(|_| ()),
    };
}

#[test]
fn clause_3_2_normalize_is_idempotent_after_edits() {
    // Each input's edits draw on a generator of their own, seeded by the input's corpus and its
    // place in it, so that each input gets the same edits whatever the number of samples.
    let samples = INPUTS.len() / CORPORA.len();
    each_input_map(|name, source, index| {
        let (corpus, place) = (index / samples, index % samples);
        let seed = (corpus as u64) << 32 | place as u64;
        let mut random = Random((0x5EED_5EED ^ seed).wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let mut document = parse(source);
        for _ in 0..4 {
            random_edit(&mut document, &mut random);
        }
        document.normalize();
        assert!(document.is_normalized(), "{} {:?}", name, source);
        let once = snapshot(&document);
        document.normalize();
        assert_eq!(snapshot(&document), once, "{} {:?}", name, source);
    });
}

#[test]
fn clause_3_2_is_normalized_is_whether_normalize_changes_anything() {
    for source in ["a\\*b\n", "*a*_b_\n", "**a**__b__\n", "[a]: /1\n[a]: /2\n"] {
        let mut document = parse(source);
        assert!(!document.is_normalized(), "{:?}", source);
        let before = snapshot(&document);
        document.normalize();
        assert_ne!(snapshot(&document), before, "{:?}", source);
    }
    let mut document = parse("a *b*\n");
    assert!(document.is_normalized());
    let before = snapshot(&document);
    document.normalize();
    assert_eq!(snapshot(&document), before);
}

const ROUND_TRIP_SAMPLES: [&str; 12] = [
    "# Title\n\nSome *emphasis*, **strong**, ~~deleted~~ and `code`.\n",
    "- a\n- b\n  - c\n\n1. d\n2. e\n",
    "- [ ] task\n- [x] done\n",
    "> quote\n> > nested\n",
    "| a | b |\n| :- | -: |\n| c | d |\n",
    "[full][r], [collapsed][], [r], ![image][r]\n\n[r]: /u \"t\"\n",
    "note[^n]\n\n[^n]: body\n",
    "```rust\nfn main() {}\n```\n\n    indented\n",
    "<div>\nhtml\n</div>\n\ninline <b>html</b>\n",
    "line  \nbreak\\\nescape \\* &amp; &#x20;\n",
    "---\ntitle: x\n---\n\ntext\n",
    "Setext\n===\n\n***\n",
];

#[test]
fn clause_3_3_normalize_round_trips() {
    let underscore = MarkdownOptions {
        emphasis: '_',
        strong: '_',
        ..MarkdownOptions::default()
    };
    for source in ROUND_TRIP_SAMPLES
        .iter()
        .chain(&["x[^a]\n\n[^a]: z\n\n- p\n  [^a]: y\n  2. q\n"])
    {
        for options in [&MarkdownOptions::default(), &underscore] {
            assert_round_trips_with(source, options);
        }
    }
}

/// A paragraph of `kinds`, built rather than parsed.
fn built_paragraph(kinds: Vec<EventKind<'static>>) -> Document<&'static str> {
    let mut events = vec![
        EventKind::Start(Tag::Document {
            line_ending: None,
            frontmatter: None,
        }),
        EventKind::Start(Tag::Paragraph),
    ];
    events.extend(kinds);
    events.extend([
        EventKind::End(TagKind::Paragraph),
        EventKind::End(TagKind::Document),
    ]);
    let mut builder = base_markdown::AstBuilder::new();
    builder
        .consume(
            &mut events
                .into_iter()
                .map(|kind| Ok(Event { kind, span: 0..0 })),
            usize::MAX,
        )
        .unwrap();
    builder.finish("").unwrap()
}

/// A built hard break may be followed by a soft break, which is the line ending the parser keeps after one, or not, and both are written as one break and compare equal; the HTML of each but that line ending is the same as what it reads back as. A text that starts with a line ending after a hard break is no soft break, is encoded and stays.
#[test]
fn clause_3_3_a_soft_break_after_a_built_hard_break_is_its_line_ending() {
    let soft = || EventKind::SoftBreak(Text::Literal("\n"));
    let shapes = [
        (vec![EventKind::HardBreak, soft(), text("~")], "\\\n\\~\n"),
        (vec![EventKind::HardBreak, text("~")], "\\\n\\~\n"),
        // A second soft break is a line ending of its own, kept encoded.
        (
            vec![EventKind::HardBreak, soft(), soft(), text("~")],
            "\\\n&#xA;\\~\n",
        ),
        (
            vec![
                EventKind::Start(Tag::Delete),
                EventKind::HardBreak,
                EventKind::End(TagKind::Delete),
                soft(),
                text("~"),
            ],
            "\\\n\\~\n",
        ),
        (
            vec![
                EventKind::HardBreak,
                EventKind::Start(Tag::Strong),
                soft(),
                EventKind::End(TagKind::Strong),
                text("&*"),
            ],
            "\\\n&\\*\n",
        ),
        (
            vec![
                EventKind::HardBreak,
                EventKind::Start(Tag::Emphasis),
                soft(),
                text("~"),
                EventKind::End(TagKind::Emphasis),
            ],
            "\\\n*\\~*\n",
        ),
        (vec![EventKind::HardBreak, text("\n~")], "\\\n&#xA;\\~\n"),
    ];
    for (kinds, written) in shapes {
        let document = built_paragraph(kinds);
        let mut normalized = document.clone();
        normalized.normalize();
        assert_eq!(to_markdown(&normalized).unwrap(), written);
        let read = parse(written);
        assert_eq!(round_trip::html(&normalized), round_trip::html(&read));
        assert!(
            matches!(
                round_trip(document, &MarkdownOptions::default(), true),
                Outcome::Pass
            ),
            "{:?}",
            written
        );
    }
    // Only the soft break is left out, not a line ending that text holds.
    assert_eq!(
        round_trip::html(&built_paragraph(vec![EventKind::HardBreak, text("\n~")])),
        "<p><br />\n~</p>"
    );
}

#[test]
fn clause_3_3_a_dash_rule_round_trips() {
    let options = MarkdownOptions {
        rule: '-',
        ..MarkdownOptions::default()
    };
    for source in ROUND_TRIP_SAMPLES.iter().chain(&[
        "- a\n  ***\n",
        "1. a\n   ***\n",
        "- [a]: b\n  ***\n",
        "> - a\n>   b\n>   ***\n>   ***\n",
        "***\n\na\n\n***\n",
        "***\n\n```\n---\n```\n",
    ]) {
        assert_round_trips_with(source, &options);
    }
}

/// A `-` rule fails no input of the corpora that `*` writes (#236).
#[test]
fn clause_3_3_a_dash_rule_fails_nothing_a_star_rule_writes() {
    let options = MarkdownOptions {
        rule: '-',
        ..MarkdownOptions::default()
    };
    each_input_map(|name, source, index| {
        let document = normalized_input(index).clone();
        if !matches!(
            round_trip(document.clone(), &MarkdownOptions::default(), false),
            Outcome::Pass
        ) {
            return;
        }
        if let Outcome::Fail(failure) = round_trip(document, &options, false) {
            panic!(
                "{} {} {:?}: {:?}\n{}\n{}",
                name, failure.kind, source, failure.output, failure.before, failure.after
            );
        }
    });
}

/// The canonical tree of `document` without whether each reference is full, as a shortcut or collapsed reference whose text no longer matches its label once unwrapped is written full.
fn without_reference_forms<S: AsRef<str>>(document: &Document<S>) -> Vec<String> {
    let form = Regex::new(r"Some\(\((true|false), ").unwrap();
    canonical(document)
        .iter()
        .map(|entry| form.replace(entry, "Some((").into_owned())
        .collect()
}

/// Unwrapped, a soft break after a literal autolink is written as a space, which reads back as
/// text, so the literal is written as it is before that text: bare before a space and more
/// content, and not before a space that a hard break follows, which `<…>` or a resource then
/// writes, or one that ends the block, which is a reference that a literal would take. A soft
/// break and a hard break after `x@y.z` wrote it bare, and it read back with `<…>` (#207), and so
/// did a soft break and a space that ends the paragraph (#245).
#[test]
fn clause_3_3_unwrapped_literals_before_breaks_are_written_stably() {
    let options = MarkdownOptions {
        line_wrapping: LineWrapping::Unwrap,
        ..MarkdownOptions::default()
    };
    for (source, written) in [
        ("x@y.z\n\\\nb", "<x@y.z> \\\nb\n"),
        ("www.a.b\n\\\nb", "[www.a.b](https://www.a.b) \\\nb\n"),
        ("www.a.b\n&#x20; ", "[www.a.b](https://www.a.b) &#x20;\n"),
        ("x@y.z\n&#x20; ", "<x@y.z> &#x20;\n"),
        ("x@y.z\n&#x20;b", "x@y.z  b\n"),
        ("www.a.b\n&#x20;b", "www.a.b  b\n"),
        // A `*` between whitespace and the end can neither open nor close (#293).
        ("x@y.z \n*", "x@y.z *\n"),
        ("x@y.z&#xA;\n", "<x@y.z>&#x20;\n"),
        ("x@y.z\nb", "x@y.z b\n"),
    ] {
        assert_eq!(
            to_markdown_with_options(&normalized(source), &options).unwrap(),
            written,
            "{:?}",
            source
        );
        assert_round_trips_with(source, &options);
    }
}

/// A soft break that ends an inline document, which normalizing keeps, is written `&#xA;`,
/// which a `www.` or scheme literal before it would take, so such a literal is not written bare
/// there, nor before text that ends a paragraph in a line ending, which an edit gives; an email,
/// which ends before `&`, is (#347).
#[test]
fn clause_3_3_a_literal_before_a_line_ending_that_ends_a_block_is_not_bare() {
    let read_back = |document: &Document<&str>, inline: bool| {
        let output = to_markdown(document).unwrap();
        let read = normalized(&output);
        let mut expected = canonical(document);
        if inline {
            expected.insert(1, "Paragraph".into());
            expected.insert(expected.len() - 1, "End(Paragraph)".into());
        }
        assert_eq!(canonical(&read), expected, "{:?}", output);
        assert_eq!(to_markdown(&read).unwrap(), output);
        output
    };
    for (source, written) in [
        ("www.a.b c", "[www.a.b](https://www.a.b)&#xA;\n"),
        ("https://a.b c", "<https://a.b>&#xA;\n"),
        ("x@y.z c", "x@y.z&#xA;\n"),
    ] {
        // A soft break that ends an inline document, which normalizing removes, as from a
        // paragraph (#347), but which the writer writes where it is given one.
        let parsed = parse(source);
        let paragraph = first(&parsed, parsed.root());
        let link = first(&parsed, paragraph);
        let mut document = parsed.clone();
        let root = document.root();
        document.detach(paragraph).unwrap();
        document.attach(root, link, None).unwrap();
        document
            .append_child(root, EventKind::SoftBreak(Text::Literal("\n")))
            .unwrap();
        assert_eq!(read_back(&document, true), written);
        // Text that ends a paragraph in a line ending.
        let mut document = parse(source);
        let paragraph = first(&document, document.root());
        let text = document.children(paragraph).nth(1).unwrap();
        document
            .set_kind(text, EventKind::Text(Text::Literal("\n")))
            .unwrap();
        document.normalize();
        assert_eq!(read_back(&document, false), written);
    }
    // In a table cell and an ATX heading every line ending is written `&#xA;`, wherever it is.
    for (source, written) in [
        (
            "| h |\n| - |\n| www.a.b c |\n",
            "| h |\n| --- |\n| [www.a.b](https://www.a.b)&#xA;b |\n",
        ),
        (
            "| h |\n| - |\n| https://a.b c |\n",
            "| h |\n| --- |\n| <https://a.b>&#xA;b |\n",
        ),
        (
            "| h |\n| - |\n| x@y.z c |\n",
            "| h |\n| --- |\n| x@y.z&#xA;b |\n",
        ),
        ("### www.a.b c\n", "### [www.a.b](https://www.a.b)&#xA;b\n"),
    ] {
        let mut document = Document::parse(source, &ParseOptions::gfm()).unwrap();
        let link = document
            .descendants(document.root())
            .find(|&id| {
                matches!(
                    document.node(id).unwrap().kind,
                    EventKind::Start(Tag::Link(_))
                )
            })
            .unwrap();
        let text = document.node(link).unwrap().next_sibling().unwrap();
        document
            .set_kind(text, EventKind::Text(Text::Literal("\nb")))
            .unwrap();
        document.normalize();
        let output = to_markdown(&document).unwrap();
        assert_eq!(output, written);
        let mut read = Document::parse(output.as_str(), &ParseOptions::gfm()).unwrap();
        read.normalize();
        assert_eq!(canonical(&read), canonical(&document), "{:?}", output);
    }
}

#[test]
fn clause_3_3_unwrap_writes_soft_breaks_and_line_endings_in_text_as_spaces() {
    let options = MarkdownOptions {
        line_wrapping: LineWrapping::Unwrap,
        ..MarkdownOptions::default()
    };
    assert_eq!(normalize_markdown("a\nb\n").unwrap(), "a b\n");
    let soft = [
        "a\nb\n",
        "a  \nb\nc\n",
        "a&#xA;b \t&#xA;\tc\n",
        "Setext\nheading\n===\n",
        "- a\n  b\n- c\n",
        "> a\n> b\n",
        "*a\nb* **c\nd**\n",
        "[a\nb](/u) [c\nd]\n\n[c d]: /v\n",
        "| a |\n| - |\n| b&#xA;c |\n",
    ];
    let mut sources: Vec<&str> = soft.iter().chain(&ROUND_TRIP_SAMPLES).copied().collect();
    let mut generated = Vec::new();
    for (_, seed, generate) in &CORPORA[..4] {
        let mut random = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        generated.extend((0..SAMPLES / 3).map(|_| generate(&mut random)));
    }
    sources.extend(generated.iter().map(String::as_str));
    parallel::each(&sources, |&source| {
        let document = normalized(source);
        let expected = unwrapped(&document);
        let output = to_markdown_with_options(&document, &options).unwrap();
        let read = normalized(&output);
        assert_eq!(
            round_trip::html(&read),
            round_trip::html(&expected),
            "{:?}: {:?}",
            source,
            output
        );
        assert_eq!(
            without_reference_forms(&read),
            without_reference_forms(&expected),
            "{:?}: {:?}",
            source,
            output
        );
        let again = to_markdown_with_options(&read, &options).unwrap();
        assert_eq!(again, output, "{:?}", source);
    });
}

/// Under `LineWrapping::Unwrap`, only a soft break that directly follows a hard break, as its next
/// sibling, is that break's line ending: one after a link or image whose text ends in a hard break
/// is written as a space, and the round trip expects one there (#495).
#[test]
fn clause_3_3_unwrap_writes_a_soft_break_after_a_link_ending_in_a_hard_break_as_a_space() {
    let options = MarkdownOptions {
        line_wrapping: LineWrapping::Unwrap,
        ..MarkdownOptions::default()
    };
    for (source, detach, written) in [
        ("[a\\\n](/u)\nc\n", true, "[a\\\n](/u) c\n"),
        ("![a\\\n](/u)\nc\n", true, "![a\\\n](/u) c\n"),
        // With the line ending that the parser keeps after the break, as a parsed tree has it.
        ("[a\\\n](/u)\nc\n", false, "[a\\\n](/u) c\n"),
    ] {
        let mut document = Document::parse(source.to_owned(), &ParseOptions::gfm()).unwrap();
        // The line ending after the hard break, in the link's text, which a built tree need not
        // have.
        let inner = document
            .descendants(document.root())
            .find(|&id| matches!(document.node(id).unwrap().kind, EventKind::SoftBreak(_)))
            .unwrap();
        if detach {
            document.detach(inner).unwrap();
        }
        document.normalize();
        assert_eq!(
            to_markdown_with_options(&document, &options).unwrap(),
            written,
            "{:?}",
            source
        );
        assert!(
            matches!(round_trip(document, &options, true), Outcome::Pass),
            "{:?}",
            source
        );
    }
}

/// A space or tab after a line ending is written as a character reference, so what follows it does not start a line, whether the two are one text or, as an unwrapped soft break leaves them, several, which read back as one (#237).
#[test]
fn clause_3_3_unwrapped_line_starts_are_written_stably() {
    let options = MarkdownOptions {
        line_wrapping: LineWrapping::Unwrap,
        ..MarkdownOptions::default()
    };
    for marker in [
        "\\~", "\\#", "\\>", "\\- a", "\\+ a", "\\=", "1\\. a", "1\\) a", "\\`",
    ] {
        let output =
            to_markdown_with_options(&normalized(&format!("&#x20;\n{marker}\n")), &options)
                .unwrap();
        assert_eq!(
            to_markdown_with_options(&normalized(&output), &options).unwrap(),
            output,
            "{:?}",
            marker
        );
    }
}

/// Inline HTML that would start an HTML block at the start of a line is written on a line indented by four spaces, which continues the paragraph and starts no block, as indented code cannot interrupt one: after a soft or hard break, and at the start of a paragraph or setext heading on the line after a definition, which leaves the parser's paragraph open (#193).
#[test]
fn clause_3_3_inline_html_that_could_start_a_block_is_indented() {
    let unwrap = MarkdownOptions {
        line_wrapping: LineWrapping::Unwrap,
        ..MarkdownOptions::default()
    };
    for (source, output) in [
        ("a\n    <div>\n", "a\n    <div>\n"),
        ("a\n    <!-- x -->\nb\n", "a\n    <!-- x -->\nb\n"),
        ("a  \n    <div>\n", "a\\\n    <div>\n"),
        ("- a\n      <div>\n", "- a\n      <div>\n"),
        ("> a\n>     <?x?>\n", "> a\n>     <?x?>\n"),
        ("a\n    <div>\n===\n", "a\n    <div>\n=========\n"),
        ("[b]: n\n    <div>\n", "[b]: n\n    <div>\n"),
        ("[b]: n\n    <div> x\n", "[b]: n\n    <div> x\n"),
        ("[b]: n\n\t<b>\n", "[b]: n\n    <b>\n"),
        ("[b]: n\n    <b>\n    x\n", "[b]: n\n    <b>\nx\n"),
        ("[b]:n\n\t<a>\rwww.x", "[b]: n\n    <a>\nwww.x\n"),
        (
            "a\n===\n[b]: n\n    <!-- x -->\n",
            "# a\n\n[b]: n\n    <!-- x -->\n",
        ),
        ("[b]: n\n    <div>\nx\n===\n", "[b]: n\n    <div>\nx\n=\n"),
        ("- [b]: n\n      <div>\n", "- [b]: n\n      <div>\n"),
        ("> [b]: n\n>     <b>\n> x\n", "> [b]: n\n>     <b>\n> x\n"),
        // A complete tag with more on its line starts no block, so a blank line still shows that the item is spread.
        ("- [b]: /v\n\n  <b>c\n", "- [b]: /v\n\n  <b>c\n"),
    ] {
        assert_round_trips(source);
        let document = normalized(source);
        assert_eq!(to_markdown(&document).unwrap(), output, "{:?}", source);
        let written = to_markdown_with_options(&document, &unwrap).unwrap();
        let read = normalized(&written);
        assert_eq!(
            round_trip::html(&read),
            round_trip::html(&unwrapped(&document)),
            "{:?}: {:?}",
            source,
            written
        );
        assert_eq!(
            to_markdown_with_options(&read, &unwrap).unwrap(),
            written,
            "{:?}",
            source
        );
    }
}

#[test]
fn clause_5_1_a_tag_before_encoded_whitespace_is_not_alone_on_its_line() {
    for after in ["  \nx", " \nx", "\t\nx"] {
        let mut document = parse("[b]: n\n\nx\n");
        let paragraph = find(&document, is_paragraph);
        document.extract_children(paragraph).unwrap();
        document
            .append_child(
                paragraph,
                EventKind::Html {
                    value: Text::Literal("<b>"),
                    block: false,
                },
            )
            .unwrap();
        document.append_child(paragraph, text(after)).unwrap();
        document.normalize();
        let output = to_markdown(&document).unwrap();
        assert!(
            output.starts_with("[b]: n\n\n<b>"),
            "{:?}: {:?}",
            after,
            output
        );
        assert_eq!(
            to_markdown(&normalized(&output)).unwrap(),
            output,
            "{:?}",
            after
        );
    }
}

#[test]
fn clause_3_3_an_inline_document_is_written_as_a_paragraphs_content() {
    let mut document = parse("x\n");
    let root = document.root();
    document.extract_children(root).unwrap();
    document.append_child(root, text("a ")).unwrap();
    let emphasis = document
        .append_child(root, EventKind::Start(Tag::Emphasis))
        .unwrap();
    document.append_child(emphasis, text("b")).unwrap();
    document.normalize();
    let output = to_markdown(&document).unwrap();
    assert_eq!(output, "a *b*\n");
    let read = normalized(&output);
    let paragraph_id = first(&read, read.root());
    assert!(is_paragraph(&read.node(paragraph_id).unwrap().kind));
    assert_eq!(
        read.children(read.root())
            .filter(|&id| !matches!(read.node(id).unwrap().kind, EventKind::Separator { .. }))
            .count(),
        1
    );
    assert_eq!(
        html(&read),
        format!("<p>{}</p>\n", html(&document).trim_end())
    );
    assert_eq!(to_markdown(&read).unwrap(), output);
}

/// An inline document is written as a paragraph's content, and a paragraph ends in no hard break
/// and holds no inline code without a value, which normalizing removes from an inline document as
/// from a paragraph (#347), so the writer has no spelling for either in one it is given unnormalized:
/// `a\` would read back as text, and so would the backticks of empty code. A soft break at either
/// edge is written `&#xA;`, or a space when unwrapped, which reads back as text that holds it,
/// and a hard break that starts it, which normalizing keeps, reads back as it is. The text before a soft break that ends it is
/// written as it is before that break's line ending once read back: `-` before it was escaped as
/// before a line ending written as it is, and a backslash before it, unwrapped, was not.
#[test]
fn clause_3_3_an_inline_document_refuses_what_no_paragraph_holds() {
    let soft = || EventKind::SoftBreak(Text::Literal("\n"));
    let code = || EventKind::Code {
        value: Text::Literal(""),
        language: None,
    };
    let inline = |kinds: Vec<EventKind<'static>>| {
        let mut document = parse("");
        let root = document.root();
        let ids: Vec<NodeId> = kinds
            .into_iter()
            .map(|kind| document.append_child(root, kind).unwrap())
            .collect();
        (document, ids)
    };
    // The node that has no spelling, by its index.
    for (kinds, unwritable) in [
        (vec![text("a"), EventKind::HardBreak], 1),
        (vec![text("a"), EventKind::HardBreak, soft()], 1),
        (vec![EventKind::HardBreak], 0),
        (vec![text("a"), code(), text("b")], 1),
        (vec![code()], 0),
    ] {
        let (document, ids) = inline(kinds);
        let error = to_markdown(&document).unwrap_err();
        assert_eq!(error.rule_id, "unwritable-node");
        assert!(
            error.reason.contains(&format!("{:?}", ids[unwritable])),
            "{}",
            error.reason
        );
    }
    let unwrap = MarkdownOptions {
        line_wrapping: LineWrapping::Unwrap,
        ..MarkdownOptions::default()
    };
    for (kinds, written, unwrapped) in [
        (vec![soft(), text("a")], "&#xA;a\n", "&#x20;a\n"),
        (vec![text("a"), soft()], "a&#xA;\n", "a&#x20;\n"),
        (vec![soft()], "&#xA;\n", "&#x20;\n"),
        (vec![text("-"), soft()], "-&#xA;\n", "\\-&#x20;\n"),
        (vec![text("1."), soft()], "1.&#xA;\n", "1\\.&#x20;\n"),
        (vec![text("a "), soft()], "a &#xA;\n", "a &#x20;\n"),
        (vec![text("\\"), soft()], "\\\\&#xA;\n", "\\\\&#x20;\n"),
        (vec![EventKind::HardBreak, text("a")], "\\\na\n", "\\\na\n"),
        (
            vec![text("a"), EventKind::HardBreak, text("b")],
            "a\\\nb\n",
            "a\\\nb\n",
        ),
        (vec![], "", ""),
    ] {
        let (document, _) = inline(kinds);
        for (options, written) in [
            (MarkdownOptions::default(), written),
            (unwrap.clone(), unwrapped),
        ] {
            let output = to_markdown_with_options(&document, &options).unwrap();
            assert_eq!(output, written);
            let read = normalized(&output);
            // The root's phrasing reads back as a paragraph's, compared as 3.3 compares them.
            let mut expected = canonical(&if options.line_wrapping == LineWrapping::Unwrap {
                round_trip::unwrapped(&document)
            } else {
                document.clone()
            });
            if expected.len() > 2 {
                expected.insert(1, "Paragraph".into());
                expected.insert(expected.len() - 1, "End(Paragraph)".into());
            }
            assert_eq!(canonical(&read), expected, "{:?}", output);
            assert_eq!(to_markdown_with_options(&read, &options).unwrap(), output);
        }
    }
}

/// An inline document's text is escaped as a paragraph's is, so a `*` in it neither joins the
/// runs of its attention nor pairs with another (#337), and the output is stable (#223).
/// Emphasis of `*` was written `***`, a thematic break, `a*` before emphasis `a**a*`, text, and
/// text `*a*` as it is, emphasis; the first two tripped the debug check of the runs written.
/// Text `[b][c]` was written `\[b][c]`, which writes `\[b]\[c]` once read back. Each tree is
/// normalized.
#[test]
fn clause_3_3_an_inline_document_escapes_its_text_as_a_paragraphs() {
    let link = EventKind::Start(Tag::Link(Target::Resource {
        destination: Text::Literal("/l"),
        title: None,
    }));
    // A child of the root, with the child of the attention it is, if any.
    type Child = (EventKind<'static>, Option<EventKind<'static>>);
    // The root's children and the output.
    let cases: [(Vec<Child>, &str); 7] = [
        (
            vec![(EventKind::Start(Tag::Emphasis), Some(text("*")))],
            "*\\**\n",
        ),
        (
            vec![(EventKind::Start(Tag::Strong), Some(text("*")))],
            "**\\***\n",
        ),
        (
            vec![
                (text("a*"), None),
                (EventKind::Start(Tag::Emphasis), Some(text("a"))),
            ],
            "a\\**a*\n",
        ),
        (
            vec![
                (text("a*"), None),
                (EventKind::Start(Tag::Emphasis), Some(link)),
            ],
            "a\\**[](/l)*\n",
        ),
        (vec![(text("*a*"), None)], "\\*a\\*\n"),
        (vec![(text("[b][c]"), None)], "\\[b]\\[c]\n"),
        (
            vec![(EventKind::Start(Tag::Strong), Some(text("[b][c]")))],
            "**\\[b]\\[c]**\n",
        ),
    ];
    for options in [
        ParseOptions::default(),
        ParseOptions::gfm(),
        ParseOptions::commonmark(),
    ] {
        for (children, expected) in &cases {
            let mut document = Document::parse("", &options).unwrap();
            let root = document.root();
            for (kind, child) in children {
                let id = document.append_child(root, kind.clone()).unwrap();
                if let Some(child) = child {
                    document.append_child(id, child.clone()).unwrap();
                }
            }
            assert!(document.is_normalized(), "{:?}", expected);
            let output = to_markdown(&document).unwrap();
            assert_eq!(output, *expected, "{options:?}");
            // The same children in a paragraph are written the same.
            let mut paragraph = document.clone();
            let moved = paragraph.extract_children(root).unwrap();
            let parent = paragraph
                .append_child(root, EventKind::Start(Tag::Paragraph))
                .unwrap();
            for id in moved {
                paragraph.attach(parent, id, None).unwrap();
            }
            assert_eq!(to_markdown(&paragraph).unwrap(), output, "{options:?}");
            // It reads back as a paragraph holding the root's content.
            let mut read = Document::parse(output.as_str(), &options).unwrap();
            read.normalize();
            assert_eq!(
                html(&read),
                format!("<p>{}</p>\n", html(&document).trim_end()),
                "{expected:?} {options:?}"
            );
            assert_eq!(to_markdown(&read).unwrap(), output, "{options:?}");
        }
    }
}

/// A link, image or table cell written on its own with `to_markdown_node` escapes its content as
/// in a paragraph or table, so a `*` in it neither joins the runs of its attention nor pairs with
/// another (#337). `[a\**a*](/l)`, parsed and normalized, wrote its link as `[a**a*](/l)`, text,
/// which tripped the debug check of the runs written, and so did its image and a cell of it.
/// Each output reads back as the node, and writes the same again.
#[test]
fn clause_3_3_a_link_image_or_cell_written_alone_escapes_its_content() {
    let is_link = |kind: &EventKind| matches!(kind, EventKind::Start(Tag::Link(_)));
    let is_image = |kind: &EventKind| matches!(kind, EventKind::Start(Tag::Image(_)));
    let is_cell = |kind: &EventKind| matches!(kind, EventKind::Start(Tag::TableCell { .. }));
    // The source, the node written, what it is written as, and the node it reads back in.
    type Matches = fn(&EventKind) -> bool;
    let cases: [(&str, Matches, &str, Matches); 8] = [
        ("[a\\**a*](/l)\n", is_link, "[a\\**a*](/l)", is_link),
        ("![a\\**a*](/l)\n", is_image, "![a\\**a*](/l)", is_image),
        ("| a\\**a* |\n| - |\n", is_cell, "a\\**a*\n", is_paragraph),
        ("[\\*a\\*](/u)\n", is_link, "[\\*a\\*](/u)", is_link),
        ("![\\*a\\*](/u)\n", is_image, "![\\*a\\*](/u)", is_image),
        ("| \\*a\\* |\n| - |\n", is_cell, "\\*a\\*\n", is_paragraph),
        (
            "[\\[b\\]\\[c\\]](/u)\n",
            is_link,
            "[\\[b\\]\\[c\\]](/u)",
            is_link,
        ),
        (
            "| \\[b\\]\\[c\\] |\n| - |\n",
            is_cell,
            "\\[b]\\[c]\n",
            is_paragraph,
        ),
    ];
    // The HTML of `id`, or of its content, without its own tags, for a cell, which reads back
    // as a paragraph.
    let content = |document: &Document<&str>, id: NodeId| {
        let mut output = String::new();
        document
            .render_node(id, &CompileOptions::default(), &mut output)
            .unwrap();
        let output = output.trim_end();
        match document.node(id).unwrap().kind {
            EventKind::Start(Tag::TableCell { .. } | Tag::Paragraph { .. }) => {
                output[output.find('>').unwrap() + 1..output.rfind("</").unwrap()].to_owned()
            }
            _ => output.to_owned(),
        }
    };
    for (source, written, expected, read_as) in cases {
        let document = normalized(source);
        let id = find(&document, written);
        let output = to_markdown_node(&document, id, &MarkdownOptions::default()).unwrap();
        assert_eq!(output, expected, "{:?}", source);
        let read = normalized(&output);
        let again = find(&read, read_as);
        assert_eq!(
            content(&read, again),
            content(&document, id),
            "{:?}",
            source
        );
        assert_eq!(
            to_markdown_node(&read, again, &MarkdownOptions::default()).unwrap(),
            output,
            "{:?}",
            source
        );
    }
    // A cell is written as its table writes it, where a `|` would end it and the whitespace at
    // its edges would be trimmed.
    for (source, expected) in [
        ("| a\\|b |\n| - |\n", "a\\|b\n"),
        ("| &#x20;x |\n| - |\n", "&#x20;x\n"),
        ("| x&#x20; |\n| - |\n", "x&#x20;\n"),
        ("| &#x9;x&#x9; |\n| - |\n", "&#x9;x&#x9;\n"),
    ] {
        let document = normalized(source);
        let cell = find(&document, is_cell);
        let output = to_markdown_node(&document, cell, &MarkdownOptions::default()).unwrap();
        assert_eq!(output, expected, "{:?}", source);
        let table = to_markdown(&document).unwrap();
        assert!(
            table.starts_with(&format!("| {} |\n", output.trim_end_matches('\n'))),
            "{:?}: {:?}",
            source,
            table
        );
    }
}

/// A phrasing node written on its own with `to_markdown_node` is written as the inline document
/// that holds only it is, without the line ending that `to_markdown` ends it with, so it is
/// escaped as a paragraph's content and reads back on its own as that node in a paragraph:
/// text `*a*` was written as it is, emphasis, and text `[b][c]` as `\[b][c]`, which writes
/// `\[b]\[c]` once read back (#337). One node of each phrasing kind, normalized; a reference
/// reads back as its node only with its definition, and a soft break, which no paragraph starts
/// or ends with, as text that holds its line ending. A hard break, which no paragraph ends with,
/// has no spelling on its own, nor has inline code without a value (#347).
#[test]
fn clause_3_3_a_phrasing_node_written_alone_is_written_as_an_inline_document() {
    fn kind_of(kind: &EventKind) -> &'static str {
        match kind {
            EventKind::Text(_) => "text",
            EventKind::Start(Tag::Emphasis) => "emphasis",
            EventKind::Start(Tag::Strong) => "strong",
            EventKind::Start(Tag::Delete) => "delete",
            EventKind::Start(Tag::Link(Target::Reference(_))) => "reference",
            EventKind::Start(Tag::Link(_)) => "link",
            EventKind::Start(Tag::Image(_)) => "image",
            EventKind::Code { .. } => "code",
            EventKind::Html { block: false, .. } => "html",
            EventKind::FootnoteReference { .. } => "footnote",
            EventKind::HardBreak => "hard",
            EventKind::SoftBreak(_) => "soft",
            _ => "",
        }
    }
    // The source, the kind of the first node of that kind written, and what it is written as.
    let cases = [
        ("\\*a\\*\n", "text", "\\*a\\*"),
        ("\\[b\\]\\[c\\]\n", "text", "\\[b]\\[c]"),
        ("a *b*\n", "text", "a&#x20;"),
        ("\\# a\n", "text", "\\# a"),
        ("1\\. a\n", "text", "1\\. a"),
        ("[a]\\: /u\n", "text", "\\[a]: /u"),
        ("*a\\**\n", "emphasis", "*a\\**"),
        ("**a\\***\n", "strong", "**a\\***"),
        ("~~a\\*~~\n", "delete", "~~a\\*~~"),
        ("[a\\**a*](/l)\n", "link", "[a\\**a*](/l)"),
        ("![a\\**a*](/l)\n", "image", "![a\\**a*](/l)"),
        ("`c`\n", "code", "`c`"),
        ("[a]\n\n[a]: /u\n", "reference", "[a](/u)"),
        ("a[^1]\n\n[^1]: n\n", "footnote", "[^1]"),
        ("a\nb\n", "soft", "&#xA;"),
    ];
    // Inline HTML that a line holds alone starts an HTML block, of kind 7 for a tag, so it has no
    // spelling written alone (#193).
    let document = normalized("a <b> c\n");
    let id = find(&document, |node| kind_of(node) == "html");
    assert_eq!(
        to_markdown_node(&document, id, &MarkdownOptions::default())
            .unwrap_err()
            .rule_id,
        "unwritable-node"
    );
    for (source, kind, expected) in cases {
        let document = normalized(source);
        let id = find(&document, |node| kind_of(node) == kind);
        let output = to_markdown_node(&document, id, &MarkdownOptions::default()).unwrap();
        assert_eq!(output, expected, "{:?}", source);
        // The inline document that holds only the node, but for a reference, which needs its
        // definition, which the document would then not hold.
        if !matches!(kind, "reference" | "footnote") {
            let mut inline = document.clone();
            let root = inline.root();
            inline.extract_children(root).unwrap();
            inline.attach(root, id, None).unwrap();
            let written = to_markdown(&inline).unwrap();
            let written = if output.ends_with('\n') {
                written.as_str()
            } else {
                written.strip_suffix('\n').unwrap()
            };
            assert_eq!(output, written, "{:?}", source);
        }
        // A soft break is an edge of a paragraph (#347).
        if matches!(kind, "footnote" | "soft") {
            continue;
        }
        let read = normalized(&output);
        let paragraph = find(&read, is_paragraph);
        let mut node = String::new();
        document
            .render_node(id, &CompileOptions::default(), &mut node)
            .unwrap();
        assert_eq!(
            html(&read).trim_end(),
            format!("<p>{}</p>", node),
            "{:?}",
            source
        );
        let again = first(&read, paragraph);
        assert_eq!(
            to_markdown_node(&read, again, &MarkdownOptions::default()).unwrap(),
            output,
            "{:?}",
            source
        );
    }
    let document = normalized("a\\\nb\n");
    let hard = find(&document, |node| kind_of(node) == "hard");
    let error = to_markdown_node(&document, hard, &MarkdownOptions::default()).unwrap_err();
    assert_eq!(error.rule_id, "unwritable-node");
}

/// Attention that writes no character, as with no children, would be written as nothing, which
/// reads back as no attention. Normalizing removes it from a child list but never removes the
/// root of a detached tree, so written on its own it has no spelling (#351).
#[test]
fn clause_3_3_empty_attention_written_alone_has_no_spelling() {
    for (source, tag) in [
        ("a *b* c\n", Tag::Emphasis),
        ("a **b** c\n", Tag::Strong),
        ("a ~~b~~ c\n", Tag::Delete),
    ] {
        let mut document = parse(source);
        let attention = find(&document, |kind| *kind == EventKind::Start(tag.clone()));
        document.detach(attention).unwrap();
        assert_eq!(
            to_markdown_node(&document, attention, &MarkdownOptions::default()).unwrap(),
            source[2..source.len() - 3]
        );
        let child = first(&document, attention);
        document.set_kind(child, text("")).unwrap();
        // Text written as nothing is no character either.
        let error =
            to_markdown_node(&document, attention, &MarkdownOptions::default()).unwrap_err();
        assert_eq!(error.rule_id, "unwritable-node", "{:?}", source);
        document.normalize();
        assert!(document.node(attention).is_some());
        assert!(
            document.children(attention).next().is_none(),
            "{:?}",
            source
        );
        let error =
            to_markdown_node(&document, attention, &MarkdownOptions::default()).unwrap_err();
        assert_eq!(error.rule_id, "unwritable-node", "{:?}", source);
        assert!(
            error.reason.contains(&format!("{:?}", attention)),
            "{}",
            error.reason
        );
        // The document it was detached from is written as before.
        assert_eq!(to_markdown(&document).unwrap(), "a  c\n");
    }
}

/// The deepest nesting of emphasis and strong in `html`.
fn nesting(html: &str) -> usize {
    let (mut depth, mut deepest) = (0usize, 0);
    for (at, _) in html.match_indices('<') {
        let rest = &html[at..];
        if rest.starts_with("<em>") || rest.starts_with("<strong>") {
            depth += 1;
            deepest = deepest.max(depth);
        } else if rest.starts_with("</em>") || rest.starts_with("</strong>") {
            depth = depth.saturating_sub(1);
        }
    }
    deepest
}

fn html_blocks<S: AsRef<str>>(document: &Document<S>) -> usize {
    all(document, |kind| {
        matches!(kind, EventKind::Html { block: true, .. })
    })
    .len()
}

/// What differs between `before` and `after`: each without the longest common prefix and suffix.
fn differing<'a>(before: &'a str, after: &'a str) -> (&'a str, &'a str) {
    let prefix = before
        .char_indices()
        .zip(after.chars())
        .find(|((_, one), other)| one != other)
        .map_or(before.len().min(after.len()), |((at, _), _)| at);
    let (before, after) = (&before[prefix..], &after[prefix..]);
    let suffix: usize = before
        .chars()
        .rev()
        .zip(after.chars().rev())
        .take_while(|(one, other)| one == other)
        .map(|(one, _)| one.len_utf8())
        .sum();
    (
        &before[..before.len() - suffix],
        &after[..after.len() - suffix],
    )
}

/// The issue of section 8 that explains why the normalized `document` does not round trip, or `None`. Each rule needs the document to have the issue's shape, the failure to be of a kind the issue makes, and what differs between the two renderings or trees to involve that shape; a failure to write or to normalize is never a known gap.
fn known_gap(
    document: &Document<&str>,
    failure: &Failure,
    rules: &GapRules,
) -> Option<&'static str> {
    let (output, before, after) = (&failure.output, &failure.before, &failure.after);
    let (html, tree) = (failure.kind == "html", failure.kind == "tree");
    if !html && !tree {
        return None;
    }
    let (one, other) = differing(before, after);
    let involves = |needles: &[&str]| {
        needles
            .iter()
            .any(|needle| one.contains(needle) || other.contains(needle))
    };
    // Only the break, or the space before it, differs.
    let only_breaks = [one, other].iter().all(|side| {
        ["<br />", "\\n", "&#xA;", "&#x20;"]
            .iter()
            .fold((*side).to_owned(), |side, needle| side.replace(needle, ""))
            .trim()
            .is_empty()
    });
    if only_breaks
        && ((html && before.contains("<input") && rules.task_break.is_match(output))
            || (tree && rules.task_line_ending.is_match(output)))
    {
        return Some("#199 a task item starting with a break");
    }
    if html && rules.star_rule.is_match(output) && involves(&["<hr", "<li", "<ul"]) {
        return Some("#227 a * marker before a rule");
    }
    if html
        && (nesting(before) > 1 || nesting(after) > 1)
        && involves(&["<em>", "</em>", "<strong>", "</strong>", "*", "_"])
    {
        return Some("#110 nested attention");
    }
    let read_back = || {
        let mut read_back = Document::parse(output.as_str(), document.parse_options()).unwrap();
        read_back.normalize();
        read_back
    };
    if involves(&["&lt;", "Html"]) && html_blocks(&read_back()) > html_blocks(document) {
        return Some("#193 a paragraph starting with inline HTML is written as an HTML block");
    }
    None
}

struct GapRules {
    task_break: Regex,
    task_line_ending: Regex,
    star_rule: Regex,
}

fn gap_rules() -> GapRules {
    GapRules {
        task_break: Regex::new(r"(?m)\] (&#xA;|&#x20;)?\s*$|\] &#xA;|\]  +\n|\] \\\n").unwrap(),
        task_line_ending: Regex::new(r"\[[ x]\] &#xA;").unwrap(),
        star_rule: Regex::new(r"(?m)^(> |\s)*([-*+] |\d+[.)] )*\* \*\*\*").unwrap(),
    }
}

#[test]
fn clause_3_3_blocky_round_trip_failures_are_known_gaps() {
    let rules = gap_rules();
    let mut random = Random(5u64.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    for _ in 0..SAMPLES {
        let source = corpus::blocky(&mut random);
        let mut document = Document::parse(source.as_str(), &ParseOptions::default()).unwrap();
        document.normalize();
        if let Outcome::Fail(failure) =
            round_trip(document.clone(), &MarkdownOptions::default(), false)
        {
            assert!(
                known_gap(&document, &failure, &rules).is_some(),
                "not a known gap: {} {:?}: {:?}\n{}\n{}",
                failure.kind,
                source,
                failure.output,
                failure.before,
                failure.after
            );
        }
        // The rules attribute no other failure of the same document.
        let output = to_markdown(&document).unwrap();
        let before = round_trip::html(&document);
        for (kind, after) in [
            ("html", format!("{}\n<p>BUG</p>", before)),
            ("error", String::new()),
            ("normalized", before.clone()),
        ] {
            let fake = Failure {
                kind,
                output: output.clone(),
                before: before.clone(),
                after,
            };
            assert_eq!(
                known_gap(&document, &fake, &rules),
                None,
                "a {} failure attributed for {:?}",
                kind,
                source
            );
        }
    }
    // The corpus found #199 and #200 here until #257 wrote a task item's leading line ending
    // and leading definitions, and now finds no gap at this size: the rules still attribute what
    // larger runs find.
}

#[test]
fn clause_3_4_parsed_html_changes_only_in_attention() {
    each_input(|name, source| {
        let mut document = parse(source);
        let before = html(&document);
        let definitions = all(&document, is_definition).len();
        document.normalize();
        if all(&document, is_definition).len() != definitions || before.contains("/><br />") {
            // Copies have the exceptions below; a task item starting with a hard break is #199.
            return;
        }
        assert_eq!(
            without_attention(&html(&document)),
            without_attention(&before),
            "{} {:?}",
            name,
            source
        );
    });
}

#[test]
fn clause_3_1_rule_9_rows_keep_the_cells_written_in_them() {
    // A parsed table is normalized with rows of any width, and normalizing a table the limit on
    // narrow rows ended in an item of a tight list keeps its HTML and the list tight, as the
    // writer writes the rows as they are and the table ends at the same line when read back.
    let document = parse("| a | b |\n| - | - |\n| c |\n| d | e | f |\n|\n");
    assert!(document.is_normalized());
    let mut source = format!("- {}\n  {}\n", "|a".repeat(129), "|-".repeat(129));
    source += &"  r\n".repeat(129);
    source += "  z\n- next\n";
    let mut document = parse(&source);
    let before = html(&document);
    document.normalize();
    assert_eq!(html(&document), before);
    assert!(before.contains("<li>next</li>"), "{}", before);
    assert!(matches!(
        round_trip(document, &MarkdownOptions::default(), false),
        Outcome::Pass
    ));
}

#[test]
fn clause_3_3_a_paragraph_that_starts_an_html_block_has_no_spelling_but_after_a_definition() {
    // Its first line would read back as an HTML block, so the writer returns `unwritable-node`,
    // which detaching the definition that it continued gives (#193).
    let mut document = parse("[b]: n\n    <div>\n");
    assert_eq!(to_markdown(&document).unwrap(), "[b]: n\n    <div>\n");
    let definition = find(&document, is_definition);
    document.detach(definition).unwrap();
    assert!(matches!(
        round_trip(document, &MarkdownOptions::default(), false),
        Outcome::Unwritable(_)
    ));
}

#[test]
fn clause_3_3_a_table_that_the_limit_would_cut_has_no_spelling() {
    // A table whose rows lack more than 16,384 cells of its columns before its last row would
    // read back cut, so the writer returns `unwritable-node` for it, which only an edit gives.
    let mut source = format!("{}\n{}\n", "|a".repeat(129), "|-".repeat(129));
    source += &"r\n".repeat(129);
    source += "z\n";
    let mut document = parse(&source);
    let root = document.root();
    let child = |document: &Document<&str>, parent, kind: fn(&EventKind<'_>) -> bool| {
        document
            .children(parent)
            .find(|&id| kind(&document.node(id).unwrap().kind))
            .unwrap()
    };
    let table = child(&document, root, |kind| {
        matches!(kind, EventKind::Start(Tag::Table { .. }))
    });
    let paragraph = child(&document, root, |kind| {
        matches!(kind, EventKind::Start(Tag::Paragraph { .. }))
    });
    let body = child(&document, table, |kind| {
        matches!(kind, EventKind::Start(Tag::TableBody))
    });
    // The paragraph's text moves into a row after the table's last one.
    let text = document.children(paragraph).next().unwrap();
    let row = document
        .append_child(body, EventKind::Start(Tag::TableRow))
        .unwrap();
    let cell = document
        .append_child(row, EventKind::Start(Tag::TableCell))
        .unwrap();
    document.attach(cell, text, None).unwrap();
    document.detach(paragraph).unwrap();
    document.normalize();
    let error = to_markdown(&document).unwrap_err();
    assert_eq!(error.rule_id, "unwritable-node");
}

#[test]
fn clause_3_4_attention_changes_only_where_tags_go() {
    for (source, before, after) in [
        (
            "*a*_b_\n",
            "<p><em>a</em><em>b</em></p>\n",
            "<p><em>ab</em></p>\n",
        ),
        (
            "**a&#x20;**\n",
            "<p><strong>a </strong></p>\n",
            "<p><strong>a</strong> </p>\n",
        ),
        ("*&#xA;*\n", "<p><em>\n</em></p>\n", "<p>\n</p>\n"),
    ] {
        let mut document = parse(source);
        assert_eq!(html(&document), before, "{:?}", source);
        document.normalize();
        assert_eq!(html(&document), after, "{:?}", source);
    }
}

#[test]
fn clause_3_4_code_left_side_by_side_is_joined() {
    // Unwrapping emphasis in emphasis, or merging attention, can leave inline code next to inline
    // code, which rule 5 joins when the second has no language: two `<code>` elements become one.
    for (source, before, after) in [
        (
            "*_`c`_`c`*\n",
            "<p><em><em><code>c</code></em><code>c</code></em></p>\n",
            "<p><em><code>cc</code></em></p>\n",
        ),
        (
            "**a*`c`**`c`**\n",
            "<p><em><em>a</em><code>c</code></em><em><code>c</code></em>*</p>\n",
            "<p><em>a<code>cc</code></em>*</p>\n",
        ),
    ] {
        let mut document = parse(source);
        assert_eq!(html(&document), before, "{:?}", source);
        document.normalize();
        assert_eq!(html(&document), after, "{:?}", source);
    }
}

/// The HTML of `source` as parsed and once normalized.
fn html_change(source: &str) -> (String, String, String) {
    let mut document = parse(source);
    let before = html(&document);
    document.normalize();
    (before, html(&document), to_markdown(&document).unwrap())
}

fn is_list(kind: &EventKind) -> bool {
    matches!(kind, EventKind::Start(Tag::List { .. }))
}

/// Whether `id` holds nothing but definitions, footnote definitions and separators, so that removing copies can empty it.
fn holds_only_definitions<S: AsRef<str>>(document: &Document<S>, id: NodeId) -> bool {
    document.children(id).all(|child| {
        let kind = &document.node(child).unwrap().kind;
        is_definition(kind)
            || matches!(kind, EventKind::Separator { .. })
            || (is_item(kind) && holds_only_definitions(document, child))
    })
}

/// `before`, as parsed, with the copies that `after`, the same document normalized, removed detached, and exceptions 1, 2 and 3 of 3.4 applied as `after` has them: each list whose tightness or start changed is given its new one, and each list or item that held only definitions and is gone is detached.
fn with_list_exceptions<'s>(
    before: &Document<&'s str>,
    after: &Document<&'s str>,
) -> Document<&'s str> {
    let attached: Vec<NodeId> = after.descendants(after.root()).collect();
    let mut expected = before.clone();
    let removed: Vec<NodeId> = all(before, is_definition)
        .into_iter()
        .filter(|id| !attached.contains(id))
        .collect();
    let mut places = Vec::new();
    for &copy in &removed {
        let mut ancestor = before.node(copy).unwrap().parent();
        let parent = ancestor.unwrap();
        while let Some(id) = ancestor {
            if removed.contains(&id) {
                break;
            }
            ancestor = before.node(id).unwrap().parent();
        }
        if ancestor.is_some() {
            // Inside a removed copy, which goes with it.
            continue;
        }
        let next = before
            .children(parent)
            .skip_while(|&id| id != copy)
            .find(|id| attached.contains(id));
        // The definitions in a copy that bind their own labels take its place (3.5).
        let hoisted: Vec<NodeId> = before
            .descendants(copy)
            .filter(|&id| {
                attached.contains(&id)
                    && !attached.contains(&before.node(id).unwrap().parent().unwrap())
            })
            .collect();
        for &id in &hoisted {
            expected.detach(id).unwrap();
        }
        expected.detach(copy).unwrap();
        places.extend(hoisted.into_iter().map(|id| (parent, id, next)));
    }
    // Once every copy is gone, as attaching beside one is rejected (2.4).
    for (parent, id, next) in places {
        expected.attach(parent, id, next).unwrap();
    }
    // The separators where copies were are given again.
    for id in all(before, |kind| matches!(kind, EventKind::Separator { .. })) {
        if !attached.contains(&id) {
            expected.detach(id).unwrap();
        }
    }
    for id in all(before, |kind| is_list(kind) || is_item(kind)) {
        if !attached.contains(&id) {
            if holds_only_definitions(before, id) {
                expected.detach(id).unwrap();
            }
            continue;
        }
        let kind = &after.node(id).unwrap().kind;
        if let EventKind::Start(Tag::List { start, tight }) = *kind {
            if kind != &before.node(id).unwrap().kind {
                expected
                    .set_kind(id, EventKind::Start(Tag::List { start, tight }))
                    .unwrap();
            }
        }
    }
    expected
}

/// `html` without attention, which normalizing moves, and without the line ending at the end,
/// which exception 4 adds or removes.
fn without_list_line_endings(html: &str) -> String {
    without_attention(html).trim_end().to_owned()
}

/// Assert that `after`, the HTML of a normalized document, is `expected`, the HTML of the document as parsed with exceptions 1, 2 and 3 applied, but for exception 4.
fn assert_html_but_for_exceptions(expected: &str, after: &str, context: &str) {
    assert_eq!(
        without_list_line_endings(after),
        without_list_line_endings(expected),
        "{}",
        context
    );
}

#[test]
fn clause_3_4_copy_removal_keeps_html_but_for_four_exceptions() {
    // For each input with a copy, whether a removed copy held a footnote call. Of the first 1,000
    // samples of each corpus, which the other sweeps take, one input has a removed copy that holds
    // a call, so this takes all 3,000, which is quick.
    let inputs = inputs(SAMPLES);
    let found = parallel::map(inputs.len(), |index| {
        let (name, source) = (inputs[index].0, inputs[index].1.as_str());
        let mut document = Document::parse(source, &ParseOptions::default()).unwrap();
        let before = html(&document);
        let parsed = document.clone();
        let definitions = all(&document, is_definition).len();
        // A removed copy that is a footnote definition holding a call keeps the HTML too, as the
        // renderer counts no call in a copy (#225).
        let calling: Vec<NodeId> = all(&document, |kind| {
            matches!(kind, EventKind::Start(Tag::FootnoteDefinition { .. }))
        })
        .into_iter()
        .filter(|&id| {
            document.descendants(id).any(|id| {
                matches!(
                    document.node(id).unwrap().kind,
                    EventKind::FootnoteReference { .. }
                )
            })
        })
        .collect();
        document.normalize();
        if all(&document, is_definition).len() == definitions || before.contains("/><br />") {
            // No copy; a task item starting with a hard break is #199.
            return None;
        }
        let attached: Vec<NodeId> = document.descendants(document.root()).collect();
        let footnotes = calling.iter().any(|id| !attached.contains(id));
        assert_html_but_for_exceptions(
            &html(&with_list_exceptions(&parsed, &document)),
            &html(&document),
            &format!("{} {:?}", name, source),
        );
        Some(footnotes)
    });
    let mut checked = [0, 0];
    for &footnotes in found.iter().flatten() {
        checked[usize::from(footnotes)] += 1;
    }
    assert!(checked[0] > 0 && checked[1] > 0, "{:?}", checked);
}

#[test]
fn clause_3_4_the_exceptions_are_applied_exactly() {
    for source in [
        "[x]: /1\n\n- a\n\n  [x]: /2\n",
        "[x]: /1\n\n- p\n  - [x]: /2\n",
        "x[^a]\n\n[^a]: z\n\n- p\n  [^a]: y\n  2. q\n",
        "- [c]: /6\n\n[c]: /6\n",
    ] {
        let parsed = parse(source);
        let mut document = parsed.clone();
        document.normalize();
        assert_html_but_for_exceptions(
            &html(&with_list_exceptions(&parsed, &document)),
            &html(&document),
            source,
        );
    }
}

#[test]
fn clause_3_4_exception_1_a_loose_single_item_becomes_tight() {
    let (before, after, _) = html_change("[x]: /1\n\n- a\n\n  [x]: /2\n");
    assert_eq!(before, "<ul>\n<li>\n<p>a</p>\n</li>\n</ul>\n");
    assert_eq!(after, "<ul>\n<li>a</li>\n</ul>\n");
}

/// The renderer counts no footnote call in a copy, which renders nothing, so removing one that
/// holds calls keeps the numbers, anchors, back references and entries (#225).
#[test]
fn clause_3_4_removing_a_copy_that_holds_calls_keeps_the_html() {
    for source in [
        "[^a]\n\n[^a]: one\n\n[^b]\n\n[^a]: two [^b]\n\n[^b]: b\n",
        "[^a]: first\n\n[^a]: copy [^b]\n\n[^c] [^b]\n\n[^b]: bee\n[^c]: cee\n",
        "[^a]: x\n\n[^a]: y [^a]\n",
        // A copy that a nested definition of its identifier makes one, as that ends first.
        "x [^a]\n\n[^a]: outer [^b]\n\n    [^a]: inner [^b]\n\n[^b]: b\n",
    ] {
        let (before, after, _) = html_change(source);
        assert_eq!(before, after, "{:?}", source);
    }
}

#[test]
fn clause_3_4_exception_2_an_emptied_item_after_a_paragraph_goes() {
    let (before, after, output) = html_change("[x]: /1\n\n- p\n  - [x]: /2\n");
    assert_eq!(
        before,
        "<ul>\n<li>p\n<ul>\n<li></li>\n</ul>\n</li>\n</ul>\n"
    );
    assert_eq!(after, "<ul>\n<li>p</li>\n</ul>\n");
    assert_eq!(output, "[x]: /1\n\n- p\n");
}

#[test]
fn clause_3_4_exception_3_unwritable_tight_blocks_are_rewritten() {
    let (before, after, output) = html_change("x[^a]\n\n[^a]: z\n\n- p\n  [^a]: y\n  2. q\n");
    assert!(before.contains("<ol start=\"2\">"), "{}", before);
    assert!(!after.contains("start="), "{}", after);
    assert!(output.contains("- p\n  1. q\n"), "{}", output);
}

/// A copy removed after a list leaves the HTML as it was: the parser puts a line ending after a
/// list whatever follows it, a definition too, as cmark does (#260).
#[test]
fn clause_3_4_removing_a_copy_after_a_list_keeps_its_line_ending() {
    for source in [
        "- [c]: /6\n\n[c]: /6\n",
        "- [c]: /6\n\n[c]: /6",
        "- a\n\n[c]: /6\n[c]: /7\n",
    ] {
        let (before, after, output) = html_change(source);
        assert_eq!(before, after, "{:?}", source);
        assert_eq!(html(&parse(&output)), after, "{:?}", source);
    }
}

#[test]
fn clause_3_4_edited_trees_join_paragraphs_in_tight_items() {
    let mut document = parse("- a\n- b\n");
    let source = parse("Para\n");
    let item = find(&document, is_item);
    let paragraph_id = first(&document, item);
    document
        .insert_from(
            item,
            Some(paragraph_id),
            &source,
            source.children(source.root()),
            &InsertOptions::default(),
        )
        .unwrap();
    let before = html(&document);
    assert_eq!(before, "<ul>\n<li>a\nPara</li>\n<li>b</li>\n</ul>\n");
    document.normalize();
    assert_eq!(html(&document), before);
    assert_eq!(to_markdown(&document).unwrap(), "- a\n  Para\n- b\n");
}

/// The non-separator children of `id`.
fn blocks_of<S: AsRef<str>>(document: &Document<S>, id: NodeId) -> Vec<NodeId> {
    document
        .children(id)
        .filter(|&id| !matches!(document.node(id).unwrap().kind, EventKind::Separator { .. }))
        .collect()
}

/// The first item of the tight list in `context` whose first block is a paragraph, and `document` with its children parsed from `fragment`.
fn parsed_into(context: &'static str, fragment: &str) -> (Document<&'static str>, NodeId) {
    let mut document = Document::parse(context, &ParseOptions::default()).unwrap();
    let item = all(&document, is_item)
        .into_iter()
        .find(|&item| is_paragraph(&document.node(first(&document, item)).unwrap().kind))
        .unwrap();
    document.parse_children(item, fragment).unwrap();
    (document, item)
}

/// The first item of the tight list in `context` whose first block is a paragraph, given `blocks` in a row, not counting separators, with the separators `parse_children` gives them. Each two are parsed apart by a blank line, or, where that would merge them, such as two lists of one kind, by an HTML comment, which is then removed with the separator after it, so that they are in a row as an edit can put them. `@` in a block is its label, unique to its place.
fn tight_item(context: &'static str, blocks: &[&str]) -> (Document<&'static str>, NodeId) {
    let blocks: Vec<String> = blocks
        .iter()
        .enumerate()
        .map(|(at, block)| block.replace('@', &format!("l{}", at)))
        .collect();
    let mut fragment = blocks[0].clone();
    for pair in blocks.windows(2) {
        let (document, item) = parsed_into(context, &format!("{}\n\n{}", pair[0], pair[1]));
        fragment.push_str(if blocks_of(&document, item).len() == 2 {
            "\n\n"
        } else {
            "\n\n<!---->\n\n"
        });
        fragment.push_str(&pair[1]);
    }
    let (mut document, item) = parsed_into(context, &fragment);
    let separator = |document: &Document<&str>, id: Option<&NodeId>| {
        id.is_some_and(|&id| matches!(document.node(id).unwrap().kind, EventKind::Separator { .. }))
    };
    for spacer in blocks_of(&document, item) {
        if !matches!(&document.node(spacer).unwrap().kind, EventKind::Html { value, .. } if value.resolve(document.source()).unwrap() == "<!---->")
        {
            continue;
        }
        let children: Vec<NodeId> = document.children(item).collect();
        let at = children.iter().position(|&id| id == spacer).unwrap();
        document.detach(spacer).unwrap();
        if separator(&document, children.get(at + 1)) {
            document.detach(children[at + 1]).unwrap();
        }
    }
    assert_eq!(
        blocks_of(&document, item).len(),
        blocks.len(),
        "{:?}",
        blocks
    );
    (document, item)
}

/// `document` with each list given the tightness and start it has in `normalized`, the same document normalized: the only change to the HTML that the tight-item rules make, as joining paragraphs in a tight list renders the same (3.4).
fn with_lists_of<'s>(
    document: &Document<&'s str>,
    normalized: &Document<&'s str>,
) -> Document<&'s str> {
    let mut expected = document.clone();
    for id in all(document, is_list) {
        let kind = &normalized.node(id).unwrap().kind;
        if let EventKind::Start(Tag::List { start, tight }) = *kind {
            if kind != &document.node(id).unwrap().kind {
                expected
                    .set_kind(id, EventKind::Start(Tag::List { start, tight }))
                    .unwrap();
            }
        }
    }
    expected
}

/// Assert that `blocks` in a row in an item of the tight list `context` normalize idempotently (3.2), change the HTML only where a list is made loose or renumbered (3.4) and round trip with `options` (3.3). With `fences: false`, indented code after a list is written after `<!---->`, which is #157.
fn assert_tight_item_settles(context: &'static str, blocks: &[&str], options: &MarkdownOptions) {
    let (document, item) = tight_item(context, blocks);
    let adjacent = adjacent_html_blocks(&document, item);
    let mut normalized = document.clone();
    normalized.normalize();
    assert!(normalized.is_normalized(), "{:?}", blocks);
    let once = snapshot(&normalized);
    let mut again = normalized.clone();
    again.normalize();
    assert_eq!(snapshot(&again), once, "{:?}", blocks);
    assert_eq!(
        html(&normalized),
        html(&with_lists_of(&document, &normalized)),
        "{:?} in {:?}",
        blocks,
        context
    );
    match round_trip(document, options, false) {
        Outcome::Pass => {}
        Outcome::Unwritable(_) if adjacent => {}
        Outcome::Rejected | Outcome::Unwritable(_) => panic!("rejected {:?}", blocks),
        Outcome::Fail(failure) => panic!(
            "{} {:?} in {:?}: {:?}\n{}\n{}",
            failure.kind, blocks, context, failure.output, failure.before, failure.after
        ),
    }
}

/// Whether `parent` holds two HTML blocks in a row, not counting separators, that the parser
/// never reads apart under the document's options: the first continues over the blank line to
/// the second, as under `html_block_blank_lines` one of kind 6 or 7 does before another, so they
/// have no spelling (3.3). An edit, such as removing the comment `tight_item` puts between them,
/// gives them. The parser decides, reading the two with a blank line between them.
fn adjacent_html_blocks(document: &Document<&str>, parent: NodeId) -> bool {
    let html: Vec<Option<&str>> = blocks_of(document, parent)
        .into_iter()
        .map(|id| match &document.node(id).unwrap().kind {
            EventKind::Html { value, block: true } => {
                Some(value.resolve(document.source()).unwrap())
            }
            _ => None,
        })
        .collect();
    html.windows(2).any(|pair| match pair {
        [Some(first), Some(second)] => {
            let source = format!("{}\n\n{}", first, second);
            let read = Document::parse(source.as_str(), document.parse_options()).unwrap();
            blocks_of(&read, read.root()).len() == 1
        }
        _ => false,
    })
}

/// One block of each kind that can be in an item, with variants where what follows or precedes it matters: paragraphs that could be read as a title, headings ATX and setext, code fenced and indented, HTML blocks of each of the seven kinds, definitions with and without a title, a table, footnote definitions, and block quotes and lists ending in a paragraph or in something else. An HTML block of kinds 1–5 that its last line does not close, which takes every line after it, is not here.
const TIGHT_ITEM_BLOCKS: [&str; 39] = [
    "a",
    "\"t\"",
    "(t)",
    "# h",
    "#\t",
    "h\\\ni\n===",
    "***",
    "```\nx\n```",
    "    x",
    "<pre>\nx\n</pre>",
    "<pre>x</pre>",
    "<!-- c -->",
    "<?x?>",
    "<!X>",
    "<![CDATA[x]]>",
    "<div>",
    "</div>",
    "<b>",
    "</b>",
    "<x-y a=\"1\">",
    "[@]: /u",
    "[@]: /u \"t\"",
    "| a |\n| - |",
    "[^@]: x",
    "[^@]: # h",
    "> q",
    "> - q",
    "> # h",
    "> <div>",
    "> a\n>\n> b",
    "- l",
    "1. o",
    "2. o",
    "- # h",
    "- <b>",
    "-     c",
    "- [ ] t",
    "1. a\n2. b",
    "- a\n\n  b",
];

const TIGHT_LISTS: [&str; 4] = [
    "- p\n- q\n",
    "1. p\n1. q\n",
    "> - p\n> - q\n",
    "- - p\n  - q\n- r\n",
];

#[test]
fn clause_3_3_tight_items_round_trip_every_pair_of_blocks() {
    for left in TIGHT_ITEM_BLOCKS {
        for right in TIGHT_ITEM_BLOCKS {
            assert_tight_item_settles(TIGHT_LISTS[0], &[left, right], &MarkdownOptions::default());
        }
    }
}

#[test]
fn clause_3_3_indented_code_in_a_list_after_a_definition_round_trips_without_fences() {
    // With `fences: false`, a nested item starting with code after a definition is written with indented code on the line after the definition, which the parser read as a paragraph (#246).
    let options = MarkdownOptions {
        fences: false,
        ..MarkdownOptions::default()
    };
    for context in TIGHT_LISTS {
        for definition in ["[@]: /u", "[@]: /u \"t\""] {
            assert_tight_item_settles(context, &[definition, "-     c"], &options);
        }
    }
}

#[test]
fn clause_3_3_tight_items_round_trip_random_blocks() {
    let options = [
        MarkdownOptions::default(),
        MarkdownOptions {
            fences: false,
            ..MarkdownOptions::default()
        },
        MarkdownOptions {
            tight_definitions: true,
            bullet: '*',
            ..MarkdownOptions::default()
        },
        MarkdownOptions {
            list_item_indent: base_markdown::IndentOptions::Tab,
            ..MarkdownOptions::default()
        },
    ];
    let mut random = Random(0x7167_4752);
    // The cases are drawn in order, and then checked on a few threads.
    let cases: Vec<(Vec<&str>, &str, usize)> = (0..SAMPLES)
        .map(|_| {
            let blocks: Vec<&str> = (0..1 + random.below(4))
                .map(|_| TIGHT_ITEM_BLOCKS[random.below(TIGHT_ITEM_BLOCKS.len())])
                .collect();
            let context = TIGHT_LISTS[random.below(TIGHT_LISTS.len())];
            (blocks, context, random.below(options.len()))
        })
        .collect();
    parallel::each(&cases, |(blocks, context, option)| {
        assert_tight_item_settles(context, blocks, &options[*option]);
    });
}

#[test]
fn clause_3_4_tight_items_loosen_where_a_block_needs_a_blank_line() {
    // Each fragment is written the same with and without `html_block_blank_lines`.
    let cases = [
        // A paragraph and a kind-7 HTML block, which cannot interrupt it (#232, #219).
        ("a\n\n <b>", "- a\n\n   <b>\n\n- q\n"),
        // A kind-7 HTML block and a heading, which it would take as a line (#232, #191).
        ("<b>\n\n#\t", "- <b>\n\n  #\n\n- q\n"),
        // A paragraph and a definition, which cannot interrupt it (#232).
        ("a\n\n[a]: /x", "- a\n\n  [a]: /x\n\n- q\n"),
        // A kind-6 HTML block and a paragraph (#191).
        ("<div>\n\na", "- <div>\n\n  a\n\n- q\n"),
    ];
    for (fragment, output) in cases {
        for options in [blank_line_html_blocks(), ParseOptions::default()] {
            let mut document = Document::parse("- p\n- q\n", &options).unwrap();
            let item = find(&document, is_item);
            document.parse_children(item, fragment).unwrap();
            let mut normalized = document.clone();
            normalized.normalize();
            let loose = html(&with_lists_of(&document, &normalized));
            assert!(loose.contains("<li>\n"), "{:?}: {}", fragment, loose);
            assert_eq!(html(&normalized), loose, "{:?}", fragment);
            assert_eq!(to_markdown(&normalized).unwrap(), output, "{:?}", fragment);
            assert!(
                matches!(
                    round_trip(document, &MarkdownOptions::default(), false),
                    Outcome::Pass
                ),
                "{:?}",
                fragment
            );
        }
    }
    // Loosening this list changes the separator after its last table, but not after
    // a table at the root or in a different list.
    assert_tight_item_settles(
        "- p\n- q\n\n| b |\n| - |\n\n- | c |\n  | - |\n- d\n",
        &["<div>", "| a |\n| - |"],
        &MarkdownOptions::default(),
    );
    // A kind 1–5 HTML block closed on its last line ends there, so the list stays tight.
    let (mut document, _) = tight_item("- p\n- q\n", &["<!-- c -->", "a"]);
    document.normalize();
    assert_eq!(to_markdown(&document).unwrap(), "- <!-- c -->\n  a\n- q\n");
    // A parsed HTML block that interrupts a paragraph after its leading spaces stays tight.
    for input in [
        "- a\n   <div>\n- q\n",
        "- a\n   <!-- c -->\n- q\n",
        "- p\n    <div>\n- q\n",
    ] {
        let document = parse(input);
        assert!(document.is_normalized(), "{:?}", input);
        assert_eq!(to_markdown(&document).unwrap(), input);
    }
    // A table after a paragraph or definition stays tight. A head row shaped like a delimiter
    // row, which would make the line before the table's head, is written with an escape.
    for (input, output) in [
        ("- [a]: /u\n  | a |\n  | --- |\n- z\n", None),
        ("- [h]: /h\n  | 'h |\n  | --- |\n- z\n", None),
        (
            "- [a]: /u\n  | - | - |\n  | --- | --- |\n- z\n",
            Some("- [a]: /u\n  | \\- | - |\n  | --- | --- |\n- z\n"),
        ),
        ("- [a]: /u\n  | \\- |\n  | --- |\n- z\n", None),
        ("- a\n  | \\- |\n  | --- |\n- z\n", None),
        (
            "- [a]: /u\n  | &#45; |\n  | --- |\n- z\n",
            Some("- [a]: /u\n  | \\- |\n  | --- |\n- z\n"),
        ),
        (
            "- [a]: /u\n  | :\\- |\n  | --- |\n- z\n",
            Some("- [a]: /u\n  | \\:- |\n  | --- |\n- z\n"),
        ),
        (
            "- [a]: /u 'x|y'\n  | - | -\\- |\n  | - | - |\n- z\n",
            Some("- [a]: /u \"x|y\"\n  | \\- | -- |\n  | --- | --- |\n- z\n"),
        ),
    ] {
        let mut document = parse(input);
        let before = html(&document);
        document.normalize();
        assert_eq!(html(&document), before, "{:?}", input);
        let written = to_markdown(&document).unwrap();
        assert_eq!(written, output.unwrap_or(input), "{:?}", input);
        assert_eq!(html(&parse(&written)), before, "{:?}", input);
    }
    let (mut document, _) = tight_item("- p\n- q\n", &["[a]: /u", "| - |\n| - |"]);
    document.normalize();
    assert_eq!(
        to_markdown(&document).unwrap(),
        "- [a]: /u\n  | \\- |\n  | --- |\n- q\n"
    );
    // Two tables, which would read back as one.
    let (mut document, _) = tight_item("- p\n- q\n", &["| a |\n| - |", "| b |\n| - |"]);
    document.normalize();
    assert_eq!(
        to_markdown(&document).unwrap(),
        "- | a |\n  | --- |\n\n  | b |\n  | --- |\n\n- q\n"
    );
}

#[test]
fn clause_3_5_copies_are_dismantled() {
    let mut document = parse("x[^a]\n\n[^a]: one\n\n[^a]: *two*\n\n    [b]: /u\n\n[b]\n");
    let copy = all(&document, |kind| {
        matches!(kind, EventKind::Start(Tag::FootnoteDefinition { .. }))
    })[1];
    let held: Vec<NodeId> = document.descendants(copy).skip(1).collect();
    let hoisted = find(&document, |kind| {
        matches!(kind, EventKind::Definition { .. })
    });
    document.normalize();
    assert_eq!(all(&document, is_definition).len(), 2);
    assert!(
        document.node(hoisted).unwrap().parent().is_some(),
        "a binding definition stays"
    );
    let link = find(&document, |kind| {
        matches!(kind, EventKind::Start(Tag::Link(_)))
    });
    assert_eq!(document.destination(link).unwrap().0, "/u");
    for id in held.into_iter().filter(|&id| id != hoisted) {
        let node = document.node(id).unwrap();
        assert!(node.parent().is_none());
        assert!(
            matches!(&node.kind, EventKind::Text(value) if value.resolve(document.source()).unwrap().is_empty())
        );
        assert_eq!(document.children(id).count(), 0);
    }
}

#[test]
fn clause_3_6_other_ids_stay_valid() {
    let mut document = parse("a\\*b\n\n# c\n");
    let paragraph_id = first(&document, document.root());
    let heading = find(&document, |kind| {
        matches!(kind, EventKind::Start(Tag::Heading(_)))
    });
    document.normalize();
    assert_eq!(first(&document, document.root()), paragraph_id);
    assert!(matches!(
        document.node(heading).unwrap().kind,
        EventKind::Start(Tag::Heading(1))
    ));
}

// 4. Settled.

#[test]
fn clause_4_1_settled_is_not_normalized() {
    let mut document = parse("a\\*b\n");
    assert!(settled(&document));
    assert!(!document.is_normalized());
    let root = document.root();
    document.append_child(root, paragraph()).unwrap();
    assert!(!settled(&document));
    document.normalize();
    assert!(settled(&document));
    assert!(document.is_normalized());
}

#[test]
fn clause_4_2_what_keeps_and_clears_settled() {
    let source = parse("Para[^n]\n\n[^n]: note\n");
    let fresh = || parse("a\n\n- b\n");
    // Kept: insert_from, failed edits, set_text, set_syntax and cloning.
    let mut document = fresh();
    let root = document.root();
    document
        .insert_from(
            root,
            None,
            &source,
            source.children(source.root()),
            &InsertOptions::default(),
        )
        .unwrap();
    assert!(settled(&document));
    // Selecting a child that is not a heading replaces nothing.
    let unchanged = fresh();
    assert!(!document
        .replace_heading_section(root, 0, &unchanged, true, false)
        .unwrap());
    assert!(settled(&document));
    let _ = document.append_child(root, text("x"));
    assert!(settled(&document));
    let text_id = find(&document, |kind| matches!(kind, EventKind::Text(_)));
    let value = format!("{}!", document.text_content(text_id));
    document.set_text(text_id, value).unwrap();
    assert!(settled(&document));
    let item = find(&document, is_item);
    document
        .set_syntax(item, Some(NodeSyntax::ListItem { spread: false }))
        .unwrap();
    assert!(settled(&document));
    assert!(settled(&document.clone()));
    // Cleared by every other successful edit.
    type Edit = fn(&mut Document<&'static str>);
    let edits: [(&str, Edit); 7] = [
        ("set_kind", |document| {
            let id = find(document, |kind| matches!(kind, EventKind::Text(_)));
            document.set_kind(id, text("z")).unwrap();
        }),
        ("append_child", |document| {
            let root = document.root();
            document.append_child(root, paragraph()).unwrap();
        }),
        ("detach", |document| {
            let id = find(document, is_paragraph);
            document.detach(id).unwrap();
        }),
        ("attach", |document| {
            let id = find(document, is_paragraph);
            document.detach(id).unwrap();
            document.normalize();
            let root = document.root();
            document.attach(root, id, None).unwrap();
        }),
        ("extract_children", |document| {
            let root = document.root();
            document.extract_children(root).unwrap();
        }),
        ("parse_children", |document| {
            let root = document.root();
            document.parse_children(root, "x").unwrap();
        }),
        ("replace_heading_section", |document| {
            let root = document.root();
            document.parse_children(root, "# h\n\nx\n").unwrap();
            document.normalize();
            let replacement = Document::parse("y\n", &ParseOptions::default()).unwrap();
            assert!(document
                .replace_heading_section(root, 0, &replacement, false, true)
                .unwrap());
        }),
    ];
    for (name, edit) in edits {
        let mut document = Document::parse("a\n\n- b\n", &ParseOptions::default()).unwrap();
        edit(&mut document);
        assert!(!settled(&document), "{}", name);
    }
}

#[cfg(feature = "serde")]
#[test]
fn clause_4_2_a_deserialized_document_is_not_settled() {
    let document = parse("a\n");
    let json = serde_json::to_string(&document).unwrap();
    let loaded: Document = serde_json::from_str(&json).unwrap();
    assert!(!settled(&loaded));
}

// 5. Output.

#[test]
fn clause_5_1_output_is_lf_terminated_and_deterministic() {
    each_input_map(|name, source, index| {
        let document = normalized_input(index);
        let output = to_markdown(document).unwrap();
        assert!(!output.contains('\r'), "{} {:?}", name, source);
        // A parsed root holds blocks.
        assert!(
            output.is_empty() || output.ends_with('\n'),
            "{} {:?}",
            name,
            source
        );
        assert_eq!(to_markdown(document).unwrap(), output);
    });
}

#[test]
fn clause_5_2_unnormalized_trees_are_written_as_they_are() {
    let mut document = parse("- a\n- b\n");
    let source = parse("Para\n");
    let item = find(&document, is_item);
    let paragraph_id = first(&document, item);
    document
        .insert_from(
            item,
            Some(paragraph_id),
            &source,
            source.children(source.root()),
            &InsertOptions::default(),
        )
        .unwrap();
    assert_eq!(all(&document, is_paragraph).len(), 3, "two stay two");
    assert_eq!(to_markdown(&document).unwrap(), "- a\n\n  Para\n- b\n");
    document.normalize();
    assert_eq!(to_markdown(&document).unwrap(), "- a\n  Para\n- b\n");
}

#[test]
fn clause_5_3_writing_errors_are_errors() {
    let deep = "> ".repeat(129);
    let document = parse(&deep);
    let error = to_markdown(&document).unwrap_err();
    assert!(format!("{:?}", error).contains("nesting-too-deep"));
    let mut document = parse("1. a\n");
    let list = find(&document, |kind| {
        matches!(kind, EventKind::Start(Tag::List { .. }))
    });
    document
        .set_kind(
            list,
            EventKind::Start(Tag::List {
                start: Some(1_000_000_000),
                tight: true,
            }),
        )
        .unwrap();
    let error = to_markdown(&document).unwrap_err();
    assert!(format!("{:?}", error).contains("list-number-too-long"));
}

#[test]
fn clause_5_4_parsed_html_is_the_parsers() {
    let options = Options::default();
    each_input(|name, source| {
        let document = parse(source);
        assert_eq!(
            html(&document),
            to_html_with_options(source, &options),
            "{} {:?}",
            name,
            source
        );
    });
}

#[test]
fn clause_5_4_render_events_rejects_references() {
    let events = [
        Event {
            kind: EventKind::Start(Tag::Document {
                line_ending: None,
                frontmatter: None,
            }),
            span: 0..0,
        },
        Event {
            kind: EventKind::Start(Tag::Paragraph),
            span: 0..0,
        },
        Event {
            kind: EventKind::Start(Tag::Link(Target::Reference(Box::new(Reference {
                kind: ReferenceKind::Shortcut,
                label: Text::Literal("a"),
            })))),
            span: 0..0,
        },
        Event {
            kind: EventKind::End(TagKind::Link),
            span: 0..0,
        },
        Event {
            kind: EventKind::End(TagKind::Paragraph),
            span: 0..0,
        },
        Event {
            kind: EventKind::End(TagKind::Document),
            span: 0..0,
        },
    ];
    let mut output = String::new();
    assert!(matches!(
        render_events(
            "",
            IntoIterator::into_iter(events).map(Ok),
            &CompileOptions::default(),
            &mut output
        ),
        Err(StreamError::InvalidValue)
    ));
    let document = parse("[a]\n\n[a]: /u\n");
    let mut output = String::new();
    render_events(
        document.source(),
        document.events(),
        &CompileOptions::default(),
        &mut output,
    )
    .unwrap();
    assert_eq!(output, "<p><a href=\"/u\">a</a></p>\n");
}

#[test]
fn clause_5_4_render_node_renders_a_fragment_with_the_documents_bindings() {
    let document = parse("[a]\n\n[a]: /u\n");
    let mut output = String::new();
    document
        .render_node(
            first(&document, document.root()),
            &CompileOptions::default(),
            &mut output,
        )
        .unwrap();
    assert_eq!(output, "<p><a href=\"/u\">a</a></p>");
}

#[test]
fn clause_5_5_normalize_markdown_is_parse_normalize_unwrap() {
    let options = MarkdownOptions {
        line_wrapping: LineWrapping::Unwrap,
        ..MarkdownOptions::default()
    };
    each_input_map(|name, source, index| {
        assert_eq!(
            normalize_markdown(source).unwrap(),
            to_markdown_with_options(normalized_input(index), &options).unwrap(),
            "{} {:?}",
            name,
            source
        );
    });
}

// 6. Edits.

#[test]
fn clause_6_1_failed_edits_change_nothing() {
    let mut document = parse("# h\n\na *b*\n\n- c\n\n[d]: /u\n");
    let root = document.root();
    let heading = first(&document, root);
    let paragraph_id = all(&document, is_paragraph)[0];
    let item = find(&document, is_item);
    let source = parse("# x\n\n[^d]\n\n[^d]: e\n");
    assert_rejected(&mut document, StreamError::InvalidNesting, |document| {
        document.set_kind(heading, EventKind::Start(Tag::BlockQuote))
    });
    assert_rejected(&mut document, StreamError::Unbalanced, |document| {
        document.attach(item, root, None)
    });
    assert_rejected(&mut document, StreamError::Unbalanced, |document| {
        document.detach(root)
    });
    assert_rejected(&mut document, StreamError::InvalidNesting, |document| {
        document.parse_children(paragraph_id, "# x")
    });
    assert_rejected(&mut document, StreamError::InvalidValue, |document| {
        document.insert_from(
            root,
            None,
            &source,
            source.children(source.root()),
            &InsertOptions {
                heading_shift: 6,
                ..InsertOptions::default()
            },
        )
    });
    assert_rejected(&mut document, StreamError::InvalidRange, |document| {
        document.set_text(paragraph_id, "x")
    });
}

#[test]
fn clause_6_2_error_kinds() {
    let mut document = parse("a\n\n- b\n\n> q\n\n[d]: /u\n\n[d]: /v\n");
    let root = document.root();
    let paragraph_id = first(&document, root);
    let text_id = first(&document, paragraph_id);
    let list = find(&document, |kind| {
        matches!(kind, EventKind::Start(Tag::List { .. }))
    });
    let item = first(&document, list);
    let quote = find(&document, |kind| {
        matches!(kind, EventKind::Start(Tag::BlockQuote))
    });
    let binding = find(&document, is_definition);
    let loose = document.append_child(root, paragraph()).unwrap();
    document.detach(loose).unwrap();
    let larger_source = "a\n\n".repeat(100);
    let larger = parse(&larger_source);
    let outside = larger.descendants(larger.root()).last().unwrap();
    let source = parse("s[^n]\n\n[^n]: other\n\n# t\n");
    let nodes: Vec<NodeId> = source.children(source.root()).collect();
    let mut with_note = parse("x[^n]\n\n[^n]: mine\n");
    let note_root = with_note.root();
    let far = Text::Source(0..10_000);

    // InvalidRange: an ID that is not in the arena, as a node or a parent.
    type Edit = fn(&mut Document<&str>, NodeId, &Document<&str>) -> Result<(), StreamError>;
    let invalid_ids: [Edit; 11] = [
        |document, id, _| document.set_kind(id, text("x")),
        |document, id, _| document.append_child(id, text("x")).map(|_| ()),
        |document, id, _| document.detach(id),
        |document, id, _| document.attach(document.root(), id, None),
        |document, id, _| {
            let paragraph_id = first(document, document.root());
            document.attach(id, paragraph_id, None)
        },
        |document, id, _| document.extract_children(id).map(|_| ()),
        |document, id, _| document.set_text(id, "x"),
        |document, id, _| document.set_syntax(id, None),
        |document, id, _| document.parse_children(id, "x").map(|_| ()),
        |document, id, source| {
            document
                .insert_from(
                    id,
                    None,
                    source,
                    source.children(source.root()),
                    &InsertOptions::default(),
                )
                .map(|_| ())
        },
        |document, id, source| {
            document
                .replace_heading_section(id, 0, source, true, true)
                .map(|_| ())
        },
    ];
    for edit in invalid_ids {
        assert_rejected(&mut document, StreamError::InvalidRange, |document| {
            edit(document, outside, &source)
        });
    }
    // A source range outside the source.
    assert_rejected(&mut document, StreamError::InvalidRange, |document| {
        document.append_child(paragraph_id, EventKind::Text(far.clone()))
    });
    assert_rejected(&mut document, StreamError::InvalidRange, |document| {
        document.set_kind(text_id, EventKind::Text(far.clone()))
    });
    // A position that is not a child of the parent.
    assert_rejected(&mut document, StreamError::InvalidRange, |document| {
        document.attach(root, loose, Some(text_id))
    });
    assert_rejected(&mut document, StreamError::InvalidRange, |document| {
        document.insert_from(
            root,
            Some(text_id),
            &source,
            nodes.iter().copied(),
            &InsertOptions::default(),
        )
    });
    // A position that is not in the arena.
    assert_rejected(&mut document, StreamError::InvalidRange, |document| {
        document.attach(root, loose, Some(outside))
    });
    assert_rejected(&mut document, StreamError::InvalidRange, |document| {
        document.insert_from(
            root,
            Some(outside),
            &source,
            nodes.iter().copied(),
            &InsertOptions::default(),
        )
    });
    // A source node that is not in the source's arena, as from another document's.
    assert!(source.node(outside).is_none());
    assert_rejected(&mut document, StreamError::InvalidRange, |document| {
        document.insert_from(root, None, &source, [outside], &InsertOptions::default())
    });
    // A node outside the source's attached document.
    let mut detached_source = parse("s\n\nt\n");
    let detached = all(&detached_source, is_paragraph)[1];
    detached_source.detach(detached).unwrap();
    assert_rejected(&mut document, StreamError::InvalidRange, |document| {
        document.insert_from(
            root,
            None,
            &detached_source,
            [detached],
            &InsertOptions::default(),
        )
    });
    // set_text of a node that is not text, and syntax for an incompatible node.
    assert_rejected(&mut document, StreamError::InvalidRange, |document| {
        document.set_text(paragraph_id, "x")
    });
    assert_rejected(&mut document, StreamError::InvalidRange, |document| {
        document.set_syntax(paragraph_id, Some(NodeSyntax::ListItem { spread: false }))
    });

    // Unbalanced: a leaf parent, an end event appended, a cycle, moving or detaching the root.
    assert_rejected(&mut document, StreamError::Unbalanced, |document| {
        document.append_child(text_id, text("x"))
    });
    assert_rejected(&mut document, StreamError::Unbalanced, |document| {
        document.attach(text_id, loose, None)
    });
    assert_rejected(&mut document, StreamError::Unbalanced, |document| {
        document.parse_children(text_id, "x")
    });
    assert_rejected(&mut document, StreamError::Unbalanced, |document| {
        document.append_child(paragraph_id, EventKind::End(TagKind::Paragraph))
    });
    assert_rejected(&mut document, StreamError::Unbalanced, |document| {
        document.attach(item, list, None)
    });
    assert_rejected(&mut document, StreamError::Unbalanced, |document| {
        document.attach(quote, root, None)
    });
    assert_rejected(&mut document, StreamError::Unbalanced, |document| {
        document.detach(root)
    });

    // InvalidNesting: what the content model does not allow there, a change of kind that
    // set_kind cannot make in place, a fragment that does not parse into what its parent holds.
    assert_rejected(&mut document, StreamError::InvalidNesting, |document| {
        document.append_child(root, text("x"))
    });
    assert_rejected(&mut document, StreamError::InvalidNesting, |document| {
        document.attach(paragraph_id, loose, None)
    });
    assert_rejected(&mut document, StreamError::InvalidNesting, |document| {
        document.set_kind(paragraph_id, EventKind::Start(Tag::Heading(1)))
    });
    assert_rejected(&mut document, StreamError::InvalidNesting, |document| {
        document.parse_children(paragraph_id, "# x")
    });

    // InvalidValue: an invalid value, a copy, a move of a definition whose label has a copy, a
    // footnote clash under Reject, a fresh identifier too long to be one.
    assert_rejected(&mut document, StreamError::InvalidValue, |document| {
        document.append_child(root, EventKind::Start(Tag::Heading(7)))
    });
    assert_rejected(&mut document, StreamError::InvalidValue, |document| {
        document.append_child(root, definition("", "/x"))
    });
    assert_rejected(&mut document, StreamError::InvalidValue, |document| {
        document.append_child(root, definition("D", "/w"))
    });
    assert_rejected(&mut document, StreamError::InvalidValue, |document| {
        document.attach(quote, binding, None)
    });
    assert_rejected(&mut with_note, StreamError::InvalidValue, |document| {
        document.insert_from(
            note_root,
            None,
            &source,
            nodes.iter().copied(),
            &InsertOptions {
                footnotes: FootnotePolicy::Reject,
                ..InsertOptions::default()
            },
        )
    });
    let long = "a".repeat(999);
    let long_source = format!("x[^{0}]\n\n[^{0}]: n\n", long);
    let mut long_note = parse(&long_source);
    let long_copy = parse(&long_source);
    let long_root = long_note.root();
    assert_rejected(&mut long_note, StreamError::InvalidValue, |document| {
        document.insert_from(
            long_root,
            None,
            &long_copy,
            long_copy.children(long_copy.root()),
            &InsertOptions::default(),
        )
    });
}

#[test]
fn clause_6_3_insert_from_copies_render_as_their_originals() {
    let source = parse("# s\n\n[l][r] x[^n]\n\n[r]: /r\n\n[^n]: note\n");
    let mut document = parse("a[^n]\n\n[^n]: mine\n");
    let root = document.root();
    let nodes: Vec<NodeId> = source.children(source.root()).collect();
    let inserted = document
        .insert_from(
            root,
            None,
            &source,
            nodes.iter().copied(),
            &InsertOptions {
                heading_shift: 1,
                ..InsertOptions::default()
            },
        )
        .unwrap();
    assert_eq!(
        inserted.footnote_definitions.len(),
        1,
        "the call brings its note"
    );
    document.normalize();
    let output = to_markdown(&document).unwrap();
    assert!(output.starts_with("## s\n"), "{}", output);
    assert!(
        output.contains("[l](/r)"),
        "a reference becomes a resource: {}",
        output
    );
    assert!(
        !output.contains("[r]:"),
        "no definition is copied: {}",
        output
    );
    assert!(output.contains("[^n-2]: note"), "relabelled: {}", output);
    assert!(output.contains("[^n]: mine"), "{}", output);
    let mut document = parse("a[^n]\n\n[^n]: mine\n");
    let root = document.root();
    assert_rejected(&mut document, StreamError::InvalidValue, |document| {
        document.insert_from(
            root,
            None,
            &source,
            nodes.iter().copied(),
            &InsertOptions {
                footnotes: FootnotePolicy::Reject,
                ..InsertOptions::default()
            },
        )
    });
}

#[test]
fn clause_6_3_same_document_moves_keep_names() {
    let mut document = parse("> [a]\n\n[a]: /1\n");
    let quote = first(&document, document.root());
    let paragraph_id = first(&document, quote);
    document.detach(paragraph_id).unwrap();
    let root = document.root();
    document.attach(root, paragraph_id, None).unwrap();
    let link = find(&document, |kind| {
        matches!(kind, EventKind::Start(Tag::Link(_)))
    });
    assert!(matches!(
        document.node(link).unwrap().kind,
        EventKind::Start(Tag::Link(Target::Reference(_)))
    ));
    assert_eq!(document.destination(link).unwrap().0, "/1");
}

// 7. Costs.

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn clause_7_1_write_and_render_are_linear() {
    assert_linear("write and render", 300, |size| {
        let source = "# h\n\na *b* [c][d] `e`\n\n- f\n  > g\n\n[d]: /u\n".repeat(size);
        let mut document = Document::parse(source, &ParseOptions::default()).unwrap();
        document.normalize();
        timed(|| {
            to_markdown(&document).unwrap();
            html(&document);
        })
    });
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn clause_7_2_issue_226_detached_lookups_are_linear() {
    assert_linear("text_content in a detached tree", 500, |size| {
        let source = "> [a]\n>\n".repeat(size) + "\n[a]: /u\n";
        let mut document = Document::parse(source, &ParseOptions::default()).unwrap();
        let quote = first(&document, document.root());
        document.detach(quote).unwrap();
        let paragraphs: Vec<NodeId> = document.children(quote).collect();
        timed(|| {
            for &paragraph_id in &paragraphs {
                document.text_content(paragraph_id);
            }
        })
    });
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn clause_7_1_edits_deep_in_phrasing_are_linear() {
    assert_linear("append_child deep in phrasing", 200, |size| {
        let mut document = parse("a\n");
        let mut parent = first(&document, document.root());
        for _ in 0..size {
            parent = document
                .append_child(parent, EventKind::Start(Tag::Emphasis))
                .unwrap();
        }
        timed(|| {
            for _ in 0..size {
                document.append_child(parent, EventKind::HardBreak).unwrap();
            }
        })
    });
}

// 8. Known gaps.

/// Assert that `source` round trips (3.3).
fn assert_round_trips(source: &str) {
    assert_round_trips_with(source, &MarkdownOptions::default());
}

/// Assert that `source` round trips with `options` (3.3).
fn assert_round_trips_with(source: &str, options: &MarkdownOptions) {
    match round_trip(parse(source), options, false) {
        Outcome::Pass => {}
        Outcome::Rejected | Outcome::Unwritable(_) => panic!("rejected {:?}", source),
        Outcome::Fail(failure) => panic!(
            "{} {:?}: {:?}\n{}\n{}",
            failure.kind, source, failure.output, failure.before, failure.after
        ),
    }
}

/// The repros of #89, #99 and #108 round trip on main, so those issues may be fixed; these keep them so.
#[test]
fn clause_3_3_issue_89_99_108_repros_round_trip() {
    for source in [
        "\\_.\\*a_a/xxmpp:(@é<",
        "http://~!~ ~~a~~",
        "- [ ] \t*<http://a.b>*em**",
        "- a\n| a | b |\n| - | - |\n",
        "> a\n| a | b |\n| - | - |\n",
        "~a~\\~(~",
    ] {
        assert_round_trips(source);
    }
}

#[test]
#[ignore = "#110: nested attention with a switched marker"]
fn gap_issue_110() {
    assert_round_trips("*a*__**c*.*****\\~**&#x61;**__");
}

#[test]
fn gap_issue_157() {
    let options = MarkdownOptions {
        fences: false,
        ..MarkdownOptions::default()
    };
    assert_round_trips_with("- a\n\n```\nx\n```\n", &options);
}

#[test]
fn gap_issue_193() {
    assert_round_trips("[x]: /1\n\n- [x]: /2\n      <div>\n");
}

/// A copy that a paragraph or heading continues whose first line would start an HTML block is a
/// carrier, as that block can be written only as the copy's continuation line, indented, so
/// parsed documents of that shape round trip, with their HTML (3.1, rule 1; #193). A complete tag
/// with more after it on its line starts no HTML block, nor one that a soft break follows, which
/// the writer writes `&#xA;` whatever its options, so its copy goes.
#[test]
fn clause_3_1_a_copy_continued_by_a_line_that_would_start_html_is_a_carrier() {
    // Each source, and the definitions left once it is normalized: the binding, and the carrier
    // where there is one.
    for (source, left) in [
        ("[x]: /1\n\n- [x]: /2\n      <div>\n", 2),
        ("> [x]: /1\n\n> [x]: /2\n> <b>\n", 2),
        ("[x]: /1\n\n- [x]: /2\n      <!-- c -->\n", 2),
        ("> [x]: /1\n\n> [x]: /2\n> <b>\n> c\n", 1),
        ("[x]: /1\n\n- [x]: /2\n      <b>\n      c\n", 1),
        ("[x]: /1\n\n[x]: /2\n<b>\nc\n", 1),
        ("> [x]: /1\n\n> [x]: /2\n> <b>\n> c\n> ===\n", 1),
        // Only the copy right before the paragraph carries it.
        ("> [x]: /1\n\n> [x]: /2\n> [x]: /3\n> <b>\n", 2),
        ("> [x]: /1\n\n> [x]: /2\n> <b>c</b> d\n", 1),
        ("> [x]: /1\n\n> [x]: /2\n> c <b>\n", 1),
    ] {
        let parsed = parse(source);
        let mut document = parsed.clone();
        document.normalize();
        assert!(document.is_normalized(), "{:?}", source);
        assert_eq!(all(&document, is_definition).len(), left, "{:?}", source);
        assert_eq!(html(&document), html(&parsed), "{:?}", source);
        assert_round_trips(source);
        // Which copies stay does not depend on the writer's options, so unwrapping lines, which
        // writes a soft break as a space, reads back as the same normalized document.
        assert_round_trips_with(
            source,
            &MarkdownOptions {
                line_wrapping: LineWrapping::Unwrap,
                ..MarkdownOptions::default()
            },
        );
    }
}

/// A loose list shows that it is loose by a blank line, but not after an item that ends in an
/// HTML block of kinds 1–5 that no line closes, which would take it in, so a copy whose blank
/// line is the only one that can show it is a carrier: `- <pre>\n- [^a]: y\n\n  [^a]: z\n` keeps
/// its second `[^a]`, and round trips with its HTML, as does a list of one item. Every parsed document of lists, unclosed
/// HTML blocks and copies like these round trips once normalized (3.1, rule 1; 3.3, #273).
#[test]
fn clause_3_1_a_copy_that_alone_shows_a_list_loose_is_a_carrier() {
    for source in [
        "- <pre>\n- [^a]: y\n\n    [^a]: z\n",
        "- <pre>\n- [^a]: y\n\n  [^a]: y\n",
        "[x]: /1\n\n1. <!--\n2. [x]: /2\n\n   [x]: /3\n",
        // A list of one item, and an item whose only blocks would be a list ending in an
        // unclosed `<pre>`, which takes the blank line, and a copy.
        "- - <pre>\n   \n   [^1]: f\n   \n   [^1]: f\n",
        "- - <pre>\n\n  [^1]: f\n\n  [^1]: f\n",
        "  1. <!-- c\n  > [^N]: n\n1. b\n   c\n\n* [^N]: n\n\n  1. <!-- c\n\n    > [d]: /d\n    > [^e]: /e\n[d]: /d\n",
        "[b]: /v\n<div>* # \n\n[b]: /v\n[b]: /v\n<b>",
        // #423.
        "[a]:u\n1. <!--\n2. [a]:u\n\n   q",
        "- [a]:u\n2. <pre\n2. [a]:u\n\n   q",
        "- + [a]:u\n  + <pre\n  [a]:u\n\n  q",
        "1. <pre\n1. [a]:u\n\n   [a]:>",
    ] {
        let parsed = parse(source);
        let mut document = parsed.clone();
        document.normalize();
        assert!(document.is_normalized(), "{:?}", source);
        assert_eq!(html(&document), html(&parsed), "{:?}", source);
        assert_round_trips(source);
    }
    let pieces = [
        "- <!--",
        "1. <pre>",
        "- [x]: /1",
        "[x]: /2",
        "  [x]: /3",
        "- [^a]: n",
        "  <pre>",
        "",
        "  p",
        "> - <pre>",
        ">   [x]: /4",
    ];
    for a in pieces {
        for b in pieces {
            for c in pieces {
                assert_round_trips(&format!("{}\n{}\n{}\n", a, b, c));
            }
        }
    }
}

/// Whether a copy carries a block is decided on the block's normalized shape: what `normalize`
/// joins and removes before or after inline HTML at its start, or whitespace that keeps a tag
/// from being alone on its line, decides it as in the parsed shape it gives (#193).
#[test]
fn clause_3_1_a_carrier_is_decided_on_the_normalized_shape() {
    use base_markdown::stream::Text as Value;
    let html = |value: &'static str| EventKind::Html {
        value: Value::Literal(value),
        block: false,
    };
    let text = |value: &'static str| EventKind::Text(Value::Literal(value));
    let code = || EventKind::Code {
        value: Value::Literal(""),
        language: None,
    };
    for (children, kept) in [
        (vec![html("<b>"), text(" "), text("x")], false),
        (vec![html("<b>"), text(" "), EventKind::HardBreak], false),
        (
            vec![EventKind::SoftBreak(Value::Literal("\n")), html("<div>")],
            true,
        ),
        (vec![code(), html("<div>")], true),
        (vec![html(""), html("<div>")], true),
        (vec![EventKind::Start(Tag::Emphasis), html("<div>")], true),
        (vec![html("<b>"), code()], true),
        (vec![html("<b>"), EventKind::Start(Tag::Emphasis)], true),
    ] {
        for source in ["[x]: /1\n\n[x]: /2\nq\n", "> [x]: /1\n\n> [x]: /2\n> q\n"] {
            let mut document =
                Document::parse(source.to_owned(), &ParseOptions::default()).unwrap();
            let paragraph = all(&document, |kind| {
                matches!(kind, EventKind::Start(Tag::Paragraph))
            })
            .pop()
            .unwrap();
            let q = document.children(paragraph).next().unwrap();
            for child in &children {
                let id = document.append_child(paragraph, child.clone()).unwrap();
                document.attach(paragraph, id, Some(q)).unwrap();
            }
            document.detach(q).unwrap();
            document.normalize();
            let context = format!("{:?} {:?}", children, source);
            assert!(document.is_normalized(), "{}", context);
            assert_eq!(
                all(&document, is_definition).len(),
                if kept { 2 } else { 1 },
                "{}",
                context
            );
            let mut again = document.clone();
            again.normalize();
            assert_eq!(
                to_markdown(&again).unwrap(),
                to_markdown(&document).unwrap(),
                "{}",
                context
            );
            assert!(
                matches!(
                    round_trip(document, &MarkdownOptions::default(), false),
                    Outcome::Pass
                ),
                "{}",
                context
            );
        }
    }
    // A copy is kept only for a block that still starts an HTML block once the rules for tight
    // items have run without it: after a paragraph, the block is joined to it, so the copy goes
    // and the list stays tight, as where no copy might carry anything; after a list, the block
    // stays a paragraph that starts an HTML block, so the copy stays.
    for (source, carried, list) in [
        ("[x]: /1\n\n- [x]: /2\n  q\n", false, false),
        ("[x]: /1\n\n- [x]: /2\n  <b> x\n", false, false),
        ("[x]: /1\n\n- [x]: /2\n      <div>\n", false, false),
        ("[x]: /1\n\n- [x]: /2\n      <div>\n", true, true),
        ("[x]: /1\n\n- [x]: /2\n      <!-- c -->\n", true, true),
    ] {
        let mut document = parse(source);
        let item = all(&document, is_item)[0];
        let copy = document.children(item).next().unwrap();
        let before = if list {
            let list = document
                .append_child(
                    item,
                    EventKind::Start(Tag::List {
                        start: None,
                        tight: true,
                    }),
                )
                .unwrap();
            let inner = document
                .append_child(list, EventKind::Start(Tag::Item { checked: None }))
                .unwrap();
            let p = document
                .append_child(inner, EventKind::Start(Tag::Paragraph))
                .unwrap();
            document
                .append_child(p, EventKind::Text(Text::Literal("i")))
                .unwrap();
            list
        } else {
            let p = document
                .append_child(item, EventKind::Start(Tag::Paragraph))
                .unwrap();
            document
                .append_child(p, EventKind::Text(Text::Literal("p")))
                .unwrap();
            p
        };
        document.attach(item, before, Some(copy)).unwrap();
        document.normalize();
        assert!(document.is_normalized(), "{:?}", source);
        let list = all(&document, is_list)[0];
        assert!(
            carried
                || matches!(
                    document.node(list).unwrap().kind,
                    EventKind::Start(Tag::List { tight: true, .. })
                ),
            "{:?}",
            source
        );
        assert_eq!(
            all(&document, is_definition).len(),
            if carried { 2 } else { 1 },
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
    // A heading written ATX needs no carrier.
    let mut document = parse("[x]: /1\n\n[x]: /2\n<b>\n===\n");
    document.normalize();
    assert_eq!(all(&document, is_definition).len(), 1);
    // An empty paragraph carries nothing, so its copy makes the tree not normalized.
    let mut document = parse("[x]: /1\n\n[x]: /2\nq\n");
    let q = all(&document, |kind| matches!(kind, EventKind::Text(_)))
        .pop()
        .unwrap();
    document.detach(q).unwrap();
    assert!(!document.is_normalized());
}

/// A heading has no carrier: one that has to be written setext and whose first line would start
/// an HTML block, which only an edit gives, is written ATX under `LineWrapping::Unwrap`, which
/// needs none, so its copy goes whatever the writer's options. The default writer then writes it
/// as the continuation line of the binding where it follows one, and otherwise refuses it (3.3;
/// #193).
#[test]
fn clause_3_1_a_heading_has_no_carrier() {
    for (source, writable) in [
        ("[x]: /1\n\n[x]: /2\nq\nx\n===\n", true),
        ("[x]: /1\n\n- [x]: /2\n  q\n  x\n  ---\n", false),
    ] {
        let mut document = parse(source);
        let heading = find(&document, |kind| {
            matches!(kind, EventKind::Start(Tag::Heading(_)))
        });
        let q = document.children(heading).next().unwrap();
        let html = document
            .append_child(
                heading,
                EventKind::Html {
                    value: Text::Literal("<div>"),
                    block: false,
                },
            )
            .unwrap();
        document.attach(heading, html, Some(q)).unwrap();
        document.detach(q).unwrap();
        document.normalize();
        assert!(document.is_normalized(), "{:?}", source);
        assert_eq!(all(&document, is_definition).len(), 1, "{:?}", source);
        let unwrap = MarkdownOptions {
            line_wrapping: LineWrapping::Unwrap,
            ..MarkdownOptions::default()
        };
        assert!(
            matches!(round_trip(document.clone(), &unwrap, false), Outcome::Pass),
            "{:?}",
            source
        );
        let outcome = round_trip(document, &MarkdownOptions::default(), false);
        assert!(
            if writable {
                matches!(outcome, Outcome::Pass)
            } else {
                matches!(outcome, Outcome::Unwritable(_))
            },
            "{:?}",
            source
        );
    }
}

/// Every parsed document of a copy continued by a line that could start an HTML block round
/// trips once normalized, in any container, after one or two copies, indented or not, before a
/// line, a setext underline or nothing (#193).
#[test]
fn clause_3_3_copies_continued_by_html_round_trip() {
    let lines = [
        "<div>",
        "<!-- c -->",
        "<?p?>",
        "<!X y>",
        "<![CDATA[x]]>",
        "<script>",
        "<pre>",
        "<b>",
        "</b>",
        "<b a=\"1\">",
        "<x:y>",
        "<div>x",
        "<b>x",
        "<b>\\",
        "<b>  ",
        "<b> c",
        "<span>x</span> y",
    ];
    for (first, rest) in [("", ""), ("> ", "> "), ("- ", "  "), ("> - ", ">   ")] {
        for copies in [1, 2] {
            for indent in ["", "    "] {
                for line in lines {
                    for after in ["", "c\n", "===\n", "---\n"] {
                        let mut source = format!("[x]: /1\n\n{}[x]: /2\n", first);
                        if copies == 2 {
                            source += &format!("{}[x]: /3\n", rest);
                        }
                        source += &format!("{}{}{}\n", rest, indent, line);
                        if !after.is_empty() {
                            source += &format!("{}{}{}", rest, indent, after);
                        }
                        assert_round_trips(&source);
                    }
                }
            }
        }
    }
}

#[test]
fn gap_issue_199() {
    let (before, after, _) = html_change("1. [ ]   \na");
    assert_eq!(after, before);
}

#[test]
fn gap_issue_208() {
    assert_round_trips("[a]: /u\n    [^b]: #\n");
}

/// A shortcut or collapsed reference reads back as one, whatever its text holds that the writer
/// would escape or spell otherwise, as a hard break (#210), and whitespace its label differs in
/// (#211).
#[test]
fn clause_3_3_shortcut_and_collapsed_references_keep_their_kind() {
    for source in [
        "[a*b]\n\n[a*b]: /u\n",
        "[a_b]\n\n[a_b]: /u\n",
        "[a<b]\n\n[a<b]: /u\n",
        "[a&b]\n\n[a&b]: /u\n",
        "[a\n  b]\n\n[a b]: /u\n",
        "> [a\n>\tb]\n\n[a b]: /u\n",
        "[PR \\#51] x\n\n[PR \\#51]: /u\n",
        "[a*b][]\n\n[a*b]: /u\n",
        "[bB  \nc][]\n\n[bb\nc]: /u\n",
        "u\n    [^b]:\n\n[a]: u\n    [^b]: #\n",
    ] {
        assert_round_trips(source);
    }
    let document = normalized("[a*b]\n\n[a*b]: /u\n");
    assert_eq!(to_markdown(&document).unwrap(), "[a*b]\n\n[a*b]: /u\n");
}

#[test]
fn gap_issue_216() {
    let mut document = parse("- a\n");
    let item = find(&document, is_item);
    document
        .append_child(
            item,
            EventKind::Separator {
                value: Text::Literal("\n"),
                conditional: false,
            },
        )
        .unwrap();
    document.normalize();
    assert!(document
        .children(item)
        .all(|id| !matches!(document.node(id).unwrap().kind, EventKind::Separator { .. })));
}

#[test]
fn gap_issue_225() {
    let (before, _, _) = html_change("[^a]\n\n[^a]: one\n\n[^b]\n\n[^a]: two [^b]\n\n[^b]: b\n");
    assert!(
        !before.contains("fnref-b-2"),
        "a back reference to a call not shown: {}",
        before
    );
}

#[test]
#[ignore = "#227: a * marker before thematic-break content writes a rule"]
fn gap_issue_227() {
    assert_round_trips("- a\n+ ***\n");
}

/// A block after a block quote, footnote definition or list that ends in an empty item, and a
/// blank line, stays in the item that holds them, as in cmark: the empty item ends at the blank
/// line, and with it nothing else (#228).
#[test]
fn clause_3_3_a_block_after_an_empty_item_in_an_item_stays_in_it() {
    // cmark 0.29.0's HTML.
    assert_eq!(
        base_markdown::to_html("- > - a\n  >\n  > -\n\n  q\n"),
        "<ul>\n<li>\n<blockquote>\n<ul>\n<li>\n<p>a</p>\n</li>\n<li></li>\n</ul>\n</blockquote>\n<p>q</p>\n</li>\n</ul>\n"
    );
    assert_eq!(
        base_markdown::to_html("- - a\n\n  > - b\n  >\n  > -\n\n  c\n"),
        "<ul>\n<li>\n<ul>\n<li>a</li>\n</ul>\n<blockquote>\n<ul>\n<li>\n<p>b</p>\n</li>\n<li></li>\n</ul>\n</blockquote>\n<p>c</p>\n</li>\n</ul>\n"
    );
    for source in [
        "- > - a\n  >\n  > -\n\n  q\n",
        "- [^F]:2.\n\n      3.\n  y\n\n  ]\n",
        "[A]:\"\n1. >-\n   >\n   >- [A]:\"\n\n   *\n",
        "- - a\n\n  > - b\n  >\n  > -\n\n  c\n",
        "- > -\n  >\n  > -\n\n    \t<?\n",
    ] {
        assert_round_trips(source);
    }
    let gfm = Document::parse("* [^h]:-\n\n      -\n  1\n\n  w\n", &ParseOptions::gfm()).unwrap();
    assert!(matches!(
        round_trip(gfm, &MarkdownOptions::default(), false),
        Outcome::Pass
    ));
    // An edit that empties the item leaves the same.
    for source in [
        "- > - a\n  >\n  > - b\n\n  q",
        "- [^F]: 2. x\n\n      3. b\n\n  ]\n",
    ] {
        let mut document = parse(source);
        let emptied = all(&document, is_paragraph)[1];
        document.detach(emptied).unwrap();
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

/// An HTML block after a detached paragraph keeps its container (#229).
#[test]
fn clause_3_3_an_html_block_keeps_its_container_after_an_edit() {
    // In the last, the outer item reads back spread, as it does with a block quote for the HTML
    // block, so only the HTML is compared: the HTML block stays out of the inner item.
    for (source, index, tree) in [
        ("- b\n    <div>", 0, true),
        ("- x\n\nb\n\n  <div>", 1, true),
        ("* - c\n    </div>\n  b\n    <div>", 1, false),
    ] {
        let mut document = parse(source);
        let detached = all(&document, is_paragraph)[index];
        document.detach(detached).unwrap();
        // The separators on both sides of the paragraph stay, and are written as one.
        let separators = all(&document, |kind| {
            matches!(kind, EventKind::Separator { .. })
        });
        for pair in separators.windows(2) {
            if document.node(pair[0]).unwrap().next_sibling() == Some(pair[1]) {
                document.detach(pair[1]).unwrap();
            }
        }
        match round_trip(document, &MarkdownOptions::default(), false) {
            Outcome::Pass => {}
            Outcome::Fail(failure) if !tree && failure.kind == "tree" => {}
            _ => panic!("{:?}", source),
        }
    }
}

/// A root emptied of its blocks takes phrasing, which makes it an inline document (1.2), as
/// `append_child` does; but no path makes a root that mixes phrasing with blocks or
/// separators, and normalizing removes a separator left first in the root.
#[test]
fn gap_issue_231() {
    let separator = || EventKind::Separator {
        value: Text::Literal("\n"),
        conditional: false,
    };
    let mut document = parse("a\n\nb\n");
    let root = document.root();
    let children = document.extract_children(root).unwrap();
    let text = first(&document, children[0]);
    document.detach(text).unwrap();
    document.attach(root, text, None).unwrap();
    assert_eq!(html(&document), "a");
    assert!(document.is_normalized());
    // It holds phrasing alone: no block or separator joins it, by any edit.
    assert!(matches!(
        document.append_child(root, EventKind::Rule),
        Err(StreamError::InvalidNesting)
    ));
    assert!(matches!(
        document.append_child(root, separator()),
        Err(StreamError::InvalidNesting)
    ));
    for &child in &children {
        assert!(matches!(
            document.attach(root, child, None),
            Err(StreamError::InvalidNesting)
        ));
        assert!(matches!(
            document.attach(root, child, Some(text)),
            Err(StreamError::InvalidNesting)
        ));
    }
    let blocks = parse("x\n\n***\n");
    for after in [None, Some(text)] {
        assert!(matches!(
            document.insert_from(
                root,
                after,
                &blocks,
                blocks.children(blocks.root()),
                &InsertOptions::default()
            ),
            Err(StreamError::InvalidNesting)
        ));
    }
    // Its events and its JSON rebuild it.
    let events: Vec<Event<'_>> = document.events().map(Result::unwrap).collect();
    let mut builder = base_markdown::AstBuilder::new();
    builder
        .consume(&mut events.into_iter().map(Ok), usize::MAX)
        .unwrap();
    assert_eq!(html(&builder.finish(document.source()).unwrap()), "a");
    #[cfg(feature = "serde")]
    {
        let json = serde_json::to_string(&document).unwrap();
        let loaded: Document = serde_json::from_str(&json).unwrap();
        assert_eq!(html(&loaded), "a");
    }
    // Copying a clone's strong after the strong of an inline document adds no separator, so
    // detaching the first leaves phrasing alone, which takes no rule (#336).
    let mut document = parse("");
    let root = document.root();
    let strong = document
        .append_child(root, EventKind::Start(Tag::Strong))
        .unwrap();
    document
        .append_child(strong, EventKind::Text(Text::Literal("a")))
        .unwrap();
    let clone = document.clone();
    document
        .insert_from(
            root,
            Some(strong),
            &clone,
            [strong],
            &InsertOptions::default(),
        )
        .unwrap();
    document.detach(strong).unwrap();
    assert!(matches!(
        document.append_child(root, EventKind::Rule),
        Err(StreamError::InvalidNesting)
    ));
    // A root whose first child is a separator holds blocks, so phrasing cannot go before it.
    let mut document = parse("");
    let root = document.root();
    let first_separator = document.append_child(root, separator()).unwrap();
    let phrasing = parse("c\n");
    let paragraph = first(&phrasing, phrasing.root());
    let c = first(&phrasing, paragraph);
    assert!(matches!(
        document.insert_from(root, None, &phrasing, [c], &InsertOptions::default()),
        Err(StreamError::InvalidNesting)
    ));
    assert!(matches!(
        document.append_child(root, EventKind::Text(Text::Literal("t"))),
        Err(StreamError::InvalidNesting)
    ));
    assert_eq!(
        document.children(root).collect::<Vec<_>>(),
        [first_separator]
    );
    // The leading separator that the issue's edits leave is removed by normalizing.
    let mut document = parse("```\nc\n```\n\n[ a ]:/3 \"t\"\n\n[é]: /5\n  \"multi\nline\"\n");
    let root = document.root();
    let code = first(&document, root);
    let definition = document.children(root).nth(2).unwrap();
    document.detach(definition).unwrap();
    document.detach(code).unwrap();
    document.attach(root, code, None).unwrap();
    assert!(matches!(
        document.node(first(&document, root)).unwrap().kind,
        EventKind::Separator { .. }
    ));
    assert!(html(&document).starts_with('\n'));
    document.normalize();
    assert!(!matches!(
        document.node(first(&document, root)).unwrap().kind,
        EventKind::Separator { .. }
    ));
    assert_eq!(html(&document), "<pre><code>c\n</code></pre>");
}

/// A table cell holds no inline HTML with a line ending, which would read back as more rows
/// (#257), or a `|` after an odd number of backslashes: the parser splits a row at each `|` that
/// an even number of backslashes precedes before it reads inline content, so HTML is written in a
/// cell with a backslash before each `|`, which the parser takes out of HTML there, as cmark-gfm
/// takes it out of the cell (#477), and no spelling reads back as a `|` after an odd number.
/// Every path that adds a node rejects such HTML there, and any other `|` stays.
#[test]
fn a_table_cell_holds_no_inline_html_that_would_end_it() {
    let html = |value: &'static str| EventKind::Html {
        value: Text::Literal(value),
        block: false,
    };
    let options = ParseOptions::gfm();
    let source = "| h |\n| - |\n| a <b> c |\n";
    let document = Document::parse(source.to_owned(), &options).unwrap();
    let cells: Vec<NodeId> = document
        .descendants(document.root())
        .filter(|&id| {
            matches!(
                document.node(id).unwrap().kind,
                EventKind::Start(Tag::TableCell)
            )
        })
        .collect();
    let cell = cells[1];
    let existing = document
        .children(cell)
        .find(|&id| matches!(document.node(id).unwrap().kind, EventKind::Html { .. }))
        .unwrap();
    for value in ["<a b=\"\\|\">", "<a\nb>", "<a b=\"\\\\\\|\">"] {
        let mut edited = document.clone();
        assert!(
            matches!(
                edited.append_child(cell, html(value)),
                Err(StreamError::InvalidNesting)
            ),
            "{:?}",
            value
        );
        assert!(
            matches!(
                edited.set_kind(existing, html(value)),
                Err(StreamError::InvalidNesting)
            ),
            "{:?}",
            value
        );
        // Outside a cell it is valid.
        let paragraph = Document::parse("p\n".to_owned(), &options).unwrap();
        let mut paragraph = paragraph;
        let p = paragraph.children(paragraph.root()).next().unwrap();
        paragraph.append_child(p, html(value)).unwrap();
    }
    // Any other `|` stays, and reads back as the HTML it is in.
    for (value, expected) in [
        ("<a b=\"|\">", "| h |\n| --- |\n| a <a b=\"\\|\"> c |\n"),
        (
            "<a b=\"\\\\|\">",
            "| h |\n| --- |\n| a <a b=\"\\\\\\|\"> c |\n",
        ),
    ] {
        let mut edited = document.clone();
        edited.set_kind(existing, html(value)).unwrap();
        let written = base_markdown::to_markdown(&edited).unwrap();
        assert_eq!(written, expected);
        let read = Document::parse(written.clone(), &options).unwrap();
        assert!(
            read.descendants(read.root()).any(|id| matches!(
                &read.node(id).unwrap().kind,
                EventKind::Html { value: read_value, block: false }
                    if read_value.resolve(read.source()).ok() == Some(value)
            )),
            "{:?}",
            written
        );
    }
    // A stream with such HTML in a cell is rejected when built, whether its value is a literal or
    // a range of the source, and when rendered.
    let built_source = "| h |\n| - |\n| <a b=\"\\|\"> |\n";
    let parsed = Document::parse(source.to_owned(), &options).unwrap();
    let mut events: Vec<Event<'_>> = parsed.events().map(Result::unwrap).collect();
    for event in &mut events {
        if matches!(event.kind, EventKind::Html { .. }) {
            event.kind = html("<a b=\"\\|\">");
        }
    }
    let mut builder = base_markdown::AstBuilder::with_options(options.clone());
    let built = builder
        .consume(&mut events.clone().into_iter().map(Ok), usize::MAX)
        .and_then(|_| builder.finish(source.to_owned()));
    assert!(matches!(built, Err(StreamError::InvalidNesting)));
    let mut ranged = events.clone();
    for event in &mut ranged {
        if matches!(event.kind, EventKind::Html { .. }) {
            event.kind = EventKind::Html {
                value: Text::Source(14..24),
                block: false,
            };
        }
    }
    assert_eq!(&built_source[14..24], "<a b=\"\\|\">");
    let mut builder = base_markdown::AstBuilder::with_options(options.clone());
    let built = builder
        .consume(&mut ranged.into_iter().map(Ok), usize::MAX)
        .and_then(|_| builder.finish(built_source.to_owned()));
    assert!(matches!(built, Err(StreamError::InvalidNesting)));
    let mut output = String::new();
    assert!(matches!(
        base_markdown::render_events(
            source,
            events.into_iter().map(Ok),
            &base_markdown::CompileOptions::gfm(),
            &mut output
        ),
        Err(StreamError::InvalidNesting)
    ));
}
