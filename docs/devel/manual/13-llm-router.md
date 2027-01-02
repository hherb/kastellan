# 13 — LLM router

The `llm-router` crate (`kastellan-llm-router`) is the **only** core-side
egress to a model backend. Every model call the agent core makes — the
planner, recall and memory embeddings, the notebook's sorter, the
CASSANDRA guard tier — goes through `Router::send` or `Router::embed`.

Two other crates in the workspace deliberately speak to a model or search
backend, and both are trusted sidecars rather than core: `embed-broker`
bridges a jailed worker's Unix socket to the operator's
OpenAI-compatible embedding endpoint (so in-VM workers can embed without
egress), and `search-broker` does the same for search. Neither is a way
for the core to reach a model.

> The crate-level doc comments in `llm-router/src/lib.rs` and
> `llm-router/src/config.rs` are the live source of truth; this chapter is
> the developer tour, as of mid-December 2026.

---

## Module layout

```
llm-router/src/
  lib.rs              Router: send, embed, props; response-size cap
  backend.rs          Backend enum (Local / Frontier) + as_tag for audit
  config.rs           RouterConfig, from_env, for_guard; env-var table
  messages.rs         ChatRequest / ChatResponse / ChatMessage / Usage
  embeddings.rs       EmbeddingRequest / EmbeddingResponse
  policy.rs           PolicyGate trait + DefaultLocalPolicy
  thinking.rs         ThinkingSwitch (wire dialect), ThinkingPolicy (per
                      request), thinking-leak detector
  completion_stats.rs CompletionStats — token/reasoning counts for audit rows
  logprob_score.rs    yes/no logprob renormalisation (the guard tier's score)
  error.rs            RouterError
```

---

## What it talks to

Every backend speaks the OpenAI-compatible HTTP API; there is no
authentication header (local backends on loopback). The router appends
`/chat/completions`, `/embeddings`, or — for llama.cpp — `/props` to a
configured base URL.

| Role | Config | Used by |
|---|---|---|
| **Local chat** | `KASTELLAN_LLM_LOCAL_URL` / `_LOCAL_MODEL` | Planner, notebook, sorter |
| **Embeddings** | `KASTELLAN_LLM_EMBEDDING_URL` / `_EMBEDDING_MODEL` (URL falls back to the local URL) | `memory::embed_query`, L1 and entity embed-on-insert |
| **Guard** | `KASTELLAN_LLM_GUARD_URL` / `_GUARD_MODEL` / `_GUARD_TAU` / `_GUARD_TIMEOUT_MS` | The injection guard's model tier ([chapter 11](./11-cassandra-pipeline.md)) |
| **Frontier** | `KASTELLAN_LLM_FRONTIER_URL` / `_FRONTIER_MODEL` | Nothing — refused (below) |

The guard is a separate `Router` built from `RouterConfig::for_guard`, with
its own timeout and its thinking dialect pinned to `chat_template_kwargs`
whatever the planner's setting says. Setting only one of its URL/model
pair is a config error, so a broken guard cannot look like an absent one.

The router's built-in default local URL is `http://127.0.0.1:8000/v1` on
every OS (vLLM or SGLang on Linux, oMLX on macOS). Ollama (`:11434`) and
llama.cpp's server work by setting `KASTELLAN_LLM_LOCAL_URL` — and
`kastellan-cli install` does exactly that on Linux, where it writes the
Ollama endpoint `http://127.0.0.1:11434` by default (macOS gets oMLX on
`:8000`; see `core/src/install/plan.rs`).

---

## Configuration

`RouterConfig::from_env()` reads (an empty value counts as unset; an
invalid value is a config error, never a silent default):

