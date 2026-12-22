# A warm `Buffer`

This measurement records, on 2026-12-22, `Buffer`, which keeps the parser's block arrays and the output from one
conversion to the next, against `to_html_with_options`, which allocates and frees them for each, and against Inkmark
0.2.1, on the [release measurement](../2026-12-21-release-0.7/readme.md)'s host by its method. It measures:

- `to_html_with_options` at `main` (`0faf6de9`), and on the change that adds `Buffer`, where it is a `Buffer` used
  once, which keeps nothing;
- a warm `Buffer`: one for each process, kept across the documents and iterations of the harness's bench action, as a
  caller converting many documents keeps one, so that each conversion after its first reuses what the first
  allocated. It is the harness's `base-markdown-buffer` engine, which calls `Buffer::to_html`;
- each stage's instructions, by the CI gate's own count, and those of a warm `Buffer::to_html`.

`to_html_with_options` stays the headline row against Inkmark, whose adapter, like the other engines', allocates for
each conversion; the buffer's row is beside it, as it compares another memory model.

## Summary

- **`mixed-1m`'s slow mode goes, in a warm buffer** ([`data/timings.md`](data/timings.md)). Through one, `mixed-1m`
  takes 3.89–4.17 ms in every process, alone or in the harness's set, with glibc's default allocator or with its mmap
  threshold fixed, which forces the slow mode on `to_html_with_options`:

  | `mixed-1m` | `to_html` ms | Buffer ms | Inkmark ms | `to_html` / Inkmark | Buffer / Inkmark | Buffer / `to_html` | Faults, `to_html` | Faults, buffer |
  | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
  | in the harness's set, default | 4.4466 | 3.9139 | 4.2109 | 1.06 | 0.93 | 0.88 | 268,915 | 2,297 |
  | in the set, mmap threshold fixed | 4.6128 | 3.9121 | 4.2155 | 1.09 | 0.93 | 0.85 | 655,740 | 2,033 |
  | alone, default | 3.9371 | 3.9153 | 4.2372 | 0.93 | 0.92 | 0.99 | 2,924 | 2,009 |
  | alone, mmap threshold fixed | 4.5702 | 3.9456 | 5.3695 | 0.85 | 0.73 | 0.86 | 330,480 | 1,951 |

  Page faults are each process's: in the set, of all three documents. A process takes about 2,000 faults with a warm
  buffer, whatever the mode, against 260,000–660,000 when `to_html_with_options` is in the slow mode. In the fast
  mode, `mixed-1m` alone, the two take the same time.
- **Over the twelve workloads** of the performance history, in the harness's sets with the default allocator,
  `to_html_with_options` takes 0.85× Inkmark's time and a warm buffer 0.81×, 0.96× `to_html_with_options`'s. It gains
  most where `to_html_with_options` is in the slow mode: `mixed-1m` and `tokio-changelog` 0.88×,
  `awesome-rust-readme` 0.91×. Nothing is slower beyond the spread: `gfm-100k` at 1.01× the most.
- **`to_html_with_options` is unchanged:** 0.98–1.00× `main`'s time as a geometric mean in each mode, single workloads
  0.94–1.03×, and its instructions are within 0.10% of `main`'s in every stage and preset
  ([`data/instructions.md`](data/instructions.md)), the gate's limit being 1%.
- **A warm `Buffer::to_html` runs 1.06% fewer instructions** than `to_html_with_options` as a geometric mean, 0.0–3.1%
  fewer per workload: the allocator's calls and the arrays' growth copies, which it skips. Its gain is the page faults,
  which instruction counts do not see, so the gate, which counts `to_html_with_options`, would show little of it.
- **What it holds:** after `mixed-1m`, its block arrays, 3.50 MB, code blocks, 0.20 MB, and output, 2.10 MB: 5.8 bytes
  for each byte of the largest document, until it is dropped.

## Conditions

- **Host and pinning:** as the release measurement: the AMD Ryzen 9 9950X3D, every timed process, base-markdown's and
  Inkmark's Ruby alike, under `taskset -c 2-7`, six physical cores of the V-Cache CCD.
- **Load:** the run started after three minutes in a row at a load average under 1, with no build or test running.
  The load average was 1.26 at the median before a timed process, the timing itself being about 1, and at most 3.11,
  in round 4. Rounds 0–2 and rounds 2–4 alone give the same `mixed-1m` ratios to within 0.01.
- **Allocator modes:** "default" is glibc's malloc as it is; "fixed" sets `GLIBC_TUNABLES=glibc.malloc.mmap_threshold=131072`,
  which keeps the threshold from adapting and puts `to_html_with_options` in the slow mode on documents from 100 KB.
  It applies to Inkmark's Ruby too, whose time also grows alone (`mixed-1m` 4.24 to 5.37 ms), so the fixed rows'
  ratios to Inkmark compare two processes both slowed, not the headline.
- **Rounds:** five, each in both modes, the four engines rotated and reversed in alternate rounds; each time is the
  median of the five round medians, and each fault count the median of the five processes'.
- **Versions:** rustc 1.100.1, Ruby 4.0.5, Inkmark 0.2.1.

## Method

[`time_buffer.py`](scripts/time_buffer.py) runs the harness's bench action, 200 ms of warmup and seven batches of
about 150 ms, the median batch, in a process for each of the harness's six sets as it has them, and for each of six
documents alone, under `perf stat -e page-faults:u`, for four engines: `main`'s `base-markdown`, and this change's
`base-markdown`, `base-markdown-buffer` and Inkmark. The binaries were built once, before the run, from `main` and from
this change, and kept outside the target directories. [`summary.py`](scripts/summary.py) makes the tables of
[`data/timings.md`](data/timings.md) from the raw results, [`data/timings.jsonl.gz`](data/timings.jsonl.gz), one JSON
line for each document of each process, with the load average around it. [`buffer_instructions.rs`](scripts/buffer_instructions.rs)
counts a warm buffer's instructions ([`data/instructions.md`](data/instructions.md)).

The script was run from a scratch copy of the harness with the release measurement's `timing-harness`, which holds the
Ruby bundle and the sets; reproducing it needs the paths at its top set to the harness and the two binaries.
