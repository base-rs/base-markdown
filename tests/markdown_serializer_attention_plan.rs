// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! How the writer plans the sequences of attention: parsed documents that read back as the same
//! tree, and the shapes that have no spelling under its invariants, which it rejects.

mod support;
use base_markdown::{Document, LineWrapping, MarkdownOptions, ParseOptions};
use support::fixture::{
    Break, Delete, Emphasis, Heading, Html, InlineCode, List, ListItem, Node, Paragraph, Root,
    Strong, Text,
};
use support::round_trip::{round_trip, Outcome};

fn check(source: &str, options: &ParseOptions, marker: char) -> Outcome {
    let markdown = MarkdownOptions {
        emphasis: marker,
        strong: marker,
        ..MarkdownOptions::default()
    };
    round_trip(Document::parse(source, options).unwrap(), &markdown, false)
}

/// Assert that `source` reads back as the same tree, with either marker preferred.
fn same_tree(source: &str) {
    for options in [ParseOptions::default(), ParseOptions::gfm()] {
        for marker in ['*', '_'] {
            match check(source, &options, marker) {
                Outcome::Pass => {}
                Outcome::Unwritable(error) => {
                    panic!(
                        "{:?} with {:?} should be writable: {}",
                        source, marker, error
                    )
                }
                Outcome::Fail(failure) => panic!(
                    "{source:?} with {marker:?} should read back the same, as {:?}: {} / {}",
                    failure.output, failure.before, failure.after
                ),
                Outcome::Rejected => unreachable!("a parsed document is not rejected"),
            }
        }
    }
}

fn text(value: &str) -> Node {
    Node::Text(Text {
        value: value.into(),
        position: None,
    })
}

fn emphasis(children: Vec<Node>) -> Node {
    Node::Emphasis(Emphasis {
        children,
        position: None,
    })
}

fn delete(children: Vec<Node>) -> Node {
    Node::Delete(Delete {
        children,
        position: None,
    })
}

fn strong(children: Vec<Node>) -> Node {
    Node::Strong(Strong {
        children,
        position: None,
    })
}

fn root(children: Vec<Node>) -> Node {
    Node::Root(Root {
        children: vec![Node::Paragraph(Paragraph {
            children,
            position: None,
        })],
        position: None,
    })
}

#[test]
fn issue_110_closing_run_next_to_a_sibling_opener() {
    same_tree("*a*__**c*.*****\\~**&#x61;**__");
    same_tree("**__a_._____.__&#x61;__.a**c");
}

#[test]
fn issue_111_strong_that_can_close_inside_emphasis() {
    // The `**` between letters can open and close, so it must not close the enclosing `*`.
    same_tree("*a**b**c*");
    same_tree("_a**b**c_");
    same_tree("*a __b__ c*");
    same_tree("**a*b*c**");
}

#[test]
fn issue_101_encoded_edges() {
    same_tree("_*a*b_&#97;");
    same_tree("&#97;_a*b*_.");
    same_tree("*_a_ b*");
    same_tree("_*.*._");
}

#[test]
fn pull_292_inputs() {
    for source in [
        "_*a*b_",
        "**a*.**",
        "***.___.___***",
        "***`c`___`c`___***",
        "*_a_ b*",
        "*_._&#x62;*",
        "***\\[*(*-*",
        "**__a__ b**",
    ] {
        same_tree(source);
    }
}

#[test]
fn references_and_footnotes() {
    for source in [
        "_*a*b_ [r]\n\n[r]: u",
        "_*a*b_ [^1]\n\n[^1]: x",
        "[_*a*b_][r]\n\n[r]: u",
        "- _*a*b_ [r]\n\n[r]: u",
        "[^x]: _*a*b_ [^x]",
    ] {
        same_tree(source);
    }
}

#[test]
fn repeated_shapes_share_no_budget() {
    // Each paragraph, run of text or line is planned on its own merits.
    for source in [
        "_*a*b_ _*a*b_ _*a*b_",
        "**a*.** **a*.** **a*.**",
        "- _*a*b_ _*a*b_\n  _*a*b_",
        &"_*a*b_ ".repeat(200),
        &"***.___.___***\n\n".repeat(50),
    ] {
        same_tree(source);
    }
}

