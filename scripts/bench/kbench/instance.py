"""Where the benchmark's own Kastellan instance lives, how it is set up, started and stopped.

The operator's live instance runs on the same machine, so what would mix the two is refused:
a home or a results directory among the live ones, a setting that names another instance, a
signal to a process this tool did not start.
"""
from __future__ import annotations

import glob
import hashlib
import json
import os
import re
import shutil
import subprocess
import time
from dataclasses import dataclass, fields
from pathlib import Path
from typing import Mapping, Optional

from . import live, pg, world
from .procs import (  # noqa: F401 - part of this module's interface
    StopError, launch, proc_exe, proc_start, replace_file, running, stop_pid, write_pid,
)

# The live instance's directories, relative to HOME.
_LIVE = (".local/share/kastellan", ".config/kastellan", ".config/localmail", ".local/state/kastellan")
# The one place under a live directory that may be written: the benchmark's results.
_RUNS = ".local/state/kastellan/bench"

_PASS_THROUGH = ("HOME", "USER", "PATH", "XDG_RUNTIME_DIR", "DBUS_SESSION_BUS_ADDRESS")
_SETTING_KEY = re.compile(r"KASTELLAN_LLM_[A-Z0-9_]+|KASTELLAN_PLANNER_MODE")
_REQUIRED_BINARIES = ("kastellan", "kastellan-cli", "kastellan-db-init", "kastellan-worker-mail",
                      "kastellan-worker-egress-proxy")
REPO = Path(__file__).resolve().parents[3]
INSTANCE_FILE = "instance.json"
# Stopped in this order: the daemon uses the mail server, and both use Postgres.
_PROCESSES = ("daemon", "serve")
_SECRET_KEY = re.compile(r"KEY|TOKEN|SECRET|PASS|AUTH|CREDENTIAL")
_DAEMON_WAIT_S = 60
_PG_DIRS = ("/usr/lib/postgresql/*/bin", "/opt/homebrew/opt/postgresql@*/bin")


class IsolationError(Exception):
    """A path that would put the benchmark among the live instance's files."""


class SettingsError(Exception):
    """A settings file, or a setting, that the benchmark will not use."""


class Refused(Exception):
    """`up` will not start; nothing was changed."""


class UpError(Exception):
    """`up` failed part-way, and what it had started was stopped."""


@dataclass(frozen=True)
class Paths:
    home: Path
    bin: Path
    pg_data: Path
    pg_sockets: Path
    state: Path
    artifacts: Path
    prompts: Path
    seeds: Path
    logs: Path
    run: Path
    worlds: Path
    lm: Path
    fastembed: Path


@dataclass(frozen=True)
class MailEndpoint:
    url: str
    token_file: Path
    ca_file: Path


def _absolute(path: Path) -> Path:
    # Not `os.path.abspath`: collapsing ".." as text goes wrong after a symlink.
    return path if path.is_absolute() else Path.cwd() / path


def paths(env: Mapping[str, str]) -> Paths:
    """The layout under KBENCH_HOME, else under $HOME. Creates nothing."""
    given = env.get("KBENCH_HOME")
    home = _absolute(Path(given) if given else Path(env["HOME"]) / ".local" / "share" / "kastellan-bench")
    plain = ("bin", "state", "artifacts", "prompts", "seeds", "logs", "run", "worlds", "lm", "fastembed")
    return Paths(home=home, pg_data=home / "pg" / "data", pg_sockets=home / "pg" / "data" / "sockets",
                 **{name: home / name for name in plain})


def _parts(path: Path) -> tuple:
    # Case is folded because macOS file systems ignore it; elsewhere this only refuses more.
    return tuple(part.casefold() for part in Path(os.path.realpath(str(path))).parts)


def _inside(path: tuple, directory: tuple) -> bool:
    return path[:len(directory)] == directory


def _user_home(env: Mapping[str, str]) -> Path:
    home = env.get("HOME")
    if not home or not os.path.isabs(home):
        raise IsolationError("HOME is not set to an absolute path, so the live directories are unknown")
    return Path(home)


def assert_isolated(p: Paths, env: Mapping[str, str]) -> None:
    """Refuse a home, or anything in its layout, that is in a live directory or holds one."""
    user = _user_home(env)
    for name in _LIVE:
        live = user / name
        for field in fields(p):
            path = getattr(p, field.name)
            here, there = _parts(path), _parts(live)
            if _inside(here, there) or _inside(there, here):
                raise IsolationError(
                    "the benchmark's {} directory {} overlaps the live directory {}; "
                    "set KBENCH_HOME to a directory of its own".format(field.name, path, live))


def runs_dir(env: Mapping[str, str]) -> Path:
    """Where run results go: KBENCH_RUNS, else the bench directory in the live state directory."""
    user = _user_home(env)
    given = env.get("KBENCH_RUNS")
    runs = _absolute(Path(given)) if given else user / _RUNS
    # Resolve the state directory but not "bench" itself: a link there must not widen the exception.
    allowed = _parts(user / Path(_RUNS).parent) + (Path(_RUNS).name,)
    here = _parts(runs)
    if not _inside(here, allowed):
        for name in _LIVE:
            if _inside(here, _parts(user / name)):
                raise IsolationError("the results directory {} is inside the live directory {}; only "
                                     "{} may be written there".format(runs, user / name, user / _RUNS))
    return runs


