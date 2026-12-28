"""Building a world, writing it to disk and checking what was written."""
from __future__ import annotations

import contextlib
import filecmp
import hashlib
import io
import json
import mailbox
import os
import subprocess
import sys
import tempfile
import unittest
from datetime import date, datetime, timezone
from pathlib import Path
from unittest import mock

from kbench import GENERATOR_VERSION, __main__ as cli, mail, memfacts, pdf, score, web, webfacts, webfiller
from kbench import webserver, world
from kbench.families import Unsatisfiable
from kbench.families import mail as families
from kbench.families import web as web_families

ANCHOR = date(2026, 12, 22)
SIZE = 600
FILES = ["facts.json", "mail/inbox.mbox", "mail/sent.mbox", "manifest.json", "memory/l1.json", "questions.json",
         "web/pages.json"]
# The files of a world of generator version 5, which had no memory, and of version 4, which had no web.
FILES_5 = [name for name in FILES if name != "memory/l1.json"]
FILES_4 = [name for name in FILES_5 if name != "web/pages.json"]
# How many questions a world asks of each skill, in the order the skills are asked.
COUNTS = {"mail": 10, "web": 10, "knowledge": 10, "plans": 10}
# The skill of every question of a world, in the order they are asked.
SKILLS = [skill for skill, count in COUNTS.items() for _ in range(count)]

# (GENERATOR_VERSION, the digests in the manifest) of the world `made` makes.
# The graph, the mail and the pages are byte for byte those of version 6 (the mail those of version 4):
# version 7 changes keys and adds families and memory lines, each from streams of its own, and no mail
# and no page; version 8 changes two keys and which invoice `plans.discounted_item` asks about, so only
# `questions.json` moved. A digest of those four that moves means a new family made the seed take
# another graph or web: look at why before pinning it.
PINNED = (8, {
    "facts.json": "858a7653329185ee93c2c011b22f59e63225fda64f70a9c4e25e9a4bc25708a7",
    "mail/inbox.mbox": "f2294eeb5e78a1967e84c2f9dd7b22d24983ca721d6c4b4fa1ea720a37cb740e",
    "mail/sent.mbox": "56cace9b91a66b5ec6e1ca51dc19eecb9aa1ee63b16bc0d8b4dfe1133644a52a",
    "memory/l1.json": "f6ea1470f5647a5966efe2a227716dc4e0f9da934f09b524c9a82d58e3d2053c",
    "questions.json": "8f0056fff9d4aaabb9c83608975e87c1bcf207f4858bde7328855f85ac6b1359",
    "web/pages.json": "a64038d453f22851c70217df88c2d756d86b8f022b9cbc80e1abd8e1cf4b0560",
})


def temp(case):
    directory = tempfile.TemporaryDirectory()
    case.addCleanup(directory.cleanup)
    return Path(directory.name)


def made(case, seed=11):
    out = temp(case) / "world"
    return out, world.generate(seed, ANCHOR, out, SIZE)


def files(directory):
    return sorted(p.relative_to(directory).as_posix() for p in directory.rglob("*") if p.is_file())


def every_text(m):
    parts = [m.subject, m.sender, m.to, m.body]
    for name, data in m.attachments:
        parts.append(name)
        parts.extend(pdf.text_lines(data))
    return "\n".join(parts)


def of(questions, *skills):
    """The questions of these skills, in the order asked. No test counts on where a skill's questions
    stand in the list: a new family moves every skill after its own."""
    return [q for q in questions if q.skill in skills]


def parts(built):
    """The graph, the messages, the web's facts, the pages and the questions of a built world."""
    return built.graph, built.messages, built.web, built.pages, built.questions


