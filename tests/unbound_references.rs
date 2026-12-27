// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! Bracket shapes read as references whatever the definitions, under
//! `ParseOptions::unbound_references`, which `Options::default` turns on
//! (`design/unbound-references.md`).

mod support;

use support::unchanged_by_normalize;

use base_markdown::stream::{EventKind, Tag, Target, Text};
use base_markdown::{
    to_html_with_options, to_markdown, to_markdown_with_options, CompileOptions, Document,
    LineWrapping, MarkdownOptions, Options, ParseOptions,
};
use pretty_assertions::assert_eq;
use support::round_trip::{round_trip, Outcome};

/// The HTML under the default options, checked against the parsed document's, which renders an
/// unbound reference as its text as the parser does.
fn html(source: &str) -> String {
    let options = Options::default();
    let html = to_html_with_options(source, &options);
    let document = Document::parse(source, &options.parse).unwrap();
    let mut rendered = String::new();
    document
        .render_html(&CompileOptions::default(), &mut rendered)
        .unwrap();
    assert_eq!(rendered, html, "{source:?}");
    html.trim_end().to_owned()
}

fn gfm(source: &str) -> String {
    to_html_with_options(source, &Options::gfm())
        .trim_end()
        .to_owned()
}

#[test]
fn presets_keep_it_to_the_default_options() {
    assert!(Options::default().parse.unbound_references);
    assert!(!Options::gfm().parse.unbound_references);
    assert!(!Options::commonmark().parse.unbound_references);
}

/// The four spec examples it changes, which `Options::commonmark` and `Options::gfm` keep.
#[test]
fn the_spec_examples_it_changes() {
    for (source, by_definitions, unbound) in [
        (
            "*foo [bar* baz]\n",
            "<p><em>foo [bar</em> baz]</p>",
            "<p>*foo [bar* baz]</p>",
        ),
        (
            "[foo *bar [baz][ref]*][ref]\n\n[ref]: /uri\n",
            "<p>[foo <em>bar <a href=\"/uri\">baz</a></em>]<a href=\"/uri\">ref</a></p>",
            "<p><a href=\"/uri\">foo <em>bar [baz][ref]</em></a></p>",
        ),
        (
            "[foo][bar][baz]\n\n[baz]: /url\n",
            "<p>[foo]<a href=\"/url\">bar</a></p>",
            "<p>[foo][bar]<a href=\"/url\">baz</a></p>",
        ),
        (
            "[foo][bar][baz]\n\n[baz]: /url1\n[foo]: /url2\n",
            "<p>[foo]<a href=\"/url1\">bar</a></p>",
            "<p>[foo][bar]<a href=\"/url1\">baz</a></p>",
        ),
    ] {
        assert_eq!(gfm(source), by_definitions, "{source:?}");
        assert_eq!(
            to_html_with_options(source, &Options::commonmark()).trim_end(),
            by_definitions,
            "{source:?}"
        );
        assert_eq!(html(source), unbound, "{source:?}");
    }
}

/// Links whose text holds brackets stay links: only an inline link or a footnote call keeps the
/// brackets before it from being a link.
#[test]
fn bracketed_link_text_stays_a_link() {
    for (source, expected) in [
        (
            "[[Bug #17268]](/b)\n\n[Bug #17268]: /x\n",
            "<p><a href=\"/b\">[Bug #17268]</a></p>",
        ),
        (
            "[dependabot[bot]](/u)\n",
            "<p><a href=\"/u\">dependabot[bot]</a></p>",
        ),
        (
            "[add #[inline] to it](/u)\n",
            "<p><a href=\"/u\">add #[inline] to it</a></p>",
        ),
        (
            "[[ruby-core:1][Bug #2]](/u)\n",
            "<p><a href=\"/u\">[ruby-core:1][Bug #2]</a></p>",
        ),
        // An inline link inside still keeps the brackets around it from being one.
        (
            "[a [b](/v) c](/u)\n",
            "<p>[a <a href=\"/v\">b</a> c](/u)</p>",
        ),
        // An image is no link: an image reference in link text is an image.
        (
            "[a ![b] c](/u)\n\n[b]: /i\n",
            "<p><a href=\"/u\">a <img src=\"/i\" alt=\"b\" /> c</a></p>",
        ),
    ] {
        assert_eq!(html(source), expected, "{source:?}");
    }
}

