"""The instance's pure parts. Nothing here starts or signals a process."""
from __future__ import annotations

import hashlib
import json
import os
import stat
import tempfile
import unittest
from pathlib import Path
from subprocess import CompletedProcess
from unittest import mock

from kbench import instance
from kbench.instance import (
    IsolationError, MailEndpoint, SettingsError, StopError, assert_isolated, cli_env, copy_binaries, daemon_env,
    paths, pg_bin_dir, read_settings, registry_tools, rotate_state, runs_dir, shown_settings,
)

REQUIRED = ("kastellan", "kastellan-cli", "kastellan-db-init", "kastellan-worker-mail",
            "kastellan-worker-egress-proxy")


class Case(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.tmp = Path(tmp.name).resolve()
        self.h = self.tmp / "home"
        self.h.mkdir()
        self.env = {"HOME": str(self.h)}
        self.p = paths({"HOME": str(self.h), "KBENCH_HOME": str(self.tmp / "bench")})
        self.base = {"HOME": str(self.h), "USER": "u", "PATH": "/bin",
                     "XDG_RUNTIME_DIR": "/run/user/1", "DBUS_SESSION_BUS_ADDRESS": "unix:path=/b"}


class PathsTest(Case):
    def test_layout_under_the_default_home_and_nothing_created(self):
        p = paths(self.env)
        home = self.h / ".local" / "share" / "kastellan-bench"
        self.assertEqual(p.home, home)
        self.assertEqual(p.pg_data, home / "pg" / "data")
        self.assertEqual(p.pg_sockets, home / "pg" / "data" / "sockets")
        for name in ("bin", "state", "artifacts", "prompts", "seeds", "logs", "run", "worlds", "lm",
                     "fastembed"):
            self.assertEqual(getattr(p, name), home / name)
        self.assertEqual(os.listdir(str(self.h)), [])

    def test_kbench_home_wins_and_a_relative_one_is_made_absolute(self):
        self.assertEqual(paths({"KBENCH_HOME": "/x/y"}).home, Path("/x/y"))
        self.assertTrue(paths({"KBENCH_HOME": "rel"}).state.is_absolute())

    def test_runs_dir(self):
        self.assertEqual(runs_dir(self.env), self.h / ".local/state/kastellan/bench")
        self.assertEqual(runs_dir(dict(self.env, KBENCH_RUNS="/r")), Path("/r"))

    def test_runs_dir_refuses_any_other_place_in_a_live_directory(self):
        for bad in (".config/kastellan", ".local/state/kastellan", ".local/share/kastellan/x",
                    ".local/state/kastellan/bench/.."):
            with self.assertRaises(IsolationError):
                runs_dir(dict(self.env, KBENCH_RUNS=str(self.h / bad)))


class IsolationTest(Case):
    def refused(self, home):
        env = dict(self.env, KBENCH_HOME=str(home))
        with self.assertRaises(IsolationError, msg=str(home)):
            assert_isolated(paths(env), env)

    def test_home_inside_a_live_directory_is_refused(self):
        for bad in [".local/share/kastellan", ".local/share/kastellan/bench", ".config/kastellan",
                    ".config/localmail/x", ".local/state/kastellan", ".local/state/kastellan/bench"]:
            self.refused(self.h / bad)

    def test_home_containing_a_live_directory_is_refused(self):
        for bad in [self.h, self.h / ".config", self.h / ".local/share", self.tmp, Path("/")]:
            self.refused(bad)

    def test_a_symlink_or_dot_dot_does_not_slip_past(self):
        live = self.h / ".config" / "kastellan"
        live.mkdir(parents=True)
        (self.tmp / "link").symlink_to(live)
        self.refused(self.tmp / "link")
        self.refused(self.tmp / "link" / "bench")
        self.refused(self.h / "a" / ".." / ".config" / "kastellan")

    def test_a_difference_of_case_only_does_not_slip_past(self):
        self.refused(self.h / ".Config" / "Kastellan")

    def test_a_sub_directory_linked_into_a_live_directory_is_refused(self):
        live = self.h / ".local" / "state" / "kastellan"
        live.mkdir(parents=True)
        (self.tmp / "bench").mkdir()
        (self.tmp / "bench" / "state").symlink_to(live)
        self.refused(self.tmp / "bench")

    def test_no_home_variable_is_refused(self):
        with self.assertRaises(IsolationError):
            assert_isolated(self.p, {})

    def test_a_home_of_its_own_that_does_not_exist_yet_is_fine(self):
        assert_isolated(self.p, self.env)
        assert_isolated(paths(self.env), self.env)


class SettingsTest(Case):
    def write(self, text):
        path = self.tmp / "settings"
        path.write_bytes(text.encode("utf-8"))
        return path

    def test_refuse_an_instance_key_by_name(self):
        for key in ["KASTELLAN_DATA_DIR", "KASTELLAN_STATE_DIR", "KASTELLAN_MAIL_ENDPOINT",
                    "KASTELLAN_MATRIX_HOMESERVER", "PATH", "KASTELLAN_PLANNER_MODEX", "KASTELLAN_LLM_",
                    " KASTELLAN_LLM_X", "KASTELLAN_LLM_X ", "export KASTELLAN_LLM_X", "kastellan_llm_x"]:
            with self.assertRaisesRegex(SettingsError, key):
                read_settings(self.write(key + "=/x\n"))

    def test_values_are_verbatim(self):
        s = read_settings(self.write(
            '# c\n\nKASTELLAN_LLM_X={"a": "b=c"}\nKASTELLAN_PLANNER_MODE=notebook\n'))
        self.assertEqual(s, {"KASTELLAN_LLM_X": '{"a": "b=c"}', "KASTELLAN_PLANNER_MODE": "notebook"})

    def test_only_the_line_terminator_is_removed(self):
        s = read_settings(self.write('KASTELLAN_LLM_A= "q" \t\r\nKASTELLAN_LLM_B=a\x0cb\u2028c  '))
        self.assertEqual(s, {"KASTELLAN_LLM_A": ' "q" \t', "KASTELLAN_LLM_B": "a\x0cb\u2028c  "})

    def test_a_line_without_equals_names_its_number_and_not_its_text(self):
        with self.assertRaisesRegex(SettingsError, "line 3") as caught:
            read_settings(self.write("# c\n\nsk-something\n"))
        self.assertNotIn("sk-something", str(caught.exception))

    def test_a_duplicate_key_is_refused(self):
        with self.assertRaisesRegex(SettingsError, "KASTELLAN_LLM_X"):
            read_settings(self.write("KASTELLAN_LLM_X=1\nKASTELLAN_LLM_X=2\n"))

    def test_a_nul_in_a_value_names_its_line(self):
        with self.assertRaisesRegex(SettingsError, "line 2.*NUL"):
            read_settings(self.write("# c\nKASTELLAN_LLM_X=a\0b\n"))

    def test_an_unreadable_file_is_a_settings_error(self):
        with self.assertRaises(SettingsError):
            read_settings(self.tmp / "absent")
        (self.tmp / "settings").write_bytes(b"\xff\xfe")
        with self.assertRaises(SettingsError):
            read_settings(self.tmp / "settings")


class EnvTest(Case):
    def test_daemon_env_is_built_from_nothing_else(self):
        base = dict(self.base, KASTELLAN_DATA_DIR="/live", SECRET="x")
        env = daemon_env(self.p, {"KASTELLAN_LLM_LOCAL_MODEL": "m1"}, None, base, model="m2")
        p = self.p
        self.assertEqual(env, dict(
            self.base,
            KASTELLAN_DATA_DIR=str(p.pg_data), KASTELLAN_STATE_DIR=str(p.state),
            KASTELLAN_ARTIFACTS_ROOT=str(p.artifacts), KASTELLAN_PROMPTS_DIR=str(p.prompts),
            KASTELLAN_L0_RULES_FILE=str(p.seeds / "memory" / "l0_meta_rules.toml"),
            KASTELLAN_EGRESS_FORCE_ROUTING="1", KASTELLAN_LLM_LOCAL_MODEL="m2"))

    def test_absent_pass_through_variables_stay_absent_and_no_model_keeps_the_setting(self):
        env = daemon_env(self.p, {"KASTELLAN_LLM_LOCAL_MODEL": "m1"}, None, {"HOME": "/h"}, None)
        self.assertEqual(env["KASTELLAN_LLM_LOCAL_MODEL"], "m1")
        for name in ("USER", "PATH", "XDG_RUNTIME_DIR", "DBUS_SESSION_BUS_ADDRESS"):
            self.assertNotIn(name, env)

    def test_settings_handed_in_cannot_override_the_instance(self):
        with self.assertRaisesRegex(SettingsError, "KASTELLAN_DATA_DIR"):
            daemon_env(self.p, {"KASTELLAN_DATA_DIR": "/live"}, None, self.base, None)

    def test_mail_endpoint_adds_three_keys_and_valid_json(self):
        mail = MailEndpoint("https://127.0.0.1:18743", self.p.lm / "t", self.p.lm / "c.pem")
        env = daemon_env(self.p, {}, mail, self.base, None)
        without = daemon_env(self.p, {}, None, self.base, None)
        self.assertEqual(set(env) - set(without), {
            "KASTELLAN_MAIL_ENDPOINT", "KASTELLAN_MAIL_TOKEN_FILE", "KASTELLAN_EGRESS_UPSTREAM_EXTRA_CA"})
        self.assertEqual(env["KASTELLAN_MAIL_ENDPOINT"], "https://127.0.0.1:18743")
        self.assertEqual(env["KASTELLAN_MAIL_TOKEN_FILE"], str(self.p.lm / "t"))
        self.assertEqual(env["KASTELLAN_EGRESS_UPSTREAM_EXTRA_CA"],
                         '{"127.0.0.1":"%s"}' % (self.p.lm / "c.pem"))

    def test_a_newline_or_nul_in_any_value_is_refused(self):
        for bad in ("a\nb", "a\0b"):
            with self.assertRaisesRegex(SettingsError, "KASTELLAN_LLM_X"):
                daemon_env(self.p, {"KASTELLAN_LLM_X": bad}, None, self.base, None)
            with self.assertRaisesRegex(SettingsError, "KASTELLAN_LLM_LOCAL_MODEL"):
                daemon_env(self.p, {}, None, self.base, bad)
            with self.assertRaisesRegex(SettingsError, "USER"):
                daemon_env(self.p, {}, None, dict(self.base, USER=bad), None)

    def test_cli_env_always_names_the_bench_cluster(self):
        for base in (dict(self.base, KASTELLAN_DATA_DIR="/live", SECRET="x"), {}):
            want = {k: v for k, v in base.items() if k in self.base}
            want["KASTELLAN_DATA_DIR"] = str(self.p.pg_data)
            self.assertEqual(cli_env(self.p, base), want)


class PgBinTest(Case):
    def runner(self, stdout=None, code=0):
        def run(argv, **kwargs):
            self.assertEqual(argv, ["pg_config", "--bindir"])
            if stdout is None:
                raise FileNotFoundError("pg_config")
            return CompletedProcess(argv, code, stdout, "")
        return run

    def make(self, version, with_pg_ctl=True):
        d = self.tmp / "pg" / version / "bin"
        d.mkdir(parents=True)
        if with_pg_ctl:
            (d / "pg_ctl").write_text("")
        return d

    def test_the_variable_wins(self):
        self.assertEqual(pg_bin_dir({"KBENCH_PG_BIN": "/v"}, run=self.runner("/c\n")), Path("/v"))

    def test_then_pg_config(self):
        self.assertEqual(pg_bin_dir({}, run=self.runner("/c\n")), Path("/c"))

    def test_then_the_newest_known_directory_with_pg_ctl(self):
        self.make("9")
        newest = self.make("16")
        self.make("17", with_pg_ctl=False)
        patterns = (str(self.tmp / "pg" / "*" / "bin"),)
        for run in (self.runner(None), self.runner("", 1), self.runner("")):
            self.assertEqual(pg_bin_dir({}, run=run, patterns=patterns), newest)

    def test_else_a_clear_error(self):
        with self.assertRaisesRegex(FileNotFoundError, "KBENCH_PG_BIN"):
            pg_bin_dir({}, run=self.runner(None), patterns=(str(self.tmp / "no" / "*"),))


class CopyTest(Case):
    def build(self, names=REQUIRED):
        src = self.tmp / "release"
        src.mkdir()
        for name in names:
            (src / name).write_text("bytes of " + name)
            (src / name).chmod(0o700)
        return src

    def test_copies_only_the_binaries_and_reports_digests(self):
        src = self.build(REQUIRED + ("kastellan-extra",))
        (src / "kastellan.d").write_text("x")
        (src / "kastellan.d").chmod(0o700)
        (src / "kastellan-notexec").write_text("x")
        (src / "other").write_text("x")
        (src / "other").chmod(0o700)
        (src / "kastellan-dir").mkdir()
        dst = self.tmp / "bin"
        dst.mkdir()
        (dst / "kastellan").write_text("old")
        old_inode = (dst / "kastellan").stat().st_ino
        got = copy_binaries(src, dst)
        want = sorted(REQUIRED + ("kastellan-extra",))
        self.assertEqual(sorted(got), want)
        self.assertEqual(sorted(os.listdir(str(dst))), want)
        for name in want:
            self.assertEqual((dst / name).read_text(), "bytes of " + name)
            self.assertEqual(stat.S_IMODE((dst / name).stat().st_mode), 0o755)
            self.assertEqual(got[name], hashlib.sha256((dst / name).read_bytes()).hexdigest())
        # Renamed into place, not written over: a running binary keeps its file.
        self.assertNotEqual((dst / "kastellan").stat().st_ino, old_inode)

    def test_names_what_is_missing(self):
        src = self.build(("kastellan", "kastellan-cli", "kastellan-db-init"))
        with self.assertRaisesRegex(FileNotFoundError,
                                    "kastellan-worker-mail, kastellan-worker-egress-proxy"):
            copy_binaries(src, self.tmp / "bin")
        self.assertFalse((self.tmp / "bin").exists())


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
        verify = mock.patch.object(instance.world, "verify", lambda world_dir: self.unsound)
        verify.start()
        self.addCleanup(verify.stop)
        self.unsound = []

    def run_fake(self, argv, **kwargs):
        self.calls.append(argv)
        return CompletedProcess(argv, 0, self.active + "\n" if "is-active" in argv else "", "")

    def up(self, mode):
        return instance.up(self.p, self.p.worlds / "s1", self.settings, None, self.src, mode,
                           self.run_fake, env=self.env, say=self.said.append)

    def refused(self, pattern, mode="beside-live"):
        with self.assertRaisesRegex(instance.Refused, pattern):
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
        with mock.patch.object(instance, "running", lambda p, name: 77):
            self.refused("pid 77")

    def test_a_failure_names_its_step_and_runs_down(self):
        with self.assertRaisesRegex(instance.UpError, "binaries.*lacks kastellan"):
            self.up("beside-live")
        self.assertIn("daemon: not running", self.said)
        self.assertIn("live core: was not stopped by kbench; left alone", self.said)
        self.assertNotIn("stop", [word for argv in self.calls for word in argv])

    def test_down_with_nothing_there_reports_each_part_and_no_problem(self):
        self.assertEqual(instance.down(self.p, self.run_fake, env=self.env, say=self.said.append), [])
        self.assertEqual(self.said, [
            "daemon: not running", "serve: not running", "Postgres: not running",
            "live core: was not stopped by kbench; left alone"])
        self.assertEqual(self.calls, [])

    def test_down_goes_on_after_a_process_that_will_not_stop(self):
        def stop(p, name):
            raise StopError(name + " is still running")

        with mock.patch.object(instance, "stop_pid", stop):
            problems = instance.down(self.p, self.run_fake, env=self.env, say=self.said.append)
        self.assertEqual(problems, ["daemon: daemon is still running", "serve: serve is still running"])
        self.assertIn("Postgres: not running", self.said)

    def test_a_bad_home_is_refused_by_down_and_status(self):
        env = dict(self.env, KBENCH_HOME=str(self.h / ".config" / "kastellan"))
        for act in (instance.down, instance.status):
            with self.assertRaises(IsolationError):
                act(paths(env), self.run_fake, env=env)


if __name__ == "__main__":
    unittest.main()
