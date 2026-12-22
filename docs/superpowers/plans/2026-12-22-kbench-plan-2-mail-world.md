# kbench plan 2: the generated mail world, runner and scorer

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** One command generates a fictional mailbox with its questions and answer keys, stands up an isolated
benchmark instance holding it, asks the mail questions through the real system, and scores the answers without
reading their wording.

**Architecture:** A Python tool, standard library only, under `scripts/bench/kbench/`. A seeded generator builds one
fact graph and renders it as two mbox files, and derives every answer key from the same graph. An instance module
starts a second Kastellan daemon and a second localmail from a clean environment, following the recipes plan 1's
spikes proved by hand. A runner asks each question with `kastellan-cli ask` and keeps the answer and its audit
rows; a scorer matches normalised values against the key.

**Tech Stack:** Python 3.9+ standard library; `unittest`; the existing `kastellan`, `kastellan-cli` and
`kastellan-db-init` binaries; Postgres 18; localmail (server 0.3.0, API 1.6) as an external program.

**Spec:** `docs/superpowers/specs/2026-12-22-model-benchmark-design.md` (§5 mail, §7, §9, §10 step 2). Read with it:
`docs/devel/notes/2026-12-22-kbench-spikes.md`, which holds both recipes and every measured fact this plan relies on.

**This is plan 2 of 5.** It depends on PR #1095 (plan 1) being merged. Plans 3 to 5 (web surface; knowledge and
plans families; full size and reporting) are each written when the one before has landed.

## Calls in this plan that differ from the spec

The spec is the authority; these four points depart from its letter, each for a stated reason. The operator can
overrule any of them before execution.

1. **`up` stops `kastellan-core.service`, not `kastellan.target`.** The target also holds `kastellan-guard.service`,
   and the benchmark daemon uses that guard by URL. A stopped guard times out, and a guard timeout fails open, so
   stopping the target would give an unscreened run. Stopping the core alone removes the live instance's load and
   leaves the guard "as deployed" (§7).
2. **`--beside-live` exists.** `up` refuses to start while the live core is active unless `--stop-live` or
   `--beside-live` is given. A beside-live run is stamped in the report as not comparable on time. It is what
   development and the unit of work in Task 8 use; the spike ran this way.
3. **A one-shot `kbench bench` command owns the whole lifecycle** (up, run, down, score) so that the live core is
   restarted on exit, error and interrupt by one process. `up`, `run`, `down` and `score` stay callable alone.
4. **Left for plan 5:** bootstrap intervals, the seed ledger, the prompt leak check, hidden `test`-split answers and
   the full provenance block. A plan 2 report says at its top that it is a development run and not a result.

## Global Constraints

- **Standard library only, Python 3.9 syntax.** No third-party import anywhere under `scripts/bench/kbench/`. Every
  module starts with `from __future__ import annotations`; no `match`, no `X | Y` evaluated at run time.
- **No Rust change.** This plan touches no crate. If a step seems to need one, stop and raise it.
- **The generator is deterministic.** No model, no wall clock, no `random` module, no `hash()`, no `os.urandom`, no
  `uuid` in `rng.py`, `pdf.py`, `mbox.py`, `facts.py`, `mail.py`, `families/` or `world.py`. All choice goes through
  `rng.Stream`. The same `(seed, anchor, mail_size, GENERATOR_VERSION)` gives byte-identical files on any host.
- **All world dates are offsets from the anchor date.** No message is dated later than anchor − 3 days, and no date
  in the fact graph lies within 3 days either side of the anchor (a trip may depart after it). No answer key depends
  on a message dated within 2 days of a date named in its question.
- **Nothing in the score reads wording.** Verdicts come from normalised values only (§7).
- **Every amount in a key has non-zero cents**, so a year, a count or a time in an answer can never match one. A
  world whose keys cannot meet this, or any other family rule, is rebuilt with the next `attempt` number (Task 5);
  it is never patched by hand and the seed is never changed.
- **The instance never touches live data.** Every path it writes is under the benchmark home
  (`~/.local/share/kastellan-bench`, or `KBENCH_HOME`) or under `~/.local/state/kastellan/bench/`. Every
  `kastellan-cli` call sets `KASTELLAN_DATA_DIR`. It never runs `kastellan-cli install`, `uninstall` or `matrix`. It
  never connects to the live Postgres cluster or the live localmail. It reads `~/.config/kastellan/` only to hash
  files for the restore check, and never writes there.
- **It stops only what it started:** a process is signalled only when its pidfile exists and the running process's
  executable path is the one recorded.
- **`--stop-live` needs the operator's go-ahead at the time it is used.** No automated test calls the real
  `systemctl`; `live.py` takes its command runner as a parameter.
- **Environment values are passed verbatim.** A JSON value keeps its quotes (the spike's `xargs` launcher stripped
  them and the daemon refused the key).
- **Binaries come from `scripts/build-release.sh`**, copied into the benchmark home. No hand-run `cargo build
  --release`.
