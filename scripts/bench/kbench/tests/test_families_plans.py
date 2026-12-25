"""The plans questions and their answer keys: what holds for all ten, and the five of version 6, each
recomputed here by another route."""
from __future__ import annotations

import re
import unittest
from dataclasses import replace
from datetime import date

from kbench import facts, memfacts, pdf, score, web, world
from kbench.families import ANSWER_RULE, Unsatisfiable, Value, check_key
from kbench.families import plans as families
from kbench.forms import fmt_amount, fmt_date
from kbench.mail import msg_id
from kbench.normalise import states

ANCHOR = date(2026, 12, 22)
SIZE = 600
SEEDS = range(1, 26)

# id -> (split, in the quick size), in the order the questions are asked.
ASKED = {
    "plans.mail_then_web": ("dev", True),
    "plans.memory_then_mail": ("dev", True),
    "plans.first_plan_fails": ("dev", True),
    "plans.total_several": ("dev", False),
    "plans.pdf_against_page": ("test", False),
    "plans.memory_then_web": ("dev", False),
    "plans.web_then_mail": ("dev", False),
    "plans.discounted_item": ("dev", False),
    "plans.three_sources": ("test", False),
    "plans.alias_total": ("test", False),
}
# The families whose key is an amount worked out from what the world states, and never stated itself.
# `memory_then_mail` wants an invoice's total as it is stated, `web_then_mail` a date.
DERIVED = [ident for ident in ASKED if ident not in ("plans.memory_then_mail", "plans.web_then_mail")]
WORDS = {"five": 5, "six": 6, "seven": 7, "eight": 8}

_BUILT: dict = {}


class Built:
    """One seed's world and the plans questions of the first memory that gives every one of them."""

    def __init__(self, seed: int) -> None:
        self.seed = seed
        found = world.build(seed, ANCHOR, SIZE)
        self.graph, self.messages, self.web = found.graph, found.messages, found.web
        self.pages = {p.path: p for p in found.pages}
        self.by_id = {m.message_id: m for m in self.messages}
        # The pages that the web questions rest on.
        self.taken = frozenset(path for q in found.questions if q.skill == "web" for path in q.evidence)
        self.memory, self.asked = self.first(0)
        self.lines = memfacts.lines(self.memory)
        self.q = {q.id: q for q in self.asked}
        self.tariff = {t.org.key: t for t in self.web.tariffs}

    def ask(self, memory, taken=None) -> list:
        return families.instantiate(self.graph, self.messages, self.web, list(self.pages.values()), memory,
                                    self.taken if taken is None else taken)

    def first(self, attempt: int) -> tuple:
        """(memory, questions) of the first memory from this attempt on that gives every question."""
        for number in range(attempt, attempt + 50):
            memory = memfacts.build(self.graph, self.web, number)
            try:
                return memory, self.ask(memory)
            except Unsatisfiable:
                continue
        raise AssertionError("seed {}: no memory gives the plans questions".format(self.seed))

    def known(self) -> set:
        return set(self.by_id) | set(self.pages) | {"l1:{}".format(n) for n in range(len(self.lines))}

    def mail_text(self, message_id: str) -> str:
        """What a message says: its body, and the lines of every PDF attached to it."""
        message = self.by_id[message_id]
        return "\n".join([message.body] + [line for _, data in message.attachments for line in pdf.text_lines(data)])

    def received(self, org=None) -> list:
        return [i for i in self.graph.invoices if i.direction == "received" and org in (None, i.org)]

    def invoice(self, number: str):
        return next(i for i in self.graph.invoices if i.number == number)

    def stated(self) -> set:
        """Every amount a page, an invoice or a bill of this world states."""
        found = {price.cents for tariff in self.web.tariffs for price in tariff.prices}
        found |= {bill.amount_cents for bill in self.graph.bills}
        for inv in self.graph.invoices:
            found |= {inv.total_cents} | {line.cents for line in inv.lines}
        return found


def built(seed: int) -> Built:
    if seed not in _BUILT:
        _BUILT[seed] = Built(seed)
    return _BUILT[seed]


def worlds():
    return [(seed, built(seed)) for seed in SEEDS]


def amounts(cents) -> set:
    return {Value("amount", c) for c in cents}


