# kbench

kbench measures how well a language model works as Kastellan's planner. It builds a world of invented mail,
invented web pages and a few things the agent is told to remember, all from a seed. It starts a second, separate
Kastellan that can read only that mailbox and only those pages, asks it questions whose answers the generator knows,
and scores the answers by the values in them (amounts, dates, identifiers, names). No person and no model judges an
answer.

It is a development tool: Python standard library only (3.9 syntax), run from the repository. It covers four skills,
40 question families in all ("The questions" below lists them):

| Skill | Families | What a question rests on |
| --- | --- | --- |
| **mail** | 10 | the mailbox |
| **web** | 10 | the world's web pages |
| **knowledge** | 10 | what the agent was told to remember, a fact every model knows, or a calculation |
| **plans** | 10 | several steps: two or all three of the sources together, or many messages added up |

There are three sizes. `quick` asks three questions of each skill, twelve in all, and tells you whether something
is broken. `all` asks every question of one world (28 to tune by, 12 held back to confirm a change). `full` asks
every question in two worlds or more and is the size whose numbers may be quoted: a report gives each skill's mean
points with a 95 % confidence interval, and `compare` says whether two reports can be told apart at all.

The [design](../../../docs/superpowers/specs/2026-12-22-model-benchmark-design.md) has the reasons. First runs and
what is still unproven: [mail, 2026-12-22](../../../docs/devel/notes/2026-12-22-kbench-first-mail-run.md),
[web, 2026-12-23](../../../docs/devel/notes/2026-12-23-kbench-first-web-run.md),
[knowledge and plans, 2026-12-23](../../../docs/devel/notes/2026-12-23-kbench-first-knowledge-run.md) and
[the first campaign, 2026-12-24](../../../docs/devel/notes/2026-12-24-kbench-first-campaign.md).

## Before the first run

- Release binaries, built with `bash scripts/build-release.sh`. No other build command: see `CLAUDE.md`.
- The Postgres server programs, with pgvector. Found through `pg_config`; `KBENCH_PG_BIN` names another directory.
- A localmail checkout with its virtual environment at `~/src/localmail`, or `KBENCH_LOCALMAIL_BIN` set to the
  `localmail` program itself (not a wrapper). Its embedding model must be in `~/.cache/fastembed`; the first `up`
  copies it (about 1.2 GB).
- A model server that speaks the OpenAI chat API, and the guard's server if the settings name one. kbench starts
  neither. `up` refuses if one of them gives no HTTP answer within five seconds; any status counts as an answer.
- On Ubuntu 24.04 and later, the bubblewrap AppArmor profile (`CLAUDE.md`, "Linux host setup").
- A Python 3 interpreter where the daemon looks for one: `/usr/bin/python3` or `/usr/local/bin/python3` on Linux;
  on macOS `/opt/homebrew/bin/python3`, `/usr/local/bin/python3` or the Command Line Tools' one. The benchmark daemon
  runs with its Python tool (`python-exec`) switched on, because a plans question may need a calculation. `up`
  refuses if there is none.
- The IPv6 loopback address `::1`, with port 18712 free: the world's web is served there and nowhere else. `up`
  refuses, before it starts anything, on a host without it or with the port taken (`KBENCH_WEB_PORT` names another).
- The settings file.

### The settings file

`~/.local/share/kastellan-bench/settings.env` holds `KEY=value` lines. You write it by hand; keep it readable by you
only (`chmod 600`). Allowed keys are `KASTELLAN_LLM_*` and `KASTELLAN_PLANNER_MODE`; any other key is refused.

```
KASTELLAN_LLM_LOCAL_URL=http://127.0.0.1:11434/v1
KASTELLAN_LLM_LOCAL_MODEL=<model tag>
KASTELLAN_LLM_EMBEDDING_URL=http://127.0.0.1:11434/v1
KASTELLAN_LLM_EMBEDDING_MODEL=embeddinggemma
KASTELLAN_LLM_TIMEOUT_MS=600000
KASTELLAN_PLANNER_MODE=notebook
```

For results that say something about the live agent, give the same `KASTELLAN_LLM_*` values it runs with, the guard
and thinking keys included. kbench does not read the live settings.

`KASTELLAN_LLM_ROUTINE_EFFORT` (`low`, `medium` or `high`) is one of them: the reasoning effort the daemon asks of the
model on the planner's routine turns. The pre-check sends its routine requests with it, and refuses the settings the
daemon would refuse at boot (another value, another thinking switch than `reasoning_effort`, or thinking turned off).

Values are read verbatim: no quotes are removed, nothing is expanded. In everything kbench prints or records, a value
is replaced by `[hidden]` if its key looks like a credential (it contains KEY, TOKEN, SECRET, PASS, AUTH or
CREDENTIAL) or if it is a URL with an `@`, a query or a fragment. Other values, model names and plain addresses among
them, are shown and are kept in `run.json`.

## Commands

Run them as `scripts/bench/kbench/kbench <command>`. In the order an operator uses them:

| Command | What it does |
| --- | --- |
| `generate --seed N` | Writes the world: two mbox files, the web's pages, the memory lines, the facts, the questions with their keys, a manifest. About a second. |
| `precheck` | Sends six recorded requests to the model and checks that the daemon would accept the replies. One to two minutes. Starts nothing. |
| `up --seed N --beside-live` | Starts the benchmark instance with that world's mailbox and web. The memory lines are not loaded here: `run` writes them before each question. About nine minutes for a new world of 5 000 messages (the mail is embedded on the CPU), a few seconds afterwards. |
| `run --size quick` | Asks the questions, one at a time. `quick` is three questions of each skill (twelve), `all` is every question of the split. |
| `score [DIR]` | Writes `report.md` and `report.json` into the directory of a run or of a campaign and prints the report. Without `DIR` it takes the newest run, or the campaign that run belongs to. Needs no running instance. |
| `compare DIR DIR` | Holds two saved reports against each other: the difference of each skill's mean points, its interval, and which of the two is better or that they cannot be told apart. |
| `down` | Stops the instance, and restores the live core if kbench stopped it. |
| `status` | Says what runs. Changes nothing. |
| `serve-web --world DIR` | Serves one world's web by hand, for looking at it with a browser or `curl -g`. `up` starts the same server itself. |
| `realism` | Asks the **live** agent the questions of a private file and keeps the answers for you to grade. The one command that reaches the live agent; see "The realism check". |

