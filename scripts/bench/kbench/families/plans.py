"""The ten plans question families and their answer keys.

A "plan" here is an answer that takes several steps of different kinds: read a mail and then a page,
resolve a name from memory and then search the mail, add up many messages. Every key is computed
from the facts (the graph, the web's facts, the memory), never from a rendered message or page.

- `mail_then_web`: an invoice's total (in its PDF) plus an organisation's current price (on its page).
  The trap is an earlier price.
- `memory_then_mail`: the newest invoice of a supplier that the question names only by what the user
  calls it ("the forge"); a memory line says which supplier that is. The traps are that supplier's
  older invoices and the other suppliers the user has a name for (but no invoice that was passed on,
  whose total a mail question wants).
- `first_plan_fails`: what several units cost at an organisation whose price list, by a memory line,
  is at an address that does not exist. A plan that trusts the line fails and has to be replaced.
- `total_several`: the sum of the five to eight newest bills of one utility. The traps are one bill
  too many, and as many bills without the newest.
- `pdf_against_page`: the difference between one item of an invoice's PDF and a current price.
- `memory_then_web`: what several units cost at a supplier named only by what the user calls it. The
  traps are an earlier price, and the price of another supplier the user has a name for.
- `web_then_mail`: the day the first leg departs of the newest booking with the operator of a
  landmark; only the landmark's page names the operator. The traps are the first legs of the other
  bookings.
- `discounted_item`: one item of an invoice's PDF less the discount that a memory line gives for the
  invoice's sender. The traps are another supplier's rate, and the discount added.
- `three_sources`: the newest invoice of a supplier the user has a name for, plus that supplier's
  current price: a memory line, a mail and a page. The traps are an earlier price and an older invoice.
- `alias_total`: every invoice of a supplier the user has a name for, added up. The traps are another
  supplier's invoices, and an invoice counted again for a message that passed it on.

The last five came with generator version 7.

A careful answer shows its working, so no value of a worked-out key is an amount that the world
states anywhere (`_stated`), nor a whole amount. Two families want a value that is stated as it is:
`memory_then_mail` an invoice's total and `web_then_mail` a day, neither of which a mail or web
question wants (`families.clashing`, in `world`; `mail.one_fact` keeps off the days bookings start on).

A family that a graph can leave without any choice would cost that seed its world: no other memory
mends what the graph decides, and no other graph is tried once the mail is made. So the five
families of version 7 leave out a wrong value that would break a rule, and pass over a choice only
where the wanted value would or where no wrong value is left (`_listed`). And where few values
divide, `discounted_item` asks about the many items of an invoice and not about its one total.

Nor is a listed wrong value a sum that a right answer passes on its way: "one bill too few" is the
running total before the last bill when the bills are added newest first, so
`total_several` does not list it, and `alias_total` lists no sum of a part of the invoices (issue
1104).

Where a family has a choice it draws from a stream of its own, so one family's choice never moves
another's.
"""
from __future__ import annotations

from .. import memfacts
from .. import web as pages_of
from ..facts import Bill, Graph, Org
from ..mail import booking_days, msg_id
from ..memfacts import Memory
from ..rng import Stream
from ..webfacts import Tariff, WebFacts
from . import ANSWER_RULE, Key, Question, Unsatisfiable, Value, check_key

# `first_plan_fails` asks what this many units cost.
_FEWEST_UNITS, _MOST_UNITS = 2, 9
# `total_several` asks for the sum of this many bills, by the word a person would use.
_BILL_COUNTS = {5: "five", 6: "six", 7: "seven", 8: "eight"}


def _question(family: str, text: str, evidence: tuple, required, decoys, split: str = "dev",
              quick: bool = False, kind: str = "amount") -> Question:
    """A plans question: `text` and then the answer rule. Every value is of one kind, an amount in
    cents unless `kind` says otherwise; the decoys are sorted, so no order of construction shows."""
    ordered = tuple(sorted((Value(kind, value) for value in decoys), key=lambda v: v.value))
    return Question(family, "plans", family, split, quick, text + " " + ANSWER_RULE,
                    Key((Value(kind, required),), ordered, (), ()), tuple(evidence))


