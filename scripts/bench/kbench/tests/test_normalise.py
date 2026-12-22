from __future__ import annotations

import time
import unittest

from kbench.families import Value
from kbench.normalise import amounts_in, dates_in, has_id, has_name, references, shaped, states


class AmountTest(unittest.TestCase):
    def test_amount_forms(self):
        for s in ["AUD 1,284.37", "$1,284.37", "1284.37", "1 284.37 dollars", "A$1284.37."]:
            self.assertIn(128437, amounts_in(s), s)
        self.assertEqual(amounts_in("in 2026, 3 invoices at 07:40"), {202600, 300, 700, 4000})

    def test_a_space_gives_both_readings(self):
        self.assertEqual(amounts_in("Bill 2 was 128.40"), {200, 12840})
        self.assertEqual(amounts_in("Bills 2 128.40"), {200, 12840, 212840})
        self.assertIn(123456750, amounts_in("1 234 567.50"))

    def test_typographic_thousands_separators(self):
        for space in ["\u00a0", "\u202f", "\u2009", "\u2007"]:
            self.assertIn(128437, amounts_in("AUD 1" + space + "284.37"), repr(space))

    def test_markdown_does_not_hide_an_amount(self):
        for s in ["**AUD 1,284.37**", "`1,284.37`", "| 1,284.37 |", "- 1,284.37", "(1,284.37)",
                  "AUD **1,284**.37", "_1,284.37_"]:
            self.assertIn(128437, amounts_in(s), s)

    def test_sign_comparison_words_and_percent(self):
        for s in ["-128.40", "\u2212128.40", "128.40 less", "128.40 more", "128.40%"]:
            self.assertEqual(amounts_in(s), {12840}, s)
        self.assertEqual(amounts_in("50%"), {5000})

    def test_three_or_more_decimals_is_no_amount(self):
        for s in ["1.2345", "1.234", "14.12.2026"]:
            self.assertEqual(amounts_in(s), set(), s)

    def test_commas_that_separate_a_list(self):
        self.assertEqual(amounts_in("999.01,128.40"), {99901, 12840})
        self.assertEqual(amounts_in("999.01,1,284.37"), {99901, 128437})
        self.assertEqual(amounts_in("1,2,3"), {100, 200, 300})
        self.assertEqual(amounts_in("2026,300"), {202600, 30000})


