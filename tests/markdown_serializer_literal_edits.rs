// Released under the MIT License.
// Copyright, 2026-2027, by Samuel Williams.

use base_markdown::stream::Target;
use base_markdown::stream::{EventKind, Tag, Text};
use base_markdown::{Document, LinkForm, MarkdownOptions, NodeRef, NodeSyntax};
use pretty_assertions::assert_eq;

#[path = "helpers/markdown_serializer_literal_edits.rs"]
mod helpers;
mod support;
use helpers::{assert_serializes, bare, links, paragraphs, parse};
use support::session::{commit_unchanged, Read};

/// The links of a committed `document`, in document order, as `links` finds a session's.
fn document_links(document: &Document<String>) -> Vec<NodeRef<'_>> {
    document
        .root()
        .descendants()
        .filter(|node| matches!(node.kind(), EventKind::Start(Tag::Link { .. })))
        .collect()
}

#[test]
fn moved_literal_autolinks_keep_their_form_but_fall_back_next_to_each_other() {
    let document = parse("www.a.b www.c.d\n");
    let document = document.edit(MarkdownOptions::default(), |mut editor| {
        let paragraph = paragraphs(&editor)[0];
        let first = editor.children(paragraph).next().unwrap();
        let second = links(&editor)[1];
        editor.attach(paragraph, second, Some(first)).unwrap();
        commit_unchanged(editor)
    });
    for link in document_links(&document) {
        assert_eq!(link.syntax(), bare());
    }
    // Neither link has whitespace on both sides, so neither is written bare.
    assert_serializes(
        &document,
        "[www.c.d](https://www.c.d)[www.a.b](https://www.a.b)&#x20;\n",
    );
}

#[test]
fn literal_autolinks_moved_between_paragraphs_fall_back_next_to_text() {
    for (source, from, to, expected) in [
        (
            "www.a.b x\n\nc d\n",
            0,
            1,
            "&#x20;x\n\nc d[www.a.b](https://www.a.b)\n",
        ),
        (
            "c d\n\nwww.a.b x\n",
            1,
            0,
            "c d[www.a.b](https://www.a.b)\n\n&#x20;x\n",
        ),
        (
            "c d\n\nhttps://a.b x\n",
            1,
            0,
            "c d<https://a.b>\n\n&#x20;x\n",
        ),
    ] {
        let document = parse(source);
        let document = document.edit(MarkdownOptions::default(), |mut editor| {
            let paragraphs = paragraphs(&editor);
            let link = links(&editor)[0];
            assert_eq!(
                editor.node(link).unwrap().parent().map(NodeRef::id),
                Some(paragraphs[from])
            );
            editor.attach(paragraphs[to], link, None).unwrap();
            commit_unchanged(editor)
        });
        assert_eq!(document_links(&document)[0].syntax(), bare());
        assert_serializes(&document, expected);
    }
}

#[test]
fn literal_autolinks_after_edited_neighbours_fall_back() {
    let document = parse("\\*a\\*www.a.b\n");
    let document = document.edit(MarkdownOptions::default(), |mut editor| {
        let paragraph = paragraphs(&editor)[0];
        let link = links(&editor)[0];
        let texts: Vec<_> = editor
            .children(paragraph)
            .filter(|&child| child != link)
            .collect();
        for text in texts {
            editor.detach(text).unwrap();
        }
        let emphasis = editor
            .append_child(paragraph, EventKind::Start(Tag::Emphasis))
            .unwrap();
        editor
            .append_child(emphasis, EventKind::Text(Text::from("a".to_owned())))
            .unwrap();
        editor.attach(paragraph, emphasis, Some(link)).unwrap();
        commit_unchanged(editor)
    });
    assert_serializes(&document, "*a*[www.a.b](https://www.a.b)\n");
}

#[test]
fn copied_links_keep_their_form() {
    let replacement = parse("www.a.b <https://c.d> [e](f)\n");
    let document = parse("# x\n\ny\n");
    let document = document.edit(MarkdownOptions::default(), |mut editor| {
        let root = editor.root_id();
        assert!(editor
            .replace_heading_section(root, 0, &replacement, false, false)
            .unwrap());
        commit_unchanged(editor)
    });
    let forms: Vec<_> = document_links(&document)
        .into_iter()
        .map(NodeRef::syntax)
        .collect();
    assert_eq!(
        forms,
        [LinkForm::Bare, LinkForm::Angle, LinkForm::Explicit]
            .map(|form| Some(NodeSyntax::Link { form }))
    );
    assert_serializes(&document, "# x\n\nwww.a.b <https://c.d> [e](f)\n");
}

