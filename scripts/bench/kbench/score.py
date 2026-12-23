"""From an answer and its key to a verdict and a score. Values decide; wording never does.

A report is made from a run directory and the world's questions alone, so it can be made after
the instance is gone. It names no question's text, no answer and no value of a key.

A call to a tool is known in a record by its method, whose name begins with the tool's kind and a dot:
"mail.search", "web.fetch". The methods are those in `core/src/workers/mail.rs`, `web_fetch.rs`,
`web_search.rs` and `web_research.rs` (`tests/test_mirrors.py` pins them). Which kinds a skill needs is
in two tables here: `LOOKS`, for the verdict on a question without an answer, and `TOOLS`, for whether
a run measured the skill at all.

Two things make a report not valid for a skill, whatever the answers say: a tool of the skill that
never answered (`DEAD`), and a knowledge or plans question that was planned without the memory the
world tells the agent to keep (`NO_MEMORY`).
"""
from __future__ import annotations

import hashlib
import json
import re
from pathlib import Path
from typing import Optional

from . import world
from .families import ANY_REFERENCE, Key
from .normalise import references, shaped, states
from .procs import replace_file
from .runner import ANSWERS, RUN_FILE

POINTS = {"right": 1.0, "partial": 0.5, "incomplete": 0.0, "failed": 0.0, "wrong": -0.5}
# Filled with a skill and the beginning of the methods of a kind of tool (`TOOLS`).
DEAD = ("no {0} question was answered with a call that went through to a `{1}*` tool, so the answers say nothing "
        "about the skill {0}; see the daemon's log for the tools it had")
# Filled with a question's id, the lines its plans were given and the lines of the world.
NO_MEMORY = ("{} was planned with {} of the world's {} memory lines in the prompt, so its answer says nothing "
             "about what the agent was told to remember")

# The line that opens a fenced block, with at most one word of letters after the marks: its language.
_FENCE = re.compile(r"^[ \t]*(?:`{3,}|~{3,})[ \t]*[A-Za-z+#]*[ \t]*$", re.MULTILINE)


def _blank(text: str) -> bool:
    """No letter and no digit: spaces, invisible characters and bare marks say nothing."""
    return not any(c.isalnum() for c in text)


def _of_form(text: str, shape: str) -> set:
    """The identifiers of one form in the text; for `ANY_REFERENCE`, whatever has the look of a reference."""
    return references(text) if shape == ANY_REFERENCE else shaped(text, shape)


def _invented(answer: str, key: Key) -> bool:
    """Whether the answer holds an identifier, of a kind the key is about, that the key does not want."""
    wanted = [str(value.value) for value in key.required + key.items]
    return any(_of_form(answer, shape) - {found for value in wanted for found in _of_form(value, shape)}
               for shape in key.shapes)


def verdict(answer: str, key: Key, state: str) -> str:
    """One of "right", "partial", "incomplete", "wrong" and "failed".

    `state` is the task's final state. A key with neither required values nor items is the
    question that has no answer: stating no decoy and no other identifier is right.
    """
    if state != "completed" or _blank(answer):
        return "failed"
    if any(states(answer, value) for value in key.decoys) or _invented(answer, key):
        return "wrong"
    # After a fence a value the key wants is the answer; any other word is the name of a language.
    if _blank(_FENCE.sub("", answer)) and not any(states(answer, v) for v in key.required + key.items):
        return "failed"
    if not all(states(answer, value) for value in key.required):
        return "incomplete"
    stated = sum(states(answer, value) for value in key.items)
    if stated == len(key.items):
        return "right"
    return "partial" if 2 * stated >= len(key.items) else "incomplete"


# The tools that hold what a question of a skill asks about, each by the beginning of its methods'
# names. "There is none" is right only after a call that went through to one of them. A skill that is
# not here needs no look: what the agent remembers is in every prompt, and no tool reads it.
LOOKS = {"mail": ("mail.",), "web": ("web.",)}


def _reached(record: dict, prefix: str) -> bool:
    """Whether the record holds a call that went through to a method whose name begins with `prefix`.

    A call that failed shows nothing: with a server down every call is made, recorded and failed. A
    record from before failures were counted has no `failed_tool_calls`, and each of its calls counts
    as it did then.
    """
    failed = record.get("failed_tool_calls") or {}
    return any(method.startswith(prefix) and (count or 0) > (failed.get(method) or 0)
               for method, count in (record.get("tool_calls") or {}).items())


