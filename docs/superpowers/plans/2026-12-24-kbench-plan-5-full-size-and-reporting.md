# kbench plan 5: the full size, intervals and what a report must carry

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** One command asks the questions of several worlds overnight and gives a report with a confidence
interval for each skill, which says when two reports cannot be told apart and carries everything needed to
make it again; and a run that would be a result refuses to start where the spec says it must.

**Architecture:** A *campaign* is one size, split and set of skills asked of several seeds, one world after
another through the existing `up`, `run`, `down`; its report pools the runs' questions. Intervals come from a
bootstrap over questions, drawn from `rng.Stream` so that the same runs give the same numbers on any host. Four
gates stand before the first question (seed ledger, leak check, clean tree, pre-check) and three new things are
written beside the score (what was used, provenance, per-question lines hidden for the test split). Everything
is Python under `scripts/bench/kbench/`; no crate changes and the generator stays at version 6.

**Tech Stack:** Python 3.9+ standard library and `unittest`; the release binaries, Postgres 18 and localmail as
in plans 2 to 4.

**Spec:** `docs/superpowers/specs/2026-12-22-model-benchmark-design.md` (§7 the score, §8, §9, §10 step 5). Read
with it: "What plan 5 must know" in `docs/devel/notes/2026-12-23-kbench-first-knowledge-run.md`, issue 1102, and
`scripts/bench/kbench/README.md`.

**This is plan 5; a plan 6 follows (call 1).** It builds on PR 1103. One pull request.

## Calls in this plan that differ from the spec, or that the spec leaves open

The operator may overrule each before the pull request merges.

1. **No new family, no real article, no change to a key: the generator stays at version 6.** The handover asks
   plan 5 for ten families a skill (fourteen more), the real articles and the live web questions as well. They
   are split off as **plan 6**, with issue 1104 and the family items of issue 1102 (3, 6, 7, 8). Each of them
   changes `questions.json` or the pages, so each needs version 7 and new pins; the machinery of this plan is
   better proven on version 6, where four real runs exist to hold it against; and both together are more than
   one pull request can be reviewed as. The cost: the first full-size numbers are of 19 `dev` questions a
   world, not 30.
2. **The full size is every question of the split in each of two or more worlds** (`--seed` given more than
   once). The spec says "over two seeds"; the knowledge note measured that repeats of one world say little, so
   the number of seeds is the operator's, and `--size full` refuses fewer than two. One world of 19 questions
   took about an hour beside the live daemon, plus ten minutes for a new world's mail.
3. **"The night does not grow"** is `--hours H` (default 8 for `full`, none otherwise): before each world after
   the first, the campaign stops if the time used plus the longest world so far is over the budget. The seeds
   not reached are named in the report, which stays valid while two worlds were asked.
4. **A campaign is strict: its report is valid only when every one of its runs is.** A run that is not valid
   is not left out of the numbers, because the rule against dead tools cannot tell a broken tool from a model
   that never called one. A campaign that was cut short is continued with `bench --campaign DIR`.
5. **The interval is a percentile bootstrap over the questions of a skill, pooled over the worlds** (95 %,
   4 000 resamples), as the spec's "over questions". It does not treat the family as fixed, so it is wider than
   a bootstrap within families would be. **Overall is the mean of the skills' means**, each skill counting the
   same, resampled within each skill.
6. **Two reports are compared question by question when they asked the same questions of the same worlds**
   (the bootstrap is then over the differences), and as two independent samples otherwise. "Not
   distinguishable" means the 95 % interval of the difference holds zero. Reports of different generator
   versions or splits are refused.
