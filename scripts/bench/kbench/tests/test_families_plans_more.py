"""The five plans families that generator version 7 added, each recomputed here by another route.

`memory_then_web` and `three_sources` start from what the user calls a supplier, `web_then_mail`
from a page, `discounted_item` from an invoice's PDF and a memory line, `alias_total` adds up every
invoice of a supplier. None lists as wrong a value that a right answer passes on its way (issue
1104): each test here says an answer that shows its working.
"""
from __future__ import annotations

import re
import unittest
from dataclasses import replace
from itertools import combinations

from kbench import memfacts, web
from kbench.families import ANSWER_RULE, Unsatisfiable, Value
from kbench.families import plans as families
from kbench.forms import fmt_amount, fmt_date
from kbench.mail import msg_id
from kbench.tests.test_families_plans import ASKED, Built, amounts, built, judged, worlds

MORE = ("plans.memory_then_web", "plans.web_then_mail", "plans.discounted_item", "plans.three_sources",
        "plans.alias_total")
PHRASE = r"(the (?:forge|yard|studio))"


def alias_of(found: Built, phrase: str):
    (alias,) = [a for a in found.memory.aliases if a.phrase == phrase]
    return alias


def line_of(found: Built, name: str) -> str:
    """The id of the memory line of this name."""
    return memfacts.line_ids(found.memory)[name]


def listed(found: Built, required: int, wrong) -> set:
    """The wrong values a key of these families lists: those of `wrong` that keep the rules of a
    worked-out key. One with no cents, one the world states and the wanted value itself are left out."""
    return amounts(cents for cents in wrong if cents % 100 and cents not in found.stated() and cents != required)


def priced(found: Built) -> list:
    """The suppliers the user has a name for that charge a fee, as (alias, tariff)."""
    return [(a, found.tariff[a.org.key]) for a in found.memory.aliases if a.org.key in found.tariff]


class TogetherTest(unittest.TestCase):
    def test_the_five_are_asked_after_the_five_there_were(self):
        self.assertEqual(tuple(ASKED)[5:], MORE)
        self.assertEqual({ident: ASKED[ident] for ident in MORE}, {
            "plans.memory_then_web": ("dev", False), "plans.web_then_mail": ("dev", False),
            "plans.discounted_item": ("dev", False), "plans.three_sources": ("test", False),
            "plans.alias_total": ("test", False)})

    def test_the_five_can_be_asked_one_by_one(self):
        found = built(11)
        asked = [family(found.graph, found.web, found.memory, found.taken) for family in (
            families.memory_then_web, families.web_then_mail, families.discounted_item,
            families.three_sources, families.alias_total)]
        self.assertEqual(asked, [found.q[ident] for ident in MORE])


class LeftOutTest(unittest.TestCase):
    """A wrong value that would break a rule is left out, and the question is still asked."""

    def test_a_whole_amount_among_the_wrong_values_does_not_cost_the_choice(self):
        stated = frozenset({70000})
        self.assertEqual(families._listed(12345, [20000, 30001, 70000, 12345, 30001, 40002], stated), [30001, 40002])

    def test_a_wanted_value_that_breaks_a_rule_does(self):
        self.assertEqual(families._listed(12300, [30001], frozenset()), [])
        self.assertEqual(families._listed(12345, [30001], frozenset({12345})), [])

    def test_so_does_a_choice_that_no_wrong_value_is_left_of(self):
        self.assertEqual(families._listed(12345, [20000, 12345], frozenset()), [])

    def test_in_most_worlds_nothing_was_left_out(self):
        # The traps are what a family is for: one may go missing in a world, not in many.
        for ident, fewest in (("plans.memory_then_web", 3), ("plans.three_sources", 3), ("plans.alias_total", 2),
                              ("plans.discounted_item", 1)):
            counts = [len(found.q[ident].key.decoys) for _, found in worlds()]
            self.assertGreater(sum(count >= fewest for count in counts), 0.8 * len(counts), (ident, counts))

    def test_the_sum_family_is_asked_though_another_suppliers_sum_is_a_whole_amount(self):
        # One of the two other suppliers is given a last invoice that makes its sum whole: the sum is
        # left out of the wrong values, and the question stays what it was.
        found = built(11)
        q = found.q["plans.alias_total"]
        asked = alias_of(found, AliasTotalTest.ASKS.match(q.text).group(1))
        other = next(a for a in found.memory.aliases if a != asked)
        theirs = found.received(other.org)
        short = -sum(i.total_cents for i in theirs) % 100
        self.assertTrue(short)
        graph = replace(found.graph, invoices=tuple(
            replace(i, total_cents=i.total_cents + short) if i.number == theirs[-1].number else i
            for i in found.graph.invoices))
        again = families.alias_total(graph, found.web, found.memory, found.taken)
        self.assertEqual((again.text, again.key.required), (q.text, q.key.required))
        self.assertEqual(len(again.key.decoys), len(q.key.decoys) - 1)


