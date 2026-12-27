// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! The writer follows the dialect a document was parsed with, `Document::parse_options` (#257):
//! it writes what those options read, and where no spelling reads back under them, returns
//! `unwritable-node`.

mod support;
use support::session::commit_unchanged;

use support::unchanged_by_normalize;

use base_markdown::{
    stream::{EventKind, Tag, Text},
    Document, MarkdownOptions, ParseOptions,
};
use pretty_assertions::assert_eq;
use support::fixture::{to_markdown, to_markdown_with_options};
use support::round_trip::{round_trip, Outcome};

/// Options from a list of changes to the defaults: `!name` turns a construct off, and `name` turns
/// an option on.
fn options(changes: &[&str]) -> ParseOptions {
    let mut options = ParseOptions::default();
    for change in changes {
        let (on, name) = match change.strip_prefix('!') {
            Some(name) => (false, name),
            None => (true, *change),
        };
        match name {
            "autolink_literal" => options.autolink_literal = on,
            "footnote" => options.footnote = on,
            "table" => options.table = on,
            "html_block_blank_lines" => options.html_block_blank_lines = on,
            "inline_code_info" => options.inline_code_info = on,
            "unbound_references" => options.unbound_references = on,
            _ => panic!("unknown option {}", name),
        }
    }
    options
}

/// Each source, parsed under its options and normalized, is written as expected, and reads back
/// under the same options as the same document.
fn check(cases: &[(&[&str], &str, &str)]) {
    check_with(&MarkdownOptions::default(), cases);
}

/// As [`check`], writing with `markdown`.
fn check_with(markdown: &MarkdownOptions, cases: &[(&[&str], &str, &str)]) {
    for &(changes, source, expected) in cases {
        let options = options(changes);
        let document = support::normalized(Document::parse(source, &options).unwrap());
        assert_eq!(
            to_markdown_with_options(&document, markdown).unwrap(),
            expected,
            "{:?} {:?}",
            changes,
            source
        );
        assert!(
            matches!(round_trip(document, markdown, false), Outcome::Pass),
            "{:?} {:?} does not round trip",
            changes,
            source
        );
    }
}

/// Single-line headings are written ATX.
#[test]
fn headings() {
    check(&[(&[], "a\n=\n", "# a\n"), (&[], "a\n-\n", "## a\n")]);
}

#[test]
fn hard_breaks() {
    check(&[(&[], "a  \nb", "a\\\nb\n"), (&[], "a\\\nb", "a\\\nb\n")]);
}

#[test]
fn code() {
    check(&[(&[], "    x\n", "```\nx\n```\n")]);
}

/// Angle autolinks are independent of the literal autolink extension.
#[test]
fn links() {
    check(&[
        (&["!autolink_literal"], "<https://a.b>", "<https://a.b>\n"),
        (&[], "x <https://a.b> www.a.b", "x <https://a.b> www.a.b\n"),
    ]);
}

/// Link text that starts with `^` is escaped only where `[^` would start a footnote call (#215).
#[test]
fn caret_link_text() {
    check(&[
        (
            &[],
            "[\\^n](/l)\n\n[^n]: note\n",
            "[\\^n](/l)\n\n[^n]: note\n",
        ),
        (&["!footnote"], "[\\^n](/l)", "[^n](/l)\n"),
    ]);
}

/// With `ParseOptions::inline_code_info`, which the default options enable, a `:` after language
/// characters before code is escaped, so the characters are not read as its language (#180),
/// and attention next to a language is written with a marker that keeps it whole (#185).
#[test]
fn inline_code_info() {
    check(&[
        (&["!inline_code_info"], "a\\_b:`c`", "a_b:`c`\n"),
        (&[], "a\\_b:`c`", "a_b\\:`c`\n"),
        (&[], "- a\\_b:`c`", "- a_b\\:`c`\n"),
        (&[], "- [ ] a\\_b:`c`", "- [ ] a_b\\:`c`\n"),
        (&[], "_a_**a**x:`v`", "_a_**a**x:`v`\n"),
        // A literal autolink ends before a language, so one that starts with `www.` is written as
        // it is, wherever a literal could start before it.
        (&[], "www.a:`c`", "www.a:`c`\n"),
        (&[], "[www.a:`c`", "\\[www.a:`c`\n"),
        (&[], "[WWW.a:`c`", "\\[WWW.a:`c`\n"),
        (&[], "&#126;www.a:`c`", "\\~www.a:`c`\n"),
        (&[], "a&#x20;www.a:`c`", "a www.a:`c`\n"),
        (&[], "&#x28;www.a:`c`", "(www.a:`c`\n"),
        (&[], "a&#x2A;www.a:`c`", "a\\*www.a:`c`\n"),
        (&[], "a&#xA;www.a:`c`", "a&#xA;www.a:`c`\n"),
        (&[], "x~)\\.[www.a.b:`c~d`", "x\\~).\\[www.a.b:`c~d`\n"),
    ]);
}

