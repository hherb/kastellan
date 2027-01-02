//! The two limits that end a task's gathering: a plan count and, on the fast
//! lane, a wall-clock ceiling (#922 part A).
//!
//! Both are checked at the top of every loop iteration, before a plan is
//! formulated. Over either one, the loop spends its single forced-synthesis
//! turn when something was gathered, and fails otherwise — the same handling
//! for both, so a task that ran out of time answers exactly like one that ran
//! out of plans.
//!
//! The ceiling is checked only *between* plans. A plan that starts just before
//! it runs to completion (its steps are bounded by their own timeouts), and the
//! synthesis turn comes after that. Since #941 the planner call itself is also
//! bounded by the time left ([`call_timeout`], never below
//! [`CALL_TIMEOUT_FLOOR`] unless the configured timeout is shorter) and its
//! reply by [`PLANNER_MAX_TOKENS`], so the overrun is at most about one turn
//! of floor-length calls (a turn may retry or re-ask once) plus one
//! synthesis, rather than a full `KASTELLAN_LLM_TIMEOUT_MS` per call.
//!
//! A call that **thinks** can have a shorter limit of its own (issue 1172,
//! [`THINK_TIMEOUT_ENV`]): [`think_timeout`] applies it, and a turn cut there
//! is asked again without thinking ([`cut_at_think_limit`]).

use std::time::{Duration, Instant};

/// The most tokens one planner reply may generate (#941). A plan is a few
/// hundred tokens; thinking can run to thousands. Without a cap one runaway
/// generation could use up the whole fast-lane ceiling.
pub(crate) const PLANNER_MAX_TOKENS: u32 = 16_384;

/// The shortest timeout a planner call gets, even past the deadline (unless
/// the configured timeout is shorter still): the forced-synthesis turn runs
/// *after* the ceiling, and must still have time to answer.
pub(crate) const CALL_TIMEOUT_FLOOR: Duration = Duration::from_secs(120);

/// The timeout for one planner call starting `now`. Pure.
///
/// No deadline: the configured (`KASTELLAN_LLM_TIMEOUT_MS`) timeout. With a
/// deadline: the time left, but never below [`CALL_TIMEOUT_FLOOR`] and never
/// above the configured timeout — which wins when it is below the floor.
pub(crate) fn call_timeout(configured: Duration, deadline: Option<Instant>, now: Instant) -> Duration {
    match deadline {
        None => configured,
        Some(d) => configured.min(d.saturating_duration_since(now).max(CALL_TIMEOUT_FLOOR)),
    }
}

/// The operator's key for the time limit of a planner call that thinks
/// (issue 1172). Unset, there is none.
pub const THINK_TIMEOUT_ENV: &str = "KASTELLAN_LLM_THINK_TIMEOUT_MS";

/// The shortest think limit an operator may set. The key is in
/// milliseconds: below this the value was almost surely meant as seconds,
/// and would cut every thinking turn.
pub(crate) const THINK_LIMIT_FLOOR: Duration = Duration::from_secs(10);

/// The think limit from [`THINK_TIMEOUT_ENV`]'s value (`None`: unset), with
/// the router's `configured` call timeout (`KASTELLAN_LLM_TIMEOUT_MS`). Pure.
///
/// Unset or empty is no limit: a thinking call then runs as long as any
/// other. A value that is not whole milliseconds, is below
/// [`THINK_LIMIT_FLOOR`], or is not below `configured` (it could never cut a
/// call) is an error naming the key: the daemon refuses to start rather than
/// run with a limit the operator did not mean.
pub fn think_limit_setting(value: Option<&str>, configured: Duration) -> Result<Option<Duration>, String> {
    let Some(v) = value.map(str::trim).filter(|v| !v.is_empty()) else { return Ok(None) };
    let Ok(ms) = v.parse::<u64>() else {
        return Err(format!("{THINK_TIMEOUT_ENV}={v:?} is not a whole number of milliseconds"));
    };
    let limit = Duration::from_millis(ms);
    if limit < THINK_LIMIT_FLOOR {
        return Err(format!(
            "{THINK_TIMEOUT_ENV}={v:?} is below {} ms: the value is in milliseconds (90 s is 90000)",
            THINK_LIMIT_FLOOR.as_millis()
        ));
    }
    if limit >= configured {
        return Err(format!(
            "{THINK_TIMEOUT_ENV}={v:?} is not below KASTELLAN_LLM_TIMEOUT_MS ({} ms), so it would never cut a call short",
            configured.as_millis()
        ));
    }
    Ok(Some(limit))
}

