"""Whether the daemon would accept a model's reply.

This mirrors Rust code. If one of these changes, change this too (paths under `core/src/scheduler/`):

- `plan_parser.rs`, `parse_json_lenient`: the whole text as JSON, else one value from its first `{`;
- `notebook/reply.rs`, `NotebookReply` and the types in it, and `validate`; `notebook/reply/parse.rs`,
  `parse_reply` (the call written without its `call` wrapper, the insight beside the `answer`, and one
  closing bracket too many);
- `notebook/state.rs`, `StepSpec`, `FindingSpec` and `apply_steps`; `notebook/sift/table.rs`, `OrderBy`;
- `../cassandra/types.rs`, `DataClass`, `RefusedReason` and `InvokeDirective`;
- `notebook/sift/sorter.rs`, `parse_sort_reply`; `notebook/sift/mod.rs`, `SIFT_READS_DECISION`.

Left out: what `validate` checks against the task's notebook (is the step listed, pending, current; must
this turn give `steps` or an answer), and a few oddities of the two JSON readers: half a surrogate pair,
numbers out of range, nesting deeper than 128, an object given as a list of its fields.
"""
from __future__ import annotations

import json

INSIDE = "JSON found inside other text"
_UNWRAPPED = "a call without its `call` wrapper"
_INSIGHT = "an `l1_insight` beside the `answer`"
_STRAY = "one closing bracket too many"
_CLASSES = ("Public", "Personal", "ClinicalConfidential", "Secret")
_SIFT_READS = "sift reads:"


class _Refused(Exception):
    """The value has not the shape of the daemon's type."""


class _Object(dict):
    """A JSON object that knows a key it was given twice: a typed object refuses that, any other takes the last."""
    twice = None

    @classmethod
    def of(cls, pairs: list) -> "_Object":
        made = cls()
        for key, value in pairs:
            if key in made:
                made.twice = key
            made[key] = value
        return made


def _no_constant(name: str):
    raise ValueError(name + " is not JSON")


_DECODER = json.JSONDecoder(object_pairs_hook=_Object.of, parse_constant=_no_constant)


def _whole(text: str):
    return _DECODER.decode(text)


def _from_first_brace(text: str):
    start = text.find("{")
    if start < 0:
        raise ValueError("no {")
    return _DECODER.raw_decode(text, start)[0]


_READERS = ((_whole, ""), (_from_first_brace, INSIDE))


# A shape is a function (value, where): it returns nothing, or raises _Refused.

def _is(test, what: str):
    def check(value, where: str) -> None:
        if not test(value):
            raise _Refused("{} is not {}".format(where, what))
    return check


def _number(bits: int):
    return _is(lambda value: type(value) is int and 0 <= value < 2 ** bits, "a whole number in range")


_any = _is(lambda value: True, "")
_text = _is(lambda value: isinstance(value, str), "text")
_flag = _is(lambda value: isinstance(value, bool), "true or false")
_class = _is(lambda value: isinstance(value, str) and value in _CLASSES, "one of " + ", ".join(_CLASSES))


def _option(shape):
    return lambda value, where: None if value is None else shape(value, where)


def _list(shape):
    def check(value, where: str) -> None:
        if not isinstance(value, list):
            raise _Refused("{} is not a list".format(where))
        for number, item in enumerate(value):
            shape(item, "{}[{}]".format(where, number))
    return check


def _object(required: dict, optional: dict, others: bool = False):
    """An object with these keys; `others`: any more are ignored rather than refused."""
    def check(value, where: str) -> None:
        name = where or "the reply"
        if not isinstance(value, dict):
            raise _Refused("{} is not an object".format(name))
        if getattr(value, "twice", None) is not None:
            raise _Refused("{} gives the key {!r} twice".format(name, value.twice[:40]))
        for key, item in value.items():
            shape = required.get(key) or optional.get(key)
            if shape is not None:
                shape(item, where + "." + key if where else key)
            elif not others:
                raise _Refused("unknown key {!r} in {}".format(key[:40], name))
        for key in required:
            if key not in value:
                raise _Refused("{} lacks `{}`".format(name, key))
    return check


def _text_map(value, where: str) -> None:
    if not isinstance(value, dict) or not all(isinstance(item, str) for item in value.values()):
        raise _Refused("{} is not an object of texts".format(where))


def _refs(value, where: str) -> None:
    if not isinstance(value, str):
        _list(_text)(value, where)


_U32 = _number(32)
_INVOKE = _object({"name": _text}, {"args": _text_map, "params": _any})
_CALL_KEYS = ("step", "tool", "method", "parameters", "returns", "done_when", "classification",
              "floor_request", "invoke_skill")
_CALL = _object({"step": _U32, "returns": _text, "done_when": _text, "classification": _class},
                {"tool": _text, "method": _text, "parameters": _any, "floor_request": _option(_class),
                 "invoke_skill": _option(_INVOKE)})
_STEP = _object({"id": _U32, "purpose": _text, "tool": _text, "done_when": _text}, {"status": _any, "note": _any})
_FINDING = _object({"text": _text, "source": _text}, {"step": _any})
_TICK = _object({"step": _U32, "note": _text}, {"findings": _list(_FINDING), "summary": _text})
_TABLE = _object({"scrapbook": _refs}, {
    "columns": _option(_list(_text)), "limit": _option(_number(64)),
    "order_by": _option(_object({"column": _text}, {"desc": _flag}))})
