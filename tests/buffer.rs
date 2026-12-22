// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! `Buffer` gives what `to_html_with_options`, `Document::render_html` and `EventParser::new` give,
//! whatever it converted before, and in time linear in each conversion's input.

mod support;
// The sweep sizes, which `cargo bake test:fuzz` runs at their full size.
#[path = "support/sweep.rs"]
mod sweep;

use base_markdown::{
    render_events, to_html_with_options, Buffer, CompileOptions, Document, Options,
};
use support::corpus::{self, Random};
use support::linear::{assert_linear, timed};
use support::parallel;

/// The presets checked: the defaults, GFM and `CommonMark`, each also with raw HTML and every
/// protocol allowed, as the comparison harness converts.
fn presets() -> Vec<Options> {
    let dangerous = |options: Options| Options {
        compile: CompileOptions {
            allow_dangerous_html: true,
            allow_dangerous_protocol: true,
            ..options.compile
        },
        ..options
    };
    vec![
        Options::default(),
        Options::gfm(),
        Options::commonmark(),
        dangerous(Options::default()),
        dangerous(Options::gfm()),
        dangerous(Options::commonmark()),
    ]
}

/// What `Document::render_html` writes for `document`.
fn render_html(document: &Document<&str>, options: &CompileOptions) -> String {
    let mut html = String::new();
    document.render_html(options, &mut html).unwrap();
    html
}

/// What a pipeline of its own renders from `buffer`'s events of `source`.
fn pipeline(buffer: &mut Buffer, source: &str, options: &Options) -> String {
    let mut html = String::new();
    render_events(
        source,
        buffer.events(source, &options.parse),
        &options.compile,
        &mut html,
    )
    .unwrap();
    html
}

/// Every input of the contract's corpora, in a fixed shuffle, converted from source, from its
/// document and through a pipeline of the buffer's events in turn, under each preset in rotation,
/// gives what a conversion of its own gives, so that nothing a conversion leaves behind, of any
/// input under any preset, changes the next.
#[test]
fn converts_every_input_as_a_conversion_of_its_own_in_any_order() {
    let inputs = corpus::inputs(sweep::size(1_000, 3_000));
    let presets = presets();
    let mut order: Vec<usize> = (0..inputs.len()).collect();
    let mut random = Random(0x9E37_79B9_7F4A_7C15);
    for index in (1..order.len()).rev() {
        order.swap(index, random.below(index + 1));
    }
    // Each thread converts its part of the shuffle with a buffer of its own.
    let threads = parallel::threads();
    let part = order.len().div_ceil(threads);
    parallel::map(threads, |thread| {
        let mut buffer = Buffer::new();
        for (step, &index) in order.iter().enumerate().skip(thread * part).take(part) {
            let (name, source) = &inputs[index];
            let options = &presets[step % presets.len()];
            let preset = step % presets.len();
            let html = to_html_with_options(source, options);
            assert_eq!(
                buffer.to_html(source, options),
                html,
                "{} {:?}, preset {}",
                name,
                source,
                preset
            );
            let document = Document::parse(source.as_str(), &options.parse).unwrap();
            assert_eq!(
                buffer.render_html(&document, &options.compile),
                render_html(&document, &options.compile),
                "{} {:?}, preset {}, as a document",
                name,
                source,
                preset
            );
            assert_eq!(
                pipeline(&mut buffer, source, options),
                html,
                "{} {:?}, preset {}, through its events",
                name,
                source,
                preset
            );
        }
    });
}

/// After a large document, with code blocks, definitions, tables and footnotes, whose buffers it
/// keeps, a buffer gives the right output for tiny and empty ones, which use a sliver of them,
/// through each of its methods, and again for the large one.
#[test]
fn converts_tiny_documents_after_a_large_one() {
    let large = "# h\n\n- a *b* [c] [^n]\n  ```\n  code\n  ```\n> q\n\n| x |\n| - |\n| y |\n\n\
                 [c]: /u\n\n[^n]: note\n"
        .repeat(5_000);
    let sources = [
        large.as_str(),
        "a",
        "",
        "```\nx\n```",
        "[c] [^n]\n",
        "    indented\n",
        large.as_str(),
        "| x |\n| - |\n",
    ];
    for options in presets() {
        let mut buffer = Buffer::new();
        for source in sources {
            let html = to_html_with_options(source, &options);
            let shown = source.get(..40).unwrap_or(source);
            assert_eq!(buffer.to_html(source, &options), html, "{:?}", shown);
            assert_eq!(pipeline(&mut buffer, source, &options), html, "{:?}", shown);
        }
        let document = Document::parse("*x* [c]\n", &options.parse).unwrap();
        assert_eq!(
            buffer.render_html(&document, &options.compile),
            render_html(&document, &options.compile)
        );
        assert_eq!(
            buffer.to_html("b", &options),
            to_html_with_options("b", &options)
        );
        // What it keeps is no part of what it shows.
        assert_eq!(format!("{:?}", buffer), "Buffer { .. }");
    }
}

/// A buffer that has converted a large document, which grows with the count, and whose block
/// arrays it keeps.
fn warm(count: usize, options: &Options) -> Buffer {
    let mut buffer = Buffer::new();
    buffer.to_html(
        &"a *b* `c`\n\n- d\n\n```\ne\n```\n".repeat(20 * count),
        options,
    );
    buffer
}

/// The small document that the timing tests convert again and again.
const SMALL: &str = "# h\n\n- a *b* [c](/u)\n\n```\nd\n```\n";

/// Conversions of a small document, after a large one whose buffers the buffer keeps, take time
/// linear in how many there are, and none in what is kept: the large document grows with them, so
/// a conversion that took time in the room it reuses would make them quadratic.
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn repeated_conversions_are_linear() {
    let options = Options::default();
    assert_linear("repeated conversions", 200, |count| {
        let mut buffer = warm(count, &options);
        timed(|| {
            for _ in 0..count {
                std::hint::black_box(buffer.to_html(SMALL, &options));
            }
        })
    });
}

/// Pipelines of a small document's events, after a large document whose block arrays the buffer
/// keeps, take time linear in how many there are, as conversions do
/// (`repeated_conversions_are_linear`).
#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn repeated_event_pipelines_are_linear() {
    let options = Options::default();
    assert_linear("repeated event pipelines", 200, |count| {
        let mut buffer = warm(count, &options);
        let mut html = String::new();
        timed(|| {
            for _ in 0..count {
                html.clear();
                render_events(
                    SMALL,
                    buffer.events(SMALL, &options.parse),
                    &options.compile,
                    &mut html,
                )
                .unwrap();
                std::hint::black_box(&html);
            }
        })
    });
}
