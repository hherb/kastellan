"""Two reports held against each other: which is better, or that they cannot be told apart."""
from __future__ import annotations

import io
import json
import unittest
from contextlib import redirect_stderr, redirect_stdout

from kbench import __main__, campaign, compare, lifecycle, report, stats

from .test_campaign import RIGHT, WRONG, Case

NOTHING = "nothing of the kind"  # incomplete: 0 points


class CompareCase(Case):
    def campaign_of(self, label, seeds=(201, 202), answers=(RIGHT, RIGHT, RIGHT), **more):
        """A campaign of these seeds in a directory of runs of its own, scored and saved; its directory."""
        self.runs = self.tmp / label
        self.dir = self.runs / "20261222T010000-all-c{}".format(len(seeds))
        self.dir.mkdir(parents=True)
        self.names = {}
        for seed in seeds:
            self.run_of(seed, answers=answers, **more)
        self.describe(seeds=seeds, split=more.get("split", "dev"))
        made, reasons = campaign.report(self.dir)
        self.assertEqual(reasons, [])
        campaign.save(self.dir, made)
        return self.dir

    def compared(self, ours, theirs):
        return compare.compare(compare.load(ours), compare.load(theirs))

    def rewrite(self, directory, change):
        """Change the saved report of a directory as a dict."""
        path = directory / "report.json"
        made = json.loads(path.read_text())
        change(made)
        path.write_text(json.dumps(made))


class CompareTest(CompareCase):
    def test_a_report_against_itself_is_paired_and_cannot_be_told_apart(self):
        ours = self.campaign_of("a", answers=(RIGHT, WRONG, RIGHT))
        found = self.compared(ours, ours)
        self.assertIs(found["paired"], True)
        for row in (found["skills"]["mail"], found["overall"]):
            self.assertEqual((row["first"], row["second"], row["difference"], row["interval"], row["verdict"]),
                             (0.5, 0.5, 0.0, [0.0, 0.0], "not distinguishable"))
        self.assertEqual(found["skills"]["mail"]["questions"], [6, 6])

    def test_better_on_every_question_names_the_better_one(self):
        ours, theirs = self.campaign_of("a"), self.campaign_of("b", answers=(NOTHING, NOTHING, NOTHING))
        found = self.compared(ours, theirs)
        self.assertEqual((found["skills"]["mail"]["difference"], found["skills"]["mail"]["interval"],
                          found["skills"]["mail"]["verdict"], found["overall"]["verdict"]),
                         (1.0, [1.0, 1.0], "first", "first"))
        found = self.compared(theirs, ours)
        self.assertEqual((found["skills"]["mail"]["difference"], found["skills"]["mail"]["verdict"]), (-1.0, "second"))

    def test_the_paired_difference_is_taken_question_by_question(self):
        """Each side wrong on another question: unpaired the means are equal; paired the spread shows."""
        ours = self.campaign_of("a", answers=(RIGHT, WRONG, RIGHT))
        theirs = self.campaign_of("b", answers=(WRONG, RIGHT, RIGHT))
        found = self.compared(ours, theirs)
        differences = [[1.5, -1.5, 0.0, 1.5, -1.5, 0.0]]
        name = "compare/{}/{}/mail".format(ours.name, theirs.name)
        self.assertEqual(found["skills"]["mail"]["interval"], list(stats.interval(differences, name)))
        self.assertEqual(found["skills"]["mail"]["verdict"], "not distinguishable")

    def test_reports_of_other_worlds_are_compared_as_two_samples_and_the_text_says_so(self):
        ours, theirs = self.campaign_of("a"), self.campaign_of("b", seeds=(203, 204), answers=(RIGHT, WRONG, RIGHT))
        found = self.compared(ours, theirs)
        self.assertIs(found["paired"], False)
        expected = stats.difference([[1.0] * 6], [[1.0, -0.5, 1.0] * 2], False,
                                    "compare/{}/{}/mail".format(ours.name, theirs.name))
        self.assertEqual([found["skills"]["mail"]["difference"]] + found["skills"]["mail"]["interval"], list(expected))
        text = compare.markdown(found)
        self.assertIn("two independent samples", text)
        self.assertNotIn("question by question", text)
        self.assertIn("question by question", compare.markdown(self.compared(ours, ours)))

    def test_the_report_of_one_run_is_compared_as_well(self):
        self.campaign_of("a")
        first, second = (self.runs / self.names[seed] for seed in (201, 202))
        for run_dir in (first, second):
            report.save(run_dir, report.report(run_dir)[0])
        self.assertIs(self.compared(first, first)["paired"], True)
        self.assertIs(self.compared(first, second)["paired"], False)  # another world

    def test_the_text_has_a_row_a_skill_and_one_for_all(self):
        ours, theirs = self.campaign_of("a"), self.campaign_of("b", answers=(NOTHING, NOTHING, NOTHING))
        text = compare.markdown(self.compared(ours, theirs))
        self.assertIn("| skill | questions | first | second | difference | 95 % interval | verdict |", text)
        self.assertIn("| mail | 6 / 6 | 1.0 | 0.0 | 1.0 | 1.0 to 1.0 | first |", text)
        self.assertIn("| overall | 6 / 6 | 1.0 | 0.0 | 1.0 | 1.0 to 1.0 | first |", text)
        self.assertIn("- first: {} (model m)".format(ours.name), text)
        self.assertIn("- second: {} (model m)".format(theirs.name), text)

    def test_only_the_skills_both_asked_about_are_compared_and_the_others_are_named(self):
        ours, theirs = self.campaign_of("a"), self.campaign_of("b")

        def with_web(made):
            made["skills"]["web"] = dict(made["skills"]["mail"])
            made["questions"] += [dict(line, skill="web", id="web.q1") for line in made["questions"][:1]]

        self.rewrite(ours, with_web)
        found = self.compared(ours, theirs)
        self.assertEqual((list(found["skills"]), found["left_out"]), (["mail"], ["web"]))
        self.assertIs(found["paired"], True)  # told from the questions of the skills that are compared
        self.assertIn("not compared, since only one of the two asked about it: web", compare.markdown(found))

    def test_two_confirming_reports_are_compared_from_their_hidden_lines_and_the_text_names_no_question(self):
        ours = self.campaign_of("a", answers=(RIGHT, WRONG, RIGHT), split="test")
        theirs = self.campaign_of("b", split="test")
        found = self.compared(ours, theirs)
        self.assertEqual((found["paired"], found["skills"]["mail"]["difference"]), (True, -0.5))
        self.assertNotIn("mail.q", compare.markdown(found))
        self.assertNotIn("mail.q", json.dumps(found))
        (ours / "report-questions.json").unlink()
        with self.assertRaisesRegex(lifecycle.Refused, "report-questions.json"):
            compare.load(ours)


