// Released under the MIT License.
// Copyright, 2026-2027, by Samuel Williams.

//! Deterministic measures of the work of incremental parsing, which must stay linear in the
//! input however it is divided.
use super::IncrementalParser;
use crate::ParseOptions;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::convert::TryFrom;

/// Documents whose blocks stay open, or that are runs of blocks that depend on their
/// predecessors, over `count` repetitions, each a line or a few, under the options at the
/// index into `options` (`linear_options`).
fn long_documents(count: usize) -> Vec<(&'static str, String, usize)> {
    let repeat =
        |head: &str, body: &str, tail: &str| String::from(head) + &body.repeat(count) + tail;
    let long = |text: &str| text.repeat(200) + "\n";
    let mut documents = Vec::new();
    for options in 0..3 {
        for (name, source) in [
            ("paragraph", repeat("", "word\n", "")),
            ("Unicode paragraph", repeat("", "wörd ✓\n", "")),
            ("paragraph of long lines", repeat("", &long("w"), "")),
            ("fence of long lines", repeat("```\n", &long("x"), "")),
            (
                "HTML after a long blank line",
                repeat(&(String::from("<div>\n") + &long(" ")), "\n", ""),
            ),
            (
                "HTML over long blank lines",
                repeat("<div>\n", &(long(" ") + "<p>\n"), ""),
            ),
            (
                "table of long rows",
                repeat("| a |\n|-|\n", &(String::from("|") + &long("b")), ""),
            ),
            ("table-like paragraph", repeat("", "a | b\n", "")),
            ("bracketed paragraph", repeat("[", "word\n", "")),
            ("lazy quote", repeat("> a\n", "b\n", "")),
            ("fence", repeat("```\n", "x\n", "")),
            ("fence of short fences", repeat("````\n", "```\n", "````\n")),
            ("fence in a list", repeat("- ```\n", "  x\n", "")),
            ("indented code", repeat("", "    x\n\n", "")),
            ("HTML", repeat("<div>\n", "x\n", "")),
            ("HTML blank lines", repeat("<div>\n", "\n", "")),
            ("HTML over blank lines", repeat("<div>\n", "\n<p>\n", "")),
            ("HTML comment", repeat("<!--\n", "\n", "-->\n")),
            ("HTML in a quote", repeat("> <div>\n", ">\n", "")),
            ("list", repeat("", "- a\n", "")),
            ("loose list", repeat("", "- a\n\n", "")),
            ("nested list", repeat("", "- a\n  - b\n    - c\n", "")),
            ("quote", repeat("", "> a\n>\n", "")),
            ("table", repeat("| a |\n|-|\n", "| b |\n", "")),
            ("footnote", repeat("[^n]: a\n", "\n    b\n", "")),
            ("definitions", repeat("", "[a]: /u\n", "")),
            ("titled definitions", repeat("", "[a]:\n/u\n't'\n", "")),
            (
                "definitions under a heading",
                repeat("", "[a]: /u\n", "===\n"),
            ),
            ("frontmatter", repeat("---\n", "a: b\n", "---\n")),
            ("unclosed frontmatter", repeat("---\n", "a: b\n", "")),
            ("closed blocks", repeat("", "# h\n\np\n\n```\nc\n```\n", "")),
        ] {
            documents.push((name, source, options));
        }
    }
    documents
}

fn linear_options() -> [ParseOptions; 3] {
    [
        ParseOptions::commonmark(),
        ParseOptions {
            frontmatter: true,
            ..ParseOptions::gfm()
        },
        ParseOptions {
            frontmatter: true,
            html_block_blank_lines: true,
            ..ParseOptions::gfm()
        },
    ]
}

