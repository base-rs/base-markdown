// Released under the MIT License.
// Copyright, 2024, by Bnchi.
// Copyright, 2024-2025, by Titus Wormer.
// Copyright, 2025, by bnchi.
// Copyright, 2026-2027, by Samuel Williams.

mod support;
use base_markdown::markdown::Options;
use pretty_assertions::assert_eq;
use support::fixture::{to_markdown as to, to_markdown_with_options as to_md_with_opts};
use support::fixture::{Emphasis, Node, Paragraph, Text};

#[test]
fn emphasis() {
    assert_eq!(
        to(&Node::Emphasis(Emphasis {
            children: Vec::new(),
            position: None
        }))
        .unwrap(),
        "",
        "should remove an empty emphasis when normalizing"
    );

    assert_eq!(
        to(&Node::Emphasis(Emphasis {
            children: vec![Node::Text(Text {
                value: String::from("a"),
                position: None,
            })],
            position: None
        }))
        .unwrap(),
        "*a*\n",
        "should support an emphasis w/ children"
    );

    assert_eq!(
        to_md_with_opts(
            &Node::Emphasis(Emphasis {
                children: vec![Node::Text(Text {
                    value: String::from("a"),
                    position: None,
                })],
                position: None
            }),
            &Options {
                emphasis: '_',
                ..Default::default()
            }
        )
        .unwrap(),
        "_a_\n",
        "should support an emphasis w/ underscores when `emphasis: \"_\"`"
    );

    assert_eq!(
        to(&Node::Paragraph(Paragraph {
            children: vec![
                Node::Text(Text {
                    value: String::from("𝄞"),
                    position: None
                }),
                Node::Emphasis(Emphasis {
                    children: vec![Node::Text(Text {
                        value: String::from("a"),
                        position: None,
                    })],
                    position: None
                })
            ],
            position: None
        }))
        .unwrap(),
        "𝄞*a*\n",
        "should support non-ascii before emphasis"
    );

    assert_eq!(
        to(&Node::Paragraph(Paragraph {
            children: vec![
                Node::Emphasis(Emphasis {
                    children: vec![Node::Text(Text {
                        value: String::from("a"),
                        position: None,
                    })],
                    position: None
                }),
                Node::Text(Text {
                    value: String::from("𝄞"),
                    position: None
                }),
            ],
            position: None
        }))
        .unwrap(),
        "*a*𝄞\n",
        "should support non-ascii after emphasis"
    );
}
