"""The benchmark's own mail server: a second localmail that holds one generated world.

The operator's localmail runs on the same machine, and the program reads that one's
configuration unless told otherwise. So every invocation goes through `command`.
"""
from __future__ import annotations

import json
import os
import re
import secrets
import shutil
import socket
import ssl
import subprocess
import time
import urllib.error
import urllib.request
from pathlib import Path
from typing import Mapping, Optional
from urllib.parse import quote

from . import instance, pg, procs
from .world import BOXES

_HOST = "127.0.0.1"
_PORT = 18743
_ACCOUNT = "bench-archive"
_ADMIN = "bench-admin"
_KEY_NAME = "kastellan-bench"  # what localmail lists the API key under; the key itself is only in its file
_FINISHED = "finished.json"
_WORLD_KEY = re.compile(r"[a-z0-9]+(-[a-z0-9]+)*")
# What `search-status` must show at zero before the mailbox answers as it always will.
_DRAINED = ("chunks_pending", "blobs_pending", "failed_embeddings", "failed_extractions")
_SERVE_WAIT_S = 60
_PORT_WAIT_S = 5
_TIMEOUT_S = 120
# These work through the whole mailbox.
_LONG_TIMEOUT_S = 3600
_LONG = ("import", "extract-backfill", "embed-backfill")


class MailError(Exception):
    """The benchmark mail server could not be set up."""


def parse_status(text: str) -> dict:
    """The counters `localmail search-status` prints. A value that is no number is left out."""
    found = {}
    for line in text.splitlines():
        words = line.split()
        if len(words) == 2 and re.fullmatch(r"[0-9]+", words[1]):
            found[words[0]] = int(words[1])
    return found


def ready(status: dict, expect_messages: int) -> list:
    """What keeps the mailbox from being complete and searchable; empty means nothing."""
    problems = []
    if status.get("messages_total") != expect_messages:
        problems.append("messages_total is {}, not {}".format(status.get("messages_total"), expect_messages))
    # A counter that is absent is a problem, not a zero.
    problems += ["{} is {}, not 0".format(name, status.get(name)) for name in _DRAINED
                 if status.get(name) != 0]
    if status.get("blobs_gave_up"):
        problems.append("blobs_gave_up is {}, not 0".format(status["blobs_gave_up"]))
    total, done = status.get("attachment_chunks_total"), status.get("attachment_chunks_embedded")
    if total is not None and total != done:
        problems.append("attachment_chunks_embedded is {} of {}".format(done, total))
    return problems


def database(world_key: str) -> str:
    if not _WORLD_KEY.fullmatch(world_key):
        raise MailError("{!r} is not a world name".format(world_key))
    return "lm_" + world_key.replace("-", "_")


def dsn(p, world_key: str, user: str) -> str:
    return "postgresql:///{}?host={}&user={}".format(
        database(world_key), quote(str(p.pg_sockets), safe=""), quote(user, safe=""))


def config_toml(p, world_key: str, dsn: str, keys: tuple) -> str:
    """localmail's configuration. Each section replaces a default that reaches outside the home."""
    here = p.lm / world_key

    def text(value) -> str:
        return json.dumps(str(value), ensure_ascii=False)

    return "\n".join([
        "[database]", "dsn = " + text(dsn),
        "[attachments]", "root = " + text(here / "attachments"),
        "[secrets]", 'backend = "file"', "file_path = " + text(here / "secrets.json"),
        "[serve]", "supervise_daemon = false", "runtime_dir = " + text(here / "run"),
        "session_signing_key = " + text(keys[0]), "state_signing_key = " + text(keys[1]),
        "[imports]", "roots = [{}]".format(text(p.worlds / world_key / "mail")),
        "[search]", "fastembed_cache_dir = " + text(p.fastembed),
        "[mcp]", "enabled = false", ""])


def program(env: Mapping[str, str]) -> Path:
    given = env.get("KBENCH_LOCALMAIL_BIN")
    return Path(given) if given else Path(env["HOME"]) / "src" / "localmail" / ".venv" / "bin" / "localmail"


def port(env: Mapping[str, str]) -> int:
    given = env.get("KBENCH_MAIL_PORT") or str(_PORT)
    if not re.fullmatch(r"[0-9]{4,5}", given) or not 1024 <= int(given) <= 65535:
        raise MailError("KBENCH_MAIL_PORT is {!r}, not a port from 1024 to 65535".format(given))
    return int(given)


