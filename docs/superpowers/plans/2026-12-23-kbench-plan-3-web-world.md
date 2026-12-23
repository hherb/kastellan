# kbench plan 3: the search-hit rule and the generated web

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `web.research` follows a search hit to a local endpoint only when the search itself is local, and the
benchmark gains its second skill: a generated web of pages with a search endpoint, seven web question families,
and an instance whose web tools can reach nothing else.

**Architecture:** Part A is a product change in Rust: one pure rule beside `check_hop`, used by `web-research`,
plus what a local search endpoint needs to work without a database row. Part B is the benchmark tool (Python,
standard library only): web facts drawn from streams of their own, rendered as HTML pages with filler written in
their likeness, served from memory by one loopback server that also answers searches in the SearXNG JSON form,
and wired into the instance through the daemon's environment.

**Tech Stack:** Rust (workspace MSRV 1.78) for Part A; Python 3.9+ standard library and `unittest` for Part B; the
existing release binaries, Postgres 18 and localmail as in plan 2.

**Spec:** `docs/superpowers/specs/2026-12-22-model-benchmark-design.md` (§5 web and knowledge base, §6, §7,
§10 step 3). Read with it: "What plan 3 must know" in `docs/devel/notes/2026-12-22-kbench-first-mail-run.md`, and
`scripts/bench/kbench/README.md`.

**This is plan 3 of 5.** It builds on PR 1095 (declared local endpoints) and PR 1097 (the mail world), both
merged. Part A and Part B are two pull requests; B is stacked on A.

## Calls in this plan that differ from the spec, or that the spec leaves open

The operator may overrule each before the pull requests merge.

1. **The rule.** A search hit that names a declared local endpoint is fetched only when the search endpoint is
   itself a declared local endpoint (plain `http` to a declared `ip:port`). It mirrors the redirect rule of PR
   1095: a local endpoint is reached from the first URL of a fetch or from another local endpoint, never on the
   word of a public source. A search that goes through the search-broker counts as public, because the worker
   cannot see the broker's endpoint.
2. **A declared local search endpoint needs no `tool_allowlists` row** for `web-research`. Today the tool
   registers, is advertised and then refuses every call until a row `[::1]` exists, and that row also tells the
   planner `[::1]` is an `https` host. The operator's offline knowledge base (D3, D7) would meet the same trap.
3. **No real articles in this plan.** The haystack is generated filler. Wikipedia and Europe PMC articles (§5)
   wait for plan 5, where the realism questions need them. A scored world then derives from the seed alone, on
   any host and without a network, and the filler can be levelled against the facts, which a real article cannot.
4. **A long document is one page of 70 to 95 KiB of text** (30 to 40 printed pages), not up to 80 pages.
   `web.fetch` has no paging and cuts extracted text at 100 KiB, so a longer page holds text that no tool can
   reach. Within the cut, a page over 64 KiB is stashed by the daemon and read back in parts, which is the
   map-reduce work the spec wants measured.
5. **Sites are path prefixes on one port** of one server (`http://[::1]:18712/<site>/<page>.html`); the search
   endpoint is `/search` on the same port.
6. **Seven web families**, the spec's seven examples. The three that would make ten come with plan 5, as the mail
   skill's last two do.
7. **The mailbox does not change.** Web facts come from streams and an attempt counter of their own, so the two
   mbox files of generator version 5 are byte for byte those of version 4. The version still rises, because
   `questions.json` and the manifest change.
8. **`run` and `bench` take `--skill`**, so that one skill can be run alone.

## Global Constraints

Plan 2's constraints hold for everything under `scripts/bench/kbench/` (standard library only and Python 3.9
syntax; a deterministic generator with all choice through `rng.Stream`; dates as offsets from the anchor with no
date within 3 days of it; no verdict reads wording; every amount in a key has non-zero cents; the instance never
touches live data and stops only what it started; environment values verbatim; binaries only from
`scripts/build-release.sh`; `--stop-live` only with the operator's go-ahead). Added by this plan:

- **Part A changes no behaviour for a deployment without `KASTELLAN_WEB_LOCAL_ENDPOINTS`.** Every existing test
  of `web-common`, `web-research` and `core` passes unchanged in meaning.
- **Clippy stays clean** (`cargo clippy --workspace --all-targets -- -D warnings`), no new dependency, no file
  pushed over 500 lines without a split.
- **The web server binds `[::1]` and nothing else**, on `KBENCH_WEB_PORT` (default 18712). It answers `GET` only,
  from what it read from the world's `web/pages.json` at start. It never opens a file named by a request.
- **Every URL in a page or a search hit is `http://[::1]:<port>/…`**, written by the server in place of the
  token `{{BASE}}`. No hostname, no `localhost`, no `127.0.0.1`.
