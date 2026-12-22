"""Where the benchmark's own Kastellan instance lives, and how it is set up.

The operator's live instance runs on the same machine, so what would mix the two is refused:
a home or a results directory among the live ones, a setting that names another instance, a
signal to a process this tool did not start. Nothing here starts a process.
"""
from __future__ import annotations

import glob
import hashlib
import json
import os
import re
import signal
import subprocess
import sys
import tempfile
import time
from dataclasses import dataclass, fields
from pathlib import Path
from typing import Mapping, Optional

# The live instance's directories, relative to HOME.
_LIVE = (".local/share/kastellan", ".config/kastellan", ".config/localmail", ".local/state/kastellan")
# The one place under a live directory that may be written: the benchmark's results.
_RUNS = ".local/state/kastellan/bench"

_PASS_THROUGH = ("HOME", "USER", "PATH", "XDG_RUNTIME_DIR", "DBUS_SESSION_BUS_ADDRESS")
_SETTING_KEY = re.compile(r"KASTELLAN_LLM_[A-Z0-9_]+|KASTELLAN_PLANNER_MODE")
_REQUIRED_BINARIES = ("kastellan", "kastellan-cli", "kastellan-db-init", "kastellan-worker-mail",
                      "kastellan-worker-egress-proxy")
_PG_DIRS = ("/usr/lib/postgresql/*/bin", "/opt/homebrew/opt/postgresql@*/bin")
_POLL_S = 0.1


class IsolationError(Exception):
    """A path that would put the benchmark among the live instance's files."""


class SettingsError(Exception):
    """A settings file, or a setting, that the benchmark will not use."""


class StopError(Exception):
    """A process of ours that would not die."""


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
        _replace(dst / name, data, 0o755)
        digests[name] = hashlib.sha256(data).hexdigest()
    return digests


def _replace(target: Path, data: bytes, mode: int) -> None:
    """Write beside `target` and rename over it, so a running binary keeps its old file."""
    handle, temporary = tempfile.mkstemp(prefix=".", suffix=".new", dir=str(target.parent))
    try:
        with os.fdopen(handle, "wb") as out:
            out.write(data)
        os.chmod(temporary, mode)
        os.replace(temporary, str(target))
    finally:
        if os.path.exists(temporary):
            os.unlink(temporary)


def proc_exe(pid: int, platform: str = sys.platform, readlink=os.readlink,
             run=subprocess.run) -> Optional[str]:
    """The executable of a running process; None if there is no such process.

    Any other failure to read it raises: unreadable is not the same as gone.
    """
    if platform.startswith("linux"):
        try:
            exe = readlink("/proc/{}/exe".format(pid))
        except (FileNotFoundError, ProcessLookupError):
            return None
        # The kernel's mark for a file replaced on disk; the process is still the same one.
        suffix = " (deleted)"
        return exe[:-len(suffix)] if exe.endswith(suffix) else exe
    exe = _ps("comm=", pid, run)
    return os.path.realpath(exe) if exe and os.path.isabs(exe) else exe


def _ps(column: str, pid: int, run) -> Optional[str]:
    # A fixed locale and zone, so that a start time reads the same from any shell.
    found = run(["ps", "-o", column, "-p", str(pid)], capture_output=True, text=True,
                env=dict(os.environ, LC_ALL="C", TZ="UTC0"))
    if found.returncode != 0:
        return None
    if not found.stdout.strip():
        raise OSError("ps said nothing about pid {}".format(pid))
    return found.stdout.strip()


def _read_bytes(path: str) -> bytes:
    with open(path, "rb") as handle:
        return handle.read()


def proc_start(pid: int, platform: str = sys.platform, read=_read_bytes,
               run=subprocess.run) -> Optional[str]:
    """A token for when a process started; None if there is no such process.

    With the pid it names one process, which the executable cannot when many share it.
    """
    if not platform.startswith("linux"):
        return _ps("lstart=", pid, run)
    try:
        stat = read("/proc/{}/stat".format(pid))
    except (FileNotFoundError, ProcessLookupError):
        return None
    # Field 22. The command name (field 2) may hold spaces and ")", so count from the last ")".
    started = stat.rpartition(b")")[2].split()[19]
    boot = read("/proc/sys/kernel/random/boot_id").strip()
    return "{}:{}".format(boot.decode("ascii"), started.decode("ascii"))


def write_pid(p: Paths, name: str, pid: int, exe: str, proc_start=proc_start) -> None:
    """Record a process this tool started: its pid, executable and start token."""
    if pid <= 1 or not exe or "\n" in exe:
        raise ValueError("refusing to record pid {!r} with executable {!r}".format(pid, exe))
    started = proc_start(pid)
    if started is None:
        raise ProcessLookupError("{} (pid {}) is already gone".format(name, pid))
    p.run.mkdir(parents=True, exist_ok=True)
    # Resolved, because that is the form `proc_exe` reports.
    text = "{}\n{}\n{}\n".format(pid, os.path.realpath(exe), started)
    _replace(p.run / (name + ".pid"), text.encode("utf-8"), 0o644)


def _parse_pid(data: bytes) -> Optional[tuple]:
    """(pid, exe, start token) from a pidfile's bytes; None unless it holds those three lines."""
    try:
        lines = data.decode("utf-8").split("\n")
    except UnicodeDecodeError:
        return None
    if lines[-1] == "":
        lines.pop()
    if len(lines) != 3 or not all(lines) or not re.fullmatch(r"[0-9]+", lines[0]):
        return None
    pid = int(lines[0])
    return (pid, lines[1], lines[2]) if pid > 1 else None


def _gone_within(is_ours, seconds: float, sleep) -> bool:
    """Poll until `is_ours` no longer answers True; False if it still does after `seconds`."""
    waited = 0.0
    while is_ours() is True:
        if waited >= seconds:
            return False
        step = min(_POLL_S, seconds - waited)
        sleep(step)
        waited += step
    return True


def stop_pid(p: Paths, name: str, proc_exe=proc_exe, kill=os.kill, wait_s: float = 20,
             sleep=time.sleep, proc_start=proc_start, kill_wait_s: float = 5) -> str:
    """Stop the recorded process, but only while its executable and start token both match.

    Returns "stopped", "not running" or "stale pidfile removed". Raises StopError, keeping
    the pidfile, if the process outlives SIGKILL.
    """
    pidfile = p.run / (name + ".pid")
    try:
        data = pidfile.read_bytes()
    except FileNotFoundError:
        return "not running"
    record = _parse_pid(data)
    if record is None:
        pidfile.unlink()
        return "stale pidfile removed"
    pid, exe, started = record

    def is_ours() -> Optional[bool]:
        """None if there is no process, False if it is someone else's."""
        # The start token first: it is readable even for another user's process.
        now = proc_start(pid)
        if now is None:
            return None
        if now != started:
            return False
        running = proc_exe(pid)
        return None if running is None else running == exe

    found = is_ours()
    if found is not True:
        pidfile.unlink()
        return "not running" if found is None else "stale pidfile removed"
    try:
        kill(pid, signal.SIGTERM)
    except ProcessLookupError:
        pidfile.unlink()
        return "not running"
    if not _gone_within(is_ours, wait_s, sleep):
        try:
            kill(pid, signal.SIGKILL)
        except ProcessLookupError:
            pass
        if not _gone_within(is_ours, kill_wait_s, sleep):
            raise StopError("{} (pid {}) is still running after SIGKILL".format(name, pid))
    pidfile.unlink()
    return "stopped"
