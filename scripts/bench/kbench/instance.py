"""Where the benchmark's own Kastellan instance lives, and how it is set up.

The operator's live instance runs on the same machine, so what would mix the two is refused:
a home or a results directory among the live ones, a setting that names another instance, a
signal to a process this tool did not start. Starting and stopping are in `lifecycle`.

The names of programs and variables are the daemon's (`tests/test_mirrors.py` pins them). Under `core/src/`:
`workspace.rs`, `audit_mirror.rs`, `main.rs`, `main/bootstrap.rs`, `workers/mail.rs`,
`worker_lifecycle/force_route.rs`, and `bin/kastellan-cli/common.rs` for the CLI. The live directories
follow `workers/interpreter_deps/root.rs`. The web tools' programs and variables are named in `workers/web_fetch.rs`,
`workers/web_search.rs` and `workers/web_research.rs`, and the declared local endpoints are read in
`net-classify/src/local_endpoint.rs`. The Python tool's program, its switch and the places the daemon
looks for an interpreter in are those of `workers/python_exec.rs`.
"""
from __future__ import annotations

import glob
import hashlib
import json
import os
import re
import subprocess
import sys
from dataclasses import dataclass, fields
from pathlib import Path
from typing import Mapping, Optional

from . import pg
from .procs import (  # noqa: F401 - part of this module's interface
    StopError, private_home, proc_exe, proc_start, replace_file, stop_pid, write_pid,
)

# The live instance's directories, relative to HOME: those the daemon calls sensitive in
# `core/src/workers/interpreter_deps/root.rs` (`guard_interpreter_root`), and the live localmail's.
_LIVE = (".local/share/kastellan", ".config/kastellan", ".config/localmail", ".local/state/kastellan",
         ".local/lib/kastellan", ".kastellan")
# The one place under a live directory that may be written: the benchmark's results.
_RUNS = ".local/state/kastellan/bench"

_PASS_THROUGH = ("HOME", "USER", "PATH", "XDG_RUNTIME_DIR", "DBUS_SESSION_BUS_ADDRESS")
_SETTING_KEY = re.compile(r"KASTELLAN_LLM_[A-Z0-9_]+|KASTELLAN_PLANNER_MODE")
_REQUIRED_BINARIES = ("kastellan", "kastellan-cli", "kastellan-db-init", "kastellan-worker-mail",
                      "kastellan-worker-egress-proxy", "kastellan-worker-web-fetch",
                      "kastellan-worker-web-search", "kastellan-worker-web-research",
                      "kastellan-worker-python-exec")
# Where the daemon looks for the interpreter of its Python tool, in its order (`PYTHON_CANDIDATES`).
# On a Mac `/usr/bin/python3` is left out on purpose: it is a shim that cannot run inside the sandbox.
_PYTHON = {
    "linux": ("/usr/bin/python3", "/usr/local/bin/python3"),
    "darwin": ("/opt/homebrew/bin/python3", "/usr/local/bin/python3",
               "/Library/Developer/CommandLineTools/usr/bin/python3"),
}
# Where the world's web is served: the IPv6 loopback address, which no other service of the benchmark
# uses, at this port unless KBENCH_WEB_PORT names another. (`webserver` listens there; a test holds
# the two together.)
_WEB_HOST = "[::1]"
_WEB_PORT = 18712
_WEB_SEARCH = "/search"
_PG_DIRS = ("/usr/lib/postgresql/*/bin", "/opt/homebrew/opt/postgresql@*/bin")


class IsolationError(Exception):
    """A path that would put the benchmark among the live instance's files."""


class SettingsError(Exception):
    """A settings file, or a setting, that the benchmark will not use."""


@dataclass(frozen=True)
class Paths:
    home: Path
    bin: Path
    pg_data: Path
    pg_sockets: Path
    state: Path
    artifacts: Path
    workspace: Path
    prompts: Path
    seeds: Path
    logs: Path
    run: Path
    worlds: Path
    lm: Path
    fastembed: Path
    tap: Path


