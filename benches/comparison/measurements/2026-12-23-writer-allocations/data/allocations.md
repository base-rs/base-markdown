# Allocations

Each call's allocations, growths (reallocations), bytes requested (each allocation's size and each reallocation's new size) and peak heap (the most bytes live during the call above those live at its start), by the counting build of the driver, for the third of three calls; `6b340030` → `2f773184`. A count is the same in every run.

### `to_markdown`

| Workload | Bytes in | Allocations | Growths | Requested, MB | Peak heap, MB |
| --- | ---: | ---: | ---: | ---: | ---: |
| `clap-readme` | 1,819 | 28 → 23 | 22 → 18 | 0.01 → 0.01 (-17.6%) | 0.0065 → 0.0065 (+0.4%) |
| `rust-readme` | 3,304 | 43 → 28 | 27 → 25 | 0.02 → 0.02 (-23.7%) | 0.0090 → 0.0091 (+1.7%) |
| `readme` | 9,019 | 24 → 22 | 33 → 27 | 0.06 → 0.05 (-14.4%) | 0.03 → 0.03 (+0.6%) |
| `stara` | 40,000 | 20,013 → 12 | 65 → 66 | 8.79 → 7.19 (-18.2%) | 3.67 → 3.71 (+1.1%) |
| `rust-nll-rfc` | 83,823 | 476 → 33 | 61 → 56 | 0.51 → 0.36 (-29.2%) | 0.18 → 0.18 (-2.1%) |
| `gfm-100k` | 100,130 | 4,493 → 554 | 43 → 33 | 1.07 → 0.52 (-51.2%) | 0.28 → 0.26 (-5.9%) |
| `mixed-100k` | 100,252 | 3,114 → 17 | 43 → 33 | 1.08 → 0.52 (-51.9%) | 0.27 → 0.26 (-4.6%) |
| `tables` | 102,220 | 12,012 → 14 | 24 → 25 | 1.11 → 0.48 (-56.5%) | 0.24 → 0.24 (-0.1%) |
| `light` | 132,000 | 14,010 → 12 | 32 → 34 | 2.09 → 0.76 (-63.8%) | 0.38 → 0.38 (-0.1%) |
| `tokio-changelog` | 195,299 | 61 → 50 | 56 → 45 | 1.37 → 0.81 (-40.6%) | 0.44 → 0.43 (-3.6%) |
| `commonmark-spec` | 204,857 | 388 → 38 | 80 → 74 | 1.09 → 0.91 (-16.4%) | 0.50 → 0.50 (+0.7%) |
| `awesome-rust-readme` | 412,502 | 51 → 26 | 62 → 53 | 1.68 → 1.39 (-17.6%) | 0.86 → 0.84 (-1.9%) |
| `mixed-1m` | 1,000,020 | 30,822 → 17 | 52 → 39 | 9.19 → 4.13 (-55.0%) | 2.19 → 2.07 (-5.5%) |
| `mixed-3m` | 3,000,330 | 92,370 → 17 | 57 → 42 | 30.77 → 13.50 (-56.1%) | 7.11 → 6.75 (-5.1%) |

Allocations, after over before, geometric mean: 0.050 over the twelve, 0.026 over the fourteen.
Requested, after over before, geometric mean: 0.642 over the twelve, 0.607 over the fourteen.
Peak, after over before, geometric mean: 0.984 over the twelve, 0.982 over the fourteen.

### `normalize_markdown`

| Workload | Bytes in | Allocations | Growths | Requested, MB | Peak heap, MB |
| --- | ---: | ---: | ---: | ---: | ---: |
| `clap-readme` | 1,819 | 56 → 51 | 41 → 37 | 0.07 → 0.06 (-3.4%) | 0.03 → 0.03 (+0.0%) |
| `rust-readme` | 3,304 | 115 → 100 | 58 → 56 | 0.11 → 0.10 (-4.5%) | 0.04 → 0.04 (+0.0%) |
| `readme` | 9,019 | 54 → 52 | 60 → 54 | 0.22 → 0.21 (-3.7%) | 0.09 → 0.09 (+0.2%) |
| `stara` | 40,000 | 20,023 → 22 | 106 → 107 | 24.55 → 22.95 (-6.5%) | 7.90 → 7.91 (+0.1%) |
| `rust-nll-rfc` | 83,823 | 2,762 → 2,319 | 162 → 157 | 1.86 → 1.71 (-8.0%) | 0.71 → 0.71 (-0.6%) |
| `gfm-100k` | 100,130 | 5,944 → 2,005 | 1,166 → 1,156 | 6.74 → 6.19 (-8.2%) | 2.82 → 2.82 (+0.0%) |
| `mixed-100k` | 100,252 | 4,421 → 1,324 | 861 → 851 | 6.05 → 5.49 (-9.2%) | 2.47 → 2.47 (+0.0%) |
| `tables` | 102,220 | 13,257 → 1,259 | 1,284 → 1,285 | 12.29 → 11.66 (-5.1%) | 5.63 → 5.63 (+0.0%) |
| `light` | 132,000 | 14,024 → 26 | 60 → 62 | 10.90 → 9.56 (-12.3%) | 4.57 → 4.57 (-0.0%) |
| `tokio-changelog` | 195,299 | 2,104 → 2,093 | 308 → 297 | 12.14 → 11.59 (-4.6%) | 5.16 → 5.16 (+0.0%) |
| `commonmark-spec` | 204,857 | 3,234 → 2,884 | 161 → 155 | 4.65 → 4.47 (-3.8%) | 1.83 → 1.83 (+0.0%) |
| `awesome-rust-readme` | 412,502 | 74 → 49 | 98 → 89 | 7.16 → 6.86 (-4.1%) | 2.95 → 2.94 (-0.5%) |
| `mixed-1m` | 1,000,020 | 43,674 → 12,869 | 7,809 → 7,796 | 50.25 → 45.19 (-10.1%) | 20.48 → 20.48 (+0.0%) |
| `mixed-3m` | 3,000,330 | 130,867 → 38,514 | 23,207 → 23,192 | 187.57 → 170.30 (-9.2%) | 78.01 → 78.01 (+0.0%) |

Allocations, after over before, geometric mean: 0.231 over the twelve, 0.220 over the fourteen.
Requested, after over before, geometric mean: 0.934 over the twelve, 0.933 over the fourteen.
Peak, after over before, geometric mean: 0.999 over the twelve, 0.999 over the fourteen.