/// The real documents it changes, and how their authors can keep them.
#[test]
fn the_real_documents_it_changes() {
    for (source, by_definitions, unbound) in [
        (
            "**[** and **]** turn it\n",
            "<p><strong>[</strong> and <strong>]</strong> turn it</p>",
            "<p><strong>[** and **]</strong> turn it</p>",
        ),
        // Key names as code read the same either way.
        (
            "**`[`** and **`]`** turn it\n",
            "<p><strong><code>[</code></strong> and <strong><code>]</code></strong> turn it</p>",
            "<p><strong><code>[</code></strong> and <strong><code>]</code></strong> turn it</p>",
        ),
        (
            "email[/<(.*?)>/, 1] x* y\n",
            "<p>email[/&lt;(.<em>?)&gt;/, 1] x</em> y</p>",
            "<p>email[/&lt;(.*?)&gt;/, 1] x* y</p>",
        ),
        (
            "[<URL:a>][4](b)\n",
            "<p>[&lt;URL:a&gt;]<a href=\"b\">4</a></p>",
            "<p>[&lt;URL:a&gt;][4](b)</p>",
        ),
    ] {
        assert_eq!(gfm(source), by_definitions, "{source:?}");
        assert_eq!(html(source), unbound, "{source:?}");
    }
}

/// A reference that closes while a link opener before it is pending reads, once that opener
/// closes, as what it turns out to be: text, when a link forms around it, whose delimiters pair
/// with those around it and whose label is plain text, and otherwise a reference, whose
/// delimiters pair alone.
#[test]
fn references_that_wait_read_as_what_they_turn_out_to_be() {
    for (source, expected) in [
        // A link forms around it: its `*` pairs with the one before it.
        (
            "[x *a [b* c] d](/u)\n",
            "<p><a href=\"/u\">x <em>a [b</em> c] d</a></p>",
        ),
        // No link forms: it is a reference, and its `*` pairs with nothing outside it.
        ("[a *b [c* d] e]\n", "<p>[a *b [c* d] e]</p>"),
        // Its label after the `]`, as text, decodes escapes and references, and nothing forms
        // in it.
        (
            "[x [a][b\\*&amp;] y](/u)\n",
            "<p><a href=\"/u\">x [a][b*&amp;] y</a></p>",
        ),
        (
            "[x [b][*l*] d](/u)\n",
            "<p><a href=\"/u\">x [b][*l*] d</a></p>",
        ),
        ("[[a][](/u)](/u)\n", "<p><a href=\"/u\">[a][](/u)</a></p>"),
        // A full reference inside one that waits is text once the outer one forms.
        (
            "[p [x [a][b] y][c] q]\n\n[c]: /c\n",
            "<p>[p <a href=\"/c\">x [a][b] y</a> q]</p>",
        ),
        // An image formed around one waits with it, and pairs its text once it is settled.
        (
            "[p ![i *x [a* y] z](/i) q](/u)\n",
            "<p><a href=\"/u\">p <img src=\"/i\" alt=\"i x [a y] z\" /> q</a></p>",
        ),
        (
            "[p ![i *x [a* y] z](/i) q]\n",
            "<p>[p <img src=\"/i\" alt=\"i *x [a* y] z\" /> q]</p>",
        ),
        // An inline link deactivates the opener: the reference before it is one.
        (
            "[a [b] [c](/c) d](/u)\n\n[b]: /b\n",
            "<p>[a <a href=\"/b\">b</a> <a href=\"/c\">c</a> d](/u)</p>",
        ),
        // So does a footnote call.
        (
            "[a [b] [^n] d](/u)\n\n[b]: /b\n[^n]: note\n",
            "<p>[a <a href=\"/b\">b</a> <sup>",
        ),
        // An opener that never closes leaves it a reference.
        ("[a [b] c\n\n[b]: /b\n", "<p>[a <a href=\"/b\">b</a> c</p>"),
    ] {
        let output = html(source);
        assert!(
            output.starts_with(expected),
            "{:?}:\n{}\n{}",
            source,
            output,
            expected
        );
    }
}

