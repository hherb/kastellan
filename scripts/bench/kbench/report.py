"""The report of a run: its records judged, counted per skill, and written down.

A report is made from a run directory and the world's questions alone, so it can be made after
the instance is gone. It names no question's text, no answer and no value of a key.

The verdict on one record and the rules that make a run not valid are in `score`.
"""
from __future__ import annotations

import hashlib
import json
from pathlib import Path
from typing import Optional

from . import audit, world
from .procs import replace_file
from .runner import ANSWERS, AUDIT, RUN_FILE
from .score import POINTS, _dead, judge, without_memory

NOTICE = "development run: no intervals, no seed ledger, no leak check (plan 5)"
BESIDE_LIVE = "live core was running; times are not comparable"
LIVE_CAME_BACK = "the live core was found running at the end of the run; times are not comparable"
LIVE_UNKNOWN = "whether the live core stayed stopped could not be told; do not compare the times"
TAPPED = "requests went through the recording proxy; times include it"
DEVELOPMENT_SEED = ("development seed: values of its world may be public (a test builds it, or its questions are recorded); "
                    "do not compare models on it")
UNPINNED = "the run does not say which questions.json it was asked from, so a change since would not show"
_NUMBERS = ("seconds", "planner_calls", "dispatch_calls", "tool_calls", "failed_tool_calls", "usage")


class NoRun(Exception):
    """A directory that holds no run."""


def _read(path: Path) -> Optional[dict]:
    """A JSON object from a file; None if there is none or it cannot be read."""
    try:
        found = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return None
    return found if isinstance(found, dict) else None


def _usage_from_rows(rows_file: Path) -> Optional[dict]:
    """What a task used, from the audit rows the run kept of it; None if they are gone or cannot be read."""
    try:
        text = rows_file.read_text(encoding="utf-8", errors="replace")
    except OSError:
        return None
    rows = []
    for line in text.split("\n"):  # as `audit._rows` reads the mirror
        try:
            row = json.loads(line)
        except ValueError:
            continue
        if isinstance(row, dict):
            rows.append(row)
    return audit.usage(rows)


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
        if "usage" not in record:  # a run from before a record said what its task used
            record["usage"] = _usage_from_rows(run_dir / AUDIT / (ident + ".jsonl"))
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
            forgotten = without_memory(run.get("memory_lines"), record, questions[ident].skill)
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
