// Released under the MIT License.
// Copyright, 2026-2027, by Samuel Williams.

// Attention on a range of a block's visible text (`design/semantic-api.md`). Over the blocks of
// corpus documents, parsed and normalized, and every range of a small block or random ranges of a
// larger one, an operation either refuses, changing nothing, or changes the block so that it
// writes, its visible text stays, the attention of its kind gains the range but for whitespace and
// syntax, and no other attention or block changes, by an oracle over the block's events; and a
// normalized document stays normalized, but for the spacing of its lists, and reads back as itself.

#[path = "helpers/editor_attention.rs"]
mod helpers;
mod support;
use helpers::{
    blocks, built_calls_in_links, paragraph_of, snapshot, text, visible, Kind, ATTENTION,
};

use base_markdown::stream::{EventKind, Tag, Text};
use base_markdown::{
    Document, Editor, LineWrapping, LinkForm, MarkdownOptions, NodeId, NodeRef, NodeSyntax,
    ParseOptions, Refusal,
};
use support::corpus::Random;
use support::normalized;
use support::round_trip::{round_trip, Outcome};
use support::session::{commit_spaced, edit, Read, Tree};

// Emphasize `ranges` of the first paragraph of `source`, parsed under `options` and normalized
// where `normalize` holds, in one session, and write the document, or give the kind of the first
// refusal and whether it names a node.
fn emphasized(
    source: &str,
    options: &ParseOptions,
    normalize: bool,
    ranges: &[std::ops::Range<usize>],
) -> Result<String, (&'static str, bool)> {
    let mut document = Document::parse(source.to_owned(), options).unwrap();
    if normalize {
        document = normalized(document);
    }
    document = edit(document, |mut editor| {
        let block = blocks(&editor)[0];
        for range in ranges {
            editor
                .emphasize(block, range.clone())
                .map_err(|refusal| (refusal.message.rule_id, refusal.node.is_some()))?;
        }
        Ok(editor.commit())
    })?;
    Ok(base_markdown::to_markdown(&document).unwrap())
}

// A source, the options it is parsed under, whether it is normalized, a range of its first
// paragraph, and what emphasizing it gives.
type Case<'a> = (
    &'a str,
    &'a ParseOptions,
    bool,
    std::ops::Range<usize>,
    Result<&'a str, (&'a str, bool)>,
);

/// Each rule of the coordinates: a break counts as one character, a task item's checkbox is
/// not visible text, a reference that nothing binds shows its brackets and a full one its label,
/// with no end inside it, where it is a node, and they are text where normalizing made it text;
/// a bound image, an image reference, inline HTML and a bound footnote call count as one, and an
/// unbound call as its text, with no end inside it, nor inside inline code or an autolink; and an
/// end inside a grapheme cluster is accepted.
#[test]
fn ranges_count_the_characters_of_the_visible_text() {
    let gfm = ParseOptions::gfm();
    // With unbound references, a reference that nothing binds stays a node.
    let unbound = ParseOptions::default();
    let languages = ParseOptions {
        inline_code_info: true,
        ..ParseOptions::gfm()
    };
    let cases: &[Case<'_>] = &[
        ("a\nb\n", &gfm, true, 2..3, Ok("a\n*b*\n")),
        ("a\\\nb\n", &gfm, true, 2..3, Ok("a\\\n*b*\n")),
        ("- [ ] ab\n", &gfm, true, 0..1, Ok("- [ ] *a*b\n")),
        (
            "see [a][bc] x\n",
            &unbound,
            false,
            4..12,
            Ok("see [*a*][bc] x\n"),
        ),
        (
            "see [a][bc] x\n",
            &unbound,
            false,
            4..9,
            Err(("end-inside", true)),
        ),
        ("see [1]\n", &gfm, true, 0..6, Ok("*see \\[1*]\n")),
        // A shortcut or collapsed reference that nothing binds is held whole or not at all.
        (
            "Use the [x] flag.\n",
            &unbound,
            true,
            0..17,
            Ok("*Use the [x] flag.*\n"),
        ),
        (
            "Use the [x] flag.\n",
            &unbound,
            true,
            8..11,
            Ok("Use the *[x]* flag.\n"),
        ),
        (
            "Use the [x] flag.\n",
            &unbound,
            true,
            9..10,
            Err(("end-inside", true)),
        ),
        ("a [x][] b\n", &unbound, true, 2..7, Ok("a *[x][]* b\n")),
        (
            "a [x][] b\n",
            &unbound,
            true,
            0..4,
            Err(("end-inside", true)),
        ),
        (
            "![a] x\n\n[a]: /u\n",
            &gfm,
            true,
            0..1,
            Ok("*![a]* x\n\n[a]: /u\n"),
        ),
        ("![b][c] x\n", &unbound, false, 2..3, Ok("![*b*][c] x\n")),
        (
            "a ![i](u) <b> c\n",
            &gfm,
            true,
            2..5,
            Ok("a *![i](u) <b>* c\n"),
        ),
        (
            "a ![i](u) <b> c\n",
            &gfm,
            true,
            4..5,
            Ok("a ![i](u) *<b>* c\n"),
        ),
        (
            "a [^n] b\n\n[^n]: x\n",
            &gfm,
            true,
            0..3,
            Ok("*a [^n]* b\n\n[^n]: x\n"),
        ),
        ("a [^n] b\n", &unbound, false, 2..6, Ok("a *[^n]* b\n")),
        (
            "a [^n] b\n",
            &unbound,
            false,
            2..4,
            Err(("end-inside", true)),
        ),
        ("a `cd` e\n", &gfm, true, 2..3, Err(("end-inside", true))),
        (
            "a <http://x.y> e\n",
            &gfm,
            true,
            3..5,
            Err(("end-inside", true)),
        ),
        ("e\u{301}x\n", &gfm, true, 0..1, Ok("*e*\u{301}x\n")),
        ("a b \n", &gfm, true, 1..2, Err(("nothing-visible", false))),
        ("ab\n", &gfm, true, 1..1, Err(("empty-range", false))),
        ("ab\n", &gfm, true, 1..3, Err(("outside-range", false))),
        (
            "a c:`b` d\n",
            &languages,
            true,
            2..3,
            Err(("code-language", true)),
        ),
    ];
    for (source, options, normalize, range, expected) in cases {
        let expected = expected.map(str::to_owned);
        let ranges = std::slice::from_ref(range);
        assert_eq!(
            emphasized(source, options, *normalize, ranges),
            expected,
            "{:?} {:?}",
            source,
            range
        );
    }
    // A footnote call inside a link renders as its text, bound or not: in `a b [^n] c d` and a
    // bound call, the call in the link is the characters 4 to 8, and the one after it one.
    built_calls_in_links(|mut editor| {
        let block = *blocks(&editor.view()).last().unwrap();
        let rule =
            |result: Result<(), Refusal>| result.err().map(|refusal| refusal.message.rule_id);
        assert_eq!(rule(editor.emphasize(block, 2..5)), Some("end-inside"));
        assert_eq!(rule(editor.emphasize(block, 13..15)), Some("outside-range"));
        assert_eq!(visible(&editor.resolution(), block).len(), 14);
    });
}

