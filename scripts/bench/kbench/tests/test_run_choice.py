"""Which questions a run asks, and the `run` command's own refusals."""
from __future__ import annotations

import io
import json
import os
import unittest
from contextlib import redirect_stderr, redirect_stdout

from kbench import __main__, lifecycle, runner
from kbench.runner import select

from .runs import KNOWLEDGE, PLANS, QUESTIONS, WEB, WORLD, Case


class SelectTest(unittest.TestCase):
    def ids(self, size, split):
        return [q.id[5:] for q in select(QUESTIONS, size, split)]

    def both(self, size, split, skills=None):
        return [q.id for q in select(WEB[:2] + QUESTIONS + WEB[2:], size, split, skills)]

    def test_the_sizes(self):
        every = {"mail": None, "web": None, "knowledge": None, "plans": None}
        self.assertEqual(runner.SIZES, {"quick": {"mail": 3, "web": 3, "knowledge": 3, "plans": 3},
                                        "all": every, "full": every})
        self.assertEqual(runner.SKILLS, ("mail", "web", "knowledge", "plans"))

    def test_quick_takes_three_of_each_of_the_four_skills_in_the_order_of_the_size(self):
        every = PLANS + KNOWLEDGE + WEB + QUESTIONS
        self.assertEqual([q.id for q in select(every, "quick", "dev")], [
            "mail.one", "mail.two", "mail.three", "web.page", "web.pages", "web.sites",
            "knowledge.number", "knowledge.zone", "knowledge.sum", "plans.both", "plans.alias", "plans.dead"])
        self.assertEqual([q.id for q in select(every, "quick", "dev", ["knowledge"])],
                         ["knowledge.number", "knowledge.zone", "knowledge.sum"])
        self.assertEqual([q.id for q in select(every, "all", "test", ["plans", "knowledge"])],
                         ["knowledge.none", "plans.pdf"])

    def test_quick_takes_three_quick_questions_of_each_skill_mail_first(self):
        self.assertEqual(self.both("quick", "dev"), ["mail.one", "mail.two", "mail.three",
                                                     "web.page", "web.pages", "web.sites"])
        self.assertEqual(self.both("quick", "test"), [])

    def test_all_takes_every_question_of_the_split_skill_by_skill(self):
        self.assertEqual(self.both("all", "test"), ["mail.held", "web.gone"])
        self.assertEqual(self.both("all", "dev"), ["mail.one", "mail.two", "mail.slow", "mail.three", "mail.four",
                                                   "web.page", "web.pages", "web.long", "web.sites", "web.more"])

    def test_full_asks_of_one_world_what_all_asks(self):
        """What makes it the full size is the number of worlds, which `bench` sees to."""
        for split in ("dev", "test", "both"):
            self.assertEqual(self.both("full", split), self.both("all", split))
        self.assertEqual(self.both("full", "dev", ["web"]), self.both("all", "dev", ["web"]))

    def test_only_the_skills_named_are_asked_about_in_the_order_of_the_size(self):
        self.assertEqual(self.both("quick", "dev", ["web"]), ["web.page", "web.pages", "web.sites"])
        self.assertEqual(self.both("quick", "dev", ("mail",)), ["mail.one", "mail.two", "mail.three"])
        self.assertEqual(self.both("quick", "dev", ["web", "mail", "web"]), self.both("quick", "dev"))
        self.assertEqual(self.both("all", "test", ["web"]), ["web.gone"])
        self.assertEqual(self.both("all", "both", []), [])
        self.assertEqual(runner.skills_of("quick", None), ("mail", "web", "knowledge", "plans"))
        self.assertEqual(runner.skills_of("quick", ["plans", "mail"]), ("mail", "plans"))
        self.assertEqual(runner.skills_of("all", ["web", "calendar"]), ("web",))

    def test_select_quick_takes_the_three_quick_mail_questions(self):
        self.assertEqual(self.ids("quick", "dev"), ["one", "two", "three"])
        self.assertEqual(self.ids("quick", "test"), [])

    def test_select_all_takes_every_question_of_the_split(self):
        self.assertEqual(self.ids("all", "dev"), ["one", "two", "slow", "three", "four"])
        self.assertEqual(self.ids("all", "test"), ["held"])
        self.assertEqual(self.ids("all", "both"), [q.id[5:] for q in QUESTIONS])


class CommandTest(Case):
    def test_run_then_score_by_default_takes_the_newest(self):
        """The two commands together, with only `runner.run` faked."""
        (self.p.worlds / WORLD / "manifest.json").write_text('{"seed": 5}')
        (self.p.run / lifecycle.INSTANCE_FILE).write_text(json.dumps(
            {"world_key": WORLD, "world_dir": str(self.p.worlds / WORLD)}))
        runs = self.tmp / "runs"
        calls = []

        def fake(p, world_dir, run_dir, size, split, resume, skills, purpose, alike, say):
            self.assertIsNone(purpose)
            calls.append((world_dir.name, run_dir.parent, size, split, resume, skills))
            return 0

        self.patch(os, "environ", dict(self.env, KBENCH_RUNS=str(runs)))
        self.patch(runner, "run", fake)
        out, err = io.StringIO(), io.StringIO()
        with redirect_stdout(out), redirect_stderr(err):
            self.assertEqual(__main__.main(["run", "--size", "quick"]), 0)
            self.assertEqual(__main__.main(["score"]), 2)
        self.assertEqual(calls, [(WORLD, runs, "quick", "dev", False, None)])
        self.assertRegex(out.getvalue(), r"runs/\d{8}T\d{6}-quick-s5\n$")
        self.assertIn("there is no run in", err.getvalue())

        # The skills named go to the runner as they were given; one it does not know is refused.
        with redirect_stdout(io.StringIO()), redirect_stderr(err):
            self.assertEqual(__main__.main(["run", "--size", "all", "--skill", "web", "--skill", "mail"]), 0)
            with self.assertRaises(SystemExit):
                __main__.main(["run", "--size", "all", "--skill", "calendar"])
            self.assertEqual(__main__.main(["run", "--size", "quick", "--skill", "knowledge", "--skill", "plans"]), 0)
        self.assertIn("invalid choice: 'calendar'", err.getvalue())
        self.assertEqual(calls[1:], [(WORLD, runs, "all", "dev", False, ["web", "mail"]),
                                     (WORLD, runs, "quick", "dev", False, ["knowledge", "plans"])])

        for name in ("20261222T01-quick-s5", "20261222T02-quick-s5"):
            (runs / name).mkdir(parents=True)
            (runs / name / "run.json").write_text(json.dumps({
                "run_id": name, "world_key": WORLD, "world_dir": "/none", "marker_at_start": WORLD,
                "questions": [], "demanded": {"mail": 3}, "commit": None, "dirty": None}))
        with redirect_stdout(io.StringIO()), redirect_stderr(err):
            self.assertEqual(__main__.main(["score"]), 1)
        self.assertEqual([path.parent.name for path in runs.glob("*/report.md")], ["20261222T02-quick-s5"])
        self.assertIn("not valid: no task reached", err.getvalue())


if __name__ == "__main__":
    unittest.main()
