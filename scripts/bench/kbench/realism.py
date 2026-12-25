"""`kbench realism`: the questions of a private file, asked of the live agent as it is deployed.

Every other command asks a second instance about a generated world, and that is what is scored. A
generated world is cleaner than real mail, so a rising score could be a rise on the generator's
habits alone. The check against that (spec §9) is a handful of questions about the operator's real
mail, asked of the live agent with the model it is deployed with, and graded by hand: if the score
rises while these do not get better, the benchmark has drifted from what it stands for.

This is the one command that reaches the live agent, so it is kept narrow:

- it asks the way a person does, with the installed `kastellan-cli ask`, and does nothing else to the
  live agent: no setting is changed, nothing is stopped, started or read;
- the child is given the five variables of `ENV` and no other, so that nothing of the benchmark
  (`KASTELLAN_*`, `KBENCH_*`) can point the live program at the benchmark's data or the other way;
- it refuses while a benchmark instance is up, which would share the model and the machine, and it
  holds the lock of `up` and `down` while it asks, so that neither can start beside it;
- the questions are in a file that only the operator can read and that is in no repository; they
  and the answers go to one directory of mode 0700 and are never printed. No points are given.

Each question is a task of the live agent like any other the operator asks: it is in its audit log,
and what the agent learns from it stays in its memory.

The floor is given as `Public`, as in the trials these questions come from, so that the same question
is asked under the same rules every time. That has a price here, where the questions are about real
mail. `ask` without the flag reads the question for words such as `patient` or `password` and sets a
higher floor itself; with the flag it does not, and the daemon then lets a step be classified below
what those words ask for. `ask` says so in a warning (`submission_payload` in ask.rs), which main.rs
writes to the standard error at the level that is shown when `RUST_LOG` is not set, and the child is
not given it. A question it was said of is marked in both files and in what is printed, without the
class and without the words that were found.

A question is one argument of the `ask` that is started for it, as it is when a person types it. So
while that `ask` runs, every user of the machine can read the question in the process list (`ps`).
That is how `kastellan-cli ask` is given a question, and nothing here can change it.

The words of the command are `asking.ask_argv`'s; where the program is installed is `live`'s.
"""
from __future__ import annotations

import json
import os
import stat
import subprocess
import tempfile
import time
from pathlib import Path
from typing import Mapping, Sequence

from . import guard, lifecycle, live
from .asking import ASK_LIMIT_S, _CALL_TIMEOUT_S, _TASK_ID, _ended, _stop, _text, ask_argv
from .procs import replace_file

# All the installed program is given: who the user is, where programs are, and how to reach the user's
# service manager. A variable that is not set is left out.
ENV = ("HOME", "USER", "PATH", "XDG_RUNTIME_DIR", "DBUS_SESSION_BUS_ADDRESS")
# Beside the live daemon's own program, where `kastellan-cli install` puts both.
_CLI = live._PROGRAM + "-cli"
ANSWERS = "answers.md"
RECORD = "realism.json"
# In the warning of `ask` that the floor it was given is below the one the question's wording asks for.
_FLOOR_HELD = "suppressed an elevation the keyword classifier would have made"


def questions(path: Path) -> list:
    """The questions of a file: its lines that are not blank and do not begin with `#`.

    `lifecycle.Refused` for no file, for one without a question, for one that anybody but its
    owner can read (the questions are about the operator's own mail), and for a question that
    begins with `--`: `kastellan-cli ask` reads such a word as a flag (ask.rs), so it would end with
    an error and ask nothing. That refusal names the line and not its words.
    """
    path = Path(path)
    try:
        mode = os.stat(str(path)).st_mode
        # `utf-8-sig` drops a byte order mark, which would hide the `#` of a comment in the first line
        # and have that comment asked of the live agent.
        text = path.read_text(encoding="utf-8-sig")
    except FileNotFoundError:
        raise lifecycle.Refused("there is no {}; write the questions into it, one a line".format(path)) from None
    except (OSError, UnicodeDecodeError) as error:
        raise lifecycle.Refused("{} cannot be read: {}".format(path, error)) from None
    if stat.S_IMODE(mode) & 0o077:
        raise lifecycle.Refused("{} can be read by others; the questions are private: chmod 600 it".format(path))
    found = []
    for number, line in enumerate(text.splitlines(), 1):
        line = line.strip()
        if not line or line.startswith("#"):
            continue
        if line.startswith("--"):
            raise lifecycle.Refused("line {} of {} begins with `--`, which `kastellan-cli ask` reads as a flag; "
                                    "word the question another way".format(number, path))
        found.append(line)
    if not found:
        raise lifecycle.Refused("{} holds no question".format(path))
    return found


def _program(env: Mapping[str, str]) -> Path:
    home = env.get("HOME") or ""
    if not os.path.isabs(home):
        raise lifecycle.Refused("HOME is not set to an absolute path, so the installed program is unknown")
    program = Path(home) / _CLI
    if not program.is_file():
        raise lifecycle.Refused("there is no {}: the live agent is not installed for this user".format(program))
    return program


def _cancel(program: Path, env: dict, task_id: int, call, say) -> None:
    """Cancel the task of an `ask` that did not end in time, as `asking.ask_one` does.

    An interrupt makes `ask` cancel its task itself, but one that hangs is killed and cancels
    nothing: its task would go on in the live agent beside the next question. Only a failure is
    said, and with the task's number alone.
    """
    try:
        done = call([str(program), "tasks", "cancel", str(task_id)], env=env, stdin=subprocess.DEVNULL,
                    capture_output=True, encoding="utf-8", errors="replace", timeout=_CALL_TIMEOUT_S)
    except (OSError, subprocess.TimeoutExpired) as error:
        say("  `tasks cancel {}` failed: {}".format(task_id, type(error).__name__))
        return
    if done.returncode != 0:
        say("  `tasks cancel {}` ended with exit status {}".format(task_id, done.returncode))


