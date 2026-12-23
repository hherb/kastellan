"""Search over the pages of a world's web: tokens, an index and a ranking. Pure.

The ranking is BM25 over the words of a page, with the words of its title counted three times. It is
defined here in full, and not left to a library, so that the same query gives the same hits on every
host and Python version: a benchmark whose search moved between runs would measure the search.
"""
from __future__ import annotations

import math
import re
from collections import Counter
from typing import Mapping, Sequence

# The usual BM25 constants.
K1 = 1.2
B = 0.75
# A page's `text` begins with its title (`web.text`), so adding the title's words twice more counts
# them three times.
_TITLE_EXTRA = 2
SNIPPET_CHARACTERS = 160
_WORD = re.compile("[a-z0-9]+")
_PLACES = 6  # decimals a score is rounded to before pages are ordered


def tokens(text: str) -> list:
    """The words of a text as the index sees them: runs of ASCII letters or digits, in lower case."""
    return _WORD.findall(text.lower())


def snippet(text: str) -> str:
    """What a hit shows of a page: the start of its first paragraph (the title is shown beside it)."""
    paragraphs = text.split("\n\n")
    first = paragraphs[1] if len(paragraphs) > 1 else paragraphs[0]
    return first[:SNIPPET_CHARACTERS]


class Index:
    """The pages of one world, ready to be searched. Each page is a mapping with `path`, `title`, `text`."""

    def __init__(self, pages: Sequence[Mapping]) -> None:
        self._pages = [(p["path"], p["title"], snippet(p["text"]),
                        Counter(tokens(p["text"]) + _TITLE_EXTRA * tokens(p["title"]))) for p in pages]
        lengths = [sum(counts.values()) for _, _, _, counts in self._pages]
        self._mean_length = sum(lengths) / len(lengths) if lengths else 0.0
        self._in_pages = Counter(word for _, _, _, counts in self._pages for word in counts)

    def _weight(self, word: str) -> float:
        """How much a word tells: the rarer among the pages, the more."""
        n, found = len(self._pages), self._in_pages[word]
        return math.log(1 + (n - found + 0.5) / (found + 0.5))

    def search(self, query: str, count: int = 10, pageno: int = 1) -> list:
        """The `count` best pages for the query, from the `pageno`-th such group: `path`, `title`, `snippet`.

        A page is a hit when it has any word of the query. A query without a word has no hits.
        Equal scores are ordered by path, so the list never depends on the order of a dict or a set.
        """
        words = sorted(set(tokens(query)))
        scored = []
        for path, title, shown, counts in self._pages:
            length = sum(counts.values())
            score = 0.0
            for word in words:
                seen = counts[word]
                if seen:
                    score += self._weight(word) * seen * (K1 + 1) / (
                        seen + K1 * (1 - B + B * length / self._mean_length))
            if score > 0:
                scored.append((-round(score, _PLACES), path, title, shown))
        scored.sort()
        start = (max(pageno, 1) - 1) * count
        return [{"path": path, "title": title, "snippet": shown} for _, path, title, shown in scored[start:start + count]]
