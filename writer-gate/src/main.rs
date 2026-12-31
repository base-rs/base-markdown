// Released under the MIT License.
// Copyright, 2026-2027, by Samuel Williams.

//! The driver of the writer gate, `cargo bake test:writer-gate` (`context/roundtrip-fuzz.md`),
//! which builds it twice, against the working tree and against the base revision, by default from
//! this same source, so that what differs between the two is the library alone. Where a change to
//! the public API changes this driver, `--base-driver true` builds the base's side from the base's
//! own, which must give the same labels and make the same edits through the API it has.
//!
//! ```sh
//! writer-gate corpus FILES OUT SIZE   # write the corpus into OUT as NUL-separated chunks
//! writer-gate labels                  # the label of each cell, in the order `run` writes them
//! writer-gate run CHUNK [FROM]        # one line per input of CHUNK, from input FROM: its ID, then each cell
//! writer-gate detail CHUNK INDEX...   # each write of those inputs, as JSON lines
//! ```
//!
//! An input is parsed under each of the six presets ([`presets`]) into three trees: as parsed,
//! normalized, and given one to eight seeded random edits in an editing session through the public
//! API ([`edit`]), whose commit normalizes it. Each tree is written whole under each option set
//! ([`option_sets`]), which makes a cell, `PRESET/TREE/OPTIONS`. For each cell `run` writes
//! `WRITE:CLASS:HTML`: the FNV-1a hash of the write, or `refused-RULE`, or `panic`; how it reads
//! back ([`check`]); and the hash of the HTML it reads back as, normalized, or `-`. An input whose
//! parse panics is the one word `panicked`.

#[path = "../../tests/support/mod.rs"]
#[allow(unused_imports)]
mod support;

use base_markdown::stream::{EventKind, Reference, Tag, Target, Text};
use base_markdown::{
    AlignKind, Document, Editor, IndentOptions, LineWrapping, MarkdownOptions, NodeId,
    ParseOptions, ReferenceKind,
};
use std::collections::{BTreeSet, HashSet};
use std::io::Write;
use std::path::Path;

fn main() {
    let arguments: Vec<String> = std::env::args().collect();
    let mut out = std::io::BufWriter::new(std::io::stdout().lock());
    match arguments.get(1).map(String::as_str) {
        Some("corpus") => corpus(
            Path::new(&arguments[2]),
            Path::new(&arguments[3]),
            arguments[4].parse().expect("SIZE is a number"),
            &mut out,
        ),
        Some("labels") => {
            for label in labels() {
                writeln!(out, "{label}").unwrap();
            }
        }
        Some("run") => run(
            Path::new(&arguments[2]),
            arguments
                .get(3)
                .map_or(0, |from| from.parse().expect("FROM is a number")),
            &mut out,
        ),
        Some("detail") => detail(Path::new(&arguments[2]), &arguments[3..], &mut out),
        _ => {
            eprintln!("usage: writer-gate corpus FILES OUT SIZE | labels | run CHUNK [FROM] | detail CHUNK INDEX...");
            std::process::exit(2);
        }
    }
    out.flush().unwrap();
}

