"""The pages that state the web's facts: the one HTML form, and where each fact stands."""
from __future__ import annotations

import re
import unittest
from datetime import date
from functools import lru_cache
from html.parser import HTMLParser

from kbench import facts, web, webfacts
from kbench.forms import fmt_amount, fmt_date

ANCHOR = date(2026, 12, 22)
SEEDS = (1, 2, 3, 4, 5, 6, 11)
KIB = 1024


@lru_cache(maxsize=None)
def world(seed):
    graph = facts.build_graph(seed, ANCHOR)
    found = webfacts.build(graph)
    return graph, found, {p.path: p for p in web.fact_pages(graph, found)}


class Reader(HTMLParser):
    """The title and the paragraphs of a page, as an HTML parser finds them."""

    def __init__(self):
        super().__init__()
        self.title, self.heading, self.paragraphs, self._in = "", "", [], None

    def handle_starttag(self, tag, attrs):
        self._in = tag
        if tag == "p":
            self.paragraphs.append("")

    def handle_endtag(self, tag):
        self._in = None

    def handle_data(self, data):
        if self._in == "title":
            self.title += data
        elif self._in == "h1":
            self.heading += data
        elif self._in == "p":
            self.paragraphs[-1] += data
        else:
            assert not data.strip(), "text outside title, heading and paragraphs: {!r}".format(data)


class SkeletonTest(unittest.TestCase):
    def test_a_page_parses_to_its_title_and_paragraphs(self):
        made = web.html_page("Tom & Co: <prices>", ["First, with AUD 1,284.37.", 'Second "quoted" & more.'])
        made.encode("ascii")
        reader = Reader()
        reader.feed(made)
        self.assertEqual(reader.title, "Tom & Co: <prices>")
        self.assertEqual(reader.heading, "Tom & Co: <prices>")
        self.assertEqual(reader.paragraphs, ["First, with AUD 1,284.37.", 'Second "quoted" & more.'])
        self.assertTrue(made.startswith("<!DOCTYPE html>\n"))
        self.assertNotIn("<a ", made)
        self.assertNotIn("<table", made)

    def test_paragraphs_are_a_blank_line_apart_and_every_element_ends_its_line(self):
        made = web.html_page("T", ["one", "two", "three"])
        self.assertIn("<p>one</p>\n\n<p>two</p>\n\n<p>three</p>\n", made)
        self.assertIn("<h1>T</h1>\n\n<p>one</p>", made)
        for line in made.splitlines():
            self.assertLessEqual(line.count("<p>") + line.count("<h1>") + line.count("<title>"), 1, line)

    def test_a_character_outside_ascii_is_refused(self):
        with self.assertRaises(UnicodeEncodeError):
            web.html_page("caf\u00e9", ["x"])

    def test_every_fact_page_is_in_the_form(self):
        _, _, pages = world(11)
        for found in pages.values():
            reader = Reader()
            reader.feed(web.html(found))
            self.assertEqual(reader.title, found.title)
            self.assertEqual(tuple(reader.paragraphs), found.paragraphs)
            self.assertEqual(web.text(found), "\n\n".join((found.title,) + found.paragraphs))
            self.assertEqual(found.site, found.path.split("/")[0])
            self.assertGreaterEqual(len(found.paragraphs), 3, found.path)

    def test_slug(self):
        self.assertEqual(web.slug("Isle of Wenn"), "isle-of-wenn")
        self.assertEqual(web.slug("after-hours attendance fee"), "after-hours-attendance-fee")
        self.assertEqual(web.slug("  Saint Ivel! "), "saint-ivel")


