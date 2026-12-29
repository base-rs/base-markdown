// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

#[path = "helpers/markdown_document.rs"]
mod helpers;
mod support;
use helpers::empty;

use base_markdown::stream::Target;
use base_markdown::{
    stream::{EventKind, StreamError, Tag, Text},
    Document, ParseOptions,
};
use support::fixture::{to_markdown, to_markdown_node};
use support::session::{as_built, edit, Read, Tree};
use support::view_unchanged_by_normalize;

#[test]
fn parsed_line_breaks_and_code_preserve_one_terminal_ending() {
    let document = Document::parse(
        "first  \nsecond\\\nthird\n\n```rust ignore\nline\n\n```\n",
        &ParseOptions::default(),
    )
    .unwrap();
    assert_eq!(
        to_markdown(&document).unwrap(),
        "first\\\nsecond\\\nthird\n\n```rust ignore\nline\n\n```\n"
    );
}

#[test]
fn parsed_reference_labels_preserve_authored_spelling() {
    let source = "[label][MiXeD] ![alt][mixed]\n\n[MiXeD]: /url \"Title\"\n\nCall[^MiXeD].\n\n[^MiXeD]: Details.\n";
    let document = Document::parse(source, &ParseOptions::gfm()).unwrap();
    assert_eq!(to_markdown(&document).unwrap(), source);
}

#[test]
fn references_follow_definition_edits_and_removal() {
    let source = "[label][Ref] ![alt][ref]\n\n[REF]: /old \"Old\"\n\n[ref]: /ignored\n";
    for (operation, destination) in [
        (0, "/new\" title=\"Old"),
        (1, "/old\" title=\"New"),
        (2, "/ignored"),
    ] {
        let document = Document::parse(source, &ParseOptions::default()).unwrap();
        let (document, rendered) = edit(document, |mut document| {
            let definition = document
                .descendants(document.root_id())
                .find(|&id| {
                    matches!(
                        document.node(id).unwrap().kind(),
                        EventKind::Definition { .. }
                    )
                })
                .unwrap();
            match operation {
                0 => document
                    .set_kind(
                        definition,
                        EventKind::Definition {
                            label: Text::Literal("REF"),
                            destination: Text::Literal("/new"),
                            title: Some(Text::Literal("Old")),
                        },
                    )
                    .unwrap(),
                1 => document
                    .set_kind(
                        definition,
                        EventKind::Definition {
                            label: Text::Literal("REF"),
                            destination: Text::Literal("/old"),
                            title: Some(Text::Literal("New")),
                        },
                    )
                    .unwrap(),
                _ => document.detach(definition).unwrap(),
            }
            // A reference is a name, so it leads where the first definition of its label now does,
            // and is written as itself.
            let rendered = document.view().html();
            assert!(
                rendered.contains(&format!("<a href=\"{}\">label</a>", destination)),
                "{}",
                rendered
            );
            (document.commit(), rendered)
        });
        assert_eq!(document.html(), rendered);
        let serialized = to_markdown(&document).unwrap();
        assert!(
            serialized.starts_with("[label][Ref] ![alt][ref]\n"),
            "{}",
            serialized
        );
        let reparsed = Document::parse(serialized.as_str(), &ParseOptions::default()).unwrap();
        assert_eq!(reparsed.html(), rendered);
    }
}

#[test]
fn reference_subtrees_include_semantic_resources_without_external_definitions() {
    let document =
        Document::parse("*[label][ref]*\n\n[ref]: /url\n", &ParseOptions::default()).unwrap();
    let paragraph = document
        .root()
        .children()
        .find(|node| matches!(node.kind(), EventKind::Start(Tag::Paragraph { .. })))
        .unwrap();
    assert_eq!(
        to_markdown_node(&document, paragraph, &Default::default()).unwrap(),
        "*[label](/url)*\n"
    );
}

#[test]
fn unmodified_duplicate_definitions_use_the_first_target() {
    let source = "[label][ref]\n\n[REF]: /first\n\n[ref]: /second\n";
    let document = Document::parse(source, &ParseOptions::default()).unwrap();
    assert_eq!(to_markdown(&document).unwrap(), source);
}

