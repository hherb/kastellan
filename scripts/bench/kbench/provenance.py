"""What a run records so that it can be made again: digests of the tool, of trees of files, of the model.

A score says something only of "this model, this build, these prompts, this world". The binaries, the
prompt files, the questions and the memory lines already have digests in `run.json`; here are the
two that were missing, and one digest that stands for a whole map of them in a report.

The model's digest comes from the model server's own list of models. Ollama has one at `/api/tags`,
beside the OpenAI API at `/v1` that the daemon speaks; each entry has the tag (`name`, `model`) and
the `digest` of what the tag points at. A tag can be made to point at other weights, so the tag
alone does not say which model answered. A server without such a list gives no digest; the run goes
on and its report says so.

`of_run` turns what `run.json` holds into one value for each of these, and `differing` says in
which of them several runs are known to differ. A campaign's report is valid only if its runs do
not (`campaign.report`), and a world of a campaign is refused before its first question if it
would (`runner._check_alike`): both ask the same function, so that the two cannot disagree.
"""
from __future__ import annotations

import hashlib
import http.client
import json
from pathlib import Path
from typing import Mapping, Optional, Sequence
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


def of_run(run: Mapping) -> dict:
    """What a score rests on, each as one value, from what `run.json` holds (spec §8).

    A whole map (the binaries' digests, the prompt files', the settings as they are shown) is given
    as the one digest that stands for it (`tree_sha256`); `run.json` has each entry. None for what
    an older run did not keep.
    """
    def tree(name: str) -> Optional[str]:
        held = run.get(name)
        return tree_sha256({key: str(value) for key, value in held.items()}) if isinstance(held, dict) else None

    found = {name: run.get(name) for name in ("commit", "dirty", "generator_version", "tool_sha256", "model",
                                               "model_digest", "questions_sha256", "memory_sha256")}
    found.update(binaries_sha256=tree("binaries_sha256"), prompts_sha256=tree("prompts_sha256"),
                 settings_sha256=tree("settings"))
    return found


# What the runs of one campaign must share: (as a report says it, its name in `of_run`). Not the
# commit: each thing that decides an answer is compared by its own digest, and a campaign over two
# nights has the first night's ledger line committed in between.
SAME = (("model", "model"), ("model digest", "model_digest"), ("tool", "tool_sha256"),
        ("binaries", "binaries_sha256"), ("prompt files", "prompts_sha256"), ("settings", "settings_sha256"),
        ("generator version", "generator_version"))
ONE_OF_EACH = "a campaign is one model, one tool, one set of prompts and one set of settings"


def differing(found: Sequence[Mapping]) -> list:
    """The things of `SAME`, as a report says them, in which these runs (`of_run`) are known to differ.

    A value that is not known (None: a server that gave no digest this time, a run from before the
    value was kept) differs from nothing. Nothing stops a run for want of such a value, so the lack
    of it must not make a night's runs worthless afterwards either; a report names the lack.
    """
    return [label for label, name in SAME
            if len({json.dumps(run.get(name), sort_keys=True) for run in found if run.get(name) is not None}) > 1]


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
    not listed: None. A name without a tag is looked for as `<name>:latest` too. Nothing here stops
    a run.
    """
    try:
        parts = urlsplit(url or "")
        if parts.scheme not in ("http", "https") or not parts.hostname or "@" in parts.netloc:
            return None
        listed = get("{}://{}/api/tags".format(parts.scheme, parts.netloc))
        # The name as it stands first. Ollama takes a name without a tag for `<name>:latest` and
        # lists it under that alone; the tag is what follows a colon in the last part of the name
        # (a colon before a `/` is a registry's port).
        names = [model] + ([model + ":latest"] if model and ":" not in model.rsplit("/", 1)[-1] else [])
        for name in names:
            for entry in listed["models"]:
                if isinstance(entry, dict) and name in (entry.get("name"), entry.get("model")):
                    found = entry.get("digest")
                    return found if isinstance(found, str) else None
    except Exception:  # whatever a server that is no Ollama does; the digest is a plus, never a gate
        return None
    return None
