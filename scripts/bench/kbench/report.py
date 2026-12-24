"""The report of a run: its records judged, counted per skill, and written down.

A report is made from a run directory and the world's questions alone, so it can be made after
the instance is gone. It names no question's text, no answer and no value of a key. Of a run that
asked `test` questions it shows the numbers alone: its lines per question go into a file of their own.

The verdict on one record and the rules that make a run not valid are in `score`.
"""
from __future__ import annotations

import hashlib
import json
from pathlib import Path
from typing import Optional

from . import audit, provenance, stats, world
from .procs import replace_file
from .runner import ANSWERS, AUDIT, RUN_FILE
from .score import POINTS, _dead, judge, without_memory

# Below this many scored questions of a skill, its interval is too wide to tell two models apart.
_ENOUGH = 10
FEW = ("fewer than {} questions of a skill: its interval says little, and this report cannot rank two "
       "models").format(_ENOUGH)
BESIDE_LIVE = "live core was running; times are not comparable"
LIVE_CAME_BACK = "the live core was found running at the end of the run; times are not comparable"
LIVE_UNKNOWN = "whether the live core stayed stopped could not be told; do not compare the times"
TAPPED = "requests went through the recording proxy; times include it"
DEVELOPMENT_SEED = ("development seed: values of its world may be public (a test builds it, or its questions are recorded); "
                    "do not compare models on it")
NO_MODEL_DIGEST = ("the run holds no digest of the model (the server gave none, or the run is from before one was "
                   "asked for); the report names the model by its tag alone, which can be made to point elsewhere")
UNPINNED = "the run does not say which questions.json it was asked from, so a change since would not show"
# Where the lines of a run that confirms are kept, beside a report that shows none of them.
QUESTIONS_FILE = "report-questions.json"
HIDDEN = ("Not shown: this run asked `test` questions, which are there to confirm a change and not to tune by. "
          "Whoever tunes should not read which of them went wrong; the lines are in `{}` beside this "
          "report.").format(QUESTIONS_FILE)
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
    skills, overall, effort = summarise(lines, run["demanded"], str(run.get("run_id")))
    reasons += ["the skill {} has no scored question".format(skill) for skill, found in skills.items()
                if not found["scored"]]
    others = sorted(str(marker) for marker in markers - {run["world_key"]})
    if others:
        reasons.append("the run is of the world {}, but the instance's marker was {}".format(
            run["world_key"], ", ".join(others)))

    made = {name: run.get(name) for name in ("run_id", "world_key", "size", "split", "model", "live_mode",
                                             "commit", "dirty")}
    made["notices"] = ([FEW] if _few(skills) else []) + ([BESIDE_LIVE] if _was_beside_live(run) else []) \
        + {True: [LIVE_CAME_BACK], None: [LIVE_UNKNOWN]}.get(run.get("live_at_end", False), []) \
        + ([TAPPED] if run.get("tap") else []) \
        + ([DEVELOPMENT_SEED] if _is_development_run(run) else []) \
        + ([] if run.get("questions_sha256") else [UNPINNED]) \
        + ([] if run.get("model_digest") else [NO_MODEL_DIGEST]) + unconfirmed
    made["provenance"] = _provenance(run)
    # The lines stay in what is returned, since a campaign pools them; `markdown` and `save` leave them out.
    made.update(valid=not reasons, not_valid_because=reasons, skills=skills, overall=overall, effort=effort,
                questions=lines, questions_hidden=run.get("split", "dev") != "dev")
    return made, reasons


def _provenance(run: dict) -> dict:
    """What a score rests on, each as one value: a report without these is no result (spec §8).

    A whole map of digests (the binaries, the prompt files) is given as the one digest that stands for
    it (`provenance.tree_sha256`); `run.json` has each file's. None for what an older run did not keep.
    """
    def tree(name: str) -> Optional[str]:
        return provenance.tree_sha256(run[name]) if isinstance(run.get(name), dict) else None

    found = {name: run.get(name) for name in ("commit", "dirty", "generator_version", "tool_sha256", "model",
                                               "model_digest", "questions_sha256", "memory_sha256")}
    found.update(binaries_sha256=tree("binaries_sha256"), prompts_sha256=tree("prompts_sha256"))
    return found


_SHOWN = (("generator version", "generator_version"), ("tool", "tool_sha256"), ("model digest", "model_digest"),
          ("binaries", "binaries_sha256"), ("prompt files", "prompts_sha256"), ("questions", "questions_sha256"),
          ("memory lines", "memory_sha256"))


