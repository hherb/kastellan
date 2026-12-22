"""Starting the benchmark instance, stopping it, and saying what runs."""
from __future__ import annotations

import json
import os
import re
import shutil
import time
from pathlib import Path
from typing import Mapping, Optional

from . import instance, live, localmail, pg, world
from .procs import StopError, launch, replace_file, running, stop_pid

REPO = Path(__file__).resolve().parents[3]
INSTANCE_FILE = "instance.json"
# Stopped in this order: the daemon uses the mail server, and both use Postgres.
_PROCESSES = ("daemon", "serve")
_SECRET_KEY = re.compile(r"KEY|TOKEN|SECRET|PASS|AUTH|CREDENTIAL")
_DAEMON_WAIT_S = 60


class Refused(Exception):
    """`up` will not start; nothing was changed."""


class UpError(Exception):
    """`up` failed part-way, and what it had started was stopped."""


def shown_settings(settings: Mapping[str, str]) -> dict:
    """The settings as they may be printed or kept: no credential, no URL that may carry one."""
    def hidden(key: str, value: str) -> bool:
        return bool(_SECRET_KEY.search(key)) or ("://" in value and bool(re.search(r"[@?#]", value)))

    return {key: "[hidden]" if hidden(key, value) else value for key, value in settings.items()}


def rotate_state(p: instance.Paths, stamp: str) -> Optional[Path]:
    """Move the last daemon's state and artifacts to `<home>/old/<stamp>` and make empty ones.

    The daemon's database starts empty at every `up`, so its audit and task ids restart at 1;
    rows with higher ids left in the mirror would pass for new ones.
    """
    old = p.home / "old" / stamp
    moved = False
    for path in (p.state, p.artifacts):
        if path.exists():
            old.mkdir(parents=True, exist_ok=True)
            os.rename(str(path), str(old / path.name))
            moved = True
        path.mkdir(parents=True)
        path.chmod(0o700)
    return old if moved else None


def registry_tools(state: Path) -> Optional[list]:
    """The tools the daemon registered, from its audit mirror; None if it has not said yet."""
    found = None
    for log in sorted(state.glob("audit-*.jsonl")):
        for line in log.read_text(encoding="utf-8", errors="replace").splitlines():
            try:
                row = json.loads(line)
            except ValueError:
                continue  # still being written
            if row.get("action") == "registry.loaded":
                found = [tool["name"] for tool in row["payload"]["tools"]]
    return found


def _live_active(run, env: Mapping[str, str]) -> Optional[bool]:
    """Whether the operator's live core runs; None where that cannot be told."""
    try:
        return live.state(run, instance.live_config_dir(env))["active"]
    except (OSError, live.LiveError):
        return None


def _start_daemon(p: instance.Paths, env: dict, say) -> int:
    """Start the daemon and wait until it has registered its tools, `mail` among them."""
    log = p.logs / "daemon.log"
    offset = log.stat().st_size if log.exists() else 0
    child = launch(p, "daemon", [str(p.bin / "kastellan")], env, log)

    def misconfigured() -> list:
        with open(str(log), "rb") as handle:
            handle.seek(offset)
            text = handle.read().decode("utf-8", "replace")
        return [line for line in text.splitlines() if "worker misconfigured" in line]

    deadline = time.monotonic() + _DAEMON_WAIT_S
    tools = None
    while tools is None:
        if child.poll() is not None:
            raise RuntimeError("the daemon ended with status {}; see {}".format(child.returncode, log))
        if time.monotonic() >= deadline:
            raise RuntimeError("the daemon did not register its tools within {} seconds; see {}".format(
                _DAEMON_WAIT_S, log))
        time.sleep(0.1)
        tools = registry_tools(p.state)
    if misconfigured():
        raise RuntimeError("\n".join(["a worker is misconfigured:"] + misconfigured()))
    if "mail" not in tools:
        raise RuntimeError("the daemon did not register the mail tool, only: " + ", ".join(tools))
    say("daemon ready; tools: " + ", ".join(tools))
    return child.pid


def _check_up(p: instance.Paths, world_dir: Path, settings_path: Path, bin_src: Path, live_mode: Optional[str],
              run, env: Mapping[str, str]) -> tuple:
    """Everything `up` can refuse before it changes anything: (settings, whether live is active)."""
    instance.assert_isolated(p, env)
    for name in _PROCESSES:
        pid = running(p, name)
        if pid is not None:
            raise Refused("{} already runs (pid {}); run `kbench down` first".format(name, pid))
    if not settings_path.is_file():
        raise Refused("{} is missing. It holds KEY=value lines; the keys allowed are KASTELLAN_LLM_* and "
                      "KASTELLAN_PLANNER_MODE.".format(settings_path))
    settings = instance.read_settings(settings_path)
    problems = world.verify(world_dir)
    if problems:
        raise Refused("the world {} is not sound: {}".format(world_dir, " ".join(problems)))
    if not bin_src.is_dir():
        raise Refused("{} does not exist; run `bash scripts/build-release.sh`".format(bin_src))
    if not localmail.program(env).is_file():
        raise Refused("{} does not exist; set KBENCH_LOCALMAIL_BIN".format(localmail.program(env)))
    localmail.port(env)
    active = _live_active(run, env)
    if active is not False and live_mode is None:
        raise Refused("the live core {}; choose --stop-live or --beside-live".format(
            "is running" if active else "may be running"))
    return settings, active


