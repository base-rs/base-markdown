# Layers

## Requirement

The library is four layers, each with one job, and no layer does the job of another.

- **The tree.** The low-level API: a tree rich enough to express everything Markdown can, and some trees that no Markdown spells. Edits reject what is invalid locally, a node's place and its own value, including whether that value has any spelling there, by the content model, `Reach` and the forms of values (contract 1.2 and 6.2 in `context/normalize-serialize.md`), as HTML in a table cell, a break in a heading of level 3 to 6, a label the parser cannot read or an HTML block that no column fits. They do not check spellability that depends on siblings or descendants. Writing a tree that is not normalized is best effort, and an edited tree, once normalized, reads back as the same tree or is refused for a shape that contract 3.3 lists (`design/markdown-round-trip.md`).
- **`normalize`.** Canonicalization: it gives a tree the canonical shape, deterministically and idempotently (contract 3.1 and 3.2), so that a document from an outside source, normalized and written, can be committed and never changes again. Its rules that make edited shapes writable belong here. It keeps duplicate definitions: a copy binds and renders nothing (contract 2.3), and the parsed source always spells it.
- **Two writes.**
  - *Canonical write:* `normalize`, then `to_markdown`, as `normalize_markdown` does. Its output is a byte-exact fixed point: read back, normalized and written again, it gives the same bytes. It refuses the shapes that contract 3.3 lists and the class of attention next to code with a language, and #480, #484, #490 and #496 are open bugs against it.
  - *Preserving write:* an unedited parsed document is written back as its exact source. After edits, untouched blocks are copied from the source and only edited blocks are re-spelled. Where a fresh block's fit with the copied blocks beside it is in doubt, the re-spelled region widens to the enclosing block, and at most to the whole document. This needs edit tracking: private state of the document, which is not serialized and is not a value derived from the source. A deserialized document has no source to copy, so it gets the canonical write.
- **A semantic editing API.** Operations in Markdown's terms, such as emphasizing characters x to y of a paragraph, making a link, inserting text or setting a heading level. Each produces a tree that has a spelling, or refuses with a reason, so that its edits never reach the writer's refusals. Spellability that depends on context is decided there, locally and knowing what the caller means, not by the writer guarding every tree that could exist.

## Rationale

"Correctness doesn't come from handling edge cases, but simplifying until there are none." Guarding every tree in the writer and in `normalize` grew both, as `design/markdown-round-trip.md` records, made them slower, and produced most of the bugs found in 0.4.x, and each guard covered shapes that only an edit gives. With the layers apart, each is small: the tree checks what is local and cheap; `normalize` gives one canonical shape, which the canonical write spells; the preserving write spells only what changed, so an unedited document cannot be misread; and spellability that depends on context is decided where the edit is made, knowing its intent, rather than recovered by the writer from a tree. The aim is to "find the small simple program in the complexity of the code we have now".

## Scope

The tree, `Document` and its edits; `normalize`; `to_markdown`, `to_markdown_with_options`, `to_markdown_node` and `normalize_markdown`; and the planned preserving write and semantic API. `design/markdown-round-trip.md` states what each write guarantees, and `context/normalize-serialize.md` states the contract that the tree, `normalize` and the writer keep.

Implemented: the tree and its local checks, `normalize`, and the canonical write. Against the layers above:

- `normalize` removes copies, but for *carriers*, which it keeps where the writer would otherwise have no spelling (contract 3.1, rule 1; #480, #484). Being removed, as layer 2 keeps every copy.
- Edits and `set_parse_options` refuse a definition whose label would read as a footnote definition's where no definition comes before it (contract 6.2, #281), a check that depends on siblings. Being removed.
- `normalize`'s rules that make edited shapes writable (contract 3.4, *Edited trees*: rules 4, 7, 8 and the others it names) stay, as the rule for edited trees needs them; they belong to layer 2.
- Edits refuse to add a copy (contract 2.4). This stays, as a cheap rule of binding.

Planned: the preserving write, with its edit tracking, and the semantic editing API.
