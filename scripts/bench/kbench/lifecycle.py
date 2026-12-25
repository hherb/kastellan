"""Starting the benchmark instance, stopping it, and saying what runs.

What tells that the daemon is ready follows `core/src/scheduler/audit.rs` (the row that lists its tools),
`core/src/registry_build.rs` (the log line of a worker left out) and, for the names of the tools it must
have, `mail.rs`, `web_fetch.rs`, `web_search.rs`, `web_research.rs` and `python_exec.rs` in
`core/src/workers/`; the servers
it needs are named by `llm-router/src/config.rs`. `tests/test_mirrors.py` pins them.
"""
from __future__ import annotations

import http.client
import json
import os
import re
import shutil
import time
from contextlib import contextmanager
from pathlib import Path
from typing import Mapping, Optional
from urllib.parse import urlsplit

from . import guard, instance, live, localmail, pg, tap, webserver, world
from .procs import launch, replace_file, running, stop_pid

REPO = Path(__file__).resolve().parents[3]
INSTANCE_FILE = "instance.json"
# Stopped in this order: the daemon uses the tap, the web server and the mail server; it and the mail
# server use Postgres.
_PROCESSES = ("daemon", "tap", "web", "serve")
# The tools a world's questions are asked through. A daemon without one of them is not ready: it would
# answer the questions of that skill without ever looking.
_TOOLS = ("mail", "web-fetch", "web-search", "web-research", "python-exec")
_SECRET_KEY = re.compile(r"KEY|TOKEN|SECRET|PASS|AUTH|CREDENTIAL")
_DAEMON_WAIT_S = 60
_LOCK = "kbench.lock"
_ANSWER_S = 5
# The servers the daemon cannot do its work without, by the setting that names them.
_SERVERS = ("KASTELLAN_LLM_LOCAL_URL", "KASTELLAN_LLM_GUARD_URL")


class Refused(Exception):
    """`up` will not start; nothing was changed."""


class UpError(Exception):
    """`up` failed part-way, and what it had started was stopped."""


def shown_settings(settings: Mapping[str, str]) -> dict:
    """The settings as they may be printed or kept: no credential, no URL that may carry one."""
    def hidden(key: str, value: str) -> bool:
        return bool(_SECRET_KEY.search(key)) or ("://" in value and bool(re.search(r"[@?#]", value)))

    return {key: "[hidden]" if hidden(key, value) else value for key, value in settings.items()}


def _set_aside(p: instance.Paths, path: Path, stamp: str) -> bool:
    """Move a directory of the last run to `<home>/old/<stamp>`; False if there is none."""
    if not path.exists():
        return False
    old = p.home / "old" / stamp
    old.mkdir(parents=True, exist_ok=True)
    os.rename(str(path), str(old / path.name))
    return True


def rotate_state(p: instance.Paths, stamp: str) -> Optional[Path]:
    """Move the last daemon's state and artifacts to `<home>/old/<stamp>` and make empty ones.

    The daemon's database starts empty at every `up`, so its audit and task ids restart at 1;
    rows with higher ids left in the mirror would pass for new ones.
    """
    moved = False
    for path in (p.state, p.artifacts):
        moved = _set_aside(p, path, stamp) or moved
        path.mkdir(parents=True)
        path.chmod(0o700)
    return p.home / "old" / stamp if moved else None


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


def answers(url: str, timeout: float = _ANSWER_S) -> bool:
    """Whether an HTTP server is at this address. Any status will do: it is there."""
    parts = urlsplit(url)
    kind = http.client.HTTPSConnection if parts.scheme == "https" else http.client.HTTPConnection
    connection = kind(parts.hostname, parts.port, timeout=timeout)
    try:
        connection.request("GET", parts.path or "/", headers={"Connection": "close"})
        connection.getresponse()
    except (OSError, http.client.HTTPException):
        return False
    finally:
        connection.close()
    return True


def _check_servers(settings: Mapping[str, str]) -> None:
    for key in _SERVERS:
        if not settings.get(key):
            continue
        try:
            shown = tap.origin(settings[key])  # without a credential
        except ValueError as error:
            raise Refused("{}: {}".format(key, error)) from None
        if not answers(settings[key]):
            raise Refused("{}: the server at {} does not answer within {} seconds; kbench does not start "
                          "it".format(key, shown, _ANSWER_S))


