"""What stands before the first question of a run that would be a result: its purpose, the seed ledger,
a tree without changes. A run on a development seed passes them all untouched."""
from __future__ import annotations

import json
from pathlib import Path

from kbench import ledger, lifecycle, runner

from .runs import MEMORY, RunCase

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

    def test_the_line_is_written_before_the_run_is_on_disk_and_a_line_that_cannot_be_written_begins_no_run(self):
        """A run with a `run.json` can be gone on with, and going on asks nothing of the ledger. So
        the line comes first: a run that began is in the ledger, however its process ended."""
        self.real()
        real, seen = ledger.append, []

        def append(path, entry):
            seen.append((self.dir / "run.json").exists())
            real(path, entry)

        self.patch(ledger, "append", append)
        self.assertEqual(self.go(purpose="p"), 0)
        self.assertEqual(seen, [False])

        def full(path, entry):
            raise OSError(28, "No space left on device")

        self.patch(ledger, "append", full)
        self.children.clear()
        self.dir = self.runs / "20261222T010209-quick-s4242"
        with self.assertRaisesRegex(lifecycle.Refused, "the seed ledger .* could not be written.*No space left"):
            self.go(purpose="p")
        self.assertEqual(self.children, [])
        self.assertFalse((self.dir / "run.json").exists())

    def test_a_run_refused_for_its_campaign_leaves_no_line(self):
        self.real()
        first = self.runs / "20261222T010101-quick-s4300"
        first.mkdir(parents=True)
        (first / "run.json").write_text(json.dumps({"model": "another"}))
        with self.assertRaisesRegex(lifecycle.Refused, "differ.*model"):
            self.go(purpose="p", alike=first)
        self.assertEqual(ledger.read(self.ledger), [])
        self.assertFalse(self.dir.exists())
        self.assertEqual(self.children, [])

    def test_a_confirming_run_does_not_name_a_question_as_it_goes(self):
        """A question that was not answered is `failed`, whatever else: its name beside that word is
        a line of the report that a confirming run must not show."""
        self.assertEqual(self.go(size="all", split="both"), 0)
        told = "\n".join(self.said)
        self.assertNotIn("mail.", told)
        self.assertRegex(told, "(?m)^1/6: completed")
        self.said.clear()
        self.dir = self.runs / "20261222T010204-all-s5"
        self.assertEqual(self.go(size="all"), 0)
        self.assertRegex("\n".join(self.said), "(?m)^1/5 mail.one: completed")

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

    def test_a_purpose_of_two_hundred_characters_is_taken_and_one_more_is_not(self):
        self.real()
        self.refused("at most 200 characters", purpose="p" * 201)
        self.assertEqual(self.go(purpose="p" * 200), 0)

    def test_a_tree_whose_commit_cannot_be_told_is_refused_though_it_has_no_change(self):
        """`run.json` names the commit; a status that could be read is not enough for that."""
        self.real()

        def call(argv, **kwargs):
            done = self.call(argv, **kwargs)
            if argv[0] == "git" and "rev-parse" in argv:
                done.returncode, done.stdout = 128, ""
            return done

        with self.assertRaisesRegex(lifecycle.Refused, "cannot be told"):
            runner.check_ready(self.p, self.world, "quick", "dev", self.env, ["mail"], purpose="p", call=call)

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

    def test_a_world_renamed_to_a_development_seed_is_refused_by_its_manifest(self):
        """The gates go by the seed, and the name alone gave it (issue 1106): a world of seed 4242 in a
        directory named for seed 5 passed them all and left no line in the ledger."""
        self.write_manifest(self.digest, seed=4242)
        self.git_status = ""
        self.refused("named for seed 5, but its manifest says seed 4242", purpose="p")
        self.assertFalse(self.ledger.exists())

    def test_a_world_whose_manifest_states_no_seed_or_cannot_be_read_is_refused(self):
        self.write_manifest(self.digest, seed=None)
        self.refused("named for seed 5, but its manifest states no seed")
        # True is equal to 1 in Python, and a seed is a whole number, never a truth value.
        self.move_world("s1-20261222-m50-g1")
        self.write_manifest(self.digest, seed=True)
        self.refused("named for seed 1, but its manifest states no seed")
        (self.world / "manifest.json").write_text("{")
        self.refused("named for seed 1, but its manifest states no seed")
        (self.world / "manifest.json").unlink()
        self.refused("named for seed 1, but its manifest states no seed")

    def test_untracked_files_count_whatever_the_users_git_is_set_to_show(self):
        """`status.showUntrackedFiles=no` in a user's configuration hides them from a plain `git status`,
        and with them a new file of the tool that no commit holds (issue 1106)."""
        self.real()
        self.go(purpose="p")
        status = [argv for argv in self.git_calls if "status" in argv]
        self.assertTrue(status)
        for argv in status:
            self.assertEqual(argv[argv.index("status"):][:3], ["status", "--porcelain", "--untracked-files=normal"])



