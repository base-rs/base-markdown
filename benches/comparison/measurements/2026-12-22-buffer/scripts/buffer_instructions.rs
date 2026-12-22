// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! usage: buffer_instructions html|buffer PRESET FILE: one conversion of FILE in `stage_*`, for callgrind's
//! --toggle-collect, after a conversion of the same file outside it, so that the buffer is warm.
use base_markdown::{Buffer, Options};
use std::hint::black_box;
#[inline(never)]
fn stage_html(source: &str, options: &Options) -> String {
    base_markdown::to_html_with_options(source, options)
}
#[inline(never)]
fn stage_buffer(buffer: &mut Buffer, source: &str, options: &Options) -> usize {
    buffer.to_html(source, options).len()
}
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let source = std::fs::read_to_string(&a[3]).unwrap();
    let mut options = match a[2].as_str() { "gfm" => Options::gfm(), "default" => Options::default(), _ => Options::commonmark() };
    options.compile.allow_dangerous_html = true;
    options.compile.allow_dangerous_protocol = true;
    if a[2] == "gfm" { options.parse.footnote = false; }
    let mut buffer = Buffer::new();
    black_box(buffer.to_html(&source, &options).len());
    black_box(base_markdown::to_html_with_options(&source, &options).len());
    if a[1] == "html" { black_box(stage_html(&source, &options)); } else { black_box(stage_buffer(&mut buffer, &source, &options)); }
}
