// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! Round-trip fuzz harness for normalizing and serializing Markdown, with fixed seeds and a checked-in baseline.
//!
//! Each input is parsed with [`ParseOptions::default`], the syntax `normalize_markdown` reads, or built by hand as a tree. It is then normalized, serialized with the default Markdown options, parsed again with the same options and normalized again. An input fails when either document is not normalized after normalizing (`normalized`), when the HTML of the two documents differs (`html`), when the HTML is the same but the canonical trees of `support::fixture::canonical` differ (`tree`), when serializing the second document gives different Markdown (`unstable`), or when serializing a parsed document returns an error (`error`). A source of the frontmatter corpus also fails as `tree` when its parsed body is not the body it was generated with. A panic is a hard failure whatever the baseline. A hand-built tree that the serializer rejects with an error is skipped and counted as rejected.
//!
//! Every corpus is generated from its own fixed seed by a small xorshift generator, so the inputs, and the counts, are the same on every platform, and the first inputs of a larger run are the inputs of a smaller one. At the default size of 1,000 inputs per corpus, which `cargo test` runs, and at the full size of 10,000, which `cargo bake test:fuzz` runs with `FULL_SWEEPS=1` (#201), each corpus's failure count, rejected count and a digest of its sorted failing inputs must equal its line in that size's baseline, `tests/roundtrip_fuzz_baseline.txt` or `tests/roundtrip_fuzz_baseline_full.txt`, so a fix that hides a new failure in the same corpus still changes the digest. Any difference, up or down, fails the test.
//!
//! Environment variables:
//!
//! - `FULL_SWEEPS=1` runs the full size, 10,000 inputs per corpus.
//! - `FUZZ_INPUTS=1000000` sets the inputs per corpus. A baseline is only checked at the default and the full size. Run large sizes in release with `CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS=true`: a parsed document's values are trusted as the parser's output and checked only with debug assertions (#212), so a release build without them would not catch a parser that gives an invalid one.
//! - `FUZZ_OUTPUT=directory` writes `<corpus>.txt`, the sorted, deduplicated failing inputs of each corpus, one Rust string literal per line, and `<corpus>-details.txt`, each failure with its kind, class, output and both HTML renderings or canonical trees. The files are largest for the tree corpora at 1,000,000 inputs: about 45 MB of details and 30 MB of inputs each.
//! - `FUZZ_BLESS=1` rewrites the baseline of this run's size from it and prints what changed. It fails at any size without a baseline.
//!
//! See `context/roundtrip-fuzz.md` for comparing a branch with main.

mod support;
// The sweep sizes, compiled only into the tests that size sweeps, which `cargo bake test:fuzz` finds
// by it and runs at their full size.
#[path = "support/sweep.rs"]
mod sweep;

use base_markdown::{
    stream::{EventKind, Tag, Text as EventText},
    Document, IncrementalParser, MarkdownOptions, ParseOptions,
};
use regex::Regex;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::PoisonError;
use support::corpus::{self, Random};
use support::fixture::{
    AlignKind, Break, Delete, Emphasis, Heading, InlineCode, Link, Node, Paragraph, Root, Strong,
    Table, TableCell, TableRow, Text,
};
use support::linear::{assert_linear, timed, TIMING};
use support::round_trip::{fail, round_trip, Failure, Outcome};

/// Inputs per corpus when `FUZZ_INPUTS` is not set, in `cargo test`; a baseline records the
/// failures at this size.
const DEFAULT_INPUTS: usize = 1_000;

/// Inputs per corpus when `FUZZ_INPUTS` is not set and the sweeps run at their full size, as
/// `cargo bake test:fuzz` runs them (`sweep`); a baseline records the failures at this
/// size too.
const FULL_INPUTS: usize = 10_000;

/// The baselines, each with the inputs per corpus it records.
const BASELINES: [(usize, &str, &str); 2] = [
    (
        DEFAULT_INPUTS,
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/roundtrip_fuzz_baseline.txt"
        ),
        "FUZZ_BLESS=1 cargo test --test roundtrip_fuzz round_trip_fuzz",
    ),
    (
        FULL_INPUTS,
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/roundtrip_fuzz_baseline_full.txt"
        ),
        "FUZZ_BLESS=1 FULL_SWEEPS=1 cargo test --test roundtrip_fuzz round_trip_fuzz",
    ),
];

