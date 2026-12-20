// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

#[path = "support/parallel.rs"]
mod parallel;
#[path = "support/sweep.rs"]
mod sweep;

use base_markdown::stream::{Event, EventKind, Tag, TagKind};
use base_markdown::{EventParser, IncrementalParser, ParseOptions};
use pretty_assertions::assert_eq;

/// Documents in which every reference follows its definition.
const CORPUS: &[&str] = &[
    "",
    "hello",
    "hello\n",
    "# Heading\n\nText *emphasis* and **bold**.\n",
    "# One\n## Two\nParagraph\n### Three\n",
    "Title\n=====\n\nSubtitle\n--------\nBody\n",
    "Title\n\n---\n\n***\n- - -\nafter\n",
    "a\n-\n",
    "a\n\n-\nb\n",
    "> quote\n>\n> second\n\nafter\n",
    "> quote\nlazy continuation\n> more\n\n> another quote\n\nend",
    "> # heading\n> - item\nlazy\n",
    "1. First\n   - nested\n2. Second\n\nAfter the list.\n",
    "- a\n- b\n\n- c\n\nparagraph\n\n* d\n+ e\n",
    "- a\n  - b\n    - c\n\n      continued\n  - d\n- e\n",
    "1. one\n1) two\n3. three\n\n10. ten\n",
    "-\n\n  foo\n- \n-\n\nbar\n",
    "- a\n\n\n- b\n",
    "a [link](https://example.com?q=x&n=2 \"title\") and ![alt *text*](a.png).\n",
    "[x]: /path \"title\"\n[y]: /other\n'multi\nline title'\n\n[link][x] and [y] and [x][] and [y]\n",
    "[x]:\n/path\n\"title\"\nparagraph after [x]\n",
    "[x]: /path 'title\n\nnot a title' [x]\n",
    "[x]: /u\n-     c\n>     d\n\n[x]: /v\n1.     e\n",
    "[x]: /u\n2. c\n-\n\n[y]: /v\n- \n    c\n",
    "> [a]: /u\n\t<div>\n\n[b]: /v\n===\n[c]: /w\nt\n---\n",
    "[a]: /u\n| b |\n| - |\n\n[c]: /w\n-\n| - |\n",
    "<https://example.com> <me@example.com>\n",
    "a &amp; &#x1f600; \\*escaped\\*\n",
    "`code` and `` a ` b `` and `a\nb`\n",
    "```rust\nfn main() {}\n```\nafter\n```\nunclosed\n",
    "~~~\ncode\n~~~\n\n````\n```\n````\n",
    "    code\n    two\n\n\n    three\nparagraph\n",
    "    code\n\n\n",
    "<div>\nhello\n</div>\n\n<!-- comment\n\nstill -->\nafter\n",
    "<div>\n\n*emphasis*\n\n</div>\n",
    // Under `html_block_blank_lines`, a later line decides whether a block continues over blank
    // lines.
    "<div>\n  <p>a</p>\n\n\n    <p>b</p>\n\n  text\n\n</div>\n",
    "- <div>\n\n      <p>\n\n  b\n",
    "line  \nbreak\\\nagain\n",
    "| a | b |\n| :- | -: |\n| c | d |\n\nafter\n",
    "paragraph\n| a | b |\n| - | - |\n| c | d |\nmore row\n\n",
    "| a |\n| - |\n# heading\n| b |\n| - |\n",
    "para\n# h\n|-|\n",
    "para\n***\n|-|\nrow\n",
    "a\n---\n|-|\n",
    // A line of only a pipe ends a table, and a line indented four columns heads one after a
    // paragraph (#343).
    "a|b\n-|-\n|\nc\n",
    "a|b\n-|-\nx\n|x\n| \n",
    "z\n    |x|y\n|-|-\nrow\n",
    "> z\n>     |x|y\n> |-|-\n> row\n",
    "- z\n\t|x|y\n  |-|-\n",
    "a\n2.     x|y\n-|-\nrow\n",
    "a\n0)     |y\n-|-\n",
    "- a\n  2.     x|y\n  -|-\n",
    "> a\n> 0)     |y\n> -|-\n",
    "a\n2.\t\tx|y\n-|-\n",
    "> z\n    |x|y\n> |-|-\n",
    "- [x] yes\n- [ ] no\n",
    "~~old~~ and www.example.com\n",
    "[^x]: Body.\n\n    indented\n\nNote[^x].\n",
    "a\r\nb\r\n\r\nc\r\n",
    "a\rb\r\r# c\r- d\r",
    "\u{feff}# bom\n\ntext\n",
    "# hello\n\n***\n",
    "tabs\tand\t\n\t- list\n\t\tcode\n",
    "```math\nx\n```\n\ntext $x$\n",
    "Para\n\n    \n\nPara\n",
];

