# Release 0.7.0 against 0.6.0 and Inkmark

This measurement records, on 2026-12-21, for the 0.7.0 release:

- each stage's instructions at `main` (`a29072c4`, after #554) against v0.6.0 (`9e8453f1`), by the CI gate's own count;
- HTML conversion time at both, against Inkmark 0.2.1, on the [performance history](../2026-12-20-performance-history/readme.md)'s host by its method.

No library code changed for it.

## Summary

- **Instructions, since 0.6.0** ([`data/instructions.md`](data/instructions.md)):
  - `Document::parse` costs 27–29% fewer, mostly from building the tree from the parser's own events without checking each one in release builds (#523), and `normalize` 35–36% fewer, from folding its walks (#548, #549, #551).
  - Events, HTML and writing are within 0.6% of 0.6.0's, though the default preset now also reads every bracket shape as a reference, `ParseOptions::unbound_references` (#553).
- **HTML time against Inkmark,** as a geometric mean over the history's twelve workloads: 0.86 at v0.6.0 and 0.86 on `main`. `main` takes 1.00× v0.6.0's time, as its HTML instructions say it should.
- **`mixed-1m` misses the target of HTML at least as fast as Inkmark:** 1.04× Inkmark's time, and 1.03–1.10× in each of the five rounds. v0.6.0 is 1.05×. `mixed-100k`, the same document a tenth as long, is 0.96×, and `mixed-3m`, three times as long, 0.86×.
- **Why `mixed-1m`:** its time depends on what its process converted before ([`data/order-effect.md`](data/order-effect.md)).
  - It runs in one of two modes, about 3.9 ms and about 4.5 ms. In the slow one glibc's malloc maps the conversion's large buffers afresh each time, a few hundred thousand page faults a process; in the fast one it reuses heap it has already faulted in.
  - In the harness's set, `mixed-1m` comes after `readme`, and that process is in the slow mode. Converted alone, it was fast in ten of eleven runs, at 0.93× Inkmark's time. Fixing the mmap threshold puts every run in the slow mode. Inkmark's time does not change.
  - So the history's 1.09× and the 0.96× that `design/performance.md` gave after it, which it put down to the host, measured the two modes: the history ran the full set, and the 0.96× a set without `readme`. Neither was the host.
- **The only other loss** is the marker-free `stara-plain`, 2.31×, at under 0.01 ms per conversion.

## Conditions

- **Host:** the history's AMD Ryzen 9 9950X3D, two CCDs of eight cores with their own L3: CPUs 0–7 and their SMT siblings 16–23 on the V-Cache CCD (96 MiB), 8–15 and 24–31 on the other (32 MiB).
- **Other load:** two `miri` test processes of another project (`base-http-websocket-decoder`) ran throughout, each with one busy thread, so the load average was 2.00 when timing started, 2.00–3.56 around the timed processes, and 3.22 at the end.
- **Pinning:** every timed process, base-markdown's and Inkmark's Ruby alike, ran under `taskset -c 2-7`: six physical cores of the V-Cache CCD, one SMT thread each, the same for every engine. The two busy `miri` threads ran on CPUs 9, 11, 25 and 27, on the other CCD: of 57 samples over the run, none was on CPUs 2–7 or their siblings, one was on CPU 16 and one on CPU 13 ([`data/miri.txt`](data/miri.txt), [`miri_summary.py`](scripts/miri_summary.py)).
- **Spread:** the round medians spread 4.5% at the median and 7.7% at most for `main`, 2.7% and 5.9% for v0.6.0, and 1.5% and 5.9% for Inkmark, against the history's 3.2% and 9.4% for its `main` and 5.3% and 11.5% for Inkmark. The per-workload ratios of `main` to v0.6.0 (0.92–1.06, and 0.82 for `light-plain`) are within that spread; their instructions differ by under 0.3%.
- **Comparability:** the history timed unpinned, so its absolute times are not this run's; the ratios within each run compare.
- **Versions:** rustc 1.100.1, Ruby 4.0.5, Inkmark 0.2.1, as in the history.

