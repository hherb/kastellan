"""A run: which questions it asks, its directory and the loop, with a fake `ask` behind it (`runs.Case`)."""
from __future__ import annotations

import hashlib
import io
import json
import os
import re
from contextlib import redirect_stderr, redirect_stdout
from dataclasses import asdict
from pathlib import Path
from unittest import mock

from kbench import __main__, guard, instance, lifecycle, runner, score
from kbench.asking import RunError

from .runs import QUESTIONS, WEB, WORLD, Case

class RunTest(Case):
    def setUp(self):
        super().setUp()
        self.world = self.p.worlds / WORLD
        (self.world / "questions.json").write_text(json.dumps([asdict(q) for q in QUESTIONS]))
        self.digest = hashlib.sha256((self.world / "questions.json").read_bytes()).hexdigest()
        self.write_manifest(self.digest)
        (self.p.prompts / "sub").mkdir()
        (self.p.prompts / "sub" / "a.md").write_text("prompt")
        self.found = {
            "world_key": WORLD, "world_dir": str(self.world), "model": "m", "live_mode": "beside-live",
            "live_was_active": True, "pids": {"daemon": 77}, "binaries_sha256": {"kastellan": "d1"},
            "settings": {"KASTELLAN_LLM_LOCAL_MODEL": "m", "KASTELLAN_LLM_FRONTIER_API_KEY": "hush"}}
        self.write_instance()
        self.markers = []
        self.patch(runner, "running", lambda p, name: 77)
        self.patch(instance, "marker", lambda p, run, env: self.markers.pop(0) if self.markers else WORLD)
        self.runs = self.tmp / "runs"
        self.dir = self.runs / "20261222T010203-quick-s5"

    def write_manifest(self, digest):
        (self.world / "manifest.json").write_text(json.dumps({"sha256": {"questions.json": digest}}))

    def write_instance(self, **changes):
        self.found.update(changes)
        (self.p.run / lifecycle.INSTANCE_FILE).write_text(json.dumps(self.found))

    def go(self, resume=False, fake=None, size="quick", split="dev", skills=("mail",)):
        """A run of the mail questions, which are all this world has unless `with_web` was called."""
        return runner.run(self.p, self.world, self.dir, size, split, resume, skills=skills, env=self.env,
                          call=self.call, popen=fake or self.fake_ask(), now=self.clock.now, sleep=self.clock.sleep,
                          clock=lambda: 0, say=self.said.append)

    def with_web(self):
        (self.world / "questions.json").write_text(json.dumps([asdict(q) for q in QUESTIONS + WEB]))
        self.digest = hashlib.sha256((self.world / "questions.json").read_bytes()).hexdigest()
        self.write_manifest(self.digest)

    def records(self):
        return {path.stem: json.loads(path.read_text()) for path in (self.dir / "answers").glob("*.json")}

    def test_a_run_leaves_what_score_needs(self):
        self.assertEqual(self.go(), 0)
        records = self.records()
        self.assertEqual(sorted(records), ["mail.one", "mail.three", "mail.two"])
        self.assertEqual({r["marker"] for r in records.values()}, {WORLD})
        self.assertEqual(self.children[0].env["KASTELLAN_DATA_DIR"], str(self.p.pg_data))
        made, reasons = score.report(self.dir)
        self.assertEqual((reasons, made["skills"]["mail"]["mean_points"]), ([], 1.0))

    def test_run_json_says_what_ran_and_hides_credentials(self):
        self.go()
        text = (self.dir / "run.json").read_text()
        self.assertNotIn("hush", text)
        run = json.loads(text)
        self.assertEqual(run["settings"], {"KASTELLAN_LLM_LOCAL_MODEL": "m",
                                           "KASTELLAN_LLM_FRONTIER_API_KEY": "[hidden]"})
        want = {"run_id": self.dir.name, "world_key": WORLD, "world_dir": str(self.world),
                "marker_at_start": WORLD, "questions_sha256": self.digest, "size": "quick", "split": "dev", "model": "m", "commit": "abc",
                "dirty": True, "binaries_sha256": {"kastellan": "d1"}, "live_mode": "beside-live",
                "demanded": {"mail": 3}, "skills": ["mail"], "questions": ["mail.one", "mail.two", "mail.three"]}
        self.assertEqual({name: run[name] for name in want}, want)
        self.assertEqual(list(run["prompts_sha256"]), ["sub/a.md"])

    def test_without_a_skill_named_every_skill_of_the_size_is_asked_about(self):
        self.with_web()
        self.assertEqual(self.go(skills=None), 0)
        run = json.loads((self.dir / "run.json").read_text())
        self.assertEqual((run["skills"], run["demanded"]), (["mail", "web"], {"mail": 3, "web": 3}))
        self.assertEqual(run["questions"], ["mail.one", "mail.two", "mail.three", "web.page", "web.pages", "web.sites"])
        self.assertEqual([child.text for child in self.children],
                         ["Text of {}?".format(name) for name in ("one", "two", "three", "page", "pages", "sites")])

    def test_one_skill_of_a_world_with_two_asks_only_its_questions(self):
        self.with_web()
        self.assertEqual(self.go(skills=["web"]), 0)
        run = json.loads((self.dir / "run.json").read_text())
        self.assertEqual((run["skills"], run["demanded"]), (["web"], {"web": 3}))
        self.assertEqual(sorted(self.records()), ["web.page", "web.pages", "web.sites"])

    def test_a_world_without_a_skills_questions_refuses_the_run_and_names_the_skill(self):
        with self.assertRaisesRegex(lifecycle.Refused, "size quick needs 3 web questions; split dev of this "
                                                       "world has 0"):
            self.go(skills=None)
        with self.assertRaisesRegex(lifecycle.Refused, "size quick has no skill among: calendar"):
            self.go(skills=["calendar"])
        self.assertFalse(self.runs.exists())

    def test_resume_refuses_another_set_of_skills(self):
        self.with_web()
        self.go(skills=["mail"])
        self.children.clear()
        for skills, now in ((None, "['mail', 'web']"), (["web"], "['web']")):
            with self.assertRaisesRegex(lifecycle.Refused, re.escape(
                    "skills was ['mail'], now it is {}".format(now))):
                self.go(resume=True, skills=skills)
        self.assertEqual(self.children, [])
        self.assertEqual(self.go(resume=True, skills=["mail"]), 0)

    def test_a_run_from_before_skills_were_recorded_asked_about_the_skills_it_demanded(self):
        self.with_web()
        self.go(skills=["mail"])
        run = json.loads((self.dir / "run.json").read_text())
        del run["skills"]
        (self.dir / "run.json").write_text(json.dumps(run))
        self.assertEqual(self.go(resume=True, skills=["mail"]), 0)
        with self.assertRaisesRegex(lifecycle.Refused, "skills was .'mail'., now it is .'mail', 'web'."):
            self.go(resume=True, skills=None)

    def test_settings_not_masked_in_the_instance_file_are_masked_here(self):
        self.assertEqual(self.found["settings"]["KASTELLAN_LLM_FRONTIER_API_KEY"], "hush")
        self.go()
        for path in self.dir.rglob("*.json"):
            self.assertNotIn("hush", path.read_text())

    def test_l1_is_emptied_before_each_question(self):
        real, seen = self.fake_ask(), []

        def ask(argv, **kwargs):
            seen.append(list(self.l1))
            self.l1.append((len(seen), "left by a question"))
            return real(argv, **kwargs)

        self.l1 = [(9, "x")]
        self.go(fake=ask)
        self.assertEqual(seen, [[], [], []])

    def test_a_wrong_marker_aborts_the_run(self):
        self.markers = [WORLD, WORLD, WORLD, "s6-x"]  # at the start, then before and after the first question
        with self.assertRaisesRegex(RunError, "s6-x"):
            self.go()
        self.assertEqual(sorted(self.records()), ["mail.one"])
        self.assertIn("mail.two has no record", score.report(self.dir)[1])

    def test_a_daemon_that_is_gone_aborts_the_run(self):
        self.patch(runner, "running", lambda p, name: None)
        with self.assertRaisesRegex(RunError, "daemon"):
            self.go()
        self.assertFalse(self.runs.exists())

    def test_an_instance_that_fails_during_a_question_leaves_no_record_of_it(self):
        """The daemon gone, another daemon, or no Postgres: never the model's failure."""
        for name, broken in (("gone", lambda: self.pids.append(None)), ("another", lambda: self.pids.append(78)),
                             ("no marker", lambda: self.markers.append(None))):
            for state in (None, "failed"):
                self.dir = self.runs / "{}-{}".format(name, state)
                self.pids, self.markers, count = [], [], len(self.children)
                self.patch(runner, "running", lambda p, _: self.pids[-1] if self.pids else 77)
                good, bad = self.fake_ask(), self.fake_ask(finalize=state, exit_code=1)

                def ask(argv, **kwargs):
                    if len(self.children) == count + 1:
                        broken()
                        return bad(argv, **kwargs)
                    return good(argv, **kwargs)

                said = "instance failed while mail.two was asked" if state else "mail.two.*lost track"
                with self.assertRaisesRegex(RunError, said):
                    self.go(fake=ask)
                self.assertEqual(sorted(self.records()), ["mail.one"])
                self.assertIn("mail.two has no record", score.report(self.dir)[1])
                # Once it is up again, the question is asked again.
                self.pids, self.markers = [], []
                self.go(resume=True)
                self.assertEqual(score.report(self.dir)[1], [])

    def test_an_instance_lost_at_the_last_question_is_no_record_either(self):
        good, bad = self.fake_ask(), self.fake_ask(finalize=None)

        def ask(argv, **kwargs):
            if len(self.children) == 2:
                self.patch(runner, "running", lambda p, name: None)
                return bad(argv, **kwargs)
            return good(argv, **kwargs)

        with self.assertRaises(RunError):
            self.go(fake=ask)
        self.assertEqual(sorted(self.records()), ["mail.one", "mail.two"])

    def test_l1_is_emptied_only_after_the_last_tasks_insight_is_stored(self):
        real, seen, pending = self.fake_ask(insight="i"), [], []

        def ask(argv, **kwargs):
            seen.append(list(self.l1))
            pending.append(self.clock.time)
            return real(argv, **kwargs)

        def sleep(seconds):
            self.clock.sleep(seconds)
            if pending and self.clock.time > pending[0] + 30:
                pending.clear()
                self.l1.append((len(seen), "late"))
                self.audit("l1.promoted", task_id=len(self.children) + 6)

        runner.run(self.p, self.world, self.dir, "quick", "dev", False, skills=["mail"], env=self.env, call=self.call,
                   popen=ask, now=self.clock.now, sleep=sleep, clock=lambda: 0, say=self.said.append)
        self.assertEqual(seen, [[], [], []])
        self.assertEqual({r["l1_cleanup_confirmed"] for r in self.records().values()}, {True})
        self.assertEqual([n for n in score.report(self.dir)[0]["notices"] if "L1" in n], [])

    def test_a_clean_up_that_cannot_be_confirmed_is_noted_with_the_next_question(self):
        first, rest = self.fake_ask(insight="i"), self.fake_ask()
        self.go(fake=lambda argv, **kw: (first if not self.children else rest)(argv, **kw))
        self.assertEqual({name: r["l1_cleanup_confirmed"] for name, r in self.records().items()},
                         {"mail.one": True, "mail.two": False, "mail.three": True})
        made, reasons = score.report(self.dir)
        self.assertEqual(reasons, [])
        self.assertIn("L1 clean-up before mail.two could not be confirmed", made["notices"])
        self.assertIn("L1 clean-up before mail.two could not be confirmed", score.markdown(made))

    def test_the_run_goes_on_after_a_parked_question(self):
        self.go(fake=self.fake_ask(finalize=None))
        self.assertEqual([r["state"] for r in self.records().values()], ["parked"] * 3)

    def test_a_closed_output_does_not_end_the_run(self):
        def closed(line):
            raise BrokenPipeError

        self.said = mock.Mock(append=closed)
        self.go()
        self.assertEqual(len(self.records()), 3)

    def test_without_an_instance_or_enough_questions_it_is_refused(self):
        with self.assertRaisesRegex(lifecycle.Refused, "needs 3 mail questions"):
            self.go(split="test")
        (self.p.run / lifecycle.INSTANCE_FILE).unlink()
        with self.assertRaisesRegex(lifecycle.Refused, "kbench up"):
            self.go()
        self.assertFalse(self.runs.exists())

    def test_what_can_be_refused_without_an_instance_is_refused_before_there_is_one(self):
        (self.p.run / lifecycle.INSTANCE_FILE).unlink()
        env = dict(self.env, KBENCH_RUNS=str(self.runs))
        runner.check_ready(self.p, self.world, "quick", "dev", env, ["mail"])
        with self.assertRaisesRegex(lifecycle.Refused, "needs 3 mail questions"):
            runner.check_ready(self.p, self.world, "quick", "test", env, ["mail"])
        # Every skill, where none is named: this world has no web question.
        with self.assertRaisesRegex(lifecycle.Refused, "needs 3 web questions"):
            runner.check_ready(self.p, self.world, "quick", "dev", env)
        with self.assertRaises(instance.IsolationError):
            runner.check_ready(self.p, self.world, "quick", "dev",
                               dict(env, KBENCH_RUNS=str(self.tmp / "h" / ".config" / "kastellan" / "x")), ["mail"])
        held = guard.take_lock(self.p.run / "run.lock")
        with self.assertRaisesRegex(lifecycle.Refused, "another kbench run"):
            runner.check_ready(self.p, self.world, "quick", "dev", env, ["mail"])
        os.close(held)
        runner.check_ready(self.p, self.world, "quick", "dev", env, ["mail"])  # and it keeps no lock
        self.assertFalse(self.runs.exists())

    def test_a_second_run_at_the_same_time_is_refused(self):
        held = guard.take_lock(self.p.run / "run.lock")
        self.addCleanup(os.close, held)
        with self.assertRaisesRegex(lifecycle.Refused, "another kbench run"):
            self.go()

    def test_resume_skips_questions_that_have_a_record(self):
        self.go()
        kept = (self.dir / "answers" / "mail.one.json").read_text()
        (self.dir / "answers" / "mail.two.json").unlink()
        before = (self.dir / "run.json").read_text()
        self.children.clear()
        self.go(resume=True)
        self.assertEqual([child.text for child in self.children], ["Text of two?"])
        self.assertEqual((self.dir / "answers" / "mail.one.json").read_text(), kept)
        self.assertEqual((self.dir / "run.json").read_text(), before)

    def test_resume_refuses_another_model_other_binaries_and_other_prompts(self):
        self.go()
        self.children.clear()

        def refused(pattern):
            with self.assertRaisesRegex(lifecycle.Refused, pattern):
                self.go(resume=True)
            self.assertEqual(self.children, [])

        self.write_instance(model="other")
        refused("model was m, now it is other")
        self.write_instance(model="m", binaries_sha256={"kastellan": "d2"})
        refused("binaries differ: kastellan")
        self.write_instance(binaries_sha256={"kastellan": "d1"})
        (self.p.prompts / "new.md").write_text("x")
        refused("prompt files differ: new.md")

    def test_resume_refuses_other_questions(self):
        self.go()
        self.write_manifest("another")
        with self.assertRaisesRegex(lifecycle.Refused, "questions_sha256 was {}, now it is another".format(self.digest)):
            self.go(resume=True)
        run = json.loads((self.dir / "run.json").read_text())
        del run["questions_sha256"]  # a run from before it was recorded
        (self.dir / "run.json").write_text(json.dumps(run))
        self.assertEqual(self.go(resume=True), 0)

    def test_resume_refuses_another_live_mode(self):
        self.go()
        self.write_instance(live_mode="stop-live")
        with self.assertRaisesRegex(lifecycle.Refused, "live_mode was beside-live, now it is stop-live"):
            self.go(resume=True)

    def test_resume_refuses_when_the_live_core_was_active_and_now_is_not(self):
        self.go()
        self.write_instance(live_was_active=False)
        with self.assertRaisesRegex(lifecycle.Refused, "live_was_active was True, now it is False"):
            self.go(resume=True)

    def live_at_end(self):
        return json.loads((self.dir / "run.json").read_text()).get("live_at_end", "absent")

    def test_a_live_core_found_running_at_the_end_of_a_stop_live_run_is_recorded(self):
        self.write_instance(live_mode="stop-live")
        for word, wanted in (("inactive", False), ("active", True), ("", None)):
            self.live, self.dir = word, self.runs / ("end-" + word)
            self.go()
            self.assertIs(self.live_at_end(), wanted)
            made, reasons = score.report(self.dir)
            self.assertEqual(reasons, [])
            self.assertEqual(score.LIVE_CAME_BACK in made["notices"], wanted is True)
            self.assertEqual(score.LIVE_UNKNOWN in made["notices"], wanted is None)

    def test_once_found_running_it_stays_recorded_and_so_does_a_run_that_was_cut_short(self):
        self.write_instance(live_mode="stop-live")
        self.live, self.markers = "active", [WORLD, WORLD, "s6-x"]
        with self.assertRaises(RunError):
            self.go()
        self.assertIs(self.live_at_end(), True)
        self.live = "inactive"
        self.go(resume=True)
        self.assertIs(self.live_at_end(), True)

    def test_beside_a_running_live_core_nobody_asks(self):
        self.go()
        self.assertEqual(self.live_at_end(), "absent")

    def test_a_run_through_the_tap_says_so_and_resume_refuses_a_change(self):
        self.go()
        self.assertIs(json.loads((self.dir / "run.json").read_text())["tap"], False)
        self.write_instance(tap=True)
        with self.assertRaisesRegex(lifecycle.Refused, "tap was False, now it is True"):
            self.go(resume=True)
        run = json.loads((self.dir / "run.json").read_text())
        del run["tap"]  # a run from before there was a tap
        (self.dir / "run.json").write_text(json.dumps(run))
        with self.assertRaisesRegex(lifecycle.Refused, "tap was False, now it is True"):
            self.go(resume=True)
        self.write_instance(tap=False)
        self.assertEqual(self.go(resume=True), 0)

    def test_a_mail_or_web_server_that_is_gone_is_the_instances_failure(self):
        """Without its server every call of a skill fails, and the answers would read as the model's."""
        for name, said in (("web", "the world's web server does not run.*web.log"),
                           ("serve", "the mail server does not run.*localmail.log")):
            self.write_instance(pids={"daemon": 77, "tap": None, "web": 81, "serve": 82})
            self.patch(runner, "running", lambda p, asked, gone=name: None if asked == gone else
                       {"daemon": 77, "web": 81, "serve": 82}[asked])
            with self.assertRaisesRegex(RunError, said):
                self.go()
            self.patch(runner, "running", lambda p, asked, other=name: 99 if asked == other else
                       {"daemon": 77, "web": 81, "serve": 82}[asked])
            with self.assertRaisesRegex(RunError, "another .* runs now \\(pid 99, not 8[12]\\)"):
                self.go()
        self.patch(runner, "running", lambda p, asked: {"daemon": 77, "web": 81, "serve": 82}[asked])
        self.assertEqual(self.go(), 0)

    def test_a_server_lost_while_a_question_is_answered_leaves_no_record_of_it(self):
        """The model may still answer, from the mail or with "I cannot tell": that says nothing about it."""
        for last in (False, True):
            self.dir = self.runs / "lost-{}".format(last)
            self.write_instance(pids={"daemon": 77, "tap": None, "web": 81, "serve": 82})
            pids, count, good = {"daemon": 77, "web": 81, "serve": 82}, len(self.children), self.fake_ask()
            self.patch(runner, "running", lambda p, asked, pids=pids: pids[asked])
            lost_at = count + (1 if last else 0)  # the quick size asks two questions

            def ask(argv, **kwargs):
                if len(self.children) == lost_at:
                    pids["web"] = None
                return good(argv, **kwargs)

            with self.assertRaisesRegex(RunError, "instance failed while .* was asked.*web server does not run"):
                self.go(fake=ask)
            self.assertEqual(len(self.records()), lost_at - count)
            pids["web"] = 81
            self.assertEqual(self.go(resume=True), 0)
            self.assertEqual(score.report(self.dir)[1], [])

    def test_an_instance_file_from_before_there_was_a_web_server_is_not_asked_for_one(self):
        self.write_instance(pids={"daemon": 77})
        self.patch(runner, "running", lambda p, asked: 77 if asked == "daemon" else None)
        self.assertEqual(self.go(), 0)

    def test_a_record_counts_the_calls_that_failed(self):
        self.go()
        for record in self.records().values():
            self.assertEqual(record["failed_tool_calls"], {})

    def test_a_tap_that_is_gone_is_the_instances_failure(self):
        self.write_instance(tap=True)
        self.patch(runner, "running", lambda p, name: None if name == "tap" else 77)
        with self.assertRaisesRegex(RunError, "recording proxy.*tap.log"):
            self.go()

    def test_resume_refuses_other_settings_and_names_their_keys(self):
        self.go()
        self.write_instance(settings=dict(self.found["settings"], KASTELLAN_PLANNER_MODE="other"))
        with self.assertRaisesRegex(lifecycle.Refused, "these settings differ: KASTELLAN_PLANNER_MODE"):
            self.go(resume=True)

    def test_resume_takes_the_newest_run_of_the_same_world_size_and_split(self):
        for name, world_key, split in (("20261222T01-a", "w", "dev"), ("20261222T02-b", "w", "dev"),
                                       ("20261222T03-c", "w", "test"), ("20261222T04-d", "v", "dev")):
            (self.runs / name).mkdir(parents=True)
            (self.runs / name / "run.json").write_text(
                json.dumps({"world_key": world_key, "size": "all", "split": split}))
        self.assertEqual(runner.resumable(self.runs, "w", "all", "dev").name, "20261222T02-b")
        with self.assertRaisesRegex(lifecycle.Refused, "no run"):
            runner.resumable(self.runs, "w", "quick", "dev")

    def test_resume_takes_the_newest_run_of_the_same_skills(self):
        """A run of one skill alone stays within reach after a newer run of another skill."""
        def write(name, **more):
            (self.runs / name).mkdir(parents=True)
            (self.runs / name / "run.json").write_text(
                json.dumps(dict({"world_key": "w", "size": "quick", "split": "dev"}, **more)))

        write("20261222T01-a", skills=["mail"], demanded={"mail": 3})
        write("20261222T02-b", skills=["web"], demanded={"web": 3})
        write("20261222T03-c", skills=["mail", "web"], demanded={"mail": 3, "web": 3})
        self.assertEqual(runner.resumable(self.runs, "w", "quick", "dev", ["mail"]).name, "20261222T01-a")
        self.assertEqual(runner.resumable(self.runs, "w", "quick", "dev", ["web"]).name, "20261222T02-b")
        self.assertEqual(runner.resumable(self.runs, "w", "quick", "dev").name, "20261222T03-c")
        # The order in which the skills were named does not matter: the size's order is what a run records.
        self.assertEqual(runner.resumable(self.runs, "w", "quick", "dev", ["web", "mail"]).name, "20261222T03-c")
        # A run from before the skills were named asked about every skill it demanded questions of.
        write("20261222T04-d", demanded={"mail": 3})
        self.assertEqual(runner.resumable(self.runs, "w", "quick", "dev", ["mail"]).name, "20261222T04-d")
        self.assertEqual(runner.resumable(self.runs, "w", "quick", "dev", ["web"]).name, "20261222T02-b")
        with self.assertRaisesRegex(lifecycle.Refused, "no run of world v, size quick, split dev and skills mail to"):
            runner.resumable(self.runs, "v", "quick", "dev", ["mail"])

    def test_resume_looks_for_a_run_of_the_skills_named(self):
        """`run --resume --skill web` must find the web run, not the newest run of any skill."""
        (self.p.worlds / WORLD).mkdir(parents=True, exist_ok=True)
        (self.p.run / lifecycle.INSTANCE_FILE).write_text(json.dumps(
            {"world_key": WORLD, "world_dir": str(self.p.worlds / WORLD)}))
        runs, calls = self.tmp / "runs2", []
        for name, skills in (("20261222T01-quick-s5", ["web"]), ("20261222T02-quick-s5", ["mail"])):
            (runs / name).mkdir(parents=True)
            (runs / name / "run.json").write_text(json.dumps(
                {"world_key": WORLD, "size": "quick", "split": "dev", "skills": skills}))
        self.patch(os, "environ", dict(self.env, KBENCH_RUNS=str(runs)))
        self.patch(runner, "run", lambda p, world_dir, run_dir, *rest, **more: calls.append(run_dir.name) or 0)
        with redirect_stdout(io.StringIO()), redirect_stderr(io.StringIO()):
            self.assertEqual(__main__.main(["run", "--size", "quick", "--resume", "--skill", "web"]), 0)
            self.assertEqual(__main__.main(["run", "--size", "quick", "--resume", "--skill", "mail"]), 0)
        self.assertEqual(calls, ["20261222T01-quick-s5", "20261222T02-quick-s5"])

    def test_the_name_of_a_run(self):
        self.assertEqual(runner.new_run_dir(Path("/r"), "quick", 5, lambda: 86400).name,
                         "19700102T000000-quick-s5")
