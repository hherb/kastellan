"""The fact graph rendered as mail.

The signal messages carry the facts and their traps; personal threads and noise
(templates in `filler` and `shadow`) fill the world up to the size asked for. Every signal message
has the id `msg_id` gives for its fact, so an answer key can name the messages it rests on.

The mail server's keyword search does not look inside PDFs, so whatever a
question could start from is also in a subject, a sender, a body or a file name.
Noise and personal mail hold no identifier and no amount. They do have attachments, the words and
phrases of the signal mail, its senders and its recipients (`shadow`), or one filter would find the
few messages that matter.
"""
from __future__ import annotations

import hashlib
import re
from datetime import date, datetime, time, timedelta, timezone

from . import pdf, shadow
from .facts import Bill, Booking, CannotBuild, Graph, Invoice, fact_dates
from .filler import ATTACHED_THREADS, NOISE, PAPERS, SLOTS, THREAD_PAPERS, THREADS
from .forms import MONTHS as _MONTHS
from .forms import fmt_amount, fmt_date  # noqa: F401  (used here, and by name from other modules)
from .mbox import Message
from .rng import Stream

# Messages are timed between these two, both included, in minutes from midnight UTC.
_FIRST_MINUTE = 9 * 60
_LAST_MINUTE = 15 * 60

# Personal and noise mail is this many days older than the anchor: 4 days to 18 months. A shadow is
# not: it has the day of its message.
_NEWEST_AGE = 4
_OLDEST_AGE = 546

_PERSONAL_SHARE = 10  # one message in this many

# The first threads, so that even a small world has them: these many, and the next one in so many after.
_ATTACHED_FIRST = 8
_ATTACHED_SHARE = 4
# Of the noise that shadows no message: one in so many is from an organisation of the facts, and one in so
# many of those that are written from `NOISE` has an attachment.
_FACT_ORG_SHARE = 5
_PAPER_SHARE = 8

_SLOT = re.compile(r"\{(\w+)\}")
_MONTH_YEAR = re.compile(r"\b(?:" + "|".join(_MONTHS) + r") [0-9]{4}\b")


def msg_id(role: str, key: str, n: int = 0) -> str:
    """The Message-ID of the n-th message of this role for the fact with this key.

    The key is the invoice number for the invoice roles, the booking reference
    for the booking roles, and "<org key>/<yyyy-mm>" (the month of issue) for a
    bill. The id is a digest, so it shows none of them.
    """
    digest = hashlib.sha256("{}/{}/{}".format(role, key, n).encode("utf-8")).hexdigest()
    return "<{}@mail.example.com>".format(digest[:24])


def _address(party) -> str:
    return "{} <{}>".format(party.name, party.email)