class BuildTest(unittest.TestCase):
    def test_a_built_world_names_its_parts(self):
        built = world.build(11, ANCHOR, SIZE)
        self.assertEqual(built._fields, ("graph", "messages", "web", "pages", "memory", "questions"))
        self.assertEqual(built.memory, memfacts.build(built.graph, built.web, built.memory.attempt))
        self.assertEqual(built.messages, mail.render_world(built.graph, SIZE))
        self.assertEqual(built.pages, webfiller.render(built.graph, built.web))
        self.assertEqual(built.graph.seed, 11)

    def test_build_succeeds_for_twenty_seeds_and_records_its_attempt(self):
        for seed in range(1, 21):
            graph, messages, found, pages, questions = parts(world.build(seed, ANCHOR, SIZE))
            self.assertEqual([q.skill for q in questions], SKILLS, seed)
            self.assertEqual(len(messages), SIZE, seed)
            self.assertLess(graph.attempt, 50)
            self.assertLess(found.attempt, 50)
            self.assertEqual(pages, webfiller.render(graph, found), seed)

    def test_build_takes_the_first_attempt_that_instantiates(self):
        real = families.instantiate

        def fourth(graph, messages):
            if graph.attempt < 3:
                raise Unsatisfiable("not yet")
            return real(graph, messages)

        with mock.patch.object(families, "instantiate", fourth):
            graph, messages, _, _, _ = parts(world.build(11, ANCHOR, SIZE))
        self.assertEqual(graph.attempt, 3)
        self.assertEqual(messages, mail.render_world(graph, SIZE))

    def test_build_takes_the_first_web_that_instantiates_and_keeps_the_graph(self):
        real = web_families.instantiate

        def third(graph, found, pages):
            if found.attempt < 2:
                raise Unsatisfiable("not yet")
            return real(graph, found, pages)

        plain = world.build(11, ANCHOR, SIZE)
        with mock.patch.object(web_families, "instantiate", third):
            graph, messages, found, pages, questions = parts(world.build(11, ANCHOR, SIZE))
        self.assertEqual(found, webfacts.build(graph, 2))
        self.assertEqual(pages, webfiller.render(graph, found))
        # The mail and its questions are those of the world whose first web was taken.
        self.assertEqual((graph, messages, of(questions, "mail")),
                         (plain.graph, plain.messages, of(plain.questions, "mail")))
        self.assertNotEqual(of(questions, "web"), of(plain.questions, "web"))

    def test_a_web_whose_key_shares_a_value_with_a_mail_key_is_passed_over(self):
        seen = []

        def first_clashes(ours, theirs):
            seen.append(([q.skill for q in ours], [q.skill for q in theirs]))
            return ["a value"] if len(seen) == 1 else []

        with mock.patch.object(world, "clashing", first_clashes):
            _, _, found, _, _ = parts(world.build(11, ANCHOR, SIZE))
        self.assertEqual(found.attempt, 1)
        self.assertEqual(seen[:2], [(["mail"] * COUNTS["mail"], ["web"] * COUNTS["web"])] * 2)

    def test_build_gives_up_after_fifty_webs_naming_the_seed_and_the_reason(self):
        tried = []

        def never(graph, found, pages):
            tried.append((graph.attempt, found.attempt))
            raise Unsatisfiable("reason {}".format(found.attempt))

        with mock.patch.object(web_families, "instantiate", never):
            with self.assertRaisesRegex(RuntimeError, "seed 11: none of 50 webs.*reason 49"):
                world.build(11, ANCHOR, SIZE)
        # Another graph is not tried: it would be another mail.
        self.assertEqual(tried, [(tried[0][0], attempt) for attempt in range(50)])

    def test_build_gives_up_after_fifty_naming_the_seed_and_the_reason(self):
        tried = []

        def never(graph, messages):
            tried.append(graph.attempt)
            raise Unsatisfiable("reason {}".format(graph.attempt))

        with mock.patch.object(families, "instantiate", never):
            with self.assertRaisesRegex(RuntimeError, "seed 11.*reason 49"):
                world.build(11, ANCHOR, SIZE)
        self.assertEqual(tried, list(range(50)))

    def test_evidence_messages_exist_and_carry_their_values(self):
        for seed in (1, 2, 11):
            _, messages, _, _, questions = parts(world.build(seed, ANCHOR, SIZE))
            texts = {m.message_id: every_text(m) for m in messages}
            for q in of(questions, "mail"):
                evidence = "\n".join(texts[i] for i in q.evidence)
                for v in q.key.required + q.key.items:
                    if v.kind == "id":
                        self.assertIn(v.value, evidence, (seed, q.id))
                    elif v.kind == "date":
                        self.assertIn(mail.fmt_date(date.fromisoformat(v.value)), evidence, (seed, q.id))
                    elif v.kind == "name":
                        self.assertIn(v.value, evidence, (seed, q.id))

    def test_key_name(self):
        self.assertEqual(world.key_name(11, ANCHOR, 5000), "s11-20261222-m5000-g{}".format(GENERATOR_VERSION))

    def test_the_seed_is_read_back_from_a_name(self):
        for seed in (0, 11, 4711, 900001, -3):
            self.assertEqual(world.seed_of(world.key_name(seed, ANCHOR, 5000)), seed)
        for name in ("", "world", "s11", "s11-m5000", "sx-20261222-m5000-g2", "old/s11-20261222-m5000-g2"):
            self.assertIsNone(world.seed_of(name), name)


