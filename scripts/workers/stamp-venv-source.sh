#!/usr/bin/env bash
# Record what an installed (non-editable) worker venv was built from (issue 1087).
#
# Usage: stamp-venv-source.sh snapshot <worker_dir> <venv_dir> <input>...
#        stamp-venv-source.sh commit <venv_dir>
#
# A non-editable venv holds a COPY of the worker's code, so updating the
# checkout changes nothing the daemon runs until the worker's install.sh runs
# again. At boot the daemon (core/src/workers/venv_freshness.rs) compares
# <venv_dir>/kastellan-built-from/tree/ with the checkout byte for byte and
# refuses the worker when they differ.
#
# Two steps, so the stamp records the checkout as the build READ it:
#   snapshot  BEFORE the build: copy each <input> (a top-level name in
#             <worker_dir>, e.g. src, pyproject.toml, uv.lock) and the absolute
#             <worker_dir> into a staging dir beside the venv. A checkout edited
#             during the build then reads as stale (a false refusal), never as
#             fresh (a stale worker that registers).
#   commit    AFTER the build succeeded: move the staged copy into the venv.
#
# The staging dir sits beside the venv, not in it, because a build may recreate
# the venv dir.

set -euo pipefail

usage() {
  echo "usage: $0 snapshot <worker_dir> <venv_dir> <input>..." >&2
  echo "       $0 commit <venv_dir>" >&2
  exit 2
}

[ $# -ge 2 ] || usage
MODE="$1"
shift

staging() { printf '%s.kastellan-built-from.new' "${1%/}"; }

case "$MODE" in
  snapshot)
    [ $# -ge 3 ] || usage
    WORKER_DIR="$(cd "$1" && pwd)"
    VENV_DIR="$2"
    NEW="$(staging "$VENV_DIR")"
    shift 2
    # Every input is checked before anything is written.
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
    rm -rf "$NEW"
    mkdir -p "$NEW/tree"
    for input in "$@"; do
      cp -R "$WORKER_DIR/$input" "$NEW/tree/"
    done
    printf '%s\n' "$WORKER_DIR" > "$NEW/source"
    echo "ok: snapshot of $WORKER_DIR ($*) staged for $VENV_DIR"
    ;;
  commit)
    [ $# -eq 1 ] || usage
    VENV_DIR="$1"
    NEW="$(staging "$VENV_DIR")"
    if [ ! -d "$NEW/tree" ] || [ ! -f "$NEW/source" ]; then
      echo "error: no snapshot staged at $NEW (run the snapshot step before the build)" >&2
      exit 2
    fi
    STAMP="$VENV_DIR/kastellan-built-from"
    # The staged copy is complete, so an interrupted snapshot never leaves a
    # half-copied tree. An interrupt between these two lines leaves no stamp,
    # which the daemon logs at boot as "not checked"; re-run install.sh.
    rm -rf "$STAMP"
    mv "$NEW" "$STAMP"
    echo "ok: stamped $VENV_DIR as built from $(cat "$STAMP/source")"
    ;;
  *) usage ;;
esac
