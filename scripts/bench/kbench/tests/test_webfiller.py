"""No cheap search may set the pages that state facts apart from the rest of a world's web."""
from __future__ import annotations

import re
import unittest
from collections import Counter
from datetime import date
from functools import lru_cache

from kbench import facts, forms, web, webfacts, webfiller

ANCHOR = date(2026, 12, 22)
SEEDS = (1, 2, 3, 4, 5, 6, 11)

PERMIT = re.compile(r"[A-Z]{2}-[0-9]{4}-[A-Z]")
AMOUNT = re.compile(r"(?<=AUD )[0-9][0-9,]*\.[0-9]{2}")  # its digits; "AUD" is a word like any other
FULL_DATE = re.compile(r"\b[0-9]{1,2} ((?:" + "|".join(forms.MONTHS) + r") [0-9]{4})\b")
VALUE = "\x00"
LONGEST_PHRASE = 3  # words

# What does set a page with facts apart, and has to: filler that levelled these would state a fact.
EXCEPTIONS = {
    "a permit number": "a question asks for one, and any other is a wrong answer",
    "the digits of an amount, 'AUD 1,284.37'": "it would be a price or a part of a sum",
    "the day in a full date": "a shadow states another day of the same month, never a date of the facts",
}


@lru_cache(maxsize=None)
def world(seed):
    graph = facts.build_graph(seed, ANCHOR)
    found = webfacts.build(graph)
    return graph, found, webfiller.render(graph, found)


def phrases(text):
    """Every run of one to three words in the text, in lower case, but for those that hold a value.

    The day of a full date reads "0", whichever day it is.
    """
    text = AMOUNT.sub(VALUE, PERMIT.sub(VALUE, FULL_DATE.sub(r"0 \1", text)))
    found = re.findall(r"[a-z]+|[0-9]+|" + VALUE, text.lower())
    runs = (found[i:i + n] for n in range(1, LONGEST_PHRASE + 1) for i in range(len(found) - n + 1))
    return {" ".join(run) for run in runs if VALUE not in run}


def page_phrases(one):
    """The phrases of a page: those of its title and of each paragraph. No phrase runs from one into
    the next, because a title and a paragraph are separate elements of the page."""
    return set().union(*(phrases(block) for block in (one.title,) + one.paragraphs))


class SizeTest(unittest.TestCase):
    def test_the_world_has_about_270_pages_on_27_sites(self):
        for seed in SEEDS:
            _, _, pages = world(seed)
            self.assertTrue(250 <= len(pages) <= 350, len(pages))
            # 15 organisations of the facts, 8 without, the gazetteer, the comparison site, the council, the news.
            self.assertEqual(len({p.site for p in pages}), 27)
            self.assertEqual(Counter(p.role for p in pages)["fact"], 51)
            self.assertEqual(Counter(p.role for p in pages)["long"], 3)
            self.assertEqual(Counter(p.role for p in pages)["shadow"], 54)

    def test_pages_are_sorted_and_paths_are_unique_and_plain(self):
        for seed in SEEDS:
            _, _, pages = world(seed)
            paths = [p.path for p in pages]
            self.assertEqual(paths, sorted(set(paths)))
            for path in paths:
                self.assertRegex(path, r"\A[a-z0-9-]+(/[a-z0-9-]+)*\.html\Z")

    def test_every_page_is_ascii_html_with_three_paragraphs_or_more(self):
        _, _, pages = world(11)
        for found in pages:
            web.html(found).encode("ascii")
            self.assertGreaterEqual(len(found.paragraphs), 3, found.path)
            self.assertGreaterEqual(len(web.text(found)), 200, found.path)
            if found.role != "long":
                self.assertLessEqual(len(web.text(found)), 12 * 1024, found.path)

    def test_the_same_world_gives_the_same_web(self):
        graph, found, pages = world(4)
        self.assertEqual(webfiller.render(facts.build_graph(4, ANCHOR), webfacts.build(graph)), pages)


class NoValueTest(unittest.TestCase):
    def test_no_page_without_facts_states_a_value(self):
        for seed in SEEDS:
            graph, found, pages = world(seed)
            taken = facts.fact_dates(graph) | webfacts.fact_dates(found)
            self.assertGreater(len(taken), 100)
            self.assertEqual(webfiller.taken_dates(graph, found), taken)
            for one in pages:
                if one.role in ("fact", "long"):
                    continue
                text = web.text(one)
                self.assertIsNone(PERMIT.search(text), one.path)
                self.assertIsNone(AMOUNT.search(text), one.path)
                self.assertIsNone(re.search("AUD [0-9]", text), one.path)
                for day in forms.DATE.finditer(text):
                    self.assertNotIn(forms.read_date(day), taken, (one.path, day.group()))

    def test_no_page_without_facts_states_an_identifier_of_the_mail(self):
        for seed in SEEDS:
            graph, _, pages = world(seed)
            for one in pages:
                text = web.text(one)
                for ident in [i.number for i in graph.invoices] + [b.ref for b in graph.bookings]:
                    self.assertNotIn(ident, text, one.path)


