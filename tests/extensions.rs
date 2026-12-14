// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

use base_markdown::{to_html_with_options, Document, Options, ParseOptions, Strikethrough};

#[test]
fn syntax_extensions_can_be_enabled_without_a_preset() {
    for (source, parse, expected) in [
        (
            "www.example.com",
            ParseOptions {
                autolink_literal: true,
                ..ParseOptions::commonmark()
            },
            "<a href=\"https://www.example.com\">",
        ),
        (
            "~~removed~~",
            ParseOptions {
                strikethrough: Strikethrough::Double,
                ..ParseOptions::commonmark()
            },
            "<del>removed</del>",
        ),
        (
            "| a |\n| - |\n| b |",
            ParseOptions {
                table: true,
                ..ParseOptions::commonmark()
            },
            "<table>",
        ),
        (
            "- [x] done",
            ParseOptions {
                task_list_item: true,
                ..ParseOptions::commonmark()
            },
            "<input type=\"checkbox\"",
        ),
        (
            "note[^a]\n\n[^a]: explanation",
            ParseOptions {
                footnote: true,
                ..ParseOptions::commonmark()
            },
            "data-footnote-ref",
        ),
    ] {
        let options = Options {
            parse,
            ..Options::commonmark()
        };
        let actual = to_html_with_options(source, &options);
        assert!(actual.contains(expected), "{}: {}", source, actual);
        assert_eq!(actual, to_html_with_options(source, &Options::gfm()));
        assert_ne!(actual, to_html_with_options(source, &Options::commonmark()));

        let document = Document::parse(source, &options.parse).unwrap();
        let mut rendered = String::new();
        document
            .render_html(&options.compile, &mut rendered)
            .unwrap();
        assert_eq!(rendered, actual);
    }
}

/// Without `footnote`, `[^b]: /u` is a link reference definition whose label starts with `^`,
/// and `a[^b]` a shortcut reference to it; with it, the two are a footnote definition and call.
#[test]
fn footnote_switches_definitions_and_calls_together() {
    let source = "a[^b]\n\n[^b]: /u\n";
    let mut options = Options::default();
    assert!(to_html_with_options(source, &options).contains("data-footnote-ref"));
    options.parse.footnote = false;
    assert_eq!(
        to_html_with_options(source, &options),
        "<p>a<a href=\"/u\">^b</a></p>\n"
    );
}
