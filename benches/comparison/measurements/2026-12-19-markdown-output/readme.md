# Markdown output and the attention budget

This study measured, on 2026-12-19:

- what base-markdown's writer costs after #304;
- how Markdown output compares with comrak's and Inkmark's;
- where HTML conversion stands against comrak and Inkmark, for context.

`design/writer-budget.md` states the writer's budget from these figures.

## Revisions and versions

- base-markdown:
  - current `main`, `f6a36a4d`;
  - before #424, `d60c517d`;
  - part 1 of #304, #424, `3301a07a`;
  - part 2 of #304, #444, `ca280ec4`.
- comrak 0.57.0: `markdown_to_commonmark`, its parser and `format_commonmark`.
- Inkmark 0.2.1: `Inkmark.to_markdown`, which serializes through pulldown-cmark, called from Ruby 4.0.5.
- Toolchain: rustc 1.100.1 and perf 7.3.8.
- Host: AMD Ryzen 9 9950X3D (32 threads), shared with other work.
  - The 1-minute load average was between 1.25 and 2.82 while timing.
  - Each workload's three process medians were within 1.2% of their median at the median, and 14% at most.

## Writer cost

These figures cost the writer alone: `to_markdown` on documents that were already parsed and normalized, in user-space instructions per byte written (`writer-cost`). The plain form of each workload is the same text without its attention markers. `real` is 11,828 Markdown files from crates.io sources and local repositories (70.5 MB), and `docs` is this repository's Markdown at `f6a36a4d`.

| Workload | Before #424 | #424 | #444 | `main` |
| --- | ---: | ---: | ---: | ---: |
| `light` (emphasis-dense) | 3,202 | 589 | 478 | 477 |
| `light`, plain | 1,093 | 304 | 211 | 210 |
| `stara` (`*a* ` repeated) | 10,578 | 2,445 | 1,747 | 1,744 |
| `docs` | 333 | 107 | 61 | 61 |
| `real` | 426 | 183 | 120 | 120 |
| `real`, plain | 378 | 169 | 110 | 111 |

`real` costs 1.13× its plain form before #424, 1.08× at #424 and 1.09× now. `light` costs 2.93×, 1.94× and 2.27× its plain form. #444 raised `light`'s ratio while cutting every cost, as it made plain text cheaper still.

## Markdown output

Each time is in milliseconds per complete conversion (parse and write), with MiB/s in brackets. Each ratio is base-markdown's time over the other engine's. The base-markdown columns are:

- *Parse and write:* `Document::parse` and `to_markdown`.
- *Normalize:* `normalize_markdown_with_options`, which also normalizes.

| Workload | Bytes | Parse and write | Normalize | comrak | Inkmark | Over comrak | Over Inkmark |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| readme | 9,019 | 0.057 (151) | 0.067 | 0.126 (68) | 0.025 (343) | 0.45 | 2.28 |
| mixed-100k | 100,252 | 2.793 (34) | 2.836 | 2.071 (46) | 0.721 (133) | 1.35 | 3.87 |
| mixed-1m | 1,000,020 | 28.26 (34) | 29.94 | 21.30 (45) | 7.203 (132) | 1.33 | 3.92 |
| gfm-100k | 100,130 | 3.129 (31) | 3.520 | 2.586 (37) | 1.384 (69) | 1.21 | 2.26 |
| rust-readme | 3,304 | 0.041 (77) | 0.046 | 0.053 (60) | 0.020 (156) | 0.78 | 2.02 |
| clap-readme | 1,819 | 0.022 (78) | 0.026 | 0.030 (58) | 0.013 (130) | 0.74 | 1.67 |
| tokio-changelog | 195,299 | 3.984 (47) | 4.852 | 3.988 (47) | 1.992 (94) | 1.00 | 2.00 |
| rust-nll-rfc | 83,823 | 1.349 (59) | 1.545 | 1.426 (56) | 0.353 (226) | 0.95 | 3.82 |
| awesome-rust-readme | 412,502 | 4.569 (86) | 5.558 | 6.954 (57) | 1.910 (206) | 0.66 | 2.39 |
| commonmark-spec | 204,857 | 2.389 (82) | 2.794 | 2.913 (67) | 0.805 (243) | 0.82 | 2.97 |
| light | 132,000 | 4.598 (27) | 5.353 | 3.341 (38) | 1.522 (83) | 1.38 | 3.02 |
| light-plain | 120,000 | 1.953 (59) | 2.650 | 2.274 (50) | 0.832 (138) | 0.86 | 2.35 |
| stara | 40,000 | 4.947 (8) | 6.280 | 2.357 (16) | 1.533 (25) | 2.10 | 3.23 |
| stara-plain | 20,000 | 0.011 (1,762) | 0.012 | 0.224 (85) | 0.005 (3,571) | 0.05 | 2.03 |

