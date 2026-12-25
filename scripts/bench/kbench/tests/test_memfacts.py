"""What the agent is told to remember in a world: the facts, and the lines that state them."""
from __future__ import annotations

import re
import unittest
from dataclasses import replace
from datetime import date
from pathlib import Path
from unittest import mock

from kbench import facts, filler, memfacts, pdf, shadow, web, webfacts, webfiller, world
from kbench.facts import BOOKING_SHAPE, INVOICE_SHAPE
from kbench.normalise import references, shaped, states
from kbench.webfacts import PERMIT_SHAPE

ANCHORS = (date(2026, 12, 22), date(2027, 3, 1))
SIZE = 600
SEEDS = range(1, 21)

_BUILT: dict = {}


def built(seed: int, anchor: date = ANCHORS[0]):
    """(graph, messages, web facts, pages, the mail and web questions) of a world, built once."""
    if (seed, anchor) not in _BUILT:
        found = world.build(seed, anchor, SIZE)
        questions = [q for q in found.questions if q.skill in ("mail", "web")]
        _BUILT[seed, anchor] = (found.graph, found.messages, found.web, found.pages, questions)
    return _BUILT[seed, anchor]


def memory(seed: int, anchor: date = ANCHORS[0], attempt: int = 0) -> memfacts.Memory:
    graph, _, found, _, _ = built(seed, anchor)
    return memfacts.build(graph, found, attempt)


class FactsTest(unittest.TestCase):
    def test_a_memory_has_three_memberships_three_aliases_a_zone_and_a_dead_link(self):
        for seed in SEEDS:
            graph, _, _, _, _ = built(seed)
            found = memory(seed)
            noise = [o for o in graph.orgs if o.kind == "noise"]
            members = [m.org for m in found.memberships] + [found.without_membership, found.renumbered.org]
            self.assertEqual(len(found.memberships), 3, seed)
            self.assertEqual(len(set(members)), 5, seed)
            self.assertTrue(all(org in noise for org in members), seed)
            self.assertEqual([a.phrase for a in found.aliases], list(memfacts.PHRASES), seed)
            self.assertEqual(len({a.org for a in found.aliases}), 3, seed)
            self.assertIn(found.zone_hours, memfacts.ZONES, seed)

    def test_every_aliased_organisation_is_a_supplier_with_two_or_more_received_invoices(self):
        for seed in SEEDS:
            graph, _, _, _, _ = built(seed)
            suppliers = [o for o in graph.orgs if o.kind == "trade"][:5]
            for alias in memory(seed).aliases:
                self.assertIn(alias.org, suppliers, seed)
                received = [i for i in graph.invoices if i.org == alias.org and i.direction == "received"]
                self.assertGreaterEqual(len(received), 2, seed)

    def test_a_membership_number_has_its_own_form_and_is_no_other_identifier(self):
        for seed in SEEDS:
            graph, _, found_web, _, _ = built(seed)
            numbers = [m.number for m in memory(seed).memberships]
            self.assertEqual(len(set(numbers)), 3, seed)
            for number in numbers:
                self.assertEqual(shaped(number, memfacts.MEMBERSHIP_SHAPE), {number}, seed)
                self.assertTrue(references(number), seed)  # an invented one is seen as a reference
                for shape in (INVOICE_SHAPE, BOOKING_SHAPE, PERMIT_SHAPE):
                    self.assertEqual(shaped(number, shape), set(), (seed, number, shape))
            others = [i.number for i in graph.invoices] + [b.ref for b in graph.bookings]
            others += [o.permit for o in found_web.operators]
            for other in others:
                self.assertEqual(shaped(other, memfacts.MEMBERSHIP_SHAPE), set(), (seed, other))

    def test_the_dead_link_names_a_page_the_web_does_not_have_on_a_site_that_keeps_old_prices(self):
        for seed in SEEDS:
            graph, _, found_web, pages, _ = built(seed)
            link = memory(seed).dead_link
            tariff = next(t for t in found_web.tariffs if t.org == link.org)
            self.assertEqual(tariff.kind, "revised", seed)
            self.assertEqual(link.path, "{}/pricelist.html".format(link.org.key), seed)
            paths = {page.path for page in pages}
            self.assertNotIn(link.path, paths, seed)
            self.assertIn(web.prices_path(link.org.key), paths, seed)
            self.assertEqual(pages, webfiller.render(graph, found_web), seed)  # nothing of the web was moved

    def test_the_same_inputs_give_the_same_memory_and_another_attempt_another(self):
        for seed in SEEDS:
            graph, _, found_web, _, _ = built(seed)
            self.assertEqual(memfacts.build(graph, found_web, 0), memory(seed), seed)
            self.assertEqual(memory(seed).attempt, 0)
            self.assertEqual(memory(seed, attempt=3).attempt, 3)
        self.assertGreater(sum(replace(memory(seed, attempt=1), attempt=0) != memory(seed) for seed in SEEDS), 15)

    def test_another_anchor_changes_nothing_of_a_memory(self):
        # The memory holds no date. (The graph's organisations do not depend on the anchor either.)
        for seed in SEEDS:
            self.assertEqual(memory(seed, ANCHORS[1]), memory(seed, ANCHORS[0]), seed)

    def test_a_graph_without_a_revised_tariff_gives_no_memory(self):
        graph, _, found_web, _, _ = built(1)
        disputed = replace(found_web, tariffs=tuple(replace(t, kind="disputed") for t in found_web.tariffs))
        with self.assertRaises(memfacts.Unsatisfiable):
            memfacts.build(graph, disputed, 0)


