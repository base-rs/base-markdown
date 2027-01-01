// Released under the MIT License.
// Copyright, 2026-2027, by Samuel Williams.

//! The report of a commit's repairs (`Editor::commit_into`): a test for each kind of repair, that
//! applies it, and checks its class, a transparent kind's commit rendering as before and a
//! structural kind's here not, and the positions its entries give.

#[path = "helpers/document_normalize.rs"]
mod helpers;
mod support;
use helpers::{
    attention, build_root_with, code, concat, emphasis, event, hard, html, link, paragraph,
    separator, text,
};
use support::session::{Read, Tree};

use base_markdown::stream::{Event, EventKind, Reference, StreamError, Tag, Target, Text};
use base_markdown::{
    AlignKind, CodeFence, CompileOptions, Document, LineEnding, MarkdownOptions, ParseOptions,
    ReferenceKind, RepairClass, RepairKind, Report,
};

type Events = Vec<Result<Event<'static>, StreamError>>;

// What a commit with a report gave.
struct Committed {
    report: Report,
    // The HTML before and after, under each of `OPTIONS`.
    before: Vec<String>,
    after: Vec<String>,
    // What it writes, unless it has no spelling, as a shortcut whose text an edit changed has none.
    markdown: Option<String>,
}

// The options the HTML is compared under: the default, and each option that the renderer branches
// on the other way, with CRLF, as the debug check of a commit renders.
fn options() -> [CompileOptions; 2] {
    let default = CompileOptions::default();
    let other = CompileOptions {
        allow_any_img_src: !default.allow_any_img_src,
        allow_dangerous_html: !default.allow_dangerous_html,
        allow_dangerous_protocol: !default.allow_dangerous_protocol,
        default_line_ending: LineEnding::CarriageReturnLineFeed,
        task_list_item_checkable: !default.task_list_item_checkable,
        tagfilter: !default.tagfilter,
        heading_ids: !default.heading_ids,
        ..CompileOptions::default()
    };
    [default, other]
}

fn rendered<T: Tree>(tree: &T) -> Vec<String> {
    options()
        .iter()
        .map(|options| tree.html_with(options))
        .collect()
}

// Build a document of `blocks` under a root that records `line_ending`, valid under `options`,
// and commit it with a report, which normalizes the whole tree, as the builder made every node.
fn built_in(line_ending: Option<LineEnding>, options: ParseOptions, blocks: Events) -> Committed {
    let mut report = Report::new();
    let mut before = Vec::new();
    let document = build_root_with(line_ending, blocks, options, |editor| {
        before = rendered(&editor.view());
        editor.commit_into(&mut report)
    });
    Committed {
        report,
        before,
        after: rendered(&document),
        markdown: base_markdown::to_markdown(&document).ok(),
    }
}

fn built_with(options: ParseOptions, blocks: Events) -> Committed {
    built_in(None, options, blocks)
}

fn built(blocks: Events) -> Committed {
    built_with(ParseOptions::default(), blocks)
}

fn wrap(tag: Tag<'static>, children: Events) -> Events {
    let kind = tag.kind();
    attention(tag, kind, children)
}

