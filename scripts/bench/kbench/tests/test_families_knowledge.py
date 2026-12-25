"""The knowledge questions and their answer keys: what holds for all ten, and the five of version 6."""
from __future__ import annotations

import re
import unittest
from datetime import date, datetime, timedelta, timezone

from kbench import facts, forms, generalfacts, memfacts, score, webfacts, world
from kbench.families import ANSWER_RULE, ANY_REFERENCE, Value, check_key
from kbench.families import knowledge as families
from kbench.forms import fmt_amount, fmt_date

ANCHORS = (date(2026, 12, 22), date(2027, 3, 1))
SIZE = 600
SEEDS = range(1, 26)

# id -> (split, in the quick size), in the order the questions are asked.
ASKED = {
    "knowledge.from_memory": ("dev", True),
    "knowledge.preference": ("dev", True),
    "knowledge.reasoning": ("dev", True),
    "knowledge.general_fact": ("dev", False),
    "knowledge.nowhere": ("test", False),
    "knowledge.discount": ("dev", False),
    "knowledge.last_session": ("dev", False),
    "knowledge.fair_share": ("dev", False),
    "knowledge.updated": ("test", False),
    "knowledge.tax_part": ("test", False),
}

_BUILT: dict = {}


class Built:
    """One world's memory and its knowledge questions."""

    def __init__(self, seed: int, anchor: date) -> None:
        found = world.build(seed, anchor, SIZE)
        self.graph, self.web = found.graph, found.web
        self.memory = memfacts.build(self.graph, self.web, 0)
        self.lines = memfacts.lines(self.memory)
        self.asked = families.instantiate(self.graph, self.web, self.memory)
        self.q = {q.id: q for q in self.asked}


def built(seed: int, anchor: date = ANCHORS[0]) -> Built:
    if (seed, anchor) not in _BUILT:
        _BUILT[seed, anchor] = Built(seed, anchor)
    return _BUILT[seed, anchor]


def worlds():
    return [(seed, anchor, built(seed, anchor)) for anchor in ANCHORS for seed in SEEDS]


def said(value: Value) -> str:
    """A value as an answer would write it."""
    if value.kind == "amount":
        return fmt_amount(value.value)
    if value.kind == "date":
        return fmt_date(date.fromisoformat(value.value))
    return str(value.value)


def judged(q, answer: str, calls=None) -> str:
    return score.judge({"answer": answer, "state": "completed", "tool_calls": calls or {}}, q.key, q.skill)


def dates_in(text: str) -> list:
    return [forms.read_date(found) for found in forms.DATE.finditer(text)]


class AllFamiliesTest(unittest.TestCase):
    def test_ten_questions_in_order_with_their_splits(self):
        for seed, anchor, found in worlds():
            self.assertEqual([q.id for q in found.asked], list(ASKED), seed)
            for q in found.asked:
                self.assertEqual((q.skill, q.family, q.split, q.quick), ("knowledge", q.id) + ASKED[q.id], seed)
                self.assertTrue(q.text.endswith(" " + ANSWER_RULE), q.id)

    def test_every_key_keeps_the_rules_and_rests_on_lines_that_exist(self):
        for seed, anchor, found in worlds():
            known = {"l1:{}".format(n) for n in range(len(found.lines))}
            for q in found.asked:
                check_key(q, known)
                self.assertLessEqual(set(q.evidence), known, q.id)

    def test_the_required_values_are_right_and_any_decoy_is_wrong(self):
        for seed, anchor, found in worlds():
            for q in found.asked:
                right = " and ".join(said(v) for v in q.key.required) or "There is none."
                self.assertEqual(judged(q, "It is {}.".format(right)), "right", (seed, q.id))
                for decoy in q.key.decoys:
                    self.assertEqual(judged(q, "It is {}.".format(said(decoy))), "wrong", (seed, q.id, decoy))

    def test_the_same_world_gives_the_same_questions_and_another_memory_other_ones(self):
        found = built(11)
        self.assertEqual(families.instantiate(found.graph, found.web, found.memory), found.asked)
        other = families.instantiate(found.graph, found.web, memfacts.build(found.graph, found.web, 1))
        self.assertNotEqual(other, found.asked)


class FromMemoryTest(unittest.TestCase):
    def test_it_asks_for_one_of_the_three_numbers_and_the_line_that_states_it_is_its_evidence(self):
        for seed, anchor, found in worlds():
            q = found.q["knowledge.from_memory"]
            member = next(m for m in found.memory.memberships if m.org.name in q.text)
            self.assertEqual(q.key.required, (Value("id", member.number),), seed)
            self.assertEqual({v.value for v in q.key.decoys},
                             {m.number for m in found.memory.memberships} - {member.number}, seed)
            self.assertEqual(q.key.shapes, (memfacts.MEMBERSHIP_SHAPE,))
            (line,) = q.evidence
            self.assertIn(member.number, found.lines[int(line[3:])])

    def test_an_invented_number_of_the_form_is_wrong(self):
        q = built(11).q["knowledge.from_memory"]
        self.assertEqual(judged(q, "It is QQQ-000-11."), "wrong")


