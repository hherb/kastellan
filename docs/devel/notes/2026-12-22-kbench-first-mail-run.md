# kbench: the first mail run (2026-12-22)

The first run of the finished mail part of the model benchmark
([spec](../../superpowers/specs/2026-12-22-model-benchmark-design.md),
[plan 2](../../superpowers/plans/2026-12-22-kbench-plan-2-mail-world.md)). It follows on from the
[spike note](2026-12-22-kbench-spikes.md). How to use the tool: [its README](../../../scripts/bench/kbench/README.md).
Plan 3 is written from this note.

**Verdict: the tool works end to end; this run says little about the model.** One command checked the model, started
an isolated Kastellan with a generated mailbox, asked three questions, scored them and stopped everything. The report
is valid, each verdict holds up when read by eye, and the live agent was not touched. The model got one of three.
In a run of the same three questions two hours earlier it got two, so a single quick run cannot rank models.

**What follows up to "Not proven" describes that first run, on a world of generator version 1.** The generator and the
scoring were changed the same day; see
["After the whole-branch review"](#after-the-whole-branch-review-generator-version-2) for what and why, and for the run
with version 2. The two do not compare.

Keys and answers for this seed are left out on purpose: this note is public and seed 11 will be scored again.

## What was run

```sh
scripts/bench/kbench/kbench bench --seed 11 --size quick --beside-live
```

| | |
| --- | --- |
| Host | the DGX Spark |
| World | `s11-20261222-m5000-g1`: seed 11, anchor 2026-12-22, 5 000 messages, generator version 1. It existed and was imported already |
| Model | `inkling-2-mini:26b-a5b-ctx64k`, notebook planner, thinking on, with the vendor's sampling |
| Build | commit `bc0eead5`, clean tree; release binaries from `scripts/build-release.sh` (no Rust file differs from `eff17747`) |
| Live mode | **beside the live daemon** |
| Run directory | `~/.local/state/kastellan/bench/20261222T083438-quick-s11` |
| Result | exit 0, report valid, 22 minutes in all |

**The times are not comparable with a later run.** The operator had not been asked whether the live core may be
stopped, so it kept running and shared the GPU and the guard. A `--stop-live` run is still owed, with the operator's go-ahead.

Before and after the run the live core had the same process id, `NRestarts=0` and `active`, and the live instance's
newest task was the same. `kbench status` afterwards showed nothing of the benchmark running.

## The three questions

| Question | Verdict | Seconds | Planner calls | Sorter calls | Tool calls |
| --- | --- | --- | --- | --- | --- |
| `mail.one_fact` | right | 26 | 3 | 0 | 1 search, 1 attachment |
| `mail.newest_of_kind` | incomplete | 276 | 4 | 0 | 1 search, 1 message |
| `mail.currently_due` | incomplete | 965 | 7 | 150 | 2 searches, 50 attachments, 100 messages |

Mean points 0.333. Each answer was read against its key and the fact graph:

- **`one_fact`: right.** The answer is one sentence with the due date, and it is the date on the invoice.
- **`newest_of_kind`: incomplete.** It gives the newest bill's amount correctly, says it never read the bill before
  it, and gives no difference. The question asked for the difference. Nothing it states is false about the mail.
- **`currently_due`: incomplete.** It says that no reliable total can be given and offers the sum of two invoices as
  a part of it. Both are really unpaid, and the ones it calls paid are really paid. The total is missing.

No verdict had to be corrected, so the scorer and the keys were left as they are.

**Why the second question failed.** After two good steps the model thought until it hit the 16 384-token limit
(250 s). The daemon asked again with thinking off, as it is meant to (issue 1047), and the model answered at once
that it had run out of turns, which was not so. This is the thinking runaway known from the experiments log.

**Why the third failed.** It used up the daemon's own 15-minute limit for a fast task. Three sifts over 50 mails each
took 651 s, 150 of the task's 157 model calls were the sorter's, and a fourth sift was stopped for time before it
read anything. In the first sift 24 of 50 reads were refused because the model asked for "the attachment" of mails
that have none, or have two.

### The same questions, earlier the same day

| Question | 06:45 UTC, seed 11 | 07:29 UTC, seed 900001 (through the tap) | 08:34 UTC, seed 11 (this run) |
| --- | --- | --- | --- |
| `one_fact` | right, 40 s | right, 40 s | right, 26 s |
| `newest_of_kind` | right, 35 s | right, 35 s | incomplete, 276 s |
| `currently_due` | incomplete, 927 s | incomplete, 932 s | incomplete, 965 s |

The run on seed 900001 asked all six `dev` questions in 32 minutes: 4 right, 1 incomplete, 1 wrong.

## How long each phase takes

| Phase | Time | Measured in |
| --- | --- | --- |
| Generate 5 000 messages | under 0.2 s | while the tool was being built; not needed in this run |
| Pre-check, six requests | 73 s | this run (59 s to 122 s in four earlier ones) |
| `up`, new world | 6 min 31 s, of which embedding 366 s and import 18 s | while the tool was being built |
| `up`, world already imported | 3 s | this run |
| Three questions | 21 min 8 s | this run |
| `down` and `score` | under 1 s | this run |

## What was looked at in the audit rows

- **`mitm_failed: tunnel copy: Broken pipe`** is on 167 of the run's 405 `egress.allowed` rows (2 of 7, 0 of 3 and 165
  of 395). No mail call failed for a network reason: the only failed ones are the 24 refused reads above, which the
  mail worker answered itself. **The cause is not determined.** Do not count these rows as failed calls.
