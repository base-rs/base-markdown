# usage: BASE_MARKDOWN=<checkout> inkmark.py: place each revision's HTML conversion against Inkmark 0.2.1, from the two dated wall-time studies.
#   A: 2026-10-25-inline-destinations, Apple M4 Pro, base-markdown at 08836d8a (src tree = b5b73356 here).
#   B: 2026-12-19-markdown-output, AMD Ryzen 9 9950X3D (the host of this study), base-markdown at f6a36a4d, harness options.
# Inferred: the ratio at revision T is the anchor's measured ratio times base-markdown's instructions at T over its
# instructions at the anchor revision, with Inkmark's time held fixed. That assumes base-markdown's instructions per
# cycle did not change between the revisions, which the Cycles table of readme.md checks on this host
# (render_tables.py cycles).
import json, pathlib, math, os

H = pathlib.Path(__file__).resolve().parent.parent
M = pathlib.Path(os.environ["BASE_MARKDOWN"]) / "benches/comparison/measurements"
REVS = ["b5b73356", "v0.1.0", "v0.1.4", "v0.2.0", "v0.3.0", "f6a36a4d", "v0.4.0", "v0.5.0", "v0.6.0", "main-93adf610"]
LABEL = {"b5b73356": "10-25", "f6a36a4d": "12-19", "main-93adf610": "main"}
rows = [json.loads(l) for l in open(H / "data/counts.jsonl")]
I = {(r["rev"], r["workload"], r["config"].startswith("h")): r["instructions"] for r in rows if r["stage"] == "html"}

a = json.load(open(M / "2026-10-25-inline-destinations/html-summary.json"))
A = {k.split("/")[1]: v["candidate"]["median_ms"] / v["inkmark"]["median_ms"] for k, v in a.items() if "inkmark" in v}
# B: the HTML conversion table of the 12-19 study (base-markdown over Inkmark).
B = {}
text = (M / "2026-12-19-markdown-output/readme.md").read_text().split("## HTML conversion")[1].split("## Method")[0]
for line in text.splitlines():
    f = [x.strip() for x in line.strip("|").split("|")]
    if len(f) == 6 and f[0] not in ("Workload", "---"):
        try:
            B[f[0]] = float(f[5])
        except ValueError:
            pass
W = ["readme", "mixed-100k", "mixed-1m", "gfm-100k", "rust-readme", "clap-readme", "tokio-changelog", "rust-nll-rfc",
     "awesome-rust-readme", "commonmark-spec", "light", "stara"]

print("Measured: base-markdown's HTML time over Inkmark's, and A carried to 12-19 by instructions (harness options)\n")
print("| Workload | A: 10-25, M4 (measured) | A carried to 12-19 | B: 12-19, Ryzen (measured) | B over carried A |")
print("| --- | ---: | ---: | ---: | ---: |")
for w in W:
    ra, rb = A.get(w), B.get(w)
    carried = ra * I[("f6a36a4d", w, True)] / I[("b5b73356", w, True)] if ra else None
    fmt = lambda x: f"{x:.2f}" if x is not None else "–"
    print(f"| {w} | {fmt(ra)} | {fmt(carried)} | {fmt(rb)} | {fmt(rb / carried if rb and carried else None)} |")

for anchor, ratios, rev0, name in (("A", A, "b5b73356", "10-25 on the M4 Pro"), ("B", B, "f6a36a4d", "12-19 on this host")):
    for harness in (True, False):
        print(f"\nInferred from {anchor} ({name}), " + ("harness options" if harness else "the fixed dialect, as if the harness had kept CommonMark") + "\n")
        print("| Workload | " + " | ".join(LABEL.get(r, r) for r in REVS) + " |")
        print("| --- |" + " ---: |" * len(REVS))
        logs = {r: [] for r in REVS}
        for w in W:
            if w not in ratios:
                continue
            cells = []
            for r in REVS:
                v = ratios[w] * I[(r, w, harness)] / I[(rev0, w, True)]
                logs[r].append(math.log(v))
                cells.append(f"{v:.2f}")
            print(f"| {w} | " + " | ".join(cells) + " |")
        print("| **geomean** | " + " | ".join(f"**{math.exp(sum(v) / len(v)):.2f}**" for v in logs.values()) + " |")
