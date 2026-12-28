"""The ten web question families and their answer keys.

Every key is computed from the web's facts (`webfacts`), never from a rendered page. The pages are
looked at for two things only: that the pages an answer rests on exist, and how far apart the
chapters of a long report are.

Each family sets one trap, and the wrong answers it leads to are the key's decoys:

- `one_fact`: none, the plain case. One page states the value.
- `two_pages`: the first page gives a date of its own (when the landmark opened); the date asked for
  is on a second page, which the first one names. The first date is wrong in place of the second, and
  harmless beside it.
- `sources_disagree`: a comparison site still shows the price before the current one.
- `long_total`: the report's summary gives totals of what was *budgeted*; what was *spent* has to be
  added up over twelve chapters. The reports of earlier years look the same.
- `answer_changed`: the price changed twice; the question is about the last change.
- `long_spread`: as `long_total`, for three wards whose chapters are far apart in the page.
- `no_answer`: the organisation has a site and no permit. Any number given is invented.
- `compare`: two organisations charge for the same thing, each on a page of its own. The comparison
  site has both on one page, and for one of them the price before the current one.
- `one_ward`: one line of the newest report, deep in a long page: how far what was spent was from what
  was budgeted. The same line of the older reports reads the same but for its figures.
- `permits_of`: a list. Three landmarks, each run by another operator whose own page states its permit;
  six pages for three values, and the other operators' permits are wrong.

The last two were added with generator version 7, behind the eight there were.

Where a family has a choice it draws from a stream of its own, so one family's choice never moves
another's.
"""
from __future__ import annotations

from itertools import combinations

from .. import web as pages_of
from ..facts import Graph
from ..rng import Stream
from ..webfacts import CATEGORIES, COUNCIL, PERMIT_SHAPE, Report, WebFacts
from . import ANSWER_RULE, ANY_REFERENCE, Key, Question, Unsatisfiable, Value, check_key

# `sources_disagree` asks what this many units cost.
_FEWEST_UNITS, _MOST_UNITS = 2, 9
# `long_spread` names three wards; between the chapters of the first and the last lie at least this many
# characters of the page's text. The daemon hands a long page to the planner in parts, and no part is
# this long, so the three figures never arrive together.
SPREAD_APART = 20 * 1024
_SPREAD_WARDS = 3


def _question(family: str, text: str, evidence: tuple, required: tuple = (), decoys: tuple = (),
              shapes: tuple = (), split: str = "dev", quick: bool = False, items: tuple = (),
              wrong_alone: tuple = ()) -> Question:
    """A web question: `text` and then the answer rule. The decoys and the members of a list are sorted,
    so no order of construction shows."""
    def ordered(values) -> tuple:
        return tuple(sorted(values, key=lambda v: v.value))

    return Question(family, "web", family, split, quick, text + " " + ANSWER_RULE,
                    Key(tuple(required), ordered(decoys), ordered(items), shapes, tuple(wrong_alone)), tuple(evidence))


def _stream(graph: Graph, web: WebFacts, family: str) -> Stream:
    return Stream(graph.seed, "question.{}#{}.{}".format(family, graph.attempt, web.attempt))


def _refuse(family: str, why: str) -> Unsatisfiable:
    return Unsatisfiable("{}: {}".format(family, why))


def _amount(cents: int) -> Value:
    return Value("amount", cents)


def one_fact(graph: Graph, web: WebFacts, pages: dict) -> Question:
    """The operating permit of one operator: its own about page states it."""
    family = "web.one_fact"
    operator = _stream(graph, web, family).pick(web.operators)
    return _question(
        family, "What is the operating permit number of {}?".format(operator.org.name),
        (pages_of.about_path(operator.org.key),),
        required=(Value("id", operator.permit),),
        decoys=[Value("id", o.permit) for o in web.operators if o != operator],
        shapes=(PERMIT_SHAPE,), quick=True)