def up(p: instance.Paths, world_dir: Path, settings_path: Path, model: Optional[str], bin_src: Path,
       live_mode: Optional[str], run, *, env: Mapping[str, str] = os.environ, say=print) -> dict:
    """Bring up the instance with a world's mailbox; returns what `<run>/instance.json` then holds.

    `live_mode` is "stop-live", "beside-live" or None.
    """
    settings, active = _check_up(p, world_dir, settings_path, bin_src, live_mode, run, env)
    step = "the live core"

    def begin(name: str) -> None:
        nonlocal step
        step = name
        say("== " + name)

    try:
        if active is not False and live_mode == "stop-live":
            begin("stopping the live core")
            live.stop(p, run, instance.live_config_dir(env))
        begin("binaries, prompts and seeds")
        digests = instance.copy_binaries(bin_src, p.bin)
        for source, target in ((REPO / "prompts", p.prompts), (REPO / "seeds", p.seeds)):
            if target.exists():
                shutil.rmtree(str(target))
            shutil.copytree(str(source), str(target))
        for made in (p.logs, p.run, p.lm):
            made.mkdir(parents=True, exist_ok=True)

        begin("Postgres")
        server = instance.cluster(p, run, env)
        if not server.running():
            server.init(p.bin / "kastellan-db-init")
        server.start(p.logs / "postgres.log")
        # The daemon creates its database at boot: no memory and no tasks from earlier runs.
        server.drop("kastellan")
        server.set_marker(world_dir.name)

        begin("mail server")
        mail = localmail.setup(p, world_dir, run, env, cluster=server, say=say)

        begin("daemon")
        old = rotate_state(p, time.strftime("%Y%m%dT%H%M%S", time.gmtime()))
        if old:
            say("the last daemon's state and artifacts are now in {}".format(old))
        daemon = _start_daemon(p, instance.daemon_env(p, settings, mail, env, model), say)

        begin("instance file")
        found = {
            "world_key": world_dir.name, "world_dir": str(world_dir),
            "model": model or settings.get("KASTELLAN_LLM_LOCAL_MODEL"),
            "live_mode": live_mode, "live_was_active": active, "mail_url": mail.url,
            "settings": shown_settings(settings), "binaries_sha256": digests,
            "pids": {"daemon": daemon, "serve": running(p, "serve")},
            "logs": {name: str(p.logs / (name + ".log")) for name in ("daemon", "localmail", "postgres")},
            "started": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        }
        replace_file(p.run / INSTANCE_FILE, (json.dumps(found, indent=1) + "\n").encode("utf-8"), 0o600)
        return found
    except BaseException as error:
        # An interrupt too: nothing may be left running that the operator was not told of.
        say("failed at: {}; stopping what was started".format(step))
        problems = down(p, run, env=env, say=say)
        if not isinstance(error, Exception):
            raise
        raise UpError("\n".join(["{}: {}".format(step, error)] + problems)) from error


def down(p: instance.Paths, run, *, env: Mapping[str, str] = os.environ, say=print) -> list:
    """Stop whatever of the instance runs and put the live core back; returns the problems."""
    instance.assert_isolated(p, env)
    problems = []

    def attempt(name: str, action) -> None:
        # Each is tried whatever became of the others.
        try:
            say("{}: {}".format(name, action()))
        except (OSError, StopError, pg.PgError, live.LiveError) as error:
            problems.append("{}: {}".format(name, error))

    def restore() -> str:
        if not (p.run / live.RECORD).exists():
            return "was not stopped by kbench; left alone"
        found = live.restore(p, run, instance.live_config_dir(env))
        problems.extend("live core: " + problem for problem in found)
        return "not restored cleanly" if found else "restored"

    for name in _PROCESSES:
        attempt(name, lambda name=name: stop_pid(p, name))
    attempt("Postgres", lambda: "stopped" if instance.cluster(p, run, env).stop() else "not running")
    attempt("live core", restore)
    if running(p, "daemon") is None and (p.run / INSTANCE_FILE).exists():
        (p.run / INSTANCE_FILE).unlink()
    return problems


def status(p: instance.Paths, run, *, env: Mapping[str, str] = os.environ) -> list:
    """What runs, line by line. Changes nothing."""
    instance.assert_isolated(p, env)
    lines = []
    for name in _PROCESSES:
        pid = running(p, name)
        lines.append("{}: {}".format(name, "not running" if pid is None else "running, pid {}".format(pid)))
    server = instance.cluster(p, run, env)
    lines.append("Postgres: {}".format("running" if server.running() else "not running"))
    lines.append("world: {}".format(server.marker() or "none"))
    active = _live_active(run, env)
    lines.append("live core: {}".format({True: "active", False: "not active", None: "cannot tell"}[active]))
    if (p.run / live.RECORD).exists():
        lines.append("live core: stopped by kbench; `kbench down` restores it")
    return lines
