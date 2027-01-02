# 15 — The planner: scheduler, inner loop and task notebook

The scheduler turns a queued task into an answer. It claims the task from
Postgres, asks the model for a plan, sends every step of that plan through
the CASSANDRA review chain and the `tool_host` dispatcher, shows the model
what came back, and repeats until the model answers, gives up, or a cap
stops it. One loop does this: the **notebook** loop, which keeps the
planner's working memory in Postgres and works one step per turn. (The
older **classic** loop, which re-read a growing plan history every turn,
retired in #993; `KASTELLAN_PLANNER_MODE=classic` now stops the daemon at
boot.)

> **Design sources.** `docs/superpowers/specs/2026-05-10-scheduler-design.md`
> (lanes, queue, audit rows) and
> [the task notebook design](../../superpowers/specs/2026-11-01-task-notebook-design.md)
> plus [`sift` and the scrapbook](../../superpowers/specs/2026-11-02-sift-and-scrapbook-design.md).
> The module doc comments under `core/src/scheduler/` are the live source of truth.

---

## Module layout

```
core/src/scheduler/
  mod.rs               spawn_scheduler, re-exports
  runner.rs            per-lane loop: LISTEN, claim, drain, finalize
  runner/task_exec.rs  run_one: build TaskContext, run the loop, purge caches
  runner/audit_rows.rs task.<state>, task.finalize, l1/l3 crystallisation rows
  crash_recovery.rs    startup sweep -> task.crashed rows
  agent.rs, agent/     RouterAgent (the LLM adapter: send_turn) + AgentError
  plan_parser.rs       lenient JSON reply parse (tolerates a ```json fence)
  prompts.rs           load prompts/*.md into PromptCache + agent_prompts ledger
  inner_loop.rs        TaskContext, Outcome, StepDispatcher
  inner_loop/
    execute.rs         review_and_dispatch: every plan, call and sift read
    execute/escalate.rs  the Escalate arm: covered by an approval, or raise an ask
    invoke_expand.rs   invoke_skill -> ordinary steps, before review
    llm_failure.rs     the decisions when a planning call fails (pure)
    ceiling.rs         plan cap + fast-lane wall-clock ceiling
    result_view.rs     the planner's pruned, labelled view of one tool result
    summary.rs, summary/  a recorded call's screened render (PlanRecord)
  inner_loop_audit.rs  plan.formulate / plan.outcome / verdict audit rows
  tool_dispatch.rs     production StepDispatcher over tool_host::dispatch
  asks/                operator-ask (escalation) raise, deliver, resume
    resume.rs          the suspended run's state (plans, floor), restored
  conversation/        conversational continuity for channel tasks (turn_record)
  notebook/            the notebook loop (see below)
    ask.rs             one turn's model call, checked, with its recoveries
    partial.rs         the code-written answer when the forced answer fails
    thinking.rs        which turns think
    sift/              the `sift` built-in and the scrapbook
core/src/handoff.rs    per-task cache for oversized tool results
prompts/               agent_notebook.md, sift_sorter.md
```

---

## The task queue

Tasks live in the `tasks` table. Two lanes, **fast** and **long**, each run
by their own runner task (`runner::lane_loop`):

- **Wake-up.** Each lane `LISTEN`s on `tasks_inserted`, `tasks_cancelled`
  and `tasks_resumed` (a task whose operator ask was answered), and runs a
  30-second heartbeat drain in case a NOTIFY was lost across a listener
  reconnect. It also drains once *after* subscribing, because a NOTIFY sent
  before the `LISTEN` is never delivered.
- **Claim.** `db::tasks::claim_one` uses `FOR UPDATE SKIP LOCKED` and stamps
  a lease (`lease_expires_at`; 60 s fast, 30 min long by default).
- **Crash recovery.** At daemon start, `crash_recovery::sweep_and_audit`
  marks every `running` row whose lease has elapsed as `crashed` and writes
  a `task.crashed` and a `task.finalize` audit row for each. The sweep's
  timestamp is *detection* time, not crash time.
- **Caps.** `DEFAULT_MAX_PLANS_FAST = 20`, `DEFAULT_MAX_PLANS_LONG = 25`
  (`db/src/tasks.rs`); a producer may lower or raise it with `max_plans` in
  the task payload. The fast lane also has a **15-minute wall-clock
  ceiling** (`DEFAULT_TIME_CEILING_FAST_S`), checked between plans — on the
  fast lane time is the real limit and the plan cap is a backstop against a
  planner looping on cheap plans.

Channel messages always land on the fast lane; `kastellan-cli ask` takes
`--fast` / `--long`.

---

## Review and dispatch (`inner_loop::execute`)

Every `call` the model makes becomes a one-step `Plan` and goes through
`execute::review_and_dispatch` (but a `sift`, which raises the floor itself
in `run_sift` and sends its reads through it): the floor raise, the ceiling resolution,
the `plan.formulate` audit row, `invoke_skill` expansion, then
`ChainReviewStage` (chapter 11) and each step through the `StepDispatcher`.
A plan may request at most `MAX_STEPS_PER_PLAN = 64` dispatches. Omitted
method namespaces are completed against the registry *before* review, so
review, audit and dispatch all see the name that goes on the wire. A
`Verdict::Escalate` raises an operator ask and returns the non-terminal
`Outcome::AwaitingOperator` (see
[chapter 16](./16-channels.md#operator-asks-escalation)). On resume
`asks::resume` restores the run's completed plans, advisories and blocks and
its **classification floor** (`asks.resume_state`: `classification_floor`,
`classification_floor_source`, `touched_class`, #713); a stored class that
does not decode fails the task closed, and a restored floor is never
lowered. An approval covers the replan when its digest matches
([chapter 11](./11-cassandra-pipeline.md#the-operator-ask-path-escalate)). An answer is a
terminal plan → `Outcome::Completed`; a self-declared refusal → `Refused`;
a reviewer block → `Blocked`.

### What the model sees of a result

`PlanRecord::last_result_view` renders the last call's outcomes, each
carrying the `call` that made it (tool, method, parameters) and one of three
shapes: `ok` + `output`, `ok` + `withheld`, or `err` + `code` + clamped
`detail`.

- **`result_view.rs`** keeps the result's *structure*: identifier-shaped keys,
  numbers and booleans survive; strings are trimmed to one "water level"
  found by binary search; an identifier-like string (no whitespace, ≤ 1 KiB —
  ids, URLs, paths) is shown whole or not at all. One successful step's view
  is capped at 16 KiB (`STEP_OK_SUMMARY_MAX`).
- Every view and call is screened by the injection guard before it
  re-enters a prompt; a block becomes `"[withheld: failed injection screen]"`.
  View *keys* use markers a worker cannot spell.
- **The handoff cache** (`core/src/handoff.rs`): a result over 64 KiB is
  stashed per task, content-addressed, and replaced with a placeholder plus a
  1 KiB screened head; the planner pulls slices back with the `handoff`
  built-in (`handoff.fetch`, ≤ 256 KiB per fetch). The cache is in-memory and
  purged whenever the loop returns — **including a suspend for an operator
  ask**.

---

## The notebook loop (`notebook::run::run_notebook_to_terminal`)

On a busy mail question the classic loop's plan summary filled most of a
64k-token context and every turn re-read it. The notebook replaces the
growing prompt with external working memory:

- **Turn 1** writes a step list. Every later turn sees only the goal (and
  conversation), the step list with each step's status and tick note, the
  model's own progress summary, the findings so far, any operator
  corrections, the current step with its tool's full doc, and **only the
  last result of the call made for that step**. Its size does not grow with
  the number of tool results.
- **A reply** is one JSON object: optional `tick` (note, findings with their
  source, new summary) and `steps` (a replan), plus exactly one of `call`,
  `answer` or `infeasible`. A tick and the next call share one reply, so a
  step costs one LLM call. A tick of a step that is already done is kept as a
  *late* tick: it adds to that step's note and findings, and the step stays
  done. The step list is required with the first `call`;
  a first reply that ends the task (an answer from what the prompt already
  holds, or `infeasible`) needs none, and such a task's notebook holds one
  `answer` entry. A slip whose meaning is not in doubt is read for what it
  means (one INFO line each, but for the replan below): of shape in
  `reply/parse.rs` (a call without its `call` wrapper, an `l1_insight`
  beside the `answer`, a tick without a `summary`, one `]` too many at the
  reply's top level), against the notebook in `reply/mend.rs` (a call for a
  step that is not listed lists it, when the reply finishes the current
  step or none is pending; a replan that leaves out the step it calls keeps
  it; a tick in a reply that ends the task before any step is listed is
  dropped). Every other broken
  rule is refused with a reason and re-asked once.
- **Every `call` becomes a one-step `Plan`** and goes through
  `execute::review_and_dispatch` (above) — no review is skipped. A
  refused or failed call becomes a `failed_step` entry and the next turn
  replans.
- **One cap for every turn**: `max_plans × NOTEBOOK_TURNS_PER_PLAN` (2),
  planning and replan turns included, plus the fast-lane ceiling. Once the
  cap or the ceiling is spent and something was gathered, **one
  forced-answer turn** asks the model to answer from what it has; with
  nothing gathered the task fails with `plan_iteration_cap_exceeded`.
- **Repeats are not re-dispatched** (`repeat.rs`): a call identical to one
  that already succeeded (scalars compared as text) is set aside with a
  `plan.discarded` row and the model is told why. Two calls are no repeat: a
  sift over a step that has fetched a new list since, and a call a sift's
  `next_page` has offered since it was last made.
- **Thinking** (`thinking.rs`): planning, replanning and writing the answer
  think; routine turns follow `KASTELLAN_LLM_DISABLE_THINKING`, and where
  they think the operator may name how hard
  (`KASTELLAN_LLM_ROUTINE_EFFORT`, [chapter 13](./13-llm-router.md)); the
  forced answer never thinks, nor does any re-ask but the plain retry of an
  empty answer (below). A call that thinks can be given a time limit of its
  own (`KASTELLAN_LLM_THINK_TIMEOUT_MS`, unset by default).
- **Trust.** Notes, findings, summary and replans are model-written from tool
  output, so they carry tool-output trust and are re-screened on every
  render. The answer's data ceiling is the highest class of *every* step the
  task dispatched, not only the findings the model cites.

### When a model call fails (`notebook::ask`, `inner_loop::llm_failure`)

`notebook::ask` is the thin async shell around one turn's call; every
decision it makes is a pure function in `llm_failure.rs`. **At most one
retry of any kind per turn**, and a retry's own failure is never retried:

| What came back | What happens |
|---|---|
| An **empty** answer (no text, not cut off; `content: null` counts, #939) | Asked again once, the same request, thinking as it was. |
| A thinking turn **cut off at `max_tokens` having said nothing** (a runaway, #1047) | Asked again once, the same turn, **thinking suppressed**. If that fails too, the turn is out of room (next row). |
| A thinking turn that **timed out at the think limit** (`KASTELLAN_LLM_THINK_TIMEOUT_MS`, issue 1172) while the task has time left | Asked again once, the same turn, **thinking suppressed**. If that fails too, the turn is out of room (next row), and a task that then fails says "thought past its time limit, so it was asked again without thinking". Past the task's deadline the turn is not asked again. The setting and how to choose it: [chapter 13](./13-llm-router.md). |
| **Cut off at `max_tokens`**, or a **request timeout**, after something was gathered | Jump to the forced-answer turn now. With nothing gathered the task fails in words ("used its whole reply budget…" / the timeout detail). |
| A reply that **does not parse** or breaks a rule (#945) | Shown back once with the reason, thinking suppressed. A syntax error's re-ask quotes the line it is on (`line_at_error`, #1024). |
| A **refusal** or a **`tool_calls`** in the text's place (issue 1076) | Not asked again. The task fails with `no_text_failure_detail` ("The language model refused to answer…"). |
| An answer with **no table** when the last thing the task did was a sift that kept rows, or a table naming no scrapbook ref (#960/#973) | Shown back once; if that fails, the answer is kept as it was. An answer written after further calls is not shown back: that sift was a step on the way. (A forced answer is not shown back either: code attaches the table.) Which sifts code offers or attaches: "The table code adds", below. |
| An **HTTP 5xx whose body says the backend could not read what the model wrote** (issue 1113: a malformed native tool call, which Ollama parses even when the request sent no `tools`) | Asked again once, the same turn, **thinking suppressed**; nothing is shown back, because no reply arrived. A second one fails the task in words (`unread_reply_failure_detail`), after gathering too: the forced-answer turn is not spent. The rule is a list of four phrases (`llm_failure/unread_reply.rs`, `UNREAD_MARKERS`), not a parse. A sift's sorter call follows the same rule (issue 1117, below). |
| Any other router error (any other HTTP status, a refused connection, a missing prompt) | `llm: <error>`, no retry. |

If the **forced-answer turn itself** fails and something was found, code
writes the answer (`partial::partial_answer`, #1044): `PARTIAL_HEAD` ("No
answer was written before this task stopped…"), one line per ticked finding
with its source, and the table of every sift that kept rows, whatever each
asked (`sift::answer::found_table`). It is reviewed like any answer, its
`plan.discarded` row reads `forced_answer_failed_partial_used`, and only
findings the notebook actually **took** count. With nothing found the task
fails as before.

Every failed call writes one `plan.formulate_failed` row: `retry`,
`thinking_suppressed_retry`, `thinking`, `elapsed_ms`, `request_timeout`,
and, when text came back, `raw_head` / `raw_chars` / `raw_at_error`.
⚠️ `AgentError::Decode` is at 120 bytes against clippy's 128-byte
`result_large_err`: box any new field. ⚠️ `sent_instead_of_text` reads the
key name back out of the error text; change that spelling only in
`agent::no_text_detail`.

The notebook is the `task_notebook` table (migration `0028`): one row per
event (`steps`, `tick`, `failed_step`, `correction`, `answer`, `infeasible`,
`cancelled`), a gap-free per-task `seq`, a `task_notebook` NOTIFY per insert,
and **append-only for the runtime role**. Its current state is a pure fold
(`notebook::state::fold`). An operator steers a running task with
`kastellan-cli tasks correct <id> <text>` (the correction is appended to the
instruction the reviewer sees) and stops it with `tasks cancel`. Both take
effect between turns.

`kastellan-cli session` (`core/src/bin/kastellan-cli/session.rs`) is the
long-lived link for a front end: JSON-RPC 2.0 over stdin/stdout, run locally or
over ssh (no listener; trust is ssh plus the operator's OS user, as for `ask`).
It serves `task.submit`, `task.follow`, `task.correct`, `task.cancel`,
`task.status` (the fold, rendered by `notebook::view::fold_view`), `inbox.list`
and `inbox.answer`, each through the same helper as the one-shot command. A
follow answers at once and streams `notebook.entry`, `task.awaiting_operator`
and `task.finished` notifications in the background; it reads the task's state
**before** its entries (so a state the planner sets means every entry is visible; for a
cancel, which lands first, the follow waits up to 120 s for the planner's
`cancelled` entry), and
its 3 s poll tick, not the NOTIFYs, is what makes it correct: `PgListener` drops
notifications on reconnect, and nothing notifies a task parking. All of a
session's follows (up to 64) share one `LISTEN` connection, `follow::Listener`,
which broadcasts the task id of each NOTIFY (#987). A dropped session cancels
nothing; a new one resumes with `after_seq`.

### `sift` and the scrapbook

`sift` (tool `sift`, method `sift.run`; the name is reserved in
`registry_build`) is a **core built-in**. One
call applies one criterion to every item of a candidate list, and to the
next pages of the same search as long as they keep something (an empty first page does
not end it, an empty second one does): each page's reads are
**one reviewed plan** (read-only methods only, capped), each item goes to a
small "sorter" LLM call (`prompts/sift_sorter.md`, through `llm-router`), up to
`KASTELLAN_SIFT_BATCH` items in one call, and
the kept items with their extracted fields land in `task_scrapbook`
(migration `0029`, append-only like the notebook). The planner sees the
counts and the kept rows, each value screened: the first 20 of them
(`sift/summary.rs` `ROWS_SHOWN`, which is what its view shows of any list),
so that it can add them up or take some out; `rows_not_shown` counts the
rest. When the search goes on past the last page looked at it also sees
`more_pages`, why the sift did not go on (`pages_stopped`), and `next_page`: the
call for the next page, or the step whose list that page already is
(`sift/next_page.rs`). An answer can name a scrapbook (`sb:<task_id>:<sift>`)
and **code** renders it as a table. A follow-up may read an earlier turn's
scrapbook only if that turn is in its conversation window (`sift::may_read`).

What binds when you change it:

- **The sift number is the turn** (`plan_count`), and a sift runs only under
  a turn the check has recorded (`sift/run/check.rs`: if the `plan_count`
  write fails, the sift is refused). A resumed run seeds its turn past the
  scrapbook's highest sift, so a number is not reused.
- **A long list takes a chain.** One sift looks at most
  `KASTELLAN_SIFT_MAX_READS` items of a page; the next goes on `from` the last one's
  `next_from` and `continues` it, and an answer's table naming the last ref
  shows the whole chain (an earlier turn's too, from its turn record,
  `chain::expand` / `chain::recorded`). `over: {"step": n}` continues an
  earlier sift only while step n's list is the one it went over; a re-run of
  that step ends the chain. `SiftParams::list_key` identifies a list, so two
  sifts over one list are counted once; each page one step fetched is a list
  of its own (`step 2 list 3`, numbered by `chain::span_of`).
- **A sift goes through the pages of its search by itself** (`sift/run/pages.rs`;
  [design](../../superpowers/specs/2026-12-31-sift-follows-the-pages-design.md)).
  It begins the next page while the last one kept something (or was the search's
  first: the best hits for "invoice" are often newsletters, issue
  [#1164](https://github.com/hherb/kastellan/issues/1164)), it has taken fewer
  than `KASTELLAN_SIFT_MAX_PAGES`, and another page as long as the longest so far
  fits in **half of the time that was left when it started** (`why_not_on`). The
  search for a page is a reviewed plan of its own, and code makes it only for
  the methods in `PAGED_METHODS`: `next_cursor` is the tool's word, so a tool
  that acts on something must never be on that list. Those plans begin with
  `SIFT_READS_DECISION`, which is what keeps them out of the repeat guard, the
  turn record and `list_index`; their `plan.formulate` rows name `code` as the
  author, because the planner's cost stands on one row a turn. `from` counts
  through the pages, which later sifts of the run find again
  (`fetched_by_a_sift`), so a new criterion begins at the first page and fetches
  none twice. A failed or blocked page keeps the rows before it.
- **The table code adds is of one question** (`sift/answer/left_out.rs`).
  When an answer names no table, code offers one (the show-back) or
  attaches one (a forced answer). Both name the sifts of the question asked
  last that kept rows: the newest such sift and every other with the same
  `keep_if`, compared by its words in lower case. A sift with another
  criterion is another question and stays out, because a run's sifts do not
  all ask the same thing (a list of invoices received stood under an answer
  about the ones paid). The show-back also needs that sift to be the last
  thing the task did: after any later call that succeeded, the answer is
  taken as it is. Neither rule binds a table the model names itself. The
  code-written answer (#1044) is the exception and shows every sift's rows.
- **The summary says why, in counts**: `kept` / `withheld` counted by
  **item**, `undecided` with `undecided_reasons` (`no_choice`, `length`,
  `unparsed`, `empty`, `content_filter`, or `refusal` / `tool_calls`),
  `failed_reads` with
  `read_errors` by code, `unread_why` when nothing could be read, `over_older`
  when a newer call on the listed step failed, and `stopped`
  (`summary::Stop`: `time`, `cancelled`, `sorter_failed`, `reads_failed`,
  `blocked`, `reads_not_run`, `error`). `sift.started` / `sift.finished` audit rows carry
  the same, except that `next_page` there only says whether the list has a next
  page (also while items of this one are left), and `next_page_step` names the
  step that holds it; never the cursor. `page_items`, `page_kept` and `page_ms`
  there are lists with one number a page, `next_page_error` says why a page could
  not be fetched.
- **A table says when its search goes on**: "the search has further pages that
  were not gone through" (`answer/coverage.rs` `pages_left`, `chain::pages_left`),
  and a turn's record keeps `more_pages` for a follow-up.
- **Several items share a sorter call** (`sift/batch.rs`, `sift/run/sort_items.rs`):
  a group is `KASTELLAN_SIFT_BATCH` items, or fewer when they are long
  (`GROUP_BYTES`). Each decision carries its item's number. An item with no
  clear decision of its own (left out, garbled, decided twice) is **asked about
  alone**, never taken for a "no"; a number that no item has discards the whole
  reply; a group call that fails is followed by one call per item. What is
  counted is always the list's first items, or `next_from` would skip one.
  `sift.finished` says `group_calls`, `asked_alone` and `group_error`.
- **A failed sorter call about one item stops the sift** (`sorter_failed`; its item is not
  counted, so `next_from` is where it is): a sorter that cannot be reached
  will not be reached for the next item either. One exception (issue 1117):
  an HTTP 5xx whose body says the backend could not read what the model
  wrote is one bad sample, so that item's call is made again once
  (`sift/run/sort_call.rs`, by the rule of `llm_failure/unread_reply.rs`),
  never past the deadline. `sift.finished` counts every call in
  `sorter_calls` and the ones made again in `sorter_retries`, keeps what the
  backend said of the newest of those in `sorter_retry_error`, and keeps the
  error that stopped the sift in `sorter_error`.
- **A refused sift is not a reviewer block**: it records `SIFT_REFUSED`
  (`sift.refused` row), a rejected skill invoke `INVOKE_REJECTED`, a reviewer
  block `BLOCKED` — the planner sees the reason, never the code.
- **Tables are code** (`sift/table/`): one source is one row, rows group the
  way `distinct` counts them (in stored order), a date column sorts by date
  whatever shape names the day (`table::dates`), `1.200,00` and `12,50` read
  as European amounts (`1,200` / `1.200` keep the English reading), and a
  `columns` name no kept row fills is said, not dropped.
- **A follow-up sift reads its rows' source**: a placeholder resolves against
  the item, then a scrapbook row's `source`, then its `fields`
  (`template::item_at`).

---

## Knobs

| Variable | Default | Effect |
|----------|---------|--------|
| `KASTELLAN_PLANNER_MODE` | `notebook` | Only `notebook` (or unset). `classic` — the retired loop (#993) — or any other value stops the daemon at boot. |
| `KASTELLAN_SIFT_MAX_READS` | `64` | Most reads (and items) one sift takes of a page. Must be > 0. |
| `KASTELLAN_SIFT_BATCH` | `8` | Most items one sorter call decides, 1 to 16. `1` is a call per item: slower, and no item shares a prompt with another. |
| `KASTELLAN_SIFT_MAX_PAGES` | `5` | Most pages of its search one sift goes through, 1 to 20. `1` is the page it was given. |
| `KASTELLAN_SIFT_READ_METHODS` | `mail.get_message,mail.get_attachment_text,handoff.fetch` | Methods a sift may read with. An unadvertised method, a sift or a skill stops the daemon at boot. Unset, the default keeps only the advertised ones. The planner sees the list in the `sift` entry of its `<tools>`. |
| `KASTELLAN_PROMPTS_DIR` | `prompts` (relative to CWD) | Where prompt files are loaded from; the installer sets it to `~/.local/share/kastellan/prompts`. |
| `KASTELLAN_TIMEZONE` | host zone | IANA zone for the trusted `now` field in the prompt. |

Model-side knobs
(`KASTELLAN_LLM_*`) are in [chapter 13](./13-llm-router.md).

---

## Prompts

`prompts/agent_notebook.md` and `prompts/sift_sorter.md` are loaded once at boot by
`prompts::load_prompts_from_dir`: each `.md` file is hashed and upserted into
`agent_prompts` (append-only, so every version ever used stays on record),
and every `plan.formulate` audit row carries the `prompt_sha256` it ran with.
The loop reads the in-memory cache, never the disk.

`kastellan-cli install` copies the repo's `prompts/` into
`~/.local/share/kastellan/prompts/`, **overwriting** what is there. To try a
prompt-only change on a deployed host, copy the file there and restart
`kastellan-core` — no rebuild — then check `agent_prompts` for the new
sha256. The next install puts the repo's version back, so commit what works.

The user message is ordered **stable-first** for the backend's prompt cache:
the system prompt, then what is fixed for the task, then the notebook,
then what changes every turn, and `now` last. Keep that order when
you add a field.

---

## Invariants and traps

- ⚠️ **The model mirrors whatever shape it is shown.** Render a key and the
  model will echo it back; show a full example answer with a table and it
  copies the example. `NotebookReply` uses `deny_unknown_fields`, so any key
  you add to the render must also be accepted (and ignored) in the reply —
  see the `echoed_*` fields in `notebook/state.rs`.
- **Every call, answer and sift read goes through `execute::review_and_dispatch`.**
  Never give the notebook (or a sift) its own dispatch path.
- **The plan cap bounds injection,** not just cost: an injected planner can
  loop on cheap plans. Don't remove it because the time ceiling binds first.
- **`Outcome::final_state` returns `Option`.** `AwaitingOperator` is not
  terminal; finalizing it would write a false `task.finalize` row.
- **Migrations `0028` and `0029` are applied on a live host — never edit
  them.** A new notebook `kind` is a new migration; the fold refuses kinds it
  does not know.
- Prompt-pinning tests fail if a prompt stops documenting what the code
  emits or accepts: `the_planner_prompt_documents_every_outcome_shape` and
  `the_notebook_prompt_documents_every_reply_key`. Change prompt and code
  together.

---

## Testing

```sh
cargo test -p kastellan-core scheduler::                     # unit tests (most need no Postgres)
cargo test -p kastellan-core --test scheduler_lanes_e2e
cargo test -p kastellan-core --test scheduler_crash_recovery_e2e
cargo test -p kastellan-db --test notebook_e2e --test scrapbook_e2e
bash scripts/run-e2e-gate.sh pg                              # PG tier as evidence
bash scripts/run-e2e-gate.sh pg-lib                          # the notebook + sift loop tests as evidence
```

The notebook loop's own tests (`notebook/run/tests.rs` and its siblings
`run/*_tests.rs`, `notebook/sift/tests.rs` and `sift/tests/*.rs`) use
`notebook/test_harness.rs` — a scripted model, a recording reviewer and
scripted tools — against a real Postgres cluster, and **skip-as-pass without
one**; read `--nocapture` output or use the `pg-lib` gate profile (they are
unit tests, so the `pg` profile does not run them). ⚠️ A deadline test
uses the harness's `Script::late_turn` / `late_sort` hooks (`reply_late`),
which answer after the deadline whatever the host's load — never a fixed
`turn_delay` / `sort_delay`, which raced a busy host. The files are near the
500-line cap: put a new leg in its own `*_tests.rs` / `*_findings.rs` file.

A green suite says the loop's logic holds, not that the planner answers
well. **Planner behaviour is measured live**: the operator's fixed set of
questions, asked one at a time with
`kastellan-cli ask --classification-floor Public "<q>"`, logged in
[`docs/devel/notes/notebook-experiments.md`](../notes/notebook-experiments.md)
(append-only; date, build, knobs, per-question turns/seconds/outcome).
**Judge a change over at least two runs** — single runs vary too much.

---

## Where to start when changing it

- **Prompt wording** → `prompts/*.md`, then the pinning tests above, then a
  measured run.
- **What a result looks like to the planner** → `inner_loop/result_view.rs`
  and `inner_loop/summary/`, `notebook/render.rs`.
- **Reply shape** → `notebook/reply.rs` + `notebook/state.rs`; mind the
  mirroring trap.
- **Retry/recovery after a failed model call** → `notebook/ask.rs` (the
  shell) and `inner_loop/llm_failure.rs` (its decisions).
- **Caps and ceilings** → `inner_loop/ceiling.rs`, `db/src/tasks.rs`
  defaults, `notebook/run.rs::turn_cap`.
- **A new built-in like `sift` or `handoff`** → reserve its name in
  `registry_build`, route it through `review_and_dispatch`, and never let it
  reach the model or the network from a worker.
