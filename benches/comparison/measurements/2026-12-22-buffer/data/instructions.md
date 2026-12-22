# Instructions

`cargo bake bench:instructions --base origin/main` (`0faf6de9`), on the working tree of this change, as the CI gate counts them: the instructions of each stage's function under callgrind, summed over the workloads, each preset gated alone.

| Stage | Preset | `main` | Working tree | Change |
| --- | --- | --- | --- | --- |
| events | harness | 162394755 | 162449899 | +0.09% |
| events | default | 220141038 | 220208195 | +0.07% |
| parse | harness | 196053266 | 196166577 | +0.10% |
| parse | default | 260760147 | 260896980 | +0.08% |
| html | harness | 211665802 | 211791817 | +0.10% |
| html | default | 292576236 | 292743819 | +0.09% |
| normalize | harness | 203845508 | 203845508 | +0.00% |
| normalize | default | 240818229 | 240818229 | +0.00% |
| markdown | harness | 593910343 | 593919063 | +0.00% |
| markdown | default | 713828660 | 713839428 | +0.00% |

## A warm buffer

The gate counts `to_html_with_options`, not a warm buffer. [`buffer_instructions.rs`](../scripts/buffer_instructions.rs) counts one conversion of each workload by `Buffer::to_html` on a buffer that has already converted it once, against one by `to_html_with_options`, under the workload's harness preset, each in its own `#[inline(never)]` stage under callgrind's `--toggle-collect`, as the gate counts:

| Workload | Preset | `to_html_with_options` | `Buffer::to_html`, warm | Change |
| --- | --- | ---: | ---: | ---: |
| awesome-rust-readme | gfm | 21,678,278 | 21,674,139 | -0.02% |
| clap-readme | gfm | 132,342 | 130,550 | -1.35% |
| commonmark-spec | cm | 9,893,856 | 9,611,591 | -2.85% |
| extensions | default | 64,664,340 | 64,583,427 | -0.13% |
| gfm-100k | gfm | 14,811,080 | 14,737,374 | -0.50% |
| light | cm | 18,630,163 | 18,559,805 | -0.38% |
| mixed-100k | cm | 9,663,345 | 9,622,296 | -0.42% |
| mixed-1m | cm | 97,174,318 | 95,715,084 | -1.50% |
| readme | cm | 348,345 | 344,151 | -1.20% |
| rust-nll-rfc | gfm | 4,178,201 | 4,136,770 | -0.99% |
| rust-readme | gfm | 214,839 | 212,244 | -1.21% |
| stara | cm | 19,600,826 | 19,585,068 | -0.08% |
| tokio-changelog | gfm | 20,226,934 | 19,598,930 | -3.10% |
| geometric mean | | | | -1.06% |
