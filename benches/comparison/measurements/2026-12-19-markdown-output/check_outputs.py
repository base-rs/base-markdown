"""Render each Markdown-output engine on each workload; report output size, how much of the input
it keeps byte for byte, and whether the output renders to the input's HTML (by comrak and by
base-markdown), so that differences in what each formatter writes are known before timing."""
import json, subprocess, sys, tempfile, os, re
from pathlib import Path

B = Path(__file__).resolve().parent
H = B / "harness-now"
BIN = B / "bin" / "comparison-now"
SETS = [("bench-commonmark", "commonmark"), ("bench-gfm", "gfm"), ("bench-real-gfm", "gfm"),
        ("bench-real-commonmark", "commonmark"), ("bench-attention", "commonmark")]
ENGINES = ["base-markdown-output", "base-markdown-normalize", "comrak-output", "inkmark-output"]


def render(engine, profile, path):
    if engine.startswith("inkmark"):
        cmd = ["bundle", "exec", "ruby", str(H / "adapter.rb"), engine, "render", profile, str(path)]
    else:
        cmd = [str(BIN), "render", engine, profile, str(path)]
    return json.loads(subprocess.check_output(cmd, cwd=H, text=True))


def html(engine, profile, docs):
    with tempfile.NamedTemporaryFile("w", suffix=".json", delete=False) as f:
        json.dump([{"name": str(i), "markdown": d} for i, d in enumerate(docs)], f, ensure_ascii=False)
    try:
        return render(engine, profile, f.name)
    finally:
        os.unlink(f.name)


def squash(h):
    return re.sub(r"\s+", " ", h).strip()


rows = []
for name, profile in SETS:
    path = H / "data" / f"{name}.json"
    cases = json.loads(path.read_text())
    inputs = [c["markdown"] for c in cases]
    reference = {e: html(e, profile, inputs) for e in ["comrak", "base-markdown"]}
    for engine in ENGINES:
        outputs = render(engine, profile, path)
        back = {e: html(e, profile, outputs) for e in ["comrak", "base-markdown"]}
        for i, case in enumerate(cases):
            same = {e: squash(back[e][i]) == squash(reference[e][i]) for e in back}
            rows.append(dict(workload=case["name"], profile=profile, engine=engine,
                             input_bytes=len(inputs[i].encode()), output_bytes=len(outputs[i].encode()),
                             identical=outputs[i] == inputs[i],
                             html_same_comrak=same["comrak"], html_same_base=same["base-markdown"]))
            (B / "raw" / "outputs").mkdir(parents=True, exist_ok=True)
            (B / "raw" / "outputs" / f"{case['name']}.{engine}.md").write_text(outputs[i])
(B / "raw" / "output-check.json").write_text(json.dumps(rows, indent=1))
for r in rows:
    print(f"{r['workload']:20} {r['engine']:24} in {r['input_bytes']:>9} out {r['output_bytes']:>9} "
          f"identical={str(r['identical']):5} html-same comrak={str(r['html_same_comrak']):5} base={r['html_same_base']}")