fn options() -> Vec<ParseOptions> {
    let frontmatter = ParseOptions {
        frontmatter: true,
        ..ParseOptions::gfm()
    };
    let blank_lines = ParseOptions {
        html_block_blank_lines: true,
        ..ParseOptions::gfm()
    };
    vec![
        ParseOptions::commonmark(),
        ParseOptions::default(),
        ParseOptions::gfm(),
        frontmatter,
        blank_lines,
    ]
}

fn one_shot(source: &str, options: &ParseOptions) -> Vec<Event<'static>> {
    EventParser::new(source, options)
        .map(Result::unwrap)
        .filter(|event| {
            !matches!(
                event.kind,
                EventKind::Start(Tag::Document { .. }) | EventKind::End(TagKind::Document)
            )
        })
        .collect()
}

/// Push the pieces, checking that each delivery lies within the stable prefix.
fn incremental<'a>(
    pieces: impl IntoIterator<Item = &'a str>,
    options: &ParseOptions,
) -> Vec<Event<'static>> {
    let mut parser = IncrementalParser::new(options);
    let mut events = Vec::new();
    let mut stable = 0;
    for piece in pieces {
        let delivered: Vec<_> = parser.push(piece).collect();
        assert!(
            parser.stable_offset() >= stable,
            "the stable offset is monotonic"
        );
        stable = parser.stable_offset();
        assert!(stable <= parser.source().len());
        for event in &delivered {
            assert!(
                event.span.end <= stable,
                "{event:?} lies beyond the stable offset {stable} of {:?}",
                parser.source()
            );
        }
        events.extend(delivered);
    }
    events.extend(parser.finish());
    assert_eq!(parser.stable_offset(), parser.source().len());
    events
}

fn boundaries(source: &str) -> Vec<usize> {
    (0..=source.len())
        .filter(|&index| source.is_char_boundary(index))
        .collect()
}

/// A small deterministic generator, so failures are reproducible without a dependency.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

/// Check that every division of the source produces the events of a single push, and return them.
fn check_divisions(
    source: &str,
    options: &ParseOptions,
    random: &mut Random,
) -> Vec<Event<'static>> {
    let cuts = plan_cuts(source, random);
    check_planned_divisions(source, options, &cuts)
}

/// The random divisions that `check_divisions` checks `source` at besides every split and every
/// character, drawn from `random`, so that they can be drawn in order and checked on any thread.
fn plan_cuts(source: &str, random: &mut Random) -> Vec<Vec<usize>> {
    let points = boundaries(source);
    (0..16)
        .map(|_| {
            let mut cuts: Vec<usize> = points
                .iter()
                .copied()
                .filter(|_| random.next().is_multiple_of(4))
                .collect();
            cuts.insert(0, 0);
            cuts.push(source.len());
            cuts
        })
        .collect()
}

