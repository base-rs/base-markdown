#!/bin/bash
# usage: BASE_MARKDOWN=<checkout> build_rev.sh <commit | name=commit>...
# Export each commit with git archive to src/<name> in the work directory (the parent of this script's directory),
# generate its driver with gen_driver.py and build it in a fresh target directory, keeping the binary as bin/drv-<name>
# and, of the export, only src/ and the manifests. <name> defaults to c-<first 8 digits of the commit>. Builds run one
# after another under nice -n 19 with CARGO_BUILD_JOBS=8; existing binaries are kept.
set -u
H=$(cd "$(dirname "$0")/.." && pwd)
REPO=${BASE_MARKDOWN:?set BASE_MARKDOWN to a base-markdown checkout with full history}
export CARGO_BUILD_JOBS=${CARGO_BUILD_JOBS:-8}
mkdir -p "$H/src" "$H/drv" "$H/bin" "$H/target"
for spec in "$@"; do
  case $spec in
    *=*) name=${spec%%=*}; commit=${spec#*=} ;;
    *) commit=$spec; name=c-$(git -C "$REPO" rev-parse --short=8 "$commit") ;;
  esac
  [ -x "$H/bin/drv-$name" ] && { echo "$name cached"; continue; }
  rm -rf "$H/src/$name" && mkdir -p "$H/src/$name"
  git -C "$REPO" archive "$commit" src Cargo.toml Cargo.lock | tar -x -C "$H/src/$name"
  python3 "$H/scripts/gen_driver.py" "$name" > /dev/null || { echo "$name: generating the driver failed"; continue; }
  cp "$H/src/$name/Cargo.lock" "$H/drv/$name/" 2>/dev/null
  (cd "$H/drv/$name" && CARGO_TARGET_DIR="$H/target/$name" nice -n 19 cargo build --release --offline > build.log 2>&1)
  if cp "$H/target/$name/release/drv" "$H/bin/drv-$name" 2>/dev/null; then
    echo "$name built"
  else
    echo "$name FAILED: $(grep -m1 -A3 '^error' "$H/drv/$name/build.log" | tr '\n' ' ' | cut -c1-200)"
  fi
  rm -rf "$H/target/$name"
done
