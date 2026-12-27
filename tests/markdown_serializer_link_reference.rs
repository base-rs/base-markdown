// Released under the MIT License.
// Copyright, 2024, by Bnchi.
// Copyright, 2024, by Titus Wormer.
// Copyright, 2026, by Samuel Williams.

mod support;
use support::session::commit_unchanged;

use base_markdown::stream::Target;
use base_markdown::stream::{EventKind, Reference, Tag, Text as EventText};
use base_markdown::{Document, LineWrapping, MarkdownOptions, ParseOptions};
use pretty_assertions::assert_eq;
use support::fixture::rejected;
use support::fixture::to_markdown as to;
use support::fixture::ReplaceChildren;
use support::fixture::{
    canonical, Break, Definition, Emphasis, FootnoteDefinition, FootnoteReference, Fragment,
    Heading, Html, ImageReference, InlineCode, Link, LinkReference, Node, Paragraph, ReferenceKind,
    Root, Text,
};
use support::fixture::{to_markdown, to_markdown_with_options};
use support::unchanged_by_normalize;

#[test]
fn link_reference() {
    // An empty label does not read back as one, so it is rejected (#192).
    assert!(rejected(
        EventKind::Start(Tag::Link(Target::Reference(Box::new(Reference {
            kind: base_markdown::ReferenceKind::Full,
            label: EventText::Literal(""),
        })))),
        true
    ));
    assert_eq!(
        to(&Node::LinkReference(LinkReference {
            children: Vec::new(),
            position: None,
            reference_kind: ReferenceKind::Full,
            identifier: String::from("a"),
            label: None
        }))
        .unwrap(),
        "[][a]\n",
        "should support an `identifier` (nonsensical)"
    );

    assert_eq!(
        to(&Node::LinkReference(LinkReference {
            children: Vec::new(),
            position: None,
            reference_kind: ReferenceKind::Full,
            identifier: String::new(),
            label: Some(String::from("a")),
        }))
        .unwrap(),
        "[][a]\n",
        "should support a `label` (nonsensical)"
    );

    assert_eq!(
        to(&Node::LinkReference(LinkReference {
            children: vec![Node::Text(Text {
                value: String::from("A"),
                position: None
            })],
            position: None,
            reference_kind: ReferenceKind::Shortcut,
            identifier: String::from("A"),
            label: None
        }))
        .unwrap(),
        "[A]\n",
        "should support `reference_type: ReferenceKind::Shortcut`"
    );

    assert_eq!(
        to(&Node::LinkReference(LinkReference {
            children: vec![Node::Text(Text {
                value: String::from("A"),
                position: None
            })],
            position: None,
            reference_kind: ReferenceKind::Collapsed,
            identifier: String::from("A"),
            label: Some("A".into())
        }))
        .unwrap(),
        "[A][]\n",
        "should support `reference_type: ReferenceKind::Collapsed`"
    );

    assert_eq!(
        to(&Node::LinkReference(LinkReference {
            children: vec![Node::Text(Text {
                value: String::from("A"),
                position: None
            })],
            position: None,
            reference_kind: ReferenceKind::Full,
            identifier: String::from("A"),
            label: Some("A".into())
        }))
        .unwrap(),
        "[A][A]\n",
        "should support `reference_type: ReferenceKind::Full`"
    );

    assert_eq!(
        to(&Node::LinkReference(LinkReference {
            children: vec![Node::Text(Text {
                value: String::from("&"),
                position: None
            })],
            position: None,
            reference_kind: ReferenceKind::Full,
            identifier: String::from("&amp;"),
            label: Some("&".into())
        }))
        .unwrap(),
        "[&][&]\n",
        "should prefer label over identifier"
    );

    assert_eq!(
        to(&Node::LinkReference(LinkReference {
            children: vec![Node::Text(Text {
                value: String::from("&"),
                position: None
            })],
            position: None,
            reference_kind: ReferenceKind::Full,
            identifier: String::from("&amp;"),
            label: None
        }))
        .unwrap(),
        "[&][&]\n",
        "should decode `identifier` if w/o `label`"
    );

    assert_eq!(
        to(&Node::Paragraph(Paragraph {
            children: vec![Node::LinkReference(LinkReference {
                position: None,
                label: None,
                children: vec![Node::Text(Text {
                    value: String::from("&a;"),
                    position: None
                })],
                reference_kind: ReferenceKind::Full,
                identifier: String::from("&b;"),
            })],
            position: None
        }))
        .unwrap(),
        "[\\&a;][&b;]\n",
        "should support incorrect character references"
    );

    assert_eq!(
        to(&Node::LinkReference(LinkReference {
            children: vec![],
            position: None,
            reference_kind: ReferenceKind::Full,
            identifier: String::from("a![b](c*d_e[f_g`h<i</j"),
            label: None
        }))
        .unwrap(),
        "[][a!\\[b\\](c*d_e\\[f_g`h<i</j]\n",
        "should not escape unneeded characters in a `reference`"
    );

    assert_eq!(
        to(&Node::LinkReference(LinkReference {
            children: vec![Node::Text(Text {
                value: String::from("+"),
                position: None
            })],
            position: None,
            reference_kind: ReferenceKind::Full,
            identifier: String::from("\\+"),
            label: None
        }))
        .unwrap(),
        "[+][+]\n",
        "should unescape `identifier` if w/o `label`"
    );

    assert_eq!(
        to(&Node::LinkReference(LinkReference {
            children: vec![Node::Text(Text {
                value: String::from("a"),
                position: None
            })],
            position: None,
            reference_kind: ReferenceKind::Collapsed,
            identifier: String::from("a"),
            label: Some("b".to_string())
        }))
        .unwrap(),
        "[a][b]\n",
        "should use `reference_type: ReferenceKind::Full` if the label doesn't match the reference"
    );
}

/// Serializes `document`, normalized, as `expected`, which reads back as the same tree and serializes the same.
fn assert_round_trip(document: Document<String>, options: &ParseOptions, expected: &str) {
    let document = support::normalized(document);
    let markdown = to_markdown(&document).unwrap();
    assert_eq!(markdown, expected);
    let reparsed = support::normalized(Document::parse(markdown.clone(), options).unwrap());
    assert_eq!(canonical(&reparsed), canonical(&document), "{markdown:?}");
    assert_eq!(to_markdown(&reparsed).unwrap(), markdown, "{markdown:?}");
}

/// The default options, but with references read by their definitions, as the fixtures are
/// (`ParseOptions::unbound_references`).
fn by_definitions() -> ParseOptions {
    ParseOptions {
        unbound_references: false,
        ..ParseOptions::default()
    }
}

/// `document`, a fixture, read by its definitions, round-trips as `expected`, and with
/// `ParseOptions::unbound_references` as `unbound`, or has no spelling where that is `None`.
fn by_definitions_and_unbound(document: Document<String>, expected: &str, unbound: Option<&str>) {
    // The options are set in a session, whose commit normalizes the copy, as each case did.
    let mut editor = document.clone().edit(MarkdownOptions::default());
    editor.set_parse_options(ParseOptions::default()).unwrap();
    let unbound_document = editor.commit();
    match unbound {
        Some(unbound) => assert_round_trip(unbound_document, &ParseOptions::default(), unbound),
        None => {
            let error = to_markdown(&unbound_document).unwrap_err();
            assert_eq!(error.rule_id, "unwritable-node", "{expected:?}");
        }
    }
    assert_round_trip(document, &by_definitions(), expected);
}

fn text(value: &str) -> Node {
    Node::Text(Text {
        value: value.to_string(),
        position: None,
    })
}

fn definition(identifier: &str) -> Node {
    Node::Definition(Definition {
        position: None,
        url: String::from("/u"),
        title: None,
        identifier: identifier.to_string(),
        label: None,
    })
}

