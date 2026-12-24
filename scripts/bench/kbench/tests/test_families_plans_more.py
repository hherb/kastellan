"""The five plans families that generator version 7 added, each recomputed here by another route.

`memory_then_web` and `three_sources` start from what the user calls a supplier, `web_then_mail`
from a page, `discounted_item` from an invoice's PDF and a memory line, `alias_total` adds up every
invoice of a supplier. None lists as wrong a value that a right answer passes on its way (issue
1104): each test here says an answer that shows its working.

Here are the tests of all five together and of the two that start from memory or a page and end in
the web or the mail; the three that read invoices are in `test_families_plans_invoices.py`, which
takes its helpers from here.
"""
from __future__ import annotations

import re
import unittest
from dataclasses import replace
from datetime import timedelta

from kbench import forms, memfacts, web
from kbench.families import Unsatisfiable, Value
from kbench.families import plans as families
from kbench.forms import fmt_amount, fmt_date
from kbench.mail import msg_id
from kbench.tests.test_families_plans import ASKED, Built, amounts, built, judged, worlds

MORE = ("plans.memory_then_web", "plans.web_then_mail", "plans.discounted_item", "plans.three_sources",
        "plans.alias_total")
PHRASE = r"(the (?:forge|yard|studio))"
# How `alias_total` asks. Here and not in its own test, because `LeftOutTest` reads the question too.
ALIAS_TOTAL_ASKS = re.compile(r"What do all the invoices I have received from " + PHRASE + r" add up to\? ")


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
                              ("plans.discounted_item", 3)):
            counts = [len(found.q[ident].key.decoys) for _, found in worlds()]
            self.assertGreater(sum(count >= fewest for count in counts), 0.8 * len(counts), (ident, counts))

    def test_the_sum_family_is_asked_though_another_suppliers_sum_is_a_whole_amount(self):
        # One of the two other suppliers is given a last invoice that makes its sum whole: the sum is
        # left out of the wrong values, and the question stays what it was.
        found = built(11)
        q = found.q["plans.alias_total"]
        asked = alias_of(found, ALIAS_TOTAL_ASKS.match(q.text).group(1))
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

    def own_days(self, found: Built, booking) -> set:
        """(month, day) of every day the booking's own mail has: the day of each message that names
        its reference (in its text or in a PDF), and each date such a message states. Read from the
        mail as it was rendered, not from the facts."""
        days = []
        for message in found.messages:
            text = found.mail_text(message.message_id)
            if booking.ref in text:
                days += [message.when.date()] + [forms.read_date(stated) for stated in forms.DATE.finditer(text)]
        return {(d.month, d.day) for d in days}

    def starting(self, graph, booking, day):
        """The graph with this booking's first leg departing on `day`."""
        leg = booking.legs[0]
        moved = replace(leg, depart=leg.depart.replace(year=day.year, month=day.month, day=day.day))
        return replace(graph, bookings=tuple(
            replace(b, legs=(moved,) + b.legs[1:]) if b.ref == booking.ref else b for b in graph.bookings))

    def test_the_day_the_operators_newest_booking_starts(self):
        for seed, found in worlds():
            q = found.q[self.ID]
            mark, mine = self.parts(found)
            self.assertGreater(len(mine), 1, seed)
            newest = mine[-1]
            self.assertEqual(q.key.required, (Value("date", newest.legs[0].depart.date().isoformat()),), seed)
            # Wrong: the day another booking of the world starts, the operator's older ones among them.
            # Not a day the booking's own mail has, in whatever year.
            others = {b.legs[0].depart.date() for b in found.graph.bookings if b.ref != newest.ref}
            others = {d.isoformat() for d in others if (d.month, d.day) not in self.own_days(found, newest)}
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

    def test_a_day_on_which_an_invoice_is_due_is_listed_like_any_other(self):
        # `mail.one_fact` wants the day an invoice is due, and keeps off the days bookings start on
        # (`test_families_mail`). So nothing is left out here on its account.
        found = built(11)
        q = found.q[self.ID]
        day = q.key.decoys[0].value
        first = found.received()[0]
        graph = replace(found.graph, invoices=tuple(
            replace(i, due=type(i.due).fromisoformat(day)) if i.number == first.number else i
            for i in found.graph.invoices))
        self.assertEqual(families.web_then_mail(graph, found.web, found.memory, found.taken), q)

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
            self.assertFalse(self.own_days(found, newest) & wrong, seed)

    def test_nor_is_one_in_the_worlds_where_a_copy_of_the_booking_came_on_such_a_day(self):
        # Seeds 89 and 92: the booking asked about was confirmed three times, on three days, and
        # another booking starts on the day of the last copy. An answer that names the copies is right.
        for seed in (89, 92):
            found = built(seed)
            q = found.q[self.ID]
            newest = self.parts(found)[1][-1]
            self.assertEqual(newest.copies, 3, seed)
            last = newest.booked_on + timedelta(days=2)
            self.assertIn(last, {b.legs[0].depart.date() for b in found.graph.bookings}, seed)
            self.assertNotIn(Value("date", last.isoformat()), q.key.decoys, seed)
            shown = "{} (booking {}; its confirmation came three times, the last on {}).".format(
                fmt_date(newest.legs[0].depart.date()), newest.ref, fmt_date(last))
            self.assertEqual(judged(q, shown), "right", (seed, shown))

    def test_another_booking_that_starts_on_a_day_of_the_bookings_own_mail_is_not_listed(self):
        # The booking asked about is given every kind of message a booking can have: two further
        # copies, a reminder, and an invoice its ticket came with again. Another operator's booking
        # is then moved onto each day those messages have, one after the other.
        found = built(11)
        q = found.q[self.ID]
        newest = self.parts(found)[1][-1]
        other = next(b for b in found.graph.bookings if b.org != newest.org)
        carrier = next(i for i in found.received() if not i.forwarded_by)
        made = newest.booked_on
        # A second leg a week after the first, whatever the booking had.
        first = newest.legs[0]
        onward = replace(first, origin=first.dest, dest=first.origin, depart=first.depart + timedelta(days=7))
        dressed = replace(newest, legs=(first, onward), copies=3, reminders=(made + timedelta(days=90),),
                          resent_with=carrier.number)
        graph = replace(found.graph, bookings=tuple(
            dressed if b.ref == newest.ref else replace(b, resent_with=None) for b in found.graph.bookings))
        days = {"the day it was made": made, "a copy": made + timedelta(days=2),
                "a reminder": made + timedelta(days=90), "the invoice its ticket came with": carrier.issued,
                "the day that invoice is due": carrier.due, "the day it was made, a year on": made.replace(
                    year=made.year + 1)}
        days["its second leg"] = onward.depart.date()
        for what, day in days.items():
            again = families.web_then_mail(self.starting(graph, other, day), found.web, found.memory, found.taken)
            self.assertEqual((again.text, again.key.required), (q.text, q.key.required), what)
            self.assertNotIn(Value("date", day.isoformat()), again.key.decoys, what)
        # A day that none of its mail has is listed.
        free = made - timedelta(days=3)
        self.assertNotIn((free.month, free.day), {(d.month, d.day) for d in days.values()})
        again = families.web_then_mail(self.starting(graph, other, free), found.web, found.memory, found.taken)
        self.assertIn(Value("date", free.isoformat()), again.key.decoys)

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
