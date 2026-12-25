"""A run: which of a world's questions are asked, into which directory, and the loop that asks them.

A run directory holds `run.json`, one record per question in `answers/` and the question's raw
audit rows in `audit/`. It is all `score` needs: it can be scored after the instance is gone.

Asking one question is in `asking`, the daemon's L1 memory in `l1`.
"""
from __future__ import annotations

import hashlib
import json
import os
import subprocess
import time
from contextlib import contextmanager
from pathlib import Path
from typing import Mapping, Optional, Sequence

from . import guard, instance, l1, leak, ledger, lifecycle, live, pg, provenance, score, web, world
from .asking import Context, RunError, ask_one, settled
from .procs import replace_file, running

# How many questions of each skill a run of a size asks; None: every one. The skills are asked about
# in this order. `full` asks of one world what `all` asks; `bench` gives it two worlds or more.
_EVERY = {"mail": None, "web": None, "knowledge": None, "plans": None}
SIZES = {"quick": {"mail": 3, "web": 3, "knowledge": 3, "plans": 3}, "all": _EVERY, "full": dict(_EVERY)}
SKILLS = tuple(SIZES["all"])
SPLITS = ("dev", "test", "both")
RUN_FILE = "run.json"
ANSWERS = "answers"
AUDIT = "audit"

_CALL_TIMEOUT_S = 60
_LOCK = "run.lock"


def skills_of(size: str, skills: Optional[Sequence[str]] = None) -> tuple:
    """The skills a run of this size asks about, in the order of the size: those named, or every one."""
    return tuple(skill for skill in SIZES[size] if skills is None or skill in skills)


def select(questions: list, size: str, split: str, skills: Optional[Sequence[str]] = None) -> list:
    """The questions a run of this size asks: skill by skill, within a skill in the order the world has them.

    `skills` narrows the run to the skills named (`skills_of`); None is every skill of the size.
    """
    chosen = []
    for skill in skills_of(size, skills):
        found = [q for q in questions if q.skill == skill and split in (q.split, "both")
                 and (size != "quick" or q.quick)]
        chosen += found[:SIZES[size][skill]]
    return chosen


def _sha256_tree(directory: Path) -> dict:
    return {str(path.relative_to(directory)): hashlib.sha256(path.read_bytes()).hexdigest()
            for path in sorted(directory.rglob("*")) if path.is_file()}


def _git(call, env: Mapping[str, str], *args: str) -> Optional[str]:
    try:
        done = call(["git", "--no-optional-locks", "-C", str(lifecycle.REPO)] + list(args),
                    env=pg.clean_env(env), stdin=subprocess.DEVNULL, capture_output=True, text=True,
                    timeout=_CALL_TIMEOUT_S)
    except (OSError, subprocess.TimeoutExpired):
        return None
    return done.stdout.strip() if done.returncode == 0 else None


# Untracked files are asked for by name: a user's `status.showUntrackedFiles=no` hides them from a
# plain `git status`, and with them a new file of the tool that no commit holds.
_STATUS = ("status", "--porcelain", "--untracked-files=normal")


def _changes(call, env: Mapping[str, str]) -> Optional[str]:
    """What `git status` lists as changed or untracked in the repository; None if that cannot be told.

    The ledger is left out: a run appends its own line to it, and the next world of the same night
    must not find the tree changed by that.
    """
    try:
        own = ledger.path(env).resolve().relative_to(lifecycle.REPO)
    except ValueError:  # a ledger outside the repository changes nothing in it
        return _git(call, env, *_STATUS)
    return _git(call, env, *_STATUS, "--", ".", ":(exclude)" + own.as_posix())


_PURPOSE_MAX = 200


