// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! The helpers that `tests/markdown_serializer_attention_plan.rs` and the crate's tests taken from
//! it, `src/markdown/tests/markdown_serializer_attention_plan.rs`, share, which each includes, so
//! that each is written once.

#![allow(dead_code)]

use crate::support;
use crate::support::fixture::{Emphasis, Node, Paragraph, Root, Strong, Text};
use crate::support::round_trip::{round_trip, Outcome};
use base_markdown::{Document, LineWrapping, MarkdownOptions, ParseOptions};

pub(crate) fn check(source: &str, options: &ParseOptions, marker: char) -> Outcome {
    let markdown = MarkdownOptions {
        emphasis: marker,
        strong: marker,
        ..MarkdownOptions::default()
    };
    round_trip(Document::parse(source, options).unwrap(), &markdown, false)
}

/// Assert that `source` reads back as the same tree, with either marker preferred.
pub(crate) fn same_tree(source: &str) {
    for options in [ParseOptions::default(), ParseOptions::gfm()] {
        for marker in ['*', '_'] {
            match check(source, &options, marker) {
                Outcome::Pass => {}
                Outcome::Unwritable(error) => {
                    panic!(
                        "{:?} with {:?} should be writable: {}",
                        source, marker, error
                    )
                }
                Outcome::Fail(failure) => panic!(
                    "{source:?} with {marker:?} should read back the same, as {:?}: {} / {}",
                    failure.output, failure.before, failure.after
                ),
                Outcome::Rejected => unreachable!("a parsed document is not rejected"),
            }
        }
    }
}

pub(crate) fn text(value: &str) -> Node {
    Node::Text(Text {
        value: value.into(),
        position: None,
    })
}

pub(crate) fn emphasis(children: Vec<Node>) -> Node {
    Node::Emphasis(Emphasis {
        children,
        position: None,
    })
}

pub(crate) fn strong(children: Vec<Node>) -> Node {
    Node::Strong(Strong {
        children,
        position: None,
    })
}

pub(crate) fn root(children: Vec<Node>) -> Node {
    Node::Root(Root {
        children: vec![Node::Paragraph(Paragraph {
            children,
            position: None,
        })],
        position: None,
    })
}

/// Assert that `tree` reads back as itself under `options` and is written as `expected`.
pub(crate) fn writes_as(tree: &Node, options: &MarkdownOptions, expected: &str) {
    // The builder's commit normalized the tree once, so normalizing it again changes nothing, as
    // `round_trip` checks of the tree it is given.
    assert!(support::unchanged_by_normalize(&tree.document()));
    assert!(
        matches!(round_trip(tree.document(), options, true), Outcome::Pass),
        "{:?} should read back as the tree",
        expected
    );
    let document = support::normalized(tree.document());
    assert_eq!(
        support::fixture::to_markdown_with_options(&document, options).unwrap(),
        expected
    );
}

pub(crate) fn markers(
    emphasis: char,
    strong: char,
    line_wrapping: LineWrapping,
) -> MarkdownOptions {
    MarkdownOptions {
        emphasis,
        strong,
        line_wrapping,
        close_atx: true,
        ..MarkdownOptions::default()
    }
}
