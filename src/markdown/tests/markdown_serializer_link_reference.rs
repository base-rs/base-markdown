// Released under the MIT License.
// Copyright, 2026-2027, by Samuel Williams.

//! The tests of `tests/markdown_serializer_link_reference.rs` that write a tree that is not normalized (`super`).

#[allow(unused_imports)]
use super::{as_built, built, unsettled};
use crate::support;
use crate::tests::helpers::markdown_serializer_link_reference::{
    assert_round_trip, by_definitions,
};
use base_markdown::stream::Target;
use base_markdown::stream::{EventKind, Reference, Tag, Text as EventText};
use base_markdown::{Document, LineWrapping, MarkdownOptions, NodeId, ParseOptions};
use pretty_assertions::assert_eq;
use support::fixture::rejected;
use support::fixture::to_markdown as to;
use support::fixture::to_markdown;
use support::fixture::{
    Break, Definition, Emphasis, FootnoteDefinition, FootnoteReference, Fragment, Heading, Html,
    ImageReference, InlineCode, Link, LinkReference, Node, Paragraph, ReferenceKind, Root, Text,
};
use support::session::{Read, Tree};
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
            "[r]\\:a\nb\n-\n\n[r]: /u\n",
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
            "a\n[^1]\\: x\n\n[^1]: n\n",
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
        assert_round_trip(built(&tree), &ParseOptions::default(), expected);
    }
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
            "[^1][r\n&#115;](/l)\n\n[r\ns]: /v\n\n[&#114;\ns]: /v\n\n[^1]: n\n",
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
        let document = document.edit(MarkdownOptions::default(), |mut editor| {
            let text = editor
                .descendants(editor.root_id())
                .find(|&id| matches!(editor.node(id).unwrap().kind(), EventKind::Text(_)))
                .unwrap();
            editor
                .set_kind(text, EventKind::Text(Value::Literal("c")))
                .unwrap();
            // The writer meets the reference, which normalizing makes a resource, in a copy of the
            // tree, and the round trip the committed document, which it normalizes first, as the
            // commit does.
            assert_eq!(
                to_markdown(&as_built(editor.view())).unwrap_err().rule_id,
                "unwritable-node"
            );
            editor.commit()
        });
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
    document.edit(MarkdownOptions::default(), |mut editor| {
        let definition = editor.children(editor.root_id()).last().unwrap();
        editor.detach(definition).unwrap();
        // The writer meets the unbound reference, which normalizing makes text, in a copy of the tree.
        assert_eq!(
            to_markdown(&as_built(editor.view())).unwrap(),
            format!("[a{tabs}b][a{tabs}b] x\n")
        );
    });
    // With `ParseOptions::unbound_references`, a reference reads back unbound only where
    // its label is one, so it has no spelling, and normalizing makes it text.
    let document = Document::parse(source, &ParseOptions::default()).unwrap();
    let document = document.edit(MarkdownOptions::default(), |mut editor| {
        let definition = editor.children(editor.root_id()).last().unwrap();
        editor.detach(definition).unwrap();
        // The writer and `normalize` meet the unbound reference in a copy of the tree, and the round
        // trip the committed document, which it normalizes first, as the commit does.
        let built = as_built(editor.view());
        assert_eq!(to_markdown(&built).unwrap_err().rule_id, "unwritable-node");
        assert!(!unchanged_by_normalize(&built));
        editor.commit()
    });
    assert_round_trip(
        document,
        &ParseOptions::default(),
        &format!("\\[a{tabs}b] x\n"),
    );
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
    fn first<'id>(document: &dyn Read<'id, Text = String>, text: bool) -> NodeId<'id> {
        let link = document
            .descendants(document.root_id())
            .find(|&id| {
                matches!(
                    document.node(id).unwrap().kind(),
                    EventKind::Start(Tag::Link(_))
                )
            })
            .unwrap();
        if text {
            document.children(link).next().unwrap()
        } else {
            link
        }
    }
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
        let document = document.edit(MarkdownOptions::default(), |mut editor| {
            let text = first(&editor, true);
            editor.set_kind(text, child).unwrap();
            // The commit normalizes the tree before it is written.
            editor.commit()
        });
        let error = to_markdown(&document).unwrap_err();
        assert!(support::round_trip::refuses_reference_text(
            &document, &error
        ));
    }
    // A label with a backtick and no code, after whose text an edit put code.
    let document =
        Document::parse("[a`b]\n\n[a`b]: /q\n".to_string(), &ParseOptions::default()).unwrap();
    let document = document.edit(MarkdownOptions::default(), |mut editor| {
        let link = first(&editor, false);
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
        as_built(editor.view())
    });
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
    let document = document.edit(MarkdownOptions::default(), |mut editor| {
        let link = first(&editor, false);
        let text = editor.children(link).nth(1).unwrap();
        editor
            .set_kind(text, EventKind::Text(Value::Literal(" y")))
            .unwrap();
        as_built(editor.view())
    });
    let error = to_markdown(&document).unwrap_err();
    assert!(support::round_trip::refuses_reference_text(
        &document, &error
    ));
    // A shortcut reference with no text.
    let document =
        Document::parse("[a] b\n\n[a]: /u\n".to_string(), &ParseOptions::default()).unwrap();
    let document = document.edit(MarkdownOptions::default(), |mut editor| {
        let text = first(&editor, true);
        editor.detach(text).unwrap();
        // The commit normalizes the tree before it is written.
        editor.commit()
    });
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
    let document = document.edit(MarkdownOptions::default(), |mut editor| {
        let root = editor.root_id();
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
        as_built(editor.view())
    });
    let error = to_markdown(&document).unwrap_err();
    assert!(support::round_trip::refuses_reference_text(
        &document, &error
    ));
    // Unbound, it reads back as text, but with unbound references as a reference, which has no
    // spelling, as a bound one has none.
    for options in [by_definitions(), ParseOptions::default()] {
        let document = Document::parse("[a] b\n\n[a]: /u\n".to_string(), &options).unwrap();
        let document = document.edit(MarkdownOptions::default(), |mut editor| {
            let definition = editor
                .descendants(editor.root_id())
                .find(|&id| {
                    matches!(
                        editor.node(id).unwrap().kind(),
                        EventKind::Definition { .. }
                    )
                })
                .unwrap();
            let text = first(&editor, true);
            let link = first(&editor, false);
            editor.detach(definition).unwrap();
            editor
                .set_kind(text, EventKind::Text(Value::Literal("c")))
                .unwrap();
            assert!(editor
                .resolution()
                .node(link)
                .unwrap()
                .destination()
                .is_none());
            // The writer meets the unbound reference, which normalizing makes text, in a copy of the
            // tree.
            as_built(editor.view())
        });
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
        // The first link or image, in the parsed document or in a session's tree alike.
        let link =
            |kind: &EventKind| matches!(kind, EventKind::Start(Tag::Link(_) | Tag::Image(_)));
        let count = parsed.find(link).children().count();
        // Each place is before a child, by its position, or at the end.
        for place in 0..=count {
            for kinds in &silent {
                parsed
                    .clone()
                    .edit(MarkdownOptions::default(), |mut editor| {
                        let reference = editor.find(link).id();
                        assert_eq!(editor.children(reference).count(), count);
                        let before = editor.children(reference).nth(place);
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
                            to_markdown(&as_built(editor.view())).unwrap(),
                            source,
                            "{source:?}, {kinds:?} at {place}"
                        );
                    });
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
        let document = document.edit(MarkdownOptions::default(), |mut editor| {
            let reference = editor
                .descendants(editor.root_id())
                .find(|&id| {
                    matches!(
                        editor.node(id).unwrap().kind(),
                        EventKind::Start(Tag::Link(_))
                    )
                })
                .unwrap();
            editor
                .append_child(reference, EventKind::Start(kind.clone()))
                .unwrap();
            // The writer meets the empty link or image, which normalizing removes, in a copy of the
            // tree.
            as_built(editor.view())
        });
        assert_eq!(
            to_markdown(&document).unwrap_err().rule_id,
            "unwritable-node",
            "{kind:?}"
        );
    }
}

