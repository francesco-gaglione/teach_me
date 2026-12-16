-- Voice calls with a teacher (ADR 0026 §8, §11): bookkeeping only. No audio and
-- no transcript is stored, just when a call started and ended and how long it
-- lasted, for the monthly minute count of each user.
--
-- `conversation_id` is the ElevenLabs conversation id; it reaches the server
-- only when the app reports the end of the call. A call is closed once:
-- `ended_at` and `duration_seconds` are set together and never overwritten.

CREATE TABLE calls (
    id               TEXT PRIMARY KEY NOT NULL,
    user_id          TEXT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    -- SET NULL, not CASCADE: ElevenLabs bills the minutes whatever happens to
    -- the lesson, so deleting it must not lower the month count.
    lesson_id        TEXT REFERENCES lessons (id) ON DELETE SET NULL,
    started_at       TEXT NOT NULL,
    ended_at         TEXT,
    conversation_id  TEXT,
    duration_seconds INTEGER CHECK (duration_seconds >= 0),
    CHECK ((ended_at IS NULL) = (duration_seconds IS NULL))
) STRICT;

-- The month sum of a user reads their calls by start time.
CREATE INDEX calls_user_started_ix ON calls (user_id, started_at);
