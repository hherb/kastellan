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

## A second localmail

**Verdict.** It works, with no change to localmail or Kastellan. A second localmail (commit `24636e5`, server 0.3.0)
ran beside the live one with its own config, database, attachment root, port, certificate and key, and took a
50-message mbox pair. Kastellan's debug mail worker returned the right messages, bodies and PDF text from it, both
directly over loopback HTTP and through the egress proxy with TLS interception, and the live shape gate passed against
it. Import plus extraction plus embedding took about 5.4 s for 50 messages and 6 min for 5 000 (measured, not
extrapolated), nearly all of it CPU embedding. The benchmark design has to allow for four search behaviours listed
under the table: an exclusive `date_to`, filters on the `Date:` header, PDF text that keywords cannot find, and rank
searches that never come back empty.

### Recipe

Everything is under `B=~/.local/share/kastellan-bench/localmail`; Postgres is the bench cluster (18.7, pgvector 0.8.7
available), over its unix socket. No separate cluster was needed.

```bash
# $B/config.toml (0600)
[database]
dsn = "postgresql:///localmail_bench?host=<bench pg>/data/sockets&port=5432&user=<os user>"
[attachments]
root = "<B>/attachments"
[secrets]                        # default is the OS keyring; keep the bench out of it
backend = "file"
file_path = "<B>/secrets.json"
[serve]
supervise_daemon = false         # default true: serve would start an IMAP daemon and bind a control socket in XDG_RUNTIME_DIR
runtime_dir = "<B>/run"
session_signing_key = "<random, 32+ chars>"   # both keys needed, or /v1/admin/* is not mounted
state_signing_key = "<random, 32+ chars>"
[imports]
roots = ["<B>/mbox"]
[search]
fastembed_cache_dir = "<B>/fastembed"
[mcp]
enabled = false

# $B/lm.sh: the only way localmail was run (not `uv run`, which may sync the venv)
exec env -i HOME="$HOME" USER="$USER" PATH=/usr/bin:/bin LANG=C.UTF-8 PYTHONDONTWRITEBYTECODE=1 PYTHONUNBUFFERED=1 \
  LOCALMAIL_CONFIG=$B/config.toml HF_HUB_OFFLINE=1 \
  ~/src/localmail/.venv/bin/localmail --config "$B/config.toml" "$@"

python3 -I $B/gen_mbox.py $B/mbox                    # inbox.mbox 39 + sent.mbox 11
createdb -h <bench pg>/data/sockets localmail_bench
cp -r ~/.cache/fastembed $B/fastembed                # 1.2 GB ONNX model
$B/lm.sh init-db                                     # 0.8 s; creates the vector extension
$B/lm.sh add-api-user bench-admin --admin --password-stdin < $B/admin.pw
$B/lm.sh serve --bind 127.0.0.1 --port 18743 --tls-cert $B/tls/cert.pem --tls-key $B/tls/key.pem &   # makes the cert
# archive account ($B/make_account.py): POST /v1/auth/login {username,password} -> <token>, then with that bearer
#   POST /v1/admin/accounts {"name":"bench-archive","email_address":"robin.vale@example.org","auth_method":"archive"}
$B/lm.sh add-api-key kastellan-bench --grant bench-archive > $B/mail-token && chmod 600 $B/mail-token   # no expiry
for f in inbox sent; do $B/lm.sh import $B/mbox/$f.mbox --account bench-archive --kind mbox; done
$B/lm.sh extract-backfill && $B/lm.sh embed-backfill && $B/lm.sh search-status

# shape gate
KASTELLAN_MAIL_ENDPOINT=https://127.0.0.1:18743 KASTELLAN_MAIL_TOKEN=<key> bash scripts/mail/live-shape-gate.sh
# worker over stdio; `http` needs a second `serve --port 18744 --no-tls`
python3 -I $B/drive_worker.py http
python3 -I $B/drive_worker.py proxied
```

For a force-routed bench daemon the matching settings should be `KASTELLAN_MAIL_ENDPOINT=https://127.0.0.1:18743`,
`KASTELLAN_MAIL_TOKEN_FILE=<B>/mail-token` and `KASTELLAN_EGRESS_UPSTREAM_EXTRA_CA={"127.0.0.1":"<B>/tls/cert.pem"}`.
That is read from `core/src/install/plan.rs`; the bench daemon was not run against this localmail. The CA map is keyed
by host only, so it would also apply to any other worker allowed to reach `127.0.0.1`.

### Questions