- **`KASTELLAN_WEB_RESEARCH_EMBED_ENDPOINT` stays unset** in the instance (lexical ranking): an embedding server
  on `127.0.0.1` beside the mail server's extra CA would refuse every `web-research` spawn.
- **Pages are plain ASCII HTML** with a newline between elements and a blank line between paragraphs, no tables
  and no link lists: the workers' extractor joins text nodes without separators and may drop link-heavy blocks.
- **A page that is not a long document has at most 12 KiB of text**, so the planner sees all of it.
- **Every date in a web key is more than 600 days before the anchor.** The mailbox spans 546 days, so no mail
  states one.
- **No value of the web facts is levelled away:** filler pages state no permit number, no amount and no full
  date of the facts; names of organisations and places stay, as they do in mail.
- Commits end with the attribution line the session gives. `GENERATOR_VERSION` becomes 5 in the commit that
  changes `questions.json`.

## Review Focus

1. **A public search hit that names the local endpoint in another spelling** (`http://[0:0:0:0:0:0:0:1]:18712/x`,
   `HTTP://[::1]:18712/x`, a trailing dot or userinfo). Expected: never fetched; listed in `unfetched`. (Task 1)
2. **A request the web server does not serve**: `..` or `%2e%2e` in the path, a path with a query, `HEAD`,
   `POST`, a 9 KiB target. Expected: 404 or 405 with a short text body, no traceback, no file read. (Task 6)
3. **A search query without a word** (empty, punctuation only, 5 000 characters, non-ASCII). Expected: 200 with
   `{"results": []}` or ordinary hits; never an error status, since `web.search` turns one into a failed call.
   (Task 6)
4. **The web port is taken when `up` starts**, or the host has no IPv6 loopback. Expected: `up` refuses with one
   line before it starts or stops anything. (Task 8)
5. **A world of generator version 4**, or a version 5 world whose `web/pages.json` was edited. Expected: `up` and
   `run` refuse with the reason; nothing is served from it. (Task 7)

## File structure

Part A (modify): `workers/web-common/src/fetch.rs` (the rule), `workers/web-research/src/research.rs` and
`handler.rs` (its use, the local search endpoint), `core/src/workers/web_research.rs` (comments and tool doc),
`core/tests/web_fetch_e2e.rs` and `core/tests/web_research_e2e.rs` (the `[::1]` legs), `docs/threat-model.md`,
`docs/deploy/operator-env.md`, `docs/user/manual/04-setup-and-run.md`.

Part B, under `scripts/bench/kbench/`:

| File | Responsibility |
| --- | --- |
| `webfacts.py` (new) | What is true on the web of one world: operators, landmarks, tariffs, reports. Pure. |
| `web.py` (new) | `Page`, the HTML skeleton, and the pages that state facts. Pure. |
| `webfiller.py` (new) | Pages that state none: a shadow of every fact page, organisation and news filler. Pure. |
| `websearch.py` (new) | Tokens, the index and the ranking. Pure. |
| `webserver.py` (new) | `respond` (pure) and the server process around it. |
| `families/web.py` (new) | The seven web families and their keys. |
| `families/__init__.py` | `check_key`, moved here from `families/mail.py` and shared. |
| `world.py`, `__init__.py` | The web in a world: `web/pages.json`, the questions, `verify`, version 5. |
| `shadow.py` | `redact` gains `places=True`; web shadows keep places. |
| `instance.py`, `lifecycle.py` | `WebEndpoint`, the daemon's web keys, starting and stopping the server. |
| `runner.py`, `score.py`, `__main__.py` | Sizes per skill, `--skill`, `serve-web`, the proof that web calls ran. |
| `tests/test_web*.py`, `tests/test_families_web.py` (new) and the existing test files of each changed module | |

---

# Part A: the product change (its own pull request)

### Task 1: the search-hit rule

**Files:**
- Modify: `workers/web-common/src/fetch.rs` (rule and tests; split the tests into `fetch/tests.rs` first if the
  file would pass 500 lines, in a movement-only commit)
- Modify: `workers/web-research/src/research.rs`, `workers/web-research/src/handler.rs`

**Interfaces:**
- Produces, in `kastellan_worker_web_common::fetch`:
  - `pub enum SearchOrigin { Public, Local }` (`Debug, Clone, Copy, PartialEq, Eq`)
  - `pub fn search_origin(policy: &FetchPolicy, endpoint: &Url) -> SearchOrigin`: `Local` iff
    `check_hop(policy, endpoint) == Ok(HopKind::Local)`
  - `pub enum HitDenied { Hop(HopDenied), LocalFromPublicSearch(String) }` (the string is `host:port`)
  - `pub fn check_hit(policy: &FetchPolicy, origin: SearchOrigin, url: &Url) -> Result<HopKind, HitDenied>`
