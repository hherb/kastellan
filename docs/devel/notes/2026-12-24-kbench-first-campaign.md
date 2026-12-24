# kbench: the first campaign (2026-12-24)

The first runs of the measuring parts of the model benchmark
([spec](../../superpowers/specs/2026-12-22-model-benchmark-design.md),
[plan 5](../../superpowers/plans/2026-12-24-kbench-plan-5-full-size-and-reporting.md)). It follows on from the
[first mail run](2026-12-22-kbench-first-mail-run.md), the [first web run](2026-12-23-kbench-first-web-run.md) and
the [first knowledge and plans run](2026-12-23-kbench-first-knowledge-run.md). How to use the tool:
[its README](../../../scripts/bench/kbench/README.md). Plan 6 is written from this note.

**Verdict: the machinery that turns answers into a result works end to end; the numbers below say little about the
model.** One command asked the questions of two worlds one after the other, and its report pools them into one row
a skill with a 95 % interval, a table of what the answers cost, and everything needed to make the report again. The
intervals were worked out a second time by hand and agree. A run on a seed that is no development seed asked what
it was for, refused a tree with changes, and left its line in the seed ledger; a confirming run on that seed was
then refused. A run of the `test` questions printed the numbers of each skill and no question. Two campaigns over
the same worlds were compared and, as they should be with so few questions, could not be told apart. Every report
is valid, and the live agent was not touched. All of it is on **development seeds, beside the live daemon, with two
worlds**: the report itself says that this cannot rank two models.

The generator is unchanged at version 6. The new families, the real articles and the live web questions are plan
6 (plan 5's call 1).

## What was run

All on the DGX, `inkling-2-mini:26b-a5b-ctx64k`, the binaries of `main` at PR 1103, the live daemon running beside
the benchmark (`--beside-live`), anchor 2026-12-23, mailboxes of 5 000 messages.

| | Command | What it asked | Result |
| --- | --- | --- | --- |
| 1 | `bench --seed 11 --seed 12 --size all --skill web --skill knowledge` | a campaign: 9 questions in each of two worlds | valid; 60 minutes |
| 2 | `bench --seed 11 --size all --split test` | the 7 `test` questions of one world | valid; 36 minutes |
| 3 | the command of 1 again | the same campaign a second time | valid; 56 minutes |
| 4 | `compare` of 1 and 3 | no question | not distinguishable, or too few questions |
| 5 | `bench --seed 1201 --size quick --skill knowledge --purpose "…"` | 3 questions on a seed that is no development seed | valid; one line in the ledger |
| 6 | the same with `--split test` | nothing | refused by the ledger |

Runs 1 to 4 were made before the whole-branch review's fixes, run 5 and 6 after them; the reports of 1 and 3 and
the comparison were then made again with the fixed code, from the same records (below).

**`kbench realism` was not run for real.** It asks the operator's live agent, which leaves tasks, audit rows and
possibly memories there. That needs the operator's go-ahead, and this session had none. The command is tested with
fakes only: its first real run is owed.

## The campaign's report, held against its parts

The campaign's directory holds `campaign.json` (the seeds, and the run of each, named before that world was
started), `report.md` and `report.json`. The two runs are ordinary runs beside it.

| skill | scored | right | failed | wrong | mean points | 95 % interval |
| --- | --- | --- | --- | --- | --- | --- |
| web | 10 | 9 | 0 | 1 | 0.85 | 0.55 to 1.0 |
| knowledge | 8 | 6 | 2 | 0 | 0.75 | 0.375 to 1.0 |
| overall | 18 | 15 | 2 | 1 | 0.8 | 0.588 to 1.0 |