## HTML against Inkmark

Each time is the median of five round medians, in milliseconds per conversion; each ratio is a base-markdown time over Inkmark's, or `main`'s over v0.6.0's. The geometric means are over the history's twelve workloads, without `mixed-3m` and the plain forms, as it took them.

| Workload | v0.6.0 ms | `main` ms | Inkmark ms | v0.6.0 / Inkmark | `main` / Inkmark | `main` / v0.6.0 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| readme | 0.0144 | 0.0152 | 0.0155 | 0.93 | 0.98 | 1.06 |
| mixed-100k | 0.3937 | 0.3964 | 0.4146 | 0.95 | 0.96 | 1.01 |
| mixed-1m | 4.4081 | 4.3718 | 4.2151 | 1.05 | 1.04 | 0.99 |
| mixed-3m | 12.4982 | 12.3975 | 14.4043 | 0.87 | 0.86 | 0.99 |
| gfm-100k | 0.6385 | 0.6276 | 0.6869 | 0.93 | 0.91 | 0.98 |
| rust-readme | 0.0095 | 0.0097 | 0.0144 | 0.66 | 0.67 | 1.02 |
| clap-readme | 0.0061 | 0.0060 | 0.0103 | 0.59 | 0.59 | 0.99 |
| tokio-changelog | 1.0796 | 1.1262 | 1.1991 | 0.90 | 0.94 | 1.04 |
| rust-nll-rfc | 0.2066 | 0.2082 | 0.2269 | 0.91 | 0.92 | 1.01 |
| awesome-rust-readme | 1.1885 | 1.1642 | 1.4451 | 0.82 | 0.81 | 0.98 |
| commonmark-spec | 0.4868 | 0.4875 | 0.4934 | 0.99 | 0.99 | 1.00 |
| light | 0.8489 | 0.7775 | 0.9175 | 0.93 | 0.85 | 0.92 |
| light-plain | 0.5277 | 0.4332 | 0.4840 | 1.09 | 0.89 | 0.82 |
| stara | 0.7302 | 0.7655 | 0.9241 | 0.79 | 0.83 | 1.05 |
| stara-plain | 0.0085 | 0.0085 | 0.0037 | 2.31 | 2.31 | 1.00 |
| **geomean**, the twelve without the plain forms | | | | **0.86** | **0.86** | **1.00** |

`mixed-1m`'s round medians, in milliseconds, `main` over Inkmark in each round:

| Round | v0.6.0 | `main` | Inkmark | `main` / Inkmark |
| ---: | ---: | ---: | ---: | ---: |
| 0 | 4.4096 | 4.4938 | 4.2151 | 1.066 |
| 1 | 4.4034 | 4.3718 | 4.2282 | 1.034 |
| 2 | 4.5665 | 4.3603 | 4.2156 | 1.034 |
| 3 | 4.4081 | 4.3685 | 4.1981 | 1.041 |
| 4 | 4.3331 | 4.6433 | 4.2082 | 1.103 |

## Instructions per stage

The CI gate, `cargo bake bench:instructions --base v0.6.0`, at `main`: each stage's user-space instructions under callgrind, summed over the workloads, and the geometric mean of each workload's change. `harness` runs the twelve workloads under their profiles in the comparison harness, and `default` runs them and `extensions` under `Options::default()` (`design/performance.md`, *Validation*). v0.6.0 has no `examples/instructions.rs`, so the gate counted it with `main`'s driver, which its library builds.

