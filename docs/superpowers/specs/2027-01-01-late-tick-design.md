# A tick of a done step is kept as a late tick (issue 1162)

**Date:** 2027-01-01. **Status:** built in the PR that carries this file.

## The problem

The planner sometimes ticks a step that is already done. The whole reply was refused, with its next
call, and the model was asked again. The six mail campaigns of 2026-12-30 and 2026-12-31 have 37 such
replies, 1265 seconds of planner time.

## What the refused replies said

Issue 1162 says that the audit files do not hold the refused replies. They do hold the first 512
characters of each (`raw_head` of the `plan.formulate_failed` row). Read for all 37:

| | replies |
| --- | --- |
| step 1 ticked again while step 2 was current | 21 |
| another done step ticked again while a later step was current | 15 |
| a done step ticked again with no current step | 1 |
| the last call was certainly for the current step, not for the ticked one | 19 (a sift's rows do not name their step, so there are more) |
| findings in the refused tick | 18 at least |
| the next reply was a plan | 26, of which 23 had no tick any more |

The pattern: the model ticks step 1 and calls step 2 in one reply, as the prompt asks. On the next turn
it tells what step 2 brought, but under the number 1. The re-ask says "leave out the `tick`", the model
does so, and what it had just found is not in the notebook. The planner never sees that result again.

So the refusal cost time, and in about half of the cases facts.

## Three ways

1. **Drop the tick.** Saves the time and loses the findings, silently.
2. **Move the tick to the current step.** That is mostly the step meant, but not always (some replies
   repeat what step 1 found after a refused call). With a `call` for another step the move would also
   close the current step, on a guess, and a step the model still wants would be gone.
3. **Keep it as a late tick.** *Chosen.* Nothing is guessed: the tick adds to the step it names.

## What a late tick does

- The step stays done and keeps its own note; the late note goes after it (`; later: `).
- Its findings are added under that step's number. The summary is the new one.
- A note or a finding (text and source) that is already there is not added twice: findings have a
  budget, and `findings_full` ends the task.
- The entry says `"late": true`, set by code. A done step ticked twice without it is still an error of
  the fold, so a notebook written twice by mistake is still noticed.
- **Its data class is the highest the task has touched**, not that of the step it names. The findings
  mostly come from another step's call, so the named step's class could be too low. The answer's
  ceiling does not change by this: it already covers every class touched.
- `kastellan-cli ask` prints it as `step 1, added later: …`. The daemon logs one INFO line, with the
  step's number and no model text.

Unchanged: a tick of a pending step that is not the current one, progress on a failed step, and a tick
of a step nobody listed are refused as before. A **call** for a done step is refused as before.

## Accepted

- When the screen blocks a late note, the step's whole note is shown as withheld, its own part too.
- Two late ticks that say the same in other words are both kept.
- A binary from before this change cannot read a notebook that holds a late tick: it does not know the
  key, and that task fails in words. It matters only for a task that was waiting for the operator when
  the daemon was rolled back.
- The prompt is not changed, so the effect in the benchmark is that of the code alone.

## How it is measured

`plan.formulate_failed` rows with "`tick.step` … it is done" must be zero in a mail campaign, and the
score must not fall against campaign `20261231T020944-full-c2`.

## Result

Mail campaign `20261231T220931-full-c2`, 2027-01-01, same worlds, model and prompts.

- **The first measure is met:** no reply was refused for ticking a done step (nine in the campaign before). Three
  late ticks were kept, in two questions.
- **The second is not met as written:** the mail score is 0.607, after 0.750. kbench calls the two `not
  distinguishable` (95 % interval of the difference 0.0 to 0.393). The questions that got worse are `mail.paid` 1301
  (right, now wrong) and `mail.list_since` 1302 (right, now partial). The daemon's log has no late tick in either, and
  for every other reply the code does what it did before, so this change did not cause the fall. The two late-tick
  questions scored as before: `mail.newest_of_kind` 1301 right, `mail.paid` 1302 wrong.
- **No gain in the score is shown.** What is shown is that the refusals are gone.
- Seven replies were still refused for other reasons, 478 s, of which 302 s is one reply that used up its tokens
  thinking. Issue 1165 has the three that failed on one misplaced or missing field.
