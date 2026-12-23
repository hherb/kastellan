"""No cheap filter may set the mail that carries the facts apart from the rest of the mailbox."""
from __future__ import annotations

import re
import unittest
from collections import Counter
from datetime import date
from functools import lru_cache

from kbench import facts, forms, mail, mbox, pdf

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
    "the name of a place": "it would be a trip",
    "the digits of an amount, 'AUD 1,284.37'": "it would be a bill, or a part of a sum",
    "the day in a full date": "a shadow states another day of the same month, never a date of the facts",
}
PLACE_WORDS = {word.lower() for place in facts.PLACES for word in place.split()}
PLACE = re.compile(r"\b(?:{})\b".format("|".join(sorted(map(re.escape, facts.PLACES), key=len, reverse=True))))
AMOUNT = re.compile(r"(?<=AUD )[0-9][0-9,]*\.[0-9]{2}")  # its digits; "AUD" is a word like any other
FULL_DATE = re.compile(r"\b[0-9]{1,2} ((?:" + "|".join(forms.MONTHS) + r") [0-9]{4})\b")
VALUE = "\x00"  # stands for a value of the first three exceptions
LONGEST_PHRASE = 3  # words


def blank(found):
    """How a shadow leaves a value out: "_" for each of its letters and digits."""
    return re.sub("[A-Za-z0-9]", "_", found.group())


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


def phrases(text):
    """Every run of one to three words in the text, in lower case, but for those that hold a value.

    The day of a full date reads "0", whichever day it is. The mail server searches for a phrase word by
    word and takes numbers for words, so this is what one quoted phrase can select.
    """
    text = AMOUNT.sub(VALUE, PLACE.sub(VALUE, IDENTIFIER.sub(VALUE, FULL_DATE.sub(r"0 \1", text))))
    found = re.findall(r"[a-z]+|[0-9]+|" + VALUE, text.lower())
    runs = (found[i:i + n] for n in range(1, LONGEST_PHRASE + 1) for i in range(len(found) - n + 1))
    return {" ".join(run) for run in runs if VALUE not in run}


def name_parts(m):
    """Every part of the names of a message's attachments that holds nothing of an identifier, in lower case."""
    pieces = [piece.lower() for name, _ in m.attachments for piece in IDENTIFIER.split(name)]
    return {piece[i:j] for piece in pieces for i in range(len(piece)) for j in range(i + 1, len(piece) + 1)}


def frequent(signal, filler, read):
    """The words most of the signal mail has, but for those that are in most filler and those of places."""
    in_filler = Counter(word for m in filler for word in read(m))
    in_signal = Counter(word for m in signal for word in read(m))
    found = [word for word in sorted(in_signal, key=lambda w: (-in_signal[w], w))
             if 2 * in_filler[word] <= len(filler) and word not in PLACE_WORDS]
    return found[:MOST_FREQUENT]


