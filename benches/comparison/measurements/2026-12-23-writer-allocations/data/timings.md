# Timings

The harness's method, 200 ms of warmup and seven batches of about 150 ms, the median batch, in a process pinned to CPU 2, five rounds, each in both of glibc's allocator modes: `default`, malloc as it is, and `fixed`, `GLIBC_TUNABLES=glibc.malloc.mmap_threshold=131072`. Each time is the median of the five rounds; each ratio is `2f773184`'s over `6b340030`'s, with the range of the rounds' own ratios. Faults are the process's page faults, the median of the five.

560 timed processes; load average before each: median 4.67, range 1.79–22.17.
Before each pair, waited for the cache's CPUs to be quiet: median 2 s, at most 78 s. Other processes' work while a process ran, in CPUs on average: on CPU 2, median 0.000, at most 0.019; on the CPUs sharing its L3 cache, median 0.01, at most 12.68.

### `to_markdown`, default

| Workload | Before, ms | After, ms | After / before | Rounds' ratios | Faults, before | Faults, after |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `clap-readme` | 0.0128 | 0.0128 | 1.000 | 0.985–1.008 | 213 | 211 |
| `rust-readme` | 0.0248 | 0.0244 | 0.984 | 0.980–0.988 | 221 | 222 |
| `readme` | 0.0331 | 0.0336 | 1.015 | 1.009–1.028 | 225 | 226 |
| `stara` | 2.4831 | 2.3104 | 0.930 | 0.922–0.970 | 2,990 | 2,636 |
| `rust-nll-rfc` | 0.7525 | 0.7279 | 0.967 | 0.960–0.986 | 23,584 | 24,193 |
| `gfm-100k` | 1.6608 | 1.5689 | 0.945 | 0.942–0.947 | 937 | 949 |
| `mixed-100k` | 1.3924 | 1.3570 | 0.975 | 0.964–0.977 | 769 | 770 |
| `tables` | 2.0876 | 2.1011 | 1.006 | 1.003–1.021 | 1,229 | 1,225 |
| `light` | 2.8105 | 2.8029 | 0.997 | 0.994–1.001 | 38,461 | 38,378 |
| `tokio-changelog` | 2.3524 | 2.3107 | 0.982 | 0.972–0.990 | 1,014 | 1,013 |
| `commonmark-spec` | 1.1294 | 1.1140 | 0.986 | 0.986–1.000 | 708 | 685 |
| `awesome-rust-readme` | 3.1202 | 3.1067 | 0.996 | 0.974–1.011 | 1,041 | 1,025 |
| `mixed-1m` | 14.0292 | 13.5424 | 0.965 | 0.946–0.976 | 5,061 | 5,596 |
| `mixed-3m` | 42.1219 | 40.8928 | 0.971 | 0.782–0.979 | 16,489 | 16,263 |

After over before, geometric mean: 0.978 over the twelve, 0.980 over the fourteen.

### `to_markdown`, fixed

| Workload | Before, ms | After, ms | After / before | Rounds' ratios | Faults, before | Faults, after |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `clap-readme` | 0.0129 | 0.0128 | 0.992 | 0.992–1.333 | 214 | 210 |
| `rust-readme` | 0.0247 | 0.0243 | 0.984 | 0.972–0.992 | 220 | 222 |
| `readme` | 0.0330 | 0.0337 | 1.021 | 1.012–1.024 | 224 | 228 |
| `stara` | 2.8385 | 2.5589 | 0.901 | 0.892–0.920 | 404,613 | 328,648 |
| `rust-nll-rfc` | 0.7508 | 0.7308 | 0.973 | 0.966–1.193 | 35,218 | 36,263 |
| `gfm-100k` | 1.6939 | 1.6063 | 0.948 | 0.943–0.955 | 38,695 | 49,316 |
| `mixed-100k` | 1.4242 | 1.3771 | 0.967 | 0.951–0.972 | 37,813 | 39,036 |
| `tables` | 2.1151 | 2.1229 | 1.004 | 0.997–1.014 | 29,875 | 31,365 |
| `light` | 2.8018 | 2.8045 | 1.001 | 0.987–1.006 | 38,068 | 38,501 |
| `tokio-changelog` | 2.4080 | 2.3767 | 0.987 | 0.630–1.000 | 45,747 | 41,307 |
| `commonmark-spec` | 1.1841 | 1.1671 | 0.986 | 0.925–0.993 | 87,452 | 88,714 |
| `awesome-rust-readme` | 3.2210 | 3.1980 | 0.993 | 0.987–1.010 | 69,917 | 72,803 |
| `mixed-1m` | 14.4411 | 13.8000 | 0.956 | 0.927–0.965 | 60,256 | 45,063 |
| `mixed-3m` | 42.9956 | 41.1538 | 0.957 | 0.953–0.967 | 79,536 | 52,457 |

