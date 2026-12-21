#!/usr/bin/env bash
# Build the daemon's gliner-relex venv at <venv_dir>: non-editable, stamped.
#
# Usage: build-daemon-venv.sh <venv_dir>      (an absolute path)
#
# install.sh runs this for the venv the daemon spawns the worker from. The e2e
# that boots that shape (core/tests/gliner_relex_e2e/installed_venv.rs, issue
# 1088) runs it too, so what is tested is built by the lines that install.
# Builds from the checkout this script sits in. Idempotent; safe to re-run.

set -euo pipefail

[ $# -eq 1 ] || {
  echo "usage: $0 <venv_dir>" >&2
  exit 2
}
VENV_DIR="$1"

command -v uv >/dev/null 2>&1 || {
  echo "error: uv is required (install: https://docs.astral.sh/uv/getting-started/installation/)" >&2
  exit 1
}

# uv would resolve a relative path against $WORKER_DIR, the stamp script
# against the caller's cwd: two different venvs.
case "$VENV_DIR" in
  /*) ;;
  *)
    echo "error: <venv_dir> must be an absolute path (got '$VENV_DIR')" >&2
    exit 1
    ;;
esac

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
WORKER_DIR="$REPO_ROOT/workers/gliner-relex"

# Never rebuild an editable venv non-editable: it is a checkout's test venv
# (this one's, synced by install.sh just before, or another's), named by an
# override in the install shape before #1081. Read from the PEP 610 flag the
# daemon reads (venv_freshness::is_editable). One that cannot be read (grep's
# exit 2) is refused too: it does not say the venv is safe to rebuild.
for flag in "$VENV_DIR"/lib/*/site-packages/kastellan_worker_gliner_relex-*.dist-info/direct_url.json; do
  [ -e "$flag" ] || continue
  rc=0
  grep -qE '"editable": *true' "$flag" || rc=$?
  [ "$rc" -eq 1 ] && continue
  if [ "$rc" -ne 0 ]; then
    echo "error: cannot read $flag, so cannot tell whether $VENV_DIR is a checkout's venv" >&2
    exit 1
  fi
  echo "error: $VENV_DIR holds an editable install of the worker (a checkout's test" >&2
  echo "  venv). Unset KASTELLAN_GLINER_RELEX_VENV_DIR to build the daemon's venv at the" >&2
  echo "  default, and remove its line from kastellan.env.local so the daemon uses that one." >&2
  exit 1
done

# --no-editable copies the worker into the venv, so the jail needs no read
# access to the checkout (#1081). --reinstall-package because the version never
# changes (0.0.1): without it a re-run keeps the old copy of the worker's code
# (measured). uv links packages from its cache, so this venv costs little disk
# beside the checkout's when the cache is on the same filesystem.
# Snapshot the build inputs BEFORE uv reads them, so the stamp committed below
# records what the venv was built from even if the checkout changes mid-build.
bash "$REPO_ROOT/scripts/workers/stamp-venv-source.sh" snapshot \
  "$WORKER_DIR" "$VENV_DIR" src pyproject.toml uv.lock
echo ">>> uv sync (non-editable) to $VENV_DIR"
(cd "$WORKER_DIR" && UV_PROJECT_ENVIRONMENT="$VENV_DIR" \
  uv sync --locked --no-editable --reinstall-package kastellan-worker-gliner-relex)

SHIM="$VENV_DIR/bin/kastellan-worker-gliner-relex"
if [ ! -x "$SHIM" ]; then
  echo "error: console-script shim not found at $SHIM - uv sync failed" >&2
  exit 2
fi

# Record what this venv was built from (the snapshot taken before uv): the
# daemon refuses the worker at boot once the checkout's copy of these differs
# (issue 1087).
bash "$REPO_ROOT/scripts/workers/stamp-venv-source.sh" commit "$VENV_DIR"
