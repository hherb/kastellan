"""What makes a report not valid for a skill: a tool that was dead, and a memory that was not there."""
from __future__ import annotations

import json
import tempfile
import unittest
from dataclasses import asdict
from pathlib import Path

from kbench import report, score
from kbench.families import Key, Question, Value

KEY = Key(required=(Value("amount", 128437),), decoys=(Value("amount", 99901),), items=())
WORLD = "s1-20261222-m50-g6"
SKILLS = ("mail", "web", "knowledge", "plans")
# The calls of a run in which every tool was alive: question by question, per skill.
ALIVE = {"mail": [{"mail.search": 2}, {}, {}], "web": [{}, {"web.fetch": 1}, {}], "knowledge": [{}, {}, {}],
         "plans": [{"mail.get_message": 1}, {"python.exec": 1}, {"web.search": 1, "web.fetch": 1}]}
LINES = 8


class Case(unittest.TestCase):
    """A run of three questions of each of four skills, every one answered rightly."""

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.world = Path(tmp.name) / "worlds" / WORLD
        self.world.mkdir(parents=True)
        self.dir = Path(tmp.name) / "20261222T010203-quick-s1"
        (self.dir / "answers").mkdir(parents=True)
        questions = [Question("{}.q{}".format(skill, n), skill, skill + ".family", "dev", True, "What?", KEY, ())
                     for skill in SKILLS for n in (1, 2, 3)]
        (self.world / "questions.json").write_text(json.dumps([asdict(q) for q in questions]))
        self.asked(SKILLS)
        for skill in SKILLS:
            self.calls(skill, ALIVE[skill])

    def asked(self, skills, **more):
        """Write `run.json` for a run of these skills; `more` changes or (with None) leaves out an entry."""
        run = {"run_id": self.dir.name, "world_key": WORLD, "world_dir": str(self.world), "marker_at_start": WORLD,
               "size": "quick", "split": "dev", "skills": list(skills), "demanded": {skill: 3 for skill in skills},
               "questions": ["{}.q{}".format(skill, n) for skill in skills for n in (1, 2, 3)],
               "model": "m", "settings": {}, "live_mode": "stop-live", "live_was_active": True, "commit": "abc",
               "dirty": False, "memory_lines": LINES, "memory_sha256": "d"}
        run.update(more)
        (self.dir / "run.json").write_text(json.dumps({k: v for k, v in run.items() if v is not None}))

    def answer(self, ident, calls=None, failed=None, **changes):
        record = {"question_id": ident, "task_id": 1, "state": "completed", "answer": "AUD 1,284.37", "exit_code": 0,
                  "seconds": 1.0, "planner_calls": 2, "dispatch_calls": 1, "tool_calls": calls or {},
                  "failed_tool_calls": failed or {}, "marker": WORLD, "l1_seeded": LINES, "l1_rendered": LINES}
        record.update(changes)
        (self.dir / "answers" / (ident + ".json")).write_text(
            json.dumps({k: v for k, v in record.items() if v != "left out"}))

    def calls(self, skill, calls, failed=None):
        """The three records of a skill, each with its calls and, of those, the ones that failed."""
        for number, called in enumerate(calls, 1):
            self.answer("{}.q{}".format(skill, number), called, (failed or [{}] * 3)[number - 1])

    def reasons(self) -> list:
        made, reasons = report.report(self.dir)
        self.assertEqual((made["valid"], made["not_valid_because"]), (not reasons, reasons))
        return reasons


