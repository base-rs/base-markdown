#!/bin/bash
# usage: workloads.sh OUT: write the measurement's fourteen workloads to OUT, each NAME.md: the thirteen that
# `cargo bake --locked bench:workloads` gives, the performance history's twelve and `extensions`, with its
# workloads.json; and `mixed-3m`, the comparison harness's document(3_000_000), made in a scratch copy of the harness,
# as prepare.py writes its data files where it lies, and checked against the SHA-256 below.
set -eu
S=$(cd "$(dirname "$0")" && pwd); B=$(cd "$S/../../.." && pwd); OUT=$1
(cd "$B/../.." && cargo bake --locked bench:workloads --output "$OUT" > /dev/null)
copy=$(mktemp -d); trap 'rm -rf "$copy"' EXIT
cp "$B/prepare.py" "$copy/" && cp -r "$B/fixtures" "$copy/"
python3 -I -c 'import runpy, sys; sys.stdout.write(runpy.run_path(sys.argv[1])["document"](3_000_000))' \
  "$copy/prepare.py" > "$OUT/mixed-3m.md"
(cd "$OUT" && sha256sum -c --quiet) <<'SUM'
0745deca12ead3dc6a5f2b41613bc0fdb01b45d7f892f588b7bd5dab391e4478  mixed-3m.md
SUM
echo "$(ls "$OUT"/*.md | wc -l) workloads in $OUT"