#[test]
fn reference_before_colon_round_trip() {
    for (source, expected) in [
        // A shortcut or footnote reference that starts a paragraph would read as a definition's
        // label before `:` (#122).
        ("[r]\\://a.b\n\n[r]: /u", "[r]\\://a.b\n\n[r]: /u\n"),
        ("[r]\\: x\n\n[r]: /u", "[r]\\: x\n\n[r]: /u\n"),
        ("[r]\\::x\n\n[r]: /u", "[r]\\::x\n\n[r]: /u\n"),
        ("[*r*]\\:x\n\n[*r*]: /u", "[*r*]\\:x\n\n[*r*]: /u\n"),
        ("[a\\]b]\\:x\n\n[a\\]b]: /u", "[a\\]b]\\:x\n\n[a\\]b]: /u\n"),
        // `[^1]:` always starts a footnote definition.
        ("[^1]\\: x\n\n[^1]: n", "[^1]\\: x\n\n[^1]: n\n"),
        ("[^1]\\:x\n\n[^1]: n", "[^1]\\:x\n\n[^1]: n\n"),
        ("[^1]\\: a b\n\n[^1]: n", "[^1]\\: a b\n\n[^1]: n\n"),
        // The destination or title can come from later children.
        (
            "[r]\\: <https://a.b>\n\n[r]: /u",
            "[r]\\: <https://a.b>\n\n[r]: /u\n",
        ),
        ("[r]\\: `x`\n\n[r]: /u", "[r]\\: `x`\n\n[r]: /u\n"),
        ("[r]\\: [a](u)\n\n[r]: /u", "[r]\\: [a](u)\n\n[r]: /u\n"),
        ("[r]\\: x [a](u)\n\n[r]: /u", "[r]: x [a](u)\n\n[r]: /u\n"),
        ("[r]\\: x \"t\"\n\n[r]: /u", "[r]\\: x \"t\"\n\n[r]: /u\n"),
        ("[r]\\:\nx\n\n[r]: /u", "[r]\\:\nx\n\n[r]: /u\n"),
        ("[r]\\: x\ny\n\n[r]: /u", "[r]\\: x\ny\n\n[r]: /u\n"),
        ("[r]\\: <a\n\n[r]: /u", "[r]\\: \\<a\n\n[r]: /u\n"),
        // A `[r]:` without a destination, followed on its line only by a title, is not a definition,
        // so it is written as it is.
        ("[r]\\: a b\n\n[r]: /u", "[r]: a b\n\n[r]: /u\n"),
        ("[r]\\: x \"t\" y\n\n[r]: /u", "[r]: x \"t\" y\n\n[r]: /u\n"),
        ("[r]\\: x *\"t\"*\n\n[r]: /u", "[r]: x *\"t\"*\n\n[r]: /u\n"),
        ("[r]\\:\n\n[r]: /u", "[r]:\n\n[r]: /u\n"),
        ("[r]\\: a)\n\n[r]: /u", "[r]: a)\n\n[r]: /u\n"),
        ("- [r]\\: a b\n\n[r]: /u", "- [r]: a b\n\n[r]: /u\n"),
        // Indentation is not written, and containers start a line.
        ("   [r]\\:x\n\n[r]: /u", "[r]\\:x\n\n[r]: /u\n"),
        ("- [r]\\:x\n\n[r]: /u", "- [r]\\:x\n\n[r]: /u\n"),
        ("> [r]\\:x\n\n[r]: /u", "> [r]\\:x\n\n[r]: /u\n"),
        ("[^1]: [r]\\:x\n\n[r]: /u", "[^1]: [r]\\:x\n\n[r]: /u\n"),
        (
            "[^1]: a\n\n    [r]\\:x\n\n[r]: /u",
            "[^1]: a\n\n    [r]\\:x\n\n[r]: /u\n",
        ),
        // Definitions are taken from the start of a setext heading's content too.
        ("[r]\\:x\nb\n===\n\n[r]: /u", "[r]\\:x\nb\n=\n\n[r]: /u\n"),
        // A task marker is written before the item's content, so a paragraph that starts with one
        // cannot start with a definition.
        ("- [ ] [r]\\:x\n\n[r]: /u", "- [ ] [r]:x\n\n[r]: /u\n"),
        ("- [ ] [r]: /u\n\n[r]: /u", "- [ ] [r]: /u\n\n[r]: /u\n"),
        ("- [ ] [r]: <u>\n\n[r]: /u", "- [ ] [r]: <u>\n\n[r]: /u\n"),
        ("- [x] [^1]: x\n\n[^1]: n", "- [x] [^1]: x\n\n[^1]: n\n"),
        // A footnote definition interrupts a paragraph, so a footnote reference starting any line
        // is escaped before `:`, after a soft or hard break, also in a container or attention.
        ("a\n[^1]\\: u\n\n[^1]: n", "a\n[^1]\\: u\n\n[^1]: n\n"),
        ("a\\\n[^1]\\: u\n\n[^1]: n", "a\\\n[^1]\\: u\n\n[^1]: n\n"),
        ("a  \n[^1]\\: u\n\n[^1]: n", "a\\\n[^1]\\: u\n\n[^1]: n\n"),
        ("> a\n[^1]\\: u\n\n[^1]: n", "> a\n> [^1]\\: u\n\n[^1]: n\n"),
        (
            "- a\n  [^1]\\: x\n\n[^1]: n",
            "- a\n  [^1]\\: x\n\n[^1]: n\n",
        ),
        (
            "- [ ] a\n  [^1]\\: x\n\n[^1]: n",
            "- [ ] a\n  [^1]\\: x\n\n[^1]: n\n",
        ),
        ("*a\n[^1]\\: x*\n\n[^1]: n", "*a\n[^1]\\: x*\n\n[^1]: n\n"),
        ("a&#xA;[^1]\\: x\n\n[^1]: n", "a&#xA;[^1]: x\n\n[^1]: n\n"),
        (
            "a\n[^a\\]b]\\: x\n\n[^a\\]b]: n",
            "a\n[^a\\]b]\\: x\n\n[^a\\]b]: n\n",
        ),
        // Not at the start of a line, in a table cell, where line endings are references, or with a
        // label that a footnote definition cannot have, it is written as it is.
        ("a\nb [^1]\\: x\n\n[^1]: n", "a\nb [^1]: x\n\n[^1]: n\n"),
        ("a\n[^1] \\: x\n\n[^1]: n", "a\n[^1] : x\n\n[^1]: n\n"),
        (
            "| a |\n| - |\n| b<br>[^1]\\: x |\n\n[^1]: n",
            "| a |\n| --- |\n| b<br>[^1]: x |\n\n[^1]: n\n",
        ),
        ("a\n[^ 1]\\: x\n\n[^1]: n", "a\n[^ 1]: x\n\n[^1]: n\n"),
        // At the start of a paragraph, such a label can still start a link definition.
        ("[^ 1]\\: x\n\n[^1]: n", "[^ 1]\\: x\n\n[^1]: n\n"),
        ("[^ 1]\\: a b\n\n[^1]: n", "[^ 1]: a b\n\n[^1]: n\n"),
        // Only the start of a paragraph can hold a definition.
        (
            "[r]\\:x\n[s]\\:y\n\n[r]: /u\n[s]: /v",
            "[r]\\:x\n[s]:y\n\n[r]: /u\n\n[s]: /v\n",
        ),
        ("a\n[r]\\:x\n\n[r]: /u", "a\n[r]:x\n\n[r]: /u\n"),
        ("x [r]\\:x\n\n[r]: /u", "x [r]:x\n\n[r]: /u\n"),
        ("*[r]*\\:x\n\n[r]: /u", "*[r]*:x\n\n[r]: /u\n"),
        ("# [r]\\:x\n\n[r]: /u", "# [r]:x\n\n[r]: /u\n"),
        (
            "| a |\n| - |\n| [r]\\:x |\n\n[r]: /u",
            "| a |\n| --- |\n| [r]:x |\n\n[r]: /u\n",
        ),
        // A definition's label is followed by `:` directly, and is one label.
        ("[r] \\:x\n\n[r]: /u", "[r] :x\n\n[r]: /u\n"),
        ("[r][]\\:x\n\n[r]: /u", "[r][]:x\n\n[r]: /u\n"),
        ("[t][r]\\:x\n\n[r]: /u", "[t][r]:x\n\n[r]: /u\n"),
        ("![r]\\:x\n\n[r]: /u", "![r]:x\n\n[r]: /u\n"),
        ("[a](u)\\:x", "[a](u):x\n"),
    ] {
        for options in [ParseOptions::default(), ParseOptions::gfm()] {
            let document = Document::parse(source.to_string(), &options).unwrap();
            assert_round_trip(document, &options, expected);
        }
    }
    // Text brackets at the start of a line are escaped already. With
    // `ParseOptions::unbound_references`, the brackets are a reference that no definition binds,
    // which is escaped before `:` as a bound one is.
    for (options, expected) in [
        (ParseOptions::gfm(), "\\[r]:x\n"),
        (ParseOptions::default(), "[r]\\:x\n"),
    ] {
        let document = Document::parse("[r]\\:x".to_string(), &options).unwrap();
        assert_round_trip(document, &options, expected);
    }
}

#[test]
fn reference_before_colon_tree_round_trip() {
    let shortcut = Node::LinkReference(LinkReference {
        children: vec![text("r")],
        position: None,
        reference_kind: ReferenceKind::Shortcut,
        identifier: String::from("r"),
        label: None,
    });
    let footnote = Node::FootnoteReference(FootnoteReference {
        position: None,
        identifier: String::from("1"),
        label: None,
    });
    let footnote_definition = Node::FootnoteDefinition(FootnoteDefinition {
        children: vec![Node::Paragraph(Paragraph {
            children: vec![text("n")],
            position: None,
        })],
        position: None,
        identifier: String::from("1"),
        label: None,
    });
    // Phrasing directly in the document is written as a paragraph.
    assert_eq!(
        to(&Node::Fragment(Fragment {
            children: vec![shortcut.clone(), text(":x")],
        }))
        .unwrap(),
        "[r]\\:x\n"
    );
    assert_eq!(
        to(&Node::Fragment(Fragment {
            children: vec![shortcut.clone(), text(": a b")],
        }))
        .unwrap(),
        "[r]: a b\n"
    );
    for (tree, expected) in [
        (
            vec![
                Node::Paragraph(Paragraph {
                    children: vec![shortcut.clone(), text("://a.b")],
                    position: None,
                }),
                definition("r"),
            ],
            "[r]\\://a.b\n\n[r]: /u\n",
        ),
        (
            vec![
                Node::Paragraph(Paragraph {
                    children: vec![shortcut.clone(), text(": a b")],
                    position: None,
                }),
                definition("r"),
            ],
            "[r]: a b\n\n[r]: /u\n",
        ),
        (
            vec![
                Node::Heading(Heading {
                    children: vec![shortcut.clone(), text(":a\nb")],
                    position: None,
                    depth: 2,
                }),
                definition("r"),
            ],
            "## [r]:a&#xA;b\n\n[r]: /u\n",
        ),
        (
            vec![
                Node::Paragraph(Paragraph {
                    children: vec![footnote.clone(), text(": x")],
                    position: None,
                }),
                footnote_definition.clone(),
            ],
            "[^1]\\: x\n\n[^1]: n\n",
        ),
        (
            vec![
                Node::Paragraph(Paragraph {
                    children: vec![text("a\n"), footnote.clone(), text(": x")],
                    position: None,
                }),
                footnote_definition.clone(),
            ],
            "a&#xA;[^1]: x\n\n[^1]: n\n",
        ),
        (
            vec![
                Node::Paragraph(Paragraph {
                    children: vec![
                        text("a"),
                        Node::Break(Break { position: None }),
                        footnote.clone(),
                        text(": x"),
                    ],
                    position: None,
                }),
                footnote_definition.clone(),
            ],
            "a\\\n[^1]\\: x\n\n[^1]: n\n",
        ),
    ] {
        let tree = Node::Root(Root {
            children: tree,
            position: None,
        });
        assert_round_trip(tree.document(), &ParseOptions::default(), expected);
    }
}

fn shortcut(label: &str) -> Node {
    Node::LinkReference(LinkReference {
        children: vec![text(label)],
        position: None,
        reference_kind: ReferenceKind::Shortcut,
        identifier: label.to_string(),
        label: None,
    })
}

fn root(children: Vec<Node>) -> Document<String> {
    Node::Root(Root {
        children,
        position: None,
    })
    .document()
}

/// A label on several lines in a container is what the parser read, without the container
/// prefixes on its lines, which are written again before them, so it is written as authored and
/// does not grow. In a block quote it is written as a reference rather than a link (#146).
#[test]
fn multiline_labels_in_containers_round_trip() {
    for (source, expected) in [
        ("1. [ r\n] u\n\n[r]: /u", "1. [ r\n   ] u\n\n[r]: /u\n"),
        ("1. [ r\n   ] u\n\n[r]: /u", "1. [ r\n   ] u\n\n[r]: /u\n"),
        ("- [a\n  b]\n\n[a b]: /u", "- [a\n  b]\n\n[a b]: /u\n"),
        (
            "- [a][r\n      s]\n\n[r s]: /u",
            "- [a][r\n      s]\n\n[r s]: /u\n",
        ),
        // The item takes two of the tab's columns; the label keeps the other two.
        (
            "- [a][r\n\ts]\n\n[r s]: /u",
            "- [a][r\n    s]\n\n[r s]: /u\n",
        ),
        (
            "- ![a][r\n  s]\n\n[r s]: /u",
            "- ![a][r\n  s]\n\n[r s]: /u\n",
        ),
        (
            "1. [a\n   b][ r\n   ] u\n\n[r]: /u",
            "1. [a\n   b][ r\n   ] u\n\n[r]: /u\n",
        ),
        (
            "- - [a][r\n    s]\n\n[r s]: /u",
            "- - [a][r\n    s]\n\n[r s]: /u\n",
        ),
        (
            "[^1]: [a][r\n    s]\n\n[r s]: /u",
            "[^1]: [a][r\n    s]\n\n[r s]: /u\n",
        ),
        ("> [a][r\n> s]\n\n[r s]: /u", "> [a][r\n> s]\n\n[r s]: /u\n"),
        ("> [r\n> s]\n\n[r s]: /u", "> [r\n> s]\n\n[r s]: /u\n"),
        // The paragraph's span is the reference's.
        ("[r s]: /u\n\n> [a][r\n> s]", "[r s]: /u\n\n> [a][r\n> s]\n"),
        ("> [a][r\ns]\n\n[r s]: /u", "> [a][r\n> s]\n\n[r s]: /u\n"),
        // The quote takes one of the tab's three columns; the label keeps the other two.
        (
            ">\t[a][r\n>\ts]\n\n[r s]: /u",
            "> [a][r\n>   s]\n\n[r s]: /u\n",
        ),
        (
            "> > ![a][r\n> > s]\n\n[r s]: /u",
            "> > ![a][r\n> > s]\n\n[r s]: /u\n",
        ),
        (
            "- > [a][r\n  >   s]\n\n[r s]: /u",
            "- > [a][r\n  >   s]\n\n[r s]: /u\n",
        ),
        ("> [^1\n> ]\n\n[^1]: n", "> [^1\n> ]\n\n[^1]: n\n"),
        // Outside a container, a label is written as authored.
        (
            "[a][r\n      s]\n\n[r s]: /u",
            "[a][r\n      s]\n\n[r s]: /u\n",
        ),
    ] {
        for options in [ParseOptions::default(), ParseOptions::gfm()] {
            let document = Document::parse(source.to_string(), &options).unwrap();
            assert_round_trip(document, &options, expected);
        }
    }
}

/// Set the inferred label of the first link in `document` back, in a session, whose commit
/// normalizes the document, and return the document and the label.
fn set_label_back(document: Document<String>) -> (Document<String>, String) {
    use base_markdown::stream::{EventKind, Reference, Tag, Text as Value};
    let link = document
        .descendants(document.root())
        .find(|&id| {
            matches!(
                document.node(id).unwrap().kind,
                EventKind::Start(Tag::Link { .. })
            )
        })
        .expect("the reference is read");
    let EventKind::Start(Tag::Link(Target::Reference(reference))) =
        document.node(link).unwrap().kind.clone()
    else {
        panic!("a reference has its reference");
    };
    let Reference { kind, label } = *reference;
    let label = label.resolve(document.source()).unwrap().to_string();
    let mut editor = document.edit(MarkdownOptions::default());
    support::fixture::set_reference(&mut editor, link, kind, Value::from(label.clone())).unwrap();
    (editor.commit(), label)
}

