from __future__ import annotations

import json
import tempfile
import unittest
from pathlib import Path

from kbench.audit import failed_tool_calls, finalize_of, l1_rendered, max_id, rows_after, tool_calls, unsettled, usage


def row(number, action="x", actor="core", **payload):
    return {"id": number, "actor": actor, "action": action, "payload": payload, "ts": "t"}


class AuditTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.d = Path(tmp.name)
        self.write("2026-12-22", [row(1), row(2), row(3), row(4, "task.running", "scheduler", task_id=9)])
        self.write("2026-12-23", [
            row(5, "mail.search", "tool:mail"), row(6, "task.finalize", "scheduler", task_id=8, state="failed"),
            row(7, "task.finalize", "scheduler", task_id=9, state="completed")])

    def write(self, day, rows, end="\n"):
        path = self.d / "audit-{}.jsonl".format(day)
        path.write_text("\n".join(json.dumps(r, ensure_ascii=False) for r in rows) + end, encoding="utf-8")

    def test_rows_after_spans_the_midnight_roll(self):
        self.assertEqual([r["id"] for r in rows_after(self.d, 3)], [4, 5, 6, 7])
        self.assertEqual(max_id(self.d), 7)

    def test_nothing_yet(self):
        for state in (self.d / "none", self.d):
            self.assertEqual(rows_after(state, 7), [])
        self.assertEqual(max_id(self.d / "none"), 0)

    def test_finalize_is_found_in_the_next_days_file(self):
        self.assertEqual(finalize_of(rows_after(self.d, 0), 9)["state"], "completed")
        self.assertIsNone(finalize_of(rows_after(self.d, 0), 10))

    def test_tool_calls_counts_by_action_for_tool_actors_only(self):
        rows = [row(1, "mail.search", "tool:mail"), row(2, "mail.search", "tool:mail"),
                row(3, "web.fetch", "tool:web-fetch"), row(4, "mail.search", "cli"),
                row(5, "egress.allowed", "egress_proxy")]
        self.assertEqual(tool_calls(rows), {"mail.search": 2, "web.fetch": 1})

    def test_failed_tool_calls_counts_the_tool_rows_that_carry_an_error(self):
        """The daemon writes a tool's row for a call that failed too, with `err` in the place of `result`."""
        rows = [row(1, "web.fetch", "tool:web-fetch", err="connection refused", ms=3),
                row(2, "web.fetch", "tool:web-fetch", result={"status": 200}, ms=3),
                row(3, "web.search", "tool:web-search", err=""),
                row(4, "plan.formulate_failed", "agent", err="not a tool's row"),
                {"id": 5, "actor": "tool:mail", "action": "mail.search", "payload": None, "ts": "t"}]
        self.assertEqual(failed_tool_calls(rows), {"web.fetch": 1, "web.search": 1})
        self.assertEqual(tool_calls(rows), {"web.fetch": 2, "web.search": 1, "mail.search": 1})
        self.assertEqual(failed_tool_calls([]), {})

    def test_the_memory_a_question_was_planned_with_is_the_least_any_plan_was_given(self):
        def plan(number, **payload):
            return row(number, "plan.formulate", "agent", task_id=9, **payload)

        self.assertEqual(l1_rendered([plan(1, l1_count=8), plan(2, l1_count=8)]), 8)
        self.assertEqual(l1_rendered([plan(1, l1_count=8), plan(2, l1_count=7), plan(3, l1_count=9)]), 7)
        self.assertEqual(l1_rendered([plan(1, l1_count=0)]), 0)
        # No plan was made, or none of its rows says: a row that was too long lacks the key.
        self.assertIsNone(l1_rendered([]))
        self.assertIsNone(l1_rendered([row(1, "task.running", "scheduler", task_id=9, l1_count=8)]))
        self.assertIsNone(l1_rendered([plan(1), plan(2, l1_count=None), plan(3, l1_count="8"),
                                       plan(4, l1_count=True)]))
        self.assertEqual(l1_rendered([plan(1), plan(2, l1_count=8)]), 8)
        self.assertIsNone(l1_rendered([{"id": 1, "action": "plan.formulate", "payload": "cut"}]))

    def test_the_row_of_an_answer_that_code_wrote_says_nothing_about_the_memory(self):
        """When a task runs out of time the daemon may write the answer itself, from what was found. That
        answer gets a `plan.formulate` row too, with no model and no memory in it (`l1_count` 0). It is no
        plan a model was given a prompt for, so it must not make a question look asked without its memory."""
        def plan(number, **payload):
            return row(number, "plan.formulate", "agent", task_id=9, **payload)

        by_code = dict(l1_count=0, llm_model="code", llm_backend="code")
        self.assertEqual(l1_rendered([plan(1, l1_count=8, llm_model="m"), plan(2, **by_code)]), 8)
        self.assertEqual(l1_rendered([plan(1, **by_code), plan(2, l1_count=7, llm_model="m")]), 7)
        # Nothing but the code's own answer: no plan of a model, so no number.
        self.assertIsNone(l1_rendered([plan(1, **by_code)]))
        # A model's plan without any memory still counts, whatever the model is called.
        self.assertEqual(l1_rendered([plan(1, l1_count=8, llm_model="m"), plan(2, l1_count=0, llm_model="m")]), 0)
        self.assertEqual(l1_rendered([plan(1, l1_count=0, llm_model="coder")]), 0)

    def test_a_half_written_last_line_is_ignored(self):
        with open(str(self.d / "audit-2026-12-23.jsonl"), "a") as log:
            log.write(json.dumps(row(8))[:-5])
        self.assertEqual(max_id(self.d), 7)

    def test_a_repeated_id_gives_both_rows(self):
        self.write("2026-12-22", [row(1, "a"), row(2, "b"), row(1, "c")])
        self.assertEqual([r["action"] for r in rows_after(self.d, 0)][:3], ["a", "c", "b"])

    def test_a_line_separator_inside_a_string_does_not_end_the_row(self):
        self.write("2026-12-23", [row(8, body="one\u2028two\u0085three")])
        self.assertEqual(max_id(self.d), 8)

    def test_every_task_a_row_names_counts_until_it_is_over(self):
        self.assertEqual(unsettled([row(1), row(2, task_id=None), row(3, "task.submitted", task_id=9),
                                    row(4, "task.running", task_id=4)]), [4, 9])
        self.assertEqual(unsettled([row(1, "task.finalize", task_id=9, state="cancelled")]), [])
        self.assertEqual(unsettled([]), [])


