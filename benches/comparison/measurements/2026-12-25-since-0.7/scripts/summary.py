"""usage: summary.py INSTRUCTIONS TIMINGS: the tables of data/instructions.md and data/timings.md, from
instructions.py's and time.py's raw lines (gzipped or not), printed one after another, each after a line `== NAME`.

`v070` is v0.7.0, `main` today's `main`, `v070b` a byte-identical copy of `v070`'s driver, whose ratio to `v070` is the
noise floor. Each time is the median of the rounds' times; each ratio is the ratio of medians, with the range of the
rounds' own ratios, each round's over the same round's. The geometric means are over the performance history's twelve
workloads, without `mixed-3m`, `extensions` and the plain forms, as it took them."""
import collections, gzip, json, math, statistics, sys

TWELVE = ["readme", "mixed-100k", "mixed-1m", "gfm-100k", "rust-readme", "clap-readme", "tokio-changelog",
          "rust-nll-rfc", "awesome-rust-readme", "commonmark-spec", "light", "stara"]
ORDER = TWELVE[:3] + ["mixed-3m"] + TWELVE[3:] + ["extensions"]
SET_ORDER = TWELVE[:3] + ["mixed-3m"] + TWELVE[3:11] + ["light-plain", "stara", "stara-plain"]
STAGES = ["events", "parse", "html", "normalize", "markdown"]


def read(path):
    return [json.loads(line) for line in (gzip.open if path.endswith(".gz") else open)(path, "rt")]


def geomean(values):
    values = list(values)
    return math.exp(sum(map(math.log, values)) / len(values))


def change(ratio):
    return f"{100 * (ratio - 1):+.2f}%"


counts, timings = read(sys.argv[1]), read(sys.argv[2])

print("== instructions")
c = {(r["revision"], r["stage"], r["workload"], r["preset"]): r["instructions"] for r in counts}
profile = {w: p for (_, _, w, p) in c if p != "default"}
for preset in ["harness", "default"]:
    print(f"\n### Under {'each workload' + chr(39) + 's harness profile' if preset == 'harness' else '`default`'}\n")
    print("| Workload | " + " | ".join(STAGES) + " |")
    print("| --- |" + " ---: |" * len(STAGES))
    ratios = collections.defaultdict(dict)
    for w in ORDER:
        p = profile.get(w) if preset == "harness" else "default"
        if p is None or ("v070", "events", w, p) not in c:
            continue
        cells = []
        for s in STAGES:
            ratios[s][w] = c[("main", s, w, p)] / c[("v070", s, w, p)]
            cells.append(change(ratios[s][w]))
        print(f"| `{w}` | " + " | ".join(cells) + " |")
    print("| **geomean**, the twelve | " + " | ".join(
        f"**{change(geomean(ratios[s][w] for w in TWELVE if w in ratios[s]))}**" for s in STAGES) + " |")
print("\nEach cell is `main`'s instructions over v0.7.0's, less one, by the gate's driver. A warm `Buffer::to_html` at "
      "`main`, against `to_html_with_options` counted by the same driver, as a geometric mean over the twelve under their "
      f"profiles: {change(geomean(c[('main', 'buffer', w, profile[w])] / c[('main', 'driver-html', w, profile[w])] for w in TWELVE))}.")

print("\n== timings")
loads = [r["load"] for r in timings]
others = [r["other_cpu"] for r in timings]
waited = [r["waited"] for r in timings]
print(f"\n{len(timings)} results; load average before a process: median {statistics.median(loads):.2f}, "
      f"{min(loads):.2f}–{max(loads):.2f}. Other processes' work on CPU 2 and its sibling while a process ran, in CPUs: "
      f"median {statistics.median(others):.3f}, at most {max(others):.3f}. Waited for quiet before a group: median "
      f"{statistics.median(waited):.0f} s, at most {max(waited):.0f} s.")
stages = collections.defaultdict(dict)
for r in timings:
    if r["part"] == "stages":
        stages[(r["stage"], r["workload"], r["mode"])].setdefault(r["variant"], {})[r["round"]] = r


def ratio(runs, a, b):
    """The ratio of a's median time to b's, and the range of the rounds' own ratios."""
    ma, mb = (statistics.median(x["ms"] for x in runs[v].values()) for v in (a, b))
    each = [runs[a][k]["ms"] / runs[b][k]["ms"] for k in runs[b] if k in runs[a]]
    return ma / mb, min(each), max(each)