/// The label of a parsed reference in a block quote is what the parser read, without the `>`
/// prefixes of the lines it continues on, so one the parser read at its limit of 999 bytes can be
/// set back as it is (#146).
#[test]
fn parsed_labels_in_block_quotes_can_be_set_back() {
    for depth in 1..=3 {
        let prefix = "> ".repeat(depth);
        let source = format!(
            "{prefix}[x][{}\n{prefix}{}]\n\n[{}\n{}]: /u",
            "a".repeat(500),
            "b".repeat(499),
            "a".repeat(500),
            "b".repeat(499),
        );
        let document = Document::parse(source.clone(), &ParseOptions::default()).unwrap();
        let (document, label) = set_label_back(document);
        assert_eq!(label, format!("{}\n{}", "a".repeat(500), "b".repeat(499)));
        assert_round_trip(document, &ParseOptions::default(), &format!("{source}\n"));
    }
    // Spread over many lines, the prefixes alone would pass the limit.
    let source = format!(
        "> [x][{}]\n\n[{}]: /u",
        vec!["a"; 400].join("\n> "),
        vec!["a"; 400].join(" ")
    );
    let document = Document::parse(source.clone(), &ParseOptions::default()).unwrap();
    let (document, label) = set_label_back(document);
    assert_eq!(label, vec!["a"; 400].join("\n"));
    assert_round_trip(document, &ParseOptions::default(), &format!("{source}\n"));
}

/// A shortcut reference followed by a node that starts with `[` would read back as one full
/// reference with what follows as its label, so it is written collapsed (#146).
#[test]
fn shortcut_references_before_a_bracket_round_trip() {
    let link = Node::Link(Link {
        children: vec![text("a")],
        position: None,
        url: String::from("/l"),
        title: None,
    });
    let footnote = Node::FootnoteReference(FootnoteReference {
        position: None,
        identifier: String::from("1"),
        label: None,
    });
    let footnote_definition = Node::FootnoteDefinition(FootnoteDefinition {
        children: vec![Node::Paragraph(Paragraph {
            children: vec![text("n")],
            position: None,
        })],
        position: None,
        identifier: String::from("1"),
        label: None,
    });
    let image = Node::ImageReference(ImageReference {
        position: None,
        alt: String::from("r"),
        reference_kind: ReferenceKind::Shortcut,
        identifier: String::from("r"),
        label: None,
    });
    for (children, expected) in [
        (
            vec![shortcut("r"), shortcut("r"), text(": /u")],
            "[r][][r]: /u\n\n[r]: /u\n\n[s]: /u\n",
        ),
        (
            vec![shortcut("r"), shortcut("s")],
            "[r][][s]\n\n[r]: /u\n\n[s]: /u\n",
        ),
        (
            vec![shortcut("r"), shortcut("s"), shortcut("r")],
            "[r][][s][][r]\n\n[r]: /u\n\n[s]: /u\n",
        ),
        (
            vec![shortcut("r"), link],
            "[r][][a](/l)\n\n[r]: /u\n\n[s]: /u\n",
        ),
        (
            vec![shortcut("r"), footnote.clone()],
            "[r][][^1]\n\n[r]: /u\n\n[s]: /u\n\n[^1]: n\n",
        ),
        (
            vec![image, shortcut("r")],
            "![r][][r]\n\n[r]: /u\n\n[s]: /u\n",
        ),
        // Text escapes its `[`, and other nodes start with something else.
        (
            vec![shortcut("r"), text("[s]")],
            "[r]\\[s]\n\n[r]: /u\n\n[s]: /u\n",
        ),
        // A footnote call reads as the text of a full reference to a label after it that binds,
        // as on GitHub (#373), so the text of a link after one is spelled otherwise.
        (
            vec![footnote.clone(), link_to("r", "/l")],
            "[^1][&#114;](/l)\n\n[r]: /u\n\n[s]: /u\n\n[^1]: n\n",
        ),
        (
            vec![footnote.clone(), link_to("-", "/l")],
            "[^1][&#45;](/l)\n\n[r]: /u\n\n[s]: /u\n\n[-]: /v\n\n[^1]: n\n",
        ),
        (
            vec![footnote.clone(), link_to("s", "/l")],
            "[^1][&#115;](/l)\n\n[r]: /u\n\n[s]: /u\n\n[^1]: n\n",
        ),
        (
            vec![footnote.clone(), link_to("x", "/l")],
            "[^1][x](/l)\n\n[r]: /u\n\n[s]: /u\n\n[^1]: n\n",
        ),
    ] {
        let mut tree = vec![Node::Paragraph(Paragraph {
            children,
            position: None,
        })];
        tree.extend([definition("r"), definition("s")]);
        if expected.contains("[-]: /v") {
            tree.push(Node::Definition(Definition {
                position: None,
                url: String::from("/v"),
                title: None,
                identifier: String::from("-"),
                label: None,
            }));
        }
        if expected.contains("[^1]: n") {
            tree.push(footnote_definition.clone());
        }
        // With unbound references, a footnote call before a link makes it a full reference,
        // whatever its text.
        let unbound = (!expected.starts_with("[^1][")).then_some(expected);
        by_definitions_and_unbound(root(tree), expected, unbound);
    }
    // A shortcut reference, whose text is its label, has no other spelling after a footnote call.
    let tree = root(vec![
        Node::Paragraph(Paragraph {
            children: vec![footnote, shortcut("r")],
            position: None,
        }),
        definition("r"),
        footnote_definition,
    ]);
    let error = to_markdown(&tree).unwrap_err();
    assert_eq!(error.rule_id, "unwritable-node");
}

/// A footnote call reads as the text of a full reference to a label after it that binds (#373),
/// so the text of a link after one is spelled otherwise where it binds as written, with an escape
/// or a hexadecimal reference written as a decimal one, or a character as one, as checked to read
/// back. A link whose text is no label is written as it is, and one whose text binds however it is
/// spelled, such as text that is only HTML, is refused. With
/// `ParseOptions::unbound_references`, every label makes one, so a link there is written only
/// where a spelling of its text is no label, as one too long to be.
#[test]
fn links_after_footnote_calls_spell_their_text_otherwise() {
    let footnote = Node::FootnoteReference(FootnoteReference {
        position: None,
        identifier: String::from("1"),
        label: None,
    });
    let tree = |child: Node, labels: &[&str]| {
        let mut children = vec![Node::Paragraph(Paragraph {
            children: vec![footnote.clone(), child],
            position: None,
        })];
        children.extend(labels.iter().map(|label| {
            Node::Definition(Definition {
                position: None,
                url: String::from("/v"),
                title: None,
                identifier: label.to_string(),
                label: Some(label.to_string()),
            })
        }));
        children.push(Node::FootnoteDefinition(FootnoteDefinition {
            children: vec![Node::Paragraph(Paragraph {
                children: vec![text("n")],
                position: None,
            })],
            position: None,
            identifier: String::from("1"),
            label: None,
        }));
        root(children)
    };
    let long = "r".repeat(1000);
    let long_expected = format!("[^1][{long}](/l)\n\n[^1]: n\n");
    // With unbound references, a label as long as the parser reads, which a reference to it makes,
    // is spelled longer.
    let long_unbound = format!("[^1][&#114;{}](/l)\n\n[^1]: n\n", &long[1..]);
    for (child, labels, expected) in [
        (
            link_to("*", "/l"),
            &["\\*"][..],
            "[^1][&#42;](/l)\n\n[\\*]: /v\n\n[^1]: n\n",
        ),
        (
            link_to("\r", "/l"),
            &["&#xD;"][..],
            "[^1][&#13;](/l)\n\n[&#xD;]: /v\n\n[^1]: n\n",
        ),
        (link_to(&long, "/l"), &[][..], long_expected.as_str()),
    ] {
        // With unbound references, a footnote call before a link makes it a full reference,
        // whatever its text.
        let unbound = (expected == long_expected).then_some(long_unbound.as_str());
        by_definitions_and_unbound(tree(child, labels), expected, unbound);
    }
    let link = |children: Vec<Node>| {
        Node::Link(Link {
            children,
            position: None,
            url: String::from("/l"),
            title: None,
        })
    };
    let emphasis = link(vec![Node::Emphasis(Emphasis {
        children: vec![text("r")],
        position: None,
    })]);
    for (child, labels, expected) in [
        // A line ending in text is written `&#xA;`, which a label keeps, so this binds neither
        // (#609).
        (
            link_to("r\ns", "/l"),
            &["r\ns", "&#114;\ns"][..],
            "[^1][r&#xA;s](/l)\n\n[r\ns]: /v\n\n[&#114;\ns]: /v\n\n[^1]: n\n",
        ),
        // Code spans are written with longer runs of backticks, of each size until one reads
        // back as the same code.
        (
            link(vec![Node::InlineCode(InlineCode {
                value: String::from("a`b"),
                position: None,
                lang: None,
            })]),
            &["``a`b``"][..],
            "[^1][```a`b```](/l)\n\n[``a`b``]: /v\n\n[^1]: n\n",
        ),
        // A hard break is written with two spaces.
        (
            link(vec![
                text("a"),
                Node::Break(Break { position: None }),
                text("b"),
            ]),
            &["a\\\nb"][..],
            "[^1][a  \nb](/l)\n\n[a\\\nb]: /v\n\n[^1]: n\n",
        ),
        // Within emphasis.
        (
            emphasis,
            &["*r*"][..],
            "[^1][*&#114;*](/l)\n\n[*r*]: /v\n\n[^1]: n\n",
        ),
    ] {
        by_definitions_and_unbound(tree(child, labels), expected, None);
    }
    // HTML alone has no other spelling.
    let html = link(vec![Node::Html(Html {
        value: String::from("<b>"),
        position: None,
    })]);
    let error = to_markdown(&tree(html, &["<b>"])).unwrap_err();
    assert_eq!(error.rule_id, "unwritable-node");
}

fn link_to(value: &str, url: &str) -> Node {
    Node::Link(Link {
        children: vec![text(value)],
        position: None,
        url: String::from(url),
        title: None,
    })
}

/// The `:` after a reference that starts a paragraph, or a footnote reference that starts a line,
/// was escaped when inline HTML wrote it (#146). Inline HTML is now one HTML construct (#193), so
/// no node but text can write it, and those values are rejected where they are assigned.
#[test]
fn reference_before_colon_from_other_nodes_reads_back() {
    for value in [": /u", ": a b", ":x"] {
        assert!(rejected(
            EventKind::Html {
                value: EventText::Literal(value),
                block: false,
            },
            true
        ));
    }
}

/// A label is read up to 999 bytes, so a longer one cannot be written, and it is rejected where
/// it is assigned (#146). One of 999 bytes as written round-trips.
#[test]
fn labels_up_to_the_parser_limit_round_trip() {
    for label in [
        "a".repeat(999),
        format!("{}\nb", "a".repeat(998)),
        format!("{}\\]", "a".repeat(997)),
    ] {
        let source = format!("[{label}] x\n\n[{label}]: /u");
        let document = Document::parse(source, &ParseOptions::default()).unwrap();
        let expected = format!("[{label}] x\n\n[{label}]: /u\n");
        assert_round_trip(document, &ParseOptions::default(), &expected);
    }
    let source = format!("[^{0}] x\n\n[^{0}]: n", "a".repeat(999));
    let document = Document::parse(source.clone(), &ParseOptions::default()).unwrap();
    assert_round_trip(document, &ParseOptions::default(), &format!("{source}\n"));
}

