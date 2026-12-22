#!/bin/bash
# usage: BASE_MARKDOWN=<checkout> WORK=<directory> build.sh NAME=COMMIT...
# Export each commit with git archive to WORK/src/NAME, build the driver against it in a fresh
# target directory, with and without its counting allocator, and keep the binaries as WORK/bin/driver-NAME and
# WORK/bin/driver-NAME-count. Builds run one after another under nice -n 19; existing binaries are kept.
set -u
S=$(cd "$(dirname "$0")" && pwd)
REPO=${BASE_MARKDOWN:?set BASE_MARKDOWN to a base-markdown checkout}
WORK=${WORK:?set WORK to a directory outside the checkout}
mkdir -p "$WORK/src" "$WORK/drv" "$WORK/bin" "$WORK/target"
for spec in "$@"; do
  name=${spec%%=*}; commit=${spec#*=}
  [ -x "$WORK/bin/driver-$name" ] && [ -x "$WORK/bin/driver-$name-count" ] && { echo "$name cached"; continue; }
  rm -rf "$WORK/src/$name" "$WORK/drv/$name" && mkdir -p "$WORK/src/$name" "$WORK/drv/$name"
  git -C "$REPO" archive "$commit" | tar -x -C "$WORK/src/$name"
  cp -r "$S/driver/src" "$WORK/drv/$name/"
  sed "s|^base-markdown = { path = \"[^\"]*\" }|base-markdown = { path = \"$WORK/src/$name\" }|" "$S/driver/Cargo.toml" \
    > "$WORK/drv/$name/Cargo.toml"
  cp "$WORK/src/$name/Cargo.lock" "$WORK/drv/$name/"
  for features in "" count; do
    suffix=${features:+-$features}
    (cd "$WORK/drv/$name" && CARGO_TARGET_DIR="$WORK/target/$name$suffix" nice -n 19 \
      cargo build --release --features "$features" > "build$suffix.log" 2>&1) &&
      cp "$WORK/target/$name$suffix/release/driver" "$WORK/bin/driver-$name$suffix" &&
      echo "$name$suffix built from $(git -C "$REPO" rev-parse --short=8 "$commit")" ||
      echo "$name$suffix FAILED: $(grep -m1 -A3 '^error' "$WORK/drv/$name/build$suffix.log" | tr '\n' ' ' | cut -c1-200)"
    rm -rf "$WORK/target/$name$suffix"
  done
done
