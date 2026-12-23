"""The web's facts keep the rules every web key rests on, for any seed and anchor."""
from __future__ import annotations

import re
import unittest
from dataclasses import asdict, replace
from datetime import date, timedelta
from itertools import combinations

from kbench import facts, webfacts
from kbench.normalise import shaped

ANCHORS = (date(2026, 12, 22), date(2027, 3, 1))
SEEDS = range(1, 21)


def worlds():
    for anchor in ANCHORS:
        for seed in SEEDS:
            graph = facts.build_graph(seed, anchor)
            yield graph, webfacts.build(graph)


def days_before(anchor, day):
    return (anchor - day).days


def relative(web, anchor):
    """The facts with every date as days before the anchor and every year as years before the anchor's."""
    def walk(value):
        if isinstance(value, date):
            return days_before(anchor, value)
        if isinstance(value, dict):
            return {k: (anchor.year - v if k == "year" else walk(v)) for k, v in value.items()}
        if isinstance(value, (list, tuple)):
            return [walk(v) for v in value]
        return value

    return walk(asdict(web))


class NamesTest(unittest.TestCase):
    def test_the_councils_words_are_no_words_of_the_mails_world(self):
        taken = {word.lower() for name in facts.PEOPLE + facts.UTILITY_NAMES + facts.TRADE_NAMES
                 + facts.TRANSPORT_NAMES + facts.NOISE_NAMES + facts.PLACES for word in name.split()}
        ours = [word.lower() for name in (webfacts.COUNCIL,) + webfacts.WARDS + webfacts.CATEGORIES
                for word in name.split()]
        self.assertEqual([word for word in ours if word in taken], [])
        self.assertEqual(len(webfacts.WARDS), 12)
        self.assertEqual(len(webfacts.CATEGORIES), 8)
        self.assertTrue(all(re.fullmatch("[A-Z][a-z]+", ward) for ward in webfacts.WARDS))
        self.assertEqual(len(set(webfacts.WARDS)), 12)
        self.assertEqual(len(set(webfacts.CATEGORIES)), 8)

    def test_every_kind_of_organisation_with_a_tariff_has_two_items(self):
        for kind in ("utility", "trade"):
            self.assertEqual(len(webfacts.ITEMS[kind]), 2)
        items = [item for pairs in webfacts.ITEMS.values() for item, _ in pairs]
        self.assertEqual(len(set(items)), 4)
        # An item of the web is no line of an invoice in the mail.
        self.assertFalse({item.lower() for item in items} & {line.lower() for line in facts.ITEMS})


