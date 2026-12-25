"""`up`, `down` and `status` with every program faked. Nothing here starts or signals a process."""
from __future__ import annotations

import builtins
import functools
import io
import json
import os
import re
import signal
import socket
import tempfile
import threading
import unittest
from contextlib import redirect_stderr, redirect_stdout
from datetime import date
from pathlib import Path
from subprocess import CompletedProcess, TimeoutExpired
from unittest import mock

from kbench import GENERATOR_VERSION, __main__, guard, lifecycle, live
from kbench.instance import IsolationError, MailEndpoint, paths
from kbench.lifecycle import registry_tools, rotate_state, shown_settings
from kbench.pg import PROGRAMS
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


class Outside(Case):
    """An `up` that passes every check, with every program, signal and port faked."""

    def setUp(self):
        super().setUp()
        pg_bin = self.tmp / "pgbin"
        pg_bin.mkdir()
        for name in PROGRAMS:
            (pg_bin / name).write_text("")
        self.env.update({"USER": "u", "KBENCH_LOCALMAIL_BIN": str(self.tmp / "localmail"),
                         "KBENCH_PG_BIN": str(pg_bin)})
        (self.tmp / "localmail").write_text("")
        (self.h / ".cache" / "fastembed").mkdir(parents=True)
        self.settings = self.tmp / "settings.env"
        self.settings.write_text("KASTELLAN_LLM_LOCAL_MODEL=m\n")
        self.src = self.tmp / "release"
        self.src.mkdir()
        for name in ("kastellan", "kastellan-cli", "kastellan-db-init", "kastellan-worker-mail",
                     "kastellan-worker-egress-proxy", "kastellan-worker-web-fetch", "kastellan-worker-web-search",
                     "kastellan-worker-web-research", "kastellan-worker-python-exec"):
            (self.src / name).write_text(name)
            (self.src / name).chmod(0o700)
        self.calls, self.active, self.said, self.unsound = [], "active", [], []
        self.handlers = {}
        self.real_verify = lifecycle.world.verify
        self.patch(lifecycle.world, "verify", lambda world_dir: self.unsound)
        self.patch(lifecycle.localmail, "wait_port_free", lambda number: None)
        # The interpreter the daemon would take for its Python tool; None for a host without one.
        self.python = "/usr/bin/python3"
        self.patch(lifecycle.instance, "python_interpreter", lambda: self.python)
        self.web_ports, self.web_problem = [], None
        self.patch(lifecycle.webserver, "check_port", lambda port: self.web_ports.append(port) or self.web_problem)
        self.daemons, self.load, self.timer, self.asked = set(), "loaded", "inactive", []
        self.silent, self.arms = (), True
        self.patch(live, "_STEADY_S", 0)
        self.patch(live, "_LOOK_AGAIN_S", 0)
        self.patch(live, "daemons", lambda home: self.daemons)
        self.patch(lifecycle, "answers", lambda url: self.asked.append(url) or url not in self.silent)
        self.patch(live, "stop", functools.partial(live.stop, which=lambda name: "/bin/" + name))
        self.patch(signal, "signal", self.set_handler)

    def patch(self, target, name, value):
        patcher = mock.patch.object(target, name, value)
        patcher.start()
        self.addCleanup(patcher.stop)

    def set_handler(self, number, handler):
        before = self.handlers.get(number, signal.SIG_DFL)
        self.handlers[number] = handler
        return before

    def tearDown(self):
        # Whatever happened, the caller's handlers are back.
        self.assertEqual(set(self.handlers.values()) - {signal.SIG_DFL}, set())

    def run_fake(self, argv, **kwargs):
        self.calls.append(argv)
        if argv[0] == "systemctl":
            if argv[2:] == ["stop", live.UNIT]:
                self.active = "inactive"
            if argv[2:] == ["start", live.UNIT]:
                self.active = "active"
            if "is-active" in argv:
                timer = argv[3] != live.UNIT
                return CompletedProcess(argv, 0, (self.timer if timer else self.active) + "\n", "")
            if "LoadState" in argv:
                return CompletedProcess(argv, 0, self.load + "\n", "")
            if "MainPID" in argv:
                return CompletedProcess(argv, 0, "55\n" if self.active == "active" else "0\n", "")
            if argv[2] == "stop" and argv[3] != live.UNIT:
                self.timer = "inactive"
        if argv[0] == "systemd-run" and self.arms:
            self.timer = "active"
        return CompletedProcess(argv, 2 if Path(argv[0]).name == "psql" else 0, "", "")

    def up(self, mode, say=None):
        return lifecycle.up(self.p, self.p.worlds / "s1", self.settings, None, self.src, mode,
                            self.run_fake, env=self.env, say=say or self.said.append)

    def down(self, say=None):
        return lifecycle.down(self.p, self.run_fake, env=self.env, say=say or self.said.append)

    def record(self):
        return self.p.run / live.RECORD


