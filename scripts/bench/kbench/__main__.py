"""Command-line entry point: `kbench <command>`."""
from __future__ import annotations

import argparse
import sys

from kbench import GENERATOR_VERSION

COMMANDS = ("generate", "precheck", "up", "run", "score", "down", "status", "bench")


def _not_built(args: argparse.Namespace) -> int:
    print("kbench {}: not built yet".format(args.command), file=sys.stderr)
    return 2


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(prog="kbench", description="Kastellan mail-world benchmark.")
    parser.add_argument(
        "--version", action="version", version="kbench generator {}".format(GENERATOR_VERSION)
    )
    sub = parser.add_subparsers(dest="command", metavar="command")
    sub.required = True
    for name in COMMANDS:
        # Each task replaces its command's handler with the real one.
        sub.add_parser(name).set_defaults(handler=_not_built)
    return parser


def main(argv=None) -> int:
    args = build_parser().parse_args(argv)
    return args.handler(args)


if __name__ == "__main__":
    sys.exit(main())