/// Text values in hand-built trees, which the serializer must escape or encode.
const TREE_TEXT: &[&str] = &[
    "~", "~", "~~", "a", " ", ".", "(", "\\", "*", "_", "&", "b", "~~~", "\u{a0}", "\n", "&#x20;",
];

fn realistic(random: &mut Random) -> Input {
    Input::Source(corpus::realistic(random))
}

fn soup(random: &mut Random) -> Input {
    Input::Source(corpus::soup(random))
}

fn edge(random: &mut Random) -> Input {
    Input::Source(corpus::edge(random))
}

/// Opening fences of frontmatter, with and without a format hint.
const FRONTMATTER_FENCE: &[&str] = &["---", "+++", "--- yaml", "+++toml", "---json title=x"];

/// Lines of a frontmatter body: blank lines, whitespace, and lines that look like fences or blocks without closing the frontmatter.
const FRONTMATTER_LINE: &[&str] = &[
    "", "", " ", "\t", "a: b", "x = 1", "--", "----", "+++ x", "--- y", "- a", "# h", "a\\", "`",
];

/// What follows the closing fence.
const FRONTMATTER_AFTER: &[&str] = &[
    "",
    "\n",
    "\n\n",
    "\n# h",
    "\na",
    "\n\na *b*",
    "\n---\n",
    "\n- a",
];

/// Frontmatter of zero or more lines, with a byte order mark, and LF, CRLF or CR line endings, followed by a little Markdown. The parser stores each line of the body with its line ending, as LF, which the generator knows, so a parser that loses a line is caught too.
fn frontmatter(random: &mut Random) -> Input {
    let bom = if random.below(4) == 0 { "\u{feff}" } else { "" };
    let fence = random.pick(FRONTMATTER_FENCE);
    let ending = random.pick(&["\n", "\r\n", "\r"]);
    let mut body = String::new();
    for _ in 0..random.below(4) {
        body.push_str(random.pick(FRONTMATTER_LINE));
        body.push('\n');
    }
    let close = format!("{}{}", &fence[..3], random.pick(&["", " ", "\t "]));
    let after = random.pick(FRONTMATTER_AFTER);
    let source = format!("{bom}{fence}\n{body}{close}{after}").replace('\n', ending);
    Input::Frontmatter(source, body)
}

fn strike(random: &mut Random) -> Input {
    Input::Source(corpus::strike(random))
}

fn language(random: &mut Random) -> Input {
    Input::Source(corpus::language(random))
}

fn html(random: &mut Random) -> Input {
    Input::Source(corpus::html(random))
}

fn html_blocks(random: &mut Random) -> Input {
    Input::Source(corpus::html_blocks(random))
}

fn blocky(random: &mut Random) -> Input {
    Input::Source(corpus::blocky(random))
}

fn attention(random: &mut Random) -> Input {
    Input::Source(corpus::attention(random))
}

fn text(value: String) -> Node {
    Node::Text(Text {
        value,
        position: None,
    })
}

/// Phrasing of one to four nodes, where a text of a lone line ending stands for a soft break. `outside` lists the attention and links that enclose it, which are not nested in themselves. A hard break can be the last child, at the end of a block or of attention, where normalizing moves it out of attention and removes it at the end of a paragraph or heading. A table cell holds no break, so `outside` lists `break` there, and a lone line ending stays text.
fn phrasing(random: &mut Random, depth: usize, outside: &[&str]) -> Vec<Node> {
    let mut children = Vec::new();
    for _ in 0..1 + random.below(4) {
        let mut choice = if depth > 1 {
            ["text", "text", "text", "code", "break", "soft"][random.below(6)]
        } else {
            [
                "text", "text", "text", "text", "delete", "emphasis", "strong", "code", "break",
                "link", "soft",
            ][random.below(11)]
        };
        if outside.contains(&choice) {
            choice = "text";
        }
        let mut inside = outside.to_vec();
        inside.push(choice);
        children.push(match choice {
            "text" => text(random.concatenate(TREE_TEXT, 4)),
            "delete" => Node::Delete(Delete {
                children: phrasing(random, depth + 1, &inside),
                position: None,
            }),
            "emphasis" => Node::Emphasis(Emphasis {
                children: phrasing(random, depth + 1, &inside),
                position: None,
            }),
            "strong" => Node::Strong(Strong {
                children: phrasing(random, depth + 1, &inside),
                position: None,
            }),
            "code" => Node::InlineCode(InlineCode {
                value: random.pick(&["~", "a~", "~~"]).into(),
                lang: None,
                position: None,
            }),
            "break" => Node::Break(Break { position: None }),
            // The fixture has no soft break, so a text of a lone line ending stands for one.
            "soft" => text("\n".into()),
            _ => Node::Link(Link {
                children: phrasing(random, depth + 1, &inside),
                position: None,
                url: random.pick(&["u", "u~", "http://www.a~b.c"]).into(),
                title: None,
            }),
        });
    }
    children
}

