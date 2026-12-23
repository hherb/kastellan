"""The one form in which the mail states an amount and a date, written and read back.

The generator writes every amount as "AUD 1,284.37" and every date as "14 December 2026", so one
pattern each finds them again in a text it wrote.
"""
from __future__ import annotations

import re
from datetime import date

# Spelled out because strftime's names follow the locale.
MONTHS = ("January", "February", "March", "April", "May", "June", "July", "August", "September", "October",
          "November", "December")

# What stands before every amount, and an amount as `fmt_amount` writes it.
CURRENCY = "AUD "
AMOUNT = re.compile(CURRENCY + r"[0-9][0-9,]*\.[0-9]{2}")
# A date as `fmt_date` writes it: groups day, month name, year.
DATE = re.compile(r"(?<![0-9])([0-9]{1,2}) (" + "|".join(MONTHS) + r") ([0-9]{4})(?![0-9])")


def fmt_amount(cents: int) -> str:
    """The one form in which a mail states an amount: "AUD 1,284.37". For cents >= 0."""
    return "{}{:,}.{:02d}".format(CURRENCY, cents // 100, cents % 100)


def fmt_date(d: date) -> str:
    """The one form in which a mail states a date: "14 December 2026"."""
    return "{} {} {}".format(d.day, MONTHS[d.month - 1], d.year)


def read_date(found) -> date:
    """The date of one match of `DATE`. A day its month does not have raises ValueError."""
    return date(int(found.group(3)), 1 + MONTHS.index(found.group(2)), int(found.group(1)))