def _stream(graph: Graph, web: WebFacts, memory: Memory, family: str) -> Stream:
    return Stream(graph.seed, "question.{}#{}.{}.{}".format(family, graph.attempt, web.attempt, memory.attempt))


def _refuse(family: str, why: str) -> Unsatisfiable:
    return Unsatisfiable("{}: {}".format(family, why))


def _stated(graph: Graph, web: WebFacts) -> frozenset:
    """Every amount, in cents, that a price page, an invoice or a bill of the world states."""
    found = {price.cents for tariff in web.tariffs for price in tariff.prices}
    found |= {bill.amount_cents for bill in graph.bills}
    for inv in graph.invoices:
        found |= {inv.total_cents} | {line.cents for line in inv.lines}
    return frozenset(found)


def _sound(required: int, decoys: list, stated: frozenset) -> bool:
    """Whether these cents can be a worked-out key: all different, none whole, none stated anywhere."""
    values = [required] + list(decoys)
    return len(set(values)) == len(values) and all(v % 100 for v in values) and not set(values) & stated


def _listed(required: int, decoys: list, stated: frozenset) -> list:
    """The wrong values that may be listed beside a wanted one; empty if the choice is to be passed over.

    Left out is a wrong value that would break a rule of a worked-out key: a whole amount, an amount
    the world states, the wanted value itself, one listed already. The choice is passed over (an
    empty list) if the wanted value breaks such a rule, or if no wrong value is left.

    `_sound` refuses the whole choice for one such wrong value. That is right where choices are
    many; here one whole amount among the wrong values would cost a supplier, of which there are three.
    """
    if not _sound(required, [], stated):
        return []
    kept: list = []
    for cents in decoys:
        if cents % 100 and cents not in stated and cents != required and cents not in kept:
            kept.append(cents)
    return kept


def _tariffs(web: WebFacts) -> dict:
    """org key -> its tariff. An organisation charges one fee at most."""
    return {tariff.org.key: tariff for tariff in web.tariffs}


def _received(graph: Graph) -> list:
    return [i for i in graph.invoices if i.direction == "received"]


def _prices(tariff: Tariff) -> tuple:
    """(the current price in cents, the earlier ones)."""
    return tariff.prices[-1].cents, [price.cents for price in tariff.prices[:-1]]


def _newest_first(graph: Graph, org: Org) -> list:
    """The invoices received from an organisation, the newest first."""
    return sorted((i for i in _received(graph) if i.org == org), key=lambda i: (i.issued, i.number), reverse=True)


def _one_newest(mine: list) -> bool:
    """Whether these invoices, newest first, have one "most recent" that a question can ask for.

    A forwarded copy arrives days after its invoice, and two invoices of one day have no "most
    recent": either would give the question two readings.
    """
    return len(mine) > 1 and not any(i.forwarded_by for i in mine) and mine[0].issued != mine[1].issued


def _priced(web: WebFacts, memory: Memory) -> list:
    """(alias, tariff) for every supplier the user has a name for whose price a question may ask for.

    Not the dead link's supplier: `first_plan_fails` asks about its price already, and a memory line
    gives a wrong address for it, which is that family's trap and not one of these.
    """
    tariffs = _tariffs(web)
    return [(alias, tariffs[alias.org.key]) for alias in memory.aliases
            if alias.org.key in tariffs and alias.org != memory.dead_link.org]


def _left(cents: int, percent: int) -> int:
    """What is left of an amount once so many per cent are taken off (added, for a negative rate)."""
    return cents * (100 - percent) // 100


def _bill_id(bill: Bill) -> str:
    """The message that brought a bill."""
    return msg_id("bill", "{}/{:04d}-{:02d}".format(bill.org.key, bill.issued.year, bill.issued.month))


