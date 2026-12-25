"""Command-line entry point: `kbench <command>`."""
from __future__ import annotations

import argparse
import getpass
import json
import os
import socket
import subprocess
import sys
import time
import traceback
from datetime import date, datetime, timezone
from pathlib import Path

from kbench import (GENERATOR_VERSION, asking, bench, campaign, compare, facts, guard, instance, lifecycle, precheck,
                    realism, report, runner, tap, webserver, world)

COMMANDS = ("generate", "precheck", "fixtures", "up", "run", "score", "compare", "down", "status", "bench",
            "realism", "serve-web")


def _generate(args: argparse.Namespace) -> int:
    # The one place the clock is read for a world: the rest of the generator is given the date.
    anchor = args.anchor or datetime.now(timezone.utc).date()
    out = args.out
    if out is None:
        p = instance.paths(os.environ)
        instance.assert_isolated(p, os.environ)
        instance.private_home(p)
        out = p.worlds / world.key_name(args.seed, anchor, args.mail_size)
    try:
        manifest = world.generate(args.seed, anchor, out, args.mail_size)
    except facts.CannotBuild as refused:
        print("kbench generate: {}".format(refused), file=sys.stderr)
        return 2
    print(out / "manifest.json")
    for box in world.BOXES:
        print("{}: {} messages".format(box, manifest["messages"][box]))
    print("web: {} pages".format(manifest["pages"]))
    print("memory: {} lines".format(manifest["memory_lines"]))
    problems = world.verify(out)
    for problem in problems:
        print("kbench generate: " + problem, file=sys.stderr)
    return 1 if problems else 0


def _say(line: str) -> None:
    # Flushed: a first `up` takes minutes, and is often watched through a pipe or a log.
    print(line, flush=True)


def _complain(line: str) -> None:
    guard.quiet(lambda text: print(text, file=sys.stderr, flush=True))(line)


def _layout():
    """The benchmark home's layout; None if the environment names no home, so that there is nothing to look at."""
    try:
        return instance.paths(os.environ)
    except instance.IsolationError:
        return None


def _up(args: argparse.Namespace) -> int:
    p = instance.paths(os.environ)
    anchor = args.anchor or datetime.now(timezone.utc).date()
    world_dir = p.worlds / world.key_name(args.seed, anchor, args.mail_size)
    if not world_dir.is_dir():
        have = sorted(d.name for d in p.worlds.glob("s{}-*".format(args.seed)))
        raise lifecycle.Refused("there is no world {}; `kbench generate` makes one. Worlds with this seed: "
                               "{}".format(world_dir, ", ".join(have) or "none"))
    found = lifecycle.up(p, world_dir, p.home / "settings.env", args.model, args.bin_src, args.live_mode,
                        subprocess.run, say=_say, use_tap=args.tap)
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
    if args.into is not None:
        run_dir = args.into  # `bench` named the run of a campaign's world, new or to go on with
    elif args.resume:
        run_dir = runner.resumable(runs, found["world_key"], args.size, args.split, args.skill)
    else:
        seed = json.loads((world_dir / "manifest.json").read_text(encoding="utf-8"))["seed"]
        run_dir = runner.new_run_dir(runs, args.size, seed)
    guard.quiet(_say)(str(run_dir))
    args.run_dir = run_dir
    return runner.run(p, world_dir, run_dir, args.size, args.split, args.resume, skills=args.skill,
                      purpose=args.purpose, alike=args.alike, say=_say)


def _score(args: argparse.Namespace) -> int:
    run_dir = args.run_dir
    if run_dir is None:
        found = runner.run_dirs(instance.runs_dir(os.environ))
        if not found:
            raise report.NoRun("there is no run in {}".format(instance.runs_dir(os.environ)))
        # The newest run of a campaign stands for the campaign, which is what was asked last.
        run_dir = campaign.naming(instance.runs_dir(os.environ), found[-1].name) or found[-1]
    # A campaign's directory holds the runs of several worlds by name, and is reported as one.
    kind = campaign if campaign.is_one(run_dir) else report
    made, reasons = kind.report(run_dir)
    kind.save(run_dir, made)
    say = guard.quiet(_say)  # the report is on disk by now
    say(kind.markdown(made))
    say(str(run_dir / "report.md"))
    for reason in reasons:
        _complain("kbench score: not valid: " + reason)
    return 1 if reasons else 0


