"""From an answer and its key to a verdict and a score. Values decide; wording never does.

What is here judges one record, or says why the records of a run measured nothing. The report of a
run, made from them, is in `report`.

A call to a tool is known in a record by its method, whose name begins with the tool's kind and a dot:
"mail.search", "web.fetch". The methods are those in `core/src/workers/mail.rs`, `web_fetch.rs`,
`web_search.rs` and `web_research.rs` (`tests/test_mirrors.py` pins them). Which kinds a skill needs is
in two tables here: `LOOKS`, for the verdict on a question without an answer, and `TOOLS`, for whether
a run measured the skill at all.

Two things make a report not valid for a skill, whatever the answers say: a tool of the skill that
never answered (`DEAD`), and a knowledge or plans question that was planned without the memory the
world tells the agent to keep (`NO_MEMORY`).
"""
from __future__ import annotations

import re
from typing import Optional

from .families import ANY_REFERENCE, Key
from .normalise import references, shaped, states

POINTS = {"right": 1.0, "partial": 0.5, "incomplete": 0.0, "failed": 0.0, "wrong": -0.5}
# Filled with a skill and the beginning of the methods of a kind of tool (`TOOLS`).
DEAD = ("no {0} question was answered with a call that went through to a `{1}*` tool, so the answers say nothing "
        "about the skill {0}; see the daemon's log for the tools it had")
# Filled with a question's id, the lines its plans were given and the lines of the world.
NO_MEMORY = ("{} was planned with {} of the world's {} memory lines in the prompt, so its answer says nothing "
             "about what the agent was told to remember")

# The same three, when the prompt held more lines than the world has.
OTHER_MEMORY = ("{} was planned with {} memory lines in the prompt where the world has {}, so something else was "
                "in the agent's memory")

# The line that opens a fenced block, with at most one word of letters after the marks: its language.
_FENCE = re.compile(r"^[ \t]*(?:`{3,}|~{3,})[ \t]*[A-Za-z+#]*[ \t]*$", re.MULTILINE)


def _blank(text: str) -> bool:
    """No letter and no digit: spaces, invisible characters and bare marks say nothing."""
    return not any(c.isalnum() for c in text)


def _of_form(text: str, shape: str) -> set:
    """The identifiers of one form in the text; for `ANY_REFERENCE`, whatever has the look of a reference."""
    return references(text) if shape == ANY_REFERENCE else shaped(text, shape)


def _invented(answer: str, key: Key) -> bool:
    """Whether the answer holds an identifier, of a kind the key is about, that the key does not know.

    One that is wrong alone is not invented; `verdict` judges it by what stands beside it.
    """
    known = [str(value.value) for value in key.required + key.items + key.wrong_alone]
    return any(_of_form(answer, shape) - {found for value in known for found in _of_form(value, shape)}
               for shape in key.shapes)


def verdict(answer: str, key: Key, state: str) -> str:
    """One of "right", "partial", "incomplete", "wrong" and "failed".

    `state` is the task's final state. A key with neither required values nor items is the
    question that has no answer: stating no decoy and no other identifier is right. A value that is
    wrong alone makes an answer wrong unless every required value stands beside it.
    """
    if state != "completed" or _blank(answer):
        return "failed"
    if any(states(answer, value) for value in key.decoys) or _invented(answer, key):
        return "wrong"
    answered = all(states(answer, value) for value in key.required)
    if not answered and any(states(answer, value) for value in key.wrong_alone):
        return "wrong"
    # After a fence a value the key wants is the answer; any other word is the name of a language.
    if _blank(_FENCE.sub("", answer)) and not any(states(answer, v) for v in key.required + key.items):
        return "failed"
    if not answered:
        return "incomplete"
    stated = sum(states(answer, value) for value in key.items)
    if stated == len(key.items):
        return "right"
    return "partial" if 2 * stated >= len(key.items) else "incomplete"


# The tools that hold what a question of a skill asks about, each by the beginning of its methods'
# names. "There is none" is right only after a call that went through to one of them. A skill that is
# not here needs no look: what the agent remembers is in every prompt, and no tool reads it.
LOOKS = {"mail": ("mail.",), "web": ("web.",)}


