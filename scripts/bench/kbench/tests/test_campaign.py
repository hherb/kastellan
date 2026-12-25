"""A campaign: the runs of several worlds, reported as one."""
from __future__ import annotations

import io
import json
import os
import tempfile
import unittest
from contextlib import redirect_stderr, redirect_stdout
from dataclasses import asdict
from pathlib import Path
from unittest import mock

from kbench import __main__, campaign, report, stats
from kbench.families import Key, Question, Value

KEY = Key(required=(Value("amount", 128437),), decoys=(Value("amount", 99901),), items=())
RIGHT, WRONG = "AUD 1,284.37", "AUD 999.01"


class Case(unittest.TestCase):
    """A directory of runs with a campaign of the seeds 201 and 202 in it: three mail questions a world."""

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.tmp = Path(tmp.name)
        self.runs = self.tmp / "runs"
        self.dir = self.runs / "20261222T010000-all-c2"
        self.dir.mkdir(parents=True)
        self.names = {}
        for seed in (201, 202):
            self.run_of(seed)
        self.describe()

    def describe(self, seeds=(201, 202), **more):
        described = {"campaign_id": self.dir.name, "size": "all", "split": "dev", "skills": ["mail"],
                     "seeds": list(seeds), "anchor": "2026-12-22", "mail_size": 50, "purpose": "trying",
                     "live_mode": "stop-live", "hours": None, "started": "2026-12-22T01:00:00Z",
                     "runs": {str(seed): name for seed, name in self.names.items()}, "not_run": {}}
        described.update(more)
        campaign.write(self.dir, described)

    def run_of(self, seed, answers=(RIGHT, RIGHT, RIGHT), **more):
        """A whole run of the world of this seed; `more` changes entries of its `run.json`."""
        key = "s{}-20261222-m50-g6".format(seed)
        world = self.tmp / "worlds" / key
        world.mkdir(parents=True, exist_ok=True)
        questions = [Question("mail.q{}".format(n), "mail", "mail.family", "dev", True, "What?", KEY, ())
                     for n in (1, 2, 3)]
        (world / "questions.json").write_text(json.dumps([asdict(q) for q in questions]))
        run_dir = self.runs / "20261222T0101{:02d}-all-s{}".format(seed % 100, seed)
        (run_dir / "answers").mkdir(parents=True, exist_ok=True)
        run = {"run_id": run_dir.name, "world_key": key, "world_dir": str(world), "marker_at_start": key,
               "size": "all", "split": "dev", "skills": ["mail"], "demanded": {"mail": 3},
               "questions": [q.id for q in questions], "model": "m", "model_digest": "d" * 64, "settings": {},
               "live_mode": "stop-live", "live_was_active": True, "commit": "abc", "dirty": False,
               "memory_lines": 8, "memory_sha256": "mem", "questions_sha256": None, "generator_version": 6,
               "tool_sha256": "tool", "binaries_sha256": {"kastellan": "b1"}, "prompts_sha256": {"a.md": "p1"}}
        run.update(more)
        (run_dir / "run.json").write_text(json.dumps(run))
        for number, answer in enumerate(answers, 1):
            record = {"question_id": "mail.q{}".format(number), "task_id": number, "state": "completed",
                      "answer": answer, "exit_code": 0, "seconds": 2.0, "planner_calls": 2, "dispatch_calls": 1,
                      "tool_calls": {"mail.search": 1}, "failed_tool_calls": {}, "marker": key, "l1_seeded": 8,
                      "l1_rendered": 8}
            (run_dir / "answers" / "mail.q{}.json".format(number)).write_text(json.dumps(record))
        self.names[seed] = run_dir.name
        return run_dir

    def made(self):
        made, reasons = campaign.report(self.dir)
        self.assertEqual(reasons, [])
        self.assertTrue(made["valid"])
        return made

    def reasons(self):
        made, reasons = campaign.report(self.dir)
        self.assertEqual((made["valid"], made["not_valid_because"]), (not reasons, reasons))
        return reasons


