"""Find values in the free text of an answer.

Only values are looked for, never wording. Answers are written by language models, so every
function first levels the text: typographic dashes and spaces become the plain ones, and the
Markdown marks that can sit inside a value are removed.
"""
# Forms that are deliberately not read (a choice, not an oversight):
#   - a decimal comma, "1.284,37": the mail states amounts as "AUD 1,284.37";
#   - the first day of a range, "14-16 December": only the day beside the month is read.
from __future__ import annotations

import re
import unicodedata
from datetime import date
from typing import Optional

from .families import Value

# Every dash or hyphen a model may write for "-".
_DASHES = {ord(c): "-" for c in "\u2010\u2011\u2012\u2013\u2014\u2015\u2212\ufe58\ufe63\uff0d"}
# Bold and code marks, which can fall inside a value: "**14** December", "AUD **1,284**.37".
_MARKS = re.compile(r"\*|`|__")
# A backslash that escapes punctuation: "HB\-22914".
_ESCAPE = re.compile(r"\\(?=[^\w\s])")

# A run of digits with any "." or "," between them: a number, or something that is not one.
_CHUNK = re.compile(r"[0-9]+(?:[.,][0-9]+)*")
# A comma that cannot group thousands, so it separates two numbers: one not followed by exactly three
# digits, or one after a decimal part.
_LIST_COMMA = re.compile(r",(?![0-9]{3}(?![0-9]))|(?<=\.[0-9]),|(?<=\.[0-9][0-9]),")
# A whole amount: thousands in groups of three or not at all, then at most two decimals.
_AMOUNT = re.compile(r"(?P<whole>[0-9]{1,3}(?:,[0-9]{3})+|[0-9]+)(?:\.(?P<cents>[0-9]{1,2}))?")
# With a single space as the thousands separator: the first group, then each later one.
_FIRST_GROUP = re.compile(r"[0-9]{1,3}")
_NEXT_GROUP = re.compile(r"[0-9]{3}(?:\.[0-9]{1,2})?")

_MONTHS = ("january", "february", "march", "april", "may", "june", "july", "august", "september",
           "october", "november", "december")
_NAMES = "|".join(_MONTHS) + "|" + "|".join(m[:3] for m in _MONTHS) + "|sept"
_MONTH = re.compile(r"\b(?P<month>" + _NAMES + r")\b", re.IGNORECASE)
# Between the words of a date: spaces, or one line break.
_GAP = r"(?:[ \t]+|[ \t]*\n[ \t]*)"
_ORDINAL = r"(?:st|nd|rd|th)?"
# A four-digit year of this or the last century, and not the start of an amount.
_YEAR = r"(?:,?" + _GAP + r"(?P<year>(?:19|20)[0-9]{2})(?![0-9]|[.,][0-9]))?"
# "14 ", "14th of " just before a month name. The day is not the tail of a longer number.
_DAY_BEFORE = re.compile(
    r"(?<![^\W_])(?<![0-9][.,:])(?P<day>[0-9]{1,2})" + _ORDINAL + r"(?:" + _GAP + r"of)?" + _GAP + r"\Z",
    re.IGNORECASE)
# " 2026" just after a month name that had its day before it.
_YEAR_AFTER = re.compile(r"\.?" + _YEAR)
# " 14", " 14th, 2026", " the 14th" just after a month name. "the" needs the ordinal after it.
_DAY_AFTER = re.compile(
    r"\.?" + _GAP + r"(?:the" + _GAP + r"(?=[0-9]{1,2}(?:st|nd|rd|th)))?" + r"(?P<day>[0-9]{1,2})" + _ORDINAL + r"(?![^\W_]|[.,:/][0-9])" + _YEAR,
    re.IGNORECASE)
_ISO = re.compile(r"(?<![0-9])(?P<year>[0-9]{4})-(?P<month>[0-9]{2})-(?P<day>[0-9]{2})(?![0-9])")
# DD/MM/YYYY and DD.MM.YYYY, the day always first.
_NUMERIC = re.compile(
    r"(?<![0-9])(?<![0-9][./])(?P<day>[0-9]{1,2})(?P<sep>[./])(?P<month>[0-9]{1,2})(?P=sep)"
    r"(?P<year>[0-9]{4})(?![0-9]|[./][0-9])")
# DD-MM-YYYY. A pattern of its own, so that a hyphen still joins two slashed dates into a range.
_HYPHENED = re.compile(
    r"(?<![0-9])(?<![0-9][./-])(?P<day>[0-9]{1,2})-(?P<month>[0-9]{1,2})-(?P<year>[0-9]{4})(?![0-9]|-[0-9])")
_YEAR_FIRST = re.compile(
    r"(?<![0-9])(?<![0-9][./-])(?P<year>[0-9]{4})/(?P<month>[0-9]{2})/(?P<day>[0-9]{2})(?![0-9]|/[0-9])")
