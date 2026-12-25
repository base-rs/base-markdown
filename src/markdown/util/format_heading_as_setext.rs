// Released under the MIT License.
// Copyright, 2024, by Bnchi.
// Copyright, 2024, by Titus Wormer.
// Copyright, 2026, by Samuel Williams.

//! Which headings must be written as setext headings.
use crate::{
    markdown::{state::State, LineWrapping},
    stream::{EventKind, Tag},
    Document, NodeId,
};

pub fn format_heading_as_setext<S: AsRef<str>>(
    document: &Document<S>,
    id: NodeId,
    state: &State,
) -> bool {
    heading_as_setext(
        document,
        id,
        state.options.line_wrapping == LineWrapping::Unwrap,
    )
}

/// Whether heading `id` must be written as a setext heading, when `unwrap` is whether soft breaks
/// are written as spaces, under the document's options. Headings are written ATX, but only a
/// setext heading can hold a line ending, so a heading of rank 1 or 2 that holds a soft or hard
/// break, or inline HTML with a line ending, is written setext. A line ending in text is written
/// `&#xA;` in either, so it needs none (#609). A full reference's or footnote call's label is
/// written as it is, so one that holds a line ending always makes the heading setext. A shortcut
/// or collapsed reference is written with a spelling of its text, which an ATX heading writes on
/// one line (`State::reference`), so its text decides, as any text does.
pub(crate) fn heading_as_setext<S: AsRef<str>>(
    document: &Document<S>,
    id: NodeId,
    unwrap: bool,
) -> bool {
    if !matches!(
        document.node(id).unwrap().kind,
        EventKind::Start(Tag::Heading(1 | 2))
    ) {
        return false;
    }
    let mut nonempty = false;
    let mut setext = false;
    // Unwrapping writes soft breaks as spaces, so they no longer need a multi-line heading. Inline code holds no line ending ([`EventKind::Code`]), and a code block cannot be written in a heading.
    // Walk the descendants in document order.
    let mut current = document.node(id).unwrap().first_child();
    while let Some(child) = current {
        let node = document.node(child).unwrap();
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
            return true;
        }
        if let Some(value) = crate::headings::semantic_text::<false>(kind, document.source()) {
            nonempty |= !value.is_empty();
            setext = setext
                || matches!(kind, EventKind::HardBreak)
                || !matches!(kind, EventKind::Text(_))
                    && !(unwrap && matches!(kind, EventKind::SoftBreak(_)))
                    && value.contains('\n');
        }
        if nonempty && setext {
            return true;
        }
        if let Some(first) = node.first_child() {
            current = Some(first);
            continue;
        }
        let mut at = child;
        current = loop {
            let node = document.node(at).unwrap();
            if let Some(next) = node.next_sibling() {
                break Some(next);
            }
            let parent = node.parent().expect("a descendant has a parent");
            if parent == id {
                break None;
            }
            at = parent;
        };
    }
    false
}

#[cfg(test)]
mod tests {
    use super::format_heading_as_setext;
    use crate::{
        markdown::state::State,
        stream::{EventKind, Tag, Text},
        Document, LineWrapping, MarkdownOptions, ParseOptions,
    };

    fn setext(rank: u8, children: &[EventKind<'static>], line_wrapping: LineWrapping) -> bool {
        let mut document = Document::parse("", &ParseOptions::default()).unwrap();
        let heading = document
            .append_child(document.root(), EventKind::Start(Tag::Heading(rank)))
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

    fn eligible(rank: u8, children: &[EventKind<'static>]) -> bool {
        setext(rank, children, LineWrapping::Preserve)
    }

    #[test]
    fn setext_requires_a_line_ending_in_nonempty_text_of_a_shallow_heading() {
        for children in [
            alloc::vec![],
            alloc::vec![EventKind::Text(Text::Literal(""))],
            alloc::vec![EventKind::Start(Tag::Emphasis)],
            alloc::vec![EventKind::FootnoteReference {
                identifier: Text::Literal("LABEL"),
                label: Some(Text::Literal("label")),
            }],
        ] {
            assert!(!eligible(1, &children));
        }
        for rank in 1..=6 {
            for text in ["plain", " "] {
                assert!(!eligible(rank, &[EventKind::Text(Text::Literal(text))]));
            }
            assert_eq!(
                eligible(rank, &[EventKind::SoftBreak(Text::Literal("\n"))]),
                rank <= 2,
            );
            // A line ending in text is written `&#xA;`, which an ATX heading holds (#609).
            assert!(!eligible(
                rank,
                &[EventKind::Text(Text::Literal("line\nbreak"))]
            ));
        }
    }

    #[test]
    fn inline_breaks_require_setext() {
        for kind in [
            EventKind::Html {
                value: Text::Literal("<first\nsecond>"),
                block: false,
            },
            EventKind::SoftBreak(Text::Literal("\n")),
            EventKind::HardBreak,
        ] {
            assert!(eligible(2, &[kind]));
        }
        // A soft break, which holds `\n`, requests setext before or after text.
        let soft_break = EventKind::SoftBreak(Text::Literal("\n"));
        let text = EventKind::Text(Text::Literal("text"));
        assert!(eligible(2, &[soft_break.clone(), text.clone()]));
        assert!(eligible(2, &[text, soft_break]));
    }

    #[test]
    fn unwrapped_soft_breaks_do_not_require_setext() {
        let unwrapped = |children: &[EventKind<'static>]| setext(2, children, LineWrapping::Unwrap);
        let text = EventKind::Text(Text::Literal("text"));
        assert!(!unwrapped(&[
            text.clone(),
            EventKind::SoftBreak(Text::Literal("\n")),
            EventKind::Text(Text::Literal("first\nsecond")),
        ]));
        assert!(unwrapped(&[
            text.clone(),
            EventKind::HardBreak,
            text.clone()
        ]));
        assert!(unwrapped(&[EventKind::Html {
            value: Text::Literal("<first\nsecond>"),
            block: false,
        }]));
    }
}
