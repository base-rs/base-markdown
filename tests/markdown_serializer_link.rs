// Released under the MIT License.
// Copyright, 2024, by Bnchi.
// Copyright, 2024, by Titus Wormer.
// Copyright, 2026, by Samuel Williams.

mod support;
// The sweep sizes, which `cargo bake test:fuzz` finds by this module and runs at their full size.
#[path = "support/sweep.rs"]
mod sweep;
use base_markdown::markdown::Options;
use base_markdown::{
    to_html_with_options, AlignKind, Document, Options as HtmlOptions, ParseOptions,
};
use pretty_assertions::assert_eq;
use support::fixture::{to_markdown as to, to_markdown_with_options as to_md_with_opts};
use support::fixture::{with_link_form, Link, Node, Table, TableCell, TableRow, Text};
use support::session::{Read, Tree};

/// Serialize a fixture whose links were authored as autolinks in angle brackets.
fn angle(node: &Node) -> Result<String, base_markdown::message::Message> {
    to(&with_link_form(node, base_markdown::LinkForm::Angle))
}

fn angle_with_options(
    node: &Node,
    options: &Options,
) -> Result<String, base_markdown::message::Message> {
    to_md_with_opts(
        &with_link_form(node, base_markdown::LinkForm::Angle),
        options,
    )
}