/// A reference that no definition binds renders as its text, the rest of it after its text as a
/// document writes it, and holds no email literal, as link text holds none.
#[test]
fn unbound_references_render_as_their_text() {
    for (source, expected) in [
        ("[a] [b][] [c][d] ![e]\n", "<p>[a] [b][] [c][d] ![e]</p>"),
        // A collapsed reference of blank brackets is written `[]`, a full one's label as it reads.
        ("[a][ ] [b][c\nd]\n", "<p>[a][] [b][c d]</p>"),
        ("[a] *b* [c\\]d]\n", "<p>[a] <em>b</em> [c]d]</p>"),
        (
            "[a@b.cd] and x@y.zw\n",
            "<p>[a@b.cd] and <a href=\"mailto:x@y.zw\">x@y.zw</a></p>",
        ),
        (
            "| [a\\|b] | c |\n| - | - |\n",
            "<table>\n<thead>\n<tr>\n<th>[a|b]</th>",
        ),
    ] {
        let output = html(source);
        assert!(output.starts_with(expected), "{:?}:\n{}", source, output);
    }
    // A document stores one by name.
    let document = Document::parse("[a]\n", &Options::default().parse).unwrap();
    assert!(document.descendants(document.root()).any(|id| matches!(
        document.node(id).unwrap().kind,
        EventKind::Start(Tag::Link(Target::Reference(_)))
    )));
}

/// A footnote call whose label holds whitespace inside, which no footnote definition's can, is a
/// reference; any other is a call, bound or not, but where a link forms after its `]`. Its
/// identifier drops the whitespace at its label's ends, so `[^ a]` is a call whatever the
/// definitions, which `[^a]:` binds.
#[test]
fn footnote_calls_whatever_the_definitions() {
    for label in [
        "[^ a]",
        "[^a ]",
        "[^\ta\n]",
        "[^a b]",
        "[^ ]",
        "[^a][^b]",
        "[^a][^b][^c]",
        "[t][^a]",
        "[t][^ a]",
        "![t][^a]",
        "[^a][^b](/u)",
    ] {
        let mut kinds = Vec::new();
        for definitions in [
            "",
            "\n\n[^a]: n\n\n[^a b]: /u\n",
            "\n\n[^a]: n\n\n[^b]: n\n\n[^c]: n\n\n[t]: /t\n",
        ] {
            let source = format!("x {label} y{definitions}");
            let document = Document::parse(source, &Options::default().parse).unwrap();
            let paragraph = document.children(document.root()).next().unwrap();
            kinds.push(
                document
                    .children(paragraph)
                    .map(|id| core::mem::discriminant(&document.node(id).unwrap().kind))
                    .collect::<Vec<_>>(),
            );
        }
        assert_eq!(kinds[0], kinds[1], "{label:?}");
        assert_eq!(kinds[0], kinds[2], "{label:?}");
    }
    // A label that is a call's after a `]` is the call, not a full reference's label, as without
    // the option, so adjacent calls are calls, and the brackets before one are no shortcut.
    for source in [
        "Claim.[^1][^2]\n\n[^1]: One.\n\n[^2]: Two.\n",
        "x [^1][^2][^3] y\n\n[^1]: a\n\n[^2]: b\n\n[^3]: c\n",
        "x [t][^n] y\n\n[t]: /t\n\n[^n]: note\n",
        "x ![t][^n] y\n\n[t]: /t\n\n[^n]: note\n",
        "x [^1][^2](/u) y\n\n[^1]: a\n",
    ] {
        assert_eq!(html(source), gfm(source), "{source:?}");
    }
    for (source, expected) in [
        ("x[^ a] y\n", "<p>x[^ a] y</p>"),
        ("x[^a ] y\n", "<p>x[^a ] y</p>"),
        ("[^a b]\n\n[^a b]: /u\n", "<p><a href=\"/u\">^a b</a></p>"),
        ("x[^n] y\n", "<p>x[^n] y</p>"),
        ("x[^n][b] y\n", "<p>x[^n][b] y</p>"),
        ("x[^n][b] y\n\n[b]: /b\n", "<p>x<a href=\"/b\">^n</a> y</p>"),
        ("x[^n](/u) y\n", "<p>x<a href=\"/u\">^n</a> y</p>"),
    ] {
        assert_eq!(html(source), expected, "{source:?}");
    }
}