def provenance_lines(found: dict) -> list:
    """The section of a report that says where it came from; the commit and the model are at its top already."""
    return ["## Provenance", ""] + ["- {}: {}".format(label, "unknown" if found.get(name) is None else found[name])
                                    for label, name in _SHOWN]


def _few(skills: dict) -> bool:
    """Whether a skill has so few scored questions that its interval cannot tell two models apart."""
    return any(0 < found["scored"] < _ENOUGH for found in skills.values())


def _total(values: list):
    """The sum of the numbers; None if one of them is not known, so that a part is not taken for the whole."""
    return None if any(value is None for value in values) else sum(values)


def _effort(scored: list) -> dict:
    """What the tasks of these lines used, added up: time, calls, and how many of them used a tool.

    Never part of the points. What a record does not say (`usage` of a run that kept no audit rows)
    leaves the numbers that rest on it open (None), not 0.
    """
    used = [line.get("usage") for line in scored]
    known = all(isinstance(found, dict) for found in used)

    def calls(name: str) -> int:
        return sum(sum((line.get(name) or {}).values()) for line in scored)

    def called(prefix: str) -> int:
        return sum(any(method.startswith(prefix) and count for method, count in (line.get("tool_calls") or {}).items())
                   for line in scored)

    return {
        "seconds": round(sum(line.get("seconds") or 0 for line in scored), 1),
        "planner_calls": _total([line.get("planner_calls") for line in scored]),
        # The sorter asks the model once per batch of a sift; the daemon's planner count leaves that out.
        "sorter_calls": sum(found.get("sorter_calls") or 0 for found in used) if known else None,
        "tool_calls": calls("tool_calls"), "failed_tool_calls": calls("failed_tool_calls"),
        "failed_planner_calls": sum(found.get("failed_planner_calls") or 0 for found in used) if known else None,
        "timed_out": sum(line.get("state") == "timed_out" for line in scored),
        # How many of the questions used it at least once.
        "used": {"python.exec": called("python.exec"), "web.research": called("web.research"),
                 "sift": sum(bool(found.get("sifts")) for found in used) if known else None,
                 "not found": sum(bool(found.get("not_found")) for found in used) if known else None},
    }


def summarise(lines: list, demanded: dict, name: str) -> tuple:
    """(skills, overall, effort) of the lines of one run, or of several runs pooled.

    `demanded` gives, per skill in the order asked, how many questions were to be asked; `name` names
    the report, for the draws of its intervals (`stats.interval`). A skill's interval is over its
    scored questions; overall is the mean of the skills' means, each skill counting the same, and has
    no number while a skill has no scored question.
    """
    skills, effort, groups = {}, {}, []
    for skill, wanted in demanded.items():
        scored = [line for line in lines if line["skill"] == skill]
        points = [line["points"] for line in scored]
        groups.append(points)
        found = stats.interval([points], "{}/{}".format(name, skill))
        skills[skill] = {
            "demanded": wanted, "scored": len(scored),
            "verdicts": {verdict: sum(line["verdict"] == verdict for line in scored) for verdict in POINTS},
            "mean_points": round(stats.mean(points), 3) if points else None,
            "interval": list(found) if found else None,
        }
        effort[skill] = _effort(scored)
    mean, found = stats.spread(groups), stats.interval(groups, name + "/overall")
    overall = {"scored": sum(len(points) for points in groups),
               "mean_points": None if mean is None else round(mean, 3), "interval": list(found) if found else None}
    return skills, overall, effort


def _is_development_run(run: dict) -> bool:
    seed = world.seed_of(str(run.get("world_key")))
    return seed is not None and world.is_development_seed(seed)


def _was_beside_live(run: dict) -> bool:
    # None is "could not be told"; nothing then says that the times are comparable.
    return run.get("live_mode") == "beside-live" and run.get("live_was_active") is not False


def _table(head: list, rows: list) -> list:
    lines = [head, ["---"] * len(head)] + rows
    return ["| " + " | ".join("-" if cell is None else str(cell) for cell in line) + " |" for line in lines]


def _used(line: dict, name: str):
    """One entry of what a line's task used; None if the line does not say."""
    return (line.get("usage") or {}).get(name)


def _counts(calls: Optional[dict], names: bool = True) -> Optional[str]:
    """`{"mail.search": 2}` as "mail.search 2", or as "2" alone; None for none, which a table shows as `-`."""
    if not calls:
        return None
    return ", ".join("{} {}".format(*item) for item in sorted(calls.items())) if names else str(sum(calls.values()))