| Question | Answer | How it was checked |
| --- | --- | --- |
| Does it report `api_minor` >= 6? | Yes, exactly 1.6. | `GET /v1/version` on the bench instance; `mail-live` gate passed (1 test, 0 skips). |
| How is an archive account created without an IMAP login? | `POST /v1/admin/accounts` with `auth_method: "archive"` and an admin's bearer token (no CSRF token on that path). localmail's own `create_account()` called from Python also works. The README's CLI route (`auth_method = "archive"` in `config.toml`, then `add-account`) fails config validation. | HTTP route used for the 50-message database, the Python function for the 5 000-message one; the README route was run and gave two pydantic errors (`imap_host` required; `auth_method` must be `password` or `oauth2`). |
| Is the received date taken from the `From ` line, and in which zone? | Yes, read as **UTC**. A line holding Sydney wall-clock time is stored 11 h late. A line ending in a numeric offset (`... 2026 +1100`) does not parse and the received date is NULL. | Three probe messages, `messages.internal_date` read from the database; `importer/sources.py`. |
| Do forwarded duplicates stay two messages? | Yes. Three messages carrying the same PDF (original and two forwards, different Message-IDs) stayed three messages sharing one stored blob. The same Message-ID in both files becomes **one** message in both folders, so 50 mbox entries gave 49 messages. | Import counters (`sent`: inserted=10, skipped_dup=1), blob and label tables, worker search. |
| Does text come back for a hand-written PDF, and what does a minimal one need? | Yes, exactly, with line breaks. Needed: header, catalog, pages, page, uncompressed content stream, a Type1 Helvetica font in the page's `/Resources`, a trailer with `/Root`, and a `startxref` line. The xref table may be wrong or absent and `/Length` wrong. No `startxref`: error. No font resource: empty text. | Worker `mail.get_attachment_text` on two PDFs; broken variants run through localmail's `LightweightExtractor` (pypdf 6.21.4). In the real pipeline a failed or empty PDF goes on to docling, which was not exercised. |
| Does search need the embedding model, which one, and does it contend for the GPU? | Yes: without it `serve` starts but every search is a 503, including keyword-only `sort=date`. Model: `embeddinggemma` (300M ONNX, 768 dimensions), run **in-process by fastembed on the CPU**; Ollama is not used. No GPU contention. It does use about 3.6 of 20 cores and 2 GB RAM while embedding. The effect of that on planner speed is not determined (not measured). | Extra instance with an empty model directory; onnxruntime lists no CUDA provider; `nvidia-smi` showed no localmail process during embedding; `ps`. |
| Time for 50, and for 5 000? | See the next table. | `time` around each command; the 5 000 were really run, in a second database. |
| Did anything need a change to localmail? | No. The README's archive-account instruction is wrong for this version, but there is a working route. | This run. |

| Step (wall time, includes process start) | 50 entries | 5 000 entries |
| --- | --- | --- |
| Import, both files | 0.65 s | 9.6 s |
| Extraction | 0.32 s (3 PDFs) | 0.73 s (300 PDFs) |
| Embedding and language detection | 4.5 s (52 chunks) | 5 min 45 s (5 200 chunks, about 15/s) |

The 5 000 are the same 50 repeated 100 times with new Message-IDs and distinct PDFs. Bodies are one short paragraph,
one chunk each; longer mail makes more chunks and takes longer.

### What else the run showed

- **`date_to` is exclusive.** `date_from` = `date_to` = 2026-11-02 returned nothing although two messages have that
  date; `date_to` 2026-11-03 found both.
- **Date filters use the `Date:` header, not the received date**, so a message without that header matches no date
  filter. The day boundary fell at Sydney midnight, which fits the Postgres session time zone (`Australia/Sydney`
  here); a reproducible bench should pin that setting.
- **PDF text is only found by meaning, not by keyword.** A word that occurs only in a PDF (`blackbutt`) gave no hits
  with `sort=date`. Under the default sort an exact PDF code (`QX7-KLM`) ranked its own message third.
- **Default-sort searches do not come back empty.** The nonsense query `zzzqqq` returned hits, so a "no such mail"
  task cannot rely on an empty result.
- **Worker transport.** Directly against the self-signed HTTPS port the worker fails (`-32002 transport`), as it trusts
  public roots only. HTTP on loopback works, and so does HTTPS through the egress proxy with the bench certificate as
  extra CA (localmail's generated certificate was accepted). One proxied request logged `mitm_failed: tunnel copy:
  Broken pipe` although every call returned a correct answer; the cause is not determined.
- **How the worker was run.** By hand, with the seccomp profile and Landlock paths core would derive, but without
  bwrap. `mail_e2e`'s force-routed live test was not run because it starts a Postgres systemd unit.
- **Default paths to avoid.** `serve` without `--tls-cert`/`--tls-key` uses `~/.config/localmail/tls/`, hence the
  explicit flags.
- **`>From ` stays escaped.** Python's `mailbox` writes a body line starting `From ` as `>From `, and localmail stores
  it that way. Generated bodies should avoid such lines.
- **Re-import is idempotent:** a second import of `inbox.mbox` inserted 0 and skipped 39.

Left in place: databases `localmail_bench` and `localmail_bench_5k`, and all files under `B` (5 000-message run in
`B/5k`). The bench `serve` processes are stopped.
