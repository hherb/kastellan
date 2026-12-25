"""The two web families that generator version 7 added: `one_ward` and `permits_of`."""
from __future__ import annotations

import re
import unittest
from dataclasses import replace

from kbench import score, web
from kbench.families import Unsatisfiable, Value
from kbench.families import web as families
from kbench.forms import fmt_amount
from kbench.tests.test_families_web import SEEDS, amount, built, record, sentence
from kbench.webfacts import CATEGORIES, COUNCIL, PERMIT_SHAPE, WARDS


def judged(q, answer: str) -> str:
    return score.judge(record(answer), q.key, "web")


class OneWardTest(unittest.TestCase):
    ID = "web.one_ward"
    ASKS = re.compile(r"According to the most recent works report of (.+), by how much did spending on (.+) in the "
                      r"ward (.+) differ from what was budgeted for it\?")

    def line(self, b, report):
        """The line of a report that the question is about."""
        council, category, ward = self.ASKS.fullmatch(sentence(b.q[self.ID])).groups()
        self.assertEqual(council, COUNCIL)
        return report.wards[WARDS.index(ward)].lines[CATEGORIES.index(category)]

    def gap(self, b, report) -> int:
        line = self.line(b, report)
        return abs(line.spent_cents - line.budgeted_cents)

    def test_it_asks_how_far_spending_was_from_the_budget_in_the_newest_report(self):
        for seed in SEEDS:
            b = built(seed)
            q = b.q[self.ID]
            newest, older = b.web.reports[0], b.web.reports[1:]
            self.assertEqual((q.split, q.quick), ("dev", False))
            self.assertEqual(q.key.required, (amount(self.gap(b, newest)),), seed)
            # Wrong: the same line of each older report, which reads the same but for its figures.
            self.assertEqual(set(q.key.decoys), {amount(self.gap(b, report)) for report in older}, seed)
            self.assertEqual(len(q.key.decoys), len(older), seed)
            self.assertEqual((q.key.items, q.key.shapes), ((), ()))
            self.assertEqual(q.evidence, (web.report_path(newest.year),))

    def test_the_report_states_both_figures_and_never_their_difference(self):
        for seed in SEEDS:
            b = built(seed)
            line = self.line(b, b.web.reports[0])
            text = b.evidence(self.ID)
            self.assertIn("{} was budgeted for {}".format(fmt_amount(line.budgeted_cents), line.category), text)
            self.assertIn("and {} was spent".format(fmt_amount(line.spent_cents)), text)
            for path in b.pages:
                self.assertNotIn(fmt_amount(self.gap(b, b.web.reports[0])), b.text(path), (seed, path))

    def test_an_answer_that_shows_both_figures_is_right_and_an_older_report_is_wrong(self):
        for seed in SEEDS:
            b = built(seed)
            q = b.q[self.ID]
            line = self.line(b, b.web.reports[0])
            shown = "{} was budgeted and {} was spent, a difference of {}.".format(
                fmt_amount(line.budgeted_cents), fmt_amount(line.spent_cents), fmt_amount(q.key.required[0].value))
            self.assertEqual(judged(q, shown), "right", seed)
            self.assertEqual(judged(q, "{} was spent.".format(fmt_amount(line.spent_cents))), "incomplete", seed)
            for decoy in q.key.decoys:
                self.assertEqual(judged(q, "It differed by {}.".format(fmt_amount(decoy.value))), "wrong", seed)

    def test_the_seed_decides_the_ward_and_the_category(self):
        asked = {self.ASKS.fullmatch(sentence(built(seed).q[self.ID])).groups()[1:] for seed in SEEDS}
        self.assertGreater(len({category for category, _ in asked}), 3)
        self.assertGreater(len({ward for _, ward in asked}), 5)

    def test_a_line_whose_difference_is_whole_or_the_same_in_two_years_is_never_asked_about(self):
        b = built(11)
        newest, older = b.web.reports[0], b.web.reports[1]

        def with_lines(report, change):
            return replace(report, wards=tuple(replace(ward, lines=tuple(change(line) for line in ward.lines))
                                               for ward in report.wards))

        # Every line spent exactly AUD 100 more than its budget: no difference has cents.
        whole = with_lines(newest, lambda line: replace(line, spent_cents=line.budgeted_cents + 10000))
        with self.assertRaisesRegex(Unsatisfiable, r"web\.one_ward: no line of the newest report"):
            families.one_ward(b.graph, replace(b.web, reports=(whole,) + b.web.reports[1:]), b.pages)
        # The report before has, line by line, the newest one's difference.
        twin = replace(older, wards=tuple(
            replace(ward, lines=tuple(replace(line, spent_cents=line.budgeted_cents + abs(new.spent_cents - new.budgeted_cents))
                                      for line, new in zip(ward.lines, now.lines)))
            for ward, now in zip(older.wards, newest.wards)))
        with self.assertRaisesRegex(Unsatisfiable, r"web\.one_ward: no line of the newest report"):
            families.one_ward(b.graph, replace(b.web, reports=(newest, twin, b.web.reports[2])), b.pages)


