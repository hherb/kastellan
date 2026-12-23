"""The Python tool in `up`: what is refused before anything starts, and what makes the daemon ready."""
from __future__ import annotations

from kbench import lifecycle
from kbench.tests.test_lifecycle import Outside, Started
from kbench.tests.test_lifecycle_web import DaemonTest


class NoInterpreterTest(Outside):
    """A host on which the daemon could not register its Python tool."""

    def test_up_is_refused_before_anything_is_started_or_changed(self):
        self.python = None
        for mode in ("beside-live", "stop-live"):
            with self.assertRaisesRegex(lifecycle.Refused, "this host has no Python interpreter"):
                self.up(mode)
        self.assertEqual(self.said, [])
        self.assertEqual([f.name for f in self.p.home.rglob("*") if f.is_file()], ["kbench.lock"])
        # Asked about the live unit at most: the live core was not stopped, and no program was run.
        for argv in self.calls:
            self.assertIn(argv[2], ("is-active", "show"))

    def test_the_refusal_names_every_place_the_daemon_looks_in(self):
        self.python = None
        with self.assertRaises(lifecycle.Refused) as refused:
            self.up("beside-live")
        for path in lifecycle.instance.python_candidates():
            self.assertIn(path, str(refused.exception))


class PythonOnTest(Started):
    def test_the_daemon_is_started_with_python_on(self):
        self.up(use_tap=False)
        self.assertEqual(self.daemon_env["KASTELLAN_PYTHON_EXEC_ENABLE"], "1")
        self.assertEqual([key for key in self.daemon_env if "PYTHON" in key], ["KASTELLAN_PYTHON_EXEC_ENABLE"])


class WithoutPythonTest(DaemonTest):
    """A daemon that has every tool but Python is not ready: `up` fails and names it."""

    def test_a_daemon_that_registered_every_tool_but_python_is_not_ready(self):
        have = ["mail", "web-fetch", "web-search", "web-research", "shell"]
        with self.assertRaisesRegex(RuntimeError, "^the daemon did not register python-exec; it has only: "
                                                  + ", ".join(have) + "$"):
            self.start(have)


del DaemonTest  # imported for its `start`; its own tests run in their own file


if __name__ == "__main__":
    import unittest
    unittest.main()