- **The intervals, by another route.** Knowledge has six points of 1 and two of 0. A resample of eight draws k
  ones, k binomial with p = 0.75; the chance of k ≤ 2 is 0.004 and of k ≤ 3 is 0.027, so the value that cuts off the
  lowest 2.5 % is k = 3, a mean of 0.375. All eight right has a chance of 0.10, more than 2.5 %, so the upper end is
  1.0. Web has nine points of 1 and one of −0.5: three or more draws of the −0.5 have a chance of 0.070, four or
  more 0.013, so the lower end is three of them, 1 − 0.45 = 0.55. Overall is the mean of the two skills' means,
  (0.85 + 0.75) / 2 = 0.8, and 40 000 resamples with Python's own generator, each skill drawn within itself, gave
  0.5875 to 1.0 against the report's 0.588 to 1.0.
- **The table of effort against the audit rows.** The seconds, planner calls, tool calls and failed planner calls
  of each skill are the sums of the lines per question. A question's planner calls are the daemon's own count, and
  equal its `embed` rows (14 and 37 for the two checked); its failed planner calls are its `plan.formulate_failed`
  rows (7 for web, 6 for knowledge, counted in the files under `audit/`). The four last columns count questions,
  not calls: `python.exec` 3, `web.research` 1, a sift 0, a page that was not there 2.
- **Provenance.** The model's digest in the report is the one `ollama list` shows for the tag. The two runs agree
  in tool, binaries, prompt files and settings; they differ in the questions and memory lines, as two worlds do.
- **Notices.** Fewer than ten questions of a skill; the live core was running; development seeds. All three are
  true, and each is a reason not to read the table as a result.

## What the questions showed

Read by eye against the keys, the pages and the audit rows. Every verdict stands as scored.

