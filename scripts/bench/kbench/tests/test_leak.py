"""The leak check: whether a prompt file holds a string of the world the model is to be asked about."""
from __future__ import annotations

import tempfile
import unittest
from dataclasses import asdict
from datetime import date
from pathlib import Path
from unittest import mock

from kbench import leak, lifecycle, memfacts, normalise, world
from kbench.families import ANSWER_RULE, Key, Question, Value

KEY = Key(required=(Value("amount", 128437), Value("date", "2026-11-03")), decoys=(Value("id", "INV-2026-0042"),),
          items=(Value("name", "Ada Quill"),), wrong_alone=(Value("id", "INV-2025-0007"),))
SENTENCE = "What did the plumber charge for the burst pipe in March?"
QUESTION = Question("mail.one", "mail", "mail.f", "dev", True, SENTENCE + " " + ANSWER_RULE, KEY, ())
MEMORY = ["The spare key of the boat shed hangs behind the green door."]
FACTS = {"seed": 5, "me": {"name": "Hester Vane", "email": "hester@example.org"},
         "orgs": [{"name": "Harbour Dental", "kind": "dentist"}, {"name": "Zed", "kind": "shop"}],
         "contacts": [{"name": "Olaf Brandt", "email": "olaf@example.org"}], "never_visited": "Tromso"}
WORDS, VALUE, NAME = leak.KINDS
CLEAN = "You are a careful assistant. Search the mail before you answer, and say when you found nothing."


class StringsTest(unittest.TestCase):
    def setUp(self):
        self.found = leak.gather([QUESTION], MEMORY, FACTS)

    def test_the_kinds_and_how_many_words_make_a_phrase(self):
        self.assertEqual(leak.WORDS, 6)
        self.assertEqual(leak.KINDS, ("words of a question or a memory line", "a value of an answer key",
                                      "a name of the world"))

    def test_what_is_gathered_of_a_world(self):
        self.assertIn("what did the plumber charge for", self.found.phrases)
        self.assertIn("give only the answer itself without", self.found.phrases)
        self.assertIn("boat shed hangs behind the green", self.found.phrases)
        self.assertEqual(set(self.found.values), set(KEY.required + KEY.decoys + KEY.items + KEY.wrong_alone))
        # Under a key "name", of two words or more; a single word is in too many texts to be a sign.
        self.assertEqual(sorted(self.found.names), ["harbour dental", "hester vane", "olaf brandt"])

    def test_a_text_shorter_than_a_phrase_gives_none(self):
        found = leak.gather([Question("q", "mail", "f", "dev", True, "Text of one?", Key((), (), ()), ())], [], {})
        self.assertEqual((found.phrases, found.values, found.names), (frozenset(), (), ()))

    def test_a_text_without_a_string_of_the_world_has_no_kind(self):
        self.assertEqual(leak.kinds(CLEAN, self.found), [])
        self.assertEqual(leak.kinds("", self.found), [])

    def test_each_string_of_the_world_is_of_one_kind(self):
        for text, kind in ((SENTENCE, WORDS), (ANSWER_RULE, WORDS), (MEMORY[0], WORDS),
                           ("The invoice came to AUD 1,284.37 in all.", VALUE),
                           ("due on 3 November 2026", VALUE), ("see INV-2026-0042", VALUE), ("see INV-2025-0007", VALUE),
                           ("ask Ada Quill", VALUE),
                           ("Harbour Dental opens at nine.", NAME)):
            self.assertEqual(leak.kinds(CLEAN + "\n" + text + "\n" + CLEAN, self.found), [kind], text)

    def test_every_kind_is_named_once_and_in_the_same_order(self):
        text = "\n".join(["Olaf Brandt", "1,284.37", SENTENCE, "Hester Vane", MEMORY[0], "INV-2026-0042"])
        self.assertEqual(leak.kinds(text, self.found), [WORDS, VALUE, NAME])

    def test_a_text_is_read_once_however_many_values_and_names_the_world_has(self):
        """Every value and every name had the whole text levelled again: 18 s for 1 MB of prompts
        (issue 1106). The text is levelled a fixed number of times now."""
        values = tuple(Value("id", "INV-2026-{:04d}".format(n)) for n in range(40))
        names = tuple("name number{}".format(n) for n in range(40))
        found = leak.Strings(frozenset(), values, names)
        text, levelled = CLEAN * 20, []
        real = normalise._level

        def level(given):
            if given == text:
                levelled.append(given)
            return real(given)

        with mock.patch.object(normalise, "_level", level):
            self.assertEqual(leak.kinds(text, found), [])
            self.assertEqual(leak.kinds(text + " see inv-2026-0039 and Name Number39.", found), [VALUE, NAME])
        self.assertLessEqual(len(levelled), 4)
        self.assertGreater(len(levelled), 0)

    def test_five_words_in_a_row_are_no_leak_and_six_are(self):
        self.assertEqual(leak.kinds("so the plumber charge for the work", self.found), [])  # five
        self.assertEqual(leak.kinds("so what did the plumber charge for it", self.found), [WORDS])  # six

    def test_case_and_punctuation_do_not_hide_a_phrase(self):
        self.assertEqual(leak.kinds("WHAT did -- the *plumber*,\ncharge (for) the BURST pipe", self.found), [WORDS])

    def test_a_name_of_one_word_is_no_leak(self):
        self.assertEqual(leak.kinds("Zed is a letter, and Tromso a town.", self.found), [])

    def test_a_name_inside_a_longer_word_is_no_leak(self):
        self.assertEqual(leak.kinds("the harbour dentalcare group", self.found), [])


class CheckTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.tmp = Path(tmp.name)
        self.world = self.tmp / "world"
        world.generate(5, date(2026, 12, 22), self.world, 600)
        self.built = world.build(5, date(2026, 12, 22), 600)
        self.prompts, self.seeds = self.tmp / "prompts", self.tmp / "seeds"
        (self.prompts / "sub").mkdir(parents=True)
        (self.prompts / "clean.md").write_text(CLEAN)

    def test_the_strings_of_a_world_on_disk_are_those_of_the_world_built(self):
        self.assertEqual(leak.strings(self.world), leak.gather(
            self.built.questions, list(memfacts.lines(self.built.memory)), asdict(self.built.graph)))

    def test_every_file_of_every_directory_is_read_and_one_that_is_not_there_is_passed_over(self):
        self.assertEqual(leak.check([self.prompts, self.seeds], self.world), [])
        line = list(memfacts.lines(self.built.memory))[0]
        (self.prompts / "sub" / "deep.md").write_text("Remember:\n" + line)
        (self.prompts / "b.md").write_text(self.built.graph.me.name)
        found = leak.check([self.seeds, self.prompts], self.world)
        self.assertEqual(found[0], (self.prompts / "b.md", NAME))
        self.assertEqual(found[1], (self.prompts / "sub" / "deep.md", WORDS))
        # A memory line may state a value and a name as well; no other file is named.
        self.assertEqual({path for path, _ in found[2:]}, {self.prompts / "sub" / "deep.md"} if found[2:] else set())

    def test_bytes_that_are_no_text_are_read_and_a_date_of_a_key_is_found_among_them(self):
        """Review focus: a file that is not UTF-8 must not stop the check, nor hide what follows it."""
        when = next(v.value for q in self.built.questions for v in q.key.required + q.key.items + q.key.decoys
                    if v.kind == "date")
        (self.prompts / "raw.bin").write_bytes(b"\xff\xfe\x00 caf\xe9 \x80\n" + "On {} it was paid.".format(when).encode())
        self.assertEqual(leak.check([self.prompts], self.world), [(self.prompts / "raw.bin", VALUE)])

    def test_a_file_written_as_utf_16_does_not_hide_its_strings(self):
        """Read as UTF-8, every letter of such a file has a NUL beside it, so no word of it was found
        (issue 1106), against what `leak.check` says of itself."""
        line = list(memfacts.lines(self.built.memory))[0]
        for number, encoding in enumerate(("utf-16", "utf-16-le", "utf-16-be")):  # the first writes a mark
            path = self.prompts / "wide{}.md".format(number)
            path.write_bytes(("Remember:\n" + line + "\n").encode(encoding))
            found = leak.check([self.prompts], self.world)
            self.assertIn((path, WORDS), found, encoding)
            # Each kind once a file, in the order of `KINDS`, whatever the readings found.
            mine = [kind for where, kind in found if where == path]
            self.assertEqual(mine, [kind for kind in leak.KINDS if kind in mine], encoding)
            path.unlink()
        (self.prompts / "wide.md").write_bytes(CLEAN.encode("utf-16"))
        self.assertEqual(leak.check([self.prompts], self.world), [])

    def test_a_world_whose_facts_cannot_be_read_is_not_taken_for_one_without_names(self):
        (self.world / "facts.json").unlink()
        with self.assertRaises(OSError):
            leak.check([self.prompts], self.world)


