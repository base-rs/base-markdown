# HTML Rendering

## Requirement

Rendering any tree as HTML, normalized or not, parsed, edited or built, renders what the tree holds, safely, as contract 5.4 in `context/normalize-serialize.md` states, and never panics. The renderer keeps its guards for shapes that only an edit gives, as this needs them. A tree that breaks a rule of spellability that looks at ancestors renders that rule's defined output, such as a footnote call in a link as its text (not yet: see *Scope*; `design/layers.md`).

## Rationale

HTML has no round trip to keep, so it can promise every tree: a caller that renders a document it has edited, without normalizing it, gets what the tree holds, never a panic or unsafe output.

## Scope

`to_html`, `to_html_with_options`, `Document::render_html`, `render_node` and `render_events`, and the `EventHtmlRenderer` they share, for every tree.

Difference still to remove: today `EventHtmlRenderer` rejects a footnote call in a link with `InvalidNesting` (`context/document.md`, *Content model*; `design/footnote-calls-in-links.md`), where it is to render the call's text.

## Validation

Run the clause 5.4 tests of `tests/contract.rs` and `tests/event_html_escaping.rs`. The fuzz targets in `fuzz/fuzz_targets/` render parsed documents, and `tests/roundtrip_fuzz.rs` renders hand-built trees after normalizing them; no sweep yet renders edited trees that are not normalized, which is a gap in this validation. A test renders each shape that breaks an ancestor rule and checks the rule's output.