#[test]
fn text() {
    assert_eq!(
        to(&Node::Link(Link {
            children: Vec::new(),
            position: None,
            url: String::new(),
            title: None
        }))
        .unwrap(),
        "[]()\n",
        "should support a link"
    );

    assert_eq!(
        to(&Node::Link(Link {
            children: vec![Node::Text(Text {
                value: String::from("a"),
                position: None
            })],
            position: None,
            url: String::new(),
            title: None
        }))
        .unwrap(),
        "[a]()\n",
        "should support children"
    );

    assert_eq!(
        to(&Node::Link(Link {
            children: Vec::new(),
            position: None,
            url: String::from("a"),
            title: None
        }))
        .unwrap(),
        "[](a)\n",
        "should support a url"
    );

    assert_eq!(
        to(&Node::Link(Link {
            children: Vec::new(),
            position: None,
            url: String::new(),
            title: Some(String::from("a"))
        }))
        .unwrap(),
        "[](<> \"a\")\n",
        "should support a title"
    );

    assert_eq!(
        to(&Node::Link(Link {
            children: Vec::new(),
            position: None,
            url: String::from("a"),
            title: Some(String::from("b"))
        }))
        .unwrap(),
        "[](a \"b\")\n",
        "should support a url and title"
    );

    assert_eq!(
        to(&Node::Link(Link {
            children: Vec::new(),
            position: None,
            url: String::from("b c"),
            title: None
        }))
        .unwrap(),
        "[](<b c>)\n",
        "should support a link w/ enclosed url w/ whitespace in url"
    );

    assert_eq!(
        to(&Node::Link(Link {
            children: Vec::new(),
            position: None,
            url: String::from("b <c"),
            title: None
        }))
        .unwrap(),
        "[](<b \\<c>)\n",
        "should escape an opening angle bracket in `url` in an enclosed url"
    );

    assert_eq!(
        to(&Node::Link(Link {
            children: Vec::new(),
            position: None,
            url: String::from("b >c"),
            title: None
        }))
        .unwrap(),
        "[](<b \\>c>)\n",
        "should escape a closing angle bracket in `url` in an enclosed url"
    );

    assert_eq!(
        to(&Node::Link(Link {
            children: Vec::new(),
            position: None,
            url: String::from("b \\+c"),
            title: None
        }))
        .unwrap(),
        "[](<b \\\\+c>)\n",
        "should escape a backslash in `url` in an enclosed url"
    );

    assert_eq!(
        to(&Node::Link(Link {
            children: Vec::new(),
            position: None,
            url: String::from("b\nc"),
            title: None
        }))
        .unwrap(),
        "[](<b&#xA;c>)\n",
        "should encode a line ending in `url` in an enclosed url"
    );

    assert_eq!(
        to(&Node::Link(Link {
            children: Vec::new(),
            position: None,
            url: String::from("b(c"),
            title: None
        }))
        .unwrap(),
        "[](b\\(c)\n",
        "should escape an opening paren in `url` in a raw url"
    );

    assert_eq!(
        to(&Node::Link(Link {
            children: Vec::new(),
            position: None,
            url: String::from("b)c"),
            title: None
        }))
        .unwrap(),
        "[](b\\)c)\n",
        "should escape a closing paren in `url` in a raw url"
    );

    assert_eq!(
        to(&Node::Link(Link {
            children: Vec::new(),
            position: None,
            url: String::from("b\\.c"),
            title: None
        }))
        .unwrap(),
        "[](b\\\\.c)\n",
        "should escape a backslash in `url` in a raw url"
    );

    assert_eq!(
        to(&Node::Link(Link {
            children: Vec::new(),
            position: None,
            url: String::from("\x0C"),
            title: None
        }))
        .unwrap(),
        "[](<\x0C>)\n",
        "should support control characters in links"
    );

    assert_eq!(
        to(&Node::Link(Link {
            children: Vec::new(),
            position: None,
            url: String::new(),
            title: Some(String::from("b\\-c"))
        }))
        .unwrap(),
        "[](<> \"b\\\\-c\")\n",
        "should escape a backslash in `title`"
    );

    assert_eq!(
        to(&Node::Link(Link {
            children: vec![Node::Text(Text {
                value: String::from("tel:123"),
                position: None
            })],
            position: None,
            url: String::from("tel:123"),
            title: None
        }))
        .unwrap(),
        "[tel:123](tel:123)\n",
        "should write a link without a stored form explicitly, even when its text is its url"
    );

    assert_eq!(
        angle_with_options(
            &Node::Link(Link {
                children: vec![Node::Text(Text {
                    value: String::from("tel:123"),
                    position: None
                })],
                position: None,
                url: String::from("tel:123"),
                title: None
            }),
            &Options {
                resource_link: true,
                ..Default::default()
            }
        )
        .unwrap(),
        "[tel:123](tel:123)\n",
        "should use a resource link (`resourceLink: true`)"
    );

    assert_eq!(
        angle(&Node::Link(Link {
            children: vec![Node::Text(Text {
                value: String::from("a"),
                position: None
            })],
            position: None,
            url: String::from("a"),
            title: None
        }),)
        .unwrap(),
        "[a](a)\n",
        "should use a normal link for nodes w/ a value similar to the url w/o a protocol"
    );

    assert_eq!(
        angle(&Node::Link(Link {
            children: vec![Node::Text(Text {
                value: String::from("tel:abc"),
                position: None
            })],
            position: None,
            url: String::from("tel:abc"),
            title: None
        }),)
        .unwrap(),
        "[tel:abc](tel:abc)\n",
        "should use a resource link for schemes the parser does not autolink"
    );

    assert_eq!(
        angle(&Node::Link(Link {
            children: vec![Node::Text(Text {
                value: String::from("tel:abc"),
                position: None
            })],
            position: None,
            url: String::from("tel:abc"),
            title: Some(String::from("a"))
        }),)
        .unwrap(),
        "[tel:abc](tel:abc \"a\")\n",
        "should use a normal link for nodes w/ a value similar to the url w/ a title"
    );

    assert_eq!(
        angle(&Node::Link(Link {
            children: vec![Node::Text(Text {
                value: String::from("a@b.c"),
                position: None
            })],
            position: None,
            url: String::from("mailto:a@b.c"),
            title: None
        }),)
        .unwrap(),
        "<a@b.c>\n",
        "should use an autolink for nodes w/ a value similar to the url and a protocol (email)"
    );

    assert_eq!(
        angle(&Node::Link(Link {
            children: vec![Node::Text(Text {
                value: String::from("a.b-c_d@a.b"),
                position: None
            })],
            position: None,
            url: String::from("mailto:a.b-c_d@a.b"),
            title: None
        }),)
        .unwrap(),
        "<a.b-c_d@a.b>\n",
        "should not escape in autolinks"
    );

    assert_eq!(
        to_md_with_opts(
            &Node::Link(Link {
                children: Vec::new(),
                position: None,
                url: String::new(),
                title: Some("b".to_string())
            }),
            &Options {
                quote: '\'',
                ..Default::default()
            }
        )
        .unwrap(),
        "[](<> 'b')\n",
        "should support a link w/ title when `quote: \"\'\"`"
    );

    assert_eq!(
        to_md_with_opts(
            &Node::Link(Link {
                children: Vec::new(),
                position: None,
                url: String::new(),
                title: Some("'".to_string())
            }),
            &Options {
                quote: '\'',
                ..Default::default()
            }
        )
        .unwrap(),
        "[](<> '\\'')\n",
        "should escape a quote in `title` in a title when `quote: \"\'\"`'"
    );

    assert_eq!(
        to(&Node::Link(Link {
            children: Vec::new(),
            position: None,
            url: "a b![c](d*e_f[g_h`i".to_string(),
            title: None
        }))
        .unwrap(),
        "[](<a b![c](d*e_f[g_h`i>)\n",
        "should not escape unneeded characters in a `DestinationLiteral`"
    );

    assert_eq!(
        to(&Node::Link(Link {
            children: Vec::new(),
            position: None,
            url: "a![b](c*d_e[f_g`h<i</j".to_string(),
            title: None
        }))
        .unwrap(),
        "[](a![b]\\(c*d_e[f_g`h<i</j)\n",
        "should not escape unneeded characters in a `DestinationRaw`"
    );

    assert_eq!(
        to(&Node::Link(Link {
            children: Vec::new(),
            position: None,
            url: String::from("#"),
            title: Some("a![b](c*d_e[f_g`h<i</j".to_string())
        }))
        .unwrap(),
        "[](# \"a![b](c*d_e[f_g`h<i</j\")\n",
        "should not escape unneeded characters in a `title` (double quotes)"
    );

    assert_eq!(
        to_md_with_opts(
            &Node::Link(Link {
                children: Vec::new(),
                position: None,
                url: String::from("#"),
                title: Some("a![b](c*d_e[f_g`h<i</j".to_string())
            }),
            &Options {
                quote: '\'',
                ..Default::default()
            }
        )
        .unwrap(),
        "[](# 'a![b](c*d_e[f_g`h<i</j')\n",
        "should not escape unneeded characters in a `title` (single quotes)"
    );
}