# 14-Dec-2026.
_HYPHENED_WORDED = re.compile(
    r"(?<![^\W_])(?<![0-9][.,:/-])(?P<day>[0-9]{1,2})-(?P<month>" + _NAMES + r")-(?P<year>[0-9]{4})(?![0-9])",
    re.IGNORECASE)


def _level(text: str) -> str:
    """The text with plain dashes and spaces, and without bold, code or escape marks."""
    text = text.translate(_DASHES)
    text = "".join(" " if unicodedata.category(c) == "Zs" else c for c in text)
    return _ESCAPE.sub("", _MARKS.sub("", text))


def _cents(number: str) -> Optional[int]:
    """The amount this number states, in cents; None if it is not an amount."""
    found = _AMOUNT.fullmatch(number)
    if not found:
        return None
    whole = int(found["whole"].replace(",", ""))
    return whole * 100 + int((found["cents"] or "").ljust(2, "0"))


def _numbers(chunk: str) -> list:
    """The numbers one run of digits, points and commas holds."""
    out = []
    for piece in _LIST_COMMA.split(chunk):
        # "2026,300": the comma is followed by three digits but cannot group four before it.
        out += [piece] if _AMOUNT.fullmatch(piece) else piece.split(",")
    return out


def amounts_in(text: str) -> set[int]:
    """Every amount the text states, in cents. A sign, a currency or a "%" beside it is ignored."""
    text = _level(text)
    chunks = list(_CHUNK.finditer(text))
    found = {_cents(n) for chunk in chunks for n in _numbers(chunk.group())}
    # "1 284.37" is one number or two, so both readings count.
    for start, first in enumerate(chunks):
        if not _FIRST_GROUP.fullmatch(first.group()):
            continue
        joined, end = first.group(), first.end()
        for chunk in chunks[start + 1:]:
            if text[end:chunk.start()] != " " or not _NEXT_GROUP.fullmatch(chunk.group()):
                break
            joined, end = joined + chunk.group(), chunk.end()
            found.add(_cents(joined))
            if "." in joined:
                break
    found.discard(None)
    return found


def _real(year: Optional[int], month: int, day: int) -> bool:
    """Whether there is such a day; without a year, in any year."""
    try:
        date(2000 if year is None else year, month, day)
    except ValueError:
        return False
    return True


def _month_number(name: str) -> int:
    """1 to 12 for a month's name, full or short."""
    return 1 + [m[:3] for m in _MONTHS].index(name[:3].lower())


def _worded_dates(text: str) -> list:
    """The dates that name their month: "14 December 2026" and "December 14, 2026"."""
    out = []
    for name in _MONTH.finditer(text):
        month = _month_number(name["month"])
        # Far enough back for "14th of ".
        before = _DAY_BEFORE.search(text, max(0, name.start() - 16), name.start())
        day_first = None
        if before:
            year = _YEAR_AFTER.match(text, name.end())["year"]
            day_first = (year, month, before["day"])
        after = _DAY_AFTER.match(text, name.end())
        month_first = (after["year"], month, after["day"]) if after else None
        # One name, one date: the reading with a year, else the day before the month.
        readings = [r for r in (day_first, month_first) if r]
        if not readings:
            continue
        year, _, day = next((r for r in readings if r[0]), readings[0])
        # "you 2 may go" is the verb, not the month.
        if name["month"] == "may" and not year:
            continue
        out.append((int(year) if year else None, month, int(day)))
    return out


def dates_in(text: str) -> set[tuple[Optional[int], int, int]]:
    """Every date the text states as (year or None, month, day). Impossible dates are left out."""
    text = _level(text)
    found = [(int(m["year"]), int(m["month"]), int(m["day"]))
             for pattern in (_ISO, _NUMERIC, _HYPHENED, _YEAR_FIRST) for m in pattern.finditer(text)]
    found += [(int(m["year"]), _month_number(m["month"]), int(m["day"]))
              for m in _HYPHENED_WORDED.finditer(text)]
    found += _worded_dates(text)
    return {d for d in found if _real(*d)}


def _stands_alone(word: str, text: str) -> bool:
    """Whether the word is in the text, case ignored, with no letter or digit against it."""
    return re.search(r"(?<![^\W_])" + re.escape(word) + r"(?![^\W_])", text, re.IGNORECASE) is not None


def has_id(text: str, ident: str) -> bool:
    return _stands_alone(_level(ident), _level(text))


def has_name(text: str, name: str) -> bool:
    return _stands_alone(" ".join(_level(name).split()), " ".join(_level(text).split()))


def states(text: str, value: Value) -> bool:
    """Whether the text states this value. A date without a year states that day of any year."""
    if value.kind == "amount":
        return value.value in amounts_in(text)
    if value.kind == "date":
        wanted = date.fromisoformat(str(value.value))
        found = dates_in(text)
        return any((year, wanted.month, wanted.day) in found for year in (wanted.year, None))
    if value.kind == "id":
        return has_id(text, str(value.value))
    if value.kind == "name":
        return has_name(text, str(value.value))
    raise ValueError("unknown kind of value: {!r}".format(value.kind))
