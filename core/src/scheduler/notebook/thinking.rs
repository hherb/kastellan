//! Which notebook turns think (#922).
//!
//! Measured on the DGX (gemma4 26B-A4B, tasks 272–290): thinking on every
//! turn costs 45–55 s a turn; thinking off costs ~14 s but answers worse on
//! the hardest question. Most turns are routine — read the result, tick,
//! call the next step — and only a few need judgement: writing the step
//! list, replanning after a failure, and writing the answer. So those think
//! (`Allow`), routine turns follow the router's configured default
//! (`KASTELLAN_LLM_DISABLE_THINKING`), and the forced-answer turn never
//! thinks (it is the last chance, and a thinking turn there ran out of
//! budget, task 269).
//!
//! With thinking left on in the config, every turn thinks but the forced
//! answer, the #945 re-ask, the table show-back (#960/#973) and the re-ask
//! of a turn that thought until `max_tokens` and said nothing (#1047;
//! `notebook::ask` suppresses it there); the selection only changes
//! anything when the config turns thinking off.
//!
//! ## How hard a routine turn thinks (issue 1172)
//!
//! With thinking on, a routine turn thinks as hard as the model likes, and
//! on the DGX that is where the time goes: 3.6 % of the planner's turns took
//! 100 s or more and 20 % of its time, nearly all of them routine turns
//! after a sift or a search. Eight such turns were recorded and asked again
//! (2027-01-02, inkling-2-mini). The same turn took between 37 s and 485 s,
//! so the length is mostly chance; and what the long ones hold is no
//! calculation but a decision made early and then doubted, again and again.
//! Asked for a `low` reasoning effort, the same eight turns took a median of
//! 12 s where it had been 49 s, and decided no worse by eye. (Two of 32
//! looped to the token cap at `low`, as one of 32 did with no effort named:
//! a lower effort is no cure for that turn. Its cure is the time limit of
//! `ceiling::think_timeout`.) In whole benchmark runs `medium` did the same:
//! the usual turn was shorter, two turns ran to the cap all the same, and
//! only together with the time limit did the planner's time fall, by about
//! a quarter. The numbers are in the developer manual's chapter 13.
//!
//! So the operator may name an effort for routine turns
//! ([`ROUTINE_EFFORT_ENV`]). It is a setting and not a default because what
//! an effort does is the model's and the backend's business: it is to be
//! measured on each, and a backend that does not know the word may refuse
//! the request. The turns that need judgement (plan, replan, writing the
//! answer) are left as they are.

use kastellan_llm_router::{ReasoningEffort, ThinkingPolicy, ThinkingSwitch};

/// The operator's setting for the reasoning effort of routine turns:
/// `low`, `medium` or `high`. Unset, a routine turn sends no effort and the
/// model thinks as it does by itself. Read by [`routine_effort_setting`].
pub const ROUTINE_EFFORT_ENV: &str = "KASTELLAN_LLM_ROUTINE_EFFORT";

/// Sent on the turn that rewrites an answer a non-thinking turn wrote: the
/// findings are in the notebook, so this turn only writes.
pub(crate) const WRITE_ANSWER_DIRECTIVE: &str = "You have gathered enough to answer. Write the final \
answer now, from the findings (and the current step's last result, if it has one): complete, clearly \
laid out, in the order and shape the instruction asks for, saying what is missing or uncertain. Reply \
with ONLY `answer` — no `tick`, no `steps`, no `call`.";

/// What a notebook turn is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TurnKind {
    /// The first turn: the step list is written.
    Plan,
    /// The turn after a failed, blocked or repeated call: the remaining steps are rethought.
    Replan,
    /// Read the last result, tick, call the next step.
    Routine,
    /// Rewrite the answer a routine turn wrote, from the findings.
    WriteAnswer,
    /// The turn budget or the ceiling is spent: answer now.
    ForcedAnswer,
}

/// The kind of the coming turn. Pure. The forced answer wins over
/// everything, then a pending answer rewrite, then the first turn, then a
/// replan.
pub(crate) fn turn_kind(forced_answer: bool, write_answer: bool, no_steps_yet: bool, replan_due: bool) -> TurnKind {
    if forced_answer {
        TurnKind::ForcedAnswer
    } else if write_answer {
        TurnKind::WriteAnswer
    } else if no_steps_yet {
        TurnKind::Plan
    } else if replan_due {
        TurnKind::Replan
    } else {
        TurnKind::Routine
    }
}