/// A literal link that only closing emphasis, strong or strikethrough separates from code with a
/// language is written bare, its only spelling: its runs cannot close after `)` or `>` before the
/// language. The literal ends before the runs, which are trailing punctuation, and before the
/// language (#185). A letter before a scheme or email is written as a reference, which the literal
/// does not take, and so is a character after which an email does not start, or would start
/// earlier, as `\\`, `/`, `_` or `@`, while it starts after `é`; elsewhere the link keeps its
/// explicit form.
#[test]
fn literal_in_attention_before_a_language() {
    check(&[
        (&[], "*www.a.b*k:`c`", "*www.a.b*k:`c`\n"),
        (&[], "**www.a.b**k:`c`", "**www.a.b**k:`c`\n"),
        (&[], "~~www.a.b~~k:`c`", "~~www.a.b~~k:`c`\n"),
        (&[], "***www.a.b***k:`c`", "***www.a.b***k:`c`\n"),
        (&[], "*https://a.b*k:`c`", "*https://a.b*k:`c`\n"),
        (&[], "*x www.a.b*k:`c`", "*x www.a.b*k:`c`\n"),
        (&[], "*a@b.c*k:`c`", "*a@b.c*k:`c`\n"),
        (&[], "*x mailto:a@b.c*k:`c`", "*x mailto:a@b.c*k:`c`\n"),
        (&[], "*x:xmpp:a@b.c/r*k:`c`", "*x:xmpp:a@b.c/r*k:`c`\n"),
        (&[], "*x(www.a.b*k:`c`", "*x(www.a.b*k:`c`\n"),
        (&[], "*x\nwww.a.b*k:`c`", "*x\nwww.a.b*k:`c`\n"),
        (&[], "~~-https://a.b~~k:`c`", "~~-https://a.b~~k:`c`\n"),
        (
            &[],
            "~~__http://a.b/c~~k:`c`",
            "~~\\_\\_http://a.b/c~~k:`c`\n",
        ),
        (&[], "*`c`a@b.c*k:`c`", "*`c`a@b.c*k:`c`\n"),
        (&[], "*<b>www.a.b*k:`c`", "*<b>www.a.b*k:`c`\n"),
        (
            &[],
            "*~~&#x61;https://a.b*k:`c`",
            "*\\~\\~&#x61;https://a.b*k:`c`\n",
        ),
        (&[], "~~*a*https://a.b~~k:`c`", "~~*a*https://a.b~~k:`c`\n"),
        (&[], "~~*a*b@c.d~~k:`c`", "~~*a*b@c.d~~k:`c`\n"),
        (&[], "~~*a*www.a.b~~k:`c`", "~~*a*www.a.b~~k:`c`\n"),
        (
            &[],
            "*[^1]www.a.b*k:`c`\n\n[^1]: n",
            "*[^1]www.a.b*k:`c`\n\n[^1]: n\n",
        ),
        (&[], "*<b>https://a.b*k:`c`", "*<b>https://a.b*k:`c`\n"),
        (
            &[],
            "*![i](u)https://a.b*k:`c`",
            "*![i](u)https://a.b*k:`c`\n",
        ),
        (&[], "*[a](u)b@c.d*k:`c`", "*[a](u)b@c.d*k:`c`\n"),
        // An email is read through a character reference (#360).
        (&[], "*x&#x61;b@c.d*k:`c`", "*xab@c.d*k:`c`\n"),
        (&[], "*x&#x61;mailto:b@c.d*k:`c`", "*xamailto:b@c.d*k:`c`\n"),
        (&[], "*x  \nhttps://a.b*k:`c`", "*x\\\nhttps://a.b*k:`c`\n"),
        (&[], "*:WWW.a.ba@b.c*k:`c`", "*:WWW.a.ba@b.c*k:`c`\n"),
        (&[], "a *:WWW.a.ba@b.c*k:`c`", "a *:WWW.a.ba@b.c*k:`c`\n"),
        (&[], "*x&#x61;WWW.a.ba@b.c*k:`c`", "*xaWWW.a.ba@b.c*k:`c`\n"),
        (&[], "*`c`www.a.ba@b.c*k:`c`", "*`c`www.a.ba@b.c*k:`c`\n"),
        (&[], "*!www.a@b.cd*k:`c`", "*!www.a@b.cd*k:`c`\n"),
        (&[], "*x:a@b.c*k:`c`", "*x:a@b.c*k:`c`\n"),
        (&[], "*mailto&#x3A;a@b.c*k:`c`", "*mailto:a@b.c*k:`c`\n"),
        (&[], "*éa@b.c*k:`c`", "*éa@b.c*k:`c`\n"),
        // An email starts after `/` and `\`, as on GitHub (#302), so they need no reference.
        (&[], "*\\\\a@b.c*k:`c`", "*\\a@b.c*k:`c`\n"),
        (&[], "*\\/a@b.c*k:`c`", "*/a@b.c*k:`c`\n"),
        // An email is read through an escape (#360).
        (&[], "*x\\_a@b.c*k:`c`", "*x_a@b.c*k:`c`\n"),
        (&[], "*x.a&#x2E;a@b.c*k:`c`", "*x.a.a@b.c*k:`c`\n"),
        (&[], "**a@b.c__a@b.c**k:`c`", "**a&#x40;b.c__a@b.c**k:`c`\n"),
        (&[], "*\\\\https://a.b*k:`c`", "*\\https://a.b*k:`c`\n"),
        (&[], "*éhttps://a.b*k:`c`", "*éhttps://a.b*k:`c`\n"),
        // A `www.` literal whose text holds an `@` keeps the `_` before it.
        (
            &[],
            "*x__WWW.a.ba@b.c*rust:`v`",
            "*x__WWW.a.ba@b.c*rust:`v`\n",
        ),
        (
            &[],
            "*www.a.b* k:`c`",
            "*[www.a.b](https://www.a.b)* k:`c`\n",
        ),
    ]);
}

/// Literals are escaped in text as written, after the edits at its end: before a language, a
/// letter is written as a reference and the `_` before it escaped. An email is read through the
/// escape (#360), so `a@b.c_` before `&#x61;` keeps the `_` that keeps its domain from being one.
#[test]
fn literals_after_edits_before_a_language() {
    check(&[
        (&[], "a@b.c_&#x61;rust:`v`", "a@b.c\\_&#x61;rust:`v`\n"),
        (
            &[],
            "x.a@b.ca_&#x61;rust:`v`",
            "x.a@b.ca\\_&#x61;rust:`v`\n",
        ),
        (
            &[],
            "mailto:a@b.c__&#x61;www.d:`e`",
            "mailto:a@b.c\\_\\_&#x61;www.d:`e`\n",
        ),
        (
            &[],
            // The resource is read through the reference, and ends in a letter (#360).
            "xmpp:a@b.c/r_&#x61;rust:`v`",
            "<xmpp:a@b.c/r_a>rust:`v`\n",
        ),
        (
            &[],
            "x-y:``c``mailto:a@b.cWWW.a.b_&#x61;x-y:``c``",
            "x-y:`c`mailto:a@b.cWWW.a.b\\_&#x61;x-y:`c`\n",
        ),
        (
            &[],
            "a@b.c_&#x61;rust:`v`.a@b.c",
            "a@b.c\\_&#x61;rust:`v`<.a@b.c>\n",
        ),
        (
            &[],
            "www.a.b_&#x61;rust:`v`",
            "www\\.a.b\\_&#x61;rust:`v`\n",
        ),
    ]);
}

/// An email written bare holds its `_` as text, which the parser reads as delimiters before it
/// finds emails, unless it is between letters or digits: a `_` run next to one would join its
/// first `_`, and a `_` run open around it, or one later that can open and close, could close at
/// one. Between whitespace, such an email is written `<…>`; before a language, where it is the last
/// child of attention, no `_` run is written next to or around it, and where only such a run would
/// do, it has no spelling. A `www.` or scheme literal is read before attention, so its `_` is not
/// a delimiter, and a literal never ends in a marker, which is trailing punctuation.
#[test]
fn email_with_underscore_in_attention() {
    check(&[
        (&[], "*_a@b.c*k:`c`", "*_a@b.c*k:`c`\n"),
        (&[], "~~_a@b.c~~k:`c`", "~~_a@b.c~~k:`c`\n"),
        (&[], "**x _a@b.c**k:`c`", "**x _a@b.c**k:`c`\n"),
        (&[], "*x a._b@c.d*k:`c`", "*x a._b@c.d*k:`c`\n"),
        (&[], "_a@b.c", "<_a@b.c>\n"),
        (&[], "x a_b@c.d y", "x a_b@c.d y\n"),
        // The `_` of the first email, written bare, would open emphasis that the run after `a.`,
        // which can open and close, closes.
        (
            &[],
            "a._b@c.d\n/a._b@c.dxmpp:a@b.c/ra._b@c.d__[",
            "<a._b@c.d>\n/a.*<b@c.dxmpp>:<a@b.c>/ra.<b@c.d>*\\[\n",
        ),
    ]);
    let underscore = MarkdownOptions {
        emphasis: '_',
        strong: '_',
        ..MarkdownOptions::default()
    };
    check_with(
        &underscore,
        &[
            (&[], "*x _a@b.c y*", "_x <_a@b.c> y_\n"),
            (&[], "*x mailto:_a@b.c y*", "_x <mailto:_a@b.c> y_\n"),
            (&[], "*x a_b@c.d y*", "_x a_b@c.d y_\n"),
            (&[], "*x https://a.b/_c y*", "_x https://a.b/_c y_\n"),
        ],
    );
    // The emphasis in emphasis is unwrapped, and the emphasis, which cannot close with `_` before
    // the language, closes with `*` after the email.
    check_with(
        &MarkdownOptions::default(),
        &[(&[], "***)*_a@b.c*k:`c`", "\\**)_a@b.c*k:`c`\n")],
    );
    // With `_` preferred, the emphasis is not written with it, as the email's `_` is inside.
    check_with(
        &underscore,
        &[(&[], "***)*_a@b.c*k:`c`", "\\**)_a@b.c*k:`c`\n")],
    );
}

