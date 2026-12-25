"""`kbench bench`, its steps faked. No signal is sent: the handlers are called."""
from __future__ import annotations

import io
import os
import signal
import tempfile
import unittest
from contextlib import redirect_stderr, redirect_stdout
from pathlib import Path
from unittest import mock

from kbench import GENERATOR_VERSION, __main__, bench, instance, lifecycle, live, precheck, runner
from kbench.asking import RunError
from kbench.tests import test_lifecycle

REAL_DOWN = lifecycle.down
REAL_PRECHECK = __main__._precheck
REAL_CHECK = runner.check_ready
REAL_RUN = __main__._run
WORLD = "s5-20261222-m50-g{}".format(GENERATOR_VERSION)


class BenchCase(unittest.TestCase):
    """A benchmark home with the world of seed 5 in it, and every step of `bench` replaced by a stand-in
    that notes its name in `self.steps`. No test is here, so that another file can build on it."""

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        home = Path(tmp.name).resolve()
        env = {"HOME": str(home / "h"), "KBENCH_HOME": str(home / "bench"), "USER": "u"}
        self.p = instance.paths(env)
        (self.p.worlds / WORLD).mkdir(parents=True)
        self.steps, self.handlers = [], {}
        self.patch(signal, "signal", self.set_handler)
        self.patch(os, "environ", dict(os.environ, **env))
        self.patch(bench.time, "sleep", lambda seconds: self.steps.append("wait"))
        anchor = WORLD.split("-")[1]
        self.argv = ["bench", "--seed", "5", "--mail-size", "50", "--size", "quick", "--beside-live",
                     "--anchor", "{}-{}-{}".format(anchor[:4], anchor[4:6], anchor[6:])]
        self.unchecked = ["--no-precheck"]
        (self.p.worlds / WORLD / "manifest.json").write_text("{}")
        for target, name, value in ((lifecycle, "up", {"binaries_sha256": {}}), (lifecycle, "down", []),
                                    (__main__, "_run", 0), (__main__, "_score", 0), (__main__, "_generate", 0),
                                    (__main__, "_precheck", 0), (runner, "check_ready", None)):
            self.patch(target, name, self.step(name.strip("_"), value))

    def patch(self, target, name, value):
        patcher = mock.patch.object(target, name, value)
        patcher.start()
        self.addCleanup(patcher.stop)

    def set_handler(self, number, handler):
        before = self.handlers.get(number, signal.SIG_DFL)
        self.handlers[number] = handler
        return before

    def tearDown(self):
        self.assertEqual(set(self.handlers.values()) - {signal.SIG_DFL}, set())

    def step(self, name, *outcomes):
        """A stand-in that notes its name; an exception among the outcomes is raised."""
        left = list(outcomes)

        def stand_in(*args, **kwargs):
            self.steps.append(name)
            outcome = left.pop(0) if len(left) > 1 else left[0]
            if isinstance(outcome, signal.Signals):
                handler = self.handlers[outcome]
                if callable(handler):
                    handler(outcome, None)
                self.steps.append(name + " went on")
                return []
            if isinstance(outcome, BaseException):
                raise outcome
            return outcome

        return stand_in

    def run_bench(self, *more):
        self.steps.clear()
        self.err = io.StringIO()
        with redirect_stdout(io.StringIO()), redirect_stderr(self.err):
            return __main__.main(self.argv + self.unchecked + list(more))