/// The FNV-1a hash of `text`, the same on every platform and toolchain.
fn hash(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// The presets each input is parsed under: the default, GFM and CommonMark options, each with
/// `unbound_references` as it has it and flipped, `~unbound`.
fn presets() -> Vec<(String, ParseOptions)> {
    let mut all = Vec::new();
    for (name, parse) in [
        ("default", ParseOptions::default()),
        ("gfm", ParseOptions::gfm()),
        ("commonmark", ParseOptions::commonmark()),
    ] {
        let mut flipped = parse.clone();
        flipped.unbound_references = !parse.unbound_references;
        all.push((name.to_owned(), parse));
        all.push((format!("{name}~unbound"), flipped));
    }
    all
}

/// The trees made of each parse, in the order of [`labels`]. A session's commit normalizes the
/// tree its edits leave, so the edited tree before normalizing, which an earlier driver wrote, is
/// not written: a caller gets one only by building the view's events again, or loading one.
const TREES: [&str; 3] = ["parsed", "normalized", "edited-normalized"];

/// The writer's option sets: the default, and `unwrap`, which the earlier gates ran, and two
/// that set every other option away from its default between them.
fn option_sets() -> Vec<(&'static str, MarkdownOptions)> {
    let default = MarkdownOptions::default;
    vec![
        ("default", default()),
        (
            "unwrap",
            MarkdownOptions {
                line_wrapping: LineWrapping::Unwrap,
                ..default()
            },
        ),
        (
            "tab",
            MarkdownOptions {
                list_item_indent: IndentOptions::Tab,
                bullet: '*',
                bullet_other: '+',
                bullet_ordered: ')',
                emphasis: '_',
                strong: '_',
                fence: '~',
                rule: '-',
                close_atx: true,
                ..default()
            },
        ),
        (
            "mixed",
            MarkdownOptions {
                list_item_indent: IndentOptions::Mixed,
                bullet: '+',
                bullet_other: '-',
                quote: '\'',
                resource_link: true,
                rule: '_',
                rule_repetition: 5,
                rule_spaces: true,
                tight_definitions: true,
                ..default()
            },
        ),
    ]
}

/// Each cell's label, `PRESET/TREE/OPTIONS`, in the order `run` writes the cells.
fn labels() -> Vec<String> {
    let mut labels = Vec::new();
    for (preset, _) in presets() {
        for tree in TREES {
            for (options, _) in option_sets() {
                labels.push(format!("{preset}/{tree}/{options}"));
            }
        }
    }
    labels
}

/// A cell: what one write gave, and how it reads back.
struct Cell {
    written: Result<String, String>,
    class: &'static str,
    html: Option<u64>,
}

/// Write `document` whole under `options`, and judge how the output reads back against the tree
/// normalized (and unwrapped under `Unwrap`, as the contract tests compare it): `pass`, `norm`
/// (the tree read back is not normalized), `html` (it renders otherwise), `tree` (the test
/// suite's canonical tree differs), `unstable` (written again, it differs), or `refused` or
/// `panic`.
fn check(document: &Document<String>, options: &MarkdownOptions) -> Cell {
    let written = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        base_markdown::to_markdown_with_options(document, options)
    })) {
        Err(_) => {
            return Cell {
                written: Err("panic".into()),
                class: "panic",
                html: None,
            }
        }
        Ok(Err(error)) => {
            return Cell {
                written: Err(format!("refused-{}", error.rule_id)),
                class: "refused",
                html: None,
            }
        }
        Ok(Ok(text)) => text,
    };
    let judged = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut expected = support::session::normalized_once(document.clone());
        if options.line_wrapping == LineWrapping::Unwrap {
            expected = support::round_trip::unwrapped_as(&expected, Some(&written));
        }
        let read = support::session::normalized_once(
            Document::parse(written.clone(), document.parse_options())
                .expect("a parse of a string never fails"),
        );
        let html = support::round_trip::html(&read);
        let class = if !support::unchanged_by_normalize(&read) {
            "norm"
        } else if html != support::round_trip::html(&expected) {
            "html"
        } else if support::fixture::canonical(&read) != support::fixture::canonical(&expected) {
            "tree"
        } else {
            match base_markdown::to_markdown_with_options(&read, options) {
                Ok(again) if again == written => "pass",
                _ => "unstable",
            }
        };
        (class, hash(&html))
    }));
    let (class, html) = judged.map_or(("panic", None), |(class, html)| (class, Some(html)));
    Cell {
        written: Ok(written),
        class,
        html,
    }
}

/// Every cell of `source`, the input at `index` of its chunk, in the order of [`labels`].
fn cells(source: &str, index: usize) -> Vec<Cell> {
    let mut all = Vec::new();
    for (preset, (_, parse)) in presets().iter().enumerate() {
        let parsed =
            Document::parse(source.to_owned(), parse).expect("a parse of a string never fails");
        let normalized = support::session::normalized_once(parsed.clone());
        let edited = support::session::edit(parsed.clone(), |mut editor| {
            let mut random = Random::new(index as u64 * 8 + preset as u64 + 1);
            let (mut loose, mut built) = (Vec::new(), BTreeSet::new());
            for _ in 0..1 + random.below(8) {
                edit(&mut editor, &mut random, &mut loose, &mut built);
            }
            support::session::commit_normalizing_once(editor)
        });
        for document in [&parsed, &normalized, &edited] {
            for (_, options) in option_sets() {
                all.push(check(document, &options));
            }
        }
    }
    all
}

/// The inputs of a chunk: NUL-separated sources.
fn read_chunk(path: &Path) -> (String, Vec<String>) {
    let name = path
        .file_stem()
        .expect("a chunk is a file")
        .to_string_lossy()
        .into_owned();
    let text = std::fs::read_to_string(path).expect("a chunk is UTF-8");
    let sources = text
        .split('\0')
        .filter(|source| !source.is_empty())
        .map(str::to_owned)
        .collect();
    (name, sources)
}

