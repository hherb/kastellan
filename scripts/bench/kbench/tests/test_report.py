from __future__ import annotations

import hashlib
import json
import shutil
import tempfile
import unittest
from dataclasses import asdict
from pathlib import Path

from kbench import report, score
from kbench.families import Key, Question, Value

NAMES = {"amount": "1,284.37", "date": "14 December 2026", "id": "QX7-KLM", "name": "Marlow Pty Ltd"}
KEY = Key(required=(Value("amount", 128437), Value("name", "Marlow Pty Ltd")),
          decoys=(Value("id", "QX7-KLM"), Value("date", "2026-12-14")), items=())
WORLD = "s1-20261222-m50-g1"


class ReportTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.world = Path(tmp.name) / "worlds" / WORLD
        self.world.mkdir(parents=True)
        self.dir = Path(tmp.name) / "20261222T010203-quick-s1"
        (self.dir / "answers").mkdir(parents=True)
        questions = [Question("mail.q{}".format(n), "mail", "mail.secretfamily", "dev", True,
                              "What of the Zanzibar matter?", KEY, ("m1",)) for n in (1, 2, 3)]
        (self.world / "questions.json").write_text(json.dumps([asdict(q) for q in questions]))
        self.run = {
            "run_id": self.dir.name, "world_key": WORLD, "world_dir": str(self.world), "marker_at_start": WORLD,
            "size": "quick", "split": "dev", "demanded": {"mail": 3}, "questions": [q.id for q in questions],
            "model": "m", "settings": {}, "live_mode": "stop-live", "live_was_active": True,
            "commit": "abc", "dirty": False}
        self.pin_questions()
        self.answer(1, "Marlow Pty Ltd, AUD 1,284.37")
        self.answer(2, "It is QX7-KLM, 14 December 2026.")
        self.answer(3, "1,284.37", state="timed_out")

    def write_run(self, **changes):
        self.run.update(changes)
        (self.dir / "run.json").write_text(json.dumps(self.run))

    def pin_questions(self):
        digest = hashlib.sha256((self.world / "questions.json").read_bytes()).hexdigest()
        self.write_run(questions_sha256=digest)

    def answer(self, number, text, **changes):
        ident = "mail.q{}".format(number)
        record = {"question_id": ident, "task_id": number, "state": "completed", "answer": text, "exit_code": 0,
                  "seconds": 12.5, "planner_calls": 3, "dispatch_calls": 2, "tool_calls": {"mail.search": 2},
                  "marker": WORLD}
        (self.dir / "answers" / (ident + ".json")).write_text(json.dumps(dict(record, **changes)))

    def reasons(self):
        made, reasons = report.report(self.dir)
        self.assertEqual(made["valid"], not reasons)
        self.assertEqual("not valid" in report.markdown(made), bool(reasons))
        return " / ".join(reasons)

    def test_points_and_counts_per_skill(self):
        made, reasons = report.report(self.dir)
        self.assertEqual(reasons, [])
        self.assertEqual([(q["verdict"], q["points"]) for q in made["questions"]],
                         [("right", 1.0), ("wrong", -0.5), ("failed", 0.0)])
        self.assertEqual(made["skills"]["mail"], {
            "demanded": 3, "scored": 3, "mean_points": 0.167, "interval": [-0.5, 1.0],
            "verdicts": {"right": 1, "partial": 0, "incomplete": 0, "failed": 1, "wrong": 1}})
        first = made["questions"][0]
        self.assertEqual([first[n] for n in ("seconds", "planner_calls", "dispatch_calls", "tool_calls")],
                         [12.5, 3, 2, {"mail.search": 2}])
        text = report.markdown(made)
        self.assertIn("| mail.q1 | right | 1.0 | completed | 12.5 | 3 | - | 2 | mail.search 2 | - |", text)
        self.assertIn(report.FEW, text)

    def test_planner_calls_are_named_so_and_read_from_an_old_record_too(self):
        path = self.dir / "answers" / "mail.q1.json"
        record = json.loads(path.read_text())
        record["llm_calls"] = record.pop("planner_calls")
        path.write_text(json.dumps(record))
        made, _ = report.report(self.dir)
        self.assertEqual([line["planner_calls"] for line in made["questions"]], [3, 3, 3])
        self.assertNotIn("llm_calls", json.dumps(made))
        self.assertIn("| planner calls |", report.markdown(made))
        self.assertNotIn("model calls", report.markdown(made))

    def test_a_record_that_does_not_say_what_its_task_used_is_given_it_from_the_rows_the_run_kept(self):
        """Runs from before 2026-12-24 have no `usage` in a record; their audit rows hold it all the same."""
        (self.dir / "audit").mkdir()
        rows = [{"id": 1, "actor": "tool:web-fetch", "action": "web.fetch", "payload": {"result": {"status": 404}}},
                {"id": 2, "actor": "scheduler", "action": "sift.finished", "payload": {"sorter_calls": 4}}]
        (self.dir / "audit" / "mail.q1.jsonl").write_text(
            "".join(json.dumps(row) + "\n" for row in rows) + '{"id": 3, "half a li')
        self.answer(2, "x", usage={"sorter_calls": 9, "not_found": {}})
        used = [line["usage"] for line in report.report(self.dir)[0]["questions"]]
        self.assertEqual((used[0]["not_found"], used[0]["sorter_calls"]), ({"web.fetch": 1}, 4))
        self.assertEqual(used[1], {"sorter_calls": 9, "not_found": {}})  # what the record says stands
        self.assertIsNone(used[2])  # no rows were kept: nothing is known, which is not "nothing was used"

    def test_missing_record_makes_the_report_invalid(self):
        (self.dir / "answers" / "mail.q2.json").unlink()
        self.assertEqual(self.reasons(), "mail.q2 has no record")

    def test_all_failed_makes_the_report_invalid(self):
        for number in (1, 2, 3):
            self.answer(number, "1,284.37", state="parked")
        self.assertIn("no task reached", self.reasons())

    def test_a_skill_without_a_scored_question_makes_the_report_invalid(self):
        self.write_run(demanded={"mail": 3, "calendar": 2})
        self.assertIn("calendar has no scored question", self.reasons())

    def test_marker_mismatch_makes_the_report_invalid(self):
        self.write_run(marker_at_start="s2-x")
        self.assertIn("s2-x", self.reasons())
        self.write_run(marker_at_start=WORLD)
        self.answer(2, "x", marker="s3-x")
        self.assertIn("s3-x", self.reasons())
        self.answer(2, "x", marker=None)
        self.assertIn("None", self.reasons())

    def test_a_world_that_is_gone_or_lacks_a_question_makes_the_report_invalid(self):
        (self.world / "questions.json").write_text("[]")
        self.assertIn("no scored question", self.reasons())
        shutil.rmtree(str(self.world))
        self.assertIn("cannot be read", self.reasons())

    def test_questions_other_than_those_asked_make_the_report_invalid(self):
        self.assertEqual(self.reasons(), "")
        text = (self.world / "questions.json").read_text()
        (self.world / "questions.json").write_text(text.replace("128437", "128438"))
        self.assertRegex(self.reasons(), "questions.json is not the one the run was asked from")

    def test_a_run_that_does_not_say_which_keys_it_had_gets_a_notice(self):
        self.assertNotIn(report.UNPINNED, report.report(self.dir)[0]["notices"])
        del self.run["questions_sha256"]
        self.write_run()
        self.assertEqual(self.reasons(), "")
        self.assertIn(report.UNPINNED, report.markdown(report.report(self.dir)[0]))

    def test_that_there_is_none_needs_a_tool_call(self):
        none = Question("mail.q1", "mail", "mail.q1", "dev", True, "?", Key((), KEY.decoys, (), ("AA9-AAA",)), ())
        (self.world / "questions.json").write_text(json.dumps([asdict(none)]))
        self.write_run(questions=["mail.q1"])
        self.pin_questions()
        for calls, wanted in (({}, "incomplete"), ({"mail.search": 1}, "right")):
            self.answer(1, "There is none.", tool_calls=calls)
            self.assertEqual(report.report(self.dir)[0]["questions"][0]["verdict"], wanted)

    def test_that_there_is_none_on_the_web_needs_a_web_call_that_went_through(self):
        """The report is valid, since another web question reached the web; this one's answer is still no look."""
        some = Question("web.q1", "web", "web.q1", "dev", True, "?", KEY, ())
        none = Question("web.q2", "web", "web.q2", "dev", True, "?", Key((), KEY.decoys, (), ("AA9-AAA",)), ())
        (self.world / "questions.json").write_text(json.dumps([asdict(some), asdict(none)]))
        self.write_run(questions=["web.q1", "web.q2"], skills=["web"], demanded={"web": 2})
        self.pin_questions()

        def answer(ident, text, calls, failed):
            record = {"question_id": ident, "task_id": 1, "state": "completed", "answer": text, "exit_code": 0,
                      "seconds": 1.0, "planner_calls": 2, "dispatch_calls": 1, "tool_calls": calls,
                      "failed_tool_calls": failed, "marker": WORLD}
            (self.dir / "answers" / (ident + ".json")).write_text(json.dumps(record))

        answer("web.q1", "Marlow Pty Ltd, AUD 1,284.37", {"web.fetch": 1}, {})
        for calls, failed, wanted in (({"mail.search": 3}, {}, "incomplete"),
                                      ({"web.fetch": 2}, {"web.fetch": 2}, "incomplete"),
                                      ({"mail.search": 3, "web.search": 1}, {}, "right"),
                                      ({"web.fetch": 2}, {"web.fetch": 1}, "right")):
            answer("web.q2", "There is none.", calls, failed)
            made, reasons = report.report(self.dir)
            self.assertEqual(reasons, [], (calls, failed))
            self.assertEqual([line["verdict"] for line in made["questions"]], ["right", wanted], (calls, failed))

    def with_web(self, calls, asked=("mail", "web"), failed=None):
        """The run with three web questions as well, each answered rightly after `calls`.

        `failed` gives, question by question, how many of those calls failed; None is a record from before
        that was counted."""
        mail = [q for q in json.loads((self.world / "questions.json").read_text()) if q["skill"] == "mail"]
        web = [dict(q, id="web.q{}".format(n), skill="web") for n, q in enumerate(mail, 1)]
        (self.world / "questions.json").write_text(json.dumps(mail + web))
        questions = [q["id"] for q in mail + web if q["skill"] in asked]
        self.write_run(questions=questions, skills=list(asked), demanded={skill: 3 for skill in asked})
        self.pin_questions()
        for number, called in enumerate(calls, 1):
            record = {"question_id": "web.q{}".format(number), "task_id": 10 + number, "state": "completed",
                      "answer": "Marlow Pty Ltd, AUD 1,284.37", "exit_code": 0, "seconds": 1.0, "planner_calls": 2,
                      "dispatch_calls": 1, "tool_calls": called, "marker": WORLD}
            if failed is not None:
                record["failed_tool_calls"] = failed[number - 1]
            (self.dir / "answers" / "web.q{}.json".format(number)).write_text(json.dumps(record))

    def test_web_calls_that_all_failed_do_not_show_that_the_tools_were_alive(self):
        """A dead web server: every call is made, recorded and failed. The answers say nothing of the web."""
        dead = score.DEAD.format("web", "web.")
        self.with_web([{"web.search": 1, "web.fetch": 1}] * 3, failed=[{"web.search": 1, "web.fetch": 1}] * 3)
        self.assertIn(dead, self.reasons())
        self.with_web([{"web.fetch": 2}, {}, {"mail.search": 1}], failed=[{"web.fetch": 2}, {}, {"mail.search": 1}])
        self.assertIn(dead, self.reasons())
        # One call that went through is enough, whatever else failed.
        self.with_web([{"web.search": 1, "web.fetch": 3}, {}, {}], failed=[{"web.search": 1, "web.fetch": 2}, {}, {}])
        self.assertEqual(self.reasons(), "")
        # A mail call that failed takes nothing from a web call that did not.
        self.with_web([{"web.fetch": 1, "mail.search": 1}, {}, {}], failed=[{"mail.search": 1}, {}, {}])
        self.assertEqual(self.reasons(), "")
        # A record from before failures were counted: every call counts, as it did.
        self.with_web([{"web.fetch": 1}, {}, {}])
        self.assertEqual(self.reasons(), "")
        self.with_web([{"web.fetch": 1}, {}, {}], failed=[None, None, None])
        self.assertEqual(self.reasons(), "")

    def test_there_is_a_row_for_each_skill_asked(self):
        self.with_web([{"web.search": 1, "web.fetch": 2}, {"web.research": 1}, {}])
        made, reasons = report.report(self.dir)
        self.assertEqual(reasons, [])
        self.assertEqual(list(made["skills"]), ["mail", "web"])
        self.assertEqual(made["skills"]["web"], {"demanded": 3, "scored": 3, "mean_points": 1.0,
                                                 "interval": [1.0, 1.0], "verdicts": {
            "right": 3, "partial": 0, "incomplete": 0, "failed": 0, "wrong": 0}})
        self.assertEqual([line["skill"] for line in made["questions"]], ["mail"] * 3 + ["web"] * 3)
        self.assertRegex(report.markdown(made), r"\| web \| 3 \| 3 \| 3 \| 0 \| 0 \| 0 \| 0 \| 1\.0 \|")

    def test_web_questions_answered_without_one_call_to_a_web_tool_make_the_report_invalid(self):
        """The tools were advertised and dead, or never there: the answers say nothing about the web."""
        for calls in ([{}, {}, {}], [{"mail.search": 4}, {}, {"mail.get": 1}], [None, {}, {}],
                      [{"web.fetch": 0}, {}, {}]):
            self.with_web(calls)
            self.assertIn(score.DEAD.format("web", "web."), self.reasons())
        for tool in ("web.fetch", "web.search", "web.research", "web.search_batch"):
            self.with_web([{}, {tool: 1}, {}])
            self.assertEqual(self.reasons(), "", tool)

    def test_a_call_to_a_web_tool_for_a_mail_question_shows_the_web_alive(self):
        """The tool answered, whichever question it was called for; the web questions are then scored on
        their answers (`test_report_rules` has the rule both ways)."""
        self.with_web([{}, {}, {}])
        self.assertIn(score.DEAD.format("web", "web."), self.reasons())
        self.answer(1, "Marlow Pty Ltd, AUD 1,284.37", tool_calls={"web.fetch": 3})
        self.assertEqual(self.reasons(), "")

    def test_a_run_of_the_mail_skill_alone_needs_no_web_call_and_has_no_web_row(self):
        self.with_web([], asked=("mail",))
        made, reasons = report.report(self.dir)
        self.assertEqual((reasons, list(made["skills"])), ([], ["mail"]))
        self.assertNotIn("| web |", report.markdown(made))

    def test_a_run_of_the_web_skill_alone_has_no_mail_row(self):
        self.with_web([{"web.fetch": 1}, {}, {}], asked=("web",))
        made, reasons = report.report(self.dir)
        self.assertEqual((reasons, list(made["skills"])), ([], ["web"]))

    def test_a_directory_without_a_run_is_refused(self):
        with self.assertRaises(report.NoRun):
            report.report(self.world)

    def test_beside_live_is_stated_in_the_markdown(self):
        self.assertNotIn(report.BESIDE_LIVE, report.markdown(report.report(self.dir)[0]))
        self.write_run(live_mode="beside-live")
        self.assertIn(report.BESIDE_LIVE, report.markdown(report.report(self.dir)[0]))

    def test_beside_a_live_core_that_did_not_run_the_notice_is_left_out(self):
        for active, stated in ((False, False), (None, True)):
            self.write_run(live_mode="beside-live", live_was_active=active)
            self.assertEqual(report.BESIDE_LIVE in report.markdown(report.report(self.dir)[0]), stated)

    def test_a_development_seed_is_stated_in_both_reports(self):
        for key, stated in ((WORLD, True), ("s900001-20261222-m50-g1", True), ("s4711-20261222-m50-g1", False),
                            ("a world named otherwise", False)):
            self.write_run(world_key=key)
            made = report.report(self.dir)[0]
            self.assertEqual(report.DEVELOPMENT_SEED in made["notices"], stated, key)
            self.assertEqual(report.DEVELOPMENT_SEED in report.markdown(made), stated, key)

    def test_a_run_through_the_tap_says_so_in_both_reports(self):
        for tapped in (None, False, True):
            self.write_run(tap=tapped)
            made = report.report(self.dir)[0]
            self.assertEqual(report.TAPPED in made["notices"], tapped is True)
            self.assertEqual(report.TAPPED in report.markdown(made), tapped is True)

    def test_report_never_contains_an_answer_key(self):
        def no_key_in_the_files():
            report.save(self.dir, report.report(self.dir)[0])
            for name in ("report.json", "report.md"):
                text = (self.dir / name).read_text()
                for value in KEY.required + KEY.decoys:
                    self.assertFalse(score.states(text, value), (name, value.kind))
                for word in list(NAMES.values()) + ["128437", "2026-12-14", "secretfamily", "Zanzibar"]:
                    self.assertNotIn(word, text)

        no_key_in_the_files()  # right, wrong and failed
        (self.dir / "answers" / "mail.q1.json").unlink()
        self.answer(2, "I do not know")  # incomplete
        no_key_in_the_files()


if __name__ == "__main__":
    unittest.main()
