# Since 0.7.0

This measurement records, on 2026-12-25, `main` against the 0.7.0 release, as #581's baseline for its performance
pass: `d504e316`, v0.7.0, against `24e89ae1`, `main` with the changes since, of which these touch the stages measured:

- #578 takes the block the document ends in from where delivery climbs out of it, rather than walking every
  top-level block at the end, and #579 builds the table of a tree's definitions with each map sized once;
- #582 builds a parsed document without walking every node again afterwards;
- #591 unbinds references and unwraps links in links in the walk that removes, rather than in a walk of their own;
- #565, #566 and #568 change what the writer allocates and plans, as the
  [writer measurement](../2026-12-23-writer-allocations/readme.md) records, and #583–#587 fix how labels and link
  forms are read and written;
- #561 adds `Buffer`, which v0.7.0 does not have, so its warm conversions are reported beside `main`'s.

It measures each stage alone, `EventParser`, `Document::parse`, HTML, `normalize` and `to_markdown`, as the
instruction gate counts them, in instructions and in time, and HTML against Inkmark 0.2.1, alone and in the comparison
harness's sets, on the performance history's twelve workloads, `mixed-3m` and the gate's `extensions`.

## Summary

- **Every stage runs fewer instructions,** as geometric means over the twelve workloads, under each workload's profile
  in the comparison harness and under `Options::default()` ([`data/instructions.md`](data/instructions.md)):

  | Stage | Harness profiles | `Options::default()` |
  | --- | ---: | ---: |
  | events | −0.48% | −0.41% |
  | parse | −2.26% | −2.07% |
  | HTML | −0.11% | +0.04% |
  | `normalize` | −1.87% | −1.27% |
  | Markdown | −1.91% | −1.94% |

  Parse falls on every workload, 1.3–3.0%, from #582; `normalize` most on `tokio-changelog`, `rust-readme` and
  `awesome-rust-readme`, 3.5–4.0%, from #591; Markdown most on `stara`, 5.7%. Markdown fell 3.0% at `98714f40`; it
  counts 1.1% more since, where #586 and #587, the only changes to the writer after it, fixed what it reads. A warm
  `Buffer` runs 1.32% fewer instructions than `to_html_with_options` under the harness's profiles.
- **Parse takes 4.0% less time,** and `normalize` 2.6%, as geometric means of each stage alone, with glibc's allocator
  as it is; the other stages move by about 1% or less ([`data/timings.md`](data/timings.md)):

  | Stage | `main` / v0.7.0, default | Fixed threshold | Noise floor, default and fixed |
  | --- | ---: | ---: | ---: |
  | events | 0.991 | 0.998 | 1.000, 0.998 |
  | parse | 0.960 | 0.968 | 1.001, 1.002 |
  | HTML | 0.994 | 0.994 | 1.002, 1.001 |
  | `normalize` | 0.974 | 0.976 | 0.998, 1.001 |
  | Markdown | 0.989 | 0.988 | 1.001, 1.001 |

  Parse gains most where the arena outgrows the caches: `mixed-1m` takes 9.52 ms rather than 10.81 (0.880, and
  0.87–0.90 in each round), `mixed-3m` 0.910, as the walk #582 removed read a 15 MB arena that building had just
  evicted. Fixed, `mixed-1m` parses in 0.920 of the time.
- **HTML takes 0.77× Inkmark's time alone, and 0.83× in the harness's sets,** as geometric means over the twelve, with
  the allocator as it is; v0.7.0 takes 0.83× in the sets too, so HTML has not moved beyond 1% (`main` / v0.7.0 0.99 in
  the sets). A warm `Buffer` takes 0.73× alone and 0.78× in the sets; with the threshold fixed, 0.64× and 0.69×, where
  `to_html_with_options` takes 0.73× and 0.79×.
- **The target is still missed where glibc's slow mode is taken:** in the sets, `mixed-1m` takes 1.14× Inkmark's time
  after `readme`, as at the release, and 0.96× through a warm `Buffer`; alone it takes 0.97×. `mixed-100k` takes 1.18×
  alone, where its processes take 111,000 page faults, and 1.03× in the set. The others missed are by 3% or less
  (`commonmark-spec`, `light`, `stara`), and `stara-plain`, at under 0.02 ms a conversion. With the threshold fixed,
  the slow mode is every process's, and `mixed-1m` takes 0.86× alone and 1.17× in the set.

The instructions and the times agree in direction on every stage, and the times fall more than the instructions on
parse and `normalize`, the stages whose walks over the arena #582 and #591 removed: their L2 read misses on
`mixed-1m`, in callgrind's simulation of the instruction counts' host, fell 72% and 17%.

## Conditions