class CountsTest(unittest.TestCase):
    def test_how_many_of_each_there_are(self):
        for graph, web in worlds():
            where = (graph.seed, graph.anchor)
            self.assertEqual([o.org.name for o in web.operators], list(facts.TRANSPORT_NAMES), where)
            self.assertEqual(len(web.landmarks), 16, where)
            self.assertEqual(len({m.place for m in web.landmarks}), 16, where)
            self.assertLessEqual({m.place for m in web.landmarks}, set(facts.PLACES), where)
            self.assertEqual(len(web.tariffs), 8, where)
            self.assertEqual(len(web.reports), 3, where)
            self.assertEqual([r.year for r in web.reports], [graph.anchor.year - k for k in (1, 2, 3)], where)
            for report in web.reports:
                self.assertEqual([w.name for w in report.wards], list(webfacts.WARDS), where)
                for ward in report.wards:
                    self.assertEqual([line.category for line in ward.lines], list(webfacts.CATEGORIES), where)

    def test_the_graphs_carriers_are_operators_as_the_graph_has_them(self):
        for graph, web in worlds():
            carriers = [o for o in graph.orgs if o.kind == "transport"]
            self.assertEqual(len(carriers), 3)
            for carrier in carriers:
                self.assertIn(carrier, [o.org for o in web.operators])
            keys = [o.org.key for o in web.operators]
            self.assertEqual(len(set(keys)), 7)
            self.assertTrue(all(o.org.kind == "transport" for o in web.operators))

    def test_every_operator_runs_two_landmarks_or_more(self):
        for graph, web in worlds():
            for operator in web.operators:
                run = [m for m in web.landmarks if m.operator == operator.org]
                self.assertGreaterEqual(len(run), 2, (graph.seed, operator.org.name))
            self.assertLessEqual({m.kind for m in web.landmarks}, set(webfacts.LANDMARK_KINDS))

    def test_tariffs_are_the_utilities_and_four_suppliers_four_of_each_kind(self):
        for graph, web in worlds():
            where = (graph.seed, graph.anchor)
            orgs = [t.org for t in web.tariffs]
            self.assertEqual(len(set(orgs)), 8, where)
            utilities = [o for o in graph.orgs if o.kind == "utility"]
            suppliers = [o for o in graph.orgs if o.kind == "trade"][:5]
            self.assertEqual({o for o in orgs if o.kind == "utility"}, set(utilities), where)
            self.assertEqual(len([o for o in orgs if o.kind == "trade"]), 4, where)
            self.assertLessEqual({o for o in orgs if o.kind == "trade"}, set(suppliers), where)
            self.assertEqual(sorted(t.kind for t in web.tariffs), ["disputed"] * 4 + ["revised"] * 4, where)
            for tariff in web.tariffs:
                self.assertIn((tariff.item, tariff.unit), webfacts.ITEMS[tariff.org.kind], where)
            # Two organisations per item, one tariff of each kind: a comparison page has both.
            for item in {t.item for t in web.tariffs}:
                self.assertEqual(sorted(t.kind for t in web.tariffs if t.item == item),
                                 ["disputed", "revised"], (where, item))

    def test_the_organisation_without_a_permit_is_a_supplier_with_a_tariff(self):
        for graph, web in worlds():
            self.assertEqual(web.without_permit.kind, "trade")
            self.assertIn(web.without_permit, [t.org for t in web.tariffs])
            self.assertNotIn(web.without_permit, [o.org for o in web.operators])


class PermitTest(unittest.TestCase):
    def test_permits_are_distinct_and_of_their_own_form(self):
        pattern = re.compile("[A-Z]{2}-[0-9]{4}-[A-Z]")
        for graph, web in worlds():
            permits = [o.permit for o in web.operators]
            self.assertEqual(len(set(permits)), 7)
            for permit in permits:
                self.assertTrue(pattern.fullmatch(permit), permit)
                self.assertEqual(shaped(permit, webfacts.PERMIT_SHAPE), {permit})
                self.assertEqual(shaped(permit, facts.INVOICE_SHAPE), set())
                self.assertEqual(shaped(permit, facts.BOOKING_SHAPE), set())

    def test_no_identifier_of_the_mail_reads_as_a_permit(self):
        for graph, _ in worlds():
            for ident in [i.number for i in graph.invoices] + [b.ref for b in graph.bookings]:
                self.assertEqual(shaped(ident, webfacts.PERMIT_SHAPE), set(), ident)


class DateTest(unittest.TestCase):
    def test_old_days_are_3_to_40_years_back_and_distinct(self):
        for graph, web in worlds():
            days = [o.trading_since for o in web.operators] + [m.opened for m in web.landmarks]
            self.assertEqual(len(set(days)), len(days), graph.seed)
            for day in days:
                back = days_before(graph.anchor, day)
                self.assertGreater(back, 600)
                self.assertTrue(3 * 365 <= back <= 40 * 366, back)

    def test_no_web_date_is_a_date_of_the_mail_or_near_the_anchor(self):
        for graph, web in worlds():
            found = webfacts.fact_dates(web)
            self.assertEqual(len(found), 7 + 16 + 8 * 3, graph.seed)
            self.assertFalse(found & facts.fact_dates(graph), graph.seed)

    def test_a_tariffs_prices_rise_in_time_and_the_newest_is_recent(self):
        for graph, web in worlds():
            for tariff in web.tariffs:
                days = [p.effective for p in tariff.prices]
                self.assertEqual(len(days), 3)
                self.assertEqual(days, sorted(set(days)))
                self.assertTrue(30 <= days_before(graph.anchor, days[-1]) <= 400, days)
                # A site keeps each older price on a page named for its year.
                self.assertEqual(len({d.year for d in days}), 3, days)


