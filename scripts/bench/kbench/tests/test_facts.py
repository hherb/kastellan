"""The fact graph: its shapes, its sizes, and every deliberate trap in it."""
from __future__ import annotations

import dataclasses
import re
import unittest
from datetime import date, datetime, timedelta, timezone
from unittest import mock

from kbench import facts

ANCHOR = date(2026, 12, 22)
G = facts.build_graph(11, ANCHOR)

INVOICE_NUMBER = re.compile(r"[A-Z]{2}-[0-9]{5}")
BOOKING_REF = re.compile(r"[A-Z]{2}[0-9]-[A-Z]{3}")


def walk(value):
    """Every value reachable from a graph, the dataclasses themselves included."""
    yield value
    if dataclasses.is_dataclass(value):
        for field in dataclasses.fields(value):
            yield from walk(getattr(value, field.name))
    elif isinstance(value, tuple):
        for item in value:
            yield from walk(item)


def received(g):
    return [i for i in g.invoices if i.direction == "received"]


def sent(g):
    return [i for i in g.invoices if i.direction == "sent"]


def by_booked_on(g):
    return sorted(g.bookings, key=lambda b: b.booked_on)


class GraphTest(unittest.TestCase):
    def test_same_inputs_same_graph(self):
        self.assertEqual(facts.build_graph(11, ANCHOR), G)
        self.assertNotEqual(facts.build_graph(12, ANCHOR), G)

    def test_a_later_anchor_shifts_every_date_and_nothing_else(self):
        later = facts.build_graph(11, ANCHOR + timedelta(days=30))
        self.assertEqual([i.number for i in later.invoices], [i.number for i in G.invoices])
        self.assertEqual([(i.issued - ANCHOR) for i in G.invoices],
                         [(i.issued - later.anchor) for i in later.invoices])
        before, after = list(walk(G)), list(walk(later))
        self.assertEqual(len(before), len(after))
        for a, b in zip(before, after):
            if isinstance(a, date):  # a datetime is a date too
                self.assertEqual(b - a, timedelta(days=30))
            elif not dataclasses.is_dataclass(a) and not isinstance(a, tuple):
                self.assertEqual(a, b)

    def test_identifier_shapes_and_uniqueness(self):
        numbers = [i.number for i in G.invoices]
        refs = [b.ref for b in G.bookings]
        for number in numbers:
            self.assertTrue(INVOICE_NUMBER.fullmatch(number), number)
        for ref in refs:
            self.assertTrue(BOOKING_REF.fullmatch(ref), ref)
        self.assertEqual(len(set(numbers)), len(numbers))
        self.assertEqual(len(set(refs)), len(refs))

    def test_no_date_lies_within_three_days_either_side_of_the_anchor(self):
        seen = 0
        for value in walk(G):
            if isinstance(value, datetime):
                self.assertEqual(value.utcoffset(), timedelta(0))
                value = value.date()
            elif not isinstance(value, date) or value is G.anchor:
                continue
            seen += 1
            self.assertGreater(abs((value - ANCHOR).days), 3, value)
        self.assertGreater(seen, 100)

    def test_every_fact_that_becomes_a_mail_is_at_least_four_days_old(self):
        mailed = [d for i in G.invoices for d in (i.issued, i.paid_on, i.reminder_on) if d]
        mailed += [b.issued for b in G.bills]
        mailed += [d for b in G.bookings for d in (b.booked_on,) + b.reminders]
        self.assertLessEqual(max(mailed), ANCHOR - timedelta(days=4))

    def test_another_attempt_gives_another_graph_for_the_same_seed(self):
        other = facts.build_graph(11, ANCHOR, attempt=1)
        self.assertEqual(other.attempt, 1)
        self.assertNotEqual(other.invoices, G.invoices)
        self.assertNotEqual(other.bills, G.bills)
        self.assertNotEqual(other.bookings, G.bookings)

    def test_amounts_never_have_zero_cents(self):
        amounts = [i.total_cents for i in G.invoices]
        amounts += [line.cents for i in G.invoices for line in i.lines]
        amounts += [b.amount_cents for b in G.bills]
        for cents in amounts:
            self.assertNotEqual(cents % 100, 0)
            self.assertGreater(cents, 0)

    def test_invoice_total_is_the_sum_of_its_lines(self):
        for inv in G.invoices:
            self.assertEqual(inv.total_cents, sum(line.cents for line in inv.lines))

    def test_invoice_shapes(self):
        for inv in received(G):
            self.assertTrue(6 <= len(inv.lines) <= 14)
        for inv in G.invoices:
            # A question names one line, so no description may repeat in an invoice.
            self.assertEqual(len({line.desc for line in inv.lines}), len(inv.lines))
            self.assertTrue(10000 <= inv.customer_no <= 99999)
            self.assertTrue(10 <= (ANCHOR - inv.issued).days <= 330)
            self.assertGreater(inv.due, inv.issued)

    def test_trap_sent_invoices_exist_beside_received(self):
        self.assertEqual(len(received(G)), 14)
        self.assertEqual(len(sent(G)), 4)
        self.assertEqual(len(G.invoices), 18)
        suppliers = [i.org for i in received(G)]
        self.assertEqual(len(set(suppliers)), 5)
        for org in suppliers:
            self.assertEqual(org.kind, "trade")
            self.assertGreaterEqual(suppliers.count(org), 2)
        for inv in sent(G):
            self.assertNotIn(inv.org, suppliers)
            self.assertEqual((inv.paid_on, inv.reminder_on, inv.forwarded_by), (None, None, ()))

    def test_trap_reminder_then_receipt(self):
        reminded = [i for i in G.invoices if i.reminder_on]
        self.assertEqual(len(reminded), 1)
        inv = reminded[0]
        self.assertEqual(inv.direction, "received")
        self.assertLess(inv.due, inv.reminder_on)
        self.assertLess(inv.reminder_on, inv.paid_on)
        paid = [i for i in received(G) if i.paid_on]
        self.assertEqual(len(paid), 4)
        for i in paid:
            self.assertGreater(i.paid_on, i.issued)
        self.assertGreaterEqual(len([i for i in received(G) if not i.paid_on]), 4)

    def test_trap_forwarded_twice_is_unpaid(self):
        forwarded = [i for i in G.invoices if i.forwarded_by]
        self.assertEqual(len(forwarded), 1)
        inv = forwarded[0]
        self.assertEqual(inv.direction, "received")
        self.assertIsNone(inv.paid_on)
        self.assertEqual(len(set(inv.forwarded_by)), 2)
        for person in inv.forwarded_by:
            self.assertIn(person, G.contacts)

    def test_utilities_have_eighteen_monthly_bills(self):
        utilities = [o for o in G.orgs if o.kind == "utility"]
        self.assertEqual(len(utilities), 4)
        self.assertEqual(len(G.bills), 72)
        for org in utilities:
            days = sorted(b.issued for b in G.bills if b.org == org)
            self.assertEqual(len(days), 18)
            self.assertTrue(5 <= (ANCHOR - days[-1]).days <= 40)
            months = [(d.year, d.month) for d in days]
            self.assertEqual(len(set(months)), 18)  # the month names the bill's file
            for a, b in zip(days, days[1:]):
                self.assertTrue(28 <= (b - a).days <= 31)

    def test_trap_newest_bill_of_first_utility_has_no_pdf(self):
        first = [o for o in G.orgs if o.kind == "utility"][0]
        newest = max((b for b in G.bills if b.org == first), key=lambda b: b.issued)
        self.assertFalse(newest.has_pdf)
        self.assertEqual([b for b in G.bills if not b.has_pdf], [newest])

    def test_trap_old_booking_with_newer_reminders(self):
        newest_five = by_booked_on(G)[-5:]
        old = [b for b in G.bookings if b.reminders]
        self.assertEqual(len(old), 1)
        self.assertNotIn(old[0], newest_five)
        self.assertEqual(len(set(old[0].reminders)), 2)
        self.assertGreater(min(old[0].reminders), max(b.booked_on for b in G.bookings))

    def test_trap_old_booking_resent_with_a_newer_invoice(self):
        ordered = by_booked_on(G)
        old = [b for b in G.bookings if b.resent_with]
        self.assertEqual(len(old), 1)
        self.assertIn(old[0], ordered[:4])
        self.assertEqual(old[0].reminders, ())
        carrier = [i for i in G.invoices if i.number == old[0].resent_with]
        self.assertEqual(len(carrier), 1)
        self.assertEqual(carrier[0].direction, "received")
        self.assertEqual(carrier[0].forwarded_by, ())
        self.assertGreater(carrier[0].issued, ordered[-5].booked_on)

    def test_bookings_are_nine_on_distinct_days(self):
        days = [b.booked_on for b in G.bookings]
        self.assertEqual(len(days), 9)
        self.assertEqual(len(set(days)), 9)
        for b in G.bookings:
            self.assertTrue(6 <= (ANCHOR - b.booked_on).days <= 400)
            self.assertEqual(b.org.kind, "transport")
            departs = [leg.depart for leg in b.legs]
            self.assertEqual(departs, sorted(set(departs)))
            for leg in b.legs:
                self.assertTrue(5 <= (leg.depart.date() - b.booked_on).days <= 60)
                self.assertNotEqual(leg.origin, leg.dest)
            for a, c in zip(b.legs, b.legs[1:]):
                self.assertEqual(a.dest, c.origin)
            places = [b.legs[0].origin] + [leg.dest for leg in b.legs]
            self.assertEqual(len(set(places)), len(places))

    def test_three_bookings_are_multi_leg_and_one_was_sent_three_times(self):
        legs = [len(b.legs) for b in G.bookings]
        self.assertEqual(len([n for n in legs if n in (2, 3)]), 3)
        self.assertEqual(len([n for n in legs if n == 1]), 6)
        self.assertEqual(sorted(b.copies for b in G.bookings), [1] * 8 + [3])

    def test_never_visited_is_on_no_leg(self):
        places = {p for b in G.bookings for leg in b.legs for p in (leg.origin, leg.dest)}
        self.assertNotIn(G.never_visited, places)
        self.assertIn(G.never_visited, facts.PLACES)

    def test_addresses_are_all_under_reserved_example_domains(self):
        parties = [G.me] + list(G.contacts) + list(G.orgs)
        for party in parties:
            local, _, domain = party.email.partition("@")
            self.assertTrue(local)
            self.assertRegex(domain, r"^(?:[a-z-]+\.)?example\.(?:com|org|net)$")
        self.assertEqual(len({p.email for p in parties}), len(parties))

    def test_organisations(self):
        keys = [o.key for o in G.orgs]
        self.assertEqual(len(set(keys)), len(keys))
        for key in keys:
            self.assertRegex(key, r"^[a-z]{2,16}$")
        self.assertGreaterEqual(len([o for o in G.orgs if o.kind == "noise"]), 12)
        self.assertEqual({o.kind for o in G.orgs}, {"utility", "trade", "transport", "noise"})
        for item in [i.org for i in G.invoices] + [b.org for b in G.bills + G.bookings]:
            self.assertIn(item, G.orgs)

    def test_fixed_lists_are_large_ascii_and_free_of_identifiers(self):
        orgs = facts.UTILITY_NAMES + facts.TRADE_NAMES + facts.TRANSPORT_NAMES + facts.NOISE_NAMES
        for names, least in ((facts.PEOPLE, 40), (orgs, 60), (facts.PLACES, 40)):
            self.assertGreaterEqual(len(set(names)), least)
            self.assertEqual(len(set(names)), len(names))
        for text in facts.PEOPLE + orgs + facts.PLACES + facts.ITEMS:
            self.assertTrue(all(32 <= ord(c) < 127 for c in text), text)
            self.assertFalse(INVOICE_NUMBER.search(text) or BOOKING_REF.search(text), text)
        firsts = [name.split()[0].lower() for name in orgs]
        self.assertEqual(len(set(firsts)), len(firsts))  # the first word is the org's key

    def test_no_word_is_shared_between_people_organisations_and_places(self):
        # A question about a person, a sender or a place must not also match another kind.
        orgs = facts.UTILITY_NAMES + facts.TRADE_NAMES + facts.TRANSPORT_NAMES + facts.NOISE_NAMES
        words = [{word.lower() for name in names for word in name.split() if len(word) >= 4}
                 for names in (facts.PEOPLE, orgs, facts.PLACES)]
        people, organisations, places = words
        self.assertEqual(people & organisations, set())
        self.assertEqual(people & places, set())
        self.assertEqual(organisations & places, set())

    def test_a_constraint_that_cannot_be_met_raises(self):
        calls = []
        with self.assertRaisesRegex(RuntimeError, "nothing"):
            facts._draw(lambda: calls.append(1), lambda value: False, "nothing")
        self.assertEqual(len(calls), 1000)

    def test_no_invoice_to_remind_of_is_said_in_words(self):
        # Every invoice issued ten days ago and due after the anchor.
        real = facts._between
        with mock.patch.object(facts, "_between", lambda stream, lo, hi: 10 if (lo, hi) == (10, 330)
                               else real(stream, lo, hi)):
            with self.assertRaisesRegex(facts.CannotBuild, "no invoice was due long enough ago"):
                facts.build_graph(11, ANCHOR)

    def test_fact_dates_are_every_day_the_facts_name_and_the_days_about_the_anchor(self):
        taken = facts.fact_dates(G)
        for inv in G.invoices:
            for day in (inv.issued, inv.due, inv.paid_on, inv.reminder_on):
                if day:
                    self.assertIn(day, taken)
        for bill in G.bills:
            self.assertIn(bill.issued, taken)
        for booking in G.bookings:
            for day in (booking.booked_on,) + booking.reminders + tuple(leg.depart.date() for leg in booking.legs):
                self.assertIn(day, taken)
        for offset in range(-3, 4):
            self.assertIn(ANCHOR + timedelta(days=offset), taken)
        self.assertNotIn(ANCHOR + timedelta(days=4), taken - {d for b in G.bookings for leg in b.legs
                                                             for d in [leg.depart.date()]}
                         - {i.due for i in G.invoices})
        self.assertNotIn(None, taken)
        self.assertEqual(facts.fact_dates(G), taken)

    def test_dates_are_aware_and_graph_is_frozen(self):
        self.assertIs(G.bookings[0].legs[0].depart.tzinfo, timezone.utc)
        with self.assertRaises(dataclasses.FrozenInstanceError):
            G.seed = 1


if __name__ == "__main__":
    unittest.main()
