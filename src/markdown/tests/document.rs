// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! The tests of `tests/document.rs` that write a tree that is not normalized (`super`).

#[allow(unused_imports)]
use super::{as_built, built, unsettled};
use crate::support;
use base_markdown::{
    stream::{EventKind, Tag},
    Document, ParseOptions,
};
use support::session::{edit, Read};

/// The only item of a loose list is written with a blank line between its blocks where it records
/// spread, which shows the list loose, and without one where it records none.
#[test]
fn a_lone_item_is_written_as_spread_as_it_records() {
    use base_markdown::DocumentBuilder;
    for (spread, expected) in [(false, "- a\n  - x\n"), (true, "- a\n\n  - x\n")] {
        let document = Document::parse("- a\n\n  - x\n".to_owned(), &ParseOptions::gfm()).unwrap();
        let kind = EventKind::Start(Tag::Item {
            checked: None,
            spread,
        });
        // The parsed tree's events with the item given the kind, as `set_kind` gives it, which
        // the writer meets as it is: the commit would normalize the item's spread.
        let mut first = true;
        let events: Vec<_> = document
            .events()
            .map(|event| {
                let mut event = event.unwrap();
                if first && matches!(event.kind, EventKind::Start(Tag::Item { .. })) {
                    event.kind = kind.clone();
                    first = false;
                }
                Ok(event)
            })
            .collect();
        edit(document.clone(), |mut editor| {
            let list = editor.children(editor.root_id()).next().unwrap();
            let item = editor.children(list).next().unwrap();
            editor.set_kind(item, kind).unwrap();
            assert!(matches!(
                *editor.view().node(item).unwrap().kind(),
                EventKind::Start(Tag::Item { spread: recorded, .. }) if recorded == spread
            ));
        });
        let mut builder = DocumentBuilder::with_options(document.parse_options().clone());
        builder
            .consume(&mut events.into_iter(), usize::MAX)
            .unwrap();
        let built = builder
            .finish(
                document.source(),
                base_markdown::MarkdownOptions::default(),
                unsettled,
            )
            .unwrap();
        let written = support::fixture::to_markdown(&built).unwrap();
        assert_eq!(written, expected);
    }
}
