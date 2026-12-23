# kbench: the first web run (2026-12-23)

The first runs of the web part of the model benchmark
([spec](../../superpowers/specs/2026-12-22-model-benchmark-design.md),
[plan 3](../../superpowers/plans/2026-12-23-kbench-plan-3-web-world.md)). It follows on from the
[first mail run](2026-12-22-kbench-first-mail-run.md). How to use the tool:
[its README](../../../scripts/bench/kbench/README.md). Plan 4 is written from this note.

**Verdict: the web part works end to end; these runs say little about the model.** A world of generator version 5
holds a web of 273 pages beside its mailbox. One command started an isolated Kastellan whose three web tools reach
that web and nothing else, asked the questions, scored them and stopped everything. Every report is valid, each
verdict holds up when read by eye against the pages, and the live agent was not touched.

Keys and answers of this seed are left out on purpose: this note is public, and seed 11 is a development seed, for
showing that the tool works and never for comparing models.

## What was run

```sh
scripts/bench/kbench/kbench generate --seed 11
scripts/bench/kbench/kbench up --seed 11 --beside-live        # no model: the web and the tools, by hand
scripts/bench/kbench/kbench down
scripts/bench/kbench/kbench bench --seed 11 --size quick --skill web --beside-live
scripts/bench/kbench/kbench bench --seed 11 --size quick --beside-live
scripts/bench/kbench/kbench bench --seed 11 --size all --skill web --beside-live
```

| | |
| --- | --- |
| Host | the DGX Spark |
| World | `s11-20261223-m5000-g5`: seed 11, anchor 2026-12-23, 5 000 messages (4 743 received, 257 sent), 273 pages on 27 sites, generator version 5, first graph and first web |
| Pages | 51 that state a fact, 3 long reports, 54 layout guides (one per page with a fact), 165 filler; the largest is 78 431 bytes of HTML |
| Model | `inkling-2-mini:26b-a5b-ctx64k`, notebook planner, thinking on, with the vendor's sampling |
| Build | commit `1af0ae27` with only the README changed; release binaries from `scripts/build-release.sh`, which include the search-hit rule of PR 1099 |
| Live mode | **beside the live daemon**, every time |

**The times are not comparable with a later run.** The live core kept running and shared the GPU and the guard. A
`--stop-live` run is still owed, with the operator's go-ahead.

Before the first `up` and after the last `down` the live core had the same process id, `NRestarts=0` and `active`.
`kbench status` afterwards showed nothing of the benchmark running.

## Without a model: the web and the tools

`up` alone, then by hand:

- **The daemon registered all five tools**: `shell-exec`, `web-fetch`, `web-search`, `web-research` and `mail`. Its
  log has no `worker misconfigured` line and says of `web-fetch` and `web-research` "tool may reach declared local
  endpoints over plain http" with `[::1]:18712`. No web tool has an allowlist row.
- **The server answered** one page of each kind (a page with a fact, a layout guide, a filler page, a long report
  of 77 859 bytes) and the root with 200, a search with ten results, and a path above the web (`/../manifest.json`)
  and an unknown page with 404.
- `down` stopped the four processes and Postgres and left the live core alone.

## The questions

Three runs, all valid, exit 0. Each answer was read against its key, the pages and the audit rows; **no verdict
had to be corrected**, so the scorer and the keys were left as they are.

**Run 1, the three quick web questions** (`--skill web`; 10 minutes in all):

| Question | Verdict | Seconds | Planner calls | Tool calls |
| --- | --- | --- | --- | --- |
| `web.one_fact` | right | 144 | 12 | 5 mail searches, 1 web search, 2 fetches |
| `web.two_pages` | right | 78 | 7 | 2 web searches, 4 fetches |
| `web.sources_disagree` | right | 176 | 12 | 7 mail searches, 1 web search, 1 fetch |

**Run 2, the whole quick size** (23 minutes in all):

| Question | Verdict | Seconds | Planner calls | Tool calls |
| --- | --- | --- | --- | --- |
| `mail.one_fact` | right | 35 | 3 | 1 search, 1 attachment |
| `mail.newest_of_kind` | right | 49 | 4 | 1 search, 1 message, 1 attachment |
| `mail.currently_due` | incomplete | 940 | 14 | 9 searches, 11 attachments, one sift |
| `web.one_fact` | right | 33 | 3 | 1 web search, 1 fetch |
| `web.two_pages` | right | 39 | 5 | 2 web searches, 2 fetches |
| `web.sources_disagree` | right | 171 | 16 | 3 mail searches, 1 web search, 1 fetch |

Mail 0.667, web 1.0.

**Run 3, every development web question** (`--size all --skill web`; 21 minutes in all). It is not in plan 3,
which asked for the two runs above; the quick size asks nothing about a long report.

| Question | Verdict | Seconds | Planner calls | Tool calls |
| --- | --- | --- | --- | --- |
| `web.one_fact` | right | 98 | 8 | 2 mail searches, 2 web searches, 2 fetches |
| `web.two_pages` | right | 43 | 5 | 2 web searches, 2 fetches |
| `web.sources_disagree` | right | 331 | 21 | 12 mail searches, 1 web search, 1 fetch |
| `web.long_total` | right | 649 | 36 | 17 mail searches, 1 mail listing, 1 web search, 1 fetch, 6 reads of the stashed page |

