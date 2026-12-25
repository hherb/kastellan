"""`kbench bench`: the pre-check, the worlds, the instance, the questions and the report in one process.

One seed is one run. Several seeds are a campaign (`campaign`): each world in turn is brought up,
asked and stopped, and the report is of all of them. Nothing is started before every world is there
and `runner.check_ready` has passed for each, so a night is not lost to the third world's refusal.

Whatever happens once `up` has begun, `down` runs: with `--stop-live` a `down` that was skipped
would leave the operator's live core stopped.
"""
from __future__ import annotations

import json
import os
import subprocess
import time
from datetime import date, datetime, timezone
from pathlib import Path
from typing import Optional

from . import campaign, guard, instance, lifecycle, runner, world

# `down` is tried this often, a second apart, while another kbench has the lock.
_DOWN_TRIES = 300
# The pre-check is tried this often, this far apart, while the model's server gives no answer in
# time: a server that is busy with another request passes a little later (`precheck.busy`).
PRECHECK_TRIES = 3
PRECHECK_WAIT_S = 120
# The hours a campaign of the full size is given unless told otherwise: a night.
FULL_HOURS = 8.0
# The clock of a campaign's hours; a name of its own, so that a test can move it.
_now = time.monotonic


def bench(args, precheck, generate, up, run, score, say, complain) -> int:
    """All steps in one process. The steps are the command functions, each called with `args`."""
    directory, described = _resolved(args)
    code = _prechecked(args, precheck, complain)
    if code:
        return code
    # Fixed here, so that midnight cannot fall between making the world and using it.
    args.anchor = args.anchor or datetime.now(timezone.utc).date()
    if directory is not None or len(args.seeds) > 1:
        return _several(args, directory, described, generate, up, run, score, say, complain)
    args.seed = args.seeds[0]
    code = _made_ready(args, generate)
    if code:
        return code
    problems = _up_run_down(args, up, run, say, complain)
    # An instance that did not stop cleanly, or a live core not restored, must not look like success.
    return max(score(args), 1 if problems else 0)


def _resolved(args) -> tuple:
    """Settle what is asked, from the command line or from the campaign that is gone on with.

    Leaves the seeds in `args.seeds` (`args.seed` is then one seed at a time, as the steps take it)
    and returns (the campaign's directory, what its file holds), or (None, None) for a new start.
    """
    if args.campaign is not None:
        given = [option for option, value in (
            ("--seed", args.seed), ("--size", args.size), ("--split", args.split), ("--skill", args.skill),
            ("--anchor", args.anchor), ("--mail-size", args.mail_size), ("--purpose", args.purpose))
            if value is not None]
        if given:
            raise lifecycle.Refused("--campaign goes on with a campaign as it was begun; {} cannot be given "
                                    "with it".format(", ".join(given)))
        directory = Path(args.campaign).resolve()
        described = campaign.read(directory)
        runs = instance.runs_dir(os.environ)
        if directory.parent != runs.resolve():  # the runs are named in the file, and looked for beside it
            raise lifecycle.Refused("the campaign {} is not in the results directory {}".format(directory, runs))
        missing = [name for name in campaign.BEGUN if name not in described]
        if missing:
            raise lifecycle.Refused("the campaign {} does not say its {}, so it cannot be gone on with".format(
                directory, ", ".join(missing)))
        described["runs"] = described.get("runs") or {}
        args.seeds, args.size, args.split = list(described["seeds"]), described["size"], described["split"]
        args.skill, args.purpose, args.mail_size = described["skills"], described["purpose"], described["mail_size"]
        try:
            args.anchor = date.fromisoformat(described["anchor"])
        except (TypeError, ValueError):
            raise lifecycle.Refused("the campaign {} names no day as its anchor, so its worlds cannot be "
                                    "told".format(directory)) from None
        if args.hours is None:
            args.hours = described.get("hours")
        # One model a campaign: the one its first whole run was asked of, as that run recorded it (the
        # settings may name another by now); before there is such a run, the one it was begun with.
        first = _first_whole(directory, described)
        model = _recorded_model(first) if first is not None else None
        model = model or described.get("model")
        if model is not None and args.model not in (None, model):
            raise lifecycle.Refused("the campaign was begun with the model {}; --model {} cannot be given "
                                    "with --campaign, since its runs would not be of one model".format(
                                        model, args.model))
        args.model = model or args.model
        described["not_run"] = {}  # what the hours left out before is asked now
    else:
        directory = described = None
        if not args.seed:
            raise lifecycle.Refused("say which world: --seed, once for each, or --campaign to go on with one")
        if args.size is None:
            raise lifecycle.Refused("say how much to ask: --size")
        args.seeds = list(args.seed)
        if len(set(args.seeds)) != len(args.seeds):
            raise lifecycle.Refused("a seed is given twice; a world asked twice says little more than once")
        args.split = args.split or "dev"
        args.mail_size = world.MAIL_SIZE if args.mail_size is None else args.mail_size
        if args.size == "full" and len(args.seeds) < 2:
            raise lifecycle.Refused("the size full is every question in two worlds or more: give --seed more "
                                    "than once (--size all asks every question of one world)")
        if args.hours is not None and len(args.seeds) < 2:
            raise lifecycle.Refused("--hours is for several worlds; one world is asked to its end")
        if args.hours is None and args.size == "full":
            args.hours = FULL_HOURS
    if args.hours is not None and not args.hours > 0:
        raise lifecycle.Refused("--hours {} is no time to ask in".format(args.hours))
    return directory, described


