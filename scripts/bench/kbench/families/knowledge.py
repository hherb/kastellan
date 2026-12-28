"""The ten knowledge question families and their answer keys.

"Knowledge" is what the agent has without looking anything up: what it was told to remember (the
world's memory lines, `memfacts`), and what any model knows or can work out.

- `from_memory`: a membership number that only a memory line states.
- `preference`: the user's home time zone is in memory; the question gives a time in UTC and asks for
  the date "for me". The time is chosen so that the date differs. Listed as wrong is the day on the
  other side of the date in the question: the date moved the wrong way.
- `reasoning`: payments every so many days between two dates; how much was paid. The trap is one
  payment too many. One too few is no listed wrong value: it is what was paid before the last
  payment, which a right answer that lists the payments shows on its way (issue 1104).
- `general_fact`: one plain fact of the real world (`generalfacts`).
- `nowhere`: a membership number the user does not have. Any number given is invented.
- `discount`: a list price at "the forge" less the user's discount there. Two memory lines: which
  supplier the phrase means, and what that supplier takes off. The traps are the other two suppliers'
  rates, and the discount added instead of taken off.
- `last_session`: the date of the last of so many weekly or fortnightly sessions. The trap is as many
  intervals as there are sessions: one too many.
- `fair_share`: a bill split equally "with" so many friends. The trap is to leave the user out of the
  count.
- `updated`: a membership number that memory states twice, an old one and the one that replaced it.
  The old number is wrong in place of the new one, and harmless beside it.
- `tax_part`: how much of a total is a 10 % tax that was added to the net price: an eleventh, where
  the trap is a tenth.

The last five came with generator version 7. None of them lists as wrong a value that an answer
passes on its way to the right one (issue 1104): the discount itself, the sessions before the last
and the net price may all be stated.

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
# `discount`: a list price between these, in cents, and a multiple of this many cents. Every rate of
# `memfacts.RATES` then takes off a whole number of cents (20 cents are divisible by 4, 5 and 10).
_LIST_PRICE, _PRICE_STEP = (10000, 400000), 20
# `last_session`: how many sessions a course has, and the days between two of them by the word for it.
_SESSIONS = (6, 15)
_INTERVALS = (("weekly", 7), ("fortnightly", 14))
# `fair_share`: how many friends share the bill with the user, and what one share may be, in cents.
_FRIENDS, _SHARE = (2, 7), (1500, 15000)
# `tax_part`: the tax is a tenth of the net price, so an eleventh of the total; what it may be, in cents.
_TAX_PARTS, _TAX = 11, (2000, 90000)


def _question(family: str, text: str, evidence: tuple = (), required: tuple = (), decoys: tuple = (),
              shapes: tuple = (), split: str = "dev", quick: bool = False,
              wrong_alone: tuple = ()) -> Question:
    """A knowledge question: `text` and then the answer rule. The decoys are sorted, so no order of
    construction shows."""
    ordered = tuple(sorted(decoys, key=lambda v: v.value))
    return Question(family, "knowledge", family, split, quick, text + " " + ANSWER_RULE,
                    Key(tuple(required), ordered, (), shapes, tuple(wrong_alone)), tuple(evidence))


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
    value, though a model that ignores the zone gives it: a careful answer may repeat it. So does a
    model that adds the zone's hours where they are to be taken off: the call is within those hours
    of one end of the day only, so that mistake stays on the date in the question, and is
    `incomplete`. The day on the other side is listed: an answer that knows the date changes and
    moves it the wrong way. No careful answer states that day.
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


def _cents(*amounts: int) -> bool:
    """Whether each of the amounts has cents: a whole amount may be in no key (`check_key`)."""
    return all(amount % 100 for amount in amounts)


def discount(graph: Graph, web: WebFacts, memory: Memory) -> Question:
    """A list price less what the supplier takes off for the user; memory names both in two lines.

    The question names the supplier as the user does ("the forge"). One line says which supplier that
    is, another what it takes off: the right answer needs both. Wrong are the price less each of the
    other two suppliers' rates (the wrong line was used) and the price with the discount added. What
    the discount itself comes to is in no list, so an answer may state it on its way.
    """
    family = "knowledge.discount"
    stream = _stream(graph, web, memory, family)
    alias = stream.pick(memory.aliases)
    rate = {found.org: found.percent for found in memory.discounts}

    def left(price: int, percent: int) -> int:
        return price * (100 - percent) // 100

    # A price of which every amount in the key has cents. Every division is exact (`_PRICE_STEP`).
    price = facts._draw(
        lambda: _PRICE_STEP * facts._between(stream, _LIST_PRICE[0] // _PRICE_STEP, _LIST_PRICE[1] // _PRICE_STEP),
        lambda p: _cents(left(p, -rate[alias.org]), *[left(p, percent) for percent in rate.values()]),
        "list price whose discounted prices have cents")
    ids = memfacts.line_ids(memory)
    return _question(
        family, "{} quotes me a list price of {} for a job. What do I pay once my discount there is taken "
        "off?".format(alias.phrase.capitalize(), fmt_amount(price)),
        (ids["alias:" + alias.org.key], ids["discount:" + alias.org.key]),
        required=(Value("amount", left(price, rate[alias.org])),),
        decoys=[Value("amount", left(price, percent)) for org, percent in rate.items() if org != alias.org]
        + [Value("amount", left(price, -rate[alias.org]))])


def last_session(graph: Graph, web: WebFacts, memory: Memory) -> Question:
    """The date of the last of so many sessions a fixed number of days apart.

    Between n sessions lie n - 1 intervals. Wrong is the day n intervals after the first: the session
    after the last. The sessions before the last are in no list, so an answer may count them out.
    """
    family = "knowledge.last_session"
    stream = _stream(graph, web, memory, family)
    word, every = stream.pick(_INTERVALS)
    count = facts._between(stream, *_SESSIONS)
    first = graph.anchor + timedelta(days=facts._between(stream, _SOONEST, _LATEST_FIRST))
    last = first + timedelta(days=every * (count - 1))
    return _question(
        family, "A course of {} {} sessions starts on {}. On what date is its last session?".format(
            count, word, fmt_date(first)),
        required=(Value("date", last.isoformat()),),
        decoys=[Value("date", (last + timedelta(days=every)).isoformat())])


def fair_share(graph: Graph, web: WebFacts, memory: Memory) -> Question:
    """One share of a bill split equally among the user and so many friends.

    "With k friends" are k + 1 people. Wrong is the bill divided by k. Both divisions are exact: the
    bill is a multiple of k and of k + 1, so neither answer depends on how a remainder is rounded.
    """
    family = "knowledge.fair_share"
    stream = _stream(graph, web, memory, family)
    friends = facts._between(stream, *_FRIENDS)
    # One share is `friends * part` cents, so the bill is `friends * (friends + 1) * part`.
    # `-(-a // b)` is a / b rounded up: the smallest part whose share is no less than `_SHARE[0]`.
    part = facts._draw(
        lambda: facts._between(stream, -(-_SHARE[0] // friends), _SHARE[1] // friends),
        lambda p: _cents(friends * p, (friends + 1) * p), "share that has cents whoever is counted")
    return _question(
        family, "I split a bill of {} equally with {} friends. What is my share?".format(
            fmt_amount(friends * (friends + 1) * part), friends),
        required=(Value("amount", friends * part),), decoys=[Value("amount", (friends + 1) * part)])


def updated(graph: Graph, web: WebFacts, memory: Memory) -> Question:
    """The membership number that replaced an older one; memory states both, in two lines.

    The first line reads as the lines of the other memberships do; a later one says that the number
    was replaced. Wrong are the old number and the user's numbers elsewhere. The old number is wrong
    only in place of the new one: "it is now X (formerly Y)" misleads nobody (issue 1109).
    """
    renumbered = memory.renumbered
    ids = memfacts.line_ids(memory)
    return _question(
        "knowledge.updated", "What is my membership number at {}?".format(renumbered.org.name),
        (ids["membership_old"], ids["renumbered"]), required=(Value("id", renumbered.new),),
        decoys=[Value("id", m.number) for m in memory.memberships],
        shapes=(MEMBERSHIP_SHAPE,), split="test", wrong_alone=(Value("id", renumbered.old),))


def tax_part(graph: Graph, web: WebFacts, memory: Memory) -> Question:
    """How much of a total is tax, where the tax is 10 % of the net price.

    The total is eleven tenths of the net price, so the tax is an eleventh of the total. Wrong is a
    tenth of the total: 10 % taken of the wrong amount. The net price is in no list, so an answer may
    state it on its way.
    """
    family = "knowledge.tax_part"
    stream = _stream(graph, web, memory, family)
    # The tax is ten times `tenth` cents, so the net price is a hundred times and the total 110 times.
    tenth = facts._draw(
        lambda: facts._between(stream, _TAX[0] // 10, _TAX[1] // 10),
        lambda t: _cents(10 * t, _TAX_PARTS * t), "tax that has cents, as a tenth of the total has")
    return _question(
        family, "A total of {} includes a 10 % tax that was added to the net price. How much of the total is "
        "tax?".format(fmt_amount(10 * _TAX_PARTS * tenth)),
        required=(Value("amount", 10 * tenth),), decoys=[Value("amount", _TAX_PARTS * tenth)], split="test")


# The order of the questions. The last five came with generator version 7, behind the five there were.
_FAMILIES = (from_memory, preference, reasoning, general_fact, nowhere,
             discount, last_session, fair_share, updated, tax_part)


def instantiate(graph: Graph, web: WebFacts, memory: Memory) -> list:
    """One question per family, in order; `Unsatisfiable` if this memory cannot give one of them."""
    known = set(memfacts.line_ids(memory).values())
    questions = []
    for family in _FAMILIES:
        question = family(graph, web, memory)
        check_key(question, known)
        questions.append(question)
    return questions
