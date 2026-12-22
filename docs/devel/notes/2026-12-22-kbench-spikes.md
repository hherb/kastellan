# kbench spikes (2026-12-22)

Throwaway experiments for the model benchmark (`docs/superpowers/specs/2026-12-22-model-benchmark-design.md`,
plan 1 tasks 1 and 2). Plan 2 is written from this note. Host: the DGX Spark, tree at `dc3af536`
(`feat/web-local-endpoints`), debug build.

## A second instance

**Verdict: an isolated instance is cheap.** A second `kastellan` daemon with its own Postgres cluster runs
beside the live one, launched straight from the binary. Bring-up takes about two seconds, a clean stop a tenth of
a second, and nothing of the live instance was touched. The recipe is below.

The live target was **not** stopped for this spike. Two answers are therefore not measured: start-up with the live
target stopped (nothing found suggests it differs), and what a full benchmark load on the shared GPU does to the
live instance (the design stops the live target during a run for that reason).

### Recipe

```sh
B=$HOME/.local/share/kastellan-bench
mkdir -p $B/{pg,state,artifacts,logs}
cp -r ~/.local/share/kastellan/prompts $B/prompts
cp -r ~/.local/share/kastellan/seeds   $B/seeds

# 1. A cluster of its own. --username must be the OS user (peer auth); the default "kastellan" does not work.
kastellan-db-init --data-dir $B/pg/data --username "$USER"            # 0.64 s
/usr/lib/postgresql/18/bin/pg_ctl -D $B/pg/data -l $B/logs/postgres.log -w start   # 0.11 s

# 2. The daemon, from a clean environment. Never source the live env files.
env -i HOME="$HOME" USER="$USER" PATH="$PATH" XDG_RUNTIME_DIR="$XDG_RUNTIME_DIR" \
    DBUS_SESSION_BUS_ADDRESS="$DBUS_SESSION_BUS_ADDRESS" \
    KASTELLAN_DATA_DIR=$B/pg/data KASTELLAN_STATE_DIR=$B/state KASTELLAN_ARTIFACTS_ROOT=$B/artifacts \
    KASTELLAN_PROMPTS_DIR=$B/prompts KASTELLAN_L0_RULES_FILE=$B/seeds/memory/l0_meta_rules.toml \
    KASTELLAN_EGRESS_FORCE_ROUTING=1 \
    KASTELLAN_LLM_LOCAL_URL=… KASTELLAN_LLM_LOCAL_MODEL=… KASTELLAN_LLM_EMBEDDING_URL=… \
    KASTELLAN_LLM_EMBEDDING_MODEL=… KASTELLAN_LLM_TIMEOUT_MS=… KASTELLAN_PLANNER_MODE=notebook \
    KASTELLAN_LLM_GUARD_URL=… KASTELLAN_LLM_GUARD_MODEL=… KASTELLAN_LLM_GUARD_TAU=… \
    'KASTELLAN_WEB_LOCAL_ENDPOINTS=["127.0.0.1:18711"]' \
    target/debug/kastellan

# 3. Every CLI call names the bench cluster. Without the key it talks to the LIVE agent.
KASTELLAN_DATA_DIR=$B/pg/data kastellan-cli ask "…"

# 4. Tear down: SIGTERM the daemon (0.10 s), then pg_ctl -D $B/pg/data stop.
```

### Answers

