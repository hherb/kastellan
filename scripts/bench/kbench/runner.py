"""Asking a world's questions through `kastellan-cli ask` and recording what happened.

A run directory holds `run.json`, one record per question in `answers/` and the question's raw
audit rows in `audit/`. It is all `score` needs: it can be scored after the instance is gone.

The commands, what they print and their exit statuses are those of `main.rs`, `ask.rs`, `tasks.rs` and
`memory_l1.rs` in `core/src/bin/kastellan-cli/`; what the daemon does at the end of a task is in
`core/src/scheduler/runner.rs`, and the state a cancelled task ends with in `core/src/scheduler/audit.rs`.
`tests/test_mirrors.py` pins them.
"""
from __future__ import annotations

import hashlib
import json
import os
import re
import signal
import subprocess
import tempfile
import time
from contextlib import contextmanager
from dataclasses import dataclass, field
from pathlib import Path
from typing import Callable, Mapping, Optional, Sequence

from . import audit, guard, instance, lifecycle, live, pg, world
from .procs import replace_file, running

# How many questions of each skill a run of a size asks; None: every one. The skills are asked about
# in this order.
SIZES = {"quick": {"mail": 3, "web": 3}, "all": {"mail": None, "web": None}}
SKILLS = tuple(SIZES["all"])
SPLITS = ("dev", "test", "both")
RUN_FILE = "run.json"
ANSWERS = "answers"
AUDIT = "audit"

ASK_LIMIT_S = 20 * 60  # the fast lane's own ceiling is 15 minutes
_STOP_WAIT_S = 30
_FINALIZE_WAIT_S = 60
_SETTLE_WAIT_S = 120
_POLL_S = 0.2
_CALL_TIMEOUT_S = 60
_LOCK = "run.lock"
_CANCELLED = "cancelled"  # the state in the `task.finalize` row of a task that `tasks cancel` ended
_TASK_ID = re.compile(r"^ask: submitted task ([0-9]+)\b", re.MULTILINE)
# A row of `memory l1 list`: the id, then when it was created. A body may go on over more lines.
_L1_ROW = re.compile(r"^([0-9]+) +[0-9]{4}-[0-9]{2}-[0-9]{2}\b")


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


def skills_of(size: str, skills: Optional[Sequence[str]] = None) -> tuple:
    """The skills a run of this size asks about, in the order of the size: those named, or every one."""
    return tuple(skill for skill in SIZES[size] if skills is None or skill in skills)


def select(questions: list, size: str, split: str, skills: Optional[Sequence[str]] = None) -> list:
    """The questions a run of this size asks: skill by skill, within a skill in the order the world has them.

    `skills` narrows the run to the skills named (`skills_of`); None is every skill of the size.
    """
    chosen = []
    for skill in skills_of(size, skills):
        found = [q for q in questions if q.skill == skill and split in (q.split, "both")
                 and (size != "quick" or q.quick)]
        chosen += found[:SIZES[size][skill]]
    return chosen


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
        child = run([str(ctx.program), "ask", "--classification-floor", "Public", q.text],
                    env=dict(ctx.env), stdin=subprocess.DEVNULL, stdout=out, stderr=err)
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
    }


def _text(stream) -> str:
    stream.seek(0)
    return stream.read().decode("utf-8", "replace")


def _l1(ctx: Context, *args: str) -> str:
    what = " ".join(("memory", "l1") + args)
    try:
        done = ctx.cli("memory", "l1", *args)
    except (OSError, subprocess.TimeoutExpired) as error:
        raise RunError("`{}` failed: {}".format(what, type(error).__name__)) from None
    if done.returncode != 0:
        raise RunError("`{}` failed: {}".format(what, done.stderr.strip() or done.returncode))
    return done.stdout


