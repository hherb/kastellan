"""The model pre-check and its fixtures. No model server is asked: `post` is a fake, or a stub on loopback."""
from __future__ import annotations

import copy
import hashlib
import io
import json
import os
import socket
import tempfile
import threading
import time
import unittest
from contextlib import redirect_stderr, redirect_stdout
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path
from unittest import mock

from kbench import __main__, instance, precheck, turns
from kbench.precheck import check_reply, classify, to_fixture, unclean
from kbench.tests.test_mirrors import NOTEBOOK, rust

FIXTURES_EXPECTED = 6

PLANNER = "# Agent Notebook Prompt\n\nYou plan.\n"
SORTER = "# Sift Sorter Prompt\n\nYou sort.\n"
HEADS = ("# Agent Notebook Prompt", "# Sift Sorter Prompt")
OK = {"choices": [{"finish_reason": "stop", "message": {"content": ' {"answer": {"body": "b"}} '}}]}


def request(system, user="u", **more):
    return dict({"model": "real", "messages": [{"role": "system", "content": system},
                                               {"role": "user", "content": user}], "max_tokens": 5}, **more)


def turn(*statuses, **more):
    """A planner's user message, with a step of each of these statuses."""
    steps = [{"id": number, "status": status} for number, status in enumerate(statuses, 1)]
    return json.dumps(dict({"instruction": "i", "notebook": {"steps": steps, "findings": []},
                            "turn_budget": {"this_turn": 1, "max_turns": 40}}, **more))


def saying(text):
    """A planner's request that can be read, with this text in it."""
    return planner(turn(instruction=text))


def said(body):
    """The length of the text `saying` put in."""
    return len(json.loads(body["messages"][1]["content"])["instruction"])


ROUTINE = turn("done", "pending", current_step={"id": 2, "last_result": {"status": "ok"}})


def planner(user=turn()):
    # As the daemon's prompt assembly wraps it.
    return request("<base>\n" + PLANNER + "</base>\n\n<tools>\n</tools>\n", user)


EFFORT, KWARGS = {"reasoning_effort": "none"}, {"chat_template_kwargs": {"enable_thinking": False}}


def with_finish(reply, reason):
    changed = copy.deepcopy(reply)
    changed["choices"][0]["finish_reason"] = reason
    return changed


def with_content(reply, content):
    changed = copy.deepcopy(reply)
    changed["choices"][0]["message"]["content"] = content
    return changed


class ShapeTest(unittest.TestCase):
    def test_classify_by_the_prompt_files_first_line(self):
        self.assertEqual(classify(planner(), *HEADS), "planner")
        self.assertEqual(classify(request(PLANNER), *HEADS), "planner")
        self.assertEqual(classify(request(SORTER), *HEADS), "sorter")
        self.assertIsNone(classify(request("You judge.\n" + PLANNER), *HEADS))
        # Only the system message counts: a user's text may quote a prompt.
        self.assertIsNone(classify({"messages": [{"role": "user", "content": SORTER}]}, *HEADS))
        for odd in ({}, {"messages": []}, {"messages": [{"role": "system", "content": None}]}):
            self.assertIsNone(classify(odd, *HEADS))

    def test_fixture_drops_the_response_and_the_model(self):
        record = {"path": "/v1/chat/completions", "status": 200, "request": planner(), "response": "secret"}
        before = copy.deepcopy(record)
        got = to_fixture(record, "planner", "d1")
        self.assertEqual(set(got), {"name", "kind", "prompt_sha256", "request"})
        self.assertEqual((got["kind"], got["prompt_sha256"]), ("planner", "d1"))
        self.assertEqual(got["request"], dict(planner(), model="MODEL"))
        self.assertEqual(record, before)

    def test_check_reply(self):
        ok = OK
        self.assertEqual(check_reply("planner", ok), [])
        self.assertIn("did not stop by itself", check_reply("planner", with_finish(ok, "length"))[0])
        self.assertTrue(check_reply("planner", with_content(ok, "Sure! Here is the plan")))
        self.assertTrue(check_reply("sorter", ok))                      # no boolean `keep`
        self.assertEqual(check_reply("sorter", with_content(ok, '{"keep": false}')), [])
        self.assertTrue(check_reply("sorter", with_content(ok, '{"keep": "no"}')))
        # What the brief's example had: the daemon refuses it, as it neither calls, answers nor gives up.
        self.assertTrue(check_reply("planner", with_content(ok, '{"tick": {"step": 1}}')))
        self.assertEqual(check_reply("sorter", with_content(ok, '```json\n{"keep": false}\n```')), [])
        for content in ("[1]", "", " \u200b\n", None, '{"a": 1} {"b": 2}'):
            self.assertTrue(check_reply("planner", with_content(ok, content)), content)
        for reason in ("tool_calls", None):
            self.assertTrue(check_reply("planner", with_finish(ok, reason)), reason)
        for odd in ({}, [], None, {"choices": []}, {"choices": [None]}, {"choices": [{"finish_reason": "stop"}]}):
            self.assertTrue(check_reply("planner", odd), odd)

    def test_unclean_names_the_kind_and_not_the_content(self):
        for text, kind in (("see /home/x/a", "home directory"), ("/Users/x", "home directory"),
                           ("at 10.1.2.3 now", "IP address"), ("a\nbob@corp.com", "e-mail"),
                           ("bob@example.com.evil.net", "e-mail"), ("bob@notexample.com", "e-mail"),
                           ("on SPARK-7", "name of this")):
            found = unclean({"a": [{"b": text}]}, ("spark-7", ""))
            self.assertEqual(len(found), 1, text)
            self.assertIn(kind, found[0])
            self.assertNotIn("bob", found[0])
        self.assertEqual(unclean({"/home/": "x"}), ["a home directory"])  # a key is text too
        self.assertEqual(unclean(["a@example.com b@mail.example.org c@example.net 127.0.0.1 1.2.3"]), [])


class RunTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.tmp = Path(tmp.name).resolve()
        for name, body in (("a", planner()), ("b", request(SORTER)), ("c", planner(ROUTINE))):
            kind = "sorter" if name == "b" else "planner"
            fixture = dict(to_fixture({"request": body}, kind, "d"), name=name)
            (self.tmp / (name + ".json")).write_text(json.dumps(fixture))

    def test_run_swaps_in_the_model_and_reports_per_fixture(self):
        sent = []

        def post(url, body):
            sent.append((url, body))
            return with_content(OK, '{"keep": true}') if len(sent) == 2 else with_finish(OK, "length")

        got = precheck.run("http://h/v1/", "new", self.tmp, {}, post=post)
        self.assertEqual([(name, bool(problems)) for name, problems in got], [("a", True), ("b", False), ("c", True)])
        self.assertEqual({url for url, _ in sent}, {"http://h/v1/chat/completions"})
        self.assertEqual([body["model"] for _, body in sent], ["new"] * 3)
        self.assertEqual(sent[2][1], dict(planner(ROUTINE), model="new", **KWARGS))

    def test_a_reply_found_inside_other_text_passes_and_the_line_can_say_so(self):
        told = []
        content = '```json\n{"answer": {"body": "b"}}\n```'
        got = precheck.run("http://h/v1", "m", self.tmp, {}, post=lambda url, body: with_content(OK, content),
                           done=lambda name, problems, seconds, note: told.append((name, note)))
        self.assertEqual(got[0], ("a", []))
        self.assertEqual(told[0], ("a", "(JSON found inside other text)"))

    def asked(self, *replies):
        """One planner fixture, answered with these in turn: (problems, the note, how often it was asked)."""
        one = self.tmp / "one"
        one.mkdir(exist_ok=True)
        (one / "a.json").write_bytes((self.tmp / "a.json").read_bytes())
        left, sent, told = list(replies), [], []

        def post(url, body):
            sent.append(body)
            reply = left.pop(0)
            if isinstance(reply, Exception):
                raise reply
            return reply

        got = precheck.run("http://h/v1", "m", one, {}, post=post,
                           done=lambda name, problems, seconds, note: told.append(note))
        self.assertEqual(sent, [sent[0]] * len(sent))  # the same request again, nothing added
        return got[0][1], told[0], len(sent)

    def test_a_refused_shape_is_asked_for_once_more(self):
        tick = with_content(OK, '{"tick": null}')
        self.assertEqual(self.asked(OK), ([], "", 1))
        problems, note, count = self.asked(tick, OK)
        self.assertEqual((problems, count), ([], 2))
        self.assertRegex(note, r"^on the second ask \(first: .*exactly one of.*\)$")
        fenced = with_content(OK, 'x {"answer": {"body": "b"}}')
        self.assertRegex(self.asked(tick, fenced)[1], r"^on the second ask \(first: .*\) \(JSON found inside")
        for empty in ("", None):
            self.assertEqual(self.asked(with_content(OK, empty), OK)[2], 2)

    def test_two_refused_shapes_are_a_problem_with_both_reasons(self):
        prose, tick = with_content(OK, "Sure!"), with_content(OK, '{"tick": null}')
        problems, note, count = self.asked(prose, tick)
        self.assertEqual((note, count, len(problems)), ("", 2, 2))
        self.assertRegex(problems[0], "^first ask: .*not JSON")
        self.assertRegex(problems[1], "^second ask: .*exactly one of")
        problems, _, count = self.asked(prose, socket.timeout())
        self.assertEqual((count, len(problems)), (2, 2))
        self.assertRegex(problems[1], "^second ask: no answer within")

    def test_what_is_no_matter_of_shape_is_a_problem_at_once(self):
        prose = with_content(OK, "Sure!")
        for reply in (with_finish(OK, "length"), with_finish(prose, "length"), with_finish(prose, "tool_calls"),
                      with_finish(prose, None), {"choices": []}, precheck.PostError("the server answered 500: x"),
                      ConnectionRefusedError(111, "refused"), socket.timeout()):
            problems, note, count = self.asked(reply)
            self.assertTrue(problems, reply)
            self.assertEqual((note, count), ("", 1), reply)

    def sent(self, settings, body, kind="planner"):
        """The thinking keys a request is sent with; the fixture file must stay as it is."""
        home = self.tmp / "sent"
        home.mkdir(exist_ok=True)
        (home / "f.json").write_text(json.dumps(to_fixture({"request": body}, kind, "d")))
        before = (home / "f.json").read_bytes()
        keys = []

        def post(url, got):
            keys.append({key: got[key] for key in ("reasoning_effort", "chat_template_kwargs") if key in got})
            return with_content(OK, '{"keep": false}') if kind == "sorter" else OK

        results = precheck.run("http://h/v1", "m", home, settings, post=post)
        self.assertEqual(results[0][1], [])
        self.assertEqual((home / "f.json").read_bytes(), before)
        self.assertEqual(len(keys), 1)
        return keys[0]

    def rows(self):
        """(settings, what a request that is not to think carries), then how a capture may look."""
        switch = "KASTELLAN_LLM_THINKING_SWITCH"
        return [({}, KWARGS), ({switch: ""}, KWARGS), ({switch: "chat_template_kwargs"}, KWARGS),
                ({switch: " Reasoning_Effort "}, EFFORT)], ({}, EFFORT, KWARGS)

    def test_the_committed_planner_fixtures_turns(self):
        kinds = {}
        for path in precheck.FIXTURES.glob("planner-*.json"):
            fixture = json.loads(path.read_text(encoding="utf-8"))
            kinds[path.stem] = turns.kind_of(fixture["request"])
            for settings, key in self.rows()[0]:
                want = {} if path.stem == "planner-smallest" else key
                self.assertEqual(self.sent(settings, fixture["request"]), want, (path.stem, settings))
                off = dict(settings, KASTELLAN_LLM_DISABLE_THINKING="0")
                self.assertEqual(self.sent(off, fixture["request"]), {}, path.stem)
        self.assertEqual(kinds, {"planner-smallest": "plan", "planner-median": "routine",
                                 "planner-largest": "routine"})

    def test_a_routine_turn_follows_the_settings_whatever_the_capture_had(self):
        settings_rows, captures = self.rows()
        for captured in captures:
            body = dict(planner(ROUTINE), **captured)
            for settings, key in settings_rows:
                self.assertEqual(self.sent(settings, body), key, (settings, captured))
            for off in ("0", "false", "No", " off "):
                self.assertEqual(self.sent({"KASTELLAN_LLM_DISABLE_THINKING": off}, body), {}, captured)

    def test_the_turns_that_may_think_get_no_key(self):
        write_answer = rust("WRITE_ANSWER_DIRECTIVE", NOTEBOOK + "thinking.rs")
        for name, user in (
                ("plan", turn()),
                ("replan", turn("failed", "pending", last_failure={"step": 1, "result": {}})),
                ("replan", turn("failed", last_failure={"step": 1, "result": {}}, blocks=["b"])),
                ("write answer", turn("done", turn_budget={"directive": write_answer}))):
            self.assertEqual(turns.kind_of(planner(user)), name)
            for captured in self.rows()[1]:
                self.assertEqual(self.sent({}, dict(planner(user), **captured)), {}, (name, captured))

    def test_the_turns_that_never_think_get_the_key_also_with_suppression_off(self):
        asked_again = planner(ROUTINE)
        asked_again["messages"] += [{"role": "assistant", "content": "x"}, {"role": "user", "content": "again"}]
        forced = planner(turn("pending", turn_budget={"directive": rust("ANSWER_DIRECTIVE", NOTEBOOK + "run.rs")}))
        for name, body in (("re-ask", asked_again), ("forced answer", forced)):
            self.assertEqual(turns.kind_of(body), name)
            self.assertEqual(self.sent({"KASTELLAN_LLM_DISABLE_THINKING": "0"}, body), KWARGS)

    def test_a_routine_turn_is_sent_with_the_effort_the_settings_name(self):
        """Issue 1172: `KASTELLAN_LLM_ROUTINE_EFFORT`, as `thinking.rs` gives it to a routine turn alone."""
        on = {"KASTELLAN_LLM_THINKING_SWITCH": "reasoning_effort", "KASTELLAN_LLM_DISABLE_THINKING": "0"}
        forced = planner(turn("pending", turn_budget={"directive": rust("ANSWER_DIRECTIVE", NOTEBOOK + "run.rs")}))
        for word, sent in (("low", "low"), (" Medium ", "medium"), ("HIGH", "high")):
            settings = dict(on, KASTELLAN_LLM_ROUTINE_EFFORT=word)
            for captured in self.rows()[1]:
                self.assertEqual(self.sent(settings, dict(planner(ROUTINE), **captured)), {"reasoning_effort": sent})
            # No other request changes: a plan thinks as it likes, the last turn and the sorter do not think.
            self.assertEqual(self.sent(settings, planner(turn())), {})
            self.assertEqual(self.sent(settings, forced), EFFORT)
            self.assertEqual(self.sent(settings, request(SORTER), "sorter"), EFFORT)
        # Unset, a routine turn that may think carries no key, as before.
        self.assertEqual(self.sent(on, planner(ROUTINE)), {})

    def test_an_effort_the_daemon_would_refuse_at_boot_is_refused_here(self):
        on = {"KASTELLAN_LLM_THINKING_SWITCH": "reasoning_effort", "KASTELLAN_LLM_DISABLE_THINKING": "0"}
        name = "KASTELLAN_LLM_ROUTINE_EFFORT"
        refused = [dict(on, **{name: word}) for word in ("none", "", "  ", "lo", "minimal")]
        # The other dialect has no effort to send; and with thinking off a routine turn does not think at all.
        refused += [{name: "low", "KASTELLAN_LLM_DISABLE_THINKING": "0"},
                    {name: "low", "KASTELLAN_LLM_THINKING_SWITCH": "reasoning_effort"}]
        for settings in refused:
            with self.assertRaises(instance.SettingsError, msg=settings) as caught:
                precheck.run("http://h/v1", "m", self.tmp, settings, post=lambda url, body: OK)
            self.assertIn(name, str(caught.exception))

    def test_a_sorter_always_gets_the_key_also_when_captured_without(self):
        settings_rows, captures = self.rows()
        for captured in captures:
            for settings, key in settings_rows:
                for off in ("1", "0"):
                    self.assertEqual(self.sent(dict(settings, KASTELLAN_LLM_DISABLE_THINKING=off),
                                               request(SORTER, **captured), "sorter"), key)

    def test_a_turn_that_cannot_be_told_is_a_problem_and_not_a_guess(self):
        no_user = planner()
        del no_user["messages"][1]
        three = planner()
        three["messages"].append({"role": "user", "content": "x"})
        for body in (planner("prose"), planner("[1]"), planner("{}"), planner('{"notebook": {}, "turn_budget": {}}'),
                     planner(turn(turn_budget=3)), planner(turn("done", turn_budget={"directive": "new words"})),
                     # A block stays in the message for good, so it does not say that the last call was blocked.
                     planner(turn("pending", blocks=["b"], current_step={"id": 1, "last_result": {}})),
                     no_user, three):
            (self.tmp / "a.json").write_text(json.dumps(dict(to_fixture({"request": body}, "planner", "d"), name="a")))
            asked, told = [], []
            got = precheck.run("http://h/v1", "m", self.tmp, {}, post=lambda url, sent: asked.append(sent) or OK,
                               done=lambda name, problems, seconds, note: told.append(name))
            self.assertEqual(got[0], ("a", ["cannot tell what kind of planner turn this is"]), body)
            self.assertEqual((len(got), told), (3, ["a", "b", "c"]))  # and the rest still runs

    def test_a_setting_the_router_refuses_is_refused(self):
        for key in ("KASTELLAN_LLM_THINKING_SWITCH", "KASTELLAN_LLM_DISABLE_THINKING"):
            with self.assertRaisesRegex(instance.SettingsError, key):
                self.sent({key: "maybe"}, planner())

    def test_a_connection_failure_or_timeout_is_a_problem_line_and_the_rest_still_runs(self):
        failures = [ConnectionRefusedError(111, "refused"), socket.timeout("timed out")]

        def post(url, body):
            if failures:
                raise failures.pop(0)
            return OK

        got = precheck.run("http://h/v1", "m", self.tmp, {}, post=post)
        self.assertIn("refused", got[0][1][0])
        self.assertIn("180 seconds", got[1][1][0])
        self.assertEqual(got[2], ("c", []))

    def test_a_real_refused_connection_is_a_problem_line(self):
        with socket.socket() as free:
            free.bind(("127.0.0.1", 0))
            got = precheck.run("http://127.0.0.1:{}/v1".format(free.getsockname()[1]), "m", self.tmp, {})
        self.assertEqual([len(problems) for _, problems in got], [1, 1, 1])


