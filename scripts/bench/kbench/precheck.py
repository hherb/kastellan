"""A cheap look, before a long run, at whether a model gives the reply shapes Kastellan needs.

The fixtures in `precheck/` are requests a daemon really sent, recorded by `tap`. They are sent
to the model again, and only the form of the replies is checked. The files are public.
"""
from __future__ import annotations

import copy
import hashlib
import http.client
import json
import re
import socket
import time
import urllib.error
import urllib.request
from pathlib import Path
from typing import Optional

FIXTURES = Path(__file__).resolve().parent / "precheck"
PROMPTS = Path(__file__).resolve().parents[3] / "prompts"
PROMPT_FILES = {"planner": "agent_notebook.md", "sorter": "sift_sorter.md"}
LIMIT_S = 180
_MAX_BYTES = 120 * 1024  # of a request that becomes a fixture
_BASE = "<base>\n"  # the daemon's prompt assembly puts this before the planner's prompt file

_FOREIGN_ADDRESS = "an e-mail address outside the example domains"
_EMAIL = re.compile(r"(?<![\w.+-])[\w.+-]+@([\w-]+(?:\.[\w-]+)*)")
_EXAMPLE = re.compile(r"(?:.+\.)?example\.(?:com|org|net)")
_IPV4 = re.compile(r"(?<![\w.])(?!127\.)\d{1,3}(?:\.\d{1,3}){3}(?![\w.]*\w)")


class PostError(Exception):
    """The model server's answer is no chat completion."""


class FixtureError(Exception):
    """The capture cannot be made into fixtures; nothing was written."""


def _system(request: dict) -> str:
    """The first system message, without the daemon's wrapper."""
    for message in request.get("messages") or []:
        if message.get("role") == "system":
            text = message.get("content")
            text = text if isinstance(text, str) else ""
            return text[len(_BASE):] if text.startswith(_BASE) else text
    return ""


def classify(request: dict, planner_head: str, sorter_head: str) -> Optional[str]:
    """"planner" or "sorter", by the first line of the prompt file the request begins with."""
    system = _system(request)
    for kind, head in (("planner", planner_head), ("sorter", sorter_head)):
        if system.startswith(head):
            return kind
    return None


def to_fixture(record: dict, kind: str, prompt_sha256: str) -> dict:
    """The request as it was sent, but for the model's name. Nothing else is changed or left out."""
    request = copy.deepcopy(record["request"])
    request["model"] = "MODEL"
    return {"name": kind, "kind": kind, "prompt_sha256": prompt_sha256, "request": request}


def check_reply(kind: str, response) -> list:
    """What is wrong with the form of a reply; empty: nothing."""
    try:
        choice = response["choices"][0]
        reason, content = choice.get("finish_reason"), choice["message"].get("content")
    except (AttributeError, IndexError, KeyError, TypeError):
        return ["the answer holds no reply"]
    if reason == "length":
        return ["the reply did not stop by itself, it was cut off"]
    problems = [] if reason == "stop" else ["finish_reason is {!r}, not 'stop'".format(reason)]
    if not isinstance(content, str) or not content.strip():
        return problems + ["the reply is empty"]
    try:
        value = json.loads(content.strip())
    except ValueError:
        return problems + ["the reply is not JSON alone; it begins {!r}".format(content.strip()[:60])]
    if not isinstance(value, dict):
        return problems + ["the reply is JSON, but not an object"]
    if kind == "sorter" and not isinstance(value.get("keep"), bool):
        problems.append("the reply has no true or false `keep`")
    return problems


def http_post(url: str, body: dict) -> dict:
    """POST as JSON, within LIMIT_S; straight to the server, as the daemon does, whatever the environment says."""
    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
    request = urllib.request.Request(url, json.dumps(body, ensure_ascii=False).encode("utf-8"),
                                     {"Content-Type": "application/json"})
    deadline = time.monotonic() + LIMIT_S
    pieces = []
    try:
        with opener.open(request, timeout=LIMIT_S) as answer:
            while True:
                piece = answer.read1(65536)
                if not piece:
                    break
                pieces.append(piece)
                if time.monotonic() > deadline:  # a server may send blanks to keep the line open
                    raise socket.timeout()
    except urllib.error.HTTPError as error:
        with error:
            said = error.read(300).decode("utf-8", "replace")
        raise PostError("the server answered {}: {}".format(error.code, " ".join(said.split()))) from None
    try:
        return json.loads(b"".join(pieces))
    except ValueError:
        raise PostError("the server's answer is not JSON") from None


def load(fixtures_dir: Path) -> list:
    return [json.loads(path.read_text(encoding="utf-8")) for path in sorted(fixtures_dir.glob("*.json"))]