/// Emphasis merges rather than nests: a range emphasized twice is emphasized once, a range that
/// overlaps emphasis gives one span, and one between two spans joins them.
#[test]
fn emphasis_merges() {
    let gfm = ParseOptions::gfm();
    let cases: &[(&str, &[std::ops::Range<usize>], &str)] = &[
        ("abc def\n", &[0..3, 0..3], "*abc* def\n"),
        ("abcdef\n", &[0..3, 2..6], "*abcdef*\n"),
        ("*a*b*c*\n", &[1..2, 1..2], "*abc*\n"),
        ("x **a b** y\n", &[0..5, 0..5], "*x __a b__* y\n"),
    ];
    for (source, ranges, expected) in cases {
        assert_eq!(
            emphasized(source, &gfm, true, ranges).as_deref(),
            Ok(*expected),
            "{:?} {:?}",
            source,
            ranges
        );
    }
}

/// An operation refuses a block that holds no phrasing, the root, a list or an ID that the
/// document does not have, naming the node where there is one; and an autolink, whatever it
/// holds and wherever its syntax comes from, has no end inside it. The `EditFailure` that `?` makes
/// of a refusal, or of a failed edit's error, says what they say.
#[test]
fn refusals_name_what_is_in_the_way() {
    let gfm = ParseOptions::gfm();
    let document = Document::parse(String::from("- a\n\nb <http://x.y> c\n"), &gfm).unwrap();
    let refusal = edit(document, |mut editor| {
        let root = editor.root_id();
        let list = editor.children(root).next().unwrap();
        let paragraph = *blocks(&editor).last().unwrap();
        // An ID that the document no longer has: empty emphasis, which normalizing frees.
        let freed = editor
            .append_child(paragraph, EventKind::Start(Tag::Emphasis))
            .unwrap();
        editor.normalize();
        let link = editor
            .children(paragraph)
            .find(|&id| {
                matches!(
                    editor.node(id).unwrap().kind(),
                    EventKind::Start(Tag::Link(_))
                )
            })
            .unwrap();
        // An autolink with syntax of its own, and attention in its text.
        let syntax = base_markdown::NodeSyntax::Link {
            form: base_markdown::LinkForm::Angle,
        };
        editor.set_syntax(link, Some(syntax)).unwrap();
        let emphasis = editor
            .append_child(link, EventKind::Start(Tag::Emphasis))
            .unwrap();
        editor
            .append_child(emphasis, EventKind::Text(Text::Literal("z")))
            .unwrap();
        fn refused<'id>(result: Result<(), Refusal<'id>>) -> (&'static str, Option<NodeId<'id>>) {
            let refusal = result.unwrap_err();
            (refusal.message.rule_id, refusal.node)
        }
        assert_eq!(
            refused(editor.emphasize(root, 0..1)),
            ("no-phrasing", Some(root))
        );
        let empty = editor.emphasize(paragraph, 1..1).unwrap_err();
        assert_eq!(empty.to_string(), "the range is empty (editor:empty-range)");
        let failure = base_markdown::EditFailure::from(empty);
        assert_eq!(
            failure.to_string(),
            "the range is empty (editor:empty-range)"
        );
        let error = editor.set_text(root, "x").unwrap_err();
        let message = error.to_string();
        assert_eq!(base_markdown::EditFailure::from(error).to_string(), message);
        assert_eq!(
            refused(editor.strong(list, 0..1)),
            ("no-phrasing", Some(list))
        );
        assert_eq!(refused(editor.strike(freed, 0..1)), ("no-phrasing", None));
        // `b http://x.yz c`: the autolink is the characters 2 to 13.
        assert_eq!(
            refused(editor.emphasize(paragraph, 0..5)),
            ("end-inside", Some(link))
        );
        editor.emphasize(paragraph, 0..13).err().map(|r| r.message)
    });
    assert!(refusal.is_none_or(|message| message.rule_id == "unwritable-node"));
    // Attention inside a shortcut that nothing binds, which the operation finds in the copy it
    // plans on: the refusal names the block's own emphasis, which is live.
    let document = Document::parse(String::from("[docs *em* more]\n"), &ParseOptions::default());
    edit(document.unwrap(), |mut editor| {
        let paragraph = *blocks(&editor).last().unwrap();
        let emphasis = editor.descendants(paragraph).find(|&id| {
            matches!(
                editor.node(id).unwrap().kind(),
                EventKind::Start(Tag::Emphasis)
            )
        });
        let emphasis = emphasis.unwrap();
        let refusal = editor.unemphasize(paragraph, 0..14).unwrap_err();
        assert_eq!(
            (refusal.message.rule_id, refusal.node),
            ("in-label", Some(emphasis))
        );
    });
}