def _ask(program: Path, env: dict, question: str, popen, now, sleep, call, say) -> tuple:
    """Ask one question; (what goes into the record, the answer). An interrupt ends the child first."""
    # Files, not pipes: nobody reads while the child runs, and a full pipe would stall it.
    with tempfile.TemporaryFile() as out, tempfile.TemporaryFile() as err:
        started = now()
        child = popen(ask_argv(program, question), env=env, stdin=subprocess.DEVNULL, stdout=out, stderr=err)
        try:
            in_time = _ended(child, ASK_LIMIT_S, now, sleep)
            if not in_time:
                _stop(child, now, sleep)  # an interrupt, on which `ask` cancels its task
        except BaseException:
            _stop(child, now, sleep)
            raise
        seconds = now() - started
        answer, said = _text(out), _text(err)
    submitted = _TASK_ID.search(said)
    if submitted and not in_time:
        _cancel(program, env, int(submitted.group(1)), call, say)  # in case `ask` did not get to it
    return {"seconds": round(seconds, 1), "exit_code": child.returncode, "timed_out": not in_time,
            # By which the operator finds the task in the live agent's own records.
            "task_id": int(submitted.group(1)) if submitted else None, "answer_chars": len(answer),
            # The floor that was given kept `ask` from setting the higher one it read from the question.
            "floor_held": _FLOOR_HELD in said}, answer


def _page(name: str, asked: list) -> str:
    """`answers.md`: each question with its answer and an empty line for the grade. `asked` holds
    (question, record, answer)."""
    out = ["# kbench realism {}".format(name), "",
           "Asked of the live agent as deployed. Private: the questions and the answers are the operator's "
           "own. No points are given here; grade each answer by hand.", ""]
    for question, record, answer in asked:
        out += ["## {}".format(record["number"]), "", "Question: " + question, "",
                "- seconds: {}".format(record["seconds"]),
                "- exit status: {}{}".format(record["exit_code"], " (ended after the limit)" if record["timed_out"]
                                             else ""),
                "- task: {}".format(record["task_id"] if record["task_id"] is not None else "none was submitted")]
        if record["floor_held"]:
            out += ["- floor: Public, below what the wording of the question asks for"]
        out += ["", "Answer:", ""]
        # Indented, so that whatever marks the answer holds stay text.
        out += ["    " + line for line in answer.splitlines()] or ["    (none)"]
        out += ["", "Grade:", ""]
    return "\n".join(out) + "\n"


def run(p, asked_for: Sequence[str], out: Path, *, env: Mapping[str, str] = os.environ, call=subprocess.run,
        popen=subprocess.Popen, now=time.monotonic, sleep=time.sleep, clock=time.time, say=print) -> int:
    """Ask each question of the live agent and keep the answers in `out`; 0 if every `ask` ended with 0.

    `p` is the benchmark's layout, used only to see that no instance of it is up and to keep one from
    coming up meanwhile: the lock of `up` and `down` is held until the last question is answered. An
    `up` that is still at work holds that lock, so it is refused here although `is_up` is not yet
    true. Both files are written again after every question, so an interrupt keeps what was asked.
    Nothing that is said holds a question or an answer.
    """
    with lifecycle.alone(p):
        return _run(p, asked_for, out, env, call, popen, now, sleep, clock, say)


def _run(p, asked_for: Sequence[str], out: Path, env, call, popen, now, sleep, clock, say) -> int:
    """`run`, under the lock."""
    if lifecycle.is_up(p):
        raise lifecycle.Refused("a benchmark instance is up; `kbench down` first: it would share the model and "
                                "the machine with the live agent, which is to be asked as deployed")
    try:
        runs = live.active(call)
    except (OSError, live.LiveError) as error:
        raise lifecycle.Refused("{}; realism asks the live agent, which must run".format(error)) from None
    if not runs:
        raise lifecycle.Refused("the live core does not run; realism asks the live agent as deployed")
    program = _program(env)
    child_env = {name: env[name] for name in ENV if name in env}
    out = Path(out)
    out.mkdir(parents=True, mode=0o700)
    say = guard.quiet(say)
    described = {"realism_id": out.name, "started": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime(clock())),
                 "questions": len(asked_for), "asked": []}
    asked = []
    with guard.interrupts():
        for number, question in enumerate(asked_for, 1):
            record, answer = _ask(program, child_env, question, popen, now, sleep, call, say)
            record = dict({"number": number}, **record)
            asked.append((question, record, answer))
            described["asked"].append(record)
            replace_file(out / ANSWERS, _page(out.name, asked).encode("utf-8"), 0o600)
            replace_file(out / RECORD, (json.dumps(described, indent=1) + "\n").encode("utf-8"), 0o600)
            say("{}/{}: {:.0f} s, exit status {}{}{}".format(
                number, len(asked_for), record["seconds"], record["exit_code"],
                ", ended after the limit" if record["timed_out"] else "",
                ", the floor was held below what its wording asks for" if record["floor_held"] else ""))
    return 0 if all(record["exit_code"] == 0 for record in described["asked"]) else 1
