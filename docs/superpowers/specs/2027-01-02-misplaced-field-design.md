# A planner reply is not refused whole for one misplaced field (issue 1165)

Approved by the operator 2027-01-02 (the five changes, and that a `floor_request` on a `sift` is
honoured).

## Why

A notebook reply that breaks a rule is refused and asked for again once. The re-ask runs without
thinking, and it often comes back with less: what the first reply recorded (its findings) can be lost.
Two refusals running end the task.

**What a refusal costs is the re-ask, not the refused call.** The issue first counted the refused
call's own time (52, 165 and 292 s for a `floor_request` on a `sift`). That time is spent also when
the reply is taken. Measured from the audit rows of inkling's 26 full runs since 2026-12-28, as the
time from the refused reply to the next one:

| shape | replies | refused calls | re-asks |
| --- | --- | --- | --- |
| `call.step` names a step that is not listed | 12 | 211 s | 134 s |
| `floor_request` on a `sift` | 4 | 575 s | 74 s |
| a tick without a `summary` | 6 | 70 s | 44 s |
| `l1_insight` beside the `answer` | 1 | 67 s | 32 s |
| one closing bracket too many | 2 (one task) | 22 s | 9 s, and the task failed |

(The tick of a done step, 65 replies and 964 s of re-asks, is mended since PR 1166.)

So the gain is about 10 s a run, too little to show in a score. In `mail.currently_due` 1302 of
campaign `20270101T093054-full-c2` the refusal cost 21 s, and the sift of the accepted reply would have
started 17 s before the deadline: the refusal is not why the receipts were not looked for.

## What changes

1. **`floor_request` on a `sift` is honoured.** `run_sift` raises the task's floor before it does
   anything else, as `execute` does for any other call (`inner_loop/floor.rs`). A sift already takes at
   least the floor as its class, so the reads, the pages, the kept rows, the summary and the answer's
   ceiling carry the raised class. The raise stands when the sift is refused, as it does when another
   call is blocked. `sift.started` and `sift.refused` name the floor and who set it, because a sift without
   reads, or one that is refused, writes no `plan.formulate` row. One difference from another call: a sift classified below the floor it asks for
   is raised to it, not blocked, as a sift below the task's floor always was.
2. **A call for a step that is not listed lists it.** Only when the reply's tick finishes the current step
   (or none is pending), the reply has no `steps` of its own and the notebook has a list. The new step is written from the call (`returns`, `tool`, `done_when`) and put
   before the pending ones, so it is the current step and its result is shown on the next turn (issue
   1168).
3. **A tick without a `summary` keeps the one before.** So does a blank one. (After a rollback an older
   binary reads the blank as written, and shows no summary until the next tick.)
4. **`l1_insight` beside an `answer` that has none is moved into it**, before the reply is read, so every
   check of one in its right place applies.
5. **One closing bracket too many is dropped**: a `]` at the reply's top level, where it can close nothing,
   when the whole reply can be read without it. Not in a call written without its wrapper (the final review): its
   `parameters` stand at the top level and have no type, so the `]` may be the end of a list that lost its `[`. Planner replies only. `plan_parser`'s rule "no partial-recovery JSON repair"
   stays for every other reader.

Each of 2 to 5 writes one INFO line, without the model's words. The line says how the reply was read; a
later check may still refuse it, so count it against the `plan.formulate_failed` rows.

A reply read by 4, or by the older rule for a call without its wrapper, is refused when an object in it
gives the same key twice. The typed reply always refused that (but for the keys inside `parameters` and a
skill's `args`, which have no type), but these two rules work on the plain JSON
value, which keeps the last one: a `Secret` with a `Public` after it was read as `Public`.

## What stays refused

- A missing `classification`, or a class that does not exist (`Private`): a guess could be too low.
- A call for an unlisted step that leaves the current step open: that step's result would not be shown
  again, although no tick recorded it (11 of the 12 had the tick).
- A call for an unlisted step beside a `steps` list that leaves it out: either could be the mistake.
- A first call without `steps`: the first list is the plan of the whole task.
- A `call` with an `invoke_skill` for an unlisted step: it names no tool to write into the step. Not seen.
- An `l1_insight` beside an `answer` that has its own, beside a `call`, or inside a `tick`.
- Two stray brackets, one missing, or one too many anywhere but at the top level: there it may be the
  partner of a missing one, and `{"ids": "7"]` would be read as a text instead of a list.

## Approaches

- **Mend in code (chosen).** The meaning of each of these replies is not in doubt.
- Tell the model better. The prompt already says each rule, and the model seldom breaks one; a longer
  prompt costs every turn.
- Ask again with thinking. It saves nothing and costs more.

For `floor_request` on a `sift`: dropping it, with a row that says so, would leave the task below the class
the planner asked for. Refusing it costs 13 to 24 s, and the re-asked reply had no request either.

## How it is measured

By unit and loop tests. No campaign of its own (the operator's decision): the next one, for issue 1169,
covers this change too, and the INFO lines and `sift.started` say where it played a part.
