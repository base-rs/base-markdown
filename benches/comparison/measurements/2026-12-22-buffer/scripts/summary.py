"""usage: summary.py TIMINGS.jsonl.gz: the tables of the readme, from the raw results of time_buffer.py. Each time is the
median of the five round medians, in milliseconds per conversion; each fault count the median of the five processes'.
Geometric means are over the performance history's twelve workloads, without `mixed-3m` and the plain forms."""
import collections, gzip, json, math, statistics, sys

rows = [json.loads(line) for line in gzip.open(sys.argv[1], "rt")]
TWELVE = ["readme", "mixed-100k", "mixed-1m", "gfm-100k", "rust-readme", "clap-readme", "tokio-changelog",
          "rust-nll-rfc", "awesome-rust-readme", "commonmark-spec", "light", "stara"]
EXTRA = ["light-plain", "stara-plain", "mixed-3m"]
ALONE = ["readme", "mixed-100k", "mixed-1m", "gfm-100k", "tokio-changelog", "mixed-3m"]
times, faults = collections.defaultdict(list), collections.defaultdict(list)
for r in rows:
    key = (r["kind"], r["mode"], r["document"], r["label"])
    times[key].append(r["median_seconds"] * 1000)
    faults[key].append(r["faults"])
median = statistics.median


def geomean(values):
    return math.exp(sum(map(math.log, values)) / len(values))


loads = [r["load_before"][0] for r in rows]
print(f"{len(rows)} results; load average before each process: median {median(loads):.2f}, at most {max(loads):.2f}")
for kind, documents in [("set", TWELVE + EXTRA), ("alone", ALONE)]:
    for mode in ["default", "fixed"]:
        print(f"\n### {'In the harness sets' if kind == 'set' else 'Each document alone'}, {mode} allocator\n")
        print("| Workload | `main` ms | `to_html` ms | Buffer ms | Inkmark ms | `to_html` / Inkmark "
              "| Buffer / Inkmark | Buffer / `to_html` | `to_html` / `main` | Faults, `to_html` | Faults, buffer |")
        print("| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |")
        ratios = collections.defaultdict(list)
        for document in documents:
            m, b, c, i = (median(times[(kind, mode, document, label)])
                          for label in ["main", "branch", "buffer", "inkmark"])
            fb, fc = (int(median(faults[(kind, mode, document, label)])) for label in ["branch", "buffer"])
            if document in TWELVE or kind == "alone":
                for name, value in [("bi", b / i), ("ci", c / i), ("cb", c / b), ("bm", b / m)]:
                    ratios[name].append(value)
            print(f"| {document} | {m:.4f} | {b:.4f} | {c:.4f} | {i:.4f} | {b / i:.2f} | {c / i:.2f} | {c / b:.2f} "
                  f"| {b / m:.2f} | {fb:,} | {fc:,} |")
        scope = "twelve" if kind == "set" else "six"
        print(f"| geometric mean, {scope} | | | | | {geomean(ratios['bi']):.2f} | {geomean(ratios['ci']):.2f} "
              f"| {geomean(ratios['cb']):.2f} | {geomean(ratios['bm']):.2f} | | |")
