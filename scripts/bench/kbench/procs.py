"""Processes this tool started: naming them so that no other is ever signalled.

A pidfile holds the pid, the executable and a start token. Where a function takes `p`, it is
an `instance.Paths`; only its home and `run` directory are used.
"""
from __future__ import annotations

import os
import re
import signal
import subprocess
import sys
import tempfile
import time
from pathlib import Path
from typing import Optional

_POLL_S = 0.1


class StopError(Exception):
    """A process of ours that would not die."""


def private_home(p) -> None:
    """Make `p.home` and its `run`, which says how the live core was found, for their owner only.

    An existing home keeps its mode, `run` does not.
    """
    p.home.mkdir(parents=True, exist_ok=True, mode=0o700)
    p.run.mkdir(exist_ok=True, mode=0o700)
    p.run.chmod(0o700)


def replace_file(target: Path, data: bytes, mode: int) -> None:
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


def write_pid(p, name: str, pid: int, exe: str, proc_start=proc_start) -> None:
    """Record a process this tool started: its pid, executable and start token."""
    if pid <= 1 or not exe or "\n" in exe:
        raise ValueError("refusing to record pid {!r} with executable {!r}".format(pid, exe))
    started = proc_start(pid)
    if started is None:
        raise ProcessLookupError("{} (pid {}) is already gone".format(name, pid))
    private_home(p)
    # Resolved, because that is the form `proc_exe` reports.
    text = "{}\n{}\n{}\n".format(pid, os.path.realpath(exe), started)
    replace_file(p.run / (name + ".pid"), text.encode("utf-8"), 0o644)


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


def _is_ours(record: tuple, proc_exe, proc_start) -> Optional[bool]:
    """None if there is no process, False if it is someone else's."""
    pid, exe, started = record
    # The start token first: it is readable even for another user's process.
    now = proc_start(pid)
    if now is None:
        return None
    if now != started:
        return False
    found = proc_exe(pid)
    return None if found is None else found == exe


def running(p, name: str, proc_exe=proc_exe, proc_start=proc_start) -> Optional[int]:
    """The pid of the recorded process while it runs, else None. Changes nothing."""
    try:
        record = _parse_pid((p.run / (name + ".pid")).read_bytes())
    except FileNotFoundError:
        return None
    return record[0] if record and _is_ours(record, proc_exe, proc_start) else None


def launch(p, name: str, argv: list, env: dict, log: Path) -> subprocess.Popen:
    """Start a process that outlives this one, its output appended to `log`, and record it."""
    log.parent.mkdir(parents=True, exist_ok=True)
    with open(str(log), "ab") as out:
        child = subprocess.Popen(argv, env=env, cwd=str(p.home), stdin=subprocess.DEVNULL, stdout=out,
                                 stderr=subprocess.STDOUT, start_new_session=True)
    try:
        write_pid(p, name, child.pid, proc_exe(child.pid) or "")
    except BaseException:
        # Unrecorded, `stop_pid` would never find it.
        child.kill()
        child.wait()
        raise
    return child


def end(child, wait_s: float = 10) -> None:
    """Stop a child of this process, by its own handle rather than by the pidfile."""
    child.terminate()
    try:
        child.wait(timeout=wait_s)
    except subprocess.TimeoutExpired:
        child.kill()
        child.wait()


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


def stop_pid(p, name: str, proc_exe=proc_exe, kill=os.kill, wait_s: float = 20,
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
    pid = record[0]

    def is_ours() -> Optional[bool]:
        return _is_ours(record, proc_exe, proc_start)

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
