"""The benchmark mail server's pure parts. Nothing here runs localmail or Postgres."""
from __future__ import annotations

import os
import re
import tempfile
import unittest
from pathlib import Path
from subprocess import CompletedProcess, TimeoutExpired
from types import SimpleNamespace
from unittest import mock

from kbench import localmail
from kbench.instance import paths
from kbench.localmail import MailError, config_toml, database, dsn, parse_status, ready

KEY = "s11-20261222-m5000-g1"
STATUS = """messages_total           49
chunks_total             49
chunks_embedded          49
chunks_pending           0
failed_embeddings        0
blobs_eligible           3
blobs_extracted          3
blobs_pending            0
failed_extractions       0
attachment_chunks_embedded 3
"""


class StatusTest(unittest.TestCase):
    def test_parse_status(self):
        self.assertEqual(parse_status(STATUS)["attachment_chunks_embedded"], 3)

    def test_parse_status_leaves_out_what_is_not_a_count(self):
        self.assertEqual(parse_status("a 1\nblobs_pending None\nsome words here\n\nb 2\n"), {"a": 1, "b": 2})

    def test_ready_passes_when_all_is_drained_and_counts_match(self):
        self.assertEqual(ready(parse_status(STATUS), 49), [])

    def test_ready_names_each_problem(self):
        bad = parse_status(STATUS.replace("chunks_pending           0", "chunks_pending           7")
                                 .replace("failed_extractions       0", "failed_extractions       1"))
        probs = ready(bad, 50)
        self.assertEqual(len(probs), 3)  # pending chunks, a failed extraction, 49 messages for 50

    def test_ready_does_not_take_a_missing_counter_for_zero(self):
        self.assertEqual(len(ready(parse_status(STATUS.replace("blobs_pending", "x")), 49)), 1)
        self.assertEqual(len(ready({}, 49)), 5)

    def test_ready_sees_attachments_not_embedded_and_blobs_given_up(self):
        more = parse_status(STATUS + "attachment_chunks_total 4\nblobs_gave_up 2\n")
        self.assertEqual(len(ready(more, 49)), 2)