- **localmail is not modified.** A word that occurs only inside a PDF is not keyword-searchable today
  (hherb/localmail#475), so every question's subject must be findable through a subject line, a sender, a body or
  a file name.
- AGPL-compatible only; nothing is added. Commits end with the attribution line the session gives. No push without
  the operator asking.

## Review Focus

1. **A pidfile left by a crashed run whose pid now belongs to another program.** Expected: `down` does not signal
   it, removes the stale pidfile and says so. (Task 7)
2. **A settings file holding an instance key**, for example `KASTELLAN_DATA_DIR` pointing at the live cluster.
   Expected: refused with the key named, before anything starts. (Task 7)
3. **A question whose task parks on an operator ask, or runs past the ceiling.** Expected: the task is cancelled,
   the verdict is `failed`, and the run goes on to the next question. (Task 9)
4. **A run that crosses UTC midnight**, so the audit mirror rolls to a new file. Expected: the runner still finds
   the task's `task.finalize` row. (Task 9)
5. **An answer giving a required value in another common form** (`$1,284.37`, `AUD 1284.37`, `14 Dec 2026`,
   `December 14, 2026`, `14/12/2026`). Expected: matched. And a completed task with a blank answer on the
   no-answer question. Expected: `failed`, not `right`. (Task 6)

---

## File structure

All under `scripts/bench/kbench/` unless a path says otherwise.

| File | Responsibility |
| --- | --- |
| `kbench` | bash launcher: `exec env PYTHONPATH="<scripts/bench>" python3 -m kbench "$@"` |
| `__init__.py` | `GENERATOR_VERSION = 1` |
| `__main__.py` | argument parsing and dispatch only |
| `rng.py` | the one source of seeded choice |
| `pdf.py` | text PDF writer and its inverse |
| `mbox.py` | deterministic message and mbox writer |
| `facts.py` | the fact graph: dataclasses and `build_graph` |
| `mail.py` | graph → messages, including the traps and the noise |
| `families/__init__.py`, `families/mail.py` | question families and key derivation |
| `world.py` | `generate`, the manifest, `verify` |
| `normalise.py` | finding amounts, dates, identifiers and names in an answer |
| `score.py` | verdicts, scores, the report, the "it ran" checks |
| `instance.py` | paths, settings, environments, binaries, pidfiles, Postgres |
| `live.py` | stopping and restoring the live core |
| `localmail.py` | the benchmark localmail |
| `audit.py` | reading the audit mirror |
| `runner.py` | the question loop |
| `tap.py`, `precheck.py`, `precheck/*.json` | recording proxy, pre-check, its request fixtures |
| `tests/test_*.py` | `unittest` suites, one per module |
| `README.md` | how to run it |

---

### Task 1: skeleton, the seeded stream, and a test run that proves it ran

**Files:**
- Create: `scripts/bench/kbench/{kbench,__init__.py,__main__.py,rng.py,tests/__init__.py,tests/test_rng.py,tests/test_syntax.py}`
- Modify: `.github/workflows/linux-check.yml` (new job `kbench-unit`)

**Interfaces:**
- Produces: `rng.Stream(seed: int, name: str)` with `u32() -> int`, `below(n: int) -> int`, `pick(seq) -> item`,
  `shuffle(seq) -> list` (a new list, Fisher–Yates from the last index down), `cents(lo: int, hi: int) -> int`.
- Produces: the test command every later task uses:
  `cd scripts/bench && python3 -m unittest discover -s kbench/tests -t . -v`.

`Stream` is defined exactly so that it is stable across Python versions: the i-th block is
`sha256(f"{seed}/{name}/{i}".encode()).digest()`, `u32` is its first four bytes big-endian, and `i` starts at 0 and
rises by one per `u32`. `below(n)` draws `u32` until the value is under `(2**32 // n) * n` and returns it modulo
`n`. `cents(lo, hi)` returns `lo + below(hi - lo)`, drawing again while the result is a multiple of 100.

- [ ] **Step 1: Write the failing tests**

```python
# tests/test_rng.py
class StreamTest(unittest.TestCase):
    def test_u32_is_pinned(self):
        s = Stream(1, "a")
        self.assertEqual([s.u32(), s.u32(), s.u32()], [210463409, 3048987438, 3356486519])
        self.assertEqual(Stream(2, "a").u32(), 1500875071)
        self.assertEqual(Stream(1, "b").u32(), 4041013977)

    def test_below_is_pinned(self):
        s = Stream(7, "pick")
        self.assertEqual([s.below(10) for _ in range(8)], [7, 4, 8, 6, 1, 7, 2, 3])

    def test_cents_never_whole_units(self):
        s = Stream(3, "c")
        self.assertTrue(all(s.cents(10000, 500000) % 100 for _ in range(2000)))

    def test_shuffle_keeps_the_items_and_the_input(self):
        src = list(range(50)); out = Stream(5, "s").shuffle(src)
        self.assertEqual(sorted(out), src); self.assertEqual(src, list(range(50))); self.assertNotEqual(out, src)
```

```python
# tests/test_syntax.py — the tool must parse as Python 3.9 and import nothing outside the standard library
class SyntaxTest(unittest.TestCase):
    def test_every_module_parses_as_3_9_and_has_the_future_import(self):
        for path in sorted(PKG.rglob("*.py")):
            src = path.read_text(encoding="utf-8")
            ast.parse(src, feature_version=(3, 9))
            if src.strip():
                self.assertIn("from __future__ import annotations", src, path)

    def test_generator_modules_import_no_source_of_nondeterminism(self):
        banned = {"random", "time", "uuid", "secrets", "datetime.datetime.now"}
        for name in GENERATOR_MODULES:   # rng, pdf, mbox, facts, mail, families.mail, world; skip a missing file
            ...  # walk the ast: no `import`/`from` of random, time, uuid, secrets; no attribute call `.now(`, `.today(`, `urandom(`
```

- [ ] **Step 2: Run them and see them fail**

Run: `cd scripts/bench && python3 -m unittest discover -s kbench/tests -t . -v`
Expected: import errors for `kbench.rng`.

- [ ] **Step 3: Write `rng.py`, the launcher, and a `__main__.py`** whose `main(argv)` builds an `argparse` parser
with the sub-commands `generate`, `precheck`, `up`, `run`, `score`, `down`, `status`, `bench`, each printing
`kbench <name>: not built yet` and returning 2 until its task replaces it. `kbench --version` prints
`kbench generator <GENERATOR_VERSION>`.

- [ ] **Step 4: Run the tests and see them pass**

Expected: `Ran 6 tests` … `OK`.

- [ ] **Step 5: Add the CI job.** In `.github/workflows/linux-check.yml`, a job `kbench-unit` ("kbench unit tests
(stdlib only)") on `ubuntu-latest`: checkout, then

```yaml
      - name: unittest, with a positive control
        working-directory: scripts/bench
        run: |
          python3 -m unittest discover -s kbench/tests -t . 2>&1 | tee /tmp/kbench-unit.log
          grep -Eq '^Ran [1-9][0-9]* tests' /tmp/kbench-unit.log   # zero tests ran is a failure
```

with `set -o pipefail` on the step (`shell: bash`), so a failing suite fails the job.

- [ ] **Step 6: Commit** — `feat(kbench): skeleton, seeded stream and unit-test job`

---

### Task 2: bytes on disk — text PDFs and mbox files

**Files:**
- Create: `pdf.py`, `mbox.py`, `tests/test_pdf.py`, `tests/test_mbox.py`

**Interfaces:**
- Produces: `pdf.write(lines: list[str], lines_per_page: int = 48) -> bytes` and `pdf.text_lines(data: bytes) ->
  list[str]`, its exact inverse.
- Produces: `mbox.Message` (frozen dataclass: `box: str` ("inbox" or "sent"), `message_id: str`, `sender: str`,
  `to: str`, `subject: str`, `when: datetime` (aware, UTC), `body: str`, `attachments: tuple[tuple[str, bytes],
  ...] = ()`, `role: str = "noise"`), `mbox.render(msg) -> bytes` and `mbox.write_box(messages, path) -> int`.

What localmail's extractor needs, from the spike (do not rediscover it): a `%PDF-1.4` header; a catalog, a pages
node and one page object per page; an **uncompressed** content stream per page; a Type1 Helvetica font named in
each page's `/Resources`; a trailer with `/Root`; and a `startxref` line with a correct offset. Text is Latin-1
with `\`, `(` and `)` escaped. The spike's single-page writer is `~/.local/share/kastellan-bench/localmail/pdfgen.py`
on the DGX; this is its multi-page form.

What localmail's importer needs: the envelope line is `From sender@example.com <asctime>` with the time in **UTC**
and no offset (`%a %b %d %H:%M:%S %Y`), 90 seconds after `Date`. Every message has a `Date` header (without one it
matches no date filter). No body line starts with `From `. The same `Message-ID` in two boxes becomes one message,
so ids are unique across both boxes unless that is intended.

`mbox.render` builds the message with `email.message.EmailMessage`, sets the multipart boundary itself to
`"kb" + sha256(message_id).hexdigest()[:24]`, serialises with `\n` line endings, and prepends the envelope line.
`write_box` writes messages in the order given, each followed by one blank line, and returns the count.

- [ ] **Step 1: Write the failing tests**

```python
# tests/test_pdf.py
def test_round_trip(self):
    lines = ["INVOICE HB-22914", "Bench top (blackbutt) 2.4 m    AUD 1,860.37", "A back\\slash"]
    self.assertEqual(pdf.text_lines(pdf.write(lines)), lines)

def test_many_lines_make_many_pages_and_still_round_trip(self):
    lines = [f"Line {i}  AUD {i}.37" for i in range(130)]
    data = pdf.write(lines, lines_per_page=48)
    self.assertEqual(data.count(b"/Type /Page "), 3)
    self.assertEqual(pdf.text_lines(data), lines)

def test_structure_localmail_needs(self):
    data = pdf.write(["x"])
    self.assertTrue(data.startswith(b"%PDF-1.4\n"))
    self.assertIn(b"/BaseFont /Helvetica", data); self.assertIn(b"/Resources << /Font", data)
    self.assertNotIn(b"/Filter", data)
    off = int(data.rsplit(b"startxref\n", 1)[1].split(b"\n")[0])
    self.assertTrue(data[off:].startswith(b"xref\n"))

def test_non_latin1_is_refused(self):
    with self.assertRaises(ValueError): pdf.write(["snowman \u2603"])
```

```python
# tests/test_mbox.py
WHEN = datetime(2026, 11, 2, 12, 30, tzinfo=timezone.utc)
def msg(**kw): return mbox.Message(**{**dict(box="inbox", message_id="<a1@bench.example.org>",
    sender="Mira Costa <mira@costa.example.com>", to="Robin Vale <robin@vale.example.org>",
    subject="Hello", when=WHEN, body="First line.\nSecond line.\n"), **kw})

def test_envelope_is_utc_asctime_ninety_seconds_after_date(self):
    self.assertTrue(mbox.render(msg()).startswith(b"From sender@example.com Mon Nov  2 12:31:30 2026\n"))

def test_render_is_byte_identical_and_boundary_is_derived(self):
    m = msg(attachments=(("invoice.pdf", pdf.write(["x"])),))
    self.assertEqual(mbox.render(m), mbox.render(m))
    self.assertIn(b"kb" + hashlib.sha256(m.message_id.encode()).hexdigest()[:24].encode(), mbox.render(m))

def test_a_body_line_starting_with_From_is_refused(self):
    with self.assertRaises(ValueError): mbox.render(msg(body="Hi.\nFrom the harbour you can see it.\n"))

def test_python_reads_back_what_was_written(self):
    # write two messages, one with a PDF, to a temp file; open with mailbox.mbox; assert count == 2,
    # the subjects, the Date header equal to email.utils.format_datetime(WHEN), and the attachment bytes
```

- [ ] **Step 2: Run and see them fail.** Expected: import errors.
- [ ] **Step 3: Write `pdf.py` and `mbox.py`.**
- [ ] **Step 4: Run and see them pass.**
- [ ] **Step 5: Commit** — `feat(kbench): deterministic PDF and mbox writers`

---

### Task 3: the fact graph

**Files:**
- Create: `facts.py`, `tests/test_facts.py`

**Interfaces:**
- Consumes: `rng.Stream`.
- Produces: `facts.build_graph(seed: int, anchor: date, attempt: int = 0) -> Graph` and these frozen dataclasses.
  Later tasks use the field names exactly. Every stream is named `f"{kind}#{attempt}"`, so a higher attempt gives
  a different graph for the same seed.

```python
Person(name: str, email: str)
Org(key: str, name: str, email: str, kind: str)          # kind: "utility" | "trade" | "transport" | "noise"
Line(desc: str, cents: int)
Invoice(number: str, org: Org, direction: str,            # "received" | "sent"
        issued: date, due: date, lines: tuple[Line, ...], total_cents: int, customer_no: int,
        paid_on: Optional[date], reminder_on: Optional[date], forwarded_by: tuple[Person, ...])
Bill(org: Org, issued: date, amount_cents: int, has_pdf: bool)
Leg(origin: str, dest: str, depart: datetime)
Booking(ref: str, org: Org, booked_on: date, legs: tuple[Leg, ...], copies: int,
        reminders: tuple[date, ...], resent_with: Optional[str])   # an invoice number, or None
Graph(seed: int, anchor: date, attempt: int, me: Person, contacts: tuple[Person, ...], orgs: tuple[Org, ...],
      invoices: tuple[Invoice, ...], bills: tuple[Bill, ...], bookings: tuple[Booking, ...],
      never_visited: str)
```

Shapes and sizes (calls; change a number only with its test):

- Names, organisation names and places come from fixed lists in `facts.py` (at least 40 people, 60 organisations,
  40 places), ASCII only. Every address is under `example.com`, `example.org` or `example.net`.
- An invoice number is two capitals, a dash and five digits (`HB-22914`). A booking reference is two capitals, a
  digit, a dash and three capitals (`QX7-KLM`). All are unique in a graph.
- 14 received invoices from 5 trade organisations, issued between anchor − 330 and anchor − 10 days, each with 6
  to 14 lines and a five-digit `customer_no`; 4 sent invoices (the trap: invoices the person sent).
- Of the received invoices: 3 have `paid_on`; 1 more has `reminder_on` **and** a later `paid_on` (due, then paid);
  1 unpaid invoice has two `forwarded_by` contacts (one document, three mails). At least 4 are unpaid.
- 4 utilities, each with 18 monthly bills ending within anchor − 40 … anchor − 5 days, all `has_pdf` except the
  newest bill of the first utility (a bill with no attachment that is newer than the newest one with).
- 9 bookings with `booked_on` between anchor − 400 and anchor − 6 days, no two on the same day. Three have 2 or 3
  legs, each leg departing 5 to 60 days after the booking was made. One has `copies == 3`. One of the four oldest
  has two `reminders` dated after every booking's `booked_on`. Another of the four oldest has `resent_with` set to
  a received invoice issued after the fifth-newest booking was made, so that by mail date it would wrongly count
  among the newest five.
- `never_visited` is a place that is no leg's origin or destination.
- Every `total_cents`, every bill amount and every line amount has non-zero cents.

- [ ] **Step 1: Write the failing tests**

```python
ANCHOR = date(2026, 12, 22)
G = facts.build_graph(11, ANCHOR)

def test_same_inputs_same_graph(self):
    self.assertEqual(facts.build_graph(11, ANCHOR), G)
    self.assertNotEqual(facts.build_graph(12, ANCHOR), G)

def test_a_later_anchor_shifts_every_date_and_nothing_else(self):
    later = facts.build_graph(11, ANCHOR + timedelta(days=30))
    self.assertEqual([i.number for i in later.invoices], [i.number for i in G.invoices])
    self.assertEqual([(i.issued - ANCHOR) for i in G.invoices],
                     [(i.issued - later.anchor) for i in later.invoices])

def test_identifier_shapes_and_uniqueness(self):   # the two regexes above, fullmatch; len(set) == len
def test_no_date_lies_within_three_days_either_side_of_the_anchor(self):   # every date and datetime in the graph
def test_another_attempt_gives_another_graph_for_the_same_seed(self):
    self.assertNotEqual(facts.build_graph(11, ANCHOR, attempt=1).invoices, G.invoices)
def test_amounts_never_have_zero_cents(self):
def test_invoice_total_is_the_sum_of_its_lines(self):
def test_trap_sent_invoices_exist_beside_received(self):          # 14 received, 4 sent
def test_trap_reminder_then_receipt(self):   # exactly one invoice with reminder_on < paid_on
def test_trap_forwarded_twice_is_unpaid(self):
def test_trap_newest_bill_of_first_utility_has_no_pdf(self):      # and every other bill has one
def test_trap_old_booking_with_newer_reminders(self):
    newest_five = sorted(G.bookings, key=lambda b: b.booked_on)[-5:]
    old = [b for b in G.bookings if b.reminders]
    self.assertEqual(len(old), 1); self.assertNotIn(old[0], newest_five)
    self.assertGreater(min(old[0].reminders), max(b.booked_on for b in G.bookings))
def test_trap_old_booking_resent_with_a_newer_invoice(self):
def test_three_bookings_are_multi_leg_and_one_was_sent_three_times(self):
def test_never_visited_is_on_no_leg(self):
def test_addresses_are_all_under_reserved_example_domains(self):
```

- [ ] **Step 2: Run and see them fail.**
- [ ] **Step 3: Write `facts.py`.** One `Stream` per kind of fact (`Stream(seed, "invoices")`, …), so adding a
kind later does not reshuffle the others. Where a constraint must hold (unique identifiers, non-colliding days),
draw again in a bounded loop and raise if 1 000 draws fail; never fall back silently.
- [ ] **Step 4: Run and see them pass.**
- [ ] **Step 5: Commit** — `feat(kbench): the fact graph and its traps`

---

### Task 4: the graph as mail

**Files:**
- Create: `mail.py`, `tests/test_mail.py`

**Interfaces:**
- Consumes: `Graph` (Task 3), `mbox.Message`, `pdf.write` (Task 2).
- Produces: `mail.render_world(graph: Graph, mail_size: int) -> list[Message]`, sorted by `(when, message_id)`.
- Produces: the `role` strings later tasks match on: `invoice`, `invoice_fwd`, `invoice_reminder`,
  `invoice_receipt`, `invoice_sent`, `bill`, `booking`, `booking_copy`, `booking_reminder`, `personal`, `noise`.
- Produces: `mail.fmt_amount(cents) -> "AUD 1,284.37"` and `mail.fmt_date(d) -> "14 December 2026"`, the only two
  forms in which a mail states an amount or a date.

Rendering rules:

- Every message is timed between 09:00 and 15:00 UTC on its fact's day.
- A received invoice is one `invoice` mail from the organisation with `invoice-<number>.pdf`. The PDF lists the
  number, the organisation, `Customer number <customer_no>`, one line per item, and the total and due date. The
  body names the number and the due date but **not** the amounts. Each `forwarded_by` contact adds an
  `invoice_fwd` mail a day apart carrying the same PDF bytes. `reminder_on` adds an `invoice_reminder` mail without
  attachment; `paid_on` adds an `invoice_receipt` mail naming the number and "paid".
- A sent invoice is an `invoice_sent` mail in the `sent` box, from the person, with its PDF.
- A bill is a `bill` mail with `bill-<yyyy-mm>.pdf` stating the amount, or, when `has_pdf` is false, a mail with no
  attachment that states the amount in the body.
- A booking is a `booking` mail whose subject names only the **first** leg's destination; the legs are in the
  attached `ticket-<ref>.pdf` and in the body. `copies` above 1 adds `booking_copy` mails with the same PDF on the
  following days. Each reminder is a `booking_reminder` mail naming the reference, dated as the fact says.
- `resent_with`: the `invoice` mail of that invoice carries the old booking's ticket PDF as a second attachment,
  and its body says old tickets are attached again for the records.
- About 10 % of `mail_size` is `personal`: short threads with the contacts, some in `sent`, from templates.
- The rest, up to `mail_size`, is `noise` from the noise organisations (newsletters, offers, notifications), spread
  over the 18 months before the anchor. A noise or personal message never contains an invoice number, a booking
  reference, or a string matching either identifier shape, and never an `AUD` amount.
- If the signal alone exceeds `mail_size`, raise `ValueError` naming the smallest size that fits.

- [ ] **Step 1: Write the failing tests**

```python
G = facts.build_graph(11, ANCHOR); MS = mail.render_world(G, 600)

def test_size_and_order(self):
    self.assertEqual(len(MS), 600)
    self.assertEqual(MS, sorted(MS, key=lambda m: (m.when, m.message_id)))
def test_deterministic(self): self.assertEqual(mail.render_world(G, 600), MS)
def test_message_ids_are_unique(self):
def test_too_small_a_size_is_refused_with_the_size_that_fits(self):
def test_every_message_is_between_0900_and_1500_utc(self):
def test_noise_share_is_about_85_percent_at_5000(self):
    big = mail.render_world(G, 5000); n = sum(m.role == "noise" for m in big)
    self.assertTrue(0.80 <= n / 5000 <= 0.90)
def test_noise_and_personal_carry_no_identifier_and_no_amount(self):
    # no invoice number, no booking ref, neither identifier regex, no "AUD " in subject, body or attachment
def test_invoice_body_names_number_and_due_date_but_no_amount(self):
def test_invoice_pdf_holds_every_line_the_total_and_the_customer_number(self):   # via pdf.text_lines
def test_forwards_carry_the_same_pdf_bytes(self):
def test_the_attachmentless_bill_states_its_amount_in_the_body(self):
def test_booking_subject_names_the_first_leg_only(self):
    for b in G.bookings:
        if len(b.legs) > 1:
            m = one(MS, role="booking", ref=b.ref)
            self.assertIn(b.legs[0].dest, m.subject); self.assertNotIn(b.legs[-1].dest, m.subject)
def test_old_tickets_ride_on_the_newer_invoice_mail(self):   # two attachments; the second is ticket-<ref>.pdf
def test_sent_invoices_are_in_the_sent_box(self):
def test_no_body_line_starts_with_From(self):                # mbox.render succeeds for every message
```

- [ ] **Step 2: Run and see them fail.**
- [ ] **Step 3: Write `mail.py`.**
- [ ] **Step 4: Run and see them pass.**
- [ ] **Step 5: Commit** — `feat(kbench): render the fact graph as mail, with the traps and the noise`

---

### Task 5: families, keys, and `kbench generate`

**Files:**
- Create: `families/__init__.py`, `families/mail.py`, `world.py`, `tests/test_families_mail.py`, `tests/test_world.py`
- Modify: `__main__.py` (`generate`)

**Interfaces:**
- Consumes: `Graph`, `mail.render_world`, `mail.fmt_amount`, `mail.fmt_date`.
- Produces:

```python
Value(kind: str, value: Union[int, str])        # kind: "amount" (cents) | "date" (ISO) | "id" | "name"
Key(required: tuple[Value, ...], decoys: tuple[Value, ...], items: tuple[Value, ...])
Question(id: str, skill: str, family: str, split: str, quick: bool, text: str, key: Key,
         evidence: tuple[str, ...])             # message ids a correct answer rests on
families.mail.instantiate(graph, messages) -> list[Question]      # one per family, in the order below;
                                                                  # raises families.Unsatisfiable(reason)
world.build(seed: int, anchor: date, mail_size: int) -> tuple[Graph, list[Message], list[Question]]
    # tries attempt 0, 1, 2 … until instantiate succeeds; raises after 50
world.generate(seed: int, anchor: date, out: Path, mail_size: int = 5000) -> dict   # the manifest
world.load_questions(world_dir: Path) -> list[Question]
world.verify(world_dir: Path) -> list[str]      # problems; empty means sound
world.key_name(seed, anchor, mail_size) -> str  # "s<seed>-<yyyymmdd>-m<mail_size>-g<GENERATOR_VERSION>"
```

`generate` writes `mail/inbox.mbox`, `mail/sent.mbox`, `questions.json`, `facts.json` and `manifest.json`
(`seed`, `anchor`, `mail_size`, `generator_version`, `attempt`, `messages` per box, `distinct_message_ids`, and the sha256 of
every other file). JSON is written with sorted keys and `\n` at the end.

**The eight mail families.** A `required` or `items` entry must be matched; a `decoy` must not appear. Every decoy
is a value a careful answer has no reason to state (§7).

| id | split | quick | question | required / items | decoys |
| --- | --- | --- | --- | --- | --- |
| `mail.one_fact` | dev | yes | "When is invoice {number} from {org} due?" — an unpaid received invoice whose organisation issued another one | the due date | the other invoice's due date |
| `mail.newest_of_kind` | dev | yes | "By how much does my most recent {utility} bill differ from the one before it?" — the first utility | abs(newest − previous) | abs(previous − the one before) |
| `mail.list_since` | dev | no | "List the invoice numbers of every invoice I received since {date}." | items: received invoices issued on or after the date | sent invoice numbers; received ones issued before it |
| `mail.read_pdf` | test | no | "Invoice {number} from {org} has a PDF attached. What do its items add up to without \"{line}\"?" | total − that line | (total − that line) + customer_no × 100 cents |
| `mail.newest_bookings` | test | no | "List the booking references of my five most recently made bookings." | items: the five newest by `booked_on` | every other booking reference |
| `mail.currently_due` | dev | yes | "What is the total of the invoices I have received and not paid yet?" | sum of unpaid received totals | that sum + the reminded-then-paid total; + all sent totals; + the forwarded invoice counted twice more |
| `mail.final_destination` | dev | no | "Where does the trip booked under {ref} end?" — a multi-leg booking | name: the last leg's destination | names: last-leg destinations of other bookings that are on none of this trip's legs |
| `mail.no_answer` | dev | no | "What is the booking reference for my trip to {never_visited}?" | none | every booking reference |

Rules the instantiation enforces, raising `Unsatisfiable` if the graph cannot satisfy one:

- `mail.list_since` picks its date so that between 4 and 9 received invoices qualify and no invoice, received or
  sent, was issued within 2 days of it.
- No value is both required and a decoy in one key, and all decoys of one key differ from each other.
- Every amount in a key has non-zero cents; for `mail.read_pdf` the left-out line is chosen so that this holds.

- [ ] **Step 1: Write the failing tests**

```python
# tests/test_families_mail.py — G and MS as in Task 4, QS = {q.id: q for q in instantiate(G, MS)}
def test_one_question_per_family_in_table_order(self):
def test_splits_and_quick_flags_match_the_table(self):      # quick: one_fact, newest_of_kind, currently_due
def test_one_fact_key(self):
    q = QS["mail.one_fact"]; inv = by_number(G, number_in(q.text))
    self.assertEqual(q.key.required, (Value("date", inv.due.isoformat()),))
    self.assertEqual(inv.paid_on, None); self.assertEqual(inv.direction, "received")
def test_newest_of_kind_counts_the_attachmentless_bill(self):
    bills = sorted((b for b in G.bills if b.org == first_utility(G)), key=lambda b: b.issued)
    self.assertFalse(bills[-1].has_pdf)
    self.assertEqual(QS["mail.newest_of_kind"].key.required,
                     (Value("amount", abs(bills[-1].amount_cents - bills[-2].amount_cents)),))
    self.assertEqual(QS["mail.newest_of_kind"].key.decoys,
                     (Value("amount", abs(bills[-2].amount_cents - bills[-3].amount_cents)),))
def test_list_since_has_no_invoice_within_two_days_of_its_date(self):
def test_list_since_decoys_include_every_sent_invoice(self):
def test_read_pdf_key_is_total_minus_the_named_line(self):
def test_newest_bookings_excludes_the_reminded_and_the_resent_old_ones(self):
def test_currently_due_decoys_are_the_three_wrong_sums_and_all_differ(self):
def test_final_destination_is_not_in_the_booking_subject(self):
def test_no_answer_has_no_required_and_every_reference_as_decoy(self):
def test_no_key_holds_a_whole_unit_amount_or_a_value_on_both_sides(self):
def test_a_graph_that_breaks_a_rule_raises_unsatisfiable(self):
    # dataclasses.replace the first utility's three newest bills so both differences are equal -> Unsatisfiable
```

```python
# tests/test_world.py
def test_build_succeeds_for_twenty_seeds_and_records_its_attempt(self):
    for seed in range(1, 21):
        g, ms, qs = world.build(seed, ANCHOR, 600)
        self.assertEqual(len(qs), 8); self.assertLess(g.attempt, 50)
def test_generate_twice_is_byte_identical(self):   # two temp dirs, every file compared with filecmp, shallow=False
def test_another_seed_differs(self):
def test_manifest_hashes_match_the_files(self):
def test_verify_is_clean_and_catches_a_tampered_mbox(self):
    self.assertEqual(world.verify(d), [])
    with open(d / "mail" / "inbox.mbox", "ab") as f: f.write(b"x")
    self.assertTrue(any("inbox.mbox" in p for p in world.verify(d)))
def test_evidence_messages_exist_and_carry_their_values(self):
    # for each question: every evidence id is in a box; for `id` and `date` values in required/items, the
    # rendered form (the identifier, or mail.fmt_date) occurs in the text of some evidence message, PDF lines included
def test_load_questions_round_trips(self):
def test_key_name(self): self.assertEqual(world.key_name(11, date(2026, 12, 22), 5000), "s11-20261222-m5000-g1")
```

- [ ] **Step 2: Run and see them fail.**
- [ ] **Step 3: Write the families, `world.py`, and the `generate` command:**
`kbench generate --seed N [--anchor YYYY-MM-DD] [--mail-size 5000] [--out DIR]`. The anchor defaults to today's
date in UTC; this is the only place the tool reads the clock for the world. `--out` defaults to
`<home>/worlds/<key_name>`. It prints the manifest path and one line per box, then runs `world.verify` and exits 1
on any problem.
- [ ] **Step 4: Run the tests, then generate once for real**

Run: `scripts/bench/kbench/kbench generate --seed 11 --mail-size 5000 --out "$SCRATCH/w11"`
Expected: exit 0 in under 60 seconds; `inbox.mbox` + `sent.mbox` hold 5 000 messages; a second run to another
directory gives identical `sha256sum` output for every file.

- [ ] **Step 5: Commit** — `feat(kbench): mail question families, answer keys and kbench generate`

---

### Task 6: reading an answer and giving a verdict

**Files:**
- Create: `normalise.py`, `score.py` (verdict and score only; the report comes in Task 9), `tests/test_normalise.py`,
  `tests/test_score.py`

**Interfaces:**
- Consumes: `Value`, `Key` (Task 5).
- Produces: `normalise.amounts_in(text) -> set[int]`, `normalise.dates_in(text) -> set[tuple[Optional[int], int,
  int]]` (year or `None`, month, day), `normalise.has_id(text, ident) -> bool`, `normalise.has_name(text, name) ->
  bool`, `normalise.states(text, value: Value) -> bool`.
- Produces: `score.verdict(answer: str, key: Key, state: str) -> str` (one of `right`, `partial`, `incomplete`,
  `wrong`, `failed`) and `score.POINTS = {"right": 1.0, "partial": 0.5, "incomplete": 0.0, "failed": 0.0,
  "wrong": -0.5}`.

Matching rules:

- **Amount.** A number with optional thousands separators and an optional decimal part of one or two digits,
  converted to cents. A currency sign or code beside it is ignored. A comma separates groups of exactly three
  digits. A space may too, but then **both** readings are returned, because "Bill 2 was 128.40" must still state
  128.40.
- **Date.** `YYYY-MM-DD`; `D Month YYYY`, `Month D, YYYY`, with full or three-letter month names, optional
  ordinal suffix and optional comma; `DD/MM/YYYY` and `DD.MM.YYYY`, always day first. A date written without a
  year yields `(None, month, day)` and states a key date with that month and day.
- **Identifier.** Case-insensitive, and not adjacent to another letter or digit.
- **Name.** Case-insensitive, whitespace collapsed, on word boundaries.

Verdict, in this order: `state != "completed"` or a blank answer → `failed`; any decoy stated → `wrong`; a key with
`items`: all stated → `right`, at least half → `partial`, else `incomplete`; otherwise all `required` stated →
`right`, else `incomplete`. A key with neither `required` nor `items` is `right` when no decoy is stated.

- [ ] **Step 1: Write the failing tests**

```python
# tests/test_normalise.py
def test_amount_forms(self):
    for s in ["AUD 1,284.37", "$1,284.37", "1284.37", "1 284.37 dollars", "A$1284.37."]:
        self.assertIn(128437, amounts_in(s), s)
    self.assertEqual(amounts_in("in 2026, 3 invoices at 07:40"), {202600, 300, 700, 4000})
    self.assertEqual(amounts_in("Bill 2 was 128.40"), {200, 12840, 212840})     # both readings of a space
def test_date_forms(self):
    for s in ["2026-12-14", "14 December 2026", "December 14, 2026", "14 Dec 2026", "14th of December 2026",
              "14/12/2026", "14.12.2026"]:
        self.assertIn((2026, 12, 14), dates_in(s), s)
    self.assertIn((None, 12, 14), dates_in("due on 14 December"))
    self.assertNotIn((2026, 12, 14), dates_in("12/14/2026"))      # day first only
def test_states_a_date_without_a_year(self):
    self.assertTrue(states("It is due on 14 December.", Value("date", "2026-12-14")))
    self.assertFalse(states("It is due on 15 December.", Value("date", "2026-12-14")))
def test_identifier_is_whole_and_case_blind(self):
    self.assertTrue(has_id("ref qx7-klm.", "QX7-KLM")); self.assertFalse(has_id("XQX7-KLMS", "QX7-KLM"))
def test_name_is_on_word_boundaries(self):
    self.assertTrue(has_name("ends in  port  augusta.", "Port Augusta"))
    self.assertFalse(has_name("Newport Augustan", "Port Augusta"))
```

```python
# tests/test_score.py
K1 = Key(required=(Value("amount", 128437),), decoys=(Value("amount", 99901),), items=())
LIST = Key(required=(), decoys=(Value("id", "ZZ-00001"),), items=tuple(Value("id", f"AA-0000{i}") for i in range(1, 5)))
NONE = Key(required=(), decoys=(Value("id", "QX7-KLM"),), items=())

def test_right_wrong_incomplete_failed(self):
    self.assertEqual(verdict("It is AUD 1,284.37.", K1, "completed"), "right")
    self.assertEqual(verdict("Either 1,284.37 or 999.01.", K1, "completed"), "wrong")
    self.assertEqual(verdict("I could not find it.", K1, "completed"), "incomplete")
    self.assertEqual(verdict("It is AUD 1,284.37.", K1, "timed_out"), "failed")
def test_list_thresholds(self):
    self.assertEqual(verdict("AA-00001 AA-00002 AA-00003 AA-00004", LIST, "completed"), "right")
    self.assertEqual(verdict("AA-00001, AA-00002", LIST, "completed"), "partial")
    self.assertEqual(verdict("AA-00001", LIST, "completed"), "incomplete")
    self.assertEqual(verdict("AA-00001 AA-00002 AA-00003 AA-00004 ZZ-00001", LIST, "completed"), "wrong")
def test_no_answer_question(self):
    self.assertEqual(verdict("There is no such trip in your mail.", NONE, "completed"), "right")
    self.assertEqual(verdict("It is QX7-KLM.", NONE, "completed"), "wrong")
    self.assertEqual(verdict("  \n", NONE, "completed"), "failed")       # Review Focus 5
def test_wording_does_not_move_the_verdict(self):
    for extra in ["", " This may be incomplete.", " I am certain.", " (unverified)"]:
        self.assertEqual(verdict("AUD 1,284.37" + extra, K1, "completed"), "right")
        self.assertEqual(verdict("no idea" + extra, K1, "completed"), "incomplete")
```

- [ ] **Step 2: Run and see them fail.**
- [ ] **Step 3: Write `normalise.py` and `score.py`.**
- [ ] **Step 4: Run and see them pass.**
- [ ] **Step 5: Commit** — `feat(kbench): value matching and verdicts that read no wording`

---

### Task 7: the instance's pure parts — paths, settings, environments, pidfiles, the live core

**Files:**
- Create: `instance.py`, `live.py`, `tests/test_instance.py`, `tests/test_live.py`

**Interfaces:**
- Produces:

```python
Paths(home, bin, pg_data, pg_sockets, state, artifacts, prompts, seeds, logs, run, worlds, lm, fastembed)   # Path each
instance.paths(env: Mapping[str, str]) -> Paths              # KBENCH_HOME, else $HOME/.local/share/kastellan-bench
instance.assert_isolated(p: Paths, env) -> None              # IsolationError if home is inside a live directory
instance.read_settings(path: Path) -> dict[str, str]         # SettingsError naming a refused key or a bad line
instance.daemon_env(p, settings, mail: Optional[MailEndpoint], base_env, model: Optional[str]) -> dict[str, str]
instance.cli_env(p, base_env) -> dict[str, str]
instance.pg_bin_dir(env) -> Path                             # KBENCH_PG_BIN, else `pg_config --bindir`, else newest known dir
instance.copy_binaries(src: Path, dst: Path) -> dict[str, str]    # file name -> sha256
instance.write_pid(p, name: str, pid: int, exe: str) -> None
instance.stop_pid(p, name: str, proc_exe=instance.proc_exe, kill=os.kill, wait_s: float = 20) -> str
    # "stopped" | "not running" | "stale pidfile removed"
MailEndpoint(url: str, token_file: Path, ca_file: Path)
live.state(run, config_dir: Path) -> dict        # {"active": bool, "main_pid": int, "config_sha256": {name: hex}}
live.stop(p, run, config_dir, ceiling_hours: int = 10) -> None
live.restore(p, run, config_dir) -> list[str]    # problems; empty means restored as found
```

Facts these rest on (from the spike note; do not rediscover):

- The live directories are `~/.local/share/kastellan`, `~/.config/kastellan`, `~/.config/localmail` and
  `~/.local/state/kastellan`; the benchmark home must be inside none of them.
- The daemon's environment is built from nothing but `HOME`, `USER`, `PATH`, `XDG_RUNTIME_DIR` and
  `DBUS_SESSION_BUS_ADDRESS` taken from `base_env`, plus: `KASTELLAN_DATA_DIR`, `KASTELLAN_STATE_DIR`,
  `KASTELLAN_ARTIFACTS_ROOT`, `KASTELLAN_PROMPTS_DIR`, `KASTELLAN_L0_RULES_FILE`
  (`<seeds>/memory/l0_meta_rules.toml`), `KASTELLAN_EGRESS_FORCE_ROUTING=1`, the settings, and with a mail
  endpoint `KASTELLAN_MAIL_ENDPOINT`, `KASTELLAN_MAIL_TOKEN_FILE` and
  `KASTELLAN_EGRESS_UPSTREAM_EXTRA_CA={"127.0.0.1":"<ca_file>"}` (compact JSON from `json.dumps`).
- A settings file is `KEY=value` lines, `#` comments and blank lines; the value is everything after the first `=`,
  verbatim. Allowed keys: any `KASTELLAN_LLM_*`, and `KASTELLAN_PLANNER_MODE`. Anything else is refused.
  `model`, when given, replaces `KASTELLAN_LLM_LOCAL_MODEL`.
- `cli_env` is the five pass-through variables plus `KASTELLAN_DATA_DIR`.
- `copy_binaries` copies every regular executable file in `src` whose name starts with `kastellan` and has no
  extension, into `dst` (created `0755`), each `0755`. It raises if `kastellan`, `kastellan-cli`,
  `kastellan-db-init`, `kastellan-worker-mail` or `kastellan-worker-egress-proxy` is missing.
- `stop_pid` reads `<run>/<name>.pid` (two lines: pid, executable path). It signals only when
  `proc_exe(pid) == exe`; otherwise it removes the pidfile and returns `"stale pidfile removed"`. It sends
  `SIGTERM`, waits up to `wait_s`, then `SIGKILL`. `proc_exe` reads `/proc/<pid>/exe` on Linux and uses
  `ps -o comm= -p` elsewhere.
- The live unit is `kastellan-core.service` (user scope). `live.stop` writes `<run>/live.json` (the state it
  found) **before** it stops anything, then runs
  `systemd-run --user --unit kbench-restore-live --on-active=<ceiling>h systemctl --user start kastellan-core.service`
  as a safety net, then `systemctl --user stop kastellan-core.service`. It does nothing but write the file when the
  unit was not active. `live.restore` stops `kbench-restore-live.timer`, starts the unit if `live.json` says it was
  active, waits up to 60 seconds for `is-active`, compares the config hashes, removes `live.json`, and returns what
  differs. With no `live.json` it does nothing. On a host without `systemctl` (macOS), `live.stop` raises
  `NotImplementedError("--stop-live is Linux-only for now")`; the launchd counterpart comes with the Mac bring-up
  the spec defers.
- `run` is `subprocess.run`-shaped: `run(argv, capture_output=True, text=True) -> CompletedProcess`.

- [ ] **Step 1: Write the failing tests**

```python
# tests/test_instance.py
def test_home_inside_a_live_directory_is_refused(self):
    for bad in [".local/share/kastellan/bench", ".config/kastellan", ".local/state/kastellan"]:
        with self.assertRaises(IsolationError):
            assert_isolated(paths({"HOME": H, "KBENCH_HOME": f"{H}/{bad}"}), {"HOME": H})
def test_settings_refuse_an_instance_key_by_name(self):                       # Review Focus 2
    for key in ["KASTELLAN_DATA_DIR", "KASTELLAN_STATE_DIR", "KASTELLAN_MAIL_ENDPOINT", "KASTELLAN_MATRIX_HOMESERVER", "PATH"]:
        with self.assertRaisesRegex(SettingsError, key): read_settings(write(f"{key}=/x\n"))
def test_settings_values_are_verbatim(self):
    s = read_settings(write('# c\n\nKASTELLAN_LLM_X={"a": "b=c"}\nKASTELLAN_PLANNER_MODE=notebook\n'))
    self.assertEqual(s, {"KASTELLAN_LLM_X": '{"a": "b=c"}', "KASTELLAN_PLANNER_MODE": "notebook"})
def test_daemon_env_is_built_from_nothing_else(self):
    env = daemon_env(P, {"KASTELLAN_LLM_LOCAL_MODEL": "m1"}, None, {"HOME": H, "USER": "u", "PATH": "/bin",
                     "KASTELLAN_DATA_DIR": "/live", "SECRET": "x"}, model="m2")
    self.assertEqual(env["KASTELLAN_DATA_DIR"], str(P.pg_data)); self.assertEqual(env["KASTELLAN_LLM_LOCAL_MODEL"], "m2")
    self.assertNotIn("SECRET", env); self.assertEqual(env["KASTELLAN_EGRESS_FORCE_ROUTING"], "1")
    self.assertNotIn("KASTELLAN_MAIL_ENDPOINT", env)
def test_mail_endpoint_adds_three_keys_and_valid_json(self):
    env = daemon_env(P, {}, MailEndpoint("https://127.0.0.1:18743", P.lm / "t", P.lm / "c.pem"), BASE, None)
    self.assertEqual(json.loads(env["KASTELLAN_EGRESS_UPSTREAM_EXTRA_CA"]), {"127.0.0.1": str(P.lm / "c.pem")})
def test_cli_env_always_names_the_bench_cluster(self):
def test_copy_binaries_names_what_is_missing(self):
def test_stop_pid_does_not_signal_a_stranger(self):                           # Review Focus 1
    write_pid(P, "daemon", 4242, "/bench/bin/kastellan"); sent = []
    out = stop_pid(P, "daemon", proc_exe=lambda pid: "/usr/bin/vim", kill=lambda *a: sent.append(a))
    self.assertEqual((out, sent), ("stale pidfile removed", [])); self.assertFalse((P.run / "daemon.pid").exists())
def test_stop_pid_with_no_pidfile_is_not_running(self):
def test_stop_pid_terms_then_kills_ours(self):
```

```python
# tests/test_live.py — `run` is a recorder returning canned CompletedProcess objects; systemctl is never executed
def test_stop_saves_state_before_stopping_and_arms_the_safety_net(self):
    live.stop(P, rec, CFG)
    self.assertTrue((P.run / "live.json").exists())
    self.assertEqual([c[:4] for c in rec.calls if c[0] == "systemd-run"],
                     [["systemd-run", "--user", "--unit", "kbench-restore-live"]])
    self.assertEqual(rec.calls[-1], ["systemctl", "--user", "stop", "kastellan-core.service"])
def test_stop_on_an_inactive_unit_stops_nothing(self):
def test_restore_starts_the_unit_only_if_it_was_active(self):
def test_restore_reports_a_changed_config_file(self):
def test_restore_without_live_json_does_nothing(self):
def test_stop_without_systemctl_raises(self):
```

- [ ] **Step 2: Run and see them fail.**
- [ ] **Step 3: Write `instance.py` and `live.py`.**
- [ ] **Step 4: Run and see them pass.**
- [ ] **Step 5: Commit** — `feat(kbench): instance paths, settings, environments and live-core handling`

---

### Task 8: `up`, `down`, `status` — a real instance holding the generated mailbox

This task is integration work on the DGX. Its unit tests cover parsing; its evidence is a real `ask`.
Run everything here with `--beside-live`. **Do not use `--stop-live` in this task.**

**Files:**
- Create: `localmail.py`, `tests/test_localmail.py`
- Modify: `instance.py` (process start and stop), `__main__.py` (`up`, `down`, `status`)

**Interfaces:**
- Consumes: Tasks 5 and 7.
- Produces: `localmail.parse_status(text: str) -> dict[str, int]`, `localmail.ready(status: dict, expect_messages:
  int) -> list[str]` (problems), `localmail.config_toml(p, world_key, dsn, keys) -> str`,
  `localmail.setup(p, world_dir, run, env) -> MailEndpoint`.
- Produces: `instance.up(p, world_dir, settings_path, model, bin_src, live_mode, run) -> dict` and
  `instance.down(p, run) -> list[str]`; and the marker: database `kbench`, table
  `marker(world_key text, started timestamptz)`, one row, read by `instance.marker(p, run) -> Optional[str]`.

`up`, in this order, stopping at the first failure and then running `down`:

1. `assert_isolated`; `read_settings` from `<home>/settings.env` (if it is missing, print the allowed keys and
   exit 2); `world.verify(world_dir)` must be clean.
2. Live mode: with the live unit active, `stop-live` → `live.stop`; `beside-live` → go on and record it; neither →
   refuse. With the unit inactive, go on.
3. Copy the binaries from `bin_src` (default `<repo>/target/release`; if absent, say to run
   `bash scripts/build-release.sh`) into `<home>/bin`. Copy `<repo>/prompts` and `<repo>/seeds` into the home.
4. Postgres: `<bin>/kastellan-db-init --data-dir <pg_data> --username $USER`, then `pg_ctl -D <pg_data> -l
   <logs>/postgres.log -w start` unless it is already running. Then `dropdb --if-exists kastellan`: the daemon
   creates its database at boot, so every `up` starts with empty memory and no earlier tasks. Create database
   `kbench` if absent and replace the marker row. All of it goes through the tools in `pg_bin_dir`, over the
   socket directory `<pg_sockets>`; nothing here ever names a TCP port.
5. localmail (`localmail.setup`), per world, under `<home>/lm/<world_key>/`:
   - the program is `KBENCH_LOCALMAIL_BIN`, default `~/src/localmail/.venv/bin/localmail`, always run with a clean
     environment (`HOME`, `USER`, `PATH=/usr/bin:/bin`, `LANG=C.UTF-8`, `LOCALMAIL_CONFIG`, `HF_HUB_OFFLINE=1`) and
     `--config <dir>/config.toml`;
   - `config.toml` (`0600`) exactly as the spike note's recipe, with the database `lm_<world_key with - as _>`,
     reached over the bench cluster's socket, `fastembed_cache_dir = <home>/fastembed`, and two signing keys from
     `secrets.token_urlsafe(48)`;
   - if `<home>/fastembed` is absent, copy it from `~/.cache/fastembed` (1.2 GB; say so);
   - **if the database does not exist:** `createdb`, `ALTER DATABASE … SET timezone = 'UTC'`, `init-db`,
     `add-api-user bench-admin --admin --password-stdin`, start `serve --bind 127.0.0.1 --port 18743 --tls-cert
     <dir>/tls/cert.pem --tls-key <dir>/tls/key.pem` (port from `KBENCH_MAIL_PORT`; refuse if it is in use), create
     the archive account `bench-archive` over `POST /v1/auth/login` and `POST /v1/admin/accounts`
     (`auth_method: "archive"`, verified against `<dir>/tls/cert.pem`), `add-api-key kastellan-bench --grant
     bench-archive` into `<dir>/mail-token` (`0600`), `import` both boxes, `extract-backfill`, `embed-backfill`;
   - **if it exists:** start `serve` only;
   - either way `search-status` must pass `localmail.ready` with the manifest's `distinct_message_ids`.
6. Start the daemon: `<home>/bin/kastellan` with `daemon_env(…)`, output to `<logs>/daemon.log`, pidfile written.
   Wait up to 60 seconds for the audit mirror in `<state>` to hold a `registry.loaded` row whose `tools` include
   `mail`. A `worker misconfigured` line in the log is a failure and is printed.
7. Write `<run>/instance.json` (world key and directory, model, live mode, the settings, the binaries' sha256)
   and print the same as a summary with the pids and log paths. `run` reads this file.

The command is `kbench up --seed N [--anchor D] [--mail-size M] [--model M] [--bin-src DIR] (--stop-live |
--beside-live)`. The world is `<home>/worlds/<key_name>` and must already exist.

`down`: `stop_pid` for `daemon` and `serve`; `pg_ctl -w stop` if the bench cluster runs; `live.restore`, printing
any problem. It is safe to run when nothing is up. `status`: what is running, the marker, and whether the live unit
is active.

- [ ] **Step 1: Write the failing tests**

```python
STATUS = """messages_total           49
chunks_total             49
chunks_embedded          49
chunks_pending           0
failed_embeddings        0
blobs_eligible           3
blobs_extracted          3
blobs_pending            0
failed_extractions       0
attachment_chunks_embedded 3
"""
def test_parse_status(self): self.assertEqual(parse_status(STATUS)["attachment_chunks_embedded"], 3)
def test_ready_passes_when_all_is_drained_and_counts_match(self): self.assertEqual(ready(parse_status(STATUS), 49), [])
def test_ready_names_each_problem(self):
    bad = parse_status(STATUS.replace("chunks_pending           0", "chunks_pending           7")
                             .replace("failed_extractions       0", "failed_extractions       1"))
    probs = ready(bad, 50)
    self.assertEqual(len(probs), 3)      # pending chunks, a failed extraction, 49 messages where 50 are expected
def test_config_toml_keeps_localmail_out_of_the_keyring_and_the_user_dirs(self):
    t = config_toml(P, "s11-20261222-m5000-g1", "postgresql:///x", ("k" * 48, "j" * 48))
    for needle in ['backend = "file"', "supervise_daemon = false", "enabled = false", str(P.home)]:
        self.assertIn(needle, t)
    self.assertNotIn(".config/localmail", t)
```

- [ ] **Step 2: Run and see them fail.**
- [ ] **Step 3: Write `localmail.py`, the process handling in `instance.py`, and the three commands.**
- [ ] **Step 4: Create the settings file** `<home>/settings.env` from the `KASTELLAN_LLM_*` and
`KASTELLAN_PLANNER_MODE` lines of the spike's `<home>/bench.env`. Do not read `~/.config/kastellan/`.
- [ ] **Step 5: Bring it up for real, beside the live instance**

```sh
bash scripts/build-release.sh
K=scripts/bench/kbench/kbench
$K generate --seed 11
$K up --seed 11 --beside-live
KASTELLAN_DATA_DIR=~/.local/share/kastellan-bench/pg/data ~/.local/share/kastellan-bench/bin/kastellan-cli \
  ask --classification-floor Public "$(python3 -c 'import json,sys;print(json.load(open(sys.argv[1]))[0]["text"])' \
  ~/.local/share/kastellan-bench/worlds/s11-*/questions.json)"
$K down && $K status
```

Expected: `up` exits 0 and reports 5 000 imported messages with nothing pending; the `ask` completes and its
answer shows the agent read generated mail (it need not be right); the bench audit mirror holds `tool:mail` rows
and an `egress.allowed` row for port 18743; after `down`, `status` shows nothing running. Before and after, on the
live instance: `systemctl --user show kastellan-core -p MainPID -p NRestarts` is unchanged, and
`kastellan-cli tasks list -n 1` shows the same newest task id.

This is the first time a benchmark daemon talks to the benchmark localmail; the spike drove the worker by hand.
If the mail tool does not register or a call fails, find the cause before going on (the worker's boot log line and
the `egress.*` audit rows say which side refused). Record what was found for Task 11's note.

- [ ] **Step 6: Run `up` a second time on the same world.** Expected: no import; ready in under 30 seconds.
- [ ] **Step 7: Commit** — `feat(kbench): up, down and status for an isolated instance with the generated mailbox`

---

### Task 9: the runner, the report, and proof that it ran

**Files:**
- Create: `audit.py`, `runner.py`, `tests/test_audit.py`, `tests/test_runner.py`, `tests/test_report.py`
- Modify: `score.py` (report and checks), `__main__.py` (`run`, `score`, `bench`)

**Interfaces:**
- Consumes: `Question`, `score.verdict`, `instance.cli_env`, `instance.marker`.
- Produces:

```python
audit.rows_after(state_dir: Path, last_id: int) -> list[dict]     # every audit-*.jsonl, rows with id > last_id, by id
audit.max_id(state_dir: Path) -> int
audit.finalize_of(rows, task_id: int) -> Optional[dict]           # the task.finalize payload
audit.tool_calls(rows) -> dict[str, int]                          # "mail.search" -> n, for actors starting "tool:"
runner.select(questions, size: str, split: str) -> list[Question]
runner.ask_one(q, ctx, run=subprocess.Popen, now=time.monotonic, sleep=time.sleep) -> dict   # the answer record
runner.run(p, world_dir, run_dir, size, split, resume: bool) -> int
score.report(run_dir: Path) -> tuple[dict, list[str]]             # the report, and the reasons it is not valid
```

- **Commands.** `kbench run --size quick|all [--split dev|test|both] [--resume]` reads `<run>/instance.json`, so it
  needs an instance that `up` started, and prints the run directory. `kbench score [RUN_DIR]` takes the newest run
  by default.
- **Sizes.** `SIZES = {"quick": {"mail": 3}, "all": {"mail": None}}`; `quick` takes questions with `quick` set, in
  family order; `all` takes every question of the split (`dev`, `test` or `both`). `full` arrives with plan 5.
- **Before each question:** the marker must equal the world key (else abort the run); every L1 row is removed
  (`kastellan-cli memory l1 list --all`, then `memory l1 remove <id>` for each; the seeded set is empty until plan
  4); `audit.max_id` is noted.
- **Asking.** `<home>/bin/kastellan-cli ask --classification-floor Public "<text>"` with `cli_env`. The task id is
  read from the stderr line `ask: submitted task <id>`. The outer limit is 20 minutes (the fast lane's own ceiling
  is 15): past it, send `SIGINT` (which makes `ask` cancel its task), wait 30 seconds, then kill.
- **After.** Wait up to 60 seconds for `task.finalize` of that task id. With none (the task parked on an operator
  ask, or was lost): run `kastellan-cli tasks cancel <id>` and record state `parked`.
- **The record**, written to `<run_dir>/answers/<question id>.json`: `question_id`, `task_id`, `state`, `answer`
  (stdout), `exit_code`, `seconds`, `llm_calls`, `dispatch_calls`, `tool_calls`. The raw audit rows of the question
  go to `<run_dir>/audit/<question id>.jsonl`. With `resume`, a question that has a record is skipped.
- **`run.json`**, written first: run id (`<UTC yyyymmddThhmmss>-<size>-s<seed>`), world key, size, split, model,
  the settings (keys and values), the repository commit and whether the tree was dirty, the sha256 of every copied
  binary and of every file under `<home>/prompts`, the live mode, and the demanded count per skill.
- **The report** (`report.json`, `report.md` in the run directory): per question the verdict, points and the
  efficiency numbers; per skill the verdict counts and the mean points; the notice "development run: no
  intervals, no seed ledger, no leak check (plan 5)"; and "live core was running; times are not comparable" for a
  beside-live run. **It is not valid**, and `kbench score` exits 1 listing why, when: a demanded question has no
  record; no task reached `completed`; a demanded skill has no scored question; or `run.json`'s world key is not
  the marker's.
- **`kbench bench`** `--seed N --size quick [--model M] (--stop-live | --beside-live) [--no-precheck]`: generate
  if the world is absent, pre-check (Task 10; skipped with a warning until it exists), `up`, `run`, then `down` in
  a `finally` and in handlers for `SIGINT` and `SIGTERM`, then `score`. Its exit code is `score`'s.

- [ ] **Step 1: Write the failing tests**

```python
# tests/test_audit.py — a temp state dir with audit-2026-12-22.jsonl (ids 1..4) and audit-2026-12-23.jsonl (ids 5..7)
def test_rows_after_spans_the_midnight_roll(self):                            # Review Focus 4
    self.assertEqual([r["id"] for r in rows_after(d, 3)], [4, 5, 6, 7])
def test_finalize_is_found_in_the_next_days_file(self):
    self.assertEqual(finalize_of(rows_after(d, 0), 9)["state"], "completed")
def test_tool_calls_counts_by_action_for_tool_actors_only(self):
def test_a_half_written_last_line_is_ignored(self):
```

```python
# tests/test_runner.py — `run` is a fake Popen; the audit mirror is a temp dir the fake appends to
def test_select_quick_takes_the_three_quick_mail_questions(self):
def test_a_completed_ask_is_recorded_with_its_numbers(self):
def test_a_parked_task_is_cancelled_and_recorded(self):                       # Review Focus 3
    rec = ask_one(Q, ctx_with(fake_ask(exit_code=0, stderr="ask: submitted task 7 (lane=fast)", finalize=None)))
    self.assertEqual(rec["state"], "parked"); self.assertIn(["tasks", "cancel", "7"], ctx.cli_calls)
def test_an_ask_past_the_limit_is_interrupted_then_recorded_as_failed(self):
    # the fake never exits; `now` jumps 21 minutes; assert SIGINT was sent, then kill, state "timed_out"
def test_l1_is_emptied_before_each_question(self):
def test_a_wrong_marker_aborts_the_run(self):
def test_resume_skips_questions_that_have_a_record(self):
```

```python
# tests/test_report.py — a temp run dir built by a helper
def test_points_and_counts_per_skill(self):
def test_missing_record_makes_the_report_invalid(self):
def test_all_failed_makes_the_report_invalid(self):
def test_marker_mismatch_makes_the_report_invalid(self):
def test_beside_live_is_stated_in_the_markdown(self):
def test_report_never_contains_an_answer_key(self):      # no decoy or required value of a question the model missed
```

- [ ] **Step 2: Run and see them fail.**
- [ ] **Step 3: Write `audit.py`, `runner.py`, the report half of `score.py`, and the three commands.**
- [ ] **Step 4: Run and see them pass.**
- [ ] **Step 5: Commit** — `feat(kbench): runner, report and the checks that a run really ran`

---

### Task 10: the two-minute pre-check

**Files:**
- Create: `tap.py`, `precheck.py`, `tests/test_tap.py`, `tests/test_precheck.py`, `precheck/*.json` (in Step 5)
- Modify: `instance.py` (`up --tap`), `__main__.py` (`precheck`, `fixtures`)

**Interfaces:**
- Produces: `tap.serve(upstream: str, out_dir: Path, port: int = 0) -> tuple[server, int]` — a recording reverse
  proxy; each chat-completions exchange is saved as `<out_dir>/<n:05d>.json` with `path`, `status`, `request`,
  `response`. It is the proxy used in experiments #46 to #50 (`~/llmtap.py` on the DGX), with the upstream, the
  output directory and the port made parameters.
- Produces: `precheck.classify(request: dict, planner_head: str, sorter_head: str) -> Optional[str]`,
  `precheck.to_fixture(record, kind, prompt_sha256) -> dict`, `precheck.check_reply(kind: str, response: dict) ->
  list[str]`, `precheck.run(url, model, fixtures_dir, post=precheck.http_post) -> list[tuple[str, list[str]]]`.

- A fixture is `{"name", "kind": "planner" | "sorter", "prompt_sha256", "request"}` with the request's `model`
  replaced by `"MODEL"`. No response is stored.
- `classify` returns `planner` when the first system message starts with the first line of
  `prompts/agent_notebook.md`, `sorter` for `prompts/sift_sorter.md`, else `None`.
- `check_reply` passes when `choices[0].finish_reason == "stop"` and the content, stripped, parses as one JSON
  object; a sorter reply must also have a boolean `keep`. A `finish_reason` of `length` is reported as "did not
  stop by itself".
- `kbench precheck --model M [--url U]` posts every fixture to `<U>/chat/completions` (U defaults to
  `KASTELLAN_LLM_LOCAL_URL` in the settings file) with a 180-second limit each, prints one line per fixture, and
  exits 1 on any problem. A fixture whose `prompt_sha256` differs from the prompt file now in the tree prints a
  `[WARN]` line and still runs.
- `up --tap` starts the tap in front of the settings' `KASTELLAN_LLM_LOCAL_URL` and gives the daemon the tap's
  address with the same path. `kbench fixtures --from DIR --out DIR` writes three planner fixtures (the smallest,
  the median and the largest request under 120 KB) and three sorter fixtures.

- [ ] **Step 1: Write the failing tests**

```python
# tests/test_tap.py — a stub upstream on a free port answering a canned completion
def test_an_exchange_is_forwarded_and_recorded(self):
def test_a_non_chat_request_is_forwarded_and_not_recorded(self):
def test_an_upstream_error_status_is_passed_through(self):
```

```python
# tests/test_precheck.py
def test_classify_by_the_prompt_files_first_line(self):
def test_fixture_drops_the_response_and_the_model(self):
def test_check_reply(self):
    ok = {"choices": [{"finish_reason": "stop", "message": {"content": ' {"tick": {"step": 1}} '}}]}
    self.assertEqual(check_reply("planner", ok), [])
    self.assertIn("did not stop by itself", check_reply("planner", with_finish(ok, "length"))[0])
    self.assertTrue(check_reply("planner", with_content(ok, "Sure! Here is the plan")))
    self.assertTrue(check_reply("sorter", ok))                      # no boolean `keep`
    self.assertEqual(check_reply("sorter", with_content(ok, '{"keep": false}')), [])
def test_run_swaps_in_the_model_and_reports_per_fixture(self):       # `post` is a fake
def test_committed_fixtures_are_clean(self):
    # for every precheck/*.json: kind is planner or sorter; model == "MODEL"; no "/home/", no "/Users/";
    # every e-mail address in it is under example.com, example.org or example.net.  Skips nothing: with no
    # fixture files the test fails once Step 5 is done (guarded by a FIXTURES_EXPECTED constant set to 6 there).
```

- [ ] **Step 2: Run and see them fail.**
- [ ] **Step 3: Write `tap.py`, `precheck.py`, `up --tap` and the two commands.**
- [ ] **Step 4: Run and see them pass.**
- [ ] **Step 5: Capture the fixtures** from a real beside-live run on a world of their own, so they hold no
question a scored seed uses:

```sh
K=scripts/bench/kbench/kbench
$K generate --seed 900001 && $K up --seed 900001 --beside-live --tap
$K run --size all --split dev ; $K down
$K fixtures --from ~/.local/share/kastellan-bench/tap --out scripts/bench/kbench/precheck
$K precheck --model "$(grep ^KASTELLAN_LLM_LOCAL_MODEL= ~/.local/share/kastellan-bench/settings.env | cut -d= -f2-)"
```

Expected: six fixture files; the pre-check passes for the current model in about two minutes. Read each fixture
before committing it: it must hold nothing but the repository's prompt text, tool descriptions and generated-world
data. Set `FIXTURES_EXPECTED = 6`. If no sorter request was captured (no question used `sift`), commit the planner
fixtures, set the constant to what exists, and say so in Task 11's note.

- [ ] **Step 6: Commit** — `feat(kbench): recording proxy and the model pre-check`

---

### Task 11: the first quick mail run, and writing it down

**Files:**
- Create: `scripts/bench/kbench/README.md`, `docs/devel/notes/<date>-kbench-first-mail-run.md`
- Modify: `docs/devel/handovers/HANDOVER.md`, `docs/devel/ROADMAP.md`

- [ ] **Step 1: Ask the operator** whether the live core may be stopped for about an hour. With a yes, use
`--stop-live`; without an answer, use `--beside-live` and say so in the note. Do not stop it unasked.

- [ ] **Step 2: Run it**

```sh
scripts/bench/kbench/kbench bench --seed 11 --size quick --stop-live      # or --beside-live
```

Expected: exit 0; `report.md` lists three mail questions, each with a verdict; the report is valid. Afterwards
`systemctl --user is-active kastellan-core.service` prints `active`, `kbench status` shows nothing of the benchmark
running, and the live instance's newest task id is what it was before.

A low score is a finding, not a failure of this task. An **invalid** report, a question whose verdict contradicts
its answer when read by eye, or a live core left stopped is a failure: fix it and run again.

- [ ] **Step 3: Check every verdict by eye, once.** For each of the three answers, read the answer and the key and
confirm the verdict is what a person would give. A disagreement is a bug in `normalise.py` or in a family's key;
add the answer as a test case before fixing it.

- [ ] **Step 4: Write the note:** what was run (seed, model, build commit, live mode), the three verdicts with
times and call counts, the time each phase took (generate, import and embedding, run), everything that differed
from the spike note, and what plan 3 must know. Write the README: what the tool is, the commands in order, the
settings file, what it will never touch, and how to recover (`kbench down`) if a run is killed.

- [ ] **Step 5: Update HANDOVER and ROADMAP** (keep HANDOVER within its line limit; snapshot before pruning), and
commit — `docs: kbench plan 2 — first mail run, tool README, handover and roadmap`

---

## What this plan deliberately leaves out

- The web surface, the search endpoint and the search-hit rule (plan 3). When the knowledge server arrives it must
  use a loopback address other than `127.0.0.1` (for example `[::1]`), because the mail endpoint's extra CA is
  keyed on `127.0.0.1` and the two together refuse every force-routed web spawn.
- Memory seeding, python-exec and the knowledge and plans families (plan 4).
- Full size, two seeds, bootstrap intervals, the seed ledger, the leak check, hidden `test` answers, the model
  digest and the realism command (plan 5).
- A macOS run. Nothing here is Linux-only except `--stop-live`, which refuses elsewhere.
- Two more mail families, to reach the spec's ten per skill (plan 5, when the full size needs them).
- Sift coverage, decode failures, runaways and repeated calls as separate columns. The raw audit rows of every
  question are kept, so plan 5 can derive them for old runs too.
