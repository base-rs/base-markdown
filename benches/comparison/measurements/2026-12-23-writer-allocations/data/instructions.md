# Instructions

## By stage, by the gate

`cargo bake --locked bench:instructions --base 6b340030` at `2f773184`: each stage's instructions under callgrind, summed over the workloads, and the geometric mean of each workload's change, under each workload's profile in the comparison harness (`harness`) and under `Options::default()`. The `events`, `parse` and `html` stages' code did not change; their 0.10–0.16% is code generation moving, where `Builder::append` and `run` are inlined, as #566's review found.

| Stage | Preset | 6b340030 | Working tree | Change |
| --- | --- | --- | --- | --- |
| events | harness | 162456632 | 162777830 | +0.16% |
| events | default | 220214887 | 220600789 | +0.14% |
| parse | harness | 196172570 | 196493768 | +0.13% |
| parse | default | 260901394 | 261287296 | +0.12% |
| html | harness | 211800121 | 212121331 | +0.12% |
| html | default | 292752067 | 293137982 | +0.10% |
| normalize | harness | 203845392 | 203844011 | +0.00% |
| normalize | default | 240818162 | 240818435 | +0.00% |
| markdown | harness | 593926482 | 575863920 | -2.85% |
| markdown | default | 713833652 | 692629988 | -2.83% |

## By call, by the driver

Each call's instructions under callgrind, with `--toggle-collect` on the driver's `measured`, which holds the call alone, and the same per byte the call writes.

### `to_markdown`

| Workload | Before | After | Change | Before, per byte written | After, per byte written |
| --- | ---: | ---: | ---: | ---: | ---: |
| `clap-readme` | 255,537 | 248,638 | -2.7% | 140.0 | 136.2 |
| `rust-readme` | 482,809 | 471,770 | -2.3% | 145.6 | 142.3 |
| `readme` | 650,047 | 632,195 | -2.7% | 72.1 | 70.1 |
| `stara` | 67,395,558 | 62,754,562 | -6.9% | 1684.9 | 1568.9 |
| `rust-nll-rfc` | 12,124,900 | 11,843,261 | -2.3% | 144.9 | 141.5 |
| `gfm-100k` | 31,861,492 | 30,703,622 | -3.6% | 318.8 | 307.2 |
| `mixed-100k` | 27,922,267 | 27,026,098 | -3.2% | 280.7 | 271.7 |
| `tables` | 45,629,618 | 44,509,567 | -2.5% | 446.4 | 435.4 |
| `light` | 62,112,044 | 60,783,708 | -2.1% | 470.5 | 460.5 |
| `tokio-changelog` | 43,489,687 | 42,575,630 | -2.1% | 221.3 | 216.6 |
| `commonmark-spec` | 19,036,211 | 18,580,995 | -2.4% | 114.7 | 111.9 |
| `awesome-rust-readme` | 47,880,878 | 47,149,842 | -1.5% | 115.9 | 114.2 |
| `mixed-1m` | 276,331,272 | 268,537,494 | -2.8% | 278.5 | 270.6 |
| `mixed-3m` | 828,869,959 | 803,010,035 | -3.1% | 278.4 | 269.7 |

After over before, geometric mean: 0.9709 over the twelve, 0.9711 over the fourteen.

### `normalize_markdown`

| Workload | Before | After | Change | Before, per byte written | After, per byte written |
| --- | ---: | ---: | ---: | ---: | ---: |
| `clap-readme` | 464,582 | 458,672 | -1.3% | 254.6 | 251.3 |
| `rust-readme` | 850,662 | 839,035 | -1.4% | 256.6 | 253.1 |
| `readme` | 1,144,637 | 1,126,608 | -1.6% | 126.9 | 124.9 |
| `stara` | 105,454,790 | 101,493,780 | -3.8% | 2636.4 | 2537.3 |
| `rust-nll-rfc` | 21,191,692 | 20,907,007 | -1.3% | 253.7 | 250.3 |
| `gfm-100k` | 60,134,212 | 59,084,519 | -1.7% | 601.6 | 591.1 |
| `mixed-100k` | 49,519,937 | 48,685,231 | -1.7% | 497.8 | 489.4 |
| `tables` | 77,869,787 | 76,973,691 | -1.2% | 761.8 | 753.0 |
| `light` | 95,930,311 | 94,893,990 | -1.1% | 726.8 | 718.9 |
| `tokio-changelog` | 77,633,070 | 76,608,744 | -1.3% | 395.2 | 390.0 |
| `commonmark-spec` | 36,728,032 | 36,302,655 | -1.2% | 222.4 | 219.8 |
| `awesome-rust-readme` | 79,626,745 | 78,812,559 | -1.0% | 192.8 | 190.8 |
| `mixed-1m` | 485,880,863 | 478,304,210 | -1.6% | 489.6 | 482.0 |
| `mixed-3m` | 1,459,238,926 | 1,433,570,457 | -1.8% | 490.1 | 481.5 |

After over before, geometric mean: 0.9842 over the twelve, 0.9844 over the fourteen.
