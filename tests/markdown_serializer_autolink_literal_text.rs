// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! Text is literal: whatever a text node holds reads back as that text, never as a GFM literal
//! autolink, so the serializer escapes what would start one.
use base_markdown::stream::EventKind;
use base_markdown::{to_markdown, Document, NodeId, ParseOptions};
use pretty_assertions::assert_eq;

mod support;
use support::fixture::canonical;
use support::linear::{assert_linear, timed};
use support::session::{Read, Tree};

fn parse(source: &str) -> Document<String> {
    Document::parse(source.to_owned(), &ParseOptions::default()).unwrap()
}

/// The text nodes of `document`, in order.
fn texts<'id>(document: &impl Read<'id>) -> Vec<NodeId<'id>> {
    document
        .descendants(document.root_id())
        .filter(|&id| matches!(document.node(id).unwrap().kind(), EventKind::Text(_)))
        .collect()
}

/// Parse `source`, set the text that reads `placeholder` to `value` and normalize.
fn with_text(source: &str, placeholder: &str, value: &str) -> Document<String> {
    let document = parse(source);
    document.edit(Default::default(), |mut editor| {
        let id = texts(&editor)
            .into_iter()
            .find(|&id| matches!(editor.node(id).unwrap().kind(), EventKind::Text(text) if text.resolve(editor.source()).ok() == Some(placeholder)))
            .unwrap_or_else(|| panic!("{:?} has the text {:?}", source, placeholder));
        editor.set_text(id, value).unwrap();
        // The commit normalizes.
        editor.commit()
    })
}

/// `document` serializes to `expected`, which reads back as the same tree and serializes back to
/// itself.
fn assert_round_trip(document: &Document<String>, expected: &str) {
    let markdown = to_markdown(document).unwrap();
    assert_eq!(markdown, expected);
    let reparsed = support::normalized(parse(&markdown));
    assert_eq!(canonical(&reparsed), canonical(document), "{markdown:?}");
    assert_eq!(to_markdown(&reparsed).unwrap(), markdown);
}

/// Each `(value, expected)` as the whole text of a paragraph.
fn assert_paragraphs(cases: &[(&str, &str)]) {
    for (value, expected) in cases {
        assert_round_trip(&with_text("x\n", "x", value), &format!("{expected}\n"));
    }
}

#[test]
fn www_literals_escape_the_dot_after_www() {
    assert_paragraphs(&[
        (
            "Visit www.google.com for more details.",
            "Visit www\\.google.com for more details.",
        ),
        ("www.a.b", "www\\.a.b"),
        ("WWW.a.b", "WWW\\.a.b"),
        ("Www.a.b/c?d=e", "Www\\.a.b/c?d=e"),
        ("www.a", "www\\.a"),
        ("www.a.b.", "www\\.a.b."),
        ("www.點看.com", "www\\.點看.com"),
    ]);
}

#[test]
fn scheme_literals_escape_the_colon() {
    assert_paragraphs(&[
        ("see https://x.org/a", "see https\\://x.org/a"),
        ("http://x.org", "http\\://x.org"),
        ("HTTPS://X.ORG", "HTTPS\\://X.ORG"),
        ("ftp://x.org", "ftp\\://x.org"),
        ("sftp://x.org", "sftp\\://x.org"),
        ("ssh://x.org", "ssh\\://x.org"),
        ("irc://x.org", "irc\\://x.org"),
        ("ircs://x.org", "ircs\\://x.org"),
        // A scheme starts after any byte that is not a letter.
        ("1http://x.org", "1http\\://x.org"),
        ("a.http://x.org", "a.http\\://x.org"),
    ]);
}

