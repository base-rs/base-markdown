# usage: render_tables.py [cycles|lines]: render the readme's Cycles tables from data/cycles.jsonl(.gz) and its
# Lines table from data/lines.json, from the study directory. Without an argument, both.
#
# Cycles: for each revision, stage and workload, the median of the three rounds' cycles per byte and instructions per
# byte. A row is the geometric mean over the twelve workloads; instructions per cycle is the ratio of those two
# means. The spread is, for each workload, the range of its three rounds' cycles over their median, and the row
# gives the widest over the twelve workloads.
import collections, gzip, json, math, os, statistics, sys

REVS = ["b5b73356", "v0.1.0", "v0.1.4", "v0.2.0", "v0.3.0", "f6a36a4d", "v0.4.0", "v0.5.0", "v0.6.0", "main-93adf610"]
LABEL = {"b5b73356": "10-25", "f6a36a4d": "12-19", "main-93adf610": "main"}
what = sys.argv[1:] or ["cycles", "lines"]


def head():
    return ("| | " + " | ".join(LABEL.get(r, r) for r in REVS) + " |\n| --- |" + " ---: |" * len(REVS))


if "cycles" in what:
    path = "data/cycles.jsonl" if os.path.exists("data/cycles.jsonl") else "data/cycles.jsonl.gz"
    lines = (gzip.open(path, "rt") if path.endswith(".gz") else open(path)).readlines()
    rows = [json.loads(l) for l in lines]
    g = collections.defaultdict(list)
    for r in rows:
        g[(r["rev"], r["workload"], r["stage"])].append(r)
    med = {}
    for k, v in g.items():
        cycles = statistics.median(x["cycles"] for x in v)
        med[k] = (cycles / v[0]["bytes"], statistics.median(x["instructions"] for x in v) / v[0]["bytes"],
                  (max(x["cycles"] for x in v) - min(x["cycles"] for x in v)) / cycles)
    W = sorted({k[1] for k in med})
    for st in ["events", "document", "html"]:
        print(f"#### {st}: cycles per byte (geomean over 12 workloads), instructions per cycle, widest round spread\n")
        print(head())
        gm = lambda f: [math.exp(statistics.mean(math.log(f(med[(r, w, st)])) for w in W)) for r in REVS]
        cycles, instructions = gm(lambda m: m[0]), gm(lambda m: m[1])
        print("| cycles/byte | " + " | ".join(f"{x:.1f}" for x in cycles) + " |")
        print("| instructions/cycle | " + " | ".join(f"{i / c:.2f}" for c, i in zip(cycles, instructions)) + " |")
        print("| spread | " + " | ".join(f"{max(med[(r, w, st)][2] for w in W) * 100:.0f}%" for r in REVS) + " |")
        print()

if "lines" in what:
    result = json.load(open("data/lines.json"))
    print("| Lines of `src` (code) | " + " | ".join(LABEL.get(r, r) for r in REVS) + " |")
    print("| --- |" + " ---: |" * len(REVS))
    for st in ["parse", "document", "html", "write", "shared"]:
        print(f"| {st} | " + " | ".join(f"{result[r]['code'].get(st, 0):,}" for r in REVS) + " |")
    print("| normalize's call graph, within document (est.) | "
          + " | ".join(f"{result[r]['normalize_reachable_code']:,}" for r in REVS) + " |")
    print("| **total code** | " + " | ".join(f"**{result[r]['total_code']:,}**" for r in REVS) + " |")
    print("| total, all lines | " + " | ".join(f"{result[r]['total_all']:,}" for r in REVS) + " |")
    print("| tables excluded | " + " | ".join(f"{result[r]['tables']:,}" for r in REVS) + " |")