#[test]
fn autolink_schemes_require_the_allowlist() {
    for (destination, expected) in [
        ("HTTP://example.test", "<HTTP://example.test>\n"),
        ("Https://example.test", "<Https://example.test>\n"),
        ("MAILTO:a@b.c", "<MAILTO:a@b.c>\n"),
        ("http:", "[http:](http:)\n"),
        ("https:x", "[https:x](https:x)\n"),
        ("http://", "[http://](http://)\n"),
        ("mailto:", "[mailto:](mailto:)\n"),
        ("httpx://a", "[httpx://a](httpx://a)\n"),
        ("a+.-:value", "[a+.-:value](a+.-:value)\n"),
        ("irc://foo.bar", "<irc://foo.bar>\n"),
        ("tel:123", "<tel:123>\n"),
        ("tel:abc", "[tel:abc](tel:abc)\n"),
        ("ssh:host", "[ssh:host](ssh:host)\n"),
        ("Kk:value", "[Kk:value](Kk:value)\n"),
        ("ſs:value", "[ſs:value](ſs:value)\n"),
        ("hK:value", "[hK:value](hK:value)\n"),
        ("http://a>b", "[http://a>b](http://a>b)\n"),
        ("http://a\\b", "<http://a\\b>\n"),
        ("http://a\\\\", "<http://a\\\\>\n"),
        ("http://a|b", "<http://a|b>\n"),
        ("http://a\u{a0}b", "[http://a\u{a0}b](<http://a\u{a0}b>)\n"),
        ("http://a\u{85}b", "[http://a\u{85}b](<http://a\u{85}b>)\n"),
    ] {
        assert_eq!(
            angle(&Node::Link(Link {
                children: vec![Node::Text(Text {
                    value: destination.into(),
                    position: None,
                })],
                position: None,
                url: destination.into(),
                title: None,
            }))
            .unwrap(),
            expected,
            "{:?}",
            destination
        );
    }
}

#[test]
fn email_autolinks_require_the_email_form() {
    for (text, destination, expected) in [
        ("a@b.co", "mailto:a@b.co", "<a@b.co>\n"),
        ("a", "mailto:a", "[a](mailto:a)\n"),
        ("a@b", "mailto:a@b", "<a@b>\n"),
        ("a@-b", "mailto:a@-b", "[a@-b](mailto:a@-b)\n"),
        ("a@b.co", "MAILTO:a@b.co", "[a@b.co](MAILTO:a@b.co)\n"),
        ("a@b.co", "a@b.co", "[a@b.co](a@b.co)\n"),
        ("mailto:a@b.co", "mailto:a@b.co", "<mailto:a@b.co>\n"),
    ] {
        assert_eq!(
            angle(&Node::Link(Link {
                children: vec![Node::Text(Text {
                    value: text.into(),
                    position: None,
                })],
                position: None,
                url: destination.into(),
                title: None,
            }))
            .unwrap(),
            expected,
            "{:?} {:?}",
            text,
            destination
        );
    }
}

