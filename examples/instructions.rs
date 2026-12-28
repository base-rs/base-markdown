// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! Run one stage on one workload, for the instruction gate, `cargo bake benchmark:instructions`,
//! which counts the instructions of the stage's function alone under callgrind
//! (`design/performance.md`):
//!
//! ```sh
//! instructions STAGE PRESET FILE
//! ```
//!
//! `STAGE` is `events`, `parse`, `html`, `normalize` or `markdown`. `PRESET` is `cm` or `gfm`, as
//! the comparison harness runs them (`benches/comparison/`), CommonMark, or GFM without
//! footnotes, or `default`, [`Options::default`], which most callers use; each with raw HTML and
//! every protocol allowed. What a stage needs first, such as the document that `normalize` and
//! `markdown` take, is made outside its function.
//!
//! The gate counts each stage with `--toggle-collect=*::stage_NAME`, which toggles callgrind's
//! counting at each entry to a function the pattern names and at its exit, nested ones too. So a
//! stage's function must be neither generic nor recursive, and hold nothing whose path ends in
//! its name, such as a nested `fn` of that name (a closure's path ends in `{{closure}}`), so that
//! the pattern names it once and nothing inside it.

use base_markdown::{Document, EventParser, MarkdownOptions, Options};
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

/// A session that normalizes the document and commits it, counting the commit too
/// (`design/spelling.md`, *Scope*).
#[inline(never)]
fn stage_normalize(document: Document<&str>) -> Document<&str> {
    document.edit(MarkdownOptions::default(), |mut editor| {
        editor.normalize();
        editor.commit()
    })
}

/// The canonical write, of a normalized document (`design/layers.md`).
#[inline(never)]
fn stage_markdown(document: &Document<&str>) -> Option<String> {
    base_markdown::to_markdown(document).ok()
}

fn main() {
    let arguments: Vec<String> = std::env::args().collect();
    let [_, stage, preset, path] = arguments.as_slice() else {
        panic!("usage: instructions STAGE PRESET FILE");
    };
    let source = std::fs::read_to_string(path).unwrap();
    let mut options = match preset.as_str() {
        "cm" => Options::commonmark(),
        "gfm" => Options::gfm(),
        "default" => Options::default(),
        other => panic!("unknown preset {}", other),
    };
    if preset == "gfm" {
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
            let document = stage_parse(source, &options);
            black_box(stage_normalize(document));
        }
        "markdown" => {
            let document = stage_normalize(stage_parse(source, &options));
            drop(black_box(stage_markdown(&document)));
        }
        other => panic!("unknown stage {}", other),
    }
}
