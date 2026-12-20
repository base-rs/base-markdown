#!/bin/bash
# usage: BASE_MARKDOWN=<checkout> run.sh: regenerate this study in the work directory, the parent of this script's
# directory, which should be a copy of the study directory outside the repository. It needs perf, Python 3.11 or
# later and a Rust toolchain, writes about 1.5 GB and takes about an hour and a half on 32 threads.
set -eu
H=$(cd "$(dirname "$0")/.." && pwd)
S=$H/scripts
REPO=${BASE_MARKDOWN:?set BASE_MARKDOWN to a base-markdown checkout with full history}
cd "$H"
mkdir -p data
"$S/prepare_inputs.sh"
# The tags and the two anchors, under the names the tables use.
"$S/build_rev.sh" b5b73356=b5b73356 v0.1.0=v0.1.0 v0.1.4=v0.1.4 v0.2.0=v0.2.0 v0.3.0=v0.3.0 f6a36a4d=f6a36a4d \
  v0.4.0=v0.4.0 v0.5.0=v0.5.0 v0.6.0=v0.6.0 main-93adf610=93adf610
python3 "$S/count_all.py" data/counts.jsonl
python3 "$S/cycles.py" data/cycles.jsonl
python3 "$S/lines.py" > data/lines.md
# Every first-parent commit after the 10-25 anchor, one PR each.
git -C "$REPO" rev-list --first-parent --reverse b5b73356..93adf610 | cut -c1-8 > data/fp-all.txt
"$S/build_rev.sh" $(cat data/fp-all.txt)
python3 "$S/bisect_count.py" data/fp-counts.jsonl $(sed 's/^/c-/' data/fp-all.txt)
python3 "$S/lines.py" --prs
python3 "$S/attribute.py" > data/attribution.txt
python3 "$S/tables.py" data/counts.jsonl fixed events,document,html,normalize,write,write-normalized > data/tables-fixed.md
python3 "$S/tables.py" data/counts.jsonl harness html > data/tables-harness.md
python3 "$S/inkmark.py" > data/inkmark.md
echo "done: data/"