@dataclass(frozen=True)
class MailEndpoint:
    url: str
    token_file: Path
    ca_file: Path


@dataclass(frozen=True)
class WebEndpoint:
    address: str  # "[::1]:18712": what the daemon is told is a local endpoint
    base: str  # "http://[::1]:18712": every page's address starts with it


def web_port(env: Mapping[str, str]) -> int:
    """The port of the world's web server: KBENCH_WEB_PORT, else 18712."""
    given = env.get("KBENCH_WEB_PORT") or str(_WEB_PORT)
    if not re.fullmatch(r"[0-9]{4,5}", given) or not 1024 <= int(given) <= 65535:
        raise SettingsError("KBENCH_WEB_PORT is {!r}, not a port from 1024 to 65535".format(given))
    return int(given)


def web_endpoint(port: int) -> WebEndpoint:
    address = "{}:{}".format(_WEB_HOST, port)
    return WebEndpoint(address, "http://" + address)


def python_candidates(platform: str = sys.platform) -> tuple:
    """The paths the daemon tries for its Python tool's interpreter on this kind of host, in its order."""
    return _PYTHON["darwin" if platform == "darwin" else "linux"]


def python_interpreter(exists=os.path.isfile, platform: str = sys.platform) -> Optional[str]:
    """The interpreter the daemon will take for its Python tool; None on a host that has none.

    Without one the daemon starts and leaves the tool out, so `up` asks here first.
    """
    for path in python_candidates(platform):
        if exists(path):
            return path
    return None


def _absolute(path: Path) -> Path:
    # Not `os.path.abspath`: collapsing ".." as text goes wrong after a symlink.
    return path if path.is_absolute() else Path.cwd() / path


def paths(env: Mapping[str, str]) -> Paths:
    """The layout under KBENCH_HOME, else under $HOME. Creates nothing. IsolationError with neither."""
    given = env.get("KBENCH_HOME")
    home = _absolute(Path(given)) if given else _user_home(env) / ".local" / "share" / "kastellan-bench"
    plain = ("bin", "state", "artifacts", "workspace", "prompts", "seeds", "logs", "run", "worlds", "lm",
             "fastembed", "tap")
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


