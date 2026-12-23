"""Filler written in the likeness of the mail that carries facts, so that no cheap filter finds that mail.

Every message with a fact gets a shadow: a message from the organisation the fact is about (or, where
the reader wrote the message, from the reader to that organisation), with an
attachment whose name holds every part and every whole word of the fact's that is no identifier. It
is sent on the day of its message. Its subject begins with the subject of its message and its body
ends by quoting the body of its message, both with every value left out (`redact`). So whatever
selects the facts by sender, recipient, day, word, phrase or file name selects at least as much that
says nothing.

The same templates, without a quote, also make mail that shadows no message (`mail` sends some from
each organisation of the facts).

Data and three functions. The rules in `filler` hold for what a template says in its own words, and
for the attachments: no identifier, amount, place or full date, and nothing that says the reader
booked, was sent or paid anything. A guide to reading a bill is not a bill. What is quoted does say
such things, but of nothing: it has no identifier, amount or place, and its dates are no dates of
the facts.
"""
from __future__ import annotations

import re
from datetime import date, timedelta
from functools import lru_cache

from . import forms, pdf
from .facts import BOOKING_SHAPE, INVOICE_SHAPE, PLACES, CannotBuild, Org

# What a value is left out of: its letters and digits. Its length and its marks stay.
_LETTER_OR_DIGIT = re.compile("[A-Za-z0-9]")


def _shape_pattern(shape: str) -> str:
    """The pattern of an identifier's form: "A" is a capital, "9" a digit, anything else itself."""
    return "".join({"A": "[A-Z]", "9": "[0-9]"}.get(c, re.escape(c)) for c in shape)


@lru_cache(maxsize=None)
def _value(places: bool, shapes: tuple):
    """The pattern of what `redact` leaves out: an invoice number, a booking reference, an identifier
    of one of the further `shapes`, an amount, and (with `places`) a place: longer places first, so
    that none is cut short by another that begins alike."""
    forms_of_identifiers = [_shape_pattern(shape) for shape in (INVOICE_SHAPE, BOOKING_SHAPE) + shapes]
    names = [r"\b{}\b".format(re.escape(place)) for place in sorted(PLACES, key=len, reverse=True)]
    return re.compile("|".join(forms_of_identifiers + [forms.AMOUNT.pattern] + (names if places else [])))


def other_day(day: date, taken) -> date:
    """Another day of the same month that is not in `taken`: the next free one, going round at the month's end.

    A quoted date must never be a date of the facts, or filler would state a value some key holds.
    """
    first = day.replace(day=1)
    length = ((first + timedelta(days=32)).replace(day=1) - first).days
    for step in range(1, length):
        found = first + timedelta(days=(day.day - 1 + step) % length)
        if found not in taken:
            return found
    raise CannotBuild("every other day of {:%B %Y} is a date of the facts".format(day))


def _blank(found) -> str:
    """One value left out: "_" for each of its letters and digits, "HB-22914" -> "__-_____".

    The length and the marks stay, because the mail server's subject and sender filters take "_" for
    any one character: a filter written for the form of a value then finds the blank as well. The
    currency before an amount stays too, "AUD _,___.__": it is a word like any other, and of the mail
    with facts only one message of a world has it outside a PDF.
    """
    value = found.group()
    kept = forms.CURRENCY if value.startswith(forms.CURRENCY) else ""
    return kept + _LETTER_OR_DIGIT.sub("_", value[len(kept):])


def redact(text: str, taken, places: bool = True, shapes: tuple = ()) -> str:
    """The text with every value a key could hold left out.

    Identifiers, amounts and places lose their letters and digits (`_blank`). A full date becomes
    another day of its month that is not in `taken` (the dates of the facts), so the text still has a
    date where it had one. A month without a day, a time of day and every other word stay as they are.

    The mail's keys hold places, so the mail leaves them out. A web page is about a place the way it is
    about an organisation, and no web key holds one: its shadows pass `places=False` and keep them.
    `shapes` names further forms of identifier to leave out (the web's permit numbers).
    """
    def moved(found) -> str:
        return forms.fmt_date(other_day(forms.read_date(found), taken))

    return forms.DATE.sub(moved, _value(places, tuple(shapes)).sub(_blank, text))


