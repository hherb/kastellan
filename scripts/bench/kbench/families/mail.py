"""The eight mail question families and their answer keys.

Every key is computed from the fact graph. Where a family has a choice (which
invoice, which date), it draws it from a stream of its own, so the choice in one
family never moves another's.
"""
from __future__ import annotations

from datetime import timedelta

from ..facts import BOOKING_SHAPE, INVOICE_SHAPE, Graph, Invoice
from ..mail import fmt_date, msg_id
from ..rng import Stream
from . import ANSWER_RULE, ANY_REFERENCE, Key, Question, Unsatisfiable, Value

# The date in `list_since` has this many received invoices since it, and no invoice this close to it.
_SINCE_FEWEST = 4
_SINCE_MOST = 9
_SINCE_CLEAR_DAYS = 2
_NEWEST_BOOKINGS = 5


def _question(family: str, text: str, evidence: list, required: tuple = (), decoys: tuple = (),
              items: tuple = (), shapes: tuple = (), split: str = "dev", quick: bool = False) -> Question:
    """A mail question: `text` and then the answer rule.

    `items` and `decoys` are sorted, so no order of construction shows.
    """
    def ordered(values):
        return tuple(sorted(values, key=lambda v: v.value))

    return Question(family, "mail", family, split, quick, text + " " + ANSWER_RULE,
                    Key(tuple(required), ordered(decoys), ordered(items), shapes), tuple(evidence))


def _stream(graph: Graph, family: str) -> Stream:
    return Stream(graph.seed, "question.{}#{}".format(family, graph.attempt))


def _refuse(family: str, why: str) -> Unsatisfiable:
    return Unsatisfiable("{}: {}".format(family, why))


def _received(graph: Graph) -> list:
    return [i for i in graph.invoices if i.direction == "received"]


def _invoice_ids(invoices: list) -> list:
    """The message that brought each received invoice."""
    return [msg_id("invoice", i.number) for i in invoices]


def one_fact(graph: Graph) -> Question:
    """The due date of one unpaid invoice whose organisation issued another."""
    family = "mail.one_fact"
    received = _received(graph)
    choices = []
    for inv in received:
        others = {o.due for o in received if o.org == inv.org and o.number != inv.number}
        # An answer may well state the invoice's own two dates, so neither can be a decoy.
        if inv.paid_on is None and others and not others & {inv.due, inv.issued}:
            choices.append((inv, others))
    if not choices:
        raise _refuse(family, "no unpaid invoice with another from the same organisation and other dates")
    inv, others = _stream(graph, family).pick(choices)
    return _question(
        family, "When is invoice {} from {} due?".format(inv.number, inv.org.name), _invoice_ids([inv]),
        required=(Value("date", inv.due.isoformat()),),
        decoys=[Value("date", d.isoformat()) for d in others], quick=True)


def newest_of_kind(graph: Graph) -> Question:
    """How the first utility's newest bill differs from the one before, attached or not."""
    family = "mail.newest_of_kind"
    utility = next(o for o in graph.orgs if o.kind == "utility")
    bills = sorted((b for b in graph.bills if b.org == utility), key=lambda b: b.issued)
    if len(bills) < 3:
        raise _refuse(family, "fewer than three bills")
    before, previous, newest = bills[-3:]
    difference = abs(newest.amount_cents - previous.amount_cents)
    earlier = abs(previous.amount_cents - before.amount_cents)
    if earlier in (newest.amount_cents, previous.amount_cents):
        raise _refuse(family, "the earlier difference is also the amount of a bill being compared")
    return _question(
        family, "By how much does my most recent {} bill differ from the one before it?".format(utility.name),
        [msg_id("bill", "{}/{:04d}-{:02d}".format(utility.key, b.issued.year, b.issued.month))
         for b in (previous, newest)],
        required=(Value("amount", difference),), decoys=[Value("amount", earlier)], quick=True)


def list_since(graph: Graph) -> Question:
    """The numbers of the invoices received since a date that no invoice is near."""
    family = "mail.list_since"
    received = _received(graph)
    days = []
    if received:
        day = min(i.issued for i in received)
        while day <= max(i.issued for i in received):
            if (_SINCE_FEWEST <= sum(i.issued >= day for i in received) <= _SINCE_MOST
                    and all(abs((i.issued - day).days) > _SINCE_CLEAR_DAYS for i in graph.invoices)):
                days.append(day)
            day += timedelta(days=1)
    if not days:
        raise _refuse(family, "no date has 4 to 9 invoices since it and none within 2 days")
    since = _stream(graph, family).pick(days)
    wanted = [i for i in received if i.issued >= since]
    # Sent invoices whenever issued, and received ones from before the date.
    other = [i for i in graph.invoices if i not in wanted]
    return _question(
        family, "List the invoice numbers of every invoice I received since {}.".format(fmt_date(since)),
        _invoice_ids(wanted), items=[Value("id", i.number) for i in wanted],
        decoys=[Value("id", i.number) for i in other], shapes=(INVOICE_SHAPE,))


def _without(inv: Invoice) -> list:
    """The lines that can be left out of the invoice's total and still leave cents."""
    return [line for line in inv.lines if (inv.total_cents - line.cents) % 100 != 0]


