"""What the tests of a run share: questions, a clock, a case with a fake `kastellan-cli` behind it
(`Case`), and one with a world and an instance to run in as well (`RunCase`)."""
from __future__ import annotations

import hashlib
import json
import signal
import tempfile
import unittest
from dataclasses import asdict
from pathlib import Path
from subprocess import CompletedProcess
from unittest import mock

from kbench import instance, lifecycle, runner, web, world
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


KNOWLEDGE = [question("number", "knowledge"), question("zone", "knowledge"), question("fact", "knowledge", quick=False),
             question("sum", "knowledge"), question("none", "knowledge", split="test", quick=False)]
PLANS = [question("both", "plans"), question("alias", "plans"), question("dead", "plans"),
         question("bills", "plans", quick=False), question("pdf", "plans", split="test", quick=False)]
# Where the world's web is served, as `up` records it, and a world's memory: the last line names a page.
BASE = "http://[::1]:18712"
MEMORY = ["The user's membership number at Inkwell Stationers is QRS-123-45.",
          "Alderwick Plumbing keeps its price list at {}/alderwick/pricelist.html.".format(web.URL)]
# The lines as they are in L1 once they were added for the server at `BASE`.
SEEDED = [line.replace(web.URL, BASE) for line in MEMORY]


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
        # The ledger is named here, so that no test ever writes the repository's own.
        self.env = {"HOME": str(self.tmp / "h"), "KBENCH_HOME": str(self.tmp / "bench"), "USER": "u",
                    "KBENCH_LEDGER": str(self.tmp / "ledger.jsonl")}
        self.p = instance.paths(self.env)
        for made in (self.p.state, self.p.artifacts, self.p.run, self.p.prompts, self.p.worlds / WORLD, self.tmp / "rows"):
            made.mkdir(parents=True)
        self.clock = Clock()
        self.children, self.cli_calls, self.said, self.l1 = [], [], [], []
        self.ids, self.live = 0, "inactive"
        # What the fake `git status --porcelain` prints, and every `git` call made.
        self.git_status, self.git_calls = " M f\n", []
        # The fake L1: the id the next row gets, how many rows the prompt's slice holds, and the
        # bodies whose `add` fails.
        self.l1_next, self.l1_slice, self.l1_refused = 100, 32, ()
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
            self.git_calls.append(argv)
            if self.git_status is None and "status" in argv:
                return CompletedProcess(argv, 128, "", "fatal: not a git repository\n")
            return CompletedProcess(argv, 0, "abc\n" if "rev-parse" in argv else self.git_status, "")
        args = argv[1:]
        self.cli_calls.append(args)
        out = ""
        if args in (["memory", "l1", "list", "--all"], ["memory", "l1", "list"]):
            rows = self.l1 if "--all" in args else self.l1[:self.l1_slice]
            out = HEAD + "".join("{:<8}  {:<32}  {}\n".format(n, "2026-12-22 6:31:00.5 +00:00:00", body)
                                 for n, body in rows)
        elif args[:3] == ["memory", "l1", "add"]:
            (body,) = args[3:]
            if body in self.l1_refused:
                return CompletedProcess(argv, 1, "", "memory l1 add: refused: {}\n".format(body))
            same = [n for n, known in self.l1 if known == body]
            if same:
                out = "skipped_duplicate id={} (body_sha256 already at layer 1)\n".format(same[0])
            else:
                self.l1.append((self.l1_next, body))
                out = "inserted id={}\n".format(self.l1_next)
                self.l1_next += 1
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
                    case.audit("plan.formulate", "agent", task_id=self.task, plan_count=1, l1_insight=insight,
                               l1_count=len(case.l1))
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


class RunCase(Case):
    """A world on disk with its memory, an instance that holds it, and `go`, which runs in them."""

    def setUp(self):
        super().setUp()
        self.world = self.p.worlds / WORLD
        (self.world / "questions.json").write_text(json.dumps([asdict(q) for q in QUESTIONS]))
        self.digest = hashlib.sha256((self.world / "questions.json").read_bytes()).hexdigest()
        (self.world / "facts.json").write_text("{}")  # the leak check reads the names of the world from it
        (self.world / "memory").mkdir()
        self.memory_digest = self.write_memory(MEMORY)
        self.write_manifest(self.digest)
        (self.p.prompts / "sub").mkdir()
        (self.p.prompts / "sub" / "a.md").write_text("prompt")
        self.found = {
            "world_key": WORLD, "world_dir": str(self.world), "model": "m", "live_mode": "beside-live",
            "live_was_active": True, "pids": {"daemon": 77}, "binaries_sha256": {"kastellan": "d1"},
            "web_url": BASE,
            "settings": {"KASTELLAN_LLM_LOCAL_MODEL": "m", "KASTELLAN_LLM_FRONTIER_API_KEY": "hush"}}
        self.write_instance()
        self.markers = []
        self.patch(runner, "running", lambda p, name: 77)
        self.patch(instance, "marker", lambda p, run, env: self.markers.pop(0) if self.markers else self.found["world_key"])
        self.runs = self.tmp / "runs"
        self.dir = self.runs / "20261222T010203-quick-s5"

    def write_memory(self, lines):
        """Write the world's memory; returns its digest, which `write_manifest` then puts into the manifest."""
        (self.world / "memory" / "l1.json").write_text(json.dumps(lines))
        self.memory_digest = hashlib.sha256((self.world / "memory" / "l1.json").read_bytes()).hexdigest()
        self.memory_lines = len(lines)
        return self.memory_digest

    def write_manifest(self, digest, seed="of the name"):
        """The world's manifest. It states the seed its directory is named for, unless another is given
        (None: it states none)."""
        stated = world.seed_of(self.world.name) if seed == "of the name" else seed
        (self.world / "manifest.json").write_text(json.dumps(dict({
            "generator_version": 6, "memory_lines": self.memory_lines,
            "sha256": {"questions.json": digest, "memory/l1.json": self.memory_digest}},
            **({} if stated is None else {"seed": stated}))))

    def write_instance(self, **changes):
        self.found.update(changes)
        (self.p.run / lifecycle.INSTANCE_FILE).write_text(json.dumps(self.found))

    def go(self, resume=False, fake=None, size="quick", split="dev", skills=("mail",), purpose=None, alike=None):
        """A run of the mail questions, which are all this world has unless `with_web` was called."""
        return runner.run(self.p, self.world, self.dir, size, split, resume, skills=skills, purpose=purpose,
                          alike=alike,
                          env=self.env, call=self.call, popen=fake or self.fake_ask(), now=self.clock.now,
                          sleep=self.clock.sleep, clock=lambda: 0, say=self.said.append)

    def move_world(self, name):
        """Give the world and the instance another name, and so another seed."""
        self.world = self.world.rename(self.p.worlds / name)
        self.write_manifest(self.digest)
        self.write_instance(world_key=name, world_dir=str(self.world))

    def with_web(self, more=()):
        (self.world / "questions.json").write_text(json.dumps([asdict(q) for q in QUESTIONS + WEB + list(more)]))
        self.digest = hashlib.sha256((self.world / "questions.json").read_bytes()).hexdigest()
        self.write_manifest(self.digest)

    def with_all(self):
        """A world with questions of all four skills."""
        self.with_web(KNOWLEDGE + PLANS)

    def records(self):
        return {path.stem: json.loads(path.read_text()) for path in (self.dir / "answers").glob("*.json")}
