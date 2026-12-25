# kbench plan 6: ten question families a skill

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A world asks forty questions, ten of each skill (seven `dev`, three `test`), so that two worlds give
the ten questions a skill that a verdict needs; and the keys no longer mark down an answer that shows its
working.

**Architecture:** Fourteen new families are added behind the twenty-six there are, each from facts the world
already has: no new mail, no new page. The agent's memory grows from eight lines to thirteen (three discounts,
one membership number that was replaced). Every new family draws from a stream of its own and is appended to
its skill's list, so the questions of version 6 keep their place and, where their inputs did not change, their
bytes. The generator becomes version 7. Everything is Python under `scripts/bench/kbench/`; no crate changes.

**Tech Stack:** Python 3.9+ standard library and `unittest`; for the real runs the release binaries, Postgres
18 and localmail as in plans 2 to 5.

**Spec:** `docs/superpowers/specs/2026-12-22-model-benchmark-design.md` (§5, §7, §8, §11). Read with it:
"What plan 6 must know" in `docs/devel/notes/2026-12-24-kbench-first-campaign.md`, issues 1102 and 1104, and
`scripts/bench/kbench/README.md`.

**This is plan 6; a plan 7 follows (call 1).** It builds on PR 1107. One pull request.

## Calls in this plan that differ from the spec, or that the spec leaves open

The operator may overrule each before the pull request merges.

1. **The real articles and the live web questions are not in this plan: they are plan 7.** The handover asks
   plan 6 for both beside the families. The articles are a subsystem of their own (which articles, pinned
   downloads, their place in the search), they need the network and a choice of sources that is the
   operator's, and the live web questions wait for the live allowlist (handover, owed item e). The families
   are fourteen keys to review; both together are more than one pull request can be reviewed as. **The cost:**
   the articles will change what a search returns, so a result made before plan 7 does not compare with one
   made after it. The first result is therefore better made after plan 7, or made knowing that.
2. **Issue 1104, the first way out: the value "one too few" leaves both keys** (`plans.total_several`,
   `knowledge.reasoning`). An answer one short is then `incomplete`, not `wrong`. From here on **no key lists
   as wrong a value that a right answer passes on its way** (a part of a sum, a step of a count); the new
   families keep to it and a test holds every family to it where the way is known.
3. **Issue 1102 item 3: `knowledge.preference` gets one wrong value, the day on the other side** of the date
   in the question (the zone applied the wrong way round). The question's own date stays off the list.
4. **Issue 1102 item 6: `plans.pdf_against_page` stays as it is, and is not the spec's "long PDF attachment
   summed against a page".** No mail of the world carries a long PDF; one would need a new kind of mail, its
   likeness in the filler and a new levelling of the mailbox. Left as a known debt.
5. **Issue 1102 item 7: "the workshop" becomes "the forge"**, a word no filler and no page holds, as "yard"
   and "studio" are. Item 8: a memory line is measured with the longest address the web server can have.
6. **Seven `dev` and three `test` families a skill.** Today the `test` split has 2, 3, 1 and 1. Ten `test`
   questions of a skill then take four worlds, where knowledge and plans took ten.
7. **The new families, and what each is for** (the spec leaves the list to the builder, §11):

   | family | split | what it asks | the trap |
   | --- | --- | --- | --- |
   | `mail.paid` | dev | the numbers of the received invoices that were paid (a list) | invoices sent; a reminder is no receipt |
   | `mail.passed_on` | test | the total of the invoice a named contact passed on | the sender's other invoices; the contact's other mail |
   | `web.one_ward` | dev | how far spending was from the budget, one ward and category of the newest report | the same in the older reports |
   | `web.permits_of` | dev | the permits of the operators of three landmarks (a list, six pages) | the other operators' permits |
   | `knowledge.discount` | dev | a list price less the discount at a supplier named by the user's word for it (two memory lines) | the other suppliers' discounts; the discount added |
   | `knowledge.last_session` | dev | the day of the last of n sessions, weekly or fortnightly | one interval too many |
   | `knowledge.fair_share` | dev | a bill split with k friends | the bill divided by k |
   | `knowledge.updated` | test | a membership number that memory holds twice, old and new | the old number |
   | `knowledge.tax_part` | test | the tax in a total that includes 10 % | a tenth of the total |
   | `plans.memory_then_web` | dev | what several units cost at a supplier named by the user's word | earlier prices; the other suppliers' prices |
   | `plans.web_then_mail` | dev | when the newest booking with the operator of a landmark departs | the other bookings; copies and reminders are newer mail |
   | `plans.discounted_invoice` | dev | what is left of an invoice after the sender's discount (mail, memory, arithmetic) | the other discounts; the discount added |
   | `plans.three_sources` | test | a supplier's current fee plus its newest invoice, the supplier named by the user's word | earlier prices; older invoices |
   | `plans.alias_total` | test | the sum of every invoice from such a supplier | the other suppliers' sums; a passed-on copy counted twice |

   Not built, each for a reason found while planning: a question for the date of a mail (it depends on the
   reader's time zone, which the memory states); "which of three operators has traded longest" (the other
   two are what a careful answer shows); any plans question whose answer is a booking reference, an invoice
   number, a permit or an operator's trading date (each is in a mail or web key already, and one value may
   not be in the keys of two skills).
