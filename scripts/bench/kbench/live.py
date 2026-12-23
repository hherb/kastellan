"""Stopping the operator's live core for a measured run, and putting it back as it was.

`run` is `subprocess.run`-shaped; every command goes through it. The config directory is read by
`stop`, when it does stop the core, and by `restore`, to compare: only to hash its files, and no
content is kept or reported. Whether the core is active is asked without looking there.

The unit's name is from `supervisor/src/specs.rs`, the daemon's place from `core/src/install/plan.rs`,
and how long the unit may take to stop from `supervisor/src/systemd_user/builder.rs`.
"""
from __future__ import annotations

import hashlib
import json
import os
import shutil
import subprocess
import sys
import time
from pathlib import Path
from typing import Optional

from .procs import private_home, proc_exe, replace_file

UNIT = "kastellan-core.service"
NET = "kbench-restore-live"
_TIMER = NET + ".timer"
_TIMEOUT_S = 20
# For stopping and starting the unit itself. A stop waits until the unit is gone: `TimeoutStopSec=10`
# is spent once before SIGKILL and once after, 20 seconds, and a start waits behind a stop that has
# not ended. The supervisor gives its own calls the same 60 (`supervisor/src/systemd_user/systemctl.rs`).
_UNIT_TIMEOUT_S = 60
RECORD = "live.json"
# A unit on its way up is one to stop and to bring back.
_UP = ("active", "activating", "reloading")
# The installed daemon, relative to HOME.
_PROGRAM = ".local/lib/kastellan/kastellan"
# A core that crashes at every start is active for a moment too: it is back once it is still the same
# process after this many seconds.
_STEADY_S = 3
_LOOK_AGAIN_S = 0.5


class LiveError(Exception):
    """The live core could not be handled safely."""


class NotArmed(LiveError):
    """The timer that would restart the core could not be set. The core was not stopped."""


class NoAnswer(LiveError):
    """A command for the user manager did not end in time."""


def _call(run, argv: list, timeout: int = _TIMEOUT_S):
    try:
        return run(argv, capture_output=True, text=True, timeout=timeout)
    except subprocess.TimeoutExpired:
        raise NoAnswer("`{}` did not end within {} seconds".format(" ".join(argv), timeout)) from None


def _systemctl(run, *args: str, timeout: int = _TIMEOUT_S):
    return _call(run, ["systemctl", "--user"] + list(args), timeout)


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


def _main_pid(run) -> int:
    pid = _systemctl(run, "show", UNIT, "-p", "MainPID", "--value").stdout.strip()
    return int(pid) if pid.isdigit() else 0


def loaded(run) -> bool:
    """Whether there is such a unit. One that does not exist reads as inactive, like one that is stopped."""
    word = _systemctl(run, "show", UNIT, "-p", "LoadState", "--value").stdout.strip()
    if not word:
        raise LiveError("could not tell whether there is a {}".format(UNIT))
    return word == "loaded"


def armed(run) -> Optional[bool]:
    """Whether the timer that starts the live core is set, whoever set it; None if that cannot be told."""
    try:
        word = _systemctl(run, "is-active", _TIMER).stdout.strip()
    except (OSError, LiveError):
        return None
    return word in _UP if word else None


def daemons(home: Path, platform: str = sys.platform, listdir=os.listdir, exe=proc_exe) -> Optional[set]:
    """The pids of processes that run the installed daemon, started by whatever; None where one cannot look.

    Another user's processes cannot be read, and are not this user's agent.
    """
    if not platform.startswith("linux"):
        return None
    program, found = os.path.realpath(str(home / _PROGRAM)), set()
    for name in listdir("/proc"):
        try:
            if name.isdigit() and exe(int(name)) == program:
                found.add(int(name))
        except OSError:
            pass
    return found


def outside_unit(run, home: Path, sleep=time.sleep) -> set:
    """The live daemons that are not the unit's process, so that stopping the unit leaves them running."""
    first = (daemons(home) or set()) - {_main_pid(run)}
    if not first:
        return first
    # A program the daemon is just starting is a copy of it for a moment, and the unit may just have restarted.
    sleep(_LOOK_AGAIN_S)
    return first & (daemons(home) or set()) - {_main_pid(run)}


def state(run, config_dir: Path) -> dict:
    """How the live core and its config files are now. The one look into the config directory before a stop."""
    up = active(run)
    return {"active": up, "main_pid": _main_pid(run), "config_sha256": _hashes(config_dir)}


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
    is_armed = False
    try:
        # What an earlier net left behind would keep the name taken. With nothing there both fail.
        _systemctl(run, "stop", _TIMER, NET + ".service")
        _systemctl(run, "reset-failed", _TIMER, NET + ".service")
        done = _call(run, ["systemd-run", "--user", "--unit", NET, "--on-active={}h".format(ceiling_hours),
                           "systemctl", "--user", "start", UNIT])
        is_armed = done.returncode == 0 and armed(run) is True
    finally:
        # Nothing has been stopped yet, so there is nothing to remember, or to restore: the timer
        # may have been set even so, if the call was interrupted or did not end.
        if not is_armed:
            try:
                _systemctl(run, "stop", _TIMER)
            except (OSError, LiveError):
                pass
            finally:
                record.unlink()
    if not is_armed:
        raise NotArmed("could not arm the safety net {}; {} was left running".format(NET, UNIT))
    if _systemctl(run, "stop", UNIT, timeout=_UNIT_TIMEOUT_S).returncode != 0:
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
    up = not found["active"]
    try:
        problems, up = _start(run, wait_s, sleep, now) if found["active"] else ([], True)
        problems += _config_problems(found["config_sha256"], config_dir)
        if up:
            # Fails harmlessly when no timer was armed.
            _systemctl(run, "stop", _TIMER)
            word = _systemctl(run, "is-active", _TIMER).stdout.strip()
            if word in _UP:
                problems.append("the safety-net timer could not be stopped")
            elif not word:
                problems.append("could not tell whether the safety-net timer was stopped")
            record.unlink()
    except NoAnswer as error:
        by_hand = "" if up else ", or start {} by hand".format(UNIT)
        return (["{}; run `kbench down` again{}.".format(error, by_hand)]
                + _config_problems(found["config_sha256"], config_dir))
    return problems


def _start(run, wait_s: float, sleep, now) -> tuple:
    """(problems, whether the core is up, and stays up)."""
    _systemctl(run, "start", UNIT, timeout=_UNIT_TIMEOUT_S)
    deadline = now() + wait_s
    before = 0
    while True:
        up = _systemctl(run, "is-active", UNIT).stdout.strip() == "active"
        pid = _main_pid(run) if up else 0
        if pid and pid == before:
            return [], True
        if now() >= deadline:
            return ["{} did not become and stay active within {:g} seconds; run `kbench down` again, or start "
                    "it by hand.".format(UNIT, wait_s)], False
        before = pid
        sleep(_STEADY_S if pid else 1)
