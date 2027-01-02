# Operator environment settings

`kastellan-cli install` **regenerates** `~/.config/kastellan/kastellan.env` from
its CLI flags every time it runs. Any key you add to that file is dropped on the
next deploy, and any value you tune there reverts to the flag default.

Put operator settings in `~/.config/kastellan/kastellan.env.local` instead.

- The installer **never writes** that file.
- Its values **win**: both backends apply environment files in order, later
  overriding earlier, and the overlay is listed second.
- It is optional — if it does not exist, nothing changes.
- Give it `0600` permissions, like the file it sits beside.

## Example

```sh
cat > ~/.config/kastellan/kastellan.env.local <<'EOF'
KASTELLAN_LLM_LOCAL_MODEL=gemma4:26b-a4b-it-q8_0-ctx64k
KASTELLAN_MAIL_ENDPOINT=https://10.0.0.3:8443
KASTELLAN_MAIL_TOKEN_FILE=/home/you/.config/kastellan/mail-token
KASTELLAN_MATRIX_PEERS=@you:your-homeserver
EOF
chmod 600 ~/.config/kastellan/kastellan.env.local
```

Every key above is one the installer has no flag for, or one it would reset —
which is exactly why they belong here rather than in `kastellan.env`.

## What the file may contain

The grammar is systemd's `EnvironmentFile=`, and the macOS backend implements
the same subset, so one overlay behaves identically on both platforms:

| you write | the daemon gets |
| --- | --- |
| `A=plain` | `plain` |
| `A="a b"` or `A='a b'` | `a b` — surrounding quotes are stripped |
| `A='  x  '` | `  x  ` — whitespace *inside* quotes is kept |
| `A=  c  ` | `c` — whitespace outside them is trimmed |
| `A=f"g` | `f"g` — a quote that is not the first character is literal |
| `A="a` | `a` — a leading quote is stripped even with no closing one |
| `# A=x`, `; A=x` | ignored, both are comments |
| `export A=x` | **ignored** — write `A=x`, not shell syntax |
| `A="a b" # note` | `a b# note` — see the warning below |
| `A="a b"x y` | `a bx y` — a value continues past its closing quote |
| `A="a" "b" c` | `abc` — adjacent quoted sections concatenate, no separator |

