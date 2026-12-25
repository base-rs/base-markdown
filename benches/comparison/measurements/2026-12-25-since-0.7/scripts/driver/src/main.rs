// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! One stage on one workload, measured one way:
//!
//! ```sh
//! driver STAGE PRESET FILE MODE
//! ```
//!
//! `STAGE` is one of the instruction gate's (`examples/instructions.rs`): `events`, every event of
//! an `EventParser`; `parse`, `Document::parse`; `html`, `to_html_with_options`; `normalize`,
//! `Document::normalize` of a document parsed outside it; `markdown`, `to_markdown` of a document
//! parsed and normalized outside it. With the `buffer` feature, `buffer` is `Buffer::to_html`
//! through one `Buffer` kept for the process, warm after its first conversion. Each stage includes
//! dropping what it makes, as the comparison harness's engines do. `PRESET` is `cm`, `gfm` or
//! `default`, as the gate's driver has them: `Options::commonmark()`, `Options::gfm()` without
//! footnotes, or `Options::default()`, each with raw HTML and every protocol allowed. `MODE` is:
//!
//! - `time`: the harness's method, 200 ms of calls as warmup and then seven batches of about 150
//!   ms, printing the median batch's time per call in milliseconds. A batch of `normalize` parses
//!   its documents first, outside the time, as normalizing changes them;
//! - `once`: one call, in `measured`, for callgrind's `--toggle-collect=*::measured`, after one
//!   outside it for `buffer`, so that the `Buffer` it counts is warm.

use base_markdown::{Document, EventParser, Options};
use std::hint::black_box;
use std::time::{Duration, Instant};

/// What a stage reads: the source, and the document `normalize` and `markdown` start from.
struct Input<'a> {
    source: &'a str,
    options: &'a Options,
    /// A parsed and normalized document, for `markdown`.
    normalized: Document<&'a str>,
    #[cfg(feature = "buffer")]
    buffer: base_markdown::Buffer,
}

/// The measured call. `parsed` is the document `normalize` normalizes.
#[inline(never)]
fn measured(stage: &str, input: &mut Input, parsed: Option<&mut Document<&str>>) -> usize {
    let (source, options) = (input.source, input.options);
    match stage {
        // As the gate's driver has it, whose loop inlines differently from an iterator adapter's.
        "events" => {
            for event in EventParser::new(source, &options.parse) {
                let _ = black_box(event);
            }
            0
        }
        "parse" => Document::parse(source, &options.parse).unwrap().nodes().len(),
        "html" => base_markdown::to_html_with_options(source, options).len(),
        "normalize" => {
            let document = parsed.unwrap();
            document.normalize();
            document.nodes().len()
        }
        "markdown" => base_markdown::to_markdown(&input.normalized).unwrap().len(),
        #[cfg(feature = "buffer")]
        "buffer" => input.buffer.to_html(source, options).len(),
        other => panic!("unknown stage {other}"),
    }
}

/// `count` documents parsed and ready for `normalize`, or none for another stage.
fn prepare<'a>(stage: &str, input: &Input<'a>, count: usize) -> Vec<Document<&'a str>> {
    let parse = || Document::parse(input.source, &input.options.parse).unwrap();
    if stage == "normalize" {
        (0..count).map(|_| parse()).collect()
    } else {
        Vec::new()
    }
}

/// The time of one batch of `count` calls, in seconds per call.
fn batch(stage: &str, input: &mut Input, count: usize) -> f64 {
    let mut documents = prepare(stage, input, count);
    let started = Instant::now();
    if documents.is_empty() {
        for _ in 0..count {
            black_box(measured(stage, input, None));
        }
    } else {
        for document in &mut documents {
            black_box(measured(stage, input, Some(document)));
        }
    }
    let elapsed = started.elapsed().as_secs_f64();
    drop(documents);
    elapsed / count as f64
}

fn main() {
    let arguments: Vec<String> = std::env::args().collect();
    let [_, stage, preset, path, mode] = arguments.as_slice() else {
        panic!("usage: driver STAGE PRESET FILE MODE");
    };
    let mut options = match preset.as_str() {
        "cm" => Options::commonmark(),
        "gfm" => Options::gfm(),
        "default" => Options::default(),
        other => panic!("unknown preset {other}"),
    };
    if preset == "gfm" {
        options.parse.footnote = false;
    }
    options.compile.allow_dangerous_html = true;
    options.compile.allow_dangerous_protocol = true;
    let source = std::fs::read_to_string(path).unwrap();
    let mut normalized = Document::parse(source.as_str(), &options.parse).unwrap();
    normalized.normalize();
    let mut input = Input {
        source: &source,
        options: &options,
        normalized,
        #[cfg(feature = "buffer")]
        buffer: base_markdown::Buffer::new(),
    };
    let stage = black_box(stage.as_str());
    match mode.as_str() {
        "time" => {
            // Warm up for 200 ms, in batches that grow, and size the batches from it.
            let started = Instant::now();
            let (mut calls, mut size, mut spent) = (0, 1, 0.0);
            while started.elapsed() < Duration::from_millis(200) {
                spent += batch(stage, &mut input, size) * size as f64;
                calls += size;
                size = (size * 2).min(1 << 16);
            }
            let each = spent / calls as f64;
            let count = ((0.15 / each).ceil() as usize).max(1);
            let mut batches: Vec<f64> = (0..7).map(|_| batch(stage, &mut input, count)).collect();
            batches.sort_by(f64::total_cmp);
            println!("{:.6}", batches[3] * 1000.0);
        }
        "once" => {
            // Outside `measured`, which callgrind counts.
            #[cfg(feature = "buffer")]
            if stage == "buffer" {
                black_box(input.buffer.to_html(input.source, input.options).len());
            }
            let mut documents = prepare(stage, &input, 1);
            println!("{}", measured(stage, &mut input, documents.first_mut()));
        }
        other => panic!("unknown mode {other}"),
    }
}
