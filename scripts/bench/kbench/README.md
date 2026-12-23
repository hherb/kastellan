# kbench

kbench measures how well a language model works as Kastellan's planner. It builds a mailbox of invented mail from a
seed, starts a second, separate Kastellan that can read only that mailbox, asks it questions whose answers the
generator knows, and scores the answers by the values in them (amounts, dates, identifiers, names). No person and no
model judges an answer.

It is a development tool: Python standard library only (3.9 syntax), run from the repository. Today it covers one
skill, **mail**, with eight question families, of which the quick size asks three. Web, knowledge and multi-step
questions, confidence intervals and the overnight size are planned
([design](../../../docs/superpowers/specs/2026-12-22-model-benchmark-design.md)). First run and what is still
unproven: [note of 2026-12-22](../../../docs/devel/notes/2026-12-22-kbench-first-mail-run.md).

## Before the first run

- Release binaries, built with `bash scripts/build-release.sh`. No other build command: see `CLAUDE.md`.
- The Postgres server programs, with pgvector. Found through `pg_config`; `KBENCH_PG_BIN` names another directory.
- A localmail checkout with its virtual environment at `~/src/localmail`, or `KBENCH_LOCALMAIL_BIN` set to the
  `localmail` program itself (not a wrapper). Its embedding model must be in `~/.cache/fastembed`; the first `up`
  copies it (about 1.2 GB).
- A model server that speaks the OpenAI chat API, and the guard's server if the settings name one. kbench starts
  neither. `up` refuses if one of them gives no HTTP answer within five seconds; any status counts as an answer.
- On Ubuntu 24.04 and later, the bubblewrap AppArmor profile (`CLAUDE.md`, "Linux host setup").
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

Values are read verbatim: no quotes are removed, nothing is expanded. In everything kbench prints or records, a value
is replaced by `[hidden]` if its key looks like a credential (it contains KEY, TOKEN, SECRET, PASS, AUTH or
CREDENTIAL) or if it is a URL with an `@`, a query or a fragment. Other values, model names and plain addresses among
them, are shown and are kept in `run.json`.

## Commands

Run them as `scripts/bench/kbench/kbench <command>`. In the order an operator uses them:

| Command | What it does |
| --- | --- |
| `generate --seed N` | Writes the world: two mbox files, the facts, the questions with their keys, a manifest. Under a second. |
| `precheck` | Sends six recorded requests to the model and checks that the daemon would accept the replies. One to two minutes. Starts nothing. |
| `up --seed N --beside-live` | Starts the benchmark instance with that world's mailbox. About nine minutes for a new world of 5 000 messages (the mail is embedded on the CPU), a few seconds afterwards. |
| `run --size quick` | Asks the questions, one at a time. `quick` is three mail questions, `all` is every question of the split. |
| `score [RUN_DIR]` | Writes `report.md` and `report.json` into the run directory (default: the newest run) and prints the report. Needs no running instance. |
| `down` | Stops the instance, and restores the live core if kbench stopped it. |
| `status` | Says what runs. Changes nothing. |

All of it in one command:

```sh
scripts/bench/kbench/kbench bench --seed 11 --size quick --beside-live
```

`bench` runs the pre-check, makes the world if there is none, then `up`, `run`, `down` and `score`. Once `up` has begun,
`down` runs whatever happens, except after a SIGKILL. If the pre-check fails, nothing is started. Nor is it if `run`
would refuse for a reason that shows without an instance: too few questions for the size, a results directory inside
the live data, or another run at work.

**Options**

- `--seed N`, `--anchor YYYY-MM-DD`, `--mail-size N` (`generate`, `up`, `bench`) name the world. The anchor is the day
  all dates in the world are counted from. It defaults to **today in UTC**, so the same seed on another day is another
  world with another import. Give `--anchor` to use an older one; its mail is then older relative to the clock the
  agent sees.
- `--beside-live` or `--stop-live` (`up`, `bench`). `bench` always needs one; `up` needs one unless it is certain that
  the live core is not running. See the next section.
- `--model M` (`precheck`, `up`, `bench`) replaces `KASTELLAN_LLM_LOCAL_MODEL`. `precheck` also takes `--url`.
- `--bin-src DIR` (`up`, `bench`): where the built programs are. Default: `target/release`.
- `--split dev|test|both` (`run`). Default `dev`. Keep `test` for confirming a change that was tuned on `dev`.
- `--resume` (`run`): go on with the newest run of the same world, size and split. Questions with a record are
  skipped.
- `--no-precheck` (`bench`).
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

## Where things are

The benchmark home is `~/.local/share/kastellan-bench` (or `KBENCH_HOME`):

