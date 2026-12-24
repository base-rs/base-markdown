// Released under the MIT License.
// Copyright, 2023, by Christian Murphy.
// Copyright, 2026, by Samuel Williams.

// Run with `cargo hfuzz run markdown_honggfuzz` from `fuzz/` (see `readme.md`), which builds with
// the debug assertions that check each parsed document's spans and values against its source, as
// release builds trust them as the parser's output. Parsing any string succeeds, so an error from
// it is a crash.

use honggfuzz::fuzz;

fn main() {
    loop {
        fuzz!(|data: &[u8]| {
            if let Ok(s) = std::str::from_utf8(data) {
                let _ = base_markdown::to_html(s);
                let _ = base_markdown::to_html_with_options(s, &base_markdown::Options::gfm());
                let _ =
                    base_markdown::to_html_with_options(s, &base_markdown::Options::commonmark());
                base_markdown::Document::parse(s, &base_markdown::ParseOptions::default())
                    .expect("parsing any string succeeds, so an error is invalid parser output");
                base_markdown::Document::parse(s, &base_markdown::ParseOptions::gfm())
                    .expect("parsing any string succeeds, so an error is invalid parser output");
                base_markdown::Document::parse(s, &base_markdown::ParseOptions::commonmark())
                    .expect("parsing any string succeeds, so an error is invalid parser output");
            }
        });
    }
}