7. **The ledger is `scripts/bench/kbench/ledger.jsonl`, committed, and holds no development seed.** A run on
   any other seed must say what it is for (`--purpose "…"`), needs a tree without uncommitted changes (the
   ledger's own line excepted), and appends one line. **A `test` run refuses a seed that the ledger shows in a
   `dev` run**, of any generator version. The spec's purpose is free text; the split says tuning or confirming.
8. **For the `test` split the report shows the skills' numbers only**; the lines per question are written to
   `report-questions.json` beside it and never printed. `--split both` counts as `test`.
9. **The leak check compares what the scorer and a reader would recognise**: every key value, by the scorer's
   own `normalise.states`; any six words in a row of a question or a memory line; any name of two or more words
   in `facts.json`. It reads every file of `prompts/` and `seeds/`, in the repository before `up` and in the
   benchmark home before the first question. It names the file and the kind of string, never the string. The
   mail's and the pages' own text is not compared.
10. **The model's digest is read from Ollama's `/api/tags`.** Another server has none to give; the report then
    says so in a notice and names the model by its tag alone.
11. **Issue 1102, the validity items.** (1) A fetch the server answered with a status of 400 or more is no
    *look* on the question without an answer; it still shows that the tool is alive. (2) Whether a kind of tool
    was alive is read from every record of the run, not only from the records of the skill that needs it. (4) A
    line too many in the prompt has a sentence of its own. (5) A run stops at the first knowledge or plans
    question that was planned with another number of memory lines than was put in place; the question gets no
    record and `--resume` asks it again. Item 12 (a cut `plan.formulate` row) is left: a task with one short
    plan row has its count.
12. **`bench` tries the pre-check up to three times, two minutes apart, and only when what failed was a request
    that got no answer in time.** A reply of the wrong shape refuses as before.
13. **`kbench realism` asks the live agent, as deployed, the questions of a private file** and keeps the
    answers for the operator to grade. It is the one command that reaches the live agent; it refuses while a
    benchmark instance is up. The seven mail questions are not committed; the live web questions wait for
    plan 6 and for the live allowlist (handover, owed item e).
14. **Not counted beside the score:** repeated calls and the kinds of a failed planner call (decode failure,
    runaway). One number stands for them: the task's `plan.formulate_failed` rows.

## Global Constraints

Plans 2 to 4's constraints hold (standard library only and Python 3.9 syntax; no verdict reads wording; the
instance never touches live data and stops only what it started; binaries only from
`scripts/build-release.sh`; `--stop-live` only with the operator's go-ahead; no file pushed over 500 lines
without a split; never score a model on a development seed). Added by this plan:

- **No byte of a world changes.** `tests/test_world.py`'s pins of version 6 pass untouched.
- **Every random draw of the statistics comes from `rng.Stream(0, "bootstrap/<name>")`**, never from `random`.
- **A report never holds a question's text, an answer or a key value** (as before), and for the `test` split
  no verdict of a single question.
- **No test writes the repository's ledger**: the path comes from `KBENCH_LEDGER`, and the tests set it.
- **`realism` prints no answer** and writes its files with mode 0600 in a directory of mode 0700.
- Commits end with the attribution line the session gives.

## Review Focus

1. **A campaign cut short**: a world's run fails, the process is killed between two worlds, or the hours run
   out. Expected: `campaign.json` names every run begun; `score` on it is not valid and names the seeds without
   a whole run (time excepted, call 3); `bench --campaign` skips whole runs, resumes the broken one and asks the
   rest. (Task 7)
2. **Too few points for an interval**: one scored question of a skill, every verdict alike, a skill without a
   scored question. Expected: an interval equal to the mean, `None` for no question, a notice, no exception.
   (Task 3)
3. **A ledger that cannot be read or written**: no file yet, a line that is not JSON, a directory in its place.
   Expected: no file is an empty ledger; a line that cannot be read refuses every run that is not on a
   development seed, since what was used cannot be known; a ledger that cannot be written refuses before the
   first question. (Task 5)
4. **A prompt file that is not text, or that states a key value by chance** (a date, a place). Expected: bytes
   that are not UTF-8 are read with replacement and do not stop the check; a chance hit refuses the run for that
   seed and names the file. (Task 6)
5. **A model server that is not Ollama, is slow, or answers something else than JSON** on `/api/tags`.
   Expected: no digest, a notice, and the run goes on. (Task 4)

## File structure

Under `scripts/bench/kbench/`:

| File | Responsibility |
| --- | --- |
| `score.py` | From an answer and its key to a verdict; the rules that make a run not valid. Imports nothing of `runner`. |
| `report.py` (new, moved) | A run's report: reading the records, the tables, the notices, the files. |
| `stats.py` (new) | Means, bootstrap intervals, the difference of two samples. Pure. |
| `audit.py` | `usage`: what a task used, from its audit rows. |
| `provenance.py` (new) | Digests of the tool, of a tree of files and of the model. |
| `ledger.py` (new) | The seed ledger: read, the refusal, append. |
| `leak.py` (new) | Strings of a world, and whether a prompt file holds one. |
| `campaign.py` (new) | `campaign.json` and the report over several runs. |
| `compare.py` (new) | Two reports held against each other. |
| `realism.py` (new) | The questions of a private file, asked of the live agent. |
| `runner.py`, `bench.py`, `__main__.py`, `precheck.py` | The gates, the loop over seeds, the new options and commands. |
| `ledger.jsonl` (new, empty) | The ledger itself. |

---

### Task 1: split `score.py` before it grows (movement only)

**Files:**
- Create: `report.py`
- Modify: `score.py` (291 lines), `__main__.py`, `tests/test_report.py`, `tests/test_report_rules.py`, any other
  importer of a moved name

**Interfaces:**
- `score` keeps `POINTS`, `DEAD`, `NO_MEMORY`, `verdict`, `LOOKS`, `judge`, `TOOLS`, `_dead`, `_without_memory`
  and their helpers, and no longer imports `runner`.
- `report` gets the notices, `NoRun`, `report(run_dir) -> (made, reasons)`, `markdown`, `save` and their helpers,
  unchanged. Callers name `report.report`, `report.NoRun`.

- [ ] **Step 1: Move**, changing no line inside a function body except the names of the moved modules.
- [ ] **Step 2: Prove the movement** as plan 4's Task 1 did: a script in the scratchpad compares the source of
  every `def`, `class` and module constant of the two files with `score.py` on `main` (identical but for
  qualified names), and fails when one line of a body is changed on purpose (the negative control).
- [ ] **Step 3: Run the suite (924); commit** `refactor(kbench): the report leaves score.py (movement only)`.

### Task 2: what a task used, and the validity rules' second look

**Files:**
- Modify: `audit.py`, `asking.py`, `score.py`, `report.py`, `runner.py`, `tests/test_audit.py`,
  `tests/test_score.py`, `tests/test_report_rules.py`, `tests/test_runner_memory.py`, `tests/test_mirrors.py`

**Interfaces:**
- `audit.usage(rows) -> dict`: `{"sorter_calls", "sifts", "sift_items", "sift_looked_at",
  "failed_planner_calls", "not_found"}`. The first four from the `sift.started` (`items`) and `sift.finished`
  (`sorter_calls`, `looked_at`) rows; `failed_planner_calls` counts `plan.formulate_failed` rows; `not_found` is
  `{method: n}` over the tool rows whose `result.status` is an `int` of 400 or more.
- A record gains `"usage"`. `report` gives a record without one (an older run) the usage of its
  `audit/<id>.jsonl`, or `None` when that file is gone.
- `score._reached(record, prefix)` is as before (liveness). `score._looked(record, prefix) -> bool` also takes
  off the `not_found` calls; `judge` uses it.
- `score._dead(lines)`: for each skill asked about and each prefix of `TOOLS[skill]`, a reason unless **any**
  line of the run reached it.
- `score.OTHER_MEMORY = "{} was planned with {} memory lines in the prompt where the world has {}, so something
  else was in the agent's memory"`, given when the number is higher.
- `score.without_memory(lines: Optional[int], record: dict, skill: str) -> Optional[str]` (public; `report`
  passes `run.get("memory_lines")`). `runner.run` raises `RunError` with its reason, and writes no record, when
  the record's `l1_rendered` is a number other than the lines put in place.