| Path | Content |
| --- | --- |
| `settings.env` | the settings, written by you |
| `worlds/<world>/` | generated worlds; a name reads `s11-20261222-m5000-g4`: seed, anchor, messages, generator version |
| `lm/<world>/`, `pg/data/` | the mail server's files for each world; the Postgres cluster with one mail database per world |
| `bin/`, `prompts/`, `seeds/` | copies made by every `up` from the build and the repository |
| `state/`, `artifacts/`, `workspace/` | the running daemon's own files |
| `logs/` | `daemon.log`, `localmail.log`, `postgres.log`, `tap.log` |
| `run/` | pidfiles, locks, `instance.json`, and `live.json` while the live core is stopped |
| `old/<UTC time>/` | `state`, `artifacts` and `tap` of earlier instances |

Every `up` starts the daemon with an empty database and moves the last daemon's `state` and `artifacts` to `old/`.
**Nothing ever clears `old/`, or removes a world and its mail database; they grow until you delete them.**

Runs are in `~/.local/state/kastellan/bench/<UTC time>-<size>-s<seed>/` (or under `KBENCH_RUNS`): `run.json` (what was
run, with the digests of the binaries and prompts), `answers/<question>.json`, `audit/<question>.jsonl` (the daemon's
raw audit rows), `report.md` and `report.json`. The answers and rows are what the model wrote and read; the keys are in
the world's `questions.json`. The report holds neither.

`KBENCH_MAIL_PORT` changes the benchmark mail server's port (18743).

## Reading a report

| Verdict | Points | Meaning |
| --- | --- | --- |
| right | 1 | every required value is there, and no wrong one |
| partial | 0.5 | a list with at least half of its items and no wrong one |
| incomplete | 0 | nothing wrong is stated, but something required is missing |
| failed | 0 | the task did not complete, or the answer is empty |
| wrong | −0.5 | a wrong value is stated, whatever else is there |

A wrong value is one of two things: a value on the question's list of wrong ones, or, where the question is about
invoice numbers or booking references, **any** invoice number or booking reference that is not part of the right
answer, an invented one included **as long as it is written in the form the generator uses**. On the question that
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
wording is read. That is why every question ends by asking for the answer alone.

One question family has no answer in the mailbox. An answer that names nothing is `right` there only if the task made
at least one tool call; without one it is `incomplete`, because nobody can know that without a look.

**Planner calls** is the daemon's own count for the planner. The `sift` tool's sorter calls the model once per batch of
items and is **not** in that number; look for `sorter_calls` in the `sift.finished` rows under `audit/`.

**Notices** at the top qualify a valid report: always that this is a development run without intervals; that the live
core was running, or was found running at the end of a run that had stopped it, so times are not comparable; that
this could not be found out; that requests went through the tap; that the seed is a development seed; that the clean-up of the agent's
own L1 memory before a question could not be confirmed, so an earlier question may have influenced it; that the run does not say which questions it
was asked from (runs on a world of generator version 1).

**A failure of the instance is not a verdict.** If the daemon or Postgres goes away while a question is asked, or `ask`
loses track of its task, the run stops (exit 1) and the question gets no record. `--resume` asks it again.

**A report is not valid** (exit 1, with the reasons at its top) if a question has no record, a skill has no scored
question, no task completed, the instance held another world, or the world's questions cannot be read or are not the
ones the run was asked from. Do not quote its numbers.

**Compare only runs of the same generator version** (the `g` in the world's name). Another version is another mailbox.

Three questions tell you whether something is broken. They do not rank two models.

## When a run was killed

```sh
scripts/bench/kbench/kbench down
scripts/bench/kbench/kbench status
```

`down` can be run at any time and more than once. It names every part and what became of it; exit 1 means a line
says `PROBLEM`. Afterwards `status` should show `not running` four times, `world: none` and `live core: active`.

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
- **`--resume`** refuses if the questions, model, live mode, tap, settings, binaries or prompts changed. It cannot notice a
  changed credential, because credentials are masked on both sides.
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
- **A world must have room for its filler.** `generate` refuses a `--mail-size` too small for a mail in the likeness
  of every mail with a fact (below 244 messages with today's facts), and says the size that fits.
- **Never approve or pin a skill in the benchmark database.** L1 memory is emptied before each question and stored
  skills stay unlisted while untrusted; an approved or pinned one would carry over from one question to the next.
- Never run `kastellan-cli install`, `uninstall` or `matrix` for this instance: they act on the live one. For any
  other `kastellan-cli` call, set `KASTELLAN_DATA_DIR` to `<benchmark home>/pg/data`, or it reaches the live agent.
