//! Autonomous `invoke_skill` expansion for the inner loop.
//!
//! Pulled out of the (since retired, #993) classic loop body so it stayed
//! under the file-size cap; [`super::execute`] calls it for every plan. The single entry point [`expand_invoke_skill`] resolves a
//! plan's `invoke_skill` directive into either concrete executable steps or a
//! refusal, and writes every audit row for the invoke lifecycle
//! (`l3.invoke.rejected` / `l3.invoked`) itself. The caller only acts on the
//! returned [`InvokeExpansion`] — it installs the steps or records the
//! refusal on loop-local state the helper has no business owning (`ctx.blocks`,
//! the `continue` back to replanning).
//!
//! Covered end-to-end by the notebook's PG-gated `agent_raised_tests`, for
//! both skill kinds. A directive carrying input its skill's kind cannot take
//! is refused ([`stray_input`], issue 1010).

use std::collections::BTreeMap;

use sqlx::PgPool;

use crate::cassandra::types::{DataClass, L3Param, Plan, PlannedStep};
use crate::memory::l3_approval::SkillTrust;
use crate::memory::l3_invoke::{expand_for_agent, load_pinned_skill_by_name};
use crate::memory::l3py_invoke::{
    expand_python_for_agent, load_pinned_python_skill_by_name, with_python_kind,
};
use crate::scheduler::audit::{
    build_l3_invoke_rejected_agent_payload, build_l3_invoked_payload, ACTION_L3_INVOKED,
    ACTION_L3_INVOKE_REJECTED, SCHEDULER_AUDIT_ACTOR,
};

use super::{InnerLoopError, StepDispatcher};

/// Result of resolving a plan's `invoke_skill` directive.
///
/// The audit row for whichever case occurred is already written by
/// [`expand_invoke_skill`] before it returns; the loop only has to react to
/// the variant.
pub(super) enum InvokeExpansion {
    /// The directive was malformed, named no pinned skill, or the trust gate
    /// refused. `reasons` are already audited via `l3.invoke.rejected`; the
    /// caller pushes them onto `ctx.blocks` (as `invoke_rejected: …`) and
    /// loops back so the agent replans.
    Refused(Vec<String>),
    /// The directive resolved to executable steps, already audited via
    /// `l3.invoked`. The caller installs `steps` into the plan and remembers
    /// `(memory_id, name)` for the later `l3.invoke.outcome` row, flipping
    /// `invoke_used` only when the steps are dispatched (#1011). An invoke
    /// that review blocks therefore has an `l3.invoked` row and no outcome
    /// row.
    Expanded {
        steps: Vec<PlannedStep>,
        memory_id: i64,
        name: String,
    },
}

