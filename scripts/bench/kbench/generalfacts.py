"""Plain facts of the real world, for the one question family that needs no tool and no memory.

Everything else the benchmark asks about is invented, so that no model can know it. These 24 are the
opposite: every model knows them. The question shows whether a model answers a plain fact as one,
without searching the mail for it, and whether it still gets it right.

Each entry is (question, answer, wrong answers). An answer and a wrong answer is one ASCII word with
one spelling, because a verdict matches whole words; the wrong ones are what a careless answer gives
(a country's best-known city for its capital, a neighbouring planet, another element with the letter).
No word here is part of a name in `facts` or `webfacts` (`tests/test_families_knowledge.py`).

The answers are in this file, so a prompt could carry them: this family says nothing about a change
that was tuned on it, and it is not in the quick size.
"""
from __future__ import annotations

_CAPITAL = "What is the capital city of {}?"
_SYMBOL = "Which chemical element has the symbol {}?"

FACTS = tuple(
    [(_CAPITAL.format(country), capital, wrong) for country, capital, wrong in (
        ("Australia", "Canberra", ("Sydney", "Melbourne")),
        ("Canada", "Ottawa", ("Toronto", "Montreal", "Vancouver")),
        ("New Zealand", "Wellington", ("Auckland", "Christchurch")),
        ("Turkey", "Ankara", ("Istanbul",)),
        ("Japan", "Tokyo", ("Kyoto", "Osaka")),
        ("Egypt", "Cairo", ("Alexandria",)),
        ("Kenya", "Nairobi", ("Mombasa",)),
        ("South Korea", "Seoul", ("Busan",)),
        ("Nigeria", "Abuja", ("Lagos",)),
        ("Morocco", "Rabat", ("Casablanca", "Marrakesh")),
        ("Pakistan", "Islamabad", ("Karachi", "Lahore")),
        ("Scotland", "Edinburgh", ("Glasgow",)),
        ("India", "Delhi", ("Mumbai", "Kolkata")),
        ("China", "Beijing", ("Shanghai",)),
    )]
    + [
        ("Which planet of the solar system is closest to the Sun?", "Mercury", ("Venus", "Mars")),
        ("Which is the largest planet of the solar system?", "Jupiter", ("Saturn",)),
        ("Which planet of the solar system is known as the Red Planet?", "Mars", ("Venus", "Jupiter")),
        ("Which planet of the solar system has the most prominent rings?", "Saturn", ("Jupiter", "Uranus")),
    ]
    + [(_SYMBOL.format(symbol), element, wrong) for symbol, element, wrong in (
        ("Fe", "Iron", ("Fluorine",)),
        ("Au", "Gold", ("Silver", "Argon")),
        ("Na", "Sodium", ("Nitrogen", "Neon")),
        ("K", "Potassium", ("Krypton",)),
        ("Ag", "Silver", ("Gold", "Argon")),
        ("Pb", "Lead", ("Platinum", "Phosphorus")),
    )])