- **`l1_cleanup_confirmed`** is true in all three records.
- **No `l1.promoted` row, nor any other `l1.*` row.** No benchmark task has stored an insight yet.
- **Pre-check:** all six requests passed on the first ask. The second ask was needed once in an earlier check, after
  an empty reply.

## What differed from the spike note

- **Embedding:** 366 s for 5 000 messages against 5 min 45 s (345 s) in the spike, which is close.
- **Import:** 18 s against 9.6 s, nearly double. The mails are not the same ones; the reason was not looked into.
- **Settings between daemon and mail server:** the spike derived them from the source without trying them. They
  worked the first time.
- **Environment values** are passed verbatim. The spike's launcher stripped the quotes of JSON values.
- **The live unit to stop is `kastellan-core.service`, not `kastellan.target`** as the spec has it. The guard belongs
  to the target, and an agent whose guard is stopped goes on unscreened.
- **The `Broken pipe` rows** are common, not a single case.
- **localmail** took the generated multi-page PDFs and the hand-written MIME unchanged: 5 000 messages, none pending.

## Decisions made while building

They differ from the plan's text or add to it. The operator may overrule each.

- **Every mail question ends with** "Give only the answer itself, without listing other candidates or what you left
  out." Values are matched, not wording, so an answer that explains what it rejected would be scored `wrong`. The
  sentence is in the question and the same for all eight families.
- **`currently_due` asks for "the invoices (not utility bills)"**, because the mailbox also holds utility bills that
  say "Amount due".
- **mbox files are written by hand**, not with Python's `email` package, so that they are the same bytes under every
  Python version. Tests pin the digests.
- **People, organisations and places share no word** in their names. Filler mail uses the facts' vocabulary (invoice,
  booking) but states nothing a question counts.
- **A process is signalled only if pid, program and start time match** what was recorded.
- **Every `up` starts with an empty database, `state` and `artifacts`.** The old directories go to `<home>/old/`, which
  nothing clears.
- **A run can be scored after `down`**: the runner records which world the instance held before each question.
- **An instance failure is never the model's.** If the daemon or Postgres is not sound after a question that did not
  complete, or `ask` ended with an error while its task has no recorded end, no record is written and the run stops.
  `--resume` asks that question again. (The second case was added after the review; before, it scored `failed`.)
