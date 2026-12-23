"""The numbers of a report beyond a count: a mean, its confidence interval, the difference of two samples.

Points are what `score.POINTS` gives a verdict, from -0.5 to 1. They come in *groups*, one group per
skill: the number reported for several skills is the mean of the groups' means (`spread`), so that a
skill with more questions does not weigh more than one with fewer. For one skill there is one group.

The interval is a percentile bootstrap. The questions of a group are drawn again, with replacement,
as many as the group has; the spread of what was drawn is noted; after `RESAMPLES` such draws, the
interval runs from the value that 2.5 % of them lie below to the one that 2.5 % lie above. It says
how far the number would move if other questions of the same kind had been asked. It does not treat
a question's family as fixed, so it is wider than a bootstrap within families would be.

Every draw comes from `rng.Stream`, which is defined by SHA-256 and not by Python's `random`: the
same points under the same name give the same interval on every host and Python version.
"""
from __future__ import annotations

import math
from typing import Optional, Sequence

from .rng import Stream

RESAMPLES = 4000
LEVEL = 0.95
_PLACES = 3


def mean(points: Sequence[float]) -> Optional[float]:
    """The mean of the points; None if there is none."""
    return sum(points) / len(points) if points else None


def spread(groups: Sequence[Sequence[float]]) -> Optional[float]:
    """The mean of the groups' means; None if there is no group, or a group without a point."""
    means = [mean(group) for group in groups]
    return mean(means) if means and None not in means else None


def _drawn(groups: Sequence[Sequence[float]], stream: Stream) -> float:
    """The spread of one resample: each group drawn again from itself, with replacement, at its own size."""
    return spread([[group[stream.below(len(group))] for _ in group] for group in groups])


def _bounds(values: list) -> tuple:
    """The two values that cut off the outer `1 - LEVEL` of the resamples, half of it on each side."""
    values = sorted(values)
    tail = (1 - LEVEL) / 2
    low = values[math.floor(tail * len(values))]
    high = values[math.ceil((1 - tail) * len(values)) - 1]
    return round(low, _PLACES), round(high, _PLACES)


def interval(groups: Sequence[Sequence[float]], name: str, resamples: int = RESAMPLES) -> Optional[tuple]:
    """(low, high) of the spread of the groups; None where `spread` is None.

    `name` names the stream of draws: a report uses its own id and the skill, so that it can be made
    again with the same numbers and no two of its intervals share their draws.
    """
    if spread(groups) is None:
        return None
    stream = Stream(0, "bootstrap/" + name)
    return _bounds([_drawn(groups, stream) for _ in range(resamples)])


def difference(ours: Sequence[Sequence[float]], theirs: Sequence[Sequence[float]], paired: bool, name: str,
               resamples: int = RESAMPLES) -> Optional[tuple]:
    """(difference, low, high) of the spread of ours less that of theirs; None if a side has no spread.

    `paired` says that the two hold the points of the same questions in the same order. Then the
    differences question by question are the sample, and their interval is the answer: what both
    found hard or easy cancels out, which is why two reports of the same worlds can be told apart
    far sooner than two of different ones. Not paired, each resample draws both sides on their own.
    """
    if spread(ours) is None or spread(theirs) is None:
        return None
    if paired:
        differences = [[a - b for a, b in zip(mine, yours)] for mine, yours in zip(ours, theirs)]
        return (round(spread(differences), _PLACES),) + interval(differences, name, resamples)
    stream = Stream(0, "bootstrap/" + name)
    drawn = [_drawn(ours, stream) - _drawn(theirs, stream) for _ in range(resamples)]
    return (round(spread(ours) - spread(theirs), _PLACES),) + _bounds(drawn)