#[test]
fn whitespace_at_the_start_of_a_line() {
    // A space after a hard break starts a line, where it is written as a reference, which is
    // punctuation next to the runs after it.
    same_tree("*a\\\n&#x20;_._ b*");
    same_tree("*~~a\\\n&#x20;_._~~*");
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
            matches!(round_trip(tree.document(), &options, true), Outcome::Pass),
            "{} with {:?} should read back as itself",
            name,
            marker
        );
    }
}

/// Assert that `tree` reads back as itself under `options` and is written as `expected`.
fn writes_as(tree: &Node, options: &MarkdownOptions, expected: &str) {
    assert!(
        matches!(round_trip(tree.document(), options, true), Outcome::Pass),
        "{:?} should read back as the tree",
        expected
    );
    let mut document = tree.document();
    document.normalize();
    assert_eq!(
        support::fixture::to_markdown_with_options(&document, options).unwrap(),
        expected
    );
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

fn markers(emphasis: char, strong: char, line_wrapping: LineWrapping) -> MarkdownOptions {
    MarkdownOptions {
        emphasis,
        strong,
        line_wrapping,
        close_atx: true,
        ..MarkdownOptions::default()
    }
}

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
        "1. &#x20;__*~~\\_~~* <!-- c -->__\n",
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
    // which makes it punctuation next to the runs after it.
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
        "## &#x20;__*~~a(~~* \\[.__ ##\n",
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
            support::fixture::to_markdown(&tree.document()).map_err(|error| error.rule_id),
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
        support::fixture::to_markdown(&tree.document()).map_err(|error| error.rule_id),
        Err("unwritable-node")
    );
    writes_as(&tree, &MarkdownOptions::default(), "\\_*.&#xA;\\~*\\_\n");
}

#[test]
fn attention_written_on_its_own_checks_its_options() {
    let document = Document::parse("*a*", &ParseOptions::default()).unwrap();
    let emphasis = document
        .descendants(document.root())
        .find(|&id| {
            matches!(
                document.node(id).unwrap().kind,
                base_markdown::stream::EventKind::Start(base_markdown::stream::Tag::Emphasis)
            )
        })
        .unwrap();
    let options = MarkdownOptions {
        emphasis: 'x',
        ..MarkdownOptions::default()
    };
    assert!(support::fixture::to_markdown_node(&document, emphasis, &options).is_err());
    assert_eq!(
        support::fixture::to_markdown_node(&document, emphasis, &MarkdownOptions::default())
            .unwrap(),
        "*a*"
    );
}

/// Assert that `source` reads back as itself under `options`, and is written as `expected`.
fn parsed_writes_as(source: &str, options: &MarkdownOptions, expected: &str) {
    let document = Document::parse(source, &ParseOptions::default()).unwrap();
    assert!(
        matches!(round_trip(document.clone(), options, false), Outcome::Pass),
        "{:?} should read back as itself",
        source
    );
    let mut document = document;
    document.normalize();
    assert_eq!(
        support::fixture::to_markdown_with_options(&document, options).unwrap(),
        expected
    );
}

#[test]
fn the_next_child_is_judged_after_this_one() {
    // A soft break is written after the text before it, not at the start of the heading, so
    // unwrapped it is a space that the `\` before it does not escape.
    let unwrap = markers('*', '*', LineWrapping::Unwrap);
    let unwrap = MarkdownOptions {
        close_atx: false,
        ..unwrap
    };
    parsed_writes_as("\\\\\na\n===", &unwrap, "# \\ a\n");
    // The last `_`, between a space and the end of the line, can neither open nor close (#293).
    parsed_writes_as("_\\\\\n_\n===", &unwrap, "# \\_\\ _\n");
    let heading = |depth, value: &str| {
        Node::Heading(Heading {
            depth,
            position: None,
            children: vec![text(value)],
        })
    };
    let block = |child| {
        Node::Root(Root {
            children: vec![child],
            position: None,
        })
    };
    writes_as(&block(heading(1, "a\\\nb")), &unwrap, "# a\\ b\n");
    writes_as(&block(heading(2, "\\\n#")), &unwrap, "## \\ \\#\n");
    let item = block(Node::List(List {
        ordered: false,
        start: None,
        spread: false,
        position: None,
        children: vec![Node::ListItem(ListItem {
            spread: false,
            checked: None,
            position: None,
            children: vec![heading(1, "\\\na")],
        })],
    }));
    writes_as(&item, &unwrap, "- # \\ a\n");
}

