"""Write the twelve workloads of the performance history, and `extensions`, to OUT, for `cargo bake bench:instructions`.

usage: python3 workloads.py OUT

Each workload is written as OUT/NAME.md, and OUT/dialects.json gives each one's dialect: `cm` or `gfm`, its profile in
the comparison harness, or `default`, for `extensions`, which the gate runs under the default preset alone. The twelve
are made as the history study made them (measurements/2026-12-20-performance-history/scripts/prepare_inputs.sh): the
generated documents by prepare.py, the real documents by prepare_real_documents.py, which downloads each pinned file
once and checks it, and `light` and `stara` by the 2026-12-19 study's attention.py. `extensions` is generated here, from
nothing but each section's number, and uses what only the default preset reads, as footnotes, frontmatter, inline code
with languages and HTML blocks that continue across blank lines, beside tables, strikethrough and task items. Each is
checked against a recorded SHA-256, the twelve against the history study's, so the workloads are the same on every
machine.
"""
import hashlib
import json
import subprocess
import sys
import time
from pathlib import Path

H = Path(__file__).resolve().parent
out = Path(sys.argv[1])
out.mkdir(parents=True, exist_ok=True)


# The SHA-256 of `extensions`, which a change to `extensions()` changes, and with it the gate's counts.
EXTENSIONS_SHA256 = "7beb54e46c95636f781cd2bc582c698c37ca3834c13dfd5738c6f98dc23766aa"


def extensions(sections=500):
    """About 300 KB of sections that each use the default preset's extensions, the same on every machine."""
    languages = ["rust", "py", "js", "go", "c", "sh"]
    parts = ["---\ntitle: Extensions\ntags: [footnotes, tables, tasks]\nversion: 1\n---\n\n# Extensions\n\n"]
    for i in range(sections):
        a, b = languages[i % 6], languages[(i * 5 + 1) % 6]
        parts.append(
            f"## Section {i}\n\n"
            f"A paragraph with a call[^n{i}] and {a}:`let x{i} = {i * 7 % 1000};`, then {b}:`f({i})`, "
            f"~~struck {i}~~ text, *emphasis*, **strong** and [a link](https://example.com/{i}). "
            f"It calls an earlier note[^n{i // 2}] again,\nacross a line, with `plain {i}` code and <svg:tspan>inline {i}</svg:tspan> HTML.\n\n"
            f"| Name | Value | Note |\n| --- | ---: | :---: |\n"
            f"| a{i} | {i * 13 % 1000} | {b}:`g({i})` |\n"
            f"| b{i} | {i * 17 % 1000} | ~~old~~ new[^m{i}] |\n\n"
            f"- [x] done {i}\n- [ ] todo {i} with {a}:`h({i})`\n  - [ ] nested {i}\n\n"
            f'<div class="note">\n<p>before a blank line {i}</p>\n\n<svg:g id="s{i}"></svg:g>\n</div>\n\n'
            f"[^n{i}]: Note {i}, with {a}:`int x = {i};` in it.\n\n"
            f"    And a second paragraph of note {i}.\n\n"
            f"[^m{i}]: Short note {i}.\n\n"
        )
    return "".join(parts)


def run(script):
    return subprocess.run([sys.executable, "-I", str(H / script)], cwd=H, stdout=subprocess.DEVNULL).returncode == 0


def drop_corrupt():
    """Delete each kept real document whose bytes are not the pinned ones, which prepare_real_documents.py would refuse
    rather than download again."""
    for source in json.loads((H / "real-documents.json").read_text()):
        path = H / "data/real-documents" / (source["name"] + ".md")
        if path.exists() and hashlib.sha256(path.read_bytes()).hexdigest() != source["sha256"]:
            path.unlink()


for script in ["prepare.py", "measurements/2026-12-19-markdown-output/attention.py"]:
    if not run(script):
        sys.exit(f"{script} failed")
# The real documents are downloaded once and kept, so only a run without them reaches the network, which is tried three
# times.
for attempt in range(3):
    drop_corrupt()
    if run("prepare_real_documents.py"):
        break
    time.sleep(10 * (attempt + 1))
else:
    sys.exit("prepare_real_documents.py failed three times")
expected = json.loads((H / "measurements/2026-12-20-performance-history/data/inputs.json").read_text())
dialects = {}
for path in sorted((H / "data").glob("bench-*.json")):
    for document in json.loads(path.read_text()):
        name = document["name"]
        if name not in expected:
            continue
        data = document["markdown"].encode()
        digest = hashlib.sha256(data).hexdigest()
        if digest != expected[name]["sha256"]:
            sys.exit(f"{name}: SHA-256 {digest} differs from the one the history study recorded")
        (out / f"{name}.md").write_bytes(data)
        dialects[name] = expected[name]["profile"]
missing = sorted(set(expected) - set(dialects))
if missing:
    sys.exit(f"missing workloads: {missing}")
data = extensions().encode()
digest = hashlib.sha256(data).hexdigest()
if digest != EXTENSIONS_SHA256:
    sys.exit(f"extensions: SHA-256 {digest} differs from the recorded {EXTENSIONS_SHA256}")
(out / "extensions.md").write_bytes(data)
dialects["extensions"] = "default"
(out / "dialects.json").write_text(json.dumps(dialects, indent=1, sort_keys=True) + "\n")