def empty_l1(ctx: Context) -> None:
    """Remove every L1 memory, so that no question sees what an earlier one left."""
    for _ in range(3):
        head, _, body = _l1(ctx, "list", "--all").partition("\n")
        if head.split() != ["ID", "CREATED_AT", "BODY"]:
            raise RunError("`memory l1 list` has another heading than expected: {!r}".format(head))
        if not body.strip():
            return
        for line in body.split("\n"):
            row = _L1_ROW.match(line)
            if row:
                _l1(ctx, "remove", row.group(1))
    raise RunError("L1 memories are left after removing them three times")


def _sha256_tree(directory: Path) -> dict:
    return {str(path.relative_to(directory)): hashlib.sha256(path.read_bytes()).hexdigest()
            for path in sorted(directory.rglob("*")) if path.is_file()}


def _git(call, env: Mapping[str, str], *args: str) -> Optional[str]:
    try:
        done = call(["git", "--no-optional-locks", "-C", str(lifecycle.REPO)] + list(args),
                    env=pg.clean_env(env), stdin=subprocess.DEVNULL, capture_output=True, text=True,
                    timeout=_CALL_TIMEOUT_S)
    except (OSError, subprocess.TimeoutExpired):
        return None
    return done.stdout.strip() if done.returncode == 0 else None


def _write_json(path: Path, value: dict) -> None:
    replace_file(path, (json.dumps(value, indent=1) + "\n").encode("utf-8"), 0o600)


def read_instance(p: instance.Paths) -> dict:
    """What `up` recorded of the instance that runs."""
    try:
        return json.loads((p.run / lifecycle.INSTANCE_FILE).read_text(encoding="utf-8"))
    except FileNotFoundError:
        raise lifecycle.Refused("no benchmark instance runs; start one with `kbench up`") from None


def run_dirs(runs: Path) -> list:
    """The run directories, oldest first: a name starts with the time the run began."""
    return sorted(path.parent for path in runs.glob("*/" + RUN_FILE))


def new_run_dir(runs: Path, size: str, seed: int, clock=time.time) -> Path:
    stamp = time.strftime("%Y%m%dT%H%M%S", time.gmtime(clock()))
    return runs / "{}-{}-s{}".format(stamp, size, seed)


def resumable(runs: Path, world_key: str, size: str, split: str, skills: Optional[Sequence[str]] = None) -> Path:
    """The newest run of the same world, size, split and skills, so that a run of one skill alone stays
    within reach after a run of another. A run from before skills were named asked about what it demanded."""
    wanted = list(skills_of(size, skills))
    for run_dir in reversed(run_dirs(runs)):
        try:
            found = json.loads((run_dir / RUN_FILE).read_text(encoding="utf-8"))
        except ValueError:
            continue
        asked = found.get("skills", list(found.get("demanded") or wanted))
        if [found.get(name) for name in ("world_key", "size", "split")] + [asked] == [world_key, size, split, wanted]:
            return run_dir
    raise lifecycle.Refused("there is no run of world {}, size {}, split {} and skills {} to resume in {}".format(
        world_key, size, split, ", ".join(wanted), runs))


def _questions_sha256(world_dir: Path) -> str:
    """The digest of the questions and keys, by which `score` knows that they are still the same."""
    return json.loads((world_dir / world.MANIFEST).read_text(encoding="utf-8"))["sha256"][world.QUESTIONS]


def _describe(p: instance.Paths, found: dict, world_dir: Path, run_dir: Path, size: str, split: str,
              skills: tuple, questions: list, marker: Optional[str], call, env: Mapping[str, str], clock) -> dict:
    """The contents of `run.json`."""
    demanded = {}
    for q in questions:
        demanded[q.skill] = demanded.get(q.skill, 0) + 1
    changes = _git(call, env, "status", "--porcelain")
    return {
        "run_id": run_dir.name, "world_key": found["world_key"], "world_dir": str(world_dir),
        "marker_at_start": marker, "questions_sha256": _questions_sha256(world_dir), "size": size, "split": split,
        "skills": list(skills), "demanded": demanded, "questions": [q.id for q in questions],
        "model": found["model"], "settings": lifecycle.shown_settings(found["settings"]),
        "live_mode": found["live_mode"], "live_was_active": found["live_was_active"],
        "tap": bool(found.get("tap")),  # it adds to each model call's time
        "commit": _git(call, env, "rev-parse", "HEAD"),
        "dirty": None if changes is None else bool(changes),
        "binaries_sha256": found["binaries_sha256"], "prompts_sha256": _sha256_tree(p.prompts),
        "started": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime(clock())),
    }


