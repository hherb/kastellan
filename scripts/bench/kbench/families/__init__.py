"""Question families: what a question and its answer key are.

A family derives its question and key from the facts of the world (the fact
graph for mail, `webfacts` for the web), never from what was rendered from
them, and names the messages or pages a correct answer rests on.
"""
from __future__ import annotations

from dataclasses import dataclass
from typing import Sequence, Union

# Ends every question. A key counts some values as wrong wherever they appear, so an answer
# that explains what it left out would be marked wrong for it; the question says not to.
ANSWER_RULE = "Give only the answer itself, without listing other candidates or what you left out."

# In place of a form in `Key.shapes`: the answer may hold nothing with the look of a reference, in whatever
# form (see `normalise.references`). For the question that has no answer, where any reference is invented.
ANY_REFERENCE = "*"


@dataclass(frozen=True)
class Value:
    kind: str  # "amount" (cents) | "date" (ISO) | "id" | "name"
    value: Union[int, str]


@dataclass(frozen=True)
class Key:
    required: tuple[Value, ...]  # each must be matched
    decoys: tuple[Value, ...]  # none may appear: a careful answer has no reason to state one
    items: tuple[Value, ...]  # the members of a list answer, each to be matched
    # The forms of the identifiers the answer is made of (as in `facts`), or `ANY_REFERENCE`. Anything of
    # such a form in an answer that is not a required value or an item is a wrong item, whether or not it
    # is a decoy.
    shapes: tuple[str, ...] = ()
    # Wrong in place of the answer, harmless beside it: a value that a right answer may well mention (the
    # number that was replaced), and that is the trap when it is all the answer gives.
    wrong_alone: tuple[Value, ...] = ()


@dataclass(frozen=True)
class Question:
    id: str
    skill: str
    family: str
    split: str  # "dev" | "test"
    quick: bool
    text: str
    key: Key
    # What a correct answer rests on: message ids for a mail question, page paths for a web question.
    evidence: tuple[str, ...]


class Unsatisfiable(Exception):
    """The graph cannot give a question that keeps its family's rules."""

    def __init__(self, reason: str) -> None:
        super().__init__(reason)
        self.reason = reason


def check_key(question: Question, known: set) -> None:
    """The rules every key keeps, whatever its family; `Unsatisfiable` names the first one broken.

    `known` holds the ids of everything the world has of the question's kind (message ids for mail,
    page paths for the web): the question's evidence must be among them.
    """
    def refuse(why: str) -> Unsatisfiable:
        return Unsatisfiable("{}: {}".format(question.id, why))

    key = question.key
    wanted, wrong = key.required + key.items, key.decoys + key.wrong_alone
    # "AUD 120.00" is also written "120", which a count or a year could state by accident.
    if any(v.kind == "amount" and v.value % 100 == 0 for v in wanted + wrong):
        raise refuse("a whole amount in the key")
    if set(wanted) & set(wrong):
        raise refuse("a value is both wanted and a decoy")
    if len(set(wrong)) != len(wrong):
        raise refuse("two decoys are the same")
    missing = sorted(set(question.evidence) - known)
    if missing:
        raise refuse("the world lacks something the answer rests on: {}".format(", ".join(missing)))


def clashing(ours: Sequence[Question], theirs: Sequence[Question]) -> list:
    """The values one list of questions wants that the other wants or counts as wrong, either way round.

    A world asks about its mail and about its web. If a value of one answered a question of the other,
    a verdict could no longer say which of the two the agent had read. A decoy on both sides is no
    clash: it is wrong wherever it is said.
    """
    def wanted(questions: Sequence[Question]) -> set:
        return {value for q in questions for value in q.key.required + q.key.items}

    def known(questions: Sequence[Question]) -> set:
        wrong = {value for q in questions for value in q.key.decoys + q.key.wrong_alone}
        return wanted(questions) | wrong

    found = (wanted(ours) & known(theirs)) | (wanted(theirs) & known(ours))
    return sorted(found, key=lambda value: (value.kind, str(value.value)))
