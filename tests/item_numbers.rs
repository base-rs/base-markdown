// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

// An item of an ordered list has a number, its `NodeSyntax`: the first item's is its list's
// start, and a later item's is spelling, which a parsed item has in its source and an edit gives
// an item it places (#595, #634).

use base_markdown::stream::{Event, EventKind, StreamError, Tag, TagKind, Text};
use base_markdown::{AstBuilder, Document, InsertOptions, NodeId, NodeSyntax, ParseOptions};

mod support;

use support::session::{edit, Read};

fn parse(source: &str) -> Document {
    Document::parse(source.to_owned(), &ParseOptions::gfm()).unwrap()
}

fn items(document: &impl Read, list: NodeId) -> Vec<NodeId> {
    document.children(list).collect()
}

// The lists of `document`, in document order.
fn lists(document: &impl Read) -> Vec<NodeId> {
    document
        .descendants(document.root())
        .filter(|&id| {
            matches!(
                document.node(id).unwrap().kind,
                EventKind::Start(Tag::List { .. })
            )
        })
        .collect()
}

fn first_list(document: &impl Read) -> NodeId {
    lists(document)[0]
}

// The number of each item of `list`, and its leading zeros, or `None` for an item without one.
fn numbers(document: &impl Read, list: NodeId) -> Vec<Option<(u32, u8)>> {
    items(document, list)
        .into_iter()
        .map(|item| match document.syntax(item) {
            Some(NodeSyntax::Item {
                number,
                leading_zeros,
            }) => Some((number, leading_zeros)),
            None => None,
            other => panic!("{:?}", other),
        })
        .collect()
}

fn plain(numbers: &[u32]) -> Vec<Option<(u32, u8)>> {
    numbers.iter().map(|&number| Some((number, 0))).collect()
}

fn number(value: u32) -> Option<NodeSyntax<'static>> {
    Some(NodeSyntax::Item {
        number: value,
        leading_zeros: 0,
    })
}

// The error that `result` refuses with.
fn refusal(result: Result<(), StreamError>) -> String {
    format!("{:?}", result.unwrap_err())
}

fn item() -> EventKind<'static> {
    EventKind::Start(Tag::Item {
        checked: None,
        spread: false,
    })
}

fn ordered(start: u32) -> EventKind<'static> {
    EventKind::Start(Tag::List {
        start: Some(start),
        tight: true,
    })
}

/// A parsed item's number is the one its source writes, with its leading zeros; the first
/// item's is its list's start. An item of a list that is not ordered, or of no list, has none.
#[test]
fn a_parsed_item_has_the_number_its_source_writes() {
    for (source, expected) in [
        ("1. a\n1. b\n3. c\n", plain(&[1, 1, 3])),
        ("7) a\n2) b\n", plain(&[7, 2])),
        (
            "003. a\n004. b\n0. c\n00. d\n",
            vec![Some((3, 2)), Some((4, 2)), Some((0, 0)), Some((0, 1))],
        ),
        ("   9. a\n   10. b\n", plain(&[9, 10])),
        ("> 5. a\n> 6. b\n", plain(&[5, 6])),
        ("- 2. a\n  4. b\n", plain(&[2, 4])),
        ("- a\n- b\n", vec![None, None]),
        (
            "999999999. a\n000000001. b\n",
            vec![Some((999_999_999, 0)), Some((1, 8))],
        ),
    ] {
        let document = parse(source);
        let list = *lists(&document).last().unwrap();
        assert_eq!(numbers(&document, list), expected, "{:?}", source);
    }
    // A detached item has no list, so no number.
    let document = parse("1. a\n2. b\n");
    let second = items(&document, first_list(&document))[1];
    let mut editor = edit(document);
    editor.detach(second).unwrap();
    assert_eq!(editor.view().syntax(second), None);
}