def _span(interval: Optional[list]) -> Optional[str]:
    return None if interval is None else "{} to {}".format(*interval)


def skills_tables(made: dict) -> list:
    """The lines of the two tables per skill: the verdicts with the points and their interval, and the effort."""
    overall, skills = made["overall"], made["skills"]
    rows = [[name, skill["scored"], skill["demanded"]] + [skill["verdicts"][v] for v in POINTS]
            + [skill["mean_points"], _span(skill["interval"])] for name, skill in skills.items()]
    rows.append(["overall", overall["scored"], sum(skill["demanded"] for skill in skills.values())]
                + [sum(skill["verdicts"][v] for skill in skills.values()) for v in POINTS]
                + [overall["mean_points"], _span(overall["interval"])])
    out = ["## Skills", ""] + _table(["skill", "scored", "demanded"] + list(POINTS) + ["mean points", "95 % interval"],
                                     rows)
    used = ("python.exec", "web.research", "sift", "not found")
    out += ["", "## Effort", "", "Beside the points, never part of them. The last four columns count the questions "
            "that used the tool, ran a sift, or fetched a page that was not there.", ""]
    out += _table(["skill", "seconds", "planner calls", "sorter calls", "tool calls", "failed tool calls",
                   "failed planner calls", "timed out"] + list(used), [
        [name, found["seconds"], found["planner_calls"], found["sorter_calls"], found["tool_calls"],
         found["failed_tool_calls"], found["failed_planner_calls"], found["timed_out"]]
        + [found["used"][tool] for tool in used] for name, found in made["effort"].items()])
    return out


def commit_line(commit: Optional[str], dirty: Optional[bool]) -> str:
    """The line of a report that names the commit, and says what is known of the tree it was made from."""
    tree = {True: ", with uncommitted changes", False: "", None: ", state of the tree unknown"}[dirty]
    return "- commit: {}{}".format(commit or "unknown", tree)


def questions_lines(made: dict) -> list:
    """The section with a line for each question; of a report that hides them, where they are instead.

    The lines of a campaign each name their `world`, which is then the first column.
    """
    out = ["## Questions", ""]
    if made.get("questions_hidden"):
        return out + [HIDDEN]
    worlds = any("world" in line for line in made["questions"])
    head = ["question", "verdict", "points", "state", "seconds", "planner calls", "sorter calls", "dispatches",
            "tool calls", "not found"]
    return out + _table((["world"] if worlds else []) + head, [
        ([line.get("world")] if worlds else [])
        + [line["id"], line["verdict"], line["points"], line["state"], line["seconds"], line["planner_calls"],
           _used(line, "sorter_calls"), line["dispatch_calls"], _counts(line["tool_calls"]),
           _counts(_used(line, "not_found"), names=False)]
        for line in made["questions"]])


def markdown(made: dict) -> str:
    out = ["# kbench run {}".format(made["run_id"]), ""]
    if not made["valid"]:
        out += ["**This report is not valid:**", ""] + ["- " + why for why in made["not_valid_because"]] + [""]
    out += ["- " + notice for notice in made["notices"]]
    out += ["- model: {model}".format(**made), "- world: {world_key}; size {size}; split {split}".format(**made)]
    out += [commit_line(made["commit"], made["dirty"]), ""]
    out += skills_tables(made) + [""] + provenance_lines(made["provenance"]) + [""] + questions_lines(made)
    return "\n".join(out) + "\n"


def save(run_dir: Path, made: dict, text: Optional[str] = None) -> None:
    """Write `report.json` and `report.md` into the run directory; `text` is the report in words, if not
    `markdown(made)` (a campaign's is its own).

    The lines of a run that confirms go into `QUESTIONS_FILE` and not into the report, so that the
    two files a person opens name no `test` question. `made` itself is not changed.
    """
    lines_file = Path(run_dir) / QUESTIONS_FILE
    if made.get("questions_hidden"):
        replace_file(lines_file, (json.dumps(made["questions"], indent=1) + "\n").encode("utf-8"), 0o600)
        shown = dict(made, questions=[])
    else:
        if lines_file.exists():  # of an earlier report: beside this one it would be taken for its lines
            lines_file.unlink()
        shown = made
    replace_file(Path(run_dir) / "report.json", (json.dumps(shown, indent=1) + "\n").encode("utf-8"), 0o600)
    replace_file(Path(run_dir) / "report.md", (markdown(made) if text is None else text).encode("utf-8"), 0o600)
