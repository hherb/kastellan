"""The benchmark cluster's calls, against a fake runner. Nothing here runs a Postgres program."""
from __future__ import annotations

import tempfile
import unittest
from pathlib import Path
from subprocess import CompletedProcess

from kbench.pg import Cluster, PgError


class Runner:
    """Answers by the program's name; `data` is what the server says its data directory is."""

    def __init__(self, data, running=True, out=""):
        self.data, self.up, self.out, self.calls = str(data), running, out, []

    def __call__(self, argv, **kwargs):
        self.calls.append((argv, kwargs))
        name = Path(argv[0]).name
        if name == "pg_ctl":
            if argv[-1] == "status":
                return CompletedProcess(argv, 0 if self.up else 3, "", "")
            self.up = argv[-1] == "start"
        out = ""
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
        self.assertTrue(self.cluster(run).stop())
        self.assertFalse(self.cluster(run).stop())
        self.assertTrue(self.cluster(run).start(self.data / "log"))

    def test_start_refuses_when_another_server_answers_on_the_socket(self):
        with self.assertRaisesRegex(PgError, "refus"):
            self.cluster(Runner("/other", running=False)).start(self.data / "log")

    def test_a_cluster_never_created_is_not_running(self):
        run = Runner(self.data)
        self.data.rmdir()
        self.assertFalse(self.cluster(run).running())
        self.assertEqual(run.calls, [])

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
