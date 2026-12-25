"""The digests a run records so that it can be made again: of the tool, of trees of files, of the model."""
from __future__ import annotations

import json
import shutil
import tempfile
import unittest
from pathlib import Path
from unittest import mock

from kbench import provenance

TAGS = {"models": [
    {"name": "inkling-2-mini:26b-a5b-ctx64k", "model": "inkling-2-mini:26b-a5b-ctx64k", "digest": "4fd270ee"},
    {"name": "muse:latest", "model": "muse:latest", "digest": "3f2693b5"}]}


class TreeTest(unittest.TestCase):
    def test_one_digest_stands_for_a_map_of_names_and_digests(self):
        found = provenance.tree_sha256({"b": "2", "a": "1"})
        self.assertRegex(found, "^[0-9a-f]{64}$")
        self.assertEqual(found, provenance.tree_sha256({"a": "1", "b": "2"}))  # the order of the map is nothing

    def test_it_changes_with_a_name_and_with_a_digest(self):
        found = {provenance.tree_sha256(tree) for tree in (
            {"a": "1", "b": "2"}, {"a": "1", "c": "2"}, {"a": "1", "b": "3"}, {"a": "1"}, {},
            {"a": "1b", "": "2"}, {"a": "", "1b": "2"})}  # no two maps run together into the same lines
        self.assertEqual(len(found), 7)


class ToolTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.package = Path(tmp.name) / "kbench"
        for name, text in (("a.py", "A = 1\n"), ("families/b.py", "B = 2\n"), ("tests/test_a.py", "T = 3\n"),
                           ("fixtures/one.json", "{}\n"), ("README.md", "words\n")):
            (self.package / name).parent.mkdir(parents=True, exist_ok=True)
            (self.package / name).write_text(text)
        self.before = provenance.tool_sha256(self.package)

    def test_a_changed_module_or_fixture_changes_the_digest(self):
        for name in ("a.py", "families/b.py", "fixtures/one.json"):
            (self.package / name).write_text("changed\n")
            self.assertNotEqual(provenance.tool_sha256(self.package), self.before, name)
            self.before = provenance.tool_sha256(self.package)
        (self.package / "c.py").write_text("")
        self.assertNotEqual(provenance.tool_sha256(self.package), self.before)

    def test_tests_caches_and_documents_do_not(self):
        (self.package / "tests" / "test_a.py").write_text("changed\n")
        (self.package / "README.md").write_text("changed\n")
        (self.package / "__pycache__").mkdir()
        (self.package / "__pycache__" / "a.cpython-312.pyc").write_bytes(b"\0")
        self.assertEqual(provenance.tool_sha256(self.package), self.before)

    def test_the_tool_itself_has_a_digest_that_is_the_same_when_asked_twice(self):
        self.assertRegex(provenance.tool_sha256(), "^[0-9a-f]{64}$")
        self.assertEqual(provenance.tool_sha256(), provenance.tool_sha256())

    def test_a_copy_of_the_tool_elsewhere_has_the_same_digest(self):
        """The names are relative to the package, so the place of a checkout is not in the digest."""
        copy = self.package.parent / "elsewhere" / "kbench"
        shutil.copytree(str(self.package), str(copy))
        self.assertEqual(provenance.tool_sha256(copy), self.before)


class ModelDigestTest(unittest.TestCase):
    def ask(self, url, model="muse:latest", answer=TAGS):
        self.asked = []

        def get(address):
            self.asked.append(address)
            if isinstance(answer, Exception):
                raise answer
            return answer

        return provenance.model_digest(url, model, get)

    def test_the_digest_of_the_tag_is_asked_of_the_servers_own_list(self):
        self.assertEqual(self.ask("http://127.0.0.1:11434/v1"), "3f2693b5")
        self.assertEqual(self.asked, ["http://127.0.0.1:11434/api/tags"])
        self.assertEqual(self.ask("http://127.0.0.1:11434/v1/", "inkling-2-mini:26b-a5b-ctx64k"), "4fd270ee")
        self.assertEqual(self.ask("https://models.example.com:8443/v1"), "3f2693b5")
        self.assertEqual(self.asked, ["https://models.example.com:8443/api/tags"])

    def test_a_tag_the_server_does_not_list_has_no_digest(self):
        for tag in ("other", "muse:7b", "muse:", "muse:latest:latest", ""):
            self.assertIsNone(self.ask("http://127.0.0.1:11434/v1", tag), tag)

    def test_a_name_without_a_tag_is_the_one_ollama_lists_as_latest(self):
        """Ollama takes `muse` for `muse:latest` and lists it under the longer name only, so the report
        said that there was no digest (issue 1106). A colon in a registry's port is no tag."""
        self.assertEqual(self.ask("http://127.0.0.1:11434/v1", "muse"), "3f2693b5")
        listed = {"models": [{"name": "registry.example:5000/team/muse:latest", "digest": "9a"}]}
        self.assertEqual(self.ask("http://127.0.0.1:11434/v1", "registry.example:5000/team/muse", listed), "9a")
        # A name that is listed as it stands is taken as it stands, before any other.
        both = {"models": [{"name": "muse:latest", "digest": "late"}, {"name": "muse", "digest": "bare"}]}
        self.assertEqual(self.ask("http://127.0.0.1:11434/v1", "muse", both), "bare")

    def test_a_server_that_is_not_such_a_one_gives_none_and_stops_nothing(self):
        for answer in (OSError("refused"), ValueError("no JSON"), TimeoutError(), [], {"models": "x"}, {"data": []},
                       {"models": [None, "muse:latest", {"name": "muse:latest"}]},
                       {"models": [{"name": "muse:latest", "digest": 7}]}, None):
            self.assertIsNone(self.ask("http://127.0.0.1:11434/v1", answer=answer), answer)

    def test_no_address_or_one_with_a_credential_is_not_asked(self):
        for url in (None, "", "http://user:secret@127.0.0.1:11434/v1", "not an address", "ftp://127.0.0.1/v1"):
            self.assertIsNone(self.ask(url), url)
            self.assertEqual(self.asked, [], url)

    def test_an_answer_that_is_no_200_is_no_list_though_it_is_json(self):
        """An error page of a server may be JSON too, and may even have a list of `models`."""
        class Answer:
            def __init__(self, status):
                self.status = status

            def read(self, most):
                return json.dumps(TAGS).encode()

            def __enter__(self):
                return self

            def __exit__(self, *error):
                return False

        class Connection:
            status = 200

            def __init__(self, host, port, timeout):
                self.asked = (host, port)

            def request(self, method, path, headers):
                self.path = path

            def getresponse(self):
                return Answer(Connection.status)

            def close(self):
                pass

        with mock.patch.object(provenance.http.client, "HTTPConnection", Connection):
            self.assertEqual(provenance.http_get("http://127.0.0.1:11434/api/tags"), TAGS)
            for status in (404, 500, 204, 301):
                Connection.status = status
                with self.assertRaisesRegex(ValueError, "answered {}".format(status)):
                    provenance.http_get("http://127.0.0.1:11434/api/tags")

    def test_the_answer_is_read_as_json_and_only_so_much_of_it(self):
        self.assertEqual(provenance._parsed(json.dumps(TAGS).encode()), TAGS)
        with self.assertRaises(ValueError):
            provenance._parsed(b"<html>")


if __name__ == "__main__":
    unittest.main()
