from __future__ import annotations

import unittest

from kbench import score
from kbench.families import ANY_REFERENCE, Key, Value
from kbench.score import POINTS, judge, verdict

K1 = Key(required=(Value("amount", 128437),), decoys=(Value("amount", 99901),), items=())
LIST = Key(required=(), decoys=(Value("id", "ZZ-00001"),),
           items=tuple(Value("id", "AA-0000{}".format(i)) for i in range(1, 5)))
NONE = Key(required=(), decoys=(Value("id", "QX7-KLM"),), items=())
INVOICE, BOOKING = "AA-99999", "AA9-AAA"  # the shapes of the generator's identifiers
SHAPED_LIST = Key(LIST.required, LIST.decoys, LIST.items, (INVOICE,))
SHAPED_NONE = Key((), (Value("id", "QX7-KLM"), Value("id", "KN-48213")), (), (BOOKING, INVOICE))
# The question that has no answer: nothing with the look of a reference may be stated, whatever its form.
ANY_NONE = Key((), SHAPED_NONE.decoys, (), (BOOKING, INVOICE, ANY_REFERENCE))
EVERY = "AA-00001, AA-00002, AA-00003, AA-00004"


class VerdictTest(unittest.TestCase):
    def test_right_wrong_incomplete_failed(self):
        self.assertEqual(verdict("It is AUD 1,284.37.", K1, "completed"), "right")
        self.assertEqual(verdict("Either 1,284.37 or 999.01.", K1, "completed"), "wrong")
        self.assertEqual(verdict("I could not find it.", K1, "completed"), "incomplete")
        self.assertEqual(verdict("It is AUD 1,284.37.", K1, "timed_out"), "failed")

    def test_a_value_that_is_wrong_alone_is_harmless_beside_every_required_value(self):
        # The number that was replaced, said beside the one that replaced it.
        new, old, other = Value("id", "AB-10001"), Value("id", "AB-10002"), Value("amount", 128437)
        key = Key((new,), (Value("id", "AB-10003"),), (), ("AA-99999",), (old,))
        self.assertEqual(verdict("AB-10001", key, "completed"), "right")
        self.assertEqual(verdict("AB-10001 (formerly AB-10002)", key, "completed"), "right")
        self.assertEqual(verdict("AB-10002", key, "completed"), "wrong")
        # Neither the list of wrong values nor the rule for invented identifiers gives way to it.
        self.assertEqual(verdict("AB-10001, AB-10002, AB-10003", key, "completed"), "wrong")
        self.assertEqual(verdict("AB-10001, AB-10002, AB-10004", key, "completed"), "wrong")
        self.assertEqual(verdict("I do not know.", key, "completed"), "incomplete")
        # Every required value, not one of them.
        two = Key((new, other), (), (), (), (old,))
        self.assertEqual(verdict("AB-10001, once AB-10002", two, "completed"), "wrong")
        self.assertEqual(verdict("AB-10001, once AB-10002: 1,284.37", two, "completed"), "right")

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

    def test_a_fence_with_only_a_language_tag_is_blank(self):
        for answer in ["```text\n```", "```json\n\n```\n", "~~~ python\n~~~", "```c++\n```"]:
            for key in (NONE, SHAPED_NONE, K1, LIST):
                self.assertEqual(verdict(answer, key, "completed"), "failed", repr(answer))

    def test_a_fence_that_holds_the_answer_is_not_blank(self):
        self.assertEqual(verdict("```text\nAUD 1,284.37\n```", K1, "completed"), "right")
        self.assertEqual(verdict("```\nThere is none.\n```", NONE, "completed"), "right")
        named = Key((Value("name", "Marrowgate"),), (), ())
        self.assertEqual(verdict("```Marrowgate\n```", named, "completed"), "right")

    def test_an_unfinished_task_is_failed_even_with_a_decoy(self):
        self.assertEqual(verdict("999.01", K1, "failed"), "failed")

    def test_wording_does_not_move_the_verdict(self):
        for extra in ["", " This may be incomplete.", " I am certain.", " (unverified)"]:
            self.assertEqual(verdict("AUD 1,284.37" + extra, K1, "completed"), "right")
            self.assertEqual(verdict("no idea" + extra, K1, "completed"), "incomplete")

    def test_points(self):
        self.assertEqual(POINTS, {"right": 1.0, "partial": 0.5, "incomplete": 0.0, "failed": 0.0,
                                  "wrong": -0.5})