/// The first item shows its list's start, whatever its source writes: a list given another start
/// changes only its first item's number, and an item that becomes first shows the start.
/// Deleting the first item renumbers none of the others, so `1. 2. 3.` becomes `1. 3.`.
#[test]
fn the_first_item_shows_its_lists_start() {
    let document = parse("1. a\n2. b\n3. c\n");
    let list = first_list(&document);
    let mut editor = edit(document);
    editor.set_kind(list, ordered(5)).unwrap();
    assert_eq!(numbers(&editor.view(), list), plain(&[5, 2, 3]));
    let first = items(&editor.view(), list)[0];
    editor.set_kind(list, ordered(1)).unwrap();
    editor.detach(first).unwrap();
    assert_eq!(numbers(&editor.view(), list), plain(&[1, 3]));
    // Leading zeros are the source's spelling of the start, kept only while it is that number
    // and its list's first item in the source: an item that becomes first is spelled from the
    // start, whatever its source writes (#634).
    let document = parse("003. a\n004. b\n");
    let list = first_list(&document);
    assert_eq!(numbers(&document, list), vec![Some((3, 2)), Some((4, 2))]);
    let mut editor = edit(document);
    editor.set_kind(list, ordered(4)).unwrap();
    assert_eq!(
        numbers(&editor.view(), list),
        vec![Some((4, 0)), Some((4, 2))]
    );
    let first = items(&editor.view(), list)[0];
    editor.detach(first).unwrap();
    assert_eq!(numbers(&editor.view(), list), vec![Some((4, 0))]);
    let document = parse("003. a\n03. b\n");
    let list = first_list(&document);
    let first = items(&document, list)[0];
    let mut editor = edit(document);
    editor.detach(first).unwrap();
    assert_eq!(numbers(&editor.view(), list), plain(&[3]));
    // Moved first in another list whose start its source spells.
    let document = parse("1. a\n007. b\n\n- x\n\n7. c\n8. d\n");
    let [from, _, to] = lists(&document)[..] else {
        unreachable!()
    };
    let moved = items(&document, from)[1];
    let first = items(&document, to)[0];
    let mut editor = edit(document);
    editor.attach(to, moved, Some(first)).unwrap();
    assert_eq!(numbers(&editor.view(), to), plain(&[7, 7, 8]));
    editor.attach(from, moved, None).unwrap();
    assert_eq!(numbers(&editor.view(), from), plain(&[1, 2]));
    // Moved into a list an edit made, which has an empty span, at the start of the source.
    let document = parse("003. a\n004. b\n");
    let root = document.root();
    let first = items(&document, first_list(&document))[0];
    let mut editor = edit(document);
    let made = editor.append_child(root, ordered(3)).unwrap();
    editor.attach(made, first, None).unwrap();
    assert_eq!(numbers(&editor.view(), made), plain(&[3]));
}

