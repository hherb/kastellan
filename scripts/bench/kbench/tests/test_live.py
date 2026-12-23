"""The live core's stop and restore. `run` is a recorder and `which` a fake: no command is executed."""
from __future__ import annotations

import hashlib
import json
import stat
import tempfile
import unittest
from pathlib import Path
from subprocess import CompletedProcess, TimeoutExpired
from unittest import mock

from kbench import instance, live

UNIT = "kastellan-core.service"
STOP = ["systemctl", "--user", "stop", UNIT]
START = ["systemctl", "--user", "start", UNIT]
TIMER_STOP = ["systemctl", "--user", "stop", "kbench-restore-live.timer"]
TIMER_ASKED = ["systemctl", "--user", "is-active", "kbench-restore-live.timer"]
NET = ["kbench-restore-live.timer", "kbench-restore-live.service"]
CLEAR = [["systemctl", "--user", "stop"] + NET, ["systemctl", "--user", "reset-failed"] + NET]


def cap(argv):
    """The seconds a call is given: stopping or starting the unit takes longer than asking about it."""
    return 60 if argv in (STOP, START) else 20


def hangs_on(*wanted):
    """An `on_call` that times out on the given argv, or on every call of a program."""
    def on_call(argv):
        if argv in wanted or argv[0] in wanted:
            raise TimeoutExpired(argv, cap(argv))
    return on_call


def which(name):
    return "/fake/" + name


class Recorder:
    """A tiny fake of the user manager, `subprocess.run`-shaped."""
    load, stops_timer = "loaded", True

    def __init__(self, word="active", starts=True, fail=(), on_call=None, timer="inactive", arms=True):
        self.timer, self.arms, self.pids = timer, arms, [4321]
        self.word, self.starts, self.fail, self.on_call = word, starts, fail, on_call
        self.calls = []

    def __call__(self, argv, capture_output=False, text=False, timeout=None):
        assert capture_output and text and timeout == cap(argv), (argv, timeout)
        self.calls.append(list(argv))
        if self.on_call:
            self.on_call(argv)
        verb = "arm" if argv[0] == "systemd-run" else argv[2]
        if verb == "is-active" and argv[-1].endswith(".timer"):
            return CompletedProcess(argv, 0 if self.timer == "active" else 3, self.timer + "\n" if self.timer else "", "")
        if verb == "is-active":
            return CompletedProcess(argv, 0 if self.word == "active" else 3,
                                    self.word + "\n" if self.word else "", "")
        if verb == "show":
            if "LoadState" in argv:
                return CompletedProcess(argv, 0, self.load + "\n" if self.load else "", "")
            pid = self.pids.pop(0) if len(self.pids) > 1 else self.pids[0]
            return CompletedProcess(argv, 0, "{}\n".format(pid if self.word == "active" else 0), "")
        if verb in self.fail:
            return CompletedProcess(argv, 1, "", "boom")
        if verb == "arm" and self.arms:
            self.timer = "active"
        if argv == TIMER_STOP and self.stops_timer:
            self.timer = "inactive"
        if argv == STOP:
            self.word = "inactive"
        if argv == START and self.starts:
            self.word = "active"
        return CompletedProcess(argv, 0, "", "")


class Clock:
    def __init__(self):
        self.t = 0.0

    def now(self):
        return self.t

    def sleep(self, seconds):
        self.t += seconds


