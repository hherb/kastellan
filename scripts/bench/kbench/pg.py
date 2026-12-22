"""The benchmark's own Postgres cluster: starting, stopping, and a few statements.

Every client call names the cluster's socket directory and inherits no `PG*` variable, so
nothing here can end up on the live cluster. Dropping a database asks the server first
which data directory it serves, and refuses if it is not the benchmark's.
"""
from __future__ import annotations

import os
from pathlib import Path
from typing import Mapping, Optional

_MARKER_DB = "kbench"
_MARKER_SQL = """CREATE TABLE IF NOT EXISTS marker (world_key text NOT NULL, started timestamptz NOT NULL);
BEGIN;
DELETE FROM marker;
INSERT INTO marker VALUES (:'key', now());
COMMIT;
"""


class PgError(Exception):
    """A Postgres program failed, or the server is not the benchmark's."""


def clean_env(env: Mapping[str, str]) -> dict:
    """What programs outside Kastellan run with: who the user is, and nothing else."""
    out = {name: env[name] for name in ("HOME", "USER") if name in env}
    out.update({"PATH": "/usr/bin:/bin", "LANG": "C.UTF-8"})
    return out


class Cluster:
    """`run` is `subprocess.run`-shaped; every program goes through it."""

    def __init__(self, data: Path, sockets: Path, bindir: Path, run, env: Mapping[str, str]):
        if not sockets.is_absolute():
            raise PgError("the socket directory {} is not absolute; Postgres would read it as a "
                          "host name".format(sockets))
        self._data, self._sockets, self._bin, self._run = data, sockets, bindir, run
        self._env = clean_env(env)

    def _program(self, argv: list, stdin: str = ""):
        return self._run([str(a) for a in argv], input=stdin, capture_output=True, text=True, env=self._env)

    def _checked(self, argv: list, stdin: str = "") -> str:
        done = self._program(argv, stdin)
        if done.returncode != 0:
            raise PgError("{}: {}".format(Path(str(argv[0])).name,
                                          (done.stderr or done.stdout).strip() or "failed"))
        return done.stdout

    def _client(self, name: str, *args: str, stdin: str = "") -> str:
        return self._checked([self._bin / name, "-h", self._sockets, "-w"] + list(args), stdin)

    def _ctl(self, *args) -> list:
        return [self._bin / "pg_ctl", "-D", self._data] + list(args)

    def init(self, program: Path) -> None:
        """Create the cluster with `kastellan-db-init`, which leaves an existing one's data alone."""
        self._checked([program, "--data-dir", self._data, "--bin-dir", self._bin,
                       "--username", self._env["USER"]])

    def running(self) -> bool:
        return self._data.is_dir() and self._program(self._ctl("status")).returncode == 0

    def start(self, log: Path) -> bool:
        """True if it was started, False if it ran already."""
        started = not self.running()
        if started:
            self._checked(self._ctl("-l", log, "-w", "start"))
        self.check()
        return started

    def stop(self) -> bool:
        """True if it was stopped, False if it was not running."""
        if not self.running():
            return False
        self._checked(self._ctl("-w", "-m", "fast", "stop"))
        return True

    def check(self) -> None:
        """Refuse a server that serves any other data directory."""
        found = self.sql("postgres", "SHOW data_directory;").strip()
        if not os.path.isabs(found) or os.path.realpath(found) != os.path.realpath(str(self._data)):
            raise PgError("refusing to go on: the server at {} serves {!r}, not {}".format(
                self._sockets, found, self._data))

    def sql(self, database: str, text: str, **variables: str) -> str:
        """Run statements; `:'name'` in the text is the quoted value of a variable."""
        args = ["-X", "-q", "-A", "-t", "-v", "ON_ERROR_STOP=1", "-d", database]
        for name, value in variables.items():
            args += ["-v", "{}={}".format(name, value)]
        return self._client("psql", *args, stdin=text)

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
