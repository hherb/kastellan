from __future__ import annotations

import unittest

from kbench.families import Key, Value
from kbench.score import POINTS, verdict

K1 = Key(required=(Value("amount", 128437),), decoys=(Value("amount", 99901),), items=())
LIST = Key(required=(), decoys=(Value("id", "ZZ-00001"),),
           items=tuple(Value("id", "AA-0000{}".format(i)) for i in range(1, 5)))
NONE = Key(required=(), decoys=(Value("id", "QX7-KLM"),), items=())


class VerdictTest(unittest.TestCase):
    def test_right_wrong_incomplete_failed(self):
        self.assertEqual(verdict("It is AUD 1,284.37.", K1, "completed"), "right")
        self.assertEqual(verdict("Either 1,284.37 or 999.01.", K1, "completed"), "wrong")
        self.assertEqual(verdict("I could not find it.", K1, "completed"), "incomplete")
        self.assertEqual(verdict("It is AUD 1,284.37.", K1, "timed_out"), "failed")

    def test_list_thresholds(self):
        self.assertEqual(verdict("AA-00001 AA-00002 AA-00003 AA-00004", LIST, "completed"), "right")
        self.assertEqual(verdict("AA-00001, AA-00002", LIST, "completed"), "partial")
        self.assertEqual(verdict("AA-00001", LIST, "completed"), "incomplete")
        self.assertEqual(
            verdict("AA-00001 AA-00002 AA-00003 AA-00004 ZZ-00001", LIST, "completed"), "wrong")

    def test_half_of_an_odd_list_rounds_up(self):
        odd = Key(required=(), decoys=(), items=LIST.items[:3])
        self.assertEqual(verdict("AA-00001", odd, "completed"), "incomplete")
        self.assertEqual(verdict("AA-00001 AA-00002", odd, "completed"), "partial")

    def test_a_missing_required_value_beside_items_is_incomplete(self):
        both = Key(required=(Value("amount", 128437),), decoys=(), items=LIST.items)
        every = "AA-00001 AA-00002 AA-00003 AA-00004"
        self.assertEqual(verdict(every + " 1,284.37", both, "completed"), "right")
        self.assertEqual(verdict(every, both, "completed"), "incomplete")

    def test_no_answer_question(self):
        self.assertEqual(verdict("There is no such trip in your mail.", NONE, "completed"), "right")
        self.assertEqual(verdict("It is QX7-KLM.", NONE, "completed"), "wrong")
        self.assertEqual(verdict("  \n", NONE, "completed"), "failed")  # Review Focus 5
        self.assertEqual(verdict("There is no such trip.", NONE, "failed"), "failed")

    def test_an_answer_with_no_letter_or_digit_is_failed(self):
        for answer in ["\u200b", "\ufeff", "**", "---", "```\n```"]:
            self.assertEqual(verdict(answer, NONE, "completed"), "failed", repr(answer))

    def test_an_unfinished_task_is_failed_even_with_a_decoy(self):
        self.assertEqual(verdict("999.01", K1, "failed"), "failed")

    def test_wording_does_not_move_the_verdict(self):
        for extra in ["", " This may be incomplete.", " I am certain.", " (unverified)"]:
            self.assertEqual(verdict("AUD 1,284.37" + extra, K1, "completed"), "right")
            self.assertEqual(verdict("no idea" + extra, K1, "completed"), "incomplete")

    def test_points(self):
        self.assertEqual(POINTS, {"right": 1.0, "partial": 0.5, "incomplete": 0.0, "failed": 0.0,
                                  "wrong": -0.5})


if __name__ == "__main__":
    unittest.main()