class LeakGateTest(RunCase):
    """A prompt that holds a string of the world answers for the model. No seed is exempt: a
    development seed is where a prompt is tuned, and so where a string is most likely to be copied."""

    def setUp(self):
        super().setUp()
        self.repo = self.tmp / "repo"
        (self.repo / "prompts").mkdir(parents=True)
        self.patch(lifecycle, "REPO", self.repo)

    def refused(self, where, pattern):
        """Both gates: `run` reads the benchmark home, `check_ready` the repository, before there is an instance."""
        check = (lambda: self.go()) if where == "home" else (
            lambda: runner.check_ready(self.p, self.world, "quick", "dev", self.env, ["mail"], call=self.call))
        with self.assertRaisesRegex(lifecycle.Refused, pattern) as caught:
            check()
        self.assertEqual(self.children, [])
        self.assertFalse(self.runs.exists())
        for private in MEMORY + ["QRS-123-45", "Inkwell", "1,284.37"]:
            self.assertNotIn(private, str(caught.exception))

    def test_clean_prompts_let_the_run_through(self):
        runner.check_ready(self.p, self.world, "quick", "dev", self.env, ["mail"], call=self.call)
        self.assertEqual(self.go(), 0)

    def test_a_prompt_of_the_instance_that_holds_a_memory_line_refuses_the_run(self):
        (self.p.prompts / "sub" / "a.md").write_text("Known facts:\n" + MEMORY[0])
        self.refused("home", r"prompts/sub/a\.md \(words of a question or a memory line\)")

    def test_a_seed_file_of_the_instance_that_holds_a_value_of_a_key_refuses_the_run(self):
        (self.p.seeds / "memory").mkdir(parents=True)
        (self.p.seeds / "memory" / "rules.toml").write_text('rule = "the total was 1,284.37"')
        self.refused("home", r"seeds/memory/rules\.toml \(a value of an answer key\)")

    def test_every_file_and_kind_is_named(self):
        (self.p.prompts / "sub" / "a.md").write_text(MEMORY[0] + " AUD 1,284.37")
        (self.p.prompts / "b.md").write_text("AUD 1,284.37")
        self.refused("home", r"b\.md \(a value of an answer key\).*a\.md \(words of a question or a memory line\)"
                             r".*a\.md \(a value of an answer key\)")

    def test_the_repositorys_prompts_and_seeds_are_checked_before_there_is_an_instance(self):
        (self.repo / "prompts" / "notebook.md").write_text(MEMORY[1])
        self.refused("repo", r"prompts/notebook\.md \(words of a question or a memory line\)")
        (self.repo / "prompts" / "notebook.md").write_text("clean")
        (self.repo / "seeds").mkdir()
        (self.repo / "seeds" / "x.toml").write_text("1,284.37")
        self.refused("repo", r"seeds/x\.toml \(a value of an answer key\)")

    def test_resume_is_checked_too(self):
        """The prompts may have changed since; `_check_same` says so, but a leak is the worse fault to go on with."""
        self.go()
        (self.dir / "answers" / "mail.two.json").unlink()
        (self.p.prompts / "sub" / "a.md").write_text(MEMORY[0])
        with self.assertRaisesRegex(lifecycle.Refused, "words of a question or a memory line"):
            self.go(resume=True)

    def test_a_world_whose_strings_cannot_be_read_refuses_the_run(self):
        (self.world / "facts.json").unlink()
        with self.assertRaisesRegex(lifecycle.Refused, "leak check"):
            self.go()