def _check_live(live_mode: Optional[str], run, env: Mapping[str, str], say) -> Optional[bool]:
    """Whether the live core runs, as `_live_active`, once the mode chosen is one that can work."""
    home = Path(env["HOME"])
    active, processes = _live_active(run), live.daemons(home)
    if processes is None:
        say("a live daemon that no unit runs cannot be looked for on this system")
    if live_mode == "stop-live":
        try:
            if not live.loaded(run):
                raise Refused("there is no {} to stop".format(live.UNIT))
            others = live.outside_unit(run, home)
        except (OSError, live.LiveError) as error:
            raise Refused("--stop-live needs the systemd user manager: {}".format(error)) from None
        if others:
            raise Refused("a live daemon (pid {}) is not run by {}, so --stop-live cannot stop it".format(
                ", ".join(map(str, sorted(others))), live.UNIT))
    if processes and active is False:
        active = True
    if active is not False and live_mode is None:
        raise Refused("the live core {}; choose --stop-live or --beside-live".format(
            "is running" if active else "may be running"))
    return active


def _live_active(run) -> Optional[bool]:
    """Whether the operator's live core runs; None where that cannot be told."""
    try:
        return live.active(run)
    except (OSError, live.LiveError):
        return None


def missing_tools(tools: list) -> list:
    """Which of the tools the questions need the daemon did not register."""
    return [name for name in _TOOLS if name not in tools]


def _start_daemon(p: instance.Paths, env: dict, say) -> int:
    """Start the daemon and wait until it has registered its tools, every one of `_TOOLS` among them."""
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
    if missing_tools(tools):
        raise RuntimeError("the daemon did not register {}; it has only: {}".format(
            ", ".join(missing_tools(tools)), ", ".join(tools) or "no tool"))
    say("daemon ready; tools: " + ", ".join(tools))
    return child.pid


@contextmanager
def alone(p: instance.Paths):
    """Hold the lock that keeps two `up` or `down` from working on one home at once. `realism` holds it
    too while it asks the live agent, so that no instance comes up beside its questions."""
    try:
        instance.private_home(p)
        handle = guard.take_lock(p.run / _LOCK)
    except BlockingIOError:
        raise Refused("another kbench up, down or realism is running") from None
    try:
        yield
    finally:
        os.close(handle)


def is_up(p: instance.Paths) -> bool:
    """Whether an `up` came to its end and its daemon runs."""
    return (p.run / INSTANCE_FILE).exists() and running(p, "daemon") is not None


def _check_up(p: instance.Paths, world_dir: Path, settings_path: Path, bin_src: Path, live_mode: Optional[str],
              run, env: Mapping[str, str], say) -> tuple:
    """Everything `up` can refuse before it changes anything: (settings, whether live is active)."""
    if (p.run / live.RECORD).exists():
        raise Refused("the live core was stopped by an earlier `up`; run `kbench down` first")
    for name in _PROCESSES:
        pid = running(p, name)
        if pid is not None:
            raise Refused("{} already runs (pid {}); run `kbench down` first".format(name, pid))
    if not env.get("USER"):
        # `db/src/conn.rs` reads the role's name there, and so do `pg.Cluster.init` and `localmail.setup`.
        raise Refused("USER is not set; the daemon and its database take the name of their role from it")
    if not settings_path.is_file():
        raise Refused("{} is missing. It holds KEY=value lines; the keys allowed are KASTELLAN_LLM_* and "
                      "KASTELLAN_PLANNER_MODE.".format(settings_path))
    settings = instance.read_settings(settings_path)
    problems = world.verify(world_dir)
    if problems:
        raise Refused("the world {} is not sound: {}".format(world_dir, " ".join(problems)))
    if not localmail.program(env).is_file():
        raise Refused("{} does not exist; set KBENCH_LOCALMAIL_BIN".format(localmail.program(env)))
    if instance.python_interpreter() is None:
        # The daemon would start without its Python tool, and only then would `up` find it lacking.
        raise Refused("this host has no Python interpreter where the daemon looks for one ({}), so its "
                      "Python tool could not be registered".format(", ".join(instance.python_candidates())))
    try:
        instance.built_binaries(bin_src)
        pg_bin = instance.pg_bin_dir(env, run=run)
        localmail.fastembed_source(p, env)
        localmail.wait_port_free(localmail.port(env))
        web_problem = webserver.check_port(instance.web_port(env))
    except (OSError, localmail.MailError, instance.SettingsError) as error:
        raise Refused(str(error)) from None
    if web_problem:
        raise Refused(web_problem)
    lacking = pg.missing_programs(pg_bin)
    if lacking:
        raise Refused("{} lacks {}; set KBENCH_PG_BIN".format(pg_bin, ", ".join(lacking)))
    return settings, _check_live(live_mode, run, env, say)


