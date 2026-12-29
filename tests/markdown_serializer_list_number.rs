// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! CommonMark limits an ordered list marker to 9 digits, so a list's start has at most 9, as the
//! parser stores it, and a longer one is an invalid value (#155, #496). An item's number is its
//! syntax, which the writer copies: the first item's is the list's start, and a later item's the
//! number its source writes, or that an edit or the builder gives it, one more than the item
//! before it but never past 9 digits, as only the first item's number is the list's start (#496,
//! #595, #634).

mod support;
use base_markdown::{
    markdown::Options,
    stream::{EventKind, Tag, Text as EventText},
    Committed, Document, NodeId, NodeRef, ParseOptions,
};
use pretty_assertions::assert_eq;
use support::fixture::{to_markdown, to_markdown_node};
use support::fixture::{to_markdown as to, List, ListItem, Node, Paragraph, Text};
use support::session::Read;

fn item(value: &str) -> Node {
    Node::ListItem(ListItem {
        children: vec![Node::Paragraph(Paragraph {
            children: vec![Node::Text(Text {
                value: value.into(),
                position: None,
            })],
            position: None,
        })],
        position: None,
        spread: false,
        checked: None,
    })
}

fn ordered(start: u32, values: &[&str]) -> Node {
    Node::List(List {
        children: values.iter().map(|value| item(value)).collect(),
        position: None,
        ordered: true,
        start: Some(start),
        spread: false,
    })
}

/// A start of more than 9 digits, which the parser never stores, is an invalid value wherever a
/// value is checked: editing, and building or rendering from events.
#[test]
fn a_start_of_ten_digits_is_an_invalid_value() {
    let list = |start| {
        EventKind::Start(Tag::List {
            start: Some(start),
            tight: true,
        })
    };
    let document = Document::parse("1. a\n", &ParseOptions::default()).unwrap();
    document.edit(Options::default(), |mut editor| {
        let id = editor.children(editor.root_id()).next().unwrap();
        for start in [1_000_000_000, u32::MAX] {
            assert!(matches!(
                editor.set_kind(id, list(start)),
                Err(base_markdown::stream::StreamError::InvalidValue)
            ));
        }
        editor.set_kind(id, list(999_999_999)).unwrap();
    });
    let event = |kind| base_markdown::stream::Event { kind, span: 0..0 };
    for (start, valid) in [(999_999_999, true), (1_000_000_000, false)] {
        let events = vec![
            event(EventKind::Start(Tag::Document {
                line_ending: None,
                frontmatter: None,
            })),
            event(list(start)),
            event(EventKind::End(base_markdown::stream::TagKind::List)),
            event(EventKind::End(base_markdown::stream::TagKind::Document)),
        ];
        let mut html = String::new();
        let rendered = base_markdown::render_events(
            "",
            events.clone().into_iter().map(Ok),
            &Default::default(),
            &mut html,
        );
        assert_eq!(rendered.is_ok(), valid, "{start}");
        let mut builder = base_markdown::DocumentBuilder::new();
        let built = builder
            .consume(&mut events.into_iter().map(Ok), usize::MAX)
            .and_then(|_| {
                let options = base_markdown::MarkdownOptions::default();
                builder.finish(String::new(), options, |_| ())
            });
        assert_eq!(built.is_ok(), valid, "{start}");
    }
}

#[test]
fn start_with_nine_digits_is_written() {
    assert_eq!(to(&ordered(999_999_999, &["a"])).unwrap(), "999999999. a\n");
    assert_eq!(to(&ordered(0, &["a", "b"])).unwrap(), "0. a\n1. b\n");
}

#[test]
fn a_built_item_numbered_past_nine_digits_keeps_the_last_number_that_fits() {
    assert_eq!(
        to(&ordered(999_999_999, &["a", "b"])).unwrap(),
        "999999999. a\n999999999. b\n"
    );
    let written = to(&ordered(999_999_990, &["a"; 12])).unwrap();
    let lines: Vec<&str> = written.lines().collect();
    assert_eq!(lines[9..], ["999999999. a"; 3]);
}