class BenchTest(BenchCase):
    """`kbench bench`: once `up` has begun, `down` runs, however it ends."""

    def test_the_steps(self):
        self.assertEqual(self.run_bench(), 0)
        self.assertEqual(self.steps, ["check_ready", "up", "run", "down", "score"])
        self.unchecked = []
        self.assertEqual(self.run_bench(), 0)
        self.assertEqual(self.steps, ["precheck", "check_ready", "up", "run", "down", "score"])
        self.assertEqual(self.err.getvalue(), "")

    def test_a_failed_pre_check_ends_it_before_anything_is_started(self):
        self.unchecked = []
        (self.p.worlds / WORLD / "manifest.json").unlink()
        for outcome, code in ((1, 1), (instance.SettingsError("x"), 2), (KeyboardInterrupt(), 130)):
            self.patch(__main__, "_precheck", self.step("precheck", outcome))
            self.assertEqual(self.run_bench(), code)
            self.assertEqual(self.steps, ["precheck"])
            said = [line for line in self.err.getvalue().splitlines() if "nothing was started" in line]
            self.assertEqual(len(said), 1 if outcome == 1 else 0)
            self.assertTrue(all("--no-precheck" in line for line in said))

    def test_the_real_pre_check_takes_benchs_arguments(self):
        self.patch(__main__, "_precheck", REAL_PRECHECK)
        self.patch(precheck, "run", mock.Mock(return_value=[("one", ["bad"])]))
        self.patch(precheck, "stale", lambda *args: [])
        (self.p.home / "settings.env").write_text(
            "KASTELLAN_LLM_LOCAL_URL=http://h/v1\nKASTELLAN_LLM_LOCAL_MODEL=set\n")
        self.unchecked = []
        for more, model in (((), "set"), (("--model", "given"), "given")):
            self.assertEqual(self.run_bench(*more), 1)
            self.assertEqual(precheck.run.call_args[0][:2], ("http://h/v1", model))
            self.assertEqual(self.steps, [])

    def test_what_run_would_refuse_is_refused_before_up(self):
        for error in (lifecycle.Refused("another kbench run"), instance.IsolationError("x")):
            self.patch(runner, "check_ready", self.step("check_ready", error))
            self.assertEqual(self.run_bench(), 2)
            self.assertEqual(self.steps, ["check_ready"])

    def test_the_skills_named_reach_the_check_and_the_run(self):
        seen = []
        self.patch(runner, "check_ready", lambda p, world_dir, size, split, env, skills, **more: seen.append(skills))
        self.patch(__main__, "_run", lambda args: seen.append(args.skill) or 0)
        self.assertEqual(self.run_bench("--skill", "web"), 0)
        self.assertEqual(self.run_bench(), 0)
        self.assertEqual(seen, [["web"], ["web"], None, None])

    def test_the_purpose_and_the_split_reach_the_check_and_the_run(self):
        seen = []
        self.patch(runner, "check_ready",
                   lambda p, world_dir, size, split, env, skills, purpose=None: seen.append((split, purpose)))
        self.patch(__main__, "_run", lambda args: seen.append((args.split, args.purpose)) or 0)
        self.assertEqual(self.run_bench("--split", "test", "--purpose", "confirming the new prompt"), 0)
        self.assertEqual(self.run_bench(), 0)
        self.assertEqual(seen, [("test", "confirming the new prompt")] * 2 + [("dev", None)] * 2)

    def test_run_takes_a_purpose_and_hands_it_on(self):
        self.patch(__main__, "_run", REAL_RUN)
        (self.p.worlds / WORLD / "manifest.json").write_text('{"seed": 5}')
        self.patch(runner, "read_instance", lambda p: {"world_dir": str(self.p.worlds / WORLD), "world_key": WORLD})
        seen = []
        self.patch(runner, "run", lambda *args, **kwargs: seen.append(kwargs.get("purpose")) or 0)
        self.err = io.StringIO()
        with redirect_stdout(io.StringIO()), redirect_stderr(self.err):
            self.assertEqual(__main__.main(["run", "--size", "quick", "--purpose", "why"]), 0)
            self.assertEqual(__main__.main(["run", "--size", "quick"]), 0)
        self.assertEqual(seen, ["why", None])

    def test_the_real_check_reads_the_world(self):
        self.patch(runner, "check_ready", REAL_CHECK)
        (self.p.worlds / WORLD / "manifest.json").write_text('{"seed": 5}')  # the gates hold it against the name
        (self.p.worlds / WORLD / "questions.json").write_text("[]")
        self.assertEqual(self.run_bench(), 2)
        self.assertEqual(self.steps, [])
        self.assertIn("needs 3 mail questions", self.err.getvalue())

    def test_an_absent_world_is_made_first(self):
        (self.p.worlds / WORLD / "manifest.json").unlink()
        self.run_bench()
        self.assertEqual(self.steps[0], "generate")
        self.patch(__main__, "_generate", self.step("generate", 2))
        self.assertEqual(self.run_bench(), 2)
        self.assertEqual(self.steps, ["generate"])

    def test_the_exit_code_is_scores_unless_down_had_problems(self):
        self.patch(__main__, "_score", self.step("score", 1))
        self.assertEqual(self.run_bench(), 1)
        self.patch(__main__, "_score", self.step("score", 0))
        self.patch(lifecycle, "down", self.step("down", ["live core: x"]))
        self.assertEqual(self.run_bench(), 1)
        self.assertEqual(self.steps[-1], "score")

    def test_down_runs_after_an_error_or_an_interrupt_in_the_run(self):
        for error, code in ((RunError("x"), 1), (KeyboardInterrupt(), 130), (BrokenPipeError(), 1),
                            (lifecycle.Refused("x"), 2), (SystemExit(3), None)):
            self.patch(__main__, "_run", self.step("run", error))
            if code is None:
                with self.assertRaises(SystemExit):
                    self.run_bench()
            else:
                self.assertEqual(self.run_bench(), code)
            self.assertEqual(self.steps, ["check_ready", "up", "run", "down"], error)

    def test_down_runs_after_an_up_that_failed_or_was_interrupted(self):
        # An interrupt may come out of `up` although the instance is fully up.
        for error, code in ((lifecycle.UpError("x"), 1), (KeyboardInterrupt(), 130), (BrokenPipeError(), 1)):
            self.patch(lifecycle, "up", self.step("up", error))
            self.assertEqual(self.run_bench(), code)
            self.assertEqual(self.steps, ["check_ready", "up", "down"])

    def test_what_up_refused_to_touch_is_left_alone(self):
        for error in (lifecycle.Refused("serve already runs"), instance.IsolationError("x"),
                      instance.SettingsError("x")):
            self.patch(lifecycle, "up", self.step("up", error))
            self.assertEqual(self.run_bench(), 2)
            self.assertEqual(self.steps, ["check_ready", "up"])

    def test_each_signal_in_the_run_leads_to_down(self):
        for number in (signal.SIGINT, signal.SIGTERM, signal.SIGHUP):
            self.patch(__main__, "_run", self.step("run", number))
            self.assertEqual(self.run_bench(), 130)
            self.assertEqual(self.steps, ["check_ready", "up", "run", "down"])

    def test_a_signal_just_as_down_begins_does_not_skip_it(self):
        # `up` or `run` took a first signal on handlers of its own, so ours are still armed.
        for first in (0, KeyboardInterrupt()):
            self.patch(__main__, "_run", self.step("run", first))
            self.patch(lifecycle, "down", self.step("down", signal.SIGTERM))
            self.assertEqual(self.run_bench(), 130)
            self.assertEqual(self.steps, ["check_ready", "up", "run", "down", "down", "down went on"])

    def test_down_is_tried_again_while_another_kbench_has_the_lock(self):
        busy = lifecycle.Refused("another kbench up, down or realism is running")
        self.patch(lifecycle, "down", self.step("down", busy, busy, []))
        self.assertEqual(self.run_bench(), 0)
        self.assertEqual(self.steps, ["check_ready", "up", "run", "down", "wait", "down", "wait", "down", "score"])
        self.assertEqual(self.err.getvalue().count("waiting to stop"), 1)

    def test_a_closed_output_while_stopping_is_no_reason_to_stop_stopping(self):
        self.patch(__main__, "_say", mock.Mock(side_effect=BrokenPipeError))
        self.assertEqual(self.run_bench(), 0)
        self.assertEqual(self.steps, ["check_ready", "up", "run", "down", "score"])

    def test_the_real_down_puts_the_live_core_back_after_an_interrupted_run(self):
        outside = test_lifecycle.Outside("setUp")
        outside.setUp()
        self.addCleanup(outside.doCleanups)

        def up(*args, **kwargs):
            outside.p.run.mkdir(parents=True, exist_ok=True)
            live.stop(outside.p, outside.run_fake, outside.h / ".config" / "kastellan")
            return {"binaries_sha256": {}}

        def run(args):
            self.assertEqual(outside.active, "inactive")
            outside.handlers[signal.SIGTERM](signal.SIGTERM, None)

        self.patch(lifecycle, "up", up)
        self.patch(lifecycle, "down", lambda p, call, say: REAL_DOWN(
            outside.p, outside.run_fake, env=outside.env, say=say))
        self.patch(__main__, "_run", run)
        code = self.run_bench()
        self.assertEqual(code, 130, self.err.getvalue())
        self.assertEqual(outside.active, "active")


if __name__ == "__main__":
    unittest.main()
