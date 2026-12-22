"""usage: run.py BIN WORKLOADS OUT BEFORE AFTER [ROUNDS]

Measure `to_markdown` and `normalize_markdown` on each workload of WORKLOADS (`workloads.sh`'s directory), with the
drivers BIN/driver-NAME and BIN/driver-NAME-count that `build.sh` built for the revisions named BEFORE and AFTER, and
write one JSON line for each measurement to OUT:

- `count`: the third call's allocations, growths, bytes requested and peak heap, by the counting build;
- `instructions`: the call's user-space instructions under callgrind, with `--toggle-collect` on the driver's
  `measured`, which holds the call alone;
- `time`: the harness's method, under `perf stat -e page-faults:u` for the process's page faults, pinned to CPU 2, in
  ROUNDS rounds (5), each in both of glibc's allocator modes: `default`, malloc as it is, and `fixed`, with
  `GLIBC_TUNABLES=glibc.malloc.mmap_threshold=131072`, which keeps the threshold from adapting. Within a round each
  workload and call runs the two revisions one after the other, in an order that alternates by round, after
  waiting, for up to ten minutes, until the CPUs that share CPU 2's L3 cache are busy with less than half a CPU of
  work over two seconds. Each line holds the load average before the process, how long it waited, and the work that
  other processes did while it ran, on CPU 2 and on its cache's CPUs: their busy time less the driver's task clock,
  in CPUs on average.

With ONLY=time in the environment, only the timing runs.
"""
import json, os, subprocess, sys, tempfile, time

BIN, WORKLOADS, OUT, BEFORE, AFTER = sys.argv[1:6]
ROUNDS = int(sys.argv[6]) if len(sys.argv) > 6 else 5
CALLS = ["to_markdown", "normalize_markdown"]
CPU = "2"
SHARED = [int(cpu) for part in open(f"/sys/devices/system/cpu/cpu{CPU}/cache/index3/shared_cpu_list").read().split(",")
          for cpu in (range(int(part.split("-")[0]), int(part.split("-")[-1]) + 1))]
TICK = 1 / os.sysconf("SC_CLK_TCK")
presets = dict(line.split() for line in open(f"{WORKLOADS}/presets.tsv"))
workloads = sorted(presets, key=lambda name: os.path.getsize(f"{WORKLOADS}/{name}.md"))
out = open(OUT, "a")


def load():
    return float(open("/proc/loadavg").read().split()[0])


def busy():
    """Seconds each CPU has been busy, by CPU."""
    seconds = {}
    for line in open("/proc/stat"):
        name, *fields = line.split()
        if name.startswith("cpu") and name != "cpu":
            ticks = list(map(int, fields))
            seconds[int(name[3:])] = (sum(ticks) - ticks[3] - ticks[4]) * TICK
    return seconds


def wait_quiet():
    """Wait until the CPUs sharing CPU 2's cache are busy less than half a CPU over two seconds, for up to ten
    minutes, and return the seconds waited."""
    started = time.monotonic()
    while time.monotonic() - started < 600:
        before = busy(); time.sleep(2); after = busy()
        if sum(after[cpu] - before[cpu] for cpu in SHARED) / 2 < 0.5:
            break
    return round(time.monotonic() - started, 1)


def emit(record):
    out.write(json.dumps(record) + "\n")
    out.flush()


def driver(revision, count=False):
    return f"{BIN}/driver-{revision}" + ("-count" if count else "")


def run(arguments, env=None):
    return subprocess.run(arguments, capture_output=True, text=True, check=True, env=env)


for revision in ([] if os.environ.get("ONLY") == "time" else [BEFORE, AFTER]):
    for workload in workloads:
        path = f"{WORKLOADS}/{workload}.md"
        for call in CALLS:
            fields = run([driver(revision, True), call, presets[workload], path, "count"]).stdout.split()
            allocations, growths, requested, peak, written = map(int, fields)
            emit({"kind": "count", "revision": revision, "workload": workload, "call": call,
                  "bytes_in": os.path.getsize(path), "bytes_out": written, "allocations": allocations,
                  "growths": growths, "requested": requested, "peak": peak})
            with tempfile.TemporaryDirectory() as directory:
                output = f"{directory}/callgrind.out"
                run(["valgrind", "--tool=callgrind", f"--callgrind-out-file={output}", "--toggle-collect=driver::measured",
                     driver(revision), call, presets[workload], path, "once"])
                totals = [line for line in open(output) if line.startswith(("summary:", "totals:"))]
                instructions = int(totals[-1].split()[1])
            emit({"kind": "instructions", "revision": revision, "workload": workload, "call": call,
                  "instructions": instructions})
        print(f"{revision} {workload}: counted", file=sys.stderr, flush=True)

for number in range(ROUNDS):
    order = [BEFORE, AFTER] if number % 2 == 0 else [AFTER, BEFORE]
    for workload in workloads:
        path = f"{WORKLOADS}/{workload}.md"
        for call in CALLS:
            for mode in ["default", "fixed"]:
                env = dict(os.environ)
                env.pop("GLIBC_TUNABLES", None)
                if mode == "fixed":
                    env["GLIBC_TUNABLES"] = "glibc.malloc.mmap_threshold=131072"
                waited = wait_quiet()
                for revision in order:
                    before = load()
                    with tempfile.NamedTemporaryFile("r", suffix=".perf") as perf:
                        cpus, started = busy(), time.monotonic()
                        result = run(["perf", "stat", "-x,", "-o", perf.name, "-e", "page-faults:u,task-clock:u",
                                      "taskset", "-c", CPU, driver(revision), call, presets[workload], path, "time"],
                                     env)
                        wall, after = time.monotonic() - started, busy()
                        counters = {line.split(",")[2]: float(line.split(",")[0]) for line in perf
                                    if line.count(",") > 2 and line.split(",")[0].replace(".", "").isdigit()}
                    own = counters["task-clock:u"] / 1000
                    other = lambda cpus_: max(0.0, sum(after[c] - cpus[c] for c in cpus_) - own) / wall
                    ms, written = result.stdout.split()
                    emit({"kind": "time", "revision": revision, "workload": workload, "call": call, "mode": mode,
                          "round": number, "ms": float(ms), "bytes_out": int(written),
                          "faults": int(counters["page-faults:u"]), "load": before, "waited": waited,
                          "other_cpu": round(other([int(CPU)]), 3), "other_cache": round(other(SHARED), 3)})
    print(f"round {number} done, load {load()}", file=sys.stderr, flush=True)
