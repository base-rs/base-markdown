# usage: tables.py data/counts.jsonl [config]: one Markdown table per stage, instructions per input byte, workloads by
# revision, with the geometric mean over the workloads. config is "fixed" (the same dialect at each revision, default)
# or "harness" (what the comparison harness ran).
import json, sys, math, collections

rows = [json.loads(l) for l in open(sys.argv[1])]
mode = sys.argv[2] if len(sys.argv) > 2 else "fixed"
REVS = ["b5b73356", "v0.1.0", "v0.1.4", "v0.2.0", "v0.3.0", "f6a36a4d", "v0.4.0", "v0.5.0", "v0.6.0", "main-93adf610"]
LABEL = {"b5b73356": "10-25", "f6a36a4d": "12-19", "main-93adf610": "main"}
WORK = ["readme", "mixed-100k", "mixed-1m", "gfm-100k", "rust-readme", "clap-readme", "tokio-changelog", "rust-nll-rfc",
        "awesome-rust-readme", "commonmark-spec", "light", "stara"]
c = {}
size = {}
for r in rows:
    harness = r["config"].startswith("h")
    if (mode == "harness") != harness:
        continue
    c[(r["rev"], r["workload"], r["stage"])] = r["instructions"]
    size[r["workload"]] = r["bytes"]


def stage(rev, w, name):
    g = lambda s: c.get((rev, w, s))
    if name in ("events", "document", "html", "normalize-markdown"):
        return g(name)
    if name == "normalize":
        a, b = g("normalize"), g("document")
        return None if a is None or b is None else a - b
    if name == "write":
        a, b = g("markdown"), g("document")
        return None if a is None or b is None else a - b
    if name == "write-normalized":
        a, b = g("markdown-normalized"), g("normalize")
        return None if a is None or b is None else a - b
    if name == "parse+normalize+write":
        return g("markdown-normalized")
    if name == "parse+write":
        return g("markdown")


NAMES = {"events": "Parsing to events (`EventParser`)", "document": "`Document::parse`", "html": "HTML (`to_html_with_options`)",
         "normalize": "`normalize` alone (parse and normalize, minus parse)",
         "write": "Writing a parsed tree (`to_markdown` minus `Document::parse`)",
         "write-normalized": "Writing a normalized tree (`to_markdown` after `normalize`, minus parse and normalize)",
         "parse+write": "Parse and write (`Document::parse`, `to_markdown`)",
         "parse+normalize+write": "Parse, normalize and write"}
stages = sys.argv[3].split(",") if len(sys.argv) > 3 else list(NAMES)
for name in stages:
    print(f"### {NAMES[name]}\n")
    present = [r for r in REVS if any(stage(r, w, name) is not None for w in WORK)]
    if not present:
        continue
    print("| Workload | " + " | ".join(LABEL.get(r, r) for r in present) + " |")
    print("| --- |" + " ---: |" * len(present))
    logs = collections.defaultdict(list)
    for w in WORK:
        if w not in size:
            continue
        cells = []
        for r in present:
            v = stage(r, w, name)
            if v is None:
                cells.append("–")
            else:
                cells.append(f"{v / size[w]:,.0f}")
                if v > 0:
                    logs[r].append(math.log(v / size[w]))
        print(f"| {w} | " + " | ".join(cells) + " |")
    print("| **geomean** | " + " | ".join(f"**{math.exp(sum(logs[r]) / len(logs[r])):,.0f}**" if logs[r] else "–" for r in present) + " |")
    print()
