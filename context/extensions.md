# Extension Configuration

Every configuration parses the CommonMark core. `Constructs` selects extensions, `ParseOptions` holds the constructs, and `CompileOptions` controls HTML output. Angle-bracket autolinks always recognize email addresses and the library's known schemes, so `Option<std::io::Error>` stays text. `autolink_literal` controls bare links such as `www.example.com`.

```rust
use base_markdown::{to_html_with_options, Constructs, Options, ParseOptions, Strikethrough};

let options = Options {
    parse: ParseOptions {
        constructs: Constructs {
            table: true,
            strikethrough: Strikethrough::Double,
            ..Constructs::commonmark()
        },
    },
    ..Options::default()
};

let html = to_html_with_options("~~removed~~", &options);
assert_eq!(html, "<p><del>removed</del></p>");
```

`Constructs` has eight extension switches, `frontmatter`, `autolink_literal`, `table`, `task_list_item`, `inline_code_info`, `html_block_blank_lines`, `html_tag_namespaces`, and `footnote`, and one extension setting, `strikethrough`. `footnote` enables footnote definitions (`[^a]: b`) and the calls that refer to them (`a[^b]`) together; without it, `[^a]: b` is a link reference definition whose label starts with `^`. The default presets enable the GFM extensions, frontmatter, inline code languages and the two HTML extensions, and the `commonmark()` presets enable none; start from `commonmark()` to enable extensions one by one.

`strikethrough` is a `Strikethrough` rather than a boolean, as it also selects which runs of tildes delimit strikethrough: `Off` reads none, `Double` reads `~~a~~` but leaves `~a~` as text, since `~` often means "approximately", as in `~5 min`, and `SingleOrDouble` reads both, as GitHub does. The `default()` presets use `Double`, the `gfm()` presets `SingleOrDouble` and the `commonmark()` presets `Off`. A document holds strikethrough under either setting other than `Off`, and the Markdown writer always writes `~~`, which both read. HTML options use the same feature names: `CompileOptions::footnote_label`, `footnote_back_label`, `footnote_clobber_prefix`, `footnote_label_attributes`, `footnote_label_tag_name`, `task_list_item_checkable`, and `tagfilter`.

`inline_code_info` reads a language prefix directly before inline code, so ``Call rust:`main()`.`` renders `<p>Call <code class="language-rust">main()</code>.</p>`. A language is ASCII, starts with a letter or digit, and may contain `_`, `-`, `+`, `#` and `.`. It changes how CommonMark reads a word and `:` directly before a backtick, which the `gfm()` and `commonmark()` presets keep as text, as GitHub does; a space before the backtick keeps it text in every preset. A literal autolink ends before a language, so ``www.a.b:`c` `` is code in the language `www.a.b`, though it still runs across code without one, as on GitHub, where ``www.a.b:`c` `` is one link. So the `default()` presets, and `to_html`, `normalize_markdown` and `Document::parse` with them, read ``a_b:`c` `` as code in the language `a_b`, and the Markdown writer escapes the `:` of text before code without a language when the characters before that `:` would read as a language, so text `a_b:` before such code is written ``a_b\:`c` ``, and text `(:` or `-:` as it is.

`html_block_blank_lines` and `html_tag_namespaces` make raw HTML robust, as agents and formatters write it with blank lines between elements. Under `html_block_blank_lines`, HTML that starts a line after blank lines inside an HTML block of kind 6 or 7 continues the block, at any indentation, and a comment, `<pre>`, `<script>` or similar (kinds 1–5) runs to its own end, as in `CommonMark`, after which the block goes on; anything else after a blank line ends the block there, exactly as in `CommonMark`. Exactly: the line continues every container, and starts a block of kind 6 or 7, or of kinds 1–5 indented four columns or more, counted from where the containers end as for indented code, with tabs to their true columns; one of kinds 1–5 indented less is a block of its own, as in `CommonMark`, and one that no line closes runs to the end of its container. So `<div>\n  <div>\n    <p>a</p>\n\n    <p>b</p>\n  </div>\n</div>` is one HTML block, where `CommonMark` ends the block at the blank line and reads `    <p>b</p>` as indented code, while Markdown after a blank line is Markdown as in `CommonMark`, however far it is indented: `<details>\n<summary>More</summary>\n\n**bold**\n\n</details>` reads `**bold**` as strong, and badges indented in a centered `<div>` are links. A comment, `<pre>` or `<script>` with blank lines in it, indented in a `<div>`, so stays one block with the `<div>`, rather than ending at the first blank line; one that no line closes runs to the end of its container, as an unclosed one at the margin does, where `CommonMark` would show it as indented code. Text, not tags, indented four columns or more after a blank line is still indented code. A blank line kept inside a block, like one inside fenced code, does not make a list loose. `html_tag_namespaces` reads a tag name of a prefix and a local name divided by one `:`, each a letter followed by letters, digits and `-`, so `<svg:circle/>` and `</m:math>` are tags and `<a:1>` and `<a::b>` are text. No angle-bracket autolink is such a tag, so `<tel:1>` is a link. The `default()` presets enable both, and the `gfm()` and `commonmark()` presets neither, as GitHub and `CommonMark` read such HTML as they do.

