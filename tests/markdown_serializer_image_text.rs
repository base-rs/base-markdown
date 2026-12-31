// Released under the MIT License.
// Copyright, 2026-2027, by Samuel Williams.

//! Image text is written as phrasing, like link text, so every shape the parser gives it, such as
//! footnote calls, links and images in it, reads back as itself (#190).

mod support;
use base_markdown::{
    normalize_markdown, to_html_with_options, to_markdown, Document, Options, ParseOptions,
};
use pretty_assertions::assert_eq;
use support::fixture::canonical;
use support::linear::{assert_linear, timed};

/// Parse `source`, normalize it and write it, then check that what is written reads back as the
/// same tree, renders the same HTML and is written again the same.
fn round_trip(source: &str) -> String {
    let options = Options::gfm();
    let document = support::normalized(Document::parse(source, &options.parse).unwrap());
    let markdown = to_markdown(&document).unwrap();
    let reparsed = Document::parse(markdown.as_str(), &options.parse).unwrap();
    assert_eq!(canonical(&reparsed), canonical(&document), "{source:?}");
    let html = |value: &str| to_html_with_options(value, &options);
    assert_eq!(
        html(&markdown).trim_end(),
        html(source).trim_end(),
        "{source:?}"
    );
    let reparsed = support::normalized(reparsed);
    assert_eq!(to_markdown(&reparsed).unwrap(), markdown, "{source:?}");
    markdown
}

#[test]
fn footnote_calls_in_image_text_are_written() {
    for (source, expected) in [
        // The issue's reproducer, which was written `![see ](/u)`.
        (
            "![see [^1]](/u)\n\n[^1]: x\n",
            "![see [^1]](/u)\n\n[^1]: x\n",
        ),
        ("![[^1]](/u)\n\n[^1]: x\n", "![[^1]](/u)\n\n[^1]: x\n"),
        (
            "![a [^1] b [^1]][r]\n\n[r]: /u\n[^1]: x\n",
            "![a [^1] b [^1]][r]\n\n[r]: /u\n\n[^1]: x\n",
        ),
        (
            "| ![a [^1]](/i) |\n| - |\n\n[^1]: x\n",
            "| ![a [^1]](/i) |\n| --- |\n\n[^1]: x\n",
        ),
        (
            "# ![a [^1]](/i)\n\n[^1]: x\n",
            "# ![a [^1]](/i)\n\n[^1]: x\n",
        ),
        // A `:` after a call at the start of a line in image text would start a definition.
        (
            "![a  \n[^1]\\: x](/i)\n\n[^1]: n\n",
            "![a\\\n[^1]\\: x](/i)\n\n[^1]: n\n",
        ),
        // Without a definition, `[^1]` is text, and stays text.
        ("![see [^1]](/u)\n", "![see \\[^1\\]](/u)\n"),
    ] {
        assert_eq!(round_trip(source), expected, "{source:?}");
    }
}

#[test]
fn links_and_images_in_image_text_are_written() {
    for (source, expected) in [
        // The issue's reproducer, which was written `![a b](/i)`.
        ("![a [b](/v)](/i)", "![a [b](/v)](/i)\n"),
        ("![a ![b](/v)](/i)", "![a ![b](/v)](/i)\n"),
        // `[` in a destination in image text is not escaped, as in a paragraph.
        ("![a [b](/v[x)](/i)", "![a [b](/v[x)](/i)\n"),
        ("![[a](/b)[c](/d)](/i)", "![[a](/b)[c](/d)](/i)\n"),
        ("![![![a](b)](c)](d)", "![![![a](b)](c)](d)\n"),
        (
            "![a *b ![c *d*](e) f* g](u)",
            // Emphasis in emphasis is unwrapped, through the image between them.
            "![a *b ![c d](e) f* g](u)\n",
        ),
        (
            "![a [b](/v)][r]\n\n[r]: /i\n",
            "![a [b](/v)][r]\n\n[r]: /i\n",
        ),
        // References in image text keep their form.
        (
            "![a [b][r]](/i)\n\n[r]: /v\n",
            "![a [b][r]](/i)\n\n[r]: /v\n",
        ),
        ("![a [r][]](/i)\n\n[r]: /v\n", "![a [r][]](/i)\n\n[r]: /v\n"),
        ("![a [r]](/i)\n\n[r]: /v\n", "![a [r]](/i)\n\n[r]: /v\n"),
        ("![a ![r]](/i)\n\n[r]: /v\n", "![a ![r]](/i)\n\n[r]: /v\n"),
        // A `(` after a shortcut reference would make it a resource.
        (
            "![a [r]\\(x)](u)\n\n[r]: /a\n",
            "![a [r]\\(x)](u)\n\n[r]: /a\n",
        ),
        (
            "[a ![r]\\(x)](u)\n\n[r]: /a\n",
            "[a ![r]\\(x)](u)\n\n[r]: /a\n",
        ),
        // Autolinks, but no literals, which do not form in image text, as in link text.
        ("![a <http://x.y> b](/i)", "![a <http://x.y> b](/i)\n"),
        ("![<x@y.z>](/i)", "![<x@y.z>](/i)\n"),
        ("![www.x.com](/i)", "![www.x.com](/i)\n"),
        ("![a www.x.com b](/i)", "![a www.x.com b](/i)\n"),
        ("![a https://x.y/z](/i)", "![a https://x.y/z](/i)\n"),
        ("![a x@y.z](/i)", "![a x@y.z](/i)\n"),
        ("![a www.x.com.](/i)", "![a www.x.com.](/i)\n"),
        ("![a www.x.com*b*](/i)", "![a www.x.com*b*](/i)\n"),
        ("![a https://x.y`b`](/i)", "![a https://x.y`b`](/i)\n"),
        (
            "![a [www.x.com](https://www.x.com).](/i)",
            "![a [www.x.com](https://www.x.com).](/i)\n",
        ),
        ("[![<http://x.y>](/i)](/l)", "[![<http://x.y>](/i)](/l)\n"),
        ("[![www.x.com](/i)](/l)", "[![www.x.com](/i)](/l)\n"),
    ] {
        assert_eq!(round_trip(source), expected, "{source:?}");
    }
}

