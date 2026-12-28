"""Three of the plans families of generator version 7, those that read invoices: `discounted_item` takes
a discount that memory states off an item of an invoice's PDF, `three_sources` adds a current price
to the newest invoice of a supplier the user has a name for, and `alias_total` adds up every invoice
of such a supplier. Each is recomputed here by another route; the other two families of version 7,
and the helpers used here, are in `test_families_plans_more.py`.
"""
from __future__ import annotations

import re
import unittest
from dataclasses import replace
from itertools import combinations

from kbench import memfacts, web
from kbench.families import Unsatisfiable, Value
from kbench.families import plans as families
from kbench.forms import fmt_amount
from kbench.mail import msg_id
from kbench.tests.test_families_plans import Built, amounts, built, judged, worlds
from kbench.tests.test_families_plans_more import ALIAS_TOTAL_ASKS, PHRASE, alias_of, line_of, listed


class DiscountedItemTest(unittest.TestCase):
    ID = "plans.discounted_item"
    ASKS = re.compile(r'Invoice ([A-Z]{2}-[0-9]{5}) has a PDF attached\. My usual discount at its sender has not '
                      r'been taken off its item "(.+)" yet\. What does that item cost once it is\? ')

    def parts(self, found: Built):
        """(the invoice, the item's price in cents, its supplier's rate, the other two suppliers' rates)."""
        number, desc = self.ASKS.match(found.q[self.ID].text).groups()
        inv = found.invoice(number)
        (line,) = [line for line in inv.lines if line.desc == desc]
        rate = {d.org: d.percent for d in found.memory.discounts}
        return inv, line, rate[inv.org], [percent for org, percent in rate.items() if org != inv.org]

    def test_the_item_less_the_discount_of_the_invoices_sender(self):
        for seed, found in worlds():
            q = found.q[self.ID]
            inv, line, rate, others = self.parts(found)
            self.assertEqual((inv.direction, inv.forwarded_by), ("received", ()), seed)
            cents = line.cents
            # The discount is a whole number of cents, so nothing is rounded.
            self.assertEqual(cents * rate % 100, 0, seed)
            wanted = cents * (100 - rate) // 100
            self.assertEqual(set(q.key.required), amounts([wanted]), seed)
            # Wrong: another supplier's rate, where that too leaves whole cents, and the discount added.
            wrong = [cents * (100 - other) // 100 for other in others if cents * other % 100 == 0]
            self.assertEqual(set(q.key.decoys), listed(found, wanted, wrong + [cents * (100 + rate) // 100]), seed)
            # The sender is found by reading the invoice.
            self.assertNotIn(inv.org.name, q.text, seed)

    def wrong_of(self, found: Built, inv, line, rate: dict) -> set:
        """The wrong values an item of an invoice would have, were it asked about."""
        mine = rate[inv.org]
        wrong = [line.cents * (100 - other) // 100 for org, other in rate.items()
                 if org != inv.org and line.cents * other % 100 == 0]
        return listed(found, line.cents * (100 - mine) // 100, wrong + [line.cents * (100 + mine) // 100])

    def test_the_invoice_is_one_that_is_not_paid_yet(self):
        # "Has not been taken off yet" reads oddly of an invoice that was paid.
        for seed, found in worlds():
            self.assertIsNone(self.parts(found)[0].paid_on, seed)

    def test_a_paid_invoice_is_asked_about_when_there_is_no_other(self):
        found = built(11)
        paid = replace(found.graph, invoices=tuple(
            replace(i, paid_on=i.paid_on or i.due) for i in found.graph.invoices))
        q = families.discounted_item(paid, found.web, found.memory, found.taken)
        self.assertTrue(q.key.decoys)

    def test_the_item_asked_about_has_as_many_wrong_values_as_any_unpaid_item_has(self):
        # An item that only "the discount added" can be said of has no trap for the wrong supplier's
        # rate, and most items are such. So the item is drawn among those with the longest list.
        for seed, found in worlds():
            q = found.q[self.ID]
            rate = {d.org: d.percent for d in found.memory.discounts}
            most = 0
            for inv in found.received():
                if inv.org not in rate or inv.forwarded_by or inv.paid_on:
                    continue
                for line in inv.lines:
                    wanted = line.cents * (100 - rate[inv.org])
                    # An item can be asked about if the discount leaves whole cents, and those are a
                    # value a key may want: not a whole amount, and none the world states.
                    if wanted % 100 == 0 and wanted // 100 % 100 and wanted // 100 not in found.stated():
                        most = max(most, len(self.wrong_of(found, inv, line, rate)))
            self.assertEqual(len(q.key.decoys), most, seed)

    def test_nearly_every_world_lists_what_another_suppliers_rate_leaves(self):
        # That is the trap of this family: the right item at the rate of the wrong line.
        with_one = 0
        for seed, found in worlds():
            q = found.q[self.ID]
            _, line, _, others = self.parts(found)
            with_one += bool(amounts(line.cents * (100 - other) // 100 for other in others) & set(q.key.decoys))
        self.assertGreater(with_one, 0.9 * len(worlds()))

    def test_it_rests_on_the_invoice_and_on_the_line_with_its_senders_discount(self):
        for seed, found in worlds():
            q = found.q[self.ID]
            inv, line, rate, _ = self.parts(found)
            self.assertEqual(q.evidence, (msg_id("invoice", inv.number), line_of(found, "discount:" + inv.org.key)))
            self.assertIn("{}: {}".format(line.desc, fmt_amount(line.cents)), found.mail_text(q.evidence[0]))
            self.assertIn("{} gives the user {} % off".format(inv.org.name, rate), found.lines[int(q.evidence[1][3:])])

    def test_an_answer_that_states_the_items_price_and_the_discount_is_right(self):
        for seed, found in worlds():
            q = found.q[self.ID]
            _, line, rate, _ = self.parts(found)
            cents = line.cents
            shown = "The item is {}; {} % of it is {}, so it costs {}.".format(
                fmt_amount(cents), rate, fmt_amount(cents * rate // 100), fmt_amount(cents * (100 - rate) // 100))
            self.assertEqual(judged(q, shown), "right", (seed, shown))
            self.assertEqual(judged(q, "It is {}.".format(fmt_amount(cents))), "incomplete", seed)

    def test_every_rate_is_asked_about(self):
        self.assertEqual({self.parts(found)[2] for _, found in worlds()}, set(memfacts.RATES))

    def test_it_is_refused_when_no_supplier_gives_a_discount(self):
        found = built(11)
        with self.assertRaisesRegex(Unsatisfiable, "plans.discounted_item: no item"):
            families.discounted_item(found.graph, found.web, replace(found.memory, discounts=()), found.taken)


class ThreeSourcesTest(unittest.TestCase):
    ID = "plans.three_sources"
    ASKS = re.compile(r"Add " + PHRASE + r"'s current (.+) to the total of the most recent invoice I received "
                      r"from " + PHRASE + r": what is the sum\? ")

    def parts(self, found: Built):
        """(the alias, its supplier's tariff, the supplier's invoices oldest first)."""
        phrase, item, again = self.ASKS.match(found.q[self.ID].text).groups()
        self.assertEqual(phrase, again)
        alias = alias_of(found, phrase)
        tariff = found.tariff[alias.org.key]
        self.assertEqual(item, tariff.item)
        return alias, tariff, sorted(found.received(alias.org), key=lambda i: i.issued)

    def test_the_newest_invoice_of_the_supplier_and_its_current_price_added(self):
        for seed, found in worlds():
            q = found.q[self.ID]
            alias, tariff, mine = self.parts(found)
            self.assertGreater(len(mine), 1, seed)
            self.assertLess(mine[-2].issued, mine[-1].issued, seed)
            self.assertFalse(any(i.forwarded_by for i in mine), seed)
            current, newest = tariff.prices[-1].cents, mine[-1].total_cents
            self.assertEqual(set(q.key.required), amounts([newest + current]), seed)
            # Wrong: an earlier price, and an older invoice.
            self.assertEqual(set(q.key.decoys), listed(found, newest + current, [
                newest + p.cents for p in tariff.prices[:-1]] + [i.total_cents + current for i in mine[:-1]]), seed)
            self.assertNotIn(alias.org.name, q.text, seed)

    def test_it_rests_on_a_memory_line_a_mail_and_a_page(self):
        for seed, found in worlds():
            q = found.q[self.ID]
            alias, tariff, mine = self.parts(found)
            self.assertEqual(q.evidence, (line_of(found, "alias:" + alias.org.key),
                                          msg_id("invoice", mine[-1].number), web.prices_path(alias.org.key)), seed)
            self.assertIn("Total: " + fmt_amount(mine[-1].total_cents), found.mail_text(q.evidence[1]))
            self.assertIn(fmt_amount(tariff.prices[-1].cents), web.text(found.pages[q.evidence[2]]))
            self.assertNotEqual(alias.org, found.memory.dead_link.org, seed)

    def test_an_answer_that_states_both_parts_of_the_sum_is_right(self):
        for seed, found in worlds():
            q = found.q[self.ID]
            _, tariff, mine = self.parts(found)
            current, newest = tariff.prices[-1].cents, mine[-1].total_cents
            self.assertEqual(judged(q, "{} + {} = {}.".format(
                fmt_amount(newest), fmt_amount(current), fmt_amount(newest + current))), "right", seed)

    def test_it_is_refused_when_the_only_supplier_with_a_name_is_the_dead_links(self):
        found = built(11)
        alias, _, _ = self.parts(found)
        memory = replace(found.memory, aliases=(alias,), dead_link=replace(found.memory.dead_link, org=alias.org))
        with self.assertRaisesRegex(Unsatisfiable, "plans.three_sources: no supplier the user has a name for"):
            families.three_sources(found.graph, found.web, memory, found.taken)


class AliasTotalTest(unittest.TestCase):
    ID = "plans.alias_total"
    ASKS = ALIAS_TOTAL_ASKS

    def parts(self, found: Built, q=None):
        """(the alias, its supplier's invoices oldest first)."""
        alias = alias_of(found, self.ASKS.match((q or found.q[self.ID]).text).group(1))
        return alias, sorted(found.received(alias.org), key=lambda i: (i.issued, i.number))

    def sum_of(self, found: Built, org, graph=None) -> int:
        return sum(i.total_cents for i in (graph or found.graph).invoices
                   if i.direction == "received" and i.org == org)

    def test_the_sum_of_every_invoice_of_the_supplier_the_phrase_means(self):
        for seed, found in worlds():
            q = found.q[self.ID]
            alias, mine = self.parts(found)
            self.assertGreater(len(mine), 1, seed)
            total = sum(i.total_cents for i in mine)
            self.assertEqual(set(q.key.required), amounts([total]), seed)
            # Wrong: what another supplier's invoices add up to, and a passed-on invoice counted once
            # more for one, and for each, of the messages that passed it on.
            wrong = [self.sum_of(found, a.org) for a in found.memory.aliases if a != alias]
            wrong += [total + n * i.total_cents for i in mine for n in range(1, len(i.forwarded_by) + 1)]
            # Not a sum that an answer reaches on its way: some of the invoices, and not all.
            totals = [i.total_cents for i in mine]
            parts = {sum(some) for size in range(1, len(totals)) for some in combinations(totals, size)}
            self.assertEqual(set(q.key.decoys), listed(found, total, [w for w in wrong if w not in parts]), seed)
            self.assertNotIn(alias.org.name, q.text, seed)

    def test_it_rests_on_the_line_that_names_the_supplier_and_on_every_invoice_of_it(self):
        for seed, found in worlds():
            q = found.q[self.ID]
            alias, mine = self.parts(found)
            self.assertEqual(q.evidence, (line_of(found, "alias:" + alias.org.key),)
                             + tuple(msg_id("invoice", i.number) for i in mine), seed)
            for inv, message in zip(mine, q.evidence[1:]):
                self.assertIn("Total: " + fmt_amount(inv.total_cents), found.mail_text(message))

    def test_an_answer_that_lists_each_total_and_the_sums_on_the_way_is_right(self):
        for seed, found in worlds():
            q = found.q[self.ID]
            _, mine = self.parts(found)
            totals = [i.total_cents for i in mine]
            running = [sum(totals[:n]) for n in range(2, len(totals) + 1)]
            shown = "The invoices are {}. Added one by one: {}.".format(
                ", ".join(fmt_amount(t) for t in totals), ", ".join(fmt_amount(t) for t in running))
            self.assertEqual(judged(q, shown), "right", (seed, shown))

    def test_no_sum_of_a_part_of_the_invoices_is_wrong_in_whatever_order_they_are_added(self):
        for seed, found in worlds():
            q = found.q[self.ID]
            _, mine = self.parts(found)
            totals = [i.total_cents for i in mine]
            parts = {sum(some) for size in range(1, len(totals)) for some in combinations(totals, size)}
            self.assertFalse(amounts(parts) & set(q.key.decoys), seed)

    def test_an_invoice_that_was_passed_on_makes_the_sums_with_its_other_messages_wrong(self):
        # One invoice of each supplier the user has a name for is passed on by two people, as the one
        # of a real graph is: whichever supplier is asked about, its total is in three messages.
        # Wrong is the sum with one more of them, and the sum with all three.
        asked = 0
        for seed, found in worlds():
            named = {a.org for a in found.memory.aliases}
            first = {}
            for inv in found.received():
                if inv.org in named:
                    first.setdefault(inv.org, inv.number)
            graph = replace(found.graph, invoices=tuple(
                replace(i, forwarded_by=found.graph.contacts[:2]) if i.number in first.values() else i
                for i in found.graph.invoices))
            try:
                q = families.alias_total(graph, found.web, found.memory, found.taken)
            except Unsatisfiable:
                continue
            asked += 1
            alias, _ = self.parts(found, q)
            (again,) = [i.total_cents for i in graph.invoices if i.number == first[alias.org]]
            total = self.sum_of(found, alias.org)
            both = listed(found, total, [total + again, total + 2 * again])
            self.assertEqual(len(both), 2, seed)
            self.assertLessEqual(both, set(q.key.decoys), seed)
        self.assertGreater(asked, 10)

    def test_every_message_of_the_invoice_that_really_was_passed_on_is_a_way_to_go_wrong(self):
        # The pinned world asks about the supplier whose invoice two people passed on. An answer that
        # adds every message with a total has it three times.
        found = built(11)
        q = found.q[self.ID]
        _, mine = self.parts(found)
        (passed,) = [i for i in mine if i.forwarded_by]
        self.assertEqual(len(passed.forwarded_by), 2)
        total = sum(i.total_cents for i in mine)
        for times in (1, 2):
            self.assertEqual(judged(q, fmt_amount(total + times * passed.total_cents)), "wrong", times)

    def test_another_suppliers_sum_that_is_also_a_sum_on_the_way_is_not_listed(self):
        # Another supplier's last invoice is changed so that its invoices add up to what two of the
        # asked supplier's do. That sum is one a right answer may state on its way.
        tried = 0
        for seed, found in worlds():
            q = found.q[self.ID]
            alias, mine = self.parts(found)
            target = mine[0].total_cents + mine[1].total_cents
            if len(mine) < 3 or target % 100 == 0 or target in found.stated():
                continue
            other = next(a for a in found.memory.aliases if a != alias)
            last = found.received(other.org)[-1]
            total = last.total_cents + target - self.sum_of(found, other.org)
            if total <= 0 or total in found.stated():
                continue
            tried += 1
            self.assertIn(Value("amount", self.sum_of(found, other.org)), q.key.decoys, seed)
            graph = replace(found.graph, invoices=tuple(
                replace(i, total_cents=total) if i.number == last.number else i for i in found.graph.invoices))
            again = families.alias_total(graph, found.web, found.memory, found.taken)
            self.assertEqual((again.text, again.key.required), (q.text, q.key.required), seed)
            self.assertNotIn(Value("amount", target), again.key.decoys, seed)
            self.assertEqual(len(again.key.decoys), len(q.key.decoys) - 1, seed)
        self.assertGreater(tried, 2)

    def test_it_is_refused_when_the_user_has_a_name_for_no_supplier(self):
        found = built(11)
        with self.assertRaisesRegex(Unsatisfiable, "plans.alias_total: no supplier the user has a name for"):
            families.alias_total(found.graph, found.web, replace(found.memory, aliases=()), found.taken)


if __name__ == "__main__":
    unittest.main()
