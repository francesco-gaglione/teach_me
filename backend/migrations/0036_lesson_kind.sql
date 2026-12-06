-- Lesson kind and assessment result (lessons.md §2, skills.md §10).
--
-- 1. kind: a lesson is a normal lesson, a diagnostic or one of the two
--    assessments. Existing rows are normal lessons.
-- 2. branch_key: the branch the lesson belongs to. Required for the
--    diagnostic and the branch assessment, null for the final assessment (it
--    spans every branch). A normal lesson has no branch yet, so it may carry
--    one or not.
-- 3. skill_keys: JSON array of the skills taught or checked; empty for
--    existing rows.
-- 4. assessment_result: JSON {status, failed_skill_keys, integrated_passed},
--    only for the assessment kinds. assessment_ended_at is when it was
--    computed: the 24 h cooldown of a failed assessment counts from there.
--
-- Each column is added on its own (SQLite cannot add a table CHECK), so a
-- cross-column rule lives in the CHECK of the column added last that needs it.

ALTER TABLE lessons ADD COLUMN kind TEXT NOT NULL DEFAULT 'lesson'
    CHECK (kind IN ('lesson', 'diagnostic', 'branch_assessment', 'final_assessment'));

ALTER TABLE lessons ADD COLUMN branch_key TEXT
    CHECK (kind NOT IN ('diagnostic', 'branch_assessment') OR branch_key IS NOT NULL)
    CHECK (kind != 'final_assessment' OR branch_key IS NULL);

ALTER TABLE lessons ADD COLUMN skill_keys TEXT NOT NULL DEFAULT '[]'
    CHECK (json_valid(skill_keys) AND json_type(skill_keys) = 'array');

ALTER TABLE lessons ADD COLUMN assessment_result TEXT
    CHECK (assessment_result IS NULL
           OR (json_valid(assessment_result)
               AND kind IN ('branch_assessment', 'final_assessment')));

ALTER TABLE lessons ADD COLUMN assessment_ended_at TEXT
    CHECK (assessment_ended_at IS NULL OR assessment_result IS NOT NULL)
    CHECK (assessment_result IS NULL
           OR json_extract(assessment_result, '$.status') = 'pending'
           OR assessment_ended_at IS NOT NULL);

CREATE INDEX lessons_assessments_idx ON lessons (topic_id, created_at)
    WHERE kind != 'lesson';