def gates(world_dir: Path, split: str, purpose: Optional[str], env: Mapping[str, str], call) -> None:
    """Refuse a run that would be a result and could not stand as one. A development seed passes untouched.

    The seed is the one the world's directory is named for, and the world's manifest must state the
    same: a world of another seed in a renamed directory would pass as a development seed's and
    leave no line in the ledger. A run on any other seed spends that seed, so it must be worth it and must be on record:
    it says what it is for; the ledger can be read and written; a run that confirms does not use a
    seed that tuning has seen (`ledger.refusal`); and the tree has no uncommitted change, since the
    commit in `run.json` would otherwise not name what ran.
    """
    seed = world.seed_of(world_dir.name)
    if seed is None:
        raise lifecycle.Refused("cannot tell the seed of the world {} from its name".format(world_dir.name))
    stated = world.stated_seed(world_dir)
    if stated != seed:
        raise lifecycle.Refused("the world {} is named for seed {}, but its manifest {}; `kbench generate` makes "
                                "the world of a seed, and its directory is not renamed".format(
                                    world_dir.name, seed,
                                    "states no seed" if stated is None else "says seed {}".format(stated)))
    if world.is_development_seed(seed):
        return
    if not (purpose or "").strip():
        raise lifecycle.Refused("seed {} is no development seed, so this run spends it and goes into the seed "
                                "ledger: say what the run is for with --purpose \"...\"".format(seed))
    if len(purpose) > _PURPOSE_MAX:
        raise lifecycle.Refused("--purpose takes at most {} characters".format(_PURPOSE_MAX))
    if any(ord(c) < 0x20 or ord(c) == 0x7f for c in purpose):
        raise lifecycle.Refused("--purpose takes one line of plain text")
    where = ledger.path(env)
    try:
        entries = ledger.read(where)
    except ledger.Unreadable as error:
        raise lifecycle.Refused("the seed ledger {} cannot be read, so no seed can be taken for unused: {}".format(
            where, error)) from None
    refused = ledger.refusal(entries, seed, split)
    if refused:
        raise lifecycle.Refused(refused)
    problem = ledger.unwritable(where)
    if problem:
        raise lifecycle.Refused("the seed ledger {} cannot be written: {}".format(where, problem))
    changes = _changes(call, env)
    if changes is None or _git(call, env, "rev-parse", "HEAD") is None:
        raise lifecycle.Refused("the commit and the state of the tree cannot be told (is `git` there?); a result "
                                "must name the commit it was made from")
    if changes:
        raise lifecycle.Refused("the tree has uncommitted changes ({} paths); a result must be made from a "
                                "commit, so commit them or put them aside first".format(len(changes.splitlines())))


def _no_leak(directories: Sequence[Path], world_dir: Path) -> None:
    """Refuse a run whose prompts or seeds hold a string of its world (`leak`): the model could answer from them.

    For every seed, a development seed too: that is where a prompt is tuned, and so where a string
    of a world is most likely to be copied into one. The refusal names files and kinds, no string.
    """
    try:
        found = leak.check(directories, world_dir)
    except (OSError, ValueError, KeyError, TypeError) as error:
        # Only the kind of error: what a broken file says of itself may quote the world.
        raise lifecycle.Refused("the leak check cannot read the strings of the world {} ({}); `kbench generate` "
                                "makes it anew".format(world_dir.name, type(error).__name__)) from None
    if found:
        named = ["{}/{} ({})".format(d.name, path.relative_to(d).as_posix(), kind)
                 for path, kind in found for d in directories if d in path.parents]
        raise lifecycle.Refused("a file the model is prompted from holds a string of the world {}, so the model "
                                "could answer from it: {}. Take the string out; the check names none, and "
                                "`kbench/leak.py` says what it compares".format(world_dir.name, "; ".join(named)))


def _ledger_entry(described: dict, world_dir: Path) -> dict:
    """The line a run leaves in the ledger: what was asked of which seed and why. No setting and no path."""
    manifest = _manifest(world_dir)
    entry = {"date": described["started"][:10], "seed": world.seed_of(world_dir.name), "anchor": manifest.get("anchor")}
    entry.update((name, described[name]) for name in ("generator_version", "size", "split", "skills", "purpose",
                                                      "run_id", "model"))
    return entry


def _write_json(path: Path, value: dict) -> None:
    replace_file(path, (json.dumps(value, indent=1) + "\n").encode("utf-8"), 0o600)


