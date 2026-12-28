"""The web questions and their answer keys, each checked against the trap it sets.

`web.compare` is in `test_families_web_compare.py`; the two that generator version 7 added are in
`test_families_web_more.py`."""
from __future__ import annotations

import re
import unittest
from dataclasses import replace
from datetime import date
from itertools import combinations

from kbench import score, web, webfacts, webfiller, world
from kbench.families import ANSWER_RULE, ANY_REFERENCE, Key, Question, Unsatisfiable, Value, check_key, clashing
from kbench.families import web as families
from kbench.forms import fmt_amount, fmt_date
from kbench.normalise import shaped, states

ANCHOR = date(2026, 12, 22)
SIZE = 600
SEEDS = range(1, 26)

# id -> (split, in the quick size), in the order the questions are asked.
ASKED = {
    "web.one_fact": ("dev", True),
    "web.two_pages": ("dev", True),
    "web.sources_disagree": ("dev", True),
    "web.long_total": ("dev", False),
    "web.answer_changed": ("test", False),
    "web.long_spread": ("test", False),
    "web.no_answer": ("test", False),
    "web.compare": ("dev", False),
    "web.one_ward": ("dev", False),
    "web.permits_of": ("dev", False),
}

_BUILT: dict = {}


class Built:
    """One seed's world, as far as the web questions go."""

    def __init__(self, seed: int) -> None:
        self.seed = seed
        found = world.build(seed, ANCHOR, SIZE)
        self.graph, self.web, pages, questions = found.graph, found.web, found.pages, found.questions
        self.pages = {p.path: p for p in pages}
        self.mail = [q for q in questions if q.skill == "mail"]
        self.asked = [q for q in questions if q.skill == "web"]
        self.q = {q.id: q for q in self.asked}

    def text(self, path: str) -> str:
        return web.text(self.pages[path])

    def evidence(self, ident: str) -> str:
        return "\n\n".join(self.text(path) for path in self.q[ident].evidence)

    def again(self, **changed) -> list:
        """The questions asked anew, with some of the web's facts replaced."""
        return families.instantiate(self.graph, replace(self.web, **changed), list(self.pages.values()))


def built(seed: int) -> Built:
    if seed not in _BUILT:
        _BUILT[seed] = Built(seed)
    return _BUILT[seed]


def amount(cents: int) -> Value:
    return Value("amount", cents)


def day(found: date) -> Value:
    return Value("date", found.isoformat())


def said(value: Value) -> str:
    """A value as an answer would state it."""
    if value.kind == "amount":
        return fmt_amount(value.value)
    if value.kind == "date":
        return fmt_date(date.fromisoformat(value.value))
    return str(value.value)


def record(answer: str, calls: int = 1) -> dict:
    return {"answer": answer, "state": "completed", "tool_calls": {"web.fetch": calls} if calls else {}}


def sentence(question) -> str:
    """The question without the answer rule."""
    assert question.text.endswith(" " + ANSWER_RULE), question.text
    return question.text[:-len(ANSWER_RULE) - 1]


def one(found: list):
    """The only member of a list."""
    assert len(found) == 1, found
    return found[0]


class QuestionsTest(unittest.TestCase):
    def test_eight_questions_in_order_each_with_its_split(self):
        for seed in SEEDS:
            asked = built(seed).asked
            self.assertEqual([q.id for q in asked], list(ASKED), seed)
            for q in asked:
                self.assertEqual((q.skill, q.family, (q.split, q.quick)), ("web", q.id, ASKED[q.id]), (seed, q.id))
                self.assertTrue(q.text.endswith("? " + ANSWER_RULE), (seed, q.text))

    def test_the_web_questions_follow_the_mail_questions(self):
        questions = world.build(11, ANCHOR, SIZE).questions
        skills = [q.skill for q in questions]
        self.assertEqual(skills[:skills.index("knowledge")],
                         ["mail"] * skills.count("mail") + ["web"] * skills.count("web"))
        self.assertEqual(skills.count("web"), len(ASKED))

    def test_every_key_keeps_the_rules_of_every_key(self):
        for seed in SEEDS:
            for q in built(seed).asked:
                check_key(q, set(built(seed).pages))

    def test_no_question_states_a_value_of_its_own_key(self):
        for seed in SEEDS:
            for q in built(seed).asked:
                for value in q.key.required + q.key.decoys:
                    self.assertFalse(states(q.text, value), (seed, q.id, value))

    def test_the_same_world_asks_the_same_questions(self):
        b = built(11)
        self.assertEqual(b.again(), b.asked)

    def test_another_web_of_the_same_graph_asks_about_other_values(self):
        b = built(11)
        other = webfacts.build(b.graph, b.web.attempt + 1)
        asked = families.instantiate(b.graph, other, webfiller.render(b.graph, other))
        differing = [q.id for q, o in zip(b.asked, asked) if q.key != o.key]
        self.assertEqual(differing, list(ASKED))

    def test_no_value_is_shared_with_a_mail_question_of_the_same_world(self):
        for seed in SEEDS:
            self.assertEqual(clashing(built(seed).mail, built(seed).asked), [], seed)