/// From here on, a panic is caught and recorded as the cell's or the input's class, so it prints
/// nothing. Before, while the arguments and the chunk are read, a panic ends the driver with its
/// message and status 101, which the task reports as a failure, not as a crash.
fn quiet_panics() {
    std::panic::set_hook(Box::new(|_| {}));
}

fn run(path: &Path, from: usize, out: &mut impl Write) {
    let (name, sources) = read_chunk(path);
    quiet_panics();
    for (index, source) in sources.iter().enumerate().skip(from) {
        let line = std::panic::catch_unwind(|| {
            cells(source, index)
                .into_iter()
                .map(|cell| {
                    let written = match &cell.written {
                        Ok(text) => format!("{:016x}", hash(text)),
                        Err(error) => error.clone(),
                    };
                    let html = cell
                        .html
                        .map_or("-".to_owned(), |html| format!("{html:016x}"));
                    format!("{written}:{}:{html}", cell.class)
                })
                .collect::<Vec<_>>()
                .join(" ")
        })
        .unwrap_or_else(|_| "panicked".to_owned());
        writeln!(out, "{name}:{index}\t{line}").unwrap();
        // A crash, such as a stack overflow, ends the process, so each line goes out as it is
        // made, and the task finds the input that crashed after the last.
        out.flush().unwrap();
    }
}

fn detail(path: &Path, indexes: &[String], out: &mut impl Write) {
    let (name, sources) = read_chunk(path);
    let labels = labels();
    let indexes: Vec<usize> = indexes
        .iter()
        .map(|index| index.parse().expect("INDEX is a number"))
        .filter(|&index| index < sources.len())
        .collect();
    quiet_panics();
    for index in indexes {
        let source = &sources[index];
        let cells = std::panic::catch_unwind(|| cells(source, index)).ok();
        let cells: Vec<serde_json::Value> = cells
            .into_iter()
            .flatten()
            .zip(&labels)
            .map(|(cell, label)| {
                let written = match cell.written {
                    Ok(text) => serde_json::json!({ "ok": text }),
                    Err(error) => serde_json::json!({ "err": error }),
                };
                serde_json::json!({ "label": label, "class": cell.class, "written": written })
            })
            .collect();
        let line = serde_json::json!({ "input": format!("{name}:{index}"), "source": source, "cells": cells });
        writeln!(out, "{line}").unwrap();
    }
}

// The corpus.

/// The generators of `tests/support/corpus.rs` beyond the contract tests' corpora,
/// `support::corpus::CORPORA`, each with its seed, numbered on from theirs, and the share of the
/// size it makes: `attention`, whose inputs take longer, makes one for every ten of the others.
const MORE_GENERATORS: [(&str, u64, support::corpus::Generator, usize); 2] = [
    ("attention", 8, support::corpus::attention, 10),
    ("language", 9, support::corpus::language, 1),
];

/// The most inputs, and bytes, of one chunk.
const CHUNK_INPUTS: usize = 2_000;
const CHUNK_BYTES: usize = 1 << 20;

