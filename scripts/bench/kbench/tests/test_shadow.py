"""A shadow says what its message says, with every value a key could hold left out."""
from __future__ import annotations

import re
import unittest
from datetime import date, timedelta

from kbench import facts, forms, pdf, shadow
from kbench.rng import Stream

ORG = facts.Org("brightwell", "Brightwell Power", "billing@brightwell.example.com", "utility")


def blank(value):
    """How a value reads once it is left out: "_" for each of its letters and digits."""
    return re.sub("[A-Za-z0-9]", "_", value)


def first(templates):
    return templates[0]


class FormsTest(unittest.TestCase):
    def test_a_date_is_read_back_from_its_one_form(self):
        for day in (date(2026, 12, 14), date(2027, 1, 3), date(2026, 5, 31)):
            found = forms.DATE.fullmatch(forms.fmt_date(day))
            self.assertEqual(forms.read_date(found), day)

    def test_what_is_not_a_full_date_is_not_read(self):
        for text in ("November 2026", "14 Brumaire 2026", "114 December 2026", "14 December 20261", "14 december 2026"):
            self.assertIsNone(forms.DATE.search(text), text)

    def test_an_amount_is_found_in_its_one_form(self):
        for cents in (507, 128437, 123456789):
            self.assertIsNotNone(forms.AMOUNT.fullmatch(forms.fmt_amount(cents)))


class OtherDayTest(unittest.TestCase):
    def test_it_is_the_next_day_of_the_month_that_is_free(self):
        day = date(2026, 10, 14)
        self.assertEqual(shadow.other_day(day, set()), date(2026, 10, 15))
        self.assertEqual(shadow.other_day(day, {date(2026, 10, 15), date(2026, 10, 16)}), date(2026, 10, 17))

    def test_it_goes_round_at_the_end_of_the_month(self):
        self.assertEqual(shadow.other_day(date(2026, 10, 31), set()), date(2026, 10, 1))
        self.assertEqual(shadow.other_day(date(2027, 2, 28), {date(2027, 2, 1)}), date(2027, 2, 2))
        self.assertEqual(shadow.other_day(date(2028, 2, 28), set()), date(2028, 2, 29))

    def test_it_is_in_the_same_month_never_the_day_itself_and_never_taken(self):
        stream = Stream(1, "other_day")
        for offset in range(0, 800, 7):
            day = date(2026, 1, 1) + timedelta(days=offset)
            taken = {day + timedelta(days=stream.below(41) - 20) for _ in range(stream.below(12))}
            found = shadow.other_day(day, taken)
            self.assertEqual((found.year, found.month), (day.year, day.month))
            self.assertNotEqual(found, day)
            self.assertNotIn(found, taken)

    def test_a_month_without_a_free_day_is_refused(self):
        february = {date(2027, 2, n) for n in range(1, 29)}
        with self.assertRaises(facts.CannotBuild):
            shadow.other_day(date(2027, 2, 10), february)


class RedactTest(unittest.TestCase):
    def test_identifiers_amounts_and_places_are_left_out_and_a_date_is_moved(self):
        text = ("Invoice HB-22914 from Brightwell Power. Payment is due by 14 October 2026.\n"
                "Booking reference QX7-KLM. Leg 1: Port Ellery to Marrowgate, departing 3 January 2027 at 07:40\n"
                "Amount due: AUD 1,284.37")
        self.assertEqual(shadow.redact(text, {date(2026, 10, 15)}), (
            "Invoice __-_____ from Brightwell Power. Payment is due by 16 October 2026.\n"
            "Booking reference ___-___. Leg 1: ____ ______ to __________, departing 4 January 2027 at 07:40\n"
            "Amount due: AUD _,___.__"))

    def test_a_value_keeps_its_length_and_its_marks_and_an_amount_its_currency(self):
        """A filter with wildcards for the letters and digits of a value then finds the shadow as well,
        and so does the word "AUD"."""
        for value, left in (("HB-22914", "__-_____"), ("QX7-KLM", "___-___"), ("AUD 5.07", "AUD _.__"),
                            ("AUD 12,345,678.90", "AUD __,___,___.__")):
            self.assertEqual(shadow.redact("a {} b".format(value), set()), "a {} b".format(left))

    def test_a_month_without_a_day_a_time_and_plain_words_stay(self):
        for text in ("Your bill for November 2026 is attached.", "The desk opens at 07:40.", "Leg 2 of 3",
                     "Kind regards,\nBrightwell Power\n", "Customer number 48213"):
            self.assertEqual(shadow.redact(text, set()), text)

    def test_every_place_is_left_out_whole(self):
        for place in facts.PLACES:
            self.assertEqual(shadow.redact("Your booking to {} is confirmed".format(place), set()),
                             "Your booking to {} is confirmed".format(blank(place)), place)
            self.assertNotRegex(blank(place), "[A-Za-z0-9]")

    def test_one_date_is_moved_to_one_day_wherever_it_stands(self):
        found = shadow.redact("due on 31 May 2026, I repeat: 31 May 2026", set())
        self.assertEqual(found, "due on 1 May 2026, I repeat: 1 May 2026")

    def test_nothing_of_the_generators_identifier_forms_is_left(self):
        stream = Stream(2, "redact")
        for shape in (facts.INVOICE_SHAPE, facts.BOOKING_SHAPE):
            for _ in range(50):
                code = facts._code(stream, shape)
                self.assertEqual(shadow.redact("invoice-{}.pdf, {}.".format(code, code), set()),
                                 "invoice-{0}.pdf, {0}.".format(blank(code)))

    def test_a_web_shadow_keeps_places_and_leaves_out_permits(self):
        text = ("The ferry terminal at Port Ellery opened on 14 October 2019. Permit HB-2291-K, "
                "invoice HB-22914, AUD 1,284.37.")
        self.assertEqual(shadow.redact(text, set(), places=False, shapes=("AA-9999-A",)), (
            "The ferry terminal at Port Ellery opened on 15 October 2019. Permit __-____-_, "
            "invoice __-_____, AUD _,___.__."))

    def test_the_mails_redaction_does_not_know_a_permit(self):
        """A form the mail never writes is left alone there, so the mail's bytes do not move."""
        self.assertEqual(shadow.redact("Permit HB-2291-K at Port Ellery", set()),
                         "Permit HB-2291-K at ____ ______")