class LevelTest(unittest.TestCase):
    def test_every_fact_page_has_its_shadow_on_the_same_site(self):
        for seed in SEEDS:
            _, _, pages = world(seed)
            by_path = {p.path: p for p in pages}
            for one in pages:
                if one.role in ("fact", "long"):
                    site, _, name = one.path.rpartition("/")
                    shadow = by_path["{}/guide/{}".format(site, name)]
                    self.assertEqual(shadow.role, "shadow")
                    self.assertEqual(shadow.site, one.site)
                    self.assertEqual(shadow.title, one.title + ": layout guide")
                    self.assertIn("left out", shadow.paragraphs[0])
            self.assertEqual(sum(p.role == "shadow" for p in pages), sum(p.role in ("fact", "long") for p in pages))

    def test_every_phrase_of_a_fact_page_is_on_as_many_pages_without_facts(self):
        for seed in SEEDS:
            _, _, pages = world(seed)
            with_facts = Counter(p for one in pages if one.role == "fact" for p in page_phrases(one))
            without = Counter(p for one in pages if one.role in ("shadow", "filler")
                              for p in page_phrases(one) if p in with_facts)
            self.assertGreater(len(with_facts), 300)
            short = sorted(p for p, count in with_facts.items() if without[p] < count)
            self.assertEqual(short, [], seed)

    def test_a_phrase_is_made_of_words_and_holds_no_value(self):
        found = phrases("Skylark Airways has been trading since 14 October 2019. Permit HB-2291-K, AUD 5.07 per test")
        self.assertLessEqual({"skylark airways", "trading since 0", "0 october 2019", "per test", "permit"}, found)
        self.assertFalse([p for p in found if re.search("hb|2291|14|5|07|\x00", p)])
        self.assertNotIn("permit aud", found)  # a value stood between the two

    def test_a_shadow_keeps_names_of_places_and_organisations(self):
        _, found, pages = world(11)
        by_path = {p.path: p for p in pages}
        for mark in found.landmarks:
            shadow = by_path["gazetteer/guide/{}.html".format(web.slug(mark.place))]
            self.assertIn(mark.place, web.text(shadow))
            self.assertIn(mark.operator.name, web.text(shadow))
            self.assertNotIn(forms.fmt_date(mark.opened), web.text(shadow))
        for operator in found.operators:
            shadow = by_path["{}/guide/about.html".format(operator.org.key)]
            self.assertIn("Its operating permit number is __-____-_.", shadow.paragraphs)
            self.assertNotIn(forms.fmt_date(operator.trading_since), web.text(shadow))
            self.assertRegex(web.text(shadow), "has been trading since [0-9]+ [A-Z][a-z]+ [0-9]{4}")

    def test_a_shadows_date_is_no_date_of_the_facts(self):
        one = web.page("x/about.html", "About X", ["Lead.", "X has been trading since 14 October 2019.", "End."],
                       "fact")
        shadow = webfiller.shadow_of(one, frozenset({date(2019, 10, 15), date(2019, 10, 16)}))
        self.assertEqual(shadow.path, "x/guide/about.html")
        self.assertEqual(shadow.paragraphs[1:], ("Lead.", "X has been trading since 17 October 2019.", "End."))

    def test_a_reports_shadow_quotes_its_summary_only(self):
        _, found, pages = world(11)
        by_path = {p.path: p for p in pages}
        for report in found.reports:
            shadow = by_path["council/guide/works-report-{}.html".format(report.year)]
            self.assertEqual(len(shadow.paragraphs), 1 + len(web.summary_of(report)))
            self.assertNotIn("Chapter", web.text(shadow))
            self.assertIn("Across all wards, AUD ", web.text(shadow))

    def test_what_selects_the_pages_with_facts_selects_as_many_without(self):
        """Single words a search would try: each is on at least as many pages that state nothing."""
        for seed in SEEDS:
            _, _, pages = world(seed)
            stating = [web.text(p).lower() for p in pages if p.role in ("fact", "long")]
            rest = [web.text(p).lower() for p in pages if p.role in ("shadow", "filler")]
            for word in ("permit", "trading", "opened", "operated", "prices", "price", "budgeted", "aud",
                         "checked", "effect", "report"):
                self.assertGreaterEqual(sum(word in t for t in rest), sum(word in t for t in stating), (seed, word))


class IndexTest(unittest.TestCase):
    def test_every_site_has_an_index_that_names_every_page_of_the_site(self):
        _, _, pages = world(11)
        for site in {p.site for p in pages}:
            index = next(p for p in pages if p.path == site + "/index.html")
            self.assertEqual(index.role, "filler")
            listed = web.text(index)
            for one in pages:
                if one.site == site and one is not index:
                    self.assertIn("{}: {}/{}".format(one.title, web.URL, one.path), listed)
                elif one.site != site:
                    self.assertNotIn("/{}".format(one.path), listed)

    def test_the_address_token_stands_in_indexes_and_nowhere_else(self):
        _, _, pages = world(11)
        for one in pages:
            self.assertEqual(web.URL in web.html(one), one.path.endswith("/index.html"), one.path)
            self.assertNotIn("http", web.html(one).replace("<!DOCTYPE html>", ""), one.path)

    def test_filler_names_the_organisations_and_places_of_the_facts(self):
        _, found, pages = world(11)
        posts = " ".join(web.text(p) for p in pages if p.site == "herald")
        self.assertEqual(sum(p.site == "herald" for p in pages), 41)
        named = [o.org.name for o in found.operators] + [t.org.name for t in found.tariffs]
        self.assertGreaterEqual(sum(name in posts for name in named), 10)
        self.assertGreaterEqual(sum(m.place in posts for m in found.landmarks), 10)


if __name__ == "__main__":
    unittest.main()