#[test]
fn email_literals_escape_the_at_sign() {
    assert_paragraphs(&[
        ("mail a@b.co today", "mail a\\@b.co today"),
        ("a.b-c_d+e@f.gh", "a.b-c_d+e\\@f.gh"),
        // The address protocols are part of the literal, and still read as one when their colon
        // is escaped, so the `@` is.
        ("mailto:a@b.co", "mailto:a\\@b.co"),
        ("xmpp:a@b.co/r", "xmpp:a\\@b.co/r"),
        // A domain that runs into the next `@`, escaped or not, is none, so only that `@` forms an
        // email and is escaped (#301, #360).
        ("a@b.c.d@e.f", "a@b.c.d\\@e.f"),
        ("a@b.c@d.ef", "a@b.c\\@d.ef"),
        ("a@b@c.d", "a@b\\@c.d"),
        // After `/`, and a backslash before a letter, which escapes nothing (#302).
        ("/a@b.co", "/a\\@b.co"),
        ("x\\a@b.co", "x\\a\\@b.co"),
    ]);
}

#[test]
fn text_that_forms_no_literal_is_unchanged() {
    for value in [
        "awww.a.b",
        "a.www.b.c",
        "!www.a.b",
        "www.",
        // `www.` needs a domain after it.
        "www. a",
        "www.)",
        "www.#a",
        "www.-",
        "www.a_b.c_d",
        // Domains are host names.
        "www.a_b.c",
        "www.-a.b",
        "www.a-.b",
        "www.a..b",
        "https://a_b.c",
        "http://-a.b",
        "a@b_c.de",
        "a@-b.cd",
        "a_b@c_d.ef",
        "www.a..)@b.cd",
        "ahttp://x.org",
        "gopher://x.org",
        "tel://123",
        "http:/x.org",
        "http://",
        "a@b",
        "a@b.",
        "@b.co",
        "a@b.c@d",
        "mailto:a",
        "x.org",
        "a: b. c",
    ] {
        assert_round_trip(&with_text("x\n", "x", value), &format!("{value}\n"));
    }
}

#[test]
fn literals_that_form_once_another_is_escaped_are_escaped() {
    assert_paragraphs(&[
        // The `www` would be inside the scheme literal.
        ("http://a.b/(www.c.d", "http\\://a.b/(www\\.c.d"),
        // The email would be inside the `www` literal.
        ("(www.a@b.cd", "(www\\.a\\@b.cd"),
        // The escaped `_` ends the `www` literal, which leaves out the dot before it, and the email
        // is read through both escapes (#360).
        ("www.a._@b.cd", "www\\.a.\\_\\@b.cd"),
        // The second `www` is in the domain of the first, which an escape would end.
        ("www.x_www.y", "www.x_www\\.y"),
        // The escaped `@` ends the `www` literal before the empty labels, which leaves a domain.
        ("www.a..@b.cd", "www\\.a..\\@b.cd"),
        (
            "www.a..@b.cd www.c-.@d.ef",
            "www\\.a..\\@b.cd www.c-.\\@d.ef",
        ),
        // A `+` in the local part ends the domain, and is not trailing punctuation.
        ("www.a..+x@b.cd", "www.a..+x\\@b.cd"),
        (
            "several www.a.b, c@d.ef and http://g.h",
            "several www\\.a.b, c\\@d.ef and http\\://g.h",
        ),
    ]);
}

#[test]
fn an_escaped_at_sign_keeps_an_email_autolink_from_forming() {
    // The `<` needs no escape once the `@` of the email autolink has one.
    assert_paragraphs(&[
        ("<1@b.c>", "<1\\@b.c>"),
        // An email autolink with no literal in it keeps the escape before its `<`.
        ("a@b.co <x@y> <1@b.c>", "a\\@b.co \\<x@y> <1\\@b.c>"),
        ("www.a.b <1@b.c> <x@y>", "www\\.a.b <1\\@b.c> \\<x@y>"),
    ]);
}