class MemoryThenWebTest(unittest.TestCase):
    ID = "plans.memory_then_web"
    ASKS = re.compile(r"At its current price, what does " + PHRASE + r" charge in total for ([0-9]) (.+)s\? ")

    def parts(self, found: Built):
        phrase, units, unit = self.ASKS.match(found.q[self.ID].text).groups()
        alias = alias_of(found, phrase)
        tariff = found.tariff[alias.org.key]
        self.assertEqual(unit, tariff.unit)
        return alias, tariff, int(units)

    def test_so_many_units_at_the_current_price_of_the_supplier_the_phrase_means(self):
        for seed, found in worlds():
            q = found.q[self.ID]
            alias, tariff, units = self.parts(found)
            self.assertTrue(2 <= units <= 9, seed)
            wanted = units * tariff.prices[-1].cents
            self.assertEqual(set(q.key.required), amounts([wanted]), seed)
            # Wrong: an earlier price of this supplier, and the price of another the user has a name for.
            others = [t.prices[-1].cents for a, t in priced(found) if a != alias]
            self.assertEqual(set(q.key.decoys), listed(found, wanted, [units * p.cents for p in tariff.prices[:-1]]
                                                       + [units * cents for cents in others]), seed)
            self.assertNotIn(alias.org.name, q.text, seed)

    def test_it_rests_on_the_line_that_names_the_supplier_and_on_its_price_page(self):
        for seed, found in worlds():
            q = found.q[self.ID]
            alias, tariff, _ = self.parts(found)
            self.assertEqual(q.evidence, (line_of(found, "alias:" + alias.org.key), web.prices_path(alias.org.key)))
            self.assertIn(alias.phrase, found.lines[int(q.evidence[0][3:])])
            self.assertIn(fmt_amount(tariff.prices[-1].cents), web.text(found.pages[q.evidence[1]]))

    def test_it_keeps_off_the_dead_links_supplier(self):
        # `first_plan_fails` asks about that one, in the same words; a memory line gives a wrong address
        # for its price list, which is the trap of that family and not of this one.
        for seed, found in worlds():
            alias, _, _ = self.parts(found)
            self.assertNotEqual(alias.org, found.memory.dead_link.org, seed)

    def test_an_answer_that_states_the_price_of_one_unit_is_right(self):
        for seed, found in worlds():
            q = found.q[self.ID]
            _, tariff, units = self.parts(found)
            current = tariff.prices[-1].cents
            self.assertEqual(judged(q, "{} x {} = {}.".format(units, fmt_amount(current), fmt_amount(units * current))),
                             "right", seed)

    def test_it_is_refused_when_the_only_supplier_with_a_name_is_the_dead_links(self):
        found = built(11)
        alias, _, _ = self.parts(found)
        memory = replace(found.memory, aliases=(alias,), dead_link=replace(found.memory.dead_link, org=alias.org))
        with self.assertRaisesRegex(Unsatisfiable, "plans.memory_then_web: no supplier the user has a name for"):
            families.memory_then_web(found.graph, found.web, memory, found.taken)


