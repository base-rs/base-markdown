// Released under the MIT License.
// Copyright, 2026-2027, by Samuel Williams.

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
        .root()
        .descendants()
        .find(|node| {
            matches!(
                node.kind(),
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
    // A line ending is written after the text before it, not at the start of the heading, so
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

/// A line ending at an edge of attention, which the parser reads from a reference such as
/// `&#xA;`, is written as one, as a run next to it could not flank it as whitespace. So a tree as
/// parsed, which normalizing has not moved it out of, reads back as itself, as its source does.
/// What is next to it is judged as written, as the trial writes that plan the runs write it so.
#[test]
fn line_endings_at_the_edges_of_attention_are_references() {
    for (source, written) in [
        ("*a&#xA;*\n", "*a&#xA;*\n"),
        ("*&#xA;a*\n", "*&#xA;a*\n"),
        ("**a&#xA;**\n", "**a&#xA;**\n"),
        ("~~&#xA;a~~\n", "~~&#xA;a~~\n"),
        ("~a&#xA;~\n", "~~a&#xA;~~\n"),
        ("x *a&#xA;* y\n", "x *a&#xA;* y\n"),
        ("[*a&#xA;*](/u)\n", "[*a&#xA;*](/u)\n"),
        ("> *a&#xA;*\n", "> *a&#xA;*\n"),
        // Next to other whitespace written as references.
        ("*a&#x9;&#xA;*\n", "*a\t&#xA;*\n"),
        ("*&#xA;&#x20;a*\n", "*&#xA; a*\n"),
        ("*a&#xD;&#xA;*\n", "*a&#xD;&#xA;*\n"),
        // Text of line endings alone, and a run that the reference is next to.
        ("*&#xA;&#xA;*\n", "*&#xA;&#xA;*\n"),
        ("*&#xA;&#xA;&#xA;*\n", "*&#xA;\n&#xA;*\n"),
        ("_# *&#xA;_\n", "*# \\*&#xA;*\n"),
        // A run before a space that ends the children, after one that does not start them, is
        // written as references but its last line ending, which the space starts a line after.
        ("*a&#x20;\n&#xA;&#x20;*\n", "*a &#xA;\n&#x20;*\n"),
        ("*a&#x20;\n&#xA;&#xA;&#x20;*\n", "*a &#xA;&#xA;\n&#x20;*\n"),
    ] {
        let options = ParseOptions::gfm();
        let parsed = Document::parse(source, &options).unwrap();
        let output = support::fixture::to_markdown(&parsed).unwrap();
        assert_eq!(output, written, "{source:?}");
        let read = Document::parse(output.as_str(), &options).unwrap();
        assert_eq!(
            support::fixture::canonical(&read),
            support::fixture::canonical(&parsed),
            "{source:?}"
        );
        assert_eq!(
            support::round_trip::html(&read),
            support::round_trip::html(&parsed),
            "{source:?}"
        );
    }
}

/// The parser reads each line ending of a run from a reference, and each written as it is, as a
/// text of its own, so a tree as parsed does not say which of them its source writes as it is. A
/// space or tab at an edge of attention can be written only as a reference at the end or start of
/// a line, where the run beside it can flank it, so the line ending beside it is the one written
/// as it is. Over attention around every few of these parts, each tree as parsed whose source
/// writes so each space or tab at an edge is written, and each that is written reads back as
/// itself.
#[test]
fn line_endings_beside_whitespace_at_the_edges_of_attention_end_its_line() {
    const PARTS: &[&str] = &["&#xA;", "\n", "&#x20;", "&#x9;", "a", "\\*"];
    let options = ParseOptions::gfm();
    let blank = |part: &str| matches!(part, "&#x20;" | "&#x9;");
    let mut parts = Vec::new();
    let mut spelled = 0;
    for length in 1..=4 {
        for mut index in 0..PARTS.len().pow(length) {
            parts.clear();
            for _ in 0..length {
                parts.push(PARTS[index % PARTS.len()]);
                index /= PARTS.len();
            }
            for marker in ["*", "**", "~~", "_"] {
                let source = format!("{marker}{}{marker}\n", parts.concat());
                let parsed = Document::parse(source.as_str(), &options).unwrap();
                let tree = support::fixture::canonical(&parsed);
                // Attention around all of the parts, which hold no other.
                let attention =
                    |entry: &String| ["Emphasis", "Strong", "Delete"].contains(&entry.as_str());
                let whole = tree.get(2).is_some_and(attention)
                    && tree.iter().filter(|entry| attention(entry)).count() == 1
                    && tree[tree.len() - 3].starts_with("End(");
                match support::fixture::to_markdown(&parsed) {
                    Ok(output) => {
                        let read = Document::parse(output.as_str(), &options).unwrap();
                        assert_eq!(support::fixture::canonical(&read), tree, "{source:?}");
                        assert_eq!(
                            support::round_trip::html(&read),
                            support::round_trip::html(&parsed),
                            "{source:?}"
                        );
                    }
                    Err(error) => {
                        let at_line_edges = (!blank(parts[0]) || parts.get(1) == Some(&"\n"))
                            && (!blank(parts[length as usize - 1])
                                || length > 1 && parts[length as usize - 2] == "\n");
                        assert!(!(whole && at_line_edges), "{:?}: {}", source, error);
                    }
                }
                spelled += usize::from(whole);
            }
        }
    }
    assert!(spelled > 1000, "{}", spelled);
}

/// A line ending that spaces and tabs alone keep from a run of sibling attention is written as a
/// reference, so that they are written as they are, as whitespace next to the run, as its source
/// writes them: starting or ending a line, they would be references, whose `;` or `&` next to
/// the run is punctuation, after which some attention has no spelling. So these trees as parsed,
/// where the parser reads the reference and the spaces as siblings, and as normalized, where
/// they are one text, read back as themselves.
#[test]
fn line_endings_between_whitespace_and_sibling_attention_are_references() {
    for (source, written) in [
        ("a&#xA; **x**\n", "a&#xA; **x**\n"),
        ("|&#xA; **x**\n", "|&#xA; **x**\n"),
        ("a&#xA;&#x9;*x*\n", "a&#xA;\t*x*\n"),
        ("__*a* &#xA;b__\n", "**_a_ &#xA;b**\n"),
        ("__*a*&#x20;&#xA;b__\n", "**_a_ &#xA;b**\n"),
        ("a&#xA; ____*_*.*_*__\n", "a&#xA; ****\\**_._*\\***\n"),
        (
            "_____***.**_ &#xA;b__***|*~*__\n",
            "*****\\*__.__* &#xA;b**\\*_*|*\\~_**\n",
        ),
        // A line ending next to the run is written as it is.
        ("a&#xA;**x**\n", "a\n**x**\n"),
        ("**x**&#xA;b\n", "**x**\nb\n"),
    ] {
        let options = ParseOptions::default();
        let parsed = Document::parse(source, &options).unwrap();
        let output = support::fixture::to_markdown(&parsed).unwrap();
        assert_eq!(output, written, "{source:?}");
        let read = Document::parse(output.as_str(), &options).unwrap();
        assert_eq!(
            support::fixture::canonical(&read),
            support::fixture::canonical(&parsed),
            "{source:?}"
        );
        let normalized = support::normalized(parsed);
        assert!(
            matches!(
                round_trip(normalized, &MarkdownOptions::default(), false),
                Outcome::Pass
            ),
            "{:?}",
            source
        );
    }
}