/// A literal that holds a `:` before code, which the parser read as a literal only as the `_`
/// before it kept the language from being one, is not written bare once normalizing unwraps that
/// emphasis, as between spaces its text would read as a language and code.
#[test]
fn literal_holding_a_language_is_not_written_bare() {
    check(&[
        (
            &[],
            "*a _www.k:`c` ~_*",
            "*a [www.k:\\`c\\`](https://www.k:`c`) \\~*\n",
        ),
        (
            &[],
            "_x _WWW.k:`c`_\n._",
            "*x [WWW.k:\\`c\\`](https://WWW.k:`c`)\n.*\n",
        ),
    ]);
}

/// Code whose language starts with `www.` round trips wherever an edit puts it: a literal
/// autolink ends before a language (#180).
#[test]
fn www_language_in_edited_trees() {
    for (before, emphasis, expected) in [
        (None, false, "www.a:`c`\n"),
        (Some(" "), false, "&#x20;www.a:`c`\n"),
        (Some("x "), false, "x www.a:`c`\n"),
        (Some("("), false, "(www.a:`c`\n"),
        (None, true, "*www.a:`c`*\n"),
        (Some("x "), true, "x *www.a:`c`*\n"),
    ] {
        let document = Document::parse(String::new(), &ParseOptions::default()).unwrap();
        let root = document.root();
        let mut editor = document.edit(MarkdownOptions::default());
        let paragraph = editor
            .append_child(root, EventKind::Start(Tag::Paragraph))
            .unwrap();
        if let Some(text) = before {
            editor
                .append_child(paragraph, EventKind::Text(Text::from(String::from(text))))
                .unwrap();
        }
        let parent = if emphasis {
            editor
                .append_child(paragraph, EventKind::Start(Tag::Emphasis))
                .unwrap()
        } else {
            paragraph
        };
        editor
            .append_child(
                parent,
                EventKind::Code {
                    value: Text::Literal("c"),
                    language: Some(Text::Literal("www.a")),
                },
            )
            .unwrap();
        // The commit normalizes the tree before it is written.
        let document = editor.commit();
        assert_eq!(to_markdown(&document).unwrap(), expected, "{:?}", before);
        assert!(
            matches!(
                round_trip(document, &MarkdownOptions::default(), false),
                Outcome::Pass
            ),
            "{:?} {} does not round trip",
            before,
            emphasis
        );
    }
}

/// With `ParseOptions::html_block_blank_lines`, an HTML block of kind 6 or 7 holds the blank
/// lines before more HTML, which are written as they are, truly blank, but for a block quote's
/// `>`.
#[test]
fn html_block_blank_lines() {
    let on = &["html_block_blank_lines"][..];
    check(&[
        (on, "<div>\n\nx\n", "<div>\n\nx\n"),
        (on, "<div>\n\n<p>\n", "<div>\n\n<p>\n"),
        (on, "<div>\n\n\n    <p>\n", "<div>\n\n\n    <p>\n"),
        (
            on,
            "- <div>\n\n      <p>\n- b\n",
            "- <div>\n\n      <p>\n- b\n",
        ),
        (on, "> <div>\n>\n>     <p>\n", "> <div>\n>\n>     <p>\n"),
        (on, "<div>\n", "<div>\n"),
    ]);
}

/// Shapes that the default options get wrong on main, found by the dialect round trip.
#[test]
fn default_dialect() {
    check(&[
        // A task item's checkbox before a line ending (#199).
        (&[], "- [ ] \n  b\n", "- [ ]\n  b\n"),
        // A marker after definitions is text, as a task item's first block is its paragraph, as
        // the GFM spec and cmark-gfm read it (#403), so its `[` is escaped, as at any line start.
        (&[], "- [r]: /u\n  [ ] a\n", "- [r]: /u\n  \\[ ] a\n"),
        (
            &["!unbound_references"],
            "- [r]: /u\n  [x]\ta\n  b\n",
            "- [r]: /u\n  \\[x]\ta\n  b\n",
        ),
        // With unbound references, `[x]` is a reference, which no definition binds, and is written
        // as one.
        (
            &[],
            "- [r]: /u\n  [x]\ta\n  b\n",
            "- [r]: /u\n  [x]\ta\n  b\n",
        ),
        // A line of inline HTML that would start a block or a table's delimiter row.
        (
            &[],
            "a <x y=\"\n    </div>\">",
            "a <x y=\"\n    </div>\">\n",
        ),
        (
            &[],
            "- a <!X\n| a |\n| - |\n-->",
            "- a <!X\n  | a |\n      | - |\n  -->\n",
        ),
        // An item that starts with an HTML block indented by spaces.
        (&[], "1.       \n      </div>\n", "1.\n      </div>\n"),
    ]);
}

/// A table parsed as text without `ParseOptions::table` is written as it is.
#[test]
fn tables() {
    check(&[
        (&["!table"], "| a |\n| - |\n", "| a |\n| - |\n"),
        (&[], "| a |\n\\| - |\n", "| a |\n\\| - |\n"),
    ]);
}

/// Attention next to a language is written with `*`, which no language holds, whatever marker the
/// options prefer (#185).
#[test]
fn attention_next_to_a_language() {
    // The default options read languages.
    let options = ParseOptions::default();
    let markdown = MarkdownOptions {
        emphasis: '_',
        ..MarkdownOptions::default()
    };
    for (source, expected) in [
        ("*a*rust:`v`", "*a*rust:`v`\n"),
        ("xa*rust:`v`*", "xa*rust:`v`*\n"),
    ] {
        let document = support::normalized(Document::parse(source, &options).unwrap());
        assert_eq!(
            support::fixture::to_markdown_with_options(&document, &markdown).unwrap(),
            expected,
            "{:?}",
            source
        );
        assert!(
            matches!(round_trip(document, &markdown, false), Outcome::Pass),
            "{:?} does not round trip",
            source
        );
    }
}