fn kind(kind: EventKind<'static>) -> Result<Event<'static>, StreamError> {
    event(kind, 0..0)
}

fn list(tight: bool, start: Option<u32>, items: Vec<Events>) -> Events {
    let items = items.into_iter().map(|item| {
        wrap(
            Tag::Item {
                checked: None,
                spread: false,
            },
            item,
        )
    });
    wrap(Tag::List { start, tight }, concat(items))
}

fn task(blocks: Events) -> Events {
    let item = Tag::Item {
        checked: Some(false),
        spread: false,
    };
    wrap(
        Tag::List {
            start: None,
            tight: true,
        },
        wrap(item, blocks),
    )
}

fn heading(rank: u8, children: Events) -> Events {
    wrap(Tag::Heading(rank), children)
}

// A table of one cell holding `children`, in its head, with the separator after its row.
fn table(children: Events) -> Events {
    let mut row = wrap(Tag::TableRow, wrap(Tag::TableCell, children));
    row.push(separator());
    wrap(
        Tag::Table {
            alignments: Box::new([AlignKind::None]),
        },
        wrap(Tag::TableHead, row),
    )
}

fn code_block(value: &'static str) -> Result<Event<'static>, StreamError> {
    kind(EventKind::CodeBlock {
        value: Text::Literal(value),
        info: None,
        fence: None,
        unclosed: false,
    })
}

fn reference(kind: ReferenceKind, label: &'static str) -> Tag<'static> {
    Tag::Link(Target::Reference(Box::new(Reference {
        kind,
        label: Text::Literal(label),
    })))
}

fn definition(label: &'static str) -> Events {
    vec![kind(EventKind::Definition {
        label: Text::Literal(label),
        destination: Text::Literal("/u"),
        title: None,
    })]
}

fn call(identifier: &'static str, label: &'static str) -> Result<Event<'static>, StreamError> {
    kind(EventKind::FootnoteReference {
        identifier: Text::Literal(identifier),
        label: Some(Text::Literal(label)),
    })
}

fn footnote(identifier: &'static str, label: &'static str) -> Events {
    wrap(
        Tag::FootnoteDefinition {
            identifier: Text::Literal(identifier),
            label: Some(Text::Literal(label)),
        },
        paragraph(vec![text("y")]),
    )
}

// The blocks `first` and `then`, with the separator between them.
fn two(first: Events, then: Events) -> Events {
    concat([first, vec![separator()], then])
}

// The report's entries, by block and rule ID.
fn entries(committed: &Committed) -> Vec<(usize, &'static str)> {
    committed
        .report
        .entries()
        .iter()
        .map(|entry| (entry.block(), entry.kind().rule_id()))
        .collect()
}

// Check that `committed` reports `kind`, in block 0, and that its HTML is as its class says: the
// same under every option for a transparent kind, with every other entry transparent too, and
// changed here under some option for a structural one.
fn assert_repair(committed: Committed, kind: RepairKind) {
    let entries = entries(&committed);
    assert!(
        entries.contains(&(0, kind.rule_id())),
        "{:?} is not among {:?}",
        kind,
        entries
    );
    match kind.class() {
        RepairClass::Transparent => {
            assert!(committed.report.transparent(), "{:?}", entries);
            assert_eq!(committed.before, committed.after, "{:?}", entries);
        }
        RepairClass::Structural => {
            assert!(!committed.report.transparent());
            assert_ne!(committed.before, committed.after, "{:?}", entries);
        }
    }
}

#[test]
fn join_text() {
    let committed = built(paragraph(vec![text("a"), text("b")]));
    assert_eq!(entries(&committed), [(0, "join-text")]);
    assert_repair(committed, RepairKind::JoinText);
}

// Where the document records LF, the renderer ends a value without one with LF, as the repair
// does.
#[test]
fn code_final_line_ending() {
    let blocks = two(vec![code_block("a")], paragraph(vec![text("b")]));
    let committed = built_in(Some(LineEnding::LineFeed), ParseOptions::default(), blocks);
    assert_eq!(entries(&committed), [(0, "code-final-line-ending")]);
    assert_repair(committed, RepairKind::CodeFinalLineEnding);
}

// Elsewhere it ends it with the output's line ending, the document's CRLF here, or under no
// recorded line ending, the options' default.
#[test]
fn code_final_line_ending_not_lf() {
    for line_ending in [Some(LineEnding::CarriageReturnLineFeed), None] {
        let blocks = two(vec![code_block("a")], paragraph(vec![text("b")]));
        let committed = built_in(line_ending, ParseOptions::default(), blocks);
        assert_eq!(entries(&committed), [(0, "code-final-line-ending-not-lf")]);
        assert_repair(committed, RepairKind::CodeFinalLineEndingNotLf);
    }
    // A document parsed without a line ending records none, so an edit after its code block
    // makes the structural kind.
    let mut report = Report::new();
    let document = Document::parse("    a", &ParseOptions::default())
        .unwrap()
        .edit(MarkdownOptions::default(), |mut editor| {
            let root = editor.view().root().id();
            let separator = EventKind::Separator {
                value: Text::Literal("\n"),
                conditional: false,
            };
            editor.append_child(root, separator).unwrap();
            let paragraph = editor
                .append_child(root, EventKind::Start(Tag::Paragraph))
                .unwrap();
            editor
                .append_child(paragraph, EventKind::Text(Text::Literal("b")))
                .unwrap();
            editor.commit_into(&mut report)
        });
    assert!(!report.transparent(), "{:?}", report);
    assert!(rendered(&document)[1].contains("a\n</code>"));
}

#[test]
fn item_spread() {
    let item = Tag::Item {
        checked: None,
        spread: true,
    };
    let list = Tag::List {
        start: None,
        tight: true,
    };
    let committed = built(wrap(list, wrap(item, paragraph(vec![text("a")]))));
    assert_eq!(entries(&committed), [(0, "item-spread")]);
    assert_repair(committed, RepairKind::ItemSpread);
}

#[test]
fn clear_task() {
    let committed = built(task(heading(1, vec![text("a")])));
    assert_eq!(entries(&committed), [(0, "clear-task")]);
    assert_repair(committed, RepairKind::ClearTask);
    // A task item whose first block is a caret definition renders no checkbox, so it stays
    // without one once the definition is removed and a paragraph is first.
    let committed = built(task(concat([definition("^a"), paragraph(vec![text("y")])])));
    assert_eq!(
        entries(&committed),
        [(0, "clear-task"), (0, "remove-caret-definition")]
    );
    assert_eq!(committed.markdown.as_deref(), Some("- y\n"));
    assert_repair(committed, RepairKind::ClearTask);
}

#[test]
fn unbind_reference() {
    let options = ParseOptions {
        unbound_references: false,
        ..ParseOptions::default()
    };
    let link = wrap(reference(ReferenceKind::Full, "x"), vec![text("a")]);
    let committed = built_with(options, paragraph(link));
    assert_eq!(
        entries(&committed),
        [(0, "join-text"), (0, "unbind-reference")]
    );
    assert_eq!(committed.markdown.as_deref(), Some("\\[a]\\[x]\n"));
    assert_repair(committed, RepairKind::UnbindReference);
    // With unbound references, one in a table cell whose label no spelling there keeps, as the
    // parser takes the backslash out of `\|` in a cell before it reads the label.
    let link = wrap(reference(ReferenceKind::Full, "a\\|b"), vec![text("x")]);
    let committed = built(table(link));
    assert!(
        entries(&committed).contains(&(0, "unbind-reference")),
        "{:?}",
        entries(&committed)
    );
    assert_repair(committed, RepairKind::UnbindReference);
    // And a shortcut or collapsed one directly after a footnote call, which would read back as a
    // full reference's text.
    for kind in [ReferenceKind::Shortcut, ReferenceKind::Collapsed] {
        let committed = built(paragraph(concat([
            vec![call("A", "a")],
            wrap(reference(kind, "b"), vec![text("b")]),
        ])));
        assert!(
            entries(&committed).contains(&(0, "unbind-reference")),
            "{:?}",
            entries(&committed)
        );
        assert_repair(committed, RepairKind::UnbindReference);
    }
}

// With unbound references, a shortcut that what normalizing removed leaves directly before a link
// becomes its text, as it would read back as the link's label (`unbind_shortcuts`).
#[test]
fn unbind_a_shortcut_before_a_link() {
    let shortcut = wrap(reference(ReferenceKind::Shortcut, "a"), vec![text("a")]);
    let committed = built(paragraph(concat([
        shortcut,
        vec![text("")],
        link(vec![text("b")]),
    ])));
    assert_eq!(
        entries(&committed),
        [
            (0, "join-text"),
            (0, "unbind-reference"),
            (0, "remove-empty-phrasing")
        ]
    );
    assert_repair(committed, RepairKind::UnbindReference);
}

#[test]
fn unbind_footnote_call() {
    let committed = built(paragraph(vec![call("N M", "n m")]));
    assert_eq!(entries(&committed), [(0, "unbind-footnote-call")]);
    assert_repair(committed, RepairKind::UnbindFootnoteCall);
    // Bound, a call in a link renders as its text too, as the parser reads no call there.
    let committed = built(two(
        paragraph(link(vec![text("a"), call("N", "n")])),
        footnote("N", "n"),
    ));
    assert_eq!(
        entries(&committed),
        [(0, "join-text"), (0, "unbind-footnote-call")]
    );
    assert_eq!(
        committed.markdown.as_deref(),
        Some("[a\\[^n\\]](http://a.b)\n\n[^n]: y\n")
    );
    assert_repair(committed, RepairKind::UnbindFootnoteCall);
    // In a heading, whose id the renderer takes from the call's text there, before the commit
    // as after it, as no link can hold the link a call renders.
    let committed = built(two(
        heading(2, link(vec![text("a"), call("N", "n")])),
        footnote("N", "n"),
    ));
    assert!(
        committed.before[1].starts_with("<h2 id=\"a[^n]\">"),
        "{}",
        committed.before[1]
    );
    assert_eq!(committed.before, committed.after);
    assert_repair(committed, RepairKind::UnbindFootnoteCall);
}

// A reference that nothing binds renders as its text, and a call in it as a call, so the call
// stays bound (`UnbindFootnoteCall` takes only calls in a link that renders as a link). No spelling
// keeps the reference around the call, as the parser reads none around one, so the writer refuses
// it, as contract 3.3 says. Without unbound references, the reference becomes its text, which is
// written. Only an edit gives either, as a call ends the link openers before it.
#[test]
fn a_call_in_a_reference_that_nothing_binds_stays_a_call() {
    for kind in [
        ReferenceKind::Shortcut,
        ReferenceKind::Collapsed,
        ReferenceKind::Full,
    ] {
        let blocks = || {
            two(
                paragraph(wrap(reference(kind, "q"), vec![text("a"), call("N", "n")])),
                footnote("N", "n"),
            )
        };
        let committed = built(blocks());
        assert_eq!(entries(&committed), [], "{:?}", kind);
        assert_eq!(committed.before, committed.after, "{:?}", kind);
        assert!(committed.after[0].starts_with("<p>[a<sup>"), "{:?}", kind);
        assert_eq!(committed.markdown, None, "{:?}", kind);
        let committed = built_with(ParseOptions::gfm(), blocks());
        assert_eq!(
            entries(&committed),
            [(0, "join-text"), (0, "unbind-reference")],
            "{:?}",
            kind
        );
        let markdown = committed.markdown.clone().expect("the reference is text");
        let read = Document::parse(markdown.as_str(), &ParseOptions::gfm()).unwrap();
        // Under the default compile options, as the source read back has line endings of its own.
        assert_eq!(rendered(&read)[0], committed.after[0], "{:?}", kind);
        assert_repair(committed, RepairKind::UnbindReference);
    }
}

// A tree, the repairs its commit reports, and the Markdown written, if any.
type Case = (
    Events,
    &'static [(usize, &'static str)],
    Option<&'static str>,
);

