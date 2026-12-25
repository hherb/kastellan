"""`kbench realism`: a private file of questions, asked of the live agent as deployed."""
from __future__ import annotations

import io
import json
import os
import signal
from contextlib import contextmanager, redirect_stderr, redirect_stdout
from pathlib import Path

from kbench import __main__, asking, guard, lifecycle, realism

from .runs import Case

QUESTIONS = ["What did the plumber charge in March?", "When is the dentist?"]
ANSWER = "AUD 1,284.37, paid on the third."
# What `ask` says when the floor it was given is below the one it reads from the question's wording.
WARNING = ('2026-12-24T01:02:03.000000Z  WARN kastellan_cli::ask: an operator classification floor '
           '(--classification-floor / classification_floor) suppressed an elevation the keyword classifier would '
           'have made inferred_class="Personal" inferred_signals=["my_email"] operator_floor="Public"\n')


class RealismCase(Case):
    def setUp(self):
        super().setUp()
        self.live = "active"
        self.program = Path(self.env["HOME"]) / ".local" / "lib" / "kastellan" / "kastellan-cli"
        self.program.parent.mkdir(parents=True)
        self.program.write_text("#!/bin/sh\n")
        self.file = self.p.home / "realism.txt"
        self.file.write_text("# the plumber\n" + QUESTIONS[0] + "\n\n   \n  " + QUESTIONS[1] + "  \n#" + "x\n")
        self.file.chmod(0o600)
        self.out = self.tmp / "runs" / "realism-20261224T010203"
        # What the fake `ask` does, child by child: its exit status, or None for one that does not end.
        self.ends = []
        # Child by child: whether `ask` says that the floor it was given kept a higher one from being set.
        self.warns = []
        self.env.update(KASTELLAN_DATA_DIR="/bench/data", XDG_RUNTIME_DIR="/run/user/1000", PATH="/usr/bin",
                        DBUS_SESSION_BUS_ADDRESS="unix:path=/run/user/1000/bus", SECRET_TOKEN="hush")

    def child(self):
        case = self

        class Child:
            def __init__(self, argv, **kwargs):
                self.argv, self.env, self.signals = argv, kwargs["env"], []
                case.assertIs(kwargs["stdin"], __import__("subprocess").DEVNULL)
                case.children.append(self)
                self.returncode = case.ends.pop(0) if case.ends else 0
                kwargs["stderr"].write("ask: submitted task {} (lane=fast); waiting for completion\n".format(
                    40 + len(case.children)).encode())
                if case.warns and case.warns.pop(0):
                    kwargs["stderr"].write(WARNING.encode())
                if self.returncode is not None:
                    kwargs["stdout"].write((ANSWER + "\n").encode())

            def poll(self):
                if isinstance(self.returncode, BaseException):
                    error, self.returncode = self.returncode, None
                    raise error
                return self.returncode

            def send_signal(self, number):
                self.signals.append(number)
                self.returncode = 130

            def kill(self):
                self.returncode = -9

            def wait(self, timeout):
                return self.returncode

        return Child

    def go(self, questions=None):
        return realism.run(self.p, questions or QUESTIONS, self.out, env=self.env, call=self.call,
                           popen=self.child(), now=self.clock.now, sleep=self.clock.sleep, clock=lambda: 0,
                           say=self.said.append)

    def refused(self, pattern):
        with self.assertRaisesRegex(lifecycle.Refused, pattern):
            self.go()
        self.assertEqual(self.children, [])
        self.assertFalse(self.out.exists())