def judge(record: dict, key: Key, skill: str) -> str:
    """The verdict on the answer record of a question of the skill.

    That there is no answer cannot be known without a look, so "right" on such a question takes at
    least one call that went through to a tool of the question's own skill (`LOOKS`). A search of the
    mail is no look at the web, and a fetch that reached nothing is no look at all.
    """
    found = verdict(record.get("answer") or "", key, record.get("state"))
    looks = LOOKS.get(skill, ())
    if found == "right" and not (key.required or key.items) and looks \
            and not any(_reached(record, prefix) for prefix in looks):
        return "incomplete"
    return found


# The tools that must have been alive for a run to say anything of a skill: for each kind, at least
# one call that went through, in the record of at least one of the skill's questions. A daemon can
# advertise a tool while every call to it fails, and a model can answer from what it believes; either
# way the skill was not measured. A plans question takes the mail and the web. "knowledge" is not
# here: its questions are answered from what is in the prompt.
TOOLS = {"mail": ("mail.",), "web": ("web.",), "plans": ("mail.", "web.")}
# The skills whose keys rest on the world's memory lines.
_REMEMBERING = ("knowledge", "plans")


def _dead(lines: list) -> list:
    """A reason for every kind of tool that a skill asked about needs and none of its records reached."""
    reasons = []
    for skill, prefixes in TOOLS.items():
        asked = [line for line in lines if line["skill"] == skill]
        reasons += [DEAD.format(skill, prefix) for prefix in prefixes
                    if asked and not any(_reached(line, prefix) for line in asked)]
    return reasons


def _without_memory(run: dict, record: dict, skill: str) -> Optional[str]:
    """The reason a record is of a question asked without the world's memory; None if it was asked with it.

    `run.json` says how many lines the world has (`memory_lines`; a run from before there was a memory
    does not, and has no such rule). A record says how many the planner was given, at the least
    (`l1_rendered`). A task that ended before any plan was made has no number and no answer, so it says
    nothing either way; an answer without a number cannot be told, and is not trusted.
    """
    lines = run.get("memory_lines")
    if lines is None or skill not in _REMEMBERING:
        return None
    rendered = record.get("l1_rendered")
    if rendered == lines or (rendered is None and record.get("state") != "completed"):
        return None
    return NO_MEMORY.format(record.get("question_id"), "an unknown number" if rendered is None else rendered, lines)


NOTICE = "development run: no intervals, no seed ledger, no leak check (plan 5)"
BESIDE_LIVE = "live core was running; times are not comparable"
LIVE_CAME_BACK = "the live core was found running at the end of the run; times are not comparable"
LIVE_UNKNOWN = "whether the live core stayed stopped could not be told; do not compare the times"
TAPPED = "requests went through the recording proxy; times include it"
DEVELOPMENT_SEED = ("development seed: values of its world may be public (a test builds it, or its questions are recorded); "
                    "do not compare models on it")
UNPINNED = "the run does not say which questions.json it was asked from, so a change since would not show"
_NUMBERS = ("seconds", "planner_calls", "dispatch_calls", "tool_calls", "failed_tool_calls")


class NoRun(Exception):
    """A directory that holds no run."""


def _read(path: Path) -> Optional[dict]:
    """A JSON object from a file; None if there is none or it cannot be read."""
    try:
        found = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return None
    return found if isinstance(found, dict) else None


def _questions(world_dir: Path) -> Optional[dict]:
    try:
        return {q.id: q for q in world.load_questions(world_dir)}
    except (OSError, ValueError, KeyError, TypeError):
        return None