def up(p: instance.Paths, world_dir: Path, settings_path: Path, model: Optional[str], bin_src: Path,
       live_mode: Optional[str], run, *, env: Mapping[str, str] = os.environ, say=print,
       use_tap: bool = False) -> dict:
    """Bring up the instance with a world's mailbox and web; returns what `<run>/instance.json` then holds.

    `live_mode` is "stop-live", "beside-live" or None. With `use_tap` the daemon reaches its model
    through a recording proxy.
    """
    instance.assert_isolated(p, env)
    instance.assert_not_source(p, REPO)
    with guard.interrupts(), alone(p):
        settings, active = _check_up(p, world_dir, settings_path, bin_src, live_mode, run, env, say)
        if use_tap:
            try:
                tap.origin(settings.get("KASTELLAN_LLM_LOCAL_URL", ""))
            except ValueError as error:
                raise Refused("--tap needs KASTELLAN_LLM_LOCAL_URL in {}: {}".format(
                    settings_path, error)) from None
        _check_servers(settings)
        return _bring_up(p, world_dir, settings, model, bin_src, live_mode, active, run, env, say, use_tap)


def _bring_up(p: instance.Paths, world_dir: Path, settings: dict, model: Optional[str], bin_src: Path,
              live_mode: Optional[str], active: Optional[bool], run, env: Mapping[str, str], say,
              use_tap: bool) -> dict:
    """The steps that change something. If one fails, or is interrupted, all is undone."""
    step = "the live core"

    def begin(name: str) -> None:
        nonlocal step
        step = name
        say("== " + name)

    try:
        if active is not False and live_mode == "stop-live":
            begin("stopping the live core")
            try:
                live.stop(p, run, instance.live_config_dir(env))
            except live.NotArmed as error:
                raise Refused(str(error)) from None
        begin("binaries, prompts and seeds")
        digests = instance.copy_binaries(bin_src, p.bin)
        for source, target in ((REPO / "prompts", p.prompts), (REPO / "seeds", p.seeds)):
            if target.exists():
                shutil.rmtree(str(target))
            shutil.copytree(str(source), str(target))
        for made in (p.logs, p.lm):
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

        begin("web server")
        port = instance.web_port(env)
        web = instance.web_endpoint(port)
        webserver.start(p, world_dir, port, env, answers)
        say("the world's web is at {}".format(web.base))

        stamp = time.strftime("%Y%m%dT%H%M%S", time.gmtime())
        daemon_settings = dict(settings)
        if use_tap:
            begin("tap")
            if _set_aside(p, p.tap, stamp):
                say("the last capture is now in {}".format(p.home / "old" / stamp))
            url = tap.start(p, settings["KASTELLAN_LLM_LOCAL_URL"], env)
            daemon_settings["KASTELLAN_LLM_LOCAL_URL"] = url
            # Without an address for embeddings the router would use the tap's. It has none for the guard.
            if not settings.get("KASTELLAN_LLM_EMBEDDING_URL"):
                daemon_settings["KASTELLAN_LLM_EMBEDDING_URL"] = settings["KASTELLAN_LLM_LOCAL_URL"]
            say("recording the model's exchanges in {}".format(p.tap))

        begin("daemon")
        old = rotate_state(p, stamp)
        if old:
            say("the last daemon's state and artifacts are now in {}".format(old))
        daemon = _start_daemon(p, instance.daemon_env(p, daemon_settings, mail, env, model, web), say)

        begin("instance file")
        found = {
            "world_key": world_dir.name, "world_dir": str(world_dir),
            "model": model or settings.get("KASTELLAN_LLM_LOCAL_MODEL"),
            "live_mode": live_mode, "live_was_active": active, "tap": use_tap,
            "mail_url": mail.url, "web_url": web.base,
            "settings": shown_settings(settings), "binaries_sha256": digests,
            "pids": {"daemon": daemon, "tap": running(p, "tap"), "web": running(p, "web"),
                     "serve": running(p, "serve")},
            "logs": {name: str(p.logs / (name + ".log")) for name in ("daemon", "localmail", "postgres", "web")
                     + (("tap",) if use_tap else ())},
            "started": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        }
        replace_file(p.run / INSTANCE_FILE, (json.dumps(found, indent=1) + "\n").encode("utf-8"), 0o600)
        return found
    except Refused:
        raise  # nothing was started or stopped
    except BaseException as error:
        # An interrupt too: nothing may be left running that the operator was not told of.
        problems = _undo(p, step, run, env, guard.quiet(say))
        if not isinstance(error, Exception):
            raise
        raise UpError("\n".join(["{}: {}".format(step, error)] + problems)) from error