class WriteTest(unittest.TestCase):
    LIKE = ("Brightwell Power: your bill for November 2026",
            "Hello,\n\nYour bill for November 2026 is attached.\n\nKind regards,\nBrightwell Power\n")

    def write(self, role, **more):
        return shadow.write(role, ORG, "November 2026", "2026-11", "tide pools", first, **more)

    def test_a_shadow_of_a_message_begins_its_subject_like_it_and_quotes_its_body(self):
        subject, body, attachments = self.write("bill", like=self.LIKE)
        self.assertTrue(subject.startswith(self.LIKE[0]))
        self.assertGreater(len(subject), len(self.LIKE[0]) + 5)
        self.assertTrue(body.endswith(
            "\n> Hello,\n>\n> Your bill for November 2026 is attached.\n>\n> Kind regards,\n> Brightwell Power\n"))
        # What the organisation says for itself comes first, and says that the rest is no bill.
        own = body[:body.index("\n> Hello,")]
        self.assertIn("left out", own)
        self.assertIn("Brightwell Power", own)
        self.assertEqual(len(attachments), 1)

    def test_without_a_message_it_is_written_from_its_template_alone(self):
        subject, body, _ = self.write("bill")
        self.assertIn("Brightwell Power", subject)
        self.assertIn("November 2026", subject)
        self.assertNotIn(">", body)

    def test_no_line_of_a_quote_can_start_a_message_in_an_mbox(self):
        _, body, _ = self.write("invoice", like=("Invoice ______ from X", "From the desk\n\nFrom now on\n"))
        self.assertIn("\n> From the desk\n>\n> From now on\n", body)
        self.assertFalse([line for line in body.split("\n") if line.startswith("From ")])

    def test_a_bills_file_name_is_a_word_of_its_shadows(self):
        """The mail server reads "bill-2026-11.pdf" as one word, and "a-bill-2026-11.pdf" as another."""
        for template in shadow._TEMPLATES["bill"]:
            (name, data), = shadow.write("bill", ORG, "November 2026", "2026-11", "tide pools", lambda _: template)[2]
            self.assertEqual(name.split(" ")[1:], ["bill-2026-11.pdf"], name)
            self.assertRegex(name, "^[a-z]+(-[a-z]+)* bill")
            self.assertGreaterEqual(len(pdf.text_lines(data)), 4)

    def test_the_other_file_names_begin_like_those_of_the_facts(self):
        for role, start in (("invoice", "invoice-"), ("invoice_fwd", "invoice-"), ("invoice_sent", "invoice-"),
                            ("invoice_reminder", "invoice-"), ("invoice_receipt", "invoice-"),
                            ("booking", "ticket-"), ("booking_copy", "ticket-"), ("booking_reminder", "ticket-")):
            for template in shadow._TEMPLATES[role]:
                (name, _), = shadow.write(role, ORG, "May 2026", "2026-05", "bees", lambda _: template, me="Ada")[2]
                self.assertTrue(name.startswith(start) and name.endswith("-2026-05.pdf"), name)
                self.assertEqual(name.count(" "), 1, name)

    def test_the_shadow_of_sent_mail_is_written_by_the_reader(self):
        self.assertEqual(shadow.SENT_ROLES, ("invoice_sent",))
        for template in shadow._TEMPLATES["invoice_sent"]:
            subject, body, _ = shadow.write("invoice_sent", ORG, "May 2026", "2026-05", "bees", lambda _: template,
                                            like=("Invoice ______ for Brightwell Power", "Hello,\n\nRegards,\nAda P\n"),
                                            me="Ada Pellworth")
            own = body[:body.index("\n> Hello,")]
            self.assertIn("Regards,\nAda Pellworth\n", own)
            self.assertNotIn("Kind regards,\nBrightwell Power", own)
            self.assertNotIn("{", subject + body)

    def test_every_role_has_templates_that_fill_and_a_subject_ending(self):
        for role in shadow.ROLES:
            for template in shadow._TEMPLATES[role]:
                for like in (None, ("Head ______", "Line one\n")):
                    subject, body, _ = shadow.write(role, ORG, "May 2026", "2026-05", "bees", lambda _: template,
                                                    like=like, me="Ada Pellworth")
                    self.assertNotRegex(subject + body, r"[{}]")
                    self.assertTrue(body.endswith("\n"))
                    if like:
                        self.assertRegex(subject, r"^Head ______[:,] \S")


if __name__ == "__main__":
    unittest.main()
