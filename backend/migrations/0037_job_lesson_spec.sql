-- What a lesson_generation job writes (skills.md §10): the kind of lesson and
-- its branch, as JSON {"kind", "branch_key"}. NULL is a normal lesson of no
-- branch, which is what every job queued before this column was.

ALTER TABLE jobs ADD COLUMN lesson_spec TEXT
    CHECK (lesson_spec IS NULL OR (json_valid(lesson_spec) AND kind = 'lesson_generation'));