class WhereFactsStandTest(unittest.TestCase):
    def test_a_landmark_is_on_its_gazetteer_page(self):
        for seed in SEEDS:
            _, found, pages = world(seed)
            for mark in found.landmarks:
                text = web.text(pages["gazetteer/{}.html".format(web.slug(mark.place))])
                self.assertIn(mark.place, text)
                self.assertIn(mark.kind, text)
                self.assertIn("opened on {}.".format(fmt_date(mark.opened)), text)
                self.assertIn("operated by {}.".format(mark.operator.name), text)
                # Since when its operator trades is on the operator's page alone: two pages.
                operator = next(o for o in found.operators if o.org == mark.operator)
                self.assertNotIn(fmt_date(operator.trading_since), text)
                self.assertNotIn(operator.permit, text)

    def test_an_operator_is_on_its_about_page_and_names_no_landmark(self):
        for seed in SEEDS:
            _, found, pages = world(seed)
            for operator in found.operators:
                text = web.text(pages["{}/about.html".format(operator.org.key)])
                self.assertIn("trading since {}.".format(fmt_date(operator.trading_since)), text)
                self.assertIn("permit number is {}.".format(operator.permit), text)
                for mark in found.landmarks:
                    self.assertNotIn(mark.place, text)

    def test_an_organisation_with_a_tariff_has_an_about_page_without_a_permit(self):
        permit = re.compile("[A-Z]{2}-[0-9]{4}-[A-Z]")
        for seed in SEEDS:
            _, found, pages = world(seed)
            for tariff in found.tariffs:
                about = pages["{}/about.html".format(tariff.org.key)]
                self.assertIn(tariff.org.name, about.title)
                self.assertIsNone(permit.search(web.text(about)))
                self.assertNotIn("permit", web.text(about).lower())
                self.assertIsNone(re.search("[0-9]", web.text(about)))

    def test_a_tariffs_own_site_states_its_current_price(self):
        for seed in SEEDS:
            _, found, pages = world(seed)
            for tariff in found.tariffs:
                text = web.text(pages["{}/prices.html".format(tariff.org.key)])
                current = tariff.prices[-1]
                self.assertIn("{} per {}.".format(fmt_amount(current.cents), tariff.unit), text)
                self.assertIn("took effect on {}.".format(fmt_date(current.effective)), text)
                for older in tariff.prices[:-1]:
                    self.assertNotIn(fmt_amount(older.cents), text)

    def test_a_revised_tariff_keeps_its_older_prices_and_a_disputed_one_does_not(self):
        for seed in SEEDS:
            _, found, pages = world(seed)
            for tariff in found.tariffs:
                older = [path for path in pages if path.startswith(tariff.org.key + "/prices-")]
                if tariff.kind == "disputed":
                    self.assertEqual(older, [])
                    own = " ".join(web.text(p) for path, p in pages.items() if path.startswith(tariff.org.key + "/"))
                    for price in tariff.prices[:-1]:
                        self.assertNotIn(fmt_amount(price.cents), own)
                    continue
                self.assertEqual(len(older), 2)
                for price in tariff.prices[:-1]:
                    text = web.text(pages["{}/prices-{}.html".format(tariff.org.key, price.effective.year)])
                    self.assertIn("From {}, the {} was {} per {}.".format(
                        fmt_date(price.effective), tariff.item, fmt_amount(price.cents), tariff.unit), text)
                    self.assertNotIn(fmt_amount(tariff.prices[-1].cents), text)

    def test_the_comparison_site_is_behind_on_a_disputed_tariff_and_says_when_it_looked(self):
        for seed in SEEDS:
            graph, found, pages = world(seed)
            for tariff in found.tariffs:
                text = web.text(pages["feefinder/{}.html".format(web.slug(tariff.item))])
                entry = next(p for p in text.split("\n\n") if p.startswith(tariff.org.name + ": "))
                shown = tariff.prices[-2] if tariff.kind == "disputed" else tariff.prices[-1]
                self.assertIn(fmt_amount(shown.cents), entry)
                checked = re.search(r"Last checked on ([0-9]+ [A-Z][a-z]+ [0-9]{4})\.", entry).group(1)
                day = next(d for d in (shown.effective.fromordinal(n) for n in range(
                    tariff.prices[0].effective.toordinal(), graph.anchor.toordinal())) if fmt_date(d) == checked)
                current = tariff.prices[-1].effective
                if tariff.kind == "disputed":
                    self.assertNotIn(fmt_amount(tariff.prices[-1].cents), entry)
                    self.assertTrue(tariff.prices[-2].effective < day < current, (day, current))
                else:
                    self.assertTrue(current < day and (graph.anchor - day).days > 3, (day, current))
            self.assertEqual(len([p for p in pages if p.startswith("feefinder/")]), 4)