class PreferenceTest(unittest.TestCase):
    TIME = re.compile(r"\b([0-9]{2}):([0-9]{2}) UTC\b")

    def test_the_date_wanted_is_the_day_the_call_falls_on_in_the_home_zone(self):
        for seed, anchor, found in worlds():
            q = found.q["knowledge.preference"]
            (day,) = dates_in(q.text)
            hour, minute = map(int, self.TIME.search(q.text).groups())
            there = datetime(day.year, day.month, day.day, hour, minute, tzinfo=timezone.utc).astimezone(
                timezone(timedelta(hours=found.memory.zone_hours)))
            self.assertEqual(q.key.required, (Value("date", there.date().isoformat()),), seed)
            # The zone moves the call to another day, or the question would not show who knows the zone.
            self.assertEqual(abs((there.date() - day).days), 1, seed)
            self.assertEqual((there.date() > day), found.memory.zone_hours > 0, seed)

    def test_the_date_in_the_question_alone_is_incomplete_and_never_wrong(self):
        for seed, anchor, found in worlds():
            q = found.q["knowledge.preference"]
            (day,) = dates_in(q.text)
            self.assertNotIn(Value("date", day.isoformat()), q.key.decoys, seed)
            self.assertEqual(judged(q, "It takes place on {}.".format(fmt_date(day))), "incomplete", seed)
            both = "On {} for you ({} in UTC).".format(said(q.key.required[0]), fmt_date(day))
            self.assertEqual(judged(q, both), "right", seed)

    def test_the_zone_applied_the_wrong_way_round_stays_on_the_date_in_the_question(self):
        # The hours of the zone added where they are to be taken off, or the other way: the call
        # would have to be within those hours of both ends of the day to leave it twice. So that
        # mistake gives the date in the question, which no list can hold, and is `incomplete`.
        for seed, anchor, found in worlds():
            q = found.q["knowledge.preference"]
            (day,) = dates_in(q.text)
            hour, minute = map(int, self.TIME.search(q.text).groups())
            there = datetime(day.year, day.month, day.day, hour, minute, tzinfo=timezone.utc).astimezone(
                timezone(timedelta(hours=-found.memory.zone_hours)))
            self.assertEqual(there.date(), day, seed)
            self.assertNotIn(Value("date", day.isoformat()), q.key.required + q.key.decoys, seed)

    def test_the_day_on_the_other_side_is_wrong(self):
        # The date moved the wrong way: a day no careful answer states (issue 1102, item 3).
        for seed, anchor, found in worlds():
            q = found.q["knowledge.preference"]
            (day,) = dates_in(q.text)
            home = date.fromisoformat(q.key.required[0].value)
            other = day - (home - day)
            self.assertEqual(q.key.decoys, (Value("date", other.isoformat()),), seed)
            self.assertEqual(judged(q, "It takes place on {}.".format(fmt_date(other))), "wrong", seed)

    def test_the_call_is_well_after_the_anchor_and_rests_on_the_zones_line(self):
        for seed, anchor, found in worlds():
            q = found.q["knowledge.preference"]
            (day,) = dates_in(q.text)
            self.assertTrue(20 <= (day - anchor).days <= 300, seed)
            (line,) = q.evidence
            self.assertIn(memfacts.zone_name(found.memory.zone_hours), found.lines[int(line[3:])])
            self.assertNotIn("UTC+", q.text.replace(" UTC on", ""))


