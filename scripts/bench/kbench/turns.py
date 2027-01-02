"""What kind of turn a planner's request is, which decides whether the daemon lets the model think in it.

Mirrors, in `core/src/scheduler/notebook/`: `turn_kind`, `turn_thinking` and `WRITE_ANSWER_DIRECTIVE` in
`thinking.rs`; `replan_due` and `ANSWER_DIRECTIVE` in `run.rs`; the user message as `render_turn` in
`render.rs` writes it; the re-asks in `ask.rs`. The daemon knows the kind; here it is read back from
the request, so where a request fits two kinds the answer is that it cannot be told.
"""
from __future__ import annotations

import json
from typing import Optional

PLAN, REPLAN, WRITE_ANSWER, ROUTINE = "plan", "replan", "write answer", "routine"
FORCED_ANSWER, RE_ASK = "forced answer", "re-ask"

# `ThinkingPolicy` in `llm-router`: Allow, then Suppress. A routine turn is RouterDefault, or Effort
# when the settings name one (`KASTELLAN_LLM_ROUTINE_EFFORT`; `precheck` sends it).
MAY_THINK = (PLAN, REPLAN, WRITE_ANSWER)
NEVER_THINKS = (FORCED_ANSWER, RE_ASK)

# How the two directives begin.
_DIRECTIVES = {"You have gathered enough to answer. ": WRITE_ANSWER, "Your turn budget is spent. ": FORCED_ANSWER}


def kind_of(request: dict) -> Optional[str]:
    """The kind of turn; None if it cannot be told.

    Not seen: the re-ask after a reply that was all thinking. It is the same request, sent with the switch.
    The committed fixtures are first asks, so it does not matter for them.
    """
    try:
        said = [message for message in request["messages"] if message["role"] != "system"]
        roles = [message["role"] for message in said]
        if roles == ["user", "assistant", "user"]:
            return RE_ASK
        if roles != ["user"]:
            return None
        turn = json.loads(said[0]["content"])
        steps, budget = turn["notebook"]["steps"], turn["turn_budget"]
    except (KeyError, TypeError, ValueError):
        return None
    if not isinstance(steps, list) or not isinstance(budget, dict):
        return None
    if "directive" in budget:
        return next((kind for head, kind in _DIRECTIVES.items() if str(budget["directive"]).startswith(head)), None)
    if not steps:
        return PLAN
    if "last_failure" in turn:
        return REPLAN
    # A blocked call makes the next turn a replan, but its text stays in the message for all later turns.
    return None if turn.get("blocks") else ROUTINE
