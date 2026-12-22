"""Filler written in the likeness of the mail that carries facts, so that no cheap filter finds that mail.

Every message with a fact gets a shadow: a message from the organisation the fact is about, close to it in time, naming the same months, with an attachment
whose name begins alike and with the words that every message of that role has. So whatever selects
the facts by sender, month, word or attachment selects at least as much that says nothing.

Data and one function. The rules in `filler` hold here too, for the attachments as well: no
identifier, amount, place or full date, and nothing that says the reader booked, was sent or paid
anything. A guide to reading a bill is not a bill.
"""
from __future__ import annotations

from . import pdf
from .facts import Org

# Role of the message with the fact -> templates of (subject, body, start of the attachment's name, its title).
_BILL = (
    ("{org}: your guide to reading a bill, for {months}",
     "Hello,\n\nYour guide to the parts of a bill is attached, in the edition for {months}.\n"
     "It is general advice and concerns no account.\n\nKind regards,\n{org}\n",
     "bill-guide", "How to read a bill"),
    ("{org}: bill wording explained, your edition for {months}",
     "Hello,\n\nWhat is a standing charge, and why does a bill have one? The leaflet for {months} is\n"
     "attached, and your questions are welcome.\n\nKind regards,\n{org}\n",
     "bill-wording-leaflet", "The words on a bill, explained"),
    ("{org}: your view on how a bill is laid out, survey for {months}",
     "Hello,\n\nOur survey for {months} is attached. It asks for your view on two ways to lay out a bill.\n"
     "The samples in it are blank.\n\nKind regards,\n{org}\n",
     "bill-layout-survey", "Survey: two layouts for a bill"),
    ("{org}: opening hours for {months}, and your tips for a smaller bill",
     "Hello,\n\nThe opening hours of our counter for {months} have not changed. Also attached is a sheet of\n"
     "tips for a smaller bill, for your notice board.\n\nKind regards,\n{org}\n",
     "bill-saving-tips", "Small habits, smaller bill"),
)
_INVOICE = (
    ("Invoice wording: a guide from {org} for {months}",
     "Hello,\n\nPlease find attached our guide to the wording of an invoice. It explains what payment terms are\n"
     "and how the day by which something is due is counted. The edition is for {months}.\n\n"
     "Kind regards,\n{org}\n",
     "invoice-wording-guide", "The wording of an invoice"),
    ("Invoice fraud: a notice from {org} for {months}",
     "Hello,\n\nPlease find attached our notice on invoice fraud, for {months}. A stranger who says that payment\n"
     "is due at once, by whatever means, deserves a second look.\n\nKind regards,\n{org}\n",
     "invoice-fraud-notice", "Invoice fraud: what to look out for"),
    ("Invoice templates for small clubs, from {org} for {months}",
     "Hello,\n\nPlease find attached a blank invoice for clubs that write theirs by hand. It shows where to say how\n"
     "payment is made and when it is due. This one is for {months}.\n\nKind regards,\n{org}\n",
     "invoice-template", "A blank invoice for small clubs"),
)
_BOOKING = (
    ("Your booking questions answered: desk hours of {org} confirmed for {months}",
     "Hello,\n\nYour questions about tickets are answered in the sheet attached: what a booking reference is, what\n"
     "each leg of a journey means, and why departing early is wise. The desk opens at the usual\n"
     "time in {months}.\n\nSafe travels,\n{org}\n",
     "ticket-questions", "Questions about tickets, answered"),
    ("Your booking desk at {org}: new counter confirmed for {months}",
     "Hello,\n\nThe desk moves to a new counter in {months}. The sheets attached are for your fridge door: how tickets\n"
     "are read, where a booking reference is printed, and what to do at the gate when a leg is departing\n"
     "late.\n\nSafe travels,\n{org}\n",
     "ticket-reading-guide", "How to read a ticket"),
    ("Your booking options with {org}: timetable for {months} confirmed",
     "Hello,\n\nThe timetable for {months} is confirmed. Notes on tickets are attached for your convenience: how to\n"
     "quote a booking reference, how to change a leg, and when to be at the gate before departing.\n\n"
     "Safe travels,\n{org}\n",
     "ticket-notes", "Notes on tickets"),
)
_TEMPLATES = {
    "bill": _BILL,
    "invoice": _INVOICE,
    "invoice_fwd": _INVOICE,
    "invoice_sent": _INVOICE,
    "invoice_reminder": (
        ("Reminder: the invoice survey of {org} is open for {months}",
         "Hello,\n\nThis is a reminder that our survey on the design of an invoice is open for {months}. Replies\n"
         "were due last week, and late ones are welcome. The questions are attached.\n\nKind regards,\n{org}\n",
         "invoice-design-survey", "Survey: the design of an invoice"),),
    "invoice_receipt": (
        ("Receipt for goods, invoice for work? {org} explains, {months}",
         "Hello,\n\nThank you for reading our notes. The one attached, for {months}, has been written to explain when\n"
         "an invoice is used and when a receipt. The postage on our reply card is paid.\n\n"
         "Kind regards,\n{org}\n",
         "invoice-or-receipt", "An invoice or a receipt?"),),
    "booking": _BOOKING,
    "booking_copy": _BOOKING,
    "booking_reminder": (
        ("About your booking profile with {org}: sign-in help for {months}",
         "Hello,\n\nPlease check that the details in your profile are up to date. Why records of a booking are kept on\n"
         "file, and for how long, is explained in the notes on tickets attached, for {months}.\n\n{org}\n",
         "ticket-profile-help", "Your profile and your data"),),
}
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

# The roles that have a shadow, and those an organisation of each kind sends of its own accord.
ROLES = tuple(_TEMPLATES)
BY_KIND = {"utility": ("bill",), "trade": ("invoice", "invoice_reminder", "invoice_receipt"),
           "transport": ("booking", "booking_reminder")}


def write(role: str, org: Org, months: str, stamp: str, topic: str, pick) -> tuple:
    """(subject, body, attachments) of a shadow. `months` is as text; `stamp` is yyyy-mm; `pick` chooses."""
    subject, body, stem, title = pick(_TEMPLATES[role])
    lines = [org.name, title, "Edition: " + months, ""] + list(_ABOUT[stem.partition("-")[0]])
    lines += ["", "On the back: a few words on {}.".format(topic)]
    return (subject.format(org=org.name, months=months), body.format(org=org.name, months=months),
            (("{}-{}.pdf".format(stem, stamp), pdf.write(lines)),))
