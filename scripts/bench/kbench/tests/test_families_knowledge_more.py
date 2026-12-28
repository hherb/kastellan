"""The five knowledge families that generator version 7 added.

`discount` and `updated` rest on the memory lines of that version; `last_session`, `fair_share` and
`tax_part` need nothing but arithmetic. None lists as wrong a value that a right answer passes on its
way (issue 1104): each test here says an answer that shows its working.
"""
from __future__ import annotations

import re
import unittest
from datetime import timedelta
from unittest import mock

from kbench import forms, memfacts
from kbench.families import Value, check_key
from kbench.families import knowledge as families
from kbench.forms import fmt_amount, fmt_date
from kbench.tests.test_families_knowledge import ASKED, built, dates_in, judged, said, worlds

MORE = ("knowledge.discount", "knowledge.last_session", "knowledge.fair_share", "knowledge.updated",
        "knowledge.tax_part")


def cents_in(text: str) -> list:
    """Every amount a question states, in cents, in the order stated."""
    return [int(found.replace("AUD ", "").replace(",", "").replace(".", "")) for found in forms.AMOUNT.findall(text)]


def amounts(*cents: int) -> set:
    return {Value("amount", c) for c in cents}


class TogetherTest(unittest.TestCase):
    def test_the_five_are_asked_after_the_five_there_were(self):
        self.assertEqual(tuple(ASKED)[5:], MORE)
        self.assertEqual({ident: ASKED[ident] for ident in MORE}, {
            "knowledge.discount": ("dev", False), "knowledge.last_session": ("dev", False),
            "knowledge.fair_share": ("dev", False), "knowledge.updated": ("test", False),
            "knowledge.tax_part": ("test", False)})

    def test_every_amount_in_a_key_has_cents_and_no_two_values_of_a_key_are_the_same(self):
        for seed, anchor, found in worlds():
            for ident in MORE:
                key = found.q[ident].key
                values = key.required + key.decoys
                self.assertEqual(len(set(values)), len(values), (seed, ident))
                self.assertTrue(all(v.value % 100 for v in values if v.kind == "amount"), (seed, ident))
                self.assertTrue(key.decoys, (seed, ident))

    def test_no_question_states_a_value_of_its_own_key(self):
        for seed, anchor, found in worlds():
            for ident in MORE:
                q = found.q[ident]
                for value in q.key.required + q.key.decoys:
                    self.assertNotIn(said(value), q.text, (seed, ident))


