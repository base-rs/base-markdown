# Preserving Write

## Requirement

Planned; for now the writer spells each block canonically, but for the spelling a node records, which it copies where it reads back: a link's form, frontmatter's info and whether its fence is `+++`, and an ordered list's item numbers, the first item's its list's start and each later item's as its source writes it or as an edit gave it, or the start where it has none (#634, `design/layers.md`). An unedited parsed document is written back as its exact source. After edits, untouched blocks are copied from the source and only edited blocks are re-spelled. Where a fresh block's fit with the copied blocks beside it is in doubt, the re-spelled region widens to the enclosing block, and at most to the whole document. Untouched blocks are recognized on demand, with no state: a block is untouched if every value under it is still a range of the source and its structure still matches what its source span parses to, which the write checks for each block in time linear in the block. What "what its source span parses to" means is unsettled until the proof below, as re-parsing a document to detect that it is unedited is rejected (*Rationale*). A deserialized document has no source to copy, so it gets the canonical write.

## Rationale

An unedited document written as its source cannot be misread, and an edit of one block leaves the author's formatting of the others as it was (`design/layers.md`). Recognizing untouched blocks when writing, rather than tracking edits, keeps the document free of state (`design/derived-state.md`). Re-parsing a document to detect that it is unedited was considered and rejected: "parsing a document just to avoid re-writing it is a misfire".

## Scope

The preserving write, beside the canonical write of `design/layers.md`, and the recognition of untouched blocks.

Open: whether recognition on demand catches every edit. Three changes leave a block's values as they were:

- **A block moved elsewhere** keeps its values and its structure, so its source span would be copied where it now stands, among other containers and neighbours.
- **Names that change elsewhere.** A definition added or removed elsewhere turns a source `[a]` into a link or into text, without a value under it changing.
- **`set_syntax` overrides** change an untouched block's form, such as its markers, without touching its values.

The recognition test above parses each block's span, which that rejection may cover too; that is decided with the proof. It must be proven before the preserving write is built. If it cannot be, the fallback is an editing-session context, never state in the `Document` (`design/derived-state.md`).

## Validation

Before it is built, a proof that recognition catches every edit, including the three changes above. Once built, an unedited parsed document is written back as its source byte for byte over the fuzz corpora, and each untouched block of an edited document is copied as its source.
