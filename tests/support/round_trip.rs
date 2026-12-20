// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! The round trip that the fuzz and the contract tests check: normalize, serialize, parse, normalize, compare.

use super::fixture::canonical;
use base_markdown::stream::{EventKind, Reference, Resolved, Tag, Target, Text};
use base_markdown::{
    render_events, to_markdown_with_options, CompileOptions, Document, LineWrapping,
    MarkdownOptions, NodeId, ReferenceKind,
};
use regex::Regex;

pub struct Failure {
    pub kind: &'static str,
    pub output: String,
    pub before: String,
    pub after: String,
}

pub enum Outcome {
    Pass,
    Rejected,
    /// A parsed document that the writer returns `unwritable-node` for, as some shape in it has no
    /// spelling that reads back under its options (contract 3.3).
    Unwritable(base_markdown::message::Message),
    Fail(Failure),
}

/// Whether `error` is the writer refusing a shortcut or collapsed reference whose text has no
/// spelling that normalizes as its label, which only an edit of its text or label gives: `[]` is
/// no link, and `[b]` binds as `b` (#211). The reason names the node as `NodeId(n)`, which counts
/// from 1.
pub fn refuses_reference_text<S: AsRef<str>>(
    document: &Document<S>,
    error: &base_markdown::message::Message,
) -> bool {
    let index = error
        .reason
        .strip_prefix("NodeId(")
        .and_then(|rest| rest.split(')').next())
        .and_then(|number| number.parse::<usize>().ok());
    error.rule_id == "unwritable-node"
        && index.is_some_and(|index| {
            matches!(
                &document.nodes()[index - 1].kind,
                EventKind::Start(
                    base_markdown::stream::Tag::Link(target)
                        | base_markdown::stream::Tag::Image(target)
                ) if target.reference().is_some_and(|reference| {
                    reference.kind != base_markdown::ReferenceKind::Full
                })
            )
        })
}

/// Whether `error` is the writer refusing a node that breaks a rule of spellability that looks at
/// ancestors (contract 1.2), which only an edit or a built tree gives: a footnote call in a link,
/// a break in a table cell or a heading of level 3 to 6, or inline code or HTML that a cell
/// cannot hold. The reason names the node as `NodeId(n)`, which counts from 1.
pub fn refuses_ancestor_rule<S: AsRef<str>>(
    document: &Document<S>,
    error: &base_markdown::message::Message,
) -> bool {
    let index = error
        .reason
        .strip_prefix("NodeId(")
        .and_then(|rest| rest.split(')').next())
        .and_then(|number| number.parse::<usize>().ok());
    error.rule_id == "unwritable-node"
        && index.is_some_and(|index| {
            matches!(
                &document.nodes()[index - 1].kind,
                EventKind::FootnoteReference { .. }
                    | EventKind::SoftBreak(_)
                    | EventKind::HardBreak
                    | EventKind::Code { .. }
                    | EventKind::Html { block: false, .. }
            )
        })
}

/// Assert that `document`, which breaks a rule of spellability that looks at ancestors, is
/// refused by the writer for it and renders, with no link in a link, and give its HTML.
pub fn assert_refused_and_rendered<S: AsRef<str>>(document: &Document<S>) -> String {
    let error = base_markdown::to_markdown(document).unwrap_err();
    assert!(
        refuses_ancestor_rule(document, &error),
        "{}: {:?}",
        error,
        document
            .nodes()
            .iter()
            .map(|node| &node.kind)
            .collect::<Vec<_>>()
    );
    let mut html = String::new();
    document
        .render_html(&CompileOptions::default(), &mut html)
        .unwrap();
    let mut depth = 0usize;
    for (at, _) in html.match_indices('<') {
        if html[at..].starts_with("<a ") {
            depth += 1;
            assert!(depth == 1, "a link in a link: {:?}", html);
        } else if html[at..].starts_with("</a>") {
            depth -= 1;
        }
    }
    html
}