def read_instance(p: instance.Paths) -> dict:
    """What `up` recorded of the instance that runs."""
    try:
        return json.loads((p.run / lifecycle.INSTANCE_FILE).read_text(encoding="utf-8"))
    except FileNotFoundError:
        raise lifecycle.Refused("no benchmark instance runs; start one with `kbench up`") from None


def run_dirs(runs: Path) -> list:
    """The run directories, oldest first: a name starts with the time the run began."""
    return sorted(path.parent for path in runs.glob("*/" + RUN_FILE))


def new_run_dir(runs: Path, size: str, seed: int, clock=time.time) -> Path:
    stamp = time.strftime("%Y%m%dT%H%M%S", time.gmtime(clock()))
    return runs / "{}-{}-s{}".format(stamp, size, seed)


def resumable(runs: Path, world_key: str, size: str, split: str, skills: Optional[Sequence[str]] = None) -> Path:
    """The newest run of the same world, size, split and skills, so that a run of one skill alone stays
    within reach after a run of another. A run from before skills were named asked about what it demanded."""
    wanted = list(skills_of(size, skills))
    for run_dir in reversed(run_dirs(runs)):
        try:
            found = json.loads((run_dir / RUN_FILE).read_text(encoding="utf-8"))
        except ValueError:
            continue
        asked = found.get("skills", list(found.get("demanded") or wanted))
        if [found.get(name) for name in ("world_key", "size", "split")] + [asked] == [world_key, size, split, wanted]:
            return run_dir
    raise lifecycle.Refused("there is no run of world {}, size {}, split {} and skills {} to resume in {}".format(
        world_key, size, split, ", ".join(wanted), runs))


def _manifest(world_dir: Path) -> dict:
    return json.loads((world_dir / world.MANIFEST).read_text(encoding="utf-8"))


def _questions_sha256(world_dir: Path) -> str:
    """The digest of the questions and keys, by which `score` knows that they are still the same."""
    return _manifest(world_dir)["sha256"][world.QUESTIONS]


def _memory(world_dir: Path) -> tuple:
    """(the world's memory lines, the digest of their file); Refused for a world without them.

    Every question is asked with these lines in the daemon's L1, so a world that has none, or whose
    file is not the one it was generated with, cannot be asked about.
    """
    manifest = json.loads((world_dir / world.MANIFEST).read_text(encoding="utf-8"))
    digest = manifest.get("sha256", {}).get(world.MEMORY)
    if digest is None:
        raise lifecycle.Refused(
            "the world {} has no memory: it is of generator version {}; `kbench generate` makes one of "
            "version {}".format(world_dir, manifest.get("generator_version"), world.GENERATOR_VERSION))
    path = world_dir / world.MEMORY
    if not path.is_file():
        raise lifecycle.Refused("{} of the world {} is missing".format(world.MEMORY, world_dir))
    if hashlib.sha256(path.read_bytes()).hexdigest() != digest:
        raise lifecycle.Refused("{} of the world {} differs from the sha256 in its manifest".format(
            world.MEMORY, world_dir))
    return world.load_memory(world_dir), digest


def _web_base(found: dict, lines: list) -> str:
    """The address of the world's web server, which a memory line that names a page is given."""
    base = found.get("web_url")
    if base is None and any(web.URL in line for line in lines):
        raise lifecycle.Refused("the instance does not say where the world's web is, and a memory line names "
                                "a page of it; run `kbench down` and `kbench up` with this version")
    return base or ""


