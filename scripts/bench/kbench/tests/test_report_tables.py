"""The tables of a report beside the verdicts: the intervals, what the tasks used, and the notices on them."""
from __future__ import annotations

from kbench import report, stats

from .test_report_rules import ALIVE, SKILLS, Case

USED = {"sorter_calls": 0, "sifts": 0, "sift_items": 0, "sift_looked_at": 0, "failed_planner_calls": 0,
        "not_found": {}}


class IntervalTest(Case):
    def made(self):
        made, reasons = report.report(self.dir)
        self.assertEqual(reasons, [])
        return made

    def test_each_skill_has_the_interval_of_its_points(self):
        self.answer("mail.q2", answer="AUD 999.01")  # the decoy: wrong
        self.answer("mail.q3", answer="nothing of the kind")  # incomplete
        made = self.made()
        self.assertEqual(made["skills"]["mail"]["mean_points"], round((1 - 0.5 + 0) / 3, 3))
        self.assertEqual(made["skills"]["mail"]["interval"],
                         list(stats.interval([[1.0, -0.5, 0.0]], self.dir.name + "/mail")))
        self.assertEqual(made["skills"]["web"]["interval"], [1.0, 1.0])

    def test_overall_is_the_mean_of_the_skills_means(self):
        self.answer("mail.q2", answer="AUD 999.01")
        self.answer("mail.q3", answer="AUD 999.01")
        made = self.made()
        self.assertEqual(made["overall"]["scored"], 12)
        self.assertEqual(made["overall"]["mean_points"], round((0 + 1 + 1 + 1) / 4, 3))
        groups = [[1.0, -0.5, -0.5], [1.0] * 3, [1.0] * 3, [1.0] * 3]
        self.assertEqual(made["overall"]["interval"], list(stats.interval(groups, self.dir.name + "/overall")))

    def test_a_skill_that_counts_more_questions_does_not_weigh_more(self):
        self.asked(["mail", "knowledge"])
        (self.dir / "answers" / "knowledge.q2.json").unlink()
        (self.dir / "answers" / "knowledge.q3.json").unlink()
        self.answer("mail.q1", {"mail.search": 1}, answer="AUD 999.01")
        self.answer("mail.q2", answer="AUD 999.01")
        self.answer("mail.q3", answer="AUD 999.01")
        made, _ = report.report(self.dir)  # not valid: two questions have no record
        self.assertEqual(made["overall"]["mean_points"], 0.25)  # (-0.5 + 1) / 2, not (-1.5 + 1) / 4

    def test_a_skill_without_a_scored_question_has_no_interval_and_there_is_no_overall_number(self):
        for number in (1, 2, 3):
            (self.dir / "answers" / "web.q{}.json".format(number)).unlink()
        made, reasons = report.report(self.dir)
        self.assertIn("the skill web has no scored question", reasons)
        self.assertEqual((made["skills"]["web"]["mean_points"], made["skills"]["web"]["interval"]), (None, None))
        self.assertEqual((made["overall"]["mean_points"], made["overall"]["interval"]), (None, None))
        self.assertIn("| web | 0 | 3 |", report.markdown(made))

    def test_the_skills_table_shows_the_interval_and_a_row_for_all_of_them(self):
        self.answer("mail.q2", answer="AUD 999.01")
        text = report.markdown(self.made())
        self.assertIn("| skill | scored | demanded | right | partial | incomplete | failed | wrong | mean points "
                      "| 95 % interval |", text)
        self.assertRegex(text, r"\| mail \| 3 \| 3 \| 2 \| 0 \| 0 \| 0 \| 1 \| 0\.5 \| -?[0-9.]+ to 1\.0 \|")
        self.assertRegex(text, r"\| overall \| 12 \| 12 \| 11 \| 0 \| 0 \| 0 \| 1 \| 0\.875 \| [0-9.]+ to 1\.0 \|")

    def test_a_report_of_few_questions_says_that_its_intervals_say_little(self):
        made = self.made()
        self.assertIn(report.FEW, made["notices"])
        self.assertEqual(report.FEW, "fewer than 10 questions of a skill: its interval says little, and this "
                                     "report cannot rank two models")
        self.assertFalse([n for n in made["notices"] if "no intervals" in n])
        self.assertFalse(hasattr(report, "NOTICE"))


class EffortTest(Case):
    def test_what_the_tasks_of_a_skill_used_is_added_up(self):
        self.answer("plans.q1", {"mail.search": 2, "python.exec": 1}, {"mail.search": 1}, seconds=10.5,
                    usage=dict(USED, sorter_calls=20, sifts=1, sift_items=20, sift_looked_at=20))
        self.answer("plans.q2", {"web.fetch": 2, "web.research": 1}, seconds=4.25, planner_calls=5,
                    usage=dict(USED, failed_planner_calls=2, not_found={"web.fetch": 1}))
        self.answer("plans.q3", {"python.exec": 3}, seconds=1.0, state="timed_out", usage=dict(USED))
        made, _ = report.report(self.dir)
        self.assertEqual(made["effort"]["plans"], {
            "seconds": 15.8, "planner_calls": 9, "sorter_calls": 20, "tool_calls": 9, "failed_tool_calls": 1,
            "failed_planner_calls": 2, "timed_out": 1,
            "used": {"python.exec": 2, "web.research": 1, "sift": 1, "not found": 1}})
        text = report.markdown(made)
        self.assertIn("## Effort", text)
        self.assertIn("| skill | seconds | planner calls | sorter calls | tool calls | failed tool calls | "
                      "failed planner calls | timed out | python.exec | web.research | sift | not found |", text)
        self.assertIn("| plans | 15.8 | 9 | 20 | 9 | 1 | 2 | 1 | 2 | 1 | 1 | 1 |", text)

    def test_a_record_that_does_not_say_what_was_used_leaves_those_numbers_open(self):
        """Not 0: nothing is known of it. The records of this case are of a run without audit rows."""
        made, _ = report.report(self.dir)
        effort = made["effort"]["mail"]
        self.assertEqual((effort["sorter_calls"], effort["failed_planner_calls"]), (None, None))
        self.assertEqual(effort["used"], {"python.exec": 0, "web.research": 0, "sift": None, "not found": None})
        self.assertEqual((effort["tool_calls"], effort["planner_calls"]), (2, 6))
        self.assertIn("| mail | 3.0 | 6 | - | 2 | 0 | - | 0 | 0 | 0 | - | - |", report.markdown(made))

    def test_the_questions_table_has_the_sorters_calls_and_the_pages_not_found(self):
        self.answer("web.q2", {"web.fetch": 3}, usage=dict(USED, sorter_calls=7, not_found={"web.fetch": 2}))
        text = report.markdown(report.report(self.dir)[0])
        self.assertIn("| question | verdict | points | state | seconds | planner calls | sorter calls | dispatches "
                      "| tool calls | not found |", text)
        self.assertIn("| web.q2 | right | 1.0 | completed | 1.0 | 2 | 7 | 1 | web.fetch 3 | 2 |", text)
        self.assertIn("| web.q1 | right | 1.0 | completed | 1.0 | 2 | - | 1 | - | - |", text)

    def test_there_is_a_row_of_effort_for_each_skill_asked_in_the_order_asked(self):
        made, _ = report.report(self.dir)
        self.assertEqual(list(made["effort"]), list(SKILLS))
        self.assertEqual(sum(ALIVE["plans"][2].values()), 2)
