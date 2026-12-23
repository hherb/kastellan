"""What the web server answers, request by request, and one round trip through the real server."""
from __future__ import annotations

import errno
import http.server
import io
import json
import os
import socket
import tempfile
import threading
import time
import unittest
import urllib.error
import urllib.request
from contextlib import redirect_stderr
from datetime import date
from functools import lru_cache
from pathlib import Path
from unittest import mock

from kbench import __main__, facts, instance, lifecycle, procs, web, webfacts, webfiller, websearch, webserver
from kbench import world as generated

ANCHOR = date(2026, 12, 22)
BASE = "http://[::1]:18712"


@lru_cache(maxsize=None)
def world(seed=11):
    graph = facts.build_graph(seed, ANCHOR)
    found = webfacts.build(graph)
    records = [web.record(p) for p in webfiller.render(graph, found)]
    return found, websearch.Index(records), {r["path"]: r for r in records}


def get(target, method="GET"):
    _, index, pages = world()
    return webserver.respond(index, pages, BASE, method, target)


class BaseTest(unittest.TestCase):
    def test_the_address_is_the_ipv6_loopback_with_brackets(self):
        self.assertEqual(webserver.base_url(18712), "http://[::1]:18712")
        self.assertEqual(webserver.HOST, "::1")
        self.assertEqual(webserver.DEFAULT_PORT, 18712)


class PageTest(unittest.TestCase):
    def test_a_page_is_served_as_html_with_its_text(self):
        found, _, pages = world()
        operator = found.operators[0]
        status, kind, body = get("/{}/about.html".format(operator.org.key))
        self.assertEqual((status, kind), (200, "text/html; charset=utf-8"))
        self.assertEqual(body.decode("ascii"), pages[operator.org.key + "/about.html"]["html"])
        self.assertIn(operator.permit, body.decode("ascii"))

    def test_the_address_token_is_filled_in(self):
        _, _, pages = world()
        for path, record in pages.items():
            status, _, body = get("/" + path)
            self.assertEqual(status, 200, path)
            self.assertNotIn(b"{{BASE}}", body, path)
            self.assertEqual(body.count(BASE.encode()), record["html"].count(web.URL), path)
        index = get("/gazetteer/index.html")[2].decode("ascii")
        self.assertIn(BASE + "/gazetteer/guide/", index)
        # Whatever a page says of an address is under the server's own.
        self.assertEqual(index.count("http"), index.count(BASE))

    def test_the_root_lists_every_sites_index(self):
        _, _, pages = world()
        status, kind, body = get("/")
        self.assertEqual((status, kind), (200, "text/plain; charset=utf-8"))
        lines = body.decode("ascii").splitlines()
        self.assertEqual(lines, sorted("{}/{}/index.html".format(BASE, site)
                                       for site in {r["site"] for r in pages.values()}))
        self.assertEqual(len(lines), 27)


class SearchTest(unittest.TestCase):
    def test_a_search_answers_in_the_searxng_form(self):
        found, index, _ = world()
        name = found.operators[0].org.name
        status, kind, body = get("/search?q={}+permit&format=json".format(name.replace(" ", "+")))
        self.assertEqual((status, kind), (200, "application/json"))
        answer = json.loads(body)
        self.assertEqual(answer["query"], name + " permit")
        hits = index.search(name + " permit")
        self.assertEqual(len(answer["results"]), 10)
        self.assertEqual(answer["results"], [
            {"url": "{}/{}".format(BASE, h["path"]), "title": h["title"], "content": h["snippet"], "engine": "kbench"}
            for h in hits])
        for result in answer["results"]:
            self.assertTrue(all(isinstance(result[key], str) for key in ("url", "title", "content", "engine")))
            self.assertTrue(result["url"].startswith(BASE + "/"))

    def test_the_second_group_is_asked_for_by_number(self):
        _, index, _ = world()
        answer = json.loads(get("/search?q=permit&pageno=2")[2])
        self.assertEqual([r["url"] for r in answer["results"]],
                         ["{}/{}".format(BASE, h["path"]) for h in index.search("permit", pageno=2)])
        for odd in ("0", "-3", "x", ""):
            first = json.loads(get("/search?q=permit&pageno=" + odd)[2])
            self.assertEqual(first, json.loads(get("/search?q=permit")[2]), odd)

    def test_a_query_without_a_word_is_answered_with_no_hits_and_never_an_error(self):
        """`web.search` turns any status but 200 into a failed call."""
        for target in ("/search", "/search?", "/search?q=", "/search?q=%21%3F", "/search?q=" + "x" * 5000,
                       "/search?q=caf%C3%A9", "/search?format=json", "/search?q=%ZZ", "/search?q=a&q=b",
                       "/search?q=" + "permit+" * 700):
            status, kind, body = get(target)
            self.assertEqual((status, kind), (200, "application/json"), target[:40])
            answer = json.loads(body)
            self.assertIsInstance(answer["results"], list, target[:40])
            body.decode("ascii")
        self.assertEqual(json.loads(get("/search?q=")[2]), {"query": "", "results": []})
        self.assertEqual(json.loads(get("/search?q=%21%3F")[2])["results"], [])