/// Code after an HTML block of kind 6 or 7 is fenced, and no fence starts HTML, so the block does
/// not continue over the blank line to it, also where the code's first line starts HTML.
#[test]
fn code_after_html_block_blank_lines() {
    let options = options(&["html_block_blank_lines"]);
    let markdown = MarkdownOptions::default();
    for (source, written) in [
        ("<div>\n\n```\n<p>\n```\n", "<div>\n\n```\n<p>\n```\n"),
        (
            "<div>\n\n```\n\n  <!-- c -->\n```\n",
            "<div>\n\n```\n\n  <!-- c -->\n```\n",
        ),
        ("<div>\n\n```\nx\n```\n", "<div>\n\n```\nx\n```\n"),
        ("> <div>\n\n```\n<p>\n```\n", "> <div>\n\n```\n<p>\n```\n"),
    ] {
        let document = support::normalized(Document::parse(source, &options).unwrap());
        let output = support::fixture::to_markdown_with_options(&document, &markdown).unwrap();
        assert_eq!(output, written, "{:?}", source);
        assert!(matches!(
            round_trip(document, &markdown, false),
            Outcome::Pass
        ));
    }
}

/// A list's bullet does not join it to the list before: it is the preferred bullet, else the one
/// that alternates with it, else the third. Code that starts an item is fenced, so no line of it
/// makes a thematic break with the bullet.
#[test]
fn bullets_around_code() {
    // Items that start with code that was indented, whatever its lines hold, take the preferred
    // bullet, and a list after a list takes the one that alternates with it, as other lists do.
    check(&[
        (&[], "*     --\n", "- ```\n  --\n  ```\n"),
        (&[], "*     - -\n", "- ```\n  - -\n  ```\n"),
        (&[], "+     -\t-\n", "- ```\n  -\t-\n  ```\n"),
        (
            &[],
            "+     ++\n+     **\n",
            "- ```\n  ++\n  ```\n- ```\n  **\n  ```\n",
        ),
        (
            &[],
            "+     **\n+     --\n",
            "- ```\n  **\n  ```\n- ```\n  --\n  ```\n",
        ),
        (
            &[],
            "+     --\n+     **\n",
            "- ```\n  --\n  ```\n- ```\n  **\n  ```\n",
        ),
        (&[], "* a\n+     **\n", "- a\n\n* ```\n  **\n  ```\n"),
        (
            &[],
            "+     **\n\n\n-     **\n",
            "- ```\n  **\n  ```\n\n* ```\n  **\n  ```\n",
        ),
        // So do items nested on the line of the markers before them.
        (&[], "- *     -\n", "- - ```\n    -\n    ```\n"),
        (&[], "1. +     --\n", "1. - ```\n     --\n     ```\n"),
        (&[], "1. +     **\n", "1. - ```\n     **\n     ```\n"),
    ]);
    check(&[
        // A list after one of `-` whose item starts with a rule of `*` takes the third, as `*`
        // would make the item a rule (#227).
        (&[], "- a\n+ ***\n", "- a\n\n+ ***\n"),
        // Fenced code makes no thematic break, so adjacent lists alternate as before.
        (
            &[],
            "- ```\n  --\n  ```\n* ```\n  --\n  ```\n",
            "- ```\n  --\n  ```\n\n* ```\n  --\n  ```\n",
        ),
        (
            &[],
            "- ```\n  ++\n  ```\n* ```\n  ++\n  ```\n",
            "- ```\n  ++\n  ```\n\n* ```\n  ++\n  ```\n",
        ),
        (
            &[],
            "- ```\n  - -\n  ```\n* ```\n  - -\n  ```\n",
            "- ```\n  - -\n  ```\n\n* ```\n  - -\n  ```\n",
        ),
    ]);
    let tildes = MarkdownOptions {
        fence: '~',
        ..MarkdownOptions::default()
    };
    check_with(
        &tildes,
        &[(
            &[],
            "- ```\n  --\n  ```\n* ```\n  --\n  ```\n",
            "- ~~~\n  --\n  ~~~\n\n* ~~~\n  --\n  ~~~\n",
        )],
    );
    // A list whose item starts with a rule of its bullet's character, after a list of the bullet
    // that alternates with it, takes the third (#227).
    let dash_rule = MarkdownOptions {
        rule: '-',
        ..MarkdownOptions::default()
    };
    check_with(
        &dash_rule,
        &[(&[], "- a\n+ b\n- ***\n", "- a\n\n* b\n\n+ ---\n")],
    );
    let plus = MarkdownOptions {
        bullet: '+',
        ..MarkdownOptions::default()
    };
    check_with(
        &plus,
        &[(
            &[],
            "- ```\n  ++\n  ```\n* ```\n  ++\n  ```\n",
            "+ ```\n  ++\n  ```\n\n* ```\n  ++\n  ```\n",
        )],
    );
    check_with(
        &plus,
        &[(
            &[],
            "+     ++\n+     **\n",
            "+ ```\n  ++\n  ```\n+ ```\n  **\n  ```\n",
        )],
    );
}

/// Each list's bullet is chosen without the lists after it: a list after another is ruled out
/// only by the bullet before it and, where an item starts with a rule, the rule's character, so
/// a run of lists of code alternates whatever the code holds (#257).
#[test]
fn bullets_of_lists_after_lists_of_code() {
    check(&[
        (
            &[],
            "- ```\n  --\n  ```\n- ```\n  **\n  ```\n* ```\n  --\n  ```\n* ```\n  **\n  ```\n",
            "- ```\n  --\n  ```\n- ```\n  **\n  ```\n\n* ```\n  --\n  ```\n* ```\n  **\n  ```\n",
        ),
        (
            &[],
            "* a\n-     **\n+     --\n+     **\n",
            "- a\n\n* ```\n  **\n  ```\n\n- ```\n  --\n  ```\n- ```\n  **\n  ```\n",
        ),
        (
            &[],
            "* a\n+ ```\n  --\n  ```\n+ ```\n  **\n  ```\n- ```\n  --\n  ```\n- ```\n  **\n  ```\n",
            "- a\n\n* ```\n  --\n  ```\n* ```\n  **\n  ```\n\n- ```\n  --\n  ```\n- ```\n  **\n  ```\n",
        ),
    ]);
}

