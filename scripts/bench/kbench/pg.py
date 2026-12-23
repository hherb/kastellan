"""The benchmark's own Postgres cluster: starting, stopping, and a few statements.

`kastellan-db-init` (`db/src/bin/kastellan-db-init.rs`) creates it.

Every client call names the cluster's socket directory and inherits no `PG*` variable, so
nothing here can end up on the live cluster. Dropping a database asks the server first
which data directory it serves, and refuses if it is not the benchmark's.
"""
from __future__ import annotations

import os
import subprocess
import time
from pathlib import Path
from typing import Mapping, Optional

from .procs import proc_exe

PROGRAMS = ("initdb", "pg_ctl", "psql", "createdb", "dropdb")
_MARKER_DB = "kbench"
_TIMEOUT_S = 60
_CTL_TIMEOUT_S = 120
# How long `stop` waits for a server that has a pid file but does not answer, and for one answer.
ANSWER_WAIT_S = 30
_ANSWER_TIMEOUT_S = 10
_MARKER_SQL = """CREATE TABLE IF NOT EXISTS marker (world_key text NOT NULL, started timestamptz NOT NULL);
BEGIN;
DELETE FROM marker;
INSERT INTO marker VALUES (:'key', now());
COMMIT;
"""


class PgError(Exception):
    """A Postgres program failed, or the server is not the benchmark's."""


class OtherServer(PgError):
    """A server answered on our socket, but it serves another data directory."""


def clean_env(env: Mapping[str, str]) -> dict:
    """What programs outside Kastellan run with: who the user is, and nothing else."""
    out = {name: env[name] for name in ("HOME", "USER") if name in env}
    out.update({"PATH": "/usr/bin:/bin", "LANG": "C.UTF-8"})
    return out


def missing_programs(bindir: Path) -> list:
    return [name for name in PROGRAMS if not (bindir / name).is_file()]