#[test]
fn bare_and_angle_forms_fall_back_when_they_cannot_hold_the_link() {
    let document = parse("www.a.b\n");
    // A title, or text that is not a single text node, needs the explicit form. Each form is set
    // in a session of its own, as each is written.
    let mut document = document.edit(MarkdownOptions::default(), |mut editor| {
        let link = links(&editor)[0];
        editor
            .set_kind(
                link,
                EventKind::Start(Tag::Link(Target::Resource {
                    destination: Text::from("http://www.a.b".to_owned()),
                    title: Some(Text::from("t".to_owned())),
                })),
            )
            .unwrap();
        commit_unchanged(editor)
    });
    for form in [LinkForm::Bare, LinkForm::Angle] {
        document = document.edit(MarkdownOptions::default(), |mut editor| {
            let link = links(&editor)[0];
            editor
                .set_syntax(link, Some(NodeSyntax::Link { form }))
                .unwrap();
            commit_unchanged(editor)
        });
        assert_serializes(&document, "[www.a.b](http://www.a.b \"t\")\n");
    }
    let mut document = document.edit(MarkdownOptions::default(), |mut editor| {
        let link = links(&editor)[0];
        let child = editor.children(link).next().unwrap();
        editor.detach(child).unwrap();
        editor
            .set_kind(
                link,
                EventKind::Start(Tag::Link(Target::Resource {
                    destination: Text::from("http://www.a.b".to_owned()),
                    title: None,
                })),
            )
            .unwrap();
        commit_unchanged(editor)
    });
    for form in [LinkForm::Bare, LinkForm::Angle] {
        document = document.edit(MarkdownOptions::default(), |mut editor| {
            let link = links(&editor)[0];
            editor
                .set_syntax(link, Some(NodeSyntax::Link { form }))
                .unwrap();
            commit_unchanged(editor)
        });
        assert_serializes(&document, "[](http://www.a.b)\n");
    }
    // Text that is the destination can be written in either form.
    let mut document = document.edit(MarkdownOptions::default(), |mut editor| {
        let link = links(&editor)[0];
        editor
            .append_child(
                link,
                EventKind::Text(Text::from("http://www.a.b".to_owned())),
            )
            .unwrap();
        commit_unchanged(editor)
    });
    for (form, expected) in [
        (LinkForm::Bare, "http://www.a.b\n"),
        (LinkForm::Angle, "<http://www.a.b>\n"),
        (LinkForm::Explicit, "[http://www.a.b](http://www.a.b)\n"),
    ] {
        document = document.edit(MarkdownOptions::default(), |mut editor| {
            let link = links(&editor)[0];
            editor
                .set_syntax(link, Some(NodeSyntax::Link { form }))
                .unwrap();
            commit_unchanged(editor)
        });
        assert_serializes(&document, expected);
    }
}

#[test]
fn bare_and_angle_forms_need_a_single_text_child() {
    for source in ["[*a*](http://a.b)\n", "[a*b*](http://a.b)\n"] {
        let mut document = parse(source);
        for form in [LinkForm::Bare, LinkForm::Angle] {
            document = document.edit(MarkdownOptions::default(), |mut editor| {
                let link = links(&editor)[0];
                editor
                    .set_syntax(link, Some(NodeSyntax::Link { form }))
                    .unwrap();
                commit_unchanged(editor)
            });
            assert_serializes(&document, source);
        }
    }
}

