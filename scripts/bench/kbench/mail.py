"""The fact graph rendered as mail.

The signal messages carry the facts and their traps; personal threads and noise
fill the world up to the size asked for. Every signal message has the id
`msg_id` gives for its fact, so an answer key can name the messages it rests on.

The mail server's keyword search does not look inside PDFs, so whatever a
question could start from is also in a subject, a sender, a body or a file name.
Noise and personal mail hold no identifier and no amount.
"""
from __future__ import annotations

import hashlib
from datetime import date, datetime, time, timedelta, timezone

from . import pdf
from .facts import Bill, Booking, Graph, Invoice
from .mbox import Message
from .rng import Stream

# Spelled out because strftime's names follow the locale.
_MONTHS = ("January", "February", "March", "April", "May", "June", "July", "August", "September", "October",
           "November", "December")

# Messages are timed between these two, both included, in minutes from midnight UTC.
_FIRST_MINUTE = 9 * 60
_LAST_MINUTE = 15 * 60

# Personal and noise mail is this many days older than the anchor: 4 days to 18 months.
_NEWEST_AGE = 4
_OLDEST_AGE = 546

_PERSONAL_SHARE = 10  # one message in this many

# (subject, opening message, answers in turn). No places, dates, amounts or codes.
_THREADS = (
    ("Dinner this weekend?",
     "Are you free for dinner this weekend? I was thinking of trying that {dish} recipe.",
     ("That sounds lovely. Shall I bring {thing}?",
      "Yes please, {thing} would be perfect.",
      "Done. See you then.")),
    ("Photos from the {outing}",
     "I finally sorted the photos from the {outing}. Remind me to show you the funny ones.",
     ("Please do! I still laugh about the {mishap}.",
      "The {mishap} is in there, do not worry.",
      "Excellent. I will put the kettle on.")),
    ("Can I borrow your {tool}?",
     "Could I borrow your {tool} for a few days? Mine has given up.",
     ("Of course. It is in the shed, come by whenever suits.",
      "Thank you, I will look after it.",
      "No rush bringing it back.")),
    ("Book recommendation",
     "I have just finished a very good {genre} novel you would enjoy. Want it next?",
     ("Yes, I need something new to read.",
      "I will drop it round with {thing}.",
      "You are too kind.")),
    ("Help with the {chore}",
     "Any chance of a hand with the {chore}? Many hands and all that.",
     ("Happy to. I can manage a morning.",
      "Brilliant. Lunch is on me.",
      "In that case I will stay the afternoon too.")),
    ("How is the {plant} going?",
     "How is the {plant} I gave you? Mine is looking a bit sorry for itself.",
     ("Thriving, surprisingly. Try less water.",
      "I will. I may have been too keen.",
      "Bring it over if it gets worse.")),
)

_SLOTS = {
    "dish": ("mushroom risotto", "fish pie", "lentil soup", "lamb stew", "vegetable curry", "apple crumble"),
    "thing": ("a salad", "some bread", "dessert", "the good cheese", "a bottle of something", "biscuits"),
    "outing": ("picnic", "garden party", "beach walk", "quiz night", "choir concert", "working bee"),
    "mishap": ("runaway umbrella", "collapsing chair", "seagull incident", "burnt sausages", "muddy dog"),
    "tool": ("hedge trimmer", "ladder", "wheelbarrow", "sewing machine", "drill", "pasta maker"),
    "genre": ("detective", "science fiction", "historical", "adventure", "comic"),
    "chore": ("fence", "garage clear-out", "compost heap", "bookshelves", "gutter clearing"),
    "plant": ("lemon tree", "fern", "tomato seedling", "succulent", "rosemary"),
    "topic": ("slow cooking", "winter gardens", "local history", "beginner crafts", "night skies",
              "house plants", "board games", "bird watching", "sourdough", "watercolours", "tide pools",
              "mending clothes"),
    "event": ("open day", "members evening", "swap meet", "workshop", "story hour", "demonstration",
              "tasting", "guided tour"),
    "goods": ("gift sets", "seasonal favourites", "everyday basics", "new arrivals", "clearance items",
              "starter kits", "staff picks"),
    "percent": ("10", "15", "20", "25", "30"),
    "change": ("opening hours", "privacy notice", "membership terms", "loyalty program", "website",
               "contact preferences"),
}