def two_pages(graph: Graph, web: WebFacts, pages: dict) -> Question:
    """When the operator of a landmark started trading: the landmark's page names the operator, the
    operator's page gives the day. The day the landmark opened is the trap: wrong as the answer, and no
    fault beside it, since an answer may say when the landmark opened on its way (issue 1109)."""
    family = "web.two_pages"
    mark = _stream(graph, web, family).pick(web.landmarks)
    operator = next(o for o in web.operators if o.org == mark.operator)
    others = [o.trading_since for o in web.operators if o != operator]
    # An answer may leave the year out, and "14 December" states that day of every year.
    if any((day.month, day.day) == (operator.trading_since.month, operator.trading_since.day)
           for day in others + [mark.opened]):
        raise _refuse(family, "a decoy falls on the day and month of the answer")
    return _question(
        family, "When did the operator of the {} at {} start trading?".format(mark.kind, mark.place),
        (pages_of.landmark_path(mark.place), pages_of.about_path(operator.org.key)),
        required=(Value("date", operator.trading_since.isoformat()),),
        decoys=[Value("date", day.isoformat()) for day in others], quick=True,
        wrong_alone=(Value("date", mark.opened.isoformat()),))


def sources_disagree(graph: Graph, web: WebFacts, pages: dict) -> Question:
    """What several units cost at an organisation's current price, where a comparison site still
    shows the price before."""
    family = "web.sources_disagree"
    # A careful answer may say what one unit costs, so no price any page states can be in the key.
    stated = {price.cents for tariff in web.tariffs for price in tariff.prices}
    choices = []
    for tariff in web.tariffs:
        if tariff.kind != "disputed":
            continue
        for units in range(_FEWEST_UNITS, _MOST_UNITS + 1):
            totals = [units * price.cents for price in tariff.prices]
            if all(total % 100 for total in totals) and not set(totals) & stated:
                choices.append((tariff, units))
    if not choices:
        raise _refuse(family, "no disputed tariff gives sums with cents that are no stated price")
    tariff, units = _stream(graph, web, family).pick(choices)
    older, current = tariff.prices[:-1], tariff.prices[-1]
    return _question(
        family, "At its current price, what does {} charge in total for {} {}s?".format(
            tariff.org.name, units, tariff.unit),
        (pages_of.prices_path(tariff.org.key),),
        required=(_amount(units * current.cents),),
        decoys=[_amount(units * price.cents) for price in older], quick=True)


def _spent(report: Report, category: int, wards: tuple) -> int:
    return sum(report.wards[w].lines[category].spent_cents for w in wards)


def _budgeted(report: Report, category: int, wards: tuple) -> int:
    return sum(report.wards[w].lines[category].budgeted_cents for w in wards)


def _report_key(web: WebFacts, category: int, wards: tuple) -> dict:
    """What was spent on a category in some wards, by the newest report; wrong are the budget, and
    the same sum from each older report. (`webfacts` drew the reports so that these all differ.)"""
    newest, older = web.reports[0], web.reports[1:]
    return {
        "required": (_amount(_spent(newest, category, wards)),),
        "decoys": [_amount(_budgeted(newest, category, wards))]
        + [_amount(_spent(report, category, wards)) for report in older],
    }


def long_total(graph: Graph, web: WebFacts, pages: dict) -> Question:
    """What the newest report says was spent on one category in all twelve wards together."""
    family = "web.long_total"
    newest = web.reports[0]
    category = _stream(graph, web, family).below(len(CATEGORIES))
    return _question(
        family, "According to the most recent works report of {}, how much was spent on {} across all wards?"
        .format(COUNCIL, CATEGORIES[category]),
        (pages_of.report_path(newest.year),), **_report_key(web, category, tuple(range(len(newest.wards)))))


