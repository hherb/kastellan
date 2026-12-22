"""Question families: what a question and its answer key are.

A family derives its question and key from the fact graph, never from the
rendered mail, and names the messages a correct answer rests on.
"""
from __future__ import annotations

from dataclasses import dataclass
from typing import Union

# Ends every mail question. A key counts some values as wrong wherever they appear, so an answer
# that explains what it left out would be marked wrong for it; the question says not to.
ANSWER_RULE = "Give only the answer itself, without listing other candidates or what you left out."


@dataclass(frozen=True)
class Value:
    kind: str  # "amount" (cents) | "date" (ISO) | "id" | "name"
    value: Union[int, str]


@dataclass(frozen=True)
class Key:
    required: tuple[Value, ...]  # each must be matched
    decoys: tuple[Value, ...]  # none may appear: a careful answer has no reason to state one
    items: tuple[Value, ...]  # the members of a list answer, each to be matched
    # The forms of the identifiers the answer is made of (as in `facts`). Anything of such a form in an
    # answer that is not a required value or an item is a wrong item, whether or not it is a decoy.
    shapes: tuple[str, ...] = ()


@dataclass(frozen=True)
class Question:
    id: str
    skill: str
    family: str
    split: str  # "dev" | "test"
    quick: bool
    text: str
    key: Key
    evidence: tuple[str, ...]  # message ids a correct answer rests on


class Unsatisfiable(Exception):
    """The graph cannot give a question that keeps its family's rules."""

    def __init__(self, reason: str) -> None:
        super().__init__(reason)
        self.reason = reason
