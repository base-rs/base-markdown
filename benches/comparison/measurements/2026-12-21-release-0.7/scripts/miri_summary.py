# usage: miri_summary.py [data/miri.txt] [timed CPUs, as 2-7]: where the busy miri threads ran while timing, from the
# samples that time_html.py takes every few seconds, against the timed cores, their SMT siblings and their CCD.
import collections, sys

path = sys.argv[1] if len(sys.argv) > 1 else "data/miri.txt"
low, high = map(int, (sys.argv[2] if len(sys.argv) > 2 else "2-7").split("-"))
timed = set(range(low, high + 1))
siblings = {cpu + 16 for cpu in timed}
ccd0 = set(range(0, 8)) | set(range(16, 24))
rows = [line.split() for line in open(path)]
samples = len({row[0] for row in rows})
cpus = collections.Counter(int(row[3]) for row in rows)
threads = {row[2] for row in rows}
on = lambda cores: sum(n for cpu, n in cpus.items() if cpu in cores)
print(f"{samples} samples of {len(threads)} busy miri threads; thread samples by CPU: {dict(sorted(cpus.items()))}")
print(f"on the timed CPUs {sorted(timed)}: {on(timed)}; on their SMT siblings: {on(siblings)};"
      f" elsewhere on CCD 0: {on(ccd0 - timed - siblings)}; on CCD 1: {on(set(range(32)) - ccd0)}")