def command(p, config: Path, env: Mapping[str, str], args: list) -> tuple:
    """(argv, environment) of a localmail call: the only way this tool runs the program."""
    home, real = os.path.realpath(str(p.home)), os.path.realpath(str(config))
    if not real.startswith(home + os.sep):
        raise MailError("refusing a localmail config outside {}: {}".format(p.home, config))
    clean = pg.clean_env(env)
    clean.update({"HF_HUB_OFFLINE": "1", "PYTHONDONTWRITEBYTECODE": "1", "PYTHONUNBUFFERED": "1",
                  "LOCALMAIL_CONFIG": str(config)})
    return [str(program(env)), "--config", str(config)] + list(args), clean


def _reason(text: str) -> str:
    """The end of an error output, without the lines in which a config error quotes the config."""
    lines = [line for line in text.splitlines()
             if line.strip() and "input_value" not in line and "signing_key" not in line]
    return "\n".join(lines[-8:]) or "no reason given"


def call(p, config: Path, env: Mapping[str, str], run, *args: str, stdin: str = "") -> str:
    """Run one localmail command to its end; its standard output."""
    argv, clean = command(p, config, env, list(args))
    timeout = _LONG_TIMEOUT_S if args[0] in _LONG else _TIMEOUT_S
    try:
        done = run(argv, input=stdin, capture_output=True, text=True, env=clean, timeout=timeout)
    except subprocess.TimeoutExpired:
        raise MailError("localmail {}: no end within {} seconds".format(args[0], timeout)) from None
    if done.returncode != 0:
        # Not the standard output: for one command that is a key.
        raise MailError("localmail {}: {}".format(args[0], _reason(done.stderr)))
    return done.stdout


