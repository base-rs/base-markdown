// Released under the MIT License.
// Copyright, 2024, by Bnchi.
// Copyright, 2024, by Titus Wormer.
// Copyright, 2026-2027, by Samuel Williams.

//! Which headings must be written as setext headings.
use crate::{
    markdown::{state::State, LineWrapping},
    stream::{EventKind, Tag},
    Document, NodeIndex,
};

/// How a heading is written, as `format_heading_as_setext` judges it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Setext {
    /// ATX, as headings are written.
    No,
    /// Setext where it fits, and otherwise ATX, with each line ending in its text as `&#xA;`:
    /// the heading holds a line ending in text between what it holds.
    Fits,
    /// Setext wherever it is written.
    Needed,
    /// Setext where it fits, and otherwise no spelling: the heading holds this shortcut or
    /// collapsed reference, whose label spells a line ending that unwrapping keeps at an edge of
    /// the heading as it is, which an ATX heading, one line, cannot hold, and `&#xA;` would spell
    /// another label.
    Label(NodeIndex),
}

/// How heading `id` is written, under the document's options and those of `state`, which say
/// whether line endings in text are written as spaces. Headings are written ATX, but only a setext
/// heading can hold a line ending, so a heading of rank 1 or 2 that holds a hard break, or inline
/// HTML with a line ending, is written setext ([`Setext::Needed`]), and one that holds a line
/// ending in text, which an ATX heading holds as `&#xA;`, is written setext where it fits
/// ([`Setext::Fits`]), decided by the maintainer on 2026-12-31. A line ending at the start or end
/// of the heading's content is written `&#xA;` in either, so only one between what it holds
/// counts, as does none that the edges of its text write `&#xA;` (`State::edge_line_endings`), as
/// the one that starts the text after a complete tag first in the heading or one at the edge of
/// the children of emphasis. A heading whose first
/// line would start an HTML block of kinds 1–6 is written ATX where it can be, as setext would
/// need a leading space before it, which the content does not hold (#371). A full reference's or
/// footnote call's label is written as it is, so one that holds a
/// line ending always makes the heading setext. A shortcut or collapsed reference is written with
/// a spelling of its text, which an ATX heading writes on one line (`State::reference`), so its
/// text decides, as any text does. Under `LineWrapping::Unwrap`, line endings in text do not count:
/// those between content are spaces, and one kept at an edge is written `&#xA;`, but one kept at
/// an edge of the text of a shortcut or collapsed reference, which is written as its label spells
/// it, makes the heading setext where the label spells it as it is, and where it fits, as setext
/// does not where it would make a tight list loose, leaves it no spelling ([`Setext::Label`]), as
/// under `LineWrapping::Preserve`, where its text's line endings are `&#xA;` in an ATX heading.
pub fn format_heading_as_setext<S: AsRef<str>>(
    document: &Document<S>,
    id: NodeIndex,
    state: &State,
) -> Setext {
    let unwrap = state.options.line_wrapping == LineWrapping::Unwrap;
    if !matches!(
        document.linked(id).kind,
        EventKind::Start(Tag::Heading(1 | 2))
    ) {
        return Setext::No;
    }
    // Whether the first line would start an HTML block.
    let block_html =
        document
            .linked(id)
            .first_child
            .is_some_and(|first| match &document.linked(first).kind {
                EventKind::Html { value, .. } => crate::block_parser::html_interrupts_paragraph(
                    value
                        .resolve(document.source())
                        .expect("document text is validated")
                        .as_bytes(),
                ),
                _ => false,
            });
    let mut nonempty = false;
    let mut needed = false;
    // Whether something the heading holds other than a line ending in text has been met, whether
    // a line ending in text has been met after it with nothing else since, and whether something
    // has been met after one so: a line ending between what it holds.
    let mut content = false;
    let mut ending = false;
    let mut fits = false;
    // The first shortcut or collapsed reference whose label keeps a line ending at an edge.
    let mut kept = None;
    // Unwrapping writes line endings in text between content as spaces, and an ATX heading holds
    // one that it keeps at an edge as `&#xA;`, so they need no multi-line heading except in the
    // text of a shortcut or collapsed reference (below). Inline code holds no line ending
    // ([`EventKind::Code`]), and a code block cannot be written in a heading. Walk the
    // descendants in document order.
    let mut current = document.linked(id).first_child;
    while let Some(child) = current {
        let node = document.linked(child);
        let kind = &node.kind;
        // A full reference's label is written as it is, so one that holds a line ending needs a
        // setext heading wherever it is, and a link or footnote call is never empty.
        let label = match kind {
            EventKind::Start(Tag::Link(target) | Tag::Image(target)) => target
                .reference()
                .filter(|reference| reference.kind == crate::ReferenceKind::Full)
                .map(|reference| &reference.label),
            EventKind::FootnoteReference { identifier, label } => {
                Some(label.as_ref().unwrap_or(identifier))
            }
            _ => None,
        };
        if label.is_some_and(|label| {
            label
                .resolve(document.source())
                .expect("document text is validated")
                .contains('\n')
        }) {
            return Setext::Needed;
        }
        // Unwrapped, a shortcut or collapsed reference whose text starts or ends with a line
        // ending that unwrapping keeps, at an edge of the heading, is written with its label
        // keeping that line ending as the label spells it, which an ATX heading cannot hold where
        // it spells it as it is, not as `&#xA;` (`State::label_spelling`). Only the label's line
        // endings at that edge count, so that the choice is the tree's, not its spelling's.
        if unwrap
            && matches!(kind, EventKind::Start(Tag::Link(target) | Tag::Image(target))
            if target.reference().is_some_and(|reference| {
                reference.kind != crate::ReferenceKind::Full
                    && !crate::markdown::handle::label_edge_line_endings(
                        reference.label.resolve(document.source()).unwrap(),
                        [false, true].map(|last| state.unwrapped_edge(document, child, last)),
                    )
                    .is_empty()
            }))
        {
            kept.get_or_insert(child);
        }
        match kind {
            EventKind::Text(value) => {
                let value = value
                    .resolve(document.source())
                    .expect("document text is validated");
                nonempty |= !value.is_empty();
                if !unwrap {
                    // The line endings it starts with, what follows them up to the line endings
                    // it ends with, and those, of which any between content counts. One that
                    // its edges write `&#xA;` is content, as other nodes are.
                    let mut judge = |value: &str| {
                        let rest = value.trim_start_matches('\n');
                        ending |= content && rest.len() < value.len();
                        if !rest.is_empty() {
                            let body = rest.trim_end_matches('\n');
                            fits |= ending || body.contains('\n');
                            ending = body.len() < rest.len();
                            content = true;
                        }
                    };
                    let mut start = 0;
                    for &line in state
                        .edge_line_endings(document, child, value)
                        .iter()
                        .flatten()
                    {
                        judge(&value[start..line]);
                        judge("&");
                        start = line + 1;
                    }
                    judge(&value[start..]);
                }
            }
            _ => {
                fits |= ending;
                ending = false;
                content = true;
                if let Some(value) =
                    crate::headings::semantic_text::<false>(kind, document.source())
                {
                    nonempty |= !value.is_empty();
                    needed |= matches!(kind, EventKind::HardBreak) || value.contains('\n');
                }
            }
        }
        if nonempty && needed {
            return Setext::Needed;
        }
        if let Some(first) = node.first_child {
            current = Some(first);
            continue;
        }
        let mut at = child;
        current = loop {
            let node = document.linked(at);
            if let Some(next) = node.next_sibling {
                break Some(next);
            }
            let parent = node.parent.expect("a descendant has a parent");
            if parent == id {
                break None;
            }
            // What closes a link, image or attention is written after what it holds.
            fits |= ending;
            ending = false;
            at = parent;
        };
    }
    if let Some(reference) = kept {
        Setext::Label(reference)
    } else if fits && !block_html {
        Setext::Fits
    } else {
        Setext::No
    }
}