> ⚠️ **`#` starts a comment only at the start of a line.** Appending one to a
> value does not comment anything out: systemd keeps the text as part of the
> value and merely drops the whitespace run right after the closing quote, so
> `A="a b" # note` sets `A` to `a b# note` — not `a b`. This is systemd's
> behaviour, matched deliberately (measured, [#552]) rather than a kastellan
> quirk, and it applies on macOS too. **Put comments on their own line.**

> ⚠️ **Only a space or a tab counts as whitespace here.** A non-breaking space
> (U+00A0) does not — it stays in the value, and a key carrying one declares
> **nothing at all**. This bites when a line is pasted out of rendered
> documentation, a web page or a chat window, which is exactly how the block
> above might reach your file. The symptom is a startup line naming a key you
> believe you set:
>
> ```
> operator overlay NOT fully applied: … — 1 of 5 keys did not reach this process: KASTELLAN_MAIL_ENDPOINT
> ```
>
> or an `N lines ignored` count where you expected none. `cat -A` shows it:
> a normal space prints as a space, a non-breaking one as `M-BM-`. Retype the
> line rather than re-pasting it.

> ⚠️ **Save the file as UTF-8.** A value that is not valid UTF-8 (a path with an
> accented letter, in a file saved as Latin-1) does not reach a supervised
> daemon at all. systemd will not start a unit whose `kastellan.env` holds one
> (`Failed to load environment files: Invalid argument` in the journal), and it
> drops a `kastellan.env.local` that holds one **whole**, every key of it: the
> daemon starts on the generated file alone and logs
> `operator overlay: … UNREADABLE`. On macOS `kastellan-cli install` stops on
> such a file. `file kastellan.env.local` answers `ASCII text` or `UTF-8 text`
> for a file that is safe.
>
> A daemon started by hand, and `kastellan-cli` always, inherit whatever their
> shell holds. Both stop at once when any `KASTELLAN_*` key there has such a
> value, before they read a setting, and name the keys on stderr ([#1126]):
> the daemon exits 1, `kastellan-cli` exits 2 whatever it was asked to do.
> Write the value as UTF-8 or `unset` the key. This holds for a key nothing
> reads any more, and for a path: a directory whose name is not UTF-8 cannot
> be given in a setting.

[#552]: https://github.com/hherb/kastellan/issues/552
[#1126]: https://github.com/hherb/kastellan/issues/1126

Backslash line-continuations and C-style escapes inside quotes are *not*
supported; a value needing either is out of contract on both platforms.

## The planner mode

The planner always runs the task notebook (#922): it writes its own step list,
works one step per turn, and keeps its notes and findings in the
`task_notebook` table. Each turn's prompt stays bounded however many tool
results the task gathers. `KASTELLAN_PLANNER_MODE` may be unset (the usual
case) or `notebook`. The older `classic` loop retired in #993:
`KASTELLAN_PLANNER_MODE=classic` stops the daemon at boot, naming the
retirement, rather than running a different loop than the file says. Any
other value (the match is exact and lower-case: `Notebook` is refused) stops
it too, naming the key.

While a task runs, `kastellan-cli tasks correct <id> "<text>"` adds an operator
correction: the next turn shows it to the planner, and it joins the instruction
the reviewer checks every later call against.

The planner can also `sift` a list (#922): one step that reads
every candidate (each read reviewed, as one plan), keeps the ones a short
per-item model call says match, with the fields it extracts, in the task's
scrapbook, and lets the answer show them as a table built by code. Four knobs:

- `KASTELLAN_SIFT_MAX_READS` (default `64`, the per-plan cap) — the most reads
  one sift may make on one page of a search, and the most items of it it looks at, read or not; more candidates take several sifts. A value above 64 raises
  the cap for a sift's plan only; there is no upper bound, so keep it near the
  default (every read's result is held in memory for the turn).
- `KASTELLAN_SIFT_BATCH` (default `8`, from `1` to `16`) — how many items one
  model call decides. A call costs a reasoning model several seconds whatever it
  is asked, so eight items a call take a long list about four times as fast. The
  price is isolation: the items of a call are in one prompt, so a hostile mail
  can try to speak for its neighbours (see `docs/threat-model.md`). `1` gives
  every item a call of its own.
- `KASTELLAN_SIFT_MAX_PAGES` (default `5`, from `1` to `20`) — how many pages of
  its search one sift goes through by itself. It goes on only while the last page
  kept something (an empty first page does not stop it), and the pages after the first take at most about half of the
  time the task had left. Each page is one more reviewed search and one more
  reviewed plan of up to `KASTELLAN_SIFT_MAX_READS` reads, so this number is how
  much one call of the planner can set going. `1` keeps a sift to the page the
  planner fetched.
- `KASTELLAN_SIFT_READ_METHODS` (default
  `mail.get_message,mail.get_attachment_text,handoff.fetch`) — the methods a
  sift may read with, comma-separated `tool.method`. Each must be an advertised
  method, except the built-in `handoff.fetch`; `sift` itself and skills are
  never allowed. Unset, the default keeps only the methods that are
  advertised (with no mail worker, just `handoff.fetch`). The planner sees the
  list the daemon runs with, as the `sift` entry's `allowed` line in its
  `<tools>`.

A bad value of any of them stops the daemon at boot, naming the key. If a method you
listed is spelled right, its tool was not registered: an earlier `worker
disabled; skipping` or `worker misconfigured; skipping` line says why. A key set to
the empty string (`KASTELLAN_SIFT_MAX_READS=`) is a bad value, not unset.

## Model sampling lives on the backend

The planner and the sift sorter send **no `temperature`** (since #1068), so
each model runs with whatever sampling its server is configured with. Set the
model vendor's recommended values there, not in kastellan:

- **Ollama:** in the model's Modelfile (`PARAMETER temperature …`,
  `top_p`, `top_k`, `min_p`), then `ollama create` a tag from it and name that
  tag in `KASTELLAN_LLM_LOCAL_MODEL`. The same Modelfile is where a larger
  context (`num_ctx`) goes.
- **oMLX:** in the model's settings in oMLX's admin UI.
- **vLLM / SGLang / llama.cpp:** the server's own sampling defaults or flags.

Greedy decoding (`temperature: 0`) is what made one reasoning model loop
until it ran out of tokens; at the vendor's sampling it stopped. The guard
tier is the exception and keeps `temperature: 0`: its score is read from the
probabilities of a single token, and must be reproducible.

Two related keys, both in this file:

- `KASTELLAN_LLM_DISABLE_THINKING` (default `1`) and
  `KASTELLAN_LLM_THINKING_SWITCH` (`chat_template_kwargs`, or
  `reasoning_effort` — **the only one Ollama honours**). The reference hosts
  run with thinking on (`KASTELLAN_LLM_DISABLE_THINKING=0`).
- `KASTELLAN_LLM_TIMEOUT_MS` (default `180000`). With thinking on, raise it a
  lot; the reference hosts use `600000`.
- `KASTELLAN_LLM_THINK_TIMEOUT_MS` (unset by default: no limit). The most
  time, in milliseconds, one planner turn may spend thinking. A turn that
  reaches it is asked again once without thinking, and the task goes on.
  How long a model thinks about one turn is mostly chance: the same prompt,
  sent again, took the reference host's model from 37 s to 485 s. The value
  must be at least `10000` and below `KASTELLAN_LLM_TIMEOUT_MS`, or the
  daemon refuses to start. Measured at `90000` on the benchmark's mail
  questions: one planner call in ten was cut, every cut turn went on and no
  call ran past 92 s, but the run was neither faster nor better, because
  the thinking of a cut call is thrown away. So it is a bound on the worst
  turn, not a way to speed a task up, and no value is recommended yet. The
  developer manual's chapter 13 has the numbers and a query that counts the
  cut turns.
- `KASTELLAN_LLM_ROUTINE_EFFORT` (unset by default; `low`, `medium` or
  `high`) — how hard the planner's routine turns (read a result, tick, make
  the next call) ask the model to think. Unset, nothing is sent and the model
  thinks as much as it likes, which on a reasoning model is where most of a
  task's time can go. The turns that plan, replan and write the answer are
  not touched. It only works where the backend takes the word: it needs
  `KASTELLAN_LLM_THINKING_SWITCH=reasoning_effort` and
  `KASTELLAN_LLM_DISABLE_THINKING=0`, and the daemon refuses to start on any
  other combination or any other value. Try it on a benchmark run before
  setting it live: what an effort does differs from model to model. ⚠️ Set
  it only together with `KASTELLAN_LLM_THINK_TIMEOUT_MS`: at `low` one turn
  in sixteen was seen to loop until the token cap, and at `medium` two turns
  of one benchmark run did, five minutes each for nothing. Measured on the
  benchmark's mail questions, `medium` with a limit of `90000` took a
  quarter off the planner's time with a score that could not be told from
  the one before; `medium` by itself did not. One question with no answer
  was answered wrong both times `medium` was on. No value is recommended
  yet; the developer manual's chapter 13 has the table.

## Local web endpoints

`KASTELLAN_WEB_LOCAL_ENDPOINTS` names services on this machine that `web.fetch`
and `web.research` may reach over plain `http`, such as an offline knowledge
base. It is a JSON array of literal loopback `ip:port` strings, written bare in
this file:

```sh
KASTELLAN_WEB_LOCAL_ENDPOINTS=["127.0.0.1:18711"]
```

IPv6 is written `["[::1]:18712"]`. Unset or empty declares nothing. A hostname,
`localhost`, a non-loopback address (private ranges included), port 0, a missing
port, the IPv4-mapped form (`[::ffff:127.0.0.1]:…`) or anything that is not a
JSON array of strings rejects the whole key: the daemon then registers neither
tool and logs `worker misconfigured; skipping` with the reason. A launcher that
strips the inner double quotes produces such a value.

**A local search service.** `web.research` follows a search hit to a declared
endpoint only when its search endpoint is itself declared:

```sh
KASTELLAN_WEB_LOCAL_ENDPOINTS=["[::1]:18712"]
KASTELLAN_WEB_RESEARCH_ENDPOINT=http://[::1]:18712/search
```

Such an endpoint needs no `tool_allowlists` row. From any other search, a hit
that names a declared endpoint is listed as not fetched (`refused: local
endpoint … named by a search that is not a declared local endpoint`). A search
through the search-broker (`KASTELLAN_WEB_RESEARCH_USE_SEARCH_BROKER=1`) counts
as public. Declaring a search endpoint says that its results are local, so do
not declare a SearXNG that searches the public web: its results could then send
`web.research` to any path on every declared endpoint.

**Beside an extra CA.** `KASTELLAN_EGRESS_UPSTREAM_EXTRA_CA` is keyed by
address, whatever the port. A local endpoint on an address that holds an extra
CA (a localmail's certificate on `127.0.0.1`, say) keeps a web tool that also
reaches any other host from ever starting. The daemon does not register such a
tool: it logs `worker misconfigured; skipping`, naming both keys. Serve and
declare the endpoint on the other loopback address (`[::1]:<port>`), and move
`KASTELLAN_WEB_RESEARCH_ENDPOINT` with it if that names the same service.

**Without a search endpoint.** `web-search` and `web-research` are registered
only when their own endpoint is set (`KASTELLAN_WEB_SEARCH_ENDPOINT`,
`KASTELLAN_WEB_RESEARCH_ENDPOINT`): unset logs `worker disabled; skipping`, and
an endpoint the worker would refuse at its start logs `worker misconfigured;
skipping`. For `web-research` the endpoint's host needs a `tool_allowlists` row
unless it is a declared local endpoint or goes through the search-broker.

A tool that is not registered has no advertised methods, so a
`KASTELLAN_SIFT_READ_METHODS` that lists one of them stops the daemon at boot.

Declare only read-only services, never one with authority such as Postgres or
the guard. The other cautions are in the user manual,
[Local web addresses](../user/manual/04-setup-and-run.md#local-web-addresses-for-example-an-offline-knowledge-base).
The daemon reads the key at start; see "When it takes effect" below.

## Python worker environments

The two Python workers find their environments under the installer's share
root, `~/.local/share/kastellan/`, by default:

| worker | default venv | default weights | set up by |
| --- | --- | --- | --- |
| gliner-relex | `workers/gliner-relex/.venv` | `workers/gliner-relex/weights/<model>` (`multi-v1.0` by default) | `scripts/workers/gliner-relex/install.sh` |
| browser-driver | `workers/browser-driver/.venv` (Chromium inside it) | — | `scripts/workers/browser-driver/install.sh` |

So once its install script has run, `KASTELLAN_GLINER_RELEX_ENABLE=1` (or
`KASTELLAN_BROWSER_DRIVER_ENABLE=1` plus an allowlist) is all the overlay
needs. `KASTELLAN_GLINER_RELEX_VENV_DIR`, `KASTELLAN_GLINER_RELEX_WEIGHTS_DIR`
and `KASTELLAN_BROWSER_DRIVER_VENV_DIR` override the defaults; a blank value
(`KEY=`) counts as unset. Choosing `KASTELLAN_GLINER_RELEX_MODEL=
knowledgator/gliner-relex-large-v0.5` needs its weights, which the script
downloads only with `KASTELLAN_GLINER_RELEX_INSTALL_LARGE=1`; any other model
has no default weights directory and needs `…_WEIGHTS_DIR`.

⚠️ **Re-run the install script after updating kastellan.** `kastellan-cli
install` does not touch these venvs. Each install script stamps its venv with a
copy of the sources it was built from (`<venv>/kastellan-built-from/`); at boot
the daemon compares that copy with the checkout and, when they differ, refuses
the worker with an ERROR naming the changed files and the script to run
([issue 1087](https://github.com/hherb/kastellan/issues/1087)). This applies in
host mode only, not to a container or micro-VM worker. A venv with no stamp is
not checked: the boot log says so at INFO for an editable venv (a checkout's
own, which cannot go stale) and at WARN for any other, such as one installed
before that change, until the script runs again. Each script builds where the
daemon looks, an exported `…_VENV_DIR` included (an empty one counts as unset in
both; [issue 1092](https://github.com/hherb/kastellan/issues/1092)): remove the
overlay's override line, or export it before running the script. The gliner
script refuses a relative override and one that holds an editable install (a
checkout's test venv, the line an install before #1081 wrote), so remove that
one. A stamp whose checkout was moved or deleted only warns. A checkout the
daemon cannot read refuses the worker.

`KASTELLAN_DATA_DIR` names the **Postgres cluster** (`<share root>/pg/data`)
and nothing else (#976); no worker environment belongs inside it.

## When it takes effect

| platform | mechanism | an edit takes effect |
| --- | --- | --- |
| Linux (systemd) | a second `EnvironmentFile=` directive | next `systemctl --user restart kastellan-core` |
| macOS (launchd) | folded into the plist at install time | next `kastellan-cli install` |

launchd has no `EnvironmentFile=` directive, so the values are baked in when the
plist is written. Surviving a reinstall works identically on both platforms; only
the refresh moment differs.

**On macOS, always re-run `install` with the same flags you passed originally.**
A bare `kastellan-cli install` regenerates `kastellan.env` from flag *defaults*,
so it reverts `--llm-model`, `--llm-url`, `--embedding-model`, `--pg-bin-dir`,
and drops the whole `KASTELLAN_MATRIX_*` block (which is emitted only when both
`--matrix-*` flags are passed). On Linux `scripts/upgrade_from_git.sh` scavenges
the Matrix block back before installing; the macOS path has no such guard.

## A supervised guard backend

The guard tier's backend (`llama-server` serving Shieldstral) can run as a
supervised unit, `kastellan-guard`, so it comes back after a reboot along with
the rest of `kastellan.target`. Without it the guard is a hand-started process,
and because the daemon refuses to boot when a configured guard is unreachable,
a reboot leaves the **whole agent** down until someone restarts it by hand
([#609]).

Add the two paths beside the guard settings you already have:

```sh
KASTELLAN_LLM_GUARD_URL=http://127.0.0.1:8081/v1
KASTELLAN_LLM_GUARD_MODEL=shieldstral
KASTELLAN_LLM_GUARD_TAU=0.79552656
KASTELLAN_GUARD_SERVER_BIN=/home/you/.local/bin/llama-server
KASTELLAN_GUARD_SERVER_MODEL=/home/you/models/shieldstral/Shieldstral-1.0-3B-Q8_0.gguf
```

then re-run `kastellan-cli install`. The unit's port and model alias are taken
from `KASTELLAN_LLM_GUARD_URL` and `KASTELLAN_LLM_GUARD_MODEL`, so they always
match what the daemon asks for; the URL must be `http://127.0.0.1:<port>` or
`http://localhost:<port>`. The unit runs
`llama-server -m <model> --alias <model name> --host 127.0.0.1 --port <port> -c 131072 -ngl 99`
and logs to `~/.local/state/kastellan/kastellan-guard.{out,err}`.

- **These two keys are read at install time on both platforms** (they become
  the unit's command line), so a change needs another `install` — not just a
  restart.
- **Stop a hand-started guard first**, or the unit cannot bind the port and
  crash-loops.
- Removing both keys and re-running `install` removes the unit. Setting one
  without the other is refused.

On systemd, core starts after the guard; launchd has no start ordering. On both,
core waits about 60 s at boot for a guard that is still loading its model
(connection refused or HTTP 503) before it refuses. Any other error refuses at
once. If core still refuses with the unit installed, the unit itself is failing:
read `~/.local/state/kastellan/kastellan-guard.err`.

`install` refuses a port of 0 or 80 in the URL, and `%` or `$` in either path or
the model name. systemd would expand those characters inside the unit's
command line.

[#609]: https://github.com/hherb/kastellan/issues/609

## Confirming the overlay was actually found

Two places tell you, so a typo in the path cannot pass as "no overlay wanted".

**At install**, one line naming the path that was read:

```
operator overlay: /home/you/.config/kastellan/kastellan.env.local (5 keys) — applied after kastellan.env, so these values win
operator overlay: none at /home/you/.config/kastellan/kastellan.env.local — tuned settings put there survive a reinstall; see docs/deploy/operator-env.md
```

**At daemon startup**, whether the values reached the running process:

```
operator overlay applied: /home/you/.config/kastellan/kastellan.env.local (5 keys, all present in this process)
operator overlay NOT fully applied: /home/you/.config/kastellan/kastellan.env.local — 2 of 5 keys did not reach this process: KASTELLAN_MAIL_ENDPOINT, KASTELLAN_LLM_TIMEOUT_MS
```

The daemon log is JSON, so these arrive as the `"message"` field of a log record
rather than as bare lines — `grep 'operator overlay'` still finds them.

The startup line compares each key you declared against the daemon's own
environment, so it is a real end-to-end check rather than a statement that a file
exists. `NOT fully applied` means one of:

- the overlay is listed *before* the generated file, so `kastellan.env` wins;
- a unit-level `Environment=` directive, or another `EnvironmentFile=` listed
  after the overlay, already set the key at exec time;
- on Linux, you edited the overlay but have not restarted the unit
  (`systemctl --user restart kastellan-core`) — systemd reads `EnvironmentFile=`
  at start, not on change;
- on Linux, the `EnvironmentFile=` directive was dropped by systemd (check
  `journalctl --user -u kastellan-core` for `path is not absolute, ignoring`);
- on macOS, you edited the overlay but have not re-run `install` since — launchd
  bakes the values in at install time, so an edit alone changes nothing.

Two more shapes are reported, both of which used to pass as healthy:

```
operator overlay: /home/you/.config/kastellan/kastellan.env.local declares NO keys — nothing in it can apply; note that `export KEY=value` and lines without `=` are ignored
operator overlay applied: /home/you/.config/kastellan/kastellan.env.local (5 keys, all present in this process, 1 line ignored (line 6))
```

`export KEY=value` is shell syntax; systemd's env-file grammar has no `export`,
so such a line declares nothing. A file made entirely of them is not an empty
overlay, it is a **broken** one, and the count alone would have read `0 keys`
without saying why. `N lines ignored` names the line numbers — never their
contents — for the same reason a key count is not enough on its own: without it,
one mistyped line in a six-key file just reads as a clean five.

An overlay that exists but cannot be read is reported separately and never
treated as empty:

```
operator overlay: /home/you/.config/kastellan/kastellan.env.local UNREADABLE (Permission denied (os error 13)) — kastellan cannot confirm any of its values applied
```

No line ever prints a **value** — only key names, line numbers and counts. The
daemon log is a plaintext file without `audit_log`'s role gating.

If you see `none at …` when you believe you wrote the file, compare the path in
the message with where your file actually landed; a heredoc written to
`~/.config/kastellan.env.local` (missing the `kastellan/` directory component) is
the common miss. Daemon logs are at `~/.local/state/kastellan/*.out`.

## If an install reports dropped keys

```
warning: install is regenerating /home/you/.config/kastellan/kastellan.env
  dropped: KASTELLAN_MAIL_ENDPOINT
  changed: KASTELLAN_LLM_LOCAL_MODEL
  previous file saved to /home/you/.config/kastellan/kastellan.env.bak
  to keep these across future installs, move them into /home/you/.config/kastellan/kastellan.env.local —
  the installer never writes that file, and its values override this one;
  then `systemctl --user restart kastellan-core` to pick them up.
```

(The last line differs on macOS, where it tells you to re-run `install` instead.)

Those keys were living in the generated file rather than in the overlay, which is
why the regeneration reached them. Copy them out of the `.bak` into
`kastellan.env.local`, then apply it as the table above describes.

**Move them now, not later.** The backup is written only when something is
actually being lost, so an ordinary clean install will not touch it — but a
*second* install that also drops or changes keys writes its own backup, and by
then the live file is the already-stripped one. To keep the copy that matters,
the installer never overwrites an existing backup: the first one stays at
`kastellan.env.bak` and later ones land beside it as `kastellan.env.bak.1`,
`.bak.2`, and so on. The warning always names the file it actually wrote. Prune
them yourself once the values are safely in the overlay.

If the installer cannot *read* `kastellan.env` at all — a stray non-UTF-8 byte,
wrong permissions — it refuses to continue rather than overwriting a file it
could neither diff nor back up. Move the file aside and re-run.

## Before you `uninstall --purge`

`--purge` deletes `~/.config/kastellan/` outright — that is the directory
`kastellan.env.local` and every `kastellan.env.bak*` live in, so they all go with
it. The installer's own health check points operators at `uninstall --purge`
then reinstall as the fix for a stale-cluster role mismatch; the purge summary
names both files, but by then it is too late. Copy anything you need out of
`kastellan.env.local` (and the backups, if you have not already moved their
contents over) before running `--purge`.
