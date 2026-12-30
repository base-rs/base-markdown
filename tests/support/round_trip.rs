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
                document.slots().nth(index - 1).flatten().map(|node| &node.kind),
                Some(EventKind::Start(
                    base_markdown::stream::Tag::Link(target)
                        | base_markdown::stream::Tag::Image(target)
                )) if target.reference().is_some_and(|reference| {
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
                document
                    .slots()
                    .nth(index - 1)
                    .flatten()
                    .map(|node| &node.kind),
                Some(
                    EventKind::FootnoteReference { .. }
                        | EventKind::SoftBreak(_)
                        | EventKind::HardBreak
                        | EventKind::Code { .. }
                        | EventKind::Html { block: false, .. }
                )
            )
        })
}

/// Assert that `document`, which a commit gave a shape where it broke a rule of spellability that
/// looks at ancestors, as each such shape has one (contract 1.2), is written under the default
/// options and reads back as itself, and give what is written.
pub fn assert_repaired_and_written<S: AsRef<str> + Clone>(document: Document<S>) -> String {
    let written = base_markdown::to_markdown(&document).unwrap_or_else(|error| panic!("{}", error));
    match round_trip(document, &MarkdownOptions::default(), false) {
        Outcome::Pass => written,
        Outcome::Fail(failure) => panic!(
            "{:?} does not read back ({}): {} became {}",
            written, failure.kind, failure.before, failure.after
        ),
        _ => panic!("{:?} does not read back", written),
    }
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
            .slots()
            .flatten()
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

/// The HTML of `document`, without the line ending at the end of the document, which depends only on whether the source had one, and which a hand-built tree has no source for (contract 3.3).
pub fn html<S: AsRef<str>>(document: &Document<S>) -> String {
    let mut output = String::new();
    render_events(
        document.source(),
        document.events(),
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
    document: Document<S>,
    options: &MarkdownOptions,
    built: bool,
) -> Outcome {
    let document = super::session::normalized_once(document);
    let before = html(&document);
    // Normalizing is idempotent (contract 3.2).
    if !super::unchanged_by_normalize(&document) {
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
    if !base_markdown::markdown::runs_as_planned(document.root(), options).unwrap() {
        return fail("runs", output, before, String::new());
    }
    // The output reads back under the document's own options (contract 3.3).
    let reparsed = Document::parse(output.as_str(), document.parse_options()).unwrap();
    let reparsed = super::session::normalized_once(reparsed);
    let after = html(&reparsed);
    if !super::unchanged_by_normalize(&reparsed) {
        return fail("normalized", output, before, after);
    }
    if after != before {
        return fail("html", output, before, after);
    }
    // The HTML ignores the line ending at the end; the canonical trees do not, so dropping one is not a fix.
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
        Ok(_) if !base_markdown::markdown::runs_as_planned(reparsed.root(), options).unwrap() => {
            fail("runs", output, before, String::new())
        }
        Ok(again) if again == output => Outcome::Pass,
        Ok(again) => fail("unstable", output, before, again),
        Err(error) => fail("error", output, before, error.to_string()),
    }
}

/// `document` with each soft break, and each run of line endings, spaces and tabs in a text value that holds a line ending, one space, as `LineWrapping::Unwrap` writes them (3.3); a hard break keeps its line ending. A shortcut or collapsed reference whose text unwrapping makes no spelling of its label, as where an encoded line ending in it becomes a space, is full, as 3.3 has the writer write it (#504).
pub fn unwrapped<S: AsRef<str> + Clone>(document: &Document<S>) -> Document<S> {
    let line_endings = Regex::new(r"[ \t]*\n[ \t\n]*").unwrap();
    let source = document.source();
    document
        .clone()
        .edit(MarkdownOptions::default(), |mut unwrapped| {
            // A line ending in a text value is an encoded one, which a label holds as its reference, so
            // the text unwrapped no longer normalizes to the label; a soft break is a line ending there.
            // Each shortcut or collapsed reference whose text holds one is found, with what its label
            // matches as, before the text is unwrapped.
            let references: Vec<(NodeId, String)> = unwrapped
                .view()
                .root()
                .descendants()
                .filter_map(|node| {
                    let (EventKind::Start(Tag::Link(target))
                    | EventKind::Start(Tag::Image(target))) = node.kind()
                    else {
                        return None;
                    };
                    let reference = target.reference()?;
                    (reference.kind != ReferenceKind::Full
                        && node.descendants().any(|node| {
                            matches!(node.kind(),
                            EventKind::Text(value) if value.resolve(source).unwrap().contains('\n'))
                        }))
                    .then(|| {
                        (
                            node.id(),
                            label_key(reference.label.resolve(source).unwrap()),
                        )
                    })
                })
                .collect();
            let ids: Vec<NodeId> = unwrapped
                .view()
                .root()
                .descendants()
                .map(|node| node.id())
                .collect();
            for id in ids {
                let node = unwrapped.view().node(id).unwrap();
                match node.kind() {
                    EventKind::SoftBreak(_) => {
                        let parent = node.parent().unwrap().id();
                        let space = unwrapped
                            .append_child(parent, EventKind::Text(Text::Literal(" ")))
                            .unwrap();
                        unwrapped.attach(parent, space, Some(id)).unwrap();
                        unwrapped.detach(id).unwrap();
                    }
                    EventKind::Text(value) => {
                        let value = value.resolve(source).unwrap();
                        if value.contains('\n') {
                            let value = line_endings.replace_all(value, " ").into_owned();
                            unwrapped.set_text(id, value).unwrap();
                        }
                    }
                    _ => {}
                }
            }
            // Its text is its children's, which an unbound one's `text_content` would give inside
            // the brackets it renders with.
            let resolution = unwrapped.resolution();
            let full: Vec<NodeId> = references
                .into_iter()
                .filter(|(id, label)| {
                    let reference = resolution.node(*id).unwrap().node();
                    let text: String = reference
                        .children()
                        .map(|child| resolution.node(child.id()).unwrap().text_content())
                        .collect();
                    label_key(&text) != *label
                })
                .map(|(id, _)| id)
                .collect();
            for id in full {
                let owned = |value: &Text<'_>| {
                    Text::Value(value.resolve(source).unwrap().to_owned().into())
                };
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
                let kind = match unwrapped.view().node(id).unwrap().kind() {
                    EventKind::Start(Tag::Link(link)) => EventKind::Start(Tag::Link(target(link))),
                    EventKind::Start(Tag::Image(image)) => {
                        EventKind::Start(Tag::Image(target(image)))
                    }
                    _ => unreachable!("a link or image"),
                };
                unwrapped.set_kind(id, kind).unwrap();
            }
            super::session::commit_normalizing_once(unwrapped)
        })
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