/// A fragment that `Resolution::parse_children` reads, with unbound references, reads the same
/// whatever the definitions of the tree it goes into, as it reads none of them; by definitions, a
/// definition there changes what its emphasis pairs with.
#[test]
fn fragments_read_no_definitions_outside_them() {
    for unbound in [false, true] {
        let options = ParseOptions {
            unbound_references: unbound,
            ..ParseOptions::default()
        };
        let read = |source: &str| {
            let document = Document::parse(source, &options).unwrap();
            let paragraph = document.children(document.root()).next().unwrap();
            let fragment = document
                .resolve()
                .parse_children(paragraph, "*b [c* d]")
                .unwrap();
            fragment
                .descendants(fragment.root())
                .map(|id| core::mem::discriminant(&fragment.node(id).unwrap().kind))
                .collect::<Vec<_>>()
        };
        assert_eq!(read("x\n\n[c* d]: /u\n") == read("x\n"), unbound);
    }
}

/// The writer writes an unbound reference or footnote call as it writes a bound one, so that it
/// reads back as one: with an opening bracket outside it that would make a link around it
/// escaped, a delimiter run outside it that would pair with one in it, and a `(` or `[` after a
/// shortcut, as after a bound one; text that would make one is escaped as ever. A link or
/// reference after a footnote call is a full reference whatever its label, so its text is written
/// with its brackets unescaped where that is no label.
#[test]
fn unbound_references_are_written_as_references() {
    let options = Options::default().parse;
    for (source, expected) in [
        ("[a]", "[a]"),
        ("[a][]", "[a][]"),
        ("[t][a]", "[t][a]"),
        ("![a] ![t][a]", "![a] ![t][a]"),
        ("x[^n] y", "x[^n] y"),
        ("[^a b]", "[^a b]"),
        ("\\[see [1] here](/u)", "\\[see [1] here]\\(/u)"),
        ("\\*[a*]", "\\*[a*]"),
        ("*[a*]", "\\*[a*]"),
        ("[a]\\(x)", "[a]\\(x)"),
        ("[a][][b]", "[a][][b]"),
        ("\\[a] [b]", "\\[a] [b]"),
        ("| [a] | [^n] |\n| - | - |", "| [a] | [^n] |\n| --- | --- |"),
        ("> [a]: x [b]", "> [a]: x [b]"),
        // A label that is a call's after a `]` is the call.
        ("[a][^n]\n\n[^n]: x", "\\[a][^n]\n\n[^n]: x"),
        (
            "[^m][^n]\n\n[^m]: x\n\n[^n]: y",
            "[^m][^n]\n\n[^m]: x\n\n[^n]: y",
        ),
        ("[^n][[b]](/u)\n\n[^n]: x", "[^n][[b]](/u)\n\n[^n]: x"),
        // A link after a call whose text is a call's label, as written, which its escaped `^`
        // would make a full reference's.
        ("[^n][^m](/u)\n\n[^n]: x", "[^n][^m](/u)\n\n[^n]: x"),
        ("[^n][[b]][c]\n\n[^n]: x", "[^n][[b]][c]\n\n[^n]: x"),
    ] {
        let document = Document::parse(source, &options).unwrap();
        let written = to_markdown(&document).unwrap();
        assert_eq!(written, format!("{expected}\n"), "{:?}", source);
        let reparsed = Document::parse(written.as_str(), &options).unwrap();
        assert_eq!(names(&reparsed), names(&document), "{:?}", source);
        assert_eq!(
            rendered(&reparsed).trim_end(),
            rendered(&document).trim_end(),
            "{:?}",
            source
        );
        assert_eq!(to_markdown(&reparsed).unwrap(), written, "{:?}", source);
    }
}