/// A list written alone (`to_markdown_node`) follows no list and comes before none, as neither is
/// written, so each list of a run written alone takes the preferred bullet, `+` here, where the
/// whole document alternates them, and reads back as one block (#594).
#[test]
fn a_list_written_alone_reads_back_as_one_block() {
    let options = MarkdownOptions {
        bullet: '+',
        ..MarkdownOptions::default()
    };
    let document = support::normalized(
        Document::parse("* a\n+     - -\n+     * *\n", &ParseOptions::default()).unwrap(),
    );
    assert_eq!(
        to_markdown_with_options(&document, &options).unwrap(),
        "+ a\n\n* ```\n  - -\n  ```\n* ```\n  * *\n  ```\n"
    );
    let lists: Vec<_> = document.children(document.root()).collect();
    for (list, written) in lists
        .iter()
        .filter(|&&id| {
            matches!(
                document.node(id).unwrap().kind,
                EventKind::Start(Tag::List { .. })
            )
        })
        .zip(["+ a\n", "+ ```\n  - -\n  ```\n+ ```\n  * *\n  ```\n"])
    {
        let alone = support::fixture::to_markdown_node(&document, *list, &options).unwrap();
        assert_eq!(alone, written);
        let read =
            support::normalized(Document::parse(alone.as_str(), &ParseOptions::default()).unwrap());
        let blocks = read
            .children(read.root())
            .filter(|&id| !matches!(read.node(id).unwrap().kind, EventKind::Separator { .. }))
            .count();
        assert_eq!(blocks, 1, "{alone:?}");
    }
}

/// Code that starts an item is fenced, so the item takes any padding, which keeps an HTML block
/// after its list out of it (#620), and no line of the code makes a thematic break with a bullet,
/// which left lists of nested items no bullet (#604). With the removed `fences: false`, writing
/// the first and the fourth of these was refused.
#[test]
fn code_that_starts_an_item_is_fenced() {
    let star = MarkdownOptions {
        bullet: '*',
        rule: '-',
        ..MarkdownOptions::default()
    };
    for (source, options, written) in [
        (
            "- a\n  - -  ```\n       c\n       ```\n      <div>\n",
            &MarkdownOptions::default(),
            "- a\n  - -  ```\n       c\n       ```\n      <div>\n",
        ),
        (
            "- 1. -\n     - ***\n     +     --\n     +     **",
            &MarkdownOptions::default(),
            "- 1. -\n     - ***\n     * ```\n       --\n       ```\n     * ```\n       **\n       ```\n",
        ),
        (
            "- 1. -\n     - ***\n     +     --\n     +     **",
            &star,
            "* 1. *\n     * ---\n     - ```\n       --\n       ```\n     - ```\n       **\n       ```\n",
        ),
        (
            "- - +\n    + ***\n    - ```\n      --\n      ```\n    - ```\n      **\n      ```\n",
            &MarkdownOptions::default(),
            "- - +\n    + ***\n    - ```\n      --\n      ```\n    - ```\n      **\n      ```\n",
        ),
        (
            "- - +\n    + ***\n    - ```\n      --\n      ```\n    - ```\n      **\n      ```\n",
            &star,
            "* * +\n    + ---\n    * ```\n      --\n      ```\n    * ```\n      **\n      ```\n",
        ),
    ] {
        let document = support::normalized(Document::parse(source, &ParseOptions::default()).unwrap());
        assert_eq!(
            to_markdown_with_options(&document, options).unwrap(),
            written,
            "{:?}",
            source
        );
        assert!(
            matches!(round_trip(document, options, false), Outcome::Pass),
            "{:?}",
            source
        );
    }
}

/// An empty first item leaves its marker last on the line of the markers before it, which no
/// bullet may make a thematic break with them, whichever bullets the lists around it took: here
/// the outer list's other bullet, to differ from the list before it, and the inner list's,
/// because its preferred bullet is the rule's character and an item holds a rule. That other
/// bullet was written, as `- - -`, which read back as a thematic break. In a block quote, only
/// the markers after its `>` are on the line with it.
#[test]
fn bullets_of_empty_items_after_the_other_bullet() {
    let star = MarkdownOptions {
        bullet: '*',
        bullet_other: '-',
        rule: '*',
        ..MarkdownOptions::default()
    };
    let dash = MarkdownOptions {
        bullet: '-',
        bullet_other: '*',
        rule: '-',
        ..MarkdownOptions::default()
    };
    for (source, options, written) in [
        ("* a\n+ * -\n  * ---\n", &star, "* a\n\n- - *\n  - ***\n"),
        ("- a\n+ - *\n  - ***\n", &dash, "- a\n\n* * -\n  * ---\n"),
        (
            "> * a\n> + * -\n>   * ---\n",
            &star,
            "> * a\n>\n> - - *\n>   - ***\n",
        ),
        (
            "- > * a\n  > + * -\n  >   * ---\n",
            &star,
            "* > * a\n  >\n  > - - *\n  >   - ***\n",
        ),
    ] {
        let document =
            support::normalized(Document::parse(source, &ParseOptions::default()).unwrap());
        assert_eq!(
            to_markdown_with_options(&document, options).unwrap(),
            written
        );
        assert!(matches!(
            round_trip(document, options, false),
            Outcome::Pass
        ));
    }
}

/// A list in a block quote takes its bullet by the markers on its line after the quote's `>`,
/// which is written after the quote's content, and not by those before it, which are outside the
/// quote and join no thematic break in it: `- > - -` is written as it is, where the outer `-`
/// had ruled out the inner one, as `- > - *`.
#[test]
fn bullets_in_a_quote_after_markers_outside_it() {
    for source in ["- > - -\n", "- > > - -\n", "- - > - -\n", "- >\n  > - -\n"] {
        let document =
            support::normalized(Document::parse(source, &ParseOptions::default()).unwrap());
        let written = to_markdown(&document).unwrap();
        assert_eq!(written, source.replace(">\n  > ", "> "));
        assert!(matches!(
            round_trip(document, &MarkdownOptions::default(), false),
            Outcome::Pass
        ));
    }
}

/// Every bullet is checked against the line, so that none is ruled out where it reads back: the
/// first list's innermost here, of an empty item under `rule: '-'`, takes `-`, which makes no
/// thematic break with the markers before it on its line, `- *`.
#[test]
fn bullets_of_empty_items_are_checked_against_the_line() {
    let options = MarkdownOptions {
        bullet: '-',
        bullet_other: '*',
        rule: '-',
        ..MarkdownOptions::default()
    };
    let source = "+ + +\n    -     **\n    - ***\n  + ___\n+     --\n";
    let document = support::normalized(Document::parse(source, &ParseOptions::default()).unwrap());
    assert_eq!(
        to_markdown_with_options(&document, &options).unwrap(),
        "- * -\n    * ```\n      **\n      ```\n    * ---\n  * ---\n- ```\n  --\n  ```\n"
    );
    assert!(matches!(
        round_trip(document, &options, false),
        Outcome::Pass
    ));
}

/// Whether writing `document` returns `unwritable-node`.
fn unwritable(document: &Document<String>) -> bool {
    to_markdown(document).is_err_and(|error| error.rule_id == "unwritable-node")
}