class FilesTest(Case):
    def test_a_campaigns_directory_says_when_it_began_its_size_and_how_many_worlds(self):
        self.assertEqual(campaign.new_dir(self.runs, "full", [11, 12, 13], clock=lambda: 0),
                         self.runs / "19700101T000000-full-c3")

    def test_what_is_written_is_read_again(self):
        self.assertEqual(campaign.FILE, "campaign.json")
        found = campaign.read(self.dir)
        self.assertEqual((found["seeds"], found["runs"]["201"]), ([201, 202], self.names[201]))
        self.assertEqual(os.stat(self.dir / campaign.FILE).st_mode & 0o777, 0o600)

    def test_a_directory_without_the_file_is_no_campaign(self):
        (self.dir / campaign.FILE).unlink()
        self.assertFalse(campaign.is_one(self.dir))
        with self.assertRaises(report.NoRun):
            campaign.read(self.dir)
        (self.dir / campaign.FILE).write_text("[1]")
        with self.assertRaises(report.NoRun):
            campaign.read(self.dir)

    def test_a_run_is_whole_when_each_of_its_questions_has_a_record(self):
        run_dir = self.runs / self.names[201]
        self.assertTrue(campaign.whole(run_dir))
        (run_dir / "answers" / "mail.q2.json").unlink()
        self.assertFalse(campaign.whole(run_dir))
        (run_dir / "run.json").unlink()
        self.assertFalse(campaign.whole(run_dir))
        self.assertFalse(campaign.whole(self.runs / "none"))