#[test]
fn table_cells_keep_links_with_pipes_out_of_autolinks() {
    for (text, destination) in [
        ("http://a|b", "http://a|b"),
        ("a|b@c.d", "mailto:a|b@c.d"),
        ("mailto:a|b", "mailto:a|b"),
    ] {
        let cell = |children: Vec<Node>| {
            Node::TableRow(TableRow {
                children: vec![Node::TableCell(TableCell {
                    children,
                    position: None,
                })],
                position: None,
            })
        };
        let table = Node::Table(Table {
            align: vec![AlignKind::None],
            children: vec![
                cell(vec![Node::Text(Text {
                    value: "h".into(),
                    position: None,
                })]),
                cell(vec![Node::Link(Link {
                    children: vec![Node::Text(Text {
                        value: text.into(),
                        position: None,
                    })],
                    position: None,
                    url: destination.into(),
                    title: None,
                })]),
            ],
            position: None,
        });
        let first = to(&table).unwrap();
        let escaped = text.replace('|', "\\|");
        assert_eq!(
            first,
            format!(
                "| h |\n| --- |\n| [{}]({}) |\n",
                escaped,
                destination.replace('|', "\\|")
            ),
            "{:?}",
            text
        );
        // The whole link stays in one cell.
        let html = to_html_with_options(&first, &HtmlOptions::gfm());
        assert!(
            html.contains(&format!(
                "<td><a href=\"{}\">",
                destination.replace('|', "%7C")
            )) && html.matches("<td>").count() == 1,
            "{:?} {:?}",
            text,
            html
        );
        // A label that is itself a GFM literal URL gains an escape on each serialization; that belongs to literal autolink escaping.
        if text.starts_with("http") {
            continue;
        }
        let reparsed = Document::parse(&first, &ParseOptions::gfm()).unwrap();
        assert_eq!(
            support::fixture::to_markdown(&reparsed).unwrap(),
            first,
            "{:?}",
            text
        );
    }
}

/// Under `resource_link`, an autolink in another link's text, even in an image's text there, is
/// still written as `<…>`: a resource link there would end the outer link, as the parser reads no
/// link but an autolink inside another's text. In an image's own text it is written as a resource
/// link, which reads back there (#206).
#[test]
fn resource_link_keeps_autolinks_in_link_text() {
    let options = Options {
        resource_link: true,
        ..Default::default()
    };
    for (source, expected) in [
        (
            "[t <http://x.y>-a][r]\n\n[r]: /r\n",
            "[t <http://x.y>-a][r]\n\n[r]: /r\n",
        ),
        (
            "[t ![<http://x.y>-a](u)][r]\n\n[r]: /r\n",
            "[t ![<http://x.y>-a](u)][r]\n\n[r]: /r\n",
        ),
        ("*[t <a@b.co> a](u)*\n", "*[t <a@b.co> a](u)*\n"),
        ("<http://x.y> [t](u)\n", "[http://x.y](http://x.y) [t](u)\n"),
        (
            "![t <http://x.y>-a](u)\n",
            "![t [http://x.y](http://x.y)-a](u)\n",
        ),
    ] {
        for parse in [ParseOptions::default(), ParseOptions::gfm()] {
            let document = support::normalized(Document::parse(source, &parse).unwrap());
            let markdown = support::fixture::to_markdown_with_options(&document, &options).unwrap();
            assert_eq!(markdown, expected);
            let html = HtmlOptions {
                parse: parse.clone(),
                ..HtmlOptions::default()
            };
            assert_eq!(
                to_html_with_options(&markdown, &html),
                to_html_with_options(source, &html),
                "{:?}",
                markdown
            );
        }
    }
}