/// The references and footnote calls of `document`, each with its kind and label.
fn names<S: AsRef<str>>(document: &Document<S>) -> Vec<String> {
    let source = document.source();
    document
        .descendants(document.root())
        .filter_map(|id| match &document.node(id).unwrap().kind {
            EventKind::Start(Tag::Link(Target::Reference(reference)))
            | EventKind::Start(Tag::Image(Target::Reference(reference))) => Some(format!(
                "{:?} {}",
                reference.kind,
                reference.label.resolve(source).unwrap()
            )),
            EventKind::FootnoteReference { identifier, .. } => {
                Some(format!("^{}", identifier.resolve(source).unwrap()))
            }
            _ => None,
        })
        .collect()
}

fn rendered<S: AsRef<str>>(document: &Document<S>) -> String {
    let mut output = String::new();
    document
        .render_html(&CompileOptions::default(), &mut output)
        .unwrap();
    output
}

/// Footnote calls that an edit puts next to each other are written so, and read back as calls,
/// which a full reference to a label that is a call's would not: with unbound references, such a
/// reference has no spelling.
#[test]
fn calls_next_to_each_other_and_labels_that_are_calls() {
    let options = Options::default().parse;
    let document = Document::parse("x [^n] y [^m] z\n\n[^n]: n\n\n[^m]: m\n", &options).unwrap();
    let paragraph = document.children(document.root()).next().unwrap();
    let between = document.children(paragraph).nth(2).unwrap();
    let mut editor = document.edit(MarkdownOptions::default());
    editor.detach(between).unwrap();
    let document = support::session::normalize_and_commit(editor);
    let written = to_markdown(&document).unwrap();
    assert_eq!(written, "x [^n][^m] z\n\n[^n]: n\n\n[^m]: m\n");
    let reparsed = support::normalized(Document::parse(written.as_str(), &options).unwrap());
    assert_eq!(names(&reparsed), names(&document));
    assert_eq!(names(&reparsed), ["^N", "^M"]);
    // A full reference whose label an edit made a call's.
    let document = Document::parse("[t][a]\n\n[a]: /a\n", &options).unwrap();
    let link = document
        .descendants(document.root())
        .find(|&id| {
            matches!(
                document.node(id).unwrap().kind,
                EventKind::Start(Tag::Link(_))
            )
        })
        .unwrap();
    let call = EventKind::Start(Tag::Link(Target::Reference(Box::new(
        base_markdown::stream::Reference {
            kind: base_markdown::ReferenceKind::Full,
            label: base_markdown::stream::Text::Literal("^n"),
        },
    ))));
    // The parsed tree's events with the link given the label, as the edit gives it, which the
    // tree's own events cannot carry once it has it, as they give a reference with no spelling
    // as its text.
    let parsed = document.clone();
    let events: Vec<_> = parsed
        .events()
        .map(|event| {
            let mut event = event.unwrap();
            if matches!(event.kind, EventKind::Start(Tag::Link(_))) {
                event.kind = call.clone();
            }
            Ok(event)
        })
        .collect();
    let mut editor = document.edit(MarkdownOptions::default());
    editor.set_kind(link, call).unwrap();
    let document = editor.commit();
    assert_eq!(
        to_markdown(&document).unwrap_err().rule_id,
        "unwritable-node"
    );
    // By definitions, it is written full.
    let definitions = ParseOptions {
        unbound_references: false,
        ..ParseOptions::default()
    };
    let mut editor = document.clone().edit(MarkdownOptions::default());
    editor.set_parse_options(definitions.clone()).unwrap();
    assert!(matches!(
        editor.view().node(link).unwrap().kind,
        EventKind::Start(Tag::Link(_))
    ));
    // The commit normalizes, which makes the reference, which binds nothing by definitions,
    // text; so the writer meets the tree that the edits leave built from events instead.
    assert_eq!(
        to_markdown(&editor.commit()).unwrap(),
        "\\[t]\\[^n]\n\n[a]: /a\n"
    );
    let mut builder = base_markdown::AstBuilder::with_options(definitions);
    builder
        .consume(&mut events.into_iter(), usize::MAX)
        .unwrap();
    let document = builder.finish(parsed.source()).unwrap();
    assert_eq!(to_markdown(&document).unwrap(), "[t][^n]\n\n[a]: /a\n");
}

