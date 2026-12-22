"""`up`, `down` and `status` with every program faked. Nothing here starts or signals a process."""
from __future__ import annotations

import json
import os
import tempfile
import unittest
from pathlib import Path
from subprocess import CompletedProcess
from unittest import mock

from kbench import lifecycle
from kbench.instance import IsolationError, paths
from kbench.lifecycle import registry_tools, rotate_state, shown_settings
from kbench.procs import StopError


class Case(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.tmp = Path(tmp.name).resolve()
        self.h = self.tmp / "home"
        self.h.mkdir()
        self.env = {"HOME": str(self.h)}
        self.p = paths({"HOME": str(self.h), "KBENCH_HOME": str(self.tmp / "bench")})


class RotateTest(Case):
    def test_old_state_and_artifacts_are_moved_aside_and_empty_ones_made(self):
        for name in ("state", "artifacts"):
            (self.p.home / name).mkdir(parents=True)
            (self.p.home / name / "f").write_text(name)
        old = rotate_state(self.p, "20261222T010203")
        self.assertEqual(old, self.p.home / "old" / "20261222T010203")
        for name in ("state", "artifacts"):
            self.assertEqual((old / name / "f").read_text(), name)
            self.assertEqual(os.listdir(str(self.p.home / name)), [])

    def test_a_first_start_has_nothing_to_move(self):
        self.assertIsNone(rotate_state(self.p, "20261222T010203"))
        self.assertTrue(self.p.state.is_dir() and self.p.artifacts.is_dir())
        self.assertFalse((self.p.home / "old").exists())

    def test_the_same_second_twice_overwrites_nothing(self):
        for _ in range(2):
            (self.p.home / "state").mkdir(parents=True, exist_ok=True)
            (self.p.home / "state" / "f").write_text("x")
            if _ == 0:
                rotate_state(self.p, "s")
        with self.assertRaises(OSError):
            rotate_state(self.p, "s")


class RegistryTest(Case):
    def test_reads_the_tool_names_from_the_audit_mirror(self):
        self.assertIsNone(registry_tools(self.p.state))
        self.p.state.mkdir(parents=True)
        self.assertIsNone(registry_tools(self.p.state))
        rows = [{"action": "l0.seeded", "payload": {}},
                {"action": "registry.loaded", "payload": {"tools": [{"name": "mail"}, {"name": "web-fetch"}]}}]
        log = self.p.state / "audit-2026-12-22.jsonl"
        log.write_text("\n".join(json.dumps(r) for r in rows)[:-9])  # a row still being written
        self.assertIsNone(registry_tools(self.p.state))
        log.write_text("".join(json.dumps(r) + "\n" for r in rows))
        self.assertEqual(registry_tools(self.p.state), ["mail", "web-fetch"])


class ShownSettingsTest(unittest.TestCase):
    def test_a_secret_is_never_shown(self):
        got = shown_settings({"KASTELLAN_LLM_FRONTIER_API_KEY": "s1", "KASTELLAN_LLM_X_TOKEN": "s2",
                              "KASTELLAN_LLM_LOCAL_URL": "https://u:s3@h/v1", "KASTELLAN_LLM_LOCAL_MODEL": "m",
                              "KASTELLAN_LLM_Q": "http://h/?k=s4", "KASTELLAN_LLM_TIMEOUT_MS": "5"})
        self.assertEqual(got["KASTELLAN_LLM_LOCAL_MODEL"], "m")
        self.assertEqual(got["KASTELLAN_LLM_TIMEOUT_MS"], "5")
        for secret in ("s1", "s2", "s3", "s4"):
            self.assertNotIn(secret, json.dumps(got))


class UpDownTest(Case):
    """The order of refusals, and what a failure leaves. Every program is a fake."""

    def setUp(self):
        super().setUp()
        self.env["USER"] = "u"
        self.env["KBENCH_LOCALMAIL_BIN"] = str(self.tmp / "localmail")
        self.env["KBENCH_PG_BIN"] = "/pg/bin"
        (self.tmp / "localmail").write_text("")
        self.settings = self.tmp / "settings.env"
        self.settings.write_text("KASTELLAN_LLM_LOCAL_MODEL=m\n")
        self.src = self.tmp / "release"
        self.src.mkdir()
        self.calls, self.active, self.said = [], "active", []
        verify = mock.patch.object(lifecycle.world, "verify", lambda world_dir: self.unsound)
        verify.start()
        self.addCleanup(verify.stop)
        self.unsound = []

    def run_fake(self, argv, **kwargs):
        self.calls.append(argv)
        return CompletedProcess(argv, 0, self.active + "\n" if "is-active" in argv else "", "")

    def up(self, mode):
        return lifecycle.up(self.p, self.p.worlds / "s1", self.settings, None, self.src, mode,
                           self.run_fake, env=self.env, say=self.said.append)

    def refused(self, pattern, mode="beside-live"):
        with self.assertRaisesRegex(lifecycle.Refused, pattern):
            self.up(mode)
        self.assertEqual(self.said, [])
        self.assertFalse(self.p.home.exists())
        # Asked about the live unit at most; nothing was changed.
        for argv in self.calls:
            self.assertIn(argv[2], ("is-active", "show"))

    def test_an_active_or_unknown_live_core_needs_a_choice(self):
        for self.active in ("active", ""):
            self.refused("--beside-live", mode=None)

    def test_missing_settings_name_the_allowed_keys(self):
        self.settings.unlink()
        self.refused("KASTELLAN_PLANNER_MODE")

    def test_an_unsound_world_and_missing_programs_are_refused(self):
        self.unsound = ["questions.json is missing."]
        self.refused("questions.json is missing")
        self.unsound = []
        self.src.rmdir()
        self.refused("build-release.sh")

    def test_an_instance_that_runs_is_left_running(self):
        with mock.patch.object(lifecycle, "running", lambda p, name: 77):
            self.refused("pid 77")

    def test_a_failure_names_its_step_and_runs_down(self):
        with self.assertRaisesRegex(lifecycle.UpError, "binaries.*lacks kastellan"):
            self.up("beside-live")
        self.assertIn("daemon: not running", self.said)
        self.assertIn("live core: was not stopped by kbench; left alone", self.said)
        self.assertNotIn("stop", [word for argv in self.calls for word in argv])

    def test_down_with_nothing_there_reports_each_part_and_no_problem(self):
        self.assertEqual(lifecycle.down(self.p, self.run_fake, env=self.env, say=self.said.append), [])
        self.assertEqual(self.said, [
            "daemon: not running", "serve: not running", "Postgres: not running",
            "live core: was not stopped by kbench; left alone"])
        self.assertEqual(self.calls, [])

    def test_down_goes_on_after_a_process_that_will_not_stop(self):
        def stop(p, name):
            raise StopError(name + " is still running")

        with mock.patch.object(lifecycle, "stop_pid", stop):
            problems = lifecycle.down(self.p, self.run_fake, env=self.env, say=self.said.append)
        self.assertEqual(problems, ["daemon: daemon is still running", "serve: serve is still running"])
        self.assertIn("Postgres: not running", self.said)

    def test_a_bad_home_is_refused_by_down_and_status(self):
        env = dict(self.env, KBENCH_HOME=str(self.h / ".config" / "kastellan"))
        for act in (lifecycle.down, lifecycle.status):
            with self.assertRaises(IsolationError):
                act(paths(env), self.run_fake, env=env)


if __name__ == "__main__":
    unittest.main()