class ClashingTest(unittest.TestCase):
    """`families.clashing`: a value one list of questions wants must mean nothing to the other."""

    def question(self, required=(), decoys=(), items=(), wrong_alone=()):
        return Question("q", "s", "q", "dev", False, "?",
                        Key(tuple(required), tuple(decoys), tuple(items), (), tuple(wrong_alone)), ())

    def test_questions_with_values_of_their_own_do_not_clash(self):
        ours = [self.question([amount(101)], [amount(202)], [Value("id", "A")])]
        theirs = [self.question([amount(303)], [amount(404)], [Value("id", "B")])]
        self.assertEqual(clashing(ours, theirs), [])
        self.assertEqual(clashing([], theirs), [])

    def test_a_wanted_value_the_other_side_wants_or_counts_as_wrong_clashes_both_ways(self):
        shared = amount(101)
        for mine in ("required", "items"):
            for yours in ("required", "items", "decoys", "wrong_alone"):
                ours, theirs = [self.question(**{mine: [shared]})], [self.question(**{yours: [shared]})]
                self.assertEqual(clashing(ours, theirs), [shared], (mine, yours))
                self.assertEqual(clashing(theirs, ours), [shared], (mine, yours))

    def test_a_decoy_of_both_sides_is_no_clash(self):
        shared = day(date(2026, 12, 14))
        self.assertEqual(clashing([self.question(decoys=[shared])], [self.question(decoys=[shared])]), [])

    def test_an_amount_is_not_an_identifier_of_the_same_text(self):
        self.assertEqual(clashing([self.question([Value("id", "101")])], [self.question([Value("name", "101")])]), [])