class ExamplesTest(unittest.TestCase):
    """What the daemon's own prompts say that a world may say too, by chance (`leak.EXAMPLES`)."""

    def setUp(self):
        key = Key(required=(Value("date", "2026-11-01"),), decoys=(), items=())
        self.found = leak.gather([Question("plans.one", "plans", "plans.f", "dev", False, SENTENCE, key, ())], [], {})
        (self.example,) = leak.EXAMPLES

    def test_the_planners_example_of_now_is_no_string_of_a_world(self):
        # A booking of about one world in forty departs on the day of that example.
        text = CLEAN + '\n    "now":          ' + self.example + "\n" + CLEAN
        self.assertEqual(leak.kinds(text, self.found), [])

    def test_the_same_day_anywhere_else_in_the_file_is_one(self):
        for text in ("The trip starts on 1 November 2026.", '"now": "Sunday, 1 November 2026, 14:06 (AEDT, UTC+11:00)"',
                     self.example + " and again on 2026-11-01"):
            self.assertEqual(leak.kinds(CLEAN + "\n" + text, self.found), [VALUE], text)

    def test_taking_the_example_out_joins_no_words_into_a_phrase(self):
        found = leak.gather([Question("q", "mail", "f", "dev", True, "alpha beta gamma delta epsilon zeta?",
                                      Key((), (), ()), ())], [], {})
        self.assertEqual(leak.kinds("alpha beta gamma " + self.example + " delta epsilon zeta", found), [])
        self.assertEqual(leak.kinds("alpha beta gamma delta epsilon zeta " + self.example, found), [WORDS])

    def test_words_and_a_name_that_only_the_example_holds_are_no_string_of_a_world(self):
        """The example is taken out for all three kinds, not for the values alone (issue 1109): six of
        its words in a row, and a name that stands in it, are the prompt's own."""
        example = leak.EXAMPLES[0]
        found = leak.Strings(frozenset({"sunday 1 november 2026 14 05"}), (), ("1 november",))
        self.assertEqual(leak.kinds(CLEAN + " Now it is " + example + ". " + CLEAN, found), [])
        # The same words anywhere else in the file are found as before.
        self.assertEqual(leak.kinds(CLEAN + " On Sunday, 1 November 2026, 14:05 it rained.", found), [WORDS, NAME])
        self.assertEqual(leak.kinds(example + " Paid on 1 November.", found), [NAME])

    def test_each_example_is_what_a_prompt_of_the_repository_says_once(self):
        # An example that no prompt holds any more excuses nothing and is to be taken out of the list.
        texts = [path.read_text() for path in sorted((lifecycle.REPO / "prompts").rglob("*")) if path.is_file()]
        for example in leak.EXAMPLES:
            self.assertEqual(sum(text.count(example) for text in texts), 1, example)


class RepositoryTest(unittest.TestCase):
    def test_the_prompts_and_seeds_of_the_repository_hold_no_string_of_the_worlds_the_tests_build(self):
        """If this fails, the hit is a finding: look at the file before `leak.WORDS` or a prompt is changed."""
        files = [path for name in ("prompts", "seeds") for path in sorted((lifecycle.REPO / name).rglob("*"))
                 if path.is_file()]
        self.assertGreaterEqual(len(files), 3)
        for seed in range(1, 13):
            built = world.build(seed, date(2026, 12, 22), 600)
            found = leak.gather(built.questions, list(memfacts.lines(built.memory)), asdict(built.graph))
            for path in files:
                text = path.read_bytes().decode("utf-8", errors="replace")
                self.assertEqual(leak.kinds(text, found), [], (seed, path.name))


if __name__ == "__main__":
    unittest.main()