/// `document` with each text of a lone line ending outside a table cell, which holds no break, replaced by a soft break, which the fixture cannot build, so that whitespace text and breaks meet soft breaks as separate nodes.
fn soft_breaks(mut document: Document) -> Document {
    let mut pending = vec![document.root()];
    let mut soft = Vec::new();
    while let Some(id) = pending.pop() {
        let kind = &document.node(id).unwrap().kind;
        if let EventKind::Text(value) = kind {
            if value.resolve(document.source()).unwrap() == "\n" {
                soft.push(id);
            }
        }
        if !matches!(kind, EventKind::Start(Tag::TableCell)) {
            pending.extend(document.children(id));
        }
    }
    // A text cannot become a soft break in place, so a soft break takes its place.
    for id in soft {
        let parent = document.node(id).unwrap().parent().unwrap();
        let soft = document
            .append_child(parent, EventKind::SoftBreak(EventText::Literal("\n")))
            .unwrap();
        document.attach(parent, soft, Some(id)).unwrap();
        document.detach(id).unwrap();
    }
    document
}

/// A paragraph, heading or one-cell table of random phrasing.
fn tree(random: &mut Random) -> Input {
    let kind = random.below(4);
    // A table cell holds no break.
    let children = phrasing(random, 0, if kind == 1 { &["break"] } else { &[] });
    let block = match kind {
        0 => Node::Heading(Heading {
            children,
            position: None,
            depth: 1,
        }),
        1 => Node::Table(Table {
            children: vec![Node::TableRow(TableRow {
                children: vec![Node::TableCell(TableCell {
                    children,
                    position: None,
                })],
                position: None,
            })],
            position: None,
            align: vec![AlignKind::None],
        }),
        _ => Node::Paragraph(Paragraph {
            children,
            position: None,
        }),
    };
    Input::Tree(Node::Root(Root {
        children: vec![block],
        position: None,
    }))
}

enum Input {
    Source(String),
    /// A source that opens with frontmatter, and the body the parser should read from it.
    Frontmatter(String, String),
    Tree(Node),
}

impl Input {
    fn describe(&self) -> String {
        match self {
            Self::Source(source) | Self::Frontmatter(source, _) => format!("{source:?}"),
            Self::Tree(node) => format!("{:?}", format!("{node:?}")),
        }
    }
}

struct Corpus {
    name: &'static str,
    seed: u64,
    generate: fn(&mut Random) -> Input,
    /// Marker for both emphasis and strong.
    marker: char,
    /// The corpus runs one input for every `share` inputs of the others, as its inputs take
    /// longer.
    share: usize,
}

const CORPORA: &[Corpus] = &[
    Corpus {
        name: "realistic",
        seed: 0x9E37_79B9_7F4A_7C17,
        generate: realistic,
        marker: '*',
        share: 1,
    },
    Corpus {
        name: "soup",
        seed: 0x9E37_79B9_7F4A_7C14,
        generate: soup,
        marker: '*',
        share: 1,
    },
    Corpus {
        name: "edge",
        seed: 0x5EED,
        generate: edge,
        marker: '*',
        share: 1,
    },
    Corpus {
        name: "strike",
        seed: 0x9E37_79B9_7F4A_7C16,
        generate: strike,
        marker: '*',
        share: 1,
    },
    Corpus {
        name: "attention",
        seed: 0xA77E_4710,
        generate: attention,
        marker: '*',
        share: 10,
    },
    Corpus {
        name: "language",
        seed: 0x5EED_1234_ABCD_0001,
        generate: language,
        marker: '*',
        share: 1,
    },
    Corpus {
        name: "frontmatter",
        seed: 0xF0F0_F0F0,
        generate: frontmatter,
        marker: '*',
        share: 1,
    },
    // The seeds of the contract tests' corpora of the same generators.
    Corpus {
        name: "html",
        seed: 6u64.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1,
        generate: html,
        marker: '*',
        share: 1,
    },
    Corpus {
        name: "html-blocks",
        seed: 7u64.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1,
        generate: html_blocks,
        marker: '*',
        share: 1,
    },
    Corpus {
        name: "blocky",
        seed: 5u64.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1,
        generate: blocky,
        marker: '*',
        share: 1,
    },
    Corpus {
        name: "tree-asterisk",
        seed: 0xDEAD_BEEF,
        generate: tree,
        marker: '*',
        share: 1,
    },
    Corpus {
        name: "tree-underscore",
        seed: 0xDEAD_BEEF,
        generate: tree,
        marker: '_',
        share: 1,
    },
];