def said(value: Value) -> str:
    """A value as an answer would write it."""
    return fmt_amount(value.value) if value.kind == "amount" else fmt_date(date.fromisoformat(value.value))


def judged(q, answer: str) -> str:
    return score.judge({"answer": answer, "state": "completed", "tool_calls": {}}, q.key, q.skill)


def number_in(text: str) -> str:
    return re.search(r"\b[A-Z]{2}-[0-9]{5}\b", text).group()


def org_in(found: Built, text: str, kind: str):
    """The one organisation of a kind that a question names."""
    (org,) = [o for o in found.graph.orgs if o.kind == kind and o.name in text]
    return org


class AllFamiliesTest(unittest.TestCase):
    def test_ten_questions_in_order_with_their_splits(self):
        for seed, found in worlds():
            self.assertEqual([q.id for q in found.asked], list(ASKED), seed)
            for q in found.asked:
                self.assertEqual((q.skill, q.family, q.split, q.quick), ("plans", q.id) + ASKED[q.id], seed)
                self.assertTrue(q.text.endswith("? " + ANSWER_RULE), q.text)

    def test_every_key_keeps_the_rules_and_rests_on_what_the_world_has(self):
        for seed, found in worlds():
            for q in found.asked:
                check_key(q, found.known())
                self.assertTrue(q.evidence, q.id)
                self.assertLessEqual(set(q.evidence), found.known(), q.id)

    def test_the_required_value_is_right_and_any_decoy_is_wrong(self):
        for seed, found in worlds():
            for q in found.asked:
                (wanted,) = q.key.required
                self.assertEqual(judged(q, "It is {}.".format(said(wanted))), "right", (seed, q.id))
                self.assertTrue(q.key.decoys, (seed, q.id))
                for decoy in q.key.decoys:
                    self.assertEqual(judged(q, "It is {}.".format(said(decoy))), "wrong",
                                     (seed, q.id, decoy))

    def test_no_worked_out_value_is_whole_or_an_amount_the_world_states(self):
        # A careful answer shows its working ("AUD 310.40 + AUD 41.15 = AUD 351.55"), so nothing it may
        # quote on the way can be a value of the key.
        for seed, found in worlds():
            stated = found.stated()
            for ident in DERIVED:
                key = found.q[ident].key
                for value in key.required + key.decoys:
                    self.assertEqual(value.kind, "amount")
                    self.assertTrue(value.value % 100, (seed, ident, value))
                    self.assertNotIn(value.value, stated, (seed, ident))

    def test_no_question_states_a_value_of_its_own_key(self):
        for seed, found in worlds():
            for q in found.asked:
                for value in q.key.required + q.key.decoys:
                    self.assertFalse(states(q.text, value), (seed, q.id, value))

    def test_a_value_that_the_world_comes_to_state_is_no_longer_in_a_key(self):
        # One more bill, from an organisation no question is about, for exactly a value of the key:
        # the family must now choose otherwise, or refuse.
        found = built(11)
        sender = facts.Org("elsewhere", "Elsewhere Ltd", "billing@elsewhere.example.org", "noise")
        for ident, family in zip(ASKED, families._FAMILIES):
            if ident not in DERIVED:
                continue
            key = found.q[ident].key
            for value in key.required + key.decoys[:1]:
                bill = facts.Bill(sender, ANCHOR, value.value, True)
                graph = replace(found.graph, bills=found.graph.bills + (bill,))
                try:
                    again = family(graph, found.web, found.memory, found.taken)
                except Unsatisfiable:
                    continue
                self.assertNotIn(value, again.key.required + again.key.decoys, ident)

    def test_the_same_world_gives_the_same_questions_and_another_memory_other_ones(self):
        found = built(11)
        self.assertEqual(found.ask(found.memory), found.asked)
        _, other = found.first(found.memory.attempt + 1)
        self.assertNotEqual(other, found.asked)