- **Timing host:** hana, as [`base-benchmark/hosts/hana.md`](https://github.com/base-rs/base-benchmark/blob/main/hosts/hana.md)
  describes it, an Intel Xeon E3-1240 v6 (4 cores, 8 threads, 8 MB L3), Arch Linux, Linux 7.2.14, `intel_pstate` with
  the `powersave` governor and turbo on, SMT on, no isolated CPUs ([`data/host.txt`](data/host.txt)). Every timed
  process ran under `taskset -c 2`, with its sibling, CPU 6, given nothing, and under the host lock,
  `( flock 9 && exec ... ) 9</tmp/base-benchmark-host.lock`, read-only, as hana's notes give it; no other session's
  run was going before or during it, as `pgrep` checked before the run and every five minutes.
- **Load:** the host is shared with light services. Before each group of processes, the run waited until the host's
  CPUs were busy less than one CPU over a second: 1 s at the median, at most 8 s. While a process ran, other processes
  used 0.015 of CPU 2 and CPU 6 at the median, at most 0.172. The load average before a process was 1.01 at the median,
  0.53–2.10, the run's own process among it. CPU 2 ran at 4,096 MHz at the median of samples taken every five seconds
  ([`data/frequency.txt.gz`](data/frequency.txt.gz)), which also caught it idle between processes.
- **Allocator modes:** "default" is glibc's malloc as it is; "fixed" sets
  `GLIBC_TUNABLES=glibc.malloc.mmap_threshold=131072`, which keeps the threshold from adapting, as the
  [buffer measurement](../2026-12-22-buffer/readme.md) does, so that every process maps its large buffers afresh.
- **Rounds:** ten, from 00:45 to 03:52, each in both modes ([`data/rounds.txt`](data/rounds.txt)). Within a round each group
  ran its variants one after another, in an order rotated each round and reversed every other round. Each time is the
  median of the ten rounds' times, each ratio the ratio of medians, with the range of the rounds' own ratios in
  `data/timings.md`. The noise floor is v0.7.0's driver against a byte-identical copy of itself, `v070b`.
- **Instruction counts:** on aiko, an AMD Ryzen 9 9950X3D, where callgrind's counts are deterministic for one
  toolchain and paths; both revisions' drivers counted in one run, from paths of the same length. v0.7.0's 135 counts
  are identical to a first count on 2026-12-24.
- **Versions:** rustc 1.100.1 and glibc 2.44 on aiko, where every binary was built; glibc 2.44, perf 7.3.1, Python
  3.14.9 and Ruby 4.0.5 on hana; valgrind 3.27.1; Inkmark 0.2.1, a precompiled `x86_64-linux` gem.

## Method

- **Workloads** ([`workloads.sh`](scripts/workloads.sh)): the thirteen that `cargo bake bench:workloads` gives, the
  performance history's twelve and `extensions`, and `mixed-3m`, the comparison harness's `document(3_000_000)`, as
  the release measurement has it, each checked against [`data/workloads.sha256`](data/workloads.sha256). Each runs under
  its profile in the comparison harness, `Options::commonmark()`, or `Options::gfm()` without footnotes, and
  `extensions` under `Options::default()`, with raw HTML and every protocol allowed. The geometric means are over the
  twelve, as the history took them. [`sets.py`](scripts/sets.py) writes the harness's six sets, as the release
  measurement timed them, and each workload alone.
- **Builds** ([`build.sh`](scripts/build.sh)): for each revision, from an export of it, the gate's driver,
  `examples/instructions.rs`, built in the library's package as the gate builds it; the stage driver,
  [`driver`](scripts/driver/src/main.rs), whose `time` mode is the harness's method, 200 ms of warmup and seven batches
  of about 150 ms, the median batch, of one stage on one workload, with what the stage needs made outside it; and the
  comparison harness's adapter at `main`, the same source for both, with
  [`harness-without-buffer.patch`](scripts/harness-without-buffer.patch) removing its `base-markdown-buffer` engine
  for v0.7.0. The only lockfile change is `base-markdown` 0.8.0 to 0.7.0 ([`data/revisions.txt`](data/revisions.txt)).
- **Instructions** ([`instructions.py`](scripts/instructions.py)): each stage under callgrind with
  `--toggle-collect=*::stage_NAME`, by the gate's driver, under the harness profile and under `default`, and the warm
  `Buffer` by the stage driver with `--toggle-collect=*::measured`: [`data/instructions.jsonl.gz`](data/instructions.jsonl.gz).
- **Timing** ([`time.py`](scripts/time.py)), copied to hana by [`setup.sh`](scripts/setup.sh): each stage alone, a
  process for each, for `v070`, `v070b` and `main`, and beside HTML `main`'s warm `Buffer` and Inkmark through the
  harness's Ruby adapter; and the harness's own `bench` action on its six sets, for `v070`, `main`, `main`'s
  `base-markdown-buffer` and Inkmark. Each process ran under `perf stat -e page-faults:u,task-clock:u`:
  [`data/timings.jsonl.gz`](data/timings.jsonl.gz), with the load around each.
  [`summary.py`](scripts/summary.py) makes `data/instructions.md` and `data/timings.md` from the raw lines.

To reproduce, with `WORK` a scratch directory, a checkout at `BASE_MARKDOWN`, the harness's Ruby bundle installed at
`BUNDLE`, and a timing host `HOST`:

```sh
cd benches/comparison/measurements/2026-12-25-since-0.7
scripts/workloads.sh $WORK/workloads
python3 -I scripts/sets.py $WORK/workloads $WORK/sets
BASE_MARKDOWN=$BASE_MARKDOWN WORK=$WORK HARNESS=24e89ae1 scripts/build.sh v070=d504e316 main=24e89ae1:buffer
python3 -I scripts/instructions.py $WORK/bin $WORK/workloads $WORK/instructions.jsonl v070 main
scripts/setup.sh $WORK $BUNDLE $HOST
ssh $HOST python3 -I base-markdown-perf/scripts/time.py '~/base-markdown-perf' 10
python3 -I scripts/summary.py $WORK/instructions.jsonl $WORK/timings.jsonl   # timings.jsonl copied back from HOST
```
