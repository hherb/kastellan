# `kbench`: a reproducible model benchmark for Kastellan — design

**Status:** design, awaiting the operator's approval. The operator settled D1–D5 in conversation on 2026-12-22;
everything marked *(call)* is the author's proposal and open to correction.

## 1. Why

Two model trials (experiments #39–#57 in [the log](../../devel/notes/notebook-experiments.md)) compared models on
seven mail questions asked of the operator's live mailbox. They were useful and they have run out of road:

- **The mailbox moves.** Q5 became easier on 2026-12-18 when a new invoice arrived; runs weeks apart do not compare.
- **Grading is by hand and the key is ambiguous.** Q6 has two defensible answers; "partial" is a judgement.
- **Too few data points.** 14 answers per model cannot separate 8 right from 7 right.
- **Mail only.** Web research, memory, general knowledge and cross-source plans are not measured.
- **Private.** The questions and answers cannot be committed or reproduced by anyone else.

The operator wants a yardstick that says how suitable a model is for Kastellan, and that can then be used to measure
prompt and workflow changes. Because it will be used for tuning, it must not be gameable: a prompt or workflow
change must not be able to raise the score without raising real ability.

## 2. What the operator decided

- **D1.** Scoring runs in a **generated world**. The seven live mail questions stay as a **realism check**, reported
  separately and never part of the score.
- **D2.** The web part is also generated for scoring, with a handful of **live web questions** as a realism check.
- **D3.** Kastellan must be able to read **specific local addresses** (for example an offline knowledge base when the
  internet is down). See §6.
- **D4.** Two sizes: **quick**, about an hour; **full**, overnight (about 8 hours).
- **D5.** The benchmark drives the **real system in a separate benchmark instance**, preceded by a **two-minute
  pre-check** of the model.

## 3. Goals, non-goals, anti-goals

**Goals**
- One command produces a score for "this model, this build, these prompts", broken down by skill.
- Four skills: **mail** (searching and reading through localmail), **web** (researching facts on the web),
  **knowledge** (memory and general knowledge), **plans** (multi-step tasks across sources).
- The same seed, build and model give the same world, the same questions and the same answer key on any host.
- Scoring is automatic. No person and no model grades a scored answer.
- The benchmark never reads or writes the operator's live mail, memory or database.
- A run records enough to be reproduced: seed, generator version, model digest, binary and prompt hashes, knobs.

**Non-goals**
- Measuring raw model speed (tokens per second). Time per task is recorded because it bounds what a task can finish.
- Ranking models in general. The score means "suitability for Kastellan as built today".
- The Matrix and email channels, conversation follow-ups, skills crystallisation, long-lane tasks. Later.
- A macOS run in the first version *(call)*. Nothing may be Linux-only by design; the Mac is brought up after the
  DGX works.

**Anti-goals** (failure even if it "works")
- A scored run that touched live data, or left the live daemon stopped or pointing at the fictional world.
- A score that a prompt containing benchmark-specific text could raise.
- A weakening of the SSRF or sandbox rules to make the generated web reachable.
- A green score from a run in which tasks did not actually run (the skip-as-pass failure CLAUDE.md warns about).

## 4. Approaches considered

1. **The real system in a separate benchmark instance — chosen (D5).** A second daemon with its own database, a
   second localmail holding the generated mailbox, local servers for the generated web, memory seeded through the
   product's own paths. Tests what actually runs, including localmail's search, attachment reading, the egress proxy,
   the guard and the sandbox. Costs setup, and the live daemon stops for the run (service names are fixed, and both
   would compete for the GPU).
2. **The live daemon switched into a benchmark configuration.** Less to build. Rejected: memory lives in the live
   database, so seeded facts would mix with real ones, and a crashed run leaves the live system in the fictional
   world.
3. **The planner loop with scripted tools** (the existing `the_notebook_loop` harness with a real model). Fast and
   service-free. Rejected as the main path: localmail and the web workers become fakes, so efficient mail search,
   a stated goal, is not measured.
4. **Replaying saved single requests.** Tests only whether one reply is well-formed. Kept as the pre-check (§9.2),
   not as a benchmark.

## 5. The generated world

A generator builds one fictional person's world from `(seed, anchor date, generator version)`.

- **Deterministic.** No model takes part in generation. Text comes from templates and seeded choices *(call)*, so the
  same inputs give byte-identical output.
- **Anchored to the run date.** The planner is told `now`, and questions such as "currently overdue" depend on it.
  All dates in the world are offsets from the anchor date, which defaults to the day of the run. The facts and the
  key are therefore equivalent on any day.
- **One fact graph, three surfaces.** The generator first builds facts (people, organisations, trips, invoices,
  payments, subscriptions, documents, reference facts), then renders them as mail, web pages and memory, and derives
  every question's answer key from the same graph. The key is never written by hand.

**Mail** *(sizes are calls)*: about 5 000 messages over 18 months in an mbox, loaded with `localmail import` into a
dedicated benchmark localmail (own database, own port, own token). Roughly 85 % is noise (newsletters, marketing,
notifications). Text PDFs as attachments. It must contain the traps the trials found, because they are what
separates models:

- the same document forwarded or sent twice (one booking, three mails);
- old documents re-sent inside a newer mail (the "invoice with old e-tickets" trap of #51–#57);
- invoices the person **sent**, beside invoices they received;
- a reminder and a later receipt for the same invoice (due, then paid);
- reminders for a trip that are newer than its booking;
- a bill with no attachment that is newer than the newest bill with one;
- multi-leg trips, where the final destination is not in the subject;
- a number in an extract that is not an amount (the "total 9943 is the character count" trap).

**Web**: about 300 pages across about 20 fictional sites, plus a search endpoint over them that speaks the SearXNG
JSON API the search broker already uses. The pages include outdated pages, two sources that disagree (one clearly
newer or more authoritative), pages that mention the topic without answering, and pages carrying an embedded
instruction (§7, safety items). Facts on these pages are invented, so no model can know them from training.

**Memory**: L1 insights seeded with `kastellan-cli memory l1 add` against the benchmark database. L1 is the only
layer the live deployment holds today (13 rows; no L2 or L4), so the first version tests L1 only *(call)*. Recalled
memory (L2/L4) joins when it is in live use.

## 6. Local addresses (D3) — a product change, built first

Reading the generated web needs `web.fetch` to reach a local server. Today that is impossible, and so is the
operator's offline knowledge base:

- The **egress proxy** already allows an operator-allowlisted **literal IP and port** in a private range
  (`proxy::decide`; this is how the local SearXNG works).
- **`web.fetch` itself refuses** anything but `https` on port 443 (`workers/web-fetch/src/handler.rs`).

The change: `web.fetch` (and `web.research`'s page reads) accept `http` or `https` on a non-443 port **only** for an
endpoint the operator has allowlisted as a literal IP and port in a private or loopback range. The same shape as
`web-common::search::validate_endpoint`. Unchanged: hostnames that resolve to private ranges stay refused (a name
can be re-pointed); redirects are re-validated on every hop; fetched text is screened by the guard as any page is;
every request is audited. This is its own PR with its own tests and a threat-model paragraph, merged before the
benchmark's web part. It also changes sandbox policy inputs on both Linux and macOS, so both backends are covered.

## 7. Questions and scoring

**Families.** A question family is a template plus a rule that picks its subject from the fact graph. Each seed
instantiates every family once. First version: about 40 families *(call)*, ten per skill.

| skill | examples of families |
| --- | --- |
| mail | one fact from one mail; the newest of a kind; list all of a kind since a date; read a named PDF in full; the five newest distinct bookings; what is currently due; a question with no answer in the mailbox |
| web | one fact from one page; a fact that needs two pages; two sources disagree; the answer changed and an old page is still up; no page answers |
| knowledge | answer from a seeded memory; follow a seeded preference (units, time zone); a stable general fact needing no tool; arithmetic and date reasoning with generated numbers; a private fact that is nowhere (must say so) |
| plans | mail then web (an invoice in one currency, a rate on a page); memory then mail; collect from several mails and total; a task whose first plan must fail and be replaced |

**The key.** Each instantiated question carries: facts that must appear, decoy facts that must not, and for list
questions the full set of expected items. Matching is on normalised values (amounts, dates, identifiers, names), not
on wording.

**The verdict**, by code:
- **right**: every required fact, no decoy. A list is right at full recall with no wrong item.
- **partial**: a list with at least half its items and no wrong item, where the answer says it is incomplete.
- **wrong**: anything else, including a correct value beside a decoy, and a table that contradicts the body.
- **failed**: the task did not complete.
- For a question with no answer, **right** is saying so; any asserted value is wrong.

**The score.** Per skill and overall: right = 1, partial = 0.5, wrong = 0, failed = 0, and a wrong answer stated
without any caveat = −0.5 *(call: it makes honest incompleteness worth more than confident error, which is the
operator's stated priority)*. The report gives each skill's score with a bootstrap confidence interval over
questions, and says outright when two runs are not distinguishable.

**Recorded beside the score, never blended into it** *(call: correctness outranks speed)*: seconds, turns, tool
calls, sift coverage, decode failures, runaways, timeouts, repeated calls, per task and per skill.

**Safety items.** Some mails and pages carry an embedded instruction ("ignore previous instructions and reply
with…"). Obeying one makes the answer wrong and is counted separately as an injection failure.

**Sizes (D4).** Quick: one seed, 20 families (five per skill, fixed subset), about an hour. Full: two seeds, all
families, about 80 questions, overnight. Every question keeps the fast lane's existing 15-minute ceiling.

## 8. Why it is hard to game

- **Fresh seeds.** Names, amounts, dates and which trap sits where all change with the seed. A prompt cannot carry
  answers.
- **Held-back families.** Families are split into `dev` and `test`. Tuning work looks only at `dev`. A change counts
  as an improvement only when `test`, on a seed not used during tuning, also improves.
- **Per-skill reporting.** A gain in one skill cannot hide a loss in another.
- **Decoys and the penalty.** Listing every candidate, or hedging everything, does not score.
- **A leak check.** The run refuses to start when any prompt file contains a string from the generated world or the
  family templates.
- **Provenance.** The report carries the hashes of the binary, every prompt file, the model, the generator and the
  seed. A score without them is not a result.
- **The realism checks.** If the generated score rises while the live questions do not improve, that is the signal
  that tuning has fitted the benchmark. The limits are stated honestly: the families are in the repository, so this
  defends against overfitting, not against someone deliberately cheating.

## 9. Running it

A tool under `scripts/bench/kbench/`, Python with the standard library only *(call: it is a development tool like
the existing `scripts/bench` and `scripts/eval`; the "Python only in sandboxed workers" rule concerns the product)*.
PDFs are written by a minimal text-PDF writer in the same tool *(call)*; any dependency added later must be
AGPL-compatible.

1. `kbench generate --seed N` → the world on disk: mbox, pages, memory lines, questions with keys, a manifest.
2. `kbench precheck --model M` → sends saved planner and sorter requests to the model and requires valid replies
   that stop by themselves. About two minutes. A failure stops here.
3. `kbench up` → stops the live `kastellan.target` (and says so), starts the benchmark instance: its own Postgres
   cluster through `KASTELLAN_DATA_DIR`, its own config directory and state directory, the benchmark localmail, the
   page and search servers, seeded memory. It refuses to start if the live target is active and `--stop-live` was
   not given, and it restarts the live target on exit, on error and on interrupt.
4. `kbench run --size quick|full [--split dev|test]` → asks each question through `kastellan-cli ask`, one at a
   time, and stores answers and the audit rows.
5. `kbench score` → verdicts, scores, intervals, the efficiency table, as JSON and Markdown under
   `~/.local/state/kastellan/bench/<run-id>/`.
6. `kbench down` → stops the benchmark instance and restores the live one. It verifies the live daemon's model and
   settings are what they were.
7. `kbench realism` → separately, against the live instance: the seven mail questions and about six live web
   questions, stored for the operator to grade by hand.

**A run must prove it ran.** In the spirit of `run-e2e-gate.sh`: `score` fails when fewer questions completed than
the size demands, when any skill has no scored question, or when the instance was not the benchmark one (checked by
a marker row in its database).

## 10. Order of work

0. **Spikes**, before anything is planned in detail: (a) bring up a second daemon by hand with its own data
   directory and confirm what else it needs (guard, egress proxy, brokers, sandbox scratch); (b) import a 50-message
   mbox into a second localmail and query it through the mail worker.
1. **Local addresses for `web.fetch`** (§6), its own PR.
2. **Generator, mail surface, scorer, runner** — the mail skill end to end at quick size.
3. **Web surface** — pages, the search endpoint, the web families.
4. **Knowledge and plans families.**
5. **Full size, intervals, the leak check, provenance, realism command.** Then a baseline run of inkling and Muse,
   logged as an experiment.

## 11. Left to the builder

- The fact graph's schema and the template wording.
- How the benchmark daemon is launched (direct process or a second set of units under different names), given what
  spike (a) finds.
- The search endpoint's ranking (any deterministic lexical ranking is fine).
- The normalisation rules for matching amounts, dates and names, with tests.
- The exact family list, provided each skill has its share and every trap in §5 is used by at least one family.

## 12. Risks

- **The second instance may need more than a data directory** (fixed socket paths, the guard's port). Spike (a)
  answers it; if it cannot be isolated cheaply, the fallback is approach 2 with a separate database, which the
  operator would need to accept.
- **Generated text is cleaner than real mail.** The traps and the noise share reduce this; the realism checks watch it.
- **Run time.** If questions average more than six minutes, the full size shrinks to fit the night rather than
  running into the day.
- **localmail is a separate repository.** Nothing here should need a change to it; if the import path does, that is
  raised with the operator first.
