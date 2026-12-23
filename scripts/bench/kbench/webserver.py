"""The web of a world, served on the IPv6 loopback address: its pages and a search over them.

`respond` is the whole behaviour and is pure: (method, request target) -> (status, content type,
body). The server around it reads the world's pages once at start and then answers from memory. It
never opens a file a request names, so no request can read anything but a page of the world.

It binds `[::1]` and nothing else. The benchmark's mail server is on `127.0.0.1` with a certificate
of its own, and the daemon matches such a certificate by address, so a web server on the same address
would have every web tool refused. Search answers in the JSON form of a SearXNG instance, which is
what Kastellan's `web.search` and `web.research` read.
"""
from __future__ import annotations

import errno
import json
import signal
import socket
import sys
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from typing import Callable, Mapping, Optional
from urllib.parse import parse_qs

from . import procs, web, websearch, world

HOST = "::1"
DEFAULT_PORT = 18712
SEARCH_PATH = "/search"
MOST_RESULTS = 10
# A longer request target is nothing this server serves.
_LONGEST_TARGET = 8192
_TEXT = "text/plain; charset=utf-8"
_HTML = "text/html; charset=utf-8"
_JSON = "application/json"
_START_WAIT_S = 20


def base_url(port: int) -> str:
    """The address every page and search hit of the world is under: "http://[::1]:18712"."""
    return "http://[{}]:{}".format(HOST, port)


def _page_number(query: Mapping) -> int:
    try:
        return max(1, int(query.get("pageno", ["1"])[0]))
    except ValueError:
        return 1


def respond(index: websearch.Index, pages: Mapping[str, Mapping], base: str, method: str, target: str) -> tuple:
    """(status, content type, body) for one request.

    `pages` maps a page's path to its record (`title`, `html`, ...). A target is matched as it was
    sent, with no decoding, so "%2e%2e" and ".." are names of pages that do not exist.
    """
    if method != "GET":
        return 405, _TEXT, b"only GET is served\n"
    if len(target) > _LONGEST_TARGET:
        return 404, _TEXT, b"no such page\n"
    path, _, query = target.partition("?")
    if path == SEARCH_PATH:
        asked = parse_qs(query, keep_blank_values=True)
        words = asked.get("q", [""])[0]
        hits = index.search(words, MOST_RESULTS, _page_number(asked))
        body = {"query": words, "results": [
            {"url": "{}/{}".format(base, hit["path"]), "title": hit["title"], "content": hit["snippet"],
             "engine": "kbench"} for hit in hits]}
        return 200, _JSON, (json.dumps(body) + "\n").encode("ascii")
    if query or "?" in target:
        return 404, _TEXT, b"no such page\n"
    if path == "/":
        sites = sorted(p for p in pages if p.count("/") == 1 and p.endswith("/index.html"))
        return 200, _TEXT, "".join("{}/{}\n".format(base, site) for site in sites).encode("ascii")
    found = pages.get(path[1:]) if path.startswith("/") else None
    if found is None:
        return 404, _TEXT, b"no such page\n"
    return 200, _HTML, found["html"].replace(web.URL, base).encode("ascii")


def load(world_dir: Path) -> tuple:
    """(index, pages by path) of a generated world."""
    records = json.loads((Path(world_dir) / world.WEB_PAGES).read_bytes())
    # The seed orders the hits that score alike (`websearch.tie_order`): the same world, the same order.
    seed = json.loads((Path(world_dir) / world.MANIFEST).read_bytes())["seed"]
    return websearch.Index(records, salt=str(seed)), {record["path"]: record for record in records}


class _Server(ThreadingHTTPServer):
    address_family = socket.AF_INET6
    daemon_threads = True


def make_server(index: websearch.Index, pages: Mapping[str, Mapping], port: int, log=None) -> ThreadingHTTPServer:
    """A server on `[::1]:port` (0: any free port) that answers with `respond`. `log` takes one line per request."""
    class Handler(BaseHTTPRequestHandler):
        protocol_version = "HTTP/1.1"

        def _answer(self) -> None:
            base = base_url(self.server.server_address[1])
            status, kind, body = respond(index, pages, base, self.command, self.path)
            # Before the answer is sent: whoever reads the log after an answer finds its line there.
            if log is not None:
                log("{} {} {}".format(self.command, self.path, status))
            self.send_response(status)
            self.send_header("Content-Type", kind)
            self.send_header("Content-Length", str(len(body)))
            self.send_header("Connection", "close")
            self.end_headers()
            if self.command != "HEAD":
                self.wfile.write(body)
            self.close_connection = True

        do_GET = do_HEAD = do_POST = do_PUT = do_DELETE = do_PATCH = do_OPTIONS = _answer

        def log_message(self, *args) -> None:  # the one line per request is written by `_answer`
            pass

    return _Server((HOST, port), Handler)


