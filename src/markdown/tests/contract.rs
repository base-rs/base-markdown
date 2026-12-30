// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! The tests of `tests/contract.rs` that write a tree that is not normalized (`super`).

#[allow(unused_imports)]
use super::{as_built, built, unsettled};
use crate::support;
use crate::tests::contract::{by_name, named};
use crate::tests::helpers::contract::{
    all, built_paragraph, find, first, html, is_item, is_paragraph, normalized, paragraph, parse,
    text,
};
use base_markdown::{
    stream::{Event, EventKind, Tag, TagKind, Target, Text},
    to_markdown, Committed, CompileOptions, Document, InsertOptions, LineWrapping, MarkdownOptions,
    NodeId, NodeRef, ParseOptions,
};
use support::fixture::{canonical, canonical_merging_soft_breaks};
use support::fixture::{to_markdown_node, to_markdown_with_options};
use support::round_trip::{self, round_trip, Outcome};
use support::session::{commit_unchanged, edit, Read, Tree};
use support::unchanged_by_normalize;

/// A hard break holds its line ending, so a soft break right after a built one, which the parser gave before 0.6, is a second line ending, which normalizing joins into it, as it joins a soft break after a soft break (#492): each shape is then written as one break, and renders and reads as what it reads back as, a hard break with the soft break or without. A text that starts with a line ending after a hard break is no soft break, is encoded and stays.
#[test]
fn clause_3_3_a_soft_break_after_a_built_hard_break_joins_into_it() {
    let soft = || EventKind::SoftBreak(Text::Literal("\n"));
    let shapes = [
        (vec![EventKind::HardBreak, soft(), text("~")], "\\\n\\~\n"),
        (vec![EventKind::HardBreak, text("~")], "\\\n\\~\n"),
        // A second soft break joins into the first, as the parser gives none (#492).
        (
            vec![EventKind::HardBreak, soft(), soft(), text("~")],
            "\\\n\\~\n",
        ),
        (
            vec![
                EventKind::Start(Tag::Delete),
                EventKind::HardBreak,
                EventKind::End(TagKind::Delete),
                soft(),
                text("~"),
            ],
            "\\\n\\~\n",
        ),
        (
            vec![
                EventKind::HardBreak,
                EventKind::Start(Tag::Strong),
                soft(),
                EventKind::End(TagKind::Strong),
                text("&*"),
            ],
            "\\\n&\\*\n",
        ),
        (
            vec![
                EventKind::HardBreak,
                EventKind::Start(Tag::Emphasis),
                soft(),
                text("~"),
                EventKind::End(TagKind::Emphasis),
            ],
            "\\\n*\\~*\n",
        ),
        (vec![EventKind::HardBreak, text("\n~")], "\\\n&#xA;\\~\n"),
    ];
    for (kinds, written) in shapes {
        let soft_break = kinds
            .iter()
            .any(|kind| matches!(kind, EventKind::SoftBreak(_)));
        let document = built_paragraph(kinds, unsettled);
        assert_eq!(
            unchanged_by_normalize(&document),
            !soft_break,
            "{written:?}"
        );
        let normalized = support::normalized(document.clone());
        assert!(unchanged_by_normalize(&normalized), "{:?}", written);
        assert_eq!(to_markdown(&normalized).unwrap(), written);
        let read = parse(written);
        assert_eq!(round_trip::html(&normalized), round_trip::html(&read));
        assert!(
            matches!(
                round_trip(document, &MarkdownOptions::default(), true),
                Outcome::Pass
            ),
            "{:?}",
            written
        );
    }
    // A hard break renders its line ending, with the soft break joined into it or without one,
    // and the text after it the line ending it holds; unnormalized, the soft break is a second.
    let normalized =
        |kinds| built_paragraph(kinds, |editor| support::normalized(unsettled(editor)));
    for kinds in [
        vec![EventKind::HardBreak, text("~")],
        vec![EventKind::HardBreak, soft(), text("~")],
    ] {
        assert_eq!(round_trip::html(&normalized(kinds)), "<p><br />\n~</p>");
    }
    assert_eq!(
        round_trip::html(&normalized(vec![EventKind::HardBreak, text("\n~")])),
        "<p><br />\n\n~</p>"
    );
    assert_eq!(
        built_paragraph(vec![EventKind::HardBreak, soft(), text("~")], |editor| {
            round_trip::html(&unsettled(editor))
        }),
        "<p><br />\n\n~</p>"
    );
    // Its text is one line ending too, as a parsed one's is.
    let parsed = parse("a\\\nb\n");
    let resolution = parsed.resolve();
    assert_eq!(resolution.at(parsed.root()).unwrap().text_content(), "a\nb");
    for kinds in [
        vec![text("a"), EventKind::HardBreak, text("b")],
        vec![text("a"), EventKind::HardBreak, soft(), text("b")],
    ] {
        let built = normalized(kinds);
        let resolution = built.resolve();
        assert_eq!(resolution.at(built.root()).unwrap().text_content(), "a\nb");
    }
}

