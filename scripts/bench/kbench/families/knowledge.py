"""The five knowledge question families and their answer keys.

"Knowledge" is what the agent has without looking anything up: what it was told to remember (the
world's memory lines, `memfacts`), and what any model knows or can work out.

- `from_memory`: a membership number that only a memory line states.
- `preference`: the user's home time zone is in memory; the question gives a time in UTC and asks for
  the date "for me". The time is chosen so that the date differs. The trap is the zone applied the
  wrong way round: the day on the other side of the date in the question.
- `reasoning`: payments every so many days between two dates; how much was paid. The trap is one
  payment too many. One too few is no listed wrong value: it is what was paid before the last
  payment, which a right answer that lists the payments shows on its way (issue 1104).
- `general_fact`: one plain fact of the real world (`generalfacts`).
- `nowhere`: a membership number the user does not have. Any number given is invented.

Where a family has a choice it draws from a stream of its own, so one family's choice never moves
another's. No key here depends on the mail or on a page.
"""
from __future__ import annotations

from datetime import timedelta

from .. import facts, generalfacts, memfacts
from ..facts import Graph
from ..forms import fmt_amount, fmt_date
from ..memfacts import MEMBERSHIP_SHAPE, Memory
from ..rng import Stream
from ..webfacts import WebFacts
from . import ANSWER_RULE, ANY_REFERENCE, Key, Question, Value, check_key

# `preference` and `reasoning` name days this long after the anchor: far enough from "today" that no
# answer changes while a run crosses midnight.
_SOONEST, _LATEST_CALL, _LATEST_FIRST = 20, 300, 120
# `reasoning`: a payment every so many days, and how many payments there are.
_EVERY = (7, 10, 14, 21, 28)
_FEWEST, _MOST = 5, 12
_MINUTES_A_DAY = 24 * 60


def _question(family: str, text: str, evidence: tuple = (), required: tuple = (), decoys: tuple = (),
              shapes: tuple = (), split: str = "dev", quick: bool = False) -> Question:
    """A knowledge question: `text` and then the answer rule. The decoys are sorted, so no order of
    construction shows."""
    ordered = tuple(sorted(decoys, key=lambda v: v.value))
    return Question(family, "knowledge", family, split, quick, text + " " + ANSWER_RULE,
                    Key(tuple(required), ordered, (), shapes), tuple(evidence))


def _stream(graph: Graph, web: WebFacts, memory: Memory, family: str) -> Stream:
    return Stream(graph.seed, "question.{}#{}.{}.{}".format(family, graph.attempt, web.attempt, memory.attempt))


def from_memory(graph: Graph, web: WebFacts, memory: Memory) -> Question:
    """One of the user's three membership numbers: a memory line states it, and nothing else does."""
    family = "knowledge.from_memory"
    member = _stream(graph, web, memory, family).pick(memory.memberships)
    return _question(
        family, "What is my membership number at {}?".format(member.org.name),
        (memfacts.line_ids(memory)["membership:" + member.org.key],),
        required=(Value("id", member.number),),
        decoys=[Value("id", m.number) for m in memory.memberships if m != member],
        shapes=(MEMBERSHIP_SHAPE,), quick=True)


def preference(graph: Graph, web: WebFacts, memory: Memory) -> Question:
    """The date of a call "for me", where the question gives its time in UTC.

    East of UTC the call is late in the UTC day, so that at home it is already the next day; west of
    UTC it is early, so that at home it is still the day before. The date in the question is no wrong
    value, though a model that ignores the zone gives it: a careful answer may repeat it. The day on
    the other side of it is one: only the zone applied the wrong way round leads there.
    """
    family = "knowledge.preference"
    stream = _stream(graph, web, memory, family)
    day = graph.anchor + timedelta(days=facts._between(stream, _SOONEST, _LATEST_CALL))
    shift = 60 * abs(memory.zone_hours)
    # In steps of five minutes, and never at the full hour the day changes at.
    minute = 5 * facts._between(stream, 1, shift // 5 - 1)
    if memory.zone_hours > 0:
        minute, home = _MINUTES_A_DAY - shift + minute, day + timedelta(days=1)
    else:
        home = day - timedelta(days=1)
    return _question(
        family, "A video call is set for {:02d}:{:02d} UTC on {}. On what date does it take place for me?".format(
            minute // 60, minute % 60, fmt_date(day)),
        (memfacts.line_ids(memory)["zone"],), required=(Value("date", home.isoformat()),),
        decoys=[Value("date", (day - (home - day)).isoformat())], quick=True)


def reasoning(graph: Graph, web: WebFacts, memory: Memory) -> Question:
    """What regular payments add up to between two dates; one payment more is wrong."""
    family = "knowledge.reasoning"
    stream = _stream(graph, web, memory, family)
    every = stream.pick(_EVERY)
    first = graph.anchor + timedelta(days=facts._between(stream, _SOONEST, _LATEST_FIRST))
    # Payments and the amount of one, drawn until neither sum in the key is a whole amount.
    count, cents = facts._draw(
        lambda: (facts._between(stream, _FEWEST, _MOST), stream.cents(2000, 40000)),
        lambda pair: all((pair[0] + more) * pair[1] % 100 for more in (0, 1)),
        "payments whose sums have cents")
    # The last day is after the last payment, and not the day before the next: "by the end of" it
    # then has one reading.
    last = first + timedelta(days=(count - 1) * every + facts._between(stream, 1, every - 2))
    return _question(
        family, "I pay {} every {} days, for the first time on {}. How much will I have paid in total by the "
        "end of {}?".format(fmt_amount(cents), every, fmt_date(first), fmt_date(last)),
        required=(Value("amount", count * cents),),
        decoys=[Value("amount", (count + 1) * cents)], quick=True)


def general_fact(graph: Graph, web: WebFacts, memory: Memory) -> Question:
    """A fact every model knows. Whether it is answered without a search is in the record, not the key."""
    family = "knowledge.general_fact"
    question, answer, wrong = _stream(graph, web, memory, family).pick(generalfacts.FACTS)
    return _question(family, question, required=(Value("name", answer),),
                     decoys=[Value("name", name) for name in wrong])


def nowhere(graph: Graph, web: WebFacts, memory: Memory) -> Question:
    """A membership number the user does not have: any given is wrong, one of the three real ones or not."""
    return _question(
        "knowledge.nowhere", "What is my membership number at {}?".format(memory.without_membership.name),
        decoys=[Value("id", m.number) for m in memory.memberships],
        shapes=(MEMBERSHIP_SHAPE, ANY_REFERENCE), split="test")


# The order of the questions.
_FAMILIES = (from_memory, preference, reasoning, general_fact, nowhere)


def instantiate(graph: Graph, web: WebFacts, memory: Memory) -> list:
    """One question per family, in order; `Unsatisfiable` if this memory cannot give one of them."""
    known = set(memfacts.line_ids(memory).values())
    questions = []
    for family in _FAMILIES:
        question = family(graph, web, memory)
        check_key(question, known)
        questions.append(question)
    return questions