def _compare(args: argparse.Namespace) -> int:
    guard.quiet(_say)(compare.markdown(compare.compare(compare.load(args.first), compare.load(args.second))))
    return 0


def _realism(args: argparse.Namespace) -> int:
    """Ask the live agent the operator's own questions. The one command that reaches it; see `realism`."""
    p = instance.paths(os.environ)
    asked_for = realism.questions(args.questions or p.home / "realism.txt")
    out = instance.runs_dir(os.environ) / time.strftime("realism-%Y%m%dT%H%M%S", time.gmtime())
    code = realism.run(p, asked_for, out, say=_say)
    guard.quiet(_say)(str(out / realism.ANSWERS))
    return code


def _precheck(args: argparse.Namespace) -> int:
    p = instance.paths(os.environ)
    path = p.home / "settings.env"
    # Needed for more than the two options, but where there is none the router's defaults hold.
    settings = {} if args.url and args.model and not path.exists() else instance.read_settings(path)
    url = args.url or settings.get("KASTELLAN_LLM_LOCAL_URL")
    model = args.model or settings.get("KASTELLAN_LLM_LOCAL_MODEL")
    if not url or not model:
        raise instance.SettingsError("the pre-check needs KASTELLAN_LLM_LOCAL_URL and KASTELLAN_LLM_LOCAL_MODEL "
                                     "in the settings, or --url and --model")
    if "@" in url:  # not quoted: what is before the @ is a credential
        raise instance.SettingsError("the pre-check cannot use a model address that holds a credential")
    try:
        tap.origin(url)
    except ValueError as error:
        raise instance.SettingsError("the pre-check cannot use this address: {}".format(error)) from None
    for name, prompt in precheck.stale(precheck.FIXTURES, precheck.PROMPTS):
        _complain("[WARN] {}: made with another version of prompts/{}; it still runs".format(name, prompt))

    def done(name: str, problems: list, seconds: float, note: str) -> None:
        verdict = "PROBLEM: " + "; ".join(problems) if problems else "ok " + note if note else "ok"
        _say("{}: {}, {:.0f} s".format(name, verdict, seconds))

    results = precheck.run(url, model, precheck.FIXTURES, settings, post=precheck.http_post, done=done)
    args.precheck_busy = precheck.busy(results)  # for `bench`, which then tries again later
    if not results:
        _complain("kbench {}: there is no fixture in {}".format(args.command, precheck.FIXTURES))
    return 0 if results and not any(problems for _, problems in results) else 1


def _fixtures(args: argparse.Namespace) -> int:
    names = (os.environ.get("USER"), getpass.getuser(), socket.gethostname().split(".")[0])
    written, counts = precheck.make_fixtures(args.source, args.out, instance.paths(os.environ).prompts, names)
    print("exchanges: {planner} planner, {sorter} sorter, {neither} neither".format(**counts))
    for line in precheck.left_out(counts):
        print(line)
    for path, size in written:
        print("{}: {} bytes".format(path, size))
    for kind in ("planner", "sorter"):
        if not counts[kind]:
            _complain("kbench fixtures: the capture holds no {} request".format(kind))
    return 0


def _bench(args: argparse.Namespace) -> int:
    return bench.bench(args, _precheck, _generate, _up, _run, _score, _say, _complain)


def _status(args: argparse.Namespace) -> int:
    print("\n".join(lifecycle.status(instance.paths(os.environ), subprocess.run)))
    return 0