#[test]
fn empty_list_is_written() {
    assert_eq!(to(&ordered(999_999_999, &[])).unwrap(), "");
}

#[test]
fn non_item_child_is_rejected() {
    let document = ordered(1, &["a"]).document();
    document.edit(Options::default(), |mut editor| {
        let (list, _) = built_items(&editor);
        assert!(matches!(
            editor.append_child(list, EventKind::Rule),
            Err(base_markdown::stream::StreamError::InvalidNesting)
        ));
    });
}

fn parse(source: &str) -> Document<&str> {
    support::normalized(Document::parse(source, &ParseOptions::default()).unwrap())
}

fn list_kind(start: Option<u32>) -> EventKind<'static> {
    EventKind::Start(Tag::List { start, tight: true })
}

/// A list that `set_kind` makes ordered is written with its start on every item, as its items
/// have no number, which reads back as the same list (#634).
#[test]
fn a_list_made_ordered_is_written_with_its_start_on_every_item() {
    for (start, expected) in [(1, "1. a\n1. b\n1. c\n"), (5, "5. a\n5. b\n5. c\n")] {
        let document = parse("- a\n- b\n- c\n");
        let document = document.edit(Options::default(), |mut editor| {
            let list = editor.children(editor.root_id()).next().unwrap();
            editor.set_kind(list, list_kind(Some(start))).unwrap();
            editor.commit()
        });
        let written = to_markdown(&document).unwrap();
        assert_eq!(written, expected);
        assert_eq!(items(&parse(&written)).len(), 3);
    }
}

/// An edit renumbers none of the items it leaves: removing the first item leaves the others'
/// numbers, the new first showing the start, and so does changing the start, which the first item
/// shows, without the zeros its source wrote for another number (#634).
#[test]
fn an_edit_renumbers_none_of_the_other_items() {
    let document = parse("1. a\n2. b\n3. c\n");
    let document = document.edit(Options::default(), |mut editor| {
        let list = editor.children(editor.root_id()).next().unwrap();
        let first = editor.children(list).next().unwrap();
        editor.detach(first).unwrap();
        editor.commit()
    });
    assert_eq!(to_markdown(&document).unwrap(), "1. b\n3. c\n");
    let document = parse("01. a\n02. b\n03. c\n");
    let document = document.edit(Options::default(), |mut editor| {
        let list = editor.children(editor.root_id()).next().unwrap();
        editor.set_kind(list, list_kind(Some(7))).unwrap();
        editor.commit()
    });
    assert_eq!(to_markdown(&document).unwrap(), "7. a\n02. b\n03. c\n");
    let document = document.edit(Options::default(), |mut editor| {
        let list = editor.children(editor.root_id()).next().unwrap();
        editor.set_kind(list, list_kind(Some(1))).unwrap();
        editor.commit()
    });
    assert_eq!(to_markdown(&document).unwrap(), "01. a\n02. b\n03. c\n");
}

fn items<'a>(document: &'a Document<&str>) -> Vec<NodeRef<'a, Committed, &'a str>> {
    let list = document.root().first_child().unwrap();
    list.children()
        .filter(|item| item.first_child().is_some())
        .collect()
}

/// A parsed list is written with its items' numbers as its source writes them, leading zeros
/// included, which count toward the 9 digits and widen the marker that the item's content is
/// indented past. A first item that starts at 1 with zeros still interrupts a paragraph in an
/// item, as `01.` reads as 1 (#634).
#[test]
fn parsed_numbers_keep_their_leading_zeros() {
    for (source, expected) in [
        ("003. a\n004. b\n", "003. a\n004. b\n"),
        ("00. a\n01. b\n", "00. a\n01. b\n"),
        ("000000001. a\n", "000000001. a\n"),
        ("> 07) a\n> 08) b\n", "> 07. a\n> 08. b\n"),
        ("0001. a\n\n      b\n", "0001. a\n\n      b\n"),
        ("- p\n  01. a\n", "- p\n  01. a\n"),
    ] {
        let document = support::normalized(parse(source));
        let written = to_markdown(&document).unwrap();
        assert_eq!(written, expected, "{source:?}");
        assert_eq!(
            base_markdown::to_html(&written),
            base_markdown::to_html(source),
            "{source:?}"
        );
    }
}

