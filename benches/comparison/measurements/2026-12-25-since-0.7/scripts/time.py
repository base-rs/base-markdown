"""usage: time.py P [ROUNDS]

Time v0.7.0 against `main` on hana, from the directory P that setup.sh fills, in ROUNDS rounds (10), each in both of
glibc's allocator modes: `default`, malloc as it is, and `fixed`, `GLIBC_TUNABLES=glibc.malloc.mmap_threshold=131072`,
which keeps the threshold from adapting. Two parts, interleaved in each round:

- **Stages:** each workload alone, one process for each stage, by the stage driver of each revision: `v070`, `v070b`,
  a byte-identical copy of `v070` that gives the noise floor, and `main`; and beside HTML, `main`'s warm `Buffer` and
  Inkmark through the comparison harness's Ruby adapter (not for `extensions`, which needs the default preset);
- **Sets:** HTML through the comparison harness's own `bench` action on its six sets, as the release measurement timed
  them, for `v070`, `main`, `main`'s `base-markdown-buffer` and Inkmark.

Every timed process runs under the host lock, `( flock 9 && exec ... ) 9</tmp/base-benchmark-host.lock` as hana's
notes give it, and `taskset -c 2`, under `perf stat -e page-faults:u,task-clock:u`. Within a round each group runs its
variants one after another, in an order rotated each round and reversed every other round, after waiting, for up to
two minutes, until the host's other work is under one CPU over a second. Each line of P/data/timings.jsonl holds a
process's result, with the load average before it and the other processes' work on CPU 2 and its sibling, CPU 6,
while it ran; every CPU's frequency is sampled every five seconds into P/data/frequency.txt."""
import json, os, subprocess, sys, tempfile, threading, time
from pathlib import Path

P = Path(sys.argv[1]).expanduser()
ROUNDS = int(sys.argv[2]) if len(sys.argv) > 2 else 10
CPU, SIBLING = 2, 6
LOCK = "/tmp/base-benchmark-host.lock"
RUBY = str(Path("~/.rubies/ruby-4.0.5/bin").expanduser())
PROFILES = {"readme": "cm", "mixed-100k": "cm", "mixed-1m": "cm", "mixed-3m": "cm", "commonmark-spec": "cm",
            "light": "cm", "stara": "cm", "gfm-100k": "gfm", "rust-readme": "gfm", "clap-readme": "gfm",
            "tokio-changelog": "gfm", "rust-nll-rfc": "gfm", "awesome-rust-readme": "gfm", "extensions": "default"}
HARNESS = {"cm": "commonmark", "gfm": "gfm"}
SETS = [("bench-commonmark", "commonmark"), ("bench-gfm", "gfm"), ("bench-real-gfm", "gfm"),
        ("bench-real-commonmark", "commonmark"), ("bench-attention", "commonmark"), ("bench-mixed-3m", "commonmark")]
MODES = {"default": None, "fixed": "glibc.malloc.mmap_threshold=131072"}
H = P / "harness"


def stage(revision, name):
    return lambda workload, preset: [str(P / f"bin/driver-{revision}"), name, preset, str(P / f"workloads/{workload}.md"),
                                     "time"]


def harness(revision, engine):
    return lambda path, profile: [str(P / f"bin/comparison-{revision}"), "bench", engine, profile, str(path)]


def inkmark(path, profile):
    return ["bundle", "exec", "ruby", str(H / "adapter.rb"), "inkmark", "bench", profile, str(path)]


def busy():
    """Seconds each CPU has been busy, by CPU."""
    seconds = {}
    for line in open("/proc/stat"):
        name, *fields = line.split()
        if name.startswith("cpu") and name != "cpu":
            ticks = list(map(int, fields))
            seconds[int(name[3:])] = (sum(ticks) - ticks[3] - ticks[4]) / os.sysconf("SC_CLK_TCK")
    return seconds


def wait_quiet():
    started = time.monotonic()
    while time.monotonic() - started < 120:
        before = busy(); time.sleep(1); after = busy()
        if sum(after[c] - before[c] for c in after) < 1:
            break
    return round(time.monotonic() - started, 1)