class Case(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        root = Path(tmp.name)
        self.p = instance.paths({"KBENCH_HOME": str(root / "bench")})
        self.cfg = root / "config"
        self.cfg.mkdir()
        (self.cfg / "env").write_text("CONTENT-ONE")
        (self.cfg / "sub").mkdir()
        (self.cfg / "sub" / "deep").write_text("x")
        self.saved = self.p.run / "live.json"
        self.clock = Clock()

    def stop(self, rec, **kwargs):
        live.stop(self.p, rec, self.cfg, which=which, **kwargs)

    def restore(self, rec):
        return live.restore(self.p, rec, self.cfg, sleep=self.clock.sleep, now=self.clock.now)


class StateTest(Case):
    def test_reports_the_unit_and_hashes_the_top_files(self):
        rec = Recorder()
        self.assertEqual(live.state(rec, self.cfg), {
            "active": True, "main_pid": 4321,
            "config_sha256": {"env": hashlib.sha256(b"CONTENT-ONE").hexdigest()}})
        self.assertEqual(rec.calls, [
            ["systemctl", "--user", "is-active", UNIT],
            ["systemctl", "--user", "show", UNIT, "-p", "MainPID", "--value"]])

    def test_a_unit_on_its_way_up_counts_as_active(self):
        for word in ("activating", "reloading"):
            self.assertTrue(live.active(Recorder(word)))
        for word in ("inactive", "failed", "deactivating"):
            self.assertFalse(live.active(Recorder(word)))

    def test_no_answer_is_not_read_as_inactive(self):
        rec = Recorder("")
        with self.assertRaises(live.LiveError):
            self.stop(rec)
        self.assertFalse(self.saved.exists())
        self.assertNotIn(STOP, rec.calls)


class StopTest(Case):
    def test_saves_state_before_stopping_and_arms_the_safety_net(self):
        order = []
        rec = Recorder(on_call=lambda argv: order.append((argv[0], argv, self.saved.exists())))
        self.stop(rec)
        self.assertEqual([c for c in rec.calls if c[0] == "systemd-run"], [
            ["systemd-run", "--user", "--unit", "kbench-restore-live", "--on-active=10h"] + START])
        self.assertEqual(rec.calls[-1], STOP)
        self.assertEqual([c[0] for c in rec.calls[-3:-1]], ["systemd-run", "systemctl"])
        self.assertEqual(rec.calls[-2], TIMER_ASKED)
        self.assertEqual([saved for name, argv, saved in order if name == "systemd-run" or argv == STOP],
                         [True, True])
        self.assertTrue(json.loads(self.saved.read_text())["active"])
        self.assertNotIn("CONTENT-ONE", self.saved.read_text())

    def test_the_ceiling_is_passed_on(self):
        rec = Recorder()
        self.stop(rec, ceiling_hours=3)
        self.assertIn("--on-active=3h", rec.calls[-3])

    def test_on_an_inactive_unit_stops_nothing(self):
        rec = Recorder("inactive")
        self.stop(rec)
        self.assertEqual({c[2] for c in rec.calls} - {"is-active", "show"}, set())
        self.assertFalse(self.saved.exists())  # there is nothing to put back

    def test_the_config_files_are_read_only_when_the_core_is_really_stopped(self):
        (self.cfg / "gone").symlink_to(self.cfg)
        with mock.patch.object(live, "_hashes", side_effect=AssertionError("read")):
            self.stop(Recorder("inactive"))
            self.assertTrue(live.active(Recorder()))
            self.assertEqual(self.restore(Recorder()), [])
            with self.assertRaisesRegex(AssertionError, "read"):
                self.stop(Recorder())

    def test_the_record_is_for_its_owner_only(self):
        self.stop(Recorder())
        self.assertEqual(stat.S_IMODE(self.saved.stat().st_mode), 0o600)
        self.assertEqual(stat.S_IMODE(self.p.run.stat().st_mode), 0o700)

    def test_without_systemctl_raises(self):
        rec = Recorder()
        with self.assertRaisesRegex(NotImplementedError, "--stop-live is Linux-only for now"):
            live.stop(self.p, rec, self.cfg, which=lambda name: None)
        self.assertEqual(rec.calls, [])
        self.assertFalse(self.saved.exists())

    def test_an_earlier_record_is_not_overwritten(self):
        self.p.run.mkdir(parents=True)
        self.saved.write_text("earlier")
        rec = Recorder()
        with self.assertRaisesRegex(live.LiveError, "kbench down"):
            self.stop(rec)
        self.assertEqual(self.saved.read_text(), "earlier")
        self.assertEqual(rec.calls, [])

    def test_a_safety_net_that_cannot_be_armed_leaves_things_as_found(self):
        rec = Recorder(fail=("arm",))
        with self.assertRaisesRegex(live.LiveError, "safety net"):
            self.stop(rec)
        self.assertNotIn(STOP, rec.calls)
        self.assertFalse(self.saved.exists())

    def test_a_timer_that_is_not_active_after_arming_leaves_the_core_running(self):
        for word in ("inactive", "failed", ""):
            rec = Recorder(arms=False, timer=word)
            with self.assertRaisesRegex(live.NotArmed, "safety net.*left running"):
                self.stop(rec)
            self.assertNotIn(STOP, rec.calls)
            self.assertEqual(rec.calls[-1], TIMER_STOP)
            self.assertFalse(self.saved.exists())

    def test_a_missing_systemd_run_leaves_things_as_found(self):
        def missing(argv):
            if argv[0] == "systemd-run":
                raise FileNotFoundError("systemd-run")

        rec = Recorder(on_call=missing)
        with self.assertRaises(FileNotFoundError):
            self.stop(rec)
        self.assertNotIn(STOP, rec.calls)
        self.assertFalse(self.saved.exists())

    def test_an_older_safety_net_is_cleared_before_the_new_one(self):
        rec = Recorder()
        self.stop(rec)
        self.assertEqual(rec.calls[-5:-3], CLEAR)
        # With nothing left over both commands fail, which is no matter.
        self.assertEqual(self.restore(rec), [])
        self.stop(Recorder(fail=("reset-failed",)))

    def test_an_interrupt_just_after_arming_disarms_and_forgets(self):
        def interrupt(argv):
            if argv[0] == "systemd-run":
                raise KeyboardInterrupt

        rec = Recorder(on_call=interrupt)
        with self.assertRaises(KeyboardInterrupt):
            self.stop(rec)
        self.assertEqual(rec.calls[-1], TIMER_STOP)
        self.assertNotIn(STOP, rec.calls)
        self.assertFalse(self.saved.exists())

    def test_the_record_goes_even_if_disarming_hangs(self):
        rec = Recorder(on_call=hangs_on("systemd-run", TIMER_STOP))
        with self.assertRaises(live.LiveError):
            self.stop(rec)
        self.assertNotIn(STOP, rec.calls)
        self.assertFalse(self.saved.exists())

    def test_a_state_that_hangs_changes_nothing(self):
        rec = Recorder(on_call=hangs_on("systemctl"))
        with self.assertRaisesRegex(live.LiveError, "is-active.*20 seconds"):
            self.stop(rec)
        self.assertEqual(len(rec.calls), 1)
        self.assertFalse(self.saved.exists())

    def test_a_stop_that_hangs_keeps_the_record_and_the_safety_net(self):
        rec = Recorder(on_call=hangs_on(STOP))
        with self.assertRaisesRegex(live.LiveError, "60 seconds"):
            self.stop(rec)
        self.assertEqual(rec.calls[-1], STOP)
        self.assertTrue(self.saved.exists())

    def test_a_failed_stop_raises_and_keeps_the_record(self):
        rec = Recorder(fail=("stop",))
        with self.assertRaises(live.LiveError):
            self.stop(rec)
        self.assertTrue(self.saved.exists())


class RestoreTest(Case):
    def stopped(self, word="active"):
        rec = Recorder(word)
        self.stop(rec)
        rec.calls.clear()
        return rec

    def test_starts_the_unit_then_disarms(self):
        rec = self.stopped()
        self.assertEqual(self.restore(rec), [])
        self.assertIn(START, rec.calls)
        self.assertGreater(rec.calls.index(TIMER_STOP), rec.calls.index(START))
        self.assertFalse(self.saved.exists())

    def test_starts_the_unit_only_if_it_was_active(self):
        self.p.run.mkdir(parents=True)  # as an earlier version of this tool recorded it
        self.saved.write_text('{"active": false, "main_pid": 0, "config_sha256": %s}' % json.dumps(
            live._hashes(self.cfg)))
        rec = Recorder("inactive")
        self.assertEqual(self.restore(rec), [])
        self.assertNotIn(START, rec.calls)
        self.assertIn(TIMER_STOP, rec.calls)
        self.assertFalse(self.saved.exists())

    def test_reports_a_timer_that_is_still_armed_and_carries_on(self):
        rec = self.stopped()
        rec.stops_timer = False
        (self.cfg / "env").write_text("CONTENT-TWO")
        self.assertEqual(self.restore(rec), [
            "The config file env changed.", "the safety-net timer could not be stopped"])
        self.assertEqual(rec.calls[-1],
                         ["systemctl", "--user", "is-active", "kbench-restore-live.timer"])
        self.assertFalse(self.saved.exists())

    def test_no_answer_about_the_timer_is_not_read_as_stopped(self):
        rec = self.stopped()
        rec.on_call = lambda argv: setattr(rec, "timer", "")
        self.assertEqual(self.restore(rec), ["could not tell whether the safety-net timer was stopped"])

    def test_a_crash_loop_is_not_taken_for_a_core_that_is_back(self):
        rec = self.stopped()
        rec.pids = list(range(100, 400))  # another process at every look
        problems = self.restore(rec)
        self.assertEqual(len(problems), 1)
        self.assertRegex(problems[0], "did not become and stay active within 60 seconds")
        self.assertNotIn(TIMER_STOP, rec.calls)
        self.assertTrue(self.saved.exists())

    def test_one_restart_is_waited_out(self):
        rec = self.stopped()
        rec.pids = [100, 101, 102, 102]
        self.assertEqual(self.restore(rec), [])
        self.assertGreaterEqual(self.clock.t, 4)
        self.assertFalse(self.saved.exists())

    def test_starting_it_by_hand_is_advised_only_if_it_is_not_running(self):
        by_hand = "start {} by hand".format(UNIT)
        for hanging, advised in ((START, True), (TIMER_STOP, False), (TIMER_ASKED, False)):
            rec = self.stopped()
            rec.on_call = hangs_on(hanging)
            problems = self.restore(rec)
            self.assertIn("run `kbench down` again", problems[0])
            self.assertEqual(by_hand in problems[0], advised, hanging)
            self.saved.unlink()

    def test_a_call_that_hangs_is_a_problem_and_keeps_the_record_and_the_safety_net(self):
        is_active = ["systemctl", "--user", "is-active", UNIT]
        for hanging in (START, is_active, TIMER_STOP):
            rec = self.stopped()
            rec.on_call = hangs_on(hanging)
            (self.cfg / "env").write_text("CONTENT-TWO")
            problems = self.restore(rec)
            self.assertEqual(len(problems), 2, hanging)
            self.assertRegex(problems[0], "{} seconds.*kbench down".format(cap(hanging)))
            self.assertEqual(problems[1], "The config file env changed.")
            self.assertTrue(self.saved.exists())
            if hanging is not TIMER_STOP:
                self.assertNotIn(TIMER_STOP, rec.calls)
            self.saved.unlink()
            (self.cfg / "env").write_text("CONTENT-ONE")

    def test_reports_a_changed_config_file(self):
        rec = self.stopped()
        (self.cfg / "env").write_text("CONTENT-TWO")
        problems = self.restore(rec)
        self.assertEqual(problems, ["The config file env changed."])
        self.assertFalse(self.saved.exists())

    def test_reports_files_that_appeared_or_disappeared(self):
        rec = self.stopped()
        (self.cfg / "env").unlink()
        (self.cfg / "new").write_text("y")
        self.assertEqual(self.restore(rec), [
            "The config file env disappeared.", "The config file new appeared."])

    def test_a_unit_that_does_not_come_back_keeps_the_safety_net_and_the_record(self):
        rec = self.stopped()
        rec.starts = False
        problems = self.restore(rec)
        self.assertEqual(len(problems), 1)
        self.assertIn("did not become and stay active within 60 seconds", problems[0])
        self.assertGreaterEqual(self.clock.t, 60)
        self.assertNotIn(TIMER_STOP, rec.calls)
        self.assertTrue(self.saved.exists())

    def test_an_unreadable_record_is_reported_and_nothing_is_disarmed(self):
        self.p.run.mkdir(parents=True)
        for text in ("{", "[]", '{"active": "yes", "config_sha256": {}}', '{"active": true}'):
            self.saved.write_text(text)
            rec = Recorder("inactive")
            problems = self.restore(rec)
            self.assertEqual(len(problems), 1, text)
            self.assertIn("live.json", problems[0])
            self.assertEqual(rec.calls, [])
            self.assertTrue(self.saved.exists())

    def test_without_live_json_does_nothing(self):
        rec = Recorder()
        self.assertEqual(self.restore(rec), [])
        self.assertEqual(rec.calls, [])


class LooksTest(Case):
    def test_whether_there_is_such_a_unit(self):
        for word, wanted in (("loaded", True), ("not-found", False), ("masked", False)):
            rec = Recorder()
            rec.load = word
            self.assertEqual(live.loaded(rec), wanted)
        rec.load = ""
        with self.assertRaises(live.LiveError):
            live.loaded(rec)

    def test_whether_the_timer_is_armed(self):
        for word, wanted in (("active", True), ("inactive", False), ("", None)):
            self.assertIs(live.armed(Recorder(timer=word)), wanted)

        def missing(argv):
            raise FileNotFoundError(argv[0])

        self.assertIsNone(live.armed(Recorder(on_call=missing)))

    def test_a_daemon_is_known_by_its_program_whatever_the_unit_says(self):
        exes = {"1": PermissionError("not yours"), "77": "/h/.local/lib/kastellan/kastellan", "78": "/b/kastellan",
                "79": None, "80": "/h/.local/lib/kastellan/kastellan"}

        def exe(pid):
            found = exes[str(pid)]
            if isinstance(found, Exception):
                raise found
            return found

        got = live.daemons(Path("/h"), platform="linux", listdir=lambda path: ["self", "meminfo"] + sorted(exes), exe=exe)
        self.assertEqual(got, {77, 80})
        self.assertIsNone(live.daemons(Path("/h"), platform="darwin", listdir=None, exe=None))


if __name__ == "__main__":
    unittest.main()