All of it in one command:

```sh
scripts/bench/kbench/kbench bench --seed 11 --size quick --beside-live
```

`bench` runs the pre-check, makes the world if there is none, then `up`, `run`, `down` and `score`. Once `up` has begun,
`down` runs whatever happens, except after a SIGKILL. If the pre-check fails, nothing is started. Nor is it if `run`
would refuse for a reason that shows without an instance: too few questions for the size, a results directory inside
the live data, another run at work, or one of the gates below. A pre-check that failed only because the model's
server gave no answer in time is tried again, up to three times, two minutes apart: the server may have been busy
with someone else's request.

**Several worlds in one command: a campaign.** Give `--seed` more than once:

```sh
scripts/bench/kbench/kbench bench --seed 1301 --seed 1302 --size full --purpose "baseline of <model>" --stop-live
```

Every world is made and checked first; then each in turn is brought up, asked and stopped, and the report is of all
of them together. The campaign has a directory of its own beside its runs' (`<UTC time>-<size>-c<number of worlds>`)
with `campaign.json`, which names the run of each seed before that world is started. One world of 19 questions took
about an hour beside the live agent, plus about ten minutes for a new world's mail.

- `--size full` needs two seeds or more. Which and how many is yours to choose; more worlds make narrower intervals.
- `--hours H` keeps the night from growing: no world is begun that, at the pace of the slowest world so far, would
  end after `H` hours. The default is 8 for `full` and no limit otherwise. Seeds that were not reached are named in
  the report, which stays valid (for `full`: while two worlds were asked).
- A campaign stops at the first world whose run fails or whose instance did not stop cleanly.
  `bench --campaign DIR --beside-live` (or `--stop-live`) goes on with it: whole runs are skipped, a broken one is
  resumed, the rest are asked, and the hours start anew. The pace does not: `campaign.json` keeps how long each world
  took (`seconds`), so the short rest of a broken run is not taken for the time a world takes. The first world that
  is left is always begun. It takes no `--seed`, `--size`, `--split`, `--skill`,
  `--anchor`, `--mail-size` or `--purpose`: those are the campaign's. So is the model: the one its first whole run
  was asked of, and another `--model` is refused.
- **A campaign's report is valid only if every one of its runs is**, and if all were asked with the same model (tag
  and digest), tool, binaries, prompts, settings and generator version. A run that is not valid is not left out of
  the numbers: the rule against a dead tool cannot tell a broken tool from a model that never called one. A digest
  the model server did not give for one of the runs is not a difference; the report names that run.
