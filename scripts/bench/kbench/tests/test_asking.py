"""Asking one question and waiting for the daemon to be done with it, against fakes."""
from __future__ import annotations

import json
import os
import signal
from subprocess import TimeoutExpired

from kbench import asking, score
from kbench.asking import RunError, ask_one

from .runs import Case, Q

class AskTest(Case):
    def test_a_completed_ask_is_recorded_with_its_numbers(self):
        self.audit("mail.search", "tool:mail")  # an earlier question's
        self.assertEqual(self.ask(self.fake_ask()), {
            "question_id": Q.id, "task_id": 7, "state": "completed", "answer": "AUD 1,284.37\n", "exit_code": 0,
            "seconds": 0.0, "planner_calls": 3, "dispatch_calls": 1, "tool_calls": {"mail.search": 1},
            "failed_tool_calls": {}, "l1_rendered": 0,
            "usage": {"sorter_calls": 0, "sifts": 0, "sift_items": 0, "sift_looked_at": 0,
                      "failed_planner_calls": 0, "not_found": {}}})
        self.assertEqual(self.children[0].text, Q.text)
        rows = [json.loads(line) for line in (self.tmp / "rows" / "mail.one.jsonl").read_text().splitlines()]
        self.assertEqual([row["id"] for row in rows], [2, 3, 4, 5])
        self.assertEqual(self.cli_calls, [])

    def test_the_state_is_the_one_the_task_was_finalized_with(self):
        self.assertEqual(self.ask(self.fake_ask(finalize="blocked", exit_code=1))["state"], "blocked")

    def test_a_parked_task_is_cancelled_and_recorded(self):
        rec = self.ask(self.fake_ask(exit_code=0, stdout="", finalize=None))
        self.assertEqual(rec["state"], "parked")
        self.assertIsNone(rec["planner_calls"])
        self.assertIn(["tasks", "cancel", "7"], self.cli_calls)
        self.assertGreaterEqual(self.clock.time, 60)

    def test_a_cancel_that_hangs_does_not_lose_the_record(self):
        def call(argv, **kwargs):
            raise TimeoutExpired(argv, kwargs["timeout"])

        self.ctx = self.context(call)
        self.assertEqual(self.ask(self.fake_ask(finalize=None))["state"], "parked")
        self.assertIn("TimeoutExpired", self.said[0])

    def test_an_ask_past_the_limit_is_interrupted_then_recorded_as_failed(self):
        rec = self.ask(self.fake_ask(ends=False, finalize=None))
        self.assertEqual(self.children[0].signals, [signal.SIGINT, signal.SIGKILL])
        self.assertEqual(rec["state"], "timed_out")
        self.assertGreaterEqual(rec["seconds"], 20 * 60 + 30)
        self.assertEqual(score.verdict("AUD 1,284.37", Q.key, rec["state"]), "failed")
        self.assertEqual(self.cli_calls, [["tasks", "cancel", "7"]])

    def test_an_ask_that_heeds_the_interrupt_is_not_killed_and_still_timed_out(self):
        rec = self.ask(self.fake_ask(ends=False, dies_of=signal.SIGINT, finalize="cancelled"))
        self.assertEqual(self.children[0].signals, [signal.SIGINT])
        self.assertEqual((rec["state"], rec["exit_code"]), ("timed_out", 130))

    def test_an_interrupt_ends_the_ask_before_it_goes_on(self):
        for dies_of, signals in ((signal.SIGINT, [signal.SIGINT]), (None, [signal.SIGINT, signal.SIGKILL])):
            self.clock.time = 0
            armed = []

            def once(child):
                if self.clock.time > 5 and not armed:
                    armed.append(1)
                    raise KeyboardInterrupt

            with self.assertRaises(KeyboardInterrupt):
                self.ask(self.fake_ask(ends=False, dies_of=dies_of, on_poll=once))
            self.assertEqual(self.children[-1].signals, signals)
            self.assertLess(self.clock.time, 60)
        self.assertEqual(os.listdir(str(self.tmp / "rows")), [])

    def test_an_ask_that_submits_nothing_stops_the_run(self):
        with self.assertRaisesRegex(RunError, "db connect failed"):
            self.ask(self.fake_ask(exit_code=1, stderr="ask: db connect failed: x\n", finalize=None))

    def test_an_ask_that_failed_while_its_task_never_ended_is_no_result(self):
        """The CLI ends with 0 when it leaves a parked task: any other status means that it lost it."""
        with self.assertRaisesRegex(RunError, "mail.one.*lost track.*exit status 1"):
            self.ask(self.fake_ask(exit_code=1, stdout="", finalize=None))
        self.assertIn(["tasks", "cancel", "7"], self.cli_calls)  # it must not go on beside the next one
        self.assertEqual(os.listdir(str(self.tmp / "rows")), [])

    def test_a_completed_task_whose_ask_lost_the_answer_is_no_result(self):
        with self.assertRaisesRegex(RunError, "mail.one.*exit status 1"):
            self.ask(self.fake_ask(exit_code=1, stdout=""))

    def test_the_end_of_a_cancelled_task_is_waited_for(self):
        """Parked or timed out: rows it still writes are its own, not the next question's."""
        for ends, state in ((True, "parked"), (False, "timed_out")):
            cancelled = []

            def sleep(seconds):
                self.clock.sleep(seconds)
                if cancelled and self.clock.time > cancelled[0] + 5:
                    self.audit("mail.search", "tool:mail")
                    self.finalize(cancelled.pop() and len(self.children) + 6, "cancelled")

            self.on_cancel = lambda task_id: cancelled.append(self.clock.time)
            rec = ask_one(Q, self.ctx, self.fake_ask(ends=ends, finalize=None), self.clock.now, sleep)
            self.assertEqual((rec["state"], rec["planner_calls"]), (state, 3))
            self.assertEqual(rec["tool_calls"], {"mail.search": 2 if ends else 1})
            self.assertIn("task.finalize", (self.tmp / "rows" / "mail.one.jsonl").read_text())


    def test_a_task_whose_end_is_seen_late_keeps_the_state_it_ended_with(self):
        """Parked means that no end came until the task was cancelled. An end that was only late to show is the task's own."""
        for ended, verdict in (("completed", "right"), ("failed", "failed")):
            late, task = [], len(self.children) + 7

            def sleep(seconds):
                self.clock.sleep(seconds)
                if late and self.clock.time > late[0] + 5:
                    late.pop()
                    self.finalize(task, ended)

            self.on_cancel = lambda task_id: late.append(self.clock.time)
            rec = ask_one(Q, self.ctx, self.fake_ask(finalize=None), self.clock.now, sleep)
            self.assertEqual((rec["task_id"], rec["state"], rec["planner_calls"]), (task, ended, 3))
            self.assertEqual(score.verdict(rec["answer"], Q.key, rec["state"]), verdict)
            self.assertIn(["tasks", "cancel", str(task)], self.cli_calls)


