-- The assessment_preparation job of a final-assessment session
-- (docs/contracts/chat.md §6.1, v1.12). Set when the session is created and
-- kept after it becomes active or closes.
--
-- Backfill: the newest assessment_preparation job of the same topic created
-- at or after the session. Sessions are created before their job is queued
-- and one preparing session exists per topic, so this is the job it queued;
-- a session whose job is missing (deleted) stays NULL.

ALTER TABLE tutor_sessions ADD COLUMN preparation_job_id TEXT;

UPDATE tutor_sessions
SET preparation_job_id = (
    SELECT j.id FROM jobs j
    WHERE j.topic_id = tutor_sessions.topic_id
      AND j.kind = 'assessment_preparation'
      AND j.created_at >= tutor_sessions.created_at
      AND j.created_at <= COALESCE(
          (SELECT MIN(s2.created_at) FROM tutor_sessions s2
           WHERE s2.topic_id = tutor_sessions.topic_id
             AND s2.created_at > tutor_sessions.created_at),
          '9999')
    ORDER BY j.created_at DESC, j.id DESC
    LIMIT 1)
WHERE mode = 'assessment' AND assessment_kind = 'final';
