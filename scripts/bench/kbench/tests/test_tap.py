"""The recording proxy, in front of a stub model server on a free loopback port."""
from __future__ import annotations

import http.client
import json
import os
import socket
import stat
import tempfile
import threading
import time
import unittest
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from unittest import mock

from kbench import instance, procs, tap

CHAT = "/v1/chat/completions"
ANSWER = b'{"choices": [{"message": {"content": "caf\xc3\xa9"}}]}'


class Stub(BaseHTTPRequestHandler):
    """Answers as the server's `reply` says: (status, headers, pieces of the body)."""
    protocol_version = "HTTP/1.1"

    def do_POST(self):
        body = self.rfile.read(int(self.headers.get("Content-Length") or 0))
        self.server.seen.append((self.command, self.path, self.headers.items(), body))
        self.server.asked.set()
        self.server.answer.wait(10)
        status, headers, pieces = self.server.reply
        try:
            self.send_response_only(status)
            for name, value in headers:
                self.send_header(name, value)
            self.end_headers()
            for piece in pieces:
                self.wfile.write(piece)
        except OSError:
            pass
        self.close_connection = True

    do_GET = do_POST

    def log_message(self, *args):
        pass


class Case(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.tmp = Path(tmp.name).resolve()
        self.out = self.tmp / "tap"
        self.stub = ThreadingHTTPServer(("127.0.0.1", 0), Stub)
        self.stub.seen, self.stub.asked, self.stub.answer = [], threading.Event(), threading.Event()
        self.stub.answer.set()
        self.reply(200, ANSWER)
        self.serve(self.stub)
        self.upstream = "http://127.0.0.1:{}".format(self.stub.server_address[1])

    def serve(self, server):
        thread = threading.Thread(target=server.serve_forever, kwargs={"poll_interval": 0.01})
        thread.start()
        self.addCleanup(thread.join)
        self.addCleanup(server.server_close)
        self.addCleanup(server.shutdown)

    def reply(self, status, body, *headers):
        self.stub.reply = (status, (("Content-Type", "application/json"), ("Content-Length", str(len(body))))
                           + headers, [body])

    def records(self):
        return [json.loads(path.read_text(encoding="utf-8")) for path in sorted(self.out.glob("*.json"))]


class TapTest(Case):
    def setUp(self):
        super().setUp()
        self.log = []
        patcher = mock.patch.object(tap._Tap, "log_message", lambda handler, form, *args: self.log.append(form % args))
        patcher.start()
        self.addCleanup(patcher.stop)
        self.server, self.port = tap.serve(self.upstream, self.out)
        self.serve(self.server)

    def ask(self, method="POST", path=CHAT, body=b'{"model": "m", "n": 1}', headers=()):
        client = http.client.HTTPConnection("127.0.0.1", self.port, timeout=10)
        try:
            client.request(method, path, body, dict(headers))
            answer = client.getresponse()
            return answer.status, answer.read(), answer.getheaders()
        finally:
            client.close()

    def test_an_exchange_is_forwarded_and_recorded(self):
        status, body, _ = self.ask()
        self.assertEqual((status, body), (200, ANSWER))
        method, path, _, sent = self.stub.seen[0]
        self.assertEqual((method, path, sent), ("POST", CHAT, b'{"model": "m", "n": 1}'))
        self.assertEqual(self.records(), [{"path": CHAT, "status": 200, "request": {"model": "m", "n": 1},
                                           "response": ANSWER.decode("utf-8")}])
        self.ask()
        self.assertEqual(sorted(os.listdir(str(self.out))), ["00001.json", "00002.json"])

    def test_a_non_chat_request_is_forwarded_and_not_recorded(self):
        self.assertEqual(self.ask("GET", "/props?x=1", None)[:2], (200, ANSWER))
        self.assertEqual(self.ask("POST", "/v1/embeddings")[:2], (200, ANSWER))
        self.assertEqual([seen[1] for seen in self.stub.seen], ["/props?x=1", "/v1/embeddings"])
        self.assertEqual(self.records(), [])

    def test_an_upstream_error_status_is_passed_through(self):
        self.reply(503, b"busy")
        self.assertEqual(self.ask()[:2], (503, b"busy"))
        self.assertEqual([(r["status"], r["response"]) for r in self.records()], [(503, "busy")])

    def test_headers_pass_both_ways_and_none_is_recorded(self):
        self.reply(200, ANSWER, ("X-Answer", "hush-down"), ("Set-Cookie", "a"), ("Set-Cookie", "b"))
        _, _, back = self.ask(headers={"Authorization": "Bearer hush-up", "X-Odd": "1"})
        sent = self.stub.seen[0][2]
        self.assertIn(("Authorization", "Bearer hush-up"), sent)
        self.assertIn(("X-Odd", "1"), sent)
        self.assertEqual([v for k, v in sent if k == "Host"], [self.upstream[len("http://"):]])
        self.assertIn(("X-Answer", "hush-down"), back)
        self.assertEqual([v for k, v in back if k == "Set-Cookie"], ["a", "b"])
        text = (self.out / "00001.json").read_text()
        self.assertNotIn("hush", text)
        self.assertEqual(set(json.loads(text)), {"path", "status", "request", "response"})

    def test_a_folded_header_passes_as_one_line_both_ways(self):
        # A header value may come folded over several lines. Passed on as it came, the tap would
        # write a line break inside a header value; a proxy has to put spaces there instead
        # (RFC 7230, section 3.2.4: one or more).
        self.reply(200, ANSWER, ("X-Answer", "one\r\n two\r\n\tthree"))
        _, _, back = self.ask(headers={"X-Odd": "one\r\n two"})
        self.assertIn(("X-Odd", "one   two"), self.stub.seen[0][2])
        self.assertIn(("X-Answer", "one   two  \tthree"), back)

    def test_a_streamed_answer_passes_and_is_recorded_whole(self):
        self.stub.reply = (200, (("Transfer-Encoding", "chunked"),),
                           [b"6\r\ndata: \r\n", b"3\r\n{}\n\r\n", b"0\r\n\r\n"])
        self.assertEqual(self.ask()[:2], (200, b"data: {}\n"))
        self.assertEqual(self.records()[0]["response"], "data: {}\n")

    def test_an_answer_that_breaks_off_breaks_off_for_the_daemon_too(self):
        for reply in ((200, (("Content-Length", "50"),), [b"half"]),
                      (200, (("Transfer-Encoding", "chunked"),), [b"4\r\nhalf\r\n"])):
            self.stub.reply = reply
            with self.assertRaises(http.client.IncompleteRead):
                self.ask()
        self.assertEqual(self.records(), [])
        self.assertEqual(self.log, ["POST /v1/chat/completions: IncompleteRead"] * 2)

    def test_two_requests_at_once_get_a_record_each(self):
        self.stub.answer.clear()
        bodies = [b'{"n": 1}', b'{"n": 2}']
        clients = [threading.Thread(target=self.ask, kwargs={"body": body}) for body in bodies]
        for client in clients:
            client.start()
        deadline = time.monotonic() + 10
        while len(self.stub.seen) < 2 and time.monotonic() < deadline:
            time.sleep(0.01)
        both = len(self.stub.seen)  # at the model server together, neither answered
        self.stub.answer.set()
        for client in clients:
            client.join()
        self.assertEqual(both, 2)
        self.assertEqual(sorted(os.listdir(str(self.out))), ["00001.json", "00002.json"])
        self.assertEqual(sorted(record["request"]["n"] for record in self.records()), [1, 2])

    def test_a_request_without_a_length_is_refused_and_not_passed_on_without_its_body(self):
        client = http.client.HTTPConnection("127.0.0.1", self.port, timeout=10)
        self.addCleanup(client.close)
        client.putrequest("POST", CHAT)
        client.putheader("Transfer-Encoding", "chunked")
        client.endheaders()
        answer = client.getresponse()
        answer.read()
        self.assertEqual(answer.status, 411)
        self.assertEqual((self.stub.seen, self.records()), ([], []))

    def test_a_dead_port_shows_as_soon_as_it_does_for_the_router(self):
        limits = []
        real = http.client.HTTPConnection

        def connection(host, port, timeout):
            limits.append(timeout)
            return real(host, port, timeout=timeout)

        with mock.patch.object(tap.http.client, "HTTPConnection", side_effect=connection):
            with socket.create_connection(("127.0.0.1", self.port), timeout=10) as client:
                client.sendall(b"GET /props HTTP/1.1\r\n\r\n")
                while client.recv(65536):
                    pass
        self.assertEqual(limits, [5])  # `connect_timeout` in llm-router/src/lib.rs

    def test_a_model_server_that_is_gone_is_a_failed_connection(self):
        with socket.socket() as free:
            free.bind(("127.0.0.1", 0))
            self.server.upstream = tap.origin("http://127.0.0.1:{}".format(free.getsockname()[1]))
        with self.assertRaises((http.client.RemoteDisconnected, ConnectionError)):
            self.ask()
        self.assertEqual(self.records(), [])
        self.assertEqual(self.log, ["POST /v1/chat/completions: ConnectionRefusedError"])

    def test_the_model_server_is_let_go_when_the_daemon_hangs_up(self):
        # A daemon that times out must not leave the model working on an answer nobody reads.
        listener = socket.create_server(("127.0.0.1", 0))
        self.addCleanup(listener.close)
        listener.settimeout(10)
        self.server.upstream = tap.origin("http://127.0.0.1:{}".format(listener.getsockname()[1]))
        client = http.client.HTTPConnection("127.0.0.1", self.port, timeout=10)
        client.request("POST", CHAT, b"{}")
        model, _ = listener.accept()
        with model:
            model.settimeout(10)
            model.recv(65536)
            client.close()
            while model.recv(65536):
                pass  # the end of the connection ends this; a time-out would raise
        self.assertEqual(self.records(), [])

    def test_only_this_user_can_read_it_and_only_this_machine_can_ask(self):
        self.ask()
        self.assertEqual(stat.S_IMODE(self.out.stat().st_mode), 0o700)
        self.assertEqual(stat.S_IMODE((self.out / "00001.json").stat().st_mode), 0o600)
        self.assertEqual(self.server.server_address[0], "127.0.0.1")


class OneLineTest(unittest.TestCase):
    def test_a_value_on_one_line_is_left_as_it_is(self):
        for value in ("", "plain", "two words", "a\tb", "Bearer abc.def=="):
            self.assertEqual(tap.one_line(value), value)

    def test_each_carriage_return_and_each_line_feed_becomes_a_space(self):
        for folded, flat in (("a\nb", "a b"), ("a\rb", "a b"), ("a\r\n b", "a   b"), ("a\n\tb", "a \tb"),
                             ("\r\nX-Made-Up: 1\r\n", "  X-Made-Up: 1  ")):
            self.assertEqual(tap.one_line(folded), flat, repr(folded))

    def test_no_line_break_is_left_whatever_stands_around_it(self):
        for text in ("a\r\rb", "\n", "a \r\n\r\n  b\n", "\ra", "a\n\n\n"):
            self.assertNotRegex(tap.one_line(text), "[\r\n]")
            self.assertEqual(len(tap.one_line(text)), len(text))


class AddressTest(unittest.TestCase):
    def test_the_daemons_address_keeps_everything_but_the_server(self):
        self.assertEqual(tap.through("http://127.0.0.1:11434/v1", 9), "http://127.0.0.1:9/v1")
        # The credential stays in the daemon's environment; the tap's command line shows none.
        self.assertEqual(tap.through("https://u:p@h.example.com/a/v1", 9), "http://u:p@127.0.0.1:9/a/v1")
        self.assertEqual(tap.origin("https://u:p@h.example.com/a/v1"), "https://h.example.com:443")
        self.assertEqual(tap.origin("http://[::1]:8/v1"), "http://[::1]:8")

    def test_what_is_no_address_is_refused_without_quoting_it(self):
        for url in ("", "hush/v1", "ftp://hush/v1", "http:///v1", "http://u:hush@h:port/v1"):
            with self.assertRaises(ValueError) as refused:
                tap.origin(url)
            self.assertNotIn("hush", str(refused.exception))


class ProcessTest(Case):
    """The tap as `up --tap` runs it: a process of its own, stopped by its pidfile."""

    def test_it_starts_answers_and_is_stopped(self):
        p = instance.paths({"HOME": str(self.tmp / "h"), "KBENCH_HOME": str(self.tmp / "bench")})
        p.run.mkdir(parents=True)
        (p.run / "tap.port").write_text("1\n")  # of an earlier tap
        real, children = procs.launch, []

        def launch(*args):
            children.append(real(*args))
            return children[-1]

        with mock.patch.object(procs, "launch", launch):
            url = tap.start(p, self.upstream + "/v1", os.environ)
        self.addCleanup(children[0].wait)
        self.addCleanup(procs.stop_pid, p, "tap")
        self.assertRegex(url, r"^http://127\.0\.0\.1:[0-9]+/v1$")
        self.assertEqual(procs.running(p, "tap"), children[0].pid)
        client = http.client.HTTPConnection(url.split("/")[2], timeout=10)
        self.addCleanup(client.close)
        client.request("POST", CHAT, b"{}")
        self.assertEqual(client.getresponse().read(), ANSWER)
        self.assertTrue((p.tap / "00001.json").is_file())
        # As this process is its parent, it has to be waited for, or it stays as a zombie.
        waiter = threading.Thread(target=children[0].wait)
        waiter.start()
        self.assertEqual(procs.stop_pid(p, "tap"), "stopped")
        waiter.join()

    def test_one_that_cannot_start_is_an_error_that_names_its_log(self):
        p = instance.paths({"HOME": str(self.tmp / "h"), "KBENCH_HOME": str(self.tmp / "bench")})
        p.run.mkdir(parents=True)
        p.tap.write_text("in the way")
        with self.assertRaisesRegex(RuntimeError, "tap.log"):
            tap.start(p, self.upstream, os.environ)
        self.assertIsNone(procs.running(p, "tap"))


if __name__ == "__main__":
    unittest.main()
