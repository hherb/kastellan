"""A campaign: one size, split and set of skills asked of the worlds of several seeds, reported as one.

One world has too few questions of a skill for an interval that tells two models apart, and asking
one world again says little: its answers repeat (spec §8, and the note on the first knowledge run).
So the full size is every question in two worlds or more, and the report pools their questions.

A campaign is a directory beside its runs' directories. `campaign.json` in it says what was to be
asked and names the run of each seed; the runs themselves are ordinary runs, each with its own
report. The campaign's report is valid only when every one of its runs is: a run that is not valid
is not left out of the numbers, because the rule against a dead tool cannot tell a broken tool from
a model that never called one, and leaving out the runs that went badly would flatter the rest.

It is one model, one tool, one set of prompts and of settings (`provenance.SAME`): runs that differ
in one of them are not one sample. And each run must be the run of its seed, asked as the campaign
says: `bench` writes nothing else into the file, but the file can be edited.
"""
from __future__ import annotations

import json
import time
from pathlib import Path
from typing import Optional, Sequence

from . import provenance, world
from . import report as run_report
from .procs import replace_file
from .runner import ANSWERS, RUN_FILE, skills_of

FILE = "campaign.json"
# Why a seed was not asked: the hours given to the campaign were used up before its turn.
TIME = "time"
# Said when the runs were not all made at one commit. No fault: `provenance.SAME` has the reason.
COMMITS = ("the runs were made at different commits; what decides an answer (the tool, the binaries, the prompt "
           "files) is compared by its digest")
NONE_ASKED = "no world of this campaign was asked"
# What `bench` writes when a campaign begins and needs again to go on with it. A value may be null
# (no purpose, every skill); the name must be there.
BEGUN = ("size", "split", "skills", "seeds", "anchor", "mail_size", "purpose")


def new_dir(runs: Path, size: str, seeds: Sequence[int], clock=time.time) -> Path:
    """The directory of a campaign that begins now: beside its runs, named like one, with its number of worlds."""
    stamp = time.strftime("%Y%m%dT%H%M%S", time.gmtime(clock()))
    return Path(runs) / "{}-{}-c{}".format(stamp, size, len(seeds))


def is_one(directory: Path) -> bool:
    return (Path(directory) / FILE).is_file()


def read(directory: Path) -> dict:
    """What `campaign.json` holds; `report.NoRun` for a directory that holds no readable one, and for
    a file that does not say what was to be asked: its size and its seeds, which every reader needs.
    The file can be edited, and a cut-down one must end in words, not in a `KeyError`."""
    try:
        found = json.loads((Path(directory) / FILE).read_text(encoding="utf-8"))
    except (OSError, ValueError):
        found = None
    if not isinstance(found, dict):
        raise run_report.NoRun("{} holds no readable {}".format(directory, FILE))
    seeds = found.get("seeds")
    # `True` is an `int` in Python: a seed is a whole number and nothing else.
    # An empty list is a campaign of no world, which is reported as one that asked nothing.
    whole = isinstance(seeds, list) and all(type(seed) is int for seed in seeds)
    if not isinstance(found.get("size"), str) or not whole:
        raise run_report.NoRun("{} in {} does not say what was to be asked: its size and its seeds".format(
            FILE, directory))
    return found


def naming(runs: Path, name: str) -> Optional[Path]:
    """The newest campaign in `runs` whose file names the run `name`; None if no campaign does.

    `score` without a directory takes the newest run. After a campaign that is its last world's
    run, and the report that was asked for is the campaign's.
    """
    for directory in sorted((path.parent for path in Path(runs).glob("*/" + FILE)), reverse=True):
        try:
            named = read(directory).get("runs")
        except run_report.NoRun:
            continue
        if isinstance(named, dict) and name in named.values():
            return directory
    return None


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
    named = dict(described.get("runs") or {})
    # A seed that has a run is reported by it, whatever else the file says of the seed.
    not_run = {seed: why for seed, why in (described.get("not_run") or {}).items() if seed not in named}
    reasons, lines, runs, noticed, provenances = [], [], [], {}, []
    asked = skills_of(described["size"], described.get("skills"))
    demanded = dict.fromkeys(asked, 0)
    # One run cannot be the run of two worlds: its questions would be counted twice.
    twice = sorted({name for name in named.values() if list(named.values()).count(name) > 1})
    reasons += ["the run {} is named for more than one seed".format(name) for name in twice]
    for seed in described["seeds"]:
        name = named.get(str(seed))
        if name in twice:
            continue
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
        reasons += _not_its_own(seed, name, made, described, asked)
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
    differing = provenance.differing(provenances)
    if differing:
        reasons.append("the runs differ in: {}; {}".format(", ".join(differing), provenance.ONE_OF_EACH))
    if not runs and not reasons:
        reasons.append(NONE_ASKED)

    skills, overall, effort = run_report.summarise(lines, demanded, directory.name)
    # Whether the questions are few is told from the pool. A notice of some runs alone names them.
    notices = [run_report.FEW] if run_report._few(skills) else []
    notices += [notice if len(names) == len(runs) else "{} (run {})".format(notice, ", ".join(names))
                for notice, names in noticed.items() if notice != run_report.FEW]
    if len({found.get("commit") for found in provenances}) > 1:
        notices.append(COMMITS)
    if not_run:
        notices.append("not asked, since the hours were used up: seed {}".format(", ".join(sorted(not_run, key=int))))
    made = {name: described.get(name) for name in ("size", "split", "seeds", "purpose")}
    made.update(campaign_id=directory.name, model=provenances[0].get("model") if provenances else None, runs=runs,
                not_run=not_run, notices=notices, provenance=provenances[0] if provenances else {},
                valid=not reasons, not_valid_because=reasons, skills=skills, overall=overall, effort=effort,
                questions=lines, questions_hidden=described.get("split", "dev") != "dev")
    return made, reasons


def _not_its_own(seed: int, name: str, made: dict, described: dict, asked: list) -> list:
    """Why the run `name`, reported as `made`, is not the run of this seed in this campaign; none if it is.

    `bench` writes only runs that are. A file that a person changed (to save a night after a
    campaign was cut short, say) can name a run of another world, or one that asked other questions,
    and its numbers would be pooled as if they were of this campaign.
    """
    found = []
    if world.seed_of(str(made.get("world_key"))) != seed:
        found.append("seed {}: its run {} is of the world {}, which is not this seed's".format(
            seed, name, made.get("world_key")))
    for what, its, ours in (("size", made.get("size"), described["size"]),
                            ("split", made.get("split"), described.get("split", "dev")),
                            ("skills", ", ".join(made["skills"]), ", ".join(asked))):
        if its != ours:
            found.append("{}: it was asked with {} {}, the campaign with {}".format(name, what, its, ours))
    return found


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