/// An item placed after another is numbered one more than it, and one placed first shows the
/// start, while the item that was first keeps the start it showed, explicitly: inserting renumbers
/// none of the others, so a new first item before `1. 2. 3.` gives `1. 1. 2. 3.`. A number never
/// passes nine digits, the most a list's start can have.
#[test]
fn an_edit_numbers_the_item_it_places() {
    let document = parse("1. a\n2. b\n3. c\n");
    let list = first_list(&document);
    let mut editor = edit(document);
    let new = editor.append_child(list, item()).unwrap();
    assert_eq!(numbers(&editor.view(), list), plain(&[1, 2, 3, 4]));
    let first = items(&editor.view(), list)[0];
    editor.attach(list, new, Some(first)).unwrap();
    assert_eq!(numbers(&editor.view(), list), plain(&[1, 1, 2, 3]));
    // The item that was first keeps the start it showed, which its source no longer spells.
    let moved = parse("1. a\n2. b\n");
    let moved_list = first_list(&moved);
    let mut moved = edit(moved);
    moved.set_kind(moved_list, ordered(5)).unwrap();
    let old_first = items(&moved.view(), moved_list)[0];
    let added = moved.append_child(moved_list, item()).unwrap();
    assert_eq!(numbers(&moved.view(), moved_list), plain(&[5, 2, 3]));
    moved.attach(moved_list, added, Some(old_first)).unwrap();
    assert_eq!(numbers(&moved.view(), moved_list), plain(&[5, 5, 2]));
    // Moved to the end, it is numbered after the last, and the item that becomes first shows the
    // start.
    editor.attach(list, new, None).unwrap();
    assert_eq!(numbers(&editor.view(), list), plain(&[1, 2, 3, 4]));
    // Attached where it is, nothing changes.
    let [a, b, ..] = items(&editor.view(), list)[..] else {
        unreachable!()
    };
    editor.attach(list, a, Some(b)).unwrap();
    editor.attach(list, new, None).unwrap();
    assert_eq!(numbers(&editor.view(), list), plain(&[1, 2, 3, 4]));
    // From another list, an item is numbered for where it lands.
    let document = parse("1. a\n2. b\n\n- c\n");
    let list = first_list(&document);
    let c = items(&document, lists(&document)[1])[0];
    assert_eq!(document.syntax(c), None);
    let mut editor = edit(document);
    editor.attach(list, c, None).unwrap();
    assert_eq!(numbers(&editor.view(), list), plain(&[1, 2, 3]));
    // A built list counts from its start, up to nine digits.
    let document = parse("");
    let root = document.root();
    let mut editor = edit(document);
    for (start, expected) in [
        (7, plain(&[7, 8, 9])),
        (999_999_998, plain(&[999_999_998, 999_999_999, 999_999_999])),
    ] {
        let list = editor.append_child(root, ordered(start)).unwrap();
        for _ in 0..3 {
            editor.append_child(list, item()).unwrap();
        }
        assert_eq!(numbers(&editor.view(), list), expected);
    }
}

/// A list made ordered numbers none of its items, so that it takes constant time: an item with no
/// number shows its start, as `4.` `4.` `4.` renders as 4, 5, 6. One made a bullet list shows
/// none, and an item given a new kind keeps its number.
#[test]
fn a_list_made_ordered_shows_its_start_for_an_item_with_no_number() {
    let document = parse("- a\n- b\n- c\n");
    let list = first_list(&document);
    let mut editor = edit(document);
    editor.set_kind(list, ordered(4)).unwrap();
    assert_eq!(numbers(&editor.view(), list), plain(&[4, 4, 4]));
    let second = items(&editor.view(), list)[1];
    editor.set_syntax(second, number(9)).unwrap();
    editor
        .set_kind(
            second,
            EventKind::Start(Tag::Item {
                checked: None,
                spread: true,
            }),
        )
        .unwrap();
    assert_eq!(numbers(&editor.view(), list), plain(&[4, 9, 4]));
    let bullets = EventKind::Start(Tag::List {
        start: None,
        tight: true,
    });
    editor.set_kind(list, bullets.clone()).unwrap();
    assert_eq!(numbers(&editor.view(), list), vec![None; 3]);
    // Made ordered again after its items moved, the first shows the start, an item keeps the
    // number it was given, and an item placed while the list was a bullet list has none.
    let [first, _, last] = items(&editor.view(), list)[..] else {
        unreachable!()
    };
    editor.attach(list, last, Some(first)).unwrap();
    let added = editor.append_child(list, item()).unwrap();
    editor.set_kind(list, ordered(1)).unwrap();
    assert_eq!(numbers(&editor.view(), list), plain(&[1, 1, 9, 1]));
    // An item placed now is numbered after the one before it, which shows the start.
    editor.attach(list, added, None).unwrap();
    editor.append_child(list, item()).unwrap();
    assert_eq!(numbers(&editor.view(), list), plain(&[1, 1, 9, 1, 2]));
    // A parsed ordered list made a bullet list and ordered again shows its source's numbers.
    let document = parse("3. a\n7. b\n");
    let list = first_list(&document);
    let mut editor = edit(document);
    editor.set_kind(list, bullets.clone()).unwrap();
    editor.set_kind(list, ordered(3)).unwrap();
    assert_eq!(numbers(&editor.view(), list), plain(&[3, 7]));
}

