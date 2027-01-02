"""What the daemon accepts as a reply. Each row is named after the daemon behaviour it mirrors."""
from __future__ import annotations

import json
import unittest

from kbench.replies import read

CALL = {"step": 1, "tool": "mail", "method": "mail.search", "parameters": {"query": "x"}, "returns": "hits",
        "done_when": "found", "classification": "Public"}
STEP = {"id": 1, "purpose": "p", "tool": "mail", "done_when": "d"}
TICK = {"step": 1, "note": "n", "findings": [{"text": "t", "source": "s"}], "summary": "s"}
ANSWER = {"body": "b"}
# The reply of campaign 20270101T011315 that was sent twice and ended its task, cut short: a `]` after the tick.
WHOLE = json.dumps({"tick": TICK, "steps": [STEP], "call": CALL})
STRAY = WHOLE.replace('}, "steps"', '}], "steps"', 1)


def but(base, *without, **changes):
    return {key: value for key, value in dict(base, **changes).items() if key not in without}


class Case(unittest.TestCase):
    def accepted(self, kind, rows):
        for name, reply, note in rows:
            text = reply if isinstance(reply, str) else json.dumps(reply)
            with self.subTest(name):
                problem, said = read(kind, text)
                self.assertIsNone(problem)
                self.assertEqual(bool(said), bool(note), said)
                self.assertIn(note, said)

    def refused(self, kind, rows):
        for name, reply, why in rows:
            text = reply if isinstance(reply, str) else json.dumps(reply)
            with self.subTest(name):
                problem, _ = read(kind, text)
                self.assertIn(why, problem or "accepted")


