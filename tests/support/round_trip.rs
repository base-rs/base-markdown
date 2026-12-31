// Released under the MIT License.
// Copyright, 2026-2027, by Samuel Williams.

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
    let output = match to_markdown_with_options(&document, options) {
        Ok(output) => output,
        Err(_) if built => return Outcome::Rejected,
        Err(error) if error.rule_id == "unwritable-node" => return Outcome::Unwritable(error),
        Err(error) => return fail("error", error.to_string(), before, String::new()),
    };
    // Unwrapped, the output reads back as the tree with its line endings as spaces.
    let expected = (options.line_wrapping == LineWrapping::Unwrap)
        .then(|| unwrapped_as(&document, Some(&output)));
    let (before, canonical_before) = match &expected {
        Some(expected) => (html(expected), canonical(expected)),
        None => (before, canonical(&document)),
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

/// `document` normalized, with each run of line endings, spaces and tabs in a text value that holds a line ending one space where content is before and after it in its block, as `LineWrapping::Unwrap` writes them (3.3); one at an edge of the block, with only the starts of inline containers before it or only their ends after it, is kept, as are the line endings of hard breaks. A shortcut or collapsed reference whose text unwrapping makes no spelling of its label, as where an encoded line ending in it becomes a space, is full where a definition binds it, as 3.3 has the writer write it (#504), and otherwise keeps its text as it is, as 3.3 has the writer write it as without unwrapping, but in a table cell or ATX heading where its label holds a line ending, where it is full. Without `written`, every heading counts as ATX there.
pub fn unwrapped<S: AsRef<str> + Clone>(document: &Document<S>) -> Document<S> {
    unwrapped_as(document, None)
}

/// [`unwrapped`], with which headings of level 1 or 2 are setext taken from `written`, the
/// output. The tree does not say, as the writer chooses (decision A), and a reference in one that
/// no definition binds keeps its text in a setext heading, as in a paragraph, where it is full in
/// an ATX heading. Taken from the output, the form lets no misread pass: a heading read back
/// setext or ATX is the same tree, and where the reference is written otherwise than its heading's
/// form has it, it reads back otherwise than expected. The headings are matched in document order;
/// where the output has another number of them, which reads back as another tree anyway, each
/// counts as ATX.
pub fn unwrapped_as<S: AsRef<str> + Clone>(
    document: &Document<S>,
    written: Option<&str>,
) -> Document<S> {
    let line_endings = Regex::new(r"[ \t]*\n[ \t\n]*").unwrap();
    let document = super::session::normalized_once(document.clone());
    let source = document.source();
    let resolution = document.resolve();
    fn heading<B, S: AsRef<str>>(node: base_markdown::NodeRef<'_, B, S>) -> bool {
        matches!(node.kind(), EventKind::Start(Tag::Heading(1 | 2)))
    }
    // Whether each heading of level 1 or 2 of the output is setext: its last line an underline.
    let setext: Vec<bool> = written
        .map(|written| {
            let read = Document::parse(written, document.parse_options()).unwrap();
            let read = read.root();
            read.descendants()
                .filter(|&node| heading(node))
                .map(|node| {
                    let text = &written[node.span()];
                    let last = text.trim_end().rsplit('\n').next().unwrap_or("");
                    let line = last.trim_start_matches([' ', '\t', '>']);
                    text.trim_end().contains('\n')
                        && !line.is_empty()
                        && (line.bytes().all(|byte| byte == b'=')
                            || line.bytes().all(|byte| byte == b'-'))
                })
                .collect()
        })
        .unwrap_or_default();
    document
        .clone()
        .edit(MarkdownOptions::default(), |mut unwrapped| {
            // A run of line endings, spaces and tabs that the label spells in part with character
            // references, `&#x20;` or `&#xA;`, which unwrapping writes as one space, so the text
            // unwrapped no longer matches the label, where a run of literal ones does. Each
            // shortcut or collapsed reference whose text unwrapping changes is found where its
            // label so unwrapped matches as another, or where its label so unwrapped, alone in
            // brackets, with the line after each hard break indented, is no one paragraph, as
            // where `1.` starts a line that a kept line ending gives, before the text is
            // unwrapped. Wrong, and so flagged, never passed, as text kept so reads back as it
            // is exactly: one whose label spells whitespace with a named reference, such as
            // `&NewLine;` or `&Tab;`, which `unwrapped_label` takes as other characters; one whose
            // kept run of line endings follows a hard break, as `\\⏎[#  ⏎&#x20;⏎] y`, which this
            // finds no spelling for, where the writer finds one; one whose spelling as unwrapped
            // this finds, where the writer finds none and keeps its text, as
            // `1. [⏎!`&#x0A;``] y`; and one whose label holds a line ending at an edge where its
            // text holds none, as only an edit gives, which this judges on the label with the
            // text's edge, so finds no spelling for, where the writer writes the text unwrapped:
            // an image of text `1.⏎` and label `⏎1.⏎`, where `[⏎1. ]` alone is no one paragraph,
            // written `![1. ]`.
            let headings: Vec<_> = unwrapped
                .view()
                .root()
                .descendants()
                .filter(|&node| heading(node))
                .map(|node| node.id())
                .collect();
            let setext = |id| {
                setext.len() == headings.len()
                    && headings
                        .iter()
                        .position(|heading| *heading == id)
                        .is_some_and(|at| setext[at])
            };
            let values = unwrapped_values(unwrapped.view().root(), source, &line_endings);
            let mut keep = Vec::new();
            // The references written full in an ATX heading, whose label the writer writes on
            // one line, each line ending a space, which it normalizes as: kept as it is, it would
            // make the heading setext as normalizing judges it, and the list around it loose
            // after a block that setext would continue (#168).
            let mut atx = Vec::new();
            let full: Vec<NodeId> = unwrapped
                .view()
                .root()
                .descendants()
                .filter(|node| {
                    let (EventKind::Start(Tag::Link(target))
                    | EventKind::Start(Tag::Image(target))) = node.kind()
                    else {
                        return false;
                    };
                    let Some(reference) = target.reference() else {
                        return false;
                    };
                    if reference.kind == ReferenceKind::Full
                        || !node
                            .descendants()
                            .any(|node| values.iter().any(|(id, _)| *id == node.id()))
                    {
                        return false;
                    }
                    // Whether a line ending at either edge of the text is kept, as at the edge of
                    // its block.
                    let texts: Vec<_> = node
                        .descendants()
                        .filter_map(|node| match node.kind() {
                            EventKind::Text(value) => {
                                let value = value.resolve(source).unwrap();
                                let written = values
                                    .iter()
                                    .find(|(id, _)| *id == node.id())
                                    .map_or(value, |(_, written)| written.as_str());
                                Some((value, written))
                            }
                            _ => None,
                        })
                        .collect();
                    let kept = |(value, written): (&str, &str), start: bool| {
                        let edge = |value: &str| {
                            if start {
                                let trimmed = value.trim_start_matches([' ', '\t', '\n']);
                                value[..value.len() - trimmed.len()].to_owned()
                            } else {
                                let trimmed = value.trim_end_matches([' ', '\t', '\n']);
                                value[trimmed.len()..].to_owned()
                            }
                        };
                        edge(written) == edge(value)
                    };
                    let label = reference.label.resolve(source).unwrap();
                    let start = texts.first().is_none_or(|text| kept(*text, true));
                    let end = texts.last().is_none_or(|text| kept(*text, false));
                    let label_unwrapped = unwrapped_label(label, start, end);
                    let unbound = resolution.definition(label).is_none();
                    let no_spelling = label_key(&label_unwrapped) != label_key(label) || {
                        // The line after each hard break indented, as the writer tries it.
                        let indented = Regex::new(r"( {2,}|\\)\n")
                            .unwrap()
                            .replace_all(&label_unwrapped, "${1}\n    ");
                        let alone = Document::parse(
                            format!("[{indented}]"),
                            &base_markdown::ParseOptions::commonmark(),
                        )
                        .unwrap();
                        let mut blocks = alone.root().children();
                        !matches!(
                            (blocks.next().map(|block| block.kind()), blocks.next()),
                            (Some(EventKind::Start(Tag::Paragraph)), None)
                        )
                    };
                    let in_atx =
                        core::iter::successors(node.parent(), |node| node.parent()).any(|node| {
                            match node.kind() {
                                EventKind::Start(Tag::Heading(1 | 2)) => !setext(node.id()),
                                EventKind::Start(Tag::Heading(_)) => true,
                                _ => false,
                            }
                        });
                    let one_line = label.contains('\n')
                        && (in_atx
                            || core::iter::successors(node.parent(), |node| node.parent()).any(
                                |node| matches!(node.kind(), EventKind::Start(Tag::TableCell)),
                            ));
                    if in_atx && label.contains('\n') {
                        atx.push(node.id());
                    }
                    if no_spelling && unbound && !one_line {
                        keep.extend(node.descendants().map(|node| node.id()));
                        return false;
                    }
                    no_spelling
                })
                .map(|node| node.id())
                .collect();
            for (id, value) in values {
                if !keep.contains(&id) {
                    unwrapped.set_text(id, value).unwrap();
                }
            }
            for id in full {
                let owned = |value: &Text<'_>| {
                    Text::Value(value.resolve(source).unwrap().to_owned().into())
                };
                let one_line = atx.contains(&id);
                let full = |reference: &Reference<'_>| Reference {
                    kind: ReferenceKind::Full,
                    label: if one_line {
                        Text::Value(
                            reference
                                .label
                                .resolve(source)
                                .unwrap()
                                .replace('\n', " ")
                                .into(),
                        )
                    } else {
                        owned(&reference.label)
                    },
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

/// Each text of `document` that holds a line ending, with its runs of line endings, spaces and tabs (`line_endings`) between content in its block one space (`unwrapped`).
fn unwrapped_values<'id, S: AsRef<str>>(
    root: base_markdown::NodeRef<'_, base_markdown::Session<'id>, S>,
    source: &str,
    line_endings: &Regex,
) -> Vec<(NodeId<'id>, String)> {
    /// What a block holds, in document order: the starts and ends of inline containers, text by
    /// whether it is content, which whitespace alone is not, and other content.
    enum Event<'id> {
        Start,
        End,
        Text(NodeId<'id>, bool),
        Content,
    }
    fn events<'id, S: AsRef<str>>(
        node: base_markdown::NodeRef<'_, base_markdown::Session<'id>, S>,
        source: &str,
        out: &mut Vec<Event<'id>>,
    ) {
        for child in node.children() {
            match child.kind() {
                EventKind::Start(_) => {
                    out.push(Event::Start);
                    events(child, source, out);
                    out.push(Event::End);
                }
                EventKind::Text(value) => out.push(Event::Text(
                    child.id(),
                    !value
                        .resolve(source)
                        .unwrap()
                        .chars()
                        .all(|character| matches!(character, ' ' | '\t' | '\n')),
                )),
                EventKind::Html {
                    value,
                    block: false,
                } if value.resolve(source).unwrap().is_empty() => {}
                _ => out.push(Event::Content),
            }
        }
    }
    let mut values = Vec::new();
    for node in root.descendants() {
        let EventKind::Text(value) = node.kind() else {
            continue;
        };
        let value = value.resolve(source).unwrap();
        if !value.contains('\n') {
            continue;
        }
        let mut block = node.parent().unwrap();
        while matches!(
            block.kind(),
            EventKind::Start(
                Tag::Emphasis | Tag::Strong | Tag::Delete | Tag::Link(_) | Tag::Image(_)
            )
        ) {
            block = block.parent().unwrap();
        }
        let mut list = Vec::new();
        events(block, source, &mut list);
        let at = list
            .iter()
            .position(|event| matches!(event, Event::Text(id, _) if *id == node.id()))
            .unwrap();
        let before = list[..at]
            .iter()
            .any(|event| matches!(event, Event::End | Event::Content | Event::Text(_, true)));
        let after = list[at + 1..]
            .iter()
            .any(|event| matches!(event, Event::Start | Event::Content | Event::Text(_, true)));
        let written = line_endings.replace_all(value, |captures: &regex::Captures<'_>| {
            let run = captures.get(0).unwrap();
            if (run.start() > 0 || before) && (run.end() < value.len() || after) {
                String::from(" ")
            } else {
                String::from(run.as_str())
            }
        });
        if written != value {
            values.push((node.id(), written.into_owned()));
        }
    }
    values
}

/// `label` with each run of line endings, spaces and tabs, literal or character references, that
/// holds a line ending one space, as unwrapping writes the text it spells, but for one that starts
/// it where `start` keeps that, or ends it where `end` does. A backslash or two spaces before a
/// line ending make a hard break, whose line ending is kept, and code spans are passed over.
fn unwrapped_label(label: &str, start: bool, end: bool) -> String {
    let encoded = Regex::new(r"^(?i)&#(x0*(20|9|a)|0*(32|9|10));").unwrap();
    // Each piece of the label, by whether it is whitespace and whether it is a line ending.
    let mut pieces: Vec<(&str, bool, bool)> = Vec::new();
    let mut at = 0;
    while at < label.len() {
        let rest = &label[at..];
        let length = if let Some(found) = encoded.captures(rest) {
            let whole = found.get(0).unwrap();
            let line = found
                .get(2)
                .is_some_and(|hex| hex.as_str().eq_ignore_ascii_case("a"))
                || found.get(3).is_some_and(|decimal| decimal.as_str() == "10");
            pieces.push((whole.as_str(), true, line));
            whole.end()
        } else if rest.starts_with("\\\n") {
            pieces.push((&rest[..2], false, false));
            2
        } else if rest.starts_with('\\') && rest.len() > 1 {
            let length = 1 + rest[1..].chars().next().unwrap().len_utf8();
            pieces.push((&rest[..length], false, false));
            length
        } else if rest.starts_with('`') {
            let ticks = rest.len() - rest.trim_start_matches('`').len();
            let fence = &rest[..ticks];
            let close = rest[ticks..]
                .match_indices(fence)
                .find(|(index, _)| !rest[ticks + index + ticks..].starts_with('`'))
                .map(|(index, _)| ticks + index + ticks);
            let length = close.unwrap_or(ticks);
            pieces.push((&rest[..length], false, false));
            length
        } else if rest.starts_with("  ") && rest.trim_start_matches(' ').starts_with('\n') {
            let length = rest.len() - rest.trim_start_matches(' ').len() + 1;
            pieces.push((&rest[..length], false, false));
            length
        } else {
            let character = rest.chars().next().unwrap();
            let length = character.len_utf8();
            pieces.push((
                &rest[..length],
                matches!(character, ' ' | '\t' | '\n'),
                character == '\n',
            ));
            length
        };
        at += length;
    }
    let mut written = String::new();
    let mut index = 0;
    while index < pieces.len() {
        if !pieces[index].1 {
            written.push_str(pieces[index].0);
            index += 1;
            continue;
        }
        let first = index;
        while index < pieces.len() && pieces[index].1 {
            index += 1;
        }
        let run = &pieces[first..index];
        let kept = (first == 0 && start) || (index == pieces.len() && end);
        if run.iter().any(|piece| piece.2) && !kept {
            written.push(' ');
        } else {
            run.iter().for_each(|piece| written.push_str(piece.0));
        }
    }
    written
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
