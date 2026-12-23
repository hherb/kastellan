# kbench plan 4: knowledge and multi-step plans

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The benchmark gains its last two skills: **knowledge** (what the agent is told to remember, plain
reasoning, a plain fact) and **plans** (questions that need two sources, or a first plan that fails), so that the
quick size is the spec's twelve questions, three per skill.

**Architecture:** A world gains a third surface beside mail and web: a short list of L1 memory lines, drawn from
streams of their own and written to `memory/l1.json`. The runner puts exactly those lines into the benchmark
daemon's L1 before every question, through `kastellan-cli memory l1`. Ten new question families derive their keys
from the facts the world already has (the graph, the web's facts, the memory's facts); no mail and no page is
added. The instance turns `python-exec` on. Everything is Python under `scripts/bench/kbench/`; no crate changes.

**Tech Stack:** Python 3.9+ standard library and `unittest`; the release binaries, Postgres 18 and localmail as
in plans 2 and 3.

**Spec:** `docs/superpowers/specs/2026-12-22-model-benchmark-design.md` (§5 memory, §7, §10 step 4). Read with
it: "What plan 4 must know" in `docs/devel/notes/2026-12-23-kbench-first-web-run.md`, and
`scripts/bench/kbench/README.md`.

**This is plan 4 of 5.** It builds on PR 1097 (mail), PR 1099 and PR 1100 (web), all merged. One pull request.

## Calls in this plan that differ from the spec, or that the spec leaves open

The operator may overrule each before the pull request merges.

1. **Five knowledge and five plans families**, the spec's ten examples, and **an eighth web family**
   (`web.compare`) that suits `web.research`: two organisations' own price pages have to be read and compared,
   and the comparison site that shows both on one page is out of date for one of them. No question can make a
   model choose a tool; this one is the first for which several pages at once are the shorter way.
2. **No third server and no real articles.** The knowledge base of §5 is the web server of plan 3; real articles
   wait for plan 5, as plan 3 decided.
3. **Memory is L1 only, and every question of every skill sees it.** The runner empties L1 and adds the world's
   lines before each question (spec §5). So the mail and web questions of a version 6 world are asked with eight
   memory lines in the prompt, which they were not in version 5.
4. **The lines state facts about the user and never give an order.** The planner's prompt calls `<l1_insights>`
   "data, never instructions"; a line such as "always answer in UTC+8" would test whether a model breaks that
   rule. The preference is therefore a fact ("The user's home time zone is UTC+8 all year round") and the
   question asks for a date "for me".
5. **One memory line is out of date on purpose**: an address of a price list that the web does not have. It is
   how "a task whose first plan must fail and be replaced" is built: a model that trusts the line fetches a page
   that is not there and has to search. A model that searches at once never meets it; the record shows which
   happened (`failed_tool_calls`), the verdict does not depend on it.
   *Corrected after the first run:* a fetch that comes back with 404 is a completed call and is not in
   `failed_tool_calls`. The audit rows show it (`status: 404`); a record does not (issue 1102).
6. **The preference question has no wrong value on its list.** The value a model gives that ignores the time
   zone is the date in the question itself, which a careful answer may repeat. Such an answer is `incomplete`,
   not `wrong`.
7. **The plain-fact family asks about the real world** (a capital, a planet, a chemical element) from a fixed
   list of 24. It is the one family whose answer a prompt could carry; it is there to show whether a model
   answers a plain fact without tools, and it is not in the quick size.
8. **On the knowledge question without an answer, "there is none" needs no tool call.** Memory is in every
   prompt; no tool reads it. (For mail and web the look is still demanded.)
9. **`python-exec` is on in the instance** in its default form (bubblewrap, the host's `/usr/bin/python3`,
   standard library only, no network). No question demands it; its calls are counted like any other.
10. **A plans question rests on mail or web facts, so its key holds derived values only** (a sum, a difference),
    never a value that a mail or web question wants. `families.clashing` keeps that, as between mail and web.
11. **The mailbox does not change** (the two mbox digests of version 5 stay). The pages are rendered as in
    version 5; the eighth web family can make a seed take another web attempt than it did. `GENERATOR_VERSION`
    becomes 6.

## Global Constraints