/// A soft break that ends an inline document, which normalizing keeps, is written `&#xA;`,
/// which a `www.` or scheme literal before it would take, so such a literal is not written bare
/// there, nor before text that ends a paragraph in a line ending, which an edit gives; an email,
/// which ends before `&`, is (#347).
#[test]
fn clause_3_3_a_literal_before_a_line_ending_that_ends_a_block_is_not_bare() {
    let read_back = |document: &Document<&str>, inline: bool| {
        let output = to_markdown(document).unwrap();
        let read = normalized(&output);
        // A soft break that ends an inline document reads back as text that holds it (3.3).
        let mut expected = canonical_merging_soft_breaks(document);
        if inline {
            expected.insert(1, "Paragraph".into());
            expected.insert(expected.len() - 1, "End(Paragraph)".into());
        }
        assert_eq!(
            canonical_merging_soft_breaks(&read),
            expected,
            "{:?}",
            output
        );
        assert_eq!(to_markdown(&read).unwrap(), output);
        output
    };
    for (source, written) in [
        ("www.a.b c", "[www.a.b](https://www.a.b)&#xA;\n"),
        ("https://a.b c", "<https://a.b>&#xA;\n"),
        ("x@y.z c", "x@y.z&#xA;\n"),
    ] {
        // A soft break that ends an inline document, which normalizing removes, as from a
        // paragraph (#347), but which the writer writes where it is given one. A session's commit
        // would remove it, so the document is built from the events of the parsed link and the
        // soft break, as moving the link into the root and appending the break left it.
        let parsed = parse(source);
        let paragraph = parsed.root().first_child().unwrap();
        let link = paragraph.first_child().unwrap();
        let document = built_inline(
            &parsed,
            link,
            Some(EventKind::SoftBreak(Text::Literal("\n"))),
        );
        assert_eq!(read_back(&document, true), written);
        // Text that ends a paragraph in a line ending.
        let document = parse(source);
        let document = edit(document, |mut document| {
            let paragraph = first(&document, document.root_id());
            let text = document.children(paragraph).nth(1).unwrap();
            document
                .set_kind(text, EventKind::Text(Text::Literal("\n")))
                .unwrap();
            document.commit()
        });
        assert_eq!(read_back(&document, false), written);
    }
    // In a table cell and an ATX heading every line ending is written `&#xA;`, wherever it is.
    for (source, written) in [
        (
            "| h |\n| - |\n| www.a.b c |\n",
            "| h |\n| --- |\n| [www.a.b](https://www.a.b)&#xA;b |\n",
        ),
        (
            "| h |\n| - |\n| https://a.b c |\n",
            "| h |\n| --- |\n| <https://a.b>&#xA;b |\n",
        ),
        (
            "| h |\n| - |\n| x@y.z c |\n",
            "| h |\n| --- |\n| x@y.z&#xA;b |\n",
        ),
        ("### www.a.b c\n", "### [www.a.b](https://www.a.b)&#xA;b\n"),
    ] {
        let document = Document::parse(source, &ParseOptions::gfm()).unwrap();
        let document = edit(document, |mut document| {
            let link = document
                .descendants(document.root_id())
                .find(|&id| {
                    matches!(
                        document.node(id).unwrap().kind(),
                        EventKind::Start(Tag::Link(_))
                    )
                })
                .unwrap();
            let text = document.node(link).unwrap().next_sibling().unwrap().id();
            document
                .set_kind(text, EventKind::Text(Text::Literal("\nb")))
                .unwrap();
            document.commit()
        });
        let output = to_markdown(&document).unwrap();
        assert_eq!(output, written);
        let read =
            support::normalized(Document::parse(output.as_str(), &ParseOptions::gfm()).unwrap());
        assert_eq!(canonical(&read), canonical(&document), "{:?}", output);
    }
}

