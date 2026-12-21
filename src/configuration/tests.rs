// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

use super::*;
use alloc::format;

#[test]
fn parse_presets_enable_their_extensions() {
    let commonmark = ParseOptions::commonmark();
    assert!(!commonmark.autolink_literal);
    assert!(!commonmark.frontmatter);
    assert_eq!(commonmark.strikethrough, Strikethrough::Off);
    assert!(!commonmark.inline_code_info);
    assert!(!commonmark.html_block_blank_lines);
    assert!(!commonmark.html_tag_namespaces);
    assert!(!commonmark.unbound_references);
    let gfm = ParseOptions::gfm();
    assert!(gfm.autolink_literal);
    assert!(!gfm.frontmatter);
    assert_eq!(gfm.strikethrough, Strikethrough::SingleOrDouble);
    assert!(!gfm.inline_code_info);
    assert!(!gfm.html_block_blank_lines);
    assert!(!gfm.html_tag_namespaces);
    assert!(!gfm.unbound_references);
    let default = ParseOptions::default();
    assert_eq!(
        default,
        ParseOptions {
            frontmatter: true,
            strikethrough: Strikethrough::Double,
            inline_code_info: true,
            html_block_blank_lines: true,
            html_tag_namespaces: true,
            unbound_references: true,
            ..ParseOptions::gfm()
        }
    );
    assert!(format!("{commonmark:?}").contains("html_tag_namespaces: false"));
    assert!(format!("{default:?}").contains("html_block_blank_lines: true"));
}

#[test]
fn compile_presets_and_options_keep_safe_defaults() {
    let commonmark = CompileOptions::commonmark();
    assert!(!commonmark.allow_dangerous_html);
    assert!(!commonmark.tagfilter);
    assert!(!CompileOptions::default().tagfilter);
    let gfm = CompileOptions::gfm();
    assert!(!gfm.allow_dangerous_html);
    assert!(gfm.tagfilter);
    assert_eq!(Options::default().parse, ParseOptions::default());
    assert_eq!(Options::commonmark().parse, ParseOptions::commonmark());
    assert!(!Options::commonmark().compile.tagfilter);
    assert_eq!(Options::gfm().parse, ParseOptions::gfm());
}
