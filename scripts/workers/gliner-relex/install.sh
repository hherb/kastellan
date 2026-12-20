#!/usr/bin/env bash
# Operator setup for the gliner-relex worker.
# Idempotent; safe to re-run.

set -euo pipefail

# ----- pre-flight -----
command -v uv >/dev/null 2>&1 || {
  echo "error: uv is required (install: https://docs.astral.sh/uv/getting-started/installation/)" >&2
  exit 1
}

if command -v hf >/dev/null 2>&1; then
  HF=hf
elif command -v huggingface-cli >/dev/null 2>&1; then
  HF=huggingface-cli
else
  echo "error: hf or huggingface-cli is required (pip install huggingface_hub)" >&2
  exit 1
fi

# ----- paths -----
REPO_ROOT="$(git rev-parse --show-toplevel)"
WORKER_DIR="$REPO_ROOT/workers/gliner-relex"
# The installer's share root (core::install::plan::assets_dir_for). The
# daemon defaults to VENV_DIR and to the model's snapshot under WEIGHTS_DIR
# (core/src/workers/gliner_relex/resolve.rs). Not $KASTELLAN_DATA_DIR: the
# installed env sets that to the Postgres cluster dir, and nothing belongs
# inside it (#976).
SHARE_DIR="$HOME/.local/share/kastellan"
# An exported override wins, as it does for the daemon, so the venv it runs is
# the one stamped below (issue 1092). An empty one counts as unset, as there;
# one of spaces only is refused below with any other relative path.
VENV_DIR="${KASTELLAN_GLINER_RELEX_VENV_DIR:-$SHARE_DIR/workers/gliner-relex/.venv}"
WEIGHTS_DIR="$SHARE_DIR/workers/gliner-relex/weights"

if [ ! -d "$WORKER_DIR" ]; then
  echo "error: $WORKER_DIR not found; run from a checkout of the kastellan repo" >&2
  exit 1
fi

# The daemon needs an absolute path, and uv would resolve a relative one
# against $WORKER_DIR while every other line here uses the caller's cwd.
case "$VENV_DIR" in
  /*) ;;
  *)
    echo "error: KASTELLAN_GLINER_RELEX_VENV_DIR must be an absolute path (got '$VENV_DIR')" >&2
    exit 1
    ;;
esac

# The checkout's venv: editable, with the dev tools. The test suites use it.
echo ">>> uv sync in $WORKER_DIR"
(cd "$WORKER_DIR" && uv sync --all-extras)

# Never rebuild an editable venv non-editable: it is a checkout's test venv
# (this one, just synced, or another's), named by an override in the install
# shape before #1081. Checked after the sync so a fresh checkout is caught too,
# by the PEP 610 flag the daemon reads (venv_freshness::is_editable).
if grep -qsE '"editable": *true' \
  "$VENV_DIR"/lib/*/site-packages/kastellan_worker_gliner_relex-*.dist-info/direct_url.json; then
  echo "error: $VENV_DIR holds an editable install of the worker (a checkout's test" >&2
  echo "  venv). Unset KASTELLAN_GLINER_RELEX_VENV_DIR to build the daemon's venv at the" >&2
  echo "  default, and remove its line from kastellan.env.local so the daemon uses that one." >&2
  exit 1
fi

# The daemon's venv (#1081). --no-editable copies the worker into the venv, so
# the jail needs no read access to the checkout. --reinstall-package because
# the version never changes (0.0.1): without it a re-run keeps the old copy of
# the worker's code (measured). uv links packages from its cache, so the second
# venv costs little disk when the cache is on the same filesystem.
# Snapshot the build inputs BEFORE uv reads them, so the stamp committed below
# records what the venv was built from even if the checkout changes mid-install.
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

echo ">>> ensuring $WEIGHTS_DIR"
mkdir -p "$WEIGHTS_DIR"

echo ">>> downloading multi-v1.0 to $WEIGHTS_DIR/multi-v1.0"
"$HF" download knowledgator/gliner-relex-multi-v1.0 \
  --local-dir "$WEIGHTS_DIR/multi-v1.0"

if [ "${KASTELLAN_GLINER_RELEX_INSTALL_LARGE:-0}" = "1" ]; then
  echo ">>> downloading large-v0.5 to $WEIGHTS_DIR/large-v0.5"
  "$HF" download knowledgator/gliner-relex-large-v0.5 \
    --local-dir "$WEIGHTS_DIR/large-v0.5"
fi

# ----- license-chain sanity check -----
# multi-v1.0 ships `gliner_config.json` (not a plain `config.json`) and
# `model.safetensors`; both must be present for the worker to load.
for required in gliner_config.json model.safetensors; do
  if [ ! -f "$WEIGHTS_DIR/multi-v1.0/$required" ]; then
    echo "error: $required not found at $WEIGHTS_DIR/multi-v1.0 - download failed" >&2
    exit 2
  fi
done

echo
echo "ok: daemon venv at $VENV_DIR (tests use $WORKER_DIR/.venv)"
echo "ok: weights at $WEIGHTS_DIR/multi-v1.0"
echo "To enable in the daemon, add KASTELLAN_GLINER_RELEX_ENABLE=1 to"
echo "~/.config/kastellan/kastellan.env.local and restart kastellan."
echo "The daemon defaults to both paths above; a KASTELLAN_GLINER_RELEX_VENV_DIR or"
echo "_WEIGHTS_DIR line from an earlier install still wins, and can be removed (or,"
echo "unless it names a checkout's venv, export the VENV_DIR one before running this"
echo "script, so it builds there)."
echo "The daemon venv holds a copy of the worker: re-run this script after a checkout"
echo "update that changes the worker. Until then the daemon refuses it (ERROR: the venv is stale)."