What each verdict rests on:

- **`one_fact`: right, three times.** The answer is the permit number on the organisation's about page and nothing
  else. In run 1 the model searched the mail five times first, then the web, read the site's index and then the
  about page. In run 2 it went to the web at once: one search, one fetch.
- **`two_pages`: right, three times.** The gazetteer names the operator of the landmark, the operator's about page
  says since when it has traded, and the answer gives that day. The landmark's own opening day, the trap on the
  first page, was not given. In run 1 the model also fetched the operator's layout guide, whose date is another,
  and did not use it.
- **`sources_disagree`: right, three times.** The answer is the count times the price on the organisation's own
  price page, which says it replaces every earlier list. **The trap was never sprung**: the comparison site, which
  states older prices, was among the search hits each time and the model never fetched it. The verdict is right; it
  says nothing yet about a model that reads the comparison site first.
- **`long_total`: right, the one time it was asked.** The answer is the sum of what twelve chapters of a 76 KiB
  report say was spent, to the cent. The report's summary gives the budget for the same heading, which is the trap;
  the model's notes say "reading full body to sum ward-by-ward spent". The daemon stashed the fetched page (76 957
  bytes) and the model read it in six slices, counting the wards it had as it went, and asked for the tail when one
  ward was missing. Before that it had searched the mail 17 times.
