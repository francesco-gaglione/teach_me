# Spec Delta

## ADDED Requirements

### Requirement: Open answer sent before the call
`start_exercise` on an open answer that was sent before the call, and that is neither being graded nor waiting for a follow-up answer, SHALL NOT pause the call. It SHALL return `already_answered outcome=<correct|partial|wrong> retry=no` with the usual instruction when the app knows the outcome, even without the grader's feedback, and otherwise `already_answered outcome=pending retry=no: say in one short sentence that their answer is still waiting to be graded, then go on to the next block`.

#### Scenario: Open answer graded before the call
- **WHEN** the open answer was sent and graded before the call
- **THEN** the tool returns `already_answered` with its outcome and ` retry=no`
- **AND** the call is not paused

#### Scenario: Open answer not graded yet
- **WHEN** the open answer was sent before the call and has no outcome yet
- **AND** it is not being graded now
- **THEN** the tool returns `already_answered outcome=pending retry=no` with the instruction above
- **AND** the call is not paused

#### Scenario: Open answer being graded
- **WHEN** the open answer is being graded, or waits for a follow-up answer
- **THEN** the call pauses until the grade or the follow-up answer arrives

## MODIFIED Requirements

### Requirement: start_exercise refusals
The `start_exercise` tool SHALL NOT pause the call, and SHALL return:

- `error: unknown_block` for an unknown id, or while the call is ending;
- `error: not_an_exercise` for a block that is not one of the six exercise types;
- `error: lesson_completed` for a completed lesson;
- `already_answered outcome=<correct|partial|wrong>` on the first `start_exercise` for a block in this call, when that block already has a final result from before the call (its last graded attempt, or for a flashcard its rating, mapped to an outcome the same way as in `[exercise_result]`).

When the block cannot take a new attempt (for example a checked single-choice quiz, a graded open answer, or an exercise whose attempts are used up), the result SHALL end with ` retry=no`, and every `start_exercise` on that block SHALL return it without pausing. Otherwise a later `start_exercise` on the same block in the same call, or one sent after an `[exercise_result]` for that block in this call, SHALL pause the call as usual, so that the learner can try again.

Every `already_answered` result SHALL end with `: ` followed by a short English instruction for the teacher, fixed by the app for each case:

- `correct`: say in one short sentence that they got it right last time, then go on to the next block;
- `partial` or `wrong` with ` retry=no`: say in one short sentence how it went last time, with no solution (one short hint on the method is allowed), then go on to the next block;
- `partial` or `wrong` without ` retry=no`: say in one short sentence how it went last time, with no solution, then either call `start_exercise` on this block once more for one retry or go on to the next block.

#### Scenario: Not an exercise
- **WHEN** the block is a text block
- **THEN** the tool returns `error: not_an_exercise`
- **AND** the call is not paused

#### Scenario: Already correct
- **WHEN** the last attempt on the block, made before the call, is correct
- **AND** this is the first `start_exercise` for the block in the call
- **THEN** the tool returns `already_answered outcome=correct`, followed by ` retry=no` when the block cannot take a new attempt
- **AND** the call is not paused

#### Scenario: Already answered wrong or partial
- **WHEN** the last attempt on the block, made before the call, is wrong or partial
- **AND** this is the first `start_exercise` for the block in the call
- **THEN** the tool returns `already_answered outcome=wrong` or `already_answered outcome=partial`
- **AND** the call is not paused

#### Scenario: Flashcard already rated
- **WHEN** the flashcard was rated before the call
- **AND** this is the first `start_exercise` for it in the call
- **THEN** the tool returns `already_answered` with the outcome mapped from the rating
- **AND** the call is not paused

#### Scenario: Retry after already answered
- **WHEN** `start_exercise` already answered `already_answered` for a block in this call
- **AND** the teacher calls `start_exercise` on the same block again
- **THEN** the call is paused
- **AND** the tool returns the paused string

#### Scenario: No retry possible
- **WHEN** the block was answered before the call and cannot take a new attempt
- **THEN** every `start_exercise` on it in the call returns `already_answered outcome=<outcome> retry=no`
- **AND** the call is never paused on it

#### Scenario: Instruction in the result
- **WHEN** the tool returns `already_answered outcome=wrong retry=no`
- **THEN** the result continues with `: ` and the instruction to say how it went in one short sentence, with no solution, and go on

When the `[exercise_result]` of a retry that followed an `already_answered` in this call is `partial` or `wrong`, the app SHALL append to it `: ` and the instruction to say kindly it is still not right, explain the key idea in one or two sentences without the solution, then go on to the next block.

#### Scenario: Second wrong after a retry
- **WHEN** the learner retries a block after `already_answered` and the result is wrong
- **THEN** the `[exercise_result]` carries the instruction to explain the key idea briefly and go on

#### Scenario: Flashcard re-rated with the same rating
- **WHEN** the call is paused on a flashcard retry
- **AND** the learner reopens the rating and picks the same rating again
- **THEN** that rating counts as the result and the call resumes

#### Scenario: Call ending
- **WHEN** `start_exercise` arrives after the call has started ending
- **THEN** the tool returns `error: unknown_block`
- **AND** the call is not paused

### Requirement: Teacher waits for the exercise outcome before continuing
At every exercise block the teacher SHALL send the learner to it with `start_exercise` instead of asking it aloud. When the tool answers that the call is paused, the teacher SHALL end its turn and continue the lesson only after the `[exercise_result]` for that block, commenting on the outcome without the solution; app messages such as `[pause_check]` may make it speak during the pause. When the tool answers `already_answered`, the teacher SHALL follow the instruction in the result and comment on that earlier outcome without the solution, and SHALL then either call `start_exercise` on the same block again to let the learner retry (for `partial` or `wrong`) or go on with the lesson; when the result ends with `retry=no` it SHALL go on without offering a retry. Grading is unchanged.

#### Scenario: Paused exercise
- **WHEN** `start_exercise` answers that the call is paused
- **THEN** the teacher ends its turn without speaking
- **AND** it does not go on to the next block before the `[exercise_result]` for that block arrives

#### Scenario: Exercise not paused
- **WHEN** `start_exercise` answers `already_answered outcome=correct` (with or without ` retry=no`), `error: not_an_exercise` or `error: lesson_completed`
- **THEN** the teacher goes on with the lesson without waiting for an `[exercise_result]`

#### Scenario: Earlier wrong answer
- **WHEN** `start_exercise` answers `already_answered outcome=wrong` or `already_answered outcome=partial`
- **THEN** the teacher comments on the earlier outcome without giving the solution
- **AND** it either calls `start_exercise` on the same block again or goes on with the lesson, never both

#### Scenario: Earlier answer that cannot be retried
- **WHEN** `start_exercise` answers `already_answered outcome=wrong retry=no`
- **THEN** the teacher comments without the solution and goes on, without offering a retry