How base-markdown's parse and write compares with each engine:

- **comrak:** 0.45× its time on `readme`, 0.66–1.00× on the six real documents, 1.21–1.35× on the generated mixed and GFM documents, 1.38× on `light` and 2.10× on `stara`. Before #424 it took 1.08–7.94× on the same documents.
- **Inkmark:** 1.67–3.92× its time.
- **Normalizing first:** 0.80–1.60× comrak's time, and 2.66× on `stara`.

[`instructions.tsv`](instructions.tsv) holds user-space instructions per conversion for the Rust engines. Inkmark runs in Ruby, so its count would include the interpreter and is not given.

### Before and after #304

This table shows parse and write on `d60c517d` and on `main`, each with its ratio to comrak's time.

| Workload | Before #424 ms | Over comrak | `main` ms | Over comrak | Instructions per byte |
| --- | ---: | ---: | ---: | ---: | ---: |
| readme | 0.136 | 1.08 | 0.057 | 0.45 | 357 → 123 |
| mixed-1m | 73.41 | 3.45 | 28.26 | 1.33 | 1,893 → 585 |
| gfm-100k | 7.021 | 2.72 | 3.129 | 1.21 | 1,699 → 639 |
| tokio-changelog | 7.411 | 1.86 | 3.984 | 1.00 | 789 → 362 |
| awesome-rust-readme | 10.40 | 1.50 | 4.569 | 0.66 | 491 → 177 |
| commonmark-spec | 5.573 | 1.91 | 2.389 | 0.82 | 528 → 178 |
| light | 18.43 | 5.52 | 4.598 | 1.38 | 3,826 → 746 |
| stara | 18.71 | 7.94 | 4.947 | 2.10 | 12,621 → 2,669 |

### Output differences

The outputs are not equivalent work. Each output was rendered by comrak and by base-markdown and compared with the HTML of its input ([`output-check.json`](output-check.json)).

- **base-markdown:** both forms read back as their input's HTML on every workload.
- **comrak:** writes `<!-- end list -->` between a list and the code block after it. In mixed-100k, mixed-1m and gfm-100k that adds an HTML comment to the document; the visible content stays the same.
- **Inkmark:** loses content in two real documents.
  - In tokio-changelog it drops the link reference definitions, so `[#8692]` reads back as text.
  - In commonmark-spec it writes a fence around a shorter fence so that the code block falls apart.
  - It also rewrites more of the source than the others, for example `-` bullets as `*` and quotes with a leading blank `>` line.

## HTML conversion

Milliseconds per conversion, for context. The marker-free `light-plain` and `stara-plain` are left out of this table; each engine converts `stara-plain` in under 0.01 ms.