done = threading.Event()


def sample_frequency():
    with open(P / "data/frequency.txt", "a") as out:
        while not done.is_set():
            mhz = [line.split(":")[1].strip() for line in open("/proc/cpuinfo") if line.startswith("cpu MHz")]
            out.write(f"{time.time():.0f} {' '.join(mhz)}\n")
            out.flush()
            done.wait(5)


log = open(P / "data/timings.jsonl", "a")


def measure(record, command, mode):
    env = dict(os.environ, PATH=f"{RUBY}:{os.environ['PATH']}")
    env.pop("GLIBC_TUNABLES", None)
    if MODES[mode]:
        env["GLIBC_TUNABLES"] = MODES[mode]
    with tempfile.NamedTemporaryFile("r", suffix=".perf") as perf:
        locked = ["sh", "-c", f'( flock 9 && exec "$@" ) 9<{LOCK}', "sh", "perf", "stat", "-x,", "-o", perf.name,
                  "-e", "page-faults:u,task-clock:u", "taskset", "-c", str(CPU)] + command
        load, cpus, started = os.getloadavg()[0], busy(), time.monotonic()
        output = subprocess.run(locked, cwd=H, env=env, capture_output=True, text=True, check=True).stdout
        wall, after = time.monotonic() - started, busy()
        counters = {line.split(",")[2]: float(line.split(",")[0]) for line in perf
                    if line.count(",") > 2 and line.split(",")[0].replace(".", "").isdigit()}
    own = counters["task-clock:u"] / 1000
    other = max(0.0, sum(after[c] - cpus[c] for c in (CPU, SIBLING)) - own) / wall
    record.update(mode=mode, faults=int(counters["page-faults:u"]), load=load, other_cpu=round(other, 3),
                  wall=round(wall, 2))
    lines = output.strip().splitlines()
    if record["part"] == "stages" and record["variant"] != "inkmark":
        log.write(json.dumps(dict(record, ms=float(lines[0]))) + "\n")
    else:
        for line in lines:
            result = json.loads(line)
            log.write(json.dumps(dict(record, document=result["document"], ms=result["median_seconds"] * 1000)) + "\n")
    log.flush()


def order(variants, number):
    shift = number % len(variants)
    rotated = variants[shift:] + variants[:shift]
    return rotated[::-1] if number % 2 else rotated


threading.Thread(target=sample_frequency, daemon=True).start()
print(f"start {time.strftime('%F %T')} load {os.getloadavg()}", flush=True)
for number in range(ROUNDS):
    for workload, preset in PROFILES.items():
        for name in ["events", "parse", "html", "normalize", "markdown"]:
            variants = [(r, stage(r, name)) for r in ["v070", "v070b", "main"]]
            if name == "html":
                variants.append(("buffer", stage("main", "buffer")))
                if preset in HARNESS:
                    variants.append(("inkmark", inkmark))
            for mode in MODES:
                waited = wait_quiet()
                for variant, command in order(variants, number):
                    if variant == "inkmark":
                        argv = command(H / f"data/alone-{workload}.json", HARNESS[preset])
                    else:
                        argv = command(workload, preset)
                    measure({"part": "stages", "round": number, "workload": workload, "preset": preset,
                             "stage": name, "variant": variant, "waited": waited}, argv, mode)
    for name, profile in SETS:
        engines = [("v070", harness("v070", "base-markdown")), ("main", harness("main", "base-markdown")),
                   ("buffer", harness("main", "base-markdown-buffer")), ("inkmark", inkmark)]
        for mode in MODES:
            waited = wait_quiet()
            for variant, command in order(engines, number):
                measure({"part": "sets", "round": number, "set": name, "variant": variant, "waited": waited},
                        command(H / f"data/{name}.json", profile), mode)
    print(f"round {number} done {time.strftime('%T')} load {os.getloadavg()[0]:.2f}", flush=True)
done.set()
print(f"end {time.strftime('%F %T')} load {os.getloadavg()}", flush=True)