# Role of the message with the fact -> templates of (subject, body, the attachment's name without its
# month, the attachment's title, how the subject goes on after that of the message it shadows).
# A bill's file is named "bill-<month>.pdf" and no more, so its shadows' names end in that (`write`).
_BILL = (
    ("{org}: your guide to reading a bill, for {months}",
     "Hello,\n\nYour guide to the parts of a bill is attached, in the edition for {months}.\n"
     "It is general advice and concerns no account.\n\nKind regards,\n{org}\n",
     "how-to-read-a-bill", "How to read a bill", ", explained line by line"),
    ("{org}: bill wording explained, your edition for {months}",
     "Hello,\n\nWhat is a standing charge, and why does a bill have one? The leaflet for {months} is\n"
     "attached, and your questions are welcome.\n\nKind regards,\n{org}\n",
     "words-on-a-bill", "The words on a bill, explained", ": the words on it, explained"),
    ("{org}: your view on how a bill is laid out, survey for {months}",
     "Hello,\n\nOur survey for {months} is attached. It asks for your view on two ways to lay out a bill.\n"
     "The samples in it are blank.\n\nKind regards,\n{org}\n",
     "layouts-for-a-bill", "Survey: two layouts for a bill", ": two ways to lay it out, a survey"),
    ("{org}: opening hours for {months}, and your tips for a smaller bill",
     "Hello,\n\nThe opening hours of our counter for {months} have not changed. Also attached is a sheet of\n"
     "tips for a smaller bill, for your notice board.\n\nKind regards,\n{org}\n",
     "tips-for-a-smaller-bill", "Small habits, smaller bill", ": tips for a smaller one"),
)
_INVOICE = (
    ("Invoice wording: a guide from {org} for {months}",
     "Hello,\n\nPlease find attached our guide to the wording of an invoice. It explains what payment terms are\n"
     "and how the day by which something is due is counted. The edition is for {months}.\n\n"
     "Kind regards,\n{org}\n",
     "invoice-wording-guide", "The wording of an invoice", ": the wording of such a message, explained"),
    ("Invoice fraud: a notice from {org} for {months}",
     "Hello,\n\nPlease find attached our notice on invoice fraud, for {months}. A stranger who says that payment\n"
     "is due at once, by whatever means, deserves a second look.\n\nKind regards,\n{org}\n",
     "invoice-fraud-notice", "Invoice fraud: what to look out for", ": how to tell such a message from a forgery"),
    ("Invoice templates for small clubs, from {org} for {months}",
     "Hello,\n\nPlease find attached a blank invoice for clubs that write theirs by hand. It shows where to say how\n"
     "payment is made and when it is due. This one is for {months}.\n\nKind regards,\n{org}\n",
     "invoice-club-template", "A blank invoice for small clubs", ": a blank one for small clubs"),
)
# Written by the reader to an organisation, as the invoices the reader sends are.
_INVOICE_SENT = (
    ("Invoice wording: my notes for {org}, {months}",
     "Hello,\n\nPlease find attached my notes on the wording of an invoice, as promised at the open day. They are\n"
     "general and ask for nothing. The edition is for {months}.\n\nRegards,\n{me}\n",
     "invoice-wording-notes", "Notes on the wording of an invoice", ": my notes on the wording"),
    ("Invoice layout: my comments for {org}, {months}",
     "Hello,\n\nPlease find attached my comments on the blank invoice layout you showed at the open day. The\n"
     "sample in it is blank. This is the edition for {months}.\n\nRegards,\n{me}\n",
     "invoice-layout-comments", "Comments on a blank invoice layout", ": my comments on the layout"),
)
_BOOKING = (
    ("Your booking questions answered: desk hours of {org} confirmed for {months}",
     "Hello,\n\nYour questions about tickets are answered in the sheet attached: what a booking reference is, what\n"
     "each leg of a journey means, and why departing early is wise. The desk opens at the usual\n"
     "time in {months}.\n\nSafe travels,\n{org}\n",
     "ticket-question-sheet", "Questions about tickets, answered", ": how to read such a line"),
    ("Your booking desk at {org}: new counter confirmed for {months}",
     "Hello,\n\nThe desk moves to a new counter in {months}. The sheets attached are for your fridge door: how tickets\n"
     "are read, where a booking reference is printed, and what to do at the gate when a leg is departing\n"
     "late.\n\nSafe travels,\n{org}\n",
     "ticket-reading-guide", "How to read a ticket", ": what the desk can tell you"),
    ("Your booking options with {org}: timetable for {months} confirmed",
     "Hello,\n\nThe timetable for {months} is confirmed. Notes on tickets are attached for your convenience: how to\n"
     "quote a booking reference, how to change a leg, and when to be at the gate before departing.\n\n"
     "Safe travels,\n{org}\n",
     "ticket-desk-notes", "Notes on tickets", ": notes on such messages"),
)
_TEMPLATES = {
    "bill": _BILL,
    "invoice": _INVOICE,
    "invoice_fwd": _INVOICE,
    "invoice_sent": _INVOICE_SENT,
    "invoice_reminder": (
        ("Reminder: the invoice survey of {org} is open for {months}",
         "Hello,\n\nThis is a reminder that our survey on the design of an invoice is open for {months}. Replies\n"
         "were due last week, and late ones are welcome. The questions are attached.\n\nKind regards,\n{org}\n",
         "invoice-design-survey", "Survey: the design of an invoice", ": our survey on such notes is still open"),),
    "invoice_receipt": (
        ("Receipt for goods, invoice for work? {org} explains, {months}",
         "Hello,\n\nThank you for reading our notes. The one attached, for {months}, has been written to explain when\n"
         "an invoice is used and when a receipt. The postage on our reply card is paid.\n\n"
         "Kind regards,\n{org}\n",
         "invoice-or-receipt", "An invoice or a receipt?", ": when one is sent, explained"),),
    "booking": _BOOKING,
    "booking_copy": _BOOKING,
    "booking_reminder": (
        ("About your booking profile with {org}: sign-in help for {months}",
         "Hello,\n\nPlease check that the details in your profile are up to date. Why records of a booking are kept on\n"
         "file, and for how long, is explained in the notes on tickets attached, for {months}.\n\n{org}\n",
         "ticket-profile-help", "Your profile and your data", ": how long details are kept"),),
}
# The lines of an attachment, by the word in its name that says what it is about.
_ABOUT = {
    "bill": ("The top of the page says who sent it and which weeks it covers.",
             "A standing charge does not depend on use; the rest does.",
             "The samples in this sheet are blank and belong to nobody."),
    "invoice": ("An invoice says who asks, for what, and until when.",
                "Terms count from the day of issue unless they say otherwise.",
                "This sheet is general advice; it asks for nothing."),
    "ticket": ("Each leg has a line of its own: from where, to where, and when.",
               "Come early, and keep the sheet dry.",
               "This sheet is general advice and is valid for no journey."),
}