class MailThenWebTest(unittest.TestCase):
    ID = "plans.mail_then_web"

    def test_the_sum_wanted_is_the_invoices_total_and_the_current_price(self):
        for seed, found in worlds():
            q = found.q[self.ID]
            inv = found.invoice(number_in(q.text))
            tariff = found.tariff[inv.org.key]
            self.assertEqual(inv.direction, "received", seed)
            self.assertEqual(q.text, "Add {}'s current {} to the total of invoice {}: what is the sum? {}".format(
                inv.org.name, tariff.item, inv.number, ANSWER_RULE))
            older, current = tariff.prices[:-1], tariff.prices[-1]
            self.assertEqual(set(q.key.required), amounts([inv.total_cents + current.cents]), seed)
            self.assertEqual(set(q.key.decoys), amounts(inv.total_cents + p.cents for p in older), seed)

    def test_the_invoices_message_states_the_total_and_the_price_page_the_price(self):
        for seed, found in worlds():
            q = found.q[self.ID]
            inv = found.invoice(number_in(q.text))
            self.assertEqual(q.evidence, (msg_id("invoice", inv.number), web.prices_path(inv.org.key)), seed)
            self.assertIn("Total: " + fmt_amount(inv.total_cents), found.mail_text(q.evidence[0]))
            current = found.tariff[inv.org.key].prices[-1]
            self.assertIn(fmt_amount(current.cents), web.text(found.pages[q.evidence[1]]))


class MemoryThenMailTest(unittest.TestCase):
    ID = "plans.memory_then_mail"

    def alias(self, found: Built, q):
        (alias,) = [a for a in found.memory.aliases if "from {}?".format(a.phrase) in q.text]
        return alias

    def newest(self, found: Built, org):
        return max(found.received(org), key=lambda i: i.issued)

    def test_the_total_wanted_is_of_the_newest_invoice_of_the_supplier_the_phrase_means(self):
        for seed, found in worlds():
            q = found.q[self.ID]
            alias = self.alias(found, q)
            mine = sorted(found.received(alias.org), key=lambda i: i.issued)
            self.assertGreater(len(mine), 1, seed)
            # One day decides which is the most recent, and no forwarded copy arrives after it.
            self.assertLess(mine[-2].issued, mine[-1].issued, seed)
            self.assertFalse(any(i.forwarded_by for i in mine), seed)
            self.assertEqual(set(q.key.required), amounts([mine[-1].total_cents]), seed)
            # The newest invoices of the other two suppliers, unless one of them was passed on.
            others = [self.newest(found, a.org) for a in found.memory.aliases if a != alias]
            self.assertEqual(len(others), 2)
            others = [i.total_cents for i in others if not i.forwarded_by]
            self.assertEqual(set(q.key.decoys), amounts([i.total_cents for i in mine[:-1]] + others), seed)

    def test_the_total_of_an_invoice_that_was_passed_on_is_not_listed_as_wrong(self):
        # `mail.passed_on` wants that total. Were it wrong here, the two keys would clash in every
        # memory that has a name for the supplier.
        found = built(11)
        q = found.q[self.ID]
        alias = self.alias(found, q)
        newest = next(i for i in (self.newest(found, a.org) for a in found.memory.aliases if a != alias)
                      if not i.forwarded_by)
        self.assertIn(Value("amount", newest.total_cents), q.key.decoys)
        graph = replace(found.graph, invoices=tuple(
            replace(i, forwarded_by=(found.graph.contacts[0],)) if i.number == newest.number else i
            for i in found.graph.invoices))
        again = families.memory_then_mail(graph, found.web, found.memory, found.taken)
        self.assertEqual((again.text, again.key.required), (q.text, q.key.required))
        self.assertEqual(set(again.key.decoys), set(q.key.decoys) - amounts([newest.total_cents]))

    def test_only_the_memory_line_says_whom_the_phrase_means(self):
        for seed, found in worlds():
            q = found.q[self.ID]
            alias = self.alias(found, q)
            self.assertNotIn(alias.org.name, q.text, seed)
            line, message = q.evidence
            self.assertEqual(line, memfacts.line_ids(found.memory)["alias:" + alias.org.key])
            self.assertIn(alias.org.name, found.lines[int(line[3:])])
            self.assertIn(alias.phrase, found.lines[int(line[3:])])
            newest = self.newest(found, alias.org)
            self.assertEqual(message, msg_id("invoice", newest.number))
            self.assertIn("Total: " + fmt_amount(newest.total_cents), found.mail_text(message))


    def test_two_invoices_of_one_day_leave_no_most_recent_one_to_ask_for(self):
        found = built(11)
        newest = {}
        for alias in found.memory.aliases:
            newest[alias.org] = max(i.issued for i in found.received(alias.org))
        # Every invoice of a supplier the user has a name for, moved to the day of its newest.
        graph = replace(found.graph, invoices=tuple(
            replace(i, issued=newest[i.org]) if i.direction == "received" and i.org in newest else i
            for i in found.graph.invoices))
        with self.assertRaisesRegex(Unsatisfiable, "plans.memory_then_mail"):
            families.memory_then_mail(graph, found.web, found.memory, found.taken)