- **`knowledge.from_memory` failed in both worlds, and the fault is the daemon's, not the model's answer**
  (issue [1105](https://github.com/hherb/kastellan/issues/1105)). The question asks for a value that is one of the
  eight memory lines in the prompt. The model's first reply gave the right value at once, with a `tick` and no
  `steps`; the daemon refused it ("the first reply must list the `steps`"). The one re-ask came back with steps
  and the same tick, and was refused for the tick. The task failed after 23 and 38 seconds with no plan. The day
  before, same binaries and same world, this question completed three times of three. `failed` is 0 points, which
  is what happened; it is also the cheapest question the benchmark has.
- **The one `wrong`** is `web.long_total` in the world of seed 11. The model read eleven of the report's twelve
  wards, said that one was missing and that the total could not be stated, and added the budget figure from the
  report's summary. That figure is a listed wrong value, so the answer rule makes it `wrong` and not `incomplete`.
  In the other world the same family was `right`. Both took over fourteen minutes, the daemon's whole budget.
- **`web.research` was called for the first time** in any run (twice, in that same question). `web.compare`, which
  was built for it, was again answered with fetches.
- **The out-of-date memory line still works.** In `web.compare` of both worlds the model fetched the dead address,
  got a 404, and went on to the real page. The report now shows it: the column "not found" counts those questions.
- **`knowledge.preference` and `general_fact` cost one or two planner calls and no tool**, `reasoning` a mail
  search and a `python.exec`, in both worlds.

## The test split

The seven `test` questions of the world of seed 11 (two mail, three web, one knowledge, one plans), asked for the
first time in any run. Seed 11 is a development seed, so the ledger had nothing to say; the split alone hides the
lines.

| skill | scored | right | failed | wrong | mean points | 95 % interval |
| --- | --- | --- | --- | --- | --- | --- |
| mail | 2 | 1 | 0 | 1 | 0.25 | -0.5 to 1.0 |
| web | 3 | 3 | 0 | 0 | 1.0 | 1.0 to 1.0 |
| knowledge | 1 | 0 | 1 | 0 | 0.0 | 0.0 to 0.0 |
| plans | 1 | 1 | 0 | 0 | 1.0 | 1.0 to 1.0 |
| overall | 7 | 5 | 1 | 1 | 0.562 | 0.375 to 0.75 |

- **What is printed and saved names no question.** In place of the lines per question the report says where they
  are; `report.json` holds none; `report-questions.json` (mode 0600) holds the seven. The words `web.research` in
  the report are a column of the effort table.
- **All seven verdicts were read against their keys and answers, and stand.** That reading is the one thing a
  person who tunes must not do, and it was done here because this is the tool's first test run on a development
  seed, not a result.
- **The intervals show why ten questions are the floor.** Three web answers that are all `right` give "1.0 to 1.0",
  and one knowledge question gives "0.0 to 0.0": an interval without width says nothing of how sure the number is.
  This is what the review's first finding was about (below).
- **With one question of a skill, the skill's row is that question's verdict**: the knowledge row says that the one
  knowledge question failed. Several worlds hide which; one world cannot.
- **The progress lines named each question beside `completed` or `failed`** as the run went. That was a fault and
  is mended (below); this run was made before the fix.
- The mail `wrong` is the second case of something plan 4's note left to the operator: the answer named exactly
  the five references the key wants, and the table that the daemon puts below an answer after a sift held two
  further references, which are listed wrong values. By the answer rule that is `wrong`. The knowledge `failed` is
  the model's: two replies in a row that were not well-formed JSON, after one search of the mail.
- A sift ran for the first time in a benchmark run that this plan's columns could show: 80 sorter calls and 21
  failed tool calls on one mail question, against 11 planner calls for both.

## Two campaigns of the same worlds, compared

The campaign of run 1 was asked a second time, two hours later: the same model, binaries, prompts, settings and
worlds, so any difference is the model's own variation and the load of the live daemon beside it.

| skill | questions | first | second | difference | 95 % interval | verdict |
| --- | --- | --- | --- | --- | --- | --- |
| web | 10 / 10 | 0.85 | 1.0 | -0.15 | -0.45 to 0.0 | not distinguishable |
| knowledge | 8 / 8 | 0.75 | 1.0 | -0.25 | -0.625 to 0.0 | too few questions |
| overall | 18 / 18 | 0.8 | 1.0 | -0.2 | -0.412 to 0.0 | too few questions |

- **The same model against itself: 15 of 18 right the first time, 18 of 18 the second.** That is the size of the
  noise at this number of questions, and the comparison says what it should: these questions cannot tell the two
  apart. A difference of 0.2 in the overall mean points, between two models, would mean nothing here.
- The two asked the same questions of the same worlds, so the difference was taken question by question. Each
  interval ends at exactly zero: no question went from right to worse the second time.
- `too few questions` is the review's first fix at work. Before it, the knowledge and overall rows read
  `not distinguishable` as well, by the interval; but had the three questions that differ been four, the same eight
  questions would have "told the two apart". Below ten a side no verdict is given.
- The second campaign's own report shows "1.0 to 1.0" for every row: eighteen answers that are all `right` give an
  interval of no width. It does not mean that the model is certain to be right; the notice above the table says
  that the interval says little.
- `from_memory` completed both times in the second campaign (one plan in one world, four in the other). Issue 1105
  is a matter of how the model words its first reply, not of every run.
- `long_total` took the whole fifteen minutes in all four runs of it, right or wrong.

## The ledger and the gates, for real

Seed 1201 is the first seed that is no development seed to be asked anything. Four commands, in this order, after
the review's fixes were committed:

1. **Without `--purpose`: refused.** "seed 1201 is no development seed, so this run spends it and goes into the seed
   ledger: say what the run is for". The world had been made by then (its files only; nothing was started).
2. **With a purpose, and three paths of this session's notes not yet committed: refused.** "the tree has
   uncommitted changes (3 paths); a result must be made from a commit". The ledger was still empty.
3. **From a clean commit: run.** Pre-check, `up`, three quick knowledge questions, `down`. The ledger then held one
   line: the seed, the anchor, the generator version, the model's tag, the size, the split, the skills, the purpose,
   the run's name and the day; no setting and no path. The report names the commit without "with uncommitted
   changes" and has no notice about a development seed. The ledger's own changed file did not count as a change.
4. **`--split test` on the same seed: refused**, quoting the line: "seed 1201 was used with the split dev on
   2026-12-24 (plan 5: the first ledger line); confirm a change on a seed that tuning has not seen".

The line is committed. The three answers were one `right` and two `failed`: `preference` by the daemon's refusal of
a first reply that answers at once (issue 1105, a third time and in another family), `reasoning` by two replies in
a row that were no notebook reply. Seed 1201 is not a development seed, so nothing of its world is written here;
with three questions the score (0.333, interval 0.0 to 1.0) says nothing, and was not what the run was for.

The leak check passed for the three worlds (seeds 11, 12 and 1201) against the repository's files and against the
instance's copies. The reviewer held the repository's prompts against 80 worlds: one was refused, for a date that
an example in `agent_notebook.md` states by chance. That is the check working as written; such a seed is given up
or the example changed.

## What the review found

One fresh reviewer read the whole branch, ran its own snippets against it and tried 38 mutants (19 caught, 19
survived). No Critical finding. Seven Important ones, each fixed test first, with fifteen more mutants of the fixes
caught:

1. **`compare` named a better model from one to three questions.** When every answer of a side has the same
   verdict the bootstrap interval has no width, so one `right` against one `partial` was "first". Two samples drawn
   from the same distribution were told apart in 57 % of trials with one question a side, 9 % with three. The `test`
   split has one knowledge and one plans question a world, so a confirming comparison lands exactly there. Now a
   side with fewer than ten questions of a skill gets `too few questions`, and so does "overall" while one of its
   skills has so few; both reports' notices are repeated above the table.
2. **One missed answer of the model server made a campaign not valid.** A run goes on without the model's digest;
   a campaign then held "no digest" against "a digest" as two models, and `--resume` refused the same. What is not
   known now differs from nothing, and the report names the run without one.
3. **`bench --campaign` went on with whatever it was given.** The model was not in `campaign.json`, so a forgotten
   `--model` asked the rest of the seeds of another model and the report said so after the night. Now the campaign
   keeps its model, and every world is held against the campaign's first whole run before its first question
   (model, tool, binaries, prompts, settings). The commit is no longer one of those things: the first night's ledger
   line is committed before the second night, and what decides an answer has a digest of its own.
4. **A campaign's report pooled runs that did not belong to it**: runs with other settings, the same run under two
   seeds, a run of another world or another size. All need a changed setting or an edited `campaign.json`; each is
   now a reason the report is not valid.
5. **A run could begin and never reach the ledger.** `run.json` was written before the ledger's line, and going on
   with a run asks nothing of the ledger. The line is written first now.
6. **Appending to a ledger whose last line had no newline** glued two lines together, after which every run on a
   real seed was refused. The file is meant to be edited and merged by people.
7. **Two test gaps on what decides a number**: moving either end of the interval by one resample, and dropping an
   entry from the list of what a campaign's runs must share, passed the whole suite. Both are pinned now.

One finding was graded up: a run of the `test` questions printed each question's name beside `completed` or
`failed` as it went, and `failed` is a verdict. Such a run now prints the number of the question only. The
seventeen small findings are issue [1106](https://github.com/hherb/kastellan/issues/1106).

## How long things take

Beside the live daemon, which was busy with its own work at times.

| | Time |
| --- | --- |
| Campaign 1, two worlds, 18 questions, one world's mail still to make | 60 minutes |
| of it: making the world of seed 12 and starting the instance | about 10 minutes |
| of it: asking, world 1 and world 2 | 26 and 23 minutes |
| Campaign 2, the same, both worlds there | 56 minutes |
| The `test` questions of one world, 7 | 36 minutes |
| `web.long_total`, each of four times | 14 to 16 minutes |
| `mail.newest_bookings` (`test`), with a sift of 80 batches | 15 minutes |
| The report of a campaign of 18 questions, made again from its records | 0.3 seconds |
| The leak check of the instance's prompt and seed files against one world | 0.6 seconds |
| The unit suite, 1 117 tests | 70 seconds |

A world's web questions took 23 to 25 minutes of which one question took fifteen. The daemon gives a task fifteen
minutes; a question that uses all of them costs as much as the rest of its skill together.

## Decisions made while building

Each differs from the plan or settles what it left open; the operator may overrule any of them. The plan's own
fourteen calls are at its head.

- **The gates run before the questions are chosen**, so a seed that may not be used is the first thing said.
- **A report that hides its lines keeps them in memory** (`questions_hidden`), since a campaign pools them; what is
  printed and what is saved as `report.json` leave them out. `--split both` is hidden like `test`.
- **The leak check holds for development seeds and on `--resume` too**, and a world whose facts cannot be read is
  refused, not passed as one without names.
- **A campaign stops at the first world whose run fails** or whose instance did not stop cleanly; `--campaign`
  goes on. Each run's directory is named in `campaign.json` before its world is started, not after.
- **The hours count from the start of the command** and anew with `--campaign`. `run` does not offer `--size full`.
  A seed given twice is refused.
- **A campaign's runs may not differ in the generator version or the settings either** (the plan lists six
  things); the commit was taken off the list (the review's finding 3). `--stop-live` on one night and
  `--beside-live` on another stays allowed, with a notice on the runs whose times do not compare.
- **In a comparison, "overall" is over the skills both reports asked about**, and a skill only one asked is named
  as left out.
- **`realism` refuses without the installed `kastellan-cli`**, records each task's id, and ends with 1 when an ask
  did not end with 0.
- **The ledger's line is written before `run.json`.** A process that dies between the two leaves a seed that
  counts as used and no run: the safe side.

## Not proven, or not explained

- **`realism` has not run for real** (above). **`--stop-live` has still never run for real**; every time here is
  beside the live daemon.
- **No campaign was cut short for real.** A failed world, the hours running out, `--campaign` going on, and a
  world refused because a prompt changed are shown by tests with faked steps.
- **`--size full` was not run**: it is every question of four skills in two worlds, over two hours beside the live
  daemon. The campaign above took `--size all` with two skills, which exercises the same code.
- **The pre-check's second and third try** did not happen: the server answered the first time in every run.
- **A model server that is not Ollama** was tested with fakes; the DGX's is Ollama.
- **The intervals treat questions as independent.** Two questions of one family in two worlds are not quite, and an
  interval within families is not computed (plan 5's call 5).
- **Nothing ran on macOS**, and the 3.9 leg runs in CI only.
- Not explained: why `from_memory` was answered with steps three times the day before and without them twice
  today, on the same binaries and world. The model's sampling is not seeded.

## What plan 6 must know

- **The first full-size numbers will be of 19 `dev` questions a world**, not 30, until the new families exist. Ten
  families a skill means two more for the mail and the web and five more for knowledge and plans; each changes
  `questions.json`, so each needs generator version 7 and new pins, and with it issue 1104 and the family items of
  issue 1102 (3, 6, 7, 8) can be done.
- **Ten questions of a skill are the floor for any verdict.** A report says so in a notice, and `compare` gives no
  verdict below it. With four knowledge questions a world that is three worlds; for the `test` split, with one
  knowledge question a world, it is ten. The number of `test` questions a family is worth a look when the families
  are added.
- **A world costs about ten minutes to make and half an hour to an hour to ask**; `web.long_total` and
  `mail.currently_due` use the daemon's whole fifteen minutes each. A night of eight hours holds about eight
  worlds of every skill beside the live daemon.
- **Issue 1105 will show in every knowledge score** until the daemon takes a first reply that answers at once.
  A run after that fix is on other binaries, and its numbers do not compare with today's.
- **The ledger is empty but for one line** (seed 1201, `dev`, this plan). Seeds 101 to 120 were used by plan 2's
  review and are not in it; take seeds above 1201 for results, and commit each night's lines.
- **The realism questions are the operator's**, in `<benchmark home>/realism.txt` with mode 0600; nothing in the
  repository holds them. The first real run should be watched: it is the only command that reaches the live agent.
- **Issue 1106** lists what the review left open, most of it around `realism` and around going on with a campaign.
