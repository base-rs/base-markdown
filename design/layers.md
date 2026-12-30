# Layers

## Requirement

The library is four layers, each with one job, and no layer does the job of another.

- **The tree.** The low-level API: a tree rich enough to express everything Markdown can, and some trees that no Markdown spells. Edits reject what is invalid locally, a node's place under its parent and its own value, including whether that value has any spelling there, by the content model and the forms of values (contract 1.2 and 6.2 in `context/normalize-serialize.md`), as a label the parser cannot read or an HTML block that no column fits. They do not check spellability that depends on ancestors, siblings or descendants, which the commit repairs (`design/spelling.md`, *No spelling*). Writing a tree that is not normalized is best effort, and an edited tree, once committed, reads back as the same tree or is refused for a shape that contract 3.3 lists (`design/round-trip.md`).
  - **The ancestor rules are spellability.** The rules that look at ancestors, `Reach`, are rules of spellability, not of structure: no footnote call in a link, no soft or hard break in a table cell or in a heading of level 3 to 6, and no inline HTML in a table cell that holds a line ending, nor inline HTML or code there that holds a `|` after an odd number of backslashes.
    - Edits and `DocumentBuilder` check only what the parent allows.
    - The commit repairs a tree that breaks one, as a footnote call in a link that renders as a link becoming its text and a break in a table cell becoming text, and reports it (contract 3.1), decided by the maintainer on 2026-12-30.
    - The renderer gives each a defined output: a footnote call in a link that renders as a link renders as its text, as the parser leaves one, and the output for each other rule is defined with that rule in the implementation.
    - The semantic API checks them when it edits, below.
- **`normalize`.** Canonicalization: it gives a tree the canonical shape, deterministically and idempotently (contract 3.1 and 3.2), so that a document from an outside source, normalized and written, can be committed and never changes again. Its rules that make edited shapes writable belong here. It keeps duplicate definitions: a copy binds and renders nothing (contract 2.3), and the parsed source always spells it.
- **Two writes.**
  - *Canonical write:* `normalize`, then `to_markdown`, as `normalize_markdown` does. It copies the spelling that a node records where that spelling reads back: a link's form, frontmatter's info and whether its fence is `+++`, and an ordered item's number, which always does (#634); it spells the rest canonically. Its output is a byte-exact fixed point: read back, normalized and written again, it gives the same bytes. It refuses the shapes that contract 3.3 lists and the class of attention next to code with a language.
  - *Preserving write* (planned): an unedited parsed document is written back as its exact source, and after edits only the edited blocks are spelled again, as `design/preserving-write.md` describes.
- **A semantic editing API.** Operations in Markdown's terms, such as emphasizing characters x to y of a paragraph, making a link, inserting text or setting a heading level. Each produces a tree that has a spelling once committed, or refuses with a reason, so that its edits never reach the writer's refusals: a shape that the commit repairs, as a first line that would read as another block, it accepts, decided by the maintainer on 2026-12-30 for a first line that would read as another block, and so for the other repaired shapes, by the same rule (`design/spelling.md`, *No spelling*). Spellability that depends on context is decided there, locally and knowing what the caller means, not by the writer guarding every tree that could exist. `design/semantic-api.md` states it, and its first operation, emphasis on a range.

## Rationale

"Correctness doesn't come from handling edge cases, but simplifying until there are none." Guarding every tree in the writer and in `normalize` grew both, as `design/round-trip.md` records, made them slower, and produced most of the bugs found in 0.4.x, and each guard covered shapes that only an edit gives. With the layers apart, each is small: the tree checks what is local and cheap; `normalize` gives one canonical shape, which the canonical write spells; the preserving write spells only what changed, so an unedited document cannot be misread; and spellability that depends on context is decided where the edit is made, knowing its intent, rather than recovered by the writer from a tree. The aim is to "find the small simple program in the complexity of the code we have now".

A rule that looks at ancestors needs a climb or a cache to be checked at each edit; as a rule of spellability it is checked where the tree is written, rendered, committed, which repairs what breaks one (`design/spelling.md`, *No spelling*), or edited through the semantic API, which know the ancestors as they walk, so it needs neither. The maintainers decided so in December 2026. The alternatives were a cap on phrasing nesting at the 128 levels the writer writes, so that the climb is bounded, which depends on whether the parser can give deeper phrasing, and a cache in a cursor or in the context of an editing session.

## Scope

The tree, `Document` and its edits; `normalize`; `to_markdown`, `to_markdown_with_options`, `to_markdown_node` and `normalize_markdown`; and the planned preserving write and semantic API. `design/round-trip.md` states what each write guarantees, `design/html-rendering.md` that HTML renders every tree safely, and `context/normalize-serialize.md` states the contract that the tree, `normalize` and the writer keep.

Implemented: the tree and its local checks, `normalize`, and the canonical write. Against the layers above:

- `normalize`'s rules that make edited shapes writable (contract 3.4, *Edited trees*: rules 4, 7, 8 and the others it names) stay, as the rule for edited trees needs them; they belong to layer 2.
- Edits refuse to add a copy or to move a definition past its copy (contract 2.4), and `insert_from` and `replace_heading_section` drop link reference definitions and relabel or reject footnote definitions (contract 6.3). Being removed: duplicates are valid (`design/names.md`), and a resolution answers which binds (`design/resolution.md`).
- The document keeps derived state, which is being removed (`design/derived-state.md`).

Planned: the preserving write, with its recognition of untouched blocks, and the semantic editing API (`design/semantic-api.md`). The writer is canonical for now, but for the spelling that a node records, which it copies where it reads back: a link's form, frontmatter's info and whether its fence is `+++`, and an ordered item's number.

`context/tree.md`, `context/parser.md` and `context/writer.md` describe how the tree, the parser and the writers work, and `design/performance.md` how fast each is to be.

## Validation

Review a change for the layer it belongs to: a guard in the writer or in `normalize` for a shape that only an edit gives, or a check in an edit that depends on siblings or descendants, belongs to another layer. Run `tests/contract.rs`, whose clauses state what each layer keeps, with those of its tests that need a document that normalizing would change, in `src/markdown/tests/contract.rs` and `src/tests/contract.rs` (`design/spelling.md`), and the round trips of `design/round-trip.md`.

- The tests of the ancestor rules check that the edit is accepted, that the commit repairs the tree and that the renderer gives the rule's output before it, as `a_footnote_reference_inside_a_link_is_added_and_renders_as_text` in `tests/content_model.rs` and `clause_5_4_trees_that_break_an_ancestor_rule_render` in `tests/contract.rs` do.