class DevelopmentSeedTest(unittest.TestCase):
    """The tests build worlds, and a failing test prints their values where anyone can read them."""

    def test_every_seed_below_100_and_the_recorded_one_are_development_seeds(self):
        for seed in list(range(-2, 100)) + [900001]:
            self.assertTrue(world.is_development_seed(seed), seed)

    def test_no_other_seed_is(self):
        for seed in (100, 101, 4711, 900000, 900002):
            self.assertFalse(world.is_development_seed(seed), seed)


def answers(question):
    """(answers that hold just what the key wants, answers with one decoy each, beside that and alone)"""
    def said(value):
        return {"amount": lambda v: mail.fmt_amount(v), "date": lambda v: mail.fmt_date(date.fromisoformat(v)),
                "id": str, "name": str}[value.kind](value.value)

    right = ", ".join(map(said, question.key.required + question.key.items)) or "There is none."
    return right, [text for d in question.key.decoys for text in (said(d), right + " " + said(d))]


class KeysTest(unittest.TestCase):
    def test_in_25_worlds_the_right_answer_is_right_and_every_decoy_is_wrong(self):
        for seed in range(1, 26):
            for q in world.build(seed, ANCHOR, SIZE).questions:
                right, wrong = answers(q)
                self.assertEqual(score.verdict(right, q.key, "completed"), "right", (seed, q.id))
                self.assertTrue(wrong, (seed, q.id))
                for text in wrong:
                    self.assertEqual(score.verdict(text, q.key, "completed"), "wrong", (seed, q.id, text))