class RefusalTest(Outside):
    def refused(self, pattern, mode="beside-live"):
        with self.assertRaisesRegex(lifecycle.Refused, pattern):
            self.up(mode)
        self.assertEqual(self.said, [])
        self.assertEqual([f.name for f in self.p.home.rglob("*") if f.is_file()], ["kbench.lock"])
        # Asked about the live unit at most; nothing was changed.
        for argv in self.calls:
            self.assertIn(argv[2], ("is-active", "show"))

    def test_a_live_core_that_cannot_be_asked_needs_a_choice_too(self):
        real = self.run_fake

        def run(argv, **kwargs):
            if argv[0] == "systemctl":
                raise TimeoutExpired(argv, kwargs["timeout"])
            return real(argv, **kwargs)

        self.run_fake = run
        self.refused("may be running", mode=None)

    def test_an_active_or_unknown_live_core_needs_a_choice_and_is_not_touched(self):
        for self.active in ("active", ""):
            self.refused("--beside-live", mode=None)

    def test_stop_live_without_the_unit_is_refused(self):
        for self.load, self.active in (("not-found", "inactive"), ("masked", "inactive")):
            self.refused("there is no kastellan-core.service to stop", "stop-live")
        self.load = ""
        self.refused("could not tell", "stop-live")

    def test_a_live_daemon_outside_its_unit_counts_as_running(self):
        self.active, self.daemons = "inactive", {4242}
        self.refused("the live core is running.*--beside-live", mode=None)
        self.refused("4242.*not run by kastellan-core.service", "stop-live")
        self.active, self.daemons = "active", {55, 4242}  # the unit's own, and another
        self.refused("4242.*not run by kastellan-core.service", "stop-live")

    def test_a_server_that_does_not_answer_is_refused_before_anything_changes(self):
        model, guarding = "http://me:hush@127.0.0.1:1/v1", "http://127.0.0.1:2/v1"
        self.settings.write_text("KASTELLAN_LLM_LOCAL_URL={}\nKASTELLAN_LLM_GUARD_URL={}\n".format(model, guarding))
        for mode in ("stop-live", "beside-live"):
            for url, key in ((model, "KASTELLAN_LLM_LOCAL_URL.*127.0.0.1:1"),
                             (guarding, "KASTELLAN_LLM_GUARD_URL.*127.0.0.1:2")):
                self.silent = (url,)
                self.refused(key + ".*does not answer", mode)
                with self.assertRaises(lifecycle.Refused) as refused:
                    self.up(mode)
                self.assertNotIn("hush", str(refused.exception))
        self.silent = ()
        self.settings.write_text("KASTELLAN_LLM_LOCAL_URL=http://h:x/\n")
        self.refused("KASTELLAN_LLM_LOCAL_URL")

    def test_a_safety_net_that_does_not_hold_is_refused_and_the_core_left_running(self):
        self.arms = False
        with self.assertRaisesRegex(lifecycle.Refused, "safety net"):
            self.up("stop-live")
        self.assertEqual(self.active, "active")
        self.assertFalse(self.record().exists())
        self.assertFalse(self.p.bin.exists())

    def test_missing_settings_name_the_allowed_keys(self):
        self.settings.unlink()
        self.refused("KASTELLAN_PLANNER_MODE")

    def test_an_unsound_world_is_refused(self):
        self.unsound = ["questions.json is missing."]
        self.refused("questions.json is missing")

    def test_the_web_port_asked_about_is_the_one_the_environment_names(self):
        self.env["KBENCH_WEB_PORT"] = "20000"
        self.web_problem = "taken"
        self.refused("^taken$")
        self.assertEqual(self.web_ports, [20000])

    def test_a_world_without_its_web_is_refused_and_so_is_one_of_generator_version_4(self):
        """Not faked: a real world, and the real check of it."""
        self.patch(lifecycle.world, "verify", self.real_verify)
        made = self.p.worlds / "s1"
        lifecycle.world.generate(11, date(2026, 12, 22), made, 600)
        (made / "web" / "pages.json").unlink()
        with self.assertRaisesRegex(lifecycle.Refused, "is not sound: web/pages.json is missing."):
            self.up("stop-live")
        manifest = json.loads((made / "manifest.json").read_bytes())
        manifest["generator_version"] = 4
        (made / "manifest.json").write_text(json.dumps(manifest))
        with self.assertRaisesRegex(lifecycle.Refused, "The world has generator version 4; this tool has "
                                                       "generator version {}".format(GENERATOR_VERSION)):
            self.up("stop-live")
        self.assertEqual(self.said, [])
        for argv in self.calls:
            self.assertIn(argv[2], ("is-active", "show"))

    def test_what_can_be_foreseen_is_refused_before_the_live_core_is_stopped(self):
        def busy(number):
            raise lifecycle.localmail.MailError("port in use")

        (self.src / "kastellan-cli").rename(self.src / "x")
        self.refused("lacks kastellan-cli", "stop-live")
        (self.src / "x").rename(self.src / "kastellan-cli")

        psql = Path(self.env["KBENCH_PG_BIN"]) / "psql"
        psql.unlink()
        self.refused("lacks psql", "stop-live")
        psql.write_text("")

        for self.env["KBENCH_MAIL_PORT"] in ("x", "80"):
            self.refused("KBENCH_MAIL_PORT", "stop-live")
        del self.env["KBENCH_MAIL_PORT"]

        for self.env["KBENCH_WEB_PORT"] in ("x", "80"):
            self.refused("KBENCH_WEB_PORT is '(x|80)', not a port from 1024 to 65535", "stop-live")
        del self.env["KBENCH_WEB_PORT"]

        # A port that is taken, and a host that has no IPv6 loopback address: what `check_port` said.
        for self.web_problem in ("port 18712 on [::1] is in use; set KBENCH_WEB_PORT to a free one",
                                 "this host cannot listen on [::1]:18712 (Cannot assign requested address)"):
            self.refused("^" + re.escape(self.web_problem) + "$", "stop-live")
        self.web_problem = None
        self.assertEqual(set(self.web_ports), {18712})

        for name in ("kastellan-worker-web-fetch", "kastellan-worker-web-search", "kastellan-worker-web-research"):
            (self.src / name).rename(self.src / "x")
            self.refused("lacks " + name, "stop-live")
            (self.src / "x").rename(self.src / name)

        (self.h / ".cache" / "fastembed").rmdir()
        self.refused("no embedding model", "stop-live")
        (self.h / ".cache" / "fastembed").mkdir()

        with mock.patch.object(lifecycle.localmail, "wait_port_free", busy):
            self.refused("port in use", "stop-live")

        (self.tmp / "localmail").unlink()
        self.refused("KBENCH_LOCALMAIL_BIN", "stop-live")

    def test_without_a_user_name_it_is_refused_before_the_live_core_is_stopped(self):
        """The daemon and `kastellan-db-init` take the database role's name from USER."""
        for name in (None, ""):
            self.env.pop("USER")
            if name is not None:
                self.env["USER"] = name
            self.refused("USER", "stop-live")
            self.env["USER"] = "u"

    def test_no_build_directory_names_the_script(self):
        self.src = self.tmp / "none"
        self.refused("build-release.sh")

    def test_an_instance_that_runs_is_left_running(self):
        with mock.patch.object(lifecycle, "running", lambda p, name: 77):
            self.refused("pid 77")

    def test_a_live_core_still_stopped_from_before_is_put_back_first(self):
        self.record().parent.mkdir(parents=True)
        self.record().write_text("{}")
        with self.assertRaisesRegex(lifecycle.Refused, "kbench down"):
            self.up("stop-live")
        self.assertEqual(self.said, [])
        self.assertTrue(self.record().exists())

    def test_a_second_up_or_down_is_refused_at_once(self):
        held = guard.take_lock(self.p.run / "kbench.lock")
        try:
            self.refused("another kbench up, down or realism is running", "stop-live")
            with self.assertRaisesRegex(lifecycle.Refused, "another kbench"):
                self.down()
        finally:
            os.close(held)

    def test_a_home_whose_prompts_are_the_repositorys_own_is_refused(self):
        repo = self.tmp / "repo"
        (repo / "prompts" / "inner").mkdir(parents=True)
        (self.tmp / "links").mkdir()
        (self.tmp / "links" / "seeds").symlink_to(repo / "seeds")
        self.patch(lifecycle, "REPO", repo)
        for home in (repo, repo / "prompts", self.tmp / "links"):
            self.p = paths({"KBENCH_HOME": str(home)})
            with self.assertRaisesRegex(IsolationError, "source"):
                self.up("beside-live")
        self.assertTrue((repo / "prompts" / "inner").is_dir())
        self.assertFalse((repo / "run").exists())

    def test_a_bad_home_is_refused_by_down_and_status(self):
        env = dict(self.env, KBENCH_HOME=str(self.h / ".config" / "kastellan"))
        for act in (lifecycle.down, lifecycle.status):
            with self.assertRaises(IsolationError):
                act(paths(env), self.run_fake, env=env)