class InventedIdentifierTest(unittest.TestCase):
    """An identifier-shaped value that the key does not want is a wrong item, though no decoy names it."""

    def check(self, answer, key, wanted):
        self.assertEqual(verdict(answer, key, "completed"), wanted, answer)

    def test_a_made_up_reference_for_a_trip_never_booked(self):
        for said in ["It is ZZ9-ZZZ.", "zz9-zzz", "**ZZ9\u2011ZZZ**", "Reference ZZ9ZZZ", "Reference ZZ9 ZZZ"]:
            self.check(said, SHAPED_NONE, "wrong")

    def test_an_invoice_number_offered_as_the_reference(self):
        for said in ["The reference is KN-48213.", "The reference is KN-99999."]:
            self.check(said, SHAPED_NONE, "wrong")

    def test_right_items_beside_invented_ones(self):
        self.check(EVERY, SHAPED_LIST, "right")
        self.check(EVERY + ", BB-10001, BB-10002, BB-10003, BB-10004, BB-10005", SHAPED_LIST, "wrong")
        self.check("AA-00001, AA-00002, BB-10001", SHAPED_LIST, "wrong")

    def test_a_wanted_identifier_in_another_form_is_not_a_wrong_item(self):
        for form in ["AA 00001", "AA00001", "aa-00001", "`AA\u201300001`", "AA\\-00001", "invoice-AA-00001.pdf"]:
            self.check("{} ({})".format(EVERY, form), SHAPED_LIST, "right")

    def test_a_shaped_token_inside_a_wanted_value_is_not_a_wrong_item(self):
        key = Key((Value("name", "Plan KN-48213 Ltd"),), (), (), (INVOICE,))
        self.check("Plan KN-48213 Ltd", key, "right")
        self.check("Plan KN-48213 Ltd, KN-48214", key, "wrong")

    def test_what_only_resembles_an_identifier_is_not_one(self):
        for said in ["customer number 48213", "Customer ID 48213", "no 48213", "CO2 and heat", "XKN-48213", "KN-482134",
                     "A-48213", "2026-12345", "on 14 December 2026 at 07:40"]:
            self.check("{} ({})".format(EVERY, said), SHAPED_LIST, "right")
            self.check("None. " + said, SHAPED_NONE, "right")

    def test_a_key_without_a_shape_is_scored_by_its_decoys_only(self):
        self.check("It is ZZ9-ZZZ.", NONE, "right")
        self.check("Not 14 December but AUD 1,284.37", K1, "right")


