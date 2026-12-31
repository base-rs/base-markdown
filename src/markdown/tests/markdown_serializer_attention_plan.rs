// Released under the MIT License.
// Copyright, 2026-2027, by Samuel Williams.

//! The tests of `tests/markdown_serializer_attention_plan.rs` that write a tree that is not normalized (`super`).

#[allow(unused_imports)]
use super::{as_built, built, unsettled};
use crate::support;
use crate::tests::helpers::markdown_serializer_attention_plan::{
    check, emphasis, markers, root, same_tree, strong, text, writes_as,
};
use base_markdown::{LineWrapping, MarkdownOptions, ParseOptions};
use support::fixture::{
    Break, Delete, Heading, Html, InlineCode, List, ListItem, Node, Paragraph, Root,
};
use support::round_trip::{round_trip, Outcome};

#[test]
fn text_is_planned_as_it_is_written() {
    // Unwrapped, a line ending and the spaces after it are one space, which after a hard break
    // starts a line and is encoded, so it is punctuation next to the runs after it.
    let unwrap = |emphasis, strong| markers(emphasis, strong, LineWrapping::Unwrap);
    writes_as(
        &root(vec![
            strong(vec![hard_break()]),
            strong(vec![emphasis(vec![text("\n .")]), text("c")]),
        ]),
        &unwrap('_', '*'),
        "**\\\n&#x20;_._&#x63;**\n",
    );
    let tree = root(vec![emphasis(vec![strong(vec![
        hard_break(),
        delete(vec![text("\n "), text("`")]),
    ])])]);
    writes_as(&tree, &unwrap('_', '*'), "_**\\\n&#x20;~~\\`~~**_\n");
    writes_as(&tree, &unwrap('*', '_'), "*__\\\n&#x20;~~\\`~~__*\n");
    let item = Node::Root(Root {
        children: vec![Node::List(List {
            ordered: true,
            start: Some(1),
            spread: false,
            position: None,
            children: vec![Node::ListItem(ListItem {
                spread: false,
                checked: None,
                position: None,
                children: vec![Node::Paragraph(Paragraph {
                    position: None,
                    children: vec![strong(vec![
                        emphasis(vec![text(" \n"), delete(vec![text("_"), text("\n")])]),
                        Node::Html(Html {
                            value: "<!-- c -->".into(),
                            position: None,
                        }),
                    ])],
                })],
            })],
        })],
        position: None,
    });
    writes_as(
        &item,
        &unwrap('_', '_'),
        "1. &#x20;\n   __*~~\\_~~* <!-- c -->__\n",
    );
    // A space before the line ending at the end of the paragraph is written as it is, before the
    // line ending, which is encoded.
    writes_as(
        &root(vec![
            emphasis(vec![
                hard_break(),
                strong(vec![text("y"), delete(vec![hard_break(), text("b")])]),
            ]),
            text(" \n"),
        ]),
        &MarkdownOptions::default(),
        "*\\\n__&#x79;~~\\\nb~~__* &#xA;\n",
    );
    // A language character before code with a language is encoded, which keeps it out of the
    // language, so it is punctuation next to the run before it.
    writes_as(
        &root(vec![text("a"), strong(vec![text("a"), code("*", "rust")])]),
        &MarkdownOptions::default(),
        "&#x61;**&#x61;rust:`*`**\n",
    );
    writes_as(
        &root(vec![
            text("b"),
            emphasis(vec![text("a"), code(" a ", "rust")]),
        ]),
        &MarkdownOptions::default(),
        "&#x62;*&#x61;rust:`  a  `*\n",
    );
    // A space at the start of the content of an ATX heading would be stripped, so it is encoded,
    // as is the line ending after it, which unwrapping keeps at the edge of the heading, and
    // they are punctuation next to the runs after them.
    let heading = Node::Root(Root {
        children: vec![Node::Heading(Heading {
            depth: 2,
            position: None,
            children: vec![strong(vec![
                text(" \n"),
                emphasis(vec![delete(vec![text("a"), text("(")]), text(" \n")]),
                text("[."),
            ])],
        })],
        position: None,
    });
    writes_as(
        &heading,
        &unwrap('_', '_'),
        "## &#x20;&#xA;__*~~a(~~* \\[.__ ##\n",
    );
}