def _check_key(key: str, where: str) -> None:
    if not _SETTING_KEY.fullmatch(key):
        raise SettingsError("{}: the key {!r} is not allowed; only KASTELLAN_LLM_* and "
                            "KASTELLAN_PLANNER_MODE are".format(where, key))


def read_settings(path: Path) -> dict:
    """`KEY=value` lines, the value verbatim. Errors never quote a value."""
    try:
        with open(str(path), encoding="utf-8", newline="") as handle:
            text = handle.read()
    except (OSError, UnicodeDecodeError) as error:
        raise SettingsError("{}: cannot be read ({})".format(path, type(error).__name__))
    settings = {}
    # Not `splitlines`: it also breaks on characters that belong to a value.
    for number, line in enumerate(text.split("\n"), 1):
        if line.endswith("\r"):
            line = line[:-1]
        if not line.strip() or line.lstrip().startswith("#"):
            continue
        where = "{} line {}".format(path, number)
        key, equals, value = line.partition("=")
        if not equals:
            raise SettingsError(where + ": expected KEY=value")
        _check_key(key, where)
        if "\0" in value:
            raise SettingsError(where + ": the value holds a NUL character")
        if key in settings:
            raise SettingsError("{}: the key {!r} is given twice".format(where, key))
        settings[key] = value
    return settings


def _base(base_env: Mapping[str, str]) -> dict:
    return {name: base_env[name] for name in _PASS_THROUGH if name in base_env}


def cli_env(p: Paths, base_env: Mapping[str, str]) -> dict:
    """The environment of every `kastellan-cli` call."""
    env = _base(base_env)
    env["KASTELLAN_DATA_DIR"] = str(p.pg_data)
    return env


def daemon_env(p: Paths, settings: Mapping[str, str], mail: Optional[MailEndpoint],
               base_env: Mapping[str, str], model: Optional[str]) -> dict:
    """The benchmark daemon's whole environment. Nothing else is inherited."""
    env = cli_env(p, base_env)
    env.update({
        "KASTELLAN_STATE_DIR": str(p.state),
        "KASTELLAN_ARTIFACTS_ROOT": str(p.artifacts),
        "KASTELLAN_PROMPTS_DIR": str(p.prompts),
        "KASTELLAN_L0_RULES_FILE": str(p.seeds / "memory" / "l0_meta_rules.toml"),
        "KASTELLAN_EGRESS_FORCE_ROUTING": "1",
    })
    for key, value in settings.items():
        _check_key(key, "settings")
        env[key] = value
    if model is not None:
        env["KASTELLAN_LLM_LOCAL_MODEL"] = model
    if mail is not None:
        env["KASTELLAN_MAIL_ENDPOINT"] = mail.url
        env["KASTELLAN_MAIL_TOKEN_FILE"] = str(mail.token_file)
        env["KASTELLAN_EGRESS_UPSTREAM_EXTRA_CA"] = json.dumps({"127.0.0.1": str(mail.ca_file)},
                                                                separators=(",", ":"))
    for key, value in env.items():
        if "\n" in value or "\0" in value:
            raise SettingsError("the value of {} holds a newline or a NUL character".format(key))
    return env


def pg_bin_dir(env: Mapping[str, str], run=subprocess.run, patterns=_PG_DIRS) -> Path:
    """The directory of the Postgres server programs."""
    if env.get("KBENCH_PG_BIN"):
        return Path(env["KBENCH_PG_BIN"])
    try:
        found = run(["pg_config", "--bindir"], capture_output=True, text=True)
    except OSError:
        found = None
    if found is not None and found.returncode == 0 and found.stdout.strip():
        return Path(found.stdout.strip())
    dirs = [Path(d) for pattern in patterns for d in glob.glob(pattern)]
    dirs = [d for d in dirs if (d / "pg_ctl").is_file()]
    if not dirs:
        raise FileNotFoundError("no Postgres server programs found; set KBENCH_PG_BIN to the "
                                "directory that holds pg_ctl")
    return max(dirs, key=lambda d: [int(n) for n in re.findall(r"\d+", d.parent.name)])


def copy_binaries(src: Path, dst: Path) -> dict:
    """Copy the built programs into `dst`; returns file name -> sha256 of what was written."""
    found = {entry.name: entry for entry in src.iterdir()
             if entry.name.startswith("kastellan") and "." not in entry.name
             and entry.is_file() and entry.stat().st_mode & 0o111}
    missing = [name for name in _REQUIRED_BINARIES if name not in found]
    if missing:
        raise FileNotFoundError("{} lacks {}; build with scripts/build-release.sh".format(
            src, ", ".join(missing)))
    dst.mkdir(parents=True, exist_ok=True)
    dst.chmod(0o755)
    digests = {}
    for name in sorted(found):
        data = found[name].read_bytes()
        replace_file(dst / name, data, 0o755)
        digests[name] = hashlib.sha256(data).hexdigest()
    return digests


