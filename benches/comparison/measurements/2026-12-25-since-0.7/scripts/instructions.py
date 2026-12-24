"""usage: instructions.py BIN WORKLOADS OUT REVISION...

Count each stage's user-space instructions under callgrind, for each REVISION, on each workload of WORKLOADS under its profile in the comparison
harness and under `default` (`extensions` under `default` alone), and write one JSON line for each count to OUT. The
five stages are counted with the gate's driver, BIN/instructions-REVISION, built in the library's package as the gate
builds it, with `--toggle-collect=*::stage_NAME`, as the gate counts them: a driver built as a crate of its own counts
small workloads up to 2% apart with no library change, from its code generation. Where the library has `Buffer`, the
stage driver, BIN/driver-REVISION, counts `buffer`, a warm `Buffer::to_html`, and its own `html` beside it, with
`--toggle-collect=*::measured`, recorded as `buffer` and `driver-html`. The binaries' paths have the same length for each
revision, and every count is taken in one run on one host, as callgrind's counts are deterministic only on one host
with the same toolchain and paths."""
import json, subprocess, sys, tempfile
from concurrent.futures import ThreadPoolExecutor

BIN, WORKLOADS, OUT, *REVISIONS = sys.argv[1:]
STAGES = ["events", "parse", "html", "normalize", "markdown", "buffer", "driver-html"]
PROFILES = {"readme": "cm", "mixed-100k": "cm", "mixed-1m": "cm", "mixed-3m": "cm", "commonmark-spec": "cm",
            "light": "cm", "stara": "cm", "gfm-100k": "gfm", "rust-readme": "gfm", "clap-readme": "gfm",
            "tokio-changelog": "gfm", "rust-nll-rfc": "gfm", "awesome-rust-readme": "gfm", "extensions": None}


def has(revision, stage):
    """Whether the revision has the stage: `buffer`, and `driver-html` beside it, only where the library has `Buffer`."""
    if stage not in ("buffer", "driver-html"):
        return True
    run = subprocess.run([f"{BIN}/driver-{revision}", "buffer", "cm", f"{WORKLOADS}/readme.md", "once"],
                         capture_output=True)
    return run.returncode == 0


def count(job):
    revision, stage, workload, preset = job
    if stage in ("buffer", "driver-html"):
        command = ["--toggle-collect=*::measured", f"{BIN}/driver-{revision}", stage.removeprefix("driver-"), preset,
                   f"{WORKLOADS}/{workload}.md", "once"]
    else:
        command = [f"--toggle-collect=*::stage_{stage}", f"{BIN}/instructions-{revision}", stage, preset,
                   f"{WORKLOADS}/{workload}.md"]
    with tempfile.TemporaryDirectory() as directory:
        run = subprocess.run(["valgrind", "--tool=callgrind", f"--callgrind-out-file={directory}/out"] + command,
                             capture_output=True, text=True)
        collected = [line.split("Collected : ")[1] for line in run.stderr.splitlines() if "Collected : " in line]
    if run.returncode != 0 or not collected or int(collected[0]) == 0:
        sys.exit(f"{job}: callgrind failed or counted nothing\n{run.stderr}")
    return {"revision": revision, "stage": stage, "workload": workload, "preset": preset,
            "instructions": int(collected[0])}


jobs = [(revision, stage, workload, preset)
        for revision in REVISIONS for stage in STAGES if has(revision, stage)
        for workload, profile in PROFILES.items() for preset in ([profile] if profile else []) + ["default"]]
with ThreadPoolExecutor(8) as pool, open(OUT, "w") as out:
    for record in pool.map(count, jobs):
        out.write(json.dumps(record) + "\n")
print(f"{len(jobs)} counts", file=sys.stderr)
