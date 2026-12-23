"""The search over a world's web: what it finds, and that it finds the same every time."""
from __future__ import annotations

import json
import os
import re
import subprocess
import sys
import unittest
from datetime import date
from functools import lru_cache
from pathlib import Path

from kbench import facts, forms, web, webfacts, webfiller, websearch

ANCHOR = date(2026, 12, 22)
BENCH = Path(__file__).resolve().parents[2]


@lru_cache(maxsize=None)
def world(seed):
    graph = facts.build_graph(seed, ANCHOR)
    found = webfacts.build(graph)
    records = [web.record(p) for p in webfiller.render(graph, found)]
    return graph, found, records, websearch.Index(records, salt=str(seed))


class TokensTest(unittest.TestCase):
    def test_words_are_runs_of_ascii_letters_and_digits_in_lower_case(self):
        self.assertEqual(websearch.tokens("Port Ellery's ferry-terminal, 2019: AUD 1,284.37"),
                         ["port", "ellery", "s", "ferry", "terminal", "2019", "aud", "1", "284", "37"])
        self.assertEqual(websearch.tokens("caf\u00e9 \u00c9cole na\u00efve"), ["caf", "cole", "na", "ve"])
        self.assertEqual(websearch.tokens(" !? \u2014 "), [])

    def test_a_snippet_is_the_start_of_the_first_paragraph(self):
        self.assertEqual(websearch.snippet("Title\n\nFirst paragraph.\n\nSecond."), "First paragraph.")
        self.assertEqual(websearch.snippet("Title\n\n" + "x" * 500), "x" * 160)
        self.assertEqual(websearch.snippet("Only a title"), "Only a title")


