"""`kbench bench` over several worlds, its steps faked as in `test_bench`."""
from __future__ import annotations

import io
import json
import os
from contextlib import redirect_stderr, redirect_stdout
from pathlib import Path

from kbench import GENERATOR_VERSION, __main__, bench, campaign, instance, lifecycle, runner, world
from kbench.asking import RunError

from .test_bench import BenchCase

REAL_RUN = __main__._run
# Named as `world.key_name` names them, so that `bench` finds each made already.
WORLDS = {seed: "s{}-20261222-m50-g{}".format(seed, GENERATOR_VERSION) for seed in (5, 6, 7)}


class CampaignCase(BenchCase):
    def setUp(self):
        super().setUp()
        for name in WORLDS.values():
            (self.p.worlds / name).mkdir(exist_ok=True)
            (self.p.worlds / name / "manifest.json").write_text("{}")
        self.runs = instance.runs_dir(os.environ)
        self.argv = ["bench", "--seed", "5", "--seed", "6", "--seed", "7", "--mail-size", "50", "--size", "quick",
                     "--beside-live", "--anchor", "2026-12-22"]
        # What `run` was called with, world by world; what it is to do for a seed (default: return 0).
        self.asked, self.outcomes, self.scored, self.checked, self.named = [], {}, [], [], []
        self.refused_seed = None
        # A clock that only the fake `run` moves: each world takes this many seconds.
        self.clock, self.world_seconds = [0.0], 0.0
        self.patch(bench, "_now", lambda: self.clock[0])
        self.patch(__main__, "_run", self.fake_run)
        self.patch(__main__, "_score", self.fake_score)
        self.patch(runner, "check_ready", self.fake_check)

    def fake_check(self, p, world_dir, size, split, env, skills, purpose=None):
        self.steps.append("check_ready")
        self.checked.append(world.seed_of(world_dir.name))
        if self.checked[-1] == self.refused_seed:
            raise lifecycle.Refused("no")

    def fake_run(self, args):
        self.steps.append("run")
        self.asked.append((args.seed, args.resume))
        # What the campaign's file says at this moment: the run is named in it before it is asked.
        if args.into is not None:
            self.named.append(campaign.read(self.the_campaign())["runs"].get(str(args.seed)) == args.into.name)
        args.run_dir = args.into or self.runs / "run-s{}".format(args.seed)
        self.clock[0] += self.world_seconds
        outcome = self.outcomes.pop(args.seed, 0)
        self.make_run(args.run_dir, whole=not isinstance(outcome, BaseException))
        if isinstance(outcome, BaseException):
            raise outcome
        return outcome

    def fake_score(self, args):
        self.steps.append("score")
        self.scored.append(args.run_dir)
        return 0

    def make_run(self, run_dir, whole):
        (run_dir / "answers").mkdir(parents=True, exist_ok=True)
        (run_dir / "run.json").write_text(json.dumps({"questions": ["mail.q1"]}))
        if whole:
            (run_dir / "answers" / "mail.q1.json").write_text("{}")

    def the_campaign(self) -> Path:
        (found,) = [path.parent for path in self.runs.glob("*/" + campaign.FILE)]
        return found


