"""Reading the daemon's audit mirror: one JSON object a line, one file per UTC day."""
from __future__ import annotations

import json
from pathlib import Path
from typing import Optional

# What the daemon writes about an insight the planner gave with its last plan.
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


def insight_pending(rows: list, task_id: int) -> bool:
    """Whether the task's last plan gave an insight whose L1 row is not reported yet.

    The daemon stores an insight after it has written `task.finalize`.
    """
    given = False
    for row in rows:
        if row.get("action") == "plan.formulate" and _payload(row).get("task_id") == task_id:
            given = _payload(row).get("l1_insight") is not None
        elif row.get("action") in _INSIGHT_ENDINGS:
            given = False
    return given