/// The timeout of one planner call, given `call` ([`call_timeout`]'s
/// answer), the operator's `think_limit` and whether the call `thinks`. Pure.
///
/// Why a limit of its own (issue 1172): the same prompt, sent again, took
/// the measured model from 37 s to 485 s to reply, all of it thinking. A
/// call that thinks gets the limit when that is shorter; the turn is then
/// asked again without thinking ([`cut_at_think_limit`]). A call that does
/// not think keeps `call`: it has no thinking to cut, and its reply is the
/// part that is needed.
pub(crate) fn think_timeout(call: Duration, think_limit: Option<Duration>, thinks: bool) -> Duration {
    match think_limit {
        Some(limit) if thinks => call.min(limit),
        _ => call,
    }
}

/// Was this failed call cut off by the think limit, so that its turn should
/// be asked again without thinking? Pure: the caller passes `now`.
///
/// `think_limit` is the limit the call ran under: `None` when it did not
/// think or none is set. `elapsed` tells the limit's cut from the deadline's:
/// a call bounded by the time the task had left ([`call_timeout`]) times out
/// before the limit. Past the `deadline` the answer is no, whatever cut the
/// call: the loop's next turn is the forced answer, and the same turn asked
/// again first would only spend time the task no longer has.
pub(crate) fn cut_at_think_limit(
    timed_out: bool,
    think_limit: Option<Duration>,
    elapsed: Duration,
    deadline: Option<Instant>,
    now: Instant,
) -> bool {
    let reached = think_limit.is_some_and(|limit| elapsed >= limit);
    let time_left = deadline.map_or(true, |d| now < d);
    timed_out && reached && time_left
}

/// Which limit a task has reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Exhausted {
    /// `plan_count >= max_plans`.
    Plans,
    /// The wall-clock deadline has passed.
    Time,
}

/// Has this task used up its budget? Pure: the caller passes `now`.
///
/// The plan count wins when both are spent, so a cap-hit row keeps the
/// wording operators already count.
pub(crate) fn exhausted(
    plan_count: u32,
    max_plans: u32,
    deadline: Option<Instant>,
    now: Instant,
) -> Option<Exhausted> {
    if plan_count >= max_plans {
        return Some(Exhausted::Plans);
    }
    match deadline {
        Some(d) if now >= d => Some(Exhausted::Time),
        _ => None,
    }
}

/// Whole seconds left before `deadline`, for the notebook's `turn_budget`.
/// Zero once it has passed; `None` when the task has no ceiling.
pub(crate) fn seconds_left(deadline: Option<Instant>, now: Instant) -> Option<u64> {
    deadline.map(|d| d.saturating_duration_since(now).as_secs())
}

/// The deadline for a run that starts `now`, given the lane's ceiling.
pub(crate) fn deadline_from(now: Instant, ceiling: Option<Duration>) -> Option<Instant> {
    ceiling.and_then(|c| now.checked_add(c))
}