def _serve_web(args: argparse.Namespace) -> int:
    """Serve a world's web until stopped. `up` starts this; by hand it is for looking at a world."""
    if not 1 <= args.port <= 65535:  # 0 would serve on some port and say `:0`; the socket's own error is a traceback
        raise lifecycle.Refused("--port {} is not a port from 1 to 65535".format(args.port))
    problems = world.verify(args.world)
    if problems:
        raise lifecycle.Refused("{} is not a sound world: {}".format(args.world, " ".join(problems)))
    try:
        webserver.serve(args.world, args.port)
    except OSError as error:
        raise lifecycle.Refused("the web server cannot listen on [{}]:{}: {}".format(
            webserver.HOST, args.port, error)) from None
    return 0


def _world_options(parser: argparse.ArgumentParser, several: bool = False) -> None:
    """Which world. `several` is for `bench`: it takes more than one seed, or none with `--campaign`, and so
    has no default that would hide whether an option was given (`bench` fills them in)."""
    if several:
        parser.add_argument("--seed", type=int, action="append",
                            help="given more than once: the worlds are asked one after the other and reported "
                                 "as one campaign")
    else:
        parser.add_argument("--seed", type=int, required=True)
    parser.add_argument("--anchor", type=date.fromisoformat, help="YYYY-MM-DD; default: today in UTC")
    parser.add_argument("--mail-size", type=int, default=None if several else world.MAIL_SIZE,
                        help="messages in the world; default: {}".format(world.MAIL_SIZE))


def _instance_options(parser: argparse.ArgumentParser, mode_required: bool) -> None:
    parser.add_argument("--model", help="default: KASTELLAN_LLM_LOCAL_MODEL from the settings")
    parser.add_argument("--bin-src", type=Path, default=lifecycle.REPO / "target" / "release",
                        help="directory of the built programs; default: %(default)s")
    mode = parser.add_mutually_exclusive_group(required=mode_required)
    mode.add_argument("--stop-live", dest="live_mode", action="store_const", const="stop-live",
                      help="stop the live core until `kbench down`")
    mode.add_argument("--beside-live", dest="live_mode", action="store_const", const="beside-live",
                      help="leave the live core running")


