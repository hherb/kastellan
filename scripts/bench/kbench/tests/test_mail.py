"""The fact graph rendered as mail: the signal messages, their traps, and the noise."""
from __future__ import annotations

import re
import unittest
from collections import Counter
from datetime import date, timedelta

from kbench import facts, mail, mbox, pdf, shadow

ANCHOR = date(2026, 12, 22)
G = facts.build_graph(11, ANCHOR)
MS = mail.render_world(G, 600)

INVOICE_NUMBER = re.compile(r"[A-Z]{2}-[0-9]{5}")
BOOKING_REF = re.compile(r"[A-Z]{2}[0-9]-[A-Z]{3}")
BIG = mail.render_world(G, 5000)
FILLER = [m for m in BIG if m.role in ("noise", "personal")]

# Words of the signal mail that filler must use too, so no one of them singles the signal out.
DISTRACTORS = ("invoice", "bill", "booking", "ticket", "receipt", "payment", "order", "statement", "due", "total")

SIGNAL_ROLES = ("invoice", "invoice_fwd", "invoice_reminder", "invoice_receipt", "invoice_sent", "bill",
                "booking", "booking_copy", "booking_reminder")


def address(party):
    return "{} <{}>".format(party.name, party.email)


def every_text(m):
    """The subject, sender, recipient, body, attachment names and PDF lines of a message."""
    parts = [m.subject, m.sender, m.to, m.body]
    for name, data in m.attachments:
        parts.append(name)
        parts.extend(pdf.text_lines(data))
    return "\n".join(parts)


def invoices(direction):
    return [i for i in G.invoices if i.direction == direction]


