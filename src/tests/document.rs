// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! The tests of `tests/document.rs` that need a document that normalizing would change (`super`).

#[allow(unused_imports)]
use super::{as_built, built, unsettled};
use crate::support;
use crate::tests::helpers::document::empty;
use base_markdown::{
    stream::{EventKind, Tag, Text},
    Document, NodeRef, ParseOptions,
};
use support::session::{edit, Read, Tree};

#[test]
fn section_replacement_copies_values_without_retaining_another_source_buffer() {
    for (replace_heading, remove_subsections, expected) in [
        (false, false, "TitleNEWNestednestedOtherend"),
        (false, true, "TitleNEWOtherend"),
        (true, false, "NEWNestednestedOtherend"),
        (true, true, "NEWOtherend"),
    ] {
        let document = Document::parse(
            "# Title\n\nold\n\n## Nested\n\nnested\n\n# Other\n\nend".to_owned(),
            &ParseOptions::default(),
        )
        .unwrap();
        edit(document, |mut editor| {
            let root = editor.root_id();
            let replacement = Document::parse("NEW".to_owned(), &ParseOptions::default()).unwrap();
            assert!(editor
                .replace_heading_section(root, 0, &replacement, replace_heading, remove_subsections)
                .unwrap());
            drop(replacement);
            assert_eq!(
                editor.view().resolve().node(root).unwrap().text_content(),
                expected
            );
            assert!(!editor
                .replace_heading_section(root, 999, &empty(), true, true)
                .unwrap());
            let view = editor.view();
            let text = view
                .descendants(root)
                .find(|id| matches!(view.node(*id).unwrap().kind(), EventKind::Text(_)))
                .unwrap();
            assert!(!editor
                .replace_heading_section(text, 0, &empty(), true, true)
                .unwrap());
        });
    }
    let document = Document::parse("# Last", &ParseOptions::default()).unwrap();
    let document = edit(document, |mut editor| {
        let root = editor.root_id();
        assert!(editor
            .replace_heading_section(root, 0, &empty(), false, true)
            .unwrap());
        assert_eq!(
            editor.view().resolve().node(root).unwrap().text_content(),
            "Last"
        );
        // The replacement's paragraph moved to the end of its root, which is given as its events,
        // as a commit would normalize the replacement before it is copied.
        let replacement = Document::parse(
            "## New\n\n[link][Ref]\n\n[Ref]: /u\n\n```rust meta\nx\n```",
            &ParseOptions::default(),
        )
        .unwrap();
        let replacement = moved_to_the_end(&replacement, |kind| {
            matches!(kind, EventKind::Start(Tag::Paragraph { .. }))
        });
        editor
            .replace_heading_section(root, 0, &replacement, true, true)
            .unwrap();
        editor.commit()
    });
    let markdown = support::fixture::to_markdown(&document).unwrap();
    assert!(markdown.contains("[link][Ref]"), "{:?}", markdown);
    assert!(markdown.contains("[Ref]: /u"), "{:?}", markdown);
    assert!(support::fixture::to_markdown(&document)
        .unwrap()
        .contains("rust meta"));
}