#[test]
fn setext_headings_unwrapped_are_stable() {
    // Every heading of up to four of these characters, under each pair of markers.
    let alphabet = ['*', '_', 'a', '\\', ' ', '\n', '#'];
    let mut sources = Vec::new();
    for length in 0..=4u32 {
        for code in 0..alphabet.len().pow(length) {
            let mut rest = code;
            let mut source = String::new();
            for _ in 0..length {
                source.push(alphabet[rest % alphabet.len()]);
                rest /= alphabet.len();
            }
            source.push_str("\n===");
            sources.push(source);
        }
    }
    let markers = [('*', '*'), ('_', '_'), ('*', '_'), ('_', '*')];
    let cases: Vec<_> = markers
        .iter()
        .flat_map(|markers| sources.iter().map(move |source| (*markers, source)))
        .collect();
    support::parallel::each(&cases, |&((emphasis, strong), source)| {
        let options = MarkdownOptions {
            emphasis,
            strong,
            line_wrapping: LineWrapping::Unwrap,
            ..MarkdownOptions::default()
        };
        let document = Document::parse(source.as_str(), &ParseOptions::default()).unwrap();
        let outcome = round_trip(document, &options, false);
        assert!(
            matches!(outcome, Outcome::Pass | Outcome::Unwritable(_)),
            "{:?} with {:?} and {:?} should read back as itself",
            source,
            emphasis,
            strong
        );
    });
}

/// Attention in link text next to a URL literal, which no longer starts in link text while its
/// opener is pending (#295), is written so that it reads back as the same tree.
#[test]
fn attention_next_to_urls_in_link_text() {
    for source in [
        "[*http://a.&#x62;_&#x61;_*](u)",
        "[**http://a.&#x62;__&#x61;__**](u)",
        "[*http://a.&#x62;*&#x61;](u)",
        "[x http://a.&#x62;*&#x61;*](u)",
    ] {
        same_tree(source);
    }
}

#[test]
fn a_colon_before_code_is_escaped_across_runs() {
    // With inline code languages, the language characters before a `:` and code are judged
    // across the runs of attention written before the text, as `_` is one: unescaped, `x.__:`
    // would read back as the language of the code.
    let underscore = MarkdownOptions {
        emphasis: '_',
        strong: '_',
        ..MarkdownOptions::default()
    };
    parsed_writes_as("b.**:`c`**", &underscore, "b.__\\:`c`__\n");
    parsed_writes_as(
        "_x.**:`c`**_",
        &MarkdownOptions::default(),
        "*x.__\\:`c`__*\n",
    );
}

#[test]
fn markers_next_to_an_encoded_edge_are_escaped() {
    // Text writes a `_` between letters as it is, which a letter at the edge of the text that
    // the plan encodes as a reference, punctuation, would let open or close a run: here close
    // the emphasis that `_` opens.
    writes_as(
        &root(vec![emphasis(vec![
            text("WWW.b_x"),
            strong(vec![text(".a")]),
        ])]),
        &markers('_', '_', LineWrapping::Preserve),
        "_WWW\\.b\\_&#x78;**.a**_\n",
    );
    // And a letter that the text encodes before a language, which the emphasis around them could
    // otherwise close at.
    parsed_writes_as(
        "*``WWW.a__*k:`c`**",
        &markers('_', '_', LineWrapping::Preserve),
        "_\\`\\`WWW.a\\_&#x5F;k:`c`_\n",
    );
}
