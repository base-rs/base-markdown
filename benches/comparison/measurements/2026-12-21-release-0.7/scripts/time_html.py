"""usage: time_html.py, after the setup in readme.md (Reproduction).
Time HTML conversion for base-markdown at v0.6.0 and at `main`, through the same adapter, the comparison harness's at
`main`, and Inkmark 0.2.1, on one host, in five rounds of rotated engine order, as the 2026-12-20 performance history
did. Each process is the harness's own bench action: 200 ms of warmup, seven batches of about 150 ms, the median batch.
Every timed process, Inkmark's Ruby too, runs under `taskset -c $TIMING_CPUS` (2-7 by default), so that every engine
runs on the same cores. Raw JSON lines are appended to data/timings.jsonl, with the load average around each process
and the cores; with MIRI_LOG set, the CPU of every busy miri thread is sampled every few seconds into that file."""
import json, os, subprocess, sys, threading, time
from pathlib import Path

B = Path(__file__).resolve().parent.parent
H = B / "timing-harness"
CPUS = os.environ.get("TIMING_CPUS", "2-7")
SETS = [("bench-commonmark", "commonmark"), ("bench-gfm", "gfm"), ("bench-real-gfm", "gfm"),
        ("bench-real-commonmark", "commonmark"), ("bench-attention", "commonmark"), ("bench-mixed-3m", "commonmark")]
ENGINES = [
    ("v0.6.0", B / "timing-bin/comparison-v0.6.0", "base-markdown"),
    ("main", B / "timing-bin/comparison-main", "base-markdown"),
    ("inkmark", "ruby", "inkmark"),
]
ROUNDS = 5

done = threading.Event()


def sample_miri(path):
    """Each busy thread of a miri process, as `time pid tid cpu %cpu`, every few seconds until the run ends."""
    with open(path, "a") as out:
        while not done.is_set():
            pids = subprocess.run(["pgrep", "miri"], capture_output=True, text=True).stdout.split()
            if pids:
                rows = subprocess.run(["ps", "-L", "-o", "pid=,tid=,psr=,pcpu=,stat=", "-p", ",".join(pids)],
                                      capture_output=True, text=True).stdout.splitlines()
                for row in rows:
                    pid, tid, psr, pcpu, stat = row.split()
                    if "R" in stat:
                        out.write(f"{time.time():.0f} {pid} {tid} {psr} {pcpu}\n")
            out.flush()
            done.wait(5)


busy = subprocess.run(["pgrep", "-a", "-x", "cargo|rustc|valgrind|miri"], capture_output=True, text=True).stdout
load = os.getloadavg()
print(f"starting at load average {load[0]:.2f} {load[1]:.2f} {load[2]:.2f}, timing on CPUs {CPUS}", flush=True)
print(f"busy processes:\n{busy}", flush=True)
if os.environ.get("MIRI_LOG"):
    threading.Thread(target=sample_miri, args=(os.environ["MIRI_LOG"],), daemon=True).start()
log = open(B / "data" / "timings.jsonl", "a")
for round_ in range(ROUNDS):
    shift = round_ % len(ENGINES)
    order = ENGINES[shift:] + ENGINES[:shift]
    if round_ % 2:
        order = order[::-1]
    for label, exe, engine in order:
        for name, profile in SETS:
            path = H / "data" / f"{name}.json"
            if exe == "ruby":
                cmd = ["bundle", "exec", "ruby", str(H / "adapter.rb"), engine, "bench", profile, str(path)]
            else:
                cmd = [str(exe), "bench", engine, profile, str(path)]
            before = os.getloadavg()
            started = time.time()
            output = subprocess.check_output(["taskset", "-c", CPUS] + cmd, cwd=H, text=True)
            after = os.getloadavg()
            for line in output.splitlines():
                r = json.loads(line)
                r.update(label=label, round=round_, load_before=before, load_after=after, wall=time.time() - started,
                         cpus=CPUS)
                log.write(json.dumps(r) + "\n")
            log.flush()
            print(f"round {round_} {label:8} {name:22} load {before[0]:.2f}->{after[0]:.2f}", flush=True)
done.set()
print(f"ended at load average {os.getloadavg()[0]:.2f}", flush=True)
