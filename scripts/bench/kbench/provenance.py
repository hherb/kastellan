"""What a run records so that it can be made again: digests of the tool, of trees of files, of the model.

A score says something only of "this model, this build, these prompts, this world". The binaries, the
prompt files, the questions and the memory lines already have digests in `run.json`; here are the
two that were missing, and one digest that stands for a whole map of them in a report.

The model's digest comes from the model server's own list of models. Ollama has one at `/api/tags`,
beside the OpenAI API at `/v1` that the daemon speaks; each entry has the tag (`name`, `model`) and
the `digest` of what the tag points at. A tag can be made to point at other weights, so the tag
alone does not say which model answered. A server without such a list gives no digest; the run goes
on and its report says so.
"""
from __future__ import annotations

import hashlib
import http.client
import json
from pathlib import Path
from typing import Mapping, Optional
from urllib.parse import urlsplit

_PACKAGE = Path(__file__).resolve().parent
# Left out of the tool's digest: they decide neither a world, nor a question, nor a verdict.
_NOT_THE_TOOL = ("tests", "__pycache__")
_TIMEOUT_S = 5
_MAX_BYTES = 4 * 1024 * 1024  # of a server's list of models


def tree_sha256(digests: Mapping[str, str]) -> str:
    """One digest for a map of names to digests, whatever the order of the map.

    Each entry is the line "<name>\\0<digest>\\n", so that no two maps give the same bytes.
    """
    lines = "".join("{}\0{}\n".format(name, digests[name]) for name in sorted(digests))
    return hashlib.sha256(lines.encode("utf-8")).hexdigest()


def tool_sha256(package: Path = _PACKAGE) -> str:
    """The digest of kbench itself: every module of the package and every recorded pre-check request.

    The names are relative to the package, so two checkouts of the same commit agree. The tests and
    the documents are not in it.
    """
    package = Path(package)
    files = [path for path in package.rglob("*.py")
             if not set(path.relative_to(package).parts[:-1]) & set(_NOT_THE_TOOL)]
    files += list((package / "fixtures").glob("*.json"))
    return tree_sha256({path.relative_to(package).as_posix(): hashlib.sha256(path.read_bytes()).hexdigest()
                        for path in files})


def _parsed(body: bytes):
    """The JSON value in a server's answer; ValueError if it is none."""
    return json.loads(body.decode("utf-8"))


def http_get(address: str):
    """GET the address, straight to the server whatever proxy the environment names; the JSON it answers.

    OSError, http.client.HTTPException or ValueError for anything else.
    """
    parts = urlsplit(address)
    kind = http.client.HTTPSConnection if parts.scheme == "https" else http.client.HTTPConnection
    connection = kind(parts.hostname, parts.port, timeout=_TIMEOUT_S)
    try:
        connection.request("GET", parts.path, headers={"Connection": "close"})
        with connection.getresponse() as answer:
            if answer.status != 200:
                raise ValueError("the server answered {}".format(answer.status))
            return _parsed(answer.read(_MAX_BYTES))
    finally:
        connection.close()


def model_digest(url: Optional[str], model: str, get=http_get) -> Optional[str]:
    """The digest the model server gives for the tag `model`; None if it gives none.

    `url` is the address the daemon is given for the model (`KASTELLAN_LLM_LOCAL_URL`, ending in
    `/v1`); the list is asked of the same server at `/api/tags`. No address, an address that holds
    a credential, a server that does not answer in time or answers something else, a tag that is
    not listed: None. Nothing here stops a run.
    """
    try:
        parts = urlsplit(url or "")
        if parts.scheme not in ("http", "https") or not parts.hostname or "@" in parts.netloc:
            return None
        listed = get("{}://{}/api/tags".format(parts.scheme, parts.netloc))
        for entry in listed["models"]:
            if isinstance(entry, dict) and model in (entry.get("name"), entry.get("model")):
                found = entry.get("digest")
                return found if isinstance(found, str) else None
    except Exception:  # whatever a server that is no Ollama does; the digest is a plus, never a gate
        return None
    return None
