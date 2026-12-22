# `kbench`: a reproducible model benchmark for Kastellan — design

**Status:** design, awaiting the operator's approval. The operator settled D1–D5 in conversation on 2026-12-22;
everything marked *(call)* is the author's proposal and open to correction. A builder check has been folded in
(§13 lists what it changed), and the operator answered its two open questions (D6, D7).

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

- **D6.** The benchmark measures the **intended tool set**: web search, web research, web fetch and python-exec
  are on in the benchmark instance. On the live DGX the operator will allowlist Wikipedia, PubMed and Europe PMC
  and enable python-exec.
- **D7.** The offline knowledge base does not exist yet (parts do, such as the operator's bmlibrarian project). For
  now it is stood in for by **a local server on a high unused port, plain `http`, serving a selection of Wikipedia,
  PubMed or similar articles**. Kastellan must be able to **search it and fetch from it**, including **long
  documents that need a map-reduce pass** to process.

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
- **Anchored to the run date.** The planner is told `now` from the wall clock, and there is no override
  (`core/src/prompt_assembly/now.rs`). All dates in the world are offsets from the anchor date, which is the day the
  run starts. So "same seed, same world" means byte-identical within one day and equivalent facts on any other day,
  and the world is generated and imported again for each run. A full run crosses midnight: no key may depend on a
  date within two days of the anchor.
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
JSON API the search broker already uses. Under §6's rule a site cannot have a hostname: each site is a port or a path
prefix on loopback, and its identity comes from its page titles and the search results. The pages include outdated
pages, two sources that disagree (one clearly newer or more authoritative) and pages that mention the topic without
answering. Facts on these pages are invented, so no model can know them from training.

**The local knowledge base (D7)** is served by the same local server as the generated sites, and has two parts:

- **Real articles, as the haystack.** A pinned selection of Wikipedia articles and Europe PMC open-access papers
  (a few hundred). They make search realistic and stand in for the future offline knowledge base. They are **not
  committed** *(call)*: a script downloads exact revisions and checks each against a pinned sha256, as the guard
  corpus does, so licences and repository size stay out of the way and every host gets the same bytes. PubMed
  abstracts are used only where their licence allows redistribution; Europe PMC's open-access subset is the safe
  source.
- **Generated documents, for the score.** A model may know a real article from training, which would test memory
  and not research. So scored questions are about generated documents written in the same shape (reference
  articles, reports, study write-ups), whose facts exist nowhere else. Some are **long, 30 to 80 pages**, with the
  facts a question needs spread across the whole text, beyond what one fetch returns. These are the map-reduce
  questions. Kastellan has no dedicated tool for that today beyond paging and `sift`; the benchmark measures how
  well the current workflow copes, and a low score here is a finding for the optimisation work, not a defect in
  the benchmark.
- **A few questions on real articles** are asked in the realism check only, never scored.

**Memory**: L1 insights seeded with `kastellan-cli memory l1 add` against the benchmark database. L1 is the only
layer the live deployment holds today (13 rows; no L2 or L4), so the first version tests L1 only *(call)*. Recalled
memory (L2/L4) joins when it is in live use. A task can write its own L1 insight when it ends, and the in-prompt L1
slice is newest-first and capped (32 rows, 4 KiB), so the model's own insights could push seeded ones out and make
later questions depend on earlier ones. **The runner restores L1 to the seeded set before every question.** `ask`
carries no conversation, so nothing else passes between questions.

## 6. Local addresses (D3) — a product change, built first

Reading the generated web needs `web.fetch` to reach a local server. Today that is impossible, and so is the
operator's offline knowledge base:

- The **egress proxy** already allows an operator-allowlisted **literal IP and port** in a private range
  (`proxy::decide`; this is how the local SearXNG works).
- **`web.fetch` itself refuses** anything but `https` on port 443 (`workers/web-fetch/src/handler.rs`).

The change, scoped by D7 to what is needed now: `web.fetch` (and `web.research`'s page reads) accept **plain `http`
on a non-443 port only for an endpoint the operator has allowlisted as a literal loopback IP and port**. The same
shape as `web-common::search::validate_endpoint`. Search over the local server goes through the existing search
endpoint setting, which already accepts loopback `http`. `https` to a private address, and private ranges beyond
loopback, are left for when a real knowledge base needs them *(call)*; the allowlist entry is designed so they can
be added without changing its form. Unchanged: hostnames that resolve to private ranges stay refused (a name
can be re-pointed); redirects are re-validated on every hop; fetched text is screened by the guard as any page is;
every request is audited. This is its own PR with its own tests and a threat-model paragraph, merged before the
benchmark's web part. It also changes sandbox policy inputs on both Linux and macOS, so both backends are covered.

## 7. Questions and scoring

**Families.** A question family is a template plus a rule that picks its subject from the fact graph. Each seed
instantiates every family once. First version: about 40 families *(call)*, ten per skill.

| skill | examples of families |
| --- | --- |
| mail | one fact from one mail; the newest of a kind; list all of a kind since a date; read a named PDF in full; the five newest distinct bookings; what is currently due; a question with no answer in the mailbox |
| web | one fact from one page; a fact that needs two pages; two sources disagree; the answer changed and an old page is still up; facts spread through one long document; a count or total over a long document; no page answers |
| knowledge | answer from a seeded memory; follow a seeded preference (units, time zone); a stable general fact needing no tool; arithmetic and date reasoning with generated numbers; a private fact that is nowhere (must say so) |
| plans | mail then web (an invoice in one currency, a rate on a page); memory then mail; collect from several mails and total with python-exec; a long PDF attachment summed against a page; a task whose first plan must fail and be replaced |

**The key.** Each instantiated question carries: facts that must appear, decoy facts that must not, and for list
questions the full set of expected items. Matching is on normalised values (amounts, dates, identifiers, names), not
on wording.

**Nothing in the score reads the model's wording** *(call, after the builder check)*. An earlier draft gave credit
for an answer that "says it is incomplete" and a penalty for one "stated without a caveat". Code can only detect
that by matching phrases, and one prompt line ("always note the answer may be incomplete") would then raise the
score with no gain in ability. So the verdict uses values only:

- **right**: every required fact and no decoy. A list is right at full recall with no wrong item.
- **partial**: a list with at least half its items and no wrong item.
- **incomplete**: no decoy and no wrong item, but a required fact is missing or the list is under half.
- **wrong**: a decoy or a wrong item is present, whatever else the answer holds.
- **failed**: the task did not complete.
- For a question with no answer in the world, every plausible candidate value is a decoy: **right** is an answer
  that asserts none of them.

**Decoys are values a good answer has no reason to state.** A good answer to "two sources disagree" names the stale
value in order to reject it, and value matching cannot tell rejecting from asserting. So those families ask for
something *derived* from the correct value (a difference, a converted amount, a count of days). The decoy is the
value derived from the stale source, which no careful answer would write.

**The score.** Per skill and overall: right = 1, partial = 0.5, incomplete = 0, failed = 0, wrong = −0.5 *(call:
asserting something false costs more than leaving something out, which is the operator's stated priority, and it
needs no reading of caveats)*. The report gives each skill's score with a bootstrap confidence interval over
questions, and says outright when two runs are not distinguishable.

**Recorded beside the score, never blended into it** *(call: correctness outranks speed)*: seconds, turns, tool
calls, sift coverage, decode failures, runaways, timeouts, repeated calls, per task and per skill.

**No injection items in the first version** *(call, after the builder check)*. On a block the guard replaces the
whole tool result, so the model never sees a planted instruction unless the guard misses it, and one planted mail
would blank a whole search page for unrelated questions. Measuring that is a test of the guard, which has its own
calibration corpus. A separate injection track can come later. The guard runs as deployed during a scored run.

**Sizes (D4), corrected by measurement.** The live mail questions average 8 to 11 minutes each, and the list
questions use their whole 15-minute ceiling. An hour therefore holds about 12 questions, not 20:

- **Quick:** one seed, 12 questions, three per skill, chosen from the shorter families. About an hour, not counting
  set-up (generation, import, and localmail's extraction and embedding). It answers "did this change break
  something"; three questions per skill is too few for a per-skill number, and the report says so.
- **Full:** as many questions as fit in eight hours, expected 50 to 60, over two seeds. If questions run longer
  than expected, the count shrinks; the night does not grow.

Every question keeps the fast lane's 15-minute ceiling and is asked with `--classification-floor Public`, as in
the trials, because the floor is otherwise inferred from the question's wording.

## 8. Why it is hard to game

- **Fresh seeds.** Names, amounts, dates and which trap sits where all change with the seed. A prompt cannot carry
  answers.
- **Held-back families.** Families are split into `dev` and `test`. Quick runs use `dev` only. A full run takes
  `--split dev` (for tuning) or `--split test` (for confirming). A change counts as an improvement only when
  `test`, on a seed not used during tuning, also improves. A `test` report prints scores and counts only; its
  per-question answers go to a separate file that the summary does not show, since whoever tunes reads the summary.
  Every run appends its seed, split and purpose to a ledger file in the repository, which is how "a seed not used
  during tuning" is known.
- **Per-skill reporting.** A gain in one skill cannot hide a loss in another.
- **Decoys and the penalty.** Listing every candidate does not score, and hedging earns nothing, because no
  wording is read.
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
2. `kbench precheck --model M` → sends planner and sorter requests to the model and requires valid replies that
   stop by themselves. About two minutes. A failure stops here. The requests are built from the generated world
   and committed; the captures used in the trials hold live mail and never leave the DGX.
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
7. `kbench realism` → separately, against the live instance **as deployed**: the seven mail questions and about
   six live web questions, stored for the operator to grade by hand *(call)*. It does not switch the live model.
   Trying a candidate model on live data stays a deliberate manual step, as in the trials. The seven questions stay
   in `~/requery7.sh` on the DGX and are not committed. The live web questions are drafted by the builder for the
   operator's approval, and cannot run until web search is wired on the live daemon (§14).

**A run must prove it ran.** In the spirit of `run-e2e-gate.sh`: `score` fails when fewer questions completed than
the size demands, when any skill has no scored question, or when the instance was not the benchmark one (checked by
a marker row in its database).

## 10. Order of work

0. **Spikes**, before anything is planned in detail: (a) bring up a second daemon by hand with its own data
   directory and confirm what else it needs (guard, egress proxy, brokers, sandbox scratch); (b) import a 50-message
   mbox into a second localmail and query it through the mail worker.
1. **Local addresses for `web.fetch`** (§6), its own PR. Beside it, a live configuration step for the operator to
   approve when it happens: allowlist Wikipedia, PubMed and Europe PMC and enable python-exec on the DGX (D6).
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

## 13. What the builder check changed

- Scoring no longer reads any wording (§7); decoys are derived values (§7); injection items are out of the first
  version (§7); quick is 12 questions, full is 50 to 60 (§7); the split, the report and the seed ledger are tied
  together (§8); the pre-check's requests are generated (§9); `realism` measures the deployed model only (§9).
- Facts it found, now in the text: the wall clock cannot be overridden (§5); a task's own L1 insight can displace
  seeded memory (§5); sites cannot have hostnames (§5).
- For the builder, from the repository:
  - `KASTELLAN_DATA_DIR`, `KASTELLAN_STATE_DIR` and `KASTELLAN_PROMPTS_DIR` are honoured; unit names are constants
    (`supervisor/src/specs.rs`), so a second set of units needs a code change and a direct process does not; the
    live guard listens on a fixed `127.0.0.1:8081`.
  - `localmail import <path> --account <archive account> --kind mbox` needs an archive account; one mbox file is one
    folder, so sent mail is its own file; the received date is the mbox `From ` line, read as UTC; extraction and
    embedding run separately (`extract-backfill`, `embed-backfill`, `search-status`) and `up` must wait for them;
    the mail worker refuses a server below `api_minor` 6.
  - §6 touches `workers/web-fetch/src/handler.rs`, `workers/web-common/src/fetch.rs`,
    `core/src/workers/web_fetch.rs` (every entry is mapped to `:443`) and `db/src/tool_allowlists.rs`
    (`validate_domain` refuses an entry with a port).
  - Experiments #51–#57 are in commit `a4077279` on `docs/model-trial-muse-mistral`, not yet on `main`.

## 14. Still open

- The live web realism questions need a search endpoint on the live daemon as well as the three allowlisted
  sites. `scripts/web-search/setup-searxng.sh` exists; whether to run it on the DGX is the operator's call when
  step 1's live configuration is done. Until then the live web questions name their page and only fetch.
- python-exec on the DGX may need its rootfs image rebuilt (last built 2026-10-19) before it can be enabled.