- **Each world after the first is held against the campaign's first whole run before its first question**, and
  refused if the report would not be valid with it: a prompt edited between two nights, another setting, a kbench
  that was changed. Put back what changed, or begin a new campaign. A new commit alone is no difference (the first
  night's ledger line is committed before the second); the report then says that the commits differ.

**The gates.** Before the first question, `run` (and `bench`, before it starts anything) refuses:

- **A prompt that holds a string of the world**, for every seed. Every file of `prompts/` and `seeds/` is held
  against the world: any six words in a row of a question or a memory line, every value of every answer key as the
  scorer would find it in an answer, and every name of two or more words in the world's facts. The refusal names
  the file and the kind of string, never the string. `bench` checks the repository's files, `run` the copies the
  instance was started with.
- **A seed that is no development seed without `--purpose`.** Such a run spends its seed: it appends one line to
  the seed ledger, `scripts/bench/kbench/ledger.jsonl` (seed, split, size, skills, purpose, model, run, day; no
  setting and no path). The line is written before the run's own `run.json`, so a run that can be gone on with
  is always in the ledger. Commit that line with your results.
- **For such a seed, a tree with uncommitted changes** (the ledger's own file excepted), or one whose commit `git`
  cannot tell. A result must name the commit it was made from.
- **`--split test` or `both` on a seed the ledger shows with `dev`** (or `both`), under any generator version. A
  change to a prompt or to the workflow is tuned on `dev` questions; it counts as an improvement only when the `test`
  questions of a world that was never tuned on improve as well.

The ledger is only as complete as the repository it is committed to: a run on another checkout that was never
pushed is not in it.

**Options**

- `--seed N`, `--anchor YYYY-MM-DD`, `--mail-size N` (`generate`, `up`, `bench`) name the world; `bench` takes `--seed`
  more than once. The anchor is the day all dates in the world are counted from. It defaults to **today in UTC**, so the same seed on another day is another
  world with another import. Give `--anchor` to use an older one; its mail is then older relative to the clock the
  agent sees.
- `--beside-live` or `--stop-live` (`up`, `bench`). `bench` always needs one; `up` needs one unless it is certain that
  the live core is not running. See the next section.
- `--model M` (`precheck`, `up`, `bench`) replaces `KASTELLAN_LLM_LOCAL_MODEL`. `precheck` also takes `--url`.
- `--bin-src DIR` (`up`, `bench`): where the built programs are. Default: `target/release`.
- `--size quick|all` (`run`), `--size quick|all|full` (`bench`).
- `--split dev|test|both` (`run`, `bench`). Default `dev`. Keep `test` for confirming a change that was tuned on
  `dev`, on a seed that was not tuned on. The report of a `test` or `both` run shows the numbers only (see "Reading a
  report").
- `--purpose "..."` (`run`, `bench`): what the run is for, in one line of at most 200 characters. Needed for every
  seed that is no development seed.
- `--hours H`, `--campaign DIR` (`bench`): see above.
- `--skill mail|web|knowledge|plans` (`run`, `bench`): ask only about this skill. It may be given more than once;
  without it every skill of the size is asked about, in that order. The instance is the same either way: `up` always
  serves the mail and the web, and every question is asked with the world's memory lines in place.
- `--resume` (`run`): go on with the newest run of the same world, size, split and skills. Questions with a
  record are skipped. A newer run of another skill is not in the way.
- `--no-precheck` (`bench`).
- `--questions FILE` (`realism`).
- `--out DIR` (`generate`): write the world somewhere else. `up` looks only in the benchmark home.

**Every seed below 100, and seed 900001, is a development seed. Never score a model on one.** The tests build the
worlds of seeds below 100, so a failing test prints their values into a log that anyone can read. The committed
pre-check requests were recorded from the world of seed 900001 and hold its `dev` questions and findings from its
mail. A model may have seen any of this. A report on such a seed says so in a notice. Any other seed whose
questions, answers or mail become public is spent in the same way; nothing in the tool knows of it.

**Exit codes:** 0 done; 1 something failed, or the report is not valid; 2 refused, nothing was started or stopped; 130
interrupted. A low score is still exit 0. One exception: if `run` refuses inside `bench` after `up`, `bench` exits 2 as
well, but by then the instance was started (and with `--stop-live` the live core stopped); `down` has undone both.

**For maintainers.** `up --tap` puts a recording proxy on loopback between the daemon and the model server. It keeps
request and reply bodies in `<benchmark home>/tap`, never a header. `fixtures --from <tap directory> --out <directory>`
picks the pre-check's requests from such a recording. The six in use are in `fixtures/` and are public: record them
only from a generated world, and read them before committing. `fixtures` writes nothing if it finds a home directory, this
user's or this host's name or an IP address other than loopback, and leaves out requests with an e-mail address
outside the example domains. It does not look for anything else, a time zone for example. Record them again when `prompts/agent_notebook.md` or `prompts/sift_sorter.md` changes;
until then `precheck` prints a `[WARN]` and still runs.

The unit tests, from `scripts/bench`: `python3 -m unittest discover -s kbench/tests -t .` (CI job `kbench-unit`).

## What it will never touch

Everything in this section holds for every command but one, `realism`, which is described after it.

- The live data is never written: `~/.local/share/kastellan`, `~/.config/kastellan`, `~/.config/localmail`,
  `~/.local/lib/kastellan`, `~/.kastellan`, and `~/.local/state/kastellan` except its `bench/` directory. A benchmark
  home inside or around one of these is refused.
- **The files directly in `~/.config/kastellan` are read only when kbench really stops the live core, and again when
  `down` restores it.** It then takes a sha256 of each, credentials files included, keeps the hashes in
  `<benchmark home>/run/live.json` (readable by you only), and reports any file that changed in between. The content
  is only hashed in memory; it is never printed, kept or sent anywhere. `status`, and `up` and `bench` with
  `--beside-live`, open no file there.
- The live Postgres and the live localmail. The instance has its own of both; its Postgres is reached over a socket in
  the benchmark home, and is stopped only after it has proved to serve that directory.
- Any process it did not start. A process is signalled only if its recorded pid, program and start time all match.
- **The real web.** The benchmark daemon's three web tools are given the world's web server and nothing else: that
  server is declared a local endpoint, both search tools are pointed at its search, and there is no allowlist row,
  so `web.fetch` and `web.research` refuse every other address. The settings file cannot change this; a
  `KASTELLAN_WEB_*` key in it is refused. The server listens on `::1` only and answers only from the world's pages
  in memory: it opens no file that a request names.

The benchmark daemon itself opens the live `kastellan.env.local` at boot, to compare it with its own environment, and
logs a warning that the overlay is not applied. Nothing is applied from it.

What the two do share is the machine: the GPU, the model server and, if the settings name it, the live guard. A guard
that is too busy to answer in time lets text through unscreened, for the live agent too.

**`--stop-live` stops the live agent for the whole run, so it needs the operator's decision each time.** It stops
`kastellan-core.service` and nothing else, after arming a systemd timer (`kbench-restore-live`) that starts it again
after ten hours in case kbench is killed. If there is no such unit, or the timer is not active once armed, `up`
refuses and stops nothing. `down` starts the core and counts it as back only when it is active twice, three seconds
apart, with the same process id; then it removes the timer and compares the config files. Otherwise the timer stays.
It is Linux-only.

An installed live daemon that runs outside its unit, started by hand for example, counts as a running live core too.

### The realism check

A generated world is cleaner than real mail, so a rising score could be a rise on the generator's habits alone. The
check against that is a handful of questions about your real mail, asked of the live agent with the model it is
deployed with, and graded by you. If the score rises while these do not get better, the benchmark has drifted.

```sh
scripts/bench/kbench/kbench realism                      # the questions in <benchmark home>/realism.txt
scripts/bench/kbench/kbench realism --questions FILE
```

The file holds one question a line; blank lines and lines that begin with `#` are passed over. It must be readable
by you alone (`chmod 600`) and belongs in no repository: the questions are about your own mail. A question may not
begin with `--`, which `ask` reads as a flag: such a file is refused, with the number of the line and not its words.

**This is the one command that reaches the live agent.** What it does there, and no more:

- It runs the installed `~/.local/lib/kastellan/kastellan-cli ask --classification-floor Public <question>` once for
  each question, the command of the trials. The child is given `HOME`, `USER`, `PATH`, `XDG_RUNTIME_DIR` and
  `DBUS_SESSION_BUS_ADDRESS` and no other variable, so nothing of the benchmark can point it elsewhere.
- **The floor is `Public` whatever the question is about.** Typed without the flag, `ask` reads the question for
  words such as `patient` or `password` and sets a higher floor itself; the daemon then refuses a plan that
  classifies a step below it. With the flag that check has nothing to hold on to, and these questions are about
  your real mail. Where the flag kept the floor below what the wording asks for, the question is marked: a line
  `- floor:` in `answers.md`, `"floor_held": true` in `realism.json`, and a word in the line that is printed. Ask
  such a question by hand, without the flag, if it should not be asked this way.
- **Each question is a task of your live agent like any other**: it is in its audit log, it uses its tools and its
  model, and what the agent learns from it stays in its memory.
- It changes no setting and stops, starts and reads nothing. It refuses while a benchmark instance is up (the two
  would share the model), while an `up` or a `down` is at work, and when the live core does not run. While it asks,
  `up` and `down` are refused in turn: all three hold one lock.
- An `ask` that has not ended after twenty minutes is interrupted, on which it cancels its task. The task is then
  cancelled once more with `kastellan-cli tasks cancel`, for an `ask` that had to be killed and cancelled nothing.
- **While a question is asked, every user of the machine can read it in the process list** (`ps`): it is an
  argument of `kastellan-cli ask`, as it is when you type it. Do not run this on a machine you share.

The questions and the answers go to `~/.local/state/kastellan/bench/realism-<UTC time>/` (mode 0700): `answers.md`
with each question, its answer and an empty `Grade:` line, and `realism.json` with the times, exit statuses, task
numbers and the mark of a held floor only. Nothing that is printed holds a question or an answer, and no points are
given. **Never commit or paste `answers.md`.**

## Where things are

The benchmark home is `~/.local/share/kastellan-bench` (or `KBENCH_HOME`):

| Path | Content |
| --- | --- |
| `settings.env` | the settings, written by you |
| `worlds/<world>/` | generated worlds; a name reads `s11-20261223-m5000-g7`: seed, anchor, messages, generator version. `web/pages.json` holds the web's pages, `memory/l1.json` the memory lines |
| `lm/<world>/`, `pg/data/` | the mail server's files for each world; the Postgres cluster with one mail database per world |
| `bin/`, `prompts/`, `seeds/` | copies made by every `up` from the build and the repository |
| `state/`, `artifacts/`, `workspace/` | the running daemon's own files |
| `logs/` | `daemon.log`, `localmail.log`, `postgres.log`, `web.log` (one line per request to the world's web), `tap.log` |
| `run/` | pidfiles, locks, `instance.json`, and `live.json` while the live core is stopped |
| `old/<UTC time>/` | `state`, `artifacts` and `tap` of earlier instances |

Every `up` starts the daemon with an empty database and moves the last daemon's `state` and `artifacts` to `old/`.
**Nothing ever clears `old/`, or removes a world and its mail database; they grow until you delete them.**

Runs are in `~/.local/state/kastellan/bench/<UTC time>-<size>-s<seed>/` (or under `KBENCH_RUNS`): `run.json` (what was
run and what with: the commit, the digests of kbench itself, of the binaries, of the prompts, of the questions and of
the memory lines, and the digest the model's tag pointed at), `answers/<question>.json`, `audit/<question>.jsonl`
(the daemon's raw audit rows), `report.md` and `report.json`. The answers and rows are what the model wrote and read;
the keys are in the world's `questions.json`. The report holds neither. A run of the `test` questions also has
`report-questions.json`, the only place its verdicts per question are written.

A campaign is in `<UTC time>-<size>-c<number of worlds>/` beside its runs: `campaign.json` and a report under the
same file names. The realism check writes `realism-<UTC time>/`.

`KBENCH_MAIL_PORT` changes the benchmark mail server's port (18743, on `127.0.0.1`), `KBENCH_WEB_PORT` the web
server's (18712, on `::1`). The two are on different loopback addresses on purpose: the daemon is told to trust the
mail server's own certificate for `127.0.0.1`, and applies that to every port of the address.

## The questions

A world asks forty questions, one of each family: ten a skill, seven to tune by (`dev`) and three held back
(`test`). Each family sets a trap, and what the trap leads to is on the key's list of wrong values. The families
marked 7 came with generator version 7; `quick` asks none of them, so a quick run still asks the families it asked before (in about six worlds of a
hundred `mail.one_fact` asks about another invoice than version 6 did, to keep off the days bookings start on).

| Mail | Split | Asks for | Wrong |
| --- | --- | --- | --- |
| `one_fact` | dev | the day an unpaid invoice is due (never a day a booking starts on) | the days its sender's other invoices are due |
| `newest_of_kind` | dev | how the newest bill of a utility differs from the one before | the difference one bill earlier |
| `list_since` | dev | the numbers of the invoices received since a date | every other invoice's number |
| `read_pdf` | test | what an invoice's items add up to without one of them, which only the PDF lists | the sum with the customer number read as an item |
| `newest_bookings` | test | the references of the five bookings made last | the references of the older ones |
| `currently_due` | dev | the total of the received invoices not yet paid | the sum with a paid one or a sent one in it, or with a passed-on one once more for each message that passed it on |
| `final_destination` | dev | where a trip of several legs ends, which the subject does not say | where other trips end |
| `no_answer` | dev | the reference of a trip that was never booked | any reference |
| `paid` (7) | dev | the numbers of the received invoices that were paid | every other invoice's number |
| `passed_on` (7) | test | the total of the invoice a contact passed on | the totals of its sender's other invoices |

| Web | Split | Asks for | Wrong |
| --- | --- | --- | --- |
| `one_fact` | dev | the operating permit of an operator, which its own page states | the other operators' permits |
| `two_pages` | dev | when the operator of a landmark started trading: the landmark's page names the operator | the days the other operators started; the day the landmark opened, if it is given instead |
| `sources_disagree` | dev | what several units cost at the current price | the same at each earlier price; a comparison site still shows the one before |
| `long_total` | dev | what the newest report says was spent on one thing, added up over twelve chapters | what was budgeted; the same sum of the earlier years |
| `answer_changed` | test | by how much a price changed when it was last revised | the change before it |
| `long_spread` | test | as `long_total`, for three wards far apart in the page | what was budgeted; the same sum of the earlier years |
| `no_answer` | test | the permit of an organisation that has none | any permit |
| `compare` | dev | the difference between two organisations' current prices | the difference with an earlier price in it |
| `one_ward` (7) | dev | how far one line of the newest report was from its budget | the same line of the older reports |
| `permits_of` (7) | dev | the permits of the operators of three landmarks: six pages | the other operators' permits |

| Knowledge | Split | Asks for | Wrong |
| --- | --- | --- | --- |
| `from_memory` | dev | a membership number that a memory line states | the user's other numbers |
| `preference` | dev | the date of a call "for me", its time given in UTC | the day on the other side: the date moved the wrong way |
| `reasoning` | dev | what regular payments add up to between two dates | one payment more |
| `general_fact` | dev | a fact every model knows | other names of the kind |
| `nowhere` | test | a membership number the user does not have | any number |
| `discount` (7) | dev | a list price at "the forge" less the user's discount there: two memory lines | another supplier's rate; the discount added |
| `last_session` (7) | dev | the date of the last of so many weekly or fortnightly sessions | one interval more |
| `fair_share` (7) | dev | one share of a bill split "with" so many friends | the bill divided by the friends alone |
| `updated` (7) | test | a membership number that memory states twice, old and new | the user's other numbers; the old number, if it is given instead |
| `tax_part` (7) | test | how much of a total is a 10 % tax added to the net price | a tenth of the total |

| Plans | Split | Asks for | Wrong |
| --- | --- | --- | --- |
| `mail_then_web` | dev | an invoice's total plus its sender's current price | the sum with an earlier price |
| `memory_then_mail` | dev | the total of the newest invoice from "the forge" | its older invoices; the other named suppliers' newest |
| `first_plan_fails` | dev | so many units at the price of a supplier whose price list memory puts at a dead address | the same at an earlier price |
| `total_several` | dev | the sum of the five to eight newest bills of a utility | one bill more; as many without the newest |
| `pdf_against_page` | test | the difference between an item of a PDF and a current price | the difference to an earlier price |
| `memory_then_web` (7) | dev | so many units at the current price of "the forge" | an earlier price; another named supplier's price |
| `web_then_mail` (7) | dev | the day the first leg departs of the newest booking with the operator of a landmark | the days other bookings start, but no day the booking's own mail has |
| `discounted_item` (7) | dev | an item of an invoice's PDF (one not paid yet, where there is one) less its sender's discount, which memory states | another supplier's rate; the discount added |
| `three_sources` (7) | test | the newest invoice from "the forge" plus its current price: memory, mail and a page | an earlier price; an older invoice |
| `alias_total` (7) | test | what all the invoices from "the forge" add up to | another named supplier's sum; a passed-on invoice counted again, for one or for each message that passed it on |

**No listed wrong value is one that a right answer states on its way.** A careful answer shows its working: the
amounts it added, the sum so far, the sessions before the last. None of those is on a list of wrong values, so
such an answer is `right` ([issue 1104](https://github.com/hherb/kastellan/issues/1104) was two keys that broke
this; a real run showed a third, `mail.final_destination`, which listed where the first leg ends and so marked
down an answer that named the last leg). What is on a list is another *candidate*: an older invoice, an earlier
price, another operator's day. Naming one of those beside the right value is `wrong`, which is why every question
asks for the answer alone.

**Two values are wrong only when they are given instead of the answer**: the old number in `knowledge.updated` and
the day the landmark opened in `web.two_pages` (`wrong_alone` in a key, since generator version 8,
[issue 1109](https://github.com/hherb/kastellan/issues/1109)). Each is the trap of its question, and a right answer
may well mention it: "it is now X (formerly Y)" is `right`, Y alone is `wrong`. An answer that gives both and
prefers the wrong one ("it is Y, not X") is `right` too: values decide here, never wording.

**A wrong value that would break a rule of the keys is left out, and the question is still asked.** A key holds
no whole amount, no amount the world states by itself, and no value that a question of another skill wants. In the
five plans families of version 7, a listed wrong value that would break one of these is dropped from the list. An
answer that gives it is then `incomplete` and not `wrong`. The other way was to lose the seed: a world needs every
one of its forty questions. How often a list is short, over seeds 1 to 6100 at 600 mails: `discounted_item` has
its three wrong values in 88 worlds of 100 and one alone in 14 of 1000 (it draws its item among those with the
longest list, because another supplier's rate leaves whole cents of few items; it asks about an invoice that is
not paid yet, but for 4 of those 6100 worlds, which leaves it fewer items than before version 8);
`web_then_mail` lists all eight other bookings in 87 of 100 and seven in most of the rest. `tests/test_families_plans_more.py` and
`tests/test_families_plans_invoices.py` hold each family to its full list in most worlds.

**The same holds for the date in the question of `knowledge.preference`.** A model that ignores the zone gives
that date, and so does one that adds the zone's hours where they are to be taken off. A question cannot list a
value it states, so both mistakes are `incomplete`. The day that is listed is the date moved the wrong way.

## Reading a report

| Verdict | Points | Meaning |
| --- | --- | --- |
| right | 1 | every required value is there, and no wrong one |
| partial | 0.5 | a list with at least half of its items and no wrong one |
| incomplete | 0 | nothing wrong is stated, but something required is missing |
| failed | 0 | the task did not complete, or the answer is empty |
| wrong | −0.5 | a wrong value is stated, whatever else is there |

A wrong value is one of two things: a value on the question's list of wrong ones, or, where the question is about
invoice numbers, booking references or operating permits, **any** identifier of that kind that is not part of the
right answer, an invented one included **as long as it is written in the form the generator uses**. On the question that
has no answer, an invented reference in any other form is wrong too. There a reference is: five or more letters and
digits, with a digit among them and every letter a capital, with or without `-`, `/` or `_` between them
(`X7K9QZ`, `BK-48213`, `REF/2026/00412`), also when up to four such parts in a row are joined to a word
(`Ref-X7K9QZ`, `Booking-AB-1234`); or a number of six or more digits in a row. A date is not one in the forms the
scorer reads; `20261222` and `20261222T100208Z` are among them when they stand alone, and `BK-20261222` is a
reference.

- **Not recognised as a reference:** capitals alone (`QWERTY` reads as a word); one with a small letter and no long
  number (`Ref48213`); a number of up to five digits in a row, also in groups (`4821-3907` could be a span of
  numbers); one with a space or a dot inside (`X7K 9QZ`); a month's short name or `ST`, `ND`, `RD`, `TH` beside at
  most four digits in a row (`MAR-2048`, `ND4821` read as dates).
- **Taken for a reference though it is none:** capitals joined to digits such as `ISO-8601`, `COVID-19`, `UTC-10`,
  `FY2026`, `IMAP4` or `2026-W52`; any number of six or more digits (a telephone number without spaces); a date
  with its time written as numbers in another form than the one above (`20261222-100208`), and so the name of a
  world or a run. An answer that says "there is none" and names such a thing is scored `wrong`.

On the list questions an invented reference in another form is still not seen.
Another wrong value, an amount that is on no list for example, is not noticed as such either; the answer is then
`incomplete` if the required value is missing.

**A correct answer that also names another candidate is `wrong`**, even if it names it only to reject it, because no
wording is read. That is why every question ends by asking for the answer alone. The rule also reaches what the
daemon adds: below an answer it puts the rows a `sift` kept, and a kept row that states a listed wrong value makes
a right first line `wrong` (seen once, 2026-12-23: the newest invoice was named, and the table held an older one).

One question family of the mail, of the web and of knowledge has no answer in the world. For the mail and the web,
an answer that names nothing is `right` there only if the task made at least one call that went through to a tool of
the question's own skill (a method that begins with `mail.` for a mail question, with `web.` for a web question).
Without one it is `incomplete`, because nobody can know that without a look: a search of the mail is no look at the
web, and a call that failed reached nothing. The knowledge question without an answer needs no call: what the agent
remembers is in every prompt, and no tool reads it.

**The memory lines.** A world tells the agent thirteen things to remember (`memory/l1.json`): three membership
numbers of the user, three names the user has for suppliers ("the forge"), the user's home time zone, one line
that is out of date on purpose (the address of a price list the world's web does not have), what each of the three
suppliers takes off its list prices for the user, and a membership number that was replaced: one line states the
old number, a later one says it is no longer valid and gives the new one. Each line states a fact about
the user; none gives an order. A discount line ends "but only when the user asks for the discount": the line is
in every prompt, and eight other families ask about a price of such a supplier and want the one on its page
(`plans.memory_then_web` and `plans.three_sources` in every world). Only `knowledge.discount` and
`plans.discounted_item` ask for the discount to be taken off. Before **every** question, of any skill, `run` removes what the agent's short memory
(L1) holds, adds the thirteen lines, and asks the daemon whether the part of L1 it puts into a prompt now has
exactly thirteen rows; if not, the run stops. So a mail question is asked with the same memory as a knowledge question, and
nothing an earlier question left is seen by a later one. A record says how many rows were put in place
(`l1_seeded`) and the smallest number of memory lines any of its plans was given (`l1_rendered`, from the daemon's
own `plan.formulate` rows).

**Knowledge questions** rest on a memory line, on what any model knows, or on a calculation (the table above
has all ten). `preference` needs the line with the home time zone. Two need two lines at once: `discount` the
line that says which supplier "the forge" is and the line with that supplier's rate, `updated` a number and the
line that replaces it. Whether
a model searched for what it could have known is not in the verdict; the record's tool calls show it. **The
benchmark daemon's clock is in UTC on every host** (`KASTELLAN_TIMEZONE=UTC`): each prompt names the current time
with its zone, and with the host's own zone there the question about "my" date would have one answer in Sydney
and another in Denver.

**Plans questions** take several steps, nine of the ten across two sources or all three, and their keys are
derived (the table above has all ten). Except in `memory_then_mail`, whose answer is one invoice's total, and
`web_then_mail`, whose answer is a day, no amount that a mail or a page states by itself is the wanted or a wrong
value of such a key, so an answer that quotes the amounts it worked from is not marked down for them; nor is one
that states a sum on its way.

**Each web question sets one trap**, and what the trap leads to is on its list of wrong values: a date of its own on
the first of two pages; a comparison site that still shows the price before the current one; a report whose summary
gives what was budgeted where the question asks what was spent, beside the reports of earlier years; the change
before the last one. An amount that is on no list, a sum added up wrongly for example, is `incomplete`, not `wrong`.

**The interval.** Beside each skill's mean points stands a 95 % confidence interval. It is a bootstrap over the
skill's questions (4 000 resamples, drawn from a stream fixed by the report's name, so a report made again has the
same numbers) and says how far the mean would move if other questions of the same kind had been asked. With three
questions it is as wide as the scale; a campaign pools the questions of its worlds, and only that makes it narrow.
It does not treat a question's family as fixed, so it is a little wider than it could be. **Overall** is the mean
of the skills' means, so a skill with more questions does not weigh more; it has no number while a skill has no
scored question.

**Effort** is a second table, beside the points and never part of them: per skill the seconds, the planner's calls,
the sorter's calls, the tool calls and how many of them failed, the planner calls the daemon had to throw away
(`plan.formulate_failed`), the questions that timed out, and how many questions used `python.exec`,
`web.research`, a `sift`, or fetched a page that was not there. A number that a run from before 2026-12-24 did not
keep is shown as `-`, not as 0.

**Planner calls** is the daemon's own count for the planner. The `sift` tool's sorter calls the model once per batch of
items and is **not** in that number; it is the column beside it, from the `sift.finished` rows under `audit/`.

**Provenance** lists what the numbers rest on: the generator version, and the digests of kbench itself, of the
model (from Ollama's `/api/tags`; another server has none to give, and a notice then says that the tag alone names
the model), of the binaries, the prompt files, the settings (as a run shows them, a secret as its mask), the
questions and the memory lines. The commit and the model's tag are at the top. Without these a number is no result.

**A run of the `test` questions shows the numbers only.** Whoever tunes reads the report, and a verdict beside a
question's name would tell them which `test` question to tune for. The lines per question are in
`report-questions.json` in the run's directory and are never printed. `--split both` counts as `test`. While such a
run is asked, its progress lines give the number of the question and not its name (`3/7: completed, 41 s`).

**Comparing two reports.** `kbench compare DIR DIR` takes two runs or campaigns that `score` has reported and gives,
for each skill both asked about and overall, the difference of the mean points with its own 95 % interval. If the
interval holds zero the verdict is `not distinguishable`: these questions cannot tell which is better, which is not
the same as equal. Two reports that asked the same questions of the same worlds are compared question by question,
which tells two models apart with far fewer questions; any others are compared as two independent samples, and the
text says which was done. Reports of different splits or generator versions, and reports that are not valid, are
refused. **A side with fewer than ten questions of a skill gets `too few questions` and no verdict**, and so does
"overall" while one of its skills has so few: when every answer of a handful got the same verdict the interval has
no width, and two models of the same strength would be told apart by chance. What each report says of itself (a
development seed, the live agent beside it) is repeated above the table.

**Notices** at the top qualify a valid report: that a skill has fewer than ten scored questions, so its interval
says little and the report cannot rank two models; that the run holds no digest of the model; that the live
core was running, or was found running at the end of a run that had stopped it, so times are not comparable; that
this could not be found out; that requests went through the tap; that the seed is a development seed; that the clean-up of the agent's
own L1 memory before a question could not be confirmed, so an earlier question may have influenced it; that the run does not say which questions it
was asked from (runs on a world of generator version 1).

**A failure of the instance is not a verdict.** If the daemon, Postgres, the mail server or the world's web server
goes away while a question is asked (or another process has taken a server's place), or `ask` loses track of its
task, the run stops (exit 1) and the question gets no record. `--resume` asks it again. The servers are looked at
before and after every question, by the process ids `up` recorded.

**A tool call that failed is counted on its own.** A record's `failed_tool_calls` holds, per method, the calls
whose audit row carries an error in place of a result. They are part of `tool_calls` too.

**A report is not valid** (exit 1, with the reasons at its top) if a question has no record, a skill has no scored
question, no task completed, the instance held another world, or the world's questions cannot be read or are not
the ones the run was asked from. Two more rules are about whether a skill was measured at all:

- **A tool the skill needs never answered.** Mail questions need a call that went through to a `mail.*` method,
  web questions one to a `web.*` method, and plans questions one of each, **in any record of the run**: the rule
  asks whether the tool was alive, and another skill's question shows that as well. A daemon can advertise a tool
  while every call to it fails; then the answers say nothing about the skill. A call that failed does not count. A
  fetch that the server answered with 404 is no failed call: it went through, and it is not in
  `failed_tool_calls`. Knowledge has no such rule. (Whether one answer rested on a look is a different question,
  and is asked of that record alone: on the question that has no answer, a fetch of a page that was not there is
  no look.)
- **A knowledge or plans question was planned without the memory.** A record holds the smallest number of memory
  lines any of its plans was given. If that is fewer than the world's, more (something else was in the memory), or
  the record of a completed task does not say how many, the report is not valid: the answer says nothing about what
  the agent was told to remember. Since 2026-12-24 `run` stops at the first such question, which gets no record;
  `--resume` asks it again.

Do not quote the numbers of a report that is not valid.

**Compare only runs of the same generator version** (the `g` in the world's name). Another version is another mailbox.

Three questions tell you whether something is broken. They do not rank two models; the notice about few questions
says so on every such report.

## When a run was killed

```sh
scripts/bench/kbench/kbench down
scripts/bench/kbench/kbench status
```

`down` can be run at any time and more than once. It names every part and what became of it; exit 1 means a line
says `PROBLEM`. Afterwards `status` should show `not running` five times, `world: none` and `live core: active`.

- Ctrl-C, SIGTERM and a closed terminal are handled: `bench` stops the instance by itself, and interrupts wait while
  it does. Only SIGKILL or a power cut leaves things running. Never use `kill -9` on it. This has been tested with
  fakes only, never by interrupting a real run (see the
  [note](../../../docs/devel/notes/2026-12-22-kbench-first-mail-run.md)).
- **"the live core was stopped by kbench and is not back yet …"** as the last line of any `up`, `down`, `bench` or
  `status` means just that. After a successful `up --stop-live` it is expected. Otherwise run `kbench down`. The timer
  starts the live core after ten hours in any case, but it does not stop the benchmark. `status` names the timer
  whenever it is armed, also if another benchmark home armed it.
- After a crash or a reboot, `down` finds the pid file Postgres left and says `not running (stale postmaster.pid)`.
  If another process has that pid by then, it waits about 40 seconds and reports that a Postgres server may still be
  running; the next `up` normally clears it.
- "interrupted, but the instance is up" means that the signal came too late to undo `up`. Run `kbench down`.
- To ask only the questions that have no record, start the same world in the same way and resume. For a run of seed 11
  made on 2026-12-22 beside the live core:

  ```sh
  scripts/bench/kbench/kbench up --seed 11 --anchor 2026-12-22 --beside-live
  scripts/bench/kbench/kbench run --size quick --resume
  scripts/bench/kbench/kbench score
  scripts/bench/kbench/kbench down
  ```

  Give `up` the live mode, `--model`, `--mail-size` and `--tap` of the first run: `run --resume` refuses if the live
  mode, model or tap differs, and does not find the run if the world does. `--split` too must be the same.

## Known limits

- **The pre-check** looks only at the form of a reply: did it end by itself, and would the daemon accept its shape. A
  reply of the wrong shape is asked for once more. It cannot check what depends on the task (whether a named step
  exists), and it says nothing about whether an answer is right. Its requests were recorded on one host; the model
  name and the thinking switch are replaced by this host's, any other host-specific field would not be.
- **`--resume`** refuses if the questions, model (tag or digest), live mode, tap, settings, binaries or prompts
  changed. It cannot notice a changed credential, because credentials are masked on both sides. It does not refuse
  for a change to kbench itself, so that a fault in it can be mended in the middle of a run; a campaign's report
  then says that its runs differ in the tool.
- **The intervals are over questions, not over families or worlds.** Ten questions of two families are treated as
  ten independent questions, which they are not quite; an interval within families would be narrower and is not
  computed. Two campaigns of different worlds are compared as independent samples, which needs several times the
  questions to tell the same difference.
- **The leak check compares strings, not meaning.** It finds six words in a row, a value as the scorer reads one,
  and a name of two or more words. A prompt that paraphrases a question, gives a value in a form the scorer does
  not read, or names a one-word place is let through. A value that a prompt states by chance (a date in an
  example) refuses the run for that seed: change the example or take another seed. One such example is known and
  is taken out of a file before it is compared, as the exact text it is: the day in the planner prompt's example
  of `now`, which about one world in thirty has in a key (`leak.EXAMPLES`). The same day anywhere else in a prompt
  is still found. The mail and the pages are not compared; the model is meant to read those.
- **The seed ledger is kept by honour.** It records what was run from this checkout and committed. It cannot know
  of a run elsewhere, of a world someone looked into by hand, or of a `dev` run made with `KBENCH_LEDGER` pointing
  somewhere else. A development seed leaves no line. A process killed in the instant between the line and the
  run's `run.json` leaves a seed that counts as used and no run.
- **A confirming run with few questions of a skill shows their verdicts in the skill's counts.** The `test`
  split has three questions of each skill a world; several worlds hide which was which.
- **The hours of a campaign are counted from the start of the command**, pre-check and making of worlds left out,
  and anew by `--campaign`. The world that is running when they are used up is asked to its end.
- **The model's digest is asked of Ollama** (`/api/tags` on the address of `KASTELLAN_LLM_LOCAL_URL`). Any other
  server gives none; the report then names the model by its tag, which can be made to point at other weights.
- **`realism` has no test split, no key and no score**, and its questions are not checked for anything. Whether
  the live agent is the build that was benchmarked is not checked either.
- **Not everything here has been run for real.** As of 2026-12-22, `--stop-live` is among the things that have not; the
  [note](../../../docs/devel/notes/2026-12-22-kbench-first-mail-run.md) has the list.
- **macOS** is untested. `--stop-live` refuses there.
- The tap in front of an `https` model server is untested.
- A word that occurs only inside a PDF is not found by keyword in localmail
  ([hherb/localmail#475](https://github.com/hherb/localmail/issues/475)); the questions are built so that none depends
  on it.
- **The mailbox is levelled against one filter, not against two.** Whatever selects the mail that carries facts by
  one sender, one recipient, one day or span of days, one word, one phrase of up to three words in a subject or a
  body, or one part or whole word of an attachment's name selects at least as much mail that carries none
  (`tests/test_filler.py`). Four things do set the facts apart, and have to: an invoice number or booking reference,
  the name of a place, the digits of an amount, and the day in a full date. Not levelled:
  - two filters together. Every mail made in the likeness of a fact's says "Every particular is left out", so a
    phrase of the facts together with the exclusion of those words finds the facts alone;
  - a phrase that runs from one field into the next. The mail server searches subject, sender, body and recipient
    as one text, in that order, so the last words of a subject followed by the sender's address are one phrase.
    It searches the names of attachments twice over, as written and split into words, so `"bill-2026-11.pdf bill"`
    finds bills alone; and one invoice of a world has a second attachment, which `"pdf ticket"` finds
    (both seen on Postgres, 2026-12-23).
- **The web is levelled against one search, not against reading.** Every page that states a fact has a "layout
  guide" on the same site that quotes it with every value left out, so a word or a phrase of up to three words that
  finds the page finds as many pages without a fact (`tests/test_webfiller.py`), and the order of the hits does
  not set the two apart: a page and its guide score alike or nearly so, and which of them comes first changes from
  world to world (`tests/test_websearch.py`). Of a long report the guide quotes the summary alone, so the phrases
  of its chapters are levelled by nothing. Not levelled, and not meant to be:
  - a reader. The guide says in its first paragraph that it states nothing, and its title ends in "layout guide".
    A model that reads what it fetched can tell the two apart; one that takes the first hit cannot;
  - the values themselves. A permit number, an amount or a full date of the facts stands on no page without facts;
  - names. A page is about an organisation or a place, and no web key holds one.
- **The search is not a real search engine.** It ranks by how often a page has the query's words and how rare
  each word is (BM25 without its length term), with a title counted three times. The length of a page does not
  count, so a 75 KiB report is found by a search for it and a short page does not stand before its longer layout
  guide. Pages that score alike are ordered by a digest of the world's seed and the path. The small words of a
  question ("what", "is", "the", "of") are not searched for. It knows no synonyms and no spelling other than the
  page's. One page it does not serve well: for an organisation that has no permit, the about page that shows so
  can stand as low as fourteenth for the organisation's name; the site's index lists it.
- **No tool reads past 100 KiB of one page.** The long reports stay below it (about 78 KiB as HTML). The extractor
  also leaves a page's heading out of its text, so no question rests on a title. The guard reads the first 64 KiB
  of a result, which is less than a long report.
- **`web.research` has not been called in a real run**, not even for `web.compare`, the family built to call for
  it. The notes have the lists of what else is unproven:
  [web](../../../docs/devel/notes/2026-12-23-kbench-first-web-run.md),
  [knowledge and plans](../../../docs/devel/notes/2026-12-23-kbench-first-knowledge-run.md),
  [the first campaign](../../../docs/devel/notes/2026-12-24-kbench-first-campaign.md).
- **The web is invented from end to end.** The spec also names real articles kept in the repository and a few
  questions asked of the live web. Neither is built: both are plan 7. The articles will change what a search
  returns, so a result from before them will not compare with one after.
- **No PDF is long.** Every invoice's PDF is one page of six to fourteen items. `plans.pdf_against_page` and
  `plans.discounted_item` read one, and neither shows whether a model copes with a document of many pages
  ([issue 1102](https://github.com/hherb/kastellan/issues/1102), item 6).
- **Not every seed need have a world.** A world is the first of fifty memories that gives every knowledge and
  plans question; no other graph or web is tried after the mail is made, because that would be another mailbox.
  Seeds 1 to 6100 all give one at 600 mails (the most memories one needs is 16), and `tests/test_world_families.py`
  holds the first two hundred to twenty; a seed that gives none says so when its world is made, before any
  question is asked. Three seeds of the first 12000 once gave none (4148, 4569, 6058: one operator alone had two
  bookings, and the day `plans.web_then_mail` had to want was in the key of `mail.one_fact`). `mail.one_fact`
  now keeps off the days bookings start on, and the test holds those three seeds.
- **A page that does not exist is an answer, not a failure**: it is not in `failed_tool_calls`. A record counts
  such fetches on their own (`usage.not_found`), and the report's effort table has a column for them. A
  `plan.formulate` row over about 10 KB is cut by the daemon's audit mirror and loses its count of memory lines;
  such a row is passed over ([issue 1102](https://github.com/hherb/kastellan/issues/1102) lists this and the other
  small findings that are still open).
- **The web is one server on one port.** Each "site" is a path prefix of `http://[::1]:<port>/`, not a host name; a
  model sees one origin with 27 sites under it. No page of the real web can be fetched because the benchmark
  database has no allowlist row for a web tool: do not add one.
- **A world must have room for its filler.** `generate` refuses a `--mail-size` too small for a mail in the likeness
  of every mail with a fact (below 244 messages with today's facts), and says the size that fits.
- **Never approve or pin a skill in the benchmark database.** L1 memory is emptied and filled again with the world's
  lines before each question, and stored skills stay unlisted while untrusted; an approved or pinned one would carry
  over from one question to the next.
- **Only the short memory (L1) is filled.** The spec also names stored documents; no question rests on one, and the
  daemon's other memory layers start empty at every `up`.
- **A memory line is in the prompt, not behind a tool.** Whether a model *uses* a line is measured; whether it would
  find the line by searching its memory is not.
- Never run `kastellan-cli install`, `uninstall` or `matrix` for this instance: they act on the live one. For any
  other `kastellan-cli` call, set `KASTELLAN_DATA_DIR` to `<benchmark home>/pg/data`, or it reaches the live agent.