_ANSWER = _object({"body": _text}, {
    "data_ceiling": _option(_class), "table": _option(_TABLE), "l1_insight": _option(_text),
    "refused": _option(_object({"principle": _number(8), "reason": _text}, {}, others=True)),
    "l3_skill": _any, "python_skill": _any})  # one of the wrong shape is dropped, and the answer kept
_REPLY = _object({}, {"tick": _option(_TICK), "steps": _option(_list(_STEP)), "call": _option(_CALL),
                      "answer": _option(_ANSWER), "infeasible": _option(_object({"reason": _text}, {}))})


def _check_rules(reply: dict) -> None:
    """The part of `validate` that needs no notebook."""
    if sum(reply.get(key) is not None for key in ("call", "answer", "infeasible")) != 1:
        raise _Refused("the reply does not hold exactly one of `call`, `answer` or `infeasible`")
    ids = [step["id"] for step in reply.get("steps") or []]
    if len(set(ids)) != len(ids):
        raise _Refused("a step id is listed twice")
    call = reply.get("call")
    if call is None:
        return
    if call["returns"].lstrip().startswith(_SIFT_READS):
        raise _Refused("call.returns begins `{}`".format(_SIFT_READS))
    named = [call.get("tool", "") != "", call.get("method", "") != "", call.get("parameters") is not None]
    if call.get("invoke_skill") is not None:
        if any(named):
            raise _Refused("call gives `invoke_skill` and a tool, too")
    elif not all(named):
        raise _Refused("call does not name its `tool`, `method` and `parameters`")


def _value(text: str) -> tuple:
    """(any JSON value, how it was found); ValueError if there is none."""
    try:
        return _whole(text), ""
    except (ValueError, RecursionError):
        return _from_first_brace(text), INSIDE


def _as_written(text: str, bare_call: bool = True) -> tuple:
    """(a reply whose shape is right, what had to be looked past), with the brackets as they are. `bare_call`:
    may a call written without its wrapper be read as one?"""
    refused = None
    for reader, note in _READERS:
        try:
            reply = reader(text)
            _REPLY(reply, "")
            return reply, note
        except (ValueError, RecursionError):
            continue
        except _Refused as error:
            refused = error
    top, note = _value(text)
    if not isinstance(top, dict):
        raise _Refused("the reply is JSON, but not an object")
    notes, top = [note], json.loads(json.dumps(top))  # a copy to change
    answer = top.get("answer")
    if "l1_insight" in top and isinstance(answer, dict) and answer.get("l1_insight") is None:
        answer["l1_insight"] = top.pop("l1_insight")
        notes.append(_INSIGHT)
    if bare_call and "call" not in top and "tool" in top and "method" in top:
        top["call"] = {key: top.pop(key) for key in _CALL_KEYS if key in top}
        notes.append(_UNWRAPPED)
    if len(notes) == 1:
        raise refused
    if _repeats_a_key(_value(text)[0]):
        raise _Refused("an object gives the same key twice")
    _REPLY(top, "")
    return top, ", ".join(filter(None, notes))


def _repeats_a_key(value) -> bool:
    inner = value.values() if isinstance(value, dict) else value if isinstance(value, list) else ()
    return getattr(value, "twice", None) is not None or any(map(_repeats_a_key, inner))


def _without_stray_closer(text: str):
    """The text from its first `{` on without a `]` at its top level, which can close nothing there, if one
    JSON value is left, with at most the end of a fence after it; else None."""
    start, opened, in_string, escaped = text.find("{"), [], False, False
    for place in range(max(start, 0), len(text)):
        char = text[place]
        if in_string:
            if escaped:
                escaped = False
            elif char == "\\":
                escaped = True
            elif char == '"':
                in_string = False
        elif char == '"':
            in_string = True
        elif char in "{[":
            opened.append(char)
        elif char in "}]":
            if not opened or opened[-1] != {"}": "{", "]": "["}[char]:
                if len(opened) != 1:
                    return None
                mended = text[start:place] + text[place + 1:]
                try:
                    end = _DECODER.raw_decode(mended)[1]
                except (ValueError, RecursionError):
                    return None
                return mended if mended[end:].strip() in ("", "```") else None
            opened.pop()
            if not opened:
                return None  # the first value is whole as it is written
    return None


def _read_planner(text: str) -> str:
    try:
        reply, note = _as_written(text)
    except (_Refused, ValueError, RecursionError) as refused:
        mended = _without_stray_closer(text)
        if mended is None:
            raise
        try:
            # No call without its wrapper: its `parameters` would be a key of the reply, and the `]` after it
            # as likely the end of a list that lost its `[`.
            reply, note = _as_written(mended, bare_call=False)
        except (_Refused, ValueError, RecursionError):
            raise refused  # the reason is the one of what the model wrote
        note = ", ".join(filter(None, (note, _STRAY)))
    _check_rules(reply)
    return note


def _read_sorter(text: str) -> str:
    reply, note = _value(text)
    if not isinstance(reply, dict):
        raise _Refused("the reply is JSON, but not an object")
    if not isinstance(reply.get("keep"), bool):
        raise _Refused("the reply has no true or false `keep`")
    if reply["keep"] and not isinstance(reply.get("fields"), (dict, type(None))):
        raise _Refused("the reply keeps the item, but its `fields` is not an object")
    return note


def read(kind: str, text: str) -> tuple:
    """(why the daemon would refuse the reply or None, what it had to look past to read it or "")."""
    try:
        return None, (_read_sorter if kind == "sorter" else _read_planner)(text)
    except _Refused as error:
        return str(error), ""
    except (ValueError, RecursionError):
        return "the reply is not JSON, nor is what follows its first `{{`; it begins {!r}".format(text[:60]), ""