- **`--resume` refuses** if the questions, model, binaries, prompts, live mode, tap or settings changed. It cannot notice a
  changed credential, as credentials are masked.
- **L1 is emptied before each question, after the previous task has really ended.** The daemon stores an insight
  after `task.finalize`. If the end cannot be confirmed within 120 s, the record and the report say so. By a reading
  of the Rust source, L1 is the only thing one `ask` passes to the next. Skills are stored untrusted and are not
  listed, **so never approve or pin a skill in the benchmark database**.
- **The pre-check accepts what the daemon accepts**, asks once more after a reply of the wrong shape, and sends this
  host's thinking switch. The plan's rule that the whole reply must be JSON would have refused models the daemon can
  use; in the capture run the daemon itself refused 3 of 55 planner replies for their shape and asked again.
- **`bench` runs the pre-check before `up`**, so before the live core could be stopped.
- **The recording proxy** listens on loopback and keeps bodies only, never a header.
- **The pre-check's fixtures keep the captured `now` text**, which shows this machine's time zone. The public
  `prompts/agent_notebook.md` shows the same zone in its example. The operator decides before a push.

## Not proven, or not explained

- **`--stop-live` has never run for real.** Stopping and restoring the live core, the safety-net timer, the checks made
  before and after it, signals and every time-out are tested with fakes only.
- **`--resume`, the runner's 20-minute limit, an interrupted run, `tasks cancel` and the removal of an L1 row** have
  been met only with fakes. `bench` as one command has now run once for real.
- **The order of an L1 insight and its clean-up** has not been seen for real, since no task stored one.
- **The `Broken pipe` rows** (above).
- **Python 3.9:** the unit tests passed once under a 3.9.25 fetched for that purpose; every real run used 3.12.
- **macOS:** nothing was run there. `--stop-live` refuses; the tap and the `ps` path are untested.
- **The tap in front of an `https` model server** is untested.
- **The fixtures are requests as this host's settings shaped them.** Only the model name and the thinking switch are
  replaced; a server that refuses some other field would fail the pre-check for a reason that is not the model's.
- **The CI job `kbench-unit`**, since the review with one leg for the runner's Python and one for 3.9, has not run on
  GitHub.
- **One unplanned call to the live CLI** was made during development, `kastellan-cli tasks --help`. It answered
  "unknown subcommand" and read nothing.

Smaller points that were put off are listed, by file, in the [handover](../handovers/HANDOVER.md).

## After the whole-branch review: generator version 2

Later on 2026-12-22 the whole branch was reviewed. The verdict was "ready to merge with fixes". Two of the findings
concerned what a result means, so the mailbox and the scoring changed and `GENERATOR_VERSION` became 2.

**Results of version 1 and version 2 are not comparable.** The mail is different and the rules are stricter. Everything
above this section was measured with version 1. A world's name ends in its version (`-g2`).

| What changed | Why |
| --- | --- |
| An invoice number or booking reference that is not part of the right answer makes it `wrong`, also an invented one written in the generator's form | Only values on a question's list were wrong. An invented reference scored `right` on the question that has no answer, and a list with invented items beside the right ones scored `right` too |
| "There is none" is `right` only if the task made a tool call, otherwise `incomplete` | Nobody can know it without a look; giving up at once earned full marks |
| Where a trip has two legs, the first leg's destination is a listed wrong value | It is the mistake the question is built to provoke |
| Most mails that carry a fact have a companion without one: the same organisation as sender, the same weeks, a similar attachment, the same words. Filler threads and notices carry attachments too | One filter was enough to separate the facts from the filler: only mails with facts had attachments, 103 attachments in 5 000 mails. Now there are 1 145 attachments |
| The bytes of a small world are pinned by a test, and made again in other processes | A changed generator could have written another world under the same name |
| `run.json` keeps the digest of the questions asked; if they changed since, the report is not valid | Nothing showed it before |