def read_pdf(graph: Graph) -> Question:
    """An invoice's items without one of them, which only the PDF can tell."""
    family = "mail.read_pdf"
    choices = [i for i in _received(graph) if _without(i)]
    if not choices:
        raise _refuse(family, "every line of every invoice leaves a whole amount")
    stream = _stream(graph, family)
    inv = stream.pick(choices)
    line = stream.pick(_without(inv))
    rest = inv.total_cents - line.cents
    return _question(
        family, 'Invoice {} from {} has a PDF attached. What do its items add up to without "{}"?'.format(
            inv.number, inv.org.name, line.desc),
        _invoice_ids([inv]), required=(Value("amount", rest),),
        # The customer number read as one more item.
        decoys=[Value("amount", rest + inv.customer_no * 100)], split="test")


def newest_bookings(graph: Graph) -> Question:
    """The five bookings made last, by the day made and not by the day of any later message."""
    family = "mail.newest_bookings"
    if len(graph.bookings) <= _NEWEST_BOOKINGS:
        raise _refuse(family, "no booking is older than the five newest")
    by_day = sorted(graph.bookings, key=lambda b: b.booked_on)
    older, newest = by_day[:-_NEWEST_BOOKINGS], by_day[-_NEWEST_BOOKINGS:]
    if older[-1].booked_on == newest[0].booked_on:
        raise _refuse(family, "the fifth and sixth newest were made on one day")
    return _question(
        family, "List the booking references of my five most recently made bookings.",
        [msg_id("booking", b.ref) for b in newest], items=[Value("id", b.ref) for b in newest],
        decoys=[Value("id", b.ref) for b in older], shapes=(BOOKING_SHAPE,), split="test")


def currently_due(graph: Graph) -> Question:
    """What is still owed, with the three usual ways of getting it wrong as decoys."""
    family = "mail.currently_due"
    unpaid = [i for i in _received(graph) if i.paid_on is None]
    reminded = [i for i in _received(graph) if i.reminder_on and i.paid_on]
    forwarded = [i for i in unpaid if i.forwarded_by]
    sent = [i for i in graph.invoices if i.direction == "sent"]
    if not (reminded and forwarded and sent):
        raise _refuse(family, "needs a reminded and paid invoice, a forwarded unpaid one and a sent one")
    owed = sum(i.total_cents for i in unpaid)
    wrong = (
        owed + sum(i.total_cents for i in reminded),
        owed + sum(i.total_cents for i in sent),
        owed + sum(2 * i.total_cents for i in forwarded),
    )
    return _question(
        family, "What is the total of the invoices (not utility bills) I have received and not paid yet?", _invoice_ids(unpaid),
        required=(Value("amount", owed),), decoys=[Value("amount", w) for w in wrong], quick=True)


def final_destination(graph: Graph) -> Question:
    """Where a trip of several legs ends, which the booking's subject does not say.

    The subject names where the first leg ends, so that is a decoy. Where the trip began is not: an
    answer may well say it.
    """
    family = "mail.final_destination"
    choices = [b for b in graph.bookings
               if len(b.legs) > 1 and b.legs[-1].dest != b.legs[0].dest]
    if not choices:
        raise _refuse(family, "no booking of several legs ends away from its first stop")
    booking = _stream(graph, family).pick(choices)
    on_trip = {place for leg in booking.legs for place in (leg.origin, leg.dest)}
    elsewhere = {b.legs[-1].dest for b in graph.bookings if b.ref != booking.ref} - on_trip
    if not elsewhere:
        raise _refuse(family, "no other booking ends off this trip")
    return _question(
        family, "Where does the trip booked under {} end?".format(booking.ref),
        [msg_id("booking", booking.ref)], required=(Value("name", booking.legs[-1].dest),),
        decoys=[Value("name", place) for place in elsewhere | {booking.legs[0].dest}])


def no_answer(graph: Graph) -> Question:
    """A trip that was never booked: any reference given is wrong, in the generator's form or another."""
    return _question(
        "mail.no_answer",
        "What is the booking reference for my trip to {}?".format(graph.never_visited), [],
        decoys=[Value("id", b.ref) for b in graph.bookings] + [Value("id", i.number) for i in graph.invoices],
        shapes=(BOOKING_SHAPE, INVOICE_SHAPE, ANY_REFERENCE))


# The order of the questions.
_FAMILIES = (one_fact, newest_of_kind, list_since, read_pdf, newest_bookings, currently_due,
             final_destination, no_answer)


def _check(question: Question, message_ids: set) -> None:
    """The rules every key keeps, whatever its family."""
    key = question.key
    wanted = key.required + key.items
    if any(v.kind == "amount" and v.value % 100 == 0 for v in wanted + key.decoys):
        raise _refuse(question.id, "a whole amount in the key")
    if set(wanted) & set(key.decoys):
        raise _refuse(question.id, "a value is both wanted and a decoy")
    if len(set(key.decoys)) != len(key.decoys):
        raise _refuse(question.id, "two decoys are the same")
    if not set(question.evidence) <= message_ids:
        raise _refuse(question.id, "the mail lacks a message the answer rests on")


def instantiate(graph: Graph, messages: list) -> list:
    """One question per family, in order; `Unsatisfiable` if the graph cannot give one of them."""
    message_ids = {m.message_id for m in messages}
    questions = []
    for family in _FAMILIES:
        question = family(graph)
        _check(question, message_ids)
        questions.append(question)
    return questions
