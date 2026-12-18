# Linear Time

## Requirement

Every operation takes worst-case time linear in its input, whatever the input's shape, except for the amortized and logarithmic costs that the clauses below allow, so that no Markdown and no document built from it can make one take time that grows faster than its size.

- **Parsing:** `EventParser`, `to_html` and `to_html_with_options`, `Document::parse`, `AstBuilder::consume` and `AstBuilder::finish` over a stream, and `render_events` and `EventHtmlRenderer` take time linear in the source and the events, over all the events of a source, whatever the budget given to each `consume` call. The number of events, nodes and bytes of HTML they produce is itself linear in the source: no construct may produce output that grows faster than its source, such as table cells added for every column of the head in every row.
- **Whole documents:** `Document::normalize`, `Document::is_normalized`, `Document::set_parse_options`, `Document::bindings`, `Document::headings`, `Document::events`, `Document::render_html`, `to_markdown`, `to_markdown_with_options`, `normalize_markdown` and deserialization take time linear in the source and the arena, attached and detached trees alike, and the Markdown they write is linear in the document.
- **Per-call operations:** an edit or query takes time linear in what it touches: the nodes it adds, removes, copies, moves, renders or reads, the text it parses or copies, and the definitions it looks up, with a lookup taking at most time logarithmic in the number of labels, in a detached tree as in the attached document. It takes no time that grows with the rest of the document or of the tree that holds the node, with the siblings before a position, or with the depth of a node's ancestors. This covers `append_child`, `attach`, `detach`, `extract_children`, `set_kind`, `set_text`, `set_syntax`, `parse_children`, `insert_from`, `replace_heading_section`, `heading_section_last`, `definition`, `footnote_definition`, `destination`, `subtree_events`, `text_content`, `render_node` and `to_markdown_node`. A position given as an index, such as the `heading_index` of `replace_heading_section`, may take time linear in the index. `render_node` of a table row, head or body may take time linear in its table's head row, whose cells define the columns that it pads the row to, as GFM requires, which the HTML it writes costs anyway. So a sequence of calls takes time linear in the total that they touch: editing each node of a document once takes time linear in the document.
- **Incremental parsing:** the total work over all `IncrementalParser::push` calls and `IncrementalParser::finish` is linear in the total input, amortized over the calls, for every division of the input, including one line or one character per push, and for every shape of input, including blocks that stay open over many lines and runs of blocks that depend on their predecessors, such as consecutive definitions.

A fixed limit that bounds work, such as the 1,000 bytes of a label, the 32 nested parentheses of a destination, the 16,384 cells that the rows of a table may lack of its head's columns, which the HTML renderer adds empty, after which a parsed table ends and the renderer adds no more to a built or deserialized one, or the 128 levels of nesting that the writer writes, keeps the time linear, and the constant that it gives is part of the cost per byte that reviewers judge (see the open question below).

## Rationale

Markdown reaches the parser from untrusted sources: agent replies, user content, issues and READMEs. An operation that grows faster than its input lets a few hundred kilobytes stall a thread for seconds or minutes, which is a denial of service. So time that grows faster than linear in any of these operations is a security problem, as the maintainers decided after a review of the crate's complexity in December 2026. The normalize and serialize contract (`context/normalize-serialize.md` §7.1) already promises linear time for parsing, building, normalizing, writing and rendering, and in what they parse, copy and replace for per-call edits; this requirement extends it to every operation and to incremental parsing, and makes the cases that §7.2 lists findings to fix, not accepted costs.

## Scope

The public API of the crate: the parser, the HTML renderer, the document and its edits and queries, bindings and headings, the Markdown writer and `normalize_markdown`, serde deserialization of a `Document`, and `IncrementalParser`. The time is measured against the size of what each operation is given or touches, so a caller that asks for overlapping results, such as `text_content` of every ancestor of a deep node, gets output whose total size is not linear; each call stays linear in its own subtree.

## Validation

Each entry point has a committed scaling test, in `tests/linear_time.rs` or among the scaling tests of the other test files, named for the linear time they check. Most time their entry point on adversarial inputs at a size and at eight times that size with `tests/support/linear.rs`. `assert_linear` passes below twenty times as long, where linear work measures about eight and quadratic work sixty-four once its quadratic part dominates and less before, as `tests/support/linear.rs` describes, so a test chooses sizes at which it dominates; it takes the fastest of five alternating runs of each size and measures a failing ratio twice more; `assert_against_control` compares the growth with a control that does the same work on inputs that keep the shape small. Inputs are built outside the timed region, and no test asserts an absolute time. Where the work or the output can be counted, a test compares counts instead, which needs no clock and fails a quadratic shape by a wide margin: the events of a parse, the bytes written, or a count of the work that the code keeps for its tests. Known gaps, operations that are not linear yet, are tracked in issues. A test that shows a gap is `#[ignore]`, with the issue number in its reason, until the change that fixes the gap removes that.

The adversarial shapes are the known classes of Markdown denial of service, each at sizes that grow without bound along the dimension under test: nested and unclosed brackets, many references to one definition, emphasis delimiter stacks and the rule of 3, long and growing runs of backticks, unclosed inline HTML, comments, processing instructions, declarations and CDATA, labels and indentation with tabs, deep nesting of block quotes, lists and footnote definitions followed by blank or lazy lines, wide and tall tables and table rows narrower than their head, parsed, and built or deserialized with many columns and rows of no cells, whose HTML the renderer bounds, chains and many distinct footnotes, many and unclosed definitions, very long lines, and, for edits, wide parents, deep nests and detached trees. For incremental parsing, the shapes are pushed one line and one character at a time, with a block left open.