def _describe(p: instance.Paths, found: dict, world_dir: Path, run_dir: Path, size: str, split: str,
              skills: tuple, questions: list, memory: tuple, marker: Optional[str], purpose: Optional[str],
              call, env: Mapping[str, str], clock) -> dict:
    """The contents of `run.json`. `memory` is what `_memory` gave."""
    demanded = {}
    for q in questions:
        demanded[q.skill] = demanded.get(q.skill, 0) + 1
    changes = _changes(call, env)
    return {
        "run_id": run_dir.name, "world_key": found["world_key"], "world_dir": str(world_dir),
        "marker_at_start": marker, "questions_sha256": _questions_sha256(world_dir), "size": size, "split": split,
        "skills": list(skills), "demanded": demanded, "questions": [q.id for q in questions],
        # What every question was to be asked with in the daemon's L1; `score` holds each record against it.
        "memory_lines": len(memory[0]), "memory_sha256": memory[1],
        "model": found["model"], "settings": lifecycle.shown_settings(found["settings"]),
        "live_mode": found["live_mode"], "live_was_active": found["live_was_active"],
        "tap": bool(found.get("tap")),  # it adds to each model call's time
        "commit": _git(call, env, "rev-parse", "HEAD"),
        "dirty": None if changes is None else bool(changes),
        "binaries_sha256": found["binaries_sha256"], "prompts_sha256": _sha256_tree(p.prompts),
        # Which generator made the world, which kbench asked, and what the model's tag pointed at
        # (None: the server has no list that says). The explicit `http_get` is so that a test can replace it.
        "generator_version": _manifest(world_dir).get("generator_version"),
        "tool_sha256": provenance.tool_sha256(),
        "model_digest": provenance.model_digest(found["settings"].get("KASTELLAN_LLM_LOCAL_URL"), found["model"],
                                                provenance.http_get),
        "started": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime(clock())),
        "purpose": purpose,
    }


def _check_same(before: dict, now: dict) -> None:
    """Refuse to continue a run with anything that decides its answers or its times changed."""
    # What a run from before there was a tap, or before the questions' digest was kept, does not say.
    # One from before the skills were named asked about every skill it demanded questions of.
    # Nor does one from before the model's digest was asked for say what the tag pointed at.
    before = dict({"tap": False, "questions_sha256": now["questions_sha256"], "model_digest": now["model_digest"],
                   "skills": list(before.get("demanded") or now["skills"])}, **before)
    differences = []
    # A run from before there was a memory has no digest of one, and so cannot go on with one.
    # Not the digest of kbench itself: a fault in it can be mended in the middle of a run.
    for name in ("model", "model_digest", "live_mode", "live_was_active", "tap", "questions_sha256", "memory_sha256",
                 "skills"):
        # A server that gave no digest at one of the two times says nothing of what the tag points at.
        if name == "model_digest" and None in (before.get(name), now[name]):
            continue
        if before.get(name) != now[name]:
            differences.append("{} was {}, now it is {}".format(name, before.get(name), now[name]))
    # Only the names: a setting that is masked shows no difference in any case.
    for name, what in (("settings", "settings"), ("binaries_sha256", "binaries"),
                       ("prompts_sha256", "prompt files")):
        old, new = before.get(name) or {}, now[name]
        changed = sorted(f for f in set(old) | set(new) if old.get(f) != new.get(f))
        if changed:
            differences.append("these {} differ: {}".format(what, ", ".join(changed)))
    if differences:
        raise lifecycle.Refused("cannot resume {}: {}. Start a new run without --resume.".format(
            before.get("run_id"), "; ".join(differences)))


def _check_alike(alike: Path, described: dict) -> None:
    """Refuse a run that would make its campaign not valid beside `alike`, a run the campaign has.

    A campaign's report is valid only while its runs share what `provenance.SAME` lists. Found at
    `score`, a forgotten `--model` or an edited prompt costs the night and the seeds; found here it
    costs nothing, since no question is asked yet and the seed is not in the ledger.
    """
    try:
        before = json.loads((alike / RUN_FILE).read_text(encoding="utf-8"))
    except (OSError, ValueError) as error:
        raise lifecycle.Refused("the campaign's run {} cannot be read, so this world cannot be held against "
                                "it: {}".format(alike.name, error)) from None
    differing = provenance.differing([provenance.of_run(before), provenance.of_run(described)])
    if differing:
        raise lifecycle.Refused(
            "this world cannot be asked as part of its campaign: against the campaign's run {} the two differ "
            "in: {}; {}. Put back what changed, or begin a new campaign.".format(
                alike.name, ", ".join(differing), provenance.ONE_OF_EACH))


@contextmanager
def _alone(p: instance.Paths):
    """One run at a time: two would empty each other's L1 and mix their audit rows."""
    try:
        handle = guard.take_lock(p.run / _LOCK)
    except BlockingIOError:
        raise lifecycle.Refused("another kbench run is asking questions") from None
    try:
        yield
    finally:
        os.close(handle)