/// An operation on a block that is not normalized normalizes its phrasing, which changes its form,
/// not the attention of a character outside the range: adjacent attention of a kind merges, and
/// attention nested in attention of its kind is unwrapped; a shortcut that nothing binds directly
/// before a link anywhere in the block becomes text; and what no Markdown reads back as is
/// removed, empty emphasis and a hard break that ends the paragraph, which the writer could only
/// write as best it could before.
#[test]
fn an_operation_normalizes_a_block_that_is_not_normalized() {
    let gfm = ParseOptions::gfm();
    let cases: [(&str, Option<EventKind<'static>>, usize, &str); 4] = [
        ("*a*_b_ x\n", None, 3, "*ab* *x*\n"),
        ("*a *b* c* x\n", None, 6, "*a b c* *x*\n"),
        ("a b\n", Some(EventKind::HardBreak), 2, "a *b*\n"),
        ("a b\n", Some(EventKind::Start(Tag::Emphasis)), 2, "a *b*\n"),
    ];
    for (source, appended, at, expected) in cases {
        let document = Document::parse(String::from(source), &gfm).unwrap();
        let document = edit(document, |mut editor| {
            let block = blocks(&editor)[0];
            if let Some(kind) = appended.clone() {
                editor.append_child(block, kind).unwrap();
            }
            editor.emphasize(block, at..at + 1).unwrap();
            editor.commit()
        });
        assert_eq!(
            base_markdown::to_markdown(&document).unwrap(),
            expected,
            "{:?} {:?}",
            source,
            appended
        );
    }
    // A shortcut that nothing binds directly before a link, which an edit leaves, anywhere in
    // the block: `[x]` then `[l](/u)`, once the space between them is detached.
    let unbound = ParseOptions::default();
    let document = Document::parse(String::from("[x] [l](/u) *a*\n"), &unbound).unwrap();
    let document = edit(document, |mut editor| {
        let block = blocks(&editor)[0];
        let space = editor.children(block).nth(1).unwrap();
        editor.detach(space).unwrap();
        editor.unemphasize(block, 5..6).unwrap();
        editor.commit()
    });
    assert_eq!(
        base_markdown::to_markdown(&document).unwrap(),
        "\\[x][l](/u) a\n"
    );
}

/// Taking attention out can change how a block's first line starts, which the operation checks
/// in the block's place: for each construct a line can start with, emphasized, in each place a
/// block can be, unemphasizing it succeeds exactly where the tree with the emphasis unwrapped by
/// hand, written whole, reads back, and gives that tree, once normalizing has settled the spacing
/// of its lists. Text that would start a block is escaped; inline HTML that would start an HTML
/// block has a spelling only after a definition, which it continues, or a task item's checkbox,
/// and elsewhere the commit gives the block a leading space (`FirstLineReadsAsBlock`), so no
/// operation here is refused, decided by the maintainer on 2026-12-30.
#[test]
fn taking_attention_out_checks_the_block_in_its_place() {
    let constructs = [
        "<div>",
        "<!-- c -->",
        "<pre>",
        "<?x?>",
        "<!X y>",
        "<![CDATA[x]]>",
        "<a href=\"x\">",
        "1. a",
        "- a",
        "+ a",
        "---",
        "# a",
        "===",
        "[a]: /u",
        "```",
        "~~~",
        "> a",
        "\"t\"",
        "(t)",
        "| a |",
        "    a",
    ];
    let places = [
        ("", ""),
        ("p\n\n", ""),
        ("[d]: /u\n", ""),
        ("[d]: /u \"x\"\n", ""),
        ("- ", ""),
        ("- [d]: /u\n  ", ""),
        ("- [d]: /u\n\n  ", ""),
        ("- [d]: /u\n\n  ", "\n\n- z"),
        ("- [ ] ", ""),
        ("> ", ""),
        ("> [d]: /u\n> ", ""),
        ("a\n", ""),
        ("", "\n==="),
        ("[d]: /u\n", "\n==="),
        // A heading with a line ending in text, which a setext heading writes as it is.
        ("[d]: /u\n", "\nc\n==="),
        ("| h |\n| - |\n| ", " |"),
    ];
    let html = |document: &Document<String>| {
        let mut html = String::new();
        document
            .render_html(&base_markdown::CompileOptions::default(), &mut html)
            .unwrap();
        html
    };
    // The first emphasis of `tree`, if any, and the block that holds it.
    fn emphasis_in<'id>(tree: &dyn Read<'id, Text = String>) -> Option<(NodeId<'id>, NodeId<'id>)> {
        let emphasis = tree.descendants(tree.root_id()).find(|&id| {
            matches!(
                tree.node(id).unwrap().kind(),
                EventKind::Start(Tag::Emphasis)
            )
        })?;
        Some((
            emphasis,
            tree.node(emphasis).unwrap().parent().unwrap().id(),
        ))
    }
    let (mut refused, mut spaced) = (0, 0);
    for options in [ParseOptions::default(), ParseOptions::gfm()] {
        // With text after the construct, and without, where a complete tag alone on its line
        // starts an HTML block of kind 7.
        let cases = places.iter().flat_map(|&(before, after)| {
            constructs.iter().flat_map(move |&construct| {
                [" b", ""].map(|tail| format!("{}*{}*{}{}\n", before, construct, tail, after))
            })
        });
        for source in cases {
            {
                let document = normalized(Document::parse(source.clone(), &options).unwrap());
                // By hand: the emphasis unwrapped, normalized, written whole and read back.
                let expected = edit(document.clone(), |mut expected| {
                    let (emphasis, block) = emphasis_in(&expected)?;
                    for child in expected.view().children(emphasis).collect::<Vec<_>>() {
                        expected.attach(block, child, Some(emphasis)).unwrap();
                    }
                    expected.detach(emphasis).unwrap();
                    Some(expected.commit())
                });
                let Some(expected) = expected else {
                    continue;
                };
                let reads_back =
                    base_markdown::to_markdown(&expected)
                        .ok()
                        .is_some_and(|written| {
                            html(&Document::parse(written, &options).unwrap()) == html(&expected)
                        });
                let (mut document, result, snapshot_before) = edit(document, |mut editor| {
                    let (_, block) = emphasis_in(&editor).unwrap();
                    let length = visible(&editor.resolution(), block).len();
                    let snapshot_before = snapshot(&editor);
                    // The refusal's message, as its node is the session's.
                    let result = editor.unemphasize(block, 0..length).map_err(|r| r.message);
                    let (document, space) = commit_spaced(editor);
                    spaced += usize::from(space);
                    (document, result, snapshot_before)
                });
                let context = format!("{:?} {:?}", source, options.unbound_references);
                match result {
                    Ok(()) => {
                        assert!(reads_back, "{} taken out, but it has no spelling", context);
                        let edited = base_markdown::to_markdown(&document).unwrap();
                        document = normalized(document);
                        assert_eq!(html(&document), html(&expected), "{}", context);
                        let written = base_markdown::to_markdown(&document).unwrap();
                        assert_eq!(written, edited, "{} written before normalizing", context);
                        let back = Document::parse(written, &options).unwrap();
                        assert_eq!(html(&back), html(&document), "{} reads back", context);
                    }
                    Err(refusal) => {
                        assert_eq!(snapshot(&document), snapshot_before, "{}", context);
                        assert!(!reads_back, "{} refused {}", context, refusal);
                        refused += 1;
                    }
                }
            }
        }
    }
    assert_eq!(refused, 0);
    assert!(spaced > 0);
}

// The lists and items of `document`, as they record their spacing.
fn spacing(document: &impl Tree) -> Vec<EventKind<'static>> {
    document
        .root_node()
        .descendants()
        .map(|node| node.kind().clone())
        .filter(|kind| matches!(kind, EventKind::Start(Tag::List { .. } | Tag::Item { .. })))
        .collect()
}

// The blocks of a committed document that hold phrasing, in document order, as `blocks` gives a
// session's.
fn committed_blocks(document: &Document<String>) -> Vec<NodeRef<'_>> {
    document
        .root()
        .descendants()
        .filter(|node| {
            matches!(
                node.kind(),
                EventKind::Start(Tag::Paragraph | Tag::Heading(_) | Tag::TableCell)
            )
        })
        .collect()
}

/// An operation is never refused for the spacing of a list, and never changes it: taking the
/// emphasis off a block so that it continues the definition before it takes the blank line between
/// them, and only the commit records whether that leaves the item spread and its list loose, as
/// the committed document writes (#575, #600, #601).
#[test]
fn an_operation_leaves_the_spacing_of_lists_to_the_commit() {
    let unwrap = MarkdownOptions {
        line_wrapping: LineWrapping::Unwrap,
        ..MarkdownOptions::default()
    };
    for (source, options, written, settled) in [
        // The only blank line.
        (
            "- [a]: /u\n\n  *<div>* x\n",
            MarkdownOptions::default(),
            "- [a]: /u\n      <div> x\n",
            &[(true, false)][..],
        ),
        // Others show the item spread, or the list loose (#575).
        (
            "- [a]: /u\n\n  *<div>* x\n\n  more\n",
            MarkdownOptions::default(),
            "- [a]: /u\n      <div> x\n\n  more\n",
            &[(false, true)],
        ),
        (
            "- x\n\n  more\n\n  [a]: /u\n\n  *<div>* x\n",
            MarkdownOptions::default(),
            "- x\n\n  more\n\n  [a]: /u\n      <div> x\n",
            &[(false, true)],
        ),
        (
            "- [a]: /u\n\n  *<div>* x\n- y\n",
            MarkdownOptions::default(),
            "- [a]: /u\n      <div> x\n\n- y\n",
            &[(false, false), (false, false)],
        ),
        // The item before ends in HTML that takes the blank line after it (#600).
        (
            "- <!--\n- [a]: /u\n\n  *<div>* x\n",
            MarkdownOptions::default(),
            "- <!--\n- [a]: /u\n      <div> x\n",
            &[(true, false), (true, false)],
        ),
        // The paragraph starts no HTML block, its line ending after the tag written `&#xA;`, or
        // unwrapped a space, so it needs no join, and the blank line before it stays (#601).
        (
            "- [a]: /u\n- [b]: /u\n\n  *<b>*\n  y\n",
            unwrap,
            "- [a]: /u\n\n- [b]: /u\n\n  <b> y\n",
            &[(false, false), (false, true)],
        ),
    ] {
        let document =
            normalized(Document::parse(source.to_owned(), &ParseOptions::default()).unwrap());
        let document = document.edit(options.clone(), |mut editor| {
            let before = spacing(&editor);
            let block = *blocks(&editor)
                .iter()
                .find(|&&block| {
                    editor.children(block).any(|id| {
                        matches!(
                            editor.node(id).unwrap().kind(),
                            EventKind::Start(Tag::Emphasis)
                        )
                    })
                })
                .unwrap();
            editor
                .unemphasize(block, 0..1)
                .unwrap_or_else(|refusal| panic!("{:?} refused {}", source, refusal));
            assert_eq!(spacing(&editor.view()), before, "{:?}", source);
            editor.commit()
        });
        assert_eq!(
            base_markdown::to_markdown_with_options(&document, &options).unwrap(),
            written
        );
        let lists: Vec<_> = spacing(&document)
            .windows(2)
            .filter_map(|pair| match (&pair[0], &pair[1]) {
                (_, EventKind::Start(Tag::Item { spread, .. })) => Some(*spread),
                _ => None,
            })
            .collect();
        let tight = matches!(
            spacing(&document)[0],
            EventKind::Start(Tag::List { tight: true, .. })
        );
        let expected: Vec<_> = settled.iter().map(|&(_, spread)| spread).collect();
        assert_eq!((tight, lists), (settled[0].0, expected), "{:?}", source);
        assert!(
            matches!(round_trip(document, &options, false), Outcome::Pass),
            "{:?}",
            source
        );
    }
}