- [ ] **Step 1: Failing tests.** `test_audit`: `usage` over rows with two sifts, a failed plan, a fetch with
  status 404, one with 200, one whose `result` is cut to a digest (no status: not counted), and no rows at all
  (all zero, `{}`). `test_score`: "there is none" after one fetch that was not found is `incomplete`, after a
  search that went through `right`; a record without `usage` is judged as before. `test_report_rules`: a plans
  question without a web call is valid when a web question of the same run reached the web
  (`test_a_call_made_for_a_question_of_another_skill_does_not_count` turns round, with the reason in its
  docstring); a run in which no record reached it is not; nine lines of eight give `OTHER_MEMORY`.
  `test_runner_memory`: a knowledge question planned with 7 of 8 lines stops the run, leaves no record and a
  message that names both numbers; a mail question with 7 does not stop it; `--resume` asks the question again.
  `test_mirrors`: the Rust words `sift.started`, `sift.finished`, `sorter_calls`, `looked_at`,
  `plan.formulate_failed` and the `status` field of a fetch's result are where `audit.py`'s docstring says.
- [ ] **Step 2: Implement; run the suite; commit** `feat(kbench): a record says what its task used; a page that is not there is no look`.

### Task 3: intervals and the effort table

**Files:**
- Create: `stats.py`, `tests/test_stats.py`
- Modify: `report.py`, `tests/test_report.py` (new cases in a file of their own, `tests/test_report_tables.py`)

**Interfaces:**
- `stats.RESAMPLES = 4000`, `stats.LEVEL = 0.95`.
- `stats.mean(points: Sequence[float]) -> Optional[float]`.
- `stats.spread(groups: Sequence[Sequence[float]]) -> Optional[float]`: the mean of the groups' means; `None`
  if a group is empty or there is none.
- `stats.interval(groups, name: str, resamples: int = RESAMPLES) -> Optional[tuple]`: `(low, high)` of `spread`
  over resamples drawn within each group, each of the group's own size; the percentile bounds are the values at
  index `floor(0.025 * n)` and `ceil(0.975 * n) - 1` of the sorted resamples; rounded to 3 places.
- `stats.difference(ours, theirs, paired: bool, name: str) -> tuple`: `(difference, low, high)`. Paired: the
  groups hold the differences per question, and it is `interval` of them. Not paired: each resample draws both.
- `report.summarise(lines: list, demanded: dict, name: str) -> (skills, overall, effort)`, used by a run and
  by a campaign. A skill's dict gains `"interval": [low, high]`; `overall` is `{"scored", "mean_points",
  "interval"}`; `effort[skill]` is `{"seconds", "planner_calls", "sorter_calls", "tool_calls",
  "failed_tool_calls", "failed_planner_calls", "timed_out", "used": {"python.exec", "web.research", "sift",
  "not found"}}`, the last four as numbers of questions.
- `report.NOTICE` goes. `report.FEW = "fewer than 10 questions of a skill: its interval says little, and this
  report cannot rank two models"`.

- [ ] **Step 1: Failing tests in `test_stats.py`:** the mean of `[1, 1, 0, -0.5]` is 0.375; the same name gives
  the same interval twice and another name another; **Review Focus 2**: one point gives `(p, p)`, equal points
  give `(p, p)`, no point gives `None`; the bounds lie within the smallest and largest point; with 200 points
  half 1 and half 0 the interval holds 0.5 and is narrower than 0.2; a paired difference of equal samples is
  `(0, 0, 0)`; two samples a point apart are distinguishable and the sign is ours minus theirs; a pin of one
  interval's two numbers, so that a change to the stream shows.
- [ ] **Step 2: Failing tests in `test_report_tables.py`:** the skills table has an interval column and an
  overall row; the effort table counts a question that called `python.exec` once and a sift's sorter calls; the
  per-question table has "sorter calls" and "not found"; `FEW` is among the notices of a three-question run and
  the old notice is not; a record without usage gives `-`.
- [ ] **Step 3: Implement; run the suite; commit** `feat(kbench): a report gives an interval for each skill and says what was used`.

### Task 4: provenance