/// `check_divisions` with its random divisions drawn already (`plan_cuts`).
fn check_planned_divisions(
    source: &str,
    options: &ParseOptions,
    planned: &[Vec<usize>],
) -> Vec<Event<'static>> {
    let whole = incremental([source], options);
    let points = boundaries(source);
    for &point in &points {
        let divided = incremental([&source[..point], &source[point..]], options);
        assert_eq!(divided, whole, "split at {point}: {source:?}");
    }
    let characters = points.windows(2).map(|pair| &source[pair[0]..pair[1]]);
    assert_eq!(
        incremental(characters, options),
        whole,
        "characters: {source:?}"
    );
    for cuts in planned {
        let pieces = cuts.windows(2).map(|pair| &source[pair[0]..pair[1]]);
        assert_eq!(
            incremental(pieces, options),
            whole,
            "cuts {cuts:?}: {source:?}"
        );
    }
    whole
}

#[test]
fn every_division_matches_a_one_shot_parse() {
    let mut random = Random(0x9e37_79b9_7f4a_7c15);
    for options in options() {
        for source in CORPUS {
            let whole = check_divisions(source, &options, &mut random);
            assert_eq!(whole, one_shot(source, &options), "source: {source:?}");
        }
    }
}

#[test]
fn most_corpus_events_are_delivered_before_finishing() {
    let options = ParseOptions::gfm();
    let (mut early, mut total) = (0, 0);
    for source in CORPUS {
        let mut parser = IncrementalParser::new(&options);
        for (index, character) in source.char_indices() {
            let count = parser
                .push(&source[index..index + character.len_utf8()])
                .count();
            early += count;
            total += count;
        }
        total += parser.finish().count();
    }
    assert!(
        early * 3 > total,
        "only {} of {} events were delivered early",
        early,
        total
    );
}

#[test]
fn frontmatter_holds_output_until_it_closes() {
    let options = ParseOptions {
        frontmatter: true,
        ..ParseOptions::default()
    };
    let mut random = Random(7);
    for source in [
        "---\ntitle: x\n---\n# Heading\n\ntext\n",
        "---\n\ntext\n\nmore\n",
        "+++\na = 1\n+++\n\ntext\n",
        "# no frontmatter\n\n---\n",
    ] {
        let whole = check_divisions(source, &options, &mut random);
        assert_eq!(whole, one_shot(source, &options), "source: {source:?}");
    }
    let mut parser = IncrementalParser::new(&options);
    assert_eq!(parser.push("---\ntitle: x\n\nbody\n\n").count(), 0);
    // Frontmatter is the root's, not an event, so it is read once it closes.
    assert_eq!(parser.frontmatter(), None);
    assert_eq!(parser.push("---\n\n").count(), 0);
    assert_eq!(parser.frontmatter(), Some("title: x\n\nbody\n\n"));
    // The closing fence alone does not show the block is complete: the frontmatter is read once
    // the next complete line arrives, or at the end.
    for (rest, read) in [("\n", true), ("# a\n", true), ("a\n", true), ("a", false)] {
        let mut parser = IncrementalParser::new(&options);
        assert_eq!(parser.push("---\na\n---\n").count(), 0);
        assert_eq!(parser.frontmatter(), None);
        parser.push(rest).count();
        assert_eq!(parser.frontmatter().is_some(), read, "{:?}", rest);
        parser.finish().count();
        assert_eq!(parser.frontmatter(), Some("a\n"));
    }
    // Fences that cannot open frontmatter are ordinary blocks.
    for opening in ["```\n", "~~~\n", "```a`b\n"] {
        let mut parser = IncrementalParser::new(&options);
        let source = format!("{opening}code\n{}\n\npara\n\n", opening.trim_end());
        assert!(parser.push(&source).next().is_some(), "{:?}", source);
    }
}