#[test]
fn chains_of_any_depth() {
    // Each level holds the one inside it and then text, so each shares its opening run with
    // the levels inside it, as `***a* b** c`.
    for (inner, after) in [("a", [" b", " c"]), (".", [".", "."])] {
        for strong_first in [false, true] {
            let mut node = text(inner);
            for depth in 1..=30 {
                let level = depth % 2 == usize::from(strong_first);
                node = if level {
                    emphasis(vec![node, text(after[0])])
                } else {
                    strong(vec![node, text(after[1])])
                };
                writes(
                    &format!("a chain {depth} deep on {inner:?}"),
                    &root(vec![node.clone()]),
                );
            }
        }
    }
}

#[test]
fn only_children_alternating_around_strong() {
    // Six deep around strong, each the only child of the next, has a spelling, though six deep
    // around emphasis has none (`unwritable_shapes`).
    let mut node = text("a");
    for level in 0..6 {
        node = if level % 2 == 0 {
            strong(vec![node])
        } else {
            emphasis(vec![node])
        };
    }
    writes(
        "strong and emphasis alternating six deep",
        &root(vec![node]),
    );
}

#[test]
fn runs_shared_with_a_child_and_a_parent() {
    // The inner emphasis shares its opening run with the strong inside it and its closing run
    // with the emphasis around it.
    same_tree("*x ***a b**_\\*`a`a!_**");
    writes(
        "emphasis sharing a run with its child and its parent",
        &root(vec![emphasis(vec![
            text("x "),
            emphasis(vec![
                strong(vec![text("a b")]),
                emphasis(vec![
                    text("*"),
                    Node::InlineCode(support::fixture::InlineCode {
                        value: "a".into(),
                        lang: None,
                        position: None,
                    }),
                    text("a!"),
                ]),
            ]),
        ])]),
    );
    // Strong sharing its opening run with the emphasis inside it and its closing run with the
    // strong inside it.
    same_tree("a&***\\*b**_-\\*_**b***-");
}

#[test]
fn unwritable_shapes() {
    let nest = |depth: usize, inner: Node, wrap: &dyn Fn(usize, Node) -> Node| {
        (0..depth).fold(inner, |node, level| wrap(level, node))
    };
    let em = |_: usize, node: Node| emphasis(vec![node]);
    let alternate = |level: usize, node: Node| {
        if level.is_multiple_of(2) {
            emphasis(vec![node])
        } else {
            strong(vec![node])
        }
    };
    // Emphasis four deep, which has only two markers for three adjacent runs on each side,
    // emphasis three deep on punctuation, and emphasis and strong alternating six deep, have no
    // spelling, so as an edit gives them, not normalized, they are rejected; but normalizing
    // unwraps emphasis in emphasis and strong in strong, so they are written as one of each.
    for (tree, expected) in [
        (root(vec![nest(4, text("a"), &em)]), "*a*\n"),
        (root(vec![nest(3, text("."), &em)]), "*.*\n"),
        (
            root(vec![emphasis(vec![nest(2, text("|"), &em), text("(")])]),
            "*|(*\n",
        ),
        (
            root(vec![emphasis(vec![nest(2, text("."), &em), text("a")])]),
            "*.a*\n",
        ),
        (root(vec![nest(6, text("a"), &alternate)]), "**_a_**\n"),
    ] {
        assert_eq!(
            support::fixture::to_markdown(&built(&tree)).map_err(|error| error.rule_id),
            Err("unwritable-node"),
            "{expected:?} as given should be unwritable"
        );
        writes_as(&tree, &MarkdownOptions::default(), expected);
    }
    // Parsed documents that have none: emphasis whose source writes it as two nodes, `_…_*…*`,
    // which normalizing joins, so that `x` comes before the literal, after which no `www.` literal
    // starts; a literal after a pending `[`, which the writer escapes, which lets a `www.` literal
    // start where the source has an email; and attention before a language that the source keeps
    // apart from it with emphasis in emphasis, which normalizing unwraps: strong that closes after
    // punctuation, where `**` cannot close and `__` would join the language, and emphasis around
    // code with a language before strong around one, where `_` would join the first language, and
    // `*` would leave the strong only `**`, which would join its closing run, or `__`, which would
    // join the second.
    for source in [
        "_x_*www.a.b*k:`c`",
        "x[**www.a@b.c**k:`c`",
        "*__.__*k:`c`**",
        "**_._**k:`c`****",
        "_*k:`c`*_**k:`c`**",
        "_*k:`c`*_**c**k:`c`",
        // And attention side by side between languages, forced onto `*` before each language,
        // whose sources write the closing run of one and the opening run of the next as one run,
        // which the writer's rules do not.
        "*k:`c`b***k:`c`**",
        "**k:`c`b***k:`c`*",
        "*k:`c`a***c**k:`c`",
        "*k:`c`***(c**k:`c`",
        "__&#x20;k:`c`__*c*k:`c`",
    ] {
        for marker in ['*', '_'] {
            assert!(
                matches!(
                    check(source, &ParseOptions::default(), marker),
                    Outcome::Unwritable(_)
                ),
                "{:?} should be unwritable with {:?}",
                source,
                marker
            );
        }
    }
}