class AnswersTest(unittest.TestCase):
    """The real look at a server, on loopback."""

    def serve(self, reply):
        server = socket.create_server(("127.0.0.1", 0))
        self.addCleanup(server.close)

        def once():
            try:
                connection, _ = server.accept()
            except OSError:
                return
            with connection:
                connection.recv(4096)
                if reply is None:
                    ended.wait(5)
                else:
                    connection.sendall(reply)

        ended = threading.Event()
        thread = threading.Thread(target=once, daemon=True)
        thread.start()
        self.addCleanup(thread.join, 5)
        self.addCleanup(ended.set)
        return "http://u:p@127.0.0.1:{}/v1".format(server.getsockname()[1])

    def test_any_status_is_an_answer_and_nothing_else_is(self):
        for status in (200, 401, 404, 500):
            self.assertTrue(lifecycle.answers(self.serve(
                "HTTP/1.1 {} X\r\nContent-Length: 0\r\n\r\n".format(status).encode("ascii"))))
        self.assertFalse(lifecycle.answers(self.serve(b"SSH-2.0-x\r\n")))
        self.assertFalse(lifecycle.answers(self.serve(None), timeout=0.2))
        with socket.create_server(("127.0.0.1", 0)) as gone:
            port = gone.getsockname()[1]
        self.assertFalse(lifecycle.answers("http://127.0.0.1:{}/".format(port)))


