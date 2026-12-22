from __future__ import annotations

import json
import tempfile
import unittest
from pathlib import Path

from kbench.audit import finalize_of, insight_pending, max_id, rows_after, tool_calls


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

    def test_an_insight_is_pending_until_the_daemon_reports_it(self):
        given = row(1, "plan.formulate", "agent", task_id=9, l1_insight="i")
        self.assertTrue(insight_pending([given], 9))
        self.assertFalse(insight_pending([given], 8))
        for action in ("l1.promoted", "l1.injection_blocked"):
            self.assertFalse(insight_pending([given, row(2, action, "scheduler")], 9))
        # Only the last plan's insight is stored.
        self.assertFalse(insight_pending([given, row(2, "plan.formulate", task_id=9, l1_insight=None)], 9))


if __name__ == "__main__":
    unittest.main()