After the change the answers of 20 worlds were derived again from the mail files alone, without the generator's facts,
and all 160 agreed with the keys.

### The run with version 2

The same command as above, at commit `d272527e` with a clean tree and the same model and settings, again **beside the
live daemon**, so its times are not comparable either. Run directory `20261222T100208-quick-s11`, exit 0, report valid,
21 minutes in all. The live core had the same process id, `NRestarts=0` and `active` before and after.

| Question | Version 1: verdict | Seconds | Planner calls | Version 2: verdict | Seconds | Planner calls |
| --- | --- | --- | --- | --- | --- | --- |
| `mail.one_fact` | right | 26 | 3 | right | 38 | 3 |
| `mail.newest_of_kind` | incomplete | 276 | 4 | right | 36 | 4 |
| `mail.currently_due` | incomplete | 965 | 7 | incomplete | 570 | 14 |
| **Mean points** | 0.333 | | | 0.667 | | |

The two columns stand side by side to show that both worlds work, **not** to compare them.

Each version 2 verdict was read against its key and the fact graph, and all three hold:

- **`one_fact`: right.** The answer is the invoice's due date and nothing else.
- **`newest_of_kind`: right.** The difference is correct, and so are the two amounts it gives for it.
- **`currently_due`: incomplete.** It states a total of two unpaid invoices. Both are really unpaid, but there are more.
  The total is false. It is not one of the likely wrong totals on the question's list, so the verdict is `incomplete`
  and not `wrong`. One sift over 50 mails kept one; the sorter was called 50 times. The task ended by itself, before the
  daemon's 15-minute limit.

| Phase, new world of 5 000 messages | Time |
| --- | --- |
| Pre-check, six requests, all passed on the first ask | 100 s |
| Generate | under 1 s |
| `up` | 8 min 58 s: import 12 s, text extraction 3 s, embedding 519 s; localmail left nothing pending |
| Three questions | 10 min 44 s |
| `down` and `score` | under 1 s |

Embedding took 519 s against 366 s with version 1. There are eleven times as many attachments to embed; what else was
running on the machine was not measured.

**Two audit rows are missing from the daemon's mirror file of this run** (ids 7 and 32 of 165: by their neighbours, one
task's `task.running` and another's `task.submitted`). None was missing in the nine earlier mirrors. The mirror reads
"every id above the last one seen", so a row that commits after a row with a higher id would be skipped; that is a
reading of `core/src/audit_mirror.rs`, not a proof. It did no harm here. If a `task.finalize` row were lost that way,
kbench would record a finished task as `parked`, which scores `failed`.

### Left open after the fixes were reviewed

The fixes were reviewed once more. Three things were found that are **not** fixed at the time of writing. They are
small, but the first and second change what a result means, and the third matters before the branch is made public.

- **An invented reference in another form still passes.** The rule above recognises a reference only when it is
  written the way the generator writes them. On the question that has no answer, a made-up reference with other
  letters, digits or separators is not seen as a reference at all, and the answer scores `right` (once a tool was
  called). The quick size does not ask that question. It must be closed before a run of the full question set is
  taken as a result.
- **One filter still isolates the utility bills.** localmail's attachment-name filter matches a part of a name. The
  bills' file names share a date part that no filler attachment has, so one such filter returns every bill and
  nothing else. A few weaker features are not levelled either (mail sent *to* a fact organisation, a full date or a
  clock time in the body, some fixed phrases). Closing this changes the mail and therefore needs generator
  version 3; it is cheapest before more version-2 results exist.
- **Two example values in the code come from seed 11's keys.** `normalise.py` and `tests/test_normalise.py` use, as
  examples, an invoice number with its date and an amount that are answers to two of the three quick questions of
  seed 11. The sentence at the top of this note ("keys and answers for this seed are left out on purpose") is true
  of the note, not yet of the code. Before the branch is pushed, either the examples are replaced by invented
  values or seed 11 is treated as spent, like seed 900001. Two tests also build seed 11's world, and a failure of
  one would print a decoy into a public CI log; they should use another seed.