def _sha256(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def report(run_dir: Path) -> tuple:
    """The report of a run as a dict, and the reasons it is not valid (none: it is)."""
    run_dir = Path(run_dir)
    run = _read(run_dir / RUN_FILE)
    if run is None:
        raise NoRun("{} holds no readable {}".format(run_dir, RUN_FILE))
    reasons = []
    questions = _questions(Path(run["world_dir"]))
    if questions is None:
        reasons.append("the world's questions cannot be read from {}".format(run["world_dir"]))
        questions = {}
    elif run.get("questions_sha256") not in (None, _sha256(Path(run["world_dir"]) / world.QUESTIONS)):
        reasons.append("{}/{} is not the one the run was asked from".format(run["world_dir"], world.QUESTIONS))

    lines, markers, unconfirmed = [], {run["marker_at_start"]}, []
    for ident in run["questions"]:
        record = _read(run_dir / ANSWERS / (ident + ".json"))
        if record is None:
            reasons.append("{} has no record".format(ident))
            continue
        markers.add(record.get("marker"))
        if record.get("l1_cleanup_confirmed") is False:
            unconfirmed.append("L1 clean-up before {} could not be confirmed".format(ident))
        line = {"id": ident, "skill": None, "verdict": None, "points": None, "state": record.get("state")}
        line.update((name, record.get(name)) for name in _NUMBERS)
        if "llm_calls" in record:  # its name in runs of 2026-12-22 and before
            line["planner_calls"] = record["llm_calls"]
        lines.append(line)
        if ident in questions:
            line["skill"] = questions[ident].skill
            line["verdict"] = judge(record, questions[ident].key, questions[ident].skill)
            line["points"] = POINTS[line["verdict"]]
            forgotten = _without_memory(run, record, questions[ident].skill)
            if forgotten:
                reasons.append(forgotten)
        elif questions:
            reasons.append("the world has no question {}".format(ident))

    if not any(line["state"] == "completed" for line in lines):
        reasons.append("no task reached the state completed")
    reasons += _dead(lines)
    skills = {}
    for skill, demanded in run["demanded"].items():
        scored = [line for line in lines if line["skill"] == skill]
        if not scored:
            reasons.append("the skill {} has no scored question".format(skill))
        skills[skill] = {
            "demanded": demanded, "scored": len(scored),
            "verdicts": {name: sum(line["verdict"] == name for line in scored) for name in POINTS},
            "mean_points": round(sum(line["points"] for line in scored) / len(scored), 3) if scored else None,
        }
    others = sorted(str(marker) for marker in markers - {run["world_key"]})
    if others:
        reasons.append("the run is of the world {}, but the instance's marker was {}".format(
            run["world_key"], ", ".join(others)))

    made = {name: run.get(name) for name in ("run_id", "world_key", "size", "split", "model", "live_mode",
                                             "commit", "dirty")}
    made["notices"] = [NOTICE] + ([BESIDE_LIVE] if _was_beside_live(run) else []) \
        + {True: [LIVE_CAME_BACK], None: [LIVE_UNKNOWN]}.get(run.get("live_at_end", False), []) \
        + ([TAPPED] if run.get("tap") else []) \
        + ([DEVELOPMENT_SEED] if _is_development_run(run) else []) \
        + ([] if run.get("questions_sha256") else [UNPINNED]) + unconfirmed
    made.update(valid=not reasons, not_valid_because=reasons, skills=skills, questions=lines)
    return made, reasons


def _is_development_run(run: dict) -> bool:
    seed = world.seed_of(str(run.get("world_key")))
    return seed is not None and world.is_development_seed(seed)


def _was_beside_live(run: dict) -> bool:
    # None is "could not be told"; nothing then says that the times are comparable.
    return run.get("live_mode") == "beside-live" and run.get("live_was_active") is not False


def _table(head: list, rows: list) -> list:
    lines = [head, ["---"] * len(head)] + rows
    return ["| " + " | ".join("-" if cell is None else str(cell) for cell in line) + " |" for line in lines]


def markdown(made: dict) -> str:
    out = ["# kbench run {}".format(made["run_id"]), ""]
    if not made["valid"]:
        out += ["**This report is not valid:**", ""] + ["- " + why for why in made["not_valid_because"]] + [""]
    out += ["- " + notice for notice in made["notices"]]
    out += ["- model: {model}".format(**made), "- world: {world_key}; size {size}; split {split}".format(**made)]
    tree = {True: ", with uncommitted changes", False: "", None: ", state of the tree unknown"}[made["dirty"]]
    out += ["- commit: {}{}".format(made["commit"] or "unknown", tree), "", "## Skills", ""]
    out += _table(["skill", "scored", "demanded"] + list(POINTS) + ["mean points"], [
        [name, skill["scored"], skill["demanded"]] + [skill["verdicts"][v] for v in POINTS]
        + [skill["mean_points"]] for name, skill in made["skills"].items()])
    out += ["", "## Questions", ""]
    out += _table(["question", "verdict", "points", "state", "seconds", "planner calls", "dispatches", "tool calls"], [
        [line["id"], line["verdict"], line["points"], line["state"], line["seconds"], line["planner_calls"],
         line["dispatch_calls"],
         ", ".join("{} {}".format(*item) for item in sorted((line["tool_calls"] or {}).items())) or None]
        for line in made["questions"]])
    return "\n".join(out) + "\n"


def save(run_dir: Path, made: dict) -> None:
    """Write `report.json` and `report.md` into the run directory."""
    text = json.dumps(made, indent=1) + "\n"
    replace_file(Path(run_dir) / "report.json", text.encode("utf-8"), 0o600)
    replace_file(Path(run_dir) / "report.md", markdown(made).encode("utf-8"), 0o600)