/// A document of one heading of rank 1 holding `children`, under `options`. It is given as
/// events, as a producer gives one, so that the writer meets the heading as it is built, which
/// edits, whose commit normalizes, would not leave.
fn heading(options: &ParseOptions, children: Vec<EventKind<'static>>) -> Document<String> {
    use base_markdown::stream::{Event, TagKind};
    let empty = Document::parse(String::new(), options).unwrap();
    let mut events = vec![empty.node(empty.root()).unwrap().kind.clone()];
    events.push(EventKind::Start(Tag::Heading(1)));
    events.extend(children);
    events.push(EventKind::End(TagKind::Heading));
    events.push(EventKind::End(TagKind::Document));
    let mut builder = base_markdown::AstBuilder::with_options(options.clone());
    builder
        .consume(
            &mut events
                .into_iter()
                .map(|kind| Ok(Event { kind, span: 0..0 })),
            usize::MAX,
        )
        .unwrap();
    builder.finish(String::new()).unwrap()
}

/// A definition whose label starts with `^` is joined to the definition before it, indented so
/// it starts no footnote definition, and otherwise has no spelling (#208).
#[test]
fn caret_definitions() {
    check(&[
        (&[], "[a]: /u\n    [^b]: #\n", "[a]: /u\n    [^b]: #\n"),
        (
            &[],
            "- [a]: /u\n      [^b]: #\n      [^c]: d\n",
            "- [a]: /u\n      [^b]: #\n      [^c]: d\n",
        ),
        (&[], "[^a b]: /u\n", "[^a b]: /u\n"),
    ]);
    let document = Document::parse(String::from("[^b]: /u\n"), &options(&["!footnote"])).unwrap();
    assert_eq!(to_markdown(&document).unwrap(), "[^b]: /u\n");
    // Footnotes make it unwritable (#281).
    let mut editor = document.edit(MarkdownOptions::default());
    editor.set_parse_options(ParseOptions::default()).unwrap();
    let document = commit_unchanged(editor);
    assert_eq!(
        to_markdown(&document).unwrap_err().rule_id,
        "unwritable-node"
    );
    let document =
        Document::parse(String::from("[a]: /u\n[^b]: #\n"), &options(&["!footnote"])).unwrap();
    let mut editor = document.edit(MarkdownOptions::default());
    editor.set_parse_options(ParseOptions::default()).unwrap();
    let document = commit_unchanged(editor);
    assert_eq!(to_markdown(&document).unwrap(), "[a]: /u\n    [^b]: #\n");
}

/// A definition whose label starts with `^`, written alone with `to_markdown_node`, follows no
/// definition, so it has no spelling where it would read as a footnote definition's, and the
/// definition before it, or the container of both, is written as in the document (#351).
#[test]
fn caret_definitions_alone() {
    for (source, footnote) in [
        ("[a]: /u\n    [^b]: #\n", true),
        ("> [a]: /u\n>     [^b]: #\n", true),
        ("[a]: /u\n[^b]: #\n", false),
        ("[a]: /u\n    [^b c]: #\n", true),
    ] {
        let options = if footnote {
            ParseOptions::default()
        } else {
            options(&["!footnote"])
        };
        let document = Document::parse(source, &options).unwrap();
        let caret = |id| {
            matches!(&document.node(id).unwrap().kind, EventKind::Definition { label, .. }
                if label.resolve(document.source()).unwrap().starts_with('^'))
        };
        for id in document.descendants(document.root()) {
            let written =
                support::fixture::to_markdown_node(&document, id, &MarkdownOptions::default());
            let label = match &document.node(id).unwrap().kind {
                EventKind::Definition { label, .. } => label.resolve(document.source()).unwrap(),
                // The definitions' container writes them both, as `caret_definitions` checks.
                _ => {
                    assert!(written.is_ok(), "{:?}", source);
                    continue;
                }
            };
            match written {
                Ok(output) => {
                    // Only a label that holds whitespace, or one read without footnotes, has a
                    // spelling alone.
                    assert!(
                        !caret(id) || !footnote || label.contains(' '),
                        "{:?}",
                        source
                    );
                    assert_eq!(
                        output,
                        format!("[{}]: {}\n", label, if caret(id) { "#" } else { "/u" })
                    );
                }
                Err(error) => {
                    assert!(
                        caret(id) && footnote && !label.contains(' '),
                        "{:?}",
                        source
                    );
                    assert_eq!(error.rule_id, "unwritable-node");
                }
            }
        }
    }
}

/// A definition whose label starts with `^` is written as the continuation line of the definition
/// before it, and `normalize` keeps every copy, so a copy before one keeps it written (#208).
#[test]
fn a_caret_definition_after_a_copy_stays_written() {
    for (source, expected) in [
        (
            "[a]: /u\n\nx\n\n[a]: /u\n    [^b]: #\n",
            "[a]: /u\n\nx\n\n[a]: /u\n    [^b]: #\n",
        ),
        (
            "+ [a]: /u\n  [^b]: #\n  [a]: /u\n      [^b]: #\n",
            "- [a]: /u\n  [^b]: #\n  [a]: /u\n      [^b]: #\n",
        ),
        (
            "[a]: /u\n    [^b]: #\n\n[a]: /v\n    [^b]: #\n",
            "[a]: /u\n    [^b]: #\n\n[a]: /v\n    [^b]: #\n",
        ),
        (
            "[x]: /u\n    [^b]: #\n\n[a]: /1\n\n[a]: /2\n    [^b]: #\n",
            "[x]: /u\n    [^b]: #\n\n[a]: /1\n\n[a]: /2\n    [^b]: #\n",
        ),
        (
            "[x]: /u\n    [^b]: #\n\n[a]: /1\n\n[a]: /2\n    [^b]: #\n    [^c]: #\n",
            "[x]: /u\n    [^b]: #\n\n[a]: /1\n\n[a]: /2\n    [^b]: #\n    [^c]: #\n",
        ),
        (
            "[a]: /u\n    [^b]: #\n\n[a]: /v\n    [^b]: #\n    [^c]: #\n",
            "[a]: /u\n    [^b]: #\n\n[a]: /v\n    [^b]: #\n    [^c]: #\n",
        ),
    ] {
        let document =
            support::normalized(Document::parse(source, &ParseOptions::default()).unwrap());
        assert!(unchanged_by_normalize(&document), "{:?}", source);
        assert_eq!(to_markdown(&document).unwrap(), expected, "{:?}", source);
    }
    check(&[(
        &[],
        "[a]: /u\n\nx\n\n[a]: /u\n    [^b]: #\n",
        "[a]: /u\n\nx\n\n[a]: /u\n    [^b]: #\n",
    )]);
    // So does a detached tree.
    let document = Document::parse(
        "> [a]: /u\n>\n> [a]: /v\n>     [^b]: #\n\n[c]: /w\n",
        &ParseOptions::default(),
    )
    .unwrap();
    let quote = document
        .node(document.root())
        .unwrap()
        .first_child()
        .unwrap();
    let mut editor = document.edit(MarkdownOptions::default());
    editor.detach(quote).unwrap();
    editor.normalize();
    // Normalizing leaves the detached tree as it is, which the commit then frees. The commit's
    // own normalize, the second, changes nothing.
    assert_eq!(editor.view().descendants(quote).count(), 4);
    let document = commit_unchanged(editor);
    assert!(unchanged_by_normalize(&document));
    assert!(document.node(quote).is_none());
}