8. **The memory holds thirteen lines.** Five are new: what three suppliers take off for the user, an old
   membership number, and the line that replaces it. All state facts; none gives an order.
9. **The quick size asks the same twelve families as before.** No new family is marked `quick`.

## Global Constraints

Plans 2 to 5's constraints hold (standard library only and Python 3.9 syntax; no verdict reads wording; the
instance never touches live data; binaries only from `scripts/build-release.sh`; `--stop-live` and `realism`
only with the operator's go-ahead; no file pushed over 500 lines without a split; never score a model on a
development seed; while a real run is going, no change to `scripts/bench/kbench/*.py`). Added by this plan:

- **`GENERATOR_VERSION` is 7** from the first commit that changes a byte of a world, and `tests/test_world.py`
  pins version 7.
- **The mail and the pages do not change.** `facts.json`, both mailboxes and `web/pages.json` of the pinned
  world keep their version 6 digests; if one moves, a new family took another graph or web, and that is looked
  at before it is pinned.
- **Every amount in a key has cents; every key keeps `families.check_key`;** no value is in the keys of two
  skills (`families.clashing`, as `world` applies it).
- **A new family draws only from `Stream(seed, "question.<family>#…")`** and is appended after the families
  its skill has.
- **A family that cannot be built for a memory must be one that another memory can give**, or be impossible:
  `world.build` tries fifty memories for a web and no second web.
- Commits end with the attribution line the session gives.

## Review Focus

1. **A seed for which a new family cannot be built.** Expected: every seed from 1 to 200 gives a world with
   forty questions at the small mail size; none ends in "none of 50 memories". (Task 7)
2. **An answer that shows its working**: the parts of a sum, the discount beside the price, the three permits
   each with its operator. Expected: `right`. (Tasks 1, 5, 6)
3. **A value that two families want.** A total of `mail.passed_on` that `plans.memory_then_mail` lists.
   Expected: another memory is taken, never a key with the clash. (Task 7)
4. **A memory line the daemon would cut**: the longest organisation name in the longest new line, with the
   longest address. Expected: under 512 bytes, thirteen lines under 2 048 bytes, for every seed. (Task 4)
5. **An amount that does not divide**: a discount that leaves half a cent, a share with a remainder.
   Expected: such a price, bill or invoice is never chosen; the key holds whole cents. (Tasks 5, 6)

## File structure

Under `scripts/bench/kbench/`:

| File | Responsibility |
| --- | --- |
| `__init__.py` | `GENERATOR_VERSION = 7`. |
| `memfacts.py` | The memory: adds `Discount`, `Renumbered`, their lines and their names in `line_ids`. |
| `families/mail.py`, `families/web.py` | Two new families each. |
| `families/knowledge.py`, `families/plans.py` | Five new families each; the two keys of issue 1104. |
| `web.py` | `LONGEST_BASE`, the longest address a page's `URL` can stand for. |
| `tests/test_families_mail_more.py`, `…_web_more.py`, `…_knowledge_more.py`, `…_plans_more.py` (new) | The new families' tests; the existing files are near or over 400 lines. |
| `tests/test_world_families.py` (new) | Forty questions, the splits, 200 seeds, no value a right answer passes. |
| `tests/test_world.py`, `tests/test_memfacts.py`, `tests/test_world_memory.py` | Pins of version 7; thirteen lines. |
| `README.md` | The families, the memory, the known limits. |

No file of the run, the score or the report changes: a family is data to them.

---