class PlannerTest(Case):
    def test_accepted(self):
        fenced = "```json\n" + json.dumps({"answer": ANSWER}, indent=1) + "\n```"
        lifted = dict(CALL, steps=[STEP], tick=TICK)
        inside = "found inside other text"
        self.accepted("planner", [
            ("strict bare json", {"answer": ANSWER}, ""),
            ("space around bare json", " \n" + json.dumps({"answer": ANSWER}) + "\n", ""),
            ("a fenced reply parses", fenced, inside),
            ("a preamble and trailing text are skipped", "Sure! " + json.dumps({"answer": ANSWER}) + " Done {.", inside),
            ("a think block is skipped", "<think>x</think>" + json.dumps({"answer": ANSWER}), inside),
            ("a typed value inside a list is found", json.dumps([{"answer": ANSWER}]), inside),
            ("a call with steps and tick", {"tick": TICK, "steps": [STEP], "call": CALL}, ""),
            ("infeasible", {"infeasible": {"reason": "r"}}, ""),
            ("null is an absent option", {"call": None, "tick": None, "steps": None, "answer": ANSWER}, ""),
            ("a call without its wrapper is lifted", lifted, "without its `call` wrapper"),
            ("a fenced call without its wrapper is lifted", "```\n" + json.dumps(lifted) + "\n```", inside),
            ("a call may invoke a skill", {"call": but(
                CALL, "tool", "method", "parameters",
                invoke_skill={"name": "s", "args": {"a": "b"}, "params": [1]})}, ""),
            ("a call may raise the floor", {"call": dict(CALL, floor_request="Secret")}, ""),
            ("a sift call may raise the floor", {"call": dict(CALL, tool="sift", floor_request="Secret")}, ""),
            ("keys echoed from the render are ignored",
             {"tick": dict(TICK, findings=[{"text": "t", "source": "s", "step": 1}]),
              "steps": [dict(STEP, status="done", note=3)], "call": CALL}, ""),
            ("a tick may leave out its findings", {"tick": but(TICK, "findings"), "answer": ANSWER}, ""),
            ("a tick needs no summary", {"tick": but(TICK, "summary"), "answer": ANSWER}, ""),
            ("an insight beside the answer is moved into it", {"answer": ANSWER, "l1_insight": "i"}, "`l1_insight`"),
            ("an answer that says null has no insight", {"answer": dict(ANSWER, l1_insight=None), "l1_insight": "i"},
             "`l1_insight`"),
            ("one closing bracket too many is dropped", STRAY, "one closing bracket too many"),
            ("in a fence too", "```json\n" + STRAY + "\n```", "one closing bracket too many"),
            ("a bracket in a string is not the stray one", STRAY.replace('"n"', '"a ] } \\"]\\" c"', 1),
             "one closing bracket too many"),
            ("text that is not ASCII before the bracket", STRAY.replace('"n"', '"Müller – fällig"', 1),
             "one closing bracket too many"),
            ("a refusal rides on the answer, other keys and all",
             {"answer": dict(ANSWER, refused={"principle": 3, "reason": "r", "more": 1})}, ""),
            ("a malformed skill drops the skill, not the answer",
             {"answer": dict(ANSWER, l3_skill="odd", python_skill=[1], l1_insight="i", data_ceiling="Personal")}, ""),
            ("an answer may name a table",
             {"answer": dict(ANSWER, table={"scrapbook": ["sb:1:2"], "columns": ["a"], "limit": 5,
                                            "order_by": {"column": "a", "desc": True}})}, ""),
        ])

    def test_refused(self):
        one = "exactly one of"
        self.refused("planner", [
            ("no brace at all", "Sure! Here is the plan", "not JSON"),
            ("the first brace wins", "shape {tool, method}: " + json.dumps({"answer": ANSWER}), "not JSON"),
            ("broken json is not repaired", '{"answer": {"body": "b",}}', "not JSON"),
            ("not a json number", '{"call": NaN, "answer": {"body": "b"}}', "not JSON"),
            ("a value that is no object", "[1]", "not an object"),
            ("no call answer or infeasible", {}, one),
            ("only a tick", {"tick": TICK}, one),
            ("a call and an answer", {"call": CALL, "answer": ANSWER}, one),
            ("an unknown key", {"foo": 1}, "unknown key 'foo'"),
            ("an unknown key beside a good answer", {"answer": ANSWER, "plan": []}, "unknown key 'plan'"),
            ("a tick without its note and summary", {"tick": {"step": 1}, "answer": ANSWER}, "tick lacks `note`"),
            ("a tick whose summary is null", {"tick": dict(TICK, summary=None), "answer": ANSWER}, "tick.summary"),
            ("a call that lacks a required field", {"call": but(CALL, "returns")}, "call lacks `returns`"),
            ("a call with an unknown field", {"call": dict(CALL, why="x")}, "unknown key 'why' in call"),
            ("a data class that does not exist", {"call": dict(CALL, classification="public")}, "call.classification"),
            ("a step number that is text", {"call": dict(CALL, step="1")}, "call.step"),
            ("a step number that is true", {"call": dict(CALL, step=True)}, "call.step"),
            ("null for a field that is no option", {"call": dict(CALL, tool=None)}, "call.tool"),
            ("a call names a tool or a skill", {"call": but(CALL, "parameters")}, "`tool`, `method` and `parameters`"),
            ("not a tool and a skill", {"call": dict(CALL, invoke_skill={"name": "s"})}, "`invoke_skill`"),
            ("an invoke's unknown key", {"call": but(CALL, "tool", "method", "parameters",
                                                     invoke_skill={"name": "s", "x": 1})}, "unknown key 'x'"),
            ("an answer with an insight of its own", {"answer": dict(ANSWER, l1_insight="i"), "l1_insight": "j"},
             "unknown key 'l1_insight'"),
            ("only an answer carries an insight", {"call": CALL, "l1_insight": "i"}, "unknown key 'l1_insight'"),
            ("a moved insight is checked", {"answer": ANSWER, "l1_insight": 5}, "answer.l1_insight is not text"),
            ("two closing brackets too many", STRAY.replace("}],", "}]],", 1), "not JSON"),
            ("a closing bracket is missing", WHOLE.replace('"s"}]', '"s"]', 1), "not JSON"),
            ("a list in `parameters` lost its opening bracket",
             WHOLE.replace('{"query": "x"}', '{"ids": "7"], "limit": 5}', 1), "not JSON"),
            ("a brace too many at the end of a list",
             '{"steps": [' + json.dumps(STEP) + '}], "infeasible": {"reason": "r"}}', "not JSON"),
            ("a call without its wrapper is not read past a bracket: its `parameters` may have lost a `[`",
             json.dumps(CALL).replace('{"query": "x"}', '"7"]', 1), "not JSON"),
            ("nor when its `parameters` are an object", json.dumps(CALL).replace('"x"}', '"x"}]', 1), "not JSON"),
            ("the end would be lost", '{"answer": {"body": "b"}]}, "tick": ' + json.dumps(TICK) + "}", "not JSON"),
            ("a repeated key beside a moved insight",
             '{"answer": {"body": "b", "data_ceiling": "Secret", "data_ceiling": "Public"}, "l1_insight": "x"}', "twice"),
            ("a repeated key in a call without its wrapper",
             json.dumps(CALL).replace("{", '{"classification": "Secret", ', 1), "twice"),
            ("a repeated key deep in such a call",
             json.dumps(CALL).replace('{"query": "x"}', '{"a": [{"b": 1, "b": 2}]}', 1), "twice"),
            ("returns that forges the sift reads marker", {"call": dict(CALL, returns=" sift reads: 3")}, "sift reads:"),
            ("a step id listed twice", {"steps": [STEP, STEP], "call": CALL}, "listed twice"),
            ("steps that are no list", {"steps": STEP, "answer": ANSWER}, "steps"),
            ("a bare call that is still wrong", but(CALL, "done_when"), "call lacks `done_when`"),
            ("a tool without a method is not lifted", but(CALL, "method"), "unknown key"),
            ("an answer's table with an unknown key",
             {"answer": dict(ANSWER, table={"scrapbook": "sb:1:2", "rows": []})}, "unknown key 'rows'"),
            ("a key given twice", '{"answer": {"body": "a"}, "answer": {"body": "b"}}', "twice"),
        ])


class SorterTest(Case):
    def test_accepted(self):
        inside = "found inside other text"
        self.accepted("sorter", [
            ("no is no", {"keep": False}, ""),
            ("no is no whatever the fields", {"keep": False, "fields": [1]}, ""),
            ("yes with fields", {"keep": True, "fields": {"a": 1}}, ""),
            ("yes with fields absent", {"keep": True}, ""),
            ("yes with fields null", {"keep": True, "fields": None}, ""),
            ("an unknown key is no matter", {"keep": False, "why": "x"}, ""),
            ("a fenced reply is read", '```json\n{"keep": false}\n```', inside),
            ("a think block is skipped", '<think>x</think>{"keep": false}', inside),
        ])

    def test_undecided_is_refused(self):
        self.refused("sorter", [
            ("prose", "yes", "not JSON"),
            ("no keep", {}, "`keep`"),
            ("keep as text", {"keep": "true"}, "`keep`"),
            ("yes with fields of another type", {"keep": True, "fields": [1]}, "`fields`"),
            ("a list is whole, so nothing is looked for in it", [{"keep": False}], "not an object"),
        ])


if __name__ == "__main__":
    unittest.main()
