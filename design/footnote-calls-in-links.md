# Footnote Calls in Links

## Requirement

A link holds no footnote call, at any depth. The parser reads a footnote call only where it is in no link: once it reads one, the brackets before it start no link, as after a link. So `[x [^n] y][ab]` is the text `[x `, a call, the text ` y]` and a link `ab`, and `[a [^n]](u)` is text with a call, where GitHub links `x [^n] y` and `a [^n]` around the call. An image may hold one, as its text is its alternative text, not markup.

Other trees keep the rule as one of spellability, as it looks at ancestors (`design/layers.md`): `append_child`, `attach` and `DocumentBuilder` accept a footnote reference below a link, the renderer renders the call as its text where the link renders as a link, so no link nests in a link, and the commit makes it that text (`RepairKind::UnbindFootnoteCall`), which renders the same, heading ids included, decided by the maintainer on 2026-12-30. `ResolvedRef::parse_children` reads a footnote call in a link's own children as text, as the parser leaves it, and deeper in a link, which it reads by the parent alone, as a call (`context/document.md`, *Parsing into a node*).

## Rationale

A footnote call renders as a link, `<sup><a href="#user-content-fn-…">`, so one inside a link nests an `<a>` in an `<a>`, which HTML does not allow. A browser closes the outer link at the inner one, so the outer link does not span the text that its source gives it, on GitHub too, where cmark-gfm writes the nested links ([cmark-gfm#275](https://github.com/github/cmark-gfm/issues/275)). Keeping calls out of links keeps every tree one that renders as what it holds, and a tree that holds one anyway renders the call as its text, so no link nests in a link.

An angle autolink in link text, such as `[<http://a>](/b)`, nests links too, and the content model allows it, as `CommonMark`, which this crate's core follows in every preset, builds it (`design/commonmark-core.md`). Footnotes are an extension with no such constraint, so they follow the rule.

The difference from GitHub is listed under "Differences from GitHub" in the rustdoc of `Options::gfm`, as `design/github-compatibility.md` requires.

## Scope

The inline parser's reading of footnote calls and link openers, the commit's repair of a call below a link to its text and the renderer's text for it, `ResolvedRef::parse_children`, and the entry in `Options::gfm`.

## Validation

Run `footnote` in `tests/footnote.rs`, whose assertion "should match footnotes in constructs like GitHub (without the bugs)" reads a call in a link, `a_footnote_call_inside_a_link_stays_text_as_the_parser_leaves_it` in `tests/parse_children.rs`, `a_footnote_reference_inside_a_link_is_added_and_renders_as_text` and `a_footnote_reference_is_built_inside_emphasis_in_a_link` in `tests/content_model.rs`, and `clause_5_4_trees_that_break_an_ancestor_rule_render` in `tests/contract.rs`.
