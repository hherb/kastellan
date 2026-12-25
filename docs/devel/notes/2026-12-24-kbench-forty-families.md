# kbench: forty questions a world (2026-12-24)

The first run of all forty question families of the model benchmark
([spec](../../superpowers/specs/2026-12-22-model-benchmark-design.md),
[plan 6](../../superpowers/plans/2026-12-24-kbench-plan-6-forty-families.md)). It follows on from the
[first campaign](2026-12-24-kbench-first-campaign.md). How to use the tool, and what each family asks:
[its README](../../../scripts/bench/kbench/README.md). Plan 7 is written from this note.

**Verdict: the fourteen new families can be asked and scored, and the run was needed.** One world of forty
questions was asked for real. Thirteen of the fourteen new families were answered `right`, several by answers
that show their working, which is what the new keys were built to allow. The run also showed a key fault in a
family that has been there since generator version 2 (`mail.final_destination`), which is mended, and one new
key that marks down an answer a reader would call right (`knowledge.updated`), which is as designed and is the
operator's call. Before the run, a reviewer found five faults in the new keys; all five are mended. It is **one
world, on a development seed, beside the live daemon**: the numbers say little about the model.

The generator is at version 7. The real articles and the live web questions are plan 7 (plan 6's call 1).

## What was run

On the DGX, `inkling-2-mini:26b-a5b-ctx64k`, the same binaries as the first campaign (their digests are equal; no
crate has changed since), the live daemon running beside the benchmark (`--beside-live`), anchor 2026-12-24, a mailbox of 5 000 messages, 273 pages, 13 memory lines.

| Command | What it asked | Result |
| --- | --- | --- |
| `bench --seed 11 --size all --split both --beside-live` | all forty questions of one world | valid; about 3 hours 5 minutes |

The run was made on the branch **before** the fixes below. No question of this world reads differently with the
fixed code, and two keys differ (`mail.final_destination`, `plans.alias_total`). The verdicts were therefore
worked out a second time from the run's own answer records, by the keys the fixed code builds for the same world.
Both are given. The second set is not what `report.md` of the run says, and no run was made on the fixed code.

| skill | right | incomplete | failed | wrong | mean points, as run | by the fixed keys |
| --- | --- | --- | --- | --- | --- | --- |
| mail | 7, then 8 | 2 | 0 | 1, then 0 | 0.65 | 0.8 |
| web | 9 | 1 | 0 | 0 | 0.9 | 0.9 |
| knowledge | 8 | 0 | 1 | 1 | 0.75 | 0.75 |
| plans | 8 | 2 | 0 | 0 | 0.8 | 0.8 |
| overall | 32, then 33 | 5 | 1 | 2, then 1 | 0.775 | 0.8125 |

Every one of the forty verdicts was read against its key and its answer. That reading includes the twelve `test`
questions, which a person who tunes must not read; it was done because this is the families' first run on a
development seed, not a result.

## What the new families showed

Thirteen `right`, one `wrong`. None was `incomplete` or `failed`.

| family | verdict | seconds | what the answer did |
| --- | --- | --- | --- |
| `mail.paid` | right | 867 | found the four receipts; the table the daemon puts below the answer held no other number |
| `mail.passed_on` | right | 58 | gave the total and named the invoice and its due day, neither of them listed |
| `web.one_ward` | right | 210 | stated the budget and the spending, then the difference |
| `web.permits_of` | right | 96 | three operators, three permits, seven fetches |
| `knowledge.discount` | right | 105 | used the memory line; searched the mail five times first |
| `knowledge.last_session` | right | 17 | one `python.exec` |
| `knowledge.fair_share` | right | 9 | said that six people share |
| `knowledge.updated` | **wrong** | 147 | gave the new number, and named the old one as "the older" |
| `knowledge.tax_part` | right | 6 | stated the net price on its way |
| `plans.memory_then_web` | right | 200 | "the forge" to a supplier to its page |
| `plans.web_then_mail` | right | 604 | seventeen mail searches |
| `plans.discounted_item` | right | 118 | the item from the PDF, the rate from memory; said the mail states no rate |
| `plans.three_sources` | right | 118 | stated the invoice's total and the fee, then the sum |
| `plans.alias_total` | right | 334 | stated both invoices' totals, then the sum |

- **The rule "no listed wrong value is one a right answer states on its way" held in real answers.** Six of the
  thirteen showed their working (a budget, a net price, a list price, the parts of a sum), and no part was on a
  list.
- **`knowledge.updated` is the one that did not go the model's way, and the model had the number right.** Its
  answer: the new number, then a note that the mail holds "neither the older WHB-301-69 nor the new one". The old
  number is a listed wrong value, so the answer is `wrong` (−0.5), as the README's known limits say it would be.
  The case for the rule: the old number is another candidate, and every question asks for the answer alone. The
  case against: this answer misleads nobody. **This is the operator's call** (below).
- **A question that memory answers still costs mail searches.** `discount` searched five times before using the
  line in its prompt; `fair_share`, `tax_part` and `last_session` used no search.

## What the run showed about the older families

- **`mail.final_destination` scored a right answer `wrong`, and the fault was the key's.** The answer: "ends at
  Amberly Downs (Leg 2: Pennyquay to Amberly Downs, departing 7 January 2026 at 17:55)". Pennyquay, where the
  first leg ends, was a listed wrong value: the mail's subject names it, and the question is there to provoke it
  ([the first mail run](2026-12-22-kbench-first-mail-run.md) chose that). It is the fault of
  [issue 1104](https://github.com/hherb/kastellan/issues/1104) in a third family, and the same way out was taken:
  no stop of the trip itself is listed, so the first leg's end given alone is `incomplete` (0) and no longer
  `wrong` (−0.5).
- **`knowledge.preference` failed, and it is [issue 1105](https://github.com/hherb/kastellan/issues/1105)
  again.** The first reply was the right answer and nothing else (`{"answer": …}`, no `steps`); the daemon refused
  it. The one re-ask came back with steps, the answer and a `tick`, and was refused for the tick. Seventeen
  seconds, no plan. The issue has this third case now; it was `knowledge.from_memory` both times before.
- **The five `incomplete` are the model's, and each says what it could not do.** `mail.list_since` (890 s): the
  sift returned no invoice number, and reading the messages again was blocked as a repeated call.
  `mail.currently_due` (776 s): one invoice's total given as the sum. `web.long_total` (940 s): ten wards
  read, and it said that one or more were missing. `plans.total_several` (936 s): the sift stopped on time with 24 items left.
  `plans.mail_then_web` (677 s): it guessed the address of the price list, got a 404, and did not search the web.
  In the same world `plans.pdf_against_page` found that page with one `web.search`.

## What the review found

One fresh reviewer read the whole branch and ran 86 mutants (72 caught). Five findings were faults; the plan's
last section ("Changed after the review") has each in full.

1. `plans.web_then_mail` listed as wrong the days on which the booking's own copies and reminders were sent
   (9 worlds of 1 000). The days of a booking's messages now come from one function, `mail.booking_days`, which
   the mail itself is dated by.
2. Three seeds of the first 12 000 had no world. `mail.one_fact` now keeps off the days bookings start on.
3. `plans.alias_total` listed a passed-on invoice counted twice; it is in three messages. Both sums are listed.
4. `plans.discounted_item` had no trap for another supplier's rate in 37 worlds of 100. It now has all three of
   its wrong values in 95 of 100.
5. The reason written down for the wrong day of `knowledge.preference` was false. The key was right.

After the fixes: 1 236 tests (1 118 before the plan); 23 mutants of the fixes themselves, all caught; seeds 1 to
6 100 at 600 mails and 300 seeds at 5 000 mails all give a world. What the review left open is
[issue 1109](https://github.com/hherb/kastellan/issues/1109).

**A second review, before the merge, found one more.** The three discount lines read "N % off its list prices",
and memory is in every prompt. Eight other families ask about a price of such a supplier and want the one on
its page: `plans.memory_then_web` and `plans.three_sources` in every world, and six older ones where they happen
to name such a supplier (over seeds 1 to 600: `plans.mail_then_web` 64 worlds of 100, `plans.pdf_against_page`
60, `web.compare` 45, `web.sources_disagree` 33, `web.answer_changed` 33, `plans.first_plan_fails` 28). An
answer that took the discount off there too was a fair reading and `incomplete`. The line now ends "but only when the user asks for the
discount"; the two families that want it taken off say so in their questions. No question and no key changed,
so the mail and web questions of version 6 keep their bytes; `memory/l1.json` has a new pin. 1 238 tests; seeds
1 to 6 100 at 600 mails all give a world again. **The run above was made with the old line.** In it
`plans.memory_then_web` and `plans.three_sources` were `right`, which shows only that one model, once, did not
take the discount off.

## How long things take

Beside the live daemon.

| | Time |
| --- | --- |
| The whole command, one world of forty questions | about 3 hours 5 minutes |
| of it: the pre-check, making the world and its mailbox (embedding: 586 s) | about 12 minutes |
| of it: asking, forty questions | 2 hours 53 minutes |
| mail, web, knowledge, plans (ten questions each) | 59, 46, 11 and 56 minutes |
| The seven questions over ten minutes | 10 to 16 minutes each, 95 minutes together |
| The unit suite, 1 236 tests | 81 seconds |

A world of forty takes three times what a world of nineteen `dev` questions took. Seven questions are half of
the asking time; five of them ended `incomplete`.

## Decisions made while building

Each differs from the plan or settles what it left open; **the operator may overrule any of them.** The plan's
nine calls are at its head, and what changed while building is in its last two sections.

- **The real articles and the live web questions are plan 7** (call 1).
- **`plans.discounted_invoice` became `plans.discounted_item`**: an invoice has one total, and too few totals
  leave whole cents under a rate.
- **A wrong value that would break a rule of the keys is left out of the list, and the question is still asked**
  (`plans._listed`). The answer that gives it is then `incomplete`, not `wrong`. The other way lost seeds.
- **`plans.memory_then_mail`, a family of version 6, no longer lists a passed-on invoice's total** (`mail.passed_on`
  wants it).
- **`leak.EXAMPLES` takes one text out of a prompt file before the leak check compares it**: the day the planner
  prompt shows as its example of `now`. This narrows a gate, by one exact string, and a test holds the string
  against the repository's prompts. Without it about one world in thirty could not be run.
- **`mail.one_fact`, a family of version 6, asks about another invoice in about 6 worlds of 100**, so that no
  key of it holds a day a booking starts on.
- **`mail.final_destination` no longer lists where the first leg ends.** This reverses a decision of the first
  mail run, on the evidence above.
- **`knowledge.updated` lists the old number as wrong** (above).

## Not proven, or not explained

- **No run was made on the fixed code.** The fixes change keys and, in other worlds, which invoice
  `mail.one_fact` asks about. For seed 11 the questions are word for word the same, which a script checked.
  Three of its thirteen memory lines are not: the discount lines have the words added before the merge.
- **One world.** A second seed was not asked: three hours each.
- **`--stop-live` has still never run for real, and neither has `realism`.** Both need the operator.
- **`web.two_pages` lists the day the landmark opened as wrong.** An answer that names it beside the operator's
  trading date would be `wrong`. The run's answer did not name it. It may be the same fault as
  `final_destination`'s; it was left because the opening day is another candidate for "when", not a step.
- **`plans.discounted_item` asks about an invoice that is already paid in about 31 worlds of 100**, where "has
  not been taken off yet" reads oddly.
- **No mutants were run in `world.py`, `score.py` or `families/__init__.py`.** Python 3.9 runs in CI only, and
  nothing ran on macOS.

## What plan 7 must know

- **A night holds two worlds of forty, not eight.** `--size full` is every question of two worlds: over six hours
  beside the live daemon. The first result needs a night of its own, or `--stop-live`.
- **Seven questions take ten to sixteen minutes each** (the daemon gives a task fifteen). They are half the time
  and all five `incomplete`. A result will be read by them first.
- **Issue 1105 shows in every knowledge score** until the daemon takes a first reply that answers at once. It
  has now cost two families.
- **The articles will change what a search returns**, so a result made before plan 7 does not compare with one
  made after it (call 1).
- **Every family must be satisfiable in every graph.** After the mail is made no other graph or web is tried, so
  a family that one graph leaves without a choice loses the seed. A new family needs a sweep of some thousands
  of seeds, not two hundred: the three lost seeds were all above 4 000.
- **A value may be in the keys of one skill only, and a day is a value.** A family whose key holds days must be
  checked against every other key that holds one (`mail.one_fact` against `plans.web_then_mail` here).
- **The `test` split has three families a skill**, twelve questions a world; ten of a skill take four worlds.
- **Take seeds above 1201 for results.** The ledger has the one line of plan 5.
