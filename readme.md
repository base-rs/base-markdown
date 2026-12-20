# `base-markdown`

A Markdown parser for Rust that follows CommonMark, apart from a documented restriction on angle-bracket autolinks, with pull events, a source-backed AST, extensions, and HTML and Markdown renderers. It builds on [`markdown-rs`](https://github.com/wooorm/markdown-rs), with compact CommonMark parsing and a single source-backed document representation. That restriction is deliberate: only a fixed table of schemes, such as `https://`, `mailto:` and `tel:`, and email addresses form angle-bracket autolinks, so text such as `Option<std::io::Error>` stays text.

[![Build][badge-build-image]][badge-build-url] [![Coverage][badge-coverage-image]][badge-coverage-url]

## Motivation

Socketry's documentation tooling needs to inspect, edit, and render Markdown sections as structured data. This fork builds on `markdown-rs` with a pull-based event parser, a single source-backed document AST with editing helpers, shared HTML and Markdown renderers, and optional syntax extensions for richer documentation.

## Usage

```sh
cargo add base-markdown
```

The library supports Rust 1.88 and later.

For direct conversion from Markdown source to HTML:

```rust
let html = base_markdown::to_html("## Hello, *world*!");
assert_eq!(html, "<h2>Hello, <em>world</em>!</h2>");
```

The default options are `CommonMark` with GFM tables, task list items, footnotes, `~~` strikethrough and literal autolinks, plus frontmatter, inline code languages, which read ``rust:`main()` `` as code in Rust where GitHub and `CommonMark` read `rust:` as text, and robust raw HTML: an indented HTML block continues across blank lines between its elements, where GitHub and `CommonMark` end it, and namespaced tags such as `<svg:circle/>` are HTML. `Options::gfm()` follows GitHub more closely, with single-tilde strikethrough and the tag filter, and `Options::commonmark()` enables no extensions. The [`Options`](https://docs.rs/base-markdown/latest/base_markdown/struct.Options.html) documentation lists each preset and how it differs from its namesake:

```rust
use base_markdown::{to_html, to_html_with_options, Options};

assert_eq!(to_html("~~done~~"), "<p><del>done</del></p>");
assert_eq!(to_html_with_options("~~done~~", &Options::commonmark()), "<p>~~done~~</p>");
```

`ParseOptions` now selects [extensions](context/extensions.md) only, one field for each. `Constructs` is removed and its fields are fields of `ParseOptions`: `ParseOptions { constructs: Constructs { table: true, ..Constructs::commonmark() } }` is now `ParseOptions { table: true, ..ParseOptions::commonmark() }`, and serialized parse options are flat, `{"table": true}` rather than `{"constructs": {"table": true}}`, where a `constructs` key is ignored. When upgrading, remove settings for core syntax such as `heading_atx`, `code_fenced`, and `autolink`. All three presets already enabled the full core. Use `autolink_literal` for bare URLs and `MarkdownOptions::fences` to choose how the writer formats code blocks. `footnote_definition` and `label_start_footnote` are now one switch, `footnote`. `ParseOptions::strikethrough` is now a `Strikethrough`, `Off`, `Double` or `SingleOrDouble`, which replaces `ParseOptions::strikethrough_single_tilde`, and `ParseOptions::inline_code_info`, `html_block_blank_lines` and `html_tag_namespaces` are on by default. [The migration](context/extensions.md#migrating-configuration-names) maps the old settings to it.

See the [API documentation](https://docs.rs/base-markdown/latest/base_markdown/) for pull events, document editing, parser options, and frontmatter, the [architecture guide](context/pull-parser.md) for the parser design, and the [performance comparison](benches/comparison/readme.md) for benchmarks against other Markdown engines.

## Releasing

Prepare a release with `cargo bake cargo:release:patch` (or `minor`, `major`, or `bump --version X.Y.Z`), which bumps the version, commits it with a `Release: vVERSION` trailer, validates it and opens the release pull request. After review and merge, GitHub Actions publishes the release when the configured `crates-io` environment approves it, then creates or updates the matching GitHub Release from `releases.md`. Follow the shared [Releasing skill](https://github.com/base-rs/base-project/blob/main/context/releasing.md) for the standard process.

## Releases

<!-- bake-readme:releases:start -->

See [releases.md](releases.md) for the full release history.

### v0.6.0

**Breaking changes**

- `Document::normalize` keeps duplicate definitions, which it removed, so normalized trees, their JSON and their written Markdown hold them, and `is_normalized` accepts a tree with copies. A definition whose label has a copy cannot be moved with `attach` while the copy stays (§2.4). ([#509](https://github.com/base-rs/base-markdown/pull/509))

**Changes**

- Check that attention runs are the planned ones from the tests on normalized trees, so that writing never panics in a debug build. ([#518](https://github.com/base-rs/base-markdown/pull/518))
- Accept a definition whose label would read as a footnote definition's wherever an edit puts it, and leave the refusal to the writer. ([#517](https://github.com/base-rs/base-markdown/pull/517))
- Join a soft break into the soft break before it, as the parser never gives two in a row. ([#516](https://github.com/base-rs/base-markdown/pull/516))
- Join adjacent inline code with a space between where what encloses it does not hold the joined value, so that a table cell can hold it. ([#515](https://github.com/base-rs/base-markdown/pull/515))
- Decode an email literal's destination in the text the inline parser reads, so that one across container prefixes neither panics nor misreads. ([#514](https://github.com/base-rs/base-markdown/pull/514))
- Write a shortcut reference that would read as a task checkbox at the start of a list item as a collapsed reference. ([#513](https://github.com/base-rs/base-markdown/pull/513))
- Delete the writer's handling of two shapes that neither the parser nor normalize gives. ([#511](https://github.com/base-rs/base-markdown/pull/511))
- Look for a `<` in written text without first asking whether email autolinks form in its scope. ([#510](https://github.com/base-rs/base-markdown/pull/510))
- Keep every copy of a definition when normalizing, so that normalize canonicalizes without deciding which copies the writer needs. ([#509](https://github.com/base-rs/base-markdown/pull/509))
- Take a soft break to start with a line ending without writing it on trial. ([#507](https://github.com/base-rs/base-markdown/pull/507))
- Check in debug builds that `normalize` leaves a valid tree. ([#505](https://github.com/base-rs/base-markdown/pull/505))
- Write a line ending in text in image text as a character reference, so that it reads back as text. ([#503](https://github.com/base-rs/base-markdown/pull/503))
- Record the library's layers: the tree, normalize, the two writes and the semantic editing API. ([#501](https://github.com/base-rs/base-markdown/pull/501))

### v0.5.0

**Breaking changes**

- values in table cells change where the source has `\|` in an autolink, inline HTML or a URL or `www.` literal. `| <b t="a\|b"> |` now stores the inline HTML `<b t="a|b">`, where 0.4.0 stored `<b t="a\|b">`, and `| <http://a/\|> |` links `http://a/|`, where 0.4.0 linked `http://a/\|`. Inline HTML or code in a table cell whose value holds a `|` after an odd number of backslashes, such as HTML that 0.4.0 stored in JSON or an event stream, is now rejected with `StreamError::InvalidNesting` wherever it enters a document or renderer: when a `Document` is deserialized, when `AstBuilder::finish` builds one from an event stream, by `Document::attach`, `Document::append_child` and `Document::set_kind`, and by `render_events`. ([#488](https://github.com/base-rs/base-markdown/pull/488))
- `CompileOptions::footnote_label_tag_name` is an `Option<HtmlTagName>`, not an `Option<String>`: write `Some(HtmlTagName::new("h1")?)` for `Some("h1".into())`. Some names that rendered before are now refused, by `HtmlTagName::new` and when deserializing a `footnoteLabelTagName`: names with `_`, `.` or `:`, such as `my_label` or `svg:title`, names with characters outside ASCII, and the empty string, besides names that added attributes, such as `h2 onclick=alert(1)`. ([#487](https://github.com/base-rs/base-markdown/pull/487))

**Changes**

- State the round trip the writer guarantees for parsed, normalized and other trees. ([#498](https://github.com/base-rs/base-markdown/pull/498))
- Count only a soft break that directly follows a hard break as its line ending when the harness compares unwrapped trees. ([#497](https://github.com/base-rs/base-markdown/pull/497))
- Escape a `<` where later siblings complete an email autolink, and move recorded offsets with every edit of written output. ([#491](https://github.com/base-rs/base-markdown/pull/491))
- Read an escaped pipe in a table cell as a pipe in autolinks, inline HTML and literals, as cmark-gfm does. ([#488](https://github.com/base-rs/base-markdown/pull/488))
- Escape HTML in an image's alternative text whatever the options, and take only a tag name for the footnote label's tag. ([#487](https://github.com/base-rs/base-markdown/pull/487))
- List the backslash hard break before a lazy continuation line among cmark-gfm's inconsistencies. ([#486](https://github.com/base-rs/base-markdown/pull/486))
- Close an unclosed fenced code block that an edit has put anything after, so that a normalized document renders as it reads back. ([#482](https://github.com/base-rs/base-markdown/pull/482))
- Find the blank line an unclosed HTML block takes last through footnote definitions too, so that the list it shows loose is written loose. ([#481](https://github.com/base-rs/base-markdown/pull/481))
- Let a `>` line end a block quote's last paragraph wherever the quote ends the block before, so that such a tight list stays tight. ([#479](https://github.com/base-rs/base-markdown/pull/479))
- Find the next sibling that writes anything once per run, so that writing a run of siblings that write nothing takes linear time. ([#475](https://github.com/base-rs/base-markdown/pull/475))

### v0.4.0

**Breaking changes**

- an inline link or image whose parenthesized title holds an unescaped `(`, such as `[a](u (b(c)))`, is now text rather than a link, as the spec and GitHub read it, so such documents give different events, trees and HTML. ([#471](https://github.com/base-rs/base-markdown/pull/471))
- `[^n][ab]` where `[ab]` is a link reference definition is now a link whose text is `^n`, as on GitHub, where it was a footnote call followed by a reference, so such documents give different events, trees and HTML. A built shortcut or collapsed reference straight after a footnote call whose label would bind to it, and whose text has no other spelling, such as raw HTML or an autolink alone, is refused by the writer with `unwritable-node`, where it was written so that it read back as another link. ([#462](https://github.com/base-rs/base-markdown/pull/462))
- `Document::syntax` returns `None` for a list item whose blocks an edit has changed, or the last block its spread was read through, where it returned a spread inferred from the source, and `insert_from` and `parse_children` no longer store a spread worked out from the copied blocks. Code that reads an edited item's spread should treat `None` as not spread, as the writer does; `set_syntax` still records one that stays through edits below the item. ([#466](https://github.com/base-rs/base-markdown/pull/466))
- `Document::text_mut` is removed. Set the value of text or a soft break with `Document::set_text(id, value)`, which checks the value first and changes nothing when it is invalid: it returns `StreamError::InvalidValue` for text holding NUL or a soft break holding anything but `\n`, and `StreamError::InvalidRange` for any other kind of node. It takes time linear in the new value. To append, read the value, append, and set it: replace `document.text_mut(id)?.push_str(s)` with `let value = format!("{}{}", document.text_content(id), s); document.set_text(id, value)?`, and `*document.text_mut(id)? = value` with `document.set_text(id, value)?`. ([#447](https://github.com/base-rs/base-markdown/pull/447))
- a soft break holds `\n`, the line ending the parser stores for one. The writer writes a soft break as a line ending whatever it holds, which reads back as `\n`, while the renderer rendered its value, so any other value rendered differently once written. Another value is rejected with `StreamError::InvalidValue` wherever an event enters a document or renderer: `Document::set_kind`, `Document::append_child`, `AstBuilder`, `render_events`, `EventHtmlRenderer` and deserialization. ([#447](https://github.com/base-rs/base-markdown/pull/447))
- footnote numbers and back references change in documents where a footnote call sits inside a footnote definition that is a copy, or inside one that no rendered call binds: such calls are no longer counted, so later footnotes are numbered from the calls the output shows, as GitHub numbers them, and no back reference points at a call that is not rendered. `render_node` of a footnote definition alone renders nothing, as nothing in the fragment calls it, as `render_html` already rendered an uncalled definition. ([#446](https://github.com/base-rs/base-markdown/pull/446))
- the spaces and tabs after a task item's checkbox are no longer part of its paragraph's text, all of them. `- [ ] a` now gives the text `a`, not ` a`, and `- [ ] a` gives `a`, not ` a`, in events, `text_content`, the tree and serde. Spaces and tabs before a line ending right after the marker are its syntax too, so `- [ ] \n b` no longer reads a hard break, as on GitHub. A line tabulation or form feed after the marker stays text. Parsing never gives a task's text a leading space or tab; one that a built tree gives it is content, which the writer encodes (`- [ ] &#x20;a`), and `normalize` no longer adds a space. A task paragraph of whitespace text alone is now a task with that text, not an ordinary item. A task marker that ends its paragraph is now an empty task: `- [ ]`, `- [x]`, `- [ ] ` and `*\n [x]` give a task item with an empty paragraph, where they gave the text `[ ]` or `[x]`, and `- [x]` with a `[x]: /d` definition gives one where it gave a link. `normalize` keeps an empty task, and a task paragraph of breaks alone loses its breaks but keeps its checkbox, where it lost the checkbox; `is_normalized` accepts an empty task. The writer writes an empty task as `- [ ]`, writes the checkbox with one space after it, where it wrote a tab that followed the marker, and writes `- [ ]\n b` without the space it wrote after the checkbox. The HTML renderer writes one space after the checkbox, unless the paragraph starts with a soft break, so an empty task renders `<input … /> `, as GitHub renders `- [ ] `, a tab after the marker renders as a space, as on GitHub, and a line tabulation or form feed after the marker stays text, after that space, as on GitHub. ([#443](https://github.com/base-rs/base-markdown/pull/443))

**Changes**

- End an inline link's parenthesized title at the first unescaped parenthesis, as the spec and definitions do. ([#471](https://github.com/base-rs/base-markdown/pull/471))
- Decide which copied definitions a loose list keeps on the shape `normalize` gives it, so that one `normalize` always reaches a normalized document. ([#468](https://github.com/base-rs/base-markdown/pull/468))
- Add no separator when `insert_from` copies into an inline document, so that a root holding phrasing never holds one. ([#470](https://github.com/base-rs/base-markdown/pull/470))
- Document that a spread pinned before a JSON round trip, and its copy, count as set by hand. ([#469](https://github.com/base-rs/base-markdown/pull/469))
- Read `[^n][ab]` as a reference with the text `^n` when `[ab]` is defined, as cmark-gfm does, and write link text after a call so that it does not bind. ([#462](https://github.com/base-rs/base-markdown/pull/462))
- Disconnect an item's authored syntax when an edit changes its blocks, so that it never reports a spread the source no longer shows. ([#466](https://github.com/base-rs/base-markdown/pull/466))
- Trust a parsed document's values in release builds and check them with debug assertions, so that parsing no longer validates its own output twice. ([#465](https://github.com/base-rs/base-markdown/pull/465))
- Expect `Document::parse` to succeed in the fuzz targets, so that invalid parser output is a crash, and document running them. ([#464](https://github.com/base-rs/base-markdown/pull/464))
- State the writer's performance budget as measured costs, and record its Markdown output against comrak and Inkmark. ([#463](https://github.com/base-rs/base-markdown/pull/463))
- Run long test sweeps on a few threads and at smaller default sizes, with full sizes in a required fuzz job, so that the test suite takes about 7 s. ([#445](https://github.com/base-rs/base-markdown/pull/445))
- Normalize an inline document as a paragraph is normalized, so that every normalized inline document is written as it reads back. ([#461](https://github.com/base-rs/base-markdown/pull/461))
- Keep the copied definitions a loose list needs to be written loose when normalizing. ([#454](https://github.com/base-rs/base-markdown/pull/454))
- Record that the tree holds what the source says with nothing derived stored, and gather the editing API's invariants in one section. ([#460](https://github.com/base-rs/base-markdown/pull/460))
- Read a complete HTML tag on a lazy continuation line as part of the paragraph, as it cannot interrupt one. ([#459](https://github.com/base-rs/base-markdown/pull/459))
- Make a list loose when an HTML block directly in one of its items ends on a blank line, as cmark does. ([#458](https://github.com/base-rs/base-markdown/pull/458))
- Forget a blank line inside a block quote when the quote closes, so that it no longer makes the list around it loose. ([#457](https://github.com/base-rs/base-markdown/pull/457))
- Forget an empty list item once any item ends, so that a later blank line no longer closes the item that holds it. ([#456](https://github.com/base-rs/base-markdown/pull/456))
- Normalize the trees that normalizing another tree leaves behind the walk, so that one `normalize` always gives a normalized document. ([#455](https://github.com/base-rs/base-markdown/pull/455))
- Rebuild separators in `normalize` where and as the parser places them, so that edited trees normalize to what their written Markdown reads back as. ([#378](https://github.com/base-rs/base-markdown/pull/378))
- Join the paragraph after an empty task's paragraph into it in a tight item, so that normalizing an empty task no longer panics. ([#453](https://github.com/base-rs/base-markdown/pull/453))
- Count no footnote call in an image's alternative text, so that no back reference points at a call that is not rendered. ([#451](https://github.com/base-rs/base-markdown/pull/451))
- Keep a copied definition when normalizing where the paragraph after it would otherwise start an HTML block, so that such parsed documents can be written. ([#450](https://github.com/base-rs/base-markdown/pull/450))
- Render a tight paragraph after another block of its item on a line of its own, as cmark-gfm does, separator or not. ([#449](https://github.com/base-rs/base-markdown/pull/449))
- Replace `Document::text_mut` with `Document::set_text`, which checks a value before setting it. ([#447](https://github.com/base-rs/base-markdown/pull/447))
- Count only the footnote calls that are rendered, so that footnote numbers and back references follow the calls in the output. ([#446](https://github.com/base-rs/base-markdown/pull/446))
- Find where a parenthesized link title ends once for a run of titles, so that unclosed titles parse in linear time. ([#438](https://github.com/base-rs/base-markdown/pull/438))
- Read the whitespace after a task checkbox as the marker's syntax, and a marker that ends its paragraph as an empty task. ([#443](https://github.com/base-rs/base-markdown/pull/443))
- Learn what follows a child without writing it on trial and scan for escape-rule neighbours only where they matter, so that writing costs less again. ([#444](https://github.com/base-rs/base-markdown/pull/444))
- Remove the rows of closed issues from the contract's known gaps. ([#442](https://github.com/base-rs/base-markdown/pull/442))
- Let an item that starts with a fence take any padding, so that an HTML block after its nested list can be kept out of it. ([#440](https://github.com/base-rs/base-markdown/pull/440))
- Under `tight_definitions`, join a spread item's definitions with a blank line where nothing else shows it is spread. ([#441](https://github.com/base-rs/base-markdown/pull/441))
- Follow cmark-gfm on line tabulations and form feeds around task markers and table cells, and read a task marker after a definition as text. ([#439](https://github.com/base-rs/base-markdown/pull/439))
- Find each label's binding with a cursor and compare footnote labels without allocating, so that parsing label-dense documents costs less. ([#437](https://github.com/base-rs/base-markdown/pull/437))
- Stop escaping a literal `*`, `_` or `~` where it cannot be read as emphasis or strikethrough. ([#434](https://github.com/base-rs/base-markdown/pull/434))
- Drop the continuation indent before inline HTML after a line ending written as `&#xA;`, so that it reads back as inline HTML. ([#397](https://github.com/base-rs/base-markdown/pull/397))
- Read a task marker only with a space, `x` or `X` between its brackets, as cmark-gfm does. ([#430](https://github.com/base-rs/base-markdown/pull/430))
- Drop a continuation line's indentation from a code span that crosses lines, as the CommonMark spec does. ([#429](https://github.com/base-rs/base-markdown/pull/429))
- Read a hard break where a tab comes among the trailing spaces before a line ending, as the CommonMark spec does. ([#428](https://github.com/base-rs/base-markdown/pull/428))
- Read NUL as U+FFFD in emphasis flanking and literal autolinks, as CommonMark requires everywhere. ([#435](https://github.com/base-rs/base-markdown/pull/435))
- Add no line-start escapes after a carriage return that text writes as `&#xD;`, as it starts no line there. ([#433](https://github.com/base-rs/base-markdown/pull/433))
- Read `\|` in a reference label in a table cell as cmark-gfm does, so that labels holding pipes bind there. ([#432](https://github.com/base-rs/base-markdown/pull/432))
- Run the timing-based linear-time tests in their own suite and required CI job, so that machine load cannot fail unrelated changes. ([#427](https://github.com/base-rs/base-markdown/pull/427))
- Write no blank line between the blocks of an item of a tight list for the spread it records, so that the list does not read back loose. ([#426](https://github.com/base-rs/base-markdown/pull/426))
- Write a collapsed or shortcut reference whose text holds a hard break with its label, so that it keeps its kind. ([#425](https://github.com/base-rs/base-markdown/pull/425))
- Skip escape rules that text cannot match and learn the edges of verbatim text without trial writes, so that attention prose costs less to write. ([#424](https://github.com/base-rs/base-markdown/pull/424))
- Reject adding or relabelling a `^` link reference definition where it could not be written under footnotes, and options that turn footnotes on over one. ([#404](https://github.com/base-rs/base-markdown/pull/404))
- Refuse to write an inline document or lone node that starts or ends with a break, or holds empty inline code, as it would read back as something else. ([#385](https://github.com/base-rs/base-markdown/pull/385))
- Judge a task item's first line with its checkbox when checking for a delimiter row, so that it is not read back as a table. ([#394](https://github.com/base-rs/base-markdown/pull/394))
- Record when the GFM dialect follows cmark-gfm and when it does not, and give each difference from GitHub its reason. ([#411](https://github.com/base-rs/base-markdown/pull/411))
- End a list's HTML with a line ending when a link reference definition follows it, as cmark does. ([#419](https://github.com/base-rs/base-markdown/pull/419))
- Write an item that starts with indented code with one space after its marker, so that the code reads back without the padding. ([#418](https://github.com/base-rs/base-markdown/pull/418))
- Fence code that indented code would join to the block before it, where `fences: false` wrote `<!---->` between them. ([#417](https://github.com/base-rs/base-markdown/pull/417))
- Write a reference in a table cell whose label holds a pipe so that the pipe does not end the cell, and refuse one that cannot be. ([#407](https://github.com/base-rs/base-markdown/pull/407))
- Read an email literal through escapes and character references, as cmark-gfm does. ([#416](https://github.com/base-rs/base-markdown/pull/416))

<!-- bake-readme:releases:end -->

## See Also

- [`markdown-rs`](https://github.com/wooorm/markdown-rs) — the upstream parser.
- [CommonMark](https://commonmark.org/) — the Markdown specification.

## Contributing

Please open an issue or pull request on [GitHub](https://github.com/base-rs/base-markdown).

### Agent Context

Run `cargo bake agent:context:install` to install shared context and skills. Use `cargo bake agent:context:list` and `cargo bake agent:context:show` to discover relevant guides, follow `agents.md` if present, and apply skills under `.agents/skills/`. The installer preserves repository-owned `agents.md`; it does not create or regenerate that file.

[badge-build-image]: https://github.com/base-rs/base-markdown/actions/workflows/test.yml/badge.svg

[badge-build-url]: https://github.com/base-rs/base-markdown/actions

[badge-coverage-image]: https://github.com/base-rs/base-markdown/actions/workflows/test.yml/badge.svg

[badge-coverage-url]: https://github.com/base-rs/base-markdown/actions/workflows/test.yml
