# kastellan — Session Handover

> Rolling working brief. Updated at the end of every working session so the next
> session (likely a fresh Claude Code) can resume cold. Convention in
> [`README.md`](README.md); full historical detail in the [`archive/`](archive/)
> snapshots — most recently
> [`archive/handover_20261223_kbench6_pre-prune.md`](archive/handover_20261223_kbench6_pre-prune.md)
> (the search-hit rule's section as first written, and the 2026-12-08 → 12 Previous lines in full),
> [`archive/handover_20261223_kbench5_pre-prune.md`](archive/handover_20261223_kbench5_pre-prune.md)
> (the kbench plan 2 section in full: the PR's first checks, the review before the merge, the runs per generator version),
> [`archive/handover_20261223_kbench4_pre-prune.md`](archive/handover_20261223_kbench4_pre-prune.md)
> (the kbench plan 2 section as it stood after the whole-branch review, with its fixes one by one),
> [`archive/handover_20261222_kbench3_pre-prune.md`](archive/handover_20261222_kbench3_pre-prune.md)
> (the kbench plan 2 section before its review, and the declared-local-endpoints section; its header names `kbench2`),
> [`archive/handover_20261222_kbench1_pre-prune.md`](archive/handover_20261222_kbench1_pre-prune.md)
> (issue 1092's session section and the 2026-11-06 → 15 Previous lines in full; the 2026-11-15 → 25 lines as separate entries),
> [`archive/handover_20261208_1004_pre-prune.md`](archive/handover_20261208_1004_pre-prune.md)
> (#1068's session section and the older "what still binds" blocks before they were folded to one line each),
> [`archive/handover_20261206_956rem_pre-prune.md`](archive/handover_20261206_956rem_pre-prune.md)
> (the 2026-11-26/27 session sections and the 2026-11-05 → 08 blocks in full),
> [`archive/handover_20261117_1044_pre-prune.md`](archive/handover_20261117_1044_pre-prune.md)
> (#1045's session section and the #1036–#1043 Previous lines in full); each snapshot's header names the older ones.
> ⚠️ **Repoint this line in the same commit as the snapshot.** It has been stale twice.

**Last updated:** 2026-12-23 (kbench plan 3 of 5 done in two pull requests: PR 1099, the search-hit rule, and PR 1100 on top of it, the generated web: a world of generator version 5 holds about 270 pages beside its mail, served to the benchmark daemon's three web tools on `[::1]`, with seven web question families; three real runs beside the live daemon, web 3 of 3, 3 of 3 and 4 of 4, every report valid; a whole-branch review with six findings, all fixed; a fourth run on the fixed code, web 3 of 3; a last review before the merge with one finding, fixed; kbench unit suite 798; workspace sweep DGX 2026-12-23 for PR 1099: 5853 / 0 / 83; nothing deployed) ·
**Recent PRs, newest first:** [#1100](https://github.com/hherb/kastellan/pull/1100) (the generated web, kbench plan 3 Part B, on top of #1099; a tool beside the daemon, nothing to deploy), [#1099](https://github.com/hherb/kastellan/pull/1099) (the search-hit rule, kbench plan 3 Part A; not deployed), [#1097](https://github.com/hherb/kastellan/pull/1097) (kbench plan 2, merged 2026-12-23; a tool beside the daemon, nothing to deploy), [#1095](https://github.com/hherb/kastellan/pull/1095) (declared local endpoints, merged 2026-12-22, not deployed), [#1094](https://github.com/hherb/kastellan/pull/1094) (issue 1088, tests and scripts, merged), [#1093](https://github.com/hherb/kastellan/pull/1093), [#1091](https://github.com/hherb/kastellan/pull/1091) (issue 1087, merged, not deployed), [#1090](https://github.com/hherb/kastellan/pull/1090) (docs sweep), [#1089](https://github.com/hherb/kastellan/pull/1089) (issue 1085, tests only, merged), [#1086](https://github.com/hherb/kastellan/pull/1086) (issue 1081, merged, not deployed), [#1084](https://github.com/hherb/kastellan/pull/1084) (issue 1082, merged, not deployed), [#1083](https://github.com/hherb/kastellan/pull/1083) (issue 713, merged, not deployed), [#1080](https://github.com/hherb/kastellan/pull/1080) (issue 976, merged, not deployed), [#1078](https://github.com/hherb/kastellan/pull/1078) (issues 1076 + 1077, merged, deployed DGX 2026-12-11), [#1075](https://github.com/hherb/kastellan/pull/1075) (issues 1073 + 1074, merged, deployed DGX 2026-12-11), [#1072](https://github.com/hherb/kastellan/pull/1072) (issues 939 + 926, merged, deployed DGX 2026-12-11), [#1071](https://github.com/hherb/kastellan/pull/1071) (issues 1005 + 1008, tests only, merged), [#1070](https://github.com/hherb/kastellan/pull/1070) (issue 1065, merged, deployed DGX 2026-12-09), [#1069](https://github.com/hherb/kastellan/pull/1069) (issues 1004 + 999, merged, deployed DGX 2026-12-09), [#1068](https://github.com/hherb/kastellan/pull/1068) (inkling's runaways, merged; deployed DGX 2026-12-08 from its branch), [#1067](https://github.com/hherb/kastellan/pull/1067) (docs, merged), [#1066](https://github.com/hherb/kastellan/pull/1066) (issues 1011 + 1006, merged, deployed DGX 2026-12-07), [#1064](https://github.com/hherb/kastellan/pull/1064) (issues 1000 + 1010, merged, deployed DGX 2026-12-07), [#1063](https://github.com/hherb/kastellan/pull/1063) (dependabot gliner `filelock`, merged), [#1062](https://github.com/hherb/kastellan/pull/1062) (issues 1037 + 1039, merged, deployed DGX 2026-12-06), [#1061](https://github.com/hherb/kastellan/pull/1061) (#956's last items, merged, deployed DGX 2026-12-06), [#1060](https://github.com/hherb/kastellan/pull/1060) (`setup-searxng.sh` prefers podman, merged), [#1059](https://github.com/hherb/kastellan/pull/1059) (issues 1053 + 1058, merged, deployed DGX 2026-12-06), [#1057](https://github.com/hherb/kastellan/pull/1057) (#956 earlier turn's `looked_at`, merged, deployed DGX 2026-11-26), [#1056](https://github.com/hherb/kastellan/pull/1056) (#956 earlier turn's chain, merged, deployed DGX 2026-11-25), [#1055](https://github.com/hherb/kastellan/pull/1055) (#956 earlier turn's columns + withheld record, merged, deployed DGX 2026-11-25), [#1054](https://github.com/hherb/kastellan/pull/1054) (#956 empty columns + European numbers, merged, deployed DGX 2026-11-25), [#1052](https://github.com/hherb/kastellan/pull/1052) (#956 mid-sift error row + `over_older`, merged, deployed DGX 2026-11-22), [#1051](https://github.com/hherb/kastellan/pull/1051) (#956 sift number on resume + `elements_unread`, merged, deployed DGX 2026-11-22), [#1049](https://github.com/hherb/kastellan/pull/1049) (#1047 runaway re-ask, merged, deployed DGX 2026-11-21), [#1048](https://github.com/hherb/kastellan/pull/1048) (#956 scrapbook-row reads, merged, deployed DGX 2026-11-20), [#1046](https://github.com/hherb/kastellan/pull/1046) (#1044 partial answer, merged, deployed DGX 2026-11-18), [#1045](https://github.com/hherb/kastellan/pull/1045) (#1024 re-ask quotes the line, merged, deployed DGX 2026-11-17), [#1043](https://github.com/hherb/kastellan/pull/1043) (#956 zero-read sift, merged, deployed DGX 2026-11-16), [#1042](https://github.com/hherb/kastellan/pull/1042) (Kiri survey, docs, merged), [#1041](https://github.com/hherb/kastellan/pull/1041) (tick refusal, merged, deployed DGX 2026-11-16), [#1040](https://github.com/hherb/kastellan/pull/1040) (#956 refused sift + repeat stash, merged, deployed DGX 2026-11-16), [#1038](https://github.com/hherb/kastellan/pull/1038) (#956 read allowlist, merged, deployed DGX 2026-11-16), [#1036](https://github.com/hherb/kastellan/pull/1036) (#956 sorter error + boot prompts, merged, deployed DGX 2026-11-15), [#1034](https://github.com/hherb/kastellan/pull/1034) (#956 failed reads, merged, deployed DGX 2026-11-15), [#1033](https://github.com/hherb/kastellan/pull/1033) (#956 tick class + late reads, merged, deployed DGX 2026-11-15), [#1032](https://github.com/hherb/kastellan/pull/1032) (#959, merged, deployed DGX 2026-11-15), [#1031](https://github.com/hherb/kastellan/pull/1031) (#958, merged, deployed DGX 2026-11-15), [#1030](https://github.com/hherb/kastellan/pull/1030) (issue 1029, merged, deployed DGX 2026-11-14), [#1028](https://github.com/hherb/kastellan/pull/1028) (#1022, issue 1026, merged, deployed DGX 2026-11-14), [#1027](https://github.com/hherb/kastellan/pull/1027) (#1024, merged, deployed DGX 2026-11-14), [#1025](https://github.com/hherb/kastellan/pull/1025) (#1023, #1015, #1016, merged, deployed DGX 2026-11-14), [#1021](https://github.com/hherb/kastellan/pull/1021) (#1019, #1018, merged, deployed DGX 2026-11-14), [#1020](https://github.com/hherb/kastellan/pull/1020) (#993 classic deletion, merged, deployed DGX 2026-11-14), [#1017](https://github.com/hherb/kastellan/pull/1017) (#993 step 4 ports, merged), [#1014](https://github.com/hherb/kastellan/pull/1014) (#1012, merged, deployed DGX 2026-11-09), [#1013](https://github.com/hherb/kastellan/pull/1013) (experiments #19–#20, merged), [#1009](https://github.com/hherb/kastellan/pull/1009) (#996 `invoke_skill`, merged, deployed DGX 2026-11-09), [#1007](https://github.com/hherb/kastellan/pull/1007) (#996 `floor_request`, merged), [#1003](https://github.com/hherb/kastellan/pull/1003) (#996 `python_skill`, merged), [#1002](https://github.com/hherb/kastellan/pull/1002) (#996 `l3_skill`, merged), [#998](https://github.com/hherb/kastellan/pull/998) (#996 `l1_insight`, merged), [#997](https://github.com/hherb/kastellan/pull/997) (#993 step 2, merged), [#995](https://github.com/hherb/kastellan/pull/995) (#993 step 1, merged), [#994](https://github.com/hherb/kastellan/pull/994) (#922 slice 4a, merged), [#992](https://github.com/hherb/kastellan/pull/992) (README, merged), [#990](https://github.com/hherb/kastellan/pull/990) (#987, merged), [#989](https://github.com/hherb/kastellan/pull/989) (#985, #988, merged), [#986](https://github.com/hherb/kastellan/pull/986) (#922 slice 2, `kastellan-cli session`, merged), [#984](https://github.com/hherb/kastellan/pull/984) (#965 items 4/6/7, merged), [#983](https://github.com/hherb/kastellan/pull/983) (#981, #970, merged), [#982](https://github.com/hherb/kastellan/pull/982) (#980, merged), [#975](https://github.com/hherb/kastellan/pull/975) (manuals, merged), [#974](https://github.com/hherb/kastellan/pull/974) (#973, #970 items, merged), [#972](https://github.com/hherb/kastellan/pull/972) (#965 items 3/8, prompt wording, merged), [#971](https://github.com/hherb/kastellan/pull/971) (#968, stashed sift read, merged), [#969](https://github.com/hherb/kastellan/pull/969) (#967, own table, #965 item 2, merged), [#966](https://github.com/hherb/kastellan/pull/966) (#960 forced table, #964, merged), [#963](https://github.com/hherb/kastellan/pull/963) (#960 by code, merged), [#962](https://github.com/hherb/kastellan/pull/962) (#922 sift `from`, merged), [#961](https://github.com/hherb/kastellan/pull/961) (#922 chain totals, merged), [#957](https://github.com/hherb/kastellan/pull/957) (#922 sift fixes, merged), [#955](https://github.com/hherb/kastellan/pull/955) (#922 `sift`, merged), [#951](https://github.com/hherb/kastellan/pull/951) (#941, #922 slice 1, merged), [#950](https://github.com/hherb/kastellan/pull/950) (#945, merged), [#949](https://github.com/hherb/kastellan/pull/949) (#947, merged); #946 … #795 are in the `960code` and older snapshots.
Older PRs are in the [`archive/`](archive/) snapshots; **`gh issue list --state open` is the live
answer** and the only one worth trusting. ·
**The DGX runs `main` at #1078 since 2026-12-11** (#1072 + #1075 + #1078 on top of #1070's tree, deployed with `~/deploy-branch.sh`: `NRestarts=0`, Matrix up first try, both env files byte-identical to their `.bak-pre1078` backups, running = built = installed binary sha256 `c9c99574…`, `agent_notebook.md` sha256 `6c428329…` = the repo's; measured: experiments #49–#50; model `inkling-2-mini:26b-a5b-ctx64k` in `.local`). **Before that it ran #1070's tree (2026-12-09, env backups `.bak-pre1070`), #1068's tree from its branch (2026-12-08), and #1066's tree (2026-12-07; env backups `~/.config/kastellan/kastellan.env*.bak-pre1066`)** and `KASTELLAN_PLANNER_MODE=notebook` in `.local`, redundant but accepted (⚠️ `classic` there stops the daemon at boot)** (classic ran once for #993, tasks 387–393, experiment #18: 7/7, 2160 s; backups `~/kastellan.env*.bak-pre993`. ⚠️ Its `git pull` over SSH fails: run it with `GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0=url.https://github.com/.insteadOf GIT_CONFIG_VALUE_0=git@github.com:`; migration 0029 since #955; localmail `62bdec6`, `api_minor` 6) **on kernel 7.0.0-1027 (driver 580.196.07), pinned by name in `GRUB_DEFAULT` since 2026-12-08** — 7.0.0-1024 boot-loops (below); **the Mac runs #1068's tree since 2026-12-08** (b2e63d07, release build installed with `install`; its localmail serves `api_minor` 4: after #949 the mail worker refuses there until it is upgraded). **DGX:**
`kastellan-guard` active on GPU, core `After=` it; **reboot-proven 2026-10-25** on #908's tree (the
one restart it cost was the Postgres race #909 fixes) and **again on #917's tree 2026-10-29** —
core `NRestarts=0`, Postgres waited out in 1017 ms, guard after four `/props` waits, Matrix first try).
`kastellan-guard` reads `disabled` in `is-enabled` — harmless, the target's `Wants=` names it. Guard
keys `KASTELLAN_GUARD_SERVER_{BIN,MODEL}` are in `.local` (backups `~/kastellan.env*.bak-pre909`).
**Mac:** [[mac-kastellan-install-recipe]], no guard configured (backups `~/.config/kastellan/*.bak-pre909`).
The DGX boot ERROR `install dir is writable … (mode 0775)` is **pre-existing** (since 2026-07-31).
Live: thinking **ON** (`reasoning_effort`, `TIMEOUT_MS=600000`). DGX rootfs images last rebuilt
2026-10-19. Deploy detail: the `909` snapshot (#609).
**Model trial 2026-12-07/08** ([log](../notes/notebook-experiments.md) #39–#45, same build, two runs each): of 14,
`inkling-2-mini:26b-a5b` 9 right + 1 partial (5 thinking runaways), `qwen4:35b-a3b` 6 right with 4 tasks failed
(Ollama's `qwen4` parser returns HTTP 500 on malformed tool XML; 9 decode failures), gemma 5 right.

**inkling is live on both hosts (2026-12-08), with the vendor's sampling** (#46–#48). Its runaways were greedy
decoding: the planner and sorter sent `temperature: 0`, and the replayed runaway looped at 0 in 2 of 2 runs and
stopped at the model's own sampling in 3 of 3. #1068 sends no `temperature` (the guard keeps 0)
and raises the sorter cap to 4096, because inkling still reasons hidden when asked not to. The vendor's values live
on the backend, not in code: on the DGX the Ollama tag (`~/inkling-2-mini-ctx64k.Modelfile`: temperature 1.0,
top_p 1.0, top_k 0, min_p 0); on the Mac oMLX's model settings (`Inkling-2-Mini-oQ4e-mtp`, `.local` sets
`KASTELLAN_LLM_THINKING_SWITCH=reasoning_effort`, `KASTELLAN_LLM_DISABLE_THINKING=0`). Measured on the DGX: 0
runaways in 93 turns (was 5 in 77) and 0 sorter cut-offs, same correctness (7 right of 12 excluding Q5), not faster
(Q1/Q2/Q7 still use their whole budgets). Q5 now misses the newest bill 3 of 3. **Expected noise:** on the Mac,
inkling reasons in every mode, so the router's reasoning-leak warning logs once per process. Rollback: the
`.bak-pre-inkling` env backups on each host.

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

### This session (2026-12-23, later): kbench plan 3 of 5 — the search-hit rule (PR 1099) and the generated web (PR 1100)

[Plan 3](../../superpowers/plans/2026-12-23-kbench-plan-3-web-world.md) has two parts, each a pull request: **A**, a product change in Rust, and **B**, the generated web in `scripts/bench/kbench/`, on top of A (**merge 1099 first**). Its head lists eight calls that differ from the [spec](../../superpowers/specs/2026-12-22-model-benchmark-design.md) or that the spec leaves open; **the operator has not reviewed the plan**, and may overrule each before the merge. It was executed in one session without a review of each task; one whole-branch review at the end (below).

**Part A, PR 1099** (the section as first written: the `kbench6` snapshot). `web.research` fetches a search hit that names a declared local endpoint only when `KASTELLAN_WEB_RESEARCH_ENDPOINT` is itself plain `http` to a declared `ip:port` (`check_hit`, `search_origin` in `workers/web-common/src/fetch.rs`); from any other search the hit is listed in `unfetched` and never requested; a search through the search-broker counts as public. A declared local search endpoint needs no `tool_allowlists` row (`direct_search`). **Fault fixed:** `HostAllowlist` compared an IPv6 literal as text, so `[::1]` never matched `::1` (`allowlist.rs` `canonical`). Unit tests, `web_fetch_e2e` and `web_research_e2e` on `127.0.0.1` **and** `[::1]`, direct and force-routed (helpers: `core/tests/web_local/mod.rs`); threat model, `operator-env.md`, both manuals.

**Part B, PR 1100** ([README](../../../scripts/bench/kbench/README.md), [the note](../notes/2026-12-23-kbench-first-web-run.md)):

- **A world of generator version 5 holds a web beside its mail**: about 270 pages on 27 sites (`webfacts.py` the facts, `web.py` the pages that state them and three reports of about 75 KiB, `webfiller.py` a "layout guide" of every page with a fact, filler and an index per site), written to `web/pages.json`. **The mail is byte for byte version 4's** (pinned by digest); a web that gives a question no sound key is built again, up to 50 times, on the same mail (`world._build_web`).
- **Search and server**: `websearch.py` (BM25 without its length term, title counted three times, equal scores ordered by a digest of seed and path, the small words of a question not searched for) and `webserver.py` (`[::1]` only, from memory, `GET` only, SearXNG-shaped `/search`); `kbench serve-web` runs it alone.
- **Seven families** (`families/web.py`): `one_fact`, `two_pages`, `sources_disagree` (the quick three), `long_total`; test split `answer_changed`, `long_spread`, `no_answer`. Each sets one trap whose result is a listed wrong value. `families.check_key` and `families.clashing` are shared with the mail.
- **Instance, runner, scorer**: `up` starts the web server after the mail server and gives the daemon `KASTELLAN_WEB_LOCAL_ENDPOINTS` and both search endpoints (`KBENCH_WEB_PORT`, default 18712); it refuses first if the port is taken or `[::1]` cannot be bound, and demands the three web tools registered. Sizes are per skill; `--skill`; a report is not valid when no web question was answered with a `web.*` call that returned something. A run watches the mail and web servers by the pids `up` recorded, before and after every question; a record counts `failed_tool_calls`.
- **Three real runs** (seed 11, inkling, beside the live daemon, live core untouched): web 3 of 3; mail 2 of 3 and web 3 of 3; web 4 of 4 with a sum over twelve chapters of a 76 KiB report read back from the stash. Every verdict read by eye and left as scored.
- **Checks:** kbench unit suite **798** (691 before; 794 before the last review); `web-common` lib 113 (one Rust file changed, a test in `extract.rs`); 94 mutants over the six tasks, each failing a test. **Whole-branch review** (one fresh reviewer): no Critical, six Important, all fixed test first, 14 more mutants each failing a test: a dead mail or web server gave a valid report that blamed the model; `up` took another program's answer on the web's port for its own server; `--resume` could not reach a run behind a newer run of another skill; **the ranking put every page with a fact before its layout guide** (30 of 30 worlds; now none, and a guide is the top hit in 11 to 17 of 30 per family); a test could leave a real server running; these documents lacked Part B. Found while documenting, fixed too: a server lost during a question the model still answered left a record. The small findings left open: issue [#1101](https://github.com/hherb/kastellan/issues/1101). **Run 4, on the fixed code** (quick web, beside the live daemon): 3 of 3 right, valid, no failed call, live core untouched; its four searches each tied page and guide and the digest put the page first every time (31 of this world's 54 pairs go that way), so **no run has yet shown a model meeting a guide first**. **The last review before the merge** (one finding, Important, fixed test first, 8 mutants each failing a test): "there is none" was `right` after any tool call at all, so a web question without an answer scored +1 after three searches of the mail, or after one `web.fetch` that failed. `score.judge` now takes the question's skill and wants a call that went through to a tool of that skill (`score._reached`, a method beginning `mail.` or `web.`; `_web_was_used` reads the same); `tests/test_mirrors.py` pins four mail methods beside the web's. No verdict of runs 1 to 4 changes: none asked a question without an answer (the web's is in the test split, the mail's is not among the quick three). The mail runs of plan 2 were not scored again.

⚠️ **What still binds (plan 3):**

- ⚠️ **Declaring a search endpoint says that its results are local.** A SearXNG that searches the public web must **not** be declared, even on loopback: declared, its results reach every declared endpoint at any path. Nothing in code can tell a local search from a public one. The planner can still call `web.fetch` on a local URL it read on a public page; the rule covers `web.research`'s own following of hits and does not bind a compromised worker. The web-research tool doc was not changed.
- **Text past 100 KiB of one page cannot be read by any tool** (`web.fetch` cuts there, no paging); the extractor leaves a page's heading out of `text`; the guard reads the first 64 KiB of a result. The reports stay under the first, no question rests on a title, and the last wards of a report are past the guard.
- ⚠️ **A change to the mail generator needs version 6 and new pins**; the web has stream names of its own (`web.*`, `question.<family>#<attempt>.<web attempt>`) so that it never moves a mail byte. Results of versions 1 to 5 do not compare.
- **Not proven:** `web.research` was never called in a real run (the model chose search and fetch); the test split was not asked; the trap of `sources_disagree` was never sprung; a host without IPv6 loopback and the taken port were tested with fakes. Not run on macOS (the `[::1]` e2e legs skip with one `[SKIP]` where IPv6 loopback cannot be bound). A micro-VM rootfs image holds the old worker until rebuilt.
- **The web is levelled against one search, not against reading** (README, "Known limits"): a phrase running from a title into the first paragraph, and the phrases of a report's chapters, are levelled by nothing; the ranking is not a real search engine's (no length term), and runs 1 to 3 of the note used the ranking before the review. For an organisation without a permit the about page stands as low as fourteenth for its name.
- **Known debts (web):** no dead-tools rule for the mail (`score.DEAD_WEB` is the web's alone); the web's facts are not written to a world; an amount on no list is `incomplete`, not `wrong` (run 2's `currently_due` gave a false subtotal); `tests/test_lifecycle.py` is about 800 lines and `tests/test_runner.py` 960 (issue 1101), `runner.py` **498**, `lifecycle.py` 454: the next change to `runner.py` splits it first.

### Previous (2026-12-23, earlier): kbench plan 2 of 5 merged (PR #1097) — the open points closed, an independent review, generator version 4

`scripts/bench/kbench/` (Python standard library only) builds a mailbox and questions with answer keys from a seed, runs a second Kastellan with its own Postgres and localmail on it, asks the questions through `kastellan-cli ask` and scores the values in the answers. [README](../../../scripts/bench/kbench/README.md), [the note](../notes/2026-12-22-kbench-first-mail-run.md) (a section per generator version), [plan 2](../../superpowers/plans/2026-12-22-kbench-plan-2-mail-world.md). Reviewed three times, plus the PR's first checks and a review before the merge; every finding fixed with a test (one by one in the `kbench5` snapshot). Seed 11 ran once per generator version beside the live daemon (inkling), each exit 0 with a valid report; `currently_due` has never been right, and **one quick run cannot rank models** (`newest_of_kind` took all three verdicts on the same facts). Issue [1096](https://github.com/hherb/kastellan/issues/1096): the audit mirror can skip a row, which kbench reads. ⚠️ `tap.one_line` is two plain `replace` calls because that is the only cure the code scanner's rule knows. **Decisions the operator may overrule:** the answer-rule sentence that ends every question; `currently_due`'s "(not utility bills)"; the pre-check asks a second time after a reply of the wrong shape; a shadow is sent on the same day as its message.

⚠️ **What still binds (kbench):**

- ⚠️ **`--stop-live` has never run for real** (fakes only), nor have `--resume`, a timeout, an interrupted run or the removal of a real L1 row. It needs the operator's go-ahead each time.
- ⚠️ Never approve or pin a skill in the benchmark database; never run `kastellan-cli install`, `uninstall` or `matrix` for it; every other `kastellan-cli` call there sets `KASTELLAN_DATA_DIR`.
- ⚠️ **Results of generator versions 1 to 5 are not comparable with each other.** A change of the generator's output needs a new `GENERATOR_VERSION` and a new pin (`tests/test_world.py`); bump it in the commit that changes the mail, or a world of the old mail gets the new name. **Never score a model on a development seed** (below 100, or 900001). Seeds 101 to 120 were used by the review; their values are in a scratch directory on the DGX and nowhere public, but take other seeds for results.
- **The mailbox is levelled against one filter, not two** (README, "Known limits"). Known and left: a phrase of the facts with the shadows' words "left out" excluded; a phrase running from the end of a subject into the sender's address; `"bill-2026-11.pdf bill"` and `"pdf ticket"` over the names of attachments. A new family or template needs `tests/test_filler.py` green on its seeds; a new kind of value needs a pattern in `shadow._VALUE`.
- **Eleven modules hold copies of Rust words or rules** (`audit`, `runner`, `lifecycle`, `live`, `instance`, `pg`, `precheck`, `replies`, `turns`, `score`, `web`). A failing row of `tests/test_mirrors.py` after a Rust change names the copy to look at. A changed `prompts/agent_notebook.md` or `sift_sorter.md` makes `precheck` print `[WARN]`: record the fixtures again (`up --tap`, `fixtures`).
- An `egress.allowed` row with `mitm_failed: tunnel copy: Broken pipe` is **not** a failed call; the cause is unknown.
- `~/.local/share/kastellan-bench/` on the DGX is the benchmark home; `old/`, the worlds (one per version of seed 11 by now) and their mail databases grow until deleted. The spikes' `localmail/`, `kb/`, `bench.env`, `run-daemon.sh` and `localmail_bench*` databases are left over; kbench does not use them.

**Known debts left for later (kbench), by file:**

- `instance.py`: `KBENCH_HOME` may name any directory outside the live ones, nothing marks one as a benchmark home; a failed copy of the binaries leaves old and new mixed; `pg_config --bindir` is not checked for `pg_ctl`.
- `audit.py`: the whole mirror is parsed again at every poll. A lost `task.finalize` row on a sound instance is still recorded `parked` (issue 1096 is how one gets lost).
- `lifecycle.py`, `procs.py`: no command prunes `old/`, worlds or mail databases; an interrupt in the instant before Postgres writes its pid file reads as "not running"; `ps` (macOS) has no timeout and may escape non-ASCII paths.
- `runner.py`, `score.py`, `precheck.py`, `instance.py` (structure): `runner.py` holds two jobs; `score` imports `runner`; `precheck` also makes the fixtures; re-exported names in `instance`.
- `runner.py`, `__main__.py`: with plain `run`, an interrupt just as `ask` starts, or while its end is awaited, leaves the task running; the run directory is printed before a refusal; `kbench score … | true` exits 120.
- `precheck.py`, `tap.py`, `replies.py`: the 180 s limit is fixed and starts after connecting; a redirect is reported without its target; a hang-up behind the tap is noticed late; second asks are not counted; the reason for too few fixtures can count both kinds; an unknown key given twice in `refused` is refused though the daemon takes it. `turns.py`: a re-ask after an all-thinking reply reads as the first ask.
- `mbox.py`, `pdf.py`, `rng.py`: a body line equal to a MIME delimiter is not refused; a refused message leaves a cut-off mbox; C1 bytes in a PDF; `cents(100, 101)` never returns. Not reached by today's families.
- `normalise.py`: number, date and identifier forms not read, for example `1'284.37`, `Apr-20-2026`, an identifier split by an HTML tag; two numbers joined by Markdown marks; a yearless date read where none is meant ("in March 9 invoices"); a zero-width character between two words glues them. A token that merely looks like a reference ("ID12345", "CA 90210") in an otherwise right answer makes it `wrong`. `references` (the no-answer question only): what it misses (digits in groups, a space or dot inside) and what it wrongly takes (`ISO-8601`, a long number) is listed at the top of the module; the list questions do not use it at all.
- `shadow.py`, `facts.py`: a moved date can go round to the start of its month, so two quoted leg dates may be out of order; `fact_dates` leaves out the days on which forwards and booking copies are sent (no key holds them).
- `lifecycle.py`: an unlistable `/proc` gives a traceback instead of the "cannot be looked for" line (nothing is changed by then); the model and guard servers get one request and 5 s, so a server busy with one request for the live daemon, or an `https` server with a certificate Python does not trust, is refused. `filler.py`: "Your order of … is on its way" says the owner ordered something (matters only if a family asks about orders). `turns.py`: a failed call together with earlier blocks is read as a replan.
- `tests/`: the walker misses an aliased or passed-on banned call; the "attempt" and midnight tests are narrower than their names; `test_lifecycle`, `test_precheck` and `test_runner` are over 500 lines.

### Previous (2026-12-22, earlier): the web tools reach declared local endpoints (PR #1095, merged 2026-12-22, not deployed); kbench designed, two spikes

`KASTELLAN_WEB_LOCAL_ENDPOINTS` (daemon env, a JSON array of literal loopback `ip:port`) lets `web.fetch` and `web.research` reach those over plain `http` only. One parser (`kastellan_net_classify::local_endpoint`; a bad entry refuses the whole key, both tools unregistered), one per-hop rule (`web-common/src/fetch.rs` `check_hop`); a redirect from a public hop to a local endpoint is refused. Spikes: [note](../notes/2026-12-22-kbench-spikes.md). Full section: the `kbench2` and `kbench3` snapshots. ⚠️ **What still binds:**

- The force-routed transport now sends `Host` with its port (`proxy_connect.rs` `host_header`), for **every** force-routed worker: after a deploy, make one force-routed mail call and one search call. With the key unset, four things change (user manual's upgrade note), `system_prompt_sha256` among them. A micro-VM rootfs image carries the old worker until rebuilt. ⚠️ **No gate profile covers `web_fetch_e2e`**, and it has **not run on macOS**.
- Plain-http traffic to a declared endpoint is audited but **not leak-scanned and not pinned**: declare only services the agent may read in full. A search result that names a declared endpoint: closed by PR 1099's rule (this session's section). `KASTELLAN_EGRESS_UPSTREAM_EXTRA_CA` is matched by address only, so beside the bench localmail on `127.0.0.1` a local endpoint must be on another loopback address (`[::1]`); the refusal hits a force-routed web spawn whose hosts mix the certificate's address with others.
- The 2026-12-22 model trial (inkling stays live; results in the snapshot) is committed on `docs/model-trial-muse-mistral`, not pushed; its edit to this file will conflict with this one.
- **Follow-ups, none filed as an issue yet:** (1) done in PR 1099; (2) leak-scan the client → upstream direction of a plaintext tunnel; (3) an `egress` gate profile (`web_fetch_e2e`, `egress_force_routing_e2e`, `egress_proxy_e2e`); (4) refuse the EXTRA_CA × local-endpoint combination at registry assembly; (5) derive `other_live_entries` ("the net list holds a live entry no row produced"), which also fixes web-research's older all-dead-row advertisement; (6) a non-UTF-8 daemon env value is read as unset (`registry_build` `get_env`); (7) `registry.loaded` does not record env-derived grants; (8) nothing detects a stale micro-VM rootfs at run time; (9) `scheduler_ask_path_e2e` reads `ask.undelivered` once, without waiting (failed once in a sweep, see the baseline).

### Previous (2026-12-21 → 22): issue 1088 (PR #1094, merged 2026-12-22, tests and scripts, not deployed) — `core/tests/gliner_relex_e2e/installed_venv.rs` builds the daemon's non-editable, stamped gliner venv at `target/tmp/gliner-installed-venv/.venv` with `scripts/workers/gliner-relex/build-daemon-venv.sh` (the lines `install.sh` now calls), checks it file by file against the checkout's `src`, boots it through `GlinerRelexManifest::resolve` and sends one `extract`; its own `[E2E]` tier `gliner-installed-venv` (floor 1) in the `gliner` gate profile; `every_tier_the_tree_defines_has_a_floor_in_some_profile` is new. No `uv` on PATH → `[SKIP]` (a panic under the knob); with neither uv's cache nor the network the build **fails**. Passed on both hosts 2026-12-22. ⚠️ With uv's cache and `target/` on different filesystems uv copies the venv (0.7 GB on the Mac, more on Linux). ⚠️ `uv` is in `~/.local/bin` on the DGX, which a non-login ssh shell does not have on `PATH`. The Mac's installed gliner venv is stamped. Full section: this file at #1094 in git history.

### Previous (2026-12-20): issue 1092 (PR #1093, merged 2026-12-21, not deployed) — gliner's `install.sh` builds at `${KASTELLAN_GLINER_RELEX_VENV_DIR:-<share root default>}` and exits 1 on a relative override or one whose venv holds an editable worker install (checked after the checkout's `uv sync`); `venv_freshness::is_editable` reads PEP 610 `direct_url.json`; an unstamped venv: editable → INFO, anything else → **WARN**, registered either way; the browser-driver resolver treats a blank `…_VENV_DIR` as unset (`browser_driver.rs` **493**). ⚠️ An unstamped installed venv WARNs at boot until its `install.sh` runs again (the DGX's two and the Mac's browser-driver one still do). ⚠️ The script reads only its shell env, not `kastellan.env.local`: export an override line, or remove it when it names a checkout's `.venv`. Full section: this file at #1093 in git history.

### Previous (2026-12-19): issue 1087 (PR #1091, merged 2026-12-20, not deployed) — each worker `install.sh` stamps its venv (`scripts/workers/stamp-venv-source.sh snapshot` before the build, `commit` after → `<venv>/kastellan-built-from/{tree,source}`); `core/src/workers/venv_freshness.rs` compares the copy with the checkout byte for byte at boot: stale/unreadable stamp or an unstat-able checkout → `Misconfigured` (worker not registered), checkout gone → WARN, no stamp → see issue 1092 above. Pinned by `tests-common` `a_venv_stamped_by_the_script_reads_fresh_until_its_checkout_changes`. `browser_driver.rs` → **491**. Full section: this file at #1091 in git history.

### Previous (2026-12-18 → 19): docs sweep (PR #1090, docs only) — manuals, README and `operator-env.md` caught up with #1020 → #1086. ⚠️ `scripts/site/test_build_manual.py` is not in CI; `check-manual.sh` needs `tidy`. ⚠️ An em-dash heading's anchor differs between GitHub and the generated site (`l3--skills` vs `l3-skills`), left as is. ⚠️ The "as of mid-December 2026" status lines (user ch1/ch3/ch4, dev ch1/ch11/ch13) move together. Full section: this file at #1090 in git history.

### Previous (2026-12-18): issue 1085 (PR #1089, merged, tests only) — `tests-common/src/pg/ready.rs` re-runs the daemon's boot wait while it fails on an **unanswered dial**, for up to `BOOT_WAIT_BUDGET` (60 s); `boot_wait::NO_ANSWER` is the error text both sides match on; `db/src/boot_wait.rs` 499 → **200** (tests in `boot_wait/tests.rs`). ⚠️ A wedged test cluster now costs ~60 s (worst case ~2 min) before its panic: a `no answer within 5 s` panic at bring-up now means a minute of silence, read it as real. ⚠️ A killed Mac sweep can leave a KeepAlive launchd test agent behind [[mac-sysv-shm-exhaustion-from-killed-postgres]]. Full section: this file at #1089 in git history.

### Previous (2026-12-17): issue 1081 (PR #1086, merged, not deployed) — `KASTELLAN_GLINER_RELEX_ENABLE=1` is enough on an installed host: `install.sh` builds a second, non-editable venv at the share root (⚠️ `--reinstall-package` is load-bearing; ⚠️ after a worker change an installed host needs `install.sh` again, `kastellan-cli install` does not touch it); weights default to the chosen model's snapshot (`resolve::default_weights_dir`); a blank `*_WEIGHTS_DIR=`/`*_VENV_DIR=`/`*_MODEL=`/`HOME=` counts as unset. Both hosts have the installed venv; **neither enables gliner**. Filed: issues 1087, 1088. Full section: this file at #1086 in git history.

### Previous (2026-12-16 → 17): issue 1082 (PR #1084, merged 2026-12-17, not deployed) — an approval covers a reworded replan: `plan_digest` counts `decision` only on a plan **without steps**, plus the code-written `sift reads: ` prefix (approving a sift's reads must not approve the same call made directly); `CANONICAL_FORM_VERSION` **2**. ⚠️ Anything that starts to **act** on the wording of `decision` for a plan with steps must put it back into the digest. ⚠️ An ask approved across the deploy is asked again once. Full section: this file at #1084 in git history.

### Previous (2026-12-15): issue 713 (PR #1083, merged 2026-12-16, not deployed) — a resumed task keeps its classification floor: `asks.resume_state` also holds `classification_floor`, `classification_floor_source` and `touched_class` (JSONB, no migration); plan history lost → `touched_class` is the floor; a class that does not decode, or only some class keys → the task **fails closed**; `RestoredRun::floor_over` never lowers the payload's floor. ⚠️ The `Escalate` arm digests the plan without its `floor_request`, so the digest does **not** tell two floors apart; `resume_state` carries the floor. ⚠️ An ask raised before this change takes the floor from its plans' `floor_request`s and may be asked again once. `asks/resume.rs` **484**, near the cap. Full section: this file at #1083 in git history.

### Previous (2026-12-12 → 15): issue 976 (PR #1080, merged 2026-12-15, not deployed) — `KASTELLAN_DATA_DIR` means the Postgres cluster only; the gliner-relex and browser-driver venv resolvers default to `core::install::plan::assets_dir_for(HOME)` (explicit `*_VENV_DIR` wins), the test weights finders to the same root; `installed_env_tests.rs` and `worker_install_script_tests.rs` pin it. Full section: this file at #1080 in git history.

### Earlier (2026-12-08 → 12): seven session lines, folded 2026-12-23 (in full: the `kbench6` snapshot) — **`main` at #1078 measured on the DGX (2026-12-11 → 12):** 14 of 14 completed, 6 right, 2 partial, 6 wrong, 0 runaways in 79 turns ([log](../notes/notebook-experiments.md) #49–#50); Q5 wrong 5 of 5 since Garmin's attachment-less bill (model-side). **#1078** (issues 1076 + 1077): a reply with a `refusal` or `tool_calls` in the text's place is not asked again (decision, operator may overrule); ⚠️ every blank test on a reply stays on `messages::is_blank`; ⚠️ `sent_instead_of_text` parses `reply_text`'s error text: change that spelling only in `agent::no_text_detail`. **#1075** (issues 1073 + 1074): `ReplyEnd::Empty`; `ChatMessage` keeps `refusal` and `tool_calls` (read only); ⚠️ the refusal's words are in the row and the failure detail, not the daemon log (`agent::for_log`; nothing checks it). **#1072** (issues 939 + 926): `null` content is an empty completion, asked again once; every `plan.formulate_failed` row carries `retry`; gate profile `pg-lib` (⚠️ its `[panic]` cap of 0 depends on test order); ⚠️ `AgentError::Decode` is 120 bytes and clippy's `result_large_err` refuses 128: a new field needs a `Box`. **#1071** (issues 1005 + 1008, tests only): nine `bring_up_pg` helpers `.expect` the probe and the connect (⚠️ still nine copies); the crystallise suites stay out of the gate's `pg` profile (decision). **#1070** (issue 1065) and **#1069** (issues 1004 + 999): a Python skill declares its params (⚠️ `canonical_json` writes them only when non-empty; ⚠️ a pinned Python skill stored before declares none: re-crystallise and approve); an answer's `python_skill` is kept only when a `python-exec` call ran exactly its `code` with `exit_code == 0`. **#1068:** planner and sorter send no `temperature`; `SORTER_MAX_TOKENS` 4096; **policy (operator): each model runs on its vendor's sampling, set on the backend**; `~/llmtap.py` and `~/planner_runaways.py` stay on the DGX.

### Earlier (2026-11-26 → 12-07): five session lines, folded 2026-12-23 (in full: the `kbench5` snapshot) — **#1066** (issues 1011 + 1006): a blocked invoke leaves the answer's `l3_skill` (⚠️ no `l3.invoke.outcome` row for it); `execute.rs` **423**. **#1064** (issues 1000 + 1010): `L1_PROMPT_MAX_CHARS` 128 (⚠️ a rejected insight is still only a `warn!`); `stray_input` refuses `args` to a Python skill and `params` to a templated one. **#1062** (issues 1037 + 1039): `sift.finished` carries `undecided_reasons`; ⚠️ a batch whose every reply is a non-answer still does not stop the sift; ⚠️ a new deadline test uses `Script::late_turn` / `late_sort`, never a fixed delay. **#1061** (#956's last items): a sift's check writes `tasks.plan_count` last and refuses the sift when that write fails; ⚠️ `review_and_dispatch` is one 400-line function, so the next change to `execute.rs` (**498**) needs a real split. **#1059** (issues 1053 + 1058): `SiftParams::list_key`, so two earlier-turn sifts over one list count it once. **#1060:** `setup-searxng.sh` prefers podman; ⚠️ **the DGX's SearXNG runs under docker**, so a re-run there stops until you choose (`KASTELLAN_SEARXNG_RUNTIME`).

### Earlier (2026-11-15 → 25): six session lines, folded 2026-12-22 — **(2026-11-22 → 25)** twelve #956 items in six PRs (#1057, #1056, #1055, #1054, #1052, #1051, merged, deployed DGX by 2026-11-26) — **#1057:** `TurnScrapbook` keeps `looked_at`/`remaining`/`from`, so an earlier turn's table counts what its sifts looked at; a cancel during a sift's reads is `stopped: "cancelled"` (`run::not_run_stop`). **#1056:** `TurnScrapbook.continues`; `chain::expand` falls back to `chain::recorded` (⚠️ a link the record dropped to fit its cap ends the chain there). **#1055:** `sift::answer::recorded_fields` reads an earlier turn's sift `fields` order from the conversation's turn record; `TurnScrapbook.sample_withheld`. **#1054:** `table::empty_columns` says a `columns` name no kept row fills; `as_number` reads `1.200,00` / `12,50` (⚠️ `1,200` / `1.200` keep the English reading; tests `table/tests/numbers.rs`). **#1052:** `sift/run.rs` `error_stop` writes `sift.finished` `stopped: "error"` with `rows_unwritten`; `chain::failed_since` → `over_older` names a newer failed or blocked call's code (⚠️ a resumed run starts `SiftRun.refused` empty; untested arms: [issue 1053](https://github.com/hherb/kastellan/issues/1053)); `sift/run.rs` **485**, `notebook/run.rs` **492**. **#1051:** a resumed run seeds its turn past the scrapbook's highest sift (`scrapbook::last_sift` → `task_exec::seeded_budget`; ⚠️ a sift that wrote **no** rows and a failed mirror write can still reuse a number); `template::elements_unread` counts fan-out elements skipped for want of the path; `task_exec.rs` **736**. Full sections: this file at each PR in git history. **·** **(2026-11-20 → 21)** #1048 deployed, experiments #33–#34; a thinking runaway is asked again without thinking (PR #1049, #1047, merged, deployed DGX 2026-11-21) — `notebook::ask` re-asks a blank `length` reply (`AgentError::is_blank_cut_off`) once, the same turn, thinking suppressed, only when that call let the model think (`llm_failure::CallFacts.thinking`; never the forced answer); a failed re-ask takes the old out-of-room path. Every `plan.formulate_failed` row carries `elapsed_ms` and `thinking` (⚠️ a timeout still has no token count — that needs streaming). Legs in `notebook/run/runaway_tests.rs`. Full section: this file at #1049 in git history. **2026-11-21:** #1049 deployed, experiments #35–#36 (tasks 507–520), #1047 closed — all three runaways (515, 519, 520; ~400 s thinking) recovered by the suppressed re-ask in 12–17 s; task 512's `request_timeout` was the task deadline clamping the call; wrong answers model-side (Q5 self-sent invoice, Q6 "cannot determine", Q7 stale "due"). `~/q1049.sh <from> <to>` on the DGX (full section: this file at #1050). **·** **(2026-11-18)** #1046 deployed, a follow-up sift reads its rows' source (#956 item, PR #1048, merged, deployed DGX 2026-11-20) — `sift::template::item_at` (pure) resolves a placeholder against the item, then a scrapbook row's `source`, then its `fields` (exact key first); `unread_why` lists a row's source and field names. Experiments #31–#32: 14 of 14, ~9 right. Full section: this file at #1048 in git history. **·** **(2026-11-17)** a failed forced-answer turn is answered by code (#1044, PR #1046, merged, deployed DGX 2026-11-18) — `notebook::partial::partial_answer` (pure) writes `PARTIAL_HEAD` + one line per ticked finding plus every sift's kept rows, reviewed like any answer; `plan.discarded` reads `forced_answer_failed_partial_used`; nothing found → fails as before. ⚠️ Only ticks the notebook **took** count; the answer's `plan.formulate` row carries `partial::code_meta()`. PG legs in `run/partial_tests.rs`. Full section: this file at #1046 in git history. **·** **(2026-11-16)** a syntax error's re-ask quotes its line (#1024, PR #1045, merged, deployed DGX 2026-11-17) — `llm_failure::line_at_error` (pure) quotes the line a decode error points into; `notebook::ask` appends `That line reads: …` to the re-ask. ⚠️ serde's column 0 of a later line maps to the `\n` before it. Experiments #27–#28: 12 of 14 (task 457 syntax error, task 464 → #1044). Full section: the `1044` snapshot. **·** **(2026-11-15 → 16)** #956 items, Kiri survey (PRs #1043, #1042, #1041, #1040, #1038, #1036, merged, deployed DGX) — a zero-read sift's summary carries `unread_why`, `sift.started` `read_parameters` (`sift/run.rs` split to 406); Kiri not adopted, use **rootless podman** ([notes](../notes/2026-11-16-kiri-survey.md)); a refused tick names the step's state (`reply::tick_refused`); a call not run records `SIFT_REFUSED`/`INVOKE_REJECTED`/`BLOCKED` (⚠️ the planner never sees the code), a repeat names a held stash; unset `KASTELLAN_SIFT_READ_METHODS` keeps the advertised methods; `sift.finished` carries `sorter_error`, the daemon stops at boot on a missing/blank prompt file (issue 1037 filed). ⚠️ `inner_loop/execute.rs` **512**. Full sections: the `1044` snapshot.

### Earlier (2026-11-06 → 15): #956 failed reads and #959, #958 … #1018, #993 (classic loop deleted), #996 1–5, #922 slices 2/4a, #987 (PRs #1034 … #984, merged, deployed DGX) — one line each in the `kbench1` snapshot; what still binds: ⚠️ **`KASTELLAN_PLANNER_MODE=classic` stops the daemon at boot**; #940 item 3 is the operator's to keep or close. ⚠️ `failed_reads` counts **items** (a mostly-failed batch is [#1035](https://github.com/hherb/kastellan/issues/1035)); `kept`/`withheld` count items, an id-less row is one item each. ⚠️ `over: {"step": n}` continues a sift only while step n's list is the one it went over (a re-run giving the same list also ends the chain). ⚠️ A date column sorts by `table::dates::iso_key`, the shown cell is unchanged; a merged group sorts by its earliest stored row's cell. ⚠️ `raw_at_error` is counted from the reply's **first `{`**, column in **bytes**. ⚠️ Turn cap = `max_plans × NOTEBOOK_TURNS_PER_PLAN`; the notebook prompt omits the 255-char non-ASCII atomic limit. ⚠️ **Drop a pool `PgListener` before `pool.close()`** (40-min hang); one `PgListener` per process, `MAX_FOLLOWS` **64**, and a follow's 3 s poll tick, not the NOTIFYs, makes it correct. ⚠️ `l3.invoke*` rows carry no `task_id`. ⚠️ `ScriptedNotebook`: a first reply without `steps` is refused; a scripted daemon happy path is **3 turns**. ⚠️ **`kastellan-cli` installs a warn-level stderr subscriber** (PG e2es fail, not skip, once PG is up). ⚠️ A test that `claim_one`s must not leave an older task pending. ⚠️ A sift read's allowlist key is `read_key(tool, method)` (**`web-fetch.web.fetch`**). ⚠️ bottie matches the parking marker by substring ([hherb/bottie#242](https://github.com/hherb/bottie/issues/242)).

### Previous (2026-11-05 → 06): #981 (PR #983), #980 (PR #982, deployed DGX, measured 378–384: 7/7), manuals (PR #975), #974 — a table **none of whose refs can show rows** is shown back once (`sift::answer::table_left_out`). ⚠️ A resume whose history would not decode restores `ctx.plans` empty: a real own ref then costs one re-ask (accepted, pinned). **#970 keeps only its "known limits"** (operator to close or keep). A top-level `tool`+`method` is lifted under `call` (`notebook::reply::parse_reply`); ⚠️ a lifted call is invisible in audit; a value-less `"attachments.*"` key is not rescued. ⚠️ **A new manual chapter goes in both `scripts/site/build_manual.py` `MANIFEST` and `check-manual.sh`.** ⚠️ **`Option::is_none_or` is Rust 1.82 > MSRV 1.78.** ⚠️ The DGX daemon log has **no notebook/sift INFO lines**; the audit rows are the only record. Filed: #976–#979. Prose: the `983`/`981`/`980` snapshots.

### Previous (2026-11-03 → 05): `sift` + the scrapbook and its fixes (PRs #955 … #971, merged, deployed) — what still binds (prose: the `966`/`980` snapshots) — Code in `core/src/scheduler/notebook/sift/`; reads are **one reviewed plan** (`StepPolicy::SiftReads`), rows in **`task_scrapbook` (migration 0029, append-only — applied on the DGX: never edit it)**. Knobs `KASTELLAN_SIFT_MAX_READS` (64), `KASTELLAN_SIFT_READ_METHODS`. ⚠️ **The sift number is the turn (`plan_count`)**; a `returns` beginning `sift reads:` is refused (`SIFT_READS_DECISION`). Open minors: #956, #958, #959. A forced answer with no table gets every sift's that kept rows (`sift::answer::forced_table`, #1012); its own table is taken out under it (`without_own_tables`). A stashed (over 64 KiB) step is read back with `StepDispatcher::stashed`; an evicted stash is a **failed read**. ⚠️ The stash is purged whenever the loop returns, **a suspend too**. A call on a done step is refused with the fix (`reply::not_pending`). `task_id`/`plan_count` are in `db::audit::PRESERVED_KEYS`. Judge a change over **≥ 2 runs**. ⚠️ **Never show a full answer example with a table** [[notebook-model-mirrors-rendered-shape]]. A prompt-only change needs **no rebuild**: copy to `~/.local/share/kastellan/prompts/`, restart core, check `agent_prompts`. ⚠️ A table naming an **earlier turn's** chain is not expanded (#956). `~/q960.sh <from> <to>` and `~/deploy-branch.sh` are on the DGX.

### Previous (2026-11-02): #941 + notebook slice 1 (PR #951) — `max_tokens` 16384 + a call timeout on every planner call; migration **0028** (⚠️ **applied on the DGX: never edit it**). ⚠️ Any key added to the render must be accepted in the reply.

### Previous (2026-10-31 → 11-01): #945, #947, #923, #922 parts C/A, the prompt cache, OpenShell (PRs #950, #949, #930, #938, #942, #943, #937, merged) — what still binds (prose: the `922nb`/`945`/`922a` snapshots) — `plan.formulate_failed` keeps `raw_head`; a blank completion is re-asked once, a non-JSON one via `formulate_reformat`, never both (#939). ⚠️ Scripted fakes' "out of script" `Decode` needs a non-blank `raw`. Mail **requires localmail `api_minor` 6**. ⚠️ **The context binds, not the plan count** (#940). ⚠️ **DGX kernel 7.0.0-1024 boot-loops** [[dgx-kernel-7-0-1024-boot-loop]]; DGX **AEDT**, Mac **AEST**. ⚠️ `tool_allowlists` is read **once** at registry build.

### Previous (2026-10-30): #921 (PR #927), the #773 re-measure (PR #924) — over budget, outputs are **water-filled to an even share** (`inner_loop/summary/budget.rs`); **thinking stays ON**; measure with `kastellan-cli ask --classification-floor Public "<q>"`, one question at a time. ⚠️ localmail sync can stall with the unit `active` (#925). ⚠️ A new `AgentError::Decode` field breaks 7 fakes in `core/tests/`.

### Previous (2026-10-26 → 29): the boot arc — #909, #906, #913/#911, #915 (PRs #910, #912, #914, #916, merged) — what still binds — Boot waits ≤ **60 s** for Postgres on `ECONNREFUSED`/`ENOENT`/`57P03` (`db::boot_wait`; since #949 the PG test harness uses it too). ⚠️ A paused-clock loop test needs an outer `timeout` **and** a call cap in the fake [[async-fakes-must-yield-like-io]]. A guard boot refusal is a thinned `guard_tier.boot_refused` row; ⚠️ a new guard key must name itself in its error. ⚠️ The daemon's JSON log is **stdout**, a boot refusal **stderr**.

### Earlier (2026-10-17 → 29): #920, #908, the supervisor arc (#905 … #899), sidecar/drain + gate counts (#893 … #879), #875 … #860 — one line each (prose: the `993s2`/`906` snapshots) — Never prune a rendered view twice (#920). Guard port/alias are **derived** from `KASTELLAN_LLM_GUARD_URL`/`_MODEL` at install; `scripted_llm`'s default **503s `/props`** (#908). systemd `show`: `LoadState=not-found` is the tell for an unknown unit; unknown state words read `Transitioning` [[guard-shares-the-census-blind-spot]]. ⚠️ **After `ECHILD` never kill** a sidecar; a torn-down pty is `EIO` on Linux, **EOF on macOS** (#891 open). Gate `IGNORED`/`FILTERED_OUT` are exact (`worker-report` **13**, `microvm` **4**). ⚠️ **Any `Cargo.lock` mtime change makes `python-exec:dev` stale** (#997 changes it). A squash commit can auto-close an issue [[pr-body-not-fixed-autocloses-issue]].

### Previous (2026-10-08 → 17): thinning and the Matrix inbound path — what still binds (prose: the `867`/`825`/`815` snapshots) — **Thinning:** `kastellan_core::audit_thinning` (⚠️ `#[doc(hidden)] pub`); one `Thinning` per channel × action × kind; ⚠️ one process-wide `LOST_ROWS`; a crash loses the thinned tail (#817); ⚠️ **`ChannelEvents::audit` takes `action: &'static str`** — never widen it (#868). `InsertCause` (never the error text), one line per cause per stretch. **Inbound:** ⚠️ on an ack channel one undecodable event makes the whole batch undecodable; matrix-sdk 0.18 saves the sync token **before** handlers; owed: a live `LiveSdk::drain` leg (DGX); ⚠️ no `.await` before `PendingInsert`.

### Previous (2026-09-30 → 10-03): the audit sink (PRs #791 … #806) — ⚠️ **`Ledger::snapshot` reads `starting`, then live, then `pending`** (load-bearing); a row that must *stay pending* needs a **`connections: 0`** ledger; `stalled_pool` is built **inside** a runtime [[stalled-postgres-test-fixture]].

### Previous (2026-09-20 → 27): thinking (#773/#774), the mail worker (#760, #698, #763, #765), the worker-report arc (#725 → #750, #748, #755) — prose: the `773`/`673`/`748`/`755`/`698`/`905` snapshots — **`KASTELLAN_LLM_THINKING_SWITCH`**: `chat_template_kwargs` (default) or `reasoning_effort` (**the only one Ollama honours**). ⚠️ **Never send both** (vLLM 0.15.1 400s). `llm_usage` on every `plan.formulate` row. Thinking stays **ON** (decided by the #773 re-measure). **Mail:** below localmail API **1.6** (#947) search/attachments/header reads refuse — **no fallback**. Wire facts in `workers/mail/src/localmail_contract.rs` — ⚠️ **`include!`d three times: `pub const`s only, no `use`, no `//!`.** Live gate: `bash scripts/mail/live-shape-gate.sh`. ⚠️ A new `*_or_skip` helper must be classified in `microvm/guard.rs`. **Markers:** call `panic_hook::install_once()` first in every profiled binary. ⚠️ **`warn_and_fall_back!` must stay a MACRO**; **`eprintln!` is load-bearing** [[libtest-capture-only-print-macros]]; no marker may begin with `[SKIP]`/`[WARN]`/`[E2E]`. The gate scan reads bytes — `grep -a`, `LC_ALL=C` [[gnu-grep-binary-file-prints-nothing-exit-0]]; ⚠️ `grep -c` counts lines [[grep-c-counts-lines-not-matches]].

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
> slow build is usually CONTENTION [[mac-fresh-large-binaries-hang-in-dyld]].

> ⚠️ **egress-proxy leaks on the Mac**; **a `pgrep -f` wait loop matches itself** [[pgrep-wait-loops-match-themselves]].

## Read these first

[`docs/architecture.md`](../../architecture.md) (process model), [`docs/threat-model.md`](../../threat-model.md)
(the invariant), [`docs/devel/ROADMAP.md`](../ROADMAP.md), then the memory notes and [`archive/`](archive/).

---

## Next TODO

> Only *open* work is listed. Shipped items move to [Recently merged](#recently-merged) or the ROADMAP.

1. **The model benchmark: plan 4 of 5, knowledge and multi-step plans.** Plan 3 is done in PRs [#1099](https://github.com/hherb/kastellan/pull/1099) and [#1100](https://github.com/hherb/kastellan/pull/1100) (**merge 1099 first**; this session's section). Write plan 4 from the spec and from [the web note](../notes/2026-12-23-kbench-first-web-run.md)'s "What plan 4 must know": the world is a 5-tuple, a new skill gets its own stream names and retry loop, a third local server needs its own port and pre-flight, `web.research` needs a family that calls for it, and a key must not share a wanted value with another skill's. Plan 5 (full size and reporting) follows. **Owed with the operator:** (a) a real `--stop-live` run (stops the live core; ask each time); (b) the operator's call on plan 3's eight calls and the decisions listed in the web note, on the answer-rule sentence and on `currently_due`'s "(not utility bills)"; (c) the 3.9 leg of `kbench-unit` is pinned to `ubuntu-24.04` (`setup-python` has no 3.9 for Ubuntu 26.04) and needs another source of 3.9 when that image is retired; (d) the CI job `kbench-unit` uses mutable tags (`actions/checkout@v4`, `actions/setup-python@v5`), which a scanner flagged; every workflow here uses tags, so pinning is a repository-wide decision; (e) on the live DGX, allowlist Wikipedia, PubMed and Europe PMC for the web tools and enable python-exec (decided 2026-12-22, not done); (f) whether to push the model-trial branch. **Owed for PRs #1095 and 1099:** `web_fetch_e2e` and `web_research_e2e` under the PG and sandbox knobs **on the Mac**; #1095's eight remaining follow-ups (listed in its section); rebuilt micro-VM rootfs images before any web worker runs in one.

2. **Owed:** deploy `main` on the DGX (#1080, #1083, #1084, #1086, #1091, #1093 and [#1094](https://github.com/hherb/kastellan/pull/1094) are not deployed; re-run
   both worker `install.sh`s there to stamp the venvs, else the daemon WARNs at boot), and
   the Mac's browser-driver `install.sh` for the same reason. #940 (item 3, or close: operator). Left from #996: #1001 (a design call); #1035 needs a design call. Still unseen
   live: `forced_answer_failed_partial_used`; owed from #1028: a forced multi-sift answer's one `kept` per item and
   stop lines. Model-side, not code: Q1's empty price/GST cells, self-sent invoices counted as received or due, Q7's
   stale items. Q5 misses Garmin's attachment-less bill (#49–#50). Still unseen live: #1072/#1075/#1078's empty, refused, tool-call and zero-width replies. **Owed:** a revoked mail key once (ask first); #771, #538; the Mac's
   localmail upgrade to
   `api_minor` 6; bottie's substring match on the parking line
   ([hherb/bottie#242](https://github.com/hherb/bottie/issues/242)).

3. **#702 follow-up #703** (#704/#705 done in PR #920). ⚠️ **The guard model never sees object keys** — any
   new worker passing a third-party JSON object through reopens it silently; needs a DGX guard
   calibration run. The localmail changes the operator offered on 2026-09-14 have **shipped
   upstream** (slices A–E); the worker's side is #760.

4. **The #750 residue: #751 and #757** (the `[panic]` cap's blind spot before the first knob
   read — needs a *measured* default-hook count per profile, DGX too).

5. **Test-harness honesty, now that the gate itself is tested.**
   [#718](https://github.com/hherb/kastellan/issues/718)
   (92 hand-rolled `[SKIP]`s — adding the `sandbox` profile is its acceptance test),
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
control** proving the checker can fail. `inner_loop/execute.rs` **450** (+27 in #1069; 423 after the Escalate arm moved to `execute/escalate.rs`) (`memory/l1_promote.rs` **393** after its tests moved to `l1_promote/tests.rs`; `sift/run.rs` **424** after its audit rows moved to `run/rows.rs`; `notebook/run.rs` 492; `notebook/test_harness.rs` **413** after `test_harness/tools.rs`). Over cap today, biggest first: `core/tests/guard_tier_e2e.rs`
1558+ (#639), `core/src/workers/gliner_relex/tests.rs` **883**, `db/src/asks.rs`,
`sandbox/src/linux_firecracker/plan.rs` (DGX-gated), `core/src/channel/ask_message.rs`, `db/graph.rs`,
`core/src/scheduler/asks.rs`, `core/src/tool_host.rs`,
`workers/mail/src/ids.rs`, `tests-common/src/require.rs`,
`core/src/scheduler/runner/task_exec.rs` **771** (+25 in #1051, +35 in #1083), `core/src/main.rs` **935** (+3 in #956's allowlist PR; +7 in #810, +3 in #829, +6 in #862, +10 in #869's review), `tests-common/src/microvm/{mod,container}.rs`, `sandbox/tests/macos_smoke.rs`,
`core/src/channel/mod.rs` **569** (+10 in #849, +6 in #835, +16 in #836, +5 in #852, docs — the `actions` consts are the natural cut).
Also over (grew in #818 without a split): `db/src/tasks.rs` **819** (+11 in #825: `CRASHED_DETAIL`),
`db/src/graph.rs` **~935**, `core/src/entity_extraction/batch_upsert.rs` **~520**.
Also over: `core/src/scheduler/inner_loop.rs` 906,
`tool_dispatch.rs` 722, `attach/tests.rs` 727, `require.rs` 661,
`scripts/run-e2e-gate.sh` 891 (shell), `gate_script_tests/run.rs` 586, `gate_script_tests.rs` 632 (+28 in #1072, +16 in #1094). ⚠️ **`core/tests/mail_live_shape_e2e.rs` 566** — #949 put
its new leg in `mail_live_shape_e2e/hit_fields.rs` (a `#[path]` module); move the next one there too, or split. `core/tests/gliner_relex_e2e.rs` **556**: a new test goes in a `gliner_relex_e2e/*.rs` `#[path]` module, as issue 1088's did. ⚠️ `audit/truncate/tests.rs` is 833.
Recent splits (the pattern to keep; list in the `867` snapshot): #905 `supervisor/src/lib.rs` 624 → 431, #869 `pg_events/{test_support,
lost_rows/tests}.rs` and `audit_sink_thinning_tests.rs`, #849, #835, #806 — each proved byte-identical.
`core/src/scheduler/notebook/run/tests.rs` **569** (+3 in #1078; #1049 replaced the runaway leg with `run/runaway_tests.rs`, 191 after #1072; the next leg goes in its own file): #1023's review moved the selective-thinking case to `run/rewrite_tests.rs` (91). `sift/tests.rs` **156** after its first cases moved to `sift/tests/loop_cases.rs` (357); the next PG leg goes in a `sift/tests/*_findings.rs` file. ⚠️ `sift/table/tests.rs` **494**, near the cap (+73 in #958 with its review; its date reader `table/dates.rs` 262, tests inline; split before the next change grows it) after PR #1030 split its distinct/grouping cases into `table/tests/distinct.rs` (125).
⚠️ **At or near the cap:** `llm-router/src/messages.rs` **462** (+48 in #1075, +9 in #1078), `inner_loop/llm_failure.rs` **469**, `main/audit_sink.rs` **500**, `worker_stderr/report/delivery/tests.rs` **500**,
`polled_driver.rs` **498**, `polled_driver/replies.rs` **478**, `core/tests/router_agent_mock_e2e.rs` **500** (+49 in #1072; new tests go in
`router_agent_mock_e2e/no_text.rs`)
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
  "compiled and failed"** — `cargo test` prints `error: test failed` (#745).

---

## Working state

### Test baseline (authoritative)

| Host | Commit | Result | clippy `-D warnings` | `[SKIP]` |
| --- | --- | --- | --- | --- |
| **DGX** (kbench plan 3 Part B, PR 1100, 2026-12-23) | on top of the row below | **one Rust file changed**, a test (`git diff --stat 5db384e5..HEAD -- '*.rs' '*.toml' Cargo.lock`: `workers/web-common/src/extract.rs`). No workspace sweep; `cargo test -p kastellan-worker-web-common --all-features`: lib 111 → **113** (the extractor reads a benchmark page whole, smallest and largest). kbench unit suite **794** OK (691 before; **798** after the last review's fix), Python 3.12 | warm, that crate only, `--all-targets --all-features`: clean | — |
| **DGX** (the search-hit rule, PR 1099, 2026-12-23) | its branch, primary checkout, before the handover commit | **5853 / 0 / 83**, **202** summaries, `TEST_EXIT=0`, `[WARN]` 0, 4 `[SKIP]` (gliner tier, not enabled); `cargo build --workspace`, then `--no-fail-fast`, `--test-threads=4`, without `--nocapture`; log `~/sweep-logs/sweep-search-hit-rule.log`. Vs the row below, +12: `web-common` lib 105 → 111 (4 the rule, 2 IPv6 spellings), `web-research` 61 → 66 (2 the rule and the brokered case, 3 the search endpoint), `web_research_e2e` 1 → 2. Both e2e suites also ran as evidence with the PG and sandbox knobs and `--nocapture`: 23 `[E2E]`, 0 `[SKIP]`, 0 `[WARN]` (`~/sweep-logs/2026-12-23-web-local-e2e-3.log`). kbench not touched | **cold** `CARGO_TARGET_DIR=~/.cargo-clippy-searchhit`, `--locked`: exit 0, 27 `Checking kastellan`, no warning | 4 (gliner, as before) |
| **DGX** (kbench plan 2, 2026-12-23) | on top of the row below | **no crate changed** (`git diff --stat eff17747..HEAD -- '*.rs' '*.toml' Cargo.lock` is empty). One sweep before the merge, on the bytes that merged (`c8a56502`): `cargo build --workspace`, then `cargo test --workspace --no-fail-fast` → **5841 / 0 / 83**, 202 test binaries, no `[WARN]`, gliner tier `[SKIP]` (not enabled), run without `--nocapture`. ⚠️ That is 2 more than the row below and the difference was not traced. kbench unit tests, from `scripts/bench`: `python3 -m unittest discover -s kbench/tests -t .` → **611 / 0** under Python 3.12.3 and 3.13.14 on the host, and in CI job `kbench-unit` (`linux-check.yml`) under 3.9.25 and the runner's 3.14.4, where the log shows the version and the count (553 on 2026-12-22; +12 for the any-form reference and the development seeds, +27 for the shadows, +11 for the review's findings in two passes, +4 for the tap's folded headers, +4 for the three faults the review before the merge found) | not run | — |
| **DGX** (declared local endpoints, 2026-12-22) | branch `feat/web-local-endpoints`, primary checkout, after the review fixes | **5839 / 0 / 83**, **202** summaries, `TEST_EXIT=0`, `[WARN]` 0; `--no-fail-fast`, `--test-threads=4`, `--nocapture`; log `~/sweep-logs/sweep-web-local-endpoints.log`. A sweep at default threads an hour earlier was 5838 / **1** / 83 (`scheduler_ask_path_e2e`, see the flakes note below). Reconciled within the session: 5826 at the `Host`-header fix, +6 the redirect rule (web-common 4, web-fetch 1, web-research 1), +7 the review fixes (web-common 4, net-classify 1, web-fetch 1, web-research 1). **Not reconciled against the #909 DGX row**, which is some 470 tests old. `web_fetch_e2e` under the PG and sandbox knobs: 3 / 0 / 2, the four leg `[E2E]` lines, `[SKIP]` 0, `[WARN]` 0 (log `~/sweep-logs/web-fetch-e2e-final.log`) | warm run exit 0; **cold** dedicated-target-dir run exit 0 with 27 `Checking kastellan` lines, as reported by the fix implementer at the last code commit | **4** (the opt-in gliner tier) |
| **Mac** (issue 1088) | branch `test/1088-gliner-installed-venv-e2e`, primary checkout | **5669 / 0 / 51**, **202** summaries, `TEST_EXIT=0`, `[WARN]` 0; `KASTELLAN_PG_BIN_DIR` set, `--no-fail-fast`, `--test-threads=4`, `--nocapture`; log `~/sweep-logs/sweep-1094-review.log` (after the review fixes). Vs the row below: `gliner_relex_e2e` 5 → 6 (the installed-venv test), `tests-common` lib +1 (every tier has a floor). `gliner` gate profile passed as evidence on the Mac (6 tests, `[E2E]` gliner-relex 4, gliner-installed-venv 1; 1 `[SKIP]`: Apple `container` service not running) and on the DGX (5 tests, same two tiers, 0 `[SKIP]`) | **cold** `CARGO_TARGET_DIR=~/.cargo-clippy-1094`, `--locked`, exit 0, 27 `Checking kastellan` | **23** (as below) |
| **Mac** (issue 1092) | branch `fix/1092-gliner-venv-override`, primary checkout | **5667 / 0 / 51**, **202** summaries, `TEST_EXIT=0`, `[WARN]` 0; `KASTELLAN_PG_BIN_DIR` set, `--no-fail-fast`, `--test-threads=4`, `--nocapture`; log `~/sweep-logs/sweep-1093.log` (after the review fixes). Vs the row below: core lib +3 (2 `venv_freshness` editable detection, 1 browser-driver blank override), `tests-common` lib +1 (the gliner script's refusals). `gliner` gate profile passed as evidence (5 tests, `[E2E]` gliner-relex 3; 1 `[SKIP]`: Apple `container` service not running) | **cold** `CARGO_TARGET_DIR=~/.cargo-clippy-1092`, exit 0, 27 `Checking kastellan`; after the review fixes, warm `--locked` exit 0 | **23** (as below) |
| **Mac** (issue 1087, [#1091](https://github.com/hherb/kastellan/pull/1091)) | branch `fix/1087-stale-installed-venv`, primary checkout | **5663 / 0 / 51**, **202** summaries, `TEST_EXIT=0`; `KASTELLAN_PG_BIN_DIR` set, `--no-fail-fast`, `--nocapture`; log `~/sweep-1087-final.log` (after the review fixes). Vs #1089's review row: core lib 2880 → 2896 (+16: 13 `venv_freshness`, 2 gliner, 1 browser-driver), `tests-common` lib 501 → 503 (+2). `gliner` gate profile passed as evidence (5 tests, `[E2E]` gliner-relex 3) | **cold** `CARGO_TARGET_DIR=~/.cargo-clippy-1087 cargo clippy --workspace --all-targets --locked -D warnings` exit 0, 27 `Checking kastellan` | **23** (as below) |
| cloud container (PR #1090) | docs only | no cargo sweep (no Rust or Python worker code changed); `test_build_manual.py` 16 passed; the built developer manual's anchors checked | not run | — |
| **DGX** (#909) | #909's PR on `f59e6cb2` | **5366 / 0 / 84**, **196** summaries, `TEST_EXIT=0`, worktree `~/src/kastellan-wt-896` (detached at `origin/main` + the 4 changed files, sha256-checked), `KASTELLAN_PG_BIN_DIR` set, `--test-threads=4`, `--no-fail-fast`, `--nocapture`; `[WARN]` 0; log `~/sweep-909.log`. Per-suite vs `~/sweep-609.log`: `kastellan_db` lib 251 → 258 (+7 `boot_wait`), new `boot_waits_for_postgres_e2e` 1, core lib 2576 → 2584 (+8: #908's review round, which the #609 sweep predated — the same +8 on the Mac) | not re-run (Mac cold clippy covers the change; nothing Linux-only) | **7** (as before) |

#1089's review-round Mac row (5645 / 0 / 51): the `kbench1` snapshot. #1089's first Mac row (5644 / 0 / 51): this file at #1091 in git history. #1086's Mac row (5640 / 0 / 51): this file at #1089 in git history. #1084's Mac row (5635 / 0 / 51): this file at #1086 in git history. #1083's Mac row (5629 / 0 / 51): this file at #1084 in git history. #1080's (5618 / 0 / 51): this file at #1083. #1078's Mac row (5613 / 0 / 51): this file at #1080 in git history. #1075's (5609), #1072's (5603), #1071's (5596), #1070's (5596) and #1069's (5590): this file at #1075, #1072, #1071 and #1070 in git history. The DGX row predates #910's review round (+4 db lib), #906 (+4 core lib, +2 binaries),
#913/#911 (+6 core lib, +1 e2e), #915 (+1 db lib), #920 (+13 core lib), #924 … #949, #945, #951, #955, #957, #961, #962, #963 and #966; all are platform-neutral and were not swept on the DGX. Older Mac rows (incl. #945, #922 nb, sift, sift-fix, chain totals) are in the `909deploy`/`921`/`922a`/`945`/`922nb`/`sift`/`960code` snapshots.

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
render through [`tests_common::skip::skip_line`](../../../tests-common/src/skip.rs) — **92 do not**
(#718). And **an opt-in tier is invisible to a sweep**: `entity_extraction_e2e` and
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
`scheduler_ask_path_e2e::a_channel_tasks_escalation_is_delivered_against_its_own_origin` failed once in a DGX sweep on 2026-12-22 (`None` where `task_has_no_channel_origin` was expected): it reads the `ask.undelivered` row once, right after the state flips, and passed alone 5 of 5 (not filed yet).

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
| `core` gliner (`gliner_relex_e2e`, `entity_extraction_e2e`, `memory_entity_link_e2e`) | 6 / 16 / 6 | the real model under the real sandbox, once from a freshly built non-editable, stamped venv (issue 1088); the latter two only with `KASTELLAN_GLINER_RELEX_ENABLE=1`. `bash scripts/run-e2e-gate.sh gliner` |
| `core` lib (`the_notebook_loop`, `the_sift_loop`) | 2 (many legs each) | the notebook and sift loops against a real Postgres, a scripted model and scripted tools; unit tests, so only `bash scripts/run-e2e-gate.sh pg-lib` demands them |
| `core` (`shell_exec_e2e`, `python_exec_e2e`) | 4 / 4 | **real** core→sandbox→worker round-trips; per-spawn scratch; secret-scrub |
| `core` (`egress_proxy_e2e`, `egress_force_routing_e2e`, `email_mitm_e2e`) | 3 / 4 / 2 | real sidecar + CONNECT; Linux no-direct-route; hermetic MITM |
| `core` (`injection_guard_e2e`, `secret_vault_e2e`, `guard_boot_row_e2e`) | 10 / 9 / 1 | **PG-required** policy rows, privacy invariant, fail-closed redemption |
| worker-report (5 suites, 2 crates) | 13 | a dying worker's last words reach a failing test; a real broken fd 2, re-exec'd. `bash scripts/run-e2e-gate.sh worker-report` (both hosts) |
| `core` `mail_live_shape_e2e` (`#[ignore]`) | 1 | our reading of localmail against the **live** service. `bash scripts/mail/live-shape-gate.sh` (both hosts) |
| `tests-common` `gate_script_tests` | 71 | the gate script's table **and** its verdict (floors, caps, exactly 1 whole summary and ≥ 1 test per binary, exact `ignored` (recounted from the suites' attributes) and `filtered out` counts, per-binary hook check), run against a fake `cargo` |
| container (`core`: `python_exec_container_e2e`, `python_exec_warm_idle_e2e`, `lifecycle_container_routing_e2e`; `sandbox`: `macos_container_smoke`; macOS) | 4 / 3 / 1 / 10 | **real** Apple `container` micro-VM round-trips, mem cap, warm reuse. `bash scripts/run-e2e-gate.sh container` |

## Key design decisions locked in

**Not restated here — they drift.** Hard constraints: [`CLAUDE.md`](../../../CLAUDE.md) § Hard
constraints; the rest: [`docs/architecture.md`](../../architecture.md) and the ROADMAP.
**The one worth repeating:** worst-case compromise reaches *at most* the agent's own OS user, its own
Postgres role, its own scratch FS, and the allowlisted endpoints for the *one* compromised tool
([`docs/threat-model.md`](../../threat-model.md)).

## Recently merged

Newest first; full prose in the [`archive/`](archive/) snapshots and git history.

- **[#1095](https://github.com/hherb/kastellan/pull/1095)** (merged 2026-12-22, not deployed): `web.fetch` and `web.research` reach declared local endpoints (`KASTELLAN_WEB_LOCAL_ENDPOINTS`). **[#1094](https://github.com/hherb/kastellan/pull/1094)** (issue 1088): an e2e builds the installed, non-editable gliner venv with the script `install.sh` uses, boots it and extracts. **#1093** (issue 1092, merged 2026-12-21, not deployed): gliner's `install.sh` honours the venv override; an unstamped non-editable venv warns at boot. **[#1091](https://github.com/hherb/kastellan/pull/1091)** (issue 1087, merged 2026-12-20, not deployed): an installed worker venv built from other sources than its checkout holds is refused at boot (gliner-relex and browser-driver). **#1090** (docs only): manuals, README and operator env caught up. **#1089** (issue 1085, merged 2026-12-18, tests only): a slow test Postgres is dialled again. **#1086** (issue 1081, merged 2026-12-17, not deployed): gliner-relex needs only `ENABLE=1` on an installed host. **#1084** (issue 1082, merged 2026-12-17, not deployed): an approval covers a reworded replan. **#1083** (issue 713, not deployed): a resumed task keeps its classification floor, and an approval covers the call that raised it. **#1080** (issue 976, merged 2026-12-15, not deployed): `KASTELLAN_DATA_DIR` is the cluster only; worker venvs default under the installer's share root, and the gliner weights tests and `install.sh` use it. **#1078** (merged 2026-12-10, deployed DGX 2026-12-11): a refusal is said as one and not asked again; zero-width text is blank; a filtered sorter reply says so. **#1075** (merged 2026-12-10, deployed DGX 2026-12-11): an empty sorter reply is counted as `empty`; a refusal or tool call beside a `null` content is named. **#1072** (merged 2026-12-10, deployed DGX 2026-12-11): a `null` reply content is an empty answer; failed-call rows say whether they were a retry; the `pg-lib` gate profile. **#1071** (merged 2026-12-09): a broken database layer fails nine PG e2e suites instead of passing them; the ask-expiry test waits for its rows. **#1070, #1069** (merged 2026-12-08, deployed DGX 2026-12-09): a Python skill declares its params and an invoke must send exactly those; an answer's `python_skill` is kept only when `python-exec` ran its code cleanly; the runner's agent-raised L1 write is tested through the scheduler. **#1068, #1067** (merged 2026-12-08; #1068 deployed DGX from its branch 2026-12-08): the planner and sorter leave sampling to the model, sorter cap 4096; docs. **#1066** (merged + deployed DGX 2026-12-07): `invoke_used` is set when an invoke's steps are dispatched; `ExecState::resumed` seeds it from restored records. **#1064** (merged + deployed DGX 2026-12-07): the `l1_insight` limit always fits; an invoke's stray input is refused. **#1063, #1062** (merged 2026-12-06; #1062 deployed DGX 2026-12-06): dependabot gliner `filelock`; `sift.finished` counts why an item was undecided, deadline tests wait for the deadline. **#1061** (merged 2026-12-06, deployed DGX 2026-12-06): a sift runs only under a recorded turn; a clamped earlier turn counts what it left out; #956 closed. **#1060, #1059** (merged 2026-12-06 and 2026-11-27, deployed DGX 2026-12-06): `setup-searxng.sh` prefers rootless podman; two earlier-turn sifts over one list count it once, `run_sift`'s error arms pinned. **#1057, #1056** (merged 2026-11-25, deployed DGX 2026-11-26): an earlier turn's table counts what its sifts looked at; an earlier turn's chain is tabled whole.
- **#1055 … #1051** (merged 2026-11-22 → 25, deployed DGX by 2026-11-25; one-liners in this file's Previous lines): #956 items — an earlier turn's columns, a withheld record; empty `columns` said, European amounts; a mid-sift error's `sift.finished`, `over_older`; a resumed sift's number, `elements_unread`.
- **#1049 … #1020** (merged 2026-11-10 → 21, deployed DGX by 2026-11-21; one-liners in the `959`/`1044` snapshots and this file's Previous lines): #1049 a thinking runaway is asked again without thinking; #1048 a follow-up sift reads its rows' source; #1046 a failed forced-answer turn is answered by code; #1045 a syntax error's re-ask quotes its line; #1043 a zero-read sift says why; #1041 a refused tick says what to send instead; #1040 a refused sift is not a reviewer block, a repeat names its stash; #1038 the sift's default reads are the advertised ones; #1036/#1034/#1033 five #956 items; #959 a chain does not link across a re-run of the listed step; #958 a date column sorts by date; issue 1029 a sorted table groups in stored order; #1022/issue 1026 table counts by item, a bare id carries its tool; #1024 `raw_at_error`; #1023/#1015/#1016 a failed rewrite answers with the draft; #1019/#1018; #993 the classic loop deleted (`classic` stops the daemon at boot).
- **#1017 … #984** (merged 2026-11-06 → 09, deployed DGX by 2026-11-09; one-liners in the `1023` snapshot): #993 steps 1, 2 and 4 ports (`ScriptedNotebook`; the daemon e2es and shared-code tests on the notebook); #1012 kept rows accumulate over a run's sifts; #996 1–5 (`invoke_skill`, `floor_request`, `python_skill`, `l3_skill`, `l1_insight`); #922 slices 2 and 4a (`kastellan-cli session`; notebook default); #987 one shared `LISTEN`, cap 64; README (⚠️ restates the manual's chapter 4: change both together); #985/#988; #965 items 4/6/7; #981/#970.
- **#982 … #950** (merged + deployed DGX 2026-11-02 → 06, measured 301–384): `sift` + the scrapbook (0029), the notebook behind `KASTELLAN_PLANNER_MODE`, bounded planner calls, and the sift/table/forced-answer fixes of #957–#982 (one line each in the ROADMAP's #922 entry); manuals (#975).
- **#949 … #908** (merged 2026-10-24 → 11-01; #949 … #920 one-liners in the `1019` snapshot, deployed both hosts): deploy docs; dependabot rustls (⚠️ makes `python-exec:dev` stale) and uv; #915's paused-clock pin; `boot_report::record_refusal` + the late-Postgres boot e2e (#914); a guard boot refusal is a thinned row (#912); core waits ≤ 60 s for Postgres (#910); the supervised `kastellan-guard` unit (#908). **#905 / #903 / #901 / #899** (2026-10-23 → 24): health-wait timeouts name the crash-loop evidence; `ServiceStatus::Transitioning`; `uninstall` keeps the unit file / plist on a failed stop; headless launchd `uninstall`, `$HOME` uid check.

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
4. Keep this file under ~500 lines. Past that, snapshot to
   `archive/handover_<date>_<topic>_pre-prune.md`, compress in place, and **repoint the link in the
   header in the same commit**.
5. **Keep the header free of VCS state** — PRs and issues only, no branch names, HEAD shas or "OPEN".
6. **Grep the PR body and every commit message for closing keywords before merging:**
   `(close[sd]?|fix(e[sd])?|resolve[sd]?)[[:space:]:,]+#[0-9]+` — including forward references.
