// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! The tests of `tests/contract.rs` that need a document that normalizing would change (`super`).

#[allow(unused_imports)]
use super::{as_built, built, unsettled};
use crate::support;
use crate::tests::helpers::contract::assert_rejected;
use base_markdown::{
    stream::{Event, EventKind, StreamError, Tag, Target},
    to_markdown, Committed, Document, Editor, InsertOptions, NodeRef, ParseOptions,
};
use support::session::{commit_unchanged, edit, Tree};

/// A copy is checked against this document's options, which it is not converted to: a construct
/// that they turn off is rejected, a reference bound in the source becomes a resource, which they
/// must read, and one that nothing binds becomes text, which any options read (6.3, #257).
#[test]
fn clause_6_3_copies_are_checked_against_this_documents_options() {
    let gfm = ParseOptions::gfm();
    let commonmark = ParseOptions::commonmark();
    let insert = |document: &mut Editor<&str>, source: &Document<&str>, shift: i8| {
        let root = document.view().root();
        let options = InsertOptions {
            heading_shift: shift,
        };
        document
            .insert_from(root.id(), None, source.root().children(), &options)
            .map(|_| ())
    };
    edit(
        Document::parse("a\n", &commonmark).unwrap(),
        |mut document| {
            let source = Document::parse("~~a~~ [^1]\n\n[^1]: b\n", &gfm).unwrap();
            assert_rejected(&mut document, StreamError::InvalidValue, |document| {
                insert(document, &source, 0)
            });
            // A call is copied as it is, bound or not, which these options do not read. Its source is
            // built without the definition, as detaching it left the source, which a session's commit
            // would normalize, making the call text.
            let source = Document::parse("a [^1]\n\n[^1]: b\n", &gfm).unwrap();
            let definition = source
                .find(|kind| matches!(kind, EventKind::Start(Tag::FootnoteDefinition { .. })));
            let source = built_without(&source, definition);
            assert!(
                source
                    .all(|kind| matches!(kind, EventKind::FootnoteReference { .. }))
                    .len()
                    == 1
            );
            assert_rejected(&mut document, StreamError::InvalidValue, |document| {
                insert(document, &source, 0)
            });
        },
    );
    // A reference is copied as a name, which every preset reads.
    let source = Document::parse("[a]\n\n[a]: /u\n", &gfm).unwrap();
    edit(Document::parse("a\n", &commonmark).unwrap(), |mut other| {
        // So is one that nothing binds, which the source is built without its definition to hold.
        let definition = source.find(|kind| matches!(kind, EventKind::Definition { .. }));
        let unbound = built_without(&source, definition);
        assert!(matches!(
            unbound
                .find(|kind| matches!(kind, EventKind::Start(Tag::Link(_))))
                .kind(),
            EventKind::Start(Tag::Link(Target::Reference(_)))
        ));
        insert(&mut other, &unbound, 0).unwrap();
        insert(&mut other, &source, 0).unwrap();
        let source = Document::parse("![a]\n\n[a]: /u\n", &gfm).unwrap();
        insert(&mut other, &source, 0).unwrap();
        // A shifted heading holds a break that it can spell only at levels 1 and 2: shifted further,
        // the copy is made, and the commit makes its break text (1.2).
        let source = Document::parse("# a\n", &gfm).unwrap();
        insert(&mut other, &source, 1).unwrap();
        insert(&mut other, &source, 2).unwrap();
    });
    let (same, source) = edit(Document::parse("a\n", &gfm).unwrap(), |mut same| {
        let source = Document::parse("a\nb\n-\n", &gfm).unwrap();
        insert(&mut same, &source, 0).unwrap();
        (commit_unchanged(same), source)
    });
    assert!(to_markdown(&same).is_ok());
    let shifted = edit(same, |mut same| {
        insert(&mut same, &source, 1).unwrap();
        same.commit()
    });
    assert_eq!(
        to_markdown(&shifted).unwrap(),
        "### a&#xA;b\n\na\nb\n-\n\na\n"
    );
}

/// The name that the writer's reason gives `node`, `NodeId(n)` (contract 5.3), which the node's
/// `Debug` form holds, for a committed document's node too, which gives no ID.
pub(crate) fn named<B, S>(node: NodeRef<'_, B, S>) -> String {
    let debug = format!("{node:?}");
    debug
        .strip_prefix("NodeRef(")
        .and_then(|name| name.strip_suffix(')'))
        .expect("a node's `Debug` form holds its name")
        .to_owned()
}

/// `document` without the subtree of `node`, one of its nodes, as detaching it leaves the attached
/// tree, built from the document's events under its options, so not normalized, as a session's
/// commit would normalize it. Events carry no syntax, so the nodes have the builder's. A reference
/// is given by its name, as the document stores it, so that one that the subtree bound is left
/// unbound.
fn built_without<'s>(
    document: &'s Document<&'s str>,
    node: NodeRef<'_, Committed, &'s str>,
) -> Document<&'s str> {
    let events: Vec<Event<'_>> = document.events().map(Result::unwrap).collect();
    let resolution = document.resolve();
    let subtree: Vec<Event<'_>> = resolution
        .at(node)
        .unwrap()
        .subtree_events()
        .map(Result::unwrap)
        .collect();
    let at = events
        .windows(subtree.len())
        .position(|window| window == &subtree[..])
        .expect("the subtree's events are in the document's");
    let mut builder =
        base_markdown::DocumentBuilder::with_options(document.parse_options().clone());
    builder
        .consume(
            &mut events[..at]
                .iter()
                .chain(&events[at + subtree.len()..])
                .cloned()
                .map(by_name)
                .map(Ok),
            usize::MAX,
        )
        .unwrap();
    builder
        .finish(
            document.source(),
            base_markdown::MarkdownOptions::default(),
            unsettled,
        )
        .unwrap()
}

/// `event` with a reference given by its name, as a document stores it, rather than bound.
pub(crate) fn by_name(mut event: Event<'_>) -> Event<'_> {
    if let EventKind::Start(Tag::Link(target) | Tag::Image(target)) = &mut event.kind {
        if let Target::Resolved(resolved) = target {
            *target = Target::Reference(Box::new(resolved.reference.clone()));
        }
    }
    event
}
