"""The runner. `ask` is a fake Popen that appends to an audit mirror in a temp directory."""
from __future__ import annotations

import hashlib
import io
import json
import os
import re
import signal
import tempfile
import unittest
from contextlib import redirect_stderr, redirect_stdout
from dataclasses import asdict
from pathlib import Path
from subprocess import CompletedProcess, TimeoutExpired
from unittest import mock

from kbench import __main__, guard, instance, lifecycle, runner, score
from kbench.families import Key, Question, Value
from kbench.runner import Context, RunError, ask_one, select

HEAD = "{:<8}  {:<32}  BODY\n".format("ID", "CREATED_AT")
WORLD = "s5-20261222-m50-g1"


def question(name, skill="mail", split="dev", quick=True):
    return Question(skill + "." + name, skill, skill + "." + name, split, quick, "Text of {}?".format(name),
                    Key((Value("amount", 128437),), (), ()), ("m1",))


Q = question("one")
QUESTIONS = [Q, question("two"), question("slow", quick=False), question("held", split="test", quick=False),
             question("three"), question("four")]
WEB = [question("page", "web"), question("pages", "web"), question("long", "web", quick=False),
       question("sites", "web"), question("gone", "web", split="test", quick=False), question("more", "web")]


class Clock:
    def __init__(self):
        self.time = 0.0

    def now(self):
        return self.time

    def sleep(self, seconds):
        self.time += seconds