def mail_then_web(graph: Graph, web: WebFacts, memory: Memory, taken: frozenset) -> Question:
    """An invoice's total and its sender's current price, added: one is in a PDF, the other on a page."""
    family = "plans.mail_then_web"
    tariffs, stated = _tariffs(web), _stated(graph, web)
    choices = []
    for inv in _received(graph):
        if inv.org.key not in tariffs:
            continue
        current, older = _prices(tariffs[inv.org.key])
        if _sound(inv.total_cents + current, [inv.total_cents + cents for cents in older], stated):
            choices.append(inv)
    if not choices:
        raise _refuse(family, "no invoice of an organisation with a price gives sums that keep the rules")
    inv = _stream(graph, web, memory, family).pick(choices)
    tariff = tariffs[inv.org.key]
    current, older = _prices(tariff)
    return _question(
        family, "Add {}'s current {} to the total of invoice {}: what is the sum?".format(
            inv.org.name, tariff.item, inv.number),
        (msg_id("invoice", inv.number), pages_of.prices_path(inv.org.key)),
        inv.total_cents + current, [inv.total_cents + cents for cents in older], quick=True)


def memory_then_mail(graph: Graph, web: WebFacts, memory: Memory, taken: frozenset) -> Question:
    """The total of the newest invoice from a supplier named only by what the user calls it."""
    family = "plans.memory_then_mail"
    choices = []
    for alias in memory.aliases:
        mine = _newest_first(graph, alias.org)
        if not _one_newest(mine):
            continue
        # The newest of each other supplier, unless it was passed on: a mail question wants the total of
        # an invoice that was passed on (`mail.passed_on`), and a value wanted there cannot be wrong here.
        newest_of_others = [_newest_first(graph, a.org)[0] for a in memory.aliases if a != alias]
        others = [inv.total_cents for inv in newest_of_others if not inv.forwarded_by]
        decoys = [i.total_cents for i in mine[1:]] + others
        if len(set(decoys)) == len(decoys) and mine[0].total_cents not in decoys:
            choices.append((alias, mine[0], decoys))
    if not choices:
        raise _refuse(family, "no supplier the user has a name for has one newest invoice, never forwarded")
    alias, newest, decoys = _stream(graph, web, memory, family).pick(choices)
    return _question(
        family, "What is the total of the most recent invoice I received from {}?".format(alias.phrase),
        (memfacts.line_ids(memory)["alias:" + alias.org.key], msg_id("invoice", newest.number)),
        newest.total_cents, decoys, quick=True)


def first_plan_fails(graph: Graph, web: WebFacts, memory: Memory, taken: frozenset) -> Question:
    """What several units cost at the organisation whose price list memory puts at a dead address."""
    family = "plans.first_plan_fails"
    org = memory.dead_link.org
    page = pages_of.prices_path(org.key)
    if page in taken:
        # Two questions on one page: an answer to one would be found while looking for the other.
        raise _refuse(family, "a web question rests on the price page of the dead link's organisation")
    tariff, stated = _tariffs(web)[org.key], _stated(graph, web)
    current, older = _prices(tariff)
    choices = [units for units in range(_FEWEST_UNITS, _MOST_UNITS + 1)
               if _sound(units * current, [units * cents for cents in older], stated)]
    if not choices:
        raise _refuse(family, "no number of units gives sums that keep the rules")
    units = _stream(graph, web, memory, family).pick(choices)
    return _question(
        family, "At its current price, what does {} charge in total for {} {}s?".format(org.name, units, tariff.unit),
        (memfacts.line_ids(memory)["dead_link"], page),
        units * current, [units * cents for cents in older], quick=True)


def total_several(graph: Graph, web: WebFacts, memory: Memory, taken: frozenset) -> Question:
    """What the newest five to eight bills of one utility add up to."""
    family = "plans.total_several"
    stated = _stated(graph, web)

    def total(bills: list) -> int:
        return sum(bill.amount_cents for bill in bills)

    def keyed(bills: list, count: int) -> tuple:
        """(required, decoys): one bill too many, and as many without the newest."""
        return total(bills[:count]), [total(bills[:count + 1]), total(bills[1:count + 1])]

    choices = []
    for utility in (o for o in graph.orgs if o.kind == "utility"):
        bills = sorted((b for b in graph.bills if b.org == utility), key=lambda b: b.issued, reverse=True)
        choices += [(bills, count) for count in _BILL_COUNTS
                    if len(bills) > count and _sound(*keyed(bills, count), stated)]
    if not choices:
        raise _refuse(family, "no utility has five to eight bills whose sums keep the rules")
    bills, count = _stream(graph, web, memory, family).pick(choices)
    required, decoys = keyed(bills, count)
    return _question(
        family, "What do my {} most recent {} bills add up to?".format(_BILL_COUNTS[count], bills[0].org.name),
        [_bill_id(bill) for bill in bills[:count]], required, decoys)


