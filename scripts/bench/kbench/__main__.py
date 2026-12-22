"""Command-line entry point: `kbench <command>`."""
from __future__ import annotations

import argparse
import json
import os
import subprocess
import sys
import time
import traceback
from datetime import date, datetime, timezone
from pathlib import Path

from kbench import GENERATOR_VERSION, guard, instance, lifecycle, runner, score, world

COMMANDS = ("generate", "precheck", "up", "run", "score", "down", "status", "bench")
# `bench` tries to stop the instance this often, a second apart, while another kbench has the lock.
_DOWN_TRIES = 300


def _not_built(args: argparse.Namespace) -> int:
    print("kbench {}: not built yet".format(args.command), file=sys.stderr)
    return 2


def _generate(args: argparse.Namespace) -> int:
    # The one place the clock is read for a world: the rest of the generator is given the date.
    anchor = args.anchor or datetime.now(timezone.utc).date()
    out = args.out
    if out is None:
        p = instance.paths(os.environ)
        instance.assert_isolated(p, os.environ)
        out = p.worlds / world.key_name(args.seed, anchor, args.mail_size)
    try:
        manifest = world.generate(args.seed, anchor, out, args.mail_size)
    except ValueError as refused:  # a mail size the facts do not fit in
        print("kbench generate: {}".format(refused), file=sys.stderr)
        return 2
    print(out / "manifest.json")
    for box in world.BOXES:
        print("{}: {} messages".format(box, manifest["messages"][box]))
    problems = world.verify(out)
    for problem in problems:
        print("kbench generate: " + problem, file=sys.stderr)
    return 1 if problems else 0


def _say(line: str) -> None:
    # Flushed: a first `up` takes minutes, and is often watched through a pipe or a log.
    print(line, flush=True)


def _complain(line: str) -> None:
    guard.quiet(lambda text: print(text, file=sys.stderr, flush=True))(line)


def _up(args: argparse.Namespace) -> int:
    p = instance.paths(os.environ)
    anchor = args.anchor or datetime.now(timezone.utc).date()
    world_dir = p.worlds / world.key_name(args.seed, anchor, args.mail_size)
    if not world_dir.is_dir():
        have = sorted(d.name for d in p.worlds.glob("s{}-*".format(args.seed)))
        raise lifecycle.Refused("there is no world {}; `kbench generate` makes one. Worlds with this seed: "
                               "{}".format(world_dir, ", ".join(have) or "none"))
    found = lifecycle.up(p, world_dir, p.home / "settings.env", args.model, args.bin_src, args.live_mode,
                        subprocess.run, say=_say)
    # What instance.json holds, with one thing shortened: the binaries' digests to their number.
    shown = dict(found, binaries_sha256="{} files".format(len(found["binaries_sha256"])))
    guard.quiet(_say)(json.dumps(shown, indent=1))
    return 0


def _down(args: argparse.Namespace) -> int:
    problems = lifecycle.down(instance.paths(os.environ), subprocess.run, say=_say)
    if problems:
        _complain("kbench down: {} problem(s), named above".format(len(problems)))
    return 1 if problems else 0


def _run(args: argparse.Namespace) -> int:
    p = instance.paths(os.environ)
    runs = instance.runs_dir(os.environ)
    found = runner.read_instance(p)
    world_dir = Path(found["world_dir"])
    if args.resume:
        run_dir = runner.resumable(runs, found["world_key"], args.size, args.split)
    else:
        seed = json.loads((world_dir / "manifest.json").read_text(encoding="utf-8"))["seed"]
        run_dir = runner.new_run_dir(runs, args.size, seed)
    guard.quiet(_say)(str(run_dir))
    args.run_dir = run_dir
    return runner.run(p, world_dir, run_dir, args.size, args.split, args.resume, say=_say)


def _score(args: argparse.Namespace) -> int:
    run_dir = args.run_dir
    if run_dir is None:
        found = runner.run_dirs(instance.runs_dir(os.environ))
        if not found:
            raise score.NoRun("there is no run in {}".format(instance.runs_dir(os.environ)))
        run_dir = found[-1]
    made, reasons = score.report(run_dir)
    score.save(run_dir, made)
    say = guard.quiet(_say)  # the report is on disk by now
    say(score.markdown(made))
    say(str(run_dir / "report.md"))
    for reason in reasons:
        _complain("kbench score: not valid: " + reason)
    return 1 if reasons else 0


def _bench(args: argparse.Namespace) -> int:
    if not args.no_precheck:
        _complain("kbench bench: warning: the pre-check is not built yet; it is skipped")
    # Fixed here, so that midnight cannot fall between making the world and using it.
    args.anchor = args.anchor or datetime.now(timezone.utc).date()
    world_dir = instance.paths(os.environ).worlds / world.key_name(args.seed, args.anchor, args.mail_size)
    if not (world_dir / "manifest.json").is_file():
        code = _generate(args)
        if code:
            return code
    problems = _up_run_down(args)
    # An instance that did not stop cleanly, or a live core not restored, must not look like success.
    return max(_score(args), 1 if problems else 0)


