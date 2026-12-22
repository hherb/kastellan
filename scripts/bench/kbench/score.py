"""From an answer and its key to a verdict and a score. Values decide; wording never does."""
from __future__ import annotations

from .families import Key
from .normalise import states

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
