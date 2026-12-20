# Writer Budget

## Requirement

Beyond linear time, the Markdown writer has a budget per byte, decided in December 2026 (#304). Its figures cost the writer alone: `to_markdown` on documents already parsed and normalized, in user-space instructions per byte written, so the parser's cost is not in them.

- **Linear time,** as `design/linear-time.md` requires.
- **Real files** cost within about 1.1× of the same text without attention markers. On the 11,828-file `real` set it is 1.09× (120 against 110 instructions per byte) on `main` at `f6a36a4d`.
- **Emphasis-dense prose** costs under about 500 instructions per byte. `light`, a paragraph of emphasis, strong, code and a link repeated, costs 477.

## Rationale

The budget is a pair of costs rather than a ratio to marker-free text, as making plain text faster raises the ratio. #444 cut every cost, yet took `light` from 1.94× its plain form to 2.27×, as plain text got cheaper faster than attention did.

The two parts of #304, #424 and #444, brought the writer within the budget. Instructions per byte written:

| Workload | Before #424 (`d60c517d`) | After #444 (`ca280ec4`) |
| --- | ---: | ---: |
| `real` | 426 | 120 |
| `docs`, this repository's Markdown | 333 | 61 |
| `light` | 3,202 | 478 |
| `stara`, `*a* ` repeated | 10,578 | 1,747 |

## Scope

The Markdown writer, `to_markdown`, `to_markdown_with_options` and `to_markdown_node`, on documents already parsed and normalized, over the workloads of the `writer-cost` crate of `benches/comparison/measurements/2026-12-19-markdown-output`. Parsing, normalizing and HTML are not in it: `design/performance.md` covers them.

## Validation

Count the writer with the study's `writer-cost` crate, as its readme describes. For example, with `REAL` naming a file of Markdown documents separated by NUL bytes:

```sh
cd benches/comparison/measurements/2026-12-19-markdown-output/writer-cost
cargo build --release
DOCS=../../../../.. REAL=corpus.nul ./measure.sh target/release/writer-cost real 1
```

The `-plain` form of a workload, as `real-plain`, is the same text without its attention markers. Instruction counts change little with machine load, so they are what the budget is checked against. A change to the writer that raises `light` above about 500, or the ratio of `real` to `real-plain` above about 1.1, is over budget.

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