// Where every link around a call that a footnote definition binds is a reference that nothing
// binds, the call renders as a call wherever it is in it, and stays. A call that nothing binds
// renders as its text, and a call in a link that renders as a link renders as its text too, even
// where that link is in the reference, which the commit unwraps, or holds another reference, which
// the commit unwraps or makes text: each becomes its text, as before. So the calls that render as
// calls are the same before and after the commit.
#[test]
fn calls_around_a_reference_that_nothing_binds() {
    let q = || reference(ReferenceKind::Full, "q");
    let r = || reference(ReferenceKind::Full, "r");
    const UNWRAPPED: &[(usize, &str)] = &[
        (0, "join-text"),
        (0, "unbind-footnote-call"),
        (0, "unwrap-link-in-link"),
    ];
    // A shortcut in the link that nothing binds, which becomes text before it could be unwrapped.
    const UNBOUND: &[(usize, &str)] = &[
        (0, "join-text"),
        (0, "unbind-reference"),
        (0, "unbind-footnote-call"),
        (0, "unwrap-link-in-link"),
    ];
    let cases: [Case; 10] = [
        (
            paragraph(wrap(q(), emphasis(vec![text("a"), call("N", "n")]))),
            &[],
            None,
        ),
        (
            paragraph(concat([
                wrap(q(), emphasis(vec![text("a")])),
                link(vec![text("b"), call("N", "n")]),
            ])),
            &[(0, "join-text"), (0, "unbind-footnote-call")],
            Some("[*a*][q][b\\[^n\\]](http://a.b)\n\n[^n]: y\n"),
        ),
        (
            paragraph(wrap(q(), vec![text("a"), call("M", "m")])),
            &[(0, "join-text"), (0, "unbind-footnote-call")],
            Some("[a\\[^m\\]][q]\n\n[^n]: y\n"),
        ),
        (
            paragraph(wrap(q(), link(vec![text("x"), call("N", "n")]))),
            UNWRAPPED,
            Some("[x\\[^n\\]][q]\n\n[^n]: y\n"),
        ),
        (
            paragraph(wrap(q(), link(wrap(r(), vec![text("x"), call("N", "n")])))),
            UNWRAPPED,
            Some("[x\\[^n\\]][q]\n\n[^n]: y\n"),
        ),
        (
            paragraph(wrap(q(), wrap(r(), link(vec![text("x"), call("N", "n")])))),
            UNWRAPPED,
            Some("[x\\[^n\\]][q]\n\n[^n]: y\n"),
        ),
        (
            paragraph(wrap(
                q(),
                link(emphasis(link(vec![text("x"), call("N", "n")]))),
            )),
            UNWRAPPED,
            Some("[*x\\[^n\\]*][q]\n\n[^n]: y\n"),
        ),
        (
            paragraph(wrap(q(), wrap(r(), vec![text("x"), call("N", "n")]))),
            &[(0, "unwrap-link-in-link")],
            None,
        ),
        (
            paragraph(wrap(
                q(),
                concat([
                    vec![call("N", "n")],
                    link(wrap(
                        reference(ReferenceKind::Shortcut, "m"),
                        vec![call("N", "n")],
                    )),
                ]),
            )),
            UNBOUND,
            None,
        ),
        (
            paragraph(wrap(
                q(),
                link(concat([
                    wrap(
                        reference(ReferenceKind::Shortcut, "s"),
                        vec![text("a"), call("N", "n")],
                    ),
                    link(vec![text("b")]),
                ])),
            )),
            UNBOUND,
            Some("[\\[a\\[^n\\]\\]b][q]\n\n[^n]: y\n"),
        ),
    ];
    for (index, (blocks, expected, markdown)) in IntoIterator::into_iter(cases).enumerate() {
        let committed = built(two(blocks, footnote("N", "n")));
        assert_eq!(entries(&committed), expected, "{}", index);
        assert_eq!(committed.markdown.as_deref(), markdown, "{}", index);
        // A call renders as a call only where it stays, and where it did before.
        let calls = |html: &str| {
            html.split("<section")
                .next()
                .unwrap()
                .matches("<sup>")
                .count()
        };
        assert_eq!(
            calls(&committed.before[0]),
            calls(&committed.after[0]),
            "{}",
            index
        );
        assert_eq!(
            committed.after[0].contains("<sup>"),
            markdown.is_none(),
            "{}",
            index
        );
        if expected.contains(&(0, "unwrap-link-in-link")) {
            assert_repair(committed, RepairKind::UnwrapLinkInLink);
        } else {
            assert_eq!(committed.before, committed.after, "{}", index);
        }
    }
}

// Images, which nothing unwraps, nest without bound between a call and the link around it, which
// the commit finds by going up through them, and a call in an image's text renders as nothing
// where a definition binds it, and as its text in a link that renders as one. Under a reference
// that nothing binds, each call stays, and the writer refuses the reference; under a link, each
// becomes its text. Either way the HTML stays as it was. In the second, the commit goes up from
// the second call through the image it went through from the first.
#[test]
fn calls_under_images_in_links() {
    let q = || reference(ReferenceKind::Full, "q");
    let two_images = |inner: fn(Events) -> Events| {
        image(concat([
            image(inner(vec![call("N", "n")])),
            image(inner(vec![call("N", "n")])),
        ]))
    };
    let cases: [Case; 5] = [
        (
            paragraph(wrap(q(), image(vec![text("a"), call("N", "n")]))),
            &[],
            None,
        ),
        (paragraph(wrap(q(), two_images(|events| events))), &[], None),
        (
            paragraph(link(two_images(|events| events))),
            &[(0, "unbind-footnote-call")],
            Some("[![![\\[^n\\]](/i)![\\[^n\\]](/i)](/i)](http://a.b)\n\n[^n]: y\n"),
        ),
        (
            paragraph(wrap(q(), image(link(vec![text("x"), call("N", "n")])))),
            &[
                (0, "join-text"),
                (0, "unbind-footnote-call"),
                (0, "unwrap-link-in-link"),
            ],
            Some("[![x\\[^n\\]](/i)][q]\n\n[^n]: y\n"),
        ),
        (
            paragraph(wrap(q(), two_images(link))),
            &[(0, "unbind-footnote-call"), (0, "unwrap-link-in-link")],
            Some("[![![\\[^n\\]](/i)![\\[^n\\]](/i)](/i)][q]\n\n[^n]: y\n"),
        ),
    ];
    for (index, (blocks, expected, markdown)) in IntoIterator::into_iter(cases).enumerate() {
        let committed = built(two(blocks, footnote("N", "n")));
        assert_eq!(entries(&committed), expected, "{}", index);
        assert_eq!(committed.markdown.as_deref(), markdown, "{}", index);
        assert_eq!(committed.before, committed.after, "{}", index);
    }
}

