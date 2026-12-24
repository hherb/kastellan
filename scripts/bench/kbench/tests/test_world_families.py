"""The forty questions of a world, taken together: what generator version 7 promises about them.

Ten families a skill, seven for tuning (`dev`) and three held back (`test`); the quick size asks
what it asked before; every seed gives a world; no value is in the keys of two skills; and the mail
and web questions that version 6 asked are, for the same graph and web, the bytes they were.
"""
from __future__ import annotations

import hashlib
import json
import unittest
from dataclasses import asdict
from datetime import date
from itertools import combinations

from kbench import runner, world
from kbench.families import clashing

ANCHOR = date(2026, 12, 22)
SIZE = 600

# Every question of a world, in the order asked, with its split.
FAMILIES = (
    ("mail.one_fact", "dev"), ("mail.newest_of_kind", "dev"), ("mail.list_since", "dev"), ("mail.read_pdf", "test"),
    ("mail.newest_bookings", "test"), ("mail.currently_due", "dev"), ("mail.final_destination", "dev"),
    ("mail.no_answer", "dev"), ("mail.paid", "dev"), ("mail.passed_on", "test"),
    ("web.one_fact", "dev"), ("web.two_pages", "dev"), ("web.sources_disagree", "dev"), ("web.long_total", "dev"),
    ("web.answer_changed", "test"), ("web.long_spread", "test"), ("web.no_answer", "test"), ("web.compare", "dev"),
    ("web.one_ward", "dev"), ("web.permits_of", "dev"),
    ("knowledge.from_memory", "dev"), ("knowledge.preference", "dev"), ("knowledge.reasoning", "dev"),
    ("knowledge.general_fact", "dev"), ("knowledge.nowhere", "test"), ("knowledge.discount", "dev"),
    ("knowledge.last_session", "dev"), ("knowledge.fair_share", "dev"), ("knowledge.updated", "test"),
    ("knowledge.tax_part", "test"),
    ("plans.mail_then_web", "dev"), ("plans.memory_then_mail", "dev"), ("plans.first_plan_fails", "dev"),
    ("plans.total_several", "dev"), ("plans.pdf_against_page", "test"), ("plans.memory_then_web", "dev"),
    ("plans.web_then_mail", "dev"), ("plans.discounted_item", "dev"), ("plans.three_sources", "test"),
    ("plans.alias_total", "test"),
)
# What the quick size asked in version 6. A quick run is compared with earlier quick runs, so no
# family of version 7 is in it.
QUICK = ("mail.one_fact", "mail.newest_of_kind", "mail.currently_due", "web.one_fact", "web.two_pages",
         "web.sources_disagree", "knowledge.from_memory", "knowledge.preference", "knowledge.reasoning",
         "plans.mail_then_web", "plans.memory_then_mail", "plans.first_plan_fails")
# The families version 6 had of the two skills whose questions depend on the graph and the web alone,
# and the digest of those questions of the pinned small world as version 6 wrote them (taken from the
# code of version 6, `digest` below run there).
VERSION_6 = {
    "mail": (8, "5231ca1896895f0bc0a7e01e0e66ccbccc1c86621c03e3be2a24abdcf0e07824"),
    "web": (8, "82c39703a3ee179c649a8a1d6fe274ff227d15d19923201bcb444717cbe6f5e0"),
}

_BUILT: dict = {}


def built(seed: int):
    if seed not in _BUILT:
        _BUILT[seed] = world.build(seed, ANCHOR, SIZE)
    return _BUILT[seed]


def digest(questions: list) -> str:
    text = json.dumps([asdict(q) for q in questions], sort_keys=True, indent=1)
    return hashlib.sha256(text.encode("ascii")).hexdigest()


class FortyTest(unittest.TestCase):
    def test_forty_questions_ten_a_skill_seven_dev_three_test(self):
        self.assertEqual(len(FAMILIES), 40)
        for seed in (1, 11, 12):
            questions = built(seed).questions
            self.assertEqual([(q.id, q.split) for q in questions], list(FAMILIES), seed)
            self.assertEqual([q.family for q in questions], [q.id for q in questions])
        for skill in runner.SKILLS:
            splits = [split for ident, split in FAMILIES if ident.startswith(skill + ".")]
            self.assertEqual((splits.count("dev"), splits.count("test")), (7, 3), skill)

    def test_a_run_of_every_question_asks_forty_and_each_split_its_share(self):
        questions = built(11).questions
        self.assertEqual(len(runner.select(questions, "all", "both")), 40)
        self.assertEqual(len(runner.select(questions, "full", "dev")), 28)
        self.assertEqual(len(runner.select(questions, "full", "test")), 12)

    def test_the_quick_size_asks_what_it_asked_before(self):
        for seed in (1, 11, 12):
            questions = built(seed).questions
            self.assertEqual(tuple(q.id for q in runner.select(questions, "quick", "dev")), QUICK, seed)
            self.assertEqual({q.id for q in questions if q.quick}, set(QUICK), seed)


class EverySeedTest(unittest.TestCase):
    def test_two_hundred_seeds_each_give_a_world(self):
        # The world of a seed is the first memory, of fifty, that gives every knowledge and plans
        # question; no other graph is tried after that. A family that a graph can leave without a
        # choice shows here as a seed without a world, and one with little room as many memories.
        most = 0
        for seed in range(1, 201):
            found = world.build(seed, ANCHOR, SIZE)
            self.assertEqual(len(found.questions), 40, seed)
            most = max(most, found.memory.attempt)
        self.assertLessEqual(most, 20)

    def test_another_anchor_gives_worlds_as_well(self):
        for seed in range(1, 41):
            self.assertEqual(len(world.build(seed, date(2027, 3, 1), SIZE).questions), 40, seed)

    def test_no_two_skills_share_a_value(self):
        for seed in range(1, 41):
            by_skill = {skill: [q for q in built(seed).questions if q.skill == skill] for skill in runner.SKILLS}
            for ours, theirs in combinations(runner.SKILLS, 2):
                # Mail and web, and knowledge and plans, are held against each other as a world is
                # built; plans and knowledge against the two before them.
                self.assertEqual(clashing(by_skill[ours], by_skill[theirs]), [], (seed, ours, theirs))


class KeptTest(unittest.TestCase):
    def test_the_mail_and_web_questions_of_version_6_kept_their_bytes(self):
        # The families of version 7 were added behind them and draw from streams of their own.
        questions = built(11).questions
        for skill, (count, pinned) in VERSION_6.items():
            asked = [q for q in questions if q.skill == skill]
            self.assertEqual(len(asked), 10)
            self.assertEqual(digest(asked[:count]), pinned, skill)

    def test_the_graph_and_the_web_of_a_world_are_the_first_that_gave_the_questions_of_version_6(self):
        # A new family that refused a graph or a web would move the mail and the pages of that seed.
        # The pinned world is still of the first graph and the first web.
        found = built(11)
        self.assertEqual((found.graph.attempt, found.web.attempt), (0, 0))


if __name__ == "__main__":
    unittest.main()