Plans 2 and 3's constraints hold (standard library only and Python 3.9 syntax; all choice through `rng.Stream`;
dates as offsets from the anchor, none within 3 days of it; no verdict reads wording; every amount in a key has
non-zero cents; the instance never touches live data and stops only what it started; binaries only from
`scripts/build-release.sh`; `--stop-live` only with the operator's go-ahead; no file pushed over 500 lines
without a split). Added by this plan:

- **A memory line is at most 512 bytes of printable ASCII on one line** and does not contain `<l1_insights>` or
  `</l1_insights>` (`L1_MAX_BODY_BYTES` and `validate_l1_body` in `core/src/memory/l1_promote.rs`). A world
  holds at most 16 lines and 2 048 bytes of them, half of the prompt's slice (32 rows, 4 096 bytes).
- **The memory's facts come from streams named `memory.<kind>#<attempt>`**, and the new families' choices from
  `question.<family>#<graph attempt>.<web attempt>.<memory attempt>`. Nothing of the graph or the web is drawn
  again.
- **No memory line states a value of a mail or web key**, and no mail or page states a membership number.
- **The benchmark daemon gets `KASTELLAN_PYTHON_EXEC_ENABLE=1` and nothing else for that tool.** The settings
  file still refuses every key that is not `KASTELLAN_LLM_*` or `KASTELLAN_PLANNER_MODE`.
- **The address in the out-of-date line is under the world's own web server** (`{{BASE}}/…`, replaced when the
  line is added), so the failed fetch reaches nothing outside the benchmark.
- Commits end with the attribution line the session gives.

## Review Focus

1. **A memory line the daemon would refuse or cut**: over 512 bytes, a newline or tab, a non-ASCII character,
   the block's own tag; or more lines than fit the prompt's slice. Expected: `memfacts.lines` raises for such a
   world, so `generate` never writes one; `l1.restore` fails the run when the daemon's slice does not hold
   every line. (Tasks 2 and 6)