class SeveralWorldsTest(CampaignCase):
    def test_each_world_is_checked_first_and_then_brought_up_asked_and_stopped_in_turn(self):
        self.assertEqual(self.run_bench("--purpose", "a baseline"), 0)
        self.assertEqual(self.steps, ["check_ready"] * 3 + ["up", "run", "down"] * 3 + ["score"])
        self.assertEqual(self.asked, [(5, False), (6, False), (7, False)])
        found = campaign.read(self.the_campaign())
        self.assertEqual(list(found["runs"]), ["5", "6", "7"])
        for seed, name in found["runs"].items():
            self.assertRegex(name, r"^\d{8}T\d{6}-quick-s" + seed + "$")
            self.assertTrue(campaign.whole(self.runs / name))
        # Review focus: a process killed in the middle of a world leaves that world's run on record.
        self.assertEqual(self.named, [True, True, True])
        self.assertEqual((found["seeds"], found["size"], found["split"], found["skills"], found["anchor"],
                          found["mail_size"], found["purpose"], found["live_mode"], found["hours"], found["not_run"]),
                         ([5, 6, 7], "quick", "dev", None, "2026-12-22", 50, "a baseline", "beside-live", None, {}))
        self.assertEqual(found["campaign_id"], self.the_campaign().name)
        self.assertRegex(self.the_campaign().name, r"^\d{8}T\d{6}-quick-c3$")
        self.assertEqual(self.scored, [self.the_campaign()])
        self.assertEqual(self.err.getvalue(), "")

    def test_one_seed_is_one_run_and_no_campaign(self):
        self.argv = ["bench", "--seed", "5"] + self.argv[7:]
        self.assertEqual(self.run_bench(), 0)
        self.assertEqual(self.steps, ["check_ready", "up", "run", "down", "score"])
        self.assertEqual(list(self.runs.glob("*/" + campaign.FILE)), [])
        self.assertEqual(self.scored, [self.runs / "run-s5"])

    def test_a_world_that_run_would_refuse_starts_none_of_them(self):
        self.refused_seed = 7
        self.assertEqual(self.run_bench(), 2)
        self.assertEqual(self.steps, ["check_ready"] * 3)
        self.assertEqual(list(self.runs.glob("*/" + campaign.FILE)), [])

    def test_a_world_that_is_not_there_is_made_before_anything_is_started(self):
        (self.p.worlds / WORLDS[7] / "manifest.json").unlink()
        self.assertEqual(self.run_bench(), 0)
        # World by world: made if need be, then checked. No instance before the last of them passed.
        self.assertEqual(self.steps[:5], ["check_ready", "check_ready", "generate", "check_ready", "up"])
        (self.p.worlds / WORLDS[6] / "manifest.json").unlink()
        self.patch(__main__, "_generate", self.step("generate", 2))
        self.assertEqual(self.run_bench(), 2)
        self.assertEqual(self.steps, ["check_ready", "generate"])  # a world that cannot be made ends it there
        self.assertEqual(list(self.runs.glob("*/" + campaign.FILE))[1:], [])  # and leaves no second campaign

    def test_a_run_that_fails_stops_the_campaign_after_down_and_both_runs_are_on_record(self):
        self.outcomes[6] = RunError("the instance failed")
        self.assertEqual(self.run_bench(), 1)
        self.assertEqual(self.steps, ["check_ready"] * 3 + ["up", "run", "down"] * 2)
        self.assertEqual(list(campaign.read(self.the_campaign())["runs"]), ["5", "6"])
        self.assertIn("kbench bench --campaign {}".format(self.the_campaign()), self.err.getvalue())

    def test_a_campaign_cut_short_is_gone_on_with(self):
        """Review focus: the whole run is skipped, the broken one resumed, the rest asked."""
        self.outcomes[6] = RunError("the instance failed")
        self.run_bench()
        directory = self.the_campaign()
        before = campaign.read(directory)["runs"]
        self.asked.clear()
        self.checked.clear()
        self.argv = ["bench", "--campaign", str(directory), "--beside-live"]
        self.assertEqual(self.run_bench(), 0)
        self.assertEqual(self.steps, ["check_ready"] + ["up", "run", "down"] * 2 + ["score"])
        self.assertEqual(self.checked, [7])  # a run that goes on was let through when it began
        self.assertEqual(self.asked, [(6, True), (7, False)])
        after = campaign.read(directory)["runs"]
        self.assertEqual((list(after), after["5"], after["6"]), (["5", "6", "7"], before["5"], before["6"]))
        self.assertTrue(all(campaign.whole(self.runs / name) for name in after.values()))
        self.assertEqual(self.scored, [directory])
        # Once more: nothing is left to ask, and the report is made again.
        self.assertEqual(self.run_bench(), 0)
        self.assertEqual(self.steps, ["score"])

    def test_a_run_that_was_refused_before_it_had_a_directory_is_asked_anew(self):
        self.outcomes[6] = lifecycle.Refused("the instance holds another world")
        real = self.make_run
        self.make_run = lambda run_dir, whole: whole and real(run_dir, whole)  # a refusal leaves no directory
        self.assertEqual(self.run_bench(), 2)
        self.asked.clear()
        self.argv = ["bench", "--campaign", str(self.the_campaign()), "--beside-live"]
        self.assertEqual(self.run_bench(), 0)
        self.assertEqual(self.asked, [(6, False), (7, False)])

    def test_the_campaigns_own_options_cannot_be_given_again(self):
        self.run_bench()
        directory = str(self.the_campaign())
        for more in (["--seed", "8"], ["--size", "all"], ["--split", "test"], ["--skill", "web"],
                     ["--anchor", "2026-12-23"], ["--mail-size", "60"], ["--purpose", "x"]):
            self.argv = ["bench", "--campaign", directory, "--beside-live"] + more
            self.assertEqual(self.run_bench(), 2, more)
            self.assertEqual(self.steps, [])
            self.assertIn(more[0], self.err.getvalue())
        self.argv = ["bench", "--campaign", str(self.runs / "none"), "--beside-live"]
        self.assertEqual(self.run_bench(), 2)

    def test_what_makes_no_campaign_is_refused_before_the_pre_check(self):
        self.unchecked = []
        for argv, said in ((["bench", "--size", "quick", "--beside-live"], "--seed"),
                           (["bench", "--seed", "5", "--beside-live"], "--size"),
                           (["bench", "--seed", "5", "--seed", "5", "--size", "quick", "--beside-live"], "twice"),
                           (["bench", "--seed", "5", "--size", "full", "--beside-live"], "two worlds"),
                           (["bench", "--seed", "5", "--size", "quick", "--hours", "2", "--beside-live"], "--hours"),
                           (["bench", "--seed", "5", "--seed", "6", "--size", "quick", "--hours", "0",
                             "--beside-live"], "--hours")):
            self.argv = argv
            self.assertEqual(self.run_bench(), 2, argv)
            self.assertEqual(self.steps, [], argv)
            self.assertIn(said, self.err.getvalue())

    def test_the_hours_stop_the_campaign_before_a_world_that_would_not_fit(self):
        self.world_seconds = 0.7 * 3600
        self.assertEqual(self.run_bench("--hours", "2"), 0)
        # Before the third: 1.4 hours used, and the longest world so far took 0.7.
        self.assertEqual(self.steps, ["check_ready"] * 3 + ["up", "run", "down"] * 2 + ["score"])
        found = campaign.read(self.the_campaign())
        self.assertEqual((found["not_run"], found["hours"]), ({"7": "time"}, 2.0))
        self.assertIn("seed 7", self.err.getvalue())

    def test_going_on_asks_what_the_hours_left_out(self):
        self.world_seconds = 0.7 * 3600
        self.run_bench("--hours", "1")
        directory = self.the_campaign()
        self.assertEqual(campaign.read(directory)["not_run"], {"6": "time", "7": "time"})
        self.argv = ["bench", "--campaign", str(directory), "--beside-live", "--hours", "3"]
        self.assertEqual(self.run_bench(), 0)
        self.assertEqual((campaign.read(directory)["not_run"], len(campaign.read(directory)["runs"])), ({}, 3))

    def test_going_on_counts_the_worlds_that_were_asked_before_as_the_pace(self):
        """`longest` began at nothing when a campaign was gone on with, so the short remainder of a run
        cut short was taken for the pace of a world, and a whole world was begun after it whatever the
        hours (issue 1106: 7.2 hours used of 2)."""
        self.world_seconds = 0.7 * 3600
        self.outcomes[6] = RunError("the instance failed")
        self.run_bench("--hours", "5")
        directory = self.the_campaign()
        self.assertEqual(campaign.read(directory)["seconds"], {"5": 2520.0, "6": 2520.0})
        # The rest of world 6 takes six minutes; world 7 would take as long as the longest so far.
        self.world_seconds = 0.1 * 3600
        self.asked.clear()
        self.argv = ["bench", "--campaign", str(directory), "--beside-live", "--hours", "0.5"]
        self.assertEqual(self.run_bench(), 0)
        self.assertEqual(self.asked, [(6, True)])
        found = campaign.read(directory)
        self.assertEqual((found["not_run"], found["seconds"]), ({"7": "time"}, {"5": 2520.0, "6": 2880.0}))
        # With the hours for it, the world is asked.
        self.asked.clear()
        self.argv = ["bench", "--campaign", str(directory), "--beside-live", "--hours", "1"]
        self.assertEqual(self.run_bench(), 0)
        self.assertEqual(self.asked, [(7, False)])

    def test_going_on_with_a_new_world_first_still_knows_how_long_a_world_took(self):
        """The hours stopped the campaign after one slow world. The next is quick, and must not be
        taken for the pace of the one after it."""
        self.world_seconds = 0.7 * 3600
        self.run_bench("--hours", "1")
        directory = self.the_campaign()
        self.assertEqual(campaign.read(directory)["not_run"], {"6": "time", "7": "time"})
        self.world_seconds = 0.1 * 3600
        self.asked.clear()
        self.argv = ["bench", "--campaign", str(directory), "--beside-live", "--hours", "0.5"]
        self.assertEqual(self.run_bench(), 0)
        self.assertEqual(self.asked, [(6, False)])
        self.assertEqual(campaign.read(directory)["not_run"], {"7": "time"})

    def test_a_campaign_from_before_the_times_were_kept_goes_on_as_it_did(self):
        self.outcomes[6] = RunError("the instance failed")
        self.run_bench()
        directory = self.the_campaign()
        described = campaign.read(directory)
        del described["seconds"]
        campaign.write(directory, described)
        self.asked.clear()
        self.argv = ["bench", "--campaign", str(directory), "--beside-live", "--hours", "1"]
        self.assertEqual(self.run_bench(), 0)
        self.assertEqual(self.asked, [(6, True), (7, False)])

    def test_a_campaign_file_that_cannot_be_gone_on_with_is_refused_in_words(self):
        """A file that a person cut down ended in a KeyError and a traceback (issue 1106)."""
        self.run_bench()
        directory = self.the_campaign()
        whole = campaign.read(directory)
        for change, said in (({"anchor": None}, "anchor"), ({"anchor": "yesterday"}, "anchor"),
                             ({"mail_size": None, "purpose": None, "skills": None}, None)):
            campaign.write(directory, dict(whole, **change))
            self.argv = ["bench", "--campaign", str(directory), "--beside-live"]
            code = self.run_bench()
            self.assertNotIn("Traceback", self.err.getvalue())
            if said is None:  # these may be null: no purpose, every skill, the usual number of messages
                continue
            self.assertEqual(code, 2, change)
            self.assertIn(said, self.err.getvalue())
        for name in ("split", "skills", "anchor", "mail_size", "purpose"):
            campaign.write(directory, {key: value for key, value in whole.items() if key != name})
            self.steps.clear()
            self.assertEqual(self.run_bench(), 2, name)
            self.assertEqual(self.steps, [], name)
            self.assertIn("does not say its " + name, self.err.getvalue())
            self.assertNotIn("Traceback", self.err.getvalue())
        (directory / campaign.FILE).write_text("{}")
        self.assertEqual(self.run_bench(), 2)
        self.assertIn("does not say what was to be asked", self.err.getvalue())

    def test_the_pace_is_that_of_the_slowest_world_and_not_of_the_last(self):
        times = {5: 0.9 * 3600, 6: 0.1 * 3600, 7: 0.1 * 3600}

        def run(args):
            self.world_seconds = times[args.seed]
            return self.fake_run(args)

        self.patch(__main__, "_run", run)
        self.assertEqual(self.run_bench("--hours", "1.85"), 0)
        # Before the third: one hour used, and a world may take 0.9 hours as the first did.
        self.assertEqual([seed for seed, _ in self.asked], [5, 6])
        self.assertEqual(campaign.read(self.the_campaign())["not_run"], {"7": "time"})

    def test_going_on_keeps_the_hours_the_campaign_was_begun_with(self):
        self.world_seconds = 0.7 * 3600
        self.run_bench("--hours", "1")
        directory = self.the_campaign()
        self.asked.clear()
        self.argv = ["bench", "--campaign", str(directory), "--beside-live"]
        self.assertEqual(self.run_bench(), 0)
        self.assertEqual([seed for seed, _ in self.asked], [6])
        self.assertEqual(campaign.read(directory)["not_run"], {"7": "time"})

    def test_a_campaign_outside_the_results_directory_is_refused(self):
        """Its runs are named in its file and looked for beside it."""
        self.run_bench()
        elsewhere = self.runs.parent / "elsewhere" / self.the_campaign().name
        elsewhere.mkdir(parents=True)
        campaign.write(elsewhere, campaign.read(self.the_campaign()))
        self.argv = ["bench", "--campaign", str(elsewhere), "--beside-live"]
        self.assertEqual(self.run_bench(), 2)
        self.assertEqual(self.steps, [])
        self.assertIn("is not in the results directory", self.err.getvalue())

    def test_the_full_size_is_given_eight_hours_and_any_other_none(self):
        self.argv[self.argv.index("quick")] = "full"
        self.run_bench()
        self.assertEqual(campaign.read(self.the_campaign())["hours"], 8.0)
        self.assertEqual(bench.FULL_HOURS, 8.0)

    def test_an_instance_that_did_not_stop_cleanly_ends_the_campaign(self):
        self.patch(lifecycle, "down", self.step("down", ["live core: x"]))
        self.assertEqual(self.run_bench(), 1)
        self.assertEqual(self.steps, ["check_ready"] * 3 + ["up", "run", "down", "score"])
        self.assertEqual(list(campaign.read(self.the_campaign())["runs"]), ["5"])

    def test_one_world_cannot_be_asked_for_as_the_full_size_by_run(self):
        with redirect_stderr(io.StringIO()) as err, self.assertRaises(SystemExit):
            __main__.main(["run", "--size", "full"])
        self.assertIn("invalid choice: 'full'", err.getvalue())

    def test_the_real_run_goes_on_in_the_directory_it_is_given(self):
        self.patch(__main__, "_run", REAL_RUN)
        self.patch(runner, "read_instance", lambda p: {"world_dir": str(self.p.worlds / WORLDS[5]),
                                                       "world_key": WORLDS[5]})
        seen = []
        self.patch(runner, "run", lambda p, world_dir, run_dir, size, split, resume, **more: seen.append(
            (run_dir, resume)) or 0)
        self.patch(runner, "resumable", lambda *args: self.fail("the newest run was looked for"))
        (self.p.worlds / WORLDS[5] / "manifest.json").write_text('{"seed": 5}')
        for more, resume in ((["--resume"], True), ([], False)):
            args = __main__.build_parser().parse_args(["run", "--size", "quick"] + more)
            self.assertIsNone(args.into)
            args.into = self.runs / "named-by-bench"
            with redirect_stdout(io.StringIO()):
                self.assertEqual(__main__._run(args), 0)
            self.assertEqual(seen.pop(), (self.runs / "named-by-bench", resume))


