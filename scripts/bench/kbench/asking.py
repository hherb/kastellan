"""Asking one question through `kastellan-cli ask`, and waiting until the daemon is done with it.

`ask_one` gives the answer record of a question and keeps the question's raw audit rows; `settled`
waits until no earlier task can still write to L1. A run (`runner`) calls both for every question.

The commands, what they print and their exit statuses are those of `main.rs`, `ask.rs` and `tasks.rs` in
`core/src/bin/kastellan-cli/`; what the daemon does at the end of a task is in
`core/src/scheduler/runner.rs`, and the state a cancelled task ends with in `core/src/scheduler/audit.rs`.
`tests/test_mirrors.py` pins them.
"""
from __future__ import annotations

import json
import os
import re
import signal
import subprocess
import tempfile
import time
from dataclasses import dataclass, field
from pathlib import Path
from typing import Callable, Mapping, Optional

from . import audit
from .procs import replace_file

ASK_LIMIT_S = 20 * 60  # the fast lane's own ceiling is 15 minutes
_STOP_WAIT_S = 30
_FINALIZE_WAIT_S = 60
_SETTLE_WAIT_S = 120
_POLL_S = 0.2
_CALL_TIMEOUT_S = 60
_CANCELLED = "cancelled"  # the state in the `task.finalize` row of a task that `tasks cancel` ended
_TASK_ID = re.compile(r"^ask: submitted task ([0-9]+)\b", re.MULTILINE)


class RunError(Exception):
    """The run cannot go on. What is recorded so far stays."""


@dataclass(frozen=True)
class Context:
    """What asking one question needs of the instance and of the run."""
    program: Path  # kastellan-cli
    env: Mapping[str, str]
    state: Path  # where the audit mirror is
    artifacts: Path  # the daemon keeps a directory per task here while it works on one
    rows: Path  # where the question's raw audit rows go
    call: Callable = subprocess.run
    say: Callable = print
    seen: set = field(default_factory=set)  # the names in `artifacts` so far

    def look(self) -> Optional[set]:
        """The tasks that have a directory now, which are remembered; None if that cannot be told."""
        try:
            now = set(os.listdir(str(self.artifacts)))
        except OSError:
            return None
        self.seen.update(now)
        return now

    def cli(self, *args: str) -> subprocess.CompletedProcess:
        return self.call([str(self.program)] + list(args), env=dict(self.env), stdin=subprocess.DEVNULL,
                         capture_output=True, encoding="utf-8", errors="replace", timeout=_CALL_TIMEOUT_S)


def ask_argv(program: Path, text: str) -> list:
    """The command that asks one question and prints the answer. The floor is the lowest there is, so
    that whatever the question is about, the daemon's own rules decide which model may see it."""
    return [str(program), "ask", "--classification-floor", "Public", text]


def _ended(child, seconds: float, now, sleep, look=lambda: None) -> bool:
    """Wait for the child, calling `look` meanwhile; False if it still runs after `seconds`."""
    deadline = now() + seconds
    while child.poll() is None:
        look()
        if now() >= deadline:
            return False
        sleep(_POLL_S)
    return True


def _stop(child, now, sleep) -> None:
    """End an `ask`. An interrupt makes it cancel its task first; one that hangs is killed."""
    if child.poll() is not None:
        return
    child.send_signal(signal.SIGINT)
    if not _ended(child, _STOP_WAIT_S, now, sleep):
        child.kill()
        try:
            child.wait(timeout=10)
        except subprocess.TimeoutExpired:
            pass


def _cancel(ctx: Context, task_id: int) -> None:
    try:
        done = ctx.cli("tasks", "cancel", str(task_id))
        said = (done.stdout + done.stderr).strip()
    except (OSError, subprocess.TimeoutExpired) as error:
        said = "`tasks cancel {}` failed: {}".format(task_id, type(error).__name__)
    ctx.say("  " + said)


def _await_end(ctx: Context, last_id: int, task_id: int, now, sleep) -> tuple:
    """(rows after `last_id`, the `task.finalize` payload), once there is one or the time is over."""
    deadline = now() + _FINALIZE_WAIT_S
    while True:
        ctx.look()
        rows = audit.rows_after(ctx.state, last_id)
        end = audit.finalize_of(rows, task_id)
        if end is not None or now() >= deadline:
            return rows, end
        sleep(_POLL_S)


