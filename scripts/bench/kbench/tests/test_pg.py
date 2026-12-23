"""The benchmark cluster's calls, against a fake runner. Nothing here runs a Postgres program."""
from __future__ import annotations

import tempfile
import unittest
from pathlib import Path
from subprocess import CompletedProcess, TimeoutExpired

from kbench.pg import Cluster, PgError, missing_programs


class Runner:
    """Answers by the program's name; `data` is what the server says its data directory is.

    `pg_ctl status` always says yes, as it does when a stale pid belongs to some other process.
    """

    def __init__(self, data, running=True, out=""):
        self.data, self.up, self.out, self.calls = str(data), running, out, []
        self.answers_after = 0  # so many clients are turned away first

    def __call__(self, argv, **kwargs):
        self.calls.append((argv, kwargs))
        name = Path(argv[0]).name
        if name == "pg_ctl":
            if argv[-1] != "status":
                self.up = argv[-1] == "start"
        out = ""
        if name == "psql" and self.answers_after:
            self.answers_after -= 1
            return CompletedProcess(argv, 2, "", "the database system is starting up")
        if name == "psql" and not self.up:
            return CompletedProcess(argv, 2, "", "connection to server on socket failed")
        if name == "psql":
            out = self.data + "\n" if "data_directory" in kwargs["input"] else self.out
        return CompletedProcess(argv, 0, out, "")

    def names(self):
        return [Path(argv[0]).name for argv, _ in self.calls]


class ClusterTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.data = Path(tmp.name).resolve() / "pg" / "data"
        self.data.mkdir(parents=True)

    def cluster(self, run):
        env = {"HOME": "/h", "USER": "u", "PATH": "/evil", "PGHOST": "live", "PGPORT": "5432"}
        return Cluster(self.data, self.data / "sockets", Path("/pg/bin"), run, env)

    def test_no_call_inherits_a_pg_variable_and_every_client_names_the_socket(self):
        run = Runner(self.data, out="t\n")
        c = self.cluster(run)
        c.stop()
        c.start(self.data / "log")
        c.exists("x")
        c.create("x")
        c.drop("x")
        c.set_marker("s1-20260101-m5-g1")
        c.marker()
        for argv, kwargs in run.calls:
            self.assertEqual(kwargs["env"], {"HOME": "/h", "USER": "u", "PATH": "/usr/bin:/bin",
                                             "LANG": "C.UTF-8"})
            self.assertTrue(argv[0].startswith("/pg/bin/"))
            if Path(argv[0]).name != "pg_ctl":
                self.assertEqual(argv[argv.index("-h") + 1], str(self.data / "sockets"))
            self.assertNotIn("-p", argv)
            self.assertNotIn("--port", argv)

    def test_a_relative_socket_directory_is_refused_because_it_would_be_a_host_name(self):
        with self.assertRaises(PgError):
            Cluster(self.data, Path("localhost"), Path("/pg/bin"), Runner(self.data), {})

    def test_drop_goes_ahead_on_the_bench_cluster(self):
        run = Runner(self.data)
        self.cluster(run).drop("kastellan")
        self.assertEqual(run.names(), ["psql", "dropdb"])
        self.assertEqual(run.calls[1][0][-2:], ["--if-exists", "kastellan"])

    def test_drop_and_marker_are_refused_on_any_other_cluster(self):
        for other in ("/home/u/.local/share/kastellan/pg/data", "", "data"):
            for act in (lambda c: c.drop("kastellan"), lambda c: c.set_marker("s1")):
                run = Runner(other)
                with self.assertRaisesRegex(PgError, "refus"):
                    act(self.cluster(run))
                self.assertEqual(run.names(), ["psql"])

    def test_start_and_stop_only_when_needed(self):
        run = Runner(self.data, running=True)
        self.assertFalse(self.cluster(run).start(self.data / "log"))
        self.assertEqual(self.cluster(run).stop(), "stopped")
        self.assertEqual(self.cluster(run).stop(), "not running")
        self.assertTrue(self.cluster(run).start(self.data / "log"))

    def test_start_refuses_when_another_server_answers_on_the_socket(self):
        with self.assertRaisesRegex(PgError, "refus"):
            self.cluster(Runner("/other", running=False)).start(self.data / "log")

    def test_a_cluster_never_created_is_not_running(self):
        run = Runner(self.data)
        self.data.rmdir()
        self.assertFalse(self.cluster(run).running())
        self.assertEqual(run.calls, [])

    def stop_with_pid_file(self, run, text="4242\n", exe=lambda pid: "/usr/bin/other"):
        """What `stop` returns or raises, and how long it slept."""
        (self.data / "postmaster.pid").write_text(text)
        clock = [0.0]

        def sleep(seconds):
            clock[0] += seconds

        try:
            return self.cluster(run).stop(sleep=sleep, now=lambda: clock[0], exe=exe), clock[0]
        except PgError as error:
            return error, clock[0]

    def test_a_server_still_starting_is_waited_for_and_then_stopped(self):
        run = Runner(self.data)
        run.answers_after = 2
        self.assertEqual(self.stop_with_pid_file(run), ("stopped", 2))
        self.assertEqual(run.names(), ["psql", "psql", "psql", "pg_ctl"])

    def test_a_server_that_never_answers_is_a_problem_and_is_not_signalled(self):
        def hang(argv, **kwargs):
            hung.append(Path(argv[0]).name)
            raise TimeoutExpired(argv, kwargs["timeout"])

        hung, silent = [], Runner(self.data, running=False)
        for run, names in ((silent, silent.names), (hang, lambda: hung)):
            error, slept = self.stop_with_pid_file(run)
            self.assertIsInstance(error, PgError)
            self.assertRegex(str(error), "may still be running.*nothing was signalled.*kbench down")
            self.assertEqual(slept, 30)
            self.assertEqual(set(names()), {"psql"})

    def test_a_pid_file_left_by_a_crash_is_told_from_a_server_that_does_not_answer(self):
        def unreadable(pid):
            raise PermissionError

        def silent():
            return Runner(self.data, running=False)

        asked = []
        for text in ("4242\n/data\n", "-4242\n"):  # a single-user server writes its pid with a minus
            run = silent()
            got = self.stop_with_pid_file(run, text, lambda pid: asked.append(pid))
            self.assertEqual(got, ("not running (stale postmaster.pid)", 1))
            self.assertEqual(run.names(), ["psql", "psql"])  # nobody answered in between
        self.assertEqual(set(asked), {4242})
        for text, exe in (("", lambda pid: None), ("x\n", lambda pid: None), ("0\n", lambda pid: None),
                          ("4242\n", unreadable), ("4242\n", lambda pid: "/usr/bin/other")):
            error, slept = self.stop_with_pid_file(silent(), text, exe)
            self.assertRegex(str(error), "may still be running", repr(text))
            self.assertEqual(slept, 30)

    def test_another_dead_pid_each_time_is_no_proof(self):
        def exe(pid):
            (self.data / "postmaster.pid").write_text("{}\n".format(pid + 1))

        error, slept = self.stop_with_pid_file(Runner(self.data, running=False), exe=exe)
        self.assertRegex(str(error), "may still be running")

    def test_another_server_on_the_socket_is_reported_at_once_and_not_signalled(self):
        run = Runner("/other")
        error, slept = self.stop_with_pid_file(run)
        self.assertRegex(str(error), "/other.*nothing was signalled")
        self.assertEqual((slept, run.names()), (0, ["psql"]))

    def test_without_a_pid_file_there_is_nothing_to_wait_for(self):
        run = Runner(self.data, running=False)
        self.assertEqual(self.cluster(run).stop(sleep=lambda s: self.fail("waited")), "not running")
        self.assertEqual(run.names(), ["psql"])

    def test_running_and_unanswering_are_told_apart(self):
        c = self.cluster(Runner(self.data, running=False))
        self.assertEqual(c.state(), "not running")
        (self.data / "postmaster.pid").write_text("4242\n")
        self.assertRegex(c.state(), "does not answer")
        self.assertFalse(c.running())
        self.assertEqual(self.cluster(Runner(self.data)).state(), "running")

    def test_our_server_is_asked_who_it_is_right_before_it_is_stopped(self):
        run = Runner(self.data)
        self.cluster(run).stop()
        self.assertEqual(run.names(), ["psql", "pg_ctl"])
        self.assertEqual(run.calls[1][0][-1], "stop")

    def test_every_call_has_a_timeout_and_one_that_passes_it_is_named(self):
        run = Runner(self.data, out="x")
        c = self.cluster(run)
        c.init(Path("/b/kastellan-db-init"))
        c.stop()
        c.start(self.data / "log")
        c.drop("x")
        for argv, kwargs in run.calls:
            if argv is not run.calls[1][0]:
                self.assertEqual(kwargs["timeout"], 120 if Path(argv[0]).name == "pg_ctl" else 60)
        # `stop` asks who is there with interrupts held off, so it does not wait a minute.
        self.assertEqual((Path(run.calls[1][0][0]).name, run.calls[1][1]["timeout"]), ("psql", 10))

        def hang(argv, **kwargs):
            raise TimeoutExpired(argv, kwargs["timeout"])

        with self.assertRaisesRegex(PgError, "^psql: no end within 60 seconds$"):
            self.cluster(hang).sql("postgres", "SELECT 'hunter2';", key="hunter3")

    def test_missing_programs(self):
        self.assertIn("pg_ctl", missing_programs(self.data))
        for name in missing_programs(self.data):
            (self.data / name).write_text("")
        self.assertEqual(missing_programs(self.data), [])

    def test_marker_is_none_without_a_server_or_a_row(self):
        self.assertIsNone(self.cluster(Runner(self.data, running=False)).marker())
        self.assertIsNone(self.cluster(Runner(self.data, out="")).marker())
        self.assertEqual(self.cluster(Runner(self.data, out="s1\n")).marker(), "s1")

    def test_a_failure_names_the_program(self):
        def run(argv, **kwargs):
            return CompletedProcess(argv, 1, "", "no such thing\n")

        with self.assertRaisesRegex(PgError, "createdb: no such thing"):
            self.cluster(run).create("x")


if __name__ == "__main__":
    unittest.main()