#[test]
fn shortcut_labels_longer_than_a_full_label_round_trip() {
    use base_markdown::stream::{EventKind, Text as Value};
    // The parser reads a shortcut or collapsed label at any size, but not a full one.
    let tabs = "\t".repeat(1000);
    for form in ["", "[]"] {
        let source = format!("[a{tabs}b]{form} x\n\n[a b]: /u");
        // The serializer writes one whose text matches its label as it is.
        let document = Document::parse(source.clone(), &ParseOptions::default()).unwrap();
        assert_eq!(to_markdown(&document).unwrap(), format!("{source}\n"));
        assert!(!unchanged_by_normalize(&document));
        // Normalizing cannot tell whether the text will match, as that depends on how the
        // serializer writes it, so it makes one that could not be written full a resource.
        assert_round_trip(
            document,
            &ParseOptions::default(),
            &format!("[a{tabs}b](/u) x\n\n[a b]: /u\n"),
        );
        // Once its text no longer spells its label, it has no spelling as a shortcut or
        // collapsed reference, and cannot be written full either, so the serializer refuses it
        // (#211), and normalizing makes it a resource.
        let document = Document::parse(source, &ParseOptions::default()).unwrap();
        let text = document
            .descendants(document.root())
            .find(|&id| matches!(document.node(id).unwrap().kind, EventKind::Text(_)))
            .unwrap();
        let mut editor = document.edit(MarkdownOptions::default());
        editor
            .set_kind(text, EventKind::Text(Value::Literal("c")))
            .unwrap();
        // The writer meets the reference, which normalizing makes a resource, in a copy of the
        // tree, and the round trip the committed document, which it normalizes first, as the
        // commit does.
        assert_eq!(
            to_markdown(&support::session::as_built(editor.view()))
                .unwrap_err()
                .rule_id,
            "unwritable-node"
        );
        let document = editor.commit();
        assert_round_trip(
            document,
            &ParseOptions::default(),
            "[c](/u) x\n\n[a b]: /u\n",
        );
    }
    // An image is made a resource the same way.
    let source = format!("![a{tabs}b] x\n\n[a b]: /u");
    let document = Document::parse(source, &ParseOptions::default()).unwrap();
    assert!(!unchanged_by_normalize(&document));
    assert_round_trip(
        document,
        &ParseOptions::default(),
        &format!("![a{tabs}b](/u) x\n\n[a b]: /u\n"),
    );
    // One left unbound, by an edit that is not normalized, reads back as text however it is
    // written, so it is written as a full reference, which the parser does not read as one.
    let source = format!("[a{tabs}b] x\n\n[a b]: /u");
    let document = Document::parse(source.clone(), &by_definitions()).unwrap();
    let definition = document.children(document.root()).last().unwrap();
    let mut editor = document.edit(MarkdownOptions::default());
    editor.detach(definition).unwrap();
    // The writer meets the unbound reference, which normalizing makes text, in a copy of the tree.
    assert_eq!(
        to_markdown(&support::session::as_built(editor.view())).unwrap(),
        format!("[a{tabs}b][a{tabs}b] x\n")
    );
    // With `ParseOptions::unbound_references`, a reference reads back unbound only where
    // its label is one, so it has no spelling, and normalizing makes it text.
    let document = Document::parse(source, &ParseOptions::default()).unwrap();
    let definition = document.children(document.root()).last().unwrap();
    let mut editor = document.edit(MarkdownOptions::default());
    editor.detach(definition).unwrap();
    // The writer and `normalize` meet the unbound reference in a copy of the tree, and the round
    // trip the committed document, which it normalizes first, as the commit does.
    let built = support::session::as_built(editor.view());
    assert_eq!(to_markdown(&built).unwrap_err().rule_id, "unwritable-node");
    assert!(!unchanged_by_normalize(&built));
    let document = editor.commit();
    assert_round_trip(
        document,
        &ParseOptions::default(),
        &format!("\\[a{tabs}b] x\n"),
    );
}

/// `source` parsed with `options`, normalized and written with `markdown`, after checking that the
/// output reads back as the same tree, references of the same kinds, unwrapped under
/// `LineWrapping::Unwrap`, and is written again as it is.
fn written(source: &str, options: &ParseOptions, markdown: &MarkdownOptions) -> String {
    let document = support::normalized(Document::parse(source.to_string(), options).unwrap());
    let output = to_markdown_with_options(&document, markdown).unwrap();
    let reparsed = support::normalized(Document::parse(output.clone(), options).unwrap());
    let expected = if markdown.line_wrapping == LineWrapping::Unwrap {
        support::round_trip::unwrapped(&document)
    } else {
        document
    };
    assert_eq!(
        canonical(&reparsed),
        canonical(&expected),
        "{source:?}: {output:?}"
    );
    assert_eq!(
        to_markdown_with_options(&reparsed, markdown).unwrap(),
        output,
        "{source:?}"
    );
    output
}

/// A shortcut or collapsed reference takes its label from its text as written, so the writer
/// writes its text so that it reads back as the text and is the label once normalized, with
/// whitespace collapsed and case folded (#211). Where its own spelling of the text escapes what
/// the label does not, spells a character as a reference or a marker otherwise, it writes the
/// label as authored, which reads back as the text, as the source of a parsed reference shows.
#[test]
fn shortcut_text_is_written_as_its_label() {
    for (source, expected) in [
        ("[a*b]\n\n[a*b]: /u\n", "[a*b]\n\n[a*b]: /u\n"),
        ("[a<b]\n\n[a<b]: /u\n", "[a<b]\n\n[a<b]: /u\n"),
        ("[a&b]\n\n[a&b]: /u\n", "[a&b]\n\n[a&b]: /u\n"),
        (
            "[PR \\#51] x\n\n[PR \\#51]: /u\n",
            "[PR \\#51] x\n\n[PR \\#51]: /u\n",
        ),
        ("[_a_]\n\n[_a_]: /u\n", "[_a_]\n\n[_a_]: /u\n"),
        (
            "[RFC&nbsp;9111][]\n\n[RFC&nbsp;9111]: /u\n",
            "[RFC&nbsp;9111][]\n\n[RFC&nbsp;9111]: /u\n",
        ),
        ("![a*b] x\n\n[a*b]: /u\n", "![a*b] x\n\n[a*b]: /u\n"),
        ("[a*b][] x\n\n[a*b]: /u\n", "[a*b][] x\n\n[a*b]: /u\n"),
        // Whitespace that the writer's spelling would change is kept.
        ("[a\n  b]\n\n[a b]: /u\n", "[a\n  b]\n\n[a b]: /u\n"),
        // The tab that the quote takes part of is written as the spaces the label keeps.
        ("> [a\n>\tb]\n\n[a b]: /u\n", "> [a\n>   b]\n\n[a b]: /u\n"),
        // Normalizing unwraps the emphasis in the link's text, as it is in emphasis, which the
        // label still reads back as, through the image it is in too.
        ("*[*a*]*\n\n[*a*]: /u\n", "*[*a*]*\n\n[*a*]: /u\n"),
        (
            "*![x [*a*]](u)*\n\n[*a*]: /u\n",
            "*![x [*a*]](u)*\n\n[*a*]: /u\n",
        ),
        (
            "| h |\n| - |\n| [a*b] |\n\n[a*b]: /u\n",
            "| h |\n| --- |\n| [a*b] |\n\n[a*b]: /u\n",
        ),
        // In an ATX heading, which is one line, the code's line ending is written as a space.
        (
            "[a*`b\nc`]\n===\n\n[a*`b c`]: /u\n",
            "# [a*`b c`]\n\n[a*`b c`]: /u\n",
        ),
        // Written `[^b]`, the text reads as a footnote call's label before a `:` that starts a
        // line, as a footnote definition, so the `:` is escaped (#280).
        (
            "u\n    [^b]:\n\n[a]: u\n    [^b]: #\n",
            "u\n[^b]\\:\n\n[a]: u\n    [^b]: #\n",
        ),
    ] {
        let markdown = MarkdownOptions::default();
        assert_eq!(written(source, &by_definitions(), &markdown), expected);
        // With `ParseOptions::unbound_references`, `[^b]` is a footnote call, so the last
        // is written otherwise, but reads back all the same.
        for options in [
            ParseOptions::default(),
            ParseOptions::gfm(),
            ParseOptions::commonmark(),
        ] {
            written(source, &options, &markdown);
        }
        let unwrap = MarkdownOptions {
            line_wrapping: LineWrapping::Unwrap,
            ..MarkdownOptions::default()
        };
        written(source, &ParseOptions::default(), &unwrap);
    }
}

/// The round trip is defined after normalizing what is read back (contract 3.3): a shortcut or
/// collapsed reference in attention of its kind, whose text normalizing unwraps, is written with
/// its label as authored, which read back without normalizing renders the nesting again, and
/// normalized is the tree. Only the markup's nesting differs, not what it shows, for bound and
/// unbound references alike.
#[test]
fn shortcut_text_written_as_authored_reads_back_nested_until_normalized() {
    let tags = |html: &str| {
        ["<em>", "</em>", "<strong>", "</strong>", "<del>", "</del>"]
            .iter()
            .fold(html.to_owned(), |html, tag| html.replace(tag, ""))
    };
    for (marker, tag) in [("*", "em"), ("**", "strong"), ("~~", "del")] {
        for collapsed in ["", "[]"] {
            for bound in [false, true] {
                let reference = format!("[q {marker}z{marker}]{collapsed}");
                let line = format!("{marker}a {reference} b{marker}");
                let source = if bound {
                    format!("{line}\n\n[q {marker}z{marker}]: /u\n")
                } else {
                    format!("{line}\n")
                };
                // Unbound, the reference is a reference only under `unbound_references`.
                let presets = if bound {
                    vec![
                        ParseOptions::default(),
                        ParseOptions::gfm(),
                        ParseOptions::commonmark(),
                    ]
                } else {
                    vec![ParseOptions::default()]
                };
                for options in presets {
                    // CommonMark reads no strikethrough.
                    if marker == "~~" && options.strikethrough == base_markdown::Strikethrough::Off
                    {
                        continue;
                    }
                    let (open, close) = if bound {
                        (String::from("<a href=\"/u\">"), "</a>")
                    } else {
                        (
                            String::from("["),
                            if collapsed.is_empty() { "]" } else { "][]" },
                        )
                    };
                    let document =
                        support::normalized(Document::parse(source.clone(), &options).unwrap());
                    let normalized = support::round_trip::html(&document);
                    assert_eq!(
                        normalized,
                        format!("<p><{tag}>a {open}q z{close} b</{tag}></p>"),
                        "{source:?}"
                    );
                    let output = to_markdown(&document).unwrap();
                    assert_eq!(output.lines().next(), Some(line.as_str()), "{source:?}");
                    // Read back without normalizing, it renders the nesting of its source.
                    let reparsed = Document::parse(output.clone(), &options).unwrap();
                    let raw = support::round_trip::html(&reparsed);
                    assert_eq!(
                        raw,
                        format!("<p><{tag}>a {open}q <{tag}>z</{tag}>{close} b</{tag}></p>"),
                        "{source:?}"
                    );
                    assert_eq!(tags(&raw), tags(&normalized), "{source:?}");
                    // Normalized, it is the tree.
                    let reparsed = support::normalized(reparsed);
                    assert_eq!(canonical(&reparsed), canonical(&document), "{source:?}");
                    assert_eq!(
                        support::round_trip::html(&reparsed),
                        normalized,
                        "{source:?}"
                    );
                }
            }
        }
    }
}

