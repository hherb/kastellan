"""The first eight mail questions and their answer keys, each checked against the trap it must avoid.

The two that generator version 7 added are in `test_families_mail_more.py`."""
from __future__ import annotations

import re
import unittest
from dataclasses import replace
from datetime import date, timedelta

from kbench import facts, mail, score
from kbench.families import ANSWER_RULE, ANY_REFERENCE, Key, Question, Unsatisfiable, Value, check_key
from kbench.families import mail as families

ANCHOR = date(2026, 12, 22)
G = facts.build_graph(11, ANCHOR)
MS = mail.render_world(G, 600)
QS = {q.id: q for q in families.instantiate(G, MS)}

IDS = ["mail.one_fact", "mail.newest_of_kind", "mail.list_since", "mail.read_pdf", "mail.newest_bookings",
       "mail.currently_due", "mail.final_destination", "mail.no_answer", "mail.paid", "mail.passed_on"]


def by_number(graph, number):
    return next(i for i in graph.invoices if i.number == number)


def number_in(text):
    return re.search(r"[A-Z]{2}-[0-9]{5}", text).group()


def ref_in(text):
    return re.search(r"[A-Z]{2}[0-9]-[A-Z]{3}", text).group()


def date_in(text):
    """The question's date, found by the one form `fmt_date` writes."""
    found = [ANCHOR - timedelta(days=n) for n in range(600)]
    return next(d for d in found if " " + mail.fmt_date(d) + "." in text)


def asked(sentence):
    """A question's text: the family's sentence and the rule every mail question carries."""
    return sentence + " " + ANSWER_RULE


def values(found):
    return [v.value for v in found]


def received(graph):
    return [i for i in graph.invoices if i.direction == "received"]


def first_utility(graph):
    return next(o for o in graph.orgs if o.kind == "utility")


def utility_bills(graph):
    return sorted((b for b in graph.bills if b.org == first_utility(graph)), key=lambda b: b.issued)


def bill_id(bill):
    return mail.msg_id("bill", "{}/{:%Y-%m}".format(bill.org.key, bill.issued))


def ask(graph, family):
    questions = families.instantiate(graph, mail.render_world(graph, 600))
    return next(q for q in questions if q.id == family)


def starting_on(graph, day):
    """The graph with its first booking's first leg moved onto this day."""
    booking = graph.bookings[0]
    leg = booking.legs[0]
    moved = replace(leg, depart=leg.depart.replace(year=day.year, month=day.month, day=day.day))
    return replace(graph, bookings=(replace(booking, legs=(moved,) + booking.legs[1:]),) + graph.bookings[1:])


def with_invoices(graph, change):
    """The graph with every invoice passed through `change`."""
    return replace(graph, invoices=tuple(change(i) for i in graph.invoices))