def _up_run_down(args: argparse.Namespace) -> list:
    """`up`, `run` and, whatever happens from the start of `up` on, `down`; returns its problems."""
    ended = []  # what `down` returned, once it has; or that there is nothing to stop

    def end() -> None:
        if not ended:
            ended.append(_down_when_free())

    with guard.interrupts():
        # Two layers: `up` and `run` have handlers of their own, so a first signal may have been
        # spent on those, and the one that comes here can still cut the inner `end` short. After
        # that one, signals are ignored until this block is left.
        try:
            try:
                try:
                    _up(args)
                except (instance.IsolationError, lifecycle.Refused, instance.SettingsError):
                    ended.append([])  # `up` changed nothing; what runs, if anything, is not ours
                    raise
                _run(args)
            finally:
                end()
        finally:
            end()
    return ended[0]


def _down_when_free() -> list:
    for tries_left in reversed(range(_DOWN_TRIES)):
        try:
            problems = lifecycle.down(instance.paths(os.environ), subprocess.run, say=_say)
            break
        except lifecycle.Refused as busy:
            if not tries_left:
                raise
            if tries_left == _DOWN_TRIES - 1:
                _complain("kbench bench: {}; waiting to stop the instance".format(busy))
            time.sleep(1)
    if problems:
        _complain("kbench bench: {} problem(s) while stopping, named above".format(len(problems)))
    return problems


def _status(args: argparse.Namespace) -> int:
    print("\n".join(lifecycle.status(instance.paths(os.environ), subprocess.run)))
    return 0


def _world_options(parser: argparse.ArgumentParser) -> None:
    parser.add_argument("--seed", type=int, required=True)
    parser.add_argument("--anchor", type=date.fromisoformat, help="YYYY-MM-DD; default: today in UTC")
    parser.add_argument("--mail-size", type=int, default=5000, help="messages in the world")


def _instance_options(parser: argparse.ArgumentParser, mode_required: bool) -> None:
    parser.add_argument("--model", help="default: KASTELLAN_LLM_LOCAL_MODEL from the settings")
    parser.add_argument("--bin-src", type=Path, default=lifecycle.REPO / "target" / "release",
                        help="directory of the built programs; default: %(default)s")
    mode = parser.add_mutually_exclusive_group(required=mode_required)
    mode.add_argument("--stop-live", dest="live_mode", action="store_const", const="stop-live",
                      help="stop the live core until `kbench down`")
    mode.add_argument("--beside-live", dest="live_mode", action="store_const", const="beside-live",
                      help="leave the live core running")


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(prog="kbench", description="Kastellan mail-world benchmark.")
    parser.add_argument(
        "--version", action="version", version="kbench generator {}".format(GENERATOR_VERSION)
    )
    sub = parser.add_subparsers(dest="command", metavar="command")
    sub.required = True
    commands = {}
    for name in COMMANDS:
        # Each task replaces its command's handler with the real one.
        commands[name] = sub.add_parser(name)
        commands[name].set_defaults(handler=_not_built)

    generate = commands["generate"]
    _world_options(generate)
    generate.add_argument("--out", type=Path, help="default: <benchmark home>/worlds/<world name>")
    generate.set_defaults(handler=_generate)

    up = commands["up"]
    _world_options(up)
    _instance_options(up, mode_required=False)
    up.set_defaults(handler=_up)
    commands["down"].set_defaults(handler=_down)
    commands["status"].set_defaults(handler=_status)

    run = commands["run"]
    run.add_argument("--size", choices=sorted(runner.SIZES), required=True)
    run.add_argument("--split", choices=runner.SPLITS, default="dev", help="default: %(default)s")
    run.add_argument("--resume", action="store_true",
                     help="go on with the newest run of the same world, size and split")
    run.set_defaults(handler=_run)

    scored = commands["score"]
    scored.add_argument("run_dir", type=Path, nargs="?", metavar="RUN_DIR", help="default: the newest run")
    scored.set_defaults(handler=_score)

    bench = commands["bench"]
    _world_options(bench)
    _instance_options(bench, mode_required=True)
    bench.add_argument("--size", choices=sorted(runner.SIZES), required=True)
    bench.add_argument("--no-precheck", action="store_true", help="do not check the model first")
    bench.set_defaults(handler=_bench, out=None, split="dev", resume=False)
    return parser


def main(argv=None) -> int:
    args = build_parser().parse_args(argv)
    try:
        return args.handler(args)
    except (instance.IsolationError, lifecycle.Refused, instance.SettingsError,
            score.NoRun) as refused:
        _complain("kbench {}: {}".format(args.command, refused))
        return 2
    except lifecycle.UpError as failed:
        _complain("kbench {}: failed at {}".format(args.command, failed))
        return 1
    except runner.RunError as failed:
        _complain("kbench {}: {}".format(args.command, failed))
        return 1
    except KeyboardInterrupt:
        _complain("kbench {}: interrupted".format(args.command))
        return 130
    except Exception:
        # Printed here rather than by Python, which would print it after the line below.
        _complain(traceback.format_exc().rstrip())
        return 1
    finally:
        if args.command in ("up", "down", "bench"):
            left = lifecycle.leftover(instance.paths(os.environ))
            if left:
                _complain(left)


if __name__ == "__main__":
    sys.exit(main())
