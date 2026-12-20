"""Write the twelve workloads of the performance history to OUT, for `cargo bake bench:instructions`.

usage: python3 workloads.py OUT

Each workload is written as OUT/NAME.md, and OUT/dialects.json gives each one's dialect, `cm` or `gfm`. They are made as
the history study made them (measurements/2026-12-20-performance-history/scripts/prepare_inputs.sh): the generated
documents by prepare.py, the real documents by prepare_real_documents.py, which downloads each pinned file once and
checks it, and `light` and `stara` by the 2026-12-19 study's attention.py. Each is checked against the SHA-256 that the
history study recorded, so the workloads are the same on every machine.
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
(out / "dialects.json").write_text(json.dumps(dialects, indent=1, sort_keys=True) + "\n")