class GenerateTest(unittest.TestCase):
    def test_generate_twice_is_byte_identical(self):
        first, _ = made(self)
        second, _ = made(self)
        self.assertEqual(files(first), FILES)
        self.assertEqual(files(second), FILES)
        for name in FILES:
            self.assertTrue(filecmp.cmp(first / name, second / name, shallow=False), name)

    def test_another_seed_differs(self):
        first, _ = made(self)
        second, _ = made(self, seed=12)
        for name in FILES:
            self.assertFalse(filecmp.cmp(first / name, second / name, shallow=False), name)

    def test_manifest_hashes_match_the_files(self):
        out, manifest = made(self)
        self.assertEqual(json.loads((out / "manifest.json").read_bytes()), manifest)
        self.assertEqual(sorted(manifest["sha256"]), [f for f in FILES if f != "manifest.json"])
        for name, digest in manifest["sha256"].items():
            self.assertEqual(hashlib.sha256((out / name).read_bytes()).hexdigest(), digest, name)
        built = world.build(11, ANCHOR, SIZE)
        graph, messages, found, pages, _ = parts(built)
        boxes = {box: sum(m.box == box for m in messages) for box in ("inbox", "sent")}
        self.assertEqual(
            {k: v for k, v in manifest.items() if k != "sha256"},
            {"seed": 11, "anchor": "2026-12-22", "mail_size": SIZE, "generator_version": GENERATOR_VERSION,
             "attempt": graph.attempt, "web_attempt": found.attempt, "pages": len(pages), "messages": boxes,
             "memory_attempt": built.memory.attempt, "memory_lines": 13,
             "distinct_message_ids": len({m.message_id for m in messages})})
        for box, count in boxes.items():
            found = mailbox.mbox(str(out / "mail" / (box + ".mbox")), create=False)
            self.addCleanup(found.close)
            self.assertEqual([m["Message-ID"] for m in found],
                             [m.message_id for m in messages if m.box == box])

    def test_the_manifest_names_the_web_that_was_taken(self):
        real = web_families.instantiate

        def third(graph, found, pages):
            if found.attempt < 2:
                raise Unsatisfiable("not yet")
            return real(graph, found, pages)

        with mock.patch.object(web_families, "instantiate", third):
            out, manifest = made(self)
        self.assertEqual(manifest["web_attempt"], 2)
        self.assertEqual(world.verify(out), [])

    def test_json_is_sorted_indented_ascii_with_a_final_newline(self):
        out, _ = made(self)
        for name in ("facts.json", "questions.json", "manifest.json", "web/pages.json", "memory/l1.json"):
            data = (out / name).read_bytes()
            text = json.dumps(json.loads(data), sort_keys=True, indent=1) + "\n"
            self.assertEqual(data, text.encode("ascii"), name)
        graph = json.loads((out / "facts.json").read_bytes())
        self.assertEqual(graph["anchor"], "2026-12-22")
        self.assertRegex(graph["bookings"][0]["legs"][0]["depart"], r"^\d{4}-\d\d-\d\dT\d\d:\d\d:00\+00:00$")

    def test_load_questions_round_trips(self):
        out, _ = made(self)
        questions = world.load_questions(out)
        self.assertEqual(questions, world.build(11, ANCHOR, SIZE).questions)
        self.assertEqual([q.skill for q in questions], SKILLS)
        self.assertTrue(any(q.key.shapes for q in questions))

    def test_the_pages_are_written_as_the_server_reads_them(self):
        out, manifest = made(self)
        _, _, _, pages, _ = parts(world.build(11, ANCHOR, SIZE))
        written = json.loads((out / "web" / "pages.json").read_bytes())
        self.assertEqual(written, [web.record(page) for page in pages])
        self.assertEqual([r["path"] for r in written], sorted(r["path"] for r in written))
        self.assertEqual(manifest["pages"], len(written))
        index, by_path = webserver.load(out)
        self.assertEqual(list(by_path), [page.path for page in pages])
        # Each question's pages are there, under the paths its evidence names.
        for q in of(world.load_questions(out), "web"):
            self.assertTrue(q.evidence, q.id)
            for path in q.evidence:
                status, _, body = webserver.respond(index, by_path, "http://[::1]:1", "GET", "/" + path)
                self.assertEqual(status, 200, (q.id, path))
                self.assertIn(by_path[path]["title"].encode("ascii"), body)

    def test_questions_of_a_world_from_before_there_were_shapes_load(self):
        out, _ = made(self)
        found = json.loads((out / "questions.json").read_bytes())
        for q in found:
            del q["key"]["shapes"]
        (out / "questions.json").write_text(json.dumps(found))
        self.assertEqual({q.key.shapes for q in world.load_questions(out)}, {()})

    def test_questions_of_a_world_from_before_a_value_could_be_wrong_alone_load(self):
        out, _ = made(self)
        found = json.loads((out / "questions.json").read_bytes())
        self.assertEqual({q["id"] for q in found if q["key"]["wrong_alone"]}, {"web.two_pages", "knowledge.updated"})
        for q in found:
            del q["key"]["wrong_alone"]
        (out / "questions.json").write_text(json.dumps(found))
        self.assertEqual({q.key.wrong_alone for q in world.load_questions(out)}, {()})

    def test_the_bytes_of_a_small_world_are_pinned(self):
        """Worlds are reused by name, and the name holds the generator version."""
        _, manifest = made(self)
        self.assertEqual(
            (GENERATOR_VERSION, manifest["sha256"]), PINNED,
            "The generator writes other bytes than when this was pinned. If a version of it is in use, raise "
            "GENERATOR_VERSION in kbench/__init__.py; then pin the new version and digests here.")

    def test_the_mail_questions_are_those_of_version_4_but_for_one_value_of_one_key(self):
        """The digest is the one version 4 pinned for its `questions.json`, which held these eight alone.

        One value has left a key since: `mail.final_destination` no longer lists where the first leg
        ends as wrong. With that value put back, and without the field that version 8 gave every key
        (empty for mail), the bytes are those of version 4.
        """
        out, _ = made(self)
        eight = json.loads((out / "questions.json").read_bytes())[:8]
        self.assertEqual([q["key"].pop("wrong_alone") for q in eight], [[]] * 8)
        self.assertEqual({q["skill"] for q in eight}, {"mail"})
        trip = next(q for q in eight if q["id"] == "mail.final_destination")
        bookings = json.loads((out / "facts.json").read_bytes())["bookings"]
        (booking,) = [b for b in bookings if b["ref"] in trip["text"]]
        first = {"kind": "name", "value": booking["legs"][0]["dest"]}
        self.assertNotIn(first, trip["key"]["decoys"])
        trip["key"]["decoys"] = sorted(trip["key"]["decoys"] + [first], key=lambda v: v["value"])
        written = (json.dumps(eight, sort_keys=True, indent=1) + "\n").encode("ascii")
        self.assertEqual(hashlib.sha256(written).hexdigest(),
                         "d02a7c4b91c9375acc9f6ee980b41d5e99a902e7808ae7e5edd1be88fb28879b")

    def test_another_process_with_another_hash_seed_writes_the_same_bytes(self):
        """Python orders a set of texts differently from one process to the next, unless PYTHONHASHSEED is set."""
        script = ("import sys; from datetime import date; from pathlib import Path; from kbench import world; "
                  "world.generate(11, date(2026, 12, 22), Path(sys.argv[1]), {})".format(SIZE))
        for hash_seed in ("0", "7"):
            out = temp(self) / "world"
            subprocess.run([sys.executable, "-c", script, str(out)], check=True, timeout=120,
                           cwd=str(Path(world.__file__).resolve().parents[1]),
                           env=dict(os.environ, PYTHONHASHSEED=hash_seed))
            manifest = json.loads((out / "manifest.json").read_text(encoding="utf-8"))
            self.assertEqual(manifest["sha256"], PINNED[1], hash_seed)

    def test_verify_is_clean_and_catches_a_tampered_mbox(self):
        out, _ = made(self)
        self.assertEqual(world.verify(out), [])
        with open(out / "mail" / "inbox.mbox", "ab") as f:
            f.write(b"x")
        self.assertTrue(any("inbox.mbox" in p for p in world.verify(out)))

    def older(self, version: int, kept: list, questions: int, dropped: tuple):
        """A world as generator `version` wrote it: without the files and manifest entries added since."""
        out, manifest = made(self)
        for name in sorted(set(FILES) - set(kept)):
            (out / name).unlink()
            (out / name).parent.rmdir()
        asked = json.loads((out / "questions.json").read_bytes())[:questions]
        (out / "questions.json").write_text(json.dumps(asked, sort_keys=True, indent=1) + "\n")
        manifest = {name: value for name, value in manifest.items() if name not in dropped}
        manifest["generator_version"] = version
        manifest["sha256"] = {name: hashlib.sha256((out / name).read_bytes()).hexdigest()
                              for name in kept if name != "manifest.json"}
        (out / "manifest.json").write_text(json.dumps(manifest, sort_keys=True, indent=1) + "\n")
        self.assertEqual(files(out), kept)
        return out

    def test_a_world_of_generator_version_5_is_not_sound(self):
        """It has no memory, and its questions are not the forty this version asks."""
        out = self.older(5, FILES_5, 15, ("memory_attempt", "memory_lines"))
        self.assertEqual(world.verify(out), [
            "The world has generator version 5; this tool has generator version {}.".format(GENERATOR_VERSION),
            "memory/l1.json is missing."])

    def test_a_world_of_generator_version_4_is_not_sound(self):
        """It has neither a web nor a memory."""
        out = self.older(4, FILES_4, 8, ("memory_attempt", "memory_lines", "web_attempt", "pages"))
        self.assertEqual(world.verify(out), [
            "The world has generator version 4; this tool has generator version {}.".format(GENERATOR_VERSION),
            "web/pages.json is missing.",
            "memory/l1.json is missing."])

    def test_verify_reports_each_kind_of_problem(self):
        out, manifest = made(self)
        sent = (out / "mail" / "sent.mbox").read_bytes()

        (out / "facts.json").unlink()
        self.assertEqual(world.verify(out), ["facts.json is missing."])

        out, manifest = made(self)
        (out / "web" / "pages.json").unlink()
        self.assertEqual(world.verify(out), ["web/pages.json is missing."])

        out, manifest = made(self)
        pages = (out / "web" / "pages.json").read_bytes()
        (out / "web" / "pages.json").write_bytes(pages.replace(b"AUD 1", b"AUD 2", 1))
        self.assertEqual(world.verify(out), ["web/pages.json differs from the sha256 in the manifest."])

        out, manifest = made(self)
        with open(out / "mail" / "sent.mbox", "ab") as f:
            f.write(sent)
        found = world.verify(out)
        self.assertTrue(any("sent.mbox" in p and "messages" in p for p in found), found)

        out, manifest = made(self)
        manifest["generator_version"] = GENERATOR_VERSION + 1
        (out / "manifest.json").write_text(json.dumps(manifest))
        self.assertTrue(any("generator version" in p for p in world.verify(out)))

        out, manifest = made(self)
        (out / "questions.json").write_text("[{}]\n")
        self.assertTrue(any("questions" in p and "load" in p for p in world.verify(out)))

        out, manifest = made(self)
        (out / "manifest.json").unlink()
        self.assertEqual(world.verify(out), ["manifest.json is missing."])
        (out / "manifest.json").write_text("{")
        self.assertTrue(any("manifest.json" in p for p in world.verify(out)))