#[test]
fn other_phrasing_in_image_text_is_written() {
    for (source, expected) in [
        ("![*a* **b**](/i)", "![*a* **b**](/i)\n"),
        ("![~~d~~](/i)", "![~~d~~](/i)\n"),
        ("![`c`](/i)", "![`c`](/i)\n"),
        ("![<b>](/i)", "![<b>](/i)\n"),
        ("![a  \nb](/i)", "![a\\\nb](/i)\n"),
        ("![a\nb](/i)", "![a\nb](/i)\n"),
        ("![a\nb](u)\n===", "![a\nb](u)\n=====\n"),
        // `![^` starts no image.
        ("![\\^a](/i)", "![\\^a](/i)\n"),
        ("![\\^a](/i)\n\n[^a]: x\n", "![\\^a](/i)\n\n[^a]: x\n"),
    ] {
        assert_eq!(round_trip(source), expected, "{source:?}");
    }
}

#[test]
fn literal_shaped_text_before_the_end_of_image_text_is_text() {
    // No literal forms in image text, so text shaped like one before its end, or before a soft
    // break, which unwrapping writes as a space before more content and keeps at the end of the
    // block, is written as it is.
    for (source, expected) in [
        ("![x@y.z ](u)", "![x@y.z ](u)\n"),
        ("![www.x.com\t](u)", "![www.x.com\t](u)\n"),
        ("![a\nx@y.z ](u)", "![a\nx@y.z ](u)\n"),
    ] {
        assert_eq!(round_trip(source), expected, "{source:?}");
    }
    for (source, expected) in [
        ("![x@y.z\n](u) b", "![x@y.z ](u) b\n"),
        ("![ www.x.com\n](u) b", "![ www.x.com ](u) b\n"),
        ("> ![https://a.b\n](u) b", "> ![https://a.b ](u) b\n"),
        ("![x@y.z\n](u)", "![x@y.z\n](u)\n"),
    ] {
        let markdown = normalize_markdown(source).unwrap();
        assert_eq!(markdown, expected, "{source:?}");
        assert_eq!(
            normalize_markdown(&markdown).unwrap(),
            markdown,
            "{source:?}"
        );
    }
}

#[test]
fn image_text_html_is_its_plain_text() {
    // HTML alt text is the plain text of the image text, whatever it holds.
    let html = to_html_with_options(
        "![a [b](/v) ![c](/w) *d* [^1]](/i)\n\n[^1]: x\n",
        &Options::gfm(),
    );
    assert!(
        html.starts_with("<p><img src=\"/i\" alt=\"a b c d \" /></p>"),
        "{}",
        html
    );
}

