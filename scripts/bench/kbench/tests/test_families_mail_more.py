"""The two mail families that generator version 7 added: `paid` and `passed_on`."""
from __future__ import annotations

import unittest
from dataclasses import replace
from datetime import date

from kbench import facts, mail, pdf, score
from kbench.facts import INVOICE_SHAPE
from kbench.families import ANSWER_RULE, Unsatisfiable, Value, check_key
from kbench.families import mail as families
from kbench.forms import fmt_amount

ANCHOR = date(2026, 12, 22)
SIZE = 600
SEEDS = range(1, 41)

_BUILT: dict = {}


def built(seed: int) -> tuple:
    """(graph, messages by id, questions by id) of a seed's first graph, built once."""
    if seed not in _BUILT:
        graph = facts.build_graph(seed, ANCHOR)
        messages = mail.render_world(graph, SIZE)
        asked = {q.id: q for q in (families.paid(graph), families.passed_on(graph))}
        _BUILT[seed] = (graph, {m.message_id: m for m in messages}, asked)
    return _BUILT[seed]


def judged(q, answer: str) -> str:
    return score.verdict(answer, q.key, "completed")


def received(graph) -> list:
    return [i for i in graph.invoices if i.direction == "received"]


class PaidTest(unittest.TestCase):
    ID = "mail.paid"

    def test_it_lists_the_received_invoices_that_have_a_receipt(self):
        for seed in SEEDS:
            graph, by_id, asked = built(seed)
            q = asked[self.ID]
            paid = [i for i in received(graph) if i.paid_on]
            self.assertEqual(q.text, "List the invoice numbers of the invoices I received that have since been "
                             "paid. " + ANSWER_RULE, seed)
            self.assertEqual((q.skill, q.family, q.split, q.quick), ("mail", self.ID, "dev", False))
            self.assertEqual({v.value for v in q.key.items}, {i.number for i in paid}, seed)
            self.assertEqual(q.key.required, ())
            self.assertEqual(q.key.shapes, (INVOICE_SHAPE,))
            # Every other invoice of the world is wrong: the unpaid ones, and those the user sent.
            others = {i.number for i in graph.invoices} - {i.number for i in paid}
            self.assertEqual({v.value for v in q.key.decoys}, others, seed)
            self.assertTrue(any(i.direction == "sent" and i.number in others for i in graph.invoices), seed)
            check_key(q, set(by_id))

    def test_the_invoice_that_was_reminded_and_then_paid_is_on_the_list(self):
        # The trap of the spec: a reminder, and a later receipt for the same invoice.
        for seed in SEEDS:
            graph, _, asked = built(seed)
            reminded = [i.number for i in received(graph) if i.reminder_on and i.paid_on]
            self.assertTrue(reminded, seed)
            self.assertLessEqual(set(reminded), {v.value for v in asked[self.ID].key.items}, seed)

    def test_it_rests_on_the_receipts_and_each_names_its_invoice(self):
        for seed in SEEDS:
            graph, by_id, asked = built(seed)
            q = asked[self.ID]
            numbers = sorted(v.value for v in q.key.items)
            self.assertEqual(sorted(q.evidence), sorted(mail.msg_id("invoice_receipt", n) for n in numbers), seed)
            for number in numbers:
                message = by_id[mail.msg_id("invoice_receipt", number)]
                self.assertEqual(message.subject, "Receipt for invoice " + number)
                self.assertIn("has been paid", message.body)

    def test_all_is_right_half_is_partial_and_a_sent_one_is_wrong(self):
        graph, _, asked = built(11)
        q = asked[self.ID]
        numbers = sorted(v.value for v in q.key.items)
        self.assertEqual(len(numbers), 4)
        self.assertEqual(judged(q, "Paid: " + ", ".join(numbers) + "."), "right")
        self.assertEqual(judged(q, "Paid: " + ", ".join(numbers[:2]) + "."), "partial")
        self.assertEqual(judged(q, "Paid: " + numbers[0] + "."), "incomplete")
        sent = next(i.number for i in graph.invoices if i.direction == "sent")
        self.assertEqual(judged(q, "Paid: " + ", ".join(numbers + [sent]) + "."), "wrong")
        self.assertEqual(judged(q, "Paid: " + ", ".join(numbers) + " and ZZ-00000."), "wrong")

    def test_a_graph_without_a_paid_invoice_gives_no_question(self):
        graph, _, _ = built(11)
        unpaid = replace(graph, invoices=tuple(replace(i, paid_on=None) for i in graph.invoices))
        with self.assertRaisesRegex(Unsatisfiable, r"mail\.paid: no received invoice has been paid"):
            families.paid(unpaid)