class ShapeTest(unittest.TestCase):
    def test_one_question_per_family_in_table_order(self):
        questions = families.instantiate(G, MS)
        self.assertEqual([q.id for q in questions], IDS)
        for q in questions:
            self.assertEqual((q.family, q.skill), (q.id, "mail"))

    def test_splits_and_quick_flags_match_the_table(self):
        self.assertEqual({q.id for q in QS.values() if q.quick},
                         {"mail.one_fact", "mail.newest_of_kind", "mail.currently_due"})
        self.assertEqual({q.id for q in QS.values() if q.split == "test"},
                         {"mail.read_pdf", "mail.newest_bookings", "mail.passed_on"})
        self.assertEqual({q.split for q in QS.values()}, {"dev", "test"})

    def test_every_question_is_its_sentence_and_then_the_answer_rule(self):
        self.assertEqual(ANSWER_RULE,
                         "Give only the answer itself, without listing other candidates or what you left out.")
        sentences = {
            "mail.one_fact": r"When is invoice [A-Z]{2}-\d{5} from [^?]+ due\?",
            "mail.newest_of_kind": r"By how much does my most recent [^?]+ bill differ from the one before it\?",
            "mail.list_since": r"List the invoice numbers of every invoice I received since \d+ \w+ \d{4}\.",
            "mail.read_pdf": r'Invoice [A-Z]{2}-\d{5} from [^?]+ has a PDF attached\. '
                             r'What do its items add up to without "[^"]+"\?',
            "mail.newest_bookings": r"List the booking references of my five most recently made bookings\.",
            "mail.currently_due": r"What is the total of the invoices \(not utility bills\) I have received "
                                  r"and not paid yet\?",
            "mail.final_destination": r"Where does the trip booked under [A-Z]{2}\d-[A-Z]{3} end\?",
            "mail.no_answer": r"What is the booking reference for my trip to [^?]+\?",
            "mail.paid": r"List the invoice numbers of the invoices I received that have since been paid\.",
            "mail.passed_on": r"[A-Z][a-z]+ [A-Z][a-z]+ passed an invoice on to me\. What is its total\?",
        }
        self.assertEqual(list(sentences), IDS)
        for q in QS.values():
            self.assertTrue(q.text.endswith(" " + ANSWER_RULE), q.text)
            sentence = q.text[:-len(" " + ANSWER_RULE)]
            self.assertIsNotNone(re.fullmatch(sentences[q.id], sentence), q.text)

    def test_deterministic(self):
        self.assertEqual(families.instantiate(G, MS), list(QS.values()))

    def test_no_key_holds_a_whole_unit_amount_or_a_value_on_both_sides(self):
        for q in QS.values():
            wanted = q.key.required + q.key.items
            for v in wanted + q.key.decoys:
                if v.kind == "amount":
                    self.assertNotEqual(v.value % 100, 0, q.id)
                    self.assertGreater(v.value, 0, q.id)
            self.assertFalse(set(wanted) & set(q.key.decoys), q.id)
            self.assertEqual(len(set(q.key.decoys)), len(q.key.decoys), q.id)
            self.assertEqual(len(set(wanted)), len(wanted), q.id)
            self.assertTrue(q.key.decoys, q.id)
            for found in (q.key.items, q.key.decoys):
                self.assertEqual(values(found), sorted(values(found)), q.id)

    def test_every_evidence_id_is_a_message(self):
        ids = {m.message_id for m in MS}
        for q in QS.values():
            self.assertTrue(set(q.evidence) <= ids, q.id)
            self.assertEqual(bool(q.evidence), q.id != "mail.no_answer", q.id)


