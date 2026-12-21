# usage: timing_summary.py [data/timings.jsonl]: the table of the same-host timing, the median of the five round medians
# per engine and workload, `main`'s time over Inkmark's and over v0.6.0's, and the spread of the round medians.
import json, statistics, collections, math, sys

rows = [json.loads(l) for l in open(sys.argv[1] if len(sys.argv) > 1 else "data/timings.jsonl")]
g = collections.defaultdict(list)
for r in rows:
    g[(r["label"], r["document"])].append(r["median_seconds"] * 1000)
W = ["readme", "mixed-100k", "mixed-1m", "mixed-3m", "gfm-100k", "rust-readme", "clap-readme", "tokio-changelog",
     "rust-nll-rfc", "awesome-rust-readme", "commonmark-spec", "light", "light-plain", "stara", "stara-plain"]
# The twelve workloads of the performance history, without the plain forms, as its geometric mean took them.
TWELVE = [w for w in W if w not in ("mixed-3m", "light-plain", "stara-plain")]
med = {k: statistics.median(v) for k, v in g.items()}
spread = {k: (max(v) - min(v)) / statistics.median(v) for k, v in g.items()}
print("| Workload | v0.6.0 ms | `main` ms | Inkmark ms | v0.6.0 / Inkmark | `main` / Inkmark | `main` / v0.6.0 |")
print("| --- | ---: | ---: | ---: | ---: | ---: | ---: |")
logs = collections.defaultdict(list)
for w in W:
    o, n, i = (med[(l, w)] for l in ["v0.6.0", "main", "inkmark"])
    if w in TWELVE:
        for k, v in [("old", o / i), ("now", n / i), ("no", n / o)]:
            logs[k].append(math.log(v))
    print(f"| {w} | {o:.4f} | {n:.4f} | {i:.4f} | {o / i:.2f} | {n / i:.2f} | {n / o:.2f} |")
gm = lambda k: math.exp(statistics.mean(logs[k]))
print(f"| **geomean**, the twelve without the plain forms | | | | **{gm('old'):.2f}** | **{gm('now'):.2f}**"
      f" | **{gm('no'):.2f}** |")
print()
NAMES = {"v0.6.0": "v0.6.0", "main": "`main`", "inkmark": "Inkmark"}
for l in ["v0.6.0", "main", "inkmark"]:
    s = [spread[(l, w)] for w in W]
    print(f"- {NAMES[l]}: round medians spread {statistics.median(s) * 100:.1f}% at the median, {max(s) * 100:.1f}% at most.")
print(f"- Load average: {min(r['load_before'][0] for r in rows):.2f} to {max(r['load_after'][0] for r in rows):.2f}.")