After over before, geometric mean: 0.975 over the twelve, 0.976 over the fourteen.

### `normalize_markdown`, default

| Workload | Before, ms | After, ms | After / before | Rounds' ratios | Faults, before | Faults, after |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `clap-readme` | 0.0223 | 0.0222 | 0.996 | 0.987–1.005 | 225 | 221 |
| `rust-readme` | 0.0420 | 0.0408 | 0.971 | 0.957–0.993 | 236 | 237 |
| `readme` | 0.0550 | 0.0557 | 1.013 | 0.701–1.018 | 252 | 254 |
| `stara` | 4.8175 | 5.1003 | 1.059 | 1.036–1.063 | 344,315 | 466,855 |
| `rust-nll-rfc` | 1.3526 | 1.3474 | 0.996 | 0.987–1.006 | 991 | 971 |
| `gfm-100k` | 2.8381 | 2.8302 | 0.997 | 0.988–1.026 | 2,331 | 2,328 |
| `mixed-100k` | 2.3144 | 2.3107 | 0.998 | 0.994–1.006 | 1,740 | 1,782 |
| `tables` | 3.4151 | 3.4992 | 1.025 | 1.013–1.029 | 3,220 | 3,221 |
| `light` | 4.2448 | 4.3146 | 1.016 | 1.011–1.039 | 3,103 | 3,105 |
| `tokio-changelog` | 4.4601 | 4.3606 | 0.978 | 0.956–1.050 | 2,706 | 2,656 |
| `commonmark-spec` | 2.3731 | 2.3720 | 1.000 | 0.996–1.371 | 193,004 | 200,347 |
| `awesome-rust-readme` | 4.9057 | 4.9035 | 1.000 | 0.984–1.008 | 2,283 | 2,231 |
| `mixed-1m` | 23.6108 | 23.6807 | 1.003 | 0.994–1.009 | 13,344 | 13,349 |
| `mixed-3m` | 80.9926 | 80.8868 | 0.999 | 0.983–1.080 | 285,395 | 284,633 |

After over before, geometric mean: 1.002 over the twelve, 1.003 over the fourteen.

### `normalize_markdown`, fixed

| Workload | Before, ms | After, ms | After / before | Rounds' ratios | Faults, before | Faults, after |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `clap-readme` | 0.0221 | 0.0223 | 1.009 | 0.991–1.018 | 224 | 223 |
| `rust-readme` | 0.0416 | 0.0406 | 0.976 | 0.969–0.990 | 237 | 237 |
| `readme` | 0.0555 | 0.0557 | 1.004 | 1.002–1.014 | 251 | 256 |
| `stara` | 5.3155 | 5.1586 | 0.970 | 0.961–0.978 | 631,113 | 589,720 |
| `rust-nll-rfc` | 1.4503 | 1.4398 | 0.993 | 0.986–1.001 | 153,141 | 149,555 |
| `gfm-100k` | 3.2028 | 3.1687 | 0.989 | 0.985–0.996 | 266,491 | 268,162 |
| `mixed-100k` | 2.5849 | 2.5488 | 0.986 | 0.970–0.995 | 251,025 | 240,032 |
| `tables` | 3.9052 | 3.9762 | 1.018 | 1.014–1.066 | 320,133 | 311,845 |
| `light` | 4.6787 | 4.7498 | 1.015 | 1.003–1.019 | 276,147 | 271,656 |
| `tokio-changelog` | 4.7958 | 4.6473 | 0.969 | 0.961–1.009 | 209,658 | 204,750 |
| `commonmark-spec` | 2.4269 | 2.4031 | 0.990 | 0.965–0.991 | 227,261 | 208,670 |
| `awesome-rust-readme` | 5.2708 | 5.2964 | 1.005 | 0.994–1.010 | 200,342 | 202,101 |
| `mixed-1m` | 26.4016 | 26.2792 | 0.995 | 0.979–1.006 | 269,334 | 258,353 |
| `mixed-3m` | 80.7279 | 79.8943 | 0.990 | 0.969–0.996 | 284,508 | 270,151 |

After over before, geometric mean: 0.992 over the twelve, 0.993 over the fourteen.