When changing code on these paths, review it for work repeated per item: a rescan or a repeated `find` or `rfind` from a fixed point, `split_off`, `insert` or `remove(0)` in a loop, a walk over siblings, ancestors or open containers for each line or node, recursion that walks a subtree again, backtracking without a memo, and a cache whose key misses. Measure a candidate with an input at sizes N to 8N or more and the time ratio per doubling, about 2 for linear and 4 for quadratic time.

### Running the timing tests

A test that times code is not run by `cargo test`, where tests run in parallel and the machine's other load makes the ratios it measures noisy, so a test of linear time could fail where nothing grows faster than linear. Each is marked `#[cfg_attr(not(linear_time), ignore = "timing")]`, or, among the library's own tests in `src/`, is compiled only under `#[cfg(linear_time)]`, alone or with its test module, so that the coverage task does not count its body. Run them with:

```sh
cargo bake test:linear-time
```

The task runs `cargo test --workspace --all-features` under `--cfg linear_time`, added to the `RUSTFLAGS` already set, with the filter `linear` and one test thread, so each test is timed alone. Every feature is on, so that the tests of deserialization, which `serde` turns on, run too: deserialization is linear as everything else is.

The suite cannot lose a test unseen. The helpers that time code, `timed`, `assert_linear` and `assert_against_control` in `tests/support/linear.rs`, and the clock in the library's own timing tests, assert that the cfg is set, so a test that times code but is not marked fails in `cargo test`. The name of every marked test holds `linear`, as in `_is_linear`, `_is_sublinear` or `_is_quasilinear`, so that the filter takes it: `timing_tests_are_named_for_their_suite` in `tests/linear_time.rs` reads every `linear_time` in `src/` and `tests/` in the forms above, or the `cfg!(linear_time)` of the checks, and fails on a marked test named otherwise, which would run nowhere, and on any other form, which it cannot read. A test that shows a known gap keeps its own `#[ignore]`, so the task does not run it either. Tests that count work rather than time it need no clock and run with the rest; those whose names hold `linear` also run in the timing task, which costs little.

CI runs the task in a job of its own, `linear-time`, on every pull request, push to `main` and merge group, and the `test-result` job requires it, as growth faster than linear is a security problem. The job first runs clippy under the cfg, which the `test` job's clippy does not see the library's own timing tests without. Where a threshold is marginal on a runner, that one threshold is widened, with a comment saying why, rather than the requirement weakened. The other tests, and the coverage task, which reaches every region without the timing tests, run in the `test` job.

### Proofs

Timing tests check the shapes they are given. A proof covers every input, so Lean may later be used to prove the bounds of the algorithms whose structure makes their linearity least obvious.

## Writer budget

Beyond linear time, the Markdown writer has a budget per byte, decided in December 2026 (#304). Its figures cost the writer alone: `to_markdown` on documents already parsed and normalized, in user-space instructions per byte written, so the parser's cost is not in them.

- **Linear time,** as above.
- **Real files** cost within about 1.1× of the same text without attention markers. On the 11,828-file `real` set it is 1.09× (120 against 110 instructions per byte) on `main` at `f6a36a4d`.
- **Emphasis-dense prose** costs under about 500 instructions per byte. `light`, a paragraph of emphasis, strong, code and a link repeated, costs 477.

The budget is a pair of costs rather than a ratio to marker-free text, as making plain text faster raises the ratio. #444 cut every cost, yet took `light` from 1.94× its plain form to 2.27×, as plain text got cheaper faster than attention did.

The two parts of #304, #424 and #444, brought the writer within the budget. Instructions per byte written:

| Workload | Before #424 (`d60c517d`) | After #444 (`ca280ec4`) |
| --- | ---: | ---: |
| `real` | 426 | 120 |
| `docs`, this repository's Markdown | 333 | 61 |
| `light` | 3,202 | 478 |
| `stara`, `*a* ` repeated | 10,578 | 1,747 |

### Comparison

Measured on 2026-12-19, with `main` at `f6a36a4d` against comrak 0.57.0 and Inkmark 0.2.1 (`benches/comparison/measurements/2026-12-19-markdown-output`):

- **Markdown output, parse and write:**
  - Against comrak's formatter, base-markdown takes 0.45–1.00× its time on the harness's README and six real documents, 1.21–1.38× on generated documents and emphasis-dense prose, and 2.10× on `stara`. Before #424 it took 1.08–7.94× on the same documents.
  - base-markdown takes 1.67–3.92× Inkmark's time, but Inkmark's output is lossy.
    - It drops the link reference definitions of Tokio's changelog, so its references read back as text.
    - It breaks a fence in the CommonMark specification.
    - It rewrites more of the source than the others, as `*` for `-` bullets.
  - comrak adds an `<!-- end list -->` comment between a list and a code block after it.
  - base-markdown's output reads back as its input's HTML on every workload.
- **HTML conversion,** for context: base-markdown takes 0.39–0.55× comrak's time and 0.54–1.11× Inkmark's, on every document but the marker-free `stara-plain`, which each converts in under 0.01 ms.

### Measuring

Count the writer with the study's `writer-cost` crate, as its readme describes. For example, with `REAL` naming a file of Markdown documents separated by NUL bytes:

```sh
cd benches/comparison/measurements/2026-12-19-markdown-output/writer-cost
cargo build --release
DOCS=../../../../.. REAL=corpus.nul ./measure.sh target/release/writer-cost real 1
```

The `-plain` form of a workload, as `real-plain`, is the same text without its attention markers. Instruction counts change little with machine load, so they are what the budget is checked against. A change to the writer that raises `light` above about 500, or the ratio of `real` to `real-plain` above about 1.1, is over budget.
