// Released under the MIT License.
// Copyright, 2024, by Harsha Teja Kanna.
// Copyright, 2024-2025, by Titus Wormer.
// Copyright, 2026, by Samuel Williams.

#![cfg(feature = "serde")]

mod support;
use base_markdown::{
    stream::{Event, EventKind, Reference, Resolved, Tag, Target, Text},
    CodeFence, Document, LinkForm, MarkdownOptions, NodeSyntax, Options, ReferenceKind,
};
use serde_json::{json, Value};

// The serialized spellings of a document whose only explicit spelling is `syntax`, of the node
// at arena index `index`, or nothing where `syntax` is null.
fn spelled(index: usize, syntax: Value) -> Value {
    let mut slots = vec![json!(0); index];
    slots.push(json!(1));
    let entry = if syntax.is_null() {
        json!("Nothing")
    } else {
        json!({ "Explicit": syntax })
    };
    json!({"slots": slots, "entries": [entry]})
}

fn html(document: &Document<String>) -> String {
    let mut output = String::new();
    document
        .render_html(&Options::gfm().compile, &mut output)
        .unwrap();
    output
}

#[test]
fn document_serialization_preserves_source_edits_metadata_and_detached_subtrees() {
    let source=String::from("# Title\n\nA [link][name] and **bold**.\n\n[name]: /url \"title\"\n\n```rust extra\nx\n```\n");
    let document = Document::parse(source.clone(), &Options::gfm().parse).unwrap();
    let paragraph = document
        .children(document.root())
        .find(|id| {
            matches!(
                document.node(*id).unwrap().kind,
                EventKind::Start(Tag::Paragraph { .. })
            )
        })
        .unwrap();
    let text = document.children(paragraph).next().unwrap();
    let value = format!("{}edited ", document.resolve().text_content(text));
    let link = document
        .descendants(paragraph)
        .find(|id| {
            matches!(
                document.node(*id).unwrap().kind,
                EventKind::Start(Tag::Link { .. })
            )
        })
        .unwrap();
    let code = document
        .children(document.root())
        .find(|id| {
            matches!(
                document.node(*id).unwrap().kind,
                EventKind::CodeBlock { .. }
            )
        })
        .unwrap();
    let root = document.root();
    let mut editor = document.edit(MarkdownOptions::default());
    editor.set_text(text, value).unwrap();
    let detached = editor
        .append_child(root, EventKind::Start(Tag::Paragraph))
        .unwrap();
    let detached_text = editor
        .append_child(detached, EventKind::Text(Text::from("detached".to_owned())))
        .unwrap();
    editor.detach(detached).unwrap();
    editor
        .set_kind(
            link,
            EventKind::Start(Tag::Link(Target::Reference(Box::new(Reference {
                kind: ReferenceKind::Full,
                label: Text::Literal("Name"),
            })))),
        )
        .unwrap();
    editor.set_syntax(code, None).unwrap();
    // A session's document is not serialized, and its commit frees the detached tree, whose slots
    // it stores as null; so the detached tree, as the session's view holds it, is put back in
    // them, and the document read from that, which holds it, is the one serialized.
    let index = |id| serde_json::to_value(id).unwrap().as_u64().unwrap() as usize - 1;
    let view = editor.view();
    let held: Vec<_> = [detached, detached_text]
        .iter()
        .map(|&id| {
            (
                index(id),
                serde_json::to_value(view.node(id).unwrap()).unwrap(),
            )
        })
        .collect();
    let mut wire = serde_json::to_value(editor.commit()).unwrap();
    for (at, node) in held {
        assert_eq!(wire["nodes"][at], Value::Null);
        wire["nodes"][at] = node;
    }
    let document: Document = serde_json::from_value(wire).unwrap();
    assert_eq!(document.node(detached).unwrap().parent(), None);
    let stored = serde_json::to_string(&document).unwrap();
    let restored: Document = serde_json::from_str(&stored).unwrap();
    assert_eq!(restored.source(), source);
    assert_eq!(restored.slots().len(), document.slots().len());
    assert_eq!(html(&restored), html(&document));
    assert_eq!(restored.resolve().text_content(detached), "detached");
    assert_eq!(
        support::fixture::to_markdown(&restored).unwrap(),
        support::fixture::to_markdown(&document).unwrap()
    );
    assert_eq!(serde_json::to_string(&restored).unwrap(), stored);
    assert!(restored.syntax(code).is_none());
    let mut detached_html = String::new();
    restored
        .resolve()
        .render_node(detached, &Options::default().compile, &mut detached_html)
        .unwrap();
    assert_eq!(detached_html, "<p>detached</p>");
    // An absent override map still permits derived source metadata.
    let mut wire: Value = serde_json::from_str(&stored).unwrap();
    wire.as_object_mut().unwrap().remove("syntax");
    serde_json::from_value::<Document>(wire).unwrap();
}