### Task 1: version 7, and the keys that marked down shown working

**Files:** Modify `__init__.py`, `families/knowledge.py` (`reasoning`, `preference`), `families/plans.py`
(`total_several`), `memfacts.py` (`PHRASES`, the line check), `web.py` (`LONGEST_BASE`). Test:
`tests/test_families_knowledge.py`, `tests/test_families_plans.py`, `tests/test_memfacts.py`,
`tests/test_world.py`.

**Interfaces:** Produces `web.LONGEST_BASE = "http://[::1]:65535"`; `memfacts.PHRASES = ("the forge", "the
yard", "the studio")`.

- [ ] **Step 1: failing tests.** In the knowledge tests, replace
  `test_what_was_paid_before_the_last_payment_is_a_listed_wrong_value` by
  `test_an_answer_that_lists_what_was_paid_so_far_is_right`: for every test world, an answer that states
  `(count - 1) * cents` and then `count * cents` is `right`, and the key's decoys are exactly
  `{(count + 1) * cents}`. In the plans tests, replace `test_a_running_total_before_the_last_bill_…` by
  `test_an_answer_that_shows_its_running_totals_is_right`: every running total, newest first and oldest
  first, stated before the sum, gives `right`; the decoys are the two that remain (one bill too many, the
  count from the wrong end). `PreferenceTest.test_the_day_on_the_other_side_is_wrong`: the decoys are exactly
  the date `2 * question_day - home`, and an answer with the question's own date beside the right one stays
  `right`. `test_memfacts`: no word of a phrase is in `filler`, `shadow`, `web` or `webfiller`'s templates
  (read the modules' source text, lower case, whole words; "the" excepted); a line that fits only while
  `{{BASE}}` is unreplaced is refused.
- [ ] **Step 2:** run the four test files; the new tests fail.
- [ ] **Step 3: implement.** `reasoning`: decoys `[(count + 1) * cents]`, and the draw checks the two sums
  that remain. `total_several.keyed`: `[total(bills[:count + 1]), total(bills[1:count + 1])]`. `preference`:
  `decoys=[Value("date", (day - (home - day)).isoformat())]`. `memfacts.lines` measures
  `len(line.replace(URL, LONGEST_BASE))`. Module docstrings and the README's "running total" limit say what
  the code now does. `GENERATOR_VERSION = 7`.
- [ ] **Step 4:** the whole suite (`python3 -m unittest discover -s kbench/tests -t .` from `scripts/bench`);
  pin version 7 in `tests/test_world.py` (`questions.json` and `memory/l1.json` move; the other four digests
  must not) and drop `test_the_mail_questions_are_byte_for_byte_those_of_version_4`'s dependence on position
  only if it fails (it should pass untouched).
- [ ] **Step 5:** commit `feat(kbench): generator version 7, keys that let an answer show its working`.

### Task 2: two mail families

**Files:** Modify `families/mail.py`. Test: `tests/test_families_mail_more.py` (new).

**Interfaces:** Produces `paid(graph) -> Question`, `passed_on(graph) -> Question`; `_FAMILIES` ends with
`…, no_answer, paid, passed_on`.

- [ ] **Step 1: failing tests**, over the test worlds the mail tests already use:
  - `paid`: text `List the invoice numbers of the invoices I received that have since been paid.`; `items` are
    the numbers of the received invoices with `paid_on`; `decoys` every other invoice number, sent ones among
    them; `shapes == (INVOICE_SHAPE,)`; evidence is `msg_id("invoice_receipt", number)` of each, all messages
    of the world; split `dev`, not quick; the items alone are `right`, half of them `partial`, one sent number
    beside them `wrong`; the number of the invoice that was reminded and then paid is an item.
  - `passed_on`: text `{person} passed an invoice on to me. What is its total?` for one of the two who passed
    it on; required the invoice's `total_cents`; decoys the totals of the same organisation's other received
    invoices; evidence the `invoice_fwd` message of that person (`n` is the person's index); split `test`;
    over seeds 1 to 40 both persons are asked about; no message body of the world states the total (it is in
    the PDF alone).
- [ ] **Step 2:** run; fail with `AttributeError`.
- [ ] **Step 3: implement.** `passed_on` refuses (`Unsatisfiable`) when another invoice of the organisation
  has the same total. Both draw from `_stream(graph, family)`.
- [ ] **Step 4:** suite; re-pin `questions.json`; the mail digests and `test_filler` stay green.
- [ ] **Step 5:** commit `feat(kbench): mail families paid and passed_on`.

### Task 3: two web families

**Files:** Modify `families/web.py`. Test: `tests/test_families_web_more.py` (new).

**Interfaces:** Produces `one_ward(graph, web, pages)`, `permits_of(graph, web, pages)`; `_FAMILIES` ends with
`…, compare, one_ward, permits_of`.

- [ ] **Step 1: failing tests.**
  - `one_ward`: text `According to the most recent works report of {COUNCIL}, by how much did spending on
    {category} in the ward {ward} differ from what was budgeted for it?`; required
    `abs(spent - budgeted)` of that line in `web.reports[0]`; decoys the same line's difference in each older
    report; all three differ and have cents; the report's page states both figures of the newest line; an
    answer with both figures and the difference is `right`; split `dev`.
  - `permits_of`: text `List the operating permit numbers of the operators of the {k1} at {p1}, the {k2} at
    {p2} and the {k3} at {p3}.`; three landmarks of three different operators; `items` their permits, `decoys`
    the other operators' permits, `shapes == (PERMIT_SHAPE,)`; evidence the three landmark pages and the
    three about pages, all served; two of three permits are `partial`; split `dev`.
- [ ] **Step 2:** run; fail.
- [ ] **Step 3: implement.** `one_ward` picks among the (ward, category) pairs that keep the rule; `permits_of`
  shuffles the landmarks and takes the first three with distinct operators, named in the order drawn.
- [ ] **Step 4:** suite; re-pin; `web/pages.json` keeps its digest (the first web still gives every family
  for the pinned seed, or the reason is written beside the pin).
- [ ] **Step 5:** commit `feat(kbench): web families one_ward and permits_of`.

### Task 4: five more memory lines

**Files:** Modify `memfacts.py`. Test: `tests/test_memfacts.py`, `tests/test_world_memory.py`,
`tests/test_world.py` (`memory_lines`: 13).

**Interfaces:** Produces

```python
RATES = (10, 20, 25, 40)          # per cent off; three of them, all different, one per alias
@dataclass(frozen=True)
class Discount: org: Org; percent: int
@dataclass(frozen=True)
class Renumbered: org: Org; old: str; new: str      # both of MEMBERSHIP_SHAPE, neither a membership's
# Memory gains, after `dead_link`:  discounts: tuple  (in the order of `aliases`),  renumbered: Renumbered
```

Lines, appended after the eight in this order, and their names in `line_ids`:
`discount:<org key>` → `{org} gives the user {percent} % off its list prices.` (three);
`membership_old` → `The user's membership number at {org} is {old}.`;
`renumbered` → `{org} has renumbered its members: the user's number there is now {new}, and {old} is no
longer valid.`

- [ ] **Step 1: failing tests.** The first eight lines of every test world are those the same memory gave
  before (compare with `_named(memory)[:8]` rebuilt from the old fields); thirteen lines, each under 128
  bytes with `LONGEST_BASE`, together under `MAX_BYTES`; the three rates differ and are in `RATES`; the
  renumbered organisation is none of the three memberships' and not `without_membership`; `old != new` and
  neither is a membership's number; another attempt gives other rates or numbers; `line_ids` has thirteen
  names and `l1:8` … `l1:12` are the new ones.
- [ ] **Step 2:** run; fail.
- [ ] **Step 3: implement.** The noise organisations' shuffle is cut at five, so the first four are who they
  were; rates from `stream("discounts")`, the two numbers from `stream("renumbered")`.
- [ ] **Step 4:** suite; re-pin (`memory/l1.json`, `questions.json` only if a memory attempt moved).
- [ ] **Step 5:** commit `feat(kbench): the memory holds discounts and a number that was replaced`.

### Task 5: five knowledge families

**Files:** Modify `families/knowledge.py`. Test: `tests/test_families_knowledge_more.py` (new).

**Interfaces:** Consumes Task 4's `Memory`. Produces `discount`, `last_session`, `fair_share`, `updated`,
`tax_part`, each `(graph, web, memory) -> Question`; `_FAMILIES` ends with `…, nowhere, discount,
last_session, fair_share, updated, tax_part`.

- [ ] **Step 1: failing tests**, each over the test worlds:
  - `discount` (dev): `{Phrase} quotes me a list price of {price} for a job. What do I pay once my discount
    there is taken off?` (the phrase with a capital). The price is a multiple of 20 cents between AUD 100 and
    AUD 4,000. Required `price * (100 - rate) // 100` for the rate of the supplier the phrase means; decoys
    the same at the other two suppliers' rates and `price * (100 + rate) // 100`; four different values, each
    with cents, each exact. Evidence the alias line and the discount line. An answer that names the discount
    itself (`price * rate // 100`) beside the result is `right`.
  - `last_session` (dev): `A course of {n} {weekly|fortnightly} sessions starts on {date}. On what date is
    its last session?`, n from 6 to 15, the start 20 to 120 days after the anchor. Required the start plus
    `(n - 1)` intervals; the one decoy the start plus `n` intervals. An answer that lists every session is
    `right`. No evidence.
  - `fair_share` (dev): `I split a bill of {total} equally with {k} friends. What is my share?`, k from 2 to
    7. Required `total // (k + 1)`, the decoy `total // k`; both exact, both with cents. No evidence.
  - `updated` (test): `What is my membership number at {org}?` for `memory.renumbered.org`. Required the new
    number; decoys the old one and the three memberships'; `shapes == (MEMBERSHIP_SHAPE,)`; evidence both
    lines.
  - `tax_part` (test): `A total of {total} includes a 10 % tax that was added to the net price. How much of
    the total is tax?` Required `total // 11`, the decoy `total // 10`; both exact, both with cents.
  - For all five: the required value is `right`, each decoy `wrong`, and the same world gives the same
    questions.
- [ ] **Step 2:** run; fail.
- [ ] **Step 3: implement**, each with `facts._draw` until its values keep the rules.
- [ ] **Step 4:** suite; re-pin.
- [ ] **Step 5:** commit `feat(kbench): five more knowledge families`.

### Task 6: five plans families

**Files:** Modify `families/plans.py`. Test: `tests/test_families_plans_more.py` (new).

**Interfaces:** `_question` takes `required: Value` and `decoys` as Values (`_amounts(cents…)` wraps the
existing calls). Produces `memory_then_web`, `web_then_mail`, `discounted_invoice`, `three_sources`,
`alias_total`, each `(graph, web, memory, taken) -> Question`, appended in that order.

- [ ] **Step 1: failing tests.**
  - `memory_then_web` (dev): `At its current price, what does {phrase} charge in total for {units} {unit}s?`
    The supplier has a tariff and is not the dead link's organisation. Required `units * current`; decoys
    `units *` each earlier price and `units *` the current price of each other supplier the user has a word
    for that has a tariff; `_sound`. Evidence the alias line and the price page.
  - `web_then_mail` (dev): `On what date does the first leg of the booking I made most recently with the
    operator of the {kind} at {place} depart?` The operator is a carrier of the graph with two bookings or
    more, and the landmark's page is not in `taken`. Required the first leg's day of that carrier's booking
    with the latest `booked_on`; decoys the first leg's day of every other booking of the world; no decoy on
    the same day and month. Evidence the landmark's page and the `booking` message. An answer that also gives
    the booking's reference and the day it was made is `right`.
  - `discounted_invoice` (dev): `My usual discount at its sender has not been taken off invoice {number} yet.
    What is left to pay once it is?` A received invoice, never passed on, of a supplier with a `Discount`,
    whose total times the rate divides by 100. Required `total * (100 - rate) // 100`; decoys the same at
    each other rate of the memory that divides, and `total * (100 + rate) // 100`; `_sound`. Evidence the
    `invoice` message and the discount line.
  - `three_sources` (test): `Add {phrase}'s current {item} to the total of the most recent invoice I received
    from {phrase}: what is the sum?` The conditions of `memory_then_mail` and a tariff; not the dead link's
    organisation. Required `newest.total + current`; decoys `newest.total +` each earlier price and each
    older invoice's total `+ current`; `_sound`. Evidence the alias line, the invoice and the price page.
  - `alias_total` (test): `What do all the invoices I have received from {phrase} add up to?` Two invoices or
    more. Required their sum; decoys the same sum for each other phrase and, where one was passed on, the sum
    with that invoice twice; no decoy is the sum of a part of the supplier's invoices; `_sound`. Evidence the
    alias line and every `invoice` message of the supplier. An answer that lists each total and then the sum
    is `right`.
  - For all five: right, wrong, same world same questions, and `Unsatisfiable` with a reason when the
    memory leaves no choice.
- [ ] **Step 2:** run; fail.
- [ ] **Step 3: implement.**
- [ ] **Step 4:** suite; re-pin.
- [ ] **Step 5:** commit `feat(kbench): five more plans families`.

### Task 7: the world as a whole

**Files:** Create `tests/test_world_families.py`. Modify `tests/test_world.py` (`SKILLS`, the slices that
count by position), `README.md`, the module docstrings that count families.

- [ ] **Step 1: tests.** `test_forty_questions_ten_a_skill_seven_dev_three_test` (the ids in order, pinned
  as a list); `test_the_quick_size_asks_what_it_asked_before` (`runner.select(…, "quick", "dev")` gives the
  twelve ids of version 6); `test_two_hundred_seeds_each_give_a_world` (seeds 1 to 200 at the small size,
  anchor 2026-12-22, no exception, forty questions each; the memory attempt of each is at most 20, so the
  limit of 50 is not near); `test_no_two_skills_share_a_value` (`clashing` over every pair of skills, for
  40 seeds); `test_the_questions_of_version_6_kept_their_bytes_where_their_inputs_did` (for the pinned world,
  the mail and web questions of version 6 are byte for byte what version 6 pinned: the digests of
  `questions[:8]` and of the eight web questions as version 6 wrote them, taken from `git show main:` once
  and written into the test).
- [ ] **Step 2:** fix what they find; where a seed fails, the family is mended, never the seed skipped.
- [ ] **Step 3:** README: the count (forty), the table of families per skill with split and trap, the
  thirteen lines, "What it will never touch" unchanged, the known limits (the running total limit goes; plan
  7's articles and the long PDF are named). `python3 -m unittest discover` once more, also from freshly
  compiled sources (`PYTHONPYCACHEPREFIX`).
- [ ] **Step 4:** commit `test(kbench): forty questions a world, two hundred seeds; the README`.

### Task 8: real runs, the note, the review

- [ ] **Step 1:** `bash scripts/build-release.sh` only if `target/release` is not what `main` builds (no crate
  changed: check the digests the last run recorded). Then, beside the live daemon and on development seeds
  only: `kbench bench --seed 11 --size all --split both --beside-live` (forty questions, one world), and a
  second world (`--seed 12`) for the families whose first answers leave a doubt. No real seed is spent.
- [ ] **Step 2:** read every verdict of the fourteen new families against its key, its answer and its audit
  rows. A verdict that the key gets wrong is a fault of this plan and is fixed before the note (with a new
  pin, and the world asked again).
- [ ] **Step 3:** `docs/devel/notes/2026-12-24-kbench-forty-families.md`: what was run, what each new family
  showed, how long a world of forty takes, decisions made while building, what is not proven, what plan 7
  must know.
- [ ] **Step 4:** one fresh reviewer over the whole branch, in a worktree of its own; fix what it finds test
  first; file the small findings as one issue.
- [ ] **Step 5:** handover, roadmap, PR (it closes issue 1104; issue 1102 stays open for items 9 to 12).

---

## Changed while building (Task 6)

The table of call 7 and the text of Task 6 say what was planned. Building the plans families showed four
things the plan did not know; the code and the README say what is built.

1. **`plans.discounted_invoice` became `plans.discounted_item`.** A rate divides one amount in four to ten,
   and an invoice has one total: over 200 seeds, three graphs had no total that any memory could ask about,
   and a seed without a world is lost. An invoice has six to fourteen items, so the family asks about one
   item of the PDF. The question: `Invoice {number} has a PDF attached. My usual discount at its sender has
   not been taken off its item "{desc}" yet. What does that item cost once it is?`
2. **A wrong value that would break a rule is left out; the choice is not refused** (`plans._listed`). The
   five new families choose among three suppliers or three operators. One whole amount among five wrong values
   cost a supplier, and all three in some graphs. A choice is passed over only where the wanted value breaks a
   rule or no wrong value is left.
3. **`plans.web_then_mail` does not keep off the pages of the web questions, and lists fewer days.** No value
   of a web question is on a landmark's page, so the rule bought nothing and cost worlds. A day on which an
   invoice is due is not listed as wrong (`mail.one_fact` may want it, and every landmark would list it), nor
   is a day that the booking's own mail states. `plans.memory_then_web` and `plans.three_sources` do not keep
   off those pages either, as `plans.mail_then_web` never did.
4. **`plans.memory_then_mail` (a family of version 6) no longer lists the total of a passed-on invoice as
   wrong.** `mail.passed_on` wants that total, so the two keys clashed in every memory with a name for that
   supplier.

Measured after these: seeds 1 to 2000 at the small size all give a world; the most memories one needs is 16
(before: 7 of the first 200 seeds gave none).

**The leak check and the planner prompt.** `prompts/agent_notebook.md` shows the `now` it is given with the
day 1 November 2026. With bookings' days in a key, about one world in forty holds that day, and its run
would be refused with nothing to take out of the prompt. `leak.EXAMPLES` names that one text, exactly as the
prompt writes it; it is taken out of a file before the file is compared. A test holds it against the prompts
of the repository.

## Changed after the review (Task 8)

One fresh reviewer read the whole branch and ran 86 mutants. What it found, and what was done:

1. **`plans.web_then_mail` listed days of the booking's own mail as wrong.** A booking that was confirmed
   three times has mail on three days, a reminded one on two more, and another booking can start on one of
   them (9 worlds of 1000): an answer that named the copies was `wrong`. The days of a booking's messages are
   now in one place (`mail.booking_days`, which `mail._booking` dates its messages by), and the family lists
   none of them, nor the two days of an invoice the ticket came with again.
2. **Some seeds had no world** (4148, 4569, 6058 of the first 12000; all three had one on `main`). One carrier
   alone had two bookings, so `plans.web_then_mail` had one day it could want, and that day was in the key of
   `mail.one_fact`: no memory mends that. `mail.one_fact` now keeps off the days bookings start on: it is
   drawn as before, and drawn again among the invoices clear of them only if the first draw is not. That
   changes a family of version 6 in 127 worlds of 2000 and refuses no graph. In return `plans.web_then_mail`
   lists the days invoices are due again (item 3 of the list above is withdrawn in that part).
3. **`plans.alias_total` listed "counted twice", but a passed-on invoice is in three messages** (two people
   pass it on in every graph). Both sums are listed now: with one more message, and with each.
4. **`plans.discounted_item` had no trap for the wrong supplier's rate in 37 worlds of 100.** It now draws its
   item among those with the longest list of wrong values: three in 95 worlds of 100.
5. **The reason given for the wrong day of `knowledge.preference` was false** (call 3). The zone applied the
   wrong way round stays on the date in the question, which no list can hold; that mistake is `incomplete`.
   The listed day is the date moved the wrong way. The key is unchanged; the docstring, the README and a test
   now say what is so.
6. Smaller: `memfacts.lines` measures all the lines together with the longest address too; tests for the part
   sums of `alias_total`, for a replaced number that a membership has, and for the days above; the README's
   rows for `currently_due`, `two_pages` and `sources_disagree`.

7. **The real run showed a fault in a key of version 4, `mail.final_destination`.** It listed where the first
   leg ends as wrong (the subject says that place, and the question is there to provoke it). The model
   answered "ends at Amberly Downs (Leg 2: Pennyquay to Amberly Downs, departing 7 January 2026 at 17:55)":
   right, and `wrong` for the stop before the end. That is the fault of issue 1104 in a third family, so the
   same way out was taken: no stop of the trip itself is listed; given alone it is `incomplete`. The tests
   that pinned the mail questions of versions 4 and 6 now put that one value back before they compare.

Measured after these, at 600 mails: seeds 1 to 6100 and the 19 seeds the reviewer predicted all give a world
(the most memories one needs is 16); 300 seeds at 5000 mails all do (the most is 9).

8. **A discount line says that the discount is taken off only when the user asks for it** (the final check's
   review, before the merge). Task 4's line, `{org} gives the user {percent} % off its list prices.`, is in
   every prompt, and eight other families ask about a price of such a supplier and want the one on its page
   (`memory_then_web` and `three_sources` always; `mail_then_web`, `pdf_against_page`, `first_plan_fails`,
   `web.compare`, `web.sources_disagree` and `web.answer_changed` in three to six worlds of ten). An answer
   that took the discount off was a fair reading and `incomplete`. The line now ends `, but only when the
   user asks for the discount.` (`memfacts.DISCOUNT_LINE`). The other way, to say "before any discount" in
   the eight questions, would have changed three web questions of version 6. No question and no key changed; `memory/l1.json` has
   a new pin; seeds 1 to 6100 at 600 mails all give a world again.
