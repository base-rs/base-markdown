"""usage: time_html.py, after the setup in readme.md (Reproduction).
Time HTML conversion for base-markdown at b5b73356 (the 2026-10-25 anchor), at main with the CommonMark profile fixed,
at main with the harness's old profile, and Inkmark 0.2.1, on one host, in five rounds of rotated engine order.
Each process is the harness's own bench action: 200 ms of warmup, seven batches of about 150 ms, the median batch.
Raw JSON lines are appended to data/timings.jsonl, with the load average around each process."""
import json, os, subprocess, time
from pathlib import Path

B = Path(__file__).resolve().parent.parent
H = B / "timing-harness"
SETS = [("bench-commonmark", "commonmark"), ("bench-gfm", "gfm"), ("bench-real-gfm", "gfm"),
        ("bench-real-commonmark", "commonmark"), ("bench-attention", "commonmark")]
ENGINES = [
    ("then", B / "timing-bin/comparison-then", "core-markdown"),
    ("now", B / "timing-bin/comparison-now", "base-markdown"),
    ("now-oldprofile", B / "timing-bin/comparison-now-oldprofile", "base-markdown"),
    ("inkmark", "ruby", "inkmark"),
]
ROUNDS = 5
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
            output = subprocess.check_output(cmd, cwd=H, text=True)
            after = os.getloadavg()
            for line in output.splitlines():
                r = json.loads(line)
                r.update(label=label, round=round_, load_before=before, load_after=after, wall=time.time() - started)
                log.write(json.dumps(r) + "\n")
            log.flush()
            print(f"round {round_} {label:15} {name:22} load {before[0]:.2f}->{after[0]:.2f}", flush=True)
