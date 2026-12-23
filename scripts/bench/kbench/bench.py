"""`kbench bench`: the pre-check, the world, the instance, the questions and the report in one process.

Whatever happens once `up` has begun, `down` runs: with `--stop-live` a `down` that was skipped
would leave the operator's live core stopped.
"""
from __future__ import annotations

import os
import subprocess
import time
from datetime import datetime, timezone

from . import guard, instance, lifecycle, runner, world

# `down` is tried this often, a second apart, while another kbench has the lock.
_DOWN_TRIES = 300


def bench(args, precheck, generate, up, run, score, say, complain) -> int:
    """All steps in one process. The steps are the command functions, each called with `args`."""
    if not args.no_precheck:
        code = precheck(args)
        if code:
            complain("kbench bench: the pre-check failed; nothing was started (--no-precheck goes on without it)")
            return code
    # Fixed here, so that midnight cannot fall between making the world and using it.
    args.anchor = args.anchor or datetime.now(timezone.utc).date()
    world_dir = instance.paths(os.environ).worlds / world.key_name(args.seed, args.anchor, args.mail_size)
    if not (world_dir / "manifest.json").is_file():
        code = generate(args)
        if code:
            return code
    runner.check_ready(instance.paths(os.environ), world_dir, args.size, args.split, os.environ, args.skill,
                       purpose=args.purpose)
    problems = _up_run_down(args, up, run, say, complain)
    # An instance that did not stop cleanly, or a live core not restored, must not look like success.
    return max(score(args), 1 if problems else 0)


def _up_run_down(args, up, run, say, complain) -> list:
    """`up`, `run` and, whatever happens from the start of `up` on, `down`; returns its problems."""
    ended = []  # what `down` returned, once it has; or that there is nothing to stop

    def end() -> None:
        if not ended:
            ended.append(_down_when_free(say, complain))

    with guard.interrupts():
        # Two layers: `up` and `run` have handlers of their own, so a first signal may have been
        # spent on those, and the one that comes here can still cut the inner `end` short. After
        # that one, signals are ignored until this block is left.
        try:
            try:
                try:
                    up(args)
                except (instance.IsolationError, lifecycle.Refused, instance.SettingsError):
                    ended.append([])  # `up` changed nothing; what runs, if anything, is not ours
                    raise
                run(args)
            finally:
                end()
        finally:
            end()
    return ended[0]


def _down_when_free(say, complain) -> list:
    for tries_left in reversed(range(_DOWN_TRIES)):
        try:
            problems = lifecycle.down(instance.paths(os.environ), subprocess.run, say=say)
            break
        except lifecycle.Refused as busy:
            if not tries_left:
                raise
            if tries_left == _DOWN_TRIES - 1:
                complain("kbench bench: {}; waiting to stop the instance".format(busy))
            time.sleep(1)
    if problems:
        complain("kbench bench: {} problem(s) while stopping, named above".format(len(problems)))
    return problems