class DeadToolTest(Case):
    """A skill whose tools never answered was not measured, whatever the answers say."""

    def test_with_every_tool_alive_the_report_is_valid(self):
        self.assertEqual(self.reasons(), [])
        made, _ = report.report(self.dir)
        self.assertEqual({skill: made["skills"][skill]["mean_points"] for skill in SKILLS}, dict.fromkeys(SKILLS, 1.0))

    def test_the_tools_a_skill_needs(self):
        self.assertEqual(score.TOOLS, {"mail": ("mail.",), "web": ("web.",), "plans": ("mail.", "web.")})
        # A look is demanded of fewer skills than a live tool: a plans question always has an answer.
        self.assertEqual(score.LOOKS, {"mail": ("mail.",), "web": ("web.",)})

    def test_a_skill_answered_without_one_call_to_its_tool_is_not_measured(self):
        for skill, tool in (("mail", "mail."), ("web", "web.")):
            self.asked([skill, "knowledge"])  # no other skill's record can show the tool alive
            for calls in ([{}, {}, {}], [{"python.exec": 2}, {}, {}], [None, {}, {}], [{tool + "x": 0}, {}, {}]):
                self.calls(skill, calls)
                self.assertEqual(self.reasons(), [score.DEAD.format(skill, tool)], (skill, calls))
            self.calls(skill, ALIVE[skill])

    def test_calls_that_all_failed_do_not_show_that_a_tool_was_alive(self):
        """A dead server: every call is made, recorded and failed."""
        self.asked(["mail", "knowledge"])
        self.calls("mail", [{"mail.search": 2}, {"mail.get_message": 1}, {}],
                   failed=[{"mail.search": 2}, {"mail.get_message": 1}, {}])
        self.assertEqual(self.reasons(), [score.DEAD.format("mail", "mail.")])
        # One call that went through is enough, whatever else failed.
        self.calls("mail", [{"mail.search": 2}, {"mail.get_message": 1}, {}],
                   failed=[{"mail.search": 1}, {"mail.get_message": 1}, {}])
        self.assertEqual(self.reasons(), [])

    def test_the_reason_names_the_skill_and_the_tools_and_no_question(self):
        self.asked(["mail"])
        self.calls("mail", [{}, {}, {}])
        (reason,) = self.reasons()
        self.assertEqual(reason, "no mail question was answered with a call that went through to a `mail.*` tool, "
                                 "so the answers say nothing about the skill mail; see the daemon's log for the "
                                 "tools it had")
        self.assertIn("- " + reason, report.markdown(report.report(self.dir)[0]))

    def test_the_plans_need_the_mail_and_the_web_alive(self):
        self.asked(["knowledge", "plans"])  # so that only the plans records can show a tool alive
        mail, web = score.DEAD.format("plans", "mail."), score.DEAD.format("plans", "web.")
        for calls, wanted in (
                ([{"mail.search": 1}, {}, {}], [web]),
                ([{}, {"web.research": 1}, {}], [mail]),
                ([{}, {}, {}], [mail, web]),
                ([{"python.exec": 3}, {}, {}], [mail, web]),
                ([{"mail.search": 1, "web.fetch": 1}, {}, {}], []),
                ([{"mail.search": 1}, {}, {"web.fetch": 1}], [])):
            self.calls("plans", calls)
            self.assertEqual(self.reasons(), wanted, calls)
        self.calls("plans", [{"mail.search": 1}, {"web.fetch": 1}, {}], failed=[{}, {"web.fetch": 1}, {}])
        self.assertEqual(self.reasons(), [web])

    def test_a_call_made_for_a_question_of_another_skill_shows_the_tool_alive(self):
        """Whether a tool answered is a fact of the instance, not of a skill (issue 1102, item 2). With one
        plans question in a run, a model that never reached the web would otherwise make the whole report
        not valid, where it should score nothing on that question."""
        self.calls("plans", [{}, {}, {}])
        # The mail and web questions reached both tools; the plans questions reached neither.
        self.assertEqual(self.reasons(), [])
        self.calls("web", [{}, {}, {}])
        self.calls("plans", [{"web.fetch": 1, "mail.search": 1}, {}, {}])
        self.assertEqual(self.reasons(), [])

    def test_a_tool_that_no_record_of_the_run_reached_was_dead_for_every_skill_that_needs_it(self):
        self.calls("web", [{}, {}, {}])
        self.calls("plans", [{"mail.search": 1}, {}, {}])
        self.assertEqual(self.reasons(), [score.DEAD.format("web", "web."), score.DEAD.format("plans", "web.")])
        # A page that was not there is an answer of the server: the tool is alive.
        self.answer("web.q1", {"web.fetch": 1}, usage={"not_found": {"web.fetch": 1}})
        self.assertEqual(self.reasons(), [])

    def test_knowledge_needs_no_tool(self):
        self.asked(["knowledge"])
        self.assertEqual(self.reasons(), [])

    def test_a_skill_that_was_not_asked_about_gives_no_reason(self):
        for skill in SKILLS:
            self.calls(skill, [{}, {}, {}])
        self.assertEqual(len(self.reasons()), 4)
        self.asked(["mail"])
        self.assertEqual(self.reasons(), [score.DEAD.format("mail", "mail.")])
        self.asked(["knowledge", "plans"])
        self.assertEqual(self.reasons(), [score.DEAD.format("plans", "mail."), score.DEAD.format("plans", "web.")])


