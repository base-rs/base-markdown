#!/bin/bash
# usage: BASE_MARKDOWN=<checkout> WORK=<directory> HARNESS=<commit> build.sh NAME=COMMIT[:FEATURES]...
# Export each commit with git archive to WORK/src/NAME, and build against it, each in a fresh target directory:
# - the instruction gate's driver, the library's own examples/instructions.rs built in its package as the gate builds it,
#   as WORK/bin/instructions-NAME, whose counts per workload are the gate's;
# - the stage driver, with the cargo FEATURES given (`buffer` where the library has `Buffer`), as WORK/bin/driver-NAME;
# - the comparison harness's adapter, from HARNESS's benches/comparison, the same source for every library, as
#   WORK/bin/comparison-NAME. A library without `Buffer` builds it with harness-without-buffer.patch, which removes the
#   adapter's `base-markdown-buffer` engine and nothing else.
# Builds run one after another under nice -n 19; existing binaries are kept.
set -u
S=$(cd "$(dirname "$0")" && pwd)
REPO=${BASE_MARKDOWN:?set BASE_MARKDOWN to a base-markdown checkout}
WORK=${WORK:?set WORK to a directory outside the checkout}
HARNESS=${HARNESS:?set HARNESS to the commit whose comparison harness to build}
mkdir -p "$WORK/src" "$WORK/drv" "$WORK/harness" "$WORK/bin" "$WORK/target"
for spec in "$@"; do
  name=${spec%%=*}; rest=${spec#*=}; commit=${rest%%:*}; features=""; [ "$rest" != "$commit" ] && features=${rest#*:}
  rm -rf "$WORK/src/$name" "$WORK/drv/$name" "$WORK/harness/$name"
  mkdir -p "$WORK/src/$name" "$WORK/drv/$name" "$WORK/harness/$name"
  git -C "$REPO" archive "$commit" | tar -x -m -C "$WORK/src/$name"
  echo "$name: $(git -C "$REPO" rev-parse "$commit")" >> "$WORK/revisions.txt"
  # The gate's driver.
  (cd "$WORK/src/$name" && CARGO_TARGET_DIR="$WORK/target/gate-$name" nice -n 19 \
    cargo build --release --locked --example instructions > "$WORK/src/$name.gate.log" 2>&1) &&
    cp "$WORK/target/gate-$name/release/examples/instructions" "$WORK/bin/instructions-$name" &&
    echo "instructions-$name built" || echo "instructions-$name FAILED: $(grep -m1 -A3 '^error' "$WORK/src/$name.gate.log" | tr '\n' ' ' | cut -c1-300)"
  # The driver.
  cp -r "$S/driver/src" "$WORK/drv/$name/"
  sed "s|^base-markdown = { path = \"[^\"]*\" }|base-markdown = { path = \"$WORK/src/$name\" }|" "$S/driver/Cargo.toml" \
    > "$WORK/drv/$name/Cargo.toml"
  cp "$WORK/src/$name/Cargo.lock" "$WORK/drv/$name/"
  (cd "$WORK/drv/$name" && CARGO_TARGET_DIR="$WORK/target/drv-$name" nice -n 19 \
    cargo build --release --features "$features" > build.log 2>&1) &&
    cp "$WORK/target/drv-$name/release/driver" "$WORK/bin/driver-$name" && echo "driver-$name built" ||
    echo "driver-$name FAILED: $(grep -m1 -A3 '^error' "$WORK/drv/$name/build.log" | tr '\n' ' ' | cut -c1-300)"
  # The harness's adapter, at HARNESS, against this library.
  git -C "$REPO" archive "$HARNESS" benches/comparison/src benches/comparison/Cargo.toml benches/comparison/Cargo.lock |
    tar -x -m -C "$WORK/harness/$name" --strip-components=2
  case " $features " in *" buffer "*) ;; *) patch -s -d "$WORK/harness/$name" -p1 < "$S/harness-without-buffer.patch" ;; esac
  sed -i "s|^base-markdown = { path = \"[^\"]*\"|base-markdown = { path = \"$WORK/src/$name\"|" "$WORK/harness/$name/Cargo.toml"
  # Offline rather than locked: the lockfile records HARNESS's own library, whose version another library's differs from,
  # so cargo updates that entry, and the change is kept as Cargo.lock.diff.
  cp "$WORK/harness/$name/Cargo.lock" "$WORK/harness/$name/Cargo.lock.recorded"
  (cd "$WORK/harness/$name" && CARGO_TARGET_DIR="$WORK/target/harness-$name" nice -n 19 \
    cargo build --release --offline --bin markdown-comparison > build.log 2>&1) &&
    cp "$WORK/target/harness-$name/release/markdown-comparison" "$WORK/bin/comparison-$name" &&
    echo "comparison-$name built" ||
    echo "comparison-$name FAILED: $(grep -m1 -A3 '^error' "$WORK/harness/$name/build.log" | tr '\n' ' ' | cut -c1-300)"
  diff -u "$WORK/harness/$name/Cargo.lock.recorded" "$WORK/harness/$name/Cargo.lock" > "$WORK/harness/$name/Cargo.lock.diff"
  rm -rf "$WORK/target/gate-$name" "$WORK/target/drv-$name" "$WORK/target/harness-$name"
done