/// An inline document is written as a paragraph's content, and a paragraph ends in no hard break
/// and holds no inline code without a value, which normalizing removes from an inline document as
/// from a paragraph (#347), so the writer has no spelling for either in one it is given
/// unnormalized: `a\` would read back as text, and so would the backticks of empty code. A soft
/// break at either edge is written `&#xA;`, or a space when unwrapped, which reads back as text
/// that holds it, and a hard break that starts it, which normalizing keeps, reads back as it is, as
/// does one that a soft break follows, a second line ending, which no longer leaves the hard break
/// at the end. The text before a soft break that ends it is written as it is before that break's
/// line ending once read back: `-` before it was escaped as before a line ending written as it is,
/// and a backslash before it, unwrapped, was not.
#[test]
fn clause_3_3_an_inline_document_refuses_what_no_paragraph_holds() {
    let soft = || EventKind::SoftBreak(Text::Literal("\n"));
    let code = || EventKind::Code {
        value: Text::Literal(""),
        language: None,
    };
    // The root of an empty document given `kinds`, built from their events, as appending them
    // left it, which a session's commit would normalize, and the names of its children.
    let inline = |kinds: Vec<EventKind<'static>>| {
        let document = built_with(&ParseOptions::default(), kinds);
        let names: Vec<String> = document.root().children().map(named).collect();
        (document, names)
    };
    // The node that has no spelling, by its index.
    for (kinds, unwritable) in [
        (vec![text("a"), EventKind::HardBreak], 1),
        (vec![EventKind::HardBreak], 0),
        (vec![text("a"), code(), text("b")], 1),
        (vec![code()], 0),
    ] {
        let (document, names) = inline(kinds);
        let error = to_markdown(&document).unwrap_err();
        assert_eq!(error.rule_id, "unwritable-node");
        assert!(
            error.reason.contains(&names[unwritable]),
            "{}",
            error.reason
        );
    }
    let unwrap = MarkdownOptions {
        line_wrapping: LineWrapping::Unwrap,
        ..MarkdownOptions::default()
    };
    for (kinds, written, unwrapped) in [
        (vec![soft(), text("a")], "&#xA;a\n", "&#x20;a\n"),
        (vec![text("a"), soft()], "a&#xA;\n", "a&#x20;\n"),
        (vec![soft()], "&#xA;\n", "&#x20;\n"),
        (vec![text("-"), soft()], "-&#xA;\n", "\\-&#x20;\n"),
        (vec![text("1."), soft()], "1.&#xA;\n", "1\\.&#x20;\n"),
        (vec![text("a "), soft()], "a &#xA;\n", "a &#x20;\n"),
        (vec![text("\\"), soft()], "\\\\&#xA;\n", "\\\\&#x20;\n"),
        (vec![EventKind::HardBreak, text("a")], "\\\na\n", "\\\na\n"),
        // A soft break after the hard break is a second line ending, which ends the document.
        (
            vec![text("a"), EventKind::HardBreak, soft()],
            "a\\\n&#xA;\n",
            "a\\\n&#x20;\n",
        ),
        (
            vec![text("a"), EventKind::HardBreak, text("b")],
            "a\\\nb\n",
            "a\\\nb\n",
        ),
        (vec![], "", ""),
    ] {
        let (document, _) = inline(kinds);
        for (options, written) in [
            (MarkdownOptions::default(), written),
            (unwrap.clone(), unwrapped),
        ] {
            let output = to_markdown_with_options(&document, &options).unwrap();
            assert_eq!(output, written);
            let read = normalized(&output);
            // The root's phrasing reads back as a paragraph's, compared as 3.3 compares them, with
            // a soft break at its edge as text that holds it.
            let mut expected =
                canonical_merging_soft_breaks(&if options.line_wrapping == LineWrapping::Unwrap {
                    round_trip::unwrapped(&document)
                } else {
                    document.clone()
                });
            if expected.len() > 2 {
                expected.insert(1, "Paragraph".into());
                expected.insert(expected.len() - 1, "End(Paragraph)".into());
            }
            assert_eq!(
                canonical_merging_soft_breaks(&read),
                expected,
                "{:?}",
                output
            );
            assert_eq!(to_markdown_with_options(&read, &options).unwrap(), output);
        }
    }
}