def _check_same(before: dict, now: dict) -> None:
    """Refuse to continue a run with anything that decides its answers or its times changed."""
    # What a run from before there was a tap, or before the questions' digest was kept, does not say.
    # One from before the skills were named asked about every skill it demanded questions of.
    before = dict({"tap": False, "questions_sha256": now["questions_sha256"],
                   "skills": list(before.get("demanded") or now["skills"])}, **before)
    differences = []
    for name in ("model", "live_mode", "live_was_active", "tap", "questions_sha256", "skills"):
        if before.get(name) != now[name]:
            differences.append("{} was {}, now it is {}".format(name, before.get(name), now[name]))
    # Only the names: a setting that is masked shows no difference in any case.
    for name, what in (("settings", "settings"), ("binaries_sha256", "binaries"),
                       ("prompts_sha256", "prompt files")):
        old, new = before.get(name) or {}, now[name]
        changed = sorted(f for f in set(old) | set(new) if old.get(f) != new.get(f))
        if changed:
            differences.append("these {} differ: {}".format(what, ", ".join(changed)))
    if differences:
        raise lifecycle.Refused("cannot resume {}: {}. Start a new run without --resume.".format(
            before.get("run_id"), "; ".join(differences)))


@contextmanager
def _alone(p: instance.Paths):
    """One run at a time: two would empty each other's L1 and mix their audit rows."""
    try:
        handle = guard.take_lock(p.run / _LOCK)
    except BlockingIOError:
        raise lifecycle.Refused("another kbench run is asking questions") from None
    try:
        yield
    finally:
        os.close(handle)


def _chosen(world_dir: Path, size: str, split: str, skills: Optional[Sequence[str]]) -> list:
    """The questions to ask; Refused if the world has fewer than the size needs of a skill asked about."""
    asked = skills_of(size, skills)
    if not asked:
        raise lifecycle.Refused("size {} has no skill among: {}".format(size, ", ".join(skills or ())))
    questions = select(world.load_questions(world_dir), size, split, asked)
    for skill in asked:
        count = SIZES[size][skill]
        have = sum(q.skill == skill for q in questions)
        if have < (count or 1):
            raise lifecycle.Refused("size {} needs {} {} questions; split {} of this world has {}".format(
                size, count or "some", skill, split, have))
    return questions


def check_ready(p: instance.Paths, world_dir: Path, size: str, split: str, env: Mapping[str, str],
                skills: Optional[Sequence[str]] = None) -> None:
    """Raise what `run` would refuse for, as far as it shows before there is an instance."""
    instance.assert_isolated(p, env)
    instance.runs_dir(env)
    _chosen(world_dir, size, split, skills)
    with _alone(p):
        pass


# The servers behind the skills: pidfile, two names for a message, log. With one gone, every call fails.
_SERVERS = (("serve", "mail server", "the mail server", "localmail.log"),
            ("web", "web server", "the world's web server", "web.log"))