class CommandTest(unittest.TestCase):
    def run_cli(self, *argv, env=None):
        printed = io.StringIO()
        with mock.patch.dict(os.environ, env or {}), contextlib.redirect_stdout(printed):
            code = cli.main(list(argv))
        return code, printed.getvalue()

    def test_generate_writes_the_world_and_says_what_it_wrote(self):
        out = temp(self) / "w"
        code, printed = self.run_cli("generate", "--seed", "11", "--anchor", "2026-12-22",
                                     "--mail-size", str(SIZE), "--out", str(out))
        self.assertEqual(code, 0)
        self.assertEqual(files(out), FILES)
        counts = json.loads((out / "manifest.json").read_bytes())["messages"]
        self.assertEqual(printed.splitlines(), [
            str(out / "manifest.json"),
            "inbox: {} messages".format(counts["inbox"]),
            "sent: {} messages".format(counts["sent"]),
            "web: {} pages".format(len(json.loads((out / "web" / "pages.json").read_bytes()))),
            "memory: 13 lines"])

    def test_the_default_place_is_under_the_benchmark_home(self):
        root = temp(self)
        for env, home in (({"KBENCH_HOME": str(root / "b"), "HOME": str(root / "h")}, root / "b"),
                          ({"KBENCH_HOME": "", "HOME": str(root / "h")},
                           root / "h" / ".local" / "share" / "kastellan-bench")):
            code, _ = self.run_cli("generate", "--seed", "11", "--anchor", "2026-12-22",
                                   "--mail-size", str(SIZE), env=env)
            self.assertEqual(code, 0)
            self.assertEqual(files(home / "worlds" / "s11-20261222-m600-g{}".format(GENERATOR_VERSION)), FILES)
            self.assertEqual(home.stat().st_mode & 0o777, 0o700)

    def test_the_anchor_defaults_to_today_in_utc(self):
        out = temp(self) / "w"
        before = datetime.now(timezone.utc).date()
        self.run_cli("generate", "--seed", "11", "--mail-size", str(SIZE), "--out", str(out))
        after = datetime.now(timezone.utc).date()
        anchor = json.loads((out / "manifest.json").read_bytes())["anchor"]
        self.assertIn(anchor, (before.isoformat(), after.isoformat()))

    def test_too_small_a_mail_size_is_said_without_a_traceback(self):
        out = temp(self) / "w"
        with contextlib.redirect_stderr(io.StringIO()) as err:
            code, printed = self.run_cli("generate", "--seed", "11", "--anchor", "2026-12-22",
                                         "--mail-size", "10", "--out", str(out))
        self.assertEqual((code, printed), (2, ""))
        self.assertRegex(err.getvalue(), r"^kbench generate: mail_size 10 is too small: .* \d+ messages\n$")
        self.assertFalse(out.exists())

    def test_any_other_value_error_shows_its_traceback(self):
        with mock.patch.object(world, "generate", side_effect=ValueError("odd")), \
                contextlib.redirect_stderr(io.StringIO()) as err:
            code, _ = self.run_cli("generate", "--seed", "11", "--out", str(temp(self) / "w"))
        self.assertEqual(code, 1)
        self.assertRegex(err.getvalue(), r"^Traceback[\s\S]*\nValueError: odd\n$")

    def test_a_problem_found_by_verify_exits_1(self):
        out = temp(self) / "w"
        with mock.patch.object(world, "verify", return_value=["something is wrong."]), \
                contextlib.redirect_stderr(io.StringIO()) as err:
            code, _ = self.run_cli("generate", "--seed", "11", "--anchor", "2026-12-22",
                                   "--mail-size", str(SIZE), "--out", str(out))
        self.assertEqual(code, 1)
        self.assertIn("something is wrong.", err.getvalue())


if __name__ == "__main__":
    unittest.main()