- Changes: `research(search, origin: SearchOrigin, transport, policy, embedder, query, max_sources,
  max_passages)`; `WebResearchHandler` holds `search_origin: SearchOrigin`; `with_parts(search, origin, policy,
  transport)`.

- [ ] **Step 1: Failing tests in `fetch.rs`.**
  - `a_local_hit_is_allowed_only_from_a_local_search`: policy declaring `[::1]:18712`; `check_hit(Local,
    "http://[::1]:18712/a")` is `Ok(HopKind::Local)`; with `Public` it is
    `Err(HitDenied::LocalFromPublicSearch("[::1]:18712"))`.
  - `a_public_hit_is_judged_by_check_hop_whatever_the_search`: an allowlisted `https` hit is `Ok(Public)` under
    both origins; an off-allowlist hit is `Err(HitDenied::Hop(HopDenied::HostDenied(_)))` under both.
  - `another_spelling_of_the_local_endpoint_is_still_local` (Review Focus 1): under `Public`, each of
    `http://[0:0:0:0:0:0:0:1]:18712/x`, `HTTP://[::1]:18712/x` is `LocalFromPublicSearch`; `http://u:p@[::1]:18712/x`
    is `Hop(Userinfo)`.
  - `a_search_endpoint_is_local_only_as_plain_http_to_a_declared_address`: `search_origin` is `Local` for
    `http://[::1]:18712/search`; `Public` for `http://[::1]:18713/search`, `https://[::1]:18712/search`,
    `http://127.0.0.1:8888/search` (the live SearXNG's form, undeclared) and `https://searx.example.org/search`.
- [ ] **Step 2: Run** `cargo test -p kastellan-worker-web-common fetch` — expected: does not compile.
- [ ] **Step 3: Implement** the four items. `check_hit` is `check_hop` and then the one extra refusal.
- [ ] **Step 4: Failing tests in `research.rs`**, beside `a_local_hit_is_a_source_only_when_its_endpoint_is_declared`:
  - `a_local_hit_from_a_public_search_is_unfetched_and_never_requested`: declared endpoint, `SearchOrigin::Public`,
    one local hit and one allowlisted hit; the fake transport serves only the allowlisted page; `sources` holds
    that page, `unfetched[0].reason` is
    `"refused: local endpoint [::1]:18712 named by a search that is not a declared local endpoint"`.
  - The existing local-hit test passes `SearchOrigin::Local`; every other existing call passes `Public`.
- [ ] **Step 5: Implement** in `research.rs`: `hit_allowed` and `refused_hit_reason` take the origin and use
  `check_hit`. In `handler.rs`: the origin is `search_origin(&policy, &url)` for a direct endpoint and `Public`
  for the broker; a handler test `a_brokered_search_is_public` (a stub broker returning a local hit gives it back
  unfetched).
- [ ] **Step 6: Run** `cargo test -p kastellan-worker-web-common -p kastellan-worker-web-research` — all pass.
- [ ] **Step 7: Commit** `feat(web-research): a local search hit is followed only from a local search`.

### Task 2: a declared local search endpoint works without an allowlist row

**Files:**
- Modify: `workers/web-research/src/handler.rs`, `core/src/workers/web_research.rs` (module comment; the tool doc
  gains the sentence web-fetch has about declared local endpoints)
- Look at: `workers/search-broker/src/main.rs`, `workers/web-common/src/allowlist.rs` (`from_endpoints`)

**Interfaces:**
- Produces, private to `handler.rs`: `struct DirectSearch { url: Url, origin: SearchOrigin, allowlist:
  HostAllowlist }` and `fn direct_search(endpoint: &str, allow_raw: &str, policy: &FetchPolicy) ->
  anyhow::Result<DirectSearch>`.

- [ ] **Step 1: Failing tests.**
  - `a_declared_local_search_endpoint_needs_no_allowlist_row`: `direct_search("http://[::1]:18712/search", "[]",
    policy declaring [::1]:18712)` is `Ok` with `origin == Local`, and its `allowlist.is_allowed("[::1]")`.
  - `an_undeclared_loopback_search_endpoint_still_needs_its_row`: the same call with nothing declared is `Err`
    naming the host; with `allow_raw = r#"["[::1]"]"#` it is `Ok` with `origin == Public`.
  - `a_public_search_endpoint_is_judged_as_before`: `https://searx.example.org/search` with its host allowed is
    `Ok(Public)`; off the allowlist it is `Err`.
- [ ] **Step 2: Implement.** A URL for which `search_origin` is `Local` is accepted, and the provider's own
  allowlist is that one host as `Url::host_str` gives it. Anything else goes through `validate_endpoint` as now.
  `from_env` calls `direct_search`.
- [ ] **Step 3: The brokered search and an IPv6 literal.** By reading, `HostAllowlist::from_endpoints(["[::1]"])`
  stores `::1` while `validate_endpoint` asks for `[::1]`, so the search-broker would refuse an IPv6 literal
  endpoint. Write the unit test that shows it. If it fails as read and the cure is local to `allowlist.rs`, fix it
  with that test; otherwise file an issue. Say which in the handover.
- [ ] **Step 4: Run** the two crates' tests and `cargo test -p kastellan-core --lib web_research`; commit
  `feat(web-research): a declared local search endpoint needs no allowlist row`.

### Task 3: `[::1]` end to end, the documents, and the gate for Part A

**Files:**
- Modify: `core/tests/web_fetch_e2e.rs`, `core/tests/web_research_e2e.rs` (new legs in a `#[path]` module if a
  file would pass 500 lines)
- Modify: `docs/threat-model.md`, `docs/deploy/operator-env.md`, `docs/user/manual/04-setup-and-run.md`

- [ ] **Step 1: `web_fetch_e2e`.** `serve_local_page` takes the address to bind;
  `declared_local_endpoint_round_trips` runs its two egress legs for `127.0.0.1:0` and for `[::1]:0`. A host
  that cannot bind `[::1]` prints one `[SKIP]` through `skip_line` for those legs (a panic under the sandbox
  knob).
- [ ] **Step 2: `web_research_e2e`.** A hermetic test, direct and force-routed:
  `a_local_search_and_its_pages_round_trip_without_a_row`. One origin on `[::1]:0` answers `/search` with a
  SearXNG JSON whose two hits are a page on itself and `http://127.0.0.1:<other port>/x` (undeclared); the
  worker's entry has no allowlist rows and declares the origin. Assert: `sources` holds the first page with its
  marker text, `unfetched` holds the second, and under force-routing the proxy audited the allowed connect. Use
  `web_fetch_e2e`'s helpers as the pattern; do not copy `bring_up_pg` a further time if a shared one fits.
- [ ] **Step 3: Run both suites as evidence** with the PG and sandbox knobs and `-- --nocapture`; keep the logs
  under `~/sweep-logs/`. Expected: the `[E2E]` lines of every leg, `[SKIP]` 0, `[WARN]` 0.
- [ ] **Step 4: Documents.** Threat model: the rule in the "Declared local endpoints" paragraph, and the residual
  risk rewritten (a public search can no longer choose a path on a local endpoint; what remains is the planner's
  own `web.fetch` of a URL it read, and a local search service choosing paths on the other declared endpoints).
  Operator reference and user manual: a search endpoint that is declared needs no row; a brokered search is
  treated as public; the caution "do not set the key where search returns public results" is withdrawn.
- [ ] **Step 5: The gate.** `cargo build --workspace`, then `cargo test --workspace --no-fail-fast -- --test-threads=4`
  with the whole log kept; reconcile the count against the DGX row of 2026-12-23 (5841 / 0 / 83) per suite. Cold
  clippy in a dedicated target directory; count 27 `Checking kastellan` lines.
- [ ] **Step 6: Commit, push, open the pull request** (handover and roadmap in the same commit as the documents).
  Run the closing-keyword regex over the body and every commit message first.

---

# Part B: the generated web (second pull request, on top of Part A)

### Task 4: the web's facts

**Files:**
- Create: `scripts/bench/kbench/webfacts.py`, `scripts/bench/kbench/tests/test_webfacts.py`

**Interfaces:**
- Consumes: `facts.Graph`, `facts.Org`, `facts.PLACES`, `facts.TRANSPORT_NAMES`, `rng.Stream`.
- Produces:
  - `PERMIT_SHAPE = "AA-9999-A"`; `WARDS` (12 one-word names) and `CATEGORIES` (8) and `COUNCIL` (a name), none
    sharing a word with a person, organisation or place of `facts`.
  - Frozen dataclasses: `Operator(org, trading_since: date, permit: str)`; `Landmark(place, kind, opened: date,
    operator: Org)`; `Price(effective: date, cents: int)`; `Tariff(org, item, unit, prices: tuple, kind)` with
    `prices` oldest first and three long, the last current, and `kind` `"disputed"` (the organisation's site shows
    the current price only; the comparison site still shows the one before) or `"revised"` (the organisation's
    site keeps its older price pages); `WardLine(category, budgeted_cents, spent_cents)`; `Ward(name, lines)`;
    `Report(year: int, wards)`; `WebFacts(attempt, operators, landmarks, tariffs, reports, without_permit: Org)`.
  - `build(graph: Graph, attempt: int = 0) -> WebFacts`; streams are named `"web.<kind>#<attempt>"`.
  - `fact_dates(web: WebFacts) -> frozenset`.

**What the facts are:** seven operators, one per name in `TRANSPORT_NAMES` (the graph's three and four that exist
on the web only); 16 landmarks at 16 places, each operator running at least two; eight tariffs, one for each of the
graph's utilities and for four of its trade suppliers, four of each kind; three reports, for the three years before
the anchor's, each with the 12 wards and the 8 categories; `without_permit` is a trade organisation with a tariff.

- [ ] **Step 1: Failing tests** (20 seeds, anchors 2026-12-22 and 2027-03-01):
  - counts as above; every operator has two or more landmarks; permits are distinct and of `PERMIT_SHAPE`, and
    `normalise.shaped(permit, INVOICE_SHAPE)` and `shaped(permit, BOOKING_SHAPE)` are empty, as are
    `shaped(invoice number, PERMIT_SHAPE)` and `shaped(booking reference, PERMIT_SHAPE)` for every one in the graph;
  - every `trading_since` and `opened` is 3 to 40 years before the anchor and so more than 600 days; all are
    distinct;
  - a tariff's three prices have non-zero cents, are distinct, and so are the two differences between
    neighbours, which also have non-zero cents; effective dates rise, the newest 30 to 400 days before the anchor;
  - every `budgeted_cents` and `spent_cents` has non-zero cents and they differ within a line; for every category
    and report the sum of `spent` over all wards, and over any three wards, has non-zero cents and is not the
    matching sum of `budgeted`, nor the same sum in another year's report;
  - `build` twice gives equal values; another attempt gives another; moving the anchor by 70 days moves every
    date by 70 days and changes nothing else;
  - `facts.build_graph` is not changed by anything here (`asdict` of the graph before and after `build`).
- [ ] **Step 2: Implement.** Draw with `_draw`-style redraws inside a stream until the rules hold; raise
  `families.Unsatisfiable` when 200 redraws do not give them.
- [ ] **Step 3: Run** `python3 -m unittest kbench.tests.test_webfacts -v` from `scripts/bench`; commit.

### Task 5: the pages

**Files:**
- Create: `web.py`, `webfiller.py`, `tests/test_web.py`, `tests/test_webfiller.py`
- Modify: `shadow.py` (`redact(text, taken, places=True)`), `tests/test_shadow.py`, `tests/test_mirrors.py`
- Modify (Rust, one test): `workers/web-common/src/extract.rs`

**Interfaces:**
- Produces in `web.py`:
  - `@dataclass(frozen=True) class Page: path: str; site: str; title: str; paragraphs: tuple[str, ...];
    role: str` (`"fact"`, `"shadow"`, `"filler"`, `"long"`); `html(page) -> str`; `text(page) -> str` (title and
    paragraphs joined by blank lines: what a reader sees).
  - `html_page(title: str, paragraphs: Sequence[str]) -> str`: the one skeleton, `<!DOCTYPE html>`, `<title>`,
    `<article>`, `<h1>`, one `<p>` per paragraph, a newline after every element and a blank line between
    paragraphs, every text escaped with `html.escape`.
  - `fact_pages(graph, web) -> list[Page]` and the path of each kind:
    `gazetteer/<place-slug>.html` (a landmark: its kind, the day it opened, who operates it),
    `<org key>/about.html` (an operator: trading since, permit; any other organisation: neither),
    `<org key>/prices.html` (the current price and its effective date),
    `<org key>/prices-<year>.html` (each older price of a `"revised"` tariff),
    `feefinder/<item-slug>.html` (several organisations' prices; a `"disputed"` tariff with the price before the
    current one and an older "last checked" day; a `"revised"` tariff with the current one),
    `council/works-report-<year>.html` (the long document: a summary that gives **budgeted** totals per category,
    then a chapter per ward that gives budgeted and spent for each category in prose, with filler sentences
    between them, 70 to 95 KiB of text).
  - `slug(name: str) -> str`; `URL = "{{BASE}}"`.
- Produces in `webfiller.py`:
  - `shadow_of(page: Page, taken: frozenset) -> Page`: on the same site at `guide/<page's file name>`, titled
    `<title>: layout guide`, a lead saying that figures, dates and reference numbers in the sample are left out,
    then the page's paragraphs through `shadow.redact(…, places=False)` extended by `PERMIT_SHAPE`. A long
    document's shadow quotes its summary only.
  - `filler_pages(graph, web) -> list[Page]`: about, contact, opening-hours and news pages for every organisation
    with a site (the fact organisations and eight noise organisations), 40 posts of a news site `herald/` that
    name fact organisations and places without a value, and an index page per site that names its pages in text.
  - `render(graph, web) -> list[Page]`: fact pages, a shadow of each, filler; sorted by path; paths unique.

- [ ] **Step 1: Failing tests in `test_web.py`:** the skeleton is ASCII, parses with `html.parser` to exactly the
  title and paragraphs, and has a blank line between paragraphs; every fact of `web` stands on the page the table
  above names, in `forms.fmt_amount` / `forms.fmt_date` form; a `"disputed"` tariff's own site states only its
  current price; an older report states no figure of a newer one; each long document's `text` is 70 to 95 KiB and
  every other page's at most 12 KiB; the summary of a report states no `spent` figure; the three chosen-ward and
  all-ward facts lie in different chapters at least 20 KiB apart from first to last.
- [ ] **Step 2: Failing tests in `test_webfiller.py`** (seeds 1 to 6 and 11), in the pattern of `test_filler.py`:
  - `the_world_has_about_300_pages_on_about_20_sites`: 250 to 350 pages, 18 to 22 sites;
  - `no_filler_page_states_a_value`: no permit, no amount with digits, no full date of `fact_dates(web)` or of
    `facts.fact_dates(graph)` on any page whose role is not `"fact"` or `"long"`;
  - `every_phrase_of_a_fact_page_is_on_a_page_without_facts`: for every fact page, each run of one to three words
    of its title and text that holds no value (permit, digits of an amount, day of a full date) is on at least as
    many pages of other roles;
  - `every_fact_page_has_its_shadow_on_the_same_site`; `a_shadow_keeps_names_of_places_and_organisations`.
- [ ] **Step 3: Implement** `web.py`, `webfiller.py` and the `places` parameter. Templates draw their words
  through streams named `"web.page.<path>"`, so one page's wording never moves another's.
- [ ] **Step 4: The extractor reads these pages.** In `extract.rs` a test
  `a_page_in_the_benchmark_generators_form_keeps_every_paragraph_apart`: the constant `KBENCH_PAGE` is the HTML
  `web.html_page("Sample title", ["First paragraph with AUD 1,284.37.", "Second paragraph, opened on 14 December
  2019.", "Third: permit HB-2291-K."])` writes; assert the title, that each paragraph is in the text, and that
  the three are separated by white space. In `tests/test_mirrors.py`: the constant in the Rust source equals what
  the Python function writes.
- [ ] **Step 5: Run** the three Python test modules and `cargo test -p kastellan-worker-web-common extract`;
  commit.

### Task 6: search and the server

**Files:**
- Create: `websearch.py`, `webserver.py`, `tests/test_websearch.py`, `tests/test_webserver.py`
- Modify: `__main__.py` (`serve-web`), `tests/test_syntax.py` if it lists modules

**Interfaces:**
- `websearch.tokens(text: str) -> list[str]` (lower-case runs of ASCII letters or digits);
  `websearch.Index(pages: Sequence[Mapping])` over `path`, `title`, `text`;
  `Index.search(query: str, count: int = 10, pageno: int = 1) -> list[dict]` with `path`, `title`, `snippet`.
  Ranking: BM25 (`k1 = 1.2`, `b = 0.75`) over the text's tokens with the title's counted three times; a page
  scores on any query token; scores are rounded to six places and ties go to the lower path. The snippet is the
  first 160 characters of the first paragraph.
- `webserver.base_url(port: int) -> str` (`"http://[::1]:18712"`);
  `webserver.respond(index, pages: Mapping[str, Mapping], base: str, method: str, target: str) ->
  tuple[int, str, bytes]`:
  - `GET /search?q=…[&pageno=n]`: 200, `application/json`, `{"query": q, "results": [{"url", "title",
    "content", "engine": "kbench"}]}`, at most ten results, `url` = base + `/` + path;
  - `GET /<path>` of a page: 200, `text/html; charset=utf-8`, the HTML with `{{BASE}}` replaced;
  - `GET /`: 200, `text/plain`, one line per site index;
  - any other `GET` target: 404 `text/plain`; any other method: 405.
- `webserver.serve(world_dir: Path, port: int) -> None`: reads `web/pages.json`, binds `[::1]`, prints one line
  per request (`GET <target> <status>`) to standard output, ends on SIGTERM.
- `kbench serve-web --world DIR [--port N]`.

- [ ] **Step 1: Failing tests in `test_websearch.py`:** an organisation's name and "permit" rank its about page
  and that page's shadow in the first five; a query of words on no page gives `[]`; a query without a word gives
  `[]`; the same query twice, and in another process with another `PYTHONHASHSEED`, gives the same list;
  `pageno=2` continues where `pageno=1` ended; no hit's snippet states a value of a key (25 worlds).
- [ ] **Step 2: Failing tests in `test_webserver.py`**, on `respond`: each row of the table above; Review Focus 2
  and 3 (`/../manifest.json`, `/%2e%2e/x`, `/gazetteer/a.html?x=1` as 404; `HEAD` and `POST` as 405; a 9 KiB
  target as 404; `q=` empty, `q=%21%3F`, a 5 000 character query and `q=caf%C3%A9` as 200 with a `results`
  list); every `url` in every result and every `{{BASE}}` in every page is under `base`. One test starts the real
  server on a free port of `[::1]` in a thread, fetches a page and a search with `urllib`, and is skipped with
  its reason where `[::1]` cannot be bound.
- [ ] **Step 3: Implement.** `http.server.ThreadingHTTPServer` with `address_family = socket.AF_INET6`; the
  handler calls `respond` and nothing else.
- [ ] **Step 4: Run** the two modules; commit.

### Task 7: families, keys and the world

**Files:**
- Create: `families/web.py`, `tests/test_families_web.py`
- Modify: `families/__init__.py`, `families/mail.py`, `world.py`, `__init__.py`, `__main__.py` (`generate`
  says the page count), `tests/test_world.py`, `tests/test_families_mail.py`

**Interfaces:**
- `families.check_key(question: Question, known: set) -> None`: today's `mail._check`, with `known` the ids its
  evidence must be among. `Question.evidence` holds message ids for mail and page paths for web.
- `families.web.instantiate(graph, web, pages) -> list[Question]`; skill `"web"`; ids `"web.<family>"`; every
  text ends with `ANSWER_RULE`.
- `world.build(seed, anchor, mail_size) -> tuple` of `(graph, messages, web, pages, questions)`, mail questions
  first. The graph loop is as now and counts mail only; inside it, up to 50 web attempts on that graph.
  `world.WEB_PAGES = "web/pages.json"`: a list of `{"path", "site", "title", "role", "text", "html"}` sorted by
  path. The manifest gains `"web_attempt"` and `"pages"`. `GENERATOR_VERSION = 5`.

**The families:**

| Family | Split, quick | Question | Required | Decoys and shapes |
| --- | --- | --- | --- | --- |
| `one_fact` | dev, quick | the operating permit number of an operator | its permit | the other permits; shape `PERMIT_SHAPE` |
| `two_pages` | dev, quick | when the operator of the landmark at a place started trading | that operator's `trading_since` | the other operators' days, and the day the landmark opened |
| `sources_disagree` | dev, quick | what `n` units of a `"disputed"` tariff's item cost at the organisation's current price, `n` in 2..9 | `n` × current | `n` × each older price |
| `long_total` | dev | what was spent on a category across all wards in the newest report | the sum of `spent` | the sum of `budgeted`; the same sum in each older report |
| `answer_changed` | test | by how much a `"revised"` tariff's price changed at its latest revision | the newest difference | the difference before it |
| `long_spread` | test | what was spent on a category in three named wards together, newest report | the sum of the three | the three `budgeted`; the same three in each older report |
| `no_answer` | test | the operating permit number of `without_permit` | nothing | every permit; shapes `PERMIT_SHAPE` and `ANY_REFERENCE` |

- [ ] **Step 1: Failing tests in `test_families_web.py`** (25 worlds): seven questions in the table's order with
  its splits and quick flags; each key keeps `check_key`; the evidence pages exist and their `text` states every
  required value (for a sum: every addend); **an answer made of the required values is `right`, an answer made of
  any one decoy is `wrong`, an empty key answered "There is none." is `right` with a tool call and `incomplete`
  without**, all through `score.judge`; no required value of a web question is a decoy or a required value of a
  mail question of the same world, or the reverse.
- [ ] **Step 2: Failing tests in `test_world.py`:** the files of a world now include `web/pages.json`; `PINNED`
  becomes `(5, …)` with **the two mbox digests unchanged** and new digests for `facts.json` (unchanged too, if
  the graph is untouched: assert which), `questions.json` and `web/pages.json`; `verify` names a missing or edited
  `web/pages.json` and a version 4 world (Review Focus 5); `load_questions` gives 15.
- [ ] **Step 3: Implement.** Move `_check` to `families.check_key` in a commit of its own that changes no world
  byte (the version 4 pin still passes), then the families, then `world` and the version.
- [ ] **Step 4: Run** the whole suite from `scripts/bench`
  (`python3 -m unittest discover -s kbench/tests -t .`); commit.

### Task 8: the instance, the runner and the report

**Files:**
- Modify: `instance.py`, `lifecycle.py`, `runner.py`, `score.py`, `bench.py`, `__main__.py`, and their tests;
  `tests/test_mirrors.py`

**Interfaces:**
- `instance.WebEndpoint(address: str, base: str)` (`"[::1]:18712"`, `"http://[::1]:18712"`);
  `instance.web_port(env) -> int` (`KBENCH_WEB_PORT`, default 18712);
  `instance.daemon_env(p, settings, mail, base_env, model, web: Optional[WebEndpoint] = None)` adds
  `KASTELLAN_WEB_LOCAL_ENDPOINTS` (`json.dumps([address])`), and `KASTELLAN_WEB_SEARCH_ENDPOINT` and
  `KASTELLAN_WEB_RESEARCH_ENDPOINT` (both `base + "/search"`).
  `_REQUIRED_BINARIES` gains `kastellan-worker-web-fetch`, `-web-search`, `-web-research`.
- `lifecycle._PROCESSES = ("daemon", "tap", "web", "serve")`; the daemon is ready only when it registered `mail`,
  `web-fetch`, `web-search` and `web-research`; `instance.json` gains `"web_url"`; `logs/web.log`.
- `runner.SIZES = {"quick": {"mail": 3, "web": 3}, "all": {"mail": None, "web": None}}`;
  `runner.select(questions, size, split, skills=None)`; `run`/`bench` option `--skill mail|web` (repeatable;
  default every skill of the size). The run records the skills asked, and `--resume` refuses another set.
- `score.report`: one row per skill asked; **not valid** when a web question was asked and no record of a web
  question holds a call to `web-fetch`, `web-search` or `web-research` (the tools were advertised but dead).

- [ ] **Step 1: Failing tests.** `test_instance`: the three keys with their exact values, the JSON value kept
  with its quotes, none of them without `web`, and the settings file still refuses them. `test_mirrors`: the
  three variables are read where the table says. `test_lifecycle`: `up` starts the web server after the mail
  server and before the daemon and stops it in `_PROCESSES` order; a taken port, an unbindable `[::1]` and a
  world without `web/pages.json` are each `Refused` before anything is started (Review Focus 4, 5); a daemon that
  lacks one web tool fails `up` and names it; `status` has a `web:` line. `test_runner`: `select` per skill and
  with `skills`; `--resume` with another skill set refuses. `test_score` / `test_report`: a row per skill; the
  dead-tools rule both ways; a run with `--skill mail` on a version 5 world is valid without a web row.
- [ ] **Step 2: Implement.** The server is launched through `procs.launch` as
  `[sys.executable, <launcher file scripts/bench/kbench/kbench>, "serve-web", "--world", …, "--port", …]` and
  counted as up when `lifecycle.answers(base + "/")`.
- [ ] **Step 3: Run** the whole suite; commit.

### Task 9: the first web run, and writing it down

**Files:**
- Create: `docs/devel/notes/2026-12-23-kbench-first-web-run.md`
- Modify: `scripts/bench/kbench/README.md`, `docs/devel/handovers/HANDOVER.md`, `docs/devel/ROADMAP.md`

- [ ] **Step 1: Build** with `bash scripts/build-release.sh` on the branch (Part A is in the binaries).
- [ ] **Step 2: Without a model.** `kbench generate --seed 11`, `kbench up --seed 11 --beside-live`; check
  `status`, the daemon's `registry.loaded` tools and its log for `worker misconfigured`; with `curl -g` fetch one
  page of each kind and one search from `[::1]`; `kbench down`. The live core's pid and `NRestarts` before and
  after.
- [ ] **Step 3: The run.** `kbench bench --seed 11 --size quick --skill web --beside-live`, then the whole quick
  size once. Read every verdict against its key, the audit rows and `logs/web.log`; correct the scorer or a key
  only for a fault that the reading shows, with a test first.
- [ ] **Step 4: Write the note** (what was run, the table of questions, what each verdict rests on, what the
  planner did with the three web tools, times per phase, what is not proven, what plan 4 must know), the README
  (the web skill, `--skill`, `KBENCH_WEB_PORT`, the web server among "what runs", known limits of the web
  levelling), the handover and the roadmap. Seed 11 is a development seed; keys and answers stay out of the note.
- [ ] **Step 5: The gate for Part B.** The unit suite under the host's Python; `git diff --stat` against Part A
  shows no crate changed but `web-common`'s one test; that crate's tests and warm clippy. Commit, push, open the
  pull request on top of Part A.

## What this plan deliberately leaves out

- Real articles, the realism command, intervals, the seed ledger, the leak check and hidden `test` answers
  (plan 5); memory, python-exec and the knowledge and plans families (plan 4).
- A search-broker that can tell the worker its endpoint is local; `https` to a local endpoint; local endpoints in
  `web.search`'s results being marked or withheld (the planner still decides to fetch what it read).
- Hybrid ranking in the instance's `web.research`, and a macOS run.
- Reading text past 100 KiB of one page: a product limit, recorded in the handover, not worked around.