const KINDS: [&str; 5] = ["html", "tree", "unstable", "normalized", "error"];

fn check(input: &Input, options: &MarkdownOptions) -> Outcome {
    match input {
        Input::Source(source) => round_trip(
            Document::parse(source.as_str(), &ParseOptions::default()).unwrap(),
            options,
            false,
        ),
        Input::Frontmatter(source, body) => {
            let document = Document::parse(source.as_str(), &ParseOptions::default()).unwrap();
            // The parsed body is part of the tree: a body read wrongly is a tree failure, which the
            // round trip alone cannot show, as the wrong body may well read back as itself.
            if document.frontmatter() != Some(body.as_str()) {
                return fail(
                    "tree",
                    String::new(),
                    format!("Document:{body:?}"),
                    format!("Document:{:?}", document.frontmatter()),
                );
            }
            round_trip(document, options, false)
        }
        Input::Tree(node) => round_trip(soft_breaks(node.document()), options, true),
    }
}

/// Approximate buckets for known issues, by simple rules on the input, the output and both HTML renderings. The first matching rule wins.
struct Classifier {
    cell_edge: Regex,
}

impl Classifier {
    fn new() -> Self {
        Self {
            cell_edge: Regex::new(r"(<t[dh][^>]*>)\s+|\s+(</t[dh]>)").unwrap(),
        }
    }

    fn classify(&self, input: &str, failure: &Failure) -> &'static str {
        let (before, after, output) = (&failure.before, &failure.after, &failure.output);
        let differs =
            |pattern: &str| before.matches(pattern).count() != after.matches(pattern).count();
        let without_line_endings = |html: &str| html.replace("</p>\n<p>", "").replace('\n', "");
        if failure.kind == "tree" {
            return "tree differs with the same HTML, such as a line ending after a hard break";
        }
        if failure.kind != "html" {
            return failure.kind;
        }
        if before.contains("</code><code>") {
            return "adjacent code spans";
        }
        if before.contains("<table>") && differs("<p>") {
            return "line ending in a table cell";
        }
        if differs("<table>") {
            return "#108 lazy table line becomes a table";
        }
        if self.cell_edge.replace_all(before, "$1$2") == self.cell_edge.replace_all(after, "$1$2") {
            return "#109 whitespace at a table cell edge";
        }
        // A source writes an encoded line ending as `&#xA;`, and a tree's description as `\n`.
        let encoded_line_ending = input.contains("&#xA;") || input.contains("\\n");
        if without_line_endings(before) == without_line_endings(after)
            || (encoded_line_ending && (differs("<p>") || differs("<h1>") || differs("<li>")))
        {
            return "#112 encoded line ending written raw";
        }
        // Normalizing removes breaks at the end of a block or attention, but a link keeps one at the end of its text, so only a change in the breaks counts.
        if differs("<br />") {
            return "hard break added or lost";
        }
        if differs("<a href")
            && ["www.", "@", "://"]
                .iter()
                .any(|literal| input.contains(literal))
        {
            // Text is escaped where GFM would read a literal autolink, so this should stay empty.
            return "literal autolink formed from text";
        }
        if differs("<del>") {
            return "strikethrough";
        }
        if nesting(before) > 1 || nesting(after) > 1 {
            if output.contains("&#x") {
                return "#101 encoded edge in nested attention";
            }
            return "#110 or #111 nested attention";
        }
        "other"
    }
}

