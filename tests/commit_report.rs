// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! The report of a commit's repairs (`Editor::commit_into`): a test for each kind of repair, that
//! applies it, and checks its class, a transparent kind's commit rendering as before and a
//! structural kind's here not, and the positions its entries give.

#[path = "helpers/document_normalize.rs"]
mod helpers;
mod support;
use helpers::{
    attention, build_root_with, code, concat, emphasis, event, hard, html, link, paragraph,
    separator, soft, text,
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
    // What it writes, unless it has no spelling, which a footnote call in a link has until part 3.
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
}

#[test]
fn label_to_resource() {
    let label: &'static str = Box::leak(format!("a{}b", "\t".repeat(1000)).into_boxed_str());
    let link = wrap(reference(ReferenceKind::Shortcut, label), vec![text("x")]);
    let committed = built(two(paragraph(link), definition("a b")));
    assert_eq!(entries(&committed), [(0, "label-to-resource")]);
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

// In a link, a call renders its label as text, as does a reference or call that nothing binds, and
// on one line, in an ATX heading of rank 3 or more or a table cell, a label that holds a line
// ending has each of its runs of whitespace made one space, where the text it renders as keeps a
// run that holds none.
#[test]
fn reshape_rendered_label() {
    let committed = built(two(
        heading(3, link(vec![text("a"), call("X", "  x\n")])),
        footnote("X", "x"),
    ));
    assert_eq!(entries(&committed), [(0, "reshape-rendered-label")]);
    assert!(committed.before[0].contains("a[^  x ]</a>"));
    assert!(committed.after[0].contains("a[^ x ]</a>"));
    assert_repair(committed, RepairKind::ReshapeRenderedLabel);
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

// The renderer writes a space after a task's checkbox before what comes first, but before a soft
// break.
#[test]
fn remove_empty_phrasing_in_task() {
    let committed = built(task(paragraph(vec![text(""), soft(), text("a")])));
    assert_eq!(entries(&committed), [(0, "remove-empty-phrasing-in-task")]);
    assert_repair(committed, RepairKind::RemoveEmptyPhrasingInTask);
}

#[test]
fn join_code() {
    let committed = built(paragraph(vec![code("a", None), code("b", None)]));
    assert_eq!(entries(&committed), [(0, "join-code")]);
    assert_repair(committed, RepairKind::JoinCode);
}

#[test]
fn join_breaks() {
    let committed = built(paragraph(vec![text("a"), hard(), soft(), text("b")]));
    assert_eq!(entries(&committed), [(0, "join-breaks")]);
    assert_repair(committed, RepairKind::JoinBreaks);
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

// At the end, and a soft break at the start.
#[test]
fn trim_breaks() {
    for phrasing in [vec![text("a"), hard()], vec![soft(), text("a")]] {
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
