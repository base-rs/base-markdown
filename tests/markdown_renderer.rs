// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

mod support;
use base_markdown::{Document, MarkdownOptions, ParseOptions};
use pretty_assertions::assert_eq;
use support::fixture::Node;
use support::fixture::{to_markdown as markdown, to_markdown_with_options};
use support::session::Read;

fn parse(
    source: &str,
    options: &ParseOptions,
) -> Result<Document, base_markdown::message::Message> {
    Ok(Document::parse(source.to_owned(), options).unwrap())
}

#[test]
fn serializes_a_markdown_document() -> Result<(), base_markdown::message::Message> {
    let node = parse(
        "# Hello *world*!\n\nA [link](/url).",
        &ParseOptions::default(),
    )?;

    assert_eq!(
        markdown(&node).unwrap(),
        "# Hello *world*!\n\nA [link](/url).\n"
    );

    Ok(())
}

#[test]
fn serializes_extracted_fragments() -> Result<(), base_markdown::message::Message> {
    let node = parse("**hello**", &ParseOptions::default())?;
    let node = node.edit(MarkdownOptions::default(), |mut node| {
        let root = node.root_id();
        let fragment = node.extract_children(root).expect("root has children");
        // Extracted, the fragment is out of the tree, and a session's view writes no Markdown,
        // while its commit leaves a detached node behind, so the fragment is written attached
        // again, once committed.
        assert_eq!(node.view().node(root).unwrap().children().count(), 0);
        assert_eq!(node.view().node(fragment[0]).unwrap().parent(), None);
        node.attach(root, fragment[0], None).unwrap();
        node.commit()
    });
    let paragraph = node.root().first_child().unwrap();

    assert_eq!(
        support::fixture::to_markdown_node(&node, paragraph, &Default::default()).unwrap(),
        "**hello**\n"
    );

    Ok(())
}

#[test]
fn serializes_inline_fragments_without_a_line_ending() -> Result<(), base_markdown::message::Message>
{
    let node = parse("a *b* [c](/d) `e`\r\n", &ParseOptions::default())?;
    let serialized: Vec<_> = node
        .root()
        .descendants()
        .map(|each| support::fixture::to_markdown_node(&node, each, &Default::default()).unwrap())
        .collect();

    assert_eq!(
        serialized,
        [
            "a *b* [c](/d) `e`\n",
            "a *b* [c](/d) `e`\n",
            // A fragment reads back on its own as the node in a paragraph, which would drop the
            // space at its end.
            "a&#x20;",
            "*b*",
            "b",
            "&#x20;",
            "[c](/d)",
            "c",
            "&#x20;",
            "`e`",
            "",
        ]
    );

    Ok(())
}

#[test]
fn renders_with_custom_markdown_options() -> Result<(), base_markdown::message::Message> {
    let node = parse("*hello*", &ParseOptions::default())?;
    let options = MarkdownOptions {
        emphasis: '_',
        ..Default::default()
    };
    assert_eq!(
        to_markdown_with_options(&node, &options).unwrap(),
        "_hello_\n"
    );

    Ok(())
}

#[test]
fn serializes_constructs() -> Result<(), base_markdown::message::Message> {
    let node = parse(
        "~~old~~\n\n| A | B |\n| :- | -: |\n| x | y |\n\nCall[^note].\n\n[^note]: Details.",
        &ParseOptions::gfm(),
    )?;

    assert_eq!(
        markdown(&node).unwrap(),
        "~~old~~\n\n| A | B |\n| :--- | ---: |\n| x | y |\n\nCall[^note].\n\n[^note]: Details.\n"
    );

    Ok(())
}

#[test]
fn serializes_frontmatter() -> Result<(), base_markdown::message::Message> {
    let options = ParseOptions {
        frontmatter: true,
        ..ParseOptions::default()
    };
    let node = parse("---\ntitle: Example\n---\n\nHello", &options)?;

    assert_eq!(
        markdown(&node).unwrap(),
        "---\ntitle: Example\n---\n\nHello\n"
    );

    Ok(())
}

