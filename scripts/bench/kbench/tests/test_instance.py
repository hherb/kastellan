"""The instance's pure parts. Nothing here signals a real process: `kill` is always a fake."""
from __future__ import annotations

import hashlib
import json
import os
import signal
import stat
import sys
import tempfile
import unittest
from pathlib import Path
from subprocess import CompletedProcess

from kbench import instance
from kbench.instance import (
    IsolationError, MailEndpoint, SettingsError, StopError, assert_isolated, cli_env, copy_binaries,
    daemon_env, paths, pg_bin_dir, proc_exe, proc_start, read_settings, runs_dir, stop_pid, write_pid,
)

EXE = "/bench/bin/kastellan"
TOKEN = "boot:100"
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


class ProcExeTest(Case):
    def test_reads_the_link_and_strips_deleted(self):
        seen = []

        def readlink(path):
            seen.append(path)
            return "/bench/bin/kastellan (deleted)"

        self.assertEqual(proc_exe(77, platform="linux", readlink=readlink), EXE)
        self.assertEqual(seen, ["/proc/77/exe"])

    def test_no_such_process_is_none(self):
        for error in (FileNotFoundError, ProcessLookupError):
            def fail(path):
                raise error(path)

            self.assertIsNone(proc_exe(77, platform="linux", readlink=fail))
            self.assertIsNone(proc_start(77, platform="linux", read=fail))

    def test_any_other_error_propagates(self):
        def fail(*args, **kwargs):
            raise PermissionError("no")

        with self.assertRaises(PermissionError):
            proc_exe(77, platform="linux", readlink=fail)
        with self.assertRaises(PermissionError):
            proc_start(77, platform="linux", read=fail)
        for ask in (proc_exe, proc_start):
            with self.assertRaises(PermissionError):
                ask(77, platform="darwin", run=fail)

    def test_a_missing_ps_is_not_a_missing_process(self):
        def run(argv, **kwargs):
            raise FileNotFoundError("ps")

        for ask in (proc_exe, proc_start):
            with self.assertRaises(FileNotFoundError):
                ask(77, platform="darwin", run=run)

    def test_start_token_counts_fields_from_the_last_parenthesis(self):
        fields = [b"S"] + [str(n).encode() for n in range(4, 22)] + [b"987654", b"23"]
        files = {"/proc/77/stat": b"77 (a b) c) " + b" ".join(fields) + b"\n",
                 "/proc/sys/kernel/random/boot_id": b"ab-cd\n"}
        self.assertEqual(proc_start(77, platform="linux", read=files.__getitem__), "ab-cd:987654")

    def test_elsewhere_asks_ps(self):
        def run(argv, **kwargs):
            asked.append(argv)
            return CompletedProcess(argv, code, out, "")

        asked, code, out = [], 0, EXE + "\n"
        self.assertEqual(proc_exe(77, platform="darwin", run=run), EXE)
        out = "  Tue Dec 22 10:00:00 2026\n"
        self.assertEqual(proc_start(77, platform="darwin", run=run), "Tue Dec 22 10:00:00 2026")
        self.assertEqual(asked, [["ps", "-o", "comm=", "-p", "77"], ["ps", "-o", "lstart=", "-p", "77"]])
        code, out = 1, ""
        self.assertIsNone(proc_exe(77, platform="darwin", run=run))
        self.assertIsNone(proc_start(77, platform="darwin", run=run))

    @unittest.skipUnless(sys.platform.startswith("linux"), "reads /proc")
    def test_smoke_on_this_process(self):
        self.assertEqual(proc_exe(os.getpid()), os.path.realpath(sys.executable))
        self.assertRegex(proc_start(os.getpid()), r"^[0-9a-f-]{36}:[0-9]+$")


class Fake:
    """A process table of one pid. It dies on the signals in `dies_on`."""

    def __init__(self, exe=EXE, token=TOKEN, dies_on=(signal.SIGTERM,), lingers=0):
        self.exe, self.token, self.dies_on, self.lingers = exe, token, dies_on, lingers
        self.sent, self.slept, self.dying = [], [], False

    def kill(self, pid, sig):
        self.sent.append((pid, sig))
        self.dying = self.dying or sig in self.dies_on

    def sleep(self, seconds):
        self.slept.append(seconds)
        if self.dying:
            if self.lingers:
                self.lingers -= 1
            else:
                self.exe = self.token = None

    def proc_exe(self, pid):
        return self.exe

    def proc_start(self, pid):
        return self.token


