# kastellan — Session Handover

> Rolling working brief. Updated at the end of every working session so the next
> session (likely a fresh Claude Code) can resume cold. Convention in
> [`README.md`](README.md); full historical detail in the [`archive/`](archive/)
> snapshots. The newest is
> [`archive/handover_20270102_1179_pre-prune.md`](archive/handover_20270102_1179_pre-prune.md):
> this file whole, as it stood before PR 1181. The long one is
> [`archive/handover_20261230_1149_pre-prune.md`](archive/handover_20261230_1149_pre-prune.md) (143 KB):
> every session section back to 2026-09, the deployment history, the PR list back to #908 and the
> older baseline rows. Older snapshots: `ls archive/`, each named by its date and by the PR whose
> section it holds in full ("the `1147` snapshot" below is `archive/handover_*_1147_pre-prune.md`).
> ⚠️ **Repoint this line in the same commit as the snapshot.** It has been stale twice.

**Last updated:** 2027-01-02 (**PR 1181: routine planner turns can ask the model for a reasoning effort**, unset by default, on top of PR 1179's time limit; `medium` and a 90 s limit together took a quarter off the planner's time in one campaign, with a score that cannot be told apart. The next step is proposed in item A below, not chosen. `main` is deployed on the DGX at PR 1123) ·
**Recent PRs, newest first:** [#1181](https://github.com/hherb/kastellan/pull/1181) (routine planner turns may ask the model for a named reasoning effort, stacked on 1179, not deployed), [#1179](https://github.com/hherb/kastellan/pull/1179) (a thinking planner turn can have a time limit and is then asked again without thinking, not deployed), [#1173](https://github.com/hherb/kastellan/pull/1173) (what settles a kept item is searched by its number, prompt only, not deployed), [#1171](https://github.com/hherb/kastellan/pull/1171) (a reply is not refused whole for one misplaced field, not deployed), [#1170](https://github.com/hherb/kastellan/pull/1170) (an empty first page does not end a sift's paging, not deployed).
Older PRs are in the [`archive/`](archive/) snapshots; **`gh issue list --state open` is the live
answer** and the only one worth trusting. ·
**The DGX runs `main` at #1123 since 2026-12-26** (`scripts/upgrade_from_git.sh`; model `inkling-2-mini:26b-a5b-ctx64k` in `.local`; that deploy's detail and the trees before it: the `1149` snapshot). What binds there: **every audit-mirror file dated before 2026-12-26 holds repeated rows** (issue [#1122](https://github.com/hherb/kastellan/issues/1122)): never count from those, read the table (`psql -h ~/.local/share/kastellan/pg/data/sockets -d kastellan`, read only). **No search call can be made there:** the host has no `KASTELLAN_WEB_SEARCH_ENDPOINT` (issue [#613](https://github.com/hherb/kastellan/issues/613)). A stale `agent_planner.md` of the classic planner is still in the installed prompts directory; no code reads it. `KASTELLAN_PLANNER_MODE=notebook` is in `.local`, redundant but accepted (⚠️ `classic` there stops the daemon at boot). ⚠️ Its `git pull` over SSH fails: run it with `GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0=url.https://github.com/.insteadOf GIT_CONFIG_VALUE_0=git@github.com:`. Migration 0029 since #955; localmail `api_minor` 10 (read 2026-12-30). **Kernel: no pin since 2026-12-30** (`GRUB_DEFAULT=0`, the newest installed); booted on 7.0.0-1028 that evening, `nvidia-smi` works (580.196.11). 7.0.0-1024 boot-loops (the `1149` snapshot). **The Mac runs #1068's tree since 2026-12-08** (b2e63d07, release build installed with `install`; ⚠️ its localmail serves `api_minor` 4 and the mail worker needs 10 since PR 1155: until it is upgraded only `mail.list_accounts` works there). **DGX:**
`kastellan-guard` active on GPU, core `After=` it; **reboot-proven 2026-10-25** and **again 2026-10-29** (detail: the `909` snapshot).
`kastellan-guard` reads `disabled` in `is-enabled` — harmless, the target's `Wants=` names it. Guard
keys `KASTELLAN_GUARD_SERVER_{BIN,MODEL}` are in `.local` (backups `~/kastellan.env*.bak-pre909`).
**Mac:** [[mac-kastellan-install-recipe]], no guard configured (backups `~/.config/kastellan/*.bak-pre909`).
The DGX boot ERROR `install dir is writable … (mode 0775)` is **pre-existing** (since 2026-07-31).
Live: thinking **ON** (`reasoning_effort`, `TIMEOUT_MS=600000`). DGX rootfs images last rebuilt
2026-10-19; by content four of the five hold another worker than the installed one (2026-12-27: `web-fetch`, `web-search`, `web-research`, `matrix`; `python-exec`'s is the same), and no `*_USE_MICROVM` is set there. Deploy detail: the `909` snapshot (#609).
**inkling is live on both hosts since 2026-12-08, with the vendor's sampling** (model trial and runaways:
[log](../notes/notebook-experiments.md) #39–#48). #1068 sends no `temperature` (the guard keeps 0) and raises the sorter cap to
4096, because inkling still reasons hidden when asked not to. The vendor's values live on the backend, not in code: on the DGX the
Ollama tag (`~/inkling-2-mini-ctx64k.Modelfile`: temperature 1.0, top_p 1.0, top_k 0, min_p 0); on the Mac oMLX's model settings
(`Inkling-2-Mini-oQ4e-mtp`, `.local` sets `KASTELLAN_LLM_THINKING_SWITCH=reasoning_effort`, `KASTELLAN_LLM_DISABLE_THINKING=0`).
Q5 misses the newest bill (model-side). **Expected noise:** on the Mac the router's reasoning-leak warning logs once per process.
Rollback: the `.bak-pre-inkling` env backups on each host.

> **Header convention (since 2026-09-11, after three recurrences).** This header names **PRs and
> issues only — never a branch name, a HEAD sha, or the word OPEN.** A merge falsifies those with no
> actor in between; a PR number it cannot. **The tip and the open set are one command each:**
> `git log --oneline -1 origin/main` and `gh pr list --state open`. Run them before trusting a word
> of this file.

> ⚠️ **Standing review hazards (full prose in the archive snapshots).** An issue's census and
> diagnosis can both be wrong — read the rows, not the issue [[issue-as-filed-can-carry-a-regression]].
> A fix for a reviewer's finding can carry the next defect, and a passing mutation proof is not a
> review [[mutation-proof-counts-only-mutants-you-tried]] [[plan-text-is-a-defect-source]] (#677,
> #720, #750 ×2). A forward reference auto-closed #718 — run the closing-keyword regex over every
> PR body and commit message [[pr-body-not-fixed-autocloses-issue]]. A fixture nobody rebuilds is a
> gate nobody runs [[stale-fixture-turns-a-gate-into-a-formality]], and a guard built from a census
> shares its blind spot [[guard-shares-the-census-blind-spot]].

---

## Current state

### Latest (2027-01-02): routine planner turns can ask the model for a reasoning effort (PR 1181, on top of PR 1179; issue [#1172](https://github.com/hherb/kastellan/issues/1172), not deployed)

`KASTELLAN_LLM_ROUTINE_EFFORT` (`low`, `medium`, `high`; **unset: none sent, nothing changes**). Routine turns alone carry it (`notebook/thinking.rs`); plan, replan and the answer think as before; a re-ask and the forced answer do not think. The router writes it in the `reasoning_effort` dialect only (`llm-router/src/thinking.rs`). The daemon refuses at boot any other value (`none` too), the other dialect, and thinking turned off; kbench's `precheck.py` mirrors all three (`test_mirrors.py` holds it: change both in one PR). A turn sent with an effort thinks, so PR 1179's limit holds it.

**Measured** ([log](../notes/notebook-experiments.md) #53 and #54; the table is in manual chapter 13), the 14 mail questions of worlds 1301 and 1302. Mail score, campaign seconds, planner seconds: **none** (PR 1173's) 0.821, 6419, 2762; **limit 90 s** (PR 1179's) 0.786, 7585, 3148; **`medium`** 0.607, 6167, 2693; **`medium` and limit 90 s** **0.75, 4185, 2005**. **No pair can be told apart by score.** `medium` alone: shorter turns (median 11 s for 15 s), but two routine turns thought to the token cap (290 s each) and the re-ask of one did too, told not to think (issue [#1180](https://github.com/hherb/kastellan/issues/1180)). Both together: a quarter off the planner's time, 3 calls cut in place of 12, no call past 90 s. ⚠️ Part of the 4185 s is that less was sifted (126 sorter calls against 191 to 247), and kbench says times beside the live agent are not comparable.

⚠️ **What still binds:** **no value is recommended and none is set on either host**: these are the tuning worlds. **`mail.no_answer` of world 1302 was wrong in both campaigns with `medium`** and right in the three without: the answer says there is nothing and names another booking's reference, after a quarter of the searching. Look at that before setting an effort anywhere. With `medium` a sift ran in 5 of 14 questions, without in 7 or 8. An effort is to be set only beside `KASTELLAN_LLM_THINK_TIMEOUT_MS`. The benchmark's `settings.env` is as before the campaigns (copy: `settings.env.bak-1172`). No test covers the lines in `main.rs` that read the two keys; the campaigns' boot logs showed both. **The operator may overrule:** that both are settings and unset; that `none` is refused as an effort.

### Previous (2027-01-02): a thinking planner turn can have a time limit (PR 1179) — in full: the `1179` snapshot. `KASTELLAN_LLM_THINK_TIMEOUT_MS` (unset: no limit): a planner call that thinks gets it as its timeout (`inner_loop/ceiling.rs`); a turn cut there is asked again once without thinking (`notebook/ask.rs`), not past the task's deadline; the failed row carries `think_limit_ms`. **The long turns** (log #51): the same prompt takes from 37 s to 485 s, all of it thinking about what a sift's summary means. Alone at 90 s (log #52): 12 of 118 calls cut, **not faster**. ⚠️ **What still binds:** a call told not to think is not held to the limit (issue 1180). **The operator may overrule:** that the re-ask's reply is used as written, also when it is the answer.
### Previous (2027-01-02): what settles a kept item is searched by the item's number (PR 1173) — in full: the `1173` snapshot. `prompts/agent_notebook.md` only: a second list (which of these invoices were paid) is searched by every number the sift kept, joined with `OR`, by date; a result whose `next_cursor` is not `null` is one page (that sentence: final review, **not measured again**). Mail 0.821, not distinguishable. [Spec](../../superpowers/specs/2027-01-02-search-by-what-was-kept-design.md).
### Previous (2027-01-02): a planner reply is not refused whole for one misplaced field (PR 1171) — in full: the `1171` snapshot. Five shapes are read for what they mean (`reply/mend.rs`, `reply/parse.rs`), among them a `floor_request` on a `sift`, which raises the floor before the sift runs (the operator's decision). **Left open:** issues 1174 (a mend's record names no task), 1175, 1176. ⚠️ **What still binds:** `scripts/bench/kbench/replies.py` is a Python copy of these rules and `test_mirrors.py` holds it to the Rust text: change both in one PR. **Deploy the prompt and the binary together.** To count what a refused reply costs, take the time from its `plan.formulate_failed` row to the task's next row, not the call's own time.
### Previous (2027-01-01): an empty first page does not end a sift's paging (PR 1170) — in full: the `1170` snapshot. A search's own first page (a call without a `cursor`) that keeps nothing no longer ends the sift; two empty pages do (`sift/next_page.rs` `why_not_on`). Two prompt sentences reworded in the final review, **not measured again**. ⚠️ **What still binds:** **deploy the prompt and the binary together.** **The operator may overrule:** a search that really is poor costs one page more.
### Previous (2027-01-01): a tick of a done step is kept, not refused (PR 1166) — in full: the `1166` snapshot. A **late tick** adds to the done step; no reply is refused for it any more. ⚠️ **What still binds:** a late tick gets the highest data class the task has touched; a binary from before this PR cannot read a notebook that holds one (after a rollback, a task that waited for the operator fails, and `task.status` shows `notebook_error`); only the code sets `late`. **The operator may overrule:** that the tick stays under the number the model gave. **Left open:** issue [#1168](https://github.com/hherb/kastellan/issues/1168) (the result of a call for a later step is never shown to the planner).
### Previous (2026-12-31): a sift goes through the pages of its search by itself (PR 1163) — in full: the `1163` snapshot. Code fetches the next page after one that kept something (`sift/run/pages.rs`), up to `KASTELLAN_SIFT_MAX_PAGES` (default 5) or half of the time left. ⚠️ **What still binds:** **deploy the prompt and the binary together**; a page code fetched is its own `plan.formulate` row; after an approval in the middle of the pages the planner sifts again from page 1. **Left open:** issues [#1157](https://github.com/hherb/kastellan/issues/1157) part 3, [#1158](https://github.com/hherb/kastellan/issues/1158), [#1159](https://github.com/hherb/kastellan/issues/1159), [#1160](https://github.com/hherb/kastellan/issues/1160).
### Previous (2026-12-30 and 31): PRs 1156, 1155, 1154, 1151 and 1149 — in full: the snapshots of those numbers; these five lines whole: the `1179` snapshot. ⚠️ **What still binds.** **PR 1156** (a sift names its search's next page): **deploy the prompt and the binary together**; the audit row never holds the cursor; the repeat guard lets a call through that a sift has offered since it was last made (`next_page::offered_since`). **PR 1155** (`filters.not_from` and four more; `MIN_API_MINOR` is 10): **deploy worker and core together, and only on a host whose localmail serves `api_minor` 10** (with an older one only `mail.list_accounts` works); an exclusion directly beside an `OR` in the query text is refused by localmail, the filter form always works. **PR 1154** (the served `from_me`): `filters.from_me: false` also leaves out what the user sent to themselves; the mark repeats the `From:` header, which the sender writes: **nothing in code may rely on it**; localmail's cursor does not hold the query or the filters: send them again with it; the operator may overrule that a message without the field fails the call. **PR 1151** (a `sift` shows the planner the rows it kept): **deploy the prompt and the binary together**; a summary the screen blocks keeps its counts under `sample_withheld`; the benchmark's Postgres stops with its campaign: read a task's notebook while it runs (`psql -h ~/.local/share/kastellan-bench/pg/data/sockets -d kastellan`); the `audit/` files left afterwards hold a sift's criterion as a hash (issue [#1148](https://github.com/hherb/kastellan/issues/1148), the operator's decision); the operator may overrule that the planner sees the rows, and the `keep_if` guidance; ⚠️ `transformers` is 5.27.1 since this PR: after a deploy, a host with `KASTELLAN_GLINER_RELEX_ENABLE=1` must run the worker's `install.sh` again, or the daemon refuses the worker (`the venv is stale`; issue 1115, item 1 of "The rest"). **PR 1149** (the mark on mail the user sent; rule replaced by PR 1154): the mark does nothing unless the criterion says "received"; **deploy worker, core and prompt together**; open beside it: issue [#1145](https://github.com/hherb/kastellan/issues/1145) (kbench's pre-check fixtures are of older prompts: they print `[WARN]` and still run).
### Previous (2026-12-29): PRs 1147, 1146 and 1144 — in full: the `1147`, `1146` and `1144` snapshots; these three lines whole: the `1173` snapshot. ⚠️ **What still binds.** **PR 1147** (the table under an answer is of the question asked last; `sift/answer/left_out.rs`; the operator may overrule): a reworded criterion is another question, so a forced answer after reworded sifts shows the newest wording's rows only; an answer written after a later call goes out without a table, and nothing under it says that a sift kept rows. **PR 1146** (a sift judges up to `KASTELLAN_SIFT_BATCH`, default 8, items per sorter call): the items of one call share a prompt, so a hostile email can try to sway up to seven neighbours (the operator's choice; `docs/threat-model.md`; `KASTELLAN_SIFT_BATCH=1` puts the isolation back); **deploy the prompt and the binary together**; kbench's pre-check knows only the single form of a sorter reply ([#1145](https://github.com/hherb/kastellan/issues/1145)). **PR 1144** (three models: inkling 0.768, muse-glimmer-1.5 0.714, qwen4 0.509): the campaigns `20261228T045145-full-c2` (inkling), `20261228T101639-full-c2` (muse) and `20261228T143438-full-c2` (qwen4) under `~/.local/state/kastellan/bench/` on the DGX are the "before" of every change to the agent: **do not clear that directory, nor the worlds `s1301-20261228-m5000-g8` and `s1302-20261228-m5000-g8`**; a run to compare with them needs `--anchor 2026-12-28`. Seeds 1301 and 1302 are spent for `--split test` (PR 1143); a `sift`'s table below a right answer counts, as a fault of the agent (the operator); `knowledge.updated` is a `test` family and has met no real answer.
### Earlier (2026-09-20 → 12-28): PR 1142 back to #760 — whole in the `1149` snapshot. ⚠️ Each of those sections says what still binds for its subject (kbench's generator and plans, the egress gate profiles and the leak scan, the micro-VM image check, settings that are not UTF-8, the tool registry, the audit mirror, a planner call made again, the web tools' local endpoints, the notebook and the sift, the supervisor, thinning and the Matrix inbound path, thinking, the mail worker, the worker report): **read its section there before changing one of them.**

### Merged arcs — only what still binds

**#782/#783 (PR #787), #785 (PR #786):** **Replies queue per conversation** (`ReplyQueues`, cap 256); given up after ≥ 1 h **and** ≥ 3 refusals. ⚠️ A channel-wide failure RESTARTS every give-up clock. ⚠️ **The Matrix worker's 401 is `UPSTREAM_UNAVAILABLE`, NOT `UPSTREAM_AUTH_FAILED`.** ⚠️ Never test a driver line through a scoped `tracing` subscriber [[tracing-scoped-subscriber-interest-cache-flake]]. **#785:** recall excludes L0/L3.

**#769 (PR #781) — a refusal is not a death;** #673/#674 (PR #770): `UPSTREAM_AUTH_FAILED = -32004` for localmail 401/403 (⚠️ only `ClientError::Rpc` keeps its type through `client_error_to_anyhow`). One classifier, `persistent/call_failure.rs` (`Gone` / `Refused` / `CredentialRefused` / `Unavailable`), read by the supervisor **and** the polled driver. ⚠️ A worker reads its credential **once, at spawn**. ⚠️ **A refused ack holds the next poll.** ⚠️ **Workspace MSRV is 1.78.** The cognee survey (#784, [notes](../notes/2026-09-28-cognee-survey.md)) is **not a dependency**. **#767/#768:** route spellings are pure `pub fn`s in `localmail_contract.rs`; the live gate pages from offset **2** [[probe-value-equal-to-default-hides-dropped-param]].

**#692 / #688 / #685 / #683 / #680 — micro-VM budgets and freshness.** `kastellan_sandbox::bounded_command` for any host probe; ⚠️ **a bounded runner must not join its drains** [[bounded-subprocess-must-not-join-drains]]. Both guest kernels lack Landlock (seccomp-only by design). One producer for `target/release/`: `bash scripts/build-release.sh`, run LAST [[cargo-package-selection-changes-binary-bytes]]; the freshness reference is the **sha256 of the baked copy** [[cargo-relinks-identical-mtime-not-content]].

**#660 — the second pre-release security audit.** Three **fail-closed** lockdown rules bite careless fixtures (missing `KASTELLAN_SECCOMP_PROFILE`, an unenforceable Landlock ruleset, a corrupt guest env token). Per-spawn dirs via `create_private_dir` — **do not "fix" back to `create_dir_all`**. **Before release: flip force-routing on.** Deferred list in `docs/security-audit-2026-09-02.md`.

**One-liners.** #694: `truncate_payload` derives `req_summary = {head, sha256, len}` centrally, over the **whole** request — ⚠️ no sink double can test it [[audit-sink-doubles-hide-storage-transforms]]; ⚠️ review subagents mutate the working tree — give each its own `git worktree`. #681: a lean tail plus recovery beat a fat verbatim tail (68.3 % vs 45.8 %). #675: a failed micro-VM boot leaves `console.log` in the kept run dir [[microvm-guest-failures-are-invisible]]; the launcher has no env [[microvm-launcher-knobs-must-be-argv]]; release is `panic = "abort"` [[release-profile-panic-abort-kills-raii]].

### The guard tier — what still binds

- **D10 — ADVISORY defence-in-depth, NOT a gate.** 65 % recall (36/55) at FP-0; **5/8 missed** on
  narrative framing. **Nothing downstream may relax on it.**
- **τ = 0.79552656 is a REQUIRED operator input with no default**; **five misconfigurations STOP THE
  DAEMON** (D6), incl. a context below `SCAN_BYTE_CAP + 512 = 66 048` (D8). **`best_tau` returns
  NONE** on real captured content, so **corpus growth from production is the cheap path**.
- ⚠️ **#612 stays OPEN despite #624/#626** [[metal-prompt-processing-is-nonlinear]].

### Standing hazards that have each cost a session

> ⚠️ **Clippy: parity is a `rustup update`, and a cached run lies** [[local-clippy-not-ci-parity-rust-version]].
> Count the `Checking kastellan` lines (27). Force cold with `CARGO_TARGET_DIR=$HOME/.cargo-clippy-<topic>`,
> **never** by `touch`ing sources (falsifies the #687 image gate, #691). Sweep first, lint after.

> ⚠️ **A private `CARGO_TARGET_DIR` breaks daemon e2es** [[custom-cargo-target-dir-breaks-daemon-e2e]];
> **rust-analyzer's `cargo check` holds `target/debug/.cargo-lock`** — ~10 min per save (all ~190
> test targets). Iterate lib/bin unit tests in a private `CARGO_TARGET_DIR=$HOME/.cargo-target-<topic>`
> (never for daemon e2es or the gate sweep). **Do not kill the IDE's cargo child** (operator rule): wait
> for the lock.

> ⚠️ **Do NOT edit the tree while a sweep compiles in it — and give every reviewer its own worktree**
> [[never-edit-tree-during-a-sweep]] [[worktree-cwd-lands-on-main]]. **A fresh worktree has no worker
> binaries** — `cargo build --workspace` first [[worktree-has-no-worker-binaries]]. ⚠️ **Copying files
> into a DGX worktree with macOS `tar` creates `._*` AppleDouble files** — `sandbox/tests/._x.rs` is a
> cargo test target; delete them before building.

> ⚠️ **Mac `syspolicyd` saturation** (`ps -o time` stuck at `0:00.00`): `sudo killall syspolicyd`; but a
> slow build is usually CONTENTION [[mac-fresh-large-binaries-hang-in-dyld]]. **egress-proxy leaks on the
> Mac**; **a `pgrep -f` wait loop matches itself** [[pgrep-wait-loops-match-themselves]].

## Read these first

[`docs/architecture.md`](../../architecture.md) (process model), [`docs/threat-model.md`](../../threat-model.md)
(the invariant), [`docs/devel/ROADMAP.md`](../ROADMAP.md), then the memory notes and [`archive/`](archive/).

---

## Next TODO

> Only *open* work is listed. Shipped items move to [Recently merged](#recently-merged) or the ROADMAP.

### Top priority: the agent's faults the benchmark found

Set by the operator 2026-12-29, before everything below. In this order; each is a change of its own, so that its effect can be measured.

- **A. Lists and totals of invoices** (`mail.list_since`, `mail.currently_due`, `mail.paid`). Done: PRs 1146, 1147, 1149, 1151, 1154, 1156, 1163, 1166, 1170, 1171, 1173, 1179 and 1181 (a line each under "Current state"; the series with its scores: the ROADMAP's kbench item). In PR 1181's last campaign inkling has 5 of 6 right, in the seven before it 3, 2, 4, 1, 3, 3 and 2; they cannot be told apart. `mail.currently_due` is 0 of 17 in world 1301 and 4 of 17 in world 1302. **What is left, most useful first** (the order is a proposal; the operator has not chosen the next one, nor the order inside the first):
  - **One turn can think away the time** (issue [#1172](https://github.com/hherb/kastellan/issues/1172)). Done: what the turns are, a time limit (PR 1179) and an effort for routine turns (PR 1181); together they took a quarter off the planner's time once, on the tuning worlds. Left, most useful first: **(1) Is `medium` with the limit an improvement?** Run it on a seed never tuned on (`--split test`, a new seed) beside a run without, and read `mail.no_answer` 1302's two wrong answers first (above). Only then set it on a host. **(2) A call told not to think that runs to the token cap** (issue [#1180](https://github.com/hherb/kastellan/issues/1180)). **(3) The turn after a sift that kept nothing** is the long one since PR 1170: try what the summary of such a sift says (`pages`, `pages_stopped`, `more_pages`), or a prompt line on what to do after one. **(4)** Issues [#1177](https://github.com/hherb/kastellan/issues/1177) (the `next_page` call mis-copied) and 1178, each seen to cost a replan or a second sift.
  - **The list of invoices is short when the time is up.** In world 1301 a sift over 150 to 200 hits for "invoice" found 8 and 6 of 14. The two lines "Unmeasured" and "Time lost" below are about the same: fewer hits that are not invoices.
  - **A total given without saying that the search went on.** `mail.currently_due` 1301 (PR 1163's campaign; the notebook is in the `1163` snapshot's section): the sift stopped on time, its summary offered the next page, and the answer had no table, so code said nothing under it. Either the prompt says to call the same sift over the next page while time is left, or code adds the line without a table too.
  - Unmeasured: `limit` 200 instead of 50 (the prompt allows it; the planner nearly always writes 50); `filters.attachment_name: "invoice"` in the first search, which lists the invoices without the newsletters.
  - **Time lost before the first useful sift.** The first search and sift are often spent on newsletters that say "invoice": narrow the search first. A sift that reads with `mail.get_attachment_text` by `message_id` alone is refused for every message without an attachment (63 of 251 reads in one run, 53 of 166 in another, after which the planner sifted again: issue [#1178](https://github.com/hherb/kastellan/issues/1178)). `filters.has_attachment` would have left those out.
  - **Rows or names under an answer that are not the answer, where the model or the deadline put them** (the cases, one by one: the `1173` snapshot). Three answers were `wrong` for a sentence or a table that named what was not asked for, one of them a forced answer that did not know what its sifts had kept. `prompts/agent_notebook.md` says "After a `sift`, add `table`" without saying when, and nothing in it says that an answer names only what was asked for; the forced-answer directive (`run.rs` `ANSWER_DIRECTIVE`) says nothing of tables or of the sifts' rows. Prompt changes, to be measured. Seen three times now (same snapshot, and both `medium` campaigns of PR 1181): an answer that nothing was found named other trips' booking references. Seen once: the model reworded its `keep_if` between two pages of one search.
- **B. The web when the mail has nothing.** 9 of muse's 13 incomplete answers used up the turns, 8 of them on `mail.search` alone without one web call; inkling makes the same detour and gets out of it. `prompts/agent_notebook.md` has no line on trying another source after empty searches.
- **C. qwen4's unusable replies.** All 21 failed tasks ended on two rejected replies in a row. Of 90 rejected replies 41 were **empty although tokens had been generated** (for example 95 tokens, no reasoning, no text). Suspect, not proven: Ollama's `qwen4` parser takes the reply for a native tool call and drops it. Capture one raw reply first. The other common form is a bare step (`unknown field "id"`). If the cause is outside the model, run qwen4 again: it is the fastest of the three.
- **D. Sums without `python.exec`:** inkling read twelve amounts correctly and added them up 1,000 too high (`web.long_total`).

**How to measure:** build with `scripts/build-release.sh`, then `kbench bench --seed 1301 --seed 1302 --anchor 2026-12-28 --size full --model <tag> --purpose "…" --beside-live` (inkling 3 h 40 min; with `--skill mail` 1 h 25 min to 2 h) and `kbench compare` with inkling's campaign `20261228T045145-full-c2` (for mail alone: `20270101T213111-full-c2`, PR 1173's, and `20270101T093054-full-c2`, PR 1170's; `20270102T052443-full-c2` is PR 1179's with the limit at 90 s, `20270102T083113-full-c2` and `20270102T101748-full-c2` PR 1181's with `medium`, without and with the limit; older ones in the `1171` and `1163` snapshots). ⚠️ **The kept worlds need the localmail they were built with** (issue [#1161](https://github.com/hherb/kastellan/issues/1161)): the checkout `~/src/localmail` has had migration 0041 since 2026-12-31, and the campaign stops at "mail server". On the DGX name the copy of commit `4446b92` that is ready: `KBENCH_LOCALMAIL_BIN=$HOME/.local/share/kastellan-bench-localmail-4446b92/bin/localmail` (it uses the checkout's `.venv`). kbench wants a clean tree and the release binaries: change no tracked file while it runs; do not migrate the worlds. ⚠️ Those seeds are for tuning only: a change counts as an improvement when the `test` questions of a seed never tuned on improve too. ⚠️ No text of a world may go into a prompt; kbench refuses such a run.

### The rest

1. **The model benchmark: plan 7 and what is owed.** Plan 6 is merged (PR [#1110](https://github.com/hherb/kastellan/pull/1110)). ⚠️ CI's `stable` is Rust 1.101 and the DGX's toolchain is 1.98, so a new lint shows in CI first. **(i) Three models are measured** (the Latest section); the agent's faults are the top priority above. A result before plan 7 does not compare with one after it. **(ii) Plan 7:** the real articles and the live web questions, written from the spec and [the note on the forty families](../notes/2026-12-24-kbench-forty-families.md) ("What plan 7 must know"). It needs the network, a choice of sources that is the operator's, and the live allowlist (item e below); it changes the world, so generator version 9 and new pins. Beside both: issue [#1115](https://github.com/hherb/kastellan/issues/1115) (dependabot alert 32: the gliner worker's lock is at `transformers` 5.27.1 since PR 1151; left are the worker's `install.sh` on each host that runs gliner, and the macOS container image, which nobody has built on it), issue [#1102](https://github.com/hherb/kastellan/issues/1102) items 6 and 9 to 12. **Owed with the operator:** (a) **the first real `kbench realism` run** (it asks the live agent: write `<benchmark home>/realism.txt`, mode 0600, and watch it) and a real `--stop-live` run (stops the live core; ask each time); (b) the operator's call on **plan 6's nine calls and what its last two sections changed** (the split into plan 7; `plans._listed`; `leak.EXAMPLES`, which narrows a gate; `mail.one_fact` and `mail.final_destination`, two older families that changed), on plan 5's fourteen calls and the decisions in its note, on plan 4's eleven, on plan 3's eight, on the answer-rule sentence, on `currently_due`'s "(not utility bills)"; (c) the 3.9 leg of `kbench-unit` is pinned to `ubuntu-24.04` (`setup-python` has no 3.9 for Ubuntu 26.04) and needs another source of 3.9 when that image is retired; (d) the CI job `kbench-unit` uses mutable tags (`actions/checkout@v4`, `actions/setup-python@v5`), which a scanner flagged; every workflow here uses tags, so pinning is a repository-wide decision; (e) on the live DGX, allowlist Wikipedia, PubMed and Europe PMC for the web tools and enable python-exec (decided 2026-12-22, not done); (f) whether to push the model-trial branch. **Owed for PRs #1095, 1099, 1140 and 1141:** `bash scripts/run-e2e-gate.sh egress` **on the Mac** (it runs `web_fetch_e2e` and `web_research_e2e` under the PG and sandbox knobs, and is all that issue [#1124](https://github.com/hherb/kastellan/issues/1124) still waits for) and `bash scripts/run-e2e-gate.sh browser` there (after the Mac's browser-driver `install.sh`, which is owed anyway); rebuilt micro-VM rootfs images before any web worker runs in one.

2. **`main` is deployed on the DGX at #1123 (2026-12-26; detail in the header); PRs 1127, 1131, 1132, 1136, 1137, 1139, 1146, 1147, 1149, 1151, 1154, 1155, 1156, 1163, 1166, 1170, 1171, 1173, 1179 and 1181 are not deployed on either host** (after them three tools register there, not five, and the newest `registry.loaded` row holds `net`; a host with a `*_USE_MICROVM` set must rebuild its images first, PR 1139; ⚠️ core and egress proxy go together, which `scripts/upgrade_from_git.sh` does; then look for `egress.secret_hash.unscannable` and `tunnel_failed` rows, and for a WARN or ERROR of the decision ingest). **Open from the tool registry:** issue [#1124](https://github.com/hherb/kastellan/issues/1124) item 3, of which the profile exists (PR 1140) and its first run on the Mac is owed; issue [#1138](https://github.com/hherb/kastellan/issues/1138) (what the run-time image check does not cover); issue [#501](https://github.com/hherb/kastellan/issues/501) (a channel sidecar has no fingerprints: sized 2026-12-27, the operator's decision, see its comment). Left from the deploy: issue [#1122](https://github.com/hherb/kastellan/issues/1122) (the files that already hold each row many times, 14 GB there: the operator's decision); issue [#548](https://github.com/hherb/kastellan/issues/548)'s open half (the old leftover test units were removed 2026-12-26; since PR 1125 a new one is enabled under `default.target` only, and not enabling a test unit at all is what is left);
   issue [#613](https://github.com/hherb/kastellan/issues/613) (no search endpoint on that host, so `web.search` and `web.research` fail at every call until PR 1131 is deployed, and are off after it). **Owed:** the Mac's deploy (⚠️ the prompt and the binary go together since #1112) and
   the Mac's browser-driver `install.sh`, which stamps the venv (else the daemon WARNs at boot). #940 (item 3, or close: operator). Left from #996: #1001 (a design call); #1035 needs a design call. Still unseen
   live: `forced_answer_failed_partial_used`; owed from #1028: a forced multi-sift answer's one `kept` per item and
   stop lines. Model-side, not code: Q1's empty price/GST cells, Q7's
   stale items. Self-sent invoices counted as received or due: PRs 1149 and 1154 mark them (`from_me`); look at Q5 and Q6 after its deploy. Q5 misses Garmin's attachment-less bill (#49–#50). Still unseen live: #1072/#1075/#1078's empty, refused, tool-call and zero-width replies. **Owed:** a revoked mail key once (ask first); #771, #538; the Mac's
   localmail upgrade to `api_minor` 10 (before the next deploy there: the mail worker refuses an older one); bottie's substring match on the parking line ([hherb/bottie#242](https://github.com/hherb/bottie/issues/242)).

3. **#702 follow-up #703** (#704/#705 done in PR #920). ⚠️ **The guard model never sees object keys** — any
   new worker passing a third-party JSON object through reopens it silently; needs a DGX guard
   calibration run. The localmail changes the operator offered on 2026-09-14 have **shipped
   upstream** (slices A–E); the worker's side is #760.

4. **The #750 residue: #751 and #757** (the `[panic]` cap's blind spot before the first knob
   read — needs a *measured* default-hook count per profile, DGX too).

5. **Test-harness honesty, now that the gate itself is tested.**
   [#718](https://github.com/hherb/kastellan/issues/718)
   (**103** hand-written `[SKIP]`s in 46 files since PR 1141, each file held to its count by `tests-common/src/skip_census.rs`: drain a file, lower its row. Adding the `sandbox` profile is still its acceptance test; ⚠️ `kastellan-sandbox` and `kastellan-supervisor` dev-depend on `tests-common` on macOS only, `workers/prelude` and `workers/python-exec` not at all, so their Linux suites cannot call a knob helper until that changes),
   [#721](https://github.com/hherb/kastellan/issues/721), [#723](https://github.com/hherb/kastellan/issues/723),
   [#724](https://github.com/hherb/kastellan/issues/724), [#691](https://github.com/hherb/kastellan/issues/691)
   (a decision), and #237's absent macOS CI leg. ⚠️ **A fresh worktree's checkout mtimes make
   `kastellan/python-exec:dev` read stale** — 7 extra Mac `[SKIP]`s in #609's sweep, not a regression.
   [#891](https://github.com/hherb/kastellan/issues/891): the vsock relays' error arms (`eprintln!` the errno; back off on `EMFILE`).
   [#878](https://github.com/hherb/kastellan/issues/878): the `microvm` profile's intermittent red
   test (Wikipedia heavy-page render times out in the VM; passed 2026-10-20, undiagnosed).

6. **The thinning family, now deployed (2026-10-18) — its loss lines are still unseen live.** A quiet
   restart says nothing (verified on both hosts); a **restart under traffic or a wedged Postgres** is what
   shows them. Look for: `[audit-lost]` with `; row N of this burst` (#829/#866), `N <action> audit rows
   … had no line …` before the channels stop and `N more … while the channels stopped` after (#869),
   `may not have been written` = check `audit_log` before calling a row lost (#863), INFO `channel pump
   ended with replies queued` (#832), `channel.inbound_dropped` (`stage`) and
   `channel.inbound_undecodable` (`part`) rows (#846/#855). ⚠️ A stale `matrix.ext4` answers
   `matrix.drain` with METHOD_NOT_FOUND (rebuild with `bash scripts/build-release.sh` + the rootfs
   script). Open: [#805](https://github.com/hherb/kastellan/issues/805), #809–#811, #868
   (compiler-checked bounds), #817 (a crash loses the thinned tail, both writers). Security items:
   #833 (stderr panic in a `Drop`; a design call, now also `bus_guards` and `InboundReceiver`), #831.
   **#870** (PR #871): verified live 2026-10-29 — the Mac install needed no hand `bootstrap`.

**On the micro-VM path — one issue left, and it needs a kernel build.**
[#668](https://github.com/hherb/kastellan/issues/668) — repin a guest kernel with
`CONFIG_SECURITY_LANDLOCK`. Its macOS twin has a detector (`macos_container_smoke` fails the day the
Apple `container` kernel enforces Landlock); revisit the container backend's injection in the same breath.

**A standing architecture item:** [#678](https://github.com/hherb/kastellan/issues/678) — **retire
truncation as the answer to "bigger than the budget".** Truncation does three jobs and only one
becomes map-reduce: a *control that stops seeing its evidence* (the guard's 64 KiB `SCAN_BYTE_CAP`;
reduce `p = max(p_i)`), a *record that must be faithful* (`truncate_payload` — **spill, never
summarise**), and a *resource guard* (`MAX_RECORD_BYTES` — **these stay**). `core/src/handoff.rs`
already stashes oversized results whole; slice (e) is #681's anchor index. Likely subsumes #604 and
#612. ⚠️ **The polarity inverts to fail-closed**, which needs its own test.

**THEN the guard arc:** [#612](https://github.com/hherb/kastellan/issues/612) (a design call; #616
unblocked its favoured option), with [#639](https://github.com/hherb/kastellan/issues/639) (split
`guard_tier_e2e.rs`) and [#638](https://github.com/hherb/kastellan/issues/638) (214 rustdoc warnings,
67 broken intra-doc links) beside it.

**Next up — operator's choice, each roughly one session.** Only the gotchas *not* in the issues:

- **[#550](https://github.com/hherb/kastellan/issues/550)** — the naive fix is wrong: compare the
  *folded* environment (`fold_env_files`), since the overlay legitimately overrides keys.
- **[#548](https://github.com/hherb/kastellan/issues/548)** (test units in the real user manager) / [#676](https://github.com/hherb/kastellan/issues/676)
  (a socket that vanishes mid-test; the `57P03` variant is fixed in #949). Restore the shared suffix with a
  `.suffix()` setter, **not** by reverting #641 [[issue-as-filed-can-carry-a-regression]].
- **Web workers — [#706](https://github.com/hherb/kastellan/issues/706) before any release** (no rate
  limiting, backoff, conditional requests or `robots.txt`); #707 blocked upstream — ⚠️ **do not adopt
  Obscura before its V8 bump lands**; our jail would be its only layer.
- **Email channel — slices 2 and 3.** Spec `docs/superpowers/specs/2026-07-28-email-fallback-channel-design.md`.
  Slice 2 = SMTP outbound (`lettre`, MIT) + round trip; slice 3 = DGX deploy + live tier —
  **restart `localmail-serve` (+ `localmail-daemon`) on the DGX first**.
- **Also open, no gotcha beyond the issue text:** #551, #519, #554 (needs a live DGX gate), #534.
- **Live guard-host facts:** `/props` reports `default_generation_settings.n_ctx` (no top-level
  `n_ctx`); the D8 floor is `-c 66048`. Guard keys live in `kastellan.env.local`. Launch line: #609's unit.
- **A Mac daemon deployment is a deliberate decision, not a task** (#612 means the guard fails open
  on large documents there). ⚠️ **Host-mode gliner on macOS now works** (#726).
- **Deferred with a reason:** macOS Seatbelt-loopback verification of mail tier 1a; Telegram inbound;
  MITM-of-browser via an NSS trust-store import, **not** `--ignore-certificate-errors-*`.

**File-split backlog (Item 9b)** — ⚠️ **`wc -l` before picking; every number below rots.** Split
**before** the change that grows a file, in a movement-only commit, and **prove the movement rather
than asserting it** — #730's split checked every moved region was **byte-identical** to its range on
`main` and that the `fn`-name set matched (which a diff cannot show), and #750's added a **negative
control** proving the checker can fail. `inner_loop/execute.rs` **462**, `notebook/test_harness.rs` **446**; a new case of `sift/answer/left_out.rs` goes in `left_out/tests/question.rs`. Over cap today, biggest first: `core/tests/guard_tier_e2e.rs`
1558+ (#639), `core/src/workers/gliner_relex/tests.rs` **883**, `db/src/asks.rs`,
`sandbox/src/linux_firecracker/plan.rs` (DGX-gated), `core/src/channel/ask_message.rs`, `db/graph.rs`,
`core/src/scheduler/asks.rs`, `core/src/tool_host.rs`,
`workers/mail/src/ids.rs`, `tests-common/src/require.rs`,
`core/src/scheduler/runner/task_exec.rs` **771**, `core/src/main.rs` **968**, `tests-common/src/microvm/{mod,container}.rs`, `sandbox/tests/macos_smoke.rs`,
`core/src/channel/mod.rs` **569** (the `actions` consts are the natural cut).
Also over (grew in #818 without a split): `db/src/tasks.rs` **819** (+11 in #825: `CRASHED_DETAIL`),
`db/src/graph.rs` **~935**, `core/src/entity_extraction/batch_upsert.rs` **~520**.
Also over: `tool_dispatch.rs` 722, `attach/tests.rs` 727, `require.rs` 661,
`scripts/run-e2e-gate.sh` 965 (shell; +47 in PR 1141), `gate_script_tests/run.rs` 586, `gate_script_tests.rs` 636 (a new profile's tests go in a `gate_script_tests/*.rs` file, as `egress.rs`, 375, and `browser.rs` did), `core/tests/browser_driver_e2e.rs` **566** (+12 in PR 1141; a movement-only split is owed before its next change). ⚠️ **`core/tests/mail_live_shape_e2e.rs` 580** — #949 put
its new leg in `mail_live_shape_e2e/hit_fields.rs` (a `#[path]` module) and `from_me.rs` holds another; the next one goes in a file too. `tests-common/src/mock_localmail.rs` **467** after its query readers moved to `mock_localmail/query.rs`. `core/tests/gliner_relex_e2e.rs` **556**: a new test goes in a `gliner_relex_e2e/*.rs` `#[path]` module, as issue 1088's did. `core/tests/scheduler_ask_path_e2e.rs` **1037**: a new helper or leg goes in a `scheduler_ask_path_e2e/*.rs` `#[path]` module. ⚠️ `audit/truncate/tests.rs` is 833.
`core/src/scheduler/notebook/run/tests.rs` **590**: a new leg goes in a `run/*_tests.rs` file, a new leg of the sift loop in a `sift/tests/*_cases.rs` file. ⚠️ `sift/table/tests.rs` **495**, near the cap (split before the next change grows it).
⚠️ **At or near the cap:** `workers/web_search.rs` **500** and `workers/web_research.rs` **905** (a new endpoint test goes in `web_{search,research}/tests/endpoint.rs`, a new screen test in `registry_build/spawn_screen/tests.rs`), `notebook/run.rs` **499** (split before the next change), `notebook/reply.rs` **428** after its parser moved to `reply/parse.rs` (239; `reply/tests.rs` 541: a new case goes in a `reply/tests/*.rs` file), `llm-router/src/messages.rs` **462**, `inner_loop/llm_failure.rs` **497** (+21 in PR 1179; a new decision goes in a `llm_failure/*.rs` file, as `unread_reply.rs` did), `main/audit_sink.rs` **500**, `db/src/audit.rs` **494** (the next helper needs a split first), `audit_mirror/on_disk.rs` **427** and `audit_mirror.rs` **412** (a new writer test goes in `audit_mirror/drain/tests.rs`, 376), `worker_stderr/report/delivery/tests.rs` **500**,
`polled_driver.rs` **498**, `polled_driver/replies.rs` **478**, `core/tests/router_agent_mock_e2e.rs` **485** (a new test goes in a `router_agent_mock_e2e/*.rs` `#[path]` module), `core/src/egress/net_worker.rs` **448**, `tool_host/egress_provision.rs` **431**, `egress/audit.rs` **426**, the proxy's `proxy/tests/plaintext_scan.rs` **406** (a new proxy test goes in its own `proxy/tests/*.rs` file, as `transport.rs` did)
— split before the next change grows them.
Per-PR growth history: the [`785` snapshot](archive/handover_20260929_785_pre-prune.md).

**Standing deferrals (no owner):** egress #242, #251, #304, #260; micro-VM #381 and **true `jailer`**
(seam in `confine.rs`); python-exec Phase 4 curated wheels; web-research polish; an ANN index on
`entities.embedding`. Net-worker-in-VM needs no new work — 5c's `NetClientTransport` is the mechanism.

---

## Load-bearing findings that still bind

- **The four faults (2026-08-02).** One Matrix message, four independent faults, each masking the
  next. **A green stack with a silent output means look at every layer, one fix at a time.**
- **Egress / MITM traps.** The MITM upstream trusts **webpki roots only**
  [[egress-proxy-upstream-trusts-webpki-only]]; a force-routed loopback needs an **IP SAN**
  [[macos-force-routed-loopback-needs-ip-san]]; a bare-host `Net::Allowlist` entry is an **all-port
  grant** [[bare-host-net-allowlist-is-all-port-grant]].
- **Process lessons that have each cost a re-run.** A truncated gate log is not a gate
  [[truncated-gate-log-is-not-a-gate]], and ⚠️ **`cargo test --workspace` is FAIL-FAST** — without
  `--no-fail-fast` a sweep stops at the first red binary and reports a plausible partial total
  (#750: 59 suites, 2552 passed). Mutation testing contaminates the git **index**
  [[mutation-testing-contaminates-the-index]]; revert by copying, never `git checkout`
  [[mutation-revert-never-git-checkout]]. `sqlx::migrate!` embeds at compile time
  [[sqlx-migrate-embeds-at-compile-time]]. ⚠️ **A mutation harness must tell "did not compile" from
  "compiled and failed"** — `cargo test` prints `error: test failed` (#745) — **and restore a mutated file with a fresh mtime** (`shutil.copy`, not `copy2`), or cargo keeps the mutant's binary and the next clean run is the mutant's [[mutation-restore-needs-fresh-mtime]]; count each search text in its file first (issue 1113: two of 21 mutants matched two arms and did not run).

---

## Working state

### Test baseline (authoritative)

| Host | Commit | Result | clippy `-D warnings` | `[SKIP]` |
| --- | --- | --- | --- | --- |
| **DGX** (PR 1181; 2027-01-02) | its branch, primary checkout | **6262 / 0 / 83**, **210** summaries, `[WARN]` 0; four parts side by side (lib and bins 5624 / 0 / 1, core integration 411 / 0 / 68, other integration 222 / 0 / 8, doc 5 / 0 / 6; `mail_e2e` of both packages is in the core part), logs `~/sweep-logs/1172d-{lib,int-core,int-rest,doc}.log`. Vs PR 1179 (6249): +13, the effort's tests (`llm-router`, `notebook/thinking.rs`, two through the real agent in `router_agent_mock_e2e/routine_effort.rs`); its loop leg runs inside `the_notebook_loop`. 22 of 22 mutants caught. kbench's own suite: 1281, all passed. `pg-lib` gate profile passed as evidence (3201 tests) | a target dir of its own, `--locked`, exit 0, 27 `Checking kastellan` | 4 (gliner, as before) |
| **Mac** (issue 1088) | branch `test/1088-gliner-installed-venv-e2e`, primary checkout | **5669 / 0 / 51**, **202** summaries, `TEST_EXIT=0`, `[WARN]` 0; `KASTELLAN_PG_BIN_DIR` set, `--no-fail-fast`, `--test-threads=4`, `--nocapture`; log `~/sweep-logs/sweep-1094-review.log` (after the review fixes). `gliner` gate profile passed as evidence on the Mac (6 tests, `[E2E]` gliner-relex 4, gliner-installed-venv 1; 1 `[SKIP]`: Apple `container` service not running) and on the DGX (5 tests, same two tiers, 0 `[SKIP]`) | **cold** `CARGO_TARGET_DIR=~/.cargo-clippy-1094`, `--locked`, exit 0, 27 `Checking kastellan` | **23** (as below) |

Older rows, each in the snapshot named by its PR: 1179 (6249 / 0 / 83), 1173 (6238), 1170 (6211), 1166, 1163, 1155, 1154, 1151; PR 1149 and before in the `1149` snapshot.

**Both hosts are load-bearing, in opposite directions — always check both.** A `launchd_agents.rs`
change is invisible to the DGX; the Mac compiles **zero** `systemd_user` tests
[[mac-compiles-zero-systemd-tests]]; Mac clippy compiles `cfg(target_os = "linux")` items out
(`cargo clippy --target aarch64-unknown-linux-gnu` catches pure-Rust crates in seconds; `core` won't
cross-compile) [[cross-clippy-pure-rust-crates]]. ⚠️ **A whole file can be `#![cfg(target_os = …)]`**.

**Predict the count, then reconcile the delta exactly — by PER-SUITE counts, not test names**
(`--nocapture` interleaves; `#[should_panic]` prints `- should panic ... ok`). ⚠️ **An `ignored` delta
with no new `#[ignore]` is usually a doc-test** [[ignore-fenced-doc-example-moves-ignored-count]].

⚠️ **A `[SKIP]` can hide a dead fixture for months** (the DGX gliner `.venv` was a copy of the Mac's).
`readlink` before believing a skip; prefer a REQUIRE knob and the gate script. Every `[SKIP]` **should**
render through [`tests_common::skip::skip_line`](../../../tests-common/src/skip.rs) — **103 do not**
(#718; `skip_census.rs` holds each file to its count). And **an opt-in tier is invisible to a sweep**: `entity_extraction_e2e` and
`memory_entity_link_e2e` were broken by #719 for two weeks and never showed, because without
`KASTELLAN_GLINER_RELEX_ENABLE=1` they skip. **Run `KASTELLAN_GLINER_RELEX_ENABLE=1` for any change
touching the gliner path.**

⚠️ **Known sweep flakes, not regressions** — re-read the failure text each time, because a flake
attributed once gets re-attributed forever: `scheduler_ask_expiry_e2e`, `asks_e2e`,
`conversation_turns_e2e`, `secret_vault_e2e` under a full sweep. **`the database system is starting up` is fixed
in #949** (the harness now waits out `57P03`); a vanished per-test socket is #676 and still open. `scheduler_ask_expiry_e2e`'s empty
`task.failed` read was a race in the test, fixed in PR #1071 (issue 1008): `[]` there now would be a real one. A dropped
ephemeral port is not a reserved one (fixed by confirming). Since issue 1085 the harness dials a silent test cluster again for
60 s, so a `no answer within 5 s` panic at bring-up is now a real one. Four notebook deadline tests raced the host's load until
issue 1039's PR (`reply_late`): a wrong-value failure in one of them now would be a real one.
`scheduler_ask_path_e2e::a_channel_tasks_escalation_is_delivered_against_its_own_origin` read the `ask.undelivered` row once, right after the state flipped (it failed so once, in a DGX sweep on 2026-12-22); since PR 1125 it waits for the row, so `None` there now would be a real one.

⚠️ **On this Mac the DEFAULT full sweep is red and `-- --test-threads=4` is green** — #548/#676
per-test-cluster contention, not a regression. The tell is `the database system is starting up`, the
failing suites **move between runs**, and each passes in isolation. Reduce threads; never reduce suites.

⚠️ **Every Mac sweep: `export KASTELLAN_PG_BIN_DIR="/Applications/Postgres 2.app/Contents/Versions/18/bin"`
in the same command line**, then `grep -c '^\[SKIP\]'` against the baseline (**5** with the Apple `container` service running, 23 without — `container system start`) — a three-digit
count means Postgres was not found and the run is not evidence (recurred in #849's session).

**Mac verification runs from the repo's own `target/`**, logs under `$HOME` and **whole**
[[dgx-run-logs-tmp-scrubbed]] [[truncated-gate-log-is-not-a-gate]].

### Build & test

The cargo commands and the one-time Linux host setup are in [`CLAUDE.md`](../../../CLAUDE.md)
§ Build, test, run and § Linux host setup. **FC e2e gotchas (DGX):** build release binaries **only**
with `bash scripts/build-release.sh` (#682); `export PATH=$HOME/.local/bin:$PATH` (firecracker is off
the non-interactive ssh PATH); use `KASTELLAN_MICROVM_REQUIRE_E2E=1` **and `-- --ignored`** — or
simply `bash scripts/run-e2e-gate.sh microvm` — whenever a Firecracker run is meant to be evidence.
⚠️ The stale release launcher (`kastellan-microvm-run`) is baked into no image, so no freshness gate
sees it (#362). A VM worker's `program` is the **in-rootfs** path [[vm-worker-in-rootfs-binary-path]].
**gliner Python tests:** `cd workers/gliner-relex && uv run --frozen pytest -q` — **79** tests since issue
976 (81 before; 70/71 was recorded here, in issue #736 and in #726's archived row, and was wrong in all
three).
⚠️ **A fresh worktree has neither worker binaries nor the gliner `.venv`** — `cargo build
--workspace` and `scripts/workers/gliner-relex/install.sh`, or 3 suites silently `[SKIP]` (#750).

**The tree — 27 crates:** full layout in the root [`README.md`](../../../README.md) § Layout; load-bearing crates in [`CLAUDE.md`](../../../CLAUDE.md) § Project shape.

### Integration-suite map

Only the rows that tell you *where to look when something goes red*.

| Suite | Tests | What's verified |
| ----- | ----- | --------------- |
| `sandbox` (`linux_smoke` / `macos_smoke`) | 10 / 13 | **real** jails: fs invisibility, net deny, relative-path reject, OOM-kill, per-spawn `/tmp`, fresh session leader, **worker starts in `/` on both backends** (#719), the Firecracker VMM jail launching (#671), the #689 Landlock drift detector |
| `core` Firecracker (15 suites, `#[ignore]`, DGX) | 30 | **real KVM** round-trips, mem cap, net deny, warm idle, VMM confinement, egress + broker channels, persistent store. `bash scripts/run-e2e-gate.sh microvm` |
| `core` gliner (`gliner_relex_e2e`, `entity_extraction_e2e`, `memory_entity_link_e2e`) | 6 / 17 / 6 | the real model under the real sandbox, once from a freshly built non-editable, stamped venv (issue 1088); the latter two only with `KASTELLAN_GLINER_RELEX_ENABLE=1`. `bash scripts/run-e2e-gate.sh gliner` |
| `core` lib (`the_notebook_loop`, `the_sift_loop`) | 2 (many legs each) | the notebook and sift loops against a real Postgres, a scripted model and scripted tools, each on a thread of 16 MiB (`block_on_big_stack`); unit tests, so only `bash scripts/run-e2e-gate.sh pg-lib` demands them |
| `core` (`shell_exec_e2e`, `python_exec_e2e`) | 4 / 4 | **real** core→sandbox→worker round-trips; per-spawn scratch; secret-scrub |
| `core` egress (`egress_proxy_e2e`, `egress_force_routing_e2e`, `email_mitm_e2e`, `web_fetch_e2e`, `web_research_e2e`, `net_demo_egress_e2e`, `web_search_e2e`) | 6 / 4 / 2 / 6 / 4 / 1 / 2 | real sidecar + CONNECT, an unusable fingerprint file refused, a proxy whose decisions are not read exits; Linux no-direct-route; hermetic MITM; the web workers against declared local endpoints, direct and force-routed; a TLS probe that survives a respawn; a search endpoint off the allowlist refused by the worker. Seven of the 25 are `#[ignore]`d (real network). `bash scripts/run-e2e-gate.sh egress` (DGX; the Mac's first run is owed) |
| `core` `browser_driver_e2e` (`#[ignore]`) | 4 | a page rendered in a real Chromium under the platform sandbox, an off-allowlist navigation refused, both again force-routed through an egress-proxy sidecar; needs the installed browser-driver venv. `bash scripts/run-e2e-gate.sh browser` (DGX; the Mac's first run is owed) |
| `core` `settings_not_text_e2e` | 3 | both real binaries refuse a `KASTELLAN_*` value that is not UTF-8 before they read a setting; no fixture, no skip path |
| `core` `audit_mirror_pg_e2e` | 1 | the audit mirror through `spawn_mirror` on a real Postgres: three starts on one directory with no row twice, a transaction held open across another's commit, a rolled-back id (`pg` gate profile; the orders in detail are unit tests in `audit_mirror/drain/tests.rs`) |
| `core` (`injection_guard_e2e`, `secret_vault_e2e`, `guard_boot_row_e2e`) | 10 / 9 / 1 | **PG-required** policy rows, privacy invariant, fail-closed redemption |
| worker-report (5 suites, 2 crates) | 13 | a dying worker's last words reach a failing test; a real broken fd 2, re-exec'd. `bash scripts/run-e2e-gate.sh worker-report` (both hosts) |
| `core` `mail_live_shape_e2e` (`#[ignore]`) | 1 | our reading of localmail against the **live** service. `bash scripts/mail/live-shape-gate.sh` (both hosts) |
| `tests-common` `gate_script_tests`, `skip_census` | 83 / 8 | every hand-written `[SKIP]` of the workspace held to its file's count (issue 718); the gate script's table **and** its verdict (floors, caps, exactly 1 whole summary and ≥ 1 test per binary, exact `ignored` (recounted from the suites' attributes) and `filtered out` counts, per-binary hook check), run against a fake `cargo` |
| container (`core`: `python_exec_container_e2e`, `python_exec_warm_idle_e2e`, `lifecycle_container_routing_e2e`; `sandbox`: `macos_container_smoke`; macOS) | 4 / 3 / 1 / 10 | **real** Apple `container` micro-VM round-trips, mem cap, warm reuse. `bash scripts/run-e2e-gate.sh container` |

## Key design decisions locked in

**Not restated here — they drift.** Hard constraints: [`CLAUDE.md`](../../../CLAUDE.md) § Hard
constraints; the rest: [`docs/architecture.md`](../../architecture.md) and the ROADMAP.
**The one worth repeating:** worst-case compromise reaches *at most* the agent's own OS user, its own
Postgres role, its own scratch FS, and the allowlisted endpoints for the *one* compromised tool
([`docs/threat-model.md`](../../threat-model.md)).

## Recently merged

Newest first; full prose in the [`archive/`](archive/) snapshots and git history.

- The last five are in the header; the ones before them in the `1171` snapshot.
- Older, back to #908: the `1149` snapshot. `git log --merges --oneline origin/main` is the live answer.

---

## How to update this document at session end

1. Move anything shipped from [Next TODO](#next-todo) into [Recently merged](#recently-merged) and
   add the ROADMAP line, in the **same commit**.
2. Update the [Test baseline](#test-baseline-authoritative) with the gate that actually ran, on the
   host it ran on, and **reconcile the delta against the row above it**. An unexplained delta is a
   finding, not a rounding error.
3. Record what still binds — the finding, not the narrative. The archive snapshots are the
   long-form record; keep **what would change a decision** here, except where the *way* it was
   found is itself the lesson (which is most of the ⚠️ blocks above).
4. **Before every PR, prune this file to under 60 KB** (`wc -c`; lines are no measure here, some
   run to 3 KB). Keep the newest session's section, the two or three before it as one line each
   with what still binds, [Next TODO](#next-todo), the newest baseline row of each host and the
   warnings that still bind. Snapshot the file whole to
   `archive/handover_<date>_<PR>_pre-prune.md` first, and **repoint the link in the header in the
   same commit**. The header lists the last five PRs.
5. **Keep the header free of VCS state** — PRs and issues only, no branch names, HEAD shas or "OPEN".
6. **Grep the PR body and every commit message for closing keywords before merging:**
   `(close[sd]?|fix(e[sd])?|resolve[sd]?)[[:space:]:,]+#[0-9]+` — including forward references.