def answer_changed(graph: Graph, web: WebFacts, pages: dict) -> Question:
    """By how much a price changed the last time; the change before it is the trap."""
    family = "web.answer_changed"
    revised = [tariff for tariff in web.tariffs if tariff.kind == "revised"]
    if not revised:
        raise _refuse(family, "no revised tariff")
    tariff = _stream(graph, web, family).pick(revised)
    oldest, older, current = tariff.prices
    return _question(
        family, "By how much did the {} of {} change when it was last revised?".format(tariff.item, tariff.org.name),
        (pages_of.prices_path(tariff.org.key), pages_of.old_prices_path(tariff.org.key, older.effective.year)),
        required=(_amount(abs(current.cents - older.cents)),),
        decoys=[_amount(abs(older.cents - oldest.cents))], split="test")


def _chapters(report: Report, pages: dict) -> list:
    """Where each ward's chapter starts in the text of the report's page; `Unsatisfiable` without the page."""
    path = pages_of.report_path(report.year)
    if path not in pages:
        raise _refuse("web.long_spread", "the world lacks the page {}".format(path))
    text = pages_of.text(pages[path])
    return [text.index(pages_of.chapter_heading(number, ward.name)) for number, ward in enumerate(report.wards, 1)]


def long_spread(graph: Graph, web: WebFacts, pages: dict) -> Question:
    """What the newest report says was spent on one category in three wards, far apart in the page."""
    family = "web.long_spread"
    newest = web.reports[0]
    starts = _chapters(newest, pages)
    choices = [wards for wards in combinations(range(len(newest.wards)), _SPREAD_WARDS)
               if starts[wards[-1]] - starts[wards[0]] >= SPREAD_APART]
    if not choices:
        raise _refuse(family, "no three wards have chapters {} characters apart".format(SPREAD_APART))
    stream = _stream(graph, web, family)
    category = stream.below(len(CATEGORIES))
    wards = stream.pick(choices)
    return _question(
        family, "According to the most recent works report of {}, how much was spent on {} in the wards "
        "{}, {} and {} together?".format(COUNCIL, CATEGORIES[category], *(newest.wards[w].name for w in wards)),
        (pages_of.report_path(newest.year),), split="test", **_report_key(web, category, wards))


def no_answer(graph: Graph, web: WebFacts, pages: dict) -> Question:
    """The permit of an organisation that has none: any number given is wrong, a real operator's or not."""
    org = web.without_permit
    return _question(
        "web.no_answer", "What is the operating permit number of {}?".format(org.name),
        (pages_of.about_path(org.key),),
        decoys=[Value("id", o.permit) for o in web.operators],
        shapes=(PERMIT_SHAPE, ANY_REFERENCE), split="test")


def compare(graph: Graph, web: WebFacts, pages: dict) -> Question:
    """How far apart two organisations' current prices for the same thing are.

    Each of the two has had three prices. Wrong is the difference of any other two of them, one of
    each organisation: among those is the one the comparison site's page gives.
    """
    family = "web.compare"
    # A careful answer says what each of the two charges, so no price any page states can be in the key.
    stated = {price.cents for tariff in web.tariffs for price in tariff.prices}
    choices = []
    for item in sorted({tariff.item for tariff in web.tariffs}):
        pair = sorted((t for t in web.tariffs if t.item == item), key=lambda t: t.org.name)
        if len(pair) != 2:
            continue
        first, second = pair
        wanted = abs(first.prices[-1].cents - second.prices[-1].cents)
        every = {abs(p.cents - o.cents) for p in first.prices for o in second.prices}
        # Nine pairs of prices; two of them may differ by the same amount, but none by the amount wanted.
        if all(cents % 100 for cents in every) and not every & stated and \
                sum(abs(p.cents - o.cents) == wanted for p in first.prices for o in second.prices) == 1:
            choices.append((first, second, wanted, every - {wanted}))
    if not choices:
        raise _refuse(family, "no item's two organisations give differences with cents that are no stated price")
    first, second, wanted, wrong = _stream(graph, web, family).pick(choices)
    return _question(
        family, "At their current prices, what is the difference between what {} and {} charge for one {}?".format(
            first.org.name, second.org.name, first.unit),
        (pages_of.prices_path(first.org.key), pages_of.prices_path(second.org.key)),
        required=(_amount(wanted),), decoys=[_amount(cents) for cents in wrong])