/// A built reference is a name too, bound by whatever definition of its label the document has.
#[test]
fn built_references_are_bound_by_the_definitions_of_the_document() {
    use base_markdown::{stream::Reference, ReferenceKind};
    for target in ["/original", "/changed"] {
        let document = empty();
        let document = edit(document, |mut document| {
            let root = document.root_id();
            let paragraph = document
                .append_child(root, EventKind::Start(Tag::Paragraph))
                .unwrap();
            let link = document
                .append_child(
                    paragraph,
                    EventKind::Start(Tag::Link(Target::Reference(Box::new(Reference {
                        kind: ReferenceKind::Full,
                        label: Text::Literal("ref"),
                    })))),
                )
                .unwrap();
            document
                .append_child(link, EventKind::Text(Text::Literal("label")))
                .unwrap();
            assert_eq!(
                document.resolution().node(link).unwrap().destination(),
                None
            );
            // Unbound, it reads back as text, so it is not normalized, but with unbound references,
            // which the default options read, as a reference (`ParseOptions::unbound_references`).
            assert!(view_unchanged_by_normalize(document.view()));
            as_built(document.view(), |mut by_definitions| {
                by_definitions
                    .set_parse_options(ParseOptions {
                        unbound_references: false,
                        ..ParseOptions::default()
                    })
                    .unwrap();
                assert!(!view_unchanged_by_normalize(by_definitions.view()));
            });
            // The line ending the parser puts after a paragraph.
            document
                .append_child(
                    root,
                    EventKind::Separator {
                        value: Text::Literal("\n"),
                        conditional: false,
                    },
                )
                .unwrap();
            document
                .append_child(
                    root,
                    EventKind::Definition {
                        label: Text::Literal("ref"),
                        destination: Text::Literal(target),
                        title: None,
                    },
                )
                .unwrap();
            assert_eq!(
                document.resolution().node(link).unwrap().destination(),
                Some((target, None))
            );
            assert!(view_unchanged_by_normalize(document.view()));
            document.commit()
        });
        let serialized = to_markdown(&document).unwrap();
        assert_eq!(serialized, format!("[label][ref]\n\n[ref]: {}\n", target));
    }
}

/// What a footnote label normalizes to, for an ASCII label: its runs of whitespace as one space,
/// trimmed, and uppercase.
fn identifier(label: &str) -> String {
    label
        .split([' ', '\t', '\r', '\n'])
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_uppercase()
}