class RefusalTest(unittest.TestCase):
    def test_what_is_no_page_is_not_found(self):
        for target in ("/../manifest.json", "/%2e%2e/x", "/gazetteer/../../manifest.json", "/gazetteer",
                       "/gazetteer/", "/manifest.json", "/web/pages.json", "//gazetteer/index.html",
                       "gazetteer/index.html", "", "/gazetteer/index.html?x=1", "/gazetteer/index.html?",
                       "/?x=1", "/searching", "/search/x", "/" + "a" * 9000, "/gazetteer/index.html#top",
                       "/gazetteer/index.html/", "/GAZETTEER/index.html", "/caf\u00e9",
                       "/search?q=" + "x" * 9000):
            status, kind, body = get(target)
            self.assertEqual((status, kind), (404, "text/plain; charset=utf-8"), target[:50])
            self.assertEqual(body, b"no such page\n")

    def test_only_get_is_served(self):
        for method in ("HEAD", "POST", "PUT", "DELETE", "PATCH", "OPTIONS", "get", ""):
            for target in ("/", "/gazetteer/index.html", "/search?q=permit", "/nothing"):
                status, kind, body = get(target, method)
                self.assertEqual((status, kind), (405, "text/plain; charset=utf-8"), (method, target))
                self.assertEqual(body, b"only GET is served\n")


class RealServerTest(unittest.TestCase):
    def setUp(self):
        _, index, pages = world()
        self.lines = []
        try:
            self.server = webserver.make_server(index, pages, 0, log=self.lines.append)
        except OSError as error:
            self.skipTest("[::1] cannot be bound on this host: {}".format(error))
        self.base = webserver.base_url(self.server.server_address[1])
        threading.Thread(target=self.server.serve_forever, daemon=True).start()

    def tearDown(self):
        self.server.shutdown()
        self.server.server_close()

    def fetch(self, target):
        with urllib.request.urlopen(self.base + target, timeout=10) as found:
            return found.status, found.headers["Content-Type"], found.read()

    def test_a_page_and_a_search_over_the_wire(self):
        found, _, pages = world()
        key = found.operators[0].org.key
        status, kind, body = self.fetch("/{}/about.html".format(key))
        self.assertEqual((status, kind), (200, "text/html; charset=utf-8"))
        self.assertEqual(body.decode("ascii"), pages[key + "/about.html"]["html"])

        status, kind, body = self.fetch("/search?q=permit&format=json")
        self.assertEqual((status, kind), (200, "application/json"))
        for result in json.loads(body)["results"]:
            self.assertTrue(result["url"].startswith(self.base + "/"), result["url"])
        # An index names its pages under the address the server really listens on.
        self.assertIn(self.base + "/gazetteer/guide/", self.fetch("/gazetteer/index.html")[2].decode("ascii"))

        with self.assertRaises(urllib.error.HTTPError) as refused:
            self.fetch("/../manifest.json")
        self.assertEqual(refused.exception.code, 404)
        refused.exception.close()
        request = urllib.request.Request(self.base + "/", data=b"x", method="POST")
        with self.assertRaises(urllib.error.HTTPError) as refused:
            urllib.request.urlopen(request, timeout=10)
        self.assertEqual(refused.exception.code, 405)
        refused.exception.close()
        self.assertEqual(self.lines, [
            "GET /{}/about.html 200".format(key), "GET /search?q=permit&format=json 200",
            "GET /gazetteer/index.html 200", "GET /../manifest.json 404", "POST / 405"])

    def test_it_listens_on_the_ipv6_loopback_only(self):
        port = self.server.server_address[1]
        self.assertEqual(self.server.server_address[0], "::1")
        with self.assertRaises(OSError):
            socket.create_connection(("127.0.0.1", port), timeout=2).close()