class PostTest(unittest.TestCase):
    def serve(self, status, body):
        seen = []

        class Stub(BaseHTTPRequestHandler):
            def do_POST(self):
                seen.append((self.path, self.headers["Content-Type"],
                             json.loads(self.rfile.read(int(self.headers["Content-Length"])))))
                self.send_response(status)
                self.end_headers()
                self.wfile.write(body)

            def log_message(self, *args):
                pass

        server = HTTPServer(("127.0.0.1", 0), Stub)
        thread = threading.Thread(target=server.serve_forever, kwargs={"poll_interval": 0.01})
        thread.start()
        self.addCleanup(thread.join)
        self.addCleanup(server.server_close)
        self.addCleanup(server.shutdown)
        return "http://127.0.0.1:{}/v1/chat/completions".format(server.server_address[1]), seen

    def test_the_answer_is_parsed_and_no_proxy_is_used(self):
        url, seen = self.serve(200, json.dumps(OK).encode())
        with mock.patch.dict(os.environ, {"http_proxy": "http://127.0.0.1:1", "no_proxy": ""}):
            self.assertEqual(precheck.http_post(url, {"a": "é"}), OK)
        self.assertEqual(seen, [("/v1/chat/completions", "application/json", {"a": "é"})])

    def test_the_limit_is_a_total_however_the_answer_trickles(self):
        listener = socket.create_server(("127.0.0.1", 0))
        self.addCleanup(listener.close)
        url = "http://127.0.0.1:{}/v1/chat/completions".format(listener.getsockname()[1])
        for start in (b"HTTP/1.1 200 OK\r\n\r\n", b"HTTP/1.1 200 OK\r\nX: "):  # in the body, and in a header

            def trickle():
                peer, _ = listener.accept()
                with peer:
                    try:
                        peer.recv(65536)
                        peer.sendall(start)
                        while True:
                            peer.sendall(b" ")
                            time.sleep(0.02)
                    except OSError:
                        pass

            thread = threading.Thread(target=trickle)
            thread.start()
            started = time.monotonic()
            with mock.patch.object(precheck, "LIMIT_S", 0.3), self.assertRaises(socket.timeout):
                precheck.http_post(url, {})
            self.assertLess(time.monotonic() - started, 2)
            thread.join()

    def test_an_error_status_or_an_answer_that_is_not_json_is_a_problem(self):
        for status, body, said in ((404, b'{"error": "model not found"}', "404.*model not found"),
                                   (200, b"<html>", "JSON")):
            url, _ = self.serve(status, body)
            with self.assertRaisesRegex(precheck.PostError, said):
                precheck.http_post(url, {})


class FixturesTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.tmp = Path(tmp.name).resolve()
        self.source, self.out, self.prompts = (self.tmp / name for name in ("tap", "out", "prompts"))
        self.source.mkdir()
        self.prompts.mkdir()
        (self.prompts / "agent_notebook.md").write_text(PLANNER)
        (self.prompts / "sift_sorter.md").write_text(SORTER)
        self.number = 0

    def record(self, body, status=200):
        self.number += 1
        (self.source / "{:05d}.json".format(self.number)).write_text(json.dumps(
            {"path": "/v1/chat/completions", "status": status, "request": body, "response": "r"}))

    def make(self, names=()):
        return precheck.make_fixtures(self.source, self.out, self.prompts, names)

    def test_the_smallest_the_median_and_the_largest_below_the_limit(self):
        for size in (400, 10, 300, 200, 100, 121 * 1024):
            self.record(saying("x" * size))
        self.record(saying("x" * 10))  # the same request again
        self.record(saying(""), status=500)
        self.record(request("You judge."))
        self.record(request(SORTER))
        written, counts = self.make()
        self.assertEqual(counts, {"planner": 8, "sorter": 1, "neither": 1, "cut address": 0, "unclear turn": 0})
        self.assertEqual([path.name for path, _ in written],
                         ["planner-smallest.json", "planner-median.json", "planner-largest.json",
                          "sorter-smallest.json"])
        got = [json.loads(path.read_text()) for path, _ in written]
        self.assertEqual([said(f["request"]) for f in got[:3]], [10, 200, 400])
        self.assertEqual([f["name"] + ".json" for f in got], [path.name for path, _ in written])
        self.assertEqual(got[3]["prompt_sha256"], hashlib.sha256(SORTER.encode()).hexdigest())
        self.assertEqual([size for _, size in written], [path.stat().st_size for path, _ in written])

    def test_nothing_is_written_when_one_is_unclean(self):
        self.record(request(SORTER))
        self.record(saying("in /home/someone"))
        with self.assertRaisesRegex(precheck.FixtureError, "planner-smallest: a home directory$"):
            self.make()
        self.assertFalse(self.out.exists())

    def test_a_request_with_a_cut_address_is_left_out_whole_and_counted(self):
        # The daemon's previews cut text short, addresses with it; no check can tell what they were.
        self.record(saying("from a@shop.example.com"))
        self.record(saying("from news@shop.exam"))
        written, counts = self.make()
        self.assertEqual(counts, {"planner": 2, "sorter": 0, "neither": 0, "cut address": 1, "unclear turn": 0})
        self.assertEqual([path.name for path, _ in written], ["planner-smallest.json"])
        self.assertIn("a@shop.example.com", written[0][0].read_text())
        self.record(saying("from news@shop.exam in /home/someone"))  # not the address alone
        with self.assertRaises(precheck.FixtureError):
            self.make()

    def test_a_planner_request_whose_turn_cannot_be_told_is_left_out_and_counted(self):
        for size in (10, 200, 400):
            self.record(saying("x" * size))
        for size in (0, 190, 500):  # these would be the smallest, near the median, and the largest
            self.record(planner(turn("done", blocks=["b"], instruction="y" * size)))
        self.record(planner("prose"))
        self.record(planner(turn("done", blocks=["b"], instruction="from news@shop.exam")))  # counted once
        written, counts = self.make()
        self.assertEqual(counts, {"planner": 8, "sorter": 0, "neither": 0, "cut address": 1, "unclear turn": 4})
        got = [json.loads(path.read_text())["request"] for path, _ in written]
        self.assertEqual([said(body) for body in got],
                         [10, 200, 400])

    def test_nothing_is_written_when_no_planner_request_can_be_used(self):
        self.record(request(SORTER))  # a usable sorter does not make up for it
        self.record(planner(turn("done", blocks=["b"])))
        self.record(planner(turn("done", blocks=["c"])))
        with self.assertRaisesRegex(precheck.FixtureError, "none of the 2 planner .* 2 .*kind of planner turn"):
            self.make()
        self.assertFalse(self.out.exists())

    def test_a_capture_made_with_another_version_of_the_prompt_is_refused(self):
        self.record(planner())
        (self.prompts / "agent_notebook.md").write_text(PLANNER + "More.\n")
        with self.assertRaisesRegex(precheck.FixtureError, "agent_notebook.md"):
            self.make()

    def test_an_empty_capture_is_refused(self):
        with self.assertRaises(precheck.FixtureError):
            self.make()


class CommandTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.home = Path(tmp.name).resolve()
        self.env = {"HOME": str(self.home / "h"), "KBENCH_HOME": str(self.home / "bench"), "USER": "someone"}
        self.p = instance.paths(self.env)
        self.p.home.mkdir()
        (self.p.home / "settings.env").write_text(
            "KASTELLAN_LLM_LOCAL_URL=http://set/v1\nKASTELLAN_LLM_LOCAL_MODEL=set-model\n")
        self.fixtures = self.home / "fixtures"
        self.fixtures.mkdir()
        self.asked, self.reply = [], OK
        self.patch(precheck, "FIXTURES", self.fixtures)
        self.patch(precheck, "http_post", self.post)
        self.patch(precheck, "PROMPTS", self.home / "prompts")
        (self.home / "prompts").mkdir()
        (self.home / "prompts" / "agent_notebook.md").write_text(PLANNER)
        self.fixture(hashlib.sha256(PLANNER.encode()).hexdigest())

    def patch(self, target, name, value):
        patcher = mock.patch.object(target, name, value)
        patcher.start()
        self.addCleanup(patcher.stop)

    def post(self, url, body):
        self.asked.append((url, body["model"]))
        return self.reply

    def fixture(self, digest):
        (self.fixtures / "one.json").write_text(json.dumps(
            dict(to_fixture({"request": planner()}, "planner", digest), name="one")))

    def main(self, *argv):
        out, err = io.StringIO(), io.StringIO()
        with mock.patch.dict(os.environ, self.env), redirect_stdout(out), redirect_stderr(err):
            code = __main__.main(list(argv))
        return code, out.getvalue(), err.getvalue()

    def test_the_server_and_the_model_come_from_the_settings_unless_given(self):
        code, out, err = self.main("precheck")
        self.assertEqual((code, err), (0, ""))
        self.assertRegex(out, r"^one: ok, \d+ s\n$")
        self.main("precheck", "--model", "m", "--url", "http://u/v1")
        self.assertEqual(self.asked, [("http://set/v1/chat/completions", "set-model"),
                                      ("http://u/v1/chat/completions", "m")])

    def test_a_problem_is_exit_status_1(self):
        self.reply = with_finish(OK, "length")
        code, out, _ = self.main("precheck")
        self.assertEqual(code, 1)
        self.assertRegex(out, "^one: PROBLEM: .*did not stop by itself")

    def test_a_second_ask_is_said(self):
        replies = [with_content(OK, "Sure!"), OK]
        self.patch(precheck, "http_post", lambda url, body: replies.pop(0))
        code, out, _ = self.main("precheck")
        self.assertEqual(code, 0)
        self.assertRegex(out, r"^one: ok on the second ask \(first: .*not JSON.*\), \d+ s\n$")

    def test_no_fixture_is_a_problem_and_not_a_pass(self):
        (self.fixtures / "one.json").unlink()
        code, _, err = self.main("precheck")
        self.assertEqual(code, 1)
        self.assertIn("no fixture", err)

    def test_a_fixture_of_another_prompt_warns_and_still_runs(self):
        self.fixture("old")
        code, out, err = self.main("precheck")
        self.assertEqual((code, len(self.asked)), (0, 1))
        self.assertRegex(err, r"^\[WARN\] one: .*agent_notebook\.md")

    def test_an_address_with_a_credential_is_refused_and_not_shown(self):
        code, out, err = self.main("precheck", "--url", "http://u:hush@h/v1")
        self.assertEqual((code, self.asked), (2, []))
        self.assertNotIn("hush", out + err)

    def test_an_address_that_is_none_is_refused_with_a_sentence(self):
        for url in ("127.0.0.1:11434/v1", "h/v1", "ftp://h/v1", "http://h:port/v1"):
            code, _, err = self.main("precheck", "--url", url)
            self.assertEqual((code, self.asked), (2, []), url)
            self.assertIn("http or https", err)
            self.assertNotIn("Traceback", err)

    def test_the_thinking_switch_comes_from_the_settings_file(self):
        with open(str(self.p.home / "settings.env"), "a") as settings:
            settings.write("KASTELLAN_LLM_THINKING_SWITCH=reasoning_effort\n")
        fixture = json.loads((self.fixtures / "one.json").read_text())
        fixture["request"] = dict(planner(ROUTINE), model="MODEL", chat_template_kwargs={"enable_thinking": False})
        (self.fixtures / "one.json").write_text(json.dumps(fixture))
        bodies = []
        self.patch(precheck, "http_post", lambda url, body: bodies.append(body) or OK)
        for more in ((), ("--url", "http://u/v1", "--model", "m")):
            self.assertEqual(self.main("precheck", *more)[0], 0)
            self.assertEqual(bodies[-1].get("reasoning_effort"), "none")
            self.assertNotIn("chat_template_kwargs", bodies[-1])

    def test_a_lenient_pass_is_said(self):
        self.reply = with_content(OK, 'Here: {"answer": {"body": "b"}}')
        code, out, _ = self.main("precheck")
        self.assertEqual(code, 0)
        self.assertRegex(out, r"^one: ok \(JSON found inside other text\), \d+ s\n$")

    def test_the_fixtures_command(self):
        self.p.tap.mkdir()
        self.p.prompts.mkdir()
        (self.p.prompts / "agent_notebook.md").write_text(PLANNER)
        (self.p.prompts / "sift_sorter.md").write_text(SORTER)
        capture = self.p.tap / "00001.json"
        capture.write_text(json.dumps({"path": "p", "status": 200, "request": planner(), "response": "r"}))
        argv = ("fixtures", "--from", str(self.p.tap), "--out", str(self.home / "new"))
        code, out, err = self.main(*argv)
        self.assertEqual(code, 0)
        self.assertIn("1 planner, 0 sorter, 0 neither", out)
        self.assertIn("no sorter request", err)
        self.assertTrue((self.home / "new" / "planner-smallest.json").is_file())
        capture.write_text(json.dumps({"path": "p", "status": 200, "request": saying("by Someone"),
                                       "response": "r"}))
        code, out, err = self.main(*argv)
        self.assertEqual(code, 1)
        self.assertIn("name of this", err)

    def test_the_fixtures_command_says_what_was_left_out_and_why(self):
        self.p.tap.mkdir()
        self.p.prompts.mkdir()
        (self.p.prompts / "agent_notebook.md").write_text(PLANNER)
        (self.p.prompts / "sift_sorter.md").write_text(SORTER)
        unclear = planner(turn("done", blocks=["b"]))
        argv = ("fixtures", "--from", str(self.p.tap), "--out", str(self.home / "new"))
        for number, body in enumerate((unclear, unclear, saying("news@shop.exam"), planner())):
            (self.p.tap / "{}.json".format(number)).write_text(
                json.dumps({"path": "p", "status": 200, "request": body, "response": "r"}))
            if number == 1:
                code, _, err = self.main(*argv)
                self.assertEqual(code, 1)
                self.assertIn("none of the 2 planner requests", err)
                self.assertNotIn("Traceback", err)
                self.assertFalse((self.home / "new").exists())
        code, out, _ = self.main(*argv)
        self.assertEqual(code, 0)
        self.assertRegex(out, "(?m)^1 of them left out: .*e-mail address")
        self.assertRegex(out, "(?m)^2 of them left out: .*kind of planner turn")


class CommittedTest(unittest.TestCase):
    def test_committed_fixtures_are_clean(self):
        files = sorted(precheck.FIXTURES.glob("*.json"))
        self.assertEqual(len(files), FIXTURES_EXPECTED)
        for path in files:
            text = path.read_text(encoding="utf-8")
            fixture = json.loads(text)
            self.assertEqual(set(fixture), {"name", "kind", "prompt_sha256", "request"}, path)
            self.assertEqual(fixture["name"], path.stem)
            self.assertIn(fixture["kind"], ("planner", "sorter"), path)
            self.assertEqual(fixture["request"]["model"], "MODEL", path)
            self.assertNotIn("/home/", text, path)
            self.assertNotIn("/Users/", text, path)
            self.assertEqual(unclean(fixture), [], path)


if __name__ == "__main__":
    unittest.main()