/// Normalizing keeps an unbound reference or footnote call, and normalizing again keeps it, and
/// the writer writes it so that it reads back as one: with an opening bracket outside it that
/// would make a link around it escaped, a delimiter run outside it that would pair with one in
/// it, and a `(` or `[` after a shortcut, as after a bound one; text that would make one is
/// escaped as ever.
#[test]
fn unbound_references_are_normalized_and_written_as_references() {
    for (source, expected) in [
        ("[a]", "[a]"),
        ("[a][]", "[a][]"),
        ("[t][a]", "[t][a]"),
        ("![a] ![t][a]", "![a] ![t][a]"),
        ("x[^n] y", "x[^n] y"),
        ("[^a b]", "[^a b]"),
        ("\\[see [1] here](/u)", "\\[see [1] here]\\(/u)"),
        ("\\*[a*]", "\\*[a*]"),
        ("*[a*]", "\\*[a*]"),
        ("[a]\\(x)", "[a]\\(x)"),
        ("[a][][b]", "[a][][b]"),
        ("\\[a] [b]", "\\[a] [b]"),
        ("| [a] | [^n] |\n| - | - |", "| [a] | [^n] |\n| --- | --- |"),
        ("> [a]: x [b]", "> [a]: x [b]"),
    ] {
        let document = Document::parse(source, &Options::default().parse).unwrap();
        assert!(unchanged_by_normalize(&document), "{:?}", source);
        let normalized = support::normalized(document.clone());
        assert_eq!(
            format!("{:?}", normalized.events().collect::<Vec<_>>()),
            format!("{:?}", document.events().collect::<Vec<_>>()),
            "{:?}",
            source
        );
        assert_eq!(
            to_markdown(&document).unwrap(),
            format!("{expected}\n"),
            "{:?}",
            source
        );
        assert!(
            matches!(
                round_trip(document, &MarkdownOptions::default(), false),
                Outcome::Pass
            ),
            "{:?}",
            source
        );
    }
}

/// What reads back as text with unbound references becomes text when normalized, as by definitions:
/// a reference whose label is too long to make one, and a footnote call whose label an edit gave
/// whitespace.
#[test]
fn unbound_names_that_read_back_as_text_become_text() {
    let long = format!("[a{}b] x", "\t".repeat(1000));
    let document =
        Document::parse(format!("{long}\n\n[a b]: /u\n"), &Options::default().parse).unwrap();
    let definition = document.children(document.root()).last().unwrap();
    let mut editor = document.edit(MarkdownOptions::default());
    editor.detach(definition).unwrap();
    let (document, unchanged) = support::session::normalize_and_compare(editor);
    assert!(!unchanged);
    assert_eq!(to_markdown(&document).unwrap(), format!("\\{long}\n"));
    let document = Document::parse("x[^n] y\n", &Options::default().parse).unwrap();
    let call = document
        .descendants(document.root())
        .find(|&id| {
            matches!(
                document.node(id).unwrap().kind,
                EventKind::FootnoteReference { .. }
            )
        })
        .unwrap();
    let mut editor = document.edit(MarkdownOptions::default());
    editor
        .set_kind(
            call,
            EventKind::FootnoteReference {
                identifier: Text::Literal("N M"),
                label: Some(Text::Literal("n m")),
            },
        )
        .unwrap();
    let (document, unchanged) = support::session::normalize_and_compare(editor);
    assert!(!unchanged);
    assert_eq!(to_markdown(&document).unwrap(), "x\\[^n m] y\n");
}

