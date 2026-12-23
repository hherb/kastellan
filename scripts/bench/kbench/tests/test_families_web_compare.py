"""The eighth web question, `web.compare`: two organisations' current prices for the same thing."""
from __future__ import annotations

import unittest
from dataclasses import replace
from itertools import combinations

from kbench import score, web
from kbench.families import Key, Unsatisfiable
from kbench.families import web as families
from kbench.forms import fmt_amount
from kbench.tests.test_families_web import SEEDS, amount, built, one, record, said, sentence


class CompareTest(unittest.TestCase):
    def compared(self, b):
        """The two tariffs of the `compare` question, read from its sentence."""
        found = []
        for first, second in combinations(sorted(b.web.tariffs, key=lambda t: t.org.name), 2):
            if sentence(b.q["web.compare"]) == (
                    "At their current prices, what is the difference between what {} and {} charge for one {}?"
                    .format(first.org.name, second.org.name, first.unit)):
                found.append((first, second))
        return one(found)

    def test_compare_is_the_difference_between_what_two_organisations_now_charge_for_one_item(self):
        for seed in SEEDS:
            b = built(seed)
            q = b.q["web.compare"]
            first, second = self.compared(b)
            self.assertEqual((first.item, first.unit), (second.item, second.unit), seed)
            wanted = abs(first.prices[-1].cents - second.prices[-1].cents)
            # Wrong is the difference of any other two of their prices, one of each: nine pairs in all.
            pairs = {abs(p.cents - o.cents) for p in first.prices for o in second.prices}
            self.assertEqual(q.key, Key((amount(wanted),),
                                        tuple(sorted(map(amount, pairs - {wanted}), key=lambda v: v.value)), ()), seed)
            self.assertGreater(len(q.key.decoys), 3, seed)
            self.assertEqual(q.evidence, (web.prices_path(first.org.key), web.prices_path(second.org.key)))
            # Each organisation's own page states its current price, and neither page the difference.
            for tariff, path in zip((first, second), q.evidence):
                self.assertIn("is {} per {}.".format(fmt_amount(tariff.prices[-1].cents), tariff.unit), b.text(path))
            self.assertNotIn(said(q.key.required[0]), b.evidence(q.id))

    def test_compare_counts_as_wrong_the_difference_the_comparison_site_shows(self):
        """One page there has both organisations, and for one of them the price before the current one."""
        for seed in SEEDS:
            b = built(seed)
            q = b.q["web.compare"]
            first, second = self.compared(b)
            self.assertEqual({first.kind, second.kind}, {"disputed", "revised"}, seed)
            shown = [web.shown_by_feefinder(tariff).cents for tariff in (first, second)]
            both = b.text(web.feefinder_path(first.item))
            for tariff, cents in zip((first, second), shown):
                self.assertIn("{}: {} per {}.".format(tariff.org.name, fmt_amount(cents), tariff.unit), both)
            stale = amount(abs(shown[0] - shown[1]))
            self.assertIn(stale, q.key.decoys, seed)
            self.assertEqual(score.judge(record(said(stale)), q.key, q.skill), "wrong", seed)

    def test_compare_has_no_value_that_is_whole_or_a_price_some_page_states(self):
        """A careful answer says what each of the two charges."""
        for seed in SEEDS:
            b = built(seed)
            stated = {price.cents for tariff in b.web.tariffs for price in tariff.prices}
            key = b.q["web.compare"].key
            for value in key.required + key.decoys:
                self.assertTrue(value.value % 100, (seed, value))
                self.assertNotIn(value.value, stated, seed)

    def test_compare_passes_over_an_item_whose_difference_is_a_whole_amount(self):
        b = built(11)
        first, second = self.compared(b)
        # The item asked about, with current prices exactly AUD 5.00 apart.
        apart = replace(second, prices=second.prices[:-1] + (
            replace(second.prices[-1], cents=first.prices[-1].cents + 500),))
        tariffs = tuple(apart if t == second else t for t in b.web.tariffs)
        q = families.compare(b.graph, replace(b.web, tariffs=tariffs), b.pages)
        self.assertNotIn(first.org.name, q.text)
        self.assertNotIn(" one {}?".format(first.unit), q.text)

    def test_compare_passes_over_an_item_whose_difference_is_a_price_some_page_states(self):
        b = built(11)
        first, second = self.compared(b)
        wanted = b.q["web.compare"].key.required[0].value
        # An organisation of another item, whose oldest price is now exactly that difference.
        other = next(t for t in b.web.tariffs if t.item != first.item)
        restated = replace(other, prices=(replace(other.prices[0], cents=wanted),) + other.prices[1:])
        tariffs = tuple(restated if t == other else t for t in b.web.tariffs)
        q = families.compare(b.graph, replace(b.web, tariffs=tariffs), b.pages)
        self.assertNotIn(first.org.name, q.text)

    def test_compare_passes_over_an_item_of_which_two_other_prices_differ_by_as_much(self):
        """Or an answer worked out from an earlier price would be the amount wanted."""
        b = built(11)
        first, second = self.compared(b)
        # The first organisation's oldest price is what it charges now: with the other's current
        # price it gives the same difference.
        twice = replace(first, prices=(replace(first.prices[0], cents=first.prices[-1].cents),) + first.prices[1:])
        tariffs = tuple(twice if t == first else t for t in b.web.tariffs)
        q = families.compare(b.graph, replace(b.web, tariffs=tariffs), b.pages)
        self.assertNotIn(first.org.name, q.text)

    def test_items_whose_two_organisations_all_charge_the_same_give_no_comparison(self):
        b = built(11)
        same = b.web.tariffs[0].prices
        tariffs = tuple(replace(t, prices=same) for t in b.web.tariffs)
        with self.assertRaisesRegex(Unsatisfiable, "web.compare: no item's two organisations give differences"):
            families.compare(b.graph, replace(b.web, tariffs=tariffs), b.pages)


if __name__ == "__main__":
    unittest.main()