| Stage | Preset | v0.6.0 | `main` (`a29072c4`) | Change |
| --- | --- | --- | --- | --- |
| events | harness | 162171195 | 162771123 | +0.17% |
| events | default | 220655871 | 220650861 | +0.21% |
| parse | harness | 281751630 | 196429634 | −28.88% |
| parse | default | 364890132 | 261269982 | −27.32% |
| html | harness | 212752101 | 212042170 | −0.24% |
| html | default | 292797045 | 293086059 | +0.19% |
| normalize | harness | 323642802 | 203843764 | −34.98% |
| normalize | default | 383719980 | 240818110 | −36.23% |
| markdown | harness | 600410149 | 593562629 | +0.14% |
| markdown | default | 718846536 | 713113164 | +0.59% |

`parse` is `Document::parse`, `normalize` parse and normalize less parse, and `markdown` the write of a normalized tree, as the driver's stages are.

## Method

- **Builds:** v0.6.0 and `main` are `git archive` exports. Each is built `--release --locked` with the comparison harness's adapter at `main`, the same source for both, so the two differ only in the library. v0.6.0's own harness ran its CommonMark profile on `Options::default()`, which the history found costs 5–18% on those workloads.
- **Timing** ([`time_html.py`](scripts/time_html.py)): the history's method. Each process is the harness's own `bench` action, 200 ms of warmup and seven batches of about 150 ms, with the median batch reported. Three engines run in five rounds, in rotated and, every other round, reversed order, over the history's five sets and one of `mixed-3m`, with the CommonMark profile on `Options::commonmark()`. Every process is pinned, as above.
- **Workloads:** the history's twelve, checked against the SHA-256 it recorded, and `mixed-3m`, `prepare.py`'s `document(3_000_000)`: 3,000,330 bytes, SHA-256 `0745deca12ead3dc6a5f2b41613bc0fdb01b45d7f892f588b7bd5dab391e4478`.
- **Instructions:** the CI gate, run once with valgrind's callgrind.
- **`mixed-1m`'s modes:** the diagnostic runs of [`data/order-effect.md`](data/order-effect.md), after the timing, one process at a time.

## Follow-ups

- **`mixed-1m`'s slow mode** comes from how the library allocates its large buffers, whose cost glibc's malloc decides by its history. A conversion whose large buffers come from memory that stays mapped would take the fast mode's time in every process. Reserving more up front is no fix: in the investigation of `mixed-1m` before this release, it cost `mixed-100k` 23% through the same threshold.
- **The two modes** make one run's `mixed-1m` figure depend on its set. A process that converts one document per workload, or a reported page-fault count, would show which mode a figure is.

## Reproduction

```sh
cp -r benches/comparison/measurements/2026-12-21-release-0.7 ~/release && cd ~/release && gunzip -k data/*.gz
```

- **The tables, from the recorded data:** `python3 scripts/timing_summary.py data/timings.jsonl` and `python3 scripts/miri_summary.py data/miri.txt 2-7`.
- **The timing:**
  1. Copy `benches/comparison` at `main` to `timing-harness`, with the history's `data` from `prepare.py` and `prepare_real_documents.py`, and `data/bench-mixed-3m.json` of `mixed-3m` alone; install the gems there with `bundle config set --local path vendor/bundle` and `bundle install`.
  2. Build the harness's adapter, its `src` and manifests, against exports of v0.6.0 and `main`, with `cargo build --release --locked`, and copy the binaries to `timing-bin/comparison-v0.6.0` and `timing-bin/comparison-main`.
  3. Run `MIRI_LOG=data/miri.txt python3 scripts/time_html.py`, with `TIMING_CPUS` set to the cores to time on, then the summaries.
- **The instructions:** `cargo bake bench:instructions --base v0.6.0` at `main`, with valgrind on the path.

## Files

- [`data/timings.jsonl.gz`](data/timings.jsonl.gz): every timed process's result, with its round, cores and load average.
- [`data/miri.txt`](data/miri.txt): the CPU of each busy `miri` thread, sampled every five seconds while timing.
- [`data/instructions.md`](data/instructions.md): the gate's table.
- [`data/order-effect.md`](data/order-effect.md): the runs that show `mixed-1m`'s two modes.
- [`scripts/`](scripts/): the timing and the summaries.
