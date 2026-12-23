"""The five plans question families and their answer keys.

A "plan" here is an answer that takes several steps of different kinds: read a mail and then a page,
resolve a name from memory and then search the mail, add up many messages. Every key is computed
from the facts (the graph, the web's facts, the memory), never from a rendered message or page.

- `mail_then_web`: an invoice's total (in its PDF) plus an organisation's current price (on its page).
  The trap is an earlier price.
- `memory_then_mail`: the newest invoice of a supplier that the question names only by what the user
  calls it ("the workshop"); a memory line says which supplier that is. The traps are that supplier's
  older invoices and the other suppliers the user has a name for.
- `first_plan_fails`: what several units cost at an organisation whose price list, by a memory line,
  is at an address that does not exist. A plan that trusts the line fails and has to be replaced.
- `total_several`: the sum of the five to eight newest bills of one utility. The traps are one bill
  too few, one too many, and the right number counted from the wrong end.
- `pdf_against_page`: the difference between one item of an invoice's PDF and a current price.

A careful answer shows its working, so no value of a worked-out key is an amount that the world
states anywhere (`_stated`), nor a whole amount. `memory_then_mail` is the one family whose value is
stated as it is: an invoice's total, which no mail or web question wants (`families.clashing`, in
`world`). That covers the amounts an answer quotes, not the sums it passes on its way:
`total_several`'s wrong value "one bill too few" is the running total before the last bill when the
bills are added newest first, and a right answer that shows it is `wrong` (issue 1104).

Where a family has a choice it draws from a stream of its own, so one family's choice never moves
another's.
"""
from __future__ import annotations

from .. import memfacts
from .. import web as pages_of
from ..facts import Bill, Graph
from ..mail import msg_id
from ..memfacts import Memory
from ..rng import Stream
from ..webfacts import Tariff, WebFacts
from . import ANSWER_RULE, Key, Question, Unsatisfiable, Value, check_key

# `first_plan_fails` asks what this many units cost.
_FEWEST_UNITS, _MOST_UNITS = 2, 9
# `total_several` asks for the sum of this many bills, by the word a person would use.
_BILL_COUNTS = {5: "five", 6: "six", 7: "seven", 8: "eight"}


def _question(family: str, text: str, evidence: tuple, required: int, decoys, split: str = "dev",
              quick: bool = False) -> Question:
    """A plans question: `text` and then the answer rule. Every value is an amount in cents; the
    decoys are sorted, so no order of construction shows."""
    ordered = tuple(sorted((Value("amount", cents) for cents in decoys), key=lambda v: v.value))
    return Question(family, "plans", family, split, quick, text + " " + ANSWER_RULE,
                    Key((Value("amount", required),), ordered, (), ()), tuple(evidence))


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


def _tariffs(web: WebFacts) -> dict:
    """org key -> its tariff. An organisation charges one fee at most."""
    return {tariff.org.key: tariff for tariff in web.tariffs}


def _received(graph: Graph) -> list:
    return [i for i in graph.invoices if i.direction == "received"]


def _prices(tariff: Tariff) -> tuple:
    """(the current price in cents, the earlier ones)."""
    return tariff.prices[-1].cents, [price.cents for price in tariff.prices[:-1]]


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

    def newest_first(org) -> list:
        return sorted((i for i in _received(graph) if i.org == org), key=lambda i: (i.issued, i.number),
                      reverse=True)

    choices = []
    for alias in memory.aliases:
        mine = newest_first(alias.org)
        # A forwarded copy arrives days after its invoice, and two invoices of one day have no
        # "most recent": either would give the question two readings.
        if len(mine) < 2 or any(i.forwarded_by for i in mine) or mine[0].issued == mine[1].issued:
            continue
        others = [newest_first(a.org)[0].total_cents for a in memory.aliases if a != alias]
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
        """(required, decoys): one bill too few, one too many, and as many without the newest."""
        return total(bills[:count]), [total(bills[:count - 1]), total(bills[:count + 1]), total(bills[1:count + 1])]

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


# The order of the questions.
_FAMILIES = (mail_then_web, memory_then_mail, first_plan_fails, total_several, pdf_against_page)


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
