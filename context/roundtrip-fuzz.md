# Round-trip Fuzz Harness

`tests/roundtrip_fuzz.rs` checks that normalizing and serializing Markdown keeps its meaning, on generated corpora with fixed seeds. Use it, rather than an ad-hoc harness, to measure a serializer or normalizer change, so that author and reviewer figures come from the same inputs.

## What it checks

Each input is parsed with `ParseOptions::default()`, the syntax `normalize_markdown` reads, or built by hand as a tree. It is normalized, serialized with the default Markdown options, parsed with the same options and normalized again. An input fails as:

- `normalized`: either document is not normalized after `Editor::normalize`.
- `html`: the HTML of the two documents differs. The final line ending is ignored, since a hand-built tree has no source for it.
- `tree`: the HTML is the same, but the canonical trees of `support::fixture::canonical` differ. These count line endings that the HTML comparison ignores, so dropping one is not a fix, and structure the HTML flattens, such as links in image text. Code block values are compared exactly, except that the last node of the document, when it is a block without a final line ending, counts as having one: the parser stores it so for an unclosed fence or indented code that ends the source, which normalizing keeps, and the serializer closes the fence.
- `unstable`: serializing the second document gives different Markdown.
- `error`: serializing a parsed document, or the second document, returns an error. A hand-built tree that the serializer rejects is counted as rejected instead.

A panic fails the test whatever the baseline.

Beside the round trip, `html_of_unnormalized_trees_is_safe` renders the same inputs as HTML with `render_html` without normalizing them (`design/html-rendering.md`). Each is rendered as parsed, under one of the default, GFM and CommonMark options, or as built, then after each of four random edits. The edits put `zq"<zq>` in text, in inline code and code blocks and the info of a fence, in the destinations and titles of links, images and definitions, in an image's alternative text, in footnote labels, and with `ZQ"<ZQ>` as the identifier of a call or definition, and parse fragments that put `"zq="1` in the same places and in a heading, a task item and a table cell. They add inline HTML whose attribute value is a quote, `<zh a='"'>`, or a comment that holds one. A code language holds no quote or `<`, so none is edited. Each rendering takes the next of the 64 sets of the boolean compile options, `allow_dangerous_html`, `tagfilter`, `allow_dangerous_protocol`, `allow_any_img_src`, `heading_ids` and `task_list_item_checkable`, with `zq"<zq>` in the footnote back label, clobber prefix and label where `heading_ids` is set. The other options keep their defaults: `default_line_ending`, which changes only line endings, and `footnote_label_attributes` and `footnote_label_tag_name`, which are written as they are by design. Each is rendered again with every inline HTML and HTML block replaced by a probe, `<zh a='"'>` where the options allow HTML and `<zq a='"'>` where they do not, so that the output holds no markup but the renderer's own and the probe, and fails on a panic, an error, an element or attribute named `zq` in either case, which only a value or a probe written as it is where it must be escaped starts, or a `<` in an attribute value, which the renderer escapes in every value it writes and the probe would leave. It does not judge whether `tagfilter` filters or destinations are sanitized, nor render with `render_node`. It has no baseline: any failure fails it, and names the corpus, the input's place in it and the seed of its edits. An input's edits depend only on its corpus and place, so any run that reaches it, such as one with a `FUZZ_INPUTS` above that place, replays it. `FULL_SWEEPS=1` and `FUZZ_INPUTS` size it as they size the round trip.

## Corpora

| Corpus | Inputs |
| --- | --- |
| `realistic` | Prose-like pieces: words, markers, escapes, references, links, code, block starts, tables and literal autolinks. |
| `soup` | Single characters from `*_~a. \n\`. |
| `edge` | Markers next to `&#x20;`, `&#xA;`, `&#x9;`, encoded letters and escaped markers, sometimes in a heading, table cell, item or quote. |
| `strike` | Tilde runs of every length among letters, digits, attention, escapes, code and links. |
| `attention` | Deep emphasis and strong, wrapped in up to three levels of emphasis, strong, strikethrough or link text, beside and between short texts of letters, punctuation, whitespace, line endings, escaped markers and encoded spaces and line endings, sometimes in a heading, table cell, item or quote: nesting that no runs of its own spell, next to the whitespace that normalizing moves out of attention. It has no failures today, as normalizing unwraps emphasis in emphasis and strong in strong, which its shapes hold; any would be `error`, shapes that have no spelling the writer finds (contract 3.3). Its inputs take longer, so it runs one input for every ten of the other corpora. |
| `language` | Attention markers, `www.`, scheme and email literals, inline code with and without a language, and the characters that decide where a literal or a language starts and ends, such as `(`, `:`, `_`, `\` and `&#x61;`, which the default options read with inline code languages: literals that attention closes before a language, emails before `_` and an encoded letter, and `www.` after a complete tag and `&#xA;`, after which no `www.` literal starts (#531). |
| `frontmatter` | Frontmatter of zero to three body lines, blank or not, after `---` or `+++` with or without a format hint, with LF, CRLF or CR line endings and an optional byte order mark, and a little Markdown after it. The generator knows the body the parser should store, each line with its line ending as LF, and a parsed body that differs fails as `tree`, as a body read wrongly may read back as itself. |
| `html` | Raw HTML pieces, whole and partial, of every kind and with namespaced names, among line endings, blank lines, container starts, escapes and the characters that end or break a tag. |
| `html-blocks` | Lines of HTML blocks of every kind, whole and partial, with their end conditions and text, in block quotes and list items and out of them, after indentation of spaces and tabs that a container takes part of, and with blank lines. |
| `blocky` | Block starts, containers, definitions and their copies, footnote labels, task markers, HTML blocks, tables and blank lines, so copies sit between blocks of each kind, where normalizing keeps them. |
| `tree-asterisk`, `tree-underscore` | The same hand-built paragraphs, headings and table cells of nested emphasis, strong, strikethrough, links, code and breaks, serialized with `*` and with `_` as the emphasis and strong marker. Hard breaks also fall at the end of a block or attention and in table cells, where Markdown cannot write them, so normalizing moves them out of attention, removes them at the end of a paragraph or heading, and turns them into text of a line ending in a table cell. Line endings fall anywhere in phrasing, as text `\n`, next to whitespace text and breaks. |