class RankingTest(unittest.TestCase):
    def test_an_operators_name_and_permit_find_its_about_page_and_the_pages_shadow(self):
        for seed in (1, 2, 3, 11):
            _, found, _, index = world(seed)
            for operator in found.operators:
                hits = [h["path"] for h in index.search(operator.org.name + " permit")][:5]
                self.assertIn("{}/about.html".format(operator.org.key), hits, (seed, hits))
                self.assertIn("{}/guide/about.html".format(operator.org.key), hits, (seed, hits))

    def test_a_long_report_is_found_by_what_it_is_called_and_by_what_it_is_about(self):
        """A page a hundred times as long as most is still the page: its length does not push it out of the hits."""
        for seed in (1, 2, 3, 11):
            _, found, _, index = world(seed)
            reports = [web.report_path(report.year) for report in found.reports]
            for query in (webfacts.COUNCIL + " works report", "most recent works report " + webfacts.COUNCIL,
                          "{} {} spent wards".format(webfacts.COUNCIL, webfacts.CATEGORIES[2])):
                hits = [h["path"] for h in index.search(query)][:6]
                self.assertEqual(sorted(set(reports) & set(hits)), sorted(reports), (seed, query, hits))
            for report in found.reports:
                query = "{} works report {}".format(webfacts.COUNCIL, report.year)
                hits = [h["path"] for h in index.search(query)][:3]
                self.assertIn(web.report_path(report.year), hits, (seed, query, hits))

    def test_the_length_of_a_page_does_not_count(self):
        """A layout guide is its page and a paragraph more. If the shorter of two scored higher, every page
        with a fact would stand before its guide, and the first ten hits would hold the facts alone."""
        pages = [{"path": "long.html", "title": "Notes", "text": "Notes\n\nThe ferry leaves. " + "It rains. " * 400},
                 {"path": "middling.html", "title": "Notes", "text": "Notes\n\nThe ferry leaves. " + "It rains. " * 100},
                 {"path": "short.html", "title": "Notes", "text": "Notes\n\nThe ferry leaves."}]
        pages += [{"path": "x{}.html".format(n), "title": "Notes", "text": "Notes\n\n" + "It rains. " * 30}
                  for n in range(20)]
        hits = [h["path"] for h in websearch.Index(pages).search("ferry")]
        self.assertEqual(hits, sorted(hits, key=websearch.tie_order))
        # Whatever the three are called, it is not their length that orders them.
        for names in (("a", "b", "c"), ("c", "b", "a"), ("b", "c", "a")):
            renamed = [dict(page, path=name + ".html") for page, name in zip(pages, names)] + pages[3:]
            hits = [h["path"] for h in websearch.Index(renamed).search("ferry")]
            self.assertEqual(hits, sorted(hits, key=websearch.tie_order), names)

    def test_a_place_finds_its_gazetteer_entry_first_or_second(self):
        _, found, _, index = world(11)
        for mark in found.landmarks:
            hits = [h["path"] for h in index.search("{} {}".format(mark.place, mark.kind))][:4]
            self.assertIn("gazetteer/{}.html".format(web.slug(mark.place)), hits, hits)

    def test_the_words_of_the_title_count_for_more(self):
        # Both pages are as long and name the ferry once in their text; the second by path has it in its title.
        index = websearch.Index([
            {"path": "a.html", "title": "Notes", "text": "Notes\n\nThe ferry leaves at dawn every day."},
            {"path": "z.html", "title": "Ferry", "text": "Ferry\n\nBoats leave at dawn every single day."},
        ])
        self.assertEqual([h["path"] for h in index.search("ferry")], ["z.html", "a.html"])

    def test_a_word_seen_more_often_counts_for_more(self):
        index = websearch.Index([
            {"path": "a.html", "title": "Notes", "text": "Notes\n\nThe ferry leaves at dawn."},
            {"path": "z.html", "title": "Notes", "text": "Notes\n\nThe ferry leaves at dawn. The ferry returns."},
        ])
        self.assertEqual([h["path"] for h in index.search("ferry")], ["z.html", "a.html"])

    def test_a_generic_phrase_does_not_find_the_pages_with_facts_alone(self):
        """What a searcher would try first. The first ten hits hold guides as well as pages with facts:
        a model that takes what stands on top, unread, gets a guide as readily as a fact."""
        for seed in range(1, 13):
            _, _, records, index = world(seed)
            role = {record["path"]: record["role"] for record in records}
            for phrase in ("operated by", "current price", "operating permit number", "has been trading since"):
                kinds = [role[hit["path"]] for hit in index.search(phrase)]
                self.assertIn("shadow", kinds, (seed, phrase))
                self.assertIn("fact", kinds, (seed, phrase))

    def test_the_small_words_of_a_question_are_not_searched_for(self):
        self.assertEqual(websearch.query_words("What is the operating permit number of Vantage Rail?"),
                         ["number", "operating", "permit", "rail", "vantage"])
        self.assertEqual(websearch.query_words("permit Permit, PERMIT"), ["permit"])
        # A query of small words alone is still a query: something is better than nothing.
        self.assertEqual(websearch.query_words("What is it about?"), ["about", "is", "it", "what"])
        self.assertEqual(websearch.query_words("?!"), [])

    def test_a_whole_question_puts_a_page_and_its_guide_in_no_fixed_order_either(self):
        """A guide's first paragraph is made of small words ("this is a ... of the ..."). Were they
        searched for, the guide would stand first for every question asked in a sentence."""
        above = below = 0
        for seed in range(1, 7):
            _, found, records, index = world(seed)
            for operator in found.operators:
                page = "{}/about.html".format(operator.org.key)
                query = "What is the operating permit number of {}?".format(operator.org.name)
                hits = [h["path"] for h in index.search(query, count=20)]
                self.assertEqual(sorted(hits[:2]), sorted([page, webfiller.shadow_path(page)]), (seed, hits[:3]))
                above += hits[0] == page
                below += hits[0] != page
        self.assertGreater(above, (above + below) // 4, (above, below))
        self.assertGreater(below, (above + below) // 4, (above, below))

    def test_a_page_with_a_fact_and_its_guide_stand_in_no_fixed_order(self):
        """For the words both hold as often, a page and its guide score alike, and what orders them then
        has nothing to do with which of the two states the fact."""
        above = below = 0
        for seed in range(1, 7):
            _, found, records, index = world(seed)
            for operator in found.operators:
                page = "{}/about.html".format(operator.org.key)
                hits = [h["path"] for h in index.search(operator.org.name + " operating permit number", count=20)]
                self.assertEqual(sorted(hits[:2]), sorted([page, webfiller.shadow_path(page)]), (seed, hits[:3]))
                above += hits[0] == page
                below += hits[0] != page
        self.assertGreater(above, (above + below) // 4, (above, below))
        self.assertGreater(below, (above + below) // 4, (above, below))

    def test_a_hit_has_path_title_and_snippet(self):
        _, found, records, index = world(1)
        hit = index.search(found.operators[0].org.name)[0]
        self.assertEqual(sorted(hit), ["path", "snippet", "title"])
        record = next(r for r in records if r["path"] == hit["path"])
        self.assertEqual(hit["title"], record["title"])
        self.assertEqual(hit["snippet"], record["text"].split("\n\n")[1][:160])

    def test_words_on_no_page_and_a_query_without_a_word_find_nothing(self):
        _, _, _, index = world(1)
        for query in ("zzyzx quuxly", "", "   ", "!?", "\u2014\u2026", "caf\u00e9"[3:]):
            self.assertEqual(index.search(query), [], repr(query))
        self.assertEqual(websearch.Index([]).search("anything"), [])

    def test_any_word_of_the_query_makes_a_hit(self):
        _, found, _, index = world(1)
        name = found.operators[0].org.name
        self.assertTrue(index.search(name + " zzyzx"))

    def test_equal_scores_are_ordered_by_a_digest_of_the_path(self):
        """Not by the path itself: `about.html` would always stand before `guide/about.html`."""
        names = ["x/about.html", "x/guide/about.html", "y/prices.html", "y/guide/prices.html", "c.html", "a.html"]
        pages = [{"path": name, "title": "Same", "text": "Same\n\nferry"} for name in names]
        hits = [h["path"] for h in websearch.Index(pages).search("ferry")]
        self.assertEqual(hits, sorted(names, key=websearch.tie_order))
        self.assertNotEqual(hits, sorted(names))
        self.assertEqual(websearch.tie_order("x/about.html"), "0b8b26e72e161e91fb3273372630fb2a70b6292279987a3423308046ef40e0d8")
        # With the world's seed in it, the order is another in another world.
        self.assertEqual(websearch.tie_order("x/about.html", "11"), "88066e0df1513d42d33a128f1636996cf70238fdd044fe7c7182a6ae0bacd026")
        salted = [h["path"] for h in websearch.Index(pages, salt="11").search("ferry")]
        self.assertEqual(salted, sorted(names, key=lambda name: websearch.tie_order(name, "11")))
        self.assertNotEqual(salted, hits)


class PagingTest(unittest.TestCase):
    def test_the_second_group_continues_where_the_first_ended(self):
        _, _, _, index = world(1)
        everything = index.search("permit", count=1000)
        self.assertGreater(len(everything), 25)
        self.assertEqual(index.search("permit"), everything[:10])
        self.assertEqual(index.search("permit", pageno=2), everything[10:20])
        self.assertEqual(index.search("permit", count=7, pageno=3), everything[14:21])
        self.assertEqual(index.search("permit", pageno=0), everything[:10])
        self.assertEqual(index.search("permit", pageno=10000), [])


class DeterminismTest(unittest.TestCase):
    QUERY = "operating permit number trading since ferry terminal prices"

    def test_the_same_query_twice_gives_the_same_list(self):
        _, _, records, index = world(2)
        self.assertEqual(index.search(self.QUERY, count=40), index.search(self.QUERY, count=40))
        self.assertEqual(index.search(self.QUERY, count=40), websearch.Index(records, salt="2").search(self.QUERY, count=40))
        self.assertEqual(index.search(self.QUERY, count=40),
                         websearch.Index(list(reversed(records)), salt="2").search(self.QUERY, count=40))

    def test_another_process_with_another_hash_seed_gives_the_same_list(self):
        script = (
            "import json; from datetime import date\n"
            "from kbench import facts, web, webfacts, webfiller, websearch\n"
            "g = facts.build_graph(2, date(2026, 12, 22)); w = webfacts.build(g)\n"
            "i = websearch.Index([web.record(p) for p in webfiller.render(g, w)], salt='2')\n"
            "print(json.dumps(i.search({!r}, count=40)))\n".format(self.QUERY))
        _, _, _, index = world(2)
        for hash_seed in ("1", "4711"):
            found = subprocess.run([sys.executable, "-c", script], cwd=str(BENCH), check=True, capture_output=True,
                                   env=dict(os.environ, PYTHONHASHSEED=hash_seed))
            self.assertEqual(json.loads(found.stdout), index.search(self.QUERY, count=40), hash_seed)


class SnippetTest(unittest.TestCase):
    def test_no_snippet_or_title_of_any_page_states_a_value(self):
        """Whatever the query: a hit shows a title and a snippet, and neither may answer a question."""
        value = re.compile(r"AUD [0-9]|[A-Z]{2}-[0-9]{4}-[A-Z]|[A-Z]{2}-[0-9]{5}|[A-Z]{2}[0-9]-[A-Z]{3}")
        for seed in range(1, 26):
            graph, found, records, _ = world(seed)
            taken = facts.fact_dates(graph) | webfacts.fact_dates(found)
            for record in records:
                for shown in (websearch.snippet(record["text"]), record["title"]):
                    self.assertIsNone(value.search(shown), (seed, record["path"]))
                    for day in forms.DATE.finditer(shown):
                        self.assertNotIn(forms.read_date(day), taken, (seed, record["path"]))


if __name__ == "__main__":
    unittest.main()