/// Divide `source` into lines, characters and random pieces, and return the work of parsing it
/// for each division (`State::examined`): the length of the lines that block preparation
/// examined, counting a line each time it was, the containers it visited for each, the length of
/// the lines it read for definitions, counting a line each time a definition's scan read it, and
/// the events that delivery pulled, including those of blocks delivered again.
fn examined(source: &str, options: &ParseOptions) -> [usize; 3] {
    let run = |pieces: &mut dyn Iterator<Item = &str>| {
        // The events are pulled, as delivery produces them only as they are.
        let mut parser = IncrementalParser::new(options);
        for piece in pieces {
            parser.push(piece).for_each(drop);
        }
        parser.finish().for_each(drop);
        parser.preparation.examined()
    };
    let mut state = 0x2545_f491_4f6c_dd1d_u64;
    let mut cuts = vec![0];
    while let Some(&last) = cuts.last() {
        if last == source.len() {
            break;
        }
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let mut cut = (last + 1 + usize::try_from(state % 16).unwrap()).min(source.len());
        while !source.is_char_boundary(cut) {
            cut += 1;
        }
        cuts.push(cut);
    }
    [
        run(&mut source.split_inclusive('\n')),
        run(&mut source
            .char_indices()
            .map(|(index, character)| &source[index..index + character.len_utf8()])),
        run(&mut cuts.windows(2).map(|pair| &source[pair[0]..pair[1]])),
    ]
}

#[test]
fn work_per_byte_is_bounded() {
    let options = linear_options();
    // Each document is checked on its own, on a few threads.
    crate::test_parallel::each(&long_documents(400), |&(name, ref source, index)| {
        for (division, examined) in ["lines", "characters", "pieces"]
            .iter()
            .zip(examined(source, &options[index]))
        {
            // Each line is examined once when it is taken, again when a block that ends
            // before it looks ahead, and once more after a preparation suspended at it, and
            // these shapes need at most 6.5 units of work per byte; re-preparing the open block
            // for every line takes about 200 times as much here.
            assert!(
                examined <= 12 * source.len(),
                "{} by {} under options {}: {} units of work for {} bytes",
                name,
                division,
                index,
                examined,
                source.len()
            );
        }
    });
}

#[test]
fn work_grows_linearly() {
    // Doubling the document doubles the work, but for a few lines at its ends, independent
    // of the bound above; re-preparing the open block for every line quadruples it.
    let options = linear_options();
    let documents: Vec<_> = long_documents(200)
        .into_iter()
        .zip(long_documents(400))
        .collect();
    // Each document is checked on its own, on a few threads.
    crate::test_parallel::each(&documents, |((name, small, index), (_, large, _))| {
        let small = examined(small, &options[*index]);
        let large = examined(large, &options[*index]);
        for (&small, &large) in small.iter().zip(large.iter()) {
            assert!(
                large <= 2 * small + small / 16,
                "{} under options {}: {} then {} units of work",
                name,
                index,
                small,
                large
            );
        }
    });
}

#[test]
fn delivered_blocks_are_released() {
    // The nodes of a block and those of the next one, and the arena may hold twice as many.
    let options = ParseOptions {
        frontmatter: true,
        ..ParseOptions::gfm()
    };
    for block in [
        "# h\n",
        "p\n\n",
        "- a\n- b\n\np\n\n",
        "> a\n> b\n\n",
        "```\nx\ny\n```\n",
        "    x\n\np\n",
        "| a |\n|-|\n| b |\n\n",
        "[a]: /u\n\n",
        "<div>\n\n",
        "a\n***\n",
    ] {
        let mut parser = IncrementalParser::new(&options);
        let _ = parser.push("---\na: b\n---\n");
        let mut most = (0, 0);
        for _ in 0..500 {
            for line in block.split_inclusive('\n') {
                let _ = parser.push(line);
                let (nodes, blocks) = parser.preparation.retained();
                most = (most.0.max(nodes), most.1.max(blocks));
            }
        }
        let _ = parser.finish();
        assert!(
            most.0 <= 40 && most.1 <= 12,
            "{:?}: retained {:?}",
            block,
            most
        );
    }
}

