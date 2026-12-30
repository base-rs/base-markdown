// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! The tests of `tests/table.rs` that write a tree that is not normalized (`super`).

#[allow(unused_imports)]
use super::{as_built, built, unsettled};
use crate::support;
use base_markdown::{to_markdown, Document, MarkdownOptions, NodeId, ParseOptions};
use pretty_assertions::assert_eq;
use support::round_trip::{round_trip, Outcome};
use support::session::{edit, normalize_and_commit, Read};

#[test]
fn cell_text_that_would_read_as_an_email_through_an_escaped_pipe_stays_text() {
    use base_markdown::stream::{EventKind, Tag, Target, Text as Value};
    // In a cell, the parser reads `\|` as `|` in an autolink, so text with a `<` before a local
    // part that holds a `|` and an address would read back as an email were its `<` not escaped.
    // A local part that starts with a letter has its `<` escaped anyway, as it could start HTML,
    // but one that starts with other characters has it escaped only before an email (#477).
    fn cell_of<'id>(document: &dyn Read<'id, Text = String>) -> NodeId<'id> {
        document
            .descendants(document.root_id())
            .filter(|&id| {
                matches!(
                    document.node(id).unwrap().kind(),
                    EventKind::Start(Tag::TableCell)
                )
            })
            .last()
            .unwrap()
    }
    for (value, written) in [
        ("<&|@b>", "\\<&\\|@b>"),
        ("<-|@b>", "\\<-\\|@b>"),
        ("<.|.@b>", "\\<.\\|.@b>"),
        ("<9|b@c>", "\\<9\\|b@c>"),
        ("<|@b.c>", "\\<\\|@b.c>"),
    ] {
        for link in [false, true] {
            let document =
                Document::parse("| h |\n| - |\n| x |\n".to_owned(), &ParseOptions::gfm()).unwrap();
            edit(document, |mut document| {
                let cell = cell_of(&document);
                let old = document.children(cell).next().unwrap();
                document.detach(old).unwrap();
                let parent = if link {
                    document
                        .append_child(
                            cell,
                            EventKind::Start(Tag::Link(Target::Resource {
                                destination: Value::Literal("m"),
                                title: None,
                            })),
                        )
                        .unwrap()
                } else {
                    cell
                };
                document
                    .append_child(parent, EventKind::Text(Value::from(value.to_owned())))
                    .unwrap();
                let expected = if link {
                    format!("| h |\n| --- |\n| [{written}](m) |\n")
                } else {
                    format!("| h |\n| --- |\n| {written} |\n")
                };
                // Written as the edits leave it, and normalized once in the session before the round
                // trip.
                assert_eq!(
                    to_markdown(&as_built(document.view())).unwrap(),
                    expected,
                    "{:?}",
                    value
                );
                assert!(
                    matches!(
                        round_trip(
                            normalize_and_commit(document),
                            &MarkdownOptions::default(),
                            true
                        ),
                        Outcome::Pass
                    ),
                    "{:?}",
                    value
                );
            });
        }
    }
    // Such text parsed from escapes and character references is written so too.
    for source in [
        "| <\\|\\@c> |\n|-|\n",
        "| <\\|&amp;@b> |\n|-|\n",
        "| <&amp;\\|@c> |\n|-|\n",
    ] {
        let document = Document::parse(source.to_owned(), &ParseOptions::gfm()).unwrap();
        assert!(
            matches!(
                round_trip(document, &MarkdownOptions::default(), false),
                Outcome::Pass
            ),
            "{:?}",
            source
        );
    }
    // A reference's label is written as it is, so its `<` is not escaped, and in a cell
    // `<mailto:a\|b@c?` in one is an address whose query runs on past the `]` to a `>` after it.
    // Code that holds one is padded there, so the space after its backticks ends the address,
    // and the parser strips the padding; in a paragraph, `<mailto:a@c?` runs on so too.
    for (source, written) in [
        (
            "| h |\n| - |\n| [<mailto:a\\|b@c?] |\n\n[<mailto:a|b@c?]: /u\n",
            "| [<mailto:a\\|b@c?]` > ` |",
        ),
        (
            "[<mailto:a@c?]\n\n[<mailto:a@c?]: /u\n",
            "[<mailto:a@c?]` > `",
        ),
    ] {
        let document = Document::parse(source.to_owned(), &ParseOptions::gfm()).unwrap();
        edit(document, |mut document| {
            let parent = document
                .descendants(document.root_id())
                .filter(|&id| {
                    matches!(
                        document.node(id).unwrap().kind(),
                        EventKind::Start(Tag::TableCell | Tag::Paragraph)
                    )
                })
                .last()
                .unwrap();
            document
                .append_child(
                    parent,
                    EventKind::Code {
                        value: Value::Literal(">"),
                        language: None,
                    },
                )
                .unwrap();
            // Written as the edit leaves it, and normalized once in the session before the round
            // trip.
            let markdown = to_markdown(&as_built(document.view())).unwrap();
            assert!(
                markdown.lines().any(|line| line == written),
                "{:?}",
                markdown
            );
            assert!(
                matches!(
                    round_trip(
                        normalize_and_commit(document),
                        &MarkdownOptions::default(),
                        true
                    ),
                    Outcome::Pass
                ),
                "{:?}",
                markdown
            );
        });
    }
    // A parsed document whose source is that spelling is written so too.
    let document = Document::parse(
        "| h |\n| - |\n| [<mailto:a\\|b@c?]` > ` |\n\n[<mailto:a|b@c?]: /u\n".to_owned(),
        &ParseOptions::gfm(),
    )
    .unwrap();
    assert!(matches!(
        round_trip(document, &MarkdownOptions::default(), false),
        Outcome::Pass
    ));
}

