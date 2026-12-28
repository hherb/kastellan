"""A whole world: the graph, its mail, its web, its memory and its questions, on disk and checked.

Nothing here reads a clock: the anchor date is given. The same
(seed, anchor, mail_size, GENERATOR_VERSION) writes the same bytes.
"""
from __future__ import annotations

import hashlib
import json
import mailbox
import re
from dataclasses import asdict
from datetime import date
from pathlib import Path
from typing import NamedTuple, Optional

from . import GENERATOR_VERSION, facts, mail, mbox, memfacts, web, webfacts, webfiller
from .families import Key, Question, Unsatisfiable, Value, clashing
from .families import knowledge as knowledge_families
from .families import mail as mail_families
from .families import plans as plans_families
from .families import web as web_families

BOXES = ("inbox", "sent")
MANIFEST = "manifest.json"
QUESTIONS = "questions.json"
# The graph the world was made from. `leak` reads the names of the world from it.
FACTS = "facts.json"
# The pages of the world's web: a list of `web.record`s, sorted by path.
WEB_PAGES = "web/pages.json"
# What the agent is told to remember: the list of lines `memfacts.lines` gives, the first to be added first.
MEMORY = "memory/l1.json"
_ATTEMPTS = 50
# How many messages a world has unless told otherwise.
MAIL_SIZE = 5000
# For one graph: how many webs are tried before the seed is given up.
_WEB_ATTEMPTS = 50
# For one graph and web: how many memories are tried before the seed is given up.
_MEMORY_ATTEMPTS = 50


def _box_file(box: str) -> str:
    return "mail/{}.mbox".format(box)


# Every file of a world but the manifest, which holds their digests.
_FILES = tuple(_box_file(box) for box in BOXES) + (QUESTIONS, FACTS, WEB_PAGES, MEMORY)


# The seeds no model may be scored on. The tests build the worlds of seeds below this number, and a
# failing test prints their values into a log that anyone can read.
_TEST_SEEDS_BELOW = 100
# The committed pre-check requests (`fixtures/`) were recorded from this one's world.
_RECORDED_SEED = 900001

_KEY_NAME = re.compile(r"s(-?[0-9]+)-[0-9]{8}-m[0-9]+-g[0-9]+")


def key_name(seed: int, anchor: date, mail_size: int) -> str:
    """The name of a world: what its bytes depend on."""
    return "s{}-{:%Y%m%d}-m{}-g{}".format(seed, anchor, mail_size, GENERATOR_VERSION)


def seed_of(name: str) -> Optional[int]:
    """The seed in a name that `key_name` gave; None for any other name."""
    found = _KEY_NAME.fullmatch(name)
    return int(found.group(1)) if found else None


def stated_seed(world_dir: Path) -> Optional[int]:
    """The seed that a world's own manifest states; None if the manifest cannot be read or states none.

    A world's directory is named for its seed (`key_name`), and a directory can be renamed. What the
    world was made from is in its manifest, which `write` puts there last.
    """
    try:
        seed = json.loads((Path(world_dir) / MANIFEST).read_bytes()).get("seed")
    except (OSError, ValueError, AttributeError):
        return None
    # `True` is an `int` in Python and equal to 1: a seed is a whole number and nothing else.
    return seed if isinstance(seed, int) and not isinstance(seed, bool) else None


def is_development_seed(seed: int) -> bool:
    """Whether values of this seed's world may be public, so that a score on it says nothing about a model."""
    return seed < _TEST_SEEDS_BELOW or seed == _RECORDED_SEED


class Built(NamedTuple):
    """A world in memory, before it is written: what `build` gives."""
    graph: facts.Graph
    messages: list  # of mail.Message
    web: webfacts.WebFacts
    pages: list  # of web.Page, sorted by path
    memory: memfacts.Memory
    questions: list  # of Question, in the order asked: the mail's, the web's, knowledge, plans


