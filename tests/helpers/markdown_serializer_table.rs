// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! The helpers that `tests/markdown_serializer_table.rs` and the crate's tests taken from it,
//! `src/markdown/tests/markdown_serializer_table.rs`, share, which each includes, so that each is
//! written once.

#![allow(dead_code)]

use base_markdown::{
    stream::{EventKind, Tag, Text},
    AlignKind,
};

/// A document of one table of columns aligned as `alignments`, whose head is the first of `rows`
/// and body the others, each of cells of those texts. It is given as events, as a producer gives
/// one, so that the writer meets the table as it is built, which edits, whose commit normalizes,
/// would not leave.
pub(crate) fn built_table<R>(
    alignments: &[AlignKind],
    rows: &[&[&str]],
    session: impl for<'id> FnOnce(base_markdown::Editor<'id, String>) -> R,
) -> R {
    use base_markdown::stream::{Event, TagKind};
    let mut events = vec![
        EventKind::Start(Tag::Document {
            line_ending: None,
            frontmatter: None,
        }),
        EventKind::Start(Tag::Table {
            alignments: alignments.into(),
        }),
        EventKind::Start(Tag::TableHead),
    ];
    for (index, cells) in rows.iter().enumerate() {
        if index == 1 {
            events.push(EventKind::End(TagKind::TableHead));
            events.push(EventKind::Start(Tag::TableBody));
        }
        events.push(EventKind::Start(Tag::TableRow));
        for value in *cells {
            events.push(EventKind::Start(Tag::TableCell));
            events.push(EventKind::Text(Text::from(value.to_string())));
            events.push(EventKind::End(TagKind::TableCell));
        }
        events.push(EventKind::End(TagKind::TableRow));
    }
    if rows.len() > 1 {
        events.push(EventKind::End(TagKind::TableBody));
    } else {
        events.push(EventKind::End(TagKind::TableHead));
        events.push(EventKind::Start(Tag::TableBody));
        events.push(EventKind::End(TagKind::TableBody));
    }
    events.push(EventKind::End(TagKind::Table));
    events.push(EventKind::End(TagKind::Document));
    let mut builder = base_markdown::DocumentBuilder::new();
    builder
        .consume(
            &mut events
                .into_iter()
                .map(|kind| Ok(Event { kind, span: 0..0 })),
            usize::MAX,
        )
        .unwrap();
    builder
        .finish(
            String::new(),
            base_markdown::MarkdownOptions::default(),
            session,
        )
        .unwrap()
}