/// Taking attention off a complete tag before a line ending in text would leave the tag alone on
/// the block's first line, where it would start an HTML block of kind 7, but the writer writes that
/// line ending `&#xA;`, a spelling that keeps the tag inline and reads back as the tree, so the
/// commit gives the block no leading space (`FirstLineReadsAsBlock`): a repair is only for a first
/// line that no spelling keeps from reading as another block, by the rule decided by the maintainer
/// on 2026-12-30, a spelling first. A heading of level 1 or 2 is then written ATX, as setext fits
/// only with that space. HTML of kinds 1 to 6, which starts a block whatever follows it on its line,
/// still gets the space, written `&#x20;`, under `LineWrapping::Unwrap` too, as the commit does not
/// know the options that the document will be written with.
#[test]
fn a_tag_before_a_line_ending_is_taken_out_and_spaced_only_where_no_spelling_keeps_it_inline() {
    let unwrap = MarkdownOptions {
        line_wrapping: LineWrapping::Unwrap,
        ..MarkdownOptions::default()
    };
    for (source, written, unwrapped, spaced) in [
        ("*<b>*\ny\n", "<b>&#xA;y\n", "<b> y\n", false),
        (
            "- p\n\n  *<b>*\n  y\n",
            "- p\n\n  <b>&#xA;y\n",
            "- p\n\n  <b> y\n",
            false,
        ),
        ("*<b>*\ny\n===\n", "# <b>&#xA;y\n", "# <b> y\n", false),
        ("*<div>*\ny\n", "&#x20;<div>\ny\n", "&#x20;<div> y\n", true),
        (
            "- [a]: /u\n\n  *<b>*\n  y\n\n  z\n",
            "- [a]: /u\n\n  <b>&#xA;y\n\n  z\n",
            "- [a]: /u\n\n  <b> y\n\n  z\n",
            false,
        ),
    ] {
        let document =
            normalized(Document::parse(source.to_owned(), &ParseOptions::default()).unwrap());
        // The block whose first child is emphasis.
        fn emphasized<'id>(tree: &dyn Read<'id, Text = String>) -> NodeId<'id> {
            *blocks(tree)
                .iter()
                .find(|&&block| {
                    matches!(
                        tree.children(block)
                            .next()
                            .map(|id| tree.node(id).unwrap().kind()),
                        Some(EventKind::Start(Tag::Emphasis))
                    )
                })
                .unwrap()
        }
        for (options, expected) in [
            (MarkdownOptions::default(), written),
            (unwrap.clone(), unwrapped),
        ] {
            document.clone().edit(options.clone(), |mut editor| {
                let block = emphasized(&editor);
                editor.unemphasize(block, 0..1).unwrap();
                let (edited, space) = commit_spaced(editor);
                assert_eq!(space, spaced, "{:?}", source);
                assert_eq!(
                    base_markdown::to_markdown_with_options(&edited, &options).unwrap(),
                    expected
                );
                assert!(matches!(round_trip(edited, &options, false), Outcome::Pass));
            });
        }
    }
}

/// Normalizing judges spacing under the default options, whatever the editor's: under them, as
/// unwrapped, the paragraph starts no HTML block, as the line ending after its complete tag is
/// written `&#xA;`, so it does not continue the definition, and the blank line after that stays.
#[test]
fn normalizing_after_an_operation_judges_spacing_under_the_default_options() {
    let options = MarkdownOptions {
        line_wrapping: LineWrapping::Unwrap,
        ..MarkdownOptions::default()
    };
    let source = "- [a]: /u\n\n  *<b>*\n  y\n".to_owned();
    let mut document = normalized(Document::parse(source, &ParseOptions::default()).unwrap());
    document = document.edit(options.clone(), |mut editor| {
        let block = blocks(&editor)[0];
        editor.unemphasize(block, 0..1).unwrap();
        editor.commit()
    });
    assert_eq!(
        base_markdown::to_markdown_with_options(&document, &options).unwrap(),
        "- [a]: /u\n\n  <b> y\n"
    );
    assert!(matches!(
        round_trip(document, &options, false),
        Outcome::Pass
    ));
}

