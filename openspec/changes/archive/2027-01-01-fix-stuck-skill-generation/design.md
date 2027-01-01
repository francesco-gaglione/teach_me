# Design

## Context

See proposal.md for the motivation.

`queue_skill_job` (`application/src/skill_job.rs`) is the single place that starts a skill job. It is used after the research, after a confirmed mission change, and by the read-time `DecompositionCatchUp`. It does two writes: `transition_skills_state(from -> generating)`, then `JobService::enqueue`. If `enqueue` returns an error, it puts the state back, best effort. If the future is dropped between the writes, nothing puts it back.

The catch-up runs inside the handlers of `GET /topics/{id}/skills` and `GET /topics/{id}/next-step`, so its future can be dropped when the client goes away. The app does cancel that read, when the learner leaves the tab or a refresh replaces it.

Nothing recovers the result today:
- `start_backfill` only accepts the state `none`.
- `catch_up_mission` only accepts a map that was already built once.
- A retry needs a failed job.

On Android, `NextStepViewModel` already computes `GenerationJob` (`Active`, `Failed`, `Stalled`). `PathStepCard` in the chat uses it. `NextStepCard` in the Lessons tab ignores it and always draws the spinner.

## Goals / Non-Goals

**Goals:**
- After any interruption, a generating topic has a skill job, or the next read gives it one.
- Keep the existing rules: one backfill per topic, no automatic restart of a failed job, no write without a usable key.

**Non-Goals:**
- Changing the handlers of the skill jobs, their prompts or their retry.
- A background sweep for stuck topics.
- Changing how a mission change that races a finishing job is caught up.
- Changing the chat card or the map screen.

## Decisions

### One repository operation writes the state and the job

A new `TopicRepository` operation moves the state to `generating` and inserts the job in one transaction. The SQLite adapter reuses `insert_job`, as the mission confirmation already does. `queue_skill_job` calls it with a job from `JobService::new_job`, then calls `announce` and publishes the topic event. The code that puts the state back goes away.

The transaction starts with the conditional `UPDATE`, not with a read, so that it takes the write lock at once and two concurrent starts are serialised.

If the request is dropped after the commit, `announce` may not run. The job is stored, and the runner looks at the queue at least every 10 seconds when idle, so it only starts a little later.

- Alternative: run the two writes in a spawned task, so that a dropped request does not stop them. Rejected: a crash or restart between the writes still leaves the topic stuck.
- Alternative: store the job first, then the state. Rejected: a runner could claim the job before the state moves.

### The key is checked before the transaction

`enqueue` checks the key and the budget. The new path does not go through it, so `queue_skill_job` checks them first and writes nothing when they are missing. The outcome is the same as today, when the state was written and put back.

### An active job of the same kind still moves the state

After a mission change, the previous decomposition may still be finishing. Today the insert conflicts, the state stays `generating`, and the job's own re-check or the catch-up handles the new mission. This stays: on that conflict the transaction commits the state without a second job. A skill job exists in that case, so the topic is not stuck.

- Alternative: roll back on conflict. Rejected: the learner could confirm a map built from the old mission in the meantime.

### The recovery extends the backfill

`start_backfill` accepts `generating` as well as `none`. Its other conditions stay: topic ready, no `skill_backfill` or `skill_decomposition` job ever, no active research, key available. It queues a `skill_backfill`, which already builds the first map of an existing topic.

From `generating` the state does not change, so it cannot stop a second concurrent start. The operation therefore takes a guard used by the backfill: the `UPDATE` also requires that the topic has no skill job of either kind. The guard applies from `none` too, so "once per topic" is enforced by the database and not only by the earlier read.

- Alternative: reset `generating` to `none` and let the existing path run. Rejected: two steps again, with a visible flicker of the state.
- Alternative: a sweep in the job runner. Rejected: it would spend the owner's budget on topics nobody opens, and the read-time path already exists.

### The Lessons card reads the generation state

`NextStepCard` uses `state.generation` for the `SkillsGenerating` row. `rowOf` does not change: the row still comes from the step alone.

| `generation` | Icon | Text | Action |
|---|---|---|---|
| `Active` | spinner | as today | none |
| `Stalled` | `TeachIcons.Info` | `pathstep_stalled_*` | `lessons_retry`, calls `onRetryLoad` |
| `Failed` | `TeachIcons.AlertCircle` | `pathstep_failed_*` | none in the card; the map link under it stays |

The strings are the ones of the chat card, so the two cards say the same thing and no translation is added. A change to `Stalled` or `Failed` is announced through a polite live region.

The retry reads the step once. It does not restart the re-reads, and the card keeps its text until the answer arrives.

## Risks / Trade-offs

- [A model call starts from a read, for topics that were stuck] → It happens once per topic, only when the owner opens it, and only with a usable key. A failed job is not restarted.
- [Test fixtures that set `generating` with no job now trigger the recovery] → Review the fixtures that use the catch-up. `a_conflict_keeps_generating_and_another_enqueue_error_goes_back_to_none` describes a state that can no longer occur and is replaced.
- [The in-memory fake could hide a non-atomic adapter] → The rollback and the guard are tested on the SQLite adapter too.
- [The real cause may be another one] → The recovery works for any cause that leaves a ready topic generating with no skill job.

## Migration Plan

No schema change. Backend and app can be released in any order: the API does not change. After the backend release, a stuck topic recovers the first time it is opened. Rollback is the previous build; no data needs to be converted back.