/// A label holds a code span, an autolink or HTML that it does not close where what follows
/// it in its source closes none: code after it is delimited with a run of another size, and
/// text writes its backticks and `>` as character references, so that the rest of the block
/// closes none either (#211).
#[test]
fn shortcut_text_that_leaves_code_or_html_open() {
    for (source, expected) in [
        (
            "[a\\\\`b] ``c`` &#96; d\n\n[a\\\\`b]: /u\n",
            "[a\\\\`b] ``c`` &#x60; d\n\n[a\\\\`b]: /u\n",
        ),
        // Of the sizes the code holds and those it may not take, the first free one.
        (
            "[a\\\\`b] ```c``d```\n\n[a\\\\`b]: /u\n",
            "[a\\\\`b] ```c``d```\n\n[a\\\\`b]: /u\n",
        ),
        (
            "[<!--] -\\-> b\n\n[<!--]: /u\n",
            "[<!--] --&#x3E; b\n\n[<!--]: /u\n",
        ),
        (
            "[<http://a] b\\>\n\n[<http://a]: /u\n",
            "[<http://a] b&#x3E;\n\n[<http://a]: /u\n",
        ),
        // An autolink or HTML that the label closes, or that a scan of its text ends, leaves
        // nothing open.
        (
            "[<b> *] `c` >\n\n[<b> *]: /u\n",
            "[<b> *] `c` >\n\n[<b> *]: /u\n",
        ),
        // HTML after it that is written as it is closes no comment, and no autolink that a
        // space ends.
        ("[<!--] <b>\n\n[<!--]: /u\n", "[<!--] <b>\n\n[<!--]: /u\n"),
        (
            "[<!--] x [<!--] <b>\n\n[<!--]: /u\n",
            "[<!--] x [<!--] <b>\n\n[<!--]: /u\n",
        ),
        (
            "[<http://a] <b>\n\n[<http://a]: /u\n",
            "[<http://a] <b>\n\n[<http://a]: /u\n",
        ),
    ] {
        assert_eq!(
            written(
                source,
                &ParseOptions::default(),
                &MarkdownOptions::default()
            ),
            expected
        );
    }
}

/// What the writer writes as it is after a label that leaves something open, as another label,
/// can still close it, and the reference then has no spelling (#211).
#[test]
fn shortcut_text_closed_by_a_later_label_is_unwritable() {
    use base_markdown::stream::{EventKind, Reference, Tag, Text as Value};
    for (source, label) in [
        ("[a\\\\`b] [c][d]\n\n[a\\\\`b]: /u\n[d]: /d\n", "d`e"),
        ("[<http://a][][c][d]\n\n[<http://a]: /u\n[d]: /d\n", "e>"),
    ] {
        let document = Document::parse(source.to_string(), &ParseOptions::default()).unwrap();
        let link = document
            .descendants(document.root())
            .filter(|&id| {
                matches!(
                    document.node(id).unwrap().kind,
                    EventKind::Start(Tag::Link(_))
                )
            })
            .nth(1)
            .unwrap();
        let root = document.root();
        let mut editor = document.edit(MarkdownOptions::default());
        editor
            .set_kind(
                link,
                EventKind::Start(Tag::Link(Target::Reference(Box::new(Reference {
                    kind: base_markdown::ReferenceKind::Full,
                    label: Value::from(String::from(label)),
                })))),
            )
            .unwrap();
        editor
            .append_child(
                root,
                EventKind::Definition {
                    label: Value::from(String::from(label)),
                    destination: Value::Literal("/e"),
                    title: None,
                },
            )
            .unwrap();
        // The commit normalizes the tree before it is written.
        let document = editor.commit();
        let error = to_markdown(&document).unwrap_err();
        assert!(
            support::round_trip::refuses_reference_text(&document, &error),
            "{:?}: {}",
            source,
            error
        );
    }
}

/// An edit can leave a shortcut or collapsed reference's text without a spelling that is its
/// label, as `[b]` binds as `b` and `[]` is no link, and the writer then refuses it rather than
/// write a full reference, which reads back as another tree (#211). An unbound one reads back as
/// text whatever it is written as, and is written full, but with
/// `ParseOptions::unbound_references`, where it reads back as a reference, it is refused too.
#[test]
fn shortcut_whose_text_an_edit_changed_is_unwritable() {
    use base_markdown::stream::{EventKind, Tag, Text as Value};
    // The first link, or the first text in one.
    let first = |document: &Document<String>, text: bool| {
        let link = document
            .descendants(document.root())
            .find(|&id| {
                matches!(
                    document.node(id).unwrap().kind,
                    EventKind::Start(Tag::Link(_))
                )
            })
            .unwrap();
        if text {
            document.children(link).next().unwrap()
        } else {
            link
        }
    };
    for (source, child) in [
        ("[A]\n\n[A]: /q\n", EventKind::Text(Value::Literal("B"))),
        ("[X][]\n\n[X]: /r\n", EventKind::Text(Value::Literal("B"))),
        (
            "| h |\n| - |\n| [A] |\n\n[A]: /q\n",
            EventKind::Text(Value::Literal("B")),
        ),
        // A label with a backtick and no code, and one whose code an edit gave a run of its
        // delimiter's size.
        ("[a`b]\n\n[a`b]: /q\n", EventKind::Text(Value::Literal("B"))),
        (
            "[`a`]\n\n[`a`]: /q\n",
            EventKind::Code {
                value: Value::Literal("x`y"),
                language: None,
            },
        ),
        // Written with the code's value, `[`b`]`, it would read back as `b`.
        (
            "[`a`]\n\n[`a`]: /q\n",
            EventKind::Code {
                value: Value::Literal("b"),
                language: None,
            },
        ),
    ] {
        let document = Document::parse(source.to_string(), &ParseOptions::default()).unwrap();
        let text = first(&document, true);
        let mut editor = document.edit(MarkdownOptions::default());
        editor.set_kind(text, child).unwrap();
        // The commit normalizes the tree before it is written.
        let document = editor.commit();
        let error = to_markdown(&document).unwrap_err();
        assert!(support::round_trip::refuses_reference_text(
            &document, &error
        ));
    }
    // A label with a backtick and no code, after whose text an edit put code.
    let document =
        Document::parse("[a`b]\n\n[a`b]: /q\n".to_string(), &ParseOptions::default()).unwrap();
    let link = first(&document, false);
    let mut editor = document.edit(MarkdownOptions::default());
    editor
        .append_child(
            link,
            EventKind::Code {
                value: Value::Literal("c"),
                language: None,
            },
        )
        .unwrap();
    // The writer meets the tree as the edit left it in a copy of it, here and below, as
    // normalizing would make the reference a resource.
    let document = support::session::as_built(editor.view());
    let error = to_markdown(&document).unwrap_err();
    assert!(support::round_trip::refuses_reference_text(
        &document, &error
    ));
    // A label with code that an edit followed with other text.
    let document = Document::parse(
        "[`a` x]\n\n[`a` x]: /q\n".to_string(),
        &ParseOptions::default(),
    )
    .unwrap();
    let link = first(&document, false);
    let text = document.children(link).nth(1).unwrap();
    let mut editor = document.edit(MarkdownOptions::default());
    editor
        .set_kind(text, EventKind::Text(Value::Literal(" y")))
        .unwrap();
    let document = support::session::as_built(editor.view());
    let error = to_markdown(&document).unwrap_err();
    assert!(support::round_trip::refuses_reference_text(
        &document, &error
    ));
    // A shortcut reference with no text.
    let document =
        Document::parse("[a] b\n\n[a]: /u\n".to_string(), &ParseOptions::default()).unwrap();
    let text = first(&document, true);
    let mut editor = document.edit(MarkdownOptions::default());
    editor.detach(text).unwrap();
    // The commit normalizes the tree before it is written.
    let document = editor.commit();
    let error = to_markdown(&document).unwrap_err();
    assert!(support::round_trip::refuses_reference_text(
        &document, &error
    ));
    // A footnote definition that binds what follows `^` would make `[^b]` a call. With
    // `ParseOptions::unbound_references`, it is one already.
    let document = Document::parse(
        "[^b] x\n\n[a]: u\n    [^b]: #\n".to_string(),
        &by_definitions(),
    )
    .unwrap();
    let root = document.root();
    let mut editor = document.edit(MarkdownOptions::default());
    let footnote = editor
        .append_child(
            root,
            EventKind::Start(Tag::FootnoteDefinition {
                identifier: Value::Literal("B"),
                label: None,
            }),
        )
        .unwrap();
    editor
        .append_child(footnote, EventKind::Start(Tag::Paragraph))
        .unwrap();
    let document = support::session::as_built(editor.view());
    let error = to_markdown(&document).unwrap_err();
    assert!(support::round_trip::refuses_reference_text(
        &document, &error
    ));
    // Unbound, it reads back as text, but with unbound references as a reference, which has no
    // spelling, as a bound one has none.
    for options in [by_definitions(), ParseOptions::default()] {
        let document = Document::parse("[a] b\n\n[a]: /u\n".to_string(), &options).unwrap();
        let definition = document
            .descendants(document.root())
            .find(|&id| {
                matches!(
                    document.node(id).unwrap().kind,
                    EventKind::Definition { .. }
                )
            })
            .unwrap();
        let text = first(&document, true);
        let link = first(&document, false);
        let mut editor = document.edit(MarkdownOptions::default());
        editor.detach(definition).unwrap();
        editor
            .set_kind(text, EventKind::Text(Value::Literal("c")))
            .unwrap();
        assert!(editor.resolution().destination(link).is_none());
        // The writer meets the unbound reference, which normalizing makes text, in a copy of the
        // tree.
        let document = support::session::as_built(editor.view());
        if options.unbound_references {
            let error = to_markdown(&document).unwrap_err();
            assert!(support::round_trip::refuses_reference_text(
                &document, &error
            ));
        } else {
            assert_eq!(to_markdown(&document).unwrap(), "[c][a] b\n");
        }
    }
}

/// Under `LineWrapping::Unwrap`, the label's line endings are written as spaces, as the text's
/// are, and a reference whose unwrapped text has no spelling that is its label, as where an
/// encoded line ending becomes a space, is written full, as contract 3.3 allows.
#[test]
fn shortcut_text_under_unwrap() {
    let unwrap = MarkdownOptions {
        line_wrapping: LineWrapping::Unwrap,
        ..MarkdownOptions::default()
    };
    assert_eq!(
        written(
            "[a*b\nc]\n\n[a*b c]: /u\n",
            &ParseOptions::default(),
            &unwrap
        ),
        "[a*b c]\n\n[a*b c]: /u\n"
    );
    // A line ending in code is part of it.
    assert_eq!(
        written(
            "[`a\nb` *]\n\n[`a b` *]: /u\n",
            &ParseOptions::default(),
            &unwrap
        ),
        "[`a b` *]\n\n[`a b` *]: /u\n"
    );
    // A hard break stays.
    assert_eq!(
        written(
            "[a*  \nb][]\n\n[a* b]: /u\n",
            &ParseOptions::default(),
            &unwrap
        ),
        "[a*  \nb][]\n\n[a* b]: /u\n"
    );
    for (source, expected) in [
        (
            "[a&#xA;b]\n\n[a&#xA;b]: /u\n",
            "[a b][a&#xA;b]\n\n[a&#xA;b]: /u\n",
        ),
        // In an ATX heading, the label's line ending is written as a space.
        (
            "[a\nb&#xA;]\n===\n\n[a\nb&#xA;]: /u\n",
            "# [a b ][a b&#xA;]\n\n[a\nb&#xA;]: /u\n",
        ),
    ] {
        let document = support::normalized(
            Document::parse(source.to_string(), &ParseOptions::default()).unwrap(),
        );
        assert_eq!(
            to_markdown_with_options(&document, &unwrap).unwrap(),
            expected
        );
    }
}

