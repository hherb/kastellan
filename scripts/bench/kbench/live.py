"""Stopping the operator's live core for a measured run, and putting it back as it was.

`run` is `subprocess.run`-shaped; every command goes through it. The config directory is read by
`stop`, when it does stop the core, and by `restore`, to compare: only to hash its files, and no
content is kept or reported. Whether the core is active is asked without looking there.
"""
from __future__ import annotations

import hashlib
import json
import shutil
import subprocess
import time
from pathlib import Path

from .procs import private_home, replace_file

UNIT = "kastellan-core.service"
_NET = "kbench-restore-live"
_TIMER = _NET + ".timer"
_TIMEOUT_S = 20
RECORD = "live.json"
# A unit on its way up is one to stop and to bring back.
_UP = ("active", "activating", "reloading")


class LiveError(Exception):
    """The live core could not be handled safely."""


class NoAnswer(LiveError):
    """A command for the user manager did not end in time."""


def _call(run, argv: list):
    try:
        return run(argv, capture_output=True, text=True, timeout=_TIMEOUT_S)
    except subprocess.TimeoutExpired:
        raise NoAnswer("`{}` did not end within {} seconds".format(" ".join(argv), _TIMEOUT_S)) from None


def _systemctl(run, *args: str):
    return _call(run, ["systemctl", "--user"] + list(args))


def _word(run) -> str:
    word = _systemctl(run, "is-active", UNIT).stdout.strip()
    if not word:
        # No user bus, say. Reading that as "inactive" would leave the live core running.
        raise LiveError("could not tell whether {} is active".format(UNIT))
    return word


def _hashes(config_dir: Path) -> dict:
    """name -> sha256 of every regular file directly inside `config_dir`."""
    if not config_dir.is_dir():
        return {}
    return {entry.name: hashlib.sha256(entry.read_bytes()).hexdigest()
            for entry in sorted(config_dir.iterdir()) if entry.is_file()}


def active(run) -> bool:
    """Whether the live core runs, or is on its way up. LiveError if that cannot be told."""
    return _word(run) in _UP


def state(run, config_dir: Path) -> dict:
    """How the live core and its config files are now. The one look into the config directory before a stop."""
    up = active(run)
    pid = _systemctl(run, "show", UNIT, "-p", "MainPID", "--value").stdout.strip()
    return {"active": up, "main_pid": int(pid) if pid.isdigit() else 0,
            "config_sha256": _hashes(config_dir)}


def stop(p, run, config_dir: Path, ceiling_hours: int = 10, which=shutil.which) -> None:
    """Record how things are, arm a timer that restarts the core, then stop it. A core that does not run is left so."""
    if which("systemctl") is None:
        raise NotImplementedError("--stop-live is Linux-only for now")
    record = p.run / RECORD
    if record.exists():
        raise LiveError("{} is left from an earlier run and says how things were found; "
                        "run `kbench down` first".format(record))
    if not active(run):
        return
    found = state(run, config_dir)
    if not found["active"]:  # it ended just now, and not by our hand
        return
    private_home(p)
    replace_file(record, (json.dumps(found, sort_keys=True, indent=1) + "\n").encode("utf-8"), 0o600)
    armed = False
    try:
        # What an earlier net left behind would keep the name taken. With nothing there both fail.
        _systemctl(run, "stop", _TIMER, _NET + ".service")
        _systemctl(run, "reset-failed", _TIMER, _NET + ".service")
        armed = _call(run, ["systemd-run", "--user", "--unit", _NET,
                            "--on-active={}h".format(ceiling_hours),
                            "systemctl", "--user", "start", UNIT]).returncode == 0
    finally:
        # Nothing has been stopped yet, so there is nothing to remember, or to restore: the timer
        # may have been set even so, if the call was interrupted or did not end.
        if not armed:
            try:
                _systemctl(run, "stop", _TIMER)
            except (OSError, LiveError):
                pass
            finally:
                record.unlink()
    if not armed:
        raise LiveError("could not arm the safety net {}; {} was left running".format(_NET, UNIT))
    if _systemctl(run, "stop", UNIT).returncode != 0:
        raise LiveError("could not stop {}; run `kbench down` to restore it".format(UNIT))


def _read_record(record: Path):
    """The saved state, or None if the file does not hold one."""
    try:
        found = json.loads(record.read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return None
    if (isinstance(found, dict) and isinstance(found.get("active"), bool)
            and isinstance(found.get("config_sha256"), dict)):
        return found
    return None


def _config_problems(before: dict, config_dir: Path) -> list:
    try:
        after = _hashes(config_dir)
    except OSError as error:
        return ["The config files could not be checked ({}).".format(type(error).__name__)]
    problems = []
    for name in sorted(set(before) | set(after)):
        if name not in after:
            problems.append("The config file {} disappeared.".format(name))
        elif name not in before:
            problems.append("The config file {} appeared.".format(name))
        elif before[name] != after[name]:
            problems.append("The config file {} changed.".format(name))
    return problems


def restore(p, run, config_dir: Path, wait_s: float = 60, sleep=time.sleep,
            now=time.monotonic) -> list:
    """Put the live core back as `stop` found it. Returns what differs; empty means nothing.

    The record and the safety-net timer are removed only once the core is as found, so a
    restore that fails or is interrupted can be run again and the timer still fires.
    """
    record = p.run / RECORD
    if not record.exists():
        return []
    found = _read_record(record)
    if found is None:
        return ["{} cannot be read, so how {} was found is unknown; check it by hand, then remove "
                "the file.".format(record, UNIT)]
    try:
        problems, up = _start(run, wait_s, sleep, now) if found["active"] else ([], True)
        problems += _config_problems(found["config_sha256"], config_dir)
        if up:
            # Fails harmlessly when no timer was armed.
            _systemctl(run, "stop", _TIMER)
            if _systemctl(run, "is-active", _TIMER).stdout.strip() in _UP:
                problems.append("the safety-net timer could not be stopped")
            record.unlink()
    except NoAnswer as error:
        return (["{}; run `kbench down` again, or start {} by hand.".format(error, UNIT)]
                + _config_problems(found["config_sha256"], config_dir))
    return problems


def _start(run, wait_s: float, sleep, now) -> tuple:
    """(problems, whether the core is up)."""
    _systemctl(run, "start", UNIT)
    deadline = now() + wait_s
    while _systemctl(run, "is-active", UNIT).stdout.strip() != "active":
        if now() >= deadline:
            return ["{} did not become active within {:g} seconds; run `kbench down` again, or start it "
                    "by hand.".format(UNIT, wait_s)], False
        sleep(1)
    return [], True
