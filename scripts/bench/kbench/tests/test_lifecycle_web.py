"""The world's web in `up`, `down` and `status`, and what makes the daemon ready. Every program is faked."""
from __future__ import annotations

import json
import unittest
from unittest import mock

from kbench import lifecycle
from kbench.instance import MailEndpoint
from kbench.tests.test_lifecycle import Case, Started


class WebTest(Started):
    """`up` serves the world's web, tells the daemon where, and `down` stops the server."""

    def setUp(self):
        super().setUp()
        self.patch(lifecycle.localmail, "setup", self.start_mail)

    def start_mail(self, *args, **kwargs):
        self.order.append("start serve")
        self.pids["serve"] = 80
        return MailEndpoint("https://127.0.0.1:1", self.tmp / "token", self.tmp / "ca")

    def test_it_starts_after_the_mail_server_and_before_the_daemon(self):
        self.up(use_tap=False)
        self.assertEqual(self.order, ["start serve", "start web", "start daemon"])
        self.order.clear()
        self.assertEqual(self.down(), [])
        self.assertEqual(self.order, ["stop daemon", "stop tap", "stop web", "stop serve"])
        self.assertEqual(lifecycle._PROCESSES, ("daemon", "tap", "web", "serve"))

    def test_it_is_started_for_the_world_on_the_port_and_counted_up_when_it_answers(self):
        self.up(use_tap=False)
        (p, world_dir, port, env, ready), = self.web_started
        self.assertEqual((p, world_dir, port, env), (self.p, self.p.worlds / "s1", 18712, self.env))
        self.assertIs(ready, lifecycle.answers)

    def test_the_daemon_is_told_where_the_web_is_and_nothing_else_of_a_web(self):
        for given, port in ((None, 18712), ("20000", 20000)):
            if given:
                self.env["KBENCH_WEB_PORT"] = given
            self.patch(lifecycle.time, "strftime", lambda *args: "stamp{}".format(port))
            found = self.up(use_tap=False)
            self.assertEqual({key: value for key, value in self.daemon_env.items() if "_WEB_" in key}, {
                "KASTELLAN_WEB_LOCAL_ENDPOINTS": '["[::1]:{}"]'.format(port),
                "KASTELLAN_WEB_SEARCH_ENDPOINT": "http://[::1]:{}/search".format(port),
                "KASTELLAN_WEB_RESEARCH_ENDPOINT": "http://[::1]:{}/search".format(port)})
            self.assertEqual(found["web_url"], "http://[::1]:{}".format(port))
            self.assertEqual(found["pids"], {"daemon": 77, "tap": None, "web": 79, "serve": 80})
            self.assertEqual(found["logs"]["web"], str(self.p.logs / "web.log"))
            self.assertEqual(json.loads((self.p.run / "instance.json").read_text()), found)
            self.assertIn("the world's web is at http://[::1]:{}".format(port), self.said)
            self.down()

    def test_status_says_whether_it_runs(self):
        self.assertIn("web: not running", lifecycle.status(self.p, self.run_fake, env=self.env))
        self.up(use_tap=False)
        said = lifecycle.status(self.p, self.run_fake, env=self.env)
        self.assertEqual(said[:4], ["daemon: running, pid 77", "tap: not running", "web: running, pid 79",
                                    "serve: running, pid 80"])

    def test_a_web_server_that_does_not_start_stops_the_rest_and_no_daemon_is_started(self):
        self.patch(lifecycle.webserver, "start", mock.Mock(side_effect=RuntimeError("the web server ended")))
        with self.assertRaisesRegex(lifecycle.UpError, "web server: the web server ended"):
            self.up(use_tap=False)
        self.assertEqual(self.order, ["start serve", "stop daemon", "stop tap", "stop web", "stop serve"])
        self.assertFalse((self.p.run / "instance.json").exists())


class DaemonTest(Case):
    """`_start_daemon`: the daemon is ready when it has registered every tool the questions need."""

    def start(self, tools, status=None):
        child = mock.Mock(pid=4711, returncode=status)
        child.poll.return_value = status

        def launch(p, name, argv, env, log):
            log.parent.mkdir(parents=True, exist_ok=True)
            log.write_text("")
            if tools is not None:
                p.state.mkdir(parents=True, exist_ok=True)
                row = {"action": "registry.loaded", "payload": {"tools": [{"name": name} for name in tools]}}
                (p.state / "audit-1.jsonl").write_text(json.dumps(row) + "\n")
            return child

        said = []
        with mock.patch.object(lifecycle, "launch", launch), mock.patch.object(lifecycle.time, "sleep"):
            return lifecycle._start_daemon(self.p, {}, said.append), said

    def test_with_the_mail_tool_the_three_web_tools_and_python_it_is_ready(self):
        pid, said = self.start(["web-research", "mail", "shell", "python-exec", "web-search", "web-fetch"])
        self.assertEqual(pid, 4711)
        self.assertEqual(said, ["daemon ready; tools: web-research, mail, shell, python-exec, web-search, web-fetch"])

    def test_a_daemon_that_lacks_a_tool_is_not_ready_and_the_tool_is_named(self):
        every = ["mail", "web-fetch", "web-search", "web-research", "python-exec"]
        self.assertEqual(lifecycle.missing_tools(every), [])
        for lacking in every:
            have = [name for name in every if name != lacking]
            self.assertEqual(lifecycle.missing_tools(have), [lacking])
            with self.assertRaisesRegex(RuntimeError, "^the daemon did not register {}; it has only: {}$".format(
                    lacking, ", ".join(have))):
                self.start(have)
        with self.assertRaisesRegex(RuntimeError, "did not register mail, web-fetch, web-search, web-research, "
                                                  "python-exec; it has only: no tool$"):
            self.start([])

    def test_a_daemon_that_ends_first_is_said_with_its_log(self):
        with self.assertRaisesRegex(RuntimeError, "the daemon ended with status 3; see .*daemon.log"):
            self.start(None, status=3)


if __name__ == "__main__":
    unittest.main()