/// A paragraph of `before`, a bare link with `text` to `destination` inside `wrapper` when given,
/// and `after`.
fn constructed(
    before: &str,
    wrapper: Option<Tag<'static>>,
    text: &str,
    destination: &str,
    after: &str,
) -> Document<String> {
    let document = parse("x\n");
    document.edit(MarkdownOptions::default(), |mut editor| {
        let root = editor.root_id();
        // The paragraph and the separator after it are detached, as a separator that no block
        // precedes is not normalized, and the link has a syntax of its own, which no events carry,
        // so the tree is one that the commit's normalize leaves as it is.
        editor.extract_children(root).unwrap();
        let paragraph = editor
            .append_child(root, EventKind::Start(Tag::Paragraph))
            .unwrap();
        for (value, link) in [(before, false), ("", true), (after, false)] {
            if link {
                let parent = match wrapper.clone() {
                    Some(tag) => editor
                        .append_child(paragraph, EventKind::Start(tag))
                        .unwrap(),
                    None => paragraph,
                };
                let link = editor
                    .append_child(
                        parent,
                        EventKind::Start(Tag::Link(Target::Resource {
                            destination: Text::from(destination.to_owned()),
                            title: None,
                        })),
                    )
                    .unwrap();
                editor
                    .append_child(link, EventKind::Text(Text::from(text.to_owned())))
                    .unwrap();
                editor.set_syntax(link, bare()).unwrap();
            } else if !value.is_empty() {
                editor
                    .append_child(paragraph, EventKind::Text(Text::from(value.to_owned())))
                    .unwrap();
            }
        }
        commit_unchanged(editor)
    })
}

#[test]
fn constructed_bare_links_are_bare_only_between_boundaries() {
    for (before, wrapper, text, destination, after, expected) in [
        (
            "",
            None,
            "https://a.b/c",
            "https://a.b/c",
            "",
            "https://a.b/c\n",
        ),
        (
            "a ",
            None,
            "https://a.b/c",
            "https://a.b/c",
            " b",
            "a https://a.b/c b\n",
        ),
        (
            "a\t",
            None,
            "www.a.b",
            "https://www.a.b",
            "\tb",
            "a\twww.a.b\tb\n",
        ),
        // A line ending in text is written `&#xA;`, which is no boundary (#609).
        ("a\n", None, "a@b.c", "mailto:a@b.c", "\nb", "a\na@b.c\nb\n"),
        (
            "a",
            None,
            "https://a.b/c",
            "https://a.b/c",
            "",
            "a<https://a.b/c>\n",
        ),
        (
            "",
            None,
            "https://a.b/c",
            "https://a.b/c",
            "b",
            "<https://a.b/c>b\n",
        ),
        (
            "",
            None,
            "https://a.b/c",
            "https://a.b/c",
            ".",
            "<https://a.b/c>.\n",
        ),
        (
            "a ",
            None,
            "www.a.b",
            "https://www.a.b",
            "\u{2014}",
            "a [www.a.b](https://www.a.b)\u{2014}\n",
        ),
        ("a ", None, "a@b.c", "mailto:a@b.c", "-", "a <a@b.c>-\n"),
        (
            "",
            Some(Tag::Emphasis),
            "https://a.b/c",
            "https://a.b/c",
            "",
            "*<https://a.b/c>*\n",
        ),
        (
            "",
            Some(Tag::Strong),
            "www.a.b",
            "https://www.a.b",
            "",
            "**[www.a.b](https://www.a.b)**\n",
        ),
        (
            "",
            Some(Tag::Delete),
            "a@b.c",
            "mailto:a@b.c",
            "",
            "~~<a@b.c>~~\n",
        ),
        // Whitespace that would be written as a reference does not count.
        (
            "a ",
            None,
            "https://a.b/c",
            "https://a.b/c",
            " ",
            "a <https://a.b/c>&#x20;\n",
        ),
        (
            "\u{a0}",
            None,
            "https://a.b/c",
            "https://a.b/c",
            "",
            "\u{a0}<https://a.b/c>\n",
        ),
        // A space before a line ending in text, written `&#xA;`, is written as it is (#609).
        (
            "a ",
            None,
            "https://a.b/c",
            "https://a.b/c",
            " \nb",
            "a <https://a.b/c>&#x20;\nb\n",
        ),
        (
            "a ",
            None,
            "https://a.b/c",
            "https://a.b/c",
            "\t \nb",
            "a https://a.b/c\t&#x20;\nb\n",
        ),
        // Text that is not the destination can only be written explicitly.
        ("a", None, "b", "https://a.b/c", "", "a[b](https://a.b/c)\n"),
    ] {
        let document = constructed(before, wrapper, text, destination, after);
        assert_serializes(&document, expected);
    }
}