class FailureTest(Outside):
    """After `live.stop`, whatever goes wrong, the live core comes back."""

    def fail_with(self, error):
        def step(src, dst):
            self.assertEqual(self.active, "inactive")
            self.assertTrue(self.record().exists())
            raise error

        self.patch(lifecycle.instance, "copy_binaries", step)

    def assert_restored(self):
        self.assertEqual(self.active, "active")
        self.assertFalse(self.record().exists())
        self.assertIsNone(lifecycle.leftover(self.p))

    def assert_each_part_was_named(self):
        for name in ("daemon", "tap", "web", "serve", "Postgres", "live core"):
            self.assertTrue([line for line in self.said if line.startswith(name + ": ")], name)

    def test_a_step_that_fails(self):
        self.fail_with(OSError("disk full"))
        with self.assertRaisesRegex(lifecycle.UpError, "binaries.*disk full"):
            self.up("stop-live")
        self.assert_restored()
        self.assert_each_part_was_named()

    def test_an_interrupt(self):
        self.fail_with(KeyboardInterrupt())
        with self.assertRaises(KeyboardInterrupt):
            self.up("stop-live")
        self.assert_restored()
        self.assert_each_part_was_named()

    def test_a_closed_pipe(self):
        def say(line):
            if self.active == "inactive":
                raise BrokenPipeError

        with self.assertRaises(lifecycle.UpError):
            self.up("stop-live", say=say)
        self.assert_restored()

    def test_an_interrupt_with_a_closed_pipe(self):
        self.fail_with(KeyboardInterrupt())
        lines = []

        def say(line):
            lines.append(line)
            if len(lines) > 2:  # the two steps begun; `tee` is gone after that
                raise BrokenPipeError

        with self.assertRaises(KeyboardInterrupt):
            self.up("stop-live", say=say)
        self.assert_restored()

    def test_a_second_interrupt_while_stopping(self):
        self.fail_with(KeyboardInterrupt())

        def stop(p, name):
            # Really it could not come: signals are held off by now.
            self.assertEqual({self.handlers[s] for s in (signal.SIGINT, signal.SIGTERM, signal.SIGHUP)},
                             {signal.SIG_IGN})
            raise KeyboardInterrupt

        self.patch(lifecycle, "stop_pid", stop)
        with self.assertRaises(KeyboardInterrupt):
            self.up("stop-live")
        self.assert_restored()
        self.assert_each_part_was_named()

    def test_an_interrupt_in_the_moment_before_signals_are_held(self):
        self.fail_with(OSError("disk full"))
        real, tries = guard.held, []

        def held():
            tries.append(1)
            if len(tries) <= 2:
                raise KeyboardInterrupt
            return real()

        self.patch(guard, "held", held)
        with self.assertRaises(lifecycle.UpError):
            self.up("stop-live")
        self.assert_restored()

    def test_processes_that_will_not_stop_are_reported_after_an_interrupt(self):
        self.fail_with(KeyboardInterrupt())

        def stop(p, name):
            raise StopError(name + " is still running")

        self.patch(lifecycle, "stop_pid", stop)
        with self.assertRaises(KeyboardInterrupt):
            self.up("stop-live")
        for name in ("daemon", "tap", "web", "serve"):
            self.assertIn("{0}: PROBLEM: {0} is still running".format(name), self.said)
        self.assert_restored()

    def test_beside_live_never_touches_it(self):
        self.patch(lifecycle.instance, "copy_binaries", mock.Mock(side_effect=OSError("disk full")))
        with self.assertRaises(lifecycle.UpError):
            self.up("beside-live")
        self.assertIn("live core: was not stopped by kbench; left alone", self.said)
        for argv in self.calls:
            if argv[0] == "systemctl":
                self.assertIn(argv[2], ("is-active", "show"))
        self.assertNotIn("systemd-run", [argv[0] for argv in self.calls])