#[test]
fn attention_next_to_whitespace_and_escaped_markers_reads_back() {
    // Normalizing moves whitespace that the source encodes at the edge of attention out of it,
    // and unwraps emphasis in emphasis, which leaves runs next to whitespace, escaped markers and
    // line endings that these shapes found wrong or unstable before.
    for source in [
        "***|*~*&#x20;*",
        "***|*&#x20;&#xA;*(**",
        "*x **.a*&#x20;**",
        "***|.*&#x61;*&#x20;&#x20;*~~**",
        "_&#x9; __~_ a__",
        "***.*&#x20;*~**",
        "****.*b._~_** **",
        "*(**.*b._~_** *",
        "__.\n_*~*__",
        "**.*b._~_**",
        "*___._._*",
        "**x **.a*~**.",
        "__*~*_ (__",
        "***|*&#xA;*(**",
        "_ __*_~_~*_",
        "*a  *___._._**",
        "\\  *&#x9;**",
        "a\u{a0}_&#x9;\u{a0}~__",
        "**\\_*_\\_*.* . .**&#xA;~",
        "a*~~&#xA;~~&#x20;&#x20;***|*~*&#x9;*|",
        "_____***.**_ &#xA;b__\\_***|*~* b__",
        "**__*_&#xA;*\\_*a\n___|_~_*",
        "**_***_*&#xA;\\*_*__._*\\***_**a\\**___._._*__.b__",
        "__****_&#xA;*\n*_._****",
        "\\**___._._* \\_**|**",
        "*\\_*___._._*___._._",
        "****___*a_*_*\n**~*",
        "**a_ \\_*(_*&#x20;|a*_**&#x20;*",
        "# *~~ ___|_~_(~~*",
        "_(*._b@c.p_*_",
        "***|*~*&#x20;* **|** ",
        "***|*~*&#x20;* ***|*~*&#x20;*",
        "~~***|*~*&#x20;*~~",
        "**.*x@y.z**.*",
        "*;*___._._*_",
        "**_!___.___&_**",
        "*aa._b@c.da._b@c.d__*",
    ] {
        same_tree(source);
    }
    // Emphasis three deep around punctuation, between escaped markers, as an edit gives it, is
    // rejected; normalized, it is one emphasis.
    let tree = root(vec![
        text("_"),
        emphasis(vec![text(".\n"), emphasis(vec![emphasis(vec![text("~")])])]),
        text("_"),
    ]);
    assert_eq!(
        support::fixture::to_markdown(&built(&tree)).map_err(|error| error.rule_id),
        Err("unwritable-node")
    );
    writes_as(&tree, &MarkdownOptions::default(), "\\_*.\n\\~*\\_\n");
}

fn delete(children: Vec<Node>) -> Node {
    Node::Delete(Delete {
        children,
        position: None,
    })
}

/// Assert that `tree` reads back as itself, with either marker preferred.
fn writes(name: &str, tree: &Node) {
    for marker in ['*', '_'] {
        let options = MarkdownOptions {
            emphasis: marker,
            strong: marker,
            ..MarkdownOptions::default()
        };
        assert!(
            matches!(round_trip(built(tree), &options, true), Outcome::Pass),
            "{} with {:?} should read back as itself",
            name,
            marker
        );
    }
}

fn hard_break() -> Node {
    Node::Break(Break { position: None })
}

fn code(value: &str, language: &str) -> Node {
    Node::InlineCode(InlineCode {
        value: value.into(),
        lang: Some(language.into()),
        position: None,
    })
}