/// Escape a line that could start a delimiter row.
#[test]
fn delimiter_rows_checked_once_escaped() {
    check(&[(
        &[],
        ">www.b] ||\n-|-",
        // The literal takes the `]`, as in cmark-gfm (#300), and the space ends it.
        "> www.b] ||\n> \\-|-\n",
    )]);
}

/// Strikethrough between a letter and punctuation needs a character reference on each side.
#[test]
fn strikethrough_between_letters() {
    let document = heading(
        &ParseOptions::default(),
        vec![EventKind::Text(Text::Literal("a"))],
    );
    let heading = document
        .node(document.root())
        .unwrap()
        .first_child()
        .unwrap();
    let mut editor = document.edit(MarkdownOptions::default());
    let delete = editor
        .append_child(heading, EventKind::Start(Tag::Delete))
        .unwrap();
    editor
        .append_child(delete, EventKind::Text(Text::Literal(".b.")))
        .unwrap();
    editor
        .append_child(heading, EventKind::Text(Text::Literal("c")))
        .unwrap();
    let document = commit_unchanged(editor);
    assert_eq!(to_markdown(&document).unwrap(), "# &#x61;~~.b.~~&#x63;\n");
}

/// A heading ending in a hard break has no spelling until normalized (#271).
#[test]
fn headings_without_spelling() {
    let options = ParseOptions::default();
    let document = heading(
        &options,
        vec![EventKind::Text(Text::Literal("ab")), EventKind::HardBreak],
    );
    assert!(unwritable(&document));
    let document = support::normalized(document);
    let markdown = to_markdown(&document).unwrap();
    assert_eq!(markdown, "# ab\n");
    assert!(unwritable(&heading(
        &ParseOptions::default(),
        vec![EventKind::HardBreak]
    )));
}

/// An HTML block of kinds 1–5 that its last line does not close takes the blocks after it, so it
/// has no spelling there, and `normalize` closes it with a line of its end condition (#191).
#[test]
fn unclosed_html_blocks() {
    for (source, expected) in [
        ("<pre>\n", "<pre>\n</pre>\n\na\n"),
        ("- <PRE>\n- b\n", "- <PRE>\n  </PRE>\n  a\n- b\n"),
        ("> <!-- x\n", "> <!-- x\n> -->\n>\n> a\n"),
        ("<?\n", "<?\n?>\n\na\n"),
        ("<!A\n", "<!A\n>\n\na\n"),
        ("<![CDATA[\n", "<![CDATA[\n]]>\n\na\n"),
    ] {
        let document = Document::parse(String::from(source), &ParseOptions::default()).unwrap();
        let html = document
            .descendants(document.root())
            .find(|&id| matches!(document.node(id).unwrap().kind, EventKind::Html { .. }))
            .unwrap();
        let parent = document.node(html).unwrap().parent().unwrap();
        let item = matches!(
            document.node(parent).unwrap().kind,
            EventKind::Start(Tag::Item { .. })
        );
        let mut editor = document.edit(MarkdownOptions::default());
        // The line ending a tight item renders between its blocks is a separator's.
        if item {
            editor
                .append_child(
                    parent,
                    EventKind::Separator {
                        value: Text::Literal("\n"),
                        conditional: false,
                    },
                )
                .unwrap();
        }
        let paragraph = editor
            .append_child(parent, EventKind::Start(Tag::Paragraph))
            .unwrap();
        editor
            .append_child(paragraph, EventKind::Text(Text::Literal("a")))
            .unwrap();
        // The writer and `normalize` meet the tree as the edits built it in a copy of it.
        let built = support::session::as_built(editor.view());
        assert!(unwritable(&built), "{:?}", source);
        assert!(!unchanged_by_normalize(&built), "{:?}", source);
        let document = editor.commit();
        assert!(unchanged_by_normalize(&document), "{:?}", source);
        assert_eq!(to_markdown(&document).unwrap(), expected, "{:?}", source);
        assert!(
            matches!(
                round_trip(document, &MarkdownOptions::default(), false),
                Outcome::Pass
            ),
            "{:?} does not round trip",
            source
        );
    }
}

/// Emphasis, strong or strikethrough whose closing sequence follows punctuation before code with a
/// language has no spelling where `inline_code_info` reads the language, as the default options
/// do: `*` and `~~` cannot close before the language, and `_` would join it (#185). The parser
/// reads no such node, so the text is edited to end in punctuation.
#[test]
fn closing_sequence_before_a_language() {
    for source in ["*a*rust:`v`", "**a**rust:`v`", "~~a~~rust:`v`"] {
        let document =
            Document::<String>::parse(String::from(source), &ParseOptions::default()).unwrap();
        let text = document
            .descendants(document.root())
            .find(|&id| matches!(document.node(id).unwrap().kind, EventKind::Text(_)))
            .unwrap();
        let mut editor = document.edit(MarkdownOptions::default());
        editor
            .set_kind(text, EventKind::Text(Text::from(String::from("a."))))
            .unwrap();
        let document = commit_unchanged(editor);
        assert!(unwritable(&document), "{:?}", source);
    }
}

/// Under `html_block_blank_lines`, an HTML block of kind 6 or 7 continues over the blank line
/// before an HTML block of kind 6 or 7, so the parser never reads two such blocks in a row in a
/// container, which an edit can put there, and they have no spelling. One of kinds 1–5, which
/// starts its own block, can follow.
#[test]
fn html_block_before_an_html_block() {
    for (second, written) in [("<p>", None), ("<!-- c -->", Some("<div>\n\n<!-- c -->\n"))] {
        let document = Document::parse(
            String::from("<div>\n"),
            &options(&["html_block_blank_lines"]),
        )
        .unwrap();
        let root = document.root();
        let mut editor = document.edit(MarkdownOptions::default());
        editor
            .append_child(
                root,
                EventKind::Html {
                    value: Text::Literal(second),
                    block: true,
                },
            )
            .unwrap();
        // The commit normalizes the tree before it is written.
        let document = editor.commit();
        match written {
            None => assert!(unwritable(&document)),
            Some(written) => assert_eq!(to_markdown(&document).unwrap(), written),
        }
    }
}