def finished(directory: Path, manifest: dict) -> bool:
    """Whether the set-up in `directory` ran to its end, for a world of these very bytes."""
    try:
        found = json.loads((directory / _FINISHED).read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return False
    return found == manifest["sha256"]


def mark_finished(directory: Path, manifest: dict) -> None:
    procs.replace_file(directory / _FINISHED, json.dumps(manifest["sha256"]).encode("utf-8"), 0o644)


def fastembed_source(p, env: Mapping[str, str]) -> Optional[Path]:
    """Where to copy the embedding model from; None if the home has it already."""
    if p.fastembed.is_dir():
        return None
    sources = [p.home / "localmail" / "fastembed", Path(env["HOME"]) / ".cache" / "fastembed"]
    source = next((s for s in sources if s.is_dir()), None)
    if source is None:
        raise MailError("no embedding model: neither {} nor {} exists".format(*sources))
    return source


def ensure_fastembed(p, env: Mapping[str, str], say) -> None:
    """The embedding model, copied into the home once."""
    source = fastembed_source(p, env)
    if source is None:
        return
    say("copying the embedding model (about 1.2 GB) from {}".format(source))
    partial = p.fastembed.with_name(p.fastembed.name + ".partial")
    if partial.exists():
        shutil.rmtree(str(partial))
    # The cache links its files among themselves; the links stay links.
    shutil.copytree(str(source), str(partial), symlinks=True)
    os.replace(str(partial), str(p.fastembed))


def wait_port_free(number: int) -> None:
    """MailError if something still listens on the port after a short wait."""
    # `down` returns a moment before the kernel frees the port.
    deadline = time.monotonic() + _PORT_WAIT_S
    while True:
        with socket.socket() as probe:
            if probe.connect_ex((_HOST, number)) != 0:
                return
        if time.monotonic() >= deadline:
            raise MailError("port {} is in use; set KBENCH_MAIL_PORT to a free one".format(number))
        time.sleep(0.2)


def _opener(ca: Path):
    # No proxy: a proxy variable in the caller's environment must not see this traffic.
    return urllib.request.build_opener(
        urllib.request.ProxyHandler({}),
        urllib.request.HTTPSHandler(context=ssl.create_default_context(cafile=str(ca))))


def _serve(p, config: Path, env: Mapping[str, str], ca: Path) -> None:
    """Start the server and wait until it answers. It makes its own certificate when it has none."""
    number, log = port(env), p.logs / "localmail.log"
    wait_port_free(number)
    argv, clean = command(p, config, env, [
        "serve", "--bind", _HOST, "--port", str(number), "--tls-cert", str(ca),
        "--tls-key", str(ca.with_name("key.pem"))])
    child = procs.launch(p, "serve", argv, clean, log)
    try:
        _wait_answer(child, "https://{}:{}/v1/version".format(_HOST, number), ca, log)
        # A wrapper that ran some other program since would never be stopped by `down`.
        if procs.running(p, "serve") is None:
            raise MailError("localmail serve (pid {}) is not the process that was recorded; "
                            "KBENCH_LOCALMAIL_BIN must be the program itself".format(child.pid))
    except BaseException:
        procs.end(child)
        raise


def _wait_answer(child, url: str, ca: Path, log: Path) -> None:
    deadline = time.monotonic() + _SERVE_WAIT_S
    while time.monotonic() < deadline:
        if child.poll() is not None:
            raise MailError("localmail serve ended with status {}; see {}".format(child.returncode, log))
        try:
            if ca.is_file():
                _opener(ca).open(url, timeout=5).close()
                return
        except urllib.error.HTTPError as answer:
            raise MailError("localmail serve answered {} to /v1/version".format(answer.code))
        except (OSError, ssl.SSLError):
            pass  # not listening yet
        time.sleep(0.2)
    raise MailError("localmail serve did not answer within {} seconds; see {}".format(_SERVE_WAIT_S, log))


def _archive_account(url: str, ca: Path, password: str, email: str) -> None:
    opener = _opener(ca)

    def post(path: str, body: dict, headers: dict) -> dict:
        request = urllib.request.Request(url + path, json.dumps(body).encode("utf-8"),
                                         dict(headers, **{"Content-Type": "application/json"}))
        try:
            with opener.open(request, timeout=30) as answer:
                return json.load(answer)
        except urllib.error.HTTPError as refused:
            raise MailError("localmail answered {} to {}".format(refused.code, path))

    token = post("/v1/auth/login", {"username": _ADMIN, "password": password}, {})["token"]
    post("/v1/admin/accounts", {"name": _ACCOUNT, "email_address": email, "auth_method": "archive"},
         {"Authorization": "Bearer " + token})


def setup(p, world_dir: Path, run, env: Mapping[str, str], cluster=None, say=print):
    """Serve the mailbox of a world, importing it first if that was not done to the end before."""
    key, manifest = world_dir.name, json.loads((world_dir / "manifest.json").read_bytes())
    name, here = database(key), p.lm / key
    cluster = cluster or instance.cluster(p, run, env)
    config, token, ca = here / "config.toml", here / "mail-token", here / "tls" / "cert.pem"
    end = instance.MailEndpoint("https://{}:{}".format(_HOST, port(env)), token, ca)

    def lm(subcommand: str, *args: str, stdin: str = "") -> str:
        # The progress line names the subcommand alone, never one of its arguments or its input.
        began = time.monotonic()
        out = call(p, config, env, run, subcommand, *args, stdin=stdin)
        say("localmail {}: {:.1f} s".format(subcommand, time.monotonic() - began))
        return out

    ensure_fastembed(p, env, say)
    exists = cluster.exists(name)
    kept = exists and finished(here, manifest)
    if kept:
        _serve(p, config, env, ca)
    else:
        if exists:
            say("the mailbox {} was not finished, or is of another world; building it again".format(name))
            cluster.drop(name)
        if here.exists():
            shutil.rmtree(str(here))
        here.mkdir(parents=True)
        here.chmod(0o700)
        keys = (secrets.token_urlsafe(48), secrets.token_urlsafe(48))
        text = config_toml(p, key, dsn(p, key, env["USER"]), keys)
        procs.replace_file(config, text.encode("utf-8"), 0o600)
        cluster.create(name)
        # Date filters cut days in the session's time zone.
        cluster.sql(name, "ALTER DATABASE {} SET timezone = 'UTC'".format(name))
        lm("init-db")
        password = secrets.token_urlsafe(24)
        lm("add-api-user", _ADMIN, "--admin", "--password-stdin", stdin=password + "\n")
        _serve(p, config, env, ca)
        email = json.loads((world_dir / "facts.json").read_bytes())["me"]["email"]
        _archive_account(end.url, ca, password, email)
        procs.replace_file(token, lm("add-api-key", _KEY_NAME, "--grant", _ACCOUNT).encode("ascii"), 0o600)
        for box in BOXES:
            counts = lm("import", str(world_dir / "mail" / (box + ".mbox")), "--account", _ACCOUNT,
                        "--kind", "mbox")
            say("{}: {}".format(box, counts.strip()))
        lm("extract-backfill", "--no-progress")
        say("embedding; about nine minutes for 5000 messages")
        lm("embed-backfill", "--no-progress")

    status = parse_status(lm("search-status"))
    problems = ready(status, manifest["distinct_message_ids"])
    if problems:
        raise MailError("the mailbox is not ready: {}. Removing {} makes the next `up` build it "
                        "again.".format("; ".join(problems), here))
    say("mailbox ready: {} messages, nothing pending".format(status["messages_total"]))
    if not kept:
        mark_finished(here, manifest)
    return end