/// The `Failed` detail for a task that reached a limit with nothing gathered,
/// or whose synthesis turn still did not answer (`after_synthesis`).
///
/// The plan-cap wording is unchanged from before #922 (`5>=5`, never the
/// off-by-one `6>=5` a synthesis turn's extra formulation would print).
pub(crate) fn exhausted_detail(which: Exhausted, max_plans: u32, after_synthesis: bool) -> String {
    let head = match which {
        Exhausted::Plans => format!("plan_iteration_cap_exceeded ({max_plans}>={max_plans})"),
        Exhausted::Time => "plan_time_ceiling_exceeded".to_string(),
    };
    if after_synthesis {
        format!("{head}; forced synthesis did not produce a final answer")
    } else {
        head
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_task_under_both_limits_is_not_exhausted() {
        let now = Instant::now();
        assert_eq!(exhausted(2, 5, Some(now + Duration::from_secs(1)), now), None);
        assert_eq!(exhausted(2, 5, None, now), None);
    }

    #[test]
    fn the_plan_count_is_reached_at_equality() {
        let now = Instant::now();
        assert_eq!(exhausted(5, 5, None, now), Some(Exhausted::Plans));
        assert_eq!(exhausted(4, 5, None, now), None);
    }

    #[test]
    fn the_deadline_is_reached_at_equality_and_after() {
        let now = Instant::now();
        assert_eq!(exhausted(0, 5, Some(now), now), Some(Exhausted::Time));
        assert_eq!(exhausted(0, 5, Some(now), now + Duration::from_secs(1)), Some(Exhausted::Time));
    }

    #[test]
    fn the_plan_count_wins_when_both_are_spent() {
        let now = Instant::now();
        assert_eq!(exhausted(5, 5, Some(now), now), Some(Exhausted::Plans));
    }

    #[test]
    fn seconds_left_counts_down_to_zero_and_never_below() {
        let now = Instant::now();
        let d = now + Duration::from_secs(900);
        assert_eq!(seconds_left(Some(d), now), Some(900));
        assert_eq!(seconds_left(Some(d), now + Duration::from_millis(1500)), Some(898));
        assert_eq!(seconds_left(Some(d), d + Duration::from_secs(5)), Some(0));
        assert_eq!(seconds_left(None, now), None);
    }

    #[test]
    fn a_lane_without_a_ceiling_has_no_deadline() {
        let now = Instant::now();
        assert_eq!(deadline_from(now, None), None);
        assert_eq!(deadline_from(now, Some(Duration::from_secs(60))), Some(now + Duration::from_secs(60)));
    }

    #[test]
    fn the_details_name_their_limit() {
        assert_eq!(exhausted_detail(Exhausted::Plans, 5, false), "plan_iteration_cap_exceeded (5>=5)");
        assert_eq!(
            exhausted_detail(Exhausted::Plans, 5, true),
            "plan_iteration_cap_exceeded (5>=5); forced synthesis did not produce a final answer"
        );
        assert_eq!(exhausted_detail(Exhausted::Time, 5, false), "plan_time_ceiling_exceeded");
        assert!(exhausted_detail(Exhausted::Time, 5, true).ends_with("did not produce a final answer"));
    }

    #[test]
    fn no_deadline_keeps_the_configured_timeout() {
        assert_eq!(call_timeout(Duration::from_secs(600), None, Instant::now()), Duration::from_secs(600));
    }

    #[test]
    fn the_time_left_clamps_the_call() {
        let now = Instant::now();
        let t = call_timeout(Duration::from_secs(600), Some(now + Duration::from_secs(300)), now);
        assert_eq!(t, Duration::from_secs(300));
    }

    #[test]
    fn the_floor_holds_past_the_deadline() {
        let now = Instant::now();
        let past = now.checked_sub(Duration::from_secs(10)).unwrap_or(now);
        assert_eq!(call_timeout(Duration::from_secs(600), Some(past), now), CALL_TIMEOUT_FLOOR);
        let soon = now + Duration::from_secs(30);
        assert_eq!(call_timeout(Duration::from_secs(600), Some(soon), now), CALL_TIMEOUT_FLOOR);
    }

    #[test]
    fn a_short_configured_timeout_wins() {
        let now = Instant::now();
        let t = call_timeout(Duration::from_secs(60), Some(now + Duration::from_secs(300)), now);
        assert_eq!(t, Duration::from_secs(60));
    }

    // ── the time limit of a thinking turn (issue 1172) ──────────────────

    const CONFIGURED: Duration = Duration::from_secs(600);

    #[test]
    fn an_unset_think_limit_is_no_limit() {
        assert_eq!(think_limit_setting(None, CONFIGURED), Ok(None));
        // An empty value is an unset one, as for every `KASTELLAN_LLM_*` key.
        assert_eq!(think_limit_setting(Some(""), CONFIGURED), Ok(None));
        assert_eq!(think_limit_setting(Some("  "), CONFIGURED), Ok(None));
    }

    #[test]
    fn a_think_limit_is_whole_milliseconds() {
        assert_eq!(think_limit_setting(Some("90000"), CONFIGURED), Ok(Some(Duration::from_secs(90))));
        assert_eq!(think_limit_setting(Some(" 90000 "), CONFIGURED), Ok(Some(Duration::from_secs(90))));
        for bad in ["90s", "1.5", "-1", "ninety"] {
            let e = think_limit_setting(Some(bad), CONFIGURED).unwrap_err();
            assert!(e.contains(THINK_TIMEOUT_ENV) && e.contains(bad), "{e}");
        }
    }

    /// `90` is what an operator thinking in seconds would write: a limit of
    /// 90 ms would cut every thinking turn, so it is refused, in words.
    #[test]
    fn a_think_limit_below_the_floor_is_refused() {
        let e = think_limit_setting(Some("90"), CONFIGURED).unwrap_err();
        assert!(e.contains("milliseconds"), "{e}");
        assert!(think_limit_setting(Some("9999"), CONFIGURED).is_err());
        assert_eq!(think_limit_setting(Some("10000"), CONFIGURED), Ok(Some(THINK_LIMIT_FLOOR)));
    }

    /// At or above the call's own timeout the limit could never cut a turn:
    /// the operator asked for something they would not get.
    #[test]
    fn a_think_limit_not_below_the_call_timeout_is_refused() {
        let e = think_limit_setting(Some("600000"), CONFIGURED).unwrap_err();
        assert!(e.contains("KASTELLAN_LLM_TIMEOUT_MS"), "{e}");
        assert!(think_limit_setting(Some("900000"), CONFIGURED).is_err());
        assert_eq!(think_limit_setting(Some("599999"), CONFIGURED), Ok(Some(Duration::from_millis(599_999))));
    }

    #[test]
    fn only_a_call_that_thinks_is_held_to_the_think_limit() {
        let (call, limit) = (Duration::from_secs(600), Some(Duration::from_secs(90)));
        assert_eq!(think_timeout(call, limit, true), Duration::from_secs(90));
        assert_eq!(think_timeout(call, limit, false), call, "a call that does not think keeps its whole timeout");
        assert_eq!(think_timeout(call, None, true), call, "no limit set");
    }

    /// The time left before the task's deadline can be the shorter bound.
    #[test]
    fn the_think_limit_never_lengthens_a_call() {
        let call = Duration::from_secs(60);
        assert_eq!(think_timeout(call, Some(Duration::from_secs(90)), true), call);
    }

    #[test]
    fn a_thinking_call_that_timed_out_at_its_limit_was_cut_there() {
        let now = Instant::now();
        let limit = Some(Duration::from_secs(90));
        let later = Some(now + Duration::from_secs(300));
        assert!(cut_at_think_limit(true, limit, Duration::from_millis(90_004), later, now));
        assert!(cut_at_think_limit(true, limit, Duration::from_secs(90), None, now), "a task with no deadline");
    }

    #[test]
    fn a_call_is_not_cut_at_a_limit_it_did_not_reach() {
        let now = Instant::now();
        let limit = Some(Duration::from_secs(90));
        let later = Some(now + Duration::from_secs(300));
        let at_limit = Duration::from_secs(90);
        assert!(!cut_at_think_limit(false, limit, at_limit, later, now), "it did not time out");
        assert!(!cut_at_think_limit(true, None, at_limit, later, now), "it ran under no limit: it did not think, or none is set");
        // The deadline's bound was the shorter one: the call ran out of the
        // task's time, not of its thinking time.
        assert!(!cut_at_think_limit(true, limit, Duration::from_secs(40), later, now));
    }

    /// Past the deadline the loop's next turn is the forced answer anyway:
    /// asking the same turn again first would only spend more of no time.
    #[test]
    fn past_the_deadline_a_cut_turn_is_not_asked_again() {
        let now = Instant::now();
        let limit = Some(Duration::from_secs(90));
        assert!(!cut_at_think_limit(true, limit, Duration::from_secs(90), Some(now), now));
        let past = now.checked_sub(Duration::from_secs(1)).unwrap_or(now);
        assert!(!cut_at_think_limit(true, limit, Duration::from_secs(90), Some(past), now));
    }
}
