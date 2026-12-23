"""A recording reverse proxy between the benchmark's daemon and the model server.

It keeps the body of each chat-completions request and of its answer. It keeps no header: one
may carry a credential. `up --tap` runs it as a process of its own (`python3 -m kbench.tap`).
"""
from __future__ import annotations

import http.client
import itertools
import json
import select
import socket
import sys
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from typing import Mapping
from urllib.parse import urlsplit

from . import procs

_HOST = "127.0.0.1"
_CONNECT_S = 5  # as the router's own
_START_WAIT_S = 20
# These belong to one connection, of which the tap has two. All others pass as they are.
_OF_THE_CONNECTION = {"connection", "keep-alive", "proxy-connection", "te", "trailer", "transfer-encoding",
                      "upgrade"}


def one_line(text: str) -> str:
    """A header name or value with a space in place of each carriage return and each line feed.

    Python's HTTP parser hands a folded value over with its line breaks in it, and writing it out
    again would put a line break inside a header line. RFC 7230 (section 3.2.4) tells a proxy to
    write one or more spaces instead. After this no header line the tap writes can hold a line
    break, whatever the other side sent.

    Two plain `replace` calls on purpose: that is the one form GitHub's code scanning knows as
    the cure for its "HTTP response splitting" finding, so a regular expression here would bring
    the alert back.
    """
    return text.replace("\r", "\n").replace("\n", " ")


def _split(url: str):
    """The parts of a model server's address. The error does not quote it: it may hold a credential."""
    try:
        parts = urlsplit(url)
        if parts.scheme in ("http", "https") and parts.hostname:
            return parts, parts.port or (443 if parts.scheme == "https" else 80)
    except ValueError:
        pass
    raise ValueError("the model server's address is not an http or https URL") from None


def origin(url: str) -> str:
    """Scheme, host and port of an address: no credential, no path."""
    parts, port = _split(url)
    host = "[{}]".format(parts.hostname) if ":" in parts.hostname else parts.hostname
    return "{}://{}:{}".format(parts.scheme, host, port)


def through(url: str, port: int) -> str:
    """The same address, but at the tap."""
    parts, _ = _split(url)
    credential, at, _ = parts.netloc.rpartition("@")
    return parts._replace(scheme="http", netloc="{}{}{}:{}".format(credential, at, _HOST, port)).geturl()


class _Server(ThreadingHTTPServer):
    daemon_threads = True

    def __init__(self, address: tuple, upstream: str, out_dir: Path):
        super().__init__(address, _Tap)
        self.upstream, self.out_dir = upstream, out_dir
        self.numbers = itertools.count(len(list(out_dir.glob("*.json"))) + 1)
        self.lock = threading.Lock()

    def record(self, path: str, status: int, request: bytes, response: bytes) -> None:
        try:
            asked = json.loads(request)
        except ValueError:
            asked = request.decode("utf-8", "replace")
        kept = {"path": path, "status": status, "request": asked, "response": response.decode("utf-8", "replace")}
        with self.lock:
            number = next(self.numbers)
        procs.replace_file(self.out_dir / "{:05d}.json".format(number),
                           json.dumps(kept, ensure_ascii=False).encode("utf-8", "replace"), 0o600)