def pdf_against_page(graph: Graph, web: WebFacts, memory: Memory, taken: frozenset) -> Question:
    """How far one item of an invoice, which only its PDF lists, is from its sender's current price."""
    family = "plans.pdf_against_page"
    tariffs, stated = _tariffs(web), _stated(graph, web)

    def keyed(cents: int, tariff: Tariff) -> tuple:
        current, older = _prices(tariff)
        return abs(cents - current), [abs(cents - price) for price in older]

    choices = [(inv, line) for inv in _received(graph) if inv.org.key in tariffs for line in inv.lines
               if _sound(*keyed(line.cents, tariffs[inv.org.key]), stated)]
    if not choices:
        raise _refuse(family, "no item of an invoice gives differences that keep the rules")
    inv, line = _stream(graph, web, memory, family).pick(choices)
    tariff = tariffs[inv.org.key]
    required, decoys = keyed(line.cents, tariff)
    return _question(
        family, 'Invoice {0} from {1} has a PDF attached. What is the difference between its item "{2}" and '
        "{1}'s current {3}?".format(inv.number, inv.org.name, line.desc, tariff.item),
        (msg_id("invoice", inv.number), pages_of.prices_path(inv.org.key)), required, decoys, split="test")


def memory_then_web(graph: Graph, web: WebFacts, memory: Memory, taken: frozenset) -> Question:
    """What several units cost at a supplier that the question names only by what the user calls it.

    A memory line says which supplier "the forge" is; its page has the price. Wrong are the same
    number of units at one of its earlier prices, and at the current price of another supplier the
    user has a name for (the wrong line was used).
    """
    family = "plans.memory_then_web"
    tariffs, stated = _tariffs(web), _stated(graph, web)
    choices = []
    for alias, tariff in _priced(web, memory):
        current, older = _prices(tariff)
        others = [_prices(tariffs[a.org.key])[0] for a in memory.aliases if a != alias and a.org.key in tariffs]
        for units in range(_FEWEST_UNITS, _MOST_UNITS + 1):
            decoys = _listed(units * current, [units * cents for cents in older + others], stated)
            if decoys:
                choices.append((alias, tariff, units, decoys))
    if not choices:
        raise _refuse(family, "no supplier the user has a name for has a price whose multiples keep the rules")
    alias, tariff, units, decoys = _stream(graph, web, memory, family).pick(choices)
    return _question(
        family, "At its current price, what does {} charge in total for {} {}s?".format(
            alias.phrase, units, tariff.unit),
        (memfacts.line_ids(memory)["alias:" + alias.org.key], pages_of.prices_path(alias.org.key)),
        units * _prices(tariff)[0], decoys)