def probes(graph, signal, filler):
    """(what a filter would ask for, whether a message has it)"""
    yield "has an attachment", lambda m: bool(m.attachments)
    yield "sent, with an attachment", lambda m: m.box == "sent" and bool(m.attachments)
    for word in sorted(set().union(*map(stems, signal))):
        yield "attachment name: " + word, lambda m, word=word: word in stems(m)
    organisations = [o for o in graph.orgs if o.kind != "noise"]
    for who in organisations + list(graph.contacts):
        yield "sender: " + who.name, lambda m, who=who: who.email in m.sender
        yield "to: " + who.name, lambda m, who=who: who.email in m.to
    for prefix in PREFIXES + tuple(o.name + ": " for o in organisations if o.kind == "utility"):
        yield "subject begins: " + prefix, lambda m, prefix=prefix: m.subject.startswith(prefix)
    for name, read in (("subject", lambda m: words(m.subject)), ("body", lambda m: words(m.body))):
        for word in frequent(signal, filler, read) + ["attached", "paid", "aud"]:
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

    def test_every_phrase_of_the_facts_is_in_as_much_filler(self):
        """Subject and body are searched as they stand, so each is looked at by itself."""
        for size, seeds in ((SMALL, range(1, 7)), (LARGE, (11,))):
            for seed in seeds:
                _, signal, filler = signal_and_filler(seed, size)
                for part in ("subject", "body"):
                    with_facts = Counter(p for m in signal for p in phrases(getattr(m, part)))
                    without = Counter(p for m in filler for p in phrases(getattr(m, part)) if p in with_facts)
                    self.assertGreater(len(with_facts), 100)
                    short = sorted(p for p, count in with_facts.items() if without[p] < count)
                    self.assertEqual(short, [], (size, seed, part))

    def test_a_phrase_is_made_of_words_and_holds_no_value(self):
        found = phrases("Invoice HB-22914 from Kestrel Tiling is due by 14 October 2026: AUD 5.07, to Port Ellery")
        self.assertLessEqual({"invoice", "from kestrel tiling", "is due by", "due by 0", "0 october 2026", "to"}, found)
        self.assertFalse([p for p in found if re.search("hb|22914|14|5|07|port|ellery|\x00", p)])
        self.assertNotIn("invoice from", found)  # a value stood between the two

    def test_a_part_of_an_attachments_name_selects_as_much_filler(self):
        """The mail server finds an attachment by any part of its name."""
        for size, seeds in ((SMALL, range(1, 7)), (LARGE, (11,))):
            for seed in seeds:
                _, signal, filler = signal_and_filler(seed, size)
                parts = set().union(*map(name_parts, signal))
                self.assertIn("bill-2", parts)
                self.assertIn("invoice-", parts)

                def count(messages, part):
                    # A part of an identifier selects by the identifier, which is an exception.
                    return sum(any(part in IDENTIFIER.sub(" ", name).lower() for name, _ in m.attachments)
                               for m in messages)

                names = [m for m in filler if m.attachments]
                short = sorted(part for part in parts if count(names, part) < count(signal, part))
                self.assertEqual(short, [], (size, seed))

    def test_a_whole_word_of_an_attachments_name_selects_as_much_filler(self):
        """In a search for text, the mail server takes "bill-2026-11.pdf" for one word and does not find
        it inside "a-bill-2026-11.pdf" (seen with Postgres's `simple` configuration, 2026-12-23). A space
        ends a word."""
        def whole(m):
            return {word.lower() for name, _ in m.attachments for word in name.split() if not IDENTIFIER.search(word)}

        for size, seeds in ((SMALL, range(1, 7)), (LARGE, (11,))):
            for seed in seeds:
                _, signal, filler = signal_and_filler(seed, size)
                wanted = Counter(word for m in signal for word in whole(m))
                found = Counter(word for m in filler for word in whole(m))
                self.assertIn("bill-2026-11.pdf", wanted)
                self.assertEqual(sorted(word for word in wanted if found[word] < wanted[word]), [], (size, seed))

    def test_a_span_of_dates_selects_as_much_filler(self):
        """Everything before a day, everything after it, and every single day."""
        for size, seeds in ((SMALL, range(1, 7)), (LARGE, (11,))):
            for seed in seeds:
                graph, signal, filler = signal_and_filler(seed, size)
                with_facts = Counter((graph.anchor - m.when.date()).days for m in signal)
                without = Counter((graph.anchor - m.when.date()).days for m in filler)
                oldest = max(max(with_facts), max(without))
                self.assertGreater(max(with_facts), 500)
                short = []
                for age in range(oldest + 1):
                    for name, ages in (("before", range(age, oldest + 1)), ("after", range(age + 1)),
                                       ("on the day", (age,))):
                        wanted, found = (sum(count[a] for a in ages) for count in (with_facts, without))
                        if found < wanted:
                            short.append("{} {} days ago: {} with facts, {} without".format(name, age, wanted, found))
                self.assertEqual(short, [], (size, seed))

    def test_whoever_passed_an_invoice_on_wrote_as_much_other_mail(self):
        """Also in a small world, where there is little personal mail to go round."""
        for seed in range(1, 41):
            graph, signal, filler = signal_and_filler(seed, SMALL)
            passed_on = Counter(m.sender for m in signal if m.role == "invoice_fwd")
            self.assertTrue(passed_on)
            other = Counter(m.sender for m in filler)
            self.assertEqual([who for who, count in passed_on.items() if other[who] < count], [], seed)

    def test_the_probes_see_what_they_are_for(self):
        graph, signal, filler = signal_and_filler(11, SMALL)
        found = {name for name, has in probes(graph, signal, filler) if any(map(has, signal))}
        self.assertTrue([name for name in found if name.startswith("to: ")])
        # Somebody who passed an invoice on is a sender of the facts too.
        self.assertTrue({"sender: " + c.name for c in graph.contacts} & found)
        for name in ("has an attachment", "sent, with an attachment", "attachment name: bill", "attachment name: invoice",
                     "attachment name: ticket", "attachment name: 2026", "subject: bill", "body: attached",
                     "body: paid") + tuple("subject begins: " + p for p in PREFIXES):
            self.assertIn(name, found)
        self.assertEqual(len(EXCEPTIONS), 4)