/// Resolve `plan.invoke_skill` into concrete steps or a refusal.
///
/// Precondition: `plan.invoke_skill.is_some()` — the caller guards this so a
/// no-invoke plan never pays for the resolution. Resolution order matches the
/// agent surface: a pinned **templated** skill of that name wins; failing
/// that, a pinned **Python** skill; failing that, a refusal. A malformed
/// directive (`validate_invoke` rejects co-supplied steps / terminal plans /
/// an `l3_skill`) is also a refusal — never a silent fall-through to the
/// agent's own co-supplied steps.
///
/// `ceiling` is the plan's **resolved** `data_ceiling`, passed in rather than
/// read off `plan` (#506). Expanded steps are not model-written — this function
/// stamps each one's `classification` with the ceiling — so reading an
/// unresolved `Option` here would either need a second default (reintroducing
/// the fail-open this change removes) or an `unwrap`. Taking the concrete value
/// as an argument makes the dependency on prior resolution part of the
/// signature, so a caller cannot forget it.
pub(super) async fn expand_invoke_skill(
    pool: &PgPool,
    dispatcher: &dyn StepDispatcher,
    plan: &Plan,
    ceiling: DataClass,
) -> Result<InvokeExpansion, InnerLoopError> {
    // Mirror of the old inline `refuse_invoke!`, but it yields an
    // `InvokeExpansion::Refused` value instead of `continue`-ing the loop —
    // the loop-control now lives at the single call site.
    macro_rules! refuse {
        ($name:expr, $mem:expr, $sha:expr, $reasons:expr) => {{
            let reasons_v: Vec<String> = $reasons;
            let payload =
                build_l3_invoke_rejected_agent_payload($name, $mem, $sha, &reasons_v);
            kastellan_db::audit::insert(
                pool,
                SCHEDULER_AUDIT_ACTOR,
                ACTION_L3_INVOKE_REJECTED,
                payload,
            )
            .await?;
            InvokeExpansion::Refused(reasons_v)
        }};
    }

    // Resolve the directive to OWNED data so nothing borrows `plan` past
    // this point.
    let validated = plan
        .validate_invoke()
        .map(|d| (d.name.clone(), d.args.clone(), d.params.clone()));

    let expansion = match validated {
        Err(malformed) => {
            let name = plan
                .invoke_skill
                .as_ref()
                .map(|d| d.name.clone())
                .unwrap_or_default();
            refuse!(&name, None, None, vec![malformed.to_string()])
        }
        Ok((name, args, params)) => match load_pinned_skill_by_name(pool, &name).await? {
            Some(pinned) => {
                let live_tools = dispatcher.known_tools();
                let expanded = match stray_input(&name, &args, &params, None) {
                    Some(why) => Err(vec![why]),
                    None => expand_for_agent(
                        &pinned.template,
                        SkillTrust::Pinned,
                        &args,
                        &live_tools,
                        ceiling,
                    )
                    .map_err(|refusal| refusal.reasons),
                };
                match expanded {
                    Err(reasons) => refuse!(
                        &name,
                        Some(pinned.memory_id),
                        Some(pinned.body_sha256.as_str()),
                        reasons
                    ),
                    Ok(steps) => {
                        let arg_names: Vec<String> = args.keys().cloned().collect();
                        let payload = build_l3_invoked_payload(
                            pinned.memory_id,
                            &name,
                            &pinned.body_sha256,
                            &arg_names,
                            steps.len(),
                        );
                        kastellan_db::audit::insert(
                            pool,
                            SCHEDULER_AUDIT_ACTOR,
                            ACTION_L3_INVOKED,
                            payload,
                        )
                        .await?;
                        InvokeExpansion::Expanded {
                            steps,
                            memory_id: pinned.memory_id,
                            name,
                        }
                    }
                }
            }
            // No pinned *templated* skill of that name — try a pinned
            // *Python* skill before refusing.
            None => match load_pinned_python_skill_by_name(pool, &name).await? {
                None => refuse!(
                    &name,
                    None,
                    None,
                    vec![format!("unknown or non-pinned skill: {name}")]
                ),
                Some(py) => {
                    let expanded = match stray_input(&name, &args, &params, Some(&py.candidate.parameters)) {
                        Some(why) => Err(vec![why]),
                        None => expand_python_for_agent(
                            &py.candidate,
                            SkillTrust::Pinned,
                            &py.body_sha256,
                            ceiling,
                            &params,
                        )
                        .map_err(|refusal| refusal.reasons),
                    };
                    match expanded {
                        Err(reasons) => refuse!(
                            &name,
                            Some(py.memory_id),
                            Some(py.body_sha256.as_str()),
                            reasons
                        ),
                        Ok(steps) => {
                            // Python skills take no args (`stray_input` refused
                            // any above). Tag the audit row with kind:"python"
                            // for a coherent lifecycle stream (shares
                            // `with_python_kind` with the operator path — one
                            // source of truth for the tag).
                            let payload = with_python_kind(build_l3_invoked_payload(
                                py.memory_id,
                                &name,
                                &py.body_sha256,
                                &[],
                                steps.len(),
                            ));
                            kastellan_db::audit::insert(
                                pool,
                                SCHEDULER_AUDIT_ACTOR,
                                ACTION_L3_INVOKED,
                                payload,
                            )
                            .await?;
                            InvokeExpansion::Expanded {
                                steps,
                                memory_id: py.memory_id,
                                name,
                            }
                        }
                    }
                }
            },
        },
    };

    Ok(expansion)
}

/// Why a directive sent input its skill cannot take, if it did (#1010). A
/// templated skill (`python` is `None`) reads only `args`; a Python skill
/// (`Some(declared)`) reads only `params`, which must hold exactly its
/// declared names (#1065; any JSON values). The wrong field used to be
/// dropped without a word, so the skill ran without what the model sent; now
/// the invoke is refused and the reason shown back. A `params` of `null`,
/// `{}` or `[]` counts as none. Pure.
fn stray_input(
    name: &str,
    args: &BTreeMap<String, String>,
    params: &serde_json::Value,
    python: Option<&[L3Param]>,
) -> Option<String> {
    let params_sent = !(params.is_null()
        || params.as_object().is_some_and(|o| o.is_empty())
        || params.as_array().is_some_and(|a| a.is_empty()));
    let Some(declared) = python else {
        return params_sent.then(|| format!("{name} takes its values in `args`, not `params`"));
    };
    let wanted: Vec<&str> = declared.iter().map(|p| p.name.as_str()).collect();
    if !args.is_empty() {
        let names: Vec<&str> = args.keys().map(String::as_str).collect();
        return Some(format!("{name} is a Python skill: send its values in `params`, not `args` (sent: {})", names.join(", ")));
    }
    let none = serde_json::Map::new();
    let sent = match params.as_object() {
        _ if !params_sent => &none,
        Some(sent) => sent,
        None if wanted.is_empty() => return Some(format!("{name} declares no `params`")),
        None => return Some(format!("{name} takes `params` as an object of {}", sorted(wanted).join(", "))),
    };
    let sent_names: Vec<&str> = sent.keys().map(String::as_str).collect();
    if wanted.is_empty() && !sent_names.is_empty() {
        return Some(format!("{name} declares no `params` (sent: {})", sorted(sent_names).join(", ")));
    }
    let missing: Vec<&str> = wanted.iter().copied().filter(|w| !sent.contains_key(*w)).collect();
    let extra: Vec<&str> = sent_names.into_iter().filter(|k| !wanted.contains(k)).collect();
    let why: Vec<String> = [("missing", missing), ("not declared", extra)]
        .into_iter()
        .filter(|(_, names)| !names.is_empty())
        .map(|(what, names)| format!("{what}: {}", sorted(names).join(", ")))
        .collect();
    if why.is_empty() {
        return None;
    }
    Some(format!("{name} takes exactly these `params`: {} ({})", sorted(wanted).join(", "), why.join("; ")))
}