/// A phrasing node written on its own with `to_markdown_node` is written as the inline document
/// that holds only it is, without the line ending that `to_markdown` ends it with, so it is
/// escaped as a paragraph's content and reads back on its own as that node in a paragraph:
/// text `*a*` was written as it is, emphasis, and text `[b][c]` as `\[b][c]`, which writes
/// `\[b]\[c]` once read back (#337). One node of each phrasing kind, normalized; a reference
/// reads back as its node only with its definition, and a soft break, which no paragraph starts
/// or ends with, as text that holds its line ending. A hard break, which no paragraph ends with,
/// has no spelling on its own, nor has inline code without a value (#347).
#[test]
fn clause_3_3_a_phrasing_node_written_alone_is_written_as_an_inline_document() {
    fn kind_of(kind: &EventKind) -> &'static str {
        match kind {
            EventKind::Text(_) => "text",
            EventKind::Start(Tag::Emphasis) => "emphasis",
            EventKind::Start(Tag::Strong) => "strong",
            EventKind::Start(Tag::Delete) => "delete",
            EventKind::Start(Tag::Link(Target::Reference(_))) => "reference",
            EventKind::Start(Tag::Link(_)) => "link",
            EventKind::Start(Tag::Image(_)) => "image",
            EventKind::Code { .. } => "code",
            EventKind::Html { block: false, .. } => "html",
            EventKind::FootnoteReference { .. } => "footnote",
            EventKind::HardBreak => "hard",
            EventKind::SoftBreak(_) => "soft",
            _ => "",
        }
    }
    // The source, the kind of the first node of that kind written, and what it is written as.
    let cases = [
        ("\\*a\\*\n", "text", "\\*a\\*"),
        ("\\[b\\]\\[c\\]\n", "text", "\\[b]\\[c]"),
        ("a *b*\n", "text", "a&#x20;"),
        ("\\# a\n", "text", "\\# a"),
        ("1\\. a\n", "text", "1\\. a"),
        ("\\[a]\\: /u\n", "text", "\\[a]: /u"),
        ("*a\\**\n", "emphasis", "*a\\**"),
        ("**a\\***\n", "strong", "**a\\***"),
        ("~~a\\*~~\n", "delete", "~~a\\*~~"),
        ("[a\\**a*](/l)\n", "link", "[a\\**a*](/l)"),
        ("![a\\**a*](/l)\n", "image", "![a\\**a*](/l)"),
        ("`c`\n", "code", "`c`"),
        ("[a]\n\n[a]: /u\n", "reference", "[a](/u)"),
        ("a[^1]\n\n[^1]: n\n", "footnote", "[^1]"),
        ("a\nb\n", "soft", "&#xA;"),
    ];
    // Inline HTML that a line holds alone starts an HTML block, of kind 7 for a tag, so it has no
    // spelling written alone (#193).
    let document = normalized("a <b> c\n");
    let node = document.find(|node| kind_of(node) == "html");
    assert_eq!(
        to_markdown_node(&document, node, &MarkdownOptions::default())
            .unwrap_err()
            .rule_id,
        "unwritable-node"
    );
    for (source, kind, expected) in cases {
        let document = normalized(source);
        let node = document.find(|node| kind_of(node) == kind);
        let output = to_markdown_node(&document, node, &MarkdownOptions::default()).unwrap();
        assert_eq!(output, expected, "{:?}", source);
        // The inline document that holds only the node, but for a reference, which needs its
        // definition, which the document would then not hold.
        if !matches!(kind, "reference" | "footnote") {
            let inline = if kind == "soft" {
                // Normalizing removes a soft break that ends an inline document (#347), so the
                // commit would empty it: it is built from the events of the soft break.
                built_inline(&document, node, None)
            } else {
                edit(document.clone(), |mut inline| {
                    let root = inline.view().root().id();
                    let id = find(&inline, |node| kind_of(node) == kind);
                    inline.extract_children(root).unwrap();
                    inline.attach(root, id, None).unwrap();
                    commit_unchanged(inline)
                })
            };
            let written = to_markdown(&inline).unwrap();
            let written = if output.ends_with('\n') {
                written.as_str()
            } else {
                written.strip_suffix('\n').unwrap()
            };
            assert_eq!(output, written, "{:?}", source);
        }
        // A soft break is an edge of a paragraph (#347).
        if matches!(kind, "footnote" | "soft") {
            continue;
        }
        let read = normalized(&output);
        let paragraph = read.find(is_paragraph);
        let mut rendered = String::new();
        let resolution = document.resolve();
        resolution
            .at(node)
            .unwrap()
            .render_node(&CompileOptions::default(), &mut rendered)
            .unwrap();
        assert_eq!(
            html(&read).trim_end(),
            format!("<p>{}</p>", rendered),
            "{:?}",
            source
        );
        let again = paragraph.first_child().unwrap();
        assert_eq!(
            to_markdown_node(&read, again, &MarkdownOptions::default()).unwrap(),
            output,
            "{:?}",
            source
        );
    }
    let document = normalized("a\\\nb\n");
    let hard = document.find(|node| kind_of(node) == "hard");
    let error = to_markdown_node(&document, hard, &MarkdownOptions::default()).unwrap_err();
    assert_eq!(error.rule_id, "unwritable-node");
}

