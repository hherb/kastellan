"""A cheap look, before a long run, at whether a model gives the reply shapes Kastellan needs.

The requests in `fixtures/` are ones a daemon really sent, recorded by `tap`. They are sent
to the model again, and the check is whether the daemon would accept the replies. The files are public.

How a request is told not to think follows `config.rs` and `thinking.rs`, and what counts as an empty
reply `messages.rs`, in `llm-router/src/`; the wrapper of the planner's prompt is from
`core/src/prompt_assembly/assemble.rs`, and that the sorter never thinks from `router_sorter.rs` in
`core/src/scheduler/notebook/sift/`. The effort a routine turn may be sent with, and when the daemon refuses
it, is from `thinking.rs` in `core/src/scheduler/notebook/`. `tests/test_mirrors.py` pins them; `replies` and
`turns` name their own.
"""
from __future__ import annotations

import copy
import hashlib
import http.client
import json
import re
import socket
import string
import threading
import time
from pathlib import Path
from typing import Mapping, Optional
from urllib.parse import urlsplit

from . import instance, replies, turns

FIXTURES = Path(__file__).resolve().parent / "fixtures"
PROMPTS = Path(__file__).resolve().parents[3] / "prompts"
PROMPT_FILES = {"planner": "agent_notebook.md", "sorter": "sift_sorter.md"}
LIMIT_S = 180
# What a request that got no answer within the limit is reported as; `busy` knows a pre-check by it.
NO_ANSWER = "no answer within {} seconds".format(LIMIT_S)
_MAX_BYTES = 120 * 1024  # of a request that becomes a fixture
_BASE = "<base>\n"  # the daemon's prompt assembly puts this before the planner's prompt file

_ON_OFF = {"1": True, "0": False, "true": True, "false": False, "yes": True, "no": False, "on": True, "off": False}
# The two ways to tell a model server not to think; only one is ever sent.
_DIALECTS = {"chat_template_kwargs": {"enable_thinking": False}, "reasoning_effort": "none"}
# The efforts a routine turn may be sent with (`ReasoningEffort`), and the setting that names one.
_EFFORTS = ("low", "medium", "high")
_ROUTINE_EFFORT = "KASTELLAN_LLM_ROUTINE_EFFORT"
# As `is_blank` in `llm-router/src/messages.rs`: Unicode's white space, and characters of no width.
_BLANK = string.whitespace + "\x85\xa0\u1680\u2028\u2029\u202f\u205f\u3000" \
    + "".join(map(chr, range(0x2000, 0x200b))) + "\u200b\u200c\u200d\u2060\ufeff"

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


def _examine(kind: str, response) -> tuple:
    """(what is wrong with a reply, what the daemon has to look past to read it, whether only its shape is wrong)."""
    try:
        choice = response["choices"][0]
        reason, content = choice.get("finish_reason"), choice["message"].get("content")
    except (AttributeError, IndexError, KeyError, TypeError):
        return ["the answer holds no reply"], "", False
    if reason == "length":
        return ["the reply did not stop by itself, it was cut off"], "", False
    problems = [] if reason == "stop" else ["finish_reason is {!r}, not 'stop'".format(reason)]
    if not isinstance(content, str) or not content.strip(_BLANK):
        return problems + ["the reply is empty"], "", reason == "stop"
    refused, note = replies.read(kind, content)
    return problems + ([refused] if refused else []), note, refused is not None and reason == "stop"


def check_reply(kind: str, response) -> list:
    """What is wrong with a reply; empty: it ended by itself and the daemon would accept it."""
    return _examine(kind, response)[0]


def _thinking(settings: Mapping[str, str]) -> tuple:
    """(whether thinking is off by default, the key that says so and its value), as the router reads them.

    Mirrors `RouterConfig::from_env` and `ThinkingSwitch` in `llm-router/src/config.rs` and `thinking.rs`.
    """
    off = _ON_OFF.get((settings.get("KASTELLAN_LLM_DISABLE_THINKING") or "1").strip().lower())
    if off is None:
        raise instance.SettingsError("KASTELLAN_LLM_DISABLE_THINKING must be one of " + "/".join(_ON_OFF))
    key = (settings.get("KASTELLAN_LLM_THINKING_SWITCH") or "chat_template_kwargs").strip().lower()
    if key not in _DIALECTS:
        raise instance.SettingsError("KASTELLAN_LLM_THINKING_SWITCH must be one of " + ", ".join(_DIALECTS))
    return off, {key: _DIALECTS[key]}


