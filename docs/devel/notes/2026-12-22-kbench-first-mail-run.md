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

Keys and answers for this seed are left out on purpose: this note is public. Since 2026-12-23 seed 11 is a
development seed, for showing that the tool works and never for comparing models; see
["Generator versions 3 and 4"](#generator-versions-3-and-4-2026-12-23), which also has the newest run.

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
- **The CI job `kbench-unit`**, since the review with one leg for the runner's Python and one for 3.9, had not run on
  GitHub when this was written. It has since: see "What the pull request's first checks found" below.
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

**All three were closed on 2026-12-23; see ["Generator versions 3 and 4"](#generator-versions-3-and-4-2026-12-23).** The text
below is as it was written.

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

## Generator versions 3 and 4 (2026-12-23)

The three open points above were closed in one change, which made generator version 3. That change was reviewed
and run, the review found more, and the fixes made version 4 the same day. **A world's name ends in its version
(`-g4`). Results of versions 1, 2, 3 and 4 are not comparable with each other.**

### Version 3: the three open points

| What changed | Why |
| --- | --- |
| On the question that has no answer, a reference in **any** form makes the answer `wrong`: five or more letters and digits with a digit among them and every letter a capital, with or without `-`, `/` or `_` between them, or a number of six or more digits. A date or a time is not one | Only references written the way the generator writes them were seen. A made-up one in another form scored `right` |
| Every mail that carries a fact has a **shadow**: a mail from the same organisation whose subject begins with the fact mail's subject and whose body ends by quoting the fact mail's body, both with the values left out. A full date is moved to another day of the same month that is no date of the facts | A quoted phrase is one filter in localmail, and phrases such as "your bill" were only in mail with facts (72 against 0 in 5 000 mails). A filler template of its own for each phrase would never be complete; quoting levels every phrase at once |
| The shadow of a mail the reader sent is itself sent mail, to the same organisation | Mail sent to an organisation of the facts had no counterpart: 4 against 0 |
| A bill's shadow has an attachment whose name ends in the same `bill-<year>-<month>.pdf` | localmail finds an attachment by any part of its name, and that part was only in bills |
| The tests level every phrase of one to three words in subject and body, every part of an attachment's name, and the recipient, on seven worlds | The earlier test knew single words and a list of subject beginnings |
| Every seed below 100, and seed 900001, is a **development seed**. The report says so in a notice | The tests build seeds below 100, so a failing test can print their values into a public CI log. Two example values in the code were answers of seed 11; they are replaced by invented ones |

Eight deliberate faults were put into the new code one at a time; the tests caught each.

### The run with version 3

The same command with `--anchor 2026-12-22`, at commit `72d1cb11` with a clean tree, the same binaries, model and
settings as the version 2 run, again **beside the live daemon**. Run directory `20261222T132857-quick-s11` (UTC),
exit 0, report valid, about 29 minutes in all. The live core had the same process id, `NRestarts=0` and `active` before and
after. The report carries the new notice that the seed is a development seed. This is the only run on a version 3
world.

| Question | Verdict | Seconds | Planner calls |
| --- | --- | --- | --- |
| `mail.one_fact` | right | 40 | 3 |
| `mail.newest_of_kind` | wrong | 42 | 4 |
| `mail.currently_due` | incomplete | 921 | 19 |
| **Mean points** | 0.167 | | |

Each verdict was read against its key, the fact graph and the audit rows, and all three hold:

- **`one_fact`: right.** The due date and nothing else.
- **`newest_of_kind`: wrong, and it is the mistake the question is built for.** The newest bill of that supplier has
  no PDF; its amount stands in the mail's body. The model searched with "has an attachment" only, so it never saw
  that bill, and gave the difference between the two bills before it. That number is the question's listed wrong
  value. The two attachments it read were real bills, not shadows. The same question was `right` with version 2:
  one run, one model, so this says nothing about version 3 against version 2.
- **`currently_due`: incomplete.** A total that is neither the right one nor one of the listed wrong ones. Two sifts,
  104 attachments read. The task passed the daemon's 15-minute limit by 21 s and ended `completed`.

| Phase, new world of 5 000 messages | Time |
| --- | --- |
| Pre-check, six requests, all passed on the first ask | 129 s |
| Generate | under 1 s |
| `up` | about 10 min: import 10 s, text extraction 3 s, embedding 584 s; nothing pending |
| Three questions | 16 min 43 s |

Embedding took 584 s (519 s with version 2, 366 s with version 1). The quoted bodies make the filler longer; what
else ran on the machine was not measured.

### The review of version 3

One reviewer with no part in the change worked in a checkout of its own.

- **The answers still follow from the mail.** It wrote its own reader for the mail files, which knows nothing of the
  generator or of shadows and reads quoted text as if its sender had said it. For 22 worlds (seeds 101 to 120 at 600
  messages, two of them also at 5 000) it derived all 176 answers from the question text and the mail alone; all
  176 agree with the keys. No shadow states an amount, a place, a numbered invoice or booking, or a date that a fact
  mail states. Seeds 101 to 120 are spent by this.
- **Single filters that still found facts alone**, each fixed in version 4 below: the word `AUD`; a date bound at
  the old end of the mailbox; in a small world the sender of a forwarded invoice; a bill's whole file name in a text
  search; a subject filter with `_` wildcards for the form of an invoice number. A world too small for all its
  shadows was written without them.
- **The reference rule** missed a reference joined to a word (`Ref-X7K9QZ`) and one after a month's name
  (`DEC-48213`), and took a date written as one number (`20261222`) for a reference. Fixed in version 4. What is
  still missed or wrongly taken is listed in the README under "Reading a report".

### Version 4: what the review found

| What changed | Why |
| --- | --- |
| A value that is left out loses only its letters and digits: `__-_____`, `AUD _,___.__` | The shadow left out the currency with the amount, so the word `AUD` was in one mail of a world outside a PDF: the newest bill of one supplier, which a quick question rests on. Keeping the length and the marks also levels a subject filter written with `_` wildcards, which localmail passes on as "any one character" |
| A shadow is sent on the day of its message | It was up to ten days away and never older than 18 months, while the oldest bills are older. "Before" that day returned up to four bills and nothing else. With the same day, no span of dates holds a fact mail without its shadow |
| The first personal threads are with whoever forwarded an invoice | At 600 messages, about one world in four had a forwarder who wrote nothing else, so "from that person" returned the forwarded invoice alone |
| A shadow's file name has a space before its last word: `how-to-read-a bill-2026-11.pdf` | In a text search Postgres takes `bill-2026-11.pdf` for one word and does not find it inside a longer hyphenated name. Checked on the benchmark's own Postgres |
| `generate` refuses a size without room for a shadow of every fact mail (below about 245 messages) and says the size that fits | Such a world was written with some shadows missing, and named like a levelled one |
| A reference joined to a word counts; a month's name before more than four digits is no date; a date as one number is no reference | The findings above |

Four things still set the facts apart, and have to: an invoice number or booking reference, the name of a place,
the digits of an amount, and the day in a full date. Filler that had them would state a fact that a question counts.
**Not levelled, and known:** two filters together (every shadow says "Every particular is left out", so a phrase of
the facts with those words excluded finds the facts alone), and a phrase that runs from the end of a subject into the
sender's address, which localmail searches as one text.

**What was checked for version 4.** 601 unit tests pass under Python 3.12 and 3.13; Python 3.9 runs only in CI.
Eleven deliberate faults in the new code were each caught by a test other than the pinned bytes. The reviewer's
reader, run again on 22 new version-4 worlds of the same seeds, derives 176 of 176 answers.

**The reviewer then went over the fixes.** The answers again: 176 of 176 on 22 new worlds. Its search found no
single filter that returns more facts than filler on 15 worlds (subject and body phrases of up to 12 words, every
part of a subject, sender, recipient or file name, every single day and span of days, the forwarders, subject
filters with wildcards), down to the smallest world that is not refused. Of its 42 deliberate faults in the new
code the tests caught 34 without the pinned bytes; the rest were three missing tests, one dead branch and four
faults that change nothing. It also found:

- **A fault in the fix itself:** a date written as one number was cut out of the text before the tokens were read,
  so `BK-20261115` lost its long part and was no reference any more. Fixed: only a token that is such a date and no
  more is exempt. That last fix, and a rule for a reference of several parts joined to a word (`Booking-AB-1234`),
  were checked by tests, four more deliberate faults and the reviewer's list of probes. **Nobody reviewed them
  after that.**
- **Two phrases that still find facts alone**, both confirmed on Postgres and left: localmail searches the names of
  attachments twice over, as written and split into words, so `"bill-2026-11.pdf bill"` finds bills and no shadow;
  and the one invoice of a world that carries a second attachment is found by `"pdf ticket"`. An agent would have
  to know the mail server's index to write either. They are in the README's known limits.
- **Kept on purpose:** a blank shows how long its value was, which for 12 of the 48 places tells which place it
  was. The shadow's message is in the same day's mail and says it outright.
- In 16 of 22 worlds the newest "your bill for …" mail of the supplier a question asks about is a shadow, sent
  later on the day of the bill. It states no amount and says that every particular is left out. A reader who
  takes the newest hit without opening it gets nothing; that makes the question harder, not ambiguous.

### The run with version 4

The same command at commit `6524b100` with a clean tree, the same binaries, model and settings, **beside the live
daemon**. Run directory `20261222T141743-quick-s11` (UTC), exit 0, report valid, about 31 minutes in all. The live
core had the same process id, `NRestarts=0` and `active` before and after.

| Question | Verdict | Seconds | Planner calls |
| --- | --- | --- | --- |
| `mail.one_fact` | right | 39 | 3 |
| `mail.newest_of_kind` | right | 137 | 6 |
| `mail.currently_due` | incomplete | 926 | 18 |
| **Mean points** | 0.667 | | |

Each verdict was read against its key and the audit rows, and all three hold:

- **`one_fact`: right.** The due date and nothing else.
- **`newest_of_kind`: right.** This time the model searched without the attachment filter, read the newest bill's
  body and the PDF of the bill before it, and gave their difference.
- **`currently_due`: incomplete.** It gives a subtotal of three unpaid invoices and says that it could not finish.
  Neither the right total nor a listed wrong one is in it. Two sifts, 40 attachments read; the task passed the
  daemon's 15-minute limit by 26 s and ended `completed`.

Pre-check 168 s, all six requests passed on the first ask; embedding 584 s; three questions 18 min 22 s. No row is
missing from this run's audit mirror.

**The last run on each generator version, side by side** (the same model, all beside the live daemon): `one_fact`
right four times; `newest_of_kind` incomplete, right, wrong, right; `currently_due` incomplete four times, three of
them at the daemon's time limit. The worlds differ, so this is not a comparison of versions. It does show how much
one question moves from run to run.

### The audit mirror loses rows

**In the version 3 run the mirror lost a row again, and this time it is proven that the row exists.** The mirror
file of that run has no row 67. The daemon's database has it: `task.submitted`, written by the CLI 64 microseconds before the
scheduler's `task.running` (row 68), which the file does have. The mirror fetches "every id above the last one
seen", so a row that becomes visible after a row with a higher id is never fetched. Filed as
[issue 1096](https://github.com/hherb/kastellan/issues/1096). It did no harm here; a lost `task.finalize` would make
kbench record a finished task as `parked`, which scores `failed`.

### What the pull request's first checks found

The pull request (1097) was the first time GitHub ran anything of this tool.

- **The 3.9 leg of `kbench-unit` failed in eight seconds without running a test.** `setup-python` has no Python 3.9
  for Ubuntu 26.04, which `ubuntu-latest` now is. The leg names `ubuntu-24.04`, the newest image that has one; it
  needs another source of 3.9 when that image is retired. With that, both legs ran the whole suite: 3.9.25 and the
  runner's 3.14.4, read from the job logs.
- **Code scanning said the mail progress line prints a password. It does not.** `localmail.setup` prints
  `localmail <subcommand>: <seconds>`. The scanner followed the constant then called `_API_KEY`, which holds the name
  the key is listed under, into the argument list and could not tell the first argument from the second. The
  subcommand is now a parameter of its own and the constant is `_KEY_NAME`. Nothing that is printed changed.
- **Code scanning said the tap writes headers from outside unchecked. Part of that was true.** Python's HTTP parser
  hands a folded header value over with its line breaks in it (`'one\r\n two'`), and the tap wrote it out as it
  came, to the daemon and to the model server. Only a fold arrives so (tried against the parser): of a line with
  a bare carriage return in it the parser has already made two headers, which gives the sender nothing it could
  not have sent as a header of its own. But a proxy must write spaces in place of a fold (RFC 7230, section
  3.2.4), and `tap.one_line` now does, for names and values in both directions.
- **`one_line` is two `replace` calls for a reason.** The scanner's rule knows one cure, a `replace` of the line
  feed. A first version with a regular expression did the same work and left both alerts open.

Four tests were added (607). These two commits were read by no second reader.

### What the review before the merge found

A review of the whole pull request, with the three commits above in it, found three faults. None had shown in a
run. All are fixed, each with a test that failed first (611 tests).

- **A stop of the live core was given 20 seconds, which is how long a sound stop can take.** The unit has
  `TimeoutStopSec=10`, and systemd spends that once before SIGKILL and once after. `up --stop-live` would then have
  given up with the core on its way down, and the start that puts it back waits behind the stop and could run out
  of time too. Stopping and starting the unit now get 60 seconds, as the supervisor gives its own calls
  (`live._UNIT_TIMEOUT_S`); every question to the user manager keeps 20. `--stop-live` has still only run against
  fakes.
- **A task that had completed could be recorded `parked`.** When `ask` ends and no `task.finalize` row shows within
  60 seconds, the runner cancels the task and waits again. Whatever row then came, the record said `parked`. A
  cancel ends a task as `cancelled` and as nothing else, so a row with another state is the task's own end, which
  the mirror was late to show: the record now takes that state. This is the late row, not the lost one of issue
  1096: a row that never reaches the mirror still reads as `parked`.
- **Without `USER`, `up` failed at the Postgres step with the line `'USER'`**, after the live core had been stopped
  and the binaries copied; without `HOME` and `KBENCH_HOME`, every command ended in a traceback, `down` in two.
  `up` now refuses a missing or empty `USER` before it changes anything (the daemon reads its database role
  there and has no other source), and a missing home is one line and exit status 2.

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
  Give its key `ANY_REFERENCE` among its shapes, and a reference of any form in the answer is `wrong`.
- **Filler must not be told from the facts by one filter.** Whatever marks a fact's page (its source, a word, a
  phrase, an attachment or a part of its name) must also be on pages without facts; `tests/test_filler.py` does this
  for mail and is the pattern. Quoting the fact's page with its values left out (`shadow.py`) levels every phrase at
  once; a template per phrase does not.
- **A change of the generator's output needs a new `GENERATOR_VERSION`.** A test pins the bytes and says so.
- **The answer-rule sentence is a fingerprint.** It stands word for word at the end of every mail question
  (`ANSWER_RULE` in `scripts/bench/kbench/families/__init__.py`). Plan 5's leak check must look for it, as whoever has it
  in a log or a training text has the questions too.