class PermitsOfTest(unittest.TestCase):
    ID = "web.permits_of"
    ASKS = re.compile(r"What are the operating permit numbers of the operators of the (.+) at (.+), the (.+) at (.+) "
                      r"and the (.+) at (.+)\?")

    def marks(self, b) -> list:
        """The three landmarks the question names, in its order."""
        found = self.ASKS.fullmatch(sentence(b.q[self.ID])).groups()
        by_place = {mark.place: mark for mark in b.web.landmarks}
        marks = [by_place[place] for place in found[1::2]]
        self.assertEqual([mark.kind for mark in marks], list(found[0::2]))
        return marks

    def test_it_asks_for_the_permits_of_the_operators_of_three_landmarks(self):
        for seed in SEEDS:
            b = built(seed)
            q = b.q[self.ID]
            marks = self.marks(b)
            operators = [mark.operator for mark in marks]
            self.assertEqual(len(set(operators)), 3, seed)
            permit = {o.org: o.permit for o in b.web.operators}
            self.assertEqual((q.split, q.quick), ("dev", False))
            self.assertEqual({v.value for v in q.key.items}, {permit[org] for org in operators}, seed)
            self.assertEqual({v.value for v in q.key.decoys}, set(permit.values()) - {permit[org] for org in operators})
            self.assertEqual((q.key.required, q.key.shapes), ((), (PERMIT_SHAPE,)))
            # No operator is named: each is found on its landmark's page.
            for org in operators:
                self.assertNotIn(org.name, q.text)

    def test_it_rests_on_three_landmark_pages_and_three_about_pages_that_state_what_it_needs(self):
        for seed in SEEDS:
            b = built(seed)
            q = b.q[self.ID]
            marks = self.marks(b)
            self.assertEqual(q.evidence, tuple(web.landmark_path(m.place) for m in marks)
                             + tuple(web.about_path(m.operator.key) for m in marks), seed)
            for mark in marks:
                self.assertIn("It is operated by {}.".format(mark.operator.name), b.text(web.landmark_path(mark.place)))
            for value in q.key.items:
                self.assertEqual(sum("permit number is {}.".format(value.value) in b.text(path)
                                     for path in q.evidence), 1, seed)

    def test_three_are_right_two_partial_one_incomplete_and_another_operators_wrong(self):
        b = built(11)
        q = b.q[self.ID]
        permits = sorted(v.value for v in q.key.items)
        self.assertEqual(judged(q, "They are {}, {} and {}.".format(*permits)), "right")
        self.assertEqual(judged(q, "They are {} and {}.".format(*permits[:2])), "partial")
        self.assertEqual(judged(q, "One is {}.".format(permits[0])), "incomplete")
        other = q.key.decoys[0].value
        self.assertEqual(judged(q, "They are {}, {}, {} and {}.".format(*permits, other)), "wrong")
        self.assertEqual(judged(q, "They are {}, {}, {} and ZZ-0000-Z.".format(*permits)), "wrong")
        named = "; ".join("{} holds {}".format(o.org.name, o.permit) for o in b.web.operators
                          if Value("id", o.permit) in q.key.items)
        self.assertEqual(judged(q, named + "."), "right")

    def test_the_seed_decides_the_landmarks(self):
        self.assertGreater(len({tuple(m.place for m in self.marks(built(seed))) for seed in SEEDS}), 20)

    def test_fewer_than_three_operators_with_a_landmark_give_no_question(self):
        b = built(11)
        one = b.web.landmarks[0].operator
        with self.assertRaisesRegex(Unsatisfiable, r"web\.permits_of: fewer than three operators run a landmark"):
            families.permits_of(b.graph, replace(b.web, landmarks=tuple(
                replace(mark, operator=one) for mark in b.web.landmarks)), b.pages)


class TogetherTest(unittest.TestCase):
    def test_the_two_are_asked_after_the_eight(self):
        b = built(11)
        self.assertEqual([q.id for q in b.asked][8:], ["web.one_ward", "web.permits_of"])
        self.assertEqual(b.asked[8:], [families.one_ward(b.graph, b.web, b.pages),
                                       families.permits_of(b.graph, b.web, b.pages)])


if __name__ == "__main__":
    unittest.main()
