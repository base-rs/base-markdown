// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

use serde_json::{json, Value};
use std::{
    env, fs,
    hint::black_box,
    time::{Duration, Instant},
};

// The options of a profile: GFM for `gfm` and `gfm-footnotes`, CommonMark for `commonmark`, as the other engines'
// presets read, and the library's defaults for `default`. `Options::default()` reads GFM, frontmatter and more, so it
// is not the CommonMark profile.
fn base_markdown_options(profile: &str) -> base_markdown::Options {
    if profile.starts_with("gfm") {
        base_markdown::Options::gfm()
    } else if profile == "default" {
        base_markdown::Options::default()
    } else {
        base_markdown::Options::commonmark()
    }
}

// The options base-markdown converts a profile with: those of `base_markdown_options`, permitting raw HTML and every
// protocol but under `default`, and without footnotes under `gfm`, as the other engines' adapters convert.
fn harness_options(profile: &str) -> base_markdown::Options {
    let mut options = base_markdown_options(profile);
    if profile != "default" {
        options.compile.allow_dangerous_html = true;
        options.compile.allow_dangerous_protocol = true;
    }
    if profile == "gfm" {
        options.parse.footnote = false;
    }
    options
}

// A conversion, which lends its output to the sink it is given. An engine that returns a string drops it once the sink
// returns, as its caller would; a `Buffer` lends its own output, which it keeps for the next conversion.
type Renderer = Box<dyn FnMut(&str, &mut dyn FnMut(&str))>;

// A renderer of an engine that returns its output.
fn owned(render: impl Fn(&str) -> String + 'static) -> Renderer {
    Box::new(move |s, sink| sink(&render(s)))
}

fn renderer(parser: &str, profile: &str) -> Renderer {
    match parser {
        "core-stream" => {
            let options = harness_options(profile);
            owned(move |s| {
                let events = base_markdown::EventParser::new(s, &options.parse);
                let mut output = String::new();
                base_markdown::render_events(s, events, &options.compile, &mut output).unwrap();
                output
            })
        }
        "base-markdown" | "core-ast" | "core-arena" | "core-prepare" | "core-events" | "base-markdown-output" => {
            let markdown = parser == "base-markdown-output";
            let prepare = parser == "core-prepare";
            let events = parser == "core-events";
            let arena = matches!(parser,"core-arena"|"core-ast");
            let options = harness_options(profile);
            owned(move |s| {
                if prepare || events {
                    let parser = base_markdown::EventParser::new(s, &options.parse);
                    if events {
                        for event in parser {
                            black_box(event.unwrap());
                        }
                    } else {
                        black_box(parser);
                    }
                    String::new()
                } else if markdown {
                    let document = base_markdown::Document::parse(s, &options.parse).unwrap();
                    base_markdown::to_markdown(&document).unwrap()
                } else if arena {
                    let document = base_markdown::Document::parse(s, &options.parse).unwrap();
                    let mut output = String::new();
                    base_markdown::render_events(
                        s,
                        document.events(),
                        &options.compile,
                        &mut output,
                    )
                    .unwrap();
                    output
                } else {
                    base_markdown::to_html_with_options(s, &options)
                }
            })
        }
        // One `Buffer` for the process, kept across documents and iterations, as a caller converting many documents
        // keeps one: warm after its first conversion.
        "base-markdown-buffer" => {
            let options = harness_options(profile);
            let mut buffer = base_markdown::Buffer::new();
            Box::new(move |s, sink| sink(buffer.to_html(s, &options)))
        }
        "markdown-rs" => {
            let mut options = if profile.starts_with("gfm") {
                markdown::Options::gfm()
            } else {
                markdown::Options::default()
            };
            if profile != "default" {
                options.compile.allow_dangerous_html = true;
                options.compile.allow_dangerous_protocol = true;
            }
            if profile == "gfm" {
                options.parse.constructs.gfm_footnote_definition = false;
                options.parse.constructs.gfm_label_start_footnote = false;
            }
            owned(move |s| markdown::to_html_with_options(s, &options).unwrap())
        }
        "comrak" => {
            let mut options = comrak::Options::default();
            if profile != "default" {
                options.render.r#unsafe = true;
            }
            if profile.starts_with("gfm") {
                options.extension.strikethrough = true;
                options.extension.table = true;
                options.extension.autolink = true;
                options.extension.tasklist = true;
                options.extension.footnotes = profile == "gfm-footnotes";
            }
            owned(move |s| comrak::markdown_to_html(s, &options))
        }
        _ => panic!("unknown parser"),
    }
}

fn batch(f: &mut Renderer, s: &str, n: u64) -> usize {
    let mut total = 0;
    for _ in 0..n {
        f(black_box(s), &mut |output| total += black_box(output).len());
    }
    black_box(total)
}
fn main() {
    let a: Vec<String> = env::args().collect();
    if a.len() != 5 || !matches!(a[1].as_str(), "bench" | "render" | "profile") {
        eprintln!("Usage: markdown-comparison bench|render|profile PARSER PROFILE INPUT.json");
        std::process::exit(2);
    }
    let (action, parser, profile, path) = (&a[1], &a[2], &a[3], &a[4]);
    let cases: Vec<Value> = serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap();
    let mut f = renderer(parser, profile);
    if action == "profile" {
        let s = cases.last().unwrap()["markdown"].as_str().unwrap();
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(30) {
            batch(&mut f, s, 1);
        }
    } else if action == "render" {
        let mut out = Vec::new();
        for c in &cases {
            f(c["markdown"].as_str().unwrap(), &mut |output| out.push(output.to_owned()));
        }
        println!("{}", serde_json::to_string(&out).unwrap());
    } else {
        for c in cases {
            let s = c["markdown"].as_str().unwrap();
            let start = Instant::now();
            let mut warm = 0;
            while start.elapsed() < Duration::from_millis(200) {
                batch(&mut f, s, 1);
                warm += 1;
            }
            let n = ((warm as f64 / start.elapsed().as_secs_f64()) * 0.15)
                .ceil()
                .max(1.0) as u64;
            let mut times = Vec::new();
            for _ in 0..7 {
                let start = Instant::now();
                batch(&mut f, s, n);
                times.push(start.elapsed().as_secs_f64() / n as f64);
            }
            times.sort_by(f64::total_cmp);
            println!(
                "{}",
                json!({"parser":parser,"profile":profile,"document":c["name"],"bytes":s.len(),"iterations_per_sample":n,"samples_seconds":times,"median_seconds":times[3],"mib_per_second":s.len() as f64/times[3]/1048576.0})
            );
        }
    }
}
