"""The leak check: whether a file the model is prompted from holds a string of the world it is asked about.

A prompt is tuned on the `dev` questions of some worlds. A sentence of a question, a value of an
answer key or a name of a world that got into a prompt that way would let the model answer from its
prompt; the score would then measure the prompt's memory, not the system (spec §8). So before the
first question every file of the prompts and of the seeds is held against three kinds of string:

- any `WORDS` words in a row of a question's text or of a memory line (the answer rule that ends
  every question is among them);
- every value of every answer key, found the way the scorer finds it in an answer
  (`normalise.states`), so `1,284.37` and `3 November 2026` are seen as the values they state;
- every name of two words or more in the world's facts.

The mail and the pages are not compared: the model is meant to read those. What is found is given
as a file and a kind, never as the string, since a refusal is printed and kept in logs.

One thing a prompt says is no string of a world though a world may say it too: `EXAMPLES`.
"""
from __future__ import annotations

import json
import re
from pathlib import Path
from typing import NamedTuple, Sequence

from . import world
from .normalise import Read

# So many words in a row of a question or a memory line are no chance. Fewer are: "the name of the".
WORDS = 6
# What a file can hold of a world, in the order `kinds` names them.
KINDS = ("words of a question or a memory line", "a value of an answer key", "a name of the world")
_WORD = re.compile(r"[a-z0-9]+")
# What the daemon's own prompts say that a world may come to say by chance. Each is taken out of a
# file before the file is compared, as the exact text it is here: the same value anywhere else in
# the file, or written in any other way, is found as before.
#
# - The planner prompt shows the `now` it is given with a day as an example. That day lies in the
#   months a world's bookings and invoices fall in, so about one world in thirty has a key with it
#   (a booking departs then), and its run would be refused with nothing to take out of the prompt.
#
# `tests/test_leak.py` holds each against the prompts of the repository: one that no prompt says any
# more excuses nothing, and is to be taken out of this list.
EXAMPLES = ('"Sunday, 1 November 2026, 14:05 (AEDT, UTC+11:00)"',)


class Strings(NamedTuple):
    """What of a world must not be in a prompt."""
    phrases: frozenset  # of str: `WORDS` words in a row, lowered, one space between them
    values: tuple  # of families.Value: every value of every key, each once
    names: tuple  # of str: the names of two words or more, lowered and sorted


def _runs(text: str) -> list:
    """Every run of `WORDS` words of the text. Case and whatever stands between two words do not count."""
    words = _WORD.findall(text.lower())
    return [" ".join(words[start:start + WORDS]) for start in range(len(words) - WORDS + 1)]


def _names(found) -> set:
    """Every string under a key "name", at any depth of the facts."""
    names = set()
    if isinstance(found, dict):
        for name, value in found.items():
            if name == "name" and isinstance(value, str):
                names.add(value)
            else:
                names |= _names(value)
    elif isinstance(found, (list, tuple)):  # a tuple: the facts as `dataclasses.asdict` gives them
        for value in found:
            names |= _names(value)
    return names


def gather(questions: Sequence, memory: Sequence[str], facts) -> Strings:
    """The strings of a world, from its questions, its memory lines and its facts (as `facts.json` holds them)."""
    phrases = frozenset(run for text in [q.text for q in questions] + list(memory) for run in _runs(text))
    values = tuple(dict.fromkeys(
        v for q in questions for v in q.key.required + q.key.decoys + q.key.items + q.key.wrong_alone))
    # A name of one word ("Zed") is in too many texts to be a sign of this world.
    names = tuple(sorted({name.lower() for name in _names(facts) if len(name.split()) >= 2}))
    return Strings(phrases, values, names)


def strings(world_dir: Path) -> Strings:
    """The strings of a world on disk. OSError or ValueError for a world whose files cannot be read."""
    world_dir = Path(world_dir)
    facts = json.loads((world_dir / world.FACTS).read_bytes())
    return gather(world.load_questions(world_dir), world.load_memory(world_dir), facts)


def _around_examples(text: str) -> list:
    """The pieces of the text that are left when every one of `EXAMPLES` is taken out.

    Pieces, and not one text with a gap: what stood on the two sides of an example was never side by
    side, so no words in a row and no value may be read across the place it was taken from.
    """
    pieces = [text]
    for example in EXAMPLES:
        pieces = [part for piece in pieces for part in piece.split(example)]
    return pieces


def kinds(text: str, found: Strings) -> list:
    """Which kinds of string of the world the text holds: of `KINDS`, each at most once, in that order.

    What a prompt says as an example (`EXAMPLES`) does not count.
    """
    pieces = _around_examples(text)
    # Each piece is read once for all the values and names (`normalise.Read`), not once for each.
    read = [Read(piece) for piece in pieces]
    held = [any(found.phrases.intersection(_runs(piece)) for piece in pieces),
            any(piece.states(value) for piece in read for value in found.values),
            any(piece.has_name(name) for piece in read for name in found.names)]
    return [kind for kind, has in zip(KINDS, held) if has]


def _texts(data: bytes) -> list:
    """A file's bytes as text, in each way a prompt file may have been written.

    UTF-8 first, with whatever is no UTF-8 replaced. UTF-16 puts a NUL beside every plain letter, so
    read as UTF-8 no word of such a file is found; a file with a NUL in it is therefore read as
    UTF-16 as well, in both byte orders (with or without the mark that says which).
    """
    texts = [data.decode("utf-8", errors="replace")]
    if b"\x00" in data:
        texts += [data.decode(encoding, errors="replace") for encoding in ("utf-16-le", "utf-16-be")]
    return texts


def check(directories: Sequence[Path], world_dir: Path) -> list:
    """(file, kind) for every file under the directories that holds a string of the world, sorted.

    A directory that is not there is passed over: an instance need not have seeds. A file is read as
    text whatever its bytes are, so that one that is no text neither stops the check nor hides a
    string that stands in it; one written as UTF-16 is read as that too (`_texts`). A kind is named
    once a file, whichever reading found it.
    """
    found = strings(world_dir)
    files = sorted(path for directory in directories for path in Path(directory).rglob("*") if path.is_file())
    out = []
    for path in files:
        held = {kind for text in _texts(path.read_bytes()) for kind in kinds(text, found)}
        out += [(path, kind) for kind in KINDS if kind in held]
    return out