#[test]
fn www_starts_a_literal_only_after_whitespace_or_some_punctuation() {
    assert_paragraphs(&[
        ("(www.a.b)", "(www\\.a.b)"),
        ("x*www.a.b", "x\\*www\\.a.b"),
        ("x_www.a.b", "x_www\\.a.b"),
        // A single `~` in a word pairs with no other where `~~` forms strikethrough (#293).
        ("x~www.a.b", "x~www\\.a.b"),
        ("x\twww.a.b", "x\twww\\.a.b"),
        // Not after `]` or an escaped `[`, as in cmark-gfm (#298).
        ("x]www.a.b", "x]www.a.b"),
        ("x[www.a.b", "x\\[www.a.b"),
    ]);
    // After a soft or hard break. A line ending in text is written `&#xA;`, after which none forms.
    assert_round_trip(&with_text("a\nx\n", "x", "www.b.c"), "a\nwww\\.b.c\n");
    assert_round_trip(&with_text("x\n", "x", "a\nwww.b.c"), "a&#xA;www.b.c\n");
    assert_round_trip(&with_text("x\n", "x", "www.\na"), "www.&#xA;a\n");
    assert_round_trip(&with_text("a\\\nx\n", "x", "www.b.c"), "a\\\nwww\\.b.c\n");
}

#[test]
fn literals_next_to_attention() {
    // After the closing sequence, `www` can start a literal; inside, the text starts after the
    // opening one.
    assert_round_trip(&with_text("*a*x\n", "x", "www.b.c"), "*a*www\\.b.c\n");
    assert_round_trip(&with_text("~~a~~x\n", "x", "www.b.c"), "~~a~~www\\.b.c\n");
    assert_round_trip(&with_text("*x*\n", "x", "www.b.c"), "*www\\.b.c*\n");
    assert_round_trip(&with_text("**x**\n", "x", "a@b.co"), "**a\\@b.co**\n");
    assert_round_trip(&with_text("x*a*\n", "x", "http://b.c"), "http\\://b.c*a*\n");
}

#[test]
fn literals_next_to_other_nodes() {
    // `www` cannot start a literal after a code span, but a scheme can.
    assert_round_trip(&with_text("`c`x\n", "x", "www.a.b"), "`c`www.a.b\n");
    assert_round_trip(&with_text("`c`x\n", "x", "http://a.b"), "`c`http\\://a.b\n");
    assert_round_trip(&with_text("[a](b)x\n", "x", "c@d.ef"), "[a](b)c\\@d.ef\n");
}

#[test]
fn literal_before_a_code_span_keeps_the_code_span() {
    // A literal runs to whitespace or `<`, so it would take the backtick and leave the code as
    // raw HTML (#97).
    let document = with_text("Use `<script>` here.\n", "Use ", "Use https://a.b");
    assert_round_trip(&document, "Use https\\://a.b`<script>` here.\n");
    let document = with_text("Use `<script>` here.\n", "Use ", "Use www.a.b");
    assert_round_trip(&document, "Use www\\.a.b`<script>` here.\n");
}

#[test]
fn literals_cannot_form_in_link_text() {
    assert_round_trip(&with_text("[x](y)\n", "x", "www.a.b"), "[www.a.b](y)\n");
    assert_round_trip(
        &with_text("[x](y)\n", "x", "https://a.b"),
        "[https://a.b](y)\n",
    );
    assert_round_trip(&with_text("[x](y)\n", "x", "a@b.co"), "[a@b.co](y)\n");
    assert_round_trip(&with_text("[*x*](y)\n", "x", "a@b.co"), "[*a@b.co*](y)\n");
}

#[test]
fn literals_in_headings_and_table_cells() {
    assert_round_trip(&with_text("# x\n", "x", "www.a.b"), "# www\\.a.b\n");
    assert_round_trip(&with_text("x\n=\n", "x", "a@b.co"), "# a\\@b.co\n");
    assert_round_trip(
        &with_text("| x |\n| - |\n| y |\n", "y", "www.a.b"),
        "| x |\n| --- |\n| www\\.a.b |\n",
    );
    assert_round_trip(
        &with_text("| x |\n| - |\n| y |\n", "x", "see http://a.b"),
        "| see http\\://a.b |\n| --- |\n| y |\n",
    );
}

#[test]
fn literals_after_trimmed_leading_whitespace() {
    // Normalizing trims the space before `www`, which leaves it at the start of the paragraph.
    let document = support::normalized(parse("&#x20;www.a.b\n"));
    let markdown = to_markdown(&document).unwrap();
    let reparsed = support::normalized(parse(&markdown));
    assert_eq!(canonical(&reparsed), canonical(&document), "{markdown:?}");
}

