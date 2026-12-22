# The writer's allocations

This measurement records, on 2026-12-23, the writer before and after two changes to what it allocates in each call,
on the [release measurement](../2026-12-21-release-0.7/readme.md)'s host:

- #565 keeps one scratch for attention's planning across a write's scopes, where each scope allocated its own, and
  records attention's runs only where they are checked;
- #566 finds the nodes that hold an HTML block in one forward walk, where each write copied its subtree's ids and
  built two tables of every node.

It compares `6b340030`, `main` before them, with `2f773184`, `main` after them, which holds them and nothing else, on
two calls: `to_markdown` on a document already parsed and normalized, the writer alone, as the gate's `markdown` stage
writes it, and `normalize_markdown`, which parses, normalizes and writes a string. Neither change alters what is
written; both were byte-identical on every gate corpus.

## Summary

- **`to_markdown` allocates 0.050× as often** over the twelve workloads of the performance history, as a geometric
  mean, and requests 0.64× the bytes ([`data/allocations.md`](data/allocations.md)). Allocations were in proportion
  to the attention in a document, and now are nearly constant: `mixed-1m` makes 17 rather than 30,822, `mixed-3m` 17
  rather than 92,370, `tables` 14 rather than 12,012 and `stara` 12 rather than 20,013. `gfm-100k` keeps 554, 537 of them
  of 8 bytes, in `phrasing_in` and in `State::enter` around its links, which neither change touched. The bytes requested fall most where the subtree's copy and tables were large: `mixed-1m`
  4.13 MB rather than 9.19 MB, `mixed-3m` 13.50 rather than 30.77.
- **Peak heap barely moves:** 0.98× over the twelve, as the output and the document's own buffers set it. It falls up
  to 5.9% on the large documents, `mixed-1m` 2.07 MB rather than 2.19, and rises 0.4–1.7% on five, `rust-readme` the
  most, where the scratch, kept for the write, outlives a scope's.
- **`to_markdown` runs 2.9% fewer instructions** over the twelve, 1.5% (`awesome-rust-readme`) to 6.9% (`stara`)
  fewer on each workload ([`data/instructions.md`](data/instructions.md)). The gate counts the same: its `markdown`
  stage 2.85% fewer under the harness's profiles and 2.83% under `Options::default()`, and no other stage moves more
  than 0.16%.
- **`to_markdown` takes 2.2% less time** over the twelve with glibc's allocator as it is, and 2.5% less with its mmap
  threshold fixed ([`data/timings.md`](data/timings.md)). `mixed-1m` takes 13.54 ms rather than 14.03 (−3.5%), 13.80
  rather than 14.44 fixed (−4.4%); `mixed-3m` −2.9% and −4.3%, `stara` −7.0% and −9.9%, `gfm-100k` −5.5% and −5.2%.
  `readme` is slower in every round, by 1.5% and 2.1%, about half a microsecond, and `tables` by 0.6% and 0.4%,
  which is within its spread in the second mode.
- **`normalize_markdown` allocates 0.23× as often** over the twelve, the parser's allocations being most of what is
  left, as `mixed-1m`'s 12,869, and runs 1.6% fewer instructions, 1.0–3.8% on each workload. Its time does not
  change beyond the spread: 1.002× with the allocator as it is and 0.992× fixed. `stara` is 5.9% slower in the first
  mode, where its processes take 467,000 page faults rather than 344,000, and 3.0% faster in the second; `tables` and
  `light` are 1.5–2.5% slower in both, though they run 1.1–1.2% fewer instructions.

Most of what is saved is not the allocator's calls. The allocation map, which preceded the changes, bounded what
any change to allocation alone could save, by timing the writer with a bump allocator, at 0.6% of `mixed-1m`'s time
and 2.1% of `tables`', 2.6–3.1% where glibc maps the buffers afresh. `mixed-1m` saves 3.5%, more than that bound, as
the changes removed work along with the allocations: the levels collected for each run, the runs recorded and never
checked, the subtree copied and walked twice. `tables`, where the allocations were mostly attention's small vectors
in each cell, saves 2.5% of its instructions and none of its time.