/// The HTML of `document`, without what depends only on where line endings were in the source: the line ending at the end of the document, which a hand-built tree has no source for, and the soft break directly after a hard break, which is the line ending the parser keeps as part of the break (contract 3.3). A hand-built tree may have that soft break or not, and both are written as one break, so it is left out of either rendering, as `canonical` leaves it out of the tree. A text that starts with a line ending after a hard break is no soft break and stays. The events give a hard break's next sibling right after it, so a soft break after a link, image or attention whose text ends in a hard break, after that node's end event, is no such line ending and stays, as the writer writes it (#495).
pub fn html<S: AsRef<str>>(document: &Document<S>) -> String {
    let mut after_hard_break = false;
    let events = document.events().filter(|event| {
        let Ok(event) = event else { return true };
        match event.kind {
            EventKind::Separator { .. } => true,
            EventKind::SoftBreak(_) if after_hard_break => {
                after_hard_break = false;
                false
            }
            _ => {
                after_hard_break = matches!(event.kind, EventKind::HardBreak);
                true
            }
        }
    });
    let mut output = String::new();
    render_events(
        document.source(),
        events,
        &CompileOptions::default(),
        &mut output,
    )
    .unwrap();
    output.trim_end().into()
}

pub fn fail(kind: &'static str, output: String, before: String, after: String) -> Outcome {
    Outcome::Fail(Failure {
        kind,
        output,
        before,
        after,
    })
}

/// Normalize, serialize, parse under the document's own options and normalize `document`, and compare. A hand-built tree, which a serializer error rejects rather than fails, is `built`.
pub fn round_trip<S: AsRef<str> + Clone>(
    mut document: Document<S>,
    options: &MarkdownOptions,
    built: bool,
) -> Outcome {
    document.normalize();
    let before = html(&document);
    if !document.is_normalized() {
        return fail("normalized", String::new(), before, String::new());
    }
    // Unwrapped, the output reads back as the tree with its line endings as spaces.
    let expected = (options.line_wrapping == LineWrapping::Unwrap).then(|| unwrapped(&document));
    let (before, canonical_before) = match &expected {
        Some(expected) => (html(expected), canonical(expected)),
        None => (before, canonical(&document)),
    };
    let output = match to_markdown_with_options(&document, options) {
        Ok(output) => output,
        Err(_) if built => return Outcome::Rejected,
        Err(error) if error.rule_id == "unwritable-node" => return Outcome::Unwritable(error),
        Err(error) => return fail("error", error.to_string(), before, String::new()),
    };
    // The runs of attention of a normalized tree are written as their plans chose them (#512).
    if !base_markdown::markdown::runs_as_planned(&document, document.root(), options).unwrap() {
        return fail("runs", output, before, String::new());
    }
    // The output reads back under the document's own options (contract 3.3).
    let mut reparsed = Document::parse(output.as_str(), document.parse_options()).unwrap();
    reparsed.normalize();
    let after = html(&reparsed);
    if !reparsed.is_normalized() {
        return fail("normalized", output, before, after);
    }
    if after != before {
        return fail("html", output, before, after);
    }
    // The HTML ignores line endings after hard breaks and at the end; the canonical trees do not, so dropping one is not a fix.
    let canonical_after = canonical(&reparsed);
    if canonical_after != canonical_before {
        return fail(
            "tree",
            output,
            canonical_before.join("\n"),
            canonical_after.join("\n"),
        );
    }
    match to_markdown_with_options(&reparsed, options) {
        Ok(_)
            if !base_markdown::markdown::runs_as_planned(&reparsed, reparsed.root(), options)
                .unwrap() =>
        {
            fail("runs", output, before, String::new())
        }
        Ok(again) if again == output => Outcome::Pass,
        Ok(again) => fail("unstable", output, before, again),
        Err(error) => fail("error", output, before, error.to_string()),
    }
}

