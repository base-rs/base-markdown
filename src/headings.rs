// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

use crate::{stream::EventKind, Committed, NodeRef};
use alloc::{collections::BTreeMap, string::String};

/// Borrow semantic text with the same inline rules for heading IDs and AST text.
pub(crate) fn semantic_text<'a, const HEADING: bool>(
    kind: &'a EventKind<'_>,
    source: &'a str,
) -> Option<&'a str> {
    let value = match kind {
        EventKind::Text(value)
        | EventKind::SoftBreak(value)
        | EventKind::Code { value, .. }
        | EventKind::Html { value, .. } => value,
        EventKind::CodeBlock { value, .. } if !HEADING => value,
        EventKind::HardBreak => return Some("\n"),
        _ => return None,
    };
    Some(
        value
            .resolve(source)
            .expect("semantic text values are validated"),
    )
}

/// Append the semantic text of `kind` to `text`, inside a link where `link`, where a footnote call
/// is the text that the renderer writes for it, as for one that nothing binds, which the events
/// give as that text: a link cannot hold the link a call renders (contract 5.4).
pub(crate) fn append_text<const HEADING: bool>(
    kind: &EventKind<'_>,
    source: &str,
    link: bool,
    text: &mut String,
) {
    if let Some(value) = semantic_text::<HEADING>(kind, source) {
        text.push_str(value);
    } else if let (EventKind::FootnoteReference { identifier, label }, true) = (kind, link) {
        let label = label.as_ref().unwrap_or(identifier);
        text.push_str(&crate::bindings::unbound_footnote_text(
            label
                .resolve(source)
                .expect("semantic text values are validated"),
        ));
    }
}

/// Heading levels to include when building a table of contents.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HeadingOptions {
    /// Shallowest included level.
    pub minimum_level: u8,
    /// Deepest included level.
    pub maximum_level: u8,
}
impl Default for HeadingOptions {
    fn default() -> Self {
        Self {
            minimum_level: 1,
            maximum_level: 6,
        }
    }
}
/// A heading's node, plain text and unique HTML anchor, which
/// [`Resolution::headings`](crate::Resolution::headings) gives: a committed document's node, or a
/// session's from a [`ViewResolution`](crate::ViewResolution).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HeadingEntry<'a, B = Committed, S = String> {
    /// Heading node.
    pub node: NodeRef<'a, B, S>,
    /// Heading level.
    pub level: u8,
    /// Semantic plain text.
    pub text: String,
    /// Anchor shared with the HTML writer's heading IDs.
    pub anchor: String,
}

#[derive(Default)]
pub(crate) struct AnchorGenerator {
    next_suffix: BTreeMap<String, usize>,
}

impl AnchorGenerator {
    // SECURITY: The loop tries numbered anchors in turn until one is free, so headings `a-2` to
    // `a-n` before many headings `a` make it skip each taken one. That is not quadratic: the next
    // suffix of each base only rises, and a taken anchor is a numbered anchor of one base at most,
    // so it is skipped once.
    pub(crate) fn anchor_for(&mut self, text: &str) -> String {
        let base = slug(text);
        let Some(mut suffix) = self.next_suffix.get(&base).copied() else {
            self.next_suffix.insert(base.clone(), 2);
            return base;
        };

        let anchor = loop {
            let candidate = alloc::format!("{base}-{suffix}");
            suffix += 1;
            if !self.next_suffix.contains_key(&candidate) {
                break candidate;
            }
        };

        self.next_suffix.insert(base, suffix);
        self.next_suffix.insert(anchor.clone(), 2);
        anchor
    }
}

fn slug(text: &str) -> String {
    let mut result = String::new();
    let mut previous_was_whitespace = false;
    let lowercase = text.to_lowercase();

    for character in lowercase.chars() {
        if character.is_whitespace() {
            if !previous_was_whitespace {
                result.push('-');
            }
            previous_was_whitespace = true;
        } else {
            result.push(character);
            previous_was_whitespace = false;
        }
    }

    result
}
