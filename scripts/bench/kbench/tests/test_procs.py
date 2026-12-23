"""Pidfiles and process identity. Nothing here signals a real process: `kill` is always a fake."""
from __future__ import annotations

import os
import signal
import sys
import tempfile
import unittest
from pathlib import Path
from subprocess import CompletedProcess, TimeoutExpired
from types import SimpleNamespace

from kbench.instance import paths
from kbench.procs import StopError, end, proc_exe, proc_start, running, stop_pid, write_pid

EXE = "/bench/bin/kastellan"
TOKEN = "boot:100"


class ProcExeTest(unittest.TestCase):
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


class EndTest(unittest.TestCase):
    def test_kills_a_child_that_ignores_the_first_request(self):
        done = []

        def wait(timeout=None):
            done.append("wait")
            if "kill" not in done:
                raise TimeoutExpired("x", timeout)

        end(SimpleNamespace(terminate=lambda: done.append("terminate"), kill=lambda: done.append("kill"),
                            wait=wait))
        self.assertEqual(done, ["terminate", "wait", "kill", "wait"])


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


class PidTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.tmp = Path(tmp.name).resolve()
        self.p = paths({"KBENCH_HOME": str(self.tmp / "bench")})
        self.pidfile = self.p.run / "daemon.pid"

    def write(self, pid=4242, exe=EXE):
        write_pid(self.p, "daemon", pid, exe, proc_start=lambda pid: TOKEN)

    def stop(self, fake, **kwargs):
        return stop_pid(self.p, "daemon", proc_exe=fake.proc_exe, proc_start=fake.proc_start,
                        kill=fake.kill, sleep=fake.sleep, **kwargs)

    def assert_stale(self, fake):
        self.assertEqual((self.stop(fake), fake.sent), ("stale pidfile removed", []))
        self.assertFalse(self.pidfile.exists())

    def test_running_answers_the_pid_only_for_ours_and_changes_nothing(self):
        def ask(fake):
            return running(self.p, "daemon", proc_exe=fake.proc_exe, proc_start=fake.proc_start)

        self.assertIsNone(ask(Fake()))
        self.write()
        self.assertEqual(ask(Fake()), 4242)
        for other in (Fake(token="boot:999"), Fake(exe="/usr/bin/vim"), Fake(exe=None), Fake(token=None)):
            self.assertIsNone(ask(other))
        self.assertTrue(self.pidfile.exists())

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
