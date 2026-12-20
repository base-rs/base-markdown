# The Tree

An orientation to `Document`, its edits and `normalize`: how they work today, what is planned, and where the requirements and contracts that govern them are. The requirements are in `design/`, the contracts in `context/normalize-serialize.md` and `context/document.md`; this overview states none of its own.

## How it works today

A `Document<S>` (`src/document.rs`) owns its source buffer and an arena of nodes addressed by `NodeId`. Each node holds an `EventKind`, the same semantic values that `EventParser` yields (`src/stream.rs`), whose text is a range of the source or an owned value, and links to its parent, first child, next sibling and previous sibling. The formatting that Markdown output needs is `NodeSyntax` (`src/node_syntax.rs`), inferred lazily from the source extent of an unedited node, with explicit overrides in a sparse map. A detached node stays in the arena with its ID, the root of a tree of its own (contract 1.1).

`Document::parse` builds the tree from the parser's events, and `AstBuilder` from any producer's, checking each event against the content model, `Reach` and the forms of values (contract 1.2 and 1.4). Deserialization builds through the same checks.

Edits, such as `append_child`, `attach`, `detach`, `set_kind`, `set_text`, `parse_children`, `insert_from` and `replace_heading_section`, check what is local: a node's place and its own value. Each changes nothing when it fails (contract 6.1 and 6.2), and each takes time in what it touches (`design/linear-time.md`). `context/document.md` describes each edit and its invariants.

References are names: a document stores a reference by its label, and the first definition of a label in document order binds it (contract 2.1 and 2.2). Copies of a definition are valid and inert (contract 2.3). Today each tree keeps a private index of its definitions, `Trees` in `src/bindings.rs`, which every edit keeps current and which `Document::definition`, `Document::footnote_definition` and `Document::destination` read; edits refuse to add a copy or to move a definition past one so that the index stays cheap (contract 2.4). `Document::bindings` builds a `Bindings` table of the attached document in one pass, which borrows the document. Other private state is kept beside the arena: `settled` (contract 4), `reaches`, and `chained` and `pinned` for item spread.

`Document::normalize` gives a tree its canonical shape, deterministically and idempotently (contract 3.1 and 3.2): it keeps copies of definitions, makes unbound references text (contract 2.5), and applies the rules that make edited shapes writable (contract 3.4). The canonical write is `normalize` followed by `to_markdown` (`context/writer.md`).

## What is planned

- **Names as Markdown has them** (`design/names.md`): duplicate definitions can be added and moved freely, inserting a fragment resolves its names as its pasted text would, and tidying duplicates is an edit of its own.
- **A resolution context** (`design/resolution.md`): `document.resolve()` builds a `Resolution` in one walk, which rendering, writing, `normalize` and the binding queries borrow. It replaces the index and every query that does not go through it. Read-only calls that need bindings take one, and parsing into a node reads its text with `resolution.parse_children(parent, text)`, which replaces `Document::parse_children`, and copies the fragment with `insert_from`.
- **No derived state** (`design/derived-state.md`): the document holds only data. The index and `Trees`, `settled`, `reaches`, `chained`, `pinned` and the derived entries of the syntax map go; an item's spread is recorded when parsed and left alone by edits; the previous-sibling links stay as structure. `reaches` goes, as the rules that look at ancestors, `Reach`, become spellability: edits check only the parent, the writer refuses a tree that breaks one, and the renderer gives a defined output (`design/layers.md`).
- **A semantic editing API** (`design/layers.md`): edits in Markdown's terms, each giving a tree that has a spelling.

## Governing documents

- `design/layers.md`: the tree and `normalize` as layers, and what each does not do.
- `design/derived-state.md`, `design/names.md` and `design/resolution.md`: what the tree stores, how names bind and how binding is answered.
- `design/linear-time.md`: the cost of each edit and query.
- `context/normalize-serialize.md`: the model (1), names and bindings (2), `normalize` (3), settled (4), edits (6) and costs (7).
- `context/document.md`: the editing API, copying between documents and serialization.