def _routine_effort(settings: Mapping[str, str], off: bool, switch: dict) -> Optional[str]:
    """The effort a routine turn is sent with, None if the settings name none.

    Mirrors `routine_effort_setting` in `core/src/scheduler/notebook/thinking.rs`, which stops the daemon on
    the same three things: a value that is no effort (`none` is one, on purpose), a dialect that has no
    effort to send, and thinking turned off. `off` and `switch` are what `_thinking` gives.
    """
    if _ROUTINE_EFFORT not in settings:
        return None
    effort = settings[_ROUTINE_EFFORT].strip().lower()
    if effort not in _EFFORTS:
        raise instance.SettingsError("{} must be one of {}".format(_ROUTINE_EFFORT, ", ".join(_EFFORTS)))
    if "reasoning_effort" not in switch:
        raise instance.SettingsError(_ROUTINE_EFFORT + " needs KASTELLAN_LLM_THINKING_SWITCH=reasoning_effort")
    if off:
        raise instance.SettingsError(_ROUTINE_EFFORT + " needs KASTELLAN_LLM_DISABLE_THINKING=0")
    return effort


def _as_sent_here(fixture: dict, model: str, off: bool, switch: dict, effort: Optional[str] = None) -> Optional[dict]:
    """The fixture's request with what belongs to the host: the model, and how it is told not to think.

    How the capture was told decides nothing. The sorter is always told (`router_sorter.rs`,
    `ThinkingPolicy::Suppress`); for the planner it depends on the kind of turn (`turns`), and in a
    routine turn on the settings: told not to think, left alone, or sent with `effort` (what
    `_routine_effort` gives). `off` and `switch` are what `_thinking` gives. None: the kind of turn
    cannot be told.
    """
    request = {key: value for key, value in fixture["request"].items() if key not in _DIALECTS}
    request["model"] = model
    if fixture["kind"] == "planner":
        turn = turns.kind_of(request)
        if turn is None:
            return None
        if turn == turns.ROUTINE and effort:  # an effort is only ever named with thinking on (`_routine_effort`)
            return dict(request, reasoning_effort=effort)
        if turn in turns.MAY_THINK or (turn == turns.ROUTINE and not off):
            return request
    return dict(request, **switch)


def http_post(url: str, body: dict) -> dict:
    """POST as JSON, straight to the server, whatever proxy the environment names; so does the daemon.

    LIMIT_S is for all of it, so a timer ends the connection. A time-out on the socket would begin
    again with every byte, and a server may send blanks to keep the line open.
    """
    parts = urlsplit(url)
    kind = http.client.HTTPSConnection if parts.scheme == "https" else http.client.HTTPConnection
    connection = kind(parts.hostname, parts.port, timeout=LIMIT_S)
    expired = threading.Event()
    sockets = []  # `connection` forgets its own once the answer has begun

    def expire() -> None:
        expired.set()
        for sock in sockets:
            try:
                sock.shutdown(socket.SHUT_RDWR)
            except OSError:
                pass  # closed already

    timer = threading.Timer(LIMIT_S, expire)
    timer.daemon = True
    timer.start()
    try:
        connection.connect()
        sockets.append(connection.sock)
        if expired.is_set():
            raise socket.timeout()
        connection.request("POST", parts.path + ("?" + parts.query if parts.query else ""),
                           json.dumps(body, ensure_ascii=False).encode("utf-8"),
                           {"Content-Type": "application/json", "Connection": "close"})
        with connection.getresponse() as answer:
            status, said = answer.status, answer.read()
    except (OSError, http.client.HTTPException):
        if expired.is_set():
            raise socket.timeout() from None
        raise
    finally:
        timer.cancel()
        connection.close()
        timer.join()
    if expired.is_set():  # an answer without a length just ends when the connection does
        raise socket.timeout()
    if not 200 <= status < 300:
        text = " ".join(said[:300].decode("utf-8", "replace").split())
        raise PostError("the server answered {}: {}".format(status, text))
    try:
        return json.loads(said)
    except ValueError:
        raise PostError("the server's answer is not JSON") from None