class Started(Outside):
    """An `up` that gets as far as the daemon: the mail server, the web server, the tap and the daemon are faked."""

    def setUp(self):
        super().setUp()
        self.settings.write_text("KASTELLAN_LLM_LOCAL_URL=http://127.0.0.1:11434/v1\n"
                                 "KASTELLAN_LLM_EMBEDDING_URL=http://127.0.0.1:11434/v1\n"
                                 "KASTELLAN_LLM_LOCAL_MODEL=m\n")
        self.order, self.daemon_env, self.pids = [], None, {}
        cluster = mock.Mock()
        cluster.running.return_value = True
        cluster.stop.return_value = "stopped"
        cluster.state.return_value = "running"
        self.patch(lifecycle.instance, "cluster", lambda *args: cluster)
        self.patch(lifecycle.localmail, "setup", lambda *args, **kwargs: MailEndpoint(
            "https://127.0.0.1:1", self.tmp / "token", self.tmp / "ca"))
        self.patch(lifecycle, "_start_daemon", self.start_daemon)
        self.patch(lifecycle.tap, "start", self.start_tap)
        self.web_started = []
        self.patch(lifecycle.webserver, "start", self.start_web)
        self.patch(lifecycle, "running", lambda p, name: self.pids.get(name))
        self.patch(lifecycle, "stop_pid", self.stop)

    def start_tap(self, p, url, env):
        self.order.append("start tap")
        self.assertFalse(p.tap.exists())
        p.tap.mkdir()
        self.pids["tap"] = 78
        return lifecycle.tap.through(url, 9)

    def start_web(self, p, world_dir, port, env, ready):
        self.order.append("start web")
        self.web_started.append((p, world_dir, port, env, ready))
        self.pids["web"] = 79
        return "http://[::1]:{}".format(port)

    def start_daemon(self, p, env, say):
        self.order.append("start daemon")
        self.daemon_env = env
        self.pids["daemon"] = 77
        return 77

    def stop(self, p, name):
        self.order.append("stop " + name)
        return "stopped" if self.pids.pop(name, None) else "not running"

    def up(self, use_tap=True):
        return lifecycle.up(self.p, self.p.worlds / "s1", self.settings, None, self.src, "beside-live",
                            self.run_fake, env=self.env, say=self.said.append, use_tap=use_tap)


