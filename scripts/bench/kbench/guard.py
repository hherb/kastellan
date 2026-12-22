"""What keeps `up` and `down` from being cut short: signals, a closed output, a second kbench."""
from __future__ import annotations

import fcntl
import os
import signal
from contextlib import contextmanager
from pathlib import Path

_SIGNALS = (signal.SIGINT, signal.SIGTERM, signal.SIGHUP)


def _restore(before: dict, set_handler) -> None:
    for number, handler in before.items():
        # None: installed by something other than Python, which cannot be put back.
        set_handler(number, signal.SIG_DFL if handler is None else handler)


@contextmanager
def interrupts(set_handler=None):
    """A closed terminal or a `kill` raises KeyboardInterrupt, as Ctrl-C does.

    Only the first one: from then on signals are ignored until this ends, so the clean-up that
    the interrupt sets off cannot itself be interrupted.
    """
    set_handler = set_handler or signal.signal
    before = {}

    def interrupted(number, frame):
        for each in _SIGNALS:
            set_handler(each, signal.SIG_IGN)
        raise KeyboardInterrupt

    try:
        for each in _SIGNALS:
            before[each] = set_handler(each, interrupted)
            if before[each] == signal.SIG_IGN:  # under nohup, say
                set_handler(each, signal.SIG_IGN)
        yield
    finally:
        _restore(before, set_handler)


@contextmanager
def held(set_handler=None):
    """Ignore the same signals. Programs started meanwhile ignore them too, so a Ctrl-C, which
    reaches the whole foreground group, does not end a `pg_ctl` or `systemctl` half-way."""
    set_handler = set_handler or signal.signal
    before = {}
    try:
        for each in _SIGNALS:
            before[each] = set_handler(each, signal.SIG_IGN)
        yield
    finally:
        _restore(before, set_handler)


def quiet(say):
    """`say`, but a closed stream is no error: `kbench up | tee log` loses `tee` to the same Ctrl-C."""
    def safe(line: str) -> None:
        try:
            say(line)
        except (OSError, ValueError):
            pass

    return safe


def take_lock(path: Path) -> int:
    """An open file that holds the lock; BlockingIOError if another process has it.

    The kernel lets go when the file is closed or the process ends, however it ends. Started
    programs do not inherit it.
    """
    path.parent.mkdir(parents=True, exist_ok=True)
    handle = os.open(str(path), os.O_RDWR | os.O_CREAT, 0o600)
    try:
        fcntl.flock(handle, fcntl.LOCK_EX | fcntl.LOCK_NB)
    except BaseException:
        os.close(handle)
        raise
    return handle