| Question | Answer | How it was checked |
| --- | --- | --- |
| Does the daemon start with the live target running? | Yes. Boot to "scheduler spawned" took 0.9 s, including all migrations on the empty cluster. | Boot log timestamps 00:18:17.607 → 00:18:18.486. |
| With it stopped? | Not measured (see above). | |
| Which paths, sockets or ports collide? | None, once `KASTELLAN_DATA_DIR`, `KASTELLAN_STATE_DIR` and `KASTELLAN_ARTIFACTS_ROOT` are set and the Matrix and email keys are left unset. The daemon listens on no TCP port and has no control socket. Sidecar scratch directories under `/tmp` carry the daemon's PID. | Source reading, then the run: live `MainPID` unchanged, `NRestarts=0`, no scratch directory left behind. |
| What collides if a key is forgotten? | `KASTELLAN_DATA_DIR` unset: the second daemon joins the **live** database (migrates it, sweeps and claims its tasks). `KASTELLAN_STATE_DIR` unset: both write the live audit mirror. `KASTELLAN_ARTIFACTS_ROOT` unset: task ids restart at 1 and adopt the live `~/.kastellan/artifacts/<id>` directories. The Matrix store ignores `KASTELLAN_STATE_DIR`. | Source reading only; deliberately not tried. |
| Does `kastellan-cli ask` with `KASTELLAN_DATA_DIR` set reach the bench instance and only it? | Yes. The CLI reaches a daemon only through Postgres, so the key alone chooses the instance. | Bench task 1 completed; the live `max(tasks.id)` stayed at 655 before and after. |
| Does the guard have to be started for it, and can it share the live guard? | It does not have to be started: the daemon is only a client, and with the guard keys unset the tier is off. It can share the live guard by URL. Sharing is contention only, but a guard timeout fails open, so heavy bench load on a shared guard can weaken the live instance's screening. | Boot log "guard tier configured" against the live `127.0.0.1:8081`; three asks completed. |
| What do `memory l1 add` and `tools allowlist add` do against the bench cluster? | They write to it and only to it. | Bench: `inserted id=3`, `added web-fetch en.wikipedia.org`. Live: 13 L1 rows and 4 allowlist rows before and after. |
| How long do bring-up and tear-down take? | Bring-up about 1.7 s (db-init 0.64 s, Postgres 0.11 s, daemon 0.9 s). Daemon stop 0.10 s. The directory is 44 MB. | Timed in the shell. |
| Does one no-tool `ask` complete? | Yes: "What is 17 times 23?" → "17 × 23 = 391." in 24 s. | CLI output. |

### What else the run showed

- **A declared local endpoint works end to end in a real daemon.** With
  `KASTELLAN_WEB_LOCAL_ENDPOINTS=["127.0.0.1:18711"]` and a one-page `python3 -m http.server` on that port, "Fetch
  the page http://127.0.0.1:18711/fact.html and tell me the keeper's code word and the year…" was answered
  correctly in 16 s, force-routed. The proxy audited it:
  `egress.allowed {"host":"127.0.0.1","port":18711,"reason":"ok","worker":"web-fetch"}`.
- **An undeclared local port is refused.** "Fetch the page http://127.0.0.1:8081/health…" (the guard's port)
  failed its step with `POLICY_DENIED`, and the agent's answer named the one declared address as the only local
  one it may use, so the planner is reading the advertised line.
- **A malformed key leaves the tools unregistered and says why.** My first launcher passed the env file through
  `xargs`, which strips the JSON quotes. Boot log: `worker misconfigured; skipping … KASTELLAN_WEB_LOCAL_ENDPOINTS:
  value is not a JSON array of strings: "[127.0.0.1:18711]"`, for both `web-fetch` and `web-research`. A bench
  launcher must pass env values verbatim. systemd's `EnvironmentFile=` does (a quote matters only as the value's
  first character; `supervisor/src/env_file.rs`).
- The unit, not the env file, sets `KASTELLAN_EGRESS_FORCE_ROUTING=1`. A hand launch without it runs unforced.
- The daemon opens the live `~/.config/kastellan/kastellan.env.local` at boot, only to compare it with its own
  environment. Expect a "operator overlay NOT fully applied" warning; nothing is applied from it.
- Running from `target/debug` logs an error that the install directory is group-writable. A benchmark should run
  the installed binaries, or a copy in a directory with normal permissions.
- A fresh cluster has no allowlists, no L1 memory, no secrets, and python-exec, mail and gliner-relex are off until
  their keys are set. The benchmark's set-up step has to provide all of it.
- Never run `kastellan-cli install`, `uninstall` or `matrix …` for the bench instance: they act on the live units
  and the live Matrix store whatever `KASTELLAN_DATA_DIR` says.