class RefusalTest(CompareCase):
    def test_a_directory_without_a_report_is_refused_and_told_how_to_make_one(self):
        ours = self.campaign_of("a")
        (ours / "report.json").unlink()
        with self.assertRaisesRegex(lifecycle.Refused, "holds no report.json.*kbench score"):
            compare.load(ours)
        (ours / "report.json").write_text("[]")
        with self.assertRaisesRegex(lifecycle.Refused, "holds no report.json"):
            compare.load(ours)

    def test_a_report_that_is_not_valid_is_refused(self):
        ours = self.campaign_of("a")
        self.rewrite(ours, lambda made: made.update(valid=False, not_valid_because=["x"]))
        with self.assertRaisesRegex(lifecycle.Refused, "is not valid"):
            compare.load(ours)

    def test_reports_of_different_splits_or_generator_versions_are_refused(self):
        ours = self.campaign_of("a")
        theirs = self.campaign_of("b", split="test")
        with self.assertRaisesRegex(lifecycle.Refused, "split dev.*split test"):
            self.compared(ours, theirs)
        theirs = self.campaign_of("c", generator_version=5)
        with self.assertRaisesRegex(lifecycle.Refused, "generator version 6.*generator version 5"):
            self.compared(ours, theirs)

    def test_reports_with_no_skill_in_common_are_refused(self):
        ours, theirs = self.campaign_of("a"), self.campaign_of("b")

        def as_web(made):
            made["skills"] = {"web": made["skills"]["mail"]}
            made["questions"] = [dict(line, skill="web") for line in made["questions"]]

        self.rewrite(theirs, as_web)
        with self.assertRaisesRegex(lifecycle.Refused, "no skill"):
            self.compared(ours, theirs)


class CommandTest(CompareCase):
    def test_the_command_prints_the_comparison(self):
        ours, theirs = self.campaign_of("a"), self.campaign_of("b", answers=(NOTHING, NOTHING, NOTHING))
        out, err = io.StringIO(), io.StringIO()
        with redirect_stdout(out), redirect_stderr(err):
            self.assertEqual(__main__.main(["compare", str(ours), str(theirs)]), 0)
        self.assertEqual(out.getvalue(), compare.markdown(self.compared(ours, theirs)) + "\n")
        (theirs / "report.json").unlink()
        with redirect_stdout(out), redirect_stderr(err):
            self.assertEqual(__main__.main(["compare", str(ours), str(theirs)]), 2)
        self.assertIn("kbench compare: ", err.getvalue())


if __name__ == "__main__":
    unittest.main()
