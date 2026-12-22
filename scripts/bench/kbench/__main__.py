"""Command-line entry point: `kbench <command>`."""
from __future__ import annotations

import argparse
import os
import sys
from datetime import date, datetime, timezone
from pathlib import Path

from kbench import GENERATOR_VERSION, world

COMMANDS = ("generate", "precheck", "up", "run", "score", "down", "status", "bench")


def _not_built(args: argparse.Namespace) -> int:
    print("kbench {}: not built yet".format(args.command), file=sys.stderr)
    return 2


def _home() -> Path:
    """The benchmark home: the only place the tool writes unless told otherwise."""
    home = os.environ.get("KBENCH_HOME")
    return Path(home) if home else Path(os.environ["HOME"]) / ".local" / "share" / "kastellan-bench"


def _generate(args: argparse.Namespace) -> int:
    # The one place the clock is read for a world: the rest of the generator is given the date.
    anchor = args.anchor or datetime.now(timezone.utc).date()
    out = args.out or _home() / "worlds" / world.key_name(args.seed, anchor, args.mail_size)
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
    generate.add_argument("--seed", type=int, required=True)
    generate.add_argument("--anchor", type=date.fromisoformat, help="YYYY-MM-DD; default: today in UTC")
    generate.add_argument("--mail-size", type=int, default=5000, help="messages in the world")
    generate.add_argument("--out", type=Path, help="default: <benchmark home>/worlds/<world name>")
    generate.set_defaults(handler=_generate)
    return parser


def main(argv=None) -> int:
    args = build_parser().parse_args(argv)
    return args.handler(args)


if __name__ == "__main__":
    sys.exit(main())