class PassedOnTest(unittest.TestCase):
    ID = "mail.passed_on"

    def parts(self, graph, q):
        """(the invoice that was passed on, the person the question names and that person's place among
        those who passed it on)."""
        (inv,) = [i for i in graph.invoices if i.forwarded_by]
        (place,) = [n for n, person in enumerate(inv.forwarded_by) if q.text.startswith(person.name + " ")]
        return inv, inv.forwarded_by[place], place

    def test_it_asks_for_the_total_of_the_invoice_a_contact_passed_on(self):
        for seed in SEEDS:
            graph, by_id, asked = built(seed)
            q = asked[self.ID]
            inv, person, _ = self.parts(graph, q)
            self.assertEqual(q.text, "{} passed an invoice on to me. What is its total? {}".format(
                person.name, ANSWER_RULE), seed)
            self.assertEqual((q.skill, q.family, q.split, q.quick), ("mail", self.ID, "test", False))
            self.assertEqual(q.key.required, (Value("amount", inv.total_cents),), seed)
            # Wrong: the same sender's other invoices, which a search for the sender finds as well.
            others = {i.total_cents for i in received(graph) if i.org == inv.org and i.number != inv.number}
            self.assertTrue(others, seed)
            self.assertEqual({v.value for v in q.key.decoys}, others, seed)
            self.assertEqual((q.key.items, q.key.shapes), ((), ()))
            # The question names neither the invoice nor its sender.
            self.assertNotIn(inv.number, q.text)
            self.assertNotIn(inv.org.name, q.text)
            check_key(q, set(by_id))

    def test_it_rests_on_that_persons_message_and_only_the_pdf_states_the_total(self):
        for seed in SEEDS:
            graph, by_id, asked = built(seed)
            q = asked[self.ID]
            inv, person, place = self.parts(graph, q)
            self.assertEqual(q.evidence, (mail.msg_id("invoice_fwd", inv.number, place),), seed)
            message = by_id[q.evidence[0]]
            self.assertIn(person.name, message.sender)
            (attached,) = message.attachments
            self.assertIn("Total: " + fmt_amount(inv.total_cents), pdf.text_lines(attached[1]))
            # No body or subject of the whole mailbox states it: it has to be read from a PDF.
            stated = fmt_amount(inv.total_cents)
            self.assertFalse(any(stated in m.body or stated in m.subject for m in by_id.values()), seed)

    def test_the_seed_decides_which_of_the_two_is_named(self):
        places = {self.parts(built(seed)[0], built(seed)[2][self.ID])[2] for seed in SEEDS}
        self.assertEqual(places, {0, 1})

    def test_the_total_is_right_and_another_invoice_of_the_sender_is_wrong(self):
        graph, _, asked = built(11)
        q = asked[self.ID]
        inv, _, _ = self.parts(graph, q)
        self.assertEqual(judged(q, "Its total is {}.".format(fmt_amount(inv.total_cents))), "right")
        for decoy in q.key.decoys:
            self.assertEqual(judged(q, "Its total is {}.".format(fmt_amount(decoy.value))), "wrong")
        self.assertEqual(judged(q, "It is invoice {}.".format(inv.number)), "incomplete")

    def test_no_invoice_passed_on_or_a_twin_total_gives_no_question(self):
        graph, _, _ = built(11)
        nobody = replace(graph, invoices=tuple(replace(i, forwarded_by=()) for i in graph.invoices))
        with self.assertRaisesRegex(Unsatisfiable, r"mail\.passed_on: no invoice was passed on"):
            families.passed_on(nobody)
        (inv,) = [i for i in graph.invoices if i.forwarded_by]
        twins = replace(graph, invoices=tuple(
            replace(i, total_cents=inv.total_cents) if i.org == inv.org else i for i in graph.invoices))
        with self.assertRaisesRegex(Unsatisfiable, r"mail\.passed_on: no invoice was passed on"):
            families.passed_on(twins)


class TogetherTest(unittest.TestCase):
    def test_the_two_are_asked_after_the_eight_and_the_eight_are_what_they_were(self):
        graph, by_id, asked = built(11)
        questions = families.instantiate(graph, list(by_id.values()))
        self.assertEqual([q.id for q in questions][8:], ["mail.paid", "mail.passed_on"])
        self.assertEqual(questions[8:], [asked["mail.paid"], asked["mail.passed_on"]])

    def test_another_attempt_of_the_graph_can_give_other_questions(self):
        first = built(11)[2]
        other = facts.build_graph(11, ANCHOR, 1)
        self.assertNotEqual((families.paid(other), families.passed_on(other)),
                            (first["mail.paid"], first["mail.passed_on"]))


if __name__ == "__main__":
    unittest.main()