class PidTest(Case):
    def setUp(self):
        super().setUp()
        self.pidfile = self.p.run / "daemon.pid"

    def write(self, pid=4242, exe=EXE):
        write_pid(self.p, "daemon", pid, exe, proc_start=lambda pid: TOKEN)

    def stop(self, fake, **kwargs):
        return stop_pid(self.p, "daemon", proc_exe=fake.proc_exe, proc_start=fake.proc_start,
                        kill=fake.kill, sleep=fake.sleep, **kwargs)

    def assert_stale(self, fake):
        self.assertEqual((self.stop(fake), fake.sent), ("stale pidfile removed", []))
        self.assertFalse(self.pidfile.exists())

    def test_write_pid_writes_three_lines(self):
        self.write()
        self.assertEqual(self.pidfile.read_text(), "4242\n{}\n{}\n".format(EXE, TOKEN))

    def test_write_pid_records_the_path_the_kernel_will_report(self):
        (self.tmp / "real").write_text("")
        (self.tmp / "link").symlink_to(self.tmp / "real")
        self.write(exe=str(self.tmp / "link"))
        self.assertEqual(self.pidfile.read_text().split("\n")[1], str(self.tmp / "real"))

    def test_write_pid_refuses_what_stop_would_not_signal(self):
        for pid, exe in ((0, EXE), (1, EXE), (-5, EXE), (4242, ""), (4242, "a\nb")):
            with self.assertRaises(ValueError):
                self.write(pid, exe)
        self.assertFalse(self.pidfile.exists())

    def test_write_pid_of_a_process_already_gone_raises(self):
        with self.assertRaises(ProcessLookupError):
            write_pid(self.p, "daemon", 4242, EXE, proc_start=lambda pid: None)
        self.assertFalse(self.pidfile.exists())

    def test_does_not_signal_a_stranger(self):
        self.write()
        self.assert_stale(Fake(exe="/usr/bin/vim"))

    def test_the_same_executable_started_at_another_time_is_a_stranger(self):
        self.write()
        self.assert_stale(Fake(token="boot:999"))

    def test_another_users_process_on_the_pid_is_told_by_its_start(self):
        self.write()
        fake = Fake(token="boot:999")

        def unreadable(pid):
            raise PermissionError("exe")

        fake.proc_exe = unreadable
        self.assert_stale(fake)

    def test_an_unreadable_executable_keeps_the_pidfile(self):
        self.write()
        fake = Fake()

        def unreadable(pid):
            raise PermissionError("exe")

        fake.proc_exe = unreadable
        with self.assertRaises(PermissionError):
            self.stop(fake)
        self.assertTrue(self.pidfile.exists())
        self.assertEqual(fake.sent, [])

    def test_no_pidfile_is_not_running(self):
        fake = Fake()
        fake.proc_start = lambda pid: self.fail("asked")
        self.assertEqual((self.stop(fake), fake.sent), ("not running", []))

    def test_a_process_already_gone_is_not_running(self):
        for gone in (Fake(exe=None), Fake(token=None)):
            self.write()
            self.assertEqual((self.stop(gone), gone.sent), ("not running", []))
            self.assertFalse(self.pidfile.exists())

    def test_a_malformed_pidfile_signals_nothing(self):
        self.p.run.mkdir(parents=True)
        fake = Fake()
        for text in ["", "4242\n", "4242\n{e}\n", "4242\n{e}\n{t}\nmore\n", "x\n{e}\n{t}\n",
                     "0\n{e}\n{t}\n", "1\n{e}\n{t}\n", "-1\n{e}\n{t}\n", "-4242\n{e}\n{t}\n",
                     " 4242\n{e}\n{t}\n", "4242\n\n{t}\n", "4242\n{e}\n\n", "\u00b2\n{e}\n{t}\n"]:
            self.pidfile.write_text(text.format(e=EXE, t=TOKEN), encoding="utf-8")
            self.assertEqual(self.stop(fake), "stale pidfile removed", repr(text))
            self.assertFalse(self.pidfile.exists())
        self.pidfile.write_bytes(b"\xff\n\xfe\n\xfd\n")
        self.assert_stale(fake)

    def test_terms_and_stops_waiting_once_gone(self):
        self.write()
        fake = Fake()
        self.assertEqual(self.stop(fake), "stopped")
        self.assertEqual(fake.sent, [(4242, signal.SIGTERM)])
        self.assertEqual(len(fake.slept), 1)
        self.assertFalse(self.pidfile.exists())

    def test_terms_then_kills_ours_and_waits_for_it_to_go(self):
        self.write()
        fake = Fake(dies_on=(signal.SIGKILL,), lingers=3)
        self.assertEqual(self.stop(fake, wait_s=2), "stopped")
        self.assertEqual(fake.sent, [(4242, signal.SIGTERM), (4242, signal.SIGKILL)])
        self.assertIsNone(fake.token)
        self.assertAlmostEqual(sum(fake.slept), 2.4)
        self.assertFalse(self.pidfile.exists())

    def test_a_process_that_outlives_sigkill_keeps_its_pidfile(self):
        self.write()
        fake = Fake(dies_on=())
        with self.assertRaisesRegex(StopError, "daemon.*4242"):
            self.stop(fake, wait_s=2)
        self.assertTrue(self.pidfile.exists())
        self.assertAlmostEqual(sum(fake.slept), 7)

    def test_a_pid_reused_while_waiting_is_not_killed(self):
        # By another program, and by the same program started again.
        for change in ({"exe": "/usr/bin/vim"}, {"token": "boot:999"}):
            self.write()
            fake = Fake(dies_on=())

            def reused(seconds, fake=fake, change=change):
                vars(fake).update(change)

            fake.sleep = reused
            self.assertEqual(self.stop(fake, wait_s=0.1), "stopped")
            self.assertEqual(fake.sent, [(4242, signal.SIGTERM)])

    def test_gone_between_the_check_and_the_signal(self):
        self.write()
        fake = Fake()

        def kill(pid, sig):
            raise ProcessLookupError(pid)

        fake.kill = kill
        self.assertEqual(self.stop(fake), "not running")
        self.assertFalse(self.pidfile.exists())


if __name__ == "__main__":
    unittest.main()
