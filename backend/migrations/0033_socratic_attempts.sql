-- Socratic multi-attempt flow (ticket 34a, lessons.md §2, §5, §5.1).
--
-- 1. A lesson keeps the tutoring mode its topic had when it was created: the
--    attempt limit follows the lesson, never the topic's current mode. Lessons
--    that already exist were generated before the socratic rules: 'standard'.
-- 2. An open answer takes up to four attempts, so the CHECK on attempt_number
--    goes from (1, 2) to (1..4). SQLite cannot alter a CHECK: the table is
--    rebuilt. Nothing references attempts (no foreign key, no trigger), so the
--    swap is safe inside the migration's transaction.
-- 3. The Grader's follow-up question and the "explained" flag are stored with
--    the grade. follow_up_number and follow_up_question are set together.

ALTER TABLE lessons ADD COLUMN tutoring_mode TEXT NOT NULL DEFAULT 'standard'
    CHECK (tutoring_mode IN ('socratic', 'standard'));

CREATE TABLE attempts_new (
    id                       TEXT PRIMARY KEY,
    lesson_id                TEXT NOT NULL REFERENCES lessons (id) ON DELETE CASCADE,
    block_id                 TEXT NOT NULL,
    kind                     TEXT NOT NULL,
    attempt_number           INTEGER NOT NULL CHECK (attempt_number BETWEEN 1 AND 4),
    answer                   TEXT NOT NULL,
    outcome                  TEXT NOT NULL CHECK (outcome IN ('correct', 'partial', 'incorrect', 'pending')),
    grade_verdict            TEXT,
    grade_feedback           TEXT,
    grade_misconception      TEXT,
    grade_follow_up_number   INTEGER CHECK (grade_follow_up_number BETWEEN 1 AND 3),
    grade_follow_up_question TEXT,
    grade_explained          INTEGER NOT NULL DEFAULT 0 CHECK (grade_explained IN (0, 1)),
    answered_at              TEXT NOT NULL,
    created_at               TEXT NOT NULL,
    UNIQUE (lesson_id, block_id, attempt_number),
    CHECK ((grade_verdict IS NULL) = (grade_feedback IS NULL)),
    CHECK ((grade_follow_up_number IS NULL) = (grade_follow_up_question IS NULL))
) STRICT;

INSERT INTO attempts_new (id, lesson_id, block_id, kind, attempt_number, answer, outcome,
                          grade_verdict, grade_feedback, grade_misconception,
                          answered_at, created_at)
SELECT id, lesson_id, block_id, kind, attempt_number, answer, outcome,
       grade_verdict, grade_feedback, grade_misconception, answered_at, created_at
FROM attempts;

DROP TABLE attempts;
ALTER TABLE attempts_new RENAME TO attempts;

CREATE INDEX attempts_lesson_idx ON attempts (lesson_id, created_at, id);

-- 4. One evidence row per graded lesson attempt (ticket 34b, skills.md §6):
--    the guarantee that an attempt never counts twice lives in the store, not
--    only in the use case. Partial: evidence from chat and reviews has no
--    attempt. No row has an attempt_id yet, so the index cannot fail.
CREATE UNIQUE INDEX skill_evidence_attempt_uq ON skill_evidence (attempt_id)
    WHERE attempt_id IS NOT NULL;