class FirstPlanFailsTest(unittest.TestCase):
    ID = "plans.first_plan_fails"
    UNITS = re.compile(r"in total for ([0-9]) ")

    def test_it_asks_what_several_units_cost_at_the_organisation_of_the_dead_link(self):
        for seed, found in worlds():
            q = found.q[self.ID]
            org = found.memory.dead_link.org
            tariff = found.tariff[org.key]
            units = int(self.UNITS.search(q.text).group(1))
            self.assertTrue(2 <= units <= 9, seed)
            self.assertEqual(q.text, "At its current price, what does {} charge in total for {} {}s? {}".format(
                org.name, units, tariff.unit, ANSWER_RULE))
            self.assertEqual(set(q.key.required), amounts([units * tariff.prices[-1].cents]), seed)
            self.assertEqual(set(q.key.decoys), amounts(units * p.cents for p in tariff.prices[:-1]), seed)

    def test_it_rests_on_the_dead_links_line_and_on_a_page_that_exists(self):
        for seed, found in worlds():
            q = found.q[self.ID]
            dead = found.memory.dead_link
            line, page = q.evidence
            self.assertEqual(line, memfacts.line_ids(found.memory)["dead_link"])
            self.assertIn(dead.path, found.lines[int(line[3:])])
            self.assertEqual(page, web.prices_path(dead.org.key))
            self.assertIn(fmt_amount(found.tariff[dead.org.key].prices[-1].cents), web.text(found.pages[page]))
            # The address in memory is of no page: the first plan, to fetch it, must fail.
            self.assertNotIn(dead.path, found.pages, seed)

    def test_it_never_asks_for_a_number_of_units_that_costs_a_whole_amount(self):
        found = built(11)
        org = found.memory.dead_link.org
        # Prices of so many dollars and fifty cents: every even number of units costs a whole amount.
        tariffs = tuple(
            replace(t, prices=tuple(replace(p, cents=p.cents - p.cents % 100 + 50) for p in t.prices))
            if t.org == org else t for t in found.web.tariffs)
        for attempt in range(20):  # another attempt draws from another stream
            q = families.first_plan_fails(found.graph, replace(found.web, tariffs=tariffs),
                                          replace(found.memory, attempt=attempt), found.taken)
            self.assertEqual(int(self.UNITS.search(q.text).group(1)) % 2, 1, attempt)
            self.assertTrue(all(v.value % 100 for v in q.key.required + q.key.decoys), attempt)

    def test_it_is_refused_when_a_web_question_rests_on_the_same_price_page(self):
        found = built(11)
        page = web.prices_path(found.memory.dead_link.org.key)
        with self.assertRaisesRegex(Unsatisfiable, "plans.first_plan_fails"):
            found.ask(found.memory, found.taken | {page})

    def test_no_web_question_of_the_world_rests_on_its_price_page(self):
        for seed, found in worlds():
            self.assertNotIn(found.q[self.ID].evidence[1], found.taken, seed)


