"""From an answer and its key to a verdict and a score. Values decide; wording never does.

A report is made from a run directory and the world's questions alone, so it can be made after
the instance is gone. It names no question's text, no answer and no value of a key.
"""
from __future__ import annotations

import json
from pathlib import Path
from typing import Optional

from . import world
from .families import Key
from .normalise import states
from .procs import replace_file
from .runner import ANSWERS, RUN_FILE

POINTS = {"right": 1.0, "partial": 0.5, "incomplete": 0.0, "failed": 0.0, "wrong": -0.5}


def verdict(answer: str, key: Key, state: str) -> str:
    """One of "right", "partial", "incomplete", "wrong" and "failed".

    `state` is the task's final state. A key with neither required values nor items is the
    question that has no answer: stating no decoy is right.
    """
    # Blank is no letter and no digit: spaces, invisible characters and bare marks say nothing.
    if state != "completed" or not any(c.isalnum() for c in answer):
        return "failed"
    if any(states(answer, value) for value in key.decoys):
        return "wrong"
    if not all(states(answer, value) for value in key.required):
        return "incomplete"
    stated = sum(states(answer, value) for value in key.items)
    if stated == len(key.items):
        return "right"
    return "partial" if 2 * stated >= len(key.items) else "incomplete"


NOTICE = "development run: no intervals, no seed ledger, no leak check (plan 5)"
BESIDE_LIVE = "live core was running; times are not comparable"
TAPPED = "requests went through the recording proxy; times include it"
_NUMBERS = ("seconds", "llm_calls", "dispatch_calls", "tool_calls")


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
        lines.append(line)
        if ident in questions:
            line["skill"] = questions[ident].skill
            line["verdict"] = verdict(record.get("answer") or "", questions[ident].key, line["state"])
            line["points"] = POINTS[line["verdict"]]
        elif questions:
            reasons.append("the world has no question {}".format(ident))

    if not any(line["state"] == "completed" for line in lines):
        reasons.append("no task reached the state completed")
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
        + ([TAPPED] if run.get("tap") else []) + unconfirmed
    made.update(valid=not reasons, not_valid_because=reasons, skills=skills, questions=lines)
    return made, reasons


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
    out += _table(["question", "verdict", "points", "state", "seconds", "model calls", "dispatches", "tool calls"], [
        [line["id"], line["verdict"], line["points"], line["state"], line["seconds"], line["llm_calls"],
         line["dispatch_calls"],
         ", ".join("{} {}".format(*item) for item in sorted((line["tool_calls"] or {}).items())) or None]
        for line in made["questions"]])
    return "\n".join(out) + "\n"


def save(run_dir: Path, made: dict) -> None:
    """Write `report.json` and `report.md` into the run directory."""
    text = json.dumps(made, indent=1) + "\n"
    replace_file(Path(run_dir) / "report.json", text.encode("utf-8"), 0o600)
    replace_file(Path(run_dir) / "report.md", markdown(made).encode("utf-8"), 0o600)
