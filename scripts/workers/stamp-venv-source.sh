#!/usr/bin/env bash
# Record what an installed (non-editable) worker venv was built from (issue 1087).
#
# Usage: stamp-venv-source.sh <worker_dir> <venv_dir> <input>...
#
# A non-editable venv holds a COPY of the worker's code, so updating the
# checkout changes nothing the daemon runs until the worker's install.sh runs
# again. This script copies each <input> (a top-level name in <worker_dir>,
# e.g. src, pyproject.toml, uv.lock) into <venv_dir>/kastellan-built-from/tree/
# and writes the absolute <worker_dir> to <venv_dir>/kastellan-built-from/source.
# At boot the daemon (core/src/workers/venv_freshness.rs) compares that copy
# with the checkout byte for byte and refuses the worker when they differ.
#
# Run it AFTER the venv is built: a stamp claims the venv holds these inputs.

set -euo pipefail

if [ $# -lt 3 ]; then
  echo "usage: $0 <worker_dir> <venv_dir> <input>..." >&2
  exit 2
fi

WORKER_DIR="$(cd "$1" && pwd)"
VENV_DIR="$2"
shift 2

# Every input is checked before the venv is touched.
for input in "$@"; do
  case "$input" in
    */*|.|..|"")
      # The daemon compares top-level names only: `cp -R a/b` would land at tree/b.
      echo "error: input '$input' must be a top-level name in $WORKER_DIR" >&2
      exit 2 ;;
  esac
  if [ ! -e "$WORKER_DIR/$input" ]; then
    echo "error: $WORKER_DIR/$input not found" >&2
    exit 2
  fi
done

STAMP="$VENV_DIR/kastellan-built-from"
# Built beside the stamp and renamed into place, so an interrupted run never
# leaves a half-copied tree that reads as "these sources changed".
NEW="$STAMP.new"
rm -rf "$NEW"
mkdir -p "$NEW/tree"
for input in "$@"; do
  cp -R "$WORKER_DIR/$input" "$NEW/tree/"
done
printf '%s\n' "$WORKER_DIR" > "$NEW/source"

rm -rf "$STAMP"
mv "$NEW" "$STAMP"
echo "ok: stamped $VENV_DIR as built from $WORKER_DIR ($*)"
