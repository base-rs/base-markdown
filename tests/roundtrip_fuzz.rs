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
//! Beside it, `html_of_unnormalized_trees_is_safe` renders each input as HTML unnormalized, before and after random edits, and fails on a panic, an error or HTML that breaks out of an attribute or element (#525).
//!
//! See `context/roundtrip-fuzz.md` for comparing a branch with main.

mod support;
use support::fixture::ReplaceChildren;
// The sweep sizes, compiled only into the tests that size sweeps, which `cargo bake test:fuzz` finds
// by it and runs at their full size.
#[path = "support/sweep.rs"]
mod sweep;

use base_markdown::{
    stream::{EventKind, Tag, Text as EventText},
    Document, Editor, IncrementalParser, MarkdownOptions, ParseOptions, View,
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
use support::session::{as_built, normalize_and_commit};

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

/// The session's document with each text of a lone line ending outside a table cell, which holds no break, replaced by a soft break, which the fixture cannot build, so that whitespace text and breaks meet soft breaks as separate nodes.
fn soft_breaks(document: &mut Editor<'_>) {
    let view = document.view();
    let mut pending = vec![view.root()];
    let mut soft = Vec::new();
    while let Some(node) = pending.pop() {
        let kind = node.kind();
        if let EventKind::Text(value) = kind {
            if value.resolve(view.source()).unwrap() == "\n" {
                soft.push((node.parent().unwrap().id(), node.id()));
            }
        }
        if !matches!(kind, EventKind::Start(Tag::TableCell)) {
            pending.extend(node.children());
        }
    }
    // A text cannot become a soft break in place, so a soft break takes its place.
    for (parent, id) in soft {
        let soft = document
            .append_child(parent, EventKind::SoftBreak(EventText::Literal("\n")))
            .unwrap();
        document.attach(parent, soft, Some(id)).unwrap();
        document.detach(id).unwrap();
    }
}

/// A session over the tree that `node` builds, with its soft breaks (`soft_breaks`), unnormalized,
/// given to `session`.
fn tree_session<R>(node: &Node, session: impl for<'id> FnOnce(Editor<'id>) -> R) -> R {
    node.edit(|mut document| {
        soft_breaks(&mut document);
        session(document)
    })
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
        // Normalized once in the session, which the commit checks, before the round trip.
        Input::Tree(node) => tree_session(node, |editor| {
            round_trip(normalize_and_commit(editor), options, true)
        }),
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
            return "tree differs with the same HTML";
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

/// What the HTML sweep's edits put in each value that the renderer writes in an attribute or as
/// text: a quote that would end an attribute, then a tag that would start an element, each named
/// by the `zq` marker (#525).
const PAYLOAD: &str = "zq\"<zq>";

/// `PAYLOAD` as a footnote's identifier, which is its label case-folded, as the parser stores it.
const IDENTIFIER: &str = "ZQ\"<ZQ>";

/// Inline HTML that the HTML sweep's edits add, and, where the options allow HTML, the value of
/// every inline HTML and HTML block in the copy of a tree that it checks for breakouts: a tag whose
/// attribute value is a quote of the other kind, which, written as it is in an attribute, ends
/// that attribute and leaves the tag's `<` in it.
const PROBE: &str = "<zh a='\"'>";

/// The value of every inline HTML and HTML block in that copy where the options do not allow HTML,
/// which the renderer escapes everywhere: an element named by the marker, so that one written as
/// it is breaks out (`breakout`).
const SAFE_PROBE: &str = "<zq a='\"'>";

/// Markdown that the HTML sweep's edits parse into a node, with `"zq="1` in each place #483's audit
/// put a value that could end an attribute.
const HTML_FRAGMENTS: &[&str] = &[
    "[a](<\"zq=\"1>) [b](u '\"zq=\"1')",
    "![\"zq=\"1 <b title='\" zq=\"1'>](u '\"zq=\"1')",
    "![a <!-- \" zq=\"1 --> `\"zq=\"1` [<b>](v)](u)",
    "```\"zq=\"1\nc\n```\n",
    "# a \"zq=\"1\n",
    "a [^\"zq=\"1]\n\n[^\"zq=\"1]: b\n",
    "- [x] \"zq=\"1\n",
    "| a |\n| :-: |\n| \"zq=\"1 |\n",
    "[r]\n\n[r]: <\"zq=\"1> '\"zq=\"1'\n",
];

/// Make an edit of a random kind at random nodes, as the contract tests' edits do, but with leaves,
/// kinds and fragments that hold `PAYLOAD` or `PROBE`, trying again where the document refuses one,
/// up to eight times.
fn html_edit<S: AsRef<str>>(document: &mut Editor<'_, S>, random: &mut Random) {
    for _ in 0..8 {
        if html_edit_once(document, random).is_ok() {
            return;
        }
    }
}

fn html_edit_once<S: AsRef<str>>(
    document: &mut Editor<'_, S>,
    random: &mut Random,
) -> Result<(), base_markdown::stream::StreamError> {
    use base_markdown::stream::Target;
    let view = document.view();
    let ids: Vec<_> = view.root().descendants().map(|node| node.id()).collect();
    let (id, other) = (ids[random.below(ids.len())], ids[random.below(ids.len())]);
    let payload = || EventText::Literal(PAYLOAD);
    let resource = || Target::Resource {
        destination: payload(),
        title: Some(payload()),
    };
    let kinds = [
        EventKind::Text(payload()),
        EventKind::Html {
            value: EventText::Literal(PROBE),
            block: false,
        },
        EventKind::Html {
            value: EventText::Literal("<!-- \" zq=\"1 -->"),
            block: false,
        },
        EventKind::Code {
            value: payload(),
            language: None,
        },
        EventKind::Start(Tag::Link(resource())),
        EventKind::Start(Tag::Image(resource())),
        EventKind::CodeBlock {
            value: payload(),
            info: Some(payload()),
            fence: None,
            unclosed: false,
        },
        EventKind::Definition {
            label: EventText::Literal("zq"),
            destination: payload(),
            title: Some(payload()),
        },
        EventKind::FootnoteReference {
            identifier: EventText::Literal(IDENTIFIER),
            label: Some(payload()),
        },
        EventKind::Start(Tag::FootnoteDefinition {
            identifier: EventText::Literal(IDENTIFIER),
            label: Some(payload()),
        }),
        EventKind::Start(Tag::Heading(1)),
        EventKind::Start(Tag::Paragraph),
        EventKind::Start(Tag::Emphasis),
        EventKind::Start(Tag::Item {
            checked: Some(true),
            spread: false,
        }),
        EventKind::SoftBreak(EventText::Literal("\n")),
        EventKind::HardBreak,
    ];
    let kind = kinds[random.below(kinds.len())].clone();
    match random.below(6) {
        0 => document.detach(id),
        1 => document
            .detach(id)
            .and_then(|()| document.attach(other, id, None)),
        2 => document.append_child(id, kind).map(|_| ()),
        3 => document.set_kind(id, kind),
        4 => document.extract_children(id).map(|_| ()),
        _ => document.replace_children(id, HTML_FRAGMENTS[random.below(HTML_FRAGMENTS.len())]),
    }
}

/// The compile options of `flags`, each bit an option that changes what the renderer writes, as in
/// #483's audit, with `PAYLOAD` in the footnote options whose values it writes as text or in an
/// attribute.
fn html_options(flags: usize) -> base_markdown::CompileOptions {
    let mut options = base_markdown::Options::gfm().compile;
    options.allow_dangerous_html = flags & 1 != 0;
    options.tagfilter = flags & 2 != 0;
    options.allow_dangerous_protocol = flags & 4 != 0;
    options.allow_any_img_src = flags & 8 != 0;
    options.heading_ids = flags & 16 != 0;
    options.task_list_item_checkable = flags & 32 != 0;
    if flags & 16 != 0 {
        options.footnote_back_label = Some(PAYLOAD.into());
        options.footnote_clobber_prefix = Some(PAYLOAD.into());
        options.footnote_label = Some(PAYLOAD.into());
    }
    options
}

/// Where `html`, which holds no markup but the renderer's own and `PROBE`, breaks out of an
/// attribute or element: an element or attribute named by the `zq` marker, in either case, which
/// only a value written as it is starts, or an attribute value that holds a `<`, which the renderer
/// escapes in every value it writes in one, and which `PROBE` written as it is in one leaves there.
fn breakout(html: &str) -> Option<&str> {
    let bytes = html.as_bytes();
    let mut at = 0;
    while let Some(offset) = html[at..].find('<') {
        let start = at + offset;
        at = start + 1;
        if html[at..].starts_with("!--") {
            at = html[at..]
                .find("-->")
                .map_or(html.len(), |end| at + end + 3);
            continue;
        }
        at += usize::from(bytes.get(at) == Some(&b'/'));
        let name = html[at..]
            .bytes()
            .take_while(|byte| byte.is_ascii_alphanumeric() || *byte == b'-')
            .count();
        if name == 0 {
            continue;
        }
        if html.as_bytes()[at..at + name.min(2)].eq_ignore_ascii_case(b"zq") {
            return Some(&html[start..]);
        }
        at += name;
        // The attributes, to the end of the tag.
        loop {
            while bytes.get(at).is_some_and(|byte| b" \t\r\n/".contains(byte)) {
                at += 1;
            }
            if bytes.get(at).is_none_or(|&byte| byte == b'>') {
                break;
            }
            let length = html[at..]
                .find(|character: char| " \t\r\n/=>".contains(character))
                .unwrap_or(html.len() - at);
            if html[at..at + length].to_ascii_lowercase().contains("zq") {
                return Some(&html[start..]);
            }
            at += length;
            if bytes.get(at) != Some(&b'=') {
                continue;
            }
            at += 1;
            let value = match bytes.get(at) {
                Some(&quote) if quote == b'"' || quote == b'\'' => {
                    let end = html[at + 1..]
                        .find(char::from(quote))
                        .map_or(html.len(), |end| at + 1 + end);
                    let value = &html[at + 1..end];
                    at = (end + 1).min(html.len());
                    value
                }
                _ => {
                    let end = html[at..]
                        .find(|character: char| " \t\r\n>".contains(character))
                        .map_or(html.len(), |end| at + end);
                    let value = &html[at..end];
                    at = end;
                    value
                }
            };
            if value.contains('<') {
                return Some(&html[start..]);
            }
        }
    }
    None
}

#[test]
fn breakout_finds_what_ends_an_attribute_or_starts_an_element() {
    for unsafe_html in [
        "<p><img src=\"u\" alt=\"a <zh a='\"'>\" /></p>",
        "<p><img src=\"u\" alt=\"\"zq=\"1\" /></p>",
        "<p>zq\"<zq></p>",
        "<p><ZQ a='\"'></p>",
        "<sup><a href=\"#fn-a\" ZQ=\"1\">1</a></sup>",
    ] {
        assert!(breakout(unsafe_html).is_some(), "{:?}", unsafe_html);
    }
    let safe = "<p>zq&quot;&lt;zq&gt; <zh a='\"'> <!-- \" zq=\"1 --></p><img alt=\"zq&quot;&lt;zq&gt;\" />";
    assert_eq!(breakout(safe), None);
}

/// Render the session's `document` under `flags`, failing on an error, and a copy of it whose
/// inline HTML and HTML blocks are all `PROBE`, or `SAFE_PROBE` where the options do not allow
/// HTML, failing where its HTML breaks out of an attribute or element (`breakout`). One that the
/// document refuses as a probe, as where the probe would not end where the node does, is detached.
/// The copy is the attached tree, built again (`as_built`), in a session of its own, which renders
/// it unnormalized.
fn render_safely<S: AsRef<str>>(document: View<'_, '_, S>, flags: usize) -> Result<(), String> {
    let options = html_options(flags);
    let mut html = String::new();
    document
        .render_html(&options, &mut html)
        .map_err(|error| format!("render_html returned {error:?}"))?;
    as_built(document, |mut probed| {
        let view = probed.view();
        let ids: Vec<_> = view.root().descendants().map(|node| node.id()).collect();
        let probe = if options.allow_dangerous_html {
            PROBE
        } else {
            SAFE_PROBE
        };
        for id in ids {
            if let EventKind::Html { block, .. } = *probed.view().node(id).unwrap().kind() {
                let probe = EventKind::Html {
                    value: EventText::Literal(probe),
                    block,
                };
                if probed.set_kind(id, probe).is_err() {
                    probed.detach(id).unwrap();
                }
            }
        }
        let mut html = String::new();
        probed
            .view()
            .render_html(&options, &mut html)
            .map_err(|error| format!("render_html returned {error:?}"))?;
        match breakout(&html) {
            Some(at) => Err(format!(
                "breaks out at {:?} in {html:?}",
                &at[..at.len().min(80)]
            )),
            None => Ok(()),
        }
    })
}

/// HTML rendering of any tree, normalized or not, renders what it holds safely and never panics
/// (`design/round-trip.md`, contract 5.4), which the fuzz targets check only for parsed documents
/// and the round trip only for normalized trees (#525). Each input of each corpus, parsed under one
/// of three option sets or built, is rendered unnormalized by `render_html`, then after each of
/// four random edits that may put `PAYLOAD` or `PROBE` in the values `context/roundtrip-fuzz.md`
/// lists, each time under the next of the 64 sets of the boolean compile options that change what
/// is written, so that each input meets several and the corpus every one. A panic, an error, or
/// HTML that breaks out of an attribute or element fails it. A failure names its corpus, the
/// input's place in it and the seed of its edits, which depend only on those two, so any run that
/// reaches the input replays it.
#[test]
fn html_of_unnormalized_trees_is_safe() {
    let _timing = TIMING.lock().unwrap_or_else(PoisonError::into_inner);
    let count =
        environment("FUZZ_INPUTS").map_or(sweep::size(DEFAULT_INPUTS, FULL_INPUTS), |value| {
            value
                .parse()
                .unwrap_or_else(|_| panic!("FUZZ_INPUTS={:?} is not a count", value))
        });
    let parse = [
        ParseOptions::default(),
        ParseOptions::gfm(),
        ParseOptions::commonmark(),
    ];
    let failures = support::parallel::map(CORPORA.len(), |index| {
        let corpus = &CORPORA[index];
        let mut random = Random(corpus.seed);
        let mut failures = Vec::new();
        for input in 0..count / corpus.share {
            let generated = (corpus.generate)(&mut random);
            // Each input's edits draw on a generator of their own, seeded by the corpus and the
            // input's place in it, so that the inputs are the round trip's and a failure names
            // what replays it.
            let seed = (corpus.seed ^ (input as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)) | 1;
            let mut edits = Random(seed);
            let sweep = |random: &mut Random| match &generated {
                Input::Source(source) | Input::Frontmatter(source, _) => {
                    let document = Document::parse(source.as_str(), &parse[input % 3]).unwrap();
                    document.edit(MarkdownOptions::default(), |editor| {
                        edited_html(editor, random, input)
                    })
                }
                Input::Tree(node) => {
                    tree_session(node, |editor| edited_html(editor, random, input))
                }
            };
            let failure = match catch_unwind(AssertUnwindSafe(|| sweep(&mut edits))) {
                Ok(Ok(())) => continue,
                Ok(Err(failure)) => failure,
                Err(_) => "panicked".to_owned(),
            };
            failures.push(format!(
                "{} input {input}, edits seeded {seed:#x}, {}: {failure}",
                corpus.name,
                generated.describe()
            ));
        }
        failures
    });
    let failures: Vec<_> = failures.into_iter().flatten().collect();
    assert!(
        failures.is_empty(),
        "{} inputs render unsafely, the first: {:#?}",
        failures.len(),
        &failures[..failures.len().min(10)]
    );
}

/// Render the session's `document`, then each of four random edits of it, safely
/// (`render_safely`), all in the session, so that the tree is never normalized.
fn edited_html<S: AsRef<str>>(
    mut document: Editor<'_, S>,
    random: &mut Random,
    input: usize,
) -> Result<(), String> {
    for edits in 0..5 {
        if edits > 0 {
            html_edit(&mut document, random);
        }
        // 5 and 64 are coprime, so the inputs take the sets in turn.
        let flags = (input * 5 + edits) % 64;
        render_safely(document.view(), flags)
            .map_err(|failure| format!("after {edits} edits, flags {flags:#08b}: {failure}"))?;
    }
    Ok(())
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