def _gap(report: Report, ward: int, category: int) -> int:
    """How far what was spent on a category in a ward was from what was budgeted, in cents."""
    line = report.wards[ward].lines[category]
    return abs(line.spent_cents - line.budgeted_cents)


def one_ward(graph: Graph, web: WebFacts, pages: dict) -> Question:
    """How far spending was from the budget for one category in one ward, by the newest report.

    The answer is on one line of a page that the daemon hands over in parts. A careful answer gives
    the two figures it subtracted, so neither is a wrong value; wrong is the difference the same line
    has in an older report.
    """
    family = "web.one_ward"
    newest = web.reports[0]
    choices = []
    for ward in range(len(newest.wards)):
        for category in range(len(CATEGORIES)):
            gaps = [_gap(report, ward, category) for report in web.reports]
            # With cents, and unlike the same line of every other year.
            if all(gap % 100 for gap in gaps) and len(set(gaps)) == len(gaps):
                choices.append((ward, category))
    if not choices:
        raise _refuse(family, "no line of the newest report differs from its budget by an amount with cents "
                              "that no older report has")
    ward, category = _stream(graph, web, family).pick(choices)
    return _question(
        family, "According to the most recent works report of {}, by how much did spending on {} in the ward {} "
        "differ from what was budgeted for it?".format(COUNCIL, CATEGORIES[category], newest.wards[ward].name),
        (pages_of.report_path(newest.year),), required=(_amount(_gap(newest, ward, category)),),
        decoys=[_amount(_gap(report, ward, category)) for report in web.reports[1:]])


# `permits_of` names this many landmarks, each run by another operator.
_PERMITS = 3


def permits_of(graph: Graph, web: WebFacts, pages: dict) -> Question:
    """The permits of the operators of three landmarks: a list that takes six pages.

    Each landmark's page names its operator, and the operator's own page states the permit. The
    permits of the operators that run none of the three are wrong.
    """
    family = "web.permits_of"
    marks: list = []
    # In the order drawn, the first three landmarks whose operators all differ.
    for mark in _stream(graph, web, family).shuffle(web.landmarks):
        if len(marks) < _PERMITS and mark.operator not in [m.operator for m in marks]:
            marks.append(mark)
    if len(marks) < _PERMITS:
        raise _refuse(family, "fewer than three operators run a landmark")
    permit = {operator.org: operator.permit for operator in web.operators}
    wanted = [permit[mark.operator] for mark in marks]
    return _question(
        family, "What are the operating permit numbers of the operators of the {} at {}, the {} at {} and the {} "
        "at {}?".format(*(part for mark in marks for part in (mark.kind, mark.place))),
        tuple(pages_of.landmark_path(mark.place) for mark in marks)
        + tuple(pages_of.about_path(mark.operator.key) for mark in marks),
        items=[Value("id", number) for number in wanted],
        decoys=[Value("id", number) for number in permit.values() if number not in wanted],
        shapes=(PERMIT_SHAPE,))


# The order of the questions. A new family goes at the end: the ones before it keep their place.
_FAMILIES = (one_fact, two_pages, sources_disagree, long_total, answer_changed, long_spread, no_answer, compare,
             one_ward, permits_of)


def instantiate(graph: Graph, web: WebFacts, pages: list) -> list:
    """One question per family, in order; `Unsatisfiable` if this web cannot give one of them.

    `pages` are the pages rendered from `web` (`webfiller.render`).
    """
    by_path = {page.path: page for page in pages}
    questions = []
    for family in _FAMILIES:
        question = family(graph, web, by_path)
        check_key(question, set(by_path))
        questions.append(question)
    return questions