def _prechecked(args, precheck, complain) -> int:
    """The pre-check's exit code; it is tried again, after a wait, only while the server was busy."""
    if args.no_precheck:
        return 0
    for tries_left in reversed(range(PRECHECK_TRIES)):
        args.precheck_busy = False  # `precheck` sets it
        code = precheck(args)
        if not code:
            return 0
        if not tries_left or not args.precheck_busy:
            break
        complain("kbench bench: the model's server gave no answer in time and may be busy; the pre-check is "
                 "tried again in {} seconds".format(PRECHECK_WAIT_S))
        time.sleep(PRECHECK_WAIT_S)
    complain("kbench bench: the pre-check failed; nothing was started (--no-precheck goes on without it)")
    return code


def _world_dir(args) -> Path:
    return instance.paths(os.environ).worlds / world.key_name(args.seed, args.anchor, args.mail_size)


def _made_ready(args, generate, check: bool = True) -> int:
    """Make the world of `args.seed` if it is not there, and refuse now what `run` would refuse for it."""
    if not (_world_dir(args) / "manifest.json").is_file():
        code = generate(args)
        if code:
            return code
    if check:
        runner.check_ready(instance.paths(os.environ), _world_dir(args), args.size, args.split, os.environ,
                           args.skill, purpose=args.purpose)
    return 0


def _first_whole(directory: Path, described: dict) -> Optional[Path]:
    """The first of a campaign's runs, in the order of its seeds, that asked everything; None if none has."""
    for seed in described["seeds"]:
        name = (described.get("runs") or {}).get(str(seed))
        if name and campaign.whole(directory.parent / name):
            return directory.parent / name
    return None


def _recorded_model(run_dir: Path) -> Optional[str]:
    """The model a run says it was asked of; None if its `run.json` does not say."""
    try:
        found = json.loads((run_dir / runner.RUN_FILE).read_text(encoding="utf-8")).get("model")
    except (OSError, ValueError, AttributeError):
        return None
    return found if isinstance(found, str) else None


def _to_ask(directory: Path, described: dict) -> list:
    """(seed, the run to resume or None) for each seed of a campaign that has no whole run yet, in order."""
    found = []
    for seed in described["seeds"]:
        name = described["runs"].get(str(seed))
        run_dir = directory.parent / name if name else None
        if run_dir is not None and campaign.whole(run_dir):
            continue
        # A run that was refused or failed before it had a `run.json` is asked anew.
        found.append((seed, run_dir if run_dir is not None and (run_dir / runner.RUN_FILE).is_file() else None))
    return found