/// A label is written as it is, so one that the parser would not read back as itself is rejected
/// wherever it is assigned, with one rule for every label: a definition's, a reference's, and a
/// footnote call's or definition's (#146, #192). A shortcut or collapsed reference's label is its
/// link text, which the parser reads at any size, and a footnote definition's holds no whitespace.
/// The parser counts a tab as the columns it spans, so a label fits when it fits at some column of
/// each of its lines.
#[test]
fn labels_the_parser_cannot_read_are_rejected() {
    use base_markdown::{
        stream::{Reference, StreamError},
        ReferenceKind,
    };
    let document = empty();
    edit(document, |mut document| {
        let root = document.root_id();
        let paragraph = document
            .append_child(root, EventKind::Start(Tag::Paragraph))
            .unwrap();
        let link = document
            .append_child(
                paragraph,
                EventKind::Start(Tag::Link(Target::Resource {
                    destination: Text::Literal("/u"),
                    title: None,
                })),
            )
            .unwrap();
        let footnote = document
            .append_child(
                paragraph,
                EventKind::FootnoteReference {
                    identifier: Text::Literal("1"),
                    label: None,
                },
            )
            .unwrap();
        let definition = document
            .append_child(
                root,
                EventKind::Definition {
                    label: Text::Literal("1"),
                    destination: Text::Literal("/u"),
                    title: None,
                },
            )
            .unwrap();
        let footnote_definition = document
            .append_child(
                root,
                EventKind::Start(Tag::FootnoteDefinition {
                    identifier: Text::Literal("1"),
                    label: None,
                }),
            )
            .unwrap();
        let reference = |kind: ReferenceKind, label: &str| {
            EventKind::Start(Tag::Link(Target::Reference(Box::new(Reference {
                kind,
                label: Text::from(label.to_string()),
            }))))
        };
        let check = |result: Result<(), StreamError>, valid: bool, name: &str| {
            if valid {
                assert!(result.is_ok(), "{:?}: {:?}", name, result);
            } else {
                assert!(
                    matches!(result, Err(StreamError::InvalidValue)),
                    "{:?}: {:?}",
                    name,
                    result
                );
            }
        };
        let a = |count: usize| "a".repeat(count);
        let tabs = |count: usize| "\t".repeat(count);
        // Each label, whether it reads back where its size is limited, as a definition's, a full
        // reference's and a footnote call's, as link text, and as a footnote definition's.
        for (label, limited, text, defined) in [
            (a(1000), true, true, true),
            (format!("{}\n  {}", a(499), a(500)), true, true, false),
            (format!("{}\n  {}", a(500), a(500)), false, true, false),
            (a(1001), false, true, false),
            (format!("{}\\]", a(998)), true, true, true),
            (format!("{}\\\\", a(998)), true, true, true),
            (format!("{}\\]", a(999)), false, true, false),
            // A tab is one byte, as cmark-gfm counts it, wherever it is.
            (format!("{}a", tabs(300)), true, true, false),
            (format!("{}a", tabs(999)), true, true, false),
            (format!("{}a", tabs(1000)), false, true, false),
            (format!("{}\t{}", a(3), a(996)), true, true, false),
            (format!("{}\t{}", a(3), a(997)), false, true, false),
            // The whitespace that starts a line after the first does not count.
            (format!("{0}\n{1}{0}", a(499), tabs(124)), true, true, false),
            // A tab after a backslash is not escaped, and ends the escape, so a bracket after it
            // needs a backslash of its own, which counts.
            ("\\\t]".into(), false, false, false),
            (format!("{}\\\t]", a(997)), false, false, false),
            (format!("{}\\\t\\]", a(996)), true, true, false),
            (format!("{}\\\t\\]", a(997)), false, true, false),
            // Something other than whitespace, and no blank line, carriage return, bracket without a
            // backslash before it or backslash before the closing bracket.
            (String::new(), false, false, false),
            (" \n ".into(), false, false, false),
            ("a b".into(), true, true, false),
            ("a\tb".into(), true, true, false),
            ("a\nb".into(), true, true, false),
            ("a\n".into(), true, true, false),
            ("\na".into(), true, true, false),
            ("a\r\nb".into(), false, false, false),
            ("a\rb".into(), false, false, false),
            ("a\n\nb".into(), false, false, false),
            ("a\n \t\nb".into(), false, false, false),
            ("a]b".into(), false, false, false),
            ("a[b".into(), false, false, false),
            ("a\\[b".into(), true, true, true),
            ("a\\b".into(), true, true, true),
            ("a\\".into(), false, false, false),
            ("a\\\\\\".into(), false, false, false),
            ("a\\\nb".into(), true, true, false),
            // An edited label may contain a line that would start a block.
            // Normalizing gives such a line an indent.
            ("a\n#b".into(), true, true, false),
            ("a\n# b".into(), true, true, false),
            ("a\n   # b".into(), true, true, false),
            ("a\n    # b".into(), true, true, false),
            ("a\n\t# b".into(), true, true, false),
            ("a\n  \t# b".into(), true, true, false),
            ("a\n> b".into(), true, true, false),
            ("a\n```".into(), true, true, false),
            ("a\n```\nb".into(), true, true, false),
            ("a\n~~~ b".into(), true, true, false),
            ("a\n- b".into(), true, true, false),
            ("a\n-".into(), true, true, false),
            ("a\n-\nb".into(), true, true, false),
            ("a\n+ b".into(), true, true, false),
            ("a\n*b".into(), true, true, false),
            ("a\n1. b".into(), true, true, false),
            ("a\n2. b".into(), true, true, false),
            ("a\n===".into(), true, true, false),
            ("a\n===\nb".into(), true, true, false),
            ("a\n***\nb".into(), true, true, false),
            ("a\n<div>\nb".into(), true, true, false),
            ("a\n<!--".into(), true, true, false),
            ("a\n<span>\nb".into(), true, true, false),
        ] {
            check(
                document.set_kind(link, reference(ReferenceKind::Full, &label)),
                limited,
                &label,
            );
            for kind in [ReferenceKind::Collapsed, ReferenceKind::Shortcut] {
                check(
                    document.set_kind(link, reference(kind, &label)),
                    text,
                    &label,
                );
            }
            check(
                document.set_kind(
                    definition,
                    EventKind::Definition {
                        label: Text::from(label.clone()),
                        destination: Text::Literal("/u"),
                        title: None,
                    },
                ),
                limited,
                &label,
            );
            let identifier = identifier(&label);
            check(
                document.set_kind(
                    footnote,
                    EventKind::FootnoteReference {
                        identifier: Text::from(identifier.clone()),
                        label: Some(Text::from(label.clone())),
                    },
                ),
                limited,
                &label,
            );
            check(
                document.set_kind(
                    footnote_definition,
                    EventKind::Start(Tag::FootnoteDefinition {
                        identifier: Text::from(identifier.clone()),
                        label: Some(Text::from(label.clone())),
                    }),
                ),
                defined,
                &label,
            );
        }
        // A footnote's identifier is what its label normalizes to, and without a label, which its
        // identifier is then written as, it is normalized itself.
        for (identifier, label, valid) in [
            ("A", Some("a"), true),
            ("a", Some("a"), false),
            ("A B", Some(" a\n\tb "), true),
            ("A  B", Some("a  b"), false),
            ("B", Some("a"), false),
            ("A", None, true),
            ("A B", None, true),
            ("a", None, false),
            ("A  B", None, false),
            (" A", None, false),
        ] {
            let name = format!("{:?} {:?}", identifier, label);
            let label = label.map(Text::Literal);
            check(
                document.set_kind(
                    footnote,
                    EventKind::FootnoteReference {
                        identifier: Text::Literal(identifier),
                        label: label.clone(),
                    },
                ),
                valid,
                &name,
            );
            // A definition's label holds no whitespace, nor then does its identifier.
            let defined = valid && !identifier.contains(' ');
            check(
                document.set_kind(
                    footnote_definition,
                    EventKind::Start(Tag::FootnoteDefinition {
                        identifier: Text::Literal(identifier),
                        label,
                    }),
                ),
                defined,
                &name,
            );
        }
        // An identifier out of the source's range is reported as such, as is a label.
        for (identifier, label) in [
            (Text::Source(0..99), Some(Text::Literal("a"))),
            (Text::Literal("A"), Some(Text::Source(0..99))),
            (Text::Source(0..99), None),
        ] {
            let kind = EventKind::FootnoteReference {
                identifier: identifier.clone(),
                label: label.clone(),
            };
            assert!(matches!(
                document.set_kind(footnote, kind),
                Err(StreamError::InvalidRange)
            ));
        }
    });
    // A parsed identifier can be longer than its label through case folding.
    let label = "ΐ".repeat(499);
    let source = format!("[^{label}]\n\n[^{label}]: x\n");
    let parsed = Document::parse(source.as_str(), &ParseOptions::default()).unwrap();
    let parsed = edit(parsed, |mut parsed| {
        let call = parsed
            .descendants(parsed.root_id())
            .find(|&id| {
                matches!(
                    parsed.node(id).unwrap().kind(),
                    EventKind::FootnoteReference { .. }
                )
            })
            .unwrap();
        let kind = parsed.node(call).unwrap().kind().clone();
        let EventKind::FootnoteReference { identifier, .. } = &kind else {
            unreachable!("found a call");
        };
        assert!(identifier.resolve(parsed.source()).unwrap().len() > 999);
        parsed.set_kind(call, kind).unwrap();
        parsed.commit()
    });
    assert_eq!(to_markdown(&parsed).unwrap(), source);
}

