# Proposal

## Why

During a voice call, `start_exercise` on an exercise the learner had already answered before the call pauses the call. Unless the answer was correct, the pause ends only when the learner makes a new attempt that differs from the old one. A learner who just looks at the finished exercise, or rates a flashcard the same way again, leaves the call stuck in Paused until the pause timeout. This was seen on a tablet test.

## What Changes

- On the first `start_exercise` for a block in a call, if the block already has a final result (correct, partial or wrong outcome, or a flashcard rating), the call is not paused. The tool returns `already_answered outcome=<correct|partial|wrong>`.
- Today only `outcome=correct` skips the pause.
- A later `start_exercise` on the same block in the same call pauses as usual. This lets the teacher send the learner back to retry. The same applies after an `[exercise_result]` received in this call.
- The teacher prompt explains how to react to `already_answered outcome=partial|wrong`: comment briefly, then either retry with a second `start_exercise` or move on.
- Teacher evals gain cases for the new outcomes.

## Capabilities

### New Capabilities

(none)

### Modified Capabilities

- `voice-call`: the `start_exercise refusals` and `Teacher waits for the exercise outcome before continuing` requirements change.

## Impact

- Android: `feature/lesson` call code (`CallSession.startExercise`, block info) and its tests.
- Backend prompts: `backend/prompts/teacher/system.md` and `tools.json`. Evals: `backend/evals/teacher/calls.cases.json`. A paid eval run needs the owner's go-ahead.
- No backend code, API or data change.