Each corpus has its own seed and a small xorshift generator, the HTML corpora those of the contract tests' corpora of the same generators, so the inputs and counts are the same on every platform, and the first inputs of a larger run are the inputs of a smaller one.

## Baseline

`cargo test` runs 1,000 inputs per corpus, and `cargo bake test:fuzz`, which sets `FULL_SWEEPS=1`, runs the full size of 10,000 in a CI job of its own that pull requests and the merge queue require. At each size a baseline, `tests/roundtrip_fuzz_baseline.txt` at 1,000 and `tests/roundtrip_fuzz_baseline_full.txt` at 10,000, records each corpus's failures, rejected trees and a 64-bit FNV-1a digest of its sorted failing inputs, the lines of `<corpus>.txt`. The test fails on any difference, up or down, and prints the change in each count, so a fix cannot hide a new failure in the same corpus. When a change is intended, rewrite both baselines with `FUZZ_BLESS=1`, with and without `FULL_SWEEPS=1`, which prints what changed, and commit them with the change: the diff shows the new counts in review.

The report also buckets failures by known issue, using simple rules on the input, the output and both HTML renderings. The buckets are approximate: use them to see what moved, and the failing inputs to see why.

## Usage

```sh
# The default size, with the report.
cargo test --test roundtrip_fuzz -- --nocapture

# The full size, as CI runs it with the other full-size sweeps (`cargo bake test:fuzz`).
FULL_SWEEPS=1 cargo test --test roundtrip_fuzz -- --nocapture

# A larger run, in release, with debug assertions, so that parsed values stay checked (below).
CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS=true FUZZ_INPUTS=1000000 cargo test --release --test roundtrip_fuzz round_trip_fuzz -- --nocapture

# Rewrite the baselines after an intended change; only at the default and the full size.
FUZZ_BLESS=1 cargo test --test roundtrip_fuzz round_trip_fuzz
FUZZ_BLESS=1 FULL_SWEEPS=1 cargo test --test roundtrip_fuzz round_trip_fuzz
```

