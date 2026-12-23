"""The benchmark daemon's L1 memory, through `kastellan-cli memory l1`.

L1 is the memory the daemon puts into every planner prompt. A task may add to it when it ends, so a
run empties it before every question and puts the world's own lines back (`restore`): no question
may see what an earlier one left, and every one sees what the world tells the agent to remember.

The commands and what they print are those of `memory_l1.rs` in `core/src/bin/kastellan-cli/`, which
`main.rs` there routes `memory` to (`tests/test_mirrors.py` pins them).
"""
from __future__ import annotations

import re
import subprocess
from typing import Sequence

from .asking import Context, RunError
from .web import URL

# A row of `memory l1 list`: the id, then when it was created. A body may go on over more lines.
_L1_ROW = re.compile(r"^([0-9]+) +[0-9]{4}-[0-9]{2}-[0-9]{2}\b")
# What `memory l1 add` prints for a line it stored. For one it has already it prints `_DUPLICATE` and
# stores nothing, so the line would be missing from where a restore put the others.
_INSERTED = re.compile(r"inserted id=[0-9]+\s*\Z")
_DUPLICATE = "skipped_duplicate"


def _call(ctx: Context, *args: str) -> str:
    what = " ".join(("memory", "l1") + args)
    try:
        done = ctx.cli("memory", "l1", *args)
    except (OSError, subprocess.TimeoutExpired) as error:
        raise RunError("`{}` failed: {}".format(what, type(error).__name__)) from None
    if done.returncode != 0:
        raise RunError("`{}` failed: {}".format(what, done.stderr.strip() or done.returncode))
    return done.stdout


def _listed(ctx: Context, *flags: str) -> tuple:
    """(the ids of the rows `memory l1 list` gives, whether it gave anything below its heading)."""
    head, _, body = _call(ctx, "list", *flags).partition("\n")
    if head.split() != ["ID", "CREATED_AT", "BODY"]:
        raise RunError("`memory l1 list` has another heading than expected: {!r}".format(head))
    rows = [_L1_ROW.match(line) for line in body.split("\n")]
    return [row.group(1) for row in rows if row], bool(body.strip())


def empty(ctx: Context) -> None:
    """Remove every L1 memory, so that no question sees what an earlier one left."""
    for _ in range(3):
        ids, something = _listed(ctx, "--all")
        if not something:
            return
        for number in ids:
            _call(ctx, "remove", number)
    raise RunError("L1 memories are left after removing them three times")


def _add(ctx: Context, number: int, body: str) -> None:
    """Add one line. An error names the line by its number: its text may hold a value of a key, and
    what the CLI says of a line it refuses may repeat that text."""
    def refuse(why: str) -> RunError:
        return RunError("memory line {} was not added: {}".format(number, why))

    try:
        done = ctx.cli("memory", "l1", "add", body)
    except (OSError, subprocess.TimeoutExpired) as error:
        raise refuse(type(error).__name__) from None
    if done.returncode != 0:
        raise refuse("`memory l1 add` ended with status {}".format(done.returncode))
    if not _INSERTED.match(done.stdout):
        raise refuse("`memory l1 add` said {}".format(
            _DUPLICATE if done.stdout.startswith(_DUPLICATE) else "something else than `inserted id=`"))


def restore(ctx: Context, lines: Sequence[str], base: str) -> int:
    """Leave in L1 exactly the world's memory lines; returns how many rows a prompt will then hold.

    L1 is emptied first, whatever it holds: an insight an earlier question raised, a line of an
    earlier restore that was cut short. Each line is then added in order, with the address of the
    world's web server (`base`) in place of its token. At the end the daemon is asked for the part
    of L1 it puts into a prompt: RunError if that is not one row per line, because a question would
    then be asked without something it rests on.
    """
    empty(ctx)
    for number, line in enumerate(lines, 1):
        _add(ctx, number, line.replace(URL, base))
    ids, _ = _listed(ctx)  # without `--all`: the slice of a prompt
    if len(ids) != len(lines):
        raise RunError("the prompt's slice of L1 holds {} rows after {} memory lines were added".format(
            len(ids), len(lines)))
    return len(ids)
