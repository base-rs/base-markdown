// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

mod support;
use base_markdown::stream::EventKind;
use base_markdown::{
    CodeFence, Document, MarkdownOptions, NodeId, NodeRef, NodeSyntax, ParseOptions, View,
};
use pretty_assertions::assert_eq;
use support::session::Read;

fn code(source: &str, options: &ParseOptions) -> EventKind<'static> {
    let document = Document::parse(source, options).unwrap();
    let kind = document
        .slots()
        .flatten()
        .find(|node| matches!(node.kind, EventKind::CodeBlock { .. }))
        .expect("code block")
        .kind
        .clone();
    kind
}
fn fence(kind: &EventKind<'_>) -> Option<CodeFence> {
    match kind {
        EventKind::CodeBlock { fence, .. } => *fence,
        _ => None,
    }
}
fn node_fence<B, S: AsRef<str>>(node: NodeRef<'_, B, S>) -> Option<CodeFence> {
    fence(node.kind()).or_else(|| match node.syntax() {
        Some(NodeSyntax::Frontmatter { fence, .. }) => Some(fence),
        _ => None,
    })
}
// `node_fence` of the node that `id` names in a session's tree.
fn view_fence<'id, S: AsRef<str>>(view: View<'_, 'id, S>, id: NodeId<'id>) -> Option<CodeFence> {
    node_fence(view.node(id).unwrap())
}

#[test]
fn opening_fences_match_markly_character_length_and_indent() {
    for (source, character, length, indent) in [
        ("```ruby\nputs 'wow'\n```", '`', 3, 0),
        ("  ~~~~ruby\n  puts 'wow'\n  ~~~~", '~', 4, 2),
        (" ```\ncode\n`````", '`', 3, 1),
        ("   ~~~~~\ncode\n~~~~~", '~', 5, 3),
        ("````rust", '`', 4, 0),
        ("~~~ \t", '~', 3, 0),
        ("```\r\ncode\r\n```", '`', 3, 0),
        ("~~~\rcode\r~~~", '~', 3, 0),
        ("before\n\n  ```\ncode\n```", '`', 3, 2),
        ("\u{feff}```\ncode\n```", '`', 3, 0),
    ] {
        let node = code(source, &ParseOptions::default());
        let expected = CodeFence {
            character,
            length,
            indent,
        };
        assert_eq!(fence(&node), Some(expected), "{source:?}");
        assert!(matches!(node, EventKind::CodeBlock {fence:Some(actual),..} if actual==expected));
    }
    let opening = "~".repeat(300);
    let source = format!("{opening}\ncode\n{opening}");
    assert_eq!(
        fence(&code(&source, &ParseOptions::default()))
            .unwrap()
            .length,
        300
    );
}

#[test]
fn indentation_excludes_container_prefixes_and_expands_tabs() {
    for (source, indent) in [
        ("> ```\n> code\n> ```", 0),
        (">  ```\n> code\n> ```", 1),
        (">   ```\n> code\n> ```", 2),
        ("> \t~~~\n> code\n> ~~~", 2),
        (">\t~~~\n> code\n> ~~~", 2),
        ("- ```\n  code\n  ```", 0),
        ("-   ```\n    code\n    ```", 0),
        ("- item\n\n    ```\n    code\n    ```", 2),
        ("> -   ~~~\n>     code\n>     ~~~", 0),
    ] {
        assert_eq!(
            fence(&code(source, &ParseOptions::default()))
                .unwrap()
                .indent,
            indent,
            "{source:?}"
        );
    }
}

#[test]
fn unfenced_nodes_have_no_code_fence() {
    let node = code("    puts 'wow'", &ParseOptions::default());
    assert_eq!(fence(&node), None);
    let document = Document::parse("# Heading\n\n`code`", &ParseOptions::default()).unwrap();
    for node in document.root().descendants() {
        assert_eq!(node_fence(node), None);
    }
    let kind = EventKind::CodeBlock {
        value: "created without source".to_string().into(),
        info: None,
        fence: None,
        unclosed: false,
    };
    assert_eq!(fence(&kind), None);
}

#[test]
fn frontmatter_exposes_its_existing_opening_fence() {
    let options = ParseOptions {
        frontmatter: true,
        ..ParseOptions::default()
    };
    for (source, character, length) in [
        ("---\nyaml: body\n---", '-', 3),
        ("+++\ntoml = 1\n+++", '+', 3),
        ("--- json\n{}\n---", '-', 3),
        ("+++ custom\nraw\n+++", '+', 3),
        ("````json\n{}\n`````", '`', 4),
        ("~~~~~json\n{}\n~~~~~", '~', 5),
    ] {
        let document = Document::parse(source, &options).unwrap();
        assert_eq!(
            node_fence(
                // Frontmatter belongs to the root; a code block is its first child.
                if document.frontmatter().is_some() {
                    document.root()
                } else {
                    document.root().first_child().unwrap()
                }
            ),
            Some(CodeFence {
                character,
                length,
                indent: 0
            })
        );
    }
}

#[test]
fn detached_and_edited_nodes_keep_fence_metadata() {
    let source = "  ~~~~ruby\n  puts 'wow'\n  ~~~~";
    let document = Document::parse(source, &ParseOptions::default()).unwrap();
    let (document, expected) = document.edit(MarkdownOptions::default(), |mut document| {
        let root = document.root_id();
        let children = document.extract_children(root).unwrap();
        let node = children[0];
        let expected = Some(CodeFence {
            character: '~',
            length: 4,
            indent: 2,
        });
        assert_eq!(view_fence(document.view(), node), expected);
        let EventKind::CodeBlock { fence, .. } = *document.view().node(node).unwrap().kind() else {
            panic!("code block");
        };
        document
            .set_kind(
                node,
                EventKind::CodeBlock {
                    value: "edited\n".to_string().into(),
                    info: Some("python".to_string().into()),
                    fence,
                    unclosed: false,
                },
            )
            .unwrap();
        document.set_syntax(node, None).unwrap();
        assert_eq!(view_fence(document.view(), node), expected);
        // A session's view writes no Markdown, and its commit leaves a detached node behind, so the
        // node is written attached again, once committed.
        document.attach(root, node, None).unwrap();
        (document.commit(), expected)
    });
    let node = document.root().first_child().unwrap();
    assert_eq!(node_fence(node), expected);
    assert_eq!(
        support::fixture::to_markdown_node(&document, node, &Default::default()).unwrap(),
        "```python\nedited\n```\n"
    );
}