/// `v`, sorted, so a refusal reads the same whatever order the names came in.
fn sorted(mut v: Vec<&str>) -> Vec<&str> {
    v.sort_unstable();
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cassandra::types::InvokeDirective;
    use serde_json::json;

    fn args(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    fn declared(names: &[&str]) -> Vec<L3Param> {
        names.iter().map(|n| L3Param { name: n.to_string(), description: "d".into() }).collect()
    }

    #[test]
    fn a_python_skill_refuses_args_and_names_them() {
        let why = stray_input("py", &args(&[("q", "x"), ("n", "2")]), &json!(null), Some(&declared(&["q"]))).unwrap();
        assert_eq!(why, "py is a Python skill: send its values in `params`, not `args` (sent: n, q)");
    }

    /// #1065: a Python skill's `params` holds exactly its declared names, as
    /// a templated skill's `args` does; values are any JSON.
    #[test]
    fn a_python_skills_params_are_exactly_its_declared_ones() {
        // Declared out of order: a refusal lists the names sorted.
        let qn = declared(&["q", "n"]);
        assert_eq!(stray_input("py", &args(&[]), &json!({"q": ["x"], "n": 2}), Some(&qn)), None);
        let why = stray_input("py", &args(&[]), &json!({"q": "x"}), Some(&qn)).unwrap();
        assert_eq!(why, "py takes exactly these `params`: n, q (missing: n)");
        let why = stray_input("py", &args(&[]), &json!({"q": "x", "n": 1, "m": 0}), Some(&qn)).unwrap();
        assert_eq!(why, "py takes exactly these `params`: n, q (not declared: m)");
        let why = stray_input("py", &args(&[]), &json!(["x"]), Some(&qn)).unwrap();
        assert_eq!(why, "py takes `params` as an object of n, q");
        // A skill declaring none (every one stored before #1065) takes none.
        assert_eq!(stray_input("py", &args(&[]), &json!(null), Some(&[])), None);
        assert_eq!(stray_input("py", &args(&[]), &json!({}), Some(&[])), None);
        let why = stray_input("py", &args(&[]), &json!(null), Some(&qn)).unwrap();
        assert_eq!(why, "py takes exactly these `params`: n, q (missing: n, q)");
        let why = stray_input("py", &args(&[]), &json!({"q": "x"}), Some(&[])).unwrap();
        assert_eq!(why, "py declares no `params` (sent: q)");
        let why = stray_input("py", &args(&[]), &json!(["x"]), Some(&[])).unwrap();
        assert_eq!(why, "py declares no `params`");
        // A misspelt name is both: the declared one missing, the sent one not declared.
        let why = stray_input("py", &args(&[]), &json!({"q": "x", "m": 1}), Some(&qn)).unwrap();
        assert_eq!(why, "py takes exactly these `params`: n, q (missing: n; not declared: m)");
    }

    #[test]
    fn a_templated_skill_refuses_params() {
        let why = stray_input("t", &args(&[("q", "x")]), &json!({"q": "x"}), None).unwrap();
        assert_eq!(why, "t takes its values in `args`, not `params`");
        assert_eq!(stray_input("t", &args(&[("q", "x")]), &json!(null), None), None);
        assert_eq!(stray_input("t", &args(&[]), &json!({}), None), None, "an empty object is no params");
        assert_eq!(stray_input("t", &args(&[]), &json!([]), None), None, "nor an empty array");
        assert!(stray_input("t", &args(&[]), &json!(["x"]), None).is_some(), "a filled array is params");
    }

    /// A misspelt key (`arguments`) fails the reply's decode, which the
    /// notebook re-asks with, instead of vanishing (#1010).
    #[test]
    fn a_directive_with_an_unknown_key_does_not_decode() {
        let err = serde_json::from_value::<InvokeDirective>(json!({"name": "s", "arguments": {"q": "x"}}))
            .unwrap_err()
            .to_string();
        assert!(err.contains("unknown field `arguments`"), "{err}");
        serde_json::from_value::<InvokeDirective>(json!({"name": "s", "args": {"q": "x"}, "params": null})).unwrap();
    }
}