class Cluster:
    """`run` is `subprocess.run`-shaped; every program goes through it."""

    def __init__(self, data: Path, sockets: Path, bindir: Path, run, env: Mapping[str, str]):
        if not sockets.is_absolute():
            raise PgError("the socket directory {} is not absolute; Postgres would read it as a "
                          "host name".format(sockets))
        self._data, self._sockets, self._bin, self._run = data, sockets, bindir, run
        self._env = clean_env(env)

    def _checked(self, argv: list, stdin: str = "", timeout: int = _TIMEOUT_S) -> str:
        name = Path(str(argv[0])).name
        try:
            done = self._run([str(a) for a in argv], input=stdin, capture_output=True, text=True,
                             env=self._env, timeout=timeout)
        except subprocess.TimeoutExpired:
            raise PgError("{}: no end within {} seconds".format(name, timeout)) from None
        if done.returncode != 0:
            raise PgError("{}: {}".format(name, (done.stderr or done.stdout).strip() or "failed"))
        return done.stdout

    def _client(self, name: str, *args: str, stdin: str = "", timeout: int = _TIMEOUT_S) -> str:
        return self._checked([self._bin / name, "-h", self._sockets, "-w"] + list(args), stdin, timeout)

    def _ctl(self, *args) -> None:
        self._checked([self._bin / "pg_ctl", "-D", self._data] + list(args), timeout=_CTL_TIMEOUT_S)

    def init(self, program: Path) -> None:
        """Create the cluster with `kastellan-db-init`, which leaves an existing one's data alone."""
        self._checked([program, "--data-dir", self._data, "--bin-dir", self._bin,
                       "--username", self._env["USER"]])

    def running(self) -> bool:
        """Whether our server answers on our socket.

        Not `pg_ctl status`: it trusts the pid in `postmaster.pid`, which after a crash or a
        reboot may be any process of this user.
        """
        if not self._data.is_dir():
            return False
        try:
            self.check()
        except PgError:
            return False
        return True

    def start(self, log: Path) -> bool:
        """True if it was started, False if it ran already."""
        started = not self.running()
        if started:
            self._ctl("-l", log, "-w", "start")
        self.check()
        return started

    def state(self) -> str:
        """For `status`: a server that does not answer is not the same as none."""
        if self.running():
            return "running"
        if self._pid_file().exists():
            return "does not answer, but postmaster.pid is present; a server may still be running"
        return "not running"

    def _pid_file(self) -> Path:
        return self._data / "postmaster.pid"

    def _dead_pid(self, exe) -> Optional[int]:
        """The pid in `postmaster.pid` if no such process runs; None if one does, or if that is not clear."""
        try:
            first = self._pid_file().read_text(encoding="ascii").split("\n")[0].strip()
            pid = abs(int(first))  # a server in single-user mode writes it with a minus
            return pid if pid > 1 and exe(pid) is None else None
        except (OSError, ValueError):
            return None

    def stop(self, say=lambda line: None, sleep=time.sleep, now=time.monotonic, exe=proc_exe) -> str:
        """Stop the server; what was done, in words.

        `pg_ctl stop` signals the pid in `postmaster.pid` whoever that is, so it is run only
        right after our own server has answered. One that is still starting gets some time to;
        PgError if there may be a server that could not be stopped. After a crash the file names a
        process that is gone: seen twice, a second apart and with no answer in between, that is enough.
        """
        if not self._data.is_dir():
            return "not running"
        deadline = now() + ANSWER_WAIT_S
        waiting, dead = False, None
        while True:
            try:
                self.check(timeout=_ANSWER_TIMEOUT_S)
                break
            except OtherServer as error:
                raise PgError("{}; nothing was signalled".format(error)) from None
            except PgError:
                if not self._pid_file().exists():
                    return "not running"
            before, dead = dead, self._dead_pid(exe)
            if dead is not None and dead == before:
                return "not running (stale postmaster.pid)"
            if now() >= deadline:
                raise PgError("a server may still be running on {}: postmaster.pid is present but nobody "
                              "answers; nothing was signalled; run `kbench down` again".format(self._data))
            if not waiting:
                say("waiting up to 40 seconds for an answer; interrupts wait")
                waiting = True
            sleep(1)
        say("stopping, which can take 2 minutes; interrupts wait")
        self._ctl("-w", "-m", "fast", "stop")
        return "stopped"

    def check(self, timeout: int = _TIMEOUT_S) -> None:
        """Refuse a server that serves any other data directory."""
        found = self._psql("postgres", "SHOW data_directory;", {}, timeout).strip()
        if not os.path.isabs(found) or os.path.realpath(found) != os.path.realpath(str(self._data)):
            raise OtherServer("refusing to go on: the server at {} serves {!r}, not {}".format(
                self._sockets, found, self._data))

    def sql(self, database: str, text: str, **variables: str) -> str:
        """Run statements; `:'name'` in the text is the quoted value of a variable."""
        return self._psql(database, text, variables, _TIMEOUT_S)

    def _psql(self, database: str, text: str, variables: dict, timeout: int) -> str:
        args = ["-X", "-q", "-A", "-t", "-v", "ON_ERROR_STOP=1", "-d", database]
        for name, value in variables.items():
            args += ["-v", "{}={}".format(name, value)]
        return self._client("psql", *args, stdin=text, timeout=timeout)

    def exists(self, database: str) -> bool:
        return bool(self.sql("postgres", "SELECT 1 FROM pg_database WHERE datname = :'name';",
                             name=database).strip())

    def create(self, database: str) -> None:
        self._client("createdb", database)

    def drop(self, database: str) -> None:
        self.check()
        self._client("dropdb", "--if-exists", database)

    def set_marker(self, world_key: str) -> None:
        """Record which world this instance holds, in place of any earlier record."""
        self.check()
        if not self.exists(_MARKER_DB):
            self.create(_MARKER_DB)
        self.sql(_MARKER_DB, _MARKER_SQL, key=world_key)

    def marker(self) -> Optional[str]:
        """The world key `set_marker` recorded; None without a server, a table or a row."""
        if not self.running():
            return None
        try:
            return self.sql(_MARKER_DB, "SELECT world_key FROM marker;").strip() or None
        except PgError:
            return None