Run large sizes in release with `CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS=true`, as above. `Document::parse` trusts the spans and values the parser gives as its own output and checks them against the source only with debug assertions (#212); `cargo test` and `cargo bake test:fuzz` build with them, and a release build without them would let a parser that gives an invalid span or value pass unseen.

`FUZZ_OUTPUT=directory` writes, for each corpus, `<corpus>.txt`, its sorted and deduplicated failing inputs as one Rust string literal per line, and `<corpus>-details.txt`, each failure with its kind, bucket, output and both HTML renderings, separated by tabs. The files are largest for the tree corpora, about 350 KB of details and 240 KB of inputs each at 200,000 inputs.

## Comparing a branch with main

Run the same size on both builds, writing the failing inputs to two directories, then compare the sorted lists. Lines only in the branch's list are new failures, and lines only in main's list are fixed.

```sh
git worktree add /tmp/fuzz-main origin/main
export CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS=true # Parsed values stay checked (above).
(cd /tmp/fuzz-main && FUZZ_INPUTS=1000000 FUZZ_OUTPUT=/tmp/fuzz/main cargo test --release --test roundtrip_fuzz round_trip_fuzz -- --nocapture)
FUZZ_INPUTS=1000000 FUZZ_OUTPUT=/tmp/fuzz/branch cargo test --release --test roundtrip_fuzz round_trip_fuzz -- --nocapture

export LC_ALL=C # The lists are sorted bytewise.
for corpus in realistic soup edge strike attention language frontmatter html html-blocks blocky tree-asterisk tree-underscore; do
	echo "$corpus: $(comm -13 /tmp/fuzz/main/$corpus.txt /tmp/fuzz/branch/$corpus.txt | wc -l) new, $(comm -23 /tmp/fuzz/main/$corpus.txt /tmp/fuzz/branch/$corpus.txt | wc -l) fixed"
done
comm -13 /tmp/fuzz/main/edge.txt /tmp/fuzz/branch/edge.txt | head
```

Use `grep -F` with a listed input on `<corpus>-details.txt` to see its output and HTML. If main predates the harness, copy `tests/roundtrip_fuzz.rs`, `tests/roundtrip_fuzz_baseline.txt` and `tests/support/` into the main worktree first; the harness uses only public API.

## The writer gate

`cargo bake test:writer-gate --base REV` shows what a change does to the Markdown the writer gives. It builds the driver, `writer-gate/src/main.rs`, by default from the working tree's source twice (see `--base-driver` below), against the working tree's library and against the tree of `REV`, which it unpacks with `git archive`. It then writes the same corpus through both and compares them input by input. Where the round trip above counts failures, the gate compares bytes, so it also shows a change that keeps every input passing. Run it for each change to the writer or to `normalize`, with `--base` the commit the branch starts from, and post its summary in a pull request comment. A change meant to leave the output alone shows no changed input; one meant to change it shows which inputs change, and how they read back.

**Writes.** Each input is parsed under six presets, the default, GFM and CommonMark options, each with `unbound_references` as it has it and flipped (`~unbound`). Each parse makes three trees: as parsed (`parsed`), normalized (`normalized`), and given one to eight seeded random edits in an editing session through the public API, then committed, which normalizes it (`edited-normalized`). The edits pick among sites in document order, each a node but for a run of text siblings, which is one site and is detached, moved or set as a whole, so that a library that splits a text otherwise, as at an escape or a character reference, is given the same edits wherever its tree holds the same text, and its edited rows compare with the base's. The edited tree before normalizing, which earlier drivers wrote as `edited`, is not written, as a commit normalizes what its edits leave: no public path gives one, as the session a `DocumentBuilder` gives commits normalized too, so the gate no longer covers contract 5.2's best-effort writes of edited trees. Each tree is written whole under four option sets: `default`, `unwrap` (`LineWrapping::Unwrap`), and `tab` and `mixed`, which between them set every other option away from its default. That is 72 writes per input, each labelled `PRESET/TREE/OPTIONS`. Each write is read back under its preset, normalized, and judged against its tree normalized (and unwrapped under `unwrap`): `pass`, `norm` (not normalized), `html` (renders otherwise), `tree` (the canonical tree of `support::fixture` differs), `unstable` (written again, it differs), `refused`, or `panic` (in writing or in reading back). An input that panics as a whole, in parsing or editing, is `panicked`; one the driver crashes on, as a stack overflow does, is `crashed`; and one it takes longer than `--timeout` seconds over (120 by default) is `timeout`. Each of these stands for all 72 writes of the input, and the run resumes after it. The driver is built in release with debug assertions and overflow checks, as the tests are.

**Report.** Each write whose bytes differ gets a verdict, judged first by failures, then by refusals, then by HTML:

- `panic`: the working tree fails (`panic`, `panicked`, `crashed` or `timeout`) where the base does not; `fixed`: the other way round; `panic-changed`: both fail, otherwise;
- `refused`: the working tree refuses where the base does not; `unrefused`: the other way round; `refusal-changed`: both refuse, by another rule;
- `same-html`: both writes read back as the same HTML; `html-changed`: they read back as different HTML.

The verdicts are counted by preset, by tree and by option set, each with the number of inputs affected, and the changed inputs by corpus. The writes are also counted by read-back class at the base and at the working tree. A write that is the same but reads back otherwise, which only a change to the parser or renderer gives, is counted apart and listed in `read-otherwise.txt`.

The task writes these files to `--output`, by default `target/writer-gate`:

- `summary.md`: the tables, which it also prints.
- `changed.txt`: one line per changed input. It holds the input's ID `CHUNK:INDEX`, how many of its writes changed, how many of those are not `same-html`, and, for each verdict, `VERDICT=COUNT@CELLS`. CELLS is a pattern of labels: a part is `*` where every value of it appears, or its values joined by `,`, and pieces that differ by preset or tree are joined by `;`.
- `changed.jsonl`: one line per changed input, with its ID and its source (up to 1,000 bytes). The changed writes are grouped by verdict and by read-back class on each side. Each group gives its cells, its exact count, and how many distinct excerpts it makes. It also gives an excerpt of its first write on each side, from 40 bytes before the first byte at which they differ to 80 after it, with the offset and both lengths. The groups' counts add up to the input's changed writes. Where the driver failed to give a write, which the task warns of, the group holds `missing`, `true` at that side, with `null` for its excerpt and length. A change the size of #637's, 15,190 changed inputs, makes 18 MB.
- `changed-full.jsonl`: the source and both whole writes of each changed cell, for the first `--full` changed inputs of each verdict (3 by default).
- `read-otherwise.txt`: as `changed.txt`, for the inputs with a write that is the same but reads back otherwise.
- `corpus/`: the chunks. The input of ID `CHUNK:INDEX` is the INDEX-th NUL-separated source of `corpus/CHUNK.nul`.
- `base/` and `head/`: the driver's lines.

The task fails, after writing the reports, when a write fails at the working tree where it does not at the base, whether its bytes changed or not; a write that the change makes stop failing, `fixed`, does not fail it. It also fails when the driver stops for another reason, such as a chunk that is not UTF-8, with the driver's message. `--output` and `--corpus` are relative to the repository root, where cargo-bake runs its tasks; the task clears only a directory that is new, empty or an earlier output of its own, which holds `.writer-gate`.

**Corpus.** The driver makes the corpus from the repository's own files, deterministically, so nothing is checked in and the same tree always makes the same corpus:

- **Generators:** the first 30,000 inputs (`--size`) of each generator of `tests/support/corpus.rs`. `realistic` to `html-blocks` use the contract tests' seeds, so their inputs are the contract tests' samples. `attention`, whose inputs take longer, makes one for every ten, and `language` makes the full count.
- **`literals`:** every distinct string literal of the tracked Rust files, which hold the tests' inputs and expected output and the spec examples.
- **`literals-nested`:** each literal placed, in turn, in a block quote, a bullet item, an ordered item and an item numbered `10)`.
- **`literals-crlf`:** each literal with CRLF line endings, or CR for every third.
- **`documents`:** each tracked Markdown file, whole and split into its sections.
- **`stress`:** 83 inputs of shapes too large for the others: up to 30,000 definitions, which fill the groups of the table that binds references; containers and emphasis nested about as deep as the writer writes (128) and deeper, which it refuses; and a table with more cells missing than the parser pads.

At the default size, that is about 300,000 inputs (10 MB), which grows as the tracked files do, and about 22 million writes. A run takes about two and a half minutes on 32 threads, both builds included. `--corpus DIR` runs a directory of NUL-separated chunks (`NAME.nul`) instead, such as a larger corpus kept outside the repository.

The driver uses only public API and `tests/support`, so it builds against an earlier revision. If the base lacks something the working tree's driver uses, the build fails; compare against a later base instead. A change to the public API that the driver uses changes the driver with it, so its driver no longer builds against the base: `--base-driver true` builds the base's side from the base's own driver and `tests/support` instead, and the working tree's from its own. The corpus is still the working tree's, and the task stops unless both drivers give the same labels, in the same order. So `--base-driver true` against a base whose driver writes four trees, before the move of the mutators onto `Editor`, stops: run the working tree's driver at both sides, which builds against any base whose `Editor` has the edits it calls (#649 on). It checks no more than that: a change ported to a new API must keep the trees and option sets and make the same edits through it, and each side is judged by its own `tests/support`, so a changed write can then come from the driver as well as the library. The summary says which drivers wrote the writes.

```sh
# The writes of the working tree against main.
cargo bake test:writer-gate --base origin/main

# The same, for a change to the public API that the driver uses.
cargo bake test:writer-gate --base origin/main --base-driver true

# A larger corpus, with the whole writes of 100 changed inputs of each verdict.
cargo bake test:writer-gate --base origin/main --size 100000 --full 100
```
