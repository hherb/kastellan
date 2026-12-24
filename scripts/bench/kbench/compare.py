"""Two reports held against each other: which did better, or that they cannot be told apart.

A difference between two mean points says little by itself: with a handful of questions it is
mostly chance. So the difference gets an interval of its own (`stats.difference`), and a verdict
only when that interval does not hold zero. "Not distinguishable" does not say that the two are
equal; it says that these questions cannot tell.

Two reports that asked the same questions of the same worlds are compared question by question:
what both found hard or easy cancels out, and far fewer questions are needed. Otherwise they are
two independent samples. A report is a run's or a campaign's, as `kbench score` saved it.

No verdict is given from a handful of questions. With few of them the interval of a bootstrap is
too narrow, and when every answer of a side got the same verdict it has no width at all: one
`right` against one `partial` would "tell two models apart". A side with fewer questions of a skill
than a report needs for its own interval to say much (`report._ENOUGH`) gets `TOO_FEW` instead.
"""
from __future__ import annotations

import json
import re
from pathlib import Path
from typing import Optional

from . import lifecycle, report, stats

FIRST, SECOND, NEITHER, TOO_FEW = "first", "second", "not distinguishable", "too few questions"
_REPORT = "report.json"
_VERSION = re.compile(r"-g([0-9]+)$")