def assert_not_source(p: Paths, repo: Path) -> None:
    """Refuse a home whose prompts or seeds are the repository's: `up` replaces both directories."""
    for source in (repo / "prompts", repo / "seeds"):
        for path in (p.prompts, p.seeds):
            here, there = _parts(path), _parts(source)
            if _inside(here, there) or _inside(there, here):
                raise IsolationError("{} overlaps the source directory {}; set KBENCH_HOME to a directory "
                                     "of its own".format(path, source))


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
               base_env: Mapping[str, str], model: Optional[str], web: Optional[WebEndpoint] = None) -> dict:
    """The benchmark daemon's whole environment. Nothing else is inherited.

    With `web`, the daemon's three web tools get the world's web and nothing else: the server is declared
    a local endpoint (so plain http to it is allowed, and only to it), and both search tools are given
    its search address. No allowlist row exists, so no page of the real web can be fetched.

    The Python tool is always on, in its default form: its own sandbox, the host's interpreter, the
    standard library only and no network. A settings file cannot turn it off (`_check_key`), so two runs
    of one world never differ in the tools the model is offered.

    The daemon's clock is in UTC on every host. Every prompt names the current time with its zone, and
    a question that asks for "my" date (`knowledge.preference`) is answered from the user's home zone,
    which only a memory line gives. With the host's zone in the prompt instead, a model that ignores
    its memory would be right on a host that happens to lie in the zone of the world.
    """
    env = cli_env(p, base_env)
    env.update({
        "KASTELLAN_STATE_DIR": str(p.state),
        "KASTELLAN_ARTIFACTS_ROOT": str(p.artifacts),
        # Where `core/src/workspace.rs` makes a task's scratch directories; by default in ~/.kastellan.
        "KASTELLAN_WORKSPACE_ROOT": str(p.workspace),
        "KASTELLAN_PROMPTS_DIR": str(p.prompts),
        "KASTELLAN_L0_RULES_FILE": str(p.seeds / "memory" / "l0_meta_rules.toml"),
        "KASTELLAN_EGRESS_FORCE_ROUTING": "1",
        "KASTELLAN_PYTHON_EXEC_ENABLE": "1",
        # The daemon tells the planner the time in this zone (`core/src/main.rs`); unset, it is the
        # host's. A world's dates are counted in UTC, and so is its day.
        "KASTELLAN_TIMEZONE": "UTC",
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
    if web is not None:
        env["KASTELLAN_WEB_LOCAL_ENDPOINTS"] = json.dumps([web.address])
        env["KASTELLAN_WEB_SEARCH_ENDPOINT"] = web.base + _WEB_SEARCH
        env["KASTELLAN_WEB_RESEARCH_ENDPOINT"] = web.base + _WEB_SEARCH
    for key, value in env.items():
        if "\n" in value or "\0" in value:
            raise SettingsError("the value of {} holds a newline or a NUL character".format(key))
    return env


def pg_bin_dir(env: Mapping[str, str], run=subprocess.run, patterns=_PG_DIRS) -> Path:
    """The directory of the Postgres server programs."""
    if env.get("KBENCH_PG_BIN"):
        return Path(env["KBENCH_PG_BIN"])
    try:
        found = run(["pg_config", "--bindir"], capture_output=True, text=True, timeout=10)
    except (OSError, subprocess.TimeoutExpired):
        found = None
    if found is not None and found.returncode == 0 and found.stdout.strip():
        return Path(found.stdout.strip())
    dirs = [Path(d) for pattern in patterns for d in glob.glob(pattern)]
    dirs = [d for d in dirs if (d / "pg_ctl").is_file()]
    if not dirs:
        raise FileNotFoundError("no Postgres server programs found; set KBENCH_PG_BIN to the "
                                "directory that holds pg_ctl")
    return max(dirs, key=lambda d: [int(n) for n in re.findall(r"\d+", d.parent.name)])


def built_binaries(src: Path) -> dict:
    """File name -> path of the programs in a build directory; FileNotFoundError if one is lacking."""
    if not src.is_dir():
        raise FileNotFoundError("{} does not exist; run `bash scripts/build-release.sh`".format(src))
    found = {entry.name: entry for entry in src.iterdir()
             if entry.name.startswith("kastellan") and "." not in entry.name
             and entry.is_file() and entry.stat().st_mode & 0o111}
    missing = [name for name in _REQUIRED_BINARIES if name not in found]
    if missing:
        raise FileNotFoundError("{} lacks {}; build with scripts/build-release.sh".format(
            src, ", ".join(missing)))
    return found


def copy_binaries(src: Path, dst: Path) -> dict:
    """Copy the built programs into `dst`; returns file name -> sha256 of what was written."""
    found = built_binaries(src)
    dst.mkdir(parents=True, exist_ok=True)
    dst.chmod(0o755)
    digests = {}
    for name in sorted(found):
        data = found[name].read_bytes()
        replace_file(dst / name, data, 0o755)
        digests[name] = hashlib.sha256(data).hexdigest()
    return digests


def live_config_dir(env: Mapping[str, str]) -> Path:
    return _user_home(env) / ".config" / "kastellan"


def cluster(p: Paths, run, env: Mapping[str, str]) -> pg.Cluster:
    return pg.Cluster(p.pg_data, p.pg_sockets, pg_bin_dir(env, run=run), run, env)


def marker(p: Paths, run, env: Mapping[str, str] = os.environ) -> Optional[str]:
    """The key of the world the running instance holds; None if there is none."""
    return cluster(p, run, env).marker()


def __getattr__(name: str):
    """`up` and `down` by the names the rest of the tool uses. Late, because `lifecycle` imports this."""
    if name in ("up", "down"):
        from . import lifecycle
        return getattr(lifecycle, name)
    raise AttributeError("module {!r} has no attribute {!r}".format(__name__, name))
