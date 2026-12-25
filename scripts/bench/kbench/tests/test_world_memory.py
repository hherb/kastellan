"""The memory of a world: which one is taken, what is written of it, and what `verify` says of it."""
from __future__ import annotations

import hashlib
import json
import unittest
from unittest import mock

from kbench import memfacts, web, world
from kbench.families import Unsatisfiable, clashing
from kbench.families import knowledge as knowledge_families
from kbench.families import plans as plans_families
from kbench.tests.test_world import ANCHOR, SIZE, SKILLS, made, of


def earlier(questions):
    """The questions that are asked before there is a memory: the mail's and the web's."""
    return of(questions, "mail", "web")


def later(questions):
    """The questions that depend on the memory that was taken."""
    return of(questions, "knowledge", "plans")


class BuildTest(unittest.TestCase):
    def test_build_takes_the_first_memory_that_gives_every_question_and_keeps_the_rest(self):
        real = plans_families.instantiate

        plain = world.build(11, ANCHOR, SIZE)

        def later_one(graph, messages, found, pages, memory, taken):
            # Refuses the memory that is taken when nothing is in the way, and every one before it.
            if memory.attempt <= plain.memory.attempt:
                raise Unsatisfiable("not yet")
            return real(graph, messages, found, pages, memory, taken)

        with mock.patch.object(plans_families, "instantiate", later_one):
            built = world.build(11, ANCHOR, SIZE)
        self.assertGreater(built.memory.attempt, plain.memory.attempt)
        self.assertEqual(built.memory, memfacts.build(built.graph, built.web, built.memory.attempt))
        # The graph, the mail, the web and their questions are those of the world whose first memory was taken.
        self.assertEqual(built[:4] + (earlier(built.questions),), plain[:4] + (earlier(plain.questions),))
        self.assertNotEqual(later(built.questions), later(plain.questions))

    def test_a_memory_whose_keys_share_a_value_with_an_earlier_key_is_passed_over(self):
        plain = world.build(11, ANCHOR, SIZE)
        seen = []

        def one_more_clash(ours, theirs):
            seen.append((sorted({q.skill for q in ours}), sorted({q.skill for q in theirs})))
            found = clashing(ours, theirs)
            # The memory that is taken when nothing is in the way is said to clash as well: the first
            # one whose keys share nothing with the mail's and the web's.
            if not found and seen[-1] == (["mail", "web"], ["knowledge", "plans"]) and not forced:
                forced.append(len(seen))
                return ["a value"]
            return found

        forced = []
        with mock.patch.object(world, "clashing", one_more_clash):
            built = world.build(11, ANCHOR, SIZE)
        self.assertEqual(seen[0], (["mail"], ["web"]))
        self.assertEqual(seen[1], (["mail", "web"], ["knowledge", "plans"]))
        self.assertIn((["knowledge"], ["plans"]), seen[forced[0]:])
        self.assertGreater(built.memory.attempt, plain.memory.attempt)
        self.assertEqual(built[:4], plain[:4])

    def test_the_questions_of_the_plans_avoid_the_pages_the_web_questions_rest_on(self):
        calls = []
        real = plans_families.instantiate

        def noting(graph, messages, found, pages, memory, taken):
            calls.append(taken)
            return real(graph, messages, found, pages, memory, taken)

        with mock.patch.object(plans_families, "instantiate", noting):
            built = world.build(11, ANCHOR, SIZE)
        rested_on = {path for q in built.questions if q.skill == "web" for path in q.evidence}
        self.assertEqual(set(calls), {frozenset(rested_on)})

    def test_build_gives_up_after_fifty_memories_naming_the_seed_and_the_reason(self):
        tried = []

        def never(graph, found, memory):
            tried.append((graph.attempt, found.attempt, memory.attempt))
            raise Unsatisfiable("reason {}".format(memory.attempt))

        with mock.patch.object(knowledge_families, "instantiate", never):
            with self.assertRaisesRegex(RuntimeError, "seed 11: none of 50 memories.*reason 49"):
                world.build(11, ANCHOR, SIZE)
        # Neither another graph nor another web is tried: they would be another mail and other pages.
        self.assertEqual(tried, [tried[0][:2] + (attempt,) for attempt in range(50)])

    def test_no_value_a_skill_wants_means_anything_to_another_skill(self):
        """Or a verdict could not say what the agent had read: its memory, its mail or a page."""
        for seed in range(1, 26):
            questions = world.build(seed, ANCHOR, SIZE).questions
            by_skill = {skill: [q for q in questions if q.skill == skill] for skill in set(SKILLS)}
            for skill in ("knowledge", "plans"):
                for other in by_skill:
                    if other != skill:
                        self.assertEqual(clashing(by_skill[skill], by_skill[other]), [], (seed, skill, other))

    def test_every_question_rests_on_messages_pages_and_memory_lines_that_exist(self):
        for seed in (1, 2, 11):
            built = world.build(seed, ANCHOR, SIZE)
            known = {m.message_id for m in built.messages} | {page.path for page in built.pages}
            known |= {"l1:{}".format(n) for n in range(len(memfacts.lines(built.memory)))}
            for q in built.questions:
                self.assertLessEqual(set(q.evidence), known, (seed, q.id))


class GenerateTest(unittest.TestCase):
    def test_the_memory_is_written_as_the_lines_to_add_and_read_back(self):
        out, manifest = made(self)
        built = world.build(11, ANCHOR, SIZE)
        lines = world.load_memory(out)
        self.assertEqual(lines, list(memfacts.lines(built.memory)))
        self.assertEqual(json.loads((out / "memory" / "l1.json").read_bytes()), lines)
        self.assertEqual((len(lines), manifest["memory_lines"]), (13, 13))
        self.assertTrue(all(isinstance(line, str) for line in lines))
        # The address of the web server is not known when a world is written.
        self.assertEqual(sum(web.URL in line for line in lines), 1)
        # Each line a question names is there.
        for q in later(world.load_questions(out)):
            for name in q.evidence:
                if name.startswith("l1:"):
                    self.assertLess(int(name[3:]), len(lines), q.id)

    def test_verify_names_a_missing_an_edited_and_an_unreadable_memory(self):
        out, manifest = made(self)
        (out / "memory" / "l1.json").unlink()
        self.assertEqual(world.verify(out), ["memory/l1.json is missing."])

        out, manifest = made(self)
        memory = (out / "memory" / "l1.json").read_bytes()
        (out / "memory" / "l1.json").write_bytes(memory.replace(b"The user", b"The User", 1))
        self.assertEqual(world.verify(out), ["memory/l1.json differs from the sha256 in the manifest."])

        # A memory that is no list of lines, under a manifest that was made to agree with it.
        for written, lines in (('{"0": "a line"}\n', 1), ('["a line", 2]\n', 2), ('["a line"]\n', 8)):
            out, manifest = made(self)
            (out / "memory" / "l1.json").write_text(written)
            manifest["memory_lines"] = lines
            manifest["sha256"]["memory/l1.json"] = hashlib.sha256(written.encode("ascii")).hexdigest()
            (out / "manifest.json").write_text(json.dumps(manifest))
            found = world.verify(out)
            self.assertEqual(len(found), 1, written)
            self.assertIn("memory/l1.json", found[0])


if __name__ == "__main__":
    unittest.main()