/// Under `LineWrapping::Unwrap`, a spelling reads back as the text as the writer writes it: each
/// text value unwrapped on its own, and each soft break a space, so spaces before a soft break
/// stay. And a reference is written full only where unwrapping is what took its spelling, as the
/// label spells the text as it is; one whose text an edit left without a spelling either way is
/// refused, as under `LineWrapping::Preserve` (#211).
#[test]
fn shortcut_text_under_unwrap_is_the_text_as_written() {
    use base_markdown::stream::{EventKind, Tag};
    let unwrap = MarkdownOptions {
        line_wrapping: LineWrapping::Unwrap,
        ..MarkdownOptions::default()
    };
    let options = ParseOptions::default();
    // The text `a ` before the soft break is `a  b` unwrapped, which the label reads back as.
    assert_eq!(
        written("[a&#x20;\nb]\n\n[a&#x20; b]: /u\n", &options, &unwrap),
        "[a&#x20; b]\n\n[a&#x20; b]: /u\n"
    );
    // What unwrapping joins on the line after a hard break, `+ b`, would start a list there, so
    // that line is indented.
    assert_eq!(
        written("[a\\\n+\nb]\n\n[a\\\n+\nb]: /u\n", &options, &unwrap),
        "[a\\\n    + b]\n\n[a\\\n    +\nb]: /u\n"
    );
    // A line ending after a tab and spaces is a hard break, as two spaces end the line (#401),
    // which only a setext heading holds, so the heading stays one.
    assert_eq!(
        written("[x\t  \n][]\n===\n\n[x\t  \n]: /u\n", &options, &unwrap),
        "[x\t  \n][]\n===\n\n[x\t  \n]: /u\n"
    );
    // After a tab and one space, it is a soft break, which an ATX heading writes as a space.
    assert_eq!(
        written("[x\t \n][]\n===\n\n[x\t \n]: /u\n", &options, &unwrap),
        "# [x ][]\n\n[x\t \n]: /u\n"
    );
    // The first link's first text, edited to `value`, or its children, to `markdown`.
    let edited = |source: &str, value: Option<&str>, markdown: &str| {
        let document = Document::parse(source.to_string(), &options).unwrap();
        let link = document
            .descendants(document.root())
            .find(|&id| {
                matches!(
                    document.node(id).unwrap().kind,
                    EventKind::Start(Tag::Link(_))
                )
            })
            .unwrap();
        let text = document.children(link).next().unwrap();
        let children: Vec<_> = document.children(link).collect();
        let mut editor = document.edit(MarkdownOptions::default());
        if let Some(value) = value {
            editor.set_text(text, value.to_string()).unwrap();
        } else {
            for child in children {
                editor.detach(child).unwrap();
            }
            editor.replace_children(link, markdown).unwrap();
        }
        // The commit normalizes, as the closure did.
        editor.commit()
    };
    // `x  `, a soft break and `a` are `x   a` unwrapped, which its own spelling is a spelling of
    // `x a`, while the label reads back as `x a`.
    let document = edited("[x\na]\n\n[x a]: /u\n", Some("x  "), "");
    let output = to_markdown_with_options(&document, &unwrap).unwrap();
    assert_eq!(output, "[x   a]\n\n[x a]: /u\n");
    let reparsed = support::normalized(Document::parse(output, &options).unwrap());
    assert_eq!(
        canonical(&reparsed),
        canonical(&support::round_trip::unwrapped(&document))
    );
    let error = to_markdown(&document).unwrap_err();
    assert!(support::round_trip::refuses_reference_text(
        &document, &error
    ));
    // No spelling with or without unwrapping.
    for (source, markdown) in [
        ("[a]\n\n[a]: /x\n", "a\n \t b"),
        ("[a b]\n\n[a b]: /u\n", "a\nc"),
    ] {
        let document = edited(source, None, markdown);
        for options in [&unwrap, &MarkdownOptions::default()] {
            let error = to_markdown_with_options(&document, options).unwrap_err();
            assert!(
                support::round_trip::refuses_reference_text(&document, &error),
                "{:?}",
                markdown
            );
        }
    }
}

/// Code after a label that leaves a long backtick run open is delimited by the smallest size that
/// neither it nor the label holds a run of, which is no longer than the delimiter it has in its
/// source, so writing it does not grow it by the label's run, as taking a size above every
/// label's would, here about 180 times (#211).
#[test]
fn code_after_a_long_open_run_keeps_its_size() {
    let label = format!("a*`x{}b", "`".repeat(990));
    let source = format!(
        "[{label}] {}\n\n[{label}]: /u\n",
        " ```a``b```".repeat(200),
        label = label
    );
    let output = written(
        &source,
        &ParseOptions::default(),
        &MarkdownOptions::default(),
    );
    assert!(output.contains(" ```a``b```"), "{:?}", &output[..1100]);
    assert!(
        output.len() <= source.len() + 16,
        "{} {}",
        output.len(),
        source.len()
    );
}

/// A label that leaves HTML or an autolink open is checked against the rest of its block only
/// for the backtick runs that it leaves open too, not those it closes itself as code, so a code
/// span after it may hold one of their size (#211).
#[test]
fn shortcut_text_that_closes_its_own_code() {
    for source in [
        "[<x y=\" `a`] `` b`c ``\n\n[<x y=\" `a`]: /u\n",
        "> *a [|` `Σ_<!--] b*?> [\t\\]`` a`b ``]\n\n[|` `Σ_<!--]: /u\n",
        "![l [\\#<x y=\"<b>``x`` ][] m](/i) <http://q.r> [k:`v`&#96;`` a`b ``]\n\n[\\#<x y=\"<b>``x`` ]: /u\n[w]: /w\n",
        // A run in HTML in the label is no code delimiter, so the one after it is left open.
        "[<b title=\"`\">x`y] z\n\n[<b title=\"`\">x`y]: /u\n",
        // Nor is one in an autolink.
        "[<http://a.b/`> c`d] z\n\n[<http://a.b/`> c`d]: /u\n",
    ] {
        for options in [ParseOptions::default(), ParseOptions::gfm()] {
            written(source, &options, &MarkdownOptions::default());
        }
    }
    // That run is left open, so a code span after it is delimited apart from it.
    assert_eq!(
        written(
            "[<b title=\"`\">x`y] `` z ``\n\n[<b title=\"`\">x`y]: /u\n",
            &ParseOptions::default(),
            &MarkdownOptions::default()
        ),
        "[<b title=\"`\">x`y] ``z``\n\n[<b title=\"`\">x`y]: /u\n"
    );
    // Code that an edit gives a run of its size has no delimiter that keeps the run open.
    let document = Document::parse(
        "[<b title=\"`\">x`y] ``z``\n\n[<b title=\"`\">x`y]: /u\n",
        &ParseOptions::default(),
    )
    .unwrap();
    let code = document
        .descendants(document.root())
        .find(|&id| matches!(document.node(id).unwrap().kind, EventKind::Code { .. }))
        .unwrap();
    let mut editor = document.edit(MarkdownOptions::default());
    editor
        .set_kind(
            code,
            EventKind::Code {
                value: EventText::Literal("a`b"),
                language: None,
            },
        )
        .unwrap();
    // The commit normalizes the tree before it is written.
    let document = editor.commit();
    let error = to_markdown(&document).unwrap_err();
    assert!(support::round_trip::refuses_reference_text(
        &document, &error
    ));
}

/// An edit that leaves the text a spelling of the label once normalized keeps the reference
/// writable: the writer's own spelling where only case or whitespace differs, and the label with
/// its code written from the text's where only the code's whitespace differs (#211).
#[test]
fn shortcut_whose_text_an_edit_respelled_keeps_its_kind() {
    use base_markdown::stream::{EventKind, Tag, Text as Value};
    for (source, value, expected) in [
        (
            "[a]\n\n[a]: /u\n",
            EventKind::Text(Value::Literal("A")),
            "[A]\n\n[a]: /u\n",
        ),
        (
            "[`` `a ``]\n\n[`` `a ``]: /u\n",
            EventKind::Code {
                value: Value::Literal("`a "),
                language: None,
            },
            "[`` `a  ``]\n\n[`` `a ``]: /u\n",
        ),
        (
            // In a cell, `\|` is a pipe in the label too (#209).
            "| h |\n| - |\n| [`a\\|b c`] |\n\n[`a|b c`]: /u\n",
            EventKind::Code {
                value: Value::Literal("a|b  c"),
                language: None,
            },
            "| h |\n| --- |\n| [`a\\|b  c`] |\n\n[`a|b c`]: /u\n",
        ),
    ] {
        let document = Document::parse(source.to_string(), &ParseOptions::default()).unwrap();
        let link = document
            .descendants(document.root())
            .find(|&id| {
                matches!(
                    document.node(id).unwrap().kind,
                    EventKind::Start(Tag::Link(_))
                )
            })
            .unwrap();
        let child = document.children(link).next().unwrap();
        let mut editor = document.edit(MarkdownOptions::default());
        editor.set_kind(child, value).unwrap();
        // The round trip normalizes first, as the commit does.
        let document = editor.commit();
        assert_round_trip(document, &ParseOptions::default(), expected);
    }
}

/// A shortcut or collapsed reference whose label starts with `^`, which only a definition written
/// as another's continuation line gives, is written with its label as its text, `[^b]`, though the
/// writer's own spelling escapes the `^` (#215): with footnotes, `[^b]` reads as a footnote call
/// only where a footnote definition binds it, which none written does here, so it reads back as
/// the same reference, and written full, as `[\^b][^b]`, it would read back as another kind
/// (#388). With `ParseOptions::unbound_references`, `[^b]` is a footnote call whatever the
/// definitions, before `[]` too, so it is written as one, and the `[]` after it is text.
#[test]
fn shortcut_text_that_starts_with_a_caret_keeps_its_kind() {
    use support::round_trip::{round_trip, Outcome};
    let definitions = "\n\n[a]: /a\n    [^b]: /u\n";
    let mut without_footnotes = ParseOptions::gfm();
    without_footnotes.footnote = false;
    for (body, expected) in [
        ("[^b]", "[^b]"),
        ("[^b][]", "[^b][]"),
        ("x[^b][]", "x[^b][]"),
        ("[^b][][]", "[^b][]\\[]"),
        ("*[^b]* [^b][]", "*[^b]* [^b][]"),
        ("> [^b]", "> [^b]"),
        ("# [^b]", "# [^b]"),
        ("| h |\n| - |\n| [^b] |", "| h |\n| --- |\n| [^b] |"),
    ] {
        let source = format!("{}{}", body, definitions);
        let unbound = expected.replace("[^b][]", "[^b]\\[]");
        for options in [
            ParseOptions::gfm(),
            by_definitions(),
            ParseOptions::default(),
            ParseOptions::commonmark(),
            without_footnotes.clone(),
        ] {
            let expected = if options.unbound_references {
                unbound.as_str()
            } else {
                expected
            };
            let document = support::normalized(Document::parse(source.clone(), &options).unwrap());
            for markdown in [
                MarkdownOptions::default(),
                MarkdownOptions {
                    line_wrapping: LineWrapping::Unwrap,
                    ..MarkdownOptions::default()
                },
                MarkdownOptions {
                    resource_link: true,
                    ..MarkdownOptions::default()
                },
            ] {
                let output = to_markdown_with_options(&document, &markdown).unwrap();
                if options.table || !body.starts_with('|') {
                    // The body is written so under every option; without footnotes, `[^b]: /u` is a
                    // definition of its own, written apart.
                    assert!(
                        output.starts_with(&format!("{}\n\n[a]: /a\n", expected)),
                        "{:?} {:?}",
                        source,
                        output
                    );
                }
                assert!(
                    matches!(
                        round_trip(document.clone(), &markdown, false),
                        Outcome::Pass
                    ),
                    "{:?} {:?}",
                    source,
                    output
                );
            }
        }
    }
}

