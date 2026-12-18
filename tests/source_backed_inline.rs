// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

use base_markdown::{
    render_events,
    stream::{EventKind, Text},
    to_html_with_options, Document, EventParser, Options,
};

fn assert_paths(source: &str, options: &Options, expected: &str) {
    assert_eq!(to_html_with_options(source, options), expected);
    let document = Document::parse(source, &options.parse).unwrap();
    let mut output = String::new();
    render_events(source, document.events(), &options.compile, &mut output).unwrap();
    assert_eq!(output, expected);
}

#[test]
fn multiline_raw_values_keep_the_surrounding_text_source_backed() {
    let source = "> before `first\n> second` after\n> plain **bold** line";
    let options = Options::default();
    let events = EventParser::new(source, &options.parse)
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    let mut raw = 0;
    for event in events {
        match event.kind {
            EventKind::Text(value) => {
                let Text::Source(range) = value else {
                    panic!("unchanged text must retain its original buffer")
                };
                assert_eq!(event.span, range);
                assert!(!source[range].contains('>'));
            }
            EventKind::Code { value, .. } => {
                assert_eq!(value.resolve(source).unwrap(), "first second");
                assert_eq!(&source[event.span], "`first\n> second`");
                raw += 1;
            }
            _ => {}
        }
    }
    assert_eq!(raw, 1);
    assert_paths(
        source,
        &options,
        "<blockquote>\n<p>before <code>first second</code> after\nplain <strong>bold</strong> line</p>\n</blockquote>",
    );
}

#[test]
fn multiline_resources_and_html_share_continuation_padding_rules() {
    let source = "> [a](b \"\n>   title\") <a\n>   title='x'>z</a>";
    let mut options = Options::default();
    options.compile.allow_dangerous_html = true;
    assert_paths(
        source,
        &options,
        "<blockquote>\n<p><a href=\"b\" title=\"\ntitle\">a</a> <a\ntitle='x'>z</a></p>\n</blockquote>",
    );
}

#[test]
fn optional_code_metadata_survives_literal_link_candidate_splitting() {
    let mut options = Options::gfm();
    options.parse.inline_code_info = true;
    assert_paths(
        "Use ruby:`Object.new` and rust:`Vec::new()`.",
        &options,
        "<p>Use <code class=\"language-ruby\">Object.new</code> and <code class=\"language-rust\">Vec::new()</code>.</p>",
    );
}

#[test]
fn escaped_punctuation_joins_email_postprocessing_without_splitting_normal_text() {
    // As on GitHub, an email is read through escapes (#360).
    assert_paths(
        r"<foo\+@bar.example.com> \~foo@example.org",
        &Options::gfm(),
        "<p>&lt;<a href=\"mailto:foo+@bar.example.com\">foo+@bar.example.com</a>&gt; ~<a href=\"mailto:foo@example.org\">foo@example.org</a></p>",
    );
}

#[test]
fn normalized_titles_decode_entities_and_escapes_after_indentation_is_removed() {
    assert_paths(
        "[a](url \"\n  a&amp;b\\*c\")",
        &Options::default(),
        "<p><a href=\"url\" title=\"\na&amp;b*c\">a</a></p>",
    );
}

#[test]
fn raw_values_replace_nulls_while_preserving_literal_markdown() {
    assert_paths(
        "before `\\*\0&copy;` after",
        &Options::default(),
        "<p>before <code>\\*�&amp;copy;</code> after</p>",
    );
}

#[test]
fn reference_labels_handle_continuation_padding_tabs_and_escaped_brackets() {
    for (source, expected) in [
        (
            "[x][a\n  b]\n\n[a b]: /url",
            "<p><a href=\"/url\">x</a></p>\n",
        ),
        (
            "a\t[x][b\tc]\n\n[b c]: /url",
            "<p>a\t<a href=\"/url\">x</a></p>\n",
        ),
        (
            "[x][a\t\\]]\n\n[a \\]]: /url",
            "<p><a href=\"/url\">x</a></p>\n",
        ),
        (
            "a\t[x][b\t\\]\tc]\n\n[b \\] c]: /url",
            "<p>a\t<a href=\"/url\">x</a></p>\n",
        ),
    ] {
        assert_paths(source, &Options::default(), expected);
    }
}

#[test]
fn task_markers_hold_no_line_ending_and_incomplete_markers_remain_literal() {
    // As in cmark-gfm, a line ending in the brackets is no marker, whatever its spelling.
    for (source, expected) in [
        ("- [", "<ul>\n<li>[</li>\n</ul>"),
        ("- [\r\n] done", "<ul>\n<li>[\n] done</li>\n</ul>"),
        ("- [\r] done", "<ul>\n<li>[\n] done</li>\n</ul>"),
        ("- [\n] done", "<ul>\n<li>[\n] done</li>\n</ul>"),
    ] {
        assert_paths(source, &Options::gfm(), expected);
    }
}

#[test]
fn table_pipe_quoting_in_inline_text() {
    let options = Options::gfm();
    assert_paths(
        "| a\\|b |\n| --- |",
        &options,
        "<table>\n<thead>\n<tr>\n<th>a|b</th>\n</tr>\n</thead>\n</table>",
    );
}
