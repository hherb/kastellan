"""What the tests of a run share: questions, a clock, and a case with a fake `kastellan-cli` behind it."""
from __future__ import annotations

import json
import signal
import tempfile
import unittest
from pathlib import Path
from subprocess import CompletedProcess
from unittest import mock

from kbench import instance
from kbench.asking import Context, ask_one
from kbench.families import Key, Question, Value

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
