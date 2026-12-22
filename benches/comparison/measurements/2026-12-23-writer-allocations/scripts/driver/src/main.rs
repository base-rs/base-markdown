// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! One call of the writer on one workload, measured one way:
//!
//! ```sh
//! driver CALL PRESET FILE MODE
//! ```
//!
//! `CALL` is `to_markdown`, on a document parsed and normalized outside the call, as the
//! `markdown` stage of `examples/instructions.rs` writes it, or `normalize_markdown`, which parses,
//! normalizes and writes a string (`normalize_markdown_with_options` with the preset's parse
//! options). `PRESET` is `cm` or `gfm`, the comparison harness's profiles, with raw HTML and every
//! protocol allowed and GFM without footnotes, as `examples/instructions.rs` has them. `MODE` is:
//!
//! - `time`: the harness's method, 200 ms of calls as warmup and then seven batches of about 150
//!   ms, printing the median batch's time per call in milliseconds;
//! - `count`, in a build with the `count` feature: three calls, printing the third's allocations,
//!   growths (reallocations), bytes requested (each allocation's size and each reallocation's new
//!   size), and peak heap, the most bytes live during the call above those live at its start;
//! - `once`: one call, in `measured`, for callgrind's `--toggle-collect`.
//!
//! Each prints one tab-separated line: the mode's figures, then the bytes written.

use base_markdown::{Document, Options};
use std::hint::black_box;
use std::time::{Duration, Instant};

#[cfg(feature = "count")]
mod count {
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};

    pub static ON: AtomicBool = AtomicBool::new(false);
    pub static ALLOCATIONS: AtomicUsize = AtomicUsize::new(0);
    pub static GROWTHS: AtomicUsize = AtomicUsize::new(0);
    pub static REQUESTED: AtomicUsize = AtomicUsize::new(0);
    pub static LIVE: AtomicUsize = AtomicUsize::new(0);
    pub static PEAK: AtomicUsize = AtomicUsize::new(0);

    fn live(add: usize, remove: usize) {
        let now = LIVE.load(Relaxed) + add - remove;
        LIVE.store(now, Relaxed);
        if now > PEAK.load(Relaxed) {
            PEAK.store(now, Relaxed);
        }
    }

    pub struct Counting;

    // The driver has one thread, so the counters need no more than relaxed stores.
    unsafe impl GlobalAlloc for Counting {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            if ON.load(Relaxed) {
                ALLOCATIONS.fetch_add(1, Relaxed);
                REQUESTED.fetch_add(layout.size(), Relaxed);
            }
            live(layout.size(), 0);
            unsafe { System.alloc(layout) }
        }
        unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
            live(0, layout.size());
            unsafe { System.dealloc(pointer, layout) }
        }
        unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, size: usize) -> *mut u8 {
            if ON.load(Relaxed) {
                GROWTHS.fetch_add(1, Relaxed);
                REQUESTED.fetch_add(size, Relaxed);
            }
            live(size, layout.size());
            unsafe { System.realloc(pointer, layout, size) }
        }
    }

    #[global_allocator]
    static COUNTING: Counting = Counting;
}

/// The measured call, which returns the bytes it wrote.
#[inline(never)]
fn measured(call: &str, source: &str, document: &Document<&str>, options: &Options) -> usize {
    match call {
        "to_markdown" => base_markdown::to_markdown(document).unwrap().len(),
        "normalize_markdown" => {
            base_markdown::normalize_markdown_with_options(source, &options.parse)
                .unwrap()
                .len()
        }
        other => panic!("unknown call {other}"),
    }
}

fn main() {
    let arguments: Vec<String> = std::env::args().collect();
    let [_, call, preset, path, mode] = arguments.as_slice() else {
        panic!("usage: driver CALL PRESET FILE MODE");
    };
    let mut options = match preset.as_str() {
        "cm" => Options::commonmark(),
        "gfm" => Options::gfm(),
        other => panic!("unknown preset {other}"),
    };
    if preset == "gfm" {
        options.parse.footnote = false;
    }
    options.compile.allow_dangerous_html = true;
    options.compile.allow_dangerous_protocol = true;
    let source = std::fs::read_to_string(path).unwrap();
    let mut document = Document::parse(source.as_str(), &options.parse).unwrap();
    document.normalize();
    let call = black_box(call.as_str());
    let run = || measured(call, black_box(&source), black_box(&document), &options);
    match mode.as_str() {
        "time" => {
            let started = Instant::now();
            let mut calls = 0usize;
            let mut written = 0;
            while started.elapsed() < Duration::from_millis(200) {
                written = black_box(run());
                calls += 1;
            }
            let each = started.elapsed().as_secs_f64() / calls as f64;
            let iterations = ((0.15 / each).ceil() as usize).max(1);
            let mut batches: Vec<f64> = (0..7)
                .map(|_| {
                    let batch = Instant::now();
                    for _ in 0..iterations {
                        black_box(run());
                    }
                    batch.elapsed().as_secs_f64() / iterations as f64
                })
                .collect();
            batches.sort_by(f64::total_cmp);
            println!("{:.4}\t{written}", batches[3] * 1000.0);
        }
        #[cfg(feature = "count")]
        "count" => {
            use count::*;
            use std::sync::atomic::Ordering::Relaxed;
            let mut written = 0;
            for round in 0..3 {
                if round == 2 {
                    PEAK.store(LIVE.load(Relaxed), Relaxed);
                    ON.store(true, Relaxed);
                }
                let start = LIVE.load(Relaxed);
                written = run();
                ON.store(false, Relaxed);
                if round == 2 {
                    println!(
                        "{}\t{}\t{}\t{}\t{written}",
                        ALLOCATIONS.load(Relaxed),
                        GROWTHS.load(Relaxed),
                        REQUESTED.load(Relaxed),
                        PEAK.load(Relaxed) - start,
                    );
                }
            }
            black_box(written);
        }
        "once" => println!("{}", run()),
        other => panic!("unknown mode {other}"),
    }
}
