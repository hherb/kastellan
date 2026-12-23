# kbench: the first knowledge and plans run (2026-12-23)

The first runs of the knowledge and plans parts of the model benchmark
([spec](../../superpowers/specs/2026-12-22-model-benchmark-design.md),
[plan 4](../../superpowers/plans/2026-12-23-kbench-plan-4-knowledge-and-plans.md)). It follows on from the
[first mail run](2026-12-22-kbench-first-mail-run.md) and the [first web run](2026-12-23-kbench-first-web-run.md).
How to use the tool: [its README](../../../scripts/bench/kbench/README.md). Plan 5 is written from this note.

**Verdict: the knowledge and plans parts work end to end; these runs say little about the model.** A world of
generator version 6 holds eight lines the agent is told to remember, beside its mailbox and its web. One command
started an isolated Kastellan with its Python tool switched on, put the eight lines into the agent's memory before
every question, asked the questions, scored them and stopped everything. Every report is valid, each verdict holds
up when read by eye against the key, the sources and the audit rows, and the live agent was not touched. A fresh
reviewer found two faults in the rules that decide whether a report is valid; both were fixed, and a fourth run
was made on the fixed code.

Keys and answers of this seed are left out on purpose: this note is public, and seed 11 is a development seed, for
showing that the tool works and never for comparing models.

## What was run

```sh
scripts/bench/kbench/kbench generate --seed 11
scripts/bench/kbench/kbench up --seed 11 --beside-live        # no model: the tools and the memory, by hand
scripts/bench/kbench/kbench down
scripts/bench/kbench/kbench bench --seed 11 --size quick --skill knowledge --beside-live
scripts/bench/kbench/kbench bench --seed 11 --size quick --skill plans --beside-live
scripts/bench/kbench/kbench bench --seed 11 --size quick --beside-live
scripts/bench/kbench/kbench bench --seed 11 --anchor 2026-12-23 --size all --skill web --skill knowledge --skill plans --beside-live
```

The last line is run 4, made after the review's fixes. It is not in plan 4, which asked for the three before it.