**Files:**
- Create: `provenance.py`, `tests/test_provenance.py`
- Modify: `runner.py`, `report.py`, `tests/test_runner.py`, `tests/test_report_tables.py`

**Interfaces:**
- `provenance.tree_sha256(digests: Mapping[str, str]) -> str`: sha256 of the lines `"<name>\0<digest>\n"` in
  the order of the names.
- `provenance.tool_sha256(package: Path = <the kbench directory>) -> str`: `tree_sha256` over every `*.py` of
  the package outside `tests/`, and `fixtures/*.json`.
- `provenance.model_digest(url: Optional[str], model: str, get=http_get) -> Optional[str]`: for
  `http://host:port/v1` asks `http://host:port/api/tags` (5 s, no proxy) and gives the `digest` of the entry
  whose `name` or `model` is `model`; `None` for no URL, a URL with a credential, any failure, any other shape.
- `run.json` gains `"generator_version"` (the manifest's), `"tool_sha256"`, `"model_digest"`; `--resume`
  refuses when the model's digest differs.
- `made["provenance"]` holds commit, dirty, generator version, tool, model and its digest, and one digest each
  for the binaries, the prompts, the questions and the memory; `markdown` prints it as a section.
  `report.NO_MODEL_DIGEST = "the model server gave no digest of the model; the report names it by its tag alone"`.

- [ ] **Step 1: Failing tests:** `tree_sha256` changes with a name, a digest and nothing else (order of the
  mapping); `tool_sha256` changes when a module's byte changes and not when a test's does; `model_digest` with a
  fake `get`: the tag found, a tag that is not there, **Review Focus 5** (an exception, a body that is no JSON,
  a list where an object is expected, a URL with `@`); `run.json`'s three fields; resume over another digest
  refuses; the report's section and the notice.
- [ ] **Step 2: Implement; run the suite; commit** `feat(kbench): a run records the digests of the tool and of the model`.

### Task 5: the seed ledger, and what a `test` report shows

**Files:**
- Create: `ledger.py`, `ledger.jsonl` (empty), `tests/test_ledger.py`
- Modify: `runner.py`, `report.py`, `__main__.py`, `tests/runs.py` (the env names a ledger in the temporary
  directory), `tests/test_runner.py` or a new `tests/test_runner_gates.py`, `tests/test_report_tables.py`

**Interfaces:**
- `ledger.path(env) -> Path`: `KBENCH_LEDGER`, else `<repository>/scripts/bench/kbench/ledger.jsonl`.
- `ledger.read(path) -> list` of dicts; `[]` for no file; `ledger.Unreadable` for anything else that is not
  one JSON object a line.
- `ledger.refusal(entries, seed: int, split: str) -> Optional[str]`: for `split` other than `dev`, the sentence
  naming the day and purpose of the first `dev` entry of that seed.
- `ledger.append(path, entry: dict) -> None`: one line, one `write` on a handle opened for appending.
- `runner.gates(world_dir, split, purpose, env, call) -> None` raises `lifecycle.Refused`; called by
  `check_ready` and by `run` (not on `--resume`). For a development seed it does nothing. Otherwise, in this
  order: no purpose; a purpose over 200 characters or with a control character; an unreadable ledger; the
  ledger's refusal; a tree with uncommitted changes or an unknown commit (`git status --porcelain` with the
  ledger's own path left out).
- `runner.run(..., purpose: Optional[str] = None)` appends `{"date", "seed", "anchor", "generator_version",
  "size", "split", "skills", "purpose", "run_id", "model"}` once `run.json` is written; `run.json` gains
  `"purpose"`.
- `run` and `bench` take `--purpose TEXT`; `bench` takes `--split dev|test|both`.
- For a run whose split is not `dev`: `made["questions"]` is `[]`, `made["questions_hidden"]` is true,
  `markdown` has no table of questions and names the file; `save` writes the lines to `report-questions.json`
  (mode 0600). For `dev` nothing changes and no such file is written.

- [ ] **Step 1: Failing tests in `test_ledger.py`:** **Review Focus 3** (no file; a broken line; a directory);
  the refusal names day and purpose, is `None` for `dev`, for another seed and for a seed only `test` has used;
  two appends give two lines that `read` returns in order.
- [ ] **Step 2: Failing tests for the gates:** seed 5 runs without a purpose and writes no line; seed 4242
  without a purpose is refused before anything is written; with one it appends a line that holds no setting
  and no path; a `test` run on a seed with a `dev` line is refused and the reverse is not; a tree with a
  change is refused, one whose only change is the ledger is not; `--resume` appends nothing; a ledger that
  cannot be written refuses before the first question is asked.
- [ ] **Step 3: Failing tests for the hidden lines:** a `test` report's two files and what `score` prints hold
  no question id beside a verdict; `report-questions.json` holds them; a `dev` report is as it was.
- [ ] **Step 4: Implement; run the suite; commit** `feat(kbench): a seed ledger, and a test report that shows numbers only`.

### Task 6: the leak check

**Files:**
- Create: `leak.py`, `tests/test_leak.py`
- Modify: `runner.py`, `tests/test_runner_gates.py`

**Interfaces:**
- `leak.WORDS = 6`.
- `leak.strings(world_dir) -> leak.Strings` (a named tuple): `phrases` (every run of `WORDS` words of a
  question's text and of a memory line; words are `[a-z0-9]+` of the lowered text), `values` (every `Value` of
  every key), `names` (every string under a key `"name"` in `facts.json` that has two words or more, lowered).
- `leak.kinds(text: str, found: Strings) -> list`: of `"words of a question or a memory line"`, `"a value of
  an answer key"`, `"a name of the world"`, each at most once.
- `leak.check(directories: Sequence[Path], world_dir) -> list` of `(path, kind)`; a directory that is not there
  is passed over.
- `runner.check_ready` checks `<repository>/prompts` and `<repository>/seeds`; `runner.run` checks `p.prompts`
  and `p.seeds`; either raises `lifecycle.Refused` naming every file and kind.

- [ ] **Step 1: Failing tests:** a prompt that holds a question's sentence, the answer rule, a key's amount
  written `1,284.37`, an organisation's two-word name, a memory line: one kind each; five words of a question
  are no leak, six are; case and punctuation do not hide one; **Review Focus 4**: a file of bytes that are not
  UTF-8 is read, and a key's date in a prompt refuses with the file's name; the message holds no string of the
  world. **The repository's own prompts and seeds pass** for the worlds of seeds 1 to 12 (if one does not, the
  hit is a finding: look at it before changing `WORDS`).
