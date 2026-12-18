"""Time every engine on every workload in three rounds, alternating engine order, with immutable
executables built beforehand; raw JSON lines go to raw/, with the load average around each process."""
import json, os, subprocess, sys, time
from pathlib import Path

B = Path(__file__).resolve().parent
H = B / "harness-now"
SETS = [("bench-commonmark", "commonmark"), ("bench-gfm", "gfm"), ("bench-real-gfm", "gfm"),
        ("bench-real-commonmark", "commonmark"), ("bench-attention", "commonmark")]
# (label, executable or ruby, engine name)
MARKDOWN = [
    ("ours-now", "now", "base-markdown-output"),
    ("ours-now-normalize", "now", "base-markdown-normalize"),
    ("ours-before", "before", "base-markdown-output"),
    ("ours-before-normalize", "before", "base-markdown-normalize"),
    ("comrak", "now", "comrak-output"),
    ("inkmark", "ruby", "inkmark-output"),
]
HTML = [("ours-html", "now", "base-markdown"), ("comrak-html", "now", "comrak"), ("inkmark-html", "ruby", "inkmark")]
ENGINES = MARKDOWN + HTML
out = B / "raw" / "timings.jsonl"
log = open(out, "a")


def load():
    return os.getloadavg()


for round_ in range(3):
    order = ENGINES if round_ % 2 == 0 else list(reversed(ENGINES))
    if round_ == 2:
        order = ENGINES[len(ENGINES) // 2:] + ENGINES[:len(ENGINES) // 2]
    for label, exe, engine in order:
        for name, profile in SETS:
            path = H / "data" / f"{name}.json"
            if exe == "ruby":
                cmd = ["bundle", "exec", "ruby", str(H / "adapter.rb"), engine, "bench", profile, str(path)]
            else:
                cmd = [str(B / "bin" / f"comparison-{exe}"), "bench", engine, profile, str(path)]
            before = load()
            started = time.time()
            output = subprocess.check_output(cmd, cwd=H, text=True)
            after = load()
            for line in output.splitlines():
                r = json.loads(line)
                r.update(label=label, round=round_, load_before=before, load_after=after, wall=time.time() - started)
                log.write(json.dumps(r) + "\n")
            log.flush()
            print(f"round {round_} {label:22} {name:22} load {before[0]:.2f}->{after[0]:.2f}", flush=True)
