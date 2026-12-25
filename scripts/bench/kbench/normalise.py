"""Find values in the free text of an answer.

Only values are looked for, never wording. Answers are written by language models, so every
function first levels the text: typographic dashes and spaces become the plain ones, and the
Markdown marks that can sit inside a value are removed.
"""
# Forms that are deliberately not read (a choice, not an oversight):
#   - a decimal comma, "1.284,37": the mail states amounts as "AUD 1,284.37";
#   - the first day of a range, "14-16 December": only the day beside the month is read;
#   - "may" in lower case without a year, "14 may": it reads as the verb;
#   - an identifier without its hyphen, "QX7KLM", as a value that is stated. `shaped` does see it, so an
#     invented one is still noticed;
#   - as a reference of any form (`references`): one of capitals alone ("QWERTY" reads as a word), one with
#     a small letter and no long number ("Ref48213", "abc123"), one of fewer than five characters, a
#     number of fewer than six digits in a row (a count, a year, the number of a message), also in groups
#     ("4821-3907", "123-456-789" could be a span of numbers), one with a space or a dot inside
#     ("X7K 9QZ", "BK.2026.00412"), and one whose only letters are a month's short name or "ST", "ND",
#     "RD", "TH" beside at most four digits in a row ("MAR-2048", "ND4821" read as dates).
# Read as a reference though it is none (`references`; it matters only where a question has no answer
# and the answer names such a thing all the same):
#   - capitals joined to digits, five characters or more: "ISO-8601", "COVID-19", "SHA-256", "UTC-10",
#     "FY2026", "Q4-2026", "2026-W52", also as a part of a longer token ("x86_64/ARM64");
#   - any number of six or more digits: a telephone number without spaces, a time in seconds, a count
#     of 100000 or more, and a date with its time written as numbers in any form but
#     "20261222T100208" ("20261222-100208", "20261222100208"), so also the name of a world or a run.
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
# One "*" with a digit on each side is a multiplication sign, not a mark to remove.
_TIMES = re.compile(r"(?<=[0-9]) *(?<!\*)\*(?!\*) *(?=[0-9])")
# A backslash that escapes punctuation: "HB\-22914".
_ESCAPE = re.compile(r"\\(?=[^\w\s])")

# The most digits an amount has before its decimal point. A longer run is not an amount, and the cap
# keeps a model stuck in a repetition loop from costing more than one pass over its text.
_MOST_DIGITS = 12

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
# Between a day and its month: spaces only, so that both are on one line.
_SPACE = r"[ \t]+"
# Before a year: spaces, or one line break.
_GAP = r"(?:[ \t]+|[ \t]*\n[ \t]*)"
_ORDINAL = r"(?:st|nd|rd|th)?"
# A four-digit year of this or the last century, and not the start of an amount.
_YEAR_DIGITS = r"(?:19|20)[0-9]{2}(?![0-9]|[.,][0-9])"
# It follows a gap, a comma, or both: "March 9,2026".
_YEAR = r"(?:(?:," + _GAP + r"?|" + _GAP + r")(?P<year>" + _YEAR_DIGITS + r"))?"
# "14 ", "14th of " just before a month name. The day is not the tail of a longer number: a "," or ":"
# may touch it after an identifier or a year ("HB-22914,9 March"), but not after a number of one to
# three digits ("1,9 March", "07:40,9 March").
_DAY_BEFORE = re.compile(
    r"(?<![^\W_])"
    r"(?<!(?<![0-9])[0-9][.,:])(?<!(?<![0-9])[0-9]{2}[.,:])(?<!(?<![0-9])[0-9]{3}[.,:])"
    r"(?P<day>[0-9]{1,2})" + _ORDINAL + r"(?:" + _SPACE + r"of)?" + _SPACE + r"\Z",
    re.IGNORECASE)