- [ ] **Step 2: Implement; run the suite; commit** `feat(kbench): a run refuses a prompt that holds a string of its world`.

### Task 7: several worlds in one command

**Files:**
- Create: `campaign.py`, `tests/test_campaign.py`, `tests/test_bench_campaign.py`
- Modify: `runner.py` (`SIZES["full"]`), `bench.py`, `precheck.py`, `__main__.py`, `tests/test_bench.py`,
  `tests/test_precheck.py` (new cases in `tests/test_precheck_busy.py`: that file is over 500 lines)

**Interfaces:**
- `runner.SIZES["full"]`: every question of each skill, as `all`.
- `campaign.FILE = "campaign.json"`; `campaign.new_dir(runs, size, seeds, clock) -> Path`
  (`<UTC time>-<size>-c<number of seeds>`); `campaign.read(directory) -> dict`; `campaign.write(directory,
  described)`. The file holds `campaign_id, size, split, skills, seeds, anchor, mail_size, purpose, live_mode,
  hours, started, runs` (`{"<seed>": "<run directory's name>"}`) and `not_run` (`{"<seed>": "time"}`).
- `campaign.whole(run_dir) -> bool`: `run.json` is there and each of its questions has a record.
- `campaign.report(directory) -> (made, reasons)`: `report.report` of each run; the lines pooled, each with its
  `world`; `report.summarise` over them; reasons: each run's own, with its id before them; a seed without a
  whole run that is not in `not_run`; fewer than two runs for `full`; runs that differ in model, model digest,
  tool, binaries, prompts or commit. `campaign.markdown`, `campaign.save` (the same three file names as a run).