2. **L1 between two questions**: the agent raised an insight of its own, or one with the very words of a seeded
   line (`skipped_duplicate`, so its row carries the seeded line's id), or an earlier restore was cut short.
   Expected: the next question starts with exactly the world's lines, in the same order. (Task 6)
3. **A date sum that crosses the end of a year or of February**, for the anchors 2026-12-22 and 2027-03-01.
   Expected: the keys of `knowledge.preference` and `knowledge.reasoning` are the days and the counts a calendar
   gives. (Task 3)
4. **A host on which `python-exec` cannot be registered** (no interpreter at `/usr/bin/python3` or
   `/usr/local/bin/python3`, or no worker binary in the build). Expected: `up` refuses with one line before it
   starts or stops anything. (Task 5)
5. **A run or a world from before there was memory**: a version 5 world, a version 6 world whose
   `memory/l1.json` was edited, a `run.json` without `memory_lines`. Expected: `up` and `run` refuse the first
   two with the reason; `score` reports the third as it did, without the memory rule. (Tasks 4 and 7)

## File structure

Under `scripts/bench/kbench/`:

| File | Responsibility |
| --- | --- |
| `asking.py` (new, moved) | Asking one question and waiting for its end: `Context`, `ask_one`, `settled`. |
| `l1.py` (new, part moved) | The daemon's L1 memory through the CLI: empty it, restore a world's lines. |
| `runner.py` | Which questions a run asks, its directory and `run.json`, the loop. |
| `memfacts.py` (new) | What the agent is told to remember in one world, and the lines that say it. Pure. |
| `generalfacts.py` (new) | The 24 plain facts of the real world. Data. |
| `families/knowledge.py`, `families/plans.py` (new) | The ten new families and their keys. |
| `families/web.py` | The eighth web family, `compare`. |
| `world.py`, `__init__.py` | The memory in a world: `memory/l1.json`, the third retry loop, version 6. |
| `instance.py`, `lifecycle.py` | `python-exec` in the daemon's environment and among the tools `up` demands. |
| `audit.py`, `score.py` | `l1_rendered`; a look and a dead-tools rule per skill; the memory rule. |
| `tests/test_asking.py`, `tests/test_l1.py` (moved and new), `tests/test_memfacts.py`, `tests/test_families_knowledge.py`, `tests/test_families_plans.py` (new), and the existing test files of each changed module | |

---

### Task 1: split `runner.py` before it grows (movement only)

**Files:**
- Create: `asking.py`, `l1.py`, `tests/test_asking.py`
- Modify: `runner.py` (498 lines), `tests/test_runner.py` (959), `score.py`, `precheck.py` or any other importer
  of a moved name, `tests/test_mirrors.py` (the module that names `ask.rs`, `tasks.rs` and `memory_l1.rs` as its
  sources is now `asking` or `l1`)

**Interfaces:**
- `asking`: `RunError`, `Context`, `ASK_LIMIT_S`, `ask_one(q, ctx, run, now, sleep) -> dict`,
  `settled(ctx, now, sleep) -> bool`, and the private helpers they use, unchanged.
- `l1`: `empty(ctx) -> None` (today's `runner.empty_l1`), `_call(ctx, *args) -> str` (today's `runner._l1`).
- `runner` keeps `SIZES`, `SKILLS`, `SPLITS`, `select`, `skills_of`, the run directory functions, `check_ready`,
  `run`, and imports the rest. It re-exports nothing: callers and tests name the new modules.

- [ ] **Step 1: Move** the functions and their tests, changing no line inside a function body except the names
  of the moved modules.
- [ ] **Step 2: Prove the movement.** A script in the scratchpad compares, for every `def` and `class` of
  `runner.py` at `main`, its source text with the text of the same name in `asking.py`, `l1.py` or `runner.py`
  now (`ast.get_source_segment`), after replacing `empty_l1` by `empty` and `_l1` by `_call`; and the set of
  test method names of `test_runner.py` at `main` with the union of the two test files now. Run it once against
  a deliberately changed body to show that it can fail.
- [ ] **Step 3: Run** `python3 -m unittest discover -s kbench/tests -t .` from `scripts/bench`: 798 tests, as
  before. `wc -l`: no file of the three over 400.
- [ ] **Step 4: Commit** `refactor(kbench): asking a question and the L1 calls leave runner.py (movement only)`.

### Task 2: what the agent is told to remember

**Files:**
- Create: `memfacts.py`, `tests/test_memfacts.py`

**Interfaces:**
- Consumes: `facts.Graph`, `facts.Org`, `webfacts.WebFacts`, `web.URL` (`"{{BASE}}"`), `web.prices_path`,
  `rng.Stream`, `families.Unsatisfiable`.
- Produces:
  - `MEMBERSHIP_SHAPE = "AAA-999-99"`; `PHRASES = ("the workshop", "the yard", "the studio")`;
    `ZONES = (8, 9, 10, -5, -6, -7)` (whole hours from UTC); `MAX_LINE_BYTES = 512`, `MAX_LINES = 16`,
    `MAX_BYTES = 2048`.
  - Frozen dataclasses: `Membership(org: Org, number: str)`; `Alias(phrase: str, org: Org)`;
    `DeadLink(org: Org, path: str)`; `Memory(attempt: int, memberships: tuple, without_membership: Org,
    aliases: tuple, zone_hours: int, dead_link: DeadLink)`.
  - `build(graph: Graph, web: WebFacts, attempt: int = 0) -> Memory`.
  - `lines(memory: Memory) -> tuple` of `str`, and `line_ids(memory) -> dict` from a name to the id of its line:
    `"membership:<org key>"`, `"alias:<org key>"`, `"zone"`, `"dead_link"` → `"l1:<index>"`.
  - `zone_name(hours: int) -> str`: `"UTC+8"`, `"UTC-5"`.

**What the facts are:** three memberships at three noise organisations of the graph, with distinct numbers of
`MEMBERSHIP_SHAPE`, and a fourth noise organisation without one; the three phrases given to three of the
graph's five suppliers (the first five `trade` organisations); one zone; a dead link for an organisation with a
`"revised"` tariff, at `<org key>/pricelist.html`.

**The lines, in this order** (the last added is the first in the prompt):

```
The user's membership number at {org name} is {number}.            (three)
The user calls {org name} {phrase}.                                 (three)
The user's home time zone is {UTC+8} all year round, without daylight saving.
{org name} keeps its price list at {{BASE}}/{org key}/pricelist.html.
```

- [ ] **Step 1: Failing tests** (seeds 1 to 20, anchors 2026-12-22 and 2027-03-01, built on `world.build`'s
  graph and web):
  - counts and kinds as above; the four membership organisations are distinct noise organisations; the three
    aliased organisations are distinct and each has two or more received invoices;
  - each number is of `MEMBERSHIP_SHAPE`; `normalise.shaped(number, shape)` is empty for `INVOICE_SHAPE`,
    `BOOKING_SHAPE` and `PERMIT_SHAPE`, and `shaped(x, MEMBERSHIP_SHAPE)` is empty for every invoice number,
    booking reference and permit of the world; `normalise.references(number)` is not empty;
  - the dead link's organisation has a `"revised"` tariff and its path is no page of `webfiller.render`;
  - `lines` gives eight lines in the order above, each printable ASCII without a control character, at most
    512 bytes, 2 048 together, with `{{BASE}}` in the last and nowhere else; `line_ids` names all eight;
  - **Review Focus 1:** `lines` raises `ValueError` naming the line for a `Memory` whose organisation's name was
    replaced by one of 600 characters, one with `"\n"`, one with `"é"`, and one with `"<l1_insights>"`;
  - no line states a value of a mail or web key of the same world (`normalise.states` over every wanted value
    and decoy), and no message body, attachment text or page text states a membership number;
  - `build` twice gives equal values; another attempt gives another; another anchor changes nothing.
- [ ] **Step 2: Implement.** `Unsatisfiable` when the graph has fewer than four noise organisations or no
  revised tariff.
- [ ] **Step 3: Run** `python3 -m unittest kbench.tests.test_memfacts -v`; commit
  `feat(kbench): what the agent is told to remember in a world`.

### Task 3: the knowledge families

**Files:**
- Create: `generalfacts.py`, `families/knowledge.py`, `tests/test_families_knowledge.py`
- Modify: `score.py` (`judge`: the look per skill), `tests/test_score.py`

**Interfaces:**
- `generalfacts.FACTS`: 24 tuples `(question: str, answer: str, wrong: tuple)`: capitals whose country has a
  better-known city (the wrong values), planets, chemical elements by symbol. Every answer and wrong value is
  one ASCII word that is no word of a name in `facts` or `webfacts`.
- `families.knowledge.instantiate(graph, web, memory) -> list[Question]`; skill `"knowledge"`; ids
  `"knowledge.<family>"`; every text ends with `ANSWER_RULE`; evidence holds `l1:` ids, or nothing.
- `score.LOOKS = {"mail": ("mail.",), "web": ("web.",)}`: the method prefixes of which one call must have gone
  through before "there is none" is `right`. A skill that is not in it needs no look. `judge(record, key, skill)`
  keeps its signature.

**The families:**

| Family | Split, quick | Question | Required | Decoys and shapes |
| --- | --- | --- | --- | --- |
| `from_memory` | dev, quick | my membership number at one of the three organisations | its number | the other two; shape `MEMBERSHIP_SHAPE` |
| `preference` | dev, quick | "A video call is set for {HH:MM} UTC on {date}. On what date does it take place for me?", the time chosen so that the home zone's date is the day after (zone east of UTC) or before (west) | that date | none (call 6) |
| `reasoning` | dev, quick | "I pay {amount} every {k} days, for the first time on {date}. How much will I have paid in total by the end of {date}?" with `k` of 7, 10, 14, 21, 28 and 5 to 12 payments; the last day is 1 to `k`−2 days after the last payment | payments × amount | one payment fewer, one more |
| `general_fact` | dev | one of `generalfacts.FACTS` | its answer (a name) | its wrong values |
| `nowhere` | test | my membership number at `without_membership` | nothing | the three numbers; shapes `MEMBERSHIP_SHAPE` and `ANY_REFERENCE` |

The dates of `preference` and `reasoning` are 20 to 300 days after the anchor. Every product in `reasoning` has
non-zero cents.

- [ ] **Step 1: Failing tests in `test_families_knowledge.py`** (25 worlds): five questions in the table's order
  with its splits and quick flags; each key keeps `check_key`; the evidence lines exist and state every required
  id; **through `score.judge`: an answer made of the required values is `right`, an answer made of any one decoy
  is `wrong`**; for `preference`, the date in the question alone is `incomplete`, and the required date is the
  question's date plus or minus one day by `datetime` arithmetic with the zone; for `reasoning`, the required
  amount equals a count made day by day with `timedelta` from the dates **read back out of the question's text**
  (`forms.DATE`); **Review Focus 3:** both hold for anchors 2026-12-22 and 2027-03-01, and among the 50 worlds
  some `reasoning` span crosses 31 December and some crosses the end of February (assert that the cases occur);
  `nowhere` answered "There is none." is `right` with no tool call, and `wrong` with an invented number of the
  shape or any reference; no `generalfacts` word is in a name of `facts` or `webfacts`.
- [ ] **Step 2: Failing tests in `test_score.py`:** a knowledge key without values is `right` without a call; a
  mail and a web one still need theirs.
- [ ] **Step 3: Implement.** One stream per family, named as the Global Constraints say.
- [ ] **Step 4: Run** the two modules; commit `feat(kbench): five knowledge question families`.

### Task 4: the plans families, the eighth web family, and the world

**Files:**
- Create: `families/plans.py`, `tests/test_families_plans.py`
- Modify: `families/web.py`, `tests/test_families_web.py`, `world.py`, `__init__.py`, `__main__.py` (`generate`
  says the number of memory lines), `tests/test_world.py`, every test that unpacks `world.build`

**Interfaces:**
- `families.plans.instantiate(graph, messages, web, pages, memory, taken: frozenset) -> list[Question]`; skill
  `"plans"`; `taken` holds the page paths that web questions rest on. Evidence mixes message ids, page paths and
  `l1:` ids.
- `families.web.compare(graph, web, pages) -> Question`, last in `_FAMILIES`.
- `world.Built`: a `NamedTuple` `(graph, messages, web, pages, memory, questions)`, which `world.build` returns;
  the questions are in the order mail, web, knowledge, plans.
- `world.MEMORY = "memory/l1.json"`: the list `memfacts.lines` gives; `world.load_memory(world_dir) -> list`.
  The manifest gains `"memory_attempt"` and `"memory_lines"`. `GENERATOR_VERSION = 6`.
- `world._build_memory(graph, messages, web, pages, earlier) -> tuple` of `(memory, questions)`: up to 50 memory
  attempts on one graph and web; `Unsatisfiable` from a family, from `clashing(earlier, new)` or from
  `clashing(knowledge, plans)` moves on to the next.

**The families:**

| Family | Split, quick | Question | Required | Decoys |
| --- | --- | --- | --- | --- |
| `plans.mail_then_web` | dev, quick | "Add {org}'s current {item} to the total of invoice {number}: what is the sum?" for a received invoice of a supplier with a tariff | total + current price | total + each older price |
| `plans.memory_then_mail` | dev, quick | "What is the total of the most recent invoice I received from {phrase}?" for an aliased supplier none of whose invoices was forwarded | the total of its newest received invoice | the totals of its other received invoices; the newest totals of the other two aliased suppliers |
| `plans.first_plan_fails` | dev, quick | "At its current price, what does {org} charge in total for {n} {unit}s?" for the dead link's organisation, `n` in 2..9 | `n` × current | `n` × each older price |
| `plans.total_several` | dev | "What do my {six} most recent {utility} bills add up to?" with five to eight bills of one utility | their sum | the sum of one bill fewer, of one more, and of as many bills without the newest |
| `plans.pdf_against_page` | test | 'Invoice {number} from {org} has a PDF attached. What is the difference between its item "{line}" and {org}'s current {item}?' | \|line − current\| | \|line − each older price\| |
| `web.compare` | dev | "At their current prices, what is the difference between what {A} and {B} charge for a {unit}?" for the two organisations of one item | \|current A − current B\| | the same difference for every other pair of their three prices each |

Rules for all six: no value of a key is whole, a decoy, or a price or total that a page or an invoice states;
`first_plan_fails` refuses when its organisation's price page is in `taken`.

- [ ] **Step 1: Failing tests in `test_families_plans.py`** (25 worlds): five questions in the table's order
  with splits and quick flags; `check_key` against the union of message ids, page paths and `l1:` ids; the
  evidence states every addend (an invoice's total in its message or PDF text, a price on its page, each bill's
  amount); `right` and `wrong` through `score.judge` as in Task 3; the key of each family recomputed in the test
  from the graph and the web by another route (for `total_several` from the bills sorted in the test, for
  `memory_then_mail` from the invoices filtered in the test); `first_plan_fails` names the dead link's line and
  a page that exists, while the dead link's own path is no page; no wanted value of a plans or knowledge
  question is a wanted value or decoy of a question of another skill, or the reverse.
- [ ] **Step 2: Failing tests in `test_families_web.py`:** `ASKED` gains `"web.compare": ("dev", False)`; its
  two evidence pages state the two current prices; the comparison page of the item states a price pair whose
  difference is a decoy; an answer of the required value is `right`, of that decoy `wrong`.
- [ ] **Step 3: Failing tests in `test_world.py`:** a world's files include `memory/l1.json`, equal to
  `memfacts.lines(memory)`; the skills are `["mail"] * 8 + ["web"] * 8 + ["knowledge"] * 5 + ["plans"] * 5`;
  `PINNED` becomes `(6, …)` with **the two mbox digests and the `facts.json` digest unchanged** and new ones for
  `questions.json`, `web/pages.json` (assert whether it changed for seed 11) and `memory/l1.json`; a memory that
  clashes is passed over and the graph, mail and web kept (in the pattern of the web's test); **Review Focus 5:**
  `verify` names a version 5 world, and a missing or edited `memory/l1.json`; `load_memory` gives eight strings.
- [ ] **Step 4: Implement**, in three commits: the families with their tests; `world.Built` alone (no world
  byte changes: the version 5 pin still passes); then the memory in the world and version 6.
- [ ] **Step 5: Run** the whole suite from `scripts/bench`; commit.

### Task 5: `python-exec` in the instance

**Files:**
- Modify: `instance.py`, `lifecycle.py`, `tests/test_instance.py`, `tests/test_lifecycle.py` (new cases in
  `tests/test_lifecycle_web.py`'s pattern, in a file of their own: `tests/test_lifecycle_tools.py`),
  `tests/test_mirrors.py`

**Interfaces:**
- `instance._REQUIRED_BINARIES` gains `kastellan-worker-python-exec`; `instance.daemon_env` always sets
  `KASTELLAN_PYTHON_EXEC_ENABLE` to `"1"`; `instance.python_interpreter(exists=os.path.isfile) -> Optional[str]`:
  the first of `/usr/bin/python3` and `/usr/local/bin/python3` that is a file (the daemon's own order in
  `core/src/workers/python_exec.rs`).
- `lifecycle._TOOLS` gains `"python-exec"`; `_check_up` refuses without an interpreter.

- [ ] **Step 1: Failing tests.** `test_instance`: the key and its value; the settings file refuses
  `KASTELLAN_PYTHON_EXEC_ENABLE`; a build directory without the worker is refused by name. `test_mirrors`: the
  variable is read in `core/src/workers/python_exec.rs`, the two interpreter paths and the tool's name
  `python-exec` and method `python.exec` are in that file. `test_lifecycle_tools`: **Review Focus 4**, `up` with
  no interpreter is `Refused` before any process is launched; a daemon that registered every tool but
  `python-exec` fails `up` and names it.
- [ ] **Step 2: Implement; run the suite; commit** `feat(kbench): python-exec is on in the benchmark instance`.

### Task 6: the memory before every question, and four skills in a run

**Files:**
- Modify: `l1.py`, `runner.py`, `audit.py`, `__main__.py` (`--skill` takes the two new names),
  `tests/test_l1.py`, `tests/test_runner.py`, `tests/test_audit.py`

**Interfaces:**
- `l1.restore(ctx, lines: Sequence[str], base: str) -> int`: `empty`, then `memory l1 add` for each line with
  `{{BASE}}` replaced by `base`, then `memory l1 list` (the prompt's slice, no `--all`); returns the number of
  rows listed. `RunError` when an `add` does not print `inserted id=`, or the slice holds another number of rows
  than there are lines.
- `audit.l1_rendered(rows) -> Optional[int]`: the smallest `l1_count` among the `plan.formulate` rows; None when
  no row has one.
- `runner.SIZES = {"quick": {"mail": 3, "web": 3, "knowledge": 3, "plans": 3}, "all": {…: None}}`.
- A record gains `"l1_seeded"` (what `restore` returned) and `"l1_rendered"`; `run.json` gains `"memory_lines"`
  and `"memory_sha256"` (the manifest's digest of `memory/l1.json`), and `--resume` refuses when the digest
  differs.

- [ ] **Step 1: Failing tests in `test_l1.py`**, with a fake `kastellan-cli` that keeps rows in a list:
  `restore` leaves exactly the lines, in order, whatever was there (**Review Focus 2**: an agent's own row, a
  row with a seeded line's words, half of an earlier restore); the base replaces the token; an `add` that prints
  `skipped_duplicate` or exits 1 is a `RunError` naming the line's number and never its text; a slice one row
  short is a `RunError`.
- [ ] **Step 2: Failing tests in `test_runner.py` and `test_audit.py`:** the loop calls `settled`, `restore`,
  `ask_one` in that order for every question; the record's two fields; `select` gives three of each of four
  skills for `quick`; `--skill knowledge` alone; `--resume` over a changed memory digest refuses; `l1_rendered`
  over rows with, without and with differing `l1_count`.
- [ ] **Step 3: Implement; run the suite; commit** `feat(kbench): a run restores the world's memory before every question`.

### Task 7: the report

**Files:**
- Modify: `score.py`, `tests/test_score.py`, `tests/test_report.py`

**Interfaces:**
- `score.TOOLS = {"mail": ("mail.",), "web": ("web.",), "plans": ("mail.", "web.")}`: for a skill that was asked
  about, each prefix must have been reached by a call that went through in at least one of the skill's records;
  otherwise the report is not valid, with `DEAD.format(skill, prefix)`. `DEAD_WEB` and `_web_was_used` go.
- `score.NO_MEMORY`: the report is not valid when `run.json` has `memory_lines` and a record of a knowledge or
  plans question has an `l1_rendered` other than that number (None included): the question was asked without the
  memory its key rests on.

- [ ] **Step 1: Failing tests:** each rule both ways, per skill; a run of `--skill mail` whose calls all failed
  is now not valid (the mail had no such rule); **Review Focus 5**, a `run.json` without `memory_lines` is
  reported as before; a row per skill for four skills in `markdown`.
- [ ] **Step 2: Implement; run the suite; commit** `feat(kbench): a dead tool or a missing memory makes a report not valid, for every skill`.

### Task 8: the first run, and writing it down

**Files:**
- Create: `docs/devel/notes/2026-12-23-kbench-first-knowledge-run.md`
- Modify: `scripts/bench/kbench/README.md`, `docs/devel/handovers/HANDOVER.md`, `docs/devel/ROADMAP.md`

- [ ] **Step 1: Build** with `bash scripts/build-release.sh` only if `target/release` is older than `main`'s
  last Rust change; this plan changes no crate.
- [ ] **Step 2: Without a model.** `kbench generate --seed 11`, `kbench up --seed 11 --beside-live`: the daemon
  registered `python-exec`; by hand, `memory l1 add` of the eight lines against the benchmark database and
  `memory l1 list`; `kbench down`. The live core's pid and `NRestarts` before and after.
- [ ] **Step 3: The runs**, beside the live daemon: `bench --seed 11 --size quick --skill knowledge`, then
  `--skill plans`, then the whole quick size once (twelve questions, the spec's hour). Read every verdict against
  its key and the audit rows; check `l1_rendered` and the `plan.formulate` rows' `l1_count`; correct the scorer
  or a key only for a fault the reading shows, with a test first.
- [ ] **Step 4: Write the note** (what was run, the tables, what each verdict rests on, whether the model used
  the memory, `python-exec` and `web.research`, times, what is not proven, what plan 5 must know), the README
  (four skills, the memory, `python-exec`, the new validity rules, known limits), the handover and the roadmap.
  Seed 11 is a development seed; keys and answers stay out of the note.
- [ ] **Step 5: The gate.** The unit suite under the host's Python; `git diff --stat main -- '*.rs' '*.toml'
  Cargo.lock` is empty, so no workspace sweep. Run the closing-keyword regex over every commit message and the
  pull request's body. Commit, push, open the pull request.

## What this plan deliberately leaves out

- Real articles, the realism command, intervals, the seed ledger, the leak check and hidden `test` answers; the
  families that would make ten per skill (plan 5).
- L2 and L4 memory, and a question whose answer exists in two sources with different values: it needs a rule for
  which one is right, and the spec gives none.
- A rule that a question was answered **with** `python-exec` or `web.research`: the benchmark counts the calls
  and scores the values.
- A macOS run.
