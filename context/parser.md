# The Parser

An orientation to the parser: how Markdown becomes events and trees, and where the requirements and contracts that govern it are. The requirements are in `design/`; `context/markdown-architecture.md` and `context/pull-parser.md` describe the implementation in detail. This overview states no requirement of its own.

## How it works today

Parsing is two passes over the source, without a token stream. The block pass (`src/block_parser/`) records the document's containers, the source fragments of each leaf block and its definitions, in a compact block arena. The inline scanner (`src/inline_parser.rs` and `src/inline_parser/`) reads a block's inline content only when its events are asked for, scanning the source in place, or a logical view of it where container prefixes interrupt a construct. Definitions are prepared once, after the block pass, and indexed, the first of each label binding (`context/markdown-architecture.md`).

`EventParser` (`src/event_parser.rs`) yields the semantic events of `src/stream.rs`: tags, text and values that borrow the source where they can, with every line ending stored as LF and NUL as U+FFFD. A reference arrives resolved to its definition, as `Target::Resolved`. Three consumers share the stream:

- `to_html` and `to_html_with_options` render the events through `EventHtmlRenderer`, without building a tree (`context/writer.md`).
- `Document::parse` builds the tree from them (`context/tree.md`).
- `IncrementalParser` (`src/incremental_parser.rs`) takes text in pieces and emits the events of each document-level block once appending can no longer change them (`design/incremental-parsing.md`).

`ParseOptions` selects extensions only: core CommonMark is read in every configuration (`design/commonmark-core.md`), and each extension is one field (`context/extensions.md`). Where the parser differs from cmark-gfm, which GitHub uses, each difference is deliberate and has a kind (`design/github-compatibility.md`): a link holds no footnote call (`design/footnote-calls-in-links.md`), and HTML blocks continue over blank lines under `html_block_blank_lines` (`design/raw-html.md`).

Markdown has no syntax errors, so parsing returns no error. Its time is linear in the source for every shape, but for the labels it files and looks up, each taking at most the time of a lookup, logarithmic in their number, with fixed limits, such as the 1,000 bytes of a label, that bound the work (`design/linear-time.md`).

## What is planned

No change to the parser's design is planned. `design/github-compatibility.md` keeps an open question: whether each difference that predates its policy, such as a `www.` literal linking to `https://`, fits one of its kinds or needs one of its own. And `design/performance.md` states how its speed is to be kept.

## Governing documents

- `design/commonmark-core.md`, `design/github-compatibility.md`, `design/footnote-calls-in-links.md`, `design/raw-html.md` and `design/incremental-parsing.md`: what Markdown reads as.
- `design/linear-time.md` and `design/performance.md`: how fast it is read.
- `context/pull-parser.md`: the event contract, preparation, incremental input and allocation.
- `context/markdown-architecture.md`: the main paths and the parser's techniques.
- `context/normalize-serialize.md`: the values the events carry (1.4).