/// Extract the inputs of the generated `CommonMark` specification test.
fn specification() -> Vec<String> {
    let source = include_str!("commonmark.rs");
    let pattern =
        regex::Regex::new(r####"(?s)to_html_with_options\(\s*r###"(.*?)"###"####).unwrap();
    pattern
        .captures_iter(source)
        .map(|capture| capture[1].to_string())
        .collect()
}

#[test]
fn specification_examples_are_independent_of_division() {
    let examples = specification();
    assert!(examples.len() > 600);
    let mut random = Random(0x2545_f491_4f6c_dd1d);
    for options in [
        ParseOptions::commonmark(),
        ParseOptions::default(),
        ParseOptions::gfm(),
    ] {
        for source in &examples {
            let whole = check_divisions(source, &options, &mut random);
            // Forward references resolve only in a one-shot parse.
            if !source.contains("]:") {
                assert_eq!(whole, one_shot(source, &options), "source: {source:?}");
            }
        }
    }
}

fn delivered(parser: &mut IncrementalParser<'_>, text: &str) -> Vec<Event<'static>> {
    parser.push(text).collect()
}

fn starts(events: &[Event<'static>]) -> Vec<TagKind> {
    events
        .iter()
        .filter_map(|event| match &event.kind {
            EventKind::Start(tag) => Some(tag.kind()),
            _ => None,
        })
        .collect()
}

#[test]
fn blocks_are_delivered_once_closed() {
    let options = ParseOptions::gfm();
    let mut parser = IncrementalParser::new(&options);
    assert!(delivered(&mut parser, "First paragraph").is_empty());
    assert!(delivered(&mut parser, " continues.\n").is_empty());
    let events = delivered(&mut parser, "\n");
    assert_eq!(starts(&events), [TagKind::Paragraph]);
    assert_eq!(parser.stable_offset(), "First paragraph continues.\n".len());

    // An ATX heading after a blank line is complete at its line ending.
    assert!(delivered(&mut parser, "## Heading").is_empty());
    let events = delivered(&mut parser, "\n");
    assert!(matches!(events[0].kind, EventKind::Separator { .. }));
    assert_eq!(starts(&events), [TagKind::Heading]);

    // A closed fence is complete at its closing line.
    assert!(delivered(&mut parser, "```\ncode\n").is_empty());
    let events = delivered(&mut parser, "```\n");
    assert!(events.iter().any(|event| matches!(
        event.kind,
        EventKind::CodeBlock {
            unclosed: false,
            ..
        }
    )));

    // A list waits for its end, since later items determine its tightness.
    assert!(delivered(&mut parser, "- one\n- two\n\n").is_empty());
    assert!(delivered(&mut parser, "- three\n\n").is_empty());
    let events = delivered(&mut parser, "After.\n");
    assert_eq!(
        starts(&events),
        [
            TagKind::List,
            TagKind::Item,
            TagKind::Paragraph,
            TagKind::Item,
            TagKind::Paragraph,
            TagKind::Item,
            TagKind::Paragraph
        ]
    );
    assert!(matches!(
        events
            .iter()
            .find(|event| matches!(event.kind, EventKind::Start(_)))
            .unwrap()
            .kind,
        EventKind::Start(Tag::List { tight: false, .. })
    ));
}

#[test]
fn reinterpreting_lines_are_held_back() {
    let options = ParseOptions::gfm();

    // A setext underline turns the preceding paragraph into a heading.
    let mut parser = IncrementalParser::new(&options);
    assert!(delivered(&mut parser, "Title\n").is_empty());
    assert!(delivered(&mut parser, "===\n").is_empty());
    assert_eq!(starts(&delivered(&mut parser, "\n")), [TagKind::Heading]);

    // A delimiter row turns the preceding line into a table header.
    let mut parser = IncrementalParser::new(&options);
    assert!(delivered(&mut parser, "Intro\n| a | b |\n").is_empty());
    assert!(delivered(&mut parser, "| - | - |\n| 1 | 2 |\n").is_empty());
    let events = delivered(&mut parser, "\n");
    assert_eq!(starts(&events)[..2], [TagKind::Paragraph, TagKind::Table]);

    // An incomplete line may still become a heading marker or continuation.
    let mut parser = IncrementalParser::new(&options);
    assert!(delivered(&mut parser, "a\n#").is_empty());
    assert!(delivered(&mut parser, "b\n").is_empty());

    // A lazy continuation line extends the block quote.
    let mut parser = IncrementalParser::new(&options);
    assert!(delivered(&mut parser, "> quote\n").is_empty());
    assert!(delivered(&mut parser, "lazy\n").is_empty());
    assert_eq!(
        starts(&delivered(&mut parser, "\n")),
        [TagKind::BlockQuote, TagKind::Paragraph]
    );

    // A trailing carriage return may begin a CRLF line ending.
    let mut parser = IncrementalParser::new(&options);
    assert!(delivered(&mut parser, "a\r\n\r").is_empty());
    assert_eq!(starts(&delivered(&mut parser, "\n")), [TagKind::Paragraph]);
}

#[test]
fn references_resolve_against_earlier_definitions() {
    let options = ParseOptions::gfm();
    let link = |events: &[Event<'static>]| {
        events
            .iter()
            .any(|event| matches!(event.kind, EventKind::Start(Tag::Link { .. })))
    };

    let backward = "[x]: /url\n\n[x]\n";
    assert!(link(&incremental([backward], &options)));

    // A forward reference to a later document-level block stays literal, however the text is divided.
    let forward = "[x]\n\n[x]: /url\n";
    assert!(link(&one_shot(forward, &options)));
    assert!(!link(&incremental([forward], &options)));
    assert!(!link(&incremental(["[x]\n\n", "[x]: /url\n"], &options)));

    // Definitions inside the same document-level block resolve in either order.
    let nested = "> [x]\n>\n> [x]: /url\n";
    assert!(link(&incremental([nested], &options)));
    assert_eq!(incremental([nested], &options), one_shot(nested, &options));

    let footnote = "Note[^a].\n\n[^a]: Body.\n";
    let footnote_call = |events: &[Event<'static>]| {
        events
            .iter()
            .any(|event| matches!(event.kind, EventKind::FootnoteReference { .. }))
    };
    assert!(footnote_call(&one_shot(footnote, &options)));
    assert!(!footnote_call(&incremental([footnote], &options)));
}

#[test]
fn debug_output_summarizes_the_parser() {
    let options = ParseOptions::default();
    let mut parser = IncrementalParser::new(&options);
    parser.push("# a\n\nb").count();
    let debug = format!("{parser:?}");
    assert!(debug.starts_with("IncrementalParser {"), "{}", debug);
    assert!(debug.contains("stable: 4"), "{}", debug);
}

#[test]
fn pushing_after_finish_panics() {
    let options = ParseOptions::default();
    let mut parser = IncrementalParser::new(&options);
    assert_eq!(parser.finish().count(), 0);
    assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = parser.push("text");
    }))
    .is_err());
    assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = parser.finish();
    }))
    .is_err());
}

