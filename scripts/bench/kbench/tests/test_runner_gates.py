"""What stands before the first question of a run that would be a result: its purpose, the seed ledger,
a tree without changes. A run on a development seed passes them all untouched."""
from __future__ import annotations

import json
from pathlib import Path

from kbench import ledger, lifecycle, runner

from .runs import RunCase

REAL = "s4242-20261222-m50-g6"


class GatesTest(RunCase):
    def setUp(self):
        super().setUp()
        self.ledger = Path(self.env["KBENCH_LEDGER"])

    def real(self):
        """The same world under a seed that is no development seed, in a tree without changes."""
        self.move_world(REAL)
        self.git_status = ""
        self.dir = self.runs / "20261222T010203-quick-s4242"

    def refused(self, pattern, **options):
        ready = dict(options)
        ready.pop("resume", None)
        for check in (lambda: self.go(**options),
                      lambda: runner.check_ready(self.p, self.world, "quick", ready.pop("split", "dev"), self.env,
                                                 ["mail"], call=self.call, **ready)):
            with self.assertRaisesRegex(lifecycle.Refused, pattern):
                check()
        self.assertEqual(self.children, [])
        self.assertFalse(self.runs.exists())

    def test_a_development_seed_needs_no_purpose_and_leaves_no_line(self):
        self.assertEqual(self.go(), 0)
        self.assertFalse(self.ledger.exists())
        self.assertIsNone(json.loads((self.dir / "run.json").read_text())["purpose"])
        self.dir = self.runs / "20261222T010204-quick-s5"
        self.assertEqual(self.go(purpose="trying the gates"), 0)
        self.assertFalse(self.ledger.exists())
        self.assertEqual(json.loads((self.dir / "run.json").read_text())["purpose"], "trying the gates")

    def test_any_other_seed_must_say_what_the_run_is_for(self):
        self.real()
        for purpose in (None, "", "   "):
            self.refused("seed 4242 is no development seed.*--purpose", purpose=purpose)
        self.refused("--purpose .* at most 200 characters", purpose="x" * 201)
        self.refused("--purpose .* one line", purpose="first\nsecond")
        self.assertFalse(self.ledger.exists())

    def test_such_a_run_appends_one_line_that_holds_no_setting_and_no_path(self):
        self.real()
        self.assertEqual(self.go(purpose="baseline of the model"), 0)
        (entry,) = ledger.read(self.ledger)
        self.assertEqual(entry, {
            "date": "1970-01-01", "seed": 4242, "anchor": None, "generator_version": 6, "size": "quick",
            "split": "dev", "skills": ["mail"], "purpose": "baseline of the model", "run_id": self.dir.name,
            "model": "m"})
        text = self.ledger.read_text()
        for private in ("hush", str(self.tmp), "KASTELLAN_"):
            self.assertNotIn(private, text)
        self.assertEqual(json.loads((self.dir / "run.json").read_text())["purpose"], "baseline of the model")

    def test_the_line_is_written_before_the_first_question_is_asked(self):
        self.real()
        real, seen = self.fake_ask(), []

        def ask(argv, **kwargs):
            seen.append(len(ledger.read(self.ledger)))
            return real(argv, **kwargs)

        self.go(fake=ask, purpose="p")
        self.assertEqual(seen, [1, 1, 1])

    def test_resume_appends_nothing_and_needs_no_purpose(self):
        self.real()
        self.go(purpose="p")
        (self.dir / "answers" / "mail.two.json").unlink()
        self.git_status = " M f\n"  # nor does a change to the tree since stand in its way here
        self.assertEqual(self.go(resume=True), 0)
        self.assertEqual(len(ledger.read(self.ledger)), 1)

    def test_a_confirming_run_is_refused_a_seed_that_tuning_has_seen(self):
        self.real()
        ledger.append(self.ledger, {"date": "2026-12-20", "seed": 4242, "split": "dev", "purpose": "tuning"})
        self.refused("seed 4242 was used with the split dev on 2026-12-20 .tuning.", purpose="p", split="test")
        self.assertEqual(len(ledger.read(self.ledger)), 1)

    def test_tuning_on_a_seed_that_confirmed_is_not_refused(self):
        self.real()
        ledger.append(self.ledger, {"date": "2026-12-20", "seed": 4242, "split": "test", "purpose": "confirming"})
        self.assertEqual(self.go(purpose="p"), 0)
        self.assertEqual([entry["split"] for entry in ledger.read(self.ledger)], ["test", "dev"])

    def test_a_ledger_that_cannot_be_read_or_written_refuses_the_run(self):
        self.real()
        self.ledger.write_text("not json\n")
        self.refused("the seed ledger .* cannot be read", purpose="p")
        self.ledger.unlink()
        self.ledger.mkdir()
        self.refused("the seed ledger .* cannot be read", purpose="p")
        self.ledger.rmdir()
        self.env["KBENCH_LEDGER"] = str(self.tmp / "none" / "ledger.jsonl")
        self.refused("the seed ledger .* cannot be written", purpose="p")

    def test_a_result_is_made_from_a_commit(self):
        self.real()
        self.git_status = " M scripts/bench/kbench/score.py\n?? notes.txt\n"
        self.refused("uncommitted changes .*2 paths.*commit", purpose="p")
        self.git_status = None  # `git` failed
        self.refused("cannot be told", purpose="p")

    def test_the_ledgers_own_line_is_no_change_to_the_tree(self):
        """A run appends to a file of the repository; the next world of the same night must still start."""
        self.real()
        self.env["KBENCH_LEDGER"] = str(lifecycle.REPO / "scripts" / "bench" / "kbench" / "x-test-ledger.jsonl")
        self.patch(ledger, "unwritable", lambda path: None)
        self.patch(ledger, "append", lambda path, entry: None)
        self.go(purpose="p")
        status = [argv for argv in self.git_calls if "status" in argv]
        self.assertTrue(status)
        for argv in status:
            self.assertEqual(argv[-3:], ["--", ".", ":(exclude)scripts/bench/kbench/x-test-ledger.jsonl"])

    def test_a_world_whose_name_does_not_say_its_seed_is_refused(self):
        self.move_world("some-world")
        self.refused("cannot tell the seed", purpose="p")