#[test]
fn detached_nodes_stay_whole_until_the_commit() {
    let document = Document::parse("a\n\n- item\n", &ParseOptions::default()).unwrap();
    edit(document, |mut document| {
        let text = document
            .descendants(document.root_id())
            .find(|&id| matches!(document.node(id).unwrap().kind(), EventKind::Text(_)))
            .unwrap();
        let item = document
            .descendants(document.root_id())
            .find(|&id| {
                matches!(
                    document.node(id).unwrap().kind(),
                    EventKind::Start(Tag::Item { .. })
                )
            })
            .unwrap();
        document.detach(text).unwrap();
        document.detach(item).unwrap();
        // A detached subtree stays whole until the commit, which leaves it behind.
        let view = document.view();
        assert_eq!(view.node(text).unwrap().parent(), None);
        assert_eq!(view.node(item).unwrap().parent(), None);
        assert_eq!(view.descendants(item).count(), 3);
        document.commit();
    });
}

#[test]
fn structured_image_alt_and_link_text_use_their_semantic_content() {
    let source = "![*one* two](/image) ![`code`](/code) ![](/empty) [one *two*](/link) [*emphasis*](/emphasis)";
    let document = Document::parse(source, &ParseOptions::default()).unwrap();
    assert_eq!(to_markdown(&document).unwrap(), "![*one* two](/image) ![`code`](/code) ![](/empty) [one *two*](/link) [*emphasis*](/emphasis)\n");
}

#[test]
fn block_leaves_inside_a_heading_are_rejected() {
    let document = empty();
    edit(document, |mut document| {
        let root = document.root_id();
        let heading = document
            .append_child(root, EventKind::Start(Tag::Heading(1)))
            .unwrap();
        assert!(matches!(
            document.append_child(
                heading,
                EventKind::CodeBlock {
                    value: Text::Literal("code\n"),
                    info: None,
                    fence: None,
                    unclosed: false,
                },
            ),
            Err(StreamError::InvalidNesting)
        ));
    });
}