/// Write the corpus into `out`, as chunks `NAME~NNN.nul` of NUL-separated sources, and a line per
/// corpus to `report`: its name, inputs and bytes.
///
/// - The first `size` inputs of each corpus of `support::corpus::CORPORA`, with its seed, so
///   that they are the contract tests' samples, and of [`MORE_GENERATORS`].
/// - `literals`: every string literal of the Rust files that `files` lists, which hold the tests'
///   inputs and expected outputs and the spec examples, each once, in the order they first
///   appear; `literals-nested`, each in a block quote, a bullet item, an ordered item, or an
///   item numbered `10)`, in turn; and `literals-crlf`, each with CRLF line endings, or CR for
///   every third.
/// - `documents`: each Markdown file that `files` lists, whole, and each of its sections that
///   start at a line starting with `#`.
/// - `stress`: [`stress`].
fn corpus(files: &Path, out: &Path, size: usize, report: &mut impl Write) {
    std::fs::create_dir_all(out).unwrap();
    let corpora = support::corpus::CORPORA
        .iter()
        .map(|&(name, seed, generate)| (name, seed, generate, 1));
    for (name, seed, generate, share) in corpora.chain(MORE_GENERATORS) {
        // `html blocks` is `html-blocks`, as the name of a file.
        let name = name.replace(' ', "-");
        let mut random = support::corpus::Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let count = size / share;
        let inputs: Vec<String> = (0..count).map(|_| generate(&mut random)).collect();
        write_corpus(out, &name, &inputs, report);
    }
    let list = std::fs::read_to_string(files).expect("FILES lists the files to read");
    let paths: Vec<&str> = list.lines().filter(|line| !line.is_empty()).collect();
    let mut literals = Vec::new();
    let mut seen = HashSet::new();
    let mut documents = Vec::new();
    for path in &paths {
        let Ok(text) = std::fs::read_to_string(path) else {
            continue;
        };
        if path.ends_with(".rs") {
            for literal in string_literals(&text) {
                if !literal.is_empty() && seen.insert(literal.clone()) {
                    literals.push(literal);
                }
            }
        } else if path.ends_with(".md") {
            documents.push(text.clone());
            let mut section = String::new();
            for line in text.split_inclusive('\n') {
                if line.starts_with('#') && !section.is_empty() {
                    documents.push(std::mem::take(&mut section));
                }
                section.push_str(line);
            }
            if section.len() < text.len() {
                documents.push(section);
            }
        }
    }
    let nested: Vec<String> = literals
        .iter()
        .enumerate()
        .map(|(index, literal)| {
            let (first, rest) =
                [("> ", "> "), ("- ", "  "), ("1. ", "   "), ("10) ", "    ")][index % 4];
            let mut nested = String::new();
            for (line_index, line) in literal.split_inclusive('\n').enumerate() {
                nested.push_str(if line_index == 0 { first } else { rest });
                nested.push_str(line);
            }
            nested
        })
        .collect();
    let crlf: Vec<String> = literals
        .iter()
        .enumerate()
        .map(|(index, literal)| literal.replace('\n', if index % 3 == 2 { "\r" } else { "\r\n" }))
        .collect();
    write_corpus(out, "literals", &literals, report);
    write_corpus(out, "literals-nested", &nested, report);
    write_corpus(out, "literals-crlf", &crlf, report);
    write_corpus(out, "documents", &documents, report);
    write_corpus(out, "stress", &stress(), report);
}

/// `stress`: the shapes that the other corpora are too small to hold. Many definitions, which
/// fill the groups of the table that binds references to them; nesting about as deep as the
/// writer writes (`NESTING_DEPTH_LIMIT`, 128), and deeper, which it refuses; and a table with
/// more cells missing than the parser pads.
fn stress() -> Vec<String> {
    let mut inputs = Vec::new();
    for count in [100, 1_000, 3_000, 10_000, 30_000] {
        let mut definitions = String::new();
        let mut references = String::new();
        for index in 0..count {
            definitions.push_str(&format!("[d{index}]: /u{index}\n"));
            if index % 7 == 0 {
                references.push_str(&format!("[D{index}] [x][d{index}] "));
            }
        }
        inputs.push(format!("{references}\n\n{definitions}"));
        inputs.push(format!("{definitions}\n{references}\n"));
    }
    for depth in [64, 120, 126, 127, 128, 129, 130, 200, 1_000] {
        for open in ["> ", "- ", "1. ", "* > ", "> 1) "] {
            inputs.push(format!("{}a\n", open.repeat(depth)));
        }
        let emphasis: String = (0..depth).map(|level| ["*a ", "_b "][level % 2]).collect();
        let closing: String = (0..depth)
            .rev()
            .map(|level| [" a*", " b_"][level % 2])
            .collect();
        inputs.push(format!("{emphasis}c{closing}\n"));
        inputs.push(format!("{}x{}\n", "[".repeat(depth), "](/u)".repeat(depth)));
        inputs.push(format!("{}x{}\n", "**".repeat(depth), "**".repeat(depth)));
    }
    // A table whose rows lack more cells than the parser pads, `PADDED_CELL_COUNT_LIMIT`, 16,384,
    // which it ends there.
    let head = format!("{}|\n{}|\n", "| h ".repeat(200), "| - ".repeat(200));
    inputs.push(format!("{head}{}", "| x |\n".repeat(100)));
    inputs
}

