# usage: bisect_count.py <out.jsonl> <name>...: instructions per conversion on the six per-PR workloads, for every stage,
# on the fixed dialect, as count_all.py counts. Appends, and skips (revision, workload, stage) already in the file.
# A revision without Document::normalize records an error for the normalize stages.
import json, sys, os, pathlib

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import count_all

WORK = {"readme": "cm", "mixed-100k": "cm", "gfm-100k": "gfm", "tokio-changelog": "gfm", "commonmark-spec": "cm",
        "light": "cm"}
out, revs = sys.argv[1], sys.argv[2:]
done = set()
if os.path.exists(out):
    for line in open(out):
        r = json.loads(line)
        done.add((r["rev"], r["workload"], r["stage"]))
specs = [(rev, w, st, p) for rev in revs for w, p in WORK.items()
         for st in ("events", "document", "html", "markdown", "normalize", "markdown-normalized")
         if (rev, w, st) not in done]
count_all.run(specs, out, "a")
