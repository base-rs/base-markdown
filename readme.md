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

### v0.8.0

- Run the instruction gate through base-benchmark's shared gate, and delete the private bench:instructions task. ([#572](https://github.com/base-rs/base-markdown/pull/572))
- Count each stage of bench:instructions from its function alone, and say counts are deterministic on one host, not every machine. ([#571](https://github.com/base-rs/base-markdown/pull/571))
- Make the instruction gate's workloads in Rust, so bench:instructions runs no Python. ([#570](https://github.com/base-rs/base-markdown/pull/570))
- Leave what writes nothing out of the children the writer plans, peeks at and writes, so unnormalized trees write in linear time. ([#568](https://github.com/base-rs/base-markdown/pull/568))
- Record the Markdown writer's allocations, instructions and time before and after #565 and #566. ([#567](https://github.com/base-rs/base-markdown/pull/567))
- Find the nodes that hold an HTML block in one forward walk, rather than copying the subtree on every write. ([#566](https://github.com/base-rs/base-markdown/pull/566))
- Reuse one attention scratch across a write's scopes, and record attention runs only when they are checked. ([#565](https://github.com/base-rs/base-markdown/pull/565))
- Add unemphasize, unstrong and unstrike, and check each attention edit's block in its place. ([#564](https://github.com/base-rs/base-markdown/pull/564))
- Make an unbound shortcut that an emphasis operation leaves before a link or call into text, as normalize makes it. ([#563](https://github.com/base-rs/base-markdown/pull/563))
- Say in contract 3.3 that the round trip normalizes what is read back, so a shortcut written as its label renders nested until then, and test it. ([#562](https://github.com/base-rs/base-markdown/pull/562))
- Add Buffer, buffers reused across conversions, with to_html, render_html and events mirroring the free functions. ([#561](https://github.com/base-rs/base-markdown/pull/561))
- Add emphasis on a range: Editor::emphasize, strong and strike, merged by normalize's phrasing rules and refusing what has no spelling. ([#560](https://github.com/base-rs/base-markdown/pull/560))
- Add the editing session, Document::edit, which keeps a resolution's bindings across its edits. ([#559](https://github.com/base-rs/base-markdown/pull/559))
- Size what the writer keeps per node by the subtree it writes, so writing one block is linear in that block. ([#558](https://github.com/base-rs/base-markdown/pull/558))
- Record that the instruction gate is a required check, and how to apply the ruleset without dropping it. ([#557](https://github.com/base-rs/base-markdown/pull/557))

### v0.7.0

**Breaking changes**

- `Document::is_normalized` is removed. Call `normalize`, which changes nothing on a normalized tree; a test can compare a normalized clone with the tree, node by node, by `Node`'s public `kind` and `span` and its `parent()`, `first_child()` and `next_sibling()`. ([#554](https://github.com/base-rs/base-markdown/pull/554))
- `ParseOptions` gains `unbound_references`, on in `ParseOptions::default()` and `Options::default()` and off in `Options::commonmark()` and `Options::gfm()`, so code that builds it with every field named needs the field, and serialized options without the `unboundReferences` key read it as on. Under the default options a bracket shape whose label no definition binds is a reference where it was text, in events, parsed trees and serialized documents, which changes what an unbound shortcut, collapsed or full reference does to emphasis and brackets around it, as in `*foo [bar* baz]`, which renders as text where it rendered emphasis, and `[foo][bar][baz]`, which reads as `[foo][bar]` and `[baz]`; `[^a b]` and other call shapes whose identifier holds a space are references, and `[^ a]` is a call whatever the definitions. `normalize` under the default options keeps such references where it made them text, `resolution.parse_children` reads a fragment without consulting definitions, and the writer refuses a full reference whose label an edit made a call's. ([#553](https://github.com/base-rs/base-markdown/pull/553))
- the event parser, the incremental parser and `Document::parse` give a hard break as one `EventKind::HardBreak`, whose span covers its backslash or spaces and its line ending, with no `EventKind::SoftBreak` after it; a renderer of events must write a hard break's line ending itself. Parsed trees and their serialized form change the same way. A hard break renders as `<br />` and a line ending wherever it is, so a built or edited tree with no soft break after one renders that line ending too, as at a block's end before normalizing. Event streams in the older form, with a soft break after each hard break, through `render_events` or `AstBuilder`, render `<br />` and two line endings, and serialized JSON from earlier releases reads as a hard break and a second line ending, which renders as `<br />` and two line endings, is written with the second as `&#xA;`, and makes `is_normalized()` false, as it does for a built tree that holds the pair, until `Document::normalize` joins it into the break; in an image's text, such a hard break renders as two spaces in the alternative text until then. `Resolution::text_content` and a heading's text give a hard break as one line ending, not two. ([#550](https://github.com/base-rs/base-markdown/pull/550))
- `Document::bindings` and `Bindings` are removed; build a `Resolution` with `Document::resolve`. `Document::definition`, `footnote_definition`, `destination`, `text_content`, `headings`, `subtree_events` and `render_node` are removed in favour of the same methods of `Resolution`, whose `destination` borrows for the document's lifetime and covers detached trees, where `Bindings` returned `None`. `to_markdown_node` takes `&Resolution` in place of `&Document`. `Document::parse_children(parent, markdown) -> Result<(), StreamError>` is removed: `Resolution::parse_children(parent, markdown) -> Result<Document<String>, StreamError>` returns the fragment, which `insert_from` puts in place. It reads against the document as it is, so a replacement extracts the old children first, then resolves and reads, or the fragment reads against the definitions it replaces; reading the fragment before extracting refuses what reading it after would, so a replacement can check first. It no longer rejects a fragment that defines a label twice or one its tree defines. `FootnotePolicy`, `InsertOptions::footnotes` and `Inserted::footnote_definitions` are removed. `insert_from` and `replace_heading_section` copy references and footnote calls as names, which bind in the target, copy every selected definition and footnote definition, and bring no other, so a copied reference whose definition stays behind is unbound until normalizing makes it text. `insert_from` copies nodes of a detached tree of the source, and the leftover contents of a slot that `normalize` removed, where it returned `StreamError::InvalidRange`. `set_kind`, `append_child` and `attach` accept a definition or footnote definition of a label or identifier its tree defines, and a move of one whose label has a copy, where they returned `StreamError::InvalidValue`. In a tree whose root is a footnote definition, a nested footnote definition of the root's identifier that ends first binds it, where the root did, which changes how subtrees of such a detached tree render alone. ([#543](https://github.com/base-rs/base-markdown/pull/543))
- the writer no longer returns an error with the rule id `list-number-too-long`, and an ordered list whose start is more than 999,999,999 is an invalid value, `StreamError::InvalidValue`, from `Document::set_kind`, `AstBuilder`, `render_events` and deserialization, where it was accepted and then refused when written. ([#536](https://github.com/base-rs/base-markdown/pull/536))
- `Tag::Item` gains `spread: bool`, so code that builds or matches it with all fields named needs `spread` or `..`. `NodeSyntax::ListItem` is removed: `syntax()` returns `None` for an item, `set_syntax` refuses one with `InvalidRange`, and `set_kind` is the one way to change an item's spread. An item's spread, now read from its kind, can differ from what `syntax()` inferred for a parsed item: for 22,388 gfm and 5,301 commonmark items of 2.83M generated inputs, 14,104 of them items of tight lists that the inference called spread, whose writes do not change. An edited item keeps the spread it was parsed with, where `syntax` reported `None` for it before. `normalize` changes an item's spread to the one it is written with, so a parsed document is not normalized where an item's recorded spread is not what it is written with. Serialized documents carry the spread in the kind. JSON written before this change reads an item without `spread` as not spread, through `serde(default)`, which can change the Markdown written for it, though never its HTML (25 of 12,442 corpus inputs), and JSON written before it that holds syntax set on an item, a spread or a disconnection, no longer loads. ([#532](https://github.com/base-rs/base-markdown/pull/532))
- edits, `AstBuilder` and deserialization no longer reject a footnote call in a link, a break in a table cell or a level 3 to 6 heading, or cell code or HTML a cell cannot hold with `InvalidNesting`; the writer refuses those trees with `unwritable-node` instead, and the renderer renders them. `parse_children` into a node below a link or cell, but not a link or cell itself, now reads the fragment as a paragraph's phrasing. ([#530](https://github.com/base-rs/base-markdown/pull/530))

**Changes**

- Record the measurement for 0.7.0, and correct the account of mixed-1m against Inkmark. ([#555](https://github.com/base-rs/base-markdown/pull/555))
- Remove Document::is_normalized, and test that normalizing changes nothing instead. ([#554](https://github.com/base-rs/base-markdown/pull/554))
- Add ParseOptions::unbound_references, on by default, under which every bracket shape is a reference whatever the definitions. ([#553](https://github.com/base-rs/base-markdown/pull/553))
- Time normalize on three more shapes of chains and wide lists from the single walk's reviews. ([#552](https://github.com/base-rs/base-markdown/pull/552))
- Stop normalize from normalizing each text node that joining removes as a tree of its own. ([#551](https://github.com/base-rs/base-markdown/pull/551))
- Give a hard break as one HardBreak node whose span covers its marker and its line ending. ([#550](https://github.com/base-rs/base-markdown/pull/550))
- Settle normalize's block rules in one walk over each tree's blocks. ([#549](https://github.com/base-rs/base-markdown/pull/549))
- Fold four of normalize's walks into the walks that already visit their nodes. ([#548](https://github.com/base-rs/base-markdown/pull/548))
- Record four ways cmark-gfm reads containers that the parser does not follow. ([#547](https://github.com/base-rs/base-markdown/pull/547))
- Gate the default preset's instructions too, and make a stated reason cover only the stages it names. ([#546](https://github.com/base-rs/base-markdown/pull/546))
- Record the design of the semantic editing layer, starting with emphasis on a range through an editing session. ([#545](https://github.com/base-rs/base-markdown/pull/545))
- Record that HTML is ahead of Inkmark on mixed-1m too when measured on one host. ([#544](https://github.com/base-rs/base-markdown/pull/544))
- Bind names through a Resolution borrowed from the document, and keep no binding index. ([#543](https://github.com/base-rs/base-markdown/pull/543))
- Decide whether a list item must start with a blank line by one recursive rule, so nested lists that need one are written. ([#542](https://github.com/base-rs/base-markdown/pull/542))
- Gate pull requests and the merge queue on each stage's instructions, counted by callgrind. ([#541](https://github.com/base-rs/base-markdown/pull/541))
- Judge a block's first line by one predicate for [www](http://www). literals and for separating an HTML start, so the two checks cannot drift. ([#540](https://github.com/base-rs/base-markdown/pull/540))
- Render unnormalized edited and built trees in the round-trip fuzz and fail on any escape from markup or raw HTML in safe mode. ([#539](https://github.com/base-rs/base-markdown/pull/539))
- Write a [www](http://www). literal that starts the line after a complete tag alone on a line as an explicit link, so it stays a link. ([#538](https://github.com/base-rs/base-markdown/pull/538))
- Write a list whose first item starts with a blank line after a paragraph wherever the two are already separated by a blank line. ([#537](https://github.com/base-rs/base-markdown/pull/537))
- Write an ordered list whose numbers would pass nine digits with the last number that fits, and refuse a start of more than nine digits. ([#536](https://github.com/base-rs/base-markdown/pull/536))
- Record that the core counts a definition in a list item as a block when it judges looseness, where cmark does not. ([#535](https://github.com/base-rs/base-markdown/pull/535))
- Render a hard break in an image's description as one space in alt whichever producer made it. ([#534](https://github.com/base-rs/base-markdown/pull/534))
- Record each item's spread when parsed, leave it alone on edits, and settle it in normalize to what the write gives. ([#532](https://github.com/base-rs/base-markdown/pull/532))
- Treat the rules that look at a node's ancestors as rules of spellability, which the writer checks, so that no edit climbs a node's ancestors. ([#530](https://github.com/base-rs/base-markdown/pull/530))
- Record a study of performance from the October revision that beat Inkmark to main. ([#529](https://github.com/base-rs/base-markdown/pull/529))
- Record that ancestor rules are spellability, that fragments parse through the target's resolution, and that the writer stays canonical. ([#527](https://github.com/base-rs/base-markdown/pull/527))
- Compare with Inkmark's CommonMark preset under the harness's CommonMark profile, so that both do the same work. ([#526](https://github.com/base-rs/base-markdown/pull/526))
- Record the decisions on names, resolution, derived state, HTML, the preserving write and performance, one concern per file. ([#524](https://github.com/base-rs/base-markdown/pull/524))
- Build the tree from the parser's own events without checking each one in release builds. ([#523](https://github.com/base-rs/base-markdown/pull/523))
- Refuse to write a link whose text would make the block it starts read as a definition. ([#522](https://github.com/base-rs/base-markdown/pull/522))
- Count every child when counting attention runs, and delete the filter for empty children that no normalized tree holds. ([#521](https://github.com/base-rs/base-markdown/pull/521))
- Expect a reference whose text holds an encoded line ending to be written full under Unwrap, as contract 3.3 says. ([#520](https://github.com/base-rs/base-markdown/pull/520))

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