/// Write `inputs` as the chunks of corpus `name`, none of them empty, as a chunk cannot hold an
/// empty source.
fn write_corpus(out: &Path, name: &str, inputs: &[String], report: &mut impl Write) {
    let inputs: Vec<&String> = inputs
        .iter()
        .filter(|input| !input.is_empty() && !input.contains('\0'))
        .collect();
    let (mut chunk, mut count, mut number) = (String::new(), 0, 0);
    let flush = |chunk: &mut String, count: &mut usize, number: &mut usize| {
        if *count > 0 {
            std::fs::write(
                out.join(format!("{name}~{number:03}.nul")),
                chunk.as_bytes(),
            )
            .unwrap();
            chunk.clear();
            *count = 0;
            *number += 1;
        }
    };
    for input in &inputs {
        if count == CHUNK_INPUTS || (count > 0 && chunk.len() + input.len() > CHUNK_BYTES) {
            flush(&mut chunk, &mut count, &mut number);
        }
        chunk.push_str(input);
        chunk.push('\0');
        count += 1;
    }
    flush(&mut chunk, &mut count, &mut number);
    let bytes: usize = inputs.iter().map(|input| input.len()).sum();
    writeln!(report, "{name}\t{}\t{bytes}", inputs.len()).unwrap();
}

/// Skip a line continuation's line ending and the whitespace that starts the next line.
fn continuation(characters: &mut std::str::CharIndices<'_>) {
    let rest = characters.as_str();
    let skipped = rest.len() - rest.trim_start().len();
    for _ in 0..rest[..skipped].chars().count() {
        characters.next();
    }
}

/// The string literals of Rust source `text`, decoded: plain, byte and raw strings, outside
/// comments, with character literals and lifetimes told apart from them.
fn string_literals(text: &str) -> Vec<String> {
    let bytes = text.as_bytes();
    let mut literals = Vec::new();
    let mut at = 0;
    let identifier = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_';
    while at < bytes.len() {
        match bytes[at] {
            b'/' if bytes.get(at + 1) == Some(&b'/') => {
                at = text[at..].find('\n').map_or(bytes.len(), |end| at + end);
            }
            b'/' if bytes.get(at + 1) == Some(&b'*') => {
                let mut depth = 0;
                while at < bytes.len() {
                    if bytes[at..].starts_with(b"/*") {
                        depth += 1;
                        at += 2;
                    } else if bytes[at..].starts_with(b"*/") {
                        depth -= 1;
                        at += 2;
                        if depth == 0 {
                            break;
                        }
                    } else {
                        at += 1;
                    }
                }
            }
            // `r"…"`, `br"…"` or `cr"…"`, with any number of `#`.
            b'r' if (at == 0
                || !identifier(bytes[at - 1])
                || (matches!(bytes[at - 1], b'b' | b'c')
                    && (at == 1 || !identifier(bytes[at - 2]))))
                && matches!(bytes.get(at + 1), Some(b'"' | b'#')) =>
            {
                let hashes = bytes[at + 1..]
                    .iter()
                    .take_while(|&&byte| byte == b'#')
                    .count();
                if bytes.get(at + 1 + hashes) != Some(&b'"') {
                    // A raw identifier, `r#name`.
                    at += 1 + hashes;
                    continue;
                }
                let start = at + 2 + hashes;
                let close = format!("\"{}", "#".repeat(hashes));
                let end = text[start..]
                    .find(&close)
                    .map_or(bytes.len(), |end| start + end);
                literals.push(text[start..end].to_owned());
                at = (end + close.len()).min(bytes.len());
            }
            b'"' => {
                let mut literal = String::new();
                let mut characters = text[at + 1..].char_indices();
                let mut end = bytes.len();
                while let Some((offset, character)) = characters.next() {
                    match character {
                        '"' => {
                            end = at + 1 + offset + 1;
                            break;
                        }
                        '\\' => match characters.next().map(|(_, escaped)| escaped) {
                            Some('n') => literal.push('\n'),
                            Some('r') => literal.push('\r'),
                            Some('t') => literal.push('\t'),
                            Some('0') => literal.push('\0'),
                            Some('x') => {
                                let digits: String = characters
                                    .by_ref()
                                    .take(2)
                                    .map(|(_, digit)| digit)
                                    .collect();
                                if let Some(value) = u32::from_str_radix(&digits, 16)
                                    .ok()
                                    .and_then(char::from_u32)
                                {
                                    literal.push(value);
                                }
                            }
                            Some('u') => {
                                let digits: String = characters
                                    .by_ref()
                                    .map(|(_, digit)| digit)
                                    .take_while(|&digit| digit != '}')
                                    .filter(|&digit| digit != '{')
                                    .collect();
                                if let Some(value) = u32::from_str_radix(&digits, 16)
                                    .ok()
                                    .and_then(char::from_u32)
                                {
                                    literal.push(value);
                                }
                            }
                            Some('\n') => continuation(&mut characters),
                            Some('\r') if characters.as_str().starts_with('\n') => {
                                continuation(&mut characters);
                            }
                            Some(other) => literal.push(other),
                            None => {}
                        },
                        other => literal.push(other),
                    }
                }
                literals.push(literal);
                at = end;
            }
            b'\'' => {
                // A character literal, `'a'` or `'\n'`, or a lifetime, `'a`.
                let rest = &text[at + 1..];
                let mut characters = rest.chars();
                match characters.next() {
                    Some('\\') => {
                        // An escape: the quote that closes it comes after the escaped character,
                        // which is ASCII, so `'\''` holds an escaped quote.
                        at = rest
                            .get(2..)
                            .and_then(|after| after.find('\''))
                            .map_or(bytes.len(), |end| at + 1 + 2 + end + 1);
                    }
                    Some(character) if characters.next() == Some('\'') => {
                        at += 1 + character.len_utf8() + 1;
                    }
                    _ => at += 1,
                }
            }
            _ => at += 1,
        }
    }
    literals
}