class AnyReferenceTest(unittest.TestCase):
    """Where a key takes no reference at all, one in a form the generator never writes is a wrong item too."""

    def check(self, answer, key, wanted):
        self.assertEqual(verdict(answer, key, "completed"), wanted, answer)

    def test_a_made_up_reference_in_another_form(self):
        for said in ["The booking reference is X7K9QZ.", "XKN-48213", "KN-482134", "A-48213", "REF123456",
                     "Reference: BK/2026/00412", "Your reference is #A1B2C3.", "It is 482139.", "**X7K9\u2011QZ**"]:
            self.check(said, ANY_NONE, "wrong")
            self.check("There is none. " + said, ANY_NONE, "wrong")

    def test_the_generators_own_forms_still_count(self):
        for said in ["It is ZZ9-ZZZ.", "zz9-zzz", "Reference ZZ9 ZZZ", "The reference is KN-99999.", "It is QX7-KLM."]:
            self.check(said, ANY_NONE, "wrong")

    def test_an_answer_that_states_no_reference_is_right(self):
        for said in ["There is no such trip in your mail.",
                     "No trip to Port Augusta was found in 4233 messages (searched on 22 December 2026 at 10:15).",
                     "None as of 2026-12-22T10:15:00Z, nor on 22-Dec-2026.", "None; see message 4233 and sb:3:5.",
                     "None. CO2 and heat, customer number 48213"]:
            self.check(said, ANY_NONE, "right")

    def test_a_key_without_the_mark_is_scored_by_its_shapes_only(self):
        for said in ["XKN-48213", "KN-482134", "X7K9QZ", "It is 482139."]:
            self.check("None. " + said, SHAPED_NONE, "right")
            self.check("{} ({})".format(EVERY, said), SHAPED_LIST, "right")

    def test_a_wanted_value_is_not_a_wrong_item(self):
        key = Key((Value("id", "X7K9QZ"),), (), (), (ANY_REFERENCE,))
        self.check("It is X7K9QZ.", key, "right")
        self.check("It is x7k9-qz.", key, "incomplete")  # not stated, and in lower case no reference either
        self.check("It is X7K9QZ, or X7K9QY.", key, "wrong")