class KeyTest(unittest.TestCase):
    def test_one_fact_key(self):
        q = QS["mail.one_fact"]
        inv = by_number(G, number_in(q.text))
        self.assertEqual(q.text, asked("When is invoice {} from {} due?".format(inv.number, inv.org.name)))
        self.assertEqual(q.key.required, (Value("date", inv.due.isoformat()),))
        self.assertEqual(q.key.items, ())
        self.assertEqual(inv.paid_on, None)
        self.assertEqual(inv.direction, "received")
        others = {i.due.isoformat() for i in received(G) if i.org == inv.org and i != inv}
        self.assertTrue(others)
        self.assertEqual(values(q.key.decoys), sorted(others))
        self.assertEqual(q.evidence, (mail.msg_id("invoice", inv.number),))

    def test_newest_of_kind_counts_the_attachmentless_bill(self):
        bills = utility_bills(G)
        q = QS["mail.newest_of_kind"]
        self.assertFalse(bills[-1].has_pdf)
        self.assertEqual(q.text, asked("By how much does my most recent {} bill differ from the one before it?"
                                       .format(first_utility(G).name)))
        self.assertEqual(q.key.required,
                         (Value("amount", abs(bills[-1].amount_cents - bills[-2].amount_cents)),))
        self.assertEqual(q.key.decoys,
                         (Value("amount", abs(bills[-2].amount_cents - bills[-3].amount_cents)),))
        self.assertEqual(sorted(q.evidence), sorted([bill_id(bills[-1]), bill_id(bills[-2])]))

    def test_newest_of_kind_goes_by_issue_date_not_by_order_in_the_graph(self):
        shuffled = replace(G, bills=tuple(reversed(G.bills)))
        self.assertEqual(ask(shuffled, "mail.newest_of_kind"), QS["mail.newest_of_kind"])

    def test_list_since_lists_the_received_invoices_issued_since(self):
        q = QS["mail.list_since"]
        since = date_in(q.text)
        self.assertEqual(q.text, asked("List the invoice numbers of every invoice I received since {}."
                                       .format(mail.fmt_date(since))))
        wanted = sorted(i.number for i in received(G) if i.issued >= since)
        self.assertEqual(values(q.key.items), wanted)
        self.assertEqual({v.kind for v in q.key.items + q.key.decoys}, {"id"})
        self.assertTrue(4 <= len(wanted) <= 9, wanted)
        self.assertEqual(q.key.required, ())
        self.assertEqual(sorted(q.evidence), sorted(mail.msg_id("invoice", n) for n in wanted))

    def test_list_since_has_no_invoice_within_two_days_of_its_date(self):
        for seed in range(1, 21):
            graph = facts.build_graph(seed, ANCHOR)
            try:
                q = ask(graph, "mail.list_since")
            except Unsatisfiable:
                continue
            since = date_in(q.text)
            for inv in graph.invoices:
                self.assertGreater(abs((inv.issued - since).days), 2, (seed, inv.number))

    def test_list_since_decoys_include_every_sent_invoice(self):
        q = QS["mail.list_since"]
        since = date_in(q.text)
        sent = {i.number for i in G.invoices if i.direction == "sent"}
        earlier = {i.number for i in received(G) if i.issued < since}
        self.assertTrue(sent and earlier)
        self.assertEqual(values(q.key.decoys), sorted(sent | earlier))

    def test_read_pdf_key_is_total_minus_the_named_line(self):
        q = QS["mail.read_pdf"]
        inv = by_number(G, number_in(q.text))
        desc = q.text.split('"')[1]
        self.assertEqual(q.text, asked('Invoice {} from {} has a PDF attached. What do its items add up to without '
                                       '"{}"?'.format(inv.number, inv.org.name, desc)))
        self.assertEqual(inv.direction, "received")
        line = next(x for x in inv.lines if x.desc == desc)
        rest = sum(x.cents for x in inv.lines if x != line)
        self.assertEqual(q.key.required, (Value("amount", rest),))
        self.assertEqual(q.key.decoys, (Value("amount", rest + inv.customer_no * 100),))
        self.assertEqual(q.evidence, (mail.msg_id("invoice", inv.number),))

    def test_read_pdf_leaves_out_a_line_that_keeps_the_cents(self):
        def two_lines(first, second):
            lines = (facts.Line("Grout", first), facts.Line("Gravel", second))
            return with_invoices(G, lambda i: replace(i, lines=lines, total_cents=first + second))

        # Without the 157 the rest is whole, so the other line is the one to leave out, wherever it sits.
        for first, second, left_out in ((157, 200, "Gravel"), (200, 157, "Grout")):
            q = families.read_pdf(two_lines(first, second))
            self.assertEqual(q.text.split('"')[1], left_out)
            self.assertEqual(q.key.required, (Value("amount", 157),))
        with self.assertRaisesRegex(Unsatisfiable, "read_pdf"):
            families.read_pdf(two_lines(200, 300))

    def test_newest_bookings_excludes_the_reminded_and_the_resent_old_ones(self):
        q = QS["mail.newest_bookings"]
        by_day = sorted(G.bookings, key=lambda b: b.booked_on)
        newest = sorted(b.ref for b in by_day[-5:])
        self.assertEqual(q.text, asked("List the booking references of my five most recently made bookings."))
        self.assertEqual(values(q.key.items), newest)
        self.assertEqual(values(q.key.decoys), sorted(b.ref for b in by_day[:-5]))
        self.assertEqual(sorted(q.evidence), sorted(mail.msg_id("booking", r) for r in newest))

        reminded = next(b for b in G.bookings if b.reminders)
        resent = next(b for b in G.bookings if b.resent_with)
        # Both traps are live: a later message about an old booking is newer than a wanted one.
        self.assertGreater(min(reminded.reminders), by_day[-1].booked_on)
        self.assertGreater(by_number(G, resent.resent_with).issued, by_day[-5].booked_on)
        for ref in (reminded.ref, resent.ref):
            self.assertIn(Value("id", ref), q.key.decoys)

    def test_currently_due_decoys_are_the_three_wrong_sums_and_all_differ(self):
        q = QS["mail.currently_due"]
        unpaid = [i for i in received(G) if i.paid_on is None]
        owed = sum(i.total_cents for i in unpaid)
        reminded = next(i for i in received(G) if i.reminder_on and i.paid_on)
        forwarded = next(i for i in G.invoices if i.forwarded_by)
        sent = sum(i.total_cents for i in G.invoices if i.direction == "sent")
        self.assertIn(forwarded, unpaid)
        self.assertEqual(q.text, asked("What is the total of the invoices (not utility bills) I have received "
                                       "and not paid yet?"))
        self.assertEqual(q.key.required, (Value("amount", owed),))
        wrong = [owed + reminded.total_cents, owed + sent, owed + 2 * forwarded.total_cents]
        self.assertEqual(len(set(wrong)), 3)
        self.assertEqual(values(q.key.decoys), sorted(wrong))
        self.assertEqual(sorted(q.evidence), sorted(mail.msg_id("invoice", i.number) for i in unpaid))

    def test_final_destination_is_the_last_leg_of_a_multi_leg_booking(self):
        q = QS["mail.final_destination"]
        booking = next(b for b in G.bookings if b.ref == ref_in(q.text))
        self.assertEqual(q.text, asked("Where does the trip booked under {} end?".format(booking.ref)))
        self.assertGreater(len(booking.legs), 1)
        self.assertEqual(q.key.required, (Value("name", booking.legs[-1].dest),))
        on_trip = {p for leg in booking.legs for p in (leg.origin, leg.dest)}
        others = {b.legs[-1].dest for b in G.bookings if b != booking} - on_trip
        # No stop of the trip itself is wrong: not where it began, and not where its first leg ends,
        # though the subject says that and the question is there to provoke it.
        self.assertFalse({Value("name", p) for p in on_trip} & set(q.key.decoys))
        self.assertEqual(q.key.decoys, tuple(Value("name", p) for p in sorted(others)))
        self.assertEqual(q.evidence, (mail.msg_id("booking", booking.ref),))

    def test_final_destination_takes_an_answer_that_names_the_last_leg_or_every_leg(self):
        # A real run answered "... ends at Amberly Downs (Leg 2: Pennyquay to Amberly Downs, departing
        # 7 January 2026 at 17:55)" (seed 11, 2026-12-24) and was `wrong` for the stop before the end.
        asked_of = 0
        for seed in range(1, 26):
            graph = facts.build_graph(seed, ANCHOR)
            try:
                q = families.final_destination(graph)
            except Unsatisfiable:
                continue
            asked_of += 1
            booking = next(b for b in graph.bookings if b.ref == ref_in(q.text))
            last, end = booking.legs[-1], booking.legs[-1].dest

            def judged(answer):
                return score.judge({"answer": answer, "state": "completed", "tool_calls": {}}, q.key, "mail")

            self.assertEqual(judged("The trip booked under {} ends at {} (Leg {}: {} to {}, departing {}).".format(
                booking.ref, end, len(booking.legs), last.origin, last.dest, mail.fmt_date(last.depart.date()))),
                "right", seed)
            every = ", then ".join("{} to {}".format(leg.origin, leg.dest) for leg in booking.legs)
            self.assertEqual(judged("{}: it ends at {}.".format(every, end)), "right", seed)
            # Where the first leg ends is no answer, and where another trip ends is a wrong one.
            self.assertEqual(judged(booking.legs[0].dest + "."), "incomplete", seed)
            self.assertEqual(judged(q.key.decoys[0].value + "."), "wrong", seed)
        self.assertGreater(asked_of, 20)

    def test_final_destination_is_not_in_the_booking_subject(self):
        q = QS["mail.final_destination"]
        subject = next(m.subject for m in MS if m.message_id == q.evidence[0])
        self.assertNotIn(q.key.required[0].value, subject)

    def test_no_answer_has_no_required_and_every_identifier_as_decoy(self):
        q = QS["mail.no_answer"]
        self.assertEqual(q.text, asked("What is the booking reference for my trip to {}?".format(G.never_visited)))
        self.assertNotIn(G.never_visited, {p for b in G.bookings for x in b.legs for p in (x.origin, x.dest)})
        self.assertEqual((q.key.required, q.key.items, q.evidence), ((), (), ()))
        self.assertEqual(values(q.key.decoys), sorted([b.ref for b in G.bookings] + [i.number for i in G.invoices]))

    def test_the_keys_made_of_identifiers_name_their_shapes(self):
        shapes = {"mail.list_since": (facts.INVOICE_SHAPE,), "mail.newest_bookings": (facts.BOOKING_SHAPE,),
                  "mail.no_answer": (facts.BOOKING_SHAPE, facts.INVOICE_SHAPE, ANY_REFERENCE),
                  "mail.paid": (facts.INVOICE_SHAPE,)}
        for q in QS.values():
            self.assertEqual(q.key.shapes, shapes.get(q.id, ()), q.id)
            if any(v.kind == "id" for v in q.key.required + q.key.items):
                self.assertTrue(q.key.shapes, q.id)