class AmountTest(unittest.TestCase):
    def test_a_tariffs_prices_and_changes_keep_the_key_rules(self):
        for graph, web in worlds():
            for tariff in web.tariffs:
                cents = [p.cents for p in tariff.prices]
                changes = [abs(b - a) for a, b in zip(cents, cents[1:])]
                where = (graph.seed, tariff.org.name)
                self.assertTrue(all(c % 100 for c in cents + changes), where)
                self.assertEqual(len(set(cents)), 3, where)
                self.assertEqual(len(set(changes)), 2, where)
                # An answer may state the prices beside the change, so no change is a price.
                self.assertFalse(set(changes) & set(cents), where)

    def test_ward_figures_have_cents_and_budget_differs_from_spending(self):
        for graph, web in worlds():
            for report in web.reports:
                for ward in report.wards:
                    for line in ward.lines:
                        self.assertTrue(line.budgeted_cents % 100 and line.spent_cents % 100)
                        self.assertNotEqual(line.budgeted_cents, line.spent_cents)
                        self.assertGreaterEqual(min(line.budgeted_cents, line.spent_cents), 200000)

    def test_every_total_a_question_may_ask_for_keeps_the_key_rules(self):
        """All wards, and any three of them, per category: never whole, never the budget, never another year's."""
        groups = [tuple(range(12))] + list(combinations(range(12), 3))
        self.assertEqual(len(groups), 221)
        for graph, web in list(worlds())[:8]:
            for c, category in enumerate(webfacts.CATEGORIES):
                for group in groups:
                    spent = [sum(r.wards[w].lines[c].spent_cents for w in group) for r in web.reports]
                    budgeted = [sum(r.wards[w].lines[c].budgeted_cents for w in group) for r in web.reports]
                    where = (graph.seed, category, group)
                    self.assertTrue(all(total % 100 for total in spent + budgeted), where)
                    self.assertEqual(len(set(spent)), 3, where)
                    self.assertFalse(set(spent) & set(budgeted), where)


class DeterminismTest(unittest.TestCase):
    def test_the_same_graph_gives_the_same_facts_and_another_attempt_others(self):
        graph = facts.build_graph(5, ANCHORS[0])
        self.assertEqual(webfacts.build(graph), webfacts.build(graph))
        other = webfacts.build(graph, attempt=1)
        self.assertEqual(other.attempt, 1)
        self.assertNotEqual(replace(other, attempt=0), webfacts.build(graph))
        self.assertNotEqual([o.permit for o in other.operators], [o.permit for o in webfacts.build(graph).operators])

    def test_moving_the_anchor_moves_every_date_and_nothing_else(self):
        for seed in (1, 2, 3):
            here, there = ANCHORS[0], ANCHORS[0] + timedelta(days=70)
            self.assertNotEqual(here.year, there.year)  # the reports' years move too
            first = webfacts.build(facts.build_graph(seed, here))
            second = webfacts.build(facts.build_graph(seed, there))
            self.assertNotEqual(first, second)
            self.assertEqual(relative(first, here), relative(second, there), seed)

    def test_the_graph_is_what_it_was_without_a_web(self):
        for seed in (1, 7, 11):
            before = asdict(facts.build_graph(seed, ANCHORS[0]))
            graph = facts.build_graph(seed, ANCHORS[0])
            webfacts.build(graph)
            webfacts.build(graph, attempt=3)
            self.assertEqual(asdict(graph), before)
            self.assertEqual(asdict(facts.build_graph(seed, ANCHORS[0])), before)


if __name__ == "__main__":
    unittest.main()