/// Whether a turn of `kind` thinks, and for a routine turn how hard:
/// `routine_effort` is the operator's [`ROUTINE_EFFORT_ENV`], `None` when it
/// is unset. Pure.
pub(crate) fn turn_thinking(kind: TurnKind, routine_effort: Option<ReasoningEffort>) -> ThinkingPolicy {
    match kind {
        TurnKind::Plan | TurnKind::Replan | TurnKind::WriteAnswer => ThinkingPolicy::Allow,
        TurnKind::Routine => routine_effort.map_or(ThinkingPolicy::RouterDefault, ThinkingPolicy::Effort),
        TurnKind::ForcedAnswer => ThinkingPolicy::Suppress,
    }
}

/// The effort [`ROUTINE_EFFORT_ENV`] names (`value` is `None` when it is
/// unset), checked against the two router settings it depends on. Pure.
///
/// An error is a sentence for the operator that names the key; the daemon
/// refuses to start on it rather than run with a setting that does not do
/// what it says. Three things are refused:
///
/// * a value that is no effort. `none` is one of them on purpose: routine
///   turns that do not think are `KASTELLAN_LLM_DISABLE_THINKING=1`, which
///   also has a thinking turn rewrite their answers ([`rewrite_answer`]);
/// * the `chat_template_kwargs` dialect (`switch`), which can only say "do
///   not think": the router would send nothing, and the setting would look
///   set and do nothing;
/// * thinking turned off (`thinks_by_default` is false): a routine turn
///   does not think there at all, and an effort would turn it on again.
pub fn routine_effort_setting(
    value: Option<&str>,
    thinks_by_default: bool,
    switch: ThinkingSwitch,
) -> Result<Option<ReasoningEffort>, String> {
    let Some(value) = value else { return Ok(None) };
    let Some(effort) = ReasoningEffort::parse(value) else {
        return Err(format!(
            "{ROUTINE_EFFORT_ENV}={value:?} is not low, medium or high (leave it unset for the model's own effort)"
        ));
    };
    if switch != ThinkingSwitch::ReasoningEffort {
        return Err(format!(
            "{ROUTINE_EFFORT_ENV} needs KASTELLAN_LLM_THINKING_SWITCH=reasoning_effort: the `{}` dialect has no \
             effort to send, so the setting would do nothing",
            switch.as_str()
        ));
    }
    if !thinks_by_default {
        return Err(format!(
            "{ROUTINE_EFFORT_ENV} needs KASTELLAN_LLM_DISABLE_THINKING=0: with thinking off a routine turn does \
             not think at all, and an effort would turn that thinking on again"
        ));
    }
    Ok(Some(effort))
}

/// Should an answer from a turn of `kind` be rewritten by a thinking turn
/// before it is used? Only when that turn did not think: a routine turn on a
/// backend configured not to think. Pure.
pub(crate) fn rewrite_answer(kind: TurnKind, thinks_by_default: bool) -> bool {
    kind == TurnKind::Routine && !thinks_by_default
}