class CheckPortTest(unittest.TestCase):
    """What `up` asks before it changes anything."""

    def listening(self):
        taken = socket.socket(socket.AF_INET6, socket.SOCK_STREAM)
        self.addCleanup(taken.close)
        try:
            taken.bind(("::1", 0))
        except OSError as error:
            self.skipTest("[::1] cannot be bound on this host: {}".format(error))
        taken.listen(1)
        return taken.getsockname()[1]

    def test_a_port_something_listens_on_is_named_with_the_way_out(self):
        port = self.listening()
        self.assertEqual(webserver.check_port(port),
                         "port {} on [::1] is in use; set KBENCH_WEB_PORT to a free one".format(port))

    def test_a_free_port_is_fine_and_stays_free(self):
        probe = socket.socket(socket.AF_INET6, socket.SOCK_STREAM)
        try:
            probe.bind(("::1", 0))
        except OSError as error:
            self.skipTest("[::1] cannot be bound on this host: {}".format(error))
        port = probe.getsockname()[1]
        probe.close()
        self.assertIsNone(webserver.check_port(port))
        self.assertIsNone(webserver.check_port(port))

    def test_a_port_still_in_its_wait_after_a_server_closed_is_free(self):
        """`down` and then `up`: the kernel keeps the port of a connection the server closed for a while,
        and a server that asks to reuse addresses, as this one does, binds it all the same."""
        listener = socket.socket(socket.AF_INET6, socket.SOCK_STREAM)
        self.addCleanup(listener.close)
        listener.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)  # as `http.server` sets it
        try:
            listener.bind(("::1", 0))
        except OSError as error:
            self.skipTest("[::1] cannot be bound on this host: {}".format(error))
        listener.listen(1)
        port = listener.getsockname()[1]
        client = socket.create_connection(("::1", port), timeout=5)
        self.addCleanup(client.close)
        accepted, _ = listener.accept()
        accepted.close()  # the server's side closes first, so the wait is on the server's port
        self.assertEqual(client.recv(1), b"")
        client.close()
        listener.close()
        self.assertIsNone(webserver.check_port(port))

    def test_a_host_without_the_ipv6_loopback_is_told_so(self):
        for error in (OSError(errno.EADDRNOTAVAIL, "Cannot assign requested address"),
                      OSError(errno.EAFNOSUPPORT, "Address family not supported by protocol")):
            with mock.patch.object(socket, "socket", side_effect=error):
                found = webserver.check_port(18712)
            self.assertEqual(found, "this host cannot listen on [::1]:18712 ({}); the world's web is served on "
                                    "the IPv6 loopback address and nowhere else".format(error.strerror))


