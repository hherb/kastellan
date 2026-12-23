"""What is true on the web of one generated world.

Four kinds of fact, each made for a kind of question:

- **operators**: every transport organisation has a day it started trading and an operating permit;
- **landmarks**: a transport landmark at a place, with the day it opened and the operator that runs it
  (so "when did the operator of the landmark at X start trading" takes two pages);
- **tariffs**: a fee an organisation charges, with its three prices over time. A "disputed" one is
  stated differently by two sites (the organisation's own shows the current price, a comparison site
  still shows the one before). A "revised" one keeps its older prices on the organisation's own site;
- **reports**: a council's works report for each of three years, long enough that the daemon hands it
  to the planner in parts, with what was budgeted and what was spent per ward and category.

Pages are rendered from these facts (`web`) and questions and keys are derived from them
(`families.web`), so the two cannot disagree.

Nothing here changes the fact graph or draws from its streams: the web has streams of its own, named
"web.<kind>#<attempt>", so the mail of a world is the same with or without its web. Every date is an
offset from the anchor, so moving the anchor moves every date and changes nothing else (a report's
year moves with the anchor's year).
"""
from __future__ import annotations

from dataclasses import dataclass
from datetime import date, timedelta
from itertools import combinations

from . import facts
from .facts import PLACES, TRANSPORT_NAMES, Graph, Org
from .families import Unsatisfiable
from .rng import Stream

# The form of an operating permit, read as `facts._code` reads the other two forms. It is no invoice
# number ("AA-99999") and no booking reference ("AA9-AAA"), in either direction.
PERMIT_SHAPE = "AA-9999-A"

# All invented, and none shares a word with a person, organisation or place of `facts`: a search for
# one of these finds the council's pages and nothing of the mail's world.
COUNCIL = "Wexmoor Shire Council"
WARDS = ("Abbotsway", "Birchend", "Calderby", "Dunsward", "Elverton", "Farrowick", "Garthside",
         "Hazelbury", "Inglenook", "Kirkstead", "Lindrake", "Merrowdown")
CATEGORIES = ("road resurfacing", "footpath repairs", "street lighting", "stormwater drains",
              "playground equipment", "tree planting", "bus shelters", "public toilets")

LANDMARK_KINDS = ("ferry terminal", "railway station", "coach station", "airfield", "tram depot",
                  "harbour pier", "river landing", "cable car station", "bus interchange", "seaplane base")

# kind of organisation -> the fees it may charge, as (item, what one of them is). Two organisations
# charge each, so a comparison site has something to compare.
ITEMS = {
    "utility": (("reconnection fee", "reconnection"), ("meter test fee", "meter test")),
    "trade": (("after-hours attendance fee", "after-hours attendance"),
              ("written quotation fee", "written quotation")),
}

_OPERATORS = len(TRANSPORT_NAMES)
_LANDMARKS = 16
_REPORTS = 3
# Days before the anchor: "3 to 40 years", well past the 600 days no mail reaches back to.
_OLDEST, _NEWEST = 40 * 365, 3 * 366
# A redraw limit for one kind of fact; past it the world is refused and another attempt is made.
_REDRAWS = 200
# The cents of every ward figure lie in 1..33, so that the cents of any three of them add up to 3..99:
# no three wards' total is ever a whole amount, whichever three a question names.
_MOST_CENTS = 33
_THREE = 3
# Days between one price of a tariff and the next.
_PRICE_GAP = (370, 700)


@dataclass(frozen=True)
class Operator:
    org: Org
    trading_since: date
    permit: str


@dataclass(frozen=True)
class Landmark:
    place: str
    kind: str
    opened: date
    operator: Org


@dataclass(frozen=True)
class Price:
    effective: date
    cents: int


@dataclass(frozen=True)
class Tariff:
    org: Org
    item: str  # "meter test fee"
    unit: str  # what one of them is: "meter test"
    prices: tuple  # of Price, oldest first, three long; the last is the current one
    kind: str  # "disputed" | "revised"


