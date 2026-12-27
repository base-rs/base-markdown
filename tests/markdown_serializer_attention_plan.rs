// Released under the MIT License.
// Copyright, 2026, by Samuel Williams.

//! How the writer plans the sequences of attention: parsed documents that read back as the same
//! tree, and the shapes that have no spelling under its invariants, which it rejects.

#[path = "helpers/markdown_serializer_attention_plan.rs"]
mod helpers;
mod support;
use base_markdown::{Document, LineWrapping, MarkdownOptions, ParseOptions};
use helpers::{emphasis, markers, root, same_tree, strong, text, writes_as};
use support::fixture::{Heading, List, ListItem, Node, Root};
use support::round_trip::{round_trip, Outcome};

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
    let document = support::normalized(document);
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