def settled(ctx: Context, now=time.monotonic, sleep=time.sleep) -> bool:
    """Wait until no task can write anything more to L1; False if that cannot be confirmed.

    The daemon stores a completed task's insight after it has written `task.finalize`. Two things
    show that this is over. The audit rows do in most cases (`audit.unsettled`). And the
    very last thing the daemon does with a task is to remove its directory in `artifacts`, unless
    the task saved a file there; that counts only if the directory was seen before, because one
    that could not be made is missing too. Every task the mirror names is looked at, not only the
    last: that one may have been cancelled while it waited for an earlier one to end.
    """
    def left(rows: list) -> list:
        there = ctx.look()
        removed = set() if there is None else ctx.seen - there
        return [task_id for task_id in audit.unsettled(rows) if str(task_id) not in removed]

    rows = audit.rows_after(ctx.state, 0)
    for task_id in left(rows):
        if audit.finalize_of(rows, task_id) is None:
            _cancel(ctx, task_id)  # left over from a run that was cut short, or it did not heed the first
    deadline = now() + _SETTLE_WAIT_S
    while left(rows):
        if now() >= deadline:
            return False
        sleep(_POLL_S)
        rows = audit.rows_after(ctx.state, 0)
    return True


def ask_one(q, ctx: Context, run=subprocess.Popen, now=time.monotonic, sleep=time.sleep) -> dict:
    """Ask one question, wait for its end, keep its audit rows; returns the answer record.

    The record's `state` is that of the task's `task.finalize` row, "parked" if none came until the
    task was cancelled, or "timed_out". A task that was cancelled is given time to end, so that
    what it still does is not taken for the next question's. If the row that then comes is not the
    cancelled one, the task had ended by itself and only its row was late: the state is the row's.
    An interrupt ends the `ask` before it goes on.

    RunError, and no record, if the `ask` itself failed: that says nothing about the model.
    """
    last_id = audit.max_id(ctx.state)
    # Files, not pipes: nobody reads while the child runs, and a full pipe would stall it.
    with tempfile.TemporaryFile() as out, tempfile.TemporaryFile() as err:
        started = now()
        child = run(ask_argv(ctx.program, q.text), env=dict(ctx.env), stdin=subprocess.DEVNULL, stdout=out,
                    stderr=err)
        try:
            in_time = _ended(child, ASK_LIMIT_S, now, sleep, ctx.look)
            if not in_time:
                _stop(child, now, sleep)
        except BaseException:
            _stop(child, now, sleep)
            raise
        seconds = now() - started
        answer, said = (_text(stream) for stream in (out, err))

    submitted = _TASK_ID.search(said)
    if submitted is None:
        # No model was asked, so this is no result.
        raise RunError("{}: `ask` submitted no task (exit status {}): {}".format(
            q.id, child.returncode, said.strip() or "it said nothing"))
    task_id = int(submitted.group(1))
    if not in_time:
        _cancel(ctx, task_id)  # in case `ask` did not get to it
    rows, end = _await_end(ctx, last_id, task_id, now, sleep)
    parked = in_time and end is None
    if parked:
        _cancel(ctx, task_id)
        rows, end = _await_end(ctx, last_id, task_id, now, sleep)
        if child.returncode != 0:
            # It ends with 0 when a task waits for a person, and with 1 when the database is gone.
            raise RunError("{}: `ask` lost track of its task (exit status {}): {}".format(
                q.id, child.returncode, said.strip()))
        # A cancel cannot end a task with any other state, so that state was reached before it.
        parked = end is None or end.get("state") == _CANCELLED
    end = end or {}
    state = "timed_out" if not in_time else "parked" if parked else end.get("state")
    if state == "completed" and child.returncode != 0:
        raise RunError("{}: the task completed, but `ask` lost its answer (exit status {}): {}".format(
            q.id, child.returncode, said.strip()))

    text = "".join(json.dumps(row) + "\n" for row in rows)
    replace_file(ctx.rows / (q.id + ".jsonl"), text.encode("utf-8"), 0o600)
    return {
        "question_id": q.id, "task_id": task_id, "state": state, "answer": answer,
        "exit_code": child.returncode, "seconds": round(seconds, 3),
        # The planner's only: what a tool's worker asks the model, the sifting for one, is not in it.
        "planner_calls": end.get("total_llm_calls"), "dispatch_calls": end.get("total_dispatch_calls"),
        "tool_calls": audit.tool_calls(rows), "failed_tool_calls": audit.failed_tool_calls(rows),
        # How many L1 memories the planner was given; None if no plan was made.
        "l1_rendered": audit.l1_rendered(rows),
        # The sifts and their sorter calls, the failed planner calls, the pages that were not there.
        "usage": audit.usage(rows),
    }


def _text(stream) -> str:
    stream.seek(0)
    return stream.read().decode("utf-8", "replace")