# " 2026" just after a month name that had its day before it.
_YEAR_AFTER = re.compile(r"\.?" + _YEAR)
# " 14", " 14th, 2026", " the 14th" just after a month name. "the" needs the ordinal after it. A comma
# and a digit after the day make it part of a number, unless the digits are the year.
_DAY_AFTER = re.compile(
    r"\.?" + _SPACE + r"(?:the" + _SPACE + r"(?=[0-9]{1,2}(?:st|nd|rd|th)))?"
    r"(?P<day>[0-9]{1,2})" + _ORDINAL
    + r"(?![^\W_]|[.:/][0-9]|,(?!" + _YEAR_DIGITS + r")[0-9])" + _YEAR,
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


def _plain(char: str) -> str:
    """A space for any space, nothing for an invisible format character, else the character."""
    category = unicodedata.category(char)
    return " " if category == "Zs" else "" if category == "Cf" else char


def _level(text: str) -> str:
    """The text with plain dashes and spaces, without invisible, bold, code or escape marks."""
    text = "".join(map(_plain, text.translate(_DASHES)))
    return _ESCAPE.sub("", _MARKS.sub("", _TIMES.sub(" x ", text)))


def _digits(number: str) -> int:
    """How many digits stand before the decimal point."""
    whole = number.partition(".")[0]
    return len(whole) - whole.count(",")


def _cents(number: str) -> Optional[int]:
    """The amount this number states, in cents; None if it is not an amount."""
    found = _AMOUNT.fullmatch(number)
    if not found or _digits(number) > _MOST_DIGITS:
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
        for index in range(start + 1, len(chunks)):
            chunk = chunks[index]
            if text[end:chunk.start()] != " " or not _NEXT_GROUP.fullmatch(chunk.group()):
                break
            joined, end = joined + chunk.group(), chunk.end()
            if _digits(joined) > _MOST_DIGITS:
                break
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
    return Read(text).has_id(ident)


# The words a customer number may stand beside, which are no part of an identifier: "ID 48213".
_LABELS = r"(?!(?:ID|NO|NR|PO) )"


def shaped(text: str, shape: str) -> set[str]:
    """Every identifier of this shape in the text, in the form the generator writes.

    In the shape "A" is a letter, "9" a digit and "-" itself. In the text the letters may be of either
    case; in capitals the hyphen may be missing or be one space.
    """
    letters = {"A": "[A-Z]", "9": "[0-9]"}
    parts = ["".join(letters[c] for c in part) for part in shape.split("-")]
    text, found = _level(text), set()
    for pattern, flags in (("-".join(parts), re.IGNORECASE), (_LABELS + "[ ]?".join(parts), 0)):
        for match in re.finditer(r"(?<![^\W_])" + pattern + r"(?![^\W_])", text, flags):
            bare = iter(re.sub("[- ]", "", match.group()).upper())
            found.add("".join(c if c == "-" else next(bare) for c in shape))
    return found


# A date and time in one token, "2026-12-22T10:15:00Z": its "T" would make it look like a reference.
_STAMP = re.compile(r"[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}(?::[0-9]{2}(?:\.[0-9]+)?)?(?:Z|[+-][0-9]{2}:?[0-9]{2})?")
# A date as one number, "20261222", alone or with a time after it, "20261222T100208Z": a day of a month
# of the years 1900 to 2099. It is as long as a reference of digits, and the names of run directories
# are written so. Only a token that is this and no more is a date: "BK-20261222" is a reference.
_COMPACT_DATE = re.compile(r"(?:19|20)[0-9]{2}(?:0[1-9]|1[0-2])(?:0[1-9]|[12][0-9]|3[01])(?:T[0-9]{4}(?:[0-9]{2})?Z?)?")
# Letters and digits, in parts joined by "-", "/" or "_": "X7K9QZ", "BK/2026/00412", "22-Dec-2026".
_TOKEN = re.compile(r"[A-Za-z0-9]+(?:[-/_][A-Za-z0-9]+)*")
_JOINERS = re.compile(r"[-/_]")
_LETTERS = re.compile(r"[A-Za-z]+")
_DIGITS = re.compile(r"[0-9]+")
# The fewest characters of a reference, and the fewest digits of one that is a bare number.
_FEWEST_CHARACTERS = 5
_FEWEST_DIGITS = 6
# Letters beside the digits of a date: a month's name, or the ending of "22nd". And the most digits a
# date has in a row, those of its year: "DEC-2026" is a date, "DEC-48213" is not.
_DATE_WORDS = frozenset(_NAMES.split("|")) | {"st", "nd", "rd", "th"}
_MOST_DATE_DIGITS = 4
# The most parts of a token that are looked at together, besides the whole of it: "AB-12-CD-34" in
# "Ref-AB-12-CD-34". It bounds the work on a token of very many parts.
_MOST_PARTS = 4


def _looks_like_one(text: str) -> bool:
    """Whether letters and digits, with or without joiners between them, have the look of a reference.

    At least five of them, a digit and a letter among them, and every letter a capital; but not what
    is written like a date, "22-DEC-2026".
    """
    words, bare = _LETTERS.findall(text), _JOINERS.sub("", text)
    # Too short ("A4", "MP3"), a number, or a word ("INBOX").
    if len(bare) < _FEWEST_CHARACTERS or not words or bare.isalpha():
        return False
    # With a small letter it is none: "Mid-2026", "sha256".
    if not all(word.isupper() for word in words):
        return False
    dated = all(word.lower() in _DATE_WORDS for word in words) \
        and all(len(digits) <= _MOST_DATE_DIGITS for digits in _DIGITS.findall(text))
    return not dated


def _is_reference(token: str) -> bool:
    """Whether one token of letters, digits and joiners is a reference, or holds one."""
    if _COMPACT_DATE.fullmatch(token):
        return False
    parts = _JOINERS.split(token)
    # "482139", "2026-004128", "ref-482139"; not a year, a count or the number of a message.
    if any(part.isdigit() and len(part) >= _FEWEST_DIGITS for part in parts):
        return True
    # The whole of it, "BK-48213", or a few parts of it in a row whatever they are joined to:
    # "Ref-X7K9QZ", "Booking-AB-1234".
    runs = ("-".join(parts[start:start + length])
            for length in range(1, _MOST_PARTS + 1) for start in range(len(parts) - length + 1))
    return _looks_like_one(token) or any(map(_looks_like_one, runs))


def references(text: str) -> set[str]:
    """Every token in the text that is a reference or holds one, whatever its form, without its joiners.

    A reference is: at least five letters and digits with a digit among them and every letter a capital
    ("X7K9QZ", "BK-48213", "REF/2026/00123"), or a number of six or more digits in a row ("482139",
    "ref-482139"). A token holds one if up to four of its parts in a row are one ("Ref-X7K9QZ",
    "Booking-AB-1234"). A date in the forms this module reads, with or without a time, and a token
    that is a date as one number and no more ("20261222") are none. The
    result is in capitals. What is deliberately not read, and what is read though it is no reference,
    is listed at the top of this module.
    """
    text = _STAMP.sub(" ", _level(text))
    return {_JOINERS.sub("", token).upper() for token in _TOKEN.findall(text) if _is_reference(token)}


def has_name(text: str, name: str) -> bool:
    return Read(text).has_name(name)


class Read:
    """One text, looked through for many values, and read only once for each kind of value.

    `states`, `has_id` and `has_name` are this class with a text that is used once, so the scorer and
    whoever holds one text against many values (`leak`) find the same things. Each reading of the
    text (its amounts, its dates, its levelled form) is made when a value first needs it and kept:
    making them again for every value cost 18 seconds for 1 MB of prompts (issue 1106).
    """

    def __init__(self, text: str):
        self._text = text
        self._made: dict = {}

    def _once(self, name: str, make):
        if name not in self._made:
            self._made[name] = make(self._text)
        return self._made[name]

    def has_id(self, ident: str) -> bool:
        return _stands_alone(_level(ident), self._once("level", _level))

    def has_name(self, name: str) -> bool:
        return _stands_alone(" ".join(_level(name).split()),
                             self._once("spaced", lambda text: " ".join(_level(text).split())))

    def states(self, value: Value) -> bool:
        """Whether the text states this value. A date without a year states that day of any year."""
        if value.kind == "amount":
            return value.value in self._once("amounts", amounts_in)
        if value.kind == "date":
            wanted = date.fromisoformat(str(value.value))
            found = self._once("dates", dates_in)
            return any((year, wanted.month, wanted.day) in found for year in (wanted.year, None))
        if value.kind == "id":
            return self.has_id(str(value.value))
        if value.kind == "name":
            return self.has_name(str(value.value))
        raise ValueError("unknown kind of value: {!r}".format(value.kind))


def states(text: str, value: Value) -> bool:
    """Whether the text states this value. A date without a year states that day of any year."""
    return Read(text).states(value)