class RepetitionTest(unittest.TestCase):
    """A model stuck in a loop writes text like this; it must be scored, not crash the scorer."""

    def test_long_runs_return_without_raising(self):
        for s in ["0" * 5000, "100," * 50000, "100 " * 1500, "100 " * 500, "100 " * 1000]:
            amounts_in(s)

    def test_a_run_of_more_than_twelve_digits_is_no_amount(self):
        self.assertEqual(amounts_in("999999999999.37"), {99999999999937})
        self.assertEqual(amounts_in("1000000000000.37"), set())
        self.assertEqual(amounts_in("1,000,000,000,000.37"), set())
        self.assertIn(99999999999937, amounts_in("999 999 999 999.37"))
        self.assertNotIn(100000000000037, amounts_in("1 000 000 000 000.37"))
        self.assertEqual(amounts_in("0" * 5000 + " and 128.40"), {12840})

    def test_200_kb_of_repetition_takes_under_a_second(self):
        inputs = {name: (unit * (200000 // len(unit))) for name, unit in
                  [("100 ", "100 "), ("1, ", "1, "), ("12 ", "12 "), ("digits", "7"), ("a ", "a "),
                   ("A1-", "A1-"), ("a-", "a-")]}
        calls = [("amounts_in", amounts_in), ("dates_in", dates_in),
                 ("has_id", lambda s: has_id(s, "HB-22914")),
                 ("has_name", lambda s: has_name(s, "Port Augusta")),
                 ("shaped", lambda s: shaped(s, "AA-99999")), ("references", references)]
        for name, text in inputs.items():
            for function, call in calls:
                start = time.perf_counter()
                call(text)
                self.assertLess(time.perf_counter() - start, 1.0, (function, name))


class MultiplicationAndInvisibleTest(unittest.TestCase):
    def test_a_multiplication_sign_does_not_join_numbers(self):
        for s, wanted in [("2*128.40", {200, 12840}), ("128.40*2", {12840, 200}), ("2 *128.40", {200, 12840}),
                          ("2*1,284.37", {200, 128437}), ("**128.40**", {12840})]:
            self.assertEqual(amounts_in(s), wanted, s)

    def test_invisible_characters_are_dropped(self):
        self.assertTrue(has_id("QX7-\u200bKLM", "QX7-KLM"))
        self.assertTrue(has_id("QX7-\u00adKLM", "QX7-KLM"))
        self.assertIn(128437, amounts_in("1\u200b,284.37"))
        self.assertEqual(dates_in("\ufeff14 Dec\u00adember 2026"), {(2026, 12, 14)})

    def test_a_soft_hyphen_does_not_stand_for_the_hyphen(self):
        self.assertFalse(has_id("QX7\u00adKLM", "QX7-KLM"))


class DateTest(unittest.TestCase):
    def test_a_comma_or_colon_against_a_date_does_not_hide_it(self):
        for s in ["March 9,2026", "March 9th,2026", "HB-22914,9 March 2026", "HB-22914:9 March 2026",
                  "9 March,2026"]:
            self.assertEqual(dates_in(s), {(2026, 3, 9)}, s)

    def test_a_day_is_not_read_from_the_tail_of_a_short_number(self):
        for s in ["1,9 March", "1.9 March", "07:40,9 March", "1,234,9 March"]:
            self.assertEqual(dates_in(s), set(), s)

    def test_a_day_is_on_the_line_of_its_month(self):
        self.assertEqual(dates_in("Total 5\nApril 14"), {(None, 4, 14)})
        self.assertEqual(dates_in("14\nApril"), set())
        self.assertEqual(dates_in("April\n14"), set())

    def test_date_forms(self):
        for s in ["2026-12-14", "14 December 2026", "December 14, 2026", "14 Dec 2026", "14th of December 2026",
                  "14/12/2026", "14.12.2026", "Monday, 14 December 2026", "December 14th, 2026",
                  "Dec. 14, 2026", "December 14 2026", "14 December, 2026", "**14** December 2026",
                  "| 2026\u201112\u201114 |", "14\u00a0December\u00a02026"]:
            self.assertEqual(dates_in(s), {(2026, 12, 14)}, s)
        self.assertEqual(dates_in("due on 14 December"), {(None, 12, 14)})
        self.assertNotIn((2026, 12, 14), dates_in("12/14/2026"))  # day first only

    def test_a_number_beside_a_date_does_not_move_it(self):
        self.assertEqual(dates_in("Invoice 3 December 14, 2026"), {(2026, 12, 14)})
        self.assertEqual(dates_in("14 December 12 items"), {(None, 12, 14)})

    def test_what_is_not_a_date(self):
        for s in ["31/02/2026", "14/14/2026", "2026-14-01", "31 February 2026", "14/12/26",
                  "December 2026", "you 2 may go", "3 Decimal places", "1.14.12.2026"]:
            self.assertEqual(dates_in(s), set(), s)

    def test_hyphenated_year_first_and_the_14th_forms(self):
        for s in ["14-Dec-2026", "14-December-2026", "14\u2011Dec\u20112026", "14-12-2026", "2026/12/14",
                  "December the 14th, 2026", "the 14th of December 2026", "| 14-Dec-2026 |"]:
            self.assertEqual(dates_in(s), {(2026, 12, 14)}, s)
        for s in ["December the 14th", "the 14th of December"]:
            self.assertEqual(dates_in(s), {(None, 12, 14)}, s)
        self.assertEqual(dates_in("14-12-2026 and 2026-12-14"), {(2026, 12, 14)})
        self.assertEqual(dates_in("14/12/2026-20/12/2026"), {(2026, 12, 14), (2026, 12, 20)})
        for s in ["12-14-2026", "31-Feb-2026", "14-Dec-26", "14-12-26", "in December the 3 invoices"]:
            self.assertEqual(dates_in(s), set(), s)

    def test_identifiers_and_file_names_are_not_dates(self):
        for s in ["HB-22914", "QX7-KLM", "invoice-HB-22914.pdf", "bill-2026-12.pdf", "ticket-QX7-KLM.pdf"]:
            self.assertEqual(dates_in(s), set(), s)

    def test_a_decimal_comma_is_deliberately_unread(self):
        self.assertNotIn(128437, amounts_in("1.284,37"))

    def test_the_first_day_of_a_range_is_deliberately_unread(self):
        self.assertEqual(dates_in("14-16 December 2026"), {(2026, 12, 16)})

    def test_states_a_date_without_a_year(self):
        due = Value("date", "2026-12-14")
        self.assertTrue(states("It is due on 14 December.", due))
        self.assertFalse(states("It is due on 15 December.", due))
        self.assertFalse(states("It was due on 14 December 2025.", due))


class IdentifierAndNameTest(unittest.TestCase):
    def test_identifier_is_whole_and_case_blind(self):
        self.assertTrue(has_id("ref qx7-klm.", "QX7-KLM"))
        self.assertFalse(has_id("XQX7-KLMS", "QX7-KLM"))
        self.assertFalse(has_id("HB-229140", "HB-22914"))

    def test_identifier_among_markdown_and_punctuation(self):
        for s in ["`HB-22914`", "**HB-22914**", "_HB-22914_", "| HB-22914 | 14 December 2026 |", "- HB-22914",
                  "(HB-22914)", "HB-22914,", "HB-22914.", "HB\u201122914", "HB\u201322914", "HB\\-22914"]:
            self.assertTrue(has_id(s, "HB-22914"), s)

    def test_every_token_of_a_shape_is_found_and_given_in_one_form(self):
        self.assertEqual(shaped("qx7-klm, **QX7\u2011KLN** and QX7KLO, QX7 KLP", "AA9-AAA"),
                         {"QX7-KLM", "QX7-KLN", "QX7-KLO", "QX7-KLP"})
        self.assertEqual(shaped("HB-22914|HB-22915", "AA-99999"), {"HB-22914", "HB-22915"})
        self.assertEqual(shaped("Hb 22914 qx7klm HB-2291 HB-229140 ID 22914 HB\n22914", "AA-99999"), set())

    def test_a_reference_of_any_form_is_found_and_given_bare(self):
        for said, found in [("It is X7K9QZ.", {"X7K9QZ"}), ("XKN-48213", {"XKN48213"}), ("KN-482134", {"KN482134"}),
                            ("A-48213", {"A48213"}), ("REF123456 or #A1B2C3", {"REF123456", "A1B2C3"}),
                            ("BK/2026/00412 and TRV_2026_7", {"BK202600412", "TRV20267"}),
                            ("**X7K9\u2011QZ**", {"X7K9QZ"}), ("`ZZ9-ZZZ`", {"ZZ9ZZZ"}),
                            ("number 482139", {"482139"}), ("Booking 2026-004128.", {"2026004128"}),
                            ("ref 482139-b", {"482139B"})]:
            self.assertEqual(references(said), found, said)

    def test_five_characters_are_the_fewest_of_a_reference(self):
        self.assertEqual(references("9X2KQ or X7K9"), {"9X2KQ"})

    def test_a_reference_joined_to_a_word_is_still_one(self):
        """One part with the look of a reference is enough, whatever is joined to it."""
        for said, found in [("Ref-X7K9QZ", {"REFX7K9QZ"}), ("booking_X7K9QZ", {"BOOKINGX7K9QZ"}),
                            ("see example.com/booking/X7K9QZ", {"COMBOOKINGX7K9QZ"})]:
            self.assertEqual(references(said), found, said)
        # Nor does it have to be in one part: a run of parts is enough.
        for said, found in [("Ref-AB12-CD34", {"REFAB12CD34"}), ("Booking-AB-1234", {"BOOKINGAB1234"}),
                            ("Ref-BK/2026/00412", {"REFBK202600412"})]:
            self.assertEqual(references(said), found, said)
        # No part and no run of parts of these has it.
        self.assertEqual(references("Covid-19, utf-8, Mid-2026, ref-48213, sha256-abc123, Mid-Dec-2026"), set())

    def test_a_months_name_before_a_long_number_is_no_date(self):
        """A day has two digits and a year four."""
        self.assertEqual(references("DEC-48213, MAR48213 and 22-DEC-20261"), {"DEC48213", "MAR48213", "22DEC20261"})
        self.assertEqual(references("22-DEC-2026, DEC2026, 22ND-DEC-2026, 1ST-JAN-2027 and 3RD/MAR/27"), set())

    def test_one_word_of_a_date_does_not_make_the_rest_a_date(self):
        self.assertEqual(references("X7K-DEC-12 or MAY-X7K9"), {"X7KDEC12", "MAYX7K9"})

    def test_a_date_written_as_one_number_is_no_reference(self):
        for said in ["as of 20261222", "run 20261222T100208Z", "20261222T1002", "19991231"]:
            self.assertEqual(references(said), set(), said)
        # Not a day of any month, so a number like any other of its length.
        self.assertEqual(references("20261322, 20261232 and 30261222"), {"20261322", "20261232", "30261222"})

    def test_a_date_inside_a_reference_does_not_hide_it(self):
        """Only a token that is a date and no more is one. A prefix and the day of a trip is how a
        reference is easily invented."""
        for said, found in [("BK-20261115", {"BK20261115"}), ("REF-20261222", {"REF20261222"}),
                            ("INV/20261201", {"INV20261201"}), ("BK-20261222-001", {"BK20261222001"}),
                            ("TRIP_20270103", {"TRIP20270103"}), ("20261222-0007", {"202612220007"}),
                            ("X7K9-20261222", {"X7K920261222"}), ("BK20261115", {"BK20261115"}),
                            ("20261115BK", {"20261115BK"}), ("202611150042", {"202611150042"})]:
            self.assertEqual(references(said), found, said)

    def test_what_a_careful_answer_may_hold_is_no_reference(self):
        for said in ["There is no such trip.", "No trip to Port Augusta in 4233 messages; 48213 at most.",
                     "Checked on 22 December 2026 at 10:15, on 22/12/2026, 22.12.2026 and 2026-12-22.",
                     "22-Dec-2026, 22-DEC-2026, 22nd-Dec-2026, DEC2026 and Dec2026", "As of 2026-12-22T10:15:00Z.",
                     "As of 2026-12-22T10:15:00.250+11:00 and 2026-12-22T10:15", "AUD 1,284.37 and 1,234,567",
                     "message 4233, cursor d4f05e96a6744481:3, sb:3:5, <3f9ab2c41d07e6a85b90c1d2@mail.example.com>",
                     "A4, MP3, CO2, H2O, 24/7, Q4, 10AM, 22ND, UTF-8", "INBOX and SENT, N/A, PDF",
                     "Mid-2026, Covid-19, Version2, sha256, ref-48213, abc123", "1st, 2nd, 3rd and 14th"]:
            self.assertEqual(references(said), set(), said)

    def test_name_is_on_word_boundaries(self):
        self.assertTrue(has_name("ends in  port  augusta.", "Port Augusta"))
        self.assertFalse(has_name("Newport Augustan", "Port Augusta"))
        for s in ["**Port** Augusta", "_Port Augusta_", "Port\u00a0Augusta", "Port\nAugusta"]:
            self.assertTrue(has_name(s, "Port Augusta"), s)

    def test_states_each_kind(self):
        self.assertTrue(states("AUD 1,284.37", Value("amount", 128437)))
        self.assertTrue(states("see QX7-KLM", Value("id", "QX7-KLM")))
        self.assertTrue(states("to Port Augusta", Value("name", "Port Augusta")))
        with self.assertRaises(ValueError):
            states("x", Value("colour", "red"))


if __name__ == "__main__":
    unittest.main()