class StartTest(unittest.TestCase):
    """`start`: the server as `up` runs it, a process of its own from the command a person would type."""

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.tmp = Path(tmp.name).resolve()
        self.p = instance.paths({"HOME": str(self.tmp), "KBENCH_HOME": str(self.tmp / "bench")})
        instance.private_home(self.p)
        self.world = self.tmp / "world"
        generated.generate(11, date(2026, 12, 22), self.world, 600)
        probe = socket.socket(socket.AF_INET6, socket.SOCK_STREAM)
        try:
            probe.bind(("::1", 0))
        except OSError as error:
            self.skipTest("[::1] cannot be bound on this host: {}".format(error))
        self.port = probe.getsockname()[1]
        probe.close()

        # `start` lets go of its child, which is right for a server that outlives `up`. Here the child is
        # this process's own, so it is kept and waited for.
        self.children, launch = [], procs.launch
        patcher = mock.patch.object(procs, "launch", lambda *args: self.children.append(launch(*args))
                                    or self.children[-1])
        patcher.start()
        self.addCleanup(patcher.stop)
        self.addCleanup(self.end_children)

    def end_children(self):
        """Whatever a test did or failed to do, no server it started outlives it.

        `stop` goes through the pidfile, which is the code under test: when that is broken (a failed
        assertion, a mutant) it stops nothing, and a real server would stay on a host with a live agent.
        So every child is also ended by its own handle.
        """
        for child in self.children:
            if child.poll() is None:
                child.kill()
            child.wait(timeout=10)

    def stop(self):
        said = procs.stop_pid(self.p, "web")
        for child in self.children:
            child.wait(timeout=10)
        return said

    def test_it_answers_with_the_worlds_pages_and_stops_when_told(self):
        base = webserver.start(self.p, self.world, self.port, dict(os.environ), lifecycle.answers)
        self.addCleanup(self.stop)
        self.assertEqual(base, "http://[::1]:{}".format(self.port))
        self.assertIsNotNone(procs.running(self.p, "web"))
        question = next(q for q in generated.load_questions(self.world) if q.id == "web.one_fact")
        with urllib.request.urlopen("{}/{}".format(base, question.evidence[0]), timeout=10) as found:
            self.assertIn(question.key.required[0].value, found.read().decode("ascii"))
        with urllib.request.urlopen(base + "/search?q=permit&format=json", timeout=10) as found:
            self.assertTrue(json.loads(found.read())["results"])
        self.assertEqual(self.stop(), "stopped")
        self.assertIsNone(procs.running(self.p, "web"))
        self.assertFalse(lifecycle.answers(base + "/", timeout=2))
        log = (self.p.logs / "web.log").read_text(encoding="utf-8").splitlines()
        self.assertRegex(log[0], r"^serving \d+ pages at http://\[::1\]:{}$".format(self.port))
        self.assertIn("GET /{} 200".format(question.evidence[0]), log)

    def test_another_server_on_the_port_is_not_taken_for_the_worlds(self):
        """Between the pre-flight and the start lies a ten-minute mail import. If something else took the
        port meanwhile, it answers and ours ends: `start` must say so and not hand out a foreign address."""
        class Other(http.server.HTTPServer):
            address_family = socket.AF_INET6

        class Stranger(http.server.BaseHTTPRequestHandler):
            def do_GET(self):
                self.send_response(200)
                self.send_header("Content-Length", "0")
                self.end_headers()

            def log_message(self, *args):
                pass

        other = Other(("::1", self.port), Stranger)
        thread = threading.Thread(target=other.serve_forever, daemon=True)
        thread.start()
        self.addCleanup(thread.join, 10)
        self.addCleanup(other.server_close)
        self.addCleanup(other.shutdown)
        self.assertTrue(lifecycle.answers("http://[::1]:{}/".format(self.port)))
        with self.assertRaisesRegex(RuntimeError, "the web server ended with status [0-9]+; see .*web.log"):
            webserver.start(self.p, self.world, self.port, dict(os.environ), lifecycle.answers)
        self.assertIsNone(procs.running(self.p, "web"))

    def test_a_server_of_an_earlier_start_in_the_log_does_not_count_for_this_one(self):
        """The log is appended to. Only what this start's server wrote says that it serves."""
        (self.p.logs).mkdir(parents=True, exist_ok=True)
        log = self.p.logs / "web.log"
        log.write_text("serving 273 pages at http://[::1]:{}\n".format(self.port), encoding="utf-8")
        self.assertFalse(webserver.said_serving(log, log.stat().st_size, "http://[::1]:{}".format(self.port)))
        self.assertTrue(webserver.said_serving(log, 0, "http://[::1]:{}".format(self.port)))
        self.assertFalse(webserver.said_serving(log, 0, "http://[::1]:{}".format(self.port + 1)))
        self.assertFalse(webserver.said_serving(self.p.logs / "none.log", 0, "http://[::1]:1"))

    def test_the_served_index_orders_equal_scores_by_the_worlds_seed(self):
        index, pages = webserver.load(self.world)
        records, query = list(pages.values()), "operating permit number"
        self.assertEqual(index.search(query, count=40), websearch.Index(records, salt="11").search(query, count=40))
        self.assertNotEqual(index.search(query, count=40), websearch.Index(records).search(query, count=40))

    def test_serve_web_refuses_a_port_that_is_none(self):
        """Not a traceback from the socket, and not port 0, which would serve somewhere and print `:0`."""
        for bad in ("-1", "0", "70000"):
            said = io.StringIO()
            # Were the port let through, this test would serve for ever; so serving is an error here.
            with redirect_stderr(said), mock.patch.object(webserver, "serve", side_effect=AssertionError("served")):
                code = __main__.main(["serve-web", "--world", str(self.world), "--port", bad])
            self.assertNotEqual(code, 0, bad)
            self.assertIn("--port {} is not a port from 1 to 65535".format(bad), said.getvalue())

    def test_a_world_without_its_pages_ends_the_server_and_start_says_where_to_look(self):
        (self.world / "web" / "pages.json").unlink()
        with self.assertRaisesRegex(RuntimeError, "the web server ended with status 2; see .*web.log"):
            webserver.start(self.p, self.world, self.port, dict(os.environ), lifecycle.answers)
        self.assertIn("web/pages.json is missing.", (self.p.logs / "web.log").read_text(encoding="utf-8"))

    def test_a_server_that_never_answers_is_stopped_and_start_says_so(self):
        with mock.patch.object(webserver, "_START_WAIT_S", 0.3):
            with self.assertRaisesRegex(RuntimeError, "did not answer within 0.3 seconds"):
                webserver.start(self.p, self.world, self.port, dict(os.environ), lambda url: False)
        # Nothing of it is left: the port can be bound again.
        deadline = time.monotonic() + 10
        while webserver.check_port(self.port) and time.monotonic() < deadline:
            time.sleep(0.05)
        self.assertIsNone(webserver.check_port(self.port))


if __name__ == "__main__":
    unittest.main()
