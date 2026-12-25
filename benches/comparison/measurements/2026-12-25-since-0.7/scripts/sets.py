"""usage: sets.py WORKLOADS OUT

Write the comparison harness's six sets, as the release measurement timed them, to OUT/bench-NAME.json, from the
workloads of WORKLOADS (each NAME.md), in the harness's order, with `light-plain` and `stara-plain`, the attention
set's forms without markers, made as the 2026-12-19 study's attention.py made them; and each workload alone, for the
runs of one document per process, as OUT/alone-NAME.json."""
import json, sys
from pathlib import Path

WORKLOADS, OUT = Path(sys.argv[1]), Path(sys.argv[2])
OUT.mkdir(parents=True, exist_ok=True)
documents = {path.stem: path.read_text(encoding="utf-8") for path in WORKLOADS.glob("*.md")}
documents["light-plain"] = "Some emphasis and strong text with `code` and a [link](u).\n\n" * 2000
documents["stara-plain"] = "a " * 10000
SETS = {
    "bench-commonmark": ["readme", "mixed-100k", "mixed-1m"],
    "bench-gfm": ["gfm-100k"],
    "bench-real-gfm": ["rust-readme", "clap-readme", "tokio-changelog", "rust-nll-rfc", "awesome-rust-readme"],
    "bench-real-commonmark": ["commonmark-spec"],
    "bench-attention": ["light", "light-plain", "stara", "stara-plain"],
    "bench-mixed-3m": ["mixed-3m"],
}
for name, members in SETS.items():
    (OUT / f"{name}.json").write_text(json.dumps([{"name": m, "markdown": documents[m]} for m in members],
                                                 ensure_ascii=False))
for name, markdown in documents.items():
    (OUT / f"alone-{name}.json").write_text(json.dumps([{"name": name, "markdown": markdown}], ensure_ascii=False))