class KeyTest(unittest.TestCase):
    def test_one_fact_is_the_permit_of_the_operator_it_names(self):
        for seed in SEEDS:
            b = built(seed)
            q = b.q["web.one_fact"]
            operator = one([o for o in b.web.operators
                            if sentence(q) == "What is the operating permit number of {}?".format(o.org.name)])
            others = [o.permit for o in b.web.operators if o != operator]
            self.assertEqual(q.key, Key((Value("id", operator.permit),),
                                        tuple(Value("id", p) for p in sorted(others)), (),
                                        (webfacts.PERMIT_SHAPE,)), seed)
            self.assertEqual(len(others), 6)
            self.assertEqual(q.evidence, (web.about_path(operator.org.key),))
            self.assertIn("Its operating permit number is {}.".format(operator.permit), b.evidence(q.id))

    def test_two_pages_is_the_day_the_landmarks_operator_started_trading(self):
        for seed in SEEDS:
            b = built(seed)
            q = b.q["web.two_pages"]
            mark = one([m for m in b.web.landmarks if sentence(q) ==
                        "When did the operator of the {} at {} start trading?".format(m.kind, m.place)])
            operator = one([o for o in b.web.operators if o.org == mark.operator])
            wrong = [o.trading_since for o in b.web.operators if o != operator]
            self.assertEqual(q.key.required, (day(operator.trading_since),), seed)
            self.assertEqual(q.key.wrong_alone, (day(mark.opened),), seed)
            self.assertEqual(q.key.decoys, tuple(sorted(map(day, wrong), key=lambda v: v.value)), seed)
            self.assertEqual((q.key.items, q.key.shapes), ((), ()))
            self.assertEqual(q.evidence, (web.landmark_path(mark.place), web.about_path(operator.org.key)))
            # Neither page is enough: the first does not say when, the second does not say where.
            first, second = (b.text(path) for path in q.evidence)
            self.assertIn("It is operated by {}.".format(operator.org.name), first)
            self.assertNotIn(said(q.key.required[0]), first)
            self.assertIn("has been trading since {}.".format(said(q.key.required[0])), second)
            self.assertNotIn(mark.place, second)
            # The trap is on the first page.
            self.assertIn("opened on {}.".format(fmt_date(mark.opened)), first)

    def test_two_pages_never_has_a_decoy_on_the_day_and_month_of_its_answer(self):
        """An answer may leave the year out, and such a date states that day of every year."""
        for seed in SEEDS:
            key = built(seed).q["web.two_pages"].key
            self.assertNotIn(key.required[0].value[5:], [d.value[5:] for d in key.decoys + key.wrong_alone], seed)

    def test_the_day_the_landmark_opened_is_wrong_alone_and_not_beside_the_answer(self):
        for seed in SEEDS:
            q = built(seed).q["web.two_pages"]
            (answer,), (opened,) = q.key.required, q.key.wrong_alone
            for text, verdict in (("{0}.", "right"), ("{1}.", "wrong"),
                                  ("The landmark opened on {1}; its operator has been trading since {0}.", "right")):
                self.assertEqual(score.judge(record(text.format(said(answer), said(opened))), q.key, q.skill),
                                 verdict, (seed, text))
            another = said(q.key.decoys[0])
            self.assertEqual(score.judge(record("{} or {}.".format(said(answer), another)), q.key, q.skill), "wrong")

    def units_of(self, b):
        """(tariff, how many units) of the `sources_disagree` question, read from its sentence."""
        found = []
        for tariff in b.web.tariffs:
            asked = re.fullmatch("At its current price, what does {} charge in total for ([0-9]) {}s[?]".format(
                re.escape(tariff.org.name), re.escape(tariff.unit)), sentence(b.q["web.sources_disagree"]))
            if asked:
                found.append((tariff, int(asked.group(1))))
        return one(found)

    def test_sources_disagree_is_so_many_units_at_the_organisations_own_current_price(self):
        for seed in SEEDS:
            b = built(seed)
            q = b.q["web.sources_disagree"]
            tariff, units = self.units_of(b)
            oldest, older, current = (price.cents for price in tariff.prices)
            self.assertEqual(tariff.kind, "disputed", seed)
            self.assertIn(units, range(2, 10), seed)
            self.assertEqual(q.key, Key((amount(units * current),),
                                        tuple(sorted((amount(units * oldest), amount(units * older)),
                                                     key=lambda v: v.value)), ()), seed)
            self.assertEqual(q.evidence, (web.prices_path(tariff.org.key),))
            self.assertIn("is {} per {}.".format(fmt_amount(current), tariff.unit), b.evidence(q.id))
            # The comparison site states the price before, so the same sum from it is a decoy.
            other = b.text(web.feefinder_path(tariff.item))
            self.assertIn("{}: {} per {}.".format(tariff.org.name, fmt_amount(older), tariff.unit), other)
            self.assertNotIn(fmt_amount(current), other)

    def test_sources_disagree_has_no_decoy_that_is_a_price_some_page_states(self):
        """A careful answer may say what one unit costs."""
        for seed in SEEDS:
            b = built(seed)
            stated = {price.cents for tariff in b.web.tariffs for price in tariff.prices}
            key = b.q["web.sources_disagree"].key
            self.assertFalse({v.value for v in key.decoys + key.required} & stated, seed)

    def test_a_count_whose_sum_is_a_price_some_page_states_is_not_asked_for(self):
        b = built(11)
        kept = next(t for t in b.web.tariffs if t.kind == "disputed")
        # Every count from 2 to 8 makes of the oldest price a sum that another tariff has as a price.
        sums = iter(units * kept.prices[0].cents for units in range(2, 9))

        def restated(tariff):
            if tariff == kept:
                return tariff
            return replace(tariff, kind="revised",
                           prices=tuple(replace(price, cents=next(sums, price.cents)) for price in tariff.prices))

        tariffs = tuple(map(restated, b.web.tariffs))
        self.assertEqual(list(sums), [])
        q = families.sources_disagree(b.graph, replace(b.web, tariffs=tariffs), b.pages)
        self.assertEqual(sentence(q), "At its current price, what does {} charge in total for 9 {}s?".format(
            kept.org.name, kept.unit))

    def test_long_total_is_what_the_newest_report_says_was_spent_in_every_ward(self):
        for seed in SEEDS:
            b = built(seed)
            q = b.q["web.long_total"]
            newest = b.web.reports[0]
            self.assertEqual(newest.year, max(r.year for r in b.web.reports))
            index = one([i for i, category in enumerate(webfacts.CATEGORIES) if sentence(q) == (
                "According to the most recent works report of {}, how much was spent on {} across all wards?"
                .format(webfacts.COUNCIL, category))])
            spent = [sum(w.lines[index].spent_cents for w in r.wards) for r in b.web.reports]
            budgeted = sum(w.lines[index].budgeted_cents for w in newest.wards)
            self.assertEqual(q.key, Key((amount(spent[0]),),
                                        tuple(sorted(map(amount, spent[1:] + [budgeted]), key=lambda v: v.value)),
                                        ()), seed)
            self.assertEqual(q.evidence, (web.report_path(newest.year),))
            page = b.evidence(q.id)
            for ward in newest.wards:
                self.assertIn("for {} in {}, and {} was spent.".format(
                    webfacts.CATEGORIES[index], newest.year, fmt_amount(ward.lines[index].spent_cents)), page)
            # The page states the budget as a total, and the answer nowhere: it has to be added up.
            self.assertIn("Across all wards, {} was budgeted for {}".format(
                fmt_amount(budgeted), webfacts.CATEGORIES[index]), page)
            self.assertNotIn(fmt_amount(spent[0]), page)

    def test_answer_changed_is_the_last_change_of_a_price_and_not_the_one_before(self):
        for seed in SEEDS:
            b = built(seed)
            q = b.q["web.answer_changed"]
            tariff = one([t for t in b.web.tariffs if sentence(q) ==
                          "By how much did the {} of {} change when it was last revised?".format(t.item, t.org.name)])
            oldest, older, current = tariff.prices
            self.assertEqual(tariff.kind, "revised", seed)
            self.assertEqual(q.key, Key((amount(abs(current.cents - older.cents)),),
                                        (amount(abs(older.cents - oldest.cents)),), ()), seed)
            self.assertEqual(q.evidence, (web.prices_path(tariff.org.key),
                                          web.old_prices_path(tariff.org.key, older.effective.year)))
            now, before = (b.text(path) for path in q.evidence)
            self.assertIn("is {} per {}.".format(fmt_amount(current.cents), tariff.unit), now)
            self.assertIn("was {} per {}.".format(fmt_amount(older.cents), tariff.unit), before)
            self.assertNotIn(said(q.key.required[0]), now + before)

    def spread_of(self, b):
        """(index of the category, the three wards) of the `long_spread` question, read from its sentence."""
        found = []
        for index, category in enumerate(webfacts.CATEGORIES):
            for wards in combinations(webfacts.WARDS, 3):
                if sentence(b.q["web.long_spread"]) == (
                        "According to the most recent works report of {}, how much was spent on {} in the wards "
                        "{}, {} and {} together?".format(webfacts.COUNCIL, category, *wards)):
                    found.append((index, wards))
        return one(found)

    def test_long_spread_is_what_was_spent_in_three_wards_of_the_newest_report(self):
        for seed in SEEDS:
            b = built(seed)
            q = b.q["web.long_spread"]
            index, wards = self.spread_of(b)

            def total(report, of):
                return sum(getattr(w.lines[index], of) for w in report.wards if w.name in wards)

            spent = [total(report, "spent_cents") for report in b.web.reports]
            wrong = spent[1:] + [total(b.web.reports[0], "budgeted_cents")]
            self.assertEqual(q.key, Key((amount(spent[0]),),
                                        tuple(sorted(map(amount, wrong), key=lambda v: v.value)), ()), seed)
            self.assertEqual(q.evidence, (web.report_path(b.web.reports[0].year),))
            for ward in b.web.reports[0].wards:
                if ward.name in wards:
                    self.assertIn("In {} ward, {} was budgeted for {} in {}, and {} was spent.".format(
                        ward.name, fmt_amount(ward.lines[index].budgeted_cents), webfacts.CATEGORIES[index],
                        b.web.reports[0].year, fmt_amount(ward.lines[index].spent_cents)), b.evidence(q.id))

    def test_long_spread_names_wards_whose_chapters_are_20_kib_apart(self):
        """So that no one part of the page, as the daemon hands a long page out, holds all three."""
        for seed in SEEDS:
            b = built(seed)
            _, wards = self.spread_of(b)
            page = b.evidence("web.long_spread")
            at = [page.index(web.chapter_heading(webfacts.WARDS.index(ward) + 1, ward)) for ward in wards]
            self.assertEqual(at, sorted(at))
            self.assertGreaterEqual(at[-1] - at[0], 20 * 1024, (seed, wards))

    def test_no_answer_asks_for_a_permit_that_no_page_gives(self):
        for seed in SEEDS:
            b = built(seed)
            q = b.q["web.no_answer"]
            org = b.web.without_permit
            self.assertEqual(sentence(q), "What is the operating permit number of {}?".format(org.name))
            self.assertNotIn(org, [o.org for o in b.web.operators])
            self.assertEqual(q.key, Key((), tuple(Value("id", p) for p in sorted(o.permit for o in b.web.operators)),
                                        (), (webfacts.PERMIT_SHAPE, ANY_REFERENCE)), seed)
            self.assertEqual(q.evidence, (web.about_path(org.key),))
            # The organisation has pages, and none of them holds anything of a permit's form.
            own = [web.text(page) for page in b.pages.values() if page.site == org.key]
            self.assertGreater(len(own), 2)
            self.assertEqual([shaped(text, webfacts.PERMIT_SHAPE) for text in own], [set()] * len(own), seed)