/// The deepest nesting of emphasis and strong in `html`.
fn nesting(html: &str) -> usize {
    let mut depth = 0usize;
    let mut deepest = 0;
    let mut rest = html;
    while let Some(at) = rest.find('<') {
        rest = &rest[at..];
        if rest.starts_with("<em>") || rest.starts_with("<strong>") {
            depth += 1;
            deepest = deepest.max(depth);
        } else if rest.starts_with("</em>") || rest.starts_with("</strong>") {
            depth = depth.saturating_sub(1);
        }
        rest = &rest[1..];
    }
    deepest
}

#[derive(Default)]
struct Tally {
    failures: usize,
    rejected: usize,
    kinds: BTreeMap<&'static str, usize>,
    classes: BTreeMap<&'static str, usize>,
    panics: Vec<String>,
    /// The failing inputs, described as Rust string literals, sorted and deduplicated once the run ends.
    inputs: Vec<String>,
    details: String,
}

fn run(corpus: &Corpus, count: usize, record: bool) -> Tally {
    let options = MarkdownOptions {
        emphasis: corpus.marker,
        strong: corpus.marker,
        ..MarkdownOptions::default()
    };
    let classifier = Classifier::new();
    let mut random = Random(corpus.seed);
    let mut tally = Tally::default();
    for _ in 0..count {
        let input = (corpus.generate)(&mut random);
        let failure = match catch_unwind(AssertUnwindSafe(|| check(&input, &options))) {
            Ok(Outcome::Pass) => continue,
            Ok(Outcome::Rejected) => {
                tally.rejected += 1;
                continue;
            }
            Ok(Outcome::Fail(failure)) => failure,
            Ok(Outcome::Unwritable(error)) => Failure {
                kind: "error",
                output: error.to_string(),
                before: String::new(),
                after: String::new(),
            },
            Err(_) => {
                tally.panics.push(input.describe());
                continue;
            }
        };
        let class = match &input {
            Input::Source(source) | Input::Frontmatter(source, _) => {
                classifier.classify(source, &failure)
            }
            Input::Tree(node) => classifier.classify(&format!("{node:?}"), &failure),
        };
        tally.failures += 1;
        *tally.kinds.entry(failure.kind).or_default() += 1;
        *tally.classes.entry(class).or_default() += 1;
        tally.inputs.push(input.describe());
        if record {
            writeln!(
                tally.details,
                "{}\t{}\t{}\t{:?}\t{:?}\t{:?}",
                failure.kind,
                class,
                input.describe(),
                failure.output,
                failure.before,
                failure.after
            )
            .unwrap();
        }
    }
    tally.inputs.sort();
    tally.inputs.dedup();
    tally
}

/// The 64-bit FNV-1a hash of the sorted, deduplicated failing inputs, one per line as in `<corpus>.txt`, so any change to which inputs fail changes it.
fn digest(inputs: &[String]) -> String {
    let mut hash: u64 = 0xCBF2_9CE4_8422_2325;
    for input in inputs {
        for byte in input.bytes().chain(Some(b'\n')) {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0100_0000_01B3);
        }
    }
    format!("{hash:016x}")
}

/// One corpus's line in the baseline: `<corpus> <failures> <rejected> <digest>`.
#[derive(Debug, PartialEq)]
struct Expected {
    failures: usize,
    rejected: usize,
    digest: String,
}

impl Expected {
    fn of(tally: &Tally) -> Self {
        Self {
            failures: tally.failures,
            rejected: tally.rejected,
            digest: digest(&tally.inputs),
        }
    }
}

/// Parse the baseline, rejecting malformed and duplicate lines.
fn parse_baseline(text: &str) -> Result<BTreeMap<String, Expected>, String> {
    let mut baseline = BTreeMap::new();
    for (index, line) in text.lines().enumerate() {
        if line.starts_with('#') || line.trim().is_empty() {
            continue;
        }
        let number = index + 1;
        let fields: Vec<_> = line.split_whitespace().collect();
        let [name, failures, rejected, digest] = fields[..] else {
            return Err(format!(
                "baseline line {number} should be `<corpus> <failures> <rejected> <digest>`: {line:?}"
            ));
        };
        let count = |field: &str, what: &str| {
            field
                .parse::<usize>()
                .map_err(|_| format!("baseline line {number}: {what} {field:?} is not a count"))
        };
        if digest.len() != 16 || !digest.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(format!(
                "baseline line {number}: digest {digest:?} is not 16 hexadecimal digits"
            ));
        }
        let expected = Expected {
            failures: count(failures, "failures")?,
            rejected: count(rejected, "rejected")?,
            digest: digest.to_owned(),
        };
        if baseline.insert(name.to_owned(), expected).is_some() {
            return Err(format!(
                "baseline line {number}: corpus {name:?} is listed twice"
            ));
        }
    }
    Ok(baseline)
}