/// Lines that open, continue, interrupt or reinterpret blocks, combined at random.
const LINES: &[&str] = &[
    "",
    "text",
    "text [a] *em",
    "phasis* `co",
    "de`",
    "- item",
    "  continued",
    "    indented",
    "* star",
    "1. one",
    "2) two",
    "> quote",
    ">",
    "> - quoted item",
    "---",
    "===",
    "***",
    "# heading",
    "## h ##",
    "```",
    "~~~",
    "```rust",
    "$$",
    "| a | b |",
    "|-|-|",
    "| - |",
    "a | b",
    "[a]: /url",
    "[a]:",
    "'title'",
    "\"open title",
    "[^n]: note",
    "<div>",
    "</div>",
    "<!--",
    "-->",
    "<a href=\"x\">",
    "\t- tab item",
    "\t\tcode",
    "-",
    "1.",
    "[a]",
    "Setext",
    "  - nested",
    "      deep",
    "> > nested",
    ">     code",
    "> ```",
    "- > quote",
    "- ```",
    "  ```",
    "   - three",
    "- [a]: /url",
    "2. c",
    "\t<div>",
    "> [a]: /url",
    "> | a |",
    "> |-|",
    "- | a |",
    "  |-|",
    "> # h",
    "> ---",
    "+++",
    "  # h",
    "- # h",
    "<pre>",
    "</pre>",
    "> <div>",
    "- [ ] task",
    "www.example.com",
    "~~strike~~",
    "\\",
    "  ",
    "\t",
];