| Variable | Default | Purpose |
|----------|---------|---------|
| `KASTELLAN_LLM_LOCAL_URL` | `http://127.0.0.1:8000/v1` | OpenAI-compatible base URL |
| `KASTELLAN_LLM_LOCAL_MODEL` | `local-default` (placeholder; every deployment overrides) | Model name in the request body |
| `KASTELLAN_LLM_EMBEDDING_URL` | the local URL | Embedding base URL |
| `KASTELLAN_LLM_EMBEDDING_MODEL` | `embedding-default` | Embedding model name |
| `KASTELLAN_LLM_TIMEOUT_MS` | `180000` | Whole-request budget — bounds **generation**, not just connect (connect is separately capped at 5 s) |
| `KASTELLAN_LLM_DISABLE_THINKING` | `1` (on) | Ask a reasoning model not to think; `0` lets it think |
| `KASTELLAN_LLM_THINKING_SWITCH` | `chat_template_kwargs` | How that request is written: `chat_template_kwargs` (vLLM, SGLang, llama.cpp) or `reasoning_effort` (**Ollama**) |
| `KASTELLAN_LLM_GUARD_*` | unset (tier off) | See [chapter 11](./11-cassandra-pipeline.md) |
| `KASTELLAN_LLM_FRONTIER_URL` / `_MODEL` | unset | Forward-compatible seam only |

Two more `KASTELLAN_LLM_*` keys are read by the core at boot, not by the
router, because they are about the planner's turns:

| Variable | Default | Purpose |
|----------|---------|---------|
| `KASTELLAN_LLM_THINK_TIMEOUT_MS` | unset (no limit) | The most time one planner call **that thinks** may take; cut there, the turn is asked again without thinking ("A time limit for a thinking call", below) |
| `KASTELLAN_LLM_ROUTINE_EFFORT` | unset (none sent) | `low`, `medium` or `high`: the reasoning effort a routine planner turn asks the model for. Needs `KASTELLAN_LLM_THINKING_SWITCH=reasoning_effort` and `KASTELLAN_LLM_DISABLE_THINKING=0`, or the daemon stops at boot. ("How hard a routine turn thinks", below) |

### Thinking

There are two incompatible wire conventions for "don't think":
`chat_template_kwargs: {"enable_thinking": false}` and
`reasoning_effort: "none"`. ⚠️ **Ollama silently ignores the first**, so on
Ollama `KASTELLAN_LLM_DISABLE_THINKING` does nothing unless
`KASTELLAN_LLM_THINKING_SWITCH=reasoning_effort`. The router cannot send
both: vLLM 0.15 rejects `reasoning_effort: "none"` with a 400 on every
call. After a call that asked for suppression, the router checks the
response for reasoning text or reasoning-token counts and, if the backend
thought anyway, logs **one** WARN per process naming the setting to change.

A caller can override the config per request with
`ChatRequest::with_thinking(ThinkingPolicy::{RouterDefault, Suppress,
Allow, Effort(..)})`. The notebook picks it per turn (`scheduler::notebook::thinking`):
`Suppress` for the forced-answer turn and for every re-ask (the #945 re-ask
of an unusable reply, the table show-back, a turn cut off at `max_tokens` or
at the think limit); `Allow` for plan, replan and
answer-rewrite turns; routine turns keep the router default, or carry
`Effort` when the operator names one (below). Thinking-on vs.
off is a measured choice per deployment: on the reference hosts planning completed
more reliably with thinking on, so they run `KASTELLAN_LLM_DISABLE_THINKING=0`
with a much longer `KASTELLAN_LLM_TIMEOUT_MS` than the default.

### How hard a routine turn thinks

`reasoning_effort` is a scale: besides `"none"` it takes `"low"`, `"medium"`
and `"high"`. `ThinkingPolicy::Effort(ReasoningEffort::Low)` on a request
lets the model think and asks for that effort. The router writes it only in
the `reasoning_effort` dialect; `chat_template_kwargs` has no level, so there
such a request goes out unchanged.

The notebook sends an effort on **routine turns only**, and only when
`KASTELLAN_LLM_ROUTINE_EFFORT` names one (issue 1172). It is a setting and
not a default, because what an effort does belongs to the model and the
backend: measure it on yours. The daemon refuses to start on a value that is
not `low`, `medium` or `high` (`none` is refused on purpose: routine turns
that do not think are `KASTELLAN_LLM_DISABLE_THINKING=1`), on the
`chat_template_kwargs` dialect, and beside thinking turned off.