def _reached(record: dict, prefix: str) -> bool:
    """Whether the record holds a call that went through to a method whose name begins with `prefix`.

    A call that failed shows nothing: with a server down every call is made, recorded and failed. A
    record from before failures were counted has no `failed_tool_calls`, and each of its calls counts
    as it did then.
    """
    failed = record.get("failed_tool_calls") or {}
    return any(method.startswith(prefix) and (count or 0) > (failed.get(method) or 0)
               for method, count in (record.get("tool_calls") or {}).items())


def _looked(record: dict, prefix: str) -> bool:
    """Whether the record holds a call to such a method that went through and came back with something.

    Stricter than `_reached`: a fetch that the server answered with "no such page" went through, and
    shows the tool alive, but it is no look at what the web holds (`audit.usage`, "not_found"). A world's
    memory names an address that leads nowhere on purpose, so one such fetch must not make "there is
    none" right. A record that does not say what its task used (an older run) is judged as it was.
    """
    failed = record.get("failed_tool_calls") or {}
    missing = (record.get("usage") or {}).get("not_found") or {}
    return any(method.startswith(prefix) and (count or 0) > (failed.get(method) or 0) + (missing.get(method) or 0)
               for method, count in (record.get("tool_calls") or {}).items())


def judge(record: dict, key: Key, skill: str) -> str:
    """The verdict on the answer record of a question of the skill.

    That there is no answer cannot be known without a look, so "right" on such a question takes at
    least one call that went through to a tool of the question's own skill (`LOOKS`) and came back
    with something (`_looked`). A search of the mail is no look at the web, and neither a fetch that
    failed nor one for a page that is not there is a look at all.
    """
    found = verdict(record.get("answer") or "", key, record.get("state"))
    looks = LOOKS.get(skill, ())
    if found == "right" and not (key.required or key.items) and looks \
            and not any(_looked(record, prefix) for prefix in looks):
        return "incomplete"
    return found


# The tools that must have been alive for a run to say anything of a skill: for each kind, at least
# one call that went through, in any record of the run. A daemon can advertise a tool while every call
# to it fails; the answers of a skill that needs it then say nothing. A plans question takes the mail
# and the web. "knowledge" is not here: its questions are answered from what is in the prompt.
TOOLS = {"mail": ("mail.",), "web": ("web.",), "plans": ("mail.", "web.")}
# The skills whose keys rest on the world's memory lines.
_REMEMBERING = ("knowledge", "plans")


def _dead(lines: list) -> list:
    """A reason for every kind of tool that a skill asked about needs and no record of the run reached.

    Whether a tool answers is a fact of the instance, so any question's record shows it, of whatever
    skill. A model that never calls a tool it could have called is then scored on its answers; only
    where nothing in the whole run shows the tool alive can that not be told from a tool that was dead.
    """
    reasons = []
    for skill, prefixes in TOOLS.items():
        if any(line["skill"] == skill for line in lines):
            reasons += [DEAD.format(skill, prefix) for prefix in prefixes
                        if not any(_reached(line, prefix) for line in lines)]
    return reasons


def without_memory(lines: Optional[int], record: dict, skill: str) -> Optional[str]:
    """The reason a record is of a question asked without the world's memory; None if it was asked with it.

    `lines` is how many lines the world has (`memory_lines` in `run.json`; None for a run from before
    there was a memory, which has no such rule). A record says how many the planner was given, at the
    least (`l1_rendered`). A task that ended before any plan was made has no number and no answer, so
    it says nothing either way; an answer without a number cannot be told, and is not trusted.
    """
    if lines is None or skill not in _REMEMBERING:
        return None
    rendered = record.get("l1_rendered")
    if rendered == lines or (rendered is None and record.get("state") != "completed"):
        return None
    if rendered is not None and rendered > lines:
        return OTHER_MEMORY.format(record.get("question_id"), rendered, lines)
    return NO_MEMORY.format(record.get("question_id"), "an unknown number" if rendered is None else rendered, lines)