#[cfg(test)]
mod tests {
    use super::{format_heading_as_setext, Setext};
    use crate::{
        markdown::state::State,
        stream::{EventKind, Tag, Text},
        Document, LineWrapping, MarkdownOptions, NodeIndex, ParseOptions,
    };

    fn setext(rank: u8, children: &[EventKind<'static>], line_wrapping: LineWrapping) -> Setext {
        let mut document = Document::parse("", &ParseOptions::default()).unwrap();
        let heading = document
            .append_child(NodeIndex::ROOT, EventKind::Start(Tag::Heading(rank)))
            .unwrap();
        for child in children {
            document.append_child(heading, child.clone()).unwrap();
        }
        let options = MarkdownOptions {
            line_wrapping,
            ..MarkdownOptions::default()
        };
        format_heading_as_setext(&document, heading, &State::new(&options))
    }

    fn eligible(rank: u8, children: &[EventKind<'static>]) -> Setext {
        setext(rank, children, LineWrapping::Preserve)
    }

    fn text(value: &'static str) -> EventKind<'static> {
        EventKind::Text(Text::Literal(value))
    }

    #[test]
    fn setext_requires_a_line_ending_in_nonempty_text_of_a_shallow_heading() {
        for children in [
            alloc::vec![],
            alloc::vec![text("")],
            alloc::vec![EventKind::Start(Tag::Emphasis)],
            alloc::vec![EventKind::FootnoteReference {
                identifier: Text::Literal("LABEL"),
                label: Some(Text::Literal("label")),
            }],
        ] {
            assert_eq!(eligible(1, &children), Setext::No);
        }
        for rank in 1..=6 {
            for value in ["plain", " "] {
                assert_eq!(eligible(rank, &[text(value)]), Setext::No);
            }
            // A line ending in text between what the heading holds fits setext, and one at its
            // edges is written `&#xA;` in either, so it asks for nothing.
            let between = if rank <= 2 { Setext::Fits } else { Setext::No };
            assert_eq!(eligible(rank, &[text("line\nbreak")]), between);
            assert_eq!(eligible(rank, &[text("line\n"), text("break")]), between);
            assert_eq!(eligible(rank, &[text("line"), text("\nbreak")]), between);
            for edge in [
                &[text("\n")][..],
                &[text("\nedge")],
                &[text("edge\n")],
                &[text("\n"), text("a"), text("\n")],
            ] {
                assert_eq!(eligible(rank, edge), Setext::No);
            }
        }
    }

    #[test]
    fn a_line_ending_before_what_closes_a_link_is_between() {
        let mut document = Document::parse("", &ParseOptions::default()).unwrap();
        let heading = document
            .append_child(NodeIndex::ROOT, EventKind::Start(Tag::Heading(1)))
            .unwrap();
        document.append_child(heading, text("x ")).unwrap();
        let link = document
            .append_child(
                heading,
                EventKind::Start(Tag::Link(crate::stream::Target::Resource {
                    destination: Text::Literal("u"),
                    title: None,
                })),
            )
            .unwrap();
        document.append_child(link, text("a\n")).unwrap();
        let options = MarkdownOptions::default();
        assert_eq!(
            format_heading_as_setext(&document, heading, &State::new(&options)),
            Setext::Fits
        );
    }

    #[test]
    fn html_first_decides_by_the_block_it_would_start() {
        let html = |value: &'static str| EventKind::Html {
            value: Text::Literal(value),
            block: false,
        };
        // Inline HTML that would start an HTML block of kinds 1-6 is written ATX, as setext would
        // need a leading space before it; one of kind 7 cannot interrupt a paragraph, so the
        // line ending in text between what the heading holds fits setext.
        assert_eq!(eligible(1, &[html("<div>"), text(" a\nb")]), Setext::No);
        assert_eq!(eligible(1, &[html("<span>"), text(" a\nb")]), Setext::Fits);
    }

    #[test]
    fn a_line_ending_after_a_complete_tag_first_is_written_as_a_reference() {
        let tag = EventKind::Html {
            value: Text::Literal("<b>"),
            block: false,
        };
        // The line ending that starts the text after the tag is written `&#xA;` in either, so
        // the tag is not alone on its line; only one after it counts.
        assert_eq!(eligible(1, &[tag.clone(), text("\ny")]), Setext::No);
        assert_eq!(eligible(2, &[tag.clone(), text("\ny\nz")]), Setext::Fits);
        // After text, the tag is not first, and the line ending is between what the heading
        // holds.
        assert_eq!(eligible(1, &[text("x"), tag, text("\ny")]), Setext::Fits);
    }

    #[test]
    fn a_line_ending_at_the_edge_of_emphasis_is_not_between() {
        // A line ending that starts or ends the children of emphasis is written `&#xA;` in either
        // (`State::edge_line_endings`), so it counts as content, as other nodes do; one between
        // content in them is between.
        let setext = |before: &'static str, inside: &'static str, after: &'static str| {
            let mut document = Document::parse("", &ParseOptions::default()).unwrap();
            let heading = document
                .append_child(NodeIndex::ROOT, EventKind::Start(Tag::Heading(1)))
                .unwrap();
            for (value, emphasis) in [(before, false), (inside, true), (after, false)] {
                if emphasis {
                    let emphasis = document
                        .append_child(heading, EventKind::Start(Tag::Emphasis))
                        .unwrap();
                    document.append_child(emphasis, text(value)).unwrap();
                } else if !value.is_empty() {
                    document.append_child(heading, text(value)).unwrap();
                }
            }
            let options = MarkdownOptions::default();
            format_heading_as_setext(&document, heading, &State::new(&options))
        };
        assert_eq!(setext("a ", "\nb", ""), Setext::No);
        assert_eq!(setext("", "b\n", " a"), Setext::No);
        assert_eq!(setext("a ", "\nb", " c"), Setext::No);
        assert_eq!(setext("a ", "\nb\nc", ""), Setext::Fits);
        assert_eq!(setext("a\n", "b", ""), Setext::Fits);
    }

    #[test]
    fn inline_breaks_require_setext() {
        for kind in [
            EventKind::Html {
                value: Text::Literal("<first\nsecond>"),
                block: false,
            },
            EventKind::HardBreak,
        ] {
            assert_eq!(eligible(2, &[kind]), Setext::Needed);
        }
    }

    #[test]
    fn unwrapped_line_endings_do_not_require_setext() {
        let unwrapped = |children: &[EventKind<'static>]| setext(2, children, LineWrapping::Unwrap);
        assert_eq!(
            unwrapped(&[text("text\n"), text("first\nsecond")]),
            Setext::No
        );
        assert_eq!(
            unwrapped(&[text("text"), EventKind::HardBreak, text("text")]),
            Setext::Needed
        );
        assert_eq!(
            unwrapped(&[EventKind::Html {
                value: Text::Literal("<first\nsecond>"),
                block: false,
            }]),
            Setext::Needed
        );
    }
}
