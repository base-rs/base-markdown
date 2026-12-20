# Resolution

## Requirement

Which definition binds each name is a resolution: a context built from the tree and borrowed while the tree is walked, never state in the tree.

- **The tree records only what the source says**: its definitions, its references and their labels, in document order. It holds no binding index (`design/derived-state.md`).
- **Resolution is a context**. Which definition binds each label under the order rule of `design/names.md`, and so which binds a reference and whether a definition is shadowed, is answered by a context, such as `document.resolve()`, built when needed by one linear walk, that holds that table. Whatever walks the tree borrows it: HTML rendering, writing, `normalize`, and binding queries such as `destination`.
  - **Freshness.** The context borrows the document, so the borrow checker forbids editing while it lives, and a stale resolution cannot be used.
  - **Reuse.** A caller builds one and reuses it; a fresh context for each query costs linear time each.
- **Every tree.** A `Resolution` covers every tree in the document, detached ones included, with one table for each tree, as a detached tree's references are bound by its own definitions (contract 2.4).
- **Every binding query goes through a `Resolution`**. A query that answers a binding without one is removed.
- **Read-only calls take a `&Resolution`**. A read-only call that needs bindings, such as `text_content`, the heading queries, `subtree_events`, `render_node` and `to_markdown_node`, takes a `&Resolution`, and takes time linear in what it touches, given one.
- **Reading text takes a `Resolution`**. Wherever text is read or rendered against a document, a `Resolution` is required. Parsing into a node takes two steps. `resolution.parse_children(parent, text)` reads the text as the parent takes it, by the parent's kind alone, as edits check the parent alone (`design/layers.md`): a parent that holds phrasing takes one paragraph's content, and a cell's fragment is read as `| fragment |`. It reads against the target's definitions, from the `Resolution`, into a detached fragment, a document of its own, as the `Resolution` borrows the target. `insert_from` then copies the fragment in. For names that is pasting, as of when the text is read, and the tree keeps how each part was read (`design/names.md`).
- **Fast queries, linear building.** Building a `Resolution` takes time linear in the document, and a query on it takes time linear in what it reads, with a lookup taking at most time logarithmic in the number of labels (`design/linear-time.md`).

## Rationale

As the maintainers put it in December 2026, "the AST should faithfully represent the input document and we should avoid being too clever"; and "resolving references should be cached, possibly as state held as part of a context when walking the AST, e.g. to HTML."

An index kept in the tree has to be kept in step by every edit, and the rules that kept it cheap became refusals of valid documents: edits refuse to add a copy and to move a definition past one (contract 2.4, #357). A context that borrows the document cannot go stale, so nothing keeps it in step. The maintainers decided in December 2026 that queries that do not go through a `Resolution` are removed, so that no query needs state in the tree. `Bindings`, which the `Resolution` replaced, worked this way already: it borrowed the document and was built in one pass.

Edits that parse cannot borrow a `Resolution` while they change the document, yet parsing needs bindings: whether `a` is defined decides whether `[a]` is a link or text, and so how emphasis around it reads. The maintainers decided in December 2026 that the caller passes the target's definitions in, as a method of the context, `resolution.parse_children(parent, text)`, whose fragment `insert_from` copies. The alternatives were to parse every bracket shape as a reference left unresolved, which is not a faithful parse, as emphasis around it can differ, and to let the edit take time linear in the document, as a stated exception to `design/linear-time.md`.

## Scope

The binding of link references and footnote calls: `Document::resolve` and `Resolution` (`src/resolution.rs`), `Resolution::parse_children`, and the lookups of the HTML renderer, the writer and `normalize`. `document.resolve()` numbers each node's tree and builds a table of each tree's definitions (`bindings::Table`) in one pass over the arena. It replaced the per-tree definition index and its upkeep in every edit, the record of whether every name is bound (`settled`), `Document::bindings` and `Bindings`, and `Document::definition`, `footnote_definition`, `destination`, `text_content`, `headings`, `subtree_events`, `render_node` and `parse_children`, which are now methods of a `Resolution`, as is the writer's `to_markdown_node(&resolution, id, options)`: a breaking change. A `Resolution` also gives the document it borrows, `Resolution::document`, and renders and writes the whole document with its bindings, `Resolution::render_html` and `Resolution::to_markdown`, as `Document::render_html` and `to_markdown` do. The whole-document operations, `Document::events`, `Document::render_html`, `to_markdown`, `normalize` and `is_normalized`, build the table of the attached tree, or of each tree, themselves, and keep their signatures. With the index went the name rules it needed, which `design/names.md` lists.

One operation binds a subtree against its own definitions as well as those of the tree that holds it: `to_markdown_node` of a subtree whose root has a parent also builds a table of the written subtree (`WrittenBindings::written` in `src/markdown/state.rs`), and writes as a resource a reference whose binding in its tree is not the first definition of its label in the subtree, as written alone it would bind within the written text, and read back to another destination. Every tree binds by the order rule of contract 2.2, a tree whose root is a footnote definition too: a footnote definition nested in it of its identifier ends first, so it binds, and the root is a copy.

Definition lookup while parsing is in one place, the `Around` that `definitions::Outside` asks in `document.rs`. A parse option to read bracket shapes without definitions, independent of them, is planned after this.

## Validation

- Each query on a `Resolution` is checked against a recomputation from the tree, the first definition of each label in document order, after random edits, in `random_edits` in `src/document/edit_tests.rs`; `tests/resolution.rs` checks each query on the attached document and on a detached tree.
- The fragment that `resolution.parse_children(parent, text)` gives is the tree that the parser gives for the text read as the parent takes it, with the target's definitions, which `tests/parse_children.rs` checks, and a fragment copied at the end binds as the joined text (`a_fragment_copied_at_the_end_binds_as_the_joined_text`).
- A `compile_fail` doctest of `Document::resolve` shows that a document cannot be edited while a `Resolution` borrows it.
- `tests/linear_time.rs` times building a `Resolution` against the size of the document, in `whole_document_operations_are_linear`, and many queries on one, in `per_node_queries_and_edits_on_a_wide_document_are_linear`, `per_call_lookups_sections_and_syntax_are_linear` and `editing_deep_in_phrasing_is_linear`.