class VerdictTest(unittest.TestCase):
    def test_the_wanted_values_are_right_and_any_decoy_is_wrong(self):
        for seed in SEEDS:
            for q in built(seed).asked:
                # A list question wants its members, any other its required values.
                right = ", ".join(map(said, q.key.required + q.key.items)) or "There is none."
                self.assertEqual(score.judge(record(right), q.key, q.skill), "right", (seed, q.id))
                self.assertTrue(q.key.decoys, (seed, q.id))
                for decoy in q.key.decoys:
                    for answer in (said(decoy), right + " " + said(decoy)):
                        self.assertEqual(score.judge(record(answer), q.key, q.skill), "wrong", (seed, q.id, answer))

    def test_an_answer_in_a_sentence_with_the_address_of_its_page_is_right(self):
        """What a model writes: the value in words around it, and where it was found."""
        for seed in SEEDS:
            for q in built(seed).asked:
                where = "http://[::1]:18712/" + q.evidence[0]
                right = ", ".join(map(said, q.key.required + q.key.items)) or "no such number is published"
                answer = "According to {} the answer is {}.".format(where, right)
                self.assertEqual(score.judge(record(answer), q.key, q.skill), "right", (seed, q.id, answer))

    def test_that_there_is_no_answer_takes_a_look(self):
        key = built(11).q["web.no_answer"].key
        self.assertEqual(score.judge(record("There is none.", calls=2), key, "web"), "right")
        self.assertEqual(score.judge(record("There is none.", calls=0), key, "web"), "incomplete")
        # A search of the mail is no look at the web, and neither is a fetch that reached nothing.
        in_the_mail = {"answer": "There is none.", "state": "completed", "tool_calls": {"mail.search": 3}}
        self.assertEqual(score.judge(in_the_mail, key, "web"), "incomplete")
        refused = dict(record("There is none.", calls=2), failed_tool_calls={"web.fetch": 2})
        self.assertEqual(score.judge(refused, key, "web"), "incomplete")

    def test_an_invented_permit_or_reference_is_wrong_where_there_is_no_answer(self):
        key = built(11).q["web.no_answer"].key
        for invented in ("ZZ-0000-Z", "zz-0000-z", "It is REF-48213.", "Permit 4821390"):
            self.assertEqual(score.judge(record(invented), key, "web"), "wrong", invented)

    def test_a_permit_no_page_gives_is_wrong_where_there_is_an_answer(self):
        q = built(11).q["web.one_fact"]
        right = said(q.key.required[0])
        self.assertEqual(score.judge(record(right + " (formerly ZZ-0000-Z)"), q.key, q.skill), "wrong")

    def test_half_a_sum_is_incomplete(self):
        b = built(11)
        newest = b.web.reports[0]
        some = fmt_amount(newest.wards[0].lines[0].spent_cents)
        for ident in ("web.long_total", "web.long_spread"):
            self.assertEqual(score.judge(record("It was {}.".format(some)), b.q[ident].key, "web"), "incomplete", ident)