def _seconds(described: dict) -> dict:
    """The seconds each world of a campaign took so far, by its seed as the file names it; none for a
    campaign from before they were kept, and nothing that is not a number of seconds."""
    found = described.get("seconds")
    if not isinstance(found, dict):
        return {}
    return {seed: float(took) for seed, took in found.items()
            if isinstance(took, (int, float)) and not isinstance(took, bool) and took >= 0}


def _several(args, directory: Optional[Path], described: Optional[dict], generate, up, run, score, say,
             complain) -> int:
    """A campaign: new (`directory` is None) or gone on with. Returns the exit code."""
    new = directory is None
    if new:
        directory = campaign.new_dir(instance.runs_dir(os.environ), args.size, args.seeds)
        described = {
            "campaign_id": directory.name, "size": args.size, "split": args.split, "skills": args.skill,
            "seeds": args.seeds, "anchor": args.anchor.isoformat(), "mail_size": args.mail_size,
            "purpose": args.purpose, "live_mode": args.live_mode, "hours": args.hours,
            "model": args.model,  # as it was given; None is the model the settings name
            "started": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()), "runs": {}, "not_run": {},
            "seconds": {}}
    todo = _to_ask(directory, described)
    for seed, resume_dir in todo:
        args.seed = seed
        # A run that goes on was let through when it began; its seed is in the ledger since.
        code = _made_ready(args, generate, check=resume_dir is None)
        if code:
            return code
    runs = directory.parent
    if new:
        directory.mkdir(parents=True, mode=0o700)
    campaign.write(directory, described)
    say(str(directory))
    go_on = "`kbench bench --campaign {}` goes on with it".format(directory)

    # How long each world took to ask, by its seed, over every time the campaign was gone on with. It
    # is the pace: without it a campaign that goes on would take the short rest of a run that was cut
    # short for the time a world takes, and begin a whole world however few hours are left.
    seconds = described["seconds"] = dict(_seconds(described))
    started, longest, problems = _now(), max(seconds.values(), default=0.0), []
    # Every world is held against one whole run of the campaign, so that a changed prompt, tool or
    # setting refuses the world before its first question and not the report after the last.
    alike = _first_whole(directory, described)
    try:
        for number, (seed, resume_dir) in enumerate(todo):
            # The night must not grow: no world is begun that, at the pace of the slowest so far,
            # would end after the hours given.
            if number and args.hours is not None and _now() - started + longest > args.hours * 3600:
                left = [str(seed) for seed, _ in todo[number:]]
                described["not_run"] = dict.fromkeys(left, campaign.TIME)
                complain("kbench bench: the {:g} hours do not hold another world; not asked: seed {}. {}".format(
                    args.hours, ", ".join(left), go_on))
                break
            began = _now()
            # Named and written down before the world is started: however this process ends, the
            # campaign's file names every run that was begun, and going on finds it.
            into = resume_dir or runner.new_run_dir(runs, args.size, seed)
            described["runs"][str(seed)] = into.name
            campaign.write(directory, described)
            args.seed, args.resume, args.into = seed, resume_dir is not None, into
            args.alike = alike
            try:
                problems = _up_run_down(args, up, run, say, complain)
            finally:  # also for a run that failed: what it took so far is part of its world's time
                seconds[str(seed)] = round(seconds.get(str(seed), 0.0) + _now() - began, 1)
            if alike is None and campaign.whole(into):
                alike = into
            longest = max(longest, seconds[str(seed)])
            if problems:
                complain("kbench bench: the instance did not stop cleanly, so no other world is begun. "
                         "{}".format(go_on))
                break
    except BaseException:
        complain("kbench bench: the campaign was cut short. {}".format(go_on))
        try:
            campaign.write(directory, described)  # the times so far; the error that cut it short stands
        except OSError:
            pass
        raise
    campaign.write(directory, described)
    args.run_dir = directory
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