/// `set_syntax` gives a later item of an ordered list a number of up to nine digits, without
/// leading zeros, which it then shows, and refuses any other: the first item's number is its
/// list's start, and an item of another list, or of none, shows none.
#[test]
fn set_syntax_gives_a_later_item_a_number() {
    let document = parse("1. a\n2. b\n\n- c\n");
    let list = first_list(&document);
    let [first, second] = items(&document, list)[..] else {
        unreachable!()
    };
    let bullet = items(&document, lists(&document)[1])[0];
    let mut editor = edit(document);
    editor.set_syntax(second, number(999_999_999)).unwrap();
    assert_eq!(editor.view().syntax(second), number(999_999_999));
    editor.set_syntax(second, number(0)).unwrap();
    assert_eq!(editor.view().syntax(second), number(0));
    let zeros = Some(NodeSyntax::Item {
        number: 3,
        leading_zeros: 1,
    });
    let link = Some(NodeSyntax::Link {
        form: base_markdown::LinkForm::Explicit,
    });
    for (id, syntax, error) in [
        (second, None, StreamError::InvalidRange),
        (second, number(1_000_000_000), StreamError::InvalidValue),
        (second, zeros, StreamError::InvalidValue),
        (second, link, StreamError::InvalidRange),
        (first, number(4), StreamError::InvalidRange),
        (bullet, number(4), StreamError::InvalidRange),
    ] {
        assert_eq!(
            refusal(editor.set_syntax(id, syntax.clone())),
            format!("{:?}", error),
            "{:?}",
            syntax
        );
    }
    assert_eq!(numbers(&editor.view(), list), plain(&[1, 0]));
    // An item's number belongs only to an item.
    let paragraph = editor.view().descendants(first).nth(1).unwrap();
    assert_eq!(
        refusal(editor.set_syntax(paragraph, number(4))),
        "InvalidRange"
    );
    editor.detach(second).unwrap();
    assert_eq!(
        refusal(editor.set_syntax(second, number(4))),
        "InvalidRange"
    );
}

/// An item copied with its list keeps its number, and a copy placed in a list is numbered for
/// where it lands, as any item an edit places.
#[test]
fn a_copied_item_keeps_its_number_in_its_list() {
    let other = parse("1. a\n1. b\n5. c\n");
    let source_list = first_list(&other);
    let document = parse("x\n");
    let root = document.root();
    let mut editor = edit(document);
    let inserted = editor
        .insert_from(root, None, &other, [source_list], &InsertOptions::default())
        .unwrap();
    assert_eq!(
        numbers(&editor.view(), inserted.nodes[0]),
        plain(&[1, 1, 5])
    );
    // Without leading zeros, as an explicit number has none.
    let zeros = parse("003. a\n004. b\n");
    let inserted = editor
        .insert_from(
            root,
            None,
            &zeros,
            [first_list(&zeros)],
            &InsertOptions::default(),
        )
        .unwrap();
    assert_eq!(numbers(&editor.view(), inserted.nodes[0]), plain(&[3, 4]));
    // Items copied into a list, at its front and its end.
    let document = parse("3. x\n4. y\n");
    let list = first_list(&document);
    let copies = items(&other, source_list);
    let mut editor = edit(document);
    editor
        .insert_from(
            list,
            None,
            &other,
            copies.clone(),
            &InsertOptions::default(),
        )
        .unwrap();
    assert_eq!(numbers(&editor.view(), list), plain(&[3, 4, 5, 3, 4]));
    let last = *items(&editor.view(), list).last().unwrap();
    editor
        .insert_from(list, Some(last), &other, copies, &InsertOptions::default())
        .unwrap();
    assert_eq!(
        numbers(&editor.view(), list),
        plain(&[3, 4, 5, 3, 4, 5, 6, 7])
    );
    // Items of a bullet list copied into an ordered one.
    let bullets = parse("- p\n- q\n");
    let document = parse("3. x\n4. y\n");
    let list = first_list(&document);
    let last = *items(&document, list).last().unwrap();
    let copies = items(&bullets, first_list(&bullets));
    let mut editor = edit(document);
    editor
        .insert_from(
            list,
            Some(last),
            &bullets,
            copies,
            &InsertOptions::default(),
        )
        .unwrap();
    assert_eq!(numbers(&editor.view(), list), plain(&[3, 4, 5, 6]));
    // A section replaced with one that holds a list.
    let document = parse("# a\n\nb\n");
    let root = document.root();
    let replacement = parse("1. a\n7. b\n");
    let mut editor = edit(document);
    assert!(editor
        .replace_heading_section(root, 0, &replacement, false, false)
        .unwrap());
    let list = first_list(&editor.view());
    assert_eq!(numbers(&editor.view(), list), plain(&[1, 7]));
}