/// Attention that writes no character, as with no children, would be written as nothing, which
/// reads back as no attention. Normalizing removes it from the document's child lists, but leaves a
/// detached tree as it is, so written on its own it has no spelling (#351). A session's view writes
/// no Markdown, and its commit leaves behind what it left detached, so the attention is written
/// alone where it is attached, in a tree built from events, which normalizing has not emptied it
/// out of.
#[test]
fn clause_3_3_empty_attention_written_alone_has_no_spelling() {
    for (source, tag) in [
        ("a *b* c\n", Tag::Emphasis),
        ("a **b** c\n", Tag::Strong),
        ("a ~~b~~ c\n", Tag::Delete),
    ] {
        let document = parse(source);
        let is_attention = |kind: &EventKind| *kind == EventKind::Start(tag.clone());
        let attention = document.find(is_attention);
        assert_eq!(
            to_markdown_node(&document, attention, &MarkdownOptions::default()).unwrap(),
            source[2..source.len() - 3]
        );
        // The paragraph, its attention holding `children`.
        let built = |children: Vec<EventKind<'static>>| {
            let mut body = vec![paragraph(), text("a "), EventKind::Start(tag.clone())];
            body.extend(children);
            body.extend([
                EventKind::End(tag.kind()),
                text(" c"),
                EventKind::End(TagKind::Paragraph),
            ]);
            built_with(&ParseOptions::default(), body)
        };
        // Text written as nothing is no character either.
        let empty = built(vec![text("")]);
        let built_attention = empty.find(is_attention);
        let error =
            to_markdown_node(&empty, built_attention, &MarkdownOptions::default()).unwrap_err();
        assert_eq!(error.rule_id, "unwritable-node", "{:?}", source);
        edit(document, |mut document| {
            let attention = find(&document, is_attention);
            let child = first(&document, attention);
            document.detach(attention).unwrap();
            document.set_kind(child, text("")).unwrap();
            document.normalize();
            assert_eq!(
                document.view().node(attention).unwrap().children().count(),
                1,
                "{:?}",
                source
            );
            // Nor is no child at all.
            document.detach(child).unwrap();
            let bare = built(vec![]);
            let built_attention = bare.find(is_attention);
            let error =
                to_markdown_node(&bare, built_attention, &MarkdownOptions::default()).unwrap_err();
            assert_eq!(error.rule_id, "unwritable-node", "{:?}", source);
            assert!(
                error.reason.contains(&named(built_attention)),
                "{}",
                error.reason
            );
            // The document it was detached from is written as before.
            assert_eq!(to_markdown(&document.commit()).unwrap(), "a  c\n");
        });
    }
}

