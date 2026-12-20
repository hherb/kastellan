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
# the one stamped below (issue 1092). A blank one counts as unset, as there.
VENV_DIR="${KASTELLAN_GLINER_RELEX_VENV_DIR:-$SHARE_DIR/workers/gliner-relex/.venv}"
WEIGHTS_DIR="$SHARE_DIR/workers/gliner-relex/weights"

if [ ! -d "$WORKER_DIR" ]; then
  echo "error: $WORKER_DIR not found; run from a checkout of the kastellan repo" >&2
  exit 1
fi

# An override naming the checkout's own editable venv (the install shape before
# #1081) must not be rebuilt non-editable: the test suites need it editable.
if [ -d "$VENV_DIR" ] && [ -d "$WORKER_DIR/.venv" ] &&
  [ "$(cd "$VENV_DIR" && pwd -P)" = "$(cd "$WORKER_DIR/.venv" && pwd -P)" ]; then
  echo "error: KASTELLAN_GLINER_RELEX_VENV_DIR names the checkout's editable venv" >&2
  echo "  ($VENV_DIR). Unset it to build the daemon's venv at the default, and remove" >&2
  echo "  its line from kastellan.env.local so the daemon uses that one." >&2
  exit 1
fi

# The checkout's venv: editable, with the dev tools. The test suites use it.
echo ">>> uv sync in $WORKER_DIR"
(cd "$WORKER_DIR" && uv sync --all-extras)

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
echo "_WEIGHTS_DIR line from an earlier install still wins, and can be removed (or"
echo "export the VENV_DIR one before running this script, so it builds there)."
echo "The daemon venv holds a copy of the worker: re-run this script after a checkout"
echo "update that changes the worker. Until then the daemon refuses it (ERROR: the venv is stale)."
