"""The benchmark daemon's L1 memory, through `kastellan-cli memory l1`.

L1 is the memory the daemon puts into every planner prompt. A task may add to it when it ends, so a
run empties it before every question: no question may see what an earlier one left.

The commands and what they print are those of `memory_l1.rs` in `core/src/bin/kastellan-cli/`, which
`main.rs` there routes `memory` to (`tests/test_mirrors.py` pins them).
"""
from __future__ import annotations

import re
import subprocess

from .asking import Context, RunError

# A row of `memory l1 list`: the id, then when it was created. A body may go on over more lines.
_L1_ROW = re.compile(r"^([0-9]+) +[0-9]{4}-[0-9]{2}-[0-9]{2}\b")


def _call(ctx: Context, *args: str) -> str:
    what = " ".join(("memory", "l1") + args)
    try:
        done = ctx.cli("memory", "l1", *args)
    except (OSError, subprocess.TimeoutExpired) as error:
        raise RunError("`{}` failed: {}".format(what, type(error).__name__)) from None
    if done.returncode != 0:
        raise RunError("`{}` failed: {}".format(what, done.stderr.strip() or done.returncode))
    return done.stdout


def empty(ctx: Context) -> None:
    """Remove every L1 memory, so that no question sees what an earlier one left."""
    for _ in range(3):
        head, _, body = _call(ctx, "list", "--all").partition("\n")
        if head.split() != ["ID", "CREATED_AT", "BODY"]:
            raise RunError("`memory l1 list` has another heading than expected: {!r}".format(head))
        if not body.strip():
            return
        for line in body.split("\n"):
            row = _L1_ROW.match(line)
            if row:
                _call(ctx, "remove", row.group(1))
    raise RunError("L1 memories are left after removing them three times")