class NoMemoryTest(Case):
    """A knowledge or plans question that was planned without the world's memory was not asked."""

    def test_a_plan_that_was_given_fewer_lines_than_the_world_has_makes_the_report_not_valid(self):
        self.answer("plans.q2", ALIVE["plans"][1], l1_rendered=7)
        self.assertEqual(self.reasons(), [score.NO_MEMORY.format("plans.q2", 7, LINES)])
        self.answer("knowledge.q1", l1_rendered=0)
        self.assertEqual(self.reasons(), [score.NO_MEMORY.format("knowledge.q1", 0, LINES),
                                          score.NO_MEMORY.format("plans.q2", 7, LINES)])

    def test_the_reason_names_the_question_and_the_two_numbers(self):
        self.answer("knowledge.q3", l1_rendered=5)
        (reason,) = self.reasons()
        self.assertEqual(reason, "knowledge.q3 was planned with 5 of the world's 8 memory lines in the prompt, so "
                                 "its answer says nothing about what the agent was told to remember")

    def test_more_lines_than_the_world_has_are_not_the_worlds_memory_either(self):
        self.answer("knowledge.q1", l1_rendered=9)
        (reason,) = self.reasons()
        self.assertEqual(reason, "knowledge.q1 was planned with 9 memory lines in the prompt where the world has 8, "
                                 "so something else was in the agent's memory")
        self.assertEqual(reason, score.OTHER_MEMORY.format("knowledge.q1", 9, LINES))

    def test_an_answer_of_which_it_cannot_be_told_is_not_valid(self):
        for rendered in (None, "left out"):
            self.answer("plans.q1", ALIVE["plans"][0], l1_rendered=rendered)
            self.assertEqual(self.reasons(), [score.NO_MEMORY.format("plans.q1", "an unknown number", LINES)])

    def test_a_task_that_ended_before_any_plan_was_made_says_nothing_of_the_memory(self):
        for state in ("failed", "timed_out", "parked", "cancelled"):
            self.answer("knowledge.q1", state=state, l1_rendered=None)
            self.assertEqual(self.reasons(), [], state)
        # One that did plan, with too little, counts however it ended.
        self.answer("knowledge.q1", state="timed_out", l1_rendered=3)
        self.assertEqual(self.reasons(), [score.NO_MEMORY.format("knowledge.q1", 3, LINES)])

    def test_the_rule_is_for_the_skills_whose_keys_rest_on_memory(self):
        self.answer("mail.q1", ALIVE["mail"][0], l1_rendered=0)
        self.answer("web.q2", ALIVE["web"][1], l1_rendered=None)
        self.assertEqual(self.reasons(), [])

    def test_a_run_from_before_there_was_a_memory_is_reported_as_it_was(self):
        for skill in SKILLS:
            for number, called in enumerate(ALIVE[skill], 1):
                self.answer("{}.q{}".format(skill, number), called, l1_rendered="left out", l1_seeded="left out")
        self.asked(SKILLS, memory_lines=None, memory_sha256=None)
        self.assertEqual(self.reasons(), [])
        # Whatever a record of such a run says: there is no number of lines to hold it against.
        self.answer("plans.q1", ALIVE["plans"][0], l1_rendered=0)
        self.assertEqual(self.reasons(), [])
        self.answer("plans.q1", ALIVE["plans"][0], l1_rendered="left out", l1_seeded="left out")
        # The same records under a run that says how many lines there were: none of them can be told.
        self.asked(SKILLS)
        self.assertEqual(len(self.reasons()), 6)

    def test_a_world_without_lines_needs_none(self):
        self.asked(SKILLS, memory_lines=0)
        self.assertEqual(len(self.reasons()), 6)
        for skill in ("knowledge", "plans"):
            for number, called in enumerate(ALIVE[skill], 1):
                self.answer("{}.q{}".format(skill, number), called, l1_rendered=0)
        self.assertEqual(self.reasons(), [])


class MarkdownTest(Case):
    def test_there_is_a_row_for_each_of_the_four_skills_in_the_order_asked(self):
        made, reasons = report.report(self.dir)
        self.assertEqual((reasons, list(made["skills"])), ([], list(SKILLS)))
        text = report.markdown(made)
        rows = [line.split(" | ")[0][2:] for line in text.split("\n") if line.endswith("| 1.0 | 1.0 to 1.0 |")]
        self.assertEqual(rows, list(SKILLS) + ["overall"])
        for skill in SKILLS:
            self.assertIn("| {} | 3 | 3 | 3 | 0 | 0 | 0 | 0 | 1.0 |".format(skill), text)
        self.assertEqual(len([line for line in text.split("\n") if ".q" in line]), 12)


if __name__ == "__main__":
    unittest.main()
