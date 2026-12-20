# Layers

## Requirement

The library is four layers, each with one job, and no layer does the job of another.

- **The tree.** The low-level API: a tree rich enough to express everything Markdown can, and some trees that no Markdown spells. Edits reject what is invalid locally, a node's place and its own value, including whether that value has any spelling there, by the content model, `Reach` and the forms of values (contract 1.2 and 6.2 in `context/normalize-serialize.md`), as HTML in a table cell, a break in a heading of level 3 to 6, a label the parser cannot read or an HTML block that no column fits. They do not check spellability that depends on siblings or descendants. Writing a tree that is not normalized is best effort, and an edited tree, once normalized, reads back as the same tree or is refused for a shape that contract 3.3 lists (`design/round-trip.md`).
- **`normalize`.** Canonicalization: it gives a tree the canonical shape, deterministically and idempotently (contract 3.1 and 3.2), so that a document from an outside source, normalized and written, can be committed and never changes again. Its rules that make edited shapes writable belong here. It keeps duplicate definitions: a copy binds and renders nothing (contract 2.3), and the parsed source always spells it.
- **Two writes.**
  - *Canonical write:* `normalize`, then `to_markdown`, as `normalize_markdown` does. Its output is a byte-exact fixed point: read back, normalized and written again, it gives the same bytes. It refuses the shapes that contract 3.3 lists and the class of attention next to code with a language, and #490 and #496 are open bugs against it.
  - *Preserving write* (planned): an unedited parsed document is written back as its exact source, and after edits only the edited blocks are spelled again, as `design/preserving-write.md` describes.
- **A semantic editing API.** Operations in Markdown's terms, such as emphasizing characters x to y of a paragraph, making a link, inserting text or setting a heading level. Each produces a tree that has a spelling, or refuses with a reason, so that its edits never reach the writer's refusals. Spellability that depends on context is decided there, locally and knowing what the caller means, not by the writer guarding every tree that could exist.

## Rationale

"Correctness doesn't come from handling edge cases, but simplifying until there are none." Guarding every tree in the writer and in `normalize` grew both, as `design/round-trip.md` records, made them slower, and produced most of the bugs found in 0.4.x, and each guard covered shapes that only an edit gives. With the layers apart, each is small: the tree checks what is local and cheap; `normalize` gives one canonical shape, which the canonical write spells; the preserving write spells only what changed, so an unedited document cannot be misread; and spellability that depends on context is decided where the edit is made, knowing its intent, rather than recovered by the writer from a tree. The aim is to "find the small simple program in the complexity of the code we have now".

## Scope

The tree, `Document` and its edits; `normalize`; `to_markdown`, `to_markdown_with_options`, `to_markdown_node` and `normalize_markdown`; and the planned preserving write and semantic API. `design/round-trip.md` states what each write guarantees, `design/html-rendering.md` that HTML renders every tree safely, and `context/normalize-serialize.md` states the contract that the tree, `normalize` and the writer keep.

Implemented: the tree and its local checks, `normalize`, and the canonical write. Against the layers above:

- `normalize`'s rules that make edited shapes writable (contract 3.4, *Edited trees*: rules 4, 7, 8 and the others it names) stay, as the rule for edited trees needs them; they belong to layer 2.
- Edits refuse to add a copy or to move a definition past its copy (contract 2.4), and `insert_from` and `replace_heading_section` drop link reference definitions and relabel or reject footnote definitions (contract 6.3). Being removed: duplicates are valid (`design/names.md`), and a resolution answers which binds (`design/resolution.md`).
- The document keeps derived state, which is being removed (`design/derived-state.md`).

Planned: the preserving write, with its recognition of untouched blocks, and the semantic editing API.

`context/tree.md`, `context/parser.md` and `context/writer.md` describe how the tree, the parser and the writers work, and `design/performance.md` how fast each is to be.

## Validation

Review a change for the layer it belongs to: a guard in the writer or in `normalize` for a shape that only an edit gives, or a check in an edit that depends on siblings or descendants, belongs to another layer. Run `tests/contract.rs`, whose clauses state what each layer keeps, and the round trips of `design/round-trip.md`.