class QuestionsTest(RealismCase):
    def test_the_questions_are_the_lines_that_are_not_blank_and_no_comment(self):
        self.assertEqual(realism.questions(self.file), QUESTIONS)

    def test_a_file_that_is_not_there_or_holds_no_question_is_refused(self):
        with self.assertRaisesRegex(lifecycle.Refused, "there is no"):
            realism.questions(self.p.home / "none.txt")
        self.file.write_text("# nothing yet\n\n")
        with self.assertRaisesRegex(lifecycle.Refused, "holds no question"):
            realism.questions(self.file)

    def test_a_file_that_others_can_read_is_refused(self):
        """The questions are about the operator's own mail."""
        for mode in (0o640, 0o604, 0o660, 0o610, 0o601, 0o620, 0o602):
            self.file.chmod(mode)
            with self.assertRaisesRegex(lifecycle.Refused, "chmod 600"):
                realism.questions(self.file)


    def test_a_byte_order_mark_does_not_turn_a_first_comment_into_a_question(self):
        """An editor that writes one would otherwise have the comment asked of the live agent (issue 1106)."""
        self.file.write_bytes(b"\xef\xbb\xbf" + self.file.read_bytes())
        self.assertEqual(realism.questions(self.file), QUESTIONS)

    def test_a_question_that_ask_would_read_as_a_flag_is_refused_by_its_line_and_not_shown(self):
        """`kastellan-cli ask` takes every word that begins with `--` for a flag (ask.rs), so such a line
        would end with an error and no task. The refusal names the line, never its words."""
        self.file.write_text("# c\n" + QUESTIONS[0] + "\n  --secret plan of the plumber?\n")
        with self.assertRaisesRegex(lifecycle.Refused, "line 3 .*begins with `--`") as refused:
            realism.questions(self.file)
        self.assertNotIn("plumber", str(refused.exception))
        # One dash is no flag to `ask`, and neither is a dash further on.
        self.file.write_text("-5 degrees: which day?\nWhat is --long for?\n")
        self.assertEqual(realism.questions(self.file), ["-5 degrees: which day?", "What is --long for?"])


