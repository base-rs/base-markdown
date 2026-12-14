# Raw HTML

## Requirement

Under the default options, an HTML block of kind 6 or 7 continues over blank lines only when the next line that is not blank starts more HTML; otherwise it ends at the blank line, exactly as in `CommonMark`.

Exactly: a block of kind 6 or 7 continues over blank lines when the next line that is not blank continues every container and, after all the spaces and tabs at its start, including what is left of a tab that a container took part of, starts an HTML block of kind 6 or 7, or of kinds 1–5 when that indentation spans four columns or more. The blank lines are then part of the block. A line that starts a block of kinds 1–5, such as `<pre>`, `<script>` or a comment, with less indentation starts its own block, as in `CommonMark`, so a `<pre>` with blank lines in it still ends at `</pre>`. Blocks of kinds 1–5 are otherwise unchanged. So HTML with blank lines between nested elements, such as a card of nested `<div>`s or a `<table>` with blank lines between its cells, indented with spaces or tabs, stays one block, and Markdown after a blank line inside HTML, at any indentation, is Markdown: GitHub's `<details>\n<summary>…</summary>\n\n**bold**\n\n</details>` reads `**bold**` as strong, badges indented in a centered `<div>` are links, a heading after `</div>` is a heading, and `<strong>` that starts a line of text after a blank line starts a paragraph.

A tag name may have one namespace prefix, as `<svg:circle/>`, in HTML blocks and inline HTML, where the prefix and the local name each follow the `CommonMark` tag-name rule. No angle-bracket autolink is a namespaced tag, so every autolink stays a link.

The `gfm()` and `commonmark()` presets read HTML as GitHub and `CommonMark` do, without either rule.

## Rationale

Agents generate HTML with semantic blank lines between elements. Under `CommonMark`, the first blank line ends the HTML block, and the indented HTML after it becomes indented code. Crate READMEs, on the other hand, mix HTML and Markdown with blank lines between them, and must render as GitHub renders them. Deciding by the line after the blank lines serves both: only a line that would start HTML anyway continues the block, so the HTML differs from `CommonMark`'s where `CommonMark` reads indented HTML as code, and otherwise only by the blank line a block keeps before HTML that `CommonMark` reads as a block of its own.

An earlier rule continued the block before any line indented at least as far as the least indented line before the blank lines. It turned indented Markdown in README HTML, such as badges in a centered `<div>`, into raw HTML.

Trade-offs:

- Text, not tags, indented four columns or more after a blank line in HTML is still indented code, as in `CommonMark`.
- A blank line a block keeps inside an item, like one inside fenced code, does not make the list loose, where GitHub ends the block at it and makes the list loose: `- <div>\n\n  </div>\n- b` renders `<li>b</li>`, where GitHub renders `<li>\n<p>b</p>\n</li>`. A blank line between items, as in `- <div>\n\n- b`, ends the block and makes the list loose, as on GitHub.
- The parser never reads two HTML blocks of kind 6 or 7 in a row in one container, so a tree that an edit gives with two such blocks in a row has no spelling, and `to_markdown` returns `unwritable-node` for it. `Document::normalize` keeps a copy of a definition between two such blocks, which renders nothing, so removing copies does not give them.
- The incremental parser does not settle a block of kind 6 or 7 at a document-level blank line until a later line that is not blank decides whether it continues.

## Scope

`Constructs::html_block_blank_lines` and `Constructs::html_tag_namespaces`, the presets that set them, the block and inline HTML scanners and value validators that share their grammar, the writer's joins after HTML blocks and its loose-list rule, and the carriers `Document::normalize` keeps.

## Validation

Run `html_blocks_continue_across_blank_lines_only_before_html`, which renders README shapes written for it as `CommonMark` renders them and agent cards and tables, with spaces and with tabs, as one HTML block, `html_flow_continues_across_blank_lines_before_html`, `html_blocks_continue_only_inside_their_containers` and `namespaced_tag_names_start_html_blocks` in `tests/html_flow.rs`, `namespaced_inline_tag_names` in `tests/html_text.rs`, `phone_autolinks_are_not_namespaced_tags` in `tests/link_scheme.rs`, and the doctests of both fields. Run `tests/contract.rs`, whose clauses 1.2 and 3.3 check the values and round trip and whose clause 3.4 checks that normalizing changes no HTML of a parsed document but in attention, over the `html` and `html-blocks` corpora too. Run the `html`, `html-blocks` and `blocky` corpora of `tests/roundtrip_fuzz.rs` and `tests/dialect_round_trip.rs`, so that documents with such HTML round trip through `normalize` and the writer, and the incremental parser corpus in `tests/incremental_parser.rs`. Check that the CommonMark specification suite, which runs under `commonmark()`, passes unchanged. Rendering crate READMEs from the registry with the default options and with `CommonMark`'s should find no document that renders worse than under `CommonMark`. Inspect the presets in `src/configuration.rs`.
