"""The world's memory in a run: what L1 holds before each question, what a record and `run.json` say
of it, and what is refused. A fake `ask` and a fake L1 are behind it (`runs.RunCase`)."""
from __future__ import annotations

import json

from kbench import GENERATOR_VERSION, lifecycle, report, runner
from kbench.asking import RunError

from .runs import MEMORY, SEEDED, RunCase


class MemoryTest(RunCase):
    def bodies(self):
        return [body for _, body in self.l1]

    def test_before_each_question_l1_holds_the_worlds_memory_and_nothing_else(self):
        real, seen = self.fake_ask(), []

        def ask(argv, **kwargs):
            seen.append(self.bodies())
            self.l1.append((len(seen), "left by a question"))
            self.l1.append((50 + len(seen), SEEDED[0] + " "))
            return real(argv, **kwargs)

        self.l1 = [(9, "x")]
        self.go(fake=ask)
        self.assertEqual(seen, [SEEDED] * 3)

    def test_a_record_says_how_much_memory_was_put_in_and_how_much_a_plan_was_given(self):
        self.go()
        self.assertEqual({(r["l1_seeded"], r["l1_rendered"]) for r in self.records().values()}, {(2, 2)})
        # A plan that was given less than was put in: the record says so, and the run goes on.
        real = self.fake_ask()

        def ask(argv, **kwargs):
            del self.l1[0]
            return real(argv, **kwargs)

        self.dir = self.runs / "20261222T010204-quick-s5"
        self.go(fake=ask)
        self.assertEqual({(r["l1_seeded"], r["l1_rendered"]) for r in self.records().values()}, {(2, 1)})
        # A question that was never planned has nothing to say of it.
        self.dir = self.runs / "20261222T010205-quick-s5"
        self.go(fake=self.fake_ask(finalize=None))
        self.assertEqual({(r["l1_seeded"], r["l1_rendered"]) for r in self.records().values()}, {(2, None)})

    def test_a_knowledge_question_planned_without_its_memory_stops_the_run_and_gets_no_record(self):
        """`score` would call the report not valid for it an hour later (issue 1102, item 5)."""
        self.with_all()
        real, dropped = self.fake_ask(), []

        def ask(argv, **kwargs):
            if len(self.children) == 1 and not dropped:  # the second question's first asking
                dropped.append(self.l1.pop(0))
            return real(argv, **kwargs)

        with self.assertRaises(RunError) as stopped:
            self.go(fake=ask, skills=("knowledge",))
        self.assertIn("knowledge.zone was planned with 1 of the world's 2 memory lines", str(stopped.exception))
        self.assertIn("--resume", str(stopped.exception))
        self.assertEqual(sorted(self.records()), ["knowledge.number"])
        # The rows of the question are kept for whoever looks into it.
        self.assertTrue((self.dir / "audit" / "knowledge.zone.jsonl").is_file())
        # `--resume` asks it again, with the memory put back.
        self.assertEqual(self.go(resume=True, fake=ask, skills=("knowledge",)), 0)
        self.assertEqual(sorted(self.records()), ["knowledge.number", "knowledge.sum", "knowledge.zone"])
        self.assertEqual({r["l1_rendered"] for r in self.records().values()}, {2})

    def test_a_question_that_was_never_planned_does_not_stop_the_run(self):
        self.with_all()
        self.assertEqual(self.go(fake=self.fake_ask(finalize=None), skills=("plans",)), 0)
        self.assertEqual({r["l1_rendered"] for r in self.records().values()}, {None})

    def test_for_every_question_it_waits_for_the_last_restores_the_memory_and_then_asks(self):
        order = []

        def noting(name, real):
            def call(*args, **kwargs):
                order.append(name)
                return real(*args, **kwargs)
            return call

        self.patch(runner, "settled", noting("settled", runner.settled))
        self.patch(runner.l1, "restore", noting("restore", runner.l1.restore))
        self.patch(runner, "ask_one", noting("ask", runner.ask_one))
        self.go()
        self.assertEqual(order, ["settled", "restore", "ask"] * 3)

    def test_a_memory_that_cannot_be_restored_ends_the_run_without_a_record_of_the_question(self):
        self.l1_refused = (SEEDED[1],)
        with self.assertRaisesRegex(RunError, "memory line 2 was not added"):
            self.go()
        self.assertEqual(self.children, [])
        self.assertEqual(self.records(), {})

    def test_a_world_whose_memory_was_edited_or_that_has_none_is_refused_before_anything_is_asked(self):
        def refused(pattern):
            for check in (self.go, lambda: runner.check_ready(self.p, self.world, "quick", "dev", self.env, ["mail"])):
                with self.assertRaisesRegex(lifecycle.Refused, pattern):
                    check()
            self.assertEqual(self.children, [])
            self.assertFalse(self.runs.exists())

        (self.world / "memory" / "l1.json").write_text(json.dumps(MEMORY[:1]))
        refused("memory/l1.json of the world .* differs from the sha256 in its manifest")
        (self.world / "memory" / "l1.json").unlink()
        refused("memory/l1.json of the world .* is missing")
        # A world of generator version 5: its manifest knows of no memory.
        (self.world / "manifest.json").write_text(json.dumps(
            {"seed": 5, "generator_version": 5, "sha256": {"questions.json": self.digest}}))
        refused("the world .* has no memory: it is of generator version 5; `kbench generate` makes one of "
                "version {}".format(GENERATOR_VERSION))

    def test_an_instance_that_does_not_say_where_its_web_is_cannot_be_given_a_line_that_names_a_page(self):
        del self.found["web_url"]
        self.write_instance()
        with self.assertRaisesRegex(lifecycle.Refused, "does not say where the world's web is.*kbench down"):
            self.go()
        self.assertEqual(self.children, [])
        # A memory that names no page needs no address.
        self.write_memory(MEMORY[:1])
        self.write_manifest(self.digest)
        self.assertEqual(self.go(), 0)
        self.assertEqual({r["l1_seeded"] for r in self.records().values()}, {1})

    def test_resume_refuses_another_memory(self):
        self.go()
        before = self.memory_digest
        self.write_memory(MEMORY[:1] + ["Another line."])
        self.write_manifest(self.digest)
        self.children.clear()
        with self.assertRaisesRegex(lifecycle.Refused, "memory_sha256 was {}, now it is {}".format(
                before, self.memory_digest)):
            self.go(resume=True)
        self.assertEqual(self.children, [])
        # A run from before there was a memory cannot go on with one.
        run = json.loads((self.dir / "run.json").read_text())
        del run["memory_sha256"], run["memory_lines"]
        (self.dir / "run.json").write_text(json.dumps(run))
        with self.assertRaisesRegex(lifecycle.Refused, "memory_sha256 was None, now it is " + self.memory_digest):
            self.go(resume=True)

    def test_l1_is_emptied_only_after_the_last_tasks_insight_is_stored(self):
        real, seen, pending = self.fake_ask(insight="i"), [], []

        def ask(argv, **kwargs):
            seen.append(list(self.l1))
            pending.append(self.clock.time)
            return real(argv, **kwargs)

        def sleep(seconds):
            self.clock.sleep(seconds)
            if pending and self.clock.time > pending[0] + 30:
                pending.clear()
                self.l1.append((len(seen), "late"))
                self.audit("l1.promoted", task_id=len(self.children) + 6)

        runner.run(self.p, self.world, self.dir, "quick", "dev", False, skills=["mail"], env=self.env, call=self.call,
                   popen=ask, now=self.clock.now, sleep=sleep, clock=lambda: 0, say=self.said.append)
        self.assertEqual([[body for _, body in rows] for rows in seen], [SEEDED] * 3)
        self.assertEqual({r["l1_cleanup_confirmed"] for r in self.records().values()}, {True})
        self.assertEqual([n for n in report.report(self.dir)[0]["notices"] if "L1" in n], [])

    def test_a_clean_up_that_cannot_be_confirmed_is_noted_with_the_next_question(self):
        first, rest = self.fake_ask(insight="i"), self.fake_ask()
        self.go(fake=lambda argv, **kw: (first if not self.children else rest)(argv, **kw))
        self.assertEqual({name: r["l1_cleanup_confirmed"] for name, r in self.records().items()},
                         {"mail.one": True, "mail.two": False, "mail.three": True})
        made, reasons = report.report(self.dir)
        self.assertEqual(reasons, [])
        self.assertIn("L1 clean-up before mail.two could not be confirmed", made["notices"])
        self.assertIn("L1 clean-up before mail.two could not be confirmed", report.markdown(made))


if __name__ == "__main__":
    import unittest
    unittest.main()