/// A label in a table cell is written with each `|` escaped, as one would split the cell, so it
/// binds there only as the dialect reads an escaped pipe in a cell: the parser here, as cmark-gfm,
/// takes the escape out of the cell first. The writer asks the parser which, and refuses a label
/// that no cell spells rather than write one that reads back as another, or as text (#209).
#[test]
fn labels_with_pipes_in_cells_bind_or_are_refused() {
    use base_markdown::stream::{EventKind, Reference, Tag, Text as Value};
    let options = ParseOptions::gfm();
    // Whether the parser takes the escape out of a cell before reading a label in it.
    let decodes = base_markdown::to_html_with_options(
        "| h |\n| - |\n| [x][a\\|b] |\n\n[a|b]: /u\n",
        &base_markdown::Options::gfm(),
    )
    .contains("<a href");
    // Whether `\\|` ends a cell, as an escaped backslash before a pipe that ends it.
    let splits = base_markdown::to_html_with_options(
        "| h | i |\n| - | - |\n| a\\\\|b |\n",
        &base_markdown::Options::gfm(),
    )
    .contains("<td>b</td>");
    for (label, footnote) in [
        ("a|b", false),
        ("a|b", true),
        ("a\\|b", false),
        ("a\\|b", true),
    ] {
        let source = if footnote {
            format!("| h |\n| - |\n| x [^q] |\n\n[^{label}]: n\n[^q]: q\n")
        } else {
            format!("| h |\n| - |\n| [x][q] |\n\n[{label}]: /u\n[q]: /q\n")
        };
        let document = Document::parse(source, &options).unwrap();
        let id = document
            .descendants(document.root())
            .find(|&id| {
                matches!(
                    document.node(id).unwrap().kind,
                    EventKind::Start(Tag::Link(_)) | EventKind::FootnoteReference { .. }
                )
            })
            .unwrap();
        let kind = if footnote {
            EventKind::FootnoteReference {
                identifier: Value::from(label.to_uppercase()),
                label: Some(Value::from(String::from(label))),
            }
        } else {
            EventKind::Start(Tag::Link(Target::Reference(Box::new(Reference {
                kind: base_markdown::ReferenceKind::Full,
                label: Value::from(String::from(label)),
            }))))
        };
        let mut editor = document.edit(MarkdownOptions::default());
        editor.set_kind(id, kind).unwrap();
        // The commit normalizes the tree before it is written.
        let document = editor.commit();
        // A label that holds an escaped pipe keeps it where the parser keeps the escape, and is
        // written with another before it where it does not; one that holds a pipe alone is
        // written escaped where the parser takes the escape out, and has no spelling otherwise.
        // A backslash before the escape, as `a\\|b`, is one only where `\\|` does not end the cell.
        let written = match (label, decodes) {
            ("a|b", true) | ("a\\|b", false) => Some("a\\|b"),
            ("a\\|b", true) if !splits => Some("a\\\\|b"),
            _ => None,
        };
        match (to_markdown(&document), written) {
            (Ok(output), Some(written)) => {
                let call = if footnote {
                    format!("[^{written}]")
                } else {
                    format!("[x][{written}]")
                };
                assert!(output.contains(&call), "{:?}: {:?}", label, output);
                let reparsed =
                    support::normalized(Document::parse(output.clone(), &options).unwrap());
                assert_eq!(canonical(&reparsed), canonical(&document), "{output:?}");
            }
            (Err(error), None) => assert_eq!(error.rule_id, "unwritable-node"),
            (result, _) => panic!("{:?} {}: {:?}", label, footnote, result),
        }
    }
    // A shortcut reference whose label holds a pipe alone, as only an edit gives one in a cell
    // here, is refused where no cell spells it, and one parsed in a cell keeps its kind.
    let document = Document::parse(
        "| h |\n| - |\n| [a] |\n\n[a]: /u\n[a|b]: /v\n".to_string(),
        &options,
    )
    .unwrap();
    let link = document
        .descendants(document.root())
        .find(|&id| {
            matches!(
                document.node(id).unwrap().kind,
                EventKind::Start(Tag::Link(_))
            )
        })
        .unwrap();
    let text = document.children(link).next().unwrap();
    let mut editor = document.edit(MarkdownOptions::default());
    editor
        .set_kind(
            link,
            EventKind::Start(Tag::Link(Target::Reference(Box::new(Reference {
                kind: base_markdown::ReferenceKind::Shortcut,
                label: Value::Literal("a|b"),
            })))),
        )
        .unwrap();
    editor
        .set_kind(text, EventKind::Text(Value::Literal("a|b")))
        .unwrap();
    // The commit normalizes the tree before it is written.
    let document = editor.commit();
    match to_markdown(&document) {
        Ok(output) => {
            assert!(decodes, "{:?}", output);
            assert!(
                output.starts_with("| h |\n| --- |\n| [a\\|b] |\n"),
                "{:?}",
                output
            );
        }
        Err(error) => {
            assert!(!decodes);
            assert!(support::round_trip::refuses_reference_text(
                &document, &error
            ));
        }
    }
    if !decodes {
        assert_eq!(
            written(
                "| h |\n| - |\n| [a\\|b] |\n\n[a\\|b]: /u\n",
                &options,
                &MarkdownOptions::default()
            ),
            "| h |\n| --- |\n| [a\\|b] |\n\n[a\\|b]: /u\n"
        );
    }
    // A cell reads its `\|` as a pipe, so `[^\ta\|b]` there is no call to the footnote `a\|b`,
    // whose definition is outside the table, and reads back as text (#209).
    let source = "| h |\n| - |\n| [^\ta\\|b] |\n\n[^a\\|b]: n\n";
    let parsed = Document::parse(source, &options).unwrap();
    assert!(!parsed.descendants(parsed.root()).any(|id| {
        matches!(
            parsed.node(id).unwrap().kind,
            EventKind::FootnoteReference { .. }
        )
    }));
    assert_eq!(
        written(source, &options, &MarkdownOptions::default()),
        "| h |\n| --- |\n| \\[^\ta\\|b] |\n\n[^a\\|b]: n\n"
    );
    // An image's text in a cell, which binds whichever way the parser reads its escaped pipe.
    let source = "| h |\n| - |\n| ![a\\|b] |\n\n[a|b]: /u\n[a\\|b]: /v\n";
    assert_eq!(
        written(source, &options, &MarkdownOptions::default()),
        "| h |\n| --- |\n| ![a\\|b] |\n\n[a|b]: /u\n\n[a\\|b]: /v\n"
    );
}

/// A shortcut or collapsed reference whose text holds a hard break, which the writer writes with a
/// backslash, keeps its kind: its label spells the break as authored, with two spaces or more or
/// a backslash before the line ending, and normalizes as the label does, and where an edit gave
/// the text the break, the writer's own spelling with the break as two spaces does (#210).
#[test]
fn reference_text_with_a_hard_break_is_written_as_its_label() {
    for (source, expected) in [
        (
            "[bB  \nc][]\n\n[bb\nc]: /u\n",
            "[bB  \nc][]\n\n[bb\nc]: /u\n",
        ),
        (
            "[bB\\\nc][]\n\n[bb\\\nc]: /u\n",
            "[bB\\\nc][]\n\n[bb\\\nc]: /u\n",
        ),
        ("[a*   \nb]\n\n[a* b]: /u\n", "[a*   \nb]\n\n[a* b]: /u\n"),
        (
            "![a*  \nb][]\n\n[a* b]: /u\n",
            "![a*  \nb][]\n\n[a* b]: /u\n",
        ),
        (
            "*[a*  \nb][]*\n\n[a* b]: /u\n",
            "*[a*  \nb][]*\n\n[a* b]: /u\n",
        ),
        (
            "> [a*  \n> b][]\n\n[a* b]: /u\n",
            "> [a*  \n> b][]\n\n[a* b]: /u\n",
        ),
        (
            "- [a*  \n  b][] x\n\n[a* b]: /u\n",
            "- [a*  \n  b][] x\n\n[a* b]: /u\n",
        ),
        // A heading that holds a break is setext.
        (
            "[a  \nb][]\n===\n\n[a b]: /u\n",
            "[a  \nb][]\n====\n\n[a b]: /u\n",
        ),
    ] {
        assert_eq!(
            written(
                source,
                &ParseOptions::default(),
                &MarkdownOptions::default()
            ),
            expected
        );
        for options in [ParseOptions::gfm(), ParseOptions::commonmark()] {
            written(source, &options, &MarkdownOptions::default());
        }
        let unwrap = MarkdownOptions {
            line_wrapping: LineWrapping::Unwrap,
            ..MarkdownOptions::default()
        };
        assert_eq!(written(source, &ParseOptions::default(), &unwrap), expected);
    }
    // An edit gives the text of `[a b]` a break, which the label does not spell, but the
    // writer's own spelling of it with two spaces is `a b` once normalized, and one with a
    // backslash, `a\\ b`, is not.
    for (source, edited, expected) in [
        ("[a b]\n\n[a b]: /u\n", "a\\\nb", "[a  \nb]\n\n[a b]: /u\n"),
        (
            "> [a b][]\n>\n> [a b]: /u\n",
            "a  \nb",
            "> [a  \n> b][]\n>\n> [a b]: /u\n",
        ),
        // The label spells it with a backslash.
        (
            "[a\\\nb]\n\n[a\\ b]: /u\n",
            "a  \nb",
            "[a\\\nb]\n\n[a\\ b]: /u\n",
        ),
    ] {
        let document = Document::parse(source.to_string(), &ParseOptions::default()).unwrap();
        let link = document
            .descendants(document.root())
            .find(|&id| {
                matches!(
                    document.node(id).unwrap().kind,
                    EventKind::Start(Tag::Link(_))
                )
            })
            .unwrap();
        let children: Vec<_> = document.children(link).collect();
        let mut editor = document.edit(MarkdownOptions::default());
        for child in children {
            editor.detach(child).unwrap();
        }
        editor.replace_children(link, edited).unwrap();
        // The commit normalizes the tree before it is written.
        let document = editor.commit();
        for options in [
            MarkdownOptions::default(),
            MarkdownOptions {
                line_wrapping: LineWrapping::Unwrap,
                ..MarkdownOptions::default()
            },
        ] {
            let output = to_markdown_with_options(&document, &options).unwrap();
            assert_eq!(output, expected);
            let reparsed =
                support::normalized(Document::parse(output, &ParseOptions::default()).unwrap());
            assert_eq!(canonical(&reparsed), canonical(&document));
        }
    }
}

#[test]
fn links_after_footnote_calls_respell_text_after_html_and_autolinks() {
    use support::round_trip::{round_trip, Outcome};
    // The characters of HTML, an autolink or code have no other spelling, so they use up no try,
    // and a line feed, which the writer writes as a line ending, is spelled as a reference, so the
    // text after a footnote call is still spelled so that it binds no label (#373).
    for (text, label) in [
        (
            "<b title=\"xxxxxxxxxxxx\">&#9;",
            "<b title=\"xxxxxxxxxxxx\">",
        ),
        ("<https://example.com/a>&#9;", "<https://example.com/a>"),
        ("<!-- c --><a@b.c>&#9;", "<!-- c --><a@b.c>"),
        ("<b>&#10;", "<b>"),
        ("<a@b.c>&#10;", "<a@b.c>"),
        ("<http://a>&#10;", "<http://a>"),
    ] {
        let source = format!("[^n][{text}](/u)\n\n[{label}]: /d\n\n[^n]: note\n");
        for options in [ParseOptions::default(), ParseOptions::gfm()] {
            let document = support::normalized(Document::parse(source.as_str(), &options).unwrap());
            let written = to_markdown(&document);
            assert!(written.is_ok(), "{:?} {:?}", source, written);
            assert!(
                matches!(
                    round_trip(document, &base_markdown::MarkdownOptions::default(), false),
                    Outcome::Pass
                ),
                "{:?} {:?}",
                source,
                written
            );
        }
    }
}

/// `source`, parsed with `options`, with every text `X` detached, so that what was on either side
/// of it meets, as an edit leaves it: a copy of the tree that the edits built, as the session's
/// commit would normalize it.
fn without_x(source: &str, options: &ParseOptions) -> Document<String> {
    let document = Document::parse(source.to_string(), options).unwrap();
    let xs: Vec<_> = document
        .descendants(document.root())
        .filter(|&id| {
            matches!(
                &document.node(id).unwrap().kind,
                EventKind::Text(value) if value.resolve(document.source()).unwrap() == "X"
            )
        })
        .collect();
    let mut editor = document.edit(MarkdownOptions::default());
    for id in xs {
        editor.detach(id).unwrap();
    }
    support::session::as_built(editor.view())
}

