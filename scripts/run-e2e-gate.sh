#!/usr/bin/env bash
# run-e2e-gate.sh — run a gated e2e tier as EVIDENCE, not as a formality.
#
# WHY THIS EXISTS
# ---------------
# A REQUIRE knob (`KASTELLAN_*_REQUIRE_E2E`) turns a tier's `[SKIP]`s into
# failures, which closes half the false-green class. It cannot close the other
# half, because **the knob only fires from inside a test body**:
#
#     KASTELLAN_GLINER_RELEX_REQUIRE_E2E=1 \
#       cargo test -p kastellan-core --test gliner_relex_e2e happy_pat   # typo
#     → 0 passed; 0 failed; 4 filtered out
#     → exit 0
#
# A green run, the knob set, no model loaded, and not one `[SKIP]` line —
# because no test body ran. Inferring "it ran" from the absence of a `[SKIP]`
# is unsound (issue #664). The same shape hides a test renamed out of
# collection, and a `--exact` filter with a bare test name, which matches
# nothing for a lib test and reported 9 mutants "surviving" against zero tests.
#
# THE CONTRACT
# ------------
#   Every gate needs a REQUIRE knob AND a positive control that fails when
#   zero tests ran.
#
# This script is the positive control. It sets the profile's knobs, keeps the
# WHOLE log (a truncated gate log is not a gate), and then asserts counts that
# a filtered-out run cannot satisfy:
#
#   1. a PER-TIER `[E2E]` floor. Emitted by `RequireKnob::announce` on the
#      SUCCESS path of a precondition, and only under a truthy knob — so each
#      one means "a demanded precondition was actually met here".
#   2. libtest's reported `N passed` >= the profile's MIN_PASSED, summed across
#      the run's suites. This is the one that catches the name-filter typo.
#   3. an optional per-profile cap on `[SKIP]` lines, and a hard zero on
#      `[WARN]` lines.
#   4. every test binary the run started reached the neutralising panic hook
#      (a `[panic-hook]` line inside its cargo `Running` section), and an
#      optional per-profile cap on `[panic]` lines (#748).
#   5. no counted marker landed MID-LINE, after libtest's `test <name> ... `,
#      where every anchored count above is blind to it (#755).
#   6. libtest's `N ignored`, summed across the run's suites, is exactly the
#      profile's IGNORED (#876; a cap until #882).
#   7. libtest's `N filtered out`, summed the same way, is exactly the
#      profile's FILTERED_OUT (#880).
#   8. every `Running` binary printed exactly one whole `test result:` line, so
#      no binary's counts went unread.
#   9. every one of those summaries ran at least one test (passed + failed),
#      so no suite hid behind the run-wide floors (#823).
#
# ⚠️ **The `[E2E]` floors are per TIER, not per run, and that is load-bearing.**
# A single total is satisfied by whichever knob happens to be chattiest: the
# `gliner` profile also sets the Postgres knob, so one `[E2E] Postgres-backed:`
# line would clear a total floor of 1 while proving nothing whatever about the
# 1.3 GB model tier — #651's fixture with #714's evidence pasted over it. The
# tier name is already in the line (`[E2E] <tier>: <detail>`), so counting per
# tier costs one grep and makes each floor say what it means.
#
# ⚠️ **A per-tier floor of 1 is enough, and a bigger number is worse.** Deleting
# any single `announce` call drops that tier's count to 0 and trips its floor.
# A floor near the observed total (guard-tier emits 44) would be a second place
# the test census lives — it rots on the next added test, somebody lowers it,
# and the gate stops gating. The old single floor of 4 against an observed 44
# could not detect a lost `announce` at all, which is precisely what its own
# failure text offered to diagnose.
#
# USAGE
#   bash scripts/run-e2e-gate.sh <profile> [extra cargo args...]
#   bash scripts/run-e2e-gate.sh --list
#
# Extra arguments are appended to the cargo invocation, before the `--`. Pass
# cargo flags there (e.g. `--no-fail-fast`), never a test-name filter: every
# test a filter drops counts as `filtered out` and fails FILTERED_OUT (#880).
set -uo pipefail

# ⚠️ Not merely a shebang formality. Under zsh — the login shell on both of this
# repo's hosts — arrays are 1-indexed, so `${PIPESTATUS[0]}` is EMPTY and the
# "did the test run itself fail?" check silently disappears. `set -u` does not
# catch it: the array exists, index 0 is just empty. Refuse rather than judge.
if [ -z "${BASH_VERSION:-}" ]; then
  echo "run-e2e-gate.sh: must run under bash (got ${SHELL:-an unknown shell})." >&2
  echo "  In zsh \${PIPESTATUS[0]} is empty, so the cargo exit code would go unchecked." >&2
  echo "  Run: bash scripts/run-e2e-gate.sh <profile>" >&2
  exit 2
fi

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)" || {
  echo "run-e2e-gate.sh: cannot resolve the repository root" >&2
  exit 2
}
cd "$REPO_ROOT" || { echo "run-e2e-gate.sh: cannot cd to $REPO_ROOT" >&2; exit 2; }

# shellcheck disable=SC1090,SC1091
source "$HOME/.cargo/env" 2>/dev/null || true

# ---------------------------------------------------------------------------
# Preflight every external tool the script uses.
#
# macOS has no GNU `timeout`, and a classifying pipe swallows the
# "command not found" so the failure reads as the thing being measured. Check
# up front, by name, and say which one is missing. The list is every external
# this file invokes — if you add one, add it here; "every" is a claim the
# preflight either honours or should not make.
# ---------------------------------------------------------------------------
for tool in cargo grep awk tee date uname basename mkdir env sort sed; do
  command -v "$tool" >/dev/null 2>&1 || {
    echo "run-e2e-gate.sh: required tool not found on PATH: $tool" >&2
    exit 2
  }
done