# Newsletters, offers and notifications: (subject, body).
_NOISE = (
    ("{org} newsletter: {topic}",
     "Hello,\n\nThis issue is all about {topic}. We also look back at our last {event}\n"
     "and share a few {goods} our team has been enjoying.\n\nWarm wishes,\n{org}\n"),
    ("What's new: {topic} and more",
     "Dear reader,\n\nOur next {event} has a theme of {topic}. Everyone is welcome,\n"
     "so bring a friend along.\n\n{org}\n"),
    ("{percent} percent off {goods}",
     "For a short time, take {percent} percent off our {goods}.\nAsk at the counter or look online.\n\n"
     "{org}\n\nTo stop these offers, reply with unsubscribe.\n"),
    ("An invitation to our {event}",
     "You are invited to our {event}. Expect {topic}, friendly faces\n"
     "and {percent} percent off {goods} on the day.\n\n{org}\n"),
    ("We have updated our {change}",
     "This is an automated notification.\n\nWe have updated our {change}. There is nothing you need to do.\n\n"
     "{org}\n"),
    ("Reminder: our {event} is coming up",
     "Just a note that our {event} on {topic} is coming up soon.\nSpaces are limited.\n\n{org}\n"),
)


def fmt_amount(cents: int) -> str:
    """The one form in which a mail states an amount: "AUD 1,284.37". For cents >= 0."""
    return "AUD {:,}.{:02d}".format(cents // 100, cents % 100)


def fmt_date(d: date) -> str:
    """The one form in which a mail states a date: "14 December 2026"."""
    return "{} {} {}".format(d.day, _MONTHS[d.month - 1], d.year)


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


def _booking(signal: _Signal, booking: Booking, ticket: tuple) -> None:
    org, ref = booking.org, booking.ref
    # Only the first destination: the later ones are found by reading.
    subject = "Your booking to {}".format(booking.legs[0].dest)
    body = _text("Hello,", "Booking reference {}. Your tickets are attached.".format(ref),
                 "\n".join(_legs(booking)), "Safe travels,\n" + org.name)
    signal.add("booking", ref, booking.booked_on, org, subject + " is confirmed", body, (ticket,))
    for n in range(booking.copies - 1):
        signal.add("booking_copy", ref, booking.booked_on + timedelta(days=n + 1), org,
                   subject + ": another copy", body, (ticket,), n=n)
    # A reminder may come long after the trip, so it must not speak of it as ahead.
    for n, day in enumerate(booking.reminders):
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
    """A value for each slot the templates name, drawn in the order of `_SLOTS`."""
    return {name: stream.pick(values) for name, values in _SLOTS.items()
            if any("{" + name + "}" in template for template in templates)}


def _personal_messages(graph: Graph, count: int) -> list:
    """`count` messages in short threads between the person and the contacts."""
    stream = Stream(graph.seed, "personal#{}".format(graph.attempt))
    key = "{}#{}".format(graph.seed, graph.attempt)
    out: list = []
    while len(out) < count:
        subject, opening, answers = stream.pick(_THREADS)
        length = 2 + stream.below(len(answers))
        texts = (opening,) + answers[:length - 1]
        values = _slots(stream, subject, *texts)
        subject = subject.format(**values)
        contact = stream.pick(graph.contacts)
        i_start = stream.below(2)
        # One message a day, the last of them old enough.
        oldest = _NEWEST_AGE + length - 1
        age = oldest + stream.below(_OLDEST_AGE - oldest + 1)
        for turn, text in enumerate(texts[:count - len(out)]):
            mine = turn % 2 != i_start
            sender, to = (graph.me, contact) if mine else (contact, graph.me)
            out.append(Message(
                box="sent" if mine else "inbox", message_id=msg_id("personal", key, len(out)),
                sender=_address(sender), to=_address(to), subject=("Re: " if turn else "") + subject,
                when=_at(stream, graph.anchor - timedelta(days=age - turn)),
                body=_text(text.format(**values), sender.name.split()[0]), role="personal"))
    return out


def _noise_messages(graph: Graph, count: int) -> list:
    stream = Stream(graph.seed, "noise#{}".format(graph.attempt))
    key = "{}#{}".format(graph.seed, graph.attempt)
    senders = [o for o in graph.orgs if o.kind == "noise"]
    to = _address(graph.me)
    out = []
    for i in range(count):
        org = stream.pick(senders)
        subject, body = stream.pick(_NOISE)
        values = _slots(stream, subject, body)
        values["org"] = org.name
        age = _NEWEST_AGE + stream.below(_OLDEST_AGE - _NEWEST_AGE + 1)
        out.append(Message(
            box="inbox", message_id=msg_id("noise", key, i), sender=_address(org), to=to,
            subject=subject.format(**values), when=_at(stream, graph.anchor - timedelta(days=age)),
            body=body.format(**values), role="noise"))
    return out


def render_world(graph: Graph, mail_size: int) -> list:
    """`mail_size` messages for the graph, sorted by (when, message_id)."""
    signal = _signal_messages(graph)
    if len(signal) > mail_size:
        raise ValueError("mail_size {} is too small: the facts alone need {} messages".format(
            mail_size, len(signal)))
    personal = _personal_messages(graph, min(mail_size // _PERSONAL_SHARE, mail_size - len(signal)))
    noise = _noise_messages(graph, mail_size - len(signal) - len(personal))
    return sorted(signal + personal + noise, key=lambda m: (m.when, m.message_id))