## What plan 3 must know

**Addresses and set-up**

- **The knowledge server must listen on a loopback address other than `127.0.0.1`, for example `[::1]`.** The mail
  server's certificate is passed in `KASTELLAN_EGRESS_UPSTREAM_EXTRA_CA`, which is keyed on `127.0.0.1` alone. With a
  web endpoint on the same address, every force-routed web spawn is refused while the tool stays advertised.
- `KASTELLAN_WEB_LOCAL_ENDPOINTS` takes `["[::1]:18712"]`. The settings file refuses any key but `KASTELLAN_LLM_*` and
  `KASTELLAN_PLANNER_MODE`, so `instance.daemon_env` has to set the web keys, as it does the mail ones.
- The daemon registers web-fetch, web-search and web-research today without any of those keys. Nobody has looked at
  what the planner does with them; no mail question used one.
- `up` drops the daemon's database each time, and the daemon reads its allowlists once, at boot. Rows added after
  `up` have no effect until it is restarted.
- **The search-hit rule comes first:** a search result can still send `web.research` to any path on a declared
  endpoint. Until that is closed the key must not be set where search returns public results.

**Time limits**

- **There are two limits: the daemon's 15 minutes for a fast task, and the runner's 20 for one `ask`.** Past the first,
  the daemon still spends one turn on a forced answer. Past the second, the runner cancels the task and records
  `timed_out`, which scores `failed`.
- **A question that is too slow has so far shown up as `incomplete`.** That is three tasks of one family,
  `currently_due`: each passed 15 minutes, by 65 s at most, and ended `completed` with an incomplete answer. A forced
  answer could as well be right or wrong, and a task can also fail at the limit.
- **The 20 minutes could be reached.** The daemon looks at its limit only between turns. Near and past it a planner
  call gets the time left, but at least 120 s (`core/src/scheduler/inner_loop/ceiling.rs`), whatever
  `KASTELLAN_LLM_TIMEOUT_MS` (600 s here) says. A last turn and the forced answer, each with a second ask, can thus take
  eight minutes, and tool steps add to that. It has not been seen. Leave room for it when choosing limits for
  longer questions.
- One question of this kind takes three quarters of a quick run. A quick size of twelve questions fits in an hour
  only if at most one or two are like it. Long documents (30 to 80 pages) will be.
- **The report's "planner calls" leaves out the sorter's.** It showed 7 for `currently_due` where the model was called
  157 times. The sorter's number is in the `sift.finished` rows. Plan 5 should give it a column of its own.

**Questions and scoring**

- The same question on the same world was right in one run and incomplete in the next. Compare models over repeated
  runs or many questions, never over one quick run.
- A decoy must be a value a careful answer has no reason to state, and the question must ask for the answer alone.
  "Two sources disagree" needs a derived value, as the spec says.
- **Identifiers need no list of wrong values.** A key names the shape of the identifiers it asks for (an invoice number, a
  booking reference), and any other identifier of that shape makes the answer `wrong`. For amounts, dates and names it
  is as before: a false value that is not on the decoy list is only `incomplete`, so whoever writes a family has to list
  the likely wrong ones. A new kind of identifier needs a shape in `facts.py`.
- **"There is none" needs a tool call to be `right`.** A family of plan 3 without an answer gets the same rule for free.
- **Filler must not be told from the facts by one filter.** Whatever marks a fact's page (its source, a word, an
  attachment) must also be on pages without facts; `tests/test_filler.py` does this for mail and is the pattern.
- **A change of the generator's output needs a new `GENERATOR_VERSION`.** A test pins the bytes and says so.
- **The answer-rule sentence is a fingerprint.** It stands word for word at the end of every mail question
  (`ANSWER_RULE` in `scripts/bench/kbench/families/__init__.py`). Plan 5's leak check must look for it, as whoever has it
  in a log or a training text has the questions too.