def _build_web(graph: facts.Graph, mail_questions: list) -> tuple:
    """(web facts, pages, web questions) from the first web of this graph that gives every web question.

    The web never changes the graph, so the mail of a world is the same whichever web it ends up with.
    """
    reason = ""
    for attempt in range(_WEB_ATTEMPTS):
        try:
            found = webfacts.build(graph, attempt)
            pages = webfiller.render(graph, found)
            questions = web_families.instantiate(graph, found, pages)
            if clashing(mail_questions, questions):
                raise Unsatisfiable("web: a value of a web question's key is in a mail question's key")
            return found, pages, questions
        except Unsatisfiable as refused:
            reason = refused.reason
    raise RuntimeError("seed {}: none of {} webs gave every web question; the last: {}".format(
        graph.seed, _WEB_ATTEMPTS, reason))


def _build_memory(graph: facts.Graph, messages: list, found: webfacts.WebFacts, pages: list,
                  earlier: list) -> tuple:
    """(memory, knowledge questions + plans questions) from the first memory of this graph and web
    that gives every one of them.

    `earlier` are the mail and web questions. The memory changes neither the graph nor the web, so
    the mail and the pages of a world are the same whichever memory it ends up with.
    """
    # The pages that the web questions rest on: `plans.first_plan_fails` keeps off them.
    taken = frozenset(path for q in earlier if q.skill == "web" for path in q.evidence)
    reason = ""
    for attempt in range(_MEMORY_ATTEMPTS):
        try:
            memory = memfacts.build(graph, found, attempt)
            knowledge = knowledge_families.instantiate(graph, found, memory)
            plans = plans_families.instantiate(graph, messages, found, pages, memory, taken)
            if clashing(earlier, knowledge + plans):
                raise Unsatisfiable("memory: a value of a knowledge or plans key is in a mail or web key")
            if clashing(knowledge, plans):
                raise Unsatisfiable("memory: a value of a knowledge key is in a plans key")
            return memory, knowledge + plans
        except Unsatisfiable as refused:
            reason = refused.reason
    raise RuntimeError("seed {}: none of {} memories gave every knowledge and plans question; the last: {}".format(
        graph.seed, _MEMORY_ATTEMPTS, reason))


def build(seed: int, anchor: date, mail_size: int) -> Built:
    """The world of a seed, an anchor and a mail size.

    The graph is the first attempt that gives every mail question, exactly as before there was a web;
    the web is then the first of that graph that gives every web question, and the memory the first
    of that graph and web that gives every knowledge and plans question.
    """
    reason = ""
    for attempt in range(_ATTEMPTS):
        graph = facts.build_graph(seed, anchor, attempt)
        messages = mail.render_world(graph, mail_size)
        try:
            questions = mail_families.instantiate(graph, messages)
        except Unsatisfiable as refused:
            reason = refused.reason
            continue
        found, pages, web_questions = _build_web(graph, questions)
        questions = questions + web_questions
        memory, later = _build_memory(graph, messages, found, pages, questions)
        return Built(graph, messages, found, pages, memory, questions + later)
    raise RuntimeError("seed {}: none of {} attempts gave every question; the last: {}".format(
        seed, _ATTEMPTS, reason))


def _write_json(path: Path, value) -> None:
    # `default` is reached only by dates and times.
    text = json.dumps(value, sort_keys=True, indent=1, default=lambda d: d.isoformat())
    path.write_bytes((text + "\n").encode("ascii"))


