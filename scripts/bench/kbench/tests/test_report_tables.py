"""The tables of a report beside the verdicts: the intervals, what the tasks used, and the notices on them."""
from __future__ import annotations

import io
import json
import os
from contextlib import redirect_stderr, redirect_stdout

from kbench import __main__, report, stats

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

    def test_each_skills_interval_is_drawn_under_the_skills_own_name(self):
        """Two skills with the same points are not given the same resamples: the draws are named
        for the report and the skill."""
        points = [1, 0, 1, 1, 0, -0.5, 0.5, 1, 0, 0, 1, -0.5, 1]
        lines = [{"skill": skill, "points": p, "verdict": "right"} for skill in ("mail", "web") for p in points]
        skills, overall, _ = report.summarise(lines, {"mail": 13, "web": 13}, "r")
        for skill in ("mail", "web"):
            self.assertEqual(skills[skill]["interval"], list(stats.interval([points], "r/" + skill)))
        self.assertNotEqual(skills["mail"]["interval"], skills["web"]["interval"])
        self.assertEqual(overall["interval"], list(stats.interval([points, points], "r/overall")))

    def test_ten_scored_questions_of_a_skill_are_enough_and_nine_are_few(self):
        self.assertEqual(report._ENOUGH, 10)
        self.assertFalse(report._few({"mail": {"scored": 10}, "web": {"scored": 0}}))
        self.assertTrue(report._few({"mail": {"scored": 10}, "web": {"scored": 9}}))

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


class HiddenLinesTest(Case):
    """A run that confirms (`test`, or `both`, which holds the `test` questions) shows numbers only.

    Whoever tunes reads the report. A verdict beside a question's name would tell them which `test`
    question to tune for, and the questions would stop being a check on the tuning.
    """

    def confirming(self, split="test"):
        self.asked(SKILLS, split=split)
        self.answer("mail.q2", answer="AUD 999.01")  # wrong: a verdict worth hiding
        made, reasons = report.report(self.dir)
        self.assertEqual(reasons, [])
        return made

    def test_the_markdown_of_a_confirming_run_has_the_numbers_and_no_question(self):
        for split in ("test", "both"):
            made = self.confirming(split)
            self.assertIs(made["questions_hidden"], True)
            text = report.markdown(made)
            self.assertIn("| mail | 3 | 3 | 2 | 0 | 0 | 0 | 1 | 0.5 |", text)
            self.assertIn("## Effort", text)
            self.assertNotIn("mail.q", text)
            self.assertNotIn("| question |", text)
            self.assertIn("report-questions.json", text)

    def test_the_saved_report_has_no_line_and_the_lines_are_in_a_file_of_their_own(self):
        made = self.confirming()
        report.save(self.dir, made)
        self.assertNotIn("mail.q", (self.dir / "report.md").read_text())
        saved = json.loads((self.dir / "report.json").read_text())
        self.assertEqual((saved["questions"], saved["questions_hidden"]), ([], True))
        self.assertEqual(saved["skills"], made["skills"])
        self.assertNotIn("mail.q", (self.dir / "report.json").read_text())
        lines = json.loads((self.dir / "report-questions.json").read_text())
        self.assertEqual([line["id"] for line in lines], ["{}.q{}".format(s, n) for s in SKILLS for n in (1, 2, 3)])
        self.assertEqual(lines[1]["verdict"], "wrong")
        self.assertEqual(os.stat(self.dir / "report-questions.json").st_mode & 0o777, 0o600)
        self.assertEqual(len(made["questions"]), 12)  # what was given is not changed by saving it

    def test_what_score_prints_of_a_confirming_run_names_no_question(self):
        self.confirming()
        out, err = io.StringIO(), io.StringIO()
        with redirect_stdout(out), redirect_stderr(err):
            self.assertEqual(__main__.main(["score", str(self.dir)]), 0)
        self.assertIn("| mail | 3 | 3 |", out.getvalue())
        self.assertNotIn("mail.q", out.getvalue() + err.getvalue())

    def test_a_dev_report_is_as_it_was(self):
        made, _ = report.report(self.dir)
        self.assertIs(made["questions_hidden"], False)
        report.save(self.dir, made)
        self.assertIn("| mail.q1 | right |", (self.dir / "report.md").read_text())
        self.assertEqual(len(json.loads((self.dir / "report.json").read_text())["questions"]), 12)
        self.assertFalse((self.dir / "report-questions.json").exists())

    def test_a_report_made_again_as_dev_leaves_no_old_file_of_lines(self):
        """Never by kbench itself; but a file of lines beside a report that shows them would be taken for its own."""
        report.save(self.dir, self.confirming())
        self.asked(SKILLS)
        report.save(self.dir, report.report(self.dir)[0])
        self.assertFalse((self.dir / "report-questions.json").exists())