class Case(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.tmp = Path(tmp.name).resolve()
        self.p = paths({"KBENCH_HOME": str(self.tmp / "bench")})
        self.dir = self.p.lm / KEY


class ConfigTest(Case):
    def test_config_toml_keeps_localmail_out_of_the_keyring_and_the_user_dirs(self):
        t = config_toml(self.p, KEY, "postgresql:///x", ("k" * 48, "j" * 48))
        for needle in ['backend = "file"', "supervise_daemon = false", "enabled = false", str(self.p.home)]:
            self.assertIn(needle, t)
        self.assertNotIn(".config/localmail", t)

    def test_every_path_in_it_is_under_the_home(self):
        t = config_toml(self.p, KEY, "postgresql:///x", ("k" * 48, "j" * 48))
        found = re.findall(r'"(/[^"]*)"', t)
        self.assertEqual(len(found), 5)
        for path in found:
            self.assertTrue(path.startswith(str(self.p.home) + "/"), path)

    def test_dsn_names_the_bench_socket_and_no_port(self):
        self.assertEqual(database(KEY), "lm_s11_20261222_m5000_g1")
        got = dsn(self.p, KEY, "a b")
        self.assertEqual(got, "postgresql:///lm_s11_20261222_m5000_g1?host={}&user=a%20b".format(
            str(self.p.pg_sockets).replace("/", "%2F")))
        self.assertNotIn("port", got)

    def test_a_strange_world_key_is_refused(self):
        for bad in ("", "../x", 's1";drop', "S1"):
            with self.assertRaises(MailError):
                database(bad)


class CommandTest(Case):
    def test_names_the_config_and_inherits_nothing(self):
        env = {"HOME": "/h", "USER": "u", "PATH": "/evil", "PGHOST": "live", "XDG_CONFIG_HOME": "/x",
               "LOCALMAIL_DSN_OVERRIDE": "live", "KBENCH_LOCALMAIL_BIN": "/lm"}
        argv, clean = localmail.command(self.p, self.dir / "config.toml", env, ["search-status"])
        config = str(self.dir / "config.toml")
        self.assertEqual(argv, ["/lm", "--config", config, "search-status"])
        self.assertEqual(clean, {
            "HOME": "/h", "USER": "u", "PATH": "/usr/bin:/bin", "LANG": "C.UTF-8", "HF_HUB_OFFLINE": "1",
            "PYTHONDONTWRITEBYTECODE": "1", "PYTHONUNBUFFERED": "1", "LOCALMAIL_CONFIG": config})

    def test_refuses_a_config_outside_the_home(self):
        (self.p.home).mkdir()
        (self.p.home / "link").symlink_to(self.tmp)
        for bad in (self.tmp / "config.toml", self.p.home / ".." / "config.toml",
                    self.p.home / "link" / "config.toml", self.p.home):
            with self.assertRaises(MailError):
                localmail.command(self.p, bad, {"HOME": "/h"}, ["search-status"])

    def test_a_failure_shows_the_reason_but_no_line_that_may_quote_the_config(self):
        def run(argv, **kwargs):
            return CompletedProcess(argv, 1, "tok-en\n", "input_value='hunter2'\nError: no such account\n")

        with self.assertRaisesRegex(MailError, "import: Error: no such account") as caught:
            localmail.call(self.p, self.dir / "config.toml", {"HOME": "/h"}, run, "import", "x")
        self.assertNotIn("hunter2", str(caught.exception))
        self.assertNotIn("tok-en", str(caught.exception))

    def test_every_call_has_a_timeout_and_one_that_passes_it_is_named(self):
        def run(argv, **kwargs):
            raise TimeoutExpired(argv, kwargs["timeout"])

        for name, seconds in (("search-status", 120), ("add-api-user", 120), ("import", 3600),
                              ("extract-backfill", 3600), ("embed-backfill", 3600)):
            with self.assertRaisesRegex(MailError, "^localmail {}: no end within {} seconds$".format(
                    name, seconds)):
                localmail.call(self.p, self.dir / "config.toml", {"HOME": "/h"}, run, name, stdin="hunter2")

    def test_port(self):
        self.assertEqual(localmail.port({}), 18743)
        self.assertEqual(localmail.port({"KBENCH_MAIL_PORT": "20000"}), 20000)
        for bad in ("x", "80", "70000", "-1"):
            with self.assertRaises(MailError):
                localmail.port({"KBENCH_MAIL_PORT": bad})


class FinishedTest(Case):
    """Which world an existing database holds, and whether its set-up ran to the end."""

    def test_only_a_finished_setup_of_the_same_bytes_counts(self):
        manifest = {"sha256": {"mail/inbox.mbox": "aa"}}
        self.assertFalse(localmail.finished(self.dir, manifest))
        self.dir.mkdir(parents=True)
        localmail.mark_finished(self.dir, manifest)
        self.assertTrue(localmail.finished(self.dir, manifest))
        self.assertFalse(localmail.finished(self.dir, {"sha256": {"mail/inbox.mbox": "bb"}}))
        (self.dir / "finished.json").write_text("{")
        self.assertFalse(localmail.finished(self.dir, manifest))


class FastembedTest(Case):
    def test_prefers_the_spikes_copy_then_the_users_cache(self):
        env, said = {"HOME": str(self.tmp / "h")}, []
        cache = self.tmp / "h" / ".cache" / "fastembed"
        with self.assertRaises(MailError):
            localmail.ensure_fastembed(self.p, env, said.append)
        for source, text in ((cache, "cache"), (self.p.home / "localmail" / "fastembed", "spike")):
            source.mkdir(parents=True)
            (source / "m").write_text(text)
            if self.p.fastembed.exists():
                (self.p.fastembed / "m").unlink()
                self.p.fastembed.rmdir()
            localmail.ensure_fastembed(self.p, env, said.append)
            self.assertEqual((self.p.fastembed / "m").read_text(), text)
            self.assertIn(str(source), said[-1])
        count = len(said)
        localmail.ensure_fastembed(self.p, env, said.append)
        self.assertEqual(len(said), count)


class Child:
    def __init__(self):
        self.pid, self.returncode, self.done = 4242, None, []

    def poll(self):
        return self.returncode

    def terminate(self):
        self.done.append("terminate")

    def kill(self):
        self.done.append("kill")

    def wait(self, timeout=None):
        self.done.append("wait")


class ServeTest(Case):
    """Everything around the started server is a fake: no process, no port."""

    def serve(self, running, answer=lambda *a, **k: SimpleNamespace(close=lambda: None)):
        ca = self.dir / "tls" / "cert.pem"
        ca.parent.mkdir(parents=True)
        ca.write_text("")
        child = Child()
        with mock.patch.object(localmail, "wait_port_free"), \
                mock.patch.object(localmail.procs, "launch", lambda *a: child), \
                mock.patch.object(localmail.procs, "running", lambda p, name: running), \
                mock.patch.object(localmail, "_opener", lambda ca: SimpleNamespace(open=answer)):
            try:
                localmail._serve(self.p, self.dir / "config.toml", {"HOME": "/h"}, ca)
            except BaseException as error:
                return child, error
        return child, None

    def test_a_server_that_answers_as_the_recorded_process_is_left_running(self):
        child, error = self.serve(running=4242)
        self.assertEqual((child.done, error), ([], None))

    def test_a_server_that_is_no_longer_the_recorded_process_is_stopped(self):
        child, error = self.serve(running=None)
        self.assertIsInstance(error, MailError)
        self.assertRegex(str(error), "4242.*not the process that was recorded")
        self.assertEqual(child.done, ["terminate", "wait"])

    def test_an_interrupt_while_waiting_stops_it_too(self):
        def interrupt(*args, **kwargs):
            raise KeyboardInterrupt

        child, error = self.serve(running=4242, answer=interrupt)
        self.assertIsInstance(error, KeyboardInterrupt)
        self.assertEqual(child.done, ["terminate", "wait"])


class RebuildTest(Case):
    """`setup` with every outside effect replaced: what it does for each state it can find."""

    def setup(self, exists, finished, status=STATUS):
        world = self.p.worlds / KEY
        world.mkdir(parents=True)
        (world / "manifest.json").write_text('{"distinct_message_ids": 49, "sha256": {"a": "b"}}')
        (world / "facts.json").write_text('{"me": {"email": "me@example.org"}}')
        if finished:
            self.dir.mkdir(parents=True)
            localmail.mark_finished(self.dir, {"sha256": {"a": "b"}})
        done = []
        cluster = SimpleNamespace(exists=lambda db: exists, drop=lambda db: done.append("drop " + db),
                                  create=lambda db: done.append("create " + db),
                                  sql=lambda db, text: done.append(text))

        def run(argv, **kwargs):
            done.append(argv[3])
            return CompletedProcess(argv, 0, status if argv[3] == "search-status" else "key\n", "")

        with mock.patch.object(localmail, "ensure_fastembed"), \
                mock.patch.object(localmail, "_serve", lambda *a, **k: done.append("serve")), \
                mock.patch.object(localmail, "_archive_account", lambda *a, **k: done.append("account")):
            end = localmail.setup(self.p, world, run, {"HOME": "/h", "USER": "u"}, cluster=cluster,
                                  say=lambda line: None)
        return done, end

    def test_a_new_world_is_imported_in_order(self):
        done, end = self.setup(exists=False, finished=False)
        self.assertEqual(done, [
            "create " + database(KEY),
            "ALTER DATABASE {} SET timezone = 'UTC'".format(database(KEY)), "init-db", "add-api-user",
            "serve", "account", "add-api-key", "import", "import", "extract-backfill", "embed-backfill",
            "search-status"])
        self.assertEqual(end.token_file.read_text(), "key\n")
        for name in ("mail-token", "config.toml"):
            self.assertEqual(os.stat(str(self.dir / name)).st_mode & 0o777, 0o600)
        self.assertTrue(localmail.finished(self.dir, {"sha256": {"a": "b"}}))

    def test_a_finished_world_is_only_served(self):
        self.assertEqual(self.setup(exists=True, finished=True)[0], ["serve", "search-status"])

    def test_an_unfinished_world_is_dropped_and_built_again(self):
        self.assertEqual(self.setup(exists=True, finished=False)[0][:2],
                         ["drop " + database(KEY), "create " + database(KEY)])

    def test_a_world_that_does_not_come_ready_is_not_marked_finished(self):
        with self.assertRaisesRegex(MailError, "chunks_pending"):
            self.setup(False, False, STATUS.replace("chunks_pending           0", "chunks_pending 7"))
        self.assertFalse(localmail.finished(self.dir, {"sha256": {"a": "b"}}))


if __name__ == "__main__":
    unittest.main()
