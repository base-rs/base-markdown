// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! The tests of `tests/markdown_serializer_html.rs` that write a tree that is not normalized (`super`).

#[allow(unused_imports)]
use super::{as_built, built, unsettled};
use crate::support;
use base_markdown::stream::{EventKind, Tag};
use base_markdown::{Document, MarkdownOptions, ParseOptions};
use pretty_assertions::assert_eq;
use support::fixture::to_markdown;
use support::round_trip::{round_trip, Outcome};
use support::session::Read;

/// A loose list that no blank line shows loose, which only an edit gives, is written all the same,
/// and reads back tight, as normalizing makes it: one of a definition and a paragraph that starts
/// with inline HTML, which has no spelling but on the line after it (#420), of an item that ends in
/// an HTML block that takes the blank line after it (#273), or of blocks that ask for none. One that
/// a blank line shows stays loose.
#[test]
fn a_loose_list_that_nothing_shows_loose_reads_back_tight() {
    for (source, tight, written) in [
        ("- [x]: /u\n  <x>\n", true, "- [x]: /u\n      <x>\n"),
        (
            "- [x]: /u\n  <x>\n  b\n",
            true,
            "- [x]: /u\n      <x>\n  b\n",
        ),
        ("1. [x]: /u\n   <x>\n", true, "1. [x]: /u\n       <x>\n"),
        ("- <pre>\n- a\n", true, "- <pre>\n- a\n"),
        ("- [x]: /u\n  x\n", true, "- [x]: /u\n  x\n"),
        (
            "- [x]: /u\n  <x>\n- q\n",
            false,
            "- [x]: /u\n      <x>\n\n- q\n",
        ),
    ] {
        let document = Document::parse(source, &ParseOptions::default()).unwrap();
        let kind = document.root().first_child().unwrap().kind().clone();
        let EventKind::Start(Tag::List { start, .. }) = kind else {
            panic!("{:?} starts with a list", source);
        };
        let loose = EventKind::Start(Tag::List {
            start,
            tight: false,
        });
        // The writer meets the loose list before normalizing in a copy given as events, as an
        // edit, whose commit normalizes, leaves the list as normalizing records it.
        let mut first = true;
        let copy = rebuilt(&document, |event| {
            let list = first && matches!(event, EventKind::Start(Tag::List { .. }));
            first &= !list;
            list.then(|| loose.clone())
        });
        assert_eq!(to_markdown(&copy).unwrap(), written, "{:?}", source);
        let document = document.edit(MarkdownOptions::default(), |mut editor| {
            let list = editor.children(editor.root_id()).next().unwrap();
            editor.set_kind(list, loose.clone()).unwrap();
            editor.commit()
        });
        let expected = if tight { &kind } else { &loose };
        assert_eq!(
            document.root().first_child().unwrap().kind(),
            expected,
            "{:?}",
            source
        );
        assert_eq!(to_markdown(&document).unwrap(), written, "{:?}", source);
        assert!(
            matches!(
                round_trip(document, &MarkdownOptions::default(), true),
                Outcome::Pass
            ),
            "{:?}",
            source
        );
    }
}

/// The tree of `document` given as events to a `DocumentBuilder`, each event's kind replaced by the
/// one that `replace` gives for it, where it gives one, so that the tree need not be normalized,
/// as an edit's, whose commit normalizes, would be.
fn rebuilt(
    document: &Document<&str>,
    mut replace: impl FnMut(&EventKind<'_>) -> Option<EventKind<'static>>,
) -> Document<String> {
    let mut events = document.events().map(|event| {
        event.map(|mut event| {
            if let Some(kind) = replace(&event.kind) {
                event.kind = kind;
            }
            event
        })
    });
    let mut builder =
        base_markdown::DocumentBuilder::with_options(document.parse_options().clone());
    builder.consume(&mut events, usize::MAX).unwrap();
    builder
        .finish(
            String::from(document.source()),
            base_markdown::MarkdownOptions::default(),
            unsettled,
        )
        .unwrap()
}