# What the sender says, in words of its own, before it quotes the message it shadows: a postscript. Each
# says that the values are left out: a reader must be able to tell the quote from a message that counts.
_LEAD = ("P.S. For comparison, this is how a genuine message of this kind from us reads. Every particular\n"
         "is left out, so it is not one:")
_LEADS = {
    "invoice_fwd": ("P.S. Friends who pass our mail on often add a note like the one below. Every particular\n"
                    "is left out:"),
    "invoice_sent": ("P.S. For your files, this is how my own covering note reads. Every particular is left out,\n"
                     "so it stands for nothing:"),
}

# The roles that have a shadow, those the reader sends, and those an organisation of each kind sends of
# its own accord.
ROLES = tuple(_TEMPLATES)
SENT_ROLES = ("invoice_sent",)
BY_KIND = {"utility": ("bill",), "trade": ("invoice", "invoice_reminder", "invoice_receipt"),
           "transport": ("booking", "booking_reminder")}


def _quote(text: str) -> str:
    """The text as a quote: "> " before every line, so that none can be taken for a line of the sender's."""
    return "".join("> {}\n".format(line) if line else ">\n" for line in text.rstrip("\n").split("\n"))


def write(role: str, org: Org, months: str, stamp: str, topic: str, pick, like=None, me: str = "") -> tuple:
    """(subject, body, attachments) of a shadow.

    `months` is as text; `stamp` is yyyy-mm; `pick` chooses a template. `like` is the redacted
    (subject, body) of the message it shadows, or None for mail that shadows none. `me` is the reader's
    name, which signs the mail of `SENT_ROLES`.

    The attachment is named "<stem but for its last word> <last word>-<stamp>.pdf", with a space: the
    mail server's text search takes "bill-2026-11.pdf" for one word and would not find it inside
    "how-to-read-a-bill-2026-11.pdf", so a bill's whole file name would find the bills alone.
    """
    subject, body, stem, title, ending = pick(_TEMPLATES[role])
    subject, body = (text.format(org=org.name, months=months, me=me) for text in (subject, body))
    if like is not None:
        subject = like[0] + ending
        body += "\n{}\n\n{}".format(_LEADS.get(role, _LEAD), _quote(like[1]))
    about = next(word for word in stem.split("-") if word in _ABOUT)
    lines = [org.name, title, "Edition: " + months, ""] + list(_ABOUT[about])
    lines += ["", "On the back: a few words on {}.".format(topic)]
    lead, _, last = stem.rpartition("-")
    return subject, body, (("{} {}-{}.pdf".format(lead, last, stamp), pdf.write(lines)),)