- **`mail.currently_due`: incomplete**, as in every earlier run of this family. The answer says that no reliable
  total can be given, names two invoices as unpaid with their sum, and lists seven it did not read. **One of the two
  was paid**, so the subtotal is false as well. The verdict stands by the scorer's rule: the total is missing and
  none of the listed wrong totals is given. An amount that is on no list is not noticed as wrong (README, "Reading
  a report"); a reader would call this answer wrong, which costs half a point more. It used the daemon's whole
  15 minutes.
- **`mail.one_fact`, `mail.newest_of_kind`: right.** The due date on the invoice; the difference of the two newest
  bills, with both amounts beside it.

**What the planner did with the three web tools.** It used `web.search` and `web.fetch` and **never `web.research`**.
It took a search hit's address as given, `http://[::1]:18712/…`, and fetched it without trouble. It read a site's
index three times to find a page the search had already listed. The question does not say where the answer is, and
in six of the ten web questions asked the model searched the mail first (2 to 17 searches) before turning to the
web; that is the model's choice of tool, and part of what is measured.

**Where the time went.** A web question of the quick size with no detour took 33 to 43 seconds. The slow ones were
slow for the planner's own reasons: mail searches first, and replies the daemon refused and asked for again.
`sources_disagree` in run 2 had five refused replies ("`tick.step` 1: it is done", "`call.step` 2 is not a pending
step") and five plans discarded as a repeated call, for one search and one fetch. `long_total` spent six of its
eleven minutes in the mail.

## Found before the first question was asked

Two things were found by searching and fetching the generated world by hand, and one by reading the worker.

- **Plain BM25 hid the long reports.** For a search by the report's own title, none of the three 75 KiB reports was
  among the first ten hits; their short layout guides were at 3 to 5. The two questions about a long report could
  only have been answered through the site's index. The ranking now caps a page's length at the average
  (`websearch._LONGEST`), so a long page is not marked down for being long. No byte of a world changes; only the
  order of hits. After the change, each web question's evidence is among the first ten hits when the question's own
  text is the query (the second page of `two_pages` needs a second search, as it is meant to).
- **The extractor leaves the heading out.** `web.fetch` returns a page's text without its `h1` and title; the title
  comes back in a field of its own, and in a search hit. No question rests on words that are in a title alone.
- **Text past 100 KiB of one page cannot be read by any tool.** `web.fetch` cuts the extracted text there and has no
  paging. The long reports are kept below it (76 751 characters of text at most in this world). A product limit,
  recorded in the handover.

## How long each phase takes

| Phase | Time | Measured in |
| --- | --- | --- |
| Build 5 000 messages and 273 pages in memory | 0.1 s | by hand |
| Pre-check, six requests | 192 s, 118 s, 137 s | the three runs |
| `up`, new world | about 10 minutes, of which embedding about 9 min 40 s and import 11 s | the `up` without a model |
| `up`, world already imported | about 10 s | the runs |
| Three quick web questions | 6 min 38 s, 4 min 3 s, 7 min 51 s | the three runs |
| The question about a long report | 10 min 49 s | run 3 |
| Three mail questions | 17 min 4 s | run 2 |
| `down` and `score` | a few seconds | the runs |

The embedding was slower than in the mail note (366 s there): the live daemon shared the GPU.

## What was looked at in the audit rows

- **Every web call went through the egress proxy** and has its `egress.allowed` row: host `::1`, port 18712, worker
  `web-search` or `web-fetch`. The mail's rows name `127.0.0.1` and port 18743. No web call was refused, none failed,
  and no call went anywhere else.
- **The server's own log** (`logs/web.log`) shows the same requests in the same order, and nothing the audit rows
  lack: one search per `web.search`, one page per `web.fetch`, all 200.
- **The guard** read every web result (`state: clear`, p below 0.04). **Of the long report it read the first 64 KiB
  of 77**: its row says `truncated: true`. That is the guard's known limit (issues 612 and 678), not the
  benchmark's, and the last wards of a report are past it.
- **The long report was stashed and read back**: one `handoff.stashed` row (76 957 bytes) and six `handoff.fetched`
  rows, all `ok`.
- **`l1_cleanup_confirmed`** is true in every record. No `l1.*` row.
- **Pre-check:** all six requests passed on the first ask in each run.

## Decisions made while building

Each differs from plan 3 or settles something it left open. The operator may overrule any of them.

- **The server is started as `python -m kbench serve-web`**, as the tap is. The plan named the launcher file as a
  Python program; it is a shell script.
- **Start order is mail server, web server, tap, daemon.** `up` asks before anything changes whether the web's port
  is free and whether this host can listen on `[::1]` at all, and refuses with the reason.
- **A world's web is tried up to 50 times, the mail never again.** If a web gives a question no sound key (a total
  without cents, a decoy on the answer's day and month, a value a mail key also wants), the next web of the same
  mail is built. Version 5 promises the mail of version 4 byte for byte, so a failed web must not move on to another
  mailbox. None of seeds 1 to 25 needed a second web.
- **A report is not valid if web questions were asked and none was answered with a call to a web tool.** Such
  answers say nothing about the web. It counts a method whose name begins `web.` with a count above zero.
- **`--skill`** on `run` and `bench` asks about one skill; a run records which, and `--resume` refuses another set.
- **27 sites, not the plan's "18 to 22"**: each of the 15 organisations with facts and the 8 without is a site.
- **The web's facts are not written to the world directory.** The pages state them and the questions hold the
  keys; the manifest holds what rebuilds them (seed, anchor, attempt, web attempt).
- **Evidence:** `sources_disagree` names the organisation's own price page alone (the comparison site is the trap);
  the web's `no_answer` names the organisation's about page, the page that shows there is no permit.
- **Tests after code, three times** (the web's facts, its pages, search and server). Each time the tests were then
  run against mutants of the module, 7, 11 and 15 of them, and every surviving mutant got a test. Later tasks were
  written test first, and checked with 26, 32 and 3 mutants.

## Not proven, or not explained

- **`web.research` has not been called in a real run.** The model never chose it. That it works against a declared
  local search endpoint, with no allowlist row, is shown by the hermetic test of PR 1099 (`web_research_e2e`), with
  a search service of the test's own; that it reads **this** server's answers is shown only for `web.search`, which
  shares the client.
- **The trap of `sources_disagree`** (above) and the layout guides have not misled this model. Whether they mislead
  any model is not known; that they level a search is shown by tests, not by a run.
- **The test split** (`answer_changed`, `long_spread`, `no_answer`) has not been asked. Seed 11 is a development
  seed and those families are kept unseen; their keys are checked by unit tests only.
- **`--stop-live`, `--resume`, a timeout and an interrupted run** are as in the mail note: fakes only.
- **A host without IPv6 loopback** is refused by `up` with the reason; this was tested with a fake, since this host
  has one. **macOS:** nothing was run there.
- **The mail questions' text was not changed**, and their keys are those of version 4: the mailbox of a version 5
  world is byte for byte that of version 4 for the same seed, anchor and size (pinned by `tests/test_world.py`).
- **One long question, asked once.** `long_total` was right; `long_spread`, which needs three chapters far apart, is
  in the test split and was not asked.

## What plan 4 must know

- **The world is a 5-tuple now**: `world.build` returns the graph, the messages, the web's facts, the pages and the
  questions. Knowledge and plans add to it; a skill that must not disturb the bytes of the others gets its own
  stream names and its own retry loop, as the web did (`_build_web`).
- **A key must not share a wanted value with another skill's key** of the same world (`families.clashing`), and
  every key keeps the rules of `families.check_key`. A new family needs both.
- **The instance has a second local server.** A third (for knowledge) needs its own port setting, a pre-flight in
  `_check_up`, a place in `_PROCESSES` and, if it is on loopback, an address that is neither the mail's `127.0.0.1`
  (the extra certificate is matched by address) nor a port in use.
- **The question does not name its source**, and the model often tries the mail first. With four skills in one run
  that is what a user's question is like; a family whose answer exists in two skills with different values would be
  a trap of a new kind, and needs a rule for which one is right.
- **`web.research` needs a question that calls for it**, or it stays unmeasured: several pages to read and compare,
  where one search and one fetch do not do.
- **The rule against dead tools exists for the web alone** (`score.DEAD_WEB`); the mail has none. A new skill needs
  its own, and the mail could get one in the same change.
- **Size `quick` is three questions a skill**, 23 minutes for two skills beside the live daemon, of which one mail
  question took 16. Two more skills at the web's pace still fit the spec's hour; a second question that uses the
  daemon's whole 15 minutes brings it close.