#[test]
fn random_documents_are_independent_of_division() {
    let mut random = Random(0x1234_5678_9abc_def1);
    let endings = ["\n", "\n", "\n", "\r\n", "\r"];
    let options = options();
    // The documents and their divisions are drawn in order, and then checked on a few threads.
    // 500 documents, each checked at every division, or 2,000 where the sweeps run at their full
    // size, as `cargo bake test:fuzz` runs them (#201); the corpus and the specification examples
    // are checked at every division in every run.
    let cases: Vec<(String, usize, Vec<Vec<usize>>)> = (0..sweep::size(500, 2000))
        .map(|_| {
            let mut source = String::new();
            for _ in 0..(random.next() % 16) {
                source.push_str(LINES[(random.next() % LINES.len() as u64) as usize]);
                source.push_str(endings[(random.next() % endings.len() as u64) as usize]);
            }
            if random.next().is_multiple_of(3) {
                source.push_str(LINES[(random.next() % LINES.len() as u64) as usize]);
            }
            let option = (random.next() % options.len() as u64) as usize;
            let cuts = plan_cuts(&source, &mut random);
            (source, option, cuts)
        })
        .collect();
    parallel::each(&cases, |(source, option, cuts)| {
        let options = &options[*option];
        let whole = check_planned_divisions(source, options, cuts);
        if !source.contains("]:") {
            assert_eq!(whole, one_shot(source, options), "source: {source:?}");
        }
    });
}

/// Blocks that stay open over many lines, and runs of blocks that depend on their predecessors,
/// each followed by a block that closes them.
fn long_open_blocks(count: usize) -> Vec<String> {
    let repeat = |head: &str, body: &str, tail: &str| head.to_string() + &body.repeat(count) + tail;
    vec![
        repeat("", "word *em\n", "\nafter\n"),
        repeat("", "a | b\n", "|-|-|\nrow\n\nafter\n"),
        repeat("[", "word\n", "]: /u\n\n[word]\n"),
        repeat("> a\n", "b\n", "\nafter\n"),
        repeat("```\n", "x\n", "```\nafter\n"),
        repeat("````\n", "```\n", "````\nafter\n"),
        repeat("- ```\n", "  x\n", "\nafter\n"),
        repeat("", "    x\n\n", "after\n"),
        repeat("<div>\n", "x\n", "\nafter\n"),
        repeat("<div>\n", "\n", "</div>\nafter\n"),
        repeat("<div>\n", "\n<p>\n", "\nafter\n"),
        repeat("<!--\n", "\n", "-->\nafter\n"),
        repeat("> <div>\n", ">\n", "after\n"),
        repeat("- <div>\n", "\n  <p>\n", "\nafter\n"),
        repeat("", "- a\n", "\nafter\n"),
        repeat("", "- a\n\n", "after\n"),
        repeat("", "1. a\n   - b\n     - c\n", "\nafter\n"),
        repeat("", "> a\n>\n", "\nafter\n"),
        repeat("| a |\n|-|\n", "| b |\n", "\nafter\n"),
        repeat("[^n]: a\n", "\n    b\n", "\nafter [^n]\n"),
        repeat("", "[a]: /u\n", "\n[a]\n"),
        repeat("", "[a]:\n/u\n't'\n", "\n[a]\n"),
        repeat("", "[a]: /u\n", "===\n|-|\nafter\n"),
        repeat("---\n", "a: b\n", "---\n# after\n"),
        repeat("---\n", "a: b\n", "\nafter\n"),
        repeat("", "a\r\n", "\r\n# after\r\n"),
        repeat("", "a\r", "\r# after\r"),
    ]
}