class TapTest(Started):
    """`up --tap`: the daemon's model address, and what becomes of the tap."""

    def test_only_the_daemons_model_address_changes(self):
        found = self.up()
        self.assertEqual(self.daemon_env["KASTELLAN_LLM_LOCAL_URL"], "http://127.0.0.1:9/v1")
        self.assertEqual(self.daemon_env["KASTELLAN_LLM_EMBEDDING_URL"], "http://127.0.0.1:11434/v1")
        self.assertEqual((found["tap"], found["pids"]["tap"]), (True, 78))
        # The port differs each time; what `--resume` compares is the server behind it.
        self.assertEqual(found["settings"]["KASTELLAN_LLM_LOCAL_URL"], "http://127.0.0.1:11434/v1")
        self.assertIn("tap: running, pid 78", lifecycle.status(self.p, self.run_fake, env=self.env))

    def test_embeddings_do_not_go_through_it_when_the_settings_give_them_no_address(self):
        # The router would fall back to the model's address, which is the tap's.
        for line in ("", "KASTELLAN_LLM_EMBEDDING_URL=\n"):
            self.settings.write_text("KASTELLAN_LLM_LOCAL_URL=http://127.0.0.1:11434/v1\n" + line)
            for name, use_tap in (("a", False), ("b", True)):
                self.patch(lifecycle.time, "strftime", lambda *args: name + str(len(line)))
                self.up(use_tap)
                self.assertEqual(self.daemon_env.get("KASTELLAN_LLM_EMBEDDING_URL") or None,
                                 "http://127.0.0.1:11434/v1" if use_tap else None)
                # The guard has no such fallback: without an address there is no guard.
                self.assertNotIn("KASTELLAN_LLM_GUARD_URL", self.daemon_env)
                self.down()

    def test_without_it_nothing_changes(self):
        found = self.up(use_tap=False)
        self.assertEqual(self.daemon_env["KASTELLAN_LLM_LOCAL_URL"], "http://127.0.0.1:11434/v1")
        self.assertEqual((found["tap"], self.order), (False, ["start web", "start daemon"]))

    def test_beside_live_and_status_never_open_the_live_configuration(self):
        config = self.h / ".config" / "kastellan"
        config.mkdir(parents=True)
        (config / "kastellan.env").write_text("x")

        def watched(real):
            def call(path, *args, **kwargs):
                if str(config) in str(path):
                    raise AssertionError("read " + str(path))
                return real(path, *args, **kwargs)
            return call

        for target, name in ((builtins, "open"), (io, "open"), (os, "open"), (os, "listdir"), (os, "scandir")):
            self.patch(target, name, watched(getattr(target, name)))
        with self.assertRaises(AssertionError):
            live._hashes(config)
        self.up()
        self.assertIn("live core: active", lifecycle.status(self.p, self.run_fake, env=self.env))
        self.assertEqual(self.down(), [])

    def test_status_shows_an_armed_timer_whatever_the_home(self):
        said = "\n".join(lifecycle.status(self.p, self.run_fake, env=self.env))
        self.assertNotIn("kbench-restore-live", said)
        self.timer = "active"
        self.assertFalse(self.record().exists())
        said = "\n".join(lifecycle.status(self.p, self.run_fake, env=self.env))
        self.assertRegex(said, "kbench-restore-live is armed.*KBENCH_HOME")

    def test_down_stops_it_after_the_daemon(self):
        self.up()
        self.assertEqual(self.down(), [])
        self.assertEqual(self.order, ["start web", "start tap", "start daemon",
                                      "stop daemon", "stop tap", "stop web", "stop serve"])

    def test_an_up_that_fails_or_is_interrupted_later_stops_it(self):
        for number, error in enumerate((OSError("x"), KeyboardInterrupt())):
            self.order.clear()
            self.patch(lifecycle.time, "strftime", lambda *args: "stamp{}".format(number))
            self.patch(lifecycle, "_start_daemon", mock.Mock(side_effect=error))
            with self.assertRaises((lifecycle.UpError, KeyboardInterrupt)):
                self.up()
            self.assertEqual(self.order, ["start web", "start tap", "stop daemon", "stop tap", "stop web",
                                          "stop serve"])
            self.assertEqual(self.pids, {})

    def test_the_last_capture_is_moved_aside(self):
        self.p.tap.mkdir(parents=True)
        (self.p.tap / "00001.json").write_text("old")
        self.p.state.mkdir()
        self.up()
        kept = list((self.p.home / "old").glob("*/tap/00001.json"))
        self.assertEqual([path.read_text() for path in kept], ["old"])
        self.assertTrue((kept[0].parents[1] / "state").is_dir())  # one directory for one run

    def test_it_needs_a_model_address_and_says_so_before_anything_changes(self):
        for line in ("", "KASTELLAN_LLM_LOCAL_URL=hush\n"):
            self.settings.write_text(line)
            with self.assertRaisesRegex(lifecycle.Refused, "--tap.*KASTELLAN_LLM_LOCAL_URL") as refused:
                self.up()
            self.assertNotIn("hush", str(refused.exception))
        self.assertEqual((self.said, self.order), ([], []))

    def test_the_command_passes_the_option_on(self):
        self.p.worlds.joinpath("s1-20261222-m5000-g{}".format(GENERATOR_VERSION)).mkdir(parents=True)
        self.patch(lifecycle, "up", mock.Mock(return_value={"binaries_sha256": {}}))
        with mock.patch.dict(os.environ, {"HOME": str(self.h), "KBENCH_HOME": str(self.p.home)}), \
                redirect_stdout(io.StringIO()):
            for more in ([], ["--tap"]):
                self.assertEqual(__main__.main(["up", "--seed", "1", "--anchor", "2026-12-22"] + more), 0)
                self.assertEqual(lifecycle.up.call_args[1]["use_tap"], bool(more))