#[test]
fn images_nested_in_images_read_back_up_to_the_limit() {
    // The paragraph and each image count one level, and the text in the innermost one more.
    let nested = |depth: usize| format!("{}a{}", "![".repeat(depth), "](u)".repeat(depth));
    let source = nested(126);
    assert_eq!(round_trip(&source), format!("{source}\n"));
    // Deeper, it is an error like any content nested too deep, not a panic.
    let error = normalize_markdown(&nested(200)).unwrap_err();
    assert_eq!(error.rule_id, "nesting-too-deep");
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn image_text_is_linear() {
    let options = ParseOptions::gfm();
    let check = |source: &str| {
        let document =
            support::session::normalized_once(Document::parse(source, &options).unwrap());
        let markdown = to_markdown(&document).unwrap();
        assert_eq!(markdown, format!("{source}\n"));
    };
    // A long chain of links, calls and images in one image's text.
    assert_linear("links in image text", 1 << 6, |size| {
        let source = format!(
            "![{}](/i)\n\n[^1]: x",
            "[a](/v) ![b](/w) [^1] *c* ".repeat(size)
        );
        timed(|| check(&source))
    });
    // Images nested in images, as deep as they can be written, each with a link in its text, side
    // by side. The size is how deep each nest is, so it grows up to the limit.
    assert_linear("images in image text", 15, |size| {
        let nest = format!("{}a{}", "![[l](/v) ".repeat(size), "](u)".repeat(size));
        let source = vec![nest; 8].join(" ");
        timed(|| check(&source))
    });
}

/// A hard break in image text renders as a space in the alternative text whatever made it, as
/// cmark-gfm renders one: a parsed hard break, which holds its line ending, and one that an edit
/// appends, so a tree renders as its written form does (#528). A line ending in text after it is
/// content, which renders as a space too.
#[test]
fn hard_breaks_in_image_text_render_as_a_space_whatever_made_them() {
    use base_markdown::stream::{Event, EventKind, Tag, TagKind, Target, Text};
    use base_markdown::{DocumentBuilder, LineEnding};
    let options = Options::gfm();
    let alt = |html: &str| {
        let start = html.find("alt=\"").expect("an image") + 5;
        html[start..start + html[start..].find('"').unwrap()].to_owned()
    };
    let rendered = |document: &Document<String>| {
        let mut output = String::new();
        document.render_html(&options.compile, &mut output).unwrap();
        output
    };
    for source in ["![a\\\nb](/i)\n", "![a  \nb](/i)\n"] {
        assert_eq!(alt(&to_html_with_options(source, &options)), "a b");
    }
    let text = |value: &str| EventKind::Text(Text::from(value.to_owned()));
    let line_ending = || EventKind::Text(Text::from("\n".to_owned()));
    for (children, normalize, expected) in [
        (
            vec![EventKind::HardBreak, EventKind::HardBreak],
            false,
            "  ",
        ),
        (
            vec![text("a"), EventKind::HardBreak, text("b")],
            false,
            "a b",
        ),
        // A line ending in text after one, which normalizing keeps, renders as a space of its own.
        (
            vec![text("a"), EventKind::HardBreak, line_ending(), text("b")],
            true,
            "a  b",
        ),
        (vec![text("a"), EventKind::HardBreak], false, "a "),
    ] {
        // The image of `![x](/i)` with `children` in place of its text, given as events, as
        // edits, whose commit normalizes, would not leave a tree that is not normalized.
        let mut events = vec![
            EventKind::Start(Tag::Document {
                line_ending: Some(LineEnding::LineFeed),
                frontmatter: None,
            }),
            EventKind::Start(Tag::Paragraph),
            EventKind::Start(Tag::Image(Target::Resource {
                destination: Text::from("/i".to_owned()),
                title: None,
            })),
        ];
        events.extend(children.clone());
        events.push(EventKind::End(TagKind::Image));
        events.push(EventKind::End(TagKind::Paragraph));
        events.push(EventKind::Separator {
            value: Text::from("\n".to_owned()),
            conditional: false,
        });
        events.push(EventKind::End(TagKind::Document));
        let mut builder = DocumentBuilder::with_options(options.parse.clone());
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
                |editor| {
                    let document = if normalize {
                        support::session::normalize_and_commit(editor)
                    } else {
                        support::session::commit_unchanged(editor)
                    };
                    let html = rendered(&document);
                    assert_eq!(alt(&html), expected, "{children:?}");
                    let markdown = to_markdown(&document).unwrap();
                    assert_eq!(
                        to_html_with_options(&markdown, &options),
                        html,
                        "{children:?} written {markdown:?}"
                    );
                },
            )
            .unwrap();
    }
}

/// A line ending in text in image text is written as it is, which reads back as that text, but
/// after another, where it is written `&#xA;`, as two would make a blank line, as in link text and
/// everywhere in phrasing; the alternative text renders it as a space (#483).
#[test]
fn line_endings_in_image_text_are_written_as_they_are() {
    for (source, expected) in [
        ("![a&#10;b](u)\n", "![a\nb](u)\n"),
        ("![*a&#10;b*](u)\n", "![*a\nb*](u)\n"),
        ("[![a&#10;b](v)](u)\n", "[![a\nb](v)](u)\n"),
        ("![a&#10;&#10;b](u)\n", "![a\n&#xA;b](u)\n"),
        ("![a&#10;\nb](u)\n", "![a\n&#xA;b](u)\n"),
        ("![a\\\n&#10;b](u)\n", "![a\\\n&#xA;b](u)\n"),
        ("![a&#10;b][r]\n\n[r]: u\n", "![a\nb][r]\n\n[r]: u\n"),
        ("![a\nb](u)\n", "![a\nb](u)\n"),
        ("[a&#10;b](u)\n", "[a\nb](u)\n"),
    ] {
        assert_eq!(round_trip(source), expected, "{source:?}");
        for parse in [ParseOptions::default(), ParseOptions::commonmark()] {
            for options in [
                base_markdown::MarkdownOptions::default(),
                base_markdown::MarkdownOptions {
                    line_wrapping: base_markdown::LineWrapping::Unwrap,
                    ..base_markdown::MarkdownOptions::default()
                },
            ] {
                let document = Document::parse(source, &parse).unwrap();
                assert!(
                    matches!(
                        support::round_trip::round_trip(document, &options, false),
                        support::round_trip::Outcome::Pass
                    ),
                    "{:?}",
                    source
                );
            }
        }
    }
}