#[test]
fn label_to_resource() {
    let label: &'static str = Box::leak(format!("a{}b", "\t".repeat(1000)).into_boxed_str());
    let link = wrap(reference(ReferenceKind::Shortcut, label), vec![text("x")]);
    let committed = built(two(paragraph(link), definition("a b")));
    assert_eq!(entries(&committed), [(0, "label-to-resource")]);
    assert_repair(committed, RepairKind::LabelToResource);
    // In a table cell, a label that no cell spells, as the parser takes the backslash out of `\|`
    // there before it reads one.
    let link = wrap(reference(ReferenceKind::Full, "a\\|b"), vec![text("x")]);
    let committed = built_with(ParseOptions::gfm(), two(table(link), definition("a\\|b")));
    assert_eq!(entries(&committed), [(0, "label-to-resource")]);
    assert_eq!(
        committed.markdown.as_deref(),
        Some("| [x](/u) |\n| --- |\n\n[a\\|b]: /u\n")
    );
    assert_repair(committed, RepairKind::LabelToResource);
    // And an image's, which asks the parser with an image's text before the label.
    let image = wrap(
        Tag::Image(Target::Reference(Box::new(Reference {
            kind: ReferenceKind::Full,
            label: Text::Literal("a\\|b"),
        }))),
        vec![text("x")],
    );
    let committed = built_with(ParseOptions::gfm(), two(table(image), definition("a\\|b")));
    assert_eq!(entries(&committed), [(0, "label-to-resource")]);
    assert_eq!(
        committed.markdown.as_deref(),
        Some("| ![x](/u) |\n| --- |\n\n[a\\|b]: /u\n")
    );
    assert_repair(committed, RepairKind::LabelToResource);
    // With footnotes but not unbound references, a bound shortcut or collapsed image whose label
    // starts with `^`, as `![^` starts no image; the definition, after another, stays.
    for kind in [ReferenceKind::Shortcut, ReferenceKind::Collapsed] {
        let image = wrap(
            Tag::Image(Target::Reference(Box::new(Reference {
                kind,
                label: Text::Literal("^a"),
            }))),
            vec![text("^a")],
        );
        let committed = built_with(
            ParseOptions::gfm(),
            two(
                paragraph(image),
                concat([definition("d"), definition("^a")]),
            ),
        );
        assert_eq!(entries(&committed), [(0, "label-to-resource")]);
        assert_eq!(
            committed.markdown.as_deref(),
            Some("![\\^a](/u)\n\n[d]: /u\n    [^a]: /u\n")
        );
        assert_repair(committed, RepairKind::LabelToResource);
    }
    // And one bound to a caret definition that is removed, under `gfm()`.
    let committed = built_with(
        ParseOptions::gfm(),
        two(
            paragraph(wrap(reference(ReferenceKind::Full, "^b"), vec![text("x")])),
            definition("^b"),
        ),
    );
    assert_eq!(
        entries(&committed),
        [(0, "label-to-resource"), (0, "remove-caret-definition")]
    );
    assert_eq!(committed.markdown.as_deref(), Some("[x](/u)\n"));
    assert_repair(committed, RepairKind::LabelToResource);
}

#[test]
fn reshape_label() {
    let link = wrap(reference(ReferenceKind::Full, "a\n# b"), vec![text("x")]);
    let committed = built(two(paragraph(link), definition("a # b")));
    assert_eq!(entries(&committed), [(0, "reshape-label")]);
    assert_eq!(
        committed.markdown.as_deref(),
        Some("[x][a\n    # b]\n\n[a # b]: /u\n")
    );
    assert_repair(committed, RepairKind::ReshapeLabel);
}

// Outside a link, a bound call's label renders nothing, so reshaping it is transparent.
#[test]
fn reshape_label_of_a_bound_call() {
    let committed = built(two(
        paragraph(vec![text("a"), call("```", "\n ```")]),
        footnote("```", "```"),
    ));
    assert_eq!(entries(&committed), [(0, "reshape-label")]);
    assert_repair(committed, RepairKind::ReshapeLabel);
}

// A reference or call that nothing binds renders its label as text, and on one line, in an ATX
// heading of rank 3 or more or a table cell, a label that holds a line ending has each of its runs
// of whitespace made one space, where the text it renders as keeps a run that holds none. In a
// link, a call renders as its text too, which the commit makes it, before its label is read, so
// that text keeps the label as it renders (`UnbindFootnoteCall`), decided by the maintainer on
// 2026-12-30.
#[test]
fn reshape_rendered_label() {
    let committed = built(two(
        heading(3, link(vec![text("a"), call("X", "  x\n")])),
        footnote("X", "x"),
    ));
    assert_eq!(
        entries(&committed),
        [(0, "join-text"), (0, "unbind-footnote-call")]
    );
    assert!(committed.before[0].contains("a[^  x ]</a>"));
    assert_repair(committed, RepairKind::UnbindFootnoteCall);
    // Unbound, a call renders its label in a heading, and in an image's alternative text, and so
    // does a full reference.
    let image = Tag::Image(Target::Resource {
        destination: Text::Literal("/i"),
        title: None,
    });
    for blocks in [
        heading(3, vec![text("a"), call("X", "  x\n")]),
        heading(3, wrap(image, vec![text("a"), call("X", "  x\n")])),
        heading(
            3,
            wrap(reference(ReferenceKind::Full, "a\tb\nc"), vec![text("x")]),
        ),
    ] {
        let committed = built(blocks);
        assert_eq!(entries(&committed), [(0, "reshape-rendered-label")]);
        assert_repair(committed, RepairKind::ReshapeRenderedLabel);
    }
}

#[test]
fn remove_empty_phrasing() {
    let committed = built(paragraph(vec![text(""), html(""), code("a", None)]));
    assert_eq!(entries(&committed), [(0, "remove-empty-phrasing")]);
    assert_repair(committed, RepairKind::RemoveEmptyPhrasing);
}

