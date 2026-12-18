#!/bin/sh
# measure.sh BINARY WORKLOAD WRITES: user-space instructions per byte the writer writes, from the
# difference between WRITES writes and none, so that parsing and normalizing are not counted.
set -eu
none=$(perf stat -x, -e instructions:u "$1" "$2" 0 2>&1)
some=$(perf stat -x, -e instructions:u "$1" "$2" "$3" 2>&1)
a=$(echo "$none" | awk -F, '/instructions/ {print $1}')
b=$(echo "$some" | awk -F, '/instructions/ {print $1}')
n=$(echo "$some" | awk '/^BYTES/ {print $2}')
awk -v w="$2" -v a="$a" -v b="$b" -v k="$3" -v n="$n" \
	'BEGIN { printf "%-12s %8.1f instructions per byte (%d bytes)\n", w, (b - a) / k / n, n }'