#[test]
fn section_copy_preserves_nested_siblings_empty_containers_and_insertion_boundaries() {
    // The parsed replacement with an empty paragraph in an empty quote, and a paragraph, appended
    // to its root, as `append_child` appends them, without a separator before them, given as
    // events, so that no commit normalizes them away.
    let replacement = {
        use base_markdown::{
            stream::{Event, TagKind},
            DocumentBuilder,
        };
        let source = "a *b **c** d* e\n\n> q\n>\n> > r\n>\n> s\n\n- u\n  - v\n- w\n\nz";
        let parsed = Document::parse(source.to_owned(), &ParseOptions::default()).unwrap();
        let mut events: Vec<_> = parsed.events().map(Result::unwrap).collect();
        let end = events.pop().unwrap();
        let at = source.len()..source.len();
        for kind in [
            EventKind::Start(Tag::BlockQuote),
            EventKind::Start(Tag::Paragraph),
            EventKind::End(TagKind::Paragraph),
            EventKind::End(TagKind::BlockQuote),
            EventKind::Start(Tag::Paragraph),
            EventKind::Text(Text::Literal("tail")),
            EventKind::End(TagKind::Paragraph),
        ] {
            events.push(Event {
                kind,
                span: at.clone(),
            });
        }
        events.push(end);
        let mut builder = DocumentBuilder::with_options(ParseOptions::default());
        builder
            .consume(&mut events.into_iter().map(Ok), usize::MAX)
            .unwrap();
        builder
            .finish(source, base_markdown::MarkdownOptions::default(), unsettled)
            .unwrap()
    };
    let expected = replacement.html();
    // The appends, made in a session, build the same tree.
    {
        let parsed = Document::parse(
            "a *b **c** d* e\n\n> q\n>\n> > r\n>\n> s\n\n- u\n  - v\n- w\n\nz".to_owned(),
            &ParseOptions::default(),
        )
        .unwrap();
        edit(parsed, |mut editor| {
            let root = editor.root_id();
            let empty_quote = editor
                .append_child(root, EventKind::Start(Tag::BlockQuote))
                .unwrap();
            editor
                .append_child(empty_quote, EventKind::Start(Tag::Paragraph))
                .unwrap();
            let tail = editor
                .append_child(root, EventKind::Start(Tag::Paragraph))
                .unwrap();
            editor
                .append_child(tail, EventKind::Text(Text::Literal("tail")))
                .unwrap();
            let view = editor.view();
            assert_eq!(view.html(), expected);
            fn kinds<B, S: AsRef<str>>(root: NodeRef<'_, B, S>) -> Vec<String> {
                root.descendants()
                    .map(|node| format!("{:?}", node.kind()))
                    .collect()
            }
            assert_eq!(kinds(view.root()), kinds(replacement.root()));
        });
    }
    for (prefix, suffix) in [("", ""), ("# Keep\n\nprefix\n\n", "# End\n\nsuffix")] {
        let source = format!("{prefix}# Old\n\nold\n\n{suffix}");
        let document = Document::parse(source, &ParseOptions::default()).unwrap();
        edit(document, |mut editor| {
            let root = editor.root_id();
            let index = editor
                .children(root)
                .position(|id| editor.view().resolve().node(id).unwrap().text_content() == "Old")
                .unwrap();
            let existing: Vec<_> = editor.descendants(root).collect();
            editor
                .replace_heading_section(root, index, &replacement, true, true)
                .unwrap();
            let document = editor.view();
            let prefix_html = base_markdown::to_html(prefix);
            let suffix_html = base_markdown::to_html(suffix);
            let expected = format!("{prefix_html}{expected}\n{suffix_html}");
            assert_eq!(document.html().trim_end(), expected.trim_end());
            let copied: Vec<_> = document
                .descendants(root)
                .filter(|id| !existing.contains(id))
                .collect();
            // The appended blocks, which have no separator between them, get the one the parser
            // writes there.
            let separators = |kinds: Vec<&EventKind<'_>>| {
                kinds
                    .into_iter()
                    .filter(|kind| matches!(kind, EventKind::Separator { .. }))
                    .count()
            };
            let originals: Vec<_> = replacement.root().descendants().collect();
            assert_eq!(
                copied.len()
                    - separators(
                        copied
                            .iter()
                            .map(|&id| document.node(id).unwrap().kind())
                            .collect()
                    ),
                originals.len()
                    - 1
                    - separators(originals.iter().map(|node| node.kind()).collect())
            );
            assert!(copied
                .iter()
                .all(|id| document.node(*id).unwrap().span().is_empty()));
        });
    }
}

/// `document` with the first block of its root that `block` accepts moved to the end of the root,
/// as `attach(root, block, None)` moves it, built from its events, so that no edit, and no
/// commit, normalizes it. The block takes no separator with it, as `attach` moves none.
fn moved_to_the_end(
    document: &Document<&str>,
    block: impl Fn(&EventKind<'_>) -> bool,
) -> Document<String> {
    use base_markdown::DocumentBuilder;
    let events: Vec<_> = document.events().map(Result::unwrap).collect();
    let start = events
        .iter()
        .position(|event| block(&event.kind))
        .expect("a block to move");
    // The block's events run to the end that closes its start.
    let mut depth = 0;
    let mut end = start;
    for (at, event) in events.iter().enumerate().skip(start) {
        match event.kind {
            EventKind::Start(_) => depth += 1,
            EventKind::End(_) => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            end = at;
            break;
        }
    }
    let mut moved: Vec<_> = events[..start].to_vec();
    moved.extend_from_slice(&events[end + 1..events.len() - 1]);
    moved.extend_from_slice(&events[start..=end]);
    moved.push(events.last().unwrap().clone());
    let mut builder = DocumentBuilder::with_options(document.parse_options().clone());
    builder
        .consume(&mut moved.into_iter().map(Ok), usize::MAX)
        .unwrap();
    builder
        .finish(
            String::from(document.source()),
            base_markdown::MarkdownOptions::default(),
            unsettled,
        )
        .unwrap()
}