// The renderer writes a space after a task's checkbox before what comes first, but before text that
// starts with a line ending.
#[test]
fn remove_empty_phrasing_in_task() {
    let committed = built(task(paragraph(vec![html(""), text("\na")])));
    assert_eq!(entries(&committed), [(0, "remove-empty-phrasing-in-task")]);
    assert_repair(committed, RepairKind::RemoveEmptyPhrasingInTask);
}

#[test]
fn join_code() {
    let committed = built(paragraph(vec![code("a", None), code("b", None)]));
    assert_eq!(entries(&committed), [(0, "join-code")]);
    assert_repair(committed, RepairKind::JoinCode);
}

// Text after a hard break that starts with a line ending is content, written `&#xA;` there, so
// only the text is joined.
#[test]
fn text_after_a_hard_break_is_joined_only() {
    let committed = built(paragraph(vec![text("a"), hard(), text("\n"), text("b")]));
    assert_eq!(entries(&committed), [(0, "join-text")]);
    assert_eq!(committed.markdown.as_deref(), Some("a\\\n&#xA;b\n"));
    assert_repair(committed, RepairKind::JoinText);
}

#[test]
fn merge_attention() {
    let committed = built(paragraph(concat([
        emphasis(vec![code("a", None)]),
        emphasis(vec![text("b")]),
    ])));
    assert_eq!(entries(&committed), [(0, "merge-attention")]);
    assert_repair(committed, RepairKind::MergeAttention);
}

#[test]
fn unwrap_nested_attention() {
    let committed = built(paragraph(emphasis(emphasis(vec![text("a")]))));
    assert_eq!(entries(&committed), [(0, "unwrap-nested-attention")]);
    assert_repair(committed, RepairKind::UnwrapNestedAttention);
}

#[test]
fn unwrap_link_in_link() {
    let committed = built(paragraph(link(link(vec![text("a")]))));
    assert_eq!(entries(&committed), [(0, "unwrap-link-in-link")]);
    assert_repair(committed, RepairKind::UnwrapLinkInLink);
}

// Out of the start of attention, and out of the end of attention that is last, or that something
// other than attention follows.
#[test]
fn move_whitespace_out_of_attention() {
    for phrasing in [
        concat([vec![code("a", None)], emphasis(vec![text(" b")])]),
        concat([vec![code("a", None)], emphasis(vec![text("b ")])]),
        concat([emphasis(vec![text("b ")]), vec![code("a", None)]]),
    ] {
        let committed = built(paragraph(phrasing));
        assert_eq!(
            entries(&committed),
            [(0, "move-whitespace-out-of-attention")]
        );
        assert_repair(committed, RepairKind::MoveWhitespaceOutOfAttention);
    }
}

// A hard break at the end, alone or after another; a line ending in text is content, which stays.
#[test]
fn trim_breaks() {
    for phrasing in [vec![text("a"), hard()], vec![text("a"), hard(), hard()]] {
        let committed = built(paragraph(phrasing));
        assert_eq!(entries(&committed), [(0, "trim-breaks")]);
        assert_repair(committed, RepairKind::TrimBreaks);
    }
}

#[test]
fn remove_empty_attention() {
    let committed = built(paragraph(concat([vec![text("a")], emphasis(vec![])])));
    assert_eq!(entries(&committed), [(0, "remove-empty-attention")]);
    assert_repair(committed, RepairKind::RemoveEmptyAttention);
}

#[test]
fn remove_empty_code() {
    let committed = built(paragraph(vec![text("a"), code("", None)]));
    assert_eq!(entries(&committed), [(0, "remove-empty-code")]);
    assert_repair(committed, RepairKind::RemoveEmptyCode);
}

#[test]
fn remove_empty_paragraph() {
    let committed = built(two(paragraph(vec![]), paragraph(vec![text("b")])));
    assert_eq!(entries(&committed), [(0, "remove-empty-paragraph")]);
    assert_repair(committed, RepairKind::RemoveEmptyParagraph);
}

#[test]
fn remove_empty_list() {
    let committed = built(two(list(true, None, vec![]), paragraph(vec![text("b")])));
    assert_eq!(entries(&committed), [(0, "remove-empty-list")]);
    assert_repair(committed, RepairKind::RemoveEmptyList);
}

#[test]
fn remove_empty_table() {
    let table = wrap(
        Tag::Table {
            alignments: Box::new([]),
        },
        vec![],
    );
    let committed = built(two(table, paragraph(vec![text("b")])));
    assert_eq!(entries(&committed), [(0, "remove-empty-table")]);
    assert_repair(committed, RepairKind::RemoveEmptyTable);
}

#[test]
fn remove_leading_empty_items() {
    let inner = list(true, None, vec![vec![], paragraph(vec![text("a")])]);
    let committed = built(list(
        true,
        None,
        vec![concat([paragraph(vec![text("p")]), inner])],
    ));
    assert_eq!(entries(&committed), [(0, "remove-leading-empty-items")]);
    assert_repair(committed, RepairKind::RemoveLeadingEmptyItems);
    // An item of a caret definition alone is empty once the definition goes, which goes with it.
    let inner = list(
        true,
        None,
        vec![definition("^b"), paragraph(vec![text("a")])],
    );
    let committed = built(list(
        true,
        None,
        vec![concat([paragraph(vec![text("p")]), inner])],
    ));
    assert_eq!(
        entries(&committed),
        [
            (0, "remove-caret-definition"),
            (0, "remove-leading-empty-items")
        ]
    );
    assert_eq!(committed.markdown.as_deref(), Some("- p\n  - a\n"));
}

#[test]
fn shape_table() {
    let row = wrap(Tag::TableRow, wrap(Tag::TableCell, vec![text("a")]));
    let table = wrap(
        Tag::Table {
            alignments: Box::new([AlignKind::None]),
        },
        wrap(Tag::TableBody, row),
    );
    let committed = built(table);
    assert_eq!(entries(&committed), [(0, "shape-table")]);
    assert_repair(committed, RepairKind::ShapeTable);
}

// A table of one row of a cell of `first` and one of `second`, in its head.
fn table2(first: Events, second: Events) -> Events {
    let cells = concat([wrap(Tag::TableCell, first), wrap(Tag::TableCell, second)]);
    let mut row = wrap(Tag::TableRow, cells);
    row.push(separator());
    wrap(
        Tag::Table {
            alignments: Box::new([AlignKind::None, AlignKind::None]),
        },
        wrap(Tag::TableHead, row),
    )
}

fn image(children: Events) -> Events {
    wrap(
        Tag::Image(Target::Resource {
            destination: Text::Literal("/i"),
            title: None,
        }),
        children,
    )
}

