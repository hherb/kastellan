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
    return graph, found, records, websearch.Index(records)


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

    def test_a_long_page_is_not_marked_down_for_its_length_but_a_short_one_is_marked_up(self):
        pages = [{"path": "a-long.html", "title": "Notes", "text": "Notes\n\nThe ferry leaves. " + "It rains. " * 400},
                 {"path": "b-above.html", "title": "Notes", "text": "Notes\n\nThe ferry leaves. " + "It rains. " * 100},
                 {"path": "c-short.html", "title": "Notes", "text": "Notes\n\nThe ferry leaves."}]
        # Twenty more of a middling length, without the word: the first two are both above the average.
        pages += [{"path": "x{}.html".format(n), "title": "Notes", "text": "Notes\n\n" + "It rains. " * 30}
                  for n in range(20)]
        hits = [h["path"] for h in websearch.Index(pages).search("ferry")]
        # The two above the average score alike, so their paths decide: the longer is not behind the less long.
        self.assertEqual(hits, ["c-short.html", "a-long.html", "b-above.html"])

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

    def test_of_two_pages_with_a_word_as_often_the_shorter_comes_first(self):
        """A word among few says more about its page than the same word among many (BM25's `B`)."""
        index = websearch.Index([
            {"path": "a.html", "title": "Notes", "text": "Notes\n\nThe ferry leaves at dawn. " + "It rains. " * 40},
            {"path": "z.html", "title": "Notes", "text": "Notes\n\nThe ferry leaves at dawn."},
        ])
        self.assertEqual([h["path"] for h in index.search("ferry")], ["z.html", "a.html"])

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

    def test_equal_scores_are_ordered_by_path(self):
        pages = [{"path": name, "title": "Same", "text": "Same\n\nferry"} for name in ("c.html", "a.html", "b.html")]
        self.assertEqual([h["path"] for h in websearch.Index(pages).search("ferry")], ["a.html", "b.html", "c.html"])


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
        self.assertEqual(index.search(self.QUERY, count=40), websearch.Index(records).search(self.QUERY, count=40))
        self.assertEqual(index.search(self.QUERY, count=40),
                         websearch.Index(list(reversed(records))).search(self.QUERY, count=40))

    def test_another_process_with_another_hash_seed_gives_the_same_list(self):
        script = (
            "import json; from datetime import date\n"
            "from kbench import facts, web, webfacts, webfiller, websearch\n"
            "g = facts.build_graph(2, date(2026, 12, 22)); w = webfacts.build(g)\n"
            "i = websearch.Index([web.record(p) for p in webfiller.render(g, w)])\n"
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