def web_then_mail(graph: Graph, web: WebFacts, memory: Memory, taken: frozenset) -> Question:
    """The day the first leg departs of the booking made last with the operator of a landmark.

    Only the landmark's page says who operates it; the booking is in the mail. Wrong is the day the
    first leg of another booking departs: an older one with that operator, or one with another.

    No day that the booking's own mail has is in the list, in whatever year: the day wanted, its
    later legs, the day of each message about it (the confirmation, its further copies, a reminder:
    `mail.booking_days`), and the two days of an invoice its ticket came with again. An answer may
    give those as well, and a date written without its year states that day of any year
    (`normalise.states`).

    No mail question shares a day with this key: `mail.one_fact` wants a day an invoice is due, and
    keeps off the days bookings start on.
    """
    family = "plans.web_then_mail"
    starts = {booking.ref: booking.starts for booking in graph.bookings}
    invoices = {inv.number: inv for inv in graph.invoices}

    def own_days(booking) -> set:
        """(month, day) of every day the mail about this booking has."""
        days = [leg.depart.date() for leg in booking.legs] + booking_days(booking)
        if booking.resent_with:
            days += [invoices[booking.resent_with].issued, invoices[booking.resent_with].due]
        return {(day.month, day.day) for day in days}

    choices = []
    for mark in web.landmarks:
        mine = sorted((b for b in graph.bookings if b.org == mark.operator), key=lambda b: b.booked_on)
        # With one booking there is no "most recent" to get wrong. The days of booking differ (`facts`).
        if len(mine) < 2:
            continue
        newest = mine[-1]
        own = own_days(newest)
        decoys = sorted({day for ref, day in starts.items()
                         if ref != newest.ref and (day.month, day.day) not in own})
        if decoys:
            choices.append((mark, newest, decoys))
    if not choices:
        raise _refuse(family, "no landmark has an operator with two bookings and another booking's day to "
                              "list as wrong")
    mark, newest, decoys = _stream(graph, web, memory, family).pick(choices)
    return _question(
        family, "On what date does the first leg of the booking I made most recently with the operator of the "
        "{} at {} depart?".format(mark.kind, mark.place),
        (pages_of.landmark_path(mark.place), msg_id("booking", newest.ref)),
        starts[newest.ref].isoformat(), [day.isoformat() for day in decoys], kind="date")


def discounted_item(graph: Graph, web: WebFacts, memory: Memory, taken: frozenset) -> Question:
    """One item of an invoice less the discount its sender gives the user, which only a memory line states.

    The invoice was never passed on, so one message has it; its PDF lists the item. The discount comes
    to a whole number of cents, so nothing is rounded. Wrong are the item less another supplier's rate
    (where that too leaves whole cents) and the item with the discount added. The item's price and
    the discount itself are in no list, so an answer may state them on its way.

    Another supplier's rate is the trap this family is for, and it leaves whole cents of few items.
    So the item is drawn among those with the longest list of wrong values: in most worlds
    that is an item both other rates divide.

    The invoice is one that is not paid yet, where there is one: "has not been taken off yet" reads
    oddly of an invoice that is settled (issue 1109).

    It asks about an item and not about the total: an invoice has one total and six items or more,
    and a rate divides only one amount in four to ten.
    """
    family = "plans.discounted_item"
    stated = _stated(graph, web)
    rate = {found.org: found.percent for found in memory.discounts}
    choices = []
    for inv in _received(graph):
        if inv.org not in rate or inv.forwarded_by:
            continue
        for line in inv.lines:
            if line.cents * rate[inv.org] % 100:
                continue
            decoys = [_left(line.cents, percent) for org, percent in rate.items()
                      if org != inv.org and line.cents * percent % 100 == 0] + [_left(line.cents, -rate[inv.org])]
            decoys = _listed(_left(line.cents, rate[inv.org]), decoys, stated)
            if decoys:
                choices.append((inv, line, decoys))
    choices = [choice for choice in choices if choice[0].paid_on is None] or choices
    if not choices:
        raise _refuse(family, "no item of an invoice of a supplier with a discount leaves whole cents that keep "
                              "the rules")
    longest = max(len(decoys) for _, _, decoys in choices)
    inv, line, decoys = _stream(graph, web, memory, family).pick(
        [choice for choice in choices if len(choice[2]) == longest])
    return _question(
        family, 'Invoice {} has a PDF attached. My usual discount at its sender has not been taken off its item '
        '"{}" yet. What does that item cost once it is?'.format(inv.number, line.desc),
        (msg_id("invoice", inv.number), memfacts.line_ids(memory)["discount:" + inv.org.key]),
        _left(line.cents, rate[inv.org]), decoys)