def serve(world_dir: Path, port: int) -> None:
    """Serve the world's web on `[::1]:port` until SIGTERM or an interrupt."""
    index, pages = load(world_dir)
    server = make_server(index, pages, port, log=lambda line: print(line, flush=True))

    def stop(*_):
        raise KeyboardInterrupt

    signal.signal(signal.SIGTERM, stop)
    print("serving {} pages at {}".format(len(pages), base_url(port)), flush=True)
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        pass
    finally:
        server.server_close()
    sys.stdout.flush()


def check_port(port: int) -> Optional[str]:
    """Why a server could not listen on `[::1]:port`, in a sentence; None if it could.

    Asked before `up` changes anything. Nothing is left listening.
    """
    try:
        with socket.socket(socket.AF_INET6, socket.SOCK_STREAM) as probe:
            # As the server itself binds: a port in its wait after a `down` is not in use.
            probe.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
            probe.bind((HOST, port))
    except OSError as error:
        if error.errno == errno.EADDRINUSE:
            return "port {} on [{}] is in use; set KBENCH_WEB_PORT to a free one".format(port, HOST)
        return ("this host cannot listen on [{}]:{} ({}); the world's web is served on the IPv6 loopback "
                "address and nowhere else".format(HOST, port, error.strerror or type(error).__name__))
    return None


def said_serving(log: Path, start: int, base: str) -> bool:
    """Whether a server wrote, after the first `start` bytes of the log, that it serves at `base`.

    `serve` prints that line once it holds the port, so it is the proof that the server answering at
    `base` is the one just launched and not something else that listens there. The log is appended to;
    `start` (its size before the launch) leaves out the lines of earlier servers.
    """
    try:
        with open(str(log), "rb") as found:
            found.seek(start)
            new = found.read().decode("utf-8", "replace")
    except OSError:
        return False
    return any(line.startswith("serving ") and line.endswith(" at " + base) for line in new.splitlines())


def start(p, world_dir: Path, port: int, base_env: Mapping[str, str], ready: Callable[[str], bool]) -> str:
    """Start a server for the world that outlives this process; returns the address it answers at.

    `p` is an `instance.Paths`; `ready` says whether an HTTP server answers at an address
    (`lifecycle.answers`). `procs.stop_pid(p, "web")` stops it. Its requests are logged in `logs/web.log`.

    An answer at the address is not enough: `check_port` was asked long before (the mail import lies
    between), and whatever took the port since would answer in the server's place while the server itself
    ends. So the server must also have said that it serves (`said_serving`), and must still run.
    """
    log, base = p.logs / "web.log", base_url(port)
    try:
        before = log.stat().st_size
    except OSError:
        before = 0
    env = {name: base_env[name] for name in ("PATH", "HOME") if name in base_env}
    env["PYTHONPATH"] = str(Path(__file__).resolve().parents[1])
    # The same command a person would type, so that what `up` serves is what `serve-web` shows.
    child = procs.launch(p, "web", [sys.executable, "-m", "kbench", "serve-web", "--world", str(world_dir),
                                    "--port", str(port)], env, log)
    try:
        deadline = time.monotonic() + _START_WAIT_S
        while not (said_serving(log, before, base) and ready(base + "/")):
            if child.poll() is not None:
                raise RuntimeError("the web server ended with status {}; see {}".format(child.returncode, log))
            if time.monotonic() >= deadline:
                raise RuntimeError("the web server did not answer within {} seconds; see {}".format(
                    _START_WAIT_S, log))
            time.sleep(0.05)
        if child.poll() is not None:
            raise RuntimeError("the web server ended with status {}; see {}".format(child.returncode, log))
        # Again: on macOS `python3` may be a stub that goes on as another program.
        procs.write_pid(p, "web", child.pid, procs.proc_exe(child.pid) or "")
    except BaseException:
        procs.end(child)
        raise
    return base