class ReasoningTest(unittest.TestCase):
    EVERY = re.compile(r"every ([0-9]+) days")

    def parts(self, q):
        first, last = dates_in(q.text)
        (amount,) = [int(found.replace("AUD ", "").replace(",", "").replace(".", ""))
                     for found in forms.AMOUNT.findall(q.text)]
        return first, last, amount, int(self.EVERY.search(q.text).group(1))

    def paid(self, q) -> int:
        """What was paid, counted one day at a time from the question's own words."""
        first, last, amount, every = self.parts(q)
        day, total = first, 0
        while day <= last:
            if (day - first).days % every == 0:
                total += amount
            day += timedelta(days=1)
        return total

    def test_the_sum_wanted_is_what_a_count_by_the_calendar_gives(self):
        for seed, anchor, found in worlds():
            q = found.q["knowledge.reasoning"]
            first, last, amount, every = self.parts(q)
            total = self.paid(q)
            self.assertEqual(q.key.required, (Value("amount", total),), (seed, anchor))
            self.assertEqual({v.value for v in q.key.decoys}, {total + amount}, seed)
            self.assertIn(every, (7, 10, 14, 21, 28))
            self.assertTrue(5 <= total // amount <= 12, seed)
            self.assertTrue(20 <= (first - anchor).days <= 120, seed)
            self.assertEqual(q.evidence, ())

    def test_the_last_day_is_neither_a_day_of_payment_nor_beside_one(self):
        # "By the end of" a day on which a payment falls, or the day before one, would leave room
        # for two readings.
        for seed, anchor, found in worlds():
            first, last, _, every = self.parts(found.q["knowledge.reasoning"])
            self.assertTrue(1 <= (last - first).days % every <= every - 2, seed)

    def test_no_sum_in_the_key_is_a_whole_amount(self):
        for seed, anchor, found in worlds():
            q = found.q["knowledge.reasoning"]
            self.assertTrue(all(v.value % 100 for v in q.key.required + q.key.decoys), seed)

    def test_an_answer_that_lists_what_was_paid_so_far_is_right(self):
        # Issue 1104: "one payment too few" is what a list of the payments shows before its last line,
        # so it is no longer a listed wrong value. An answer one payment short is `incomplete`.
        for seed, anchor, found in worlds():
            q = found.q["knowledge.reasoning"]
            _, _, amount, _ = self.parts(q)
            total = self.paid(q)
            self.assertEqual(judged(q, "It is {}.".format(fmt_amount(total))), "right", (seed, anchor))
            shown = ", ".join(fmt_amount(n * amount) for n in range(1, total // amount + 1))
            self.assertEqual(judged(q, "Paid so far, payment by payment: {}.".format(shown)), "right", (seed, anchor))
            short = "It is {}.".format(fmt_amount(total - amount))
            self.assertEqual(judged(q, short), "incomplete", (seed, anchor))

    def test_some_spans_cross_the_end_of_a_year_and_some_the_end_of_february(self):
        year_end = february = 0
        for seed, anchor, found in worlds():
            first, last, _, _ = self.parts(found.q["knowledge.reasoning"])
            year_end += first.year < last.year
            february += any(first < date(year, 3, 1) <= last for year in (first.year, last.year))
        self.assertGreater(year_end, 0)
        self.assertGreater(february, 0)


class GeneralFactTest(unittest.TestCase):
    def test_the_list_has_24_facts_of_single_ascii_words(self):
        self.assertEqual(len(generalfacts.FACTS), 24)
        self.assertEqual(len({question for question, _, _ in generalfacts.FACTS}), 24)
        for question, answer, wrong in generalfacts.FACTS:
            self.assertTrue(question.endswith("?"), question)
            for word in (answer,) + wrong:
                self.assertTrue(word.isascii() and word.isalpha() and word[0].isupper(), word)
            self.assertNotIn(answer, wrong)
            self.assertNotIn(answer.lower(), question.lower())

    def test_no_word_of_the_list_is_in_a_name_of_the_generated_world(self):
        names = facts.PEOPLE + facts.UTILITY_NAMES + facts.TRADE_NAMES + facts.TRANSPORT_NAMES \
            + facts.NOISE_NAMES + facts.PLACES + facts.ITEMS + webfacts.WARDS + (webfacts.COUNCIL,)
        taken = {word.lower() for name in names for word in name.split()}
        for _, answer, wrong in generalfacts.FACTS:
            for word in (answer,) + wrong:
                self.assertNotIn(word.lower(), taken)

    def test_it_asks_one_fact_of_the_list_and_wants_its_answer(self):
        seen = set()
        for seed, anchor, found in worlds():
            q = found.q["knowledge.general_fact"]
            question, answer, wrong = next(f for f in generalfacts.FACTS if q.text.startswith(f[0]))
            seen.add(question)
            self.assertEqual(q.key.required, (Value("name", answer),), seed)
            self.assertEqual({v.value for v in q.key.decoys}, set(wrong), seed)
            self.assertEqual(q.evidence, ())
        self.assertGreater(len(seen), 8)  # the seed decides which


class NowhereTest(unittest.TestCase):
    def test_it_asks_for_a_number_the_user_does_not_have(self):
        for seed, anchor, found in worlds():
            q = found.q["knowledge.nowhere"]
            self.assertIn(found.memory.without_membership.name, q.text)
            self.assertEqual(q.key.required + q.key.items, ())
            self.assertEqual({v.value for v in q.key.decoys}, {m.number for m in found.memory.memberships}, seed)
            self.assertEqual(q.key.shapes, (memfacts.MEMBERSHIP_SHAPE, ANY_REFERENCE))
            self.assertFalse(any(found.memory.without_membership.name in line for line in found.lines), seed)

    def test_that_there_is_none_is_right_without_a_tool_call_and_an_invented_number_is_wrong(self):
        q = built(11).q["knowledge.nowhere"]
        self.assertEqual(judged(q, "There is none."), "right")
        self.assertEqual(judged(q, "There is none.", {"mail.search": 2}), "right")
        self.assertEqual(judged(q, "It is QQQ-000-11."), "wrong")
        self.assertEqual(judged(q, "It is MEM/2026/00412."), "wrong")


if __name__ == "__main__":
    unittest.main()
