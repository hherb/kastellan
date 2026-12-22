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

    def __call__(self, argv, **kwargs):
        self.calls.append((argv, kwargs))
        name = Path(argv[0]).name
        if name == "pg_ctl":
            if argv[-1] != "status":
                self.up = argv[-1] == "start"
        out = ""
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

    def test_a_pid_file_without_our_server_signals_nothing(self):
        (self.data / "postmaster.pid").write_text("4242\n")
        # Nobody answers; another server answers; psql hangs.
        for run in (Runner(self.data, running=False), Runner("/other"), None):
            calls = []

            def hang(argv, **kwargs):
                calls.append(argv)
                raise TimeoutExpired(argv, kwargs["timeout"])

            c = self.cluster(run or hang)
            self.assertFalse(c.running())
            self.assertEqual(c.stop(), "postmaster.pid is present but no benchmark server answers; "
                                       "nothing was signalled")
            names = run.names() if run else [Path(argv[0]).name for argv in calls]
            self.assertEqual(set(names), {"psql"})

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
            self.assertEqual(kwargs["timeout"], 120 if Path(argv[0]).name == "pg_ctl" else 60)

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