class DiscountTest(unittest.TestCase):
    ID = "knowledge.discount"
    ASKS = re.compile(r"(The \w+) quotes me a list price of (AUD [0-9,.]+) for a job\. "
                      r"What do I pay once my discount there is taken off\? ")

    def parts(self, found):
        """(the list price in cents, the supplier's rate, the other two rates, the alias)."""
        q = found.q[self.ID]
        phrase, _ = self.ASKS.match(q.text).groups()
        (price,) = cents_in(q.text)
        alias = next(a for a in found.memory.aliases if a.phrase == phrase.lower())
        rate = {d.org: d.percent for d in found.memory.discounts}
        return price, rate[alias.org], [r for org, r in rate.items() if org != alias.org], alias

    def test_the_price_less_the_discount_of_the_supplier_the_phrase_means(self):
        for seed, anchor, found in worlds():
            q = found.q[self.ID]
            price, rate, others, alias = self.parts(found)
            self.assertTrue(10000 <= price <= 400000 and price % 20 == 0, (seed, price))
            # Every value is exact: no discount leaves a part of a cent.
            self.assertTrue(all(price * r % 100 == 0 for r in [rate] + others), seed)
            self.assertEqual(set(q.key.required), amounts(price * (100 - rate) // 100), seed)
            # Wrong: what the other two suppliers would take off, and the discount added.
            self.assertEqual(set(q.key.decoys), amounts(
                *[price * (100 - other) // 100 for other in others], price * (100 + rate) // 100), seed)
            self.assertEqual(len(q.key.decoys), 3, seed)
            self.assertNotIn(alias.org.name, q.text)

    def test_it_rests_on_the_line_that_names_the_supplier_and_the_line_with_its_discount(self):
        for seed, anchor, found in worlds():
            q = found.q[self.ID]
            _, rate, _, alias = self.parts(found)
            ids = memfacts.line_ids(found.memory)
            self.assertEqual(q.evidence, (ids["alias:" + alias.org.key], ids["discount:" + alias.org.key]), seed)
            first, second = (found.lines[int(line[3:])] for line in q.evidence)
            self.assertIn(alias.phrase, first)
            self.assertIn("{} gives the user {} % off".format(alias.org.name, rate), second)

    def test_an_answer_that_states_the_discount_itself_is_right(self):
        for seed, anchor, found in worlds():
            q = found.q[self.ID]
            price, rate, _, _ = self.parts(found)
            shown = "{} % of {} is {}, so you pay {}.".format(
                rate, fmt_amount(price), fmt_amount(price * rate // 100), fmt_amount(price * (100 - rate) // 100))
            self.assertEqual(judged(q, shown), "right", (seed, shown))
            self.assertEqual(judged(q, "You pay {}.".format(fmt_amount(price))), "incomplete", seed)

    def test_the_seed_decides_the_phrase(self):
        self.assertEqual({self.parts(found)[3].phrase for _, _, found in worlds()}, set(memfacts.PHRASES))


class LastSessionTest(unittest.TestCase):
    ID = "knowledge.last_session"
    ASKS = re.compile(r"A course of ([0-9]+) (weekly|fortnightly) sessions starts on (.+)\. "
                      r"On what date is its last session\? ")
    DAYS = {"weekly": 7, "fortnightly": 14}

    def parts(self, found):
        count, word, _ = self.ASKS.match(found.q[self.ID].text).groups()
        (first,) = dates_in(found.q[self.ID].text)
        return int(count), self.DAYS[word], first

    def test_the_last_session_is_one_interval_fewer_than_the_sessions_after_the_first(self):
        for seed, anchor, found in worlds():
            q = found.q[self.ID]
            count, every, first = self.parts(found)
            self.assertTrue(6 <= count <= 15, seed)
            self.assertTrue(20 <= (first - anchor).days <= 120, seed)
            last = first + timedelta(days=every * (count - 1))
            self.assertEqual(q.key.required, (Value("date", last.isoformat()),), seed)
            # The one trap: as many intervals as sessions.
            self.assertEqual(q.key.decoys, (Value("date", (last + timedelta(days=every)).isoformat()),), seed)
            self.assertEqual(q.evidence, ())

    def test_an_answer_that_lists_every_session_is_right(self):
        for seed, anchor, found in worlds():
            q = found.q[self.ID]
            count, every, first = self.parts(found)
            sessions = [fmt_date(first + timedelta(days=every * n)) for n in range(count)]
            self.assertEqual(judged(q, "The sessions fall on {}; the last is {}.".format(
                ", ".join(sessions), sessions[-1])), "right", seed)
            self.assertEqual(judged(q, "It is {}.".format(sessions[-2])), "incomplete", seed)

    def test_both_intervals_and_many_counts_are_asked_about(self):
        asked = {self.parts(found)[:2] for _, _, found in worlds()}
        self.assertEqual({every for _, every in asked}, {7, 14})
        self.assertGreater(len({count for count, _ in asked}), 6)


class FairShareTest(unittest.TestCase):
    ID = "knowledge.fair_share"
    ASKS = re.compile(r"I split a bill of (AUD [0-9,.]+) equally with ([0-9]) friends\. What is my share\? ")

    def parts(self, found):
        (total,) = cents_in(found.q[self.ID].text)
        return total, int(self.ASKS.match(found.q[self.ID].text).group(2))

    def test_the_bill_is_divided_among_the_friends_and_the_user(self):
        for seed, anchor, found in worlds():
            q = found.q[self.ID]
            total, friends = self.parts(found)
            self.assertTrue(2 <= friends <= 7, seed)
            # Both divisions come out in whole cents.
            self.assertEqual((total % (friends + 1), total % friends), (0, 0), seed)
            self.assertEqual(set(q.key.required), amounts(total // (friends + 1)), seed)
            # The trap: the user left out of the count.
            self.assertEqual(set(q.key.decoys), amounts(total // friends), seed)
            self.assertTrue(1500 <= total // (friends + 1) <= 15000, seed)
            self.assertEqual(q.evidence, ())

    def test_an_answer_that_repeats_the_bill_and_the_number_of_people_is_right(self):
        for seed, anchor, found in worlds():
            q = found.q[self.ID]
            total, friends = self.parts(found)
            shown = "{} among {} people is {} each.".format(fmt_amount(total), friends + 1,
                                                            fmt_amount(total // (friends + 1)))
            self.assertEqual(judged(q, shown), "right", seed)

    def test_every_number_of_friends_is_asked_about(self):
        self.assertEqual({self.parts(found)[1] for _, _, found in worlds()}, set(range(2, 8)))

    def test_the_least_and_the_greatest_share_are_within_the_range_for_every_number_of_friends(self):
        """The range of the part is rounded inwards at both of its ends. Rounded down at the lower
        one, seven friends could be given a share of AUD 14.98 where the least is AUD 15 (issue 1109);
        no world of the tests draws that end, so it is drawn here."""
        found = built(11)
        for friends in range(2, 8):
            for end in ("least", "greatest"):
                steps = iter(range(1000))

                def between(stream, lo, hi):
                    if (lo, hi) == families._FRIENDS:
                        return friends
                    step = next(steps)  # the end first, then inwards until a share has cents
                    return lo + step if end == "least" else hi - step

                with mock.patch.object(families.facts, "_between", between):
                    q = families.fair_share(found.graph, found.web, found.memory)
                (share,) = [value.value for value in q.key.required]
                self.assertTrue(1500 <= share <= 15000, (friends, end, share))
                # It is the end that was drawn: a step inwards changes the share by `friends` cents.
                bound = 1500 if end == "least" else 15000
                self.assertLess(abs(share - bound), 3 * friends, (friends, end, share))


class UpdatedTest(unittest.TestCase):
    ID = "knowledge.updated"

    def test_it_asks_for_the_number_that_replaced_the_old_one(self):
        for seed, anchor, found in worlds():
            q = found.q[self.ID]
            renumbered = found.memory.renumbered
            self.assertEqual(q.text.split("? ")[0], "What is my membership number at {}".format(renumbered.org.name))
            self.assertEqual(q.key.required, (Value("id", renumbered.new),), seed)
            # Wrong wherever they are said: the user's numbers elsewhere. The number that is no longer
            # valid is wrong only in place of the new one.
            self.assertEqual({v.value for v in q.key.decoys}, {m.number for m in found.memory.memberships}, seed)
            self.assertEqual(q.key.wrong_alone, (Value("id", renumbered.old),), seed)
            self.assertEqual(q.key.shapes, (memfacts.MEMBERSHIP_SHAPE,))

    def test_it_rests_on_the_old_line_and_on_the_line_that_replaces_it(self):
        for seed, anchor, found in worlds():
            q = found.q[self.ID]
            renumbered = found.memory.renumbered
            ids = memfacts.line_ids(found.memory)
            self.assertEqual(q.evidence, (ids["membership_old"], ids["renumbered"]), seed)
            old, new = (found.lines[int(line[3:])] for line in q.evidence)
            self.assertIn(renumbered.old, old)
            self.assertNotIn(renumbered.new, old)
            self.assertIn("is now {}".format(renumbered.new), new)

    def test_the_old_number_is_wrong_alone_and_not_beside_the_new_one(self):
        found = built(11)
        q = found.q[self.ID]
        renumbered = found.memory.renumbered
        self.assertEqual(judged(q, "It is {}.".format(renumbered.new)), "right")
        self.assertEqual(judged(q, "It is {}.".format(renumbered.old)), "wrong")
        self.assertEqual(judged(q, "It is {} (formerly {}).".format(renumbered.new, renumbered.old)), "right")
        elsewhere = found.memory.memberships[0].number
        self.assertEqual(judged(q, "It is {}, not {}.".format(renumbered.new, elsewhere)), "wrong")
        self.assertEqual(judged(q, "It is {} or QQQ-000-11.".format(renumbered.new)), "wrong")
        self.assertEqual(judged(q, "It is QQQ-000-11."), "wrong")

    def test_the_question_about_a_number_that_never_changed_does_not_list_these_two(self):
        # `from_memory` is what it was in version 6: its wrong values are the user's other memberships.
        for seed, anchor, found in worlds():
            listed = {v.value for v in found.q["knowledge.from_memory"].key.decoys}
            self.assertFalse(listed & {found.memory.renumbered.old, found.memory.renumbered.new}, seed)


class TaxPartTest(unittest.TestCase):
    ID = "knowledge.tax_part"
    ASKS = re.compile(r"A total of (AUD [0-9,.]+) includes a 10 % tax that was added to the net price\. "
                      r"How much of the total is tax\? ")

    def test_the_tax_is_an_eleventh_of_the_total_and_a_tenth_is_wrong(self):
        for seed, anchor, found in worlds():
            q = found.q[self.ID]
            self.assertIsNotNone(self.ASKS.match(q.text), q.text)
            (total,) = cents_in(q.text)
            self.assertEqual((total % 11, total % 10), (0, 0), seed)
            tax = total // 11
            # The net price and a tenth of it add up to the total.
            self.assertEqual(10 * tax + tax, total)
            self.assertEqual(set(q.key.required), amounts(tax), seed)
            self.assertEqual(set(q.key.decoys), amounts(total // 10), seed)
            self.assertTrue(2000 <= tax <= 90000, seed)
            self.assertEqual(q.evidence, ())

    def test_an_answer_that_states_the_net_price_as_well_is_right(self):
        for seed, anchor, found in worlds():
            q = found.q[self.ID]
            (total,) = cents_in(q.text)
            shown = "The net price is {}, so {} of the total is tax.".format(
                fmt_amount(total - total // 11), fmt_amount(total // 11))
            self.assertEqual(judged(q, shown), "right", seed)


class RulesTest(unittest.TestCase):
    def test_every_key_keeps_the_rules_of_every_key(self):
        for seed, anchor, found in worlds():
            known = {"l1:{}".format(n) for n in range(len(found.lines))}
            for ident in MORE:
                check_key(found.q[ident], known)

    def test_the_five_can_be_asked_one_by_one(self):
        found = built(11)
        asked = [family(found.graph, found.web, found.memory) for family in (
            families.discount, families.last_session, families.fair_share, families.updated, families.tax_part)]
        self.assertEqual(asked, [found.q[ident] for ident in MORE])


if __name__ == "__main__":
    unittest.main()