def _at(stream: Stream, day: date) -> datetime:
    """A whole minute of this day, drawn from the stream."""
    minute = _FIRST_MINUTE + stream.below(_LAST_MINUTE - _FIRST_MINUTE + 1)
    return datetime.combine(day, time(minute // 60, minute % 60), timezone.utc)


def _text(*paragraphs: str) -> str:
    return "\n\n".join(paragraphs) + "\n"


class _Signal:
    """Collects the messages that carry facts. The order of the calls fixes their times."""

    def __init__(self, graph: Graph) -> None:
        self.graph = graph
        self.clock = Stream(graph.seed, "mailtime#{}".format(graph.attempt))
        self.out: list = []

    def add(self, role: str, key: str, day: date, sender, subject: str, body: str,
            attachments: tuple = (), n: int = 0, to=None) -> None:
        """One message; to the person in the inbox, unless `to` puts it in the sent box."""
        self.out.append(Message(
            box="inbox" if to is None else "sent", message_id=msg_id(role, key, n),
            sender=_address(sender), to=_address(to or self.graph.me), subject=subject,
            when=_at(self.clock, day), body=body, attachments=attachments, role=role))


def _invoice_pdf(inv: Invoice) -> tuple:
    lines = ["Invoice {}".format(inv.number), inv.org.name, "Customer number {}".format(inv.customer_no), ""]
    lines += ["{}: {}".format(line.desc, fmt_amount(line.cents)) for line in inv.lines]
    lines += ["", "Total: {}".format(fmt_amount(inv.total_cents)), "Due date: {}".format(fmt_date(inv.due))]
    return "invoice-{}.pdf".format(inv.number), pdf.write(lines)


def _invoice(signal: _Signal, inv: Invoice, old_ticket) -> None:
    """Every message about one invoice. `old_ticket` is a ticket PDF resent with it, or None."""
    me, org, number, due = signal.graph.me, inv.org, inv.number, fmt_date(inv.due)
    document = _invoice_pdf(inv)
    if inv.direction == "sent":
        signal.add("invoice_sent", number, inv.issued, me, "Invoice {} for {}".format(number, org.name),
                   _text("Hello,", "Please find attached invoice {}, due on {}.".format(number, due),
                         "Regards,\n" + me.name), (document,), to=org)
        return

    paragraphs = ["Hello,", "Please find attached invoice {}. Payment is due by {}.".format(number, due)]
    attachments = (document,)
    if old_ticket is not None:
        paragraphs.append("Your old tickets are attached again for your records.")
        attachments += (old_ticket,)
    signal.add("invoice", number, inv.issued, org, "Invoice {} from {}".format(number, org.name),
               _text(*paragraphs, "Kind regards,\n" + org.name), attachments)

    for n, person in enumerate(inv.forwarded_by):
        signal.add("invoice_fwd", number, inv.issued + timedelta(days=n + 1), person,
                   "Fwd: Invoice {} from {}".format(number, org.name),
                   _text("Passing this on: invoice {} from {}. Have you seen it?".format(number, org.name),
                         person.name), (document,), n=n)
    if inv.reminder_on:
        signal.add("invoice_reminder", number, inv.reminder_on, org, "Reminder: invoice {}".format(number),
                   _text("Hello,", "This is a reminder that invoice {} was due on {}.".format(number, due),
                         "Kind regards,\n" + org.name))
    if inv.paid_on:
        signal.add("invoice_receipt", number, inv.paid_on, org, "Receipt for invoice {}".format(number),
                   _text("Hello,", "Thank you. Invoice {} has been paid.".format(number),
                         "Kind regards,\n" + org.name))


def _bill(signal: _Signal, bill: Bill) -> None:
    org = bill.org
    month = "{} {}".format(_MONTHS[bill.issued.month - 1], bill.issued.year)
    stamp = "{:04d}-{:02d}".format(bill.issued.year, bill.issued.month)
    amount = "Amount due: {}".format(fmt_amount(bill.amount_cents))
    if bill.has_pdf:
        said = "Your bill for {} is attached.".format(month)
        attachments = (("bill-{}.pdf".format(stamp), pdf.write([org.name, "Bill for " + month, amount])),)
    else:
        said = "Here is your bill for {}. {}".format(month, amount)
        attachments = ()
    signal.add("bill", "{}/{}".format(org.key, stamp), bill.issued, org,
               "{}: your bill for {}".format(org.name, month),
               _text("Hello,", said, "Kind regards,\n" + org.name), attachments)


def _legs(booking: Booking) -> list:
    return ["Leg {}: {} to {}, departing {} at {:02d}:{:02d}".format(
        number, leg.origin, leg.dest, fmt_date(leg.depart.date()), leg.depart.hour, leg.depart.minute)
        for number, leg in enumerate(booking.legs, 1)]


def _ticket_pdf(booking: Booking, traveller: str) -> tuple:
    lines = [booking.org.name, "Booking reference {}".format(booking.ref), "Passenger: " + traveller, ""]
    return "ticket-{}.pdf".format(booking.ref), pdf.write(lines + _legs(booking))


def booking_days(booking: Booking) -> list:
    """The day of every message about a booking: its confirmation, each further copy, each reminder.

    `_booking` dates its messages by this list, and a question that must know which days a booking's
    own mail carries reads the same list (`families.plans.web_then_mail`), so the two cannot differ.
    """
    return [booking.booked_on + timedelta(days=n) for n in range(booking.copies)] + list(booking.reminders)


def _booking(signal: _Signal, booking: Booking, ticket: tuple) -> None:
    org, ref = booking.org, booking.ref
    days = booking_days(booking)
    # Only the first destination: the later ones are found by reading.
    subject = "Your booking to {}".format(booking.legs[0].dest)
    body = _text("Hello,", "Booking reference {}. Your tickets are attached.".format(ref),
                 "\n".join(_legs(booking)), "Safe travels,\n" + org.name)
    signal.add("booking", ref, days[0], org, subject + " is confirmed", body, (ticket,))
    for n, day in enumerate(days[1:booking.copies]):
        signal.add("booking_copy", ref, day, org, subject + ": another copy", body, (ticket,), n=n)
    # A reminder may come long after the trip, so it must not speak of it as ahead.
    for n, day in enumerate(days[booking.copies:]):
        signal.add("booking_reminder", ref, day, org, "About your booking {}".format(ref),
                   _text("Hello,", "Your booking {} is on file. Please check your details are up to date."
                         .format(ref), org.name), n=n)


def _signal_messages(graph: Graph) -> list:
    signal = _Signal(graph)
    tickets = {b.ref: _ticket_pdf(b, graph.me.name) for b in graph.bookings}
    resent = {b.resent_with: tickets[b.ref] for b in graph.bookings if b.resent_with}
    for inv in graph.invoices:
        _invoice(signal, inv, resent.get(inv.number))
    for bill in graph.bills:
        _bill(signal, bill)
    for booking in graph.bookings:
        _booking(signal, booking, tickets[booking.ref])
    return signal.out


def _slots(stream: Stream, *templates: str) -> dict:
    """A value for each slot the templates name, drawn in the order they first appear."""
    names = dict.fromkeys(name for template in templates for name in _SLOT.findall(template))
    return {name: stream.pick(SLOTS[name]) for name in names if name in SLOTS}


def _capital(text: str) -> str:
    """The text with a capital first letter, for a slot that opens a subject."""
    return text[:1].upper() + text[1:]


def _month(d: date) -> str:
    return "{} {}".format(_MONTHS[d.month - 1], d.year)


def _stamp(d: date) -> str:
    return "{:04d}-{:02d}".format(d.year, d.month)


def _paper(stem: str, title: str, day: date, topic: str) -> tuple:
    """The one attachment of a message that carries no fact."""
    lines = [title, _month(day), "", "This sheet is about {}.".format(topic), "Copies are free to share."]
    return (("{}-{}.pdf".format(stem, _stamp(day)), pdf.write(lines)),)


def _personal_messages(graph: Graph, count: int) -> list:
    """`count` messages in short threads between the person and the contacts.

    The first threads are with whoever passed an invoice on, one for each invoice passed on: the contact
    writes in every thread, so "from that person" never finds the invoice alone, however small the world.
    """
    stream = Stream(graph.seed, "personal#{}".format(graph.attempt))
    key = "{}#{}".format(graph.seed, graph.attempt)
    passed_on = [person for inv in graph.invoices for person in inv.forwarded_by]
    threads = 0
    out: list = []
    while len(out) < count:
        paper = None
        if threads < _ATTACHED_FIRST or stream.below(_ATTACHED_SHARE) == 0:
            chosen = threads % len(ATTACHED_THREADS) if threads < _ATTACHED_FIRST \
                else stream.below(len(ATTACHED_THREADS))
            (subject, opening, answers), paper = ATTACHED_THREADS[chosen], THREAD_PAPERS[chosen]
        else:
            subject, opening, answers = stream.pick(THREADS)
        length = 2 + stream.below(len(answers))
        texts = (opening,) + answers[:length - 1]
        values = _slots(stream, subject, *texts)
        subject = _capital(subject.format(**values))
        contact = passed_on[threads] if threads < len(passed_on) else stream.pick(graph.contacts)
        # Of the first threads each side begins half, each of them with every kind of attachment.
        i_start = threads // len(ATTACHED_THREADS) % 2 if threads < _ATTACHED_FIRST else stream.below(2)
        threads += 1
        # One message a day, the last of them old enough.
        oldest = _NEWEST_AGE + length - 1
        age = oldest + stream.below(_OLDEST_AGE - oldest + 1)
        for turn, text in enumerate(texts[:count - len(out)]):
            mine = turn % 2 != i_start
            sender, to = (graph.me, contact) if mine else (contact, graph.me)
            day = graph.anchor - timedelta(days=age - turn)
            out.append(Message(
                box="sent" if mine else "inbox", message_id=msg_id("personal", key, len(out)),
                sender=_address(sender), to=_address(to), subject=("Re: " if turn else "") + subject,
                when=_at(stream, day), body=_text(_capital(text.format(**values)), sender.name.split()[0]),
                attachments=_paper(*paper, day, stream.pick(SLOTS["topic"])) if paper and not turn else (),
                role="personal"))
    return out


def _shadowed(graph: Graph, m: Message, taken) -> tuple:
    """(role, organisation, day, months, stamp, what it quotes) of the shadow of a message with a fact."""
    org = next(o for o in graph.orgs if o.name in m.sender + m.to + m.subject)
    # On the day of its message, whatever the age of other filler: no span of dates, at either end of the
    # mailbox or in its middle, then holds a message with a fact without its shadow.
    day = m.when.date()
    # The months its message names, for the words of the template and the edition of its attachment.
    named = list(dict.fromkeys(_MONTH_YEAR.findall(m.subject + "\n" + m.body))) or [_month(day)]
    # The message's own subject and body with every value left out, or a phrase would tell the two apart.
    like = (shadow.redact(m.subject, taken), shadow.redact(m.body, taken))
    return m.role, org, day, " and ".join(named), _stamp(m.when), like


def _noise_messages(graph: Graph, count: int, signal: list) -> list:
    """`count` messages from (or, for a few shadows, to) organisations: first a shadow for each message
    with a fact, then any. `count` must leave room for every shadow (`render_world` sees to it)."""
    stream = Stream(graph.seed, "noise#{}".format(graph.attempt))
    key = "{}#{}".format(graph.seed, graph.attempt)
    noisy = [o for o in graph.orgs if o.kind == "noise"]
    of_facts = [o for o in graph.orgs if o.kind != "noise"]
    shadows = stream.shuffle([m for m in signal if m.role in shadow.ROLES])
    taken = fact_dates(graph)
    me = _address(graph.me)
    out = []
    for i in range(count):
        attachments = ()
        like = None
        if i < len(shadows):
            like = _shadowed(graph, shadows[i], taken)
            org, day = like[1:3]
        else:
            org = stream.pick(of_facts if stream.below(_FACT_ORG_SHARE) == 0 else noisy)
            day = graph.anchor - timedelta(days=_NEWEST_AGE + stream.below(_OLDEST_AGE - _NEWEST_AGE + 1))
            if org.kind != "noise" and stream.below(2):
                # In the likeness of that organisation's mail, but of no message: nothing is quoted.
                like = (stream.pick(shadow.BY_KIND[org.kind]), org, day, _month(day), _stamp(day), None)
        # The shadow of a message the reader sent is itself sent, to the same organisation.
        sent = bool(like) and like[0] in shadow.SENT_ROLES
        if like:
            role, _, _, months, stamp, quoted = like
            subject, body, attachments = shadow.write(role, org, months, stamp, stream.pick(SLOTS["topic"]),
                                                      stream.pick, like=quoted, me=graph.me.name)
        else:
            subject, body = stream.pick(NOISE)
            values = _slots(stream, subject, body)
            values["org"] = org.name
            subject, body = _capital(subject.format(**values)), body.format(**values)
            if stream.below(_PAPER_SHARE) == 0:
                stem, title, called = stream.pick(PAPERS)
                body += "\nAttached: {}, {}.\n".format(called, _month(day))
                attachments = _paper(stem, "{}: {}".format(org.name, title), day, stream.pick(SLOTS["topic"]))
        out.append(Message(
            box="sent" if sent else "inbox", message_id=msg_id("noise", key, i),
            sender=me if sent else _address(org), to=_address(org) if sent else me, subject=subject,
            when=_at(stream, day), body=body, attachments=attachments, role="noise"))
    return out


def _personal_count(mail_size: int, signal: int) -> int:
    """How many of `mail_size` messages are personal, where `signal` of them carry facts."""
    return mail_size // _PERSONAL_SHARE


def _room(mail_size: int, signal: int) -> int:
    """How many messages are left for noise, the shadows among it."""
    return mail_size - signal - _personal_count(mail_size, signal)


def render_world(graph: Graph, mail_size: int) -> list:
    """`mail_size` messages for the graph, sorted by (when, message_id)."""
    signal = _signal_messages(graph)
    shadows = sum(m.role in shadow.ROLES for m in signal)
    if _room(mail_size, len(signal)) < shadows:
        # Without its shadow a message with a fact is found by one filter, and nothing would say so.
        fits = next(n for n in range(len(signal) + shadows, 2 * (len(signal) + shadows) + 1)
                    if _room(n, len(signal)) >= shadows)
        raise CannotBuild("mail_size {} is too small: the facts and their shadows need {} messages".format(
            mail_size, fits))
    personal = _personal_messages(graph, _personal_count(mail_size, len(signal)))
    noise = _noise_messages(graph, mail_size - len(signal) - len(personal), signal)
    return sorted(signal + personal + noise, key=lambda m: (m.when, m.message_id))