class Case(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.tmp = Path(tmp.name).resolve()
        self.env = {"HOME": str(self.tmp / "h"), "KBENCH_HOME": str(self.tmp / "bench"), "USER": "u"}
        self.p = instance.paths(self.env)
        for made in (self.p.state, self.p.artifacts, self.p.run, self.p.prompts, self.p.worlds / WORLD, self.tmp / "rows"):
            made.mkdir(parents=True)
        self.clock = Clock()
        self.children, self.cli_calls, self.said, self.l1 = [], [], [], []
        self.ids, self.live = 0, "inactive"
        self.on_cancel = lambda task_id: None
        self.ctx = self.context(self.call)

    def context(self, call):
        return Context(self.p.bin / "kastellan-cli", {}, self.p.state, self.p.artifacts, self.tmp / "rows",
                       call, self.said.append)

    def patch(self, target, name, value):
        patcher = mock.patch.object(target, name, value)
        patcher.start()
        self.addCleanup(patcher.stop)

    def call(self, argv, **kwargs):
        """Stands in for `subprocess.run`, with an L1 store behind `memory l1`."""
        self.assertGreater(kwargs["timeout"], 0)
        if argv[0] == "systemctl":
            self.assertEqual(argv[2], "is-active")
            return CompletedProcess(argv, 0, self.live + "\n" if self.live else "", "")
        if argv[0] == "git":
            return CompletedProcess(argv, 0, "abc\n" if "rev-parse" in argv else " M f\n", "")
        args = argv[1:]
        self.cli_calls.append(args)
        out = ""
        if args == ["memory", "l1", "list", "--all"]:
            out = HEAD + "".join("{:<8}  {:<32}  {}\n".format(n, "2026-12-22 6:31:00.5 +00:00:00", body)
                                 for n, body in self.l1)
        elif args[:3] == ["memory", "l1", "remove"]:
            self.l1 = [row for row in self.l1 if str(row[0]) != args[3]]
            out = "removed id={}\n".format(args[3])
        elif args[:2] == ["tasks", "cancel"]:
            self.on_cancel(int(args[2]))
        return CompletedProcess(argv, 0, out, "")

    def audit(self, action, actor="scheduler", **payload):
        self.ids += 1
        with open(str(self.p.state / "audit-2026-12-22.jsonl"), "a") as log:
            log.write(json.dumps({"id": self.ids, "actor": actor, "action": action, "payload": payload,
                                  "ts": "t"}) + "\n")

    def finalize(self, task_id, state, **more):
        self.audit("task.finalize", **dict({"task_id": task_id, "state": state, "plan_count": 1,
                                            "total_llm_calls": 3, "total_dispatch_calls": 1}, **more))

    def fake_ask(self, *, insight=None, exit_code=0, stdout="AUD 1,284.37\n", finalize="completed", ends=True, dies_of=None,
                 stderr="ask: submitted task {} (lane=fast); waiting for completion\u2026\n", on_poll=None):
        """A Popen whose child ends at once, or (`ends=False`) only by the signal `dies_of`."""
        case = self

        class Child:
            def __init__(self, argv, **kwargs):
                case.assertEqual(argv[:4], [str(case.p.bin / "kastellan-cli"), "ask",
                                            "--classification-floor", "Public"])
                self.text, self.env = argv[4], kwargs["env"]
                self.returncode, self.signals = None, []
                case.children.append(self)
                self.task = len(case.children) + 6
                kwargs["stderr"].write(stderr.format(self.task).encode("utf-8"))
                if ends:
                    kwargs["stdout"].write(stdout.encode("utf-8"))
                    self.returncode = exit_code
                    case.audit("mail.search", "tool:mail")
                case.audit("task.running", task_id=self.task, lane="fast")
                if finalize:
                    case.audit("plan.formulate", "agent", task_id=self.task, plan_count=1, l1_insight=insight)
                    case.finalize(self.task, finalize)

            def poll(self):
                if on_poll:
                    on_poll(self)
                return self.returncode

            def send_signal(self, number):
                self.signals.append(number)
                if number == dies_of:
                    self.returncode = 130

            def kill(self):
                self.send_signal(signal.SIGKILL)
                self.returncode = -9

            def wait(self, timeout):
                return self.returncode

        return Child

    def ask(self, fake):
        return ask_one(Q, self.ctx, fake, self.clock.now, self.clock.sleep)


class SelectTest(unittest.TestCase):
    def ids(self, size, split):
        return [q.id[5:] for q in select(QUESTIONS, size, split)]

    def both(self, size, split, skills=None):
        return [q.id for q in select(WEB[:2] + QUESTIONS + WEB[2:], size, split, skills)]

    def test_the_sizes(self):
        self.assertEqual(runner.SIZES, {"quick": {"mail": 3, "web": 3}, "all": {"mail": None, "web": None}})
        self.assertEqual(runner.SKILLS, ("mail", "web"))

    def test_quick_takes_three_quick_questions_of_each_skill_mail_first(self):
        self.assertEqual(self.both("quick", "dev"), ["mail.one", "mail.two", "mail.three",
                                                     "web.page", "web.pages", "web.sites"])
        self.assertEqual(self.both("quick", "test"), [])

    def test_all_takes_every_question_of_the_split_skill_by_skill(self):
        self.assertEqual(self.both("all", "test"), ["mail.held", "web.gone"])
        self.assertEqual(self.both("all", "dev"), ["mail.one", "mail.two", "mail.slow", "mail.three", "mail.four",
                                                   "web.page", "web.pages", "web.long", "web.sites", "web.more"])

    def test_only_the_skills_named_are_asked_about_in_the_order_of_the_size(self):
        self.assertEqual(self.both("quick", "dev", ["web"]), ["web.page", "web.pages", "web.sites"])
        self.assertEqual(self.both("quick", "dev", ("mail",)), ["mail.one", "mail.two", "mail.three"])
        self.assertEqual(self.both("quick", "dev", ["web", "mail", "web"]), self.both("quick", "dev"))
        self.assertEqual(self.both("all", "test", ["web"]), ["web.gone"])
        self.assertEqual(self.both("all", "both", []), [])
        self.assertEqual(runner.skills_of("quick", None), ("mail", "web"))
        self.assertEqual(runner.skills_of("all", ["web", "calendar"]), ("web",))

    def test_select_quick_takes_the_three_quick_mail_questions(self):
        self.assertEqual(self.ids("quick", "dev"), ["one", "two", "three"])
        self.assertEqual(self.ids("quick", "test"), [])

    def test_select_all_takes_every_question_of_the_split(self):
        self.assertEqual(self.ids("all", "dev"), ["one", "two", "slow", "three", "four"])
        self.assertEqual(self.ids("all", "test"), ["held"])
        self.assertEqual(self.ids("all", "both"), [q.id[5:] for q in QUESTIONS])


class AskTest(Case):
    def test_a_completed_ask_is_recorded_with_its_numbers(self):
        self.audit("mail.search", "tool:mail")  # an earlier question's
        self.assertEqual(self.ask(self.fake_ask()), {
            "question_id": Q.id, "task_id": 7, "state": "completed", "answer": "AUD 1,284.37\n", "exit_code": 0,
            "seconds": 0.0, "planner_calls": 3, "dispatch_calls": 1, "tool_calls": {"mail.search": 1},
            "failed_tool_calls": {}})
        self.assertEqual(self.children[0].text, Q.text)
        rows = [json.loads(line) for line in (self.tmp / "rows" / "mail.one.jsonl").read_text().splitlines()]
        self.assertEqual([row["id"] for row in rows], [2, 3, 4, 5])
        self.assertEqual(self.cli_calls, [])

    def test_the_state_is_the_one_the_task_was_finalized_with(self):
        self.assertEqual(self.ask(self.fake_ask(finalize="blocked", exit_code=1))["state"], "blocked")

    def test_a_parked_task_is_cancelled_and_recorded(self):
        rec = self.ask(self.fake_ask(exit_code=0, stdout="", finalize=None))
        self.assertEqual(rec["state"], "parked")
        self.assertIsNone(rec["planner_calls"])
        self.assertIn(["tasks", "cancel", "7"], self.cli_calls)
        self.assertGreaterEqual(self.clock.time, 60)

    def test_a_cancel_that_hangs_does_not_lose_the_record(self):
        def call(argv, **kwargs):
            raise TimeoutExpired(argv, kwargs["timeout"])

        self.ctx = self.context(call)
        self.assertEqual(self.ask(self.fake_ask(finalize=None))["state"], "parked")
        self.assertIn("TimeoutExpired", self.said[0])

    def test_an_ask_past_the_limit_is_interrupted_then_recorded_as_failed(self):
        rec = self.ask(self.fake_ask(ends=False, finalize=None))
        self.assertEqual(self.children[0].signals, [signal.SIGINT, signal.SIGKILL])
        self.assertEqual(rec["state"], "timed_out")
        self.assertGreaterEqual(rec["seconds"], 20 * 60 + 30)
        self.assertEqual(score.verdict("AUD 1,284.37", Q.key, rec["state"]), "failed")
        self.assertEqual(self.cli_calls, [["tasks", "cancel", "7"]])

    def test_an_ask_that_heeds_the_interrupt_is_not_killed_and_still_timed_out(self):
        rec = self.ask(self.fake_ask(ends=False, dies_of=signal.SIGINT, finalize="cancelled"))
        self.assertEqual(self.children[0].signals, [signal.SIGINT])
        self.assertEqual((rec["state"], rec["exit_code"]), ("timed_out", 130))

    def test_an_interrupt_ends_the_ask_before_it_goes_on(self):
        for dies_of, signals in ((signal.SIGINT, [signal.SIGINT]), (None, [signal.SIGINT, signal.SIGKILL])):
            self.clock.time = 0
            armed = []

            def once(child):
                if self.clock.time > 5 and not armed:
                    armed.append(1)
                    raise KeyboardInterrupt

            with self.assertRaises(KeyboardInterrupt):
                self.ask(self.fake_ask(ends=False, dies_of=dies_of, on_poll=once))
            self.assertEqual(self.children[-1].signals, signals)
            self.assertLess(self.clock.time, 60)
        self.assertEqual(os.listdir(str(self.tmp / "rows")), [])

    def test_an_ask_that_submits_nothing_stops_the_run(self):
        with self.assertRaisesRegex(RunError, "db connect failed"):
            self.ask(self.fake_ask(exit_code=1, stderr="ask: db connect failed: x\n", finalize=None))

    def test_an_ask_that_failed_while_its_task_never_ended_is_no_result(self):
        """The CLI ends with 0 when it leaves a parked task: any other status means that it lost it."""
        with self.assertRaisesRegex(RunError, "mail.one.*lost track.*exit status 1"):
            self.ask(self.fake_ask(exit_code=1, stdout="", finalize=None))
        self.assertIn(["tasks", "cancel", "7"], self.cli_calls)  # it must not go on beside the next one
        self.assertEqual(os.listdir(str(self.tmp / "rows")), [])

    def test_a_completed_task_whose_ask_lost_the_answer_is_no_result(self):
        with self.assertRaisesRegex(RunError, "mail.one.*exit status 1"):
            self.ask(self.fake_ask(exit_code=1, stdout=""))

    def test_the_end_of_a_cancelled_task_is_waited_for(self):
        """Parked or timed out: rows it still writes are its own, not the next question's."""
        for ends, state in ((True, "parked"), (False, "timed_out")):
            cancelled = []

            def sleep(seconds):
                self.clock.sleep(seconds)
                if cancelled and self.clock.time > cancelled[0] + 5:
                    self.audit("mail.search", "tool:mail")
                    self.finalize(cancelled.pop() and len(self.children) + 6, "cancelled")

            self.on_cancel = lambda task_id: cancelled.append(self.clock.time)
            rec = ask_one(Q, self.ctx, self.fake_ask(ends=ends, finalize=None), self.clock.now, sleep)
            self.assertEqual((rec["state"], rec["planner_calls"]), (state, 3))
            self.assertEqual(rec["tool_calls"], {"mail.search": 2 if ends else 1})
            self.assertIn("task.finalize", (self.tmp / "rows" / "mail.one.jsonl").read_text())


    def test_a_task_whose_end_is_seen_late_keeps_the_state_it_ended_with(self):
        """Parked means that no end came until the task was cancelled. An end that was only late to show is the task's own."""
        for ended, verdict in (("completed", "right"), ("failed", "failed")):
            late, task = [], len(self.children) + 7

            def sleep(seconds):
                self.clock.sleep(seconds)
                if late and self.clock.time > late[0] + 5:
                    late.pop()
                    self.finalize(task, ended)

            self.on_cancel = lambda task_id: late.append(self.clock.time)
            rec = ask_one(Q, self.ctx, self.fake_ask(finalize=None), self.clock.now, sleep)
            self.assertEqual((rec["task_id"], rec["state"], rec["planner_calls"]), (task, ended, 3))
            self.assertEqual(score.verdict(rec["answer"], Q.key, rec["state"]), verdict)
            self.assertIn(["tasks", "cancel", str(task)], self.cli_calls)


class SettledTest(Case):
    """Whether any task can still write to L1."""

    def settled(self, sleep=None):
        return runner.settled(self.ctx, self.clock.now, sleep or self.clock.sleep)

    def plan(self, **changes):
        self.audit("plan.formulate", "agent", **dict({"task_id": 7, "plan_count": 1, "l1_insight": "i"}, **changes))

    def test_with_no_task_or_no_insight_there_is_nothing_to_wait_for(self):
        self.assertTrue(self.settled())
        self.audit("task.running", task_id=7)
        self.plan(l1_insight=None)
        self.finalize(7, "completed")
        self.assertTrue(self.settled())
        self.assertEqual((self.clock.time, self.cli_calls), (0, []))

    def test_a_task_that_did_not_complete_stores_no_insight(self):
        self.audit("task.running", task_id=7)
        self.plan()
        self.finalize(7, "failed")
        self.assertTrue(self.settled())

    def test_an_insight_is_waited_for_however_slow(self):
        for number, action in ((7, "l1.promoted"), (8, "l1.injection_blocked")):
            self.audit("task.running", task_id=number)
            self.plan(task_id=number)
            self.finalize(number, "completed")
            began = self.clock.time

            def sleep(seconds):
                self.clock.sleep(seconds)
                if self.clock.time > began + 40 and self.last != number:
                    self.last = number
                    self.audit(action, task_id=number)

            self.last = None
            self.assertTrue(self.settled(sleep))
            self.assertGreater(self.clock.time, began + 40)

    def test_an_insight_refused_without_a_row_is_settled_when_the_daemon_removes_the_tasks_directory(self):
        self.audit("task.running", task_id=7)
        self.plan()
        self.finalize(7, "completed")
        (self.p.artifacts / "7").mkdir()

        def sleep(seconds):
            self.clock.sleep(seconds)
            if self.clock.time > 20 and (self.p.artifacts / "7").exists():
                (self.p.artifacts / "7").rmdir()

        self.assertTrue(self.settled(sleep))
        self.assertGreater(self.clock.time, 20)

    def test_what_proves_nothing_is_not_taken_for_the_end(self):
        cases = {
            "insight, no row": {},
            "a plan row cut short, so without the key": {"l1_insight": None, "cut": True},
            "an earlier plan's row": {"l1_insight": None, "plan_count": 0},
        }
        for number, (name, changes) in enumerate(cases.items(), 7):
            self.audit("task.running", task_id=number)
            row = dict({"task_id": number, "plan_count": 1, "l1_insight": "i"}, **changes)
            if row.pop("cut", False):
                del row["l1_insight"]
            self.audit("plan.formulate", "agent", **row)
            self.finalize(number, "completed")
            self.audit("l1.promoted", task_id=number - 1)
            before = self.clock.time
            self.assertFalse(self.settled(), name)  # and no directory was ever seen
            self.assertLess(self.clock.time - before, 200)

    def test_a_directory_that_holds_a_file_stays_and_proves_nothing(self):
        self.audit("task.running", task_id=7)
        self.plan()
        self.finalize(7, "completed")
        (self.p.artifacts / "7").mkdir()
        self.assertFalse(self.settled())

    def test_the_directory_is_noticed_while_the_ask_runs(self):
        def on_poll(child):
            place = self.p.artifacts / "7"
            if self.clock.time < 3:
                place.mkdir(exist_ok=True)
            elif child.returncode is None:
                place.rmdir()
                child.returncode = 0
                self.plan()
                self.finalize(7, "completed")

        self.ask_with(self.fake_ask(ends=False, finalize=None, on_poll=on_poll))
        self.assertTrue(self.settled())

    def ask_with(self, fake):
        return ask_one(Q, self.ctx, fake, self.clock.now, self.clock.sleep)

    def test_a_task_still_running_from_an_earlier_run_is_cancelled(self):
        self.audit("task.running", task_id=7)
        self.on_cancel = lambda task_id: self.finalize(task_id, "cancelled")
        self.assertTrue(self.settled())
        self.assertEqual(self.cli_calls, [["tasks", "cancel", "7"]])

    def test_a_task_cancelled_before_it_began_does_not_hide_the_one_before_it(self):
        self.audit("task.submitted", "cli", task_id=7, lane="fast")
        self.audit("task.running", task_id=7, lane="fast")
        self.plan()
        self.finalize(7, "completed")
        self.audit("task.submitted", "cli", task_id=8, lane="fast")
        self.finalize(8, "cancelled")
        self.assertFalse(self.settled())
        self.audit("l1.promoted", task_id=7)
        self.assertTrue(self.settled())

    def test_two_tasks_left_over_are_both_cancelled(self):
        self.audit("task.running", task_id=7, lane="fast")
        self.audit("task.submitted", "cli", task_id=8, lane="fast")
        self.on_cancel = lambda task_id: self.finalize(task_id, "cancelled")
        self.assertTrue(self.settled())
        self.assertEqual(self.cli_calls, [["tasks", "cancel", "7"], ["tasks", "cancel", "8"]])

    def test_a_task_begun_after_the_end_of_another_shows_that_the_other_is_over(self):
        """The daemon works on one task of a lane at a time, but on two lanes at once."""
        for number, (lane, wanted) in enumerate((("fast", True), ("long", False)), 1):
            first, second = 10 * number, 10 * number + 1
            self.audit("task.running", task_id=first, lane="fast")
            self.plan(task_id=first)
            self.finalize(first, "completed")
            self.audit("task.running", task_id=second, lane=lane)
            self.finalize(second, "failed")
            self.assertIs(self.settled(), wanted)

    def test_a_task_begun_while_another_was_suspended_shows_nothing_about_it(self):
        self.audit("task.running", task_id=7, lane="fast")
        self.audit("task.running", task_id=8, lane="fast")
        self.finalize(8, "failed")
        self.plan()
        self.finalize(7, "completed")
        self.assertFalse(self.settled())


class L1Test(Case):
    def test_every_row_is_removed_also_with_a_body_of_several_lines(self):
        self.l1 = [(4, "one\n12 apples\n\n77"), (19, "two")]
        runner.empty_l1(self.ctx)
        self.assertEqual(self.l1, [])
        self.assertEqual([c[3] for c in self.cli_calls if c[2] == "remove"], ["4", "19"])

    def test_an_unknown_format_or_a_failure_stops_the_run(self):
        for done, pattern in ((CompletedProcess([], 0, "none\n", ""), "heading"),
                              (CompletedProcess([], 0, HEAD + "x\n", ""), "are left"),
                              (CompletedProcess([], 1, "", "no database"), "no database")):
            ctx = self.context(lambda argv, **kw: done)
            with self.assertRaisesRegex(RunError, pattern):
                runner.empty_l1(ctx)


class RunTest(Case):
    def setUp(self):
        super().setUp()
        self.world = self.p.worlds / WORLD
        (self.world / "questions.json").write_text(json.dumps([asdict(q) for q in QUESTIONS]))
        self.digest = hashlib.sha256((self.world / "questions.json").read_bytes()).hexdigest()
        self.write_manifest(self.digest)
        (self.p.prompts / "sub").mkdir()
        (self.p.prompts / "sub" / "a.md").write_text("prompt")
        self.found = {
            "world_key": WORLD, "world_dir": str(self.world), "model": "m", "live_mode": "beside-live",
            "live_was_active": True, "pids": {"daemon": 77}, "binaries_sha256": {"kastellan": "d1"},
            "settings": {"KASTELLAN_LLM_LOCAL_MODEL": "m", "KASTELLAN_LLM_FRONTIER_API_KEY": "hush"}}
        self.write_instance()
        self.markers = []
        self.patch(runner, "running", lambda p, name: 77)
        self.patch(instance, "marker", lambda p, run, env: self.markers.pop(0) if self.markers else WORLD)
        self.runs = self.tmp / "runs"
        self.dir = self.runs / "20261222T010203-quick-s5"

    def write_manifest(self, digest):
        (self.world / "manifest.json").write_text(json.dumps({"sha256": {"questions.json": digest}}))

    def write_instance(self, **changes):
        self.found.update(changes)
        (self.p.run / lifecycle.INSTANCE_FILE).write_text(json.dumps(self.found))

    def go(self, resume=False, fake=None, size="quick", split="dev", skills=("mail",)):
        """A run of the mail questions, which are all this world has unless `with_web` was called."""
        return runner.run(self.p, self.world, self.dir, size, split, resume, skills=skills, env=self.env,
                          call=self.call, popen=fake or self.fake_ask(), now=self.clock.now, sleep=self.clock.sleep,
                          clock=lambda: 0, say=self.said.append)

    def with_web(self):
        (self.world / "questions.json").write_text(json.dumps([asdict(q) for q in QUESTIONS + WEB]))
        self.digest = hashlib.sha256((self.world / "questions.json").read_bytes()).hexdigest()
        self.write_manifest(self.digest)

    def records(self):
        return {path.stem: json.loads(path.read_text()) for path in (self.dir / "answers").glob("*.json")}

    def test_a_run_leaves_what_score_needs(self):
        self.assertEqual(self.go(), 0)
        records = self.records()
        self.assertEqual(sorted(records), ["mail.one", "mail.three", "mail.two"])
        self.assertEqual({r["marker"] for r in records.values()}, {WORLD})
        self.assertEqual(self.children[0].env["KASTELLAN_DATA_DIR"], str(self.p.pg_data))
        made, reasons = score.report(self.dir)
        self.assertEqual((reasons, made["skills"]["mail"]["mean_points"]), ([], 1.0))

    def test_run_json_says_what_ran_and_hides_credentials(self):
        self.go()
        text = (self.dir / "run.json").read_text()
        self.assertNotIn("hush", text)
        run = json.loads(text)
        self.assertEqual(run["settings"], {"KASTELLAN_LLM_LOCAL_MODEL": "m",
                                           "KASTELLAN_LLM_FRONTIER_API_KEY": "[hidden]"})
        want = {"run_id": self.dir.name, "world_key": WORLD, "world_dir": str(self.world),
                "marker_at_start": WORLD, "questions_sha256": self.digest, "size": "quick", "split": "dev", "model": "m", "commit": "abc",
                "dirty": True, "binaries_sha256": {"kastellan": "d1"}, "live_mode": "beside-live",
                "demanded": {"mail": 3}, "skills": ["mail"], "questions": ["mail.one", "mail.two", "mail.three"]}
        self.assertEqual({name: run[name] for name in want}, want)
        self.assertEqual(list(run["prompts_sha256"]), ["sub/a.md"])

    def test_without_a_skill_named_every_skill_of_the_size_is_asked_about(self):
        self.with_web()
        self.assertEqual(self.go(skills=None), 0)
        run = json.loads((self.dir / "run.json").read_text())
        self.assertEqual((run["skills"], run["demanded"]), (["mail", "web"], {"mail": 3, "web": 3}))
        self.assertEqual(run["questions"], ["mail.one", "mail.two", "mail.three", "web.page", "web.pages", "web.sites"])
        self.assertEqual([child.text for child in self.children],
                         ["Text of {}?".format(name) for name in ("one", "two", "three", "page", "pages", "sites")])

    def test_one_skill_of_a_world_with_two_asks_only_its_questions(self):
        self.with_web()
        self.assertEqual(self.go(skills=["web"]), 0)
        run = json.loads((self.dir / "run.json").read_text())
        self.assertEqual((run["skills"], run["demanded"]), (["web"], {"web": 3}))
        self.assertEqual(sorted(self.records()), ["web.page", "web.pages", "web.sites"])

    def test_a_world_without_a_skills_questions_refuses_the_run_and_names_the_skill(self):
        with self.assertRaisesRegex(lifecycle.Refused, "size quick needs 3 web questions; split dev of this "
                                                       "world has 0"):
            self.go(skills=None)
        with self.assertRaisesRegex(lifecycle.Refused, "size quick has no skill among: calendar"):
            self.go(skills=["calendar"])
        self.assertFalse(self.runs.exists())

    def test_resume_refuses_another_set_of_skills(self):
        self.with_web()
        self.go(skills=["mail"])
        self.children.clear()
        for skills, now in ((None, "['mail', 'web']"), (["web"], "['web']")):
            with self.assertRaisesRegex(lifecycle.Refused, re.escape(
                    "skills was ['mail'], now it is {}".format(now))):
                self.go(resume=True, skills=skills)
        self.assertEqual(self.children, [])
        self.assertEqual(self.go(resume=True, skills=["mail"]), 0)

    def test_a_run_from_before_skills_were_recorded_asked_about_the_skills_it_demanded(self):
        self.with_web()
        self.go(skills=["mail"])
        run = json.loads((self.dir / "run.json").read_text())
        del run["skills"]
        (self.dir / "run.json").write_text(json.dumps(run))
        self.assertEqual(self.go(resume=True, skills=["mail"]), 0)
        with self.assertRaisesRegex(lifecycle.Refused, "skills was .'mail'., now it is .'mail', 'web'."):
            self.go(resume=True, skills=None)

    def test_settings_not_masked_in_the_instance_file_are_masked_here(self):
        self.assertEqual(self.found["settings"]["KASTELLAN_LLM_FRONTIER_API_KEY"], "hush")
        self.go()
        for path in self.dir.rglob("*.json"):
            self.assertNotIn("hush", path.read_text())

    def test_l1_is_emptied_before_each_question(self):
        real, seen = self.fake_ask(), []

        def ask(argv, **kwargs):
            seen.append(list(self.l1))
            self.l1.append((len(seen), "left by a question"))
            return real(argv, **kwargs)

        self.l1 = [(9, "x")]
        self.go(fake=ask)
        self.assertEqual(seen, [[], [], []])

    def test_a_wrong_marker_aborts_the_run(self):
        self.markers = [WORLD, WORLD, WORLD, "s6-x"]  # at the start, then before and after the first question
        with self.assertRaisesRegex(RunError, "s6-x"):
            self.go()
        self.assertEqual(sorted(self.records()), ["mail.one"])
        self.assertIn("mail.two has no record", score.report(self.dir)[1])

    def test_a_daemon_that_is_gone_aborts_the_run(self):
        self.patch(runner, "running", lambda p, name: None)
        with self.assertRaisesRegex(RunError, "daemon"):
            self.go()
        self.assertFalse(self.runs.exists())

    def test_an_instance_that_fails_during_a_question_leaves_no_record_of_it(self):
        """The daemon gone, another daemon, or no Postgres: never the model's failure."""
        for name, broken in (("gone", lambda: self.pids.append(None)), ("another", lambda: self.pids.append(78)),
                             ("no marker", lambda: self.markers.append(None))):
            for state in (None, "failed"):
                self.dir = self.runs / "{}-{}".format(name, state)
                self.pids, self.markers, count = [], [], len(self.children)
                self.patch(runner, "running", lambda p, _: self.pids[-1] if self.pids else 77)
                good, bad = self.fake_ask(), self.fake_ask(finalize=state, exit_code=1)

                def ask(argv, **kwargs):
                    if len(self.children) == count + 1:
                        broken()
                        return bad(argv, **kwargs)
                    return good(argv, **kwargs)

                said = "instance failed while mail.two was asked" if state else "mail.two.*lost track"
                with self.assertRaisesRegex(RunError, said):
                    self.go(fake=ask)
                self.assertEqual(sorted(self.records()), ["mail.one"])
                self.assertIn("mail.two has no record", score.report(self.dir)[1])
                # Once it is up again, the question is asked again.
                self.pids, self.markers = [], []
                self.go(resume=True)
                self.assertEqual(score.report(self.dir)[1], [])

    def test_an_instance_lost_at_the_last_question_is_no_record_either(self):
        good, bad = self.fake_ask(), self.fake_ask(finalize=None)

        def ask(argv, **kwargs):
            if len(self.children) == 2:
                self.patch(runner, "running", lambda p, name: None)
                return bad(argv, **kwargs)
            return good(argv, **kwargs)

        with self.assertRaises(RunError):
            self.go(fake=ask)
        self.assertEqual(sorted(self.records()), ["mail.one", "mail.two"])

    def test_l1_is_emptied_only_after_the_last_tasks_insight_is_stored(self):
        real, seen, pending = self.fake_ask(insight="i"), [], []

        def ask(argv, **kwargs):
            seen.append(list(self.l1))
            pending.append(self.clock.time)
            return real(argv, **kwargs)

        def sleep(seconds):
            self.clock.sleep(seconds)
            if pending and self.clock.time > pending[0] + 30:
                pending.clear()
                self.l1.append((len(seen), "late"))
                self.audit("l1.promoted", task_id=len(self.children) + 6)

        runner.run(self.p, self.world, self.dir, "quick", "dev", False, skills=["mail"], env=self.env, call=self.call,
                   popen=ask, now=self.clock.now, sleep=sleep, clock=lambda: 0, say=self.said.append)
        self.assertEqual(seen, [[], [], []])
        self.assertEqual({r["l1_cleanup_confirmed"] for r in self.records().values()}, {True})
        self.assertEqual([n for n in score.report(self.dir)[0]["notices"] if "L1" in n], [])

    def test_a_clean_up_that_cannot_be_confirmed_is_noted_with_the_next_question(self):
        first, rest = self.fake_ask(insight="i"), self.fake_ask()
        self.go(fake=lambda argv, **kw: (first if not self.children else rest)(argv, **kw))
        self.assertEqual({name: r["l1_cleanup_confirmed"] for name, r in self.records().items()},
                         {"mail.one": True, "mail.two": False, "mail.three": True})
        made, reasons = score.report(self.dir)
        self.assertEqual(reasons, [])
        self.assertIn("L1 clean-up before mail.two could not be confirmed", made["notices"])
        self.assertIn("L1 clean-up before mail.two could not be confirmed", score.markdown(made))

    def test_the_run_goes_on_after_a_parked_question(self):
        self.go(fake=self.fake_ask(finalize=None))
        self.assertEqual([r["state"] for r in self.records().values()], ["parked"] * 3)

    def test_a_closed_output_does_not_end_the_run(self):
        def closed(line):
            raise BrokenPipeError

        self.said = mock.Mock(append=closed)
        self.go()
        self.assertEqual(len(self.records()), 3)

    def test_without_an_instance_or_enough_questions_it_is_refused(self):
        with self.assertRaisesRegex(lifecycle.Refused, "needs 3 mail questions"):
            self.go(split="test")
        (self.p.run / lifecycle.INSTANCE_FILE).unlink()
        with self.assertRaisesRegex(lifecycle.Refused, "kbench up"):
            self.go()
        self.assertFalse(self.runs.exists())

    def test_what_can_be_refused_without_an_instance_is_refused_before_there_is_one(self):
        (self.p.run / lifecycle.INSTANCE_FILE).unlink()
        env = dict(self.env, KBENCH_RUNS=str(self.runs))
        runner.check_ready(self.p, self.world, "quick", "dev", env, ["mail"])
        with self.assertRaisesRegex(lifecycle.Refused, "needs 3 mail questions"):
            runner.check_ready(self.p, self.world, "quick", "test", env, ["mail"])
        # Every skill, where none is named: this world has no web question.
        with self.assertRaisesRegex(lifecycle.Refused, "needs 3 web questions"):
            runner.check_ready(self.p, self.world, "quick", "dev", env)
        with self.assertRaises(instance.IsolationError):
            runner.check_ready(self.p, self.world, "quick", "dev",
                               dict(env, KBENCH_RUNS=str(self.tmp / "h" / ".config" / "kastellan" / "x")), ["mail"])
        held = guard.take_lock(self.p.run / "run.lock")
        with self.assertRaisesRegex(lifecycle.Refused, "another kbench run"):
            runner.check_ready(self.p, self.world, "quick", "dev", env, ["mail"])
        os.close(held)
        runner.check_ready(self.p, self.world, "quick", "dev", env, ["mail"])  # and it keeps no lock
        self.assertFalse(self.runs.exists())

    def test_a_second_run_at_the_same_time_is_refused(self):
        held = guard.take_lock(self.p.run / "run.lock")
        self.addCleanup(os.close, held)
        with self.assertRaisesRegex(lifecycle.Refused, "another kbench run"):
            self.go()

    def test_resume_skips_questions_that_have_a_record(self):
        self.go()
        kept = (self.dir / "answers" / "mail.one.json").read_text()
        (self.dir / "answers" / "mail.two.json").unlink()
        before = (self.dir / "run.json").read_text()
        self.children.clear()
        self.go(resume=True)
        self.assertEqual([child.text for child in self.children], ["Text of two?"])
        self.assertEqual((self.dir / "answers" / "mail.one.json").read_text(), kept)
        self.assertEqual((self.dir / "run.json").read_text(), before)

    def test_resume_refuses_another_model_other_binaries_and_other_prompts(self):
        self.go()
        self.children.clear()

        def refused(pattern):
            with self.assertRaisesRegex(lifecycle.Refused, pattern):
                self.go(resume=True)
            self.assertEqual(self.children, [])

        self.write_instance(model="other")
        refused("model was m, now it is other")
        self.write_instance(model="m", binaries_sha256={"kastellan": "d2"})
        refused("binaries differ: kastellan")
        self.write_instance(binaries_sha256={"kastellan": "d1"})
        (self.p.prompts / "new.md").write_text("x")
        refused("prompt files differ: new.md")

    def test_resume_refuses_other_questions(self):
        self.go()
        self.write_manifest("another")
        with self.assertRaisesRegex(lifecycle.Refused, "questions_sha256 was {}, now it is another".format(self.digest)):
            self.go(resume=True)
        run = json.loads((self.dir / "run.json").read_text())
        del run["questions_sha256"]  # a run from before it was recorded
        (self.dir / "run.json").write_text(json.dumps(run))
        self.assertEqual(self.go(resume=True), 0)

    def test_resume_refuses_another_live_mode(self):
        self.go()
        self.write_instance(live_mode="stop-live")
        with self.assertRaisesRegex(lifecycle.Refused, "live_mode was beside-live, now it is stop-live"):
            self.go(resume=True)

    def test_resume_refuses_when_the_live_core_was_active_and_now_is_not(self):
        self.go()
        self.write_instance(live_was_active=False)
        with self.assertRaisesRegex(lifecycle.Refused, "live_was_active was True, now it is False"):
            self.go(resume=True)

    def live_at_end(self):
        return json.loads((self.dir / "run.json").read_text()).get("live_at_end", "absent")

    def test_a_live_core_found_running_at_the_end_of_a_stop_live_run_is_recorded(self):
        self.write_instance(live_mode="stop-live")
        for word, wanted in (("inactive", False), ("active", True), ("", None)):
            self.live, self.dir = word, self.runs / ("end-" + word)
            self.go()
            self.assertIs(self.live_at_end(), wanted)
            made, reasons = score.report(self.dir)
            self.assertEqual(reasons, [])
            self.assertEqual(score.LIVE_CAME_BACK in made["notices"], wanted is True)
            self.assertEqual(score.LIVE_UNKNOWN in made["notices"], wanted is None)

    def test_once_found_running_it_stays_recorded_and_so_does_a_run_that_was_cut_short(self):
        self.write_instance(live_mode="stop-live")
        self.live, self.markers = "active", [WORLD, WORLD, "s6-x"]
        with self.assertRaises(RunError):
            self.go()
        self.assertIs(self.live_at_end(), True)
        self.live = "inactive"
        self.go(resume=True)
        self.assertIs(self.live_at_end(), True)

    def test_beside_a_running_live_core_nobody_asks(self):
        self.go()
        self.assertEqual(self.live_at_end(), "absent")

    def test_a_run_through_the_tap_says_so_and_resume_refuses_a_change(self):
        self.go()
        self.assertIs(json.loads((self.dir / "run.json").read_text())["tap"], False)
        self.write_instance(tap=True)
        with self.assertRaisesRegex(lifecycle.Refused, "tap was False, now it is True"):
            self.go(resume=True)
        run = json.loads((self.dir / "run.json").read_text())
        del run["tap"]  # a run from before there was a tap
        (self.dir / "run.json").write_text(json.dumps(run))
        with self.assertRaisesRegex(lifecycle.Refused, "tap was False, now it is True"):
            self.go(resume=True)
        self.write_instance(tap=False)
        self.assertEqual(self.go(resume=True), 0)

    def test_a_mail_or_web_server_that_is_gone_is_the_instances_failure(self):
        """Without its server every call of a skill fails, and the answers would read as the model's."""
        for name, said in (("web", "the world's web server does not run.*web.log"),
                           ("serve", "the mail server does not run.*localmail.log")):
            self.write_instance(pids={"daemon": 77, "tap": None, "web": 81, "serve": 82})
            self.patch(runner, "running", lambda p, asked, gone=name: None if asked == gone else
                       {"daemon": 77, "web": 81, "serve": 82}[asked])
            with self.assertRaisesRegex(RunError, said):
                self.go()
            self.patch(runner, "running", lambda p, asked, other=name: 99 if asked == other else
                       {"daemon": 77, "web": 81, "serve": 82}[asked])
            with self.assertRaisesRegex(RunError, "another .* runs now \\(pid 99, not 8[12]\\)"):
                self.go()
        self.patch(runner, "running", lambda p, asked: {"daemon": 77, "web": 81, "serve": 82}[asked])
        self.assertEqual(self.go(), 0)

    def test_a_server_lost_while_a_question_is_answered_leaves_no_record_of_it(self):
        """The model may still answer, from the mail or with "I cannot tell": that says nothing about it."""
        for last in (False, True):
            self.dir = self.runs / "lost-{}".format(last)
            self.write_instance(pids={"daemon": 77, "tap": None, "web": 81, "serve": 82})
            pids, count, good = {"daemon": 77, "web": 81, "serve": 82}, len(self.children), self.fake_ask()
            self.patch(runner, "running", lambda p, asked, pids=pids: pids[asked])
            lost_at = count + (1 if last else 0)  # the quick size asks two questions

            def ask(argv, **kwargs):
                if len(self.children) == lost_at:
                    pids["web"] = None
                return good(argv, **kwargs)

            with self.assertRaisesRegex(RunError, "instance failed while .* was asked.*web server does not run"):
                self.go(fake=ask)
            self.assertEqual(len(self.records()), lost_at - count)
            pids["web"] = 81
            self.assertEqual(self.go(resume=True), 0)
            self.assertEqual(score.report(self.dir)[1], [])

    def test_an_instance_file_from_before_there_was_a_web_server_is_not_asked_for_one(self):
        self.write_instance(pids={"daemon": 77})
        self.patch(runner, "running", lambda p, asked: 77 if asked == "daemon" else None)
        self.assertEqual(self.go(), 0)

    def test_a_record_counts_the_calls_that_failed(self):
        self.go()
        for record in self.records().values():
            self.assertEqual(record["failed_tool_calls"], {})

    def test_a_tap_that_is_gone_is_the_instances_failure(self):
        self.write_instance(tap=True)
        self.patch(runner, "running", lambda p, name: None if name == "tap" else 77)
        with self.assertRaisesRegex(RunError, "recording proxy.*tap.log"):
            self.go()

    def test_resume_refuses_other_settings_and_names_their_keys(self):
        self.go()
        self.write_instance(settings=dict(self.found["settings"], KASTELLAN_PLANNER_MODE="other"))
        with self.assertRaisesRegex(lifecycle.Refused, "these settings differ: KASTELLAN_PLANNER_MODE"):
            self.go(resume=True)

    def test_resume_takes_the_newest_run_of_the_same_world_size_and_split(self):
        for name, world_key, split in (("20261222T01-a", "w", "dev"), ("20261222T02-b", "w", "dev"),
                                       ("20261222T03-c", "w", "test"), ("20261222T04-d", "v", "dev")):
            (self.runs / name).mkdir(parents=True)
            (self.runs / name / "run.json").write_text(
                json.dumps({"world_key": world_key, "size": "all", "split": split}))
        self.assertEqual(runner.resumable(self.runs, "w", "all", "dev").name, "20261222T02-b")
        with self.assertRaisesRegex(lifecycle.Refused, "no run"):
            runner.resumable(self.runs, "w", "quick", "dev")

    def test_resume_takes_the_newest_run_of_the_same_skills(self):
        """A run of one skill alone stays within reach after a newer run of another skill."""
        def write(name, **more):
            (self.runs / name).mkdir(parents=True)
            (self.runs / name / "run.json").write_text(
                json.dumps(dict({"world_key": "w", "size": "quick", "split": "dev"}, **more)))

        write("20261222T01-a", skills=["mail"], demanded={"mail": 3})
        write("20261222T02-b", skills=["web"], demanded={"web": 3})
        write("20261222T03-c", skills=["mail", "web"], demanded={"mail": 3, "web": 3})
        self.assertEqual(runner.resumable(self.runs, "w", "quick", "dev", ["mail"]).name, "20261222T01-a")
        self.assertEqual(runner.resumable(self.runs, "w", "quick", "dev", ["web"]).name, "20261222T02-b")
        self.assertEqual(runner.resumable(self.runs, "w", "quick", "dev").name, "20261222T03-c")
        # The order in which the skills were named does not matter: the size's order is what a run records.
        self.assertEqual(runner.resumable(self.runs, "w", "quick", "dev", ["web", "mail"]).name, "20261222T03-c")
        # A run from before the skills were named asked about every skill it demanded questions of.
        write("20261222T04-d", demanded={"mail": 3})
        self.assertEqual(runner.resumable(self.runs, "w", "quick", "dev", ["mail"]).name, "20261222T04-d")
        self.assertEqual(runner.resumable(self.runs, "w", "quick", "dev", ["web"]).name, "20261222T02-b")
        with self.assertRaisesRegex(lifecycle.Refused, "no run of world v, size quick, split dev and skills mail to"):
            runner.resumable(self.runs, "v", "quick", "dev", ["mail"])

    def test_resume_looks_for_a_run_of_the_skills_named(self):
        """`run --resume --skill web` must find the web run, not the newest run of any skill."""
        (self.p.worlds / WORLD).mkdir(parents=True, exist_ok=True)
        (self.p.run / lifecycle.INSTANCE_FILE).write_text(json.dumps(
            {"world_key": WORLD, "world_dir": str(self.p.worlds / WORLD)}))
        runs, calls = self.tmp / "runs2", []
        for name, skills in (("20261222T01-quick-s5", ["web"]), ("20261222T02-quick-s5", ["mail"])):
            (runs / name).mkdir(parents=True)
            (runs / name / "run.json").write_text(json.dumps(
                {"world_key": WORLD, "size": "quick", "split": "dev", "skills": skills}))
        self.patch(os, "environ", dict(self.env, KBENCH_RUNS=str(runs)))
        self.patch(runner, "run", lambda p, world_dir, run_dir, *rest, **more: calls.append(run_dir.name) or 0)
        with redirect_stdout(io.StringIO()), redirect_stderr(io.StringIO()):
            self.assertEqual(__main__.main(["run", "--size", "quick", "--resume", "--skill", "web"]), 0)
            self.assertEqual(__main__.main(["run", "--size", "quick", "--resume", "--skill", "mail"]), 0)
        self.assertEqual(calls, ["20261222T01-quick-s5", "20261222T02-quick-s5"])

    def test_the_name_of_a_run(self):
        self.assertEqual(runner.new_run_dir(Path("/r"), "quick", 5, lambda: 86400).name,
                         "19700102T000000-quick-s5")


class CommandTest(Case):
    def test_run_then_score_by_default_takes_the_newest(self):
        """The two commands together, with only `runner.run` faked."""
        (self.p.worlds / WORLD / "manifest.json").write_text('{"seed": 5}')
        (self.p.run / lifecycle.INSTANCE_FILE).write_text(json.dumps(
            {"world_key": WORLD, "world_dir": str(self.p.worlds / WORLD)}))
        runs = self.tmp / "runs"
        calls = []

        def fake(p, world_dir, run_dir, size, split, resume, skills, say):
            calls.append((world_dir.name, run_dir.parent, size, split, resume, skills))
            return 0

        self.patch(os, "environ", dict(self.env, KBENCH_RUNS=str(runs)))
        self.patch(runner, "run", fake)
        out, err = io.StringIO(), io.StringIO()
        with redirect_stdout(out), redirect_stderr(err):
            self.assertEqual(__main__.main(["run", "--size", "quick"]), 0)
            self.assertEqual(__main__.main(["score"]), 2)
        self.assertEqual(calls, [(WORLD, runs, "quick", "dev", False, None)])
        self.assertRegex(out.getvalue(), r"runs/\d{8}T\d{6}-quick-s5\n$")
        self.assertIn("there is no run in", err.getvalue())

        # The skills named go to the runner as they were given; one it does not know is refused.
        with redirect_stdout(io.StringIO()), redirect_stderr(err):
            self.assertEqual(__main__.main(["run", "--size", "all", "--skill", "web", "--skill", "mail"]), 0)
            with self.assertRaises(SystemExit):
                __main__.main(["run", "--size", "all", "--skill", "calendar"])
        self.assertIn("invalid choice: 'calendar'", err.getvalue())
        self.assertEqual(calls[1:], [(WORLD, runs, "all", "dev", False, ["web", "mail"])])

        for name in ("20261222T01-quick-s5", "20261222T02-quick-s5"):
            (runs / name).mkdir(parents=True)
            (runs / name / "run.json").write_text(json.dumps({
                "run_id": name, "world_key": WORLD, "world_dir": "/none", "marker_at_start": WORLD,
                "questions": [], "demanded": {"mail": 3}, "commit": None, "dirty": None}))
        with redirect_stdout(io.StringIO()), redirect_stderr(err):
            self.assertEqual(__main__.main(["score"]), 1)
        self.assertEqual([path.parent.name for path in runs.glob("*/report.md")], ["20261222T02-quick-s5"])
        self.assertIn("not valid: no task reached", err.getvalue())


if __name__ == "__main__":
    unittest.main()
