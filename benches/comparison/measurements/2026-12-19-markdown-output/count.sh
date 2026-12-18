#!/bin/bash
# count.sh BIN ENGINE PROFILE FILE K: user-space instructions per conversion, K conversions minus none.
n() { REPEAT=$5 perf stat -x, -e instructions:u "$1" repeat "$2" "$3" "$4" 2>&1 >/dev/null | awk -F, '/instructions/ {print $1}'; }
a=$(n "$1" "$2" "$3" "$4" 0); b=$(n "$1" "$2" "$3" "$4" "$5")
echo $(( (b - a) / $5 ))