#[test]
fn parsed_literals_are_links_and_are_written_as_they_were() {
    for source in [
        "Visit www.google.com for more details.\n",
        "a www.b.c and d@e.fg and https://h.i/j\n",
        "`c`www.a.b and !www.c.d\n",
        "mailto:a@b.co and xmpp:c@d.ef/g\n",
        "| a |\n| --- |\n| www.b.c |\n",
        "# see http://a.b\n",
        // Image text forms no literal, so its text is written as it is.
        "![www.a.b and c@d.ef](g)\n",
    ] {
        let document = support::normalized(parse(source));
        assert_eq!(to_markdown(&document).unwrap(), source);
    }
}

#[test]
fn emails_a_www_literal_would_take_are_written_as_autolinks() {
    // No `www.` literal starts after a pending opener, so the email there takes `www.`, which
    // would read as a `www.` literal written bare.
    for (source, expected) in [
        ("[ __www.xa@b.c\n", "\\[ <__www.xa@b.c>\n"),
        ("[ www.a@b.cd\n", "\\[ <www.a@b.cd>\n"),
        ("[ _www.a@b.cd\n", "\\[ <_www.a@b.cd>\n"),
        // The same holds for a `www.` literal in an `xmpp:` resource.
        ("[ xmpp:a@b.cd/_www.e.fg\n", "\\[ <xmpp:a@b.cd/_www.e.fg>\n"),
    ] {
        let document = support::normalized(parse(source));
        assert_round_trip(&document, expected);
    }
}

#[test]
fn emails_no_www_literal_takes_are_written_bare() {
    // The `www.` domain in each is invalid, so no `www.` literal forms: the parser reads the
    // email, and so does it when the email is written bare, but for one that starts with a `_`
    // that can open emphasis, which a later run could close, which is written `<…>`.
    for (source, expected) in [
        ("www.a.@b.cd\n", "www.a.@b.cd\n"),
        ("x www.a_@b.cd y\n", "x www.a_@b.cd y\n"),
        ("a_www.b.@c.de\n", "a_www.b.@c.de\n"),
        ("www.a..@b.cd\n", "www.a..@b.cd\n"),
        ("x _www.a.@b.cd\n", "x <_www.a.@b.cd>\n"),
        ("x www.a_www.b_c@d.ef y\n", "x www.a_www.b_c@d.ef y\n"),
    ] {
        let document = support::normalized(parse(source));
        let links = document
            .root()
            .descendants()
            .filter(|node| {
                matches!(
                    node.kind(),
                    EventKind::Start(base_markdown::stream::Tag::Link(_))
                )
            })
            .count();
        assert_eq!(links, 1, "{source:?}");
        assert_round_trip(&document, expected);
    }
}

#[test]
#[cfg_attr(not(linear_time), ignore = "timing")]
fn literal_scans_stay_linear() {
    // Eight times the input takes about eight times as long, whether the text is one node or,
    // without normalizing, many nodes split at escapes. A domain that starts inside one already
    // scanned is not scanned again (`www.a_`), and the markers in the siblings of a text split at
    // escapes are scanned from where the last scan stopped (`www\.a `, `x\@y.z`).
    let time = |unit: &str, count: usize, normalize: bool| {
        let source = unit.repeat(count) + "\n";
        let mut document = Document::parse(source.as_str(), &ParseOptions::gfm()).unwrap();
        if normalize {
            document = support::normalized(document);
        }
        timed(|| {
            to_markdown(&document).unwrap();
        })
    };
    for (unit, normalize) in [("www.a_", true), ("www\\.a ", false), ("x\\@y.z", false)] {
        assert_linear(unit, 1 << 8, |count| time(unit, count, normalize));
    }
}