def run(url: str, model: str, fixtures_dir: Path, post=http_post, done=lambda name, problems, seconds: None) -> list:
    """Send every fixture to `<url>/chat/completions`; returns (name, problems) for each.

    `done` is called after each one.
    """
    results = []
    for fixture in load(fixtures_dir):
        started = time.monotonic()
        try:
            reply = post(url.rstrip("/") + "/chat/completions", dict(fixture["request"], model=model))
            problems = check_reply(fixture["kind"], reply)
        except PostError as error:
            problems = [str(error)]
        except (OSError, http.client.HTTPException) as error:
            reason = getattr(error, "reason", error)  # of a URLError, which wraps some of them
            problems = ["no answer within {} seconds".format(LIMIT_S) if isinstance(reason, socket.timeout)
                        else "the connection failed: {}".format(reason or type(reason).__name__)]
        results.append((fixture["name"], problems))
        done(fixture["name"], problems, time.monotonic() - started)
    return results


def _sha256(path: Path) -> Optional[str]:
    return hashlib.sha256(path.read_bytes()).hexdigest() if path.is_file() else None


def stale(fixtures_dir: Path, prompts: Path) -> list:
    """(fixture, prompt file) where the file is not the one the request was made with."""
    return [(fixture["name"], PROMPT_FILES[fixture["kind"]]) for fixture in load(fixtures_dir)
            if _sha256(prompts / PROMPT_FILES[fixture["kind"]]) != fixture["prompt_sha256"]]


def _strings(value):
    if isinstance(value, str):
        yield value
    elif isinstance(value, dict):
        for key, inner in value.items():
            yield from _strings(key)
            yield from _strings(inner)
    elif isinstance(value, list):
        for inner in value:
            yield from _strings(inner)


def unclean(value, names: tuple = ()) -> list:
    """The kinds of private content in a fixture, never the content. `names`: of this user and host."""
    text = "\n".join(_strings(value))
    found = []
    if "/home/" in text or "/Users/" in text:
        found.append("a home directory")
    if any(name and name.lower() in text.lower() for name in names):
        found.append("the name of this user or host")
    if _IPV4.search(text):
        found.append("an IP address other than loopback")
    if not all(_EXAMPLE.fullmatch(domain.lower()) for domain in _EMAIL.findall(text)):
        found.append(_FOREIGN_ADDRESS)
    return found


def _bytes(value: dict) -> bytes:
    return json.dumps(value, ensure_ascii=False).encode("utf-8")


def _choose(requests: list) -> list:
    """(name, request) of the smallest, the median and the largest, or of as many as there are."""
    unique = {_bytes(request): request for request in requests}
    fit = [unique[key] for key in sorted(unique, key=lambda key: (len(key), key)) if len(key) < _MAX_BYTES]
    if len(fit) < 3:
        return list(zip(("smallest", "largest"), fit))
    return [("smallest", fit[0]), ("median", fit[len(fit) // 2]), ("largest", fit[-1])]


def make_fixtures(source: Path, out: Path, prompts: Path, names: tuple) -> tuple:
    """Write fixtures from a capture: ([(file, bytes)], how many exchanges of each kind there were).

    A request is left out, and counted, if an e-mail address in it is outside the example domains and
    nothing else is wrong: the daemon's previews cut text short, and a cut address of the generated
    world cannot be told from a foreign one.

    `prompts` are the files the daemon ran with. If any fixture holds private content, or was
    made with another prompt file, FixtureError and nothing is written.
    """
    texts = {kind: (prompts / name).read_text(encoding="utf-8") for kind, name in PROMPT_FILES.items()}
    heads = [texts[kind].split("\n")[0] for kind in ("planner", "sorter")]
    counts = {"planner": 0, "sorter": 0, "neither": 0, "left out": 0}
    usable = {kind: [] for kind in PROMPT_FILES}
    for path in sorted(source.glob("*.json")):
        record = json.loads(path.read_text(encoding="utf-8"))
        request = record["request"] if isinstance(record["request"], dict) else {}
        kind = classify(request, *heads)
        counts[kind or "neither"] += 1
        if kind is None or record["status"] != 200:
            continue
        if not _system(request).startswith(texts[kind].rstrip("\n")):
            raise FixtureError("{} was made with another version of {}".format(path, PROMPT_FILES[kind]))
        if unclean(request, names) == [_FOREIGN_ADDRESS]:
            counts["left out"] += 1
            continue
        usable[kind].append(request)

    made = []
    for kind, name in PROMPT_FILES.items():
        for size, request in _choose(usable[kind]):
            fixture = to_fixture({"request": request}, kind, _sha256(prompts / name))
            made.append(dict(fixture, name="{}-{}".format(kind, size)))
    if not made:
        raise FixtureError("{} holds no planner or sorter request".format(source))
    bad = ["{}: {}".format(fixture["name"], ", ".join(kinds))
           for fixture, kinds in ((fixture, unclean(fixture, names)) for fixture in made) if kinds]
    if bad:
        raise FixtureError("these would make private content public; nothing is written: " + "; ".join(bad))

    out.mkdir(parents=True, exist_ok=True)
    written = []
    for fixture in made:
        path = out / (fixture["name"] + ".json")
        path.write_text(json.dumps(fixture, ensure_ascii=False, indent=1) + "\n", encoding="utf-8")
        written.append((path, path.stat().st_size))
    return written, counts