class DownTest(Outside):
    def test_with_nothing_there_each_part_is_named_and_there_is_no_problem(self):
        self.assertEqual(self.down(), [])
        self.assertEqual(self.said, [
            "daemon: not running", "tap: not running", "web: not running", "serve: not running",
            "Postgres: not running",
            "live core: was not stopped by kbench; left alone"])
        self.assertEqual(self.calls, [])

    def test_puts_back_a_live_core_that_was_stopped(self):
        live.stop(self.p, self.run_fake, self.h / ".config" / "kastellan")
        self.assertEqual(self.active, "inactive")
        self.assertIn("kbench down", lifecycle.leftover(self.p))
        self.assertEqual(self.down(), [])
        self.assertEqual(self.active, "active")
        self.assertIsNone(lifecycle.leftover(self.p))
        self.assertEqual(self.said[-1], "live core: restored")

    def test_no_postgres_programs_is_a_problem_and_the_live_core_still_comes_back(self):
        asked = []

        def none(env, run):
            asked.append(self.active)
            raise FileNotFoundError("no Postgres server programs found")

        self.patch(lifecycle.instance, "pg_bin_dir", none)
        live.stop(self.p, self.run_fake, self.h / ".config" / "kastellan")
        self.assertEqual(self.down(), ["Postgres: no Postgres server programs found"])
        self.assertIn("Postgres: PROBLEM: no Postgres server programs found", self.said)
        self.assertEqual(asked, ["inactive"])  # once, and before the restore
        self.assertEqual(self.active, "active")

    def test_a_postgres_that_does_not_answer_is_a_problem(self):
        self.p.pg_data.mkdir(parents=True)
        (self.p.pg_data / "postmaster.pid").write_text("4242\n")
        self.patch(lifecycle.pg, "ANSWER_WAIT_S", 0)
        problems = self.down()
        self.assertEqual(len(problems), 1)
        self.assertRegex(problems[0], "^Postgres: .*may still be running")
        self.assertNotIn("pg_ctl", [Path(argv[0]).name for argv in self.calls])

    def test_an_instance_file_that_stays_is_said(self):
        (self.p.run / lifecycle.INSTANCE_FILE).mkdir(parents=True)  # `unlink` refuses a directory
        problems = self.down()
        self.assertEqual(len(problems), 1)
        self.assertRegex(problems[0], "^instance.json: ")
        self.assertIn(problems[0].replace(": ", ": PROBLEM: ", 1), self.said)

    def test_holds_signals_off_while_it_works(self):
        seen = []
        self.patch(lifecycle, "stop_pid", lambda p, name: seen.append(set(self.handlers.values())))
        self.down()
        self.assertEqual(seen, [{signal.SIG_IGN}] * len(lifecycle._PROCESSES))
        self.assertEqual(len(seen), 4)

    def test_says_what_it_waits_for(self):
        self.patch(lifecycle, "running", lambda p, name: 77)
        self.patch(lifecycle, "stop_pid", lambda p, name: "stopped")
        self.down()
        self.assertRegex(self.said[0], "^daemon: stopping pid 77, which can take 25 seconds")
        self.assertEqual(self.said[1], "daemon: stopped")

    def test_goes_on_after_a_process_that_will_not_stop_and_an_unreadable_one(self):
        def stop(p, name):
            if name in ("tap", "web"):
                return "not running"
            raise {"daemon": StopError("still running"), "serve": KeyboardInterrupt()}[name]

        self.patch(lifecycle, "stop_pid", stop)
        live.stop(self.p, self.run_fake, self.h / ".config" / "kastellan")
        problems = self.down()
        self.assertEqual(problems, ["daemon: still running", "serve: KeyboardInterrupt"])
        self.assertIn("Postgres: not running", self.said)
        self.assertEqual(self.active, "active")


