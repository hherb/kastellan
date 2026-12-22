"""Messages as mbox bytes that localmail imports, the same on every run.

localmail takes a message's internal date from the envelope line, so it is
written in UTC with no offset, a fixed delay after the `Date` header. Nothing
here reads a clock or the locale.
"""
from __future__ import annotations

import email.utils
import hashlib
from dataclasses import dataclass
from datetime import datetime, timedelta
from email.message import EmailMessage

DELIVERY_DELAY = timedelta(seconds=90)
ENVELOPE_SENDER = "sender@example.com"

# Spelled out because strftime's names follow the locale.
_WEEKDAYS = ("Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun")
_MONTHS = ("Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec")


@dataclass(frozen=True)
class Message:
    box: str  # "inbox" or "sent"
    message_id: str
    sender: str
    to: str
    subject: str
    when: datetime  # aware, UTC
    body: str
    attachments: tuple = ()  # of (file name, bytes)
    role: str = "noise"


def _envelope(when: datetime) -> bytes:
    at = when + DELIVERY_DELAY
    return "From {} {} {} {:02d} {:02d}:{:02d}:{:02d} {:04d}\n".format(
        ENVELOPE_SENDER, _WEEKDAYS[at.weekday()], _MONTHS[at.month - 1],
        at.day, at.hour, at.minute, at.second, at.year).encode("ascii")


def _refuse_from_lines(lines: list, message_id: str) -> None:
    """A line starting "From " would be read as the start of the next message."""
    for line in lines:
        if line.startswith(b"From "):
            raise ValueError("{}: a line starts with 'From ': {!r}".format(message_id, line))


def render(msg: Message) -> bytes:
    """One mbox entry: the envelope line and the message, with `\\n` line endings."""
    if msg.when.utcoffset() != timedelta(0):
        raise ValueError("{}: `when` must be an aware UTC time, got {!r}".format(msg.message_id, msg.when))
    _refuse_from_lines(msg.body.encode("utf-8").splitlines(), msg.message_id)

    mail = EmailMessage()
    mail["From"] = msg.sender
    mail["To"] = msg.to
    mail["Subject"] = msg.subject
    mail["Date"] = email.utils.format_datetime(msg.when)
    mail["Message-ID"] = msg.message_id
    mail.set_content(msg.body)
    for name, data in msg.attachments:
        subtype = "pdf" if name.endswith(".pdf") else "octet-stream"
        mail.add_attachment(data, maintype="application", subtype=subtype, filename=name)
    if msg.attachments:
        # The library's own boundary is random.
        mail.set_boundary("kb" + hashlib.sha256(msg.message_id.encode("utf-8")).hexdigest()[:24])

    wire = mail.as_bytes()
    # Again on the output: transfer encoding can wrap a long line just before "From ".
    _refuse_from_lines(wire.splitlines(), msg.message_id)
    return _envelope(msg.when) + wire


def write_box(messages, path) -> int:
    """Write the messages in order, each followed by a blank line. Returns how many."""
    count = 0
    with open(path, "wb") as out:
        for msg in messages:
            out.write(render(msg) + b"\n")
            count += 1
    return count
