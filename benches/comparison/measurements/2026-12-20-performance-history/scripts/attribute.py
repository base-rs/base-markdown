# usage: BASE_MARKDOWN=<checkout> attribute.py: for each first-parent commit after b5b73356, the change in instructions per byte from the commit
# before it, per stage (geomean over the bisection workloads, and the largest single-workload change), with its PR
# subject and change in code lines. Prints the largest regressions and improvements per stage, and writes
# data/steps.jsonl.
import json, math, subprocess, collections, pathlib, os

H = pathlib.Path(__file__).resolve().parent.parent
REPO = os.environ["BASE_MARKDOWN"]
fp = [l.strip() for l in open(H / "data/fp-all.txt")]
revs = ["c-b5b73356"] + ["c-" + c for c in fp]
rows = [json.loads(l) for l in open(H / "data/fp-counts.jsonl")]
base_rows = [json.loads(l) for l in open(H / "data/counts.jsonl")]
c = {}
size = {}
for r in rows:
    if "instructions" in r:
        c[(r["rev"], r["workload"], r["stage"])] = r["instructions"]
        size[r["workload"]] = r["bytes"]
# b5b73356 itself comes from the tag run.
for r in base_rows:
    if r["rev"] == "b5b73356" and not r["config"].startswith("h") and r["workload"] in size:
        c[("c-b5b73356", r["workload"], r["stage"])] = r["instructions"]
lines = json.load(open(H / "data/fp-lines.json"))
WORK = sorted(size)


def stage(rev, w, name):
    g = lambda s: c.get((rev, w, s))
    if name in ("events", "document", "html"):
        return g(name)
    pairs = {"normalize": ("normalize", "document"), "write": ("markdown", "document"),
             "write-normalized": ("markdown-normalized", "normalize")}
    a, b = (g(x) for x in pairs[name])
    return None if a is None or b is None else a - b


def subject(rev):
    return subprocess.run(["git", "-C", REPO, "log", "-1", "--format=%s", rev[2:]], capture_output=True, text=True).stdout.strip()


STAGES = ["events", "document", "html", "normalize", "write", "write-normalized"]
steps = []
for prev, cur in zip(revs, revs[1:]):
    for st in STAGES:
        ratios = []
        for w in WORK:
            a, b = stage(prev, w, st), stage(cur, w, st)
            if a and b and a > 0 and b > 0:
                ratios.append((b / a, w, (b - a) / size[w]))
        if not ratios:
            continue
        gm = math.exp(sum(math.log(r) for r, _, _ in ratios) / len(ratios))
        worst = max(ratios)
        steps.append(dict(prev=prev, rev=cur, stage=st, geomean=gm, worst=worst[0], worst_workload=worst[1],
                          workloads=len(ratios), ratios={w: round(r, 4) for r, w, _ in ratios}))
for s in steps:
    s["subject"] = None
subjects = {}
with open(H / "data/steps.jsonl", "w") as f:
    for s in steps:
        if s["rev"] not in subjects:
            subjects[s["rev"]] = subject(s["rev"])
        s["subject"] = subjects[s["rev"]]
        a, b = lines.get(s["prev"], {}), lines.get(s["rev"], {})
        s["lines"] = {k: b.get(k, 0) - a.get(k, 0) for k in set(a) | set(b) if b.get(k, 0) != a.get(k, 0)}
        f.write(json.dumps(s) + "\n")
for st in STAGES:
    ss = [s for s in steps if s["stage"] == st]
    print(f"== {st}: largest regressions (geomean over workloads)")
    for s in sorted(ss, key=lambda s: -s["geomean"])[:8]:
        print(f"  {s['rev']} x{s['geomean']:.3f} (worst x{s['worst']:.3f} {s['worst_workload']}) {s['subject'][:100]}")
    print(f"   largest improvements")
    for s in sorted(ss, key=lambda s: s["geomean"])[:4]:
        print(f"  {s['rev']} x{s['geomean']:.3f} {s['subject'][:100]}")