class CommandLineTest(Case):
    """The exit status and the last line, for each way a command can end."""

    def main(self, outcome):
        out, err = io.StringIO(), io.StringIO()
        with mock.patch.dict(os.environ, {"HOME": str(self.h), "KBENCH_HOME": str(self.p.home)}), \
                mock.patch.object(lifecycle, "down", mock.Mock(side_effect=outcome)), \
                redirect_stdout(out), redirect_stderr(err):
            code = __main__.main(["down"])
        return code, err.getvalue().splitlines()

    def test_each_ending(self):
        for outcome, code, line in (([[]], 0, None), ([["x: y"]], 1, "1 problem"),
                                    (lifecycle.Refused("busy"), 2, "kbench down: busy"),
                                    (KeyboardInterrupt(), 130, "kbench down: interrupted")):
            got, said = self.main(outcome)
            self.assertEqual(got, code)
            self.assertEqual(len(said), 1 if line else 0)
            if line:
                self.assertIn(line, said[0])

    def test_an_interrupt_just_as_up_succeeded_says_that_the_instance_is_up(self):
        self.p.run.mkdir(parents=True)
        for is_up in (True, False):
            if is_up:
                (self.p.run / lifecycle.INSTANCE_FILE).write_text("{}")
            else:
                (self.p.run / lifecycle.INSTANCE_FILE).unlink()
            err = io.StringIO()
            with mock.patch.dict(os.environ, {"HOME": str(self.h), "KBENCH_HOME": str(self.p.home)}), \
                    mock.patch.object(__main__, "_up", mock.Mock(side_effect=KeyboardInterrupt)), \
                    mock.patch.object(lifecycle, "running", lambda p, name: 77), redirect_stderr(err):
                self.assertEqual(__main__.main(["up", "--seed", "1"]), 130)
            self.assertEqual("the instance is up; `kbench down` stops it" in err.getvalue(), is_up)

    def test_without_a_home_every_command_is_refused_in_one_line(self):
        """Neither KBENCH_HOME nor HOME: there is no layout, also not for the last line or an interrupt."""
        for command in (["down"], ["status"], ["up", "--seed", "1", "--beside-live"], ["generate", "--seed", "1"],
                        ["run", "--size", "quick"], ["score"]):
            err = io.StringIO()
            with mock.patch.dict(os.environ, {}, clear=True), redirect_stdout(io.StringIO()), redirect_stderr(err):
                self.assertEqual(__main__.main(command), 2, command)
            said = err.getvalue().splitlines()
            self.assertEqual(len(said), 1, said)
            self.assertRegex(said[0], "^kbench {}: HOME is not set".format(command[0]))
        err = io.StringIO()
        with mock.patch.dict(os.environ, {}, clear=True), redirect_stderr(err), \
                mock.patch.object(__main__, "_up", mock.Mock(side_effect=KeyboardInterrupt)):
            self.assertEqual(__main__.main(["up", "--seed", "1"]), 130)
        self.assertEqual(err.getvalue(), "kbench up: interrupted\n")

    def test_an_unexpected_error_shows_its_traceback_and_then_the_last_line(self):
        self.p.run.mkdir(parents=True)
        (self.p.run / live.RECORD).write_text("{}")
        code, said = self.main(ZeroDivisionError("odd"))
        self.assertEqual(code, 1)
        self.assertEqual(said[-2], "ZeroDivisionError: odd")
        self.assertIn("benchmark processes may still be running", said[-1])

    def test_a_live_core_still_stopped_is_the_last_line(self):
        self.p.run.mkdir(parents=True)
        (self.p.run / live.RECORD).write_text("{}")
        for outcome in ([[]], [["x: y"]], KeyboardInterrupt()):
            self.assertIn("`kbench down` stops them and restores it", self.main(outcome)[1][-1])


if __name__ == "__main__":
    unittest.main()