class RunTest(RealismCase):
    def test_it_is_refused_while_a_benchmark_instance_is_up(self):
        self.patch(lifecycle, "is_up", lambda p: True)
        self.refused("benchmark instance is up")

    def test_it_is_refused_while_an_up_or_a_down_is_at_work(self):
        """An `up` that has not written its instance file yet is not "up", but its daemon may run
        already (issue 1106): the lock that `up` and `down` hold says so."""
        handle = guard.take_lock(self.p.run / lifecycle._LOCK)
        self.addCleanup(os.close, handle)
        self.refused("another kbench")

    def test_no_up_can_start_while_it_asks_and_one_can_afterwards(self):
        held = []
        child = self.child()

        def asked(*args, **kwargs):
            try:
                os.close(guard.take_lock(self.p.run / lifecycle._LOCK))
                held.append(False)
            except BlockingIOError:
                held.append(True)
            return child(*args, **kwargs)

        realism.run(self.p, QUESTIONS, self.out, env=self.env, call=self.call, popen=asked, now=self.clock.now,
                    sleep=self.clock.sleep, clock=lambda: 0, say=self.said.append)
        self.assertEqual(held, [True, True])
        os.close(guard.take_lock(self.p.run / lifecycle._LOCK))

    def test_it_is_refused_when_the_live_core_does_not_run_or_that_cannot_be_told(self):
        self.live = "inactive"
        self.refused("live core does not run")
        self.live = ""
        self.refused("could not tell")

    def test_it_is_refused_without_the_installed_program(self):
        self.program.unlink()
        self.refused("kastellan-cli")

    def test_each_question_is_asked_with_the_installed_program_as_a_person_would(self):
        self.assertEqual(self.go(), 0)
        self.assertEqual([child.argv for child in self.children],
                         [asking.ask_argv(self.program, question) for question in QUESTIONS])
        self.assertEqual(self.children[0].argv,
                         [str(self.program), "ask", "--classification-floor", "Public", QUESTIONS[0]])

    def test_the_child_is_given_nothing_of_the_benchmark_and_no_setting(self):
        self.go()
        for child in self.children:
            self.assertEqual(child.env, {
                "HOME": self.env["HOME"], "USER": "u", "PATH": "/usr/bin", "XDG_RUNTIME_DIR": "/run/user/1000",
                "DBUS_SESSION_BUS_ADDRESS": "unix:path=/run/user/1000/bus"})
        self.assertEqual(realism.ENV, ("HOME", "USER", "PATH", "XDG_RUNTIME_DIR", "DBUS_SESSION_BUS_ADDRESS"))

    def test_a_variable_that_is_not_set_is_not_made_up(self):
        del self.env["DBUS_SESSION_BUS_ADDRESS"]
        self.go()
        self.assertNotIn("DBUS_SESSION_BUS_ADDRESS", self.children[0].env)

    def test_the_answers_are_kept_for_the_operator_alone_to_grade(self):
        self.go()
        text = (self.out / "answers.md").read_text()
        for question in QUESTIONS:
            self.assertIn("Question: " + question, text)
        self.assertEqual(text.count("    " + ANSWER), 2)
        self.assertEqual(text.count("\nGrade:\n"), 2)
        self.assertIn("- exit status: 0", text)
        self.assertEqual(os.stat(self.out).st_mode & 0o777, 0o700)
        for name in ("answers.md", "realism.json"):
            self.assertEqual(os.stat(self.out / name).st_mode & 0o777, 0o600)

    def test_the_other_file_and_what_is_said_hold_no_question_and_no_answer(self):
        self.go()
        told = (self.out / "realism.json").read_text() + "\n".join(self.said)
        for private in QUESTIONS + [ANSWER, "plumber", "1,284"]:
            self.assertNotIn(private, told)
        found = json.loads((self.out / "realism.json").read_text())
        self.assertEqual(found["asked"], [
            {"number": 1, "seconds": 0.0, "exit_code": 0, "timed_out": False, "task_id": 41, "answer_chars": 33,
             "floor_held": False},
            {"number": 2, "seconds": 0.0, "exit_code": 0, "timed_out": False, "task_id": 42, "answer_chars": 33,
             "floor_held": False}])
        self.assertEqual((found["realism_id"], found["questions"]), (self.out.name, 2))
        self.assertEqual(self.said[-2:], ["1/2: 0 s, exit status 0", "2/2: 0 s, exit status 0"])

    def test_a_floor_that_was_held_below_what_the_wording_asks_for_is_recorded_and_said(self):
        """The floor is given, so `ask` does not raise it from the question's words; it only says that it
        would have. That is kept for the question, without the class and without the words that it found."""
        self.warns = [True, False]
        self.assertEqual(self.go(), 0)
        asked = json.loads((self.out / "realism.json").read_text())["asked"]
        self.assertEqual([found["floor_held"] for found in asked], [True, False])
        first, second = (self.out / "answers.md").read_text().split("\n## 2\n")
        self.assertIn("\n- floor: Public, below what the wording of the question asks for\n", first)
        self.assertNotIn("- floor:", second)
        self.assertEqual(self.said[-2:], [
            "1/2: 0 s, exit status 0, the floor was held below what its wording asks for",
            "2/2: 0 s, exit status 0"])
        told = (self.out / "realism.json").read_text() + "\n".join(self.said)
        for private in ("Personal", "my_email", "inferred"):
            self.assertNotIn(private, told)

    def test_an_ask_that_does_not_end_is_interrupted_and_the_next_question_is_still_asked(self):
        self.ends = [None, 0]
        self.assertEqual(self.go(), 1)
        self.assertEqual(self.children[0].signals, [signal.SIGINT])
        self.assertEqual(len(self.children), 2)
        asked = json.loads((self.out / "realism.json").read_text())["asked"]
        self.assertEqual([(found["timed_out"], found["exit_code"]) for found in asked], [(True, 130), (False, 0)])
        self.assertGreaterEqual(asked[0]["seconds"], asking.ASK_LIMIT_S)
        self.assertIn("1/2: 1200 s, exit status 130, ended after the limit", self.said)

    def test_the_task_of_an_ask_that_did_not_end_is_cancelled_with_the_installed_program(self):
        """An `ask` that had to be killed never cancelled its task, which would go on in the live agent
        beside the next question (issue 1106). The cancel is given what the `ask` was given and no more."""
        envs = []

        def call(argv, **kwargs):
            if argv[0] != "systemctl":
                envs.append((argv, kwargs["env"]))
            return self.call(argv, **kwargs)

        self.ends = [None, 0]
        realism.run(self.p, QUESTIONS, self.out, env=self.env, call=call, popen=self.child(), now=self.clock.now,
                    sleep=self.clock.sleep, clock=lambda: 0, say=self.said.append)
        # The first child's task is 41; the second ended in time and is not cancelled.
        self.assertEqual(self.cli_calls, [["tasks", "cancel", "41"]])
        ((argv, env),) = envs
        self.assertEqual(argv[0], str(self.program))
        self.assertEqual(env, self.children[0].env)

    def test_a_cancel_that_fails_is_said_without_a_word_of_the_question_and_the_next_is_asked(self):
        def call(argv, **kwargs):
            if argv[0] == "systemctl":
                return self.call(argv, **kwargs)
            raise OSError("no such program")

        self.ends = [None, 0]
        code = realism.run(self.p, QUESTIONS, self.out, env=self.env, call=call, popen=self.child(),
                           now=self.clock.now, sleep=self.clock.sleep, clock=lambda: 0, say=self.said.append)
        self.assertEqual((code, len(self.children)), (1, 2))
        self.assertIn("  `tasks cancel 41` failed: OSError", self.said)

    def test_a_cancel_that_ends_with_an_error_is_said_by_its_exit_status_alone(self):
        def call(argv, **kwargs):
            done = self.call(argv, **kwargs)
            if argv[0] != "systemctl":
                done.returncode, done.stderr = 1, "tasks cancel: no such task: the plumber\n"
            return done

        self.ends = [None, 0]
        realism.run(self.p, QUESTIONS, self.out, env=self.env, call=call, popen=self.child(), now=self.clock.now,
                    sleep=self.clock.sleep, clock=lambda: 0, say=self.said.append)
        self.assertIn("  `tasks cancel 41` ended with exit status 1", self.said)
        self.assertNotIn("plumber", "\n".join(self.said))

    def test_an_ask_that_submitted_no_task_has_none_to_cancel(self):
        self.ends = [None]
        self.patch(realism, "_TASK_ID", __import__("re").compile("never"))
        self.go(QUESTIONS[:1])
        self.assertEqual(self.cli_calls, [])

    def test_a_directory_of_answers_that_is_there_already_is_never_written_into(self):
        """Its name holds the second it began in; one that exists is another check's, with its answers."""
        self.out.mkdir(parents=True)
        with self.assertRaises(FileExistsError):
            self.go()
        self.assertEqual(self.children, [])

    def test_a_signal_while_it_asks_is_held_as_an_interrupt(self):
        """`guard.interrupts` turns a SIGTERM into the interrupt that ends the `ask` and keeps the files."""
        inside, asked_inside = [], []

        @contextmanager
        def interrupts():
            inside.append(True)
            try:
                yield
            finally:
                inside.pop()

        child = self.child()

        def asked(*args, **kwargs):
            asked_inside.append(bool(inside))
            return child(*args, **kwargs)

        self.patch(guard, "interrupts", interrupts)
        realism.run(self.p, QUESTIONS, self.out, env=self.env, call=self.call, popen=asked, now=self.clock.now,
                    sleep=self.clock.sleep, clock=lambda: 0, say=self.said.append)
        self.assertEqual(asked_inside, [True, True])

    def test_an_ask_that_failed_is_recorded_and_makes_the_exit_status_1(self):
        self.ends = [0, 1]
        self.assertEqual(self.go(), 1)
        self.assertIn("- exit status: 1", (self.out / "answers.md").read_text())

    def test_an_interrupt_ends_the_ask_and_keeps_what_was_asked_so_far(self):
        self.ends = [0, KeyboardInterrupt()]
        with self.assertRaises(KeyboardInterrupt):
            self.go()
        self.assertEqual(self.children[1].signals, [signal.SIGINT])
        text = (self.out / "answers.md").read_text()
        self.assertIn("Question: " + QUESTIONS[0], text)
        self.assertNotIn(QUESTIONS[1], text)
        self.assertEqual(len(json.loads((self.out / "realism.json").read_text())["asked"]), 1)