#[test]
fn deep_containers_with_blank_lines_are_linear() {
    // A blank line continues every open list item and footnote definition, and visiting each of
    // them for each blank line would take work in the depth of the nest for every line (#319).
    let options = linear_options();
    let shapes: [(&str, &str, &str); 10] = [
        ("", "- ", "a\n"),
        ("", "1. ", "a\n"),
        ("", "[^a]: ", "a\n"),
        ("", "- ", "a\n \t \n"),
        ("> ", "- ", "a\n>\n"),
        ("", "- ", "> a\n"),
        ("", "[^a]: - ", "```\n"),
        ("", "- ", "    x\n"),
        ("", "- ", "<div>\n"),
        ("", "1. ", "-\n"),
    ];
    for (prefix, opener, content) in shapes {
        // The blank lines repeat the line after the content, or are empty without one.
        let (first, blank) = content.split_at(content.find('\n').unwrap() + 1);
        let blank = if blank.is_empty() { "\n" } else { blank };
        let source = |depth: usize| {
            String::from(prefix) + &opener.repeat(depth) + first + &blank.repeat(2 * depth)
        };
        for (index, options) in options.iter().enumerate() {
            let small = examined(&source(200), options);
            let large = examined(&source(400), options);
            for (&small, &large) in small.iter().zip(large.iter()) {
                assert!(
                    large <= 2 * small + small / 16,
                    "{:?} under options {}: {} then {} for twice the depth",
                    (prefix, opener, content),
                    index,
                    small,
                    large
                );
            }
        }
    }
}

#[test]
fn rows_narrower_than_their_head_are_linear() {
    // A head of `n` columns and `n` rows of one cell, each pushed in pieces: the rows hold only
    // their own cells, and the table ends once they lack 16,384 cells of its columns (#320, #342),
    // and the lines after it are a paragraph, so a table of twice the width takes about the same
    // work for its rows, and its paragraph twice the work.
    let options = ParseOptions::default();
    let source = |n: usize| "|a".repeat(n) + "\n" + &"|-".repeat(n) + "\n" + &"b\n".repeat(n);
    let small = examined(&source(400), &options);
    let large = examined(&source(800), &options);
    for (&small, &large) in small.iter().zip(large.iter()) {
        assert!(
            large <= 2 * small + small / 16,
            "{} then {} units of work for twice the width",
            small,
            large
        );
    }
}

#[test]
fn blocks_are_delivered_as_they_are_pulled() {
    // A push or `finish` pulls each event of the blocks it emits from the prepared blocks as its
    // iterator yields it, rather than collecting the events of every block it emits first, which
    // held a whole open table until `finish` (#346): the parser is never more than a few events
    // ahead, the document start and the end of the block delivered before, which are not yielded
    // again.
    let options = ParseOptions::default();
    let ahead = |delivery: &mut super::Delivery<'_>| {
        let mut yielded = 0;
        let mut most = 0;
        while delivery.next().is_some() {
            yielded += 1;
            most = most.max(delivery.cursor.pulled - yielded);
        }
        assert!(yielded > 1000);
        // It stays at its end.
        assert!(delivery.next().is_none());
        most
    };
    for (head, row) in [
        ("| a | b |\n| - | - |\n", "| b | c |\n"),
        // Text continues across line endings, so each line holds emphasis to be many events.
        ("", "word *a*\n"),
        ("", "- item\n"),
        ("", "> *a* b\n"),
    ] {
        let source = String::from(head) + &row.repeat(1000);
        // Left open, the block is delivered by `finish`.
        let mut parser = IncrementalParser::new(&options);
        assert!(parser.deliver_push(&source).is_none());
        assert!(ahead(&mut parser.deliver_finish()) <= 2, "{:?}", source);
        // Closed, by the push that settles it, after a block delivered before it.
        let mut parser = IncrementalParser::new(&options);
        parser.push("# h\n\n").for_each(drop);
        let mut delivery = parser.deliver_push(&(source + "\n# end\n")).unwrap();
        assert!(ahead(&mut delivery) <= 3);
    }
}
