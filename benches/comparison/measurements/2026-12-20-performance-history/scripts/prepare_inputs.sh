#!/bin/bash
# usage: BASE_MARKDOWN=<checkout> prepare_inputs.sh: write the twelve workloads to inputs/ in the work directory, with
# inputs/profiles.json, and check each against the SHA-256 in data/inputs.json.
# The generated documents come from the harness's prepare.py, the six real documents from prepare_real_documents.py
# (which downloads each pinned file once and checks its SHA-256), and light and stara from the 2026-12-19 study's
# attention.py.
set -eu
H=$(cd "$(dirname "$0")/.." && pwd)
REPO=${BASE_MARKDOWN:?set BASE_MARKDOWN to a base-markdown checkout}
rm -rf "$H/harness" && cp -r "$REPO/benches/comparison" "$H/harness"
cp "$REPO/benches/comparison/measurements/2026-12-19-markdown-output/attention.py" "$H/harness/"
cd "$H/harness"
python3 prepare.py > /dev/null
python3 prepare_real_documents.py
python3 attention.py
mkdir -p "$H/inputs"
python3 - "$H" <<'EOF'
import hashlib, json, pathlib, sys
H = pathlib.Path(sys.argv[1])
expected = json.load(open(H / "data/inputs.json"))
profiles = {}
for name, profile in [("bench-commonmark", "cm"), ("bench-gfm", "gfm"), ("bench-real-gfm", "gfm"),
                      ("bench-real-commonmark", "cm"), ("bench-attention", "cm")]:
    for document in json.load(open(H / "harness/data" / f"{name}.json")):
        if document["name"] not in expected:
            continue
        data = document["markdown"].encode()
        digest = hashlib.sha256(data).hexdigest()
        if digest != expected[document["name"]]["sha256"]:
            sys.exit(f"{document['name']}: SHA-256 {digest} differs from the recorded one")
        (H / "inputs" / f"{document['name']}.md").write_bytes(data)
        profiles[document["name"]] = profile
missing = set(expected) - set(profiles)
if missing:
    sys.exit(f"missing workloads: {sorted(missing)}")
json.dump(profiles, open(H / "inputs/profiles.json", "w"), indent=1)
print(len(profiles), "workloads, hashes match")
EOF