class CommandTest(RealismCase):
    def run_main(self, *more):
        seen = []
        self.patch(os, "environ", dict(self.env, KBENCH_RUNS=str(self.tmp / "runs")))
        self.patch(realism, "run", lambda p, questions, out, **kwargs: seen.append((questions, out)) or 0)
        self.err = io.StringIO()
        with redirect_stdout(io.StringIO()), redirect_stderr(self.err):
            code = __main__.main(["realism"] + list(more))
        return code, seen

    def test_the_questions_are_those_of_the_file_in_the_benchmark_home_unless_another_is_named(self):
        code, ((questions, out),) = self.run_main()
        self.assertEqual((code, questions, out.parent), (0, QUESTIONS, self.tmp / "runs"))
        self.assertRegex(out.name, r"^realism-\d{8}T\d{6}$")
        other = self.tmp / "other.txt"
        other.write_text("One more?\n")
        other.chmod(0o600)
        code, ((questions, _),) = self.run_main("--questions", str(other))
        self.assertEqual(questions, ["One more?"])

    def test_a_refusal_is_said_and_gives_2(self):
        self.file.unlink()
        code, seen = self.run_main()
        self.assertEqual((code, seen), (2, []))
        self.assertIn("kbench realism: there is no", self.err.getvalue())


if __name__ == "__main__":
    import unittest
    unittest.main()
