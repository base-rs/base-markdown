# usage: timing_summary.py [data/timings.jsonl]: the table of the same-host timing, the median of the five round medians
# per engine and workload, each base-markdown revision's time over Inkmark's, and the spread of the round medians.
import json, statistics, collections, math, sys

rows = [json.loads(l) for l in open(sys.argv[1] if len(sys.argv) > 1 else "data/timings.jsonl")]
g = collections.defaultdict(list)
for r in rows:
    g[(r["label"], r["document"])].append(r["median_seconds"] * 1000)
W = ["readme", "mixed-100k", "mixed-1m", "gfm-100k", "rust-readme", "clap-readme", "tokio-changelog", "rust-nll-rfc",
     "awesome-rust-readme", "commonmark-spec", "light", "light-plain", "stara", "stara-plain"]
med = {k: statistics.median(v) for k, v in g.items()}
spread = {k: (max(v) - min(v)) / statistics.median(v) for k, v in g.items()}
print("| Workload | 10-25 ms | `main` ms | `main`, old profile ms | Inkmark ms | 10-25 / Inkmark | `main` / Inkmark |"
      " Old profile / Inkmark | `main` / 10-25 |")
print("| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |")
logs = collections.defaultdict(list)
for w in W:
    t, n, o, i = (med[(l, w)] for l in ["then", "now", "now-oldprofile", "inkmark"])
    if w not in ("light-plain", "stara-plain"):
        for k, v in [("then", t / i), ("now", n / i), ("old", o / i), ("nt", n / t)]:
            logs[k].append(math.log(v))
    print(f"| {w} | {t:.4f} | {n:.4f} | {o:.4f} | {i:.4f} | {t / i:.2f} | {n / i:.2f} | {o / i:.2f} | {n / t:.2f} |")
gm = lambda k: math.exp(statistics.mean(logs[k]))
print(f"| **geomean**, without the plain forms | | | | | **{gm('then'):.2f}** | **{gm('now'):.2f}** | **{gm('old'):.2f}**"
      f" | **{gm('nt'):.2f}** |")
print()
NAMES = {"then": "10-25", "now": "`main`", "now-oldprofile": "`main`, old profile", "inkmark": "Inkmark"}
for l in ["then", "now", "now-oldprofile", "inkmark"]:
    s = [spread[(l, w)] for w in W]
    print(f"- {NAMES[l]}: round medians spread {statistics.median(s) * 100:.1f}% at the median, {max(s) * 100:.1f}% at most.")
print(f"- Load average: {min(r['load_before'][0] for r in rows):.2f} to {max(r['load_after'][0] for r in rows):.2f}.")