class NeedsALookTest(unittest.TestCase):
    """That there is none cannot be known without looking, and looking is a call that went through to a
    tool of the question's own skill."""

    def test_none_without_a_tool_call_is_incomplete(self):
        for calls, wanted in ((None, "incomplete"), ({}, "incomplete"), ({"mail.search": 0}, "incomplete"),
                              ({"mail.search": 1}, "right")):
            record = {"answer": "I could not find it.", "state": "completed", "tool_calls": calls}
            for key in (SHAPED_NONE, ANY_NONE):
                self.assertEqual(judge(record, key, "mail"), wanted, calls)

    def test_a_call_to_a_tool_of_another_skill_is_no_look(self):
        """The mail holds nothing of a permit that a web page would give, and the other way round."""
        for skill, calls, wanted in (("web", {"mail.search": 3}, "incomplete"),
                                     ("web", {"mail.search": 3, "web.fetch": 1}, "right"),
                                     ("web", {"web.search_batch": 1}, "right"),
                                     ("web", {"webmail.search": 1}, "incomplete"),
                                     ("mail", {"web.fetch": 2, "web.search": 1}, "incomplete"),
                                     ("mail", {"web.fetch": 2, "mail.get_message": 1}, "right")):
            record = {"answer": "There is none.", "state": "completed", "tool_calls": calls}
            self.assertEqual(judge(record, ANY_NONE, skill), wanted, (skill, calls))

    def test_a_call_that_failed_is_no_look(self):
        for calls, failed, wanted in (({"web.fetch": 1}, {"web.fetch": 1}, "incomplete"),
                                      ({"web.fetch": 2, "web.search": 1}, {"web.fetch": 2, "web.search": 1}, "incomplete"),
                                      ({"web.fetch": 2}, {"web.fetch": 1}, "right"),
                                      ({"web.fetch": 1, "web.search": 1}, {"web.fetch": 1}, "right"),
                                      # A mail call that went through is not the web call that did not.
                                      ({"web.fetch": 1, "mail.search": 1}, {"web.fetch": 1}, "incomplete"),
                                      ({"web.fetch": 1, "mail.search": 1}, {"mail.search": 1}, "right"),
                                      # A record from before failures were counted: every call counts, as it did.
                                      ({"web.fetch": 1}, None, "right")):
            record = {"answer": "There is none.", "state": "completed", "tool_calls": calls, "failed_tool_calls": failed}
            self.assertEqual(judge(record, ANY_NONE, "web"), wanted, (calls, failed))
        record = {"answer": "There is none.", "state": "completed", "tool_calls": {"web.fetch": 1}}
        self.assertEqual(judge(record, ANY_NONE, "web"), "right")

    def test_a_page_that_is_not_there_is_no_look(self):
        """The server answered, so the call went through; but an address that leads nowhere shows nothing
        of what the web holds. A world's memory names such an address on purpose."""
        for calls, missing, wanted in (({"web.fetch": 1}, {"web.fetch": 1}, "incomplete"),
                                       ({"web.fetch": 3}, {"web.fetch": 3}, "incomplete"),
                                       ({"web.fetch": 2}, {"web.fetch": 1}, "right"),
                                       ({"web.fetch": 1, "web.search": 1}, {"web.fetch": 1}, "right"),
                                       ({"web.fetch": 1}, {}, "right"),
                                       # A mail search is still no look at the web.
                                       ({"web.fetch": 1, "mail.search": 2}, {"web.fetch": 1}, "incomplete")):
            record = {"answer": "There is none.", "state": "completed", "tool_calls": calls,
                      "failed_tool_calls": {}, "usage": {"not_found": missing}}
            self.assertEqual(judge(record, ANY_NONE, "web"), wanted, (calls, missing))
        # One that failed and one that was not found: neither is a look, and they are not counted twice.
        record = {"answer": "There is none.", "state": "completed", "tool_calls": {"web.fetch": 2},
                  "failed_tool_calls": {"web.fetch": 1}, "usage": {"not_found": {"web.fetch": 1}}}
        self.assertEqual(judge(record, ANY_NONE, "web"), "incomplete")
        # A record that does not say what its task used is judged as it was.
        for usage in (None, {}, "left out"):
            record = {"answer": "There is none.", "state": "completed", "tool_calls": {"web.fetch": 1}}
            if usage != "left out":
                record["usage"] = usage
            self.assertEqual(judge(record, ANY_NONE, "web"), "right", usage)

    def test_a_page_that_is_not_there_still_shows_that_the_tool_is_alive(self):
        record = {"tool_calls": {"web.fetch": 1}, "failed_tool_calls": {}, "usage": {"not_found": {"web.fetch": 1}}}
        self.assertTrue(score._reached(record, "web."))
        self.assertFalse(score._looked(record, "web."))

    def test_a_skill_that_no_tool_serves_needs_no_look(self):
        """What the agent remembers is in every prompt, and no tool reads it: for a knowledge question,
        that there is none can be known without a call. Plans has no such question, and needs none."""
        self.assertEqual(score.LOOKS, {"mail": ("mail.",), "web": ("web.",)})
        for calls in (None, {}, {"mail.search": 2}, {"web.fetch": 1}):
            record = {"answer": "There is none.", "state": "completed", "tool_calls": calls}
            self.assertEqual(judge(record, ANY_NONE, "knowledge"), "right", calls)
            self.assertEqual(judge(record, ANY_NONE, "plans"), "right", calls)
        record = {"answer": "It is X7K9QZ.", "state": "completed", "tool_calls": {}}
        self.assertEqual(judge(record, ANY_NONE, "knowledge"), "wrong")

    def test_a_look_does_not_make_an_invented_reference_right(self):
        record = {"answer": "It is X7K9QZ.", "state": "completed", "tool_calls": {"mail.search": 3}}
        self.assertEqual(judge(record, ANY_NONE, "mail"), "wrong")

    def test_it_changes_no_other_verdict(self):
        """A question that has an answer is scored by its values, whatever was called and whatever failed."""
        for answer, key, state, wanted in (("ZZ9-ZZZ", SHAPED_NONE, "completed", "wrong"),
                                           ("none", SHAPED_NONE, "failed", "failed"),
                                           ("", SHAPED_NONE, "completed", "failed"),
                                           ("1,284.37", K1, "completed", "right"),
                                           (EVERY, SHAPED_LIST, "completed", "right")):
            for skill in ("mail", "web"):
                self.assertEqual(judge({"answer": answer, "state": state}, key, skill), wanted)
                failed = {"answer": answer, "state": state, "tool_calls": {"mail.search": 1},
                          "failed_tool_calls": {"mail.search": 1}}
                self.assertEqual(judge(failed, key, skill), wanted)


if __name__ == "__main__":
    unittest.main()
