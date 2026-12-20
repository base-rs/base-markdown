# Performance history, 2026-10-25 to `main`

This study measured, on 2026-12-20:

- where base-markdown's speed went between the revision that beat Inkmark (2026-10-25) and `main` (`93adf610`), stage by stage, in user-space instructions;
- which PRs moved each stage, one PR at a time;
- how its HTML conversion compares with Inkmark's on one host, now and on 2026-10-25.

No library code changed for it.

## Summary

- **HTML did not get slower.**
  - On the same dialect, `to_html` costs 89 instructions per byte at the 2026-10-25 revision and 88 on `main`. Event parsing goes from 70 to 67.
  - No PR in the 253 between them moved HTML by more than 1%: the largest steps are +0.85% (#119) and −0.96% (#98).
  - Cycles agree: 22.7 per byte then, 21.3 now.
  - Timed together on this study's host, `main` takes 0.94× the 2026-10-25 revision's time (geometric mean over twelve workloads).
- **Against Inkmark, on one host** (an AMD Ryzen 9 9950X3D), base-markdown's HTML time over Inkmark 0.2.1's, as a geometric mean:
  - 0.90 at 2026-10-25;
  - 0.85 on `main` with the harness's CommonMark profile fixed;
  - 0.89 on `main` with the profile the harness had.
  - The 2026-10-25 study measured 0.76 on an Apple M4 Pro. So most of what looked like lost ground is the change of host and toolchain, not the code: an M4 Pro on macOS against a Ryzen on Linux, Inkmark's arm64-darwin gem against its x86_64-linux one, and other rustc and Ruby versions.
  - mixed-1m is the one workload slower than Inkmark at both revisions: 1.12 and 1.09.
- **The harness's CommonMark profile** called `Options::default()`, which reads GFM and frontmatter since #127 (v0.2.0), and more since v0.3.0. That is 8–11% more instructions at v0.2.0, 7–12% at 12-19 and 5–11% on `main`, and 5–18% more time, on the CommonMark workloads than Inkmark's CommonMark preset does, and the 2026-12-19 study's HTML figures include it. A separate change makes the profile use `Options::commonmark()`.
- **What grew:**
  - `normalize`, from 10 instructions per byte when it appeared (#98) to 105 on `main`, as geometric means over the six per-PR workloads (107 over all twelve), about as much as `Document::parse`.
    - Twelve rule PRs account for ×9.1 of that ×10.5.
    - One `normalize` call walks the tree about eleven times, once per rule, and on a parsed tree nearly every rule changes nothing.
  - The code: `src`, without its Unicode and constant tables, grew from 9,954 to 24,572 code lines.
    - `Document`: 1,252 → 6,598.
    - The writer: 2,319 → 8,683.
    - The parser: 5,133 → 7,608.
- **What did not regress overall:**
  - **The writer** is 0.49× its 2026-10-25 cost. It peaked at v0.3.0, after #294: 1.6× v0.2.0's geometric mean, and 3.0× its 2026-10-25 cost on mixed-100k. #424 and #444 took that back.
  - **`Document::parse`** is 1.03× its 2026-10-25 cost. Validation PRs raised it from 111 at 2026-10-25 to 130 at v0.3.0 (+17%), and #465 took that back.
  - Tree building was already `Document::parse`'s largest cost at 2026-10-25 (`AstBuilder::append` and `consume`, 53% of its instructions on `main`), so it is a target rather than a regression.
  - Postscript: `e669b3e2`, merged after this study's `main`, cuts `Document::parse` from 114 to 86 instructions per byte, and changes no other stage ([`data/counts-e669b3e2.jsonl.gz`](data/counts-e669b3e2.jsonl.gz)).
- **The 2026-10-23 study,** the earliest, has base-markdown at 7.9–10.7× Inkmark's time on the M4 Pro. The work of 2026-10-23 to 2026-10-25, before v0.1.0, made it faster than Inkmark, so "faster than Inkmark early on" means 2026-10-25.

## Revisions and versions

- base-markdown:
  - **10-25:** `b5b73356`, whose `src` tree is that of `08836d8a`, the revision the [inline destination study](../2026-10-25-inline-destinations/readme.md) timed against Inkmark. `08836d8a` itself is not in this repository's history.
  - the release tags v0.1.0, v0.1.4, v0.2.0, v0.3.0, v0.4.0, v0.5.0 and v0.6.0;
  - **12-19:** `f6a36a4d`, the `main` of the [Markdown output study](../2026-12-19-markdown-output/readme.md), between v0.3.0 and v0.4.0;
  - **`main`:** `93adf610`;
  - for attribution, every first-parent commit from `b5b73356` to `93adf610`, 253 in all, each a squash-merged PR ([`data/fp-all.txt`](data/fp-all.txt)).
- Inkmark 0.2.1, called from Ruby 4.0.5.
- Toolchain: rustc 1.100.1 and perf 7.3.8.
- Host: AMD Ryzen 9 9950X3D (32 threads), the 2026-12-19 study's host, shared with other work.

## Instructions per byte, by stage

On the fixed dialect; lower is better. 10-25 is `b5b73356`, 12-19 is `f6a36a4d` (between v0.3.0 and v0.4.0), and main is `93adf610`.

### Parsing to events (`EventParser`)

| Workload | 10-25 | v0.1.0 | v0.1.4 | v0.2.0 | v0.3.0 | 12-19 | v0.4.0 | v0.5.0 | v0.6.0 | main |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| readme | 27 | 26 | 26 | 26 | 27 | 27 | 27 | 27 | 27 | 27 |
| mixed-100k | 74 | 71 | 71 | 71 | 72 | 71 | 71 | 71 | 71 | 71 |
| mixed-1m | 74 | 70 | 71 | 71 | 72 | 71 | 71 | 71 | 71 | 71 |
| gfm-100k | 116 | 111 | 110 | 112 | 111 | 113 | 114 | 115 | 115 | 115 |
| rust-readme | 53 | 51 | 51 | 53 | 52 | 51 | 52 | 52 | 52 | 52 |
| clap-readme | 58 | 55 | 55 | 56 | 55 | 55 | 55 | 55 | 55 | 55 |
| tokio-changelog | 90 | 87 | 86 | 87 | 84 | 83 | 84 | 84 | 84 | 84 |
| rust-nll-rfc | 40 | 38 | 38 | 38 | 38 | 37 | 38 | 38 | 38 | 38 |
| awesome-rust-readme | 46 | 44 | 42 | 43 | 40 | 40 | 40 | 41 | 41 | 41 |
| commonmark-spec | 34 | 33 | 33 | 33 | 32 | 32 | 32 | 32 | 32 | 32 |
| light | 117 | 110 | 110 | 109 | 109 | 108 | 109 | 108 | 108 | 108 |
| stara | 437 | 411 | 406 | 398 | 394 | 397 | 397 | 396 | 396 | 396 |
| **geomean** | **70** | **67** | **67** | **67** | **67** | **67** | **67** | **67** | **67** | **67** |

### `Document::parse`

| Workload | 10-25 | v0.1.0 | v0.1.4 | v0.2.0 | v0.3.0 | 12-19 | v0.4.0 | v0.5.0 | v0.6.0 | main |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| readme | 42 | 42 | 42 | 44 | 53 | 53 | 45 | 45 | 45 | 45 |
| mixed-100k | 127 | 130 | 129 | 129 | 151 | 151 | 131 | 131 | 131 | 131 |
| mixed-1m | 127 | 129 | 129 | 129 | 151 | 151 | 131 | 131 | 131 | 131 |
| gfm-100k | 194 | 198 | 196 | 191 | 221 | 224 | 198 | 200 | 200 | 200 |
| rust-readme | 78 | 79 | 79 | 87 | 98 | 98 | 84 | 84 | 84 | 84 |
| clap-readme | 89 | 90 | 89 | 90 | 105 | 105 | 92 | 92 | 92 | 92 |
| tokio-changelog | 132 | 133 | 132 | 138 | 151 | 152 | 133 | 133 | 133 | 133 |
| rust-nll-rfc | 59 | 60 | 60 | 58 | 67 | 67 | 58 | 58 | 58 | 58 |
| awesome-rust-readme | 67 | 68 | 66 | 64 | 70 | 70 | 63 | 64 | 64 | 64 |
| commonmark-spec | 50 | 51 | 51 | 49 | 57 | 57 | 49 | 49 | 49 | 49 |
| light | 205 | 208 | 207 | 207 | 246 | 248 | 210 | 210 | 210 | 210 |
| stara | 749 | 765 | 761 | 746 | 860 | 868 | 760 | 759 | 759 | 759 |
| **geomean** | **111** | **113** | **112** | **113** | **130** | **131** | **114** | **114** | **114** | **114** |

### HTML (`to_html_with_options`)

| Workload | 10-25 | v0.1.0 | v0.1.4 | v0.2.0 | v0.3.0 | 12-19 | v0.4.0 | v0.5.0 | v0.6.0 | main |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| readme | 38 | 38 | 38 | 38 | 38 | 39 | 39 | 40 | 40 | 40 |
| mixed-100k | 96 | 96 | 96 | 95 | 95 | 95 | 96 | 96 | 96 | 96 |
| mixed-1m | 95 | 96 | 96 | 95 | 95 | 95 | 96 | 96 | 96 | 96 |
| gfm-100k | 145 | 145 | 144 | 142 | 142 | 145 | 146 | 146 | 146 | 146 |
| rust-readme | 65 | 65 | 65 | 64 | 64 | 64 | 64 | 65 | 65 | 65 |
| clap-readme | 74 | 74 | 73 | 73 | 72 | 72 | 73 | 72 | 72 | 72 |
| tokio-changelog | 107 | 107 | 105 | 102 | 98 | 99 | 99 | 99 | 99 | 99 |
| rust-nll-rfc | 52 | 52 | 52 | 50 | 49 | 49 | 49 | 50 | 50 | 50 |
| awesome-rust-readme | 57 | 57 | 55 | 55 | 52 | 52 | 52 | 52 | 52 | 52 |
| commonmark-spec | 49 | 49 | 49 | 48 | 47 | 47 | 48 | 47 | 47 | 47 |
| light | 142 | 143 | 142 | 140 | 137 | 139 | 140 | 141 | 141 | 141 |
| stara | 480 | 485 | 483 | 470 | 456 | 468 | 469 | 473 | 473 | 473 |
| **geomean** | **89** | **89** | **89** | **88** | **86** | **87** | **87** | **88** | **88** | **88** |

### `normalize` alone (parse and normalize, minus parse)

| Workload | v0.2.0 | v0.3.0 | 12-19 | v0.4.0 | v0.5.0 | v0.6.0 | main |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| readme | 30 | 34 | 38 | 39 | 39 | 39 | 39 |
| mixed-100k | 120 | 140 | 158 | 162 | 163 | 162 | 162 |
| mixed-1m | 119 | 140 | 158 | 161 | 162 | 162 | 162 |
| gfm-100k | 161 | 185 | 207 | 210 | 212 | 212 | 212 |
| rust-readme | 47 | 54 | 61 | 62 | 62 | 62 | 62 |
| clap-readme | 58 | 67 | 76 | 77 | 77 | 78 | 78 |
| tokio-changelog | 81 | 92 | 104 | 112 | 113 | 104 | 104 |
| rust-nll-rfc | 36 | 42 | 45 | 46 | 46 | 46 | 46 |
| awesome-rust-readme | 40 | 46 | 52 | 54 | 54 | 54 | 54 |
| commonmark-spec | 31 | 35 | 39 | 39 | 40 | 40 | 40 |
| light | 189 | 218 | 233 | 234 | 235 | 237 | 237 |
| stara | 735 | 844 | 882 | 883 | 889 | 896 | 896 |
| **geomean** | **82** | **94** | **105** | **107** | **108** | **107** | **107** |

### Writing a parsed tree (`to_markdown` minus `Document::parse`)

| Workload | 10-25 | v0.1.0 | v0.1.4 | v0.2.0 | v0.3.0 | 12-19 | v0.4.0 | v0.5.0 | v0.6.0 | main |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| readme | 191 | 185 | 187 | 259 | 296 | 67 | 68 | 74 | 69 | 69 |
| mixed-100k | 524 | 446 | 452 | 705 | 1,589 | 414 | 420 | 460 | 410 | 408 |
| mixed-1m | 523 | 445 | 451 | 704 | 1,585 | 413 | 419 | 459 | 408 | 407 |
| gfm-100k | 554 | 493 | 511 | 661 | 1,354 | 410 | 414 | 449 | 408 | 406 |
| rust-readme | 290 | 306 | 311 | 367 | 497 | 146 | 148 | 160 | 141 | 141 |
| clap-readme | 240 | 247 | 251 | 350 | 401 | 142 | 143 | 151 | 138 | 138 |
| tokio-changelog | 452 | 469 | 476 | 501 | 597 | 210 | 214 | 230 | 216 | 216 |
| rust-nll-rfc | 627 | 308 | 313 | 393 | 805 | 186 | 189 | 204 | 142 | 142 |
| awesome-rust-readme | 248 | 283 | 287 | 367 | 411 | 109 | 110 | 120 | 114 | 115 |
| commonmark-spec | 355 | 219 | 222 | 276 | 444 | 114 | 116 | 126 | 91 | 91 |
| light | 913 | 1,011 | 1,021 | 1,649 | 3,199 | 474 | 477 | 533 | 486 | 479 |
| stara | 1,684,488 | 290,469 | 290,502 | 5,182 | 10,595 | 1,743 | 1,753 | 1,923 | 1,723 | 1,666 |
| **geomean** | **808** | **626** | **635** | **592** | **958** | **241** | **244** | **265** | **232** | **231** |

### Writing a normalized tree (`to_markdown` after `normalize`, minus parse and normalize)

| Workload | v0.2.0 | v0.3.0 | 12-19 | v0.4.0 | v0.5.0 | v0.6.0 | main |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| readme | 259 | 296 | 67 | 68 | 73 | 69 | 69 |
| mixed-100k | 557 | 1,062 | 303 | 307 | 332 | 278 | 277 |
| mixed-1m | 556 | 1,060 | 302 | 306 | 331 | 277 | 276 |
| gfm-100k | 558 | 988 | 333 | 336 | 361 | 317 | 315 |
| rust-readme | 368 | 497 | 146 | 148 | 160 | 141 | 141 |
| clap-readme | 347 | 402 | 142 | 143 | 151 | 138 | 138 |
| tokio-changelog | 499 | 595 | 209 | 212 | 229 | 215 | 216 |
| rust-nll-rfc | 393 | 804 | 185 | 189 | 204 | 142 | 142 |
| awesome-rust-readme | 367 | 411 | 109 | 110 | 120 | 114 | 115 |
| commonmark-spec | 276 | 444 | 114 | 116 | 126 | 91 | 91 |
| light | 1,647 | 3,204 | 474 | 477 | 533 | 486 | 479 |
| stara | 5,182 | 10,592 | 1,741 | 1,751 | 1,921 | 1,721 | 1,664 |
| **geomean** | **561** | **873** | **225** | **228** | **247** | **213** | **212** |

### HTML with the harness's options

What `benches/comparison` ran. From v0.2.0, where `Options::default()` became GFM (#127), the CommonMark workloads cost 8–11% more than on the fixed dialect, 7–12% at 12-19 and 5–11% on `main`.

| Workload | 10-25 | v0.1.0 | v0.1.4 | v0.2.0 | v0.3.0 | 12-19 | v0.4.0 | v0.5.0 | v0.6.0 | main |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| readme | 38 | 38 | 38 | 41 | 42 | 43 | 43 | 43 | 43 | 43 |
| mixed-100k | 96 | 96 | 96 | 106 | 106 | 106 | 107 | 107 | 107 | 107 |
| mixed-1m | 95 | 96 | 96 | 106 | 106 | 106 | 107 | 106 | 106 | 106 |
| gfm-100k | 145 | 145 | 144 | 142 | 142 | 145 | 146 | 146 | 146 | 146 |
| rust-readme | 65 | 65 | 65 | 64 | 64 | 64 | 64 | 65 | 65 | 65 |
| clap-readme | 74 | 74 | 73 | 73 | 72 | 72 | 73 | 72 | 72 | 72 |
| tokio-changelog | 107 | 107 | 105 | 102 | 98 | 99 | 99 | 99 | 99 | 99 |
| rust-nll-rfc | 52 | 52 | 52 | 50 | 49 | 49 | 49 | 50 | 50 | 50 |
| awesome-rust-readme | 57 | 57 | 55 | 55 | 52 | 52 | 52 | 52 | 52 | 52 |
| commonmark-spec | 49 | 49 | 49 | 52 | 52 | 52 | 52 | 52 | 52 | 52 |
| light | 142 | 143 | 142 | 153 | 149 | 151 | 152 | 152 | 152 | 152 |
| stara | 480 | 485 | 483 | 514 | 490 | 499 | 502 | 499 | 499 | 499 |
| **geomean** | **89** | **89** | **89** | **92** | **90** | **91** | **91** | **91** | **91** | **91** |

### Cycles

For each revision, stage and workload, the median of three rounds. Each row is the geometric mean over the twelve workloads, and instructions per cycle is the ratio of the instruction and cycle means. The spread is, for each workload, the range of its three rounds' cycles over their median; the row gives the widest over the twelve. [`render_tables.py`](scripts/render_tables.py) renders these tables and the next from [`data/cycles.jsonl.gz`](data/cycles.jsonl.gz) and [`data/lines.json`](data/lines.json).

#### events: cycles per byte (geomean over 12 workloads), instructions per cycle, widest round spread

| | 10-25 | v0.1.0 | v0.1.4 | v0.2.0 | v0.3.0 | 12-19 | v0.4.0 | v0.5.0 | v0.6.0 | main |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| cycles/byte | 17.8 | 19.1 | 18.7 | 17.2 | 16.7 | 17.0 | 17.0 | 17.1 | 16.8 | 17.0 |
| instructions/cycle | 3.94 | 3.53 | 3.58 | 3.91 | 3.98 | 3.91 | 3.93 | 3.91 | 3.98 | 3.93 |
| spread | 63% | 56% | 59% | 61% | 62% | 63% | 60% | 63% | 53% | 61% |

#### document: cycles per byte (geomean over 12 workloads), instructions per cycle, widest round spread

| | 10-25 | v0.1.0 | v0.1.4 | v0.2.0 | v0.3.0 | 12-19 | v0.4.0 | v0.5.0 | v0.6.0 | main |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| cycles/byte | 32.2 | 32.7 | 33.7 | 31.2 | 34.7 | 34.7 | 31.3 | 31.3 | 31.0 | 30.9 |
| instructions/cycle | 3.45 | 3.46 | 3.34 | 3.63 | 3.75 | 3.77 | 3.63 | 3.63 | 3.67 | 3.67 |
| spread | 51% | 46% | 48% | 58% | 60% | 60% | 45% | 40% | 27% | 30% |

#### html: cycles per byte (geomean over 12 workloads), instructions per cycle, widest round spread

| | 10-25 | v0.1.0 | v0.1.4 | v0.2.0 | v0.3.0 | 12-19 | v0.4.0 | v0.5.0 | v0.6.0 | main |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| cycles/byte | 22.7 | 23.9 | 23.8 | 21.5 | 21.6 | 21.2 | 21.2 | 21.5 | 22.0 | 21.3 |
| instructions/cycle | 3.93 | 3.73 | 3.74 | 4.07 | 4.00 | 4.10 | 4.12 | 4.08 | 3.98 | 4.12 |
| spread | 68% | 61% | 69% | 70% | 78% | 80% | 77% | 75% | 47% | 76% |

mixed-1m html cycles/byte 10-25=23.3 v0.1.0=23.3 v0.1.4=23.1 v0.2.0=22.5 v0.3.0=24.2 12-19=22.5 v0.4.0=22.0 v0.5.0=22.7 v0.6.0=23.3 main=22.6
gfm-100k html cycles/byte 10-25=34.3 v0.1.0=37.4 v0.1.4=33.7 v0.2.0=31.9 v0.3.0=32.6 12-19=32.4 v0.4.0=32.8 v0.5.0=33.5 v0.6.0=33.9 main=32.7
readme html cycles/byte 10-25=9.0 v0.1.0=9.3 v0.1.4=9.0 v0.2.0=9.1 v0.3.0=9.3 12-19=8.7 v0.4.0=8.8 v0.5.0=8.9 v0.6.0=9.6 main=9.0
tokio-changelog html cycles/byte 10-25=31.0 v0.1.0=31.9 v0.1.4=31.6 v0.2.0=28.6 v0.3.0=29.4 12-19=27.8 v0.4.0=28.3 v0.5.0=28.8 v0.6.0=28.4 main=27.9

## Lines of `src`

| Lines of `src` (code) | 10-25 | v0.1.0 | v0.1.4 | v0.2.0 | v0.3.0 | 12-19 | v0.4.0 | v0.5.0 | v0.6.0 | main |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| parse | 5,133 | 5,101 | 5,502 | 6,409 | 7,254 | 7,494 | 7,509 | 7,597 | 7,608 | 7,608 |
| document | 1,252 | 1,234 | 1,234 | 5,961 | 6,702 | 7,244 | 7,530 | 7,541 | 6,598 | 6,598 |
| html | 990 | 1,036 | 1,036 | 1,039 | 1,208 | 1,396 | 1,396 | 1,399 | 1,399 | 1,399 |
| write | 2,319 | 2,185 | 2,304 | 3,526 | 7,411 | 8,172 | 8,396 | 8,682 | 8,684 | 8,683 |
| shared | 260 | 257 | 267 | 279 | 215 | 215 | 215 | 284 | 284 | 284 |
| normalize's call graph, within document (est.) | 0 | 0 | 0 | 3,565 | 3,941 | 4,425 | 4,664 | 4,675 | 4,088 | 4,088 |
| **total code** | **9,954** | **9,813** | **10,343** | **17,214** | **22,790** | **24,521** | **25,046** | **25,503** | **24,573** | **24,572** |
| total, all lines | 12,801 | 12,388 | 13,160 | 22,346 | 30,306 | 32,811 | 33,566 | 34,288 | 33,134 | 33,132 |
| tables excluded | 12,041 | 11,775 | 11,775 | 11,768 | 11,770 | 11,770 | 11,770 | 11,770 | 11,770 | 11,770 |

## Method

- **Builds:** each revision is a `git archive` export of `src/` and its manifests, with its own `Cargo.lock`. Each is built `--release --offline` in a fresh target directory, with the default release profile (as the comparison harness uses), `nice -n 19` and `CARGO_BUILD_JOBS=8` ([`build_rev.sh`](scripts/build_rev.sh)).
- **Driver:** one per revision, generated by [`gen_driver.py`](scripts/gen_driver.py). It looks at each revision's source for its API and runs one stage K times. The API details are the crate name, constructors that return `Result`, where `footnote` lives, and whether `Options::commonmark()` and `Document::normalize` exist.
- **Instruction counts:** `perf stat -e instructions:u` for K conversions minus none, divided by K, as [`count.sh`](../2026-12-19-markdown-output/count.sh) does ([`count_all.py`](scripts/count_all.py), [`bisect_count.py`](scripts/bisect_count.py)). K covers about 8 MB of input. Counts repeat to well under 1%.
- **Cycles:** `cycles:u` beside the instructions, for events, `Document::parse` and HTML ([`cycles.py`](scripts/cycles.py)). Three rounds in rotated order, one process at a time. The host was loaded (load average 10–19), so the rounds spread widely; their medians are compared.
- **Stages:**
  - events: `EventParser`, consuming every event;
  - `Document::parse`;
  - HTML: `to_html_with_options`;
  - `normalize`: parse and normalize, minus parse;
  - the writer: `to_markdown` after parse, minus parse, and after normalize, minus parse and normalize.
  - `Document::normalize` exists from #98, before v0.2.0. v0.1.0 and v0.1.4 have no normalize stage.
- **Configurations:**
  - *Fixed dialect,* the same work at every revision:
    - CommonMark is `Options::default()` before #127 and `Options::commonmark()` from it on;
    - GFM is `Options::gfm()` with footnotes off.
  - *Harness:* what `benches/comparison` ran at each revision: `Options::default()` for the CommonMark workloads, and `Options::gfm()` without footnotes for the GFM ones.
  - Both allow dangerous HTML and protocols, as the harness does.
- **Workloads:**
  - `benches/comparison`'s inputs from `prepare.py` and `prepare_real_documents.py`, and `light` and `stara` from the 2026-12-19 study's `attention.py`. Their hashes are recorded in [`data/inputs.json`](data/inputs.json), and the four generated ones match the 2026-10-23 study's.
  - CommonMark: readme, mixed-100k, mixed-1m, commonmark-spec, light, stara.
  - GFM: gfm-100k, rust-readme, clap-readme, tokio-changelog, rust-nll-rfc, awesome-rust-readme.
  - The per-PR runs use readme, mixed-100k, gfm-100k, tokio-changelog, commonmark-spec and light.
- **Lines** ([`lines.py`](scripts/lines.py)):
  - `src/**/*.rs`, without `util/unicode.rs` and `util/constant.rs` (about 11,800 lines of tables at every revision) and test modules;
  - "code" leaves out blank and comment lines;
  - each file is assigned to a stage by its path;
  - `normalize`'s share of the `Document` files is estimated from a name-based call graph, and includes helpers that edits share.
- **Same-host timing** ([`time_html.py`](scripts/time_html.py)):
  - the harness's own `bench` action: 200 ms of warmup, seven batches of about 150 ms, the median batch per process;
  - four engines in five rounds, in rotated and reversed order:
    - `b5b73356`'s own adapter, whose `commonmark` profile was CommonMark then;
    - `main`'s adapter at `21606c97`, after this study's `main`, with the profile fixed;
    - the same adapter as it was;
    - Inkmark;
  - every binary was built beforehand, and the load average was 0.75–4.16 while timing ([`data/timings.jsonl.gz`](data/timings.jsonl.gz)).

## Attributed regressions

Each step is one first-parent commit, a squash-merged PR, measured against the commit before it on the fixed dialect: the geometric mean of the ratio over the six per-PR workloads, and the largest single ratio. [`attribute.py`](scripts/attribute.py) writes every step of every stage to `data/steps.jsonl`, and [`data/attribution.txt`](data/attribution.txt) lists the largest. The chained steps match the tag tables:

| Stage | Change from 10-25 to `main` |
| --- | ---: |
| Events | ×0.96 |
| `Document::parse` | ×1.02 |
| HTML | ×0.99 |
| Writer, on a parsed tree | ×0.49 |
| Writer, on a normalized tree (from #98) | ×0.48 |
| `normalize` (from #98) | ×10.5 |

*Inherent* means the correctness the PR adds needs work of that order. *Accidental* means the cost comes from how it was built and could be cheaper; this is a judgement from the PR's diff and today's profile, not a measurement.

| # | PR | Stage | Size | Lines (stage) | Verdict |
| ---: | --- | --- | --- | ---: | --- |
| 1 | #117: normalize attention edges, block-edge breaks and adjacent code | `normalize` | ×1.96 (light ×2.27) | +460 | **Accidental cost of an inherent rule.** It added a walk over every phrasing node (`next_enclosed`), which runs on parsed trees too, where only attention changes. |
| 2 | #113: remove empty attention, unwrap nested strikethrough | `normalize` | ×1.61 (light ×1.68) | +111 | **Accidental**, as #117: one more walk for a shape only edits give. |
| 3 | #294: plan attention spelling by dynamic programming | writer | ×1.53 (mixed-100k ×2.09) | +1,302 | **Inherent planning, accidental implementation.** Choosing markers needs the context of the whole tree (#110, #111), but the plan was scored by trial writes. #424 (×0.34) and #444 (×0.70) removed the trial writes and took it back; the writer is now 0.49× its 10-25 cost. |
| 4 | #137: write every line ending in inline code and math as a space | `normalize` | ×1.28 (readme ×1.33) | +47 | **Mostly accidental:** a pass over every code value that a parsed tree already satisfies. |
| 5 | #126: remove unwritable task markers; escape line starts after an encoded soft break | writer | ×1.27 (tokio-changelog ×1.31) | +53 | **Accidental:** a check for a rare shape run on all text. #424's rule gating later covers this kind of cost. |
| 6 | #198: enforce one content model on every path | `normalize`, `Document::parse` | ×1.25 and ×1.06 | +403 document, +175 parser | **Accidental:** re-checking the parser's own output. The `Document::parse` part went with #465. |
| 7 | Validation on `Document::parse`: #398 (×1.067), #259 (×1.056), #269 (×1.050), #120 (×1.034), with #198 | `Document::parse` | steps multiplying to about ×1.30; the net change from 2026-10-25 to v0.3.0, its peak, is ×1.17, as other PRs moved it too | small | **Accidental, already fixed:** checking values the parser produces. #465 ("Trust a parsed document's values in release builds", ×0.865) moved them to debug builds. |
| 8 | #204: carry reference and footnote labels in their events | `normalize`, `Document::parse` | ×1.14 (tokio-changelog ×1.19) and ×1.02 | +138 document, +163 parser | **Mostly inherent:** labels are needed to write references. Normalizing them per reference could share the builder's work. |
| 9 | #167: blocks in a row in a tight list item | `normalize` | ×1.11 | +135 | **Accidental cost of an inherent rule:** its own walk (`join_tight_items`). |
| 10 | Six more `normalize` rules: #178 (×1.07), #124 (×1.07), #378 separators (×1.06), #278 (×1.06), #220 (×1.06), #147 (×1.05) | `normalize` | steps multiplying to about ×1.43 | | **Accidental cost of inherent rules:** each is a rule for edited trees with its own walk. |
| 11 | Writer escaping precision: #85 (×1.09), #491 (×1.07), #124 (×1.07), #434 (×1.05), #120 (×1.05), #282 (×1.03) | writer | steps multiplying to about ×1.41 | | **Mostly inherent:** escaping exactly where text would read as markup needs lookahead (later siblings for #491, literal autolinks for #85 and #120). These costs stay inside today's writer, after #424 and #444. |

What the list says about `normalize`:
- The twelve rule PRs in rows 1, 2, 4, 6, 8, 9 and 10 compound to ×9.1 of its ×10.5 growth.
- On `main`, `normalize_tree` runs about ten rules, each a full walk (`unwrap_links`, `unbind`, `settle_tasks`, `settle_places`, `settle_list_tables`, `remove_empty_paragraphs`, `normalize_subtree`, `join_tight_items`, `close_html_blocks`), and `normalize_pass` adds `write_values`.
- In the profile of parse and normalize on mixed-1m, `normalize`'s own functions are 37% of the instructions and the parser's are the rest. So `normalize` costs about as much as `Document::parse`, though on a parsed tree it changes nothing but attention.
- The rules are needed for edited trees. The cost of running them as separate walks over parsed trees is accidental. A single fused walk, or normalizing only what edits touched, is the redesign this points to.

HTML has no step above 1% either way, and no regression to attribute. The largest are #119 (+0.85%), #416 (+0.75%) and #488, an escaped pipe in table cells (+0.71%), and #98 (−0.96%). The largest improvement is #55 (−4.2% on events), before v0.1.0.

## HTML against Inkmark

### Timed on one host

Each time is the median of five round medians, in milliseconds per conversion, and each ratio is base-markdown's time over Inkmark's or over the 10-25 revision's. "`main`" is `main` at `21606c97`, with the CommonMark profile on `Options::commonmark()`; "old profile" is the same revision with the profile on `Options::default()`, as the 2026-12-19 study ran it. The geometric means leave out `light-plain` and `stara-plain`, which the 2026-12-19 study's HTML table left out too.

| Workload | 10-25 ms | `main` ms | `main`, old profile ms | Inkmark ms | 10-25 / Inkmark | `main` / Inkmark | Old profile / Inkmark | `main` / 10-25 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| readme | 0.0154 | 0.0142 | 0.0168 | 0.0156 | 0.99 | 0.91 | 1.08 | 0.92 |
| mixed-100k | 0.4100 | 0.4016 | 0.4379 | 0.4116 | 1.00 | 0.98 | 1.06 | 0.98 |
| mixed-1m | 4.6912 | 4.5456 | 4.8589 | 4.1864 | 1.12 | 1.09 | 1.16 | 0.97 |
| gfm-100k | 0.6380 | 0.6211 | 0.6249 | 0.6789 | 0.94 | 0.91 | 0.92 | 0.97 |
| rust-readme | 0.0093 | 0.0093 | 0.0092 | 0.0143 | 0.65 | 0.65 | 0.64 | 0.99 |
| clap-readme | 0.0057 | 0.0057 | 0.0058 | 0.0102 | 0.56 | 0.56 | 0.57 | 1.00 |
| tokio-changelog | 1.1708 | 1.0729 | 1.0704 | 1.2109 | 0.97 | 0.89 | 0.88 | 0.92 |
| rust-nll-rfc | 0.2282 | 0.2050 | 0.2102 | 0.2263 | 1.01 | 0.91 | 0.93 | 0.90 |
| awesome-rust-readme | 1.3539 | 1.1143 | 1.1563 | 1.4461 | 0.94 | 0.77 | 0.80 | 0.82 |
| commonmark-spec | 0.5251 | 0.4772 | 0.5452 | 0.4948 | 1.06 | 0.96 | 1.10 | 0.91 |
| light | 0.7989 | 0.7632 | 0.8047 | 0.9038 | 0.88 | 0.84 | 0.89 | 0.96 |
| light-plain | 0.4571 | 0.4219 | 0.4626 | 0.4825 | 0.95 | 0.87 | 0.96 | 0.92 |
| stara | 0.7878 | 0.7460 | 0.7804 | 0.9021 | 0.87 | 0.83 | 0.87 | 0.95 |
| stara-plain | 0.0081 | 0.0084 | 0.0083 | 0.0039 | 2.05 | 2.12 | 2.10 | 1.04 |
| **geomean**, without the plain forms | | | | | **0.90** | **0.85** | **0.89** | **0.94** |

- 10-25: round medians spread 7.0% at the median, 19.4% at most.
- `main`: round medians spread 3.2% at the median, 9.4% at most.
- `main`, old profile: round medians spread 3.0% at the median, 30.7% at most.
- Inkmark: round medians spread 5.3% at the median, 11.5% at most.
- Load average: 0.75 to 4.16.

- **The host and toolchain:** over the inline destination study's ten workloads, the 10-25 revision is 0.90× Inkmark's time on this host, where that study measured 0.76× on the M4 Pro. The two runs differ in machine (M4 Pro, Ryzen 9 9950X3D), system (macOS, Linux), Inkmark's native gem (arm64-darwin, x86_64-linux), rustc (1.99.1, 1.100.1) and Ruby (4.0.9, 4.0.5). Together they account for most of the ground that looked lost; this run does not separate them.
- **The code:** `main` takes 0.94× the 10-25 revision's time. It runs as many instructions per byte as then (above), so the gain is in instructions per cycle.
- **The profile:** the old one costs 5–18% on the CommonMark workloads (readme 1.08 against 0.91, commonmark-spec 1.10 against 0.96) and nothing measurable on the GFM ones.
- **Losses:**
  - mixed-1m is slower than Inkmark at both revisions.
  - `stara-plain` takes about 2× Inkmark's time at both, but at under 0.01 ms per conversion the ratio says little.

### The two dated studies

Before this run, the same comparison could only be inferred: an anchor's measured ratio, times base-markdown's HTML instructions at a revision over those at the anchor, with Inkmark's time held fixed. The anchors are the inline destination study (A: 2026-10-25, M4 Pro, `08836d8a`) and the Markdown output study (B: 2026-12-19, this host, `f6a36a4d`, the old profile).

Carried to 12-19 by instructions, A's ratios match B's within 4% on five workloads. B is 9–31% higher on the other five, where base-markdown's work did not change, which is what pointed to the host and toolchain. The timing above measures it: over A's ten workloads, the 10-25 revision itself is 0.90 here, against A's 0.76. [`inkmark.py`](scripts/inkmark.py) prints the inferred tables for every revision.

| Workload | A: 10-25, M4 Pro | A carried to 12-19 | B: 12-19, this host | B over carried A |
| --- | ---: | ---: | ---: | ---: |
| readme | 0.69 | 0.78 | 0.96 | 1.24 |
| mixed-100k | 0.95 | 1.05 | 1.01 | 0.96 |
| mixed-1m | 0.88 | 0.98 | 1.11 | 1.13 |
| gfm-100k | 0.86 | 0.86 | 0.88 | 1.02 |
| rust-readme | 0.59 | 0.58 | 0.60 | 1.03 |
| clap-readme | 0.51 | 0.50 | 0.54 | 1.09 |
| tokio-changelog | 0.93 | 0.85 | 0.87 | 1.02 |
| rust-nll-rfc | 0.73 | 0.70 | 0.87 | 1.25 |
| awesome-rust-readme | 0.65 | 0.60 | 0.78 | 1.31 |
| commonmark-spec | 0.96 | 1.02 | 1.06 | 1.04 |
| light | – | – | 0.87 | – |
| stara | – | – | 0.85 | – |

### Where HTML's lead over Inkmark went

1. **Not into base-markdown's code:** it does the same work per byte as at 10-25, and takes 0.94× the time on this host.
2. **Into the host and toolchain:** the 10-25 revision is 0.90× Inkmark's time here, against 0.76× on the M4 Pro under macOS, with other rustc, Ruby and Inkmark builds.
3. **Into the harness's CommonMark profile:** from #127 it ran GFM and more against Inkmark's CommonMark. That added 5–18% to base-markdown's time on those workloads, which is all of the 2026-12-19 study's losses but mixed-1m's.
4. **Before 10-25:** the 2026-10-23 study, on the M4 Pro, has base-markdown at 7.9× (readme), 10.5× (mixed-100k), 10.7× (mixed-1m) and 9.2× (gfm-100k) Inkmark's time. That gap closed in the two days before v0.1.0 and has not reopened.

## Follow-ups

- **The harness:** its `commonmark` profile now uses `Options::commonmark()`, in a separate change.
- **`normalize`:** the attribution points at running its rules as one walk, or only where edits changed the tree.
- **Tree building:** `Document::parse` is 1.3× event parsing even after `e669b3e2`.
- **Recording:** an instruction count of each stage per release would let a later history skip rebuilding 260 revisions.

## Reproduction

The scripts write into the directory above them, so work on a copy:

```sh
cp -r benches/comparison/measurements/2026-12-20-performance-history ~/history && cd ~/history
export BASE_MARKDOWN=/path/to/base-markdown   # a checkout with full history
```

- **The analysis, from the recorded data:** `gunzip -k data/*.gz`, then:
  - `python3 scripts/attribute.py` (it also writes `data/steps.jsonl`);
  - `python3 scripts/tables.py data/counts.jsonl fixed`, and `harness html`;
  - `python3 scripts/inkmark.py`;
  - `python3 scripts/render_tables.py`, for the Cycles and Lines tables;
  - `python3 scripts/timing_summary.py`.
- **The counts, from scratch:** `scripts/run.sh`.
  - It regenerates the inputs ([`prepare_inputs.sh`](scripts/prepare_inputs.sh), which downloads the six pinned real documents once and checks every SHA-256).
  - It exports and builds the 263 revisions, then counts, measures cycles and lines, and attributes.
  - It needs perf with user-space counting allowed, Python 3.11 or later and a Rust toolchain. It writes about 1.5 GB and takes about an hour and a half on 32 threads.
- **The timing:**
  1. Copy `benches/comparison` from a revision with the fixed profile to `timing-harness`.
  2. Copy `harness/data` from the count run into it, and install the gems there with `bundle config set --local path vendor/bundle` and `bundle install`.
  3. Build three adapters with `cargo build --release --locked`, and copy them to `timing-bin/`:
     - `comparison-now`, from that harness;
     - `comparison-now-oldprofile`, from the revision before the profile change;
     - `comparison-then`, from `b5b73356`'s own `benches/comparison`.
  4. Run `python3 scripts/time_html.py`, then `python3 scripts/timing_summary.py`.

## Files

- [`data/counts.jsonl.gz`](data/counts.jsonl.gz): every tag and anchor, workload, stage and configuration.
- [`data/counts-e669b3e2.jsonl.gz`](data/counts-e669b3e2.jsonl.gz): the postscript revision.
- [`data/fp-counts.jsonl.gz`](data/fp-counts.jsonl.gz): every PR, on the six per-PR workloads.
- [`data/attribution.txt`](data/attribution.txt): the largest steps per stage.
- [`data/cycles.jsonl.gz`](data/cycles.jsonl.gz), [`data/timings.jsonl.gz`](data/timings.jsonl.gz): the cycle counts and the same-host timing, every sample.
- [`data/lines.json`](data/lines.json), [`data/fp-lines.json`](data/fp-lines.json): lines per stage, per tag and per PR.
- [`data/inputs.json`](data/inputs.json), [`data/fp-all.txt`](data/fp-all.txt): the workloads' sizes and hashes, and the PRs in order.
- [`scripts/`](scripts/): everything above.
- The drivers, exports and inputs are not kept: `run.sh` regenerates them.