/// A built item is numbered by its source where its span spells a number, and otherwise one more
/// than the item before it, as an edit numbers one.
#[test]
fn a_built_item_is_numbered_by_its_span_or_after_the_item_before_it() {
    let source = "4. a\n9. b\n";
    // Built from the parser's events, items have the parser's spans.
    let options = ParseOptions::gfm();
    let mut builder = AstBuilder::with_options(options.clone());
    let mut events = base_markdown::EventParser::new(source, &options);
    while builder.consume(&mut events, usize::MAX).unwrap() == base_markdown::BuildProgress::Pending
    {
    }
    let document = builder
        .finish(source.to_owned(), base_markdown::MarkdownOptions::default())
        .unwrap();
    assert_eq!(numbers(&document, first_list(&document)), plain(&[4, 9]));
    // A first item shows its list's start, not the number its span spells.
    let mut builder = AstBuilder::with_options(options.clone());
    let mut events = base_markdown::EventParser::new(source, &options).map(|event| {
        event.map(|mut event| {
            if let EventKind::Start(Tag::List { start, .. }) = &mut event.kind {
                *start = Some(2);
            }
            event
        })
    });
    builder.consume(&mut events, usize::MAX).unwrap();
    let document = builder
        .finish(source.to_owned(), base_markdown::MarkdownOptions::default())
        .unwrap();
    assert_eq!(numbers(&document, first_list(&document)), plain(&[2, 9]));
    // Without spans, they count from the start.
    let mut kinds = vec![
        EventKind::Start(Tag::Document {
            line_ending: None,
            frontmatter: None,
        }),
        ordered(4),
    ];
    for _ in 0..3 {
        kinds.extend([
            item(),
            EventKind::Start(Tag::Paragraph),
            EventKind::Text(Text::Literal("a")),
            EventKind::End(TagKind::Paragraph),
            EventKind::End(TagKind::Item),
        ]);
    }
    kinds.extend([
        EventKind::End(TagKind::List),
        EventKind::End(TagKind::Document),
    ]);
    let mut builder = AstBuilder::with_options(options.clone());
    builder
        .consume(
            &mut kinds.into_iter().map(|kind| Ok(Event { kind, span: 0..0 })),
            usize::MAX,
        )
        .unwrap();
    let document = builder
        .finish(String::new(), base_markdown::MarkdownOptions::default())
        .unwrap();
    assert_eq!(numbers(&document, first_list(&document)), plain(&[4, 5, 6]));
}