def _read(path: Path):
    try:
        return json.loads(path.read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return None


def load(directory: Path) -> dict:
    """The saved report of a run or a campaign, with its lines per question, each with its `world`.

    The lines of a report that hides them are read from the file they were put in. `lifecycle.Refused`
    for a directory without a report, and for a report that is not valid: it measured nothing.
    """
    directory = Path(directory)
    made = _read(directory / _REPORT)
    if not isinstance(made, dict):
        raise lifecycle.Refused("{} holds no {}; `kbench score {}` makes one".format(directory, _REPORT, directory))
    if not made.get("valid"):
        raise lifecycle.Refused("the report in {} is not valid, so it cannot be compared: {}".format(
            directory, "; ".join(made.get("not_valid_because") or ["no reason given"])))
    lines = made.get("questions")
    if made.get("questions_hidden"):
        lines = _read(directory / report.QUESTIONS_FILE)
        if not isinstance(lines, list):
            raise lifecycle.Refused("{} holds no {}, where the lines of this report are kept".format(
                directory, report.QUESTIONS_FILE))
    # A run's lines are all of its one world; a campaign's each name theirs.
    lines = [dict(line, world=line.get("world", made.get("world_key"))) for line in lines or []]
    return dict(made, questions=lines, name=made.get("campaign_id") or made.get("run_id") or directory.name)


def _version(found: dict) -> Optional[int]:
    """The generator version of a report's worlds: as its provenance says, else as a world's name does."""
    version = (found.get("provenance") or {}).get("generator_version")
    if version is None:
        named = [_VERSION.search(str(line.get("world"))) for line in found["questions"]]
        version = int(named[0].group(1)) if named and named[0] else None
    return version


def _points(found: dict, skill: str) -> dict:
    """{(world, question id): points} of a report's scored questions of a skill."""
    return {(line["world"], line["id"]): line["points"] for line in found["questions"]
            if line.get("skill") == skill and line.get("points") is not None}


def _row(ours: list, theirs: list, paired: bool, name: str) -> dict:
    """One line of the comparison, from the groups of points of both sides: one group a skill.

    The smallest group decides whether there is a verdict at all (the module's docstring): for
    "overall", which is resampled within each skill, one skill with a handful of questions is enough
    to make the interval of the whole too narrow.
    """
    difference, low, high = stats.difference(ours, theirs, paired, name)
    if min(len(group) for group in list(ours) + list(theirs)) < report._ENOUGH:
        verdict = TOO_FEW
    else:
        verdict = FIRST if low > 0 else SECOND if high < 0 else NEITHER
    return {"questions": [sum(map(len, ours)), sum(map(len, theirs))],
            "first": round(stats.spread(ours), 3), "second": round(stats.spread(theirs), 3),
            "difference": difference, "interval": [low, high], "verdict": verdict}


def compare(ours: dict, theirs: dict) -> dict:
    """What `load` gave of two reports, compared skill by skill and overall. Names no question.

    Only the skills both asked about are compared, and "overall" is over those: the mean of their
    means, on both sides. `paired` says that, of those skills, both asked the same questions of the
    same worlds. `Refused` for what cannot be compared at all.
    """
    for what, mine, yours in (("split", ours.get("split"), theirs.get("split")),
                              ("generator version", _version(ours), _version(theirs))):
        if mine != yours:
            raise lifecycle.Refused("{0} is of {2} {3} and {1} of {2} {4}: their questions are not the same "
                                    "kind of sample".format(ours["name"], theirs["name"], what, mine, yours))
    mine = {skill: _points(ours, skill) for skill in ours["skills"]}
    yours = {skill: _points(theirs, skill) for skill in theirs["skills"]}
    common = [skill for skill in mine if mine[skill] and yours.get(skill)]
    if not common:
        raise lifecycle.Refused("{} and {} have no skill that both asked about".format(ours["name"], theirs["name"]))
    paired = all(set(mine[skill]) == set(yours[skill]) for skill in common)
    # In the order of the questions' names, which is the same on both sides when they are paired.
    a = {skill: [mine[skill][key] for key in sorted(mine[skill])] for skill in common}
    b = {skill: [yours[skill][key] for key in sorted(yours[skill])] for skill in common}
    name = "compare/{}/{}/".format(ours["name"], theirs["name"])
    return {
        "first": ours["name"], "second": theirs["name"], "models": [ours.get("model"), theirs.get("model")],
        "split": ours.get("split"), "paired": paired,
        # What each report says of itself (a development seed, the live daemon beside it, few questions).
        "notices": [list(ours.get("notices") or []), list(theirs.get("notices") or [])],
        "left_out": [skill for skill in list(mine) + [s for s in yours if s not in mine] if skill not in common],
        "skills": {skill: _row([a[skill]], [b[skill]], paired, name + skill) for skill in common},
        "overall": _row([a[skill] for skill in common], [b[skill] for skill in common], paired, name + "overall"),
    }


def markdown(found: dict) -> str:
    out = ["# kbench compare", "",
           "- first: {} (model {})".format(found["first"], found["models"][0]),
           "- second: {} (model {})".format(found["second"], found["models"][1]),
           "- split {}".format(found["split"])]
    out.append("- the two asked the same questions of the same worlds, so the difference is taken question by "
               "question" if found["paired"] else
               "- the two did not ask the same questions of the same worlds, so they are compared as two "
               "independent samples, which tells two models apart far later")
    if found["left_out"]:
        out.append("- not compared, since only one of the two asked about it: {}".format(", ".join(found["left_out"])))
    for which, notices in zip(("first", "second"), found["notices"]):
        out += ["- the {} says of itself: {}".format(which, notice) for notice in notices]
    rows = [[name, "{} / {}".format(*row["questions"]), row["first"], row["second"], row["difference"],
             "{} to {}".format(*row["interval"]), row["verdict"]]
            for name, row in list(found["skills"].items()) + [("overall", found["overall"])]]
    out += [""] + report._table(["skill", "questions", "first", "second", "difference", "95 % interval", "verdict"],
                                rows)
    out += ["", "The difference is the first's mean points less the second's. `{}`: its 95 % interval holds zero, "
            "so these questions cannot tell which is better; that is not the same as equal. `{}`: a side has "
            "fewer than {} questions of the skill (for overall: of one of the skills), and an interval from so "
            "few would name a better one by chance.".format(NEITHER, TOO_FEW, report._ENOUGH)]
    return "\n".join(out) + "\n"