/// `document` with each soft break but the line ending of a hard break, and each run of line endings, spaces and tabs in a text value that holds a line ending, one space, as `LineWrapping::Unwrap` writes them (3.3). A hard break's line ending is the soft break that is its next sibling, as `html` and `canonical` read it from the events: one after a link, image or attention whose text ends in a hard break is not, and is written as a space (#495). A shortcut or collapsed reference whose text unwrapping makes no spelling of its label, as where an encoded line ending in it becomes a space, is full, as 3.3 has the writer write it (#504).
pub fn unwrapped<S: AsRef<str> + Clone>(document: &Document<S>) -> Document<S> {
    let line_endings = Regex::new(r"[ \t]*\n[ \t\n]*").unwrap();
    let mut unwrapped = document.clone();
    // The next sibling of the last hard break.
    let mut break_line_ending = None;
    for id in document.descendants(document.root()) {
        let node = document.node(id).unwrap();
        if matches!(node.kind, EventKind::HardBreak) {
            break_line_ending = node.next_sibling();
        }
        match &node.kind {
            // The line ending of a hard break is part of it.
            EventKind::SoftBreak(_) if break_line_ending == Some(id) => {}
            EventKind::SoftBreak(_) => {
                let parent = document.node(id).unwrap().parent().unwrap();
                let space = unwrapped
                    .append_child(parent, EventKind::Text(Text::Literal(" ")))
                    .unwrap();
                unwrapped.attach(parent, space, Some(id)).unwrap();
                unwrapped.detach(id).unwrap();
            }
            EventKind::Text(value) => {
                let value = value.resolve(document.source()).unwrap();
                if value.contains('\n') {
                    let value = line_endings.replace_all(value, " ").into_owned();
                    unwrapped.set_text(id, value).unwrap();
                }
            }
            _ => {}
        }
    }
    // A line ending in a text value is an encoded one, which a label holds as its reference, so
    // the text unwrapped no longer normalizes to the label; a soft break is a line ending there.
    let source = document.source();
    let full: Vec<NodeId> = document
        .descendants(document.root())
        .filter(|&id| {
            let (EventKind::Start(Tag::Link(target)) | EventKind::Start(Tag::Image(target))) =
                &document.node(id).unwrap().kind
            else {
                return false;
            };
            target.reference().is_some_and(|reference| {
                reference.kind != ReferenceKind::Full
                    && document.descendants(id).any(|node| {
                        matches!(&document.node(node).unwrap().kind,
                            EventKind::Text(value) if value.resolve(source).unwrap().contains('\n'))
                    })
                    && label_key(&unwrapped.resolve().text_content(id))
                        != label_key(reference.label.resolve(source).unwrap())
            })
        })
        .collect();
    for id in full {
        let owned =
            |value: &Text<'_>| Text::Value(value.resolve(source).unwrap().to_owned().into());
        let full = |reference: &Reference<'_>| Reference {
            kind: ReferenceKind::Full,
            label: owned(&reference.label),
        };
        let target = |target: &Target<'_>| match target {
            Target::Reference(reference) => Target::Reference(Box::new(full(reference))),
            Target::Resolved(resolved) => Target::Resolved(Box::new(Resolved {
                reference: full(&resolved.reference),
                destination: owned(&resolved.destination),
                title: resolved.title.as_ref().map(owned),
            })),
            Target::Resource { .. } => unreachable!("a reference"),
        };
        let kind = match &document.node(id).unwrap().kind {
            EventKind::Start(Tag::Link(link)) => EventKind::Start(Tag::Link(target(link))),
            EventKind::Start(Tag::Image(image)) => EventKind::Start(Tag::Image(target(image))),
            _ => unreachable!("a link or image"),
        };
        unwrapped.set_kind(id, kind).unwrap();
    }
    unwrapped.normalize();
    unwrapped
}

/// What a label matches as: its whitespace collapsed and its case folded, as `fixture`'s
/// `canonical` compares labels.
fn label_key(label: &str) -> String {
    label
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_uppercase()
}