def load(fixtures_dir: Path) -> list:
    return [json.loads(path.read_text(encoding="utf-8")) for path in sorted(fixtures_dir.glob("*.json"))]


def _ask(url: str, kind: str, body: dict, post) -> tuple:
    """As `_examine`, of the reply to one request; also where there is none."""
    try:
        return _examine(kind, post(url, body))
    except PostError as error:
        problem = str(error)
    except socket.timeout:
        problem = NO_ANSWER
    except (OSError, http.client.HTTPException) as error:
        problem = "the connection failed: {}".format(str(error) or type(error).__name__)
    return [problem], "", False


def busy(results: list) -> bool:
    """Whether what `run` returned failed only because requests got no answer in time.

    Then the server may have been busy with someone else's request, and asking again later can pass.
    Any other failure (a reply of the wrong shape, no connection) would fail the same way again.
    """
    failed = [problems for _, problems in results if problems]
    return bool(failed) and all(problems == [NO_ANSWER] for problems in failed)


def run(url: str, model: str, fixtures_dir: Path, settings: Mapping[str, str], post=http_post,
        done=lambda name, problems, seconds, note: None) -> list:
    """Send every fixture to `<url>/chat/completions`; returns (name, problems) for each.

    A reply of the wrong shape is asked for once more, with the same request: a model may miss the shape
    now and then, and one such reply should not refuse it.
    `settings` are those of the daemon whose requests these stand for. `done` is called after each
    fixture; its `note` says what a pass is owed to, if not to a plain first reply.
    """
    off, switch = _thinking(settings)
    effort = _routine_effort(settings, off, switch)
    results = []
    for fixture in load(fixtures_dir):
        body = _as_sent_here(fixture, model, off, switch, effort)

        def ask() -> tuple:
            if body is None:
                return ["cannot tell what kind of planner turn this is"], "", False
            return _ask(url.rstrip("/") + "/chat/completions", fixture["kind"], body, post)

        started = time.monotonic()
        problems, note, only_shape = ask()
        notes = ["({})".format(note)] if note else []
        if only_shape:
            first = "; ".join(problems)
            problems, note, _ = ask()
            if problems:
                problems = ["first ask: " + first, "second ask: " + "; ".join(problems)]
            else:
                notes = ["on the second ask (first: {})".format(first)] + (["({})".format(note)] if note else [])
        results.append((fixture["name"], problems))
        done(fixture["name"], problems, time.monotonic() - started, " ".join(notes))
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


def left_out(counts: dict) -> list:
    """How many requests `make_fixtures` left out, a sentence for each reason."""
    reasons = {"cut address": "an e-mail address in them is cut short or foreign",
               "unclear turn": "cannot tell what kind of planner turn they are"}
    return ["{} of them left out: {}".format(counts[key], why) for key, why in reasons.items() if counts[key]]


def make_fixtures(source: Path, out: Path, prompts: Path, names: tuple) -> tuple:
    """Write fixtures from a capture: ([(file, bytes)], how many exchanges of each kind there were).

    A request is left out, and counted, if an e-mail address in it is outside the example domains and
    nothing else is wrong: the daemon's previews cut text short, and a cut address of the generated
    world cannot be told from a foreign one. So is a planner request whose kind of turn cannot be told
    (`turns`): the pre-check could never send it.

    `prompts` are the files the daemon ran with. If any fixture holds private content, or was made
    with another prompt file, or if there are requests of a kind and none can be used, FixtureError
    and nothing is written.
    """
    texts = {kind: (prompts / name).read_text(encoding="utf-8") for kind, name in PROMPT_FILES.items()}
    heads = [texts[kind].split("\n")[0] for kind in ("planner", "sorter")]
    counts = {"planner": 0, "sorter": 0, "neither": 0, "cut address": 0, "unclear turn": 0}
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
            counts["cut address"] += 1
            continue
        if kind == "planner" and turns.kind_of(request) is None:
            counts["unclear turn"] += 1
            continue
        usable[kind].append(request)

    made = []
    for kind, name in PROMPT_FILES.items():
        chosen = _choose(usable[kind])
        if counts[kind] and not chosen:
            raise FixtureError("none of the {} {} requests in {} can be used; {}".format(
                counts[kind], kind, source, "; ".join(left_out(counts)) or "they failed or are too large"))
        for size, request in chosen:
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
