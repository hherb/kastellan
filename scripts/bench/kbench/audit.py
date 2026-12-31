"""Reading the daemon's audit mirror: one JSON object a line, one file per UTC day.

This follows Rust code (paths under `core/src/`; `tests/test_mirrors.py` pins the words):

- `audit_mirror.rs`: the files' names;
- `scheduler/audit.rs`, `scheduler/audit/memory_rows.rs`, `scheduler/inner_loop_audit.rs`: the actions and payloads;
- `tool_host/post_process.rs`: the actor of a tool's row;
- `scheduler/notebook/partial.rs`: the author named in the row of an answer the daemon wrote itself;
- `scheduler/runner.rs`: the order in which a lane ends one task and begins the next;
- `cli_audit/task.rs`: the rows of a task cancelled before it began;
- `scheduler/notebook/sift/run.rs` and `sift/run/rows.rs`: the two rows of a sift and their counts;
- `scheduler/inner_loop/llm_failure.rs`: the row of a planner call that gave no plan;
- `workers/web-fetch/src/handler.rs`: the status in the result of a fetch.
"""
from __future__ import annotations

import json
from pathlib import Path
from typing import Optional

# The `llm_model` in the `plan.formulate` row of an answer that no model wrote. When a task runs out of
# time the daemon can put the answer together itself from what was found; that row holds no prompt.
CODE_AUTHOR = "code"
# What the daemon writes about an insight a task's last plan gave.
_INSIGHT_ENDINGS = ("l1.promoted", "l1.injection_blocked")


def _rows(state_dir: Path) -> list:
    rows = []
    for log in sorted(Path(state_dir).glob("audit-*.jsonl")):
        # Not `splitlines`: it also breaks on characters that JSON leaves as they are in a string.
        for line in log.read_text(encoding="utf-8", errors="replace").split("\n"):
            try:
                row = json.loads(line)
            except ValueError:
                continue  # empty, or still being written
            if isinstance(row, dict) and isinstance(row.get("id"), int):
                rows.append(row)
    return rows


def rows_after(state_dir: Path, last_id: int) -> list:
    """Every day's rows with a higher id, by id. An id that occurs twice gives both rows."""
    return sorted((row for row in _rows(state_dir) if row["id"] > last_id), key=lambda row: row["id"])


def max_id(state_dir: Path) -> int:
    return max((row["id"] for row in _rows(state_dir)), default=0)


def _payload(row: dict) -> dict:
    payload = row.get("payload")
    return payload if isinstance(payload, dict) else {}


def finalize_of(rows: list, task_id: int) -> Optional[dict]:
    """The payload of a task's `task.finalize` row; None while there is none."""
    found = None
    for row in rows:
        if row.get("action") == "task.finalize" and _payload(row).get("task_id") == task_id:
            found = _payload(row)
    return found


def tool_calls(rows: list) -> dict:
    """How often each tool action was called: {"mail.search": 2}."""
    counts = {}
    for row in rows:
        if str(row.get("actor")).startswith("tool:"):
            action = str(row.get("action"))
            counts[action] = counts.get(action, 0) + 1
    return counts


def failed_tool_calls(rows: list) -> dict:
    """How often each tool action failed: {"web.fetch": 1}. Every one is counted in `tool_calls` too.

    The daemon writes a tool's row whether the call went through or not. A failed one carries `err`
    where the other has `result` (`build_tool_audit_payload` in post_process.rs), so a row with that key
    is a call that reached nothing: a server that was down, an address that was refused.
    """
    counts = {}
    for row in rows:
        if str(row.get("actor")).startswith("tool:") and "err" in _payload(row):
            action = str(row.get("action"))
            counts[action] = counts.get(action, 0) + 1
    return counts


def _count(payload: dict, name: str) -> int:
    """A count in a payload; 0 if the key is missing or holds no number (`bool` is an `int` in Python)."""
    found = payload.get(name)
    return found if isinstance(found, int) and not isinstance(found, bool) else 0