class UnsatisfiableTest(unittest.TestCase):
    def refused(self, graph, reason, messages=None):
        if messages is None:
            messages = mail.render_world(graph, 600)
        with self.assertRaisesRegex(Unsatisfiable, reason) as raised:
            families.instantiate(graph, messages)
        self.assertTrue(raised.exception.reason)

    def test_a_graph_that_breaks_a_rule_raises_unsatisfiable(self):
        # The first utility's three newest bills, so both differences are equal.
        newest = utility_bills(G)[-3:]
        made = dict(zip(newest, (10001, 20002, 30003)))
        graph = replace(G, bills=tuple(
            replace(b, amount_cents=made[b]) if b in made else b for b in G.bills))
        self.refused(graph, "newest_of_kind: a value is both wanted and a decoy")

    def test_a_whole_unit_amount_is_refused(self):
        newest = utility_bills(G)[-3:]
        made = dict(zip(newest, (10001, 10501, 10601)))  # differences 100 and 500
        graph = replace(G, bills=tuple(
            replace(b, amount_cents=made[b]) if b in made else b for b in G.bills))
        self.refused(graph, "newest_of_kind.*whole")

    def test_a_decoy_a_careful_answer_would_state_is_refused(self):
        # The difference before equals the newest bill's own amount.
        newest = utility_bills(G)[-3:]
        made = dict(zip(newest, (15002, 25003, 10001)))
        graph = replace(G, bills=tuple(
            replace(b, amount_cents=made[b]) if b in made else b for b in G.bills))
        self.refused(graph, "newest_of_kind: the earlier difference")

    def test_two_wrong_sums_that_agree_are_refused(self):
        forwarded = next(i for i in G.invoices if i.forwarded_by)

        def change(inv):
            if inv.reminder_on:
                return replace(inv, total_cents=2 * forwarded.total_cents)
            return inv

        self.refused(with_invoices(G, change), "currently_due")

    def test_too_few_invoices_to_list(self):
        keep = received(G)[:3]
        graph = replace(G, invoices=tuple(i for i in G.invoices if i.direction == "sent" or i in keep))
        with self.assertRaisesRegex(Unsatisfiable, "list_since"):
            families.list_since(graph)

    def test_no_multi_leg_booking(self):
        graph = replace(G, bookings=tuple(replace(b, legs=b.legs[:1]) for b in G.bookings))
        self.refused(graph, "final_destination")

    def test_an_invoice_whose_own_dates_would_be_decoys_is_not_asked_about(self):
        # One unpaid invoice and one other from the same organisation; all else is paid.
        target, other = next((a, b) for a in received(G) for b in received(G) if a.org == b.org and a != b)

        def graph(other_due):
            def change(inv):
                if inv.number == target.number:
                    return replace(inv, paid_on=None)
                if inv.number == other.number:
                    return replace(inv, paid_on=ANCHOR, due=other_due)
                return replace(inv, paid_on=ANCHOR)

            return with_invoices(G, change)

        apart = target.due + timedelta(days=1)
        self.assertEqual(number_in(families.one_fact(graph(apart)).text), target.number)
        for collides in (target.due, target.issued):
            with self.assertRaisesRegex(Unsatisfiable, "one_fact: no unpaid invoice"):
                families.one_fact(graph(collides))

    def test_one_fact_asks_about_another_invoice_when_a_booking_starts_on_a_day_of_its_key(self):
        # `plans.web_then_mail` wants the day a booking starts and lists other such days as wrong.
        # This question is fixed before that one is chosen, and with one operator to ask about no
        # other choice there would mend a shared day: the world of that seed would not exist.
        q = QS["mail.one_fact"]
        for value in q.key.required + q.key.decoys:
            graph = starting_on(G, date.fromisoformat(value.value))
            again = families.one_fact(graph)
            self.assertNotEqual(number_in(again.text), number_in(q.text), value)
            starts = {b.starts.isoformat() for b in graph.bookings}
            self.assertFalse(starts & set(values(again.key.required + again.key.decoys)), value)

    def test_one_fact_stays_what_it_was_when_no_booking_starts_on_a_day_of_its_key(self):
        # It is drawn as it was before it kept off these days, and drawn again only if need be: a
        # booking that starts on another invoice's due day changes nothing.
        q = QS["mail.one_fact"]
        mine = set(values(q.key.required + q.key.decoys))
        self.assertFalse({b.starts.isoformat() for b in G.bookings} & mine)
        elsewhere = next(i.due for i in received(G) if i.due.isoformat() not in mine)
        self.assertEqual(families.one_fact(starting_on(G, elsewhere)), q)

    def test_one_fact_is_refused_when_a_booking_starts_on_a_day_of_every_key(self):
        # One unpaid invoice and one other from its organisation; all else is paid.
        target, other = next((a, b) for a in received(G) for b in received(G) if a.org == b.org and a != b)
        graph = with_invoices(G, lambda inv: replace(inv, paid_on=None if inv.number == target.number else ANCHOR))
        self.assertEqual(number_in(families.one_fact(graph).text), target.number)
        for day in (target.due, other.due):
            with self.assertRaisesRegex(Unsatisfiable, "one_fact: a booking starts on a day of every"):
                families.one_fact(starting_on(graph, day))

    def test_a_tie_between_the_fifth_and_sixth_newest_booking(self):
        by_day = sorted(G.bookings, key=lambda b: b.booked_on)
        tied = replace(by_day[-6], booked_on=by_day[-5].booked_on)
        graph = replace(G, bookings=tuple(tied if b == by_day[-6] else b for b in G.bookings))
        with self.assertRaisesRegex(Unsatisfiable, "newest_bookings: the fifth and sixth"):
            families.newest_bookings(graph)

    def test_no_other_booking_ends_off_the_trip(self):
        trip = next(b for b in G.bookings if len(b.legs) > 1)
        # Every other booking is the trip's first leg alone, so each ends on the trip.
        graph = replace(G, bookings=tuple(
            b if b == trip else replace(b, legs=trip.legs[:1]) for b in G.bookings))
        with self.assertRaisesRegex(Unsatisfiable, "final_destination: no other booking ends off"):
            families.final_destination(graph)

    def test_evidence_missing_from_the_mail_is_refused(self):
        gone = QS["mail.one_fact"].evidence[0]
        self.refused(G, "one_fact", [m for m in MS if m.message_id != gone])