class WebThenMailTest(unittest.TestCase):
    ID = "plans.web_then_mail"
    ASKS = re.compile(r"On what date does the first leg of the booking I made most recently with the operator of "
                      r"the (.+) at (.+) depart\? ")

    def parts(self, found: Built):
        """(the landmark, the operator's bookings oldest first)."""
        kind, place = self.ASKS.match(found.q[self.ID].text).groups()
        (mark,) = [m for m in found.web.landmarks if (m.kind, m.place) == (kind, place)]
        return mark, sorted((b for b in found.graph.bookings if b.org == mark.operator), key=lambda b: b.booked_on)

    def own_days(self, booking) -> set:
        """(month, day) of every day the booking's mail states: its legs and the day it was made."""
        return {(d.month, d.day) for d in [leg.depart.date() for leg in booking.legs] + [booking.booked_on]}

    def test_the_day_the_operators_newest_booking_starts(self):
        for seed, found in worlds():
            q = found.q[self.ID]
            mark, mine = self.parts(found)
            self.assertGreater(len(mine), 1, seed)
            newest = mine[-1]
            self.assertEqual(q.key.required, (Value("date", newest.legs[0].depart.date().isoformat()),), seed)
            # Wrong: the day another booking of the world starts, the operator's older ones among them.
            # Not a day the booking's own mail states, in whatever year, and not a day an invoice is due.
            due = {i.due for i in found.received()}
            others = {b.legs[0].depart.date() for b in found.graph.bookings if b.ref != newest.ref}
            others = {d.isoformat() for d in others if (d.month, d.day) not in self.own_days(newest) and d not in due}
            self.assertEqual({v.value for v in q.key.decoys}, others, seed)
            self.assertTrue(all(v.kind == "date" for v in q.key.decoys))
            self.assertNotIn(mark.operator.name, q.text, seed)

    def test_the_older_bookings_with_the_operator_are_nearly_always_among_the_wrong_days(self):
        # They are the trap of "most recently"; one is left out only where a rule above takes it.
        listed = total = 0
        for seed, found in worlds():
            q = found.q[self.ID]
            _, mine = self.parts(found)
            older = {b.legs[0].depart.date().isoformat() for b in mine[:-1]}
            total += len(older)
            listed += len(older & {v.value for v in q.key.decoys})
        self.assertGreater(listed, 0.9 * total)

    def test_a_day_on_which_an_invoice_is_due_is_not_listed_as_wrong(self):
        # `mail.one_fact` wants the day an invoice is due. Were that day wrong here, the two keys
        # would clash whichever landmark was asked about.
        found = built(11)
        q = found.q[self.ID]
        day = q.key.decoys[0].value
        first = found.received()[0]
        graph = replace(found.graph, invoices=tuple(
            replace(i, due=type(i.due).fromisoformat(day)) if i.number == first.number else i
            for i in found.graph.invoices))
        again = families.web_then_mail(graph, found.web, found.memory, found.taken)
        self.assertEqual((again.text, again.key.required), (q.text, q.key.required))
        self.assertEqual(set(again.key.decoys), set(q.key.decoys) - {Value("date", day)})

    def test_another_booking_that_starts_on_the_day_wanted_does_not_stop_the_question(self):
        # The day is still the answer; it is only no wrong value as well.
        found = built(11)
        q = found.q[self.ID]
        _, mine = self.parts(found)
        newest, other = mine[-1], next(b for b in found.graph.bookings if b.org != mine[-1].org)
        moved = replace(other, legs=(replace(other.legs[0], depart=newest.legs[0].depart),) + other.legs[1:])
        graph = replace(found.graph, bookings=tuple(moved if b.ref == other.ref else b for b in found.graph.bookings))
        again = families.web_then_mail(graph, found.web, found.memory, found.taken)
        self.assertEqual((again.text, again.key.required), (q.text, q.key.required))
        self.assertNotIn(q.key.required[0], again.key.decoys)

    def test_no_day_that_the_bookings_own_mail_states_is_wrong(self):
        # A date without its year states that day of any year (`normalise.states`).
        for seed, found in worlds():
            q = found.q[self.ID]
            newest = self.parts(found)[1][-1]
            wrong = {(int(v.value[5:7]), int(v.value[8:])) for v in q.key.decoys}
            self.assertFalse(self.own_days(newest) & wrong, seed)

    def test_it_rests_on_the_landmarks_page_and_on_the_booking(self):
        for seed, found in worlds():
            q = found.q[self.ID]
            mark, mine = self.parts(found)
            self.assertEqual(q.evidence, (web.landmark_path(mark.place), msg_id("booking", mine[-1].ref)), seed)
            self.assertIn("operated by {}.".format(mark.operator.name), web.text(found.pages[q.evidence[0]]))
            leg = mine[-1].legs[0]
            self.assertIn("Leg 1: {} to {}, departing {} at".format(leg.origin, leg.dest, fmt_date(leg.depart.date())),
                          found.mail_text(q.evidence[1]))

    def test_an_answer_with_the_reference_the_day_made_and_every_leg_is_right(self):
        for seed, found in worlds():
            q = found.q[self.ID]
            newest = self.parts(found)[1][-1]
            legs = ", then ".join(fmt_date(leg.depart.date()) for leg in newest.legs)
            self.assertEqual(judged(q, "Booking {}, made on {}, departs on {}.".format(
                newest.ref, fmt_date(newest.booked_on), legs)), "right", seed)
            self.assertEqual(judged(q, "It was made on {}.".format(fmt_date(newest.booked_on))), "incomplete", seed)

    def test_the_seed_decides_the_landmark(self):
        self.assertGreater(len({self.parts(found)[0].kind for _, found in worlds()}), 2)

    def test_it_is_refused_when_no_operator_has_two_bookings(self):
        found = built(11)
        graph = replace(found.graph, bookings=found.graph.bookings[:1])
        with self.assertRaisesRegex(Unsatisfiable, "plans.web_then_mail: no landmark"):
            families.web_then_mail(graph, found.web, found.memory, found.taken)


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
    ASKS = re.compile(r"What do all the invoices I have received from " + PHRASE + r" add up to\? ")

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
            # Wrong: what another supplier's invoices add up to, and a passed-on invoice counted twice.
            wrong = [self.sum_of(found, a.org) for a in found.memory.aliases if a != alias]
            wrong += [total + i.total_cents for i in mine if i.forwarded_by]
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

    def test_an_invoice_that_was_passed_on_makes_the_sum_with_it_twice_wrong(self):
        # One invoice of each supplier the user has a name for is passed on: whichever is asked about,
        # the forwarded copy is a second message with the same total.
        asked = 0
        for seed, found in worlds():
            named = {a.org for a in found.memory.aliases}
            first = {}
            for inv in found.received():
                if inv.org in named:
                    first.setdefault(inv.org, inv.number)
            graph = replace(found.graph, invoices=tuple(
                replace(i, forwarded_by=(found.graph.contacts[0],)) if i.number in first.values() else i
                for i in found.graph.invoices))
            try:
                q = families.alias_total(graph, found.web, found.memory, found.taken)
            except Unsatisfiable:
                continue
            asked += 1
            alias, _ = self.parts(found, q)
            (doubled,) = [i.total_cents for i in graph.invoices if i.number == first[alias.org]]
            self.assertIn(Value("amount", self.sum_of(found, alias.org) + doubled), q.key.decoys, seed)
        self.assertGreater(asked, 10)

    def test_it_is_refused_when_the_user_has_a_name_for_no_supplier(self):
        found = built(11)
        with self.assertRaisesRegex(Unsatisfiable, "plans.alias_total: no supplier the user has a name for"):
            families.alias_total(found.graph, found.web, replace(found.memory, aliases=()), found.taken)


if __name__ == "__main__":
    unittest.main()