class TotalSeveralTest(unittest.TestCase):
    ID = "plans.total_several"
    ASKS = re.compile(r"What do my ([a-z]+) most recent (.+) bills add up to\? ")

    def parts(self, found: Built, q):
        word, name = self.ASKS.match(q.text).groups()
        org = org_in(found, name, "utility")
        self.assertEqual(org.name, name)
        # Newest first, sorted here and not by the family.
        bills = sorted((b for b in found.graph.bills if b.org == org), key=lambda b: b.issued, reverse=True)
        return WORDS[word], bills

    def test_the_sum_wanted_is_of_that_many_newest_bills(self):
        for seed, found in worlds():
            q = found.q[self.ID]
            count, bills = self.parts(found, q)

            def total(some):
                return sum(b.amount_cents for b in some)

            self.assertEqual(set(q.key.required), amounts([total(bills[:count])]), seed)
            # One bill too many, and as many without the newest. One too few is no wrong value: it is
            # what a right answer has added up before its last bill (issue 1104).
            self.assertEqual(set(q.key.decoys), amounts(
                [total(bills[:count + 1]), total(bills[1:count + 1])]), seed)
            self.assertEqual(len(q.key.decoys), 2, seed)

    def test_an_answer_that_shows_its_running_totals_is_right(self):
        # Issue 1104: whichever end the bills are added from, no sum on the way is a listed wrong value.
        for seed, found in worlds():
            q = found.q[self.ID]
            count, bills = self.parts(found, q)
            wanted = bills[:count]
            total = sum(b.amount_cents for b in wanted)
            self.assertEqual(judged(q, "They add up to {}.".format(fmt_amount(total))), "right", seed)
            for order in (wanted, wanted[::-1]):
                running, shown = 0, []
                for bill in order:
                    running += bill.amount_cents
                    shown.append(fmt_amount(running))
                self.assertEqual(judged(q, "Running total: {}.".format(", then ".join(shown))), "right", seed)
            short = "They add up to {}.".format(fmt_amount(total - wanted[-1].amount_cents))
            self.assertEqual(judged(q, short), "incomplete", seed)

    def test_every_bill_of_the_sum_is_a_message_that_states_its_amount(self):
        for seed, found in worlds():
            q = found.q[self.ID]
            count, bills = self.parts(found, q)
            self.assertEqual(len(q.evidence), count, seed)
            for bill, message in zip(bills, q.evidence):
                self.assertEqual(message, msg_id("bill", "{}/{:%Y-%m}".format(bill.org.key, bill.issued)), seed)
                self.assertIn("Amount due: " + fmt_amount(bill.amount_cents), found.mail_text(message))

    def test_the_seed_decides_how_many_bills_and_whose(self):
        counts, names = set(), set()
        for seed, found in worlds():
            word, name = self.ASKS.match(found.q[self.ID].text).groups()
            counts.add(word)
            names.add(name)
        self.assertEqual(counts, set(WORDS))
        self.assertGreater(len(names), 3)


class PdfAgainstPageTest(unittest.TestCase):
    ID = "plans.pdf_against_page"
    ITEM = re.compile(r'its item "([^"]+)" and ')

    def parts(self, found: Built, q):
        inv = found.invoice(number_in(q.text))
        (line,) = [x for x in inv.lines if x.desc == self.ITEM.search(q.text).group(1)]
        return inv, line, found.tariff[inv.org.key]

    def test_the_difference_wanted_is_between_the_pdfs_item_and_the_current_price(self):
        for seed, found in worlds():
            q = found.q[self.ID]
            inv, line, tariff = self.parts(found, q)
            self.assertEqual(inv.direction, "received", seed)
            self.assertEqual(q.text, 'Invoice {0} from {1} has a PDF attached. What is the difference between its '
                             'item "{2}" and {1}\'s current {3}? {4}'.format(
                                 inv.number, inv.org.name, line.desc, tariff.item, ANSWER_RULE))
            older, current = tariff.prices[:-1], tariff.prices[-1]
            self.assertEqual(set(q.key.required), amounts([abs(line.cents - current.cents)]), seed)
            self.assertEqual(set(q.key.decoys), amounts(abs(line.cents - p.cents) for p in older), seed)
            self.assertEqual(len(q.key.decoys), 2, seed)

    def test_the_pdf_states_the_item_and_the_price_page_the_price(self):
        for seed, found in worlds():
            q = found.q[self.ID]
            inv, line, tariff = self.parts(found, q)
            self.assertEqual(q.evidence, (msg_id("invoice", inv.number), web.prices_path(inv.org.key)), seed)
            message = found.by_id[q.evidence[0]]
            # Only the PDF states the item: the message's own text does not.
            self.assertNotIn(line.desc, message.body, seed)
            self.assertIn("{}: {}".format(line.desc, fmt_amount(line.cents)), found.mail_text(q.evidence[0]))
            self.assertIn(fmt_amount(tariff.prices[-1].cents), web.text(found.pages[q.evidence[1]]))


if __name__ == "__main__":
    unittest.main()