/// A link whose text holds code or inline HTML with `]:`, at the start of a paragraph or setext
/// heading, would read back as a definition, or as a footnote definition, as no escape keeps the
/// `]:` from one there (#493, contract 3.3). Where the label would end in code, its code is
/// written with a space inside each delimiter, which the parser strips: the destination then
/// ends before the closing delimiter, which starts no title, and the label holds a space, which
/// no footnote label does, so ``[` ]:x `](u)`` is a link, as the parser reads it. Where a
/// definition's title that opens in the code or inline HTML goes on over the title of a link or
/// image, the link's or image's title is written in the definition title's quotes, at the first
/// of which that closes with more on its line; otherwise, where it would close at a quote in
/// text, that quote is escaped, and the next that would close it, in turn. The link has no
/// spelling where the destination would be the closing delimiter, or the label ends in inline
/// HTML, which is written as it is, with no title, or where a quote in inline HTML closes the
/// title with no title of a link or image in it, or with one that starts with a line ending,
/// which only an edit gives, as the parser reads such a source as a definition, so the commit
/// gives its block a leading space, written `&#x20;` (`FirstLineReadsAsBlock`), decided by the
/// maintainer on 2026-12-30. Text `]:` is
/// escaped, and a link that starts no block, or starts an ATX heading or follows a task's
/// checkbox, reads back as it is.
#[test]
fn a_link_whose_text_would_start_a_definition_pads_its_code_and_keeps_its_title_open() {
    use base_markdown::stream::{EventKind, Text as Value};
    use base_markdown::{Document, ParseOptions};
    use support::round_trip::{round_trip, Outcome};
    let code = |value: &'static str| EventKind::Code {
        value: Value::Literal(value),
        language: None,
    };
    let text = |value: &'static str| EventKind::Text(Value::Literal(value));
    let html = |value: &'static str| EventKind::Html {
        value: Value::Literal(value),
        block: false,
    };
    // A document, its parse options, the link's text, and whether it has a spelling as it is.
    let cases = [
        ("[x](u)\n", ParseOptions::default(), vec![code("]:x")], true),
        (
            "> [x](u)\n",
            ParseOptions::default(),
            vec![code("]:x")],
            true,
        ),
        (
            "- [x](u)\n",
            ParseOptions::default(),
            vec![code("]:x")],
            true,
        ),
        (
            "[x](u)\n",
            ParseOptions::default(),
            vec![html("<b t=\"]:x\">")],
            false,
        ),
        (
            "[x](u)\nb\n===\n",
            ParseOptions::commonmark(),
            vec![code("]:x")],
            true,
        ),
        // The destination would be the closing delimiter, and the label, with a footnote
        // definition's `^`, holds the space too.
        ("[x](u)\n", ParseOptions::default(), vec![code("]:")], false),
        (
            "[x](u)\n",
            ParseOptions::default(),
            vec![text("^"), code("]:")],
            false,
        ),
        // Padded, the destination ends before the closing delimiter, after the label's first
        // text or a footnote definition's `^` too.
        (
            "[x](u)\n",
            ParseOptions::default(),
            vec![code("]: x")],
            true,
        ),
        (
            "[x](u)\n",
            ParseOptions::default(),
            vec![text("a"), code("]:x")],
            true,
        ),
        (
            "[x](u)\n",
            ParseOptions::default(),
            vec![text("^a"), code("]: x")],
            true,
        ),
        // A title that opens in the code would close at the next line's quote, which is escaped,
        // or at one in inline HTML, which is written as it is, unless the link's own title, in
        // the same quotes, closes it first.
        (
            "[x](u)\na'\n",
            ParseOptions::default(),
            vec![code("]:x '")],
            true,
        ),
        (
            "[x](u)\n<i c='\n'>\n",
            ParseOptions::default(),
            vec![code("]:x '")],
            false,
        ),
        (
            "[x](u \"1\")\n<i c='\n'>\n",
            ParseOptions::default(),
            vec![code("]:x '")],
            true,
        ),
        ("[x](u)\n", ParseOptions::default(), vec![text("]:x")], true),
        (
            "# [x](u)\n",
            ParseOptions::default(),
            vec![code("]:x")],
            true,
        ),
        (
            "a [x](u)\n",
            ParseOptions::default(),
            vec![code("]:x")],
            true,
        ),
        (
            "- [ ] [x](u)\n",
            ParseOptions::default(),
            vec![code("]:x")],
            true,
        ),
    ];
    for (source, options, children, written) in cases {
        let document = Document::parse(source.to_owned(), &options).unwrap();
        let document = document.edit(Default::default(), |mut editor| {
            let x = editor
                .descendants(editor.root_id())
                .find(|&id| {
                    matches!(editor.node(id).unwrap().kind(),
                        EventKind::Text(value) if value.resolve(editor.source()).unwrap() == "x")
                })
                .unwrap();
            let link = editor.node(x).unwrap().parent().unwrap().id();
            for child in children {
                editor.append_child(link, child).unwrap();
            }
            editor.detach(x).unwrap();
            // The commit normalizes the tree before it is written.
            editor.commit()
        });
        let output = base_markdown::to_markdown(&document).unwrap();
        assert_eq!(
            !output.contains("&#x20;["),
            written,
            "{:?} {:?}",
            source,
            output
        );
        assert!(
            matches!(
                round_trip(document, &Default::default(), true),
                Outcome::Pass
            ),
            "{:?}",
            source
        );
    }
    // The parser reads each as a link, so each parsed document is written, and reads back.
    for (source, written) in [
        ("[`` ]:x ``](u)\n", "[` ]:x `](u)\n"),
        ("[` ]:x `](u)\n", "[` ]:x `](u)\n"),
        ("> [` ]:x `](u)\n", "> [` ]:x `](u)\n"),
        ("[a` ]:x `](u)\n", "[a` ]:x `](u)\n"),
        ("[*` ]:x `*](u)\n", "[*` ]:x `*](u)\n"),
        ("[` ]:x `](u)\nb\n", "[` ]:x `](u)\nb\n"),
        // The quote that would close a title that opens in the link's text, or after it, is
        // escaped, and the next one, in turn.
        ("[`` ]:x ' ``](u)\na\\'\n", "[` ]:x ' `](u)\na\\'\n"),
        ("[`` ]:x ' ``](u)\na&#39;\n", "[` ]:x ' `](u)\na\\'\n"),
        ("[`` ]:x \" ``](u)\na&quot;\n", "[` ]:x \" `](u)\na\\\"\n"),
        (
            "[<b t=\"]:x '\">](u)\na\\'\n",
            "[<b t=\"]:x '\">](u)\na\\'\n",
        ),
        ("[`` ]: ``](u) \"t\\\"\n", "[` ]: `](u) \"t\\\"\n"),
        (
            "[`` ]:x ' ``](u)\na\\'\nb\\'\n",
            "[` ]:x ' `](u)\na\\'\nb\\'\n",
        ),
        // A title in parentheses meets the unescaped `(` of `](` and is none.
        ("[`` ]:x ( ``](u)\na\\)\n", "[`]:x (`](u)\na)\n"),
        // The options write titles with `"`, so the `'` that ends the inline HTML's first line
        // would close the title that opens in the link's code, which the title of the link, or
        // of an image in its text, written in `'`, closes first, with more on its line.
        (
            "[`` ]:x ' ``](u '1')\n<i c='\n'>\n",
            "[` ]:x ' `](u '1')\n<i c='\n'>\n",
        ),
        (
            "[`` ]:x ' `` ![i](v 't')](u)\n<i c='\n'>\n",
            "[` ]:x ' ` ![i](v 't')](u)\n<i c='\n'>\n",
        ),
        // The link's title is requoted rather than the quote in text escaped.
        ("[`` ]:x ' ``](u '1')\na'\n", "[` ]:x ' `](u '1')\na'\n"),
        // Code that a line ending splits is written on one line, so its `'` has more after it.
        (
            "[`` ]:x ' ``](<u> '1')\n`a'\nb`\n",
            "[`]:x '`](u \"1\")\n`a' b`\n",
        ),
    ] {
        let document = Document::parse(source.to_owned(), &ParseOptions::default()).unwrap();
        assert_eq!(
            base_markdown::to_markdown(&document).as_deref(),
            Ok(written),
            "{:?}",
            source
        );
        assert!(
            matches!(
                round_trip(document, &Default::default(), false),
                Outcome::Pass
            ),
            "{:?}",
            source
        );
    }
    // Under options that write titles with `'`, the link's title is written in the `"` that
    // opens the title in its code, which would otherwise close at the end of the inline HTML's
    // first line; a link that reads as no definition, the second, is written as the options
    // say.
    let options = base_markdown::MarkdownOptions {
        quote: '\'',
        ..Default::default()
    };
    for (source, written) in [
        (
            "[`` ]:x \" ``](u \"1\")\n<i c=\"\n\">\n",
            "[` ]:x \" `](u \"1\")\n<i c=\"\n\">\n",
        ),
        ("[x](u \"1\")\n", "[x](u '1')\n"),
    ] {
        let document = Document::parse(source.to_owned(), &ParseOptions::default()).unwrap();
        assert_eq!(
            base_markdown::to_markdown_with_options(&document, &options).as_deref(),
            Ok(written),
            "{:?}",
            source
        );
        assert!(
            matches!(round_trip(document, &options, false), Outcome::Pass),
            "{:?}",
            source
        );
    }
}