| Workload | base-markdown | comrak | Inkmark | Over comrak | Over Inkmark |
| --- | ---: | ---: | ---: | ---: | ---: |
| readme | 0.016 | 0.029 | 0.016 | 0.54 | 0.96 |
| mixed-100k | 0.428 | 0.932 | 0.423 | 0.46 | 1.01 |
| mixed-1m | 4.770 | 9.733 | 4.315 | 0.49 | 1.11 |
| gfm-100k | 0.613 | 1.496 | 0.694 | 0.41 | 0.88 |
| rust-readme | 0.009 | 0.019 | 0.015 | 0.47 | 0.60 |
| clap-readme | 0.006 | 0.010 | 0.011 | 0.55 | 0.54 |
| tokio-changelog | 1.084 | 1.956 | 1.241 | 0.55 | 0.87 |
| rust-nll-rfc | 0.201 | 0.478 | 0.231 | 0.42 | 0.87 |
| awesome-rust-readme | 1.136 | 2.324 | 1.458 | 0.49 | 0.78 |
| commonmark-spec | 0.543 | 1.240 | 0.513 | 0.44 | 1.06 |
| light | 0.804 | 1.773 | 0.928 | 0.45 | 0.87 |
| stara | 0.787 | 1.994 | 0.926 | 0.39 | 0.85 |

base-markdown takes 0.39–0.55× comrak's time, and 0.54–1.11× Inkmark's.

## Method

- **Workloads:**
  - The harness's generated documents, from `prepare.py`.
  - Its six pinned real documents, from `prepare_real_documents.py`, which checks each one's SHA-256.
  - `light` and `stara`, and each without its markers, from [`attention.py`](attention.py).
  - The profiles are those of `run.py`: CommonMark for the generated mixed documents, `readme`, the attention workloads and the CommonMark specification, and GFM for the rest.
- **Adapter:** [`adapter.patch`](adapter.patch) adds these engines to the harness's adapter:
  - `base-markdown-normalize`;
  - `comrak-output`;
  - `inkmark-output`, in the Ruby adapter;
  - a `repeat` action, which converts each input `REPEAT` times for counting.
- **Timing ([`drive.py`](drive.py)):** three rounds, in which the engines run forward, reversed, then rotated.
  - Each process warms for 200 ms, then times seven batches of about 150 ms and records the median batch. The tables take the median of the three rounds.
  - Executables were built before timing and copied out of their target directories.
  - [`timings.jsonl.gz`](timings.jsonl.gz) holds every sample, with the load average before and after each process.
- **Instruction counts:** [`count.sh`](count.sh) counts `perf stat -e instructions:u` for `K` conversions and for none.
- **Writer cost:** [`writer-cost`](writer-cost) counts the writer alone: [`measure.sh`](writer-cost/measure.sh) takes the difference between some writes and none. [`writer-cost.txt`](writer-cost.txt) holds its output for each revision.

## Reproduction

The output check and timing:

1. Set up the harness:
   - Copy `benches/comparison` to a work directory as `harness-now`.
   - Apply the patch from inside the copy: `patch -p1 < adapter.patch`.
   - Run `prepare.py`, `prepare_real_documents.py` and this directory's `attention.py` from inside it.
   - Install the gems with `bundle config set --local path vendor/bundle` and `bundle install`.
2. For an earlier revision, make a second copy, `harness-before`, whose `base-markdown` dependency points to a checkout of that revision.
3. Build each copy with `cargo build --release --locked`. Copy each binary to `bin/comparison-now` and `bin/comparison-before`, for timing, and to `bin/count-now` and `bin/count-before`, for counting.
4. Copy `drive.py`, `check_outputs.py` and `count.sh` into the work directory, and run:
   - `python3 check_outputs.py`, for the output check;
   - `python3 drive.py`, for the timings;
   - `count.sh BINARY ENGINE PROFILE INPUT K`, for counts on one input.

The writer cost:

```sh
cd benches/comparison/measurements/2026-12-19-markdown-output/writer-cost
cargo build --release
export DOCS=../../../../.. REAL=corpus.nul
./measure.sh target/release/writer-cost light 20
./measure.sh target/release/writer-cost light-plain 20
./measure.sh target/release/writer-cost real 1
./measure.sh target/release/writer-cost real-plain 1
```

`REAL` names a file of Markdown documents separated by NUL bytes. The corpus used here is not redistributable, but any large set of real files shows the same ratio. To cost another revision, point the `base-markdown` dependency in `writer-cost/Cargo.toml` at a checkout of it.