/// A shortcut directly before a link or footnote call is written collapsed, so that the two read
/// back apart, which an unbound one would read back as, rendering other text, so normalizing
/// makes it text, which renders the same, there or where what it removes puts one. A link or
/// reference after a footnote call is a full reference whatever its label, so its text is written
/// with its brackets unescaped where that is no label.
#[test]
fn shortcuts_before_links_and_links_after_calls() {
    let options = Options::default().parse;
    for (source, expected) in [
        ("[a][[b]](/u)", "\\[a][\\[b\\]](/u)"),
        // A label that is a call's after a `]` is the call.
        ("[a][^n]\n\n[^n]: x", "\\[a][^n]\n\n[^n]: x"),
        ("[^n][[b]](/u)\n\n[^n]: x", "[^n][[b]](/u)\n\n[^n]: x"),
        ("[^n][[b]][c]\n\n[^n]: x", "[^n][[b]][c]\n\n[^n]: x"),
    ] {
        let document = Document::parse(source, &options).unwrap();
        let before = rendered(&document);
        let document = support::normalized(document);
        assert_eq!(rendered(&document), before, "{:?}", source);
        assert_eq!(
            to_markdown(&document).unwrap(),
            format!("{expected}\n"),
            "{:?}",
            source
        );
        assert!(
            matches!(
                round_trip(document, &MarkdownOptions::default(), false),
                Outcome::Pass
            ),
            "{:?}",
            source
        );
    }
    // Text that an edit empties, which normalizing removes, leaves a shortcut before a link or a
    // call.
    for (source, expected) in [
        ("[a]x[b](/u)\n", "\\[a][b](/u)\n"),
        ("[a]x[^n]\n\n[^n]: y\n", "\\[a][^n]\n\n[^n]: y\n"),
    ] {
        let document = Document::parse(source, &options).unwrap();
        let text = document
            .descendants(document.root())
            .find(|&id| {
                matches!(&document.node(id).unwrap().kind,
                    EventKind::Text(value) if value.resolve(document.source()).unwrap() == "x")
            })
            .unwrap();
        let mut editor = document.edit(MarkdownOptions::default());
        editor.set_text(text, "").unwrap();
        let (document, unchanged) = support::session::normalize_and_compare(editor);
        assert!(!unchanged);
        assert!(unchanged_by_normalize(&document));
        assert_eq!(to_markdown(&document).unwrap(), expected);
    }
}

