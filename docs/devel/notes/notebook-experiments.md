# Notebook experiments — the running log (#922)

One entry per experiment, **appended, never rewritten**. Each entry records the date, host and commit, the knobs
as set, what changed and why, the questions, per-question results, what we learned, and how to reproduce. No
personal details: labels, task ids, counts and verdicts only. The DGX audit tables hold the rest.
Protocol: [the sift design §9](../../superpowers/specs/2026-11-02-sift-and-scrapbook-design.md).

**The seven questions** (`~/requery7.sh` on the DGX, asked one at a time with `kastellan-cli ask
--classification-floor Public`):

| # | label | the question asks for |
| --- | --- | --- |
| Q1 | flight table | a table of the 5 most recent domestic flight bookings (date, from, final destination, price, GST) |
| Q2 | invoices | every invoice received by email with a PDF since 1 July 2025 (sender, date, amount due) |
| Q3 | attachments | the 10 most recent emails with an attachment (sender, date, subject, file names) |
| Q4 | one PDF | one named fee-proposal PDF read in full (fee items, total, conditions) |
| Q5 | latest invoice | the most recent invoice (sender, date, amount) |
| Q6 | latest flight | the most recent flight booking (from, to) |
| Q7 | payments | the payments currently due or overdue |

**Reproduce any entry:** on the DGX, branch-deploy its commit (`scripts/upgrade_from_git.sh` with `git switch
<branch>`, see the `dgx-deploy` memory). Set its knobs in `~/.config/kastellan/kastellan.env.local`, restart with
`systemctl --user restart kastellan-core`, check `/proc/<MainPID>/environ`, then run `bash ~/requery7.sh`. Read
results with `SELECT id, state, plan_count, finished_at-started_at, result FROM tasks WHERE id BETWEEN …` and the
notebook with `SELECT seq, kind, payload FROM task_notebook WHERE task_id = …`.

Cell format: `turns / seconds`, then the outcome.

---

## 2026-11-01 — baseline: classic loop (tasks 246–252)

- **Host / build:** DGX, #949 deployed. Ollama 0.20. `gemma4:26b-a4b-it-q8_0-ctx64k`, thinking ON
  (`reasoning_effort`), `KASTELLAN_PLANNER_MODE` unset (classic).
- **Results:** Q1 6 / 570 · Q2 7 / 1053 · Q3 2 / 297 · Q4 4 / ~120 · Q5 3 / 122 · Q6 6 / 903 · Q7 **failed**
  (in every classic baseline).

## 2026-11-02 #1 — notebook, first rounds (tasks 259–271)

- **Build:** PR #951 at 46549d3a, then fcf74bc6, ab1ba8b4, 4239846e. Ollama 0.20, gemma ctx64k, thinking ON,
  `KASTELLAN_PLANNER_MODE=notebook`.
- **Hypothesis:** a bounded per-turn prompt finishes the seven where the classic loop runs out of context.
- **Results:** every task failed, all on model behaviour; none failed on the loop's logic:
  - the method put in `tool`;
  - the whole step list re-sent on a replan;
  - a tick plus a call for the same step;
  - render keys echoed back;
  - one turn thinking through the whole `max_tokens` (408 s).
- **Learned:** the model mirrors the shape it is shown. Read the obvious intent rather than refusing (memory
  `notebook-model-mirrors-rendered-shape`).