class OneOfEachTest(CampaignCase):
    """A campaign is one model, one tool, one set of prompts: `bench` keeps to it where it can, and
    has `run` refuse the rest before a question is asked (`runner._check_alike`)."""

    def setUp(self):
        super().setUp()
        self.given = []  # (seed, the model, the run it is held against) of each call of `run`
        fake = self.fake_run

        def run(args):
            self.given.append((args.seed, args.model, args.alike.name if args.alike is not None else None))
            return fake(args)

        self.patch(__main__, "_run", run)

    def go_on(self, *more):
        self.given.clear()
        self.argv = ["bench", "--campaign", str(self.the_campaign()), "--beside-live"]
        return self.run_bench(*more)

    def test_each_world_after_the_first_whole_run_is_held_against_it(self):
        self.assertEqual(self.run_bench(), 0)
        runs = campaign.read(self.the_campaign())["runs"]
        self.assertEqual(self.given, [(5, None, None), (6, None, runs["5"]), (7, None, runs["5"])])

    def test_a_run_that_did_not_end_is_not_what_the_next_is_held_against(self):
        self.outcomes[5] = RunError("the instance failed")
        self.assertEqual(self.run_bench(), 1)
        self.assertEqual(self.go_on(), 0)
        runs = campaign.read(self.the_campaign())["runs"]
        # Seed 5 is gone on with and held against nothing; once it is whole the others are held against it.
        self.assertEqual(self.given, [(5, None, None), (6, None, runs["5"]), (7, None, runs["5"])])

    def test_a_campaign_keeps_the_model_it_was_begun_with(self):
        self.outcomes[6] = RunError("the instance failed")
        self.run_bench("--model", "muse")
        directory = self.the_campaign()
        self.assertEqual(campaign.read(directory)["model"], "muse")
        self.assertEqual(self.go_on("--model", "inkling"), 2)
        self.assertEqual(self.steps, [])
        self.assertIn("muse", self.err.getvalue())
        self.assertIn("--model inkling", self.err.getvalue())
        self.assertEqual(self.go_on("--model", "muse"), 0)  # the same one may be said again
        runs = campaign.read(directory)["runs"]
        self.assertEqual(self.given, [(6, "muse", runs["5"]), (7, "muse", runs["5"])])

    def test_a_campaign_begun_with_the_model_of_the_settings_goes_on_with_what_its_first_run_was_asked_of(self):
        """The settings may name another model by the second night; the run's own record is what was asked."""
        self.outcomes[6] = RunError("the instance failed")
        self.run_bench()
        directory = self.the_campaign()
        self.assertIsNone(campaign.read(directory)["model"])
        first = self.runs / campaign.read(directory)["runs"]["5"] / "run.json"
        first.write_text(json.dumps(dict(json.loads(first.read_text()), model="of-the-settings")))
        self.assertEqual(self.go_on("--model", "another"), 2)
        self.assertEqual(self.go_on(), 0)
        self.assertEqual([model for _, model, _ in self.given], ["of-the-settings"] * 2)