/// An item's leading zeros count in its marker's width for the planner too: with them, an empty
/// nested item `01.` stays on its outer item's line before the outer item's HTML block, as its
/// source writes it, where the planner would otherwise move it to a line of its own (#634).
#[test]
fn leading_zeros_widen_the_marker_that_the_planner_fits() {
    for source in ["- 01.\n     <div>\n", "1. 01.\n      <div>\n"] {
        assert_eq!(to_markdown(&parse(source)).unwrap(), source);
    }
}

/// The parser reads at most 9 digits as a marker, so `1000000000.` after an item continues its
/// paragraph lazily, and serializing that is unchanged.
#[test]
fn parsed_ten_digit_line_is_a_lazy_continuation() {
    let document = parse("999999999. a\n1000000000. b\n");
    assert_eq!(items(&document).len(), 1);
    assert_eq!(
        to_markdown(&document).unwrap(),
        "999999999. a\n           1000000000\\. b\n"
    );
}

/// A parsed list is written with the numbers its source writes, so a list that starts at
/// 999999999 with a second item numbers it 999999999 too, which reads back as the same list, tight
/// or loose (#496).
#[test]
fn parsed_nine_digit_numbers_are_written_as_they_are() {
    use support::round_trip::{round_trip, Outcome};
    for source in [
        "999999999. a\n999999999. b\n",
        "999999998. a\n\n999999998. b\n\n999999998. c\n",
    ] {
        let document = parse(source);
        assert_eq!(to_markdown(&document).unwrap(), source, "{:?}", source);
        assert!(
            matches!(
                round_trip(document.clone(), &Options::default(), false),
                Outcome::Pass
            ),
            "{:?}",
            source
        );
    }
}

/// An item serialized on its own keeps its number in its list.
#[test]
fn item_serialized_alone() {
    let document = parse("999999998. a\n\n999999998. b\n\n999999998. c\n");
    let items = items(&document);
    assert_eq!(items.len(), 3);
    let options = Options::default();
    assert_eq!(
        to_markdown_node(&document, items[1], &options).unwrap(),
        "999999998. b\n"
    );
    assert_eq!(
        to_markdown_node(&document, items[2], &options).unwrap(),
        "999999998. c\n"
    );
}

/// The items of the hand-built list that is the only child of the root of `document`.
fn built_items<'id>(document: &impl Read<'id>) -> (NodeId<'id>, Vec<NodeId<'id>>) {
    let list = document.children(document.root_id()).next().unwrap();
    let items = document
        .children(list)
        .filter(|&id| {
            matches!(
                document.node(id).unwrap().kind(),
                EventKind::Start(Tag::Item { .. })
            )
        })
        .collect();
    (list, items)
}

/// A list holds only items: the parser writes no separator between them, so none can be added.
#[test]
fn separators_are_not_list_children() {
    let document = ordered(999_999_998, &["a", "b"]).document();
    let document = document.edit(Options::default(), |mut editor| {
        let (list, _) = built_items(&editor);
        assert!(matches!(
            editor.append_child(
                list,
                EventKind::Separator {
                    value: EventText::Literal("\n"),
                    conditional: false,
                },
            ),
            Err(base_markdown::stream::StreamError::InvalidNesting)
        ));
        // The refused edit changed nothing, so the commit gives the document back as it was.
        editor.commit()
    });
    let list = document.root().first_child().unwrap();
    assert_eq!(list.children().count(), 2);
    assert_eq!(
        to_markdown(&document).unwrap(),
        "999999998. a\n999999999. b\n"
    );
}