/// An explicit number is serialized and read back, and a later item without one, from a document
/// serialized before items had numbers, shows its list's start, as loading numbers no item, so
/// a document loads with the numbers it was written with. An item's entry
/// that is not a number `set_syntax` could give, such as one with leading zeros, does not load,
/// nor does a number on a node other than an item. A number on an item where it shows none, a
/// first item or one of a bullet list, loads, as edits leave one there.
#[cfg(feature = "serde")]
#[test]
fn an_items_number_is_serialized() {
    use serde_json::json;
    let document = parse("");
    let root = document.root();
    let mut editor = edit(document);
    let list = editor.append_child(root, ordered(2)).unwrap();
    for _ in 0..3 {
        let item = editor.append_child(list, item()).unwrap();
        let paragraph = editor
            .append_child(item, EventKind::Start(Tag::Paragraph))
            .unwrap();
        editor
            .append_child(paragraph, EventKind::Text(Text::Literal("a")))
            .unwrap();
    }
    let third = items(&editor.view(), list)[2];
    editor.set_syntax(third, number(8)).unwrap();
    let document = editor.commit();
    let value = serde_json::to_value(&document).unwrap();
    let loaded: Document = serde_json::from_value(value.clone()).unwrap();
    assert_eq!(numbers(&loaded, list), plain(&[2, 3, 8]));
    // Written before items had numbers, the table holds none.
    let mut older = value.clone();
    older["syntax"] = json!({});
    let older: Document = serde_json::from_value(older).unwrap();
    assert_eq!(numbers(&older, list), plain(&[2, 2, 2]));
    // A list made ordered, whose items have no numbers, loads as it was written.
    let made = parse("- a\n- b\n- c\n");
    let made_list = first_list(&made);
    let mut made = edit(made);
    made.set_kind(made_list, ordered(1)).unwrap();
    let made = made.commit();
    let json = serde_json::to_value(&made).unwrap();
    let loaded: Document = serde_json::from_value(json.clone()).unwrap();
    assert_eq!(numbers(&loaded, made_list), plain(&[1, 1, 1]));
    assert_eq!(serde_json::to_value(&loaded).unwrap(), json);
    // Made a bullet list, its items keep their entries, which show nothing, and load.
    let mut bullets = edit(document.clone());
    let kind = EventKind::Start(Tag::List {
        start: None,
        tight: true,
    });
    bullets.set_kind(list, kind).unwrap();
    let first = items(&bullets.view(), list)[0];
    bullets.detach(first).unwrap();
    let bullets = bullets.commit();
    let json = serde_json::to_value(&bullets).unwrap();
    // The list's entry, `Nothing` once `set_kind` gave it a new kind, and each item's.
    assert_eq!(json["syntax"]["entries"].as_array().unwrap().len(), 3);
    let loaded: Document = serde_json::from_value(json).unwrap();
    assert_eq!(numbers(&loaded, list), vec![None, None]);
    // Made ordered again, the first shows the start and the other its number again.
    let mut loaded = edit(loaded);
    loaded.set_kind(list, ordered(2)).unwrap();
    assert_eq!(numbers(&loaded.view(), list), plain(&[2, 8]));
    // The third item's entry, the table's last, refused with other numbers.
    for entry in [
        json!({"Explicit": {"Item": {"number": 1_000_000_000_u32, "leading_zeros": 0}}}),
        json!({"Explicit": {"Item": {"number": 3, "leading_zeros": 1}}}),
        json!("Nothing"),
        json!("Source"),
        json!({"Explicit": {"Link": {"form": "explicit"}}}),
    ] {
        let mut wire = value.clone();
        let entries = wire["syntax"]["entries"].as_array_mut().unwrap();
        *entries.last_mut().unwrap() = entry.clone();
        assert!(
            serde_json::from_value::<Document>(wire).is_err(),
            "{}",
            entry
        );
    }
    // A number on a node other than an item does not load.
    let mut wire = value;
    let paragraph = document.descendants(third).nth(1).unwrap();
    let at = serde_json::to_value(paragraph).unwrap().as_u64().unwrap() as usize - 1;
    let slots = wire["syntax"]["slots"].as_array_mut().unwrap();
    slots.resize(at + 1, json!(0));
    let slot = slots.iter().position(|slot| slot != &json!(0)).unwrap();
    slots.swap(slot, at);
    assert!(serde_json::from_value::<Document>(wire).is_err());
}

/// A parsed document holds no explicit spelling: each parsed item's source numbers it.
#[cfg(feature = "serde")]
#[test]
fn a_parsed_document_holds_no_number() {
    let document = parse("1. a\n1. b\n\n3) c\n7) d\n\n- 003. e\n  004. f\n");
    let value = serde_json::to_value(&document).unwrap();
    assert_eq!(
        value["syntax"],
        serde_json::json!({"slots": [], "entries": []})
    );
}
