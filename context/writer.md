# The Writers

An orientation to what turns a document back into text: the Markdown writer, with its canonical and planned preserving writes, and the HTML renderer. It says how each works and where the requirements and contracts that govern them are. The requirements are in `design/`, the contracts in `context/normalize-serialize.md`; this overview states none of its own.

## The Markdown writer today

`to_markdown`, `to_markdown_with_options` and `to_markdown_node` (`src/markdown/`) walk a document's nodes by ID and write Markdown into one string, for the document's dialect, `Document::parse_options`. They choose markers, indentation and escapes, sharing the parser's predicates for block starts, definitions, tables and HTML, so that what they write reads back as what they were given (`context/markdown-architecture.md`). The attention planner (`src/markdown/attention.rs`) chooses how each run of emphasis, strong and strikethrough is written against the characters around it; `State::check_runs`, which the tests and fuzz sweeps ask through `runs_as_planned`, checks that the runs written read back as planned. References are looked up in the document's index of its definitions, or in a table of the subtree written.

`normalize_markdown(s)` parses `s` with the default options, normalizes it and writes it (contract 5.5).

What a write guarantees depends on the tree (`design/round-trip.md`):

- a parsed tree, once normalized, reads back as the same tree, or is refused for one class of shapes;
- an edited tree, once committed, reads back as the same tree or is refused for a shape contract 3.3 lists, and is never misread;
- any other tree is written as best it can, without panicking (contract 5.2).

Writing may return the resource limits of contract 5.3, such as nesting more than 128 levels deep. HTML blocks that the parser continues over blank lines are written where they read back as themselves (`design/raw-html.md`). The writer's cost per byte has its own budget (`design/writer-budget.md`), within the linear time of `design/linear-time.md`.

## The two writes

The **canonical write** is implemented: `normalize`, then `to_markdown`, as `normalize_markdown` does. Its output is a fixed point: read back, normalized and written again, it gives the same bytes. It copies the spelling a node records where that reads back: a link's form, frontmatter's info and whether its fence is `+++`, and each ordered item's number, `NodeSyntax::Item`, as its source writes it, leading zeros included, or an edit gave it, or its list's start where it has none (#595, #634). The **preserving write** is planned: an unedited parsed document is written back as its exact source, and after edits only the edited blocks are spelled again, recognized when writing rather than tracked. `design/layers.md` states both, and `design/preserving-write.md` the preserving write's design and its open question.

## The HTML renderer

`EventHtmlRenderer` (`src/event_html_renderer.rs`) writes HTML from events. `to_html` gives it the parser's events, and `Document::render_html` the document's, `Document::events`, in which a bound reference is `Target::Resolved` to its definition and an unbound one is its text (contract 2.5). So the HTML of a parsed document is the parser's: `render_html` of `Document::parse(s, &options.parse)` equals `to_html_with_options(s, &options)`. `render_events` takes resolved targets only, and rejects a `Target::Reference`. `render_node` renders one subtree with the document's bindings, with the footnote definitions that its calls bind after it, and never writes part of its output and then fails. Every tree renders, normalized or not, and rendering never panics (`design/html-rendering.md`). Contract 5.4 in `context/normalize-serialize.md` states these guarantees, and the clause 5.4 tests of `tests/contract.rs` check them. The renderer finds a paragraph's tightness and an item's ending as it goes, rather than reading them from the tree (`design/derived-state.md`).

## What is planned

- **The preserving write** (`design/preserving-write.md`); the writer is canonical for now, but for the spelling a node records, which it copies (above). It would recognize untouched blocks when it writes: a block is untouched if its values are still ranges of the source and its structure still matches what its span parses to. Whether that catches every edit, including a moved block, a definition added or removed elsewhere, and a `set_syntax` override, is open, and must be proven before it is built.
- **A resolution context** (`design/resolution.md`): rendering, writing and `normalize` borrow a `Resolution` for bindings, instead of reading the document's index.
- **Ancestor rules as spellability** (`design/layers.md`): the commit repairs a tree that breaks one (`design/spelling.md`, *No spelling*), the writer refuses what is left, and the renderer gives each a defined output, such as a footnote call in a link that renders as a link as its text.

## Governing documents

- `design/round-trip.md`: what each write guarantees.
- `design/html-rendering.md`: what HTML rendering guarantees for every tree.
- `design/preserving-write.md`: the planned preserving write.
- `design/layers.md`: the canonical and preserving writes.
- `design/raw-html.md`: writing HTML blocks.
- `design/writer-budget.md`, `design/linear-time.md` and `design/performance.md`: how fast writing and rendering are.
- `context/normalize-serialize.md`: the round trip (3.3), output (5) and costs (7).
- `context/markdown-architecture.md`: the writer's techniques.
- `context/roundtrip-fuzz.md`: the round-trip fuzz, and the writer gate, `cargo bake test:writer-gate --base REV`, which shows what a change does to the writer's output, input by input, for its pull request.