#[test]
fn references_after_footnote_calls_are_refused_whatever_spells_their_text() {
    use support::round_trip::{round_trip, Outcome};
    // A footnote call directly before reads as the text of a full reference to the label that
    // follows where it binds (#373), and the text of a shortcut or collapsed reference is its
    // label, whether written as the writer spells it or as the label as authored, so an edit that
    // puts one right after a call leaves it no spelling, under every option.
    let unwrap = MarkdownOptions {
        line_wrapping: LineWrapping::Unwrap,
        ..MarkdownOptions::default()
    };
    let underscore = MarkdownOptions {
        emphasis: '_',
        ..MarkdownOptions::default()
    };
    for (reference, label) in [
        ("[~a~]", "~a~"),
        ("[~a~][]", "~a~"),
        ("[a\\!][]", "a\\!"),
        ("[&amp;]", "&amp;"),
        ("[*a*]", "*a*"),
        ("[a\nb]", "a\nb"),
    ] {
        let source = format!("[^n]X{reference}\n\n[{label}]: /d\n\n[^n]: note\n");
        for options in [&MarkdownOptions::default(), &unwrap, &underscore] {
            let outcome = round_trip(without_x(&source, &ParseOptions::default()), options, false);
            assert!(
                matches!(outcome, Outcome::Rejected | Outcome::Unwritable(_)),
                "{:?} {:?}",
                source,
                options.line_wrapping
            );
        }
    }
    // Text that only a decimal reference to one of its characters spells as another bound label
    // is spelled with a hexadecimal one. With `ParseOptions::unbound_references`, every
    // label makes a reference there, so the link is refused.
    let source = "[^n]X[r](/u)\n\n[r]: /r\n\n[&#114;]: /d\n\n[^n]: note\n";
    let document = without_x(source, &by_definitions());
    let written = to_markdown(&document).unwrap();
    assert!(written.starts_with("[^n][&#x72;](/u)"), "{:?}", written);
    assert!(matches!(
        round_trip(document, &MarkdownOptions::default(), false),
        Outcome::Pass
    ));
    let document = without_x(source, &ParseOptions::default());
    assert!(matches!(
        round_trip(document, &MarkdownOptions::default(), false),
        Outcome::Unwritable(_)
    ));
}

/// Under `LineWrapping::Unwrap`, a shortcut or collapsed reference whose label holds an encoded
/// line ending is written full, as its unwrapped text, where the line ending is a space, is no
/// spelling of the label, and it reads back so, as contract 3.3 compares the round trip (#504).
/// One whose text holds a soft break stays a shortcut, as the label holds a line ending there.
#[test]
fn a_reference_whose_label_holds_an_encoded_line_ending_is_written_full_when_unwrapped() {
    use support::round_trip::{round_trip, Outcome};
    let unwrap = MarkdownOptions {
        line_wrapping: LineWrapping::Unwrap,
        ..MarkdownOptions::default()
    };
    for (source, written) in [
        (
            "![a&#10;b]\n\n[a&#10;b]: /u\n",
            "![a b][a&#10;b]\n\n[a&#10;b]: /u\n",
        ),
        (
            "[a&#10;b]\n\n[a&#10;b]: /u\n",
            "[a b][a&#10;b]\n\n[a&#10;b]: /u\n",
        ),
        (
            "![a&#10;b][]\n\n[a&#10;b]: /u\n",
            "![a b][a&#10;b]\n\n[a&#10;b]: /u\n",
        ),
        (
            "*![a&#10;b]*\n\n[a&#10;b]: /u\n",
            "*![a b][a&#10;b]*\n\n[a&#10;b]: /u\n",
        ),
        ("![a\nb]\n\n[a b]: /u\n", "![a b]\n\n[a b]: /u\n"),
        ("[a\nb]\n\n[a b]: /u\n", "[a b]\n\n[a b]: /u\n"),
    ] {
        let document = Document::parse(source, &ParseOptions::default()).unwrap();
        assert!(
            matches!(round_trip(document.clone(), &unwrap, false), Outcome::Pass),
            "{:?}",
            source
        );
        let document = support::normalized(document);
        assert_eq!(
            to_markdown_with_options(&document, &unwrap).unwrap(),
            written,
            "{:?}",
            source
        );
    }
}

/// Under `LineWrapping::Unwrap`, a shortcut or collapsed reference whose text holds a soft break
/// and inline HTML with a line ending, where the writer's own spelling escapes a character the
/// label does not, is written with its label unwrapped as `Unwrap` writes text: the soft break a
/// space, and the line ending in the HTML, whose value is raw, kept. It was written full, as each
/// spelling tried made both spaces, and so read back with other HTML (#625).
#[test]
fn an_unwrapped_label_keeps_the_line_endings_of_its_inline_html() {
    use support::round_trip::{round_trip, Outcome};
    let unwrap = MarkdownOptions {
        line_wrapping: LineWrapping::Unwrap,
        ..MarkdownOptions::default()
    };
    for (source, written) in [
        ("[\n<a\na>`]", "[ <a\na>`]\n"),
        ("[\n<a\na>*]", "[ <a\na>*]\n"),
        ("[\n<a\na><a]", "[ <a\na><a]\n"),
        ("[<a\na=''>\n<a]", "[<a\na=''> <a]\n"),
        ("[x\n<a\na>` y]", "[x <a\na>` y]\n"),
        ("[\n<a\na>`][]", "[ <a\na>`][]\n"),
        ("*[\n<a\na>`]*", "*[ <a\na>`]*\n"),
        (
            "[\n<a\na>`]\n\n[<a a>`]: /u",
            "[ <a\na>`]\n\n[<a a>`]: /u\n",
        ),
        // Two spaces before a line ending in the HTML make no hard break there.
        ("[\n<a  \na>*]", "[ <a  \na>*]\n"),
        // In containers, the HTML's next line keeps their markers.
        ("- [\n  <a\n  a>`]", "- [ <a\n  a>`]\n"),
        ("> [\n> <a\n> a>`]", "> [ <a\n> a>`]\n"),
    ] {
        let document = Document::parse(source, &ParseOptions::default()).unwrap();
        assert!(
            matches!(round_trip(document.clone(), &unwrap, false), Outcome::Pass),
            "{:?}",
            source
        );
        let document = support::normalized(document);
        assert_eq!(
            to_markdown_with_options(&document, &unwrap).unwrap(),
            written,
            "{:?}",
            source
        );
    }
}

/// Nodes that write nothing in the text of a shortcut or collapsed reference, empty text, inline
/// HTML without a value and attention that holds only such nodes, change nothing in how its label
/// is compared with its text, so it is written as it is without them.
#[test]
fn what_writes_nothing_in_a_references_text_leaves_its_label() {
    let html = || EventKind::Html {
        value: EventText::Literal(""),
        block: false,
    };
    let silent = [
        vec![EventKind::Text(EventText::Literal(""))],
        vec![html()],
        vec![EventKind::Start(Tag::Emphasis)],
        vec![EventKind::Start(Tag::Strong), html()],
        vec![
            EventKind::Start(Tag::Strong),
            EventKind::Start(Tag::Delete),
            html(),
        ],
    ];
    for source in [
        "[a\\!b] x\n\n[a\\!b]: /u\n",
        "[a&amp;b][] x\n\n[a&amp;b]: /u\n",
        "![a\\!b] x\n\n[a\\!b]: /u\n",
        "[*a\\!* b] x\n\n[*a\\!* b]: /u\n",
        "[`a`\\!] x\n\n[`a`\\!]: /u\n",
    ] {
        let parsed = Document::parse(source.to_owned(), &ParseOptions::default()).unwrap();
        assert_eq!(to_markdown(&parsed).unwrap(), source);
        let reference = parsed
            .descendants(parsed.root())
            .find(|&id| {
                matches!(
                    parsed.node(id).unwrap().kind,
                    EventKind::Start(Tag::Link(_) | Tag::Image(_))
                )
            })
            .unwrap();
        for before in parsed.children(reference).map(Some).chain([None]) {
            for kinds in &silent {
                let mut editor = parsed.clone().edit(MarkdownOptions::default());
                let node = editor.append_child(reference, kinds[0].clone()).unwrap();
                let mut parent = node;
                for kind in &kinds[1..] {
                    parent = editor.append_child(parent, kind.clone()).unwrap();
                }
                editor.detach(node).unwrap();
                editor.attach(reference, node, before).unwrap();
                // The writer meets the nodes that write nothing, which normalizing removes, in a
                // copy of the tree.
                assert_eq!(
                    to_markdown(&support::session::as_built(editor.view())).unwrap(),
                    source,
                    "{source:?}, {kinds:?} at {before:?}"
                );
            }
        }
    }
}

/// An image or link without children in the text of a shortcut reference is content, unlike
/// attention without children, so the label, which does not hold it, is no spelling of the text,
/// and the reference has none.
#[test]
fn an_empty_image_or_link_in_a_references_text_is_content() {
    let target = || Target::Resource {
        destination: EventText::Literal("/r"),
        title: None,
    };
    for kind in [Tag::Image(target()), Tag::Link(target())] {
        let source = "[a\\!b] x\n\n[a\\!b]: /u\n";
        let document = Document::parse(source.to_owned(), &ParseOptions::default()).unwrap();
        let reference = document
            .descendants(document.root())
            .find(|&id| {
                matches!(
                    document.node(id).unwrap().kind,
                    EventKind::Start(Tag::Link(_))
                )
            })
            .unwrap();
        let mut editor = document.edit(MarkdownOptions::default());
        editor
            .append_child(reference, EventKind::Start(kind.clone()))
            .unwrap();
        // The writer meets the empty link or image, which normalizing removes, in a copy of the
        // tree.
        let document = support::session::as_built(editor.view());
        assert_eq!(
            to_markdown(&document).unwrap_err().rule_id,
            "unwritable-node",
            "{kind:?}"
        );
    }
}

/// A line ending in a reference's text is written `&#xA;` (contract 1.4), which spells a label
/// that holds `&#xA;` there, so a shortcut or collapsed reference whose text an edit gives a line
/// ending, under a label with whitespace there, has no spelling: written as it is, the line ending
/// would read back as a soft break, and written full, the reference would read back as another
/// kind, which only `LineWrapping::Unwrap` writes (#504). Unwrapped, the text is its label again.
/// A full reference spells its label apart from its text (#609).
#[test]
fn a_line_ending_an_edit_gives_a_shortcut_reference_has_no_spelling() {
    for (source, unwrapped) in [
        ("[a b]\n\n[a b]: u\n", "[a b]\n\n[a b]: u\n"),
        ("[a b][]\n\n[a b]: u\n", "[a b][]\n\n[a b]: u\n"),
        ("![a b]\n\n[a b]: u\n", "![a b]\n\n[a b]: u\n"),
        ("x [a b] y\n\n[a b]: u\n", "x [a b] y\n\n[a b]: u\n"),
        ("[a b][c]\n\n[c]: u\n", "[a b][c]\n\n[c]: u\n"),
    ] {
        let document = Document::parse(source, &ParseOptions::default()).unwrap();
        let text = document
            .descendants(document.root())
            .find(|&id| {
                matches!(&document.node(id).unwrap().kind,
                    EventKind::Text(value) if value.resolve(document.source()).unwrap().contains("a b"))
            })
            .unwrap();
        let value = document.node(text).unwrap().kind.clone();
        let EventKind::Text(value) = value else {
            unreachable!()
        };
        let value = value
            .resolve(document.source())
            .unwrap()
            .replace("a b", "a\nb");
        let mut editor = document.edit(MarkdownOptions::default());
        editor.set_text(text, value).unwrap();
        let document = commit_unchanged(editor);
        let written = to_markdown(&document).map_err(|error| error.rule_id);
        if source.starts_with("[a b][c]") {
            assert_eq!(written.unwrap(), "[a&#xA;b][c]\n\n[c]: u\n");
        } else {
            assert_eq!(written, Err("unwritable-node"), "{source:?}");
        }
        let options = MarkdownOptions {
            line_wrapping: LineWrapping::Unwrap,
            ..MarkdownOptions::default()
        };
        assert_eq!(
            to_markdown_with_options(&document, &options).unwrap(),
            unwrapped,
            "{source:?}"
        );
    }
}