/// `document`, a fixture, read by its definitions, round-trips as `expected`, and with
/// `ParseOptions::unbound_references` as `unbound`, or has no spelling where that is `None`.
fn by_definitions_and_unbound(document: Document<String>, expected: &str, unbound: Option<&str>) {
    // The options are set in a session, whose commit normalizes the copy, as each case did.
    let unbound_document = document
        .clone()
        .edit(MarkdownOptions::default(), |mut editor| {
            editor.set_parse_options(ParseOptions::default()).unwrap();
            editor.commit()
        });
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
    built(&Node::Root(Root {
        children,
        position: None,
    }))
}

fn link_to(value: &str, url: &str) -> Node {
    Node::Link(Link {
        children: vec![text(value)],
        position: None,
        url: String::from(url),
        title: None,
    })
}

/// `source`, parsed with `options`, with every text `X` detached, so that what was on either side
/// of it meets, as an edit leaves it: a copy of the tree that the edits built, as the session's
/// commit would normalize it.
fn without_x(source: &str, options: &ParseOptions) -> Document<String> {
    let document = Document::parse(source.to_string(), options).unwrap();
    document.edit(MarkdownOptions::default(), |mut editor| {
        let xs: Vec<_> = editor
            .descendants(editor.root_id())
            .filter(|&id| {
                matches!(
                    editor.node(id).unwrap().kind(),
                    EventKind::Text(value) if value.resolve(editor.source()).unwrap() == "X"
                )
            })
            .collect();
        for id in xs {
            editor.detach(id).unwrap();
        }
        as_built(editor.view())
    })
}