// The edits, which `edited-normalized` trees are given in a session, through the public API
// only, so that the driver builds against an earlier revision that has the `Editor`'s edits too.

/// A xorshift generator, as `tests/support/corpus.rs` has, seeded apart from it.
struct Random(u64);

impl Random {
    fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1)
    }
    fn below(&mut self, bound: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % bound.max(1) as u64) as usize
    }
    fn pick<T: Copy>(&mut self, items: &[T]) -> Option<T> {
        self.pick_ref(items).copied()
    }
    fn pick_ref<'a, T>(&mut self, items: &'a [T]) -> Option<&'a T> {
        (!items.is_empty()).then(|| &items[self.below(items.len())])
    }
}

fn block_container(kind: &EventKind<'_>) -> bool {
    matches!(
        kind,
        EventKind::Start(
            Tag::Document { .. }
                | Tag::BlockQuote
                | Tag::Item { .. }
                | Tag::FootnoteDefinition { .. }
        )
    )
}

fn phrasing_container(kind: &EventKind<'_>) -> bool {
    matches!(
        kind,
        EventKind::Start(
            Tag::Paragraph
                | Tag::Heading(_)
                | Tag::TableCell
                | Tag::Emphasis
                | Tag::Strong
                | Tag::Delete
                | Tag::Link(_)
                | Tag::Image(_)
        )
    )
}

fn text(value: &str) -> Text<'static> {
    Text::from(value.to_owned())
}

/// `ids`, nodes in document order, as the sites an edit picks among: each node, but a run of text
/// siblings next to each other, which is one site. A parser may split a text where another gives
/// one, so an edit that picked nodes would pick others after any text that it splits otherwise,
/// and the edited trees of the two could not be compared; picking sites, and acting on a run of
/// text as a whole, it makes the same edits wherever the two trees hold the same text.
fn sites<'id>(document: &Editor<'id, String>, ids: &[NodeId<'id>]) -> Vec<Vec<NodeId<'id>>> {
    let view = document.view();
    let is_text = |id| matches!(view.node(id).unwrap().kind(), EventKind::Text(_));
    let follows_text = |last: NodeId<'id>, id| {
        is_text(last)
            && view
                .node(last)
                .unwrap()
                .next_sibling()
                .map(|node| node.id())
                == Some(id)
    };
    let mut sites: Vec<Vec<NodeId<'id>>> = Vec::new();
    for &id in ids {
        let joins = is_text(id)
            && sites
                .last()
                .and_then(|site| site.last())
                .is_some_and(|&last| follows_text(last, id));
        match sites.last_mut() {
            Some(site) if joins => site.push(id),
            _ => sites.push(vec![id]),
        }
    }
    sites
}

/// Attach `site`, now the last children of `parent`, in order, before a random site of the other
/// children of `parent` ([`sites`]), or leave it last.
fn place<'id>(
    document: &mut Editor<'id, String>,
    random: &mut Random,
    parent: NodeId<'id>,
    site: &[NodeId<'id>],
) {
    let children: Vec<NodeId> = document
        .view()
        .node(parent)
        .unwrap()
        .children()
        .map(|node| node.id())
        .filter(|child| !site.contains(child))
        .collect();
    if let Some(before) = random.pick_ref(&sites(document, &children)) {
        for &id in site {
            let _ = document.attach(parent, id, Some(before[0]));
        }
    }
}

