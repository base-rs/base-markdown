// Released under the MIT License.
// Copyright, 2024, by Bnchi.
// Copyright, 2024, by Titus Wormer.
// Copyright, 2026, by Samuel Williams.

//! The tests of `tests/markdown_serializer_break.rs` that write a tree that is not normalized (`super`).

#[allow(unused_imports)]
use super::{as_built, built, unsettled};
use crate::support;
use base_markdown::markdown::Options;
use base_markdown::stream::{EventKind, Tag};
use base_markdown::{Document, MarkdownOptions};
use pretty_assertions::assert_eq;
use support::fixture::{to_markdown as to, to_markdown_with_options as to_md_with_opts};
use support::fixture::{Break, Node, Paragraph, Text};
use support::session::Read;

#[test]
fn r#break() {
    // Written on its own, a break ends the inline document that holds it, which is written as a
    // paragraph's content, and no paragraph ends in a hard break, so it has no spelling, and
    // normalizing removes it, as at the end of a paragraph (#347).
    let lone = Node::Break(Break { position: None });
    assert_eq!(
        to(&built(&lone)).unwrap_err().rule_id,
        "unwritable-node",
        "should not write a break on its own"
    );
    assert_eq!(to(&lone).unwrap(), "", "should remove a lone break");
    assert_eq!(
        to(&Node::Paragraph(Paragraph {
            children: vec![
                Node::Text(Text {
                    value: "a".into(),
                    position: None
                }),
                Node::Break(Break { position: None }),
                Node::Text(Text {
                    value: "b".into(),
                    position: None
                }),
            ],
            position: None
        }))
        .unwrap(),
        "a\\\nb\n",
        "should support a break"
    );

    // A heading of level 3 to 6 is ATX, one line, so a break in one has no spelling: it can be
    // built, the writer refuses it in a tree that is not normalized, and the commit makes it text
    // of a line ending (`HardBreakToText`), written `&#xA;` (contract 1.2), decided by the
    // maintainer on 2026-12-30.
    let document = Document::parse(String::new(), &Default::default()).unwrap();
    let document = document.edit(MarkdownOptions::default(), |mut editor| {
        let root = editor.root_id();
        let heading = editor
            .append_child(root, EventKind::Start(Tag::Heading(3)))
            .unwrap();
        for kind in [
            EventKind::Text(base_markdown::stream::Text::Literal("a")),
            EventKind::HardBreak,
            EventKind::Text(base_markdown::stream::Text::Literal("b")),
        ] {
            editor.append_child(heading, kind).unwrap();
        }
        editor.commit()
    });
    assert_eq!(
        to(&document).unwrap(),
        "### a&#xA;b\n",
        "should write a break in a heading (atx) as a line ending in text"
    );

    assert_eq!(
        to_md_with_opts(
            &Document::parse("a  \nb\n=\n", &Default::default()).unwrap(),
            &Options::default()
        )
        .unwrap(),
        "a\\\nb\n=\n",
        "should serialize breaks in heading (setext)"
    );
}