def _undo(p: instance.Paths, step: str, run, env: Mapping[str, str], say) -> list:
    done = []
    while not done:
        try:
            with guard.held():
                say("failed at: {}; stopping what was started".format(step))
                done.append(_stop_all(p, run, env, say))
        except KeyboardInterrupt:
            pass  # it came in the moment before signals were held off, or just after
    return done[0]


def down(p: instance.Paths, run, *, env: Mapping[str, str] = os.environ, say=print) -> list:
    """Stop whatever of the instance runs and put the live core back; returns the problems.

    Signals are ignored until it has finished: cut short, it would leave the live core stopped.
    """
    instance.assert_isolated(p, env)
    with guard.held(), alone(p):
        return _stop_all(p, run, env, guard.quiet(say))


def _stop_all(p: instance.Paths, run, env: Mapping[str, str], say) -> list:
    """`down` without the lock. `say` must not raise."""
    problems = []

    def problem(name: str, text: str) -> None:
        problems.append("{}: {}".format(name, text))
        say("{}: PROBLEM: {}".format(name, text))

    def attempt(name: str, action) -> None:
        # Each is tried whatever became of the others, and each gets its line.
        try:
            say("{}: {}".format(name, action()))
        except BaseException as error:
            problem(name, str(error) or type(error).__name__)

    def stop(name: str) -> str:
        pid = running(p, name)
        if pid is not None:
            say("{}: stopping pid {}, which can take 25 seconds; interrupts wait".format(name, pid))
        return stop_pid(p, name)

    def stop_postgres() -> str:
        return instance.cluster(p, run, env).stop(say=lambda line: say("Postgres: " + line))

    def restore() -> str:
        if not (p.run / live.RECORD).exists():
            return "was not stopped by kbench; left alone"
        say("live core: starting it again, which can take a minute; interrupts wait")
        found = live.restore(p, run, instance.live_config_dir(env))
        for text in found:
            problem("live core", text)
        return "not restored cleanly" if found else "restored"

    def forget() -> None:
        if running(p, "daemon") is None and (p.run / INSTANCE_FILE).exists():
            (p.run / INSTANCE_FILE).unlink()

    try:
        for name in _PROCESSES:
            attempt(name, lambda name=name: stop(name))
        attempt("Postgres", stop_postgres)
    finally:
        attempt("live core", restore)
    try:
        forget()
    except OSError as error:
        problem(INSTANCE_FILE, str(error))
    return problems


def leftover(p: instance.Paths) -> Optional[str]:
    """A last line for the operator while the live core is stopped on kbench's account."""
    if not (p.run / live.RECORD).exists():
        return None
    return ("the live core was stopped by kbench and is not back yet, and benchmark processes may still be "
            "running; `kbench down` stops them and restores it")


def status(p: instance.Paths, run, *, env: Mapping[str, str] = os.environ) -> list:
    """What runs, line by line. Changes nothing."""
    instance.assert_isolated(p, env)
    lines = []
    for name in _PROCESSES:
        pid = running(p, name)
        lines.append("{}: {}".format(name, "not running" if pid is None else "running, pid {}".format(pid)))
    server = instance.cluster(p, run, env)
    lines.append("Postgres: " + server.state())
    lines.append("world: {}".format(server.marker() or "none"))
    active = _live_active(run)
    lines.append("live core: {}".format({True: "active", False: "not active", None: "cannot tell"}[active]))
    if live.armed(run):
        lines.append("the timer {} is armed: it will start the live core. `kbench down` removes it, with the "
                     "KBENCH_HOME of the `up` that stopped the core".format(live.NET))
    if leftover(p):
        lines.append(leftover(p))
    return lines