if __name__ == "__main__":
    unittest.main()


class UsageTest(unittest.TestCase):
    """What a task used beside its planner calls, read from its rows."""

    def test_a_task_without_such_rows_used_nothing(self):
        nothing = {"sorter_calls": 0, "sifts": 0, "sift_items": 0, "sift_looked_at": 0, "failed_planner_calls": 0,
                   "not_found": {}}
        self.assertEqual(usage([]), nothing)
        self.assertEqual(usage([row(1, "mail.search", "tool:mail", result={"hits": []}), row(2, "plan.formulate")]),
                         nothing)

    def test_the_sifts_of_a_task_are_added_up(self):
        rows = [row(1, "sift.started", "scheduler", items=20, reads=20),
                row(2, "sift.finished", "scheduler", sorter_calls=20, looked_at=20),
                row(3, "sift.started", "scheduler", items=7, reads=7),
                row(4, "sift.finished", "scheduler", sorter_calls=2, looked_at=5)]
        found = usage(rows)
        self.assertEqual((found["sifts"], found["sift_items"], found["sift_looked_at"], found["sorter_calls"]),
                         (2, 27, 25, 22))

    def test_the_items_of_the_pages_a_sift_went_on_to_are_counted(self):
        # `sift.started` knows the first page only; `page_items` holds each page's.
        rows = [row(1, "sift.started", "scheduler", items=50, reads=50),
                row(2, "sift.finished", "scheduler", sorter_calls=9, looked_at=120, page_items=[50, 50, 30])]
        found = usage(rows)
        self.assertEqual((found["sifts"], found["sift_items"], found["sift_looked_at"]), (1, 130, 120))

    def test_a_sift_that_did_not_finish_and_a_count_that_is_no_number_add_nothing(self):
        rows = [row(1, "sift.started", "scheduler", items=20), row(2, "sift.finished", "scheduler", sorter_calls=None),
                row(3, "sift.finished", "scheduler", sorter_calls=True, looked_at="4")]
        found = usage(rows)
        self.assertEqual((found["sifts"], found["sift_items"], found["sift_looked_at"], found["sorter_calls"]),
                         (1, 20, 0, 0))

    def test_every_failed_planner_call_is_counted(self):
        rows = [row(1, "plan.formulate_failed", "agent", retry=False), row(2, "plan.formulate", "agent"),
                row(3, "plan.formulate_failed", "agent", retry=True)]
        self.assertEqual(usage(rows)["failed_planner_calls"], 2)

    def test_a_page_that_is_not_there_is_counted_by_the_status_the_server_gave(self):
        rows = [row(1, "web.fetch", "tool:web-fetch", result={"status": 404, "text": "no such page"}),
                row(2, "web.fetch", "tool:web-fetch", result={"status": 200, "text": "a page"}),
                row(3, "web.fetch", "tool:web-fetch", result={"status": 500}),
                # A long result is cut by the mirror to its length and digest: nothing says how it ended.
                row(4, "web.fetch", "tool:web-fetch", result={"sha256": "d", "len": 70000}),
                row(5, "web.fetch", "tool:web-fetch", err={"code": -32000}),
                row(6, "web.fetch", "tool:web-fetch", result={"status": "404"}),
                row(7, "web.fetch", "tool:web-fetch", result={"status": True}),
                # Only a tool's own row counts, whatever another row holds.
                row(8, "web.fetch", "scheduler", result={"status": 404})]
        self.assertEqual(usage(rows)["not_found"], {"web.fetch": 2})
