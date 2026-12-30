# The Tree

An orientation to `Document`, its edits and `normalize`: how they work today, what is planned, and where the requirements and contracts that govern them are. The requirements are in `design/`, the contracts in `context/normalize-serialize.md` and `context/document.md`; this overview states none of its own.

## How it works today

A `Document<S>` (`src/document.rs`) owns its source buffer and an arena of nodes, read through `NodeRef`s from `Document::root`, and, in an editing session, addressed by `NodeId`. Each node holds an `EventKind`, the same semantic values that `EventParser` yields (`src/stream.rs`), whose text is a range of the source or an owned value, and links to its parent, first child, next sibling and previous sibling. The formatting that Markdown output needs is `NodeSyntax` (`src/node_syntax.rs`), inferred lazily from the source extent of an unedited node, with explicit spellings in a table beside the arena, which a lookup reads in constant time (`context/document.md`). In an editing session, a detached node stays in the arena with its ID, the root of a tree of its own, until the commit leaves it behind, so a document outside a session is exactly its tree (contract 1.1).

`Document::parse` builds the tree from the parser's events, and `DocumentBuilder` from any producer's, checking each event against the content model and the forms of values (contract 1.2 and 1.4). `DocumentBuilder::finish` gives its tree in an editing session, whose view reads it as the events gave it and whose commit normalizes it.

Edits, such as `append_child`, `attach`, `detach`, `set_kind`, `set_text`, `insert_from` and `replace_heading_section`, check what is local: a node's place and its own value. Each changes nothing when it fails (contract 6.1 and 6.2), and each takes time in what it touches (`design/linear-time.md`). `context/document.md` describes each edit and its invariants.

References are names: a document stores a reference by its label, and the first definition of a label in document order binds it (contract 2.1 and 2.2). Copies of a definition are valid and inert (contract 2.3). The document stores no binding and no index: `Document::resolve` builds a `Resolution` in one walk of each tree, which borrows the document, so it is never stale, and binds every tree's names (contract 4). The queries that need bindings are its methods, such as `definition`, `destination`, `text_content`, `render_node` and `parse_children`; the whole-document operations build what they need themselves. As no edit keeps bindings, every edit accepts copies, which bind by document order (contract 2.4). The document holds only data: the source, the arena, the syntax overrides and the options. The rules that look at ancestors, such as no footnote call in a link, are spellability, which the writer checks, so no edit looks above the parent and the document keeps no record of what is above each node (`design/layers.md`).

`Editor::normalize` gives a tree its canonical shape, deterministically and idempotently (contract 3.1 and 3.2): it keeps copies of definitions, makes unbound references text, but for those that read back unbound under `ParseOptions::unbound_references` (contract 2.5), and applies the rules that make edited shapes writable (contract 3.4), repairing those that have no spelling where they are, as a footnote call in a link or a break in a table cell, and reporting each by kind (`design/spelling.md`, *No spelling*). The canonical write is `normalize` followed by `to_markdown` (`context/writer.md`).

## What is planned

- **Tidying copies**: an edit of its own that removes the copies of a definition, as the user asks, which `normalize` never does (`design/names.md`).
- **A semantic editing API** (`design/layers.md`, `design/semantic-api.md`): edits in Markdown's terms, each giving a tree that has a spelling under the writer options of an editing session, `Document::edit`, which holds the document and keeps its bindings valid, starting with emphasis on a range of a block's visible text.

## Governing documents

- `design/layers.md`: the tree and `normalize` as layers, and what each does not do.
- `design/derived-state.md`, `design/names.md` and `design/resolution.md`: what the tree stores, how names bind and how binding is answered.
- `design/linear-time.md`: the cost of each edit and query.
- `design/semantic-api.md`: the semantic editing API, its editing session, its coordinates and its first operation.
- `context/normalize-serialize.md`: the model (1), names and bindings (2), `normalize` (3), the resolution (4), edits (6) and costs (7).
- `context/document.md`: the editing API, copying between documents, and saving and loading.