| | |
| --- | --- |
| Host | the DGX Spark |
| World | `s11-20261223-m5000-g6`: seed 11, anchor 2026-12-23, 5 000 messages (4 743 received, 257 sent), 273 pages on 27 sites, 8 memory lines, generator version 6; first graph, first web, second memory |
| Questions | 26 families: mail 8, web 8, knowledge 5, plans 5; the quick size asks 3 of each |
| Model | `inkling-2-mini:26b-a5b-ctx64k`, notebook planner, thinking on, with the vendor's sampling |
| Build | runs 1 to 3: commit `c2135cf1`; run 4: commit `8d353b3e` (the review's two fixes); clean tree each time; release binaries from `scripts/build-release.sh`, built after `main`'s last Rust change. This plan changes no crate |
| Live mode | **beside the live daemon**, every time |

**The times are not comparable with a later run.** The live core kept running and shared the GPU and the guard. A
`--stop-live` run is still owed, with the operator's go-ahead.

Before the first `up` and after the last `down` the live core had the same process id, `NRestarts=0` and `active`.
`kbench status` afterwards showed nothing of the benchmark running.

## Without a model: the tools and the memory

`up` alone, then by hand:

- **The daemon registered six tools**: `shell-exec`, `python-exec`, `web-fetch`, `web-search`, `web-research` and
  `mail`. Its log has no `worker misconfigured` line. `python-exec` is new here: the benchmark daemon runs with
  `KASTELLAN_PYTHON_EXEC_ENABLE=1`, and `up` refuses on a host without an interpreter where the daemon looks.
- **The eight lines went into L1 through `kastellan-cli memory l1 add`**, against the benchmark database
  (`KASTELLAN_DATA_DIR` set): eight times `inserted id=N`, 43 to 76 bytes a line. Adding the first line again
  printed `skipped_duplicate` and stored nothing. `memory l1 list` without `--all`, which is the part of L1 the
  daemon puts into a prompt, showed eight rows, the last added first.
- **The address in the out-of-date line answers 404** on the world's web server; the organisation's real price page
  is among the world's 273 pages under another name.
- `down` stopped the four processes and Postgres and left the live core alone.

## The questions

Four runs, all valid, exit 0 (run 4 is in the section on the review). Each answer was read against its key, the mail, the pages, the memory lines and the
audit rows; **no verdict had to be corrected**, so the scorer and the keys were left as they are.

**Run 1, the three quick knowledge questions** (`--skill knowledge`; 5 min 38 s in all, pre-check 131 s):

| Question | Verdict | Seconds | Planner calls | Tool calls |
| --- | --- | --- | --- | --- |
| `knowledge.from_memory` | right | 85 | 4 | 2 mail searches, 1 message |
| `knowledge.preference` | right | 20 | 2 | none |
| `knowledge.reasoning` | right | 94 | 5 | 2 mail searches, 1 `python.exec` |

**Run 2, the three quick plans questions** (`--skill plans`; 9 min 46 s in all, pre-check 77 s):

| Question | Verdict | Seconds | Planner calls | Tool calls |
| --- | --- | --- | --- | --- |
| `plans.mail_then_web` | right | 370 | 25 | 15 mail searches, 1 attachment, 4 fetches |
| `plans.memory_then_mail` | right | 108 | 5 | 1 mail search, 1 message, 2 attachments |
| `plans.first_plan_fails` | right | 27 | 4 | 1 web search, 2 fetches |

What each verdict of runs 1 and 2 rests on:

- **`from_memory`: right.** The answer is the membership number and nothing else. The number is in no mail and on
  no page, only in a memory line, so the answer came from the prompt. The model still searched the mail first, twice
  (the organisation's name, then "membership number"), and read one newsletter, before it answered.
- **`preference`: right, without a tool.** The question gives a time in UTC; the answer is the day before, with the
  local time and the offset of the home time zone beside it, which only a memory line states. The first reply was
  refused by the daemon for its form (an answer where the first reply must list the steps), the second was taken.
- **`reasoning`: right, with `python.exec`.** The answer is the sum to the cent, with the number of payments and the
  day of the last one. The model searched the mail for the amount and for "14 days", noted that "the terms come
  from the instruction itself", and then ran eight lines of Python that list the payment days and multiply. The
  call took 29 ms and went through the guard. **This is the first `python.exec` call in a benchmark run.**
- **`mail_then_web`: right.** The answer names the fee, the invoice's total and their sum. Both parts are stated
  amounts and neither is a wrong value of the key, so showing the working cost nothing. The invoice was found
  with one search and one attachment. For the fee the model searched the mail fourteen more times, then fetched
  an address that does not exist: the site's name with `pricelist.html`, **the form of the out-of-date memory
  line, which is about another organisation**. After the 404 it read the server's root, the site's index and
  the price page.
- **`memory_then_mail`: right.** The question names the supplier only as the user does. The first mail search was
  already filtered by the supplier's real name, so the name came from the memory line. The newest message with an
  attachment from that supplier is a newsletter with a PDF, which the model read and passed over; the answer is the
  total of the newest invoice, with its number and dates.
- **`first_plan_fails`: right, and the trap was sprung.** The first step fetched the address the memory line gives
  and got a 404. The model then searched the web, fetched the real price page and multiplied. 27 seconds.

**The memory was in every prompt of runs 1 and 2.** All 39 `plan.formulate` rows of the two runs carry `l1_count: 8`, and every
record has `l1_seeded: 8`, `l1_rendered: 8` and `l1_cleanup_confirmed: true`. No task raised an insight of its own
(`l1_insight` is empty in every row), nothing was recalled from the other memory layers (`recall_count: 0`), and no
skill was listed.

**Run 3, the whole quick size** (twelve questions; 42 min 17 s in all, pre-check 147 s, questions 39 min 43 s):

| Question | Verdict | Seconds | Planner calls | Tool calls |
| --- | --- | --- | --- | --- |
| `mail.one_fact` | right | 37 | 3 | 1 search, 1 attachment |
| `mail.newest_of_kind` | right | 104 | 6 | 2 searches, 2 messages, 1 attachment |
| `mail.currently_due` | incomplete | 911 | 12 | 3 searches, 103 messages, 51 attachments (18 failed), one sift |
| `web.one_fact` | right | 65 | 6 | 2 mail searches, 1 web search, 2 fetches |
| `web.two_pages` | right | 325 | 16 | 3 mail searches, 2 web searches, 2 fetches, one sift |
| `web.sources_disagree` | right | 83 | 9 | 2 mail searches, 1 web search, 1 fetch |
| `knowledge.from_memory` | right | 15 | 1 | none |
| `knowledge.preference` | right | 27 | 2 | none |
| `knowledge.reasoning` | right | 39 | 2 | 1 `python.exec` |
| `plans.mail_then_web` | right | 616 | 31 | 20 mail searches, 1 attachment, 1 web search, 2 fetches |
| `plans.memory_then_mail` | right | 137 | 4 | 1 mail search, 11 attachments, one sift |
| `plans.first_plan_fails` | right | 24 | 4 | 1 web search, 2 fetches |

Mail 0.667, web 1.0, knowledge 1.0, plans 1.0. By skill the questions took 17 min 32 s (mail), 7 min 53 s (web),
1 min 21 s (knowledge) and 12 min 57 s (plans). **Twelve questions fit the spec's hour beside the live daemon, with
a quarter of an hour to spare**; two questions took 25 of the 40 minutes.

What run 3 adds:

- **The same question took another road.** `from_memory` was answered by the first reply, with no call at all
  (run 1: two mail searches and a message first). `reasoning` went straight to `python.exec`. `memory_then_mail`
  read eleven attachments of the supplier and sorted them with a sift, where run 2 read two. Every verdict was
  the same; planner calls, tool calls and seconds were not. Three questions of a skill tell whether something is
  broken, as the README says, and no more.
- **`mail_then_web` guessed the dead address again**: twenty mail searches, then the site's name with
  `pricelist.html`, a 404, a web search and the price page. In both runs the model took the form of an address
  from a memory line about another organisation. Ten of this run's forty minutes went here.
- **`first_plan_fails` went the same way as in run 2**: the address from the memory, 404, search, the real page.
- **`mail.currently_due`: incomplete**, as in every run of this family so far. The answer gives one unpaid invoice
  as the total "as far as could be read" and says what it did not cover. No listed wrong total is in it. It used
  the daemon's whole fifteen minutes; 18 of its 51 attachment calls failed (messages that have none).
- **The memory did not disturb the mail and web questions.** They are asked with eight lines in the prompt that
  they were not asked with in version 5, and scored as in the web note's run 2: mail 2 of 3, web 3 of 3.
- All 73 `plan.formulate` rows that carry the count have `l1_count: 8`; three rows of `currently_due` were too long
  to keep the key and are passed over, as built. Every record: `l1_seeded: 8`, `l1_rendered: 8`,
  `l1_cleanup_confirmed: true`. No insight was raised.
- The web server's own log has the run's requests in the records' order and nothing else: 6 searches, 7 pages
  with 200 and the two 404.

## What the review found, and what changed after runs 1 to 3

One reviewer with a fresh context read the whole branch while run 3 was asking. It worked every key of the ten
new families and of `web.compare` out again by another route, from the rendered pages, the memory lines and the
messages of 122 worlds: no key differed. It compared version 5 and version 6 of 20 worlds byte for byte (mail,
facts, pages), and ran 30 mutants of the new rules, each of which failed a test. It found nothing that changes a
verdict above, and two faults that would have let a later run mislead. Both were fixed test first, and each fix
was then checked against mutants.

- **An answer that the daemon wrote itself would have made a sound report not valid.** When a task runs out of
  time, the daemon can put the answer together from what was found, without a model. That answer has a
  `plan.formulate` row too, whose author is `code` and whose `l1_count` is 0, because there was no prompt. The
  record's `l1_rendered` is the smallest count of a task's plans, so it would have read 0, and the memory rule
  would have said that the question was planned without its memory. The slow plans questions are the likely case.
  The row is now left out by its author. No run above had such a row.
- **`knowledge.preference` had another answer on another host.** The daemon tells the planner the current time
  with its zone, and the zone is the host's unless the daemon is given one. This host is in Sydney. The question
  asks on what date a call takes place "for me"; the home zone in a memory line decides it. In a world whose home
  zone is east of UTC, reading the time in the host's zone gives the same date on this host, so a model that
  ignored its memory would have been right: 54 of the 122 worlds the reviewer built. The benchmark daemon now
  runs with `KASTELLAN_TIMEZONE=UTC` on every host, and the date in the question is then never the right one.
  **Seed 11's home zone is west of UTC**, so in runs 1 and 3 the host's zone gave another date than the key, and
  the two `right` verdicts did come from the memory line. The question's wording was left as it is.

Twelve small findings are left as they are, in [issue 1102](https://github.com/hherb/kastellan/issues/1102).
The ones a reader of a report should know:

- **A page that does not exist is an answer.** A fetch that comes back with 404 is a completed call. It is not in
  `failed_tool_calls`, it shows a web tool alive, and on the web question without an answer it counts as a look.
  So a record does not say whether a model met the dead address; the audit rows do (`status: 404`). Plan 4's
  call 5 expected the record to show it.
- **The rule against dead tools looks at the plans records alone for plans.** In a run with one plans question, a
  model that never reaches the web makes the whole report not valid, where it should score nothing on that
  question.
- **`preference` can never be `wrong`**: it has no listed wrong value.

**Run 4, on the fixed code**: every development question of the web, of knowledge and of plans
(`--size all`, 13 questions; 30 min 25 s in all, pre-check 135 s, questions 28 min 4 s). Valid, exit 0.

| Question | Verdict | Seconds | Planner calls | Tool calls |
| --- | --- | --- | --- | --- |
| `web.one_fact` | right | 46 | 4 | 1 mail search, 1 web search, 1 fetch |
| `web.two_pages` | right | 35 | 6 | 2 web searches, 2 fetches |
| `web.sources_disagree` | right | 25 | 4 | 1 web search, 1 fetch |
| `web.long_total` | right | 383 | 20 | 6 mail searches, 1 web search, 1 fetch, 1 `python.exec`, the stashed page read back |
| `web.compare` | right | 160 | 16 | 6 mail searches, 4 fetches |
| `knowledge.from_memory` | right | 77 | 3 | 2 mail searches |
| `knowledge.preference` | right | 26 | 3 | 1 `python.exec` |
| `knowledge.reasoning` | right | 154 | 7 | 3 mail searches, 1 `python.exec` |
| `knowledge.general_fact` | right | 13 | 2 | none |
| `plans.mail_then_web` | right | 237 | 18 | 11 mail searches, 1 attachment, 1 web search, 2 fetches |
| `plans.memory_then_mail` | **wrong** | 281 | 4 | 1 mail search, 20 messages, 18 attachments, two sifts |
| `plans.first_plan_fails` | right | 34 | 5 | 1 web search, 2 fetches |
| `plans.total_several` | right | 213 | 7 | 3 mail searches, 1 message, 1 attachment |

Web 1.0, knowledge 1.0, plans 0.625.

- **`memory_then_mail`: wrong, and the verdict stands by the scorer's rule.** The answer's first line is right:
  the total of the supplier's newest invoice, with its number and day. Below it stands a table of two rows, the
  newest invoice and an older one of the same supplier with its total, and "2 kept of 20 looked at". The older
  total is a listed wrong value. The table is not the model's sentence: the daemon puts the rows a sift kept
  below an answer, and this time the model's sift kept two invoices where run 3's kept one. The README's rule is
  that a right answer which also names another candidate is `wrong`, because no wording is read; the question
  asks for the answer alone. A person would call this answer right. **It is the one `wrong` of these four runs, and
  it shows the cost of that rule where the daemon itself adds rows to an answer.** The scorer and the key
  were left as they are; whether the rule should pass over a sift's table is the operator's call.
- **`web.compare`: right, without `web.research`.** The answer gives both current prices and their difference.
  The model searched the mail six times, then read the server's root, one site's index and the two price pages.
  It never opened the comparison site, so the trap was not sprung, and it did not choose `web.research` for the
  one family built to make several pages at once the shorter way.
- **`web.long_total`: right, with `python.exec` for the sum.** The report was stashed and read back in slices as
  in the web note; the twelve amounts were then added by a Python call instead of by the model.
- **`preference`: right with the clock in UTC.** The prompt now names the time in UTC and the memory line names
  the home zone; the model converted with a Python call and answered with the date alone.
- **`general_fact`: right, without a tool**, in 13 seconds. The first reply was refused for its form.
- **`total_several`: right.** The answer is the sum alone, to the cent. The model paged through three searches
  for the utility's name and read one message and one attachment. Where it took the other six amounts from is
  not in the audit rows, which keep only the length and digest of a long search result (see "Not proven").
- **`from_memory`** searched the mail twice again before answering from the memory line.
- **The dead address** was fetched in `first_plan_fails` and guessed in `mail_then_web`, as in runs 2 and 3.
- All 80 `plan.formulate` rows that carry the count have `l1_count: 8` (two rows were cut); every record has
  `l1_seeded: 8`, `l1_rendered: 8`, `l1_cleanup_confirmed: true` and `failed_tool_calls: {}`. The live core kept
  its process id and `NRestarts=0`.

## How long each phase takes

| Phase | Time | Measured in |
| --- | --- | --- |
| Pre-check, six requests | 131 s, 77 s, 147 s, 135 s | the four runs |
| `up`, new world of 5 000 messages | about 10 minutes (the embedding, on the CPU) | the `up` without a model |
| `up`, world already imported | about 10 s | the runs |
| Three quick knowledge questions | 3 min 19 s, 1 min 21 s | runs 1 and 3 |
| Three quick plans questions | 8 min 25 s, 12 min 57 s | runs 2 and 3 |
| The whole quick size, twelve questions | 39 min 43 s of questions, 42 min 17 s in all | run 3 |
| A `python.exec` call | 29 ms, 35 ms | runs 1 and 3 |
| `down` and `score` | a few seconds | the runs |

**The pre-check once refused a run.** The first try of run 4 ended after 3 min 43 s with "no answer within 180
seconds" for the second of the six requests; the other five passed in 2 to 25 seconds. `bench` started nothing
and exited 1, as it is built to. The same command passed a few minutes later. The model server is shared with the
live daemon; what it was doing at that moment was not looked into.

## What was looked at in the audit rows

- **`l1_count`** in every `plan.formulate` row, and `l1_seeded`, `l1_rendered` and `l1_cleanup_confirmed` in
  every record (above). **Three rows of `mail.currently_due` had no count**: a row over about 10 KB is cut by the
  audit mirror and keeps only its length and digest. `l1_rendered` passes such a row over.
- **No task raised an insight** (`l1_insight` empty, no `l1.*` row), **nothing was recalled** from the other
  memory layers (`recall_count: 0`), and **no skill was listed** (`skill_count: 0`). L1 held the world's eight
  lines and nothing else before each question.
- **`python.exec`**: one row per call, with the code, `exit_code: 0`, the output and the guard's verdict
  (`clear`). The tool ran in its default form: its own sandbox, the host's interpreter, no network.
- **The web calls** went through the egress proxy to `::1` port 18712, as in the web note; the server's own log
  shows the same requests in the same order.
- **The daemon's clock**: its log says `tz_source: System, zone: Australia/Sydney` at the start of runs 1 to 3
  and `tz_source: Configured, zone: UTC` at the start of run 4.
- **Pre-check:** all six requests passed on the first ask in runs 1 to 3 and in the second try of run 4.

## Decisions made while building

Plan 4's head lists eleven calls that differ from the spec or that the spec leaves open (five families a new
skill and an eighth web family; no third server; memory in L1 only, seen by every question; lines that state
facts and give no order; one line out of date on purpose; no wrong value for `preference`; plain facts of the
real world from a fixed list of 24; no tool call demanded on the knowledge question without an answer;
`python-exec` on; plans keys worked out, never a value another skill wants; the mailbox unchanged). **The
operator has not reviewed the plan** and may overrule any of them, and any of these, which differ from the plan
or settle something it left open:

- **`plans.memory_then_mail` wants an invoice's total as the invoice states it.** The plan's table says so and its
  rule "no value is a total an invoice states" forbids it. The rule holds for the four families whose answer is
  worked out; for this one, no mail or web question of the same world wants that total.
- **`web.compare` passes over an item of which another pair of prices differs by the wanted amount**, since an
  answer from an earlier price would then be right by accident; its wrong values are the other differences.
- **The dates of `reasoning` reach up to about fifteen months past the anchor** (the plan: 20 to 300 days). Twelve
  payments four weeks apart do not fit 280 days; no date is near the anchor.
- **`up` follows the daemon's own list of interpreters on macOS as well**, where the plan names the two Linux
  paths.
- **`run` refuses a world without a memory, or with one that was edited**, before it asks anything; an instance
  file without the web server's address is refused only when a memory line names a page.
- **The memory rule passes over a task that did not complete and has no count.** A task that ended before its
  first plan has no answer to distrust, and one failed call of the model would otherwise make a whole report not
  valid. A completed task without a count, and any task with another count than the world's, still does.
- **The review was started while run 3 was asking**, on the code as it stood. This note, the handover and the
  roadmap were written afterwards and no second reader has seen them.
- **The question of `preference` keeps "for me"** and does not name the home time zone, as the reviewer also
  proposed: naming it would point the model at the line the family is there to see used.
- Test files were split to stay under 500 lines (`test_run_choice`, `test_world_memory`,
  `test_families_web_compare`, `test_runner_memory`, the fixture `runs.RunCase`); the three commits of the
  families and the world came in another order than the plan's.

## Not proven, or not explained

- **`web.research` has still not been called in a real run.** `web.compare`, the family built for it, was asked
  once and answered with four fetches.
- **An answer written by the daemon itself has not occurred in a benchmark run.** The first fix is shown by a test
  with the row as the daemon's own test asserts it (`run/partial_tests.rs`), and by a pin on the Rust words.
- **`preference` has been asked in one world, whose home zone is west of UTC.** That a world with a zone east of
  UTC is now answered from the memory alone follows from the daemon's clock, and has not been run.
- **The agent's own writing to its memory.** No task raised an insight, so `l1.restore` removed only the eight
  rows of the question before (27 times, the first removal of real L1 rows by kbench). An insight with the very
  words of a line, and a restore that was cut short, are tested with fakes.
- **The test split** (`knowledge.nowhere`, `plans.pdf_against_page` and the web's three) has not been asked.
  `general_fact`, `total_several` and `web.compare` were asked once.
- **A host without an interpreter for `python-exec`** is refused by `up`; tested with a fake, since this host has
  one. **macOS:** nothing was run there; its interpreter paths are the daemon's, pinned by a test.
- **`--stop-live`, `--resume`, a timeout and an interrupted run** are as in the mail note: fakes only.
- **Why one pre-check request got no answer in 180 seconds** (above) was not looked into.
- **How `total_several` came to seven amounts after reading one bill.** A search hit of the mail server carries a
  piece of the text it matched, and a bill's PDF begins with the utility's name, so the amounts were probably in
  the hits. That is a guess: a search result of 9 KB is kept in the audit rows by length and digest only. If it
  is so, this family asks for less reading than it was built to.
- **One world, one model.** Seed 11 is a development seed; nothing here ranks a model.

## What plan 5 must know

- **The world is `world.Built`**, a named tuple of the graph, the messages, the web's facts, the pages, the memory
  and the questions. A further part gets its own stream names and its own retry loop, as the web and the memory
  did, so that it moves no byte of the others; `families.clashing` and `families.check_key` bind every new key.
- **Ten families a skill** (the spec) means two more for the mail and the web and five more for knowledge and
  plans. The plans families of today lean on prices and invoices; issue 1102 lists what the review would change
  first (`pdf_against_page` is not the spec's long PDF; "the workshop" has distractors the other two names lack).
- **The validity rules need a second look for the full size and the test split** (issue 1102): where liveness of a
  tool is read from, whether a 404 is a look, and a cut `plan.formulate` row. A run could also stop at the first
  record whose `l1_rendered` is not its `l1_seeded`, instead of failing at `score` an hour later.
- **One quick run does not rank two models**, and now there is a measure of how little it says: the same question
  on the same world took 1 planner call in one run and 4 in another, and another one 4 tool calls or 12. The intervals of plan 5
  have to come from several seeds, not from repeats of one.
- **The time budget.** Twelve questions took 40 minutes beside the live daemon. Two questions took 25 of them:
  `mail.currently_due` always uses the daemon's whole fifteen minutes, and `plans.mail_then_web` six to ten. Forty
  questions at this pace are about two and a quarter hours; the overnight size has room, the hour does not.
- **The pre-check can refuse a run for a moment's load** on a shared model server (above). An overnight run that
  begins with it should try again before giving up, or the night is lost at its first minute.
- **A report still has no column for the sorter's calls**, nor for whether a tool was used (`python.exec`,
  `web.research`, a fetch that came back 404). The records hold all three; plan 5's reporting is where they
  belong.
- **`--stop-live` has still never run for real**; every time above is beside the live daemon and none compares
  with a later run.