class NoFactTest(unittest.TestCase):
    """Filler says nothing that would be a second answer, in its attachments either."""

    @classmethod
    def setUpClass(cls):
        cls.graph, signal, cls.filler = signal_and_filler(11, LARGE)
        # How the subject of a message with a fact reads once its values are left out.
        cls.heads = sorted({PLACE.sub(blank, IDENTIFIER.sub(blank, m.subject)) for m in signal}, key=len, reverse=True)
        cls.texts = [(m, cls.text(m, m.subject, m.body)) for m in cls.filler]
        cls.own = [(m, cls.text(m, cls.own_subject(m.subject), cls.unquoted(m.body))) for m in cls.filler]

    @staticmethod
    def text(m, subject, body):
        return "\n".join([subject, body] + [part for name, data in m.attachments
                                            for part in [name] + pdf.text_lines(data)])

    @classmethod
    def own_subject(cls, subject):
        """The subject without the words a shadow took from the message it shadows."""
        head = next((h for h in cls.heads if subject.startswith(h) and subject[len(h):len(h) + 1] in (":", ",")), "")
        return subject[len(head):]

    @staticmethod
    def unquoted(body):
        return "\n".join(line for line in body.split("\n") if not line.startswith(">"))

    def none_has(self, pattern, flags=re.IGNORECASE, texts=None):
        for m, text in self.texts if texts is None else texts:
            self.assertIsNone(re.search(pattern, text, flags), text)

    def test_what_is_quoted_is_told_from_the_rest(self):
        quoting = [m for m, _ in self.texts if "\n> " in m.body]
        self.assertGreater(len(quoting), 100)
        for m in quoting:
            self.assertEqual(m.role, "noise")
            self.assertNotEqual(self.own_subject(m.subject), m.subject, m.subject)
            # Before the quote the sender says, in words of its own, that this is none of its usual mail.
            self.assertIn("left out", self.unquoted(m.body))
        self.assertEqual(self.own_subject("Dinner on Monday: fish pie?"), "Dinner on Monday: fish pie?")

    def test_no_date_of_the_facts(self):
        taken = facts.fact_dates(self.graph)
        dated = 0
        for m, text in self.texts:
            for found in forms.DATE.finditer(text):
                dated += 1
                self.assertNotIn(forms.read_date(found), taken, text)
        self.assertGreater(dated, 30)

    def test_attachments_are_whole_pdfs_with_text(self):
        attached = [a for m in self.filler for a in m.attachments]
        self.assertTrue(700 <= len(attached) <= 1500, len(attached))
        for name, data in attached:
            self.assertRegex(name, r"^[a-z]+(?:[- ][a-z]+)*-20[0-9]{2}-[01][0-9]\.pdf$")
            self.assertTrue(data.startswith(b"%PDF-1.4\n"))
            self.assertGreaterEqual(len(pdf.text_lines(data)), 4)
        for m in self.filler:
            if m.attachments:
                self.assertIn("attached", m.body.lower())

    def test_no_identifier_amount_or_place(self):
        self.none_has(r"\b[a-z]{2}-?[0-9]{5}\b|\b[a-z]{2}[0-9]-?[a-z]{3}\b")
        self.none_has(r"\bAUD ?[0-9]|[$\u20ac\u00a3]|[0-9][.,][0-9]")
        self.none_has(r"amount", texts=self.own)
        self.none_has(r"\b(?:{})\b".format("|".join(map(re.escape, facts.PLACES))))

    def test_nothing_was_booked_invoiced_owed_or_paid(self):
        """In the sender's own words. What a shadow quotes says such things, with every value left out."""
        own = self.own
        self.none_has(r"\b(?:i|we|you)(?: have| had|'ve)? (?:just )?(?:book|booked|paid|owe|owed|reserved|invoiced|billed)\b",
                      texts=own)
        self.none_has(r"\byour (?:new |latest |last |most recent |next )?(?:bill|invoice|ticket|tickets|trip|journey)\b",
                      texts=own)
        self.none_has(r"\b(?:bill|invoice)s? (?:is|are|was|were) (?:due|overdue|unpaid|outstanding|now)\b", texts=own)
        self.none_has(r"\bbooking (?:is|was) (?:confirmed|on file)\b|payment (?:is|was) (?:due|received)\b", texts=own)

    def test_a_fact_organisation_is_named_only_in_its_own_mail(self):
        names = {o.name: o.email for o in self.graph.orgs if o.kind != "noise"}
        senders = set()
        for m, text in self.texts:
            for name, email in names.items():
                if name in text or email in m.sender + m.to:
                    # It wrote the message, or the reader wrote to it.
                    self.assertIn(email, m.sender if m.box == "inbox" else m.to, text)
                    senders.add(name)
        self.assertEqual(senders, set(names))

    def test_every_filler_mail_can_be_written(self):
        for m in self.filler:
            mbox.render(m)
            self.assertNotRegex(m.subject + m.body, r"[{}]")


if __name__ == "__main__":
    unittest.main()
