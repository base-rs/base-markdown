// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! Run one stage on one workload, for `cargo bake bench:instructions`, which counts the
//! instructions of the stage's function alone under callgrind (`design/performance.md`):
//!
//! ```sh
//! instructions STAGE DIALECT FILE
//! ```
//!
//! `STAGE` is `events`, `parse`, `html`, `normalize` or `markdown`, and `DIALECT` is `cm` or
//! `gfm`, as the comparison harness runs them (`benches/comparison/`): CommonMark, or GFM
//! without footnotes, with raw HTML and every protocol allowed. What a stage needs first, such as
//! the document that `normalize` and `markdown` take, is made outside its function.

use base_markdown::{Document, EventParser, Options};
use std::hint::black_box;

#[inline(never)]
fn stage_events(source: &str, options: &Options) {
    for event in EventParser::new(source, &options.parse) {
        let _ = black_box(event);
    }
}

#[inline(never)]
fn stage_parse<'a>(source: &'a str, options: &Options) -> Document<&'a str> {
    Document::parse(source, &options.parse).unwrap()
}

#[inline(never)]
fn stage_html(source: &str, options: &Options) -> String {
    base_markdown::to_html_with_options(source, options)
}

#[inline(never)]
fn stage_normalize(document: &mut Document<&str>) {
    document.normalize();
}

/// The canonical write, of a normalized document (`design/layers.md`).
#[inline(never)]
fn stage_markdown(document: &Document<&str>) -> Option<String> {
    base_markdown::to_markdown(document).ok()
}

fn main() {
    let arguments: Vec<String> = std::env::args().collect();
    let [_, stage, dialect, path] = arguments.as_slice() else {
        panic!("usage: instructions STAGE DIALECT FILE");
    };
    let source = std::fs::read_to_string(path).unwrap();
    let mut options = match dialect.as_str() {
        "cm" => Options::commonmark(),
        "gfm" => Options::gfm(),
        other => panic!("unknown dialect {}", other),
    };
    if dialect == "gfm" {
        options.parse.footnote = false;
    }
    options.compile.allow_dangerous_html = true;
    options.compile.allow_dangerous_protocol = true;
    let source = black_box(source.as_str());
    match stage.as_str() {
        "events" => stage_events(source, &options),
        "parse" => drop(black_box(stage_parse(source, &options))),
        "html" => drop(black_box(stage_html(source, &options))),
        "normalize" => {
            let mut document = stage_parse(source, &options);
            stage_normalize(&mut document);
            black_box(document);
        }
        "markdown" => {
            let mut document = stage_parse(source, &options);
            stage_normalize(&mut document);
            drop(black_box(stage_markdown(&document)));
        }
        other => panic!("unknown stage {}", other),
    }
}