fn html_block(value: &'static str) -> Result<Event<'static>, StreamError> {
    kind(EventKind::Html {
        value: Text::Literal(value),
        block: true,
    })
}

// A line ending in text in a table cell or a heading of level 3 to 6, which are one line, is
// written `&#xA;`, so the text is only joined; one in an image there renders as a space in the
// alternative text, as anywhere, and the heading's anchor reads it as a line ending, dropping one
// that ends the heading's text.
#[test]
fn a_line_ending_in_text_on_one_line_is_only_joined() {
    for (blocks, written) in [
        (
            table(vec![text("a"), text("\n"), text("b")]),
            "| a&#xA;b |\n| --- |\n",
        ),
        (
            heading(4, vec![text("a"), text("\n"), text("b")]),
            "#### a&#xA;b\n",
        ),
        (
            table(image(vec![text("a"), text("\n"), text("b")])),
            "| ![a&#xA;b](/i) |\n| --- |\n",
        ),
    ] {
        let committed = built(blocks);
        assert_eq!(entries(&committed), [(0, "join-text")]);
        assert_eq!(committed.markdown.as_deref(), Some(written));
        assert_repair(committed, RepairKind::JoinText);
    }
    // The anchor in HTML rendered with heading IDs, as the second of `options` is.
    let anchor = |html: &str| html.split('"').nth(1).unwrap().to_owned();
    for (children, written, id) in [
        (
            vec![text("a"), text("\n"), text("b")],
            "### ![a&#xA;b](/i)\n",
            "a-b",
        ),
        (vec![text("a"), text("\n")], "### ![a&#xA;](/i)\n", "a"),
    ] {
        let committed = built(heading(3, image(children)));
        assert_eq!(entries(&committed), [(0, "join-text")]);
        assert_eq!(committed.markdown.as_deref(), Some(written));
        assert_eq!(anchor(&committed.before[1]), id);
        assert_eq!(anchor(&committed.after[1]), id);
    }
}

// A hard break there becomes text of a line ending too, which renders as one rather than as
// `<br />`, and in an image a line ending as well, which renders as the space the hard break did
// in the alternative text, so there the structural repair leaves the HTML as it was.
#[test]
fn hard_break_to_text() {
    for (blocks, written) in [
        (
            table(vec![text("a"), hard(), text("b")]),
            "| a&#xA;b |\n| --- |\n",
        ),
        (
            heading(6, vec![text("a"), hard(), text("b")]),
            "###### a&#xA;b\n",
        ),
        (
            table(emphasis(vec![text("a"), hard(), text("b")])),
            "| *a&#xA;b* |\n| --- |\n",
        ),
    ] {
        let committed = built(blocks);
        assert_eq!(
            entries(&committed),
            [(0, "join-text"), (0, "hard-break-to-text")]
        );
        assert_eq!(committed.markdown.as_deref(), Some(written));
        assert_repair(committed, RepairKind::HardBreakToText);
    }
    let committed = built(table(image(vec![text("a"), hard(), text("b")])));
    assert_eq!(
        entries(&committed),
        [(0, "join-text"), (0, "hard-break-to-text")]
    );
    assert_eq!(
        committed.markdown.as_deref(),
        Some("| ![a&#xA;b](/i) |\n| --- |\n")
    );
    assert_eq!(committed.before, committed.after);
}

// Inline code in a cell with a `|` after an odd number of backslashes, which the parser takes the
// backslash out of first, gets a space before that `|`.
#[test]
fn space_cell_code_pipe() {
    let committed = built(table(vec![code("a\\|b", None)]));
    assert_eq!(entries(&committed), [(0, "space-cell-code-pipe")]);
    assert_eq!(
        committed.markdown.as_deref(),
        Some("| `a\\ \\|b` |\n| --- |\n")
    );
    assert_repair(committed, RepairKind::SpaceCellCodePipe);
    // A `|` after no backslash, which the writer escapes as code in a cell is, keeps its place.
    let committed = built(table(vec![code("x|a\\|b", None)]));
    assert_eq!(entries(&committed), [(0, "space-cell-code-pipe")]);
    assert_eq!(
        committed.markdown.as_deref(),
        Some("| `x\\|a\\ \\|b` |\n| --- |\n")
    );
}

// Inline HTML in a cell with a line ending, or such a `|`, is respelled: in an attribute value,
// quoted or not, with character references, and elsewhere with a space; and in a heading of level
// 3 to 6, which is one line too, its line endings so, where the writer wrote them as they were, so
// that they read back as other blocks.
#[test]
fn respell_inline_html() {
    for (blocks, written) in [
        (
            table(vec![html("<a b=\"x\ny\">")]),
            "| <a b=\"x&#xA;y\"> |\n| --- |\n",
        ),
        (table(vec![html("<a\nb>")]), "| <a b> |\n| --- |\n"),
        (
            table(vec![html("<!-- \\| -->")]),
            "| <!-- \\ \\| --> |\n| --- |\n",
        ),
        (
            table(vec![html("<i a=\"\\|\">")]),
            "| <i a=\"\\&#x7C;\"> |\n| --- |\n",
        ),
        (
            table(vec![html("<i a=\\|>")]),
            "| <i a=\\&#x7C;> |\n| --- |\n",
        ),
        (
            heading(3, vec![text("x "), html("<a\nb>")]),
            "### x <a b>\n",
        ),
        (
            heading(5, vec![text("x "), html("<a b='\n'>")]),
            "##### x <a b='&#xA;'>\n",
        ),
    ] {
        let value = format!("{:?}", blocks);
        let committed = built(blocks);
        assert_eq!(
            entries(&committed),
            [(0, "respell-inline-html")],
            "{}",
            value
        );
        assert_eq!(committed.markdown.as_deref(), Some(written), "{}", value);
        assert_repair(committed, RepairKind::RespellInlineHtml);
    }
    // A `|` is nothing to a heading.
    let committed = built(heading(4, vec![text("x "), html("<a b=\"\\|\">")]));
    assert_eq!(entries(&committed), []);
    assert_eq!(
        committed.markdown.as_deref(),
        Some("#### x <a b=\"\\|\">\n")
    );
}

// A cell after its row's first that starts with line tabulations, which the pipe before it takes
// as whitespace, loses them.
#[test]
fn drop_cell_line_tabulations() {
    let committed = built(table2(vec![text("a")], vec![text("\u{b}\u{b}b")]));
    assert_eq!(entries(&committed), [(0, "drop-cell-line-tabulations")]);
    assert_eq!(
        committed.markdown.as_deref(),
        Some("| a | b |\n| --- | --- |\n")
    );
    assert_repair(committed, RepairKind::DropCellLineTabulations);
    // A cell of them alone is left empty, and those at the start of attention move out of it
    // first.
    let committed = built(table2(vec![text("a")], vec![text("\u{b}")]));
    assert_eq!(entries(&committed), [(0, "drop-cell-line-tabulations")]);
    assert_eq!(
        committed.markdown.as_deref(),
        Some("| a |  |\n| --- | --- |\n")
    );
    let committed = built(table2(vec![text("a")], emphasis(vec![text("\u{b}b")])));
    assert_eq!(
        entries(&committed),
        [
            (0, "drop-cell-line-tabulations"),
            (0, "move-whitespace-out-of-attention")
        ]
    );
    assert_eq!(
        committed.markdown.as_deref(),
        Some("| a | *b* |\n| --- | --- |\n")
    );
    // A cell that its children's normalization leaves empty, as the trim of its hard breaks, has
    // none to drop.
    let committed = built(table2(vec![text("a")], vec![hard()]));
    assert_eq!(entries(&committed), [(0, "trim-breaks")]);
    assert_eq!(
        committed.markdown.as_deref(),
        Some("| a |  |\n| --- | --- |\n")
    );
}

// A definition whose label starts with `^`, with no definition before it, reads back as a
// footnote definition, so it is removed, which renders nothing.
#[test]
fn remove_caret_definition() {
    let committed = built(two(paragraph(vec![text("a")]), definition("^b")));
    assert_eq!(entries(&committed), [(0, "remove-caret-definition")]);
    assert_eq!(committed.markdown.as_deref(), Some("a\n"));
    assert_repair(committed, RepairKind::RemoveCaretDefinition);
    // A reference that nothing binds, which the walk for references bound to the removed
    // definition meets, stays.
    let committed = built(two(
        paragraph(wrap(
            reference(ReferenceKind::Shortcut, "c"),
            vec![text("c")],
        )),
        definition("^b"),
    ));
    assert_eq!(entries(&committed), [(0, "remove-caret-definition")]);
    assert_eq!(committed.markdown.as_deref(), Some("[c]\n"));
    // Bound, a reference to it first becomes a resource to its destination; the removed
    // definition names the last block, as none follows it. Only without
    // `ParseOptions::unbound_references` can a full reference have the label `^b`, which with it
    // the parser reads as a footnote call after a `]`, so the builder refuses it there (#12).
    let options = ParseOptions {
        unbound_references: false,
        ..ParseOptions::default()
    };
    let committed = built_with(
        options,
        two(
            paragraph(wrap(reference(ReferenceKind::Full, "^b"), vec![text("x")])),
            definition("^b"),
        ),
    );
    assert_eq!(
        entries(&committed),
        [(0, "label-to-resource"), (0, "remove-caret-definition")]
    );
    assert_eq!(committed.markdown.as_deref(), Some("[x](/u)\n"));
    assert_repair(committed, RepairKind::RemoveCaretDefinition);
}

// Under `ParseOptions::html_block_blank_lines`, an HTML block of kind 6 or 7 that one directly
// after it continues over the blank line between them is joined with it.
#[test]
fn join_html_blocks() {
    let committed = built(two(vec![html_block("<div>")], vec![html_block("<p>")]));
    assert_eq!(entries(&committed), [(0, "join-html-blocks")]);
    assert_eq!(committed.markdown.as_deref(), Some("<div>\n<p>\n"));
    assert_repair(committed, RepairKind::JoinHtmlBlocks);
}

// Where no separator, or more than one, or one of CRLF, lay between them, removing them changes
// the line endings between them in the HTML, which is reported with the separators, structural.
#[test]
fn join_html_blocks_over_other_separators() {
    let crlf = kind(EventKind::Separator {
        value: Text::Literal("\r\n"),
        conditional: false,
    });
    for between in [vec![], vec![separator(), separator()], vec![crlf]] {
        let count = between.len();
        let committed = built(concat([
            vec![html_block("<div>")],
            between,
            vec![html_block("<p>")],
        ]));
        assert_eq!(
            entries(&committed),
            [(0, "join-html-blocks"), (0, "separators")],
            "{}",
            count
        );
        assert_eq!(committed.markdown.as_deref(), Some("<div>\n<p>\n"));
        assert_repair(committed, RepairKind::Separators);
    }
    // Detaching a block from between them leaves two, as a commit then joins them over.
    let mut report = Report::new();
    let document = Document::parse("<div>\n\nx\n\n<p>\n", &ParseOptions::default())
        .unwrap()
        .edit(MarkdownOptions::default(), |mut editor| {
            let paragraph = editor.view().root().children().nth(2).unwrap().id();
            editor.detach(paragraph).unwrap();
            editor.commit_into(&mut report)
        });
    assert!(!report.transparent());
    assert_eq!(
        base_markdown::to_markdown(&document).unwrap(),
        "<div>\n<p>\n"
    );
}

// A block whose first line would read as an HTML block, or a definition, gets a leading space.
#[test]
fn first_line_reads_as_block() {
    for (blocks, written) in [
        (
            paragraph(vec![html("<div>"), text(" a")]),
            "&#x20;<div> a\n",
        ),
        (
            paragraph(link(vec![html("<!--]:x\n-->")])),
            "&#x20;[<!--]:x\n-->](http://a.b)\n",
        ),
        // A heading of level 1 with a hard break is written setext, so its first line is the
        // block's.
        (
            heading(1, vec![html("<div>"), hard(), text("a")]),
            "&#x20;<div>\\\na\n=\n",
        ),
        // An inline document is written as a paragraph's content.
        (vec![html("<div>"), text(" a")], "&#x20;<div> a\n"),
    ] {
        let committed = built(blocks);
        assert_eq!(
            entries(&committed),
            [(0, "first-line-reads-as-block")],
            "{:?}",
            committed.markdown
        );
        assert_eq!(committed.markdown.as_deref(), Some(written));
        assert_repair(committed, RepairKind::FirstLineReadsAsBlock);
    }
    // One with a line ending in text is written ATX after HTML that would start a block, which
    // writes it `&#xA;`, so it needs no space.
    let committed = built(heading(1, vec![html("<div>"), text("\na")]));
    assert_eq!(entries(&committed), []);
    assert_eq!(committed.markdown.as_deref(), Some("# <div>&#xA;a\n"));
}

#[test]
fn close_html_block() {
    let html = kind(EventKind::Html {
        value: Text::Literal("<pre>"),
        block: true,
    });
    let committed = built(two(vec![html], paragraph(vec![text("b")])));
    assert_eq!(entries(&committed), [(0, "close-html-block")]);
    assert_repair(committed, RepairKind::CloseHtmlBlock);
}

#[test]
fn close_fence() {
    let code = kind(EventKind::CodeBlock {
        value: Text::Literal("a\n"),
        info: None,
        fence: Some(CodeFence {
            character: '`',
            length: 3,
            indent: 0,
        }),
        unclosed: true,
    });
    let committed = built(two(vec![code], paragraph(vec![text("b")])));
    assert_eq!(entries(&committed), [(0, "close-fence")]);
    assert_repair(committed, RepairKind::CloseFence);
}

#[test]
fn renumber_list() {
    let inner = list(true, Some(3), vec![paragraph(vec![text("a")])]);
    let committed = built(list(
        true,
        None,
        vec![concat([paragraph(vec![text("p")]), inner])],
    ));
    assert_eq!(entries(&committed), [(0, "renumber-list")]);
    assert_repair(committed, RepairKind::RenumberList);
}

#[test]
fn list_tightness() {
    let committed = built(list(false, None, vec![paragraph(vec![text("a")])]));
    assert_eq!(entries(&committed), [(0, "list-tightness")]);
    assert_repair(committed, RepairKind::ListTightness);
}

// The count of separators at a place, and a separator's form.
#[test]
fn separators() {
    let committed = built(concat([
        paragraph(vec![text("a")]),
        vec![separator(), separator()],
        paragraph(vec![text("b")]),
    ]));
    assert_eq!(entries(&committed), [(1, "separators")]);
    let committed = built(concat([
        vec![separator(), separator()],
        paragraph(vec![text("a")]),
        paragraph(vec![text("b")]),
    ]));
    assert_eq!(entries(&committed), [(0, "separators"), (1, "separators")]);
    assert_repair(committed, RepairKind::Separators);
    let conditional = kind(EventKind::Separator {
        value: Text::Literal("\n"),
        conditional: true,
    });
    let committed = built(concat([
        paragraph(vec![text("a")]),
        vec![conditional],
        paragraph(vec![text("b")]),
    ]));
    assert_eq!(entries(&committed), [(1, "separators")]);
}

// A table that ends an item of a list that normalizing makes loose gets the separator after it
// that the parser puts there (`settle_chains`).
#[test]
fn separators_after_a_table_that_ends_an_item() {
    let committed = built(list(
        true,
        None,
        vec![
            table(vec![text("a")]),
            concat([
                paragraph(vec![text("p")]),
                vec![separator()],
                paragraph(vec![text("q")]),
            ]),
        ],
    ));
    assert_eq!(
        entries(&committed),
        [(0, "item-spread"), (0, "list-tightness"), (0, "separators")]
    );
    assert_repair(committed, RepairKind::Separators);
}

// And loses it where normalizing makes the list tight: here detaching the item after the table
// leaves the inner list tight, so no blank line follows the table before the next item.
#[test]
fn separators_after_a_table_that_ends_an_item_of_a_list_made_tight() {
    let source = "- - | a |\n    | - |\n\n  - x\n- b\n";
    let document = Document::parse(source, &ParseOptions::gfm()).unwrap();
    let mut report = Report::new();
    let mut before = Vec::new();
    let document = document.edit(MarkdownOptions::default(), |mut editor| {
        let x = editor
            .descendants(editor.root_id())
            .filter(|&id| {
                matches!(
                    editor.node(id).unwrap().kind(),
                    EventKind::Start(Tag::Item { .. })
                )
            })
            .nth(2)
            .unwrap();
        editor.detach(x).unwrap();
        before = rendered(&editor.view());
        editor.commit_into(&mut report)
    });
    let kinds: Vec<_> = report.entries().iter().map(|entry| entry.kind()).collect();
    assert!(kinds.contains(&RepairKind::Separators), "{:?}", kinds);
    // Structural, it changes no HTML here, as the item's spacing is its list's.
    assert_eq!(before, rendered(&document));
    assert_eq!(
        base_markdown::to_markdown(&document).unwrap(),
        "- - | a |\n    | --- |\n- b\n"
    );
}

// Each entry names the top-level block of the committed document that its repairs were made in,
// one entry for each block and kind: a removed block by the block after it, or the last.
#[test]
fn entries_name_top_level_blocks_of_the_committed_document() {
    let committed = built(concat([
        paragraph(vec![text("a"), text("b")]),
        vec![separator()],
        paragraph(vec![]),
        vec![separator()],
        paragraph(vec![text("c")]),
        vec![separator()],
        paragraph(concat([
            emphasis(vec![text("d")]),
            emphasis(vec![text("e")]),
        ])),
        vec![separator()],
        paragraph(vec![]),
    ]));
    assert_eq!(committed.markdown.as_deref(), Some("ab\n\nc\n\n*de*\n"));
    assert_eq!(
        entries(&committed),
        [
            (0, "join-text"),
            (1, "remove-empty-paragraph"),
            (2, "join-text"),
            (2, "merge-attention"),
            (2, "remove-empty-paragraph"),
        ]
    );
    // A document left with no block has only block 0.
    let committed = built(paragraph(vec![text("")]));
    assert_eq!(
        entries(&committed),
        [(0, "remove-empty-phrasing"), (0, "remove-empty-paragraph")]
    );
}

// An inline document, whose root holds phrasing, has only block 0.
#[test]
fn an_inline_document_has_one_block() {
    let committed = built(vec![text("a"), text("b"), code("c", None), code("d", None)]);
    assert_eq!(entries(&committed), [(0, "join-text"), (0, "join-code")]);
}

// A commit that does not normalize leaves the report empty, a reused one too, as a commit after
// `Editor::normalize` with no edit since does, and a plain commit leaves the same document as a
// reporting one.
#[test]
fn reports_are_reused_and_change_nothing() {
    let mut report = Report::new();
    let source = "a\n\n*b* *c*\n";
    let edited = |report: Option<&mut Report>| {
        Document::parse(source, &ParseOptions::default())
            .unwrap()
            .edit(MarkdownOptions::default(), |mut editor| {
                let paragraph = editor.view().root().children().nth(2).unwrap();
                let space = paragraph.children().nth(1).unwrap().id();
                editor.detach(space).unwrap();
                match report {
                    Some(report) => editor.commit_into(report),
                    None => editor.commit(),
                }
            })
    };
    let reported = edited(Some(&mut report));
    assert_eq!(
        report
            .entries()
            .iter()
            .map(|entry| (entry.block(), entry.kind()))
            .collect::<Vec<_>>(),
        [(1, RepairKind::JoinText), (1, RepairKind::MergeAttention)]
    );
    let plain = edited(None);
    assert_eq!(format!("{reported:?}"), format!("{plain:?}"));
    assert_eq!(base_markdown::to_markdown(&plain).unwrap(), "a\n\n*bc*\n");
    // No edit: nothing to normalize, and the report reused is emptied.
    let unedited = reported.edit(MarkdownOptions::default(), |editor| {
        editor.commit_into(&mut report)
    });
    assert!(report.is_empty());
    // An edit that leaves nothing to repair: the commit normalizes, and reports nothing.
    let unedited = unedited.edit(MarkdownOptions::default(), |mut editor| {
        let paragraph = editor.view().root().first_child().unwrap();
        let text = paragraph.first_child().unwrap().id();
        editor.set_text(text, "z").unwrap();
        editor.commit_into(&mut report)
    });
    assert!(report.is_empty());
    assert_eq!(
        base_markdown::to_markdown(&unedited).unwrap(),
        "z\n\n*bc*\n"
    );
    // After `Editor::normalize`, the commit has nothing left to repair.
    let _ = unedited.edit(MarkdownOptions::default(), |mut editor| {
        let paragraph = editor.view().root().first_child().unwrap().id();
        editor
            .append_child(paragraph, EventKind::Text(Text::Literal("x")))
            .unwrap();
        editor.normalize();
        editor.commit_into(&mut report)
    });
    assert!(report.is_empty());
}