@dataclass(frozen=True)
class WardLine:
    category: str
    budgeted_cents: int
    spent_cents: int


@dataclass(frozen=True)
class Ward:
    name: str
    lines: tuple  # of WardLine, in the order of CATEGORIES


@dataclass(frozen=True)
class Report:
    year: int
    wards: tuple  # of Ward, in the order of WARDS


@dataclass(frozen=True)
class WebFacts:
    attempt: int
    operators: tuple
    landmarks: tuple
    tariffs: tuple
    reports: tuple  # newest first
    without_permit: Org  # a trade organisation with a tariff: it has an about page and no permit


def _redraw(make, ok, what: str):
    """The first value from `make` that `ok` accepts, or `Unsatisfiable` after `_REDRAWS` draws."""
    for _ in range(_REDRAWS):
        value = make()
        if ok(value):
            return value
    raise Unsatisfiable("web: {} draws gave no {}".format(_REDRAWS, what))


def _old_day(stream: Stream, taken: set) -> int:
    """A day 3 to 40 years before the anchor, as an offset, that no other fact has."""
    offset = _redraw(lambda: -facts._between(stream, _NEWEST, _OLDEST), lambda d: d not in taken,
                     "unused day long ago")
    taken.add(offset)
    return offset


def _operators(stream: Stream, graph: Graph, taken: set) -> list:
    """One operator per transport name: the graph's three, and four that exist on the web only."""
    known = {o.name: o for o in graph.orgs if o.kind == "transport"}
    permits: list = []
    out = []
    for name in TRANSPORT_NAMES:
        key = name.split()[0].lower()
        org = known.get(name) or Org(key, name, "bookings@{}.example.org".format(key), "transport")
        permit = _redraw(lambda: facts._code(stream, PERMIT_SHAPE), lambda p: p not in permits,
                         "unused permit number")
        permits.append(permit)
        out.append((org, _old_day(stream, taken), permit))
    return out


def _landmarks(stream: Stream, operators: list, taken: set) -> list:
    """16 landmarks at 16 places; every operator runs at least two."""
    orgs = [org for org, _, _ in operators]
    runs = stream.shuffle(orgs * 2 + [stream.pick(orgs) for _ in range(_LANDMARKS - 2 * len(orgs))])
    places = stream.shuffle(PLACES)[:_LANDMARKS]
    return [(place, stream.pick(LANDMARK_KINDS), _old_day(stream, taken), org)
            for place, org in zip(places, runs)]


def _prices_ok(prices: tuple) -> bool:
    """Three distinct prices whose two changes differ, have cents, and are no price themselves."""
    cents = [c for _, c in prices]
    changes = [abs(b - a) for a, b in zip(cents, cents[1:])]
    return (len(set(cents)) == len(cents) and len(set(changes)) == len(changes)
            and all(c % 100 for c in changes) and not set(changes) & set(cents))


def _tariffs(stream: Stream, graph: Graph, avoid: frozenset) -> list:
    """Eight tariffs: one for each utility and for four of the five suppliers, four of each kind."""
    utilities = [o for o in graph.orgs if o.kind == "utility"]
    suppliers = stream.shuffle([o for o in graph.orgs if o.kind == "trade"][:5])[:4]
    used: set = set()

    def effective() -> tuple:
        # The current price took effect 30 to 400 days ago, each older one 370 to 700 days before the
        # next: more than a year, so the three fall in three calendar years wherever the anchor is,
        # and a site can keep "the prices from <year>" on a page of its own.
        newest = -facts._between(stream, 30, 400)
        middle = newest - facts._between(stream, _PRICE_GAP[0], _PRICE_GAP[1])
        return middle - facts._between(stream, _PRICE_GAP[0], _PRICE_GAP[1]), middle, newest

    def free(days: tuple) -> bool:
        return not any(d in used or graph.anchor + timedelta(days=d) in avoid for d in days)

    out = []
    for orgs in (utilities, suppliers):
        # Two organisations per item; of each pair one tariff is disputed and one revised.
        items = [item for item in ITEMS[orgs[0].kind] for _ in range(2)]
        kinds = [kind for _ in ITEMS[orgs[0].kind] for kind in stream.shuffle(("disputed", "revised"))]
        for org, (item, unit), kind in zip(stream.shuffle(orgs), items, kinds):
            days = _redraw(effective, free, "free days for a price")
            used.update(days)
            prices = _redraw(lambda: tuple((d, stream.cents(2000, 40000)) for d in days), _prices_ok,
                             "three prices with distinct changes")
            out.append((org, item, unit, prices, kind))
    return out


