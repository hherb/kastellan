"""What the web server answers, request by request, and one round trip through the real server."""
from __future__ import annotations

import json
import socket
import threading
import unittest
import urllib.error
import urllib.request
from datetime import date
from functools import lru_cache

from kbench import facts, web, webfacts, webfiller, websearch, webserver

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


if __name__ == "__main__":
    unittest.main()