def _chosen(world_dir: Path, size: str, split: str, skills: Optional[Sequence[str]]) -> list:
    """The questions to ask; Refused if the world has fewer than the size needs of a skill asked about."""
    asked = skills_of(size, skills)
    if not asked:
        raise lifecycle.Refused("size {} has no skill among: {}".format(size, ", ".join(skills or ())))
    questions = select(world.load_questions(world_dir), size, split, asked)
    for skill in asked:
        count = SIZES[size][skill]
        have = sum(q.skill == skill for q in questions)
        if have < (count or 1):
            raise lifecycle.Refused("size {} needs {} {} questions; split {} of this world has {}".format(
                size, count or "some", skill, split, have))
    return questions


def check_ready(p: instance.Paths, world_dir: Path, size: str, split: str, env: Mapping[str, str],
                skills: Optional[Sequence[str]] = None, purpose: Optional[str] = None, call=subprocess.run) -> None:
    """Raise what `run` would refuse for, as far as it shows before there is an instance."""
    instance.assert_isolated(p, env)
    instance.runs_dir(env)
    gates(world_dir, split, purpose, env, call)  # first: no other fault is worth mending for a seed that is spent
    _chosen(world_dir, size, split, skills)
    _memory(world_dir)
    # What `up` will copy into the instance; `run` then checks the copies themselves.
    _no_leak([lifecycle.REPO / "prompts", lifecycle.REPO / "seeds"], world_dir)
    with _alone(p):
        pass


# The servers behind the skills: pidfile, two names for a message, log. With one gone, every call fails.
_SERVERS = (("serve", "mail server", "the mail server", "localmail.log"),
            ("web", "web server", "the world's web server", "web.log"))


def _checked_marker(p: instance.Paths, found: dict, call, env: Mapping[str, str]) -> str:
    """The instance's marker, once it is certain that this is still the instance `up` recorded."""
    pid = running(p, "daemon")
    if pid is None:
        raise RunError("the benchmark's daemon does not run; see {}".format(p.logs / "daemon.log"))
    if pid != found["pids"]["daemon"]:
        raise RunError("another daemon runs now (pid {}, not {})".format(pid, found["pids"]["daemon"]))
    if found.get("tap") and running(p, "tap") is None:
        raise RunError("the recording proxy does not run; see {}".format(p.logs / "tap.log"))
    for name, kind, what, log in _SERVERS:
        recorded, pid = found["pids"].get(name), running(p, name)
        if recorded is not None and pid != recorded:  # None: an instance file from before `up` recorded it
            raise RunError("{} does not run; see {}".format(what, p.logs / log) if pid is None else
                           "another {} runs now (pid {}, not {})".format(kind, pid, recorded))
    marker = instance.marker(p, call, env)
    if marker != found["world_key"]:
        raise RunError("the instance holds the world {}, not {}".format(marker, found["world_key"]))
    return marker


def _note_live(run_dir: Path, call) -> None:
    """Record whether the live core runs at the end of a run that was to have the machine to itself.

    The timer may have started it, or a person. Once it was seen running, a later look changes nothing.
    """
    described = json.loads((run_dir / RUN_FILE).read_text(encoding="utf-8"))
    if described["live_mode"] != "stop-live" and described["live_was_active"] is not False:
        return
    if described.get("live_at_end") is not True:
        try:
            described["live_at_end"] = live.active(call)
        except (OSError, live.LiveError):
            described["live_at_end"] = None
        _write_json(run_dir / RUN_FILE, described)