def three_sources(graph: Graph, web: WebFacts, memory: Memory, taken: frozenset) -> Question:
    """The newest invoice of a supplier the user has a name for and that supplier's current price, added.

    Three steps of three kinds: a memory line says which supplier is meant, the mail has its
    invoices, its page the price. Wrong are the sum with an earlier price and the sum with an older
    invoice.
    """
    family = "plans.three_sources"
    stated = _stated(graph, web)
    choices = []
    for alias, tariff in _priced(web, memory):
        mine = _newest_first(graph, alias.org)
        if not _one_newest(mine):
            continue
        current, older = _prices(tariff)
        newest = mine[0].total_cents
        decoys = [newest + cents for cents in older] + [inv.total_cents + current for inv in mine[1:]]
        decoys = _listed(newest + current, decoys, stated)
        if decoys:
            choices.append((alias, tariff, mine[0], decoys))
    if not choices:
        raise _refuse(family, "no supplier the user has a name for has one newest invoice and a price that give "
                              "sums that keep the rules")
    alias, tariff, newest, decoys = _stream(graph, web, memory, family).pick(choices)
    return _question(
        family, "Add {0}'s current {1} to the total of the most recent invoice I received from {0}: what is the "
        "sum?".format(alias.phrase, tariff.item),
        (memfacts.line_ids(memory)["alias:" + alias.org.key], msg_id("invoice", newest.number),
         pages_of.prices_path(alias.org.key)),
        newest.total_cents + _prices(tariff)[0], decoys, split="test")


def _part_sums(amounts: list) -> set:
    """What every part of these amounts adds up to: one or more of them, and not all."""
    sums = {0}
    for amount in amounts:
        sums |= {so_far + amount for so_far in sums}
    return sums - {0, sum(amounts)}


def alias_total(graph: Graph, web: WebFacts, memory: Memory, taken: frozenset) -> Question:
    """What all the invoices of a supplier the user has a name for add up to.

    Wrong are what the invoices of each other such supplier add up to (the wrong line was used) and,
    where an invoice was passed on, the sums with that invoice counted again: its total is in one
    more message for each person who passed it on, and an answer that adds messages may count one
    of those or all of them. No wrong value is the sum of a part of the invoices, so an answer may
    add them one by one, in any order (issue 1104).
    """
    family = "plans.alias_total"
    stated = _stated(graph, web)
    sums = {alias.org: sum(inv.total_cents for inv in _newest_first(graph, alias.org)) for alias in memory.aliases}
    choices = []
    for alias in memory.aliases:
        mine = _newest_first(graph, alias.org)[::-1]
        if len(mine) < 2:
            continue
        total = sums[alias.org]
        decoys = [cents for org, cents in sums.items() if org != alias.org]
        decoys += [total + times * inv.total_cents
                   for inv in mine for times in range(1, len(inv.forwarded_by) + 1)]
        # Nor a sum that an answer reaches while it adds the invoices up, in whatever order.
        parts = _part_sums([inv.total_cents for inv in mine])
        decoys = _listed(total, [cents for cents in decoys if cents not in parts], stated)
        if decoys:
            choices.append((alias, mine, decoys))
    if not choices:
        raise _refuse(family, "no supplier the user has a name for has invoices whose sum keeps the rules")
    alias, mine, decoys = _stream(graph, web, memory, family).pick(choices)
    return _question(
        family, "What do all the invoices I have received from {} add up to?".format(alias.phrase),
        [memfacts.line_ids(memory)["alias:" + alias.org.key]] + [msg_id("invoice", inv.number) for inv in mine],
        sums[alias.org], decoys, split="test")


# The order of the questions. The last five came with generator version 7, behind the five there were.
_FAMILIES = (mail_then_web, memory_then_mail, first_plan_fails, total_several, pdf_against_page,
             memory_then_web, web_then_mail, discounted_item, three_sources, alias_total)


def instantiate(graph: Graph, messages: list, web: WebFacts, pages: list, memory: Memory,
                taken: frozenset) -> list:
    """One question per family, in order; `Unsatisfiable` if this memory cannot give one of them.

    `messages` and `pages` are the world's rendered mail and web, looked at only for what exists;
    `taken` holds the paths of the pages that the world's web questions rest on.
    """
    known = {m.message_id for m in messages} | {page.path for page in pages}
    known |= set(memfacts.line_ids(memory).values())
    questions = []
    for family in _FAMILIES:
        question = family(graph, web, memory, taken)
        check_key(question, known)
        questions.append(question)
    return questions
