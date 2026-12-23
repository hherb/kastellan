"""Messages as mbox bytes that localmail imports, the same on every run.

localmail takes a message's internal date from the envelope line, so it is
written in UTC with no offset, a fixed delay after the `Date` header. Nothing
here reads a clock or the locale.

The MIME is written by hand, not by the `email` package, whose header folding
and transfer-encoding choices differ between Python versions. Nothing is folded
or re-encoded: a value that would need it is refused.
"""
from __future__ import annotations

import base64
import hashlib
from dataclasses import dataclass
from datetime import datetime, timedelta

DELIVERY_DELAY = timedelta(seconds=90)
ENVELOPE_SENDER = "sender@example.com"
MAX_LINE = 998  # bytes, without the line ending (RFC 5322 section 2.1.1)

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


def _date(when: datetime) -> str:
    """The RFC 5322 form of a UTC time."""
    return "{}, {:02d} {} {:04d} {:02d}:{:02d}:{:02d} +0000".format(
        _WEEKDAYS[when.weekday()], when.day, _MONTHS[when.month - 1], when.year,
        when.hour, when.minute, when.second)


def _header(name: str, value: str, message_id: str) -> bytes:
    """One unfolded header line."""
    line = "{}: {}".format(name, value)
    if "\r" in line or "\n" in line:
        problem = "has a line break"
    elif any(ord(c) > 127 for c in line):
        problem = "is not ASCII"
    elif len(line) > MAX_LINE:
        problem = "is over {} characters".format(MAX_LINE)
    else:
        return line.encode("ascii") + b"\n"
    raise ValueError("{!r}: header {} {}".format(message_id, name, problem))


def _body(body: str, message_id: str) -> bytes:
    """The body as UTF-8, checked line by line and otherwise untouched."""
    data = body.encode("utf-8")
    if b"\r" in data:
        raise ValueError("{}: the body has a carriage return".format(message_id))
    for line in data.split(b"\n"):
        # It would be read as the start of the next message.
        if line.startswith(b"From "):
            raise ValueError("{}: a body line starts with 'From ': {!r}".format(message_id, line))
        if len(line) > MAX_LINE:
            raise ValueError("{}: a body line is over {} bytes".format(message_id, MAX_LINE))
    return data


def _attachment(name: str, data: bytes, message_id: str) -> bytes:
    """The headers and base64 body of one attachment part."""
    if '"' in name or "\\" in name:
        raise ValueError("{}: an attachment name cannot hold a quote or backslash: {!r}".format(message_id, name))
    kind = "application/pdf" if name.endswith(".pdf") else "application/octet-stream"
    return b"".join((
        _header("Content-Type", '{}; name="{}"'.format(kind, name), message_id),
        _header("Content-Disposition", 'attachment; filename="{}"'.format(name), message_id),
        _header("Content-Transfer-Encoding", "base64", message_id),
        b"\n",
        base64.encodebytes(data),
    ))


def render(msg: Message) -> bytes:
    """One mbox entry: the envelope line and the message, with `\n` line endings."""
    if msg.when.utcoffset() != timedelta(0):
        raise ValueError("{}: `when` must be an aware UTC time, got {!r}".format(msg.message_id, msg.when))

    head = b"".join(_header(name, value, msg.message_id) for name, value in (
        ("Message-ID", msg.message_id),
        ("Date", _date(msg.when)),
        ("From", msg.sender),
        ("To", msg.to),
        ("Subject", msg.subject),
        ("MIME-Version", "1.0"),
    ))
    text = (b'Content-Type: text/plain; charset="utf-8"\n'
            b"Content-Transfer-Encoding: 8bit\n\n") + _body(msg.body, msg.message_id)

    if not msg.attachments:
        if not text.endswith(b"\n"):
            text += b"\n"
        return _envelope(msg.when) + head + text

    boundary = "kb" + hashlib.sha256(msg.message_id.encode("ascii")).hexdigest()[:24]
    delimiter = b"--" + boundary.encode("ascii")
    out = [_envelope(msg.when), head,
           _header("Content-Type", 'multipart/mixed; boundary="{}"'.format(boundary), msg.message_id),
           # The newline before a delimiter belongs to it, so the body reads back exactly.
           b"\n", delimiter, b"\n", text, b"\n"]
    for name, data in msg.attachments:
        out += [delimiter, b"\n", _attachment(name, data, msg.message_id)]
    out += [delimiter, b"--\n"]
    return b"".join(out)


def write_box(messages, path) -> int:
    """Write the messages in order, each followed by a blank line. Returns how many."""
    count = 0
    with open(path, "wb") as out:
        for msg in messages:
            out.write(render(msg) + b"\n")
            count += 1
    return count