Why it exists, measured on the DGX on 2027-01-02 (`inkling-2-mini` on
Ollama; eight recorded routine turns, each the turn after a sift, asked
again several times; [log](../notes/notebook-experiments.md) #51):

| sent with | asked | median | mean | longest | 100 s or more | ran to the token cap |
|-----------|-------|--------|------|---------|---------------|----------------------|
| no effort (the model's own) | 32 | 49 s | 75 s | 485 s | 6 | 1 |
| `medium` | 48 | 17 s | 21 s | 84 s | 0 | 0 |
| `low` | 32 | 12 s | 33 s | 301 s | 2 | 2 |
| `none` (thinking suppressed) | 24 | 14 s | 26 s | 129 s | 1 | 0 |

The same turn took between 37 s and 485 s with no effort sent, so most of a
long turn is chance. A lower effort makes the usual turn three to four times
as fast, and by eye it decides no worse.

What this does **not** cure is the turn that never ends. With no effort sent
it is a decision made early and then doubted over and over; at `low` it is a
plain repetition loop (two of the 32, each about 300 s). Either runs to the
planner's token cap, and only then is the turn asked again without thinking
(#1047). ⚠️ **Set an effort only together with
`KASTELLAN_LLM_THINK_TIMEOUT_MS`**, which ends such a turn early.

**Measured in two benchmark campaigns** (two worlds, 14 mail questions, the
same model; log #53 and #54), beside the three campaigns with no effort:

| Settings | Mail score | Planner time | Median turn | Turns of 60 s or more | Failed calls |
|---|---|---|---|---|---|
| none (two campaigns) | 0.643, 0.821 | 3302 s, 2762 s | 15 s | 13, 12 | 3, 3 |
| think limit 90 s | 0.786 | 3148 s | 15 s | 3 | 14 (12 of them cut) |
| `medium` | 0.607 | 2693 s | 11 s | 2 | 7 |
| `medium` and think limit 90 s | 0.75 | 2005 s | 14 s | 0 | 5 (3 of them cut) |

- **`medium` by itself:** the usual turn was shorter and generated half the
  tokens, but two routine turns thought until the token cap all the same,
  about 290 s each, and the re-ask of one ran to the cap as well, told not
  to think and with no reasoning shown (issue 1180). The warning above is
  from that: 0 of 48 replays ran away, 2 turns of one campaign did.
- **Together with the limit:** the planner's time fell by about a quarter
  against the best campaign without either, only 3 calls were cut where the
  limit alone cut 12, and no call ran past 90 s.
- **The score cannot be told apart** in any pair of these campaigns. One
  thing to know before setting an effort: the question with no answer in
  one world was answered wrong in both campaigns with `medium` and right in
  the three without. Both times the reply said there was nothing, after a
  quarter of the searching, and named a near miss beside it.

No value is recommended yet, and none is set on the reference hosts: these
are the worlds the agent is tuned on, and a change counts when questions it
was never tuned on improve too.

### Sampling is the backend's

The planner (`scheduler/agent.rs`) and the sift sorter
(`notebook/sift/router_sorter.rs`) send **no `temperature`** (#1068), so the
model runs at whatever sampling its server is configured with. **Policy
(operator): each model runs on its vendor's sampling, set on the backend** —
an Ollama Modelfile, oMLX's model settings — not in code. Greedy decoding
(`temperature: 0`) was what made one reasoning model loop in its hidden
thinking until `max_tokens`: a replayed runaway looped at 0 in 2 of 2 runs and
stopped at the model's own sampling in 3 of 3
([experiments](../notes/notebook-experiments.md) #46–#48). The **guard tier
keeps `temperature: Some(0.0)`** (`cassandra/guard_model`): it reads one
token's logprobs and needs them reproducible. Don't add a `temperature` to a
planner-side request without a measured reason.

### Timeouts and output caps

- **Client-wide**: `KASTELLAN_LLM_TIMEOUT_MS`, set on the HTTP client.
- **Per request**: `ChatRequest.timeout: Option<Duration>` (never sent on
  the wire) bounds one call. The planner derives it from the fast lane's
  wall-clock ceiling — the time left, never below a 120 s floor, never
  above the configured timeout — so a slow call cannot outlive its task.
- **Per thinking call**: `KASTELLAN_LLM_THINK_TIMEOUT_MS`, when set, is a
  shorter timeout for a planner call that thinks
  (`ceiling::think_timeout`). See the next section.
- **Per reply**: `ChatRequest.max_tokens`. The planner caps a reply at
  `PLANNER_MAX_TOKENS` (16 384); a reply cut off there is recovered the
  same way as a timeout. The sorter's cap is `SORTER_MAX_TOKENS` (4096):
  some models reason hidden even when asked not to, and a smaller cap cut
  their verdicts off. How the planner spends these budgets is in
  [chapter 15](./15-planner.md).
- **Response body**: any model, embedding or `/props` response larger than
  `MAX_RESPONSE_BODY_BYTES` (64 MiB) is refused rather than buffered.
- A timeout stays a timeout: error-body reads preserve it as a transport
  error rather than flattening it into an HTTP-status error (the guard's
  boot probe depends on telling them apart).

### A time limit for a thinking call

How long a reasoning model thinks about one turn is mostly chance. Measured
on the reference host (issue 1172, [experiments](../notes/notebook-experiments.md)
#51): eight recorded planner prompts, each sent again four times unchanged,
took from 37 s to 485 s for the same prompt, all of it thinking. Across 32
kept benchmark runs (1884 planner turns) the turns that generated more than
2000 tokens were 10 % of the turns and 39 % of the planner's time. The long
turns do no arithmetic: the model works out again what a result's fields
mean, and doubts decisions it has already made.

`KASTELLAN_LLM_THINK_TIMEOUT_MS` bounds that. It is **unset by default**:
nothing changes until an operator sets it.

- **What it limits.** A planner call that thinks gets the limit as its
  timeout when that is shorter than the call's own (`ceiling::think_timeout`).
  Which calls think is the notebook's choice per turn ("Thinking", above) and
  the router's configured default. A call that does not think keeps its whole
  timeout: it has no thinking to cut. The sorter, the guard and embeddings
  are not touched.
- **What happens at the limit.** The call ends as a request timeout and
  writes its `plan.formulate_failed` row, which carries `think_limit_ms`.
  The same turn is then asked again once with thinking suppressed
  (`ceiling::cut_at_think_limit`, `notebook::ask`). If that call fails too,
  the turn is out of room like any timeout: the forced-answer turn when
  something was gathered, a failure in words when not.
- **Past the task's deadline** a cut turn is not asked again: the forced
  answer is the next turn anyway.
- **The value** is whole milliseconds, at least `10000` (a smaller number
  was almost surely meant as seconds) and below `KASTELLAN_LLM_TIMEOUT_MS`
  (a limit at or above it would never cut a call). Anything else stops the
  daemon at boot, naming the key.

What a value would have cut in those 1884 turns, had it been set:

| Limit | Turns cut |
|---|---|
| 60 s | 8.4 % |
| 90 s | 3.3 % |
| 120 s | 1.9 % |
| 150 s | 1.0 % |

The time thought up to the limit is lost, and the re-ask's reply is written
without thinking. Sent without thinking, the same eight prompts replied in a
median of 14 s, so a cut turn takes about the limit plus that.

**Measured at 90 s** (benchmark campaign `20270102T052443-full-c2`: two
worlds, 14 mail questions, the same model):

- **12 of 118 planner calls were cut** (10 %), three times the table's
  share. These questions sift a lot, and after 5 of the 6 sifts that kept
  nothing the next turn thought until the limit.
- **Every cut turn went on.** Eleven were asked again; the ten whose time
  is on record replied within 11 s to 67 s. One was cut past the task's
  deadline, and the forced answer followed. No task failed. No call ran
  longer than 92 s; the campaign before had one of 330 s, which cost it a
  question that was right this time.
- **It saved no time.** The campaign took 7585 s, the two before it 6419 s
  and 7288 s. The 12 cut calls cost 1084 s of thinking that was thrown away.
  The score, 0.786, cannot be told apart from 0.821 and 0.643 before.
- **"Without thinking" is not always short.** On this model a re-ask
  generated up to 2700 tokens with no reasoning shown.

So the limit bounds the worst turn, and at 90 s **by itself** it is not
shown to make a task faster or better. A higher value cuts fewer turns and
loses more with each. Beside a `medium` effort for routine turns it cut 3
calls in place of 12 and the planner's time fell by a quarter ("How hard a
routine turn thinks", above). No value is recommended yet; none is set on
the reference hosts.

A call that is **told not to think** is not held to the limit, and on this
model such a call has run to the token cap once, 291 s with no reasoning
shown (issue 1180).

To count the cut turns of a deployment:

```sql
SELECT count(*) FROM audit_log
WHERE actor = 'agent' AND action = 'plan.formulate_failed'
  AND (payload->>'request_timeout')::bool
  AND (payload->>'elapsed_ms')::bigint >= (payload->>'think_limit_ms')::bigint;
```

### What a reply can look like

`ChatResponse` is read leniently where backends differ, and strictly about
what the text is:

- **`content: null` or missing reads as `""`** (#939): an empty answer,
  which the callers already recover from (chapter 15), not a decode failure.
  A response with no `choices` at all is `AgentError::Decode` "the backend
  returned no choices".
- **`refusal` and `tool_calls`** are kept as raw JSON, deserialise-only,
  and only so they can be *named*: Kastellan never asks for tool calls and
  nothing runs one. `ChatMessage::instead_of_text` returns the key's name and
  the first 200 chars of what came in the text's place. The planner turns
  that into its own failure wording and does **not** ask again (issue 1076:
  re-asking a refusal just gets the refusal); the sorter counts it under the
  key's name in `sift.finished`'s `undecided_reasons`.
- **Blank means `messages::is_blank`**: whitespace *and* the zero-width
  characters `str::trim` keeps (U+200B–U+200D, U+2060, U+FEFF). Every
  "did the model say anything?" test in the planner and the sorter must use
  it, and nothing checks that they do.
- **`reasoning` / `reasoning_content`** are read only to measure thinking
  (length, the leak check); the text is never logged nor sent back.

### Usage accounting

Every `agent / plan.formulate` audit row carries `llm_usage` from
`CompletionStats`: prompt, cached, completion and reasoning tokens,
reasoning length, finish reason. A failed call writes
`plan.formulate_failed` instead, with `elapsed_ms`, `thinking` (whether the
call let the model think), `retry` (the turn's second call) and
`thinking_suppressed_retry`, plus `raw_head` / `raw_at_error` when a reply
came back but could not be used.
⚠️ `AgentError::Decode` sits at 120 bytes and clippy's `result_large_err`
refuses 128: a new field there or in `CompletionStats` needs a `Box`, and
only a cold clippy run says so. `null` means "the backend did not
report", never zero. Only counts, never text — the reasoning restates the
user's data. This is the first place to look when planning gets slow.

---

## Prompt-cache-friendly ordering

Local backends (Ollama and llama.cpp's in-memory prefix cache, oMLX's SSD
cache) skip prefill for the longest byte prefix a prompt shares with the
previous one. Kastellan's prompts are ordered to exploit that:

- The system message is assembled **most stable first** —
  `<base>`, `<handoff>`, `<tools>`, `<l0_meta_rules>`, `<l1_insights>`,
  `<skills>`, `<recalled>` (`core/src/prompt_assembly/assemble.rs`).
- The current time changes every minute, so it is **not** in the system
  message: it is the last key of the user message, behind the run
  history.

Measured on a ~39k-token prompt: 69 s to answer with its first bytes
changed, 4.2 s with only its tail changed. When you add anything to a
prompt, put it after everything that changes less often than it does.
`llm_usage.cached_tokens` tells you whether the cache is being hit.

---

## Public surface

```rust
use kastellan_llm_router::{ChatMessage, ChatRequest, EmbeddingRequest, Router, RouterConfig};

let cfg = RouterConfig::from_env()?;
let router = Router::new(cfg)?;

let req = ChatRequest {
    max_tokens: Some(512),
    temperature: Some(0.2),
    ..ChatRequest::new(
        router.config().local_model.clone(),
        vec![ChatMessage::system("You are an agent."),
             ChatMessage::user("Summarise these notes: …")],
    )
};
let resp = router.send(&req).await?;

let emb = router
    .embed(&EmbeddingRequest::single(router.config().embedding_model.clone(), "query text"))
    .await?;
```

Most core code does not call `embed` directly but goes through
`memory::embed_query`, which Matryoshka-truncates to the stored dimension
and writes the `actor='llm:router' action='embed'` audit row (see
[chapter 12](./12-memory-and-recall.md)).

The typed request/response shapes mean a future switch of wire format (an
Anthropic-native `/v1/messages`, say) is a translation inside this crate,
not a change at call sites.

---

## What the chokepoint guarantees today

1. **One core-side model-egress seam.** Nothing else in the core opens an
   HTTP connection to a model backend. The router's HTTP client ignores
   proxy environment variables (`no_proxy()`), so model traffic cannot be
   silently redirected through one. (Tool egress is a separate system: the
   per-worker egress proxy.)
2. **Stable typed surface.** Callers see `ChatRequest` / `ChatResponse`,
   not raw JSON; optional fields are omitted from the wire when unset, so a
   backend that never heard of a key sees a byte-identical payload.
3. **Audit-friendly.** `Backend::as_tag`, `CompletionStats` and the serde
   shapes fit the 4 KiB-capped `audit_log.payload` envelope
   (`db::audit::truncate_payload` fingerprints the rare oversized one).

---

## What is not built

- **Frontier dispatch (Phase 5).** The frontier URL/model can be set, but
  `DefaultLocalPolicy` always picks `Backend::Local`, and a policy that
  picked `Frontier` would get `RouterError::PolicyDeniedFrontier`. The
  planned gate decides local vs. frontier from task sensitivity (the
  `DataClass` CASSANDRA already enforces), token budget and per-tool
  ceilings, with the API key read from the secrets vault at dispatch time
  and never from env. `PolicyGate` (with separate `pick` / `pick_embed`)
  is the seam it plugs into.
- **Streaming.** No `stream: true` / SSE handling.
- **Native tool-call schemas.** The planner emits its plan as JSON in the
  reply text; `tool_calls` argument schemas are not used, and a `tool_calls`
  reply is reported, never run (above).
- **A token count for a timed-out call.** Without streaming, a call that
  timed out reports nothing about how far it got.

---

## Testing

The crate's integration tests (`llm-router/tests/*_e2e.rs`) bring up a
hand-rolled loopback HTTP listener that canned-responds — no mock-server
dependency and no real model needed. Core's daemon e2es use the shared
`tests_common::scripted_llm` (a queued, per-endpoint fake). Note its
default answers `/props` with a 503, which a configured guard reads as
"still loading" and waits up to 60 s for.

```sh
cargo test -p kastellan-llm-router
```

Live-model instruments live in `core/tests/` behind `#[ignore]` (e.g. the
Shieldstral checks in `guard_model_e2e.rs`, and `observation_capture.rs`)
and need a backend you started yourself — see
[chapter 3](./03-dev-env-macos.md#optional-local-llm)
for a local recipe.

---

## Adding a new backend

1. Add a variant to `Backend` in `backend.rs` and a tag in `as_tag`.
2. Add its config to `RouterConfig` and `from_env` (and the table in
   `config.rs`'s module doc and above). Invalid values must be errors.
3. Implement the dispatch arm in `Router::send` / `embed`.
4. Teach a `PolicyGate` when to pick it. The default must stay "never,
   unless explicitly opted into" — every backend widens the egress
   surface.
5. Keep any audit payload within the 4 KiB envelope.

Reviewers will reject a PR that adds a second model client outside this
crate. If you need to bypass the router, raise it on an issue first — the
router is where the Phase-5 policy gate becomes enforceable.