/// Committing an operation changes how one paragraph of the document at most renders, the
/// one that the operation was of: its list turns tight only where it is the last block of the only
/// item, which holds no other paragraph, as a blank line would come after it. The one exception is a
/// list each of whose items but the last ends in HTML that no line closes, which takes the blank
/// line after the item, so that nothing between them shows the list loose.
#[test]
fn an_operation_changes_the_spacing_of_no_other_paragraph() {
    let pieces = [
        "- p",
        "\n- q",
        "\n\n- q",
        "\n\n  p",
        "\n  - [d]: /d\n\n    *<div>* x",
        "\n\n  [d]: /d\n\n  *<div>* x",
        "\n\n  [d]: /d\n\n  **<b>**",
        "\n- [d]: /d\n\n  *<div>* x",
        "\n- [d]: /d\n\n  *<!-- c -->*\n  y\n  ===",
        "\n  - r",
        "\n\n1. [d]: /d\n\n   ~~<b>~~",
        "\n\n> - [d]: /d\n>\n>   *<div>*",
    ];
    // The paragraphs of a document, in document order, with whether each renders without `<p>`.
    fn paragraphs(document: &Document<String>) -> Vec<(NodeRef<'_>, bool)> {
        let tight = |paragraph: NodeRef<'_>| {
            let list = paragraph.parent().and_then(NodeRef::parent);
            list.is_some_and(|list| {
                matches!(list.kind(), EventKind::Start(Tag::List { tight: true, .. }))
            })
        };
        document
            .root()
            .descendants()
            .filter(|node| matches!(node.kind(), EventKind::Start(Tag::Paragraph)))
            .map(|paragraph| (paragraph, tight(paragraph)))
            .collect()
    }
    let (mut accepted, mut changed) = (0, 0);
    let mut random = Random(7);
    for _ in 0..4_000 {
        let source = random.concatenate(&pieces, 6);
        let document =
            normalized(Document::parse(source.clone(), &ParseOptions::default()).unwrap());
        for (position, block) in committed_blocks(&document).into_iter().enumerate() {
            for operation in [Kind::Unemphasis, Kind::Unstrong, Kind::Unstrike] {
                let edited = edit(document.clone(), |mut editor| {
                    let session_block = blocks(&editor)[position];
                    operation.apply(&mut editor, session_block, 0..1).ok()?;
                    accepted += 1;
                    assert_eq!(spacing(&editor.view()), spacing(&document), "{:?}", source);
                    Some(editor.commit())
                });
                let Some(edited) = edited else {
                    continue;
                };
                let after = paragraphs(&edited);
                for (index, (paragraph, tight)) in paragraphs(&document).into_iter().enumerate() {
                    // An operation adds and removes no paragraph, so the edited document's
                    // paragraph at a place is the one that was there.
                    if after[index].1 != tight {
                        assert_eq!(paragraph, block, "{:?} changes another paragraph", source);
                        changed += 1;
                    }
                }
                assert!(
                    matches!(
                        round_trip(edited, &MarkdownOptions::default(), false),
                        Outcome::Pass
                    ),
                    "{:?}",
                    source
                );
            }
        }
    }
    assert!(
        accepted > 1_000 && changed > 100,
        "{} accepted, {} changed",
        accepted,
        changed
    );
    // The exception.
    let source = "- p\n  - <!--\n- [d]: /d\n\n  *<div>* x\n".to_owned();
    let document = Document::parse(source, &ParseOptions::default()).unwrap();
    let document = edit(document, |mut editor| {
        let paragraph = blocks(&editor)[1];
        editor.unemphasize(paragraph, 0..1).unwrap();
        editor.commit()
    });
    assert_eq!(
        paragraphs(&document)
            .into_iter()
            .map(|(_, tight)| tight)
            .collect::<Vec<_>>(),
        [true, true]
    );
}

/// Emphasizing a range that holds no emphasis and then unemphasizing it gives the block it was,
/// normalized, for each kind of attention: the same events, the same text, but for a
/// bound shortcut or collapsed reference that the emphasis made full, which shows and binds the
/// same, and stays full.
#[test]
fn taking_out_what_was_put_in_gives_the_block_back() {
    // The events of `block`, without their spans, its text by its characters, however stored,
    // and with every reference of one kind.
    let shape = |document: &Document<String>, block: NodeRef<'_>| -> String {
        let resolution = document.resolve();
        let kinds: Vec<_> = resolution
            .at(block)
            .unwrap()
            .subtree_events()
            .map(|event| match event.unwrap().kind {
                EventKind::Text(value) => {
                    format!("Text({:?})", value.resolve(document.source()).unwrap())
                }
                kind => format!("{:?}", kind),
            })
            .collect();
        kinds
            .join(" ")
            .replace("kind: Shortcut", "kind: Full")
            .replace("kind: Collapsed", "kind: Full")
    };
    let mut checked = 0;
    for seed in 0..600u64 {
        let mut random = Random(seed * 2 + 3);
        let options = random.parse_options();
        let source = random.concatenate(ATTENTION, 8);
        let document = normalized(Document::parse(source, &options).unwrap());
        for (position, block) in committed_blocks(&document)
            .into_iter()
            .enumerate()
            .flat_map(|found| [found; 3])
        {
            // The block's visible text is read in a session, at the block's place.
            edit(document.clone(), |mut editor| {
                let session_block = blocks(&editor)[position];
                let before = visible(&editor.view().resolve(), session_block);
                if before.is_empty() {
                    return;
                }
                let start = random.below(before.len());
                let range = start..start + 1 + random.below(before.len() - start);
                let index = random.below(3);
                if range.clone().any(|at| before[at].attention[index]) {
                    return;
                }
                let (put, take): (Kind, Kind) = [
                    (Kind::Emphasis, Kind::Unemphasis),
                    (Kind::Strong, Kind::Unstrong),
                    (Kind::Strike, Kind::Unstrike),
                ][index];
                if put
                    .apply(&mut editor, session_block, range.clone())
                    .is_err()
                {
                    return;
                }
                let context = format!("{:?} {:?} in {:?}", put, range, document.source());
                take.apply(&mut editor, session_block, range.clone())
                    .unwrap_or_else(|refusal| panic!("{} refused {}", context, refusal));
                let edited = editor.commit();
                // The edit adds and removes no block, so the block is at its place.
                assert_eq!(
                    shape(&edited, committed_blocks(&edited)[position]),
                    shape(&document, block),
                    "{}",
                    context
                );
                checked += 1;
            });
        }
    }
    assert!(checked > 500, "{} checked", checked);
}

// A source, the options it is parsed under, a range of its first paragraph, and what taking
// emphasis out of it writes, or the rule that refuses it.
type TakeOut<'a> = (
    &'a str,
    &'a ParseOptions,
    std::ops::Range<usize>,
    Result<&'a str, &'a str>,
);

/// Taking attention out of a range unwraps each span that holds a character of it and wraps
/// again what the span held outside it, so a span splits around the range, and whitespace at its
/// new edges is left outside it; a span inside the range goes, with the same kind nested in
/// another; a link cut by the range keeps the attention of its part outside it; a bound shortcut
/// whose text changes becomes full; and a range may be whitespace, hold no attention, or cover
/// code with a language. The range's ends are the coordinates of `emphasize`, and attention
/// inside a reference that nothing binds, whose label is its text, is refused.
#[test]
fn taking_attention_out_splits_spans_around_the_range() {
    let gfm = ParseOptions::gfm();
    let unbound = ParseOptions::default();
    let languages = ParseOptions {
        inline_code_info: true,
        ..ParseOptions::gfm()
    };
    let definition = "\n\n[*docs*]: /d\n";
    let cases: &[TakeOut<'_>] = &[
        ("*a b c*", &gfm, 2..3, Ok("*a* b *c*")),
        ("*a b*", &gfm, 1..2, Ok("*a* *b*")),
        ("*a b* c", &gfm, 4..5, Ok("*a b* c")),
        ("*a [b c](/u) d*", &gfm, 4..5, Ok("*a* [*b* c](/u) *d*")),
        ("*a [b c](/u) d*", &gfm, 2..7, Ok("*a* [b c](/u) d")),
        ("[*docs*] x", &gfm, 0..4, Ok("[docs][*docs*] x")),
        ("[*docs*] x", &gfm, 1..3, Ok("[*d*oc*s*][*docs*] x")),
        ("*[docs] x*", &unbound, 0..6, Ok("[docs] *x*")),
        ("[docs *em* more]", &unbound, 0..14, Err("in-label")),
        ("*w:`x` y*", &languages, 0..1, Ok("w:`x` *y*")),
        ("**a *b* c**", &gfm, 0..5, Ok("**a b c**")),
        ("~~a~~ *b*", &gfm, 0..3, Ok("~~a~~ b")),
        ("*a `bc` d*", &gfm, 3..4, Err("end-inside")),
        // An unbound full reference that the attention holds holds it whole, its brackets and
        // label too, so no end may cut it.
        ("x *[t][q] y* z", &unbound, 2..3, Err("end-inside")),
        ("x *[t][q] y* z", &unbound, 3..4, Err("end-inside")),
        ("x *[t][q] y* z", &unbound, 2..8, Ok("x [t][q] *y* z")),
        ("x [*t*][q] y", &unbound, 3..4, Ok("x [t][q] y")),
        // Whitespace at a new edge of a span loses the attention away from the range too: here
        // the space between the links, where the span now ends, four characters before `z`.
        (
            "*[a  b](/ab) [x y z](/u)*",
            &unbound,
            9..10,
            Ok("*[a  b](/ab)* [*x y* z](/u)"),
        ),
    ];
    for (source, options, range, expected) in cases {
        let with = |text: &str| {
            let tail = if text.contains("docs*]") {
                definition
            } else {
                "\n"
            };
            String::from(text) + tail
        };
        let document = normalized(Document::parse(with(source), options).unwrap());
        let got = edit(document, |mut editor| {
            let block = blocks(&editor)[0];
            let result = editor.unemphasize(block, range.clone());
            let document = editor.commit();
            result
                .map(|()| base_markdown::to_markdown(&document).unwrap())
                .map_err(|refusal| refusal.message.rule_id)
        });
        let expected = expected.map(with);
        assert_eq!(got, expected, "{:?} {:?}", source, range);
    }
}

