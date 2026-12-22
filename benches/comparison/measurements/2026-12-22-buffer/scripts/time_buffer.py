"""usage: time_buffer.py: time HTML for base-markdown's `to_html_with_options` at `main` and on the change that adds
`Buffer`, a warm `Buffer` on it (one per process, kept across documents and iterations), and
Inkmark 0.2.1, through the comparison harness's bench action (200 ms warmup, seven batches of about 150 ms, the
median batch): each of the harness's six sets as it has them, and six documents each alone in its own process. Both
allocator modes, glibc's default and the mmap threshold fixed at 128 KiB. Five rounds, engines rotated each round;
every process under `taskset -c $TIMING_CPUS` (2-7) and `perf stat` for its page faults. JSON lines go to
timings.jsonl beside this script."""
import json, os, subprocess, tempfile, time
from pathlib import Path

D = Path(__file__).resolve().parent
H = D.parent / "release07/timing-harness"
CPUS = os.environ.get("TIMING_CPUS", "2-7")
SETS = [("bench-commonmark", "commonmark"), ("bench-gfm", "gfm"), ("bench-real-gfm", "gfm"),
        ("bench-real-commonmark", "commonmark"), ("bench-attention", "commonmark"), ("bench-mixed-3m", "commonmark")]
ALONE = ["readme", "mixed-100k", "mixed-1m", "gfm-100k", "tokio-changelog", "mixed-3m"]
INDEX = {name: (profile, set_) for name, profile, set_ in json.load(open(D / "alone/index.json"))}
ENGINES = [("main", D / "bin/comparison-main", "base-markdown"),
           ("branch", D / "bin/comparison-branch", "base-markdown"),
           ("buffer", D / "bin/comparison-branch", "base-markdown-buffer"),
           ("inkmark", "ruby", "inkmark")]
MODES = [("default", None), ("fixed", "glibc.malloc.mmap_threshold=131072")]
ROUNDS = int(os.environ.get("ROUNDS", "5"))
log = open(D / "timings.jsonl", "a")


def run(cmd, tunables, **fields):
    env = dict(os.environ)
    env.pop("GLIBC_TUNABLES", None)
    if tunables:
        env["GLIBC_TUNABLES"] = tunables
    with tempfile.NamedTemporaryFile("r", suffix=".perf", dir=D) as perf:
        before = os.getloadavg()
        output = subprocess.check_output(["perf", "stat", "-x,", "-e", "page-faults:u", "-o", perf.name,
                                          "taskset", "-c", CPUS] + cmd, cwd=H, text=True, env=env)
        after = os.getloadavg()
        faults = next(int(l.split(",")[0]) for l in perf.read().splitlines() if "page-faults" in l)
    for line in output.splitlines():
        r = json.loads(line)
        r.update(fields, faults=faults, load_before=before, load_after=after, cpus=CPUS)
        log.write(json.dumps(r) + "\n")
    log.flush()


def command(exe, engine, profile, path):
    if exe == "ruby":
        return ["bundle", "exec", "ruby", str(H / "adapter.rb"), engine, "bench", profile, str(path)]
    return [str(exe), "bench", engine, profile, str(path)]


print(f"starting at load average {os.getloadavg()}, timing on CPUs {CPUS}", flush=True)
for round_ in range(ROUNDS):
    modes = MODES if round_ % 2 == 0 else MODES[::-1]
    for mode, tunables in modes:
        shift = round_ % len(ENGINES)
        order = ENGINES[shift:] + ENGINES[:shift]
        if round_ % 2:
            order = order[::-1]
        for label, exe, engine in order:
            for name, profile in SETS:
                run(command(exe, engine, profile, H / "data" / f"{name}.json"), tunables, label=label, kind="set",
                    mode=mode, round=round_, set=name)
            for document in ALONE:
                profile, name = INDEX[document]
                run(command(exe, engine, profile, D / "alone" / f"{document}.json"), tunables, label=label,
                    kind="alone", mode=mode, round=round_, set=name)
        print(f"{time.strftime('%H:%M:%S')} round {round_} {mode} done, load {os.getloadavg()[0]:.2f}", flush=True)
print(f"ended at load average {os.getloadavg()}", flush=True)
