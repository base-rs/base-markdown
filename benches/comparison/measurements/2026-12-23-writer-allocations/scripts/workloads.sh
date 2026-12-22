#!/bin/bash
# usage: workloads.sh OUT: write the measurement's fourteen workloads to OUT, each NAME.md, with presets.tsv naming
# each one's preset: the performance history's twelve, by benches/comparison/workloads.py, which checks them against
# the SHA-256 it recorded and names their presets in dialects.json; `tables`, by tables.py; and `mixed-3m`, the
# comparison harness's document(3_000_000), made in a scratch copy of the harness, as prepare.py writes its data files
# where it lies. Each is checked against the SHA-256 below.
set -eu
S=$(cd "$(dirname "$0")" && pwd); B=$(cd "$S/../../.." && pwd); OUT=$1
mkdir -p "$OUT"
python3 -I "$B/workloads.py" "$OUT" > /dev/null
python3 -I "$S/tables.py" > "$OUT/tables.md"
copy=$(mktemp -d); trap 'rm -rf "$copy"' EXIT
cp "$B/prepare.py" "$copy/" && cp -r "$B/fixtures" "$copy/"
python3 -I -c 'import runpy, sys; sys.stdout.write(runpy.run_path(sys.argv[1])["document"](3_000_000))' \
  "$copy/prepare.py" > "$OUT/mixed-3m.md"
(cd "$OUT" && sha256sum -c --quiet) <<'EOF'
0745deca12ead3dc6a5f2b41613bc0fdb01b45d7f892f588b7bd5dab391e4478  mixed-3m.md
4d0ff7180af13b29a74b9aac97572978cb2a9d1f8ca427f911f104ce55ba18c0  tables.md
EOF
python3 -I - "$OUT" <<'EOF'
import json, sys
out = sys.argv[1]
presets = {name: preset for name, preset in json.load(open(f"{out}/dialects.json")).items() if preset != "default"}
presets.update({"tables": "gfm", "mixed-3m": "cm"})
with open(f"{out}/presets.tsv", "w") as f:
    for name in sorted(presets): f.write(f"{name}\t{presets[name]}\n")
EOF
echo "$(wc -l < "$OUT/presets.tsv") workloads in $OUT"
