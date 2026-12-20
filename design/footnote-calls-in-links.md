# Footnote Calls in Links

## Requirement

A link holds no footnote call, at any depth. The parser reads a footnote call only where it is in no link: once it reads one, the brackets before it start no link, as after a link. So `[x [^n] y][ab]` is the text `[x `, a call, the text ` y]` and a link `ab`, and `[a [^n]](u)` is text with a call, where GitHub links `x [^n] y` and `a [^n]` around the call. An image may hold one, as its text is its alternative text, not markup.

Today the document's content model enforces the same rule on every tree (see *Scope*), as `context/document.md` describes: `Reach` in `stream.rs` rules out a footnote reference below a link, so `append_child`, `attach`, serde validation and the HTML writer reject one there with `StreamError::InvalidNesting`, and `parse_children` reads a footnote call in a link's children as text, as the parser leaves it.

## Rationale

A footnote call renders as a link, `<sup><a href="#user-content-fn-…">`, so one inside a link nests an `<a>` in an `<a>`, which HTML does not allow. A browser closes the outer link at the inner one, so the outer link does not span the text that its source gives it, on GitHub too, where cmark-gfm writes the nested links ([cmark-gfm#275](https://github.com/github/cmark-gfm/issues/275)). Keeping calls out of links keeps every tree one that renders as what it holds, and a tree that holds one anyway renders the call as its text, so no link nests in a link.

An angle autolink in link text, such as `[<http://a>](/b)`, nests links too, and the content model allows it, as `CommonMark`, which this crate's core follows in every preset, builds it (`design/commonmark-core.md`). Footnotes are an extension with no such constraint, so they follow the rule.

The difference from GitHub is listed under "Differences from GitHub" in the rustdoc of `Options::gfm`, as `design/github-compatibility.md` requires.

## Scope

The inline parser's reading of footnote calls and link openers, the content model's `Reach` and the paths that check it, `Document::parse_children`, and the entry in `Options::gfm`.

Difference still to remove: the rule is one of spellability, not structure (`design/layers.md`), so edits will accept a call below a link, the writer will refuse the tree, and the renderer will render the call as its text, where the content model rejects it today.

## Validation

Run `footnote` in `tests/footnote.rs`, whose assertion "should match footnotes in constructs like GitHub (without the bugs)" reads a call in a link, `a_footnote_call_inside_a_link_stays_text_as_the_parser_leaves_it` in `tests/parse_children.rs`, and `no_footnote_reference_is_inside_a_link_at_any_depth`, `a_serialized_footnote_reference_in_a_link_is_rejected` and `no_footnote_reference_is_built_inside_emphasis_in_a_link` in `tests/content_model.rs`.
