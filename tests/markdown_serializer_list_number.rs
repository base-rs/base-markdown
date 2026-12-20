// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! CommonMark limits an ordered list marker to 9 digits, so a list's start has at most 9, as the
//! parser stores it, and a longer one is an invalid value (#155, #496). An item's number is the
//! list's start plus, when `increment_list_marker` is on, the item's position among the list's
//! items, but for an item that would be numbered past 9 digits, which keeps the last number that
//! fits, as only the first item's number is the list's start (#496).

mod support;
use base_markdown::{
    markdown::Options,
    stream::{EventKind, Tag, Text as EventText},
    Document, NodeId, ParseOptions,
};
use pretty_assertions::assert_eq;
use support::fixture::{to_markdown, to_markdown_node, to_markdown_with_options};
use support::fixture::{
    to_markdown as to, to_markdown_with_options as to_with, List, ListItem, Node, Paragraph, Text,
};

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

fn fixed() -> Options {
    Options {
        increment_list_marker: false,
        ..Options::default()
    }
}

/// A start of more than 9 digits, which the parser never stores, is an invalid value wherever a
/// value is checked: editing, and building or rendering from events; `serde.rs` reads a stored one.
#[test]
fn a_start_of_ten_digits_is_an_invalid_value() {
    let list = |start| {
        EventKind::Start(Tag::List {
            start: Some(start),
            tight: true,
        })
    };
    let mut document = Document::parse("1. a\n", &ParseOptions::default()).unwrap();
    let id = document.children(document.root()).next().unwrap();
    for start in [1_000_000_000, u32::MAX] {
        assert!(matches!(
            document.set_kind(id, list(start)),
            Err(base_markdown::stream::StreamError::InvalidValue)
        ));
    }
    document.set_kind(id, list(999_999_999)).unwrap();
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
        let mut builder = base_markdown::AstBuilder::new();
        let built = builder
            .consume(&mut events.into_iter().map(Ok), usize::MAX)
            .and_then(|_| builder.finish(String::new()));
        assert_eq!(built.is_ok(), valid, "{start}");
    }
}

#[test]
fn start_with_nine_digits_is_written() {
    assert_eq!(to(&ordered(999_999_999, &["a"])).unwrap(), "999999999. a\n");
    assert_eq!(to(&ordered(0, &["a", "b"])).unwrap(), "0. a\n1. b\n");
}

#[test]
fn an_item_incremented_past_nine_digits_keeps_the_last_number_that_fits() {
    assert_eq!(
        to(&ordered(999_999_999, &["a", "b"])).unwrap(),
        "999999999. a\n999999999. b\n"
    );
    let written = to(&ordered(999_999_990, &["a"; 12])).unwrap();
    let lines: Vec<&str> = written.lines().collect();
    assert_eq!(lines[9..], ["999999999. a"; 3]);
}

#[test]
fn without_increment_only_start_must_fit() {
    assert_eq!(
        to_with(&ordered(999_999_999, &["a", "b", "c"]), &fixed()).unwrap(),
        "999999999. a\n999999999. b\n999999999. c\n"
    );
}

#[test]
fn empty_list_is_written() {
    assert_eq!(to(&ordered(999_999_999, &[])).unwrap(), "");
}

#[test]
fn non_item_child_is_rejected() {
    let mut document = ordered(1, &["a"]).document();
    let (list, _) = built_items(&document);
    assert!(matches!(
        document.append_child(list, EventKind::Rule),
        Err(base_markdown::stream::StreamError::InvalidNesting)
    ));
}

fn parse(source: &str) -> Document<&str> {
    let mut document = Document::parse(source, &ParseOptions::default()).unwrap();
    document.normalize();
    document
}

fn items(document: &Document<&str>) -> Vec<NodeId> {
    let list = document.children(document.root()).next().unwrap();
    document
        .children(list)
        .filter(|&id| document.children(id).next().is_some())
        .collect()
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

/// A parsed list that starts at 999999999 with a second item would number it 1000000000, which
/// reads back as the first item's text, so the second keeps 999999999, which reads back as the
/// same list, tight or loose (#496).
#[test]
fn parsed_list_that_would_number_past_nine_digits() {
    use support::round_trip::{round_trip, Outcome};
    for (source, written) in [
        (
            "999999999. a\n999999999. b\n",
            "999999999. a\n999999999. b\n",
        ),
        (
            "999999998. a\n\n999999998. b\n\n999999998. c\n",
            "999999998. a\n\n999999999. b\n\n999999999. c\n",
        ),
    ] {
        let document = parse(source);
        assert_eq!(to_markdown(&document).unwrap(), written, "{:?}", source);
        assert_eq!(
            to_markdown_with_options(&document, &fixed()).unwrap(),
            source,
            "{:?}",
            source
        );
        for options in [Options::default(), fixed()] {
            assert!(
                matches!(round_trip(document.clone(), &options, false), Outcome::Pass),
                "{:?}",
                source
            );
        }
    }
}

/// An item serialized on its own keeps its position, and its number, in its list.
#[test]
fn item_serialized_alone() {
    let document = parse("999999998. a\n\n999999998. b\n\n999999998. c\n");
    let items = items(&document);
    assert_eq!(items.len(), 3);
    let options = Options::default();
    assert_eq!(
        to_markdown_node(&document, items[1], &options).unwrap(),
        "999999999. b\n"
    );
    assert_eq!(
        to_markdown_node(&document, items[2], &options).unwrap(),
        "999999999. c\n"
    );
    assert_eq!(
        to_markdown_node(&document, items[2], &fixed()).unwrap(),
        "999999998. c\n"
    );
}

/// The items of the hand-built list that is the only child of the root of `document`.
fn built_items(document: &Document<String>) -> (NodeId, Vec<NodeId>) {
    let list = document.children(document.root()).next().unwrap();
    let items = document
        .children(list)
        .filter(|&id| {
            matches!(
                document.node(id).unwrap().kind,
                EventKind::Start(Tag::Item { .. })
            )
        })
        .collect();
    (list, items)
}

/// A list holds only items: the parser writes no separator between them, so none can be added.
#[test]
fn separators_are_not_list_children() {
    let mut document = ordered(999_999_998, &["a", "b"]).document();
    let (list, _) = built_items(&document);
    assert!(matches!(
        document.append_child(
            list,
            EventKind::Separator {
                value: EventText::Literal("\n"),
                conditional: false,
            },
        ),
        Err(base_markdown::stream::StreamError::InvalidNesting)
    ));
    assert_eq!(document.children(list).count(), 2);
    assert_eq!(
        to_markdown(&document).unwrap(),
        "999999998. a\n999999999. b\n"
    );
}