class MoreFactsTest(unittest.TestCase):
    """What generator version 7 added: a discount at each supplier the user has a word for, and one
    membership number that was replaced."""

    def test_each_aliased_supplier_gives_a_discount_and_the_three_differ(self):
        for seed in SEEDS:
            found = memory(seed)
            self.assertEqual([d.org for d in found.discounts], [a.org for a in found.aliases], seed)
            rates = [d.percent for d in found.discounts]
            self.assertEqual(len(set(rates)), 3, seed)
            self.assertLessEqual(set(rates), set(memfacts.RATES), seed)
        self.assertEqual(memfacts.RATES, (10, 20, 25, 40))
        seen = {d.percent for seed in SEEDS for d in memory(seed).discounts}
        self.assertEqual(seen, set(memfacts.RATES))

    def test_the_replaced_number_and_its_successor_are_of_the_form_and_no_ones_else(self):
        for seed in SEEDS:
            found = memory(seed)
            old, new = found.renumbered.old, found.renumbered.new
            taken = {m.number for m in found.memberships}
            self.assertEqual(len(taken | {old, new}), 5, seed)
            for number in (old, new):
                self.assertEqual(shaped(number, memfacts.MEMBERSHIP_SHAPE), {number}, seed)

    def test_a_number_that_a_membership_has_is_drawn_again_for_the_replaced_pair(self):
        # By chance that is one draw in millions, so the numbers are dealt here: the three of the
        # memberships, then one of those again, then a new one twice, then another new one.
        dealt = iter(["AAA-1111", "BBB-2222", "CCC-3333", "BBB-2222", "DDD-4444", "DDD-4444", "EEE-5555"])
        graph, _, found, _, _ = built(11)
        with mock.patch.object(memfacts.facts, "_code", lambda stream, shape: next(dealt)):
            found = memfacts.build(graph, found, 0)
        self.assertEqual([m.number for m in found.memberships], ["AAA-1111", "BBB-2222", "CCC-3333"])
        self.assertEqual((found.renumbered.old, found.renumbered.new), ("DDD-4444", "EEE-5555"))

    def test_the_first_four_organisations_are_who_they_were_before_there_was_a_fifth(self):
        # The shuffle of the newsletter senders is cut one later, so nothing before the cut moved.
        for seed in SEEDS:
            graph, _, _, _, _ = built(seed)
            found = memory(seed)
            noise = [o for o in graph.orgs if o.kind == "noise"]
            first = memfacts.Stream(graph.seed, "memory.memberships#0").shuffle(noise)[:5]
            self.assertEqual([m.org for m in found.memberships] + [found.without_membership, found.renumbered.org],
                             first, seed)

    def test_another_attempt_gives_other_discounts_or_numbers(self):
        changed = sum((memory(seed).discounts, memory(seed).renumbered)
                      != (memory(seed, attempt=1).discounts, memory(seed, attempt=1).renumbered) for seed in SEEDS)
        self.assertEqual(changed, len(SEEDS))