for mode in ["default", "fixed"]:
    print(f"\n### Each stage alone, {mode}: `main` / v0.7.0, and the noise floor, v0.7.0 / itself\n")
    print("| Workload | " + " | ".join(STAGES) + " |")
    print("| --- |" + " ---: |" * len(STAGES))
    means = collections.defaultdict(dict)
    for w in ORDER:
        cells = []
        for s in STAGES:
            runs = stages.get((s, w, mode))
            if not runs:
                cells.append("")
                continue
            r, low, high = ratio(runs, "main", "v070")
            means[s][w] = (r, ratio(runs, "v070b", "v070")[0])
            cells.append(f"{r:.3f} ({low:.2f}–{high:.2f})")
        print(f"| `{w}` | " + " | ".join(cells) + " |")
    print("| **geomean**, the twelve | " + " | ".join(
        f"**{geomean(means[s][w][0] for w in TWELVE):.3f}**" for s in STAGES) + " |")
    print("| noise floor, geomean | " + " | ".join(
        f"{geomean(means[s][w][1] for w in TWELVE):.3f}" for s in STAGES) + " |")
    print(f"\n### Each stage alone, {mode}: v0.7.0's and `main`'s times, in milliseconds, and page faults\n")
    print("| Workload | Stage | v0.7.0 ms | `main` ms | Faults, v0.7.0 | Faults, `main` |")
    print("| --- | --- | ---: | ---: | ---: | ---: |")
    for w in ORDER:
        for s in STAGES:
            runs = stages.get((s, w, mode))
            if runs:
                m = {v: statistics.median(x["ms"] for x in runs[v].values()) for v in ("v070", "main")}
                f = {v: int(statistics.median(x["faults"] for x in runs[v].values())) for v in ("v070", "main")}
                print(f"| `{w}` | {s} | {m['v070']:.4f} | {m['main']:.4f} | {f['v070']:,} | {f['main']:,} |")

for mode in ["default", "fixed"]:
    print(f"\n### HTML alone, {mode}: a process for each workload\n")
    print("| Workload | v0.7.0 ms | `main` ms | Buffer ms | Inkmark ms | `main` / Inkmark | Buffer / Inkmark "
          "| Buffer / `main` | Faults, `main` | Faults, buffer |")
    print("| --- |" + " ---: |" * 9)
    rows = {}
    for w in ORDER:
        runs = stages.get(("html", w, mode))
        if not runs:
            continue
        m = {v: statistics.median(x["ms"] for x in runs[v].values()) for v in runs}
        f = {v: int(statistics.median(x["faults"] for x in runs[v].values())) for v in runs}
        ink = m.get("inkmark")
        rows[w] = m
        cells = [f"{m['v070']:.4f}", f"{m['main']:.4f}", f"{m['buffer']:.4f}", f"{ink:.4f}" if ink else "",
                 f"{m['main'] / ink:.2f}" if ink else "", f"{m['buffer'] / ink:.2f}" if ink else "",
                 f"{m['buffer'] / m['main']:.2f}", f"{f['main']:,}", f"{f['buffer']:,}"]
        print(f"| `{w}` | " + " | ".join(cells) + " |")
    print(f"| **geomean**, the twelve | | | | | **{geomean(rows[w]['main'] / rows[w]['inkmark'] for w in TWELVE):.2f}** "
          f"| **{geomean(rows[w]['buffer'] / rows[w]['inkmark'] for w in TWELVE):.2f}** "
          f"| **{geomean(rows[w]['buffer'] / rows[w]['main'] for w in TWELVE):.2f}** | | |")

sets = collections.defaultdict(dict)
for r in timings:
    if r["part"] == "sets":
        sets[(r["document"], r["mode"])].setdefault(r["variant"], {})[r["round"]] = r
for mode in ["default", "fixed"]:
    print(f"\n### HTML in the harness's sets, {mode}, as the release measurement timed them\n")
    print("| Workload | v0.7.0 ms | `main` ms | Buffer ms | Inkmark ms | v0.7.0 / Inkmark | `main` / Inkmark "
          "| Buffer / Inkmark | `main` / v0.7.0 | Faults, `main` | Faults, buffer |")
    print("| --- |" + " ---: |" * 10)
    rows = {}
    for d in SET_ORDER:
        runs = sets.get((d, mode))
        if not runs:
            continue
        m = {v: statistics.median(x["ms"] for x in runs[v].values()) for v in runs}
        f = {v: int(statistics.median(x["faults"] for x in runs[v].values())) for v in runs}
        rows[d] = m
        print(f"| `{d}` | {m['v070']:.4f} | {m['main']:.4f} | {m['buffer']:.4f} | {m['inkmark']:.4f} "
              f"| {m['v070'] / m['inkmark']:.2f} | {m['main'] / m['inkmark']:.2f} | {m['buffer'] / m['inkmark']:.2f} "
              f"| {m['main'] / m['v070']:.2f} | {f['main']:,} | {f['buffer']:,} |")
    g = lambda a, b: geomean(rows[d][a] / rows[d][b] for d in TWELVE)
    print(f"| **geomean**, the twelve | | | | | **{g('v070', 'inkmark'):.2f}** | **{g('main', 'inkmark'):.2f}** "
          f"| **{g('buffer', 'inkmark'):.2f}** | **{g('main', 'v070'):.2f}** | | |")
    print("\nFaults are each process's, of every document in its set.")
