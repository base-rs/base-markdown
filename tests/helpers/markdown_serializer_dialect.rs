// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! The helpers that `tests/markdown_serializer_dialect.rs` and the crate's tests taken from it,
//! `src/markdown/tests/markdown_serializer_dialect.rs`, share, which each includes, so that each is
//! written once.

#![allow(dead_code)]

use crate::support::fixture::to_markdown;
use base_markdown::{
    stream::{EventKind, Tag},
    Document, ParseOptions,
};

/// Options from a list of changes to the defaults: `!name` turns a construct off, and `name` turns
/// an option on.
pub(crate) fn options(changes: &[&str]) -> ParseOptions {
    let mut options = ParseOptions::default();
    for change in changes {
        let (on, name) = match change.strip_prefix('!') {
            Some(name) => (false, name),
            None => (true, *change),
        };
        match name {
            "autolink_literal" => options.autolink_literal = on,
            "footnote" => options.footnote = on,
            "table" => options.table = on,
            "html_block_blank_lines" => options.html_block_blank_lines = on,
            "inline_code_info" => options.inline_code_info = on,
            "unbound_references" => options.unbound_references = on,
            _ => panic!("unknown option {}", name),
        }
    }
    options
}

/// Whether writing `document` returns `unwritable-node`.
pub(crate) fn unwritable(document: &Document<String>) -> bool {
    to_markdown(document).is_err_and(|error| error.rule_id == "unwritable-node")
}

/// A document of one heading of rank 1 holding `children`, under `options`, given as events, as a
/// producer gives one, in the session that builds it.
pub(crate) fn heading<R>(
    options: &ParseOptions,
    children: Vec<EventKind<'static>>,
    session: impl for<'id> FnOnce(base_markdown::Editor<'id, String>) -> R,
) -> R {
    use base_markdown::stream::{Event, TagKind};
    let empty = Document::parse(String::new(), options).unwrap();
    let mut events = vec![empty.root().kind().clone()];
    events.push(EventKind::Start(Tag::Heading(1)));
    events.extend(children);
    events.push(EventKind::End(TagKind::Heading));
    events.push(EventKind::End(TagKind::Document));
    let mut builder = base_markdown::DocumentBuilder::with_options(options.clone());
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
