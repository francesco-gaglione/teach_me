-- Socratic mode persistence, part 2: the skill a record, term or card refers to,
-- and the decomposition state of a topic (skills.md section 2,
-- folders-topics.md section 1).

-- `skill_key` is a plain value, not a foreign key: replacing a decomposition
-- must not delete the history (same choice as skill_evidence). Existing rows
-- have no skill (NULL) until a backfill assigns one.
ALTER TABLE learning_records ADD COLUMN skill_key TEXT;
ALTER TABLE glossary_terms ADD COLUMN skill_key TEXT;
ALTER TABLE review_cards ADD COLUMN skill_key TEXT;

-- Written by the system only (decomposition job, next-step start).
ALTER TABLE topics ADD COLUMN skills_state TEXT NOT NULL DEFAULT 'none'
    CHECK (skills_state IN ('none', 'generating', 'proposed', 'confirmed'));
ALTER TABLE topics ADD COLUMN last_check_via TEXT
    CHECK (last_check_via IS NULL OR last_check_via IN ('chat', 'lesson'));
