"""No cheap filter may set the mail that carries the facts apart from the rest of the mailbox."""
from __future__ import annotations

import re
import unittest
from collections import Counter
from datetime import date
from functools import lru_cache

from kbench import facts, mail, mbox, pdf

ANCHOR = date(2026, 12, 22)
SMALL, LARGE = 600, 5000

IDENTIFIER = re.compile(r"[A-Z]{2}-[0-9]{5}|[A-Z]{2}[0-9]-[A-Z]{3}")
WORD = re.compile(r"(?<![^\W_])(?:[a-z]+|20[0-9]{2})(?![^\W_])")  # words and years, not days or times
MOST_FREQUENT = 30
# How the subjects of the mail with facts begin; "<organisation>: " is added for each of them.
PREFIXES = ("Invoice ", "Fwd: ", "Reminder: ", "Receipt for ", "Your booking ", "About your booking ")

# What does set facts apart, and has to: filler that levelled these would state a fact a question counts.
EXCEPTIONS = {
    "an invoice number or a booking reference": "a question lists them, and any other is a wrong answer",
    "the name of a place, so also the subject 'Your booking to <place>'": "it would be a trip",
    "an amount, 'AUD 1,284.37'": "it would be a bill, or a part of a sum",
}
PLACE_WORDS = {word.lower() for place in facts.PLACES for word in place.split()}


def signal_and_filler(seed, size):
    graph = facts.build_graph(seed, ANCHOR)
    messages = mail.render_world(graph, size)
    filler = [m for m in messages if m.role in ("noise", "personal")]
    return graph, [m for m in messages if m not in filler], filler


def stems(m):
    return {word for name, _ in m.attachments
            for word in WORD.findall(IDENTIFIER.sub(" ", name.rpartition(".")[0]).lower().replace("-", " "))}


@lru_cache(maxsize=None)
def words(text):
    return frozenset(WORD.findall(IDENTIFIER.sub(" ", text).lower()))


def frequent(signal, filler, read):
    """The words most of the signal mail has, but for those that are in most filler and those of places."""
    in_filler = Counter(word for m in filler for word in read(m))
    in_signal = Counter(word for m in signal for word in read(m))
    found = [word for word in sorted(in_signal, key=lambda w: (-in_signal[w], w))
             if 2 * in_filler[word] <= len(filler) and word not in PLACE_WORDS and word != "aud"]
    return found[:MOST_FREQUENT]


def probes(graph, signal, filler):
    """(what a filter would ask for, whether a message has it)"""
    yield "has an attachment", lambda m: bool(m.attachments)
    yield "sent, with an attachment", lambda m: m.box == "sent" and bool(m.attachments)
    for word in sorted(set().union(*map(stems, signal))):
        yield "attachment name: " + word, lambda m, word=word: word in stems(m)
    organisations = [o for o in graph.orgs if o.kind != "noise"]
    for org in organisations:
        yield "sender: " + org.name, lambda m, org=org: org.email in m.sender
    for prefix in PREFIXES + tuple(o.name + ": " for o in organisations if o.kind == "utility"):
        yield "subject begins: " + prefix, lambda m, prefix=prefix: m.subject.startswith(prefix)
    for name, read in (("subject", lambda m: words(m.subject)), ("body", lambda m: words(m.body))):
        for word in frequent(signal, filler, read) + ["attached", "paid"]:
            yield "{}: {}".format(name, word), lambda m, word=word, read=read: word in read(m)


class LevelTest(unittest.TestCase):
    def tearDown(self):
        words.cache_clear()

    def test_what_selects_the_facts_selects_as_much_filler(self):
        for size, seeds in ((SMALL, range(1, 7)), (LARGE, (11,))):
            for seed in seeds:
                graph, signal, filler = signal_and_filler(seed, size)
                self.assertGreater(len(signal), 100)
                short = []
                for name, has in probes(graph, signal, filler):
                    wanted, found = sum(map(has, signal)), sum(map(has, filler))
                    if found < wanted:
                        short.append("{}: {} with facts, {} without".format(name, wanted, found))
                self.assertEqual(short, [], (size, seed))

    def test_the_probes_see_what_they_are_for(self):
        graph, signal, filler = signal_and_filler(11, SMALL)
        found = {name for name, has in probes(graph, signal, filler) if any(map(has, signal))}
        for name in ("has an attachment", "sent, with an attachment", "attachment name: bill", "attachment name: invoice",
                     "attachment name: ticket", "attachment name: 2026", "subject: bill", "body: attached",
                     "body: paid") + tuple("subject begins: " + p for p in PREFIXES):
            self.assertIn(name, found)
        self.assertEqual(len(EXCEPTIONS), 3)


class NoFactTest(unittest.TestCase):
    """Filler says nothing that would be a second answer, in its attachments either."""

    @classmethod
    def setUpClass(cls):
        cls.graph, _, cls.filler = signal_and_filler(11, LARGE)
        cls.texts = [(m, "\n".join([m.subject, m.body] + [part for name, data in m.attachments
                                                         for part in [name] + pdf.text_lines(data)]))
                     for m in cls.filler]

    def none_has(self, pattern, flags=re.IGNORECASE):
        for m, text in self.texts:
            self.assertIsNone(re.search(pattern, text, flags), text)

    def test_attachments_are_whole_pdfs_with_text(self):
        attached = [a for m in self.filler for a in m.attachments]
        self.assertTrue(700 <= len(attached) <= 1500, len(attached))
        for name, data in attached:
            self.assertRegex(name, r"^[a-z]+(?:-[a-z]+)*-20[0-9]{2}-[01][0-9]\.pdf$")
            self.assertTrue(data.startswith(b"%PDF-1.4\n"))
            self.assertGreaterEqual(len(pdf.text_lines(data)), 4)
        for m in self.filler:
            if m.attachments:
                self.assertIn("attached", m.body.lower())

    def test_no_identifier_amount_or_place(self):
        self.none_has(r"\b[a-z]{2}-?[0-9]{5}\b|\b[a-z]{2}[0-9]-?[a-z]{3}\b")
        self.none_has(r"\bAUD\b|[$\u20ac\u00a3]|[0-9][.,][0-9]|amount")
        self.none_has(r"\b(?:{})\b".format("|".join(map(re.escape, facts.PLACES))))

    def test_nothing_was_booked_invoiced_owed_or_paid(self):
        self.none_has(r"\b(?:i|we|you)(?: have| had|'ve)? (?:just )?(?:book|booked|paid|owe|owed|reserved|invoiced|billed)\b")
        self.none_has(r"\byour (?:new |latest |last |most recent |next )?(?:bill|invoice|ticket|tickets|trip|journey)\b")
        self.none_has(r"\b(?:bill|invoice)s? (?:is|are|was|were) (?:due|overdue|unpaid|outstanding|now)\b")
        self.none_has(r"\bbooking (?:is|was) (?:confirmed|on file)\b|payment (?:is|was) (?:due|received)\b")

    def test_a_fact_organisation_is_named_only_in_its_own_mail(self):
        names = {o.name: o.email for o in self.graph.orgs if o.kind != "noise"}
        senders = set()
        for m, text in self.texts:
            for name, email in names.items():
                if name in text or email in m.sender:
                    self.assertIn(email, m.sender, text)
                    senders.add(name)
        self.assertEqual(senders, set(names))

    def test_every_filler_mail_can_be_written(self):
        for m in self.filler:
            mbox.render(m)
            self.assertNotRegex(m.subject + m.body, r"[{}]")


if __name__ == "__main__":
    unittest.main()
