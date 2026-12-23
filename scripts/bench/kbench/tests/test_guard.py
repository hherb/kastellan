"""Signals and the lock. No signal is sent: handlers are called, or set through a fake."""
from __future__ import annotations

import os
import signal
import tempfile
import unittest
from pathlib import Path

from kbench import guard

ALL = (signal.SIGINT, signal.SIGTERM, signal.SIGHUP)


class Handlers(dict):
    """Stands in for `signal.signal`."""

    def set(self, number, handler):
        before = self.get(number, signal.SIG_DFL)
        self[number] = handler
        return before


class SignalTest(unittest.TestCase):
    def setUp(self):
        self.handlers = Handlers({s: "own" for s in ALL})

    def test_the_first_signal_interrupts_and_later_ones_are_ignored(self):
        for number in ALL:
            with self.assertRaises(KeyboardInterrupt):
                with guard.interrupts(self.handlers.set):
                    try:
                        self.handlers[number](number, None)
                    finally:
                        self.assertEqual(dict(self.handlers), {s: signal.SIG_IGN for s in ALL})
            self.assertEqual(dict(self.handlers), {s: "own" for s in ALL})

    def test_a_signal_the_caller_ignores_stays_ignored(self):
        self.handlers[signal.SIGHUP] = signal.SIG_IGN  # nohup
        with guard.interrupts(self.handlers.set):
            self.assertEqual(self.handlers[signal.SIGHUP], signal.SIG_IGN)
            self.assertTrue(callable(self.handlers[signal.SIGTERM]))
        self.assertEqual(self.handlers[signal.SIGHUP], signal.SIG_IGN)

    def test_held_ignores_all_and_restores_even_after_an_error(self):
        with self.assertRaises(ValueError):
            with guard.held(self.handlers.set):
                self.assertEqual(dict(self.handlers), {s: signal.SIG_IGN for s in ALL})
                raise ValueError
        self.assertEqual(dict(self.handlers), {s: "own" for s in ALL})

    def test_a_handler_python_did_not_install_is_restored_to_the_default(self):
        self.handlers[signal.SIGTERM] = None
        with guard.held(self.handlers.set):
            pass
        self.assertEqual(self.handlers[signal.SIGTERM], signal.SIG_DFL)


    def test_handlers_are_as_they_were_however_it_ends(self):
        """Normally, by an error, and with a signal at any point while they are put back."""
        def during(context, hit, body_raises):
            """(handlers afterwards, changes made on the way in, changes in all)"""
            handlers = Handlers({signal.SIGINT: "a", signal.SIGTERM: None, signal.SIGHUP: signal.SIG_IGN})
            changes, entered = [0], 0

            def change(number, handler):
                changes[0] += 1
                ours = [h for h in handlers.values() if callable(h)]
                before = handlers.set(number, handler)
                if changes[0] == hit:
                    if ours:
                        ours[0](signal.SIGTERM, None)
                    else:
                        raise KeyboardInterrupt  # from a handler of the caller's
                return before

            try:
                with context(change):
                    entered = changes[0]
                    if body_raises:
                        raise ValueError
            except (KeyboardInterrupt, ValueError):
                pass
            return dict(handlers), entered, changes[0]

        want = {signal.SIGINT: "a", signal.SIGTERM: signal.SIG_DFL, signal.SIGHUP: signal.SIG_IGN}
        for context in (guard.interrupts, guard.held):
            for body_raises in (False, True):
                got, entered, last = during(context, 0, body_raises)
                self.assertEqual(got, want)
                self.assertEqual(last - entered, 3)
                for hit in range(entered + 1, last + 1):
                    self.assertEqual(during(context, hit, body_raises)[0], want, (context, hit))

    def test_signals_are_blocked_while_handlers_change_and_not_in_the_body(self):
        def blocked():
            return set(signal.pthread_sigmask(signal.SIG_BLOCK, ())) >= set(ALL)

        def change(number, handler):
            self.assertTrue(blocked())
            return self.handlers.set(number, handler)

        for context in (guard.interrupts, guard.held):
            with context(change):
                self.assertFalse(blocked())
            self.assertFalse(blocked())

    def test_a_signal_during_the_last_change_is_not_lost(self):
        armed = []

        def change(number, handler):
            before = self.handlers.set(number, handler)
            if armed:
                armed.pop()(signal.SIGTERM, None)
            return before

        with self.assertRaises(KeyboardInterrupt):
            with guard.interrupts(change):
                armed.append(self.handlers[signal.SIGTERM])
        self.assertEqual(dict(self.handlers), {s: "own" for s in ALL})


class QuietTest(unittest.TestCase):
    def test_a_closed_stream_is_not_an_error_but_anything_else_is(self):
        for error, passes in ((BrokenPipeError, True), (ValueError, True), (TypeError, False)):
            def say(line):
                raise error()

            if passes:
                guard.quiet(say)("x")
            else:
                with self.assertRaises(TypeError):
                    guard.quiet(say)("x")


class LockTest(unittest.TestCase):
    def test_a_second_holder_is_refused_until_the_first_lets_go(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "run" / "kbench.lock"
            first = guard.take_lock(path)
            # A started daemon must not keep the lock.
            self.assertFalse(os.get_inheritable(first))
            with self.assertRaises(BlockingIOError):
                guard.take_lock(path)
            os.close(first)
            os.close(guard.take_lock(path))


if __name__ == "__main__":
    unittest.main()
