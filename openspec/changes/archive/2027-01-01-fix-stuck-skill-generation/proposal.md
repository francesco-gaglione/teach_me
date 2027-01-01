# Proposal

## Why

A topic can stay forever in "breaking the topic down into skills" with no job working on it. This was seen in use: topics marked as generating for weeks, with no skill job ever stored. Nothing recovers them, and the Lessons tab shows a spinner that never ends, so the learner cannot go on and does not know why.

The likely cause is a request cancelled between two separate writes: the one that marks the topic as generating and the one that stores the job. It is not proven, because the logs of that time are gone. The fix does not depend on it: it removes the gap between the writes and also recovers any topic found without a job.

## What Changes

- Marking a topic as generating and storing its job become one atomic write: both happen or neither does.
- A ready topic that is generating but never had a skill job gets one the next time its map or next step is read. This also heals the topics already stuck, with no manual step.
- A failed job is still never restarted by a read: it waits for the learner's retry.
- In the Lessons tab, the next step card stops showing an endless spinner. It says when the preparation has not started, with a retry button, and when it failed, pointing to the map. The chat card already tells these cases apart.

## Capabilities

### New Capabilities

- `skill-map-generation`: how the preparation of a topic's skill map starts, recovers when it was lost, and is shown to the learner while it runs, when it has not started and when it failed.

### Modified Capabilities

(none)

## Impact

- Backend: skill job start and read-time catch-up (`application/src/skill_job.rs`), the topic repository port and its SQLite adapter, the in-memory fakes and the tests.
- Android: `feature/lesson`, the next step card of the Lessons tab and its tests.
- No API change, no database migration, no new dependency, no prompt change.
- Each recovered topic runs one skill job, which uses its owner's model key and budget.