class CheckKeyTest(unittest.TestCase):
    """`families.check_key`: the rules every key keeps, whatever its skill."""

    def question(self, required=(), decoys=(), items=(), evidence=("m1",)):
        return Question("q", "mail", "q", "dev", False, "?", Key(tuple(required), tuple(decoys), tuple(items)),
                        tuple(evidence))

    def refused(self, question, known=frozenset({"m1", "m2"})):
        with self.assertRaises(Unsatisfiable) as raised:
            check_key(question, set(known))
        return raised.exception.reason

    def test_a_key_that_keeps_every_rule_passes(self):
        check_key(self.question([Value("amount", 12345)], [Value("amount", 54321)], [Value("id", "AB-12345")],
                                ("m1", "m2")), {"m1", "m2", "m3"})
        check_key(self.question(evidence=()), set())

    def test_a_whole_amount_is_refused_wherever_it_stands(self):
        for where in ("required", "decoys", "items"):
            self.assertEqual(self.refused(self.question(**{where: [Value("amount", 12300)]})),
                             "q: a whole amount in the key", where)

    def test_a_value_both_wanted_and_a_decoy_is_refused(self):
        date_ = Value("date", "2026-12-14")
        for where in ("required", "items"):
            self.assertEqual(self.refused(self.question(decoys=[date_], **{where: [date_]})),
                             "q: a value is both wanted and a decoy", where)

    def test_the_same_decoy_twice_is_refused(self):
        self.assertEqual(self.refused(self.question(decoys=[Value("id", "X"), Value("id", "X")])),
                         "q: two decoys are the same")

    def test_a_value_that_is_wrong_alone_keeps_the_rules_of_a_decoy(self):
        def with_(value, **more):
            question = self.question(**more)
            return replace(question, key=replace(question.key, wrong_alone=(value,)))

        x = Value("id", "X")
        check_key(with_(x, required=[Value("id", "Y")], decoys=[Value("id", "Z")]), {"m1", "m2"})
        self.assertEqual(self.refused(with_(Value("amount", 12300))), "q: a whole amount in the key")
        self.assertEqual(self.refused(with_(x, required=[x])), "q: a value is both wanted and a decoy")
        self.assertEqual(self.refused(with_(x, decoys=[x])), "q: two decoys are the same")

    def test_evidence_that_is_not_known_is_refused(self):
        self.assertEqual(self.refused(self.question(evidence=("m1", "m9"))),
                         "q: the world lacks something the answer rests on: m9")


if __name__ == "__main__":
    unittest.main()