#[test]
fn clause_5_2_unnormalized_trees_are_written_as_they_are() {
    let document = parse("- a\n- b\n");
    let source = parse("Para\n");
    let document = edit(document, |mut document| {
        let item = find(&document, is_item);
        let paragraph_id = first(&document, item);
        document
            .insert_from(
                item,
                Some(paragraph_id),
                source.root().children(),
                &InsertOptions::default(),
            )
            .unwrap();
        assert_eq!(all(&document.view(), is_paragraph).len(), 3, "two stay two");
        // A session's view writes no Markdown, and its commit normalizes, so the unnormalized tree is
        // rebuilt from the view by `as_built`.
        let unnormalized = as_built(document.view());
        assert_eq!(unnormalized.all(is_paragraph).len(), 3, "two stay two");
        assert_eq!(to_markdown(&unnormalized).unwrap(), "- a\n\n  Para\n- b\n");
        document.commit()
    });
    assert_eq!(document.all(is_paragraph).len(), 3, "two stay two");
    assert_eq!(to_markdown(&document).unwrap(), "- a\n\n  Para\n\n- b\n");
}

/// A table cell holds no inline HTML with a line ending, which would read back as more rows
/// (#257), or a `|` after an odd number of backslashes: the parser splits a row at each `|` that
/// an even number of backslashes precedes before it reads inline content, so HTML is written in a
/// cell with a backslash before each `|`, which the parser takes out of HTML there, as cmark-gfm
/// takes it out of the cell (#477), and no spelling reads back as a `|` after an odd number.
/// The rule looks at ancestors, so it is one of spellability: every path adds such HTML there,
/// the writer refuses it in a tree that is not normalized, and the commit respells it, decided by
/// the maintainer on 2026-12-30: in an attribute value, a line ending becomes `&#xA;` and such a
/// `|` `&#x7C;`, and elsewhere a line ending a space and such a `|` gets one before it
/// (`RespellInlineHtml`, 1.2). Any other `|` stays.
#[test]
fn a_table_cell_holds_no_inline_html_that_would_end_it() {
    let html = |value: &'static str| EventKind::Html {
        value: Text::Literal(value),
        block: false,
    };
    let options = ParseOptions::gfm();
    let source = "| h |\n| - |\n| a <b> c |\n";
    let document = Document::parse(source.to_owned(), &options).unwrap();
    // The second cell of `tree`, the body's.
    fn cell<'id>(tree: &impl Read<'id>) -> NodeId<'id> {
        all(tree, |kind| {
            matches!(kind, EventKind::Start(Tag::TableCell))
        })[1]
    }
    // The inline HTML that the body's cell of `tree` holds.
    fn existing<'id>(tree: &impl Read<'id>) -> NodeId<'id> {
        tree.children(cell(tree))
            .find(|&id| matches!(tree.node(id).unwrap().kind(), EventKind::Html { .. }))
            .unwrap()
    }
    for (value, respelled) in [
        ("<a b=\"\\|\">", "<a b=\"\\&#x7C;\">"),
        ("<a\nb>", "<a b>"),
        ("<a b=\"\\\\\\|\">", "<a b=\"\\\\\\&#x7C;\">"),
        ("<!-- \\| -->", "<!-- \\ | -->"),
        ("<a b=x\\|\nc>", "<a b=x\\&#x7C; c>"),
    ] {
        for set in [false, true] {
            let committed = edit(document.clone(), |mut edited| {
                if set {
                    let html_id = existing(&edited);
                    edited.set_kind(html_id, html(value)).unwrap();
                } else {
                    let body = cell(&edited);
                    edited.append_child(body, html(value)).unwrap();
                }
                edited.commit()
            });
            assert!(
                committed.root().descendants().any(|node| matches!(
                    node.kind(),
                    EventKind::Html { value: html, block: false }
                        if html.resolve(committed.source()).ok() == Some(respelled)
                )),
                "{:?} is respelled {:?}",
                value,
                respelled
            );
            assert!(matches!(
                round_trip(committed, &MarkdownOptions::default(), false),
                Outcome::Pass
            ));
        }
        // Outside a cell it is valid.
        let paragraph = Document::parse("p\n".to_owned(), &options).unwrap();
        edit(paragraph, |mut paragraph| {
            let p = paragraph.children(paragraph.root_id()).next().unwrap();
            paragraph.append_child(p, html(value)).unwrap();
        });
    }
    // Any other `|` stays, and reads back as the HTML it is in.
    for (value, expected) in [
        ("<a b=\"|\">", "| h |\n| --- |\n| a <a b=\"\\|\"> c |\n"),
        (
            "<a b=\"\\\\|\">",
            "| h |\n| --- |\n| a <a b=\"\\\\\\|\"> c |\n",
        ),
    ] {
        let written = edit(document.clone(), |mut edited| {
            let html_id = existing(&edited);
            edited.set_kind(html_id, html(value)).unwrap();
            support::fixture::to_markdown(&commit_unchanged(edited)).unwrap()
        });
        assert_eq!(written, expected);
        let read = Document::parse(written.clone(), &options).unwrap();
        assert!(
            read.root().descendants().any(|node| matches!(
                node.kind(),
                EventKind::Html { value: read_value, block: false }
                    if read_value.resolve(read.source()).ok() == Some(value)
            )),
            "{:?}",
            written
        );
    }
    // A stream with such HTML in a cell is built, whether its value is a literal or a range of
    // the source, and rendered, and the writer refuses it.
    let built_source = "| h |\n| - |\n| <a b=\"\\|\"> |\n";
    let parsed = Document::parse(source.to_owned(), &options).unwrap();
    let mut events: Vec<Event<'_>> = parsed.events().map(Result::unwrap).collect();
    for event in &mut events {
        if matches!(event.kind, EventKind::Html { .. }) {
            event.kind = html("<a b=\"\\|\">");
        }
    }
    let mut builder = base_markdown::DocumentBuilder::with_options(options.clone());
    let built = builder
        .consume(&mut events.clone().into_iter().map(Ok), usize::MAX)
        .and_then(|_| builder.finish(source, base_markdown::MarkdownOptions::default(), unsettled));
    round_trip::assert_refused_and_rendered(&built.unwrap());
    let mut ranged = events.clone();
    for event in &mut ranged {
        if matches!(event.kind, EventKind::Html { .. }) {
            event.kind = EventKind::Html {
                value: Text::Source(14..24),
                block: false,
            };
        }
    }
    assert_eq!(&built_source[14..24], "<a b=\"\\|\">");
    let mut builder = base_markdown::DocumentBuilder::with_options(options.clone());
    let built = builder
        .consume(&mut ranged.into_iter().map(Ok), usize::MAX)
        .and_then(|_| {
            builder.finish(
                built_source,
                base_markdown::MarkdownOptions::default(),
                unsettled,
            )
        });
    round_trip::assert_refused_and_rendered(&built.unwrap());
    let mut output = String::new();
    base_markdown::render_events(
        source,
        events.into_iter().map(Ok),
        &base_markdown::CompileOptions::gfm(),
        &mut output,
    )
    .unwrap();
}