The timings in #565's and #566's descriptions, measured with the allocation map's driver, gave `tables` 4.6% and
2.9% faster, and 9.0% with both, where this driver gives it 0.6% slower; on `mixed-1m` the two drivers agree. Their
processes differed in their options (`ParseOptions::gfm()` with footnotes, against the gate's profile without them),
which do not account for it when tried alone, and in the 1 GiB bump arena the map's driver allocates, which was not
tried; on a call of 2 ms, two builds of the same code differ by about as much. The instruction counts, 2.5% fewer, are what holds.

## Conditions

- **Host and pinning:** the AMD Ryzen 9 9950X3D of the release measurement. Every timed process ran under
  `taskset -c 2`, on the V-Cache CCD, whose L3 cache CPUs 0–7 and 16–23 share.
- **Load:** the host was shared with other work, which no setting kept off the CCD, so the run measured it. Before
  each pair of processes, the run waited for the CCD's CPUs to be busy less than half a CPU over two seconds: 2 s at
  the median, at most 78 s. While a process ran, other processes used at most 0.019 of CPU 2, and on the CCD's CPUs
  0.01 of a CPU at the median and up to 12.7 in bursts that began during a run. 64 of the 280 pairs had a burst of
  more than half a CPU; without them, no geometric mean of a call and mode moves by more than 0.001. The load average
  before a process was 4.67 at the median, 1.79–22.17.
- **A first run, discarded:** timed without the wait, at a load average of 3.6–24 before a process, some rounds' ratios
  ranged 0.58–1.77. Its raw lines are kept, in [`data/timings-loaded.jsonl.gz`](data/timings-loaded.jsonl.gz), but no
  figure here uses them. Its counts and instructions, which load does not change, are those reported.
- **Allocator modes:** "default" is glibc's malloc as it is; "fixed" sets
  `GLIBC_TUNABLES=glibc.malloc.mmap_threshold=131072`, which keeps the threshold from adapting, as the
  [buffer measurement](../2026-12-22-buffer/readme.md) does. With the allocator as it is, `to_markdown`'s processes take a few
  hundred to a few thousand page faults, and `light`, `rust-nll-rfc` and `mixed-3m` 16,000–38,000; fixed, those on
  documents from 80 KB take 30,000–90,000, and `stara` 330,000–400,000. `normalize_markdown`'s on documents from 80 KB
  take about 150,000–630,000 fixed.
- **Rounds:** five, each in both modes, the two revisions one after the other for each workload and call, in an order
  reversed every other round. Each time is the median of the five rounds' times.
- **Versions:** rustc 1.100.1, glibc 2.44, valgrind 3.27.1, perf 7.3.8, Python 3.14.10.

## Method

- **Workloads** ([`workloads.sh`](scripts/workloads.sh)): the performance history's twelve, by
  `benches/comparison/workloads.py`, which checks them against the SHA-256 it recorded; `tables`, about 100 KB of GFM
  tables with attention, code, links and escaped pipes in their cells, the allocation map's workload, by
  [`tables.py`](scripts/tables.py); and `mixed-3m`, the comparison harness's `document(3_000_000)`, as the release
  measurement has it. Each runs under its profile in the comparison harness: `Options::commonmark()`, or
  `Options::gfm()` without footnotes, with raw HTML and every protocol allowed, as the gate's driver,
  `examples/instructions.rs`, has them. The geometric means are over the twelve, as the history took them;
  [`summary.py`](scripts/summary.py) gives those over all fourteen too.
- **Driver** ([`driver`](scripts/driver/src/main.rs)): one call on one workload, measured one way. Its `count` mode,
  in a build with a counting global allocator, counts the third of three calls; its `time` mode is the harness's
  method, 200 ms of warmup and seven batches of about 150 ms, the median batch; its `once` mode makes one call, for
  callgrind's `--toggle-collect` on the function that holds it. [`build.sh`](scripts/build.sh) builds it, with and
  without the counting allocator, against an export of each revision.
- **Run** ([`run.py`](scripts/run.py)): the counts and the instructions, then the timing, under
  `perf stat -e page-faults:u,task-clock:u` for each process's faults and its own CPU time, which the work of other
  processes on the CPUs is reckoned against. The raw lines are [`data/counts.jsonl.gz`](data/counts.jsonl.gz) and
  [`data/timings.jsonl.gz`](data/timings.jsonl.gz), with the load around each process; `summary.py` makes the tables
  of `data/` from them.
- **The gate's counts** are `cargo bake --locked bench:instructions --base 6b340030`, run at `2f773184`.

To reproduce, with `WORK` a scratch directory and a checkout at `BASE_MARKDOWN`:

```sh
cd benches/comparison/measurements/2026-12-23-writer-allocations
BASE_MARKDOWN=$PWD/../../../.. WORK=$WORK scripts/build.sh before=6b340030 after=2f773184
scripts/workloads.sh $WORK/workloads
python3 -I scripts/run.py $WORK/bin $WORK/workloads $WORK/raw.jsonl before after
python3 -I scripts/summary.py before after $WORK/raw.jsonl
```