fn environment(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|value| !value.is_empty())
}

/// The difference between `now` and `before`, signed.
fn change(now: usize, before: usize) -> String {
    if now >= before {
        format!("+{}", now - before)
    } else {
        format!("-{}", before - now)
    }
}

#[test]
fn round_trip_fuzz() {
    // The fuzz threads would load the machine while a scaling test times.
    let _timing = TIMING.lock().unwrap_or_else(PoisonError::into_inner);
    let sized = sweep::size(DEFAULT_INPUTS, FULL_INPUTS);
    let count = environment("FUZZ_INPUTS").map_or(sized, |value| {
        value
            .parse()
            .unwrap_or_else(|_| panic!("FUZZ_INPUTS={:?} is not a count", value))
    });
    let bless = match environment("FUZZ_BLESS").as_deref() {
        None | Some("0") => false,
        Some("1") => true,
        Some(other) => panic!(
            "FUZZ_BLESS={:?}: set it to 1 to rewrite the baseline",
            other
        ),
    };
    // The baseline of this run's size, if it has one.
    let baseline_of = BASELINES.iter().find(|(inputs, _, _)| *inputs == count);
    assert!(
        !bless || baseline_of.is_some(),
        "FUZZ_BLESS=1 rewrites a baseline only at the default size of {} inputs or the full size of {}, not FUZZ_INPUTS={}",
        DEFAULT_INPUTS,
        FULL_INPUTS,
        count
    );
    let output = environment("FUZZ_OUTPUT");
    let record = output.is_some();
    // The corpora run on a few threads, as `cargo test` runs other tests beside this one.
    let tallies: Vec<Tally> = support::parallel::map(CORPORA.len(), |index| {
        let corpus = &CORPORA[index];
        run(corpus, count / corpus.share, record)
    });

    let mut report = format!(
        "{:<16} {:>9} {:>9} {:>9} {:>9} {:>9} {:>11} {:>6} {:>9}\n",
        "corpus",
        "inputs",
        "failures",
        "html",
        "tree",
        "unstable",
        "normalized",
        "error",
        "rejected"
    );
    for (corpus, tally) in CORPORA.iter().zip(&tallies) {
        let kind = |name: &str| tally.kinds.get(name).copied().unwrap_or(0);
        writeln!(
            report,
            "{:<16} {:>9} {:>9} {:>9} {:>9} {:>9} {:>11} {:>6} {:>9}",
            corpus.name,
            count / corpus.share,
            tally.failures,
            kind(KINDS[0]),
            kind(KINDS[1]),
            kind(KINDS[2]),
            kind(KINDS[3]),
            kind(KINDS[4]),
            tally.rejected
        )
        .unwrap();
    }
    for (corpus, tally) in CORPORA.iter().zip(&tallies) {
        let mut classes: Vec<_> = tally.classes.iter().collect();
        classes.sort_by(|left, right| right.1.cmp(left.1).then(left.0.cmp(right.0)));
        for (class, number) in classes {
            writeln!(report, "{:<16} {number:>9}  {class}", corpus.name).unwrap();
        }
    }
    println!("{report}");

    if let Some(directory) = &output {
        std::fs::create_dir_all(directory).unwrap();
        for (corpus, tally) in CORPORA.iter().zip(&tallies) {
            let mut lines = tally.inputs.join("\n");
            if !lines.is_empty() {
                lines.push('\n');
            }
            std::fs::write(format!("{directory}/{}.txt", corpus.name), lines).unwrap();
            std::fs::write(
                format!("{directory}/{}-details.txt", corpus.name),
                &tally.details,
            )
            .unwrap();
        }
        println!("Wrote failing inputs to {directory}.");
    }

    let panics: Vec<_> = CORPORA
        .iter()
        .zip(&tallies)
        .flat_map(|(corpus, tally)| tally.panics.iter().map(move |input| (corpus.name, input)))
        .collect();
    assert!(panics.is_empty(), "inputs panicked: {:#?}", panics);

    let Some(&(_, path, bless_command)) = baseline_of else {
        println!(
            "A baseline is checked only at the default size of {DEFAULT_INPUTS} inputs and the full size of {FULL_INPUTS}."
        );
        return;
    };
    let baseline = std::fs::read_to_string(path)
        .map_err(|error| format!("cannot read {path}: {error}"))
        .and_then(|text| parse_baseline(&text));
    // Blessing replaces a baseline that cannot be read; checking needs one.
    let baseline = match baseline {
        Ok(baseline) => baseline,
        Err(error) if bless => {
            println!("Replacing the baseline: {error}");
            BTreeMap::new()
        }
        Err(error) => panic!("{}", error),
    };
    let mut changes = Vec::new();
    for (corpus, tally) in CORPORA.iter().zip(&tallies) {
        let now = Expected::of(tally);
        match baseline.get(corpus.name) {
            Some(before) if *before == now => {}
            Some(before) => changes.push(format!(
                "{}: failures {} ({} from {}), rejected {} ({} from {}), digest {} (was {})",
                corpus.name,
                now.failures,
                change(now.failures, before.failures),
                before.failures,
                now.rejected,
                change(now.rejected, before.rejected),
                before.rejected,
                now.digest,
                before.digest
            )),
            None => changes.push(format!(
                "{}: failures {}, rejected {}, digest {} (not in the baseline)",
                corpus.name, now.failures, now.rejected, now.digest
            )),
        }
    }
    for name in baseline.keys() {
        if !CORPORA.iter().any(|corpus| corpus.name == name) {
            changes.push(format!("{name}: in the baseline but not a corpus"));
        }
    }

    if bless {
        let mut text = format!("# Round-trip fuzz results per corpus at {count} inputs, checked exactly by tests/roundtrip_fuzz.rs: <corpus> <failures> <rejected> <digest of the sorted failing inputs>. Rewrite with {bless_command}.\n");
        for (corpus, tally) in CORPORA.iter().zip(&tallies) {
            let now = Expected::of(tally);
            writeln!(
                text,
                "{} {} {} {}",
                corpus.name, now.failures, now.rejected, now.digest
            )
            .unwrap();
        }
        std::fs::write(path, text)
            .unwrap_or_else(|error| panic!("cannot write {}: {}", path, error));
        if changes.is_empty() {
            println!("The baseline is unchanged.");
        } else {
            println!("Rewrote {path}:\n{}", changes.join("\n"));
        }
        return;
    }
    assert!(
        changes.is_empty(),
        "the round-trip results differ from {}:\n{}\nRun with FUZZ_OUTPUT=directory to list the failing inputs, and compare with main as in context/roundtrip-fuzz.md. If the change is intended, rewrite the baseline with `{}` and commit it.",
        path,
        changes.join("\n"),
        bless_command
    );
}

