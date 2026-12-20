# Resolution

## Requirement

Which definition binds each name is a resolution: a context built from the tree and borrowed while the tree is walked, never state in the tree.

- **The tree records only what the source says** (not yet: see *Scope*): its definitions, its references and their labels, in document order. It holds no binding index (`design/derived-state.md`).
- **Resolution is a context** (planned: see *Scope*). Which definition binds each label under the order rule of `design/names.md`, and so which binds a reference and whether a definition is shadowed, is answered by a context, such as `document.resolve()`, built when needed by one linear walk, that holds that table. Whatever walks the tree borrows it: HTML rendering, writing, `normalize`, and binding queries such as `destination`.
  - **Freshness.** The context borrows the document, so the borrow checker forbids editing while it lives, and a stale resolution cannot be used.
  - **Reuse.** A caller builds one and reuses it; a fresh context for each query costs linear time each.
- **Every tree.** A `Resolution` covers every tree in the document, detached ones included, with one table for each tree, as a detached tree's references are bound by its own definitions (contract 2.4).
- **Every binding query goes through a `Resolution`** (planned). A query that answers a binding without one is removed.
- **Read-only calls take a `&Resolution`** (planned). A read-only call that needs bindings, such as `text_content`, the heading queries, `subtree_events`, `render_node` and `to_markdown_node`, takes a `&Resolution`, and takes time linear in what it touches, given one.
- **Reading text takes a `Resolution`** (planned). Wherever text is read or rendered against a document, a `Resolution` is required. Parsing into a node takes two steps. `resolution.parse_children(parent, text)` reads the text as the parent takes it, by the parent's kind alone, as edits check the parent alone (`design/layers.md`): a parent that holds phrasing takes one paragraph's content, and a cell's fragment is read as `| fragment |`. It reads against the target's definitions, from the `Resolution`, into a detached fragment, a document of its own, as the `Resolution` borrows the target. `insert_from` then copies the fragment in. For names that is pasting, as of when the text is read, and the tree keeps how each part was read (`design/names.md`).
- **Fast queries, linear building.** Building a `Resolution` takes time linear in the document, and a query on it takes time linear in what it reads, with a lookup taking at most time logarithmic in the number of labels (`design/linear-time.md`).

## Rationale

As the maintainers put it in December 2026, "the AST should faithfully represent the input document and we should avoid being too clever"; and "resolving references should be cached, possibly as state held as part of a context when walking the AST, e.g. to HTML."

An index kept in the tree has to be kept in step by every edit, and the rules that kept it cheap became refusals of valid documents: edits refuse to add a copy and to move a definition past one (contract 2.4, #357). A context that borrows the document cannot go stale, so nothing keeps it in step. The maintainers decided in December 2026 that queries that do not go through a `Resolution` are removed, so that no query needs state in the tree. `Bindings` works this way already: it borrows the document and is built in one pass (`src/bindings.rs`).

Edits that parse cannot borrow a `Resolution` while they change the document, yet parsing needs bindings: whether `a` is defined decides whether `[a]` is a link or text, and so how emphasis around it reads. The maintainers decided in December 2026 that the caller passes the target's definitions in, as a method of the context, `resolution.parse_children(parent, text)`, whose fragment `insert_from` copies. The alternatives were to parse every bracket shape as a reference left unresolved, which is not a faithful parse, as emphasis around it can differ, and to let the edit take time linear in the document, as a stated exception to `design/linear-time.md`.

## Scope

The binding of link references and footnote calls: `Document::bindings` and `Bindings`, `Document::parse_children`, `Document::definition`, `Document::footnote_definition` and `Document::destination`, and the lookups of the HTML renderer, the writer and `normalize`. Differences still to remove, as one planned change, to replace the index with a resolution context:

- The per-tree definition index (contract 2.4), and its upkeep on every edit.
- `Document::definition`, `Document::footnote_definition` and `Document::destination`, which read the index, are removed, and `Document::bindings` and `Bindings`, which already borrow the document and cover the attached document only, become `document.resolve()` and the methods of a `Resolution`, which covers every tree: a breaking change.
- The name rules that the index needs, which `design/names.md` lists: contract 2.4's refusals and its move rule (#357), and contract 6.3's resolution in the source document and its dropped and relabelled definitions.
- The read-only calls that need bindings read the index today, and take no `Resolution`.
- `Document::parse_children` reads the index to bind a fragment's references (`context/document.md`, *Parsing into a node*). It is replaced by `resolution.parse_children(parent, text)`, whose fragment `insert_from` copies, which is a breaking change, as queries that do not go through a `Resolution` are removed.
- Neither `document.resolve()` nor `Resolution::parse_children` exists yet.


## Validation

- Each query on a `Resolution` is checked against a recomputation from the tree, the first definition of each label in document order, after random edits, as `random_edits` in `src/document/edit_tests.rs` checks the index today.
- The fragment that `resolution.parse_children(parent, text)` gives is the tree that the parser gives for the text read as the parent takes it, with the target's definitions.
- A `compile_fail` doctest shows that a document cannot be edited while a `Resolution` borrows it.
- `tests/linear_time.rs` times building a `Resolution` against the size of the document, as `whole_document_operations_are_linear` times `Document::bindings` today, and many queries on one.