`Constructs::gfm()`, `ParseOptions::gfm()`, `CompileOptions::gfm()`, and `Options::gfm()` remain presets for the GitHub-flavored Markdown combination, and the `commonmark()` presets of the same types enable no extensions. Their individual features can still be adjusted afterward. References to GFM in specifications and corpus names identify the dialect being compared.

## Migrating configuration names

Remove the following fields from `Constructs` literals and their camel-case equivalents from stored configuration. These constructs are always enabled, even if an old configuration set them to `false`:

- Blocks: `block_quote`, `code_indented`, `code_fenced`, `definition`, `heading_atx`, `heading_setext`, `html_flow`, `list_item`, `thematic_break`.
- Inlines: `attention`, `autolink`, `character_escape`, `character_reference`, `code_text`, `hard_break_escape`, `hard_break_trailing`, `html_text`, `label_start_image`, `label_start_link`, `label_end`.

Replace `footnote_definition` and `label_start_footnote` with `footnote`, which enables footnote definitions and calls together; in stored configuration the old `footnoteDefinition` and `labelStartFootnote` keys are ignored, and `footnote` takes its default value when missing.

Remove `gfm_` from individual extension fields. For example, `constructs.gfm_table` becomes `constructs.table`, `parse.gfm_strikethrough_single_tilde` became `parse.strikethrough_single_tilde`, which is now `constructs.strikethrough` as below, and `compile.gfm_footnote_label` becomes `compile.footnote_label`. Internal modules, tokenizer names, and scratch fields follow the same syntax-based naming; `gfm_footnote_definitions` becomes `footnote_definitions`.

Serialized configuration uses the corresponding names without the `gfm` prefix: `gfmTable` becomes `table`, `gfmStrikethroughSingleTilde` became `strikethroughSingleTilde`, which is now `strikethrough` as below, and `gfmFootnoteLabel` becomes `footnoteLabel`. Other multiword names continue to use camel case, such as `autolinkLiteral` and `taskListItem`. This is a breaking Rust API and configuration-format rename; update stored configuration and callers together.

`constructs.strikethrough: true` becomes `Strikethrough::Double` (`"double"`), or `Strikethrough::SingleOrDouble` (`"singleOrDouble"`) where `parse.strikethrough_single_tilde` (`strikethroughSingleTilde`) was `true`, and `false` becomes `Strikethrough::Off` (`"off"`); the removed `strikethroughSingleTilde` key is silently ignored, and a boolean `strikethrough` fails to deserialize. As the tilde setting moved into `Constructs`, constructs combined with another preset's parse options now bring their own: `ParseOptions { constructs: Constructs::gfm(), ..ParseOptions::default() }` strikes `~a~` through, where it was text, and `ParseOptions { constructs: Constructs::default(), ..ParseOptions::gfm() }` leaves `~a~` as text, where it was struck through.

`parse.inline_code_info` (`inlineCodeInfo`) is now `constructs.inline_code_info` (`inlineCodeInfo` in `constructs`), and `true` in the `default()` presets; the old key is silently ignored, and stored constructs without the new key read it as `true`. The constructs bring it too, so `ParseOptions { constructs: Constructs::default(), ..ParseOptions::gfm() }` now reads a language.

`parse.html_block_blank_lines` (`htmlBlockBlankLines`) and `parse.html_tag_namespaces` (`htmlTagNamespaces`) are now `constructs.html_block_blank_lines` and `constructs.html_tag_namespaces`, under the same camel-case keys in `constructs`, and `true` in the `default()` presets; the old keys are silently ignored, and stored constructs without the new keys read them as `true`.