def shown_settings(settings: Mapping[str, str]) -> dict:
    """The settings as they may be printed or kept: no credential, no URL that may carry one."""
    def hidden(key: str, value: str) -> bool:
        return bool(_SECRET_KEY.search(key)) or ("://" in value and bool(re.search(r"[@?#]", value)))

    return {key: "[hidden]" if hidden(key, value) else value for key, value in settings.items()}


def live_config_dir(env: Mapping[str, str]) -> Path:
    return _user_home(env) / ".config" / "kastellan"


def cluster(p: Paths, run, env: Mapping[str, str]) -> pg.Cluster:
    return pg.Cluster(p.pg_data, p.pg_sockets, pg_bin_dir(env, run=run), run, env)


def marker(p: Paths, run, env: Mapping[str, str] = os.environ) -> Optional[str]:
    """The key of the world the running instance holds; None if there is none."""
    return cluster(p, run, env).marker()


def rotate_state(p: Paths, stamp: str) -> Optional[Path]:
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
        return live.state(run, live_config_dir(env))["active"]
    except (OSError, live.LiveError):
        return None


def _start_daemon(p: Paths, env: dict, say) -> int:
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


def _check_up(p: Paths, world_dir: Path, settings_path: Path, bin_src: Path, live_mode: Optional[str],
              run, env: Mapping[str, str]) -> tuple:
    """Everything `up` can refuse before it changes anything: (settings, whether live is active)."""
    from . import localmail  # it needs this module's types

    assert_isolated(p, env)
    for name in _PROCESSES:
        pid = running(p, name)
        if pid is not None:
            raise Refused("{} already runs (pid {}); run `kbench down` first".format(name, pid))
    if not settings_path.is_file():
        raise Refused("{} is missing. It holds KEY=value lines; the keys allowed are KASTELLAN_LLM_* and "
                      "KASTELLAN_PLANNER_MODE.".format(settings_path))
    settings = read_settings(settings_path)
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


def up(p: Paths, world_dir: Path, settings_path: Path, model: Optional[str], bin_src: Path,
       live_mode: Optional[str], run, *, env: Mapping[str, str] = os.environ, say=print) -> dict:
    """Bring up the instance with a world's mailbox; returns what `<run>/instance.json` then holds.

    `live_mode` is "stop-live", "beside-live" or None.
    """
    from . import localmail

    settings, active = _check_up(p, world_dir, settings_path, bin_src, live_mode, run, env)
    step = "the live core"

    def begin(name: str) -> None:
        nonlocal step
        step = name
        say("== " + name)

    try:
        if active is not False and live_mode == "stop-live":
            begin("stopping the live core")
            live.stop(p, run, live_config_dir(env))
        begin("binaries, prompts and seeds")
        digests = copy_binaries(bin_src, p.bin)
        for source, target in ((REPO / "prompts", p.prompts), (REPO / "seeds", p.seeds)):
            if target.exists():
                shutil.rmtree(str(target))
            shutil.copytree(str(source), str(target))
        for made in (p.logs, p.run, p.lm):
            made.mkdir(parents=True, exist_ok=True)

        begin("Postgres")
        server = cluster(p, run, env)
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
        daemon = _start_daemon(p, daemon_env(p, settings, mail, env, model), say)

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


def down(p: Paths, run, *, env: Mapping[str, str] = os.environ, say=print) -> list:
    """Stop whatever of the instance runs and put the live core back; returns the problems."""
    assert_isolated(p, env)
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
        found = live.restore(p, run, live_config_dir(env))
        problems.extend("live core: " + problem for problem in found)
        return "not restored cleanly" if found else "restored"

    for name in _PROCESSES:
        attempt(name, lambda name=name: stop_pid(p, name))
    attempt("Postgres", lambda: "stopped" if cluster(p, run, env).stop() else "not running")
    attempt("live core", restore)
    if running(p, "daemon") is None and (p.run / INSTANCE_FILE).exists():
        (p.run / INSTANCE_FILE).unlink()
    return problems


def status(p: Paths, run, *, env: Mapping[str, str] = os.environ) -> list:
    """What runs, line by line. Changes nothing."""
    assert_isolated(p, env)
    lines = []
    for name in _PROCESSES:
        pid = running(p, name)
        lines.append("{}: {}".format(name, "not running" if pid is None else "running, pid {}".format(pid)))
    server = cluster(p, run, env)
    lines.append("Postgres: {}".format("running" if server.running() else "not running"))
    lines.append("world: {}".format(server.marker() or "none"))
    active = _live_active(run, env)
    lines.append("live core: {}".format({True: "active", False: "not active", None: "cannot tell"}[active]))
    if (p.run / live.RECORD).exists():
        lines.append("live core: stopped by kbench; `kbench down` restores it")
    return lines