/// The source with its text `z ` detached, committed, and its HTML, with what the writer writes
/// for it.
fn without_z(source: &str) -> (String, Result<String, &'static str>) {
    use base_markdown::stream::EventKind;
    let document = Document::parse(source.to_owned(), &ParseOptions::default()).unwrap();
    let document = document.edit(Default::default(), |mut editor| {
        let z = editor
            .descendants(editor.root_id())
            .find(|&id| {
                matches!(editor.node(id).unwrap().kind(),
                    EventKind::Text(value) if value.resolve(editor.source()).unwrap() == "z ")
            })
            .unwrap();
        editor.detach(z).unwrap();
        editor.commit()
    });
    (
        support::round_trip::html(&document),
        base_markdown::to_markdown(&document).map_err(|error| error.rule_id),
    )
}

/// Text that spells a reference's label is written as it is, as an escape would change the label,
/// so a quote in it that would close the title of a definition that a link first in its
/// paragraph reads as is not escaped, and the link has no spelling there (#493, contract 3.3):
/// with `z ` deleted, ``[` ]:x ' `](u)\n[a'\nb]`` would read as a definition, and `[a\'\nb]` as
/// no reference, so the commit gives the paragraph a leading space (`FirstLineReadsAsBlock`),
/// decided by the maintainer on 2026-12-30, after which the link starts no definition. A link's title that is requoted to close the definition's title first is
/// rewritten as written, so a backtick that it writes as a character reference, as a label as
/// authored leaves a code span open before it, stays one: written again from its value, it would
/// close that code span. Each quote in it that would close it takes a backslash, as one at the
/// end of a line does, which would otherwise close the definition's title first; a title that
/// starts with a line ending, requoted, still lets it close at its opening quote, and has no
/// spelling there, which only an edit gives, as such a source reads as a definition, and gets the
/// leading space too. A title in
/// an angle destination, before the definition's title, leaves that as it was, and the quote in
/// text that closes it is escaped.
#[test]
fn a_link_first_in_its_paragraph_after_an_edit_keeps_its_references() {
    let cases: [(&str, Result<&str, &str>); 5] = [
        (
            "z [`` ]:x ' ``](u)\n[a'\nb]\n\n[a' b]: /v\n",
            Ok("&#x20;[`]:x '`](u)\n[a'\nb]\n\n[a' b]: /v\n"),
        ),
        (
            "z [`` ]:x ' ``](u) [a`b] [v](w \"t&#96;\")\nz'\n\n[a`b]: /r\n",
            Ok("[` ]:x ' `](u) [a`b] [v](w 't&#x60;')\nz'\n\n[a`b]: /r\n"),
        ),
        (
            "z [`` ]:x ' ``](u \"\\a'\nb\")\n",
            Ok("[` ]:x ' `](u '\\a\\'\nb')\n"),
        ),
        (
            "z [`` ]:x ' ``](u \"\nb\")\n<i c='\n'>\n",
            Ok("&#x20;[`]:x '`](u \"\nb\")\n<i c='\n'>\n"),
        ),
        (
            "z [`` ]:< `` ![i](v \"t\") `> '`](u)\nz\\'\n",
            Ok("[` ]:< ` ![i](v 't') `> '`](u)\nz\\'\n"),
        ),
    ];
    for (source, expected) in cases {
        let (html, written) = without_z(source);
        assert_eq!(
            written.as_deref().map_err(|&error| error),
            expected,
            "{source:?}"
        );
        if let Ok(markdown) = written {
            let reparsed = Document::parse(markdown.as_str(), &ParseOptions::default()).unwrap();
            assert_eq!(support::round_trip::html(&reparsed), html, "{markdown:?}");
        }
    }
}

