"""What keeps `up` and `down` from being cut short: signals, a closed output, a second kbench."""
from __future__ import annotations

import fcntl
import os
import signal
from contextlib import contextmanager
from pathlib import Path

_SIGNALS = (signal.SIGINT, signal.SIGTERM, signal.SIGHUP)


@contextmanager
def _blocked():
    """Keep signals waiting while handlers change, where the platform can."""
    mask = getattr(signal, "pthread_sigmask", None)
    if mask is None:
        yield
        return
    before = mask(signal.SIG_BLOCK, ())
    try:
        mask(signal.SIG_BLOCK, _SIGNALS)
        yield
    finally:
        mask(signal.SIG_SETMASK, before)


def _install(handler, set_handler, before: dict, keep_ignored: bool = False) -> None:
    """Set one handler for all the signals; what was there goes into `before`."""
    with _blocked():
        for number in _SIGNALS:
            before[number] = set_handler(number, handler)
            if keep_ignored and before[number] == signal.SIG_IGN:  # under nohup, say
                set_handler(number, signal.SIG_IGN)


def _restore(before: dict, set_handler) -> None:
    """Put every handler back, and only then raise what came up meanwhile."""
    raised = None
    with _blocked():
        for number, handler in before.items():
            # None: installed by something other than Python, which cannot be put back.
            handler = signal.SIG_DFL if handler is None else handler
            try:
                set_handler(number, handler)
            except BaseException as error:
                raised = error
                set_handler(number, handler)
    if raised is not None:
        raise raised


@contextmanager
def interrupts(set_handler=None):
    """A closed terminal or a `kill` raises KeyboardInterrupt, as Ctrl-C does.

    Only the first one: from then on signals are ignored until this ends, so the clean-up that
    the interrupt sets off cannot itself be interrupted.
    """
    set_handler = set_handler or signal.signal
    before = {}
    ending = late = False

    def interrupted(number, frame):
        nonlocal late
        if ending:
            late = True  # raised once the handlers are back
            return
        _install(signal.SIG_IGN, set_handler, {})
        raise KeyboardInterrupt

    try:
        _install(interrupted, set_handler, before, keep_ignored=True)
        yield
    finally:
        try:
            ending = True
        finally:
            _restore(before, set_handler)
    if late:
        raise KeyboardInterrupt


@contextmanager
def held(set_handler=None):
    """Ignore the same signals. Programs started meanwhile ignore them too, so a Ctrl-C, which
    reaches the whole foreground group, does not end a `pg_ctl` or `systemctl` half-way."""
    set_handler = set_handler or signal.signal
    before = {}
    try:
        _install(signal.SIG_IGN, set_handler, before)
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