#[test]
fn serializes_a_node_directly() {
    let node = Node::Text(support::fixture::Text {
        value: "hello".into(),
        position: None,
    });

    assert_eq!(markdown(&node).unwrap(), "hello\n");
}

#[test]
fn exposes_default_options_and_fallible_rendering() {
    let node = Node::Text(support::fixture::Text {
        value: "hello".into(),
        position: None,
    });
    assert_eq!(MarkdownOptions::default().bullet, '-');
    assert_eq!(markdown(&node).unwrap(), "hello\n");
}

#[test]
fn serialization_reports_invalid_options() {
    let node = parse("*hello*", &ParseOptions::default()).unwrap();
    let options = MarkdownOptions {
        emphasis: 'x',
        ..Default::default()
    };
    assert!(to_markdown_with_options(&node, &options).is_err());
}

#[test]
fn fallible_rendering_reports_invalid_markers() {
    let cases = [
        (
            "- item",
            MarkdownOptions {
                bullet: 'x',
                ..Default::default()
            },
        ),
        (
            "1. item",
            MarkdownOptions {
                bullet_ordered: 'x',
                ..Default::default()
            },
        ),
        (
            "- item",
            MarkdownOptions {
                bullet: '*',
                bullet_other: 'x',
                ..Default::default()
            },
        ),
        (
            "*emphasis*",
            MarkdownOptions {
                emphasis: 'x',
                ..Default::default()
            },
        ),
        (
            "**strong**",
            MarkdownOptions {
                strong: 'x',
                ..Default::default()
            },
        ),
        (
            "```rust\ncode\n```",
            MarkdownOptions {
                fence: 'x',
                ..Default::default()
            },
        ),
        (
            "[link](url \"title\")",
            MarkdownOptions {
                quote: 'x',
                ..Default::default()
            },
        ),
        (
            "---",
            MarkdownOptions {
                rule: 'x',
                ..Default::default()
            },
        ),
        (
            "---",
            MarkdownOptions {
                rule_repetition: 2,
                ..Default::default()
            },
        ),
    ];

    for (source, options) in cases {
        let node = parse(source, &ParseOptions::commonmark()).unwrap();
        assert!(
            to_markdown_with_options(&node, &options).is_err(),
            "{}",
            source
        );
    }
}

#[test]
fn formatting_options_are_checked_only_when_their_construct_is_serialized() {
    let options = base_markdown::MarkdownOptions {
        bullet: 'x',
        bullet_ordered: 'x',
        bullet_other: 'x',
        emphasis: 'x',
        strong: 'x',
        fence: 'x',
        quote: 'x',
        rule: 'x',
        rule_repetition: 0,
        ..base_markdown::MarkdownOptions::default()
    };
    let document =
        base_markdown::Document::parse("plain text", &base_markdown::ParseOptions::default())
            .unwrap();
    assert_eq!(
        support::fixture::to_markdown_with_options(&document, &options).unwrap(),
        "plain text\n"
    );
    for (source, options, reason) in [
        (
            "*text*",
            options.clone(),
            "Cannot serialize emphasis with `x` for `options.emphasis`, expected `*`, or `_`",
        ),
        (
            "[text](/url)",
            options.clone(),
            "Cannot serialize title with `x`  for `options.quote`, expected `\"`, or `'`",
        ),
        // A list item's fallback bullet is checked even in an ordered list.
        (
            "1. text",
            base_markdown::MarkdownOptions {
                bullet: 'x',
                ..base_markdown::MarkdownOptions::default()
            },
            "Cannot serialize items with `x` for `options.bullet`, expected `*`, `+`, or `-`",
        ),
    ] {
        let document =
            base_markdown::Document::parse(source, &base_markdown::ParseOptions::default())
                .unwrap();
        let error = support::fixture::to_markdown_with_options(&document, &options).unwrap_err();
        assert_eq!(error.reason, reason);
        assert_eq!(error.source, "mdast-util-to-markdown");
        assert_eq!(error.rule_id, "unexpected-marker");
        assert_eq!(error.span, None);
    }
}
