// Released under the MIT License.
// Copyright, 2026-2027, by Samuel Williams.

//! The serializer recurses once per nesting level, so it fails on content nested more than 128
//! levels below the serialized node, counting every block and inline node, rather than overflow
//! the stack. 128 levels fit in a test thread's 2 MiB stack in a debug build, so these run on test
//! threads.

#[path = "helpers/markdown_serializer_nesting.rs"]
mod helpers;
mod support;
use helpers::{assert_too_deep, LIMIT};

use support::unchanged_by_normalize;

use base_markdown::{normalize_markdown, Document, ParseOptions};
use support::fixture::to_markdown;

#[test]
fn siblings_do_not_add_up() {
    // Each reference link, and each row in a body, closes its level again.
    for reference in ["[a][x]", "[x][]", "[x]"] {
        let source = format!("{}\n\n[x]: u\n", [reference; 200].join(" "));
        assert_eq!(
            normalize_markdown(&source).unwrap(),
            source,
            "{}",
            reference
        );
    }
    let source = format!("| a |\n| --- |\n{}", "| b |\n".repeat(200));
    assert_eq!(normalize_markdown(&source).unwrap(), source);
}

#[test]
fn deeply_nested_parsed_documents_are_an_error() {
    let marker = |level: usize| if level.is_multiple_of(2) { "*" } else { "_" };
    let mut attention: String = (0..16_000)
        .map(|level| format!("{}a ", marker(level)))
        .collect();
    attention.extend(
        (0..16_000)
            .rev()
            .map(|level| format!("z{} ", marker(level))),
    );
    // Emphasis in emphasis is unwrapped, so emphasis 16,000 deep is written as one.
    let document =
        support::normalized(Document::parse(attention.as_str(), &ParseOptions::default()).unwrap());
    assert!(to_markdown(&document).unwrap().starts_with("*a a a "));
    // Images in images, which stay, 8,000 deep.
    let images = format!("{}{}\n", "![a ".repeat(8_000), "](u)".repeat(8_000));
    let sources = [
        // 16 KB of block quote markers.
        format!("{} a\n", ">".repeat(16_000)),
        // Lists nested 8,000 deep.
        format!("{}a\n", "- ".repeat(8_000)),
        format!("{}a\n", "> 1. ".repeat(4_000)),
        // A line ending in text makes the heading setext, which stops at the limit as an ATX one
        // does.
        format!("a\n{images}===\n"),
        images,
    ];
    for source in &sources {
        // Parsing, normalizing and dropping the document do not recurse, and serializing stops at
        // the limit, so all of it fits in a test thread's stack.
        let document = support::normalized(
            Document::parse(source.as_str(), &ParseOptions::default()).unwrap(),
        );
        assert!(unchanged_by_normalize(&document));
        assert_too_deep(to_markdown(&document), &source[..10]);
        assert_too_deep(normalize_markdown(source), &source[..10]);
    }
    // Quotes, a paragraph and text: the text is two levels below the last quote.
    let source = format!("{} a\n", ">".repeat(LIMIT - 2));
    assert_eq!(
        normalize_markdown(&source).unwrap(),
        format!("{}a\n", "> ".repeat(LIMIT - 2))
    );
    let source = format!("{} a\n", ">".repeat(LIMIT - 1));
    assert_too_deep(normalize_markdown(&source), "quotes");
}