- **Changed:** six fixes, each with a test (see PR #951).

## 2026-11-02 #2 — notebook, thinking ON (tasks 272–279)

- **Build:** f47c3167 (Q2 re-asked on d847354c). Ollama 0.20, gemma ctx64k, thinking ON, notebook.
- **Results:**
  - Q1 13 / 718, 5 rows with price + GST
  - Q2 failed at the ceiling, 17 / 922; on d847354c completed, 22 / 958 (some candidates unchecked)
  - Q3 2 / 225
  - Q4 5 / 195
  - Q5 5 / 196
  - Q6 3 / 122
  - Q7 **completed**, 21 / 936
- **Prompt size:** 5.5k–14k tokens per turn; classic reached up to ~49k.
- **Operator verdict (eyeballed, 2026-11-02):** "they seem correct". The failures are context or plan exhaustion.

## 2026-11-02 #3 — bonsai-2 27B (tasks 280–281, stopped)

- **Build:** d847354c, Ollama **0.40**. Model `bonsai-2:27b-ctx64k`: a dense qwen35-architecture model, Q2_0,
  layered with `num_ctx 65536` to match gemma's tag. Thinking ON, notebook.
- **Results:**
  - Q1 11 / 781 (row 5 differs from #2)
  - Q2 5 / 948, honest but no amounts; one turn hit the per-call timeout
- **Learned:** decode ~25 tok/s against gemma's ~42, so 42–205 s a turn. Stopped: "if bonsai is slower than
  gemma, there is no point" (operator).

## 2026-11-02 #4 — gemma, thinking OFF (tasks 283–290)

- **Build:** d847354c; Q1 re-asked on 06113d26. Ollama 0.40, `KASTELLAN_LLM_DISABLE_THINKING=1`, notebook.
- **Results:**
  - Q1 failed at 10 / 160; on 06113d26, 17 / 230, but **only 4 rows, out of order**
  - Q2 11 / 154
  - Q3 2 / 52
  - Q4 5 / 63
  - Q5 4 / 36 (same answer as #2)
  - Q6 4 / 42 (**a different answer** from #2)
  - Q7 12 / 158 (a different list)
  - Total 735 s, against #2's 3350 s.
- **Learned:** 4–6× faster (≈14 s a turn), but quality drops on the hardest question.
- **Changed:** a full tick may close a failed step (06113d26).

## 2026-11-02 #5 — gemma, selective thinking (tasks 291–300)

- **Build:** cb1f59d0 (plan, replan and answer-rewrite turns think), then 19a0124b (repeat-call guard) and
  20469667 (a replan keeps the called step). Ollama 0.40, `KASTELLAN_LLM_DISABLE_THINKING=1`, notebook.
- **Runs:** task 291 (on cb1f59d0) ran out of budget: one call was repeated for 20 turns. Task 292 (on 19a0124b)
  failed: a replan dropped the step it called. The run below is on 20469667.
- **Results:**
  - Q1 28 / 923, 5 rows but 3 bookings that #2 found are missing
  - Q2 12 / 178
  - Q3 3 / 131
  - Q4 6 / 105
  - Q5 4 / 37, **an older invoice: wrong**
  - Q6 5 / 63 (same answer as #2)
  - Q7 14 / 660
  - Total 2097 s.
- **Learned:** no clear win. Both quality misses come from stopping the search too early, which thinking at
  answer time cannot fix.
- **Operator decision:** gemma MoE, thinking ON, notebook mode: "a correct answer is more important than speed".
  The DGX was set back to `KASTELLAN_LLM_DISABLE_THINKING=0`.
- **Next:** the sift-and-scrapbook design (one broad query, one sift step, a code-rendered table).

## 2026-11-03 #6 — notebook + `sift` (tasks 301–307)

- **Build:** `main` at 3c6f7a0f (PR #955, `sift` + the scrapbook), deployed with a plain `upgrade_from_git.sh`
  (migration 0029 applied at boot). Ollama 0.40.13, `gemma4:26b-a4b-it-q8_0-ctx64k`, thinking ON
  (`KASTELLAN_LLM_DISABLE_THINKING=0`, `reasoning_effort`), `KASTELLAN_PLANNER_MODE=notebook`,
  `KASTELLAN_LLM_TIMEOUT_MS=600000`, sift knobs unset (64 reads; mail get_message / get_attachment_text,
  handoff.fetch).
- **Hypothesis:** with one broad search and one `sift`, the find-all questions finish in a few turns, and their
  tables are at least as complete as #2's.
- **Results:**
  - Q1 3 / 291. One sift (50 items, 18 reads, 56 s) kept 18. The table had all 18 rows, not 5. The date column
    was sorted as text (`DD Mon YY`). The same booking appeared once per email about it (up to 3 times), and one
    international fare was kept.
  - Q2 8 / 830. Five sifts: one over a first 50-item search, then a chain of four over a 100-item search
    (`from` = `next_from`), keeping 25 + 28 + 24 + 9. **The answer tabled only the last link**, 9 rows ("9 kept of
    14 looked at"), where about 86 were kept. The 64-read cap and about 2 reads per item gave about 30 items per
    sift.
  - Q3 2 / 123, no sift, looks right.
  - Q4 4 / 201, no sift. The PDF was read in two pages. The stated total did not equal the lump sums: the operator
    should check it.
  - Q5 4 / 101, no sift. The answer is the newest invoice (it matches Q3's list).
  - Q6 40 / 928, **"cannot determine"**: a regression against #2's 3 / 122.
    - A `mail.get_message` result was stashed.
    - The model fetched it as tool `handoff`, method `handoff.fetch`. The dispatcher matched only `fetch`, so the
      call failed with `UNKNOWN_TOOL`.
    - 35 turns then followed with the get_message call discarded as `repeated_call`, plus 2 decode failures.
  - Q7 5 / 427. A chain of three sifts kept 13 + 23 + 16. **The answer tabled only the last link** (16 rows). Kept
    rows went back to 2017: the sorter has no "now" to judge "currently due" against.
  - Total 2901 s, against #2's 3350 s.
- **Learned:**
  - `sift` makes find-all questions short in turns.
  - The answer does not join a continuation chain: the prompt's "a list of names, one per sift" is not followed.
  - The table has no notion of dates, duplicates, a row limit, or "now".
  - The handoff fetch spelling was a latent bug: the prompt and the sift allowlist say `handoff.fetch`, but the
    dispatcher wanted `fetch`.
- **Changed** (branch `fix/922-sift-measure-fixes`, not yet re-measured): the dispatcher accepts `handoff.fetch` as
  well as `fetch`; a sift from the last one's `next_from` is linked to it (`continues`) and a table naming the last
  link shows the whole chain; rows alike but for their source are shown once; `answer.table` takes `limit`; the
  sorter is told `now` and writes dates `YYYY-MM-DD`.
- **Reproduce:** as above. Same build, then `bash ~/requery7.sh`.

## 2026-11-04 #7 — the sift fixes (#957) (tasks 308–314)

- **Build:** `main` at cc9574ed (PR #957), plain `upgrade_from_git.sh` (no migration; `kastellan.env` identical
  after install). Knobs as #6 (verified in `/proc/<MainPID>/environ`).
- **Hypothesis:** with the chain joined and `handoff.fetch` served, Q6 is short again and Q2/Q7 table every link.
- **Results:**
  - Q1 7 / 908. Three sifts: one over a 50-hit search (18 kept), then a chain of two over a 100-hit search
    (34 + 25). **The table joined the chain** ("59 kept of 100 looked at; 22 duplicates shown once", 37 rows,
    dates `YYYY-MM-DD`), but had **no `order_by` and no `limit`** for "the 5 most recent". The body said
    "25 bookings" (the last link) and called the table partial: 37 of 50 items were `unread` (the read was the
    attachment text; confirmations without one were decided on the hit, leaving price/GST empty).
  - Q2 7 / 592. A first sift (28 of 29, abandoned), then a chain of two with a new criterion (24 + 15). **The
    table joined the chain** ("39 kept of 50 looked at; 1 duplicate"), unordered; **the body said "15"**. A few
    rows predate the asked range (the search filters the email date, not the invoice's).
  - Q3 2 / 138, Q4 5 / 163, Q5 3 / 76 — as before.
  - Q6 **3 / 60**: fixed (#6: 40 / 928, "cannot determine").
  - Q7 4 / 1026. A sift over the search (50 read, 25 kept, 438 s), then a sift over that scrapbook (21 kept,
    no reads). **Answered in prose with no table** ("21 payments … would need a further step").
  - Total 2963 s (#6: 2901 s).
- **Learned:** chains and the handoff spelling work live. The body's counts come from the last sift's
  summary, which carried only its own counts. Using the table's `order_by`/`limit`, and naming a table at all,
  is still left to the model, and it does not always do it.
- **Changed** (branch `fix/922-sift-chain-totals`): a sift that continues a chain carries `chain: {sifts,
  looked_at, kept}` for the whole chain, and the prompt says to quote it. Filed #960 for the rest (no
  order/limit, no table, unread items with no attachment).
- **Reproduce:** as above, then `bash ~/requery7.sh`.

## 2026-11-04 #8 — the chain totals (#961) (tasks 315–321)

- **Build:** `main` at 5f9bd7a7 (PR #961), plain `upgrade_from_git.sh` (no migration; `kastellan.env` identical
  after install). Knobs as #6 (verified in `/proc/<MainPID>/environ`). Prompt `agent_notebook` sha256 `025fc4ba…`.
- **Hypothesis:** a body that gives a count after a chain gives the chain's, matching the table note.
- **Results:**
  - Q1 4 / 276. A sift over a 50-hit search (13 reads, **37 unread**, 18 kept), then a sift over that scrapbook
    (17 of 18). **This time the table had `order_by` date desc and `limit` 5** ("showing the first 5 of 10 rows").
    3 of the 5 rows have no from/price/GST (unread items, #960 item 3).
  - Q2 4 / 382. **A chain of two** (40 + 10 looked at, 38 + 7 kept). Table note "45 kept of 50 looked at; 15
    duplicates shown once", **body "45 invoices": the chain's count, as intended** — but the table has 30 rows.
    No `order_by` (rows in email order). Only 50 hits searched (#7: 100).
  - Q3 2 / 228, Q4 4 / 188, Q5 3 / 136 (Anthropic, 2026-11-02), Q6 3 / 135 — as before.
  - Q7 4 / 538. A sift over the search (50 read with `mail.get_message`, 45 kept), then a sift over that scrapbook
    (8 kept). **A table this time** (#7: prose only). Body "8 payments", table 6 rows (2 duplicates). Kept rows
    from 2021 and 2024 as "currently due".
  - Total 1883 s (#7: 2963 s).
- **Learned:** the chain count works live (Q2). The body's count is the sorter's `kept`, which still counts
  duplicates that the table later shows once (Q2 45 vs 30 rows, Q7 8 vs 6). Using `order_by`/`limit` and
  naming a table are **not deterministic**: Q1 used them in #6 and #8, not in #7; Q7 tabled in #8, not in #7.
  One run per change cannot tell a prompt fix from luck.
- **Next:** #960 item 1 as a prompt change, measured in #9.
- **Reproduce:** as above, then `bash ~/requery7.sh`.

## 2026-11-04 #9 — an `answer` example with `order_by`/`limit` (tasks 322–328) — **worse, reverted**

- **Build:** as #8 (5f9bd7a7), with only `prompts/agent_notebook.md` replaced (sha256 `2dcc2a6e…`, in
  `agent_prompts`) and core restarted. The change: the sift section showed a whole `answer` reply (`tick` +
  `answer` with `table: {scrapbook, order_by: {date, desc}, limit: 5}`, body "Your 5 most recent bookings (12
  found):") and bullets on when to use `order_by` and `limit`. Knobs as #6.
- **Hypothesis:** shown the shape, the model orders and limits "the N most recent" tables every time (#960 item 1).
- **Results:**
  - Q1 9 / 940, **no table**: "the filtering process failed". Six sifts. Twice the model sifted the 27-row
    scrapbook `from` 64 (the search's `next_from`): 0 items, reported as a success (`looked_at: 0`,
    `remaining: 0`), which it misread. Then a sift over step 2 (only sifts) was refused.
  - Q2 4 / 265, table, unordered (as #8).
  - Q3 2 / 132, **body "Here are your 10 most recent emails with attachments:" and nothing else**: no sift, no
    table, the list not written. The example's body is a lead-in to a rendered table; copied here, it drops the
    answer.
  - Q4 5 / 166, as before.
  - Q5 3 / 408, right, plus a 1-row table (`limit` 1) it did not need.
  - Q6 3 / 256, **the body ("Hong Kong to Sydney") contradicts its own 1-row table (Tokyo Haneda → Kumamoto)**.
  - Q7 4 / 911, **"cannot determine"** (#8 had a table).
  - Total 3078 s (#8: 1883 s).
- **Learned:** a worked example is copied **whole**: its lead-in body and its `limit` landed on questions with
  no sift (Q3) and on single answers (Q5, Q6). This is the #951 lesson again: what the model is shown, it
  mirrors. A prompt fix for item 1 needs an example that cannot be mistaken for a general answer shape, or a
  code-side default. The Q1 failure exposed a loop defect.
- **Changed:** prompt reverted on the DGX (sha `025fc4ba…`, core restarted) and on the branch. Fixed in code
  (branch `fix/960-sift-from-past-end`): a sift whose `from` is at or past the end of its list is refused
  with the list's length (`sift/run.rs::check_from`), not run as an empty success.
- **Reproduce:** the tried prompt is kept on the DGX as `~/agent_notebook.md.960` (sha256 `2dcc2a6e…`); copy it over
  `~/.local/share/kastellan/prompts/agent_notebook.md`, restart `kastellan-core`, `bash ~/requery7.sh`; restore
  `~/agent_notebook.md.main961` after.

## 2026-11-04 #10 — #960 by code (PR #963) (tasks 329–335)

- **Build:** PR #963 at 42c91057 (on `main` cbb89143, #962), branch-deployed by hand (`git switch`,
  `scripts/build-release.sh`, `./target/release/kastellan-cli install` with the Matrix flags; `kastellan.env`
  identical after install). Knobs as #6 (`KASTELLAN_PLANNER_MODE=notebook` checked in `/proc/<MainPID>/environ`).
  Prompt `agent_notebook` sha256 `6d42008e…` (the sift example's `read` is a two-read list; `distinct`; the
  default order).
- **Hypothesis:** four deterministic fixes close #960's gaps without a worked answer example: a table with no
  `order_by` is newest first; an answer without a table after a sift that kept rows is shown back once; the body
  can quote `distinct`; an item with no readable attachment takes the next read.
- **Results:**
  - Q1 3 / 348, table, 5 rows. The model used the read list (attachment, then message): **0 unread** of 50
    (#8: 37), and **all 5 rows have price and GST** (#8: 3 empty). 18 kept, 6 duplicates merged, `limit` 5,
    newest first. One re-ask (a top-level `data_ceiling` key, #945 path).
  - Q2 4 / 291, a chain of two (27 + 23 looked at, 21 + 15 kept). **Body "33 invoices" = the table's 33 rows**
    (`distinct`; #8: body 45, table 30). Ordered by date (no `order_by` named). The sorter still kept one
    invoice dated before the asked range (#960 item 4, not addressed). Single read, 5 unread.
  - Q3 2 / 233, the 10 emails in a model-written table, as before. One re-ask (an invalid JSON escape).
  - Q4 7 / 330 (#8: 4 / 188), right items; its stated total still needs the operator's check (as #957).
  - Q5 3 / 65, Q6 4 / 121 — right, as before.
  - Q7 4 / 911. Read list used (message, then attachment), 0 unread; 30 kept, `distinct` 28. **A planner call
    timed out, so the answer came on the forced-answer turn**, where the show-back does not apply: the model
    wrote its own 4-row prose table and a note "28 distinct items … only a subset shown". Kept a 2021 bill as
    "currently due" (sorter judgement, as #8).
  - Total 2299 s (#8: 1883, #9: 3078). The show-back fired **0** times.
- **Learned:** the read list and `distinct` work on first use. The default order is visible in Q1 and Q2. The
  show-back cannot help an answer forced by a timeout: a forced answer after a sift that kept rows still loses
  the scrapbook's table (Q7).
- **Reproduce:** deploy 42c91057 as above, then `bash ~/requery7.sh`; `bash ~/q960.sh 329 335` dumps the
  results, sift rows and re-asks.

## 2026-11-04 #11 — #960 by code, second run (tasks 336–342)

- **Build:** as #10 (42c91057), same knobs and prompt. Run straight after #10.
- **Hypothesis:** #10's gains hold on a second run (model behaviour varies between runs, #8).
- **Results:**
  - Q1 3 / 290, table, `limit` 5, newest first. Read list used again: **0 unread** of 50. But 4 of the 5
    newest rows are mails the sorter kept with only a date and a destination (no from, price or GST): sorter
    judgement on the criterion, not unread items. 21 kept, 12 rows.
  - Q2 3 / 292, **failed**. The search returned 68 KB, which was handoff-stashed, so the sift over the step
    found no `results` and was refused. The replan then called the done step 1 again; `validate` refused it
    ("not a pending step") and the re-ask repeated it. Two older defects, filed as #964.
  - Q3 2 / 305, Q4 5 / 251 — as before.
  - Q5 4 / 248, right (same as #10), plus a 5-row table it did not need (it sifted).
  - Q6 5 / 496, **a different booking from #10's** (one re-ask, an empty-at-EOF reply).
  - Q7 6 / 1047: three sifts and one refused; the third stopped at the deadline with 36 left. **Forced answer**,
    prose, 2 items, no table. The show-back fired 0 times again.
  - Total 2929 s (#10: 2299).
- **Learned:** over two runs the read list (Q1 0 unread both times) and the default order hold. `distinct` was
  quoted where the answer gave a count. The show-back never fired: every table-less sift answer came on the
  forced turn (Q7 in both runs), which it skips. Next for #960: attach the newest sift's table to a **forced**
  answer by code. A broad search large enough to be stashed breaks the sift over it (#964).
- **Reproduce:** as #10; `bash ~/q960.sh 336 342`.

## 2026-11-04 #12 — a forced answer gets its table by code; a sift reads a stashed search (PR #966) (tasks 343–349)

- **Build:** PR #966 at 6aeb89bf (on `main` b84f86f5, #963), branch-deployed with `~/deploy-branch.sh`
  (`kastellan.env` identical after install). The #965 commit a2b59dbc came after this measure and is **not** deployed.
  Knobs as #6. Prompt `agent_notebook`: system sha256 `946fc6d4…`, unchanged by #966.
- **Hypothesis:** a forced answer after a sift that kept rows gets the newest sift's table by code; a sift over a
  stashed search reads the stash back instead of being refused; a replan told "it is done … list it under a new id"
  stops re-calling a done step (#964).
- **Results:**
  - Q1 3 / 370, table, `limit` 5, newest first, 4 of 5 rows with price and GST. 17 kept, 2 duplicates merged.
  - Q2 4 / 389, a chain of two (25 + 25 looked at). Body "32 invoices" = the table's 32 rows (`distinct`). One
    invoice dated before the asked range again (#960 item 4). **The search was not stashed this time**, so the
    #964 stash path was not exercised.
  - Q3 2 / 288, Q4 4 / 159 (total 9943, as before), Q6 3 / 87 (FJGPFY), all as before.
  - Q5 4 / 600, right (Anthropic A$219.52). **A forced answer** (0 reasoning chars), and it **has a table**:
    5 rows, "5 kept of 20 looked at".
  - Q7 4 / 543, a written answer (not forced), table of 14 rows, chain 50 → 42 → 14.
  - Total 2436 s (#10: 2299, #11: 2929). No reply re-called a done step.
- **Learned:** the one forced answer in this run kept its table. Neither #964 path came up live: the stash path is
  covered by loop tests in `sift/tests/measure_findings.rs`, the done-step refusal by unit tests in
  `notebook/reply/tests.rs`.
- **Reproduce:** `~/deploy-branch.sh fix/960-forced-table-964` (6aeb89bf), then `bash ~/requery7.sh`;
  `bash ~/q960.sh 343 349`. A forced turn shows as `llm_usage.reasoning_chars` 0 on its `plan.formulate` row.

## 2026-11-04 #13 — PR #966, second run (tasks 350–356)

- **Build:** as #12, run straight after it.
- **Hypothesis:** as #12.
- **Results:**
  - Q1 6 / 717. The same sift ran twice (turns 2 and 5, 50 items each, 15 kept each time); one re-ask (`unknown
    field step`). Table newest first, but the dates differ from run A for the same bookings (2026-10-20 three
    times): the sorter read the booking mail's date, not the flight's, in this run.
  - Q2 8 / 865, **forced**. Two sifts were refused for a `from` past their list's end (`next_from` 57 on a list of
    21; 30 on 27): #962 working, though the model still miscounts. **The table was attached by code** (24 rows,
    "27 kept of 30 looked at; 20 not yet looked at"), **but the model also wrote its own 6-row table** in the body
    above it. Two tables, the first partial.
  - Q3 2 / 226 (a numbered list, not a table), Q4 4 / 283 (9943) — right.
  - Q5 3 / 173, right, **forced**, with a 3-row table.
  - Q6 6 / 321: a different booking again (5NQ5P9, Coffs Harbour → Learmonth, from a change notification), as in
    #11.
  - Q7 4 / 701, written answer: body "43 items" = the table's 43 rows (45 kept, 2 duplicates). The sorter
    kept about 30 Qantas Hotels booking confirmations as "due or overdue", a criterion judgement.
    ⚠️ This answer turn's `plan.formulate` row was over 4 KiB and was stored as the bare `_truncated` envelope,
    which has **no `task_id`**: filed as #967.
  - Total 3286 s. No reply re-called a done step.
- **Learned:** across the two runs, all 3 forced answers had a table (#10/#11: 0 of 2). Next for #960: a
  forced answer whose body holds its own markdown table above the attached one shows two tables. Q1's sift
  being repeated and Q6's moving answer are model variance, already seen in #11.
- **Reproduce:** as #12; `bash ~/q960.sh 350 356`.

## 2026-11-05 #14 — a stashed read reaches the sorter as its text (PR #971) (tasks 357–363)

- **Build:** `main` at acb187f4 (#971), deployed with `upgrade_from_git.sh` (`kastellan.env` identical after
  install). #972's prompt wording is **not** deployed: `agent_notebook` is still `ef4a9233…` (loaded 2026-11-04).
  Knobs as #6.
- **Hypothesis:** a sift read over 64 KiB is sorted from its stashed text, not its placeholder (#968); over-cap
  `plan.formulate` rows carry `task_id` (#967).
- **Results:**
  - Q1 4 / 414, table, `limit` 5 of 9 rows, newest first, price and GST on all 5. 15 kept of 50, 2 duplicates.
    Two itineraries show twice, once per leg's destination (same price).
  - Q2 4 / 329, a chain of two (42 + 8 looked at). Body "29 invoices" = the table's 29 rows (40 kept, 11
    duplicates). One finding withheld by the guard.
  - Q3 2 / 170, **no list at all**: no sift ran, and the answer's table named `sb:emails_with_attachments`, so
    the body was one line plus the refusal line. The #960 show-back could not fire (it needs an answer with no
    `table` after a sift that kept rows; this one named a table, and no sift ran).
    Filed as #973.
  - Q4 7 / 307, right (total 9943, conditions).
  - Q5 3 / 376: a table of 12 with a forwarded payment chase first (criterion judgement).
  - Q6 3 / 229: Coffs Harbour → Sydney, a 2027 booking (as #11/#13, the answer moves between bookings).
  - Q7 5 / 933: three sifts (64 + 36 read, then 35 over the kept rows), 19 rows, some from 2016–2022: the
    sorter judged "currently due" loosely.
  - Total 2758 s. No forced answer (every final `plan.formulate` row has `reasoning_chars` > 0); no
    `plan.formulate_failed` row.
- **Learned:** whether the #968 path came up is not known: the daemon's log holds no `notebook`/`sift` lines at its
  level, and the sift rows do not say which reads were stashed. A table
  can be named with no sift behind it: filed as #973, fixed in PR #974 by showing such an answer back once.
- **Reproduce:** as #12, on `main` acb187f4; `bash ~/q960.sh 357 363`. Log `~/requery7.log.971a`.

## 2026-11-05 #15 — PR #971, second run (tasks 364–370)

- **Build:** as #14, run straight after it.
- **Hypothesis:** as #14.
- **Results:**
  - Q1 3 / 347, table, `limit` 5 of 9, newest first; one row has no origin or price. 15 kept of 50, 3 duplicates.
  - Q2 6 / 771, three sifts (the first two over earlier rows, no reads). Body "44 distinct invoices" = the
    table's 44 rows (45 kept, 1 duplicate). Dates are written three ways (`2026-09-20T13:45:33+00:00`,
    `2026-10-06 23:01`, `2026-08-14`); the order still holds, as each starts `YYYY-MM-DD`.
  - Q3 2 / 152, a numbered list of 10 (as #12/#13). The #973 shape did not recur.
  - Q4 4 / 167: the fee items and conditions right, but **"a total is not explicitly stated"** (9943 in every
    run since #949). Model variance on one read.
  - Q5 3 / 710, **forced** (`reasoning_chars` 0 on its last row; one `plan.formulate_failed`), with its table:
    the same 11 rows as #14.
  - Q6 3 / 96: Coffs Harbour → Sydney, as #14.
  - Q7 5 / 914: 19 rows, mostly 2017–2025 bills and receipts. The last sift's 31 items were all `unread` and
    were decided on their hits. The sorter's "currently due" is loose in both runs.
  - Total 3157 s (#14: 2758).
- **Learned:** across the two runs every sift table's count matched its body, and the one forced answer had its
  table. What is still wrong is judgement, not code: Q7's "currently due" (both runs), Q4's total (once), Q6's
  booking. #973 (#14's Q3) is fixed in PR #974; to be measured.
- **Reproduce:** as #14; `bash ~/q960.sh 364 370`. Log `~/requery7.log.971b`.

## 2026-11-06 #16 — an answer table naming no scrapbook ref is shown back (PR #974) (tasks 371–377)

- **Build:** PR #974 at b707f8e4 (on `main` 9ea85fc4, so #972's prompt wording is in too), branch-deployed with
  `~/deploy-branch.sh` (`kastellan.env` identical after install, `NRestarts` 0, Matrix up on the first try).
  `agent_notebook` `1658ca9a…` (new: #972). Knobs as #6.
- **Hypothesis:** #973's shape (a table named with no sift behind it) is shown back and answered with a list; #972's
  wording changes nothing measurable.
- **Results:**
  - Q1 **failed**, 1 / 90. The first reply wrote its call without the `call` wrapper (`{"step": 2, "tool": "sift",
    …}`: `unknown field step`, as in #13). The #945 re-ask (thinking off) then wrote invalid JSON: it copied the
    prompt's `"filename": "{attachments.*}"` as a key with no value. Filed as #980.
  - Q2 10 / 980: six sifts and one refused (`from` 27 past a list of 23, #962). Body "64 distinct invoices" = the
    table's 64 rows (75 kept of 100, 11 duplicates); some rows are dated before the asked range (#960 item 4).
  - Q3 2 / 143, a numbered list of 10, right. #973's shape did not recur, so its show-back was not exercised.
  - Q4 4 / 221: fee items and conditions right, **no total** again (as #15).
  - Q5 5 / 135, prose with no sift: a different invoice from #14/#15's (the same day, another sender).
  - Q6 5 / 347: Coffs Harbour → Learmonth (5NQ5P9), the booking from #11/#13.
  - Q7 4 / 699: 37 rows, about 20 of them Qantas Hotels booking confirmations (as #13): "currently due" judged
    loosely again.
  - Total 2615 s.
- **Learned:** 6/7. The one failure is a pre-existing reply shape the re-ask could not rescue (#980), not #974. Q4's
  "no total" is now 2 of the last 3 runs (9943 in every run before #15). That came with the #972 wording only in
  this run, so it is model variance until shown otherwise. #973's path still needs a live hit; its loop wiring
  is the #960 show-back's.
- **Reproduce:** `~/deploy-branch.sh` on `fix/973-table-names-no-scrapbook` (b707f8e4), then `bash ~/requery7.sh`;
  `bash ~/q960.sh 371 377`. Log `~/requery7.log.974a`.

## 2026-11-06 #17 — a call written without its wrapper is read as `call` (#980) (tasks 378–384)

- **Build:** `fix/980-bare-call-shape` at 1b61fe10 (= `main` 9fe99923, #974 merged, + #980's fix), branch-deployed with
  `~/deploy-branch.sh` (`NRestarts` 0, Matrix up on the first try). Prompt unchanged from #16. Knobs as #6.
- **Hypothesis:** the #13/#16 reply shape (`{"step": 2, "tool": …}` with no `call`) no longer fails a turn; a refusal over
  a stray call field names the fix in the re-ask. Also the second #974 run owed (#16 was the first).
- **Results:**
  - Q1 3 / 324, table, `limit` 5 of 9, newest first. 2 of 5 rows have origin, price and GST; 3 are "prepare for
    your flight" / booking-update emails with no figures (sorter judgement). 16 kept of 50, 3 duplicates.
  - Q2 4 / 374, a chain of two (63 + 47 read). Body "38 distinct invoices" = the table's 38 rows, every one dated in
    the asked range (#16 had some before it); some are the operator's own sent invoices.
  - Q3 2 / 144, a numbered list of 10, right.
  - Q4 4 / 122: fee items, **total 9943** and the conditions, all right (no total in #15/#16).
  - Q5 8 / 374, prose: "Accounts Team, 2026-11-05, $12,540.00" — the newest is a DNA Recruit *remittance*
    (Q3's list), so "invoice" is judged loosely.
  - Q6 4 / 371: Coffs Harbour → Sydney (FJGPFY, a 2027 booking), with a table of the 16 flight emails.
  - Q7 3 / 429: 44 rows, again with ~15 Qantas Hotels confirmations and 2020–2025 items; "currently due" still loose.
  - Total 2138 s (#16: 2615). **No `plan.formulate_failed` row in any task.**
- **Learned:** 7/7, the first run since #14 with no failed formulation. Whether the bare-call lift fired is **not
  visible**: a successful `plan.formulate` row keeps the plan, not the raw reply. #973's show-back did not come up
  (no table named without a sift). Task 371 (#16) would **not** have been rescued by this fix alone: its first reply
  also wrote `"attachments.*"` as a key with no value, which the parse never reached because it stopped at `step`.
  What is wrong is judgement again (Q1's figure-less rows, Q5's remittance, Q7).
- **Reproduce:** `~/deploy-branch.sh` on `fix/980-bare-call-shape` (1b61fe10), then `bash ~/requery7.sh`;
  `bash ~/q960.sh 378 384`. Log `~/requery7.log` → renamed `~/requery7.log.980a`.

## 2026-11-08 #18 — the one classic comparison run #993 asks for (tasks 387–393)

- **Build:** `main` dd814896 (#994 + #995 merged), deployed with `scripts/upgrade_from_git.sh` (both env files
  identical after install, `NRestarts` 0, Matrix up). Ollama 0.40.13, `gemma4:26b-a4b-it-q8_0-ctx64k`, thinking ON
  (`reasoning_effort`). **`KASTELLAN_PLANNER_MODE=classic`** in `.local` for this run only, confirmed in
  `/proc/<pid>/environ`, and set back to `notebook` by the same script afterwards (confirmed the same way).
- **Hypothesis:** none to test — #993 keeps classic working for one run on the post-#994 tree before deletion, so the
  record shows what retiring it gives up. Compare with #17 (notebook, 378–384, same questions).
- **Results** (turns are `plan_count`):
  - Q1 6 / 534: a table of 5, **every row with price and GST** (#17: 2 of 5).
  - Q2 4 / 605: a list of 30 invoices (#17: a 38-row table, all in range).
  - Q3 2 / 123: a numbered list of 10, right.
  - Q4 4 / 156: fee items and conditions; **no total** ("not explicitly stated"; #17: 9943).
  - Q5 4 / 309: Mackay Marina Village, 30 Oct 2026, $1,124.15.
  - Q6 5 / 151: Coffs Harbour → Learmonth (the 5NQ5P9 booking of #11/#13/#16).
  - Q7 5 / 282: overdue and upcoming payments, prose lists.
  - Total 2160 s (#17: 2138). **No `plan.formulate_failed` row in any task.**
- **Learned:** on this tree classic is not worse by count: 7/7 and about the same wall time. It wins Q1's figures, and
  loses Q4's total and Q2's table. Single run, so per-question differences are within the variance seen across #14–#17.
  The case for retiring it is not quality but upkeep: one loop, one prompt, one set of tests. The five plan features only
  classic can produce (#996) are not exercised by these questions.
- **Reproduce:** `~/classic993.sh` on the DGX (it switches `.local`, runs `bash ~/requery7.sh`, switches back);
  `bash ~/q960.sh 387 393`; bodies in `~/classic993.bodies`. Log `~/requery7.log` → renamed `~/requery7.log.classic993`.

## 2026-11-09 #19 — #996's five ports on the live tree, first run (tasks 394–400)

- **Build:** `main` c209a8dd (#998, #1002, #1003, #1007, #1009 merged), deployed with `scripts/upgrade_from_git.sh`
  (`NRestarts` 0, Matrix up; installed `agent_notebook.md` sha256-equal to the repo's). Knobs as #18 but
  `KASTELLAN_PLANNER_MODE=notebook` (confirmed in `/proc/<pid>/environ`).
- **Hypothesis:** the prompt and reply changes of #996 (`l1_insight`, `l3_skill`, `python_skill`, `floor_request`,
  `invoke_skill`; `deny_unknown_fields` on the reply) do not cost the seven questions anything, and the planner does
  not raise those fields where nothing calls for them. Compare with #17 (notebook) and #18 (classic).
- **Results** (turns are `plan_count`):
  - Q1 3 / 340: table, 5 of 18 rows; **1 of 5** with price and GST (#17: 2, #18: 5).
  - Q2 9 / 787: four unchained sifts; a 36-row table, all in range; the body says "13" (the last sift's kept).
  - Q3 2 / 214: a table of 10, right.
  - Q4 4 / 216: fee items, **total 9943**, conditions — right.
  - Q5 9 / 939: **no answer.** Four near-identical sifts (kept 12, 11, 30, 0). The fourth hit the 15-minute ceiling
    after its reads (`stopped: "time"`, `sorter_calls: 0`). The forced answer said nothing matched, and got no table
    because the newest sift kept none → issue 1012.
  - Q6 4 / 136: Coffs Harbour → Learmonth (as #18).
  - Q7 4 / 529: a 6-row table, again with 2020/2021 items.
  - Total 3161 s (#17: 2138, #18: 2160). **No `plan.formulate_failed` row in any task.**
- **Learned:** 6/7. The miss is the old judgement problem (repeat the search rather than answer from what is
  kept), made visible by the ceiling, not the ports. **None of the 43 readable turns raised any of the five fields**
  (17 more turns were over-cap rows, stored truncated with `_truncated`). No `l1.*`/`l3.*` rows.
- **Reproduce:** `bash ~/requery7.sh`; `bash ~/q960.sh 394 400` (→ `~/q996a.txt`). Log → `~/requery7.log.996a`.

## 2026-11-09 #20 — #996's five ports, second run (tasks 401–407)

- **Build, knobs, hypothesis:** as #19, run straight after it.
- **Results:**
  - Q1 4 / 730: table, 5 of 13, **every row with price and GST** (first notebook run to match #18). The rows are the
    newest *flight dates* (2027), and two sifts read the same 50 items.
  - Q2 6 / 496: "35 distinct" = the 35-row table; one row dated 2024-12-05 (outside the asked range).
  - Q3 2 / 145: a numbered list of 10, right.
  - Q4 4 / 136: fee items, **total 9943**, conditions — right (both runs; #18 classic had no total).
  - Q5 3 / 197: Garmin, 2026-11-07, $20.00, with a 5-row table.
  - Q6 3 / 80: Coffs Harbour → Sydney (the FJGPFY 2027 booking, as #17).
  - Q7 5 / 468: one overdue invoice ($19,431.18) plus a 3-row table carrying 2020 Qantas Hotels items.
  - Total 2252 s. **No `plan.formulate_failed` row in any task.**
- **Learned:** 7/7. Over #19–#20: 13 of 14 answered, no failed formulation, no agent-raised field anywhere. The
  ports are neutral on these questions, which is what the hypothesis asked; they are still **unexercised live**
  (none of the seven questions calls for a skill, an insight or a floor raise). Per-question differences (Q1's
  figures, Q2's count, Q6's booking) are within the spread of #14–#18. On this evidence #996 can close.
- **Reproduce:** as #19; `bash ~/q960.sh 401 407` (→ `~/q996b.txt`). Log → `~/requery7.log.996b`.

## 2026-11-09 #21 — #1012's fix: kept rows accumulate over a run's sifts, first run (tasks 408–414)

- **Build:** `main` 32452ccb (#1014 merged), deployed with `scripts/upgrade_from_git.sh` (generated env byte-identical
  to the backup, `NRestarts` 0, Matrix up; installed `agent_notebook.md` sha256-equal to the repo's,
  `KASTELLAN_PLANNER_MODE=notebook` in `/proc/<pid>/environ`). Knobs as #19.
- **Hypothesis:** a forced answer whose newest sift kept nothing (#19's Q5, task 398) now carries the rows the run's
  earlier sifts kept; the other questions are unaffected. Compare with #19–#20.
- **Results** (turns are `plan_count`, then seconds):
  - Q1 3 / 339: a table of 5 (of 7 rows), 2027-06-02 first; one row without price and GST.
  - Q2 11 / 1000: **the #1012 shape, recovered.** Five sifts (kept 25, 23, 29, 38, then 0 of 0 looked at, 50
    remaining); the forced answer carries every kept row. ⚠️ **The joined table repeats a message once per sift** when
    the sifts named their fields differently (`sender` vs `from.name`/`from.address` vs `from`): sparse columns, and
    e.g. message 37491 in four rows. The body's own list (3 invoices) disagrees with the table.
  - Q3 2 / 137: a numbered list of 10, right.
  - Q4 4 / 160: fee items, **total 9943**, conditions — right (as #19–#20).
  - Q5 3 / 140: Garmin, 2026-11-07, $20.00, with a 1-row table.
  - Q6 5 / 204: Coffs Harbour → Learmonth (April 2027). **One `plan.formulate_failed`:** the call echoed the rendered
    `tool_doc` key, refused by `deny_unknown_fields` (#1009), and the #945 re-ask recovered it.
  - Q7 3 / 363: "36 distinct" = a 36-row table, again carrying 2016–2023 items and Qantas Hotels confirmations.
  - Total 2343 s (#19: 3161, #20: 2252).
- **Learned:** 7/7. #1012's fix does what it says: the run that ended with an empty newest sift still answered with a
  table. Its cost is visible: a table joined over sifts with different field names is not deduplicated by message.
- **Reproduce:** `bash ~/requery7.sh`; `bash ~/q960.sh 408 414` (→ `~/q1014a.txt`). Log → `~/requery7.log.1014a`.

## 2026-11-09 #22 — #1012's fix, second run (tasks 415–421)

- **Build, knobs, hypothesis:** as #21, run straight after it.
- **Results:**
  - Q1 3 / 395: a table of 5 (of 10 rows), **every row with price and GST**; the rows are 2027 flight dates, and one
    reads Coffs Harbour → Perth.
  - Q2 10 / 769: four sifts (kept 24, 22, 25, then 18 of 25); the answer names the last one: 17 invoices, one sender per
    row, no cross-sift duplicates (the model chose its table; nothing was forced). One `plan.formulate_failed`: a
    call on a step already done, refused and re-asked.
  - Q3 2 / 120: a numbered list of 10, right.
  - Q4 5 / 227: fee items, **total $9,943**, conditions — right.
  - Q5 3 / 103: Garmin, 8 November 2026 01:35 AEDT, $20.00 (the local date; #21 gave the UTC date 2026-11-07).
  - Q6 4 / 186: Coffs Harbour → Learmonth.
  - Q7 5 / 742: "20 payments" = a 20-row table; again 2020–2024 items and Qantas Hotels confirmations.
  - Total 2542 s.
- **Learned:** 7/7. Over #21–#22: **14 of 14 answered** (#19–#20: 13 of 14), and the #1012 shape (#21's Q2)
  answered with its kept rows. Two failed formulations, both recovered by the #945 re-ask: a mirrored `tool_doc`
  key (#21's Q6) and a call on a done step (#22's Q2). The open defect is the forced join's duplicate rows (#1018).
  Q7 still lists years-old items as "currently due" (the judgement problem of #14–#20).
- **Reproduce:** as #21; `bash ~/q960.sh 415 421` (→ `~/q1014b.txt`). Log → `~/requery7.log.1014b`.

## 2026-11-14 #23 — #1021 deployed (#1019, #1018), first run (tasks 423–429)

- **Build:** `main` at 602c18a5 (PR #1021), deployed with `scripts/upgrade_from_git.sh`; knobs as #21.
- **Hypothesis:** a forced answer's table shows each message once, its sources merged (#1018); a call on the
  forced re-ask fails in the cap's words, not "not a plan" (#1019).
- **Results** (turns / seconds):
  - Q1 7 / 922: a 50-item sift kept 14; two sifts were refused (`limit`, then a `read` with no `tool`) and two more
    over the 14 read nothing (the attachment-only read applied to none). One `tick` on no current step, one request
    timeout. The answer says price and GST were not found. Its table has 10 columns (three sifts' field names, joined)
    and message 39152 in two rows: once merged with 39153, once alone.
  - Q2 8 / 740: sifts kept 23 of 26, then 22 of 29; a `from: 29` sift over the 22-row scrapbook was refused, and a
    sift over 21 of them kept 12. The answer gives those 12 ("12 kept of 21 looked at"): the earlier sifts' rows are
    lost to a narrowing re-sift.
  - Q3 2 / 98: a numbered list of 10, right.
  - Q4 7 / 347: fee items, **total $9,943**, conditions — right.
  - Q5 4 / 215: Mia Harper, 10 November 2026, $47.00 (message 39309).
  - Q6 3 / 81: Cairns → Coffs Harbour.
  - Q7 **failed** 3 / 704: sifts kept 39 of 50, then 3 of the 39. The next reply was malformed JSON (`expected ':'
    at line 25 column 132`, `finish_reason: stop`); the thinking-off re-ask returned the same 1852 characters.
  - Total 3107 s.
- **Learned:** 6/7. One malformed-JSON reply survived the re-ask: the model repeated it exactly.

## 2026-11-14 #24 — #1021, second run (tasks 430–436)

- **Build, knobs, hypothesis:** as #23, run straight after it.
- **Results:**
  - Q1 4 / 736: two sifts over the same 50 kept 10 each. The answer's table has **5 rows with merged sources**
    (`39153, 39152`; `38996, 38983, 38836`) and "10 kept of 50 looked at; 5 duplicates shown once" — #1018 live.
    3 of 5 rows have price and GST.
  - Q2 9 / 875: four sifts. The answer names a two-link chain (24 of 27, then 16 of 23, nothing remaining): a
    38-row table, "40 kept of 50 looked at; 2 duplicates shown once". The prose says 40 (kept, not distinct). One
    `floor_request` on a `sift`, refused and re-asked.
  - Q3 2 / 125: a numbered list of 10, right.
  - Q4 7 / 276: fee items, **total $9,943** — right. One `tick` on no current step, recovered.
  - Q5 5 / 700: $47.00 on 10 November 2026, now from "Jutta Herb" (#23 said Mia Harper). One turn ran out of room:
    16384 completion tokens of thinking, 408 s, re-asked.
  - Q6 5 / 577: two 17 November flights (Cairns → Coffs Harbour, Brisbane → Sydney) and no pick. One turn ran out of
    room, as in Q5.
  - Q7 3 / 341: 13 rows "currently due or overdue", again including 2016–2024 items.
  - Total 3630 s.
- **Learned:** 7/7. Over #23–#24: **13 of 14** (#21–#22: 14 of 14). #1018 is visible in Q1 (#24). Defects seen:
  - the forced join still shows a message twice when two sifts named their fields differently (#23 Q1);
  - a narrowing re-sift drops the earlier rows (#23 Q2);
  - two out-of-room thinking turns (#24 Q5, Q6), each about 400 s;
  - the Q7 judgement problem (#14–#22).
- **Reproduce:** `bash ~/requery7.sh` twice; `bash ~/q960.sh 423 436` (→ `~/q1021.txt`). Logs →
  `~/requery7.log.1021a`, `~/requery7.log.1021b`.

## 2026-11-16 #25 — #1038 deployed (the sift's default reads are the advertised ones), first run (tasks 437–443)

- **Build:** `main` 55e900b3 (PR #1038), deployed with `scripts/upgrade_from_git.sh` (both env files identical to
  their `bak-pre1038` backups, `NRestarts` 0, Matrix up, installed prompts sha256-equal to the repo's); knobs as #21.
- **Hypothesis:** with `KASTELLAN_SIFT_READ_METHODS` unset, a sift's reads are the advertised methods and the planner
  sees them in `<tools>`; no sift is refused for naming a read it was not offered.
- **Results** (turns / seconds):
  - Q1 8 / 907: a 100-item sift read 64 (kept 33, 36 remaining), then a 50-item sift looked at 16 (kept 5, 34 not
    looked at). A 4-row table, "1 duplicate shown once", **price and GST empty** in every row; the prose says so.
  - Q2 6 / 903: three sifts (kept 45 of 50, then 5 and 3 of 45) **made no reads** — every item counted `unread`. A
    36-row table whose `total` column is empty; the prose says "3 invoices". One call on a done step (refused with the
    fix, recovered), one request timeout.
  - Q3 2 / 252: a numbered list of 10, right.
  - Q4 5 / 180: fee items, **total $9,943**, conditions — right.
  - Q5 3 / 240: one 20-item sift kept 11; $47.00 on 10 November 2026 (as #24).
  - Q6 4 / 214: Cairns → Coffs Harbour, 17 November.
  - Q7 3 / 288: a 28-row table, again with 2016–2024 items.
  - Total 2984 s.
- **Learned:** 7/7, no refused sift. Two answers are complete in shape and empty in content (Q1 price/GST, Q2 amounts):
  in Q2 the sifts planned no reads at all, so the sorter decided every item on its hit.

## 2026-11-16 #26 — #1038, second run (tasks 444–450)

- **Build, knobs, hypothesis:** as #25, run straight after it.
- **Results:**
  - Q1 4 / 469: a 50-item sift read every item (kept 31), a re-sift kept 24; a 5-row table, **every row with price and
    GST**, ordered by date ("showing the first 5 of 23 rows"). The best Q1 so far.
  - Q2 6 / 606: two sifts over the same 29 of 50 (kept 24, 26; one sift refused between them), then the remaining 21
    (kept 12). A 35-row table, every row with an amount; one row predates the asked date.
  - Q3 2 / 141: a numbered list of 10, right.
  - Q4 **failed** 4 / 132: the attachment read (step 3) failed `INVALID_PARAMS` (the filename), the next reply ticked
    step 3 **and** called it again, re-listed. Refused as "`tick.step` 3 is not the current step 4 (nor a failed
    one)" — step 3 *had* failed — and the re-ask sent the same reply back.
  - Q5 **failed** 4 / 519: a 10-item sift kept 6, a sift over the 6 made no reads (kept 0, 6 unread), a sift was
    refused (`not a list`, recorded `BLOCKED`: #1040 fixes the code), a call on done step 1 was refused with the fix,
    then a tick on done step 1 with no step pending: "there is no current step to tick", re-asked, the same again.
  - Q6 5 / 265: Cairns → Coffs Harbour.
  - Q7 6 / 910: one 50-item sift kept 3; a 2-row answer.
  - Total 3042 s.
- **Learned:** 5/7. Over #25–#26: **12 of 14** (#23–#24: 13 of 14). Both failures are a **refused `tick` the re-ask
  did not fix**: the refusal named neither the step's state nor what to send instead, so the model saw nothing to
  change. Fixed by code in PR #1041: each tick refusal says whether the step failed, is done, is pending or is not
  listed, what to send instead, and which step is current (`notebook::reply::tick_refused`). Also seen: sifts that
  plan no reads (#25 Q2, #26 Q5), and Q4, right in every earlier run, can now fail on an attachment filename.
- **Reproduce:** `bash ~/requery7.sh` twice; `bash ~/q960.sh 437 450` (→ `~/q1038.txt`). Logs →
  `~/requery7.log.1038a`, `~/requery7.log.1038b`.

## 2026-11-16 #27 — #1041 deployed (a refused tick says what to send instead), first run (tasks 451–457)

- **Build:** `main` f4fbba8a + docs-only #1042 (PR #1041), deployed with `scripts/upgrade_from_git.sh` (both env files
  identical to their `bak-pre1041` backups, `NRestarts` 0); knobs as #21.
- **Hypothesis:** no task fails on a refused `tick`; #1040's codes read `SIFT_REFUSED`.
- **Results** (turns / seconds):
  - Q1 3 / 437: one 50-item sift read every item (kept 26); a 5-row table, price and GST in **one** row only.
  - Q2 6 / 971: four sifts, **none made a read**: two planned none (`read_methods: []`), two planned reads that resolved
    to nothing (38 of 38 `unread`). A 34-row table whose `total` column is empty; the prose says so. One request
    timeout.
  - Q3 2 / 142: a numbered list of 10, right.
  - Q4 5 / 270: fee items, **total $9,943**, conditions — right (step 2's filename failed `INVALID_PARAMS`, recovered).
  - Q5 3 / 586: a 10-item sift kept 6; "the amount is unknown" for each (one turn cut off by `max_tokens`).
  - Q6 6 / 618: Cairns → Coffs Harbour. A sift refused (`missing field keep_if`, code `SIFT_REFUSED`), then a tick on
    the failed step refused with #1041's words; the next reply was usable.
  - Q7 **failed** 3 / 653: the reply after two sifts was not JSON, `expected ':' at line 20 column 132`.
    `raw_at_error` (#1024) shows why: a sift read written `"parameters": {"message_id": "{message_id}",
    "attachments.*"}}`, a key with no value. The thinking-off re-ask sent the **same 1454 chars** back (task 429's
    shape).
  - Total 3677 s.

## 2026-11-16 #28 — #1041, second run (tasks 458–464)

- **Build, knobs, hypothesis:** as #27, run straight after it.
- **Results:**
  - Q1 6 / 1009: a 50-item sift kept 18, then two sifts over them made no reads (every item `unread`), a fourth
    stopped at the deadline after 0 of 50. A 14-row table with price and GST empty, and prose saying none was found.
  - Q2 6 / 837: a 59-item sift (kept 22), one refused (`from` 26 past the end of 22 items, `SIFT_REFUSED`), a refused
    tick recovered, then two 50-item sifts that read every item. A 36-row table, **every row with an amount**; one
    row predates the asked date (as #26).
  - Q3 2 / 151: a numbered list of 10, right.
  - Q4 4 / 197: fee items, total $9,943, conditions — right.
  - Q5 6 / 204: Mia Harper, 10 November 2026, $47.00 (as #24–#25).
  - Q6 3 / 59: Cairns → Coffs Harbour.
  - Q7 **failed** 7 / 982: a 50-item sift kept 7, then **three sifts in a row made no reads** (the model guessed the
    cause, "'message_id' was not included in the extracted fields"), then single-message reads, then the time ceiling.
    The forced answer turn sent a tick and no answer, then a tick and a `call`: failed with four sifts' kept rows in
    hand ([#1044](https://github.com/hherb/kastellan/issues/1044)).
  - Total 3439 s.
- **Learned:** **12 of 14** (as #25–#26), but neither failure is a refused tick: both refused ticks (Q6 of #27, Q2 of
  #28) recovered on #1041's words, and both refused sifts read `SIFT_REFUSED` (#1040). The failures are new shapes: (1)
  a syntax error the re-ask could not fix because it named only a line and column — the re-ask now quotes the line (PR
  for #1024's second half); (2) a forced answer turn that kept working (#1044). Zero-read sifts are frequent: of 21
  sifts, seven planned reads that resolved for no item and three planned none. The model can only guess why: #1043's
  `unread_why` (deployed after this run) names the placeholder.
- **Reproduce:** `bash ~/requery7.sh` twice; `bash ~/q960.sh 451 464` (→ `~/q1041.txt`). Log →
  `~/requery7.log.1041ab`.

## 2026-11-16 #29 — #1043 deployed (a zero-read sift says why), first run (tasks 465–471)

- **Build:** `main` 5de5fed6 (PR #1043), deployed with `scripts/upgrade_from_git.sh` (both env files identical to their
  `bak-pre1043` backups, `NRestarts` 0); knobs as #21.
- **Hypothesis:** every zero-read sift carries `unread_why`, and the next reply fixes the placeholder it names.
- **Results** (turns / seconds):
  - Q1 4 / 588: a 50-item sift kept 17, a sift over them kept 13; a 5-row table, **price and GST in every row**.
  - Q2 4 / 519: two chained sifts (58 then 57 reads); a 33-row table, every row with an amount.
  - Q3 2 / 148: a numbered list of 10, right.
  - Q4 4 / 151: fee items, total $9,943, conditions — right.
  - Q5 3 / 238: Jutta Herb, 10 November 2026, $47.00 (as #24–#28).
  - Q6 3 / 57: Cairns → Coffs Harbour.
  - Q7 3 / 416: one 50-item sift kept 32; a 31-row table led by the overdue Dynamic Hydro bill, but with hotel booking
    confirmations from 2020–2025 in it.
  - Total 2117 s.

## 2026-11-17 #30 — #1043, second run (tasks 472–478)

- **Build, knobs, hypothesis:** as #29, run straight after it.
- **Results:**
  - Q1 3 / 465: a 50-item sift kept 21; a 5-row table, price and GST in **one** row only.
  - Q2 4 / 410: two chained sifts (64 then 38 reads); a 35-row table, every row with an amount.
  - Q3 2 / 134: a numbered list of 10, right.
  - Q4 4 / 115: fee items, total $9,943, conditions — right.
  - Q5 3 / 523: **no amount**. A 10-item sift read only `mail.get_message` (no attachment text), kept 7; the answer
    names the likely invoice and says it would need to read the attachment. One turn hit `max_tokens` while thinking
    (16384 tokens, empty reply, 397 s); the blank-completion re-ask recovered.
  - Q6 5 / 679: booking EZLAQ7 (Coffs Harbour → Melbourne, 22 November), plus QF1891 Cairns → Coffs Harbour. The same
    thinking runaway on one turn (410 s), recovered.
  - Q7 3 / 385: one 50-item sift kept 27; a 27-row table, the same mix as #29 (hotel confirmations included).
  - Total 2711 s.
- **Learned:** **14 of 14** (#27–#28: 12 of 14), but the hypothesis was **not tested**: none of the 11 sifts had every
  item unread (#28: 10 of 21), so `unread_why` never fired. Fewer sifts per task (at most 2) is the likelier cause than
  any change the model could see. No syntax-error decode either, so #1045's quoted line is still untested live. New
  weak spots: (1) a thinking turn can spend all 16384 tokens and answer nothing (2 turns, ~400 s each); (2) Q5's
  sift chose not to read the attachment, so the answer had no amount; (3) Q7 counts booking confirmations as payments
  due.
- **Reproduce:** `bash ~/requery7.sh` twice; `bash ~/q960.sh 465 478` (→ `~/q1043.txt`). Log →
  `~/requery7.log.1043ab`.

## 2026-11-18 #31 — #1046 deployed (a failed forced-answer turn is answered by code), first run (tasks 479–485)

- **Build:** `main` 737c5820 (PR #1046), deployed with `scripts/upgrade_from_git.sh` (both env files identical to their
  `bak-pre1046` backups, `NRestarts` 0, prompt sha256s equal to `main`'s); knobs as #21.
- **Hypothesis:** a forced-answer turn that fails is answered by code (`forced_answer_failed_partial_used`); still owed
  from #29–#30: `unread_why` on a zero-read sift, and a syntax error's re-ask quoting its line.
- **Results** (turns / seconds):
  - Q1 4 / 938: two 50-item sifts kept 18 and 17; a table with route, price and GST, but the body says those fields
    could not be extracted. One call hit the 600 s request timeout.
  - Q2 3 / 232: a 14-row invoice table, most rows with an amount.
  - Q3 2 / 166: a numbered list of 10, right.
  - Q4 7 / 279: fee items and conditions, right.
  - Q5 3 / 355: Optus, 17 November 2026, $106.25 (a newer invoice than #24–#30's), right.
  - Q6 3 / 64: Coffs Harbour → Melbourne, QF1299, 22 November.
  - Q7 7 / 991: three sifts (one refused: `from` 27 on an 11-item scrapbook, carried from a step-list sift) kept 6;
    the answer says it cannot tell which are due. One request timeout.
  - Total 3025 s.

## 2026-11-18 #32 — #1046, second run (tasks 486–492)

- **Build, knobs, hypothesis:** as #31, run straight after it.
- **Results:**
  - Q1 7 / 943: **wrong**: "no domestic Qantas bookings". Two sifts kept 41 then 28; a third, **over the second's
    scrapbook**, wrote `{message_id}` / `{attachments.*}`, made no reads and kept 0 (`unread_why`: "names nothing in
    item 0 (its fields: fields, source)"); a fourth over the search stopped on `time` after its 50 reads.
  - Q2 5 / 940: 37 candidates, **no amounts**. The same shape: two sifts over the first's scrapbook named `{attachments.*}`
    then `{message_id}` with `index: 0`; both read nothing (`unread_why` twice), and the model never found the path.
    One turn refused (a call on done step 1), one request timeout.
  - Q3 2 / 165: a numbered list of 10, right.
  - Q4 5 / 170: fee items, right.
  - Q5 4 / 145: Optus, $106.25, right.
  - Q6 2 / 423: the first turn spent all 16384 tokens thinking (399 s, empty reply); the answer names QF1299 and QF1891
    but not an origin.
  - Q7 7 / 911: Dynamic Hydro $680 overdue and a $4,065 PAYG debt; the last sift stopped on `time`.
  - Total 3697 s.
- **Learned:** **14 of 14 completed, about 9 right.** No forced-answer turn failed, so `forced_answer_failed_partial_used`
  is still unseen; no syntax-error decode either. `unread_why` **fired for the first time (3×), and exposed a code
  defect rather than a model one**: a sift `over` a scrapbook sees items shaped `{"fields": …, "source": …}`, so the
  placeholders the planner writes for the original items name nothing, and the listed names (`fields, source`) did not
  tell it what to write. Fixed by code (placeholders fall back to a row's `source`, then its `fields`; the why lists
  those names). The thinking runaway recurred → [#1047](https://github.com/hherb/kastellan/issues/1047), with three
  600 s request timeouts whose cause is unrecorded.
- **Reproduce:** `bash ~/requery7.sh` twice; `bash ~/q960.sh 479 492` (→ `~/q1046.txt`). Log → `~/requery7.log.1046ab`.

## 2026-11-20 #33 — #1048 deployed (a follow-up sift reads its rows' source), first run (tasks 493–499)

- **Build:** `main` fe62bbc1 (PR #1048), deployed with `scripts/upgrade_from_git.sh` (both env files identical to their
  `bak-pre1048` backups, `NRestarts` 0, prompt sha256s equal to `main`'s); knobs as #21.
- **Hypothesis:** a sift `over` a scrapbook now makes its reads (#32's Q1/Q2 read nothing); still owed:
  `forced_answer_failed_partial_used`, a syntax error's re-ask quoting its line.
- **Results** (turns / seconds):
  - Q1 5 / 994: three sifts (50, then **28 and 28 reads over the scrapbook**, 0 unread): a 22-row route table, but no
    price or GST in any row, and the body says so. One request timeout (pc 4).
  - Q2 4 / 412: 35 invoices with amounts; the second sift read 39 over the first's 21 items.
  - Q3 2 / 221: a numbered list of 10, right.
  - Q4 4 / 188: fee items and conditions, right.
  - Q5 4 / 292: DNA Recruit, 19 November, $4,029.43 (a newer invoice than #32's Optus).
  - Q6 4 / 332: Coffs Harbour → Cairns (via Sydney, Brisbane), 15 January 2027, right.
  - Q7 4 / 906: two sifts stopped at 63–64 of 100 reads; an 8-row table, half with amounts; the body says it cannot
    tell which are due. One request timeout (pc 3).
  - Total 3345 s.

## 2026-11-20 #34 — #1048, second run (tasks 500–506)

- **Build, knobs, hypothesis:** as #33, run straight after it.
- **Results:**
  - Q1 3 / 509: one sift, 15 kept; 5 rows, one with price and GST (113.44 / 10.31 AUD).
  - Q2 4 / 444: 37 invoices with amounts; the second sift read 51 over the first's 22 items.
  - Q3 2 / 219: a numbered list of 10, right.
  - Q4 4 / 150: fee items and conditions, right.
  - Q5 4 / 616: **the thinking runaway again** (pc 3: `length`, 0 chars, 400 541 ms); answered H & J Herb Nominees
    $43,200 from the user's own "invoice Cooktown" email — arguably not *received*.
  - Q6 4 / 225: Coffs Harbour → Cairns, 15 January 2027, as #33, right.
  - Q7 4 / 628: **wrong**: one "overdue" Qantas hotel reminder dated 2020; the table is mostly paid receipts.
  - Total 2985 s.
- **Learned:** **14 of 14 completed, about 9 right** (not: Q1 ×2, #33's Q7 (cannot tell which are due), #34's Q5
  (arguably not received), #34's Q7). **#1048 works live:** every follow-up sift over a scrapbook made its reads (493:
  28 + 28, 494: 39, 501: 51; no `unread_why`), and Q2 now has amounts in both runs (#32: none). Q1's missing prices are
  the sorter's extraction now, not unread items. The runaway recurred once (504) and two 600 s timeouts (493, 499) →
  [#1047](https://github.com/hherb/kastellan/issues/1047) fixed by code in PR #1049 (a blank `length` reply on a
  thinking turn is asked again without thinking; failed rows carry `elapsed_ms` and `thinking`). Still unseen:
  `forced_answer_failed_partial_used`, a syntax-error re-ask.
- **Reproduce:** `bash ~/requery7.sh` twice; `bash ~/q960.sh 493 506` (→ `~/q1048.txt`). Log → `~/requery7.log.1048ab`.

## 2026-11-21 #35 — #1049 deployed (a thinking runaway is asked again without thinking), first run (tasks 507–513)

- **Build:** `main` 555d635d (PR #1049), deployed with `scripts/upgrade_from_git.sh` (both env files identical to their
  `bak-pre1049` backups, `NRestarts` 0, prompt sha256s equal to `main`'s); knobs as #21.
- **Hypothesis:** a runaway (`length`, 0 chars, ~400 s) now costs one thinking-suppressed re-ask, not a second thinking
  turn; every `plan.formulate_failed` row carries `elapsed_ms` and `thinking`.
- **Results** (turns / seconds):
  - Q1 3 / 561: 5 rows, 3 with price and GST; the intro still says no prices could be found. Turn 1 was a **syntax
    error** (`expected ':'`, the line `"attachments.*"}` with no value); the re-ask (#1045) made the next turn a call.
  - Q2 5 / 937: three sifts (50 → 38 → 35 kept); the third, over the scrapbook, stopped on `time` at item 0; the
    table has totals for most rows, the body says the sender/date could not be read.
  - Q3 2 / 186: a numbered list of 10, right.
  - Q4 5 / 190: fee items, total $9,943, conditions, right.
  - Q5 5 / 163: a self-sent $51,041.05 invoice (the user's own) — not *received* (as #34).
  - Q6 7 / 907: **wrong**: "cannot determine". Turn 6 failed with `request_timeout: true` at `elapsed_ms` 207 567:
    the call was clamped to the task deadline (`ceiling::call_timeout`), not a hung backend — the new field shows it.
    Turn 7 was the forced answer.
  - Q7 4 / 733: Starlink, Garmin, Optus right; Jack Clark listed twice, a paid Mia Harper invoice beside an overdue one.
  - Total 3677 s.

## 2026-11-21 #36 — #1049, second run (tasks 514–520)

- **Build, knobs, hypothesis:** as #35, run straight after it.
- **Results:**
  - Q1 3 / 492: 5 rows, no price or GST in any.
  - Q2 4 / 824: 12 invoices with amounts, right. **Runaway** at pc 3 (`length`, 16384 tokens, `thinking: true`,
    403 314 ms); the next turn answered in **17 372 ms** with `reasoning_chars: 0`, `retry_count: 1`.
  - Q3 2 / 169: a numbered list of 10, right.
  - Q4 4 / 138: fee items, total, conditions, right.
  - Q5 5 / 212: the same self-sent invoice as #35.
  - Q6 4 / 773: Melbourne → Coffs Harbour, 25 November 2026, right. **Runaway** at pc 2 (398 801 ms); re-ask 12 235 ms.
  - Q7 6 / 959: **wrong**: a 2026-08 invoice, a 2023 Starlink reminder, a 2020 Qantas hotel booking. **Runaway** at
    pc 2 (403 550 ms); re-ask 13 233 ms.
  - Total 3567 s.
- **Learned:** **14 of 14 completed, 6 right** (not: Q1 ×2 partial, #35's Q2/Q6/Q7, both Q5s, #36's Q7). **#1049 works
  live:** all three runaways (515, 519, 520) were followed by the suppressed re-ask (`thinking: true` on the failed row,
  `reasoning_chars: 0` on the reply, 12–17 s) and each task went on to complete. The first ~400 s of each runaway is
  still spent: option 1 of #1047 (cap or budget the reasoning) was not taken. The runaway rate was higher here (3 of 59
  turns, all in #36). The one `request_timeout` was the task deadline, readable now from `elapsed_ms`. The syntax-error
  re-ask recovered on its first live occurrence (507). Q5's self-sent invoice and Q7's stale "due" items are
  model-side. Still unseen: `forced_answer_failed_partial_used`.
- **Reproduce:** `bash ~/requery7.sh` twice; `bash ~/q1049.sh 507 520` (→ `~/q1049.txt`; `q960.sh` plus each failed
  formulation's `thinking`/`elapsed_ms`/`finish_reason`). Log → `~/requery7.log.1049ab`.

## 2026-12-06 #37 — #1059–#1062 deployed (`sift.finished` counts why an item was undecided), first run (tasks 521–527)

- **Build:** PR #1062's branch at 5e29cce1 (`main` 52d6d603 with #1059, #1060, #1061, plus #1062), deployed with
  `~/deploy-branch.sh` (both env files identical to their `bak-pre1062` backups, `NRestarts` 0, Matrix up, prompt
  sha256s equal to the branch's; the #1059 notebook prompt registered at this start); knobs as #21.
- **Hypothesis:** nothing changes for the planner (#1062 adds an audit key only); every `sift.finished` row carries
  `undecided_reasons`. #1059's prompt line (`list`, "never put it in a call") does no harm.
- **Results** (turns / seconds):
  - Q1 4 / 515: 2 rows, both with price and GST; says it could not find 5 (4 kept of 50, 2 duplicates).
  - Q2 8 / 715: a table of 36 rows from three sifts, amounts in most; the body counts 12; the user's own sent
    invoices are among them. One `sift.refused` ("step 2 has no successful result to sift"), recovered.
  - Q3 2 / 150: a numbered list of 10, right.
  - Q4 5 / 165: fee items, total, conditions, right.
  - Q5 5 / 446: right — the newest received invoice (2026-12-02). A newer received invoice now exists than in
    #35/#36, so this is the data, not a fix.
  - Q6 11 / 1006: the right route and date, hedged. The model named `body` as a sift field, so the table carries
    whole message texts. Two failed formulations: a call on an unlisted step (pc 7), and a `call` on the forced
    answer turn (pc 10), each re-asked.
  - Q7 4 / 384: **wrong**: a 2020 hotel booking, a 2018 card statement, a self-sent invoice. `read_errors` on both
    sifts (`INVALID_PARAMS`, `OPERATION_FAILED`; 2 items each).
  - Total 3381 s.

## 2026-12-06 #38 — #1059–#1062, second run (tasks 528–534)

- **Build, knobs, hypothesis:** as #37, run straight after it.
- **Results:**
  - Q1 5 / 909: **wrong**: 21 rows with no price or GST, and the body says so. The code-written notes "the column
    `price` is empty" / "`gst` is empty" (#1054) appeared, their first live sighting. One failed formulation at pc 4:
    `request_timeout: true` at `elapsed_ms` 131 384, the task deadline's clamp (as #35's Q6).
  - Q2 5 / 633: 25 rows (30 kept, 5 duplicates), amounts in most, a few `$0.00`.
  - Q3 2 / 237: a table of 10, right.
  - Q4 5 / 214: right.
  - Q5 3 / 104: right.
  - Q6 3 / 55: right, in 55 s.
  - Q7 6 / 625: 33 items, most from the last four months and marked unpaid or outstanding; the user's own sent
    invoices are among them. One `sift.refused` (a `from` of 26 over a 3-item list: another list's `next_from`),
    recovered on the refusal's text.
  - Total 2777 s.
- **Learned:** **14 of 14 completed, 8 right** (Q3–Q6 in both runs; not: Q1 ×2, Q2 ×2 for the self-sent or `$0.00`
  rows, Q7 ×2). **`undecided_reasons` is on all 17 `sift.finished` rows and is `{}` on each: 574 sorter calls, 0
  undecided**, so no reason has been seen live yet. In the whole audit log before these runs, 2 of 252 sifts had
  any undecided item (3 of 8852 items looked at): sorter non-answers are rare on this backend, and the key is for
  the day a backend misbehaves. No runaway in 65 turns (3 in #36's 59). Both `sift.refused` rows were followed by
  a correct call. Still unseen: `forced_answer_failed_partial_used`. Model-side as before: Q1's price/GST cells,
  self-sent invoices counted as received or due, Q7's stale items.
- **Reproduce:** `bash ~/requery7.sh` twice; `bash ~/q1049.sh 521 534` (→ `~/q1049-1062.txt`). Log →
  `~/requery7.log.1062ab`. The reasons:

  ```sql
  SELECT payload->>'task_id', payload->>'undecided', payload->'undecided_reasons' FROM audit_log
  WHERE action = 'sift.finished' AND (payload->>'task_id')::bigint BETWEEN 521 AND 534;
  ```

## 2026-12-07 #39 — model trial: `inkling-2-mini:26b-a5b` as planner and sorter, smoke (task 535)

- **Build:** `main` at bcc5dbdf (#1066), deployed the same day. Ollama 0.40.21.
- **Knobs:** as #21, except `KASTELLAN_LLM_LOCAL_MODEL=inkling-2-mini:26b-a5b-ctx64k` in `kastellan.env.local`
  (backup `.bak-pre-inkling`). The tag is a layered Modelfile, `FROM inkling-2-mini:26b-a5b` plus `PARAMETER num_ctx
  65536` and nothing else, so the model keeps its own sampling defaults (Ollama renderer and parser `inkling2`).
  Planner and sorter both run on it; thinking on, switched by `reasoning_effort`.
- **Hypothesis:** the operator asked whether either of two new MoE models beats gemma on the seven questions.
  Correctness over speed; judged over two runs.
- **Results:** Q6 only, 7 / 364: a well-formed answer naming the newest *booking* (emailed 2026-11-03, flying in
  2027), where gemma's key names the most recent trip on record. Both readings of "most recent flight booking" are
  defensible; Q6 is scored both ways below.

## 2026-12-07 #40 — `inkling-2-mini`, first run (tasks 536–542)

- **Build, knobs:** as #39.
- **Results** (turns / seconds):
  - Q1 5 / 738: **partial**: 5 rows, all with price and GST, but multi-leg trips get the wrong final destination.
  - Q2 7 / 929: **wrong**: a sample list; the body says it is incomplete.
  - Q3 2 / 61: right.
  - Q4 8 / 496: right. One `plan.discarded` `repeated_call`; one thinking runaway (pc 6).
  - Q5 5 / 99: right.
  - Q6 7 / 675: right by gemma's key. Two thinking runaways (pc 5, pc 6).
  - Q7 5 / 929: **wrong**: stale 2020–2021 items, as gemma's.
  - Total 3927 s.

## 2026-12-07 #41 — `inkling-2-mini`, second run (tasks 543–549)

- **Build, knobs:** as #39, run straight after #40.
- **Results:**
  - Q1 8 / 223: **right**: five distinct bookings with price, GST, booking references and the correct final
    destination of each multi-leg itinerary. The first right Q1 of any model in this log.
  - Q2 10 / 933: **wrong**: a candidate list without amounts. One thinking runaway (pc 6) and one transport error
    at 229 s with `request_timeout: true` (pc 9, the task-ceiling clamp).
  - Q3 2 / 55: right.
  - Q4 5 / 189: right.
  - Q5 4 / 74: right.
  - Q6 5 / 429: right by gemma's key. One thinking runaway (pc 4).
  - Q7 4 / 916: **wrong**, but the body says it cannot answer reliably rather than presenting a list.
  - Total 2819 s.
- **Learned:** **14 of 14 completed; 9 right and 1 partial**, against gemma's 8 right in #37/#38. Better than gemma:
  Q1, and it says when an answer is incomplete instead of presenting a partial list as complete. Worse: **5 thinking
  runaways in 77 turns** (`finish_reason` `length` at 16 384 completion tokens, 255–285 s each), every one re-asked
  without thinking (#1049) and recovered, but together about 1 300 s; gemma had 0 in 65 turns (#37/#38) and 3 in 59
  (#36). The sorter also ran away: **`undecided_reasons` non-empty for the first time live: `length` on 4 sifts, 11
  items** (536: 1; 537: 1 and 3; 542: 6). Answers are longer and cite their sources.
- **Reproduce:** `~/inkling-2-mini-ctx64k.Modelfile` → `ollama create inkling-2-mini:26b-a5b-ctx64k`; set the model
  in `.local`, restart `kastellan-core`; `bash ~/bench2.sh inkling` (two `~/requery7.sh` runs →
  `~/requery7.log.inkling{a,b}`); `bash ~/q1049.sh 536 549` (→ `~/q-inkling.txt`).

## 2026-12-07 #42 — model trial: `qwen4:35b-a3b`, first run (tasks 550–556)

- **Build:** as #39.
- **Knobs:** as #39, with `KASTELLAN_LLM_LOCAL_MODEL=qwen4:35b-a3b-ctx64k` (same layering, `~/qwen4-ctx64k.Modelfile`).
  Ollama reports architecture `qwen4exp`, 56.4 B parameters, Q4_K_M, renderer and parser `qwen4`; its defaults
  include temperature 1, top_k 20.
- **Results:**
  - Q1 7 / 886: **wrong**: 6 rows covering 3 distinct bookings (one received twice, another three times), though
    each row's price and GST are right.
  - Q2 4 / 175: **failed**: HTTP 500 from Ollama (see #43).
  - Q3 0 / 3: **failed**: the same HTTP 500, on the first call.
  - Q4 9 / 111: right. Four `plan.discarded` `repeated_call`.
  - Q5 6 / 140: right.
  - Q6 7 / 153: right by #39's newest-booking reading, not gemma's key. Two decode failures, re-asked.
  - Q7 8 / 737: **failed**: three decode failures; the last (`tick.step` on a pending step that is not the current
    one) ended the task after 6 sifts.
  - Total 2205 s.

## 2026-12-07 #43 — `qwen4:35b-a3b`, second run (tasks 557–563)

- **Build, knobs:** as #42, run straight after it.
- **Results:**
  - Q1 8 / 533: **wrong**: 5 rows covering 3 distinct bookings (one three times under the same ticket number, which
    the body points out); an empty table header above the rendered table.
  - Q2 9 / 713: **wrong** by #38's rule: a table with amounts from six sifts, but self-sent and `$0.00` remittance
    rows among them. The body says honestly that only mail from 2026-07-29 on was judged (a paging cursor
    remained); one of its sifts was stopped by the HTTP 500 below. One decode failure, re-asked.
  - Q3 2 / 49: right.
  - Q4 0 / 5: **failed**: HTTP 500 on the first call.
  - Q5 4 / 86: right.
  - Q6 12 / 257: right by gemma's key. One decode failure, re-asked.
  - Q7 11 / 477: **partial**: 34 rows of 2026 payables with amounts and due dates, with self-issued invoices and a
    paid receipt explicitly excluded: the first Q7 in this log without stale or self-sent items. But one invoice
    appears up to 7 times (once per reminder email) and no row is checked against a later payment receipt. Two
    decode failures, re-asked.
  - Total 2120 s.
- **Learned:** **10 of 14 completed; 6 right** (5 by gemma's Q6 key), **1 partial, 3 wrong, 4 failed.** No thinking
  runaway in 87 turns, so the #1047 re-ask with `reasoning_effort: "none"` (qwen4's levels are `false, low, medium,
  high, xhigh, max`, without `none`) was never exercised. Two new failure kinds:
  - **Ollama's `qwen4` output parser fails the request**: HTTP 500 "XML syntax error on line 4: element
    `<function>` closed by `</parameter>`". Kastellan sends no `tools`, yet the parser still reads tool-call XML in
    the model's text, and an ill-formed one fails the whole completion. 4 times: 3 planner calls (551 pc 4, 552 pc
    0, 560 pc 0), each failing its task outright since the router does not re-ask on a 500, and 1 sorter call
    (558: "the sorter failed; stopping the sift"). Each is logged twice in the Ollama journal.
  - **9 schema decode failures in 5 tasks** (gemma: 2 in #37, 0 in #38): unknown top-level fields (`notebook`,
    `scrapbooks`, `note`), a `tick` on an unlisted, done or non-current step, a reply with neither `call`, `answer`
    nor `infeasible`, and malformed JSON. One was fatal (556).
  - `undecided_reasons`: one `unparsed` (550). Fastest per completed task (about 340 s, against inkling's 480 and
    gemma's 440 in #37/#38), but 4 of 14 tasks gave no answer at all.
- **Reproduce:** as #41 with `qwen4`; `bash ~/q1049.sh 550 563` (→ `~/q-qwen4.txt`); Ollama errors:
  `journalctl -u ollama --since "2026-12-07 22:00" | grep -a "XML syntax"`.

## 2026-12-08 #44 — control: gemma on #1066's build, first run (tasks 564–570)

- **Build:** as #39. **Knobs:** as #21 (`gemma4:26b-a4b-it-q8_0-ctx64k`, `.local` restored from `.bak-pre-inkling`,
  confirmed in the running daemon's environ). The baseline for #40–#43, since #37/#38 ran before #1064's prompt change.
- **Results:**
  - Q1 7 / 938: **wrong**: 3 bookings, no price or GST. One transport error at 121 s with `request_timeout: true`.
  - Q2 8 / 944: **wrong**: says 29 invoices, shows 3. One transport timeout and one decode failure (`table` field).
  - Q3 2 / 285: right.
  - Q4 41 / 769: **wrong**: says the PDF could not be read in full. After a first read, the model asked for
    `offset: 8000` and then repeated that same call; **37 `plan.discarded` `repeated_call` in a row**, until the
    turn cap. Not seen in this log before.
  - Q5 3 / 196: right.
  - Q6 3 / 541: right by gemma's key.
  - Q7 4 / 573: **wrong**: 15 items reaching back to 2016, as #37.
  - Total 4246 s.

## 2026-12-08 #45 — control: gemma on #1066's build, second run (tasks 571–577)

- **Build, knobs:** as #44, run straight after it.
- **Results:**
  - Q1 5 / 998: **wrong**: finds no domestic booking.
  - Q2 9 / 728: **wrong** by #38's rule: 29 rows with amounts, self-sent and `$0.00` rows among them.
  - Q3 2 / 269: right.
  - Q4 4 / 206: **wrong**: fee items and conditions right, but a "total" of $9,943, which is the PDF's
    character count, not an amount in it.
  - Q5 3 / 187: right on new data: a bill dated 01:00 AEDT 2026-12-08, after #40–#43 ran (and possibly not yet
    synced when #44's Q5 ran at 01:09).
  - Q6 4 / 910: **wrong**: finds no booking confirmation. One thinking runaway (pc 2, 407 s).
  - Q7 3 / 518: **wrong**: 43 items including booking confirmations, left for the user to sort.
  - Total 3816 s.
- **Learned:** **14 of 14 completed, 5 right** (Q3 ×2, Q5 ×2, Q6 once), against 8 in #37/#38. Two runs are noise
  for any single question, but Q4 (right four times in #35–#38) failed twice. 1 runaway in 98 turns.
- **The model trial, #40–#45, same build, same questions, two runs each:**

  | model | completed | right | partial | wrong | failed | runaways / turns | seconds |
  | --- | --- | --- | --- | --- | --- | --- | --- |
  | `inkling-2-mini:26b-a5b` | 14 | 9 | 1 | 4 | 0 | 5 / 77 | 6746 |
  | `qwen4:35b-a3b` | 10 | 6 (5) | 1 | 3 | 4 | 0 / 87 | 4325 |
  | `gemma4:26b-a4b` (default) | 14 | 5 | 0 | 9 | 0 | 1 / 98 | 8062 |

  (Q6 counted right under either reading; qwen4's figure in brackets is by gemma's key.) **inkling is the most
  correct and never failed a task; its cost is thinking runaways, about 1 300 s of its 6746.** qwen4 is fastest
  and has the best Q2/Q7 answers, but four tasks died on Ollama's `qwen4` parser or a decode failure. Q1 (one right
  answer in six runs) and Q7 (none) remain the hard questions for all three.
- **Reproduce:** as #41 with `gemma`; `bash ~/q1049.sh 564 577` (→ `~/q-gemma1066.txt`); logs
  `~/requery7.log.gemma{a,b}`.

## 2026-12-08 #46 — the cause of inkling's runaways: a recorded pass on #1066's build (tasks 578–584)

- **Build:** as #39 (`main` at bcc5dbdf, planner and sorter send `temperature: 0`).
- **Knobs:** as #40, with `KASTELLAN_LLM_LOCAL_URL=http://127.0.0.1:11435/v1` in `.local`: a recording proxy
  (`~/llmtap.py`) that forwards to Ollama on :11434 and saves every chat request and response to
  `~/llmtap/NNNNN.json`.
- **Hypothesis:** the operator asked for inkling to go live once the cause of its runaways was found and fixed. A
  runaway is `finish_reason` `length` at the planner's 16 384 tokens with nothing returned, so only the request and
  raw response can show what the model was doing.
- **Results** (turns / seconds):
  - Q1 4 / 775: partial. Q2 8 / 931: wrong (the body says it is incomplete). Q3 2 / 97: right. Q4 6 / 395: right.
  - Q5 4 / 928: **wrong**: names an Anthropic invoice, not the newer bill #45 found.
  - Q6 11 / 892: right by the newest-booking reading. Q7 5 / 926: wrong.
  - Total 4944 s. **3 planner runaways in 40 turns; 9 sorter replies cut off at `length`.**
- **What the captures show:**
  - **Planner:** the reasoning of a runaway is a repetition loop. In capture 00140, 235 lines hold only 28 distinct
    ones, and one line repeats 53 times. Sending the same request again gives the same result:

    | capture 00140 sent again | stops | completion tokens | seconds |
    | --- | --- | --- | --- |
    | `temperature: 0` (as sent), twice | 0 / 2 | 16 384 (cap) | 255–296 |
    | no `temperature`, the model's own sampling, three times | 3 / 3 | 2 874–4 002 | 104–143 |

    All three stopped replies are valid notebook replies. `temperature: 0` is greedy decoding, which vendors of
    reasoning models warn sends thinking into loops. inkling's vendor configuration sets temperature 1.0 and
    constrains nothing else.
  - **Sorter:** asked not to think (`reasoning_effort: "none"`), inkling still reasons 650–850 tokens, which Ollama
    strips from the reply. The sorter's 1024-token cap cut some of these off before any JSON. The router's
    reasoning-leak check cannot see reasoning that Ollama already stripped.
- **The fix (branch `fix/model-vendor-sampling`):**
  - The planner and sorter send no `temperature`, so sampling is the model's.
  - The sorter's cap goes from 1024 to 4096 tokens.
  - The Ollama tag carries the vendor's sampling: `temperature 1.0`, `top_p 1.0`, `top_k 0`, `min_p 0`.
  - The guard model keeps `temperature: 0`: it is a logprob classifier, not a reasoner.
- **Reproduce:** `python3 ~/llmtap.py &`; set the URL above in `.local` and restart `kastellan-core`; `bash ~/bench2.sh
  tap` (one run kept, `~/requery7.log.tap`); `python3 ~/planner_runaways.py` lists the runaway captures;
  `~/replay.py` sends a capture again (→ `~/replay140.txt`).

## 2026-12-08 #47 — vendor sampling deployed, first run (tasks 585–591)

- **Build:** `fix/model-vendor-sampling` at b2e63d07.
- **Knobs:** as #46, the proxy still recording. The tag is rebuilt from `~/inkling-2-mini-ctx64k.Modelfile` with the
  vendor's sampling (backup `.bak-pre-vendor`).
- **Results:**
  - Q1 6 / 1021: **wrong**: no answer. Two planner calls hit the task-ceiling clamp at 120 s (transport errors with
    `request_timeout: true`, pc 5), the forced answer failed, and the task ended with its findings: a list of
    bookings with duplicates.
  - Q2 7 / 939: **wrong**: the body says it is incomplete (one sift page of 200 messages, stopped on time).
  - Q3 2 / 217: right, though one row's date is a day early (14:32 UTC given as 12-02 01:32 AEDT).
  - Q4 5 / 120: right: fee items, "no grand total stated", conditions.
  - Q5 6 / 128: **wrong**: the Anthropic invoice of 2026-12-02 again. One decode failure (`tick` on a done step),
    asked again.
  - Q6 13 / 516: right by the newest-booking reading (FJGPFY). Two `plan.discarded` `repeated_call`.
  - Q7 6 / 932: **wrong**: Dynamic Hydro and Mega Watt are found, but beside 2016–2021 items and a hotel booking.
  - Total 3873 s.

## 2026-12-08 #48 — vendor sampling, second run (tasks 592–598)

- **Build, knobs:** as #47, run straight after it.
- **Results:**
  - Q1 12 / 937: **right**: the five newest domestic bookings, each with price, GST, booking reference and the
    correct final destination of its multi-leg itinerary; the international booking excluded and duplicates merged.
    The table was lost (`sb:none` is not a scrapbook ref); the body carries every value.
  - Q2 8 / 972: **wrong**: says no amount could be read before the turn budget ran out. One transport error at
    150 s with `request_timeout: true` (pc 7).
  - Q3 2 / 78: right.
  - Q4 6 / 308: right, and says outright that the extractor's "total" of 9943 is the document length (#45's error).
  - Q5 6 / 155: **wrong**: the Anthropic invoice again.
  - Q6 4 / 93: right by the newest-booking reading. One decode failure (missing `summary`), asked again.
  - Q7 10 / 839: **partial**: separates what the user owes (Mega Watt, Dynamic Hydro) from a receivable owed to
    them (Bamaga) and a fee already paid (CFT-994474). The first Q7 in this log to do so. But 2021 Breakwater
    invoices are still listed as due, and nothing is checked against a later payment.
  - Total 3382 s.
- **Learned:**
  - **0 planner runaways in 93 turns, and 0 sorter cut-offs in 8 sifts** (`undecided_reasons` empty in every one),
    across 337 recorded calls. Before the fix there were 5 in 77 turns (#40/#41) and 3 in 40 (#46), and 11 items
    were cut off. The fix removes the runaways; #1049's re-ask was never needed.
  - **Correctness is unchanged:** 7 right, 1 partial and 6 wrong of 14. #40/#41 had 9 right and 1 partial, but
    their two right Q5s came before the bill #45 found arrived. Without Q5, both pairs have 7 right of 12.
  - **Not faster:** 7255 s, against 6746 in #40/#41. Q1, Q2 and Q7 still use their whole 900 s budgets, now by
    working more turns instead of by running away. Three planner calls still hit the task-ceiling clamp.
  - **Q5 is wrong in 3 of 3 runs since the new bill arrived:** every run finds the Anthropic invoice first and stops
    there. Q4 is right in both pairs (#40/#41 and #47/#48).
- **Reproduce:** as #46 with `bash ~/bench2.sh vendor` (→ `~/requery7.log.vendor{a,b}`); `bash ~/q1049.sh 585 598`
  (→ `~/q-vendor.txt`); `python3 ~/planner_runaways.py` (captures after 00272). The proxy was then removed
  (`.local` backup `.bak-pre-unproxy`) and inkling stays live.

## 2026-12-11 #49 — `main` at #1078 deployed, first run (tasks 599–605)

- **Build:** `main` at 1ff58e8d (#1069, #1070, #1072, #1075, #1078 on top of #47/#48's build), deployed with
  `~/deploy-branch.sh`; running binary sha256 `c9c99574…`.
- **Knobs:** as #48 without the proxy: `inkling-2-mini:26b-a5b-ctx64k` with the vendor's sampling, thinking on,
  `TIMEOUT_MS=600000`. Ollama on :11434 directly.
- **Hypothesis:** none of the five PRs targets answer quality. They change what a failed or empty reply is
  called (#1072, #1075, #1078), and how a Python skill is invoked (#1069, #1070). This pair checks that nothing
  regressed and looks for the new failure shapes live.
- **Results** (turns / seconds):
  - Q1 5 / 947: **partial**: the five newest bookings by email date, but the body gives price and GST for two and
    says the other three are "NOT confirmed". The table under it has prices for all of them. Two rows of one
    multi-leg booking (EIE2C2) are shown separately.
  - Q2 9 / 941: **wrong** by #47's rule: the body says the list is incomplete (one page of 50 hits). It does
    table 27 invoices with amounts, self-sent rows among them.
  - Q3 2 / 78: right.
  - Q4 4 / 132: right: fee items, "no grand total", the $8,800 subtotal labelled as derived, conditions.
  - Q5 6 / 228: **wrong**: the Anthropic invoice of 2026-12-02 again, not Garmin's bill of 2026-12-07 (msg
    39940, the bill #45 found).
  - Q6 6 / 202: right by the newest-booking reading (FJGPFY). One decode failure (`call.step` not listed), asked
    again.
  - Q7 5 / 978: **wrong**: Dynamic Hydro and Mega Watt are found, but beside 2016–2021 items and three Optus
    bills (likely auto-paid) marked overdue. The second sift stopped on time with 50 items not looked at.
  - Total 3506 s.

## 2026-12-11 #50 — `main` at #1078, second run (tasks 606–612)

- **Build, knobs:** as #49, run straight after it.
- **Results:**
  - Q1 5 / 967: **partial**: the same five bookings, price and GST for two; 5NTAKF's destination given two ways
    (Perth in the subject, Coffs Harbour in the attachment). One `floor_request` on a `sift` refused, and one
    transport error at 146 s with `request_timeout: true` (pc 4, the task-ceiling clamp).
  - Q2 9 / 954: **wrong**: no amount read; the sift stopped on time after 57 of 200 items.
  - Q3 2 / 81: right.
  - Q4 10 / 456: right, verbose. It notes that one condition is cut off at the extract's 8000-character
    boundary. Three `plan.discarded` `repeated_call`.
  - Q5 6 / 213: **wrong**: the Anthropic invoice. It rules out two newer messages by name (40015, 39941) but not
    Garmin's 39940.
  - Q6 4 / 148: right by the newest-booking reading.
  - Q7 6 / 933: **wrong**: UCC QLD's "BTP invoices" notices and a Garmin bill, but neither Mega Watt nor Dynamic
    Hydro; the second sift stopped on time.
  - Total 3752 s.
- **Learned:**
  - **14 of 14 completed: 6 right, 2 partial, 6 wrong** (Q3, Q4, Q6 ×2 right; Q1 ×2 partial). #47/#48 had 7 right,
    1 partial, 6 wrong. The difference is Q1, which was right once in #48. Within two-run noise, no regression.
  - **0 planner runaways in 79 turns** (no failed row ends on `length`), and **0 sorter non-answers in 9 sifts**:
    `undecided_reasons` is `{}` in every `sift.finished`. So no empty, refused, tool-call or zero-width reply was
    seen, and none of #1072/#1075/#1078's new paths ran live. 5 failed formulations, all on a first call
    (`retry: false`): 4 decode failures re-asked and recovered, 1 task-ceiling timeout.
  - **Q5 is wrong in 5 of 5 runs since Garmin's bill arrived.** Q7 found that bill in task 612, so the mail is
    searchable. Q5's searches stop at the newest invoice *with an attachment* (Anthropic's), and Garmin's bill
    is newer.
  - Task 607's forced answer came back first in the classic loop's shape (`{"status":"answer",…}`), was refused as
    "not a notebook reply", and the re-ask answered.
  - Not faster: 7258 s, against 7255 in #47/#48. Q1, Q2 and Q7 use their whole 900 s budgets.
- **Reproduce:** `bash ~/bench2.sh 1078` (→ `~/requery7.log.1078{a,b}`); `bash ~/q1049.sh 599 612` plus the
  `retry` and `sift.finished` queries (→ `~/q-1078.txt`).

## 2027-01-02 #51 — what the planner thinks about in its long turns (issue 1172)

- **Build:** `main` at 7e0b64b7 (PR 1173), release build, in the benchmark's own instance beside the live agent
  (`kbench up --tap`, which keeps every request and reply of the model). Model `inkling-2-mini:26b-a5b-ctx64k` on
  Ollama, thinking on, the vendor's sampling.
- **Question:** issue 1172 counted that 3.6 % of the planner's turns take 100 s or more and use 20 % of its time,
  and asked what the model thinks about in them before anything is changed.
- **The kept campaigns, counted again** (32 mail runs of this model, 1884 planner turns, 44 159 s of planner time):
  completion tokens per turn have a median of 659, a 90th percentile of 2275, a 99th of 6720, at about 39 tokens
  a second. Turns above 2000 tokens are 10.1 % of the turns and 39.2 % of the time.
- **One recorded run** (`20270102T023734-all-s1302`, the seven mail questions of world 1302, 2773 s, 4 right):
  39 planner turns, none of 100 s or more, the longest 3147 tokens. So the long turn did not show up on demand.
- **Eight of its prompts sent again** (`~/sweep-logs/1172-replay/replay.py`), each the turn right after a sift,
  straight to Ollama, unchanged but for the reasoning setting:

  | setting | runs | median s | mean s | longest s | 90 s or more | at the 16 384-token cap |
  | --- | --- | --- | --- | --- | --- | --- |
  | as the agent sends it (no `reasoning_effort`) | 32 | 49 | 75 | 485 | 7 | 1 |
  | `reasoning_effort: "medium"` | 48 | 17 | 21 | 84 | 0 | 0 |
  | `reasoning_effort: "low"` | 32 | 12 | 33 | 301 | 2 | 2 |
  | `reasoning_effort: "none"` | 24 | 14 | 26 | 129 | 1 | 0 |

- **Learned:**
  - **The length of a turn is mostly chance.** The same prompt took from 37 s to 485 s (1222 to 16 384 tokens).
    The prompt matters less: a sift result that is unclear (reads that failed, pages not gone through) gives a
    median of about 2500 tokens, a clear one about 1000.
  - **The long turns do no arithmetic.** The model works out again what the sift's summary means (`remaining`,
    `more_pages`, `pages_stopped`, `failed_reads`, which step the next page's call belongs to) and doubts what it
    has already decided. The 485 s run holds "Hmm" 101 times and "wait" 61 times. It is not the repetition loop of
    #46: the lines differ.
  - **Every setting has a runaway of its own.** Unset: the doubting above. `low`: 2 of 32 fell into a true
    repetition loop of two or three words until the token cap (about 300 s); a third got out at 62 s. `none`:
    one run generated 7088 tokens with no reasoning shown (129 s). `medium` had none in 48 runs.
  - So a time limit for a thinking turn is needed whatever the setting, and a lower reasoning effort for routine
    turns is a second change on top of it. Each is measured alone.
  - Two faults seen on the way, filed: the `next_page` call mis-copied with `limit` and `query` inside `filters`
    (12 of 17 replays of one turn, issue 1177); a read refused for its parameters does not fall through to the
    next read, and the planner sifts the list again (3 of 4 replays, issue 1178).
- **Modelled on the 1884 kept turns:** a limit of 90 s with a re-ask of 25 s would have cut 62 turns (3.3 %) and
  saved 2158 s (4.9 %) of planner time; 60 s cuts 8.4 % of the turns, 120 s 1.9 %, 150 s 1.0 %. On the 32 replays
  as the agent sends them, 90 s cuts 7 and takes the total from 2388 s to about 1870 s.
- **Reproduce:** `kbench up --seed 1302 --anchor 2026-12-28 --beside-live --tap`, `kbench run --size all --skill
  mail`, `kbench down`; the exchanges are in `~/.local/share/kastellan-bench/tap`. `python3 replay.py OUT.jsonl
  base|medium|low|none TIMES RECORD…` with records 15, 42, 66, 104, 114, 135, 160 and 163.

## 2027-01-02 #52 — a thinking turn cut off at 90 s and asked again (issue 1172)

- **Build:** the branch of the time limit at 47999fef (release build), the benchmark's own instance beside the live
  agent. Model and settings as #51, plus `KASTELLAN_LLM_THINK_TIMEOUT_MS=90000` in the benchmark's settings file
  for this campaign only.
- **Hypothesis:** a planner call that thinks past 90 s is better cut off and asked again without thinking. #51
  modelled 3.3 % of the turns cut and 4.9 % of the planner's time saved.
- **Results** (campaign `20270102T052443-full-c2`, worlds 1301 and 1302, the 14 mail questions):
  - Mail **0.786**: 11 right, 1 partial, 1 incomplete, 1 wrong, none failed. The two campaigns before had 0.821
    and 0.643; `kbench compare` cannot tell any of them apart.
  - **12 of 118 planner calls cut** at the limit (10 %). Eleven were asked again; the ten whose time is on record
    replied within 11 s to 67 s. One was cut past the task's deadline, so the forced answer followed. No task
    failed and no call ran past 92 s.
  - 7585 s for the campaign, against 6419 s and 7288 s before. Planner time 3148 s, of it 1084 s in the cut calls.
- **Learned:**
  - **The limit works as built and saves no time at 90 s.** The thinking of a cut call is thrown away, and the
    long questions use their whole 900 s either way.
  - **A sift that kept nothing is what the model now thinks longest about:** after 5 of the 6 such sifts the next
    turn was cut, and 7 of the 12 cuts came right after a sift. It is new. In this model's 28 runs up to PR 1166
    the turn after such a sift had a median of 30 s (91 cases, 4 of 90 s or more). In the three runs since (the
    campaigns of PR 1170 and PR 1173 and #51's recorded run) it has a median of 56 s over 8 cases, two of them
    114 s and 152 s. Since PR 1170 such a sift has gone through two pages and its summary says `pages`,
    `pages_stopped: "kept_nothing"` and `more_pages`: the fields #51 found the model working out again and again.
    The next thing to try is there: the summary of a sift that kept nothing, or what the prompt says to do after one.
  - The cut rate is three times the modelled one. The two campaigns before had 5 of 96 and 3 of 74 turns of 90 s
    or more (of the turns whose row kept its token count). Whether the difference is chance or follows from the
    cuts themselves (a reply without thinking leaves a murkier notebook) is not known.
  - **The re-ask is not always short:** with `reasoning_effort: "none"` two re-asks generated 2191 and 2736 tokens
    (67 s each) with no reasoning shown, as one replay in #51 did.
  - One question (`mail.currently_due`, world 1302) was right, as in 2 of this model's 14 campaigns before. In the
    campaign before, the same question had every invoice and then lost 330 s to one turn. Here two of its turns
    were cut at 90 s and the answer was written. One case, and no proof.
  - Generation speed was the same in all three campaigns (31 tokens a second, so 90 s is about 2800 tokens).
- **Reproduce:** add the key to `~/.local/share/kastellan-bench/settings.env`; `kbench bench --seed 1301 --seed
  1302 --anchor 2026-12-28 --size full --skill mail --model inkling-2-mini:26b-a5b-ctx64k --purpose "…"
  --beside-live` with `KBENCH_LOCALMAIL_BIN` as the handover says; `python3
  ~/sweep-logs/1172-replay/campaign_turns.py <run directory>…` counts the turns and the cuts.

## 2027-01-02 #53 — routine turns at a `medium` reasoning effort (issue 1172)

- **Build:** the branch of the routine turns' effort at 1f176f0e (release build), on top of #52's. Model and
  settings as #51, plus `KASTELLAN_LLM_ROUTINE_EFFORT=medium` in the benchmark's settings file for this campaign
  only. No think limit: the effort by itself.
- **Hypothesis:** #51's replays: sent with `medium`, the turn after a sift took a median of 17 s where it had
  taken 49 s, and none of 48 ran away. So routine turns at `medium` make a task faster and no worse.
- **Results** (campaign `20270102T083113-full-c2`, worlds 1301 and 1302, the 14 mail questions):
  - Mail **0.607**: 9 right, 1 partial, 2 incomplete, 2 wrong, none failed. `kbench compare` cannot tell it from
    0.821 (PR 1173's; the interval of the difference is 0.0 to 0.536), 0.786 (#52) or 0.643 (PR 1170's).
  - **The usual turn is shorter:** 108 planner turns with a median of 11.3 s and a mean of 14.8 s (the three
    campaigns before: medians 14.7 s to 15.4 s, means 19.2 s to 23.3 s), and a median of 324 completion tokens
    where it was 612 to 707.
  - **Three calls ran to the token cap**, each 16 384 tokens and about 290 s. Two were routine turns sent with
    `medium`, after an ordinary search and an ordinary read, with 47 000 and 67 000 characters of reasoning. The
    third was the re-ask of one of them, told not to think, with no reasoning shown (issue 1180). A fourth
    re-ask timed out at the time its task had left (155 s). The 7 failed calls took 1090 s of the planner's
    2693 s.
  - 6167 s for the campaign (6419 s, 7288 s and 7585 s before). `mail.one_fact` of world 1301 took 606 s for two
    turns, 581 s of it in two calls at the cap; it takes 36 s to 50 s otherwise.
- **Learned:**
  - **`medium` shortens the usual turn and does not end the runaway.** Two routine turns among the campaign's
    115 planner calls ran to the cap, where none of #51's 48 replays did. So an effort is not to be set without
    a time limit.
  - **A call told not to think can run to the cap too** (issue 1180), and the think limit does not hold it.
  - Two questions that were right in the two campaigns before were wrong: `mail.no_answer` and `mail.paid` of
    world 1302. The first said there was no booking and then named another booking's reference, after 220 s
    where the right answers took 815 s to 930 s. One campaign: no proof that the effort did it.
- **Reproduce:** as #52, with the key above in place of the think limit's.

## 2027-01-02 #54 — `medium` routine turns and a think limit of 90 s together (issue 1172)

- **Build:** as #53 (1f176f0e, the same release build), with `KASTELLAN_LLM_ROUTINE_EFFORT=medium` and
  `KASTELLAN_LLM_THINK_TIMEOUT_MS=90000` in the benchmark's settings file for this campaign only.
- **Hypothesis:** the two settings cover each other: the effort shortens the usual turn (#53), the limit ends the
  turn that runs away (#52), and with shorter turns the limit cuts fewer of them.
- **Results** (campaign `20270102T101748-full-c2`, worlds 1301 and 1302, the 14 mail questions):
  - Mail **0.75**: 11 right, 2 incomplete, 1 wrong, none failed. `kbench compare` cannot tell it from 0.821,
    0.786 or 0.607.
  - **3 of 120 planner calls were cut** at the limit (12 of 118 in #52), 270 s thought and lost (1084 s). All
    three were asked again and replied in 8 s, 14 s and 57 s. No call ran past 90 s, none to the token cap, and
    no turn that replied took 60 s or more (the campaigns without an effort had 12 and 13 such turns).
  - **Planner time 2005 s**, where the four campaigns before had 2693 s to 3302 s. 115 turns, median 13.8 s,
    mean 14.7 s, 90th percentile 25.5 s (45 s to 65 s without an effort).
  - **4185 s for the campaign**, where the four before took 6167 s to 7585 s. One question took 800 s or more;
    the four before had 4 to 8 such questions.

  | campaign | mail | seconds | planner seconds | turns | median turn | turns of 60 s or more | failed calls (seconds) | sorter calls |
  | --- | --- | --- | --- | --- | --- | --- | --- | --- |
  | PR 1170's | 0.643 | 7288 | 3302 | 126 | 14.7 s | 13 | 3 (369) | 213 |
  | PR 1173's | 0.821 | 6419 | 2762 | 101 | 15.0 s | 12 | 3 (528) | 191 |
  | #52: limit 90 s | 0.786 | 7585 | 3148 | 104 | 15.4 s | 3 | 14 (1152) | 218 |
  | #53: `medium` | 0.607 | 6167 | 2693 | 108 | 11.3 s | 2 | 7 (1090) | 247 |
  | #54: both | 0.75 | 4185 | 2005 | 115 | 13.8 s | 0 | 5 (312) | 126 |

- **Learned:**
  - **Together the two settings cut the planner's time by about a quarter** against PR 1173's campaign (2005 s
    for 2762 s), with a score that cannot be told from it. Neither did that alone.
  - **The campaign's own time says less than it seems to.** Part of the 4185 s is that less was sifted (126
    sorter calls, 426 tool calls; the others had 191 to 247 and 906 to 1430), and kbench itself says times
    beside the live agent are not comparable. With `medium` a sift ran in 5 of the 14 questions, without it in
    7 or 8. Whether the effort makes the planner sift less, and whether that costs answers, is not known.
  - **`mail.no_answer` of world 1302 was wrong in both campaigns with `medium`** and right in the three without.
    Both times the answer says there is no such booking and names another booking's reference beside it, after
    about 215 s of searching where the right answers took 815 s to 930 s. Two of two: the first thing to look
    at before an effort is set anywhere.
  - `mail.newest_of_kind` of world 1302 was incomplete in 37 s, right in the four campaigns before.
    `mail.currently_due` of world 1302 was right (4 of this model's 17 campaigns now), and both `mail.paid`.
  - These are the tuning worlds. Nothing here counts as an improvement until the `test` questions of a seed
    never tuned on show it too.
- **Reproduce:** as #52, with both keys.