/// Is a missing answer table (or one naming no scrapbook ref, #973) shown
/// back on a turn of `kind` (#960, `sift::answer::table_left_out`)? Not on
/// the forced-answer turn — the budget is spent — nor for an answer about to
/// be rewritten (if the rewrite gives none, code attaches the draft's
/// missing table, as a forced answer's, #1023). Pure.
pub(crate) fn shows_back_a_missing_table(kind: TurnKind, thinks_by_default: bool) -> bool {
    kind != TurnKind::ForcedAnswer && !rewrite_answer(kind, thinks_by_default)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_table_is_shown_back_except_on_the_forced_turn_and_before_a_rewrite() {
        for k in [TurnKind::Plan, TurnKind::Replan, TurnKind::Routine, TurnKind::WriteAnswer] {
            assert!(shows_back_a_missing_table(k, true), "{k:?}");
        }
        assert!(!shows_back_a_missing_table(TurnKind::ForcedAnswer, true));
        assert!(!shows_back_a_missing_table(TurnKind::Routine, false), "that answer is rewritten");
        assert!(shows_back_a_missing_table(TurnKind::WriteAnswer, false), "the rewrite itself is checked");
    }

    #[test]
    fn the_forced_answer_wins_then_the_rewrite_then_the_plan_then_a_replan() {
        assert_eq!(turn_kind(true, true, true, true), TurnKind::ForcedAnswer);
        assert_eq!(turn_kind(false, true, true, true), TurnKind::WriteAnswer);
        assert_eq!(turn_kind(false, false, true, true), TurnKind::Plan);
        assert_eq!(turn_kind(false, false, false, true), TurnKind::Replan);
        assert_eq!(turn_kind(false, false, false, false), TurnKind::Routine);
    }

    #[test]
    fn only_judgement_turns_think_and_the_forced_answer_never_does() {
        assert_eq!(turn_thinking(TurnKind::Plan, None), ThinkingPolicy::Allow);
        assert_eq!(turn_thinking(TurnKind::Replan, None), ThinkingPolicy::Allow);
        assert_eq!(turn_thinking(TurnKind::WriteAnswer, None), ThinkingPolicy::Allow);
        assert_eq!(turn_thinking(TurnKind::Routine, None), ThinkingPolicy::RouterDefault);
        assert_eq!(turn_thinking(TurnKind::ForcedAnswer, None), ThinkingPolicy::Suppress);
    }

    #[test]
    fn a_named_effort_is_for_the_routine_turn_alone() {
        for effort in [ReasoningEffort::Low, ReasoningEffort::Medium, ReasoningEffort::High] {
            assert_eq!(turn_thinking(TurnKind::Routine, Some(effort)), ThinkingPolicy::Effort(effort));
            for kind in [TurnKind::Plan, TurnKind::Replan, TurnKind::WriteAnswer, TurnKind::ForcedAnswer] {
                assert_eq!(turn_thinking(kind, Some(effort)), turn_thinking(kind, None), "{kind:?}");
            }
        }
    }

    #[test]
    fn the_setting_is_one_of_three_words_or_unset() {
        let on = |value| routine_effort_setting(value, true, ThinkingSwitch::ReasoningEffort);
        assert_eq!(on(None), Ok(None));
        assert_eq!(on(Some("low")), Ok(Some(ReasoningEffort::Low)));
        assert_eq!(on(Some(" Medium ")), Ok(Some(ReasoningEffort::Medium)));
        assert_eq!(on(Some("HIGH")), Ok(Some(ReasoningEffort::High)));
        // `none` would be a second way to turn thinking off; an empty value is a slip.
        for bad in ["none", "", "  ", "minimal", "1"] {
            let e = on(Some(bad)).unwrap_err();
            assert!(e.contains(ROUTINE_EFFORT_ENV), "{bad:?}: {e}");
            assert!(e.contains("low, medium or high"), "{bad:?}: {e}");
        }
    }

    #[test]
    fn the_setting_is_refused_where_it_could_do_nothing_or_the_opposite() {
        // The other dialect has no effort to send: the setting would do nothing.
        let e = routine_effort_setting(Some("low"), true, ThinkingSwitch::ChatTemplateKwargs).unwrap_err();
        assert!(e.contains(ROUTINE_EFFORT_ENV) && e.contains("KASTELLAN_LLM_THINKING_SWITCH=reasoning_effort"), "{e}");
        // Thinking is off for routine turns: an effort would turn it on again.
        let e = routine_effort_setting(Some("low"), false, ThinkingSwitch::ReasoningEffort).unwrap_err();
        assert!(e.contains(ROUTINE_EFFORT_ENV) && e.contains("KASTELLAN_LLM_DISABLE_THINKING=0"), "{e}");
        // Unset, neither matters: nothing is asked of the backend.
        assert_eq!(routine_effort_setting(None, false, ThinkingSwitch::ChatTemplateKwargs), Ok(None));
        // A value that is no effort is named as that, whatever else is wrong.
        let e = routine_effort_setting(Some("lo"), false, ThinkingSwitch::ChatTemplateKwargs).unwrap_err();
        assert!(e.contains("low, medium or high"), "{e}");
    }

    #[test]
    fn only_a_non_thinking_routine_answer_is_rewritten() {
        assert!(rewrite_answer(TurnKind::Routine, false));
        assert!(!rewrite_answer(TurnKind::Routine, true), "it already thought");
        for k in [TurnKind::Plan, TurnKind::Replan, TurnKind::WriteAnswer, TurnKind::ForcedAnswer] {
            assert!(!rewrite_answer(k, false), "{k:?}");
        }
    }
}