def _checked_marker(p: instance.Paths, found: dict, call, env: Mapping[str, str]) -> str:
    """The instance's marker, once it is certain that this is still the instance `up` recorded."""
    pid = running(p, "daemon")
    if pid is None:
        raise RunError("the benchmark's daemon does not run; see {}".format(p.logs / "daemon.log"))
    if pid != found["pids"]["daemon"]:
        raise RunError("another daemon runs now (pid {}, not {})".format(pid, found["pids"]["daemon"]))
    if found.get("tap") and running(p, "tap") is None:
        raise RunError("the recording proxy does not run; see {}".format(p.logs / "tap.log"))
    for name, kind, what, log in _SERVERS:
        recorded, pid = found["pids"].get(name), running(p, name)
        if recorded is not None and pid != recorded:  # None: an instance file from before `up` recorded it
            raise RunError("{} does not run; see {}".format(what, p.logs / log) if pid is None else
                           "another {} runs now (pid {}, not {})".format(kind, pid, recorded))
    marker = instance.marker(p, call, env)
    if marker != found["world_key"]:
        raise RunError("the instance holds the world {}, not {}".format(marker, found["world_key"]))
    return marker


def _note_live(run_dir: Path, call) -> None:
    """Record whether the live core runs at the end of a run that was to have the machine to itself.

    The timer may have started it, or a person. Once it was seen running, a later look changes nothing.
    """
    described = json.loads((run_dir / RUN_FILE).read_text(encoding="utf-8"))
    if described["live_mode"] != "stop-live" and described["live_was_active"] is not False:
        return
    if described.get("live_at_end") is not True:
        try:
            described["live_at_end"] = live.active(call)
        except (OSError, live.LiveError):
            described["live_at_end"] = None
        _write_json(run_dir / RUN_FILE, described)


def run(p: instance.Paths, world_dir: Path, run_dir: Path, size: str, split: str, resume: bool, *,
        skills: Optional[Sequence[str]] = None, env: Mapping[str, str] = os.environ, call=subprocess.run,
        popen=subprocess.Popen, now=time.monotonic, sleep=time.sleep, clock=time.time, say=print) -> int:
    """Ask the questions into `run_dir`; returns 0 when each has a record.

    `skills` names the skills to ask about; None is every skill of the size. With `resume`, `run_dir` is
    an earlier run of the same skills and the questions that have a record are skipped.
    """
    instance.assert_isolated(p, env)
    say = guard.quiet(say)  # a closed terminal costs the lines, not the run
    found = read_instance(p)
    if found["world_key"] != world_dir.name:
        raise lifecycle.Refused("the instance holds the world {}, not {}".format(
            found["world_key"], world_dir.name))
    questions = _chosen(world_dir, size, split, skills)

    with guard.interrupts(), _alone(p):
        marker = _checked_marker(p, found, call, env)
        described = _describe(p, found, world_dir, run_dir, size, split, skills_of(size, skills), questions,
                              marker, call, env, clock)
        if resume:
            _check_same(json.loads((run_dir / RUN_FILE).read_text(encoding="utf-8")), described)
        else:
            run_dir.mkdir(parents=True, mode=0o700)
            _write_json(run_dir / RUN_FILE, described)
        for name in (ANSWERS, AUDIT):
            (run_dir / name).mkdir(exist_ok=True)

        ctx = Context(p.bin / "kastellan-cli", instance.cli_env(p, env), p.state, p.artifacts,
                      run_dir / AUDIT, call, say)
        try:
            for number, q in enumerate(questions, 1):
                record_file = run_dir / ANSWERS / (q.id + ".json")
                title = "{}/{} {}: ".format(number, len(questions), q.id)
                if record_file.exists():
                    say(title + "has a record; skipped")
                    continue
                marker = _checked_marker(p, found, call, env)
                confirmed = settled(ctx, now, sleep)
                empty_l1(ctx)
                record = ask_one(q, ctx, popen, now, sleep)
                try:  # Also after an answer: a model can answer without the server that went away.
                    _checked_marker(p, found, call, env)
                except RunError as error:
                    # Not the model's failure. Without a record, --resume asks the question again.
                    raise RunError("the instance failed while {} was asked, so it has no record: {}".format(
                        q.id, error)) from None
                record.update(marker=marker, l1_cleanup_confirmed=confirmed)
                _write_json(record_file, record)
                say(title + "{state}, {seconds:.0f} s".format(**record))
        finally:
            _note_live(run_dir, call)
    return 0
