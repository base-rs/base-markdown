# Markdown Round Trip

## Requirement

Writing a document as Markdown keeps its meaning, as contract 3.3 in `context/normalize-serialize.md` defines and compares it: the document written, read back under the same parse options and normalized, is the document.

- **No silent misread.** No tree, parsed, edited or built, is ever written as Markdown that reads back as a different tree, under any `MarkdownOptions`. Where the writer has no spelling it is sure of, it returns an error instead. The only differences allowed are those that contract 3.3 gives an option, such as `LineWrapping::Unwrap`, which writes soft breaks as spaces. Every known violation is a bug to fix, not a permitted exception: the gaps that contract 8 lists against 3.3, and the round-trip breaks that contract 3.3 names. Some reached real files: #211 wrote `[PR \#51] x\n\n[PR \#51]: /u` as `[PR #51][PR \#51] x`, a full reference where the source has a shortcut.
- **Parsed documents are written.** Every document parsed with `ParseOptions::default()` and normalized is written by `to_markdown` with the default `MarkdownOptions`, apart from one class of shapes, which contract 3.3 describes: attention next to inline code with a language, which the default options read (`ParseOptions::inline_code_info`), whose runs that language forces onto one marker. A run directly before a language cannot be `_`, which would join it, so it is `*`, and the document has no spelling where `*` cannot close or open there, or would join the `*` run of attention beside it. Examples:
  - a closing run after punctuation, or after a literal autolink, right before code with a language, as ``*__.__*k:`c`**`` and ``**_._**k:`c`****``;
  - attention side by side between languages, as ``_*k:`c`*_**c**k:`c` ``, ``*k:`c`b***k:`c`**``, ``*k:`c`***(c**k:`c` `` and ``__&#x20;k:`c`__*c*k:`c` ``;
  - emphasis that normalizing joins from two nodes, which puts a letter before a `www.` literal before a language, as ``_x_*www.a.b*k:`c` ``;
  - a `www.` literal after a pending `[` before a language, as ``x[**www.a@b.c**k:`c` ``.

  The source of some of these keeps the runs apart with emphasis in emphasis, which normalizing unwraps (contract 3.1, rule 5). A parsed and normalized document that holds no code with a language and returns `unwritable-node` is a bug.
- **Edited trees may be refused.** A tree that was built or edited rather than parsed, or a parsed document that is not normalized, may have no spelling. `to_markdown` may then return the `unwritable-node` error (contract 5.3) for the first node that has none.
- **Stable output.** Writing the tree read back gives exactly the Markdown that writing the document gave, and never returns an error.

## Rationale

`normalize_markdown` and editors that round-trip a user's document through `Document` must not change its meaning behind the user's back. An error can be reported or handled; output that reads back differently is a silent corruption, so no tree may be misread, and each misread found is a bug. A parsed document always has a spelling, its source, so refusing one is a writer gap, which contract 3.3 describes and bounds to one class. Edits can build trees that no Markdown spells, such as emphasis nested four deep or two HTML blocks in a row, so the writer refuses those. Stable output keeps a second normalization from rewriting a document that the first already wrote.

The maintainers decided in December 2026 that normalizing unwraps emphasis in emphasis and strong in strong, which leaves the writer no nested attention of one kind to spell, and that the writer does not take the text next to attention into its runs to find a spelling. The class above is what those two decisions leave without one: over about 50 million generated inputs, every parsed document left unwritten held code with a language.

## Scope

`to_markdown`, `to_markdown_with_options`, `to_markdown_node` and `normalize_markdown`, with `Document::normalize` before them and the parser after them, for every node type and every `MarkdownOptions`. This includes the attention planner (`src/markdown/attention.rs`) and the debug check of the runs it writes (`State::check_runs`).

## Validation

- Run `tests/roundtrip_fuzz.rs`, as `context/roundtrip-fuzz.md` describes. For the parsed corpora, `html`, `tree`, `normalized` and `unstable` failures and panics violate the first and last requirements, and `error` counts parsed documents left unwritten, each of which must hold code with a language; shrink a sample and check that each is of the class above. For the hand-built tree corpora, `rejected` is permitted and any failure is a violation. `tests/roundtrip_fuzz_baseline.txt` and `tests/roundtrip_fuzz_baseline_full.txt` record the counts at the sizes `cargo test` and `cargo bake test:fuzz` run. For a change to normalizing or the writer, compare a run of `FUZZ_INPUTS=1000000`, or `10000000` for a change to how attention or literals are spelled, with main, and expect no new failures. The `attention` and `language` corpora generate the shapes nearest the list.
- Run the contract tests in `tests/contract.rs` (the `clause_3_3_*` tests), `tests/dialect_round_trip.rs`, which checks the round trip under random parse options, and the round-trip tests of `tests/markdown_serializer_attention.rs`, `tests/markdown_serializer_attention_plan.rs` and `tests/markdown_serializer_dialect.rs`. `unwritable_shapes` in `tests/markdown_serializer_attention_plan.rs` checks examples of the class. Each failing input that is fixed is added as a test that checks the same tree and the same second write.
- For a change that relaxes how the writer spells a node, also disable each rule that keeps it safe and check that a test or the fuzz corpora then fail, rather than the writer misreading in silence.
