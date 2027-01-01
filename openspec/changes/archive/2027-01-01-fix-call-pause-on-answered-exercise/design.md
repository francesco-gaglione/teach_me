# Design

## Context

The Android app answers `start_exercise` in `CallSession.startExercise`. Today it skips the pause only when `CallBlockInfo.lastOutcome == Correct`. Otherwise it pauses, and `LessonCallController` captures a baseline `ExerciseState`. `pausedResult` then waits for a new attempt compared with that baseline: more `attempts` plus `checked`, a changed flashcard `rating`, or a new open-answer submission. A pre-call result plus no new attempt leaves the call Paused until the pause timeout.

## Goals / Non-Goals

**Goals:**
- No pause for a block that already has a final result, the first time the teacher asks for it in a call.
- Keep the retry path: a second `start_exercise` on the same block pauses.

**Non-Goals:**
- Changing how `pausedResult` detects a new attempt, for example accepting the same flashcard rating again.
- Resetting exercise state.
- Any backend code change.

## Decisions

- **Final result:** `CallBlockInfo.lastOutcome` must report a result for every exercise type. A flashcard's rating maps through the existing `toResultOutcome()`. An open answer that is still evaluating, or awaiting a follow-up, has no final result yet and pauses as today.
- **"First time in this call":** `CallSession` keeps a per-call set of block ids that already got an `already_answered` or an `[exercise_result]`. If `startExercise` finds the block in the set, it pauses. If not, and the block has a result, it returns `already_answered outcome=<wire>` and adds the block to the set. Since the set lives in the session, a new call starts empty.
  - Alternative considered: a timestamp comparison between the attempt and the call start. Rejected: the exercise state has no attempt time.
- **Wire word:** reuse the `ExerciseResultOutcome.wire` words `correct`, `partial` and `wrong`. `pending` is sent only for an open answer sent before the call that has no outcome yet and is not being graded: it cannot take a new attempt, so a pause on it could never end.
- **Prompt:** `system.md` gets a rule for `already_answered outcome=partial|wrong`. The teacher comments without the solution, then either retries with `start_exercise` or goes on. The `tools.json` description gets the new outcomes.

- **No retry possible:** the app's retry rule decides whether a block can take a new attempt (today only multi-choice, fill-blank and order-steps after one attempt). If it cannot, the answer gains ` retry=no` and the block never pauses, since a pause there could never end.

- **Instruction in the result:** measured runs of teacher-v12 and v13 showed the model either skips the comment or explains too much when the rule lives only in the prompt. Like `speak_first`, the app now appends the instruction to the `already_answered` result, where the model reads it at the moment it acts.

## Risks / Trade-offs

- A retry pause can still stall if the learner cannot or does not make a different attempt, for example by giving the same flashcard rating. The `[pause_check]` and pause timeout already cover this, and the learner can end the call.
- The teacher may retry too often. The prompt allows at most one retry suggestion per block, and the evals check it.