def usage(rows: list) -> dict:
    """What a task used beside its planner calls: its sifts, its failed planner calls, pages not there.

    - `sifts`, `sift_items`: how many sifts began, and over how many items in all: those of the
      first page (`sift.started`) and of the pages it went on to (`page_items` of `sift.finished`).
    - `sift_looked_at`, `sorter_calls`: how many of those items were looked at, and how often the
      sorter asked the model for it (`sift.finished`). The daemon's own count of planner calls leaves
      the sorter's out, so this is the only place they show.
    - `failed_planner_calls`: the planner calls that gave no plan (`plan.formulate_failed`): a reply
      that would not decode, one cut off, one that ran out of time.
    - `not_found`: per method, the calls the server answered with a status of 400 or more, a page
      that does not exist for one. Such a call went through, so it is not among the failed ones; but
      it reached nothing. A result too long for the mirror is cut to its length and digest and has no
      status: it is not counted, and a long result is no error page.
    """
    found = {"sorter_calls": 0, "sifts": 0, "sift_items": 0, "sift_looked_at": 0, "failed_planner_calls": 0,
             "not_found": {}}
    for row in rows:
        action, payload = str(row.get("action")), _payload(row)
        if action == "sift.started":
            found["sifts"] += 1
            found["sift_items"] += _count(payload, "items")
        elif action == "sift.finished":
            pages = payload.get("page_items")
            found["sift_items"] += sum(pages[1:]) if isinstance(pages, list) else 0
            found["sift_looked_at"] += _count(payload, "looked_at")
            found["sorter_calls"] += _count(payload, "sorter_calls")
        elif action == "plan.formulate_failed":
            found["failed_planner_calls"] += 1
        elif str(row.get("actor")).startswith("tool:"):
            result = payload.get("result")
            if isinstance(result, dict) and _count(result, "status") >= 400:
                found["not_found"][action] = found["not_found"].get(action, 0) + 1
    return found


def l1_rendered(rows: list) -> Optional[int]:
    """How many L1 memories the planner was given, at the least, in the plans these rows are of.

    Every `plan.formulate` row says how many the prompt of that plan held (`l1_count`). The daemon can
    leave a memory out of a prompt without saying so anywhere else, so the smallest number is what a
    question can be said to have been asked with. None when no row says: no plan was made, or its
    row was too long to keep the key.

    The row of an answer the daemon wrote itself (`CODE_AUTHOR`) is left out: it has a count of 0
    because there was no prompt, not because a prompt lacked the memory.
    """
    plans = [_payload(row) for row in rows if row.get("action") == "plan.formulate"]
    counts = [plan.get("l1_count") for plan in plans if plan.get("llm_model") != CODE_AUTHOR]
    # `bool` is an `int` in Python, and no count.
    counts = [count for count in counts if isinstance(count, int) and not isinstance(count, bool)]
    return min(counts) if counts else None


def insight_settled(rows: list, task_id: int) -> bool:
    """Whether the rows prove that the task will not write to L1 any more.

    The daemon stores the insight of a completed task's last plan after `task.finalize`. So either
    the task did not complete, or its last plan gave none, or a row says what became of it. An
    insight the daemon refuses for its form, or cannot store, leaves no row: False then.
    """
    end = finalize_of(rows, task_id)
    if end is None:
        return False
    if end.get("state") != "completed":
        return True
    own = [(row.get("action"), _payload(row)) for row in rows if _payload(row).get("task_id") == task_id]
    if any(action in _INSIGHT_ENDINGS for action, _ in own):
        return True
    plans = [payload for action, payload in own if action == "plan.formulate"]
    # A row that was too long lacks the key; `null` is written when there is no insight.
    return bool(plans) and plans[-1].get("plan_count") == end.get("plan_count") \
        and plans[-1].get("l1_insight", "unknown") is None


def _followed(rows: list, task_id: int) -> bool:
    """Whether the daemon began another task of the same lane after this one had ended.

    It works on one task of a lane at a time, and takes the next when it is done with all of the last.
    A task that waits for an answer lets others in before its end, so what counts is after the end.
    """
    lane, ended = None, False
    for row in rows:
        action, payload = row.get("action"), _payload(row)
        if payload.get("task_id") == task_id:
            if action == "task.running":
                lane, ended = payload.get("lane"), False
            elif action == "task.finalize":
                ended = True
        elif ended and lane is not None and action == "task.running" and payload.get("lane") == lane:
            return True
    return False


def unsettled(rows: list) -> list:
    """The tasks of which the rows do not prove that they will not write to L1 any more, by id.

    A task that was cancelled before the daemon began it has a `task.finalize` row too, so it is not among them.
    """
    ids = {_payload(row).get("task_id") for row in rows}
    return [number for number in sorted(n for n in ids if isinstance(n, int))
            if not insight_settled(rows, number) and not _followed(rows, number)]