/// Under `html_block_blank_lines`, a block of kinds 1–5 that continues an HTML block of kind 6
/// or 7, which an edit leaves unclosed before a block in its container, is closed as one of its
/// own is (#191), after which the block of kind 6 or 7 ends at the blank line before that block.
#[test]
fn continued_html_left_unclosed_is_closed() {
    for (value, after, written) in [
        (
            "<div>\n\n    <!--\n    a",
            EventKind::Rule,
            "<div>\n\n    <!--\n    a\n-->\n\n***\n",
        ),
        (
            "<div>\n\n    <pre>\n\n",
            EventKind::Html {
                value: Text::Literal("<p>"),
                block: true,
            },
            "",
        ),
        (
            "<div>\n\n    <PRE x>\n\n",
            EventKind::Rule,
            "<div>\n\n    <PRE x>\n\n</PRE>\n\n***\n",
        ),
    ] {
        let document =
            Document::parse(String::from(value), &options(&["html_block_blank_lines"])).unwrap();
        let root = document.root();
        let mut editor = document.edit(MarkdownOptions::default());
        editor.append_child(root, after).unwrap();
        // `normalize` meets the tree as the edit built it in a copy of it.
        assert!(!unchanged_by_normalize(&support::session::as_built(
            editor.view()
        )));
        let document = editor.commit();
        if written.is_empty() {
            // Closed, the block of kind 6 or 7 would continue over the blank line to the next.
            assert!(unwritable(&document));
            continue;
        }
        assert_eq!(to_markdown(&document).unwrap(), written);
        assert!(matches!(
            round_trip(document, &MarkdownOptions::default(), false),
            Outcome::Pass
        ));
    }
}

/// An email is read through escapes and character references (#360), so text before one written
/// bare before a language, which only the bare form allows there, cannot be kept from it when the
/// email would take its last character, or the address scheme it ends in: an edit that puts such
/// text there leaves no spelling, as on GitHub, where `x&#x5F;a@b.c` links `x_a@b.c`. An `@`
/// before one is written as a reference, and starts no email, as its domain runs into the next.
#[test]
fn text_an_email_would_take_before_a_language_is_refused() {
    let options = ParseOptions::default();
    for (source, from, to, written) in [
        ("*x a@b.c*k:`c`", "x ", "x_", None),
        ("*x a@b.c*k:`c`", "x ", "mailto:", None),
        ("*x mailto:a@b.c*k:`c`", "x ", "x", None),
        ("*x a@b.c*k:`c`", "x ", "x@", Some("*x&#x40;a@b.c*k:`c`\n")),
        ("*x a@b.c*k:`c`", "x ", "x:", Some("*x:a@b.c*k:`c`\n")),
    ] {
        let document = Document::parse(source, &options).unwrap();
        let text = document
            .descendants(document.root())
            .find(|&id| {
                matches!(&document.node(id).unwrap().kind, EventKind::Text(text)
                    if text.resolve(document.source()).ok() == Some(from))
            })
            .unwrap();
        let mut editor = document.edit(MarkdownOptions::default());
        editor.set_text(text, to).unwrap();
        let document = commit_unchanged(editor);
        match written {
            Some(expected) => {
                let markdown = to_markdown(&document).unwrap();
                assert_eq!(markdown, expected, "{to:?}");
                let reparsed = Document::parse(markdown.as_str(), &options).unwrap();
                assert_eq!(to_markdown(&reparsed).unwrap(), markdown, "{to:?}");
            }
            None => assert_eq!(
                to_markdown(&document).unwrap_err().rule_id,
                "unwritable-node",
                "{to:?}"
            ),
        }
    }
}

/// With footnotes, a link reference definition whose label reads as a footnote definition's, as
/// `[^n]`, has no spelling but as the continuation line of the link reference definition before
/// it, through the separators between them, which the writer writes nothing for there. Whether
/// one has a spelling depends on its siblings, so edits and options accept one anywhere, and the
/// writer refuses one elsewhere, which still serializes and rebuilds (#281).
#[test]
fn a_caret_definition_is_written_only_after_a_definition() {
    let definition = |label: &'static str| EventKind::Definition {
        label: Text::Literal(label),
        destination: Text::Literal("#"),
        title: None,
    };
    let unwritable = |document: &Document| {
        to_markdown(document).map_err(|error| error.rule_id) == Err("unwritable-node")
    };
    // Appended after a definition, through separators, it is written as its continuation line.
    let document = Document::parse("p\n".to_owned(), &ParseOptions::default()).unwrap();
    let root = document.root();
    let mut editor = document.edit(MarkdownOptions::default());
    let before = editor.append_child(root, definition("a")).unwrap();
    for _ in 0..2 {
        let separator = EventKind::Separator {
            value: Text::Literal("\n"),
            conditional: false,
        };
        editor.append_child(root, separator).unwrap();
    }
    let caret = editor.append_child(root, definition("^n")).unwrap();
    // The writer meets the separators, which normalizing removes, in a copy of the tree that the
    // edits built.
    assert_eq!(
        to_markdown(&support::session::as_built(editor.view())).unwrap(),
        "p\n\n[a]: #\n    [^n]: #\n"
    );
    // After a paragraph, it is refused, relabelled too.
    editor.detach(before).unwrap();
    assert!(unwritable(&support::session::as_built(editor.view())));
    editor.set_kind(caret, definition("^m")).unwrap();
    let document = support::session::as_built(editor.view());
    assert!(unwritable(&document));
    // The tree as the edits built it still rebuilds from its events.
    let mut builder = base_markdown::AstBuilder::new();
    builder
        .consume(&mut editor.view().events(), usize::MAX)
        .unwrap();
    builder.finish(editor.view().source().to_owned()).unwrap();
    #[cfg(feature = "serde")]
    {
        let json = serde_json::to_string(&document).unwrap();
        let _: Document = serde_json::from_str(&json).unwrap();
    }
    // First in a container, it is refused.
    let item = Document::parse("- [c]: /v\n".to_owned(), &ParseOptions::default()).unwrap();
    let first = item
        .descendants(item.root())
        .find(|&id| matches!(item.node(id).unwrap().kind, EventKind::Definition { .. }))
        .unwrap();
    let mut editor = item.edit(MarkdownOptions::default());
    editor.set_kind(first, definition("^b")).unwrap();
    let item = commit_unchanged(editor);
    assert!(unwritable(&item));
    // Without footnotes, it is an ordinary definition, written anywhere, and turning them on
    // makes it one that only a definition before it writes.
    for (source, written) in [
        ("x\n\n[^n]: #\n", None),
        ("[a]: /u\n[^n]: #\n", Some("[a]: /u\n    [^n]: #\n")),
    ] {
        let off = Document::parse(source.to_owned(), &options(&["!footnote"])).unwrap();
        assert!(to_markdown(&off).is_ok(), "{:?}", source);
        let mut editor = off.edit(MarkdownOptions::default());
        editor.set_parse_options(ParseOptions::default()).unwrap();
        let off = commit_unchanged(editor);
        match written {
            Some(written) => assert_eq!(to_markdown(&off).unwrap(), written),
            None => assert!(unwritable(&off)),
        }
    }
}