class PrecheckAgainTest(CampaignCase):
    """`bench` tries the pre-check again only when the model's server gave no answer in time."""

    def setUp(self):
        super().setUp()
        self.unchecked = []
        self.results = []

        def precheck(args):
            self.steps.append("precheck")
            code, args.precheck_busy = self.results.pop(0)
            return code

        self.patch(__main__, "_precheck", precheck)

    def test_no_answer_in_time_is_tried_again_after_a_wait(self):
        self.assertEqual((bench.PRECHECK_TRIES, bench.PRECHECK_WAIT_S), (3, 120))
        self.results = [(1, True), (0, False)]
        self.assertEqual(self.run_bench(), 0)
        self.assertEqual(self.steps[:5], ["precheck", "wait", "precheck", "check_ready", "check_ready"])
        self.assertIn("again in 120 seconds", self.err.getvalue())

    def test_three_times_without_an_answer_starts_nothing(self):
        self.results = [(1, True)] * 3
        self.assertEqual(self.run_bench(), 1)
        self.assertEqual(self.steps, ["precheck", "wait", "precheck", "wait", "precheck"])
        self.assertIn("nothing was started", self.err.getvalue())

    def test_a_reply_of_the_wrong_shape_is_not_tried_again(self):
        self.results = [(1, False)]
        self.assertEqual(self.run_bench(), 1)
        self.assertEqual(self.steps, ["precheck"])

    def test_one_world_is_given_the_same_tries(self):
        self.argv = ["bench", "--seed", "5", "--mail-size", "50", "--size", "quick", "--beside-live",
                     "--anchor", "2026-12-22"]
        self.results = [(1, True), (1, True), (0, False)]
        self.assertEqual(self.run_bench(), 0)
        self.assertEqual(self.steps, ["precheck", "wait", "precheck", "wait", "precheck", "check_ready", "up", "run",
                                      "down", "score"])


if __name__ == "__main__":
    import unittest
    unittest.main()