class MailTest(unittest.TestCase):
    def one(self, messages, role, ref=None, number=None, key=None):
        """The only message of that role (and about that fact); it is a failure if there is not exactly one."""
        fact = ref or number or key
        found = [m for m in messages if m.role == role
                 and (fact is None or m.message_id in [mail.msg_id(role, fact, n) for n in range(5)])]
        self.assertEqual(len(found), 1, (role, fact))
        return found[0]

    def by_id(self, role, key, n=0):
        found = [m for m in MS if m.message_id == mail.msg_id(role, key, n)]
        self.assertEqual(len(found), 1, (role, key, n))
        self.assertEqual(found[0].role, role)
        return found[0]

    def test_size_and_order(self):
        self.assertEqual(len(MS), 600)
        self.assertEqual(MS, sorted(MS, key=lambda m: (m.when, m.message_id)))

    def test_deterministic(self):
        self.assertEqual(mail.render_world(G, 600), MS)

    def test_another_attempt_gives_other_mail(self):
        other = mail.render_world(facts.build_graph(11, ANCHOR, attempt=1), 600)
        self.assertNotEqual([m.body for m in other], [m.body for m in MS])
        self.assertFalse({m.message_id for m in other if m.role in ("noise", "personal")}
                         & {m.message_id for m in MS})

    def test_message_ids_are_unique(self):
        ids = [m.message_id for m in mail.render_world(G, 5000)]
        self.assertEqual(len(set(ids)), len(ids))
        for message_id in ids:
            self.assertRegex(message_id, r"^<[0-9a-f]{24}@mail\.example\.com>$")

    def test_message_id_is_stable_and_names_no_identifier(self):
        self.assertEqual(mail.msg_id("invoice", "AB-12345"), mail.msg_id("invoice", "AB-12345", 0))
        self.assertNotEqual(mail.msg_id("invoice", "AB-12345"), mail.msg_id("invoice", "AB-12345", 1))
        self.assertNotEqual(mail.msg_id("invoice", "AB-12345"), mail.msg_id("invoice_fwd", "AB-12345"))
        self.assertNotIn("AB-12345", mail.msg_id("invoice", "AB-12345"))

    def test_every_signal_message_has_the_id_of_its_fact(self):
        expected = []
        for inv in G.invoices:
            role = "invoice" if inv.direction == "received" else "invoice_sent"
            expected.append((role, inv.number, 0))
            expected += [("invoice_fwd", inv.number, n) for n in range(len(inv.forwarded_by))]
            if inv.reminder_on:
                expected.append(("invoice_reminder", inv.number, 0))
            if inv.paid_on:
                expected.append(("invoice_receipt", inv.number, 0))
        expected += [("bill", "{}/{:%Y-%m}".format(b.org.key, b.issued), 0) for b in G.bills]
        for b in G.bookings:
            expected.append(("booking", b.ref, 0))
            expected += [("booking_copy", b.ref, n) for n in range(b.copies - 1)]
            expected += [("booking_reminder", b.ref, n) for n in range(len(b.reminders))]
        self.assertEqual(sorted(mail.msg_id(*e) for e in expected),
                         sorted(m.message_id for m in MS if m.role in SIGNAL_ROLES))
        for role, key, n in expected:
            self.by_id(role, key, n)

    def test_too_small_a_size_is_refused_with_the_size_that_fits(self):
        """A world without room for a shadow of every message with a fact would not be levelled."""
        signal = sum(m.role in SIGNAL_ROLES for m in MS)
        smallest = next(n for n in range(signal, 600) if self.renders(n))
        self.assertGreater(smallest, 2 * signal)
        for size in (signal - 1, signal, signal + 40, smallest - 1):
            with self.assertRaisesRegex(facts.CannotBuild, r"shadows need {}\b".format(smallest)):
                mail.render_world(G, size)
        found = mail.render_world(G, smallest)
        self.assertEqual(len(found), smallest)
        self.assertEqual(sum("\n> " in m.body for m in found if m.role == "noise"), signal)
        self.assertEqual(len(mail.render_world(G, smallest + 3)), smallest + 3)

    @staticmethod
    def renders(size):
        try:
            mail.render_world(G, size)
        except facts.CannotBuild:
            return False
        return True

    def test_every_message_is_between_0900_and_1500_utc(self):
        minutes = set()
        for m in BIG:
            self.assertEqual(m.when.utcoffset(), timedelta(0))
            self.assertEqual((m.when.second, m.when.microsecond), (0, 0))
            minute = m.when.hour * 60 + m.when.minute
            self.assertTrue(9 * 60 <= minute <= 15 * 60, m.when)
            minutes.add(minute)
        self.assertGreater(len(minutes), 300)

    def test_no_message_is_dated_too_near_the_anchor_or_before_18_months(self):
        for m in MS:
            age = (ANCHOR - m.when.date()).days
            if "\n> " in m.body:
                continue  # a shadow, sent on the day of its message
            if m.role in ("noise", "personal"):
                self.assertTrue(4 <= age <= 548, (m.role, m.when))
            else:
                self.assertGreaterEqual(age, 3, (m.role, m.when))

    def test_moving_the_anchor_moves_every_message_and_keeps_its_time(self):
        later = mail.render_world(facts.build_graph(11, ANCHOR + timedelta(days=30)), 600)
        self.assertEqual(sorted(m.when + timedelta(days=30) for m in MS), [m.when for m in later])

    def test_noise_share_is_about_85_percent_at_5000(self):
        big = mail.render_world(G, 5000)
        n = sum(m.role == "noise" for m in big)
        self.assertTrue(0.80 <= n / 5000 <= 0.90)
        self.assertEqual(sum(m.role == "personal" for m in big), 500)
        noise = Counter(m.sender for m in big if m.role == "noise" and m.box == "inbox")
        self.assertEqual(set(noise), {address(o) for o in G.orgs})
        from_fact_organisations = sum(noise[address(o)] for o in G.orgs if o.kind != "noise")
        self.assertTrue(0.15 <= from_fact_organisations / n <= 0.30, from_fact_organisations)
        months = {(m.when.year, m.when.month) for m in big if m.role == "noise"}
        self.assertGreaterEqual(len(months), 18)

    def test_personal_threads_are_with_contacts_and_some_are_sent(self):
        personal = [m for m in MS if m.role == "personal"]
        self.assertEqual(len(personal), 60)
        contacts = {address(c) for c in G.contacts}
        me = address(G.me)
        for m in personal:
            if m.box == "sent":
                self.assertEqual(m.sender, me)
                self.assertIn(m.to, contacts)
            else:
                self.assertEqual((m.box, m.to), ("inbox", me))
                self.assertIn(m.sender, contacts)
        self.assertEqual({m.box for m in personal}, {"inbox", "sent"})
        self.assertTrue(any(m.subject.startswith("Re: ") for m in personal))

    def test_noise_and_personal_carry_no_identifier_and_no_amount(self):
        identifiers = [i.number for i in G.invoices] + [b.ref for b in G.bookings]
        organisations = {address(o): o.name for o in G.orgs if o.kind != "noise"}
        senders = {address(o) for o in G.orgs}
        self.assertGreater(len(FILLER), 4000)
        for m in FILLER:
            text = every_text(m)
            for identifier in identifiers:
                self.assertNotIn(identifier, text)
            self.assertIsNone(INVOICE_NUMBER.search(text), text)
            self.assertIsNone(BOOKING_REF.search(text), text)
            self.assertNotRegex(text, "AUD ?[0-9]")  # the word alone states no amount
            for sender, name in organisations.items():
                if sender not in (m.sender, m.to):
                    self.assertNotIn(name, text)
            if m.role == "noise":
                self.assertIn(m.sender if m.box == "inbox" else m.to, senders)

    def test_filler_names_no_place(self):
        place = re.compile(r"\b(?:{})\b".format("|".join(map(re.escape, facts.PLACES))), re.IGNORECASE)
        for m in FILLER:
            self.assertIsNone(place.search(every_text(m)), every_text(m))

    def test_filler_states_no_booking_by_the_mailbox_owner(self):
        # A question counts the owner's bookings; no filler may add to them.
        owner = address(G.me)
        sent = [m for m in FILLER if m.sender == owner]
        self.assertGreater(len(sent), 100)
        for m in sent:
            text = every_text(m).replace(m.to, "")
            self.assertNotIn("book", text.lower(), text)
        claim = re.compile(r"\b(?:i am booking|i booked|i have booked|we booked|we have booked)\b", re.IGNORECASE)
        for m in FILLER:
            if m.role == "personal":
                self.assertIsNone(claim.search(m.subject + "\n" + m.body), m.subject + "\n" + m.body)

    def test_noise_subjects_are_varied(self):
        subjects = Counter(m.subject for m in BIG if m.role == "noise")
        self.assertGreaterEqual(len(subjects), 1500)
        self.assertLessEqual(max(subjects.values()), 25, subjects.most_common(3))

    def test_personal_subjects_are_varied(self):
        # A reply does not count as a subject of its own.
        subjects = {re.sub(r"^Re: ", "", m.subject) for m in BIG if m.role == "personal"}
        self.assertGreaterEqual(len(subjects), 150)

    def test_filler_uses_the_words_of_the_signal_mail(self):
        for word in DISTRACTORS:
            whole = re.compile(r"\b{}\b".format(word), re.IGNORECASE)
            found = sum(bool(whole.search(m.subject + "\n" + m.body)) for m in FILLER)
            self.assertGreaterEqual(found, 40, word)

    def test_amounts_and_dates_have_one_form(self):
        self.assertEqual(mail.fmt_amount(128437), "AUD 1,284.37")
        self.assertEqual(mail.fmt_amount(507), "AUD 5.07")
        self.assertEqual(mail.fmt_amount(123456789), "AUD 1,234,567.89")
        self.assertEqual(mail.fmt_date(date(2026, 12, 14)), "14 December 2026")
        self.assertEqual(mail.fmt_date(date(2027, 1, 3)), "3 January 2027")

    def test_invoice_body_names_number_and_due_date_but_no_amount(self):
        for inv in G.invoices:
            role = "invoice" if inv.direction == "received" else "invoice_sent"
            m = self.one(MS, role, number=inv.number)
            self.assertIn(inv.number, m.subject)
            self.assertIn(inv.number, m.body)
            self.assertIn(mail.fmt_date(inv.due), m.body)
            self.assertNotIn("AUD", m.subject + m.body)
            self.assertEqual(m.attachments[0][0], "invoice-{}.pdf".format(inv.number))
            self.assertEqual(m.when.date(), inv.issued)

    def test_invoice_pdf_holds_every_line_the_total_and_the_customer_number(self):
        for inv in G.invoices:
            role = "invoice" if inv.direction == "received" else "invoice_sent"
            lines = pdf.text_lines(self.one(MS, role, number=inv.number).attachments[0][1])
            text = "\n".join(lines)
            for part in (inv.number, inv.org.name, "Customer number {}".format(inv.customer_no),
                         mail.fmt_date(inv.due)):
                self.assertIn(part, text)
            for item in inv.lines:
                self.assertIn("{}: {}".format(item.desc, mail.fmt_amount(item.cents)), lines)
            self.assertIn("Total: " + mail.fmt_amount(inv.total_cents), lines)

    def test_forwards_carry_the_same_pdf_bytes(self):
        inv = next(i for i in G.invoices if i.forwarded_by)
        original = self.one(MS, "invoice", number=inv.number)
        for n, person in enumerate(inv.forwarded_by):
            forward = self.by_id("invoice_fwd", inv.number, n)
            self.assertEqual(forward.sender, address(person))
            self.assertEqual(forward.attachments, original.attachments)
            self.assertEqual(forward.when.date(), inv.issued + timedelta(days=n + 1))
            self.assertNotIn("AUD", forward.body)

    def test_reminder_and_receipt(self):
        inv = next(i for i in G.invoices if i.reminder_on)
        reminder = self.one(MS, "invoice_reminder", number=inv.number)
        self.assertEqual((reminder.when.date(), reminder.attachments), (inv.reminder_on, ()))
        self.assertIn(inv.number, reminder.body)
        for paid in (i for i in G.invoices if i.paid_on):
            receipt = self.one(MS, "invoice_receipt", number=paid.number)
            self.assertEqual(receipt.when.date(), paid.paid_on)
            self.assertIn(paid.number, receipt.body)
            self.assertIn("paid", receipt.body)
        unpaid = [i for i in G.invoices if not i.paid_on]
        for m in MS:
            if m.role == "invoice_receipt":
                self.assertFalse([i for i in unpaid if i.number in m.body])

    def test_bills_are_findable_and_state_their_amount_in_the_pdf(self):
        for bill in G.bills:
            m = self.one(MS, "bill", key="{}/{:%Y-%m}".format(bill.org.key, bill.issued))
            self.assertIn(bill.org.name, m.sender)
            self.assertIn(bill.org.name, m.subject)
            self.assertEqual(m.when.date(), bill.issued)
            if bill.has_pdf:
                (name, data), = m.attachments
                self.assertEqual(name, "bill-{:%Y-%m}.pdf".format(bill.issued))
                self.assertIn(mail.fmt_amount(bill.amount_cents), "\n".join(pdf.text_lines(data)))
                self.assertNotIn("AUD", m.body)

    def test_the_attachmentless_bill_states_its_amount_in_the_body(self):
        bill, = [b for b in G.bills if not b.has_pdf]
        m = self.one(MS, "bill", key="{}/{:%Y-%m}".format(bill.org.key, bill.issued))
        self.assertEqual(m.attachments, ())
        self.assertIn(mail.fmt_amount(bill.amount_cents), m.body)

    def test_booking_body_and_ticket_name_the_reference_and_every_leg(self):
        for b in G.bookings:
            m = self.one(MS, "booking", ref=b.ref)
            (name, data), = m.attachments
            self.assertEqual(name, "ticket-{}.pdf".format(b.ref))
            self.assertEqual(m.when.date(), b.booked_on)
            for text in (m.body, "\n".join(pdf.text_lines(data))):
                self.assertIn(b.ref, text)
                for leg in b.legs:
                    line = "{} to {}, departing {} at {:02d}:{:02d}".format(
                        leg.origin, leg.dest, mail.fmt_date(leg.depart.date()),
                        leg.depart.hour, leg.depart.minute)
                    self.assertIn(line, text)

    def test_booking_subject_names_the_first_leg_only(self):
        multi = 0
        for b in G.bookings:
            if len(b.legs) > 1:
                multi += 1
                m = self.one(MS, "booking", ref=b.ref)
                self.assertIn(b.legs[0].dest, m.subject)
                for leg in b.legs[1:]:
                    self.assertNotIn(leg.dest, m.subject)
        self.assertEqual(multi, 3)

    def test_copies_follow_on_the_next_days_with_the_same_ticket(self):
        b = next(b for b in G.bookings if b.copies == 3)
        original = self.one(MS, "booking", ref=b.ref)
        for n in range(2):
            copy = self.by_id("booking_copy", b.ref, n)
            self.assertEqual(copy.attachments, original.attachments)
            self.assertEqual(copy.when.date(), b.booked_on + timedelta(days=n + 1))

    def test_booking_days_are_the_days_of_every_message_about_a_booking(self):
        # What a question reads to know which days a booking's own mail is dated (`plans.web_then_mail`).
        for b in G.bookings:
            about = [self.by_id("booking", b.ref)]
            about += [self.by_id("booking_copy", b.ref, n) for n in range(b.copies - 1)]
            about += [self.by_id("booking_reminder", b.ref, n) for n in range(len(b.reminders))]
            self.assertEqual(mail.booking_days(b), [m.when.date() for m in about], b.ref)
        # One booking has three copies, one has two reminders, the others one message each.
        self.assertEqual(sorted(len(mail.booking_days(b)) for b in G.bookings), [1] * 7 + [3, 3])

    def test_a_booking_starts_on_the_day_its_first_leg_departs(self):
        for b in G.bookings:
            self.assertEqual(b.starts, b.legs[0].depart.date())

    def test_booking_reminders_name_the_reference_and_promise_nothing_upcoming(self):
        b = next(b for b in G.bookings if b.reminders)
        for n, day in enumerate(b.reminders):
            m = self.by_id("booking_reminder", b.ref, n)
            self.assertEqual((m.when.date(), m.attachments), (day, ()))
            self.assertIn(b.ref, m.body)
            self.assertNotIn("upcoming", (m.subject + m.body).lower())

    def test_old_tickets_ride_on_the_newer_invoice_mail(self):
        b = next(b for b in G.bookings if b.resent_with)
        carrier = self.one(MS, "invoice", number=b.resent_with)
        self.assertEqual([name for name, _ in carrier.attachments],
                         ["invoice-{}.pdf".format(b.resent_with), "ticket-{}.pdf".format(b.ref)])
        self.assertEqual(carrier.attachments[1], self.one(MS, "booking", ref=b.ref).attachments[0])
        self.assertIn("old tickets are attached again for your records", carrier.body)
        others = [m for m in MS if m.role == "invoice" and m is not carrier]
        self.assertTrue(all(len(m.attachments) == 1 and "old tickets" not in m.body for m in others))

    def test_sent_invoices_are_in_the_sent_box(self):
        self.assertEqual(len(invoices("sent")), 4)
        for inv in invoices("sent"):
            m = self.one(MS, "invoice_sent", number=inv.number)
            self.assertEqual((m.box, m.sender, m.to), ("sent", address(G.me), address(inv.org)))
        for m in MS:
            if m.role in SIGNAL_ROLES and m.role != "invoice_sent":
                self.assertEqual((m.box, m.to), ("inbox", address(G.me)))

    def test_every_message_with_a_fact_has_a_shadow_that_quotes_it(self):
        taken = facts.fact_dates(G)
        noise = [m for m in MS if m.role == "noise"]
        signal = [m for m in MS if m.role in SIGNAL_ROLES]
        self.assertGreater(len(signal), 100)
        for m in signal:
            quote = "".join("\n> " + line if line else "\n>" for line in shadow.redact(m.body, taken).rstrip("\n").split("\n"))
            head = shadow.redact(m.subject, taken)
            found = [n for n in noise if n.body.endswith(quote + "\n") and n.subject.startswith(head)]
            self.assertTrue(found, m.subject)
            # On the same day, so that no span of dates holds the one without the other. One more may
            # quote the same words, where two messages read alike.
            self.assertIn(m.when.date(), [n.when.date() for n in found])
            for n in found:
                self.assertTrue(n.attachments)
                # From the organisation the fact is about, or to it where the reader wrote the message.
                if m.role == "invoice_sent":
                    self.assertEqual((n.box, n.sender, n.to), ("sent", m.sender, m.to))
                else:
                    self.assertEqual((n.box, n.to), ("inbox", address(G.me)))
                    self.assertTrue([o for o in G.orgs if o.kind != "noise" and n.sender == address(o)
                                     and o.name in m.sender + m.subject])

    def test_a_shadow_is_sent_on_the_day_of_its_message_in_every_world(self):
        """Also at the two ends of the mailbox, where the oldest bills and the newest reminders are."""
        for seed in range(1, 21):
            graph = facts.build_graph(seed, ANCHOR)
            messages = mail.render_world(graph, 600)
            taken = facts.fact_dates(graph)
            noise = [m for m in messages if m.role == "noise"]
            for m in (m for m in messages if m.role in SIGNAL_ROLES):
                head, tail = shadow.redact(m.subject, taken), shadow.redact(m.body, taken).rstrip("\n").split("\n")[-1]
                near = [n for n in noise if n.subject.startswith(head) and n.body.endswith("> " + tail + "\n")
                        and n.when.date() == m.when.date()]
                self.assertTrue(near, (seed, m.subject, m.when))

    def test_noise_without_a_message_to_shadow_quotes_nothing(self):
        quoting = sum("\n> " in m.body for m in BIG if m.role == "noise")
        self.assertEqual(quoting, sum(m.role in SIGNAL_ROLES for m in BIG))
        self.assertFalse([m for m in BIG if m.role == "personal" and "\n>" in m.body])

    def test_no_body_line_starts_with_From(self):
        for seed in (11, 3, 27):
            for m in mail.render_world(facts.build_graph(seed, ANCHOR), 600):
                self.assertIsNone(re.search(r"^From ", m.body, re.MULTILINE))
                mbox.render(m)


if __name__ == "__main__":
    unittest.main()