class _Tap(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    disable_nagle_algorithm = True

    def _forward(self) -> None:
        self.close_connection = True
        if self.headers.get("Transfer-Encoding"):
            self.send_error(411)  # the daemon always gives a length
            return
        length = int(self.headers.get("Content-Length") or 0)
        body = self.rfile.read(length)
        if len(body) < length:
            return
        parts, port = _split(self.server.upstream)
        kind = http.client.HTTPSConnection if parts.scheme == "https" else http.client.HTTPConnection
        upstream = kind(parts.hostname, port, timeout=_CONNECT_S)
        try:
            self._exchange(upstream, body)
        except (OSError, http.client.HTTPException) as error:
            # The connection just ends, as it would without the tap; an answer of our own would
            # be taken for the model server's.
            self.log_error("%s %s: %s", self.command, self.path, type(error).__name__)
        finally:
            upstream.close()

    do_GET = do_POST = _forward

    def _exchange(self, upstream, body: bytes) -> None:
        upstream.connect()
        upstream.sock.settimeout(None)  # how long an answer may take is the daemon's to say
        upstream.putrequest(self.command, self.path, skip_accept_encoding=True)  # it names the new Host
        for name, value in self.headers.items():
            if name.lower() not in _OF_THE_CONNECTION | {"host"}:
                upstream.putheader(one_line(name), one_line(value))
        upstream.endheaders(body or None)
        if self._daemon_left(upstream.sock):
            return  # closing `upstream` tells the model server to stop
        answer = upstream.getresponse()
        size = answer.length  # None: not known beforehand
        self.send_response_only(answer.status, answer.reason)
        for name, value in answer.headers.items():
            if name.lower() not in _OF_THE_CONNECTION:
                self.send_header(one_line(name), one_line(value))
        if size is None:
            self.send_header("Transfer-Encoding", "chunked")
        self.send_header("Connection", "close")
        self.end_headers()
        self._pass_body(answer, size, body)

    def _daemon_left(self, model: socket.socket) -> bool:
        """Wait for the model server to say something; True if the daemon hangs up first."""
        ready, _, _ = select.select([self.connection, model], [], [])
        return model not in ready and self.connection.recv(1, socket.MSG_PEEK) == b""

    def _pass_body(self, answer, size, request: bytes) -> None:
        """Each piece goes on as it comes, except what completes the answer: that waits for the record."""
        kept, got, last = [], 0, b""
        while size is None or got < size:
            piece = answer.read1(65536)
            if not piece:
                break
            kept.append(piece)
            got += len(piece)
            if got == size:
                last = piece
            else:
                self.wfile.write(piece if size is not None else b"%x\r\n%s\r\n" % (len(piece), piece))
        if size is None:
            last = b"0\r\n\r\n"
        elif got < size:
            raise http.client.IncompleteRead(b"", size - got)
        if self.command == "POST" and urlsplit(self.path).path.endswith("/chat/completions"):
            try:
                self.server.record(self.path, answer.status, request, b"".join(kept))
            except OSError as error:  # a full disk must not cost the daemon its answer
                self.log_error("an exchange is not recorded: %s", error)
        self.wfile.write(last)

    def log_request(self, code="-", size="-") -> None:
        pass


def serve(upstream: str, out_dir: Path, port: int = 0) -> tuple:
    """A tap in front of `upstream`, listening but not yet serving, and its port. 0: any free one."""
    upstream = origin(upstream)
    out_dir.mkdir(parents=True, exist_ok=True)
    out_dir.chmod(0o700)
    server = _Server((_HOST, port), upstream, out_dir)
    return server, server.server_address[1]


def start(p, url: str, base_env: Mapping[str, str]) -> str:
    """Start a tap in front of `url` that outlives this process; returns the address for the daemon.

    `p` is an `instance.Paths`. `procs.stop_pid(p, "tap")` stops it.
    """
    port_file, log = p.run / "tap.port", p.logs / "tap.log"
    if port_file.exists():
        port_file.unlink()
    env = {name: base_env[name] for name in ("PATH", "HOME") if name in base_env}
    env["PYTHONPATH"] = str(Path(__file__).resolve().parents[1])
    child = procs.launch(p, "tap", [sys.executable, "-m", "kbench.tap", origin(url), str(p.tap), str(port_file)],
                         env, log)
    try:
        deadline = time.monotonic() + _START_WAIT_S
        while not port_file.exists():
            if child.poll() is not None:
                raise RuntimeError("the tap ended with status {}; see {}".format(child.returncode, log))
            if time.monotonic() >= deadline:
                raise RuntimeError("the tap did not start within {} seconds; see {}".format(_START_WAIT_S, log))
            time.sleep(0.05)
        # Again: on macOS `python3` may be a stub that goes on as another program.
        procs.write_pid(p, "tap", child.pid, procs.proc_exe(child.pid) or "")
    except BaseException:
        procs.end(child)
        raise
    return through(url, int(port_file.read_text(encoding="ascii")))


def main(argv: list) -> None:
    upstream, out_dir, port_file = argv
    server, port = serve(upstream, Path(out_dir))
    procs.replace_file(Path(port_file), "{}\n".format(port).encode("ascii"), 0o600)
    server.serve_forever()


if __name__ == "__main__":
    main(sys.argv[1:])