- `precheck.NO_ANSWER`: the sentence `_ask` gives for a time-out; `precheck.busy(results) -> bool`: something
  failed, and every failed request's problems are that sentence alone.
- `bench.bench(...)`: `args.seed` is a list. One seed and no `--campaign`: as today. Otherwise the pre-check
  (call 12), every world generated and `check_ready` for each, then for each seed `up`, `run`, `down`, with
  `campaign.json` written before the first world and after each; then the campaign's score.
  `bench.PRECHECK_TRIES = 3`, `bench.PRECHECK_WAIT_S = 120`.
- `bench` takes `--seed` more than once, `--hours H`, `--campaign DIR` (then no `--seed`, `--size`, `--split`,
  `--skill`, `--anchor`, `--mail-size`, `--purpose`: they are the campaign's). `--size full` with one seed is
  refused. `score` given a directory with `campaign.json` reports the campaign.

- [ ] **Step 1: Failing tests in `test_campaign.py`:** two runs of three mail questions each give a skills row
  of six scored and an interval; one run not valid makes the campaign not valid and names the run; **Review
  Focus 1**: a seed without a run, a run with a record missing, a seed in `not_run` (valid with two whole
  runs, a notice); `full` with one whole run is not valid; two runs of different prompts are named; a `test`
  campaign hides the lines.
- [ ] **Step 2: Failing tests in `test_bench_campaign.py`**, with the steps faked as `test_bench.py` does: three
  seeds give three times `up`, `run`, `down` in order and one score of the campaign; a refusal of the third
  world's `check_ready` starts nothing; a `run` that fails in the second world still runs `down`, leaves both
  runs in `campaign.json` and returns 1; `--campaign` then skips the first, resumes the second and asks the
  third; with `--hours` and a clock, the third seed is `not_run` for time; `full` with one seed is refused.
- [ ] **Step 3: Failing tests for the pre-check:** a time-out on the first try and a pass on the second starts
  the worlds, after one wait; three time-outs start nothing; a reply of the wrong shape is not tried again;
  `busy` for mixed failures is false.
- [ ] **Step 4: Implement; run the suite; commit** `feat(kbench): bench asks several worlds and reports them as one`.

### Task 8: two reports held against each other

**Files:**
- Create: `compare.py`, `tests/test_compare.py`
- Modify: `__main__.py`

**Interfaces:**
- `compare.load(directory) -> dict`: the directory's `report.json`, with the lines per question from it or
  from `report-questions.json`; `lifecycle.Refused` when there is no report (run `kbench score` first) or it is
  not valid.
- `compare.compare(ours: dict, theirs: dict) -> dict`: `paired` (the two hold the same `(world, id)` pairs),
  and for each skill both asked about and for overall: both means, the difference ours minus theirs, its
  interval and `"verdict"`: `"first"`, `"second"` or `"not distinguishable"`. `Refused` for different generator
  versions, different splits, or no skill in common.
- `compare.markdown(found) -> str`; `kbench compare DIR DIR` prints it; exit 0.

- [ ] **Step 1: Failing tests:** the same report twice is paired, every difference 0 and not distinguishable;
  one skill better by a point on every question names the first; unpaired reports of other seeds are compared
  with a line that says so; the refusals; the text holds no question id for two `test` reports.
- [ ] **Step 2: Implement; run the suite; commit** `feat(kbench): compare says when two reports cannot be told apart`.

### Task 9: the realism command

**Files:**
- Create: `realism.py`, `tests/test_realism.py`
- Modify: `__main__.py`

**Interfaces:**
- `realism.questions(path) -> list`: the lines of the file that are not blank and do not begin with `#`;
  `lifecycle.Refused` for no file, no question, or a file that others can read.
- `realism.run(p, questions, out: Path, *, env, call, popen, now, sleep, clock, say) -> int`: refuses while a
  benchmark instance is up (`lifecycle.is_up`) and when the live core is not active (`live.active`); asks each
  question with `~/.local/lib/kastellan/kastellan-cli ask --classification-floor Public <question>` in an
  environment of `HOME`, `USER`, `PATH`, `XDG_RUNTIME_DIR` and `DBUS_SESSION_BUS_ADDRESS` alone, ended as
  `asking` ends an `ask` after `asking.ASK_LIMIT_S` or on an interrupt; writes `answers.md` (question, seconds,
  exit status, answer, an empty line `Grade:`) and `realism.json` (no answer, no question) after every
  question; `say` gets the number, the seconds and the exit status.
- `kbench realism [--questions FILE]`: default `<benchmark home>/realism.txt`; the directory is
  `<runs>/realism-<UTC time>/`.

- [ ] **Step 1: Failing tests:** comments and blank lines; the three refusals of the file; refused with an
  instance up and with the live core inactive, before any child is started; the child's argv and that its
  environment holds no `KASTELLAN_*` and no `KBENCH_*`; the two files' modes and that nothing said holds an
  answer; a child that does not end is interrupted and the next question is still asked.
- [ ] **Step 2: Implement; run the suite; commit** `feat(kbench): realism asks the live agent a private file of questions`.

### Task 10: the runs, and writing it down

**Files:**
- Create: `docs/devel/notes/2026-12-24-kbench-first-campaign.md`
- Modify: `scripts/bench/kbench/README.md`, `docs/devel/handovers/HANDOVER.md`, `docs/devel/ROADMAP.md`

- [ ] **Step 1: Build** with `bash scripts/build-release.sh` only if `target/release` is older than `main`'s
  last Rust change; this plan changes no crate.
- [ ] **Step 2: A campaign of two development worlds**, beside the live daemon:
  `bench --seed 11 --seed 12 --anchor 2026-12-23 --size all --skill web --skill knowledge --beside-live`
  (eighteen questions). Read the campaign's report against the two runs' own; check the intervals by hand for
  one skill, the effort table against the audit rows, the provenance against `ollama list`.
- [ ] **Step 3: The `test` split, asked for the first time:**
  `bench --seed 11 --anchor 2026-12-23 --size all --split test --beside-live` (seven questions). Read every
  verdict in `report-questions.json` against its key; the printed report must name none.
- [ ] **Step 4: The same campaign again, and `compare`** of the two: the same model on the same questions,
  which shows how far two runs of one model lie apart.
- [ ] **Step 5: The ledger for real**, from the committed tree: `bench --seed 1201 --size quick --skill
  knowledge --purpose "plan 5: the first ledger line" --beside-live`; a second try with `--split test` on the
  same seed must be refused. Commit the ledger's line.
- [ ] **Step 6: `realism` with one question of no consequence** in a file of its own (a sum), against the live
  agent. The operator's seven questions are theirs to run.
- [ ] **Step 7: Write the note, the README, the handover and the roadmap.** Development seeds' keys and answers
  stay out of the note; so does the answer of the realism question's task if it names anything of the host.
- [ ] **Step 8: A whole-branch review** by one fresh reviewer in a worktree of its own; fix what it finds test
  first; file what is left.
- [ ] **Step 9: The gate.** The unit suite; `git diff --stat main -- '*.rs' '*.toml' Cargo.lock` is empty, so
  no workspace sweep. The closing-keyword regex over every commit message and the pull request's body. Push,
  open the pull request.

## What this plan deliberately leaves out

- **Plan 6:** the families that make ten a skill, the real articles, the live web questions, issue 1104 and
  items 3, 6, 7 and 8 of issue 1102; then the baseline of inkling and Muse (spec §10 step 5), which should be
  run once, on the generator it will be compared on.
- A real `--stop-live` run and a full-size overnight run: the operator's go-ahead, each time.
- Items 9 to 12 of issue 1102 and all of issue 1101.
- A bootstrap within families, repeated calls, and a count per kind of failed planner call (calls 5 and 14).
- A macOS run.