#[test]
fn long_open_blocks_are_independent_of_division() {
    let mut random = Random(0x0bad_cafe_f00d_d00d);
    // The divisions are drawn in order, and then checked on a few threads.
    let mut cases = Vec::new();
    for options in options() {
        for source in long_open_blocks(24) {
            let cuts = plan_cuts(&source, &mut random);
            cases.push((options.clone(), source, cuts));
        }
    }
    parallel::each(&cases, |(options, source, cuts)| {
        let whole = check_planned_divisions(source, options, cuts);
        if !source.contains("]:") {
            assert_eq!(whole, one_shot(source, options), "source: {source:?}");
        }
    });
}

#[test]
fn tables_ended_by_their_cell_limit_are_independent_of_division() {
    // A head of 129 columns, then rows of one cell, which lack 128 each: the 129th row crosses
    // the 16,384 cells that a table adds to narrow rows, and the next line ends the table, so the
    // count must carry over from one push to the next.
    let options = ParseOptions::default();
    let mut random = Random(0x7ab1_e5ca_1ab1_e000);
    for (prefix, indent) in [("", ""), ("> ", "> "), ("- ", "  ")] {
        for (rows, after) in [(129, ""), (130, "z\n"), (129, "|x|y\n|-|-\n|z\n")] {
            let mut source = format!(
                "{prefix}{}\n{indent}{}\n",
                "|a".repeat(129),
                "|-".repeat(129)
            );
            let around = source.len() + (indent.len() + 2) * 126;
            source += &format!("{indent}r\n").repeat(rows);
            for line in after.lines() {
                source += &format!("{indent}{line}\n");
            }
            let whole = one_shot(&source, &options);
            assert_eq!(incremental([source.as_str()], &options), whole);
            // Every split from three rows before the limit to the end.
            for point in around..=source.len() {
                assert_eq!(
                    incremental([&source[..point], &source[point..]], &options),
                    whole,
                    "split at {point}: {source:?}"
                );
            }
            assert_eq!(
                incremental(source.split_inclusive('\n'), &options),
                whole,
                "lines: {source:?}"
            );
            let bytes = boundaries(&source);
            assert_eq!(
                incremental(
                    bytes.windows(2).map(|pair| &source[pair[0]..pair[1]]),
                    &options
                ),
                whole,
                "characters: {source:?}"
            );
            let mut cuts: Vec<usize> = bytes
                .iter()
                .copied()
                .filter(|_| random.next().is_multiple_of(16))
                .collect();
            cuts.insert(0, 0);
            cuts.push(source.len());
            assert_eq!(
                incremental(
                    cuts.windows(2).map(|pair| &source[pair[0]..pair[1]]),
                    &options
                ),
                whole,
                "cuts {cuts:?}: {source:?}"
            );
        }
    }
}

#[test]
fn leaking_the_events_of_a_push_discards_them() {
    // A push's events are pulled as its iterator yields them, and the iterator releases the
    // delivered blocks when it is dropped, or the next call does when it was leaked, so leaking
    // it discards its events as dropping it does, and the events after it are those of the push
    // that yields them all.
    let options = ParseOptions::default();
    let pieces = [
        "# a\n\nb\n",
        "c\n\n",
        "| x |\n| - |\n| y |\n",
        "\nz\n",
        "> q\n",
    ];
    let run = |leak: Option<bool>| {
        let mut parser = IncrementalParser::new(&options);
        let mut events = Vec::new();
        for (index, piece) in pieces.iter().enumerate() {
            let delivered = parser.push(piece);
            match leak {
                Some(true) if index % 2 == 0 => core::mem::forget(delivered),
                Some(false) if index % 2 == 0 => drop(delivered),
                _ => events.push(delivered.collect::<Vec<_>>()),
            }
        }
        events.push(parser.finish().collect());
        events
    };
    let all = run(None);
    let kept = vec![all[1].clone(), all[3].clone(), all[5].clone()];
    assert!(kept.iter().all(|events| !events.is_empty()));
    assert_eq!(run(Some(false)), kept);
    assert_eq!(run(Some(true)), kept);
}