/// A document of `body`, between the document's start and end, built from its events under
/// `options` rather than parsed or edited, so not normalized.
fn built_with(options: &ParseOptions, body: Vec<EventKind<'static>>) -> Document<&'static str> {
    let mut events = vec![EventKind::Start(Tag::Document {
        line_ending: None,
        frontmatter: None,
    })];
    events.extend(body);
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
        .finish("", base_markdown::MarkdownOptions::default(), unsettled)
        .unwrap()
}

/// An inline document of the subtree of `node` of `document`, followed by `after` if any, as
/// moving the node into the emptied root and appending `after` leaves it, built from their events
/// under the document's options, so not normalized, as a session's commit would normalize it.
/// Events carry no syntax, so the nodes have the builder's.
fn built_inline<'s>(
    document: &'s Document<&'s str>,
    node: NodeRef<'_, Committed, &'s str>,
    after: Option<EventKind<'static>>,
) -> Document<&'s str> {
    let events: Vec<Event<'_>> = document.events().map(Result::unwrap).collect();
    let resolution = document.resolve();
    let subtree: Vec<Event<'_>> = resolution
        .at(node)
        .unwrap()
        .subtree_events()
        .map(Result::unwrap)
        .collect();
    let mut builder =
        base_markdown::DocumentBuilder::with_options(document.parse_options().clone());
    builder
        .consume(
            &mut std::iter::once(events[0].clone())
                .chain(subtree)
                .chain(after.map(|kind| Event { kind, span: 0..0 }))
                .chain(events.last().cloned())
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
