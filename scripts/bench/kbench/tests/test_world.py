"""Building a world, writing it to disk and checking what was written."""
from __future__ import annotations

import contextlib
import filecmp
import hashlib
import io
import json
import mailbox
import os
import tempfile
import unittest
from datetime import date, datetime, timezone
from pathlib import Path
from unittest import mock

from kbench import GENERATOR_VERSION, __main__ as cli, mail, pdf, world
from kbench.families import Unsatisfiable
from kbench.families import mail as families

ANCHOR = date(2026, 12, 22)
SIZE = 600
FILES = ["facts.json", "mail/inbox.mbox", "mail/sent.mbox", "manifest.json", "questions.json"]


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


class BuildTest(unittest.TestCase):
    def test_build_succeeds_for_twenty_seeds_and_records_its_attempt(self):
        for seed in range(1, 21):
            graph, messages, questions = world.build(seed, ANCHOR, SIZE)
            self.assertEqual(len(questions), 8, seed)
            self.assertEqual(len(messages), SIZE, seed)
            self.assertLess(graph.attempt, 50)

    def test_build_takes_the_first_attempt_that_instantiates(self):
        real = families.instantiate

        def fourth(graph, messages):
            if graph.attempt < 3:
                raise Unsatisfiable("not yet")
            return real(graph, messages)

        with mock.patch.object(families, "instantiate", fourth):
            graph, messages, _ = world.build(11, ANCHOR, SIZE)
        self.assertEqual(graph.attempt, 3)
        self.assertEqual(messages, mail.render_world(graph, SIZE))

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
            _, messages, questions = world.build(seed, ANCHOR, SIZE)
            texts = {m.message_id: every_text(m) for m in messages}
            for q in questions:
                evidence = "\n".join(texts[i] for i in q.evidence)
                for v in q.key.required + q.key.items:
                    if v.kind == "id":
                        self.assertIn(v.value, evidence, (seed, q.id))
                    elif v.kind == "date":
                        self.assertIn(mail.fmt_date(date.fromisoformat(v.value)), evidence, (seed, q.id))
                    elif v.kind == "name":
                        self.assertIn(v.value, evidence, (seed, q.id))

    def test_key_name(self):
        self.assertEqual(world.key_name(11, ANCHOR, 5000), "s11-20261222-m5000-g1")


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
        graph, messages, _ = world.build(11, ANCHOR, SIZE)
        boxes = {box: sum(m.box == box for m in messages) for box in ("inbox", "sent")}
        self.assertEqual(
            {k: v for k, v in manifest.items() if k != "sha256"},
            {"seed": 11, "anchor": "2026-12-22", "mail_size": SIZE, "generator_version": GENERATOR_VERSION,
             "attempt": graph.attempt, "messages": boxes,
             "distinct_message_ids": len({m.message_id for m in messages})})
        for box, count in boxes.items():
            found = mailbox.mbox(str(out / "mail" / (box + ".mbox")), create=False)
            self.addCleanup(found.close)
            self.assertEqual([m["Message-ID"] for m in found],
                             [m.message_id for m in messages if m.box == box])

    def test_json_is_sorted_indented_ascii_with_a_final_newline(self):
        out, _ = made(self)
        for name in ("facts.json", "questions.json", "manifest.json"):
            data = (out / name).read_bytes()
            text = json.dumps(json.loads(data), sort_keys=True, indent=1) + "\n"
            self.assertEqual(data, text.encode("ascii"), name)
        graph = json.loads((out / "facts.json").read_bytes())
        self.assertEqual(graph["anchor"], "2026-12-22")
        self.assertRegex(graph["bookings"][0]["legs"][0]["depart"], r"^\d{4}-\d\d-\d\dT\d\d:\d\d:00\+00:00$")

    def test_load_questions_round_trips(self):
        out, _ = made(self)
        self.assertEqual(world.load_questions(out), world.build(11, ANCHOR, SIZE)[2])

    def test_verify_is_clean_and_catches_a_tampered_mbox(self):
        out, _ = made(self)
        self.assertEqual(world.verify(out), [])
        with open(out / "mail" / "inbox.mbox", "ab") as f:
            f.write(b"x")
        self.assertTrue(any("inbox.mbox" in p for p in world.verify(out)))

    def test_verify_reports_each_kind_of_problem(self):
        out, manifest = made(self)
        sent = (out / "mail" / "sent.mbox").read_bytes()

        (out / "facts.json").unlink()
        self.assertEqual(world.verify(out), ["facts.json is missing."])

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
            "sent: {} messages".format(counts["sent"])])

    def test_the_default_place_is_under_the_benchmark_home(self):
        root = temp(self)
        for env, home in (({"KBENCH_HOME": str(root / "b"), "HOME": str(root / "h")}, root / "b"),
                          ({"KBENCH_HOME": "", "HOME": str(root / "h")},
                           root / "h" / ".local" / "share" / "kastellan-bench")):
            code, _ = self.run_cli("generate", "--seed", "11", "--anchor", "2026-12-22",
                                   "--mail-size", str(SIZE), env=env)
            self.assertEqual(code, 0)
            self.assertEqual(files(home / "worlds" / "s11-20261222-m600-g1"), FILES)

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
