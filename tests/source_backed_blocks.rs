// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

use base_markdown::{render_events, to_html_with_options, Document, EventParser, Options};

fn assert_html(source: &str, options: &Options, expected: &str) {
    assert_eq!(
        to_html_with_options(source, options),
        expected,
        "{source:?}"
    );
    let mut output = String::new();
    render_events(
        source,
        EventParser::new(source, &options.parse),
        &options.compile,
        &mut output,
    )
    .unwrap();
    assert_eq!(output, expected, "checked events: {source:?}");
    let document = Document::parse(source, &options.parse).unwrap();
    output.clear();
    document.render_html(&options.compile, &mut output).unwrap();
    assert_eq!(output, expected, "document: {source:?}");
}

#[test]
fn disabling_tables_keeps_other_classifiers() {
    let mut options = Options::gfm();
    options.parse.table = false;
    assert_html("a|b\n-|-\nc|d", &options, "<p>a|b\n-|-\nc|d</p>");
}

#[test]
fn definitions_preserve_following_content_and_container_continuation() {
    for (source, expected) in [
        ("[a]: /a\n    [b]: /b\n[b]", "<p><a href=\"/b\">b</a></p>"),
        ("[a]: /a\n    text [a]", "<p>text <a href=\"/a\">a</a></p>"),
        ("[a]: /a\n---", "<p>---</p>"),
        (
            "> [a]: /a\nlazy [a]",
            "<blockquote>\n<p>lazy <a href=\"/a\">a</a></p>\n</blockquote>",
        ),
        (
            "> [a\n> b]: /ab\n>\n> [a b]",
            "<blockquote>\n<p><a href=\"/ab\">a b</a></p>\n</blockquote>",
        ),
    ] {
        assert_html(source, &Options::default(), expected);
    }
}

#[test]
fn lazy_table_headers_keep_the_enclosing_container() {
    for (source, expected) in [
        ("- x\na|b\n  --|--", "<ul>\n<li>x\n<table>\n<thead>\n<tr>\n<th>a</th>\n<th>b</th>\n</tr>\n</thead>\n</table>\n</li>\n</ul>"),
        ("> --|--\n--|--\n> --|--", "<blockquote>\n<p>--|--</p>\n<table>\n<thead>\n<tr>\n<th>--</th>\n<th>--</th>\n</tr>\n</thead>\n</table>\n</blockquote>"),
    ] {
        assert_html(source, &Options::gfm(), expected);
    }
}

#[test]
fn tables_accept_inline_syntax_and_ordinary_header_opening_bytes() {
    for (header, row, expected_header, expected_row) in [
        ("item", "text", "item", "text"),
        ("`code`", "~~old~~", "<code>code</code>", "<del>old</del>"),
        ("~~old~~", "`code`", "<del>old</del>", "<code>code</code>"),
    ] {
        assert_html(
            &format!("{header}|b\n--|--\n{row}|d"),
            &Options::gfm(),
            &format!("<table>\n<thead>\n<tr>\n<th>{expected_header}</th>\n<th>b</th>\n</tr>\n</thead>\n<tbody>\n<tr>\n<td>{expected_row}</td>\n<td>d</td>\n</tr>\n</tbody>\n</table>"),
        );
    }
}

// A definition is read from its paragraph's text when the paragraph closes, so the indented line after it continues that paragraph, as after any paragraph, where an indented line heads no table (#257): a definition-looking one is another definition.
#[test]
fn indented_table_headers_after_definitions_head_tables() {
    // A line indented four columns that continues a paragraph heads a table, as one indented less
    // does, as in cmark-gfm (#343). cmark-gfm leaves the definition before it as text, as the
    // table splits its paragraph; this parser keeps extracting it.
    let table = |head: &str| {
        format!("<table>\n<thead>\n<tr>\n<th>{head}</th>\n<th>y</th>\n</tr>\n</thead>\n</table>\n")
    };
    for (header, expected) in [
        ("[x]|y", table("[x]")),
        ("x|y", table("x")),
        ("[x]: /x|y", table("[x]: /x")),
    ] {
        for indent in ["", "    ", "\t"] {
            assert_html(
                &format!("[d]: /d\n{indent}{header}\n-|-\n"),
                &Options::gfm(),
                &expected,
            );
        }
    }
}

