# `mixed-1m` and what its process converted before

Diagnostic runs after the timing, at the same load (2.7) with the same two miri processes on the other CCD, of `main`'s
adapter and Inkmark's through the harness's `bench` action, on sets of the `bench-commonmark` documents. Each line is
one process; the time is the median batch for `mixed-1m`, in milliseconds per conversion.

## The set's composition, pinned to CPU 2 (two runs each)

| Documents in the process, in order | `main` ms | Inkmark ms |
| --- | ---: | ---: |
| `mixed-1m` | 3.9028, 3.9816 | 4.2193, 4.2266 |
| `mixed-100k`, `mixed-1m` | 3.8951, 4.2227 | 4.1632, 4.1328 |
| `readme`, `mixed-1m` | 4.3774, 4.3545 | 4.1958, 4.2118 |
| `readme`, `mixed-100k`, `mixed-1m` (the harness's set) | 4.6292, 4.4093 | 4.2163, 4.1984 |

The harness's set on CPU 2 alone and on CPUs 2–7, `main` then Inkmark: 4.4436 and 4.1804, 4.4326 and 4.2101, 4.6243
and 4.2084, 4.6706 and 4.1885. One CPU or six makes no difference.

`mixed-1m` alone, by `perf stat -e cycles,task-clock`, on CPU 2 (V-Cache CCD) and CPU 12 (the other): `main` 4.0202 and
3.9436 ms at 5.30–5.31 GHz on CPU 2, 3.9747 and 4.0164 ms at 5.26 GHz on CPU 12; Inkmark 4.2612 and 4.2467 ms at
5.31–5.32 GHz, 4.3543 and 4.3260 ms at 5.27–5.28 GHz. The clock is the same on both CCDs.

## glibc's malloc

`main` on CPU 2, with `GLIBC_TUNABLES` unset (dynamic thresholds) or fixing the mmap threshold at its 128 KiB default,
which turns off its adjustment, and also the trim threshold; two runs each:

| Tunables | `mixed-1m` alone | harness's set |
| --- | ---: | ---: |
| unset | 3.9655, 4.4907 | 4.5863, 4.6511 |
| `glibc.malloc.mmap_threshold=131072` | 4.5401, 4.5658 | 4.6485, 4.6243 |
| also `glibc.malloc.trim_threshold=4294967295` | 4.5549, 4.6256 | 4.5516, 4.5491 |

And the page faults of the whole process, by `perf stat -e page-faults:u`, three runs each:

| Tunables | Set | `mixed-1m` ms | Page faults |
| --- | --- | ---: | ---: |
| unset | `mixed-1m` alone | 3.9198, 3.9075, 3.9400 | 3,286, 2,927, 2,927 |
| unset | harness's set | 4.4361, 4.5513, 4.6316 | 256,286, 255,745, 375,958 |
| mmap threshold fixed | `mixed-1m` alone | 4.6110, 4.6379, 4.6549 | 330,482, 330,483, 329,281 |
| mmap threshold fixed | harness's set | 4.6004, 4.5651, 4.5944 | 658,841, 658,721, 658,721 |

So `mixed-1m` runs in one of two modes: about 3.9 ms, where glibc serves each conversion's large buffers from heap it
has already faulted in, and about 4.5 ms, where it maps them afresh, a few hundred thousand page faults a process. With
the mmap threshold fixed every run is slow; with it dynamic, a process that converted `readme` first is slow, and one
that converted `mixed-1m` alone is fast in ten of the eleven runs above. Inkmark's time does not change.