/// Taking attention out of two spans inside one bound shortcut makes it full once, and an empty
/// span inside the range, which only an edit gives, goes with the others.
#[test]
fn taking_attention_out_of_spans_inside_one_reference_and_empty_ones() {
    let gfm = ParseOptions::gfm();
    let source = "[*a* b *c*] x\n\n[*a* b *c*]: /d\n";
    let mut document = normalized(Document::parse(String::from(source), &gfm).unwrap());
    document = edit(document, |mut editor| {
        let block = blocks(&editor)[0];
        editor.unemphasize(block, 0..5).unwrap();
        editor.commit()
    });
    assert_eq!(
        base_markdown::to_markdown(&document).unwrap(),
        "[a b c][*a* b *c*] x\n\n[*a* b *c*]: /d\n"
    );
    // `a `, empty emphasis and `b`.
    let document = Document::parse(String::new(), &gfm).unwrap();
    let document = edit(document, |mut editor| {
        let block = paragraph_of(&mut editor);
        text(&mut editor, block, "a ");
        editor
            .append_child(block, EventKind::Start(Tag::Emphasis))
            .unwrap();
        text(&mut editor, block, "b");
        editor.unemphasize(block, 0..3).unwrap();
        editor.commit()
    });
    assert_eq!(base_markdown::to_markdown(&document).unwrap(), "a b\n");
}

/// A shortcut that nothing binds, which merging puts directly before a link or footnote call,
/// reads back as text, as a collapsed reference with the link after it would not, so it becomes
/// text, which renders the same, as normalizing makes it: emphasizing `[x]` of `[x]*[l](/u) y*`
/// gives `*\[x][l](/u) y*`, which reads back as itself.
#[test]
fn a_shortcut_merged_before_a_link_becomes_text() {
    let html = |document: &Document<String>| {
        let mut html = String::new();
        document
            .render_html(&base_markdown::CompileOptions::default(), &mut html)
            .unwrap();
        html
    };
    let unbound = ParseOptions::default();
    for (source, written) in [
        ("[x]*[l](/u) y*\n", "*\\[x][l](/u) y*\n"),
        ("[x]*[^n] y*\n\n[^n]: n\n", "*\\[x][^n] y*\n\n[^n]: n\n"),
    ] {
        let mut document = normalized(Document::parse(String::from(source), &unbound).unwrap());
        document = edit(document, |mut editor| {
            let block = blocks(&editor)[0];
            editor.emphasize(block, 0..3).unwrap();
            editor.commit()
        });
        let output = base_markdown::to_markdown(&document).unwrap();
        assert_eq!(output, written, "{:?}", source);
        let back = normalized(Document::parse(output, &unbound).unwrap());
        assert_eq!(html(&back), html(&document), "{:?}", source);
    }
}

/// The check writes references by name, as they bind in the tree, so it sees what they join in
/// place: under `gfm()`, a footnote call that striking merges with the bound collapsed reference
/// after it would read back as a full reference, `[^n][r]`, which the check refuses, or the
/// whole document writes and reads back.
#[test]
fn the_check_writes_references_by_name_as_in_place() {
    let gfm = ParseOptions::gfm();
    let source = "- [ ] a**st**[q *z*][][^n]~~[r][]~~[R]z\n\n[r]: /r\n\n[^n]: note\n";
    let html = |document: &Document<String>| {
        let mut html = String::new();
        document
            .render_html(&base_markdown::CompileOptions::default(), &mut html)
            .unwrap();
        html
    };
    for range in [0..14, 0..12, 5..14] {
        let document = normalized(Document::parse(String::from(source), &gfm).unwrap());
        edit(document, |mut editor| {
            let block = blocks(&editor)[0];
            let before = snapshot(&editor);
            let result = editor.strike(block, range.clone());
            let document = editor.commit();
            match result {
                Ok(()) => {
                    let written = base_markdown::to_markdown(&document).unwrap();
                    let back = normalized(Document::parse(written, &gfm).unwrap());
                    assert_eq!(html(&back), html(&document), "{:?}", range);
                }
                Err(_) => assert_eq!(snapshot(&document), before, "{:?}", range),
            }
        });
    }
}

/// The definition before a block is its previous sibling, past separators: an operation that
/// leaves a block whose first line would start an HTML block is accepted wherever it is, as the
/// commit settles the separators, after which the block continues the definition on its next
/// line, so it gets no leading space (`FirstLineReadsAsBlock`), decided by the maintainer on
/// 2026-12-30.
#[test]
fn the_definition_before_a_block_is_past_its_separators() {
    for separators in 0..3 {
        let unbound = ParseOptions::default();
        let source = String::from("[d]: /u\n*<div>* a\n");
        let document = Document::parse(source, &unbound).unwrap();
        edit(document, |mut editor| {
            let root = editor.root_id();
            let block = blocks(&editor)[0];
            for _ in 0..separators {
                let separator = EventKind::Separator {
                    value: Text::Literal("\n"),
                    conditional: false,
                };
                let separator = editor.append_child(root, separator).unwrap();
                editor.detach(separator).unwrap();
                editor.attach(root, separator, Some(block)).unwrap();
            }
            assert_eq!(editor.unemphasize(block, 0..1), Ok(()), "{}", separators);
            let (document, spaced) = commit_spaced(editor);
            assert!(!spaced, "{}", separators);
            let written = base_markdown::to_markdown(&document).unwrap();
            assert_eq!(written, "[d]: /u\n    <div> a\n", "{}", separators);
        });
    }
}