/// A paragraph stores no tightness: it is written `{"Paragraph":{}}`, and the form earlier
/// versions wrote, with a `tight` field, reads as it, whatever the field says, as the renderer
/// finds a paragraph's tightness from its list.
#[test]
fn a_paragraph_is_written_without_tightness_and_reads_an_older_form() {
    let tag = serde_json::to_value(Tag::Paragraph).unwrap();
    assert_eq!(tag, json!({"Paragraph": {}}));
    assert_eq!(
        serde_json::from_value::<Tag<'_>>(tag).unwrap(),
        Tag::Paragraph
    );
    for tight in [true, false] {
        let older = json!({"Paragraph": {"tight": tight}});
        assert_eq!(
            serde_json::from_value::<Tag<'_>>(older).unwrap(),
            Tag::Paragraph
        );
    }
    let document = Document::parse(String::from("- a\n- b\n\nc\n"), &Options::gfm().parse).unwrap();
    let mut json = serde_json::to_value(&document).unwrap();
    // As an earlier version wrote it, with every paragraph's tightness wrong.
    for node in json["nodes"].as_array_mut().unwrap() {
        if node["kind"] == json!({"Start": {"Paragraph": {}}}) {
            node["kind"] = json!({"Start": {"Paragraph": {"tight": false}}});
        }
    }
    let read: Document<String> = serde_json::from_value(json).unwrap();
    assert_eq!(html(&read), html(&document));
    assert_eq!(
        html(&read),
        "<ul>\n<li>a</li>\n<li>b</li>\n</ul>\n<p>c</p>\n"
    );
}

