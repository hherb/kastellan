"""The seed ledger: which seeds were used with which split, so that a confirming run takes a fresh one."""
from __future__ import annotations

import json
import tempfile
import unittest
from pathlib import Path
from unittest import mock

from kbench import ledger, lifecycle

DEV = {"date": "2026-12-24", "seed": 4242, "split": "dev", "purpose": "tuning the sorter prompt", "size": "full"}
TEST = dict(DEV, seed=4300, split="test", purpose="confirming it")


class LedgerTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.path = Path(tmp.name) / "ledger.jsonl"

    def test_the_ledger_is_in_the_repository_unless_the_environment_names_another(self):
        self.assertEqual(ledger.path({}), lifecycle.REPO / "scripts" / "bench" / "kbench" / "ledger.jsonl")
        self.assertEqual(ledger.path({"KBENCH_LEDGER": str(self.path)}), self.path)
        self.assertTrue(ledger.path({}).is_file(), "the repository has its ledger, even if empty")
        ledger.read(ledger.path({}))  # and it reads

    def test_no_file_is_an_empty_ledger(self):
        self.assertEqual(ledger.read(self.path), [])
        self.path.write_text("")
        self.assertEqual(ledger.read(self.path), [])

    def test_what_was_appended_is_read_back_in_order_one_line_each(self):
        ledger.append(self.path, DEV)
        ledger.append(self.path, TEST)
        self.assertEqual(ledger.read(self.path), [DEV, TEST])
        lines = self.path.read_text().split("\n")
        self.assertEqual([json.loads(line) for line in lines[:2]] + lines[2:], [DEV, TEST, ""])

    def test_a_line_goes_on_a_line_of_its_own_after_a_file_that_does_not_end_with_one(self):
        """A ledger that a person edited or merged may lack its last newline, and reads well without it.
        The next line must not be glued to the last: that would make the whole ledger unreadable."""
        self.path.write_text(json.dumps(DEV))  # no newline at its end
        self.assertEqual(ledger.read(self.path), [DEV])
        ledger.append(self.path, TEST)
        self.assertEqual(ledger.read(self.path), [DEV, TEST])
        ledger.append(self.path, DEV)
        self.assertEqual(self.path.read_text().count("\n"), 3)  # and no empty line where there was a newline

    def test_a_line_that_was_not_written_whole_is_an_error(self):
        """A full disk can take part of a line; the run must not go on as if its seed were on record."""
        with mock.patch.object(ledger.os, "write", lambda handle, data: len(data) - 1):
            with self.assertRaisesRegex(OSError, "only .* of .* bytes"):
                ledger.append(self.path, DEV)

    def test_a_ledger_that_cannot_be_read_says_so(self):
        """What was used cannot be known then, so nothing may be taken for unused."""
        for text in ('{"seed": 1}\nnot json\n', "[1, 2]\n", '"a line"\n', '{"seed": 1}\n\n{"seed": 2}\n'):
            self.path.write_text(text)
            with self.assertRaises(ledger.Unreadable, msg=text):
                ledger.read(self.path)
        self.path.unlink()
        self.path.mkdir()
        with self.assertRaises(ledger.Unreadable):
            ledger.read(self.path)

    def test_a_ledger_that_cannot_be_written_says_so(self):
        self.path.mkdir()
        self.assertIsNotNone(ledger.unwritable(self.path))
        self.assertIsNotNone(ledger.unwritable(self.path / "under" / "ledger.jsonl"))
        self.path.rmdir()
        self.assertIsNone(ledger.unwritable(self.path))
        self.assertEqual(ledger.read(self.path), [])  # looking made no line

    def test_a_confirming_run_is_refused_a_seed_that_tuning_has_seen(self):
        entries = [TEST, DEV, dict(DEV, date="2026-12-30", purpose="later")]
        for split in ("test", "both"):
            self.assertEqual(ledger.refusal(entries, 4242, split),
                             "seed 4242 was used with the split dev on 2026-12-24 (tuning the sorter prompt); "
                             "confirm a change on a seed that tuning has not seen")

    def test_any_other_run_is_not_refused(self):
        entries = [DEV, TEST]
        self.assertIsNone(ledger.refusal(entries, 4242, "dev"))  # tuning on it again
        self.assertIsNone(ledger.refusal(entries, 4300, "test"))  # confirming on it again
        self.assertIsNone(ledger.refusal(entries, 4300, "dev"))  # it is then spent for confirming, by this line
        self.assertIsNone(ledger.refusal(entries, 5000, "test"))
        self.assertIsNone(ledger.refusal([], 4242, "test"))
        self.assertIsNone(ledger.refusal([{"seed": "4242", "split": "dev"}], 4242, "test"))  # a text is no seed

    def test_a_run_of_both_splits_has_tuned_on_its_seed(self):
        self.assertIsNotNone(ledger.refusal([dict(DEV, split="both")], 4242, "test"))


if __name__ == "__main__":
    unittest.main()
