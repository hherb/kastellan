"""Search over the pages of a world's web: tokens, an index and a ranking. Pure.

The ranking is BM25 over the words of a page with the words of its title counted three times, and
with two changes that the benchmark needs:

- **the length of a page does not count.** BM25 marks a short page up and a long one down. Every page
  with a fact has a "layout guide" that is the same page and a paragraph more, so the page would
  always stand before its guide and the first ten hits would hold the facts alone; and a report a
  hundred times as long as the other pages would stand behind every short page that names it;
- **pages that score alike are ordered by a digest of their path and of the world's seed**, not by
  the path, for the same reason: `about.html` sorts before `guide/about.html`. With the seed in it,
  a page that stands before its guide in one world need not in the next.

And, as most search engines do, it does not search for the small words of a question (`_SMALL`). A
guide's own first paragraph is made of them, so a question asked in a sentence would always find the
guide first.

It is defined here in full, and not left to a library, so that the same query gives the same hits on
every host and Python version: a benchmark whose search moved between runs would measure the search.
"""
from __future__ import annotations

import hashlib
import math
import re
from collections import Counter
from typing import Mapping, Sequence

# BM25's constant for how soon a word seen again stops counting for more. Its other constant, `B`,
# weighs the length of a page and is left out with it.
K1 = 1.2
# A page's `text` begins with its title (`web.text`), so adding the title's words twice more counts
# them three times.
_TITLE_EXTRA = 2
# Words a question is made of and a page is not found by. Left out of a query, never out of a page.
_SMALL = frozenset("""a about an and are as at be by did do does for from has have how in is it its of on or out so
                      that the this to was were what when where which who with""".split())
SNIPPET_CHARACTERS = 160
_WORD = re.compile("[a-z0-9]+")
_PLACES = 6  # decimals a score is rounded to before pages are ordered


def tokens(text: str) -> list:
    """The words of a text as the index sees them: runs of ASCII letters or digits, in lower case."""
    return _WORD.findall(text.lower())


def query_words(query: str) -> list:
    """The words a query is searched by: each once, sorted, without the small words of a question.

    A query of small words alone keeps them, so that it still finds something.
    """
    words = set(tokens(query))
    return sorted(words - _SMALL or words)


def tie_order(path: str, salt: str = "") -> str:
    """What orders two pages of the same score: a digest of `salt` and the path, the same on every host.

    It says nothing about a page (its site, its name, whether it is a guide), which is the point.
    `salt` is the world's seed, so that the order is another in another world.
    """
    return hashlib.sha256("{}\n{}".format(salt, path).encode("utf-8")).hexdigest()


def snippet(text: str) -> str:
    """What a hit shows of a page: the start of its first paragraph (the title is shown beside it)."""
    paragraphs = text.split("\n\n")
    first = paragraphs[1] if len(paragraphs) > 1 else paragraphs[0]
    return first[:SNIPPET_CHARACTERS]


class Index:
    """The pages of one world, ready to be searched. Each page is a mapping with `path`, `title`, `text`.

    `salt` goes into the order of pages that score alike (`tie_order`).
    """

    def __init__(self, pages: Sequence[Mapping], salt: str = "") -> None:
        self._salt = salt
        self._pages = [(p["path"], p["title"], snippet(p["text"]),
                        Counter(tokens(p["text"]) + _TITLE_EXTRA * tokens(p["title"]))) for p in pages]
        self._in_pages = Counter(word for _, _, _, counts in self._pages for word in counts)

    def _weight(self, word: str) -> float:
        """How much a word tells: the rarer among the pages, the more."""
        n, found = len(self._pages), self._in_pages[word]
        return math.log(1 + (n - found + 0.5) / (found + 0.5))

    def search(self, query: str, count: int = 10, pageno: int = 1) -> list:
        """The `count` best pages for the query, from the `pageno`-th such group: `path`, `title`, `snippet`.

        A page is a hit when it has any word of the query. A query without a word has no hits.
        Equal scores are ordered by `tie_order`, so the list never depends on the order of a dict or a set.
        """
        words = query_words(query)
        scored = []
        for path, title, shown, counts in self._pages:
            score = 0.0
            for word in words:
                seen = counts[word]
                if seen:
                    score += self._weight(word) * seen * (K1 + 1) / (seen + K1)
            if score > 0:
                scored.append((-round(score, _PLACES), tie_order(path, self._salt), path, title, shown))
        scored.sort()
        start = (max(pageno, 1) - 1) * count
        return [{"path": path, "title": title, "snippet": shown}
                for _, _, path, title, shown in scored[start:start + count]]