# ---------------------------------------------------------------------------
# Profiles.
#   name | knobs | E2E floors | MIN_PASSED | MAX_SKIP | cargo args | harness args | os | MAX_PANIC | IGNORED | FILTERED_OUT
#
# E2E floors are `tier=N[,tier=N...]`, where `tier` is the phrase the knob was
# constructed with and the string that appears in `[E2E] <tier>: <detail>`:
#   supervisor-backed  Postgres-backed  sandboxed  guard-tier  micro-VM  gliner-relex
#   gliner-installed-venv  live-localmail
#
# MIN_PASSED is a LOWER BOUND, deliberately: an exact count is a second place
# the test census lives and it goes stale the next time a test is added, at
# which point somebody lowers it and the gate stops gating. A floor survives
# every addition untouched; the only thing that disturbs it is a suite
# SHRINKING, and that is itself worth noticing.
#
# ⚠️ A floor of 0 is not a gate. Every profile's MIN_PASSED must be >= 1 and
# every profile must name at least one E2E floor — enforced at startup by
# `validate_profiles`, not merely asserted here. (A rule nothing enforces is
# the exact shape this whole script argues against.)
#
# MAX_SKIP is `any` or a number. `guard-tier` is 0: every precondition in its
# `bootstrap()` is knob-routed, so a `[SKIP]` there is by definition a bypass.
# `worker-report` is 0 for the same reason: its one precondition is
# `skip_if_sandbox_unavailable`, and the other four suites' parents read no knob.
# `mail-live` is 0: its one precondition, `live_localmail::credentials_or_skip`,
# is knob-routed, and `scripts/mail/live-shape-gate.sh` refuses to start
# without the credentials. `launchd` and `container` are 0 for the reasons in
# their own paragraphs below. `pg-lib` is 0: core's lib binary reads a knob in
# two tests only (the notebook and sift loops) and has no hand-written `[SKIP]`
# site, so a `[SKIP]` there is one added after the knob checks, with the loop
# body unrun. `pg`, `gliner` and `microvm` stay `any` while #718's 92
# hand-written `[SKIP]` sites exist.
#
# ⚠️ Harness args are per profile because the Firecracker suites are `#[ignore]`:
# WITHOUT `--ignored` the whole tier reports green having booted no VM, every
# suite exit 0, and `KASTELLAN_MICROVM_REQUIRE_E2E=1` does NOT catch it — the
# knob fires from inside a test body and an ignored body never runs. That is the
# same hole as #664 on a different tier, which is why the floors below are what
# actually gate it.
#
# ⚠️ `@FIRECRACKER_SUITES` is resolved by GREP at run time, not hand-listed. A
# hand-written roster goes stale the day a suite is added, and the gate then
# reports green over a tier it never selected — a guard sharing its census's
# blind spot.
#
# ⚠️ The `os` field exists because **a whole test file can be
# `#![cfg(target_os = "linux")]`**, in which case the Mac compiles NOTHING in it
# and `cargo test --test <name>` yields an empty binary: `0 passed`, exit 0.
# Every Firecracker suite is exactly that. Without this field the microvm
# profile on the Mac fails its own floor with "0 tests passed", which reads as a
# broken gate rather than as "wrong host" — and a gate that cries wolf is a gate
# somebody stops running. `any` means the profile is host-agnostic.
#
# MAX_PANIC is `any` or a number, like MAX_SKIP, and counts `[panic]` lines —
# the neutralising hook's rendering of a panic (#742). A panicking TEST already
# fails the run; what this catches is a panic inside a PASSING one (a caught
# panic, a panic on a non-test thread). No `--test` suite any profile selects
# has a `#[should_panic]`, so 0 is reachable. ⚠️ **Only write a number you
# MEASURED on a real run of that profile** — an unmeasured 0 is a gate that
# cries wolf. ⚠️ `pg-lib`'s 0 is measured and depends on test ORDER: core's lib
# binary has two `#[should_panic]` tests (`recall_assembly`) and two
# `catch_unwind` tests (`channel`), and they print no `[panic]` line only
# because they run before the binary's first knob read (`scheduler::notebook`)
# installs the hook. A knob-reading unit test in a module that sorts before
# them turns them into `[panic]` lines: measure, and write that number.
#
# ⚠️ **The cap has no floor and cannot have one.** Zero `[panic]` lines from a
# binary whose panics went through the DEFAULT hook looks exactly like zero
# from one that never panicked. The per-binary `[panic-hook]` check below is
# what separates the two — the cap is only sound because that check exists.
# ⚠️ And only for panics AFTER the install: a panic that beats its binary's
# first knob read (libtest runs tests in parallel) is still the default hook's,
# in a section that nonetheless reads as hooked. Neither check sees it (#757).
#
# IGNORED is a number — never `any` — and is the EXACT `N ignored` libtest
# must report, summed across the run (#876). Without it, `#[ignore]` on every
# test but one per binary still printed ✅: the survivors cleared MIN_PASSED,
# each announced its `[E2E]` line and reached the panic hook, while the rest
# stopped running unseen. ⚠️ Exact, not a cap (#882): under `≤`, deleting one
# inner fixture left room for one real test to gain an `#[ignore]` with the sum
# unchanged. Measured, per profile:
#   * 0 almost everywhere: no suite these profiles select has an `#[ignore]`.
#   * 1 for `pg-lib`: core's unit-test binary holds one `#[ignore]`d test
#     (`interpreter_deps`, which runs the real otool/ldd).
#   * 0 for `microvm` and `mail-live` too, by construction: under `--ignored`
#     libtest runs ONLY the ignored tests and counts the rest as `filtered out`
#     — which is why FILTERED_OUT exists.
#   * 13 for `worker-report`: its suites' `#[ignore = "inner fixture: …"]`
#     tests, which fail or panic on purpose and are run by their parent test in
#     a re-exec'd child. Adding or deleting an inner fixture there means
#     changing this count in the same commit.
#
# FILTERED_OUT is a number — never `any` — and is the EXACT `N filtered out`
# libtest must report, summed across the run (#880). It is IGNORED's mirror
# image on the two `--ignored` profiles: there, a test that LOSES its
# `#[ignore]` is filtered out, never runs under the demanded knobs, and every
# floor is still met by the tests that kept theirs. ⚠️ Exact, not a cap: under
# `≤`, deleting one deliberate plain test would leave room for one lost
# `#[ignore]` to pass unseen. The same count fails the verdict (after the run)
# when an operator name filter narrows the selection, since every test it drops
# is counted as filtered out. Measured with libtest, per profile:
#   * 0 everywhere a profile selects whole `--test` or `--lib` binaries with
#     no filter.
#   * 0 for `mail-live`: its one test is `#[ignore]`d. A plain test added to
#     `mail_live_shape_e2e.rs` means raising this in the same commit.
#   * 4 for `microvm`: the pure plan tests in its suites that are deliberately
#     NOT `#[ignore]`d, because a plain `cargo test` runs them —
#     `browser_driver_firecracker_e2e` 1, `web_research_firecracker_broker_e2e`
#     2, `web_research_search_broker_e2e` 1 (measured on the DGX, 2026-10-20).
#     Adding, deleting or `#[ignore]`ing such a test means changing this in the
#     same commit. A fail-fast red run reports fewer (its later binaries never
#     ran), so read the first ❌, not this one.
#
# `pg-lib` (#926) demands core's Postgres-backed UNIT tests. The notebook loop
# and the sift loop are tested inside the crate (`the_notebook_loop`,
# `the_sift_loop`: they need crate-private types), so no `--test` profile can
# select them, and in a plain sweep they skip-as-pass like any PG suite. It is
# the whole `--lib` binary, not a name filter: a filter's FILTERED_OUT would be
# a census of every other unit test. Its own profile rather than more of `pg`,
# so `pg` stays the quick one. Measured on the Mac, 2026-12-09, four runs:
# 2855 passed, 4 `[E2E]` lines, 0 `[SKIP]`, no torn or mid-line marker.
# The floors stay 1 though two tests announce each tier: a loop that loses its
# `#[tokio::test]` is dead code (clippy refuses it), and one that gains an
# `#[ignore]` moves IGNORED.
#
# `worker-report` (#748) demands the suites that prove a dying worker's last
# words reach a failing test. Only the sandbox knob: one suite needs a sandbox,
# the rest are hermetic, and none needs Postgres or a guard backend — so unlike
# `guard-tier` it runs on both hosts.
#
# `mail-live` (#763) demands the live localmail shape gate — the one test that
# checks our reading of localmail's wire shapes against the real service. It needs
# KASTELLAN_MAIL_ENDPOINT + KASTELLAN_MAIL_TOKEN exported, which this script does
# NOT set: run it through `scripts/mail/live-shape-gate.sh`, which reads them
# from the daemon's config and then runs this profile. `--ignored` for the same
# reason as `microvm`: the test is `#[ignore]`d so a plain sweep never talks to
# the live service, and without the flag the profile would select nothing.
#
# `launchd` (#872) demands the real-launchctl smoke suites, #870's regression
# tests among them. Darwin-only: `launchd_agents_smoke` is a whole-file
# `#![cfg(target_os = "macos")]`. MAX_SKIP 0: every probe these suites compile
# on macOS goes through `skip_if_no_supervisor`, which panics rather than skips
# under the knob — so a `[SKIP]` here is a later bypass of the helper. Both
# suites share one tier; the per-binary `[panic-hook]` check is what proves
# each of them ran. ⚠️ Needs a GUI login session — from a bare
# SSH session the knob fails it, which is the point.
#
# `container` (#722) demands the macOS Apple-`container` micro-VM suites — the
# tier of #684, a 69-day-stale image behind eight green e2es. Darwin-only, for
# the reason `microvm` is Linux-only. It shares the `micro-VM` knob and tier:
# the two backends never compile on the same host, so one knob cannot turn an
# honest skip on one into a failure on the other. Each `[E2E]` line names the
# image and its build date — the fact #684 hid (for `alpine:3.20`, which this
# repo does not build, the line says no freshness rule applies). MAX_SKIP 0:
# the suites' one precondition, `skip_if_no_container`, panics rather than
# skips under the knob.
# `@CONTAINER_SUITES` is resolved by grep, like `@FIRECRACKER_SUITES`.
# `macos_container_smoke` (#875) is `kastellan-sandbox`'s own containment suite,
# routed through the same shared preflight; named, because the grep reads
# `core/tests` only.
#
# `egress` (issue 1124, item 3) demands the suites that prove a worker's
# traffic leaves through the egress proxy and nowhere else: the proxy alone
# (`egress_proxy_e2e`), the force-routed worker and sidecar pair
# (`egress_force_routing_e2e`), the two web workers against declared local
# endpoints, direct and force-routed (`web_fetch_e2e`, `web_research_e2e`), and
# the email worker through an intercepting sidecar (`email_mitm_e2e`). No
# profile selected any of them before, so each could skip and report green.
# Issue 718 added two whose `[SKIP]`s were written by hand until then: a
# long-lived net worker force-routed through a transparent tunnel, with a
# sidecar and worker respawn (`net_demo_egress_e2e`), and the search worker
# refusing an endpoint off its allowlist (`web_search_e2e`).
# Not `--ignored`: their `#[ignore]`d tests dial the public internet, and a
# gate that needed them would be red on a host that is merely offline.
# MAX_SKIP 0: every precondition these suites ask answers to the PG or the
# sandbox knob (a missing worker or proxy binary too, through
# `built_binary_or_skip`), and `gate_script_tests::egress` reads their sources
# to keep it so. IGNORED 7 is the real-network tests: `web_fetch_e2e` 2,
# `web_research_e2e` 2, `egress_force_routing_e2e` 1, `egress_proxy_e2e` 1,
# `web_search_e2e` 1 (a live SearxNG).
# ⚠️ Two suites of the same family are NOT selected, on purpose:
# `search_broker_egress_e2e` and `embed_broker_egress_e2e`. Every test in them
# that asks a precondition is `#[ignore]`d (a live SearxNG, an embedding
# backend), so without `--ignored` each runs one pure policy test: no knob is
# read, no panic hook is installed, and the per-binary check below refuses
# exactly that. `gate_script_tests::egress` still reads their sources (no
# `[SKIP]` by hand), and says when one of them gains a test this profile
# could demand.
# Measured on the DGX, 2026-12-28, twice: 18 passed in 7 binaries, 7 ignored,
# 0 filtered out, 41 `[E2E]` lines, 0 `[SKIP]`, 0 `[panic]`. With the proxy
# binary moved away, the run of the first five suites failed 12 tests, each
# naming the sandbox knob and the command that builds the proxy; with the
# net-demo and web-search binaries moved away, `net_demo_egress_e2e` and both
# tests of `web_search_e2e` fail the same way.
# ⚠️ **Not yet run on macOS**, where `web_fetch_e2e` has never run at all.
# `any`, because every one of these suites compiles there: IGNORED and
# FILTERED_OUT hold on both hosts by the sources (no `#[ignore]` sits under a
# `cfg`; one test that is not ignored is Linux-only, so the Mac passes 17),
# and MAX_SKIP by the rule above. MAX_PANIC 0 is the DGX's measurement only.
# A red first run on the Mac is a finding about these suites there, not a
# reason to loosen the row: read it, then write the Mac's numbers here.
#
# `browser` (issue 718) demands `browser_driver_e2e`: a page rendered in a real
# Chromium under the platform sandbox, an off-allowlist navigation refused, and
# both again force-routed through an egress-proxy sidecar. No profile selected
# it, and its preconditions could not fail: a missing venv shim was a `[SKIP]`
# written by hand, a missing proxy binary a `return` that printed nothing.
# `--ignored`, for the reason `microvm` and `mail-live` pass it: all four tests
# are `#[ignore]`d (they need the Chromium that
# `scripts/workers/browser-driver/install.sh` stages), so a plain sweep never
# runs them and without the flag the profile would select nothing. Unlike the
# `#[ignore]`d tests `egress` leaves out, these need nothing off the host: the
# page is served on loopback. ⚠️ So this profile needs the installed
# browser-driver venv; without it every test fails, naming the sandbox knob
# and the install script (the venv shim is the program the sandbox runs, so it
# answers to that knob like a worker binary that was not built).
# FILTERED_OUT 0: the suite holds no test without `#[ignore]`
# (`gate_script_tests::browser` recounts it from the source).
# Measured on the DGX, 2026-12-28, twice: 4 passed in 1 binary, 0 ignored,
# 0 filtered out, 12 `[E2E]` lines, 0 `[SKIP]`, 0 `[panic]`. With
# `KASTELLAN_BROWSER_DRIVER_VENV_DIR` pointed at an empty place all four
# fail by name; with the proxy binary moved away the two forced ones do.
# ⚠️ **Not yet run on macOS.** `any`, because the suite compiles there and
# Seatbelt is its backend; the numbers above are the DGX's. As for `egress`, a
# red first run on the Mac is a finding to read, not a row to loosen.
# ---------------------------------------------------------------------------
PROFILES=(
  "guard-tier|KASTELLAN_PG_REQUIRE_E2E=1 KASTELLAN_SANDBOX_REQUIRE_E2E=1 KASTELLAN_GUARD_REQUIRE_E2E=1|supervisor-backed=1,sandboxed=1,Postgres-backed=1,guard-tier=1|1|0|-p kastellan-core --test guard_tier_e2e|--nocapture|any|0|0|0"
  "pg|KASTELLAN_PG_REQUIRE_E2E=1|supervisor-backed=1,Postgres-backed=1|1|any|-p kastellan-core -p kastellan-db --test postgres_e2e --test injection_guard_e2e --test secret_vault_e2e --test conversation_continuity_e2e --test memory_recall_layer_gate_e2e --test audit_nul_e2e --test nul_non_audit_e2e --test reply_claim_e2e --test reply_catch_up_pg_e2e --test audit_exists_within_e2e --test guard_boot_refusal_e2e --test boot_waits_for_postgres_e2e --test notebook_e2e --test cli_inbox_e2e --test cli_session_e2e --test cli_ask_follow_e2e --test cli_submit_audit_e2e --test cli_cancel_audit_e2e --test audit_mirror_pg_e2e|--nocapture|any|0|0|0"
  "pg-lib|KASTELLAN_PG_REQUIRE_E2E=1|supervisor-backed=1,Postgres-backed=1|1|0|-p kastellan-core --lib|--nocapture|any|0|1|0"
  "gliner|KASTELLAN_GLINER_RELEX_REQUIRE_E2E=1 KASTELLAN_PG_REQUIRE_E2E=1|gliner-relex=1,gliner-installed-venv=1|1|any|-p kastellan-core --test gliner_relex_e2e|--nocapture|any|0|0|0"
  "microvm|KASTELLAN_MICROVM_REQUIRE_E2E=1 KASTELLAN_PG_REQUIRE_E2E=1 KASTELLAN_SANDBOX_REQUIRE_E2E=1|micro-VM=1|1|any|-p kastellan-core @FIRECRACKER_SUITES|--nocapture --ignored|Linux|0|0|4"
  "worker-report|KASTELLAN_SANDBOX_REQUIRE_E2E=1|sandboxed=1|1|0|-p kastellan-core -p kastellan-tests-common --test worker_early_exit_stderr_fallback_e2e --test persistent_worker_death_stderr_fallback_e2e --test panic_hook_gate_safety_e2e --test worker_report_broken_stderr_e2e --test panic_hook_broken_stderr_e2e|--nocapture|any|0|13|0"
  "mail-live|KASTELLAN_MAIL_LIVE_REQUIRE_E2E=1|live-localmail=1|1|0|-p kastellan-core --test mail_live_shape_e2e|--nocapture --ignored|any|0|0|0"
  "launchd|KASTELLAN_PG_REQUIRE_E2E=1|supervisor-backed=1|1|0|-p kastellan-supervisor --test launchd_agents_smoke --test target_smoke|--nocapture|Darwin|0|0|0"
  "container|KASTELLAN_MICROVM_REQUIRE_E2E=1|micro-VM=1|1|0|-p kastellan-core -p kastellan-sandbox @CONTAINER_SUITES --test macos_container_smoke|--nocapture|Darwin|0|0|0"
  "egress|KASTELLAN_PG_REQUIRE_E2E=1 KASTELLAN_SANDBOX_REQUIRE_E2E=1|supervisor-backed=1,Postgres-backed=1,sandboxed=1|1|0|-p kastellan-core --test web_fetch_e2e --test web_research_e2e --test egress_force_routing_e2e --test egress_proxy_e2e --test email_mitm_e2e --test net_demo_egress_e2e --test web_search_e2e|--nocapture|any|0|7|0"
  "browser|KASTELLAN_PG_REQUIRE_E2E=1 KASTELLAN_SANDBOX_REQUIRE_E2E=1|supervisor-backed=1,Postgres-backed=1,sandboxed=1|1|0|-p kastellan-core --test browser_driver_e2e|--nocapture --ignored|any|0|0|0"
)