#[test]
fn cells_that_no_spelling_reads_back_as_are_refused() {
    use base_markdown::stream::{EventKind, Reference, Tag, Target, Text as Value};
    // The commit drops the line tabulations that start a cell after its row's first, which the
    // pipe before it takes as whitespace (#403), and makes a full reference in a cell whose label
    // no cell spells a resource (#209), so only a tree that is not normalized holds either, which
    // the writer refuses.
    let options = ParseOptions::gfm();
    fn nth_of<'id>(
        document: &dyn Read<'id, Text = String>,
        n: usize,
        matches: fn(&EventKind<'_>) -> bool,
    ) -> NodeId<'id> {
        document
            .descendants(document.root_id())
            .filter(|&id| matches(document.node(id).unwrap().kind()))
            .nth(n)
            .unwrap()
    }
    let document = Document::parse("a|b\n-|-\n".to_owned(), &options).unwrap();
    let error = edit(document, |mut document| {
        // The text of the second cell.
        let text = nth_of(&document, 1, |kind| matches!(kind, EventKind::Text(_)));
        document.set_text(text, "\u{b}b").unwrap();
        to_markdown(&as_built(document.view())).unwrap_err()
    });
    assert_eq!(error.rule_id, "unwritable-node");
    // The parser here reads one of these labels in a cell in no spelling.
    let mut refused = 0;
    for label in ["a|b", "a\\|b"] {
        let source = format!("| h |\n| - |\n| [x][q] |\n\n[{label}]: /u\n[q]: /q\n");
        let result = edit(
            Document::parse(source, &options).unwrap(),
            |mut document| {
                let link = nth_of(&document, 0, |kind| {
                    matches!(kind, EventKind::Start(Tag::Link(_)))
                });
                let kind = EventKind::Start(Tag::Link(Target::Reference(Box::new(Reference {
                    kind: base_markdown::ReferenceKind::Full,
                    label: Value::from(String::from(label)),
                }))));
                document.set_kind(link, kind).unwrap();
                to_markdown(&as_built(document.view()))
            },
        );
        if crate::markdown::cell_label_binds(label, false, &options) {
            assert!(result.unwrap().contains("[x][a\\"), "{:?}", label);
        } else {
            assert_eq!(
                result.unwrap_err().rule_id,
                "unwritable-node",
                "{:?}",
                label
            );
            refused += 1;
        }
    }
    assert_eq!(refused, 1);
}