/// A block with no parent, detached or built and then detached, has no place, so it is checked
/// alone: it has no definition before it, and its edit is done as for a block alone. Attached
/// first again, a block whose first line would start an HTML block gets a leading space at the
/// commit (`FirstLineReadsAsBlock`), decided by the maintainer on 2026-12-30.
#[test]
fn an_edit_of_a_detached_block_checks_it_alone() {
    let unbound = ParseOptions::default();
    for (source, spaced) in [("[d]: /u\n*a* b\n", false), ("[d]: /u\n*<div>* b\n", true)] {
        let document = Document::parse(String::from(source), &unbound).unwrap();
        edit(document, |mut editor| {
            let root = editor.root_id();
            let block = blocks(&editor)[0];
            editor.detach(block).unwrap();
            assert_eq!(editor.unemphasize(block, 0..1), Ok(()), "{:?}", source);
            let definition = editor.children(root).next();
            editor.attach(root, block, definition).unwrap();
            let (_, space) = commit_spaced(editor);
            assert_eq!(space, spaced, "{:?}", source);
        });
    }
    // Built with `append_child`, then detached.
    let document = Document::parse(String::from("[d]: /u\n"), &unbound).unwrap();
    edit(document, |mut editor| {
        let block = paragraph_of(&mut editor);
        text(&mut editor, block, "a b");
        editor.detach(block).unwrap();
        editor.emphasize(block, 0..1).unwrap();
        editor.strong(block, 2..3).unwrap();
    });
    // A heading whose text holds a line ending, which is written setext where it fits: only in an
    // item of a tight list is the block before it asked about, so a detached one, which has no
    // parent, is asked for none (`State::setext_as`), which panicked.
    for source in [
        "a\nb\n===\n",
        "a&#xA;b\n===\n",
        "# a&#xA;b\n",
        "**a\nb**\n===\n",
    ] {
        let document = Document::parse(String::from(source), &unbound).unwrap();
        edit(document, |mut editor| {
            let block = blocks(&editor)[0];
            editor.detach(block).unwrap();
            assert_eq!(editor.strong(block, 0..1), Ok(()), "{:?}", source);
            assert_eq!(editor.unstrong(block, 0..1), Ok(()), "{:?}", source);
        });
    }
    // One whose reference's label keeps a line ending at an edge (`Setext::Label`), as under
    // `Unwrap`, bound or not, is asked for none either.
    let unwrap = MarkdownOptions {
        line_wrapping: LineWrapping::Unwrap,
        ..MarkdownOptions::default()
    };
    for source in ["x [a\nb\n]\n===\n\n[a b]: /u\n", "x [a\nb\n]\n===\n"] {
        let document = Document::parse(String::from(source), &unbound).unwrap();
        document.edit(unwrap.clone(), |mut editor| {
            let block = blocks(&editor)[0];
            editor.detach(block).unwrap();
            assert_eq!(editor.strong(block, 0..1), Ok(()), "{:?}", source);
            assert_eq!(editor.unstrong(block, 0..1), Ok(()), "{:?}", source);
        });
    }
}

/// An edit that is refused once it has planned on a copy of the block takes back the copy and
/// its explicit spellings, and the block keeps its own: here, a block whose text an edit has left
/// with no spelling, an email that would take the `x_` before it up to inline code with a bare
/// language (contract 3.3).
#[test]
fn a_refused_edit_takes_back_the_spellings_of_its_copy() {
    let source = String::from("*x a@b.c*k:`c` <https://e> <https://f>\n");
    let document = Document::parse(source, &ParseOptions::default()).unwrap();
    edit(document, |mut editor| {
        let root = editor.root_id();
        let block = blocks(&editor)[0];
        // The autolinks after the email, which hold no emphasis.
        let mut links: Vec<NodeId> = editor
            .descendants(block)
            .filter(|&id| {
                matches!(
                    editor.node(id).unwrap().kind(),
                    EventKind::Start(Tag::Link(base_markdown::stream::Target::Resource { .. }))
                )
            })
            .collect();
        assert_eq!(links.len(), 3);
        links.remove(0);
        let explicit = Some(NodeSyntax::Link {
            form: LinkForm::Explicit,
        });
        let space = editor
            .descendants(block)
            .find(|&id| {
                matches!(editor.node(id).unwrap().kind(), EventKind::Text(text)
                    if text.resolve(editor.source()).ok() == Some("x "))
            })
            .unwrap();
        editor.set_text(space, "x_").unwrap();
        editor.detach(block).unwrap();
        editor.set_syntax(links[0], explicit.clone()).unwrap();
        editor.set_syntax(links[1], None).unwrap();
        // The session's tree, with the block detached, which the commit would free.
        let before = snapshot(&editor.view());
        let result = editor.strong(block, 0..1);
        assert_eq!(
            result.map_err(|refusal| refusal.message.rule_id),
            Err("unwritable-node")
        );
        assert_eq!(snapshot(&editor.view()), before);
        assert_eq!(editor.view().syntax(links[0]), explicit);
        assert_eq!(editor.view().syntax(links[1]), None);
        // The block attached again, so that the commit keeps it and its spellings, the links'.
        editor.attach(root, block, None).unwrap();
        let document = editor.commit();
        let links: Vec<_> = document
            .root()
            .descendants()
            .filter(|node| {
                matches!(
                    node.kind(),
                    EventKind::Start(Tag::Link(base_markdown::stream::Target::Resource { .. }))
                )
            })
            .collect();
        assert_eq!(links[1].syntax(), explicit);
        assert_eq!(links[2].syntax(), None);
    });
}

// Put `count` separators in `parent` before its child `before`, as a built or edited tree can
// hold them.
fn separators_before<'id>(
    editor: &mut Editor<'id, String>,
    parent: NodeId<'id>,
    before: NodeId<'id>,
    count: usize,
) {
    for _ in 0..count {
        let separator = EventKind::Separator {
            value: Text::Literal("\n"),
            conditional: false,
        };
        let separator = editor.append_child(parent, separator).unwrap();
        editor.detach(separator).unwrap();
        editor.attach(parent, separator, Some(before)).unwrap();
    }
}

/// A task item's paragraph, written after its checkbox, is the item's first child, past
/// separators once the commit settles them: a first line that would start an HTML block has a
/// spelling after the checkbox, so the operation is accepted and gets no leading space. A
/// paragraph that is not the item's first block, or that has no item, is no task's, so its first
/// line would start an HTML block, and the operation is accepted too, as the commit gives such a
/// block a leading space (`FirstLineReadsAsBlock`), decided by the maintainer on 2026-12-30.
#[test]
fn a_task_paragraph_is_the_first_child_past_its_separators() {
    let gfm = ParseOptions::gfm();
    fn item<'id>(document: &dyn Read<'id, Text = String>) -> (NodeId<'id>, NodeId<'id>) {
        let block = blocks(document)[0];
        (document.node(block).unwrap().parent().unwrap().id(), block)
    }
    for separators in 0..3 {
        let source = String::from("- [ ] *<div>* a\n");
        let document = Document::parse(source, &gfm).unwrap();
        edit(document, |mut editor| {
            let (parent, block) = item(&editor);
            separators_before(&mut editor, parent, block, separators);
            assert_eq!(editor.unemphasize(block, 0..1), Ok(()), "{}", separators);
            let (document, spaced) = commit_spaced(editor);
            assert!(!spaced, "{}", separators);
            let written = base_markdown::to_markdown(&document).unwrap();
            assert_eq!(written, "- [ ] <div> a\n", "{}", separators);
        });
    }
    // The item's second paragraph, after a separator and its first, is checked as no task's.
    let source = String::from("- [ ] a\n\n  *<div>* b\n");
    let document = Document::parse(source, &gfm).unwrap();
    edit(document, |mut editor| {
        let (parent, first) = item(&editor);
        let second = blocks(&editor)[1];
        separators_before(&mut editor, parent, first, 1);
        assert_eq!(editor.unemphasize(second, 0..1), Ok(()));
        let (document, spaced) = commit_spaced(editor);
        assert!(spaced);
        assert_eq!(
            base_markdown::to_markdown(&document).unwrap(),
            "- [ ] a\n\n  &#x20;<div> b\n"
        );
    });
    // A detached task paragraph is checked alone.
    let detached = Document::parse(String::from("- [ ] *<div>* a\n"), &gfm).unwrap();
    edit(detached, |mut detached| {
        let block = item(&detached).1;
        detached.detach(block).unwrap();
        assert_eq!(detached.unemphasize(block, 0..1), Ok(()));
        detached.commit();
    });
}