#[test]
fn link_forms_round_trip() {
    let document = Document::parse(
        "www.a.b <https://c.d> [e](f)\n".to_owned(),
        &Options::gfm().parse,
    )
    .unwrap();
    let links: Vec<_> = document
        .descendants(document.root())
        .filter(|id| {
            matches!(
                document.node(*id).unwrap().kind,
                EventKind::Start(Tag::Link { .. })
            )
        })
        .collect();
    // An explicit override is stored, and inferred forms are derived again from the source.
    let mut editor = document.edit(MarkdownOptions::default());
    editor
        .set_syntax(
            links[2],
            Some(NodeSyntax::Link {
                form: LinkForm::Bare,
            }),
        )
        .unwrap();
    let document = editor.commit();
    let stored = serde_json::to_string(&document).unwrap();
    assert!(stored.contains(r#"{"Link":{"form":"bare"}}"#), "{}", stored);
    let restored: Document = serde_json::from_str(&stored).unwrap();
    let forms: Vec<_> = links.iter().map(|&id| restored.syntax(id)).collect();
    assert_eq!(
        forms,
        [LinkForm::Bare, LinkForm::Angle, LinkForm::Bare]
            .map(|form| Some(NodeSyntax::Link { form }))
    );
    assert_eq!(
        support::fixture::to_markdown(&restored).unwrap(),
        // `e` is not a literal autolink to `f`, so the bare form cannot hold the link.
        "www.a.b <https://c.d> [e](f)\n"
    );
}

#[test]
fn events_text_and_syntax_have_owned_deserialization() {
    let kinds = vec![
        EventKind::Text(Text::Literal("literal")),
        EventKind::Text(Text::Source(0..1)),
        EventKind::Start(Tag::Table {
            alignments: Box::new([
                base_markdown::AlignKind::Center,
                base_markdown::AlignKind::None,
            ]),
        }),
        EventKind::Start(Tag::TableCell),
        EventKind::CodeBlock {
            value: Text::from("x".to_owned()),
            info: None,
            fence: Some(CodeFence {
                character: '`',
                length: 3,
                indent: 2,
            }),
            unclosed: false,
        },
    ];
    for kind in kinds {
        let event = Event { kind, span: 0..1 };
        let encoded = serde_json::to_string(&event).unwrap();
        let decoded: Event<'static> = serde_json::from_str(&encoded).unwrap();
        // A static literal becomes an owned semantic value after deserialization.
        if let EventKind::Text(value) = decoded.kind {
            assert_eq!(
                value.resolve("x").unwrap(),
                if encoded.contains("literal") {
                    "literal"
                } else {
                    "x"
                }
            );
        } else {
            assert_eq!(serde_json::to_string(&decoded).unwrap(), encoded);
        }
    }
}

#[test]
fn invalid_serialized_arena_links_ranges_and_metadata_are_rejected() {
    let document = Document::parse("# h\n\ntext".to_owned(), &Options::default().parse).unwrap();
    let base = serde_json::to_value(document).unwrap();
    let paragraph = base["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .position(|node| node["kind"]["Start"].get("Paragraph").is_some())
        .unwrap();
    let heading = base["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .position(|node| node["kind"]["Start"].get("Heading").is_some())
        .unwrap();
    let text = heading + 1;
    let mut cases = Vec::new();
    let mut alter = |index: usize, field: &str, value: Value| {
        let mut wire = base.clone();
        wire["nodes"][index][field] = value;
        cases.push(wire);
    };
    alter(0, "parent", json!(2));
    alter(0, "next_sibling", json!(2));
    alter(0, "kind", json!("Rule"));
    alter(0, "first_child", json!(999));
    alter(heading, "next_sibling", json!(heading + 1));
    alter(heading, "parent", Value::Null);
    alter(heading, "first_child", json!(heading + 1));
    alter(text, "first_child", json!(paragraph + 1));
    alter(text, "kind", json!({"End":"Paragraph"}));
    alter(paragraph, "kind", json!({"Start":{"Document":null}}));
    alter(paragraph, "kind", json!({"Start":{"Heading":0}}));
    alter(paragraph, "span", json!({"start":20,"end":21}));
    alter(paragraph, "span", json!({"start":5,"end":2}));
    alter(
        text,
        "kind",
        json!({"Text":{"Source":{"start":0,"end":999}}}),
    );
    alter(text, "kind", json!({"Start":{"Heading":2}}));
    // An inline code language the prefix grammar rejects, owned or from the source `#` (#138).
    for language in [
        json!({"Value":"a\nb"}),
        json!({"Source":{"start":0,"end":1}}),
    ] {
        alter(
            text,
            "kind",
            json!({"Code":{"value":{"Value":"v"},"language":language}}),
        );
    }
    // Inline HTML that is not one construct, owned or from the source `h` (#193).
    for value in [
        json!({"Value":"(x)"}),
        json!({"Value":"<b>x"}),
        json!({"Source":{"start":2,"end":3}}),
    ] {
        alter(text, "kind", json!({"Html":{"value":value,"block":false}}));
    }
    alter(
        text,
        "kind",
        json!({"Start":{"FootnoteDefinition":{"identifier":{"Literal":"x"},"label":null}}}),
    );
    // An identifier is checked as a source range even when the label is what is written.
    let out_of_range = json!({"Source":{"start":0,"end":999}});
    alter(
        text,
        "kind",
        json!({"FootnoteReference":{"identifier":out_of_range,"label":{"Value":"x"}}}),
    );
    alter(
        heading,
        "kind",
        json!({"Start":{"FootnoteDefinition":{"identifier":out_of_range,"label":{"Value":"x"}}}}),
    );
    // A language is read only under options that read one, which the document records (#257).
    let mut valid = base.clone();
    valid["nodes"][text]["kind"] =
        json!({"Code":{"value":{"Value":"v"},"language":{"Value":"c++"}}});
    let document = serde_json::from_value::<Document>(valid.clone()).unwrap();
    assert!(document.parse_options().inline_code_info);
    valid["options"]["inlineCodeInfo"] = json!(false);
    assert!(serde_json::from_value::<Document>(valid.clone()).is_err());
    // The options are flat: an old `constructs` object is ignored, as unknown keys are.
    valid["options"]["constructs"] = json!({ "inlineCodeInfo": true });
    assert!(serde_json::from_value::<Document>(valid.clone()).is_err());
    // Without options, a document is valid under the default ones, which read a language.
    valid.as_object_mut().unwrap().remove("options");
    serde_json::from_value::<Document>(valid).unwrap();
    let mut plain = base.clone();
    plain.as_object_mut().unwrap().remove("options");
    let document = serde_json::from_value::<Document>(plain).unwrap();
    assert_eq!(
        document.parse_options(),
        &base_markdown::ParseOptions::default()
    );
    for value in [json!({"Value":"<b\nc=\"d\">"}), json!({"Value":""})] {
        let mut valid = base.clone();
        valid["nodes"][text]["kind"] = json!({"Html":{"value":value,"block":false}});
        serde_json::from_value::<Document>(valid).unwrap();
    }
    let mut unseen = base.clone();
    unseen["nodes"][0]["first_child"] = Value::Null;
    cases.push(unseen);
    let mut empty = base.clone();
    empty["nodes"] = json!([]);
    cases.push(empty);
    let mut duplicate = base.clone();
    duplicate["nodes"][text]["next_sibling"] = json!(text + 1);
    cases.push(duplicate);
    let mut missing_syntax = base.clone();
    missing_syntax["syntax"] = spelled(998, Value::Null);
    cases.push(missing_syntax);
    let mut wrong_syntax = base.clone();
    wrong_syntax["syntax"] = spelled(0, json!({"Code":{"info":{"Value":"x"}}}));
    cases.push(wrong_syntax);
    let mut bad_zero = base.clone();
    bad_zero["nodes"][0]["first_child"] = json!(0);
    cases.push(bad_zero);
    for (index, wire) in cases.into_iter().enumerate() {
        assert!(
            serde_json::from_value::<Document>(wire.clone()).is_err(),
            "case {}: {}",
            index,
            wire
        );
    }
}

/// A stored list whose start has more than 9 digits, which the parser never stores, is an invalid
/// value, as it is when edited or built (#496).
#[test]
fn a_stored_list_start_of_ten_digits_is_rejected() {
    let document =
        Document::parse("1. a\n".to_owned(), &base_markdown::ParseOptions::default()).unwrap();
    let stored = serde_json::to_value(&document).unwrap();
    let list = stored["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .position(|node| node["kind"]["Start"]["List"].is_object())
        .unwrap();
    for (start, valid) in [(999_999_999_u64, true), (1_000_000_000, false)] {
        let mut wire = stored.clone();
        wire["nodes"][list]["kind"]["Start"]["List"]["start"] = json!(start);
        assert_eq!(
            serde_json::from_value::<Document>(wire).is_ok(),
            valid,
            "{start}"
        );
    }
}

#[test]
fn alignment_and_configuration_values_round_trip() {
    use base_markdown::AlignKind;
    for (value, wire) in [
        (AlignKind::None, json!(null)),
        (AlignKind::Left, json!("left")),
        (AlignKind::Right, json!("right")),
        (AlignKind::Center, json!("center")),
    ] {
        assert_eq!(serde_json::to_value(value).unwrap(), wire);
        assert_eq!(serde_json::from_value::<AlignKind>(wire).unwrap(), value);
    }
    assert!(serde_json::from_str::<AlignKind>("\"invalid\"").is_err());
    let options = Options::gfm();
    let wire = serde_json::to_string(&options).unwrap();
    let restored: Options = serde_json::from_str(&wire).unwrap();
    assert_eq!(serde_json::to_string(&restored).unwrap(), wire);
}

#[test]
fn extension_configuration_uses_syntax_names() {
    let mut options = Options::gfm();
    options.compile.footnote_back_label = Some("Back to the note".into());
    options.compile.footnote_clobber_prefix = Some("notes-".into());
    options.compile.footnote_label = Some("Notes".into());
    options.compile.footnote_label_attributes = Some("class=\"notes\"".into());
    options.compile.footnote_label_tag_name = Some(base_markdown::HtmlTagName::new("h3").unwrap());
    options.compile.task_list_item_checkable = true;
    let wire = serde_json::to_value(&options).unwrap();
    for key in ["autolinkLiteral", "footnote", "table", "taskListItem"] {
        assert_eq!(wire["parse"][key], true, "{key}");
    }
    assert_eq!(wire["parse"]["strikethrough"], "singleOrDouble");
    for (key, expected) in [
        ("footnoteBackLabel", json!("Back to the note")),
        ("footnoteClobberPrefix", json!("notes-")),
        ("footnoteLabel", json!("Notes")),
        ("footnoteLabelAttributes", json!("class=\"notes\"")),
        ("footnoteLabelTagName", json!("h3")),
        ("taskListItemCheckable", json!(true)),
        ("tagfilter", json!(true)),
    ] {
        assert_eq!(wire["compile"][key], expected, "{key}");
    }
    for object in [&wire["parse"], &wire["compile"]] {
        assert!(object
            .as_object()
            .unwrap()
            .keys()
            .all(|key| !key.starts_with("gfm")));
    }
    let restored: Options = serde_json::from_value(wire.clone()).unwrap();
    assert_eq!(serde_json::to_value(&restored).unwrap(), wire);
    let source = "note[^a]\n\n[^a]: explanation\n\n- [x] done";
    let html = base_markdown::to_html_with_options(source, &restored);
    assert!(html.contains("<h3 id=\"footnote-label\" class=\"notes\">Notes</h3>"));
    assert!(html.contains("id=\"notes-fn-a\""));
    assert!(html.contains("aria-label=\"Back to the note\""));
    assert!(!html.contains("disabled=\"\""));
}

/// Parse options serialize flat, one camel-case key for each extension, and a missing key takes
/// its default. An old `constructs` object, from before the extensions moved onto the options,
/// is ignored, as unknown keys are.
#[test]
fn parse_options_serialize_flat() {
    use base_markdown::{ParseOptions, Strikethrough};
    assert_eq!(
        serde_json::to_value(ParseOptions::default()).unwrap(),
        json!({
            "frontmatter": true,
            "autolinkLiteral": true,
            "footnote": true,
            "strikethrough": "double",
            "inlineCodeInfo": true,
            "htmlBlockBlankLines": true,
            "htmlTagNamespaces": true,
            "unboundReferences": true,
            "table": true,
            "taskListItem": true,
        })
    );
    for options in [
        ParseOptions::commonmark(),
        ParseOptions::gfm(),
        ParseOptions::default(),
    ] {
        let wire = serde_json::to_value(&options).unwrap();
        assert!(wire.get("constructs").is_none(), "{}", wire);
        assert_eq!(
            serde_json::from_value::<ParseOptions>(wire).unwrap(),
            options
        );
    }
    let table: ParseOptions = serde_json::from_value(json!({ "table": false })).unwrap();
    assert_eq!(
        table,
        ParseOptions {
            table: false,
            ..ParseOptions::default()
        }
    );
    let old: ParseOptions = serde_json::from_value(json!({
        "constructs": { "table": false, "strikethrough": "off" },
    }))
    .unwrap();
    assert_eq!(old, ParseOptions::default());
    assert_eq!(old.strikethrough, Strikethrough::Double);
    let options: Options =
        serde_json::from_value(json!({ "parse": { "footnote": false } })).unwrap();
    assert!(!options.parse.footnote && options.parse.table);
}

/// The HTML extensions are under camel-case keys, and on by default.
#[test]
fn html_extension_configuration_uses_camel_case_keys() {
    use base_markdown::ParseOptions;
    for (options, on) in [
        (ParseOptions::default(), true),
        (ParseOptions::gfm(), false),
        (ParseOptions::commonmark(), false),
    ] {
        let wire = serde_json::to_value(&options).unwrap();
        for key in ["htmlBlockBlankLines", "htmlTagNamespaces"] {
            assert_eq!(wire[key], on, "{key}");
        }
        assert_eq!(
            serde_json::from_value::<ParseOptions>(wire).unwrap(),
            options
        );
    }
    // Stored options without the keys read them as on.
    let options: ParseOptions = serde_json::from_value(json!({})).unwrap();
    assert!(options.html_block_blank_lines && options.html_tag_namespaces);
    let off: ParseOptions = serde_json::from_value(json!({
        "htmlBlockBlankLines": false,
        "htmlTagNamespaces": false,
    }))
    .unwrap();
    assert!(!off.html_block_blank_lines && !off.html_tag_namespaces);
    // A document's options decide whether its namespaced tags are valid.
    let document = Document::parse("<svg:circle/>\n".to_owned(), &ParseOptions::default()).unwrap();
    let mut wire = serde_json::to_value(&document).unwrap();
    serde_json::from_value::<Document>(wire.clone()).unwrap();
    wire["options"]["htmlTagNamespaces"] = json!(false);
    assert!(serde_json::from_value::<Document>(wire).is_err());
}

/// One `footnote` key switches footnote definitions and calls.
#[test]
fn footnote_configuration_uses_one_key() {
    use base_markdown::ParseOptions;
    for options in [
        ParseOptions::commonmark(),
        ParseOptions::gfm(),
        ParseOptions::default(),
    ] {
        let wire = serde_json::to_value(&options).unwrap();
        assert_eq!(wire["footnote"], options.footnote);
        assert_eq!(
            serde_json::from_value::<ParseOptions>(wire).unwrap(),
            options
        );
    }
    let off: ParseOptions = serde_json::from_value(json!({ "footnote": false })).unwrap();
    assert_eq!(
        off,
        ParseOptions {
            footnote: false,
            ..ParseOptions::default()
        }
    );
}

#[test]
fn strikethrough_configuration_is_one_construct() {
    use base_markdown::{ParseOptions, Strikethrough};
    for (value, wire) in [
        (Strikethrough::Off, json!("off")),
        (Strikethrough::Double, json!("double")),
        (Strikethrough::SingleOrDouble, json!("singleOrDouble")),
    ] {
        assert_eq!(serde_json::to_value(value).unwrap(), wire);
        assert_eq!(
            serde_json::from_value::<Strikethrough>(wire).unwrap(),
            value
        );
    }
    for (options, wire) in [
        (ParseOptions::commonmark(), "off"),
        (ParseOptions::default(), "double"),
        (ParseOptions::gfm(), "singleOrDouble"),
    ] {
        let value = serde_json::to_value(&options).unwrap();
        assert_eq!(value["strikethrough"], wire);
        assert!(value.get("strikethroughSingleTilde").is_none());
        assert_eq!(
            serde_json::from_value::<ParseOptions>(value).unwrap(),
            options
        );
    }
    // A missing setting takes the default, two tildes.
    let options: ParseOptions = serde_json::from_value(json!({})).unwrap();
    assert_eq!(options.strikethrough, Strikethrough::Double);
    // A boolean is not a setting, nor is an unknown name.
    for value in [json!(true), json!(false), json!("single")] {
        assert!(
            serde_json::from_value::<ParseOptions>(json!({ "strikethrough": value })).is_err(),
            "{}",
            value
        );
    }
    // The removed `strikethroughSingleTilde` key is ignored, as unknown keys are.
    let options: ParseOptions =
        serde_json::from_value(json!({ "strikethroughSingleTilde": true })).unwrap();
    assert_eq!(options, ParseOptions::default());
    // A stored document holds strikethrough only under options that read it.
    let document = Document::parse("~~a~~".to_owned(), &ParseOptions::default()).unwrap();
    let mut wire = serde_json::to_value(&document).unwrap();
    for (value, valid) in [
        (json!("off"), false),
        (json!("double"), true),
        (json!("singleOrDouble"), true),
    ] {
        wire["options"]["strikethrough"] = value.clone();
        assert_eq!(
            serde_json::from_value::<Document>(wire.clone()).is_ok(),
            valid,
            "{value}"
        );
    }
}

#[test]
fn alignment_deserialization_accepts_byte_labels_and_optional_none() {
    use base_markdown::AlignKind;
    use serde::{
        de::value::{BytesDeserializer, Error, UnitDeserializer},
        Deserialize,
    };

    for (bytes, expected) in [
        (b"left".as_slice(), AlignKind::Left),
        (b"right".as_slice(), AlignKind::Right),
        (b"center".as_slice(), AlignKind::Center),
    ] {
        assert_eq!(
            AlignKind::deserialize(BytesDeserializer::<Error>::new(bytes)).unwrap(),
            expected
        );
    }
    let error = AlignKind::deserialize(BytesDeserializer::<Error>::new(b"invalid")).unwrap_err();
    assert!(error
        .to_string()
        .contains("'left', 'right', 'center' or null"));
    assert_eq!(
        AlignKind::deserialize(UnitDeserializer::<Error>::new()).unwrap(),
        AlignKind::None
    );
    // An optional representation signals visit_none rather than JSON's visit_unit.
    struct NoneDeserializer;
    impl<'de> serde::Deserializer<'de> for NoneDeserializer {
        type Error = Error;
        fn deserialize_any<V: serde::de::Visitor<'de>>(
            self,
            visitor: V,
        ) -> Result<V::Value, Self::Error> {
            visitor.visit_none()
        }
        serde::forward_to_deserialize_any! {
            bool i8 i16 i32 i64 u8 u16 u32 u64 f32 f64 char str string bytes byte_buf
            option unit unit_struct newtype_struct seq tuple tuple_struct map struct enum identifier ignored_any
        }
    }
    assert_eq!(
        AlignKind::deserialize(NoneDeserializer).unwrap(),
        AlignKind::None
    );
}

#[test]
fn text_deserialization_rejects_unknown_variants_and_invalid_ranges() {
    for wire in [
        json!({"Unknown":"x"}),
        json!({"Source":{"start":"invalid","end":2}}),
        json!({"Value":null}),
    ] {
        assert!(serde_json::from_value::<Text<'static>>(wire).is_err());
    }
}

/// A code block info string that cannot be written, an empty one, is rejected when deserialized
/// as when assigned (#144). The stored form is the whole info string, `info`, and a `Code` syntax
/// is no longer read (#188).
#[test]
fn serialized_code_info_strings_that_cannot_be_written_are_rejected() {
    let document = Document::parse("```x\n```\n".to_owned(), &Options::default().parse).unwrap();
    let base = serde_json::to_value(document).unwrap();
    let code = base["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .position(|node| node["kind"].get("CodeBlock").is_some())
        .unwrap();
    assert_eq!(
        base["nodes"][code]["kind"]["CodeBlock"]["info"],
        json!({"Source":{"start":3,"end":4}})
    );
    let with = |info: Value| {
        let mut wire = base.clone();
        wire["nodes"][code]["kind"]["CodeBlock"]["info"] = info;
        serde_json::from_value::<Document>(wire)
    };
    for info in [json!({"Value":""}), json!({"Source":{"start":3,"end":3}})] {
        let result = with(info.clone());
        assert!(
            result
                .as_ref()
                .is_err_and(|error| error.to_string().contains("invalid event value")),
            "{}: {:?}",
            info,
            result
        );
    }
    for info in [
        json!({"Value":"x \ta"}),
        json!({"Value":" x"}),
        json!({"Source":{"start":3,"end":4}}),
        Value::Null,
    ] {
        with(info).unwrap();
    }
    // The former `Code` syntax is rejected, as is any other syntax for code.
    for (syntax, error) in [
        (
            json!({"Code":{"info":{"Value":"x"}}}),
            "unknown variant `Code`",
        ),
        (json!({"Link":{"form":"explicit"}}), "invalid source range"),
    ] {
        let mut wire = base.clone();
        wire["syntax"] = spelled(code, syntax);
        let result = serde_json::from_value::<Document>(wire);
        assert!(
            result
                .as_ref()
                .is_err_and(|e| e.to_string().contains(error)),
            "{:?}",
            result
        );
    }
}

// A document stores a reference by name, so its wire form has no destination, and a resolved one,
// whose destination would not follow its definitions, is rejected.
#[test]
fn references_are_stored_by_name() {
    let document = Document::parse(
        String::from("[a][x]\n\n[x]: /u \"t\"\n"),
        &Options::gfm().parse,
    )
    .unwrap();
    let mut wire = serde_json::to_value(&document).unwrap();
    let link = &wire["nodes"][2]["kind"]["Start"]["Link"];
    assert_eq!(
        link,
        &json!({"Reference": {"kind": "full", "label": {"Source": {"start": 4, "end": 5}}}})
    );
    let restored: Document = serde_json::from_value(wire.clone()).unwrap();
    assert_eq!(html(&restored), "<p><a href=\"/u\" title=\"t\">a</a></p>\n");
    let resolved = EventKind::Start(Tag::Link(Target::Resolved(Box::new(Resolved {
        reference: Reference {
            kind: ReferenceKind::Full,
            label: Text::Literal("x"),
        },
        destination: Text::Literal("/v"),
        title: None,
    }))));
    wire["nodes"][2]["kind"] = serde_json::to_value(&resolved).unwrap();
    let error = serde_json::from_value::<Document>(wire).unwrap_err();
    assert!(
        error.to_string().contains("invalid"),
        "{:?}",
        error.to_string()
    );
}

/// A footnote label tag name is checked when it is deserialized, so a name that would add an
/// attribute is refused, and a valid one round trips as a string.
#[test]
fn footnote_label_tag_names_are_checked_when_deserialized() {
    for name in [
        "h2 onclick=alert(1)",
        "img src=x onerror=alert(1)",
        "h2/onmouseover=alert(1)",
        "",
    ] {
        let error = serde_json::from_value::<Options>(json!({
            "compile": { "footnoteLabelTagName": name }
        }))
        .unwrap_err();
        assert!(
            error.to_string().contains("an HTML tag name is"),
            "{:?}: {}",
            name,
            error
        );
    }
    let options: Options = serde_json::from_value(json!({
        "compile": { "footnoteLabelTagName": "my-label" }
    }))
    .unwrap();
    assert_eq!(
        options
            .compile
            .footnote_label_tag_name
            .as_ref()
            .map(base_markdown::HtmlTagName::as_str),
        Some("my-label")
    );
    assert_eq!(
        serde_json::to_value(&options).unwrap()["compile"]["footnoteLabelTagName"],
        "my-label"
    );
}

/// An item's spread is in its kind, so serializing keeps it, and a document serialized before it
/// was recorded, whose items have no `spread`, reads as having none, so normalizing makes a loose
/// list of one item tight where no two of its blocks need a blank line (`context/document.md`). An
/// item's syntax is only its number, so JSON that holds other syntax for one, as written before, a
/// spread or a disconnection, does not load.
#[test]
fn an_items_spread_is_serialized_and_item_syntax_does_not_load() {
    let parsed = Document::parse("- a\n\n  - b\n".to_owned(), &Options::gfm().parse).unwrap();
    let spread = |document: &Document<String>| {
        document.descendants(document.root()).any(|id| {
            matches!(
                document.node(id).unwrap().kind,
                EventKind::Start(Tag::Item { spread: true, .. })
            )
        })
    };
    let mut value = serde_json::to_value(&parsed).unwrap();
    let loaded: Document<String> = serde_json::from_value(value.clone()).unwrap();
    assert!(spread(&loaded));
    let mut at = None;
    for (index, node) in value["nodes"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .enumerate()
    {
        if let Some(item) = node
            .pointer_mut("/kind/Start/Item")
            .and_then(Value::as_object_mut)
        {
            item.remove("spread").unwrap();
            at = Some(index);
        }
    }
    let older: Document<String> = serde_json::from_value(value.clone()).unwrap();
    assert!(!spread(&older));
    let html = |document: &Document<String>| {
        let mut html = String::new();
        document
            .render_html(&Default::default(), &mut html)
            .unwrap();
        html
    };
    assert_eq!(html(&older), html(&parsed));
    let older = support::normalized(older);
    assert_eq!(base_markdown::to_markdown(&older).unwrap(), "- a\n  - b\n");
    assert!(html(&parsed).contains("<p>a</p>") && !html(&older).contains("<p>"));
    for syntax in [json!({ "ListItem": { "spread": true } }), Value::Null] {
        value["syntax"] = spelled(at.unwrap(), syntax);
        assert!(serde_json::from_value::<Document<String>>(value.clone()).is_err());
    }
}

/// Explicit spellings are written as a table: a slot for each node up to the last one spelled,
/// 0 where it has no entry, and its source spells it, and otherwise one more than the index of
/// its entry, which says how it is spelled. Each entry is one slot's.
#[test]
fn explicit_spellings_are_a_table_of_slots_and_entries() {
    let source = "<https://a>\n\n```\nx\n```\n";
    let document = Document::parse(source.to_owned(), &Options::gfm().parse).unwrap();
    let find = |document: &Document<String>, wanted: fn(&EventKind<'_>) -> bool| {
        document
            .descendants(document.root())
            .find(|&id| wanted(&document.node(id).unwrap().kind))
            .unwrap()
    };
    let link = find(&document, |kind| {
        matches!(kind, EventKind::Start(Tag::Link { .. }))
    });
    let code = find(&document, |kind| {
        matches!(kind, EventKind::CodeBlock { .. })
    });
    // A node's arena index, one less than its serialized ID.
    let index = |id| serde_json::to_value(id).unwrap().as_u64().unwrap() as usize - 1;
    let (link_at, code_at) = (index(link), index(code));
    let explicit = Some(NodeSyntax::Link {
        form: LinkForm::Explicit,
    });
    // A node keeps its entry, which spelling it again writes in place.
    let mut editor = document.edit(MarkdownOptions::default());
    for _ in 0..3 {
        editor.set_syntax(link, explicit.clone()).unwrap();
        editor.set_syntax(code, None).unwrap();
        editor.set_syntax(code, explicit.clone()).unwrap_err();
        editor.set_syntax(link, None).unwrap();
    }
    editor.set_syntax(link, explicit.clone()).unwrap();
    let document = editor.commit();
    let value = serde_json::to_value(&document).unwrap();
    let mut slots = vec![json!(0); code_at + 1];
    slots[link_at] = json!(1);
    slots[code_at] = json!(2);
    assert_eq!(
        value["syntax"],
        json!({
            "slots": slots,
            "entries": [{"Explicit": {"Link": {"form": "explicit"}}}, "Nothing"],
        })
    );
    let restored: Document = serde_json::from_value(value.clone()).unwrap();
    assert_eq!(restored.syntax(link), explicit);
    assert_eq!(restored.syntax(code), None);
    assert_eq!(serde_json::to_value(&restored).unwrap(), value);
    // A document serialized with no explicit spelling in the earlier form, an empty map, reads
    // as one with none, and the earlier form of a spelling, a map from node IDs, is refused.
    let mut older = value.clone();
    older["syntax"] = json!({});
    let older: Document = serde_json::from_value(older).unwrap();
    assert_eq!(older.syntax(code), None);
    // Slots that are all 0 hold no entry, so each node is spelled by its source, as parsed, and
    // they read back as they are.
    let parsed = Document::parse(source.to_owned(), &Options::gfm().parse).unwrap();
    for slots in [json!([0]), json!([0, 0, 0])] {
        let mut zeros = value.clone();
        zeros["syntax"] = json!({"slots": slots, "entries": []});
        let read: Document = serde_json::from_value(zeros.clone()).unwrap();
        assert_eq!(read.syntax(link), parsed.syntax(link));
        assert_eq!(read.syntax(code), parsed.syntax(code));
        assert_eq!(serde_json::to_value(&read).unwrap(), zeros);
    }
    let mut cases = Vec::new();
    for syntax in [
        json!({ (code_at + 1).to_string(): null }),
        // A slot that holds no entry.
        json!({"slots": [0, 2], "entries": ["Nothing"]}),
        // Two slots that hold one entry.
        json!({"slots": [0, 0, 1, 1], "entries": ["Nothing"]}),
        // An entry that no slot holds.
        json!({"slots": [], "entries": ["Nothing"]}),
        json!({"slots": [0, 0], "entries": ["Nothing"]}),
    ] {
        let mut wire = value.clone();
        wire["syntax"] = syntax;
        cases.push(wire);
    }
    for wire in cases {
        assert!(
            serde_json::from_value::<Document>(wire.clone()).is_err(),
            "{}",
            wire
        );
    }
}

/// A freed node is stored as `null`, a slot that holds no node, with any spelling entry it kept,
/// and reads back freed; a freed root, or a link to a freed node, is refused.
#[test]
fn freed_nodes_are_stored_as_null() {
    // Without `unbound_references`, so that an unbound shortcut becomes text.
    let mut options = Options::default().parse;
    options.unbound_references = false;
    let document = Document::parse("x [a]\n\n[a]: /u\n".to_owned(), &options).unwrap();
    let root = document.root();
    let find = |document: &Document<String>, wanted: fn(&EventKind<'_>) -> bool| {
        document
            .descendants(document.root())
            .find(|&id| wanted(&document.node(id).unwrap().kind))
            .unwrap()
    };
    let link = find(&document, |kind| {
        matches!(kind, EventKind::Start(Tag::Link { .. }))
    });
    let text = find(&document, |kind| matches!(kind, EventKind::Text(_)));
    let definition = find(&document, |kind| {
        matches!(kind, EventKind::Definition { .. })
    });
    let mut editor = document.edit(MarkdownOptions::default());
    editor
        .set_syntax(
            link,
            Some(NodeSyntax::Link {
                form: LinkForm::Explicit,
            }),
        )
        .unwrap();
    // The document is serialized once committed, as a session's is not.
    let document = editor.commit();
    let spelling = serde_json::to_value(&document).unwrap()["syntax"]["entries"][0].clone();
    assert_ne!(spelling, json!("Nothing"));
    // Unbound, the reference becomes text, which is joined into the text before it, and freed.
    let mut editor = document.edit(MarkdownOptions::default());
    editor.detach(definition).unwrap();
    editor.normalize();
    assert!(editor.view().node(link).is_none());
    // The commit frees the detached definition too, and its own normalize changes nothing.
    let document = support::session::commit_unchanged(editor);
    assert!(document.node(link).is_none());
    assert!(document.node(definition).is_none());
    let index = |id| serde_json::to_value(id).unwrap().as_u64().unwrap() as usize - 1;
    let value = serde_json::to_value(&document).unwrap();
    assert_eq!(value["nodes"][index(link)], Value::Null);
    assert_eq!(value["syntax"]["slots"][index(link)], json!(1));
    // Freeing empties the entry, which the slot still holds.
    assert_eq!(value["syntax"]["entries"][0], json!("Nothing"));
    let restored: Document = serde_json::from_value(value.clone()).unwrap();
    assert!(restored.node(link).is_none());
    assert_eq!(restored.syntax(link), None);
    assert_eq!(html(&restored), html(&document));
    assert_eq!(serde_json::to_value(&restored).unwrap(), value);
    let mut cases = Vec::new();
    let mut root_freed = value.clone();
    root_freed["nodes"][index(root)] = Value::Null;
    cases.push(root_freed);
    let mut linked = value.clone();
    linked["nodes"][index(text)]["next_sibling"] = json!(index(link) + 1);
    cases.push(linked);
    // A stored end, even one shaped as a freed node is kept, is refused, not read as freed.
    let mut end = value.clone();
    end["nodes"][index(link)] = json!({
        "kind": {"End": "Document"},
        "span": {"start": 0, "end": 0},
        "parent": null,
        "first_child": null,
        "next_sibling": null,
    });
    cases.push(end);
    // A freed node's entry spells nothing, so one that spells something is refused.
    let mut spelled = value.clone();
    spelled["syntax"]["entries"][0] = spelling;
    cases.push(spelled);
    for wire in cases {
        assert!(
            serde_json::from_value::<Document>(wire.clone()).is_err(),
            "{}",
            wire
        );
    }
}