/// A shortcut whose text is `x` or `X`, which an edit leaves first in the paragraph that starts an
/// item, before whitespace or the paragraph's end, would read back as the item's checkbox, and is
/// written collapsed there (#508), which an unbound one reads back as, rendering other text. So
/// normalizing makes it text, which renders as it does, there or where what it removes puts one:
/// emptied text or code before it, or an emptied first paragraph, and a hard break after it at
/// the paragraph's end (#627). Elsewhere it stays a shortcut.
#[test]
fn shortcuts_that_would_read_as_checkboxes() {
    let options = Options::default().parse;
    for (source, emptied, expected) in [
        ("- a[x] b\n", &["a"][..], "- \\[x] b\n"),
        ("- a [X] b\n", &["a "][..], "- \\[X] b\n"),
        ("- a[x]\tb\n", &["a"][..], "- \\[x]\tb\n"),
        // A line tabulation and a form feed, which the parser takes as whitespace there too.
        ("- a[x]\u{b}b\n", &["a"][..], "- \\[x]\u{b}b\n"),
        ("- a[x]\u{c}b\n", &["a"][..], "- \\[x]\u{c}b\n"),
        ("- a[x]\n  b\n", &["a"][..], "- \\[x]\n  b\n"),
        ("- a[x]\n", &["a"][..], "- \\[x]\n"),
        ("1. a[x] b\n", &["a"][..], "1. \\[x] b\n"),
        ("- `a`[x] b\n", &["a"][..], "- \\[x] b\n"),
        ("- *a*[x] b\n", &["a"][..], "- \\[x] b\n"),
        ("- c\n\n  a[x] b\n", &["c", "a"][..], "- \\[x] b\n"),
        ("- a[x]\\\n  b\n", &["a", "b"][..], "- \\[x]\n"),
        // Elsewhere it reads back as itself.
        ("- a[x]b\n", &["a"][..], "- [x]b\n"),
        ("- a[y] b\n", &["a"][..], "- [y] b\n"),
        ("- a[ x ] b\n", &["a"][..], "- [ x ] b\n"),
        ("- a[x]\\\n  b\n", &["a"][..], "- [x]\\\n  b\n"),
        ("- [ ] a[x] b\n", &["a"][..], "- [ ] [x] b\n"),
        (
            "- c\n\n  d\n\n  a[x] b\n",
            &["c", "a"][..],
            "- d\n\n  [x] b\n",
        ),
        ("> a[x] b\n", &["a"][..], "> [x] b\n"),
        ("- a![x] b\n", &["a"][..], "- ![x] b\n"),
        ("- a[x]<b> c\n", &["a"][..], "- [x]<b> c\n"),
    ] {
        let document = Document::parse(source, &options).unwrap();
        let emptied_nodes: Vec<_> = document
            .descendants(document.root())
            .filter(|&id| match &document.node(id).unwrap().kind {
                EventKind::Text(value) | EventKind::Code { value, .. } => {
                    emptied.contains(&value.resolve(document.source()).unwrap())
                }
                _ => false,
            })
            .collect();
        let mut editor = document.edit(MarkdownOptions::default());
        for id in emptied_nodes {
            let kind = match editor.view().node(id).unwrap().kind.clone() {
                EventKind::Code { language, .. } => EventKind::Code {
                    value: Text::Literal(""),
                    language,
                },
                _ => EventKind::Text(Text::Literal("")),
            };
            editor.set_kind(id, kind).unwrap();
        }
        let document = support::session::normalize_and_commit(editor);
        assert!(unchanged_by_normalize(&document), "{:?}", source);
        let written = to_markdown(&document).unwrap();
        assert_eq!(written, expected, "{:?}", source);
        assert_eq!(
            rendered(&Document::parse(written.as_str(), &options).unwrap()),
            rendered(&document),
            "{:?}",
            source
        );
        assert!(
            matches!(
                round_trip(document, &MarkdownOptions::default(), false),
                Outcome::Pass
            ),
            "{:?}",
            source
        );
    }
    // Before text that an edit starts with a line ending, which unwrapping writes as a space, and
    // which is otherwise written as an entity.
    let document = Document::parse("- a[x] b\n", &options).unwrap();
    let ids: Vec<_> = document.descendants(document.root()).collect();
    let mut editor = document.edit(MarkdownOptions::default());
    for id in ids {
        let view = editor.view();
        if let EventKind::Text(value) = &view.node(id).unwrap().kind {
            let value = match value.resolve(view.source()).unwrap() {
                "a" => "",
                " b" => "\nb",
                _ => continue,
            };
            editor
                .set_kind(id, EventKind::Text(Text::Literal(value)))
                .unwrap();
        }
    }
    let document = support::session::normalize_and_commit(editor);
    assert!(unchanged_by_normalize(&document));
    for (line_wrapping, expected) in [
        (LineWrapping::Preserve, "- \\[x]&#xA;b\n"),
        (LineWrapping::Unwrap, "- \\[x] b\n"),
    ] {
        let markdown = MarkdownOptions {
            line_wrapping,
            ..MarkdownOptions::default()
        };
        let written = to_markdown_with_options(&document, &markdown).unwrap();
        assert_eq!(written, expected, "{:?}", line_wrapping);
        assert!(
            matches!(
                round_trip(document.clone(), &markdown, false),
                Outcome::Pass
            ),
            "{:?}",
            line_wrapping
        );
    }
    // A shortcut whose text is no single character, as code, stays however its label reads.
    let document = Document::parse("- a[`x`] b\n", &options).unwrap();
    let ids: Vec<_> = document.descendants(document.root()).collect();
    let mut editor = document.edit(MarkdownOptions::default());
    for id in ids {
        let view = editor.view();
        match view.node(id).unwrap().kind.clone() {
            EventKind::Text(value) if value.resolve(view.source()).unwrap() == "a" => {
                editor
                    .set_kind(id, EventKind::Text(Text::Literal("")))
                    .unwrap();
            }
            EventKind::Start(Tag::Link(Target::Reference(reference))) => {
                let kind = EventKind::Start(Tag::Link(Target::Reference(Box::new(
                    base_markdown::stream::Reference {
                        label: Text::Literal("x"),
                        ..*reference
                    },
                ))));
                editor.set_kind(id, kind).unwrap();
            }
            _ => {}
        }
    }
    let document = support::session::normalize_and_commit(editor);
    assert!(document.descendants(document.root()).any(|id| matches!(
        document.node(id).unwrap().kind,
        EventKind::Start(Tag::Link(_))
    )));
}
