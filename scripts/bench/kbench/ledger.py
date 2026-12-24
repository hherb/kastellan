"""The seed ledger: which seeds were asked about, with which split and what for.

A change to a prompt or to the workflow counts as an improvement only when the `test` questions, on a
seed that was not used while tuning, improve as well (spec §8). "Not used while tuning" has to be
known from somewhere: every run on a seed that is no development seed appends one line here, and a
run of the `test` split refuses a seed that an earlier line shows with the `dev` split.

The ledger is a file of the repository, one JSON object a line, so that it is shared by everyone who
tunes and shows in a diff. It holds a seed, never a value of its world. `KBENCH_LEDGER` names another
file; the tests set it, so that none of them writes this one.
"""
from __future__ import annotations

import json
import os
from pathlib import Path
from typing import Mapping, Optional

_FILE = Path(__file__).resolve().parent / "ledger.jsonl"
# The splits whose run has shown its seed's `dev` questions to whoever tunes.
_TUNED = ("dev", "both")


class Unreadable(Exception):
    """The ledger is there and cannot be read, so no seed can be taken for unused. Says why, not where."""


def path(env: Mapping[str, str]) -> Path:
    """Where the ledger is: `KBENCH_LEDGER`, or the file beside this module."""
    return Path(env["KBENCH_LEDGER"]) if env.get("KBENCH_LEDGER") else _FILE


def read(ledger: Path) -> list:
    """The entries, the first appended first; none for no file. `Unreadable` for anything else."""
    try:
        text = Path(ledger).read_text(encoding="utf-8")
    except FileNotFoundError:
        return []
    except (OSError, UnicodeDecodeError) as error:
        raise Unreadable(str(error)) from None
    lines = text.split("\n")
    if lines[-1] == "":  # the end of the last line, or a file without one
        lines.pop()
    entries = []
    for number, line in enumerate(lines, 1):
        try:
            entry = json.loads(line)
        except ValueError:
            entry = None
        if not isinstance(entry, dict):
            raise Unreadable("line {} is no JSON object".format(number))
        entries.append(entry)
    return entries


def refusal(entries: list, seed: int, split: str) -> Optional[str]:
    """Why a run of this split may not use this seed; None if it may.

    Only a run that confirms is refused anything: `test`, and `both`, which holds the `test`
    questions. Its seed must not be one whose `dev` questions were asked before, under any generator
    version, since the names and the facts of a seed's world outlive a version.
    """
    if split == "dev":
        return None
    for entry in entries:
        if entry.get("seed") == seed and not isinstance(entry.get("seed"), bool) and entry.get("split") in _TUNED:
            return ("seed {} was used with the split {} on {} ({}); confirm a change on a seed that tuning "
                    "has not seen").format(seed, entry.get("split"), entry.get("date"), entry.get("purpose"))
    return None


def unwritable(ledger: Path) -> Optional[str]:
    """Why a line could not be appended; None if one could. Opens the file as `append` does, and writes nothing."""
    try:
        os.close(os.open(str(ledger), os.O_WRONLY | os.O_APPEND | os.O_CREAT, 0o644))
    except OSError as error:
        return str(error)
    return None


def _ends_a_line(ledger: Path) -> bool:
    """Whether the next byte written would begin a line: no file, an empty one, or one whose last byte is a newline."""
    try:
        with open(str(ledger), "rb") as handle:
            handle.seek(0, os.SEEK_END)
            if not handle.tell():
                return True
            handle.seek(-1, os.SEEK_END)
            return handle.read(1) == b"\n"
    except FileNotFoundError:
        return True


def append(ledger: Path, entry: dict) -> None:
    """Add one entry as one line, in one write, so that two runs at once cannot mix their lines.

    A ledger that a person edited or merged may lack its last newline, and `read` takes it so. The
    line then begins with one: glued to the last line it would make the whole ledger unreadable,
    and every later run would be refused. `OSError` if the line could not be written whole (a full
    disk): what is left is a cut line, which `read` refuses until someone has looked at it.
    """
    line = (json.dumps(entry, sort_keys=True, ensure_ascii=True) + "\n").encode("ascii")
    if not _ends_a_line(ledger):
        line = b"\n" + line
    handle = os.open(str(ledger), os.O_WRONLY | os.O_APPEND | os.O_CREAT, 0o644)
    try:
        written = os.write(handle, line)
        os.fsync(handle)
    finally:
        os.close(handle)
    if written != len(line):
        raise OSError("only {} of {} bytes of the ledger's line were written to {}".format(written, len(line), ledger))
