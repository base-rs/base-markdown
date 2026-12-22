"""usage: summary.py BEFORE AFTER RAW...: the tables of data/allocations.md, data/instructions.md and data/timings.md
from run.py's raw lines in the files RAW, gzipped or not, comparing revision AFTER with BEFORE, printed one after
another, each after a line `== NAME`.

Each time is the median of the rounds' times; each ratio is AFTER's median over BEFORE's, with the range of the
rounds' own ratios, each round's AFTER over the same round's BEFORE. The geometric means are over the performance
history's twelve workloads, without `tables` and `mixed-3m`, as it took them, and over all fourteen."""
import collections, gzip, json, math, statistics, sys

BEFORE, AFTER, *raws = sys.argv[1:]
records = [json.loads(line) for raw in raws for line in (gzip.open if raw.endswith(".gz") else open)(raw, "rt")]
EXTRA = {"tables", "mixed-3m"}
CALLS = ["to_markdown", "normalize_markdown"]
size = {r["workload"]: r["bytes_in"] for r in records if r["kind"] == "count"}
workloads = sorted(size, key=size.get)


def geomean(values):
    values = list(values)
    return math.exp(sum(map(math.log, values)) / len(values))


def means(ratio):
    """Geometric means of ratio(workload) over the twelve and over the fourteen."""
    twelve = geomean(ratio(w) for w in workloads if w not in EXTRA)
    return twelve, geomean(ratio(w) for w in workloads)


def change(after, before):
    return f"{100 * (after / before - 1):+.1f}%" if before else "—"


def number(value):
    return f"{value:,}"


def megabytes(value):
    return f"{value / 1e6:.2f}" if value >= 10_000 else f"{value / 1e6:.4f}"


count = {(r["revision"], r["workload"], r["call"]): r for r in records if r["kind"] == "count"}
instructions = {(r["revision"], r["workload"], r["call"]): r["instructions"] for r in records
                if r["kind"] == "instructions"}
times = collections.defaultdict(dict)
for r in records:
    if r["kind"] == "time":
        times[(r["workload"], r["call"], r["mode"])].setdefault(r["revision"], {})[r["round"]] = r

print("== allocations")
for call in CALLS:
    print(f"\n### `{call}`\n")
    print("| Workload | Bytes in | Allocations | Growths | Requested, MB | Peak heap, MB |")
    print("| --- | ---: | ---: | ---: | ---: | ---: |")
    for w in workloads:
        b, a = count[(BEFORE, w, call)], count[(AFTER, w, call)]
        assert b["bytes_out"] == a["bytes_out"], (w, call)
        cells = [f"{number(b[k])} → {number(a[k])}" for k in ["allocations", "growths"]]
        cells += [f"{megabytes(b[k])} → {megabytes(a[k])} ({change(a[k], b[k])})" for k in ["requested", "peak"]]
        print(f"| `{w}` | {number(b['bytes_in'])} | " + " | ".join(cells) + " |")
    for k in ["allocations", "requested", "peak"]:
        twelve, fourteen = means(lambda w: count[(AFTER, w, call)][k] / count[(BEFORE, w, call)][k])
        print(f"\n{k.capitalize()}, after over before, geometric mean: {twelve:.3f} over the twelve, "
              f"{fourteen:.3f} over the fourteen.", end="")
    print()

print("\n== instructions")
for call in CALLS:
    print(f"\n### `{call}`\n")
    print("| Workload | Before | After | Change | Before, per byte written | After, per byte written |")
    print("| --- | ---: | ---: | ---: | ---: | ---: |")
    for w in workloads:
        b, a = instructions[(BEFORE, w, call)], instructions[(AFTER, w, call)]
        out = count[(AFTER, w, call)]["bytes_out"]
        print(f"| `{w}` | {number(b)} | {number(a)} | {change(a, b)} | {b / out:.1f} | {a / out:.1f} |")
    twelve, fourteen = means(lambda w: instructions[(AFTER, w, call)] / instructions[(BEFORE, w, call)])
    print(f"\nAfter over before, geometric mean: {twelve:.4f} over the twelve, {fourteen:.4f} over the fourteen.")

print("\n== timings")
timed = [r for r in records if r["kind"] == "time"]
loads = [r["load"] for r in timed]
print(f"\n{len(loads)} timed processes; load average before each: median {statistics.median(loads):.2f}, "
      f"range {min(loads):.2f}–{max(loads):.2f}.")
if "other_cache" in timed[0]:
    waited = [r["waited"] for r in timed[::2]]
    print(f"Before each pair, waited for the cache's CPUs to be quiet: median {statistics.median(waited):.0f} s, "
          f"at most {max(waited):.0f} s. Other processes' work while a process ran, in CPUs on average: on CPU 2, "
          f"median {statistics.median(r['other_cpu'] for r in timed):.3f}, at most "
          f"{max(r['other_cpu'] for r in timed):.3f}; on the CPUs sharing its L3 cache, median "
          f"{statistics.median(r['other_cache'] for r in timed):.2f}, at most {max(r['other_cache'] for r in timed):.2f}.")
for call in CALLS:
    for mode in ["default", "fixed"]:
        print(f"\n### `{call}`, {mode}\n")
        print("| Workload | Before, ms | After, ms | After / before | Rounds' ratios | Faults, before | Faults, after |")
        print("| --- | ---: | ---: | ---: | ---: | ---: | ---: |")
        ratios = {}
        for w in workloads:
            runs = times[(w, call, mode)]
            b, a = runs[BEFORE], runs[AFTER]
            mb = statistics.median(r["ms"] for r in b.values())
            ma = statistics.median(r["ms"] for r in a.values())
            each = [a[k]["ms"] / b[k]["ms"] for k in sorted(b) if k in a]
            fb = statistics.median(r["faults"] for r in b.values())
            fa = statistics.median(r["faults"] for r in a.values())
            ratios[w] = ma / mb
            print(f"| `{w}` | {mb:.4f} | {ma:.4f} | {ma / mb:.3f} | {min(each):.3f}–{max(each):.3f} "
                  f"| {number(int(fb))} | {number(int(fa))} |")
        twelve, fourteen = means(ratios.get)
        print(f"\nAfter over before, geometric mean: {twelve:.3f} over the twelve, {fourteen:.3f} over the fourteen.")