#[test]
fn bare_links_are_not_bare_before_a_line_ending_that_attention_after_it_encodes() {
    // The line ending is written `&#xA;`, as a space or tab alone keeps it from the attention
    // after it, and a bare link would take the reference (#609).
    for (source, output) in [
        (
            "www.a.b\n&#x20;*a*\n",
            "[www.a.b](https://www.a.b)&#xA; *a*\n",
        ),
        ("https://a.b\n&#x20;**a**\n", "<https://a.b>&#xA; **a**\n"),
    ] {
        let document = parse(source);
        assert_eq!(
            base_markdown::to_markdown(&document).unwrap(),
            output,
            "{:?}",
            source
        );
        assert!(
            matches!(
                support::round_trip::round_trip(document, &MarkdownOptions::default(), false),
                support::round_trip::Outcome::Pass
            ),
            "{:?}",
            source
        );
    }
}

#[test]
fn a_tilde_written_at_the_edges_of_strikethrough_is_escaped() {
    for (value, expected) in [
        ("~5 min", "~~\\~5 min~~\n"),
        ("5 min~", "~~5 min\\~~~\n"),
        ("~", "~~\\~~~\n"),
        ("~~", "~~\\~\\~~~\n"),
        ("5 min\\~", "~~5 min\\\\\\~~~\n"),
    ] {
        let document = parse("~~x~~\n");
        let document = document.edit(MarkdownOptions::default(), |mut editor| {
            let paragraph = paragraphs(&editor)[0];
            let strikethrough = editor.children(paragraph).next().unwrap();
            let text = editor.children(strikethrough).next().unwrap();
            editor.set_text(text, value).unwrap();
            commit_unchanged(editor)
        });
        assert_serializes(&document, expected);
    }
}

#[test]
fn bare_links_with_edited_text_fall_back() {
    let document = parse("see www.a.b now\n");
    let document = document.edit(MarkdownOptions::default(), |mut editor| {
        let link = links(&editor)[0];
        let text = editor.children(link).next().unwrap();
        editor.set_text(text, "click here").unwrap();
        commit_unchanged(editor)
    });
    assert_eq!(document_links(&document)[0].syntax(), bare());
    assert_serializes(&document, "see [click here](https://www.a.b) now\n");
    // Text that is a literal to another destination is not written bare either.
    let document = document.edit(MarkdownOptions::default(), |mut editor| {
        let text = editor.children(links(&editor)[0]).next().unwrap();
        editor.set_text(text, "https://evil.example").unwrap();
        commit_unchanged(editor)
    });
    assert_serializes(
        &document,
        "see [https://evil.example](https://www.a.b) now\n",
    );
}

#[test]
fn bare_links_are_bare_only_when_their_text_reads_back_as_the_same_literal() {
    for (text, destination, expected) in [
        ("www.a.b", "https://www.a.b", "www.a.b\n"),
        ("a@b.co", "mailto:a@b.co", "a@b.co\n"),
        ("https://a.b", "https://a.b", "https://a.b\n"),
        // A changed destination. A `www.` literal links to `https://`, so one to `http://` is
        // written explicitly.
        ("www.a.b", "http://www.a.b", "[www.a.b](http://www.a.b)\n"),
        ("www.a.b", "www.a.b", "[www.a.b](www.a.b)\n"),
        ("a@b.co", "a@b.co", "[a@b.co](a@b.co)\n"),
        ("https://a.b", "https://c.d", "[https://a.b](https://c.d)\n"),
        (
            "https://evil.example",
            "https://a.b",
            "[https://evil.example](https://a.b)\n",
        ),
        // Text that is not one whole literal.
        ("<script>", "https://a.b", "[\\<script>](https://a.b)\n"),
        (
            "[x](javascript:alert(1))",
            "https://a.b",
            "[\\[x\\](javascript:alert(1))](https://a.b)\n",
        ),
        (
            "www.a.b c",
            "https://www.a.b c",
            "[www.a.b c](<https://www.a.b c>)\n",
        ),
    ] {
        let document = constructed("", None, text, destination, "");
        assert_serializes(&document, expected);
    }
}
