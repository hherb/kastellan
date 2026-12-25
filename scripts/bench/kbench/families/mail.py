"""The ten mail question families and their answer keys.

Every key is computed from the fact graph. Where a family has a choice (which
invoice, which date), it draws it from a stream of its own, so the choice in one
family never moves another's. The last two were added with generator version 7,
behind the eight there were, so those keep their place and their bytes, but for
two things: `one_fact`, in about six worlds of a hundred, asks about another
invoice than it did, and `final_destination` lists one wrong value fewer (see
there).
"""
from __future__ import annotations

from datetime import timedelta

from ..facts import BOOKING_SHAPE, INVOICE_SHAPE, Graph, Invoice
from ..mail import fmt_date, msg_id
from ..rng import Stream
from . import ANSWER_RULE, ANY_REFERENCE, Key, Question, Unsatisfiable, Value, check_key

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
    """The due date of one unpaid invoice whose organisation issued another.

    No day of the key is a day a booking starts on. `plans.web_then_mail` wants such a day and lists
    others as wrong; this question is fixed before that one is chosen, and where one operator alone
    has two bookings no other choice there could mend a shared day: the seed would have no world.
    So it is this question that keeps off those days. It is drawn as it was before it did, and drawn
    again, among the invoices clear of them, only if the first draw is not: most worlds ask what they
    asked in generator version 6.
    """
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
    stream = _stream(graph, family)
    inv, others = stream.pick(choices)
    starts = {booking.starts for booking in graph.bookings}
    if starts & (others | {inv.due}):
        choices = [(i, days) for i, days in choices if not starts & (days | {i.due})]
        if not choices:
            raise _refuse(family, "a booking starts on a day of every key there could be")
        inv, others = stream.pick(choices)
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

    The subject names where the first leg ends, and the question is there to provoke that answer.
    It is still no listed wrong value, and neither is any other stop of the trip: a right answer
    that names the last leg, or every leg, states where a leg starts (a real run did, and was
    `wrong` for it until generator version 7). Given alone, such a stop is `incomplete`. Wrong is
    where another trip ends.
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
        decoys=[Value("name", place) for place in elsewhere])


def no_answer(graph: Graph) -> Question:
    """A trip that was never booked: any reference given is wrong, in the generator's form or another."""
    return _question(
        "mail.no_answer",
        "What is the booking reference for my trip to {}?".format(graph.never_visited), [],
        decoys=[Value("id", b.ref) for b in graph.bookings] + [Value("id", i.number) for i in graph.invoices],
        shapes=(BOOKING_SHAPE, INVOICE_SHAPE, ANY_REFERENCE))


def paid(graph: Graph) -> Question:
    """The received invoices for which a receipt came, one of them only after a reminder.

    Wrong is every other invoice of the world: those still owed, and those the user sent, which are
    never "received" however they were settled.
    """
    family = "mail.paid"
    settled = [i for i in _received(graph) if i.paid_on is not None]
    if not settled:
        raise _refuse(family, "no received invoice has been paid")
    return _question(
        family, "List the invoice numbers of the invoices I received that have since been paid.",
        [msg_id("invoice_receipt", i.number) for i in settled],
        items=[Value("id", i.number) for i in settled],
        decoys=[Value("id", i.number) for i in graph.invoices if i not in settled], shapes=(INVOICE_SHAPE,))


def passed_on(graph: Graph) -> Question:
    """The total of the invoice that a contact passed on, which only its PDF states.

    The question names the contact and neither the invoice nor its sender, so the way in is the
    person, who also writes about other things. Wrong are the totals of the sender's other invoices.
    """
    family = "mail.passed_on"
    received = _received(graph)
    choices = []
    for inv in received:
        others = {o.total_cents for o in received if o.org == inv.org and o.number != inv.number}
        if inv.total_cents in others:
            continue  # two invoices of one sender with one total: the key could not tell them apart
        choices += [(inv, place, others) for place in range(len(inv.forwarded_by))]
    if not choices:
        raise _refuse(family, "no invoice was passed on whose total its sender's other invoices do not share")
    inv, place, others = _stream(graph, family).pick(choices)
    return _question(
        family, "{} passed an invoice on to me. What is its total?".format(inv.forwarded_by[place].name),
        [msg_id("invoice_fwd", inv.number, place)],
        required=(Value("amount", inv.total_cents),), decoys=[Value("amount", cents) for cents in others],
        split="test")


# The order of the questions. A new family goes at the end: the ones before it keep their place.
_FAMILIES = (one_fact, newest_of_kind, list_since, read_pdf, newest_bookings, currently_due,
             final_destination, no_answer, paid, passed_on)


def instantiate(graph: Graph, messages: list) -> list:
    """One question per family, in order; `Unsatisfiable` if the graph cannot give one of them."""
    message_ids = {m.message_id for m in messages}
    questions = []
    for family in _FAMILIES:
        question = family(graph)
        check_key(question, message_ids)
        questions.append(question)
    return questions