#[test]
fn www_at_the_end_of_text_needs_no_escape() {
    // `www.` needs a domain after it, and what follows text is another node, so `www.` at the end
    // of a text node never links, whatever follows it.
    for source in [
        "x www\\.\nb\n",
        "**www\\.**\n",
        "~~www\\.~~\n",
        "www\\.*a*\n",
        "www\\.`x`\n",
        "(www\\.*![a](http://a.b)*\n",
        "a www\\.<b>\n",
        "a www\\.[^1]\n\n[^1]: c\n",
    ] {
        let document = support::normalized(parse(source));
        let markdown = to_markdown(&document).unwrap();
        assert_eq!(markdown, source.replace("www\\.", "www."), "{:?}", source);
        assert_round_trip(&document, &markdown);
    }
    // Built by hand, and in attention that `_` is chosen for.
    use support::fixture::{Emphasis, Node, Paragraph, Strong, Text};
    let text = |value: &str| {
        Node::Text(Text {
            value: value.into(),
            position: None,
        })
    };
    for tree in [
        Node::Paragraph(Paragraph {
            children: vec![text("x www.\nb")],
            position: None,
        }),
        Node::Paragraph(Paragraph {
            children: vec![
                Node::Strong(Strong {
                    children: vec![text("a")],
                    position: None,
                }),
                Node::Emphasis(Emphasis {
                    children: vec![text("wWw.")],
                    position: None,
                }),
            ],
            position: None,
        }),
    ] {
        let first = support::fixture::to_markdown(&tree).unwrap();
        let reparsed = support::normalized(parse(&first));
        assert!(
            !canonical(&reparsed)
                .iter()
                .any(|line| line.starts_with("Link")),
            "{:?}",
            first
        );
        assert_eq!(to_markdown(&reparsed).unwrap(), first);
    }
}

#[test]
fn literals_in_image_text() {
    // No literal forms in image text, as in link text, so its text is written as it is.
    assert_round_trip(&with_text("![x](u)\n", "x", "www.a.b"), "![www.a.b](u)\n");
    assert_round_trip(
        &with_text("![x](u)\n", "x", "see https://a.b"),
        "![see https://a.b](u)\n",
    );
    assert_round_trip(&with_text("![a\\@b.c](u)\n", "a", "a"), "![a@b.c](u)\n");
    assert_round_trip(
        &with_text("![x](u)\n", "x", "c@d.ef www.a.b http://c.d"),
        "![c@d.ef www.a.b http://c.d](u)\n",
    );
    assert_round_trip(
        &with_text("[![x](i)](u)\n", "x", "www.a.b"),
        "[![www.a.b](i)](u)\n",
    );
    // Its bytes stay open to emphasis and code spans.
    assert_round_trip(
        &with_text("![x *y*](u)\n", "x ", "http://a.b"),
        "![http://a.b*y*](u)\n",
    );
}

#[test]
fn literals_are_judged_after_attention_encodes_the_first_character() {
    // The `w` next to the closing sequence is written as a reference, which leaves no `www`.
    for (source, expected) in [
        ("***.***&#x77;ww.a.b\n", "*__.__*&#x77;ww.a.b\n"),
        ("**.**&#x77;ww.a.b\n", "**.**&#x77;ww.a.b\n"),
    ] {
        let document = support::normalized(parse(source));
        let markdown = to_markdown(&document).unwrap();
        assert_eq!(markdown, expected, "{:?}", source);
        assert_round_trip(&document, &markdown);
        // Without normalizing, the reference splits the text, which is written the same.
        let reparsed = parse(&markdown);
        assert_eq!(to_markdown(&reparsed).unwrap(), markdown, "{:?}", source);
    }
}

