# Tasks

## 1. App (android/feature/lesson)

- [x] 1.1 Make `callBlockInfo` report a final outcome for flashcards (rating mapped with `toResultOutcome()`), and none for an open answer still evaluating or awaiting a follow-up
- [x] 1.2 In `CallSession`, keep a per-call set of block ids already reported (`already_answered` or `[exercise_result]`); `startExercise` returns `already_answered outcome=<correct|partial|wrong>` on the first request for a block with a final result, and pauses otherwise
- [x] 1.3 Unit tests in `CallSessionTest` and `LessonCallHostTest`: already answered wrong, partial, flashcard rated, retry pauses on the second request, a block reported via `[exercise_result]` pauses on retry; `./gradlew :feature:lesson:testDebugUnitTest` passes

## 2. Teacher prompt and evals (backend/prompts, backend/evals)

- [x] 2.1 `system.md` and `tools.json`: describe `already_answered outcome=partial|wrong`, comment without the solution, then one retry via `start_exercise` or go on
- [x] 2.2 Add eval cases in `calls.cases.json` for `already_answered outcome=wrong` (retry) and `outcome=partial`; run the static checks; the paid run waits for the owner's go-ahead (cases added and dry-run done; paid run pending)

## 2b. Review fixes

- [x] 2b.1 App: `retry=no` when the block cannot take a new attempt (never pauses on it); tests
- [x] 2b.2 Prompt and evals: `retry=no` rule and case; narrow the number pattern in `already_answered_wrong`/`_retry_once`; fix the `already_answered_partial` history; `already_answered_retry_once` uses a retryable type

## 2c. Instruction in the already_answered result

- [x] 2c.1 App: append the fixed instruction to every `already_answered` result; tests
- [x] 2c.2 Prompt and evals: prompt and eval tool results use the same strings; second wrong after a retry is explained before going on

## 2d. Targeted round

- [x] 2d.1 App: retry=no instruction allows one short hint; instruction on [exercise_result] after an already_answered retry that is partial/wrong; tests
- [x] 2d.2 Prompt and evals: same strings; rubrics allow one short method hint when retry=no

## 2e. Open answer sent before the call

- [x] 2e.1 App: an open answer sent before the call (not evaluating, no follow-up) never pauses: its outcome with `retry=no`, or `outcome=pending retry=no`; tests
- [x] 2e.2 `code-reviewer` reviews 2e.1; fix: a pause on an answer still being graded ends with its grade

## 3. Review and device check

- [x] 3.1 `code-reviewer` reviews app and prompt changes
- [x] 3.2 Build the release APK, install it on the tablet, and check: an exercise answered before the call does not stall the call
