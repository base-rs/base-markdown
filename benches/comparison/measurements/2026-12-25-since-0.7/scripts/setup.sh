#!/bin/bash
# usage: setup.sh WORK HARNESS_BUNDLE HOST: copy what time.py needs to HOST:~/base-markdown-perf, which must not exist,
# and nothing else: WORK/bin's binaries, with bin/driver-v070b a copy of bin/driver-v070, WORK/workloads/*.md,
# WORK/sets/*.json as harness/data, the comparison harness's adapter.rb, Gemfile and Gemfile.lock at main, and the
# installed bundle from HARNESS_BUNDLE (vendor/bundle and .bundle/config, gems built for Ruby 4.0.5 that link only
# libc, libm and libgcc), and the scripts. Prints every file it created there to ~/base-markdown-perf/created.txt.
set -eu
WORK=$1; BUNDLE=$2; HOST=$3; S=$(cd "$(dirname "$0")" && pwd); B=$(cd "$S/../../.." && pwd)
ssh "$HOST" 'test ! -e ~/base-markdown-perf && mkdir -p ~/base-markdown-perf/bin ~/base-markdown-perf/workloads ~/base-markdown-perf/harness/data ~/base-markdown-perf/data ~/base-markdown-perf/scripts'
scp -q "$WORK"/bin/* "$HOST":base-markdown-perf/bin/
ssh "$HOST" 'cp ~/base-markdown-perf/bin/driver-v070 ~/base-markdown-perf/bin/driver-v070b'
scp -q "$WORK"/workloads/*.md "$HOST":base-markdown-perf/workloads/
scp -q "$WORK"/sets/*.json "$HOST":base-markdown-perf/harness/data/
scp -q "$B/adapter.rb" "$B/Gemfile" "$B/Gemfile.lock" "$HOST":base-markdown-perf/harness/
tar -C "$BUNDLE" -cf - vendor/bundle .bundle/config | ssh "$HOST" 'tar -C ~/base-markdown-perf/harness -xf -'
scp -q "$S"/*.py "$S"/*.sh "$HOST":base-markdown-perf/scripts/
ssh "$HOST" 'cd ~/base-markdown-perf && find . -type f | sort > created.txt && echo ./created.txt >> created.txt && wc -l < created.txt && du -sh .'
