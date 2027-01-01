# Tasks

## 1. Atomic start (backend)

- [x] 1.1 Add the `TopicRepository` operation that moves the state to `generating` and inserts the job in one transaction, with the optional "no skill job ever" guard, in the port, the SQLite adapter and the in-memory fake. Verify with SQLite adapter tests: state and job stored together; a failing insert leaves both unchanged; an active job of the same kind moves the state and stores no second job; the guard refuses when a skill job of either kind exists; another user's topic is not changed
- [x] 1.2 Make `queue_skill_job` check the key first, then use the new operation, `announce` and the topic event, and remove the code that puts the state back. Replace `a_conflict_keeps_generating_and_another_enqueue_error_goes_back_to_none` with tests for a failed insert (state unchanged, no job) and for an active job after a mission change. Verify that `cargo test -p application --lib` passes

## 2. Recovery of stuck topics (backend)

- [x] 2.1 Extend `start_backfill` to a `generating` topic that never had a skill job, using the guard, and update its doc comment. Verify with tests on both reads (map and next step): a stuck topic gets one job and the response carries its id; concurrent reads store one job; an active research blocks it; without a key nothing is written, and the job starts after a key is added
- [x] 2.2 Verify with tests that a generating topic whose skill job is queued, running or failed gets no other job from a read, and adjust the fixtures that set `generating` without a job. `cargo fmt --all -- --check`, `cargo clippy --all-targets -- -D warnings` and `cargo test --all` pass

## 3. Lessons tab (Android)

- [x] 3.1 Make `NextStepCard` draw the `Stalled` and `Failed` faces of the `SkillsGenerating` row from `state.generation`, with the retry button on `Stalled` and the polite announcement. Verify with UI tests: active shows the spinner; stalled shows its text and the retry, without the spinner; failed shows its text, without the spinner; retry calls `onRetryLoad`
- [x] 3.2 Add view model tests for the retry from `Stalled`: a step that now has a job goes back to `Active`, a step still without one stays `Stalled`. `./gradlew ktlintCheck lint testDebugUnitTest` passes

## 4. Review and integration check

- [x] 4.1 `code-reviewer` reviews the backend and app changes, and its confirmed findings are fixed
- [x] 4.2 On a local backend, set a ready topic to generating with no skill job and open its Lessons tab: with a key the job starts and the card moves on to the proposal; without a key the card shows that the map has not started yet