/// An edit can leave a block a shape that has no spelling where it is but that the commit
/// repairs, as a hard break in a table cell, which becomes text of its line ending, or a footnote
/// call in a link, which becomes its text. An operation on such a block is checked as the commit
/// would leave it, so it is refused only for what the commit cannot repair, following the rule
/// that no commit fails; the commit then repairs the block and reports it. Where the commit
/// cannot repair it, as text that no longer spells a shortcut's label in a cell, the operation is
/// refused and the session is as it was.
#[test]
fn operations_are_refused_only_for_what_the_commit_cannot_repair() {
    use base_markdown::stream::{EventKind, Tag};
    use base_markdown::Report;
    let html = |value: &'static str| EventKind::Html {
        value: Text::Literal(value),
        block: false,
    };
    let code = |value: &'static str| EventKind::Code {
        value: Text::Literal(value),
        language: None,
    };
    let call = EventKind::FootnoteReference {
        identifier: Text::Literal("N"),
        label: Some(Text::Literal("n")),
    };
    let text = |value: &'static str| EventKind::Text(Text::Literal(value));
    let line_ending = EventKind::Text(Text::Literal("\n"));
    let cell = "| h |\n| - |\n| a |\n";
    // Each source, whether the nodes after it are appended to the block's link, or to the block,
    // and what the commit writes and reports, or `None` where the operation is refused. The first
    // character is emphasized, or the last, after the link.
    #[allow(clippy::type_complexity)]
    let cases: Vec<(
        &str,
        bool,
        &str,
        Vec<EventKind<'static>>,
        Option<(&str, &[&str])>,
    )> = vec![
        (
            cell,
            false,
            "emphasize",
            vec![EventKind::HardBreak, text("b")],
            Some((
                "| h |\n| --- |\n| *a*&#xA;b |\n",
                &["join-text", "hard-break-to-text"],
            )),
        ),
        (
            "### a\n",
            false,
            "emphasize",
            vec![line_ending.clone(), text("b")],
            Some(("### *a*&#xA;b\n", &[])),
        ),
        (
            "### a\n",
            false,
            "emphasize",
            vec![EventKind::HardBreak, text("b")],
            Some(("### *a*&#xA;b\n", &["join-text", "hard-break-to-text"])),
        ),
        (
            cell,
            false,
            "emphasize",
            vec![code("x\\|y")],
            Some((
                "| h |\n| --- |\n| *a*`x\\ \\|y` |\n",
                &["space-cell-code-pipe"],
            )),
        ),
        (
            cell,
            false,
            "emphasize",
            vec![html("<i\nj>")],
            Some(("| h |\n| --- |\n| *a*<i j> |\n", &["respell-inline-html"])),
        ),
        (
            "#### a\n",
            false,
            "emphasize",
            vec![html("<i\nj>")],
            Some(("#### *a*<i j>\n", &["respell-inline-html"])),
        ),
        (
            "[x](u) y\n\n[^n]: z\n",
            true,
            "emphasize",
            vec![call.clone()],
            Some((
                "[x\\[^n\\]](u) *y*\n\n[^n]: z\n",
                &["join-text", "unbind-footnote-call"],
            )),
        ),
        (
            "| h |\n| - |\n| [x](u) y |\n\n[^n]: z\n",
            true,
            "emphasize",
            vec![call],
            Some((
                "| h |\n| --- |\n| [x\\[^n\\]](u) *y* |\n\n[^n]: z\n",
                &["join-text", "unbind-footnote-call"],
            )),
        ),
        (
            "| h |\n| - |\n| [a] y |\n\n[a]: /u\n",
            true,
            "emphasize",
            vec![line_ending.clone(), text("b")],
            None,
        ),
        (
            "### [a] y\n\n[a]: /u\n",
            true,
            "emphasize",
            vec![line_ending, text("b")],
            None,
        ),
        (
            cell,
            false,
            "strike",
            vec![EventKind::HardBreak, text("b")],
            Some((
                "| h |\n| --- |\n| ~~a~~&#xA;b |\n",
                &["join-text", "hard-break-to-text"],
            )),
        ),
        (
            "| h |\n| - |\n| *a* |\n",
            false,
            "unemphasize",
            vec![EventKind::HardBreak, text("b")],
            Some((
                "| h |\n| --- |\n| a&#xA;b |\n",
                &["join-text", "hard-break-to-text"],
            )),
        ),
        // A footnote call in a cell whose label holds `\|`, which no spelling there binds.
        (
            "| h |\n| - |\n| a |\n\n[^a\\|b]: z\n",
            false,
            "emphasize",
            vec![EventKind::FootnoteReference {
                identifier: Text::Literal("A\\|B"),
                label: Some(Text::Literal("a\\|b")),
            }],
            None,
        ),
    ];
    for (source, in_link, operation, added, expected) in cases {
        let context = format!("{:?} {} {:?}", source, operation, added);
        let document = Document::parse(source.to_owned(), &ParseOptions::gfm()).unwrap();
        let mut report = Report::new();
        let outcome = edit(document, |mut editor| {
            let block = *blocks(&editor.view()).first().unwrap();
            let block = if source.starts_with('|') {
                editor
                    .descendants(editor.root_id())
                    .filter(|&id| {
                        matches!(
                            editor.node(id).unwrap().kind(),
                            EventKind::Start(Tag::TableCell)
                        )
                    })
                    .last()
                    .unwrap()
            } else {
                block
            };
            let parent = if in_link {
                editor
                    .descendants(block)
                    .find(|&id| {
                        matches!(
                            editor.node(id).unwrap().kind(),
                            EventKind::Start(Tag::Link(_))
                        )
                    })
                    .unwrap()
            } else {
                block
            };
            for kind in added.clone() {
                editor.append_child(parent, kind).unwrap();
            }
            let length = visible(&editor.resolution(), block).len();
            let range = if in_link { length - 1..length } else { 0..1 };
            let before = snapshot(&editor.view());
            let result = match operation {
                "strike" => editor.strike(block, range),
                "unemphasize" => editor.unemphasize(block, range),
                _ => editor.emphasize(block, range),
            };
            match result {
                Ok(()) => Ok(editor.commit_into(&mut report)),
                Err(refusal) => {
                    assert_eq!(snapshot(&editor.view()), before, "{}", context);
                    Err(refusal.message.rule_id)
                }
            }
        });
        let kinds: Vec<&str> = report
            .entries()
            .iter()
            .map(|entry| entry.kind().rule_id())
            .collect();
        match (outcome, expected) {
            (Ok(document), Some((written, reported))) => {
                assert_eq!(
                    base_markdown::to_markdown(&document).unwrap(),
                    written,
                    "{}",
                    context
                );
                assert_eq!(kinds, reported, "{}", context);
                assert!(
                    matches!(
                        round_trip(document, &MarkdownOptions::default(), false),
                        Outcome::Pass
                    ),
                    "{}",
                    context
                );
            }
            (Err(rule), None) => assert_eq!(rule, "unwritable-node", "{}", context),
            (outcome, _) => panic!("{}: {:?}", context, outcome.map(|_| ())),
        }
    }
}