#[test]
fn a_prefix_before_underscore_attention_needs_no_escape() {
    // The domain that `_` attention would continue starts with `_`, which no host name has.
    use support::fixture::{Emphasis, Node, Paragraph, Strong, Text};
    let text = |value: &str| {
        Node::Text(Text {
            value: value.into(),
            position: None,
        })
    };
    let options = base_markdown::MarkdownOptions {
        emphasis: '_',
        strong: '_',
        ..Default::default()
    };
    for prefix in ["x www.", "x www.-", "x www..", "x http://", "x https://"] {
        for strong in [false, true] {
            let inner = vec![text("a.b.c")];
            let attention = if strong {
                Node::Strong(Strong {
                    children: inner,
                    position: None,
                })
            } else {
                Node::Emphasis(Emphasis {
                    children: inner,
                    position: None,
                })
            };
            let tree = Node::Paragraph(Paragraph {
                children: vec![text(prefix), attention],
                position: None,
            });
            let first = support::fixture::to_markdown_with_options(&tree, &options).unwrap();
            let marker = if strong { "__" } else { "_" };
            assert_eq!(first, format!("{prefix}{marker}a.b.c{marker}\n"));
            let reparsed = support::normalized(parse(&first));
            assert!(
                !canonical(&reparsed)
                    .iter()
                    .any(|line| line.starts_with("Link")),
                "{:?}",
                first
            );
            let again = support::fixture::to_markdown_with_options(&reparsed, &options).unwrap();
            assert_eq!(again, first);
        }
    }
}

/// An email is read through the escape after `www`, as through any other (#360), so that escape
/// changes no email: `xmpp:a@b.c/r_www.a.b/(x)` forms no literal after a pending opener, and,
/// written with `www\.`, its resource still ends in `/`, which an email's does not, while an email
/// valid through the `www` literal's domain is escaped as it is valid either way.
#[test]
fn escapes_after_www_change_no_email() {
    for (source, expected) in [
        (
            "**[xmpp:a@b.c/r_www.a.b/(x)",
            "\\*\\*\\[xmpp:a@b.c/r_www\\.a.b/(x)\n",
        ),
        (
            "[-xmpp:a@b.c/r__www.a.b/(x)&#x61;)",
            "\\[-xmpp:a@b.c/r__www\\.a.b/(x)a)\n",
        ),
        (
            "[[xmpp:a@b.c/rWWW.a.b_www.a.b/(x)&#x61;",
            "\\[\\[xmpp:a@b.c/rWWW.a.b_www\\.a.b/(x)a\n",
        ),
        // An email with `_` in its domain is none, through the escape or not.
        ("[a@b.c_www.d.e", "\\[a@b.c_www\\.d.e\n"),
    ] {
        let document = support::normalized(parse(source));
        assert_round_trip(&document, expected);
    }
    assert_paragraphs(&[
        ("xmpp:a@b.c/r_www.a.b", "xmpp:a\\@b.c/r_www\\.a.b"),
        ("a@b-www.d.e", "a\\@b-www.d.e"),
        ("x a@b.c_www.d.ef", "x a@b.c_www\\.d.ef"),
    ]);
}

/// The escape before the `<` of an email autolink that a literal's escape keeps from forming is
/// dropped where the output holds it, which edits to the text since it was written move, as
/// attention encoding its first character does, so the text keeps every character (#489).
#[test]
fn dropped_email_escapes_move_with_edits_to_the_start_of_text() {
    for (source, expected) in [
        (
            "*]*&#97;@b.c&gt;&lt;-x@b.c&gt;\n",
            "*]*&#x61;\\@b.c><-x\\@b.c>\n",
        ),
        (
            "*]*&#97;bcdefg:hij&lt;-x@b.c&gt;\n",
            "*]*&#x61;bcdefg:hij<-x\\@b.c>\n",
        ),
        ("*]*&#97;b:c&lt;-x@b.c&gt;\n", "*]*&#x61;b:c<-x\\@b.c>\n"),
        (
            "*]*&#97;_b@c.d \\<1@e.f>\n",
            "*]*&#x61;\\_b\\@c.d <1\\@e.f>\n",
        ),
        (
            "**]**&#97;www.b.c \\<-x@b.c>\n",
            "**]**&#x61;www.b.c <-x\\@b.c>\n",
        ),
    ] {
        let options = ParseOptions::commonmark();
        let document = support::normalized(Document::parse(source.to_owned(), &options).unwrap());
        let markdown = to_markdown(&document).unwrap();
        assert_eq!(markdown, expected, "{:?}", source);
        let reparsed = support::normalized(Document::parse(markdown.clone(), &options).unwrap());
        assert_eq!(canonical(&reparsed), canonical(&document), "{:?}", source);
    }
}
