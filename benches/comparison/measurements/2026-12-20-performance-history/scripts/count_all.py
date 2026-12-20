# usage: count_all.py <out.jsonl> [name...]: user-space instructions per conversion for each revision (default: the tags
# and anchors), workload, stage and configuration, as (perf stat -e instructions:u for K conversions - for none) / K,
# the method of ../2026-12-19-markdown-output/count.sh. K covers about 8 MB of input. Instruction counts do not depend
# on load, so 16 jobs run at once, each under nice -n 19. Stages that a revision lacks are left out.
import json, subprocess, sys, pathlib
from concurrent.futures import ThreadPoolExecutor

H = pathlib.Path(__file__).resolve().parent.parent
REVS = ["b5b73356", "v0.1.0", "v0.1.4", "v0.2.0", "v0.3.0", "f6a36a4d", "v0.4.0", "v0.5.0", "v0.6.0", "main-93adf610"]
# Revisions without Document::normalize, and without normalize_markdown_with_options.
NO_NORMALIZE = {"b5b73356", "v0.1.0", "v0.1.4"}
NO_NORMALIZE_MARKDOWN = {"b5b73356", "v0.1.0"}


def perf(rev, stage, config, file, k):
    cmd = ["nice", "-n", "19", "perf", "stat", "-x,", "-e", "instructions:u", str(H / "bin" / f"drv-{rev}"),
           stage, config, str(file), str(k)]
    p = subprocess.run(cmd, capture_output=True, text=True)
    if p.returncode != 0:
        return None, "exit %d" % p.returncode
    for line in p.stderr.splitlines():
        if "instructions" in line:
            return int(line.split(",")[0]), None
    return None, "no count"


def job(spec):
    rev, workload, stage, config = spec
    file = H / "inputs" / f"{workload}.md"
    size = file.stat().st_size
    k = max(3, round(8e6 / size))
    none, error = perf(rev, stage, config, file, 0)
    some, error2 = perf(rev, stage, config, file, k)
    row = dict(rev=rev, workload=workload, stage=stage, config=config, bytes=size, k=k)
    if none is None or some is None:
        row["error"] = error or error2
    else:
        row["instructions"] = (some - none) // k
    return row


def run(specs, out, mode="w"):
    with ThreadPoolExecutor(16) as pool, open(out, mode) as f:
        for row in pool.map(job, specs):
            f.write(json.dumps(row) + "\n")
            f.flush()
    print(len(specs), "jobs")


if __name__ == "__main__":
    profiles = json.load(open(H / "inputs/profiles.json"))
    specs = []
    for rev in sys.argv[2:] or REVS:
        stages = ["events", "document", "html", "markdown"]
        if rev not in NO_NORMALIZE:
            stages += ["normalize", "markdown-normalized"]
        if rev not in NO_NORMALIZE_MARKDOWN:
            stages += ["normalize-markdown"]
        for workload, profile in profiles.items():
            for stage in stages:
                specs.append((rev, workload, stage, profile))
                if stage in ("html", "document", "markdown", "markdown-normalized", "normalize-markdown"):
                    specs.append((rev, workload, stage, "h" + profile))
    run(specs, sys.argv[1])