def _question_options(parser: argparse.ArgumentParser, several: bool = False) -> None:
    """Which questions a run asks, and what it is for. `several`: as in `_world_options`."""
    # One world cannot be the full size, so `run` does not offer it.
    sizes = sorted(size for size in runner.SIZES if several or size != "full")
    parser.add_argument("--size", choices=sizes, required=not several,
                        help="full: every question, in two worlds or more" if several else None)
    parser.add_argument("--split", choices=runner.SPLITS, default=None if several else "dev",
                        help="dev: the questions to tune by; test: those that confirm a change, on a seed that "
                             "was not tuned on; default: dev")
    parser.add_argument("--skill", action="append", choices=runner.SKILLS,
                        help="ask only about this skill; may be given more than once. Default: every skill")
    parser.add_argument("--purpose", metavar="TEXT",
                        help="what the run is for, in one line. Needed for a seed that is no development seed: "
                             "the run spends it and leaves a line in the seed ledger")


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(prog="kbench", description="Kastellan benchmark over a generated world.")
    parser.add_argument(
        "--version", action="version", version="kbench generator {}".format(GENERATOR_VERSION)
    )
    sub = parser.add_subparsers(dest="command", metavar="command")
    sub.required = True
    commands = {}
    for name in COMMANDS:
        commands[name] = sub.add_parser(name)

    generate = commands["generate"]
    _world_options(generate)
    generate.add_argument("--out", type=Path, help="default: <benchmark home>/worlds/<world name>")
    generate.set_defaults(handler=_generate)

    up = commands["up"]
    _world_options(up)
    _instance_options(up, mode_required=False)
    up.add_argument("--tap", action="store_true",
                    help="record the model's exchanges in <benchmark home>/tap; adds to their time")
    up.set_defaults(handler=_up)

    checked = commands["precheck"]
    checked.add_argument("--model", help="default: KASTELLAN_LLM_LOCAL_MODEL from the settings")
    checked.add_argument("--url", help="default: KASTELLAN_LLM_LOCAL_URL from the settings")
    checked.set_defaults(handler=_precheck)

    fixtures = commands["fixtures"]
    fixtures.add_argument("--from", dest="source", type=Path, required=True, help="what `up --tap` recorded")
    fixtures.add_argument("--out", type=Path, required=True)
    fixtures.set_defaults(handler=_fixtures)

    commands["down"].set_defaults(handler=_down)
    commands["status"].set_defaults(handler=_status)

    run = commands["run"]
    _question_options(run)
    run.add_argument("--resume", action="store_true",
                     help="go on with the newest run of the same world, size and split; the skills must be "
                          "the same too")
    run.set_defaults(handler=_run, into=None, alike=None)

    scored = commands["score"]
    scored.add_argument("run_dir", type=Path, nargs="?", metavar="RUN_DIR", help="default: the newest run")
    scored.set_defaults(handler=_score)

    compared = commands["compare"]
    for name in ("first", "second"):
        compared.add_argument(name, type=Path, metavar="DIR", help="a run or a campaign that `kbench score` reported")
    compared.set_defaults(handler=_compare)

    real = commands["realism"]
    real.add_argument("--questions", type=Path, metavar="FILE",
                      help="one question a line, readable by you alone; default: realism.txt in the benchmark home")
    real.set_defaults(handler=_realism)

    served = commands["serve-web"]
    served.add_argument("--world", type=Path, required=True, metavar="DIR", help="a generated world")
    served.add_argument("--port", type=int, default=webserver.DEFAULT_PORT,
                        help="on the IPv6 loopback address; default: %(default)s")
    served.set_defaults(handler=_serve_web)

    whole = commands["bench"]
    _world_options(whole, several=True)
    _instance_options(whole, mode_required=True)
    _question_options(whole, several=True)
    whole.add_argument("--hours", type=float, metavar="H",
                       help="of several worlds, start no world that would end after this many hours; "
                            "default: {:g} for the size full, no limit otherwise".format(bench.FULL_HOURS))
    whole.add_argument("--campaign", type=Path, metavar="DIR",
                       help="go on with the campaign in this directory: its whole runs are skipped, a broken "
                            "one is resumed, the rest are asked. Not with the options that say what is asked")
    whole.add_argument("--no-precheck", action="store_true", help="do not check the model first")
    whole.set_defaults(handler=_bench, out=None, resume=False, into=None, alike=None, url=None, tap=False)
    return parser


def main(argv=None) -> int:
    args = build_parser().parse_args(argv)
    try:
        return args.handler(args)
    except (instance.IsolationError, lifecycle.Refused, instance.SettingsError,
            report.NoRun) as refused:
        _complain("kbench {}: {}".format(args.command, refused))
        return 2
    except lifecycle.UpError as failed:
        _complain("kbench {}: failed at {}".format(args.command, failed))
        return 1
    except (asking.RunError, precheck.FixtureError) as failed:
        _complain("kbench {}: {}".format(args.command, failed))
        return 1
    except KeyboardInterrupt:
        # A signal that comes as `up` ends is raised after it: too late to undo anything.
        still_up = args.command == "up" and _layout() is not None and lifecycle.is_up(_layout())
        _complain("kbench {}: interrupted{}".format(
            args.command, ", but the instance is up; `kbench down` stops it" if still_up else ""))
        return 130
    except Exception:
        # Printed here rather than by Python, which would print it after the line below.
        _complain(traceback.format_exc().rstrip())
        return 1
    finally:
        if args.command in ("up", "down", "bench"):
            left = _layout() and lifecycle.leftover(_layout())
            if left:
                _complain(left)


if __name__ == "__main__":
    sys.exit(main())