def _figure(stream: Stream) -> int:
    """A ward figure: AUD 2,000 to 90,000 with 1 to `_MOST_CENTS` cents."""
    return 100 * facts._between(stream, 2000, 90000) + facts._between(stream, 1, _MOST_CENTS)


def _draw_reports(stream: Stream) -> tuple:
    return tuple(
        tuple(tuple(_redraw(lambda: (_figure(stream), _figure(stream)), lambda pair: pair[0] != pair[1],
                            "budget unlike spending")
                    for _ in CATEGORIES)
              for _ in WARDS)
        for _ in range(_REPORTS))


def _reports_ok(reports: tuple) -> bool:
    """No total a question may ask for is whole, equals its budget, or is the same in another year.

    Checked for all twelve wards together and for every three of them, per category.
    """
    groups = [tuple(range(len(WARDS)))] + list(combinations(range(len(WARDS)), _THREE))
    for category in range(len(CATEGORIES)):
        for group in groups:
            spent = [sum(report[w][category][1] for w in group) for report in reports]
            budgeted = [sum(report[w][category][0] for w in group) for report in reports]
            if any(total % 100 == 0 for total in spent + budgeted):
                return False
            if len(set(spent)) != len(spent) or set(spent) & set(budgeted):
                return False
    return True


def build(graph: Graph, attempt: int = 0) -> WebFacts:
    """The web's facts for a graph. A higher attempt gives different ones for the same graph."""
    def stream(kind: str) -> Stream:
        return Stream(graph.seed, "web.{}#{}".format(kind, attempt))

    def day(offset: int) -> date:
        return graph.anchor + timedelta(days=offset)

    taken: set = set()
    operators = _operators(stream("operators"), graph, taken)
    landmarks = _landmarks(stream("landmarks"), operators, taken)
    tariffs = _tariffs(stream("tariffs"), graph, facts.fact_dates(graph))
    reports_stream = stream("reports")
    reports = _redraw(lambda: _draw_reports(reports_stream), _reports_ok, "reports whose totals keep the rules")
    with_tariff = [org for org, _, _, _, _ in tariffs if org.kind == "trade"]

    return WebFacts(
        attempt,
        tuple(Operator(org, day(since), permit) for org, since, permit in operators),
        tuple(Landmark(place, kind, day(opened), org) for place, kind, opened, org in landmarks),
        tuple(Tariff(org, item, unit, tuple(Price(day(d), cents) for d, cents in prices), kind)
              for org, item, unit, prices, kind in tariffs),
        tuple(Report(graph.anchor.year - 1 - back,
                     tuple(Ward(name, tuple(WardLine(category, budgeted, spent)
                                            for category, (budgeted, spent) in zip(CATEGORIES, lines)))
                           for name, lines in zip(WARDS, wards)))
              for back, wards in enumerate(reports)),
        stream("without_permit").pick(with_tariff))


def fact_dates(web: WebFacts) -> frozenset:
    """Every day the web's facts name. Filler that states a full date takes one that is not among these."""
    days = [o.trading_since for o in web.operators] + [m.opened for m in web.landmarks]
    days += [price.effective for tariff in web.tariffs for price in tariff.prices]
    return frozenset(days)