/// A complete tag alone on its line, which would start an HTML block of kind 7, cannot interrupt
/// a paragraph, so it continues one lazily in a container too, as in cmark, while one of kinds
/// 1–6 ends the container (#420).
#[test]
fn complete_html_continues_a_lazy_paragraph_as_an_ordinary_one() {
    let mut options = Options::default();
    options.compile.allow_dangerous_html = true;
    // cmark 0.31.1's HTML for each.
    for (source, expected) in [
        ("a\n<a>", "<p>a\n<a></p>"),
        ("> a\n<a>", "<blockquote>\n<p>a\n<a></p>\n</blockquote>"),
        (
            "> a\n<a>\nb",
            "<blockquote>\n<p>a\n<a>\nb</p>\n</blockquote>",
        ),
        ("- a\n<a>", "<ul>\n<li>a\n<a></li>\n</ul>"),
        ("- x\n</pre>", "<ul>\n<li>x\n</pre></li>\n</ul>"),
        (
            "- > x\n<x>",
            "<ul>\n<li>\n<blockquote>\n<p>x\n<x></p>\n</blockquote>\n</li>\n</ul>",
        ),
        (
            "> a\n</div>",
            "<blockquote>\n<p>a</p>\n</blockquote>\n</div>",
        ),
        (
            "> <a>\n*bar*",
            "<blockquote>\n<a>\n</blockquote>\n<p><em>bar</em></p>",
        ),
    ] {
        assert_html(source, &options, expected);
    }
}

#[test]
fn frontmatter_is_removed_before_parsing_the_body() {
    let options = Options::default();
    for source in ["", "\u{feff}"] {
        assert_html(source, &options, "");
    }
    assert_html("---\na: b\n---\n\n$$\nx\n$$", &options, "<p>$$\nx\n$$</p>");
}

#[test]
fn definition_titles_strip_continuation_padding_and_normalize_line_endings() {
    for ending in ["\r", "\n", "\r\n"] {
        for first in ["first", "first&amp;"] {
            let source = format!("[a]: /d \"{first}{ending}  second\"{ending}{ending}[a]");
            assert_html(
                &source,
                &Options::default(),
                &format!("<p><a href=\"/d\" title=\"{first}\nsecond\">a</a></p>"),
            );
        }
    }
}

#[test]
fn invalid_definitions_leave_their_authored_text_visible() {
    for source in [
        "[a[b]: /d",
        "[a\nb[c]: /d",
        "[a]: /d\u{b}",
        "[a]: /d (a(b))",
    ] {
        assert_html(source, &Options::default(), &format!("<p>{source}</p>"));
    }
    for (control, encoded) in [("\u{1}", "%01"), ("\u{b}", "%0B"), ("\u{7f}", "%7F")] {
        assert_html(
            &format!("[a]: <b{control}c>\n\n[a]"),
            &Options::default(),
            &format!("<p><a href=\"b{encoded}c\">a</a></p>"),
        );
        let source = format!("[a]: /d{control}");
        assert_html(&source, &Options::default(), &format!("<p>{source}</p>"));
    }
}

#[test]
fn definition_label_limits_count_tabs_and_escaped_brackets() {
    let options = Options::default();
    for prefix in ["", "   ", "> \t"] {
        let label = "a\t\\]\\\\b";
        let source = format!("{prefix}[{label}]: /d\n\n{prefix}[{label}]");
        let expected = if prefix.starts_with('>') {
            "<blockquote>\n</blockquote>\n<blockquote>\n<p><a href=\"/d\">a\t]\\b</a></p>\n</blockquote>"
        } else {
            "<p><a href=\"/d\">a\t]\\b</a></p>"
        };
        assert_html(&source, &options, expected);
    }
    // At most 1,000 bytes, as cmark-gfm reads them, a tab one.
    for count in [999, 1000, 1001] {
        let label = "\t".repeat(count - 1) + "a";
        let source = format!("[{label}]: /d\n\n[{label}]");
        let output = to_html_with_options(&source, &Options::default());
        assert_eq!(output.contains("href=\"/d\""), count <= 1000);
    }
}