class LinesTest(unittest.TestCase):
    def test_the_thirteen_lines_in_their_order(self):
        found = memory(11)
        lines = memfacts.lines(found)
        m, a, r = found.memberships, found.aliases, found.renumbered
        self.assertEqual(lines, tuple(
            ["The user's membership number at {} is {}.".format(x.org.name, x.number) for x in m]
            + ["The user calls {} {}.".format(x.org.name, x.phrase) for x in a]
            + ["The user's home time zone is {} all year round, without daylight saving.".format(
                memfacts.zone_name(found.zone_hours)),
               "{} keeps its price list at {{{{BASE}}}}/{}.".format(found.dead_link.org.name, found.dead_link.path)]
            + ["{} gives the user {} % off its list prices, but only when the user asks for the discount."
               .format(x.org.name, x.percent) for x in found.discounts]
            + ["The user's membership number at {} is {}.".format(r.org.name, r.old),
               "{} has renumbered its members: the user's number there is now {}, and {} is no longer valid."
               .format(r.org.name, r.new, r.old)]))

    def test_the_first_eight_lines_are_those_a_memory_had_before(self):
        # A question of version 6 names its line by its place ("l1:3"); the five new lines stand behind.
        for seed in SEEDS:
            found = memory(seed)
            lines, ids = memfacts.lines(found), memfacts.line_ids(found)
            self.assertEqual(sum("renumbered" in line or "% off" in line for line in lines[:8]), 0, seed)
            self.assertEqual(ids["dead_link"], "l1:7", seed)
            self.assertEqual([ids["discount:" + d.org.key] for d in found.discounts], ["l1:8", "l1:9", "l1:10"])
            self.assertEqual((ids["membership_old"], ids["renumbered"]), ("l1:11", "l1:12"), seed)

    def test_a_zone_is_named_by_its_hours_from_utc(self):
        self.assertEqual([memfacts.zone_name(h) for h in (8, 10, -5)], ["UTC+8", "UTC+10", "UTC-5"])

    def test_every_line_is_one_the_daemon_takes_and_all_fit_half_of_the_prompts_slice(self):
        for seed in SEEDS:
            lines = memfacts.lines(memory(seed))
            self.assertEqual(len(lines), 13, seed)
            self.assertLessEqual(len(lines), memfacts.MAX_LINES)
            self.assertLessEqual(sum(len(line.encode("utf-8")) for line in lines), memfacts.MAX_BYTES, seed)
            for line in lines:
                self.assertTrue(line.isascii() and line.isprintable() and line == line.strip(), (seed, line))
                # Well under the daemon's 512 bytes, with the longest address a line can come to hold.
                self.assertLess(len(line.replace(web.URL, web.LONGEST_BASE)), 128, (seed, line))
            self.assertEqual([web.URL in line for line in lines], [False] * 7 + [True] + [False] * 5, seed)

    def test_the_limits_are_within_the_daemons(self):
        # `L1_MAX_BODY_BYTES` is 512; the prompt's slice is 32 rows and 4096 bytes (`tests/test_mirrors.py`).
        self.assertEqual(memfacts.MAX_LINE_BYTES, 512)
        self.assertLessEqual(memfacts.MAX_LINES, 32 // 2)
        self.assertLessEqual(memfacts.MAX_BYTES, 4096 // 2)

    def test_every_line_has_an_id_by_what_it_says(self):
        for seed in SEEDS:
            found = memory(seed)
            lines, ids = memfacts.lines(found), memfacts.line_ids(found)
            self.assertEqual(sorted(ids.values(), key=lambda i: int(i[3:])), ["l1:{}".format(n) for n in range(13)])
            for member in found.memberships:
                self.assertIn(member.number, lines[int(ids["membership:" + member.org.key][3:])])
            for alias in found.aliases:
                self.assertIn(alias.phrase, lines[int(ids["alias:" + alias.org.key][3:])])
            self.assertIn("time zone", lines[int(ids["zone"][3:])])
            self.assertIn(found.dead_link.path, lines[int(ids["dead_link"][3:])])

    def test_a_line_the_daemon_would_refuse_or_cut_is_refused_here(self):
        found = memory(11)

        def renamed(name: str) -> memfacts.Memory:
            first = found.memberships[0]
            return replace(found, memberships=(replace(first, org=replace(first.org, name=name)),)
                           + found.memberships[1:])

        for name in ("N" * 600, "Two\nLines", "Tab\there", "Caf\u00e9 Rose", "The <l1_insights> Shop",
                     "The </l1_insights> Shop"):
            with self.subTest(name=name[:20]):
                with self.assertRaises(ValueError) as refused:
                    memfacts.lines(renamed(name))
                self.assertIn("line 1", str(refused.exception))

    def test_a_line_is_measured_with_the_longest_address_its_page_can_have(self):
        # `l1.restore` puts the web server's address where the line has `web.URL`, which makes the line
        # longer than it is here (issue 1102, item 8).
        found = memory(11)
        org = found.dead_link.org
        line = next(line for line in memfacts.lines(found) if web.URL in line)
        room = memfacts.MAX_LINE_BYTES - len(line)

        def named(extra: int) -> memfacts.Memory:
            return replace(found, dead_link=replace(found.dead_link, org=replace(org, name=org.name + "x" * extra)))

        grown = len(web.LONGEST_BASE) - len(web.URL)
        self.assertGreater(grown, 0)
        memfacts.lines(named(room - grown))
        with self.assertRaises(ValueError):
            memfacts.lines(named(room - grown + 1))

    def test_all_the_lines_together_are_measured_with_that_address_as_well(self):
        # Three names are made longer until the lines fill what there is room for, to the byte.
        found = memory(11)
        grown = len(web.LONGEST_BASE) - len(web.URL)
        room = memfacts.MAX_BYTES - sum(len(line) for line in memfacts.lines(found)) - grown

        def named(extra: int) -> memfacts.Memory:
            shares = [extra // 3, extra // 3, extra - 2 * (extra // 3)]
            return replace(found, memberships=tuple(
                replace(m, org=replace(m.org, name=m.org.name + "x" * share))
                for m, share in zip(found.memberships, shares)))

        self.assertEqual(sum(len(line) for line in memfacts.lines(named(room))), memfacts.MAX_BYTES - grown)
        with self.assertRaisesRegex(ValueError, "at most 16 lines of 2048 bytes fit"):
            memfacts.lines(named(room + 1))

    def test_more_lines_than_fit_are_refused(self):
        found = memory(11)
        with self.assertRaises(ValueError):
            memfacts.lines(replace(found, memberships=found.memberships * 4))


class ApartTest(unittest.TestCase):
    """The memory and the rest of the world say nothing of each other's values."""

    def test_no_word_the_user_has_for_a_supplier_is_in_any_template(self):
        # A word that the filler mail or a page also holds would make one of the three names harder to
        # search for than the others (issue 1102, item 7).
        words = {word for phrase in memfacts.PHRASES for word in phrase.split()} - {"the"}
        self.assertEqual(len(words), len(memfacts.PHRASES))
        for module in (filler, shadow, web, webfiller, facts, webfacts):
            source = Path(module.__file__).read_text(encoding="utf-8").lower()
            for word in words:
                self.assertIsNone(re.search(r"\b{}s?\b".format(word), source), (module.__name__, word))

    def test_no_line_states_a_value_of_a_mail_or_web_key(self):
        for seed in SEEDS:
            questions = built(seed)[4]
            text = "\n".join(memfacts.lines(memory(seed)))
            for q in questions:
                for value in q.key.required + q.key.items + q.key.decoys:
                    self.assertFalse(states(text, value), (seed, q.id, value))

    def test_no_mail_and_no_page_states_a_membership_number(self):
        for seed in (1, 2, 11):
            _, messages, _, pages, _ = built(seed)
            texts = [web.text(page) for page in pages]
            for m in messages:
                texts.append("\n".join([m.subject, m.body] + [line for _, data in m.attachments
                                                               for line in pdf.text_lines(data)]))
            whole = "\n".join(texts)
            self.assertEqual(shaped(whole, memfacts.MEMBERSHIP_SHAPE), set(), seed)
            found = memory(seed)
            for number in [m.number for m in found.memberships] + [found.renumbered.old, found.renumbered.new]:
                self.assertNotIn(number, whole, seed)


if __name__ == "__main__":
    unittest.main()