#[test]
fn baseline_lists_every_corpus() {
    let mut names: Vec<_> = CORPORA.iter().map(|corpus| corpus.name).collect();
    names.sort_unstable();
    for text in [
        include_str!("roundtrip_fuzz_baseline.txt"),
        include_str!("roundtrip_fuzz_baseline_full.txt"),
    ] {
        let baseline = parse_baseline(text).unwrap();
        assert_eq!(
            baseline.keys().map(String::as_str).collect::<Vec<_>>(),
            names
        );
    }
}

#[test]
fn baseline_rejects_malformed_lines() {
    let parse = |text: &str| parse_baseline(text).is_err();
    assert!(!parse("# comment\n\nsoup 1 0 0123456789abcdef\n"));
    assert!(parse(
        "soup 1 0 0123456789abcdef\nsoup 2 0 0123456789abcdef\n"
    ));
    assert!(parse("soup 1\n"));
    assert!(parse("soup x 0 0123456789abcdef\n"));
    assert!(parse("soup 1 0 digest\n"));
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn incremental_parsing_is_linear() {
    // Each push completes a line, so each prepares the source again from the last clean block, which must not scan the accumulated source for a CR. With CRLF and CR endings, that scan finds one at once, so only LF endings are timed.
    for unit in ["word\n\n"] {
        assert_linear(unit, 1 << 7, |size| {
            let options = ParseOptions::default();
            let mut events = 0;
            let elapsed = timed(|| {
                let mut parser = IncrementalParser::new(&options);
                for _ in 0..size * 16 {
                    events += parser.push(unit).count();
                }
                events += parser.finish().count();
            });
            assert_eq!(events, size * 16 * 4);
            elapsed
        });
    }
}
