# Names

## Requirement

Where Markdown itself is ambiguous or depends on context, the tree models it as Markdown does, and the API answers the question. The library does not guess, and it does not forbid a valid document.

- **Duplicates are valid.** A tree may hold several definitions of a label, or footnote definitions of an identifier. The first in document order binds, and of footnote definitions the first to end; the later ones are inert, binding and rendering nothing.
- **Edits follow the rule** (not yet: see *Scope*). An edit may add or move a definition anywhere, and binding follows the order rule wherever it lands.
- **Inserting is pasting, for names.** A fragment inserted with `insert_from` or `parse_children` behaves for names as its text would pasted there: its references resolve against the combined document, as `parse_children` already resolves them, and its definitions join it, under the same rule.
- **Not for structure.** Inserting does not re-parse the blocks around the fragment: the tree keeps what it was built as, and `normalize` and the writer keep it readable.
- **Tidying is an edit** (planned). Removing shadowed definitions, for anyone who wants it, is an explicit edit of its own, not part of `normalize`.

Which definition binds is answered by a resolution, a context that `design/resolution.md` describes.

## Rationale

A rule that refuses a valid Markdown document makes the API weaker than Markdown and leaves callers to work around it, and a guess about what an ambiguous document means is wrong for someone. Markdown already answers which definition binds; the tree only has to keep the order it reads, and a context says what follows from it. Each refusal of a duplicate was code to keep in step with edits, and a source of bugs where moves and copies met (#357).

## Scope

Definitions, footnote definitions, references and footnote calls, in the tree, its edits, `insert_from`, `parse_children` and `replace_heading_section`. Differences still to remove, which the planned change of `design/resolution.md`, to replace the index with a resolution context, removes:

- Edits refuse to add a copy, and to move a definition whose label has a copy in its tree (contract 2.4, #357).
- `insert_from` and `replace_heading_section` resolve a copied reference in its source document, not the combined one: a bound reference becomes a resource to where it leads there, and an unbound one its text (contract 6.3).
- `insert_from` and `replace_heading_section` copy no link reference definitions, and relabel or reject footnote definitions (contract 6.3).

Other ambiguities to decide under the same principle: footnote definitions nested in each other, and link labels that start with `^` under `ParseOptions::footnote`. Whether a list is tight or loose, and an item's spread, are decided: the parser records them and edits leave them alone (`design/derived-state.md`).

## Validation

Run the contract clauses 2.3, 2.4 and 6.3 in `tests/contract.rs`, such as `clause_2_3_copies_are_accepted_and_render_nothing` and `clause_6_3_insert_from_copies_render_as_their_originals`. Removing a difference turns the test of its refusal into a test that the edit is accepted and binds by the order rule. A fragment inserted with `insert_from` or `parse_children` binds as its text pasted there would, which a test checks against parsing the combined text.