class SettledTest(Case):
    """Whether any task can still write to L1."""

    def settled(self, sleep=None):
        return asking.settled(self.ctx, self.clock.now, sleep or self.clock.sleep)

    def plan(self, **changes):
        self.audit("plan.formulate", "agent", **dict({"task_id": 7, "plan_count": 1, "l1_insight": "i"}, **changes))

    def test_with_no_task_or_no_insight_there_is_nothing_to_wait_for(self):
        self.assertTrue(self.settled())
        self.audit("task.running", task_id=7)
        self.plan(l1_insight=None)
        self.finalize(7, "completed")
        self.assertTrue(self.settled())
        self.assertEqual((self.clock.time, self.cli_calls), (0, []))

    def test_a_task_that_did_not_complete_stores_no_insight(self):
        self.audit("task.running", task_id=7)
        self.plan()
        self.finalize(7, "failed")
        self.assertTrue(self.settled())

    def test_an_insight_is_waited_for_however_slow(self):
        for number, action in ((7, "l1.promoted"), (8, "l1.injection_blocked")):
            self.audit("task.running", task_id=number)
            self.plan(task_id=number)
            self.finalize(number, "completed")
            began = self.clock.time

            def sleep(seconds):
                self.clock.sleep(seconds)
                if self.clock.time > began + 40 and self.last != number:
                    self.last = number
                    self.audit(action, task_id=number)

            self.last = None
            self.assertTrue(self.settled(sleep))
            self.assertGreater(self.clock.time, began + 40)

    def test_an_insight_refused_without_a_row_is_settled_when_the_daemon_removes_the_tasks_directory(self):
        self.audit("task.running", task_id=7)
        self.plan()
        self.finalize(7, "completed")
        (self.p.artifacts / "7").mkdir()

        def sleep(seconds):
            self.clock.sleep(seconds)
            if self.clock.time > 20 and (self.p.artifacts / "7").exists():
                (self.p.artifacts / "7").rmdir()

        self.assertTrue(self.settled(sleep))
        self.assertGreater(self.clock.time, 20)

    def test_what_proves_nothing_is_not_taken_for_the_end(self):
        cases = {
            "insight, no row": {},
            "a plan row cut short, so without the key": {"l1_insight": None, "cut": True},
            "an earlier plan's row": {"l1_insight": None, "plan_count": 0},
        }
        for number, (name, changes) in enumerate(cases.items(), 7):
            self.audit("task.running", task_id=number)
            row = dict({"task_id": number, "plan_count": 1, "l1_insight": "i"}, **changes)
            if row.pop("cut", False):
                del row["l1_insight"]
            self.audit("plan.formulate", "agent", **row)
            self.finalize(number, "completed")
            self.audit("l1.promoted", task_id=number - 1)
            before = self.clock.time
            self.assertFalse(self.settled(), name)  # and no directory was ever seen
            self.assertLess(self.clock.time - before, 200)

    def test_a_directory_that_holds_a_file_stays_and_proves_nothing(self):
        self.audit("task.running", task_id=7)
        self.plan()
        self.finalize(7, "completed")
        (self.p.artifacts / "7").mkdir()
        self.assertFalse(self.settled())

    def test_the_directory_is_noticed_while_the_ask_runs(self):
        def on_poll(child):
            place = self.p.artifacts / "7"
            if self.clock.time < 3:
                place.mkdir(exist_ok=True)
            elif child.returncode is None:
                place.rmdir()
                child.returncode = 0
                self.plan()
                self.finalize(7, "completed")

        self.ask_with(self.fake_ask(ends=False, finalize=None, on_poll=on_poll))
        self.assertTrue(self.settled())

    def ask_with(self, fake):
        return ask_one(Q, self.ctx, fake, self.clock.now, self.clock.sleep)

    def test_a_task_still_running_from_an_earlier_run_is_cancelled(self):
        self.audit("task.running", task_id=7)
        self.on_cancel = lambda task_id: self.finalize(task_id, "cancelled")
        self.assertTrue(self.settled())
        self.assertEqual(self.cli_calls, [["tasks", "cancel", "7"]])

    def test_a_task_cancelled_before_it_began_does_not_hide_the_one_before_it(self):
        self.audit("task.submitted", "cli", task_id=7, lane="fast")
        self.audit("task.running", task_id=7, lane="fast")
        self.plan()
        self.finalize(7, "completed")
        self.audit("task.submitted", "cli", task_id=8, lane="fast")
        self.finalize(8, "cancelled")
        self.assertFalse(self.settled())
        self.audit("l1.promoted", task_id=7)
        self.assertTrue(self.settled())

    def test_two_tasks_left_over_are_both_cancelled(self):
        self.audit("task.running", task_id=7, lane="fast")
        self.audit("task.submitted", "cli", task_id=8, lane="fast")
        self.on_cancel = lambda task_id: self.finalize(task_id, "cancelled")
        self.assertTrue(self.settled())
        self.assertEqual(self.cli_calls, [["tasks", "cancel", "7"], ["tasks", "cancel", "8"]])

    def test_a_task_begun_after_the_end_of_another_shows_that_the_other_is_over(self):
        """The daemon works on one task of a lane at a time, but on two lanes at once."""
        for number, (lane, wanted) in enumerate((("fast", True), ("long", False)), 1):
            first, second = 10 * number, 10 * number + 1
            self.audit("task.running", task_id=first, lane="fast")
            self.plan(task_id=first)
            self.finalize(first, "completed")
            self.audit("task.running", task_id=second, lane=lane)
            self.finalize(second, "failed")
            self.assertIs(self.settled(), wanted)

    def test_a_task_begun_while_another_was_suspended_shows_nothing_about_it(self):
        self.audit("task.running", task_id=7, lane="fast")
        self.audit("task.running", task_id=8, lane="fast")
        self.finalize(8, "failed")
        self.plan()
        self.finalize(7, "completed")
        self.assertFalse(self.settled())
