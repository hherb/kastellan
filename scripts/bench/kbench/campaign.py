"""A campaign: one size, split and set of skills asked of the worlds of several seeds, reported as one.

One world has too few questions of a skill for an interval that tells two models apart, and asking
one world again says little: its answers repeat (spec §8, and the note on the first knowledge run).
So the full size is every question in two worlds or more, and the report pools their questions.

A campaign is a directory beside its runs' directories. `campaign.json` in it says what was to be
asked and names the run of each seed; the runs themselves are ordinary runs, each with its own
report. The campaign's report is valid only when every one of its runs is: a run that is not valid
is not left out of the numbers, because the rule against a dead tool cannot tell a broken tool from
a model that never called one, and leaving out the runs that went badly would flatter the rest.
"""
from __future__ import annotations

import json
import time
from pathlib import Path
from typing import Sequence

from . import report as run_report
from .procs import replace_file
from .runner import ANSWERS, RUN_FILE, skills_of

FILE = "campaign.json"
# Why a seed was not asked: the hours given to the campaign were used up before its turn.
TIME = "time"
# What every run of a campaign must have been asked with: (as a report says it, its name in `provenance`).
_SAME = (("model", "model"), ("model digest", "model_digest"), ("tool", "tool_sha256"),
         ("binaries", "binaries_sha256"), ("prompt files", "prompts_sha256"), ("commit", "commit"),
         ("generator version", "generator_version"))


def new_dir(runs: Path, size: str, seeds: Sequence[int], clock=time.time) -> Path:
    """The directory of a campaign that begins now: beside its runs, named like one, with its number of worlds."""
    stamp = time.strftime("%Y%m%dT%H%M%S", time.gmtime(clock()))
    return Path(runs) / "{}-{}-c{}".format(stamp, size, len(seeds))


def is_one(directory: Path) -> bool:
    return (Path(directory) / FILE).is_file()


def read(directory: Path) -> dict:
    """What `campaign.json` holds; `report.NoRun` for a directory that holds no readable one."""
    try:
        found = json.loads((Path(directory) / FILE).read_text(encoding="utf-8"))
    except (OSError, ValueError):
        found = None
    if not isinstance(found, dict):
        raise run_report.NoRun("{} holds no readable {}".format(directory, FILE))
    return found


def write(directory: Path, described: dict) -> None:
    replace_file(Path(directory) / FILE, (json.dumps(described, indent=1) + "\n").encode("utf-8"), 0o600)


def whole(run_dir: Path) -> bool:
    """Whether a run asked everything it was to ask: `run.json` is there and each question has a record."""
    try:
        run = json.loads((Path(run_dir) / RUN_FILE).read_text(encoding="utf-8"))
        return all((Path(run_dir) / ANSWERS / (ident + ".json")).is_file() for ident in run["questions"])
    except (OSError, ValueError, KeyError, TypeError):
        return False


def report(directory: Path) -> tuple:
    """The report of a campaign as a dict, and the reasons it is not valid (none: it is).

    Each run is reported as `report.report` does, and its lines are pooled with the others', each
    with the `world` it is of. The numbers are then those of `report.summarise` over the pool.
    """
    directory = Path(directory)
    described = read(directory)
    not_run = dict(described.get("not_run") or {})
    reasons, lines, runs, noticed, provenances = [], [], [], {}, []
    demanded = dict.fromkeys(skills_of(described["size"], described.get("skills")), 0)
    for seed in described["seeds"]:
        name = (described.get("runs") or {}).get(str(seed))
        if name is None:
            if str(seed) not in not_run:
                reasons.append("seed {} has no run; `kbench bench --campaign` with this directory goes on "
                               "with it".format(seed))
            continue
        try:
            made, why = run_report.report(directory.parent / name)
        except run_report.NoRun:
            reasons.append("seed {}: its run {} holds no readable {}; `kbench bench --campaign` with this "
                           "directory asks it again".format(seed, name, RUN_FILE))
            continue
        reasons += ["{}: {}".format(name, reason) for reason in why]
        runs.append({"seed": seed, "run_id": name, "world_key": made["world_key"], "valid": not why})
        lines += [dict(line, world=made["world_key"]) for line in made["questions"]]
        for skill, found in made["skills"].items():
            demanded[skill] = demanded.get(skill, 0) + found["demanded"]
        for notice in made["notices"]:
            noticed.setdefault(notice, []).append(name)
        provenances.append(made["provenance"])

    if described["size"] == "full" and len(runs) < 2:
        reasons.append("the size full is every question in two worlds or more; this campaign has {}".format(
            len(runs)))
    differing = [label for label, name in _SAME
                 if len({json.dumps(found.get(name), sort_keys=True) for found in provenances}) > 1]
    if differing:
        reasons.append("the runs differ in: {}; a campaign is one model, one tool and one set of prompts".format(
            ", ".join(differing)))

    skills, overall, effort = run_report.summarise(lines, demanded, directory.name)
    # Whether the questions are few is told from the pool. A notice of some runs alone names them.
    notices = [run_report.FEW] if run_report._few(skills) else []
    notices += [notice if len(names) == len(runs) else "{} (run {})".format(notice, ", ".join(names))
                for notice, names in noticed.items() if notice != run_report.FEW]
    if not_run:
        notices.append("not asked, since the hours were used up: seed {}".format(", ".join(sorted(not_run, key=int))))
    made = {name: described.get(name) for name in ("size", "split", "seeds", "purpose")}
    made.update(campaign_id=directory.name, model=provenances[0].get("model") if provenances else None, runs=runs,
                not_run=not_run, notices=notices, provenance=provenances[0] if provenances else {},
                valid=not reasons, not_valid_because=reasons, skills=skills, overall=overall, effort=effort,
                questions=lines, questions_hidden=described.get("split", "dev") != "dev")
    return made, reasons


def markdown(made: dict) -> str:
    out = ["# kbench campaign {}".format(made["campaign_id"]), ""]
    if not made["valid"]:
        out += ["**This report is not valid:**", ""] + ["- " + why for why in made["not_valid_because"]] + [""]
    out += ["- " + notice for notice in made["notices"]]
    out += ["- model: {}".format(made["model"] or "unknown"),
            "- worlds: {} of {} seeds; size {}; split {}".format(len(made["runs"]), len(made["seeds"]),
                                                                 made["size"], made["split"]),
            "- purpose: {}".format(made["purpose"] or "none given"),
            run_report.commit_line(made["provenance"].get("commit"), made["provenance"].get("dirty")), ""]
    out += ["## Runs", ""] + run_report._table(["seed", "run", "world", "valid"], [
        [run["seed"], run["run_id"], run["world_key"], "yes" if run["valid"] else "no"] for run in made["runs"]])
    out += [""] + run_report.skills_tables(made) + [""] + run_report.provenance_lines(made["provenance"])
    return "\n".join(out + [""] + run_report.questions_lines(made)) + "\n"


def save(directory: Path, made: dict) -> None:
    """Write the campaign's report into its directory, under the names a run's report has."""
    run_report.save(directory, made, markdown(made))