def run(p: instance.Paths, world_dir: Path, run_dir: Path, size: str, split: str, resume: bool, *,
        skills: Optional[Sequence[str]] = None, purpose: Optional[str] = None, alike: Optional[Path] = None,
        env: Mapping[str, str] = os.environ, call=subprocess.run,
        popen=subprocess.Popen, now=time.monotonic, sleep=time.sleep, clock=time.time, say=print) -> int:
    """Ask the questions into `run_dir`; returns 0 when each has a record.

    `skills` names the skills to ask about; None is every skill of the size. With `resume`, `run_dir` is
    an earlier run of the same skills and the questions that have a record are skipped. `purpose` is
    what the run is for: asked of every run on a seed that is no development seed (`gates`), which
    also leaves a line in the seed ledger. The line is written before `run.json`: a run that can be
    gone on with is then always in the ledger (a process killed between the two leaves a seed that
    counts as used and no run, which is the safe side). `alike` is a run of the same campaign that
    this one must match (`_check_alike`). A run that confirms (any split but `dev`) does not name its
    questions as it goes: "failed" beside a name would be a line of the report it must not show.
    """
    instance.assert_isolated(p, env)
    say = guard.quiet(say)  # a closed terminal costs the lines, not the run
    found = read_instance(p)
    if found["world_key"] != world_dir.name:
        raise lifecycle.Refused("the instance holds the world {}, not {}".format(
            found["world_key"], world_dir.name))
    if not resume:  # a run that goes on was let through when it began, and is in the ledger already
        gates(world_dir, split, purpose, env, call)
    questions = _chosen(world_dir, size, split, skills)
    memory = _memory(world_dir)
    lines, base = memory[0], _web_base(found, memory[0])
    _no_leak([p.prompts, p.seeds], world_dir)  # on --resume too: the files may have changed since

    with guard.interrupts(), _alone(p):
        marker = _checked_marker(p, found, call, env)
        described = _describe(p, found, world_dir, run_dir, size, split, skills_of(size, skills), questions,
                              memory, marker, purpose, call, env, clock)
        if alike is not None:
            _check_alike(alike, described)
        if resume:
            _check_same(json.loads((run_dir / RUN_FILE).read_text(encoding="utf-8")), described)
        else:
            if not world.is_development_seed(world.seed_of(world_dir.name)):
                try:
                    ledger.append(ledger.path(env), _ledger_entry(described, world_dir))
                except OSError as error:
                    raise lifecycle.Refused("the seed ledger {} could not be written, so the run has not "
                                            "begun: {}".format(ledger.path(env), error)) from None
            run_dir.mkdir(parents=True, mode=0o700)
            _write_json(run_dir / RUN_FILE, described)
        for name in (ANSWERS, AUDIT):
            (run_dir / name).mkdir(exist_ok=True)

        ctx = Context(p.bin / "kastellan-cli", instance.cli_env(p, env), p.state, p.artifacts,
                      run_dir / AUDIT, call, say)
        try:
            for number, q in enumerate(questions, 1):
                record_file = run_dir / ANSWERS / (q.id + ".json")
                title = "{}/{}{}: ".format(number, len(questions), "" if split != "dev" else " " + q.id)
                if record_file.exists():
                    say(title + "has a record; skipped")
                    continue
                marker = _checked_marker(p, found, call, env)
                confirmed = settled(ctx, now, sleep)
                # Only now: the last question's task may add an insight of its own until it has settled.
                seeded = l1.restore(ctx, lines, base)
                record = ask_one(q, ctx, popen, now, sleep)
                try:  # Also after an answer: a model can answer without the server that went away.
                    _checked_marker(p, found, call, env)
                except RunError as error:
                    # Not the model's failure. Without a record, --resume asks the question again.
                    raise RunError("the instance failed while {} was asked, so it has no record: {}".format(
                        q.id, error)) from None
                # A number other than what was put in place: the question was not asked as the world has
                # it, and `score` would call the whole report not valid for it. No number is left to `score`.
                forgotten = score.without_memory(seeded, record, q.skill) if record["l1_rendered"] is not None else None
                if forgotten:
                    raise RunError("{}; it has no record, its audit rows are in {}, and --resume asks it again".format(
                        forgotten, run_dir / AUDIT / (q.id + ".jsonl")))
                record.update(marker=marker, l1_cleanup_confirmed=confirmed, l1_seeded=seeded)
                _write_json(record_file, record)
                say(title + "{state}, {seconds:.0f} s".format(**record))
        finally:
            _note_live(run_dir, call)
    return 0