/// One random edit: detach a definition or any site ([`sites`]), attach a detached one elsewhere,
/// add a table, a reference, a footnote call, inline content, a paragraph or a list, or set a
/// text, a run of which takes the text in its first node and loses the rest. Each edit may
/// refuse, which leaves the tree as it was.
fn edit<'id>(
    document: &mut Editor<'id, String>,
    random: &mut Random,
    loose: &mut Vec<Vec<NodeId<'id>>>,
    built: &mut BTreeSet<NodeId<'id>>,
) {
    let view = document.view();
    let ids: Vec<NodeId> = view.root().descendants().map(|node| node.id()).collect();
    let kind = |document: &Editor<'id, String>, id: NodeId<'id>| {
        document
            .view()
            .node(id)
            .expect("an ID of the document")
            .kind()
            .clone()
    };
    let of =
        |document: &Editor<'id, String>, test: fn(&EventKind<'_>) -> bool| -> Vec<NodeId<'id>> {
            ids.iter()
                .copied()
                .filter(|&id| test(&kind(document, id)))
                .collect()
        };
    match random.below(10) {
        0 | 1 => {
            let definitions = of(document, |kind| {
                matches!(
                    kind,
                    EventKind::Definition { .. } | EventKind::Start(Tag::FootnoteDefinition { .. })
                )
            });
            if let Some(id) = random.pick(&definitions) {
                if document.detach(id).is_ok() {
                    loose.push(vec![id]);
                }
            }
        }
        2 | 3 => {
            let Some(parent) = random.pick(&of(document, block_container)) else {
                return;
            };
            let columns = random.below(3);
            let Ok(table) = document.append_child(
                parent,
                EventKind::Start(Tag::Table {
                    alignments: vec![AlignKind::None; columns].into_boxed_slice(),
                }),
            ) else {
                return;
            };
            built.insert(table);
            if let Ok(body) = document.append_child(table, EventKind::Start(Tag::TableBody)) {
                for _ in 0..1 + random.below(3) {
                    let Ok(row) = document.append_child(body, EventKind::Start(Tag::TableRow))
                    else {
                        break;
                    };
                    for _ in 0..random.below(3) {
                        if let Ok(cell) =
                            document.append_child(row, EventKind::Start(Tag::TableCell))
                        {
                            let _ = document.append_child(cell, EventKind::Text(text("c")));
                        }
                    }
                }
            }
            place(document, random, parent, &[table]);
        }
        4 | 5 => {
            let Some(parent) = random.pick(&of(document, phrasing_container)) else {
                return;
            };
            let label = ["missing", "x", "foo", "a b"][random.below(4)];
            let kinds = [
                ReferenceKind::Shortcut,
                ReferenceKind::Collapsed,
                ReferenceKind::Full,
            ];
            let target = Target::Reference(Box::new(Reference {
                kind: kinds[random.below(3)],
                label: text(label),
            }));
            let new = match random.below(4) {
                0 => EventKind::FootnoteReference {
                    identifier: text(label),
                    label: None,
                },
                1 => EventKind::Start(Tag::Image(target)),
                _ => EventKind::Start(Tag::Link(target)),
            };
            let footnote = matches!(new, EventKind::FootnoteReference { .. });
            let Ok(id) = document.append_child(parent, new) else {
                return;
            };
            if !footnote && random.below(4) > 0 {
                let _ = document.append_child(id, EventKind::Text(text("r")));
            }
            place(document, random, parent, &[id]);
        }
        6 => {
            let Some(parent) = random.pick(&of(document, phrasing_container)) else {
                return;
            };
            let new = match random.below(5) {
                0 => EventKind::Text(text("")),
                1 => EventKind::Start(Tag::Emphasis),
                2 => EventKind::Code {
                    value: text(""),
                    language: None,
                },
                3 => EventKind::Start(Tag::Strong),
                _ => EventKind::Start(Tag::Link(Target::Resource {
                    destination: text("/u"),
                    title: None,
                })),
            };
            let Ok(id) = document.append_child(parent, new) else {
                return;
            };
            if random.below(2) > 0 {
                let _ = document
                    .append_child(id, EventKind::Text(text([" e ", "", "e"][random.below(3)])));
            }
            place(document, random, parent, &[id]);
        }
        7 => {
            let sites = sites(document, &ids[1.min(ids.len())..]);
            if let Some(site) = random.pick_ref(&sites) {
                let detached: Vec<NodeId> = site
                    .iter()
                    .copied()
                    .filter(|&id| document.detach(id).is_ok())
                    .collect();
                if !detached.is_empty() {
                    loose.push(detached);
                }
            }
        }
        8 => {
            let Some(site) = random.pick_ref(loose).cloned() else {
                return;
            };
            let containers = of(document, |kind| matches!(kind, EventKind::Start(_)));
            let Some(parent) = random.pick(&containers) else {
                return;
            };
            if document.attach(parent, site[0], None).is_ok() {
                for &id in &site[1..] {
                    let _ = document.attach(parent, id, None);
                }
                loose.retain(|other| other[0] != site[0]);
                place(document, random, parent, &site);
            }
        }
        _ => {
            let texts: Vec<Vec<NodeId>> = sites(document, &ids)
                .into_iter()
                .filter(|site| matches!(kind(document, site[0]), EventKind::Text(_)))
                .collect();
            match random.below(3) {
                0 => {
                    if let Some(site) = random.pick_ref(&texts) {
                        if document
                            .set_text(site[0], [" t ", ""][random.below(2)])
                            .is_ok()
                        {
                            for &id in &site[1..] {
                                let _ = document.detach(id);
                            }
                        }
                    }
                }
                _ => {
                    let Some(parent) = random.pick(&of(document, block_container)) else {
                        return;
                    };
                    let new = if random.below(2) == 0 {
                        EventKind::Start(Tag::Paragraph)
                    } else {
                        EventKind::Start(Tag::List {
                            start: None,
                            tight: true,
                        })
                    };
                    if let Ok(id) = document.append_child(parent, new) {
                        place(document, random, parent, &[id]);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn string_literals_are_decoded_outside_comments() {
        let source = r####"
            // "a comment"
            /* "a block /* nested */ comment" */
            fn f<'a>(x: &'a str) -> char { let _ = ('"', '\'', '\\'); 'x' }
            const A: &str = "tab\there \u{1F600} \x41\
                             continued";
            const B: &[u8] = b"bytes\n";
            const C: &str = r#"raw "quoted" \n"#;
            const D: &[u8] = br"raw bytes";
            let r#type = "after a raw identifier";
            const E: &CStr = cr#"c raw"#;
            let xr = 1; let y = xr"not raw";
            let crlf = CRLF;
        "####;
        // A line continuation at a CRLF line ending.
        let source = source.replace("CRLF", "\"a\\\r\n    b\"");
        assert_eq!(
            string_literals(&source),
            [
                "tab\there \u{1F600} Acontinued",
                "bytes\n",
                "raw \"quoted\" \\n",
                "raw bytes",
                "after a raw identifier",
                "c raw",
                "not raw",
                "ab",
            ]
        );
    }

    /// A run of text siblings is one site, and text apart from it, as the last child of an
    /// element before it, is another.
    #[test]
    fn a_run_of_text_is_one_site() {
        let document = Document::parse("a *b*\n".to_owned(), &ParseOptions::default())
            .expect("a parse of a string never fails");
        support::session::edit(document, |mut editor| {
            let paragraph = editor.view().root().first_child().unwrap().id();
            for value in ["c", "d"] {
                editor
                    .append_child(paragraph, EventKind::Text(text(value)))
                    .unwrap();
            }
            let ids: Vec<NodeId> = editor
                .view()
                .root()
                .descendants()
                .map(|node| node.id())
                .collect();
            let sizes: Vec<usize> = sites(&editor, &ids).iter().map(Vec::len).collect();
            // The root, the paragraph, `a `, the emphasis, `b`, `c` with `d`, and the line
            // ending after the paragraph.
            assert_eq!(sizes, [1, 1, 1, 1, 1, 2, 1]);
        });
    }

    #[test]
    fn labels_are_every_cell_once() {
        let labels = labels();
        assert_eq!(
            labels.len(),
            presets().len() * TREES.len() * option_sets().len()
        );
        assert_eq!(labels.iter().collect::<HashSet<_>>().len(), labels.len());
        assert_eq!(labels[0], "default/parsed/default");
        assert_eq!(labels[1], "default/parsed/unwrap");
    }
}