/// A seeded sweep of edits around a link first in its paragraph whose text holds code or inline
/// HTML with `]:`, among references whose labels leave code or HTML open and links and images
/// with titles that hold what such a label guards: each edit detaches a node of the paragraph or
/// of a link in it, sets a text, or copies in code, inline HTML, a reference or a link or image
/// with a title, so that the link comes first, or the title of the definition that it reads as
/// meets another, which a parse gives in no such place. Each document, committed, is written and
/// reads back, or is refused (#493, contract 3.3). `FULL_SWEEPS=1` runs it larger.
#[test]
fn edits_around_a_link_that_would_start_a_definition_read_back() {
    use base_markdown::stream::{EventKind, Tag};
    use base_markdown::{InsertOptions, MarkdownOptions};
    use support::corpus::Random;
    use support::round_trip::{round_trip, Outcome};
    const PREFIXES: [&str; 3] = ["z ", "", "*e* "];
    const FIRST: [&str; 8] = [
        "[`` ]:x ' ``](u)",
        "[`` ]:x \" ``](u)",
        "[`` ]:x ( ``](u)",
        "[<b t=\"]:x '\">](u)",
        "[`` ]:x ' ``](u '1')",
        "[`` ]: ``](u)",
        "[`` ]:x ' `` ![i](v 't')](u)",
        "[a](u)",
    ];
    // A label that leaves code or HTML open, and a title that holds what it guards, meet most
    // often where each is drawn apart.
    const LABELS: [&str; 3] = [" [a`b]", " [a<b]", " [a' b]"];
    const TITLED: [&str; 5] = [
        " [v](w \"t&#96;\")",
        " [v](w 't&gt;')",
        " [v](w \"t&gt;\")",
        " [v](w '1')",
        " ![i](v 't&#96;')",
    ];
    const PIECES: [&str; 7] = [" `a]b`", " <i c='\n'>", "\nz'", " a\\'", " z", ")", "\n"];
    const TEXTS: [&str; 12] = [
        "z", "'", "\"", ")", "a'", "`", "a`b", ">", "<", "]", "]:x '", "a' b",
    ];
    const DEFINITIONS: &str = "[a`b]: /r\n[a<b]: /s\n[a' b]: /v\n";
    let palette = Document::parse(
        format!(
            "`` ]:x ' `` <b t=\"]:x '\"> `a]b` <i c='\n'> [a`b] [a<b] [a' b] [v](w \"t&#96;\") \
             [v](w 't&gt;') [v](w '1') ![i](v 't&#96;') [`` ]:x ' ``](u)\n\n{DEFINITIONS}"
        ),
        &ParseOptions::default(),
    )
    .unwrap();
    let copies: Vec<_> = palette
        .root()
        .children()
        .next()
        .unwrap()
        .children()
        .filter(|node| !matches!(node.kind(), EventKind::Text(_) | EventKind::SoftBreak(_)))
        .collect();
    let link = |kind: &EventKind| matches!(kind, EventKind::Start(Tag::Link { .. }));
    let outcomes = support::parallel::map(sweep::size(20_000, 200_000), |input| {
        let mut random = Random((input as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let mut source = format!("{}{}", random.pick(&PREFIXES), random.pick(&FIRST));
        if random.below(2) == 0 {
            source.push_str(random.pick(&LABELS));
        }
        if random.below(3) != 0 {
            source.push_str(random.pick(&TITLED));
        }
        for _ in 0..random.below(3) {
            source.push_str(random.pick(&PIECES));
        }
        source.push_str("\n\n");
        source.push_str(DEFINITIONS);
        let document = Document::parse(source.clone(), &ParseOptions::default()).unwrap();
        let mut edits = Vec::new();
        let document = document.edit(MarkdownOptions::default(), |mut editor| {
            for _ in 0..1 + random.below(3) {
                let view = editor.view();
                let Some(paragraph) = view.root().children().next() else {
                    break;
                };
                let mut parents = vec![paragraph.id()];
                parents.extend(
                    paragraph
                        .children()
                        .filter(|node| link(node.kind()))
                        .map(|node| node.id()),
                );
                let parent = parents[random.below(parents.len())];
                let children: Vec<_> = view
                    .node(parent)
                    .unwrap()
                    .children()
                    .map(|node| node.id())
                    .collect();
                let texts: Vec<_> = paragraph
                    .descendants()
                    .filter(|node| matches!(node.kind(), EventKind::Text(_)))
                    .map(|node| node.id())
                    .collect();
                match random.below(3) {
                    0 if !children.is_empty() => {
                        // The first child most often, so that the link comes first.
                        let at = if random.below(2) == 0 {
                            0
                        } else {
                            random.below(children.len())
                        };
                        edits.push(format!("detach {at}"));
                        let _ = editor.detach(children[at]);
                    }
                    1 if !texts.is_empty() => {
                        let at = random.below(texts.len());
                        let value = random.pick(&TEXTS);
                        edits.push(format!("set text {at} {value:?}"));
                        let _ = editor.set_text(texts[at], value);
                    }
                    _ => {
                        let copy = random.below(copies.len());
                        let after = (!children.is_empty() && random.below(3) != 0)
                            .then(|| random.below(children.len()));
                        edits.push(format!("copy {copy} after {after:?}"));
                        let _ = editor.insert_from(
                            parent,
                            after.map(|at| children[at]),
                            [copies[copy]],
                            &InsertOptions::default(),
                        );
                    }
                }
            }
            editor.commit()
        });
        match round_trip(document, &MarkdownOptions::default(), false) {
            Outcome::Pass => Ok(false),
            Outcome::Unwritable(_) => Ok(true),
            Outcome::Rejected => unreachable!("a parsed document is not rejected"),
            Outcome::Fail(failure) => Err(format!(
                "{source:?} {edits:?}: {} {:?}\n  {}\n  {}",
                failure.kind, failure.output, failure.before, failure.after
            )),
        }
    });
    let refused = outcomes
        .iter()
        .filter(|outcome| outcome == &&Ok(true))
        .count();
    let failures: Vec<_> = outcomes
        .iter()
        .filter_map(|outcome| outcome.clone().err())
        .collect();
    println!(
        "{} edited, {refused} refused, {} failed",
        outcomes.len(),
        failures.len()
    );
    assert!(
        failures.is_empty(),
        "{}",
        failures[..failures.len().min(5)].join("\n")
    );
}
