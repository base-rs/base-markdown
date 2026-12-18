// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

use base_markdown::stream::Target;
use base_markdown::{
    render_events,
    stream::{Event, EventKind, StreamError, Tag, TagKind, Text},
    Document, EventHtmlRenderer, EventParser, Options,
};
use std::fmt::{self, Write};

fn event(kind: EventKind<'_>) -> Event<'_> {
    Event { kind, span: 0..0 }
}

#[test]
fn escaping_preserves_unicode_and_handles_adjacent_markers_at_scan_boundaries() {
    for (raw, encoded) in [
        ("", ""),
        ("plain é😀", "plain é😀"),
        ("&\"<>", "&amp;&quot;&lt;&gt;"),
        ("&\"<>&", "&amp;&quot;&lt;&gt;&amp;"),
    ] {
        for length in [0, 1, 15, 16, 17, 31, 32, 33] {
            let prefix = "a".repeat(length);
            // Inline HTML is one construct (#193), so inline raw HTML is a comment around the
            // text, and an HTML block one block construct (#257), so it starts with a tag.
            for (html, block) in [(false, false), (true, false), (true, true)] {
                let source = if html && !block {
                    format!("<!--{prefix}{raw}é😀{raw}-->")
                } else if block {
                    format!("<div>{prefix}{raw}é😀{raw}")
                } else {
                    format!("{prefix}{raw}é😀{raw}")
                };
                let mut options = Options::default();
                options.compile.allow_dangerous_html = html;
                let text = Text::Source(0..source.len());
                let body = if html {
                    EventKind::Html { value: text, block }
                } else {
                    EventKind::Text(text)
                };
                let mut events = vec![
                    event(EventKind::Start(Tag::Document {
                        line_ending: None,
                        frontmatter: None,
                    })),
                    event(body),
                ];
                if !block {
                    events.push(event(EventKind::Text(Text::Literal(""))));
                }
                events.push(event(EventKind::End(TagKind::Document)));
                let mut output = String::new();
                render_events(
                    &source,
                    events.into_iter().map(Ok),
                    &options.compile,
                    &mut output,
                )
                .unwrap();
                let expected = if html {
                    source.clone()
                } else {
                    format!("{prefix}{encoded}é😀{encoded}")
                };
                assert_eq!(output, expected, "{source:?}, html={html}, block={block}");
            }
        }
    }
    // The parser stores NUL as U+FFFD, so a value with NUL is rejected rather than escaped (#257).
    for body in [
        EventKind::Text(Text::Literal("a\0")),
        EventKind::Html {
            value: Text::Literal("<!--\0-->"),
            block: false,
        },
        EventKind::Html {
            value: Text::Literal("<div>\0"),
            block: true,
        },
    ] {
        let block = matches!(body, EventKind::Html { block: true, .. });
        let mut events = vec![
            event(EventKind::Start(Tag::Document {
                line_ending: None,
                frontmatter: None,
            })),
            event(body),
        ];
        if !block {
            events.push(event(EventKind::Text(Text::Literal(""))));
        }
        events.push(event(EventKind::End(TagKind::Document)));
        let mut options = Options::default();
        options.compile.allow_dangerous_html = true;
        assert!(matches!(
            render_events(
                "",
                events.into_iter().map(Ok),
                &options.compile,
                &mut String::new()
            ),
            Err(StreamError::InvalidValue)
        ));
    }
}

#[test]
fn escaping_uses_heading_capture_before_footnote_capture() {
    let source = "# Main &\"<>\0\n\nNote[^n].\n\n[^n]: # Nested &\"<>\0\n\n    Body &\"<>\0\n";
    let mut options = Options::gfm();
    options.compile.heading_ids = true;
    let expected = base_markdown::to_html_with_options(source, &options);
    let marker = "&amp;&quot;&lt;&gt;�";
    let footnotes = expected.find("<section data-footnotes").unwrap();
    assert!(expected[..footnotes].contains(&format!("Main {marker}</h1>")));
    assert!(expected[footnotes..].contains(&format!("Nested {marker}</h1>")));
    assert!(expected[footnotes..].contains(&format!("Body {marker}")));
    let ast = Document::parse(source, &options.parse).unwrap();
    let mut output = String::new();
    render_events(source, ast.events(), &options.compile, &mut output).unwrap();
    assert_eq!(output, expected);
    output.clear();
    render_events(
        source,
        EventParser::new(source, &options.parse),
        &options.compile,
        &mut output,
    )
    .unwrap();
    assert_eq!(output, expected);
}

#[test]
fn failed_escape_writes_retain_the_last_successfully_written_byte() {
    struct Writer {
        output: String,
        fail_on: Option<&'static str>,
    }
    impl Write for Writer {
        fn write_str(&mut self, value: &str) -> fmt::Result {
            if Some(value) == self.fail_on {
                self.fail_on = None;
                return Err(fmt::Error);
            }
            self.output.push_str(value);
            Ok(())
        }
    }
    // Text after the failed write follows what was written of it.
    for (value, fail_on, expected) in [
        ("prefix\n&tail", "&amp;", "prefix\n|"),
        ("prefix&tail", "&amp;", "prefix|"),
        ("&tail", "tail", "&amp;|"),
        ("&\n<tail", "\n", "&amp;|"),
        ("<tail", "&lt;", "|"),
    ] {
        let mut writer = Writer {
            output: String::new(),
            fail_on: Some(fail_on),
        };
        let options = Options::default();
        let mut renderer = EventHtmlRenderer::new("", &options.compile, &mut writer);
        renderer
            .event(event(EventKind::Start(Tag::Document {
                line_ending: None,
                frontmatter: None,
            })))
            .unwrap();
        assert!(matches!(
            renderer.event(event(EventKind::Text(Text::Literal(value)))),
            Err(StreamError::Write(_))
        ));
        renderer
            .event(event(EventKind::Text(Text::Literal("|"))))
            .unwrap();
        renderer
            .event(event(EventKind::End(TagKind::Document)))
            .unwrap();
        assert_eq!(writer.output, expected, "{value:?}, fail_on={fail_on:?}");
    }
    let mut writer = Writer {
        output: String::new(),
        fail_on: Some("\n"),
    };
    let options = Options::default();
    let mut renderer = EventHtmlRenderer::new("", &options.compile, &mut writer);
    renderer
        .event(event(EventKind::Start(Tag::Document {
            line_ending: None,
            frontmatter: None,
        })))
        .unwrap();
    renderer
        .event(event(EventKind::Html {
            value: Text::Literal("<p>prefix"),
            block: true,
        }))
        .unwrap();
    assert!(matches!(
        renderer.event(event(EventKind::Rule)),
        Err(StreamError::Write(_))
    ));
    renderer.event(event(EventKind::Rule)).unwrap();
    renderer
        .event(event(EventKind::End(TagKind::Document)))
        .unwrap();
    assert_eq!(writer.output, "&lt;p&gt;prefix\n<hr />");
}

#[test]
fn custom_image_alternative_text_rejects_rules() {
    let events = [
        event(EventKind::Start(Tag::Document {
            line_ending: None,
            frontmatter: None,
        })),
        event(EventKind::Start(Tag::Image(Target::Resource {
            destination: Text::Literal("image.png"),
            title: None,
        }))),
        event(EventKind::Text(Text::Literal("before"))),
        event(EventKind::Rule),
    ];
    let mut output = String::new();
    assert!(matches!(
        render_events(
            "",
            IntoIterator::into_iter(events).map(Ok),
            &Options::default().compile,
            &mut output,
        ),
        Err(StreamError::InvalidNesting)
    ));
}

/// An image's alternative text is plain text in the `alt` attribute, so HTML in it is escaped
/// whatever the HTML options, and a line ending in it, after a hard break or not, is a space, as
/// in cmark-gfm. Written as it is, HTML in it could end the attribute and add others (#483). Each
/// expected HTML is cmark-gfm's with `--unsafe`, which renders it so with or without that option.
#[test]
fn image_alternative_text_escapes_html_whatever_the_options() {
    let alt = |alt: &str| format!("<p><img src=\"u\" alt=\"{alt}\" /></p>");
    let cases = [
        (
            "![a <!-- \" onerror=\"x --> b](u)",
            alt("a &lt;!-- &quot; onerror=&quot;x --&gt; b"),
        ),
        (
            "![a <b title=\"x\">c</b> d](u)",
            alt("a &lt;b title=&quot;x&quot;&gt;c&lt;/b&gt; d"),
        ),
        ("![a <!--\nx--> b](u)", alt("a &lt;!--\nx--&gt; b")),
        (
            "![a <script>x</script>](u)",
            alt("a &lt;script&gt;x&lt;/script&gt;"),
        ),
        ("![a <xmp>](u)", alt("a &lt;xmp&gt;")),
        ("![a <?p \"?>](u)", alt("a &lt;?p &quot;?&gt;")),
        ("![a <![CDATA[\"]]>](u)", alt("a &lt;![CDATA[&quot;]]&gt;")),
        ("![a <http://x.y/\"q> b](u)", alt("a http://x.y/&quot;q b")),
        ("![a <x@y.z> b](u)", alt("a x@y.z b")),
        ("![a `c\"<d>` b](u)", alt("a c&quot;&lt;d&gt; b")),
        ("![a  \nb](u)", alt("a b")),
        ("![a\\\nb](u)", alt("a b")),
        ("![a\nb](u)", alt("a b")),
        ("![a\r\nb  \r\nc](u)", alt("a b c")),
        ("![a ![b \"c\"](v \"t\") d](u)", alt("a b &quot;c&quot; d")),
        ("![a [<b>](v \"t\") d](u)", alt("a &lt;b&gt; d")),
        (
            "![<b>](u \"<b>\")",
            "<p><img src=\"u\" alt=\"&lt;b&gt;\" title=\"&lt;b&gt;\" /></p>".to_string(),
        ),
        (
            "[a ![<b>](u)](v)",
            "<p><a href=\"v\">a <img src=\"u\" alt=\"&lt;b&gt;\" /></a></p>".to_string(),
        ),
    ];
    for (source, html) in &cases {
        for parse in [
            base_markdown::ParseOptions::default(),
            base_markdown::ParseOptions::gfm(),
            base_markdown::ParseOptions::commonmark(),
        ] {
            for (dangerous, tagfilter) in [(false, false), (true, false), (true, true)] {
                let mut options = Options {
                    parse: parse.clone(),
                    ..Options::default()
                };
                options.compile.allow_dangerous_html = dangerous;
                options.compile.tagfilter = tagfilter;
                assert_eq!(
                    &base_markdown::to_html_with_options(source, &options),
                    html,
                    "{:?} {:?}",
                    source,
                    (dangerous, tagfilter)
                );
                let document = Document::parse(*source, &parse).unwrap();
                let mut rendered = String::new();
                document
                    .render_html(&options.compile, &mut rendered)
                    .unwrap();
                assert_eq!(&rendered, html, "{:?}", source);
            }
        }
    }
    // As in a heading whose output waits for its id, and in a footnote definition.
    let mut options = Options::gfm();
    options.compile.allow_dangerous_html = true;
    options.compile.tagfilter = false;
    options.compile.heading_ids = true;
    assert_eq!(
        base_markdown::to_html_with_options("# ![a <b \">](u)", &options),
        "<h1 id=\"a-&lt;b-&quot;&gt;\"><img src=\"u\" alt=\"a &lt;b &quot;&gt;\" /></h1>"
    );
    assert!(
        base_markdown::to_html_with_options("[^1]\n\n[^1]: ![a <b \">](u)", &options)
            .contains("<p><img src=\"u\" alt=\"a &lt;b &quot;&gt;\" />")
    );
    // An event stream's HTML is escaped there too.
    let events = [
        event(EventKind::Start(Tag::Document {
            line_ending: None,
            frontmatter: None,
        })),
        event(EventKind::Start(Tag::Paragraph)),
        event(EventKind::Start(Tag::Image(Target::Resource {
            destination: Text::Literal("u"),
            title: None,
        }))),
        event(EventKind::Html {
            value: Text::Literal("<!-- \" onerror=\"x -->"),
            block: false,
        }),
        event(EventKind::SoftBreak(Text::Literal("\n"))),
        event(EventKind::End(TagKind::Image)),
        event(EventKind::End(TagKind::Paragraph)),
        event(EventKind::End(TagKind::Document)),
    ];
    let mut output = String::new();
    render_events(
        "",
        IntoIterator::into_iter(events).map(Ok),
        &options.compile,
        &mut output,
    )
    .unwrap();
    assert_eq!(
        output,
        "<p><img src=\"u\" alt=\"&lt;!-- &quot; onerror=&quot;x --&gt; \" /></p>"
    );
}

/// No value reaches an attribute the renderer writes without being escaped or percent-encoded,
/// under any options: a quote in a destination, title, alternative text, code language, heading
/// id, footnote label, or footnote option ends no attribute (#483).
#[test]
fn no_value_ends_an_attribute_the_renderer_writes() {
    let payload = "\"onerror=\"x";
    let sources = [
        format!("[a](<{payload}>)"),
        format!("[a](u \"{}\")", payload.replace('"', "\\\"")),
        format!("[a](u '{payload}')"),
        format!("![a](<{payload}>)"),
        format!("![a](u '{payload}')"),
        format!("![{payload}](u)"),
        format!("![<b {payload}>](u)"),
        format!("![<!-- {payload} -->](u)"),
        format!("![`{payload}`](u)"),
        format!("![[<b {payload}>](v)](u)"),
        format!("![a][r]\n\n[r]: <{payload}> '{payload}'"),
        format!("```{payload}\nc\n```"),
        format!("``` {payload}\nc\n```"),
        format!("# a {payload}"),
        format!("a\n=\n\n# a {payload}"),
        format!("a [^{payload}]\n\n[^{payload}]: b"),
        format!("- [x] {payload}"),
        format!("| a |\n| :-: |\n| {payload} |"),
    ];
    for source in &sources {
        for parse in [
            base_markdown::ParseOptions::default(),
            base_markdown::ParseOptions::gfm(),
        ] {
            for flags in 0..64_u32 {
                let mut options = Options {
                    parse: parse.clone(),
                    ..Options::gfm()
                };
                let compile = &mut options.compile;
                compile.allow_dangerous_html = flags & 1 != 0;
                compile.tagfilter = flags & 2 != 0;
                compile.allow_dangerous_protocol = flags & 4 != 0;
                compile.allow_any_img_src = flags & 8 != 0;
                compile.heading_ids = flags & 16 != 0;
                compile.task_list_item_checkable = flags & 32 != 0;
                if flags & 16 != 0 {
                    compile.footnote_back_label = Some(payload.into());
                    compile.footnote_clobber_prefix = Some(payload.into());
                }
                let html = base_markdown::to_html_with_options(source, &options);
                assert!(
                    !html.contains("\"onerror=") && !html.contains("<b "),
                    "{:?} {:#b}: {:?}",
                    source,
                    flags,
                    html
                );
            }
        }
    }
}

/// The footnote label's tag name is an `HtmlTagName`, which holds only a name, so no value of it
/// adds an attribute to the tag or ends it: `h2 onclick=alert(1)` would write
/// `<h2 onclick=alert(1) id="footnote-label" …>`, which escaping does not stop.
#[test]
fn footnote_label_tag_names_add_no_attributes() {
    for name in [
        "h2 onclick=alert(1)",
        "img src=x onerror=alert(1)",
        "h2/onmouseover=alert(1)",
        "h2>",
        "h2\"",
        "h2'",
        "h2\t",
        "h2\n",
        "h2=",
        "h_2",
        "hé",
        "1h",
        "-h",
        "",
    ] {
        assert_eq!(
            base_markdown::HtmlTagName::new(name),
            Err(base_markdown::InvalidHtmlTagName),
            "{:?}",
            name
        );
        assert!(
            <base_markdown::HtmlTagName as std::convert::TryFrom<String>>::try_from(
                name.to_string()
            )
            .is_err()
        );
        assert_eq!(
            name.parse::<base_markdown::HtmlTagName>(),
            Err(base_markdown::InvalidHtmlTagName)
        );
        assert!(
            <base_markdown::HtmlTagName as std::convert::TryFrom<&str>>::try_from(name).is_err()
        );
    }
    assert_eq!(
        base_markdown::InvalidHtmlTagName.to_string(),
        "an HTML tag name is an ASCII letter, then ASCII letters, digits and hyphens"
    );
    // Names of other forms that rendered before are refused too.
    for name in ["my_label", "svg:title", "a.b", "é"] {
        assert!(
            name.parse::<base_markdown::HtmlTagName>().is_err(),
            "{:?}",
            name
        );
    }
    for name in ["h2", "H3", "my-label", "x1-", "a"] {
        let tag = base_markdown::HtmlTagName::new(name).unwrap();
        assert_eq!(tag.as_str(), name);
        assert_eq!(AsRef::<str>::as_ref(&tag), name);
        assert_eq!(tag.to_string(), name);
        assert_eq!(name.parse::<base_markdown::HtmlTagName>(), Ok(tag.clone()));
        assert_eq!(
            <base_markdown::HtmlTagName as std::convert::TryFrom<&str>>::try_from(name),
            Ok(tag.clone())
        );
        assert_eq!(String::from(tag.clone()), name);
        let mut options = Options::gfm();
        options.compile.footnote_label_tag_name = Some(tag);
        let html = base_markdown::to_html_with_options("[^a]\n\n[^a]: b", &options);
        assert!(
            html.contains(&format!(
                "<{name} id=\"footnote-label\" class=\"sr-only\">Footnotes</{name}>"
            )),
            "{:?}",
            html
        );
    }
}

/// The footnote label's attributes are written as they are, unescaped, as trusted input from the
/// integrator: they can add any attribute, so they must never come from document authors.
#[test]
fn footnote_label_attributes_are_written_as_they_are() {
    let mut options = Options::gfm();
    options.compile.footnote_label_attributes = Some("onclick=\"alert(1)\" data-x=\"<&>\"".into());
    assert!(
        base_markdown::to_html_with_options("[^a]\n\n[^a]: b", &options).contains(
            "<h2 id=\"footnote-label\" onclick=\"alert(1)\" data-x=\"<&>\">Footnotes</h2>"
        )
    );
}
