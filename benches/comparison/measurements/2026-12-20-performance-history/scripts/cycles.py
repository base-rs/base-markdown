# usage: cycles.py <out.jsonl>: cycles:u and instructions:u per conversion for events, document and html, on the
# fixed dialect, each revision, each workload, three rounds in rotated revision order, one process at a time.
import json, subprocess, sys, pathlib

H = pathlib.Path(__file__).resolve().parent.parent
REVS = ["b5b73356", "v0.1.0", "v0.1.4", "v0.2.0", "v0.3.0", "f6a36a4d", "v0.4.0", "v0.5.0", "v0.6.0", "main-93adf610"]
profiles = json.load(open(H / "inputs/profiles.json"))


def perf(rev, stage, config, file, k):
    p = subprocess.run(["nice", "-n", "19", "perf", "stat", "-x,", "-e", "cycles:u,instructions:u",
                        str(H / "bin" / f"drv-{rev}"), stage, config, str(file), str(k)], capture_output=True, text=True)
    v = {}
    for line in p.stderr.splitlines():
        f = line.split(",")
        if len(f) > 2 and f[2].startswith(("cycles", "instructions")):
            v[f[2].split(":")[0]] = int(f[0])
    return v


with open(sys.argv[1], "w") as out:
    for round_ in range(3):
        order = REVS[round_ * 3 % len(REVS):] + REVS[:round_ * 3 % len(REVS)]
        if round_ == 1:
            order = order[::-1]
        for workload, profile in profiles.items():
            file = H / "inputs" / f"{workload}.md"
            size = file.stat().st_size
            k = max(3, round(8e6 / size))
            for rev in order:
                for stage in ("events", "document", "html"):
                    none, some = perf(rev, stage, profile, file, 0), perf(rev, stage, profile, file, k)
                    out.write(json.dumps(dict(round=round_, rev=rev, workload=workload, stage=stage, bytes=size, k=k,
                                              cycles=(some["cycles"] - none["cycles"]) / k,
                                              instructions=(some["instructions"] - none["instructions"]) / k)) + "\n")
                    out.flush()
