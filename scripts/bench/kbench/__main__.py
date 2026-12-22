"""Command-line entry point: `kbench <command>`."""
from __future__ import annotations

import argparse
import json
import os
import subprocess
import sys
import traceback
from datetime import date, datetime, timezone
from pathlib import Path

from kbench import GENERATOR_VERSION, guard, instance, lifecycle, world

COMMANDS = ("generate", "precheck", "up", "run", "score", "down", "status", "bench")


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


def _status(args: argparse.Namespace) -> int:
    print("\n".join(lifecycle.status(instance.paths(os.environ), subprocess.run)))
    return 0


def _world_options(parser: argparse.ArgumentParser) -> None:
    parser.add_argument("--seed", type=int, required=True)
    parser.add_argument("--anchor", type=date.fromisoformat, help="YYYY-MM-DD; default: today in UTC")
    parser.add_argument("--mail-size", type=int, default=5000, help="messages in the world")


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
    up.add_argument("--model", help="default: KASTELLAN_LLM_LOCAL_MODEL from the settings")
    up.add_argument("--bin-src", type=Path, default=lifecycle.REPO / "target" / "release",
                    help="directory of the built programs; default: %(default)s")
    mode = up.add_mutually_exclusive_group()
    mode.add_argument("--stop-live", dest="live_mode", action="store_const", const="stop-live",
                      help="stop the live core until `kbench down`")
    mode.add_argument("--beside-live", dest="live_mode", action="store_const", const="beside-live",
                      help="leave the live core running")
    up.set_defaults(handler=_up)
    commands["down"].set_defaults(handler=_down)
    commands["status"].set_defaults(handler=_status)
    return parser


def main(argv=None) -> int:
    args = build_parser().parse_args(argv)
    try:
        return args.handler(args)
    except (instance.IsolationError, lifecycle.Refused, instance.SettingsError) as refused:
        _complain("kbench {}: {}".format(args.command, refused))
        return 2
    except lifecycle.UpError as failed:
        _complain("kbench up: failed at {}".format(failed))
        return 1
    except KeyboardInterrupt:
        _complain("kbench {}: interrupted".format(args.command))
        return 130
    except Exception:
        # Printed here rather than by Python, which would print it after the line below.
        _complain(traceback.format_exc().rstrip())
        return 1
    finally:
        if args.command in ("up", "down"):
            left = lifecycle.leftover(instance.paths(os.environ))
            if left:
                _complain(left)


if __name__ == "__main__":
    sys.exit(main())