# ⚠️ There is deliberately NO `sandbox` profile yet, and the reason is a
# measurement rather than an oversight. Running one against
# `-p kastellan-sandbox --all-targets` gives:
#
#     [E2E]  lines : 0   (floor 1)
#     tests passed : 147
#     [SKIP] lines : 10
#
# `kastellan-sandbox`'s own bwrap/Seatbelt tests do not go through
# `kastellan-tests-common` (only `macos_container_smoke` does, macOS-only,
# since #875), so they cannot see `skip_if_sandbox_unavailable` and their
# `[SKIP]`s are hand-written — bypassing `skip_line` AND every
# knob. That is issue #718 (every such site is counted, file by file, in
# `tests-common/src/skip_census.rs`), and it means the
# sandbox tier genuinely CANNOT be gated yet. Shipping a profile that is red on
# every host would train everyone to ignore a red gate, which is the failure
# #682's design notes name outright. Add the profile in the PR that gives
# `kastellan-sandbox` a knob vocabulary.
#
# `KASTELLAN_SANDBOX_REQUIRE_E2E` itself IS live — the `guard-tier` profile
# sets it, and `skip_if_sandbox_unavailable` in `tests-common` honours it for
# every suite that goes through that helper.

# Every LINUX integration suite that gates on the shared micro-VM preflight, by
# reading the sources rather than by remembering them.
#
# ⚠️ The cfg filter is not cosmetic. Three suites that use this module —
# `python_exec_container_e2e`, `lifecycle_container_routing_e2e`,
# `python_exec_warm_idle_e2e` — are `#![cfg(target_os = "macos")]`, so on the
# Linux host this profile demands they compile to EMPTY test binaries: 0 passed,
# exit 0. That is the very shape the `os` field above exists to refuse, and
# selecting them here would have smuggled it back in through the discovery.
firecracker_suites() {
  local f names=""
  for f in core/tests/*.rs; do
    grep -q 'kastellan_tests_common::microvm' "$f" || continue
    grep -q '^#!\[cfg(target_os = "macos")\]' "$f" && continue
    names+="--test $(basename "$f" .rs) "
  done
  printf '%s' "$names"
}

# Every macOS integration suite that gates on the Apple-`container` preflight
# (#722): the exact complement of `firecracker_suites` — the same module, the
# other whole-file cfg.
#
# ⚠️ Not a grep for `skip_if_no_container`: `gliner_relex_e2e` defines a
# FILE-LOCAL helper of that name (a hand-written `[SKIP]`, #718) that answers
# to no knob, and the first version of this rule selected it.
#
# ⚠️ Both discoveries key on the flat-path `kastellan_tests_common::microvm`,
# which a brace-grouped import does not contain. `gate_script_tests` checks
# them against the import-parsing census (`microvm_suites`), so such a suite
# fails CI rather than dropping out of both profiles.
container_suites() {
  local f names=""
  for f in core/tests/*.rs; do
    grep -q 'kastellan_tests_common::microvm' "$f" || continue
    grep -q '^#!\[cfg(target_os = "macos")\]' "$f" || continue
    names+="--test $(basename "$f" .rs) "
  done
  printf '%s' "$names"
}

# How many `--test <name>` targets a cargo argument string names.
#
# ⚠️ Counts TOKENS, not lines. It was `grep -c -- '--test'`, which counts LINES,
# and `firecracker_suites` emits every target on ONE line — so it read 1 on
# every host, under the floor of 12, and the `microvm` profile refused every run
# from #720 until #748 found it. Never reached on the Mac (the `os` check
# refuses first). `gate_script_tests` now runs this against the real discovery.
count_test_targets() {
  local n=0 tok
  # Unquoted on purpose: word-splitting IS the tokeniser. Target names are
  # file stems, so they contain no whitespace or glob characters.
  for tok in $1; do
    [ "$tok" = "--test" ] && n=$((n + 1))
  done
  printf '%s' "$n"
}

# The floor below which a shrinking discovery is a bug rather than a deletion.
#
# `firecracker_suites` refusing ZERO is not enough: a grep rule that matched 1
# of 15 would select one suite, clear MIN_PASSED=1, and report ✅ over a tier it
# 93% did not run — a guard sharing its census's blind spot, one step milder.
# Raise this deliberately when suites are added; a drop means the rule broke.
MIN_FIRECRACKER_SUITES=12
# The same floor for `container_suites` (3 suites when #722 added it).
MIN_CONTAINER_SUITES=3

# ---------------------------------------------------------------------------
# Profile hygiene, enforced rather than asserted in a comment.
#
# `IFS='|' read -r a b c <<<"x|y"` succeeds with c EMPTY, and `set -u` does not
# help because the variable IS set. So a profile line that loses a field to a
# stray `|` silently removes a floor — and an empty operand in `[ "$x" -lt N ]`
# is a test that ERRORS (status 2) and is therefore read as "floor met".
# A malformed profile must be a usage error, not a quiet ✅.
# ---------------------------------------------------------------------------
validate_profiles() {
  local spec name knobs e2e_floors min_passed max_skip cargo_args harness_args os max_panic ignored filtered_out extra
  local bad=0 pair tier floor
  for spec in "${PROFILES[@]}"; do
    IFS='|' read -r name knobs e2e_floors min_passed max_skip cargo_args harness_args os max_panic ignored \
      filtered_out extra \
      <<<"$spec"
    if [ -z "$name" ] || [ -n "$extra" ]; then
      echo "run-e2e-gate.sh: profile '${name:-<unnamed>}' does not have exactly 11 fields" >&2
      bad=1
      continue
    fi
    for field in knobs e2e_floors min_passed max_skip cargo_args harness_args os max_panic ignored filtered_out; do
      if [ -z "${!field}" ]; then
        echo "run-e2e-gate.sh: profile '$name' has an empty '$field' field" >&2
        bad=1
      fi
    done
    case "$min_passed" in
      ''|*[!0-9]*) echo "run-e2e-gate.sh: profile '$name' MIN_PASSED is not a number" >&2; bad=1 ;;
      *) [ "$min_passed" -ge 1 ] || {
           echo "run-e2e-gate.sh: profile '$name' MIN_PASSED must be >= 1 (a floor of 0 is not a gate)" >&2
           bad=1
         } ;;
    esac
    case "$max_skip" in
      any) ;;
      '') echo "run-e2e-gate.sh: profile '$name' MAX_SKIP is empty (write 'any' for no cap)" >&2; bad=1 ;;
      *[!0-9]*) echo "run-e2e-gate.sh: profile '$name' MAX_SKIP must be a number or 'any'" >&2; bad=1 ;;
    esac
    case "$max_panic" in
      any) ;;
      '') ;;  # already reported as an empty field above
      *[!0-9]*) echo "run-e2e-gate.sh: profile '$name' MAX_PANIC must be a number or 'any'" >&2; bad=1 ;;
    esac
    case "$ignored" in
      '') ;;  # already reported as an empty field above
      *[!0-9]*) echo "run-e2e-gate.sh: profile '$name' IGNORED must be a number (never 'any')" >&2; bad=1 ;;
    esac
    case "$filtered_out" in
      '') ;;  # already reported as an empty field above
      *[!0-9]*) echo "run-e2e-gate.sh: profile '$name' FILTERED_OUT must be a number (never 'any')" >&2; bad=1 ;;
    esac
    [ -n "$e2e_floors" ] || { echo "run-e2e-gate.sh: profile '$name' names no E2E floor" >&2; bad=1; }
    for pair in ${e2e_floors//,/ }; do
      tier="${pair%%=*}"
      floor="${pair#*=}"
      if [ -z "$tier" ] || [ "$tier" = "$pair" ]; then
        echo "run-e2e-gate.sh: profile '$name' E2E floor '$pair' is not tier=N" >&2
        bad=1
        continue
      fi
      case "$floor" in
        ''|*[!0-9]*) echo "run-e2e-gate.sh: profile '$name' floor for '$tier' is not a number" >&2; bad=1 ;;
        *) [ "$floor" -ge 1 ] || {
             echo "run-e2e-gate.sh: profile '$name' floor for '$tier' must be >= 1" >&2
             bad=1
           } ;;
      esac
    done
    case "$os" in
      any|Linux|Darwin) ;;
      *) echo "run-e2e-gate.sh: profile '$name' has an unknown os '$os'" >&2; bad=1 ;;
    esac
  done
  [ "$bad" -eq 0 ] || { echo "run-e2e-gate.sh: refusing to run with a malformed profile table." >&2; exit 2; }
}
validate_profiles

list_profiles() {
  echo "profiles:"
  local spec name knobs os
  for spec in "${PROFILES[@]}"; do
    # The trailing `_`s (one per field after `os`) are load-bearing: `read` puts
    # the REST of the line in its last variable, so `os` would swallow them.
    IFS='|' read -r name knobs _ _ _ _ _ os _ _ _ <<<"$spec"
    printf '  %-14s [%-6s] %s\n' "$name" "$os" "$knobs"
  done
}

[ $# -ge 1 ] || { echo "usage: $0 <profile> [extra cargo args...]" >&2; list_profiles >&2; exit 2; }
[ "$1" = "--list" ] && { list_profiles; exit 0; }

WANT="$1"; shift

FOUND=""
for spec in "${PROFILES[@]}"; do
  IFS='|' read -r name knobs e2e_floors min_passed max_skip cargo_args harness_args os max_panic ignored \
    filtered_out <<<"$spec"
  if [ "$name" = "$WANT" ]; then FOUND=1; break; fi
done
[ -n "$FOUND" ] || { echo "run-e2e-gate.sh: unknown profile: $WANT" >&2; list_profiles >&2; exit 2; }

# Refuse a wrong-host run OUTRIGHT rather than let it fail a floor. Exit 2
# (usage), never 1 (gate failed): the difference is what stops somebody reading
# "0 tests passed" on a Mac as a broken gate and switching it off.
HOST_OS="$(uname -s)"
if [ "$os" != "any" ] && [ "$os" != "$HOST_OS" ]; then
  # Mapped, not lowercased: `Darwin` lowercases to `darwin`, which is not a
  # `target_os` value, so the hint would name a cfg that can never match.
  case "$os" in
    Linux) target_os="linux" ;;
    Darwin) target_os="macos" ;;
    *) target_os="$os" ;;
  esac
  echo "run-e2e-gate.sh: profile '$WANT' requires $os, this host is $HOST_OS." >&2
  echo "  Its suites are #![cfg(target_os = \"$target_os\")], so here they would" >&2
  echo "  compile to empty test binaries and report 0 passed at exit 0 — which is the" >&2
  echo "  false green this script exists to refuse. Run it on a $os host." >&2
  exit 2
fi

# Replace a `@<NAME>_SUITES` token in cargo_args with what its discovery
# function finds, refusing a discovery below its floor.
expand_suites() {
  local token="$1" discover="$2" floor="$3" resolved discovered
  [[ "$cargo_args" == *"$token"* ]] || return 0
  resolved="$("$discover")"
  discovered="$(count_test_targets "$resolved")"
  if [ "$discovered" -lt "$floor" ]; then
    echo "run-e2e-gate.sh: $discover discovered $discovered suites, floor is $floor." >&2
    echo "  Either the grep rule is stale, this is not the workspace root, or suites" >&2
    echo "  were deleted. Refusing to report a gate over a tier it mostly did not select." >&2
    exit 2
  fi
  cargo_args="${cargo_args/$token/$resolved}"
}
expand_suites @FIRECRACKER_SUITES firecracker_suites "$MIN_FIRECRACKER_SUITES"
expand_suites @CONTAINER_SUITES container_suites "$MIN_CONTAINER_SUITES"

# ---------------------------------------------------------------------------
# The log lives under $HOME, WHOLE.
#
# Not /tmp: it is scrubbed mid-run on both the DGX and the Mac, and a gate
# whose log vanished is a gate nobody can audit. Not piped through `tail`
# either — `cargo test --workspace | tail -400` once hid the failing suite AND
# made a ~3800-test run report "230 passed" at exit 101.
#
# ⚠️ Both steps are CHECKED, and that is not defensive habit. Every verdict
# below is an arithmetic `[ "$x" -lt N ]`; when the log cannot be read, the
# counts come back as the EMPTY STRING (grep exits 2 printing nothing, and the
# `|| true` that correctly preserves the zero-match case preserves this too),
# and `[ "" -lt 4 ]` exits 2 — which an `if` reads as FALSE. Every assertion
# then vanishes and the script prints ✅ at exit 0, having measured nothing.
# `tee` does not fail the pipeline either: it reports its own error, still
# relays stdout, and cargo exits 0 — so nothing downstream would notice.
# ---------------------------------------------------------------------------
LOG_DIR="$HOME/.local/state/kastellan/gate-logs"
mkdir -p "$LOG_DIR" || { echo "run-e2e-gate.sh: cannot create $LOG_DIR" >&2; exit 2; }
# The name ends in this shell's process id (`$$`). The stamp alone has a
# resolution of one second, and the `: >` below EMPTIES a file that is already
# there, so two runs of one profile started in the same second used to share
# one log: the second emptied the first's and both then wrote into it. Seen
# for real with two `browser` runs started together (issue 718). Two runs
# alive at the same moment cannot share a process id.
LOG="$LOG_DIR/e2e-gate-${WANT}-$(date +%Y%m%d-%H%M%S)-$$.log"
: > "$LOG" || { echo "run-e2e-gate.sh: cannot write $LOG" >&2; exit 2; }

echo "==> profile : $WANT"
echo "==> knobs   : $knobs"
echo "==> cargo   : cargo test $cargo_args $* -- $harness_args"
echo "==> log     : $LOG"
echo ""

# `env` rather than `export`, so the knobs apply to this run and nothing else —
# a knob left exported into a later plain `cargo test` would turn every honest
# skip on the host into a failure and look like a regression.
# shellcheck disable=SC2086
env $knobs cargo test $cargo_args "$@" -- $harness_args 2>&1 | tee "$LOG"
# ⚠️ Copy the WHOLE array in one command, on the line straight after the
# pipeline. An assignment is itself a command, so `TEST_EXIT="${PIPESTATUS[0]}"`
# resets PIPESTATUS to that assignment's own single status, and a following
# `${PIPESTATUS[1]}` is then unset. Under `set -u` that killed the script with
# "unbound variable" after every run: exit 1 on every profile, whatever the tests
# did (#719). `tests-common/src/gate_script_tests/run.rs` runs this script and
# fails if it happens again.
PIPE_EXITS=("${PIPESTATUS[@]}")
TEST_EXIT="${PIPE_EXITS[0]:-}"
TEE_EXIT="${PIPE_EXITS[1]:-}"

if [ "${TEE_EXIT:-1}" -ne 0 ]; then
  echo "run-e2e-gate.sh: tee failed writing $LOG — the run happened but was not recorded," >&2
  echo "  so there is nothing to assert over. Refusing to report a verdict." >&2
  exit 2
fi

# ---------------------------------------------------------------------------
# The assertions.
#
# ⚠️ Every tool below reads the log in the C locale: as BYTES, not characters.
# The log is whatever the tests wrote, and one byte that is not valid UTF-8
# (#755, measured) makes macOS awk die ("towc: multibyte conversion failure"),
# so every gate run refuses; and makes GNU grep's `[^[]*` fail to match, so the
# mid-line scan passes the line the byte sits on. Set only here, after the run,
# so the tests themselves still get the operator's locale.
export LC_ALL=C
#
# `grep -c` exits 1 on zero matches while printing `0`, so every count is
# `|| true`-guarded: the zero case is precisely the one this script exists to
# REPORT, not to abort on. `${x:-0}` then covers grep's OTHER non-zero exit —
# an unreadable file, which prints nothing at all.
#
# ⚠️ That default makes an unreadable log read as zero `[SKIP]`/`[WARN]`/
# `[panic]` lines, which every CAP accepts; it is the floors that go red on it
# (0 passed). And before any verdict, the UNHOOKED awk below reads the same
# file with its exit status CHECKED, so an unreadable log is refused outright
# rather than judged — which is also why the not-a-count loop further down can
# never see an empty count.
# ---------------------------------------------------------------------------
count_e2e_for_tier() {
  local tier="$1" n
  n="$(grep -c "^\[E2E\] ${tier}: " "$LOG" || true)"
  printf '%s' "${n:-0}"
}

E2E_TOTAL="$(grep -c '^\[E2E\]' "$LOG" || true)"; E2E_TOTAL="${E2E_TOTAL:-0}"
SKIP_COUNT="$(grep -c '^\[SKIP\]' "$LOG" || true)"; SKIP_COUNT="${SKIP_COUNT:-0}"
WARN_COUNT="$(grep -c '^\[WARN\]' "$LOG" || true)"; WARN_COUNT="${WARN_COUNT:-0}"
PASSED_COUNT="$(awk '/^test result:/ { for (i = 1; i <= NF; i++) if ($i == "passed;") s += $(i-1) } END { print s + 0 }' "$LOG" || true)"
PASSED_COUNT="${PASSED_COUNT:-0}"
IGNORED_COUNT="$(awk '/^test result:/ { for (i = 1; i <= NF; i++) if ($i == "ignored;") s += $(i-1) } END { print s + 0 }' "$LOG" || true)"
IGNORED_COUNT="${IGNORED_COUNT:-0}"
# `filtered` is followed by `out;`, so the count is two fields before `out;`.
FILTERED_COUNT="$(awk '/^test result:/ { for (i = 3; i <= NF; i++) if ($i == "out;" && $(i-1) == "filtered") s += $(i-2) } END { print s + 0 }' "$LOG" || true)"
FILTERED_COUNT="${FILTERED_COUNT:-0}"
PANIC_COUNT="$(grep -c '^\[panic\]' "$LOG" || true)"; PANIC_COUNT="${PANIC_COUNT:-0}"
BINARY_COUNT="$(grep -cE '^[[:space:]]+Running ' "$LOG" || true)"; BINARY_COUNT="${BINARY_COUNT:-0}"

# Every test binary must have reached the neutralising panic hook (#748).
#
# Cargo prints `     Running tests/<suite>.rs (…)` before it starts each test
# binary, and the binary's own output follows on the same stream, so the log
# splits cleanly into one section per binary. A binary that read a REQUIRE knob
# (or called `panic_hook::install_once` itself) prints exactly one
# `[panic-hook]` line in its section. A section without one is a binary that
# got neither the REQUIRE semantics nor the hook — its panics went through the
# DEFAULT hook, unneutralised and invisible to the `[panic]` cap.
#
# Measured at run time rather than read off the source, because suites reach
# the knob through a dozen indirect helpers and a list of their names would be
# a census that rots.
#
# ⚠️ The awk exit is CHECKED: a failed awk prints nothing, which reads as "every
# binary was hooked" — the empty-operand false green in another costume.
UNHOOKED="$(awk '
  /^[[:space:]]+Running / { if (cur != "" && !hooked) print cur; cur = $0; hooked = 0; next }
  /^\[panic-hook\]/ { hooked = 1 }
  END { if (cur != "" && !hooked) print cur }
' "$LOG")"
AWK_EXIT=$?
if [ "$AWK_EXIT" -ne 0 ]; then
  echo "run-e2e-gate.sh: awk failed ($AWK_EXIT) splitting $LOG by binary — refusing a verdict." >&2
  exit 3
fi

# No counted marker may have landed MID-LINE (#755).
#
# Under `--nocapture` libtest writes `test <name> ... ` to stdout with no
# newline yet, and this script merges stdout and stderr into one pipe. A marker
# printed to stderr at that moment lands on the same line, after the prefix,
# and every count above — anchored at column 0 — misses it. For `[WARN]` (max 0)
# and a capped `[SKIP]` that is a false GREEN.
#
# The counts stay anchored on purpose: a neutralised hostile payload carries
# `[WARN]` mid-line legitimately. So this refuses only libtest's shape — a
# counted marker as the FIRST `[` after `test <name> ... `. That covers both
# gaps libtest leaves open: before the result word, and between the result word
# (`ok`, `FAILED`, `ignored, <msg>`) and its `\n`, which are separate flushed
# writes. Every emitter in the suites the profiles select puts the leading `\n`
# and its marker in the same write, so this should never fire; it is here for
# the emitter that does not — the tree still has unframed hand-written `[SKIP]`s
# outside every profile (#718). It catches one stranded behind libtest's own
# prefix without anybody listing the emitters; a marker stranded behind a
# test's own unterminated `print!`, or behind a non-pretty `--format`, is NOT
# this shape and is not caught.
#
# The verdict is grep's EXIT STATUS, never its output. Measured on GNU grep
# 3.11: a single NUL anywhere makes the log "binary", and grep then prints
# nothing and exits 0 — matched, yet empty. `-a` reads it as text anyway (and
# the C locale above lets `[^[]*` match a byte that is not a character).
# grep exits 0 on a match, 1 on none (the healthy case) and 2 on error.
MID_LINE="$(grep -aE '^test [^[]+ \.\.\. [^[]*\[(SKIP|WARN|E2E|panic|panic-hook)\]' "$LOG")"
MID_LINE_EXIT=$?
case "$MID_LINE_EXIT" in
  0) MID_LINE_FOUND=1 ;;
  1) MID_LINE_FOUND=0 ;;
  *)
    echo "run-e2e-gate.sh: grep failed ($MID_LINE_EXIT) scanning $LOG for mid-line markers — refusing a verdict." >&2
    exit 3
    ;;
esac

# Every `test result:` line must be WHOLE. libtest writes it as four flushed
# pieces (`\ntest result: `, `ok`/`FAILED`, `. N passed; … N filtered out`,
# `; finished in …`), so stderr landing between them moves that binary's counts
# onto a line the sums above never read — for IGNORED and FILTERED_OUT, a
# false GREEN. The mid-line scan above anchors on per-test lines and cannot see
# it. Refuse the shape rather than guess at the counts.
WHOLE_RESULT='^test result: (ok|FAILED)\. [0-9]+ passed; [0-9]+ failed; [0-9]+ ignored; [0-9]+ measured; [0-9]+ filtered out; '
TORN_COUNT="$(grep -a '^test result: ' "$LOG" | grep -acvE "$WHOLE_RESULT" || true)"
TORN_COUNT="${TORN_COUNT:-0}"
# ...and there must be one whole line per `Running` binary. The torn check only
# sees lines that START with `test result: `: a binary that printed no summary
# (crashed, `process::exit` inside a test, `harness = false`) or one whose
# summary has stderr in FRONT of it (the `\n` and `test result: ` are separate
# writes) is invisible to it and to every sum. Every profile selects `--test`
# or `--lib` targets only, so no `Doc-tests` section adds an unheaded summary.
WHOLE_COUNT="$(grep -acE "$WHOLE_RESULT" "$LOG" || true)"
WHOLE_COUNT="${WHOLE_COUNT:-0}"
# Counted PER SECTION, not as a total against BINARY_COUNT (#885): one binary
# with no summary and another with two (a re-exec'd child libtest's stdout in
# the log) balance the totals. A summary before the first `Running` line has no
# binary to belong to, so that preamble must hold none. Exit checked, as above.
MISSUMMARISED="$(WHOLE_RESULT="$WHOLE_RESULT" awk '
  function report() {
    if (cur == "" && n > 0) print "     (before any `Running` line): " n " whole summaries"
    if (cur != "" && n != 1) print "     " cur ": " n " whole summaries"
  }
  /^[[:space:]]+Running / { report(); cur = $2; n = 0 }
  $0 ~ ENVIRON["WHOLE_RESULT"] { n++ }
  END { report() }
' "$LOG")"
AWK_EXIT=$?
if [ "$AWK_EXIT" -ne 0 ]; then
  echo "run-e2e-gate.sh: awk failed ($AWK_EXIT) counting whole summaries per binary — refusing a verdict." >&2
  exit 3
fi
MISSUMMARISED_COUNT="$(printf '%s' "$MISSUMMARISED" | grep -c . || true)"
MISSUMMARISED_COUNT="${MISSUMMARISED_COUNT:-0}"
# ...and every binary must have RUN at least one test (#823). The floors above
# are run-wide, so a suite that ran nothing (a whole-file `cfg`, every test
# `#[ignore]`d or renamed away) hid behind the others. `passed + failed == 0`,
# not `passed == 0`: a binary whose tests all failed ran them, and the red exit
# already says so. Read from whole summaries only; a missing one is the check
# above's. The awk exit is checked for the reason UNHOOKED's is.
EMPTY_BINARIES="$(WHOLE_RESULT="$WHOLE_RESULT" awk '
  /^[[:space:]]+Running / { cur = $2 }
  $0 ~ ENVIRON["WHOLE_RESULT"] && $4 + $6 == 0 { print "     " cur }
' "$LOG")"
AWK_EXIT=$?
if [ "$AWK_EXIT" -ne 0 ]; then
  echo "run-e2e-gate.sh: awk failed ($AWK_EXIT) reading per-binary test counts — refusing a verdict." >&2
  exit 3
fi
EMPTY_COUNT="$(printf '%s' "$EMPTY_BINARIES" | grep -c . || true)"
EMPTY_COUNT="${EMPTY_COUNT:-0}"

# Belt and braces: an operand that is somehow still not a number must refuse a
# verdict rather than silently satisfy every floor.
for var in TEST_EXIT E2E_TOTAL SKIP_COUNT WARN_COUNT PASSED_COUNT IGNORED_COUNT FILTERED_COUNT PANIC_COUNT BINARY_COUNT MID_LINE_FOUND TORN_COUNT WHOLE_COUNT MISSUMMARISED_COUNT EMPTY_COUNT; do
  case "${!var}" in
    ''|*[!0-9]*)
      echo "run-e2e-gate.sh: $var is \"${!var}\", which is not a count — refusing a verdict." >&2
      exit 3
      ;;
  esac
done

echo ""
echo "==> evidence"
echo "    tests passed : $PASSED_COUNT   (floor $min_passed)"
echo "    tests ignored: $IGNORED_COUNT   (exactly $ignored)"
echo "    filtered out : $FILTERED_COUNT   (exactly $filtered_out)"
echo "    [E2E]  lines : $E2E_TOTAL   (per-tier floors: $e2e_floors)"
echo "    [SKIP] lines : $SKIP_COUNT   (max $max_skip)"
echo "    [WARN] lines : $WARN_COUNT   (max 0)"
echo "    [panic] lines: $PANIC_COUNT   (max $max_panic)"
echo "    test binaries: $BINARY_COUNT   (whole summaries: $WHOLE_COUNT)"
echo "    cargo exit   : $TEST_EXIT"

FAIL=0
if [ "$TEST_EXIT" -ne 0 ]; then
  echo "❌ the test run itself failed (exit $TEST_EXIT) — read $LOG"
  FAIL=1
fi
if [ "$PASSED_COUNT" -lt "$min_passed" ]; then
  echo "❌ POSITIVE CONTROL FAILED: $PASSED_COUNT tests passed, floor is $min_passed."
  echo "   A run that selected zero tests exits 0. Check the --test names and any"
  echo "   name filter for a typo, and that the tests were not renamed out of"
  echo "   collection. This is issue #664's shape."
  FAIL=1
fi
if [ "$IGNORED_COUNT" -gt "$ignored" ]; then
  echo "❌ $IGNORED_COUNT test(s) reported \`ignored\`, expected exactly $ignored (IGNORED)."
  echo "   An #[ignore]d test in a selected suite never runs, and every floor above"
  echo "   is met by the tests that remain (#876). Remove the #[ignore], or — for a"
  echo "   deliberate one, like worker-report's inner fixtures — raise IGNORED."
  grep -a ' \.\.\. ignored' "$LOG" | sort -u | sed 's/^/     /'
  FAIL=1
elif [ "$IGNORED_COUNT" -lt "$ignored" ]; then
  echo "❌ only $IGNORED_COUNT test(s) reported \`ignored\`, expected exactly $ignored (IGNORED)."
  echo "   A deliberate #[ignore] (an inner fixture) was deleted or un-ignored, or its"
  echo "   suite left the selection — and that slack would let a real test GAIN an"
  echo "   #[ignore] unseen (#882). Lower IGNORED to the new measured count. (A"
  echo "   name filter passed after the profile name, or a fail-fast red run whose"
  echo "   later binaries never ran, also lands here.) Per suite:"
  awk '/^[[:space:]]+Running / { cur = $2 } /^test result: / { print "     " cur ": " $0 }' "$LOG"
  FAIL=1
fi
if [ "$FILTERED_COUNT" -gt "$filtered_out" ]; then
  echo "❌ $FILTERED_COUNT test(s) were \`filtered out\`, expected exactly $filtered_out (FILTERED_OUT)."
  echo "   A filtered-out test never ran under this profile's knobs (#880). On an"
  echo "   --ignored profile that is a test which lost its #[ignore]: restore it, or —"
  echo "   for a deliberate plain test — raise FILTERED_OUT. Otherwise drop any name"
  echo "   filter passed after the profile name."
  # libtest never names a filtered-out test, so name the suite it came from.
  awk '/^[[:space:]]+Running / { cur = $2 } /^test result: / && !/ 0 filtered out;/ { print "     " cur ": " $0 }' "$LOG"
  FAIL=1
elif [ "$FILTERED_COUNT" -lt "$filtered_out" ]; then
  echo "❌ only $FILTERED_COUNT test(s) were \`filtered out\`, expected exactly $filtered_out (FILTERED_OUT)."
  echo "   A deliberate plain test was deleted or #[ignore]d, or its suite left the"
  echo "   selection — and that slack would let a test that LOSES its #[ignore] pass"
  echo "   unseen (#880). Lower FILTERED_OUT to the new measured count. (A fail-fast"
  echo "   red run also lands here: its later binaries never ran.) Per suite:"
  awk '/^[[:space:]]+Running / { cur = $2 } /^test result: / { print "     " cur ": " $0 }' "$LOG"
  FAIL=1
fi
if [ "$MISSUMMARISED_COUNT" -ne 0 ]; then
  echo "❌ $MISSUMMARISED_COUNT test binary(ies) did not print exactly one whole \`test result:\`"
  echo "   line. With none, the binary ended without its summary (crashed, exited inside a"
  echo "   test) or output landed in front of it, so its counts were never read. With two"
  echo "   or more, another process's summary (a re-exec'd child) is in its section. Either"
  echo "   way every count above is unproven (#885). Per section:"
  printf '%s\n' "$MISSUMMARISED"
  FAIL=1
fi
if [ "$EMPTY_COUNT" -ne 0 ]; then
  echo "❌ $EMPTY_COUNT test binary(ies) ran zero tests, so the floors above were met by"
  echo "   the other suites alone (#823). A whole-file cfg compiled it out on this host,"
  echo "   or every test in it is #[ignore]d or filtered away. Empty suites:"
  printf '%s\n' "$EMPTY_BINARIES"
  FAIL=1
fi
if [ "$TORN_COUNT" -ne 0 ]; then
  echo "❌ $TORN_COUNT \`test result:\` line(s) are not whole: output landed inside libtest's"
  echo "   summary, so that binary's passed/ignored/filtered counts were never read and every"
  echo "   count above is unproven. Rerun; if it recurs, find what is still writing to"
  echo "   stderr after the binary's last test finished."
  grep -a '^test result: ' "$LOG" | grep -avE "$WHOLE_RESULT" | sed 's/^/     /'
  FAIL=1
fi
for pair in ${e2e_floors//,/ }; do
  tier="${pair%%=*}"
  floor="${pair#*=}"
  got="$(count_e2e_for_tier "$tier")"
  echo "    [E2E] $tier : $got   (floor $floor)"
  if [ "$got" -lt "$floor" ]; then
    echo "❌ POSITIVE CONTROL FAILED: $got '[E2E] $tier' lines, floor is $floor."
    echo "   The knobs were set but that tier never reported a demanded precondition"
    echo "   met. Either it did not reach its fixtures, or a precondition helper lost"
    echo "   its RequireKnob::announce call."
    FAIL=1
  fi
done
if [ "$max_skip" != "any" ] && [ "$SKIP_COUNT" -gt "$max_skip" ]; then
  echo "❌ $SKIP_COUNT [SKIP] line(s) under a demanded run, max is $max_skip."
  echo "   Each is a precondition that bypassed every knob — the shape issue #622"
  echo "   was filed about."
  grep '^\[SKIP\]' "$LOG" | sort -u | sed 's/^/     /'
  FAIL=1
elif [ "$SKIP_COUNT" -ne 0 ]; then
  echo "⚠️  $SKIP_COUNT [SKIP] line(s) under a demanded run. Each is a precondition"
  echo "   that bypassed every knob (issue #718's 92 hand-written sites). Not fatal"
  echo "   for this profile yet — see MAX_SKIP in the profile table."
  grep '^\[SKIP\]' "$LOG" | sort -u | sed 's/^/     /'
fi
if [ "$WARN_COUNT" -ne 0 ]; then
  echo "❌ $WARN_COUNT [WARN] line(s): a knob was set but NOT honoured, so this run"
  echo "   was not the demanded one. An out-of-dialect value (=y, =2, =enabled)"
  echo "   reverts to skip; the gate must not pass on a disarmed knob."
  grep '^\[WARN\]' "$LOG" | sort -u | sed 's/^/     /'
  FAIL=1
fi

# Tests passed but not one `Running` header: there is nothing to attribute a
# hook announcement to, so "no binary lacked the hook" would be vacuously true.
if [ "$PASSED_COUNT" -gt 0 ] && [ "$BINARY_COUNT" -eq 0 ]; then
  echo "❌ $PASSED_COUNT tests passed but the log has no \`Running\` lines, so the"
  echo "   per-binary panic-hook check has nothing to check. Cargo's output format"
  echo "   changed, or the log is not a cargo log. Refusing rather than passing vacuously."
  FAIL=1
fi
if [ "$MID_LINE_FOUND" -eq 1 ]; then
  echo "❌ evidence marker(s) landed mid-line, after libtest's \`test <name> ... \`, where"
  echo "   no anchored count can see them — so every total above may be wrong. The"
  echo "   emitter printed without a leading newline: build the line with"
  echo "   panic_hook::own_line (or skip_line/warn_line/e2e_line) and print it in ONE"
  echo "   write (#755)."
  printf '%s\n' "$MID_LINE" | sed 's/^/     /'
  FAIL=1
fi
if [ -n "$UNHOOKED" ]; then
  echo "❌ test binaries that never reached the panic hook (no [panic-hook] line in"
  echo "   their section). Each got neither its REQUIRE knob nor the neutralising"
  echo "   hook: read a knob through tests_common, or call panic_hook::install_once()"
  echo "   first thing in every test of a hermetic suite."
  printf '%s\n' "$UNHOOKED" | sed 's/^[[:space:]]*/     /'
  FAIL=1
fi
if [ "$max_panic" != "any" ] && [ "$PANIC_COUNT" -gt "$max_panic" ]; then
  echo "❌ $PANIC_COUNT [panic] line(s), max is $max_panic. A panic inside a test that"
  echo "   still passed — caught, or on a non-test thread. Read each one."
  grep '^\[panic\]' "$LOG" | sort -u | sed 's/^/     /'
  FAIL=1
elif [ "$PANIC_COUNT" -ne 0 ]; then
  echo "⚠️  $PANIC_COUNT [panic] line(s) (max $max_panic):"
  grep '^\[panic\]' "$LOG" | sort -u | sed 's/^/     /'
fi

if [ "$FAIL" -eq 0 ]; then
  echo "✅ gate passed as evidence: $PASSED_COUNT tests ran with $E2E_TOTAL demanded preconditions met."
fi
echo "    full log: $LOG"
exit "$FAIL"