class ReportTest(Case):
    def test_the_questions_of_the_worlds_are_pooled_into_one_row_a_skill(self):
        self.run_of(202, answers=(RIGHT, WRONG, RIGHT))
        made = self.made()
        mail = made["skills"]["mail"]
        self.assertEqual((mail["scored"], mail["demanded"], mail["verdicts"]["right"], mail["verdicts"]["wrong"]),
                         (6, 6, 5, 1))
        self.assertEqual(mail["mean_points"], round(4.5 / 6, 3))
        self.assertEqual(mail["interval"],
                         list(stats.interval([[1.0, 1.0, 1.0, 1.0, -0.5, 1.0]], self.dir.name + "/mail")))
        self.assertEqual(made["overall"]["scored"], 6)
        self.assertEqual(made["effort"]["mail"]["seconds"], 12.0)
        self.assertEqual([(line["world"], line["id"]) for line in made["questions"]][2:4],
                         [("s201-20261222-m50-g6", "mail.q3"), ("s202-20261222-m50-g6", "mail.q1")])
        self.assertEqual(made["runs"], [
            {"seed": 201, "run_id": self.names[201], "world_key": "s201-20261222-m50-g6", "valid": True},
            {"seed": 202, "run_id": self.names[202], "world_key": "s202-20261222-m50-g6", "valid": True}])

    def test_the_markdown_names_the_runs_and_the_world_of_each_line(self):
        text = campaign.markdown(self.made())
        self.assertIn("# kbench campaign " + self.dir.name, text)
        self.assertIn("| mail | 6 | 6 | 6 | 0 | 0 | 0 | 0 | 1.0 | 1.0 to 1.0 |", text)
        self.assertIn("| 202 | {} | s202-20261222-m50-g6 | yes |".format(self.names[202]), text)
        self.assertIn("| s202-20261222-m50-g6 | mail.q1 | right | 1.0 |", text)
        self.assertIn("## Effort", text)
        self.assertIn("## Provenance", text)
        self.assertIn("- purpose: trying", text)

    def test_a_run_that_is_not_valid_makes_the_campaign_not_valid_and_is_named(self):
        (self.runs / self.names[202] / "answers" / "mail.q2.json").unlink()
        self.assertEqual(self.reasons(), ["{}: mail.q2 has no record".format(self.names[202])])
        made, _ = campaign.report(self.dir)
        self.assertEqual(made["skills"]["mail"]["scored"], 5)  # not left out of the numbers
        self.assertIn("| 202 | {} | s202-20261222-m50-g6 | no |".format(self.names[202]), campaign.markdown(made))

    def test_a_seed_without_a_run_makes_it_not_valid(self):
        self.describe(seeds=(201, 202, 203))
        self.assertEqual(self.reasons(), ["seed 203 has no run; `kbench bench --campaign` with this directory "
                                          "goes on with it"])

    def test_a_run_that_is_named_and_is_not_there_makes_it_not_valid(self):
        self.names[203] = "20261222T010103-all-s203"
        self.describe(seeds=(201, 202, 203))
        (reason,) = self.reasons()
        self.assertRegex(reason, "^seed 203: its run 20261222T010103-all-s203 holds no readable run.json")

    def test_a_seed_that_was_not_asked_for_time_is_named_and_two_worlds_are_still_a_result(self):
        self.describe(seeds=(201, 202, 203), not_run={"203": "time"})
        made = self.made()
        self.assertIn("not asked, since the hours were used up: seed 203", made["notices"])
        self.assertEqual(made["not_run"], {"203": "time"})

    def test_the_full_size_needs_two_worlds(self):
        self.run_of(201, size="full")
        self.names.pop(202)
        self.describe(size="full", not_run={"202": "time"})
        self.assertEqual(self.reasons(), ["the size full is every question in two worlds or more; this campaign "
                                          "has 1"])
        self.run_of(202, size="full")
        self.describe(size="full")
        self.assertEqual(self.reasons(), [])

    def test_each_thing_a_campaign_must_share_makes_it_not_valid_when_one_run_differs_in_it(self):
        """One case for each, so that none can be dropped from the list without a test failing."""
        for label, change in (("model", {"model": "n"}), ("model digest", {"model_digest": "e" * 64}),
                              ("tool", {"tool_sha256": "other"}), ("binaries", {"binaries_sha256": {"kastellan": "b2"}}),
                              ("prompt files", {"prompts_sha256": {"a.md": "p2"}}),
                              ("settings", {"settings": {"KASTELLAN_LLM_TIMEOUT_MS": "1"}}),
                              ("generator version", {"generator_version": 7})):
            self.run_of(202, **change)
            self.assertEqual(self.reasons(), ["the runs differ in: {}; a campaign is one model, one tool, one set "
                                              "of prompts and one set of settings".format(label)], label)
        self.run_of(202, prompts_sha256={"a.md": "p2"}, model_digest="e" * 64)
        self.assertIn("the runs differ in: model digest, prompt files;", self.reasons()[0])

    def test_a_digest_the_server_gave_for_some_runs_only_is_not_a_difference(self):
        """Nothing stops a run for want of the model's digest, so a busy server at one world must not
        spoil the night: unknown is not another model. The run without one is named in a notice."""
        name = self.run_of(202, model_digest=None).name
        made = self.made()
        self.assertIn("{} (run {})".format(report.NO_MODEL_DIGEST, name), made["notices"])
        self.run_of(201, model_digest=None)
        self.assertIn(report.NO_MODEL_DIGEST, self.made()["notices"])

    def test_runs_made_at_different_commits_are_named_in_a_notice_and_the_report_stays_valid(self):
        """The first night's ledger line is committed before the second: what decides an answer is
        compared by its digest, so the commit alone must not make a campaign worthless."""
        self.assertNotIn(campaign.COMMITS, self.made()["notices"])
        self.run_of(202, commit="def")
        self.assertIn(campaign.COMMITS, self.made()["notices"])

    def test_a_run_that_is_not_of_its_seed_or_not_asked_as_the_campaign_was_is_named(self):
        ours, theirs = self.names[201], self.names[202]
        self.names = {201: theirs, 202: ours}
        self.describe()
        self.assertEqual(self.reasons(), [
            "seed 201: its run {} is of the world s202-20261222-m50-g6, which is not this seed's".format(theirs),
            "seed 202: its run {} is of the world s201-20261222-m50-g6, which is not this seed's".format(ours)])
        self.names = {201: ours, 202: theirs}
        self.describe()
        for change, said in (({"size": "quick"}, "size quick, the campaign with all"),
                             ({"demanded": {"mail": 3, "web": 3}}, "skills mail, web, the campaign with mail")):
            self.run_of(202, **change)
            self.assertIn("{}: it was asked with {}".format(theirs, said), self.reasons(), change)
        self.run_of(202)
        self.describe(split="test")
        self.assertIn("{}: it was asked with split dev, the campaign with test".format(theirs), self.reasons())

    def test_a_run_named_for_two_seeds_is_counted_for_neither(self):
        self.names[202] = self.names[201]
        self.describe()
        made, reasons = campaign.report(self.dir)
        self.assertIn("the run {} is named for more than one seed".format(self.names[201]), reasons)
        self.assertLessEqual(made["skills"]["mail"]["scored"], 3)  # its questions are not counted twice

    def test_a_seed_that_has_a_run_is_not_also_one_that_was_left_out(self):
        self.describe(not_run={"202": "time"})
        made = self.made()
        self.assertEqual((made["not_run"], [n for n in made["notices"] if "not asked" in n]), ({}, []))

    def test_a_campaign_none_of_whose_worlds_was_asked_is_no_result(self):
        self.names.clear()
        self.describe(not_run={"201": "time", "202": "time"})
        self.assertEqual(self.reasons(), ["no world of this campaign was asked"])
        self.describe(seeds=())
        self.assertEqual(self.reasons(), ["no world of this campaign was asked"])

    def test_a_notice_of_every_run_is_given_once_and_one_of_some_runs_names_them(self):
        self.run_of(201, live_mode="beside-live", tap=True)
        self.run_of(202, live_mode="beside-live")
        self.describe()
        notices = self.made()["notices"]
        self.assertIn(report.BESIDE_LIVE, notices)
        self.assertIn("{} (run {})".format(report.TAPPED, self.names[201]), notices)
        self.assertEqual(len([n for n in notices if n.startswith(report.BESIDE_LIVE)]), 1)

    def test_whether_there_are_few_questions_is_told_from_the_pool(self):
        self.assertEqual(self.made()["notices"].count(report.FEW), 1)  # six
        for seed in (203, 204):
            self.run_of(seed)
        self.describe(seeds=(201, 202, 203, 204))
        self.assertNotIn(report.FEW, self.made()["notices"])  # twelve

    def test_a_confirming_campaign_shows_the_numbers_only(self):
        for seed in (201, 202):
            self.run_of(seed, answers=(RIGHT, WRONG, RIGHT), split="test")
        self.describe(split="test")
        made = self.made()
        self.assertIs(made["questions_hidden"], True)
        text = campaign.markdown(made)
        self.assertNotIn("mail.q", text)
        self.assertIn("| mail | 6 | 6 | 4 | 0 | 0 | 0 | 2 | 0.5 |", text)
        campaign.save(self.dir, made)
        self.assertEqual((self.dir / "report.md").read_text(), text)
        self.assertNotIn("mail.q", (self.dir / "report.json").read_text())
        lines = json.loads((self.dir / "report-questions.json").read_text())
        self.assertEqual([(line["world"][:4], line["verdict"]) for line in lines][:2],
                         [("s201", "right"), ("s201", "wrong")])

    def test_a_dev_campaign_is_saved_with_its_lines(self):
        made = self.made()
        campaign.save(self.dir, made)
        self.assertEqual(len(json.loads((self.dir / "report.json").read_text())["questions"]), 6)
        self.assertFalse((self.dir / "report-questions.json").exists())
        self.assertIn("| s201-20261222-m50-g6 | mail.q1 |", (self.dir / "report.md").read_text())

    def test_score_given_a_campaigns_directory_reports_the_campaign(self):
        out, err = io.StringIO(), io.StringIO()
        with redirect_stdout(out), redirect_stderr(err):
            self.assertEqual(__main__.main(["score", str(self.dir)]), 0)
        self.assertIn("# kbench campaign " + self.dir.name, out.getvalue())
        self.assertEqual((self.dir / "report.md").read_text(), campaign.markdown(self.made()))
        (self.runs / self.names[202] / "answers" / "mail.q2.json").unlink()
        with redirect_stdout(out), redirect_stderr(err):
            self.assertEqual(__main__.main(["score", str(self.dir)]), 1)
        self.assertIn("kbench score: not valid: {}: mail.q2 has no record".format(self.names[202]), err.getvalue())
        # A run of the campaign is still reported as the run it is.
        with redirect_stdout(out), redirect_stderr(err):
            self.assertEqual(__main__.main(["score", str(self.runs / self.names[201])]), 0)
        self.assertIn("# kbench run " + self.names[201], out.getvalue())

    def test_score_without_a_directory_reports_the_campaign_of_the_newest_run(self):
        """After a campaign the newest directory with a run is its last world's, and the report that was
        asked for is the campaign's (issue 1106). A run that no campaign names is reported as itself."""
        def score():
            out, err = io.StringIO(), io.StringIO()
            with mock.patch.dict(os.environ, {"KBENCH_RUNS": str(self.runs)}), redirect_stdout(out), \
                    redirect_stderr(err):
                self.assertEqual(__main__.main(["score"]), 0, err.getvalue())
            return out.getvalue()

        self.assertIn("# kbench campaign " + self.dir.name, score())
        # A campaign file that cannot be read names no run, and stops nothing.
        (self.runs / "20261222T020000-all-c2").mkdir()
        (self.runs / "20261222T020000-all-c2" / campaign.FILE).write_text("{")
        self.assertIn("# kbench campaign " + self.dir.name, score())
        # Of two campaigns that name the run (one gone on with under a copy, say), the newer is meant.
        older = self.runs / "20261221T010000-all-c2"
        older.mkdir()
        campaign.write(older, campaign.read(self.dir))
        self.assertIn("# kbench campaign " + self.dir.name, score())
        alone = self.run_of(303)  # newer than both, and in no campaign's file
        self.assertIn("# kbench run " + alone.name, score())

    def test_a_campaign_file_that_does_not_say_what_was_asked_is_refused_in_words(self):
        """`{}` ended in a KeyError and a traceback (issue 1106)."""
        for text in ("{}", '{"size": "all"}', '{"seeds": [201]}', '{"size": "all", "seeds": ["201"]}',
                     '{"size": 3, "seeds": [201]}', '{"size": "all", "seeds": [true]}'):
            (self.dir / campaign.FILE).write_text(text)
            with self.assertRaisesRegex(report.NoRun, "does not say what was to be asked"):
                campaign.report(self.dir)
            err = io.StringIO()
            with redirect_stdout(io.StringIO()), redirect_stderr(err):
                self.assertEqual(__main__.main(["score", str(self.dir)]), 2, text)
            self.assertIn("kbench score: ", err.getvalue())
            self.assertNotIn("Traceback", err.getvalue())

    def test_a_campaign_without_one_run_has_no_number_and_says_so(self):
        self.names.clear()
        self.describe()
        made, reasons = campaign.report(self.dir)
        self.assertEqual(len(reasons), 2)
        self.assertEqual((made["skills"]["mail"]["scored"], made["overall"]["mean_points"]), (0, None))
        self.assertIn("| mail | 0 | 0 |", campaign.markdown(made))


if __name__ == "__main__":
    unittest.main()