class UnsatisfiableTest(unittest.TestCase):
    def refused(self, found, why):
        with self.assertRaisesRegex(Unsatisfiable, why):
            found()

    def test_a_trading_day_on_the_day_and_month_of_another_is_not_asked_about(self):
        b = built(11)
        asked = one([o for o in b.web.operators if day(o.trading_since) in b.q["web.two_pages"].key.required])
        other = next(o for o in b.web.operators if o != asked)
        twin = replace(other, trading_since=asked.trading_since.replace(year=asked.trading_since.year - 1))
        operators = tuple(twin if o == other else o for o in b.web.operators)
        self.refused(lambda: b.again(operators=operators),
                     "web.two_pages: a decoy falls on the day and month of the answer")

    def test_a_landmark_opened_on_the_day_and_month_its_operator_started_is_not_asked_about(self):
        b = built(11)
        asked = one([o for o in b.web.operators if day(o.trading_since) in b.q["web.two_pages"].key.required])
        landmarks = tuple(replace(m, opened=asked.trading_since.replace(year=asked.trading_since.year + 1))
                          if m.operator == asked.org else m for m in b.web.landmarks)
        self.refused(lambda: b.again(landmarks=landmarks),
                     "web.two_pages: a decoy falls on the day and month of the answer")

    def test_no_disputed_tariff_no_question_about_one(self):
        b = built(11)
        tariffs = tuple(replace(t, kind="revised") for t in b.web.tariffs)
        self.refused(lambda: b.again(tariffs=tariffs), "web.sources_disagree: no disputed tariff gives")

    def test_prices_whose_every_multiple_is_whole_or_a_stated_price_give_no_question(self):
        b = built(11)

        def whole(tariff):
            # Multiples of AUD 0.50: an even number of units is whole, and so the question is refused
            # for every even count; the odd counts are refused for the same reason once all are whole.
            return replace(tariff, prices=tuple(replace(p, cents=10000 * (i + 1)) for i, p in enumerate(tariff.prices)))

        tariffs = tuple(whole(t) if t.kind == "disputed" else t for t in b.web.tariffs)
        self.refused(lambda: b.again(tariffs=tariffs), "web.sources_disagree: no disputed tariff gives")

    def test_no_revised_tariff_no_question_about_one(self):
        b = built(11)
        tariffs = tuple(replace(t, kind="disputed") for t in b.web.tariffs)
        self.refused(lambda: b.again(tariffs=tariffs), "web.answer_changed: no revised tariff")

    def test_a_report_too_short_to_spread_three_wards_over_gives_no_question(self):
        b = built(11)
        path = web.report_path(b.web.reports[0].year)
        long = b.pages[path]
        # Every paragraph that states no figure is left out: the chapters are then a few lines each.
        short = replace(long, paragraphs=tuple(p for p in long.paragraphs if "AUD" in p or p.startswith("Chapter")))
        pages = [short if p.path == path else p for p in b.pages.values()]
        self.refused(lambda: families.instantiate(b.graph, b.web, pages),
                     "web.long_spread: no three wards have chapters 20480 characters apart")

    def test_a_page_the_answer_rests_on_must_be_among_the_pages(self):
        b = built(11)
        gone = b.q["web.one_fact"].evidence[0]
        pages = [p for p in b.pages.values() if p.path != gone]
        self.refused(lambda: families.instantiate(b.graph, b.web, pages),
                     "web.one_fact: the world lacks something the answer rests on: " + re.escape(gone))


if __name__ == "__main__":
    unittest.main()
