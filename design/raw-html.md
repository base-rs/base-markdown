# Raw HTML

## Requirement

The default options read raw HTML as authors and agents write it. An HTML block of kind 6 or 7 continues across blank lines before a line indented at least one column, and at least as far as the least indented of its lines before them, so HTML with blank lines between indented elements, such as nested `<div>`s or a `<table>` with blank lines between its cells, stays one block. A tag name may have one namespace prefix, as `<svg:circle/>`, in HTML blocks and inline HTML, where the prefix and the local name each follow the `CommonMark` tag-name rule.

Markdown that starts at the margin after a blank line is still Markdown under these rules, so GitHub's pattern `<details>\n<summary>…</summary>\n\n**bold**\n\n</details>` reads `**bold**` as strong. No angle-bracket autolink is a namespaced tag, so every autolink stays a link.

The `gfm()` and `commonmark()` presets read HTML as GitHub and `CommonMark` do, without either rule.

## Rationale

Agents generate HTML with semantic blank lines between elements. Under `CommonMark`, the first blank line ends the HTML block, and the indented HTML after it becomes indented code. The `<details>` pattern is common on GitHub and in agent output, and its Markdown body must keep rendering.

## Scope

`Constructs::html_block_blank_lines` and `Constructs::html_tag_namespaces`, the presets that set them, and the block and inline HTML scanners and value validators that share their grammar.

## Validation

Run `html_blocks_continue_across_blank_lines_by_default` and `namespaced_tag_names_start_html_blocks` in `tests/html_flow.rs`, `namespaced_inline_tag_names` in `tests/html_text.rs`, `phone_autolinks_are_not_namespaced_tags` in `tests/link_scheme.rs`, and the doctests of both fields. Run the `html`, `html-blocks` and `blocky` corpora of `tests/roundtrip_fuzz.rs`, which parse with the default options, so that documents with such HTML round trip through `normalize` and the writer. Check that the CommonMark specification suite, which runs under `commonmark()`, passes unchanged. Inspect the presets in `src/configuration.rs`.