#[test]
fn events_can_be_held_across_threads_and_unwinding() {
    // The iterators of a push and `finish` can be held across an `.await` in a task that may move
    // between threads, and the parsers too. They stay unwind safe, as a panic while they yield
    // events leaves the parser as dropping them does.
    fn check<T: Send + Sync + Unpin + std::panic::UnwindSafe + std::panic::RefUnwindSafe>(_: &T) {}
    fn threads<T: Send + Sync>(_: &T) {}
    let options = ParseOptions::default();
    let mut parser = IncrementalParser::new(&options);
    check(&parser);
    threads(&EventParser::new("a", &options));
    let events = parser.push("a\n\nb");
    // A push that settles a block does not know how many events it gives, and one that settles
    // none knows that it gives none.
    assert_eq!(events.size_hint(), (0, None));
    check(&events);
    drop(events);
    let events = parser.push("c");
    assert_eq!(events.size_hint(), (0, Some(0)));
    drop(events);
    let events = parser.finish();
    assert_eq!(events.size_hint(), (0, None));
    check(&events);
    drop(events);
    // Frontmatter alone is settled once the line after it arrives, and gives no event.
    let options = ParseOptions {
        frontmatter: true,
        ..ParseOptions::default()
    };
    let mut parser = IncrementalParser::new(&options);
    let events = parser.push("---\na: b\n---\nc\n");
    assert_eq!(events.size_hint(), (0, None));
    assert_eq!(events.count(), 0);
    assert_eq!(parser.frontmatter(), Some("a: b\n"));
}

#[test]
fn empty_tasks_are_independent_of_division() {
    // A marker is a task before whitespace or the end of its paragraph, which may arrive in a
    // later piece, as may what makes it text (#199).
    let mut random = Random(0x2545_f491_4f6c_dd1d);
    let sources = [
        "- [ ]",
        "- [x]\n",
        "- [ ]x\n",
        "- [ ] x\n",
        "- [x](u)\n",
        "- [ ]\n  a\n",
        "- [ ]\n\n- [X] b\n",
        "> - [ ]\n",
        // A definition first, as one in a later block binds nothing here.
        "[x]: /d\n\n- [x]\n",
        "- [x]: /u\n",
    ];
    for options in options() {
        for source in sources {
            let whole = check_divisions(source, &options, &mut random);
            assert_eq!(whole, one_shot(source, &options), "source: {source:?}");
        }
    }
    let checked = |pieces: &[&str], options: &ParseOptions| {
        incremental(pieces.iter().copied(), options)
            .into_iter()
            .find_map(|event| match event.kind {
                EventKind::Start(Tag::Item { checked, .. }) => Some(checked),
                _ => None,
            })
            .expect("an item")
    };
    let gfm = ParseOptions::gfm();
    assert_eq!(checked(&["- [ ]", "\n"], &gfm), Some(false));
    assert_eq!(checked(&["- [x]", ""], &gfm), Some(true));
    assert_eq!(checked(&["- [ ]", "x\n"], &gfm), None);
    assert_eq!(checked(&["- [x]", "(u)"], &gfm), None);
    assert_eq!(checked(&["- [ ]", "\n", "  a\n"], &gfm), Some(false));
    assert_eq!(checked(&["- [ ]", "\n"], &ParseOptions::commonmark()), None);
}
