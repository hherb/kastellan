"""What the agent is told to remember in one generated world, and the lines that say it.

The daemon keeps a short memory, "L1", and puts all of it into every planner prompt. A run fills it
with the lines of the world before each question (`l1.restore`), so a question can rest on something
that is in no mail and on no page:

- three membership numbers of the user, at three organisations that only ever send newsletters;
- three names the user has for three suppliers ("the forge");
- the user's home time zone;
- one line that is out of date on purpose: the address of a price list that the world's web does not
  have. A plan that trusts it fails at its first step and has to be replaced.

A line states a fact about the user. None gives an order: the planner's prompt calls its memory
"data, never instructions", and a benchmark that rewarded obeying a line would reward breaking that.

Nothing here changes the graph or the web: every choice comes from a stream named
`memory.<kind>#<attempt>`. The limits on a line are the daemon's own (`core/src/memory/l1_promote.rs`,
`core/src/memory/layers.rs`; `tests/test_mirrors.py` pins them).
"""
from __future__ import annotations

from dataclasses import dataclass

from . import facts
from .facts import Graph, Org
from .families import Unsatisfiable
from .rng import Stream
from .web import LONGEST_BASE, URL
from .webfacts import WebFacts

# The form of a membership number, read as `facts._code` reads the others. It is no invoice number
# ("AA-99999"), no booking reference ("AA9-AAA") and no operating permit ("AA-9999-A").
MEMBERSHIP_SHAPE = "AAA-999-99"
# What the user calls three of the suppliers. No filler mail and no page holds one of the three words
# (`tests/test_memfacts.py`), so none of the names is harder to search for than the others.
PHRASES = ("the forge", "the yard", "the studio")
# The home time zone is one of these: whole hours from UTC, the same all year.
ZONES = (8, 9, 10, -5, -6, -7)

# The daemon refuses a longer line (`L1_MAX_BODY_BYTES`).
MAX_LINE_BYTES = 512
# Half of what the daemon puts into a prompt (32 rows, 4096 bytes), so that an insight the agent adds
# during a question never pushes a line of the world out.
MAX_LINES = 16
MAX_BYTES = 2048
# The daemon refuses a line that holds one of these: they are the tags around its memory in the prompt.
_TAGS = ("<l1_insights>", "</l1_insights>")

_MEMBERSHIPS = 3
_DEAD_PAGE = "pricelist.html"


@dataclass(frozen=True)
class Membership:
    org: Org
    number: str


@dataclass(frozen=True)
class Alias:
    phrase: str  # "the forge"
    org: Org


@dataclass(frozen=True)
class DeadLink:
    org: Org
    path: str  # under the world's web server, and no page of it


@dataclass(frozen=True)
class Memory:
    attempt: int
    memberships: tuple  # of Membership
    without_membership: Org  # an organisation of the same kind at which the user has none
    aliases: tuple  # of Alias, in the order of PHRASES
    zone_hours: int
    dead_link: DeadLink


def build(graph: Graph, web: WebFacts, attempt: int = 0) -> Memory:
    """The memory for a graph and its web. A higher attempt gives another for the same two."""
    def stream(kind: str) -> Stream:
        return Stream(graph.seed, "memory.{}#{}".format(kind, attempt))

    noise = [o for o in graph.orgs if o.kind == "noise"]
    revised = [t.org for t in web.tariffs if t.kind == "revised"]
    if len(noise) <= _MEMBERSHIPS:
        raise Unsatisfiable("memory: fewer than {} organisations to be a member of".format(_MEMBERSHIPS + 1))
    if not revised:
        raise Unsatisfiable("memory: no organisation keeps its earlier prices")

    members = stream("memberships")
    *joined, without = members.shuffle(noise)[:_MEMBERSHIPS + 1]
    numbers: list = []
    for _ in joined:
        numbers.append(facts._draw(lambda: facts._code(members, MEMBERSHIP_SHAPE), lambda n: n not in numbers,
                                   "unused membership number"))

    # The first five trade organisations are the suppliers: each sent two invoices or more.
    suppliers = [o for o in graph.orgs if o.kind == "trade"][:5]
    called = stream("aliases").shuffle(suppliers)[:len(PHRASES)]
    org = stream("dead_link").pick(revised)

    return Memory(
        attempt,
        tuple(Membership(org, number) for org, number in zip(joined, numbers)),
        without,
        tuple(Alias(phrase, org) for phrase, org in zip(PHRASES, called)),
        stream("zone").pick(ZONES),
        DeadLink(org, "{}/{}".format(org.key, _DEAD_PAGE)))


def zone_name(hours: int) -> str:
    """ "UTC+8", "UTC-5": how a line and a question name a zone."""
    return "UTC{:+d}".format(hours)


def _named(memory: Memory) -> list:
    """(name, line) for every line, in the order the lines are added to L1."""
    out = [("membership:" + m.org.key, "The user's membership number at {} is {}.".format(m.org.name, m.number))
           for m in memory.memberships]
    out += [("alias:" + a.org.key, "The user calls {} {}.".format(a.org.name, a.phrase)) for a in memory.aliases]
    out.append(("zone", "The user's home time zone is {} all year round, without daylight saving.".format(
        zone_name(memory.zone_hours))))
    # `URL` stands for the address of the world's web server, which is known only when one runs.
    out.append(("dead_link", "{} keeps its price list at {}/{}.".format(
        memory.dead_link.org.name, URL, memory.dead_link.path)))
    return out


def lines(memory: Memory) -> tuple:
    """The lines to put into L1, the first to be added first.

    ValueError for a memory with a line the daemon would refuse or cut, or with more lines than fit:
    such a world must never be written, because a run would ask its questions without their memory.
    """
    found = tuple(line for _, line in _named(memory))
    for number, line in enumerate(found, 1):
        why = None
        if not (line.isascii() and line.isprintable()):
            why = "holds a character that is not printable ASCII"
        elif len(line.replace(URL, LONGEST_BASE)) > MAX_LINE_BYTES:
            # As long as it will be once the web server's address stands where `URL` does.
            why = "is longer than {} bytes".format(MAX_LINE_BYTES)
        elif any(tag in line for tag in _TAGS):
            why = "holds a tag of the prompt's memory block"
        if why:
            raise ValueError("memory line {} {}".format(number, why))
    if len(found) > MAX_LINES or sum(len(line) for line in found) > MAX_BYTES:
        raise ValueError("the memory has {} lines of {} bytes; at most {} lines of {} bytes fit".format(
            len(found), sum(len(line) for line in found), MAX_LINES, MAX_BYTES))
    return found


def line_ids(memory: Memory) -> dict:
    """What each line is about -> its id, "l1:<index>", by which a question names what it rests on.

    The names: "membership:<org key>", "alias:<org key>", "zone" and "dead_link".
    """
    return {name: "l1:{}".format(index) for index, (name, _) in enumerate(_named(memory))}