#[test]
fn table_parts_hold_only_their_own_parts() {
    for chain in [
        &[Tag::Table {
            alignments: Box::new([base_markdown::AlignKind::None]),
        }][..],
        &[
            Tag::Table {
                alignments: Box::new([base_markdown::AlignKind::None]),
            },
            Tag::TableHead,
        ],
        &[
            Tag::Table {
                alignments: Box::new([base_markdown::AlignKind::None]),
            },
            Tag::TableBody,
        ],
        &[
            Tag::Table {
                alignments: Box::new([base_markdown::AlignKind::None]),
            },
            Tag::TableBody,
            Tag::TableRow,
        ],
    ] {
        let document = empty();
        edit(document, |mut document| {
            let mut container = document.root_id();
            for tag in chain {
                container = document
                    .append_child(container, EventKind::Start(tag.clone()))
                    .unwrap();
            }
            assert!(matches!(
                document.append_child(container, EventKind::Text(Text::Literal("unexpected"))),
                Err(StreamError::InvalidNesting)
            ));
        });
    }
    let document = empty();
    edit(document, |mut document| {
        let root = document.root_id();
        let table = document
            .append_child(
                root,
                EventKind::Start(Tag::Table {
                    alignments: Box::new([base_markdown::AlignKind::None]),
                }),
            )
            .unwrap();
        let group = document
            .append_child(table, EventKind::Start(Tag::TableBody))
            .unwrap();
        assert!(matches!(
            document.append_child(group, EventKind::Start(Tag::Paragraph)),
            Err(StreamError::InvalidNesting)
        ));
        // A row directly in a table is rejected too: it is in a head or body.
        assert!(matches!(
            document.append_child(table, EventKind::Start(Tag::TableRow)),
            Err(StreamError::InvalidNesting)
        ));
    });
}

#[test]
fn list_children_must_be_items() {
    let document = empty();
    edit(document, |mut document| {
        let root = document.root_id();
        let list = document
            .append_child(
                root,
                EventKind::Start(Tag::List {
                    start: None,
                    tight: true,
                }),
            )
            .unwrap();
        assert!(matches!(
            document.append_child(list, EventKind::Text(Text::Literal("missing an item"))),
            Err(StreamError::InvalidNesting)
        ));
        // And an item is only ever in a list.
        assert!(matches!(
            document.append_child(
                root,
                EventKind::Start(Tag::Item {
                    checked: None,
                    spread: false
                }),
            ),
            Err(StreamError::InvalidNesting)
        ));
    });
}

#[test]
fn nul_language_normalization_preserves_code_metadata_for_both_producers() {
    let source = "```r\0ust extra &amp;\nx\n```\n";
    for configured in [false, true] {
        let options = ParseOptions {
            html_tag_namespaces: configured,
            ..base_markdown::ParseOptions::commonmark()
        };
        let document = Document::parse(source, &options).unwrap();
        assert_eq!(
            to_markdown(&document).unwrap(),
            "```r�ust extra &\nx\n```\n"
        );
    }
}

#[test]
fn ordered_marker_escaping_uses_markdown_ascii_digits() {
    for (source, expected) in [
        ("١. ordinary", "١. ordinary\n"),
        ("١) ordinary", "١) ordinary\n"),
        ("12. ordinary", "12. ordinary\n"),
    ] {
        let document = Document::parse(source, &ParseOptions::default()).unwrap();
        assert_eq!(to_markdown(&document).unwrap(), expected);
    }
}

#[test]
fn ordered_item_numbers_survive_nested_and_direct_item_serialization() {
    let source = "9. outer\n   1. nested\n   2. nested again\n10. next\n";
    let document = Document::parse(source, &ParseOptions::default()).unwrap();
    assert_eq!(to_markdown(&document).unwrap(), source);
    let list = document.root().first_child().unwrap();
    let second = list.children().nth(1).unwrap();
    assert_eq!(
        to_markdown_node(&document, second, &Default::default()).unwrap(),
        "10. next\n"
    );
    let mut options = base_markdown::MarkdownOptions {
        bullet_ordered: ')',
        ..Default::default()
    };
    assert_eq!(
        to_markdown_node(&document, second, &options).unwrap(),
        "10) next\n"
    );
    options.bullet_ordered = 'x';
    assert!(to_markdown_node(&document, second, &options).is_err());

    let source: String = (9..265)
        .map(|number| format!("{number}. value\n"))
        .collect();
    let document = Document::parse(source.as_str(), &ParseOptions::default()).unwrap();
    assert_eq!(to_markdown(&document).unwrap(), source);
    // Each item is written with its own number, which its source writes.
    let source = "9. value\n".repeat(256);
    let document = Document::parse(source.as_str(), &ParseOptions::default()).unwrap();
    assert_eq!(to_markdown(&document).unwrap(), source);
}
