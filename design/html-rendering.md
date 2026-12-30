# HTML Rendering

## Requirement

Rendering any tree as HTML, normalized or not, parsed, edited or built, renders what the tree holds, safely, as contract 5.4 in `context/normalize-serialize.md` states, and never panics. The renderer keeps its guards for shapes that only an edit gives, as this needs them. A tree that breaks a rule of spellability that looks at ancestors renders that rule's defined output, such as a footnote call in a link that renders as a link as its text (`design/layers.md`).

## Rationale

HTML has no round trip to keep, so it can promise every tree: a caller that renders an editing session's tree through the session's read view, before the commit, which need not be normalized, as the session `DocumentBuilder::finish` gives holds what its producer gave, or a parsed document, gets what the tree holds, never a panic or unsafe output.

## Scope

`to_html`, `to_html_with_options`, `Buffer::to_html` and `Buffer::render_html`, `Document::render_html`, `render_node` and `render_events`, and the `EventHtmlRenderer` they share, for every tree. `to_html_with_options` is a `Buffer` used once, and a `Buffer` gives what it, `Document::render_html` and `EventParser::new` give whatever it converted before.

## Validation

Run the clause 5.4 tests of `tests/contract.rs` and `tests/event_html_escaping.rs`. The fuzz targets in `fuzz/fuzz_targets/` render parsed documents, and `tests/roundtrip_fuzz.rs` renders hand-built trees after normalizing them. Its `html_of_unnormalized_trees_is_safe` renders each of its inputs, parsed or built, with `render_html` without normalizing it, then after each of four random edits that put a marker in the values `context/roundtrip-fuzz.md` lists, under the 64 sets of the boolean compile options, and fails on a panic, an error, or HTML that breaks out of an attribute or element (#525). What it does not check is a gap in this validation: `Document::render_node`, which renders one node alone; whether `tagfilter` filters the tags it names, and whether destinations are sanitized of dangerous protocols, which it renders under but does not judge; and the options it leaves at their defaults, `default_line_ending`, and `footnote_label_attributes` and `footnote_label_tag_name`, which are written as they are by design. `clause_5_4_trees_that_break_an_ancestor_rule_render` renders each shape that breaks an ancestor rule and checks the rule's output.