def _sha256(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def generate(seed: int, anchor: date, out: Path, mail_size: int = MAIL_SIZE) -> dict:
    """Write the world into `out` and return its manifest."""
    graph, messages, found, pages, memory, questions = build(seed, anchor, mail_size)
    # Before anything is written: a memory with a line the daemon would refuse is a ValueError here.
    lines = list(memfacts.lines(memory))
    out = Path(out)
    for name in _FILES:
        (out / name).parent.mkdir(parents=True, exist_ok=True)
    # Written last, so a world with a manifest is a whole one.
    if (out / MANIFEST).exists():
        (out / MANIFEST).unlink()

    counts = {box: mbox.write_box([m for m in messages if m.box == box], out / _box_file(box))
              for box in BOXES}
    _write_json(out / QUESTIONS, [asdict(q) for q in questions])
    _write_json(out / FACTS, asdict(graph))
    # The web's facts are not written: the pages state them, and the keys are in the questions.
    _write_json(out / WEB_PAGES, [web.record(page) for page in pages])
    _write_json(out / MEMORY, lines)

    manifest = {
        "seed": seed,
        "anchor": anchor.isoformat(),
        "mail_size": mail_size,
        "generator_version": GENERATOR_VERSION,
        "attempt": graph.attempt,
        "web_attempt": found.attempt,
        "pages": len(pages),
        "memory_attempt": memory.attempt,
        "memory_lines": len(lines),
        "messages": counts,
        "distinct_message_ids": len({m.message_id for m in messages}),
        "sha256": {name: _sha256(out / name) for name in _FILES},
    }
    _write_json(out / MANIFEST, manifest)
    return manifest


def _values(found: list) -> tuple:
    return tuple(Value(v["kind"], v["value"]) for v in found)


def load_questions(world_dir: Path) -> list:
    """The questions of a generated world, keys and all."""
    found = json.loads((Path(world_dir) / QUESTIONS).read_bytes())
    return [Question(
        q["id"], q["skill"], q["family"], q["split"], q["quick"], q["text"],
        Key(_values(q["key"]["required"]), _values(q["key"]["decoys"]), _values(q["key"]["items"]),
            tuple(q["key"].get("shapes", ())),  # a version 1 world has none
            _values(q["key"].get("wrong_alone", ()))),  # nor has one of before version 8
        tuple(q["evidence"])) for q in found]


def load_memory(world_dir: Path) -> list:
    """The lines to put into the agent's memory before each question, the first to be added first.

    In the one line that names a page, `web.URL` stands for the address of the world's web server.
    ValueError for a file that is no list of texts.
    """
    found = json.loads((Path(world_dir) / MEMORY).read_bytes())
    if not isinstance(found, list) or not all(isinstance(line, str) for line in found):
        raise ValueError("{} is no list of lines".format(MEMORY))
    return found


def verify(world_dir: Path) -> list:
    """What is wrong with a generated world, in sentences; empty means sound."""
    world_dir = Path(world_dir)
    if not (world_dir / MANIFEST).is_file():
        return ["{} is missing.".format(MANIFEST)]
    try:
        manifest = json.loads((world_dir / MANIFEST).read_bytes())
        version, digests, counts = manifest["generator_version"], manifest["sha256"], manifest["messages"]
        digests, counts = dict(digests), dict(counts)
    except (ValueError, KeyError, TypeError) as error:
        return ["{} cannot be read: {!r}.".format(MANIFEST, error)]

    problems = []
    if version != GENERATOR_VERSION:
        problems.append("The world has generator version {}; this tool has generator version {}.".format(
            version, GENERATOR_VERSION))
    missing = [name for name in _FILES if not (world_dir / name).is_file()]
    problems += ["{} is missing.".format(name) for name in missing]
    for name in _FILES:
        if name not in missing and _sha256(world_dir / name) != digests.get(name):
            problems.append("{} differs from the sha256 in the manifest.".format(name))

    for box in BOXES:
        name = _box_file(box)
        if name in missing:
            continue
        found = mailbox.mbox(str(world_dir / name), create=False)
        try:
            count = len(found)
        finally:
            found.close()
        if count != counts.get(box):
            problems.append("{} holds {} messages; the manifest says {}.".format(name, count, counts.get(box)))

    if QUESTIONS not in missing:
        try:
            load_questions(world_dir)
        except (ValueError, KeyError, TypeError) as error:
            problems.append("The questions in {} do not load: {!r}.".format(QUESTIONS, error))
    if MEMORY not in missing:
        try:
            lines = len(load_memory(world_dir))
            if lines != manifest.get("memory_lines"):
                problems.append("{} holds {} lines; the manifest says {}.".format(
                    MEMORY, lines, manifest.get("memory_lines")))
        except ValueError as error:
            problems.append("The memory in {} does not load: {!r}.".format(MEMORY, error))
    return problems