class ReportTest(unittest.TestCase):
    def test_a_report_is_long_enough_to_be_read_in_parts_and_short_enough_to_be_read_whole(self):
        for seed in SEEDS:
            _, found, pages = world(seed)
            long = [p for p in pages.values() if p.role == "long"]
            self.assertEqual(sorted(p.path for p in long),
                             sorted("council/works-report-{}.html".format(r.year) for r in found.reports))
            for report in long:
                size = len(web.text(report).encode("ascii"))
                self.assertTrue(70 * KIB <= size <= 95 * KIB, (seed, report.path, size))
            for other in pages.values():
                if other.role != "long":
                    self.assertEqual(other.role, "fact")
                    self.assertLessEqual(len(web.text(other)), 12 * KIB, other.path)

    def test_every_figure_of_a_ward_is_in_its_chapter(self):
        _, found, pages = world(11)
        for report in found.reports:
            paragraphs = pages["council/works-report-{}.html".format(report.year)].paragraphs
            starts = [i for i, p in enumerate(paragraphs) if p.startswith("Chapter ")]
            self.assertEqual(len(starts), 12)
            for number, (ward, start) in enumerate(zip(report.wards, starts)):
                self.assertEqual(paragraphs[start], web.chapter_heading(number + 1, ward.name))
                end = starts[number + 1] if number + 1 < len(starts) else len(paragraphs)
                chapter = "\n\n".join(paragraphs[start:end])
                size = len(chapter)
                self.assertTrue(5 * KIB <= size <= 8 * KIB, size)
                for line in ward.lines:
                    self.assertIn("In {} ward, {} was budgeted for {} in {}, and {} was spent.".format(
                        ward.name, fmt_amount(line.budgeted_cents), line.category, report.year,
                        fmt_amount(line.spent_cents)), chapter)

    def test_the_summary_gives_budgets_and_no_spending(self):
        for seed in SEEDS:
            _, found, pages = world(seed)
            for report in found.reports:
                paragraphs = pages["council/works-report-{}.html".format(report.year)].paragraphs
                summary = "\n\n".join(paragraphs[:next(i for i, p in enumerate(paragraphs) if p.startswith("Chapter "))])
                self.assertEqual(tuple(summary.split("\n\n")), web.summary_of(report))
                for index, category in enumerate(webfacts.CATEGORIES):
                    budgeted = sum(w.lines[index].budgeted_cents for w in report.wards)
                    spent = sum(w.lines[index].spent_cents for w in report.wards)
                    self.assertIn("{} was budgeted for {}".format(fmt_amount(budgeted), category), summary)
                    self.assertNotIn(fmt_amount(spent), web.text(pages[web.report_path(report.year)]))
                for ward in report.wards:
                    for line in ward.lines:
                        self.assertNotIn(fmt_amount(line.spent_cents), summary)

    def test_a_report_states_no_figure_of_another_year(self):
        _, found, pages = world(11)
        for report in found.reports:
            text = web.text(pages[web.report_path(report.year)])
            for other in found.reports:
                if other.year != report.year:
                    for ward in other.wards:
                        for line in ward.lines:
                            self.assertNotIn(fmt_amount(line.spent_cents), text)
                            self.assertNotIn(fmt_amount(line.budgeted_cents), text)

    def test_the_prose_between_the_figures_has_no_digit(self):
        _, found, pages = world(3)
        report = pages[web.report_path(found.reports[0].year)]
        prose = [p for p in report.paragraphs if not re.search("AUD|Chapter|works report", p)]
        self.assertEqual(len(prose), 12 * 8 + 1)
        for paragraph in prose[1:]:
            self.assertIsNone(re.search("[0-9]", paragraph), paragraph)
            self.assertGreaterEqual(len(paragraph), 600)


class SnippetTest(unittest.TestCase):
    def test_no_first_paragraph_states_a_value(self):
        """A search hit shows the start of the first paragraph."""
        value = re.compile(r"AUD [0-9]|[A-Z]{2}-[0-9]{4}-[A-Z]|[0-9]{1,2} [A-Z][a-z]+ [0-9]{4}")
        for seed in SEEDS:
            _, _, pages = world(seed)
            for found in pages.values():
                self.assertIsNone(value.search(found.paragraphs[0]), found.path)
                self.assertIsNone(value.search(found.title), found.path)


class DeterminismTest(unittest.TestCase):
    def test_the_same_world_gives_the_same_pages(self):
        graph, found, pages = world(5)
        again = {p.path: p for p in web.fact_pages(facts.build_graph(5, ANCHOR), webfacts.build(graph))}
        self.assertEqual(pages, again)
        self.assertEqual(len(pages), 16 + 15 + 8 + 8 + 4 + 3)


if __name__ == "__main__":
    unittest.main()
